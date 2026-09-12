//! 최신 요청 한 개와 완료 한 개로 제한한 GPU 미리보기 작업자. 표시 출력은 별도 복사한다.
use crate::render::OpenPhoto;
use photo_core::{edit::EditSpec, raw_frame::RawFrame};
use photo_gpu::{DevelopPipeline, GpuContext, Tile};
use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Instant,
};

/// 파일 경로는 내부 식별에만 사용하고 측정 기록에는 포함하지 않는다.
pub struct Request {
    pub generation: u64,
    pub path: PathBuf,
    pub frame: Arc<RawFrame>,
    pub spec: EditSpec,
    pub width: u32,
    pub viewport: Option<Tile>,
    pub retained_bytes: u64,
    pub queued: Instant,
    pub input: Option<Instant>,
}

/// 완료된 명세와 대기/계산/복사 시간을 함께 공개한다.
pub struct Reply {
    pub generation: u64,
    pub result: Result<OpenPhoto, String>,
    pub queue_ms: f64,
    pub work_ms: f64,
    pub copy_ms: f64,
    pub queued: Instant,
    pub input: Option<Instant>,
}

#[derive(Default)]
struct Slots {
    pending: Option<Request>,
    completed: Option<Reply>,
    purge: bool,
}
struct Shared {
    slots: Mutex<Slots>,
    ready: Condvar,
    generation: AtomicU64,
    stop: AtomicBool,
    finished: AtomicBool,
}

/// UI는 요청을 교체하고 결과만 받는다. 정상 창 종료는 stopped 알림 뒤 스레드를 회수한다.
pub struct Worker {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Worker {
    /// 장치 핸들을 공유하지만 파이프라인/가변 사진 자원은 작업 스레드만 소유한다.
    pub fn start(ctx: GpuContext, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let shared = Arc::new(Shared {
            slots: Mutex::new(Slots::default()),
            ready: Condvar::new(),
            generation: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        });
        let state = shared.clone();
        let thread = std::thread::spawn(move || {
            let mut photo: Option<OpenPhoto> = None;
            let mut pipeline = None;
            loop {
                let request = {
                    let mut slots = state.slots.lock().unwrap_or_else(|e| e.into_inner());
                    while slots.pending.is_none()
                        && !slots.purge
                        && !state.stop.load(Ordering::Acquire)
                    {
                        slots = state.ready.wait(slots).unwrap_or_else(|e| e.into_inner());
                    }
                    if state.stop.load(Ordering::Acquire) {
                        break;
                    }
                    if slots.purge {
                        slots.purge = false;
                        None
                    } else {
                        slots.pending.take()
                    }
                };
                let Some(request) = request else {
                    photo = None;
                    continue;
                };
                let cancelled = || {
                    state.stop.load(Ordering::Acquire)
                        || state.generation.load(Ordering::Acquire) != request.generation
                };
                let queue_ms = request.queued.elapsed().as_secs_f64() * 1000.0;
                let started = Instant::now();
                let mut copy_ms = 0.0;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if cancelled() {
                        return Err("미리보기 요청 취소됨".into());
                    }
                    let pipeline = pipeline.get_or_insert_with(|| DevelopPipeline::new(&ctx));
                    if photo.as_ref().is_none_or(|p| {
                        !Arc::ptr_eq(&p.frame, &request.frame) || p.path != request.path
                    }) {
                        photo = None;
                        photo = Some(OpenPhoto::build(
                            &ctx,
                            pipeline,
                            request.path.clone(),
                            request.frame.clone(),
                            request.width.min(1600),
                        )?);
                    }
                    let p = photo.as_mut().unwrap();
                    p.built_for_width = request.width;
                    p.requested_viewport = request.viewport;
                    if request.retained_bytes > 192 * 1024 * 1024 {
                        return Err("표시 중인 미리보기 자원 예산을 넘었습니다.".into());
                    }
                    p.render_cancellable(&ctx, pipeline, &request.spec, &cancelled)?;
                    if cancelled() {
                        return Err("미리보기 요청 취소됨".into());
                    }
                    if p.targets.resident_byte_size()
                        + request.retained_bytes
                        + p.targets.output_byte_size()
                        > 768 * 1024 * 1024
                    {
                        return Err("미리보기 공개 자원 예산(768MiB)을 넘었습니다.".into());
                    }
                    let copy = Instant::now();
                    let output = p.snapshot(&ctx, pipeline)?;
                    copy_ms = copy.elapsed().as_secs_f64() * 1000.0;
                    Ok(output)
                }))
                .unwrap_or_else(|_| {
                    Err("미리보기 GPU 작업 실패. 다시 보정하거나 사진을 다시 여세요.".into())
                });
                let work_ms = started.elapsed().as_secs_f64() * 1000.0 - copy_ms;
                if result.is_err() && !cancelled() {
                    photo = None;
                }
                let mut slots = state.slots.lock().unwrap_or_else(|e| e.into_inner());
                if !cancelled() {
                    slots.completed = Some(Reply {
                        generation: request.generation,
                        result,
                        queue_ms,
                        work_ms,
                        copy_ms,
                        queued: request.queued,
                        input: request.input,
                    });
                    drop(slots);
                    wake();
                }
            }
            drop(photo);
            drop(pipeline);
            drop(ctx);
            state.finished.store(true, Ordering::Release);
            wake();
        });
        Self {
            shared,
            thread: Some(thread),
        }
    }

    /// 대기열을 늘리지 않고 최신 요청으로 교체한다. 이전 완료 결과도 동시에 폐기한다.
    pub fn submit(&self, request: Request) {
        let mut slots = self.shared.slots.lock().unwrap_or_else(|e| e.into_inner());
        self.shared
            .generation
            .store(request.generation, Ordering::Release);
        slots.completed = None;
        slots.pending = Some(request);
        self.shared.ready.notify_one();
    }

    /// 사진/카탈로그가 바뀌면 진행·대기·완료 결과를 모두 무효화한다.
    pub fn invalidate(&self, generation: u64) {
        let mut slots = self.shared.slots.lock().unwrap_or_else(|e| e.into_inner());
        self.shared.generation.store(generation, Ordering::Release);
        slots.pending = None;
        slots.completed = None;
        slots.purge = true;
        self.shared.ready.notify_one();
    }

    /// UI는 중단만 요청하고 완료 알림까지 이벤트 처리를 계속한다.
    pub fn stop(&self) {
        let mut slots = self.shared.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.pending = None;
        slots.completed = None;
        self.shared.stop.store(true, Ordering::Release);
        self.shared.ready.notify_one();
    }

    /// 작업자 소유의 GPU 자원이 모두 정리됐는지 확인한다.
    pub fn stopped(&self) -> bool {
        self.shared.finished.load(Ordering::Acquire)
    }

    /// UI 프레임에서 대기 없이 가장 최근 완료 결과를 가져온다.
    pub fn poll(&self) -> Option<Reply> {
        self.shared
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .completed
            .take()
    }
}
impl Drop for Worker {
    /// 창에서는 stopped 알림 후 폐기한다. 헤드리스 소유자도 스레드 종료 전에 장치를 파괴하지 않는다.
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// 작은 합성 사진에 디테일을 켠 실제 작업 요청을 만든다.
    fn request(frame: &Arc<RawFrame>, generation: u64, ev: f32) -> Request {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(ev);
        spec.set_denoise(photo_core::denoise::Denoise::new([0.4, 0.3, 0.5]).unwrap());
        spec.set_sharpen(photo_core::sharpen::Sharpen::new([0.8, 3.0, 0.01]).unwrap());
        Request {
            generation,
            path: "worker-test.raw".into(),
            frame: frame.clone(),
            spec,
            width: 96,
            viewport: None,
            retained_bytes: 0,
            queued: Instant::now(),
            input: None,
        }
    }

    /// UI는 대기하지 않지만 검사는 제한 시간 안에 작업 완료를 기다린다.
    fn receive(worker: &Worker) -> Reply {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(reply) = worker.poll() {
                return reply;
            }
            assert!(Instant::now() < deadline, "GPU worker 시간 제한");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// 연속 입력·불변 출력·최신 세대·실패 후 복구·카탈로그 무효화를 실제 GPU로 확인한다.
    #[test]
    fn latest_requests_publish_immutable_pixels_and_recover() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let pipeline = DevelopPipeline::new(&ctx);
        let frame = crate::detail_tests::frame(96, 64);
        let wakes = Arc::new(AtomicU64::new(0));
        let count = wakes.clone();
        let worker = Worker::start(
            ctx.clone(),
            Arc::new(move || {
                count.fetch_add(1, Ordering::Relaxed);
            }),
        );
        worker.submit(request(&frame, 1, 0.0));
        let first = receive(&worker).result.unwrap();
        let before = pipeline.read_frame(&ctx, &first.targets).unwrap();
        assert!(
            first.targets.resident_byte_size()
                <= first.targets.output_byte_size() + 2 * first.targets.tile_count() as u64
        );
        assert!(
            pipeline
                .render_frame(
                    &ctx,
                    &frame.metadata,
                    first.params(&EditSpec::neutral()),
                    &first.targets
                )
                .is_err()
        );
        for generation in 2..=101 {
            worker.submit(request(&frame, generation, 0.5));
        }
        let latest = receive(&worker);
        assert_eq!(latest.generation, 101);
        let latest = latest.result.unwrap();
        assert_eq!(
            before,
            pipeline.read_frame(&ctx, &first.targets).unwrap(),
            "공개된 출력이 바뀌었다"
        );
        let expected = request(&frame, 102, 0.5);
        let mut reference =
            OpenPhoto::build(&ctx, &pipeline, expected.path, frame.clone(), 96).unwrap();
        reference.render(&ctx, &pipeline, &expected.spec).unwrap();
        assert_eq!(
            pipeline.read_frame(&ctx, &latest.targets).unwrap(),
            pipeline.read_frame(&ctx, &reference.targets).unwrap()
        );
        let mut rejected = request(&frame, 102, 0.0);
        rejected.retained_bytes = 193 * 1024 * 1024;
        worker.submit(rejected);
        assert!(receive(&worker).result.is_err());
        worker.submit(request(&frame, 103, -0.25));
        assert!(receive(&worker).result.is_ok());
        worker.submit(request(&frame, 104, 0.0));
        worker.invalidate(105);
        std::thread::sleep(Duration::from_millis(30));
        assert!(worker.poll().is_none());
        assert!(wakes.load(Ordering::Relaxed) > 0);
    }
}

/// 실제 사진과 60MP에서 입력 큐 비용·최종 품질·팬/재방문·자원/종료를 release로 측정한다.
#[cfg(all(test, feature = "libraw"))]
#[test]
#[ignore = "로드맵 34 실제 RAW/60MP 연속 GPU 요청 release 검증"]
fn async_preview_real_raw_probe() {
    use std::time::Duration;
    let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
    let worker = Worker::start(ctx.clone(), Arc::new(|| {}));
    let reference_pipeline = DevelopPipeline::new(&ctx);
    let mut generation = 0u64;
    let mut previous: Option<OpenPhoto> = None;
    let mut revisit: Option<Arc<RawFrame>> = None;
    for name in [
        "DJI_FC6310.DNG",
        "Sony_A4_owner_sample.ARW",
        "synthetic-60mp",
        "DJI-revisit",
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw")
            .join(name);
        let frame = if name == "synthetic-60mp" {
            crate::detail_tests::frame(10000, 6000)
        } else if name == "DJI-revisit" {
            revisit.as_ref().unwrap().clone()
        } else {
            Arc::new(crate::decode(&path).unwrap())
        };
        if name == "DJI_FC6310.DNG" {
            revisit = Some(frame.clone());
        }
        let mut spec = EditSpec::neutral();
        spec.set_denoise(photo_core::denoise::Denoise::new([0.4, 0.3, 0.6]).unwrap());
        spec.set_sharpen(photo_core::sharpen::Sharpen::new([0.8, 3.0, 0.01]).unwrap());
        let mut submit_ms = Vec::new();
        for iteration in 0..24 {
            spec.set_exposure_ev(iteration as f32 * 0.01);
            spec.set_denoise(
                photo_core::denoise::Denoise::new([0.3 + iteration as f32 * 0.005, 0.3, 0.6])
                    .unwrap(),
            );
            generation += 1;
            let started = Instant::now();
            worker.submit(Request {
                generation,
                path: path.clone(),
                frame: frame.clone(),
                spec,
                width: 1000,
                viewport: None,
                retained_bytes: previous
                    .as_ref()
                    .map_or(0, |p| p.targets.resident_byte_size()),
                queued: Instant::now(),
                input: None,
            });
            submit_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            std::thread::sleep(Duration::from_millis(4));
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        let reply = loop {
            if let Some(reply) = worker.poll() {
                break reply;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(reply.generation, generation);
        let elapsed = reply.queued.elapsed().as_secs_f64() * 1000.0;
        let photo = reply.result.unwrap();
        assert_eq!(photo.rendered_spec, Some(spec));
        submit_ms.sort_by(f64::total_cmp);
        println!(
            "async_probe name={name} submit_p95_ms={:.3} settle_ms={elapsed:.3} queue_ms={:.3} work_ms={:.3} copy_ms={:.3} size={}x{} display_bytes={}",
            submit_ms[22],
            reply.queue_ms,
            reply.work_ms,
            reply.copy_ms,
            photo.plan.out_width(),
            photo.plan.out_height(),
            photo.targets.resident_byte_size()
        );
        assert!(submit_ms[22] < 16.0);
        assert!(photo.plan.out_width() >= 800);
        let mut reference =
            OpenPhoto::build(&ctx, &reference_pipeline, path.clone(), frame.clone(), 1000).unwrap();
        reference.render(&ctx, &reference_pipeline, &spec).unwrap();
        assert_eq!(
            reference_pipeline.read_frame(&ctx, &photo.targets).unwrap(),
            reference_pipeline
                .read_frame(&ctx, &reference.targets)
                .unwrap()
        );
        drop(reference);
        // 100% 가시 영역을 이동한 뒤에도 요청한 타일의 완성 결과만 공개한다.
        for x in [0, 512] {
            generation += 1;
            worker.submit(Request {
                generation,
                path: path.clone(),
                frame: frame.clone(),
                spec,
                width: frame.metadata.active_area.width,
                viewport: Some(Tile {
                    x,
                    y: 0,
                    width: 512,
                    height: 512,
                }),
                retained_bytes: photo.targets.resident_byte_size(),
                queued: Instant::now(),
                input: None,
            });
            let native = loop {
                if let Some(reply) = worker.poll() {
                    break reply;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            };
            assert_eq!(native.generation, generation);
            let native = native.result.unwrap();
            assert_eq!(native.plan.scale(), 1);
            assert_eq!(native.targets.tile_count(), 1);
        }
        previous = Some(photo);
    }
    worker.stop();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !worker.stopped() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
}
