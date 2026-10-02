//! 단일 DB writer. 원본·파생 이미지·출력은 독립 작업자에 넘기고 폴더 입력과 정본 연결을 조정한다.
use photo_catalog::cache::{Cache, DISK_BUDGET, Image as CachedImage, Key as CacheKey};
use photo_catalog::{
    Catalog, Filter, ImportCheckpoint, InitialState, Photo, PhotoId, PhotoMetadata,
    REGISTER_CHUNK_LIMIT, Registration, Selection, SyncReport,
};
use photo_core::{edit::EditSpec, raw_frame::RawFrame};
use std::{
    collections::VecDeque,
    fs::{self, ReadDir},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
};

#[cfg(any(feature = "libraw", test))]
use photo_core::orientation::Orientation;

#[cfg(all(test, feature = "libraw"))]
mod analysis_integration_tests;
mod analysis_tasks;
#[cfg(test)]
mod image_integration_tests;
mod image_tasks;
mod import_tasks;
mod xmp_apply;
#[cfg(all(test, feature = "libraw"))]
mod xmp_integration_tests;
mod xmp_inventory;
mod xmp_tasks;
pub(crate) use xmp_apply::Progress as XmpApplyProgress;

/// 한 번에 읽는 목록 창의 크기. 보이는 행만 그리므로 한 촬영분을 끊김 없이 스크롤한다(roadmap_131 C3).
pub const PAGE_SIZE: u32 = 1000;
pub const THUMB_EDGE: u32 = 256;
/// 전체 썸네일 준비가 한 번에 읽는 ID 수(메모리 상한). 목록 창 크기와 별개다.
const PREPARATION_BATCH: u32 = 100;

/// 요청 세대는 파일 작업 전후와 UI 업로드 전에 검사한다.
pub struct ImageRequest {
    pub photo: Photo,
    pub generation: u64,
    pub deliver: bool,
    /// 참이면 중립 편집도 카메라 미리 보기 대신 센서에서 현상한다(보정 전 보기, G1).
    pub render: bool,
}

/// UI와 작업 스레드가 공유하는 폐기 세대. DB 저장 요청에는 적용하지 않는다.
#[derive(Default)]
struct ImageEpochs {
    analysis: Arc<AtomicU64>,
    files: Arc<AtomicU64>,
    thumbnails: Arc<AtomicU64>,
    preview: Arc<AtomicU64>,
    pages: AtomicU64,
    sources: Arc<std::sync::Mutex<u64>>,
}

/// 편집 당시 버전과 값을 함께 보낸다. UI 값을 작업 중 다시 읽지 않는다.
#[derive(Clone, Debug)]
pub struct Save {
    pub journal: Option<photo_catalog::EditJournal>,
    pub operation: Option<String>,
    pub photo: Photo,
    pub spec: EditSpec,
    pub selection: Selection,
}

/// 스냅샷 변경 한 건.
#[derive(Clone, Debug, PartialEq)]
pub enum SnapshotChange {
    /// 목록만 읽는다.
    List,
    Add {
        name: String,
        spec: Box<EditSpec>,
    },
    Rename {
        id: i64,
        name: String,
    },
    Delete {
        id: i64,
    },
}

/// 작은 제어 큐. 센서 작업 도중에도 UI는 블로킹 send를 사용하지 않는다.
pub enum Command {
    /// 소스 패널 목록(가져오기·폴더·컬렉션)을 다시 읽는다.
    Sources,
    /// 컬렉션 만들기·이름 바꾸기·지우기·사진 넣기/빼기.
    Collection(CollectionChange),
    /// 사진을 카탈로그에서만 제거한다(원본·XMP 유지).
    RemovePhotos(Vec<PhotoId>),
    /// 원본·사이드카를 휴지통으로 보내고 카탈로그에서 뺀다(G7).
    TrashPhotos(Vec<PhotoId>),
    /// 사진 정보(제목·설명·저작권·키워드)를 읽는다.
    LoadInfo(PhotoId),
    /// 사진 정보를 저장하고 XMP 대기로 둔다.
    SetInfo(PhotoId, Box<photo_catalog::Info>),
    /// 가상 사본을 만든다(Lightroom Ctrl+'). `spec`이 없으면 원본 사진의 저장된 편집으로 시작한다.
    VirtualCopy {
        photo: PhotoId,
        spec: Option<Box<EditSpec>>,
    },
    /// 사진 스냅샷 읽기·추가·이름 바꾸기·지우기(roadmap_131 D3). 결과는 항상 새 목록이다.
    Snapshot {
        photo: PhotoId,
        change: SnapshotChange,
    },
    /// 파일 이름을 바꾼다(Lightroom F2). 같은 폴더·같은 확장자, 사이드카 함께.
    RenamePhoto {
        id: PhotoId,
        path: PathBuf,
        name: String,
    },
    GlobalHistory,
    GlobalHistoryApply(Vec<super::global_history::Row>),
    XmpScopeCheck {
        rebuild: bool,
        request: u64,
    },
    ClearSourceCache,
    IntegrityInspect {
        scope: super::integrity::Scope,
        full: bool,
        /// 현재 세션이 저장·읽은 격자 주소. 미사용 격자 수를 셀 때 보존한다.
        keep: std::collections::HashSet<photo_catalog::MaskRasterId>,
    },
    IntegrityVerify(PathBuf),
    /// 참조·사전 설정·`keep` 어디에도 없는 격자 행을 지운다.
    MaskRasterPrune {
        keep: std::collections::HashSet<photo_catalog::MaskRasterId>,
    },
    XmpRebuildInventory(super::xmp_rebuild::Scope),
    XmpRebuildApply(super::xmp_rebuild::Review),
    BatchXmpInventory(super::batch_xmp::Scope),
    BatchXmpApply(super::batch_xmp::Review),
    BatchRelinkInventory(super::batch_relink::Scope),
    BatchRelinkPreview {
        inventory: super::batch_relink::Inventory,
        mapping: super::batch_relink::Mapping,
    },
    BatchRelinkVerify(super::batch_relink::Review),
    BatchRelinkApply(super::batch_relink::Review),
    BundleCreate {
        destination: PathBuf,
        workspace: Box<super::workspace::State>,
        selection: super::catalog_bundle::Selection,
    },
    BundleInspect(PathBuf),
    BundleRestore {
        source: PathBuf,
        destination: PathBuf,
        selection: super::catalog_bundle::Selection,
    },
    BatchHistory(super::batch_history::Change),
    BatchHistoryLocate(Vec<String>),
    ReviewBatch(super::batch_review::Job),
    ReviewedBatch(super::batch_review::Review),
    /// Auto Sync(G5): 바뀐 값만 대상 사진에 저장한다.
    AutoSync {
        ids: Vec<PhotoId>,
        before: Box<EditSpec>,
        after: Box<EditSpec>,
    },
    PresetTransfer(super::preset_transfer::Task),
    UserPresets(super::user_presets::Change),
    Replay(Box<super::replay::Job>),
    Reproduction {
        photo: Photo,
        destination: PathBuf,
        report: String,
    },
    PlanExport {
        generation: u64,
        photos: Vec<Photo>,
        directory: PathBuf,
        options: super::export::Options,
    },
    Resume(String),
    CancelOpen,
    ShutdownWorkspace {
        save: Option<Save>,
        state: Box<super::workspace::State>,
    },
    Export(Vec<super::export::Item>),
    ReviewExportRetry(Vec<super::export::Item>),
    Batch {
        saves: Vec<Save>,
        undoing: bool,
    },
    Histogram {
        generation: u64,
        path: PathBuf,
        frame: Arc<RawFrame>,
        spec: EditSpec,
    },
    Backup(PathBuf),
    Restore {
        source: PathBuf,
        destination: PathBuf,
    },
    VerifySources,
    Relink {
        photo: Photo,
        candidate: PathBuf,
    },
    ReviewXmp(PhotoId),
    ResolveXmp {
        photo: Photo,
        reviewed: Option<Vec<u8>>,
        choice: photo_catalog::XmpChoice,
    },
    Page {
        generation: u64,
        offset: u32,
        filter: Filter,
    },
    Sync {
        id: PhotoId,
        revision: i64,
    },
    Import(PathBuf),
    Prepare,
    Preview(ImageRequest),
    Open {
        path: PathBuf,
        /// 그 경로의 카탈로그 사진 가운데 열 ID(가상 사본). 없으면 경로의 마스터 사진이다.
        photo: Option<PhotoId>,
        save: Option<Save>,
    },
    MatchCamera {
        generation: u64,
        photo: Photo,
        frame: Arc<RawFrame>,
    },
    Save(Save),
    Shutdown(Option<Save>),
}

/// 컬렉션 변경 요청. 사진·편집 정본은 바꾸지 않는다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollectionChange {
    /// 새 컬렉션을 만들고 `photos`를 바로 넣는다(빈 목록 가능).
    Create {
        name: String,
        photos: Vec<PhotoId>,
    },
    Rename {
        id: i64,
        name: String,
    },
    Delete(i64),
    Add {
        id: i64,
        photos: Vec<PhotoId>,
    },
    Remove {
        id: i64,
        photos: Vec<PhotoId>,
    },
    /// 있으면 빼고 없으면 넣는다(빠른 컬렉션 B 키).
    Toggle {
        id: i64,
        photos: Vec<PhotoId>,
    },
    /// 구성을 모두 뺀다(빠른 컬렉션 비우기).
    Clear(i64),
    /// 스마트 컬렉션(이름 붙인 검색 조건)을 만든다. `filter`는 버전 포함 조건 문자열이다.
    CreateSmart {
        name: String,
        filter: String,
    },
    DeleteSmart(i64),
}

/// 프레임을 포함하는 결과도 최대 두 개만 대기한다.
pub enum Event {
    Sources(Result<photo_catalog::Sources, String>),
    /// 컬렉션 변경 결과 문구. 실패는 카탈로그를 바꾸지 않았다.
    CollectionChanged(Result<String, String>),
    /// 카탈로그에서 제거한 사진 수.
    PhotosRemoved(Result<u64, String>),
    /// 디스크에서 삭제 결과.
    PhotosTrashed(Result<super::trash_delete::Report, String>),
    /// 이름 바꾸기 결과. 성공이면 새 위치의 사진이다.
    PhotoRenamed(Result<Photo, String>),
    /// 읽은 사진 정보(행이 없으면 `None`).
    Info {
        id: PhotoId,
        result: Result<Option<photo_catalog::Info>, String>,
    },
    /// 저장한 사진 정보. 성공이면 새 사진 상태다.
    InfoSaved(Result<Photo, String>),
    /// 새 가상 사본. 목록 페이지도 다시 보낸다.
    VirtualCopyCreated(Result<Photo, String>),
    /// 스냅샷 변경 뒤의 목록. 변경이 실패해도 읽을 수 있으면 현재 목록을 함께 보낸다.
    Snapshots {
        photo: PhotoId,
        rows: Result<Vec<photo_catalog::Snapshot>, String>,
        error: Option<String>,
    },
    GlobalHistory(Result<Vec<super::global_history::Row>, String>),
    GlobalHistoryApplied(Vec<super::global_history::Row>, Vec<Photo>),
    XmpScopeChecked {
        rebuild: bool,
        request: u64,
        result: Result<[u64; 2], String>,
    },
    OpenCancelled(u64),
    SourceProgress(super::source_worker::Progress),
    SourceTarget {
        generation: u64,
        path: PathBuf,
    },
    OpenFailed {
        generation: u64,
        message: String,
    },
    Workload(String),
    ExportResults(Vec<super::export_queue::Row>),
    ExportRetryReview(Result<Vec<super::export_queue::RetryRow>, String>),
    IntegrityInspected(Result<super::integrity::Report, String>),
    IntegrityVerified(Result<String, String>),
    MaskRastersPruned(Result<usize, String>),
    XmpApplyProgress(XmpApplyProgress),
    XmpRebuildInventory(Result<super::xmp_rebuild::Review, String>),
    XmpRebuildApplied(Result<super::xmp_rebuild::Outcome, String>),
    BatchXmpInventory(Result<super::batch_xmp::Review, String>),
    BatchXmpApplied(Result<super::batch_xmp::Outcome, String>),
    BatchRelinkInventory(Result<super::batch_relink::Inventory, String>),
    BatchRelinkReview(Result<super::batch_relink::Review, String>),
    BatchRelinkApplied(Result<super::batch_relink::Outcome, String>),
    BundleCreated(Result<super::catalog_bundle::Preview, String>),
    BundleInspected {
        source: PathBuf,
        result: Result<super::catalog_bundle::Preview, String>,
    },
    BundleRestored(Result<(PathBuf, Vec<super::catalog_bundle::Role>, Vec<String>), String>),
    BatchHistory {
        result: Result<super::batch_history::Collection, String>,
        fallback: Option<super::batch_history::Entry>,
    },
    BatchHistoryLocations(Vec<(String, super::batch_history::Location)>),
    BatchReview {
        generation: u64,
        result: Result<super::batch_review::Review, String>,
    },
    PresetTransfer(Result<super::preset_transfer::Outcome, String>),
    UserPresets {
        requested: bool,
        result: Result<super::user_presets::Collection, String>,
    },
    Replay {
        id: u64,
        result: Result<Option<super::replay::Record>, String>,
    },
    ExportPlan {
        generation: u64,
        result: Result<super::export::Plan, String>,
    },
    Workspace(Result<Option<Box<super::workspace::State>>, String>),
    Export {
        completed: usize,
        total: usize,
        failed: Vec<(super::export::Item, String)>,
        finished: bool,
        canceled: usize,
    },
    Batch {
        photos: Vec<Photo>,
        failed: Vec<super::batch_review::Failure>,
        undo: Vec<Save>,
    },
    /// Auto Sync 저장 결과(저장한 수, 실패 문구, 되돌리기 항목).
    AutoSynced {
        photos: usize,
        failed: Vec<String>,
        undo: Vec<Save>,
    },
    Histogram {
        generation: u64,
        path: PathBuf,
        spec: EditSpec,
        result: Result<Box<photo_core::histogram::Histogram>, String>,
        sample: Option<crate::composition::Sample>,
    },
    Maintenance(String),
    Restored(PathBuf),
    XmpReview {
        photo: Photo,
        bytes: Option<Vec<u8>>,
    },
    CameraMatched {
        generation: u64,
        id: PhotoId,
        revision: i64,
        result: Result<photo_core::camera_look::LookEstimate, String>,
    },
    Page {
        generation: u64,
        filter: Filter,
        offset: u32,
        total: u64,
        photos: Vec<Photo>,
        query_ms: f64,
    },
    ImportAvailable(ImportCheckpoint),
    Progress {
        imported: u32,
        failed: u32,
        processed: u32,
        attempt: u32,
        root: PathBuf,
        discovered: Option<u32>,
        canceled: bool,
        elapsed_ms: f64,
        wal_busy: u64,
        wal_pending_frames: u64,
        done: bool,
        last_error: Option<String>,
        /// 이 시도가 사진을 등록하는 가져오기 단위(현재 가져오기).
        import_id: Option<i64>,
    },
    Preparing {
        verifying: bool,
        last_error: Option<String>,
        completed: u64,
        total: u64,
        failed: u64,
        done: bool,
    },
    SourceCache(String),
    Opened {
        generation: u64,
        photo: Photo,
        frame: Arc<RawFrame>,
    },
    Stopped,
    Saved(Photo),
    Synced(SyncReport),
    SyncFailed {
        id: PhotoId,
        revision: i64,
        message: String,
    },
    Preview {
        request: ImageRequest,
        result: Result<CachedImage, String>,
    },
    Thumbnail {
        generation: u64,
        id: PhotoId,
        revision: i64,
        cache_hit: bool,
        result: Result<CachedImage, String>,
    },
    Error {
        message: String,
        operation: Operation,
    },
}

/// 실패한 작업의 범위. 가져오기 오류가 현상 전환의 잠금을 풀어서는 안 된다.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Edit,
    Import,
    Prepare,
    Page,
    Sync,
    Fatal,
}

/// 작업 스레드 내부의 JPEG/캐시/센서 중간 결과. 센서는 UI에 보내기 전에 현상한다.
#[cfg_attr(not(feature = "libraw"), allow(dead_code))]
// 작업 스레드 내부의 최대 312바이트 값이다. 고정점 곡선 때문에 사진마다 heap을 할당하지 않는다.
#[allow(clippy::large_enum_variant)]
pub enum Thumb {
    Camera(Pixels),
    Cached(CachedImage),
    Sensor {
        frame: Arc<RawFrame>,
        spec: EditSpec,
    },
}

/// 한 변이 256 이하인 방향 적용 RGBA8 썸네일.
#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// UI가 소유하는 비차단 작업 창구. 취소는 큐를 기다리지 않는다.
pub struct Worker {
    command_metrics: Arc<std::sync::Mutex<super::metrics::Commands>>,
    export_busy: Arc<AtomicBool>,
    export_cancel: Arc<AtomicBool>,
    commands: SyncSender<(u64, u64, u64, std::time::Instant, Command)>,
    thumbnails: SyncSender<ImageRequest>,
    epochs: Arc<ImageEpochs>,
    pub events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}
impl Worker {
    /// DB와 썸네일 GPU는 새 스레드가 소유한다. 정상 종료는 Stopped 응답으로 확인한다.
    #[cfg(test)]
    pub fn start(path: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::start_mode(path, wake, false)
    }

    /// 실제 앱의 정상 종료/재실행에서는 카탈로그별 작업 공간도 다룬다.
    pub fn start_session(path: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::start_mode(path, wake, true)
    }

    /// 테스트의 기존 작업 이벤트 계약과 앱의 선택적 복원 이벤트를 분리한다.
    fn start_mode(path: PathBuf, wake: Arc<dyn Fn() + Send + Sync>, session: bool) -> Self {
        let (commands, rx) = mpsc::sync_channel(8);
        let (thumbnails, thumbs) = mpsc::sync_channel(8);
        let (tx, events) = mpsc::sync_channel(2);
        let cancel = Arc::new(AtomicBool::new(false));
        let export_busy = Arc::new(AtomicBool::new(false));
        let worker_export_busy = export_busy.clone();
        let export_cancel = Arc::new(AtomicBool::new(false));
        let worker_export_cancel = export_cancel.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let epochs = Arc::new(ImageEpochs::default());
        let command_metrics = Arc::new(std::sync::Mutex::new(super::metrics::Commands::default()));
        let worker_metrics = command_metrics.clone();
        let worker_epochs = epochs.clone();
        let worker_cancel = cancel.clone();
        let worker_stop = stop.clone();
        crate::spawn(move || {
            let output = Output { tx, wake };
            if let Err(e) = run(
                path,
                session,
                rx,
                thumbs,
                &worker_cancel,
                &worker_export_cancel,
                &worker_export_busy,
                &worker_stop,
                &worker_epochs,
                &worker_metrics,
                &output,
            ) {
                output.send(Event::Error {
                    message: e,
                    operation: Operation::Fatal,
                });
            }
        });
        Self {
            command_metrics,
            export_busy,
            export_cancel,
            commands,
            thumbnails,
            epochs,
            events,
            cancel,
            stop,
        }
    }

    /// 현재 파일/타일이 끝나는 경계에서 출력 큐를 취소한다.
    pub fn cancel_export(&self) {
        self.export_cancel.store(true, Ordering::Relaxed);
    }

    /// 대기열이 차면 호출자가 입력을 유지하고 재시도 안내를 표시한다.
    pub fn request(&self, command: Command) -> Result<(), String> {
        let starts_export = matches!(command, Command::Export(_));
        if let Command::Export(items) = &command {
            if items.is_empty() || items.len() > 100 {
                return Err("출력은1~100개만 요청할 수 있습니다.".into());
            }
            if self
                .export_busy
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return Err("진행 중인 출력을 마친 뒤 다시 요청하세요.".into());
            }
            self.export_cancel.store(false, Ordering::Relaxed);
        }
        if matches!(
            command,
            Command::Import(_)
                | Command::Prepare
                | Command::VerifySources
                | Command::Relink { .. }
                | Command::BundleCreate { .. }
                | Command::BundleInspect(_)
                | Command::BundleRestore { .. }
                | Command::BatchRelinkInventory(_)
                | Command::BatchRelinkPreview { .. }
                | Command::BatchRelinkVerify(_)
                | Command::BatchRelinkApply(_)
                | Command::BatchXmpInventory(_)
                | Command::BatchXmpApply(_)
                | Command::XmpRebuildInventory(_)
                | Command::XmpRebuildApply(_)
                | Command::IntegrityInspect { .. }
                | Command::IntegrityVerify(_)
        ) {
            self.cancel.store(false, Ordering::Relaxed);
        }
        let replaces_source = matches!(
            command,
            Command::Open { .. }
                | Command::CancelOpen
                | Command::Resume(_)
                | Command::Shutdown(_)
                | Command::ShutdownWorkspace { .. }
                | Command::BundleRestore { .. }
                | Command::Restore { .. }
        );
        let mut source_epoch = self.epochs.sources.lock().unwrap();
        let previous = *source_epoch;
        let generation = if replaces_source {
            *source_epoch = previous.wrapping_add(1);
            *source_epoch
        } else {
            previous
        };
        match self.commands.try_send((
            generation,
            self.epochs.files.load(Ordering::Relaxed),
            self.epochs.analysis.load(Ordering::Relaxed),
            std::time::Instant::now(),
            command,
        )) {
            Ok(()) => Ok(()),
            Err(error) => {
                if starts_export {
                    self.export_busy.store(false, Ordering::Release);
                }
                if replaces_source {
                    *source_epoch = previous;
                }
                Err(format!("작업 요청 실패: {error}"))
            }
        }
    }

    /// 짧은 잠금에서 복제한 명령 표본을 UI에서 경로 없는 보고서로 만든다.
    pub fn command_report(&self) -> String {
        let metrics = self.command_metrics.lock().unwrap().clone();
        metrics.report()
    }

    /// 이미 큐에 들어간 원본 결과도 UI 공개 직전에 최신 선택과 대조한다.
    pub fn source_generation(&self) -> u64 {
        *self.epochs.sources.lock().unwrap()
    }

    /// 새 탐색 세대를 먼저 알리고 큐가 찼으면 이전 세대를 복구해 화면을 그대로 둔다.
    pub fn page(&self, offset: u32, filter: Filter) -> Result<u64, String> {
        let previous = self.epochs.pages.fetch_add(1, Ordering::Relaxed);
        let generation = previous.wrapping_add(1);
        match self.request(Command::Page {
            generation,
            offset,
            filter,
        }) {
            Ok(()) => Ok(generation),
            Err(error) => {
                let _ = self.epochs.pages.compare_exchange(
                    generation,
                    previous,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                );
                Err(format!("작업 요청 실패: {error}"))
            }
        }
    }

    /// UI가 늦은 페이지 응답을 한 번 더 거를 수 있도록 최신 탐색 세대를 반환한다.
    pub fn page_generation(&self) -> u64 {
        self.epochs.pages.load(Ordering::Relaxed)
    }

    /// 보이는 썸네일 요청만 받는다. 큐가 차면 다음 UI 프레임에서 다시 시도한다.
    pub fn thumbnail(&self, photo: Photo) -> bool {
        self.thumbnails
            .try_send(ImageRequest {
                photo,
                generation: self.thumbnail_generation(),
                deliver: true,
                render: false,
            })
            .is_ok()
    }

    /// 가시 카드 다음 후보를 디스크 캐시에만 준비하며 UI 텍스처 결과는 보내지 않는다.
    pub fn warm_thumbnail(&self, photo: Photo) -> bool {
        self.thumbnails
            .try_send(ImageRequest {
                photo,
                generation: self.thumbnail_generation(),
                deliver: false,
                render: false,
            })
            .is_ok()
    }

    /// 가시 범위가 바뀌면 큐의 이전 요청과 이미 도착한 결과를 무효화한다.
    pub fn invalidate_thumbnails(&self) {
        self.epochs.thumbnails.fetch_add(1, Ordering::Relaxed);
    }

    /// 현재 가시 범위의 결과만 UI에 적용하도록 세대를 읽는다.
    pub fn thumbnail_generation(&self) -> u64 {
        self.epochs.thumbnails.load(Ordering::Relaxed)
    }

    /// 최신 큰 프리뷰만 요청한다. 큐가 차면 오류를 표시하고 UI에서 다시 요청할 수 있다.
    pub fn preview(&self, photo: Photo) -> Result<u64, String> {
        self.preview_with(photo, false)
    }

    /// [`preview`](Self::preview)에서 `render`가 참이면 중립 편집도 센서에서 현상한다.
    pub fn preview_with(&self, photo: Photo, render: bool) -> Result<u64, String> {
        let generation = self
            .epochs
            .preview
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        self.request(Command::Preview(ImageRequest {
            photo,
            generation,
            deliver: true,
            render,
        }))?;
        Ok(generation)
    }

    /// 닫힌 프리뷰의 대기 요청과 늦은 결과를 무효화한다.
    pub fn cancel_preview(&self) {
        self.epochs.preview.fetch_add(1, Ordering::Relaxed);
    }

    /// 현재 LibRaw 호출 이후 다음 파일을 시작하지 않도록 한다.
    pub fn cancel_import(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// 분석 취소는 XMP/폴더 입력 취소와 독립된 세대를 사용한다.
    pub fn cancel_analysis(&self) {
        self.epochs.analysis.fetch_add(1, Ordering::Relaxed);
    }

    /// 진행 중인 묶음 해시·복사를 다음 스트리밍 경계에서 중단한다.
    pub fn cancel_file_operation(&self) {
        self.epochs.files.fetch_add(1, Ordering::Relaxed);
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Drop for Worker {
    /// DB 커밋은 완료 응답으로 확인한다. 종료는 새로운 작업만 중단한다.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct Output {
    tx: SyncSender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}
impl Output {
    /// bounded 결과 큐를 사용하고 도착한 결과가 화면을 깨우도록 한다.
    fn send(&self, event: Event) -> bool {
        // 큐가 찼을 때에도 소비자가 깨어나도록 먼저 알린다.
        (self.wake)();
        if self.tx.send(event).is_err() {
            return false;
        }
        (self.wake)();
        true
    }
}

/// 환경별 사용자 데이터 위치를 선택한다. 테스트 카탈로그는 환경 변수로 분리한다.
pub fn catalog_path() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("PHOTO_CATALOG_PATH").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    #[cfg(target_os = "windows")]
    let root = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(target_os = "windows"))]
    let root = std::env::var_os("XDG_DATA_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|s| PathBuf::from(s).join(".local/share")));
    root.map(|p| p.join("photo-editor-dev1/catalog.sqlite"))
        .ok_or_else(|| "카탈로그 경로를 찾을 수 없습니다. PHOTO_CATALOG_PATH를 지정하세요.".into())
}

/// 제어 요청과 원본 완료를 저우선순위 썸네일·다음 파일보다 먼저 처리한다.
#[allow(clippy::too_many_arguments)]
fn run(
    path: PathBuf,
    session: bool,
    commands: Receiver<(u64, u64, u64, std::time::Instant, Command)>,
    thumbs: Receiver<ImageRequest>,
    cancel: &AtomicBool,
    export_cancel: &Arc<AtomicBool>,
    export_busy: &AtomicBool,
    stop: &Arc<AtomicBool>,
    epochs: &ImageEpochs,
    command_metrics: &std::sync::Mutex<super::metrics::Commands>,
    output: &Output,
) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut catalog = Catalog::open(&path).map_err(|e| e.to_string())?;
    let mut active_path = path.clone();
    super::mask_grids::set_catalog(Some(active_path.clone()));
    if let Some(backup) = catalog.migration_backup() {
        println!("카탈로그 이행 전 백업: {}", backup.display());
    }
    if session && let Some(checkpoint) = catalog.pending_import().map_err(|e| e.to_string())? {
        output.send(Event::ImportAvailable(checkpoint));
    }
    if session {
        publish_sources(&catalog, output);
    }
    let mut restored_workspace = false;
    let (mut batch_history_store, batch_history) = super::batch_history::Store::open(&path);
    if session {
        output.send(Event::BatchHistory {
            result: batch_history,
            fallback: None,
        });
    }
    let mut workspace_store = session.then(|| {
        let (store, state) = super::workspace::Store::open(&path);
        restored_workspace = matches!(&state, Ok(Some(_)));
        output.send(Event::Workspace(state.map(|state| state.map(Box::new))));
        store
    });
    let (mut user_store, user_state) = super::user_presets::Store::open(&path);
    if session {
        output.send(Event::UserPresets {
            requested: false,
            result: user_state,
        });
    }
    let mut workspace_pending = None;
    let mut images = image_tasks::Worker::new(&path, stop.clone(), output.wake.clone());
    let mut pending_images = image_tasks::Pending::default();
    let mut analysis = analysis_tasks::Worker::default();
    let mut sources = super::source_worker::Worker::new(
        epochs.sources.clone(),
        stop.clone(),
        output.wake.clone(),
    );
    let mut scan: Option<Scan> = None;
    let mut preparation: Option<Preparation> = None;
    let mut offset = 0;
    let mut filter = Filter::default();
    // 기본 목록은 세대 0이다. worker 시작 전에 들어온 UI 요청의 새 세대를 빌려 표시하지 않는다.
    let mut page_generation = 0;
    let mut resume_sync = true;
    // 가상 사본 열기: 그 원본 세대의 헤더 등록 뒤 마스터 대신 이 ID를 연다.
    let mut open_copy: Option<(u64, PhotoId)> = None;
    let mut xmp_tasks = xmp_tasks::Worker::default();
    let mut xmp_inventory = xmp_inventory::Worker::default();
    let mut xmp_apply = xmp_apply::Worker::default();
    let mut exports: Option<ExportJob> = None;
    let mut export_renderer: Option<super::render::ThumbnailRenderer> = None;
    if !restored_workspace {
        publish_page(
            &catalog,
            offset,
            &filter,
            page_generation,
            &epochs.pages,
            output,
        )?;
    }
    let mut source_report = std::time::Instant::now();
    let mut command_streak = 0_u8;
    while !stop.load(Ordering::Relaxed) {
        if let Some(reply) = sources.poll() {
            output.send(Event::SourceCache(sources.report()));
            if reply.generation == *epochs.sources.lock().unwrap() {
                let generation = reply.generation;
                let copy = open_copy
                    .as_ref()
                    .filter(|(g, _)| *g == generation)
                    .map(|(_, id)| id.clone());
                let result =
                    finish_source(&mut catalog, reply, &mut sources, output, copy.as_ref());
                if let Err(message) = result {
                    output.send(Event::OpenFailed {
                        generation,
                        message,
                    });
                }
            }
        }
        if let Some(progress) = sources.progress()
            && source_report.elapsed() >= std::time::Duration::from_millis(100)
        {
            output.send(Event::SourceProgress(progress));
            source_report = std::time::Instant::now();
        }
        if pending_images.receive(&thumbs, epochs) {
            (output.wake)();
        }
        if cancel.load(Ordering::Relaxed)
            && let Some(job) = preparation.take()
        {
            if images.background_id() == Some(job.id) {
                images.cancel();
            }
            output.send(job.progress(true));
        }
        if images.background_id().is_some_and(|id| {
            cancel.load(Ordering::Relaxed) || preparation.as_ref().is_none_or(|job| job.id != id)
        }) {
            images.cancel();
        }
        if let Some(mut reply) = images.poll() {
            let relevant = reply.job.current(epochs)
                && match reply.job.kind {
                    image_tasks::Kind::Background(id) => {
                        preparation.as_ref().is_some_and(|job| job.id == id)
                            && !cancel.load(Ordering::Relaxed)
                    }
                    _ => true,
                };
            if relevant {
                if let Err(error) = image_tasks::validate(&mut catalog, &reply.job.request.photo) {
                    images.discard();
                    reply.result = Err(error);
                }
                match reply.job.kind {
                    image_tasks::Kind::Background(id) => {
                        if let Some(job) = preparation.as_mut()
                            && !cancel.load(Ordering::Relaxed)
                            && job.accept(id, &reply.job.request.photo, reply.result.map(|_| ()))
                            && job.completed.is_multiple_of(8)
                        {
                            output.send(job.progress(false));
                        }
                    }
                    _ => {
                        if reply.job.current(epochs) {
                            publish_image(reply, output);
                        } else {
                            images.discard();
                        }
                    }
                }
            } else {
                images.discard();
            }
            (output.wake)();
        }
        if let Some(event) = xmp_inventory.poll() {
            output.send(event);
        }
        if let Some(event) = xmp_apply.advance(&mut catalog, epochs, output) {
            output.send(event);
            resume_sync = xmp_apply.resume_sync_allowed();
            publish_page(
                &catalog,
                offset,
                &filter,
                page_generation,
                &epochs.pages,
                output,
            )?;
        }
        if !xmp_apply.busy() {
            xmp_tasks.advance(&mut catalog, &mut resume_sync, output);
        }
        analysis.advance(&mut catalog, epochs, output);
        let image_report = images.report(&pending_images, sources.live_bytes(), exports.is_some());
        {
            let mut metrics = command_metrics.lock().unwrap();
            metrics.image(image_report);
            metrics.xmp(format!("{}{}", xmp_tasks.report(), xmp_apply.report()));
            metrics.analysis(analysis.report());
        }
        let command = if command_streak == 8 {
            None
        } else {
            match commands.try_recv() {
                Ok(command) => Some(command),
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => None,
            }
        };
        if let Some((source_generation, file_generation, analysis_generation, queued, command)) =
            command
        {
            command_streak += 1;
            let handling = std::time::Instant::now();
            let queue_ms = queued.elapsed().as_secs_f64() * 1000.;
            let measured_kind = match &command {
                Command::Page { .. } => Some(0),
                Command::Save(_) => Some(1),
                _ => None,
            };
            let command = match command {
                Command::ShutdownWorkspace { save, state } => {
                    workspace_pending = Some(state);
                    Command::Shutdown(save)
                }
                command => command,
            };
            let shutdown = matches!(command, Command::Shutdown(_));
            if shutdown {
                export_cancel.store(true, Ordering::Relaxed);
            }
            let operation = match &command {
                Command::Page { .. } => Operation::Page,
                Command::Sync { .. } => Operation::Sync,
                Command::Import(_) => Operation::Import,
                Command::Prepare | Command::VerifySources => Operation::Prepare,
                Command::Preview(_) => Operation::Page,
                _ => Operation::Edit,
            };
            let result = match command {
                Command::Sources => {
                    publish_sources(&catalog, output);
                    Ok(())
                }
                Command::LoadInfo(id) => {
                    let result = catalog.load(&id).map(|p| p.info).map_err(|e| e.to_string());
                    output.send(Event::Info { id, result });
                    Ok(())
                }
                Command::SetInfo(id, info) => {
                    let result = catalog.set_info(&id, &info).map_err(|e| e.to_string());
                    output.send(Event::InfoSaved(result));
                    Ok(())
                }
                Command::VirtualCopy { photo, spec } => {
                    let result = catalog
                        .load(&photo)
                        .and_then(|source| {
                            let spec = spec.map_or(source.spec, |s| *s);
                            catalog.create_virtual_copy(&photo, &spec)
                        })
                        .map_err(|e| e.to_string());
                    output.send(Event::VirtualCopyCreated(result));
                    publish_page(
                        &catalog,
                        offset,
                        &filter,
                        page_generation,
                        &epochs.pages,
                        output,
                    )
                }
                Command::Snapshot { photo, change } => {
                    let error = match change {
                        SnapshotChange::List => Ok(()),
                        SnapshotChange::Add { name, spec } => catalog
                            .add_snapshot(&photo, &name, spec.as_ref())
                            .map(|_| ()),
                        SnapshotChange::Rename { id, name } => {
                            catalog.rename_snapshot(&photo, id, &name)
                        }
                        SnapshotChange::Delete { id } => catalog.delete_snapshot(&photo, id),
                    }
                    .err()
                    .map(|e| e.to_string());
                    let rows = catalog.snapshots(&photo).map_err(|e| e.to_string());
                    output.send(Event::Snapshots { photo, rows, error });
                    Ok(())
                }
                Command::RenamePhoto { id, path, name } => {
                    let result = catalog
                        .rename_file(&id, &path, &name)
                        .map_err(|e| e.to_string());
                    output.send(Event::PhotoRenamed(result));
                    publish_page(
                        &catalog,
                        offset,
                        &filter,
                        page_generation,
                        &epochs.pages,
                        output,
                    )
                }
                Command::TrashPhotos(ids) => {
                    if scan.is_some() {
                        output.send(Event::PhotosTrashed(Err(
                            "가져오기가 끝난 뒤 삭제하세요.".into()
                        )));
                        Ok(())
                    } else {
                        let result = super::trash_delete::trash(&mut catalog, &ids);
                        output.send(Event::PhotosTrashed(result));
                        publish_sources(&catalog, output);
                        publish_page(
                            &catalog,
                            offset,
                            &filter,
                            page_generation,
                            &epochs.pages,
                            output,
                        )
                    }
                }
                Command::RemovePhotos(ids) => {
                    // 썸네일 준비는 없어진 사진을 실패로 세고 이어 가므로 막지 않는다.
                    if scan.is_some() {
                        output.send(Event::PhotosRemoved(Err(
                            "가져오기가 끝난 뒤 제거하세요.".into()
                        )));
                        Ok(())
                    } else {
                        let result = catalog.remove_photos(&ids).map_err(|e| e.to_string());
                        output.send(Event::PhotosRemoved(result));
                        publish_sources(&catalog, output);
                        publish_page(
                            &catalog,
                            offset,
                            &filter,
                            page_generation,
                            &epochs.pages,
                            output,
                        )
                    }
                }
                Command::Collection(change) => {
                    let outcome = change_collection(&mut catalog, change);
                    output.send(Event::CollectionChanged(outcome));
                    publish_sources(&catalog, output);
                    publish_page(
                        &catalog,
                        offset,
                        &filter,
                        page_generation,
                        &epochs.pages,
                        output,
                    )
                }
                Command::GlobalHistory => {
                    output.send(Event::GlobalHistory(super::global_history::review(
                        &catalog,
                    )));
                    Ok(())
                }
                Command::GlobalHistoryApply(rows) => {
                    let (rows, photos) = super::global_history::apply(&mut catalog, rows);
                    output.send(Event::GlobalHistoryApplied(rows, photos));
                    resume_sync = true;
                    Ok(())
                }
                Command::XmpScopeCheck { rebuild, request } => {
                    let result = catalog
                        .review_change_token()
                        .map_err(|error| error.to_string());
                    output.send(Event::XmpScopeChecked {
                        rebuild,
                        request,
                        result,
                    });
                    Ok(())
                }
                Command::IntegrityInspect { scope, full, keep } => {
                    // 파생 캐시 점검의 여러 읽기 사이에 이미지 작업이 쓰지 않도록 한다.
                    if scan.is_some() || preparation.is_some() || exports.is_some() || images.busy()
                    {
                        output.send(Event::IntegrityInspected(Err(
                            "진행 중인 가져오기/준비/출력/이미지를 마친 뒤 무결성을 점검하세요."
                                .into(),
                        )));
                        continue;
                    }
                    let result =
                        super::integrity::inspect(&catalog, &active_path, scope, full, &|| {
                            cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed)
                        })
                        .and_then(|mut report| {
                            let presets = user_store.raster_ids().map(|mut ids| {
                                ids.extend(keep);
                                ids
                            });
                            super::integrity::attach_mask_usage(&mut report, &catalog, presets)?;
                            Ok(report)
                        });
                    output.send(Event::IntegrityInspected(result));
                    Ok(())
                }
                Command::MaskRasterPrune { mut keep } => {
                    // 격자를 쓰는 저장·출력과 겹치지 않게 다른 작업이 끝난 뒤에만 지운다.
                    let result = if scan.is_some()
                        || preparation.is_some()
                        || exports.is_some()
                        || images.busy()
                    {
                        Err("진행 중인 가져오기/준비/출력/이미지를 마친 뒤 정리하세요.".into())
                    } else {
                        user_store.raster_ids().and_then(|ids| {
                            keep.extend(ids);
                            catalog
                                .prune_unreferenced_mask_rasters(&keep)
                                .map_err(|error| error.to_string())
                        })
                    };
                    output.send(Event::MaskRastersPruned(result));
                    Ok(())
                }
                Command::IntegrityVerify(report) => {
                    let result = super::integrity::verify_saved(&report, &catalog);
                    output.send(Event::IntegrityVerified(result));
                    Ok(())
                }
                Command::XmpRebuildInventory(scope) => {
                    if scan.is_some()
                        || preparation.is_some()
                        || exports.is_some()
                        || xmp_inventory.busy()
                        || xmp_apply.busy()
                    {
                        output.send(Event::XmpRebuildInventory(Err(
                            "진행 중인 가져오기/준비/출력을 마친 뒤 XMP 재구축을 계획하세요."
                                .into(),
                        )));
                        continue;
                    }
                    let snapshot = match &scope {
                        super::xmp_rebuild::Scope::Batch { after, limit } => catalog
                            .xmp_rebuild_batch(after.as_ref(), *limit)
                            .map(|(sources, page)| (sources, Some(page))),
                        super::xmp_rebuild::Scope::Selected(ids) => catalog
                            .xmp_rebuild_sources(Some(ids))
                            .map(|sources| (sources, None)),
                    };
                    match snapshot.map_err(|error| error.to_string()) {
                        Ok((sources, page)) => xmp_inventory.start(
                            xmp_inventory::Kind::Rebuild,
                            epochs,
                            file_generation,
                            stop.clone(),
                            output.wake.clone(),
                            move |cancelled| {
                                Event::XmpRebuildInventory(
                                    super::xmp_rebuild::inventory(sources, &cancelled).map(
                                        |mut review| {
                                            review.page = page;
                                            review
                                        },
                                    ),
                                )
                            },
                        ),
                        Err(error) => {
                            output.send(Event::XmpRebuildInventory(Err(error)));
                        }
                    }
                    Ok(())
                }
                Command::XmpRebuildApply(review) => {
                    if scan.is_some()
                        || preparation.is_some()
                        || exports.is_some()
                        || xmp_inventory.busy()
                        || xmp_apply.busy()
                    {
                        output.send(Event::XmpRebuildApplied(Err(
                            "진행 중인 파일 작업을 마친 뒤 XMP를 적용하세요.".into(),
                        )));
                        continue;
                    }
                    xmp_tasks.reset();
                    match xmp_apply.start(xmp_apply::Review::Rebuild(review), file_generation) {
                        Ok(()) => Ok(()),
                        Err(error) => {
                            output.send(Event::XmpRebuildApplied(Err(error)));
                            Ok(())
                        }
                    }
                }
                Command::BatchXmpInventory(scope) => {
                    if scan.is_some()
                        || preparation.is_some()
                        || exports.is_some()
                        || xmp_inventory.busy()
                        || xmp_apply.busy()
                    {
                        output.send(Event::BatchXmpInventory(Err(
                            "진행 중인 가져오기/준비/출력을 마친 뒤 XMP를 검토하세요.".into(),
                        )));
                        continue;
                    }
                    let snapshot = match &scope {
                        super::batch_xmp::Scope::Batch { after, limit } => catalog
                            .xmp_review_batch(after.as_ref(), *limit)
                            .map(|(sources, page)| (sources, Some(page))),
                        super::batch_xmp::Scope::Selected(ids) => catalog
                            .xmp_review_sources(Some(ids))
                            .map(|sources| (sources, None)),
                    };
                    match snapshot.map_err(|error| error.to_string()) {
                        Ok((sources, page)) => xmp_inventory.start(
                            xmp_inventory::Kind::Reconcile,
                            epochs,
                            file_generation,
                            stop.clone(),
                            output.wake.clone(),
                            move |cancelled| {
                                Event::BatchXmpInventory(
                                    super::batch_xmp::inventory(sources, &cancelled).map(
                                        |mut review| {
                                            review.page = page;
                                            review
                                        },
                                    ),
                                )
                            },
                        ),
                        Err(error) => {
                            output.send(Event::BatchXmpInventory(Err(error)));
                        }
                    }
                    Ok(())
                }
                Command::BatchXmpApply(review) => {
                    if scan.is_some()
                        || preparation.is_some()
                        || exports.is_some()
                        || xmp_inventory.busy()
                        || xmp_apply.busy()
                    {
                        output.send(Event::BatchXmpApplied(Err(
                            "진행 중인 파일 작업을 마친 뒤 XMP를 적용하세요.".into(),
                        )));
                        continue;
                    }
                    xmp_tasks.reset();
                    match xmp_apply.start(xmp_apply::Review::Reconcile(review), file_generation) {
                        Ok(()) => Ok(()),
                        Err(error) => {
                            output.send(Event::BatchXmpApplied(Err(error)));
                            Ok(())
                        }
                    }
                }
                Command::BatchRelinkInventory(scope) => {
                    if scan.is_some() || preparation.is_some() || exports.is_some() {
                        output.send(Event::BatchRelinkInventory(Err(
                            "진행 중인 가져오기/준비/출력을 마친 뒤 재연결을 검토하세요.".into(),
                        )));
                        continue;
                    }
                    let ids = match &scope {
                        super::batch_relink::Scope::AllOffline => None,
                        super::batch_relink::Scope::Selected(ids) => Some(ids.as_slice()),
                    };
                    let result = catalog
                        .relink_sources(ids)
                        .map(super::batch_relink::inventory)
                        .map_err(|error| error.to_string());
                    output.send(Event::BatchRelinkInventory(result));
                    Ok(())
                }
                Command::BatchRelinkPreview { inventory, mapping } => {
                    let result = if scan.is_some() || preparation.is_some() || exports.is_some() {
                        Err("진행 중인 가져오기/준비/출력을 마친 뒤 후보를 확인하세요.".into())
                    } else {
                        super::batch_relink::preview(inventory, mapping)
                    };
                    output.send(Event::BatchRelinkReview(result));
                    Ok(())
                }
                Command::BatchRelinkVerify(review) => {
                    if scan.is_some() || preparation.is_some() || exports.is_some() {
                        output.send(Event::BatchRelinkReview(Err(
                            "진행 중인 가져오기/준비/출력을 마친 뒤 내용을 확인하세요.".into(),
                        )));
                        continue;
                    }
                    let review = super::batch_relink::verify(review, &|| {
                        cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed)
                    });
                    output.send(Event::BatchRelinkReview(Ok(review)));
                    Ok(())
                }
                Command::BatchRelinkApply(review) => {
                    if scan.is_some() || preparation.is_some() || exports.is_some() {
                        output.send(Event::BatchRelinkApplied(Err(
                            "진행 중인 가져오기/준비/출력을 마친 뒤 재연결하세요.".into(),
                        )));
                        continue;
                    }
                    let proofs = review.proofs();
                    let result = catalog
                        .apply_relink_proofs(&proofs, || {
                            cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed)
                        })
                        .map(|photos| super::batch_relink::completed(review, photos))
                        .map_err(|error| error.to_string());
                    if result.is_ok() {
                        epochs.thumbnails.fetch_add(1, Ordering::Relaxed);
                        epochs.preview.fetch_add(1, Ordering::Relaxed);
                    }
                    output.send(Event::BatchRelinkApplied(result));
                    publish_page(
                        &catalog,
                        offset,
                        &filter,
                        page_generation,
                        &epochs.pages,
                        output,
                    )
                }
                Command::BundleCreate {
                    destination,
                    workspace,
                    selection,
                } => {
                    let result = if scan.is_some() || preparation.is_some() || exports.is_some() {
                        Err("진행 중인 가져오기/준비/출력을 마친 뒤 작업 묶음을 저장하세요.".into())
                    } else {
                        super::catalog_bundle::create(
                            &catalog,
                            &active_path,
                            &destination,
                            &workspace,
                            &user_store,
                            &batch_history_store,
                            selection,
                            || cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed),
                        )
                    };
                    output.send(Event::BundleCreated(result));
                    Ok(())
                }
                Command::BundleInspect(source) => {
                    let result = super::catalog_bundle::inspect(&source, || {
                        cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed)
                    });
                    output.send(Event::BundleInspected { source, result });
                    Ok(())
                }
                Command::BundleRestore {
                    source,
                    destination,
                    selection,
                } => {
                    if scan.is_some() || preparation.is_some() || exports.is_some() {
                        output.send(Event::BundleRestored(Err(
                            "진행 중인 가져오기/준비/출력을 마친 뒤 작업 묶음을 복원하세요.".into(),
                        )));
                        Ok(())
                    } else {
                        match super::catalog_bundle::restore(
                            &source,
                            &destination,
                            selection,
                            || cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed),
                        ) {
                            Ok(report) => {
                                let super::catalog_bundle::RestoreReport {
                                    catalog: restored_catalog,
                                    catalog_path,
                                    restored,
                                    diagnostics,
                                } = report;
                                sources.reset();
                                images.reset();
                                analysis.reset();
                                xmp_tasks.reset();
                                xmp_inventory.reset();
                                xmp_apply.reset();
                                catalog = restored_catalog;
                                active_path = catalog_path.clone();
                                super::mask_grids::set_catalog(Some(active_path.clone()));
                                let (store, user_state) =
                                    super::user_presets::Store::open(&catalog_path);
                                user_store = store;
                                let (store, history) =
                                    super::batch_history::Store::open(&catalog_path);
                                batch_history_store = store;
                                let workspace_state = if session {
                                    let (store, state) =
                                        super::workspace::Store::open(&catalog_path);
                                    workspace_store = Some(store);
                                    workspace_pending = None;
                                    Some(state)
                                } else {
                                    None
                                };
                                epochs.thumbnails.fetch_add(1, Ordering::Relaxed);
                                epochs.preview.fetch_add(1, Ordering::Relaxed);
                                page_generation =
                                    epochs.pages.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
                                images = image_tasks::Worker::new(
                                    &catalog_path,
                                    stop.clone(),
                                    output.wake.clone(),
                                );
                                pending_images = Default::default();
                                offset = 0;
                                filter = Filter::default();
                                resume_sync = false;
                                output.send(Event::BundleRestored(Ok((
                                    catalog_path.clone(),
                                    restored,
                                    diagnostics,
                                ))));
                                output.send(Event::UserPresets {
                                    requested: false,
                                    result: user_state,
                                });
                                output.send(Event::BatchHistory {
                                    result: history,
                                    fallback: None,
                                });
                                if let Some(state) = workspace_state {
                                    output.send(Event::Workspace(
                                        state.map(|state| state.map(Box::new)),
                                    ));
                                }
                                publish_page(
                                    &catalog,
                                    offset,
                                    &filter,
                                    page_generation,
                                    &epochs.pages,
                                    output,
                                )
                            }
                            Err(error) => {
                                output.send(Event::BundleRestored(Err(error)));
                                Ok(())
                            }
                        }
                    }
                }
                Command::BatchHistory(change) => {
                    output.send(Event::BatchHistory {
                        result: batch_history_store.change(change),
                        fallback: None,
                    });
                    Ok(())
                }
                Command::BatchHistoryLocate(ids) => {
                    let current_page: std::collections::HashSet<_> = catalog
                        .search(&filter, offset, PAGE_SIZE)
                        .map_err(|error| error.to_string())?
                        .photos
                        .into_iter()
                        .map(|photo| photo.id)
                        .collect();
                    let locations = ids
                        .into_iter()
                        .map(|id| {
                            let location = PhotoId::parse(&id)
                                .ok_or_else(|| "저장된 사진 ID가 잘못되었습니다.".to_string())
                                .and_then(|photo_id| catalog.load(&photo_id).map_err(|e| e.to_string()))
                                .and_then(|photo| {
                                    if !photo.online {
                                        Err("카탈로그에는 있지만 원본이 누락되어 재연결이 필요합니다.".into())
                                    } else {
                                        Ok(photo)
                                    }
                                })
                                .map(|photo| {
                                    if current_page.contains(&photo.id) {
                                        super::batch_history::Location::CurrentPage(photo.revision)
                                    } else {
                                        super::batch_history::Location::OutsidePage(photo.revision)
                                    }
                                })
                                .unwrap_or_else(super::batch_history::Location::Missing);
                            (id, location)
                        })
                        .collect();
                    output.send(Event::BatchHistoryLocations(locations));
                    Ok(())
                }
                Command::PresetTransfer(task) => {
                    output.send(Event::PresetTransfer(super::preset_transfer::run(
                        &mut user_store,
                        task,
                        stop,
                    )));
                    Ok(())
                }
                Command::UserPresets(change) => {
                    output.send(Event::UserPresets {
                        requested: true,
                        result: user_store.change(change),
                    });
                    Ok(())
                }
                Command::Replay(job) => {
                    let id = job.id;
                    let result = super::replay::run(&mut catalog, *job, stop);
                    output.send(Event::Replay { id, result });
                    Ok(())
                }
                Command::Reproduction {
                    photo,
                    destination,
                    report,
                } => {
                    save_reproduction(&mut catalog, &photo, &destination, &report, stop).map(|()| {
                        output.send(Event::Maintenance(format!(
                            "재현 기록 저장: {}",
                            destination.display()
                        )));
                    })
                }

                Command::PlanExport {
                    generation,
                    photos,
                    directory,
                    options,
                } => {
                    // 목록 사진에는 정보(제목·저작권 등)가 없다. 메타데이터를 넣을 때만 다시 읽는다(F4).
                    let photos = if options.metadata == super::export::MetadataScope::None {
                        photos
                    } else {
                        photos
                            .into_iter()
                            .map(|mut p| {
                                p.info = catalog.load(&p.id).ok().and_then(|live| live.info);
                                p
                            })
                            .collect()
                    };
                    output.send(Event::ExportPlan {
                        generation,
                        result: super::export::plan(photos, &directory, &options),
                    });
                    Ok(())
                }
                Command::ShutdownWorkspace { .. } => unreachable!("위에서 Shutdown으로 정규화"),
                Command::ClearSourceCache => {
                    analysis.reset();
                    sources.clear();
                    output.send(Event::SourceCache(sources.report()));
                    Ok(())
                }
                Command::CancelOpen => {
                    output.send(Event::OpenCancelled(source_generation));
                    Ok(())
                }
                Command::Resume(id) => {
                    let result = resume_photo(&mut catalog, &id).and_then(|photo| {
                        output.send(Event::SourceTarget {
                            generation: source_generation,
                            path: photo.path.clone(),
                        });
                        validate_source(&mut catalog, &photo)?;
                        sources.submit(
                            source_generation,
                            super::source_worker::Job::Decode(Box::new(photo)),
                        );
                        Ok(())
                    });
                    if let Err(message) = result {
                        output.send(Event::OpenFailed {
                            generation: source_generation,
                            message,
                        });
                    }
                    Ok(())
                }
                Command::ReviewExportRetry(items) => {
                    output.send(Event::ExportRetryReview(super::export_queue::review(
                        &mut catalog,
                        items,
                    )));
                    Ok(())
                }
                Command::Export(items) => {
                    use super::export_queue::{Row, Status};
                    let mut pending = VecDeque::new();
                    let mut rows = Vec::new();
                    for (index, item) in items.into_iter().enumerate() {
                        let status = match catalog.load(&item.photo.id) {
                            Ok(photo)
                                if photo.revision == item.photo.revision
                                    && photo.path == item.photo.path =>
                            {
                                pending.push_back((index, item.clone()));
                                Status::Pending
                            }
                            _ => Status::Failed(
                                "출력 요청 전 편집이나 원본 위치가 바뀌었습니다. 다시 검토하세요."
                                    .into(),
                            ),
                        };
                        rows.push(Row { item, status });
                    }
                    let job = ExportJob {
                        pending,
                        rows,
                        active: None,
                        renderer: export_renderer.take(),
                        started: std::time::Instant::now(),
                        last_report: std::time::Instant::now(),
                        last_detail: String::new(),
                    };
                    job.publish(output, false, sources.live_bytes());
                    exports = Some(job);
                    Ok(())
                }
                Command::ReviewBatch(job) => {
                    let generation = job.generation;
                    let result = super::batch_review::prepare(&catalog, job);
                    output.send(Event::BatchReview { generation, result });
                    Ok(())
                }
                Command::AutoSync { ids, before, after } => {
                    let (photos, failed, undo) =
                        super::auto_sync::save(&mut catalog, ids, &before, &after);
                    resume_sync = true;
                    output.send(Event::AutoSynced {
                        photos: photos.len(),
                        failed,
                        undo,
                    });
                    publish_page(
                        &catalog,
                        offset,
                        &filter,
                        page_generation,
                        &epochs.pages,
                        output,
                    )
                }
                Command::ReviewedBatch(review) if review.saves.len() > 100 => {
                    Err("한 번에 최대 100사진만 적용할 수 있습니다.".into())
                }
                Command::ReviewedBatch(review) => {
                    let history_source = review.source.clone();
                    let valid = match &review.source {
                        super::batch_review::Source::User { definition, .. } => {
                            user_store.contains(definition)
                        }
                        _ => true,
                    };
                    let (photos, failed, undo) = if valid {
                        batch_save(&mut catalog, review.saves, false)
                    } else {
                        (
                            vec![],
                            review
                                .saves
                                .into_iter()
                                .map(|s| super::batch_review::Failure {
                                    photo: s.photo,
                                    error: "사용자 정의가 바뀌었습니다. 목록에서 다시 선택하세요."
                                        .into(),
                                })
                                .collect(),
                            vec![],
                        )
                    };
                    resume_sync = true;
                    let entry = super::batch_history::Entry::completed(
                        Some(&history_source),
                        &photos,
                        &failed,
                    );
                    output.send(Event::Batch {
                        photos: photos.clone(),
                        failed: failed.clone(),
                        undo,
                    });
                    let history = batch_history_store.append(entry.clone());
                    output.send(Event::BatchHistory {
                        fallback: history.as_ref().err().map(|_| entry),
                        result: history,
                    });
                    publish_page(
                        &catalog,
                        offset,
                        &filter,
                        page_generation,
                        &epochs.pages,
                        output,
                    )
                }
                Command::Batch { saves, undoing } => {
                    if saves.len() > 100 {
                        Err("한 번에 최대 100사진만 적용할 수 있습니다.".into())
                    } else {
                        let (photos, failed, undo) = batch_save(&mut catalog, saves, undoing);
                        resume_sync = true;
                        let entry = undoing.then(|| {
                            super::batch_history::Entry::completed(None, &photos, &failed)
                        });
                        output.send(Event::Batch {
                            photos: photos.clone(),
                            failed: failed.clone(),
                            undo,
                        });
                        if let Some(entry) = entry {
                            let history = batch_history_store.append(entry.clone());
                            output.send(Event::BatchHistory {
                                fallback: history.as_ref().err().map(|_| entry),
                                result: history,
                            });
                        }
                        publish_page(
                            &catalog,
                            offset,
                            &filter,
                            page_generation,
                            &epochs.pages,
                            output,
                        )
                    }
                }
                Command::Histogram {
                    path,
                    frame,
                    spec,
                    generation,
                } => {
                    analysis.submit(
                        analysis_tasks::Job::Histogram {
                            path,
                            frame,
                            spec: Box::new(spec),
                            generation,
                        },
                        source_generation,
                        analysis_generation,
                        output,
                    );
                    Ok(())
                }
                Command::Backup(destination) => catalog
                    .backup(&destination)
                    .map_err(|e| e.to_string())
                    .map(|()| {
                        output.send(Event::Maintenance(format!(
                            "카탈로그 백업 완료: {}",
                            destination.display()
                        )));
                    }),
                Command::Restore {
                    source,
                    destination,
                } => {
                    if scan.is_some() || preparation.is_some() || exports.is_some() {
                        Err("진행 중인 가져오기/준비를 마친 뒤 복원하세요.".into())
                    } else {
                        Catalog::restore_backup(&source, &destination)
                            .map_err(|e| e.to_string())
                            .and_then(|restored| {
                                sources.reset();
                                images.reset();
                                analysis.reset();
                                xmp_tasks.reset();
                                xmp_inventory.reset();
                                xmp_apply.reset();
                                catalog = restored;
                                active_path = destination.clone();
                                super::mask_grids::set_catalog(Some(active_path.clone()));
                                let (store, result) =
                                    super::user_presets::Store::open(&destination);
                                user_store = store;
                                let (store, history) =
                                    super::batch_history::Store::open_restored(&destination);
                                batch_history_store = store;
                                if session {
                                    let (store, _) = super::workspace::Store::open(&destination);
                                    workspace_store = Some(store);
                                    workspace_pending = None;
                                }
                                // 이전 카탈로그 요청과 텍스처는 새 카탈로그에 반영하지 않는다.
                                epochs.thumbnails.fetch_add(1, Ordering::Relaxed);
                                epochs.preview.fetch_add(1, Ordering::Relaxed);
                                page_generation =
                                    epochs.pages.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
                                images = image_tasks::Worker::new(
                                    &destination,
                                    stop.clone(),
                                    output.wake.clone(),
                                );
                                pending_images = Default::default();
                                offset = 0;
                                filter = Filter::default();
                                // 복원 직후 과거 pending을 외부 XMP에 자동 기록하지 않는다.
                                resume_sync = false;
                                output.send(Event::Restored(destination));
                                output.send(Event::UserPresets {
                                    requested: false,
                                    result,
                                });
                                output.send(Event::BatchHistory {
                                    result: history,
                                    fallback: None,
                                });
                                publish_page(
                                    &catalog,
                                    offset,
                                    &filter,
                                    page_generation,
                                    &epochs.pages,
                                    output,
                                )
                            })
                    }
                }
                Command::VerifySources => {
                    if scan.is_some() || preparation.is_some() || exports.is_some() {
                        Err("진행 중인 작업을 마친 뒤 원본을 확인하세요.".into())
                    } else {
                        let mut job = Preparation::new(catalog.count().map_err(|e| e.to_string())?);
                        job.verifying = true;
                        output.send(job.progress(false));
                        preparation = Some(job);
                        Ok(())
                    }
                }
                Command::Relink { photo, candidate } => {
                    if scan.is_some() || preparation.is_some() || exports.is_some() {
                        Err("진행 중인 작업을 마친 뒤 재연결하세요.".into())
                    } else {
                        catalog
                            .relink(&photo.id, &photo.path, &candidate, || {
                                cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed)
                            })
                            .map_err(|e| e.to_string())
                            .and_then(|photo| {
                                output.send(Event::Saved(photo));
                                publish_page(
                                    &catalog,
                                    offset,
                                    &filter,
                                    page_generation,
                                    &epochs.pages,
                                    output,
                                )
                            })
                    }
                }
                Command::ReviewXmp(id) => {
                    catalog
                        .load(&id)
                        .map_err(|e| e.to_string())
                        .and_then(|photo| {
                            let bytes =
                                photo_catalog::read_sidecar(&photo.path.with_extension("xmp"))?;
                            output.send(Event::XmpReview { photo, bytes });
                            Ok(())
                        })
                }
                Command::ResolveXmp {
                    photo,
                    reviewed,
                    choice,
                } => catalog
                    .resolve_xmp(&photo.id, photo.revision, reviewed.as_deref(), choice)
                    .map_err(|e| e.to_string())
                    .map(|updated| {
                        output.send(Event::Saved(updated.clone()));
                        if choice == photo_catalog::XmpChoice::Catalog {
                            resume_sync = true;
                        }
                    }),
                Command::Page {
                    generation,
                    offset: page,
                    filter: query,
                } => {
                    if generation != epochs.pages.load(Ordering::Relaxed) {
                        Ok(())
                    } else {
                        page_generation = generation;
                        offset = page;
                        filter = query;
                        publish_page(
                            &catalog,
                            offset,
                            &filter,
                            page_generation,
                            &epochs.pages,
                            output,
                        )
                    }
                }
                Command::Sync { id, revision } => catalog
                    .retry_xmp(&id, revision)
                    .map_err(|error| error.to_string())
                    .map(|()| {
                        resume_sync = true;
                    }),
                Command::Prepare => {
                    if scan.is_some() {
                        Err("폴더 가져오기가 끝나면 썸네일을 준비합니다.".into())
                    } else if !images.cache_available() {
                        Err("디스크 캐시를 사용할 수 없어 전체 준비를 보류합니다.".into())
                    } else {
                        preparation = Some(Preparation::new(
                            catalog.count().map_err(|e| e.to_string())?,
                        ));
                        output.send(preparation.as_ref().unwrap().progress(false));
                        Ok(())
                    }
                }
                Command::Import(folder) => {
                    if scan.is_some() {
                        Err("이미 가져오는 중입니다.".into())
                    } else {
                        match catalog
                            .start_import(&folder)
                            .map_err(|error| error.to_string())
                            .and_then(Scan::new)
                        {
                            Ok(mut job) => {
                                job.start_input();
                                if let Some(previous) = preparation.take() {
                                    output.send(previous.progress(true));
                                }
                                output.send(job.progress(false, false));
                                publish_sources(&catalog, output);
                                scan = Some(job);
                                Ok(())
                            }
                            Err(e) => Err(e),
                        }
                    }
                }
                Command::Shutdown(save) => {
                    if let Some(save) = save {
                        save_edit(&mut catalog, save).map(|photo| {
                            output.send(Event::Saved(photo.clone()));
                            resume_sync = true;
                        })
                    } else {
                        Ok(())
                    }
                }
                Command::Save(save) => save_edit(&mut catalog, save).map(|photo| {
                    output.send(Event::Saved(photo.clone()));
                    resume_sync = true;
                }),
                Command::Preview(request) => {
                    if request.generation == epochs.preview.load(Ordering::Relaxed) {
                        pending_images.preview(request);
                    }
                    Ok(())
                }
                Command::Open { path, photo, save } => {
                    prepare_open(&mut catalog, &path, save, output).map(|()| {
                        resume_sync = true;
                        open_copy = photo.map(|id| (source_generation, id));
                        sources.submit(source_generation, super::source_worker::Job::Header(path));
                    })
                }
                Command::MatchCamera {
                    generation,
                    photo,
                    frame,
                } => {
                    if validate_source(&mut catalog, &photo).is_ok()
                        && catalog.load(&photo.id).is_ok_and(|live| {
                            live.revision == photo.revision
                                && live.path == photo.path
                                && live.online
                        })
                    {
                        analysis.submit(
                            analysis_tasks::Job::Camera {
                                generation,
                                photo: Box::new(photo),
                                frame,
                            },
                            source_generation,
                            analysis_generation,
                            output,
                        );
                    } else {
                        output.send(Event::CameraMatched {
                            generation,
                            id: photo.id,
                            revision: photo.revision,
                            result: Err("현재 정본 사진을 다시 확인하세요.".into()),
                        });
                    }
                    Ok(())
                }
            };
            if let Some(kind) = measured_kind {
                command_metrics.lock().unwrap().record(
                    kind,
                    queue_ms,
                    handling.elapsed().as_secs_f64() * 1000.,
                    result.is_ok(),
                );
            }
            match result {
                Err(error) if error == super::source_cache::CANCELLED => {
                    output.send(Event::SourceCache(sources.report()));
                }
                Err(error) => {
                    sources.clear();
                    output.send(Event::SourceCache(sources.report()));
                    output.send(Event::Error {
                        message: error,
                        operation,
                    });
                }
                Ok(()) if shutdown => {
                    if let (Some(store), Some(state)) =
                        (&mut workspace_store, workspace_pending.take())
                        && let Err(error) = store.save(&state)
                    {
                        // UI 편의 상태 실패는 정본 커밋을 되돌리거나 종료를 막지 않는다.
                        eprintln!("작업 공간 저장 실패 (편집 DB 저장 완료): {error}");
                        output.send(Event::Workspace(Err(error)));
                    }
                    sources.reset();
                    images.reset();
                    analysis.reset();
                    xmp_tasks.reset();
                    xmp_inventory.reset();
                    xmp_apply.reset();
                    {
                        let mut metrics = command_metrics.lock().unwrap();
                        metrics.xmp(format!("{}{}", xmp_tasks.report(), xmp_apply.report()));
                        metrics.analysis(analysis.report());
                    }
                    drop(exports);
                    drop(export_renderer);
                    drop(scan);
                    drop(catalog);
                    drop(images);
                    output.send(Event::Stopped);
                    return Ok(());
                }
                Ok(()) => {}
            }
            continue;
        }
        command_streak = 0;
        if let Some(job) = scan.as_mut() {
            let mut canceled = cancel.load(Ordering::Relaxed);
            let input = job.input.as_mut().unwrap();
            let next = if canceled {
                input.cancel();
                job.pending.clear();
                job.processed = job.imported.saturating_add(job.failed);
                if input.finished() { Some(None) } else { None }
            } else {
                match input.poll() {
                    Ok(import_tasks::Reply::Discovered(total)) => {
                        job.discovered = total;
                        job.discovering = false;
                        output.send(job.progress(false, false));
                        None
                    }
                    Ok(import_tasks::Reply::Input(result)) => {
                        Some(Some(result.map(|value| *value)))
                    }
                    Err(TryRecvError::Empty) => None,
                    Ok(import_tasks::Reply::Finished) => Some(None),
                    Err(TryRecvError::Disconnected) => {
                        canceled = true;
                        job.last_error = Some(
                            "입력 작업자가 비정상 종료했습니다. 가져오기를 재개하세요.".into(),
                        );
                        job.pending.clear();
                        job.processed = job.imported.saturating_add(job.failed);
                        Some(None)
                    }
                }
            };
            if let Some(next) = next {
                match next {
                    Some(Ok(request)) => {
                        job.processed = job.processed.saturating_add(1);
                        job.pending.push(request);
                        if job.pending.len() == REGISTER_CHUNK_LIMIT {
                            flush_import(&mut catalog, job)?;
                        }
                    }
                    Some(Err(e)) => {
                        job.processed = job.processed.saturating_add(1);
                        job.failed = job.failed.saturating_add(1);
                        job.last_error = Some(e);
                    }
                    None => {
                        flush_import(&mut catalog, job)?;
                        catalog
                            .update_import(
                                &job.root,
                                u64::from(job.processed),
                                u64::from(job.imported),
                                u64::from(job.failed),
                                (!job.discovering).then_some(u64::from(job.discovered)),
                                job.last_error.as_deref(),
                            )
                            .map_err(|error| error.to_string())?;
                        if !canceled {
                            catalog
                                .finish_import(&job.root)
                                .map_err(|error| error.to_string())?;
                        }
                        refresh_import_wal(&catalog, job);
                        output.send(job.progress(true, canceled));
                        publish_sources(&catalog, output);
                        scan = None;
                        if !canceled && images.cache_available() {
                            preparation = Some(Preparation::new(
                                catalog.count().map_err(|e| e.to_string())?,
                            ));
                            output.send(preparation.as_ref().unwrap().progress(false));
                        }
                        publish_page(
                            &catalog,
                            offset,
                            &filter,
                            page_generation,
                            &epochs.pages,
                            output,
                        )?;
                        continue;
                    }
                }
                if job.processed.is_multiple_of(8) {
                    catalog
                        .update_import(
                            &job.root,
                            u64::from(job.processed),
                            u64::from(job.imported),
                            u64::from(job.failed),
                            (!job.discovering).then_some(u64::from(job.discovered)),
                            job.last_error.as_deref(),
                        )
                        .map_err(|error| error.to_string())?;
                    if !output.send(job.progress(false, false)) {
                        break;
                    }
                    publish_page(
                        &catalog,
                        offset,
                        &filter,
                        page_generation,
                        &epochs.pages,
                        output,
                    )?;
                }
            }
        }
        if let Some(job) = exports.as_mut() {
            use super::export_queue::Status;
            if job
                .active
                .as_ref()
                .is_some_and(|task| task.handle.as_ref().unwrap().is_finished())
            {
                let mut task = job.active.take().unwrap();
                let index = task.index;
                job.last_detail = task.telemetry.lock().unwrap().report();
                let result = task.handle.take().unwrap().join();
                job.rows[index].status = match result {
                    Ok((result, renderer)) => {
                        job.renderer = Some(renderer);
                        match result {
                            Ok(()) => Status::Succeeded,
                            Err(error)
                                if export_cancel.load(Ordering::Relaxed)
                                    && (error.contains("취소")
                                        || error == super::source_cache::CANCELLED) =>
                            {
                                Status::Canceled
                            }
                            Err(error) => Status::Failed(error),
                        }
                    }
                    Err(_) => Status::Failed("출력 작업자가 비정상 종료했습니다.".into()),
                };
                job.publish(output, false, sources.live_bytes());
            }
            if job.active.is_none() {
                if export_cancel.load(Ordering::Relaxed) || job.pending.is_empty() {
                    for (index, _) in job.pending.drain(..) {
                        job.rows[index].status = Status::Canceled;
                    }
                    export_busy.store(false, Ordering::Release);
                    export_renderer = job.renderer.take();
                    job.publish(output, true, sources.live_bytes());
                    exports = None;
                } else if let Some((index, item)) = job.pending.pop_front() {
                    sources.clear();
                    output.send(Event::SourceCache(sources.report()));
                    match prepare_export(&mut catalog, &item) {
                        Ok(stamp) => {
                            let renderer = job.renderer.take().unwrap_or_default();
                            job.rows[index].status = Status::Running;
                            job.active = Some(ExportTask::start(
                                index,
                                item,
                                stamp,
                                renderer,
                                export_cancel.clone(),
                                output.wake.clone(),
                            ));
                        }
                        Err(error) => job.rows[index].status = Status::Failed(error),
                    }
                    job.publish(output, false, sources.live_bytes());
                }
            }
            if let Some(job) = exports.as_mut()
                && job.last_report.elapsed() >= std::time::Duration::from_millis(250)
            {
                output.send(Event::Workload(job.workload(sources.live_bytes())));
                job.last_report = std::time::Instant::now();
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            continue;
        }
        if sources.busy() {
            std::thread::sleep(std::time::Duration::from_millis(2));
            continue;
        }
        if images.busy() {
            std::thread::park_timeout(std::time::Duration::from_millis(2));
            continue;
        }
        if !pending_images.background_turn(&preparation)
            && let Some(job) = pending_images.next()
        {
            if let Err(error) = image_tasks::validate(&mut catalog, &job.request.photo) {
                publish_image(
                    image_tasks::Reply {
                        job,
                        result: Err(error),
                    },
                    output,
                );
            } else {
                let epoch = if job.kind == image_tasks::Kind::Preview {
                    epochs.preview.clone()
                } else {
                    epochs.thumbnails.clone()
                };
                images.start(job, epoch);
            }
            continue;
        }
        if scan.is_some() {
            std::thread::park_timeout(std::time::Duration::from_millis(2));
        } else if let Some(job) = preparation.as_mut() {
            if cancel.load(Ordering::Relaxed) || (!job.verifying && !images.cache_available()) {
                if !cancel.load(Ordering::Relaxed) {
                    job.last_error =
                        Some("디스크 캐시를 사용할 수 없어 전체 준비를 중지했습니다.".into());
                }
                output.send(job.progress(true));
                preparation = None;
                continue;
            }
            pending_images.background_started();
            match job.next(&catalog) {
                Ok(Some(photo)) => {
                    let result = if job.verifying {
                        catalog
                            .verify_source(&photo.id, || {
                                cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed)
                            })
                            .map_err(|e| e.to_string())
                            .and_then(|status| {
                                if status == photo_catalog::SourceStatus::Online {
                                    Ok(())
                                } else {
                                    Err(format!("원본 상태: {status:?}"))
                                }
                            })
                    } else {
                        match image_tasks::validate(&mut catalog, &photo) {
                            Err(error) => Err(error),
                            Ok(()) => {
                                job.waiting = true;
                                images.start(
                                    image_tasks::Job {
                                        request: ImageRequest {
                                            photo,
                                            generation: 0,
                                            deliver: false,
                                            render: false,
                                        },
                                        kind: image_tasks::Kind::Background(job.id),
                                    },
                                    epochs.thumbnails.clone(),
                                );
                                continue;
                            }
                        }
                    };
                    job.complete(&photo, result);
                    if job.completed.is_multiple_of(8) {
                        output.send(job.progress(false));
                    }
                }
                Ok(None) => {
                    output.send(job.progress(true));
                    let verifying = job.verifying;
                    preparation = None;
                    if verifying {
                        publish_page(
                            &catalog,
                            offset,
                            &filter,
                            page_generation,
                            &epochs.pages,
                            output,
                        )?;
                    }
                }
                Err(error) => {
                    output.send(Event::Error {
                        message: error,
                        operation: Operation::Prepare,
                    });
                    output.send(job.progress(true));
                    preparation = None;
                }
            }
        } else if !xmp_apply.busy() || xmp_apply.waiting() {
            // 유휴 재확인 주기는 10ms다. OS 스케줄링·파일 작업·이벤트 소비를 포함한 입력 지연 상한은 아니다.
            std::thread::park_timeout(std::time::Duration::from_millis(10));
        }
    }
    Ok(())
}

/// 결과를 요청 세대에 연결하며 오류도 요청 대기를 끝낼 수 있도록 전달한다.
fn publish_image(reply: image_tasks::Reply, output: &Output) {
    let image_tasks::Reply { job, result } = reply;
    if job.kind == image_tasks::Kind::Preview {
        output.send(Event::Preview {
            request: job.request,
            result: result.map(|(image, _)| image),
        });
    } else if job.request.deliver {
        output.send(Event::Thumbnail {
            generation: job.request.generation,
            id: job.request.photo.id,
            revision: job.request.photo.revision,
            cache_hit: result.as_ref().is_ok_and(|(_, hit)| *hit),
            result: result.map(|(image, _)| image),
        });
    }
}

/// 카탈로그별 파생 캐시를 분리하며 실패해도 정본 작업은 계속한다.
fn open_caches(path: &Path) -> (Option<Cache>, Option<Cache>) {
    let mut thumb = path.as_os_str().to_os_string();
    thumb.push(".thumb-cache.sqlite");
    let mut preview = path.as_os_str().to_os_string();
    preview.push(".preview-cache.sqlite");
    let cache = Cache::open(Path::new(&thumb), DISK_BUDGET)
        .map_err(|e| eprintln!("썸네일 캐시 비활성: {e}"))
        .ok();
    let previews = Cache::open_preview(Path::new(&preview))
        .map_err(|e| eprintln!("큰 프리뷰 캐시 비활성: {e}"))
        .ok();
    (cache, previews)
}

/// 목록 조회는 파일 접근을 수반하지 않으며 한 페이지로 제한된다.
/// 소스 패널 목록을 읽어 보낸다. 실패는 목록 이벤트의 오류로만 알린다.
fn publish_sources(catalog: &Catalog, output: &Output) {
    output.send(Event::Sources(
        catalog.sources().map_err(|error| error.to_string()),
    ));
}

/// 컬렉션 변경을 적용하고 사용자에게 보일 결과 문구를 만든다.
fn change_collection(catalog: &mut Catalog, change: CollectionChange) -> Result<String, String> {
    let error = |e: photo_catalog::CatalogError| e.to_string();
    match change {
        CollectionChange::Create { name, photos } => {
            let id = catalog.create_collection(&name).map_err(error)?;
            let added = catalog.add_to_collection(id, &photos).map_err(error)?;
            Ok(format!(
                "컬렉션 '{}'을 만들었습니다 · {added}장",
                name.trim()
            ))
        }
        CollectionChange::Rename { id, name } => {
            catalog.rename_collection(id, &name).map_err(error)?;
            Ok(format!("컬렉션 이름을 '{}'(으)로 바꿨습니다", name.trim()))
        }
        CollectionChange::Delete(id) => {
            catalog.delete_collection(id).map_err(error)?;
            Ok("컬렉션을 지웠습니다 · 사진과 보정은 그대로입니다".into())
        }
        CollectionChange::Add { id, photos } => {
            let total = photos.len();
            let added = catalog.add_to_collection(id, &photos).map_err(error)?;
            Ok(format!(
                "컬렉션에 {added}장을 넣었습니다{}",
                if added < total as u64 {
                    format!(" · 이미 있던 {}장 제외", total as u64 - added)
                } else {
                    String::new()
                }
            ))
        }
        CollectionChange::Toggle { id, photos } => {
            let (added, removed) = catalog.toggle_in_collection(id, &photos).map_err(error)?;
            Ok(match (added, removed) {
                (a, 0) => format!("빠른 컬렉션에 {a}장을 넣었습니다"),
                (0, r) => format!("빠른 컬렉션에서 {r}장을 뺐습니다"),
                (a, r) => format!("빠른 컬렉션: {a}장 넣음 · {r}장 뺌"),
            })
        }
        CollectionChange::CreateSmart { name, filter } => {
            catalog
                .create_smart_collection(&name, &filter)
                .map_err(error)?;
            Ok(format!("스마트 컬렉션 '{}'을 저장했습니다", name.trim()))
        }
        CollectionChange::DeleteSmart(id) => {
            catalog.delete_smart_collection(id).map_err(error)?;
            Ok("스마트 컬렉션을 지웠습니다 · 사진은 그대로입니다".into())
        }
        CollectionChange::Clear(id) => {
            let removed = catalog.clear_collection(id).map_err(error)?;
            Ok(format!(
                "{removed}장을 비웠습니다 · 사진은 카탈로그에 남습니다"
            ))
        }
        CollectionChange::Remove { id, photos } => {
            let removed = catalog.remove_from_collection(id, &photos).map_err(error)?;
            Ok(format!(
                "컬렉션에서 {removed}장을 뺐습니다 · 사진은 카탈로그에 남습니다"
            ))
        }
    }
}

fn publish_page(
    catalog: &Catalog,
    offset: u32,
    filter: &Filter,
    generation: u64,
    latest: &AtomicU64,
    output: &Output,
) -> Result<(), String> {
    if generation != latest.load(Ordering::Relaxed) {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let mut page = catalog
        .search(filter, offset, PAGE_SIZE)
        .map_err(|e| e.to_string())?;
    let offset = if offset > 0 && u64::from(offset) >= page.total {
        let last =
            (page.total.saturating_sub(1) / u64::from(PAGE_SIZE) * u64::from(PAGE_SIZE)) as u32;
        page = catalog
            .search(filter, last, PAGE_SIZE)
            .map_err(|e| e.to_string())?;
        last
    } else {
        offset
    };
    if generation != latest.load(Ordering::Relaxed) {
        return Ok(());
    }
    output.send(Event::Page {
        generation,
        filter: filter.clone(),
        offset,
        total: page.total,
        photos: page.photos,
        query_ms: started.elapsed().as_secs_f64() * 1000.0,
    });
    Ok(())
}

/// 저장 실패는 사진 전환보다 먼저 반환해 이전 사진의 미저장 값을 유지한다.
fn save_edit(catalog: &mut Catalog, save: Save) -> Result<Photo, String> {
    catalog
        .save_with_journal(
            &save.photo.id,
            save.photo.revision,
            &save.spec,
            &save.selection,
            save.journal.as_ref(),
            save.operation.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    catalog.load(&save.photo.id).map_err(|e| e.to_string())
}

/// UI 상태의 ID를 정본에서 찾는다. 오래된 경로로 새 사진을 등록하지 않는다.
fn resume_photo(catalog: &mut Catalog, id: &str) -> Result<Photo, String> {
    let id = PhotoId::parse(id).ok_or("저장된 사진 ID가 유효하지 않습니다.")?;
    let photo = catalog
        .load(&id)
        .map_err(|e| format!("작업 재개를 건너뜁니다: {e}"))?;
    Ok(photo)
}

/// 선행 정본 저장은 writer에서 끝낸 뒤에만 원본 작업을 접수한다.
fn prepare_open(
    catalog: &mut Catalog,
    path: &Path,
    save: Option<Save>,
    output: &Output,
) -> Result<(), String> {
    super::validate_raw_input(path)?;
    if let Some(save) = save {
        let saved = save_edit(catalog, save)?;
        output.send(Event::Saved(saved.clone()));
    }
    Ok(())
}

/// 경로로 등록·조회한 마스터 대신 요청한 가상 사본을 고른다. 같은 원본을 공유할 때만 바꾼다.
fn resolve_copy(catalog: &Catalog, master: Photo, copy: Option<&PhotoId>) -> Result<Photo, String> {
    let Some(id) = copy.filter(|id| **id != master.id) else {
        return Ok(master);
    };
    let chosen = catalog.load(id).map_err(|e| e.to_string())?;
    if chosen.path != master.path {
        return Err("가상 사본의 원본 연결이 바뀌었습니다. 목록을 새로 고치세요.".into());
    }
    Ok(chosen)
}

/// worker가 준비한 헤더/XMP를 정본에 최초 한 번만 적용한다.
fn register_source(catalog: &mut Catalog, request: Registration) -> Result<Photo, String> {
    let photo = catalog
        .register(&request.path, &request.metadata)
        .map_err(|e| e.to_string())?;
    if photo.revision != 0 {
        return Ok(photo);
    }
    let seed = request.initial.ok_or("원본 초기 편집 입력이 없습니다.")?;
    if let Some(info) = &seed.info {
        catalog
            .import_info(&photo.id, info)
            .map_err(|e| e.to_string())?;
    }
    catalog
        .initialize_state(
            &photo.id,
            &seed.spec,
            &seed.selection,
            seed.baseline.as_deref(),
            seed.warning.as_deref(),
        )
        .map_err(|e| e.to_string())
}

/// I/O 결과를 최신 카탈로그에 연결하며 최신 편집 revision을 센서와 결합한다.
fn finish_source(
    catalog: &mut Catalog,
    reply: super::source_worker::Reply,
    sources: &mut super::source_worker::Worker,
    output: &Output,
    copy: Option<&PhotoId>,
) -> Result<(), String> {
    use super::source_worker::{Job, Prepared, stamp};
    match reply.result? {
        Prepared::Header(request, before) => {
            if stamp(&request.path)? != before {
                return Err("등록 전 원본이 바뀌었습니다.".into());
            }
            let master = register_source(catalog, request)?;
            let photo = resolve_copy(catalog, master, copy)?;
            sources.submit(reply.generation, Job::Decode(Box::new(photo)));
        }
        Prepared::Frame(previous, frame, before) => {
            let photo = catalog.load(&previous.id).map_err(|e| e.to_string())?;
            if photo.path != previous.path || stamp(&photo.path)? != before {
                return Err("원본 준비 중 사진 연결이 바뀌었습니다.".into());
            }
            validate_source(catalog, &photo)?;
            output.send(Event::Opened {
                generation: reply.generation,
                photo,
                frame,
            });
        }
    }
    Ok(())
}

/// 중립 센서 출력과 카메라 JPEG를 비교한다. 선택 요청에만 실행하며 정본 편집은 바꾸지 않는다.
fn match_camera_input(
    renderer: &mut super::render::ThumbnailRenderer,
    photo: &Photo,
    frame: Arc<RawFrame>,
) -> Result<photo_core::camera_look::LookEstimate, String> {
    let before = super::source_worker::stamp(&photo.path)?;
    let camera = match image(&photo.path, None, 512)? {
        Thumb::Camera(pixels) => pixels,
        _ => return Err("이 사진에서 사용할 수 있는 카메라 JPEG를 찾지 못했습니다.".into()),
    };
    let source = renderer.finish_sized(
        Thumb::Sensor {
            frame,
            spec: EditSpec::neutral(),
        },
        512,
    )?;
    let a = source.width as f32 / source.height as f32;
    let b = camera.width as f32 / camera.height as f32;
    if (a / b - 1.0).abs() > 0.02 {
        return Err("카메라 JPEG와 RAW의 구도가 달라 색감을 맞추지 않았습니다.".into());
    }
    let height = ((128.0 / a).round() as usize).clamp(16, 512);
    let source = look_samples(source.width, source.height, &source.rgba, 128, height)?;
    let reference = look_samples(camera.width, camera.height, &camera.rgba, 128, height)?;
    let result = photo_core::camera_look::estimate(&source, &reference, 128)
        .ok_or("안정적인 색감 보정을 찾지 못했습니다. 기존 보정은 유지합니다.")?;
    if super::source_worker::stamp(&photo.path)? != before {
        return Err("분석 중 원본이 바뀌었습니다.".into());
    }
    Ok(result)
}

/// 방향 적용 RGBA8를 같은 격자로 면적 평균한다. 작은 위치·해상도 차이의 영향을 줄인다.
fn look_samples(
    width: u32,
    height: u32,
    rgba: &[u8],
    out_w: usize,
    out_h: usize,
) -> Result<Vec<[u8; 3]>, String> {
    let (w, h) = (width as usize, height as usize);
    if w == 0
        || h == 0
        || out_w == 0
        || out_h == 0
        || out_w * out_h > 65536
        || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(rgba.len())
    {
        return Err("색감 비교 이미지의 크기가 잘못되었습니다.".into());
    }
    let mut result = Vec::with_capacity(out_w * out_h);
    for y in 0..out_h {
        for x in 0..out_w {
            let (x0, y0) = (x * w / out_w, y * h / out_h);
            let (x1, y1) = (
                ((x + 1) * w / out_w).max(x0 + 1).min(w),
                ((y + 1) * h / out_h).max(y0 + 1).min(h),
            );
            let mut sum = [0u64; 3];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    for c in 0..3 {
                        sum[c] += u64::from(rgba[(sy * w + sx) * 4 + c]);
                    }
                }
            }
            let count = ((x1 - x0) * (y1 - y0)) as u64;
            result.push(std::array::from_fn(|c| {
                ((sum[c] + count / 2) / count) as u8
            }));
        }
    }
    Ok(result)
}

/// 썸네일과 큰 프리뷰는 같은 원본/편집 검증을 사용하되 캐시와 출력 크기를 분리한다.
#[cfg(test)]
fn prepare_image(
    catalog: &mut Catalog,
    cache: &mut Option<Cache>,
    renderer: &mut super::render::ThumbnailRenderer,
    photo: &Photo,
    edge: u32,
) -> Result<CachedImage, String> {
    prepare_image_observed(catalog, cache, renderer, photo, edge).map(|(image, _)| image)
}

/// 원본 검증·캐시·현상을 수행하고 제한 진단용 hit 여부를 함께 돌려준다.
#[cfg(test)]
fn prepare_image_observed(
    catalog: &mut Catalog,
    cache: &mut Option<Cache>,
    renderer: &mut super::render::ThumbnailRenderer,
    photo: &Photo,
    edge: u32,
) -> Result<(CachedImage, bool), String> {
    let (thumb, key) = if edge == THUMB_EDGE {
        cached_thumbnail(catalog, cache, photo)
    } else {
        cached_image(catalog, cache, photo, edge)
    };
    let thumb = thumb?;
    let cache_hit = matches!(thumb, Thumb::Cached(_));
    let image = if edge == THUMB_EDGE {
        renderer.finish(thumb)?
    } else {
        renderer.finish_sized(thumb, edge)?
    };
    validate_source(catalog, photo)?;
    if let (Some(store), Some(key)) = (cache.as_mut(), key)
        && let Err(error) = store.put(&key, &image)
    {
        eprintln!("썸네일 캐시 쓰기 실패 · 이번 실행에서 비활성: {error}");
        *cache = None;
    }
    Ok((image, cache_hit))
}

/// 검증된 캐시 hit는 LibRaw를 건너뛴다. 오류는 디스크 캐시만 비활성화하고 원본 경로로 폴백한다.
#[cfg(test)]
fn cached_thumbnail(
    catalog: &mut Catalog,
    cache: &mut Option<Cache>,
    photo: &Photo,
) -> (Result<Thumb, String>, Option<CacheKey>) {
    cached_image(catalog, cache, photo, THUMB_EDGE)
}

/// 요청 크기를 키와 디코딩에 전달하며 캐시 hit에는 디코더/GPU가 필요 없다.
#[cfg(test)]
fn cached_image(
    catalog: &mut Catalog,
    cache: &mut Option<Cache>,
    photo: &Photo,
    edge: u32,
) -> (Result<Thumb, String>, Option<CacheKey>) {
    if let Err(error) = validate_source(catalog, photo) {
        return (Err(error), None);
    }
    let key = if cache.is_some() {
        if edge == THUMB_EDGE {
            CacheKey::for_photo(photo).ok()
        } else {
            CacheKey::for_preview(photo).ok()
        }
    } else {
        None
    };
    if let (Some(store), Some(key)) = (cache.as_mut(), key.as_ref()) {
        match store.get(key) {
            Ok(Some(image)) => {
                return (
                    validate_source(catalog, photo).map(|_| Thumb::Cached(image)),
                    None,
                );
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("썸네일 캐시 읽기 실패 · 이번 실행에서 비활성: {error}");
                *cache = None;
            }
        }
    }
    let edited = (!photo.spec.is_neutral()).then_some(photo.spec);
    let result = if edge == THUMB_EDGE {
        thumbnail(&photo.path, edited)
    } else {
        image(&photo.path, edited, edge)
    }
    .and_then(|thumb| {
        validate_source(catalog, photo)?;
        Ok(thumb)
    });
    (result, key.filter(|_| cache.is_some()))
}

/// 원본 변경 감지와 미연결 상태를 갱신하되 저장된 편집은 삭제하지 않는다.
fn validate_source(catalog: &mut Catalog, photo: &Photo) -> Result<(), String> {
    if !photo.path.is_file() {
        catalog
            .set_online(&photo.id, false)
            .map_err(|e| e.to_string())?;
        return Err("원본 파일이 연결되어 있지 않습니다.".into());
    }
    catalog
        .register(&photo.path, &photo.metadata)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// RAW 메타데이터와 XMP 최초 상태를 writer 잠금 밖에서 한 batch 입력으로 준비한다.
fn import_request(path: &Path) -> Result<Registration, String> {
    source_registration(path, None)
}

/// 원본 작업자는 메타데이터와 최초 XMP 입력만 준비하고 DB에 접근하지 않는다.
pub(crate) fn source_registration(
    path: &Path,
    cached: Option<PhotoMetadata>,
) -> Result<Registration, String> {
    let metadata = match cached {
        Some(metadata) => metadata,
        None => metadata(path)?,
    };
    let seed = read_sidecar(path);
    Ok(Registration {
        path: path.to_path_buf(),
        metadata,
        initial: Some(InitialState {
            spec: seed.spec,
            selection: seed.selection,
            baseline: seed.bytes,
            warning: seed.warning,
            info: seed.info,
        }),
    })
}

/// 준비한 최대 32장을 한 FULL 트랜잭션으로 등록하고 최신 제한 진행을 보존한다.
fn flush_import(catalog: &mut Catalog, scan: &mut Scan) -> Result<(), String> {
    if scan.pending.is_empty() {
        return Ok(());
    }
    let mut pending = Vec::with_capacity(REGISTER_CHUNK_LIMIT);
    for value in std::mem::take(&mut scan.pending) {
        match value.accept() {
            Ok(request) => pending.push(request),
            Err(error) => {
                scan.failed = scan.failed.saturating_add(1);
                scan.last_error = Some(error);
            }
        }
    }
    let count = pending.len() as u32;
    match catalog.register_many(pending) {
        Ok(batch) => {
            scan.imported = scan.imported.saturating_add(batch.photos.len() as u32);
            scan.failed = scan.failed.saturating_add(batch.failures.len() as u32);
            if let Some(failure) = batch.failures.last() {
                scan.last_error = Some(format!(
                    "chunk 입력 {}: {}",
                    failure.index.saturating_add(1),
                    failure.message
                ));
            }
        }
        Err(error) => {
            scan.failed = scan.failed.saturating_add(count);
            scan.last_error = Some(format!("등록 chunk 실패: {error}"));
        }
    }
    catalog
        .update_import(
            &scan.root,
            u64::from(scan.processed),
            u64::from(scan.imported),
            u64::from(scan.failed),
            (!scan.discovering).then_some(u64::from(scan.discovered)),
            scan.last_error.as_deref(),
        )
        .map_err(|error| error.to_string())?;
    refresh_import_wal(catalog, scan);
    Ok(())
}

/// passive checkpoint 결과를 가져오기 진행에 붙이되 실패는 사진 등록 결과와 섞지 않는다.
fn refresh_import_wal(catalog: &Catalog, scan: &mut Scan) {
    if let Ok((busy, pending)) = catalog.wal_status() {
        scan.wal_busy = busy;
        scan.wal_pending_frames = pending;
    }
}

struct Seed {
    spec: EditSpec,
    selection: Selection,
    bytes: Option<Vec<u8>>,
    warning: Option<String>,
    info: Option<photo_catalog::Info>,
}

/// 외부 XML의 구조·네임스페이스·선별 값을 검증하고 원문을 보존한다.
fn read_sidecar(path: &Path) -> Seed {
    let mut seed = Seed {
        spec: EditSpec::neutral(),
        selection: Selection::default(),
        bytes: None,
        warning: None,
        info: None,
    };
    match photo_catalog::read_sidecar(&path.with_extension("xmp")) {
        Ok(bytes) => {
            if let Some(bytes) = bytes.as_ref() {
                match photo_catalog::xmp::parse(bytes) {
                    Ok(state) => {
                        seed.spec = state.spec;
                        seed.selection = state.selection;
                        seed.info = state.info;
                    }
                    Err(error) => seed.warning = Some(error),
                }
            }
            seed.bytes = bytes;
        }
        Err(error) => seed.warning = Some(error),
    }
    seed
}

/// 가져오기 날짜 폴더용 촬영 현지 날짜(EXIF). 읽지 못하면 `None`.
#[cfg(feature = "libraw")]
pub fn capture_date(path: &Path) -> Option<crate::import_plan::Date> {
    if super::raster::is_raster(path) {
        return raster_capture_date(path);
    }
    let raw = photo_raw::LibRawFile::open(path).ok()?;
    let capture = raw.capture_metadata().ok()?;
    crate::import_plan::parse_local_date(capture.time.local.as_deref()?)
}

/// 백엔드가 없는 빌드는 촬영일을 모른다(호출자가 파일 시각으로 대신한다).
#[cfg(not(feature = "libraw"))]
pub fn capture_date(path: &Path) -> Option<crate::import_plan::Date> {
    raster_capture_date(path)
}

/// JPEG·TIFF의 EXIF 촬영일(가져오기 날짜 폴더, G4).
fn raster_capture_date(path: &Path) -> Option<crate::import_plan::Date> {
    let meta = super::raster::metadata(path).ok()?;
    crate::import_plan::parse_local_date(meta.capture?.time.local.as_deref()?)
}

/// 카메라·유효 치수는 센서 언팩 없이 확보한다.
#[cfg(feature = "libraw")]
fn metadata(path: &Path) -> Result<PhotoMetadata, String> {
    if super::raster::is_raster(path) {
        return super::raster::metadata(path);
    }
    let raw = photo_raw::LibRawFile::open(path).map_err(|e| e.to_string())?;
    let meta = raw.metadata().map_err(|e| e.to_string())?;
    Ok(PhotoMetadata {
        make: meta.make,
        model: meta.model,
        width: meta.active_area.width,
        height: meta.active_area.height,
        capture: Some(raw.capture_metadata().map_err(|e| e.to_string())?),
    })
}

/// 백엔드가 없는 빌드는 실제 사진을 등록한 것처럼 위장하지 않는다.
#[cfg(not(feature = "libraw"))]
fn metadata(path: &Path) -> Result<PhotoMetadata, String> {
    if super::raster::is_raster(path) {
        return super::raster::metadata(path);
    }
    Err("RAW 가져오기는 --features libraw 빌드가 필요합니다.".into())
}

/// 테스트에서 임베디드 JPEG 우선과 센서 폴백 경로를 비교한다.
#[cfg(all(feature = "libraw", test))]
fn thumbnail(path: &Path, edited: Option<EditSpec>) -> Result<Thumb, String> {
    image(path, edited, THUMB_EDGE)
}

/// 임베디드 JPEG 해독의 임시 작업량 상한: 원문 사본 + 축소 전 RGB 해독 결과.
///
/// 해독기는 목표 폭에 맞춰 1/2·1/4·1/8로 줄여 해독하므로 실제 사용량은 대개 이보다 작다.
/// 보고된 크기가 없으면 센서 디코딩과 같은 상한을 예약해 과소 예약하지 않는다.
#[cfg_attr(not(feature = "libraw"), allow(dead_code))]
fn jpeg_decode_bytes(encoded: usize, info: &photo_core::raw_frame::ThumbnailInfo) -> u64 {
    let decoded = u64::from(info.width)
        .saturating_mul(u64::from(info.height))
        .saturating_mul(3);
    if decoded == 0 {
        return super::work_budget::DECODE_BYTES;
    }
    (encoded as u64)
        .saturating_add(decoded)
        .min(super::work_budget::DECODE_BYTES)
}

/// 요구한 긴 변에 맞는 JPEG를 선택하고 보정 사진은 센서 현상으로 보낸다.
#[cfg(feature = "libraw")]
fn image(path: &Path, edited: Option<EditSpec>, edge: u32) -> Result<Thumb, String> {
    image_cancelable(path, edited, edge, &|| false)
}

/// 이미지 작업의 자원 대기는 원래 요청 세대의 취소를 확인한다.
#[cfg(feature = "libraw")]
fn image_cancelable(
    path: &Path,
    edited: Option<EditSpec>,
    edge: u32,
    cancelled: &dyn Fn() -> bool,
) -> Result<Thumb, String> {
    use photo_raw::RawDecoder;
    if super::raster::is_raster(path) {
        // 그림 파일은 내장 미리 보기가 없으므로 해독해 센서 경로(중립이면 원본 그대로)로 그린다.
        let _lease =
            super::work_budget::global().acquire(super::work_budget::DECODE_BYTES, cancelled)?;
        let frame = Arc::new(super::raster::decode(path)?);
        super::resident_budget::global().sensor(&frame)?;
        return Ok(Thumb::Sensor {
            frame,
            spec: edited.unwrap_or_else(EditSpec::neutral),
        });
    }
    let mut raw = photo_raw::LibRawFile::open(path).map_err(|e| e.to_string())?;
    let metadata = raw.metadata().map_err(|e| e.to_string())?;
    if edited.is_none()
        && let Ok((bytes, info)) = raw.preview_for_width(edge)
        && info.is_usable_for_grid()
        && let Ok(_jpeg_lease) =
            super::work_budget::global().acquire(jpeg_decode_bytes(bytes.len(), &info), cancelled)
        && let Ok(image) = photo_raw::preview::decode_jpeg_scaled(&bytes, edge)
    {
        return Ok(Thumb::Camera(shrink_rgb_to(
            image.width,
            image.height,
            &image.rgb,
            preview_orientation(
                metadata.orientation,
                (metadata.sensor_width, metadata.sensor_height),
                (image.width, image.height),
            ),
            edge,
        )));
    }
    let _lease =
        super::work_budget::global().acquire(super::work_budget::DECODE_BYTES, cancelled)?;
    let frame = Arc::new(raw.unpack().map_err(|e| e.to_string())?);
    super::resident_budget::global().sensor(&frame)?;
    Ok(Thumb::Sensor {
        frame,
        spec: edited.unwrap_or_else(EditSpec::neutral),
    })
}

/// LibRaw 없이도 목록을 복원하되 썸네일 실패를 개별 카드에 표시한다.
#[cfg(not(feature = "libraw"))]
fn thumbnail(_path: &Path, _edited: Option<EditSpec>) -> Result<Thumb, String> {
    Err("RAW 썸네일에는 LibRaw 빌드가 필요합니다.".into())
}

/// 캐시 miss인 큰 프리뷰에는 LibRaw 빌드가 필요하다.
#[cfg(not(feature = "libraw"))]
fn image(path: &Path, edited: Option<EditSpec>, _edge: u32) -> Result<Thumb, String> {
    thumbnail(path, edited)
}

/// CLI와 같은 종횡비 휴리스틱으로 이미 세로인 JPEG의 이중 회전을 피한다.
#[cfg(any(feature = "libraw", test))]
fn preview_orientation(
    orientation: Orientation,
    sensor: (u32, u32),
    image: (u32, u32),
) -> Orientation {
    if orientation.swap_xy && (sensor.0 >= sensor.1) != (image.0 >= image.1) {
        Orientation::NORMAL
    } else {
        orientation
    }
}

/// 작업 결과의 메모리를 제한하고 방향을 마지막에 적용한다.
#[cfg(test)]
fn shrink_rgb(
    source_width: u32,
    source_height: u32,
    rgb: &[u8],
    orientation: Orientation,
) -> Pixels {
    shrink_rgb_to(source_width, source_height, rgb, orientation, THUMB_EDGE)
}

/// 최대 출력 크기로 축소한 뒤 방향을 한 번 적용한다.
#[cfg(any(feature = "libraw", test))]
fn shrink_rgb_to(
    source_width: u32,
    source_height: u32,
    rgb: &[u8],
    orientation: Orientation,
    edge: u32,
) -> Pixels {
    let divisor = source_width.max(source_height).div_ceil(edge).max(1);
    let (width, height) = (
        (source_width / divisor).max(1),
        (source_height / divisor).max(1),
    );
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let index = (((y * divisor) * source_width + x * divisor) * 3) as usize;
            rgba.extend_from_slice(&rgb[index..index + 3]);
            rgba.push(255);
        }
    }
    let (rgba, width, height) = orientation.apply_rgba8(rgba, width, height);
    Pixels {
        width,
        height,
        rgba,
    }
}

/// 전체 사진의 ID도 100개씩 읽는다. 캐시 준비 중 사진 목록·센서 프레임을 전량 상주시킬 수 없다.
struct Preparation {
    id: u64,
    waiting: bool,
    verifying: bool,
    ids: VecDeque<PhotoId>,
    offset: u32,
    completed: u64,
    total: u64,
    failed: u64,
    last_error: Option<String>,
}
impl Preparation {
    /// 시작 시점의 수는 진행 표시용이며 처리 대상은 안정 경로 순서의 페이지다.
    fn new(total: u64) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            waiting: false,
            verifying: false,
            ids: VecDeque::new(),
            offset: 0,
            completed: 0,
            total,
            failed: 0,
            last_error: None,
        }
    }
    /// 이전 실행의 늦은 결과는 현재 진행 수와 대기 상태를 바꾸지 않는다.
    fn accept(&mut self, id: u64, photo: &Photo, result: Result<(), String>) -> bool {
        if self.id != id {
            return false;
        }
        self.waiting = false;
        self.complete(photo, result);
        true
    }
    /// 실제 한 장 완료 뒤에만 성공/실패 수를 갱신한다.
    fn complete(&mut self, photo: &Photo, result: Result<(), String>) {
        if let Err(error) = result {
            self.failed += 1;
            self.last_error = Some(format!("{}: {error}", photo.path.display()));
        }
        self.completed += 1;
    }
    /// 작업 직전에 최신 편집을 다시 읽는다. 페이지 준비 뒤 저장한 보정도 반영한다.
    fn next(&mut self, catalog: &Catalog) -> Result<Option<Photo>, String> {
        if self.ids.is_empty() {
            let photos = catalog
                .list(self.offset, PREPARATION_BATCH)
                .map_err(|error| error.to_string())?;
            self.offset = self
                .offset
                .checked_add(photos.len() as u32)
                .ok_or("사진 수 범위 초과")?;
            self.ids.extend(photos.into_iter().map(|photo| photo.id));
        }
        self.ids
            .pop_front()
            .map(|id| catalog.load(&id).map_err(|error| error.to_string()))
            .transpose()
    }
    /// 완료/취소와 성공/실패 수를 구별할 수 있는 작은 진행 이벤트다.
    fn progress(&self, done: bool) -> Event {
        Event::Preparing {
            verifying: self.verifying,
            last_error: self.last_error.clone(),
            completed: self.completed,
            total: self.total,
            failed: self.failed,
            done,
        }
    }
}

/// 파일명 전체 목록 대신 깊이별 디렉터리 핸들만 유지한다. 심볼릭 링크는 따라가지 않는다.
struct Scan {
    root: PathBuf,
    attempt: u32,
    import_id: Option<i64>,
    stack: Vec<ReadDir>,
    discovering: bool,
    discovered: u32,
    pending: Vec<import_tasks::Prepared>,
    input: Option<import_tasks::Task>,
    started: std::time::Instant,
    processed: u32,
    imported: u32,
    failed: u32,
    last_error: Option<String>,
    wal_busy: u64,
    wal_pending_frames: u64,
}
impl Scan {
    /// 체크포인트의 canonical 루트를 열되 5만 경로 전체를 메모리에 먼저 모으지 않는다.
    fn new(checkpoint: ImportCheckpoint) -> Result<Self, String> {
        Ok(Self {
            stack: vec![fs::read_dir(&checkpoint.root).map_err(|e| e.to_string())?],
            discovering: true,
            discovered: 0,
            root: checkpoint.root,
            attempt: checkpoint.attempt,
            import_id: checkpoint.import_id,
            pending: Vec::with_capacity(REGISTER_CHUNK_LIMIT),
            input: None,
            started: std::time::Instant::now(),
            processed: 0,
            imported: 0,
            failed: 0,
            last_error: None,
            wal_busy: 0,
            wal_pending_frames: 0,
        })
    }

    /// 기존 순회 핸들을 작업자로 이동하며 writer는 집계와 정본 chunk만 소유한다.
    fn start_input(&mut self) {
        let walker = Self {
            root: self.root.clone(),
            attempt: self.attempt,
            import_id: self.import_id,
            stack: std::mem::take(&mut self.stack),
            discovering: true,
            discovered: 0,
            pending: Vec::new(),
            input: None,
            started: self.started,
            processed: 0,
            imported: 0,
            failed: 0,
            last_error: None,
            wal_busy: 0,
            wal_pending_frames: 0,
        };
        self.input = Some(import_tasks::Task::start(walker));
    }

    /// 확장자는 대소문자를 구분하지 않으며 읽을 수 없는 항목은 오류로 계수한다.
    fn next(&mut self) -> Option<Result<Option<PathBuf>, String>> {
        let entry = match self.stack.last_mut().and_then(Iterator::next) {
            Some(Ok(entry)) => entry,
            Some(Err(e)) => return Some(Err(e.to_string())),
            None => {
                if self.stack.pop().is_some() {
                    return Some(Ok(None));
                }
                if self.discovering {
                    self.discovering = false;
                    match fs::read_dir(&self.root) {
                        Ok(root) => self.stack.push(root),
                        Err(error) => return Some(Err(error.to_string())),
                    }
                    return Some(Ok(None));
                }
                return None;
            }
        };
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(e) => return Some(Err(e.to_string())),
        };
        if kind.is_dir() {
            if self.stack.len() >= 64 {
                return Some(Err(format!("폴더 깊이 제한: {}", entry.path().display())));
            }
            match fs::read_dir(entry.path()) {
                Ok(dir) => self.stack.push(dir),
                Err(e) => return Some(Err(format!("{}: {e}", entry.path().display()))),
            }
        } else if kind.is_file() && super::raster::importable(&entry.path()) {
            if self.discovering {
                self.discovered = self.discovered.saturating_add(1);
                return Some(Ok(None));
            }
            return Some(Ok(Some(entry.path())));
        }
        Some(Ok(None))
    }

    /// 현재 제한 순회의 공개 집계를 경로 없는 worker 진행 이벤트로 만든다.
    fn progress(&self, done: bool, canceled: bool) -> Event {
        Event::Progress {
            imported: self.imported,
            failed: self.failed,
            processed: self.processed,
            attempt: self.attempt,
            root: self.root.clone(),
            discovered: (!self.discovering).then_some(self.discovered),
            canceled,
            elapsed_ms: self.started.elapsed().as_secs_f64() * 1000.0,
            wal_busy: self.wal_busy,
            wal_pending_frames: self.wal_pending_frames,
            done,
            last_error: self.last_error.clone(),
            import_id: self.import_id,
        }
    }
}

struct ExportJob {
    pending: VecDeque<(usize, super::export::Item)>,
    rows: Vec<super::export_queue::Row>,
    active: Option<ExportTask>,
    renderer: Option<super::render::ThumbnailRenderer>,
    started: std::time::Instant,
    last_report: std::time::Instant,
    last_detail: String,
}
impl ExportJob {
    /// 같은 상태표에서 진행 합계와 재시도 후보를 만들어 중복/누락 집계를 방지한다.
    fn publish(&self, output: &Output, finished: bool, source_bytes: u64) {
        let summary = super::export_queue::summary(&self.rows);
        let failed = self
            .rows
            .iter()
            .filter_map(|row| {
                if let super::export_queue::Status::Failed(error) = &row.status {
                    Some((row.item.clone(), error.clone()))
                } else {
                    None
                }
            })
            .collect();
        output.send(Event::Workload(self.workload(source_bytes)));
        output.send(Event::ExportResults(self.rows.clone()));
        output.send(Event::Export {
            completed: summary.succeeded + summary.failed,
            total: self.rows.len(),
            failed,
            finished,
            canceled: summary.canceled,
        });
    }
    /// 완료 파일 시간은 보존하고 활성 단계는 비차단 계측 스냅숏으로 읽는다.
    fn workload(&self, source_bytes: u64) -> String {
        let detail = self
            .active
            .as_ref()
            .map(|task| task.telemetry.lock().unwrap().report())
            .unwrap_or_else(|| self.last_detail.clone());
        super::export_queue::workload(
            &self.rows,
            self.started.elapsed().as_secs_f64() * 1000.,
            source_bytes,
            self.active.is_some(),
            &detail,
        )
    }
}

type ExportStamp = (u64, std::time::SystemTime);

/// 한 큐는 한 파일만 실행한다. 출력 센서384MiB/현상768MiB의 예약 수명은 이 핸들과 같다.
struct ExportTask {
    index: usize,
    telemetry: Arc<std::sync::Mutex<super::export_queue::Telemetry>>,
    cancel: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<(Result<(), String>, super::render::ThumbnailRenderer)>>,
}
impl ExportTask {
    /// DB 연결 없이 읽기 전용 스냅숏을 현상하고 완료 시 UI를 깨운다.
    fn start(
        index: usize,
        item: super::export::Item,
        stamp: ExportStamp,
        mut renderer: super::render::ThumbnailRenderer,
        cancel: Arc<AtomicBool>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let telemetry = Arc::new(std::sync::Mutex::new(
            super::export_queue::Telemetry::default(),
        ));
        let task_telemetry = telemetry.clone();
        let task_item = item.clone();
        let task_cancel = cancel.clone();
        let handle = crate::spawn(move || {
            let result = export_snapshot(
                &mut renderer,
                &task_item,
                stamp,
                &task_cancel,
                &task_telemetry,
            );
            task_telemetry
                .lock()
                .unwrap()
                .finish(renderer.environment());
            wake();
            (result, renderer)
        });
        Self {
            index,
            telemetry,
            cancel,
            handle: Some(handle),
        }
    }
}
impl Drop for ExportTask {
    /// 종료 완료를 공개하기 전에 출력 취소와 자원 반환을 기다린다. 디코더 강제 종료는 하지 않는다.
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.cancel.store(true, Ordering::Relaxed);
            let _ = handle.join();
        }
    }
}

/// 원본 식별 상태를 재확인하고 스냅숏 명세로 한 사진만 완성한다.
fn prepare_export(
    catalog: &mut Catalog,
    item: &super::export::Item,
) -> Result<ExportStamp, String> {
    if item.destination.exists() {
        return Err("같은 이름의 출력 파일이 이미 있습니다.".into());
    }
    let current = catalog.load(&item.photo.id).map_err(|e| e.to_string())?;
    if current.path != item.photo.path {
        return Err("원본 연결 위치가 변경되었습니다.".into());
    }
    validate_source(catalog, &item.photo)?;
    export_stamp(&item.photo.path)
}

/// 스냅숏의 파일 상태를 읽는다. DB 수정과 파일 내용 판독은 수행하지 않는다.
fn export_stamp(path: &Path) -> Result<ExportStamp, String> {
    let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
    Ok((
        metadata.len(),
        metadata.modified().map_err(|e| e.to_string())?,
    ))
}

/// 출력 작업자는 자체 GPU를 재사용하고 원본 내용을 현상 전후 확인한다. 정본 편집은 불변이다.
fn export_snapshot(
    renderer: &mut super::render::ThumbnailRenderer,
    item: &super::export::Item,
    stamp: ExportStamp,
    cancel: &AtomicBool,
    telemetry: &std::sync::Mutex<super::export_queue::Telemetry>,
) -> Result<(), String> {
    use super::export_queue::{Phase, measure};
    let cancelled = || cancel.load(Ordering::Relaxed);
    if cancelled() {
        return Err("출력 취소됨".into());
    }
    if export_stamp(&item.photo.path)? != stamp {
        return Err("출력 준비 중 원본이 바뀌었습니다.".into());
    }
    let key = measure(telemetry, Phase::Verify, || {
        super::source_cache::Key::read(&item.photo.path, item.photo.id.as_str(), &cancelled)
    })?;
    let verify = || {
        measure(telemetry, Phase::Verify, || -> Result<(), String> {
            if export_stamp(&item.photo.path)? != stamp
                || key
                    != super::source_cache::Key::read(
                        &item.photo.path,
                        item.photo.id.as_str(),
                        &cancelled,
                    )?
            {
                return Err("출력 중 원본 내용이 바뀌었습니다.".into());
            }
            Ok(())
        })
    };
    let frame = measure(telemetry, Phase::Decode, || -> Result<_, String> {
        let _lease =
            super::work_budget::global().acquire(super::work_budget::DECODE_BYTES, &cancelled)?;
        let frame = Arc::new(crate::decode(&item.photo.path)?);
        super::resident_budget::global().sensor(&frame)?;
        Ok(frame)
    })?;
    if cancel.load(Ordering::Relaxed) {
        return Err("출력 취소됨".into());
    }
    let space = item.options.color_space.space();
    if item.options.format == super::export::Format::Tiff16 {
        let pixels = measure(telemetry, Phase::Render, || {
            renderer.export_linear_in(&frame, &item.photo.spec, space, cancel)
        })?;
        let orientation = item.photo.spec.oriented(frame.metadata.orientation);
        drop(frame);
        verify()?;
        measure(telemetry, Phase::Write, || {
            super::tiff_export::write_in(
                &item.destination,
                &pixels,
                orientation,
                &item.photo.spec,
                item.options.long_edge,
                space,
                cancel,
            )
        })?;
        return Ok(());
    }
    let pixels = measure(telemetry, Phase::Render, || {
        renderer.export_in(
            &frame,
            &item.photo.spec,
            item.options.long_edge,
            space,
            cancel,
        )
    })?;
    drop(frame); // 인코딩 전에 출력 디코더 센서 버퍼를 해제한다.
    verify()?;
    measure(telemetry, Phase::Write, || {
        let xmp = super::export::metadata_packet(&item.photo, item.options.metadata);
        super::export::write_with(
            &item.destination,
            pixels,
            &item.options,
            xmp.as_deref(),
            cancel,
        )
    })?;
    Ok(())
}

/// 사진별 버전 검사와 커밋으로 부분 성공을 보존하며 되돌릴 때도 버전 충돌을 검사한다.
pub(crate) fn batch_save(
    catalog: &mut Catalog,
    saves: Vec<Save>,
    undoing: bool,
) -> (Vec<Photo>, Vec<super::batch_review::Failure>, Vec<Save>) {
    let mut photos = Vec::new();
    let mut failed = Vec::new();
    let mut undo = Vec::new();
    let operation = catalog.new_edit_operation();
    for mut save in saves {
        let before = save.photo.clone();
        match &operation {
            Ok(id) => save.operation = Some(id.clone()),
            Err(error) => {
                failed.push(super::batch_review::Failure {
                    photo: before,
                    error: error.to_string(),
                });
                continue;
            }
        }
        match save_edit(catalog, save) {
            Ok(photo) => {
                if !undoing {
                    undo.push(Save {
                        journal: None,
                        operation: None,
                        photo: photo.clone(),
                        spec: before.spec,
                        selection: before.selection,
                    });
                }
                photos.push(photo);
            }
            Err(error) => failed.push(super::batch_review::Failure {
                photo: before,
                error,
            }),
        }
    }
    (photos, failed, undo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// 자원 관측만 건너뛰며 저장/동기화/오류 이벤트의 상대 순서는 그대로 검사한다.
    fn next_operation_event(worker: &Worker) -> Event {
        loop {
            match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::SourceCache(_) | Event::Workload(_) | Event::SourceProgress(_) => {}
                event => return event,
            }
        }
    }

    /// JPEG 해독 예약은 원문+RGB 상한이며 크기 미보고와 거대 값은 센서 상한으로 막는다.
    #[test]
    fn jpeg_decode_reservation_bounds() {
        let info = |width, height| photo_core::raw_frame::ThumbnailInfo {
            width,
            height,
            byte_len: 0,
            format: photo_core::raw_frame::ThumbnailFormat::Jpeg,
        };
        assert_eq!(jpeg_decode_bytes(1000, &info(100, 50)), 1000 + 100 * 50 * 3);
        assert_eq!(
            jpeg_decode_bytes(10, &info(0, 0)),
            super::super::work_budget::DECODE_BYTES
        );
        assert_eq!(
            jpeg_decode_bytes(10, &info(u32::MAX, u32::MAX)),
            super::super::work_budget::DECODE_BYTES
        );
    }

    /// 꽉 찬 명령 큐의 거부는 이미 접수된 원본 준비 세대와 취소 판독을 바꾸지 않는다.
    #[test]
    fn rejected_source_request_keeps_generation() {
        let (commands, _rx) = mpsc::sync_channel(1);
        let (thumbnails, _thumbs) = mpsc::sync_channel(1);
        let (_tx, events) = mpsc::sync_channel(1);
        let worker = Worker {
            command_metrics: Default::default(),
            export_busy: Arc::new(AtomicBool::new(false)),
            commands,
            thumbnails,
            events,
            epochs: Arc::new(ImageEpochs::default()),
            export_cancel: Arc::new(AtomicBool::new(false)),
            cancel: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
        };
        worker
            .request(Command::Open {
                photo: None,
                path: "a.raw".into(),
                save: None,
            })
            .unwrap();
        let generation = worker.source_generation();
        assert!(
            worker
                .request(Command::Open {
                    photo: None,
                    path: "b.raw".into(),
                    save: None
                })
                .is_err()
        );
        assert_eq!(worker.source_generation(), generation);
    }

    /// 출력 스냅숏 준비는 writer에서 연결만 확인하며 후속 편집을 덮지 않는다.
    #[test]
    fn export_preparation_preserves_later_edit_and_checks_source() {
        let (_dir, db, photo) = fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        let mut spec = photo.spec;
        spec.set_exposure_ev(0.5);
        catalog
            .save(&photo.id, photo.revision, &spec, &photo.selection)
            .unwrap();
        let item = super::super::export::Item {
            destination: photo.path.with_extension("png"),
            photo: photo.clone(),
            options: Default::default(),
        };
        assert!(prepare_export(&mut catalog, &item).is_ok());
        assert_eq!(catalog.load(&photo.id).unwrap().spec, spec);
        fs::write(&photo.path, b"changed").unwrap();
        assert!(prepare_export(&mut catalog, &item).is_err());
        assert!(!item.destination.exists());
    }

    /// 실제 Sony의 JPEG/센서/큰 프리뷰 처리 중 접수한 목록·저장 응답을 분리한다.
    #[cfg(feature = "libraw")]
    #[test]
    #[ignore = "로드맵44 이미지 명령 release 비교"]
    fn image_command_latency_probe() {
        use std::time::Instant;
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw/Sony_A4_owner_sample.ARW");
        for mode in ["jpeg", "sensor", "preview"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("Sony.ARW");
            fs::copy(&source, &path).unwrap();
            let db = dir.path().join("catalog.sqlite");
            let mut catalog = Catalog::open(&db).unwrap();
            let mut photo = catalog.register(&path, &metadata(&path).unwrap()).unwrap();
            if mode != "jpeg" {
                photo.spec.set_exposure_ev(0.25);
            }
            photo = catalog
                .initialize_state(&photo.id, &photo.spec, &photo.selection, None, None)
                .unwrap();
            drop(catalog);
            let worker = Worker::start(db.clone(), Arc::new(|| {}));
            while !matches!(
                worker.events.recv_timeout(Duration::from_secs(30)).unwrap(),
                Event::Page { .. }
            ) {}
            let image_start = Instant::now();
            if mode == "preview" {
                worker.preview(photo.clone()).unwrap();
            } else {
                assert!(worker.thumbnail(photo.clone()));
            }
            // 입력 도착 간격만 고정한다. 실제 겹침 여부와 OS 캐시 상태는 환경 의존이다.
            std::thread::sleep(Duration::from_millis(20));
            let start = Instant::now();
            let generation = worker.page(0, Filter::default()).unwrap();
            let mut spec = photo.spec;
            spec.set_exposure_ev(0.5);
            worker
                .request(Command::Save(Save {
                    journal: None,
                    operation: None,
                    photo: photo.clone(),
                    spec,
                    selection: photo.selection.clone(),
                }))
                .unwrap();
            let (mut page, mut save, mut image) = (None, None, None);
            while page.is_none() || save.is_none() || image.is_none() {
                match worker.events.recv_timeout(Duration::from_secs(60)).unwrap() {
                    Event::Page {
                        generation: current,
                        ..
                    } if current == generation => {
                        page = Some(start.elapsed().as_secs_f64() * 1000.)
                    }
                    Event::Saved(_) => save = Some(start.elapsed().as_secs_f64() * 1000.),
                    Event::Thumbnail { result, .. } | Event::Preview { result, .. } => {
                        println!(
                            "image_result mode={mode} ok={} detail={:?}",
                            result.is_ok(),
                            result.as_ref().err()
                        );
                        image = Some(image_start.elapsed().as_secs_f64() * 1000.);
                    }
                    Event::Error { message, .. } => panic!("{message}"),
                    _ => {}
                }
            }
            println!(
                "image_command mode={mode} page_ms={:.3} save_ms={:.3} image_ms={:.3}",
                page.unwrap(),
                save.unwrap(),
                image.unwrap()
            );
            let observed = worker.page(0, Filter::default()).unwrap();
            while !matches!(worker.events.recv_timeout(Duration::from_secs(30)).unwrap(), Event::Page { generation, .. } if generation == observed)
            {
            }
            println!("image_detail mode={mode} {}", worker.command_report());
            worker.request(Command::Shutdown(None)).unwrap();
            while !matches!(
                worker.events.recv_timeout(Duration::from_secs(30)).unwrap(),
                Event::Stopped
            ) {}
            assert_eq!(
                Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
                spec
            );
        }
    }

    /// Sony 첫 열기·재방문·오프라인에서 원본 뒤에 접수한 목록/저장 응답과 준비 완료를 분리한다.
    #[cfg(feature = "libraw")]
    #[test]
    #[ignore = "원본 명령 응답성 release 기준선/최종 비교"]
    fn source_command_latency_probe() {
        use std::time::Instant;
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw/Sony_A4_owner_sample.ARW");
        let original =
            super::super::source_cache::Key::read(&source, "integrity", &|| false).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Sony.ARW");
        fs::copy(&source, &path).unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut photo = Catalog::open(&db)
            .unwrap()
            .register(&path, &metadata(&path).unwrap())
            .unwrap();
        photo = Catalog::open(&db)
            .unwrap()
            .initialize_state(&photo.id, &photo.spec, &photo.selection, None, None)
            .unwrap();
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        while !matches!(
            worker.events.recv_timeout(Duration::from_secs(30)).unwrap(),
            Event::Page { .. }
        ) {}
        let mut held = None;
        for mode in ["first", "revisit", "offline"] {
            if mode == "offline" {
                fs::remove_file(&path).unwrap();
            }
            let started = Instant::now();
            worker
                .request(Command::Open {
                    photo: None,
                    path: path.clone(),
                    save: None,
                })
                .unwrap();
            let page_generation = worker.page(0, Filter::default()).unwrap();
            let mut spec = photo.spec;
            spec.set_exposure_ev(spec.exposure_ev() + 0.125);
            worker
                .request(Command::Save(Save {
                    journal: None,
                    operation: None,
                    photo: photo.clone(),
                    spec,
                    selection: photo.selection.clone(),
                }))
                .unwrap();
            let (mut page_ms, mut save_ms, mut source_ms) = (None, None, None);
            while page_ms.is_none() || save_ms.is_none() || source_ms.is_none() {
                match worker.events.recv_timeout(Duration::from_secs(30)).unwrap() {
                    Event::Page { generation, .. } if generation == page_generation => {
                        page_ms = Some(started.elapsed().as_secs_f64() * 1000.)
                    }
                    Event::Saved(saved) => {
                        photo = saved;
                        save_ms = Some(started.elapsed().as_secs_f64() * 1000.);
                    }
                    Event::Opened { frame, .. } => {
                        assert_ne!(mode, "offline");
                        if mode == "revisit" {
                            assert!(Arc::ptr_eq(held.as_ref().unwrap(), &frame));
                        }
                        held = Some(frame);
                        source_ms = Some(started.elapsed().as_secs_f64() * 1000.);
                    }
                    Event::OpenFailed { message, .. } | Event::Error { message, .. } => {
                        assert_eq!(mode, "offline", "{message}");
                        source_ms = Some(started.elapsed().as_secs_f64() * 1000.);
                    }
                    Event::SourceCache(report) => println!("source_detail mode={mode} {report}"),
                    _ => {}
                }
            }
            assert_eq!(photo.spec, spec);
            println!(
                "source_command mode={mode} page_ms={:.3} save_ms={:.3} source_ms={:.3}",
                page_ms.unwrap(),
                save_ms.unwrap(),
                source_ms.unwrap()
            );
        }
        worker.request(Command::Shutdown(None)).unwrap();
        while !matches!(
            worker.events.recv_timeout(Duration::from_secs(30)).unwrap(),
            Event::Stopped
        ) {}
        assert_eq!(
            Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
            photo.spec
        );
        assert!(
            original
                == super::super::source_cache::Key::read(&source, "integrity", &|| false).unwrap()
        );
    }

    /// 테스트 전용 DB는 원본처럼 생긴 임시 파일만 등록하며 실제 RAW 성공을 가장하지 않는다.
    pub(super) fn fixture() -> (tempfile::TempDir, PathBuf, Photo) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("사진.raw");
        fs::write(&path, b"fixture").unwrap();
        let db = dir.path().join("catalog.sqlite");
        let photo = Catalog::open(&db)
            .unwrap()
            .register(&path, &PhotoMetadata::default())
            .unwrap();
        (dir, db, photo)
    }

    /// worker 없이 Scan 단위 검사를 위한 첫 시도 체크포인트를 만든다.
    pub(super) fn scan_for(root: &Path) -> Scan {
        Scan::new(ImportCheckpoint {
            root: fs::canonicalize(root).unwrap(),
            attempt: 1,
            processed: 0,
            imported: 0,
            failed: 0,
            discovered: None,
            last_error: None,
            completed: false,
            import_id: None,
        })
        .unwrap()
    }

    /// 없는·깨진 사이드카는 중립이며 읽기만으로 파일을 바꾸지 않는다.
    #[test]
    fn sidecar_missing_corrupt_and_large_are_neutral() {
        let (_dir, _db, photo) = fixture();
        assert!(read_sidecar(&photo.path).spec.is_neutral());
        for bytes in [b"broken XMP".to_vec(), vec![42; 1024 * 1024 + 1]] {
            let path = photo.path.with_extension("xmp");
            fs::write(&path, &bytes).unwrap();
            let seed = read_sidecar(&photo.path);
            assert!(seed.spec.is_neutral());
            assert!(seed.warning.is_some());
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }

    /// 기존 사진의 보정을 읽은 다음 새 사진은 별도의 중립 값으로 시작한다.
    #[test]
    fn sidecar_edits_are_isolated_between_photos() {
        let (dir, _db, photo) = fixture();
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(2.25);
        let text = photo_core::xmp::to_xmp(&spec);
        fs::write(photo.path.with_extension("xmp"), &text).unwrap();
        assert_eq!(read_sidecar(&photo.path).spec, spec);
        assert!(
            read_sidecar(&dir.path().join("두 번째.ARW"))
                .spec
                .is_neutral()
        );
        assert_eq!(
            fs::read_to_string(photo.path.with_extension("xmp")).unwrap(),
            text
        );
    }

    /// 폴더 탐색은 하위 폴더·대문자 확장자와 혼자 있는 JPEG를 포함하고, 사진이 아닌 파일은 건너뛴다.
    #[test]
    fn scan_is_incremental_and_filters_extensions() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("하위 폴더")).unwrap();
        fs::write(dir.path().join("A.ARW"), b"a").unwrap();
        fs::write(dir.path().join("하위 폴더/B.3Fr"), b"b").unwrap();
        fs::write(dir.path().join("C.xmp"), b"xmp").unwrap();
        fs::write(dir.path().join("D.jpg"), b"jpeg").unwrap();
        let mut scan = scan_for(dir.path());
        let mut found = Vec::new();
        while let Some(step) = scan.next() {
            if let Some(path) = step.unwrap() {
                found.push(path);
            }
        }
        found.sort();
        assert_eq!(
            found,
            vec![
                dir.path().join("A.ARW"),
                dir.path().join("D.jpg"),
                dir.path().join("하위 폴더/B.3Fr")
            ]
        );
        assert_eq!(scan.discovered, 3);
        assert!(!scan.discovering);
        assert!(scan.pending.is_empty());
    }

    /// 두 번째 순회의 완료 총수는 첫 chunk부터 중단 체크포인트에 남아 재시작 진행률을 복원한다.
    #[test]
    fn import_chunk_persists_discovered_total_for_resume() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("A.ARW"), b"a").unwrap();
        fs::write(dir.path().join("B.DNG"), b"b").unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let checkpoint = catalog.start_import(dir.path()).unwrap();
        let mut scan = Scan::new(checkpoint).unwrap();
        while scan.discovering {
            assert!(scan.next().unwrap().unwrap().is_none());
        }
        let path = loop {
            if let Some(path) = scan.next().unwrap().unwrap() {
                break path;
            }
        };
        scan.processed = 1;
        scan.pending.push(import_tasks::Prepared::fixture(&path));
        flush_import(&mut catalog, &mut scan).unwrap();
        let pending = catalog.pending_import().unwrap().unwrap();
        assert_eq!(pending.discovered, Some(2));
        assert_eq!((pending.processed, pending.imported), (1, 1));
    }

    /// 순환 심볼릭 링크를 따라가지 않아 폴더 탐색이 끝난다.
    #[cfg(unix)]
    #[test]
    fn scan_skips_symlink_cycles() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("loop")).unwrap();
        let mut scan = scan_for(dir.path());
        let mut ended = false;
        for _ in 0..8 {
            match scan.next() {
                Some(step) => assert!(step.unwrap().is_none()),
                None => {
                    ended = true;
                    break;
                }
            }
        }
        assert!(ended, "두 번의 제한 순회가 심볼릭 링크에서 끝나야 함");
    }

    /// 축소 결과의 메모리 상한과 세로 방향·픽셀 대응을 검증한다.
    #[test]
    fn thumbnail_pixels_are_bounded_and_oriented() {
        let source = vec![127; 600 * 300 * 3];
        let result = shrink_rgb(600, 300, &source, Orientation::from_libraw_flip(6));
        assert_eq!((result.width, result.height), (100, 200));
        assert_eq!(result.rgba.len(), 100 * 200 * 4);
        assert!(
            result
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [127, 127, 127, 255])
        );
        let source = vec![255, 0, 0, 0, 0, 255];
        let result = shrink_rgb(2, 1, &source, Orientation::from_libraw_flip(1));
        assert_eq!(result.rgba, vec![0, 0, 255, 255, 255, 0, 0, 255]);
    }

    /// XMP 직접 요청도 저장·등록 전에 거부하고 worker가 다음 저장을 계속 처리한다.
    #[test]
    fn worker_rejects_xmp_without_saving_and_remains_usable() {
        let (_dir, db, photo) = fixture();
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            next_operation_event(&worker),
            Event::Page { total: 1, .. }
        ));
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.125);
        worker
            .request(Command::Open {
                photo: None,
                path: photo.path.with_extension("XMP"),
                save: Some(Save {
                    journal: None,
                    operation: None,
                    photo: photo.clone(),
                    spec,
                    selection: Selection::default(),
                }),
            })
            .unwrap();
        assert!(matches!(
            next_operation_event(&worker),
            Event::Error {
                operation: Operation::Edit,
                ..
            }
        ));
        assert_eq!(
            Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
            photo.spec
        );
        worker
            .request(Command::Open {
                photo: None,
                path: photo.path.with_file_name("missing.raw"),
                save: Some(Save {
                    journal: None,
                    operation: None,
                    photo: photo.clone(),
                    spec,
                    selection: Selection::default(),
                }),
            })
            .unwrap();
        assert!(matches!(
            next_operation_event(&worker),
            Event::Saved(p) if p.spec == spec
        ));
    }

    /// 열린 사진 전환 실패가 나더라도 그 전에 성공한 저장은 재시작 후 유지된다.
    #[test]
    fn worker_commits_before_reporting_failed_open() {
        let (_dir, db, photo) = fixture();
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            next_operation_event(&worker),
            Event::Page { total: 1, .. }
        ));
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.125);
        worker
            .request(Command::Open {
                photo: None,
                path: photo.path.with_file_name("missing.raw"),
                save: Some(Save {
                    journal: None,
                    operation: None,
                    photo: photo.clone(),
                    spec,
                    selection: Selection::default(),
                }),
            })
            .unwrap();
        assert!(matches!(next_operation_event(&worker), Event::Saved(p) if p.spec == spec));
        let mut synced = false;
        let mut failed = false;
        for _ in 0..2 {
            match next_operation_event(&worker) {
                Event::Synced(report) => {
                    assert_eq!(report.id, photo.id);
                    synced = true;
                }
                Event::OpenFailed { generation, .. } => {
                    assert_eq!(generation, worker.source_generation());
                    failed = true;
                }
                _ => panic!("저장 뒤 독립 XMP/원본 결과가 필요합니다."),
            }
        }
        assert!(synced && failed);
        assert_eq!(
            Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
            spec
        );
    }

    /// 가상 사본 열기는 같은 원본의 사본만 고르고, 다른 원본 ID는 거부한다.
    #[test]
    fn open_resolves_virtual_copy_of_same_source() {
        let (dir, db, master) = fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        let copy = catalog
            .create_virtual_copy(&master.id, &master.spec)
            .unwrap();
        let chosen = resolve_copy(&catalog, master.clone(), Some(&copy.id)).unwrap();
        assert_eq!(chosen.id, copy.id);
        assert_eq!(
            resolve_copy(&catalog, master.clone(), None).unwrap().id,
            master.id
        );
        let other_path = dir.path().join("other.ARW");
        std::fs::write(&other_path, b"other").unwrap();
        let other = catalog
            .register(&other_path, &PhotoMetadata::default())
            .unwrap();
        assert!(resolve_copy(&catalog, master, Some(&other.id)).is_err());
    }

    /// 센서 준비 중 저장된 최신 편집이 완료 공개에 사용되고 이전 스냅숏은 복원되지 않는다.
    #[test]
    fn source_completion_uses_latest_committed_edit() {
        let (_dir, db, previous) = fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        let before = super::super::source_worker::stamp(&previous.path).unwrap();
        let mut spec = previous.spec;
        spec.set_exposure_ev(1.5);
        catalog
            .save(&previous.id, previous.revision, &spec, &previous.selection)
            .unwrap();
        let (tx, rx) = mpsc::sync_channel(2);
        let output = Output {
            tx,
            wake: Arc::new(|| {}),
        };
        let mut sources = super::super::source_worker::Worker::new(
            Arc::new(std::sync::Mutex::new(1)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(|| {}),
        );
        finish_source(
            &mut catalog,
            super::super::source_worker::Reply {
                generation: 1,
                result: Ok(super::super::source_worker::Prepared::Frame(
                    previous.clone(),
                    crate::gpu_check::sample_frame(16, 12),
                    before,
                )),
            },
            &mut sources,
            &output,
            None,
        )
        .unwrap();
        assert!(
            matches!(rx.recv().unwrap(), Event::Opened { photo, .. } if photo.spec == spec && photo.revision == previous.revision + 1)
        );
    }

    /// 디코딩 뒤 파일 교체는 프레임 공개를 막고 기존 정본 편집은 유지한다.
    #[test]
    fn changed_source_at_completion_never_publishes() {
        let (_dir, db, photo) = fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        let before = super::super::source_worker::stamp(&photo.path).unwrap();
        fs::write(&photo.path, b"different source length").unwrap();
        let (tx, rx) = mpsc::sync_channel(2);
        let output = Output {
            tx,
            wake: Arc::new(|| {}),
        };
        let mut sources = super::super::source_worker::Worker::new(
            Arc::new(std::sync::Mutex::new(1)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(|| {}),
        );
        assert!(
            finish_source(
                &mut catalog,
                super::super::source_worker::Reply {
                    generation: 1,
                    result: Ok(super::super::source_worker::Prepared::Frame(
                        photo.clone(),
                        crate::gpu_check::sample_frame(16, 12),
                        before
                    )),
                },
                &mut sources,
                &output,
                None
            )
            .is_err()
        );
        assert!(rx.try_recv().is_err());
        assert_eq!(catalog.load(&photo.id).unwrap().revision, photo.revision);
    }

    /// 작업 스레드의 인벤토리→미리보기→병렬 확인→원자 적용 이벤트가 DB와 일치한다.
    #[test]
    fn worker_batch_relink_pipeline_is_durable() {
        let (dir, db, photo) = fixture();
        Catalog::open(&db)
            .unwrap()
            .verify_source(&photo.id, || false)
            .unwrap();
        let new_root = dir.path().join("moved-root");
        fs::create_dir(&new_root).unwrap();
        let candidate = new_root.join(photo.path.file_name().unwrap());
        fs::copy(&photo.path, &candidate).unwrap();
        fs::remove_file(&photo.path).unwrap();
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        worker
            .request(Command::BatchRelinkInventory(
                super::super::batch_relink::Scope::AllOffline,
            ))
            .unwrap();
        let Event::BatchRelinkInventory(Ok(inventory)) =
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("재연결 인벤토리 이벤트 필요");
        };
        assert_eq!(inventory.missing, 1);
        worker
            .request(Command::BatchRelinkPreview {
                inventory,
                mapping: super::super::batch_relink::Mapping {
                    old_root: dir.path().display().to_string(),
                    new_root: new_root.clone(),
                    case_sensitive: true,
                },
            })
            .unwrap();
        let Event::BatchRelinkReview(Ok(review)) =
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("재연결 후보 이벤트 필요");
        };
        worker.request(Command::BatchRelinkVerify(review)).unwrap();
        let Event::BatchRelinkReview(Ok(review)) =
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("재연결 해시 이벤트 필요");
        };
        assert_eq!(review.ready_count(), 1);
        worker.request(Command::BatchRelinkApply(review)).unwrap();
        let Event::BatchRelinkApplied(Ok(outcome)) =
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("재연결 적용 이벤트 필요");
        };
        assert_eq!(outcome.photos.len(), 1);
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        let stored = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
        assert_eq!(stored.path, fs::canonicalize(candidate).unwrap());
        assert_eq!(stored.sync_state, "conflict");
    }

    /// 명시 표식 요청은 같은 연결의 읽기이며 외부 커밋 변경을 두 창에 전달한다.
    #[test]
    fn worker_xmp_scope_check_observes_external_write_without_inventory() {
        let (_dir, db, photo) = fixture();
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        let mut previous = None;
        for (request, rebuild) in [(1, true), (2, false), (3, true)] {
            if request == 3 {
                let mut catalog = Catalog::open(&db).unwrap();
                catalog
                    .save(&photo.id, photo.revision, &photo.spec, &photo.selection)
                    .unwrap();
            }
            worker
                .request(Command::XmpScopeCheck { rebuild, request })
                .unwrap();
            let Event::XmpScopeChecked {
                rebuild: actual,
                request: id,
                result: Ok(token),
            } = worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
            else {
                panic!("상태 응답")
            };
            assert_eq!(actual, rebuild);
            assert_eq!(id, request);
            if request == 2 {
                assert_eq!(previous, Some(token));
            }
            if request == 3 {
                assert_ne!(previous, Some(token));
            }
            previous = Some(token);
        }
    }

    /// 실제 writer/파일 작업자 경계에서 묶음 메타데이터와 안정 ID 순서를 전달한다.
    #[test]
    fn worker_xmp_batch_traverses_all_ids() {
        let (dir, db, _) = fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        for index in 0..4 {
            let raw = dir.path().join(format!("batch-{index}.dng"));
            fs::write(&raw, b"raw").unwrap();
            catalog.register(&raw, &Default::default()).unwrap();
        }
        let expected: Vec<_> = catalog
            .xmp_rebuild_sources(None)
            .unwrap()
            .into_iter()
            .map(|s| s.photo.id)
            .collect();
        drop(catalog);
        let worker = Worker::start(db, Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        let mut cursor = None;
        let mut found = Vec::new();
        loop {
            worker
                .request(Command::XmpRebuildInventory(
                    super::super::xmp_rebuild::Scope::Batch {
                        after: cursor.clone(),
                        limit: 2,
                    },
                ))
                .unwrap();
            let Event::XmpRebuildInventory(Ok(review)) =
                worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
            else {
                panic!("묶음 검토 결과");
            };
            let page = review.page.unwrap();
            assert_eq!(page.after, cursor);
            assert_eq!(page.total, 5);
            assert!(review.rows.len() <= 2);
            found.extend(review.rows.into_iter().map(|row| row.source.photo.id));
            assert_eq!(page.remaining, 5 - found.len());
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(found, expected);
        worker.request(Command::Shutdown(None)).unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Stopped
        ));
    }

    /// 작업 스레드의 재구축 계획·적용 이벤트가 XMP 재파싱과 DB 불변 결과로 이어진다.
    #[test]
    fn worker_xmp_rebuild_pipeline_is_durable() {
        let (_dir, db, photo) = fixture();
        let original_revision = photo.revision;
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        worker
            .request(Command::XmpRebuildInventory(
                super::super::xmp_rebuild::Scope::Selected(vec![photo.id.clone()]),
            ))
            .unwrap();
        let Event::XmpRebuildInventory(Ok(mut review)) =
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("XMP 재구축 인벤토리 이벤트 필요");
        };
        assert!(matches!(
            review.rows[0].status,
            super::super::xmp_rebuild::RowStatus::Missing
                | super::super::xmp_rebuild::RowStatus::Pending
        ));
        review.rows[0].included = true;
        worker.request(Command::XmpRebuildApply(review)).unwrap();
        let outcome = loop {
            match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::XmpRebuildApplied(Ok(outcome)) => break outcome,
                Event::XmpApplyProgress(progress) => assert!(progress.completed <= progress.total),
                _ => panic!("XMP 적용/진행 이벤트 필요"),
            }
        };
        assert_eq!(outcome.photos.len(), 1);
        assert_eq!(
            outcome.review.rows[0].status,
            super::super::xmp_rebuild::RowStatus::Rebuilt
        );
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        let stored = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
        assert_eq!(stored.revision, original_revision);
        assert_eq!(stored.sync_state, "synced");
        let parsed =
            photo_catalog::xmp::parse(&fs::read(photo.path.with_extension("xmp")).unwrap())
                .unwrap();
        assert_eq!(parsed.spec, stored.spec);
        assert_eq!(parsed.selection, stored.selection);
    }

    /// 작업 스레드의 XMP 인벤토리와 혼합 선택 반영이 DB·파일 완료 이벤트로 이어진다.
    #[test]
    fn worker_batch_xmp_pipeline_is_durable() {
        let (_dir, db, photo) = fixture();
        let mut external = EditSpec::neutral();
        external.set_exposure_ev(-1.75);
        let bytes = photo_catalog::xmp::merge(None, &external, &Selection::default()).unwrap();
        fs::write(photo.path.with_extension("xmp"), &bytes).unwrap();
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        worker
            .request(Command::BatchXmpInventory(
                super::super::batch_xmp::Scope::Selected(vec![photo.id.clone()]),
            ))
            .unwrap();
        let Event::BatchXmpInventory(Ok(mut review)) =
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("XMP 인벤토리 이벤트 필요");
        };
        assert_eq!(
            review.rows[0].status,
            super::super::batch_xmp::RowStatus::Different
        );
        review.rows[0].choice = super::super::batch_xmp::Choice::External;
        worker.request(Command::BatchXmpApply(review)).unwrap();
        let outcome = loop {
            match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::BatchXmpApplied(Ok(outcome)) => break outcome,
                Event::XmpApplyProgress(progress) => assert!(progress.completed <= progress.total),
                _ => panic!("XMP 적용/진행 이벤트 필요"),
            }
        };
        assert_eq!(outcome.photos.len(), 1);
        assert_eq!(outcome.photos[0].spec, external);
        assert_eq!(
            outcome.review.rows[0].status,
            super::super::batch_xmp::RowStatus::Applied
        );
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        let stored = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
        assert_eq!(stored.spec, external);
        assert_eq!(stored.sync_state, "synced");
        assert_eq!(fs::read(photo.path.with_extension("xmp")).unwrap(), bytes);
    }

    /// UI가 DB 작업 시작 전에 취소해도 취소 의도를 초기화하지 않는다.
    #[test]
    fn cancel_before_import_starts_is_preserved() {
        let (dir, db, _photo) = fixture();
        let gate = Arc::new(std::sync::Barrier::new(2));
        let worker_gate = gate.clone();
        let first_wake = AtomicBool::new(true);
        let worker = Worker::start(
            db,
            Arc::new(move || {
                if first_wake.swap(false, Ordering::Relaxed) {
                    worker_gate.wait();
                }
            }),
        );
        worker
            .request(Command::Import(dir.path().to_path_buf()))
            .unwrap();
        worker.cancel_import();
        gate.wait();
        // 초기 Page는 가져오기 요청보다 먼저 발생한다.
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        loop {
            if matches!(
                worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
                Event::Progress {
                    imported: 0,
                    failed: 0,
                    canceled: true,
                    done: true,
                    ..
                }
            ) {
                break;
            }
        }
    }

    /// 세션 worker는 시작 시 소스 목록을 보내고, 컬렉션 변경 뒤 목록·페이지를 다시 보낸다.
    /// 가져오기 진행은 현재 가져오기 ID를 싣고, 새 사진이 없으면 완료 후 목록에서 빠진다.
    #[test]
    fn session_worker_publishes_sources_and_applies_collection_changes() {
        let (dir, db, photo) = fixture();
        let worker = Worker::start_session(db, Arc::new(|| {}));
        let next_sources = |worker: &Worker| loop {
            if let Event::Sources(result) =
                worker.events.recv_timeout(Duration::from_secs(15)).unwrap()
            {
                break result.unwrap();
            }
        };
        let initial = next_sources(&worker);
        assert_eq!(initial.total, 1);
        assert_eq!(initial.imports.len(), 1);
        worker
            .request(Command::Collection(CollectionChange::Create {
                name: "베스트".into(),
                photos: vec![photo.id.clone()],
            }))
            .unwrap();
        loop {
            match worker.events.recv_timeout(Duration::from_secs(15)).unwrap() {
                Event::CollectionChanged(result) => {
                    assert!(result.unwrap().contains("1장"));
                    break;
                }
                Event::Error { message, .. } => panic!("{message}"),
                _ => {}
            }
        }
        let changed = next_sources(&worker);
        let user: Vec<_> = changed.collections.iter().filter(|c| !c.quick).collect();
        assert_eq!(user.len(), 1);
        assert_eq!(user[0].photos, 1);
        let id = user[0].id;
        let quick = changed.quick_collection().unwrap().id;
        for (change, expected) in [
            (
                CollectionChange::Toggle {
                    id: quick,
                    photos: vec![photo.id.clone()],
                },
                "넣었습니다",
            ),
            (CollectionChange::Clear(quick), "1장을 비웠습니다"),
            (CollectionChange::Delete(quick), "지울 수 없습니다"),
            (
                CollectionChange::CreateSmart {
                    name: "모두".into(),
                    filter: crate::workspace::encode_smart_filter(&Filter::default()),
                },
                "저장했습니다",
            ),
        ] {
            worker.request(Command::Collection(change)).unwrap();
            loop {
                if let Event::CollectionChanged(result) =
                    worker.events.recv_timeout(Duration::from_secs(15)).unwrap()
                {
                    let text = result.unwrap_or_else(|error| error);
                    assert!(text.contains(expected), "{text}");
                    break;
                }
            }
        }
        worker
            .request(Command::Collection(CollectionChange::Create {
                name: "베스트".into(),
                photos: Vec::new(),
            }))
            .unwrap();
        loop {
            if let Event::CollectionChanged(result) =
                worker.events.recv_timeout(Duration::from_secs(15)).unwrap()
            {
                assert!(result.unwrap_err().contains("같은 이름"));
                break;
            }
        }
        let filter = Filter {
            source: photo_catalog::Source::Collection(id),
            ..Default::default()
        };
        let generation = worker.page(0, filter.clone()).unwrap();
        loop {
            if let Event::Page {
                generation: g,
                total,
                filter: f,
                ..
            } = worker.events.recv_timeout(Duration::from_secs(15)).unwrap()
                && g == generation
            {
                assert_eq!((total, f), (1, filter.clone()));
                break;
            }
        }
        // 해독할 수 없는 파일만 있는 가져오기: 진행 중 목록에 나타났다가 완료 후 빠진다.
        let card = dir.path().join("card");
        fs::create_dir_all(&card).unwrap();
        fs::write(card.join("x.ARW"), b"not raw").unwrap();
        worker.request(Command::Import(card)).unwrap();
        let mut unit = None;
        let mut live_listed = false;
        loop {
            match worker.events.recv_timeout(Duration::from_secs(15)).unwrap() {
                Event::Progress {
                    import_id, done, ..
                } => {
                    assert!(import_id.is_some());
                    unit = import_id;
                    if done {
                        break;
                    }
                }
                Event::Sources(Ok(sources)) if unit.is_some() => {
                    live_listed |= sources.imports.iter().any(|i| Some(i.id) == unit);
                }
                _ => {}
            }
        }
        assert!(live_listed);
        let after = next_sources(&worker);
        assert!(after.imports.iter().all(|i| Some(i.id) != unit));
        assert_eq!(after.total, 1);
        // 카탈로그에서 제거하면 원본은 남고 목록·페이지가 다시 온다.
        worker
            .request(Command::RemovePhotos(vec![photo.id.clone()]))
            .unwrap();
        loop {
            if let Event::PhotosRemoved(result) =
                worker.events.recv_timeout(Duration::from_secs(15)).unwrap()
            {
                assert_eq!(result.unwrap(), 1);
                break;
            }
        }
        assert_eq!(next_sources(&worker).total, 0);
        assert!(photo.path.exists());
    }

    /// 원본이 사라졌을 때 실패를 표시하고 DB의 편집·안정 ID는 유지한다.
    #[test]
    fn missing_thumbnail_source_is_marked_offline_without_deletion() {
        let (_dir, db, photo) = fixture();
        fs::remove_file(&photo.path).unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        assert!(validate_source(&mut catalog, &photo).is_err());
        let stored = catalog.load(&photo.id).unwrap();
        assert!(!stored.online);
        assert_eq!(catalog.count().unwrap(), 1);
    }

    /// 이미 세로 저장된 프리뷰에 회전을 두 번 적용하지 않는다.
    #[test]
    fn already_oriented_preview_is_not_rotated_twice() {
        let rotation = Orientation::from_libraw_flip(6);
        assert_eq!(
            preview_orientation(rotation, (6000, 4000), (400, 600)),
            Orientation::NORMAL
        );
        assert_eq!(
            preview_orientation(rotation, (6000, 4000), (600, 400)),
            rotation
        );
    }

    /// libjpeg 없이 빌드된 LibRaw는 손실 DNG를 열기부터 형식 미지원으로 거부한다(ADR-0109).
    /// 그런 빌드에서 이 파일은 등록 대상이 아니라 **거부 대상**이므로 호출 측이 따로 확인한다.
    #[cfg(feature = "libraw")]
    fn rejected_without_libjpeg(path: &Path) -> bool {
        !photo_raw::BuildInfo::query().supports_lossy_dng()
            && path
                .file_name()
                .is_some_and(|name| name == "Adobe_5D3_lossy.DNG")
    }

    /// 실제 코퍼스 15장 메타 등록·JPEG/센서 폴백·재등록 시 XMP 비파괴를 검증한다.
    /// libjpeg 없는 빌드는 손실 DNG 1장을 거부하고 나머지 14장을 같은 방식으로 본다.
    #[cfg(feature = "libraw")]
    #[test]
    fn corpus_import_and_thumbnail_routes() {
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
        if !corpus.join("Canon_5D_Mark_IV.CR2").is_file() {
            eprintln!("SKIP: 로컬 RAW 코퍼스 없음");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        // 공개 매니페스트의 고정된 file 행만 검사한다. 로컬 오너 표본 추가가
        // 기존 15장 기준선(2026-09-23 Adobe 손실/무손실 DNG 추가)의 개수/경로 기대값을 바꾸지 않아야 한다.
        let baseline: std::collections::HashSet<_> =
            include_str!("../../../assets/test-raw/manifest.toml")
                .lines()
                .filter_map(|line| line.strip_prefix("file = \"")?.strip_suffix('"'))
                .collect();
        assert_eq!(
            baseline.len(),
            15,
            "공개 코퍼스 변경 시 기대 경로 수도 갱신할 것"
        );
        let mut scan = scan_for(&corpus);
        let (mut total, mut camera, mut sensor) = (0, 0, 0);
        while let Some(step) = scan.next() {
            let Some(path) = step.unwrap() else {
                continue;
            };
            if !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| baseline.contains(name))
            {
                continue;
            }
            if rejected_without_libjpeg(&path) {
                assert_eq!(
                    source_registration(&path, None).err().as_deref(),
                    Some("지원하지 않는 파일 형식입니다")
                );
                continue;
            }
            let photo =
                register_source(&mut catalog, source_registration(&path, None).unwrap()).unwrap();
            assert!(photo.metadata.width > 0 && !photo.metadata.model.is_empty());
            assert!(photo.metadata.capture.as_ref().unwrap().iso.is_some());
            assert_eq!(
                register_source(&mut catalog, source_registration(&path, None).unwrap())
                    .unwrap()
                    .id,
                photo.id
            );
            match thumbnail(&path, None).unwrap_or_else(|e| panic!("{}: {e}", path.display())) {
                Thumb::Cached(_) => panic!("직접 디코딩에 캐시 경로가 반환됨"),
                Thumb::Camera(pixels) => {
                    camera += 1;
                    assert!(pixels.width <= THUMB_EDGE && pixels.height <= THUMB_EDGE);
                }
                Thumb::Sensor { frame, .. } => {
                    sensor += 1;
                    assert!(frame.metadata.active_area.width > 0);
                }
            }
            total += 1;
        }
        let jpeg = photo_raw::BuildInfo::query().supports_lossy_dng();
        let expected = if jpeg { (15, 13, 2) } else { (14, 12, 2) };
        assert_eq!((total, camera, sensor), expected);
        assert_eq!(catalog.count().unwrap(), expected.0);
    }

    /// 실제 혼합 RAW 15종(libjpeg 없는 빌드는 14종)을 제한 chunk로 등록하고 재등록에서
    /// ID·편집/XMP 초기값을 유지한다.
    #[cfg(feature = "libraw")]
    #[test]
    fn corpus_chunk_import_is_resumable_and_stable() {
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
        if !corpus.join("Canon_5D_Mark_IV.CR2").is_file() {
            eprintln!("SKIP: 로컬 RAW 코퍼스 없음");
            return;
        }
        let baseline: std::collections::HashSet<_> =
            include_str!("../../../assets/test-raw/manifest.toml")
                .lines()
                .filter_map(|line| line.strip_prefix("file = \"")?.strip_suffix('"'))
                .collect();
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let mut scan = scan_for(&corpus);
        let mut requests = Vec::new();
        while let Some(step) = scan.next() {
            let Some(path) = step.unwrap() else {
                continue;
            };
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| baseline.contains(name))
            {
                if rejected_without_libjpeg(&path) {
                    assert!(import_request(&path).is_err(), "손실 DNG 거부");
                    continue;
                }
                requests.push(import_request(&path).unwrap());
            }
        }
        let expected = if photo_raw::BuildInfo::query().supports_lossy_dng() {
            15
        } else {
            14
        };
        assert_eq!(requests.len(), expected);
        let repeated = requests.clone();
        let first = catalog.register_many(requests).unwrap();
        assert!(first.failures.is_empty());
        assert_eq!(first.photos.len(), expected);
        assert!(first.photos.iter().all(|photo| photo.revision == 1));
        let ids: std::collections::HashSet<_> =
            first.photos.iter().map(|photo| photo.id.clone()).collect();
        drop(catalog);
        let mut catalog = Catalog::open(&db).unwrap();
        let second = catalog.register_many(repeated).unwrap();
        assert!(second.failures.is_empty());
        assert_eq!(
            second
                .photos
                .iter()
                .map(|photo| photo.id.clone())
                .collect::<std::collections::HashSet<_>>(),
            ids
        );
        assert_eq!(catalog.count().unwrap(), expected as u64);
    }

    /// 디코딩할 수 없는 원본도 검증된 캐시로 표시하며 오래된 편집/오프라인 캐시는 사용하지 않는다.
    #[test]
    fn worker_uses_disk_cache_without_raw_decode_and_rejects_stale_sources() {
        let (dir, _db, photo) = fixture();
        let mut catalog = Catalog::open(&dir.path().join("cache-test-catalog.sqlite")).unwrap();
        let mut photo = catalog
            .register(&photo.path, &PhotoMetadata::default())
            .unwrap();
        let path = dir.path().join("thumb-cache.sqlite");
        let mut store = Cache::open(&path, 128 * 1024).unwrap();
        let image = CachedImage {
            width: 1,
            height: 1,
            rgba: vec![10, 20, 30, 255],
            camera: false,
        };
        store
            .put(&CacheKey::for_photo(&photo).unwrap(), &image)
            .unwrap();
        drop(store);
        let mut cache = Some(Cache::open(&path, 128 * 1024).unwrap());
        let (result, key) = cached_thumbnail(&mut catalog, &mut cache, &photo);
        assert!(key.is_none());
        let Thumb::Cached(actual) = result.unwrap() else {
            panic!("캐시를 사용하지 않음");
        };
        assert_eq!(actual, image);
        photo.revision += 1;
        assert!(
            cached_thumbnail(&mut catalog, &mut cache, &photo)
                .0
                .is_err()
        );
        photo.revision -= 1;
        fs::remove_file(&photo.path).unwrap();
        assert!(
            cached_thumbnail(&mut catalog, &mut cache, &photo)
                .0
                .is_err()
        );
        assert!(!catalog.load(&photo.id).unwrap().online);
    }
    /// 대기 중 가시 범위가 교체되면 오래된 파일은 접근하지 않고 새 요청만 처리한다.
    #[test]
    fn stale_queued_thumbnail_never_touches_source() {
        use std::sync::Barrier;
        use std::time::Duration;
        let (dir, db, photo) = fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        let old_path = dir.path().join("old.ARW");
        fs::write(&old_path, b"raw").unwrap();
        let old = catalog
            .register(&old_path, &PhotoMetadata::default())
            .unwrap();
        fs::remove_file(&old_path).unwrap();
        let gate = Arc::new(Barrier::new(2));
        let worker_gate = gate.clone();
        let first = AtomicBool::new(true);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let worker = Worker::start(
            db.clone(),
            Arc::new(move || {
                if first.swap(false, Ordering::Relaxed) {
                    ready_tx.send(()).unwrap();
                    worker_gate.wait();
                }
            }),
        );
        ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(worker.thumbnail(old.clone()));
        worker.preview(old.clone()).unwrap();
        worker.cancel_preview();
        worker.invalidate_thumbnails();
        assert!(worker.thumbnail(photo.clone()));
        gate.wait();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
            Event::Page { .. }
        ));
        match worker.events.recv_timeout(Duration::from_secs(10)).unwrap() {
            Event::Thumbnail { id, generation, .. } => {
                assert_eq!(id, photo.id);
                assert_eq!(generation, worker.thumbnail_generation());
            }
            _ => panic!("새 가시 요청만 응답해야 함"),
        }
        assert!(
            catalog.load(&old.id).unwrap().online,
            "오래된 요청이 원본을 조회함"
        );
        worker.request(Command::Shutdown(None)).unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
            Event::Stopped
        ));
    }

    /// 큰 프리뷰는 재실행 후 디코더 없이 읽고 편집 버전이 바뀌면 재사용하지 않는다.
    #[test]
    fn large_preview_worker_reopens_cache_without_decoder() {
        use std::time::Duration;
        let (_dir, db, photo) = fixture();
        let mut path = db.as_os_str().to_os_string();
        path.push(".preview-cache.sqlite");
        let image = CachedImage {
            width: 1600,
            height: 900,
            rgba: vec![123; 1600 * 900 * 4],
            camera: false,
        };
        let mut cache = Cache::open_preview(Path::new(&path)).unwrap();
        cache
            .put(&CacheKey::for_preview(&photo).unwrap(), &image)
            .unwrap();
        drop(cache);
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
            Event::Page { .. }
        ));
        let generation = worker.preview(photo.clone()).unwrap();
        match worker.events.recv_timeout(Duration::from_secs(10)).unwrap() {
            Event::Preview { request, result } => {
                assert_eq!(request.generation, generation);
                assert_eq!(result.unwrap(), image);
            }
            _ => panic!("큰 프리뷰 응답 누락"),
        }
        worker.request(Command::Shutdown(None)).unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
            Event::Stopped
        ));
        let mut catalog = Catalog::open(&db).unwrap();
        let mut cache = Some(Cache::open_preview(Path::new(&path)).unwrap());
        let mut renderer = super::super::render::ThumbnailRenderer::default();
        let mut stale = photo;
        stale.revision += 1;
        assert!(prepare_image(&mut catalog, &mut cache, &mut renderer, &stale, 1600).is_err());
    }

    /// 실제 JPEG·센서·보정 경로 모두 큰 결과를 만들고 디스크 재사용 시 픽셀이 같다.
    #[cfg(feature = "libraw")]
    #[test]
    fn corpus_large_preview_routes_and_saved_edits() {
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
        if !corpus.join("DJI_FC6310.DNG").is_file()
            || !corpus.join("Canon_EOS_R5m2_CRAW.CR3").is_file()
        {
            eprintln!("SKIP: 큰 프리뷰 코퍼스 없음");
            return;
        }
        let Some(_ctx) = photo_gpu::GpuContext::for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let mut cache = Some(Cache::open_preview(&dir.path().join("preview.sqlite")).unwrap());
        let mut renderer = super::super::render::ThumbnailRenderer::default();
        for (name, camera) in [("DJI_FC6310.DNG", true), ("Canon_EOS_R5m2_CRAW.CR3", false)] {
            let photo = catalog
                .register(&corpus.join(name), &PhotoMetadata::default())
                .unwrap();
            let original =
                prepare_image(&mut catalog, &mut cache, &mut renderer, &photo, 1600).unwrap();
            assert_eq!(original.camera, camera);
            assert!(original.width.max(original.height) > 256);
            assert!(original.width.max(original.height) <= 1600);
            assert_eq!(
                prepare_image(&mut catalog, &mut cache, &mut renderer, &photo, 1600).unwrap(),
                original
            );
            let mut spec = photo.spec;
            spec.set_exposure_ev(-2.0);
            catalog
                .save(&photo.id, photo.revision, &spec, &photo.selection)
                .unwrap();
            let edited = catalog.load(&photo.id).unwrap();
            let changed =
                prepare_image(&mut catalog, &mut cache, &mut renderer, &edited, 1600).unwrap();
            assert!(!changed.camera);
            assert_ne!(changed.rgba, original.rgba);
        }
    }

    /// 전체 준비는 한 페이지의 ID만 보관하고 처리 직전 최신 편집을 읽는다.
    #[test]
    fn preparation_pages_are_bounded_and_load_latest_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let mut photos = Vec::new();
        for index in 0..121 {
            let path = dir.path().join(format!("sample-{index:03}.ARW"));
            fs::write(&path, b"fixture").unwrap();
            photos.push(catalog.register(&path, &PhotoMetadata::default()).unwrap());
        }
        let mut job = Preparation::new(121);
        assert_eq!(job.next(&catalog).unwrap().unwrap().id, photos[0].id);
        assert_eq!(job.ids.len(), 99);
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.5);
        catalog
            .save(&photos[1].id, 0, &spec, &Selection::default())
            .unwrap();
        assert_eq!(job.next(&catalog).unwrap().unwrap().spec, spec);
        let mut count = 2;
        while let Some(photo) = job.next(&catalog).unwrap() {
            assert_eq!(photo.id, photos[count].id);
            assert!(job.ids.len() < 100);
            count += 1;
        }
        assert_eq!(count, 121);
    }

    /// 시작 전에 누른 전체 준비 취소를 초기화하지 않으며 새 RAW 작업을 실행하지 않는다.
    #[test]
    fn cancel_before_preparation_starts_is_preserved() {
        let (_dir, db, _photo) = fixture();
        let gate = Arc::new(std::sync::Barrier::new(2));
        let worker_gate = gate.clone();
        let first_wake = AtomicBool::new(true);
        let worker = Worker::start(
            db,
            Arc::new(move || {
                if first_wake.swap(false, Ordering::Relaxed) {
                    worker_gate.wait();
                }
            }),
        );
        worker.request(Command::Prepare).unwrap();
        worker.cancel_import();
        gate.wait();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Preparing { done: false, .. }
        ));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Preparing {
                completed: 0,
                failed: 0,
                done: true,
                ..
            }
        ));
        worker.request(Command::Shutdown(None)).unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Stopped
        ));
    }

    /// 준비 실패를 계수한 뒤 정상 종료하며 정본 사진 행을 지우지 않는다.
    #[test]
    fn preparation_failure_is_counted_without_removing_photo() {
        let (_dir, db, photo) = fixture();
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        worker.request(Command::Prepare).unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Preparing { done: false, .. }
        ));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Preparing {
                completed: 1,
                failed: 1,
                done: true,
                ..
            }
        ));
        worker.request(Command::Shutdown(None)).unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Stopped
        ));
        assert!(Catalog::open(&db).unwrap().load(&photo.id).is_ok());
    }

    /// 빠르게 연속 요청한 페이지 중 최신 세대만 worker 결과로 공개한다.
    #[test]
    fn stale_page_generation_cannot_replace_latest_search() {
        let (_dir, db, _photo) = fixture();
        let gate = Arc::new(std::sync::Barrier::new(2));
        let worker_gate = gate.clone();
        let first_wake = AtomicBool::new(true);
        let worker = Worker::start(
            db,
            Arc::new(move || {
                if first_wake.swap(false, Ordering::Relaxed) {
                    worker_gate.wait();
                }
            }),
        );
        let old = Filter {
            text: "old".into(),
            ..Default::default()
        };
        let latest = Filter {
            text: "latest".into(),
            ..Default::default()
        };
        assert_eq!(worker.page(0, old).unwrap(), 1);
        assert_eq!(worker.page(0, latest.clone()).unwrap(), 2);
        gate.wait();
        let mut found_latest = false;
        for _ in 0..2 {
            match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Page { generation: 0, .. } => {}
                Event::Page {
                    generation: 2,
                    filter,
                    ..
                } if filter == latest => {
                    found_latest = true;
                    break;
                }
                Event::Page { generation, .. } => panic!("오래된 탐색 세대 공개: {generation}"),
                _ => panic!("예상하지 않은 작업 응답"),
            }
        }
        assert!(found_latest);
        worker.request(Command::Shutdown(None)).unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Stopped
        ));
    }

    /// 인접 워밍은 UI 결과를 만들지 않고 뒤따른 가시 요청이 디스크 hit로 완료된다.
    #[test]
    fn adjacent_warm_precedes_visible_thumbnail_without_upload() {
        let (_dir, db, photo) = fixture();
        let mut cache_path = db.as_os_str().to_os_string();
        cache_path.push(".thumb-cache.sqlite");
        let mut cache = Cache::open(Path::new(&cache_path), DISK_BUDGET).unwrap();
        let expected = CachedImage {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
            camera: true,
        };
        cache
            .put(&CacheKey::for_photo(&photo).unwrap(), &expected)
            .unwrap();
        drop(cache);
        let worker = Worker::start(db, Arc::new(|| {}));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Page { .. }
        ));
        assert!(worker.warm_thumbnail(photo.clone()));
        assert!(worker.thumbnail(photo));
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Thumbnail { cache_hit: true, result: Ok(image), .. } if image == expected
        ));
        assert!(matches!(worker.events.try_recv(), Err(TryRecvError::Empty)));
        worker.request(Command::Shutdown(None)).unwrap();
        assert!(matches!(
            worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Stopped
        ));
    }
}

#[cfg(test)]
mod camera_look_tests {
    use super::*;

    /// 평균 축소의 모서리와 잘못된 입력 처리를 고정한다.
    #[test]
    fn sampling_averages_pixels_and_checks_layout() {
        let rgba = [
            0, 20, 40, 255, 100, 120, 140, 255, 200, 220, 240, 255, 100, 120, 140, 255,
        ];
        assert_eq!(
            look_samples(2, 2, &rgba, 1, 1).unwrap(),
            vec![[100, 120, 140]]
        );
        assert!(look_samples(2, 2, &rgba[..4], 1, 1).is_err());
        assert!(look_samples(0, 0, &[], 1, 1).is_err());
    }

    /// 오너 Sony 표본에서 미사용 블록의 차이가 줄고 전체 PNG까지 같은 저장 곡선을 사용한다.
    #[cfg(feature = "libraw")]
    #[test]
    fn sony_camera_look_matches_and_exports() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw/Sony_A4_owner_sample.ARW");
        if !source.is_file() {
            eprintln!("SKIP: 비공개 Sony 오너 표본 없음");
            return;
        }
        let Some(ctx) = photo_gpu::GpuContext::for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sony.ARW");
        fs::copy(source, &path).unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
        let frame = Arc::new(super::super::decode(&path).unwrap());
        let mut renderer = super::super::render::ThumbnailRenderer::default();
        validate_source(&mut catalog, &photo).unwrap();
        let result = match_camera_input(&mut renderer, &photo, frame.clone()).unwrap();
        validate_source(&mut catalog, &photo).unwrap();
        eprintln!(
            "Sony camera look validation MAE: {:.3} -> {:.3}",
            result.error_before, result.error_after
        );
        assert!(result.error_after < result.error_before * 0.5);
        let mut spec = EditSpec::neutral();
        spec.set_camera_look(Some(result.look));
        // 기존 JPEG 추정 곡선의 모든 점을 공개 정밀 입력과 v2 검토로 중립부터 복원한다.
        let mut manual =
            super::super::precision::Precision::new(photo.id.clone(), EditSpec::neutral());
        manual.curve.enabled = true;
        manual.curve.values = result.look.samples().map(|p| p.map(|v| v.to_string()));
        assert_eq!(manual.result().unwrap(), spec);
        let mut reviewed =
            super::super::precision::Precision::new(photo.id.clone(), EditSpec::neutral());
        reviewed.paste = manual.copy().unwrap();
        reviewed.review().unwrap();
        assert_eq!(reviewed.result().unwrap(), spec);
        let saved = catalog
            .save(&photo.id, photo.revision, &spec, &Selection::default())
            .unwrap();
        let restored = catalog.load(&photo.id).unwrap();
        assert_eq!(restored.spec, spec);
        let merged = photo_catalog::xmp::merge(None, &spec, &Selection::default()).unwrap();
        assert_eq!(photo_catalog::xmp::parse(&merged).unwrap().spec, spec);
        let image = renderer
            .finish(Thumb::Sensor {
                frame: frame.clone(),
                spec: restored.spec,
            })
            .unwrap();
        assert!(!image.camera);
        let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
        let opened =
            super::super::render::OpenPhoto::build(&ctx, &pipeline, path, frame, 1600).unwrap();
        let dest = std::env::var_os("PHOTO_LOOK_ARTIFACT")
            .map(PathBuf::from)
            .unwrap_or_else(|| dir.path().join("look.png"));
        fs::write(
            dest.with_extension("xmp"),
            photo_core::xmp::to_xmp(&restored.spec),
        )
        .unwrap();
        let dimensions =
            super::super::render::export_png(&ctx, &pipeline, &opened, &restored.spec, &dest)
                .unwrap();
        assert_eq!(dimensions, (4624, 3080));
        assert!(fs::metadata(dest).unwrap().len() > 10000);
        // 처리 버전과 별개로 편집 revision이 증가해 기존 JPEG 캐시를 재사용하지 않는다.
        assert!(saved > photo.revision);
    }
}

/// 저장 revision·원본 해시를 확인한 기록만 새 파일에 원자 공개한다.
pub(crate) fn save_reproduction(
    catalog: &mut Catalog,
    photo: &Photo,
    destination: &Path,
    report: &str,
    stop: &AtomicBool,
) -> Result<(), String> {
    let check = |catalog: &Catalog| -> Result<(), String> {
        let current = catalog.load(&photo.id).map_err(|e| e.to_string())?;
        if current.revision != photo.revision
            || current.path != photo.path
            || current.spec != photo.spec
        {
            return Err("기록 준비 중 사진 또는 보정이 바뀌었습니다. 다시 저장하세요.".into());
        }
        Ok(())
    };
    check(catalog)?;
    let hash = catalog
        .verified_source_hash(&photo.id, || stop.load(Ordering::Relaxed))
        .map_err(|e| e.to_string())?;
    check(catalog)?;
    super::diagnostics::save(destination, &format!("원본 SHA-256: {hash}\n\n{report}"))
}
