//! 카탈로그별 제한 일괄 이력, 원자 저장, 복원과 후속 행동 UI.
use crate::{Action, App, batch_review, library, user_presets::Definition};
use photo_catalog::{Photo, PhotoId};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const VERSION: u32 = 1;
pub const MAX_ENTRIES: usize = 100;
const MAX_ITEMS: usize = 100;
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_LABEL_BYTES: usize = 240;
const MAX_ERROR_BYTES: usize = 1_024;
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    BuiltIn {
        index: usize,
        name: String,
        strength: u8,
    },
    User {
        id: u64,
        revision: u32,
        name: String,
        groups: [bool; 3],
        #[serde(default)]
        masks: bool,
        strength: u8,
    },
    Clipboard {
        name: String,
        groups: [bool; 4],
        #[serde(default)]
        lens: bool,
        #[serde(default)]
        denoise: bool,
        #[serde(default)]
        sharpen: bool,
        #[serde(default)]
        masks: bool,
    },
    Undo,
}
impl Source {
    /// 실행 출처에서 경로와 보정 숫자를 제외한 안정 표시 스냅숏을 만든다.
    pub fn capture(source: Option<&batch_review::Source>) -> Self {
        match source {
            Some(batch_review::Source::BuiltIn { index, strength }) => Self::BuiltIn {
                index: *index,
                name: photo_core::preset::BUILT_INS
                    .get(*index)
                    .map_or("사용 불가", |preset| preset.name)
                    .to_owned(),
                strength: *strength,
            },
            Some(batch_review::Source::User {
                definition,
                strength,
            }) => Self::User {
                id: definition.id,
                revision: definition.revision,
                name: definition.name.clone(),
                groups: definition.groups,
                masks: definition.masks.is_some(),
                strength: *strength,
            },
            Some(batch_review::Source::Clipboard { name, groups, .. }) => Self::Clipboard {
                name: safe_label(name),
                groups: [groups.wb, groups.tone, groups.hsl, groups.crop],
                lens: groups.lens,
                denoise: groups.denoise,
                sharpen: groups.sharpen,
                masks: groups.masks,
            },
            None => Self::Undo,
        }
    }

    /// 정의 삭제나 이름 변경과 무관하게 당시 출처를 그대로 표시한다.
    pub fn label(&self) -> String {
        match self {
            Self::BuiltIn { name, strength, .. } => format!("기본 제공 · {name} · {strength}%"),
            Self::User { name, strength, .. } => format!("사용자 · {name} · {strength}%"),
            Self::Clipboard {
                name,
                groups,
                lens,
                denoise,
                sharpen,
                masks,
            } => {
                let mut names: Vec<_> = groups
                    .iter()
                    .zip(["WB", "노출·톤", "HSL", "자르기·수평"])
                    .filter_map(|(enabled, name)| enabled.then_some(name))
                    .collect();
                if *masks {
                    names.push("마스크 전체 교체");
                }
                if *sharpen {
                    names.push("선명화");
                }
                if *denoise {
                    names.push("노이즈 감소");
                }
                if *lens {
                    names.push("수동 렌즈");
                }
                format!("보정 복사 · {name} · {}", names.join(" · "))
            }
            Self::Undo => "일괄 되돌리기".into(),
        }
    }

    /// 과거 효과를 쓰지 않고 현재 이용 가능한 출처가 정확히 대응할 때만 재검토 출처를 만든다.
    pub fn retry(
        &self,
        definitions: &[Definition],
        clipboard: Option<photo_core::edit::EditSpec>,
        clipboard_name: &str,
        copy_groups: photo_core::copy_edits::CopyGroups,
    ) -> Result<batch_review::Source, String> {
        match self {
            Self::BuiltIn {
                index, strength, ..
            } if *index < photo_core::preset::BUILT_INS.len() => {
                Ok(batch_review::Source::BuiltIn {
                    index: *index,
                    strength: *strength,
                })
            }
            Self::User {
                id,
                revision,
                name,
                groups,
                masks,
                strength,
            } => definitions
                .iter()
                .find(|definition| {
                    definition.id == *id
                        && definition.revision == *revision
                        && definition.name == *name
                        && definition.groups == *groups
                        && definition.masks.is_some() == *masks
                })
                .cloned()
                .map(|definition| batch_review::Source::User {
                    definition,
                    strength: *strength,
                })
                .ok_or_else(|| {
                    "당시 사용자 정의가 없거나 바뀌었습니다. 현재 목록에서 다시 선택하세요.".into()
                }),
            Self::Clipboard {
                name,
                groups,
                lens,
                denoise,
                sharpen,
                masks,
            } if clipboard.is_some()
                && copy_groups.lens == *lens
                && copy_groups.denoise == *denoise
                && copy_groups.sharpen == *sharpen
                && copy_groups.masks == *masks
                && clipboard_name == name
                && [
                    copy_groups.wb,
                    copy_groups.tone,
                    copy_groups.hsl,
                    copy_groups.crop,
                ] == *groups =>
            {
                Ok(batch_review::Source::Clipboard {
                    spec: Box::new(clipboard.unwrap()),
                    name: name.clone(),
                    groups: copy_groups,
                })
            }
            Self::Clipboard { .. } => Err(
                "당시와 같은 복사 원본·그룹이 없습니다. 현재 복사 원본을 다시 준비하세요.".into(),
            ),
            Self::Undo => Err("과거 되돌리기 결과는 다시 실행할 수 없습니다.".into()),
            Self::BuiltIn { .. } => Err("기본 제공 정의를 찾을 수 없습니다.".into()),
        }
    }

    /// 저장된 출처의 범위와 문자열을 검증한다.
    fn validate(&self) -> Result<(), String> {
        let (label, strength) = match self {
            Self::BuiltIn {
                index,
                name,
                strength,
            } => {
                if *index >= photo_core::preset::BUILT_INS.len() {
                    return Err("기본 제공 출처 번호가 잘못되었습니다.".into());
                }
                (name, Some(*strength))
            }
            Self::User {
                id,
                revision,
                name,
                groups,
                masks,
                strength,
            } => {
                if *id == 0 || *revision == 0 || (!*masks && !groups.iter().any(|value| *value)) {
                    return Err("사용자 출처 식별자 또는 그룹이 잘못되었습니다.".into());
                }
                (name, Some(*strength))
            }
            Self::Clipboard {
                name,
                groups,
                lens,
                denoise,
                sharpen,
                masks,
            } => {
                if !*masks && !*sharpen && !*denoise && !*lens && !groups.iter().any(|value| *value)
                {
                    return Err("복사 출처 그룹이 비어 있습니다.".into());
                }
                (name, None)
            }
            Self::Undo => return Ok(()),
        };
        if label.is_empty()
            || label.len() > MAX_LABEL_BYTES
            || label.chars().any(char::is_control)
            || strength.is_some_and(|value| value > 100)
        {
            return Err("출처 이름 또는 강도가 범위를 벗어났습니다.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Success,
    Failure,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub photo_id: String,
    pub outcome: Outcome,
    pub before_revision: i64,
    pub after_revision: Option<i64>,
    pub error: Option<String>,
}
impl Item {
    /// 사진 결과 하나가 안정 ID와 일관된 revision/오류 조합인지 확인한다.
    fn validate(&self) -> Result<(), String> {
        if PhotoId::parse(&self.photo_id).is_none() || self.before_revision < 0 {
            return Err("사진 ID 또는 이전 revision이 잘못되었습니다.".into());
        }
        match self.outcome {
            Outcome::Success
                if self
                    .after_revision
                    .is_some_and(|after| after > self.before_revision)
                    && self.error.is_none() =>
            {
                Ok(())
            }
            Outcome::Failure
                if self.after_revision.is_none()
                    && self.error.as_ref().is_some_and(|error| {
                        !error.is_empty() && error.len() <= MAX_ERROR_BYTES
                    }) =>
            {
                Ok(())
            }
            _ => Err("사진 결과와 revision/오류 조합이 맞지 않습니다.".into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub created_unix_ms: u64,
    pub source: Source,
    pub items: Vec<Item>,
}
impl Entry {
    /// 실제 저장 결과를 경로 없는 이력 항목으로 고정한다.
    pub fn completed(
        source: Option<&batch_review::Source>,
        photos: &[Photo],
        failed: &[batch_review::Failure],
    ) -> Self {
        let created_unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let id = format!(
            "{created_unix_ms:016x}-{:08x}-{sequence:016x}",
            std::process::id()
        );
        let mut items = Vec::with_capacity(photos.len() + failed.len());
        items.extend(photos.iter().map(|photo| Item {
            photo_id: photo.id.as_str().into(),
            outcome: Outcome::Success,
            before_revision: photo.revision.saturating_sub(1),
            after_revision: Some(photo.revision),
            error: None,
        }));
        items.extend(failed.iter().map(|failure| Item {
            photo_id: failure.photo.id.as_str().into(),
            outcome: Outcome::Failure,
            before_revision: failure.photo.revision,
            after_revision: None,
            error: Some(truncate(&failure.error, MAX_ERROR_BYTES)),
        }));
        Self {
            id,
            created_unix_ms,
            source: Source::capture(source),
            items,
        }
    }

    /// 결과 집계를 목록의 짧은 한 줄로 만든다.
    pub fn summary(&self) -> String {
        let success = self
            .items
            .iter()
            .filter(|item| item.outcome == Outcome::Success)
            .count();
        format!(
            "{} · 성공 {success} · 실패 {}",
            self.source.label(),
            self.items.len() - success
        )
    }

    /// 항목 ID, 시각, 출처와 중복 없는 사진 결과를 검증한다.
    fn validate(&self) -> Result<(), String> {
        if self.id.is_empty()
            || self.id.len() > 80
            || self.id.chars().any(char::is_control)
            || self.created_unix_ms == 0
            || self.items.is_empty()
            || self.items.len() > MAX_ITEMS
        {
            return Err("이력 항목 식별자·시각·사진 수가 잘못되었습니다.".into());
        }
        self.source.validate()?;
        for (index, item) in self.items.iter().enumerate() {
            item.validate()?;
            if self.items[..index]
                .iter()
                .any(|other| other.photo_id == item.photo_id)
            {
                return Err("이력 항목에 사진 ID가 중복됩니다.".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    version: u32,
    pub entries: Vec<Entry>,
}
impl Default for Collection {
    /// 이력이 없는 카탈로그의 v1 빈 정본을 만든다.
    fn default() -> Self {
        Self {
            version: VERSION,
            entries: Vec::new(),
        }
    }
}
impl Collection {
    /// 형식 버전, 개수, 최신 우선 순서와 항목 내용을 검증한다.
    fn validate(&self) -> Result<(), String> {
        if self.version != VERSION || self.entries.len() > MAX_ENTRIES {
            return Err("일괄 이력 버전 또는 100건 상한을 확인하세요.".into());
        }
        for (index, entry) in self.entries.iter().enumerate() {
            entry.validate()?;
            if self.entries[..index]
                .iter()
                .any(|other| other.id == entry.id)
                || self.entries[..index]
                    .last()
                    .is_some_and(|newer| newer.created_unix_ms < entry.created_unix_ms)
            {
                return Err("일괄 이력 ID 또는 시간 순서가 잘못되었습니다.".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub enum Change {
    Delete(String),
    Clear,
}

pub struct Store {
    path: PathBuf,
    expected: Option<Vec<u8>>,
    state: Collection,
    writable: bool,
}
impl Store {
    /// worker가 직렬화한 현재 이력 정본을 이동 묶음용 JSON으로 반환한다.
    pub fn portable_bytes(&self) -> Result<Vec<u8>, String> {
        if !self.writable {
            return Err("읽지 못한 일괄 이력 원문은 묶음에 넣지 않았습니다.".into());
        }
        self.state.validate()?;
        let bytes = serde_json::to_vec_pretty(&self.state).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("일괄 이력 원문이 1MiB를 넘습니다.".into());
        }
        Ok(bytes)
    }

    /// 카탈로그 옆 이력을 열며 손상·미래 버전은 원문 보존을 위해 쓰기 금지한다.
    pub fn open(catalog: &Path) -> (Self, Result<Collection, String>) {
        let path = catalog.with_file_name(format!(
            "{}.batch-history.json",
            catalog.file_name().unwrap_or_default().to_string_lossy()
        ));
        let mut store = Self {
            path,
            expected: None,
            state: Collection::default(),
            writable: false,
        };
        let result = store.read().and_then(|bytes| {
            if let Some(bytes) = &bytes {
                let state: Collection = serde_json::from_slice(bytes).map_err(|error| {
                    format!("일괄 이력 원문을 보존했습니다 (JSON 손상): {error}")
                })?;
                state.validate()?;
                store.state = state;
            }
            store.expected = bytes;
            store.writable = true;
            Ok(store.state.clone())
        });
        (store, result)
    }

    /// 백업 복원 대상의 기존 이력을 다른 카탈로그 것으로 간주해 연결·덮어쓰지 않는다.
    pub fn open_restored(catalog: &Path) -> (Self, Result<Collection, String>) {
        let (mut store, result) = Self::open(catalog);
        if store.expected.is_some() {
            store.state = Collection::default();
            store.writable = false;
            return (
                store,
                Err("복원 대상에 있던 기존 일괄 이력을 별도 보존하고 연결하지 않았습니다.".into()),
            );
        }
        (store, result)
    }

    /// 파일 전체 크기를 제한해 손상된 대형 입력이 메모리를 점유하지 않게 한다.
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        match fs::File::open(&self.path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|error| error.to_string())?;
                if bytes.len() as u64 > MAX_BYTES {
                    return Err("일괄 이력 원문을 보존했습니다 (1MiB 초과).".into());
                }
                Ok(Some(bytes))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("일괄 이력 원문을 읽지 못해 보존했습니다: {error}")),
        }
    }

    /// 새 결과를 최신 디스크와 ID 병합하고 상한을 적용해 원자 저장한다.
    pub fn append(&mut self, entry: Entry) -> Result<Collection, String> {
        if !self.writable {
            return Err("읽지 못한 일괄 이력 원문을 보존했습니다.".into());
        }
        entry.validate()?;
        let (lock, lock_path) = self.lock()?;
        let result = (|| {
            let current = self.read()?;
            let mut state = if current == self.expected {
                self.state.clone()
            } else {
                let bytes = current
                    .as_ref()
                    .ok_or("다른 실행이 일괄 이력을 삭제했습니다. 결과는 메모리에만 남습니다.")?;
                let state: Collection = serde_json::from_slice(bytes)
                    .map_err(|_| "다른 실행의 손상된 일괄 이력을 보존했습니다.".to_string())?;
                state.validate()?;
                state
            };
            state.entries.retain(|other| other.id != entry.id);
            state.entries.push(entry);
            state.entries.sort_by(|a, b| {
                b.created_unix_ms
                    .cmp(&a.created_unix_ms)
                    .then_with(|| b.id.cmp(&a.id))
            });
            self.persist_bounded(state)
        })();
        Self::unlock(lock, lock_path);
        result
    }

    /// 개별/전체 삭제는 열린 정본과 디스크가 같을 때만 적용해 다른 실행의 의도를 보존한다.
    pub fn change(&mut self, change: Change) -> Result<Collection, String> {
        if !self.writable {
            return Err("읽지 못한 일괄 이력 원문을 보존했습니다.".into());
        }
        let (lock, lock_path) = self.lock()?;
        let result = (|| {
            if self.read()? != self.expected {
                return Err(
                    "다른 실행이 이력을 변경했습니다. 앱을 다시 열어 최신 목록을 확인하세요."
                        .into(),
                );
            }
            let mut state = self.state.clone();
            match change {
                Change::Delete(id) => {
                    let before = state.entries.len();
                    state.entries.retain(|entry| entry.id != id);
                    if state.entries.len() == before {
                        return Err("삭제할 이력 항목이 없습니다.".into());
                    }
                }
                Change::Clear => state.entries.clear(),
            }
            self.persist_bounded(state)
        })();
        Self::unlock(lock, lock_path);
        result
    }

    /// 개수와 바이트 상한을 오래된 순서로 줄인 뒤 임시 파일 동기화·교체한다.
    fn persist_bounded(&mut self, mut state: Collection) -> Result<Collection, String> {
        state.version = VERSION;
        state.entries.truncate(MAX_ENTRIES);
        let bytes = loop {
            state.validate()?;
            let bytes = serde_json::to_vec_pretty(&state).map_err(|error| error.to_string())?;
            if bytes.len() as u64 <= MAX_BYTES {
                break bytes;
            }
            if state.entries.pop().is_none() {
                return Err("일괄 이력 한 건이 1MiB를 넘습니다.".into());
            }
        };
        let parent = self.path.parent().ok_or("일괄 이력 폴더가 없습니다.")?;
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        temp.write_all(&bytes)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|error| error.to_string())?;
        temp.persist(&self.path)
            .map_err(|error| error.to_string())?;
        if let Ok(directory) = fs::File::open(parent) {
            let _ = directory.sync_all();
        }
        self.expected = Some(bytes);
        self.state = state;
        Ok(self.state.clone())
    }

    /// 같은 이력 파일의 writer를 짧은 원자 갱신 구간 동안만 배제한다.
    fn lock(&self) -> Result<(fs::File, PathBuf), String> {
        let path = self.path.with_extension("json.lock");
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| format!("일괄 이력 저장 잠금 실패: {error}"))?;
        Ok((file, path))
    }

    /// 잠금 파일을 닫고 제거하며 제거 실패는 다음 writer가 명시적으로 감지하게 둔다.
    fn unlock(lock: fs::File, path: PathBuf) {
        drop(lock);
        let _ = fs::remove_file(path);
    }
}

/// 이동 묶음의 일괄 이력을 검증하고 현재 형식의 JSON으로 정규화한다.
pub fn restore_portable(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("일괄 이력 원문이 1MiB를 넘습니다.".into());
    }
    let state: Collection = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    state.validate()?;
    serde_json::to_vec_pretty(&state).map_err(|error| error.to_string())
}

#[derive(Clone, Debug)]
pub enum Location {
    CurrentPage(i64),
    OutsidePage(i64),
    Missing(String),
}

#[derive(Default)]
pub struct State {
    pub entries: Vec<Entry>,
    pub shown: bool,
    pub selected: usize,
    pub error: Option<String>,
    pub pending: bool,
    pub locations: HashMap<String, Location>,
    pub retry_selected: HashSet<String>,
}
impl State {
    /// 복원/변경 성공 목록을 반영하고 선택 위치를 유효 범위로 맞춘다.
    pub fn loaded(&mut self, collection: Collection) {
        self.entries = collection.entries;
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
        self.error = None;
        self.pending = false;
        self.locations.clear();
        self.retry_selected.clear();
    }

    /// 저장 실패 결과는 기존 메모리 목록 앞에만 보존하고 오류를 함께 표시한다.
    pub fn append_failed(&mut self, entry: Entry, error: String) {
        self.entries.retain(|other| other.id != entry.id);
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_ENTRIES);
        self.error = Some(format!("사진 저장은 완료됐지만 이력 저장 실패: {error}"));
    }

    /// 이력 패널을 열고 현재 선택 항목을 유지한다.
    pub fn open(&mut self) {
        self.shown = true;
    }

    /// 위치 응답을 현재 선택 항목의 사진 ID에만 반영한다.
    pub fn located(&mut self, locations: Vec<(String, Location)>) {
        let valid: HashSet<_> = self
            .entries
            .get(self.selected)
            .into_iter()
            .flat_map(|entry| entry.items.iter().map(|item| item.photo_id.as_str()))
            .collect();
        self.locations = locations
            .into_iter()
            .filter(|(id, _)| valid.contains(id.as_str()))
            .collect();
    }

    /// 목록·상세·선택 실패·삭제를 최소 창에서도 한 패널 안에서 조작한다.
    pub fn ui(&mut self, ctx: &egui::Context, busy: bool) -> Action {
        if !self.shown {
            return Action::None;
        }
        let mut action = Action::None;
        let rect = ctx.content_rect();
        crate::theme::dialog("일괄 작업 이력", crate::theme::DIALOG_M)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width((rect.width() - 40.0).min(crate::theme::DIALOG_L))
            .show(ctx, |ui| {
                if let Some(error) = &self.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
                ui.weak(format!("최근 {}건 · 최대 100건/1MiB · 원본 경로는 저장하지 않음", self.entries.len()));
                egui::ScrollArea::vertical()
                    .id_salt("batch-history")
                    .max_height((rect.height() - 250.0).max(120.0))
                    .show(ui, |ui| {
                        if self.entries.is_empty() {
                            ui.label("저장된 일괄 작업 이력이 없습니다.");
                        }
                        for (index, entry) in self.entries.iter().enumerate() {
                            if ui
                                .selectable_label(
                                    self.selected == index,
                                    format!("{} · {}", entry.summary(), timestamp_label(entry.created_unix_ms)),
                                )
                                .clicked()
                            {
                                action = Action::BatchHistorySelect(index);
                            }
                        }
                        if let Some(entry) = self.entries.get(self.selected) {
                            ui.separator();
                            ui.strong(entry.source.label());
                            ui.label("재시작 뒤 과거 성공분은 자동으로 되돌릴 수 없습니다.");
                            for item in &entry.items {
                                let short = &item.photo_id[item.photo_id.len().saturating_sub(8)..];
                                let location = match self.locations.get(&item.photo_id) {
                                    Some(Location::CurrentPage(_)) => "현재 페이지",
                                    Some(Location::OutsidePage(_)) => "페이지 밖",
                                    Some(Location::Missing(_)) => "누락/재연결 필요",
                                    None => "위치 확인 중",
                                };
                                ui.horizontal_wrapped(|ui| {
                                    if item.outcome == Outcome::Failure {
                                        let mut checked = self.retry_selected.contains(&item.photo_id);
                                        if ui.checkbox(&mut checked, "재검토").changed() {
                                            if checked { self.retry_selected.insert(item.photo_id.clone()); }
                                            else { self.retry_selected.remove(&item.photo_id); }
                                        }
                                    }
                                    ui.label(format!("{} · ID …{short} · {location}", if item.outcome == Outcome::Success { "성공" } else { "실패" }));
                                    if ui.add_enabled(!busy && !matches!(self.locations.get(&item.photo_id), Some(Location::Missing(_)) | None), egui::Button::new("사진 열기")).clicked() {
                                        action = Action::BatchHistoryOpenPhoto(item.photo_id.clone());
                                    }
                                });
                                if let Some(Location::CurrentPage(revision) | Location::OutsidePage(revision)) = self.locations.get(&item.photo_id) {
                                    let expected = item.after_revision.unwrap_or(item.before_revision);
                                    if *revision == expected {
                                        ui.weak(format!("현재 revision {revision} · 기록과 일치"));
                                    } else {
                                        ui.weak(format!("현재 revision {revision} · 기록 {expected} 이후 변경됨 · 과거 undo 금지"));
                                    }
                                }
                                if let Some(error) = &item.error { ui.weak(error); }
                                if let Some(Location::Missing(error)) = self.locations.get(&item.photo_id) { ui.weak(error); }
                            }
                        }
                    });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let retry = self.entries.get(self.selected).is_some_and(|entry| entry.source != Source::Undo) && !self.retry_selected.is_empty();
                    if ui.add_enabled(!busy && retry, egui::Button::new("선택 실패 새 기준 검토")).clicked() { action=Action::BatchHistoryRecheck; }
                    if ui.add_enabled(!busy && !self.entries.is_empty(), egui::Button::new("이 항목 삭제")).clicked() { action=Action::BatchHistoryDelete; }
                    if ui.add_enabled(!busy && !self.entries.is_empty(), egui::Button::new("전체 삭제")).clicked() { action=Action::BatchHistoryClear; }
                    if crate::theme::button(ui, "닫기").clicked() { action=Action::BatchHistoryClose; }
                });
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            action = Action::BatchHistoryClose;
        }
        action
    }
}

impl App {
    /// 이력 패널을 열고 선택 항목의 현재 카탈로그 위치를 비동기로 확인한다.
    pub(crate) fn open_batch_history(&mut self) {
        self.batch_history.open();
        self.locate_selected_history();
    }

    /// 목록 선택을 바꾸고 이전 위치·재검토 선택을 폐기한 뒤 새 위치를 확인한다.
    pub(crate) fn select_batch_history(&mut self, index: usize) {
        if index < self.batch_history.entries.len() {
            self.batch_history.selected = index;
            self.batch_history.locations.clear();
            self.batch_history.retry_selected.clear();
            self.locate_selected_history();
        }
    }

    /// 선택 항목의 모든 안정 ID를 worker에서 현재 카탈로그와 대조한다.
    fn locate_selected_history(&mut self) {
        let ids = self
            .batch_history
            .entries
            .get(self.batch_history.selected)
            .map(|entry| {
                entry
                    .items
                    .iter()
                    .map(|item| item.photo_id.clone())
                    .collect()
            });
        if let Some(ids) = ids {
            let _ = self.request(library::Command::BatchHistoryLocate(ids));
        }
    }

    /// 미저장 편집을 보호한 뒤 안정 ID로 현재 카탈로그 사진을 연다.
    pub(crate) fn open_batch_history_photo(&mut self, id: String) {
        if self.pending_edit().is_some() {
            self.batch_history.error =
                Some("현재 사진의 미저장 보정을 먼저 저장한 뒤 이력 사진을 여세요.".into());
            return;
        }
        if !matches!(
            self.batch_history.locations.get(&id),
            Some(Location::CurrentPage(_) | Location::OutsidePage(_))
        ) {
            self.batch_history.error =
                Some("사진이 누락되었거나 위치 확인이 끝나지 않았습니다.".into());
            return;
        }
        if self.request(library::Command::Resume(id)) {
            self.batch_history.shown = false;
            self.source_navigation.clear();
            self.after_save = crate::AfterSave::Opening;
            self.busy = true;
        }
    }

    /// 사용자가 체크한 과거 실패만 현재 출처와 최신 사진 기준의 새 검토로 만든다.
    pub(crate) fn recheck_batch_history(&mut self) {
        let Some(entry) = self
            .batch_history
            .entries
            .get(self.batch_history.selected)
            .cloned()
        else {
            return;
        };
        let source = match entry.source.retry(
            &self.presets.users.definitions,
            self.clipboard,
            &self.clipboard_source,
            self.copy_groups,
        ) {
            Ok(source) => source,
            Err(error) => {
                self.batch_history.error = Some(error);
                return;
            }
        };
        let ids: Vec<_> = entry
            .items
            .iter()
            .filter(|item| {
                item.outcome == Outcome::Failure
                    && self.batch_history.retry_selected.contains(&item.photo_id)
            })
            .filter_map(|item| PhotoId::parse(&item.photo_id))
            .collect();
        if ids.is_empty() {
            self.batch_history.error = Some("재검토할 실패 사진을 하나 이상 체크하세요.".into());
            return;
        }
        self.batch_history.shown = false;
        self.begin_history_batch_review(source, ids);
    }

    /// 선택한 이력 하나만 worker의 원자 저장 경로로 삭제한다.
    pub(crate) fn delete_batch_history(&mut self) {
        if let Some(entry) = self.batch_history.entries.get(self.batch_history.selected)
            && self.request(library::Command::BatchHistory(Change::Delete(
                entry.id.clone(),
            )))
        {
            self.batch_history.pending = true;
            self.busy = true;
        }
    }

    /// 명시적 전체 삭제를 사진 정본과 분리된 worker 저장 경로로 보낸다.
    pub(crate) fn clear_batch_history(&mut self) {
        if !self.batch_history.entries.is_empty()
            && self.request(library::Command::BatchHistory(Change::Clear))
        {
            self.batch_history.pending = true;
            self.busy = true;
        }
    }
}

/// UTF-8 경계를 지키며 저장 오류 문자열을 제한한다.
fn truncate(value: &str, max: usize) -> String {
    if value.len() <= max {
        return value.to_owned();
    }
    let mut end = max;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

/// 제어 문자를 치환하고 바이트 상한을 지켜 출처 표시 문자열을 저장한다.
fn safe_label(value: &str) -> String {
    let value: String = value
        .chars()
        .map(|character| {
            if character.is_control() {
                '�'
            } else {
                character
            }
        })
        .collect();
    let value = truncate(&value, MAX_LABEL_BYTES);
    if value.is_empty() {
        "이름 없음".into()
    } else {
        value
    }
}

/// 플랫폼 시간대 설정에 의존하지 않는 고정 UTC 표시로 저장 시각을 읽기 쉽게 만든다.
pub(crate) fn timestamp_label(unix_ms: u64) -> String {
    let seconds = unix_ms / 1_000;
    let days = seconds / 86_400;
    let within_day = seconds % 86_400;
    let (year, month, day) = civil_date(days);
    let hour = within_day / 3_600;
    let minute = within_day % 3_600 / 60;
    let second = within_day % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// Unix epoch 이후 날짜 수를 그레고리력의 연·월·일로 변환한다.
fn civil_date(days_since_epoch: u64) -> (i128, i128, i128) {
    let z = i128::from(days_since_epoch) + 719_468;
    let era = z / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// 고정 입력으로 유효한 이력 항목 하나를 만든다.
    fn entry(id: usize, created: u64) -> Entry {
        Entry {
            id: format!("entry-{id}"),
            created_unix_ms: created,
            source: Source::BuiltIn {
                index: 0,
                name: "자연스럽게".into(),
                strength: 37,
            },
            items: vec![Item {
                photo_id: format!("{id:032x}"),
                outcome: Outcome::Success,
                before_revision: 1,
                after_revision: Some(2),
                error: None,
            }],
        }
    }

    /// v1 왕복, 100건 상한, 경로 비노출과 개별/전체 삭제를 확인한다.
    #[test]
    fn roundtrip_retention_and_deletion_do_not_touch_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = dir.path().join("catalog.sqlite");
        fs::write(&catalog, b"catalog unchanged").unwrap();
        let (mut store, loaded) = Store::open(&catalog);
        assert!(loaded.unwrap().entries.is_empty());
        for index in 0..105 {
            store.append(entry(index, index as u64 + 1)).unwrap();
        }
        let (_, loaded) = Store::open(&catalog);
        let loaded = loaded.unwrap();
        assert_eq!(loaded.entries.len(), MAX_ENTRIES);
        assert_eq!(loaded.entries[0].id, "entry-104");
        assert_eq!(loaded.entries.last().unwrap().id, "entry-5");
        let bytes = fs::read(&store.path).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains(dir.path().to_string_lossy().as_ref()));
        store.change(Change::Delete("entry-104".into())).unwrap();
        assert_eq!(store.state.entries.len(), 99);
        store.change(Change::Clear).unwrap();
        assert!(store.state.entries.is_empty());
        assert_eq!(fs::read(catalog).unwrap(), b"catalog unchanged");
    }

    /// 두 writer의 추가는 병합하고 삭제 경합은 다른 실행의 변경을 덮지 않는다.
    #[test]
    fn concurrent_append_merges_and_delete_conflict_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = dir.path().join("catalog.sqlite");
        fs::write(&catalog, b"db").unwrap();
        let (mut first, _) = Store::open(&catalog);
        let (mut second, _) = Store::open(&catalog);
        first.append(entry(1, 1)).unwrap();
        second.append(entry(2, 2)).unwrap();
        let (mut stale, loaded) = Store::open(&catalog);
        assert_eq!(loaded.unwrap().entries.len(), 2);
        first.append(entry(3, 3)).unwrap();
        let before = fs::read(&first.path).unwrap();
        assert!(stale.change(Change::Clear).is_err());
        assert_eq!(fs::read(&first.path).unwrap(), before);
        let (_, loaded) = Store::open(&catalog);
        assert_eq!(loaded.unwrap().entries.len(), 3);
    }

    /// 절단·미래 버전·범위 오류·잠금·권한 실패에서 원문과 메모리 정본을 보존한다.
    #[test]
    fn invalid_and_interrupted_files_are_readonly_and_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = dir.path().join("catalog.sqlite");
        fs::write(&catalog, b"db").unwrap();
        let (store, _) = Store::open(&catalog);
        for bytes in [
            b"{".to_vec(),
            serde_json::to_vec(&serde_json::json!({"version": 2, "entries": []})).unwrap(),
            vec![b' '; MAX_BYTES as usize + 1],
        ] {
            fs::write(&store.path, &bytes).unwrap();
            let (mut readonly, loaded) = Store::open(&catalog);
            assert!(loaded.is_err());
            assert!(readonly.append(entry(1, 1)).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), bytes);
        }
        fs::remove_file(&store.path).unwrap();
        let (mut writable, _) = Store::open(&catalog);
        writable.append(entry(1, 1)).unwrap();
        let before = fs::read(&store.path).unwrap();
        fs::write(store.path.with_extension("json.lock"), b"interrupted").unwrap();
        assert!(writable.append(entry(2, 2)).is_err());
        assert_eq!(writable.state.entries.len(), 1);
        assert_eq!(fs::read(&store.path).unwrap(), before);
        fs::remove_file(store.path.with_extension("json.lock")).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let original_permissions = fs::metadata(dir.path()).unwrap().permissions();
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
            let permission_result = writable.append(entry(3, 3));
            fs::set_permissions(dir.path(), original_permissions).unwrap();
            assert!(permission_result.is_err());
            assert_eq!(writable.state.entries.len(), 1);
            assert_eq!(fs::read(&store.path).unwrap(), before);
        }
    }

    /// 당시 출처 표시는 안정적이고 재검토는 현재 동일 정의/클립보드만 허용한다.
    #[test]
    fn source_snapshot_is_stable_and_retry_requires_current_source() {
        let mut spec = photo_core::edit::EditSpec::neutral();
        spec.set_exposure_ev(1.0);
        let definition = Definition::capture("과거 이름".into(), [true, false, false], &spec);
        let source = Source::capture(Some(&batch_review::Source::User {
            definition: definition.clone(),
            strength: 42,
        }));
        assert_eq!(source.label(), "사용자 · 과거 이름 · 42%");
        assert!(source.retry(&[], None, "", Default::default()).is_err());
        assert!(
            source
                .retry(&[definition], None, "", Default::default())
                .is_ok()
        );
    }

    /// Unix millisecond 시각은 윤년과 일 경계에서도 고정 UTC 문구로 표시한다.
    #[test]
    fn timestamps_are_human_readable_utc() {
        assert_eq!(timestamp_label(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(timestamp_label(951_782_400_123), "2000-02-29 00:00:00 UTC");
    }

    /// DB와 이력 파일을 함께 옮기면 경로 원문 없이 재개하고 복원 대상의 옛 파일은 격리한다.
    #[test]
    fn path_move_survives_and_restore_target_history_is_isolated() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.sqlite");
        fs::write(&source, b"db").unwrap();
        let (mut store, _) = Store::open(&source);
        store.append(entry(1, 1)).unwrap();
        let destination = dir.path().join("moved.sqlite");
        let destination_history = destination.with_file_name("moved.sqlite.batch-history.json");
        fs::rename(&source, &destination).unwrap();
        fs::rename(&store.path, &destination_history).unwrap();
        assert_eq!(Store::open(&destination).1.unwrap().entries.len(), 1);

        let (mut isolated, result) = Store::open_restored(&destination);
        assert!(result.is_err());
        assert!(isolated.append(entry(2, 2)).is_err());
        assert_eq!(Store::open(&destination).1.unwrap().entries.len(), 1);
    }

    /// 이력 저장 실패를 받은 UI는 디스크 정본과 별도로 새 결과와 진단을 메모리에 유지한다.
    #[test]
    fn failed_append_keeps_memory_result_and_error() {
        let mut state = State {
            entries: vec![entry(1, 1)],
            ..Default::default()
        };
        state.append_failed(entry(2, 2), "disk full".into());
        assert_eq!(state.entries.len(), 2);
        assert_eq!(state.entries[0].id, "entry-2");
        assert!(state.error.as_deref().unwrap().contains("disk full"));
    }

    /// 100개 작업과 한 작업의 100사진을 최소 창·세 배율에서 스크롤하고 키보드로 닫는다.
    #[test]
    fn hundred_jobs_and_photos_fit_small_window_and_keyboard() {
        let mut entries: Vec<_> = (0..MAX_ENTRIES)
            .map(|index| entry(index, (MAX_ENTRIES - index) as u64))
            .collect();
        entries[0].items = (0..MAX_ITEMS)
            .map(|index| Item {
                photo_id: format!("{index:032x}"),
                outcome: Outcome::Failure,
                before_revision: 3,
                after_revision: None,
                error: Some("다른 실행의 저장과 충돌했습니다.".into()),
            })
            .collect();
        for scale in [1.0, 1.5, 2.0] {
            let mut state = State {
                entries: entries.clone(),
                shown: true,
                ..Default::default()
            };
            for item in &entries[0].items {
                state
                    .locations
                    .insert(item.photo_id.clone(), Location::OutsidePage(4));
            }
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            for _ in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        state.ui(ctx, false);
                    },
                );
            }
            let start = Instant::now();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events: vec![egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                    ..Default::default()
                },
                |ctx| {
                    state.ui(ctx, false);
                },
            );
            assert!(start.elapsed().as_secs_f32() < 3.0);
            assert!(ctx.memory(|memory| memory.focused().is_some()));
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| shape_has_text(&shape.shape, "닫기"))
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
                |ctx| action = state.ui(ctx, false),
            );
            assert!(matches!(action, Action::BatchHistoryClose));
        }
    }

    /// egui가 묶은 도형 안까지 내려가 버튼 텍스트가 실제 출력됐는지 확인한다.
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
