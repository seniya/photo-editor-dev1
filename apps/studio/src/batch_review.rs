//! 일괄 사전 설정의 읽기 전용 검토·명시적 확정·사진별 결과. 사진/정의 저장 형식은 바꾸지 않는다.
use crate::{Action, App, library::Save, user_presets::Definition};
use photo_catalog::{Catalog, Photo, PhotoId};
use photo_core::{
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
        }
    }

    /// 삭제·갱신한 사용자 정의를 검토 당시 효과로 자동 재사용하지 않는다.
    pub fn valid(&self, definitions: &[Definition]) -> bool {
        (match self {
            Self::User { definition, .. } => definitions.contains(definition),
            Self::BuiltIn { index, .. } => *index < BUILT_INS.len(),
        }) && self.apply(&EditSpec::neutral()).is_ok()
    }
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
}
impl Guard {
    /// 준비 요청 때의 페이지/체크와 현재 사진 입력을 캡처해 늦은 응답과 확정을 검사한다.
    fn of(app: &App) -> Self {
        Self {
            ids: app.grid.selected.clone(),
            offset: app.grid.offset,
            filter: app.grid.filter.clone(),
            current: app.current.as_ref().map(|photo| Save {
                photo: photo.clone(),
                spec: app.spec,
                selection: app.selection.clone(),
            }),
        }
    }

    /// 미저장 현재 사진을 포함해 검토 뒤 달라진 기준을 조용히 덮지 않는다.
    fn matches(&self, app: &App) -> bool {
        let now = Self::of(app);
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

    /// 고정 하단 버튼과 제한된 스크롤로 100사진/긴 경로/정밀 값도 최소 창에서 검토한다.
    pub fn ui(&mut self, ctx: &egui::Context, busy: bool, can_undo: bool) -> Action {
        if !self.modal() {
            return Action::None;
        }
        let mut action = Action::None;
        let rect = ctx.content_rect();
        egui::Window::new("일괄 보정 검토·결과").collapsible(false).resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width((rect.width()-40.0).min(560.0)).max_width((rect.width()-40.0).min(560.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt("batch-review-items").max_height((rect.height()-210.0).max(100.0)).show(ui, |ui| {
                    if let Some(error) = &self.error { ui.colored_label(egui::Color32::LIGHT_RED, error); }
                    if self.pending { ui.label("선택한 사진의 최신 보정을 읽는 중…"); }
                    if let Some(review) = self.review.as_ref().or(self.active.as_ref()) {
                        ui.label(review.source.label());
                        ui.strong(format!("대상 {}장 · {}", review.saves.len(), if self.active.is_some() { "저장 중" } else { "아직 저장하지 않은 검토" }));
                        ui.label("곡선·구도·선별은 유지합니다. 사진별 바뀌는 숫자를 확인하세요.");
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
                        if ui.add_enabled(!busy && self.error.is_none(), egui::Button::new("검토한 사진에 적용")).clicked() { action=Action::BatchConfirm; }
                        if ui.add_enabled(!busy, egui::Button::new("기준 다시 읽기")).clicked() { action=Action::BatchRecheck; }
                        if ui.button("검토 취소").clicked() { action=Action::BatchClose; }
                    });
                } else if self.pending {
                    if ui.button("검토 취소").clicked() { action=Action::BatchClose; }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        if self.report.as_ref().is_some_and(|r| r.source.is_some() && !r.failed.is_empty()) && ui.add_enabled(!busy, egui::Button::new("실패 사진 다시 검토")).clicked() { action=Action::BatchRecheck; }
                        if ui.add_enabled(!busy && can_undo && self.report.as_ref().is_some_and(|r| r.source.is_some()), egui::Button::new("성공분 되돌리기")).clicked() { action=Action::BatchUndo; }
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
    let mut groups = [false; 3];
    for (index, field) in Field::all().enumerate() {
        if field.value(&save.photo.spec) != field.value(&save.spec) {
            match index {
                0..=6 => groups[0] = true,
                7..=8 => groups[1] = true,
                14..=31 => groups[2] = true,
                _ => {}
            }
        }
    }
    let labels: Vec<_> = groups
        .iter()
        .zip(["노출·톤", "WB", "HSL"])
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
        return Err("현재 페이지에서 1~100장의 서로 다른 사진을 체크하세요.".into());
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
        self.request_batch_review(source, ids);
    }

    /// 재검토도 고정 ID만 새로 읽으며 현재 페이지 밖 대상을 조용히 끼우거나 제외하지 않는다.
    fn request_batch_review(&mut self, source: Source, ids: Vec<PhotoId>) {
        if !source.valid(&self.presets.users.definitions) {
            self.batch_review.error =
                Some("정의가 바뀌었습니다. 검토를 닫고 목록에서 다시 선택하세요.".into());
            self.fail("정의가 바뀌었습니다. 목록에서 다시 선택하세요.".into());
            return;
        }
        if ids.is_empty()
            || ids
                .iter()
                .any(|id| !self.grid.photos.iter().any(|p| &p.id == id))
        {
            self.batch_review.error =
                Some("검토를 닫고 현재 페이지에서 대상 사진을 다시 체크하세요.".into());
            self.fail("현재 페이지에서 검토할 사진을 다시 체크하세요.".into());
            return;
        }
        let guard = Guard::of(self);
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
            self.batch_review.error =
                Some("대상 또는 보정이 바뀌었습니다. 검토를 닫고 다시 선택하세요.".into());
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
            || !review.source.valid(&self.presets.users.definitions)
        {
            self.batch_review.error =
                Some("대상·보정·정의가 바뀌었습니다. 기준을 다시 읽거나 검토를 취소하세요.".into());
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
            self.request_batch_review(source, ids);
        }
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
                state.ui(ctx, false, true);
            });
        }
        let output = ctx.run(input.clone(), |ctx| {
            state.ui(ctx, false, true);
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
                action = state.ui(ctx, false, true);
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
