//! # preview
//!
//! 현상 결과를 **실제 창에 표시**하고 그 경로의 지연을 측정한다.
//!
//! ## 이 도구가 존재하는 이유
//!
//! Phase 0의 파이프라인은 헤드리스 오프스크린으로만 동작했다(ADR-0005). 디스플레이가
//! 없어 창을 띄울 수 없었기 때문이며, 그 결과 **"GPU가 프레임을 만드는 시간"은
//! 측정했지만 "그 프레임이 화면에 도달하는 시간"은 측정하지 못했다.**
//!
//! 그것이 roadmap_01의 R5 리스크이고, [ADR-0006 §4]가 Phase 1 최초 과제로 배치한
//! 항목이다. 이 도구는 그중 **wgpu 서피스 절반**을 검증한다. Tauri WebView 합성은
//! 별도 전제(webkit2gtk)가 필요해 여기서 다루지 않는다.
//!
//! ## 촬영 방향은 적용하지 않는다
//!
//! 이 도구는 센서 좌표계 그대로 표시한다. 세로로 촬영한 사진은 누워 보인다.
//!
//! 이유는 목적이 **표시 경로의 지연 측정**이고, 방향 적용에 서피스 UV 변환과 배치
//! 좌표 변환이 함께 필요해 측정 대상이 아닌 코드가 늘어나기 때문이다. `develop`은
//! 결과 픽셀에 방향을 적용하므로(`photo_core::orientation`) 저장된 PNG는 바로 서 있다.
//!
//! 실제 UI가 서는 시점에 방향은 그 표시 경로에 들어간다.
//!
//! ## 측정하는 것과 측정하지 않는 것
//!
//! - **측정한다**: 프레임 하나를 만들고 서피스에 조립해 표시를 요청할 때까지의 시간.
//!   `Immediate` 표시 모드에서는 이것이 지속 처리량을 뜻한다
//! - **측정하지 않는다**: 스캔아웃까지의 실제 물리 지연. 그것은 외부 계측 장비가
//!   필요하며, 소프트웨어로는 알 수 없다
//!
//! `Fifo`(vsync)로 측정하면 무엇을 재도 화면 주기의 배수가 나온다. 그래서 기본은
//! `Immediate`이며, `--vsync`를 주면 실제 표시 품질을 눈으로 확인할 수 있다.
//!
//! ## 사용법
//!
//! ```text
//! preview <RAW 파일> [--max-width <픽셀>] [--frames <n>] [--vsync] [--hold]
//! ```

use std::process::ExitCode;

/// LibRaw 백엔드 없이 빌드된 경우의 진입점.
#[cfg(not(feature = "libraw"))]
fn main() -> ExitCode {
    eprintln!("이 빌드에는 LibRaw 백엔드가 포함되어 있지 않습니다.");
    eprintln!();
    eprintln!("다음 순서로 다시 빌드하세요:");
    eprintln!("  1) ./scripts/build-libraw.sh");
    eprintln!("  2) cargo run -p preview --features libraw --release -- <RAW 파일>");
    ExitCode::FAILURE
}

#[cfg(feature = "libraw")]
fn main() -> ExitCode {
    app::run()
}

#[cfg(feature = "libraw")]
mod app {
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::sync::Arc;
    use std::time::Instant;

    use photo_core::raw_frame::RawFrame;
    use photo_gpu::context::AdapterClass;
    use photo_gpu::{
        BlitPipeline, DevelopParams, DevelopPipeline, DevelopTargets, GpuContext, SensorUpload,
        TilePlan, choose_surface_setup,
    };
    use photo_raw::{LibRawFile, RawDecoder};
    use winit::application::ApplicationHandler;
    use winit::event::{ElementState, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::keyboard::{Key, NamedKey};
    use winit::window::{Window, WindowId};

    /// 프리뷰 계층으로 볼 출력 폭의 기본 상한.
    ///
    /// 창 하나 크기의 프리뷰를 기본으로 삼는다. 4K 전체를 프리뷰로 쓰는 경우는
    /// `--max-width 3840`으로 직접 지정한다.
    const DEFAULT_MAX_WIDTH: u32 = 1600;

    /// 기본 측정 프레임 수.
    const DEFAULT_FRAMES: u32 = 300;

    /// 출력 1메가픽셀당 이 값을 넘는 표시 요청 시간은 **CPU 복사 경로**로 본다.
    ///
    /// 하드웨어 표시는 스왑체인 이미지를 스캔아웃 대상으로 **교체(flip)** 하므로 비용이
    /// 출력 크기에 거의 무관하다. 반면 소프트웨어 X 서버(중첩 Xephyr 등)나 일부
    /// 컴포지터는 프레임을 CPU로 복사하므로 비용이 픽셀 수에 비례한다.
    ///
    /// 실측 근거: Xephyr에서 표시 요청이 0.42MP에 8.8ms, 1.27MP에 28.9ms였다 —
    /// 약 23ms/MP로 정확히 비례했다. 하드웨어 경로라면 이런 비례가 나타나지 않는다.
    /// 그런 환경의 수치를 게이트 판정에 쓰면 실제보다 훨씬 나쁜 결론이 나온다.
    const CPU_PRESENT_MS_PER_MP: f64 = 5.0;

    /// 이 값을 넘는 표시 요청 시간은 성능 문제가 아니라 **표시 경로가 막힌 것**으로 본다.
    ///
    /// 실측 근거: 모니터가 절전으로 꺼진 상태에서 `present()`가 프레임당 약 1000ms를
    /// 소비했다(드라이버 타임아웃으로 보인다). 정상 상태에서는 Xephyr 소프트웨어 X
    /// 서버에서도 8.6ms였다. 두 자리 수 차이가 나므로 100ms를 경계로 둔다.
    const BLOCKED_PRESENT_MS: f64 = 100.0;

    struct Args {
        input: PathBuf,
        max_width: u32,
        frames: u32,
        /// vsync로 표시한다. 눈으로 확인할 때 쓰고, 측정에는 쓰지 않는다.
        vsync: bool,
        /// 측정이 끝나도 창을 닫지 않는다. 결과를 눈으로 볼 때 쓴다.
        hold: bool,
    }

    fn parse_args() -> Result<Args, String> {
        let mut input = None;
        let mut max_width = DEFAULT_MAX_WIDTH;
        let mut frames = DEFAULT_FRAMES;
        let mut vsync = false;
        let mut hold = false;

        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--max-width" => {
                    max_width = it
                        .next()
                        .ok_or("--max-width 다음에 픽셀 수가 필요합니다")?
                        .parse()
                        .map_err(|_| "픽셀 수를 숫자로 해석할 수 없습니다".to_string())?;
                }
                "--frames" => {
                    frames = it
                        .next()
                        .ok_or("--frames 다음에 프레임 수가 필요합니다")?
                        .parse()
                        .map_err(|_| "프레임 수를 숫자로 해석할 수 없습니다".to_string())?;
                }
                "--vsync" => vsync = true,
                "--hold" => hold = true,
                other if other.starts_with('-') => {
                    return Err(format!("알 수 없는 옵션: {other}"));
                }
                other => {
                    if input.is_some() {
                        return Err("입력 파일은 하나만 지정할 수 있습니다".to_string());
                    }
                    input = Some(PathBuf::from(other));
                }
            }
        }

        Ok(Args {
            input: input.ok_or("입력 RAW 파일이 필요합니다")?,
            max_width,
            frames,
            vsync,
            hold,
        })
    }

    /// 창이 만들어진 뒤에야 존재할 수 있는 것들.
    ///
    /// `winit` 0.30은 창을 `resumed()`에서 만들게 하므로, 서피스와 그에 의존하는
    /// 자원은 시작 시점에 없다. 그것을 타입으로 드러내 `unwrap` 대신 패턴 매칭으로
    /// 다루게 한다.
    struct Presenting {
        /// 서피스가 창을 참조하므로 창을 함께 들고 있어야 한다.
        window: Arc<Window>,
        surface: wgpu::Surface<'static>,
        /// 서피스 포맷에 묶이므로 서피스와 함께 들고 있는다.
        blit: BlitPipeline,
        plan: TilePlan,
        /// 업로드는 읽지 않지만, 상주 자원이 참조하는 동안 살아 있어야 한다.
        _uploads: Vec<SensorUpload>,
        targets: DevelopTargets,
        placements: Vec<(u32, u32)>,
    }

    struct App {
        ctx: GpuContext,
        pipeline: DevelopPipeline,
        frame: RawFrame,
        args: Args,
        state: Option<Presenting>,
        /// 표시 모드. 측정값 해석에 필요하므로 기록한다.
        present_mode: Option<wgpu::PresentMode>,
        drawn: u32,
        /// 프레임 하나를 만들어 표시 요청까지 마친 시간 (밀리초).
        frame_samples: Vec<f64>,
        /// 그중 GPU 현상만의 시간 (밀리초).
        render_samples: Vec<f64>,
        /// 그중 서피스 이미지 획득 대기 시간 (밀리초).
        acquire_samples: Vec<f64>,
        /// 그중 표시 요청(`present`) 시간 (밀리초).
        ///
        /// **표시 경로가 막혔는지 판단하는 지표다.** 화면이 꺼져 있거나 잠겨 있으면
        /// 컴포지터가 스왑체인 이미지를 반환하지 않아 여기서 드라이버 타임아웃을
        /// 기다린다(실측 약 1초). 그것은 우리 코드가 느린 것이 아니므로 성능 실패로
        /// 보고해서는 안 된다 — [`App::report`]가 둘을 구분한다.
        present_samples: Vec<f64>,
        /// 측정을 마쳤는지. `--hold`에서는 마친 뒤에도 계속 그린다.
        finished: bool,
    }

    impl App {
        /// 창과 서피스를 만들고 현상 자원을 준비한다.
        fn start(&mut self, el: &ActiveEventLoop) -> Result<Presenting, String> {
            let scale = TilePlan::scale_for_max_width(&self.frame, self.args.max_width);
            let params = DevelopParams {
                wb_adjust: [1.0; 4],
                masks: Default::default(),
                color_edit: Default::default(),
                camera_look: None,
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
                ..Default::default()
            };
            let plan = TilePlan::build(&self.ctx, &self.frame, params)
                .map_err(|e| format!("타일 계획 실패: {e}"))?;

            // 창을 출력 크기에 정확히 맞춘다. 배율이 정수라 출력이 상한보다 작을 수
            // 있는데, 창을 상한에 맞추면 테두리가 남는다.
            let size = winit::dpi::PhysicalSize::new(plan.out_width(), plan.out_height());
            let attrs = Window::default_attributes()
                .with_title(format!(
                    "preview — {} ({}x{})",
                    self.args
                        .input
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    plan.out_width(),
                    plan.out_height()
                ))
                .with_inner_size(size)
                .with_resizable(false);
            let window = Arc::new(
                el.create_window(attrs)
                    .map_err(|e| format!("창 생성 실패: {e}"))?,
            );

            let surface = self
                .ctx
                .instance()
                .create_surface(window.clone())
                .map_err(|e| format!("서피스 생성 실패: {e}"))?;

            let caps = surface.get_capabilities(self.ctx.adapter());
            let setup = choose_surface_setup(&caps, !self.args.vsync)
                .map_err(|e| format!("서피스 설정 실패: {e}"))?;

            let actual = window.inner_size();
            surface.configure(
                self.ctx.device(),
                &wgpu::SurfaceConfiguration {
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    format: setup.format,
                    width: actual.width.max(1),
                    height: actual.height.max(1),
                    present_mode: setup.present_mode,
                    alpha_mode: caps.alpha_modes[0],
                    view_formats: vec![],
                    desired_maximum_frame_latency: 2,
                },
            );
            self.present_mode = Some(setup.present_mode);

            println!("창         : {}x{}", actual.width, actual.height);
            println!("서피스     : {:?} / {:?}", setup.format, setup.present_mode);
            if setup.present_mode == wgpu::PresentMode::Fifo && !self.args.vsync {
                println!("             ⚠ Immediate/Mailbox를 쓸 수 없어 vsync로 표시합니다.");
                println!(
                    "               측정값이 화면 주기에 붙으므로 처리량 해석에 쓸 수 없습니다."
                );
            }

            let mut uploads = Vec::with_capacity(plan.tiles().len());
            for (i, tile) in plan.render_tiles().into_iter().enumerate() {
                uploads.push(
                    self.pipeline
                        .upload(&self.ctx, &self.frame, tile, plan.scale())
                        .map_err(|e| format!("타일 {i} 업로드 실패: {e}"))?,
                );
            }
            let targets = self
                .pipeline
                .create_targets(
                    &self.ctx,
                    &self.frame.metadata,
                    &plan.render_tiles(),
                    &uploads,
                )
                .map_err(|e| format!("렌더 대상 생성 실패: {e}"))?;

            println!(
                "타일       : {}개 / 업로드 {:.1} MB / 출력 버퍼 {:.1} MB",
                plan.tiles().len(),
                uploads.iter().map(|u| u.byte_size()).sum::<u64>() as f64 / 1_048_576.0,
                targets.output_byte_size() as f64 / 1_048_576.0
            );

            let placements = plan.placements();
            Ok(Presenting {
                window,
                surface,
                blit: BlitPipeline::new(&self.ctx, setup.format),
                plan,
                _uploads: uploads,
                targets,
                placements,
            })
        }

        /// 한 프레임을 그려 표시한다.
        ///
        /// 매 프레임 노출을 조금씩 바꾼다. 슬라이더를 끄는 동작을 흉내 내는 것이며,
        /// 같은 값을 반복하면 구현이 결과를 캐시할 때 측정이 무의미해진다.
        fn draw(&mut self) -> Result<(), String> {
            let Some(state) = self.state.as_ref() else {
                return Ok(());
            };

            let params = DevelopParams {
                wb_adjust: [1.0; 4],
                masks: Default::default(),
                color_edit: Default::default(),
                camera_look: None,
                exposure_ev: ((self.drawn % 200) as f32) * 0.01 - 1.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: state.plan.scale(),

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
                ..Default::default()
            };

            let frame_start = Instant::now();

            let render_start = Instant::now();
            self.pipeline
                .render_frame(&self.ctx, &self.frame.metadata, params, &state.targets)
                .map_err(|e| format!("현상 실패: {e}"))?;
            let render_ms = render_start.elapsed().as_secs_f64() * 1000.0;

            let acquire_start = Instant::now();
            let surface_texture = match state.surface.get_current_texture() {
                Ok(t) => t,
                // 창 크기 변경 등으로 서피스가 낡으면 이 프레임은 건너뛴다.
                Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => return Ok(()),
                Err(e) => return Err(format!("서피스 텍스처 획득 실패: {e}")),
            };
            let acquire_ms = acquire_start.elapsed().as_secs_f64() * 1000.0;

            let view = surface_texture
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            state
                .blit
                .draw(
                    &self.ctx,
                    &state.targets,
                    &view,
                    (
                        surface_texture.texture.width(),
                        surface_texture.texture.height(),
                    ),
                    &state.placements,
                )
                .map_err(|e| format!("서피스 표시 실패: {e}"))?;

            state.window.pre_present_notify();
            let present_start = Instant::now();
            surface_texture.present();
            let present_ms = present_start.elapsed().as_secs_f64() * 1000.0;

            let frame_ms = frame_start.elapsed().as_secs_f64() * 1000.0;

            // 첫 프레임은 셰이더 캐시·스왑체인 준비 때문에 느리다. 워밍업으로 제외한다.
            if self.drawn > 0 {
                self.render_samples.push(render_ms);
                self.acquire_samples.push(acquire_ms);
                self.present_samples.push(present_ms);
                self.frame_samples.push(frame_ms);
            }
            self.drawn += 1;
            Ok(())
        }

        /// 측정 결과를 보고한다.
        fn report(&self) {
            let Some(mode) = self.present_mode else {
                return;
            };
            println!(
                "\n계측       : {}개 프레임 (첫 프레임 제외)",
                self.frame_samples.len()
            );
            print_percentiles("  현상만    ", &self.render_samples);
            print_percentiles("  서피스대기", &self.acquire_samples);
            print_percentiles("  표시요청  ", &self.present_samples);
            print_percentiles("  합계      ", &self.frame_samples);

            let p95 = percentile(&self.frame_samples, 0.95);
            let present_p50 = percentile(&self.present_samples, 0.50).unwrap_or(0.0);
            // 표시 비용이 출력 픽셀에 비례하는지 보려면 출력 크기를 알아야 한다.
            let out_mp = self
                .state
                .as_ref()
                .map(|s| (s.plan.out_width() as f64) * (s.plan.out_height() as f64) / 1_000_000.0)
                .unwrap_or(0.0);
            println!();
            if !self.ctx.class().is_performance_valid() {
                println!("  판정       : **무효** — 소프트웨어 렌더러의 수치는 GPU 성능과");
                println!("               무관합니다 (ADR-0005).");
            } else if present_p50 > BLOCKED_PRESENT_MS {
                // 우리 코드가 느린 것과 표시 경로가 막힌 것을 구분한다. 후자를 성능
                // 실패로 보고하면 엉뚱한 곳을 최적화하게 된다.
                println!("  판정       : **표시 경로 막힘** — 성능 문제가 아닙니다.");
                println!(
                    "               표시 요청이 프레임당 {present_p50:.0}ms입니다. 컴포지터가 스왑체인"
                );
                println!("               이미지를 반환하지 않는 상태이며, 통상 원인은 다음입니다.");
                println!("                 · 모니터가 절전으로 꺼져 있다");
                println!("                 · 화면이 잠겨 있거나 스크린세이버가 떠 있다");
                println!("                 · 창이 다른 창에 완전히 가려져 있다");
                println!("               확인:  xset -q | grep Monitor");
                println!(
                    "               현상 자체는 p50 {:.2}ms로 정상 동작했습니다.",
                    percentile(&self.render_samples, 0.50).unwrap_or(0.0)
                );
            } else if out_mp > 0.0 && present_p50 / out_mp > CPU_PRESENT_MS_PER_MP {
                // 소프트웨어 어댑터를 판정에서 배제하는 것과 같은 이유다. 표시 경로가
                // CPU 복사면 그 수치는 하드웨어 표시 비용과 무상관이다.
                println!(
                    "  판정       : **표시 비용 판정 보류** — 소프트웨어 표시 경로로 보입니다."
                );
                println!(
                    "               표시 요청이 {:.1}ms/MP입니다 ({present_p50:.1}ms / {out_mp:.2}MP).",
                    present_p50 / out_mp
                );
                println!("               하드웨어 표시는 스왑체인 이미지를 교체하므로 비용이 출력");
                println!("               크기에 거의 무관합니다. 픽셀 수에 비례하는 것은 프레임을");
                println!(
                    "               CPU로 복사하는 경로(중첩/소프트웨어 X 서버 등)의 특징입니다."
                );
                println!();
                println!(
                    "               현상 p50 {:.2}ms / 서피스 대기 p50 {:.2}ms — **우리 코드는 정상**입니다.",
                    percentile(&self.render_samples, 0.50).unwrap_or(0.0),
                    percentile(&self.acquire_samples, 0.50).unwrap_or(0.0)
                );
                println!(
                    "               하드웨어 표시 판정은 실제 디스플레이가 켜진 세션에서 수행하세요."
                );
            } else if mode == wgpu::PresentMode::Fifo {
                println!("  판정       : **처리량 판정 불가** — vsync로 표시했습니다.");
                println!("               수치가 화면 주기에 붙습니다. 목표 대비 여유를 보려면");
                println!("               `--vsync` 없이 실행하세요.");
            } else if let Some(p95) = p95 {
                let verdict = if p95 < 16.0 {
                    "통과 (목표 p95 < 16ms)"
                } else if p95 < 33.0 {
                    "조건부 통과 (p95 < 33ms)"
                } else {
                    "실패 (p95 >= 33ms)"
                };
                println!("  표시 경로  : {verdict}");
            }
        }
    }

    fn percentile(samples: &[f64], q: f64) -> Option<f64> {
        if samples.is_empty() {
            return None;
        }
        let mut v = samples.to_vec();
        v.sort_by(|a, b| a.partial_cmp(b).expect("측정값에 NaN이 없다"));
        let idx = ((v.len() as f64) * q).ceil() as usize;
        Some(v[idx.saturating_sub(1).min(v.len() - 1)])
    }

    fn print_percentiles(label: &str, samples: &[f64]) {
        match (
            percentile(samples, 0.50),
            percentile(samples, 0.95),
            percentile(samples, 0.99),
        ) {
            (Some(p50), Some(p95), Some(p99)) => {
                println!("{label} : p50 {p50:.2}ms / p95 {p95:.2}ms / p99 {p99:.2}ms");
            }
            _ => println!("{label} : 표본 없음"),
        }
    }

    impl ApplicationHandler for App {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.state.is_some() {
                return;
            }
            match self.start(el) {
                Ok(state) => {
                    state.window.request_redraw();
                    self.state = Some(state);
                }
                Err(msg) => {
                    eprintln!("준비 실패: {msg}");
                    el.exit();
                }
            }
        }

        fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => el.exit(),
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Pressed
                        && matches!(event.logical_key, Key::Named(NamedKey::Escape)) =>
                {
                    el.exit();
                }
                WindowEvent::RedrawRequested => {
                    if let Err(msg) = self.draw() {
                        eprintln!("표시 실패: {msg}");
                        el.exit();
                        return;
                    }
                    if !self.finished && self.frame_samples.len() as u32 >= self.args.frames {
                        self.finished = true;
                        self.report();
                        if !self.args.hold {
                            el.exit();
                            return;
                        }
                        println!("\n창을 닫거나 ESC를 누르면 종료합니다 (--hold).");
                    }
                    if let Some(state) = self.state.as_ref() {
                        state.window.request_redraw();
                    }
                }
                _ => {}
            }
        }
    }

    pub fn run() -> ExitCode {
        let args = match parse_args() {
            Ok(a) => a,
            Err(msg) => {
                eprintln!("오류: {msg}\n");
                eprintln!(
                    "사용법: preview <RAW 파일> [--max-width <픽셀>] [--frames <n>] [--vsync] [--hold]"
                );
                return ExitCode::FAILURE;
            }
        };

        let ctx = match GpuContext::new() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("GPU 초기화 실패: {e}");
                return ExitCode::FAILURE;
            }
        };
        println!("GPU        : {}", ctx.summary());
        if ctx.class() == AdapterClass::Software {
            println!("             ⚠ 소프트웨어 렌더러입니다. 속도는 무의미합니다.");
        }

        let pipeline = DevelopPipeline::new(&ctx);

        // 큐 워밍업을 디코딩과 겹친다. 첫 업로드의 일회성 비용(약 34ms)을 여기서
        // 흡수해 두면 사용자가 첫 프레임을 기다리지 않는다 — 근거는
        // [`GpuContext::warm_up`]에 있다.
        let decode_start = Instant::now();
        let decoded = std::thread::scope(|scope| {
            scope.spawn(|| ctx.warm_up());
            let mut file = LibRawFile::open(&args.input)
                .map_err(|e| format!("{}: 열기 실패 — {e}", args.input.display()))?;
            file.unpack()
                .map_err(|e| format!("{}: 언팩 실패 — {e}", args.input.display()))
        });
        let frame = match decoded {
            Ok(f) => f,
            Err(msg) => {
                eprintln!("{msg}");
                return ExitCode::FAILURE;
            }
        };
        println!(
            "입력       : {} {} / {} / 디코딩 {:.1}ms",
            frame.metadata.make,
            frame.metadata.model,
            args.input
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            decode_start.elapsed().as_secs_f64() * 1000.0
        );

        let event_loop = match EventLoop::new() {
            Ok(el) => el,
            Err(e) => {
                eprintln!("이벤트 루프 생성 실패: {e}");
                eprintln!();
                eprintln!("디스플레이가 없는 환경입니다. 창 없이 검증하려면 `develop`을 쓰세요:");
                eprintln!("  cargo run -p develop --features libraw --release -- <RAW> --bench 50");
                return ExitCode::FAILURE;
            }
        };
        // 계속 그려야 지속 처리량을 측정할 수 있다. 대기 모드는 이벤트가 없으면
        // 그리지 않으므로 측정에 쓸 수 없다.
        event_loop.set_control_flow(ControlFlow::Poll);

        let mut app = App {
            ctx,
            pipeline,
            frame,
            args,
            state: None,
            present_mode: None,
            drawn: 0,
            frame_samples: Vec::new(),
            render_samples: Vec::new(),
            acquire_samples: Vec::new(),
            present_samples: Vec::new(),
            finished: false,
        };

        match event_loop.run_app(&mut app) {
            Ok(()) => {
                if !app.finished && !app.frame_samples.is_empty() {
                    // 측정을 다 채우기 전에 창이 닫힌 경우에도 있는 만큼 보고한다.
                    app.report();
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("이벤트 루프 실패: {e}");
                ExitCode::FAILURE
            }
        }
    }
}
