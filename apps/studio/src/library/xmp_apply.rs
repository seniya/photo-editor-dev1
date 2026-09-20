//! 명시 일괄 적용은 준비 한 건과 사진별 writer 공개로 진행한다.
use super::*;
use photo_catalog::{PreparedXmpRebuild, PreparedXmpSync, SyncReport, SyncStatus, XmpChoice};
use std::collections::VecDeque;

/// 선택 전체 스냅숏은 유지하되 준비 입력은 한 사진만 복사한다.
pub(super) enum Review {
    Rebuild(super::super::xmp_rebuild::Review),
    Reconcile(super::super::batch_xmp::Review),
}

/// 원문이나 파일 경로를 넣지 않는 현재 일괄 작업 집계다.
#[derive(Clone, Debug, Default)]
pub(crate) struct Progress {
    pub rebuild: bool,
    pub total: usize,
    pub completed: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub cancelled: usize,
    pub preparing: bool,
}

impl Progress {
    /// UI와 지원 보고서에 같은 실제 완료 카운터를 표시한다.
    pub fn label(&self) -> String {
        format!(
            "처리 {}/{} · 성공 {} · 실패 {} · 취소 {} · {}",
            self.completed,
            self.total,
            self.succeeded,
            self.failed,
            self.cancelled,
            if self.preparing {
                "파일 준비 중"
            } else {
                "사진 사이 대기"
            }
        )
    }
}

enum Prepared {
    Rebuild(PreparedXmpRebuild),
    Sync(PreparedXmpSync),
}

struct Job {
    review: Review,
    queue: VecDeque<usize>,
    photos: Vec<Photo>,
    generation: u64,
    progress: Progress,
    active: Option<(usize, std::thread::JoinHandle<(Prepared, f64)>)>,
}

#[derive(Default)]
pub(super) struct Worker {
    job: Option<Job>,
    last: Progress,
    prepare_ms: f64,
    publish_ms: f64,
    resets: u64,
}

impl Worker {
    /// 동시에 한 검토만 소유하고 유효한 선택 행의 인덱스를 한 번 만든다.
    pub fn start(&mut self, review: Review, generation: u64) -> Result<(), String> {
        if self.busy() {
            return Err("진행 중인 XMP 적용을 마친 뒤 다시 요청하세요.".into());
        }
        let rebuild = matches!(&review, Review::Rebuild(_));
        let queue: VecDeque<_> = match &review {
            Review::Rebuild(review) => review
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, row)| (row.included && row.eligible()).then_some(i))
                .collect(),
            Review::Reconcile(review) => review
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, row)| {
                    use super::super::batch_xmp::Choice;
                    ((row.choice == Choice::Catalog && row.can_catalog())
                        || (row.choice == Choice::External && row.can_external()))
                    .then_some(i)
                })
                .collect(),
        };
        if queue.is_empty() {
            return Err("반영할 XMP를 한 장 이상 선택하세요.".into());
        }
        let progress = Progress {
            rebuild,
            total: queue.len(),
            ..Default::default()
        };
        self.last = progress.clone();
        self.job = Some(Job {
            review,
            queue,
            photos: Vec::new(),
            generation,
            progress,
            active: None,
        });
        Ok(())
    }

    /// 준비 중에도 명령 루프가 진행할 수 있도록 비차단 상태만 반환한다.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// 준비가 진행 중일 때만 유휴 대기를 허용하며 완료 뒤 다음 사진은 즉시 시작한다.
    pub fn waiting(&self) -> bool {
        self.job.as_ref().is_some_and(|job| {
            job.active
                .as_ref()
                .is_some_and(|(_, task)| !task.is_finished())
        })
    }

    /// 취소한 파일 공개를 같은 작업의 자동 pending 순회로 즉시 재개하지 않는다.
    pub fn resume_sync_allowed(&self) -> bool {
        self.last.cancelled == 0
    }

    /// 한 사진만 시작/완료하고 다음 루프에 제어권을 돌려 명령 진행 기회를 보장한다.
    pub fn advance(
        &mut self,
        catalog: &mut Catalog,
        epochs: &ImageEpochs,
        output: &Output,
    ) -> Option<Event> {
        let job = self.job.as_mut()?;
        let cancelled = epochs.files.load(Ordering::Relaxed) != job.generation;
        if job
            .active
            .as_ref()
            .is_some_and(|(_, task)| !task.is_finished())
        {
            return None;
        }
        if let Some((index, task)) = job.active.take() {
            let prepared = task
                .join()
                .map(|(prepared, elapsed)| {
                    self.prepare_ms = elapsed;
                    prepared
                })
                .map_err(|_| "XMP 준비 작업자가 비정상 종료했습니다.".to_string());
            job.progress.preparing = false;
            if cancelled {
                job.record(index, Err("파일 공개 전에 취소했습니다. DB 선택이 끝난 사진은 pending으로 복구합니다.".into()), true, catalog);
            } else {
                let started = std::time::Instant::now();
                let result = prepared.and_then(|prepared| {
                    match prepared {
                        Prepared::Rebuild(prepared) => catalog.finish_xmp_rebuild(prepared),
                        Prepared::Sync(prepared) => catalog.finish_xmp_sync(prepared),
                    }
                    .map_err(|error| error.to_string())
                });
                self.publish_ms = started.elapsed().as_secs_f64() * 1000.;
                job.record(index, result, false, catalog);
            }
        } else if let Some(index) = job.queue.pop_front() {
            if cancelled {
                job.record(
                    index,
                    Err("시작 전에 취소하여 DB와 XMP를 바꾸지 않았습니다.".into()),
                    true,
                    catalog,
                );
            } else {
                let started = std::time::Instant::now();
                let input = match &job.review {
                    Review::Rebuild(review) => {
                        let row = &review.rows[index];
                        Ok(Some(Input::Rebuild(
                            row.source.clone(),
                            row.reviewed.clone(),
                        )))
                    }
                    Review::Reconcile(review) => {
                        let row = &review.rows[index];
                        let choice = if row.choice == super::super::batch_xmp::Choice::External {
                            XmpChoice::External
                        } else {
                            XmpChoice::Catalog
                        };
                        let resolution = photo_catalog::XmpResolution {
                            source: row.source.clone(),
                            reviewed: row.bytes.clone(),
                            choice,
                        };
                        catalog
                            .resolve_xmp_batch(&[resolution], || {
                                epochs.files.load(Ordering::Relaxed) != job.generation
                            })
                            .map_err(|e| e.to_string())
                            .and_then(|photos| {
                                let photo = &photos[0];
                                if choice == XmpChoice::External {
                                    Ok(None)
                                } else {
                                    catalog
                                        .xmp_sync_input(&photo.id, photo.revision)
                                        .map(Input::Sync)
                                        .map(Some)
                                        .map_err(|e| e.to_string())
                                }
                            })
                    }
                };
                self.publish_ms = started.elapsed().as_secs_f64() * 1000.;
                match input {
                    Ok(Some(input)) => {
                        let wake = output.wake.clone();
                        let writer = std::thread::current();
                        job.active = Some((
                            index,
                            std::thread::spawn(move || {
                                let started = std::time::Instant::now();
                                let prepared = match input {
                                    Input::Rebuild(source, reviewed) => {
                                        Prepared::Rebuild(source.prepare_rebuild(reviewed))
                                    }
                                    Input::Sync(input) => Prepared::Sync(input.prepare()),
                                };
                                writer.unpark();
                                wake();
                                (prepared, started.elapsed().as_secs_f64() * 1000.)
                            }),
                        ));
                        job.progress.preparing = true;
                    }
                    Ok(None) => job.record_external(index, catalog),
                    Err(error) => job.record(index, Err(error), false, catalog),
                }
            }
        }
        self.last = job.progress.clone();
        output.send(Event::XmpApplyProgress(self.last.clone()));
        if job.queue.is_empty() && job.active.is_none() {
            let job = self.job.take().unwrap();
            if !job.progress.rebuild {
                epochs.thumbnails.fetch_add(1, Ordering::Relaxed);
                epochs.preview.fetch_add(1, Ordering::Relaxed);
            }
            return Some(match job.review {
                Review::Rebuild(review) => {
                    Event::XmpRebuildApplied(Ok(super::super::xmp_rebuild::Outcome {
                        review,
                        photos: job.photos,
                    }))
                }
                Review::Reconcile(review) => {
                    Event::BatchXmpApplied(Ok(super::super::batch_xmp::Outcome {
                        review,
                        photos: job.photos,
                    }))
                }
            });
        }
        None
    }

    /// 경로와 원문 없이 현재/마지막 적용 결과와 단일 공개 비용을 남긴다.
    pub fn report(&self) -> String {
        format!(
            "xmp_apply active={} preparing={} limit=1 total={} completed={} succeeded={} failed={} cancelled={} resets={} last_prepare_ms={:.3} last_publish_ms={:.3}; per-photo commit; not whole-batch atomic or input-to-present\n",
            u8::from(self.busy()),
            u8::from(self.last.preparing),
            self.last.total,
            self.last.completed,
            self.last.succeeded,
            self.last.failed,
            self.last.cancelled,
            self.resets,
            self.prepare_ms,
            self.publish_ms
        )
    }

    /// 공개하지 않은 준비를 회수하고 이전 카탈로그의 결과를 폐기한다.
    pub fn reset(&mut self) {
        if let Some(mut job) = self.job.take() {
            if let Some((_, task)) = job.active.take() {
                let _ = task.join();
            }
            self.resets = self.resets.saturating_add(1);
            self.last.preparing = false;
        }
    }
}

enum Input {
    Rebuild(
        photo_catalog::XmpRebuildSource,
        Option<photo_catalog::XmpBytes>,
    ),
    Sync(photo_catalog::XmpSyncInput),
}

impl Job {
    /// 최종 파일/DB 결과를 해당 행에 기록하며 실제 처리·실패·취소를 분리한다.
    fn record(
        &mut self,
        index: usize,
        result: Result<SyncReport, String>,
        cancelled: bool,
        catalog: &Catalog,
    ) {
        let success = result
            .as_ref()
            .is_ok_and(|r| r.status == SyncStatus::Synced);
        let (detail, backup) = match result {
            Ok(report) => (
                report
                    .message
                    .unwrap_or_else(|| "공개 파일과 DB 소유 값을 확인했습니다.".into()),
                report.backup,
            ),
            Err(error) => (error, None),
        };
        let id = match &mut self.review {
            Review::Rebuild(review) => {
                let row = &mut review.rows[index];
                row.status = if cancelled {
                    super::super::xmp_rebuild::RowStatus::Cancelled
                } else if success {
                    super::super::xmp_rebuild::RowStatus::Rebuilt
                } else {
                    super::super::xmp_rebuild::RowStatus::Failed
                };
                row.detail = detail;
                row.backup = backup;
                row.release_unused();
                row.source.photo.id.clone()
            }
            Review::Reconcile(review) => {
                let row = &mut review.rows[index];
                row.status = if cancelled {
                    super::super::batch_xmp::RowStatus::Cancelled
                } else if success {
                    super::super::batch_xmp::RowStatus::Applied
                } else {
                    super::super::batch_xmp::RowStatus::Failed
                };
                row.detail = detail;
                row.backup = backup;
                row.release_unused();
                row.source.photo.id.clone()
            }
        };
        if let Ok(photo) = catalog.load(&id) {
            self.photos.push(photo);
        }
        self.progress.completed += 1;
        self.progress.succeeded += usize::from(success);
        self.progress.cancelled += usize::from(cancelled);
        self.progress.failed += usize::from(!success && !cancelled);
    }

    /// 외부 선택은 파일을 쓰지 않고 DB 트랜잭션 완료를 성공으로 집계한다.
    fn record_external(&mut self, index: usize, catalog: &Catalog) {
        let Review::Reconcile(review) = &mut self.review else {
            unreachable!()
        };
        let row = &mut review.rows[index];
        let result = catalog
            .load(&row.source.photo.id)
            .map(|photo| SyncReport {
                id: photo.id,
                revision: photo.revision,
                path: photo.path.with_extension("xmp"),
                status: SyncStatus::Synced,
                message: Some("외부 소유 값을 DB에 반영했습니다. XMP 원문은 보존했습니다.".into()),
                backup: None,
            })
            .map_err(|e| e.to_string());
        self.record(index, result, false, catalog);
    }
}

impl Drop for Worker {
    /// 오류 반환에서도 DB 없는 준비 스레드가 카탈로그 수명을 넘지 않게 회수한다.
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{batch_xmp, xmp_rebuild};
    use super::*;
    use photo_catalog::PhotoMetadata;

    /// 작은 실제 파일과 저장된 pending 편집으로 여러 사진의 적용 경계를 만든다.
    pub(super) fn fixture(count: usize) -> (tempfile::TempDir, Catalog, xmp_rebuild::Review) {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        for index in 0..count {
            let path = dir.path().join(format!("{index}.DNG"));
            fs::write(&path, format!("original-{index}")).unwrap();
            let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
            catalog
                .save(&photo.id, photo.revision, &photo.spec, &photo.selection)
                .unwrap();
        }
        let mut review =
            xmp_rebuild::inventory(catalog.xmp_rebuild_sources(None).unwrap(), &|| false).unwrap();
        for row in &mut review.rows {
            row.included = true;
        }
        (dir, catalog, review)
    }

    /// 진행 이벤트를 매번 소비하고 실제 최종 결과까지 유한 시간 안에 전진시킨다.
    pub(super) fn finish(
        worker: &mut Worker,
        catalog: &mut Catalog,
        epochs: &ImageEpochs,
    ) -> Event {
        let (tx, rx) = mpsc::sync_channel(8);
        let output = Output {
            tx,
            wake: Arc::new(|| {}),
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let event = worker.advance(catalog, epochs, &output);
            while let Ok(event) = rx.try_recv() {
                if let Event::XmpApplyProgress(p) = event {
                    assert_eq!(p.completed, p.succeeded + p.failed + p.cancelled);
                    assert!(p.completed <= p.total);
                }
            }
            if let Some(event) = event {
                return event;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "bounded apply timeout"
            );
            std::thread::yield_now();
        }
    }

    /// 준비를 차단해도 저장/목록이 완료되고 이전 revision의 재구축은 공개되지 않는다.
    #[test]
    fn blocked_rebuild_allows_save_and_page_and_rejects_stale_publication() {
        let (_dir, mut catalog, review) = fixture(1);
        let source = review.rows[0].source.clone();
        let photo = source.photo.clone();
        let mut worker = Worker::default();
        worker.start(Review::Rebuild(review), 0).unwrap();
        let (release, wait) = mpsc::sync_channel(1);
        let job = worker.job.as_mut().unwrap();
        let index = job.queue.pop_front().unwrap();
        job.active = Some((
            index,
            std::thread::spawn(move || {
                wait.recv().unwrap();
                (Prepared::Rebuild(source.prepare_rebuild(None)), 0.)
            }),
        ));
        let (tx, _rx) = mpsc::sync_channel(8);
        assert!(
            worker
                .advance(
                    &mut catalog,
                    &ImageEpochs::default(),
                    &Output {
                        tx,
                        wake: Arc::new(|| {})
                    }
                )
                .is_none()
        );
        let mut spec = photo.spec;
        spec.set_exposure_ev(1.75);
        catalog
            .save(&photo.id, photo.revision, &spec, &photo.selection)
            .unwrap();
        assert_eq!(
            catalog.search(&Filter::default(), 0, 100).unwrap().photos[0].spec,
            spec
        );
        release.send(()).unwrap();
        let Event::XmpRebuildApplied(Ok(outcome)) =
            finish(&mut worker, &mut catalog, &ImageEpochs::default())
        else {
            panic!("rebuild result")
        };
        assert_eq!(
            outcome.review.rows[0].status,
            xmp_rebuild::RowStatus::Failed
        );
        assert!(!photo.path.with_extension("xmp").exists());
        assert_eq!(catalog.load(&photo.id).unwrap().spec, spec);
    }

    /// 한 파일의 외부 변경은 보존하고 다른 사진은 성공하며 실패 ID만 재검토한다.
    #[test]
    fn rebuild_isolates_failure_and_matches_sync_reference() {
        let (_dir, mut catalog, review) = fixture(3);
        let failed_id = review.rows[1].source.photo.id.clone();
        let external = review.rows[1].source.photo.path.with_extension("xmp");
        fs::write(&external, b"external owner bytes").unwrap();
        let mut worker = Worker::default();
        worker.start(Review::Rebuild(review), 0).unwrap();
        let Event::XmpRebuildApplied(Ok(outcome)) =
            finish(&mut worker, &mut catalog, &ImageEpochs::default())
        else {
            panic!("rebuild result")
        };
        assert_eq!(worker.last.succeeded, 2);
        assert_eq!(worker.last.failed, 1);
        assert_eq!(outcome.review.retry_ids(), vec![failed_id]);
        assert_eq!(fs::read(&external).unwrap(), b"external owner bytes");
        for row in outcome
            .review
            .rows
            .iter()
            .filter(|r| r.status == xmp_rebuild::RowStatus::Rebuilt)
        {
            let photo = catalog.load(&row.source.photo.id).unwrap();
            let state =
                photo_catalog::xmp::parse(&fs::read(photo.path.with_extension("xmp")).unwrap())
                    .unwrap();
            assert_eq!(photo.revision, row.source.photo.revision);
            assert_eq!(state.spec, photo.spec);
            assert_eq!(state.selection, photo.selection);
        }
    }

    /// 외부/카탈로그 선택을 사진별로 반영해 손상 한 행이 다른 성공을 롤백하지 않는다.
    #[test]
    fn reconcile_commits_per_photo_and_keeps_failed_external_bytes() {
        let (_dir, mut catalog, _) = fixture(3);
        let mut review =
            batch_xmp::inventory(catalog.xmp_review_sources(None).unwrap(), &|| false).unwrap();
        // 전체 충돌 범위에는 pending이 없으므로 명시 ID 범위를 사용한다.
        if review.rows.is_empty() {
            let ids = catalog
                .search(&Filter::default(), 0, 100)
                .unwrap()
                .photos
                .into_iter()
                .map(|p| p.id)
                .collect::<Vec<_>>();
            review =
                batch_xmp::inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false)
                    .unwrap();
        }
        for row in &mut review.rows {
            row.choice = batch_xmp::Choice::Catalog;
        }
        let first = &mut review.rows[0];
        let mut spec = first.source.photo.spec;
        spec.set_exposure_ev(-1.25);
        let bytes = photo_core::xmp::to_xmp(&spec).into_bytes();
        fs::write(first.source.photo.path.with_extension("xmp"), &bytes).unwrap();
        first.bytes = Some(bytes.clone().into());
        first.external = Some(photo_catalog::xmp::parse(&bytes).unwrap());
        first.choice = batch_xmp::Choice::External;
        let external_id = first.source.photo.id.clone();
        let broken = review.rows[1].source.photo.path.with_extension("xmp");
        fs::write(&broken, b"external changed").unwrap();
        let original = review.rows[1].source.photo.clone();
        let mut worker = Worker::default();
        worker.start(Review::Reconcile(review), 0).unwrap();
        let Event::BatchXmpApplied(Ok(outcome)) =
            finish(&mut worker, &mut catalog, &ImageEpochs::default())
        else {
            panic!("reconcile result")
        };
        assert_eq!((worker.last.succeeded, worker.last.failed), (2, 1));
        assert_eq!(catalog.load(&external_id).unwrap().spec, spec);
        assert_eq!(
            catalog.load(&original.id).unwrap().revision,
            original.revision
        );
        assert_eq!(fs::read(&broken).unwrap(), b"external changed");
        assert_eq!(outcome.review.retry_ids(), vec![original.id]);
    }

    /// DB 선택 뒤 취소는 공개를 막고 미시작 revision을 보존하며 pending은 재시작에서 복구된다.
    #[test]
    fn cancellation_preserves_pending_and_unstarted_rows_across_restart() {
        let (dir, mut catalog, original) = fixture(2);
        let ids = original
            .rows
            .iter()
            .map(|r| r.source.photo.id.clone())
            .collect::<Vec<_>>();
        let mut review =
            batch_xmp::inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false)
                .unwrap();
        for row in &mut review.rows {
            row.choice = batch_xmp::Choice::Catalog;
        }
        let mut worker = Worker::default();
        worker.start(Review::Reconcile(review), 0).unwrap();
        let epochs = ImageEpochs::default();
        let (tx, _rx) = mpsc::sync_channel(8);
        assert!(
            worker
                .advance(
                    &mut catalog,
                    &epochs,
                    &Output {
                        tx,
                        wake: Arc::new(|| {})
                    }
                )
                .is_none()
        );
        epochs.files.fetch_add(1, Ordering::Relaxed);
        assert!(matches!(
            finish(&mut worker, &mut catalog, &epochs),
            Event::BatchXmpApplied(Ok(_))
        ));
        assert_eq!(worker.last.cancelled, 2);
        assert!(!worker.resume_sync_allowed());
        for row in &original.rows {
            assert!(!row.source.photo.path.with_extension("xmp").exists());
        }
        assert_eq!(
            catalog.load(&ids[0]).unwrap().revision,
            original.rows[0].source.photo.revision + 1
        );
        assert_eq!(
            catalog.load(&ids[1]).unwrap().revision,
            original.rows[1].source.photo.revision
        );
        drop(catalog);
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let photo = catalog.load(&ids[0]).unwrap();
        assert_eq!(photo.sync_state, "pending");
        assert_eq!(
            catalog.sync_xmp(&photo.id, photo.revision).unwrap().status,
            SyncStatus::Synced
        );
    }

    /// reset과 준비 패닉 뒤에도 이전 결과를 공개하지 않고 새 작업을 진행한다.
    #[test]
    fn reset_and_panic_release_slot_and_preserve_originals() {
        let (_dir, mut catalog, review) = fixture(1);
        let original = review.clone();
        let mut worker = Worker::default();
        worker.start(Review::Rebuild(review), 0).unwrap();
        assert!(worker.start(Review::Rebuild(original.clone()), 0).is_err());
        let job = worker.job.as_mut().unwrap();
        let index = job.queue.pop_front().unwrap();
        job.active = Some((
            index,
            std::thread::spawn(|| panic!("injected XMP preparation failure")),
        ));
        assert!(matches!(
            finish(&mut worker, &mut catalog, &ImageEpochs::default()),
            Event::XmpRebuildApplied(Ok(_))
        ));
        assert_eq!(worker.last.failed, 1);
        worker.start(Review::Rebuild(original.clone()), 0).unwrap();
        let (tx, _rx) = mpsc::sync_channel(8);
        worker.advance(
            &mut catalog,
            &ImageEpochs::default(),
            &Output {
                tx,
                wake: Arc::new(|| {}),
            },
        );
        worker.reset();
        assert!(!worker.busy());
        assert!(
            !original.rows[0]
                .source
                .photo
                .path
                .with_extension("xmp")
                .exists()
        );
        worker.start(Review::Rebuild(original), 0).unwrap();
        finish(&mut worker, &mut catalog, &ImageEpochs::default());
        assert_eq!(worker.last.succeeded, 1);
        assert!(!worker.report().contains(".DNG"));
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use photo_catalog::PhotoMetadata;
    use std::time::{Duration, Instant};

    /// 요청 이후 중간 진행 이벤트를 소비하며 해당 작업의 최종 결과를 기다린다.
    fn wait_applied(worker: &super::super::Worker, rebuild: bool) -> Vec<Photo> {
        loop {
            match worker.events.recv_timeout(Duration::from_secs(30)).unwrap() {
                Event::XmpRebuildApplied(result) if rebuild => return result.unwrap().photos,
                Event::BatchXmpApplied(result) if !rebuild => return result.unwrap().photos,
                Event::XmpApplyProgress(p) => {
                    assert_eq!(p.completed, p.succeeded + p.failed + p.cancelled)
                }
                _ => {}
            }
        }
    }

    /// 실제 writer 루프에서 적용 도중 페이지·저장이 완료되고 취소 세대는 다른 요청으로 풀리지 않는다.
    #[test]
    fn writer_services_commands_between_photos_and_preserves_cancel_generation() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let mut ids = Vec::new();
        for i in 0..24 {
            let raw = dir.path().join(format!("{i}.DNG"));
            fs::write(&raw, format!("original-{i}")).unwrap();
            ids.push(
                catalog
                    .register(&raw, &PhotoMetadata::default())
                    .unwrap()
                    .id,
            );
        }
        let mut review = super::super::super::xmp_rebuild::inventory(
            catalog.xmp_rebuild_sources(Some(&ids)).unwrap(),
            &|| false,
        )
        .unwrap();
        for row in &mut review.rows {
            row.included = true;
        }
        let photo = review.rows.last().unwrap().source.photo.clone();
        drop(catalog);
        let worker = super::super::Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        worker.request(Command::XmpRebuildApply(review)).unwrap();
        loop {
            if matches!(
                worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
                Event::XmpApplyProgress(_)
            ) {
                break;
            }
        }
        let generation = worker.page(0, Filter::default()).unwrap();
        let mut spec = photo.spec;
        spec.set_exposure_ev(2.25);
        worker
            .request(Command::Save(Save {
                journal: None,
                operation: None,
                photo: photo.clone(),
                spec,
                selection: photo.selection.clone(),
            }))
            .unwrap();
        let (mut page, mut saved) = (false, false);
        loop {
            match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Page {
                    generation: actual, ..
                } if actual == generation => page = true,
                Event::Saved(updated) if updated.id == photo.id => {
                    assert_eq!(updated.spec, spec);
                    saved = true;
                }
                Event::XmpRebuildApplied(_) => {
                    panic!("commands must complete before all 24 photos")
                }
                _ => {}
            }
            if page && saved {
                break;
            }
        }
        worker.cancel_file_operation();
        // 다른 파일 요청이 공용 cancel bool을 지워도 독립 세대의 취소는 유지한다.
        worker
            .request(Command::XmpRebuildInventory(
                super::super::super::xmp_rebuild::Scope::Selected(ids),
            ))
            .unwrap();
        let photos = wait_applied(&worker, true);
        assert!(!photos.is_empty());
        worker.request(Command::Shutdown(None)).unwrap();
        while !matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Stopped
        ) {}
        assert_eq!(
            Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
            spec
        );
    }

    /// 실제 종료/복원 명령이 준비를 회수하며 새 카탈로그 뒤에 이전 결과를 공개하지 않는다.
    #[test]
    fn shutdown_and_restore_reclaim_active_xmp_job() {
        for restore in [false, true] {
            let (dir, catalog, review) = super::tests::fixture(8);
            let old_db = dir.path().join("catalog.sqlite");
            let ids = review
                .rows
                .iter()
                .map(|r| r.source.photo.id.clone())
                .collect::<Vec<_>>();
            drop(catalog);
            let fresh = Catalog::open(&dir.path().join("fresh.sqlite")).unwrap();
            let backup = dir.path().join("backup.sqlite");
            fresh.backup(&backup).unwrap();
            drop(fresh);
            let worker = super::super::Worker::start(old_db.clone(), Arc::new(|| {}));
            while !matches!(
                worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
                Event::Page { .. }
            ) {}
            worker.request(Command::XmpRebuildApply(review)).unwrap();
            while !matches!(
                worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
                Event::XmpApplyProgress(_)
            ) {}
            if restore {
                let destination = dir.path().join("restored.sqlite");
                worker
                    .request(Command::Restore {
                        source: backup,
                        destination: destination.clone(),
                    })
                    .unwrap();
                loop {
                    match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                        Event::Restored(path) => {
                            assert_eq!(path, destination);
                            break;
                        }
                        Event::Error { message, .. } => panic!("{message}"),
                        _ => {}
                    }
                }
                let generation = worker.page(0, Filter::default()).unwrap();
                loop {
                    match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                        Event::XmpApplyProgress(_) | Event::XmpRebuildApplied(_) => {
                            panic!("old catalog result after restore")
                        }
                        Event::Page {
                            generation: actual,
                            photos,
                            ..
                        } if actual == generation => {
                            assert!(photos.is_empty());
                            break;
                        }
                        _ => {}
                    }
                }
            }
            worker.request(Command::Shutdown(None)).unwrap();
            while !matches!(
                worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
                Event::Stopped
            ) {}
            let catalog = Catalog::open(&old_db).unwrap();
            assert!(ids.iter().all(|id| catalog.load(id).unwrap().revision == 1));
            assert!(worker.command_report().contains("xmp_apply active=0"));
        }
    }

    /// 실제13RAW의 재구축/외부 정합 후 원문·DB·재시작과 원본 SHA256을 대조한다.
    #[test]
    #[ignore = "실제 RAW 13종 일괄 적용/원본 보존"]
    fn actual_raw_incremental_xmp_probe() {
        use sha2::{Digest, Sha256};
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
        let mut names: Vec<_> = include_str!("../../../../assets/test-raw/manifest.toml")
            .lines()
            .filter_map(|line| line.strip_prefix("file = \"")?.strip_suffix('"'))
            .filter(|name| *name != "Nikon_Z8_high_efficiency.NEF")
            .collect();
        names.push("Sony_A4_owner_sample.ARW");
        assert_eq!(names.len(), 13);
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let mut hashes = Vec::new();
        for name in &names {
            let path = dir.path().join(name);
            fs::copy(root.join(name), &path).unwrap();
            hashes.push((path.clone(), Sha256::digest(fs::read(&path).unwrap())));
            let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
            let mut spec = photo.spec;
            spec.set_exposure_ev(0.75);
            catalog
                .save(&photo.id, photo.revision, &spec, &photo.selection)
                .unwrap();
        }
        let mut review = super::super::super::xmp_rebuild::inventory(
            catalog.xmp_rebuild_sources(None).unwrap(),
            &|| false,
        )
        .unwrap();
        for row in &mut review.rows {
            row.included = true;
        }
        let mut worker = Worker::default();
        let epochs = ImageEpochs::default();
        worker.start(Review::Rebuild(review), 0).unwrap();
        let Event::XmpRebuildApplied(Ok(outcome)) =
            super::tests::finish(&mut worker, &mut catalog, &epochs)
        else {
            panic!("rebuild")
        };
        assert_eq!(worker.last.succeeded, 13);
        let ids = outcome
            .photos
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>();
        for photo in &outcome.photos {
            let bytes = fs::read(photo.path.with_extension("xmp")).unwrap();
            let state = photo_catalog::xmp::parse(&bytes).unwrap();
            assert_eq!(state.spec, photo.spec);
        }
        let mut review = super::super::super::batch_xmp::inventory(
            catalog.xmp_review_sources(Some(&ids)).unwrap(),
            &|| false,
        )
        .unwrap();
        for (i, row) in review.rows.iter_mut().enumerate() {
            row.choice = if i % 2 == 0 {
                super::super::super::batch_xmp::Choice::External
            } else {
                super::super::super::batch_xmp::Choice::Catalog
            };
        }
        worker.start(Review::Reconcile(review), 0).unwrap();
        let Event::BatchXmpApplied(Ok(outcome)) =
            super::tests::finish(&mut worker, &mut catalog, &epochs)
        else {
            panic!("reconcile")
        };
        assert_eq!(worker.last.succeeded, 13);
        drop(catalog);
        let catalog = Catalog::open(&db).unwrap();
        for photo in outcome.photos {
            let stored = catalog.load(&photo.id).unwrap();
            let state =
                photo_catalog::xmp::parse(&fs::read(photo.path.with_extension("xmp")).unwrap())
                    .unwrap();
            assert_eq!(state.spec, stored.spec);
            assert_eq!(state.selection, stored.selection);
            assert_eq!(stored.sync_state, "synced");
        }
        for (path, hash) in hashes {
            assert_eq!(Sha256::digest(fs::read(path).unwrap()), hash);
        }
        println!(
            "actual_raw_incremental_xmp files=13 rebuild=13 reconcile=13 original_sha256=equal {}",
            worker.report()
        );
    }

    /// 기존1만 파일 조건에서 사진별 적용과 중간 DB 페이지 응답을 함께 계측한다.
    #[test]
    #[ignore = "release 1만 XMP 사진별 적용 측정"]
    fn ten_thousand_incremental_xmp_probe() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        for index in 0usize..10_000 {
            let folder = dir.path().join(format!("{:03}", index / 100));
            fs::create_dir_all(&folder).unwrap();
            let raw = folder.join(format!("IMG_{index:05}.DNG"));
            fs::write(&raw, index.to_le_bytes()).unwrap();
            catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        }
        let mut review = super::super::super::xmp_rebuild::inventory(
            catalog.xmp_rebuild_sources(None).unwrap(),
            &|| false,
        )
        .unwrap();
        for row in &mut review.rows {
            row.included = true;
        }
        let mut worker = Worker::default();
        worker.start(Review::Rebuild(review), 0).unwrap();
        let epochs = ImageEpochs::default();
        let (tx, rx) = mpsc::sync_channel(8);
        let output = Output {
            tx,
            wake: Arc::new(|| {}),
        };
        let started = Instant::now();
        let mut page_ms = Vec::new();
        let mut previous = 0;
        let outcome = loop {
            let event = worker.advance(&mut catalog, &epochs, &output);
            while rx.try_recv().is_ok() {}
            if worker.last.completed != previous && worker.last.completed.is_multiple_of(100) {
                previous = worker.last.completed;
                let now = Instant::now();
                assert_eq!(
                    catalog
                        .search(&Filter::default(), 0, 100)
                        .unwrap()
                        .photos
                        .len(),
                    100
                );
                page_ms.push(now.elapsed().as_secs_f64() * 1000.);
            }
            if let Some(Event::XmpRebuildApplied(result)) = event {
                break result.unwrap();
            }
            if worker.waiting() {
                std::thread::park_timeout(Duration::from_millis(10));
            }
            assert!(started.elapsed() < Duration::from_secs(300));
        };
        let elapsed = started.elapsed().as_secs_f64();
        assert_eq!(worker.last.succeeded, 10_000);
        assert_eq!(outcome.photos.len(), 10_000);
        for photo in &outcome.photos {
            let state =
                photo_catalog::xmp::parse(&fs::read(photo.path.with_extension("xmp")).unwrap())
                    .unwrap();
            assert_eq!(state.spec, photo.spec);
            assert_eq!(state.selection, photo.selection);
            assert_eq!(catalog.load(&photo.id).unwrap().revision, photo.revision);
        }
        page_ms.sort_by(f64::total_cmp);
        println!(
            "xmp_incremental_10k apply_s={elapsed:.3} pages={} page_p95_ms={:.3} page_max_ms={:.3} {}",
            page_ms.len(),
            page_ms[94],
            page_ms[99],
            worker.report()
        );
        // 최신 파일을 다시 정합 검토하고 명시 카탈로그 선택의 사진별 경로도 전수 대조한다.
        let ids = outcome
            .photos
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>();
        let mut review = super::super::super::batch_xmp::inventory(
            catalog.xmp_review_sources(Some(&ids)).unwrap(),
            &|| false,
        )
        .unwrap();
        for row in &mut review.rows {
            row.choice = super::super::super::batch_xmp::Choice::Catalog;
        }
        worker.start(Review::Reconcile(review), 0).unwrap();
        let started = Instant::now();
        loop {
            let event = worker.advance(&mut catalog, &epochs, &output);
            while rx.try_recv().is_ok() {}
            if let Some(Event::BatchXmpApplied(result)) = event {
                assert_eq!(result.unwrap().photos.len(), 10_000);
                break;
            }
            if worker.waiting() {
                std::thread::park_timeout(Duration::from_millis(10));
            }
            assert!(started.elapsed() < Duration::from_secs(300));
        }
        assert_eq!(worker.last.succeeded, 10_000);
        println!(
            "xmp_incremental_reconcile_10k apply_s={:.3} {}",
            started.elapsed().as_secs_f64(),
            worker.report()
        );
        // 전체 1만 장은 성공하지만 한 장 추가 후에는 부분 검토를 반환하지 않는다.
        let extra = dir.path().join("extra.DNG");
        fs::write(&extra, b"extra raw").unwrap();
        let extra = catalog.register(&extra, &PhotoMetadata::default()).unwrap();
        assert!(
            catalog
                .xmp_rebuild_sources(None)
                .unwrap_err()
                .to_string()
                .contains("10,000")
        );
        let mut too_many = ids.clone();
        too_many.push(extra.id);
        assert!(
            catalog
                .xmp_review_sources(Some(&too_many))
                .unwrap_err()
                .to_string()
                .contains("10,000")
        );
        // 범위 축소 뒤 정상 재검토와 기존 편집을 다시 확인한다.
        assert_eq!(
            catalog
                .xmp_rebuild_sources(Some(&ids[..100]))
                .unwrap()
                .len(),
            100
        );
        assert!(ids.iter().all(|id| catalog.load(id).unwrap().revision == 1));
    }
}
