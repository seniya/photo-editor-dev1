//! 히스토그램·카메라 색감의 제한 GPU 작업자. 정본 DB는 writer에 남긴다.
use super::*;
use std::time::Instant;

const SENSOR_BUDGET: u64 = 384 * 1024 * 1024;

#[derive(Clone)]
pub(super) enum Job {
    Histogram {
        generation: u64,
        path: PathBuf,
        frame: Arc<RawFrame>,
        spec: Box<EditSpec>,
    },
    Camera {
        generation: u64,
        photo: Box<Photo>,
        frame: Arc<RawFrame>,
    },
}
impl Job {
    /// 종류별 슬롯과 공정성 순서에 사용하는 고정 인덱스다.
    fn kind(&self) -> usize {
        match self {
            Self::Histogram { .. } => 0,
            Self::Camera { .. } => 1,
        }
    }
    /// 같은 Arc 센서는 대기·활성 사이 중복 예약하지 않는다.
    fn frame(&self) -> &Arc<RawFrame> {
        match self {
            Self::Histogram { frame, .. } | Self::Camera { frame, .. } => frame,
        }
    }
    /// 실패도 요청 식별자를 유지해 UI가 이전 결과를 걸러낸다.
    fn failure(&self, message: String) -> Event {
        match self {
            Self::Histogram {
                generation,
                path,
                spec,
                ..
            } => Event::Histogram {
                generation: *generation,
                path: path.clone(),
                spec: **spec,
                result: Err(message),
                sample: None,
            },
            Self::Camera {
                generation, photo, ..
            } => Event::CameraMatched {
                generation: *generation,
                id: photo.id.clone(),
                revision: photo.revision,
                result: Err(message),
            },
        }
    }
    /// 프레임·명세만 사용하며 계산 중 SQLite를 열거나 편집을 쓰지 않는다.
    fn run(&self, renderer: &mut super::super::render::ThumbnailRenderer) -> Event {
        match self {
            Self::Histogram {
                generation,
                path,
                frame,
                spec,
            } => {
                // 구도 중립의 방향 적용 표본을 한 번 만들고 결과 히스토그램은 CPU 구도로 집계한다.
                let mut sample = None;
                let result = renderer
                    .finish_sized(
                        Thumb::Sensor {
                            frame: frame.clone(),
                            spec: crate::view::crop_display_spec(spec),
                        },
                        512,
                    )
                    .and_then(|image| {
                        let (rgba, _, _) =
                            photo_core::geometry::Geometry::new(image.width, image.height, spec)
                                .apply(image.rgba.clone(), image.width, image.height)
                                .ok_or_else(|| "히스토그램 구도 오류".to_owned())?;
                        let histogram = photo_core::histogram::Histogram::from_rgba(&rgba)
                            .ok_or_else(|| "히스토그램 픽셀 오류".to_owned())?;
                        sample = Some(crate::composition::sample(crate::library::Pixels {
                            width: image.width,
                            height: image.height,
                            rgba: image.rgba,
                        }));
                        Ok(histogram)
                    });
                Event::Histogram {
                    generation: *generation,
                    path: path.clone(),
                    spec: **spec,
                    result: result.map(Box::new),
                    sample,
                }
            }
            Self::Camera {
                generation,
                photo,
                frame,
            } => Event::CameraMatched {
                generation: *generation,
                id: photo.id.clone(),
                revision: photo.revision,
                result: match_camera_input(renderer, photo, frame.clone()),
            },
        }
    }
}

struct Pending {
    job: Job,
    queued: Instant,
    source: u64,
    cancel: u64,
}
struct Active {
    input: Pending,
    task: std::thread::JoinHandle<(super::super::render::ThumbnailRenderer, Event, f64)>,
}

#[derive(Default)]
pub(super) struct Worker {
    environment: Option<String>,
    peak_bytes: u64,
    pending: [Option<Pending>; 2],
    active: Option<Active>,
    renderer: Option<super::super::render::ThumbnailRenderer>,
    next: usize,
    counts: [u64; 5],
    queue_ms: f64,
    work_ms: f64,
}
impl Worker {
    /// 활성·대기·추가 입력의 고유 센서 페이로드만 합산한다.
    fn bytes(&self, replacement: Option<&Job>) -> u64 {
        let mut frames = Vec::new();
        if let Some(active) = &self.active {
            frames.push(active.input.job.frame());
        }
        for (kind, pending) in self.pending.iter().enumerate() {
            if replacement.is_none_or(|job| job.kind() != kind)
                && let Some(pending) = pending
            {
                frames.push(pending.job.frame());
            }
        }
        if let Some(job) = replacement {
            frames.push(job.frame());
        }
        let mut unique = Vec::new();
        let mut bytes = 0;
        for frame in frames {
            let pointer = Arc::as_ptr(frame);
            if !unique.contains(&pointer) {
                unique.push(pointer);
                bytes += std::mem::size_of_val(frame.data()) as u64;
            }
        }
        bytes
    }
    /// 종류당 최신 한 건만 보관하며 센서 상한을 넘으면 현재 요청만 거절한다.
    pub fn submit(&mut self, job: Job, source: u64, cancel: u64, output: &Output) {
        self.submit_limited(job, source, cancel, output, SENSOR_BUDGET);
    }

    /// 실제 접수 경로의 바이트 상한은 작은 센서 회귀에서도 같은 방식으로 검증한다.
    fn submit_limited(&mut self, job: Job, source: u64, cancel: u64, output: &Output, budget: u64) {
        if self.bytes(Some(&job)) > budget {
            self.counts[2] = self.counts[2].saturating_add(1);
            output.send(
                job.failure(
                    "분석 센서 보유 예산을 넘었습니다. 현재 계산 뒤 다시 시도하세요.".into(),
                ),
            );
            return;
        }
        let kind = job.kind();
        if let Some(previous) = self.pending[kind].take() {
            self.counts[3] = self.counts[3].saturating_add(1);
            output.send(
                previous
                    .job
                    .failure("더 최신 분석 요청으로 대체했습니다.".into()),
            );
        }
        self.peak_bytes = self.peak_bytes.max(self.bytes(Some(&job)));
        self.pending[kind] = Some(Pending {
            job,
            source,
            cancel,
            queued: Instant::now(),
        });
    }
    /// 내비게이션·취소 세대가 바뀐 입력은 DB/화면에 공개하지 않는다.
    fn current(input: &Pending, epochs: &ImageEpochs) -> bool {
        input.source == *epochs.sources.lock().unwrap()
            && input.cancel == epochs.analysis.load(Ordering::Relaxed)
    }
    /// 완료된 계산만 회수하고 종류를 번갈아 선택해 명시 색감 요청에 진행 기회를 준다.
    pub fn advance(&mut self, catalog: &mut Catalog, epochs: &ImageEpochs, output: &Output) {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.task.is_finished())
        {
            let active = self.active.take().unwrap();
            let result = active.task.join();
            let event = match result {
                Ok((renderer, event, ms)) => {
                    self.environment = Some(renderer.environment());
                    self.renderer = Some(renderer);
                    self.work_ms = ms;
                    event
                }
                Err(_) => active
                    .input
                    .job
                    .failure("분석 작업자가 비정상 종료했습니다. 다시 시도하세요.".into()),
            };
            let valid = Self::current(&active.input, epochs)
                && match &active.input.job {
                    Job::Camera { photo, .. } => {
                        validate_source(catalog, photo).is_ok()
                            && catalog.load(&photo.id).is_ok_and(|live| {
                                live.revision == photo.revision
                                    && live.path == photo.path
                                    && live.online
                            })
                    }
                    _ => true,
                };
            if valid {
                let failed = matches!(
                    &event,
                    Event::Histogram { result: Err(_), .. }
                        | Event::CameraMatched { result: Err(_), .. }
                );
                self.counts[1] = self.counts[1].saturating_add(1);
                self.counts[2] = self.counts[2].saturating_add(u64::from(failed));
                output.send(event);
            } else {
                self.counts[4] = self.counts[4].saturating_add(1);
                output.send(
                    active
                        .input
                        .job
                        .failure("분석 중 사진·편집 또는 취소 상태가 바뀌었습니다.".into()),
                );
            }
        }
        for pending in &mut self.pending {
            if pending
                .as_ref()
                .is_some_and(|input| !Self::current(input, epochs))
            {
                self.counts[4] = self.counts[4].saturating_add(1);
                output.send(
                    pending
                        .take()
                        .unwrap()
                        .job
                        .failure("이전 분석 요청을 취소했습니다.".into()),
                );
            }
        }
        if self.active.is_some() {
            return;
        }
        let kind = if self.pending[self.next].is_some() {
            self.next
        } else {
            1 - self.next
        };
        if let Some(input) = self.pending[kind].take() {
            self.next = 1 - kind;
            self.queue_ms = input.queued.elapsed().as_secs_f64() * 1000.;
            self.counts[0] = self.counts[0].saturating_add(1);
            let mut renderer = self.renderer.take().unwrap_or_default();
            let job = input.job.clone();
            let wake = output.wake.clone();
            let task = std::thread::spawn(move || {
                let started = Instant::now();
                let event = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    job.run(&mut renderer)
                }))
                .unwrap_or_else(|_| {
                    renderer = Default::default();
                    job.failure("분석 GPU/입력 계산 실패. 다시 시도하세요.".into())
                });
                let ms = started.elapsed().as_secs_f64() * 1000.;
                wake();
                (renderer, event, ms)
            });
            self.active = Some(Active { input, task });
        }
    }
    /// 종료·복원·수동 정리는 센서와 GPU를 회수하고 이전 결과를 버린다.
    pub fn reset(&mut self) {
        self.counts[4] = self.counts[4].saturating_add(
            self.pending.iter().filter(|p| p.is_some()).count() as u64
                + u64::from(self.active.is_some()),
        );
        self.pending = [None, None];
        if let Some(active) = self.active.take() {
            let _ = active.task.join();
        }
        self.renderer = None;
    }
    /// 고정 카운터·논리 센서와 실제 어댑터를 경로 없이 보고한다.
    pub fn report(&self) -> String {
        format!(
            "analysis_workload active={} pending_hist={} pending_camera={} started={} completed={} failed={} replaced={} discarded={} sensor_bytes={} sensor_budget={} peak_sensor_bytes={} queue_ms={:.3} work_ms={:.3}; active≤1 pending≤2; not RSS/VRAM/input-to-present\nanalysis_last_gpu={}\n",
            u8::from(self.active.is_some()),
            u8::from(self.pending[0].is_some()),
            u8::from(self.pending[1].is_some()),
            self.counts[0],
            self.counts[1],
            self.counts[2],
            self.counts[3],
            self.counts[4],
            self.bytes(None),
            SENSOR_BUDGET,
            self.peak_bytes,
            self.queue_ms,
            self.work_ms,
            self.environment.as_deref().unwrap_or("GPU 미준비")
        )
    }
}
impl Drop for Worker {
    /// 오류 반환에서도 활성 GPU 호출의 반환을 기다려 자원 수명을 닫는다.
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 작은 센서의 실제 Arc를 포함하는 히스토그램 입력을 만든다.
    fn histogram(generation: u64) -> Job {
        Job::Histogram {
            generation,
            path: "sample.raw".into(),
            frame: crate::gpu_check::sample_frame(16, 12),
            spec: Box::new(EditSpec::neutral()),
        }
    }
    /// 결과를 막지 않는 제한 테스트 큐를 만든다.
    fn output() -> (Output, Receiver<Event>) {
        let (tx, rx) = mpsc::sync_channel(64);
        (
            Output {
                tx,
                wake: Arc::new(|| {}),
            },
            rx,
        )
    }
    /// 계산을 의도적으로 차단해도 같은 writer에서 저장·페이지를 처리할 수 있다.
    #[test]
    fn blocked_analysis_allows_database_commands_and_cancellation_discards_result() {
        let (_dir, db, photo) = super::super::tests::fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        let job = histogram(1);
        let response = job.failure("차단 테스트 완료".into());
        let (release, wait) = mpsc::sync_channel(1);
        let task = std::thread::spawn(move || {
            wait.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            (Default::default(), response, 1.)
        });
        let mut worker = Worker {
            environment: None,
            pending: [None, None],
            renderer: None,
            active: Some(Active {
                input: Pending {
                    job,
                    queued: Instant::now(),
                    source: 0,
                    cancel: 0,
                },
                task,
            }),
            ..Default::default()
        };
        let epochs = ImageEpochs::default();
        let (output, events) = output();
        worker.advance(&mut catalog, &epochs, &output);
        let mut spec = photo.spec;
        spec.set_exposure_ev(1.25);
        catalog
            .save(&photo.id, photo.revision, &spec, &photo.selection)
            .unwrap();
        assert_eq!(
            catalog.search(&Filter::default(), 0, 100).unwrap().photos[0].spec,
            spec
        );
        epochs.analysis.fetch_add(1, Ordering::Relaxed);
        release.send(()).unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while worker.active.is_some() {
            worker.advance(&mut catalog, &epochs, &output);
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(matches!(
            events.try_recv().unwrap(),
            Event::Histogram { result: Err(_), .. }
        ));
        assert_eq!(worker.counts[4], 1);
        assert_eq!(worker.bytes(None), 0);
    }
    /// 수십 요청도 종류별 대기1개이며 교체 센서 Arc는 즉시 해제된다.
    #[test]
    fn latest_slot_releases_replaced_frames_and_respects_budget() {
        let (output, events) = output();
        let mut worker = Worker::default();
        let first = histogram(0);
        let weak = Arc::downgrade(first.frame());
        worker.submit_limited(first, 0, 0, &output, 384);
        worker.submit_limited(histogram(1), 0, 0, &output, 383);
        assert!(weak.upgrade().is_some());
        assert!(matches!(
            events.try_recv().unwrap(),
            Event::Histogram { result: Err(_), .. }
        ));
        for generation in 2..30 {
            worker.submit_limited(histogram(generation), 0, 0, &output, 384);
        }
        assert!(weak.upgrade().is_none());
        assert_eq!(worker.pending.iter().filter(|p| p.is_some()).count(), 1);
        assert_eq!(worker.bytes(None), 384);
        worker.reset();
        assert_eq!(worker.bytes(None), 0);
    }
    /// 같은 센서를 공유하는 두 종류의 요청은 한 페이로드로 세며 취소 세대는 독립적이다.
    #[test]
    fn shared_sensor_is_counted_once_and_file_cancel_is_independent() {
        let (_dir, db, photo) = super::super::tests::fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        let (output, _events) = output();
        let job = histogram(0);
        let frame = job.frame().clone();
        let mut worker = Worker::default();
        worker.submit_limited(job, 0, 0, &output, 384);
        worker.submit_limited(
            Job::Camera {
                generation: 0,
                photo: Box::new(photo),
                frame,
            },
            0,
            0,
            &output,
            384,
        );
        assert_eq!(worker.bytes(None), 384);
        let epochs = ImageEpochs::default();
        epochs.files.fetch_add(1, Ordering::Relaxed);
        assert!(Worker::current(
            worker.pending[0].as_ref().unwrap(),
            &epochs
        ));
        epochs.analysis.fetch_add(1, Ordering::Relaxed);
        worker.advance(&mut catalog, &epochs, &output);
        assert!(worker.active.is_none());
        assert_eq!(worker.counts[4], 2);
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    /// 활성 계산의 패닉 뒤에도 대기 색감에 차례를 주고 종료에서 모든 센서를 회수한다.
    #[test]
    fn panic_recovers_and_camera_turn_precedes_new_histogram() {
        let (_dir, db, photo) = super::super::tests::fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        let frame = crate::gpu_check::sample_frame(16, 12);
        let histogram = Job::Histogram {
            generation: 1,
            path: photo.path.clone(),
            frame: frame.clone(),
            spec: Box::new(photo.spec),
        };
        let active_input = Pending {
            job: histogram.clone(),
            queued: Instant::now(),
            source: 0,
            cancel: 0,
        };
        let task = std::thread::spawn(
            || -> (super::super::super::render::ThumbnailRenderer, Event, f64) {
                panic!("injected analysis panic")
            },
        );
        let mut worker = Worker {
            environment: None,
            pending: [
                Some(Pending {
                    job: histogram,
                    queued: Instant::now(),
                    source: 0,
                    cancel: 0,
                }),
                Some(Pending {
                    job: Job::Camera {
                        generation: 2,
                        photo: Box::new(photo),
                        frame: frame.clone(),
                    },
                    queued: Instant::now(),
                    source: 0,
                    cancel: 0,
                }),
            ],
            active: Some(Active {
                input: active_input,
                task,
            }),
            renderer: None,
            next: 1,
            ..Default::default()
        };
        let (tx, events) = mpsc::sync_channel(8);
        let output = Output {
            tx,
            wake: Arc::new(|| {}),
        };
        let epochs = ImageEpochs::default();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while worker.counts[1] == 0 {
            worker.advance(&mut catalog, &epochs, &output);
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(matches!(
            events.try_recv().unwrap(),
            Event::Histogram { result: Err(_), .. }
        ));
        assert_eq!(worker.active.as_ref().unwrap().input.job.kind(), 1);
        worker.reset();
        assert_eq!(worker.bytes(None), 0);
        assert!(worker.active.is_none());
        assert_eq!(Arc::strong_count(&frame), 1);
    }
}
