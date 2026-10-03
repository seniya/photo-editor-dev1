//! SQLite 정본에서 누락·대기 XMP를 계획하고 재검사 뒤 사진별로 재구축한다.
use crate::Action;
#[cfg(test)]
use photo_catalog::{Catalog, SyncStatus};
use photo_catalog::{Photo, PhotoId, XmpRebuildSource, preflight_xmp_rebuild, read_sidecar};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const READ_WORKERS: usize = 4;

/// 전체 카탈로그와 현재 페이지 체크 사진 중 재구축 조사 범위를 고른다.
#[derive(Clone, Debug)]
pub enum Scope {
    Batch {
        after: Option<PhotoId>,
        limit: usize,
    },
    Selected(Vec<PhotoId>),
}

/// 한 사진의 재구축 가능성과 적용 결과를 함께 표현한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStatus {
    Current,
    Missing,
    Pending,
    Conflict,
    Damaged,
    Rebuilt,
    Failed,
    Cancelled,
}

impl RowStatus {
    /// 긴 목록과 경로 없는 진단 집계에 사용하는 상태 이름이다.
    fn label(self) -> &'static str {
        match self {
            Self::Current => "이미 최신",
            Self::Missing => "XMP 누락",
            Self::Pending => "동기화 대기",
            Self::Conflict => "충돌 제외",
            Self::Damaged => "손상 제외",
            Self::Rebuilt => "재구축 완료",
            Self::Failed => "재구축 실패",
            Self::Cancelled => "취소",
        }
    }
}

/// 새 생성·소유 값 갱신·제외를 파일 쓰기 전에 보여 주는 계획이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WritePlan {
    Create,
    UpdateOwned,
    NoWrite,
    Excluded,
}

impl WritePlan {
    /// 검토 화면에 표시할 제한된 계획 이름이다.
    fn label(self) -> &'static str {
        match self {
            Self::Create => "새 sidecar 생성",
            Self::UpdateOwned => "소유 값만 갱신",
            Self::NoWrite => "쓰기 없음",
            Self::Excluded => "자동 쓰기 제외",
        }
    }
}

/// DB 스냅숏·검토 원문·사용자 포함 여부를 안정 ID에 결합한 한 행이다.
#[derive(Clone, Debug)]
pub struct Row {
    pub source: XmpRebuildSource,
    pub reviewed: Option<photo_catalog::XmpBytes>,
    pub status: RowStatus,
    pub plan: WritePlan,
    pub included: bool,
    pub detail: String,
    pub backup: Option<std::path::PathBuf>,
}

impl Row {
    /// 다시 적용할 수 없는 행은 ID·결과를 남기고 원문 참조를 해제한다.
    pub(crate) fn release_unused(&mut self) {
        if !self.eligible() {
            self.reviewed = None;
            self.source.baseline = None;
        }
    }

    /// 자동 재구축 대상으로 선택할 수 있는 사전 검증 통과 행인지 반환한다.
    pub(crate) fn eligible(&self) -> bool {
        matches!(self.status, RowStatus::Missing | RowStatus::Pending)
    }
}

/// 한 번의 제한 조사로 만든 사진별 쓰기 계획과 경로 없는 집계다.
#[derive(Clone, Debug)]
pub struct Review {
    pub page: Option<photo_catalog::XmpReviewPage>,
    pub rows: Vec<Row>,
}

impl Review {
    /// 명시적으로 포함한 유효 재구축 사진 수를 반환한다.
    pub fn chosen_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.included && row.eligible())
            .count()
    }

    /// 실패·취소된 사진만 최신 DB와 파일 기준으로 다시 계획할 ID를 반환한다.
    pub fn retry_ids(&self) -> Vec<PhotoId> {
        self.rows
            .iter()
            .filter(|row| matches!(row.status, RowStatus::Failed | RowStatus::Cancelled))
            .map(|row| row.source.photo.id.clone())
            .collect()
    }

    /// 자동 결정하지 않은 충돌·손상 사진을 로드맵 23 검토로 보낼 ID를 반환한다.
    pub fn conflict_ids(&self) -> Vec<PhotoId> {
        self.rows
            .iter()
            .filter(|row| matches!(row.status, RowStatus::Conflict | RowStatus::Damaged))
            .map(|row| row.source.photo.id.clone())
            .collect()
    }

    /// 경로를 제외한 상태별 개수를 안정된 문자열로 만든다.
    pub fn summary(&self) -> String {
        [
            RowStatus::Current,
            RowStatus::Missing,
            RowStatus::Pending,
            RowStatus::Conflict,
            RowStatus::Damaged,
            RowStatus::Rebuilt,
            RowStatus::Failed,
            RowStatus::Cancelled,
        ]
        .into_iter()
        .filter_map(|status| {
            let count = self.rows.iter().filter(|row| row.status == status).count();
            (count > 0).then(|| format!("{} {count}", status.label()))
        })
        .collect::<Vec<_>>()
        .join(" · ")
    }

    /// 사전 검증을 통과한 행의 포함 여부를 한 번에 바꾼다.
    fn select_eligible(&mut self, included: bool) {
        for row in &mut self.rows {
            if row.eligible() {
                row.included = included;
            }
        }
    }
}

/// 사진별 재구축 결과와 다시 읽은 최신 카탈로그 행을 함께 반환한다.
pub struct Outcome {
    pub review: Review,
    pub photos: Vec<Photo>,
}

/// 최대 네 작업자가 전체/체크 범위 XMP를 제한 읽고 안정 ID 순서의 계획을 만든다.
pub fn inventory(
    sources: Vec<XmpRebuildSource>,
    cancelled: &(impl Fn() -> bool + Sync),
) -> Result<Review, String> {
    inventory_with_budget(
        sources,
        cancelled,
        photo_catalog::review_budget::MAX_REVIEW_BYTES,
    )
}

/// 동일 조사 경로에 테스트 가능한 바이트 한도를 주입한다.
fn inventory_with_budget(
    sources: Vec<XmpRebuildSource>,
    cancelled: &(impl Fn() -> bool + Sync),
    limit: usize,
) -> Result<Review, String> {
    use photo_catalog::review_budget::{ByteBudget, LIMIT_MESSAGE, MAX_REVIEW_BYTES, check_rows};
    check_rows(sources.len())?;
    let baselines = ByteBudget::new(MAX_REVIEW_BYTES);
    for source in &sources {
        baselines.reserve(source.baseline.as_ref().map_or(0, |bytes| bytes.len()))?;
    }
    let budget = ByteBudget::new(limit);
    let exceeded = AtomicBool::new(false);
    if sources.is_empty() {
        return Ok(Review {
            rows: Vec::new(),
            page: None,
        });
    }
    let next = AtomicUsize::new(0);
    let rows = Mutex::new(Vec::with_capacity(sources.len()));
    std::thread::scope(|scope| {
        for _ in 0..READ_WORKERS.min(sources.len()) {
            scope.spawn(|| {
                loop {
                    if cancelled() || exceeded.load(Ordering::Relaxed) {
                        break;
                    }
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(source) = sources.get(index) else {
                        break;
                    };
                    let row = inspect(source);
                    if budget
                        .reserve(row.reviewed.as_ref().map_or(0, |bytes| bytes.len()))
                        .is_err()
                    {
                        exceeded.store(true, Ordering::Relaxed);
                        break;
                    }
                    rows.lock().expect("XMP result mutex").push(row);
                }
            });
        }
    });
    if cancelled() {
        return Err("XMP 재구축 인벤토리를 취소했습니다.".into());
    }
    if exceeded.load(Ordering::Relaxed) {
        return Err(LIMIT_MESSAGE.into());
    }
    let mut rows = rows.into_inner().expect("XMP rebuild result mutex");
    rows.sort_by(|left, right| {
        left.source
            .photo
            .id
            .as_str()
            .cmp(right.source.photo.id.as_str())
    });
    Ok(Review { rows, page: None })
}

/// 한 DB 스냅숏의 RAW·sidecar·baseline을 제한 검사해 쓰기 계획 하나를 만든다.
fn inspect(source: &XmpRebuildSource) -> Row {
    let destination = source.photo.path.with_extension("xmp");
    let current = match read_sidecar(&destination) {
        Ok(current) => current,
        Err(error) => return excluded(source, RowStatus::Damaged, error),
    };
    let parsed = match current
        .as_deref()
        .map(photo_catalog::xmp::parse)
        .transpose()
    {
        Ok(parsed) => parsed,
        Err(error) => return excluded(source, RowStatus::Damaged, error),
    };
    if current.is_none()
        && let Some(baseline) = source.baseline.as_deref()
        && let Err(error) = photo_catalog::xmp::parse(baseline)
    {
        return excluded(
            source,
            RowStatus::Damaged,
            format!("저장된 XMP 기준 원문 손상: {error}"),
        );
    }
    if let Err(error) = preflight_xmp_rebuild(source) {
        return excluded(source, RowStatus::Conflict, error);
    }
    if source.photo.sync_state == "conflict" {
        return excluded(
            source,
            RowStatus::Conflict,
            "기존 XMP 충돌은 사진별 일괄 검토에서 승자를 선택해야 합니다.".into(),
        );
    }
    let Some(bytes) = current else {
        return Row {
            source: source.clone(),
            reviewed: None,
            status: RowStatus::Missing,
            plan: WritePlan::Create,
            included: false,
            detail: if source.baseline.is_some() {
                "저장된 기준 원문의 비소유 속성을 보존해 새 sidecar를 만듭니다.".into()
            } else {
                "카탈로그 소유 값으로 새 sidecar를 만듭니다.".into()
            },
            backup: None,
        };
    };
    let owned_equal = parsed.is_some_and(|state| {
        state.spec == source.photo.spec && state.selection == source.photo.selection
    });
    if source.baseline.as_deref() != Some(bytes.as_slice()) {
        return excluded(
            source,
            RowStatus::Conflict,
            "현재 XMP가 카탈로그에 저장된 기준 원문과 다릅니다.".into(),
        );
    }
    if owned_equal
        && source.photo.sync_state == "synced"
        && source.synced_revision == Some(source.photo.revision)
    {
        return Row {
            source: source.clone(),
            reviewed: source.baseline.clone(),
            status: RowStatus::Current,
            plan: WritePlan::NoWrite,
            included: false,
            detail: "파일 바이트와 소유 값이 현재 DB revision에 맞습니다.".into(),
            backup: None,
        };
    }
    Row {
        source: source.clone(),
        reviewed: source.baseline.clone(),
        status: RowStatus::Pending,
        plan: WritePlan::UpdateOwned,
        included: false,
        detail: "현재 원문의 비소유 범위를 보존하고 DB 소유 값만 갱신합니다.".into(),
        backup: None,
    }
}

/// 자동 쓰기에서 제외할 행을 공통 필드와 함께 만든다.
fn excluded(source: &XmpRebuildSource, status: RowStatus, detail: String) -> Row {
    Row {
        source: source.clone(),
        reviewed: None,
        status,
        plan: WritePlan::Excluded,
        included: false,
        detail,
        backup: None,
    }
}

/// 포함한 사진을 하나씩 재검사·공개하고 취소 뒤 남은 사진은 수정하지 않는다.
#[cfg(test)]
pub fn apply(
    catalog: &mut Catalog,
    mut review: Review,
    cancelled: &impl Fn() -> bool,
) -> Result<Outcome, String> {
    if review.chosen_count() == 0 {
        return Err("재구축할 XMP를 한 장 이상 선택하세요.".into());
    }
    let mut photos = Vec::new();
    let mut stopped = false;
    for row in &mut review.rows {
        if !row.included || !row.eligible() {
            continue;
        }
        if stopped || cancelled() {
            stopped = true;
            row.status = RowStatus::Cancelled;
            row.detail = "취소 전에 시작하지 않아 DB와 XMP를 바꾸지 않았습니다.".into();
            continue;
        }
        let original_revision = row.source.photo.revision;
        match catalog.rebuild_xmp(&row.source, row.reviewed.as_deref()) {
            Ok(report) if report.status == SyncStatus::Synced => {
                let photo = catalog
                    .load(&row.source.photo.id)
                    .map_err(|error| error.to_string())?;
                if photo.revision != original_revision {
                    return Err("XMP 재구축이 DB 편집 revision을 바꿨습니다.".into());
                }
                row.status = RowStatus::Rebuilt;
                row.detail = "공개 파일을 재파싱해 DB 소유 값과 정확히 대조했습니다.".into();
                row.backup = report.backup;
                photos.push(photo);
            }
            Ok(report) => {
                row.status = RowStatus::Failed;
                row.detail = report.message.unwrap_or_else(|| "XMP 재구축 실패".into());
            }
            Err(error) => {
                row.status = RowStatus::Failed;
                row.detail = error.to_string();
            }
        }
    }
    Ok(Outcome { review, photos })
}

enum Screen {
    Scope,
    Review(Review),
}

/// 범위·포함 선택·부분 결과를 앱 실행 중에만 유지하는 비모달 상태다.
#[derive(Default)]
pub struct State {
    screen: Option<Screen>,
    cached_summary: String,
    retained: (usize, usize),
    hidden: bool,
    view: crate::xmp_review_view::View,
    selected: Vec<PhotoId>,
    selected_only: bool,
    batch_size: usize,
    pub(crate) range_notice: crate::xmp_review_view::RangeNotice,
    pub pending: bool,
    pub progress: Option<crate::library::XmpApplyProgress>,
    pub error: Option<String>,
}

impl State {
    /// 카탈로그/검토 수명은 새로 시작하고 지원 진단은 세션 끝까지 유지한다.
    pub fn reset(&mut self) {
        let mut notice = std::mem::take(&mut self.range_notice);
        notice.reset();
        *self = Self {
            range_notice: notice,
            ..Default::default()
        };
    }

    /// 검토 교체 경계에서 불필요한 원문을 회수하고 표시용 집계를 한 번 만든다.
    fn install_review(&mut self, mut review: Review) {
        for row in &mut review.rows {
            row.release_unused();
        }
        self.retained = (
            review
                .rows
                .iter()
                .map(|row| row.source.baseline.as_ref().map_or(0, |bytes| bytes.len()))
                .sum(),
            review
                .rows
                .iter()
                .map(|row| row.reviewed.as_ref().map_or(0, |bytes| bytes.len()))
                .sum(),
        );
        self.cached_summary = review.summary();
        self.screen = Some(Screen::Review(review));
        self.view = Default::default();
        self.error = None;
    }

    /// 실행 중인 작업은 보존하며 유휴 검토와 검색 색인만 명시적으로 비운다.
    fn clear_review(&mut self) -> bool {
        if self.pending {
            return false;
        }
        self.screen = Some(Screen::Scope);
        self.range_notice.reset();
        self.cached_summary.clear();
        self.retained = (0, 0);
        self.view = Default::default();
        self.error = None;
        self.progress = None;
        true
    }

    /// 현재 페이지 체크 ID를 복사하고 범위 선택 화면을 연다.
    pub fn open(&mut self, selected: Vec<PhotoId>) {
        self.hidden = false;
        self.selected = selected;
        if self.screen.is_some() || self.pending {
            return;
        }
        self.screen = Some(Screen::Scope);
        self.batch_size = 100;
        self.selected_only = false;
        self.pending = false;
        self.progress = None;
        self.error = None;
    }

    /// worker의 제한 조사 결과를 사진별 쓰기 계획 화면에 반영한다.
    pub fn inventoried(&mut self, result: Result<Review, String>) {
        self.pending = false;
        self.progress = None;
        match result {
            Ok(review) => {
                self.range_notice.inventoried(review.page.as_ref());
                self.install_review(review);
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// 파일 공개·재검증 결과를 유지하고 최신 사진을 호출자에게 돌려준다.
    pub fn finished(&mut self, result: Result<Outcome, String>) -> Option<Vec<Photo>> {
        self.range_notice.applied();
        self.pending = false;
        self.progress = None;
        match result {
            Ok(outcome) => {
                self.install_review(outcome.review);
                Some(outcome.photos)
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// 창을 숨겨도 작업과 검토 결과는 유지한다.
    pub fn hide(&mut self) {
        self.hidden = true;
    }

    /// 지원 기록에 원문·경로 없이 창 수명과 행 수만 공개한다.
    pub fn diagnostic(&self) -> String {
        let rows = match &self.screen {
            Some(Screen::Review(review)) => review.rows.len(),
            _ => 0,
        };
        format!(
            "pending={} hidden={} rows={} error={} baseline_bytes={} file_bytes={} row_limit={} byte_limit={}",
            self.pending,
            self.hidden,
            rows,
            self.error.is_some(),
            self.retained.0,
            self.retained.1,
            photo_catalog::review_budget::MAX_REVIEW_ROWS,
            photo_catalog::review_budget::MAX_REVIEW_BYTES,
        )
    }

    /// 사진 경로 없이 재열기 가능한 검토 상태를 반환한다.
    pub fn summary(&self) -> Option<String> {
        if self.pending {
            Some(
                self.progress
                    .as_ref()
                    .map_or_else(|| "준비 중".into(), |p| p.label()),
            )
        } else if matches!(&self.screen, Some(Screen::Review(_))) {
            Some(self.cached_summary.clone())
        } else {
            self.error.as_ref().map(|_| "검토 오류".into())
        }
    }

    /// 최소 창에서 긴 계획은 스크롤하고 적용·재계획·충돌 검토 행동은 아래에 고정한다.
    pub fn ui(&mut self, ctx: &egui::Context) -> Action {
        crate::workspace_keyboard::surface(
            ctx,
            "xmp-rebuild",
            !self.hidden && (self.screen.is_some() || self.pending || self.error.is_some()),
        );
        if self.hidden || (self.screen.is_none() && !self.pending && self.error.is_none()) {
            return Action::None;
        }
        let mut action = Action::None;
        let rect = ctx.content_rect();
        crate::theme::dialog("카탈로그 정본 XMP 재구축", crate::theme::DIALOG_M)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(20.0, 70.0))
            .default_width((rect.width() - 40.0).min(crate::theme::DIALOG_XL))
            .show(ctx, |ui| {
                self.batch_size = if self.batch_size == 0 { 100 } else { self.batch_size.clamp(1, 100) };
                ui.add_enabled_ui(!self.pending, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("검토 묶음 크기");
                        ui.add(egui::DragValue::new(&mut self.batch_size).range(1..=100).suffix("장"));
                    });
                });
                ui.weak("전체 범위를 ID 순으로 나눠 읽습니다. 다음 묶음은 자동 적용하지 않습니다.");
                if let Some(Screen::Review(review)) = &self.screen && let Some(page) = &review.page {
                    ui.label(format!("요청 시점 전체 {}장 · 이번 {}장 · 커서 뒤 남은 {}장", page.total, review.rows.len(), page.remaining));
                    ui.weak(self.range_notice.label());
                    if self.range_notice.controls(ui, !self.pending) {
                        action = Action::XmpScopeCheck { rebuild: true };
                    }
                }
                let mut visible = Vec::new();
                if !self.pending && let Some(Screen::Review(review)) = &self.screen {
                    self.view.controls(ui);
                    let indices = self.view.matching(review.rows.iter().enumerate().map(|(index, row)| (
                        index, row.source.photo.path.as_path(), matches!(row.status, RowStatus::Conflict | RowStatus::Damaged | RowStatus::Failed | RowStatus::Cancelled), row.included
                    )));
                    visible = self.view.page(ui, &indices, true).to_vec();
                }
                if !self.pending && let Some((index, key)) = self.view.take_command()
                    && let Some(Screen::Review(review)) = &mut self.screen
                    && let Some(row) = review.rows.get_mut(index)
                    && key == egui::Key::Space && row.eligible() {
                    row.included = !row.included;
                }
                egui::ScrollArea::vertical()
                    .max_height(crate::xmp_review_view::body_height(ui, rect.height()))
                    .show(ui, |ui| {
                        if let Some(error) = &self.error {
                            crate::theme::error_text(ui, error);
                        }
                        if self.pending {
                            let progress = self.progress.as_ref().map(|p| p.label()).unwrap_or_else(|| "적용 요청을 준비하고 있습니다…".into());
                            ui.add(egui::Label::new(&progress).truncate()).on_hover_text(&progress);
                            ui.label("RAW·DB·XMP 기준을 작업 스레드에서 다시 확인하고 있습니다…");
                            ui.weak("취소는 사진 경계에서 반영되며 시작하지 않은 사진은 바꾸지 않습니다.");
                            return;
                        }
                        match &mut self.screen {
                            Some(Screen::Scope) => {
                                crate::theme::section(ui, "재구축 범위", "");
                                ui.radio_value(&mut self.selected_only, false, "전체 카탈로그");
                                ui.add_enabled_ui(!self.selected.is_empty(), |ui| {
                                    ui.radio_value(
                                        &mut self.selected_only,
                                        true,
                                        format!("선택한 사진 {}장", self.selected.len()),
                                    );
                                });
                                ui.label("조사만으로 DB와 파일은 바뀌지 않습니다. 충돌·손상은 자동 선택하지 않습니다.");
                            }
                            Some(Screen::Review(review)) => {
                                crate::theme::section(ui, "사진별 XMP 쓰기 계획", "");
                                ui.label(&self.cached_summary);
                                ui.horizontal(|ui| {
                                    if ui.button("재구축 가능 전체 선택").clicked() {
                                        review.select_eligible(true);
                                    }
                                    if ui.button("전체 선택 해제").clicked() {
                                        review.select_eligible(false);
                                    }
                                });
                                ui.weak("기존 원문의 비소유 속성은 보존하며 RAW와 DB 편집 revision은 바꾸지 않습니다.");
                                ui.separator();
                                for index in &visible {
                                    let row = &mut review.rows[*index];
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_enabled_ui(row.eligible(), |ui| {
                                            ui.checkbox(&mut row.included, "포함");
                                        });
                                        self.view.row(ui, *index, format!(
                                            "{} · {} · revision {}",
                                            row.status.label(),
                                            row.source.photo.path.display(),
                                            row.source.photo.revision
                                        ));
                                    });
                                    ui.weak(format!("계획: {} · {}", row.plan.label(), row.detail));
                                    if let Some(backup) = &row.backup {
                                        ui.weak(format!("이전 XMP 백업: {}", backup.display()));
                                    }
                                    ui.add_space(crate::theme::SPACE_M);
                                }
                            }
                            None => {}
                        }
                    });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if self.pending {
                        if crate::theme::button(ui, "취소").clicked() {
                            action = Action::XmpRebuildCancel;
                        }
                    } else {
                        match &self.screen {
                            Some(Screen::Scope) => {
                                if ui.button("재구축 인벤토리 만들기").clicked() {
                                    action = Action::XmpRebuildInventory(if self.selected_only {
                                        Scope::Selected(self.selected.clone())
                                    } else {
                                        Scope::Batch { after: None, limit: self.batch_size }
                                    });
                                }
                            }
                            Some(Screen::Review(review)) => {
                                if let Some(page) = &review.page {
                                    if ui.add_enabled(page.next.is_some(), egui::Button::new("다음 검토 묶음")).on_hover_text("현재 묶음의 미적용 선택을 넘기고 다음 범위를 읽습니다. 실패·취소 시 현재 검토를 유지합니다.").clicked() {
                                        action = Action::XmpRebuildInventory(Scope::Batch { after: page.next.clone(), limit: self.batch_size });
                                    }
                                    if ui.button("처음부터 다시 조사").on_hover_text("성공하면 현재 미적용 선택을 새 첫 묶음으로 교체합니다. 실패·취소는 기존 검토와 안내를 유지합니다.").clicked() {
                                        action = Action::XmpRebuildInventory(Scope::Batch { after: None, limit: self.batch_size });
                                    }
                                    if ui.button("현재 묶음 다시 읽기").on_hover_text("성공하면 현재 선택을 새 결과로 교체합니다. 커서 앞 범위는 조사하지 않습니다.").clicked() {
                                        action = Action::XmpRebuildInventory(Scope::Batch { after: page.after.clone(), limit: self.batch_size });
                                    }
                                }
                                if review.page.is_none() && ui.button("전체 최신 재검토").clicked() {
                                    action = Action::XmpRebuildInventory(Scope::Selected(review.rows.iter().map(|row| row.source.photo.id.clone()).collect()));
                                }
                                if ui.button("새 범위 · 검토 비우기").on_hover_text("현재 검토와 선택을 비웁니다. 저장된 편집과 XMP 파일은 바꾸지 않습니다.").clicked() {
                                    self.clear_review();
                                    return;
                                }
                                if crate::theme::primary(ui,
                                        &format!("선택한 {}장 재구축", review.chosen_count()),
                                        review.chosen_count() > 0)
                                    .clicked()
                                {
                                    action = Action::XmpRebuildApply(review.clone());
                                }
                                let retry = review.retry_ids();
                                if !retry.is_empty()
                                    && ui.button("실패·취소만 최신 기준 재계획").clicked()
                                {
                                    action = Action::XmpRebuildInventory(Scope::Selected(retry));
                                }
                                let conflicts = review.conflict_ids();
                                if !conflicts.is_empty()
                                    && ui.button("충돌 사진을 XMP 검토로 열기").clicked()
                                {
                                    action = Action::XmpRebuildReviewConflicts(conflicts);
                                }
                            }
                            None => {}
                        }
                    }
                    let close = crate::theme::button(ui, "닫기").on_hover_text("작업과 결과를 보존하고 창만 숨깁니다.");
                    crate::workspace_keyboard::entry(&close, "xmp-rebuild");
                    if close.clicked() {
                        action = Action::XmpRebuildClose;
                    }
                });
            });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::{PhotoMetadata, Selection};
    use photo_core::edit::EditSpec;
    use std::fs;

    /// 최소 창 세 배율에서 실제 포인터로 검토를 비워 저장값을 유지한다.
    #[test]
    fn clear_review_button_releases_at_minimum_scales() {
        let (_dir, catalog, photos) = fixture(1);
        for scale in [1.0, 1.5, 2.0] {
            let ids = vec![photos[0].id.clone()];
            let review =
                inventory(catalog.xmp_rebuild_sources(Some(&ids)).unwrap(), &|| false).unwrap();
            let mut state = State::default();
            state.inventoried(Ok(review));
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |ctx| {
                        state.ui(ctx);
                    },
                ));
            }
            let point = output
                .unwrap()
                .shapes
                .iter()
                .find_map(|shape| shape_text_center(&shape.shape, "새 범위 · 검토 비우기"))
                .expect("검토 비우기 버튼");
            assert!(rect.contains(point));
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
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
                    |ctx| {
                        state.ui(ctx);
                    },
                );
            }
            assert!(matches!(state.screen, Some(Screen::Scope)));
            assert_eq!(
                catalog.load(&photos[0].id).unwrap().revision,
                photos[0].revision
            );
        }
    }

    /// 숨김과 실패는 원문을 보존하고 pending 비우기는 거절하며 유휴 비우기는 실제 참조를 해제한다.
    #[test]
    fn retained_resource_lifetime_and_explicit_clear() {
        let (_dir, catalog, photos) = fixture(1);
        let ids = vec![photos[0].id.clone()];
        let mut review =
            inventory(catalog.xmp_rebuild_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        let bytes: photo_catalog::XmpBytes =
            photo_catalog::xmp::merge(None, &photos[0].spec, &photos[0].selection)
                .unwrap()
                .into();
        let weak = std::sync::Arc::downgrade(&bytes);
        let size = bytes.len();
        review.rows[0].reviewed = Some(bytes);
        let mut state = State::default();
        state.inventoried(Ok(review));
        assert!(state.diagnostic().contains(&format!("file_bytes={size}")));
        assert!(
            !state
                .diagnostic()
                .contains(&photos[0].path.display().to_string())
        );
        state.hide();
        state.open(Vec::new());
        state.inventoried(Err("budget".into()));
        assert!(weak.upgrade().is_some());
        state.pending = true;
        assert!(!state.clear_review());
        assert!(weak.upgrade().is_some());
        state.pending = false;
        assert!(state.clear_review());
        assert!(weak.upgrade().is_none());
        assert!(state.diagnostic().contains("file_bytes=0"));
        assert!(state.cached_summary.is_empty());
        assert!(matches!(state.screen, Some(Screen::Scope)));
    }

    /// 결과와 재시도 ID는 보존하면서 실패·완료·취소 행의 원문 참조를 해제한다.
    #[test]
    fn terminal_rows_release_bytes_and_keep_retry_identity() {
        let (_dir, catalog, photos) = fixture(1);
        let ids = vec![photos[0].id.clone()];
        let mut review =
            inventory(catalog.xmp_rebuild_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        let bytes: photo_catalog::XmpBytes = vec![1, 2, 3].into();
        let weak = std::sync::Arc::downgrade(&bytes);
        review.rows[0].source.baseline = Some(bytes.clone());
        review.rows[0].reviewed = Some(bytes);
        review.rows[0].status = RowStatus::Failed;
        let mut state = State::default();
        state.finished(Ok(Outcome {
            review,
            photos: Vec::new(),
        }));
        assert!(weak.upgrade().is_none());
        let Some(Screen::Review(review)) = &state.screen else {
            panic!("review retained")
        };
        assert_eq!(review.retry_ids(), ids);
        assert_eq!(state.retained, (0, 0));
    }

    /// 새 결과의 요약은 교체되고 실패한 재검토는 기존 요약과 검토를 보존한다.
    #[test]
    fn cached_summary_updates_on_results_and_survives_errors() {
        let (_dir, catalog, photos) = fixture(1);
        let ids = vec![photos[0].id.clone()];
        let mut review =
            inventory(catalog.xmp_rebuild_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        let mut state = State::default();
        state.inventoried(Ok(review.clone()));
        assert_eq!(state.summary(), Some(review.summary()));
        review.rows[0].status = RowStatus::Rebuilt;
        state.finished(Ok(Outcome {
            review: review.clone(),
            photos: Vec::new(),
        }));
        assert_eq!(state.summary(), Some(review.summary()));
        state.inventoried(Err("budget".into()));
        assert_eq!(state.summary(), Some(review.summary()));
    }

    /// 적용용 복제는 원문 할당을 공유하되 사용자 선택은 원본과 독립적으로 유지한다.
    #[test]
    fn cloned_review_shares_bytes_but_not_selection() {
        let (_dir, catalog, photos) = fixture(1);
        let ids = vec![photos[0].id.clone()];
        let mut sources = catalog.xmp_rebuild_sources(Some(&ids)).unwrap();
        let bytes = photo_catalog::xmp::merge(None, &photos[0].spec, &photos[0].selection).unwrap();
        fs::write(photos[0].path.with_extension("xmp"), &bytes).unwrap();
        sources[0].baseline = Some(bytes.into());
        let review = inventory(sources, &|| false).unwrap();
        let mut copy = review.clone();
        assert!(std::sync::Arc::ptr_eq(
            review.rows[0].reviewed.as_ref().unwrap(),
            copy.rows[0].reviewed.as_ref().unwrap()
        ));
        assert!(std::sync::Arc::ptr_eq(
            review.rows[0].source.baseline.as_ref().unwrap(),
            review.rows[0].reviewed.as_ref().unwrap()
        ));
        copy.rows[0].included = true;
        assert!(!review.rows[0].included);
    }

    /// 실제 파일 누적 바이트의 정확한 경계와 초과 거절, 원본 보존을 확인한다.
    #[test]
    fn review_budget_counts_all_file_bytes() {
        let (_dir, catalog, photos) = fixture(3);
        let ids = photos.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        let mut sources = catalog.xmp_rebuild_sources(Some(&ids)).unwrap();
        let mut total = 0;
        for source in &mut sources {
            let bytes =
                photo_catalog::xmp::merge(None, &source.photo.spec, &source.photo.selection)
                    .unwrap();
            total += bytes.len();
            fs::write(source.photo.path.with_extension("xmp"), &bytes).unwrap();
            source.baseline = Some(bytes.into());
        }
        let review = inventory_with_budget(sources.clone(), &|| false, total).unwrap();
        assert_eq!(
            review
                .rows
                .iter()
                .map(|r| r.reviewed.as_ref().map_or(0, |b| b.len()))
                .sum::<usize>(),
            total
        );
        assert!(
            inventory_with_budget(sources, &|| false, total - 1)
                .unwrap_err()
                .contains("32 MiB")
        );
        assert_eq!(fs::read(&photos[0].path).unwrap(), b"raw-0");
    }

    /// 행 상한 거절은 기존 검토·선택을 보존하고 빈/취소 입력을 부분 성공으로 만들지 않는다.
    #[test]
    fn review_budget_rejection_keeps_previous_review() {
        let (_dir, catalog, photos) = fixture(1);
        let ids = vec![photos[0].id.clone()];
        let sources = catalog.xmp_rebuild_sources(Some(&ids)).unwrap();
        let review = inventory(sources.clone(), &|| false).unwrap();
        let mut state = State::default();
        state.inventoried(Ok(review));
        state.pending = true;
        state.inventoried(inventory(vec![sources[0].clone(); 10_001], &|| false));
        assert!(state.error.as_ref().unwrap().contains("10,000"));
        assert!(matches!(&state.screen, Some(Screen::Review(review)) if review.rows.len() == 1));
        assert!(!state.pending);
        assert!(inventory(sources, &|| true).is_err());
    }

    /// 숨김·재열기는 준비와 결과를 보존하고 오류도 경로 없는 진단으로만 집계한다.
    #[test]
    fn nonmodal_hide_reopen_keeps_pending_result_and_error() {
        let mut state = State::default();
        state.open(Vec::new());
        state.pending = true;
        state.hide();
        state.open(Vec::new());
        assert!(state.pending);
        assert!(!state.hidden);
        state.hide();
        state.inventoried(Ok(Review {
            rows: Vec::new(),
            page: None,
        }));
        assert!(state.hidden);
        assert!(!state.pending);
        state.open(Vec::new());
        assert!(matches!(state.screen, Some(Screen::Review(_))));
        state.inventoried(Err("D:/private/photo.xmp".into()));
        assert!(!state.diagnostic().contains("private"));
        assert!(state.diagnostic().contains("error=true"));
    }

    /// 실제 파일을 등록하고 편집 저장까지 끝낸 사진 묶음을 만든다.
    fn fixture(count: usize) -> (tempfile::TempDir, Catalog, Vec<Photo>) {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let mut photos = Vec::new();
        for index in 0..count {
            let raw = dir.path().join(format!("photo-{index}.DNG"));
            fs::write(&raw, format!("raw-{index}")).unwrap();
            let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
            let mut spec = EditSpec::neutral();
            spec.set_exposure_ev(index as f32 * 0.25);
            catalog
                .save(&photo.id, photo.revision, &spec, &Selection::default())
                .unwrap();
            photos.push(catalog.load(&photo.id).unwrap());
        }
        (dir, catalog, photos)
    }

    /// 최신·누락·대기·충돌·손상을 안정 ID 쓰기 계획으로 분류한다.
    #[test]
    fn inventory_classifies_all_rebuild_states() {
        let (_dir, mut catalog, mut photos) = fixture(5);
        for photo in &photos {
            assert_eq!(
                catalog.sync_xmp(&photo.id, photo.revision).unwrap().status,
                SyncStatus::Synced
            );
        }
        photos = photos
            .iter()
            .map(|photo| catalog.load(&photo.id).unwrap())
            .collect();
        fs::remove_file(photos[1].path.with_extension("xmp")).unwrap();
        let mut pending = photos[2].spec;
        pending.set_exposure_ev(2.0);
        catalog
            .save(
                &photos[2].id,
                photos[2].revision,
                &pending,
                &photos[2].selection,
            )
            .unwrap();
        let external =
            photo_catalog::xmp::merge(None, &EditSpec::neutral(), &Selection::default()).unwrap();
        fs::write(photos[3].path.with_extension("xmp"), external).unwrap();
        fs::write(photos[4].path.with_extension("xmp"), b"broken").unwrap();
        let review = inventory(catalog.xmp_rebuild_sources(None).unwrap(), &|| false).unwrap();
        let statuses = photos
            .iter()
            .map(|photo| {
                review
                    .rows
                    .iter()
                    .find(|row| row.source.photo.id == photo.id)
                    .unwrap()
                    .status
            })
            .collect::<Vec<_>>();
        assert_eq!(
            statuses,
            vec![
                RowStatus::Current,
                RowStatus::Missing,
                RowStatus::Pending,
                RowStatus::Conflict,
                RowStatus::Damaged,
            ]
        );
    }

    /// 누락 baseline의 비소유 원문을 복원하고 대기 파일은 백업한 뒤 revision을 유지한다.
    #[test]
    fn apply_rebuilds_missing_and_pending_without_changing_edits() {
        let (_dir, mut catalog, photos) = fixture(2);
        let foreign = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:Description rdf:about='' xmlns:dc='http://purl.org/dc/elements/1.1/' dc:rights='owner'/></rdf:RDF></x:xmpmeta>";
        fs::write(photos[0].path.with_extension("xmp"), foreign).unwrap();
        assert_eq!(
            catalog
                .sync_xmp(&photos[0].id, photos[0].revision)
                .unwrap()
                .status,
            SyncStatus::Conflict
        );
        let mut reconcile = crate::batch_xmp::inventory(
            catalog
                .xmp_review_sources(Some(std::slice::from_ref(&photos[0].id)))
                .unwrap(),
            &|| false,
        )
        .unwrap();
        reconcile.rows[0].choice = crate::batch_xmp::Choice::Catalog;
        crate::batch_xmp::apply(&mut catalog, reconcile, &|| false).unwrap();
        let first = catalog.load(&photos[0].id).unwrap();
        fs::remove_file(first.path.with_extension("xmp")).unwrap();
        assert_eq!(
            catalog
                .sync_xmp(&photos[1].id, photos[1].revision)
                .unwrap()
                .status,
            SyncStatus::Synced
        );
        let second = catalog.load(&photos[1].id).unwrap();
        let mut changed = second.spec;
        changed.set_exposure_ev(-1.25);
        catalog
            .save(&second.id, second.revision, &changed, &second.selection)
            .unwrap();
        let mut review = inventory(catalog.xmp_rebuild_sources(None).unwrap(), &|| false).unwrap();
        for row in &mut review.rows {
            if row.eligible() {
                row.included = true;
            }
        }
        let revisions = review
            .rows
            .iter()
            .map(|row| row.source.photo.revision)
            .collect::<Vec<_>>();
        let outcome = apply(&mut catalog, review, &|| false).unwrap();
        assert_eq!(outcome.photos.len(), 2);
        for (index, row) in outcome.review.rows.iter().enumerate() {
            assert_eq!(row.status, RowStatus::Rebuilt);
            assert_eq!(
                catalog.load(&row.source.photo.id).unwrap().revision,
                revisions[index]
            );
        }
        let restored = fs::read(first.path.with_extension("xmp")).unwrap();
        assert!(
            String::from_utf8(restored)
                .unwrap()
                .contains("dc:rights='owner'")
        );
        assert!(
            outcome
                .review
                .rows
                .iter()
                .find(|row| row.source.photo.id == second.id)
                .unwrap()
                .backup
                .is_some()
        );
    }

    /// 취소는 아직 시작하지 않은 선택을 파일·DB 변경 없이 부분 결과로 남긴다.
    #[test]
    fn cancellation_leaves_unstarted_rows_untouched() {
        let (_dir, mut catalog, _photos) = fixture(3);
        let mut review = inventory(catalog.xmp_rebuild_sources(None).unwrap(), &|| false).unwrap();
        review.select_eligible(true);
        let before = review
            .rows
            .iter()
            .map(|row| {
                (
                    row.source.photo.id.clone(),
                    fs::read(row.source.photo.path.with_extension("xmp")).ok(),
                )
            })
            .collect::<std::collections::HashMap<_, _>>();
        let calls = std::cell::Cell::new(0usize);
        let outcome = apply(&mut catalog, review, &|| {
            let next = calls.get() + 1;
            calls.set(next);
            next > 1
        })
        .unwrap();
        assert_eq!(outcome.review.rows[0].status, RowStatus::Rebuilt);
        assert!(
            outcome.review.rows[1..]
                .iter()
                .all(|row| row.status == RowStatus::Cancelled)
        );
        for row in &outcome.review.rows[1..] {
            assert_eq!(
                fs::read(row.source.photo.path.with_extension("xmp")).ok(),
                before[&row.source.photo.id]
            );
        }
    }

    /// 계획 뒤 한 파일만 바뀌면 다른 성공과 분리하고 실패 ID만 재계획 대상으로 남긴다.
    #[test]
    fn apply_reports_changed_file_as_partial_failure() {
        let (_dir, mut catalog, _photos) = fixture(2);
        let mut review = inventory(catalog.xmp_rebuild_sources(None).unwrap(), &|| false).unwrap();
        review.select_eligible(true);
        let changed_id = review.rows[1].source.photo.id.clone();
        fs::write(
            review.rows[1].source.photo.path.with_extension("xmp"),
            b"external writer",
        )
        .unwrap();
        let outcome = apply(&mut catalog, review, &|| false).unwrap();
        assert_eq!(outcome.review.rows[0].status, RowStatus::Rebuilt);
        assert_eq!(outcome.review.rows[1].status, RowStatus::Failed);
        assert_eq!(outcome.review.retry_ids(), vec![changed_id]);
        assert_eq!(
            fs::read(
                outcome.review.rows[1]
                    .source
                    .photo
                    .path
                    .with_extension("xmp")
            )
            .unwrap(),
            b"external writer"
        );
    }

    /// 심볼릭 링크·1MiB 초과 sidecar는 대상이나 전체 원문을 따라 읽지 않고 손상 제외한다.
    #[cfg(unix)]
    #[test]
    fn symlink_and_oversized_sidecars_are_excluded() {
        let (dir, catalog, photos) = fixture(2);
        let target = dir.path().join("external-target.xmp");
        fs::write(&target, b"external target").unwrap();
        std::os::unix::fs::symlink(&target, photos[0].path.with_extension("xmp")).unwrap();
        fs::write(
            photos[1].path.with_extension("xmp"),
            vec![b'x'; photo_catalog::xmp::MAX_BYTES + 1],
        )
        .unwrap();
        let review = inventory(catalog.xmp_rebuild_sources(None).unwrap(), &|| false).unwrap();
        assert!(
            review
                .rows
                .iter()
                .all(|row| row.status == RowStatus::Damaged && !row.included)
        );
        assert_eq!(fs::read(target).unwrap(), b"external target");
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

    /// 100행과 세 DPI에서 충돌 검토 행동이 스크롤 밖 고정 영역에 남는다.
    #[test]
    fn long_review_keeps_conflict_action_reachable_at_minimum_window() {
        let (_dir, catalog, _photos) = fixture(1);
        let source = catalog.xmp_rebuild_sources(None).unwrap().remove(0);
        for scale in [1.0, 1.5, 2.0] {
            let rows = (0..100)
                .map(|index| {
                    let mut source = source.clone();
                    source.photo.id = PhotoId::parse(&format!("{index:032x}")).unwrap();
                    source.photo.path = std::path::PathBuf::from(format!(
                        "D:/very/long/catalog/path/2026/IMG_{index:05}.DNG"
                    ));
                    excluded(&source, RowStatus::Conflict, "외부 XMP 변경".into())
                })
                .collect();
            let mut state = State::default();
            state.inventoried(Ok(Review { rows, page: None }));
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
                .find_map(|shape| shape_text_center(&shape.shape, "충돌 사진을 XMP 검토로 열기"))
                .expect("고정 충돌 검토 버튼");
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
            assert!(matches!(action, Action::XmpRebuildReviewConflicts(ids) if ids.len() == 100));
        }
    }

    /// 1만 사진의 제한 인벤토리와 누락 재구축 비용을 release에서 명시적으로 잰다.
    #[test]
    #[ignore = "로드맵 24 1만 XMP release 측정: 명시적으로 실행"]
    fn ten_thousand_rebuild_probe() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let seeded = std::time::Instant::now();
        for index in 0usize..10_000 {
            let folder = dir.path().join(format!("{:03}", index / 100));
            fs::create_dir_all(&folder).unwrap();
            let raw = folder.join(format!("IMG_{index:05}.DNG"));
            fs::write(&raw, index.to_le_bytes()).unwrap();
            catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        }
        let seed_seconds = seeded.elapsed().as_secs_f64();
        let started = std::time::Instant::now();
        let sources = catalog.xmp_rebuild_sources(None).unwrap();
        let source_seconds = started.elapsed().as_secs_f64();
        let started = std::time::Instant::now();
        let mut review = inventory(sources, &|| false).unwrap();
        let inventory_seconds = started.elapsed().as_secs_f64();
        review.select_eligible(true);
        let started = std::time::Instant::now();
        let outcome = apply(&mut catalog, review, &|| false).unwrap();
        let apply_seconds = started.elapsed().as_secs_f64();
        assert_eq!(outcome.photos.len(), 10_000);
        println!(
            "xmp_rebuild_10k seed_s={seed_seconds:.3} sources_s={source_seconds:.3} inventory_s={inventory_seconds:.3} apply_s={apply_seconds:.3} workers={READ_WORKERS}"
        );
    }

    /// 실제 RAW에서 재구축·재시작 뒤 XMP 소유 값과 GPU 픽셀이 같고 원본은 보존된다.
    #[cfg(feature = "libraw")]
    #[test]
    fn actual_raw_rebuild_restarts_with_equal_gpu_pixels() {
        use photo_gpu::{DevelopPipeline, GpuContext};
        use sha2::{Digest, Sha256};

        let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw/DJI_FC6310.DNG");
        assert!(corpus.is_file(), "실제 RAW 코퍼스 필요");
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("DJI_FC6310.DNG");
        fs::copy(&corpus, &raw).unwrap();
        let raw_hash = Sha256::digest(fs::read(&raw).unwrap());
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let mut expected = EditSpec::neutral();
        expected.set_exposure_ev(1.125);
        expected.set_wb(0.2, -0.1);
        expected.set_hsl_band(4, 0.1, 0.2, -0.15);
        catalog
            .save(
                &photo.id,
                photo.revision,
                &expected,
                &Selection {
                    rating: 4,
                    flag: 1,
                    label: "keeper".into(),
                },
            )
            .unwrap();
        let mut review = inventory(
            catalog
                .xmp_rebuild_sources(Some(std::slice::from_ref(&photo.id)))
                .unwrap(),
            &|| false,
        )
        .unwrap();
        review.rows[0].included = true;
        let original_revision = review.rows[0].source.photo.revision;
        apply(&mut catalog, review, &|| false).unwrap();
        drop(catalog);
        let restored = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
        assert_eq!(restored.revision, original_revision);
        assert_eq!(restored.spec, expected);
        let bytes = fs::read(raw.with_extension("xmp")).unwrap();
        let xmp = photo_catalog::xmp::parse(&bytes).unwrap();
        assert_eq!(xmp.spec, restored.spec);
        assert_eq!(xmp.selection, restored.selection);
        let gpu = GpuContext::for_tests().expect("GPU 필수");
        let pipeline = DevelopPipeline::new(&gpu);
        let expected_pixels = crate::render::preview(
            &gpu,
            &pipeline,
            &crate::decode(&raw).unwrap(),
            &expected,
            256,
        )
        .unwrap();
        let actual_pixels = crate::render::preview(
            &gpu,
            &pipeline,
            &crate::decode(&restored.path).unwrap(),
            &restored.spec,
            256,
        )
        .unwrap();
        assert_eq!(actual_pixels.rgba, expected_pixels.rgba);
        assert_eq!(Sha256::digest(fs::read(raw).unwrap()), raw_hash);
    }
    /// 진행 숫자와 준비 상태가 바뀌어도 최소 창의 취소 버튼은 같은 위치에서 클릭된다.
    #[test]
    fn progress_keeps_cancel_reachable_and_stable() {
        for ppp in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx).unwrap();
            ctx.set_pixels_per_point(ppp);
            let mut state = State::default();
            state.open(Vec::new());
            state.pending = true;
            let mut positions = Vec::new();
            for (index, completed) in [0, 1, 9_999, 10_000].into_iter().enumerate() {
                state.progress = Some(crate::library::XmpApplyProgress {
                    total: 10_000,
                    completed,
                    succeeded: completed,
                    preparing: index % 2 == 0,
                    ..Default::default()
                });
                for pass in 0..3 {
                    let output = ctx.run(
                        egui::RawInput {
                            time: Some((index * 3 + pass) as f64 * 0.25),
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(800., 600.),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            let _ = state.ui(ctx);
                        },
                    );
                    if pass == 2 {
                        let position = output
                            .shapes
                            .iter()
                            .find_map(|shape| shape_text_center(&shape.shape, "취소"))
                            .expect("취소 버튼 표시");
                        assert!(
                            position.x >= 0.
                                && position.x <= 800.
                                && position.y >= 0.
                                && position.y <= 600.
                        );
                        positions.push(position);
                    }
                }
            }
            assert!(positions.iter().all(|p| p.distance(positions[0]) < 1.));
            let pos = positions[0];
            let mut action = crate::Action::None;
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(4.),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 600.),
                    )),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: Default::default(),
                        },
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: Default::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ctx| action = state.ui(ctx),
            );
            assert!(matches!(action, crate::Action::XmpRebuildCancel));
        }
    }
    /// 다음 묶음은 명시 클릭으로만 요청하고 실패·취소는 현재 커서와 선택을 보존한다.
    #[test]
    fn next_batch_action_and_cancel_preserve_review_cursor() {
        let (_dir, catalog, photos) = fixture(100);
        let ids: Vec<_> = photos.iter().map(|p| p.id.clone()).collect();
        let mut review =
            inventory(catalog.xmp_rebuild_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        let cursor = review.rows.last().unwrap().source.photo.id.clone();
        review.page = Some(photo_catalog::XmpReviewPage {
            change_token: [0, 0],
            after: None,
            next: Some(cursor.clone()),
            total: 300,
            remaining: 200,
            limit: 100,
        });
        for scale in [1.0, 1.5, 2.0] {
            let mut state = State::default();
            state.open(Vec::new());
            state.inventoried(Ok(review.clone()));
            state.batch_size = 10;
            state.pending = true;
            state.inventoried(Err("취소 또는 예산 초과".into()));
            let Some(Screen::Review(retained)) = &state.screen else {
                panic!("기존 검토 보존");
            };
            assert_eq!(retained.page.as_ref().unwrap().next, Some(cursor.clone()));
            assert_eq!(retained.chosen_count(), review.chosen_count());
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |ctx| {
                        assert!(matches!(state.ui(ctx), Action::None));
                    },
                ));
            }
            let point = output
                .unwrap()
                .shapes
                .iter()
                .find_map(|shape| shape_text_center(&shape.shape, "다음 검토 묶음"))
                .expect("묶음 탐색 버튼");
            assert!(rect.contains(point), "화면 안 버튼 {point:?}");
            let mut action = Action::None;
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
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
            assert!(
                matches!(action, Action::XmpRebuildInventory(Scope::Batch { after: Some(id), limit: 10 }) if id == cursor)
            );
            state.pending = true;
            assert!(!state.clear_review());
        }
    }
    /// 처음부터 조사 버튼은 기존 선택을 즉시 비우지 않고 실패 뒤 안내와 커서를 보존한다.
    #[test]
    fn restart_action_preserves_selection_and_notice_until_success() {
        let (_dir, catalog, photos) = fixture(100);
        let ids: Vec<_> = photos.iter().map(|p| p.id.clone()).collect();
        let mut review =
            inventory(catalog.xmp_rebuild_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        let cursor = review.rows.last().unwrap().source.photo.id.clone();
        review.page = Some(photo_catalog::XmpReviewPage {
            change_token: [0, 0],
            after: None,
            next: Some(cursor.clone()),
            total: 300,
            remaining: 200,
            limit: 100,
        });
        for scale in [1.0, 1.5, 2.0] {
            let mut state = State::default();
            state.open(Vec::new());
            state.inventoried(Ok(review.clone()));
            state.batch_size = 10;
            state.finished(Ok(Outcome {
                review: review.clone(),
                photos: Vec::new(),
            }));
            let notice = state.range_notice.label();
            state.pending = true;
            state.inventoried(Err("취소 또는 예산 초과".into()));
            assert_eq!(state.range_notice.label(), notice);
            let Some(Screen::Review(retained)) = &state.screen else {
                panic!("기존 검토 보존");
            };
            assert_eq!(retained.page.as_ref().unwrap().next, Some(cursor.clone()));
            assert_eq!(retained.chosen_count(), review.chosen_count());
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |ctx| {
                        assert!(matches!(state.ui(ctx), Action::None));
                    },
                ));
            }
            let point = output
                .unwrap()
                .shapes
                .iter()
                .find_map(|shape| shape_text_center(&shape.shape, "처음부터 다시 조사"))
                .expect("묶음 탐색 버튼");
            assert!(rect.contains(point), "화면 안 버튼 {point:?}");
            let mut action = Action::None;
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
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
                Action::XmpRebuildInventory(Scope::Batch {
                    after: None,
                    limit: 10
                })
            ));
            state.pending = true;
            assert!(!state.clear_review());
            state.inventoried(Ok(review.clone()));
            assert_ne!(state.range_notice.label(), notice);
            assert!(state.clear_review());
        }
    }
    /// 범위 확인 버튼은 최소 창/배율에서 접근 가능하고 선택·커서·원문을 보존한다.
    #[test]
    fn scope_check_action_preserves_review_at_all_scales() {
        let (_dir, catalog, photos) = fixture(100);
        let ids: Vec<_> = photos.iter().map(|p| p.id.clone()).collect();
        let mut review =
            inventory(catalog.xmp_rebuild_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        let cursor = review.rows.last().unwrap().source.photo.id.clone();
        review.page = Some(photo_catalog::XmpReviewPage {
            change_token: [0, 0],
            after: None,
            next: Some(cursor.clone()),
            total: 300,
            remaining: 200,
            limit: 100,
        });
        for scale in [1.0, 1.5, 2.0] {
            let mut state = State::default();
            state.open(Vec::new());
            state.inventoried(Ok(review.clone()));
            state.batch_size = 10;
            state.finished(Ok(Outcome {
                review: review.clone(),
                photos: Vec::new(),
            }));
            let notice = state.range_notice.label();
            state.pending = true;
            state.inventoried(Err("취소 또는 예산 초과".into()));
            assert_eq!(state.range_notice.label(), notice);
            let Some(Screen::Review(retained)) = &state.screen else {
                panic!("기존 검토 보존");
            };
            assert_eq!(retained.page.as_ref().unwrap().next, Some(cursor.clone()));
            assert_eq!(retained.chosen_count(), review.chosen_count());
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx).unwrap();
            crate::theme::install(&ctx);
            ctx.set_pixels_per_point(scale);
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |ctx| {
                        assert!(matches!(state.ui(ctx), Action::None));
                    },
                ));
            }
            let output = output.unwrap();
            for label in ["다음 검토 묶음", "닫기"] {
                let point = output
                    .shapes
                    .iter()
                    .find_map(|shape| shape_text_center(&shape.shape, label))
                    .unwrap_or_else(|| panic!("후속 행동 누락: {label}"));
                assert!(
                    rect.shrink(4.0).contains(point),
                    "잘린 행동: {label} {point:?}"
                );
            }
            let point = output
                .shapes
                .iter()
                .find_map(|shape| shape_text_center(&shape.shape, "범위 상태 확인"))
                .expect("묶음 탐색 버튼");
            assert!(rect.contains(point), "화면 안 버튼 {point:?}");
            let mut action = Action::None;
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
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
            assert!(matches!(action, Action::XmpScopeCheck { rebuild: true }));
            let request = state.range_notice.begin_check().unwrap();
            state.hide();
            state.open(Vec::new());
            assert!(state.range_notice.report(false).contains("active=true"));
            state.range_notice.checked(request, Ok([99, 99]));
            let Some(Screen::Review(retained)) = &state.screen else {
                panic!("검토 보존")
            };
            assert_eq!(retained.chosen_count(), review.chosen_count());
            assert_eq!(retained.page.as_ref().unwrap().next, Some(cursor.clone()));
            assert_eq!(retained.rows.len(), review.rows.len());
            let late = state.range_notice.begin_check().unwrap();
            state.inventoried(Ok(review.clone()));
            let label = state.range_notice.label();
            state.range_notice.checked(late, Ok([99, 99]));
            assert_eq!(state.range_notice.label(), label);
            assert!(state.clear_review());
            state.range_notice.checked(late, Ok([99, 99]));
            assert!(state.range_notice.begin_check().is_none());
            assert!(
                state
                    .range_notice
                    .report(false)
                    .contains("requested=2 succeeded=1")
            );
            assert!(
                state
                    .range_notice
                    .report(false)
                    .contains("invalidated=1 discarded=2")
            );
            state.inventoried(Ok(review.clone()));
            let replaced = state.range_notice.begin_check().unwrap();
            state.reset();
            state
                .range_notice
                .checked(replaced, Err("private late error".into()));
            assert!(
                state
                    .range_notice
                    .report(false)
                    .contains("requested=3 succeeded=1")
            );
            assert!(
                state
                    .range_notice
                    .report(false)
                    .contains("invalidated=2 discarded=3")
            );
        }
    }
    /// 실제 검토 창의 키는 현재 행 선택만 바꾸며 진행 중에는 실행되지 않는다.
    #[test]
    fn keyboard_review_changes_choice_without_applying_files() {
        let (_dir, catalog, photos) = fixture(3);
        let ids: Vec<_> = photos.iter().map(|p| p.id.clone()).collect();
        let mut review =
            inventory(catalog.xmp_rebuild_sources(Some(&ids)).unwrap(), &|| false).unwrap();

        // 첫 행은 키 조작 전 명시적으로 선택해 전환 결과를 확인한다.
        review.rows[0].included = true;
        let mut state = State::default();
        state.open(Vec::new());
        state.inventoried(Ok(review));
        let ctx = egui::Context::default();
        for step in 0..5 {
            if step == 1 {
                state.view.focus_rows();
            }
            let events = if step == 4 {
                [true, false]
                    .into_iter()
                    .map(|pressed| egui::Event::Key {
                        key: egui::Key::Space,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    assert!(matches!(state.ui(ctx), Action::None));
                },
            );
        }
        let Some(Screen::Review(review)) = &state.screen else {
            panic!("review");
        };
        assert!(!review.rows[0].included);
        state.pending = true;
        let _ = ctx.run(Default::default(), |ctx| {
            assert!(matches!(state.ui(ctx), Action::None));
        });
    }
}
