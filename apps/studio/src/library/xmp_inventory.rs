//! 일괄 XMP 파일 검토 한 건을 writer 밖에서 실행하고 취소 세대를 보존한다.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Reconcile,
    Rebuild,
}
impl Kind {
    /// 실행 실패도 원래 검토 화면에 대응하는 결과로 반환한다.
    fn failure(self, message: String) -> Event {
        match self {
            Self::Reconcile => Event::BatchXmpInventory(Err(message)),
            Self::Rebuild => Event::XmpRebuildInventory(Err(message)),
        }
    }
}

#[derive(Default)]
pub(super) struct Worker {
    epoch: Option<(Arc<AtomicU64>, u64)>,
    active: Option<(Kind, std::thread::JoinHandle<Event>)>,
    cancel: Arc<AtomicBool>,
}
impl Worker {
    /// 완료됐지만 아직 회수하지 않은 결과도 활성 작업으로 센다.
    pub fn busy(&self) -> bool {
        self.active.is_some()
    }

    /// 스냅숏 이후 파일 읽기만 이동하며 새 취소 요청은 다른 명령의 플래그 초기화와 독립적이다.
    pub fn start(
        &mut self,
        kind: Kind,
        epochs: &ImageEpochs,
        generation: u64,
        stop: Arc<AtomicBool>,
        wake: Arc<dyn Fn() + Send + Sync>,
        task: impl FnOnce(&(dyn Fn() -> bool + Sync)) -> Event + Send + 'static,
    ) {
        assert!(!self.busy());
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        let latest = epochs.files.clone();
        self.epoch = Some((latest.clone(), generation));
        let handle = std::thread::spawn(move || {
            let cancelled = || {
                cancel.load(Ordering::Relaxed)
                    || stop.load(Ordering::Relaxed)
                    || latest.load(Ordering::Relaxed) != generation
            };
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(&cancelled)))
                    .unwrap_or_else(|_| {
                        kind.failure("XMP 검토 작업자가 비정상 종료했습니다.".into())
                    });
            let result = if cancelled() {
                kind.failure("XMP 검토를 취소했습니다.".into())
            } else {
                result
            };
            wake();
            result
        });
        self.active = Some((kind, handle));
    }

    /// 준비 결과 수신은 완료된 경우에만 join하여 writer를 기다리게 하지 않는다.
    pub fn poll(&mut self) -> Option<Event> {
        if !self
            .active
            .as_ref()
            .is_some_and(|(_, task)| task.is_finished())
        {
            return None;
        }
        let (kind, task) = self.active.take().unwrap();
        let result = task
            .join()
            .unwrap_or_else(|_| kind.failure("XMP 검토 결과 회수 실패".into()));
        let cancelled = self
            .epoch
            .take()
            .is_some_and(|(latest, generation)| latest.load(Ordering::Relaxed) != generation);
        Some(if cancelled {
            kind.failure("XMP 검토를 취소했습니다.".into())
        } else {
            result
        })
    }

    /// 종료·복원 경계에서 취소를 고정하고 이전 파일 검토 결과를 폐기한다.
    pub fn reset(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.epoch = None;
        if let Some((_, task)) = self.active.take() {
            let _ = task.join();
        }
    }
}
impl Drop for Worker {
    /// 오류 반환에서도 파일 읽기 작업의 수명을 회수한다.
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 차단한 검토 중 실제 저장과 페이지를 처리하고 취소 이후 결과를 거절한다.
    #[test]
    fn blocked_review_allows_database_commands_and_latches_cancellation() {
        let (_dir, db, photo) = super::super::tests::fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        let sources = catalog
            .xmp_review_sources(Some(std::slice::from_ref(&photo.id)))
            .unwrap();
        let epochs = ImageEpochs::default();
        let (release, wait) = mpsc::sync_channel(1);
        let mut worker = Worker::default();
        worker.start(
            Kind::Reconcile,
            &epochs,
            epochs.files.load(Ordering::Relaxed),
            Arc::new(AtomicBool::new(false)),
            Arc::new(|| {}),
            move |cancelled| {
                wait.recv().unwrap();
                Event::BatchXmpInventory(super::super::super::batch_xmp::inventory(
                    sources, &cancelled,
                ))
            },
        );
        assert!(worker.busy());
        assert!(worker.poll().is_none());
        catalog
            .save(&photo.id, photo.revision, &photo.spec, &photo.selection)
            .unwrap();
        assert_eq!(catalog.search(&Filter::default(), 0, 100).unwrap().total, 1);
        epochs.files.fetch_add(1, Ordering::Relaxed);
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(event) = worker.poll() {
                assert!(matches!(event, Event::BatchXmpInventory(Err(_))));
                assert!(!worker.busy());
                return;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    }

    /// 완료된 읽기도 복원 경계에서 버리며 새 실행은 정상 결과를 전달한다.
    #[test]
    fn reset_discards_old_catalog_result_and_next_review_recovers() {
        let epochs = ImageEpochs::default();
        let mut worker = Worker::default();
        worker.start(
            Kind::Rebuild,
            &epochs,
            epochs.files.load(Ordering::Relaxed),
            Arc::new(AtomicBool::new(false)),
            Arc::new(|| {}),
            |_| {
                Event::XmpRebuildInventory(Ok(super::super::super::xmp_rebuild::Review {
                    rows: vec![],
                    page: None,
                }))
            },
        );
        worker.reset();
        assert!(worker.poll().is_none());
        worker.start(
            Kind::Reconcile,
            &epochs,
            epochs.files.load(Ordering::Relaxed),
            Arc::new(AtomicBool::new(false)),
            Arc::new(|| {}),
            |_| {
                Event::BatchXmpInventory(Ok(super::super::super::batch_xmp::Review {
                    rows: vec![],
                    page: None,
                }))
            },
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(event) = worker.poll() {
                assert!(matches!(event, Event::BatchXmpInventory(Ok(_))));
                return;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
}
