//! 카탈로그 DB와 선택 부속 파일을 경로 제한 컨테이너로 백업·검증·복원한다.
use crate::{Action, batch_history, user_presets, workspace};
use photo_catalog::Catalog;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAGIC: &[u8; 8] = b"PEWBNDL1";
const VERSION: u32 = 1;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_BUNDLE_BYTES: u64 = 600 * 1024 * 1024;
const MAX_DATABASE_BYTES: u64 = 512 * 1024 * 1024;
const BUFFER_BYTES: usize = 64 * 1024;

/// 사용자가 백업에 포함할 수 있는 선택 부속 파일이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub workspace: bool,
    pub presets: bool,
    pub history: bool,
}

impl Default for Selection {
    /// 완전한 작업 재개를 위해 세 부속 파일을 기본 선택한다.
    fn default() -> Self {
        Self {
            workspace: true,
            presets: true,
            history: true,
        }
    }
}

/// manifest와 UI에서 공유하는 제한된 파일 역할이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Catalog,
    Workspace,
    UserPresets,
    BatchHistory,
}

impl Role {
    /// 역할마다 컨테이너와 복원 디렉터리에서 허용되는 파일명을 고정한다.
    fn file_name(self) -> &'static str {
        match self {
            Self::Catalog => "catalog.sqlite",
            Self::Workspace => "workspace.json",
            Self::UserPresets => "user-presets.json",
            Self::BatchHistory => "batch-history.json",
        }
    }

    /// 역할별 입력 상한을 반환한다.
    fn max_bytes(self) -> u64 {
        match self {
            Self::Catalog => MAX_DATABASE_BYTES,
            Self::Workspace | Self::UserPresets => 64 * 1024,
            Self::BatchHistory => 1024 * 1024,
        }
    }

    /// 선택 부속 파일 여부를 사용자 선택과 대조한다.
    fn selected(self, selection: Selection) -> bool {
        match self {
            Self::Catalog => true,
            Self::Workspace => selection.workspace,
            Self::UserPresets => selection.presets,
            Self::BatchHistory => selection.history,
        }
    }
}

/// 압축 해제 크기와 실제 크기가 달라지는 입력을 형식 수준에서 금지한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Encoding {
    Stored,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    role: Role,
    name: String,
    required: bool,
    size: u64,
    sha256: String,
    encoding: Encoding,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    created_unix_ms: u64,
    source_catalog_name: String,
    files: Vec<Entry>,
}

/// 저장 전·복원 전에 UI가 보여 주는 검토 정보다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub created_unix_ms: u64,
    pub source_catalog_name: String,
    pub files: Vec<(Role, u64)>,
    pub total_bytes: u64,
}

impl Preview {
    /// manifest에서 경로 없는 표시용 정보만 복사한다.
    fn from_manifest(manifest: &Manifest, total_bytes: u64) -> Self {
        Self {
            created_unix_ms: manifest.created_unix_ms,
            source_catalog_name: manifest.source_catalog_name.clone(),
            files: manifest
                .files
                .iter()
                .map(|entry| (entry.role, entry.size))
                .collect(),
            total_bytes,
        }
    }

    /// 선택 역할이 묶음에 실제로 존재하는지 확인한다.
    pub fn contains(&self, role: Role) -> bool {
        self.files.iter().any(|(candidate, _)| *candidate == role)
    }
}

/// 복원된 카탈로그와 선택 부속 파일의 처리 결과다.
pub struct RestoreReport {
    pub catalog: Catalog,
    pub catalog_path: PathBuf,
    pub restored: Vec<Role>,
    pub diagnostics: Vec<String>,
}

enum Review {
    Backup {
        catalog_name: String,
        preset_count: usize,
        history_count: usize,
    },
    Restore {
        source: PathBuf,
        preview: Preview,
    },
}

/// 백업·복원 사전 검토와 진행/오류를 한 모달 수명으로 관리한다.
#[derive(Default)]
pub struct State {
    review: Option<Review>,
    selection: Selection,
    pub pending: bool,
    pub error: Option<String>,
}

impl State {
    /// 현재 카탈로그의 포함 항목과 개인정보 경계를 확인하는 백업 검토를 연다.
    pub fn begin_backup(
        &mut self,
        catalog_name: String,
        preset_count: usize,
        history_count: usize,
    ) {
        self.review = Some(Review::Backup {
            catalog_name,
            preset_count,
            history_count,
        });
        self.selection = Selection::default();
        self.pending = false;
        self.error = None;
    }

    /// 파일 선택 뒤 제한 검증 진행 상태를 연다.
    pub fn begin_inspect(&mut self) {
        self.review = None;
        self.pending = true;
        self.error = None;
    }

    /// 검증된 manifest만 복원 검토에 반영하고 없는 부속 파일 선택을 끈다.
    pub fn inspected(&mut self, source: PathBuf, result: Result<Preview, String>) {
        self.pending = false;
        match result {
            Ok(preview) => {
                self.selection = Selection {
                    workspace: preview.contains(Role::Workspace),
                    presets: preview.contains(Role::UserPresets),
                    history: preview.contains(Role::BatchHistory),
                };
                self.review = Some(Review::Restore { source, preview });
                self.error = None;
            }
            Err(error) => {
                self.review = None;
                self.error = Some(error);
            }
        }
    }

    /// 저장/복원 종료 결과를 닫거나 오류와 함께 검토 화면에 남긴다.
    pub fn finished(&mut self, result: Result<String, String>) -> Option<String> {
        self.pending = false;
        match result {
            Ok(message) => {
                self.review = None;
                self.error = None;
                Some(message)
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// 묶음 검토 모달이 다른 저장/편집 동작을 막아야 하는지 반환한다.
    pub fn modal(&self) -> bool {
        self.review.is_some() || self.pending || self.error.is_some()
    }

    /// 최소 창에서도 포함 선택·개인정보·새 경로·취소를 스크롤 안에서 확인한다.
    pub fn ui(&mut self, ctx: &egui::Context) -> Action {
        if !self.modal() {
            return Action::None;
        }
        let mut action = Action::None;
        let rect = ctx.content_rect();
        crate::theme::dialog("카탈로그 작업 묶음", crate::theme::DIALOG_M)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width((rect.width() - 40.0).min(crate::theme::DIALOG_L))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height((rect.height() - 150.0).max(160.0))
                    .show(ui, |ui| {
                        if let Some(error) = &self.error {
                            ui.colored_label(egui::Color32::LIGHT_RED, error);
                        }
                        if self.pending {
                            ui.label("파일을 스트리밍으로 검사·처리하고 있습니다…");
                            ui.weak("취소하면 공개 전 임시 파일과 디렉터리만 제거합니다.");
                            return;
                        }
                        match &self.review {
                            Some(Review::Backup {
                                catalog_name,
                                preset_count,
                                history_count,
                            }) => {
                                ui.heading("작업 묶음 백업 검토");
                                ui.label(format!("카탈로그 DB: {catalog_name} (필수)"));
                                ui.checkbox(&mut self.selection.workspace, "작업 공간 설정");
                                ui.checkbox(
                                    &mut self.selection.presets,
                                    format!("사용자 사전 설정 · {preset_count}개"),
                                );
                                ui.checkbox(
                                    &mut self.selection.history,
                                    format!("일괄 작업 이력 · {history_count}건"),
                                );
                                ui.separator();
                                ui.label("카탈로그 DB에는 등록한 RAW의 원래 경로·파일명·촬영 정보가 들어 있습니다. 작업 공간에는 최근 출력 폴더가 들어 있을 수 있습니다.");
                                ui.label("RAW/XMP 원문, 썸네일·프리뷰 캐시, 출력 파일, 실행 파일은 포함하지 않습니다.");
                                ui.weak("암호화·서명되지 않은 로컬 백업입니다. 신뢰하는 저장장치에 보관하세요.");
                            }
                            Some(Review::Restore { preview, .. }) => {
                                ui.heading("작업 묶음 복원 검토");
                                ui.label(format!(
                                    "원본 카탈로그 이름: {} · 묶음 {}",
                                    preview.source_catalog_name,
                                    format_bytes(preview.total_bytes)
                                ));
                                ui.label("카탈로그 DB (필수) · 새 디렉터리의 catalog.sqlite");
                                ui.add_enabled_ui(preview.contains(Role::Workspace), |ui| {
                                    ui.checkbox(&mut self.selection.workspace, "작업 공간 설정 복원");
                                });
                                ui.add_enabled_ui(preview.contains(Role::UserPresets), |ui| {
                                    ui.checkbox(&mut self.selection.presets, "사용자 사전 설정 복원");
                                });
                                ui.add_enabled_ui(preview.contains(Role::BatchHistory), |ui| {
                                    ui.checkbox(&mut self.selection.history, "일괄 작업 이력 복원");
                                });
                                ui.separator();
                                ui.label("복원 대상은 존재하지 않는 새 디렉터리여야 합니다. 기존 파일이나 부분 복원 폴더를 덮어쓰지 않습니다.");
                                ui.label("원본 RAW는 복제되지 않습니다. 다른 PC에서는 저장된 원래 경로가 오프라인으로 보일 수 있으며 이후 재연결해야 합니다.");
                            }
                            None => {}
                        }
                    });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if self.pending {
                        if crate::theme::button(ui, "취소").clicked() {
                            action = Action::BundleCancel;
                        }
                    } else if matches!(self.review, Some(Review::Backup { .. })) {
                        if ui.button("새 묶음 파일 선택…").clicked() {
                            action = Action::BundleBackupConfirm(self.selection);
                        }
                    } else if let Some(Review::Restore { source, .. }) = &self.review
                        && ui.button("새 복원 디렉터리 선택…").clicked()
                    {
                        action = Action::BundleRestoreConfirm {
                            source: source.clone(),
                            selection: self.selection,
                        };
                    }
                    if !self.pending && crate::theme::button(ui, "닫기").clicked() {
                        action = Action::BundleClose;
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            action = if self.pending {
                Action::BundleCancel
            } else {
                Action::BundleClose
            };
        }
        action
    }
}

/// 바이트 수를 검토 UI의 짧은 이진 단위 문자열로 표시한다.
fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

enum Payload {
    File(PathBuf),
    Bytes(Vec<u8>),
}

impl Payload {
    /// manifest에 기록할 바이트 크기를 반환한다.
    fn len(&self) -> Result<u64, String> {
        match self {
            Self::File(path) => fs::metadata(path)
                .map(|metadata| metadata.len())
                .map_err(|error| error.to_string()),
            Self::Bytes(bytes) => Ok(bytes.len() as u64),
        }
    }

    /// payload를 스트리밍하며 SHA-256을 계산한다.
    fn digest(&self, cancelled: &impl Fn() -> bool) -> Result<String, String> {
        match self {
            Self::File(path) => {
                let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
                hash_reader(&mut file, cancelled)
            }
            Self::Bytes(bytes) => {
                if cancelled() {
                    return Err("작업 묶음 저장을 취소했습니다.".into());
                }
                Ok(hex_digest(Sha256::digest(bytes)))
            }
        }
    }

    /// payload를 출력 파일에 순서대로 기록한다.
    fn write_to(&self, output: &mut fs::File, cancelled: &impl Fn() -> bool) -> Result<(), String> {
        match self {
            Self::File(path) => {
                let mut input = fs::File::open(path).map_err(|error| error.to_string())?;
                copy_limited(&mut input, output, u64::MAX, cancelled).map(|_| ())
            }
            Self::Bytes(bytes) => {
                if cancelled() {
                    return Err("작업 묶음 저장을 취소했습니다.".into());
                }
                output.write_all(bytes).map_err(|error| error.to_string())
            }
        }
    }
}

/// 같은 worker 논리 시점의 DB·현재 workspace·정본 부속 파일을 새 묶음에 공개한다.
#[allow(clippy::too_many_arguments)]
pub fn create(
    catalog: &Catalog,
    catalog_path: &Path,
    destination: &Path,
    current_workspace: &workspace::State,
    presets: &user_presets::Store,
    history: &batch_history::Store,
    selection: Selection,
    cancelled: impl Fn() -> bool,
) -> Result<Preview, String> {
    if destination.exists() {
        return Err("작업 묶음 목적지에 이미 파일이 있습니다. 새 이름을 사용하세요.".into());
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staging = tempfile::tempdir_in(parent).map_err(|error| error.to_string())?;
    let database = staging.path().join("catalog.sqlite");
    catalog
        .backup(&database)
        .map_err(|error| error.to_string())?;
    if cancelled() {
        return Err("작업 묶음 저장을 취소했습니다.".into());
    }

    let mut payloads = vec![(Role::Catalog, Payload::File(database))];
    if selection.workspace {
        payloads.push((
            Role::Workspace,
            Payload::Bytes(workspace::portable_bytes(current_workspace, catalog_path)?),
        ));
    }
    if selection.presets {
        payloads.push((Role::UserPresets, Payload::Bytes(presets.portable_bytes()?)));
    }
    if selection.history {
        payloads.push((
            Role::BatchHistory,
            Payload::Bytes(history.portable_bytes()?),
        ));
    }

    let created_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64;
    let source_catalog_name = catalog_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("catalog.sqlite")
        .to_owned();
    let mut files = Vec::with_capacity(payloads.len());
    for (role, payload) in &payloads {
        let size = payload.len()?;
        if size == 0 || size > role.max_bytes() {
            return Err(format!(
                "{} 크기가 지원 범위를 벗어났습니다.",
                role.file_name()
            ));
        }
        files.push(Entry {
            role: *role,
            name: role.file_name().into(),
            required: *role == Role::Catalog,
            size,
            sha256: payload.digest(&cancelled)?,
            encoding: Encoding::Stored,
        });
    }
    let manifest = Manifest {
        version: VERSION,
        created_unix_ms,
        source_catalog_name,
        files,
    };
    validate_manifest(&manifest)?;
    let manifest_bytes = serde_json::to_vec(&manifest).map_err(|error| error.to_string())?;
    if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("작업 묶음 manifest가 64KiB를 넘습니다.".into());
    }
    let expected_size = 12_u64
        .checked_add(manifest_bytes.len() as u64)
        .and_then(|size| {
            payloads.iter().try_fold(size, |total, (_, payload)| {
                total.checked_add(payload.len().ok()?)
            })
        })
        .ok_or("작업 묶음 크기 상한입니다.")?;
    if expected_size > MAX_BUNDLE_BYTES {
        return Err("작업 묶음이 600MiB 상한을 넘습니다.".into());
    }

    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    temp.write_all(MAGIC)
        .and_then(|()| temp.write_all(&(manifest_bytes.len() as u32).to_le_bytes()))
        .and_then(|()| temp.write_all(&manifest_bytes))
        .map_err(|error| error.to_string())?;
    for (_, payload) in &payloads {
        payload.write_to(temp.as_file_mut(), &cancelled)?;
    }
    if cancelled() {
        return Err("작업 묶음 저장을 취소했습니다.".into());
    }
    temp.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    temp.persist_noclobber(destination)
        .map_err(|error| format!("새 작업 묶음 공개 실패: {}", error.error))?;
    sync_directory(parent);
    Ok(Preview::from_manifest(&manifest, expected_size))
}

/// 묶음 전체의 구조·크기·해시를 제한 읽기로 검증하고 검토 정보를 반환한다.
pub fn inspect(source: &Path, cancelled: impl Fn() -> bool) -> Result<Preview, String> {
    let (mut file, manifest, total_bytes) = read_manifest(source)?;
    for entry in &manifest.files {
        let digest = hash_exact(&mut file, entry.size, &cancelled)?;
        if digest != entry.sha256 {
            return Err(format!("{} SHA-256이 manifest와 다릅니다.", entry.name));
        }
    }
    ensure_eof(&mut file)?;
    Ok(Preview::from_manifest(&manifest, total_bytes))
}

/// 검증된 묶음을 새 디렉터리에 준비하고 선택 부속 파일을 재결합한 뒤 원자 공개한다.
pub fn restore(
    source: &Path,
    destination: &Path,
    selection: Selection,
    cancelled: impl Fn() -> bool,
) -> Result<RestoreReport, String> {
    if destination.exists() {
        return Err("복원 대상 디렉터리가 이미 있습니다. 새 경로를 선택하세요.".into());
    }
    let destination = absolute_path(destination)?;
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or("복원 대상의 상위 폴더가 없습니다.")?;
    if !parent.is_dir() {
        return Err("복원 대상의 상위 폴더가 없습니다.".into());
    }
    let (mut input, manifest, _) = read_manifest(source)?;
    let staging = tempfile::tempdir_in(parent).map_err(|error| error.to_string())?;
    let final_catalog = destination.join("catalog.sqlite");
    let mut extracted = Vec::new();
    for entry in &manifest.files {
        let path = staging.path().join(entry.role.file_name());
        let selected = entry.role.selected(selection);
        let mut output = selected
            .then(|| fs::File::create(&path).map_err(|error| error.to_string()))
            .transpose()?;
        let mut hasher = Sha256::new();
        let mut remaining = entry.size;
        let mut buffer = vec![0_u8; BUFFER_BYTES];
        while remaining > 0 {
            if cancelled() {
                return Err("작업 묶음 복원을 취소했습니다.".into());
            }
            let amount = usize::try_from(remaining.min(BUFFER_BYTES as u64)).unwrap();
            input
                .read_exact(&mut buffer[..amount])
                .map_err(|_| format!("{} payload가 절단되었습니다.", entry.name))?;
            hasher.update(&buffer[..amount]);
            if let Some(output) = &mut output {
                output
                    .write_all(&buffer[..amount])
                    .map_err(|error| error.to_string())?;
            }
            remaining -= amount as u64;
        }
        if hex_digest(hasher.finalize()) != entry.sha256 {
            return Err(format!("{} SHA-256이 manifest와 다릅니다.", entry.name));
        }
        if let Some(output) = output {
            output.sync_all().map_err(|error| error.to_string())?;
            extracted.push(entry.role);
        }
    }
    ensure_eof(&mut input)?;
    let staged_catalog = staging.path().join(Role::Catalog.file_name());
    let checked = Catalog::open(&staged_catalog).map_err(|error| error.to_string())?;
    checked.validate().map_err(|error| error.to_string())?;
    drop(checked);

    let mut diagnostics = Vec::new();
    restore_optional(
        staging.path(),
        Role::Workspace,
        "catalog.sqlite.workspace.json",
        |bytes| workspace::restore_portable(bytes, &final_catalog),
        &mut extracted,
        &mut diagnostics,
    )?;
    restore_optional(
        staging.path(),
        Role::UserPresets,
        "catalog.sqlite.presets.json",
        |bytes| user_presets::restore_portable(bytes, &final_catalog),
        &mut extracted,
        &mut diagnostics,
    )?;
    restore_optional(
        staging.path(),
        Role::BatchHistory,
        "catalog.sqlite.batch-history.json",
        batch_history::restore_portable,
        &mut extracted,
        &mut diagnostics,
    )?;
    if cancelled() {
        return Err("작업 묶음 복원을 취소했습니다.".into());
    }
    sync_directory(staging.path());
    let staging_path = staging.keep();
    if let Err(error) = fs::rename(&staging_path, &destination) {
        let _ = fs::remove_dir_all(&staging_path);
        return Err(format!("새 복원 디렉터리 공개 실패: {error}"));
    }
    sync_directory(parent);
    let catalog_path = destination.join("catalog.sqlite");
    let catalog = Catalog::open(&catalog_path).map_err(|error| error.to_string())?;
    catalog.validate().map_err(|error| error.to_string())?;
    Ok(RestoreReport {
        catalog,
        catalog_path,
        restored: extracted,
        diagnostics,
    })
}

/// 선택 파일을 새 이름과 내용으로 교체하거나, 구버전/손상이면 DB 복원을 유지하고 진단한다.
fn restore_optional(
    staging: &Path,
    role: Role,
    final_name: &str,
    rebind: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>,
    extracted: &mut Vec<Role>,
    diagnostics: &mut Vec<String>,
) -> Result<(), String> {
    if !extracted.contains(&role) {
        return Ok(());
    }
    let portable = staging.join(role.file_name());
    let bytes = fs::read(&portable).map_err(|error| error.to_string())?;
    match rebind(&bytes) {
        Ok(rebound) => {
            let final_path = staging.join(final_name);
            let mut file = fs::File::create(&final_path).map_err(|error| error.to_string())?;
            file.write_all(&rebound)
                .and_then(|()| file.sync_all())
                .map_err(|error| error.to_string())?;
            fs::remove_file(portable).map_err(|error| error.to_string())?;
        }
        Err(error) => {
            fs::remove_file(portable).map_err(|remove| remove.to_string())?;
            extracted.retain(|candidate| *candidate != role);
            diagnostics.push(format!("{} 제외: {error}", role.file_name()));
        }
    }
    Ok(())
}

/// 헤더와 manifest를 제한 읽고 파일 전체 크기와 payload 합계를 대조한다.
fn read_manifest(source: &Path) -> Result<(fs::File, Manifest, u64), String> {
    let total_bytes = fs::metadata(source)
        .map_err(|error| error.to_string())?
        .len();
    if !(13..=MAX_BUNDLE_BYTES).contains(&total_bytes) {
        return Err("작업 묶음 크기가 지원 범위를 벗어났습니다.".into());
    }
    let mut file = fs::File::open(source).map_err(|error| error.to_string())?;
    let mut magic = [0_u8; 8];
    let mut length = [0_u8; 4];
    file.read_exact(&mut magic)
        .and_then(|()| file.read_exact(&mut length))
        .map_err(|_| "작업 묶음 헤더가 절단되었습니다.".to_string())?;
    if &magic != MAGIC {
        return Err("지원하는 작업 묶음 파일이 아닙니다.".into());
    }
    let length = u32::from_le_bytes(length) as u64;
    if length == 0 || length > MAX_MANIFEST_BYTES || 12 + length > total_bytes {
        return Err("작업 묶음 manifest 크기가 잘못되었습니다.".into());
    }
    let mut bytes = vec![0_u8; length as usize];
    file.read_exact(&mut bytes)
        .map_err(|_| "작업 묶음 manifest가 절단되었습니다.".to_string())?;
    let manifest: Manifest =
        serde_json::from_slice(&bytes).map_err(|error| format!("manifest JSON 오류: {error}"))?;
    validate_manifest(&manifest)?;
    let expected = manifest
        .files
        .iter()
        .try_fold(12 + length, |total, entry| total.checked_add(entry.size));
    if expected != Some(total_bytes) {
        return Err("manifest 크기 합계와 실제 묶음 크기가 다릅니다.".into());
    }
    Ok((file, manifest, total_bytes))
}

/// 미래 버전·중복 역할·경로·상한·필수 DB 규칙을 payload 할당 전에 검증한다.
fn validate_manifest(manifest: &Manifest) -> Result<(), String> {
    if manifest.version != VERSION
        || manifest.created_unix_ms == 0
        || manifest.files.is_empty()
        || manifest.files.len() > 4
        || manifest.source_catalog_name.is_empty()
        || manifest.source_catalog_name.len() > 255
        || manifest.source_catalog_name.chars().any(char::is_control)
        || Path::new(&manifest.source_catalog_name)
            .components()
            .count()
            != 1
        || !matches!(
            Path::new(&manifest.source_catalog_name).components().next(),
            Some(Component::Normal(_))
        )
    {
        return Err("작업 묶음 버전 또는 manifest 값이 지원 범위를 벗어났습니다.".into());
    }
    let mut roles = HashSet::new();
    let mut names = HashSet::new();
    for entry in &manifest.files {
        let path = Path::new(&entry.name);
        if entry.name != entry.role.file_name()
            || path.components().count() != 1
            || !matches!(path.components().next(), Some(Component::Normal(_)))
            || !roles.insert(entry.role)
            || !names.insert(entry.name.as_str())
            || entry.size == 0
            || entry.size > entry.role.max_bytes()
            || entry.sha256.len() != 64
            || !entry
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || entry.encoding != Encoding::Stored
            || entry.required != (entry.role == Role::Catalog)
        {
            return Err("manifest 파일 역할·경로·크기·해시가 잘못되었습니다.".into());
        }
    }
    if !roles.contains(&Role::Catalog) {
        return Err("작업 묶음에 필수 카탈로그 DB가 없습니다.".into());
    }
    Ok(())
}

/// 정확한 길이만 읽으며 payload SHA-256을 계산한다.
fn hash_exact(
    input: &mut fs::File,
    mut remaining: u64,
    cancelled: &impl Fn() -> bool,
) -> Result<String, String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    while remaining > 0 {
        if cancelled() {
            return Err("작업 묶음 검증을 취소했습니다.".into());
        }
        let amount = usize::try_from(remaining.min(BUFFER_BYTES as u64)).unwrap();
        input
            .read_exact(&mut buffer[..amount])
            .map_err(|_| "작업 묶음 payload가 절단되었습니다.".to_string())?;
        hasher.update(&buffer[..amount]);
        remaining -= amount as u64;
    }
    Ok(hex_digest(hasher.finalize()))
}

/// 파일 끝에 manifest가 설명하지 않은 바이트가 없는지 확인한다.
fn ensure_eof(input: &mut fs::File) -> Result<(), String> {
    let mut byte = [0_u8; 1];
    match input.read(&mut byte) {
        Ok(0) => Ok(()),
        Ok(_) => Err("작업 묶음 끝에 알 수 없는 데이터가 있습니다.".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// 일반 reader 전체를 제한 버퍼로 해시한다.
fn hash_reader(input: &mut impl Read, cancelled: &impl Fn() -> bool) -> Result<String, String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    loop {
        if cancelled() {
            return Err("작업 묶음 저장을 취소했습니다.".into());
        }
        let amount = input.read(&mut buffer).map_err(|error| error.to_string())?;
        if amount == 0 {
            return Ok(hex_digest(hasher.finalize()));
        }
        hasher.update(&buffer[..amount]);
    }
}

/// reader를 상한 안에서 출력으로 복사하고 실제 바이트 수를 반환한다.
fn copy_limited(
    input: &mut impl Read,
    output: &mut impl Write,
    limit: u64,
    cancelled: &impl Fn() -> bool,
) -> Result<u64, String> {
    let mut copied = 0_u64;
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    loop {
        if cancelled() {
            return Err("작업 묶음 저장을 취소했습니다.".into());
        }
        let amount = input.read(&mut buffer).map_err(|error| error.to_string())?;
        if amount == 0 {
            return Ok(copied);
        }
        copied = copied
            .checked_add(amount as u64)
            .filter(|total| *total <= limit)
            .ok_or("복사 크기 상한을 넘었습니다.")?;
        output
            .write_all(&buffer[..amount])
            .map_err(|error| error.to_string())?;
    }
}

/// SHA-256 바이트를 의존성 없는 소문자 16진 문자열로 바꾼다.
fn hex_digest(bytes: impl AsRef<[u8]>) -> String {
    use std::fmt::Write as _;
    let mut output = String::with_capacity(bytes.as_ref().len() * 2);
    for byte in bytes.as_ref() {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

/// 상대 복원 경로를 현재 작업 디렉터리 기준 절대 경로로 고정한다.
fn absolute_path(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|directory| directory.join(path))
            .map_err(|error| error.to_string())
    }
}

/// 가능한 플랫폼에서 디렉터리 엔트리를 동기화하고 비지원 오류는 데이터 파일 성공과 분리한다.
fn sync_directory(path: &Path) {
    if let Ok(directory) = fs::File::open(path) {
        let _ = directory.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::PhotoMetadata;
    use std::sync::{Arc, Barrier};
    use std::time::Instant;

    /// 실제 DB와 세 부속 파일을 묶고 새 디렉터리 복원·경로 재결합을 확인한다.
    #[test]
    fn complete_roundtrip_rebinds_optional_files() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("원본.sqlite");
        let raw = dir.path().join("사진.raw");
        fs::write(&raw, b"raw").unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let (mut presets, _) = user_presets::Store::open(&db);
        presets
            .change(user_presets::Change::Add(
                user_presets::Definition::capture("정의".into(), [true, false, false], &photo.spec),
            ))
            .unwrap();
        let (history, _) = batch_history::Store::open(&db);
        let package = dir.path().join("작업.pewb");
        let preview = create(
            &catalog,
            &db,
            &package,
            &workspace::State::default(),
            &presets,
            &history,
            Selection::default(),
            || false,
        )
        .unwrap();
        assert_eq!(preview.files.len(), 4);
        assert_eq!(inspect(&package, || false).unwrap(), preview);

        let destination = dir.path().join("복원 작업");
        let report = restore(&package, &destination, Selection::default(), || false).unwrap();
        assert_eq!(report.catalog.count().unwrap(), 1);
        assert!(report.diagnostics.is_empty());
        assert_eq!(report.restored.len(), 4);
        assert!(destination.join("catalog.sqlite").is_file());
        assert!(!destination.join("workspace.json").exists());
        let workspace = workspace::Store::open(&report.catalog_path)
            .1
            .unwrap()
            .unwrap();
        assert_eq!(workspace.catalog, report.catalog_path);
        let definitions = user_presets::Store::open(&report.catalog_path).1.unwrap();
        assert_eq!(definitions.definitions.len(), 1);
        assert!(batch_history::Store::open(&report.catalog_path).1.is_ok());
        assert_eq!(fs::read(&raw).unwrap(), b"raw");
    }

    /// 사전 설정만 참조하는 래스터 격자도 DB 백업과 함께 옮겨져, 복원한 카탈로그에서
    /// 적용·저장·정리 판단이 원본과 같다(로드맵120 D1).
    #[test]
    fn preset_raster_grids_travel_with_bundle() {
        use photo_core::{masks, raster_mask::RasterMask};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("원본.sqlite");
        let raw = dir.path().join("사진.raw");
        fs::write(&raw, b"raw").unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let grid = RasterMask::from_alpha(4, 4, (0..16).map(|v| v * 16).collect()).unwrap();
        let id = catalog.put_mask_raster(&grid).unwrap();
        let mut preset_masks = masks::Masks::default();
        preset_masks.0[0] = masks::Mask::raster(id.0);
        let (mut presets, _) = user_presets::Store::open(&db);
        let mut definition = user_presets::Definition::capture(
            "격자 사전 설정".into(),
            [true, false, false],
            &photo.spec,
        );
        definition.masks = Some(preset_masks.values().to_vec());
        presets
            .change(user_presets::Change::Add(definition))
            .unwrap();
        // 편집은 격자를 참조하지 않으므로 사전 설정만이 보존 근거다.
        assert_eq!(
            catalog
                .mask_raster_usage(&Default::default())
                .unwrap()
                .unreferenced,
            1
        );
        let (history, _) = batch_history::Store::open(&db);
        let package = dir.path().join("격자.pewb");
        create(
            &catalog,
            &db,
            &package,
            &workspace::State::default(),
            &presets,
            &history,
            Selection::default(),
            || false,
        )
        .unwrap();

        let report = restore(
            &package,
            &dir.path().join("다른 카탈로그"),
            Selection::default(),
            || false,
        )
        .unwrap();
        let (restored_presets, loaded) = user_presets::Store::open(&report.catalog_path);
        let definitions = loaded.unwrap().definitions;
        let keep = restored_presets.raster_ids().unwrap();
        assert_eq!(keep, std::collections::HashSet::from([id]));
        let mut restored = report.catalog;
        assert_eq!(restored.mask_raster(&id).unwrap(), Some(grid));
        let usage = restored.mask_raster_usage(&keep).unwrap();
        assert_eq!((usage.rows, usage.unreferenced), (1, 0));
        // 복원한 사진에 사전 설정을 적용해 저장하면 격자 누락 없이 통과한다.
        let target = restored.list(0, 1).unwrap().remove(0);
        let applied = definitions[0].apply(&target.spec, 100).unwrap();
        assert!(restored.missing_mask_rasters(&applied).unwrap().is_empty());
        restored
            .save(&target.id, target.revision, &applied, &target.selection)
            .unwrap();
        // 이제 복원한 편집도 격자를 참조하므로 사전 설정 없이도 정리되지 않는다.
        assert_eq!(
            restored
                .prune_unreferenced_mask_rasters(&Default::default())
                .unwrap(),
            0
        );
        assert!(restored.mask_raster(&id).unwrap().is_some());
    }

    /// 해시 손상·절단·추가 바이트·기존 대상·취소에서 묶음과 대상 경로를 보존한다.
    #[test]
    fn corruption_collision_and_cancellation_leave_no_partial_restore() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let catalog = Catalog::open(&db).unwrap();
        let (presets, _) = user_presets::Store::open(&db);
        let (history, _) = batch_history::Store::open(&db);
        let package = dir.path().join("bundle");
        create(
            &catalog,
            &db,
            &package,
            &workspace::State::default(),
            &presets,
            &history,
            Selection::default(),
            || false,
        )
        .unwrap();
        let original = fs::read(&package).unwrap();
        for (index, bytes) in [
            {
                let mut bytes = original.clone();
                *bytes.last_mut().unwrap() ^= 1;
                bytes
            },
            original[..original.len() - 1].to_vec(),
            {
                let mut bytes = original.clone();
                bytes.push(0);
                bytes
            },
        ]
        .into_iter()
        .enumerate()
        {
            let broken = dir.path().join(format!("broken-{index}"));
            fs::write(&broken, bytes).unwrap();
            let destination = dir.path().join(format!("restore-{index}"));
            assert!(inspect(&broken, || false).is_err());
            assert!(restore(&broken, &destination, Selection::default(), || false).is_err());
            assert!(!destination.exists());
        }
        let existing = dir.path().join("existing");
        fs::create_dir(&existing).unwrap();
        fs::write(existing.join("keep"), b"keep").unwrap();
        assert!(restore(&package, &existing, Selection::default(), || false).is_err());
        assert_eq!(fs::read(existing.join("keep")).unwrap(), b"keep");
        let canceled = dir.path().join("canceled");
        assert!(restore(&package, &canceled, Selection::default(), || true).is_err());
        assert!(!canceled.exists());
        assert_eq!(fs::read(&package).unwrap(), original);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let locked = dir.path().join("locked");
            fs::create_dir(&locked).unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
            let denied_bundle = locked.join("denied.pewb");
            let denied_restore = locked.join("denied-restore");
            assert!(
                create(
                    &catalog,
                    &db,
                    &denied_bundle,
                    &workspace::State::default(),
                    &presets,
                    &history,
                    Selection::default(),
                    || false,
                )
                .is_err()
            );
            assert!(restore(&package, &denied_restore, Selection::default(), || false).is_err());
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
            assert!(!denied_bundle.exists());
            assert!(!denied_restore.exists());
        }
    }

    /// 중복 역할·경로 탈출·미래 버전·압축 표기를 payload 읽기 전에 거부한다.
    #[test]
    fn malicious_manifest_is_rejected_before_extraction() {
        let base = Manifest {
            version: VERSION,
            created_unix_ms: 1,
            source_catalog_name: "catalog.sqlite".into(),
            files: vec![Entry {
                role: Role::Catalog,
                name: "catalog.sqlite".into(),
                required: true,
                size: 1,
                sha256: "0".repeat(64),
                encoding: Encoding::Stored,
            }],
        };
        assert!(validate_manifest(&base).is_ok());
        let mut duplicate = base.clone();
        duplicate.files.push(duplicate.files[0].clone());
        assert!(validate_manifest(&duplicate).is_err());
        let mut traversal = base.clone();
        traversal.files[0].name = "../catalog.sqlite".into();
        assert!(validate_manifest(&traversal).is_err());
        let mut future = base.clone();
        future.version += 1;
        assert!(validate_manifest(&future).is_err());
        let encoded = serde_json::to_vec(&base).unwrap();
        let text = String::from_utf8(encoded)
            .unwrap()
            .replace("stored", "deflate");
        assert!(serde_json::from_str::<Manifest>(&text).is_err());
    }

    /// 선택하지 않은 부속 파일은 DB 복원과 새 디렉터리 공개에 영향을 주지 않는다.
    #[test]
    fn optional_restore_selection_is_explicit() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let catalog = Catalog::open(&db).unwrap();
        let (presets, _) = user_presets::Store::open(&db);
        let (history, _) = batch_history::Store::open(&db);
        let package = dir.path().join("bundle");
        create(
            &catalog,
            &db,
            &package,
            &workspace::State::default(),
            &presets,
            &history,
            Selection::default(),
            || false,
        )
        .unwrap();
        let destination = dir.path().join("catalog-only");
        let report = restore(
            &package,
            &destination,
            Selection {
                workspace: false,
                presets: false,
                history: false,
            },
            || false,
        )
        .unwrap();
        assert_eq!(report.restored, vec![Role::Catalog]);
        assert!(!destination.join("catalog.sqlite.workspace.json").exists());
        assert!(!destination.join("catalog.sqlite.presets.json").exists());
        assert!(
            !destination
                .join("catalog.sqlite.batch-history.json")
                .exists()
        );
    }

    /// 선택 부속 파일의 의미 형식이 손상되면 DB 복원을 막지 않고 해당 항목만 진단·제외한다.
    #[test]
    fn invalid_optional_payload_is_removed_with_diagnostic() {
        let staging = tempfile::tempdir().unwrap();
        fs::write(staging.path().join("workspace.json"), b"{").unwrap();
        let mut extracted = vec![Role::Catalog, Role::Workspace];
        let mut diagnostics = Vec::new();
        restore_optional(
            staging.path(),
            Role::Workspace,
            "catalog.sqlite.workspace.json",
            |bytes| workspace::restore_portable(bytes, Path::new("/new/catalog.sqlite")),
            &mut extracted,
            &mut diagnostics,
        )
        .unwrap();
        assert_eq!(extracted, vec![Role::Catalog]);
        assert_eq!(diagnostics.len(), 1);
        assert!(!staging.path().join("workspace.json").exists());
        assert!(
            !staging
                .path()
                .join("catalog.sqlite.workspace.json")
                .exists()
        );
    }

    /// 두 writer와 같은 묶음 재복원은 기존 파일을 덮지 않고 각각 한 번만 성공한다.
    #[test]
    fn concurrent_publish_and_repeated_restore_have_single_winner() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        Catalog::open(&db).unwrap();
        let package = dir.path().join("bundle");
        let barrier = Arc::new(Barrier::new(2));
        let mut writers = Vec::new();
        for _ in 0..2 {
            let db = db.clone();
            let package = package.clone();
            let barrier = barrier.clone();
            writers.push(crate::spawn(move || {
                let catalog = Catalog::open(&db).unwrap();
                let (presets, _) = user_presets::Store::open(&db);
                let (history, _) = batch_history::Store::open(&db);
                barrier.wait();
                create(
                    &catalog,
                    &db,
                    &package,
                    &workspace::State::default(),
                    &presets,
                    &history,
                    Selection::default(),
                    || false,
                )
                .is_ok()
            }));
        }
        assert_eq!(
            writers
                .into_iter()
                .map(|writer| writer.join().unwrap())
                .filter(|success| *success)
                .count(),
            1
        );
        inspect(&package, || false).unwrap();

        let destination = dir.path().join("restored");
        let barrier = Arc::new(Barrier::new(2));
        let mut restorers = Vec::new();
        for _ in 0..2 {
            let source = package.clone();
            let destination = destination.clone();
            let barrier = barrier.clone();
            restorers.push(crate::spawn(move || {
                barrier.wait();
                restore(&source, &destination, Selection::default(), || false).is_ok()
            }));
        }
        assert_eq!(
            restorers
                .into_iter()
                .map(|restorer| restorer.join().unwrap())
                .filter(|success| *success)
                .count(),
            1
        );
        assert!(destination.join("catalog.sqlite").is_file());
        assert!(restore(&package, &destination, Selection::default(), || false).is_err());
    }

    /// 최소 창과 세 배율에서 검토 내용·고정 버튼·Escape 행동을 확인한다.
    #[test]
    fn review_ui_is_scrollable_keyboard_reachable_and_cancelable() {
        for scale in [1.0, 1.5, 2.0] {
            let mut state = State::default();
            state.begin_backup("사진.sqlite".into(), 64, 100);
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        state.ui(ctx);
                    },
                ));
            }
            let output = output.unwrap();
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| shape_has_text(&shape.shape, "새 묶음 파일 선택…"))
            );
            let mut action = Action::None;
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                    ..Default::default()
                },
                |ctx| action = state.ui(ctx),
            );
            assert!(matches!(action, Action::BundleClose));

            state.begin_inspect();
            let _ = ctx.run(egui::RawInput::default(), |ctx| action = state.ui(ctx));
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                    ..Default::default()
                },
                |ctx| action = state.ui(ctx),
            );
            assert!(matches!(action, Action::BundleCancel));
        }
    }

    /// 실제 RAW는 묶음에 복제하지 않고 복원 DB가 같은 읽기 전용 원본 경로를 가리킨다.
    #[cfg(feature = "libraw")]
    #[test]
    fn actual_raw_remains_external_and_byte_identical() {
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
        assert!(source.is_file(), "실제 RAW 코퍼스 필요");
        let source = fs::canonicalize(source).unwrap();
        let before = hash_reader(&mut fs::File::open(&source).unwrap(), &|| false).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = catalog
            .register(&source, &PhotoMetadata::default())
            .unwrap();
        let (presets, _) = user_presets::Store::open(&db);
        let (history, _) = batch_history::Store::open(&db);
        let package = dir.path().join("actual.pewb");
        create(
            &catalog,
            &db,
            &package,
            &workspace::State::default(),
            &presets,
            &history,
            Selection::default(),
            || false,
        )
        .unwrap();
        assert!(fs::metadata(&package).unwrap().len() < fs::metadata(&source).unwrap().len());
        let restored = restore(
            &package,
            &dir.path().join("restored"),
            Selection::default(),
            || false,
        )
        .unwrap();
        assert_eq!(restored.catalog.load(&photo.id).unwrap().path, source);
        let after = hash_reader(&mut fs::File::open(&source).unwrap(), &|| false).unwrap();
        assert_eq!(after, before);
    }

    /// 1만 사진·64정의·100이력의 전체 묶음/검증/복원 시간과 크기를 release에서 측정한다.
    #[test]
    #[ignore = "로드맵 21 대량 묶음 release 측정: 명시적으로 실행"]
    fn ten_thousand_photos_full_limits_probe() {
        let dir = tempfile::tempdir().unwrap();
        let source_dir = dir.path().join("raws");
        fs::create_dir(&source_dir).unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let start_seed = Instant::now();
        let mut selected = Vec::new();
        let mut first = None;
        for index in 0..10_000 {
            let path = source_dir.join(format!("synthetic-{index:05}.raw"));
            fs::write(&path, format!("synthetic bundle source {index}")).unwrap();
            let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
            if selected.len() < 100 {
                selected.push(photo.id.as_str().to_owned());
            }
            first.get_or_insert(photo);
        }
        let first = first.unwrap();
        let mut spec = first.spec;
        spec.set_exposure_ev(0.25);
        catalog
            .save(&first.id, first.revision, &spec, &first.selection)
            .unwrap();
        let first = catalog.load(&first.id).unwrap();
        let (mut presets, _) = user_presets::Store::open(&db);
        for index in 0..64 {
            presets
                .change(user_presets::Change::Add(
                    user_presets::Definition::capture(
                        format!("정의 {index:02}"),
                        [true, false, false],
                        &spec,
                    ),
                ))
                .unwrap();
        }
        let (mut history, _) = batch_history::Store::open(&db);
        for _ in 0..100 {
            history
                .append(batch_history::Entry::completed(
                    None,
                    std::slice::from_ref(&first),
                    &[],
                ))
                .unwrap();
        }
        let workspace = workspace::State {
            selected,
            ..Default::default()
        };
        let seed_seconds = start_seed.elapsed().as_secs_f64();
        let package = dir.path().join("large.pewb");
        let start_create = Instant::now();
        let preview = create(
            &catalog,
            &db,
            &package,
            &workspace,
            &presets,
            &history,
            Selection::default(),
            || false,
        )
        .unwrap();
        let create_seconds = start_create.elapsed().as_secs_f64();
        let start_inspect = Instant::now();
        inspect(&package, || false).unwrap();
        let inspect_seconds = start_inspect.elapsed().as_secs_f64();
        let start_restore = Instant::now();
        let restored = restore(
            &package,
            &dir.path().join("restored-large"),
            Selection::default(),
            || false,
        )
        .unwrap();
        let restore_seconds = start_restore.elapsed().as_secs_f64();
        assert_eq!(restored.catalog.count().unwrap(), 10_000);
        assert_eq!(
            user_presets::Store::open(&restored.catalog_path)
                .1
                .unwrap()
                .definitions
                .len(),
            64
        );
        assert_eq!(
            batch_history::Store::open(&restored.catalog_path)
                .1
                .unwrap()
                .entries
                .len(),
            100
        );
        println!(
            "bundle_10k seed_s={seed_seconds:.3} create_s={create_seconds:.3} inspect_s={inspect_seconds:.3} restore_s={restore_seconds:.3} bytes={} photos=10000 presets=64 history=100",
            preview.total_bytes
        );
    }

    /// egui 묶음 도형 안까지 내려가 검토 버튼 텍스트를 찾는다.
    fn shape_has_text(shape: &egui::epaint::Shape, label: &str) -> bool {
        match shape {
            egui::epaint::Shape::Text(text) => text.galley.text() == label,
            egui::epaint::Shape::Vec(shapes) => {
                shapes.iter().any(|shape| shape_has_text(shape, label))
            }
            _ => false,
        }
    }
}
