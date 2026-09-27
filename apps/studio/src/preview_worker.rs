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
    /// 칠하는 중인 래스터 초안(화면 전용). 명세와 함께 현상에 넘긴다.
    pub mask_draft: Option<crate::mask_grids::PaintDraft>,
    /// 화면 전용 클리핑 표시(J).
    pub clip_overlay: bool,
}

/// 완료된 명세와 대기/계산/복사 시간을 함께 공개한다.
pub struct Reply {
    pub resources: [u64; 5],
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
    progress: Option<(u64, &'static str, Instant)>,
}
struct Shared {
    slots: Mutex<Slots>,
    ready: Condvar,
    generation: AtomicU64,
    stop: AtomicBool,
    finished: AtomicBool,
}

impl Shared {
    /// 현재 세대만 단계를 갱신하며 최초 제출 시각을 유지한다.
    fn phase(&self, generation: u64, phase: &'static str) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((current, label, _)) = &mut slots.progress
            && *current == generation
        {
            *label = phase;
        }
    }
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
                let mut resources = [0; 5];
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if cancelled() {
                        return Err("미리보기 요청 취소됨".into());
                    }
                    if request.retained_bytes > 192 * 1024 * 1024 {
                        return Err("표시 중인 미리보기 자원 예산을 넘었습니다.".into());
                    }
                    state.phase(request.generation, "GPU 준비 중");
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
                    if cancelled() {
                        return Err("미리보기 요청 취소됨".into());
                    }
                    let p = photo.as_mut().unwrap();
                    p.built_for_width = request.width;
                    p.requested_viewport = request.viewport;
                    p.mask_draft = request.mask_draft.clone();
                    p.clip_overlay = request.clip_overlay;
                    state.phase(request.generation, "보정 계산 중");
                    p.render_cancellable(&ctx, pipeline, &request.spec, &cancelled)?;
                    if cancelled() {
                        return Err("미리보기 요청 취소됨".into());
                    }
                    if p.targets.resident_byte_size()
                        + request.retained_bytes
                        + p.targets.output_byte_size()
                        + 2
                        > 768 * 1024 * 1024
                    {
                        return Err("미리보기 공개 자원 예산(768MiB)을 넘었습니다.".into());
                    }
                    state.phase(request.generation, "미리보기 공개 중");
                    let copy = Instant::now();
                    let output = p.snapshot(&ctx, pipeline)?;
                    let cached = p.targets.detail_cache_byte_size();
                    let working = p.targets.output_byte_size();
                    resources = [
                        p.targets
                            .resident_byte_size()
                            .saturating_sub(cached + working),
                        cached,
                        working,
                        request.retained_bytes,
                        output.targets.resident_byte_size(),
                    ];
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
                    slots.progress = None;
                    slots.completed = Some(Reply {
                        resources,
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
        slots.progress = Some((request.generation, "미리보기 대기 중", request.queued));
        slots.pending = Some(request);
        self.shared.ready.notify_one();
    }

    /// 사진/카탈로그가 바뀌면 진행·대기·완료 결과를 모두 무효화한다.
    pub fn invalidate(&self, generation: u64) {
        let mut slots = self.shared.slots.lock().unwrap_or_else(|e| e.into_inner());
        self.shared.generation.store(generation, Ordering::Release);
        slots.pending = None;
        slots.completed = None;
        slots.progress = None;
        slots.purge = true;
        self.shared.ready.notify_one();
    }

    /// UI는 중단만 요청하고 완료 알림까지 이벤트 처리를 계속한다.
    pub fn stop(&self) {
        let mut slots = self.shared.slots.lock().unwrap_or_else(|e| e.into_inner());
        slots.pending = None;
        slots.completed = None;
        slots.progress = None;
        self.shared.stop.store(true, Ordering::Release);
        self.shared.ready.notify_one();
    }

    /// 경로 없는 작업 단계와 대기 포함 경과를 UI가 블로킹 없이 읽는다.
    pub fn progress(&self) -> Option<(&'static str, std::time::Duration)> {
        self.shared
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .progress
            .map(|(_, phase, started)| (phase, started.elapsed()))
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
            mask_draft: None,
            clip_overlay: false,
        }
    }

    /// UI는 대기하지 않지만 검사는 제한 시간 안에 작업 완료를 기다린다.
    pub(super) fn receive(worker: &Worker) -> Reply {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(reply) = worker.poll() {
                return reply;
            }
            assert!(Instant::now() < deadline, "GPU worker 시간 제한");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// 세대 폐기/사전 예산 실패·수동 재준비에서 화면과 저장 명세를 유지한다.
    #[test]
    fn progress_budget_and_manual_recovery_preserve_edits() {
        let Some(ctx) = GpuContext::for_tests() else {
            return;
        };
        let frame = crate::detail_tests::frame(96, 64);
        let worker = Worker::start(ctx.clone(), Arc::new(|| {}));
        let mut over = request(&frame, 1, 0.0);
        over.retained_bytes = 193 * 1024 * 1024;
        worker.submit(over);
        assert!(receive(&worker).result.is_err());
        assert!(worker.progress().is_none());
        worker.submit(request(&frame, 2, 0.0));
        let reply = receive(&worker);
        let resources = reply.resources;
        let first = reply.result.unwrap();
        assert_eq!(resources[4], first.targets.resident_byte_size());
        assert_eq!(resources[3], 0);
        assert!(resources[0] > 0 && resources[1] > 0 && resources[2] > 0);
        assert!(resources.iter().sum::<u64>() <= 768 * 1024 * 1024);
        let pipeline = DevelopPipeline::new(&ctx);
        let pixels = pipeline.read_frame(&ctx, &first.targets).unwrap();
        let mut app = crate::App::new(None);
        app.preview_generation = 2;
        app.preview_source = Some((first.path.clone(), frame));
        app.spec = first.rendered_spec.unwrap();
        let spec = app.spec;
        app.photo = Some(first);
        app.preview_worker = Some(worker);
        app.retry_preview(true);
        assert_eq!(app.spec, spec);
        assert!(app.dirty);
        assert!(app.photo.is_some());
        app.render_if_dirty();
        assert!(app.preview_pending);
        let generation = app.preview_generation;
        app.retry_preview(true);
        assert_eq!(app.preview_generation, generation);
        let deadline = Instant::now() + Duration::from_secs(20);
        while app.preview_pending {
            app.poll_preview();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(app.spec, spec);
        assert_eq!(
            pipeline
                .read_frame(&ctx, &app.photo.as_ref().unwrap().targets)
                .unwrap(),
            pixels
        );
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
    let ui_context = egui::Context::default();
    crate::fonts::install_korean(&ui_context);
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
        generation += 1;
        let cold = Instant::now();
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
            mask_draft: None,
            clip_overlay: false,
        });
        let prepared = tests::receive(&worker);
        println!(
            "async_cold name={name} ready_ms={:.3} work_ms={:.3} copy_ms={:.3}",
            cold.elapsed().as_secs_f64() * 1000.0,
            prepared.work_ms,
            prepared.copy_ms
        );
        previous = Some(prepared.result.unwrap());
        let mut submit_ms = Vec::new();
        let mut ui_ms = Vec::new();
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
                mask_draft: None,
                clip_overlay: false,
            });
            submit_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            let ui_started = Instant::now();
            let mut ui_spec = spec;
            let output = ui_context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events: vec![egui::Event::PointerMoved(egui::pos2(600.0, 350.0))],
                    ..Default::default()
                },
                |ctx| {
                    crate::ui(
                        ctx,
                        &mut ui_spec,
                        &mut String::new(),
                        previous.as_ref(),
                        "보정 반영 중",
                        false,
                        &mut 0,
                        false,
                        true,
                        &mut Default::default(),
                        None,
                    );
                },
            );
            let _ = ui_context.tessellate(output.shapes, output.pixels_per_point);
            if iteration >= 2 {
                ui_ms.push(ui_started.elapsed().as_secs_f64() * 1000.0);
            }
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
        ui_ms.sort_by(f64::total_cmp);
        println!(
            "async_ui_probe name={name} headless_ui_p95_ms={:.3}",
            ui_ms[20]
        );
        assert!(ui_ms[20] < 16.0);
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
        let mut repeated = Vec::new();
        let mut forced = Vec::new();
        for _ in 0..16 {
            let started = Instant::now();
            reference.render(&ctx, &reference_pipeline, &spec).unwrap();
            repeated.push(started.elapsed().as_secs_f64() * 1000.0);
            reference.rendered_spec = None;
            let started = Instant::now();
            reference.render(&ctx, &reference_pipeline, &spec).unwrap();
            forced.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        repeated.sort_by(f64::total_cmp);
        forced.sort_by(f64::total_cmp);
        println!(
            "repeat_probe name={name} skipped_p95_ms={:.6} forced_same_spec_p95_ms={:.3} resident_bytes={}",
            repeated[15],
            forced[15],
            reference.targets.resident_byte_size()
        );
        assert_eq!(
            reference_pipeline
                .read_frame(&ctx, &reference.targets)
                .unwrap(),
            reference_pipeline.read_frame(&ctx, &photo.targets).unwrap()
        );
        drop(reference);
        let mut work = Vec::new();
        let mut copy = Vec::new();
        for step in 0..17 {
            generation += 1;
            let mut hot = spec;
            hot.set_denoise(
                photo_core::denoise::Denoise::new([0.3 + step as f32 * 0.01, 0.3, 0.6]).unwrap(),
            );
            worker.submit(Request {
                generation,
                path: path.clone(),
                frame: frame.clone(),
                spec: hot,
                width: 1000,
                viewport: None,
                retained_bytes: photo.targets.resident_byte_size(),
                queued: Instant::now(),
                input: None,
                mask_draft: None,
                clip_overlay: false,
            });
            let completed = tests::receive(&worker);
            assert_eq!(completed.result.as_ref().unwrap().rendered_spec, Some(hot));
            if step > 0 {
                work.push(completed.work_ms);
                copy.push(completed.copy_ms);
            }
        }
        work.sort_by(f64::total_cmp);
        copy.sort_by(f64::total_cmp);
        println!(
            "async_denoise name={name} work_p95_ms={:.3} copy_p95_ms={:.3}",
            work[15], copy[15]
        );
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
                mask_draft: None,
                clip_overlay: false,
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

/// 실제 소니 RAW의 60초 연속 요청에서 슬롯·완료 세대·상주 메모리·정상 종료를 확인한다.
#[cfg(all(test, feature = "libraw", target_os = "linux"))]
#[test]
#[ignore = "로드맵 34 Linux 실제 소니 RAW 60초 비동기 반복·RSS 검사"]
fn async_preview_sixty_second_soak() {
    use std::time::Duration;
    let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/test-raw/Sony_A4_owner_sample.ARW");
    let frame = Arc::new(crate::decode(&path).unwrap());
    let mut app = crate::App::new(None);
    app.preview_worker = Some(Worker::start(ctx, Arc::new(|| {})));
    app.preview_source = Some((path, frame));
    let started = Instant::now();
    let mut inputs = 0u64;
    let mut completed = 0usize;
    let mut last = None;
    let mut rss = Vec::new();
    app.spec
        .set_sharpen(photo_core::sharpen::Sharpen::new([0.8, 3.0, 0.01]).unwrap());
    while started.elapsed() < Duration::from_secs(60) {
        app.poll_preview();
        let published = app.photo.as_ref().and_then(|p| p.rendered_spec);
        if published != last {
            completed += 1;
            last = published;
        }
        inputs += 1;
        app.spec.set_denoise(
            photo_core::denoise::Denoise::new([0.3 + (inputs % 32) as f32 * 0.005, 0.3, 0.6])
                .unwrap(),
        );
        app.dirty = true;
        app.render_if_dirty();
        if inputs.is_multiple_of(100) && started.elapsed() > Duration::from_secs(5) {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let kb: u64 = status
                .lines()
                .find(|line| line.starts_with("VmRSS:"))
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse()
                .unwrap();
            rss.push(kb);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while app.preview_pending || app.dirty {
        app.poll_preview();
        app.render_if_dirty();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.photo.as_ref().unwrap().rendered_spec, Some(app.spec));
    assert!(completed > 10, "연속 입력 중 완성 결과가 공개되지 않았다");
    assert!(rss.len() >= 10);
    let first = *rss.iter().take(5).max().unwrap();
    let last = *rss.iter().rev().take(5).max().unwrap();
    assert!(
        last <= first + 128 * 1024,
        "RSS 증가: {first} -> {last} KiB"
    );
    println!(
        "async_soak inputs={inputs} submitted={} completed_during_input={completed} rss_first_kib={first} rss_last_kib={last} rss_peak_kib={}",
        app.preview_generation,
        rss.iter().max().unwrap()
    );
    app.preview_worker.as_ref().unwrap().stop();
}
