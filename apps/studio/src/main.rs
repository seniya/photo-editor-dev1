//! # studio — RAW 열기 → 보정 → 내보내기를 완주하는 최소 UI
//!
//! Phase 1의 완료 조건 E1이 요구하는 것이 이것이다. 엔진은 갖춰졌지만 사람이 만져 볼
//! 수 있는 표면이 없었다.
//!
//! ## 왜 Tauri가 아닌가
//!
//! 로드맵은 Tauri를 전제했다. 그런데 Tauri는 `webkit2gtk` 같은 **시스템 패키지**를
//! 요구하고, 개발 머신에서 그것을 설치하려면 오너 조치가 필요하다
//! ([OWNER-ACTIONS #8](../../../docs/OWNER-ACTIONS.md)).
//!
//! 그 조치를 기다리는 동안 확인한 것은 **UI가 Tauri여야 할 이유가 없다**는 점이다.
//! 우리가 필요한 것은 창 하나와 슬라이더 몇 개이고, 이미 `wgpu` + `winit`으로 창을
//! 띄워 성능을 측정하고 있었다. egui는 순수 Rust이고 MIT/Apache-2.0이라 ADR-0003의
//! 라이선스 규율에도 맞는다.
//!
//! 자세한 판단 근거는 [ADR-0011](../../../docs/adr/ADR-0011-최소-UI-스택-선택.md)에 있다.
//!
//! ## 구조
//!
//! 한 창에 두 가지를 그린다. **같은 GPU 디바이스를 공유하는 것**이 핵심이다.
//!
//! 1. 현상 결과 — 우리 `DevelopPipeline`이 GPU 텍스처에 그린 것을 블릿으로 확대·축소
//! 2. UI — egui가 같은 서피스에 덮어 그린다
//!
//! 디바이스를 공유하지 않으면 현상 결과를 CPU로 내렸다 다시 올려야 한다. 4K 프리뷰가
//! 48MB이므로 슬라이더를 움직일 때마다 그 왕복이 일어나 16ms 예산을 지킬 수 없다.
//! 그래서 egui 버전을 고를 때 **wgpu 버전이 우리와 같은 것**을 조건으로 삼았다.

mod fonts;
mod render;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use photo_core::edit::{
    CONTRAST_MAX, CONTRAST_MIN, EXPOSURE_EV_MAX, EditSpec, HEADROOM_MAX, HEADROOM_NEUTRAL,
    REGION_ADJUST_LIMIT,
};
use photo_gpu::context::AdapterClass;
use photo_gpu::{BlitPipeline, DevelopPipeline, GpuContext, choose_surface_setup};

use render::OpenPhoto;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// 사이드 패널 폭 (논리 픽셀).
const PANEL_WIDTH: f32 = 300.0;

/// 창 초기 크기.
const INITIAL_SIZE: (u32, u32) = (1600, 1000);

/// 표시 자원을 다시 만들 기준. 목표 폭이 이 비율 이상 달라지면 재생성한다.
///
/// 창을 조금 끌 때마다 87MB를 다시 올리면 안 되고, 크게 바꿨을 때 흐린 그림을 계속
/// 보여줘도 안 된다. 1.4배는 배율 한 단계에 해당한다.
const REBUILD_RATIO: f32 = 1.4;

fn main() -> ExitCode {
    let initial = std::env::args().nth(1).map(PathBuf::from);

    let event_loop = match EventLoop::new() {
        Ok(el) => el,
        Err(e) => {
            eprintln!("이벤트 루프 생성 실패: {e}");
            eprintln!();
            eprintln!("창을 열 수 없는 환경입니다. 다음을 확인하세요.");
            eprintln!("  · DISPLAY 또는 WAYLAND_DISPLAY가 설정되어 있는지");
            eprintln!("  · 화면이 잠겨 있지 않은지 (잠금 화면에서는 표시가 지연됩니다)");
            return ExitCode::FAILURE;
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = App::new(initial);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("이벤트 루프 오류: {e}");
        return ExitCode::FAILURE;
    }
    if let Some(msg) = app.fatal {
        eprintln!("오류: {msg}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// 창과 GPU가 준비된 뒤의 상태.
struct Live {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    blit: BlitPipeline,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
}

struct App {
    ctx: Option<GpuContext>,
    pipeline: Option<DevelopPipeline>,
    live: Option<Live>,

    photo: Option<OpenPhoto>,
    spec: EditSpec,
    /// 다음 프레임에 현상을 다시 해야 하는가.
    dirty: bool,

    /// 사용자가 입력하는 경로.
    path_input: String,
    /// 상태 줄에 보여줄 메시지.
    status: String,
    fatal: Option<String>,
}

impl App {
    fn new(initial: Option<PathBuf>) -> Self {
        Self {
            ctx: None,
            pipeline: None,
            live: None,
            photo: None,
            spec: EditSpec::neutral(),
            dirty: false,
            path_input: initial
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            status: match &initial {
                Some(p) => format!("{} 을 엽니다…", p.display()),
                None => "RAW 파일을 창에 끌어다 놓거나 경로를 입력하세요.".to_string(),
            },
            fatal: None,
        }
    }

    /// RAW를 열어 표시 자원을 만든다.
    fn open(&mut self, path: PathBuf, target_width: u32) {
        let (Some(ctx), Some(pipeline)) = (&self.ctx, &self.pipeline) else {
            return;
        };
        match decode(&path) {
            Ok(frame) => {
                let make = OpenPhoto::build(ctx, pipeline, path.clone(), frame, target_width);
                match make {
                    Ok(photo) => {
                        self.status = format!(
                            "{} {} · {}x{} (배율 1/{})",
                            photo.frame.metadata.make,
                            photo.frame.metadata.model,
                            photo.plan.out_width(),
                            photo.plan.out_height(),
                            photo.plan.scale()
                        );
                        // 사이드카가 있으면 이전 편집을 되살린다. "언제든 이 제품을
                        // 떠날 수 있다"는 약속의 실체다.
                        let sidecar = photo.sidecar_path();
                        if let Ok(text) = std::fs::read_to_string(&sidecar) {
                            match photo_core::xmp::from_xmp(&text) {
                                Ok(spec) => {
                                    self.spec = spec;
                                    self.status.push_str(" · 사이드카를 읽었습니다");
                                }
                                Err(e) => self.status.push_str(&format!(" · 사이드카 무시({e})")),
                            }
                        }
                        self.photo = Some(photo);
                        self.dirty = true;
                    }
                    Err(e) => self.status = format!("자원 생성 실패: {e}"),
                }
            }
            Err(e) => self.status = format!("열기 실패: {e}"),
        }
    }
}

/// RAW를 디코딩한다. LibRaw 백엔드가 없으면 안내만 한다.
#[cfg(feature = "libraw")]
fn decode(path: &std::path::Path) -> Result<photo_core::raw_frame::RawFrame, String> {
    use photo_raw::{LibRawFile, RawDecoder};
    let mut file = LibRawFile::open(path).map_err(|e| format!("{e}"))?;
    file.unpack().map_err(|e| format!("{e}"))
}

#[cfg(not(feature = "libraw"))]
fn decode(_path: &std::path::Path) -> Result<photo_core::raw_frame::RawFrame, String> {
    Err("LibRaw 백엔드 없이 빌드되었습니다. --features libraw로 빌드하세요.".to_string())
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        match self.start(el) {
            Ok(live) => {
                self.live = Some(live);
                // 인자로 받은 파일을 연다. 창이 생긴 뒤여야 목표 폭을 알 수 있다.
                if !self.path_input.is_empty() {
                    let path = PathBuf::from(self.path_input.clone());
                    let w = self.image_target_width();
                    self.open(path, w);
                }
            }
            Err(e) => {
                self.fatal = Some(e);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(live) = &mut self.live else { return };

        // egui가 먼저 본다. UI가 소비한 입력은 우리가 다시 처리하지 않는다.
        let response = live.egui_state.on_window_event(&live.window, &event);
        if response.repaint {
            live.window.request_redraw();
        }

        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    live.config.width = size.width;
                    live.config.height = size.height;
                    let device = self.ctx.as_ref().expect("GPU").device();
                    live.surface.configure(device, &live.config);
                    live.window.request_redraw();
                }
            }
            WindowEvent::DroppedFile(path) => {
                self.path_input = path.to_string_lossy().into_owned();
                let w = self.image_target_width();
                self.open(path, w);
                if let Some(live) = &self.live {
                    live.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }
}

impl App {
    /// GPU와 창을 준비한다.
    fn start(&mut self, el: &ActiveEventLoop) -> Result<Live, String> {
        let ctx = GpuContext::new().map_err(|e| format!("GPU 초기화 실패: {e}"))?;
        println!("GPU        : {}", ctx.summary());
        if ctx.class() == AdapterClass::Software {
            println!("             ⚠ 소프트웨어 렌더러입니다. 결과는 정확하지만 느립니다.");
        }
        let pipeline = DevelopPipeline::new(&ctx);
        // 큐를 미리 깨운다. 첫 업로드는 크기와 무관하게 약 34ms를 더 쓰는데, 그것을
        // 사용자가 첫 사진을 열 때 기다리게 하지 않는다 — 근거는 `GpuContext::warm_up`.
        ctx.warm_up();

        let attrs = Window::default_attributes()
            .with_title("studio — photo-editor-dev1")
            .with_inner_size(winit::dpi::LogicalSize::new(
                INITIAL_SIZE.0 as f64,
                INITIAL_SIZE.1 as f64,
            ));
        let window = Arc::new(
            el.create_window(attrs)
                .map_err(|e| format!("창 생성 실패: {e}"))?,
        );

        let surface = ctx
            .instance()
            .create_surface(window.clone())
            .map_err(|e| format!("서피스 생성 실패: {e}"))?;
        let caps = surface.get_capabilities(ctx.adapter());
        // 표시용이므로 화면 주사율에 맞춘다(vsync). 측정 도구가 아니다.
        let setup = choose_surface_setup(&caps, false).map_err(|e| format!("{e}"))?;

        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: setup.format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: setup.present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(ctx.device(), &config);

        let blit = BlitPipeline::new(&ctx, setup.format);

        let egui_ctx = egui::Context::default();
        // 한글 폰트를 먼저 붙인다. 붙이지 않으면 모든 문구가 사각형으로 나온다 —
        // 오류가 아니므로 실행해 보지 않으면 알 수 없다.
        match fonts::install_korean(&egui_ctx) {
            Some(path) => println!("폰트       : {}", path.display()),
            None => println!("폰트       : 한글 폰트를 찾지 못했습니다 (위 안내 참고)"),
        }
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            None,
            None,
            Some(ctx.max_texture_dimension() as usize),
        );
        let egui_renderer = egui_wgpu::Renderer::new(
            ctx.device(),
            setup.format,
            egui_wgpu::RendererOptions::default(),
        );

        self.ctx = Some(ctx);
        self.pipeline = Some(pipeline);

        Ok(Live {
            window,
            surface,
            config,
            blit,
            egui_ctx,
            egui_state,
            egui_renderer,
        })
    }

    /// 이미지 영역의 폭 (물리 픽셀). 표시 자원의 목표 폭이 된다.
    fn image_target_width(&self) -> u32 {
        let Some(live) = &self.live else {
            return INITIAL_SIZE.0;
        };
        let ppp = live.egui_ctx.pixels_per_point();
        let panel = (PANEL_WIDTH * ppp) as u32;
        live.config.width.saturating_sub(panel).max(256)
    }
}

impl App {
    /// 한 프레임을 그린다.
    ///
    /// 세 단계로 나눈 이유는 **빌림 때문**이다. UI 구성은 `live`를 빌리고, 동작 처리는
    /// `self` 전체를 빌리며(사진을 다시 열 수 있다), 표시는 다시 `live`를 빌린다.
    /// 한 함수에 두면 겹쳐서 컴파일되지 않는다.
    ///
    /// 순서 자체도 중요하다. **UI를 먼저 구성해 이미지 영역의 크기를 알아낸 뒤** 그
    /// 크기에 맞춰 이미지를 블릿한다. 반대로 하면 패널 폭이 바뀔 때 한 프레임 어긋난다.
    fn draw(&mut self) {
        let Some((action, output)) = self.run_ui() else {
            return;
        };
        self.handle(action);
        self.rebuild_if_window_changed();
        self.render_if_dirty();
        self.present(output);
    }

    /// UI를 구성하고 사용자 요청과 그릴 것을 함께 반환한다.
    fn run_ui(&mut self) -> Option<(Action, egui::FullOutput)> {
        // 필드를 분해해 서로 다른 필드의 빌림이 겹치지 않게 한다.
        let Self {
            live,
            spec,
            path_input,
            photo,
            status,
            ..
        } = self;
        let live = live.as_mut()?;

        let raw_input = live.egui_state.take_egui_input(&live.window);
        let mut action = Action::None;
        let output = live.egui_ctx.clone().run(raw_input, |ui_ctx| {
            action = ui(ui_ctx, spec, path_input, photo.as_ref(), status);
        });
        live.egui_state
            .handle_platform_output(&live.window, output.platform_output.clone());
        Some((action, output))
    }

    /// 사용자 요청을 처리한다.
    fn handle(&mut self, action: Action) {
        match action {
            Action::None => {}
            Action::Changed => self.dirty = true,
            Action::Reset => {
                self.spec = EditSpec::neutral();
                self.dirty = true;
            }
            Action::Open => {
                let width = self.image_target_width();
                let path = PathBuf::from(self.path_input.clone());
                self.open(path, width);
            }
            Action::SaveXmp => self.save_xmp(),
            Action::Export => self.export(),
        }
    }

    /// 편집 명세를 사이드카로 저장한다.
    fn save_xmp(&mut self) {
        let Some(photo) = &self.photo else { return };
        let dest = photo.sidecar_path();
        let text = photo_core::xmp::to_xmp(&self.spec);
        self.status = match std::fs::write(&dest, text) {
            Ok(()) => format!("사이드카 저장: {}", dest.display()),
            Err(e) => format!("사이드카 저장 실패: {e}"),
        };
    }

    /// 전체 해상도로 현상해 PNG로 내보낸다.
    fn export(&mut self) {
        let (Some(ctx), Some(pipeline), Some(photo)) = (&self.ctx, &self.pipeline, &self.photo)
        else {
            return;
        };
        let dest = photo.path.with_extension("png");
        let start = std::time::Instant::now();
        self.status = match render::export_png(ctx, pipeline, photo, &self.spec, &dest) {
            Ok((w, h)) => format!(
                "내보냄: {} ({w}x{h}, {:.0}ms)",
                dest.display(),
                start.elapsed().as_secs_f64() * 1000.0
            ),
            Err(e) => format!("내보내기 실패: {e}"),
        };
    }

    /// 창 크기가 크게 바뀌었으면 표시 자원을 다시 만든다.
    ///
    /// 조금 끌 때마다 87MB를 다시 올리면 안 되고, 크게 바꿨을 때 흐린 그림을 계속
    /// 보여줘도 안 된다. 그래서 비율로 판단한다.
    fn rebuild_if_window_changed(&mut self) {
        let width = self.image_target_width();
        let Some(photo) = &self.photo else { return };
        let built = photo.built_for_width as f32;
        let now = width as f32;
        if now / built <= REBUILD_RATIO && built / now <= REBUILD_RATIO {
            return;
        }
        let path = photo.path.clone();
        // 편집 명세는 유지한다 — 창 크기 때문에 보정이 초기화되면 안 된다.
        let spec = self.spec;
        self.open(path, width);
        self.spec = spec;
        self.dirty = true;
    }

    /// 필요하면 현상한다.
    fn render_if_dirty(&mut self) {
        if !self.dirty {
            return;
        }
        let (Some(ctx), Some(pipeline)) = (&self.ctx, &self.pipeline) else {
            return;
        };
        if let Some(photo) = self.photo.as_mut()
            && let Err(e) = photo.render(ctx, pipeline, &self.spec)
        {
            self.status = e;
        }
        self.dirty = false;
    }

    /// 이미지와 UI를 화면에 올린다.
    fn present(&mut self, output: egui::FullOutput) {
        let Self {
            ctx,
            live,
            photo,
            status,
            ..
        } = self;
        let (Some(ctx), Some(live)) = (ctx.as_ref(), live.as_mut()) else {
            return;
        };

        let paint_jobs = live
            .egui_ctx
            .tessellate(output.shapes, output.pixels_per_point);

        let frame = match live.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                live.surface.configure(ctx.device(), &live.config);
                live.window.request_redraw();
                return;
            }
            Err(e) => {
                *status = format!("서피스 획득 실패: {e:?}");
                return;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // 이미지를 먼저 그린다. 패널 오른쪽 영역에 비율을 유지해 맞춘다.
        let ppp = live.egui_ctx.pixels_per_point();
        let panel_px = PANEL_WIDTH * ppp;
        if let Some(photo) = photo.as_ref() {
            let avail_w = (live.config.width as f32 - panel_px).max(1.0);
            let avail_h = live.config.height as f32;
            let (ow, oh) = (
                photo.plan.out_width() as f32,
                photo.plan.out_height() as f32,
            );
            // 비율을 유지하며 축소만 한다. 확대하면 흐린 그림을 크게 보여주게 된다.
            let s = (avail_w / ow).min(avail_h / oh).min(1.0);
            let (dw, dh) = (ow * s, oh * s);
            let rect = (
                panel_px + (avail_w - dw) * 0.5,
                (avail_h - dh) * 0.5,
                dw,
                dh,
            );
            let _ = live.blit.draw_scaled(
                ctx,
                &photo.targets,
                &view,
                (live.config.width, live.config.height),
                &photo.plan.placements(),
                Some(((photo.plan.out_width(), photo.plan.out_height()), rect)),
                true,
            );
        } else {
            clear(ctx, &view);
        }

        // UI를 그 위에 덮어 그린다.
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [live.config.width, live.config.height],
            pixels_per_point: output.pixels_per_point,
        };
        for (id, delta) in &output.textures_delta.set {
            live.egui_renderer
                .update_texture(ctx.device(), ctx.queue(), *id, delta);
        }
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("egui"),
            });
        let extra = live.egui_renderer.update_buffers(
            ctx.device(),
            ctx.queue(),
            &mut encoder,
            &paint_jobs,
            &screen,
        );
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("egui pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            // 이미지를 덮어쓰지 않도록 Load다.
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                })
                .forget_lifetime();
            live.egui_renderer.render(&mut pass, &paint_jobs, &screen);
        }
        ctx.queue()
            .submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
        frame.present();

        for id in &output.textures_delta.free {
            live.egui_renderer.free_texture(id);
        }

        // egui가 애니메이션 중이면 계속 그린다.
        if output
            .viewport_output
            .values()
            .any(|v| v.repaint_delay.is_zero())
        {
            live.window.request_redraw();
        }
    }
}

/// 배경만 지운다. 사진이 없을 때 쓴다.
fn clear(ctx: &GpuContext, view: &wgpu::TextureView) {
    let mut encoder = ctx
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    {
        let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.05,
                        g: 0.05,
                        b: 0.06,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
    }
    ctx.queue().submit(Some(encoder.finish()));
}

/// 사용자가 요청한 동작.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    None,
    Open,
    Changed,
    Reset,
    SaveXmp,
    Export,
}

/// UI를 구성하고 요청된 동작을 반환한다.
fn ui(
    ctx: &egui::Context,
    spec: &mut EditSpec,
    path_input: &mut String,
    photo: Option<&OpenPhoto>,
    status: &str,
) -> Action {
    let mut action = Action::None;

    egui::SidePanel::left("panel")
        .exact_width(PANEL_WIDTH)
        .resizable(false)
        .show(ctx, |ui| {
            ui.add_space(8.0);
            ui.heading("studio");
            ui.label(egui::RichText::new("photo-editor-dev1").small().weak());
            ui.separator();

            ui.label("RAW 경로");
            let edit = ui.add(
                egui::TextEdit::singleline(path_input)
                    .desired_width(f32::INFINITY)
                    .hint_text("경로를 입력하거나 파일을 끌어다 놓으세요"),
            );
            if (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                || ui.button("열기").clicked()
            {
                action = Action::Open;
            }

            ui.separator();
            ui.label(egui::RichText::new("보정").strong());

            let mut changed = false;
            let mut exposure = spec.exposure_ev();
            if ui
                .add(
                    egui::Slider::new(&mut exposure, -EXPOSURE_EV_MAX..=EXPOSURE_EV_MAX)
                        .text("노출 (EV)")
                        .fixed_decimals(2),
                )
                .changed()
            {
                spec.set_exposure_ev(exposure);
                changed = true;
            }

            let mut contrast = spec.contrast();
            if ui
                .add(
                    egui::Slider::new(&mut contrast, CONTRAST_MIN..=CONTRAST_MAX)
                        .text("대비 (기울기)")
                        .fixed_decimals(2),
                )
                .changed()
            {
                spec.set_contrast(contrast);
                changed = true;
            }

            let mut shadows = spec.shadows();
            if ui
                .add(
                    egui::Slider::new(&mut shadows, -REGION_ADJUST_LIMIT..=REGION_ADJUST_LIMIT)
                        .text("섀도")
                        .fixed_decimals(2),
                )
                .changed()
            {
                spec.set_shadows(shadows);
                changed = true;
            }

            let mut highlights = spec.highlights();
            if ui
                .add(
                    egui::Slider::new(&mut highlights, -REGION_ADJUST_LIMIT..=REGION_ADJUST_LIMIT)
                        .text("하이라이트")
                        .fixed_decimals(2),
                )
                .changed()
            {
                spec.set_highlights(highlights);
                changed = true;
            }

            let mut headroom = spec.highlight_headroom();
            if ui
                .add(
                    egui::Slider::new(&mut headroom, HEADROOM_NEUTRAL..=HEADROOM_MAX)
                        .text("하이라이트 여유")
                        .fixed_decimals(2),
                )
                .changed()
            {
                spec.set_highlight_headroom(headroom);
                changed = true;
            }
            ui.label(
                egui::RichText::new(
                    "여유 1.0은 끔. 올리면 포화 영역의 디테일이 살지만 화이트가 회색이 된다.",
                )
                .small()
                .weak(),
            );

            if changed {
                action = Action::Changed;
            }

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("초기화").clicked() {
                    action = Action::Reset;
                }
                if ui.button("XMP 저장").clicked() {
                    action = Action::SaveXmp;
                }
            });
            if ui
                .add_enabled(photo.is_some(), egui::Button::new("PNG로 내보내기"))
                .clicked()
            {
                action = Action::Export;
            }

            ui.separator();
            if let Some(p) = photo {
                let meta = &p.frame.metadata;
                ui.label(format!("{} {}", meta.make, meta.model));
                ui.label(format!(
                    "{} x {} ({:.1} MP)",
                    meta.active_area.width,
                    meta.active_area.height,
                    meta.megapixels()
                ));
                ui.label(format!(
                    "표시 {} x {} (배율 1/{})",
                    p.plan.out_width(),
                    p.plan.out_height(),
                    p.plan.scale()
                ));
                let ms = p.last_render_ms;
                let color = if ms < 16.0 {
                    egui::Color32::from_rgb(120, 200, 120)
                } else {
                    egui::Color32::from_rgb(220, 170, 90)
                };
                ui.colored_label(color, format!("현상 {ms:.1}ms (예산 16ms)"));
                if spec.is_neutral() {
                    ui.label(
                        egui::RichText::new("보정 없음 — 색채측정적으로 중립")
                            .small()
                            .weak(),
                    );
                }
            }

            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(status).small());
            });
        });

    action
}
