//! 재연결 뒤 XMP sidecar를 제한 병렬 분류하고 사진별 선택으로 정합한다.
use crate::Action;
#[cfg(test)]
use photo_catalog::{Catalog, SyncStatus, XmpChoice, XmpResolution};
use photo_catalog::{Photo, PhotoId, XmpReviewSource};
#[cfg(test)]
use std::collections::HashMap;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const READ_WORKERS: usize = 4;

/// 전체 충돌 사진과 현재 페이지 체크 사진 중 검토 범위를 고른다.
#[derive(Clone, Debug)]
pub enum Scope {
    Batch {
        after: Option<PhotoId>,
        limit: usize,
    },
    Selected(Vec<PhotoId>),
}

/// 저장 전 한 사진에 명시하는 정합 선택이다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    Catalog,
    External,
    #[default]
    Skip,
}

/// sidecar 읽기·비교·반영의 사진별 상태다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStatus {
    Missing,
    Identical,
    Different,
    Damaged,
    Applied,
    Failed,
    Cancelled,
}

impl RowStatus {
    /// 긴 목록과 진단 집계에 사용하는 경로 없는 상태 이름이다.
    fn label(self) -> &'static str {
        match self {
            Self::Missing => "XMP 없음",
            Self::Identical => "소유 값 동일",
            Self::Different => "외부 변경",
            Self::Damaged => "손상/제한",
            Self::Applied => "반영 완료",
            Self::Failed => "반영 실패",
            Self::Cancelled => "취소",
        }
    }
}

/// 검토 원문과 앱 소유 값 차이를 안정 ID에 결합한 한 행이다.
#[derive(Clone, Debug)]
pub struct Row {
    pub source: XmpReviewSource,
    pub bytes: Option<photo_catalog::XmpBytes>,
    pub external: Option<photo_catalog::xmp::State>,
    pub status: RowStatus,
    pub differences: Vec<&'static str>,
    pub choice: Choice,
    pub detail: String,
    pub backup: Option<std::path::PathBuf>,
}

impl Row {
    /// 다시 적용할 수 없는 행은 ID·결과를 남기고 원문 참조를 해제한다.
    pub(crate) fn release_unused(&mut self) {
        if !self.can_catalog() && !self.can_external() {
            self.bytes = None;
            self.external = None;
        }
    }

    /// 현재 파일 상태에서 카탈로그 유지 선택을 제공해도 되는지 반환한다.
    pub(crate) fn can_catalog(&self) -> bool {
        !matches!(
            self.status,
            RowStatus::Damaged | RowStatus::Applied | RowStatus::Failed | RowStatus::Cancelled
        )
    }

    /// 현재 파일 상태에서 외부 가져오기 선택을 제공해도 되는지 반환한다.
    pub(crate) fn can_external(&self) -> bool {
        self.external.is_some()
            && !matches!(
                self.status,
                RowStatus::Applied | RowStatus::Failed | RowStatus::Cancelled
            )
    }
}

/// 한 번의 제한 읽기로 만든 사진별 검토와 경로 없는 집계다.
#[derive(Clone, Debug)]
pub struct Review {
    pub page: Option<photo_catalog::XmpReviewPage>,
    pub rows: Vec<Row>,
}

impl Review {
    /// 명시적으로 반영할 수 있는 사진 수를 반환한다.
    pub fn chosen_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| {
                (row.choice == Choice::Catalog && row.can_catalog())
                    || (row.choice == Choice::External && row.can_external())
            })
            .count()
    }

    /// 적용 실패·손상 사진만 최신 DB와 원문으로 다시 읽을 ID를 반환한다.
    pub fn retry_ids(&self) -> Vec<PhotoId> {
        self.rows
            .iter()
            .filter(|row| {
                matches!(
                    row.status,
                    RowStatus::Damaged | RowStatus::Failed | RowStatus::Cancelled
                )
            })
            .map(|row| row.source.photo.id.clone())
            .collect()
    }

    /// 경로와 수치를 제외한 상태별 개수를 안정된 문자열로 만든다.
    pub fn summary(&self) -> String {
        let order = [
            RowStatus::Missing,
            RowStatus::Identical,
            RowStatus::Different,
            RowStatus::Damaged,
            RowStatus::Applied,
            RowStatus::Failed,
            RowStatus::Cancelled,
        ];
        order
            .into_iter()
            .filter_map(|status| {
                let count = self.rows.iter().filter(|row| row.status == status).count();
                (count > 0).then(|| format!("{} {count}", status.label()))
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// 선택된 유효 행만 카탈로그 원자 반영 입력으로 복사한다.
    #[cfg(test)]
    fn resolutions(&self) -> Vec<XmpResolution> {
        self.rows
            .iter()
            .filter_map(|row| {
                let choice = match row.choice {
                    Choice::Catalog if row.can_catalog() => XmpChoice::Catalog,
                    Choice::External if row.can_external() => XmpChoice::External,
                    _ => return None,
                };
                Some(XmpResolution {
                    source: row.source.clone(),
                    reviewed: row.bytes.clone(),
                    choice,
                })
            })
            .collect()
    }
}

/// DB 선택과 후속 XMP 파일 결과를 함께 돌려주는 실행 중 결과다.
pub struct Outcome {
    pub review: Review,
    pub photos: Vec<Photo>,
}

/// 최대 네 작업자가 sidecar를 읽어 없음·동일·변경·손상을 안정 ID로 분류한다.
pub fn inventory(
    sources: Vec<XmpReviewSource>,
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
    sources: Vec<XmpReviewSource>,
    cancelled: &(impl Fn() -> bool + Sync),
    limit: usize,
) -> Result<Review, String> {
    use photo_catalog::review_budget::{ByteBudget, LIMIT_MESSAGE, check_rows};
    check_rows(sources.len())?;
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
                        .reserve(row.bytes.as_ref().map_or(0, |bytes| bytes.len()))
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
        return Err("XMP sidecar 읽기를 취소했습니다.".into());
    }
    if exceeded.load(Ordering::Relaxed) {
        return Err(LIMIT_MESSAGE.into());
    }
    let mut rows = rows.into_inner().expect("XMP result mutex");
    rows.sort_by(|left, right| {
        left.source
            .photo
            .id
            .as_str()
            .cmp(right.source.photo.id.as_str())
    });
    Ok(Review { rows, page: None })
}

/// 한 sidecar를 제한 읽기·파싱하고 앱 소유 그룹별 정확한 차이를 계산한다.
fn inspect(source: &XmpReviewSource) -> Row {
    let path = source.photo.path.with_extension("xmp");
    match photo_catalog::read_sidecar(&path) {
        Ok(None) => Row {
            source: source.clone(),
            bytes: None,
            external: None,
            status: RowStatus::Missing,
            differences: vec!["외부 XMP 없음"],
            choice: Choice::Skip,
            detail: "카탈로그 유지를 선택하면 새 sidecar를 만듭니다.".into(),
            backup: None,
        },
        Ok(Some(bytes)) => match photo_catalog::xmp::parse(&bytes) {
            Ok(external) => {
                let differences = differences(&source.photo, &external);
                let status = if differences.is_empty() {
                    RowStatus::Identical
                } else {
                    RowStatus::Different
                };
                Row {
                    source: source.clone(),
                    bytes: Some(bytes.into()),
                    external: Some(external),
                    status,
                    differences,
                    choice: Choice::Skip,
                    detail: if status == RowStatus::Identical {
                        "앱 소유 값은 같고 비소유 원문은 비교 승패에 사용하지 않습니다.".into()
                    } else {
                        "표시한 소유 그룹 중 사진 전체 한쪽을 선택하세요.".into()
                    },
                    backup: None,
                }
            }
            Err(error) => Row {
                source: source.clone(),
                bytes: Some(bytes.into()),
                external: None,
                status: RowStatus::Damaged,
                differences: Vec::new(),
                choice: Choice::Skip,
                detail: error,
                backup: None,
            },
        },
        Err(error) => Row {
            source: source.clone(),
            bytes: None,
            external: None,
            status: RowStatus::Damaged,
            differences: Vec::new(),
            choice: Choice::Skip,
            detail: error,
            backup: None,
        },
    }
}

/// 카탈로그와 외부 XMP의 앱 소유 값을 의미 그룹 단위로 정확히 비교한다.
fn differences(photo: &Photo, external: &photo_catalog::xmp::State) -> Vec<&'static str> {
    let mut groups = Vec::new();
    let catalog_adjustments = photo.spec.adjustments();
    let external_adjustments = external.spec.adjustments();
    if catalog_adjustments[..2] != external_adjustments[..2] {
        groups.push("화이트 밸런스");
    }
    if photo.spec.exposure_ev() != external.spec.exposure_ev()
        || photo.spec.contrast() != external.spec.contrast()
        || photo.spec.shadows() != external.spec.shadows()
        || photo.spec.highlights() != external.spec.highlights()
        || photo.spec.highlight_headroom() != external.spec.highlight_headroom()
        || photo.spec.black_point() != external.spec.black_point()
        || photo.spec.white_point() != external.spec.white_point()
    {
        groups.push("노출·톤");
    }
    if photo.spec.hsl() != external.spec.hsl() {
        groups.push("HSL");
    }
    if photo.spec.denoise() != external.spec.denoise() {
        groups.push("노이즈 감소");
    }
    if photo.spec.sharpen() != external.spec.sharpen() {
        groups.push("선명화");
    }
    if photo.spec.lens() != external.spec.lens() {
        groups.push("수동 렌즈");
    }
    if photo.spec.camera_look() != external.spec.camera_look() {
        groups.push("카메라 곡선");
    }
    if catalog_adjustments[2..] != external_adjustments[2..] {
        groups.push("구도");
    }
    if photo.selection != external.selection {
        groups.push("선별");
    }
    groups
}

/// 기존 동기 호출의 묶음 원자 계약을 유지한다. 제품 UI는 사진별 작업자를 사용한다.
#[cfg(test)]
pub fn apply(
    catalog: &mut Catalog,
    mut review: Review,
    cancelled: &impl Fn() -> bool,
) -> Result<Outcome, String> {
    let resolutions = review.resolutions();
    let selected = resolutions
        .iter()
        .map(|resolution| (resolution.source.photo.id.clone(), resolution.choice))
        .collect::<HashMap<_, _>>();
    let updated = catalog
        .resolve_xmp_batch(&resolutions, cancelled)
        .map_err(|error| error.to_string())?;
    let mut photos = Vec::with_capacity(updated.len());
    for photo in updated {
        let choice = selected[&photo.id];
        let row = review
            .rows
            .iter_mut()
            .find(|row| row.source.photo.id == photo.id)
            .expect("selected XMP row");
        if choice == XmpChoice::External {
            row.status = RowStatus::Applied;
            row.detail =
                "외부 소유 값을 카탈로그 정본으로 반영했고 XMP 원문은 바꾸지 않았습니다.".into();
        } else if cancelled() {
            row.status = RowStatus::Failed;
            row.detail =
                "DB 선택 뒤 XMP 쓰기를 취소했습니다. 최신 기준으로 다시 검토하세요.".into();
        } else {
            match catalog.sync_xmp(&photo.id, photo.revision) {
                Ok(report) if report.status == SyncStatus::Synced => {
                    row.status = RowStatus::Applied;
                    row.detail = "카탈로그 정본을 XMP에 반영했습니다.".into();
                    row.backup = report.backup;
                }
                Ok(report) => {
                    row.status = RowStatus::Failed;
                    row.detail = report.message.unwrap_or_else(|| "XMP 동기화 실패".into());
                }
                Err(error) => {
                    row.status = RowStatus::Failed;
                    row.detail = error.to_string();
                }
            }
        }
        photos.push(catalog.load(&photo.id).map_err(|error| error.to_string())?);
    }
    Ok(Outcome { review, photos })
}

enum Screen {
    Scope,
    Review(Review),
}

/// 범위·사진별 선택·부분 결과를 앱 실행 중에만 유지하는 비모달 상태다.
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
            0,
            review
                .rows
                .iter()
                .map(|row| row.bytes.as_ref().map_or(0, |bytes| bytes.len()))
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

    /// worker의 제한 읽기 결과를 사진별 검토 화면에 반영한다.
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

    /// DB와 파일 반영 결과를 유지하고 갱신된 사진을 호출자에게 돌려준다.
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

    /// 최소 창에서 긴 차이 목록은 스크롤하고 적용·재검토·닫기 행동은 아래에 고정한다.
    pub fn ui(&mut self, ctx: &egui::Context) -> Action {
        crate::workspace_keyboard::surface(
            ctx,
            "xmp-review",
            !self.hidden && (self.screen.is_some() || self.pending || self.error.is_some()),
        );
        if self.hidden || (self.screen.is_none() && !self.pending && self.error.is_none()) {
            return Action::None;
        }
        let mut action = Action::None;
        let rect = ctx.content_rect();
        crate::theme::dialog("XMP sidecar 일괄 검토", crate::theme::DIALOG_M)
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
                        action = Action::XmpScopeCheck { rebuild: false };
                    }
                }
                let mut visible = Vec::new();
                if !self.pending && let Some(Screen::Review(review)) = &self.screen {
                    self.view.controls(ui);
                    let indices = self.view.matching(review.rows.iter().enumerate().map(|(index, row)| (
                        index, row.source.photo.path.as_path(), matches!(row.status, RowStatus::Damaged | RowStatus::Failed | RowStatus::Cancelled | RowStatus::Different), row.choice != Choice::Skip
                    )));
                    visible = self.view.page(ui, &indices, false).to_vec();
                }
                if !self.pending && let Some((index, key)) = self.view.take_command()
                    && let Some(Screen::Review(review)) = &mut self.screen
                    && let Some(row) = review.rows.get_mut(index) {
                    match key {
                        egui::Key::C if row.can_catalog() => row.choice = Choice::Catalog,
                        egui::Key::E if row.can_external() => row.choice = Choice::External,
                        egui::Key::S => row.choice = Choice::Skip,
                        _ => {}
                    }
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
                            ui.label("XMP 원문과 카탈로그 정본을 작업 스레드에서 확인하고 있습니다…");
                            ui.weak("사진별로 적용합니다. 취소해도 완료한 사진은 유지하며 DB 선택 뒤 미공개 XMP는 재시작에서 복구합니다.");
                            return;
                        }
                        match &mut self.screen {
                            Some(Screen::Scope) => {
                                crate::theme::section(ui, "검토 범위", "");
                                ui.weak("묶음별 원문 한도 32 MiB · 초과하면 묶음 크기를 줄여 다시 읽으세요.");
                                ui.radio_value(&mut self.selected_only, false, "전체 XMP 충돌 사진");
                                ui.add_enabled_ui(!self.selected.is_empty(), |ui| {
                                    ui.radio_value(
                                        &mut self.selected_only,
                                        true,
                                        format!("선택한 사진 {}장", self.selected.len()),
                                    );
                                });
                                ui.label("원문을 자동 병합하지 않고 사진마다 카탈로그 유지·외부 가져오기·건너뛰기를 선택합니다.");
                            }
                            Some(Screen::Review(review)) => {
                                crate::theme::section(ui, "사진별 XMP 선택", "");
                                ui.weak("사진별로 적용하며 실패/취소해도 이미 완료한 사진은 유지됩니다.");
                                ui.label(&self.cached_summary);
                                ui.weak("비소유 속성은 승패 비교에서 제외하고, 카탈로그 유지 시 기존 원문 범위를 보존합니다.");
                                ui.separator();
                                for index in &visible {
                                    let row = &mut review.rows[*index];
                                    self.view.row(ui, *index, format!(
                                        "{} · {} · revision {}",
                                        row.status.label(),
                                        row.source.photo.path.display(),
                                        row.source.photo.revision
                                    ));
                                    if !row.differences.is_empty() {
                                        ui.weak(format!("차이: {}", row.differences.join(" · ")));
                                    }
                                    ui.weak(&row.detail);
                                    if let Some(backup) = &row.backup {
                                        ui.weak(format!("이전 XMP 백업: {}", backup.display()));
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_enabled_ui(row.can_catalog(), |ui| {
                                            ui.radio_value(
                                                &mut row.choice,
                                                Choice::Catalog,
                                                "카탈로그 유지",
                                            );
                                        });
                                        ui.add_enabled_ui(row.can_external(), |ui| {
                                            ui.radio_value(
                                                &mut row.choice,
                                                Choice::External,
                                                "외부 가져오기",
                                            );
                                        });
                                        ui.radio_value(&mut row.choice, Choice::Skip, "건너뛰기");
                                    });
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
                            action = Action::BatchXmpCancel;
                        }
                    } else {
                        match &self.screen {
                            Some(Screen::Scope) => {
                                if ui.button("sidecar 인벤토리 읽기").clicked() {
                                    action = Action::BatchXmpInventory(if self.selected_only {
                                        Scope::Selected(self.selected.clone())
                                    } else {
                                        Scope::Batch { after: None, limit: self.batch_size }
                                    });
                                }
                            }
                            Some(Screen::Review(review)) => {
                                if let Some(page) = &review.page {
                                    if ui.add_enabled(page.next.is_some(), egui::Button::new("다음 검토 묶음")).on_hover_text("현재 묶음의 미적용 선택을 넘기고 다음 범위를 읽습니다. 실패·취소 시 현재 검토를 유지합니다.").clicked() {
                                        action = Action::BatchXmpInventory(Scope::Batch { after: page.next.clone(), limit: self.batch_size });
                                    }
                                    if ui.button("처음부터 다시 조사").on_hover_text("성공하면 현재 미적용 선택을 새 첫 묶음으로 교체합니다. 실패·취소는 기존 검토와 안내를 유지합니다.").clicked() {
                                        action = Action::BatchXmpInventory(Scope::Batch { after: None, limit: self.batch_size });
                                    }
                                    if ui.button("현재 묶음 다시 읽기").on_hover_text("성공하면 현재 선택을 새 결과로 교체합니다. 커서 앞 범위는 조사하지 않습니다.").clicked() {
                                        action = Action::BatchXmpInventory(Scope::Batch { after: page.after.clone(), limit: self.batch_size });
                                    }
                                }
                                if review.page.is_none() && ui.button("전체 최신 재검토").clicked() {
                                    action = Action::BatchXmpInventory(Scope::Selected(review.rows.iter().map(|row| row.source.photo.id.clone()).collect()));
                                }
                                if ui.button("새 범위 · 검토 비우기").on_hover_text("현재 검토와 선택을 비웁니다. 저장된 편집과 XMP 파일은 바꾸지 않습니다.").clicked() {
                                    self.clear_review();
                                    return;
                                }
                                if crate::theme::primary(ui,
                                        &format!("선택한 {}장 반영", review.chosen_count()),
                                        review.chosen_count() > 0)
                                    .clicked()
                                {
                                    action = Action::BatchXmpApply(review.clone());
                                }
                                let retry = review.retry_ids();
                                if !retry.is_empty()
                                    && ui.button("실패·취소만 최신 기준 재검토").clicked()
                                {
                                    action = Action::BatchXmpInventory(Scope::Selected(retry));
                                }
                            }
                            None => {}
                        }
                    }
                    let close = crate::theme::button(ui, "닫기").on_hover_text("작업과 결과를 보존하고 창만 숨깁니다.");
                    crate::workspace_keyboard::entry(&close, "xmp-review");
                    if close.clicked() {
                        action = Action::BatchXmpClose;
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
                inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false).unwrap();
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
            inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        let bytes: photo_catalog::XmpBytes =
            photo_catalog::xmp::merge(None, &photos[0].spec, &photos[0].selection)
                .unwrap()
                .into();
        let weak = std::sync::Arc::downgrade(&bytes);
        let size = bytes.len();
        review.rows[0].bytes = Some(bytes);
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
            inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        let bytes: photo_catalog::XmpBytes = vec![1, 2, 3].into();
        let weak = std::sync::Arc::downgrade(&bytes);
        review.rows[0].bytes = Some(bytes);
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
            inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        let mut state = State::default();
        state.inventoried(Ok(review.clone()));
        assert_eq!(state.summary(), Some(review.summary()));
        review.rows[0].status = RowStatus::Applied;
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
        let mut sources = catalog.xmp_review_sources(Some(&ids)).unwrap();
        let bytes = photo_catalog::xmp::merge(None, &photos[0].spec, &photos[0].selection).unwrap();
        fs::write(photos[0].path.with_extension("xmp"), &bytes).unwrap();
        sources[0].photo.online = true;
        let review = inventory(sources, &|| false).unwrap();
        let mut copy = review.clone();
        assert!(std::sync::Arc::ptr_eq(
            review.rows[0].bytes.as_ref().unwrap(),
            copy.rows[0].bytes.as_ref().unwrap()
        ));
        copy.rows[0].choice = Choice::External;
        assert_eq!(review.rows[0].choice, Choice::Skip);
    }

    /// 실제 파일 누적 바이트의 정확한 경계와 초과 거절, 원본 보존을 확인한다.
    #[test]
    fn review_budget_counts_all_file_bytes() {
        let (_dir, catalog, photos) = fixture(3);
        let ids = photos.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        let mut sources = catalog.xmp_review_sources(Some(&ids)).unwrap();
        let mut total = 0;
        for source in &mut sources {
            let bytes =
                photo_catalog::xmp::merge(None, &source.photo.spec, &source.photo.selection)
                    .unwrap();
            total += bytes.len();
            fs::write(source.photo.path.with_extension("xmp"), &bytes).unwrap();
        }
        let review = inventory_with_budget(sources.clone(), &|| false, total).unwrap();
        assert_eq!(
            review
                .rows
                .iter()
                .map(|r| r.bytes.as_ref().map_or(0, |b| b.len()))
                .sum::<usize>(),
            total
        );
        assert!(
            inventory_with_budget(sources, &|| false, total - 1)
                .unwrap_err()
                .contains("32 MiB")
        );
        assert_eq!(fs::read(&photos[0].path).unwrap(), b"raw 0");
    }

    /// 행 상한 거절은 기존 검토·선택을 보존하고 빈/취소 입력을 부분 성공으로 만들지 않는다.
    #[test]
    fn review_budget_rejection_keeps_previous_review() {
        let (_dir, catalog, photos) = fixture(1);
        let ids = vec![photos[0].id.clone()];
        let sources = catalog.xmp_review_sources(Some(&ids)).unwrap();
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

    /// 실제 파일을 가진 사진을 등록하고 선택적 카탈로그 보정을 저장한다.
    fn fixture(count: usize) -> (tempfile::TempDir, Catalog, Vec<Photo>) {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let mut photos = Vec::new();
        for index in 0..count {
            let raw = dir.path().join(format!("사진-{index}.DNG"));
            fs::write(&raw, format!("raw {index}")).unwrap();
            let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
            let mut spec = EditSpec::neutral();
            spec.set_exposure_ev(index as f32 * 0.25);
            catalog
                .save(
                    &photo.id,
                    photo.revision,
                    &spec,
                    &Selection {
                        rating: (index % 6) as u8,
                        ..Default::default()
                    },
                )
                .unwrap();
            photos.push(catalog.load(&photo.id).unwrap());
        }
        (dir, catalog, photos)
    }

    /// 없음·동일·각 소유 그룹 차이·손상을 정확히 분류한다.
    #[test]
    fn inventory_classifies_owned_differences_and_damage() {
        let (_dir, catalog, photos) = fixture(4);
        let same = photo_catalog::xmp::merge(None, &photos[1].spec, &photos[1].selection).unwrap();
        fs::write(photos[1].path.with_extension("xmp"), same).unwrap();
        let mut different = photos[2].spec;
        different.set_wb(0.5, -0.5);
        different.set_exposure_ev(-2.0);
        different.set_hsl_band(0, 0.1, 0.2, 0.3);
        different.set_adjustments([0.5, -0.5, 0.1, 0.2, 0.9, 0.8, 2.0]);
        let bytes = photo_catalog::xmp::merge(
            None,
            &different,
            &Selection {
                rating: 5,
                ..Default::default()
            },
        )
        .unwrap();
        fs::write(photos[2].path.with_extension("xmp"), bytes).unwrap();
        fs::write(photos[3].path.with_extension("xmp"), b"broken").unwrap();
        let review = inventory(
            catalog
                .xmp_review_sources(Some(
                    &photos
                        .iter()
                        .map(|photo| photo.id.clone())
                        .collect::<Vec<_>>(),
                ))
                .unwrap(),
            &|| false,
        )
        .unwrap();
        let row = |index: usize| {
            review
                .rows
                .iter()
                .find(|row| row.source.photo.id == photos[index].id)
                .unwrap()
        };
        assert_eq!(row(0).status, RowStatus::Missing);
        assert_eq!(row(1).status, RowStatus::Identical);
        assert_eq!(row(2).status, RowStatus::Different);
        assert!(row(2).differences.contains(&"화이트 밸런스"));
        assert!(row(2).differences.contains(&"노출·톤"));
        assert!(row(2).differences.contains(&"HSL"));
        assert!(row(2).differences.contains(&"구도"));
        assert!(row(2).differences.contains(&"선별"));
        assert_eq!(row(3).status, RowStatus::Damaged);
    }

    /// 사진별 혼합 선택은 DB를 먼저 반영하고 카탈로그 유지 파일만 쓴다.
    #[test]
    fn mixed_choices_apply_and_preserve_unselected_rows() {
        let (_dir, mut catalog, photos) = fixture(3);
        let mut external = EditSpec::neutral();
        external.set_exposure_ev(-1.0);
        let bytes = photo_catalog::xmp::merge(None, &external, &Selection::default()).unwrap();
        fs::write(photos[1].path.with_extension("xmp"), &bytes).unwrap();
        let mut review = inventory(
            catalog
                .xmp_review_sources(Some(
                    &photos
                        .iter()
                        .map(|photo| photo.id.clone())
                        .collect::<Vec<_>>(),
                ))
                .unwrap(),
            &|| false,
        )
        .unwrap();
        review
            .rows
            .iter_mut()
            .find(|row| row.source.photo.id == photos[0].id)
            .unwrap()
            .choice = Choice::Catalog;
        review
            .rows
            .iter_mut()
            .find(|row| row.source.photo.id == photos[1].id)
            .unwrap()
            .choice = Choice::External;
        let outcome = apply(&mut catalog, review, &|| false).unwrap();
        assert_eq!(outcome.photos.len(), 2);
        assert_eq!(
            outcome
                .review
                .rows
                .iter()
                .find(|row| row.source.photo.id == photos[0].id)
                .unwrap()
                .status,
            RowStatus::Applied
        );
        assert_eq!(
            outcome
                .review
                .rows
                .iter()
                .find(|row| row.source.photo.id == photos[1].id)
                .unwrap()
                .status,
            RowStatus::Applied
        );
        assert_eq!(
            outcome
                .review
                .rows
                .iter()
                .find(|row| row.source.photo.id == photos[2].id)
                .unwrap()
                .choice,
            Choice::Skip
        );
        assert_eq!(catalog.load(&photos[1].id).unwrap().spec, external);
        assert_eq!(
            catalog.load(&photos[2].id).unwrap().revision,
            photos[2].revision
        );
        assert!(photos[0].path.with_extension("xmp").exists());
        assert_eq!(
            fs::read(photos[1].path.with_extension("xmp")).unwrap(),
            bytes
        );
    }

    /// 취소는 sidecar 읽기와 DB 선택 전에 결과를 만들지 않는다.
    #[test]
    fn cancellation_preserves_catalog_and_files() {
        let (_dir, mut catalog, photos) = fixture(2);
        assert!(
            inventory(
                catalog
                    .xmp_review_sources(Some(
                        &photos
                            .iter()
                            .map(|photo| photo.id.clone())
                            .collect::<Vec<_>>(),
                    ))
                    .unwrap(),
                &|| true,
            )
            .is_err()
        );
        let mut review = inventory(
            catalog
                .xmp_review_sources(Some(
                    &photos
                        .iter()
                        .map(|photo| photo.id.clone())
                        .collect::<Vec<_>>(),
                ))
                .unwrap(),
            &|| false,
        )
        .unwrap();
        review
            .rows
            .iter_mut()
            .find(|row| row.source.photo.id == photos[0].id)
            .unwrap()
            .choice = Choice::Catalog;
        assert!(apply(&mut catalog, review, &|| true).is_err());
        assert_eq!(
            catalog.load(&photos[0].id).unwrap().revision,
            photos[0].revision
        );
        assert!(!photos[0].path.with_extension("xmp").exists());
    }

    /// 카탈로그 유지 성공은 비소유 원문을 보존하고 이전 전체 바이트 백업을 남긴다.
    #[test]
    fn catalog_choice_preserves_unowned_xmp_and_records_backup() {
        let (_dir, mut catalog, photos) = fixture(1);
        let external = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:Description rdf:about='' xmlns:dc='http://purl.org/dc/elements/1.1/' xmlns:crs='http://ns.adobe.com/camera-raw-settings/1.0/' dc:rights='owner' crs:Exposure2012='-2'/></rdf:RDF></x:xmpmeta>";
        fs::write(photos[0].path.with_extension("xmp"), external).unwrap();
        let mut review = inventory(
            catalog
                .xmp_review_sources(Some(std::slice::from_ref(&photos[0].id)))
                .unwrap(),
            &|| false,
        )
        .unwrap();
        review.rows[0].choice = Choice::Catalog;
        let outcome = apply(&mut catalog, review, &|| false).unwrap();
        let row = &outcome.review.rows[0];
        assert_eq!(row.status, RowStatus::Applied);
        let backup = row.backup.as_ref().expect("기존 XMP 백업");
        assert_eq!(fs::read(backup).unwrap(), external);
        let merged = fs::read(photos[0].path.with_extension("xmp")).unwrap();
        assert!(
            std::str::from_utf8(&merged)
                .unwrap()
                .contains("dc:rights='owner'")
        );
        assert_eq!(
            photo_catalog::xmp::parse(&merged).unwrap().spec,
            photos[0].spec
        );
    }

    /// DB 선택 성공 뒤 한 XMP 쓰기 실패는 다른 성공과 분리되고 실패만 재검토할 수 있다.
    #[test]
    fn file_write_failure_is_partial_after_atomic_database_choice() {
        let (_dir, mut catalog, photos) = fixture(2);
        for photo in &photos {
            let external =
                photo_catalog::xmp::merge(None, &EditSpec::neutral(), &Selection::default())
                    .unwrap();
            fs::write(photo.path.with_extension("xmp"), external).unwrap();
        }
        let mut review = inventory(
            catalog
                .xmp_review_sources(Some(
                    &photos
                        .iter()
                        .map(|photo| photo.id.clone())
                        .collect::<Vec<_>>(),
                ))
                .unwrap(),
            &|| false,
        )
        .unwrap();
        for row in &mut review.rows {
            row.choice = Choice::Catalog;
        }
        let readonly = photos[1].path.with_extension("xmp");
        let mut permissions = fs::metadata(&readonly).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&readonly, permissions).unwrap();
        let outcome = apply(&mut catalog, review, &|| false).unwrap();
        let first = outcome
            .review
            .rows
            .iter()
            .find(|row| row.source.photo.id == photos[0].id)
            .unwrap();
        let second = outcome
            .review
            .rows
            .iter()
            .find(|row| row.source.photo.id == photos[1].id)
            .unwrap();
        assert_eq!(first.status, RowStatus::Applied);
        assert_eq!(second.status, RowStatus::Failed);
        assert_eq!(outcome.review.retry_ids(), vec![photos[1].id.clone()]);
        assert_eq!(catalog.load(&photos[0].id).unwrap().sync_state, "synced");
        assert_eq!(catalog.load(&photos[1].id).unwrap().sync_state, "failed");
        assert!(catalog.load(&photos[0].id).unwrap().revision > photos[0].revision);
        assert!(catalog.load(&photos[1].id).unwrap().revision > photos[1].revision);
    }

    /// 심볼릭 링크와 1MiB 초과 문서는 원문을 따라가거나 전부 읽지 않고 제한 상태로 남긴다.
    #[cfg(unix)]
    #[test]
    fn symlink_and_oversized_sidecars_are_restricted() {
        let (_dir, catalog, photos) = fixture(2);
        let target = photos[0].path.with_file_name("external-target.xmp");
        fs::write(&target, b"external target").unwrap();
        std::os::unix::fs::symlink(&target, photos[0].path.with_extension("xmp")).unwrap();
        fs::write(
            photos[1].path.with_extension("xmp"),
            vec![b'x'; photo_catalog::xmp::MAX_BYTES + 1],
        )
        .unwrap();
        let review = inventory(
            catalog
                .xmp_review_sources(Some(
                    &photos
                        .iter()
                        .map(|photo| photo.id.clone())
                        .collect::<Vec<_>>(),
                ))
                .unwrap(),
            &|| false,
        )
        .unwrap();
        assert!(
            review
                .rows
                .iter()
                .all(|row| row.status == RowStatus::Damaged && row.choice == Choice::Skip)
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

    /// 실제 egui 클릭으로 다음 페이지와 창 밖 배경 입력을 확인하고 숨겨진 선택을 보존한다.
    #[test]
    fn nonmodal_paged_review_accepts_background_pointer_and_keeps_choices() {
        let (_dir, catalog, photos) = fixture(1);
        let template = inspect(
            &catalog
                .xmp_review_sources(Some(&[photos[0].id.clone()]))
                .unwrap()[0],
        );
        let rows = (0..205)
            .map(|index| {
                let mut row = template.clone();
                row.source.photo.path = std::path::PathBuf::from(format!("D:/IMG_{index:05}.DNG"));
                row.choice = Choice::Catalog;
                row
            })
            .collect();
        let mut state = State::default();
        state.inventoried(Ok(Review { rows, page: None }));
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., 900.));
        let mut background_clicked = false;
        let mut render = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        background_clicked |= ui
                            .put(
                                egui::Rect::from_min_size(
                                    egui::pos2(1000., 800.),
                                    egui::vec2(160., 40.),
                                ),
                                egui::Button::new("배경 사진 편집"),
                            )
                            .clicked();
                    });
                    state.ui(ctx);
                },
            )
        };
        let mut output = render(Vec::new());
        for _ in 0..2 {
            output = render(Vec::new());
        }
        let next = output
            .shapes
            .iter()
            .find_map(|s| shape_text_center(&s.shape, "다음 100장"))
            .unwrap();
        for point in [next, egui::pos2(1080., 820.)] {
            for pressed in [true, false] {
                render(vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]);
            }
        }
        let output = render(Vec::new());
        assert!(
            output.shapes.iter().any(|s| shape_text_center(
                &s.shape,
                "2 / 3 페이지 · 표시 대상 205장"
            )
            .is_some())
        );
        assert!(background_clicked);
        let Some(Screen::Review(review)) = &state.screen else {
            panic!("review retained");
        };
        assert_eq!(review.chosen_count(), 205);
        let diagnostic = state.diagnostic();
        assert!(diagnostic.contains("rows=205"));
        assert!(!diagnostic.contains("IMG_"));
    }

    /// 100행과 세 DPI에서 실패 재검토 행동이 스크롤 밖 고정 영역에 남는다.
    #[test]
    fn long_result_keeps_retry_action_reachable_at_minimum_window() {
        let (_dir, _catalog, photos) = fixture(1);
        for scale in [1.0, 1.5, 2.0] {
            let rows = (0..100)
                .map(|index| {
                    let mut photo = photos[0].clone();
                    photo.id = PhotoId::parse(&format!("{index:032x}")).unwrap();
                    photo.path = std::path::PathBuf::from(format!(
                        "D:/매우 긴 사진 보관 경로/2026-09-08/IMG_{index:05}.DNG"
                    ));
                    Row {
                        source: XmpReviewSource { photo },
                        bytes: None,
                        external: None,
                        status: RowStatus::Failed,
                        differences: vec!["노출·톤", "구도", "선별"],
                        choice: Choice::Skip,
                        detail: "검토 뒤 XMP 원문이 변경되었습니다.".into(),
                        backup: None,
                    }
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
                .find_map(|shape| shape_text_center(&shape.shape, "실패·취소만 최신 기준 재검토"))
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
                Action::BatchXmpInventory(Scope::Selected(ids)) if ids.len() == 100
            ));
        }
    }

    /// Linux에서 32MiB 실제 파일 경계·공유·거절 후 복귀의 논리 바이트와 RSS를 구분해 잰다.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "실제 65개 대형 XMP 자원 측정: 명시적으로 실행"]
    fn retained_xmp_resources_probe() {
        /// 테스트 프로세스의 현재 RSS와 관측 최고치를 KiB로 읽는다.
        fn rss() -> String {
            fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .filter(|line| line.starts_with("VmRSS:") || line.starts_with("VmHWM:"))
                .collect::<Vec<_>>()
                .join(" ")
        }
        let initial = rss();
        let (_dir, catalog, photos) = fixture(65);
        for photo in &photos {
            let text = String::from_utf8(
                photo_catalog::xmp::merge(None, &photo.spec, &photo.selection).unwrap(),
            )
            .unwrap();
            let padding = "x".repeat(512 * 1024 - text.len() - 7);
            let text = text.replace("</rdf:RDF>", &format!("<!--{padding}--></rdf:RDF>"));
            assert_eq!(text.len(), 512 * 1024);
            photo_catalog::xmp::parse(text.as_bytes()).unwrap();
            fs::write(photo.path.with_extension("xmp"), text).unwrap();
        }
        let ids = photos.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        let sources = catalog.xmp_review_sources(Some(&ids[..64])).unwrap();
        let started = std::time::Instant::now();
        let review = inventory(sources, &|| false).unwrap();
        let elapsed = started.elapsed();
        let bytes: usize = review
            .rows
            .iter()
            .map(|r| r.bytes.as_ref().unwrap().len())
            .sum();
        assert_eq!(bytes, photo_catalog::review_budget::MAX_REVIEW_BYTES);
        let weak = std::sync::Arc::downgrade(review.rows[0].bytes.as_ref().unwrap());
        let loaded = rss();
        let copies = (0..8).map(|_| review.clone()).collect::<Vec<_>>();
        for copy in &copies {
            assert!(std::sync::Arc::ptr_eq(
                copy.rows[0].bytes.as_ref().unwrap(),
                review.rows[0].bytes.as_ref().unwrap()
            ));
        }
        let cloned = rss();
        drop(copies);
        let mut state = State::default();
        state.inventoried(Ok(review));
        state.inventoried(inventory(
            catalog.xmp_review_sources(Some(&ids)).unwrap(),
            &|| false,
        ));
        assert!(state.error.as_ref().unwrap().contains("32 MiB"));
        assert_eq!(state.retained.1, bytes);
        assert!(weak.upgrade().is_some());
        state.inventoried(inventory(
            catalog.xmp_review_sources(Some(&ids[..1])).unwrap(),
            &|| false,
        ));
        assert!(state.error.is_none());
        assert!(weak.upgrade().is_none());
        assert_eq!(state.retained.1, 512 * 1024);
        state.clear_review();
        assert_eq!(state.retained.1, 0);
        println!(
            "xmp_resources bytes={bytes} inventory_ms={:.3} initial=[{initial}] loaded=[{loaded}] clones8=[{cloned}] cleared=[{}]",
            elapsed.as_secs_f64() * 1000.,
            rss()
        );
        let mut sources = catalog.xmp_rebuild_sources(Some(&ids)).unwrap();
        for source in &mut sources {
            source.baseline = Some(
                fs::read(source.photo.path.with_extension("xmp"))
                    .unwrap()
                    .into(),
            );
        }
        let extra = sources.pop().unwrap();
        let review = crate::xmp_rebuild::inventory(sources.clone(), &|| false).unwrap();
        assert_eq!(review.rows.len(), 64);
        assert!(review.rows.iter().all(|r| std::sync::Arc::ptr_eq(
            r.reviewed.as_ref().unwrap(),
            r.source.baseline.as_ref().unwrap()
        )));
        sources.push(extra);
        assert!(
            crate::xmp_rebuild::inventory(sources, &|| false)
                .unwrap_err()
                .contains("32 MiB")
        );
        for photo in &photos {
            assert_eq!(
                fs::metadata(photo.path.with_extension("xmp"))
                    .unwrap()
                    .len(),
                512 * 1024
            );
            assert_eq!(catalog.load(&photo.id).unwrap().revision, photo.revision);
        }
        assert_eq!(fs::read(&photos[0].path).unwrap(), b"raw 0");
    }

    /// 1만 사진의 제한 병렬 인벤토리와 원자 외부 선택 비용을 release에서 잰다.
    #[test]
    #[ignore = "로드맵 23 1만 XMP release 측정: 명시적으로 실행"]
    fn ten_thousand_sidecars_probe() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let xmp =
            photo_catalog::xmp::merge(None, &EditSpec::neutral(), &Selection::default()).unwrap();
        let seeded = std::time::Instant::now();
        let mut ids = Vec::with_capacity(10_000);
        for index in 0usize..10_000 {
            let folder = dir.path().join(format!("{:03}", index / 100));
            fs::create_dir_all(&folder).unwrap();
            let raw = folder.join(format!("IMG_{index:05}.DNG"));
            fs::write(&raw, index.to_le_bytes()).unwrap();
            fs::write(raw.with_extension("xmp"), &xmp).unwrap();
            ids.push(
                catalog
                    .register(&raw, &PhotoMetadata::default())
                    .unwrap()
                    .id,
            );
        }
        let seed_seconds = seeded.elapsed().as_secs_f64();
        let started = std::time::Instant::now();
        let sources = catalog.xmp_review_sources(Some(&ids)).unwrap();
        let source_seconds = started.elapsed().as_secs_f64();
        let started = std::time::Instant::now();
        let mut review = inventory(sources, &|| false).unwrap();
        let inventory_seconds = started.elapsed().as_secs_f64();
        assert!(
            review
                .rows
                .iter()
                .all(|row| row.status == RowStatus::Identical)
        );
        for row in &mut review.rows {
            row.choice = Choice::External;
        }
        let started = std::time::Instant::now();
        let outcome = apply(&mut catalog, review, &|| false).unwrap();
        let apply_seconds = started.elapsed().as_secs_f64();
        assert_eq!(outcome.photos.len(), 10_000);
        println!(
            "batch_xmp_10k seed_s={seed_seconds:.3} sources_s={source_seconds:.3} inventory_s={inventory_seconds:.3} apply_s={apply_seconds:.3} workers={READ_WORKERS}"
        );
    }

    /// 실제 RAW에서 외부 XMP 선택·재시작 뒤 GPU 픽셀과 RAW/XMP 원문이 일치한다.
    #[cfg(feature = "libraw")]
    #[test]
    fn actual_raw_external_xmp_restarts_with_equal_gpu_pixels() {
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
        let mut catalog_spec = EditSpec::neutral();
        catalog_spec.set_exposure_ev(1.5);
        catalog
            .save(
                &photo.id,
                photo.revision,
                &catalog_spec,
                &Selection::default(),
            )
            .unwrap();
        let mut external = EditSpec::neutral();
        external.set_exposure_ev(-0.75);
        external.set_wb(0.2, -0.1);
        let xmp = photo_catalog::xmp::merge(None, &external, &Selection::default()).unwrap();
        fs::write(raw.with_extension("xmp"), &xmp).unwrap();
        let mut review = inventory(
            catalog
                .xmp_review_sources(Some(std::slice::from_ref(&photo.id)))
                .unwrap(),
            &|| false,
        )
        .unwrap();
        review.rows[0].choice = Choice::External;
        apply(&mut catalog, review, &|| false).unwrap();
        drop(catalog);
        let restored = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
        assert_eq!(restored.spec, external);
        let gpu = GpuContext::for_tests().expect("GPU 필수");
        let pipeline = DevelopPipeline::new(&gpu);
        let expected = crate::render::preview(
            &gpu,
            &pipeline,
            &crate::decode(&raw).unwrap(),
            &external,
            256,
        )
        .unwrap();
        let actual = crate::render::preview(
            &gpu,
            &pipeline,
            &crate::decode(&restored.path).unwrap(),
            &restored.spec,
            256,
        )
        .unwrap();
        assert_eq!(actual.rgba, expected.rgba);
        assert_eq!(Sha256::digest(fs::read(raw).unwrap()), raw_hash);
        assert_eq!(fs::read(restored.path.with_extension("xmp")).unwrap(), xmp);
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
            assert!(matches!(action, crate::Action::BatchXmpCancel));
        }
    }
    /// 다음 묶음은 명시 클릭으로만 요청하고 실패·취소는 현재 커서와 선택을 보존한다.
    #[test]
    fn next_batch_action_and_cancel_preserve_review_cursor() {
        let (_dir, catalog, photos) = fixture(100);
        let ids: Vec<_> = photos.iter().map(|p| p.id.clone()).collect();
        let mut review =
            inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false).unwrap();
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
                matches!(action, Action::BatchXmpInventory(Scope::Batch { after: Some(id), limit: 10 }) if id == cursor)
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
            inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false).unwrap();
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
                Action::BatchXmpInventory(Scope::Batch {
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
            inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false).unwrap();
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
            assert!(matches!(action, Action::XmpScopeCheck { rebuild: false }));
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
            inventory(catalog.xmp_review_sources(Some(&ids)).unwrap(), &|| false).unwrap();
        review.rows[0].choice = Choice::Catalog;
        // 첫 행은 키 조작 전 명시적으로 선택해 전환 결과를 확인한다.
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
                        key: egui::Key::S,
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
        assert_eq!(review.rows[0].choice, Choice::Skip);
        state.pending = true;
        let _ = ctx.run(Default::default(), |ctx| {
            assert!(matches!(state.ui(ctx), Action::None));
        });
    }
}
