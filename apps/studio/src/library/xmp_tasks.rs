//! XMP 입력 한 건만 DB 없이 준비하고 공개는 단일 writer에 돌려준다.
use super::*;

#[derive(Default)]
pub(super) struct Worker {
    active: Option<(
        PhotoId,
        i64,
        std::thread::JoinHandle<photo_catalog::PreparedXmpSync>,
    )>,
}

impl Worker {
    /// 완료를 회수한 뒤 DB의 제한 pending 질의로 다음 한 건을 시작한다.
    pub fn advance(&mut self, catalog: &mut Catalog, enabled: &mut bool, output: &Output) {
        if self
            .active
            .as_ref()
            .is_some_and(|(_, _, task)| task.is_finished())
        {
            let (id, revision, task) = self.active.take().unwrap();
            let result = task
                .join()
                .map_err(|_| "XMP 입력 작업자가 비정상 종료했습니다.".to_string())
                .and_then(|prepared| {
                    catalog
                        .finish_xmp_sync(prepared)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(report) => {
                    output.send(Event::Synced(report));
                }
                Err(message) => {
                    // 오래된 결과는 실패 상태로 최신 pending을 지우지 않는다.
                    if let Err(error) = catalog.fail_xmp_preparation(&id, revision, &message) {
                        *enabled = false;
                        eprintln!("XMP 준비 실패 기록: {error}");
                    }
                    output.send(Event::SyncFailed {
                        id,
                        revision,
                        message,
                    });
                }
            }
        }
        if self.active.is_some() || !*enabled {
            return;
        }
        match catalog.pending_xmp(1) {
            Ok(photos) if !photos.is_empty() => {
                let photo = &photos[0];
                match catalog.xmp_sync_input(&photo.id, photo.revision) {
                    Ok(input) => {
                        let wake = output.wake.clone();
                        let task = std::thread::spawn(move || {
                            let prepared = input.prepare();
                            wake();
                            prepared
                        });
                        self.active = Some((photo.id.clone(), photo.revision, task));
                    }
                    Err(error) => {
                        let message = error.to_string();
                        if catalog
                            .fail_xmp_preparation(&photo.id, photo.revision, &message)
                            .is_err()
                        {
                            *enabled = false;
                        }
                        output.send(Event::SyncFailed {
                            id: photo.id.clone(),
                            revision: photo.revision,
                            message,
                        });
                    }
                }
            }
            Ok(_) => *enabled = false,
            Err(error) => {
                *enabled = false;
                output.send(Event::Error {
                    message: error.to_string(),
                    operation: Operation::Sync,
                });
            }
        }
    }

    /// 파일 쓰기가 없는 준비를 회수·폐기하고 이전 카탈로그 결과의 공개를 막는다.
    pub fn reset(&mut self) {
        if let Some((_, _, task)) = self.active.take() {
            let _ = task.join();
        }
    }
}

impl Drop for Worker {
    /// 정상 종료와 오류 반환 모두 준비 스레드가 카탈로그 수명을 넘지 않게 회수한다.
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 차단한 파일 준비 중 DB 저장·페이지가 끝나고 늦은 revision은 공개되지 않는다.
    #[test]
    fn blocked_preparation_allows_save_and_page_then_rejects_stale_result() {
        let (_dir, db, photo) = super::super::tests::fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        catalog
            .save(&photo.id, photo.revision, &photo.spec, &photo.selection)
            .unwrap();
        let first = catalog.load(&photo.id).unwrap();
        let input = catalog.xmp_sync_input(&first.id, first.revision).unwrap();
        let (release, wait) = mpsc::sync_channel(1);
        let task = std::thread::spawn(move || {
            wait.recv().unwrap();
            input.prepare()
        });
        let mut worker = Worker {
            active: Some((first.id.clone(), first.revision, task)),
        };
        let (tx, events) = mpsc::sync_channel(8);
        let output = Output {
            tx,
            wake: Arc::new(|| {}),
        };
        let mut enabled = true;
        worker.advance(&mut catalog, &mut enabled, &output);
        let mut spec = first.spec;
        spec.set_exposure_ev(1.75);
        catalog
            .save(&first.id, first.revision, &spec, &first.selection)
            .unwrap();
        assert_eq!(
            catalog.search(&Filter::default(), 0, 100).unwrap().photos[0].spec,
            spec
        );
        assert!(!first.path.with_extension("xmp").exists());
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            worker.advance(&mut catalog, &mut enabled, &output);
            while let Ok(event) = events.try_recv() {
                if let Event::Synced(report) = event {
                    assert_eq!(report.revision, first.revision + 1);
                    assert_eq!(report.status, photo_catalog::SyncStatus::Synced);
                    assert_eq!(
                        photo_catalog::xmp::parse(&fs::read(report.path).unwrap())
                            .unwrap()
                            .spec,
                        spec
                    );
                    return;
                }
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    }

    /// 종료 회수는 완료된 준비라도 파일에 공개하지 않고 재시작 pending을 보존한다.
    #[test]
    fn reset_discards_preparation_and_restart_can_sync_pending() {
        let (_dir, db, photo) = super::super::tests::fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        catalog
            .save(&photo.id, photo.revision, &photo.spec, &photo.selection)
            .unwrap();
        let photo = catalog.load(&photo.id).unwrap();
        let input = catalog.xmp_sync_input(&photo.id, photo.revision).unwrap();
        let mut worker = Worker {
            active: Some((
                photo.id.clone(),
                photo.revision,
                std::thread::spawn(move || input.prepare()),
            )),
        };
        worker.reset();
        assert!(!photo.path.with_extension("xmp").exists());
        drop(catalog);
        let mut catalog = Catalog::open(&db).unwrap();
        assert_eq!(catalog.pending_xmp(1).unwrap()[0].revision, photo.revision);
        assert_eq!(
            catalog.sync_xmp(&photo.id, photo.revision).unwrap().status,
            photo_catalog::SyncStatus::Synced
        );
    }
}
