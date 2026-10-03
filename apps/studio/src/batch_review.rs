//! 사전 설정·보정 복사의 읽기 전용 일괄 검토, 명시적 확정, 다시 열 수 있는 사진별 결과.
use crate::{Action, App, library::Save, user_presets::Definition};
use photo_catalog::{Catalog, Photo, PhotoId};
use photo_core::{
    copy_edits::CopyGroups,
    edit::EditSpec,
    preset::{BUILT_INS, Field},
};

#[derive(Clone, Debug)]
pub enum Source {
    BuiltIn {
        index: usize,
        strength: u8,
    },
    User {
        definition: Definition,
        strength: u8,
    },
    Clipboard {
        spec: Box<EditSpec>,
        name: String,
        groups: CopyGroups,
    },
}
impl Source {
    /// 선택한 정의/강도를 검토와 실제 저장 양쪽에서 같은 수학으로 적용한다.
    pub fn apply(&self, base: &EditSpec) -> Result<EditSpec, String> {
        match self {
            Self::BuiltIn { index, strength } => BUILT_INS
                .get(*index)
                .ok_or("정의가 없습니다.")?
                .apply(base, *strength)
                .map_err(String::from),
            Self::User {
                definition,
                strength,
            } => definition.apply(base, *strength),
            Self::Clipboard { spec, groups, .. } if groups.any() => {
                Ok(groups.apply(spec.as_ref(), base))
            }
            Self::Clipboard { .. } => Err("적용할 보정 그룹이 없습니다.".into()),
        }
    }

    /// 내부 ID 대신 사용자가 선택한 이름/강도로 적용 출처를 설명한다.
    pub fn label(&self) -> String {
        match self {
            Self::BuiltIn { index, strength } => format!(
                "기본 제공 · {} · {strength}%",
                BUILT_INS.get(*index).map_or("사용 불가", |p| p.name)
            ),
            Self::User {
                definition,
                strength,
            } => format!("사용자 · {} · {strength}%", definition.name),
            Self::Clipboard { name, groups, .. } => {
                format!("보정 복사 · {name} · {}", groups_label(*groups))
            }
        }
    }

    /// 삭제·갱신한 사용자 정의를 검토 당시 효과로 자동 재사용하지 않는다.
    pub fn valid(&self, definitions: &[Definition]) -> bool {
        (match self {
            Self::User { definition, .. } => definitions.contains(definition),
            Self::BuiltIn { index, .. } => *index < BUILT_INS.len(),
            Self::Clipboard { groups, .. } => groups.any(),
        }) && self.apply(&EditSpec::neutral()).is_ok()
    }

    /// UI의 클립보드·그룹이 검토를 시작한 출처와 같은지 확인한다.
    fn matches_app(&self, app: &App) -> bool {
        self.valid(&app.presets.users.definitions)
            && match self {
                Self::Clipboard { spec, name, groups } => {
                    app.clipboard == Some(**spec)
                        && app.clipboard_source == *name
                        && app.copy_groups == *groups
                }
                _ => true,
            }
    }

    /// 출처별로 유지되는 값과 명시적으로 복사되는 구도를 설명한다.
    fn preservation_label(&self) -> &'static str {
        match self {
            Self::Clipboard { groups, .. } if groups.masks => {
                "마스크 전체를 원본 상대 위치로 교체합니다. 사진별 미리보기에서 위치를 확인하세요."
            }
            Self::User { definition, .. } if definition.masks.is_some() => {
                "마스크 전체를 원본 상대 위치로 교체합니다. 강도는 마스크 효과에 적용하며 0%는 대상을 유지합니다."
            }
            Self::Clipboard { groups, .. } if groups.crop => {
                "카메라 곡선·선별과 선택하지 않은 그룹은 유지합니다. 구도는 명시한 선택대로 복사합니다."
            }
            Self::Clipboard { .. } => "카메라 곡선·구도·선별과 선택하지 않은 그룹은 유지합니다.",
            _ => "카메라 곡선·구도·선별은 유지합니다. 사진별 바뀌는 숫자를 확인하세요.",
        }
    }
}

/// 선택된 복사 그룹을 고정 순서의 사용자 표시 문자열로 만든다.
fn groups_label(groups: CopyGroups) -> String {
    let labels: Vec<_> = [
        (groups.wb, "WB"),
        (groups.tone, "노출·톤"),
        (groups.hsl, "HSL"),
        (groups.crop, "자르기·수평"),
        (groups.lens, "수동 렌즈"),
        (groups.denoise, "노이즈 감소"),
        (groups.sharpen, "선명화"),
        (groups.masks, "마스크 전체 교체·원본 상대 위치"),
    ]
    .into_iter()
    .filter_map(|(selected, label)| selected.then_some(label))
    .collect();
    labels.join(" · ")
}

#[derive(Clone, Debug)]
pub struct Job {
    pub generation: u64,
    pub source: Source,
    pub ids: Vec<PhotoId>,
    pub current: Option<Save>,
}

#[derive(Clone, Debug)]
pub struct Review {
    pub source: Source,
    pub saves: Vec<Save>,
    pub includes_unsaved: bool,
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub photo: Photo,
    pub error: String,
}
impl std::fmt::Display for Failure {
    /// 기존 상태 줄에서도 실패 파일과 이유를 함께 보여 준다.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.photo.path.display(), self.error)
    }
}

#[derive(Clone, Debug)]
pub struct Report {
    pub source: Option<Source>,
    pub photos: Vec<Photo>,
    pub failed: Vec<Failure>,
}

#[derive(Clone)]
struct Guard {
    ids: std::collections::HashSet<PhotoId>,
    offset: u32,
    filter: photo_catalog::Filter,
    current: Option<Save>,
    source: Source,
}
impl Guard {
    /// 준비 요청 때의 페이지/체크와 현재 사진 입력을 캡처해 늦은 응답과 확정을 검사한다.
    fn of(app: &App, source: Source) -> Self {
        Self {
            ids: app.grid.selected.clone(),
            offset: app.grid.offset,
            filter: app.grid.filter.clone(),
            current: app.current.as_ref().map(|photo| Save {
                journal: None,
                operation: None,
                photo: photo.clone(),
                spec: app.spec,
                selection: app.selection.clone(),
            }),
            source,
        }
    }

    /// 미저장 현재 사진을 포함해 검토 뒤 달라진 기준을 조용히 덮지 않는다.
    fn matches(&self, app: &App) -> bool {
        let now = Self::of(app, self.source.clone());
        self.ids == now.ids
            && self.offset == now.offset
            && self.filter == now.filter
            && match (&self.current, &now.current) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.photo.id == b.photo.id
                        && a.photo.path == b.photo.path
                        && a.photo.revision == b.photo.revision
                        && a.spec == b.spec
                        && a.selection == b.selection
                }
                _ => false,
            }
            && self.source.matches_app(app)
    }
}

#[derive(Default)]
pub struct State {
    pub generation: u64,
    pub pending: bool,
    pub review: Option<Review>,
    pub active: Option<Review>,
    pub report: Option<Report>,
    pub shown: bool,
    pub undoing: bool,
    pub error: Option<String>,
    guard: Option<Guard>,
}
impl State {
    /// 검토/준비/결과가 열려 있으면 배경의 사진/선택 변경을 잠근다.
    pub fn modal(&self) -> bool {
        self.shown || self.pending || self.active.is_some() || self.undoing
    }

    /// 실제 저장 결과에만 사진별 성공/실패를 붙이고 오래된 요청 출처를 소비한다.
    pub fn completed(&mut self, photos: &[Photo], failed: &[Failure]) {
        if self.active.is_some() || self.undoing {
            self.report = Some(Report {
                source: self.active.take().map(|r| r.source),
                photos: photos.to_vec(),
                failed: failed.to_vec(),
            });
            self.undoing = false;
            self.shown = true;
            self.error = None;
        }
    }

    /// 제출 전만 취소 가능하며 세대를 올려 늦은 읽기 결과가 검토를 다시 열지 않게 한다.
    pub fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = false;
        self.review = None;
        self.guard = None;
        self.error = None;
        self.shown = false;
    }

    /// 실행 중 보존한 가장 최근 결과가 있을 때만 모달을 다시 연다.
    pub fn reopen_result(&mut self) {
        if self.report.is_some()
            && self.review.is_none()
            && self.active.is_none()
            && !self.pending
            && !self.undoing
        {
            self.shown = true;
        }
    }

    /// 고정 하단 버튼과 제한된 스크롤로 100사진/긴 경로/정밀 값도 최소 창에서 검토한다.
    pub fn ui(&mut self, ctx: &egui::Context, busy: bool, undo_count: usize) -> Action {
        if !self.modal() {
            return Action::None;
        }
        let mut action = Action::None;
        let rect = ctx.content_rect();
        crate::theme::dialog("일괄 보정 검토·결과", crate::theme::DIALOG_M).collapsible(false).resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width((rect.width()-40.0).min(crate::theme::DIALOG_L)).max_width((rect.width()-40.0).min(crate::theme::DIALOG_L))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt("batch-review-items").max_height((rect.height()-210.0).max(100.0)).show(ui, |ui| {
                    if let Some(error) = &self.error { crate::theme::error_text(ui, error); }
                    if self.pending { ui.label("선택한 사진의 최신 보정을 읽는 중…"); }
                    if let Some(review) = self.review.as_ref().or(self.active.as_ref()) {
                        crate::theme::section(ui, &review.source.label(), "");
                        ui.strong(format!("대상 {}장 · {}", review.saves.len(), if self.active.is_some() { "저장 중" } else { "아직 저장하지 않은 검토" }));
                        ui.label(review.source.preservation_label());
                        if matches!(review.source, Source::BuiltIn { .. }) { ui.weak("기본 제공 사전 설정은 노출도 유지합니다."); }
                        if review.includes_unsaved { ui.label("현재 사진의 미저장 보정·선별을 기준으로 포함합니다. 검토 취소는 저장하지 않습니다."); }
                        for save in &review.saves {
                            ui.push_id(save.photo.id.as_str(), |ui| {
                                photo_label(ui, &save.photo, "대상");
                                ui.weak(changed_groups(save));
                                ui.collapsing("바뀌는 정확한 값", |ui| {
                                    for field in Field::all() {
                                        let a = field.value(&save.photo.spec).unwrap(); let b = field.value(&save.spec).unwrap();
                                        if a != b { ui.label(format!("{}: {a} → {b}", field.label())); }
                                    }
                                });
                            });
                        }
                    } else if !self.pending && let Some(report) = &self.report {
                        ui.label(report.source.as_ref().map_or_else(|| "일괄 되돌리기 결과".into(), Source::label));
                        ui.strong(format!("성공 {}장 · 실패 {}장", report.photos.len(), report.failed.len()));
                        ui.weak("성공은 카탈로그 저장 기준입니다. XMP 동기화 상태는 별도로 확인하세요.");
                        if report.source.is_some() {
                            if undo_count == 0 {
                                ui.label("이 결과에는 현재 되돌릴 수 있는 성공 항목이 없습니다.");
                            } else {
                                ui.label(format!("현재 되돌리기 후보 {undo_count}장 · 후속 편집이나 다른 저장과 충돌한 사진은 유지됩니다."));
                            }
                        }
                        for photo in &report.photos { photo_label(ui, photo, "성공"); }
                        for failure in &report.failed {
                            photo_label(ui, &failure.photo, "실패");
                            ui.label(&failure.error);
                        }
                        if !report.failed.is_empty() {
                            ui.label(if report.source.is_some() { "실패 항목은 최신 보정을 다시 읽어 검토한 뒤 별도로 확정합니다." }
                                else { "되돌리지 못한 사진은 현재 편집을 유지합니다. 결과를 닫고 사진의 값을 확인하세요." });
                        }
                    }
                });
                ui.separator();
                if self.active.is_some() || self.undoing { ui.label("사진별 저장 결과를 기다리는 중…"); }
                else if self.review.is_some() {
                    ui.horizontal_wrapped(|ui| {
                        if crate::theme::primary(ui, "검토한 사진에 적용", !busy && self.error.is_none()).clicked() { action=Action::BatchConfirm; }
                        if ui.add_enabled(!busy, egui::Button::new("기준 다시 읽기")).clicked() { action=Action::BatchRecheck; }
                        if ui.button("검토 취소").clicked() { action=Action::BatchClose; }
                    });
                } else if self.pending {
                    if ui.button("검토 취소").clicked() { action=Action::BatchClose; }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        if self.report.as_ref().is_some_and(|r| r.source.is_some() && !r.failed.is_empty()) && ui.add_enabled(!busy, egui::Button::new("실패 사진 다시 검토")).clicked() { action=Action::BatchRecheck; }
                        if ui.add_enabled(!busy && undo_count > 0 && self.report.as_ref().is_some_and(|r| r.source.is_some()), egui::Button::new("성공분 되돌리기")).clicked() { action=Action::BatchUndo; }
                        if ui.button("결과 닫기").clicked() { action=Action::BatchClose; }
                    });
                }
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.active.is_none() && !self.undoing
        {
            action = Action::BatchClose;
        }
        action
    }
}

/// 파일명이 같아도 경로를 통해 대상 사진을 구분할 수 있다.
fn photo_label(ui: &mut egui::Ui, photo: &Photo, status: &str) {
    let path = photo.path.display().to_string();
    ui.add(egui::Label::new(format!("{status}: {path}")).truncate())
        .on_hover_text(path);
}

/// 실제 값이 달라지는 그룹만 요약하고 0%/항등은 변경 없음으로 표시한다.
fn changed_groups(save: &Save) -> String {
    let mut groups = [false; 9];
    groups[7] = save.photo.spec.color_edit() != save.spec.color_edit();
    groups[8] = save.photo.spec.masks() != save.spec.masks();
    for (index, field) in Field::all().enumerate() {
        if field.value(&save.photo.spec) != field.value(&save.spec) {
            match index {
                0..=6 => groups[0] = true,
                7..=8 => groups[1] = true,
                9..=13 => groups[2] = true,
                14..=31 => groups[3] = true,
                32..=37 => groups[4] = true,
                38..=40 => groups[5] = true,
                41..=43 => groups[6] = true,
                _ => {}
            }
        }
    }
    let labels: Vec<_> = groups
        .iter()
        .zip([
            "노출·톤",
            "WB",
            "자르기·수평",
            "HSL",
            "수동 렌즈",
            "노이즈 감소",
            "선명화",
            "색 곡선·그레이딩",
            "마스크",
        ])
        .filter_map(|(on, label)| on.then_some(label))
        .collect();
    if labels.is_empty() {
        "변경 없음".into()
    } else {
        format!("변경: {}", labels.join(" · "))
    }
}

/// worker에서 최신 정본을 읽어 계산만 한다. 하나라도 읽지 못하면 부분 목록을 확정하지 않는다.
pub fn prepare(catalog: &Catalog, job: Job) -> Result<Review, String> {
    if job.ids.is_empty()
        || job.ids.len() > 100
        || job
            .ids
            .iter()
            .enumerate()
            .any(|(i, id)| job.ids[..i].contains(id))
    {
        return Err("라이브러리에서 1~100장의 서로 다른 사진을 선택하세요.".into());
    }
    let mut saves = Vec::new();
    let mut includes_unsaved = false;
    for id in job.ids {
        let mut photo = catalog.load(&id).map_err(|e| e.to_string())?;
        if let Some(current) = job.current.as_ref().filter(|s| s.photo.id == id) {
            if current.photo.revision != photo.revision || current.photo.path != photo.path {
                return Err("현재 사진에 다른 저장이 있습니다. 미저장 값을 보관하고 사진을 다시 연 뒤 검토하세요.".into());
            }
            photo.spec = current.spec;
            photo.selection = current.selection.clone();
            includes_unsaved = true;
        }
        let spec = job.source.apply(&photo.spec)?;
        saves.push(Save {
            journal: None,
            operation: None,
            selection: photo.selection.clone(),
            photo,
            spec,
        });
    }
    Ok(Review {
        source: job.source,
        saves,
        includes_unsaved,
    })
}

impl App {
    /// 후보 선택은 폐기하고 현재 페이지 체크 대상을 읽기 전용 worker 검토로 보낸다.
    pub(crate) fn begin_batch_review(&mut self) {
        let Some(draft) = &self.presets.draft else {
            return;
        };
        if !self.current.as_ref().is_some_and(|p| p.id == draft.id) || self.spec != draft.base {
            self.fail("사진 또는 보정이 바뀌었습니다. 후보를 다시 선택하세요.".into());
            return;
        }
        let source = if let Some(definition) = &draft.user {
            Source::User {
                definition: definition.clone(),
                strength: draft.strength,
            }
        } else if let Some(index) = draft.choice {
            Source::BuiltIn {
                index,
                strength: draft.strength,
            }
        } else {
            return;
        };
        let ids = self
            .grid
            .photos
            .iter()
            .filter(|p| self.grid.selected.contains(&p.id))
            .map(|p| p.id.clone())
            .collect();
        self.request_batch_review(source, ids, true);
    }

    /// 현재 클립보드와 선택 그룹을 고정해 저장 없는 보정 복사 검토를 시작한다.
    pub(crate) fn begin_copy_batch_review(&mut self) {
        let Some(spec) = self.clipboard else {
            self.info("편집 화면에서 먼저 보정을 복사하세요.".into());
            return;
        };
        if !self.copy_groups.any() {
            self.info("적용할 보정 그룹을 하나 이상 선택하세요.".into());
            return;
        }
        let ids = self
            .grid
            .photos
            .iter()
            .filter(|photo| self.grid.selected.contains(&photo.id))
            .map(|photo| photo.id.clone())
            .collect();
        self.request_batch_review(
            Source::Clipboard {
                spec: Box::new(spec),
                name: self.clipboard_source.clone(),
                groups: self.copy_groups,
            },
            ids,
            true,
        );
    }

    /// 재검토도 고정 ID만 새로 읽으며 현재 페이지 밖 대상을 조용히 끼우거나 제외하지 않는다.
    fn request_batch_review(&mut self, source: Source, ids: Vec<PhotoId>, current_page: bool) {
        if !source.matches_app(self) {
            self.batch_review.error =
                Some("적용 출처가 바뀌었습니다. 검토를 닫고 다시 선택하세요.".into());
            self.fail("적용 출처가 바뀌었습니다. 다시 선택하세요.".into());
            return;
        }
        if ids.is_empty()
            || (current_page
                && ids
                    .iter()
                    .any(|id| !self.grid.photos.iter().any(|p| &p.id == id)))
        {
            self.batch_review.error =
                Some("검토를 닫고 라이브러리에서 대상 사진을 다시 선택하세요.".into());
            self.fail("라이브러리에서 검토할 사진을 다시 선택하세요.".into());
            return;
        }
        let guard = Guard::of(self, source.clone());
        let generation = self.batch_review.generation.wrapping_add(1);
        let job = Job {
            generation,
            source,
            ids,
            current: self.pending_edit(),
        };
        if self.request(crate::library::Command::ReviewBatch(job)) {
            self.cancel_preset();
            self.batch_review.generation = generation;
            self.batch_review.pending = true;
            self.batch_review.review = None;
            self.batch_review.guard = Some(guard);
            self.batch_review.error = None;
            self.batch_review.shown = true;
            self.busy = true;
        }
    }

    /// 읽기 응답은 같은 요청/페이지/사진 입력일 때만 검토에 공개한다.
    pub(crate) fn receive_batch_review(&mut self, generation: u64, result: Result<Review, String>) {
        if generation != self.batch_review.generation || !self.batch_review.pending {
            return;
        }
        self.batch_review.pending = false;
        self.busy = false;
        if !self
            .batch_review
            .guard
            .as_ref()
            .is_some_and(|g| g.matches(self))
        {
            self.batch_review.error = Some(
                "대상·보정 또는 적용 출처가 바뀌었습니다. 검토를 닫고 다시 선택하세요.".into(),
            );
            return;
        }
        match result {
            Ok(review) => self.batch_review.review = Some(review),
            Err(error) => self.batch_review.error = Some(error),
        }
    }

    /// 확정 직전 UI 기준을 다시 검사하고 검토한 저장 스냅숏만 worker로 보낸다.
    pub(crate) fn confirm_batch_review(&mut self) {
        let Some(review) = self.batch_review.review.clone() else {
            return;
        };
        if !self
            .batch_review
            .guard
            .as_ref()
            .is_some_and(|g| g.matches(self))
            || !review.source.matches_app(self)
        {
            self.batch_review.error = Some(
                "대상·보정 또는 적용 출처가 바뀌었습니다. 새 기준으로 다시 검토하세요.".into(),
            );
            return;
        }
        if self.request(crate::library::Command::ReviewedBatch(review.clone())) {
            match &review.source {
                Source::BuiltIn { index, strength } => {
                    self.presets.pending_batch = Some((*index, *strength))
                }
                Source::User {
                    definition,
                    strength,
                } => self.presets.users.active_batch = Some((definition.clone(), *strength)),
                Source::Clipboard { .. } => {}
            }
            self.batch_review.review = None;
            self.batch_review.active = Some(review);
            self.batch_review.error = None;
            self.busy = true;
        } else {
            self.batch_review.error = Some(self.status.clone());
        }
    }

    /// 실패 결과 또는 열린 검토의 ID만 최신 기준으로 읽고 새 확정을 기다린다.
    pub(crate) fn recheck_batch(&mut self) {
        let request = if let Some(review) = &self.batch_review.review {
            Some((
                review.source.clone(),
                review.saves.iter().map(|s| s.photo.id.clone()).collect(),
            ))
        } else {
            self.batch_review.report.as_ref().and_then(|r| {
                r.source
                    .clone()
                    .map(|s| (s, r.failed.iter().map(|f| f.photo.id.clone()).collect()))
            })
        };
        if let Some((source, ids)) = request {
            self.request_batch_review(source, ids, true);
        }
    }

    /// 이력에서 사용자가 고른 실패 ID는 페이지 밖이어도 최신 정본을 새 검토로 읽는다.
    pub(crate) fn begin_history_batch_review(&mut self, source: Source, ids: Vec<PhotoId>) {
        self.request_batch_review(source, ids, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Worker;
    use photo_catalog::{PhotoMetadata, Selection};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    /// 실제 worker의 초기 페이지까지 받아 검토 스냅숏과 늦은 초기 이벤트의 경합을 분리한다.
    fn fixture() -> (tempfile::TempDir, Catalog, App) {
        fixture_at(None)
    }

    /// 합성 또는 실제 RAW 복사본을 등록해 같은 worker 저장 경로를 검사한다.
    fn fixture_at(source: Option<&std::path::Path>) -> (tempfile::TempDir, Catalog, App) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let mut catalog = Catalog::open(&db).unwrap();
        for i in 0..3 {
            let path = dir.path().join(format!("사진{i}.ARW"));
            if let Some(source) = source {
                std::fs::copy(source, &path).unwrap();
            } else {
                std::fs::write(&path, b"source, not decoded").unwrap();
            }
            let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
            catalog
                .initialize_state(
                    &photo.id,
                    &EditSpec::neutral(),
                    &Selection::default(),
                    None,
                    None,
                )
                .unwrap();
        }
        let mut app = App::new(None);
        app.worker = Some(Worker::start(db, Arc::new(|| {})));
        until(&mut app, |a| a.grid.photos.len() == 3);
        app.current = Some(app.grid.photos[0].clone());
        app.grid.selected = [app.grid.photos[0].id.clone(), app.grid.photos[2].id.clone()]
            .into_iter()
            .collect();
        (dir, catalog, app)
    }

    /// 비동기 결과를 제한 시간 안에서 소비하며 실패 상태도 테스트에서 확인할 수 있게 한다.
    fn until(app: &mut App, ready: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready(app) {
            assert!(Instant::now() < deadline, "{}", app.status);
            app.poll_worker();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// 공개 액션으로 기본 제공 후보를 선택하고 읽기 전용 검토 응답을 기다린다.
    fn review(app: &mut App) {
        app.handle(Action::Presets);
        let draft = app.presets.draft.as_mut().unwrap();
        draft.choice = Some(3);
        draft.strength = 37;
        app.handle(Action::PresetBatch);
        until(app, |a| !a.busy);
        assert!(
            app.batch_review.review.is_some(),
            "{:?}",
            app.batch_review.error
        );
    }

    /// 검토/취소는 DB·현재 미저장 값·체크를 보존하고 확정/성공분 undo만 저장한다.
    #[test]
    fn review_cancel_confirm_and_unsaved_current_undo() {
        let (_dir, catalog, mut app) = fixture();
        let photos = app.grid.photos.clone();
        app.spec.set_exposure_ev(0.75);
        app.selection.rating = 4;
        let base = app.spec;
        let selection = app.selection.clone();
        let checked = app.grid.selected.clone();
        review(&mut app);
        let prepared = app.batch_review.review.as_ref().unwrap();
        assert!(prepared.includes_unsaved);
        assert_eq!(prepared.saves.len(), 2);
        assert_eq!(prepared.saves[0].photo.spec, base);
        for photo in &photos {
            assert_eq!(catalog.load(&photo.id).unwrap().revision, photo.revision);
        }
        assert!(app.presets.preferences.recent.is_empty());
        assert!(app.batch_undo.is_empty());
        app.handle(Action::BatchClose);
        assert_eq!(app.spec, base);
        assert_eq!(app.selection, selection);
        assert_eq!(app.grid.selected, checked);
        review(&mut app);
        app.handle(Action::BatchConfirm);
        until(&mut app, |a| !a.busy);
        assert_eq!(app.spec, BUILT_INS[3].apply(&base, 37).unwrap());
        assert_eq!(app.selection, selection);
        assert_eq!(app.presets.preferences.recent[0].strength, 37);
        assert_eq!(app.batch_review.report.as_ref().unwrap().photos.len(), 2);
        assert_eq!(
            catalog.load(&photos[1].id).unwrap().revision,
            photos[1].revision
        );
        app.handle(Action::BatchUndo);
        until(&mut app, |a| !a.busy);
        assert_eq!(app.spec, base);
        assert_eq!(app.selection, selection);
        assert!(app.batch_review.report.as_ref().unwrap().source.is_none());
        assert_eq!(app.batch_review.report.as_ref().unwrap().photos.len(), 2);
        assert_eq!(catalog.load(&photos[0].id).unwrap().spec, base);
        assert_eq!(
            std::fs::read(&photos[0].path).unwrap(),
            b"source, not decoded"
        );
    }

    /// 실패 ID/이유를 보존하고 재검토는 최신 값만 읽으며 성공 항목을 다시 적용하지 않는다.
    #[test]
    fn partial_failure_recheck_and_conflicting_undo() {
        let (_dir, mut catalog, mut app) = fixture();
        let photos = app.grid.photos.clone();
        review(&mut app);
        let mut newer = EditSpec::neutral();
        newer.set_exposure_ev(1.25);
        catalog
            .save(
                &photos[2].id,
                photos[2].revision,
                &newer,
                &photos[2].selection,
            )
            .unwrap();
        app.handle(Action::BatchConfirm);
        until(&mut app, |a| !a.busy);
        let report = app.batch_review.report.as_ref().unwrap();
        assert_eq!(report.photos.len(), 1);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].photo.id, photos[2].id);
        assert!(!report.failed[0].error.is_empty());
        let successful = catalog.load(&photos[0].id).unwrap();
        let before = catalog.load(&photos[2].id).unwrap();
        app.handle(Action::BatchRecheck);
        until(&mut app, |a| !a.busy);
        let prepared = app.batch_review.review.as_ref().unwrap();
        assert_eq!(prepared.saves.len(), 1);
        assert_eq!(prepared.saves[0].photo.spec, newer);
        assert_eq!(
            catalog.load(&photos[2].id).unwrap().revision,
            before.revision
        );
        app.handle(Action::BatchConfirm);
        until(&mut app, |a| !a.busy);
        assert_eq!(
            catalog.load(&photos[0].id).unwrap().revision,
            successful.revision
        );
        assert_eq!(
            catalog.load(&photos[2].id).unwrap().spec,
            BUILT_INS[3].apply(&newer, 37).unwrap()
        );
        let current = catalog.load(&photos[2].id).unwrap();
        newer.set_exposure_ev(-1.0);
        catalog
            .save(&current.id, current.revision, &newer, &current.selection)
            .unwrap();
        app.handle(Action::BatchUndo);
        until(&mut app, |a| !a.busy);
        assert!(app.batch_review.report.as_ref().unwrap().photos.is_empty());
        assert_eq!(
            app.batch_review.report.as_ref().unwrap().failed[0].photo.id,
            current.id
        );
        assert_eq!(catalog.load(&current.id).unwrap().spec, newer);
    }

    /// 현재 사진이 대상 밖이면 미저장 값은 확정에도 그대로이며 선택/기준 드리프트는 거부한다.
    #[test]
    fn unselected_current_and_changed_guard_preserve_edits() {
        let (_dir, catalog, mut app) = fixture();
        let current = app.current.clone().unwrap();
        app.spec.set_exposure_ev(0.9);
        app.grid.selected.remove(&current.id);
        let base = app.spec;
        review(&mut app);
        assert!(!app.batch_review.review.as_ref().unwrap().includes_unsaved);
        app.grid.selected.insert(app.grid.photos[1].id.clone());
        app.handle(Action::BatchConfirm);
        assert!(!app.busy);
        assert!(app.batch_review.error.is_some());
        assert_eq!(
            catalog.load(&current.id).unwrap().revision,
            current.revision
        );
        app.handle(Action::BatchRecheck);
        until(&mut app, |a| !a.busy);
        app.spec.set_exposure_ev(0.8);
        app.handle(Action::BatchConfirm);
        assert!(app.batch_review.error.is_some());
        app.spec = base;
        app.handle(Action::BatchRecheck);
        until(&mut app, |a| !a.busy);
        app.handle(Action::BatchConfirm);
        until(&mut app, |a| !a.busy);
        assert_eq!(app.spec, base);
        assert_eq!(
            catalog.load(&current.id).unwrap().revision,
            current.revision
        );
    }

    /// 출력 프리셋을 저장하고, 이전 설정으로 내보내기는 마지막 폴더로 대상을 확인한 뒤 충돌이
    /// 없으면 대화상자 없이 시작한다(F2).
    #[test]
    fn export_presets_and_export_previous_start_without_dialog() {
        let (dir, _catalog, mut app) = fixture();
        app.export_options.long_edge = 800;
        app.handle(Action::ExportPresetSave("작은 파일".into()));
        assert_eq!(app.export_presets.len(), 1);
        assert_eq!(app.export_presets[0].options.long_edge, 800);
        app.handle(Action::ExportPresetSave("작은 파일".into()));
        assert_eq!(app.export_presets.len(), 1, "같은 이름은 바꾼다");
        app.handle(Action::ExportPresetDelete(0));
        assert!(app.export_presets.is_empty());

        let out = dir.path().join("출력");
        std::fs::create_dir(&out).unwrap();
        app.recent_directory = Some(out);
        app.grid.shown = true;
        app.handle(Action::ExportPrevious);
        until(&mut app, |app| {
            app.exporting || app.export_plan.is_some() && !app.export_auto_start
        });
        assert!(
            app.exporting,
            "충돌이 없으면 바로 시작한다: {:?}",
            app.export_plan.as_ref().map(|p| p.is_ok())
        );
    }

    /// 메타데이터 저장은 작업 스레드로 카탈로그에 쓰고 패널에 새 값을 돌려준다.
    #[test]
    fn metadata_save_round_trips_through_worker() {
        let (_dir, catalog, mut app) = fixture();
        let photo = app.grid.photos[0].clone();
        let info = photo_catalog::Info {
            title: "제목".into(),
            keywords: vec!["키워드".into()],
            ..Default::default()
        };
        app.handle(Action::SetInfo(photo.id.clone(), Box::new(info.clone())));
        until(&mut app, |_| {
            catalog.load(&photo.id).unwrap().info.as_ref() == Some(&info)
        });
        until(&mut app, |app| {
            app.status.contains("메타데이터를 저장했습니다")
        });
    }

    /// 라이브러리에서 Ctrl+'는 커서 사진의 가상 사본을 만들고, 새 사본으로 커서를 옮긴다.
    #[test]
    fn virtual_copy_from_library_moves_cursor_to_copy() {
        let (_dir, catalog, mut app) = fixture();
        app.grid.shown = true;
        let master = app.grid.photos[1].clone();
        app.grid.keyboard.point_to(master.id.clone());
        app.handle(Action::VirtualCopy);
        until(&mut app, |app| !app.busy && app.grid.photos.len() == 4);
        let copy = app
            .grid
            .photos
            .iter()
            .find(|p| p.master.is_some())
            .cloned()
            .unwrap();
        assert_eq!(copy.master.as_ref(), Some(&master.id));
        assert_eq!(copy.path, master.path);
        assert_eq!(app.grid.keyboard.id.as_ref(), Some(&copy.id));
        assert_eq!(crate::grid::display_name(&copy), "사진1.ARW · 사본 1");
        assert_eq!(catalog.count().unwrap(), 4);
    }

    /// 스냅샷은 작업 스레드로 저장·이름 바꾸기·지우기되고, 적용은 일반 편집(되돌리기 가능)이다.
    #[test]
    fn snapshots_persist_and_apply_as_edit() {
        use crate::develop_left::Event as Left;
        let (_dir, catalog, mut app) = fixture();
        let photo = app.current.clone().unwrap();
        app.spec.set_exposure_ev(0.6);
        let saved = app.spec;
        app.handle(Action::DevelopLeft(Left::SnapshotAdd("밝게".into())));
        until(&mut app, |app| app.snapshots.rows.len() == 1);
        assert_eq!(app.snapshots.rows[0].spec, saved);
        assert_eq!(catalog.snapshots(&photo.id).unwrap()[0].name, "밝게");
        let id = app.snapshots.rows[0].id;
        app.handle(Action::DevelopLeft(Left::SnapshotRename(
            id,
            "밝게 2".into(),
        )));
        until(&mut app, |app| app.snapshots.rows[0].name == "밝게 2");

        app.spec = EditSpec::neutral();
        app.handle(Action::DevelopLeft(Left::SnapshotApply(Box::new(saved))));
        assert_eq!(app.spec, saved);
        assert!(app.dirty);

        app.handle(Action::DevelopLeft(Left::SnapshotDelete(id)));
        until(&mut app, |app| app.snapshots.rows.is_empty());
        assert!(catalog.snapshots(&photo.id).unwrap().is_empty());
    }

    /// Sync는 바뀐 그룹만 골라 선택한 사진에 검토를 연다. Previous는 마스크만 빼고 직전 보정을 옮긴다.
    #[test]
    fn sync_selects_modified_groups_and_previous_skips_masks() {
        let (_dir, _catalog, mut app) = fixture();
        app.spec.set_exposure_ev(0.75);
        app.handle(Action::SyncSettings);
        until(&mut app, |app| !app.busy);
        assert!(app.copy_groups.tone && !app.copy_groups.wb && !app.copy_groups.crop);
        let prepared = app.batch_review.review.as_ref().unwrap();
        assert!(prepared.saves.iter().all(|s| s.spec.exposure_ev() == 0.75));
        app.handle(Action::BatchClose);

        let mut previous = EditSpec::neutral();
        previous.set_wb(0.3, 0.1);
        let mut masks = photo_core::masks::Masks::default();
        masks.0[0] = photo_core::masks::Mask::new(2).unwrap();
        previous.set_masks(masks);
        app.previous_spec = Some(previous);
        app.spec = EditSpec::neutral();
        app.handle(Action::PastePrevious);
        assert_eq!(app.spec.adjustments()[..2], previous.adjustments()[..2]);
        assert_eq!(app.spec.masks(), EditSpec::neutral().masks());
    }

    /// 보정 복사는 선택 그룹·구도와 미저장 기준을 검토하고 취소 전에는 DB를 바꾸지 않는다.
    #[test]
    fn clipboard_review_cancel_confirm_preserves_excluded_values() {
        let (_dir, catalog, mut app) = fixture();
        let photo = app.current.clone().unwrap();
        app.spec.set_wb(-0.4, 0.2);
        app.spec.set_hsl_band(0, 0.1, 0.2, 0.3);
        let mut target_curve = crate::curve_editor::CurveEditor::new(None);
        target_curve.enabled = true;
        target_curve.values[16][1] = "33000".into();
        app.spec.set_camera_look(target_curve.result().unwrap());
        app.selection.rating = 5;
        let base = app.spec;
        let selection = app.selection.clone();

        let mut source = EditSpec::neutral();
        source.set_wb(0.6, -0.3);
        source.set_exposure_ev(1.25);
        source.set_hsl_band(0, -0.2, -0.4, 0.1);
        source.set_sharpen(photo_core::sharpen::Sharpen::new([1.2, 3.0, 0.01]).unwrap());
        source.set_denoise(photo_core::denoise::Denoise::new([0.7, 0.8, 0.6]).unwrap());
        source.set_lens(photo_core::lens::Lens::new([0.2, 0.4, 0.6, 1.0, 1.0, 0.5]).unwrap());
        assert!(source.set_adjustments([0.6, -0.3, 0.1, 0.2, 0.8, 0.9, 4.5]));
        let mut source_curve = crate::curve_editor::CurveEditor::new(None);
        source_curve.enabled = true;
        source_curve.values[16][1] = "34000".into();
        source.set_camera_look(source_curve.result().unwrap());
        app.clipboard = Some(source);
        app.clipboard_source = "원본.ARW".into();
        app.copy_groups = CopyGroups {
            wb: true,
            tone: true,
            hsl: false,
            crop: true,
            lens: true,
            denoise: true,
            sharpen: true,
            masks: false,
        };

        app.handle(Action::PasteBatch);
        until(&mut app, |app| !app.busy);
        let prepared = app.batch_review.review.as_ref().unwrap();
        assert!(prepared.includes_unsaved);
        assert!(matches!(prepared.source, Source::Clipboard { .. }));
        assert_eq!(
            changed_groups(&prepared.saves[0]),
            "변경: 노출·톤 · WB · 자르기·수평 · 수동 렌즈 · 노이즈 감소 · 선명화"
        );
        let expected = app.copy_groups.apply(&source, &base);
        assert_eq!(prepared.saves[0].spec, expected);
        assert_eq!(prepared.saves[0].spec.hsl(), base.hsl());
        assert_eq!(prepared.saves[0].spec.camera_look(), base.camera_look());
        assert_eq!(catalog.load(&photo.id).unwrap().revision, photo.revision);
        app.handle(Action::BatchClose);
        assert_eq!(catalog.load(&photo.id).unwrap().revision, photo.revision);
        assert_eq!(app.spec, base);
        assert_eq!(app.selection, selection);

        app.handle(Action::PasteBatch);
        until(&mut app, |app| !app.busy);
        app.handle(Action::BatchConfirm);
        until(&mut app, |app| !app.busy);
        let stored = catalog.load(&photo.id).unwrap();
        assert_eq!(stored.spec, expected);
        assert_eq!(stored.selection, selection);
        assert_eq!(app.batch_undo.len(), 2);
    }

    /// 마스크 전용 일괄 복사를 검토·저장·XMP·이력에 연결하고 단일 되돌리기를 보존한다.
    #[test]
    fn mask_only_batch_review_storage_history_and_undo() {
        let (_dir, catalog, mut app) = fixture();
        let mut source = EditSpec::neutral();
        let mut masks = photo_core::masks::Masks::default();
        masks.0[0] = photo_core::masks::Mask::new(2).unwrap();
        source.set_masks(masks);
        app.clipboard = Some(source);
        app.clipboard_source = "마스크 원본".into();
        app.copy_groups = CopyGroups {
            wb: false,
            tone: false,
            hsl: false,
            masks: true,
            ..Default::default()
        };
        app.handle(Action::PasteBatch);
        until(&mut app, |app| !app.busy);
        let review = app.batch_review.review.as_ref().unwrap();
        assert_eq!(review.saves.len(), 2);
        assert_eq!(changed_groups(&review.saves[0]), "변경: 마스크");
        assert!(review.source.preservation_label().contains("전체"));
        let before = app.current.clone().unwrap();
        assert!(catalog.load(&before.id).unwrap().spec.masks().is_empty());
        app.handle(Action::BatchConfirm);
        until(&mut app, |app| !app.busy);
        let saved = catalog.load(&before.id).unwrap();
        assert_eq!(saved.spec.masks(), masks);
        assert_eq!(
            photo_core::xmp::from_xmp(&photo_core::xmp::to_xmp(&saved.spec))
                .unwrap()
                .masks(),
            masks
        );
        let history_source = crate::batch_history::Source::capture(Some(&Source::Clipboard {
            name: app.clipboard_source.clone(),
            spec: Box::new(source),
            groups: app.copy_groups,
        }));
        assert!(
            history_source
                .retry(&[], Some(source), &app.clipboard_source, app.copy_groups)
                .is_ok()
        );
        let mut changed = app.copy_groups;
        changed.masks = false;
        assert!(
            history_source
                .retry(&[], Some(source), &app.clipboard_source, changed)
                .is_err()
        );
        app.handle(Action::UndoBatch);
        until(&mut app, |app| !app.busy);
        assert_eq!(catalog.load(&before.id).unwrap().spec, before.spec);
    }

    /// 검토 뒤 클립보드나 그룹이 바뀌면 오래된 복사 효과를 확정·재검토하지 않는다.
    #[test]
    fn clipboard_and_group_changes_invalidate_review() {
        let (_dir, _catalog, mut app) = fixture();
        let mut source = EditSpec::neutral();
        source.set_exposure_ev(0.75);
        app.clipboard = Some(source);
        app.clipboard_source = "첫 원본.ARW".into();
        app.handle(Action::PasteBatch);
        until(&mut app, |app| !app.busy);
        app.copy_groups.hsl = false;
        app.handle(Action::BatchConfirm);
        assert!(!app.busy);
        assert!(app.batch_review.error.is_some());
        app.copy_groups.hsl = true;
        app.handle(Action::BatchRecheck);
        until(&mut app, |app| !app.busy);
        source.set_exposure_ev(-0.5);
        app.clipboard = Some(source);
        app.handle(Action::BatchConfirm);
        assert!(!app.busy);
        assert!(app.batch_review.error.is_some());
        assert!(app.batch_undo.is_empty());
    }

    /// 복사 적용의 부분 실패도 성공 사진을 반복하지 않고 실패 사진의 최신 기준만 다시 읽는다.
    #[test]
    fn clipboard_partial_failure_rechecks_only_failed_photo() {
        let (_dir, mut catalog, mut app) = fixture();
        let photos = app.grid.photos.clone();
        let mut source = EditSpec::neutral();
        source.set_exposure_ev(0.8);
        app.clipboard = Some(source);
        app.clipboard_source = "source.ARW".into();
        app.handle(Action::PasteBatch);
        until(&mut app, |app| !app.busy);
        let mut latest = photos[2].spec;
        latest.set_wb(0.3, -0.2);
        catalog
            .save(
                &photos[2].id,
                photos[2].revision,
                &latest,
                &photos[2].selection,
            )
            .unwrap();
        app.handle(Action::BatchConfirm);
        until(&mut app, |app| !app.busy);
        let first_revision = catalog.load(&photos[0].id).unwrap().revision;
        assert_eq!(app.batch_review.report.as_ref().unwrap().failed.len(), 1);
        app.handle(Action::BatchRecheck);
        until(&mut app, |app| !app.busy);
        let review = app.batch_review.review.as_ref().unwrap();
        assert_eq!(review.saves.len(), 1);
        assert_eq!(review.saves[0].photo.spec, latest);
        assert!(matches!(review.source, Source::Clipboard { .. }));
        app.handle(Action::BatchConfirm);
        until(&mut app, |app| !app.busy);
        assert_eq!(
            catalog.load(&photos[0].id).unwrap().revision,
            first_revision
        );
        assert_eq!(
            catalog.load(&photos[2].id).unwrap().spec,
            app.copy_groups.apply(&source, &latest)
        );
    }

    /// 닫은 최근 결과는 출처·되돌리기 후보와 함께 다시 열리고 후속 편집 충돌을 결과로 남긴다.
    #[test]
    fn recent_result_reopens_and_later_edit_protects_undo() {
        let (_dir, catalog, mut app) = fixture();
        let current = app.current.clone().unwrap();
        let mut source = EditSpec::neutral();
        source.set_exposure_ev(1.0);
        app.clipboard = Some(source);
        app.clipboard_source = "복사 원본.DNG".into();
        app.handle(Action::PasteBatch);
        until(&mut app, |app| !app.busy);
        app.handle(Action::BatchConfirm);
        until(&mut app, |app| !app.busy);
        assert_eq!(app.batch_undo.len(), 2);
        assert!(
            app.batch_review
                .report
                .as_ref()
                .and_then(|report| report.source.as_ref())
                .is_some_and(|source| source.label().contains("복사 원본.DNG"))
        );
        app.handle(Action::BatchClose);
        assert!(!app.batch_review.modal());
        assert!(app.batch_review.report.is_some());
        app.handle(Action::BatchOpenResult);
        assert!(app.batch_review.modal());
        app.handle(Action::BatchClose);

        app.spec.set_exposure_ev(-1.0);
        app.handle(Action::UndoBatch);
        until(&mut app, |app| !app.busy);
        let report = app.batch_review.report.as_ref().unwrap();
        assert!(report.source.is_none());
        assert_eq!(report.photos.len(), 1);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].photo.id, current.id);
        assert_eq!(catalog.load(&current.id).unwrap().spec.exposure_ev(), -1.0);
    }

    /// 완료 이력은 재시작 뒤 복원되지만 실행 중 undo 후보는 복원되지 않는다.
    #[test]
    fn completed_history_survives_restart_without_undo_capability() {
        let (dir, _catalog, mut app) = fixture();
        let mut source = EditSpec::neutral();
        source.set_exposure_ev(0.6);
        app.clipboard = Some(source);
        app.clipboard_source = "source.DNG".into();
        app.handle(Action::PasteBatch);
        until(&mut app, |app| !app.busy);
        app.handle(Action::BatchConfirm);
        until(&mut app, |app| app.batch_history.entries.len() == 1);
        assert_eq!(app.batch_undo.len(), 2);
        assert!(
            app.batch_history.entries[0]
                .source
                .label()
                .contains("source.DNG")
        );
        drop(app.worker.take());

        let mut resumed = App::new(None);
        resumed.worker = Some(Worker::start_session(
            dir.path().join("db"),
            Arc::new(|| {}),
        ));
        until(&mut resumed, |app| app.batch_history.entries.len() == 1);
        assert!(resumed.batch_undo.is_empty());
        assert!(
            resumed.batch_history.entries[0]
                .source
                .label()
                .contains("source.DNG")
        );
    }

    /// 이력에서 명시적으로 고른 페이지 밖 실패 한 장만 현재 출처·최신 revision으로 재검토한다.
    #[test]
    fn history_rechecks_selected_failure_outside_current_page() {
        let (_dir, mut catalog, mut app) = fixture();
        let photos = app.grid.photos.clone();
        let mut source = EditSpec::neutral();
        source.set_exposure_ev(0.9);
        app.clipboard = Some(source);
        app.clipboard_source = "source.DNG".into();
        app.handle(Action::PasteBatch);
        until(&mut app, |app| !app.busy);
        catalog
            .save(
                &photos[2].id,
                photos[2].revision,
                &photos[2].spec,
                &photos[2].selection,
            )
            .unwrap();
        app.handle(Action::BatchConfirm);
        until(&mut app, |app| app.batch_history.entries.len() == 1);
        let failed = app.batch_history.entries[0]
            .items
            .iter()
            .find(|item| item.outcome == crate::batch_history::Outcome::Failure)
            .unwrap()
            .photo_id
            .clone();
        app.grid.photos.retain(|photo| photo.id.as_str() != failed);
        app.batch_history.retry_selected.insert(failed.clone());
        app.recheck_batch_history();
        until(&mut app, |app| app.batch_review.review.is_some());
        let review = app.batch_review.review.as_ref().unwrap();
        assert_eq!(review.saves.len(), 1);
        assert_eq!(review.saves[0].photo.id.as_str(), failed);
        assert_eq!(review.saves[0].photo.revision, photos[2].revision + 1);
    }

    /// 준비 취소·다른 세대의 응답은 현재 검토나 이후 작업의 busy를 해제하지 않는다.
    #[test]
    fn canceled_preparation_and_stale_response_do_not_reopen() {
        let (_dir, catalog, mut app) = fixture();
        app.handle(Action::Presets);
        app.presets.draft.as_mut().unwrap().choice = Some(3);
        app.handle(Action::PresetBatch);
        let generation = app.batch_review.generation;
        assert!(app.busy);
        app.handle(Action::BatchClose);
        assert!(!app.busy);
        assert!(!app.batch_review.modal());
        let job = Job {
            generation,
            source: Source::BuiltIn {
                index: 3,
                strength: 37,
            },
            ids: vec![app.current.as_ref().unwrap().id.clone()],
            current: None,
        };
        let result = prepare(&catalog, job).unwrap();
        app.busy = true;
        app.receive_batch_review(generation, Ok(result));
        assert!(app.busy);
        assert!(!app.batch_review.modal());
        app.busy = false;
        review(&mut app);
        let id = app.current.as_ref().unwrap().id.clone();
        app.handle(Action::Page(100));
        assert!(
            app.grid.selected.contains(&id),
            "modal blocks background actions"
        );
    }

    /// 전체 실패·삭제된 정의·큐 부재에도 성공 기록을 추가하지 않고 검토를 남긴다.
    #[test]
    fn all_failure_changed_definition_and_queue_error() {
        let (_dir, mut catalog, mut app) = fixture();
        let definition = Definition::capture("user".into(), [true; 3], &app.spec);
        app.handle(Action::UserPreset(crate::user_presets::Change::Add(
            definition,
        )));
        until(&mut app, |a| !a.busy);
        let definition = app.presets.users.definitions[0].clone();
        app.handle(Action::Presets);
        app.presets.draft.as_mut().unwrap().user = Some(definition.clone());
        app.handle(Action::PresetBatch);
        until(&mut app, |a| !a.busy);
        app.presets.users.definitions.clear();
        app.handle(Action::BatchConfirm);
        assert!(app.batch_review.error.is_some());
        assert!(!app.busy);
        app.presets.users.definitions.push(definition);
        app.handle(Action::BatchRecheck);
        until(&mut app, |a| !a.busy);
        for save in &app.batch_review.review.as_ref().unwrap().saves {
            catalog
                .save(
                    &save.photo.id,
                    save.photo.revision,
                    &save.photo.spec,
                    &save.selection,
                )
                .unwrap();
        }
        app.handle(Action::BatchConfirm);
        until(&mut app, |a| !a.busy);
        assert!(app.presets.users.preferences.recent.is_empty());
        assert_eq!(app.batch_review.report.as_ref().unwrap().failed.len(), 2);
        assert!(app.batch_undo.is_empty());
        app.handle(Action::BatchRecheck);
        until(&mut app, |a| !a.busy);
        app.worker = None;
        app.handle(Action::BatchConfirm);
        assert!(!app.busy);
        assert!(app.batch_review.active.is_none());
        assert!(app.batch_review.review.is_some());
        assert!(app.batch_review.error.is_some());
    }

    /// 잘못된 대상/오래된 미저장 현재 기준은 부분 검토 없이 거부하며 0%도 정밀 항등으로 남긴다.
    #[test]
    fn prepare_bounds_stale_unsaved_and_zero_strength() {
        let (_dir, mut catalog, app) = fixture();
        let photo = app.current.as_ref().unwrap();
        let job = Job {
            generation: 1,
            source: Source::BuiltIn {
                index: 3,
                strength: 0,
            },
            ids: vec![photo.id.clone()],
            current: None,
        };
        let prepared = prepare(&catalog, job.clone()).unwrap();
        assert_eq!(prepared.saves[0].spec, photo.spec);
        assert_eq!(changed_groups(&prepared.saves[0]), "변경 없음");
        for ids in [
            vec![],
            vec![photo.id.clone(); 2],
            vec![photo.id.clone(); 101],
        ] {
            assert!(prepare(&catalog, Job { ids, ..job.clone() }).is_err());
        }
        catalog
            .save(&photo.id, photo.revision, &photo.spec, &photo.selection)
            .unwrap();
        assert!(
            prepare(
                &catalog,
                Job {
                    current: Some(Save {
                        journal: None,
                        operation: None,
                        photo: photo.clone(),
                        spec: photo.spec,
                        selection: photo.selection.clone()
                    }),
                    ..job
                }
            )
            .is_err()
        );
    }
    /// 최소 창·세 배율에서 100개 긴 대상/오류를 스크롤하면서 고정 확정/취소·결과 버튼을 누른다.
    #[test]
    fn batch_review_small_window_pointer_and_result_controls() {
        for scale in [1.0, 1.5, 2.0] {
            let (_dir, _catalog, mut app) = fixture();
            review(&mut app);
            let first = app.batch_review.review.as_ref().unwrap().saves[0].clone();
            app.batch_review.review.as_mut().unwrap().saves = (0..100)
                .map(|i| {
                    let mut save = first.clone();
                    save.photo.id = PhotoId::parse(&format!("{i:032x}")).unwrap();
                    save.photo.path = std::path::PathBuf::from(format!(
                        "C:/긴 사진 폴더/{}/사진{i}.ARW",
                        "폴더".repeat(50)
                    ));
                    save
                })
                .collect();
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            ctx.set_pixels_per_point(scale);
            for label in ["검토한 사진에 적용", "검토 취소"] {
                let action = click(&ctx, &mut app.batch_review, label);
                assert!(matches!(action, Action::BatchConfirm | Action::BatchClose));
            }
            let prepared = app.batch_review.review.take().unwrap();
            app.batch_review.report = Some(Report {
                source: Some(prepared.source),
                photos: vec![first.photo.clone()],
                failed: vec![Failure {
                    photo: first.photo,
                    error: "다른 실행의 저장과 충돌했습니다. ".repeat(50),
                }],
            });
            for label in ["실패 사진 다시 검토", "성공분 되돌리기", "결과 닫기"]
            {
                let action = click(&ctx, &mut app.batch_review, label);
                assert!(matches!(
                    action,
                    Action::BatchRecheck | Action::BatchUndo | Action::BatchClose
                ));
            }
            let mut action = Action::None;
            let _ = ctx.run(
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
                |ctx| action = app.batch_review.ui(ctx, false, 1),
            );
            assert!(ctx.memory(|memory| memory.focused().is_some()));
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
                |ctx| action = app.batch_review.ui(ctx, false, 1),
            );
            assert!(matches!(action, Action::BatchClose));
        }
    }

    /// 실제 텍스트의 클리핑을 검사하고 egui 포인터 누름/해제로 액션을 얻는다.
    fn click(ctx: &egui::Context, state: &mut State, label: &str) -> Action {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        for _ in 0..3 {
            let _ = ctx.run(input.clone(), |ctx| {
                state.ui(ctx, false, 1);
            });
        }
        let output = ctx.run(input.clone(), |ctx| {
            state.ui(ctx, false, 1);
        });
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                    let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                    assert!(s.clip_rect.contains_rect(rect), "잘린 버튼: {label}");
                    assert!(rect.bottom() < 600.0);
                    Some(rect.center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("보이지 않는 버튼: {label}"));
        let mut action = Action::None;
        for pressed in [true, false] {
            let mut input = input.clone();
            input.events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ];
            let _ = ctx.run(input, |ctx| {
                action = state.ui(ctx, false, 1);
            });
        }
        action
    }

    /// 실제 DJI RAW의 검토/확정·DB 재개·XMP/GPU와 원본 보존을 같은 일괄 경로에서 확인한다.
    #[cfg(feature = "libraw")]
    #[test]
    fn actual_raw_batch_review_restart_xmp_gpu() {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw/DJI_FC6310.DNG");
        let (dir, catalog, mut app) = fixture_at(Some(&source));
        let photos = app.grid.photos.clone();
        let original = std::fs::read(&source).unwrap();
        app.spec.set_exposure_ev(0.75);
        review(&mut app);
        let expected = app.batch_review.review.as_ref().unwrap().saves.clone();
        app.handle(Action::BatchConfirm);
        until(&mut app, |a| !a.busy);
        until(&mut app, |_| {
            expected.iter().all(|s| {
                std::fs::read(s.photo.path.with_extension("xmp"))
                    .ok()
                    .and_then(|b| photo_catalog::xmp::parse(&b).ok())
                    .is_some_and(|x| x.spec == s.spec)
            })
        });
        let reopened = Catalog::open(&dir.path().join("db")).unwrap();
        let gpu = photo_gpu::GpuContext::for_tests().expect("실제 GPU 필요");
        let pipeline = photo_gpu::DevelopPipeline::new(&gpu);
        let frame = crate::decode(&source).unwrap();
        for save in &expected {
            let restored = reopened.load(&save.photo.id).unwrap();
            assert_eq!(restored.spec, save.spec);
            let manual = BUILT_INS[3].apply(&save.photo.spec, 37).unwrap();
            assert_eq!(
                crate::render::preview(&gpu, &pipeline, &frame, &restored.spec, 256)
                    .unwrap()
                    .rgba,
                crate::render::preview(&gpu, &pipeline, &frame, &manual, 256)
                    .unwrap()
                    .rgba
            );
        }
        assert_eq!(
            catalog.load(&photos[1].id).unwrap().revision,
            photos[1].revision
        );
        for photo in photos {
            assert_eq!(std::fs::read(&photo.path).unwrap(), original);
        }
        println!(
            "actual_RAW=DJI copies=3 selected=2 review_confirm_DB_restart_XMP_GPU=equal original=preserved"
        );
    }

    /// 실제 DJI RAW 복사본에서 그룹 복사 검토·재시작·XMP·GPU와 원본 보존을 확인한다.
    #[cfg(feature = "libraw")]
    #[test]
    fn actual_raw_clipboard_review_restart_xmp_gpu() {
        let source_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw/DJI_FC6310.DNG");
        let (dir, _catalog, mut app) = fixture_at(Some(&source_path));
        let photos = app.grid.photos.clone();
        let original = std::fs::read(&source_path).unwrap();
        app.spec.set_wb(-0.2, 0.1);
        let mut source = EditSpec::neutral();
        source.set_exposure_ev(0.65);
        source.set_wb(0.35, -0.15);
        source.set_hsl_band(4, 0.05, 0.2, -0.1);
        assert!(source.set_adjustments([0.35, -0.15, 0.08, 0.12, 0.9, 0.88, 2.5]));
        app.clipboard = Some(source);
        app.clipboard_source = "DJI-source.DNG".into();
        app.copy_groups.crop = true;
        app.handle(Action::PasteBatch);
        until(&mut app, |app| !app.busy);
        let expected = app.batch_review.review.as_ref().unwrap().saves.clone();
        app.handle(Action::BatchConfirm);
        until(&mut app, |app| !app.busy);
        until(&mut app, |app| !app.batch_history.entries.is_empty());
        until(&mut app, |_| {
            expected.iter().all(|save| {
                std::fs::read(save.photo.path.with_extension("xmp"))
                    .ok()
                    .and_then(|bytes| photo_catalog::xmp::parse(&bytes).ok())
                    .is_some_and(|state| state.spec == save.spec)
            })
        });
        let reopened = Catalog::open(&dir.path().join("db")).unwrap();
        let gpu = photo_gpu::GpuContext::for_tests().expect("실제 GPU 필요");
        let pipeline = photo_gpu::DevelopPipeline::new(&gpu);
        let frame = crate::decode(&source_path).unwrap();
        for save in &expected {
            let restored = reopened.load(&save.photo.id).unwrap();
            let manual = app.copy_groups.apply(&source, &save.photo.spec);
            assert_eq!(restored.spec, manual);
            assert_eq!(
                crate::render::preview(&gpu, &pipeline, &frame, &restored.spec, 256)
                    .unwrap()
                    .rgba,
                crate::render::preview(&gpu, &pipeline, &frame, &manual, 256)
                    .unwrap()
                    .rgba
            );
        }
        for photo in photos {
            assert_eq!(std::fs::read(&photo.path).unwrap(), original);
        }
        let history_bytes = std::fs::read(dir.path().join("db.batch-history.json")).unwrap();
        assert!(
            !String::from_utf8_lossy(&history_bytes)
                .contains(dir.path().to_string_lossy().as_ref())
        );
        println!(
            "actual_RAW=DJI copies=3 selected=2 clipboard_review_confirm_DB_restart_XMP_GPU=equal history_path_free original=preserved"
        );
    }
    /// UI 목록이 늦어도 worker의 삭제된 정의는 저장 직전에 거부하고 사진별 실패로 보고한다.
    #[test]
    fn worker_rejects_definition_removed_after_review() {
        let (_dir, catalog, mut app) = fixture();
        app.handle(Action::UserPreset(crate::user_presets::Change::Add(
            Definition::capture("user".into(), [true; 3], &app.spec),
        )));
        until(&mut app, |a| !a.busy);
        let definition = app.presets.users.definitions[0].clone();
        app.handle(Action::Presets);
        app.presets.draft.as_mut().unwrap().user = Some(definition.clone());
        app.handle(Action::PresetBatch);
        until(&mut app, |a| !a.busy);
        let before = app.batch_review.review.as_ref().unwrap().saves.clone();
        app.worker
            .as_ref()
            .unwrap()
            .request(crate::library::Command::UserPresets(
                crate::user_presets::Change::Delete(definition.id),
            ))
            .unwrap();
        app.handle(Action::BatchConfirm);
        until(&mut app, |a| a.batch_review.report.is_some());
        assert_eq!(app.batch_review.report.as_ref().unwrap().failed.len(), 2);
        assert!(app.presets.users.preferences.recent.is_empty());
        for save in before {
            assert_eq!(
                catalog.load(&save.photo.id).unwrap().revision,
                save.photo.revision
            );
        }
    }
}
