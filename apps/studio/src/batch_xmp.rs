//! 재연결 뒤 XMP sidecar를 제한 병렬 분류하고 사진별 선택으로 정합한다.
use crate::Action;
use photo_catalog::{
    Catalog, Photo, PhotoId, SyncStatus, XmpChoice, XmpResolution, XmpReviewSource,
};
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

const READ_WORKERS: usize = 4;

/// 전체 충돌 사진과 현재 페이지 체크 사진 중 검토 범위를 고른다.
#[derive(Clone, Debug)]
pub enum Scope {
    AllConflicts,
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
        }
    }
}

/// 검토 원문과 앱 소유 값 차이를 안정 ID에 결합한 한 행이다.
#[derive(Clone, Debug)]
pub struct Row {
    pub source: XmpReviewSource,
    pub bytes: Option<Vec<u8>>,
    pub external: Option<photo_catalog::xmp::State>,
    pub status: RowStatus,
    pub differences: Vec<&'static str>,
    pub choice: Choice,
    pub detail: String,
    pub backup: Option<std::path::PathBuf>,
}

impl Row {
    /// 현재 파일 상태에서 카탈로그 유지 선택을 제공해도 되는지 반환한다.
    fn can_catalog(&self) -> bool {
        !matches!(
            self.status,
            RowStatus::Damaged | RowStatus::Applied | RowStatus::Failed
        )
    }

    /// 현재 파일 상태에서 외부 가져오기 선택을 제공해도 되는지 반환한다.
    fn can_external(&self) -> bool {
        self.external.is_some() && !matches!(self.status, RowStatus::Applied | RowStatus::Failed)
    }
}

/// 한 번의 제한 읽기로 만든 사진별 검토와 경로 없는 집계다.
#[derive(Clone, Debug)]
pub struct Review {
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
            .filter(|row| matches!(row.status, RowStatus::Damaged | RowStatus::Failed))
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
    if sources.is_empty() {
        return Ok(Review { rows: Vec::new() });
    }
    let next = AtomicUsize::new(0);
    let rows = Mutex::new(Vec::with_capacity(sources.len()));
    std::thread::scope(|scope| {
        for _ in 0..READ_WORKERS.min(sources.len()) {
            scope.spawn(|| {
                loop {
                    if cancelled() {
                        break;
                    }
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(source) = sources.get(index) else {
                        break;
                    };
                    rows.lock().expect("XMP result mutex").push(inspect(source));
                }
            });
        }
    });
    if cancelled() {
        return Err("XMP sidecar 읽기를 취소했습니다.".into());
    }
    let mut rows = rows.into_inner().expect("XMP result mutex");
    rows.sort_by(|left, right| {
        left.source
            .photo
            .id
            .as_str()
            .cmp(right.source.photo.id.as_str())
    });
    Ok(Review { rows })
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
                    bytes: Some(bytes),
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
                bytes: Some(bytes),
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

/// 선택 묶음을 DB에 원자 반영한 뒤 카탈로그 유지 사진의 XMP를 사진별로 동기화한다.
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

/// 범위·사진별 선택·부분 결과를 앱 실행 중에만 유지하는 모달 상태다.
#[derive(Default)]
pub struct State {
    screen: Option<Screen>,
    selected: Vec<PhotoId>,
    selected_only: bool,
    pub pending: bool,
    pub error: Option<String>,
}

impl State {
    /// 현재 페이지 체크 ID를 복사하고 범위 선택 화면을 연다.
    pub fn open(&mut self, selected: Vec<PhotoId>) {
        self.screen = Some(Screen::Scope);
        self.selected = selected;
        self.selected_only = false;
        self.pending = false;
        self.error = None;
    }

    /// worker의 제한 읽기 결과를 사진별 검토 화면에 반영한다.
    pub fn inventoried(&mut self, result: Result<Review, String>) {
        self.pending = false;
        match result {
            Ok(review) => {
                self.screen = Some(Screen::Review(review));
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// DB와 파일 반영 결과를 유지하고 갱신된 사진을 호출자에게 돌려준다.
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

    /// 최소 창에서 긴 차이 목록은 스크롤하고 적용·재검토·닫기 행동은 아래에 고정한다.
    pub fn ui(&mut self, ctx: &egui::Context) -> Action {
        if !self.modal() {
            return Action::None;
        }
        let mut action = Action::None;
        let rect = ctx.content_rect();
        egui::Window::new("XMP sidecar 일괄 검토")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width((rect.width() - 40.0).min(760.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height((rect.height() - 160.0).max(170.0))
                    .show(ui, |ui| {
                        if let Some(error) = &self.error {
                            ui.colored_label(egui::Color32::LIGHT_RED, error);
                        }
                        if self.pending {
                            ui.label("XMP 원문과 카탈로그 정본을 작업 스레드에서 확인하고 있습니다…");
                            ui.weak("취소는 파일 읽기 경계에서 반영되며 선택 전에는 DB나 XMP를 바꾸지 않습니다.");
                            return;
                        }
                        match &mut self.screen {
                            Some(Screen::Scope) => {
                                ui.heading("검토 범위");
                                ui.radio_value(&mut self.selected_only, false, "전체 XMP 충돌 사진");
                                ui.add_enabled_ui(!self.selected.is_empty(), |ui| {
                                    ui.radio_value(
                                        &mut self.selected_only,
                                        true,
                                        format!("현재 페이지 체크 사진 {}장", self.selected.len()),
                                    );
                                });
                                ui.label("원문을 자동 병합하지 않고 사진마다 카탈로그 유지·외부 가져오기·건너뛰기를 선택합니다.");
                            }
                            Some(Screen::Review(review)) => {
                                ui.heading("사진별 XMP 선택");
                                ui.label(review.summary());
                                ui.weak("비소유 속성은 승패 비교에서 제외하고, 카탈로그 유지 시 기존 원문 범위를 보존합니다.");
                                ui.separator();
                                for row in &mut review.rows {
                                    ui.label(format!(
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
                                    ui.add_space(6.0);
                                }
                            }
                            None => {}
                        }
                    });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if self.pending {
                        if ui.button("취소").clicked() {
                            action = Action::BatchXmpCancel;
                        }
                    } else {
                        match &self.screen {
                            Some(Screen::Scope) => {
                                if ui.button("sidecar 인벤토리 읽기").clicked() {
                                    action = Action::BatchXmpInventory(if self.selected_only {
                                        Scope::Selected(self.selected.clone())
                                    } else {
                                        Scope::AllConflicts
                                    });
                                }
                            }
                            Some(Screen::Review(review)) => {
                                if ui
                                    .add_enabled(
                                        review.chosen_count() > 0,
                                        egui::Button::new(format!(
                                            "선택한 {}장 반영",
                                            review.chosen_count()
                                        )),
                                    )
                                    .clicked()
                                {
                                    action = Action::BatchXmpApply(review.clone());
                                }
                                let retry = review.retry_ids();
                                if !retry.is_empty()
                                    && ui.button("실패만 최신 기준 재검토").clicked()
                                {
                                    action = Action::BatchXmpInventory(Scope::Selected(retry));
                                }
                            }
                            None => {}
                        }
                        if ui.button("닫기").clicked() {
                            action = Action::BatchXmpClose;
                        }
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            action = if self.pending {
                Action::BatchXmpCancel
            } else {
                Action::BatchXmpClose
            };
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::{PhotoMetadata, Selection};
    use photo_core::edit::EditSpec;
    use std::fs;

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
}
