//! 이동한 원본 루트의 후보를 경로 경계와 내용 해시로 검토한 뒤 원자 재연결한다.
use crate::Action;
use photo_catalog::{Photo, PhotoId, RelinkProof, RelinkSource, verify_relink_candidate};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const VERIFY_WORKERS: usize = 4;

/// 전체 오프라인 사진과 현재 페이지 체크 사진 중 인벤토리 범위를 고른다.
#[derive(Clone, Debug)]
pub enum Scope {
    AllOffline,
    Selected(Vec<PhotoId>),
}

/// 다른 OS에서 저장한 접두사와 새 로컬 디렉터리의 명시적 대응이다.
#[derive(Clone, Debug)]
pub struct Mapping {
    pub old_root: String,
    pub new_root: PathBuf,
    pub case_sensitive: bool,
}

/// 저장 위치의 실제 접근 상태다. DB의 과거 online 플래그와 구분한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Online,
    Missing,
    Changed,
}

/// 경로 입력 전에 집계하는 한 사진의 안정된 위치 스냅숏이다.
#[derive(Clone, Debug)]
pub struct InventoryRow {
    pub source: RelinkSource,
    pub availability: Availability,
}

/// 선택 범위와 공통 이전 루트 제안을 포함한 오프라인 원본 인벤토리다.
#[derive(Clone, Debug)]
pub struct Inventory {
    pub rows: Vec<InventoryRow>,
    pub suggested_root: String,
    pub online: usize,
    pub missing: usize,
    pub changed: usize,
    pub unhashed: usize,
    pub ambiguous_root: bool,
}

/// 후보가 적용 단계까지 이동할 수 있는지 사진별로 설명한다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowStatus {
    Online,
    OutsideRoot,
    Missing,
    Ambiguous,
    Unverified,
    Ready,
    Applied,
    Failed,
}

impl RowStatus {
    /// 긴 결과 목록에서 사용하는 짧고 안정된 상태 이름이다.
    fn label(&self) -> &'static str {
        match self {
            Self::Online => "온라인 제외",
            Self::OutsideRoot => "루트 밖",
            Self::Missing => "후보 누락",
            Self::Ambiguous => "복수 대응",
            Self::Unverified => "내용 증거 없음",
            Self::Ready => "SHA-256 일치",
            Self::Applied => "재연결 완료",
            Self::Failed => "확인 실패",
        }
    }
}

/// 저장 전 경로와 내용 결과를 모두 보여 주는 사진별 검토 행이다.
#[derive(Clone, Debug)]
pub struct ReviewRow {
    pub source: RelinkSource,
    pub candidate: Option<PathBuf>,
    pub status: RowStatus,
    pub detail: String,
    pub proof: Option<RelinkProof>,
}

/// 한 번의 매핑에서 계산한 후보와 사진별 적용 제외 이유다.
#[derive(Clone, Debug)]
pub struct Review {
    pub mapping: Mapping,
    pub rows: Vec<ReviewRow>,
    pub verified: bool,
}

impl Review {
    /// 현재 검토에서 적용 가능한 내용 확인 완료 후보 수를 반환한다.
    pub fn ready_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.status == RowStatus::Ready)
            .count()
    }

    /// 성공하지 못한 사진만 최신 기준 재검토할 안정 ID로 반환한다.
    pub fn retry_ids(&self) -> Vec<PhotoId> {
        self.rows
            .iter()
            .filter(|row| row.status != RowStatus::Applied && row.status != RowStatus::Online)
            .map(|row| row.source.id.clone())
            .collect()
    }

    /// DB 적용 API로 전달할 검증 증거만 복사한다.
    pub fn proofs(&self) -> Vec<RelinkProof> {
        self.rows
            .iter()
            .filter(|row| row.status == RowStatus::Ready)
            .filter_map(|row| row.proof.clone())
            .collect()
    }
}

/// DB 적용 뒤 갱신한 사진과 사진별 검토 결과를 UI에 함께 돌려준다.
pub struct Outcome {
    pub review: Review,
    pub photos: Vec<Photo>,
}

/// DB 스냅숏의 위치를 실제 파일 상태와 대조하고 공통 이전 루트를 계산한다.
pub fn inventory(sources: Vec<RelinkSource>) -> Inventory {
    let mut rows = Vec::with_capacity(sources.len());
    let mut online = 0;
    let mut missing = 0;
    let mut changed = 0;
    let mut unhashed = 0;
    for source in sources {
        let availability = source_availability(&source);
        match availability {
            Availability::Online => online += 1,
            Availability::Missing => missing += 1,
            Availability::Changed => changed += 1,
        }
        unhashed += usize::from(source.sha256.is_none());
        rows.push(InventoryRow {
            source,
            availability,
        });
    }
    let suggested_root = common_parent(
        rows.iter()
            .filter(|row| row.availability != Availability::Online)
            .map(|row| row.source.path.to_string_lossy().into_owned()),
    );
    let ambiguous_root = suggested_root.is_empty() && missing + changed > 1;
    Inventory {
        rows,
        suggested_root,
        online,
        missing,
        changed,
        unhashed,
        ambiguous_root,
    }
}

/// 접두사 경계와 중복 후보를 확인해 파일 내용을 읽기 전의 미리보기를 만든다.
pub fn preview(inventory: Inventory, mapping: Mapping) -> Result<Review, String> {
    validate_mapping(&mapping)?;
    let mut rows = inventory
        .rows
        .into_iter()
        .map(|row| {
            if row.availability == Availability::Online {
                return ReviewRow {
                    source: row.source,
                    candidate: None,
                    status: RowStatus::Online,
                    detail: "저장 위치의 크기·수정시각이 그대로여서 적용에서 제외합니다.".into(),
                    proof: None,
                };
            }
            let candidate = mapped_candidate(&row.source.path, &mapping);
            match candidate {
                Ok(candidate) => match candidate_state(&candidate) {
                    Ok(false) => ReviewRow {
                        source: row.source,
                        candidate: Some(candidate),
                        status: RowStatus::Missing,
                        detail: "새 루트에 대응 파일이 없습니다.".into(),
                        proof: None,
                    },
                    Err(error) => ReviewRow {
                        source: row.source,
                        candidate: Some(candidate),
                        status: RowStatus::Failed,
                        detail: error,
                        proof: None,
                    },
                    Ok(true) if row.source.sha256.is_none() => ReviewRow {
                        source: row.source,
                        candidate: Some(candidate),
                        status: RowStatus::Unverified,
                        detail: "이동 전에 저장한 SHA-256이 없어 자동 연결하지 않습니다.".into(),
                        proof: None,
                    },
                    Ok(true) => ReviewRow {
                        source: row.source,
                        candidate: Some(candidate),
                        status: RowStatus::Failed,
                        detail: "내용 검사를 기다립니다.".into(),
                        proof: None,
                    },
                },
                Err(error) => ReviewRow {
                    source: row.source,
                    candidate: None,
                    status: RowStatus::OutsideRoot,
                    detail: error,
                    proof: None,
                },
            }
        })
        .collect::<Vec<_>>();
    let mut candidates: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        if let Some(candidate) = &row.candidate
            && row.status == RowStatus::Failed
        {
            candidates
                .entry(path_key(candidate, mapping.case_sensitive))
                .or_default()
                .push(index);
        }
    }
    for indexes in candidates.values().filter(|indexes| indexes.len() > 1) {
        for index in indexes {
            rows[*index].status = RowStatus::Ambiguous;
            rows[*index].detail = "둘 이상의 이전 경로가 같은 후보를 가리킵니다.".into();
        }
    }
    Ok(Review {
        mapping,
        rows,
        verified: false,
    })
}

/// 최대 네 작업자로 후보를 스트리밍 해시하고 늦은 취소 결과를 적용 후보로 만들지 않는다.
pub fn verify(mut review: Review, cancelled: &(impl Fn() -> bool + Sync)) -> Review {
    let jobs = review
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.status == RowStatus::Failed && row.candidate.is_some())
        .map(|(index, row)| (index, row.source.clone(), row.candidate.clone().unwrap()))
        .collect::<Vec<_>>();
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs.len().min(VERIFY_WORKERS) {
            let jobs = &jobs;
            let next = &next;
            let results = &results;
            scope.spawn(move || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some((row_index, source, candidate)) = jobs.get(index) else {
                        break;
                    };
                    if cancelled() {
                        results.lock().unwrap().push((
                            *row_index,
                            Err("원본 내용 확인을 취소했습니다.".to_string()),
                        ));
                        continue;
                    }
                    let result = verify_relink_candidate(source, candidate, cancelled)
                        .map_err(|error| error.to_string());
                    results.lock().unwrap().push((*row_index, result));
                }
            });
        }
    });
    for (index, result) in results.into_inner().unwrap() {
        match result {
            Ok(proof) => {
                review.rows[index].status = RowStatus::Ready;
                review.rows[index].detail = "크기와 SHA-256이 저장된 원본과 같습니다.".into();
                review.rows[index].proof = Some(proof);
            }
            Err(error) => {
                review.rows[index].status = RowStatus::Failed;
                review.rows[index].detail = error;
                review.rows[index].proof = None;
            }
        }
    }
    review.verified = true;
    review
}

/// 적용 성공한 안정 ID만 완료로 표시하고 나머지 실패 행을 보존한다.
pub fn completed(mut review: Review, photos: Vec<Photo>) -> Outcome {
    let applied = photos
        .iter()
        .map(|photo| photo.id.clone())
        .collect::<HashSet<_>>();
    for row in &mut review.rows {
        if applied.contains(&row.source.id) {
            row.status = RowStatus::Applied;
            row.detail = "카탈로그 위치 갱신 완료 · 새 XMP 검토 필요".into();
            row.proof = None;
        }
    }
    Outcome { review, photos }
}

/// 저장한 크기·수정시각과 현재 파일을 대조하고 접근 오류는 누락과 변경으로 구분한다.
fn source_availability(source: &RelinkSource) -> Availability {
    let Ok(metadata) = fs::metadata(&source.path) else {
        return Availability::Missing;
    };
    if !metadata.is_file() || metadata.len() != source.byte_size as u64 {
        return Availability::Changed;
    }
    let stamp =
        metadata
            .modified()
            .ok()
            .map(|time| match time.duration_since(std::time::UNIX_EPOCH) {
                Ok(duration) => duration.as_nanos().to_string(),
                Err(error) => format!("-{}", error.duration().as_nanos()),
            });
    if stamp.as_deref() == Some(&source.modified_stamp) {
        Availability::Online
    } else {
        Availability::Changed
    }
}

/// 후보의 없음과 권한/파일형식 오류를 구분해 사진별 재시도 근거를 보존한다.
fn candidate_state(candidate: &Path) -> Result<bool, String> {
    match fs::metadata(candidate) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err("후보가 일반 파일이 아닙니다.".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("후보 접근 실패: {error}")),
    }
}

/// 빈 루트·상대 새 루트·상위 경로 성분을 저장 전 거부한다.
fn validate_mapping(mapping: &Mapping) -> Result<(), String> {
    let old = split_path(&mapping.old_root)?;
    if old.is_empty() {
        return Err("이전 원본 루트를 입력하세요.".into());
    }
    if !mapping.new_root.is_absolute() {
        return Err("새 원본 루트는 절대 경로여야 합니다.".into());
    }
    Ok(())
}

/// 두 종류 구분자를 모두 해석하되 빈 성분과 현재/상위 이동은 후보에 넣지 않는다.
fn split_path(path: &str) -> Result<Vec<&str>, String> {
    let parts = path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    if parts.iter().any(|part| matches!(*part, "." | "..")) {
        return Err("루트와 원본 경로에 . 또는 .. 성분을 사용할 수 없습니다.".into());
    }
    Ok(parts)
}

/// 이전 루트가 성분 경계에서 일치할 때만 나머지 성분을 새 루트 아래에 붙인다.
fn mapped_candidate(path: &Path, mapping: &Mapping) -> Result<PathBuf, String> {
    let text = path.to_string_lossy();
    let path_parts = split_path(&text)?;
    let root_parts = split_path(&mapping.old_root)?;
    if root_parts.len() > path_parts.len()
        || !root_parts.iter().zip(&path_parts).all(|(root, part)| {
            if mapping.case_sensitive {
                root == part
            } else {
                root.eq_ignore_ascii_case(part)
            }
        })
    {
        return Err("이전 경로가 입력한 루트의 성분 경계 안에 없습니다.".into());
    }
    let mut candidate = mapping.new_root.clone();
    for part in &path_parts[root_parts.len()..] {
        candidate.push(part);
    }
    Ok(candidate)
}

/// 후보 중복 검사는 사용자가 고른 대소문자 정책과 일치하는 표시 키를 사용한다.
fn path_key(path: &Path, case_sensitive: bool) -> String {
    let value = path.to_string_lossy().replace('\\', "/");
    if case_sensitive {
        value
    } else {
        value.to_ascii_lowercase()
    }
}

/// 오프라인 경로 부모들의 공통 성분을 원래 구분자 계열로 다시 표시한다.
fn common_parent(paths: impl Iterator<Item = String>) -> String {
    let paths = paths.collect::<Vec<_>>();
    let Some(first) = paths.first() else {
        return String::new();
    };
    let separator = if first.contains('\\') { '\\' } else { '/' };
    let absolute = first.starts_with(['/', '\\']);
    let mut common = split_path(first).unwrap_or_default();
    common.pop();
    for path in &paths[1..] {
        let mut parent = split_path(path).unwrap_or_default();
        parent.pop();
        let matching = common
            .iter()
            .zip(&parent)
            .take_while(|(left, right)| left == right)
            .count();
        common.truncate(matching);
    }
    let joined = common.join(&separator.to_string());
    if absolute && separator == '/' {
        format!("/{joined}")
    } else if absolute && separator == '\\' {
        format!("\\\\{joined}")
    } else {
        joined
    }
}

enum Screen {
    Scope,
    Mapping(Inventory),
    Review(Review),
}

/// 재연결 범위·매핑·긴 결과와 고정 행동의 실행 중 수명 UI 상태다.
#[derive(Default)]
pub struct State {
    screen: Option<Screen>,
    selected: Vec<PhotoId>,
    selected_only: bool,
    old_root: String,
    new_root: Option<PathBuf>,
    case_sensitive: bool,
    pub pending: bool,
    pub error: Option<String>,
}

impl State {
    /// 현재 페이지 체크 ID를 복사하고 범위 선택 화면을 연다.
    pub fn open(&mut self, selected: Vec<PhotoId>) {
        self.screen = Some(Screen::Scope);
        self.selected = selected;
        self.selected_only = false;
        self.old_root.clear();
        self.new_root = None;
        self.case_sensitive = false;
        self.pending = false;
        self.error = None;
    }

    /// 작업 스레드에서 집계한 최신 인벤토리를 매핑 화면에 반영한다.
    pub fn inventoried(&mut self, result: Result<Inventory, String>) {
        self.pending = false;
        match result {
            Ok(inventory) => {
                self.old_root = inventory.suggested_root.clone();
                self.screen = Some(Screen::Mapping(inventory));
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// 선택한 새 루트는 실행 중 검토에만 보관하며 작업 공간에 저장하지 않는다.
    pub fn set_new_root(&mut self, path: PathBuf) {
        self.new_root = Some(path);
        self.error = None;
    }

    /// 후보 또는 해시 검토 결과를 사진별 목록 화면에 반영한다.
    pub fn reviewed(&mut self, result: Result<Review, String>) {
        self.pending = false;
        match result {
            Ok(review) => {
                self.screen = Some(Screen::Review(review));
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// DB 적용 결과를 완료 행과 함께 유지해 실패만 다시 검토할 수 있게 한다.
    pub fn finished(&mut self, result: Result<Outcome, String>) -> Option<Vec<Photo>> {
        self.pending = false;
        match result {
            Ok(outcome) => {
                self.screen = Some(Screen::Review(outcome.review));
                self.error = None;
                Some(outcome.photos)
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// 다른 편집 행동을 막아야 하는 모달 수명인지 반환한다.
    pub fn modal(&self) -> bool {
        self.screen.is_some() || self.pending || self.error.is_some()
    }

    /// 최소 창에서 긴 경로와 집계는 스크롤하고 취소·적용 행동은 아래에 고정한다.
    pub fn ui(&mut self, ctx: &egui::Context) -> Action {
        if !self.modal() {
            return Action::None;
        }
        let mut action = Action::None;
        let rect = ctx.content_rect();
        crate::theme::dialog("원본 루트 일괄 재연결", crate::theme::DIALOG_M)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width((rect.width() - 40.0).min(crate::theme::DIALOG_XL))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height((rect.height() - 160.0).max(170.0))
                    .show(ui, |ui| {
                        if let Some(error) = &self.error {
                            ui.colored_label(egui::Color32::LIGHT_RED, error);
                        }
                        if self.pending {
                            ui.label("원본 위치와 SHA-256을 작업 스레드에서 확인하고 있습니다…");
                            ui.weak("취소는 다음 파일 읽기 경계에서 반영되며 DB 적용 전에는 경로를 바꾸지 않습니다.");
                            return;
                        }
                        match &self.screen {
                            Some(Screen::Scope) => {
                                ui.heading("재연결 범위");
                                ui.radio_value(&mut self.selected_only, false, "전체 오프라인 원본");
                                ui.add_enabled_ui(!self.selected.is_empty(), |ui| {
                                    ui.radio_value(
                                        &mut self.selected_only,
                                        true,
                                        format!("선택한 사진 {}장", self.selected.len()),
                                    );
                                });
                                ui.label("파일을 이동·복사·삭제하지 않고, 내용이 같은 후보의 카탈로그 위치만 바꿉니다.");
                            }
                            Some(Screen::Mapping(inventory)) => {
                                ui.heading("이전 루트 → 새 루트 매핑");
                                ui.label(format!(
                                    "범위 {}장 · 온라인 {} · 누락 {} · 변경 {} · 해시 없음 {}{}",
                                    inventory.rows.len(), inventory.online, inventory.missing,
                                    inventory.changed, inventory.unhashed,
                                    if inventory.ambiguous_root { " · 공통 루트 모호" } else { "" }
                                ));
                                ui.label("이전 원본 루트");
                                ui.text_edit_singleline(&mut self.old_root);
                                ui.label(format!(
                                    "새 원본 루트: {}",
                                    self.new_root.as_deref().map(Path::display).map(|v| v.to_string()).unwrap_or_else(|| "선택 안 함".into())
                                ));
                                ui.checkbox(&mut self.case_sensitive, "이전 경로의 ASCII 대소문자 구분");
                                ui.weak("Windows 경로는 보통 해제, 대소문자를 구분하는 Unix 경로는 설정합니다. /와 \\는 모두 경로 구분자로 처리합니다.");
                            }
                            Some(Screen::Review(review)) => {
                                ui.heading(if review.verified { "내용 확인·적용 결과" } else { "후보 미리보기" });
                                let mut counts = HashMap::new();
                                for row in &review.rows {
                                    *counts.entry(row.status.label()).or_insert(0usize) += 1;
                                }
                                ui.label(counts.into_iter().map(|(name, count)| format!("{name} {count}")).collect::<Vec<_>>().join(" · "));
                                ui.label(format!("이전 루트: {}", review.mapping.old_root));
                                ui.label(format!("새 루트: {}", review.mapping.new_root.display()));
                                ui.separator();
                                for row in &review.rows {
                                    ui.label(format!("{} · {}", row.status.label(), row.source.path.display()));
                                    if let Some(candidate) = &row.candidate {
                                        ui.weak(format!("→ {}", candidate.display()));
                                    }
                                    ui.weak(&row.detail);
                                    ui.add_space(crate::theme::SPACE_S);
                                }
                                ui.separator();
                                ui.label("새 위치의 XMP 원문은 자동 병합하거나 이동하지 않습니다. 적용한 사진은 XMP 충돌 검토 상태가 됩니다.");
                                ui.weak("진단에는 경로 대신 범위와 상태 수만 기록합니다. 매핑과 상세 결과는 앱을 닫으면 사라집니다.");
                            }
                            None => {}
                        }
                    });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if self.pending {
                        if crate::theme::button(ui, "취소").clicked() {
                            action = Action::BatchRelinkCancel;
                        }
                    } else {
                        match &self.screen {
                            Some(Screen::Scope) => {
                                if ui.button("인벤토리 읽기").clicked() {
                                    let scope = if self.selected_only {
                                        Scope::Selected(self.selected.clone())
                                    } else {
                                        Scope::AllOffline
                                    };
                                    action = Action::BatchRelinkInventory(scope);
                                }
                            }
                            Some(Screen::Mapping(inventory)) => {
                                if ui.button("새 루트 선택…").clicked() {
                                    action = Action::BatchRelinkChooseRoot;
                                }
                                if let Some(new_root) = self.new_root.clone()
                                    && ui.button("후보 미리보기").clicked()
                                {
                                    action = Action::BatchRelinkPreview {
                                        inventory: inventory.clone(),
                                        mapping: Mapping {
                                            old_root: self.old_root.clone(),
                                            new_root,
                                            case_sensitive: self.case_sensitive,
                                        },
                                    };
                                }
                            }
                            Some(Screen::Review(review)) if !review.verified => {
                                if ui.button("내용 SHA-256 검사").clicked() {
                                    action = Action::BatchRelinkVerify(review.clone());
                                }
                            }
                            Some(Screen::Review(review)) => {
                                if ui
                                    .add_enabled(review.ready_count() > 0, egui::Button::new(format!("확인된 {}장 재연결", review.ready_count())))
                                    .clicked()
                                {
                                    action = Action::BatchRelinkApply(review.clone());
                                }
                                let retry = review.retry_ids();
                                if !retry.is_empty() && ui.button("실패만 최신 기준 재검토").clicked() {
                                    action = Action::BatchRelinkInventory(Scope::Selected(retry));
                                }
                            }
                            None => {}
                        }
                        if crate::theme::button(ui, "닫기").clicked() {
                            action = Action::BatchRelinkClose;
                        }
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            action = if self.pending {
                Action::BatchRelinkCancel
            } else {
                Action::BatchRelinkClose
            };
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::{Catalog, PhotoMetadata};

    /// Windows/Unix 구분자와 성분 경계·대소문자 정책을 후보에 정확히 반영한다.
    #[test]
    fn mapping_obeys_boundaries_separators_and_case_policy() {
        let mapping = Mapping {
            old_root: "D:\\Photos".into(),
            new_root: PathBuf::from("/mnt/new"),
            case_sensitive: false,
        };
        assert_eq!(
            mapped_candidate(Path::new("d:/photos/2025/a.raw"), &mapping).unwrap(),
            PathBuf::from("/mnt/new/2025/a.raw")
        );
        assert!(mapped_candidate(Path::new("D:/Photos-old/a.raw"), &mapping).is_err());
        let strict = Mapping {
            case_sensitive: true,
            ..mapping
        };
        assert!(mapped_candidate(Path::new("d:/photos/a.raw"), &strict).is_err());
        assert!(
            common_parent(["D:/Photos/a.raw".into(), "E:/Photos/b.raw".into()].into_iter())
                .is_empty()
        );
    }

    /// 대소문자를 무시할 때 같은 표시 후보가 되는 두 원본은 복수 대응으로 제외한다.
    #[test]
    fn case_insensitive_duplicate_candidates_are_ambiguous() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("A.raw"), b"candidate A").unwrap();
        fs::write(dir.path().join("a.raw"), b"candidate a").unwrap();
        let rows = ["D:/Photos/A.raw", "d:/photos/a.raw"]
            .into_iter()
            .enumerate()
            .map(|(index, path)| InventoryRow {
                source: RelinkSource {
                    id: PhotoId::parse(&format!("{index:032x}")).unwrap(),
                    path: PathBuf::from(path),
                    byte_size: 11,
                    modified_stamp: "1".into(),
                    sha256: Some([index as u8; 32]),
                    online: false,
                },
                availability: Availability::Missing,
            })
            .collect::<Vec<_>>();
        let review = preview(
            Inventory {
                rows,
                suggested_root: "D:/Photos".into(),
                online: 0,
                missing: 2,
                changed: 0,
                unhashed: 0,
                ambiguous_root: false,
            },
            Mapping {
                old_root: "D:/Photos".into(),
                new_root: dir.path().to_path_buf(),
                case_sensitive: false,
            },
        )
        .unwrap();
        assert!(
            review
                .rows
                .iter()
                .all(|row| row.status == RowStatus::Ambiguous)
        );
    }

    /// 후보 누락·내용 불일치·중복 대응을 적용 전에 사진별로 남긴다.
    #[test]
    fn preview_and_parallel_verification_classify_failures() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        for name in ["same.raw", "wrong.raw", "missing.raw"] {
            let path = old.join(name);
            fs::write(&path, format!("unique {name}")).unwrap();
            let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
            catalog.verify_source(&photo.id, || false).unwrap();
            fs::remove_file(path).unwrap();
        }
        fs::write(new.join("same.raw"), b"unique same.raw").unwrap();
        fs::write(new.join("wrong.raw"), b"wrong contents!!").unwrap();
        let inventory = inventory(catalog.relink_sources(None).unwrap());
        let review = preview(
            inventory,
            Mapping {
                old_root: old.display().to_string(),
                new_root: new,
                case_sensitive: true,
            },
        )
        .unwrap();
        let review = verify(review, &|| false);
        assert_eq!(review.ready_count(), 1);
        assert_eq!(
            review
                .rows
                .iter()
                .filter(|row| row.status == RowStatus::Missing)
                .count(),
            1
        );
        assert_eq!(
            review
                .rows
                .iter()
                .filter(|row| row.status == RowStatus::Failed)
                .count(),
            1
        );
    }

    /// 취소가 켜진 병렬 검사는 어느 후보도 적용 가능 상태로 남기지 않는다.
    #[test]
    fn cancelled_parallel_verification_has_no_ready_proofs() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        for index in 0..8 {
            let source = old.join(format!("{index}.raw"));
            let candidate = new.join(format!("{index}.raw"));
            fs::write(&source, vec![index as u8; 64 * 1024]).unwrap();
            let photo = catalog
                .register(&source, &PhotoMetadata::default())
                .unwrap();
            catalog.verify_source(&photo.id, || false).unwrap();
            fs::copy(&source, &candidate).unwrap();
            fs::remove_file(source).unwrap();
        }
        let review = preview(
            inventory(catalog.relink_sources(None).unwrap()),
            Mapping {
                old_root: old.display().to_string(),
                new_root: new,
                case_sensitive: true,
            },
        )
        .unwrap();
        let review = verify(review, &|| true);
        assert_eq!(review.ready_count(), 0);
        assert!(review.proofs().is_empty());
        assert!(
            review
                .rows
                .iter()
                .all(|row| row.status == RowStatus::Failed)
        );
    }

    /// 최소 창 세 배율에서 범위 행동은 고정 영역에 남고 Escape로 닫을 수 있다.
    #[test]
    fn modal_is_scrollable_and_keyboard_cancelable() {
        for scale in [1.0, 1.5, 2.0] {
            let mut state = State::default();
            state.open(Vec::new());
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
            assert!(output.shapes.iter().any(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => text.galley.text() == "인벤토리 읽기",
                _ => false,
            }));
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
            assert!(matches!(action, Action::BatchRelinkClose));
        }
    }

    /// 100개 긴 경로 결과에서도 실패 재검토 버튼은 고정되고 실제 포인터로 실행된다.
    #[test]
    fn long_review_keeps_retry_action_pointer_reachable() {
        for scale in [1.0, 1.5, 2.0] {
            let rows = (0..100)
                .map(|index| ReviewRow {
                    source: RelinkSource {
                        id: PhotoId::parse(&format!("{index:032x}")).unwrap(),
                        path: PathBuf::from(format!(
                            "D:/아주 긴 이전 사진 보관 경로/촬영일 2026-09-08/IMG_{index:05}.DNG"
                        )),
                        byte_size: 10,
                        modified_stamp: "1".into(),
                        sha256: Some([index as u8; 32]),
                        online: false,
                    },
                    candidate: Some(PathBuf::from(format!(
                        "/새로운 아주 긴 원본 보관 경로/촬영일 2026-09-08/IMG_{index:05}.DNG"
                    ))),
                    status: RowStatus::Missing,
                    detail: "새 루트에 대응 파일이 없습니다.".into(),
                    proof: None,
                })
                .collect();
            let mut state = State::default();
            state.reviewed(Ok(Review {
                mapping: Mapping {
                    old_root: "D:/아주 긴 이전 사진 보관 경로".into(),
                    new_root: PathBuf::from("/새로운 아주 긴 원본 보관 경로"),
                    case_sensitive: false,
                },
                rows,
                verified: true,
            }));
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            let input = || egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(input(), |ctx| {
                    state.ui(ctx);
                }));
            }
            let point = output
                .unwrap()
                .shapes
                .iter()
                .find_map(|shape| shape_text_center(&shape.shape, "실패만 최신 기준 재검토"))
                .expect("고정 재검토 버튼");
            let mut action = Action::None;
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: input().screen_rect,
                        events: vec![
                            egui::Event::PointerMoved(point),
                            egui::Event::PointerButton {
                                pos: point,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: Default::default(),
                            },
                        ],
                        ..Default::default()
                    },
                    |ctx| action = state.ui(ctx),
                );
            }
            assert!(matches!(
                action,
                Action::BatchRelinkInventory(Scope::Selected(ids)) if ids.len() == 100
            ));
        }
    }

    /// 중첩된 egui 도형에서 버튼 텍스트의 논리 좌표 중심을 찾는다.
    fn shape_text_center(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            egui::epaint::Shape::Vec(shapes) => shapes
                .iter()
                .find_map(|shape| shape_text_center(shape, label)),
            _ => None,
        }
    }

    /// 1만 사진의 인벤토리·경로 후보·제한 병렬 해시·원자 적용 비용을 release에서 잰다.
    #[test]
    #[ignore = "로드맵 22 1만 사진 재연결 release 측정: 명시적으로 실행"]
    fn ten_thousand_photos_relink_probe() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old-root");
        let new = dir.path().join("new-root");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let seed = std::time::Instant::now();
        for index in 0..10_000 {
            let relative = format!("roll-{}/photo-{index:05}.raw", index % 100);
            let source = old.join(&relative);
            let candidate = new.join(&relative);
            fs::create_dir_all(source.parent().unwrap()).unwrap();
            fs::create_dir_all(candidate.parent().unwrap()).unwrap();
            let bytes = format!("stable synthetic raw content {index:05}");
            fs::write(&source, bytes.as_bytes()).unwrap();
            let photo = catalog
                .register(&source, &PhotoMetadata::default())
                .unwrap();
            catalog.verify_source(&photo.id, || false).unwrap();
            fs::write(&candidate, bytes.as_bytes()).unwrap();
            fs::remove_file(source).unwrap();
        }
        let seed_seconds = seed.elapsed().as_secs_f64();
        let started = std::time::Instant::now();
        let inventory = inventory(catalog.relink_sources(None).unwrap());
        let inventory_seconds = started.elapsed().as_secs_f64();
        assert_eq!((inventory.missing, inventory.unhashed), (10_000, 0));
        let started = std::time::Instant::now();
        let review = preview(
            inventory,
            Mapping {
                old_root: old.display().to_string(),
                new_root: new,
                case_sensitive: true,
            },
        )
        .unwrap();
        let preview_seconds = started.elapsed().as_secs_f64();
        let started = std::time::Instant::now();
        let review = verify(review, &|| false);
        let verify_seconds = started.elapsed().as_secs_f64();
        assert_eq!(review.ready_count(), 10_000);
        let started = std::time::Instant::now();
        let proofs = review.proofs();
        let photos = catalog.apply_relink_proofs(&proofs, || false).unwrap();
        let apply_seconds = started.elapsed().as_secs_f64();
        assert_eq!(photos.len(), 10_000);
        assert!(catalog.relink_sources(None).unwrap().iter().all(|source| {
            source.path.starts_with(dir.path().join("new-root")) && source.online
        }));
        println!(
            "batch_relink_10k seed_s={seed_seconds:.3} inventory_s={inventory_seconds:.3} preview_s={preview_seconds:.3} verify_s={verify_seconds:.3} apply_s={apply_seconds:.3} workers={VERIFY_WORKERS}"
        );
    }

    /// 실제 RAW의 재연결 전후 GPU 프리뷰 픽셀이 같고 원본 파일은 바뀌지 않는다.
    #[cfg(feature = "libraw")]
    #[test]
    fn actual_raw_relink_preserves_gpu_pixels_and_source_bytes() {
        use photo_core::edit::EditSpec;
        use photo_gpu::{DevelopPipeline, GpuContext};
        use sha2::{Digest, Sha256};

        let corpus =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
        assert!(corpus.is_file(), "실제 RAW 코퍼스 필요");
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old/2026/DJI_FC6310.DNG");
        let new_root = dir.path().join("new");
        let candidate = new_root.join("2026/DJI_FC6310.DNG");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        fs::copy(&corpus, &old).unwrap();
        let before_bytes = Sha256::digest(fs::read(&old).unwrap());
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = catalog.register(&old, &PhotoMetadata::default()).unwrap();
        catalog.verify_source(&photo.id, || false).unwrap();
        let gpu = GpuContext::for_tests().expect("GPU 필수");
        let pipeline = DevelopPipeline::new(&gpu);
        let spec = EditSpec::neutral();
        let before =
            crate::render::preview(&gpu, &pipeline, &crate::decode(&old).unwrap(), &spec, 256)
                .unwrap();
        fs::copy(&old, &candidate).unwrap();
        fs::remove_file(&old).unwrap();
        let inventory = inventory(catalog.relink_sources(None).unwrap());
        let review = preview(
            inventory,
            Mapping {
                old_root: dir.path().join("old").display().to_string(),
                new_root,
                case_sensitive: true,
            },
        )
        .unwrap();
        let review = verify(review, &|| false);
        let updated = catalog
            .apply_relink_proofs(&review.proofs(), || false)
            .unwrap();
        assert_eq!(updated.len(), 1);
        let after = crate::render::preview(
            &gpu,
            &pipeline,
            &crate::decode(&candidate).unwrap(),
            &spec,
            256,
        )
        .unwrap();
        assert_eq!(after.rgba, before.rgba);
        assert_eq!(Sha256::digest(fs::read(candidate).unwrap()), before_bytes);
    }
}
