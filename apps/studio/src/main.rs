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
    BLACK_POINT_MAX, CONTRAST_MAX, CONTRAST_MIN, EXPOSURE_EV_MAX, EditSpec, HEADROOM_MAX,
    HEADROOM_NEUTRAL, HSL_GAIN_LIMIT, HSL_HUE_LIMIT, REGION_ADJUST_LIMIT, WHITE_POINT_MAX,
    WHITE_POINT_MIN,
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
    /// UI에서 선택한 색상 밴드. 여섯 밴드 슬라이더를 한꺼번에 두면 패널이 넘치므로
    /// 하나를 골라 조절한다.
    hsl_band: usize,
    /// 마지막 상태가 오류인가. 오류는 눈에 띄게 보여야 한다 — 작은 회색 글씨로 두면
    /// 사용자에게는 "버튼이 아무 일도 하지 않는 것"으로 보인다.
    status_is_error: bool,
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
            hsl_band: 0,
            status_is_error: false,
            fatal: None,
        }
    }

    /// 정상 상태 메시지를 설정한다.
    fn info(&mut self, msg: String) {
        self.status = msg;
        self.status_is_error = false;
    }

    /// 오류 상태 메시지를 설정한다.
    fn fail(&mut self, msg: String) {
        self.status = msg;
        self.status_is_error = true;
    }

    /// RAW를 열어 표시 자원을 만든다.
    fn open(&mut self, path: PathBuf, target_width: u32) {
        let (Some(ctx), Some(pipeline)) = (&self.ctx, &self.pipeline) else {
            return;
        };
        // 파일이 없으면 디코더에 넘기기 전에 분명히 알린다. 디코더의 오류 메시지는
        // "지원하지 않는 파일 형식"처럼 원인을 오해하게 만들 수 있다.
        if !path.is_file() {
            self.fail(format!("파일이 없습니다: {}", path.display()));
            return;
        }
        match decode(&path) {
            Ok(frame) => {
                let make = OpenPhoto::build(ctx, pipeline, path.clone(), frame, target_width);
                match make {
                    Ok(photo) => {
                        let mut msg = format!(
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
                                    msg.push_str(" · 사이드카를 읽었습니다");
                                }
                                Err(e) => msg.push_str(&format!(" · 사이드카 무시({e})")),
                            }
                        }
                        self.info(msg);
                        self.photo = Some(photo);
                        self.dirty = true;
                    }
                    Err(e) => self.fail(format!("자원 생성 실패: {e}")),
                }
            }
            // 디코더의 메시지 앞에 경로를 붙인다. 어느 파일에서 난 오류인지가
            // 메시지 자체보다 중요할 때가 있다.
            Err(e) => self.fail(format!("{}: {e}", path.display())),
        }
    }
}

/// 사용자가 입력한 경로를 실제 경로로 다듬는다.
///
/// **따옴표를 벗기는 것이 핵심이다.** Windows 탐색기의 "경로로 복사"는 경로를
/// `"C:\\사진\\a.ARW"` 처럼 큰따옴표로 감싸 준다. 그대로 열면 따옴표까지 파일 이름의
/// 일부가 되어 반드시 실패한다 — 그런데 실패 메시지가 눈에 띄지 않으면 사용자에게는
/// **"열기 버튼이 동작하지 않는다"** 로 보인다. 실제로 그 보고를 받았다.
///
/// 앞뒤 공백도 벗긴다. 붙여넣기에 줄바꿈이나 공백이 딸려오는 일이 흔하다.
fn normalize_path_input(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    // 큰따옴표와 작은따옴표 모두 다룬다. 한쪽만 있는 경우는 건드리지 않는다 —
    // 파일 이름에 따옴표가 들어갈 수도 있기 때문이다.
    let unquoted = if trimmed.len() >= 2 {
        let first = trimmed.chars().next().unwrap_or(' ');
        let last = trimmed.chars().next_back().unwrap_or(' ');
        if (first == '"' && last == '"') || (first == '\'' && last == '\'') {
            &trimmed[1..trimmed.len() - 1]
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    PathBuf::from(unquoted)
}

/// 파일 선택 대화상자가 보여줄 RAW 확장자.
///
/// LibRaw가 다루는 것 중 흔한 것들이다. 목록에 없는 확장자도 "모든 파일"로 고를 수
/// 있으므로, 여기 없다고 지원하지 않는 것은 아니다.
/// 색상 밴드 이름. `photo_core::edit::HSL_BANDS`와 순서가 같아야 한다 —
/// 60도 간격의 RGB 원색과 보색이다.
const HSL_BAND_NAMES: [&str; 6] = ["빨강", "노랑", "초록", "청록", "파랑", "자홍"];

const RAW_EXTENSIONS: &[&str] = &[
    "arw", "srf", "sr2", // Sony
    "cr2", "cr3", "crw", // Canon
    "nef", "nrw", // Nikon
    "raf", // Fujifilm
    "dng", // Adobe / Apple / Leica / DJI / Pentax
    "orf", // OM System / Olympus
    "rw2", "raw", // Panasonic
    "x3f", // Sigma
    "3fr", "fff", // Hasselblad
    "pef", // Pentax
    "srw", // Samsung
    "erf", // Epson
    "mrw", // Minolta
    "iiq", // Phase One
    "mos", // Leaf
    "kdc", "dcr", // Kodak
    "rwl", // Leica
    "gpr", // GoPro
];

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
                    let path = normalize_path_input(&self.path_input);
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
            status_is_error,
            hsl_band,
            ..
        } = self;
        let live = live.as_mut()?;

        let raw_input = live.egui_state.take_egui_input(&live.window);
        let mut action = Action::None;
        let output = live.egui_ctx.clone().run(raw_input, |ui_ctx| {
            action = ui(
                ui_ctx,
                spec,
                path_input,
                photo.as_ref(),
                status,
                *status_is_error,
                hsl_band,
            );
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
            Action::Browse => self.browse(),
            Action::Open => {
                let width = self.image_target_width();
                let path = normalize_path_input(&self.path_input);
                self.open(path, width);
            }
            Action::SaveXmp => self.save_xmp(),
            Action::Export => self.export(),
        }
    }

    /// 파일 선택 대화상자를 열고, 고르면 바로 연다.
    ///
    /// 경로를 손으로 입력하게만 두면 Windows에서 특히 불편하다 — 탐색기의
    /// "경로로 복사"가 따옴표를 붙여 주기 때문에 붙여넣기가 그대로는 실패한다.
    fn browse(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("RAW 파일 열기")
            .add_filter("RAW 파일", RAW_EXTENSIONS)
            .add_filter("모든 파일", &["*"]);
        // 마지막으로 연 폴더에서 시작한다.
        if let Some(dir) = self
            .photo
            .as_ref()
            .and_then(|p| p.path.parent())
            .filter(|d| d.is_dir())
        {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.pick_file() else {
            return; // 취소는 오류가 아니다.
        };
        self.path_input = path.to_string_lossy().into_owned();
        let width = self.image_target_width();
        self.open(path, width);
    }

    /// 편집 명세를 사이드카로 저장한다.
    fn save_xmp(&mut self) {
        let Some(photo) = &self.photo else { return };
        let dest = photo.sidecar_path();
        let text = photo_core::xmp::to_xmp(&self.spec);
        match std::fs::write(&dest, text) {
            Ok(()) => self.info(format!("사이드카 저장: {}", dest.display())),
            Err(e) => self.fail(format!("사이드카 저장 실패: {e}")),
        }
    }

    /// 전체 해상도로 현상해 PNG로 내보낸다.
    fn export(&mut self) {
        let (Some(ctx), Some(pipeline), Some(photo)) = (&self.ctx, &self.pipeline, &self.photo)
        else {
            return;
        };
        let dest = photo.path.with_extension("png");
        let start = std::time::Instant::now();
        let result = render::export_png(ctx, pipeline, photo, &self.spec, &dest);
        match result {
            Ok((w, h)) => self.info(format!(
                "내보냄: {} ({w}x{h}, {:.0}ms)",
                dest.display(),
                start.elapsed().as_secs_f64() * 1000.0
            )),
            Err(e) => self.fail(format!("내보내기 실패: {e}")),
        }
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
            status_is_error,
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
                *status_is_error = true;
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
    /// 파일 선택 대화상자를 연다.
    Browse,
    Open,
    Changed,
    Reset,
    SaveXmp,
    Export,
}

/// UI를 구성하고 요청된 동작을 반환한다.
#[allow(clippy::too_many_arguments)]
fn ui(
    ctx: &egui::Context,
    spec: &mut EditSpec,
    path_input: &mut String,
    photo: Option<&OpenPhoto>,
    status: &str,
    status_is_error: bool,
    hsl_band: &mut usize,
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
            ui.horizontal(|ui| {
                if ui.button("찾아보기…").clicked() {
                    action = Action::Browse;
                }
                if ui.button("열기").clicked() {
                    action = Action::Open;
                }
            });
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                action = Action::Open;
            }
            ui.label(
                egui::RichText::new("탐색기에서 파일을 끌어다 놓아도 됩니다.")
                    .small()
                    .weak(),
            );

            // 오류는 **조작한 자리 바로 아래**에 보여준다. 패널 맨 아래에만 두면
            // 시선에서 멀어 "버튼이 아무 일도 하지 않는 것"으로 읽힌다.
            if status_is_error {
                ui.add_space(4.0);
                ui.colored_label(
                    egui::Color32::from_rgb(240, 120, 110),
                    egui::RichText::new(status).strong(),
                );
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

            let mut black = spec.black_point();
            if ui
                .add(
                    egui::Slider::new(&mut black, 0.0..=BLACK_POINT_MAX)
                        .text("블랙 포인트")
                        .fixed_decimals(3),
                )
                .changed()
            {
                spec.set_black_point(black);
                changed = true;
            }
            let mut white = spec.white_point();
            if ui
                .add(
                    egui::Slider::new(&mut white, WHITE_POINT_MIN..=WHITE_POINT_MAX)
                        .text("화이트 포인트")
                        .fixed_decimals(3),
                )
                .changed()
            {
                spec.set_white_point(white);
                changed = true;
            }
            ui.label(
                egui::RichText::new(
                    "범위 밖은 검정·흰색으로 잘립니다. 잘린 정보는 돌아오지 않습니다.",
                )
                .small()
                .weak(),
            );

            ui.separator();
            ui.label(egui::RichText::new("색상 밴드").strong());

            // 밴드를 하나 골라 조절한다. 여섯 밴드 × 세 값을 한꺼번에 두면 패널이
            // 넘치고, 사용자도 한 번에 한 색을 다룬다.
            ui.horizontal_wrapped(|ui| {
                for (i, name) in HSL_BAND_NAMES.iter().enumerate() {
                    // 값이 걸린 밴드는 이름 앞에 점을 붙여 한눈에 보이게 한다.
                    let touched = spec.hsl()[i].iter().any(|v| *v != 0.0);
                    let label = if touched {
                        format!("• {name}")
                    } else {
                        (*name).to_string()
                    };
                    ui.selectable_value(hsl_band, i, label);
                }
            });

            let band = (*hsl_band).min(HSL_BAND_NAMES.len() - 1);
            let current = spec.hsl()[band];
            let mut hue = current[0];
            let mut sat = current[1];
            let mut lum = current[2];
            let mut band_changed = false;

            if ui
                .add(
                    egui::Slider::new(&mut hue, -HSL_HUE_LIMIT..=HSL_HUE_LIMIT)
                        .text("색상")
                        .fixed_decimals(3),
                )
                .changed()
            {
                band_changed = true;
            }
            if ui
                .add(
                    egui::Slider::new(&mut sat, -HSL_GAIN_LIMIT..=HSL_GAIN_LIMIT)
                        .text("채도")
                        .fixed_decimals(2),
                )
                .changed()
            {
                band_changed = true;
            }
            if ui
                .add(
                    egui::Slider::new(&mut lum, -HSL_GAIN_LIMIT..=HSL_GAIN_LIMIT)
                        .text("휘도")
                        .fixed_decimals(2),
                )
                .changed()
            {
                band_changed = true;
            }
            if band_changed {
                spec.set_hsl_band(band, hue, sat, lum);
                changed = true;
            }
            ui.label(
                egui::RichText::new(
                    "색상은 회전 수입니다. 0.25가 90도이며 무채색은 움직이지 않습니다.",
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
                // 오류는 위쪽(조작한 자리)에 이미 보여주었다. 여기서는 정상 메시지만
                // 담당한다 — 같은 문구를 두 곳에 내면 시선이 갈린다.
                if !status_is_error {
                    ui.label(egui::RichText::new(status).small());
                }
            });
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 큰따옴표로 감싼 경로를 벗겨야 한다.
    ///
    /// Windows 탐색기의 "경로로 복사"가 이 형태를 준다. 벗기지 않으면 반드시 실패하고,
    /// 실패 메시지가 눈에 띄지 않으면 **"열기 버튼이 동작하지 않는다"** 로 보인다.
    #[test]
    fn strips_surrounding_double_quotes() {
        assert_eq!(
            normalize_path_input("\"C:\\사진\\a.ARW\""),
            PathBuf::from("C:\\사진\\a.ARW")
        );
    }

    /// 작은따옴표도 벗긴다. 일부 셸이 이 형태로 복사해 준다.
    #[test]
    fn strips_surrounding_single_quotes() {
        assert_eq!(
            normalize_path_input("'/home/me/a.arw'"),
            PathBuf::from("/home/me/a.arw")
        );
    }

    /// 앞뒤 공백과 줄바꿈을 벗긴다. 붙여넣기에 딸려오는 일이 흔하다.
    #[test]
    fn strips_whitespace() {
        assert_eq!(
            normalize_path_input("  /home/me/a.arw\n"),
            PathBuf::from("/home/me/a.arw")
        );
        assert_eq!(
            normalize_path_input("\t \"/home/me/a.arw\" "),
            PathBuf::from("/home/me/a.arw")
        );
    }

    /// 한쪽만 따옴표면 건드리지 않는다.
    ///
    /// 파일 이름에 따옴표가 들어갈 수 있다. 짝이 맞을 때만 벗기는 것이 안전하다.
    #[test]
    fn leaves_unbalanced_quotes_alone() {
        assert_eq!(
            normalize_path_input("\"/home/me/a.arw"),
            PathBuf::from("\"/home/me/a.arw")
        );
        assert_eq!(
            normalize_path_input("/home/me/it's.arw"),
            PathBuf::from("/home/me/it's.arw")
        );
    }

    /// 평범한 경로는 그대로 둔다.
    #[test]
    fn leaves_plain_paths_alone() {
        assert_eq!(
            normalize_path_input("C:\\photos\\a.ARW"),
            PathBuf::from("C:\\photos\\a.ARW")
        );
        assert_eq!(normalize_path_input(""), PathBuf::from(""));
    }

    /// 소니 ARW가 파일 선택 대화상자의 필터에 있어야 한다.
    ///
    /// 목록에 없어도 "모든 파일"로 열 수 있지만, 대화상자에서 보이지 않으면
    /// **지원하지 않는다고 오해하게 된다** — 실제로 그 문의를 받았다.
    #[test]
    fn dialog_filter_covers_common_brands() {
        for ext in [
            "arw", "cr2", "cr3", "nef", "raf", "dng", "orf", "rw2", "x3f", "3fr",
        ] {
            assert!(
                RAW_EXTENSIONS.contains(&ext),
                "{ext}가 파일 선택 필터에 없다"
            );
        }
    }

    /// 확장자는 소문자여야 한다. 대화상자 필터가 대소문자를 구분하는 구현이 있다.
    #[test]
    fn extensions_are_lowercase() {
        for ext in RAW_EXTENSIONS {
            assert_eq!(*ext, ext.to_lowercase(), "{ext}");
        }
    }
}
