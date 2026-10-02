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

mod auto_sync;
#[cfg(test)]
mod background_tests;
mod badges;
mod batch_history;
mod batch_relink;
mod batch_review;
#[cfg(test)]
mod batch_tests;
mod batch_xmp;
mod camera_analysis;
mod catalog_bundle;
#[cfg(test)]
mod color_edit_tests;
mod color_editor;
mod command_palette;
mod composition;
mod curve_editor;
mod denoise_editor;
#[cfg(test)]
mod denoise_tests;
#[cfg(test)]
mod detail_tests;
mod develop_left;
mod develop_tools;
mod diagnostics;
mod exif;
mod export;
mod export_queue;
#[cfg(all(test, feature = "libraw"))]
mod export_tests;
mod fonts;
mod global_history;
mod gpu_check;
mod grid;
mod grid_keyboard;
mod heif;
mod history;
mod history_review;
mod icc;
mod icon;
mod import_plan;
mod integrity;
mod lens_editor;
mod lens_profiles;
#[cfg(test)]
mod lens_tests;
mod library;
mod library_filters;
mod library_sources;
mod lr_keys;
mod mask_editor;
mod mask_grids;
mod memory_snapshot;
mod metadata_panel;
mod metrics;
mod photo_compare;
mod precision;
mod preset_browser;
#[cfg(all(test, feature = "libraw"))]
mod preset_gpu_tests;
mod preset_transfer;
mod presets;
mod preview_worker;
mod raster;
mod reference_view;
mod render;
mod replay;
mod resident_budget;
mod resume;
#[cfg(test)]
mod scale_tests;
#[cfg(all(test, feature = "libraw"))]
mod screenshot_tests;
#[cfg(test)]
mod session_tests;
mod sharpen_editor;
#[cfg(test)]
mod sharpen_tests;
mod shortcuts;
mod snapshot;
mod source_cache;
mod source_navigation;
mod source_worker;
mod spot_tool;
mod theme;
mod tiff_export;
#[cfg(test)]
mod tiff_tests;
mod trash_delete;
#[cfg(test)]
mod usability_tests;
mod user_preset_browser;
mod user_presets;
mod view;
mod window_chrome;
mod work_budget;
mod workflow;
mod workspace;
mod workspace_header;
mod workspace_keyboard;
mod workspace_ui;
mod xmp_rebuild;
mod xmp_review_view;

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
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// 사이드 패널 폭 (논리 픽셀).
const PANEL_WIDTH: f32 = theme::PANEL_WIDTH;

/// 창 초기 크기.
const INITIAL_SIZE: (u32, u32) = (1600, 1000);

/// 표시 자원을 다시 만들 기준. 목표 폭이 이 비율 이상 달라지면 재생성한다.
///
/// 창을 조금 끌 때마다 87MB를 다시 올리면 안 되고, 크게 바꿨을 때 흐린 그림을 계속
/// 보여줘도 안 된다. 1.4배는 배율 한 단계에 해당한다.
const REBUILD_RATIO: f32 = 1.4;

/// 창과 카탈로그 작업 스레드를 시작한다.
fn main() -> ExitCode {
    if std::env::args().skip(1).eq(["--version"]) {
        println!("{}", diagnostics::version());
        return ExitCode::SUCCESS;
    }
    if std::env::args().skip(1).eq(["--gpu-check"]) {
        return gpu_startup_check();
    }
    println!("시작: {}", diagnostics::version());
    let (initial, catalog) = match startup_arguments(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };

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
    app.catalog_override = catalog;
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("이벤트 루프 오류: {e}");
        return ExitCode::FAILURE;
    }
    if let Some(msg) = app.fatal.take() {
        eprintln!("오류: {msg}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// 창·카탈로그 없이 컴파일과 작은 실제 GPU 실행/읽기를 분리해 진단한다.
fn gpu_startup_check() -> ExitCode {
    println!("GPU 점검: {}", diagnostics::version());
    match gpu_check::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("GPU 점검 실패: {error}");
            ExitCode::FAILURE
        }
    }
}

/// 복원 사본을 명시적으로 다시 열 수 있도록 카탈로그 경로와 선택 RAW 인자를 분리한다.
fn startup_arguments(
    args: impl Iterator<Item = String>,
) -> Result<(Option<PathBuf>, Option<PathBuf>), String> {
    let mut args = args;
    let mut initial = None;
    let mut catalog = None;
    while let Some(arg) = args.next() {
        if arg == "--catalog" && catalog.is_none() {
            catalog = Some(PathBuf::from(
                args.next()
                    .ok_or("--catalog 뒤에 파일 경로가 필요합니다.")?,
            ));
        } else if arg.starts_with("--") || initial.is_some() {
            return Err("사용법: studio [--catalog 카탈로그.sqlite] [사진.RAW]".into());
        } else {
            initial = Some(PathBuf::from(arg));
        }
    }
    Ok((initial, catalog))
}

/// 창과 GPU가 준비된 뒤의 상태.
struct Live {
    window: Arc<Window>,
    cursor_position: Option<winit::dpi::PhysicalPosition<f64>>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    first_present: bool,
    blit: BlitPipeline,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
}

struct App {
    source_navigation: source_navigation::State,
    resume_state: Option<workspace::State>,
    layout_preferences: workspace_ui::Preferences,
    workspace_enabled: bool,
    workspace_restore_allowed: bool,
    recent_directory: Option<PathBuf>,
    export_directory: Option<PathBuf>,
    export_plan: Option<Result<export::Plan, String>>,
    export_plan_generation: u64,
    export_plan_pending: bool,
    clipboard_source: String,
    diagnostics: diagnostics::Diagnostics,
    support_open: bool,
    environment: String,
    export_selection: Option<Vec<photo_catalog::Photo>>,
    export_from_checks: bool,
    export_options: export::Options,
    /// 사용자 출력 프리셋(F2, 작업 공간에 저장).
    export_presets: Vec<export::ExportPreset>,
    /// 이전 설정으로 내보내기: 대상 확인이 충돌 없이 끝나면 바로 시작한다.
    export_auto_start: bool,
    exporting: bool,
    export_failed: Vec<export::Item>,
    export_rows: Vec<export_queue::Row>,
    export_retry: Option<Result<Vec<export_queue::RetryRow>, String>>,
    export_progress: String,
    history: history::History,
    global_history: global_history::State,
    history_review: history_review::State,
    clipboard: Option<EditSpec>,
    copy_groups: photo_core::copy_edits::CopyGroups,
    snapshot: snapshot::State,
    presets: presets::State,
    replay: replay::State,
    batch_undo: Vec<library::Save>,
    /// lensfun 자료 폴더(G8, 작업 공간 저장).
    lensfun_folder: Option<std::path::PathBuf>,
    /// 읽어 둔 lensfun 자료.
    lensfun: Option<(std::path::PathBuf, std::sync::Arc<lens_profiles::Database>)>,
    /// Auto Sync(G5).
    auto_sync: auto_sync::State,
    batch_history: batch_history::State,
    batch_review: batch_review::State,
    batch_relink: batch_relink::State,
    batch_xmp: batch_xmp::State,
    xmp_rebuild: xmp_rebuild::State,
    integrity: integrity::State,
    catalog_bundle: catalog_bundle::State,
    catalog_path: Option<PathBuf>,
    pending_bundle: Option<(PathBuf, catalog_bundle::Selection)>,
    view: view::ViewState,
    camera_analysis: camera_analysis::State,
    histogram_error: Option<String>,
    histogram_pending: bool,
    histogram_generation: u64,
    histogram_requested: Option<(PathBuf, EditSpec)>,
    catalog_override: Option<PathBuf>,
    metrics: metrics::Metrics,
    pending_input: Option<std::time::Instant>,
    /// 자동 저장 대기: 마지막으로 바뀐 편집·선별과 그 시각(ADR-0136, roadmap_131 A3).
    autosave: Option<(EditSpec, photo_catalog::Selection, std::time::Instant)>,
    /// 직전에 연 사진의 보정(Lightroom Previous, Ctrl+Alt+V).
    previous_spec: Option<EditSpec>,
    /// 직전에 연 사진(참조 보기의 기본 참조).
    previous_photo: Option<photo_catalog::Photo>,
    /// 참조 보기(Shift+R, D7).
    reference: reference_view::State,
    /// 진행 중인 대상 조정 끌기(E4).
    tat: Option<photo_core::tat::Drag>,
    /// 열린 사진의 스냅샷 목록(D3).
    snapshots: develop_left::Snapshots,
    /// 왼쪽 패널 사전 설정의 양 조절 상태(D6).
    left_presets: develop_left::Presets,
    /// 이력 패널에서 마우스를 올린 단계(화면 미리 보기 전용).
    history_hover: Option<(photo_catalog::PhotoId, EditSpec)>,
    /// 가져오기 창의 선택(열려 있을 때만).
    import_dialog: Option<import_plan::Options>,
    /// 진행 중인 복사·이동.
    import_job: Option<import_plan::Job>,
    ctx: Option<GpuContext>,
    pipeline: Option<DevelopPipeline>,
    live: Option<Live>,

    photo: Option<OpenPhoto>,
    current: Option<photo_catalog::Photo>,
    worker: Option<library::Worker>,
    grid: grid::Grid,
    busy: bool,
    after_save: AfterSave,
    close_ready: bool,
    close_requested: bool,
    spec: EditSpec,
    selection: photo_catalog::Selection,
    /// 다음 프레임에 현상을 다시 해야 하는가.
    dirty: bool,
    preview_worker: Option<preview_worker::Worker>,
    preview_source: Option<(PathBuf, Arc<photo_core::raw_frame::RawFrame>)>,
    preview_generation: u64,
    preview_pending: bool,
    preview_requested_view: Option<view::ViewState>,
    preview_published_view: Option<view::ViewState>,
    preview_present: Option<(
        std::time::Instant,
        f64,
        f64,
        f64,
        Option<std::time::Instant>,
    )>,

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
    xmp_review: Option<(photo_catalog::Photo, Option<Vec<u8>>)>,
}

impl Drop for App {
    /// 창·표시 파이프라인·현상 파이프라인·열린 사진의 GPU 자원을 컨텍스트보다 먼저, 수명 락 안에서 놓는다.
    ///
    /// 필드는 선언 순서로 해제되어 `ctx`가 이 자원들보다 먼저 놓인다. 그러면 마지막 디바이스 참조를
    /// 쥔 자원의 해제에서 `vkDestroyDevice`가 락 밖으로 일어나, 종료 중인 작업자 스레드의 컨텍스트
    /// 생성·해제와 겹칠 수 있다(ADR-0122). 미리보기 작업자는 같은 디바이스의 복제본을 쥐고 있으며,
    /// 그 스레드도 자원을 먼저 놓은 뒤 복제본을 놓는다.
    fn drop(&mut self) {
        if let Some(ctx) = self.ctx.take() {
            ctx.release_with((self.live.take(), self.pipeline.take(), self.photo.take()));
        }
    }
}

impl App {
    /// 시작 인자는 창을 만든 뒤 비동기로 연다.
    fn new(initial: Option<PathBuf>) -> Self {
        Self {
            source_navigation: Default::default(),
            resume_state: None,
            layout_preferences: Default::default(),
            workspace_enabled: false,
            workspace_restore_allowed: true,
            recent_directory: None,
            export_directory: None,
            export_plan: None,
            export_plan_generation: 0,
            export_plan_pending: false,
            clipboard_source: String::new(),
            diagnostics: Default::default(),
            support_open: false,
            environment: "GPU·카탈로그 초기화 전".into(),
            catalog_override: None,
            export_selection: None,
            export_from_checks: false,
            export_options: Default::default(),
            export_presets: Vec::new(),
            export_auto_start: false,
            exporting: false,
            export_failed: Vec::new(),
            export_rows: Vec::new(),
            export_retry: None,
            export_progress: String::new(),
            history: Default::default(),
            global_history: Default::default(),
            history_review: Default::default(),
            clipboard: None,
            copy_groups: Default::default(),
            snapshot: Default::default(),
            presets: Default::default(),
            replay: Default::default(),
            batch_undo: Vec::new(),
            lensfun_folder: None,
            lensfun: None,
            auto_sync: Default::default(),
            batch_history: Default::default(),
            batch_review: Default::default(),
            batch_relink: Default::default(),
            batch_xmp: Default::default(),
            xmp_rebuild: Default::default(),
            integrity: Default::default(),
            catalog_bundle: Default::default(),
            catalog_path: None,
            pending_bundle: None,
            view: view::ViewState::default(),
            camera_analysis: Default::default(),
            histogram_error: None,
            histogram_pending: false,
            histogram_generation: 0,
            histogram_requested: None,
            metrics: metrics::Metrics::from_environment(),
            pending_input: None,
            autosave: None,
            import_dialog: None,
            history_hover: None,
            previous_spec: None,
            previous_photo: None,
            reference: Default::default(),
            tat: None,
            snapshots: Default::default(),
            left_presets: Default::default(),
            import_job: None,
            ctx: None,
            pipeline: None,
            live: None,
            photo: None,
            current: None,
            worker: None,
            grid: grid::Grid::default(),
            busy: false,
            after_save: AfterSave::None,
            close_ready: false,
            close_requested: false,
            spec: EditSpec::neutral(),
            selection: photo_catalog::Selection::default(),
            dirty: false,
            preview_worker: None,
            preview_source: None,
            preview_generation: 0,
            preview_pending: false,
            preview_requested_view: None,
            preview_published_view: None,
            preview_present: None,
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
            xmp_review: None,
        }
    }

    /// 정상 상태 메시지를 설정한다.
    fn info(&mut self, msg: String) {
        self.diagnostics.record("정보", &msg);
        self.status = msg;
        self.status_is_error = false;
    }

    /// 오류 상태 메시지를 설정한다.
    fn fail(&mut self, msg: String) {
        self.suspend_snapshot();
        self.diagnostics.record("오류", &msg);
        self.status = msg;
        self.status_is_error = true;
    }

    /// 미저장 편집을 먼저 커밋하도록 요청하고 새 RAW는 작업 스레드에서 연다.
    fn open(&mut self, path: PathBuf, target_width: u32) {
        self.open_with(path, None, target_width);
    }

    /// 카탈로그 사진을 ID로 연다. 가상 사본은 마스터와 경로가 같아 ID로만 구분된다.
    fn open_photo(&mut self, id: photo_catalog::PhotoId) {
        let path = self
            .grid
            .photos
            .iter()
            .chain(self.current.iter())
            .find(|p| p.id == id)
            .map(|p| p.path.clone());
        match path {
            Some(path) => self.open_with(path, Some(id), self.image_target_width()),
            None => self
                .fail("목록에서 사진을 찾지 못했습니다. 목록을 새로 고친 뒤 다시 여세요.".into()),
        }
    }

    /// 원본을 연다. `photo`가 있으면 그 경로의 카탈로그 사진 가운데 그 ID(가상 사본 포함)를 연다.
    fn open_with(
        &mut self,
        path: PathBuf,
        photo: Option<photo_catalog::PhotoId>,
        _target_width: u32,
    ) {
        if let Err(error) = validate_raw_input(&path) {
            self.fail(error);
            return;
        }
        if self.busy && !self.source_can_navigate() {
            return;
        }
        // Lightroom Previous: 다른 사진으로 넘어갈 때 지금 보정을 기억한다.
        if self.photo.is_some()
            && self
                .current
                .as_ref()
                .is_some_and(|p| p.path != path || photo.as_ref().is_some_and(|id| *id != p.id))
        {
            self.previous_spec = Some(self.spec);
            self.previous_photo = self.current.clone();
        }
        self.cancel_preset();
        self.close_precision();
        self.camera_analysis.clear();
        self.histogram_pending = false;
        self.histogram_error = None;
        self.histogram_requested = None;
        self.histogram_generation = self.histogram_generation.wrapping_add(1);
        let save = self.pending_edit();
        let awaiting_save = save.is_some();
        if self.request(library::Command::Open {
            path: path.clone(),
            photo: photo.clone(),
            save,
        }) {
            self.snapshot = Default::default();
            self.history_review = Default::default();
            self.source_navigation
                .begin(path.clone(), photo, awaiting_save);
            self.busy = true;
            self.after_save = AfterSave::Opening;
            self.info(format!("{} 열기 준비 중…", path.display()));
        }
    }

    /// 선행 저장 확인 전에는 재요청·취소로 저장 오류를 가리지 않는다.
    fn source_can_navigate(&self) -> bool {
        self.worker.is_some()
            && self.busy
            && self.after_save == AfterSave::Opening
            && !self.source_navigation.awaiting_save
            && self.pending_edit().is_none()
    }

    /// 화면 값과 마지막 커밋을 비교한다. 현상 dirty와 저장 여부는 별개다.
    fn pending_edit(&self) -> Option<library::Save> {
        self.current
            .as_ref()
            .filter(|p| {
                p.spec != self.spec
                    || p.selection != self.selection
                    || self
                        .history
                        .needs_save(&p.id, self.spec, p.history.as_ref())
            })
            .map(|photo| library::Save {
                journal: Some({
                    let mut journal = self.history.journal(&photo.id, self.spec);
                    if journal.specs.len() == 1 && photo.spec != self.spec {
                        journal.specs.insert(0, photo.spec);
                        journal.cursor = 1;
                    }
                    journal
                }),
                operation: None,
                photo: photo.clone(),
                spec: self.spec,
                selection: self.selection.clone(),
            })
    }

    /// 두 XMP 창이 한 작업만 소유하며 미저장 값은 명시 저장·재검토 뒤 적용한다.
    fn xmp_request_allowed(&mut self, applying: bool) -> bool {
        let error = if self.batch_xmp.pending || self.xmp_rebuild.pending {
            Some("진행 중인 XMP 작업을 마치거나 취소한 뒤 다시 요청하세요.")
        } else if self.grid.importing || self.grid.preparing || self.exporting {
            Some("진행 중인 가져오기·전체 준비·출력을 마친 뒤 XMP 작업을 요청하세요.")
        } else if applying
            && (self.pending_edit().is_some()
                || self.presets.draft.is_some()
                || self.presets.precision.is_some())
        {
            Some(
                "미저장 편집 또는 보정 초안이 있습니다. 편집을 확정·저장한 뒤 최신 기준으로 재검토하세요.",
            )
        } else {
            None
        };
        if let Some(error) = error {
            self.fail(error.into());
            false
        } else {
            true
        }
    }

    /// 배경 XMP 알림은 전경 작업·저장 실패·미저장 편집의 상태 문구를 덮지 않는다.
    fn xmp_notice(&mut self, message: String, error: bool) {
        if !self.busy && !self.status_is_error && self.pending_edit().is_none() {
            if error {
                self.fail(message);
            } else {
                self.info(message);
            }
        }
    }

    /// 늦은 결과는 최신 사진만 갱신하고 후속 화면 편집·선별·초안을 유지한다.
    fn accept_xmp_photo(&mut self, photo: photo_catalog::Photo) {
        let Some(current) = self.current.as_ref() else {
            return;
        };
        if current.id != photo.id || current.revision > photo.revision {
            return;
        }
        let preserve = self.pending_edit().is_some()
            || self.presets.draft.is_some()
            || self.presets.precision.is_some();
        if !preserve {
            self.history.observe(&photo.id, self.spec, false);
            self.history.observe(&photo.id, photo.spec, false);
            self.spec = photo.spec;
            self.selection = photo.selection.clone();
            self.dirty = true;
        }
        self.current = Some(photo);
    }

    /// 요청 큐 포화를 UI 오류로 알리고 현재 사진과 입력 값을 유지한다.
    fn request(&mut self, command: library::Command) -> bool {
        let result = self
            .worker
            .as_ref()
            .ok_or_else(|| "카탈로그가 준비되지 않았습니다.".to_string())
            .and_then(|worker| worker.request(command));
        match result {
            Ok(()) => true,
            Err(e) => {
                self.fail(e);
                false
            }
        }
    }

    /// 탐색 세대를 올려 빠른 검색·정렬·페이지 전환의 늦은 응답을 폐기한다.
    /// 다른 검색 조건은 유지한 채 라이브러리 범위만 바꿔 첫 페이지를 조회한다.
    fn select_source(&mut self, source: photo_catalog::Source) {
        if self.grid.filter.source == source {
            return;
        }
        let filter = photo_catalog::Filter {
            source,
            ..self.grid.filter.clone()
        };
        self.grid.restore_filter_source(&filter);
        self.handle(Action::Search(filter));
    }

    fn request_page(&mut self, offset: u32, filter: photo_catalog::Filter) -> bool {
        let result = self
            .worker
            .as_ref()
            .ok_or_else(|| "카탈로그가 준비되지 않았습니다.".to_string())
            .and_then(|worker| worker.page(offset, filter));
        self.metrics.record_page_request(result.is_ok());
        match result {
            Ok(_) => {
                self.grid.query_pending = true;
                true
            }
            Err(error) => {
                self.fail(error);
                false
            }
        }
    }

    /// 저장 응답 후 이동·종료한다. 실패하면 현재 화면에 미저장 값을 남긴다.
    fn save(&mut self, after: AfterSave) {
        if self.busy
            && !(after == AfterSave::Close
                && self.after_save == AfterSave::Opening
                && self.pending_edit().is_none())
        {
            return;
        }
        self.cancel_preset();
        self.close_precision();
        if after == AfterSave::Close {
            let pending = self.pending_edit();
            if self.worker.is_none() && pending.is_none() {
                self.close_ready = true;
                return;
            }
            let command = if self.workspace_enabled {
                library::Command::ShutdownWorkspace {
                    save: pending,
                    state: Box::new(self.workspace_snapshot()),
                }
            } else {
                library::Command::Shutdown(pending)
            };
            if self.request(command) {
                self.busy = true;
                self.after_save = AfterSave::Close;
                self.info("저장과 진행 중인 파일 작업을 마치고 종료합니다…".into());
            }
            return;
        }
        if let Some(save) = self.pending_edit() {
            if self.request(library::Command::Save(save)) {
                self.busy = true;
                self.after_save = after;
                self.info("편집 저장 중…".into());
            }
        } else {
            self.finish_save(after);
        }
    }

    /// 저장을 확인한 이후에만 라이브러리 복귀 또는 정상 종료를 진행한다.
    fn finish_save(&mut self, after: AfterSave) {
        match after {
            AfterSave::None | AfterSave::Opening => {}
            AfterSave::Reproduction => self.save_reproduction(),
            AfterSave::ReplayExport => self.export_replay(),
            AfterSave::UndoBatch => self.undo_batch(),
            AfterSave::ExportBatch => self.export_batch(),
            AfterSave::ExportPrevious => {
                // 여러 장을 골랐거나 라이브러리면 선택 전체, 아니면 현재 사진을 마지막 설정·폴더로 내보낸다.
                if self.grid.shown || self.grid.selected.len() > 1 {
                    self.export_batch();
                } else {
                    self.export_from_checks = false;
                    self.invalidate_export_plan();
                    self.export_selection = self.current.clone().map(|p| vec![p]);
                }
                self.export_directory = self.recent_directory.clone();
                self.export_auto_start = true;
                self.plan_export();
            }
            AfterSave::Library => {
                self.grid.shown = true;
                self.request_page(self.grid.offset, self.grid.filter.clone());
            }
            AfterSave::Close => self.close_ready = true,
            AfterSave::ReplayOutput(output) => {
                self.export_options = output.options(&self.export_options);
                self.finish_save(AfterSave::Export);
                self.info(
                    "기록의 출력 조건을 가져왔습니다. 폴더와 파일명을 확인한 뒤 내보내세요.".into(),
                );
            }
            AfterSave::Export => {
                self.export_from_checks = false;
                self.invalidate_export_plan();
                self.export_directory = None;
                self.export_selection = self.current.clone().map(|p| vec![p]);
            }
            AfterSave::BundleBackup => {
                if let Some((destination, selection)) = self.pending_bundle.take() {
                    let state = Box::new(self.workspace_snapshot());
                    if self.request(library::Command::BundleCreate {
                        destination,
                        workspace: state,
                        selection,
                    }) {
                        self.busy = true;
                        self.catalog_bundle.pending = true;
                        self.info("같은 논리 시점의 DB와 선택 설정을 묶는 중…".into());
                    }
                }
            }
        }
    }

    /// 결과를 한 프레임에 두 개까지만 소비한다. GPU 업로드는 UI 스레드에 모은다.
    fn poll_worker(&mut self) {
        self.poll_import_job();
        // 보정 전 비교 중 자르기·방향이 바뀌면 같은 구도로 다시 요청한다.
        if let Some(photo) = self.before_photo()
            && self.reference.before_stale(&photo)
        {
            let mode = self.reference.mode;
            self.reference.set_before(photo, mode, self.worker.as_ref());
        }
        if let Some(id) = self.grid.metadata.take_load() {
            self.request(library::Command::LoadInfo(id));
        }
        if self.photo.is_some()
            && let Some(photo) = self
                .snapshots
                .needs_load(self.current.as_ref().map(|p| &p.id))
        {
            self.request(library::Command::Snapshot {
                photo,
                change: library::SnapshotChange::List,
            });
        }
        if let Some(worker) = &self.worker {
            self.diagnostics
                .responsiveness(false, worker.command_report());
        }
        for _ in 0..2 {
            let Some(worker) = self.worker.as_ref() else {
                break;
            };
            match worker.events.try_recv() {
                Ok(event) => self.receive(event),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    if self.batch_xmp.pending {
                        self.batch_xmp.inventoried(Err("카탈로그 작업자 연결이 끊겼습니다. 재시작 후 최신 기준으로 검토하세요.".into()));
                    }
                    if self.xmp_rebuild.pending {
                        self.xmp_rebuild.inventoried(Err("카탈로그 작업자 연결이 끊겼습니다. 재시작 후 최신 기준으로 검토하세요.".into()));
                    }
                    self.busy = false;
                    self.grid.importing = false;
                    self.grid.preparing = false;
                    self.close_requested = false;
                    self.after_save = AfterSave::None;
                    if !self.status_is_error {
                        self.fail(
                            "카탈로그 작업이 중단되었습니다. 현재 편집은 화면에 유지됩니다.".into(),
                        );
                    }
                    break;
                }
            }
        }
    }

    /// 작업 종류별 결과를 적용한다. 관계없는 오류는 편집 전환 잠금을 풀지 않는다.
    fn receive(&mut self, event: library::Event) {
        match event {
            library::Event::Sources(result) => {
                if let Err(error) = &result {
                    self.diagnostics.record("라이브러리 소스 오류", error);
                }
                if let Some(source) = self.grid.sources.receive(result, &self.grid.filter.source) {
                    self.select_source(source);
                }
            }
            library::Event::Info { id, result } => match result {
                Ok(info) => self.grid.metadata.receive(&id, info),
                Err(error) => self.fail(format!("사진 정보를 읽지 못했습니다: {error}")),
            },
            library::Event::InfoSaved(result) => match result {
                Ok(photo) => {
                    self.grid.metadata.receive(&photo.id, photo.info.clone());
                    self.info("메타데이터를 저장했습니다.".into());
                }
                Err(error) => self.fail(format!("메타데이터를 저장하지 못했습니다: {error}")),
            },
            library::Event::VirtualCopyCreated(result) => {
                self.busy = false;
                match result {
                    Ok(copy) => {
                        self.info(format!("{}을 만들었습니다.", grid::display_name(&copy)));
                        // Lightroom처럼 새 사본으로 옮긴다. 현상 중이면 사본을 열고, 라이브러리면 커서만 옮긴다.
                        if !self.grid.shown && self.photo.is_some() {
                            let width = self.image_target_width();
                            self.open_with(copy.path.clone(), Some(copy.id.clone()), width);
                        } else {
                            self.grid.keyboard.point_to(copy.id.clone());
                        }
                    }
                    Err(error) => self.fail(format!("가상 사본을 만들지 못했습니다: {error}")),
                }
            }
            library::Event::Snapshots { photo, rows, error } => {
                if self.current.as_ref().is_some_and(|p| p.id == photo) {
                    match rows {
                        Ok(rows) => {
                            self.snapshots.rows = rows;
                            self.snapshots.photo = Some(photo);
                        }
                        Err(e) => self.fail(format!("스냅샷을 읽지 못했습니다: {e}")),
                    }
                    self.snapshots.requested = None;
                }
                if let Some(error) = error {
                    self.fail(format!("스냅샷 변경 실패: {error}"));
                }
            }
            library::Event::PhotoRenamed(result) => {
                self.busy = false;
                match result {
                    Ok(photo) => {
                        self.info(format!(
                            "이름을 바꿨습니다: {}",
                            photo.path.file_name().unwrap_or_default().to_string_lossy()
                        ));
                        self.grid.saved(&photo);
                    }
                    Err(error) => self.fail(format!("이름 바꾸기 실패: {error}")),
                }
            }
            library::Event::PhotosTrashed(result) => {
                self.busy = false;
                match result {
                    Ok(report) => {
                        self.diagnostics.record(
                            "디스크에서 삭제",
                            &format!(
                                "카탈로그 {}장 · 휴지통 파일 {}개 · 실패 {}",
                                report.removed,
                                report.trashed,
                                report.failed.len()
                            ),
                        );
                        if let Some(first) = report.failed.first() {
                            self.fail(format!(
                                "휴지통으로 보내지 못한 {}장은 카탈로그에 남겼습니다 — {first}",
                                report.failed.len()
                            ));
                        } else {
                            self.info(format!(
                                "{}장을 카탈로그에서 빼고 파일 {}개를 휴지통으로 보냈습니다.",
                                report.removed, report.trashed
                            ));
                        }
                    }
                    Err(error) => self.fail(format!("디스크에서 삭제 실패: {error}")),
                }
            }
            library::Event::PhotosRemoved(result) => {
                self.busy = false;
                match result {
                    Ok(count) => {
                        self.diagnostics
                            .record("카탈로그 제거", &format!("{count}장 · 원본·XMP 유지"));
                        self.info(format!(
                            "카탈로그에서 {count}장을 제거했습니다 · 원본 파일과 XMP는 그대로입니다."
                        ));
                    }
                    Err(error) => self.fail(format!("카탈로그 제거 실패: {error}")),
                }
            }
            library::Event::CollectionChanged(result) => {
                if let Err(error) = &result {
                    self.diagnostics.record("컬렉션 변경 실패", error);
                }
                self.grid.sources.message = Some(result);
            }
            library::Event::GlobalHistory(result) => {
                self.busy = false;
                self.global_history.shown = true;
                match result {
                    Ok(rows) => {
                        self.global_history.rows = rows;
                        self.global_history.message.clear();
                    }
                    Err(error) => self.global_history.message = error,
                }
            }
            library::Event::GlobalHistoryApplied(rows, photos) => {
                self.busy = false;
                self.global_history.rows = rows;
                self.global_history.message = format!(
                    "{}사진 저장 완료. 각 사진의 결과를 확인하세요.",
                    photos.len()
                );
                for photo in photos {
                    self.history
                        .restore(&photo.id, photo.spec, photo.history.as_ref());
                    if self.current.as_ref().is_some_and(|p| p.id == photo.id) {
                        self.spec = photo.spec;
                        self.selection = photo.selection.clone();
                        self.current = Some(photo.clone());
                        self.dirty = true;
                        self.history_review = Default::default();
                        self.snapshot = Default::default();
                    }
                    self.grid.saved(&photo);
                }
            }
            library::Event::IntegrityInspected(result) => {
                self.busy = false;
                if let Ok(report) = &result {
                    let summary = report.summary();
                    self.diagnostics.record("카탈로그 무결성", &summary);
                    self.info(format!("읽기 전용 무결성 점검 완료 · {summary}"));
                } else if let Err(error) = &result {
                    self.fail(error.clone());
                }
                self.integrity.inspected(result);
            }
            library::Event::MaskRastersPruned(result) => {
                self.busy = false;
                match &result {
                    Ok(removed) => {
                        let message = format!("사용되지 않는 마스크 격자 {removed}개 정리");
                        self.diagnostics.record("마스크 격자 정리", &message);
                        self.info(message);
                    }
                    Err(error) => self.fail(error.clone()),
                }
                self.integrity.pruned(result);
            }
            library::Event::IntegrityVerified(result) => {
                self.busy = false;
                if let Ok(message) = &result {
                    self.diagnostics.record("무결성 보고서 재검증", message);
                    self.info(message.clone());
                } else if let Err(error) = &result {
                    self.fail(error.clone());
                }
                self.integrity.verified(result);
            }
            library::Event::XmpScopeChecked {
                rebuild,
                request,
                result,
            } => {
                let notice = if rebuild {
                    &mut self.xmp_rebuild.range_notice
                } else {
                    &mut self.batch_xmp.range_notice
                };
                notice.checked(request, result);
            }
            library::Event::XmpRebuildInventory(result) => {
                if !self.xmp_rebuild.pending {
                    return;
                }
                if let Ok(review) = &result {
                    self.diagnostics.record(
                        "XMP 재구축 인벤토리",
                        &format!("범위 {} · {}", review.rows.len(), review.summary()),
                    );
                    self.xmp_notice(
                        format!("XMP 재구축 계획 준비 완료 · {}장", review.rows.len()),
                        false,
                    );
                } else if let Err(error) = &result {
                    self.xmp_notice(error.clone(), true);
                }
                self.xmp_rebuild.inventoried(result);
            }
            library::Event::XmpApplyProgress(progress) => {
                if progress.rebuild && self.xmp_rebuild.pending {
                    self.xmp_rebuild.progress = Some(progress);
                } else if !progress.rebuild && self.batch_xmp.pending {
                    self.batch_xmp.progress = Some(progress);
                }
            }
            library::Event::XmpRebuildApplied(result) => {
                if !self.xmp_rebuild.pending {
                    return;
                }
                match result {
                    Ok(outcome) => {
                        let summary = outcome.review.summary();
                        let photos = self.xmp_rebuild.finished(Ok(outcome)).unwrap_or_default();
                        self.diagnostics.record("XMP 재구축 결과", &summary);
                        self.xmp_notice(format!("XMP 재구축 완료 · {summary}"), false);
                        for photo in photos {
                            self.accept_xmp_photo(photo);
                        }
                    }
                    Err(error) => {
                        let _ = self.xmp_rebuild.finished(Err(error.clone()));
                        self.xmp_notice(error, true);
                    }
                }
            }
            library::Event::BatchXmpInventory(result) => {
                if !self.batch_xmp.pending {
                    return;
                }
                if let Ok(review) = &result {
                    self.diagnostics.record(
                        "XMP 일괄 인벤토리",
                        &format!("범위 {} · {}", review.rows.len(), review.summary()),
                    );
                    self.xmp_notice(
                        format!("XMP sidecar 검토 준비 완료 · {}장", review.rows.len()),
                        false,
                    );
                } else if let Err(error) = &result {
                    self.xmp_notice(error.clone(), true);
                }
                self.batch_xmp.inventoried(result);
            }
            library::Event::BatchXmpApplied(result) => {
                if !self.batch_xmp.pending {
                    return;
                }
                match result {
                    Ok(outcome) => {
                        let summary = outcome.review.summary();
                        let photos = self.batch_xmp.finished(Ok(outcome)).unwrap_or_default();
                        self.grid.invalidate_sources(&photos);
                        for photo in &photos {
                            self.accept_xmp_photo(photo.clone());
                        }
                        self.diagnostics.record(
                            "XMP 일괄 반영",
                            &format!("범위 {} · {summary}", photos.len()),
                        );
                        self.xmp_notice(format!("XMP 일괄 반영 완료 · {summary}"), false);
                    }
                    Err(error) => {
                        let _ = self.batch_xmp.finished(Err(error.clone()));
                        self.xmp_notice(error, true);
                    }
                }
            }
            library::Event::BatchRelinkInventory(result) => {
                self.busy = false;
                if let Ok(inventory) = &result {
                    self.diagnostics.record(
                        "원본 재연결 인벤토리",
                        &format!(
                            "범위 {} · 온라인 {} · 누락 {} · 변경 {} · 해시 없음 {}{}",
                            inventory.rows.len(),
                            inventory.online,
                            inventory.missing,
                            inventory.changed,
                            inventory.unhashed,
                            if inventory.ambiguous_root {
                                " · 공통 루트 모호"
                            } else {
                                ""
                            }
                        ),
                    );
                }
                if let Err(error) = &result {
                    self.fail(error.clone());
                }
                self.batch_relink.inventoried(result);
            }
            library::Event::BatchRelinkReview(result) => {
                self.busy = false;
                if let Ok(review) = &result {
                    self.diagnostics.record(
                        "원본 재연결 검토",
                        &format!(
                            "범위 {} · SHA-256 일치 {} · 내용 검사 {}",
                            review.rows.len(),
                            review.ready_count(),
                            review.verified
                        ),
                    );
                    self.info(format!(
                        "원본 재연결 검토 완료 · 확인된 후보 {}장",
                        review.ready_count()
                    ));
                } else if let Err(error) = &result {
                    self.fail(error.clone());
                }
                self.batch_relink.reviewed(result);
            }
            library::Event::BatchRelinkApplied(result) => {
                self.busy = false;
                self.request(library::Command::Sources);
                match result {
                    Ok(outcome) => {
                        let count = outcome.photos.len();
                        self.grid.invalidate_sources(&outcome.photos);
                        for photo in &outcome.photos {
                            if self
                                .current
                                .as_ref()
                                .is_some_and(|current| current.id == photo.id)
                            {
                                self.suspend_snapshot();
                                self.snapshot = Default::default();
                                self.history_review = Default::default();
                                self.current = Some(photo.clone());
                            }
                        }
                        self.diagnostics.record(
                            "원본 재연결 적용",
                            &format!("성공 {count} · XMP 검토 대기 {count}"),
                        );
                        self.info(format!(
                            "원본 {count}장 재연결 완료 · 새 위치 XMP를 검토하세요."
                        ));
                        let _ = self.batch_relink.finished(Ok(outcome));
                    }
                    Err(error) => {
                        let _ = self.batch_relink.finished(Err(error.clone()));
                        self.fail(error);
                    }
                }
            }
            library::Event::BundleCreated(result) => {
                self.busy = false;
                let result = result.map(|preview| {
                    format!(
                        "카탈로그 작업 묶음 저장 완료 · {}개 항목 · {}바이트",
                        preview.files.len(),
                        preview.total_bytes
                    )
                });
                if let Some(message) = self.catalog_bundle.finished(result.clone()) {
                    self.info(message);
                } else if let Err(error) = result {
                    self.fail(error);
                }
            }
            library::Event::BundleInspected { source, result } => {
                self.busy = false;
                if let Err(error) = &result {
                    self.fail(error.clone());
                } else {
                    self.info(
                        "묶음 구조와 모든 SHA-256 검증 완료 · 복원 항목을 확인하세요.".into(),
                    );
                }
                self.catalog_bundle.inspected(source, result);
            }
            library::Event::BundleRestored(result) => {
                self.busy = false;
                match result {
                    Ok((path, restored, diagnostics)) => {
                        self.workspace_restore_allowed = true;
                        self.receive(library::Event::Restored(path));
                        let detail = if diagnostics.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", diagnostics.join("; "))
                        };
                        let message = format!(
                            "카탈로그 작업 묶음 복원 완료 · {}개 항목{detail}",
                            restored.len()
                        );
                        self.catalog_bundle.finished(Ok(message.clone()));
                        self.info(message);
                    }
                    Err(error) => {
                        self.catalog_bundle.finished(Err(error.clone()));
                        self.fail(error);
                    }
                }
            }
            library::Event::PresetTransfer(result) => {
                self.busy = false;
                match result {
                    Ok(preset_transfer::Outcome::Review(package)) => {
                        self.presets.users.transfer =
                            Some(preset_transfer::Review::import(package));
                    }
                    Ok(preset_transfer::Outcome::Exported) => {
                        self.presets.users.transfer = None;
                        self.info("선택한 정의를 새 이동 파일에 저장했습니다.".into());
                    }
                    Ok(preset_transfer::Outcome::Imported(collection)) => {
                        self.presets.users.transfer = None;
                        self.receive(library::Event::UserPresets {
                            requested: true,
                            result: Ok(collection),
                        });
                    }
                    Err(error) => {
                        if let Some(review) = &mut self.presets.users.transfer {
                            review.error = Some(error.clone());
                        }
                        self.fail(error);
                    }
                }
            }
            library::Event::UserPresets { requested, result } => {
                if requested {
                    self.busy = false;
                }
                self.cancel_preset();
                match result {
                    Ok(collection) => {
                        self.presets.users.definitions = collection.definitions;
                        self.presets.users.error = None;
                        if requested {
                            self.info("사용자 사전 설정 목록을 반영했습니다.".into());
                            if let Some(photo) = &self.current {
                                self.presets.open(photo.id.clone(), self.spec);
                            }
                        }
                    }
                    Err(error) => {
                        self.presets.users.error = Some(error.clone());
                        self.fail(error);
                        if requested && let Some(photo) = &self.current {
                            self.presets.open(photo.id.clone(), self.spec);
                        }
                    }
                }
            }
            library::Event::ExportPlan { generation, result } => {
                if generation == self.export_plan_generation && self.export_selection.is_some() {
                    let ready = matches!(&result, Ok(plan) if plan.conflicts.is_empty());
                    self.export_plan = Some(result);
                    self.export_plan_pending = false;
                    // 이전 설정으로 내보내기: 충돌이 없으면 대화상자 없이 시작하고, 있으면 대화상자에서 보인다.
                    if std::mem::take(&mut self.export_auto_start) && ready {
                        self.start_export();
                    }
                }
            }
            library::Event::Workspace(state) => self.restore_workspace(state),
            library::Event::BatchHistory { result, fallback } => {
                if self.batch_history.pending {
                    self.busy = false;
                }
                self.batch_history.pending = false;
                match result {
                    Ok(collection) => self.batch_history.loaded(collection),
                    Err(error) => {
                        if let Some(entry) = fallback {
                            self.batch_history.append_failed(entry, error.clone());
                        } else {
                            self.batch_history.error = Some(error.clone());
                        }
                        self.fail(error);
                    }
                }
            }
            library::Event::BatchHistoryLocations(locations) => {
                let current_page: std::collections::HashSet<_> = self
                    .grid
                    .photos
                    .iter()
                    .map(|photo| photo.id.clone())
                    .collect();
                self.batch_history.located(
                    locations
                        .into_iter()
                        .map(|(id, location)| {
                            let location = match location {
                                batch_history::Location::OutsidePage(revision)
                                    if photo_catalog::PhotoId::parse(&id).is_some_and(
                                        |photo_id| current_page.contains(&photo_id),
                                    ) =>
                                {
                                    batch_history::Location::CurrentPage(revision)
                                }
                                location => location,
                            };
                            (id, location)
                        })
                        .collect(),
                );
            }
            library::Event::SourceTarget { generation, path } => {
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| worker.source_generation() == generation)
                {
                    let photo = self
                        .source_navigation
                        .photo
                        .clone()
                        .filter(|_| self.source_navigation.path.as_ref() == Some(&path));
                    self.source_navigation.begin(path, photo, false);
                }
            }
            library::Event::SourceProgress(progress) => {
                self.diagnostics.responsiveness(
                    true,
                    format!(
                        "source active≤1 pending={} phase={} elapsed_ms={:.3}; generation={}",
                        usize::from(progress.pending),
                        progress.phase,
                        progress.started.elapsed().as_secs_f64() * 1000.,
                        progress.generation
                    ),
                );
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| worker.source_generation() == progress.generation)
                    && self.after_save == AfterSave::Opening
                {
                    self.status = format!(
                        "{} · {:.1}초{}",
                        progress.phase,
                        progress.started.elapsed().as_secs_f64(),
                        if progress.pending {
                            " · 최신 선택 대기"
                        } else {
                            ""
                        }
                    );
                    self.status_is_error = false;
                }
            }
            library::Event::OpenFailed {
                generation,
                message,
            } => {
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| worker.source_generation() == generation)
                {
                    self.busy = false;
                    self.after_save = AfterSave::None;
                    self.resume_state = None;
                    self.close_requested = false;
                    self.source_navigation.fail(message.clone());
                    self.fail(message);
                }
            }
            library::Event::OpenCancelled(generation) => {
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| worker.source_generation() == generation)
                    && self.after_save == AfterSave::Opening
                {
                    self.busy = false;
                    self.after_save = AfterSave::None;
                    self.source_navigation.clear();
                    self.resume_state = None;
                    self.info("원본 준비를 취소했습니다. 기존 사진과 보정은 유지합니다.".into());
                }
            }
            library::Event::Workload(report) => {
                self.diagnostics.workload(report);
            }
            library::Event::ExportResults(rows) => {
                self.export_failed = rows
                    .iter()
                    .filter(|row| row.status.retryable())
                    .map(|row| row.item.clone())
                    .collect();
                self.export_rows = rows;
            }
            library::Event::ExportRetryReview(result) => {
                self.export_retry = Some(result);
            }
            library::Event::Export {
                completed,
                total,
                failed,
                finished,
                canceled,
            } => {
                self.exporting = !finished;
                self.export_progress = format!(
                    "출력 {completed}/{total} · 실패 {} · 취소 {canceled}{}",
                    failed.len(),
                    if finished { " · 종료" } else { "" }
                );
                if finished {
                    self.diagnostics.record("출력 결과", &self.export_progress);
                    for (item, error) in &failed {
                        self.diagnostics.record(
                            "출력 실패",
                            &format!("{}: {error}", item.destination.display()),
                        );
                    }
                }

                if let Some((item, error)) = failed.last() {
                    self.export_progress
                        .push_str(&format!("\n{}: {error}", item.destination.display()));
                }
            }
            library::Event::BatchReview { generation, result } => {
                self.receive_batch_review(generation, result)
            }
            library::Event::AutoSynced {
                photos,
                failed,
                undo,
            } => self.receive_auto_sync(photos, failed, undo),
            library::Event::Batch {
                photos,
                failed,
                undo,
            } => {
                self.busy = false;
                self.batch_undo = undo;
                self.auto_sync.forget_undo();
                self.batch_review.completed(&photos, &failed);
                if let Some((choice, strength)) = self.presets.pending_batch.take()
                    && !photos.is_empty()
                {
                    self.presets.preferences.applied(choice, strength);
                }
                if let Some((definition, strength)) = self.presets.users.active_batch.take()
                    && !photos.is_empty()
                {
                    self.presets
                        .users
                        .preferences
                        .applied(&definition, strength);
                }
                for photo in &photos {
                    self.history
                        .restore(&photo.id, photo.spec, photo.history.as_ref());
                    self.grid.saved(photo);
                    if self.current.as_ref().is_some_and(|p| p.id == photo.id) {
                        self.spec = photo.spec;
                        self.selection = photo.selection.clone();
                        self.current = Some(photo.clone());
                        self.dirty = true;
                    }
                }
                if failed.is_empty() {
                    self.info(format!("{}사진 보정 적용 완료", photos.len()));
                } else {
                    self.fail(format!(
                        "{}사진 완료 · {}사진 실패: {}",
                        photos.len(),
                        failed.len(),
                        failed
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("; ")
                    ));
                }
            }
            library::Event::Histogram {
                sample,
                path,
                spec,
                result,
                generation,
            } => {
                if generation != self.histogram_generation {
                    return;
                }
                self.histogram_pending = false;
                let visible = self.display_spec();
                if let Some(photo) = self.photo.as_mut().filter(|p| {
                    p.path == path && visible == spec && generation == self.histogram_generation
                }) {
                    match result {
                        Ok(histogram) => {
                            photo.histogram = Some((spec, *histogram));
                            if let (Some(live), Some(sample)) = (&self.live, sample) {
                                composition::publish(&live.egui_ctx, spec, sample);
                            }
                            self.histogram_error = None;
                        }
                        Err(error) => self.histogram_error = Some(error),
                    }
                }
            }
            library::Event::Replay { id, result } => self.receive_replay(id, result),
            library::Event::Maintenance(message) => {
                self.busy = false;
                self.info(message);
            }
            library::Event::XmpReview { photo, bytes } => {
                self.busy = false;
                self.xmp_review = Some((photo, bytes));
            }
            library::Event::Restored(path) => {
                self.source_navigation.clear();
                self.catalog_path = Some(path.clone());
                self.environment = self
                    .environment
                    .lines()
                    .filter(|line| !line.starts_with("카탈로그:"))
                    .collect::<Vec<_>>()
                    .join("\n");
                self.environment
                    .push_str(&format!("\n카탈로그: {}", path.display()));
                self.resume_state = None;
                self.recent_directory = None;
                self.export_directory = None;
                self.export_options = Default::default();
                self.clipboard = None;
                self.clipboard_source.clear();
                self.history = Default::default();
                self.presets = Default::default();
                self.snapshot = Default::default();
                self.history_review = Default::default();
                self.batch_undo.clear();
                self.auto_sync = Default::default();
                self.batch_history = Default::default();
                self.batch_review = Default::default();
                self.batch_xmp.reset();
                self.xmp_rebuild.reset();
                self.camera_analysis.clear();
                self.histogram_pending = false;
                self.histogram_error = None;
                self.histogram_requested = None;
                self.histogram_generation = self.histogram_generation.wrapping_add(1);
                self.busy = false;
                self.current = None;
                self.photo = None;
                self.preview_source = None;
                self.preview_generation = self.preview_generation.wrapping_add(1);
                self.preview_pending = false;
                if let Some(worker) = &self.preview_worker {
                    worker.invalidate(self.preview_generation);
                }
                self.spec = EditSpec::neutral();
                self.selection = Default::default();
                self.grid = Default::default();
                self.request(library::Command::Sources);
                self.xmp_review = None;
                self.path_input.clear();
                self.dirty = false;
                self.info(format!("복원한 카탈로그를 열었습니다: {}", path.display()));
            }
            library::Event::Page {
                generation,
                offset,
                total,
                photos,
                filter,
                query_ms,
            } => {
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| worker.page_generation() == generation)
                    && filter == self.grid.filter
                {
                    self.metrics.record_query(query_ms);
                    self.grid.page(offset, total, photos);
                }
            }
            library::Event::Preparing {
                verifying,
                last_error,
                completed,
                total,
                failed,
                done,
            } => {
                self.grid.preparing = !done;
                if let Some(error) = &last_error
                    && self.grid.preparation_error.as_ref() != Some(error)
                {
                    self.diagnostics.record("준비 오류", error);
                }
                self.grid.preparation_error = last_error;
                self.grid.preparation_progress = format!(
                    "{} {completed}/{total} · 실패 {failed}{}",
                    if verifying {
                        "원본 연결 확인"
                    } else {
                        "썸네일 준비"
                    },
                    if done { " · 완료/중지" } else { "" }
                );
                if done {
                    self.diagnostics
                        .record("준비 결과", &self.grid.preparation_progress);
                }
            }
            library::Event::ImportAvailable(checkpoint) => {
                self.grid.resume_import = Some(checkpoint);
            }
            library::Event::Progress {
                imported,
                failed,
                processed,
                attempt,
                root,
                discovered,
                canceled,
                elapsed_ms,
                wal_busy,
                wal_pending_frames,
                done,
                last_error,
                import_id,
            } => {
                if let Some(source) = self.grid.sources.follow_import(import_id, done) {
                    self.select_source(source);
                }
                if let Some(error) = &last_error {
                    self.diagnostics.record("가져오기 오류", error);
                }
                self.metrics.record_import(
                    elapsed_ms,
                    u64::from(processed),
                    u64::from(failed),
                    attempt,
                    done,
                    canceled,
                    wal_busy,
                    wal_pending_frames,
                );
                self.grid.importing = !done;
                self.grid.resume_import = if done && canceled {
                    Some(photo_catalog::ImportCheckpoint {
                        root,
                        attempt,
                        processed: u64::from(processed),
                        imported: u64::from(imported),
                        failed: u64::from(failed),
                        discovered: discovered.map(u64::from),
                        last_error: last_error.clone(),
                        completed: false,
                        import_id,
                    })
                } else if done {
                    None
                } else {
                    self.grid.resume_import.take()
                };
                self.grid.progress = format!(
                    "{} · {}차 시도 · 입력 확인 {processed}장 · 등록/재확인 {imported}장 · 실패 {failed}장{}{}",
                    if done {
                        if canceled {
                            "가져오기 중단"
                        } else {
                            "가져오기 종료"
                        }
                    } else {
                        if discovered.is_none() {
                            "파일 발견 중"
                        } else {
                            "입력 준비·등록 중"
                        }
                    },
                    attempt,
                    discovered
                        .map(|total| {
                            format!(
                                " · 발견 {total}장 · 등록 대기 {}장 · 남음 {}장",
                                processed.saturating_sub(imported.saturating_add(failed)),
                                total.saturating_sub(imported.saturating_add(failed))
                            )
                        })
                        .unwrap_or_else(|| " · 전체 확인 중".into()),
                    last_error
                        .map(|e| format!(" · 최근 오류: {e}"))
                        .unwrap_or_default()
                );
                if done {
                    self.diagnostics
                        .record("가져오기 결과", &self.grid.progress);
                }
            }
            library::Event::Stopped => {
                self.busy = false;
                self.close_ready = true;
            }
            library::Event::Synced(report) => {
                let unsaved = self.pending_edit().is_some();
                let relevant = self
                    .current
                    .iter()
                    .chain(self.grid.photos.iter())
                    .any(|photo| photo.id == report.id && photo.revision == report.revision);
                let current = self
                    .current
                    .as_mut()
                    .filter(|p| p.id == report.id && p.revision == report.revision);
                if let Some(photo) = current {
                    photo.sync_state = report.status.as_str().into();
                    photo.sync_error = report.message.clone();
                    if report.message.is_none() && !unsaved {
                        self.info("편집과 XMP를 저장했습니다.".into());
                    }
                }
                if relevant && let Some(message) = &report.message {
                    self.fail(format!(
                        "편집은 DB에 저장됨 · {}: {message}",
                        report.path.display()
                    ));
                }
                for photo in &mut self.grid.photos {
                    if photo.id == report.id && photo.revision == report.revision {
                        photo.sync_state = report.status.as_str().into();
                        photo.sync_error = report.message.clone();
                    }
                }
                if let Some(backup) = report.backup {
                    println!("XMP 이전 원문: {}", backup.display());
                }
            }
            library::Event::SyncFailed {
                id,
                revision,
                message,
            } => {
                let mut relevant = false;
                for photo in self.current.iter_mut().chain(self.grid.photos.iter_mut()) {
                    if photo.id == id && photo.revision == revision {
                        photo.sync_state = "failed".into();
                        photo.sync_error = Some(message.clone());
                        relevant = true;
                    }
                }
                if relevant {
                    self.fail(format!("XMP 동기화 실패 · DB 편집은 보존됨: {message}"));
                }
            }
            library::Event::Saved(photo) => {
                self.source_navigation.saved();
                self.grid.saved(&photo);
                // Open 요청 앞의 저장 응답은 Opened/Error가 올 때까지 busy를 유지한다.
                if self.current.as_ref().is_some_and(|p| p.id == photo.id) {
                    if self.spec == photo.spec {
                        self.history.observe(&photo.id, self.spec, false);
                    }
                    if self.spec == photo.spec
                        && photo.history.as_ref()
                            != Some(&self.history.journal(&photo.id, self.spec))
                    {
                        self.history
                            .restore(&photo.id, photo.spec, photo.history.as_ref());
                    }
                    self.selection = photo.selection.clone();
                    self.current = Some(photo);
                }
                if self.grid.shown {
                    self.request_page(self.grid.offset, self.grid.filter.clone());
                }
                if !matches!(self.after_save, AfterSave::Opening | AfterSave::Close) {
                    self.busy = false;
                    let after = std::mem::replace(&mut self.after_save, AfterSave::None);
                    self.info("편집을 카탈로그에 저장했습니다. XMP 동기화 대기.".into());
                    self.finish_save(after);
                }
            }
            library::Event::CameraMatched {
                generation,
                id,
                revision,
                result,
            } => {
                if self.camera_analysis.accepts(generation, &id, revision) {
                    self.camera_analysis.receive(
                        generation,
                        self.current.as_ref(),
                        self.spec,
                        &self.selection,
                        result,
                    );
                }
            }
            library::Event::SourceCache(report) => {
                self.diagnostics.responsiveness(true, report.clone());
                self.diagnostics.resource(true, report);
            }
            library::Event::Opened {
                photo,
                frame,
                generation,
            } => {
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| worker.source_generation() != generation)
                {
                    return;
                }
                self.camera_analysis.clear();
                self.histogram_generation = self.histogram_generation.wrapping_add(1);
                self.histogram_pending = false;
                self.histogram_requested = None;
                self.histogram_error = None;
                self.preview_generation = self.preview_generation.wrapping_add(1);
                self.preview_source = Some((photo.path.clone(), frame.clone()));
                if let Some(worker) = &self.preview_worker {
                    worker.invalidate(self.preview_generation);
                    self.preview_pending = false;
                    self.preview_present = None;
                    self.accept_opened(photo, None);
                } else {
                    let width = self.image_target_width();
                    let result = match (&self.ctx, &self.pipeline) {
                        (Some(ctx), Some(pipeline)) => {
                            OpenPhoto::build(ctx, pipeline, photo.path.clone(), frame, width)
                        }
                        _ => Err("GPU가 준비되지 않았습니다.".into()),
                    };
                    self.busy = false;
                    self.after_save = AfterSave::None;
                    match result {
                        Ok(opened) => self.accept_opened(photo, Some(opened)),
                        Err(error) => self.fail(error),
                    }
                }
            }
            library::Event::Preview { request, result } => {
                if let Some(live) = &self.live
                    && let Some(result) = self.reference.result(&live.egui_ctx, &request, result)
                {
                    self.grid.preview_result(&live.egui_ctx, request, result);
                }
            }
            library::Event::Thumbnail {
                generation,
                id,
                revision,
                cache_hit,
                result,
            } => {
                if self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| worker.thumbnail_generation() != generation)
                {
                    return;
                }
                if !self
                    .grid
                    .photos
                    .iter()
                    .any(|p| p.id == id && p.revision == revision)
                {
                    return;
                }
                self.metrics.record_thumbnail(cache_hit);
                let pixels = result.map(|image| {
                    (
                        library::Pixels {
                            width: image.width,
                            height: image.height,
                            rgba: image.rgba,
                        },
                        image.camera,
                    )
                });
                if let Some(live) = &self.live {
                    self.grid.thumbnail(&live.egui_ctx, id, revision, pixels);
                }
            }
            library::Event::Error { message, operation } => {
                if matches!(
                    operation,
                    library::Operation::Edit | library::Operation::Fatal
                ) {
                    self.source_navigation.clear();
                }
                if operation == library::Operation::Page {
                    self.grid.query_pending = false;
                    self.grid.keyboard.landing = None;
                }
                if operation == library::Operation::Fatal {
                    self.replay.abort();
                    self.suspend_precision_preview();
                }
                if matches!(
                    operation,
                    library::Operation::Prepare | library::Operation::Fatal
                ) {
                    self.grid.preparing = false;
                }
                if matches!(
                    operation,
                    library::Operation::Edit | library::Operation::Fatal
                ) {
                    self.presets.pending_batch = None;
                    self.presets.users.active_batch = None;
                    if let Some(active) = self.batch_review.active.take() {
                        let failed = active
                            .saves
                            .iter()
                            .map(|save| batch_review::Failure {
                                photo: save.photo.clone(),
                                error: message.clone(),
                            })
                            .collect();
                        self.batch_review.report = Some(batch_review::Report {
                            source: Some(active.source),
                            photos: vec![],
                            failed,
                        });
                    }
                    if self.batch_review.modal() {
                        self.batch_review.shown = true;
                        self.batch_review.pending = false;
                        self.batch_review.undoing = false;
                        self.batch_review.error = Some(message.clone());
                    }
                    self.busy = false;
                    self.after_save = AfterSave::None;
                    self.resume_state = None;
                    self.close_requested = false;
                }
                if matches!(
                    operation,
                    library::Operation::Import | library::Operation::Fatal
                ) {
                    self.grid.importing = false;
                }
                self.fail(message);
            }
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
/// Lightroom 8밴드 순서의 (밴드 번호, 이름). 0~5는 기본 밴드, 6·7은 확장 층의 주황·보라다.
const HSL_BAND_ORDER: [(usize, &str); 8] = [
    (0, "빨강"),
    (6, "주황"),
    (1, "노랑"),
    (2, "초록"),
    (3, "청록"),
    (4, "파랑"),
    (7, "보라"),
    (5, "자홍"),
];

/// 밴드 번호(0~7)의 색조·채도·광도.
fn hsl_values(spec: &EditSpec, band: usize) -> [f32; 3] {
    use photo_core::extension::Slot;
    let ext = spec.extension();
    match band {
        6 => [
            ext.get(Slot::OrangeHue),
            ext.get(Slot::OrangeSaturation),
            ext.get(Slot::OrangeLuminance),
        ],
        7 => [
            ext.get(Slot::PurpleHue),
            ext.get(Slot::PurpleSaturation),
            ext.get(Slot::PurpleLuminance),
        ],
        _ => spec.hsl()[band.min(5)],
    }
}

/// 밴드 번호(0~7)에 색조·채도·광도를 쓴다.
fn set_hsl_values(spec: &mut EditSpec, band: usize, [hue, sat, lum]: [f32; 3]) {
    use photo_core::extension::Slot;
    let mut ext = spec.extension();
    let slots = match band {
        6 => [
            Slot::OrangeHue,
            Slot::OrangeSaturation,
            Slot::OrangeLuminance,
        ],
        7 => [
            Slot::PurpleHue,
            Slot::PurpleSaturation,
            Slot::PurpleLuminance,
        ],
        _ => return spec.set_hsl_band(band.min(5), hue, sat, lum),
    };
    for (slot, value) in slots.into_iter().zip([hue, sat, lum]) {
        ext.set(slot, value);
    }
    spec.set_extension(ext);
}

const RAW_EXTENSIONS: &[&str] = photo_catalog::RAW_EXTENSIONS;

/// 작업 스레드 스택(16MiB). 편집 명세가 커져(마스크·점 제거·확장 층) 큰 명령·사진 값을 지역
/// 변수로 옮기는 작업 루프가 기본 2MiB를 넘었다(디버그 빌드 테스트에서 스택 넘침).
const WORKER_STACK: usize = 16 * 1024 * 1024;

/// 넉넉한 스택으로 작업 스레드를 띄운다. 모든 작업 스레드가 이 함수를 쓴다.
pub(crate) fn spawn<F, T>(f: F) -> std::thread::JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    std::thread::Builder::new()
        .stack_size(WORKER_STACK)
        .spawn(f)
        .expect("작업 스레드 시작")
}

/// XMP는 사진이 아닌 보정 정보이므로 RAW 디코더나 편집 저장 전에 거부한다.
fn validate_raw_input(path: &std::path::Path) -> Result<(), String> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xmp"))
    {
        return Err(
            "XMP는 사진이 아니라 보정 정보 파일입니다. 같은 사진의 ARW 등 RAW 원본을 열어 주세요."
                .into(),
        );
    }
    Ok(())
}

/// RAW를 디코딩한다. LibRaw 백엔드가 없으면 안내만 한다.
#[cfg(feature = "libraw")]
fn decode(path: &std::path::Path) -> Result<photo_core::raw_frame::RawFrame, String> {
    validate_raw_input(path)?;
    if raster::is_raster(path) {
        return raster::decode(path);
    }
    use photo_raw::{LibRawFile, RawDecoder};
    let mut file = LibRawFile::open(path).map_err(|e| format!("{e}"))?;
    file.unpack().map_err(|e| format!("{e}"))
}

/// LibRaw가 없는 빌드는 명확한 오류를 반환한다.
#[cfg(not(feature = "libraw"))]
fn decode(path: &std::path::Path) -> Result<photo_core::raw_frame::RawFrame, String> {
    if raster::is_raster(path) {
        return raster::decode(path);
    }
    Err("LibRaw 백엔드 없이 빌드되었습니다. --features libraw로 빌드하세요.".to_string())
}

/// 대기 상태만 타이머를 사용해 정지 화면의 연속 redraw와 불필요한 CPU 사용을 막는다.
fn preview_wait_policy(pending: bool, now: std::time::Instant) -> ControlFlow {
    if pending {
        ControlFlow::WaitUntil(now + std::time::Duration::from_millis(250))
    } else {
        ControlFlow::Wait
    }
}

impl ApplicationHandler for App {
    /// 대기 중에는 250ms 타이머를 예약하고 완료 뒤에는 입력/작업자 알림만 기다린다.
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = std::time::Instant::now();
        let mut policy = preview_wait_policy(self.preview_pending, now);
        // 자동 저장 시각에 한 번 깨어나 입력이 없어도 저장한다.
        if let Some(deadline) = self.autosave_deadline() {
            policy = match policy {
                ControlFlow::WaitUntil(t) => ControlFlow::WaitUntil(t.min(deadline)),
                _ => ControlFlow::WaitUntil(deadline),
            };
        }
        el.set_control_flow(policy);
    }

    /// egui의 지연 repaint를 자동 처리하지 않는 창 루프에서 작업 경과 표시를 갱신한다.
    fn new_events(&mut self, _el: &ActiveEventLoop, cause: winit::event::StartCause) {
        if (self.preview_pending || self.autosave.is_some())
            && matches!(cause, winit::event::StartCause::ResumeTimeReached { .. })
            && let Some(live) = &self.live
        {
            live.window.request_redraw();
        }
    }

    /// 재개 시 창을 만들고 초기 사진을 요청한다.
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

    /// 입력·그리기·종료 요청을 처리한다. 정상 종료는 편집 커밋 응답을 기다린다.
    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if matches!(
            event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::DroppedFile(_)
        ) {
            self.pending_input
                .get_or_insert_with(std::time::Instant::now);
        }
        let Some(live) = &mut self.live else { return };

        match &event {
            WindowEvent::CursorMoved { position, .. } => {
                live.cursor_position = Some(*position);
            }
            WindowEvent::CursorLeft { .. } => live.cursor_position = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(position) = live.cursor_position {
                    let size = live.window.inner_size();
                    if let Some(direction) = window_chrome::resize_direction(
                        position,
                        size.width,
                        size.height,
                        live.window.scale_factor(),
                        live.window.is_maximized(),
                    ) {
                        let _ = live.window.drag_resize_window(direction);
                    }
                }
            }
            _ => {}
        }

        // egui가 먼저 본다. UI가 소비한 입력은 우리가 다시 처리하지 않는다.
        let response = live.egui_state.on_window_event(&live.window, &event);
        if response.repaint {
            live.window.request_redraw();
        }
        if matches!(event, WindowEvent::CursorMoved { .. }) {
            let size = live.window.inner_size();
            let icon = live.cursor_position.and_then(|position| {
                window_chrome::resize_direction(
                    position,
                    size.width,
                    size.height,
                    live.window.scale_factor(),
                    live.window.is_maximized(),
                )
            });
            live.window
                .set_cursor(icon.map_or(winit::window::CursorIcon::Default, Into::into));
        }

        match event {
            WindowEvent::CloseRequested => {
                self.request_close();
            }
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    live.config.width = size.width;
                    live.config.height = size.height;
                    let device = self.ctx.as_ref().expect("GPU").device();
                    live.surface.configure(device, &live.config);
                    live.window.request_redraw();
                }
            }
            WindowEvent::DroppedFile(path) if !self.batch_review.modal() => {
                self.path_input = path.to_string_lossy().into_owned();
                self.handle(Action::OpenPath(path));
                if let Some(live) = &self.live {
                    live.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
        if self.close_ready {
            if let Some(worker) = &self.preview_worker {
                worker.stop();
            }
            if self
                .preview_worker
                .as_ref()
                .is_none_or(|worker| worker.stopped())
            {
                el.exit();
            }
        }
    }
}

impl App {
    /// GPU와 창을 준비한다.
    fn start(&mut self, el: &ActiveEventLoop) -> Result<Live, String> {
        let ctx = GpuContext::new().map_err(|e| format!("GPU 초기화 실패: {e}"))?;
        println!("GPU        : {}", ctx.summary());
        println!("GPU 상세   : {}", ctx.startup_details());
        if ctx.class() == AdapterClass::Software {
            println!("             ⚠ 소프트웨어 렌더러입니다. 결과는 정확하지만 느립니다.");
        }
        println!("시작: GPU 현상 파이프라인 준비 중…");
        let pipeline = DevelopPipeline::new(&ctx);
        println!("시작: GPU 현상 파이프라인 준비 완료");
        // 큐를 미리 깨운다. 첫 업로드는 크기와 무관하게 약 34ms를 더 쓰는데, 그것을
        // 사용자가 첫 사진을 열 때 기다리게 하지 않는다 — 근거는 `GpuContext::warm_up`.
        photo_gpu::context::startup_step("큐 업로드·완료 대기", || ctx.warm_up());

        let attrs = Window::default_attributes()
            .with_title("studio")
            .with_decorations(false)
            .with_window_icon(Some(icon::window_icon()?))
            .with_min_inner_size(winit::dpi::LogicalSize::new(800.0, 600.0))
            .with_inner_size(winit::dpi::LogicalSize::new(
                INITIAL_SIZE.0 as f64,
                INITIAL_SIZE.1 as f64,
            ));
        let window = Arc::new(
            photo_gpu::context::startup_step("창 생성", || el.create_window(attrs))
                .map_err(|e| format!("창 생성 실패: {e}"))?,
        );

        let surface = photo_gpu::context::startup_step("서피스 생성", || {
            ctx.instance().create_surface(window.clone())
        })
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
        photo_gpu::context::startup_step("서피스 설정", || {
            surface.configure(ctx.device(), &config)
        });

        let blit = photo_gpu::context::startup_step("사진 표시 파이프라인", || {
            BlitPipeline::new(&ctx, setup.format)
        });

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
        let egui_renderer = photo_gpu::context::startup_step("UI 표시 파이프라인", || {
            egui_wgpu::Renderer::new(
                ctx.device(),
                setup.format,
                egui_wgpu::RendererOptions::default(),
            )
        });

        let catalog_path = self
            .catalog_override
            .clone()
            .map(Ok)
            .unwrap_or_else(library::catalog_path)?;
        println!("카탈로그   : {}", catalog_path.display());
        self.environment = format!(
            "GPU: {}\nGPU 상세: {}\n카탈로그: {}\n실행 파일: {}",
            ctx.summary(),
            ctx.startup_details(),
            catalog_path.display(),
            std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|e| e.to_string())
        );
        self.diagnostics
            .record("시작", "GPU와 카탈로그 작업 창구 준비");
        self.catalog_path = Some(catalog_path.clone());
        let repaint_window = window.clone();
        self.workspace_enabled = true;
        self.worker = Some(library::Worker::start_session(
            catalog_path,
            Arc::new(move || repaint_window.request_redraw()),
        ));
        let preview_window = window.clone();
        self.preview_worker = Some(preview_worker::Worker::start(
            ctx.clone(),
            Arc::new(move || preview_window.request_redraw()),
        ));
        self.ctx = Some(ctx);
        self.pipeline = Some(pipeline);

        Ok(Live {
            first_present: true,
            window,
            cursor_position: None,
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
        if let Some(photo) = &self.photo
            && (self.view.native || self.view.zoom > 1.5)
        {
            return photo.frame.metadata.active_area.width;
        }
        let Some(live) = &self.live else {
            return INITIAL_SIZE.0;
        };
        let ppp = live.egui_ctx.pixels_per_point();
        view::canvas(&live.egui_ctx)
            .map(|r| (r.width() * ppp) as u32)
            .unwrap_or_else(|| live.config.width.saturating_sub((PANEL_WIDTH * ppp) as u32))
            .max(256)
    }
}

impl App {
    /// 사용자 또는 운영체제의 닫기 요청을 같은 저장 후 종료 경로로 모은다.
    fn request_close(&mut self) {
        if self.busy {
            self.close_requested = true;
        } else {
            self.save(AfterSave::Close);
        }
    }

    /// 통합 작업 도구 줄에서 요청한 창 이동과 창 버튼을 winit 창에 적용한다.
    fn handle_window_chrome(&mut self, command: window_chrome::Command) {
        if command == window_chrome::Command::Close {
            self.request_close();
            return;
        }
        let Some(live) = &self.live else { return };
        match command {
            window_chrome::Command::Drag if live.window.has_focus() => {
                let _ = live.window.drag_window();
            }
            window_chrome::Command::Minimize => live.window.set_minimized(true),
            window_chrome::Command::ToggleMaximize => {
                live.window.set_maximized(!live.window.is_maximized());
            }
            _ => {}
        }
    }

    /// 한 프레임을 그린다.
    ///
    /// 세 단계로 나눈 이유는 **빌림 때문**이다. UI 구성은 `live`를 빌리고, 동작 처리는
    /// `self` 전체를 빌리며(사진을 다시 열 수 있다), 표시는 다시 `live`를 빌린다.
    /// 한 함수에 두면 겹쳐서 컴파일되지 않는다.
    ///
    /// 순서 자체도 중요하다. **UI를 먼저 구성해 이미지 영역의 크기를 알아낸 뒤** 그
    /// 크기에 맞춰 이미지를 블릿한다. 반대로 하면 패널 폭이 바뀔 때 한 프레임 어긋난다.
    fn draw(&mut self) {
        let start = std::time::Instant::now();
        self.poll_worker();
        self.poll_preview();
        if !self.preview_pending && !self.dirty {
            self.preview_published_view = Some(self.view.clone());
        }
        if let Some(photo) = &self.current {
            self.history.observe(&photo.id, self.spec, true);
        }
        if self.close_requested && !self.busy {
            self.close_requested = false;
            self.save(AfterSave::Close);
        }
        if self.close_ready {
            return;
        }
        let Some((action, output)) = self.run_ui() else {
            return;
        };
        if let Some(command) = self
            .live
            .as_ref()
            .and_then(|live| window_chrome::take(&live.egui_ctx))
        {
            self.handle_window_chrome(command);
        }
        if self.close_ready {
            return;
        }
        self.snapshot_edit_changed();
        self.handle_preview_controls();
        self.handle(action);
        if let Some(photo) = &self.current {
            let dragging = self
                .live
                .as_ref()
                .is_some_and(|l| l.egui_ctx.input(|i| i.pointer.any_down()));
            self.history.observe(&photo.id, self.spec, dragging);
        }
        self.autosave_tick(std::time::Instant::now());
        self.auto_sync_tick(std::time::Instant::now());
        if let Some(live) = &self.live {
            // 렌즈 패널이 lensfun 폴더를 보이도록 알린다.
            let folder = self
                .lensfun_folder
                .as_ref()
                .map(|f| f.display().to_string())
                .unwrap_or_default();
            live.egui_ctx
                .data_mut(|d| d.insert_temp(egui::Id::new("lensfun-folder"), folder));
        }
        self.rebuild_if_window_changed();
        if self
            .live
            .as_ref()
            .is_some_and(|l| mask_editor::take_draft_changed(&l.egui_ctx))
        {
            self.dirty = true;
        }
        self.render_if_dirty();
        self.request_histogram();
        let shown = self.present(output);
        if shown && let Some((queued, wait, work, copy, input)) = self.preview_present.take() {
            self.metrics.record_preview(
                wait,
                work,
                copy,
                queued.elapsed().as_secs_f64() * 1000.0,
                input.map(|i| i.elapsed().as_secs_f64() * 1000.0),
            );
        }
        let phase = if self.exporting {
            "export"
        } else if self.grid.importing {
            "import"
        } else if self.grid.preparing {
            "prepare"
        } else if self.grid.shown {
            "library"
        } else {
            "develop"
        };
        self.metrics.record(
            phase,
            start.elapsed().as_secs_f64() * 1000.0,
            self.pending_input
                .take()
                .map(|time| time.elapsed().as_secs_f64() * 1000.0),
            self.grid.texture_bytes(),
        );
    }

    /// 화면과 실행기가 같은 이력 명령 상태를 조회한다.
    fn history_availability(&self, redo: bool) -> history::Availability {
        self.history.availability(
            self.current.as_ref().map(|p| &p.id),
            self.spec,
            self.busy
                || self.history_review.shown
                || self.presets.draft.is_some()
                || self.presets.precision.is_some()
                || self
                    .snapshot
                    .can_preview(self.current.as_ref().map(|p| &p.id), self.spec),
            redo,
        )
    }

    /// UI를 구성하고 사용자 요청과 그릴 것을 함께 반환한다.
    fn run_ui(&mut self) -> Option<(Action, egui::FullOutput)> {
        let undo_available = self.history_availability(false);
        let redo_available = self.history_availability(true);
        // 이력 창을 열기 전과 닫힌 동안에는 조회 명세/검색 자료를 생성하지 않는다.
        if self.history_review.shown {
            self.history_review.sync(
                &self.history,
                self.current.as_ref().map(|p| &p.id),
                self.spec,
            );
        }
        if let Some(live) = &self.live {
            let navigation = self.source_can_navigate();
            live.egui_ctx.data_mut(|data| {
                data.insert_temp(
                    egui::Id::new("window-maximized"),
                    live.window.is_maximized(),
                );
                data.insert_temp(
                    egui::Id::new("histogram-error"),
                    self.histogram_error.clone(),
                );
                data.insert_temp(
                    egui::Id::new("camera-analysis-pending"),
                    self.camera_analysis.pending,
                );
                data.remove::<photo_catalog::PhotoId>(egui::Id::new("library-current-photo"));
                if let Some(current) = &self.current {
                    data.insert_temp(egui::Id::new("library-current-photo"), current.id.clone());
                }
                data.insert_temp(egui::Id::new("source-preparing"), navigation);
                data.insert_temp(egui::Id::new("source-navigation"), navigation);
            });
        }
        // 현상 왼쪽 이력 패널에 보일 현재 사진의 타임라인.
        let timeline = if self.grid.shown {
            None
        } else {
            self.current
                .as_ref()
                .and_then(|p| self.history.timeline(&p.id, self.spec))
        };
        let hover_id = self.current.as_ref().map(|p| p.id.clone());
        let mut left_hover = None;
        // 필드를 분해해 서로 다른 필드의 빌림이 겹치지 않게 한다.
        let Self {
            camera_analysis,
            source_navigation,
            live,
            spec,
            selection,
            current,
            path_input,
            photo,
            status,
            status_is_error,
            hsl_band,
            xmp_review,
            support_open,
            diagnostics,
            metrics,
            environment,
            export_selection,
            import_dialog,
            export_from_checks,
            export_options,
            export_presets,
            export_directory,
            recent_directory,
            export_plan,
            export_plan_pending,
            exporting,
            export_failed,
            export_rows,
            export_retry,
            export_progress,
            clipboard,
            clipboard_source,
            batch_undo,
            batch_history,
            batch_review,
            batch_relink,
            batch_xmp,
            xmp_rebuild,
            integrity,
            catalog_bundle,
            copy_groups,
            snapshot,
            snapshots,
            left_presets,
            reference,
            history_review,
            global_history,
            presets,
            replay,
            view,
            grid,
            worker,
            busy,
            preview_pending,
            dirty,
            preview_worker,
            ..
        } = self;
        let live = live.as_mut()?;

        let mut raw_input = live.egui_state.take_egui_input(&live.window);
        let panel_request = lr_keys::filter_raw(&live.egui_ctx, &mut raw_input);
        let mut action = Action::None;
        let output = live.egui_ctx.clone().run(raw_input, |ui_ctx| {
            ui_ctx.data_mut(|data| { data.insert_temp(egui::Id::new("undo-availability"), undo_available); data.insert_temp(egui::Id::new("redo-availability"), redo_available); });
            let blocking_tools = global_history.shown || history_review.shown || batch_review.modal() || batch_relink.modal() || integrity.modal() || batch_history.shown || catalog_bundle.modal() || *support_open || xmp_review.is_some() || export_selection.is_some() || presets.precision.is_some() || presets.draft.is_some();
            begin_keyboard_tools(ui_ctx, blocking_tools);
            workspace_keyboard::surface(ui_ctx, "presets", presets.draft.is_some());
            source_navigation.ui(ui_ctx, *busy);
            let external_dialog = global_history.shown || history_review.shown || command_palette::is_open(ui_ctx) || workspace_keyboard::help_open(ui_ctx) || batch_review.modal() || batch_relink.modal() || integrity.modal() || batch_history.shown || catalog_bundle.modal() || *support_open || xmp_review.is_some() || export_selection.is_some() || presets.precision.is_some();
            let dialog_open = external_dialog;
            if dialog_open { ui_ctx.data_mut(|d| d.insert_temp(egui::Id::new("source-navigation"), false)); }
            ui_ctx.data_mut(|d| d.insert_temp(egui::Id::new("preset-panel-open"), presets.draft.is_some() || presets.precision.as_ref().is_some_and(|e| e.replay.is_some())));
            let progress = workspace_ui::activity(*exporting, grid.importing, grid.preparing || (photo.is_none() && (*dirty || *preview_pending)), *busy,
                *preview_pending || *dirty || (preview_worker.is_none() && photo.as_ref().is_some_and(|p| p.rendered_spec != Some(if presets.draft.is_none() && presets.precision.is_none() { snapshot.visible(current.as_ref().map(|p| &p.id), *spec) } else { presets.visible(current.as_ref().map(|p| &p.id), *spec) }))));
            ui_ctx.data_mut(|d| d.insert_temp(egui::Id::new("workspace-activity"), progress.to_owned()));
            ui_ctx.data_mut(|d| d.insert_temp(egui::Id::new("library-working"), grid.importing || grid.preparing));
            let xmp_status = [batch_xmp.summary().map(|s| format!("XMP 검토: {s}")), xmp_rebuild.summary().map(|s| format!("XMP 재구축: {s}"))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let applied = current.as_ref().and_then(|p| presets.label(&p.id, spec)).unwrap_or_default();
            ui_ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("preview-recovery-enabled"), !*busy && !*preview_pending && (photo.is_some() || current.is_some()));
                d.insert_temp(egui::Id::new("preview-progress"), preview_worker.as_ref().and_then(|w| w.progress()).map(|(phase, elapsed)| format!("{phase} · {:.1}초{}", elapsed.as_secs_f64(), if elapsed.as_secs() >= 10 { " · 오래 걸리고 있습니다" } else { "" })));
            });
            view::prepare_crop_photo(ui_ctx, current.as_ref().map(|p| p.id.as_str()).unwrap_or(""));
            action = ui(
                ui_ctx,
                spec,
                path_input,
                photo.as_ref(),
                &format!("{}   ·   {}",theme::save_state(current.as_ref(),spec,selection),format_args!("{status}  {applied}  {xmp_status}")),
                *status_is_error,
                hsl_band,
                *busy || dialog_open,
                !grid.shown,
                selection,
                current.as_ref().and_then(|p| p.metadata.capture.as_ref()),
            );
            if !grid.shown && photo.is_some() {
                let (event, hover) = develop_left::show(ui_ctx, timeline.as_ref(), snapshots, (left_presets, &presets.users.definitions, *spec), *busy || dialog_open);
                if let Some(event) = event { action = Action::DevelopLeft(event); }
                if reference.ui(ui_ctx) { action = Action::ReferenceView; }
                left_hover = hover;
            }
            if !mask_editor::active(ui_ctx) && mask_editor::leave(ui_ctx, spec, current.as_ref().map(|p| p.id.as_str())) { action = Action::Changed; }
            if !grid.shown && photo.is_some() {
                let next = snapshot.bar(ui_ctx, current.as_ref().map(|p| &p.id), *spec,
                    photo.as_ref().and_then(|p| p.rendered_spec), *busy || dialog_open || presets.draft.is_some());
                if !matches!(next, Action::None) { action = next; }
            }
            if presets.draft.is_some() {
                let next = presets.panel(ui_ctx,grid.selected.len(),*busy || dialog_open);
                if !matches!(next,Action::None) {action=next;}
            }
            let next = presets.precision_ui(ui_ctx,*busy);
            if !matches!(next,Action::None) {action=next;}
            // 일괄 도구 줄은 카탈로그 메뉴로 펼쳤을 때만 그린다(workflow::bar).
            {
                let next = workflow::bar(ui_ctx,clipboard_source,copy_groups,workflow::BarContext {
                    selected: grid.selected.len(), can_paste: clipboard.is_some(), undo_count: batch_undo.len(),
                    has_result: batch_review.report.is_some(), has_history: !batch_history.entries.is_empty(), busy: *busy || dialog_open,
                });
                if !matches!(next,Action::None) {action=next;}
            }
            if !grid.shown {
                if workspace_ui::filmstrip_visible(ui_ctx) {
                    let focused = source_navigation.photo.clone().or_else(|| source_navigation.path.as_ref().and_then(|path| grid.photos.iter().find(|photo| &photo.path == path)).map(|photo| photo.id.clone())).or_else(|| current.as_ref().map(|photo| photo.id.clone()));
                    let next=grid.filmstrip(ui_ctx,worker.as_ref(),*busy || dialog_open,focused.as_ref());
                    if !matches!(next,Action::None) {action=next;}
                }
                if let Some(p)=photo.as_ref() {let a=&p.frame.metadata.active_area;mask_editor::set_sensor_size(ui_ctx,(a.width,a.height));}
                if view::crop_active(ui_ctx) && let Some(p) = photo.as_ref() {
                    let m = &p.frame.metadata;
                    *view = view::ViewState::default();
                    if view::crop_canvas(ui_ctx, spec, spec.oriented(m.orientation).output_size(m.active_area.width, m.active_area.height),
                        current.as_ref().map(|p| p.id.as_str()).unwrap_or(""), !dialog_open && !*busy) { action = Action::Changed; }
                } else if !dialog_open && !*busy && mask_editor::active(ui_ctx) && let Some(p)=photo.as_ref() {
                    let m=&p.frame.metadata;
                    if mask_editor::canvas(ui_ctx,view,spec,(m.active_area.width,m.active_area.height),spec.oriented(m.orientation),current.as_ref().map(|p|p.id.as_str()).unwrap_or("")) {action=Action::Changed;}
                } else if !dialog_open && !*busy && tat_target(ui_ctx).is_some() && let Some(p) = photo.as_ref() {
                    // TAT가 켜진 동안 끌기는 이동이 아니라 조절이다(바퀴 확대는 그대로).
                    if let Some(input) = tat_input(ui_ctx, view, spec, p) { action = Action::Tat(input); }
                } else {
                    view.ui(ui_ctx,!dialog_open && !*busy);
                    if !dialog_open && !*busy && let Some(p) = photo.as_ref() && let Some(uv) = wb_pick(ui_ctx, view, spec, p) {
                        action = Action::PickWhiteBalance(uv);
                    }
                    if !dialog_open && !*busy && let Some(p) = photo.as_ref() && let Some((mask, uv)) = range_pick(ui_ctx, view, spec, p) {
                        action = Action::PickRangeColor(mask, uv);
                    }
                    if let Some(p) = photo.as_ref() {
                        spot_overlay(ui_ctx, view, spec, p);
                        if let Some(rect) = image_screen_rect(ui_ctx, view, spec, p) {
                            reference_view::State::split_overlay(reference, ui_ctx, rect);
                        }
                        if !dialog_open && !*busy && spot_tool::active(ui_ctx) && !wb_picker_active(ui_ctx)
                            && ui_ctx.data(|d| d.get_temp::<Option<usize>>(egui::Id::new("range-pick"))).flatten().is_none()
                            && let Some(uv) = click_point(ui_ctx, view, spec, p) {
                            action = Action::AddSpot(uv);
                        }
                    }
                }
            }
            if grid.shown {
                let grid_action = grid.ui(ui_ctx, worker.as_ref(), *busy || external_dialog);
                if !matches!(grid_action, Action::None) {
                    action = grid_action;
                }
            }
            if let Some(options) = import_dialog.as_mut() {
                let next = import_window(ui_ctx, options, *busy);
                if !matches!(next, Action::None) { action = next; }
            }
            if let Some(photos) = export_selection.as_ref() {
                let before = export_options.clone();
                let next=theme::export_dialog(ui_ctx,photos,export_options,
                    theme::ExportContext { directory: export_directory.as_deref(), recent: recent_directory.as_deref(),
                        plan: export_plan.as_ref(), pending: *export_plan_pending, from_checks: *export_from_checks, presets: export_presets }, *exporting);
                if *export_options != before { action = Action::ExportInvalidate; }
                else if !matches!(next,Action::None) {action=next;}
            }
            if !export_progress.is_empty() || *exporting {
                egui::Window::new("출력 진행")
                    .default_width(440.)
                    .max_width(520.)
                    .resizable(true)
                    .show(ui_ctx, |ui| {
                        ui.label(export_progress.as_str());
                        if *exporting && ui.button("출력 취소").clicked() {
                            action = Action::ExportCancel;
                        }
                        if !*exporting
                            && !export_failed.is_empty()
                            && ui.button("실패·취소 항목 재검토").clicked()
                        {
                            action = Action::ExportRetry;
                        }
                        if !*exporting && ui.button("기록 닫기").clicked() {
                            export_progress.clear();
                            export_rows.clear();
                            export_failed.clear();
                        }
                        export_queue::results_ui(ui, export_rows);
                    });
            }
            if let Some(review) = export_retry.as_mut() {
                let mut close = false;
                egui::Window::new("출력 재시도 검토").default_width(440.).show(ui_ctx, |ui| {
                    if ui.button("검토 닫기").clicked() { close = true; }
                    match review {
                        Ok(rows) => { if export_queue::review_ui(ui, rows) { action = Action::ExportRetryApply; } }
                        Err(error) => { ui.label(error.as_str()); }
                    }
                });
                if close { *export_retry = None; }
            }
            if let Some((photo, bytes)) = xmp_review.as_ref() {
                egui::Window::new("XMP 충돌 검토")
                    .collapsible(false)
                    .show(ui_ctx, |ui| {
                        ui.label(photo.path.display().to_string());
                        ui.label(format!(
                            "카탈로그: 노출 {:.2} EV · 별점 {}",
                            photo.spec.exposure_ev(),
                            photo.selection.rating
                        ));
                        let parsed = bytes.as_deref().map(photo_catalog::xmp::parse).transpose();
                        match &parsed {
                            Ok(Some(state)) => {
                                ui.label(format!(
                                    "외부 XMP: 노출 {:.2} EV · 별점 {}",
                                    state.spec.exposure_ev(),
                                    state.selection.rating
                                ));
                            }
                            Ok(None) => {
                                ui.label("외부 XMP가 없습니다.");
                            }
                            Err(error) => {
                                ui.label(error);
                            }
                        }
                        ui.label("선택 전 편집과 외부 원문은 복구 이력에 보관됩니다.");
                        if ui
                            .add_enabled(
                                !*busy && parsed.is_ok(),
                                egui::Button::new("카탈로그 편집 유지"),
                            )
                            .clicked()
                        {
                            action = Action::ResolveXmp(photo_catalog::XmpChoice::Catalog);
                        }
                        if ui
                            .add_enabled(
                                !*busy && matches!(parsed, Ok(Some(_))),
                                egui::Button::new("외부 XMP 가져오기"),
                            )
                            .clicked()
                        {
                            action = Action::ResolveXmp(photo_catalog::XmpChoice::External);
                        }
                        if ui.button("닫기").clicked() {
                            action = Action::CloseReview;
                        }
                    });
            }
            if *support_open {
                egui::Window::new("앱 정보 · 진단 기록")
                    .open(support_open).default_width(560.0).vscroll(true)
                    .show(ui_ctx, |ui| {
                        theme::section(ui, "앱 정보", &diagnostics::version());
                        ui.collapsing("실행 환경", |ui| { ui.label(environment.as_str()); });
                        ui.separator();
                        ui.label("최근 200건 · 경로/파일명/카메라 정보가 포함될 수 있습니다. 저장 전 아래 내용을 확인하세요. 자동 전송하지 않습니다.");
                        if ui.button("탐색 측정만 새 파일로 저장…").clicked() { action = Action::SaveExplorationMetrics; }
                        if theme::primary(ui, "진단 기록을 새 파일로 저장…", true).clicked() { action = Action::SaveDiagnostics; }
                        ui.collapsing("탐색 응답성", |ui| { ui.label(metrics.report()); });
                        ui.collapsing("저장할 기록 미리보기", |ui| { ui.label(format!("{}\n\n{}\n{}\n{}\n{}\n{}", diagnostics.report(environment), metrics.report(), batch_xmp.range_notice.report(false), xmp_rebuild.range_notice.report(true), snapshot.diagnostics(current.as_ref().map(|p| &p.id), *spec), history_review.diagnostics())); });
                        ui.collapsing("서드파티 고지 (초안)", |ui| { ui.label(diagnostics::NOTICES); });
                        ui.label("G/D: 격자/현상 · Tab/Shift+Tab: 패널 숨김 · Ctrl+Tab: 버튼 탐색 · Enter/Space: 실행\nCtrl+O: 열기 · Ctrl+S: 저장 · Ctrl+E: 출력\nCtrl+Z/Y: 편집 이력 · Ctrl+Shift+L: 라이브러리\nCtrl+Shift+C/V: 보정 복사/붙여넣기\n입력칸·대화상자·작업 잠금 중에는 전역 단축키를 적용하지 않습니다.");
                    });
            }
            let next = camera_analysis.ui(ui_ctx);
            if !matches!(next,Action::None) {action=next;}
            let next = batch_review.ui(ui_ctx, *busy, batch_undo.len());
            if !matches!(next,Action::None) {action=next;}
            let next = global_history.ui(ui_ctx, *busy);
            if !matches!(next,Action::None) { action=next; }
            let next = history_review.ui(ui_ctx);
            if !matches!(next,Action::None) {action=next;}
            let next = batch_history.ui(ui_ctx, *busy);
            if !matches!(next,Action::None) {action=next;}
            let next = catalog_bundle.ui(ui_ctx);
            if !matches!(next,Action::None) {action=next;}
            let next = batch_relink.ui(ui_ctx);
            if !matches!(next,Action::None) {action=next;}
            let next = batch_xmp.ui(ui_ctx);
            if !matches!(next,Action::None) {action=next;}
            let next = xmp_rebuild.ui(ui_ctx);
            if !matches!(next,Action::None) {action=next;}
            let next = integrity.ui(ui_ctx);
            if !matches!(next,Action::None) {action=next;}
            let next = replay.ui(ui_ctx);
            if !matches!(next,Action::None) {action=next;}
            workspace_keyboard::help(ui_ctx, grid.shown);
            let command = command_palette::ui(ui_ctx, command_palette::Availability {
                undo: undo_available, redo: redo_available,
                busy: *busy, blocked: blocking_tools || workspace_keyboard::help_open(ui_ctx),
                developing: !grid.shown, photo: photo.is_some(), selected: !grid.selected.is_empty(),
                clipboard: clipboard.is_some(), importing: grid.importing,
                snapshot: snapshot.baseline(current.as_ref().map(|p| &p.id)).is_some(),
                candidate: snapshot.can_preview(current.as_ref().map(|p| &p.id), *spec),
            });
            if !matches!(command, Action::None) { action = command; }
            workspace_keyboard::cycle(ui_ctx, dialog_open || presets.draft.is_some());
            lr_keys::remember_blocked(ui_ctx, blocking_tools || dialog_open || presets.draft.is_some() || workspace_keyboard::help_open(ui_ctx));
            if matches!(action, Action::None) && let Some(panels) = panel_request {
                action = Action::Panels(panels);
            }
            if matches!(action, Action::None) {
                action = shortcuts::action(ui_ctx, *busy && !source_navigation::enabled(ui_ctx), dialog_open || presets.draft.is_some(), !grid.shown && photo.is_some());
            }
        });
        live.egui_state
            .handle_platform_output(&live.window, output.platform_output.clone());
        // 이력 단계에 마우스를 올리면 화면만 그 단계로 다시 그린다.
        let hover = hover_id.zip(left_hover);
        if hover != self.history_hover {
            self.history_hover = hover;
            self.dirty = true;
        }
        Some((action, output))
    }

    /// 보정 전 비교(G1)에 쓸 사진: 현재 사진에 보정 전 명세(스냅샷 기준, 없으면 중립)를 담되
    /// 자르기·방향·원근은 지금 값을 써서 좌우·분할 그림이 같은 구도가 되게 한다.
    fn before_photo(&self) -> Option<photo_catalog::Photo> {
        let current = self.current.as_ref()?;
        let mut before = self
            .snapshot
            .baseline(Some(&current.id))
            .unwrap_or_else(EditSpec::neutral);
        let mut a = before.adjustments();
        a[2..].copy_from_slice(&self.spec.adjustments()[2..]);
        before.set_adjustments(a);
        let mut basic = before.basic();
        basic.set_orientation_code(self.spec.basic().orientation_code());
        before.set_basic(basic);
        let mut ext = before.extension();
        for slot in [
            photo_core::extension::Slot::TransformVertical,
            photo_core::extension::Slot::TransformHorizontal,
            photo_core::extension::Slot::TransformAspect,
            photo_core::extension::Slot::TransformScale,
        ] {
            ext.set(slot, self.spec.extension().get(slot));
        }
        before.set_extension(ext);
        let mut photo = current.clone();
        photo.spec = before;
        Some(photo)
    }

    /// 왼쪽 패널 요청: 이력 이동, 스냅샷 적용·추가·이름 바꾸기·지우기.
    fn develop_left_event(&mut self, event: develop_left::Event) {
        use develop_left::Event;
        let Some(photo) = self.current.as_ref().map(|p| p.id.clone()) else {
            return;
        };
        let change = match event {
            Event::Jump(index) => return self.handle(Action::HistoryJump(index)),
            Event::SnapshotApply(spec) => {
                self.spec = *spec;
                self.history_hover = None;
                self.dirty = true;
                self.info("스냅샷을 적용했습니다 · Ctrl+Z로 되돌립니다.".into());
                return;
            }
            Event::SnapshotAdd(name) => library::SnapshotChange::Add {
                name,
                spec: Box::new(self.spec),
            },
            Event::Preset(spec, name) => {
                self.spec = *spec;
                self.history_hover = None;
                self.dirty = true;
                self.info(format!(
                    "사전 설정 {name} · 양은 왼쪽 슬라이더, Ctrl+Z로 되돌립니다."
                ));
                return;
            }
            Event::SnapshotRename(id, name) => library::SnapshotChange::Rename { id, name },
            Event::SnapshotDelete(id) => library::SnapshotChange::Delete { id },
        };
        self.request(library::Command::Snapshot { photo, change });
    }

    /// 사용자 요청을 처리한다.
    fn handle(&mut self, action: Action) {
        if matches!(action, Action::GlobalHistoryClose) && !self.busy {
            self.global_history.shown = false;
            return;
        }
        if self.global_history.shown
            && !matches!(
                action,
                Action::None | Action::GlobalHistoryOpen | Action::GlobalHistoryApply
            )
        {
            return;
        }
        if matches!(action, Action::Undo | Action::Redo)
            && let Some(reason) = self
                .history_availability(matches!(action, Action::Redo))
                .reason
        {
            self.info(reason.into());
            return;
        }
        if matches!(action, Action::HistoryRestore) {
            if !self.busy
                && let Some(photo) = &self.current
                && let Some(spec) =
                    self.history_review
                        .restore_value(&self.history, &photo.id, self.spec)
            {
                self.history.observe(&photo.id, self.spec, false);
                self.spec = spec;
                self.history.observe(&photo.id, self.spec, false);
                self.history_review = Default::default();
                self.dirty = true;
            }
            return;
        }
        // 읽기 진입도 기존 후보 도구를 취소하는 공통 경로에 들어가기 전에 차단한다.
        if matches!(action, Action::HistoryOpen)
            && (self.grid.shown || self.presets.draft.is_some() || self.presets.precision.is_some())
        {
            return;
        }
        if matches!(action, Action::HistoryForget) {
            self.history_review = Default::default();
            return;
        }
        if matches!(action, Action::HistoryClose) {
            self.history_review.shown = false;
            return;
        }
        if self.history_review.shown && !matches!(action, Action::None) {
            return;
        }
        if !matches!(action, Action::None) {
            self.workspace_restore_allowed = false;
        }
        // 파일 취소 세대를 공유하는 별도 작업은 겹치지 않게 하고 편집·탐색·출력은 허용한다.
        if (self.batch_xmp.pending || self.xmp_rebuild.pending)
            && matches!(
                action,
                Action::Import
                    | Action::ResumeImport(_)
                    | Action::ImportFolder(_)
                    | Action::RemovePhotos(_)
                    | Action::TrashPhotos(_)
                    | Action::Prepare
                    | Action::VerifySources
                    | Action::Relink(_)
                    | Action::BatchRelinkOpen
                    | Action::IntegrityOpen
                    | Action::BundleBackupOpen
                    | Action::BundleRestoreOpen
            )
        {
            self.fail(
                "진행 중인 XMP 작업을 마치거나 취소한 뒤 파일 관리 작업을 시작하세요.".into(),
            );
            return;
        }
        let source_navigation = self.source_can_navigate()
            && matches!(
                action,
                Action::OpenPath(_)
                    | Action::OpenPhoto(_)
                    | Action::Navigate(_)
                    | Action::Library
                    | Action::Develop
                    | Action::Open
                    | Action::Browse
            );
        if self.busy
            && !source_navigation
            && !matches!(
                action,
                Action::None
                    | Action::Support
                    | Action::CancelCamera
                    | Action::SaveDiagnostics
                    | Action::BundleCancel
                    | Action::BatchRelinkCancel
                    | Action::BatchRelinkClose
                    | Action::BatchXmpCancel
                    | Action::BatchXmpClose
                    | Action::XmpRebuildCancel
                    | Action::XmpRebuildClose
                    | Action::IntegrityCancel
                    | Action::IntegrityClose
                    | Action::BundleClose
                    | Action::BatchClose
                    | Action::BatchHistoryClose
                    | Action::ReplayCancel
                    | Action::ExportCancel
                    | Action::CancelImport
                    | Action::Page(_)
                    | Action::Search(_)
            )
        {
            return;
        }
        if self.batch_review.modal()
            && matches!(action, Action::UndoBatch | Action::BatchUndo)
            && (self.batch_review.review.is_some()
                || self.batch_review.pending
                || self.batch_review.active.is_some())
        {
            return;
        }
        if self.batch_history.shown
            && !matches!(
                action,
                Action::None
                    | Action::BatchHistorySelect(_)
                    | Action::BatchHistoryOpenPhoto(_)
                    | Action::BatchHistoryRecheck
                    | Action::BatchHistoryDelete
                    | Action::BatchHistoryClear
                    | Action::BatchHistoryClose
            )
        {
            return;
        }
        if self.catalog_bundle.modal()
            && !matches!(
                action,
                Action::None
                    | Action::BundleBackupConfirm(_)
                    | Action::BundleRestoreConfirm { .. }
                    | Action::BundleCancel
                    | Action::BundleClose
            )
        {
            return;
        }
        if self.batch_relink.modal()
            && !matches!(
                action,
                Action::None
                    | Action::BatchRelinkInventory(_)
                    | Action::BatchRelinkChooseRoot
                    | Action::BatchRelinkPreview { .. }
                    | Action::BatchRelinkVerify(_)
                    | Action::BatchRelinkApply(_)
                    | Action::BatchRelinkCancel
                    | Action::BatchRelinkClose
            )
        {
            return;
        }
        if self.integrity.modal()
            && !matches!(
                action,
                Action::None
                    | Action::IntegrityInspect { .. }
                    | Action::IntegritySave
                    | Action::IntegrityVerify(_)
                    | Action::IntegrityCancel
                    | Action::IntegrityClose
                    | Action::IntegrityPruneMasks
                    | Action::IntegrityRestore
                    | Action::IntegrityRelink
                    | Action::IntegrityXmpReview
                    | Action::IntegrityXmpRebuild
            )
        {
            return;
        }
        if self.batch_review.modal()
            && !matches!(
                action,
                Action::None
                    | Action::BatchConfirm
                    | Action::BatchClose
                    | Action::BatchRecheck
                    | Action::BatchUndo
                    | Action::UndoBatch
            )
        {
            return;
        }
        if matches!(
            action,
            Action::SnapshotCapture
                | Action::SnapshotToggle
                | Action::SnapshotRestore
                | Action::SnapshotInitialReview
                | Action::SnapshotRestoreReview
                | Action::SnapshotRestoreApply
                | Action::SnapshotPreview
                | Action::SnapshotRefresh
                | Action::SnapshotRestoreCancel
                | Action::SnapshotReview
                | Action::SnapshotClear
        ) {
            self.snapshot_action(action);
            return;
        }
        if matches!(
            action,
            Action::Presets
                | Action::Precision
                | Action::ReplayRead
                | Action::Undo
                | Action::Redo
                | Action::Paste
        ) {
            self.suspend_snapshot();
        }
        if !matches!(
            action,
            Action::None
                | Action::Presets
                | Action::PresetPreview
                | Action::PresetApply
                | Action::PresetCancel
                | Action::PresetBatch
                | Action::PresetPrecision
                | Action::Fit
                | Action::Native
                | Action::ReadUserPresets
                | Action::TransferUserPresets(_)
                | Action::CancelUserTransfer
        ) {
            self.cancel_preset();
        }
        match action {
            Action::BatchRelinkOpen => {
                self.batch_relink
                    .open(self.grid.selected.iter().cloned().collect());
            }
            Action::BatchRelinkInventory(scope) => {
                if self.request(library::Command::BatchRelinkInventory(scope)) {
                    self.busy = true;
                    self.batch_relink.pending = true;
                    self.info("오프라인 원본 인벤토리를 읽는 중…".into());
                }
            }
            Action::BatchRelinkChooseRoot => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("이동한 원본의 새 루트 선택")
                    .pick_folder()
                {
                    self.batch_relink.set_new_root(path);
                }
            }
            Action::BatchRelinkPreview { inventory, mapping } => {
                if self.request(library::Command::BatchRelinkPreview { inventory, mapping }) {
                    self.busy = true;
                    self.batch_relink.pending = true;
                    self.info("루트 경계와 후보 파일을 확인하는 중…".into());
                }
            }
            Action::BatchRelinkVerify(review) => {
                if self.request(library::Command::BatchRelinkVerify(review)) {
                    self.busy = true;
                    self.batch_relink.pending = true;
                    self.info("후보 원본의 SHA-256을 제한 병렬로 확인하는 중…".into());
                }
            }
            Action::BatchRelinkApply(review) => {
                if self.request(library::Command::BatchRelinkApply(review)) {
                    self.busy = true;
                    self.batch_relink.pending = true;
                    self.info("후보를 다시 확인하고 카탈로그 위치를 원자 적용하는 중…".into());
                }
            }
            Action::BatchRelinkCancel => {
                if let Some(worker) = &self.worker {
                    worker.cancel_file_operation();
                    self.info("원본 재연결 취소 요청됨…".into());
                }
            }
            Action::BatchRelinkClose => self.batch_relink = Default::default(),
            Action::BundleBackupOpen => {
                let catalog_name = self
                    .catalog_path
                    .as_deref()
                    .and_then(|path| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "catalog.sqlite".into());
                self.catalog_bundle.begin_backup(
                    catalog_name,
                    self.presets.users.definitions.len(),
                    self.batch_history.entries.len(),
                );
            }
            Action::BundleBackupConfirm(selection) => {
                if let Some(destination) = rfd::FileDialog::new()
                    .set_title("새 카탈로그 작업 묶음")
                    .add_filter("카탈로그 작업 묶음", &["pewb"])
                    .set_file_name("catalog-work.pewb")
                    .save_file()
                {
                    self.pending_bundle = Some((destination, selection));
                    self.save(AfterSave::BundleBackup);
                }
            }
            Action::BundleRestoreOpen => {
                if let Some(source) = rfd::FileDialog::new()
                    .set_title("복원할 카탈로그 작업 묶음")
                    .add_filter("카탈로그 작업 묶음", &["pewb"])
                    .pick_file()
                    && self.request(library::Command::BundleInspect(source))
                {
                    self.busy = true;
                    self.catalog_bundle.begin_inspect();
                    self.info("묶음 구조와 모든 SHA-256을 검사하는 중…".into());
                }
            }
            Action::BundleRestoreConfirm { source, selection } => {
                if let Some(destination) = rfd::FileDialog::new()
                    .set_title("존재하지 않는 새 복원 디렉터리 이름")
                    .set_file_name("catalog-restored")
                    .save_file()
                    && self.request(library::Command::BundleRestore {
                        source,
                        destination,
                        selection,
                    })
                {
                    self.busy = true;
                    self.catalog_bundle.pending = true;
                    self.info("묶음을 검증하고 새 디렉터리로 복원하는 중…".into());
                }
            }
            Action::BundleCancel => {
                if let Some(worker) = &self.worker {
                    worker.cancel_file_operation();
                    self.info("작업 묶음 취소 요청됨…".into());
                }
            }
            Action::BundleClose => {
                self.catalog_bundle = Default::default();
                self.pending_bundle = None;
            }
            Action::ReadUserPresets => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("사용자 정의 이동 JSON", &["json"])
                    .pick_file()
                    && self.request(library::Command::PresetTransfer(
                        preset_transfer::Task::Read(path),
                    ))
                {
                    self.busy = true;
                }
            }
            Action::TransferUserPresets(mut task) => {
                if let preset_transfer::Task::Export(path, _) = &mut task {
                    let Some(destination) = rfd::FileDialog::new()
                        .set_file_name("user-presets.json")
                        .save_file()
                    else {
                        return;
                    };
                    *path = destination;
                }
                if self.request(library::Command::PresetTransfer(task)) {
                    self.busy = true;
                }
            }
            Action::CancelUserTransfer => self.presets.users.transfer = None,
            Action::UserPreset(change) => {
                if self.request(library::Command::UserPresets(change)) {
                    self.busy = true;
                }
            }
            Action::Presets => {
                if let Some(photo) = &self.current {
                    self.presets.open(photo.id.clone(), self.spec);
                    self.dirty = true;
                }
            }
            Action::PresetPreview => self.dirty = true,
            Action::PresetApply => self.apply_preset(),
            Action::PresetPrecision => {
                if let Some(draft) = self.presets.draft.take() {
                    if let Some(result) = draft.result() {
                        let mut edit = precision::Precision::new(draft.id, draft.base);
                        edit.values = photo_core::preset::Field::all()
                            .map(|f| f.value(&result).unwrap().to_string())
                            .collect();
                        self.presets.precision = Some(edit);
                    }
                    self.dirty = true;
                }
            }
            Action::PresetCancel => self.cancel_preset(),
            Action::PresetBatch => self.begin_batch_review(),
            Action::BatchConfirm => self.confirm_batch_review(),
            Action::BatchRecheck => self.recheck_batch(),
            Action::BatchOpenResult => self.batch_review.reopen_result(),
            Action::BatchHistoryOpen => self.open_batch_history(),
            Action::BatchHistorySelect(index) => self.select_batch_history(index),
            Action::BatchHistoryOpenPhoto(id) => self.open_batch_history_photo(id),
            Action::BatchHistoryRecheck => self.recheck_batch_history(),
            Action::BatchHistoryDelete => self.delete_batch_history(),
            Action::BatchHistoryClear => self.clear_batch_history(),
            Action::BatchHistoryClose => self.batch_history.shown = false,
            Action::BatchClose => {
                if self.batch_review.active.is_none() && !self.batch_review.undoing {
                    if self.batch_review.pending {
                        self.busy = false;
                    }
                    self.batch_review.cancel();
                }
            }
            Action::BatchUndo => {
                self.batch_review.undoing = true;
                self.batch_review.shown = self.batch_review.report.is_some();
                self.save(AfterSave::UndoBatch);
                if !self.busy {
                    self.batch_review.undoing = false;
                }
            }
            Action::Precision => {
                if let Some(photo) = &self.current {
                    self.presets.precision(photo.id.clone(), self.spec);
                    self.dirty = true;
                }
            }
            Action::ReplayCancel => self.cancel_replay(),
            Action::ReplayRead => self.browse_replay(),
            Action::ReplayExport => {
                self.close_precision();
                self.save(AfterSave::ReplayExport);
            }
            Action::PrecisionPreview => self.dirty = true,
            Action::PrecisionApply => self.apply_precision(),
            Action::PrecisionClose => self.close_precision(),
            Action::Reproduction => {
                self.close_precision();
                self.save(AfterSave::Reproduction);
            }
            Action::Support => self.support_open = true,
            Action::SaveDiagnostics => {
                let report = format!(
                    "{}\n\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
                    self.diagnostics.report(&self.environment),
                    memory_snapshot::Snapshot::take(self.ctx.as_ref().map(|c| c.device())).report(),
                    resident_budget::global().report(),
                    self.metrics.report(),
                    self.batch_xmp.range_notice.report(false),
                    self.xmp_rebuild.range_notice.report(true),
                    self.snapshot
                        .diagnostics(self.current.as_ref().map(|p| &p.id), self.spec),
                    self.history_review.diagnostics()
                );
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("studio-diagnostics.txt")
                    .save_file()
                {
                    match diagnostics::save(&path, &report) {
                        Ok(()) => self.info(format!("진단 기록 저장: {}", path.display())),
                        Err(error) => {
                            self.fail(format!("진단 저장 실패 (새 파일명을 선택하세요): {error}"))
                        }
                    }
                }
            }
            Action::SaveExplorationMetrics => {
                let report = self.metrics.report();
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("studio-exploration-metrics.txt")
                    .save_file()
                {
                    match diagnostics::save(&path, &report) {
                        Ok(()) => self.info(format!("탐색 측정 저장: {}", path.display())),
                        Err(error) => self.fail(format!(
                            "탐색 측정 저장 실패 (새 파일명을 선택하세요): {error}"
                        )),
                    }
                }
            }
            Action::Backup => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("새 카탈로그 백업 파일")
                    .set_file_name("catalog-backup.sqlite")
                    .save_file()
                    && self.request(library::Command::Backup(path))
                {
                    self.busy = true;
                }
            }
            Action::Restore => {
                if let Some(source) = rfd::FileDialog::new()
                    .set_title("복원할 카탈로그 백업 선택")
                    .pick_file()
                    && let Some(destination) = rfd::FileDialog::new()
                        .set_title("복원 사본을 새 파일에 저장")
                        .set_file_name("catalog-restored.sqlite")
                        .save_file()
                    && self.request(library::Command::Restore {
                        source,
                        destination,
                    })
                {
                    self.busy = true;
                    self.info("백업을 검사하고 새 카탈로그로 복원합니다…".into());
                }
            }
            Action::VerifySources => {
                if self.request(library::Command::VerifySources) {
                    self.grid.preparing = true;
                    self.grid.preparation_progress = "원본 연결 확인 준비 중…".into();
                }
            }
            Action::Relink(photo) => {
                if let Some(candidate) = rfd::FileDialog::new()
                    .set_title("같은 내용의 원본 파일 선택")
                    .pick_file()
                    && self.request(library::Command::Relink {
                        photo: *photo,
                        candidate,
                    })
                {
                    self.busy = true;
                    self.info("원본 내용을 대조하고 있습니다…".into());
                }
            }
            Action::ReviewXmp(id) => {
                if self.request(library::Command::ReviewXmp(id)) {
                    self.busy = true;
                }
            }
            Action::IntegrityOpen => self
                .integrity
                .open(self.grid.selected.iter().cloned().collect()),
            Action::IntegrityInspect { scope, full } => {
                if self.request(library::Command::IntegrityInspect {
                    scope,
                    full,
                    keep: mask_grids::session_ids(),
                }) {
                    self.busy = true;
                    self.integrity.pending = true;
                    self.info("DB·RAW·XMP·캐시를 읽기 전용으로 점검하고 있습니다…".into());
                }
            }
            Action::IntegritySave => {
                if let Some(report) = self.integrity.report.as_ref()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_title("경로 없는 무결성 보고서를 새 파일로 저장")
                        .set_file_name("catalog-integrity.json")
                        .add_filter("무결성 JSON", &["json"])
                        .add_filter("무결성 텍스트", &["txt"])
                        .save_file()
                {
                    match integrity::save(&path, report) {
                        Ok(()) => {
                            self.integrity.saved_path = Some(path.clone());
                            self.info(format!("무결성 보고서 저장: {}", path.display()));
                        }
                        Err(error) => self.fail(format!(
                            "무결성 보고서 저장 실패 (새 파일명을 선택하세요): {error}"
                        )),
                    }
                }
            }
            Action::IntegrityVerify(path) => {
                if self.request(library::Command::IntegrityVerify(path)) {
                    self.busy = true;
                    self.integrity.pending = true;
                    self.info("저장 보고서 해시와 현재 카탈로그 범위를 재검증합니다…".into());
                }
            }
            Action::IntegrityCancel => {
                if let Some(worker) = &self.worker {
                    worker.cancel_file_operation();
                }
                self.info("카탈로그 무결성 점검 취소를 요청했습니다.".into());
            }
            Action::IntegrityPruneMasks => {
                if self.request(library::Command::MaskRasterPrune {
                    keep: mask_grids::session_ids(),
                }) {
                    self.busy = true;
                    self.integrity.pending = true;
                    self.info("사용되지 않는 마스크 격자를 정리합니다…".into());
                }
            }
            Action::IntegrityClose => self.integrity = Default::default(),
            Action::IntegrityRestore => {
                self.integrity = Default::default();
                self.handle(Action::Restore);
            }
            Action::IntegrityRelink => {
                self.integrity = Default::default();
                self.batch_relink
                    .open(self.grid.selected.iter().cloned().collect());
            }
            Action::IntegrityXmpReview => {
                let ids = self
                    .integrity
                    .report
                    .as_ref()
                    .map_or_else(Vec::new, integrity::Report::xmp_review_ids);
                self.integrity = Default::default();
                self.batch_xmp.open(ids);
            }
            Action::IntegrityXmpRebuild => {
                self.integrity = Default::default();
                self.xmp_rebuild
                    .open(self.grid.selected.iter().cloned().collect());
            }
            Action::XmpRebuildOpen => self
                .xmp_rebuild
                .open(self.grid.selected.iter().cloned().collect()),
            Action::XmpScopeCheck { rebuild } => {
                let state_pending = if rebuild {
                    self.xmp_rebuild.pending
                } else {
                    self.batch_xmp.pending
                };
                if state_pending {
                    return;
                }
                let notice = if rebuild {
                    &mut self.xmp_rebuild.range_notice
                } else {
                    &mut self.batch_xmp.range_notice
                };
                if let Some(request) = notice.begin_check() {
                    let sent = self.request(library::Command::XmpScopeCheck { rebuild, request });
                    if !sent {
                        let notice = if rebuild {
                            &mut self.xmp_rebuild.range_notice
                        } else {
                            &mut self.batch_xmp.range_notice
                        };
                        notice.checked(request, Err("요청을 보내지 못했습니다.".into()));
                    }
                }
            }
            Action::XmpRebuildInventory(scope) => {
                if !self.xmp_request_allowed(false) {
                    return;
                }
                if self.request(library::Command::XmpRebuildInventory(scope)) {
                    self.xmp_rebuild.range_notice.invalidate_check();
                    self.xmp_rebuild.pending = true;
                    self.info("RAW·DB·XMP 재구축 기준을 제한 검사하고 있습니다…".into());
                }
            }
            Action::XmpRebuildApply(review) => {
                if !self.xmp_request_allowed(true) {
                    return;
                }
                if self.request(library::Command::XmpRebuildApply(review)) {
                    self.xmp_rebuild.range_notice.invalidate_check();
                    self.xmp_rebuild.pending = true;
                    self.info("선택한 XMP를 재검사·원자 공개·재파싱하고 있습니다…".into());
                }
            }
            Action::XmpRebuildReviewConflicts(ids) => {
                if !self.xmp_request_allowed(false) {
                    return;
                }
                self.xmp_rebuild.reset();
                self.batch_xmp.open(ids.clone());
                if self.request(library::Command::BatchXmpInventory(
                    batch_xmp::Scope::Selected(ids),
                )) {
                    self.batch_xmp.range_notice.invalidate_check();
                    self.batch_xmp.pending = true;
                    self.info("충돌 사진의 XMP 원문과 카탈로그 정본을 읽고 있습니다…".into());
                }
            }
            Action::XmpRebuildCancel => {
                if !self.xmp_rebuild.pending {
                    return;
                }
                if let Some(worker) = &self.worker {
                    worker.cancel_file_operation();
                }
                self.info("XMP 재구축 취소를 요청했습니다.".into());
            }
            Action::XmpRebuildClose => {
                self.xmp_rebuild.hide();
                self.diagnostics
                    .record("XMP 재구축 수명", &self.xmp_rebuild.diagnostic());
            }
            Action::BatchXmpOpen => self
                .batch_xmp
                .open(self.grid.selected.iter().cloned().collect()),
            Action::BatchXmpInventory(scope) => {
                if !self.xmp_request_allowed(false) {
                    return;
                }
                if self.request(library::Command::BatchXmpInventory(scope)) {
                    self.batch_xmp.range_notice.invalidate_check();
                    self.batch_xmp.pending = true;
                    self.info("XMP sidecar를 제한 병렬로 읽고 있습니다…".into());
                }
            }
            Action::BatchXmpApply(review) => {
                if !self.xmp_request_allowed(true) {
                    return;
                }
                if self.request(library::Command::BatchXmpApply(review)) {
                    self.batch_xmp.range_notice.invalidate_check();
                    self.batch_xmp.pending = true;
                    self.info("XMP 선택을 재검사하고 카탈로그 정본부터 반영합니다…".into());
                }
            }
            Action::BatchXmpCancel => {
                if !self.batch_xmp.pending {
                    return;
                }
                if let Some(worker) = &self.worker {
                    worker.cancel_file_operation();
                }
                self.info("XMP 일괄 작업 취소를 요청했습니다.".into());
            }
            Action::BatchXmpClose => {
                self.batch_xmp.hide();
                self.diagnostics
                    .record("XMP 검토 수명", &self.batch_xmp.diagnostic());
            }
            Action::ResolveXmp(choice) => {
                if let Some((photo, reviewed)) = self.xmp_review.clone()
                    && self.request(library::Command::ResolveXmp {
                        photo,
                        reviewed,
                        choice,
                    })
                {
                    self.busy = true;
                    self.xmp_review = None;
                }
            }
            Action::CloseReview => self.xmp_review = None,
            Action::MatchCamera => {
                if self.camera_analysis.pending {
                    return;
                }
                if let (Some(photo), Some(opened)) = (&self.current, &self.photo) {
                    let photo = photo.clone();
                    let frame = opened.frame.clone();
                    let generation = self.camera_analysis.begin(
                        photo.clone(),
                        self.spec,
                        self.selection.clone(),
                    );
                    if !self.request(library::Command::MatchCamera {
                        generation,
                        photo,
                        frame,
                    }) {
                        self.camera_analysis.clear();
                    }
                }
            }
            Action::ApplyCamera => {
                match self
                    .camera_analysis
                    .apply(self.current.as_ref(), self.spec, &self.selection)
                {
                    Ok(spec) => {
                        if let Some(photo) = &self.current {
                            self.history.observe(&photo.id, self.spec, false);
                        }
                        self.spec = spec;
                        if let Some(photo) = &self.current {
                            self.history.observe(&photo.id, self.spec, false);
                        }
                        self.dirty = true;
                        self.info("검토한 카메라 색감을 적용했습니다.".into());
                    }
                    Err(error) => self.fail(error),
                }
            }
            Action::CancelCamera => {
                self.camera_analysis.clear();
                if let Some(worker) = &self.worker {
                    worker.cancel_analysis();
                }
                self.histogram_pending = false;
                self.histogram_requested = None;
            }
            Action::RetryHistogram => {
                self.histogram_error = None;
                self.histogram_requested = None;
            }
            Action::Sync => {
                if self.pending_edit().is_some() {
                    self.save(AfterSave::None);
                } else if let Some(photo) = &self.current {
                    self.request(library::Command::Sync {
                        id: photo.id.clone(),
                        revision: photo.revision,
                    });
                }
            }
            Action::Collection(change) => {
                self.request(library::Command::Collection(change));
            }
            Action::Search(filter) => {
                self.grid.keyboard.landing = None;
                let offset = self.grid.search_offset(&filter);
                if self.request_page(offset, filter.clone()) {
                    self.grid.failed_query = None;
                    self.grid.filter = filter;
                } else {
                    // 필터 바는 조건이 바뀌면 자동 요청한다. 실패한 같은 조건을 반복하지 않는다.
                    self.grid.failed_query = Some(filter);
                }
            }
            Action::Select(save) => {
                if self.request(library::Command::Save(*save)) {
                    self.busy = true;
                    self.after_save = AfterSave::None;
                }
            }
            Action::Library => {
                if self.source_can_navigate() {
                    self.grid.shown = true;
                } else {
                    self.save(AfterSave::Library);
                }
            }
            Action::Develop => {
                if self.photo.is_some() {
                    self.grid.shown = false;
                }
            }
            Action::Panels(panels) => {
                if let Some(live) = &self.live {
                    let ctx = live.egui_ctx.clone();
                    // 왼쪽 패널은 라이브러리에서는 소스, 현상에서는 이력 패널이다.
                    let left = if self.grid.shown {
                        self.grid.sources_visible(&ctx)
                    } else {
                        develop_left::visible(&ctx)
                    };
                    let next = lr_keys::PanelState::read(&ctx, left).toggle(panels);
                    next.write(&ctx);
                    if next.left != left {
                        if self.grid.shown {
                            self.grid.sources_open = Some(next.left);
                        } else {
                            develop_left::set_visible(&ctx, next.left);
                        }
                    }
                }
            }
            Action::Cull(cull) => {
                if !self.grid.shown && self.current.is_some() {
                    lr_keys::apply_cull(&mut self.selection, cull);
                    if cull.advance {
                        self.handle(Action::Navigate(1));
                    }
                }
            }
            Action::QuickCollection => {
                if let (Some(quick), Some(photo)) = (self.grid.sources.quick_id(), &self.current) {
                    let photos = vec![photo.id.clone()];
                    self.handle(Action::Collection(library::CollectionChange::Toggle {
                        id: quick,
                        photos,
                    }));
                }
            }
            Action::DevelopFocused => self.develop_focused(),
            Action::AutoTone => self.auto_tone(),
            Action::Upright(mode) => self.upright(mode),
            Action::LensProfile => self.lens_profile(),
            Action::ChooseLensfun => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("lensfun 자료 폴더(data/db) 선택")
                    .pick_folder()
                {
                    match lens_profiles::Database::load(&folder) {
                        Ok(db) => {
                            self.info(format!(
                                "lensfun 자료: 렌즈 {}개 · {}",
                                db.lens_count(),
                                folder.display()
                            ));
                            self.lensfun = Some((folder.clone(), std::sync::Arc::new(db)));
                            self.lensfun_folder = Some(folder);
                        }
                        Err(error) => self.fail(error),
                    }
                }
            }
            Action::ClipOverlayChanged => self.dirty = true,
            Action::ToggleMonochrome => {
                if self.photo.is_some() {
                    let mut basic = self.spec.basic();
                    let mono = basic.monochrome();
                    basic.set(
                        photo_core::basic::Slot::Monochrome,
                        if mono { 0.0 } else { 1.0 },
                    );
                    self.spec.set_basic(basic);
                    self.dirty = true;
                }
            }
            Action::AutoWhiteBalance | Action::PickWhiteBalance(_) => {
                let pick = match action {
                    Action::PickWhiteBalance(p) => Some(p),
                    _ => None,
                };
                self.balance_white(pick);
            }
            Action::LibraryView(loupe) => {
                if !self.grid.shown {
                    if let Some(photo) = &self.current {
                        self.grid.keyboard.point_to(photo.id.clone());
                    }
                    self.handle(Action::Library);
                }
                self.grid.set_loupe(loupe, self.worker.as_ref());
            }
            Action::CropTool => {
                if self.grid.shown {
                    self.develop_focused();
                }
                if let Some(live) = &self.live {
                    develop_tools::open(&live.egui_ctx, 3);
                }
            }
            Action::Navigate(delta) => {
                let selected =
                    match &self.source_navigation.photo {
                        Some(id) => self.grid.photos.iter().find(|photo| &photo.id == id),
                        None => self.source_navigation.path.as_ref().and_then(|path| {
                            self.grid.photos.iter().find(|photo| &photo.path == path)
                        }),
                    }
                    .or(self.current.as_ref());
                if let Some(id) = selected.and_then(|photo| self.grid.adjacent_id(&photo.id, delta))
                {
                    self.open_photo(id);
                }
            }
            Action::Import => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("가져올 사진 폴더(메모리 카드) 선택")
                    .pick_folder()
                {
                    self.import_dialog = Some(import_plan::Options {
                        source: folder,
                        ..Default::default()
                    });
                }
            }
            Action::ImportDestination => {
                if let Some(options) = self.import_dialog.as_mut()
                    && let Some(folder) = rfd::FileDialog::new()
                        .set_title("복사·이동할 목적지 폴더")
                        .pick_folder()
                {
                    options.destination = Some(folder);
                }
            }
            Action::ImportCancel => {
                self.import_dialog = None;
                if let Some(job) = &self.import_job {
                    job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            Action::ImportStart => self.start_import(),
            Action::DevelopLeft(event) => self.develop_left_event(event),
            Action::PastePrevious => match self.previous_spec {
                Some(previous) if self.current.is_some() => {
                    self.spec =
                        photo_core::copy_edits::CopyGroups::previous().apply(&previous, &self.spec);
                    self.dirty = true;
                    self.info(
                        "직전 사진의 보정을 적용했습니다(마스크 제외) · Ctrl+Z로 되돌립니다."
                            .into(),
                    );
                }
                _ => self.info("직전에 연 사진이 없습니다.".into()),
            },
            Action::ToggleAutoSync => self.toggle_auto_sync(),
            Action::SyncSettings => {
                if self.grid.selected.len() < 2 {
                    self.info(
                        "동기화할 사진을 두 장 이상 선택하세요(필름스트립 Ctrl+클릭).".into(),
                    );
                } else {
                    let groups = photo_core::copy_edits::CopyGroups::modified(&self.spec);
                    if groups.any() {
                        self.handle(Action::Copy);
                        self.copy_groups = groups;
                        self.handle(Action::PasteBatch);
                    } else {
                        self.info("바뀐 보정이 없습니다.".into());
                    }
                }
            }
            Action::HistoryJump(index) => {
                if let Some(photo) = &self.current
                    && let Some(spec) = self.history.jump(&photo.id, index)
                {
                    self.spec = spec;
                    self.history_hover = None;
                    self.dirty = true;
                }
            }
            Action::RenamePhoto { id, path, name } => {
                if self.current.as_ref().is_some_and(|p| p.id == id) && self.photo.is_some() {
                    self.fail("현상에 열린 사진은 이름을 바꿀 수 없습니다. 다른 사진을 연 뒤 다시 시도하세요.".into());
                } else if self.request(library::Command::RenamePhoto { id, path, name }) {
                    self.busy = true;
                }
            }
            Action::TrashPhotos(ids) => {
                if self
                    .current
                    .as_ref()
                    .is_some_and(|photo| ids.contains(&photo.id))
                {
                    self.fail("현상 화면에 열린 사진은 삭제할 수 없습니다. 다른 사진을 열거나 닫은 뒤 다시 시도하세요.".into());
                } else if self.request(library::Command::TrashPhotos(ids)) {
                    self.busy = true;
                }
            }
            Action::RemovePhotos(ids) => {
                // 현상 중인 사진을 지우면 저장·이력이 사라진 ID를 가리키므로 먼저 닫게 한다.
                if self
                    .current
                    .as_ref()
                    .is_some_and(|photo| ids.contains(&photo.id))
                {
                    self.fail("현상 화면에 열린 사진은 제거할 수 없습니다. 다른 사진을 열거나 닫은 뒤 다시 시도하세요.".into());
                } else if self.request(library::Command::RemovePhotos(ids)) {
                    self.busy = true;
                }
            }
            Action::ImportFolder(folder) => {
                if self.request(library::Command::Import(folder)) {
                    self.grid.importing = true;
                    self.grid.shown = true;
                    self.grid.progress = "폴더를 다시 읽는 중…".into();
                }
            }
            Action::ResumeImport(folder) => {
                if self.request(library::Command::Import(folder)) {
                    self.grid.importing = true;
                    self.grid.resume_import = None;
                    self.grid.shown = true;
                    self.grid.progress = "중단 지점 재검증 준비 중…".into();
                }
            }
            Action::Prepare => {
                if self.request(library::Command::Prepare) {
                    self.grid.preparing = true;
                    self.grid.preparation_progress = "썸네일 준비 요청됨…".into();
                }
            }
            Action::CancelImport => {
                self.diagnostics
                    .record("취소 요청", "가져오기/썸네일/원본 확인 취소 요청");
                if let Some(worker) = &self.worker {
                    worker.cancel_import();
                }
                let message = "취소 요청됨 · 현재 파일 처리가 끝나면 멈춥니다.";
                if self.grid.importing {
                    self.grid.progress = message.into();
                }
                if self.grid.preparing {
                    self.grid.preparation_progress = message.into();
                }
            }
            Action::Page(offset) => {
                self.request_page(offset, self.grid.filter.clone());
            }
            Action::OpenPath(path) => {
                let width = self.image_target_width();
                self.open(path, width);
            }
            Action::OpenPhoto(id) => self.open_photo(id),
            Action::SetInfo(id, info) => {
                self.request(library::Command::SetInfo(id, info));
            }
            Action::Rotate(step) => {
                let developing = !self.grid.shown && self.photo.is_some();
                let cursor = self.grid.keyboard.id.clone();
                let open = self.current.as_ref().map(|p| p.id.clone());
                if developing || (cursor.is_some() && cursor == open && self.photo.is_some()) {
                    self.spec.reorient(step);
                    self.dirty = true;
                } else if let Some(photo) =
                    cursor.and_then(|id| self.grid.photos.iter().find(|p| p.id == id).cloned())
                {
                    let mut spec = photo.spec;
                    spec.reorient(step);
                    let selection = photo.selection.clone();
                    self.handle(Action::Select(Box::new(library::Save {
                        journal: None,
                        operation: None,
                        photo,
                        spec,
                        selection,
                    })));
                } else {
                    self.info("돌릴 사진을 먼저 고르세요.".into());
                }
            }
            Action::SpotTool => {
                if let Some(live) = &self.live {
                    let on = !spot_tool::active(&live.egui_ctx);
                    spot_tool::set_active(&live.egui_ctx, on);
                    if on {
                        develop_tools::open(&live.egui_ctx, 7);
                    }
                }
            }
            Action::AddSpot(uv) => {
                if let (Some(live), Some(photo)) = (&self.live, &self.photo) {
                    let a = photo.frame.metadata.active_area;
                    let aspect = a.width.min(a.height) as f32 / a.width.max(1) as f32;
                    if spot_tool::add(&live.egui_ctx, &mut self.spec, uv, aspect) {
                        self.dirty = true;
                    } else {
                        self.info("점은 16개까지입니다. 패널에서 지운 뒤 다시 누르세요.".into());
                    }
                }
            }
            Action::PickRangeColor(mask, uv) => {
                if let Some(photo) = self.photo.as_mut() {
                    let camera = photo.guide().fine.sample(uv);
                    let rgb = photo_core::tat::camera_to_linear(
                        &photo.frame.metadata.color,
                        self.spec.wb_gains(),
                        camera,
                    );
                    match photo_core::tat::hue_turns(rgb) {
                        Some(hue) => {
                            let mut locals = self.spec.mask_locals();
                            let mut range = locals.range(mask);
                            range.kind = photo_core::mask_locals::Range::Color;
                            range.hue = hue;
                            locals.set_range(mask, range);
                            self.spec.set_mask_locals(locals);
                            self.dirty = true;
                        }
                        None => self.info("무채색이라 색 범위로 고를 수 없습니다.".into()),
                    }
                }
            }
            Action::Tat(input) => match input {
                TatInput::Start(target, uv) => {
                    if let Some(photo) = self.photo.as_mut() {
                        let guide = photo.guide();
                        let camera = guide.fine.sample(uv);
                        let rgb = photo_core::tat::camera_to_linear(
                            &photo.frame.metadata.color,
                            self.spec.wb_gains(),
                            camera,
                        );
                        let weights = if target == photo_core::tat::Target::Curve {
                            let lum = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2])
                                * self.spec.exposure_ev().exp2();
                            photo_core::tat::curve_weights(lum, self.spec.extension().splits())
                        } else {
                            photo_core::tat::band_weights(rgb)
                        };
                        if weights.iter().all(|w| *w == 0.0) {
                            self.info("무채색이라 색상 믹서로 조절할 색이 없습니다.".into());
                        } else {
                            self.tat = Some(photo_core::tat::Drag {
                                target,
                                weights,
                                start: self.spec,
                            });
                        }
                    }
                }
                TatInput::Drag(amount) => {
                    if let Some(drag) = self.tat {
                        let next = drag.apply(amount);
                        if next != self.spec {
                            self.spec = next;
                            self.dirty = true;
                        }
                    }
                }
                TatInput::End => self.tat = None,
            },
            Action::BeforeAfter(split) => {
                let mode = if split {
                    reference_view::Mode::Split
                } else {
                    reference_view::Mode::Before
                };
                if self.reference.active && self.reference.mode == mode {
                    self.reference.close(self.worker.as_ref());
                } else if let Some(photo) = self.before_photo() {
                    self.reference.set_before(photo, mode, self.worker.as_ref());
                }
            }
            Action::ReferenceView => {
                let fallback = self.previous_photo.clone().or_else(|| {
                    // 직전 사진이 없으면 목록에서 현재 사진 다음(없으면 앞) 사진을 쓴다.
                    let current = self.current.as_ref()?;
                    self.grid
                        .adjacent_id(&current.id, 1)
                        .or_else(|| self.grid.adjacent_id(&current.id, -1))
                        .and_then(|id| self.grid.photos.iter().find(|p| p.id == id).cloned())
                });
                let on = self.reference.toggle(fallback, self.worker.as_ref());
                if !on && !self.reference.active && self.reference.photo.is_none() {
                    self.info(
                        "참조로 쓸 사진이 없습니다. 필름스트립 사진을 오른쪽 클릭해 고르세요."
                            .into(),
                    );
                }
            }
            Action::SetReference(id) => {
                if let Some(photo) = self.grid.photos.iter().find(|p| p.id == id).cloned() {
                    self.reference.set(photo, self.worker.as_ref());
                    self.reference.active = true;
                }
            }
            Action::VirtualCopy => {
                let developing = !self.grid.shown && self.photo.is_some();
                let target = if developing {
                    self.current
                        .as_ref()
                        .map(|p| (p.id.clone(), Some(Box::new(self.spec))))
                } else {
                    self.grid.keyboard.id.clone().map(|id| (id, None))
                };
                match target {
                    Some((photo, spec)) => {
                        if self.request(library::Command::VirtualCopy { photo, spec }) {
                            self.busy = true;
                        }
                    }
                    None => self.info("가상 사본을 만들 사진을 먼저 고르세요.".into()),
                }
            }
            Action::Copy => {
                self.clipboard = Some(self.spec);
                self.clipboard_source = self
                    .current
                    .as_ref()
                    .map(|p| {
                        p.path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    })
                    .unwrap_or_default();
                self.info(
                    "보정을 복사했습니다. 라이브러리에서 대상 사진을 선택하고 위에서 그룹을 적용하세요."
                        .into(),
                );
            }
            Action::Paste => {
                if let Some(source) = self.clipboard {
                    self.spec = self.copy_groups.apply(&source, &self.spec);
                    self.dirty = true;
                } else {
                    self.info("먼저 보정을 복사하세요.".into());
                }
            }
            Action::GlobalHistoryClose => {}
            Action::GlobalHistoryOpen => {
                if self.pending_edit().is_some() {
                    self.info("현재 보정을 먼저 저장한 뒤 사진 간 작업을 검토하세요.".into());
                    return;
                }
                self.global_history.shown = true;
                if self.request(library::Command::GlobalHistory) {
                    self.busy = true;
                }
            }
            Action::GlobalHistoryApply => {
                if self.pending_edit().is_some() {
                    self.fail("검토 후 미저장 보정이 생겼습니다. 먼저 저장하세요.".into());
                    return;
                }
                if self.global_history.shown
                    && self.request(library::Command::GlobalHistoryApply(
                        self.global_history.rows.clone(),
                    ))
                {
                    self.busy = true;
                }
            }
            Action::HistoryClose | Action::HistoryForget | Action::HistoryRestore => {}
            Action::HistoryOpen => {
                if !self.grid.shown
                    && self.presets.draft.is_none()
                    && self.presets.precision.is_none()
                    && let Some(photo) = &self.current
                {
                    self.history_review
                        .sync(&self.history, Some(&photo.id), self.spec);
                    self.history_review.shown = self.history_review.available();
                }
            }
            Action::Undo | Action::Redo => {
                if let Some(photo) = &self.current {
                    self.history.observe(&photo.id, self.spec, false);
                    let value = if matches!(action, Action::Undo) {
                        self.history.undo(&photo.id)
                    } else {
                        self.history.redo(&photo.id)
                    };
                    if let Some(spec) = value {
                        self.spec = spec;
                        self.dirty = true;
                    }
                }
            }
            Action::PasteBatch => self.begin_copy_batch_review(),
            Action::UndoBatch => {
                if !self.batch_undo.is_empty() {
                    self.batch_review.undoing = true;
                    self.batch_review.shown = self.batch_review.report.is_some();
                }
                self.save(AfterSave::UndoBatch);
                if !self.busy {
                    self.batch_review.undoing = false;
                }
            }
            Action::Fit => self.view = view::ViewState::default(),
            Action::Native => {
                self.view = view::ViewState {
                    native: true,
                    ..Default::default()
                }
            }
            Action::SnapshotCapture
            | Action::SnapshotToggle
            | Action::SnapshotRestore
            | Action::SnapshotInitialReview
            | Action::SnapshotRestoreReview
            | Action::SnapshotRestoreApply
            | Action::SnapshotPreview
            | Action::SnapshotRefresh
            | Action::SnapshotRestoreCancel
            | Action::SnapshotReview
            | Action::SnapshotClear => {}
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
            Action::Save => self.save(AfterSave::None),
            Action::Export => self.save(AfterSave::Export),
            Action::ExportBatch => self.save(AfterSave::ExportBatch),
            Action::ExportInvalidate => self.invalidate_export_plan(),
            Action::ExportFolder => {
                let mut dialog = rfd::FileDialog::new().set_title("출력 폴더 선택");
                if let Some(recent) = &self.recent_directory {
                    dialog = dialog.set_directory(recent);
                }
                if let Some(directory) = dialog.pick_folder() {
                    self.export_directory = Some(directory);
                    self.plan_export();
                }
            }
            Action::ExportPrevious => {
                if self.recent_directory.is_none() {
                    self.info("이전 출력 폴더가 없습니다. 한 번 내보낸 뒤 다시 쓰세요.".into());
                    self.handle(if self.grid.shown {
                        Action::ExportBatch
                    } else {
                        Action::Export
                    });
                } else {
                    self.save(AfterSave::ExportPrevious);
                }
            }
            Action::ExportPresetSave(name) => {
                if self.export_presets.len() < export::PRESET_LIMIT {
                    self.export_presets.retain(|p| p.name != name);
                    self.export_presets.push(export::ExportPreset {
                        name,
                        options: self.export_options.clone(),
                    });
                }
            }
            Action::ExportPresetDelete(index) => {
                if index < self.export_presets.len() {
                    self.export_presets.remove(index);
                }
            }
            Action::ExportRecent => {
                self.export_directory = self.recent_directory.clone();
                self.plan_export();
            }
            Action::ExportPreview => self.plan_export(),
            Action::ExportStart => self.start_export(),
            Action::ExportClose => {
                self.export_selection = None;
                self.export_directory = None;
                self.invalidate_export_plan();
            }
            Action::ExportCancel => {
                self.diagnostics.record("취소 요청", "출력 취소 요청");
                if let Some(w) = &self.worker {
                    w.cancel_export();
                }
            }
            Action::ExportRetry => {
                if !self.exporting {
                    self.request(library::Command::ReviewExportRetry(
                        self.export_failed.clone(),
                    ));
                }
            }
            Action::ExportRetryApply => {
                if !self.exporting {
                    let items = self
                        .export_retry
                        .as_ref()
                        .and_then(|result| result.as_ref().ok())
                        .map(|rows| export_queue::selected(rows))
                        .unwrap_or_default();
                    if !items.is_empty() && self.request(library::Command::Export(items)) {
                        self.exporting = true;
                        self.export_retry = None;
                        self.export_progress = "선택한 미완료 항목 재시도 중…".into();
                    }
                }
            }
        }
    }

    /// 화면 전용 클리핑 표시(J)가 켜져 있는가.
    fn clip_overlay(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| clip_overlay_on(&l.egui_ctx))
    }

    /// 편집·선별이 멈춘 뒤 이 시간이 지나면 저장한다. Ctrl+S 없이 카탈로그에 남는다.
    const AUTOSAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(800);

    /// 저장 안 된 변경이 같은 값으로 [`Self::AUTOSAVE_DELAY`]만큼 유지되면 저장을 시작한다.
    ///
    /// 드래그 중(포인터 누름)·다른 작업 중에는 기다린다. 값이 바뀌면 대기 시간을 새로 센다.
    /// 저장 경로는 Ctrl+S와 같아 이력·XMP 동기화 규칙이 그대로 적용된다.
    fn autosave_tick(&mut self, now: std::time::Instant) {
        let Some(save) = self.pending_edit() else {
            self.autosave = None;
            return;
        };
        let same = self
            .autosave
            .as_ref()
            .is_some_and(|(spec, selection, _)| *spec == save.spec && *selection == save.selection);
        if !same {
            self.autosave = Some((save.spec, save.selection, now));
            return;
        }
        let dragging = self
            .live
            .as_ref()
            .is_some_and(|l| l.egui_ctx.input(|i| i.pointer.any_down()));
        let due = self
            .autosave
            .as_ref()
            .is_some_and(|(_, _, since)| now.duration_since(*since) >= Self::AUTOSAVE_DELAY);
        if due && !dragging && !self.busy {
            self.autosave = None;
            self.save(AfterSave::None);
        }
    }

    /// 다음 자동 저장 확인 시각.
    fn autosave_deadline(&self) -> Option<std::time::Instant> {
        self.autosave
            .as_ref()
            .map(|(_, _, since)| *since + Self::AUTOSAVE_DELAY)
    }

    /// 가져오기 창의 선택대로 시작한다. 추가는 바로 등록하고, 복사·이동은 파일 작업 뒤 등록한다.
    fn start_import(&mut self) {
        let Some(options) = self.import_dialog.clone() else {
            return;
        };
        if options.mode == import_plan::Mode::Add {
            if self.request(library::Command::Import(options.source)) {
                self.import_dialog = None;
                self.grid.importing = true;
                self.grid.shown = true;
                self.grid.progress = "가져오기 준비 중…".into();
            }
            return;
        }
        let Some(live) = &self.live else {
            return;
        };
        let window = live.window.clone();
        let date_of: import_plan::DateOf = std::sync::Arc::new(|path: &std::path::Path| {
            library::capture_date(path).or_else(|| import_plan::modified_date(path))
        });
        self.import_job = Some(import_plan::Job::start(
            options,
            date_of,
            std::sync::Arc::new(move || window.request_redraw()),
        ));
        self.import_dialog = None;
        self.grid.importing = true;
        self.grid.shown = true;
        self.grid.progress = "파일 복사 준비 중…".into();
    }

    /// 복사·이동 진행을 표시하고, 끝나면 목적지를 등록한다.
    fn poll_import_job(&mut self) {
        let Some(job) = &self.import_job else {
            return;
        };
        let Some(report) = job.poll() else {
            self.grid.progress = format!(
                "파일 복사 중 {} / {}",
                job.progress.load(std::sync::atomic::Ordering::Relaxed) + 1,
                job.total
            );
            return;
        };
        let destination = job.destination.clone();
        self.import_job = None;
        let summary = format!(
            "복사 {}장 · 이동 {}장 · 중복 건너뜀 {}장{}",
            report.copied,
            report.moved,
            report.skipped,
            if report.failed.is_empty() {
                String::new()
            } else {
                format!(" · 실패 {}건: {}", report.failed.len(), report.failed[0])
            }
        );
        if report.cancelled {
            self.grid.importing = false;
            self.fail(format!("가져오기를 취소했습니다. {summary}"));
            return;
        }
        if report.failed.is_empty() {
            self.info(summary);
        } else {
            self.fail(summary);
        }
        if report.copied + report.skipped > 0 && self.request(library::Command::Import(destination))
        {
            self.grid.progress = "가져오기 준비 중…".into();
        } else {
            self.grid.importing = false;
        }
    }

    /// 렌즈 프로필(DNG 내장 보정 → lensfun)로 렌즈 값을 채운다(G8).
    fn lens_profile(&mut self) {
        let (Some(current), Some(photo)) = (self.current.clone(), self.photo.as_ref()) else {
            return;
        };
        let orientation = self.spec.oriented(photo.frame.metadata.orientation);
        let area = photo.frame.metadata.active_area;
        // lensfun 자료는 처음 쓸 때 한 번 읽어 둔다.
        if let Some(folder) = self.lensfun_folder.clone()
            && self.lensfun.as_ref().is_none_or(|(f, _)| *f != folder)
        {
            match lens_profiles::Database::load(&folder) {
                Ok(db) => self.lensfun = Some((folder, std::sync::Arc::new(db))),
                Err(error) => {
                    self.fail(error);
                    return;
                }
            }
        }
        let database = self.lensfun.as_ref().map(|(_, db)| db.clone());
        match lens_profiles::find(
            &current,
            database.as_deref(),
            orientation,
            (area.width, area.height),
        ) {
            Ok(found) => {
                self.spec.set_lens(found.lens);
                self.dirty = true;
                self.info(format!(
                    "렌즈 프로필 보정: {} · Ctrl+Z로 되돌립니다.",
                    found.source
                ));
            }
            Err(error) => self.fail(error),
        }
    }

    /// 안내 영상(촘촘한 층)의 직선으로 수평 각도와 원근 값을 정한다(G6). 자르기는 그대로다.
    fn upright(&mut self, mode: photo_core::upright::Mode) {
        let Some(photo) = self.photo.as_mut() else {
            return;
        };
        let guide = photo.guide();
        let layer = &guide.fine;
        let luma: Vec<f32> = layer
            .cells
            .iter()
            .map(|c| (c[0] + c[1] + c[2]) / 3.0)
            .collect();
        let orientation = self.spec.oriented(photo.frame.metadata.orientation);
        let segments: Vec<_> = photo_core::upright::detect(&luma, layer.width, layer.height)
            .into_iter()
            .map(|s| photo_core::upright::Segment {
                a: orientation.forward(s.a),
                b: orientation.forward(s.b),
            })
            .collect();
        let area = photo.frame.metadata.active_area;
        let size = orientation.output_size(area.width, area.height);
        match photo_core::upright::solve(&segments, size, &self.spec, mode) {
            Some(correction) => {
                correction.apply(&mut self.spec);
                self.dirty = true;
                self.info(format!(
                    "Upright: 각도 {:+.1}° · 수직 {:+.0} · 수평 {:+.0} (직선 {}개). Ctrl+Z로 되돌립니다.",
                    correction.angle,
                    correction.vertical * 100.0,
                    correction.horizontal * 100.0,
                    segments.len()
                ));
            }
            None => self.fail("Upright: 쓸 만한 직선을 찾지 못했습니다.".into()),
        }
    }

    /// 안내 영상으로 노출·밝은/어두운 영역·흰색/검정 계열을 정한다. 대비·색·구도는 그대로다.
    fn auto_tone(&mut self) {
        let Some(photo) = self.photo.as_mut() else {
            return;
        };
        let guide = photo.guide();
        let color = photo.frame.metadata.color;
        match photo_core::auto_tone::AutoTone::from_layer(&guide.fine, &color, self.spec.wb_gains())
        {
            Some(auto) => {
                auto.apply(&mut self.spec);
                self.dirty = true;
                self.info(
                    "자동 톤을 적용했습니다. 값은 슬라이더에서 고치거나 Ctrl+Z로 되돌립니다."
                        .into(),
                );
            }
            None => self.fail("자동 톤을 계산할 수 없습니다(유효한 밝기 표본 없음).".into()),
        }
    }

    /// 안내 영상의 카메라 RGB로 자동 WB(`pick` 없음) 또는 스포이트 WB를 맞춘다.
    ///
    /// 스포이트는 고른 점 주변(촘촘한 층 칸)의 평균을 쓴다. 한 픽셀 잡음에 흔들리지 않는다.
    /// 저장 범위(−1~1)를 넘는 조정은 잘리고 그 사실을 알린다.
    fn balance_white(&mut self, pick: Option<[f32; 2]>) {
        let Some(photo) = self.photo.as_mut() else {
            return;
        };
        let guide = photo.guide();
        let color = photo.frame.metadata.color;
        let sample = match pick {
            Some(p) => Some(guide.fine.sample(p)),
            None => photo_core::white_balance::gray_world(&guide.coarse),
        };
        match sample.and_then(|s| photo_core::white_balance::adjust_for_neutral(&color, s)) {
            Some([w, t]) => {
                let clamped = w.abs() > 1.0 || t.abs() > 1.0;
                self.spec.set_wb(w, t);
                self.dirty = true;
                self.info(if clamped {
                    "WB를 맞췄습니다. 조정 범위 끝에서 잘렸습니다.".into()
                } else if pick.is_some() {
                    "고른 곳이 회색이 되도록 WB를 맞췄습니다.".into()
                } else {
                    "자동 WB를 적용했습니다. Ctrl+Z로 되돌립니다.".into()
                });
            }
            None => {
                self.fail("이 곳으로는 WB를 맞출 수 없습니다(너무 어둡거나 색 자료 없음).".into())
            }
        }
    }

    /// 라이브러리 탐색 커서의 사진을 현상으로 연다. 이미 열린 사진이면 화면만 바꾼다.
    fn develop_focused(&mut self) {
        let focused = self
            .grid
            .keyboard
            .id
            .as_ref()
            .and_then(|id| self.grid.photos.iter().find(|p| &p.id == id))
            .map(|p| (p.id.clone(), p.path.clone()));
        match focused {
            Some((id, _))
                if self.photo.is_some() && self.current.as_ref().map(|p| &p.id) == Some(&id) =>
            {
                self.handle(Action::Develop)
            }
            Some((id, _)) => self.handle(Action::OpenPhoto(id)),
            None => self.handle(Action::Develop),
        }
    }

    /// 파일 선택 대화상자를 열고, 고르면 바로 연다.
    ///
    /// 경로를 손으로 입력하게만 두면 Windows에서 특히 불편하다 — 탐색기의
    /// "경로로 복사"가 따옴표를 붙여 주기 때문에 붙여넣기가 그대로는 실패한다.
    fn browse(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("사진 열기")
            .add_filter("RAW 파일", RAW_EXTENSIONS)
            .add_filter("JPEG·TIFF·HEIC", &raster::EXTENSIONS)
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

    /// 파일 대화상자로 목적지를 고른 뒤 제한된 작업 큐에 스냅숏을 전달한다.
    fn start_export(&mut self) {
        if self.exporting {
            return;
        }
        let Some(Ok(plan)) = self.export_plan.take() else {
            return;
        };
        if !plan.conflicts.is_empty() {
            self.export_plan = Some(Ok(plan));
            return;
        }
        if self.request(library::Command::Export(plan.items.clone())) {
            self.recent_directory = self.export_directory.clone();
            self.exporting = true;
            self.export_selection = None;
            self.export_directory = None;
            self.export_progress = "출력 준비 중…".into();
        } else {
            self.export_plan = Some(Ok(plan));
        }
    }

    /// 바뀐 설정으로 과거 경로/스냅숏을 실행하지 않도록 세대를 폐기한다.
    fn invalidate_export_plan(&mut self) {
        self.export_plan = None;
        self.export_plan_pending = false;
        self.export_plan_generation = self.export_plan_generation.wrapping_add(1);
    }

    /// 경로 확인은 파일 작업 스레드에서 수행하고 설정/사진을 스냅숏으로 고정한다.
    fn plan_export(&mut self) {
        self.invalidate_export_plan();
        let (Some(photos), Some(directory)) = (&self.export_selection, &self.export_directory)
        else {
            return;
        };
        if self.request(library::Command::PlanExport {
            generation: self.export_plan_generation,
            photos: photos.clone(),
            directory: directory.clone(),
            options: self.export_options.clone(),
        }) {
            self.export_plan_pending = true;
        }
    }

    /// 창 크기가 크게 바뀌었으면 표시 자원을 다시 만든다.
    ///
    /// 조금 끌 때마다 87MB를 다시 올리면 안 되고, 크게 바꿨을 때 흐린 그림을 계속
    /// 보여줘도 안 된다. 그래서 비율로 판단한다.
    fn rebuild_if_window_changed(&mut self) {
        let width = self.image_target_width();
        let spec = self.display_spec();
        let Some(photo) = &mut self.photo else { return };
        let requested = if self.view.native || self.view.zoom > 1.5 {
            self.live.as_ref().and_then(|live| {
                view::canvas(&live.egui_ctx).map(|canvas| {
                    render::visible_region(
                        &photo.frame,
                        &spec,
                        &self.view,
                        canvas,
                        live.egui_ctx.pixels_per_point(),
                    )
                })
            })
        } else {
            None
        };
        let built = photo.built_for_width as f32;
        let now = width as f32;
        if requested != photo.requested_viewport
            || now / built > REBUILD_RATIO
            || built / now > REBUILD_RATIO
        {
            photo.requested_viewport = requested;
            photo.built_for_width = width;
            self.dirty = true;
        }
    }

    /// RAW 판독 결과의 저장 명세를 먼저 확정하고 GPU 준비는 별도 요청으로 이어간다.
    fn accept_opened(&mut self, photo: photo_catalog::Photo, opened: Option<OpenPhoto>) {
        self.snapshot = Default::default();
        self.history_review = Default::default();
        self.source_navigation.clear();
        self.view = view::ViewState::default();
        self.busy = false;
        self.after_save = AfterSave::None;
        self.spec = photo.spec;
        self.history
            .restore(&photo.id, photo.spec, photo.history.as_ref());
        self.selection = photo.selection.clone();
        self.path_input = photo.path.to_string_lossy().into_owned();
        let history_warning = photo.history_warning.clone();
        let warning = photo.sync_state == "conflict";
        self.current = Some(photo);
        self.photo = opened;
        self.grid.shown = false;
        if let Some(state) = self.resume_state.take() {
            self.grid.shown = state.library;
            self.view = state.view();
        }
        self.dirty = true;
        if let Some(warning) = history_warning {
            self.fail(format!(
                "현재 편집은 복원했습니다. 이력은 격리했습니다: {warning}"
            ));
        } else if warning {
            self.fail(
                "XMP를 완전히 읽지 못했습니다. 원문을 보존하고 카탈로그 편집을 열었습니다.".into(),
            );
        } else {
            self.info("카탈로그 편집을 불러왔습니다.".into());
        }
    }

    /// 현재 사진의 제출 세대와 일치한 완성 출력을 설치하고 대기 중인 최신 편집을 이어간다.
    fn poll_preview(&mut self) {
        let Some(reply) = self
            .preview_worker
            .as_ref()
            .and_then(|worker| worker.poll())
        else {
            return;
        };
        if reply.generation != self.preview_generation {
            return;
        }
        self.preview_pending = false;
        let [upload, cache, working, previous, published] = reply.resources;
        self.diagnostics.resource(false, format!("preview_gpu upload_bytes={upload} detail_cache_bytes={cache} working_output_bytes={working} previous_display_bytes={previous} published_display_bytes={published} total_logical_bytes={}; publication observation; excludes uniforms/driver/surface", upload + cache + working + previous + published));
        match reply.result {
            Ok(mut photo) => {
                // 같은 사진의 완성 결과를 먼저 표시하고 그동안 들어온 최신 명세를 다음에 계산한다.
                self.dirty |= photo.rendered_spec != Some(self.display_spec());
                if let Some(previous) = &self.photo {
                    photo.histogram = previous.histogram.clone();
                }
                self.photo = Some(photo);
                self.preview_published_view = self.preview_requested_view.take();
                self.preview_present = Some((
                    reply.queued,
                    reply.queue_ms,
                    reply.work_ms,
                    reply.copy_ms,
                    reply.input,
                ));
                if self.grid.shown {
                    self.preview_present = None;
                }
            }
            Err(error) => {
                self.dirty |=
                    self.presets.draft.take().is_some() | self.suspend_precision_preview();
                self.fail(error);
            }
        }
    }

    /// 사용자가 요청한 경우에만 캐시를 버리고 최신 편집으로 미리보기를 다시 만든다.
    fn handle_preview_controls(&mut self) {
        let cancel_source = self
            .live
            .as_ref()
            .and_then(|live| {
                live.egui_ctx
                    .data_mut(|data| data.remove_temp::<bool>(egui::Id::new("source-cancel")))
            })
            .unwrap_or(false);
        let retry_source = self.live.as_ref().is_some_and(|live| {
            live.egui_ctx
                .data_mut(|data| data.remove_temp::<bool>(egui::Id::new("source-retry")))
                .unwrap_or(false)
        });
        if retry_source
            && !self.busy
            && let Some(path) = self.source_navigation.path.clone()
        {
            let photo = self.source_navigation.photo.clone();
            self.open_with(path, photo, self.image_target_width());
        }
        if cancel_source && self.source_can_navigate() {
            self.request(library::Command::CancelOpen);
        }
        let request = self.live.as_ref().and_then(|live| {
            live.egui_ctx
                .data_mut(|d| d.remove_temp::<bool>(egui::Id::new("preview-retry")))
        });
        if let Some(purge) = request {
            self.retry_preview(purge);
        }
    }

    /// 진행 중 작업을 중복 제출하지 않으며 표시 중인 완성 사진과 저장 명세는 보존한다.
    fn retry_preview(&mut self, purge: bool) {
        if self.busy
            || self.preview_pending
            || (self.preview_source.is_none() && self.photo.is_none())
        {
            return;
        }
        if purge {
            if let Some(worker) = &self.worker
                && let Err(error) = worker.request(library::Command::ClearSourceCache)
            {
                self.fail(error);
                return;
            }
            self.camera_analysis.clear();
            self.histogram_generation = self.histogram_generation.wrapping_add(1);
            self.histogram_pending = false;
            self.histogram_requested = None;
            self.histogram_error = None;
            self.preview_generation = self.preview_generation.wrapping_add(1);
            if let Some(worker) = &self.preview_worker {
                worker.invalidate(self.preview_generation);
            } else if let Some(photo) = &mut self.photo {
                photo.targets.clear_detail_cache();
                photo.rendered_spec = None;
            }
        }
        self.dirty = true;
        self.info("최신 보정으로 미리보기를 다시 준비합니다.".into());
    }

    /// 필요하면 현상한다.
    fn render_if_dirty(&mut self) {
        if !self.dirty {
            return;
        }
        if self.preview_worker.is_some() && self.preview_pending {
            self.metrics.record_preview_deferred();
            return;
        }
        let visible = self.display_spec();
        // 칠하는 중인 래스터 초안은 화면 미리보기에만 반영한다(저장·출력·썸네일은 무시).
        let mask_draft = self
            .current
            .as_ref()
            .and_then(|p| mask_editor::paint_draft(p.id.as_str()));
        if let Some(worker) = &self.preview_worker {
            let source = self.preview_source.clone().or_else(|| {
                self.photo
                    .as_ref()
                    .map(|p| (p.path.clone(), p.frame.clone()))
            });
            if let Some((path, frame)) = source {
                self.preview_generation = self.preview_generation.wrapping_add(1);
                self.metrics.record_preview_request(false);
                self.preview_requested_view = Some(self.view.clone());
                worker.submit(preview_worker::Request {
                    generation: self.preview_generation,
                    path,
                    frame,
                    spec: visible,
                    width: self.image_target_width(),
                    viewport: self.photo.as_ref().and_then(|p| p.requested_viewport),
                    retained_bytes: self
                        .photo
                        .as_ref()
                        .map_or(0, |p| p.targets.resident_byte_size()),
                    queued: std::time::Instant::now(),
                    input: self.pending_input,
                    mask_draft,
                    clip_overlay: self.clip_overlay(),
                });
                self.preview_pending = true;
                self.dirty = false;
            }
            return;
        }
        let (Some(ctx), Some(pipeline)) = (&self.ctx, &self.pipeline) else {
            return;
        };
        if let Some(photo) = self.photo.as_mut()
            && let Err(e) = {
                photo.mask_draft = mask_draft;
                photo.clip_overlay = self
                    .live
                    .as_ref()
                    .is_some_and(|l| clip_overlay_on(&l.egui_ctx));
                photo.render(ctx, pipeline, &visible)
            }
        {
            // 실패한 임시 후보를 저장하지 않고 다음 프레임에 확정 편집으로 복귀한다.
            self.dirty = self.presets.draft.take().is_some() | self.suspend_precision_preview();
            self.fail(e);
            return;
        }
        self.dirty = false;
    }

    /// 동시에 표본 작업 하나만 요청한다. 작업 도중 바뀐 명세는 완료 후 다시 요청한다.
    fn request_histogram(&mut self) {
        if self.grid.shown || self.busy {
            return;
        }
        let Some(photo) = self.photo.as_ref() else {
            return;
        };
        let visible = self.display_spec();
        if photo.rendered_spec != Some(visible) {
            return;
        }
        let key = (photo.path.clone(), visible);
        if self.histogram_requested.as_ref() == Some(&key) {
            return;
        }
        let generation = self.histogram_generation.wrapping_add(1);
        let command = library::Command::Histogram {
            generation,
            path: photo.path.clone(),
            frame: photo.frame.clone(),
            spec: visible,
        };
        if self
            .worker
            .as_ref()
            .is_some_and(|w| w.request(command).is_ok())
        {
            self.histogram_generation = generation;
            self.histogram_pending = true;
            self.histogram_error = None;
            self.histogram_requested = Some(key);
        }
    }

    /// 이미지와 UI를 화면에 올린다.
    fn present(&mut self, output: egui::FullOutput) -> bool {
        let Self {
            ctx,
            live,
            photo,
            view: image_view,
            preview_pending,
            preview_published_view,
            status,
            status_is_error,
            diagnostics,
            metrics,
            dirty,
            grid,
            ..
        } = self;
        let (Some(ctx), Some(live)) = (ctx.as_ref(), live.as_mut()) else {
            return false;
        };

        let paint_jobs = live
            .egui_ctx
            .tessellate(output.shapes, output.pixels_per_point);

        let acquire_started = std::time::Instant::now();
        let acquired = if live.first_present {
            photo_gpu::context::startup_step("첫 프레임 획득", || {
                live.surface.get_current_texture()
            })
        } else {
            live.surface.get_current_texture()
        };
        let acquire_ms = acquire_started.elapsed().as_secs_f64() * 1000.0;
        let frame = match acquired {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                live.surface.configure(ctx.device(), &live.config);
                live.window.request_redraw();
                return false;
            }
            Err(e) => {
                *status = format!("서피스 획득 실패: {e:?}");
                *status_is_error = true;
                diagnostics.record("표시 오류", status);
                return false;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // 이미지를 먼저 그린다. 패널 오른쪽 영역에 비율을 유지해 맞춘다.
        let ppp = live.egui_ctx.pixels_per_point();
        let canvas = view::canvas(&live.egui_ctx).unwrap_or(egui::Rect::NOTHING);
        let mut displayed = false;
        if let Some((photo, spec)) = photo
            .as_ref()
            .filter(|_| !grid.shown && canvas.is_positive())
            .and_then(|p| p.rendered_spec.as_ref().map(|spec| (p, spec)))
        {
            let orientation = spec.oriented(photo.orientation);
            let (ow, oh) = orientation.output_size(
                photo.frame.metadata.active_area.width,
                photo.frame.metadata.active_area.height,
            );
            let crop_rect = view::crop_image_rect(&live.egui_ctx);
            let display_spec = crop_rect.map(|_| view::crop_display_spec(spec));
            let spec = display_spec.as_ref().unwrap_or(spec);
            let dimensions = photo_core::geometry::Geometry::new(ow, oh, spec).output_size();
            let area = egui::Rect::from_min_max(canvas.min * ppp, canvas.max * ppp);
            let shown_view = if *preview_pending {
                preview_published_view.as_ref().unwrap_or(image_view)
            } else {
                image_view
            };
            let r = crop_rect
                .map(|r| egui::Rect::from_min_max(r.min * ppp, r.max * ppp))
                .unwrap_or_else(|| shown_view.rect(area, dimensions, ppp));
            let rect = (r.left(), r.top(), r.width(), r.height());
            let result = live.blit.draw_edited_with(
                ctx,
                &photo.targets,
                &view,
                (live.config.width, live.config.height),
                &photo.plan.placements(),
                ((photo.plan.out_width(), photo.plan.out_height()), rect),
                orientation,
                spec,
                (
                    (area.left() as u32).min(live.config.width - 1),
                    (area.top() as u32).min(live.config.height - 1),
                    (area.width() as u32).min(live.config.width.saturating_sub(area.left() as u32)),
                    (area.height() as u32)
                        .min(live.config.height.saturating_sub(area.top() as u32)),
                ),
                spot_tool::visualize(&live.egui_ctx),
            );
            displayed = result.is_ok();
            if let Err(error) = result {
                *status = format!("표시 실패: {error}");
                *status_is_error = true;
                diagnostics.record("표시 오류", status);
            }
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
        let submit_started = std::time::Instant::now();
        ctx.queue()
            .submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
        let submit_ms = submit_started.elapsed().as_secs_f64() * 1000.0;
        let present_started = std::time::Instant::now();
        if live.first_present {
            photo_gpu::context::startup_step("첫 프레임 present", || frame.present());
            live.first_present = false;
        } else {
            frame.present();
        }

        metrics.record_surface(
            *preview_pending || *dirty,
            [
                acquire_ms,
                submit_ms,
                present_started.elapsed().as_secs_f64() * 1000.0,
            ],
        );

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
        displayed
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

/// 저장 응답을 받은 뒤 진행할 화면 전환.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AfterSave {
    ReplayOutput(replay::Output),
    ReplayExport,
    Reproduction,
    UndoBatch,
    ExportBatch,
    /// 이전 설정·폴더로 바로 내보내기(Ctrl+Alt+Shift+E).
    ExportPrevious,
    None,
    Library,
    Close,
    Opening,
    Export,
    BundleBackup,
}

/// 사용자가 요청한 동작.
#[derive(Debug, Clone)]
enum Action {
    /// Lightroom 패널 숨김 키(Tab·Shift+Tab·F6~F8).
    Panels(lr_keys::Panels),
    /// 현상 화면의 선별 키. Shift면 판정 뒤 다음 사진으로 간다.
    Cull(lr_keys::Cull),
    /// 현상 화면 B: 현재 사진을 빠른 컬렉션에 넣거나 뺀다.
    QuickCollection,
    /// R: 자르기 도구. 라이브러리에서는 탐색 커서 사진을 현상으로 연 뒤 연다.
    CropTool,
    /// 라이브러리 D: 탐색 커서 사진을 현상으로 연다.
    DevelopFocused,
    /// 라이브러리 격자(G, false) 또는 한 장 보기(E, true). 현상에서 오면 현재 사진에 커서를 둔다.
    LibraryView(bool),
    /// 회색 세계 가정의 자동 WB.
    AutoWhiteBalance,
    /// 가져오기 창: 목적지 폴더 고르기.
    ImportDestination,
    /// 이력 패널의 단계로 이동.
    HistoryJump(usize),
    /// 직전 사진의 보정을 적용(Previous, Ctrl+Alt+V).
    PastePrevious,
    /// 왼쪽 패널(이력·스냅샷)의 요청.
    DevelopLeft(develop_left::Event),
    /// 현재 보정의 바뀐 그룹을 선택한 다른 사진에 맞춘다(Sync, 검토 뒤 적용).
    SyncSettings,
    /// Auto Sync 켜기/끄기(G5).
    ToggleAutoSync,
    /// 파일 이름 바꾸기(F2).
    RenamePhoto {
        id: photo_catalog::PhotoId,
        path: PathBuf,
        name: String,
    },
    /// 가져오기 창 닫기 또는 진행 중인 복사·이동 취소.
    ImportCancel,
    /// 가져오기 창의 선택대로 시작한다.
    ImportStart,
    /// 자동 톤(Ctrl+U). 결과는 슬라이더 값이라 고치거나 되돌릴 수 있다.
    AutoTone,
    /// 컬러/흑백 처리 전환(V).
    ToggleMonochrome,
    /// 화면 전용 클리핑 표시(J)가 바뀌었다. 저장 없이 화면만 다시 그린다.
    ClipOverlayChanged,
    /// 스포이트로 고른 원본 정규 좌표가 회색이 되게 WB를 맞춘다.
    PickWhiteBalance([f32; 2]),
    /// 라이브러리 소스 패널·선택 막대의 컬렉션 변경.
    Collection(library::CollectionChange),
    /// 소스 패널에서 고른 폴더를 다시 가져온다(새 파일만 새 가져오기가 된다).
    ImportFolder(PathBuf),
    /// 확인 창을 거친 카탈로그 제거(원본·XMP 파일은 남는다).
    RemovePhotos(Vec<photo_catalog::PhotoId>),
    /// 원본·사이드카를 휴지통으로 보내고 카탈로그에서 뺀다(G7).
    TrashPhotos(Vec<photo_catalog::PhotoId>),
    HistoryOpen,
    HistoryRestore,
    GlobalHistoryOpen,
    GlobalHistoryApply,
    GlobalHistoryClose,
    HistoryClose,
    HistoryForget,
    SnapshotCapture,
    SnapshotToggle,
    SnapshotRestore,
    SnapshotClear,
    SnapshotReview,
    SnapshotRestoreReview,
    SnapshotInitialReview,
    SnapshotRestoreApply,
    SnapshotRestoreCancel,
    SnapshotPreview,
    SnapshotRefresh,
    XmpScopeCheck {
        rebuild: bool,
    },
    BatchRelinkOpen,
    BatchRelinkInventory(batch_relink::Scope),
    BatchRelinkChooseRoot,
    BatchRelinkPreview {
        inventory: batch_relink::Inventory,
        mapping: batch_relink::Mapping,
    },
    BatchRelinkVerify(batch_relink::Review),
    BatchRelinkApply(batch_relink::Review),
    BatchRelinkCancel,
    BatchRelinkClose,
    BundleBackupOpen,
    BundleBackupConfirm(catalog_bundle::Selection),
    BundleRestoreOpen,
    BundleRestoreConfirm {
        source: PathBuf,
        selection: catalog_bundle::Selection,
    },
    BundleCancel,
    BundleClose,
    ReadUserPresets,
    TransferUserPresets(preset_transfer::Task),
    CancelUserTransfer,
    UserPreset(user_presets::Change),
    ReplayRead,
    ReplayExport,
    ReplayCancel,
    Presets,
    PresetPrecision,
    PresetPreview,
    PresetApply,
    PresetCancel,
    PresetBatch,
    BatchConfirm,
    BatchClose,
    BatchRecheck,
    BatchOpenResult,
    BatchHistoryOpen,
    BatchHistorySelect(usize),
    BatchHistoryOpenPhoto(String),
    BatchHistoryRecheck,
    BatchHistoryDelete,
    BatchHistoryClear,
    BatchHistoryClose,
    XmpRebuildOpen,
    XmpRebuildInventory(xmp_rebuild::Scope),
    XmpRebuildApply(xmp_rebuild::Review),
    XmpRebuildReviewConflicts(Vec<photo_catalog::PhotoId>),
    XmpRebuildCancel,
    XmpRebuildClose,
    IntegrityOpen,
    IntegrityInspect {
        scope: integrity::Scope,
        full: bool,
    },
    IntegritySave,
    IntegrityVerify(PathBuf),
    IntegrityCancel,
    IntegrityClose,
    /// 무결성 점검에서 보인 미사용 마스크 격자를 정리한다.
    IntegrityPruneMasks,
    IntegrityRestore,
    IntegrityRelink,
    IntegrityXmpReview,
    IntegrityXmpRebuild,
    BatchXmpOpen,
    BatchXmpInventory(batch_xmp::Scope),
    BatchXmpApply(batch_xmp::Review),
    BatchXmpCancel,
    BatchXmpClose,
    BatchUndo,
    Precision,
    PrecisionPreview,
    PrecisionApply,
    PrecisionClose,
    Reproduction,
    Support,
    SaveDiagnostics,
    SaveExplorationMetrics,
    ExportBatch,
    ExportStart,
    ExportFolder,
    ExportRecent,
    ExportPreview,
    ExportInvalidate,
    ExportClose,
    ExportCancel,
    ExportRetry,
    ExportRetryApply,
    Undo,
    Redo,
    Copy,
    Paste,
    PasteBatch,
    UndoBatch,
    Fit,
    Native,
    Backup,
    Restore,
    VerifySources,
    Relink(Box<photo_catalog::Photo>),
    ReviewXmp(photo_catalog::PhotoId),
    ResolveXmp(photo_catalog::XmpChoice),
    CloseReview,
    MatchCamera,
    ApplyCamera,
    CancelCamera,
    RetryHistogram,
    None,
    /// 파일 선택 대화상자를 연다.
    Browse,
    Open,
    Changed,
    Reset,
    Save,
    Sync,
    Search(photo_catalog::Filter),
    Select(Box<library::Save>),
    Library,
    Develop,
    Navigate(i32),
    Import,
    ResumeImport(PathBuf),
    CancelImport,
    Prepare,
    Page(u32),
    OpenPath(PathBuf),
    /// 카탈로그 사진을 ID로 연다(가상 사본 구분).
    OpenPhoto(photo_catalog::PhotoId),
    /// 현상 중인 사진(또는 라이브러리 커서 사진)의 가상 사본을 만든다(Ctrl+').
    VirtualCopy,
    /// 참조 보기 켜기/끄기(Shift+R).
    ReferenceView,
    /// 보정 전 비교: 거짓이면 좌우(Y), 참이면 분할(Shift+Y). 같은 키를 다시 누르면 끈다.
    BeforeAfter(bool),
    /// 이전 설정으로 내보내기(Ctrl+Alt+Shift+E).
    ExportPrevious,
    /// 현재 출력 설정을 이 이름의 프리셋으로 저장한다.
    ExportPresetSave(String),
    /// 출력 프리셋을 지운다.
    ExportPresetDelete(usize),
    /// 대상 조정 도구(TAT) 입력.
    Tat(TatInput),
    /// 범위 마스크 색을 사진에서 고른다(마스크 번호, 원본 정규 좌표).
    PickRangeColor(usize, [f32; 2]),
    /// 점 제거 점을 더한다(원본 정규 좌표).
    AddSpot([f32; 2]),
    /// 점 제거 도구 켜기/끄기(Q).
    SpotTool,
    /// 자동 Upright(G6): 직선을 찾아 수평·원근 값을 정한다.
    Upright(photo_core::upright::Mode),
    /// 렌즈 프로필 보정(G8).
    LensProfile,
    /// lensfun 자료 폴더 고르기(G8).
    ChooseLensfun,
    /// 90° 회전·뒤집기(Ctrl+[ / Ctrl+]). 현상 중이면 열린 사진, 라이브러리면 커서 사진.
    Rotate(photo_core::orientation::Orientation),
    /// 사진 정보를 저장한다.
    SetInfo(photo_catalog::PhotoId, Box<photo_catalog::Info>),
    /// 이 사진을 참조로 보인다(필름스트립 오른쪽 클릭).
    SetReference(photo_catalog::PhotoId),
    Export,
}

/// 첫 프레임부터 공통 키 상태를 준비한다. Context 조회는 data_mut 잠금 전에 끝낸다.
fn begin_keyboard_tools(ctx: &egui::Context, blocking_tools: bool) {
    workspace_keyboard::start_regions(ctx);
    command_palette::begin(ctx, blocking_tools || workspace_keyboard::help_open(ctx));
    workspace_keyboard::begin(ctx, blocking_tools || command_palette::is_open(ctx));
    let blocked =
        blocking_tools || command_palette::is_open(ctx) || workspace_keyboard::help_open(ctx);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("keyboard-tools-blocked"), blocked));
}

/// 기존 검토를 덮는 명령/도움말을 중첩해 열지 않는다. 작업 중 읽기 안내는 허용한다.
fn keyboard_tools_enabled(ctx: &egui::Context) -> bool {
    !ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::new("keyboard-tools-blocked"))
            .unwrap_or(false)
    })
}

/// 공통 탐색·고정 작업 도구·오른쪽 보정 패널을 구성한다. 저장/파일 작업은 Action으로 넘긴다.
#[allow(clippy::too_many_arguments)]
fn ui(
    ctx: &egui::Context,
    spec: &mut EditSpec,
    path_input: &mut String,
    photo: Option<&OpenPhoto>,
    status: &str,
    status_is_error: bool,
    hsl_band: &mut usize,
    busy: bool,
    developing: bool,
    selection: &mut photo_catalog::Selection,
    capture: Option<&photo_core::capture::CaptureMetadata>,
) -> Action {
    theme::install(ctx);
    view::clear_crop_frame(ctx);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-controls-visible"), false));
    if ctx
        .data_mut(|d| d.remove_temp::<bool>(egui::Id::new("layout-reset-request")))
        .unwrap_or(false)
    {
        workspace_ui::reset_layout(ctx);
    }
    let mut action = Action::None;
    let mut upright = None;
    let mut lens_request = None;
    let panel_id = egui::Id::new("develop-panel-visible");
    let mut panel_open = ctx.data(|d| d.get_temp::<bool>(panel_id).unwrap_or(true));
    let header_action = workspace_header::show(ctx, path_input, photo.is_some(), busy, developing);
    if !matches!(header_action, Action::None) {
        action = header_action;
    }
    workspace_ui::status_bar(ctx, status, status_is_error);
    if !developing {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), false));
        return action;
    }
    egui::TopBottomPanel::top("develop-toolbar")
        .frame(theme::toolbar_frame())
        .show_animated(ctx, lr_keys::toolbar_visible(ctx), |ui| {
            // 한 줄 도구 막대: 이력 · 보기 배율 · 전후 · 보정 메뉴 · 보기 · 파일명.
            // 저장은 자동이고(Ctrl+S도 동작), 자르기·마스크는 오른쪽 도구 줄과 R 키로 연다.
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!busy && photo.is_some(), |ui| {
                    for (label, help, next) in [
                        ("↶", "되돌리기 · Ctrl+Z", Action::Undo),
                        ("↷", "다시 실행 · Ctrl+Y", Action::Redo),
                    ] {
                        let key = if label == "↷" {
                            "redo-availability"
                        } else {
                            "undo-availability"
                        };
                        let state = ctx
                            .data(|d| d.get_temp::<history::Availability>(egui::Id::new(key)))
                            .unwrap_or_default();
                        let response = ui
                            .add_enabled_ui(state.reason.is_none(), |ui| {
                                theme::history_button(ui, label == "↷")
                            })
                            .inner
                            .on_disabled_hover_text(state.reason.unwrap_or(help));
                        if response.on_hover_text(help).clicked() {
                            action = next;
                        }
                    }
                    ui.separator();
                    for (label, help, next) in [
                        ("맞춤", "화면 맞춤", Action::Fit),
                        ("100%", "원본 픽셀 보기", Action::Native),
                    ] {
                        if ui.button(label).on_hover_text(help).clicked() {
                            action = next;
                        }
                    }
                    ui.separator();
                    if ui
                        .button("보정 전후")
                        .on_hover_text("비교 기준 막대 열기/닫기 · 보정 전 보기는 \\ · 좌우 Y")
                        .clicked()
                    {
                        ctx.data_mut(|d| {
                            d.insert_temp(egui::Id::new("snapshot-tools-open-request"), true)
                        });
                    }
                    ui.menu_button("보정", |ui| {
                        for (label, next) in [
                            ("보정 복사 · Ctrl+Shift+C", Action::Copy),
                            ("보정 붙여넣기 · Ctrl+Shift+V", Action::Paste),
                            ("이전 사진 보정 · Ctrl+Alt+V", Action::PastePrevious),
                            ("가상 사본 만들기 · Ctrl+'", Action::VirtualCopy),
                            (
                                "왼쪽으로 회전 · Ctrl+[",
                                Action::Rotate(photo_core::orientation::Orientation::ROTATE_CCW),
                            ),
                            (
                                "오른쪽으로 회전 · Ctrl+]",
                                Action::Rotate(photo_core::orientation::Orientation::ROTATE_CW),
                            ),
                            (
                                "좌우 뒤집기",
                                Action::Rotate(
                                    photo_core::orientation::Orientation::FLIP_HORIZONTAL,
                                ),
                            ),
                            (
                                "상하 뒤집기",
                                Action::Rotate(photo_core::orientation::Orientation::FLIP_VERTICAL),
                            ),
                            ("사전 설정…", Action::Presets),
                        ] {
                            if ui.button(label).clicked() {
                                action = next;
                                ui.close();
                            }
                        }
                        ui.separator();
                        ui.menu_button("고급", |ui| {
                            if ui
                                .button("정밀 값 · 재현 기록…")
                                .on_hover_text("수치 편집·카메라 곡선·재현 JSON")
                                .clicked()
                            {
                                action = Action::Precision;
                                ui.close();
                            }
                        });
                    });
                });
                ui.menu_button("보기", |ui| {
                    ui.toggle_value(&mut panel_open, "보정 패널 · F8");
                    workspace_ui::filmstrip_toggle(ui);
                });
                // 선별은 Lightroom 도구 막대처럼 오른쪽 끝에 두고, 파일명은 남은 폭에서 줄인다.
                // 선별 막대 폭은 지난 프레임에서 잰 값을 쓴다(왼쪽→오른쪽 순서를 지키려고).
                let width_id = egui::Id::new("develop-selection-bar-width");
                let bar_width = ctx.data(|d| d.get_temp::<f32>(width_id)).unwrap_or(300.0);
                if let Some(photo) = photo {
                    let room = (ui.available_width() - bar_width - 16.0).max(40.0);
                    ui.scope(|ui| {
                        ui.set_max_width(room);
                        ui.add(
                            egui::Label::new(
                                photo.path.file_name().unwrap_or_default().to_string_lossy(),
                            )
                            .truncate(),
                        )
                        .on_hover_text(photo.path.display().to_string());
                    });
                }
                ui.add_space((ui.available_width() - bar_width).max(0.0));
                let bar = ui.add_enabled_ui(!busy && photo.is_some(), |ui| {
                    if selection_bar(ui, selection) {
                        action = Action::Changed;
                    }
                });
                ctx.data_mut(|d| d.insert_temp(width_id, bar.response.rect.width()));
            });
        });
    ctx.data_mut(|d| d.insert_temp(panel_id, panel_open));
    if !panel_open
        || ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::new("preset-panel-open"))
                .unwrap_or(false)
        })
    {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), false));
        return action;
    }
    egui::SidePanel::right("develop-panel")
        // 최소 창(800)에서는 사진 폭 480을 먼저 지키고, 넓은 창에서만 기본 폭을 다 쓴다.
        .default_width((ctx.content_rect().width() - 480.0).clamp(280.0, theme::PANEL_WIDTH))
        .width_range(280.0..=workspace_ui::panel_max_width(ctx))
        .resizable(true)
        .frame(
            egui::Frame::new()
                .fill(theme::PANEL)
                .inner_margin(egui::Margin::same(12)),
        )
        .show(ctx, |ui| {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("develop-controls-scope"), true));
            // Lightroom 오른쪽 패널 순서: 히스토그램 → 도구 줄 → Basic → 곡선 → 색 → 디테일 → 렌즈(ADR-0136).
            let histogram = photo
                .filter(|p| p.rendered_spec == Some(*spec))
                .and_then(|p| p.histogram.as_ref())
                .filter(|(s, _)| s == spec)
                .map(|(_, histogram)| histogram);
            let (plot_response, plot) = histogram_ui(ui, histogram);
            let (edited, overlay) = histogram_interact(ui, &plot_response, plot, histogram, spec);
            if edited {
                action = Action::Changed;
            }
            if overlay {
                action = Action::ClipOverlayChanged;
            }
            let error = ui
                .ctx()
                .data(|data| data.get_temp::<Option<String>>(egui::Id::new("histogram-error")))
                .flatten();
            if histogram_status_ui(ui, error.as_deref(), plot_response.rect) {
                action = Action::RetryHistogram;
            }
            // 도구 줄 한 줄: 자르기·마스크 서랍과 사전 설정·도구 찾기.
            let mut category = 4;
            let mut tools = develop_tools::Filter::current(ctx);
            ui.horizontal(|ui| {
                // 네 도구를 같은 폭으로 나눠 한 줄의 크기를 맞춘다.
                ui.spacing_mut().item_spacing.x = 4.0;
                let gap = ui.spacing().item_spacing.x;
                let width = ((ui.available_width() - gap * 3.0) / 4.0).floor().max(40.0);
                category = workspace_ui::tool_strip(ui, !busy && photo.is_some(), width);
                if theme::tab_sized(ui, "사전 설정", false, !busy && photo.is_some(), width)
                    .on_hover_text("기본·사용자 사전 설정을 미리 보고 적용합니다.")
                    .clicked()
                {
                    action = Action::Presets;
                }
                let label = if tools.active() { "찾기 ●" } else { "찾기" };
                egui::containers::menu::MenuButton::from_button(
                    egui::Button::new(egui::RichText::new(label).color(if tools.active() {
                        theme::TEXT
                    } else {
                        theme::MUTED
                    }))
                    .frame(false)
                    .min_size(egui::vec2(width, theme::CONTROL_HEIGHT)),
                )
                .ui(ui, |ui| {
                    tools = develop_tools::search(ui);
                })
                .0
                .on_hover_text("보정 도구 찾기 · 변경 보정만 보기");
            });
            ui.separator();
            use develop_tools::Group;
            let bottom = ui.available_height() - 36.0;
            egui::ScrollArea::vertical()
                .id_salt("develop-controls")
                .max_height(bottom.max(80.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add_enabled_ui(!busy && photo.is_some(), |ui| {
                        let mut changed = false;
                        // 도구 서랍: 자르기·마스크는 Lightroom처럼 도구 줄 바로 아래에 연다.
                        if category == 3
                            && let Some(photo) = photo
                        {
                            let m = &photo.frame.metadata;
                            changed |= view::crop_ui(
                                ui,
                                spec,
                                spec.oriented(m.orientation)
                                    .output_size(m.active_area.width, m.active_area.height),
                            );
                            ui.separator();
                        }
                        if category == 5 {
                            changed |= mask_editor::controls(ui, spec, true);
                            ui.separator();
                        }
                        if tools.shows(Group::Basic, spec) || tools.shows(Group::Wb, spec) {
                            develop_tools::section(ui, "기본", true, |ui| {
                                changed |= basic_panel(
                                    ui,
                                    spec,
                                    &mut action,
                                    photo.map(|p| &p.frame.metadata.color),
                                );
                            });
                            ui.separator();
                        }
                        if tools.shows(Group::Color, spec) {
                            develop_tools::section(
                                ui,
                                "톤 곡선",
                                spec.extension().has_curve(),
                                |ui| {
                                    changed |= parametric_panel(ui, spec);
                                },
                            );
                            changed |= color_editor::ui(ui, spec);
                        }
                        if tools.shows(Group::Hsl, spec) {
                            develop_tools::section(ui, "색상 믹서 · HSL", false, |ui| {
                                changed |= hsl_panel(ui, spec, hsl_band);
                            });
                        }
                        if tools.shows(Group::Sharpen, spec) || tools.shows(Group::Denoise, spec) {
                            develop_tools::section(
                                ui,
                                "디테일",
                                !spec.denoise().is_identity() || !spec.sharpen().is_identity(),
                                |ui| {
                                    ui.label(egui::RichText::new("선명하게 하기").strong());
                                    changed |= sharpen_editor::ui(ui, spec);
                                    ui.separator();
                                    ui.label(egui::RichText::new("노이즈 감소").strong());
                                    changed |= denoise_editor::ui(ui, spec);
                                },
                            );
                        }
                        if tools.shows(Group::Lens, spec) {
                            develop_tools::section(
                                ui,
                                "렌즈 교정",
                                spec.lens() != Default::default(),
                                |ui| {
                                    changed |= lens_editor::ui(ui, spec, &mut lens_request);
                                },
                            );
                        }
                        if tools.shows(Group::Spots, spec) {
                            develop_tools::section(
                                ui,
                                "점 제거",
                                spot_tool::active(ui.ctx()),
                                |ui| {
                                    changed |= spot_tool::ui(ui, spec);
                                },
                            );
                        }
                        if tools.shows(Group::Transform, spec) {
                            develop_tools::section(
                                ui,
                                "변형",
                                spec.extension().has_transform(),
                                |ui| {
                                    changed |= transform_panel(ui, spec, &mut upright);
                                },
                            );
                        }
                        if tools.shows(Group::Effects, spec) {
                            develop_tools::section(ui, "효과", spec.basic().has_effects(), |ui| {
                                changed |= effects_panel(ui, spec);
                            });
                        }
                        if tools.shows(Group::Range, spec) {
                            develop_tools::section(ui, "톤 범위 · 고급", false, |ui| {
                                changed |= range_panel(ui, spec);
                            });
                        }
                        ui.collapsing("사진 정보", |ui| {
                            changed |= ui
                                .add(
                                    egui::TextEdit::singleline(&mut selection.label)
                                        .hint_text("라벨 (최대 256문자)")
                                        .char_limit(256),
                                )
                                .changed();
                            if let Some(p) = photo {
                                let m = &p.frame.metadata;
                                ui.label(format!("{} {}", m.make, m.model));
                                ui.label(capture_text(capture));
                                ui.weak(format!(
                                    "{} × {} · {:.1} MP",
                                    m.active_area.width,
                                    m.active_area.height,
                                    m.megapixels()
                                ));
                                ui.weak(format!(
                                    "현상 {:.1}ms · 표시 1/{}",
                                    p.last_render_ms,
                                    p.plan.scale()
                                ));
                            }
                            if ui.button("XMP 동기화 재시도").clicked() {
                                action = Action::Sync;
                            }
                        });
                        if changed {
                            action = Action::Changed;
                        }
                    });
                });
            // Lightroom처럼 패널 맨 아래에 초기화를 고정한다.
            ui.separator();
            ui.add_enabled_ui(!busy && photo.is_some(), |ui| {
                ui.horizontal(|ui| {
                    // 네 단추를 같은 폭으로 패널 너비에 맞춘다. 좁은 패널에서도 한 줄에 들게 여백을 줄인다.
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.spacing_mut().button_padding.x = 4.0;
                    let gap = ui.spacing().item_spacing.x;
                    let size = egui::vec2(
                        ((ui.available_width() - gap * 3.0) / 4.0).floor().max(40.0),
                        0.0,
                    );
                    if ui
                        .add(egui::Button::new("이전").min_size(size))
                        .on_hover_text("직전에 연 사진의 보정 적용 · Ctrl+Alt+V")
                        .clicked()
                    {
                        action = Action::PastePrevious;
                    }
                    let auto = ctx.data(|d| {
                        d.get_temp::<bool>(egui::Id::new("auto-sync-on"))
                            .unwrap_or(false)
                    });
                    let label = if auto {
                        egui::RichText::new("자동 켜짐")
                            .strong()
                            .color(egui::Color32::BLACK)
                    } else {
                        egui::RichText::new("자동")
                    };
                    let mut toggle = egui::Button::new(label).selected(auto).min_size(size);
                    if auto {
                        toggle = toggle.fill(egui::Color32::from_rgb(255, 196, 0));
                    }
                    if ui
                        .add(toggle)
                        .on_hover_text("자동 동기화: 켜져 있는 동안 바꾸는 값이 선택한 다른 사진에 바로 저장됩니다. 카탈로그 ▸ 마지막 일괄 적용 되돌리기로 켜기 전 값으로 되돌립니다")
                        .clicked()
                    {
                        action = Action::ToggleAutoSync;
                    }
                    if ui
                        .add(egui::Button::new("동기화…").min_size(size))
                        .on_hover_text(
                            "바뀐 보정을 선택한 다른 사진에 맞춤(적용 전 검토) · Ctrl+Shift+S",
                        )
                        .clicked()
                    {
                        action = Action::SyncSettings;
                    }
                    if ui
                        .add(egui::Button::new("초기화").min_size(size))
                        .on_hover_text("모든 보정을 기본값으로 되돌립니다 · Ctrl+Z로 취소")
                        .clicked()
                    {
                        action = Action::Reset;
                    }
                });
            });
        });
    if !ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::new("mask-controls-visible"))
            .unwrap_or(false)
    }) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), false));
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("develop-controls-scope"), false));
    if let Some(mode) = upright {
        action = Action::Upright(mode);
    }
    match lens_request {
        Some(lens_editor::Request::Profile) => action = Action::LensProfile,
        Some(lens_editor::Request::ChooseFolder) => action = Action::ChooseLensfun,
        None => {}
    }
    action
}

/// Lightroom Basic 패널: 프로필 · 화이트밸런스 · 톤. 이름과 표시 척도는 Lightroom을 따른다.
///
/// 저장 값은 기존 편집 명세 그대로다. 대비·밝은/어두운 영역·색온도/색조는 −100~+100으로 보인다.
fn basic_panel(
    ui: &mut egui::Ui,
    spec: &mut EditSpec,
    action: &mut Action,
    color: Option<&photo_core::raw_frame::ColorCalibration>,
) -> bool {
    use theme::Scale;
    let mut changed = false;
    // 처리(컬러/흑백)와 프로필을 한 줄에 둔다. 최소창에서도 WB·노출이 첫 화면에 남는다.
    ui.horizontal(|ui| {
        let mono = spec.basic().monochrome();
        for (label, value) in [("컬러", false), ("흑백", true)] {
            if ui
                .selectable_label(mono == value, label)
                .on_hover_text("처리: 컬러/흑백 · V · 흑백에서는 색상 믹서 광도가 흑백 혼합이 된다")
                .clicked()
                && mono != value
            {
                let mut basic = spec.basic();
                basic.set(
                    photo_core::basic::Slot::Monochrome,
                    if value { 1.0 } else { 0.0 },
                );
                spec.set_basic(basic);
                changed = true;
            }
        }
        ui.separator();
        let look = spec.camera_look().is_some();
        let pending = ui.ctx().data(|data| {
            data.get_temp::<bool>(egui::Id::new("camera-analysis-pending"))
                .unwrap_or(false)
        });
        egui::ComboBox::from_id_salt("develop-profile")
            .selected_text(if look {
                "카메라 색감"
            } else {
                "프로필: 기본"
            })
            .show_ui(ui, |ui| {
                if ui.selectable_label(!look, "기본(중립 RAW)").clicked() && look {
                    spec.set_camera_look(None);
                    changed = true;
                }
                if ui
                    .add_enabled(
                        !pending,
                        egui::Button::selectable(look, "카메라 색감 맞추기…"),
                    )
                    .on_hover_text("카메라 프리뷰를 참고한 선택적 근사를 만듭니다")
                    .clicked()
                {
                    *action = Action::MatchCamera;
                }
            });
    });
    changed |= white_balance_panel(ui, spec, action, color);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("톤").weak());
        if ui
            .small_button("자동")
            .on_hover_text("노출·밝은/어두운 영역·흰색/검정 계열 자동 · Ctrl+U")
            .clicked()
        {
            *action = Action::AutoTone;
        }
    });
    let mut exposure = spec.exposure_ev();
    if theme::scaled(
        ui,
        "노출",
        &mut exposure,
        -EXPOSURE_EV_MAX..=EXPOSURE_EV_MAX,
        0.0,
        Scale::Plain(2),
    ) {
        spec.set_exposure_ev(exposure);
        changed = true;
    }
    let mut contrast = spec.contrast();
    if theme::scaled(
        ui,
        "대비",
        &mut contrast,
        CONTRAST_MIN..=CONTRAST_MAX,
        photo_core::edit::CONTRAST_NEUTRAL,
        Scale::Contrast,
    ) {
        spec.set_contrast(contrast);
        changed = true;
    }
    let mut highlights = spec.highlights();
    if theme::scaled(
        ui,
        "밝은 영역",
        &mut highlights,
        -REGION_ADJUST_LIMIT..=REGION_ADJUST_LIMIT,
        0.0,
        Scale::Percent,
    ) {
        spec.set_highlights(highlights);
        changed = true;
    }
    let mut shadows = spec.shadows();
    if theme::scaled(
        ui,
        "어두운 영역",
        &mut shadows,
        -REGION_ADJUST_LIMIT..=REGION_ADJUST_LIMIT,
        0.0,
        Scale::Percent,
    ) {
        spec.set_shadows(shadows);
        changed = true;
    }
    use photo_core::basic::Slot;
    let mut basic = spec.basic();
    let before = basic;
    for slot in [Slot::Whites, Slot::Blacks] {
        let mut value = basic.get(slot);
        if theme::scaled(
            ui,
            slot.label(),
            &mut value,
            -1.0..=1.0,
            0.0,
            Scale::Percent,
        ) {
            basic.set(slot, value);
        }
    }
    ui.label(egui::RichText::new("외관").weak());
    for slot in [
        Slot::Texture,
        Slot::Clarity,
        Slot::Dehaze,
        Slot::Vibrance,
        Slot::Saturation,
    ] {
        let mut value = basic.get(slot);
        if theme::scaled(
            ui,
            slot.label(),
            &mut value,
            -1.0..=1.0,
            0.0,
            Scale::Percent,
        ) {
            basic.set(slot, value);
        }
    }
    if basic != before {
        spec.set_basic(basic);
        changed = true;
    }
    changed
}

/// WB: 사전 설정·스포이트(W)와 켈빈/색조 슬라이더. 켈빈을 못 구하는 파일은 상대 값(−100~+100)으로 보인다.
fn white_balance_panel(
    ui: &mut egui::Ui,
    spec: &mut EditSpec,
    action: &mut Action,
    color: Option<&photo_core::raw_frame::ColorCalibration>,
) -> bool {
    use photo_core::white_balance as wb;
    use theme::Scale;
    let [warmth, tint, ..] = spec.adjustments();
    let kelvin = color.and_then(|c| wb::kelvin_tint(c, [warmth, tint]).map(|k| (c, k)));
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("WB");
        let current = if warmth == 0.0 && tint == 0.0 {
            "촬영 설정"
        } else {
            "사용자 지정"
        };
        egui::ComboBox::from_id_salt("wb-preset")
            .selected_text(current)
            .width(110.0)
            .show_ui(ui, |ui| {
                for preset in wb::PRESETS {
                    let usable = preset.target.is_none() || kelvin.is_some();
                    if ui
                        .add_enabled(
                            usable,
                            egui::Button::selectable(current == preset.label, preset.label),
                        )
                        .clicked()
                    {
                        match (preset.label, preset.target, kelvin) {
                            ("자동", _, _) => *action = Action::AutoWhiteBalance,
                            (_, Some((k, t)), Some((c, _))) => {
                                if let Some([w, t]) = wb::adjust_for(c, k, t) {
                                    spec.set_wb(w, t);
                                    changed = true;
                                }
                            }
                            _ => {
                                spec.set_wb(0.0, 0.0);
                                changed = true;
                            }
                        }
                        ui.close();
                    }
                }
            });
        let picking = wb_picker_active(ui.ctx());
        if ui
            .add(egui::Button::selectable(picking, "스포이트"))
            .on_hover_text("사진에서 회색이어야 할 곳을 클릭 · W · Esc 취소")
            .clicked()
        {
            set_wb_picker(ui.ctx(), !picking);
        }
    });
    match kelvin {
        Some((c, (mut k, mut t))) => {
            let (shot_k, shot_t) = wb::kelvin_tint(c, [0.0, 0.0]).unwrap_or((k, t));
            let edited = theme::scaled(
                ui,
                "색온도",
                &mut k,
                wb::KELVIN_MIN..=wb::KELVIN_MAX,
                shot_k,
                Scale::Kelvin,
            ) | theme::scaled(
                ui,
                "색조",
                &mut t,
                -wb::TINT_LIMIT..=wb::TINT_LIMIT,
                shot_t,
                Scale::Plain(0),
            );
            if edited && let Some([w, tt]) = wb::adjust_for(c, k, t) {
                spec.set_wb(w, tt);
                changed = true;
            }
        }
        None => {
            let [mut warmth, mut tint, ..] = spec.adjustments();
            if theme::scaled(ui, "색온도", &mut warmth, -1.0..=1.0, 0.0, Scale::Percent)
                | theme::scaled(ui, "색조", &mut tint, -1.0..=1.0, 0.0, Scale::Percent)
            {
                spec.set_wb(warmth, tint);
                changed = true;
            }
        }
    }
    changed
}

/// 클리핑 표시(J)가 켜져 있는가. 화면 전용이다.
fn clip_overlay_on(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::new("clip-overlay"))
            .unwrap_or(false)
    })
}

/// 가져오기 창(Lightroom Import): 추가/복사/이동, 목적지, 촬영일 폴더, 이름 템플릿, 미리 보기.
fn import_window(ctx: &egui::Context, options: &mut import_plan::Options, busy: bool) -> Action {
    use import_plan::Mode;
    let mut action = Action::None;
    // 파일 목록은 원본이 바뀔 때만 다시 읽는다.
    let key = egui::Id::new("import-files");
    let files = ctx
        .data(|d| d.get_temp::<(std::path::PathBuf, std::sync::Arc<Vec<std::path::PathBuf>>)>(key))
        .filter(|(source, _)| source == &options.source)
        .map(|(_, files)| files)
        .unwrap_or_else(|| {
            let files =
                std::sync::Arc::new(import_plan::raw_files(&options.source).unwrap_or_default());
            ctx.data_mut(|d| d.insert_temp(key, (options.source.clone(), files.clone())));
            files
        });
    egui::Window::new("가져오기")
        .collapsible(false)
        .default_width(560.0)
        .show(ctx, |ui| {
            ui.label(format!("원본: {}", options.source.display()));
            ui.weak(format!("RAW {}장(하위 폴더 포함)", files.len()));
            ui.separator();
            ui.horizontal(|ui| {
                for (mode, label, hint) in [
                    (Mode::Add, "추가", "원본 위치 그대로 등록합니다"),
                    (
                        Mode::Copy,
                        "복사",
                        "목적지로 복사한 뒤 등록합니다. 원본은 그대로입니다",
                    ),
                    (
                        Mode::Move,
                        "이동",
                        "목적지로 복사·검증한 뒤 원본을 지우고 등록합니다",
                    ),
                ] {
                    ui.selectable_value(&mut options.mode, mode, label)
                        .on_hover_text(hint);
                }
            });
            if options.mode != Mode::Add {
                ui.horizontal(|ui| {
                    if ui.button("목적지 폴더…").clicked() {
                        action = Action::ImportDestination;
                    }
                    match &options.destination {
                        Some(path) => {
                            ui.label(path.display().to_string());
                        }
                        None => {
                            ui.colored_label(theme::ERROR, "목적지를 고르세요");
                        }
                    }
                });
                ui.checkbox(
                    &mut options.by_date,
                    "촬영일 폴더로 나누기 (YYYY/YYYY-MM-DD)",
                );
                ui.horizontal(|ui| {
                    ui.label("파일 이름");
                    ui.add(
                        egui::TextEdit::singleline(&mut options.rename)
                            .hint_text("비우면 원본 이름 · {name} {date} {seq}")
                            .desired_width(260.0),
                    );
                });
                // 미리 보기: 파일 시각 기준(실제 실행은 촬영일)으로 앞 세 장과 중복 수.
                match import_plan::plan(options, &files, import_plan::modified_date) {
                    Ok(items) => {
                        for item in items.iter().take(3) {
                            ui.weak(format!(
                                "{} → {}",
                                item.source
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy(),
                                item.destination.display()
                            ));
                        }
                        let duplicates = items.iter().filter(|i| i.duplicate).count();
                        if duplicates > 0 {
                            ui.weak(format!("목적지에 이미 있는 {duplicates}장은 건너뜁니다."));
                        }
                    }
                    Err(error) => {
                        ui.colored_label(theme::ERROR, error);
                    }
                }
                if options.mode == Mode::Move {
                    ui.colored_label(
                        theme::ERROR,
                        "이동은 복사본을 SHA-256으로 확인한 뒤 원본을 지웁니다.",
                    );
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let ready = !files.is_empty()
                    && (options.mode == Mode::Add
                        || import_plan::plan(options, &files, |_| None).is_ok());
                if theme::primary(ui, &format!("{}장 가져오기", files.len()), ready && !busy)
                    .clicked()
                {
                    action = Action::ImportStart;
                }
                if ui.button("취소").clicked() {
                    action = Action::ImportCancel;
                }
            });
        });
    action
}

/// WB 스포이트가 켜져 있는가.
fn wb_picker_active(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::new("wb-picker"))
            .unwrap_or(false)
    })
}

/// 켜진 대상 조정 도구(TAT). 색상 믹서·톤 곡선 패널의 ◎ 단추로 켜고 Esc로 끈다.
fn tat_target(ctx: &egui::Context) -> Option<photo_core::tat::Target> {
    ctx.data(|d| d.get_temp::<Option<photo_core::tat::Target>>(egui::Id::new("tat-target")))
        .flatten()
}

/// 대상 조정 도구를 켜거나 끈다.
fn set_tat_target(ctx: &egui::Context, target: Option<photo_core::tat::Target>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("tat-target"), target));
}

/// TAT 켜고 끄기 단추. 같은 대상을 다시 누르면 끈다.
fn tat_button(ui: &mut egui::Ui, target: photo_core::tat::Target, label: &str) {
    let on = tat_target(ui.ctx()) == Some(target);
    if ui
        .selectable_label(on, label)
        .on_hover_text("사진 위를 누른 채 위·아래로 끌어 그 색(또는 밝기)을 조절 · Esc 끄기")
        .clicked()
    {
        set_tat_target(ui.ctx(), (!on).then_some(target));
    }
}

/// TAT 사진 입력: 누르면 시작점(원본 정규 좌표), 끄는 동안 위로 끈 거리(−1~1), 떼면 끝.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TatInput {
    Start(photo_core::tat::Target, [f32; 2]),
    Drag(f32),
    End,
}

/// TAT가 켜진 동안 사진 위 끌기를 읽는다. 200px 끌면 슬라이더 끝까지 간다.
fn tat_input(
    ctx: &egui::Context,
    view: &view::ViewState,
    spec: &EditSpec,
    photo: &OpenPhoto,
) -> Option<TatInput> {
    let target = tat_target(ctx)?;
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        set_tat_target(ctx, None);
        return Some(TatInput::End);
    }
    let area = view::canvas(ctx)?;
    ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
    let (pressed, down, released, pos, origin) = ctx.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer.interact_pos(),
            i.pointer.press_origin(),
        )
    });
    if released {
        return Some(TatInput::End);
    }
    if down && !pressed {
        let (Some(pos), Some(origin)) = (pos, origin) else {
            return None;
        };
        return Some(TatInput::Drag(
            ((origin.y - pos.y) / 200.0).clamp(-1.0, 1.0),
        ));
    }
    if !pressed {
        return None;
    }
    let pos = pos?;
    let m = &photo.frame.metadata;
    let size = (m.active_area.width, m.active_area.height);
    let oriented = spec.oriented(m.orientation).output_size(size.0, size.1);
    let dims = photo_core::geometry::Geometry::new(oriented.0, oriented.1, spec).output_size();
    let ppp = ctx.pixels_per_point();
    let r = view.rect(
        egui::Rect::from_min_max(area.min * ppp, area.max * ppp),
        dims,
        ppp,
    );
    let rect = egui::Rect::from_min_max(r.min / ppp, r.max / ppp);
    if !rect.contains(pos) {
        return None;
    }
    let q = [
        (pos.x - rect.left()) / rect.width(),
        (pos.y - rect.top()) / rect.height(),
    ];
    mask_editor::source_point(q, size, spec.oriented(m.orientation), spec)
        .map(|p| TatInput::Start(target, p))
}

/// WB 스포이트를 켜거나 끈다.
fn set_wb_picker(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("wb-picker"), on));
}

/// 스포이트가 켜진 동안 사진 클릭을 원본 정규 좌표로 바꾼다. Esc는 스포이트를 끈다.
fn wb_pick(
    ctx: &egui::Context,
    view: &view::ViewState,
    spec: &EditSpec,
    photo: &OpenPhoto,
) -> Option<[f32; 2]> {
    if !wb_picker_active(ctx) {
        return None;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        set_wb_picker(ctx, false);
        return None;
    }
    let picked = click_point(ctx, view, spec, photo);
    if picked.is_some() {
        set_wb_picker(ctx, false);
    }
    picked
}

/// 범위 마스크 색 스포이트가 켜진 동안 사진 클릭을 (마스크 번호, 원본 정규 좌표)로 바꾼다.
fn range_pick(
    ctx: &egui::Context,
    view: &view::ViewState,
    spec: &EditSpec,
    photo: &OpenPhoto,
) -> Option<(usize, [f32; 2])> {
    let mask = ctx.data(|d| d.get_temp::<Option<usize>>(egui::Id::new("range-pick")))??;
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        ctx.data_mut(|d| d.insert_temp::<Option<usize>>(egui::Id::new("range-pick"), None));
        return None;
    }
    let picked = click_point(ctx, view, spec, photo)?;
    ctx.data_mut(|d| d.insert_temp::<Option<usize>>(egui::Id::new("range-pick"), None));
    Some((mask, picked))
}

/// 화면에 그려진 사진 사각형(논리 좌표).
fn image_screen_rect(
    ctx: &egui::Context,
    view: &view::ViewState,
    spec: &EditSpec,
    photo: &OpenPhoto,
) -> Option<egui::Rect> {
    let area = view::canvas(ctx)?;
    let m = &photo.frame.metadata;
    let size = (m.active_area.width, m.active_area.height);
    let oriented = spec.oriented(m.orientation).output_size(size.0, size.1);
    let dims = photo_core::geometry::Geometry::new(oriented.0, oriented.1, spec).output_size();
    let ppp = ctx.pixels_per_point();
    let r = view.rect(
        egui::Rect::from_min_max(area.min * ppp, area.max * ppp),
        dims,
        ppp,
    );
    Some(egui::Rect::from_min_max(r.min / ppp, r.max / ppp))
}

/// 점 제거 도구가 켜진 동안 점을 사진 위에 그린다(렌즈 보정 좌표는 무시한 근사).
fn spot_overlay(ctx: &egui::Context, view: &view::ViewState, spec: &EditSpec, photo: &OpenPhoto) {
    let Some(area) = view::canvas(ctx) else {
        return;
    };
    let m = &photo.frame.metadata;
    let size = (m.active_area.width, m.active_area.height);
    let orientation = spec.oriented(m.orientation);
    let oriented = orientation.output_size(size.0, size.1);
    let geometry = photo_core::geometry::Geometry::new(oriented.0, oriented.1, spec);
    let ppp = ctx.pixels_per_point();
    let r = view.rect(
        egui::Rect::from_min_max(area.min * ppp, area.max * ppp),
        geometry.output_size(),
        ppp,
    );
    let rect = egui::Rect::from_min_max(r.min / ppp, r.max / ppp);
    // 반지름은 활성 영역 짧은 변 대비이므로 화면에서는 표시 사각형의 같은 비율로 근사한다.
    let short = size.0.min(size.1) as f32;
    let scale = rect.width() / geometry.output_size().0.max(1) as f32;
    spot_tool::overlay(ctx, spec, short * scale, |uv| {
        let q = geometry.forward(orientation.forward(uv));
        Some(egui::pos2(
            rect.left() + q[0] * rect.width(),
            rect.top() + q[1] * rect.height(),
        ))
    });
}

/// 사진 위 클릭 한 번을 원본 정규 좌표로 바꾼다(스포이트 공통).
fn click_point(
    ctx: &egui::Context,
    view: &view::ViewState,
    spec: &EditSpec,
    photo: &OpenPhoto,
) -> Option<[f32; 2]> {
    let area = view::canvas(ctx)?;
    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
    let pos = ctx.input(|i| {
        i.pointer
            .primary_clicked()
            .then(|| i.pointer.interact_pos())
            .flatten()
    })?;
    let m = &photo.frame.metadata;
    let size = (m.active_area.width, m.active_area.height);
    let oriented = spec.oriented(m.orientation).output_size(size.0, size.1);
    let dims = photo_core::geometry::Geometry::new(oriented.0, oriented.1, spec).output_size();
    let ppp = ctx.pixels_per_point();
    let r = view.rect(
        egui::Rect::from_min_max(area.min * ppp, area.max * ppp),
        dims,
        ppp,
    );
    let rect = egui::Rect::from_min_max(r.min / ppp, r.max / ppp);
    if !rect.contains(pos) {
        return None;
    }
    let q = [
        (pos.x - rect.left()) / rect.width(),
        (pos.y - rect.top()) / rect.height(),
    ];
    mask_editor::source_point(q, size, spec.oriented(m.orientation), spec)
}

/// 색상 밴드 선택과 색조·채도·광도 세 슬라이더.
fn hsl_panel(ui: &mut egui::Ui, spec: &mut EditSpec, hsl_band: &mut usize) -> bool {
    ui.horizontal_wrapped(|ui| {
        for (i, name) in HSL_BAND_ORDER {
            let label = if hsl_values(spec, i).iter().any(|v| *v != 0.0) {
                format!("• {name}")
            } else {
                name.to_string()
            };
            ui.selectable_value(hsl_band, i, label);
        }
    });
    ui.horizontal(|ui| {
        ui.weak("◎ 대상 조정");
        use photo_core::tat::Target;
        for (target, label) in [
            (Target::Hue, "색조"),
            (Target::Saturation, "채도"),
            (Target::Luminance, "광도"),
        ] {
            tat_button(ui, target, label);
        }
    });
    let band = (*hsl_band).min(7);
    let [mut hue, mut sat, mut lum] = hsl_values(spec, band);
    let edited = theme::adjustment(ui, "색조", &mut hue, -HSL_HUE_LIMIT..=HSL_HUE_LIMIT, 0.0)
        | theme::adjustment(ui, "채도", &mut sat, -HSL_GAIN_LIMIT..=HSL_GAIN_LIMIT, 0.0)
        | theme::adjustment(ui, "광도", &mut lum, -HSL_GAIN_LIMIT..=HSL_GAIN_LIMIT, 0.0);
    if edited {
        set_hsl_values(spec, band, [hue, sat, lum]);
    }
    edited
}

/// Lightroom 파라메트릭 톤 곡선: 네 구간과 세 분할점. 위에 곡선 모양을 그린다.
fn parametric_panel(ui: &mut egui::Ui, spec: &mut EditSpec) -> bool {
    use photo_core::extension::{SPLIT_RANGE, Slot};
    let mut ext = spec.extension();
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().min(260.0), 110.0),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, theme::CARD);
    let [a, b, c] = ext.splits();
    for split in [a, b, c] {
        let x = rect.left() + rect.width() * split;
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(1.0_f32, theme::BORDER),
        );
    }
    let points: Vec<egui::Pos2> = (0..=64)
        .map(|i| {
            let x = i as f32 / 64.0;
            let y = photo_core::extension::parametric(x, &ext);
            egui::pos2(
                rect.left() + rect.width() * x,
                rect.bottom() - rect.height() * y,
            )
        })
        .collect();
    tat_button(ui, photo_core::tat::Target::Curve, "◎ 대상 조정");
    painter.add(egui::Shape::line(
        points,
        egui::Stroke::new(1.5_f32, theme::TEXT),
    ));
    let mut changed = false;
    for slot in [
        Slot::CurveHighlights,
        Slot::CurveLights,
        Slot::CurveDarks,
        Slot::CurveShadows,
    ] {
        let mut value = ext.get(slot);
        let label = slot.label().trim_start_matches("곡선 ");
        if theme::scaled(
            ui,
            label,
            &mut value,
            -1.0..=1.0,
            0.0,
            theme::Scale::Percent,
        ) {
            ext.set(slot, value);
            changed = true;
        }
    }
    ui.weak("분할점");
    for (slot, base) in [
        (Slot::SplitShadows, 0.25),
        (Slot::SplitMidtones, 0.5),
        (Slot::SplitHighlights, 0.75),
    ] {
        let mut value = base + ext.get(slot);
        if theme::scaled(
            ui,
            slot.label(),
            &mut value,
            base - SPLIT_RANGE..=base + SPLIT_RANGE,
            base,
            theme::Scale::Percent,
        ) {
            ext.set(slot, value - base);
            changed = true;
        }
    }
    if changed {
        spec.set_extension(ext);
    }
    changed
}

/// Lightroom Transform(Upright 수동): 수직·수평 원근, 가로세로비, 배율. 원본 밖은 검정이다.
fn transform_panel(
    ui: &mut egui::Ui,
    spec: &mut EditSpec,
    upright: &mut Option<photo_core::upright::Mode>,
) -> bool {
    use photo_core::extension::Slot;
    use photo_core::upright::Mode;
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label("Upright").on_hover_text(
            "사진의 직선을 찾아 수평과 원근을 자동으로 맞춥니다. 자르기는 그대로입니다",
        );
        for (mode, label, tip) in [
            (Mode::Auto, "자동", "균형 있게 수평·원근을 맞춥니다"),
            (Mode::Level, "수평", "기울기만 바로잡습니다"),
            (
                Mode::Vertical,
                "수직",
                "기울기와 세로선 수렴을 바로잡습니다",
            ),
            (
                Mode::Full,
                "전체",
                "기울기와 세로·가로 원근을 모두 바로잡습니다",
            ),
        ] {
            if ui.button(label).on_hover_text(tip).clicked() {
                *upright = Some(mode);
            }
        }
        if ui
            .button("끄기")
            .on_hover_text("수평 각도와 수직·수평 원근을 0으로 되돌립니다")
            .clicked()
        {
            photo_core::upright::Correction {
                angle: 0.0,
                vertical: 0.0,
                horizontal: 0.0,
            }
            .apply(spec);
            changed = true;
        }
    });
    let mut ext = spec.extension();
    theme::help(
        ui,
        "세로선이 위로 모이면 수직을 올린다 · 원본 밖은 검정이다",
    );
    for slot in [
        Slot::TransformVertical,
        Slot::TransformHorizontal,
        Slot::TransformAspect,
        Slot::TransformScale,
    ] {
        let mut value = ext.get(slot);
        if theme::scaled(
            ui,
            slot.label(),
            &mut value,
            -1.0..=1.0,
            0.0,
            theme::Scale::Percent,
        ) {
            ext.set(slot, value);
            changed = true;
        }
    }
    if changed {
        spec.set_extension(ext);
    }
    changed
}

/// 자르기 후 비네팅·그레인(Lightroom Effects). 양이 0이면 나머지 값은 결과에 영향이 없다.
fn effects_panel(ui: &mut egui::Ui, spec: &mut EditSpec) -> bool {
    use photo_core::basic::Effect;
    let mut basic = spec.basic();
    let mut changed = false;
    for (title, effects) in [
        (
            "자르기 후 비네팅",
            &[
                Effect::VignetteAmount,
                Effect::VignetteMidpoint,
                Effect::VignetteRoundness,
                Effect::VignetteFeather,
            ][..],
        ),
        (
            "그레인",
            &[
                Effect::GrainAmount,
                Effect::GrainSize,
                Effect::GrainRoughness,
            ][..],
        ),
    ] {
        ui.label(egui::RichText::new(title).weak());
        for effect in effects {
            let (default, low, high) = effect.range();
            let mut value = basic.effect(*effect);
            if theme::scaled(
                ui,
                effect.label(),
                &mut value,
                low..=high,
                default,
                theme::Scale::Percent,
            ) {
                basic.set_effect(*effect, value);
                changed = true;
            }
        }
    }
    if changed {
        spec.set_basic(basic);
    }
    changed
}

/// 레벨 방식 블랙/화이트 포인트와 하이라이트 여유. Lightroom에는 없는 고급 조절이다.
fn range_panel(ui: &mut egui::Ui, spec: &mut EditSpec) -> bool {
    let mut changed = false;
    let mut headroom = spec.highlight_headroom();
    if theme::adjustment(
        ui,
        "하이라이트 여유",
        &mut headroom,
        HEADROOM_NEUTRAL..=HEADROOM_MAX,
        HEADROOM_NEUTRAL,
    ) {
        spec.set_highlight_headroom(headroom);
        changed = true;
    }
    theme::help(
        ui,
        "하이라이트 여유 1.0은 끔. 올리면 화이트를 넘는 밝은 영역의 계조를 담습니다.",
    );
    let mut black = spec.black_point();
    if theme::adjustment(ui, "블랙 포인트", &mut black, 0.0..=BLACK_POINT_MAX, 0.0) {
        spec.set_black_point(black);
        changed = true;
    }
    let mut white = spec.white_point();
    if theme::adjustment(
        ui,
        "화이트 포인트",
        &mut white,
        WHITE_POINT_MIN..=WHITE_POINT_MAX,
        1.0,
    ) {
        spec.set_white_point(white);
        changed = true;
    }
    changed
}

/// 한 줄 선별 막대: 별 다섯 칸 · 채택/거부 깃발 · 색 라벨. 파일 접근 없이 변경 여부만 반환한다.
///
/// 같은 별·깃발을 다시 누르면 해제한다(Lightroom과 같다). 현상 도구 막대와 한 장 보기가 함께 쓴다.
pub(crate) fn selection_bar(ui: &mut egui::Ui, selection: &mut photo_catalog::Selection) -> bool {
    let before = selection.clone();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for star in 1..=5u8 {
            let lit = star <= selection.rating;
            // 빈 별도 같은 모양을 흐리게 그려 다섯 칸의 폭과 위치가 값에 따라 바뀌지 않게 한다.
            let text = egui::RichText::new("★").size(17.0).color(if lit {
                theme::TEXT
            } else {
                theme::BORDER.gamma_multiply(1.6)
            });
            if ui
                .add(
                    egui::Button::new(text)
                        .frame(false)
                        .min_size(egui::vec2(20.0, 0.0)),
                )
                .on_hover_text(format!("별점 {star} · {star} 키 · 다시 누르면 해제"))
                .clicked()
            {
                selection.rating = if selection.rating == star { 0 } else { star };
            }
        }
        ui.add_space(8.0);
        let pick = selection.flag == 1;
        let text = egui::RichText::new("⚑").size(16.0).color(if pick {
            theme::TEXT
        } else {
            theme::MUTED
        });
        if ui
            .add(
                egui::Button::new(text)
                    .selected(pick)
                    .frame(pick)
                    .min_size(egui::vec2(26.0, 0.0)),
            )
            .on_hover_text("채택 · P · 다시 누르면 미지정 (U)")
            .clicked()
        {
            selection.flag = if pick { 0 } else { 1 };
        }
        let reject = selection.flag == -1;
        if badges::cross_button(
            ui,
            egui::vec2(26.0, 22.0),
            if reject { theme::ERROR } else { theme::MUTED },
            ui.is_enabled(),
            "거부",
        )
        .on_hover_text("거부 · X · 다시 누르면 미지정 (U)")
        .clicked()
        {
            selection.flag = if reject { 0 } else { -1 };
        }
        ui.add_space(8.0);
        color_label_ui(ui, &mut selection.label);
    });
    *selection != before
}

/// 색 라벨 다섯 칸. 누르면 그 색, 같은 색을 다시 누르면 해제한다(6~9 키와 같다).
fn color_label_ui(ui: &mut egui::Ui, label: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        for (name, korean, color, key) in badges::COLOR_LABELS {
            let on = label.eq_ignore_ascii_case(name);
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
            ui.painter()
                .rect_filled(rect.shrink(if on { 1.0 } else { 3.0 }), 3.0, color);
            if on {
                ui.painter().rect_stroke(
                    rect,
                    3.0,
                    egui::Stroke::new(1.5_f32, theme::TEXT),
                    egui::StrokeKind::Inside,
                );
            }
            let hint = match key {
                Some(k) => format!("색 라벨 {korean} · {k}"),
                None => format!("색 라벨 {korean}"),
            };
            if response.on_hover_text(hint).clicked() {
                *label = if on { String::new() } else { name.to_owned() };
                changed = true;
            }
        }
    });
    changed
}

/// 미수집·미보고·오류와 시간대 미상을 구별하는 공통 촬영정보 표시다.
fn capture_text(capture: Option<&photo_core::capture::CaptureMetadata>) -> String {
    let Some(capture) = capture else {
        return "촬영정보 미수집 · 폴더 재가져오기로 수집".into();
    };
    let time = capture
        .time
        .local
        .as_deref()
        .unwrap_or("촬영시각 미보고/오류");
    let offset = if capture.time.offset_minutes.is_some() {
        capture
            .time
            .offset_original
            .as_deref()
            .unwrap_or("시간대 미상")
    } else {
        "시간대 미상"
    };
    let mut text = format!("{time} ({offset})");
    for (label, value, unit) in [
        ("ISO", capture.iso, ""),
        ("셔터", capture.exposure_seconds, "초"),
        ("조리개 f/", capture.aperture, ""),
        ("초점거리", capture.focal_length_mm, "mm"),
    ] {
        text.push_str(&match value {
            Some(value) => format!("\n{label} {value}{unit}"),
            None => format!("\n{label} 미보고"),
        });
    }
    text.push_str(&format!(
        "\n렌즈 {}",
        capture.lens.as_deref().unwrap_or("미보고")
    ));
    for error in capture.errors.iter().chain(&capture.time.errors) {
        text.push_str(&format!("\n오류: {error}"));
    }
    text
}

/// 오류 유무와 무관하게 한 줄 높이를 예약해 아래 보정 도구가 이동하지 않게 한다.
fn histogram_status_ui(ui: &mut egui::Ui, error: Option<&str>, plot: egui::Rect) -> bool {
    // 오류는 그래프 아래쪽에 겹쳐 그리고 자리를 따로 잡지 않는다. 오류가 생기거나 사라져도
    // 아래 슬라이더가 움직이지 않고, 평소에는 빈 줄이 남지 않는다.
    let mut retry = false;
    if let Some(error) = error {
        let rect = egui::Rect::from_min_max(
            egui::pos2(plot.left(), (plot.bottom() - 24.0).max(plot.top())),
            plot.right_bottom(),
        );
        ui.painter()
            .rect_filled(rect, 2.0, theme::CANVAS.gamma_multiply(0.92));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(egui::vec2(4.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        retry = child.small_button("다시 계산").clicked();
        child
            .add(egui::Label::new(error).truncate())
            .on_hover_text(error);
    }
    retry
}

/// 비동기 갱신 중에도 제목·그래프 높이를 유지해 아래 보정 컨트롤이 움직이지 않게 한다.
fn histogram_ui(
    ui: &mut egui::Ui,
    histogram: Option<&photo_core::histogram::Histogram>,
) -> (egui::Response, egui::Rect) {
    let id = egui::Id::new("histogram-channel");
    let mut channel = ui.ctx().data(|d| d.get_temp::<usize>(id)).unwrap_or(0);
    ui.horizontal(|ui| {
        ui.strong("히스토그램");
        // 채널 단추는 글자 폭만 차지하게 해 좁은 패널(최소 창)에서도 한 줄에 든다.
        ui.spacing_mut().interact_size.x = 22.0;
        ui.spacing_mut().button_padding.x = 6.0;
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add_space(4.0);
        for (index, label) in ["RGB", "R", "G", "B", "휘도"].iter().enumerate() {
            ui.selectable_value(&mut channel, index, *label);
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, channel));
    // 최소 창(600)에서는 보정 슬라이더 자리를 지키고, 창이 높을수록 그래프를 키운다(최대 110).
    let height = ((ui.ctx().content_rect().height() - 600.0) * 0.25 + 64.0).clamp(64.0, 110.0);
    let (plot, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click_and_drag(),
    );
    ui.painter().rect_filled(plot, 2.0, theme::CANVAS);
    let rect = plot.shrink2(egui::vec2(6.0, 4.0));
    for fraction in [0.25, 0.5, 0.75] {
        let x = rect.left() + rect.width() * fraction;
        ui.painter().line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(0.5_f32, theme::BORDER),
        );
    }
    if let Some(h) = histogram {
        let channels: Vec<usize> = if channel == 0 {
            vec![0, 1, 2]
        } else {
            vec![channel - 1]
        };
        let max = channels
            .iter()
            .flat_map(|c| h.bins[*c])
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let colors = [
            egui::Color32::from_rgb(211, 115, 115),
            egui::Color32::from_rgb(133, 181, 137),
            egui::Color32::from_rgb(119, 155, 209),
            egui::Color32::from_gray(193),
        ];
        for c in channels {
            let points = h.bins[c]
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    egui::pos2(
                        rect.left() + rect.width() * i as f32 / 255.0,
                        rect.bottom() - rect.height() * *n as f32 / max,
                    )
                })
                .collect();
            ui.painter().add(egui::Shape::line(
                points,
                egui::Stroke::new(1.0_f32, colors[c]),
            ));
        }
        if let Some(pos) = response.hover_pos().filter(|_| !response.dragged()) {
            let bin = (((pos.x - rect.left()) / rect.width()) * 255.0)
                .round()
                .clamp(0.0, 255.0) as usize;
            response.clone().on_hover_text(format!(
                "값 {bin}/255 · R {} · G {} · B {} · 휘도 {} 픽셀",
                h.bins[0][bin], h.bins[1][bin], h.bins[2][bin], h.bins[3][bin]
            ));
        }
    }
    // 갱신 전후에 같은 한 줄을 확보해 아래 슬라이더가 이동하지 않게 한다.
    let summary =
        histogram.map(|h| histogram_summary(h, if channel == 0 { 3 } else { channel - 1 }));
    ui.add(
        egui::Label::new(
            egui::RichText::new(summary.map_or_else(
                || "갱신 중…".to_owned(),
                |s| format!("평균 {:.0} · 검정 {:.2}% · 흰색 {:.2}%", s[0], s[1], s[2]),
            ))
            .small()
            .color(theme::MUTED),
        )
        .truncate(),
    )
    .on_hover_text(
        "화면 표본(sRGB)에서 선택 채널의 평균과 값 0·255 비율입니다. RGB 보기는 휘도 기준이며 RAW 센서 클리핑 판정이 아닙니다.",
    );
    (response, plot)
}

/// 히스토그램 구간(Lightroom): 검정 계열 · 어두운 영역 · 노출 · 밝은 영역 · 흰색 계열.
const HISTOGRAM_ZONES: [(f32, &str); 5] = [
    (0.10, "검정 계열"),
    (0.35, "어두운 영역"),
    (0.65, "노출"),
    (0.90, "밝은 영역"),
    (1.00, "흰색 계열"),
];

/// 가로 위치(0~1)의 히스토그램 구간 번호.
fn histogram_zone(x: f32) -> usize {
    HISTOGRAM_ZONES
        .iter()
        .position(|(end, _)| x < *end)
        .unwrap_or(HISTOGRAM_ZONES.len() - 1)
}

/// 히스토그램을 좌우로 끌어 그 구간의 톤을 조절하고, 모서리 삼각형으로 클리핑 표시(J)를 켠다.
///
/// 구간은 드래그를 시작한 곳에서 정해진다. 폭 전체를 끌면 노출 ±4 EV, 다른 값 ±200(저장 ±2)이다.
/// 반환: (편집이 바뀜, 클리핑 표시가 바뀜).
fn histogram_interact(
    ui: &mut egui::Ui,
    response: &egui::Response,
    plot: egui::Rect,
    histogram: Option<&photo_core::histogram::Histogram>,
    spec: &mut EditSpec,
) -> (bool, bool) {
    use photo_core::basic::Slot;
    let zone_id = egui::Id::new("histogram-drag-zone");
    let before = *spec;
    // 클리핑 삼각형: 어느 채널이든 0 또는 255에 표본이 있으면 켜진 색으로 그린다.
    let clipped = histogram.map_or([false; 2], |h| {
        let n = h.samples.max(1) as f64;
        let any = |bin: usize| (0..3).any(|c| f64::from(h.bins[c][bin]) / n > 0.0001);
        [any(0), any(255)]
    });
    let overlay = clip_overlay_on(ui.ctx());
    let mut toggled = false;
    for (index, corner) in [plot.left_top(), plot.right_top()].into_iter().enumerate() {
        let size = 9.0;
        let dir = if index == 0 { 1.0 } else { -1.0 };
        let points = vec![
            corner + egui::vec2(2.0 * dir, 2.0),
            corner + egui::vec2((2.0 + size) * dir, 2.0),
            corner + egui::vec2(2.0 * dir, 2.0 + size),
        ];
        let color = if clipped[index] {
            if index == 0 {
                egui::Color32::from_rgb(90, 140, 255)
            } else {
                egui::Color32::from_rgb(255, 90, 90)
            }
        } else {
            theme::MUTED
        };
        let area = egui::Rect::from_two_pos(corner, corner + egui::vec2(16.0 * dir, 16.0));
        let hit = ui.interact(
            area,
            egui::Id::new(("histogram-clip", index)),
            egui::Sense::click(),
        );
        let fill = if overlay {
            color
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter().add(egui::Shape::convex_polygon(
            points,
            fill,
            egui::Stroke::new(1.5_f32, color),
        ));
        if hit
            .on_hover_text(if index == 0 {
                "어두운 쪽 클리핑 표시(파랑) · J"
            } else {
                "밝은 쪽 클리핑 표시(빨강) · J"
            })
            .clicked()
        {
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("clip-overlay"), !overlay));
            toggled = true;
        }
    }
    if let Some(pos) = response.hover_pos().or(response.interact_pointer_pos()) {
        let zone = if response.dragged() {
            ui.ctx().data(|d| d.get_temp::<usize>(zone_id)).unwrap_or(2)
        } else {
            histogram_zone((pos.x - plot.left()) / plot.width())
        };
        let start = if zone == 0 {
            0.0
        } else {
            HISTOGRAM_ZONES[zone - 1].0
        };
        let band = egui::Rect::from_x_y_ranges(
            plot.left() + plot.width() * start
                ..=plot.left() + plot.width() * HISTOGRAM_ZONES[zone].0,
            plot.y_range(),
        );
        ui.painter()
            .rect_filled(band, 0.0, egui::Color32::from_white_alpha(18));
        ui.painter().text(
            plot.center_bottom() - egui::vec2(0.0, 4.0),
            egui::Align2::CENTER_BOTTOM,
            HISTOGRAM_ZONES[zone].1,
            egui::FontId::proportional(11.0),
            theme::TEXT,
        );
    }
    // 드래그는 조금 움직인 뒤에 시작으로 판정되므로 구간은 누른 위치로 정한다.
    if response.drag_started()
        && let Some(pos) = ui
            .input(|i| i.pointer.press_origin())
            .or(response.interact_pointer_pos())
    {
        let zone = histogram_zone((pos.x - plot.left()) / plot.width());
        ui.ctx().data_mut(|d| d.insert_temp(zone_id, zone));
    }
    if response.dragged() {
        let zone = ui.ctx().data(|d| d.get_temp::<usize>(zone_id)).unwrap_or(2);
        let delta = response.drag_delta().x / plot.width().max(1.0);
        if delta != 0.0 {
            let mut basic = spec.basic();
            match zone {
                0 => basic.set(Slot::Blacks, basic.get(Slot::Blacks) + delta * 2.0),
                1 => spec.set_shadows(spec.shadows() + delta * 2.0),
                2 => spec.set_exposure_ev(spec.exposure_ev() + delta * 4.0),
                3 => spec.set_highlights(spec.highlights() + delta * 2.0),
                _ => basic.set(Slot::Whites, basic.get(Slot::Whites) + delta * 2.0),
            }
            spec.set_basic(basic);
        }
    }
    (before != *spec, toggled)
}

/// 선택 채널의 표시값 평균과 양끝 비율을 빈 표본에서도 유한한 수치로 반환한다.
fn histogram_summary(h: &photo_core::histogram::Histogram, channel: usize) -> [f64; 3] {
    let bins = &h.bins[channel.min(3)];
    let count = h.samples.max(1) as f64;
    [
        bins.iter()
            .enumerate()
            .map(|(i, n)| i as f64 * f64::from(*n))
            .sum::<f64>()
            / count,
        f64::from(bins[0]) * 100.0 / count,
        f64::from(bins[255]) * 100.0 / count,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 실제 시작 키 경로가 제한 시간 안에 첫 프레임과 후속 프레임을 끝내고 모달 입력을 보호한다.
    #[test]
    fn startup_keyboard_frames_complete_without_recursive_context_lock() {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (blocking, key, expected) in [
                (false, None, true),
                (true, None, false),
                (false, Some((egui::Key::K, egui::Modifiers::COMMAND)), false),
                (false, Some((egui::Key::F1, egui::Modifiers::NONE)), false),
            ] {
                let ctx = egui::Context::default();
                for frame in 0..2 {
                    let mut input = egui::RawInput::default();
                    if frame == 0
                        && let Some((key, modifiers)) = key
                    {
                        input.events.push(egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers,
                        });
                    }
                    let _ = ctx.run(input, |ctx| {
                        begin_keyboard_tools(ctx, blocking);
                        assert_eq!(keyboard_tools_enabled(ctx), expected);
                        if !blocking && let Some((key, _)) = key {
                            assert_eq!(command_palette::is_open(ctx), key == egui::Key::K);
                            assert_eq!(workspace_keyboard::help_open(ctx), key == egui::Key::F1);
                        }
                    });
                }
            }
            sender.send(()).unwrap();
        });
        receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("첫 화면 키 상태 준비가 멈추거나 실패했습니다");
    }

    /// 갱신/완료가 교대하는 실제 egui 프레임에서 슬라이더와 이미지 영역 위치를 유지한다.
    #[test]
    fn histogram_refresh_keeps_slider_and_canvas_rects_stable() {
        for ppp in [1.0, 1.5, 2.0] {
            for width in [800.0, 1600.0] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(ppp);
                theme::install(&ctx);
                let histogram = photo_core::histogram::Histogram {
                    bins: [[1; 256]; 4],
                    samples: usize::MAX,
                };
                let mut baseline = None;
                let mut value = 0.0;
                for frame in 0..12 {
                    let mut rects = None;
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 600.0),
                        )),
                        ..Default::default()
                    };
                    let _ = ctx.run(input, |ctx| {
                        let mut slider = egui::Rect::NOTHING;
                        egui::SidePanel::right("develop-panel")
                            .exact_width(theme::PANEL_WIDTH)
                            .resizable(false)
                            .show(ctx, |ui| {
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    histogram_ui(ui, (frame % 2 == 0).then_some(&histogram));
                                    slider = ui.add(egui::Slider::new(&mut value, -5.0..=5.0)).rect;
                                    ui.allocate_space(egui::vec2(100.0, 800.0));
                                });
                            });
                        egui::CentralPanel::default().show(ctx, |ui| {
                            rects = Some((slider, ui.max_rect()));
                        });
                    });
                    if frame == 4 {
                        baseline = rects;
                    } else if frame > 4 {
                        assert_eq!(rects, baseline, "frame={frame}, ppp={ppp}, width={width}");
                    }
                }
            }
        }
    }

    /// 실제 이벤트 분배는 두 창의 늦은 응답을 독립 집계하고 오류 원문을 보고하지 않는다.
    #[test]
    fn xmp_scope_diagnostics_route_late_events_to_correct_window() {
        let mut app = App::new(None);
        for rebuild in [false, true] {
            app.receive(library::Event::XmpScopeChecked {
                rebuild,
                request: 0,
                result: Err("D:/private/secret.xmp".into()),
            });
        }
        for (rebuild, notice) in [
            (false, &app.batch_xmp.range_notice),
            (true, &app.xmp_rebuild.range_notice),
        ] {
            let report = notice.report(rebuild);
            assert!(report.contains("requested=0"));
            assert!(report.contains("discarded=1"));
            assert!(!report.contains("private"));
        }
    }

    /// XMP 선택은 worker 없이 즉시 설명하고 현재 보정·보기 상태를 보존한다.
    #[test]
    fn xmp_input_keeps_edit_and_view_without_starting_work() {
        for name in ["photo.xmp", "photo.XMP", "photo.ARW.XmP"] {
            let mut app = App::new(None);
            app.spec.set_exposure_ev(1.25);
            app.view.zoom = 2.0;
            app.open(PathBuf::from(name), 1600);
            assert!(app.status_is_error);
            assert!(app.status.contains("RAW 원본"));
            assert!(!app.busy);
            assert_eq!(app.spec.exposure_ev(), 1.25);
            assert_eq!(app.view.zoom, 2.0);
        }
    }

    /// 확장자 안내는 알려진 XMP만 거부하며 목록 밖 RAW의 디코더 판정을 유지한다.
    #[test]
    fn raw_input_preflight_preserves_decoder_extension_support() {
        for name in ["photo.ARW", "photo.dng", "photo.unknown", "photo"] {
            assert!(validate_raw_input(std::path::Path::new(name)).is_ok());
        }
    }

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
    /// 색상 믹서는 Lightroom 8밴드 순서로 보이고, 주황·보라는 확장 층에 저장된다.
    /// 파라메트릭 곡선 패널은 네 구간과 세 분할점을 보인다.
    #[test]
    fn hsl_eight_bands_and_parametric_panel() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut spec = EditSpec::neutral();
        set_hsl_values(&mut spec, 6, [0.05, -0.5, 0.2]);
        assert_eq!(hsl_values(&spec, 6), [0.05, -0.5, 0.2]);
        assert!(spec.extension().has_hsl());
        assert_eq!(
            spec.hsl(),
            EditSpec::neutral().hsl(),
            "기본 여섯 밴드는 그대로"
        );
        set_hsl_values(&mut spec, 1, [0.0, 0.3, 0.0]);
        assert_eq!(spec.hsl()[1][1], 0.3);
        let mut band = 6usize;
        let out = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                hsl_panel(ui, &mut spec, &mut band);
                parametric_panel(ui, &mut spec);
            });
        });
        let texts: Vec<String> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        let order: Vec<usize> = [
            "빨강",
            "• 주황",
            "• 노랑",
            "초록",
            "청록",
            "파랑",
            "보라",
            "자홍",
        ]
        .iter()
        .map(|name| {
            texts
                .iter()
                .position(|t| t == name)
                .unwrap_or_else(|| panic!("{name}: {texts:?}"))
        })
        .collect();
        assert!(
            order.windows(2).all(|w| w[0] < w[1]),
            "Lightroom 순서: {order:?}"
        );
        for label in [
            "밝은 영역",
            "밝음",
            "어두움",
            "어두운 영역",
            "가운데 분할점",
        ] {
            assert!(texts.iter().any(|t| t == label), "{label}");
        }
    }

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
