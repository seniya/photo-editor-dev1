//! 1,000장 목록 창에서 보이는 행만 구성하는 라이브러리 화면.
use super::{
    Action,
    library::{PAGE_SIZE, Pixels, Worker},
};
use photo_catalog::{Filter, Photo, PhotoId, SortKey};
use std::collections::HashMap;

mod compare;
mod loupe;
mod survey;

/// 페이지 안의 썸네일만 유지한다. 최악의 RGBA8 텍스처 합계는 25 MiB다.
struct CachedThumb {
    revision: i64,
    pixels: Result<(egui::TextureHandle, bool), String>,
    /// 텍스처 RGBA8 바이트의 상주 예약. 텍스처 뒤에 두어 해제 후 반납한다.
    _lease: Option<crate::resident_budget::Lease<'static>>,
}

/// egui에 올릴 RGBA8 텍스처를 상주 예산의 UI 종류로 예약한다. 거절되면 올리지 않는다.
pub(crate) fn texture_lease(
    width: u32,
    height: u32,
) -> Result<crate::resident_budget::Lease<'static>, String> {
    crate::resident_budget::global().reserve_kind(
        crate::resident_budget::Kind::UiTexture,
        u64::from(width) * u64::from(height) * 4,
    )
}

/// 카드의 고정된 사진 칸 안에서 원본 비율을 지키며 썸네일을 중앙에 그린다.
fn centered_thumbnail(
    ui: &mut egui::Ui,
    texture: &egui::TextureHandle,
    enabled: bool,
    size: egui::Vec2,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| egui::WidgetInfo::new(egui::WidgetType::Button));
    let source = texture.size_vec2();
    let scale = ((rect.width() - 8.0) / source.x).min((rect.height() - 6.0) / source.y);
    let image = egui::Rect::from_center_size(rect.center(), source * scale);
    egui::Image::from_texture(texture).paint_at(ui, image);
    response
}

/// 현상 아래 사진 목록 높이. 썸네일이 대부분을 쓰도록 머리줄은 한 줄만 둔다.
pub const FILMSTRIP_HEIGHT: f32 = 148.0;

/// 현상 하단 목록의 고정 크기 버튼 안에 사진 비율을 유지한 프리뷰를 중앙 배치한다.
fn filmstrip_thumbnail(
    ui: &mut egui::Ui,
    texture: &egui::TextureHandle,
    enabled: bool,
    selected: bool,
    size: egui::Vec2,
) -> egui::Response {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .min_size(size)
            .selected(selected)
            .fill(crate::theme::CANVAS)
            .corner_radius(2)
            .stroke(egui::Stroke::new(
                if selected { 2.0_f32 } else { 1.0_f32 },
                if selected {
                    crate::theme::ACCENT
                } else {
                    crate::theme::BORDER
                },
            )),
    );
    let source = texture.size_vec2();
    let scale = ((size.x - 6.0) / source.x)
        .min((size.y - 6.0) / source.y)
        .min(1.0);
    let image = egui::Rect::from_center_size(response.rect.center(), source * scale);
    egui::Image::from_texture(texture).paint_at(ui, image);
    response
}

/// 열린 프리뷰 한 장만 CPU/GPU에 보관한다.
struct Preview {
    id: PhotoId,
    revision: i64,
    generation: u64,
    title: String,
    image: Option<Result<(egui::TextureHandle, bool), String>>,
    /// 프리뷰 텍스처의 상주 예약. 교체·닫기에서 텍스처와 함께 반납한다.
    lease: Option<crate::resident_budget::Lease<'static>>,
}

pub struct Grid {
    pub(crate) keyboard: crate::grid_keyboard::Cursor,
    pub selected: std::collections::HashSet<PhotoId>,
    pub shown: bool,
    pub photos: Vec<Photo>,
    pub offset: u32,
    pub total: u64,
    pub importing: bool,
    pub preparing: bool,
    pub preparation_progress: String,
    pub preparation_error: Option<String>,
    pub progress: String,
    pub query_pending: bool,
    pub resume_import: Option<photo_catalog::ImportCheckpoint>,
    pub filter: Filter,
    /// 왼쪽 라이브러리 소스 패널(가져오기·폴더·컬렉션).
    pub sources: crate::library_sources::Panel,
    /// 사용자가 소스 패널을 직접 열거나 접은 값. 없으면 창 폭으로 정한다.
    pub sources_open: Option<bool>,
    /// 확인을 기다리는 카탈로그 제거 대상(현재 페이지 순서).
    pub remove_pending: Option<Vec<PhotoId>>,
    /// 디스크에서 삭제 확인 창(G7).
    pub trash_confirm: bool,
    query: Filter,
    textures: HashMap<PhotoId, CachedThumb>,
    requested: HashMap<PhotoId, i64>,
    warming: HashMap<PhotoId, i64>,
    visible: Vec<(PhotoId, i64)>,
    search_origin: u32,
    preview: Option<Preview>,
    comparison: Option<crate::photo_compare::Compare>,
    /// 한 장 보기(E) 중인가. 격자와 같은 커서를 쓴다.
    loupe: bool,
    /// 선택 보기(N) 중인가.
    survey: bool,
    /// 이름 바꾸기(F2) 창: 사진 ID·현재 경로·입력 중인 이름.
    pub rename: Option<(PhotoId, std::path::PathBuf, String)>,
    /// 요청 자체가 실패한 조건. 같은 조건을 매 프레임 다시 요청하지 않는다.
    pub failed_query: Option<Filter>,
    /// 한 장 보기 메타데이터 패널(C8).
    pub metadata: crate::metadata_panel::State,
}
impl Default for Grid {
    /// 시작 화면은 DB 목록이며 사진은 선택했을 때만 센서 디코딩한다.
    fn default() -> Self {
        Self {
            keyboard: Default::default(),
            selected: Default::default(),
            shown: true,
            photos: Vec::new(),
            offset: 0,
            total: 0,
            importing: false,
            preparing: false,
            preparation_progress: String::new(),
            preparation_error: None,
            progress: String::new(),
            query_pending: true,
            resume_import: None,
            textures: HashMap::new(),
            requested: HashMap::new(),
            warming: HashMap::new(),
            visible: Vec::new(),
            search_origin: 0,
            preview: None,
            comparison: None,
            loupe: false,
            survey: false,
            rename: None,
            failed_query: None,
            metadata: Default::default(),
            filter: Filter::default(),
            sources: Default::default(),
            sources_open: None,
            remove_pending: None,
            trash_confirm: false,
            query: Filter::default(),
        }
    }
}
impl Grid {
    /// 복원한 검색 조건을 적용된 조건과 입력 폼 양쪽에 반영한다.
    pub fn restore_filter(&mut self, filter: Filter) {
        self.query = filter.clone();
        self.filter = filter;
    }

    /// 패널·가져오기 전환이 바꾼 범위를 입력 폼에도 반영해 다음 검색이 범위를 잃지 않게 한다.
    pub fn restore_filter_source(&mut self, filter: &Filter) {
        self.query.source = filter.source.clone();
    }

    /// 논리 RGBA8 텍스처 크기만 합산한다. 드라이버·현상 버퍼의 전체 VRAM과 별개다.
    pub fn texture_bytes(&self) -> (u64, u64) {
        let thumbs = self
            .textures
            .values()
            .filter_map(|t| t.pixels.as_ref().ok())
            .map(|(t, _)| t.size()[0] as u64 * t.size()[1] as u64 * 4)
            .sum();
        let preview = self
            .preview
            .as_ref()
            .and_then(|p| p.image.as_ref())
            .and_then(|p| p.as_ref().ok())
            .map(|(t, _)| t.size()[0] as u64 * t.size()[1] as u64 * 4)
            .unwrap_or(0);
        (
            thumbs,
            preview + self.comparison.as_ref().map_or(0, |c| c.bytes()),
        )
    }

    /// 페이지 밖 자원을 즉시 해제하며 같은 페이지의 가져오기 갱신에서는 재사용한다.
    pub fn page(&mut self, offset: u32, total: u64, photos: Vec<Photo>) {
        if self.offset != offset
            || self
                .comparison
                .as_mut()
                .is_some_and(|c| !c.reconcile(&photos))
        {
            self.comparison = None;
        }
        self.query_pending = false;
        self.offset = offset;
        self.total = total;
        let ids: HashMap<_, _> = photos.iter().map(|p| (p.id.clone(), p.revision)).collect();
        self.textures
            .retain(|id, thumb| ids.get(id) == Some(&thumb.revision));
        self.requested
            .retain(|id, revision| ids.get(id) == Some(revision));
        self.warming
            .retain(|id, revision| ids.get(id) == Some(revision));
        self.selected.retain(|id| ids.contains_key(id));
        self.photos = photos;
        self.reconcile_cursor();
    }

    /// 제한 탐색에 들어가기 전 페이지를 기억하고 조건 해제 때 그 위치로 돌아간다.
    pub fn search_offset(&mut self, next: &Filter) -> u32 {
        let current_limited = has_search(&self.filter);
        let next_limited = has_search(next);
        if !current_limited && next_limited {
            self.search_origin = self.offset;
            0
        } else if current_limited && !next_limited {
            self.search_origin
        } else {
            0
        }
    }

    /// 저장한 사진의 버전만 갱신하고 그 사진의 오래된 썸네일을 폐기한다.
    pub fn saved(&mut self, photo: &Photo) {
        if self.comparison.as_mut().is_some_and(|c| !c.saved(photo)) {
            self.comparison = None;
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.id == photo.id && p.revision != photo.revision)
        {
            self.preview = None;
        }
        if let Some(row) = self.photos.iter_mut().find(|row| row.id == photo.id) {
            if row.revision != photo.revision {
                self.textures.remove(&photo.id);
                self.requested.remove(&photo.id);
            }
            *row = photo.clone();
        }
    }

    /// 원본 위치가 바뀐 사진의 메모리 텍스처와 대기 요청을 버려 새 키로 다시 읽는다.
    pub fn invalidate_sources(&mut self, photos: &[Photo]) {
        if self
            .comparison
            .as_ref()
            .is_some_and(|c| photos.iter().any(|p| c.contains(&p.id)))
        {
            self.comparison = None;
        }
        let ids = photos
            .iter()
            .map(|photo| &photo.id)
            .collect::<std::collections::HashSet<_>>();
        self.textures.retain(|id, _| !ids.contains(id));
        self.requested.retain(|id, _| !ids.contains(id));
        self.warming.retain(|id, _| !ids.contains(id));
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| ids.contains(&preview.id))
        {
            self.preview = None;
        }
        for photo in photos {
            if let Some(row) = self.photos.iter_mut().find(|row| row.id == photo.id) {
                *row = photo.clone();
            }
        }
    }

    /// 이미 다른 페이지로 이동했다면 오래된 작업 결과를 GPU에 올리지 않는다.
    pub fn thumbnail(
        &mut self,
        ctx: &egui::Context,
        id: PhotoId,
        revision: i64,
        pixels: Result<(Pixels, bool), String>,
    ) {
        if self.requested.get(&id) == Some(&revision) {
            self.requested.remove(&id);
        }
        if !self
            .photos
            .iter()
            .any(|p| p.id == id && p.revision == revision)
        {
            return;
        }
        let mut lease = None;
        let result = pixels.and_then(|(pixels, camera)| {
            lease = Some(texture_lease(pixels.width, pixels.height)?);
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [pixels.width as usize, pixels.height as usize],
                &pixels.rgba,
            );
            Ok((
                ctx.load_texture(id.as_str(), image, egui::TextureOptions::LINEAR),
                camera,
            ))
        });
        self.textures.insert(
            id,
            CachedThumb {
                revision,
                pixels: result,
                _lease: lease,
            },
        );
    }

    /// 검색/선별과 사진 카드를 분리하고 보이는 카드에만 썸네일을 요청한다.
    pub fn ui(&mut self, ctx: &egui::Context, worker: Option<&Worker>, busy: bool) -> Action {
        let current = ctx.data(|d| d.get_temp::<PhotoId>(egui::Id::new("library-current-photo")));
        let navigating = !busy || crate::source_navigation::enabled(ctx);
        let mut action = Action::None;
        let mut visible = Vec::new();
        let mut preview_photo = None;
        let mut open_compare = false;
        let mut density = ctx
            .data(|d| d.get_temp::<u8>(egui::Id::new("grid-density")).unwrap_or(1))
            .min(2);
        let mut details = ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::new("grid-details"))
                .unwrap_or(false)
        });
        let selected: Vec<PhotoId> = self
            .photos
            .iter()
            .filter(|p| self.selected.contains(&p.id))
            .map(|p| p.id.clone())
            .collect();
        // 좁은 창(최소 800×600)은 격자 폭을 지키려고 패널을 기본으로 접는다. 사용자가 연 값이 우선이다.
        let screen = ctx.content_rect().width();
        let sources_open = self.sources_open.unwrap_or(screen >= SOURCES_AUTO_WIDTH);
        egui::SidePanel::left("library-sources")
            .resizable(true)
            .default_width((screen * 0.24).clamp(150.0, crate::theme::SIDE_WIDTH))
            .width_range(150.0..=(screen * 0.4).max(150.0))
            .frame(crate::theme::side_frame())
            .show_animated(ctx, sources_open, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("library-sources-scroll")
                    .show(ui, |ui| {
                        let current = self.filter.clone();
                        match self.sources.ui(ui, &current, &selected, navigating) {
                            Some(crate::library_sources::SourceAction::Select(source)) => {
                                self.query.source = source.clone();
                                action = Action::Search(Filter {
                                    source,
                                    ..self.filter.clone()
                                });
                            }
                            Some(crate::library_sources::SourceAction::Apply(mut saved)) => {
                                // 저장 뒤 지워진 가져오기·컬렉션을 가리키면 범위만 전체로 돌린다.
                                if !self
                                    .sources
                                    .sources
                                    .as_ref()
                                    .is_some_and(|s| s.contains(&saved.source))
                                {
                                    saved.source = photo_catalog::Source::All;
                                }
                                self.query = saved.clone();
                                action = Action::Search(saved);
                            }
                            Some(crate::library_sources::SourceAction::Collection(change)) => {
                                action = Action::Collection(change);
                            }
                            Some(crate::library_sources::SourceAction::Import(folder))
                                if !busy && !self.importing && !self.preparing =>
                            {
                                action = Action::ImportFolder(folder);
                            }
                            _ => {}
                        }
                    });
            });
        if self.survey {
            let next = self.survey_ui(ctx, worker, busy);
            if self.survey || !matches!(next, Action::None) {
                if !matches!(next, Action::None) {
                    action = next;
                }
                return action;
            }
        }
        if self.comparison.is_some() {
            let next = self.compare_ui(ctx, worker, busy);
            if !matches!(next, Action::None) {
                action = next;
            }
            return action;
        }
        if self.loupe {
            let next = self.loupe_ui(ctx, worker, busy);
            if !matches!(next, Action::None) {
                action = next;
            }
            if let Some(next) = self.remove_confirm_ui(ctx, busy) {
                action = next;
            }
            return action;
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(crate::theme::CANVAS)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // 긴 범위 이름(가져오기 폴더·경로)은 오른쪽 결과 수·관리 메뉴를 밀어내지 않고 줄인다.
                    let toggle = if sources_open {
                        "◀"
                    } else {
                        "▶ 라이브러리"
                    };
                    if crate::theme::icon_button(
                        ui,
                        toggle,
                        "가져오기·폴더·컬렉션 패널 열기/접기",
                        true,
                    )
                    .clicked()
                    {
                        self.sources_open = Some(!sources_open);
                    }
                    let title = match self.sources.smart_title(&self.filter) {
                        Some(name) => format!("스마트 컬렉션 · {name}"),
                        None => self.sources.title(&self.filter.source),
                    };
                    let room = (ui.available_width() - 390.0).max(80.0);
                    ui.scope(|ui| {
                        ui.set_max_width(room);
                        crate::theme::title(ui, &title);
                    });
                    crate::theme::caption(ui, format!("{}장", self.total));
                    if self.query_pending {
                        ui.spinner();
                        ui.weak("목록 조회 중 · 입력 가능");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("보기", |ui| {
                            ui.label("사진 크기");
                            for (value, label) in [(0, "작게"), (1, "보통"), (2, "크게")] {
                                ui.selectable_value(&mut density, value, label);
                            }
                            ui.checkbox(&mut details, "사진 정보 자세히");
                        });
                        if crate::theme::button_kind(
                            ui,
                            crate::theme::Kind::Quiet,
                            "검색 조건 지우기",
                            navigating && (has_search(&self.filter) || has_search(&self.query)),
                            0.0,
                        )
                        .clicked()
                        {
                            self.query = cleared_search(&self.filter);
                            action = Action::Search(self.query.clone());
                        }
                    });
                });
                // Lightroom 필터 바(\\로 숨김/표시). 조건을 바꾸면 곧바로 목록에 반영한다.
                let filter_bar = ctx.data(|d| {
                    d.get_temp::<bool>(egui::Id::new("library-filter-visible"))
                        .unwrap_or(true)
                });
                if filter_bar {
                ui.horizontal_wrapped(|ui| {
                    let input = ui.add(
                        crate::theme::field(egui::TextEdit::singleline(&mut self.query.text))
                            .desired_width(240.0)
                            .hint_text("이름 · 카메라 · 라벨 검색"),
                    )
                    .on_hover_text("Enter: 검색을 유지하고 사진 목록으로 이동");
                    crate::workspace_keyboard::apply(&input, "library-search");
                    // Enter는 검색 조건을 그대로 두고 목록 탐색으로 넘어간다(따로 단추를 두지 않는다).
                    if input.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && !busy
                        && !self.query_pending
                        && !self.photos.is_empty()
                    {
                        crate::workspace_keyboard::request(ctx, "library-list");
                        self.keyboard.reveal = true;
                    }
                    // 별점 필터: n번째 별을 누르면 n개 이상, 같은 별을 다시 누르면 해제한다.
                    ui.add_space(crate::theme::SPACE_M);
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for star in 1..=5u8 {
                            let lit = star <= self.query.rating_min;
                            let text = egui::RichText::new("★").size(crate::theme::FONT_GLYPH).color(if lit {
                                crate::theme::TEXT
                            } else {
                                crate::theme::BORDER.gamma_multiply(1.6)
                            });
                            if ui
                                .add(
                                    egui::Button::new(text)
                                        .frame(false)
                                        .min_size(egui::vec2(20.0, 0.0)),
                                )
                                .on_hover_text(format!("별 {star}개 이상 · 다시 누르면 해제"))
                                .clicked()
                            {
                                self.query.rating_min =
                                    if self.query.rating_min == star { 0 } else { star };
                            }
                        }
                    });
                    ui.add_space(crate::theme::SPACE_M);
                    egui::ComboBox::from_id_salt("flag-filter")
                        .width(110.0)
                        .selected_text(match self.query.flag {
                            Some(-1) => "거부",
                            Some(1) => "채택",
                            Some(_) => "미지정",
                            None => "모든 플래그",
                        })
                        .show_ui(ui, |ui| {
                            for (value, name) in [
                                (None, "모든 플래그"),
                                (Some(0), "미지정"),
                                (Some(1), "채택"),
                                (Some(-1), "거부"),
                            ] {
                                ui.selectable_value(&mut self.query.flag, value, name);
                            }
                        });
                    // 색 라벨 필터: 누르면 그 색만, 다시 누르면 해제.
                    for (name, korean, color, _) in crate::badges::COLOR_LABELS {
                        let on = self.query.label.as_deref() == Some(name);
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::click());
                        ui.painter()
                            .rect_filled(rect.shrink(if on { 1.0 } else { 3.0 }), 3.0, color);
                        if on {
                            ui.painter().rect_stroke(
                                rect,
                                3.0,
                                egui::Stroke::new(1.5_f32, crate::theme::TEXT),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if response.on_hover_text(format!("색 라벨 {korean}만")).clicked() {
                            self.query.label = if on { None } else { Some(name.to_owned()) };
                        }
                    }
                    ui.add_space(crate::theme::SPACE_M);
                    let previous = (self.query.sort, self.query.descending);
                    egui::ComboBox::from_id_salt("library-sort")
                        .width(110.0)
                        .selected_text(self.query.sort.label())
                        .show_ui(ui, |ui| {
                            for key in [
                                SortKey::Path,
                                SortKey::FileName,
                                SortKey::Captured,
                                SortKey::Imported,
                                SortKey::Rating,
                            ] {
                                ui.selectable_value(&mut self.query.sort, key, key.label());
                            }
                        })
                        .response
                        .on_hover_text("정렬 기준 · 미기록 값은 마지막");
                    if ui
                        .button(if self.query.descending { "↓" } else { "↑" })
                        .on_hover_text(if self.query.descending {
                            "내림차순 · 눌러서 오름차순"
                        } else {
                            "오름차순 · 눌러서 내림차순"
                        })
                        .clicked()
                    {
                        self.query.descending = !self.query.descending;
                    }
                    if previous != (self.query.sort, self.query.descending) {
                        action = Action::Search(self.query.clone());
                    }
                });
                }
                // 조회가 끝난 뒤 바뀐 조건을 곧바로 적용한다. 조회 중 입력은 끝나면 이어서 반영된다.
                if self.query != self.filter
                    && !self.query_pending
                    && self.failed_query.as_ref() != Some(&self.query)
                    && matches!(action, Action::None)
                {
                    action = Action::Search(self.query.clone());
                }
                if let Some(filter) = crate::library_filters::active(ui, &self.filter, navigating) {
                    self.query = filter.clone();
                    action = Action::Search(filter);
                }
                ui.collapsing("촬영 조건", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("촬영일");
                        ui.add(
                            crate::theme::field(egui::TextEdit::singleline(&mut self.query.date_from))
                                .desired_width(100.0)
                                .hint_text("YYYY-MM-DD"),
                        );
                        ui.label("~");
                        ui.add(
                            crate::theme::field(egui::TextEdit::singleline(&mut self.query.date_to))
                                .desired_width(100.0)
                                .hint_text("YYYY-MM-DD"),
                        );
                        ui.label("ISO");
                        ui.add(egui::DragValue::new(&mut self.query.iso_min).range(0..=u32::MAX));
                        ui.label("~");
                        ui.add(egui::DragValue::new(&mut self.query.iso_max).range(0..=u32::MAX));
                        ui.add(
                            crate::theme::field(egui::TextEdit::singleline(&mut self.query.lens))
                                .desired_width(150.0)
                                .hint_text("렌즈 이름"),
                        );
                        let mut label = self.query.label.clone().unwrap_or_default();
                        if ui
                            .add(
                                crate::theme::field(egui::TextEdit::singleline(&mut label))
                                    .desired_width(110.0)
                                    .hint_text("라벨 정확히"),
                            )
                            .changed()
                        {
                            self.query.label = (!label.is_empty()).then_some(label);
                        }
                    });
                    ui.weak("ISO 0: 제한 없음");
                });
                ui.separator();
                let layout = GridLayout::with_preferences(
                    ui.available_width() - ui.spacing().scroll.allocated_width(),
                    ui.spacing().item_spacing.x,
                    density,
                    details,
                );
                let columns = layout.columns;
                crate::workspace_keyboard::region(
                    ui,
                    "library-search",
                    egui::Rect::from_min_max(
                        ui.min_rect().min,
                        egui::pos2(ui.max_rect().right(), ui.cursor().top()),
                    ),
                );
                crate::workspace_keyboard::region(
                    ui,
                    "library-list",
                    egui::Rect::from_min_max(ui.cursor().min, ui.max_rect().max),
                );
                // 선택 작업 한 줄: 선택 수 · 현상 열기 · 비교 · 선택 메뉴 · 내보내기 | 목록 위치 · 페이지.
                let next = ui
                    .horizontal(|ui| {
                    ui.label(format!("선택 {}장", self.selected.len()))
                        .on_hover_text("선택한 사진이 일괄 보정·출력 대상입니다. 채택/거부 평가와 별개입니다. 클릭: 한 장 · Ctrl+클릭: 추가/해제 · Shift+클릭: 범위");
                    let first = self.photos.iter().find(|p| self.selected.contains(&p.id));
                    if !self.selected.is_empty() {
                    if ui
                        .add_enabled(
                            !busy && first.is_some(),
                            egui::Button::new("현상 열기"),
                        )
                        .on_hover_text(
                            "목록 순서의 첫 선택 사진을 현상에서 엽니다 · Enter/D",
                        )
                        .clicked()
                    {
                        action = Action::OpenPhoto(first.unwrap().id.clone());
                    }
                    if ui
                        .add_enabled(
                            !busy && worker.is_some() && self.photos.len() >= 2,
                            egui::Button::new("비교"),
                        )
                        .on_hover_text(
                            "선택한 두 장, 또는 현재 사진과 다음 사진을 나란히 비교합니다 · C",
                        )
                        .clicked()
                    {
                        open_compare = true;
                    }
                    }
                    ui.menu_button("선택 작업", |ui| {
                    for (mode, label) in [(0, "모두 선택 · Ctrl+A"), (1, "선택 해제 · Ctrl+D"), (2, "선택 반전 · Ctrl+I")] {
                        if ui
                            .add_enabled(
                                !busy && !self.query_pending && !self.photos.is_empty(),
                                egui::Button::new(label),
                            )
                            .clicked()
                        {
                            self.select_page(mode);
                            ui.close();
                        }
                    }
                    ui.separator();
                    let collections = self.sources.collections();
                    ui.add_enabled_ui(!busy && !selected.is_empty(), |ui| {
                        ui.menu_button("컬렉션에 추가", |ui| {
                            if collections.is_empty() {
                                ui.weak("왼쪽 컬렉션에서 새 컬렉션을 만드세요.");
                            }
                            for (id, name) in &collections {
                                if ui.button(name).clicked() {
                                    action =
                                        Action::Collection(crate::library::CollectionChange::Add {
                                            id: *id,
                                            photos: selected.clone(),
                                        });
                                    ui.close();
                                }
                            }
                        });
                    });
                    if let photo_catalog::Source::Collection(id) = self.filter.source
                        && ui
                            .add_enabled(
                                !busy && !selected.is_empty(),
                                egui::Button::new("컬렉션에서 빼기"),
                            )
                            .on_hover_text("사진과 보정은 카탈로그에 남습니다.")
                            .clicked()
                    {
                        action = Action::Collection(crate::library::CollectionChange::Remove {
                            id,
                            photos: selected.clone(),
                        });
                    }
                    if ui
                        .add_enabled(
                            !busy && self.keyboard.id.is_some(),
                            egui::Button::new("가상 사본 만들기"),
                        )
                        .on_hover_text("같은 원본으로 다른 보정을 따로 둡니다 · Ctrl+'")
                        .clicked()
                    {
                        action = Action::VirtualCopy;
                    }
                    if ui
                        .add_enabled(
                            !busy && !selected.is_empty(),
                            egui::Button::new("카탈로그에서 제거…"),
                        )
                        .on_hover_text("원본 파일과 XMP는 그대로 두고 카탈로그 기록만 지웁니다.")
                        .clicked()
                    {
                        self.remove_pending = Some(selected.clone());
                    }
                    });
                    if !self.selected.is_empty()
                        && crate::theme::primary(
                            ui,
                            &format!("선택 {}장 내보내기…", self.selected.len()),
                            !busy,
                        )
                        .clicked()
                    {
                        action = Action::ExportBatch;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // 결과가 목록 창 하나보다 많을 때만 창 이동을 보인다.
                        if self.total > u64::from(PAGE_SIZE) {
                            if ui
                                .add_enabled(
                                    u64::from(self.offset + PAGE_SIZE) < self.total,
                                    egui::Button::new(format!("다음 {PAGE_SIZE}장")),
                                )
                                .clicked()
                            {
                                action = Action::Page(self.offset.saturating_add(PAGE_SIZE));
                            }
                            if ui
                                .add_enabled(
                                    self.offset > 0,
                                    egui::Button::new(format!("이전 {PAGE_SIZE}장")),
                                )
                                .clicked()
                            {
                                action = Action::Page(self.offset.saturating_sub(PAGE_SIZE));
                            }
                        }
                        // 앞쪽 단추가 선택 수에 따라 나타나고 사라져도 초점 대상의 id가 바뀌지 않게 고정한다.
                        ui.scope_builder(
                            egui::UiBuilder::new().id("library-keyboard-control"),
                            |ui| self.keyboard_control(ui, busy, columns),
                        )
                        .inner
                    })
                    .inner
                    })
                    .inner;
                if !matches!(next, Action::None) {
                    action = next;
                }
                if self.importing || self.preparing {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if self.importing {
                            "사진 가져오는 중"
                        } else {
                            "썸네일 준비 중"
                        });
                        if ui.button("작업 취소").clicked() {
                            action = Action::CancelImport;
                        }
                    });
                }
                if let Some(checkpoint) = &self.resume_import
                    && !self.importing
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            crate::theme::ACCENT,
                            format!(
                                "중단된 가져오기 · 이전 시도 {}장 확인 · 실패 {}장",
                                checkpoint.processed, checkpoint.failed
                            ),
                        );
                        if ui
                            .add_enabled(!busy, egui::Button::new("가져오기 재개"))
                            .clicked()
                        {
                            action = Action::ResumeImport(checkpoint.root.clone());
                        }
                    });
                }
                for text in [&self.progress, &self.preparation_progress] {
                    if !text.is_empty() {
                        ui.add(egui::Label::new(text).truncate())
                            .on_hover_text(text);
                    }
                }
                if let Some(error) = &self.preparation_error {
                    crate::theme::error_text(ui, error);
                }
                if self.photos.is_empty() {
                    let (heading, hint) = self.empty_guidance();
                    crate::theme::empty_state(ui, heading, hint, |ui| {
                        if !has_search(&self.filter)
                            && crate::theme::primary(ui, "폴더 가져오기…", !busy && !self.importing)
                                .clicked()
                        {
                            action = Action::Import;
                        }
                    });
                }
                ui.add_space(crate::theme::SPACE_S);
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("library-grid")
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
                if self.keyboard.reveal
                    && let Some(index) = self
                        .photos
                        .iter()
                        .position(|p| Some(&p.id) == self.keyboard.id.as_ref())
                {
                    scroll = scroll.vertical_scroll_offset(
                        (index / columns) as f32
                            * (layout.row_height + ui.spacing().item_spacing.y),
                    );
                    self.keyboard.reveal = false;
                }
                let mut card_click = None;
                scroll.show_rows(
                    ui,
                    layout.row_height,
                    self.photos.len().div_ceil(columns),
                    |ui, rows| {
                        for row in rows {
                            ui.horizontal(|ui| {
                                for photo in self.photos.iter().skip(row * columns).take(columns) {
                                    visible.push((photo.id.clone(), photo.revision));
                                    ui.push_id(&photo.id, |ui| {
                                        ui.with_layout(
                                            egui::Layout::top_down(egui::Align::LEFT),
                                            |ui| {
                                                let selected = self.selected.contains(&photo.id);
                                                egui::Frame::new()
                                                    .fill(if selected {
                                                        crate::theme::SELECTED
                                                    } else {
                                                        crate::theme::PANEL
                                                    })
                                                    .stroke(egui::Stroke::new(
                                                        1.0_f32,
                                                        if current.as_ref() == Some(&photo.id)
                                                            || self.keyboard.id.as_ref()
                                                                == Some(&photo.id)
                                                        {
                                                            crate::theme::ACCENT
                                                        } else {
                                                            crate::theme::PANEL
                                                        },
                                                    ))
                                                    .corner_radius(crate::theme::RADIUS)
                                                    .inner_margin(CARD_MARGIN)
                                                    .show(ui, |ui| {
                                                        ui.set_width(layout.inner_width);
                                                        ui.set_min_height(layout.row_height - CARD_CHROME);
                                                        ui.horizontal(|ui| {
                                                            if current.as_ref() == Some(&photo.id) {
                                                                ui.colored_label(crate::theme::ACCENT, "현재");
                                                            }
                                                            // 파일 이름은 사진보다 눈에 덜 띄게 보조 글자로 둔다(Lightroom 격자 셀).
                                                            ui.add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(crate::grid::display_name(photo))
                                                                        .size(crate::theme::FONT_CAPTION)
                                                                        .color(crate::theme::MUTED),
                                                                )
                                                                .truncate(),
                                                            )
                                                            .on_hover_text(
                                                                photo.path.display().to_string(),
                                                            );
                                                        });
                                                        let response = match self
                                                            .textures
                                                            .get(&photo.id)
                                                            .map(|t| &t.pixels)
                                                        {
                                                            Some(Ok((texture, _))) => {
                                                                centered_thumbnail(
                                                                    ui,
                                                                    texture,
                                                                    navigating,
                                                                    egui::vec2(
                                                                        layout.inner_width,
                                                                        layout.image_height,
                                                                    ),
                                                                )
                                                            }
                                                            other => ui.add_enabled(
                                                                navigating,
                                                                egui::Button::new(
                                                                    if other.is_some() {
                                                                        "프리뷰 실패 · 두 번 클릭해 현상"
                                                                    } else {
                                                                        "준비 중 · 두 번 클릭해 현상"
                                                                    },
                                                                )
                                                                .min_size(egui::vec2(
                                                                    layout.inner_width,
                                                                    layout.image_height,
                                                                )),
                                                            ),
                                                        }.on_hover_text("한 번 클릭: 탐색 위치 선택 · 두 번 클릭/Enter: 현상 열기");
                                                        crate::badges::dim_rejected(
                                                            ui,
                                                            response.rect,
                                                            &photo.selection,
                                                        );
                                                        if response.has_focus() {
                                                            self.keyboard.id =
                                                                Some(photo.id.clone());
                                                            response.scroll_to_me(None);
                                                        }
                                                        if response.clicked() {
                                                            // Lightroom 선택: 클릭은 한 장, Ctrl+클릭은 추가/해제, Shift+클릭은 범위.
                                                            let modifiers = ui.input(|i| i.modifiers);
                                                            card_click =
                                                                Some((photo.id.clone(), modifiers));
                                                            if let Some(target) = crate::workspace_keyboard::target(ctx, "library-list") {
                                                                ctx.memory_mut(|m| m.request_focus(target));
                                                            }
                                                        }
                                                        if response.double_clicked() {
                                                            action = Action::OpenPhoto(
                                                                photo.id.clone(),
                                                            );
                                                        }
                                                        // 선별 배지: 값이 있을 때만 보이고 마우스를 올리면 빈 별·깃발을 흐리게 보인다.
                                                        let hovered = ui.rect_contains_pointer(ui.max_rect());
                                                        ui.horizontal(|ui| {
                                                            if let Some(click) = crate::badges::row(
                                                                ui,
                                                                &photo.selection,
                                                                hovered,
                                                                !busy,
                                                            ) {
                                                                let mut selection =
                                                                    photo.selection.clone();
                                                                if crate::badges::apply(
                                                                    &mut selection,
                                                                    click,
                                                                ) {
                                                                    action = Action::Select(
                                                                        Box::new(library_save(
                                                                            photo, selection,
                                                                        )),
                                                                    );
                                                                }
                                                            }
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                            // 작은 테두리 없는 메뉴로 두어 배지 줄 높이(18)를 늘리지 않는다.
                                                            let _ = egui::containers::menu::MenuButton::from_button(
                                                                egui::Button::new("···").frame(false).small(),
                                                            )
                                                            .ui(ui, |ui| {
                                                                ui.label(super::capture_text(
                                                                    photo.metadata.capture.as_ref(),
                                                                ));
                                                                ui.weak(format!(
                                                                    "{} · {}×{}",
                                                                    photo.metadata.model,
                                                                    photo.metadata.width,
                                                                    photo.metadata.height
                                                                ));
                                                                if ui
                                                                    .add_enabled(
                                                                        !busy,
                                                                        egui::Button::new(
                                                                            "미리보기",
                                                                        ),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    preview_photo =
                                                                        Some(photo.clone());
                                                                    ui.close();
                                                                }
                                                                if ui
                                                                    .add_enabled(
                                                                        !busy
                                                                            && !self.importing
                                                                            && !self.preparing,
                                                                        egui::Button::new(
                                                                            "재연결…",
                                                                        ),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    action = Action::Relink(
                                                                        Box::new(photo.clone()),
                                                                    );
                                                                    ui.close();
                                                                }
                                                                if ui
                                                                    .add_enabled(
                                                                        !busy,
                                                                        egui::Button::new(
                                                                            "XMP 검토",
                                                                        ),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    action = Action::ReviewXmp(
                                                                        photo.id.clone(),
                                                                    );
                                                                    ui.close();
                                                                }
                                                            });
                                                                },
                                                            );
                                                        });
                                                        // 경고는 썸네일 아래쪽에 겹쳐 그려 카드 높이를 늘리지 않는다.
                                                        if !photo.online {
                                                            card_warning(
                                                                ui,
                                                                response.rect,
                                                                "원본 미연결/변경",
                                                                None,
                                                            );
                                                        } else if let Some(warning) =
                                                            crate::theme::xmp_save_warning(
                                                                &photo.sync_state,
                                                            )
                                                        {
                                                            card_warning(
                                                                ui,
                                                                response.rect,
                                                                warning,
                                                                Some(crate::theme::xmp_save_help(photo)),
                                                            );
                                                        }
                                                        if details {
                                                            let camera = self
                                                                .textures
                                                                .get(&photo.id)
                                                                .and_then(|t| {
                                                                    t.pixels.as_ref().ok()
                                                                })
                                                                .map(|(_, camera)| *camera);
                                                            ui.weak(match camera {
                                                                Some(true) => "카메라 프리뷰",
                                                                Some(false)
                                                                    if photo.spec.is_neutral() =>
                                                                {
                                                                    "중립 RAW 현상"
                                                                }
                                                                Some(false) => {
                                                                    "현재 현상 · 보정 저장됨"
                                                                }
                                                                None => "프리뷰 준비/실패 확인",
                                                            });
                                                        }
                                                    });
                                            },
                                        );
                                    });
                                }
                            });
                        }
                    },
                );
                if let Some((id, modifiers)) = card_click {
                    self.click_select(&id, modifiers);
                }
            });
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("grid-density"), density);
            d.insert_temp(egui::Id::new("grid-details"), details);
        });
        self.set_visible(visible, worker);
        self.request_visible(worker);
        if let (Some(photo), Some(worker)) = (preview_photo, worker) {
            self.open_preview(photo, worker);
        }
        self.preview_ui(ctx, worker);
        // C: Lightroom 비교 보기.
        if !busy
            && !ctx.wants_keyboard_input()
            && crate::workspace_keyboard::pressed(ctx, egui::Key::C, egui::Modifiers::NONE)
        {
            open_compare = true;
        }
        if open_compare {
            self.open_compare(worker);
        }
        // N: Lightroom 선택 보기(두 장 이상 선택했을 때).
        if !busy
            && !ctx.wants_keyboard_input()
            && crate::workspace_keyboard::pressed(ctx, egui::Key::N, egui::Modifiers::NONE)
        {
            self.open_survey();
        }
        if let Some(next) = self.remove_confirm_ui(ctx, busy) {
            action = next;
        }
        if let Some(next) = self.rename_ui(ctx, busy) {
            action = next;
        }
        // F2: 커서 사진 이름 바꾸기 · Delete: 선택을 카탈로그에서 제거(확인 창).
        if !busy
            && !ctx.wants_keyboard_input()
            && self.rename.is_none()
            && self.remove_pending.is_none()
        {
            if crate::workspace_keyboard::pressed(ctx, egui::Key::F2, egui::Modifiers::NONE)
                && let Some(photo) = self
                    .keyboard
                    .id
                    .as_ref()
                    .and_then(|id| self.photos.iter().find(|p| &p.id == id))
            {
                let name = photo
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.rename = Some((photo.id.clone(), photo.path.clone(), name));
            } else if crate::workspace_keyboard::pressed(
                ctx,
                egui::Key::Delete,
                egui::Modifiers::NONE,
            ) && !self.selected.is_empty()
            {
                self.remove_pending = Some(
                    self.photos
                        .iter()
                        .filter(|p| self.selected.contains(&p.id))
                        .map(|p| p.id.clone())
                        .collect(),
                );
            }
        }
        action
    }

    /// 카탈로그 제거 확인 창. 무엇이 남고 무엇이 사라지는지 적고 명시적으로 누를 때만 요청한다.
    /// F2 이름 바꾸기 창. Enter로 바꾸고 Esc로 닫는다. 확장자는 바꾸지 않는다.
    fn rename_ui(&mut self, ctx: &egui::Context, busy: bool) -> Option<Action> {
        let (id, path, name) = self.rename.as_mut()?;
        let mut decision = None;
        let mut close = false;
        crate::theme::dialog("이름 바꾸기", crate::theme::DIALOG_S)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                crate::theme::caption(ui, path.display().to_string());
                let input = ui.add(
                    crate::theme::field(egui::TextEdit::singleline(name))
                        .desired_width(ui.available_width()),
                );
                if !input.has_focus() && !input.lost_focus() {
                    input.request_focus();
                }
                crate::theme::caption(
                    ui,
                    "같은 폴더 안에서 바꾸며 이름이 같은 XMP도 함께 바뀝니다. 확장자는 그대로 둡니다.",
                );
                crate::theme::footer(ui, |ui| {
                    let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (crate::theme::primary(ui, "바꾸기", !busy).clicked() || enter) && !busy {
                        decision = Some(Action::RenamePhoto {
                            id: id.clone(),
                            path: path.clone(),
                            name: name.clone(),
                        });
                    }
                    if crate::theme::button(ui, "취소").clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        close = true;
                    }
                });
            });
        if decision.is_some() || close {
            self.rename = None;
        }
        decision
    }

    fn remove_confirm_ui(&mut self, ctx: &egui::Context, busy: bool) -> Option<Action> {
        let count = self.remove_pending.as_ref()?.len();
        // 참: 카탈로그에서만 제거, 거짓: 취소. 휴지통은 따로 고른다.
        let mut decision = None;
        let mut to_trash = false;
        crate::theme::dialog("카탈로그에서 제거", crate::theme::DIALOG_M)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!("선택한 {count}장을 카탈로그에서 제거합니다."));
                ui.label("남는 것: 원본 RAW 파일과 XMP sidecar(디스크에서 지우지 않음).");
                ui.label("사라지는 것: 카탈로그의 보정·별점·플래그·라벨, 편집 이력, 컬렉션 구성.");
                ui.label("마스터 사진을 제거하면 그 가상 사본도 함께 제거합니다.");
                ui.weak("같은 폴더를 다시 가져오면 XMP에 동기화된 보정·선별은 되살아나지만 편집 이력은 돌아오지 않습니다.");
                // 되돌릴 수 없는 동작은 위험 단추로, 취소는 그 왼쪽에 둔다.
                crate::theme::footer(ui, |ui| {
                    if crate::theme::danger(ui, &format!("{count}장 제거"), !busy).clicked() {
                        decision = Some(true);
                    }
                    if crate::theme::danger(ui, "디스크에서 삭제…", !busy)
                        .on_hover_text("원본과 XMP sidecar를 휴지통으로 보내고 카탈로그에서 제거합니다. 휴지통에서 복원할 수 있습니다")
                        .clicked()
                    {
                        to_trash = true;
                    }
                    if crate::theme::button(ui, "취소").clicked() {
                        decision = Some(false);
                    }
                });
            });
        if to_trash {
            self.trash_confirm = true;
        }
        if self.trash_confirm {
            let mut answer = None;
            crate::theme::dialog("디스크에서 삭제", crate::theme::DIALOG_S)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 40.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "선택한 {count}장의 원본 파일과 XMP sidecar를 휴지통으로 보냅니다."
                    ));
                    ui.label("카탈로그의 보정·선별·편집 이력·컬렉션 구성도 함께 사라집니다.");
                    ui.label("가상 사본은 카탈로그에서만 제거합니다(원본은 마스터의 것).");
                    crate::theme::caption(
                        ui,
                        "휴지통에서 파일을 복원한 뒤 다시 가져오면 XMP에 동기화된 보정은 되살아납니다.",
                    );
                    crate::theme::footer(ui, |ui| {
                        if crate::theme::danger(ui, &format!("{count}장 휴지통으로"), !busy).clicked() {
                            answer = Some(true);
                        }
                        if crate::theme::button(ui, "돌아가기").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            match answer {
                Some(true) => {
                    self.trash_confirm = false;
                    return self.remove_pending.take().map(Action::TrashPhotos);
                }
                Some(false) => self.trash_confirm = false,
                None => {}
            }
        }
        match decision {
            Some(true) => self.remove_pending.take().map(Action::RemovePhotos),
            Some(false) => {
                self.remove_pending = None;
                self.trash_confirm = false;
                None
            }
            None => None,
        }
    }

    /// 가져오기·검색·빈 페이지를 구분해 실제로 가능한 다음 행동을 안내한다.
    fn empty_guidance(&self) -> (&'static str, &'static str) {
        if self.importing {
            (
                "사진을 가져오고 있습니다",
                "목록이 나타나면 사진을 눌러 보정하세요. 작업 취소로 가져오기를 멈출 수 있습니다.",
            )
        } else if has_search(&self.filter) {
            (
                "검색 결과가 없습니다",
                "검색 조건 지우기로 전체 목록을 보거나 검색 조건을 바꾸세요.",
            )
        } else if self.filter.source != photo_catalog::Source::All && self.total == 0 {
            (
                "이 범위에 사진이 없습니다",
                "왼쪽 라이브러리에서 모든 사진이나 다른 가져오기·폴더·컬렉션을 고르세요.",
            )
        } else if self.total > 0 {
            (
                "이 페이지에 사진이 없습니다",
                "이전 목록 창으로 돌아가 사진을 선택하세요.",
            )
        } else {
            (
                "사진으로 작업을 시작하세요",
                "폴더 가져오기 → 사진 클릭·보정 → 내보내기. RAW 사진을 창에 끌어다 놓아도 됩니다.",
            )
        }
    }

    /// 현재 페이지 순서로만 이동한다. 목록 밖 사진/페이지 경계에서 임의 사진을 열지 않는다.
    pub fn adjacent_id(&self, id: &PhotoId, delta: i32) -> Option<PhotoId> {
        let index = self.photos.iter().position(|p| &p.id == id)?;
        let next = index.checked_add_signed(delta as isize)?;
        self.photos.get(next).map(|p| p.id.clone())
    }

    /// 현상 중에도 사진 이동과 현재 사진 표시를 유지하고 가시 썸네일만 요청한다.
    pub fn filmstrip(
        &mut self,
        ctx: &egui::Context,
        worker: Option<&Worker>,
        busy: bool,
        current: Option<&PhotoId>,
    ) -> Action {
        if !self.loupe && (self.preview.is_some() || self.comparing()) {
            self.suspend(worker);
        }
        let navigating = !busy || crate::source_navigation::enabled(ctx);
        let mut action = Action::None;
        let mut visible = Vec::new();
        let focus_id = egui::Id::new("filmstrip-current");
        let focus = current.map(|p| p.as_str().to_owned());
        let changed = ctx.data(|d| d.get_temp::<Option<String>>(focus_id).flatten()) != focus;
        egui::TopBottomPanel::bottom("filmstrip")
            .exact_height(FILMSTRIP_HEIGHT)
            .frame(crate::theme::toolbar_frame())
            .show(ctx, |ui| {
                crate::workspace_keyboard::region(ui, "filmstrip-list", ui.max_rect());
                ui.horizontal(|ui| {
                    for (delta, label) in [(-1, "‹"), (1, "›")] {
                        let path = current.and_then(|id| self.adjacent_id(id, delta));
                        if ui
                            .add_enabled(navigating && path.is_some(), egui::Button::new(label))
                            .on_hover_text(if delta < 0 {
                                "이전 사진 · ←"
                            } else {
                                "다음 사진 · →"
                            })
                            .clicked()
                        {
                            action = Action::OpenPhoto(path.unwrap());
                        }
                    }
                    let focused = crate::workspace_keyboard::target(ctx, "filmstrip-list")
                        .is_some_and(|id| ctx.memory(|m| m.has_focus(id)));
                    if focused && navigating {
                        for (key, delta) in [(egui::Key::ArrowLeft, -1), (egui::Key::ArrowRight, 1)]
                        {
                            if crate::workspace_keyboard::pressed(ctx, key, egui::Modifiers::NONE) {
                                action = Action::Navigate(delta);
                            }
                        }
                    }
                    // 장수 표시는 키보드 영역(Ctrl+F6)의 초점 대상도 겸한다. 테두리 없이 작게 둔다.
                    let count = if self.selected.len() > 1 {
                        format!("{}장 · 선택 {}장", self.photos.len(), self.selected.len())
                    } else {
                        format!("{}장", self.photos.len())
                    };
                    let control = ui
                        .add_enabled(
                            navigating && current.is_some(),
                            egui::Button::new(
                                egui::RichText::new(count).color(crate::theme::MUTED),
                            )
                            .frame(false),
                        )
                        .on_hover_text("사진 목록 · 눌러서 ←/→로 이동 · 사진 전환 전 자동 저장");
                    crate::workspace_keyboard::apply(&control, "filmstrip-list");
                    crate::workspace_keyboard::lock_arrows(&control);
                    if control.clicked() {
                        control.request_focus();
                    }
                });
                // 필름스트립 위에서는 일반 세로 휠도 사진 목록의 가로 이동에 쓴다.
                ui.style_mut().always_scroll_the_only_direction = true;
                // 보이는 칸만 그린다(가상화). 칸 폭이 고정이라 스크롤 위치로 범위를 바로 구한다.
                const CELL: f32 = 128.0;
                let step = CELL + ui.spacing().item_spacing.x;
                let count = self.photos.len();
                let view_width = ui.available_width();
                let mut area = egui::ScrollArea::horizontal().id_salt("filmstrip-scroll");
                if changed
                    && let Some(index) =
                        current.and_then(|id| self.photos.iter().position(|p| &p.id == id))
                {
                    area = area.horizontal_scroll_offset(
                        (index as f32 * step + CELL / 2.0 - view_width / 2.0).max(0.0),
                    );
                }
                let photos = std::mem::take(&mut self.photos);
                let mut clicked_selection = None;
                area.show_viewport(ui, |ui, viewport| {
                    let height = ui.available_height();
                    ui.set_width((count as f32 * step - ui.spacing().item_spacing.x).max(0.0));
                    ui.set_height(height);
                    // 별 줄(18)과 간격을 뺀 높이를 모두 썸네일에 준다. 파일명은 툴팁으로 본다.
                    let thumb = egui::vec2(CELL, (height - 22.0).clamp(40.0, 110.0));
                    let origin = ui.min_rect().min;
                    let first = ((viewport.min.x / step).floor().max(0.0)) as usize;
                    let last = ((viewport.max.x / step).ceil() as usize + 1).min(count);
                    for (index, photo) in photos.iter().enumerate().take(last).skip(first) {
                        let cell = egui::Rect::from_min_size(
                            origin + egui::vec2(index as f32 * step, 0.0),
                            egui::vec2(CELL, height),
                        );
                        let response = ui
                            .scope_builder(egui::UiBuilder::new().max_rect(cell), |ui| {
                                ui.push_id(&photo.id, |ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width(CELL);
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        ui.spacing_mut().interact_size.y = 18.0;
                                        ui.horizontal(|ui| {
                                            // Lightroom 필름스트립처럼 값이 있을 때만 별·깃발·색 라벨을 보인다.
                                            let hovered = ui.rect_contains_pointer(ui.max_rect());
                                            if let Some(click) = crate::badges::row(
                                                ui,
                                                &photo.selection,
                                                hovered,
                                                !busy,
                                            ) {
                                                let mut selection = photo.selection.clone();
                                                if crate::badges::apply(&mut selection, click) {
                                                    action = Action::Select(Box::new(
                                                        library_save(photo, selection),
                                                    ));
                                                }
                                            }
                                        });
                                        let current = current == Some(&photo.id);
                                        let response =
                                            match self.textures.get(&photo.id).map(|t| &t.pixels) {
                                                Some(Ok((texture, _))) => filmstrip_thumbnail(
                                                    ui, texture, navigating, current, thumb,
                                                ),
                                                other => ui.add_enabled(
                                                    navigating,
                                                    egui::Button::new(if other.is_some() {
                                                        "프리뷰 실패"
                                                    } else {
                                                        "준비 중"
                                                    })
                                                    .min_size(thumb)
                                                    .selected(current)
                                                    .fill(crate::theme::CANVAS)
                                                    .corner_radius(2)
                                                    .stroke(egui::Stroke::new(
                                                        if current { 2.0_f32 } else { 1.0_f32 },
                                                        if current {
                                                            crate::theme::ACCENT
                                                        } else {
                                                            crate::theme::BORDER
                                                        },
                                                    )),
                                                ),
                                            }
                                            .on_hover_text(format!(
                                                "{}\n{}",
                                                crate::grid::display_name(photo),
                                                photo.path.display()
                                            ));
                                        crate::badges::dim_rejected(
                                            ui,
                                            response.rect,
                                            &photo.selection,
                                        );
                                        response
                                    })
                                    .inner
                                })
                                .inner
                            })
                            .inner;
                        if response.rect.intersects(ui.clip_rect()) {
                            visible.push((photo.id.clone(), photo.revision));
                        }
                        if response.has_focus() {
                            response.scroll_to_me(None);
                        }
                        response.context_menu(|ui| {
                            if ui.button("참조 사진으로 보기 · Shift+R").clicked() {
                                action = Action::SetReference(photo.id.clone());
                                ui.close();
                            }
                        });
                        if response.clicked() {
                            // 클릭은 그 사진을 연다(선택도 그 한 장). Ctrl/Shift+클릭은 열지 않고 선택만 바꾼다.
                            let modifiers = ui.input(|i| i.modifiers);
                            if modifiers.command || modifiers.shift {
                                clicked_selection = Some((photo.id.clone(), modifiers));
                            } else {
                                clicked_selection = Some((photo.id.clone(), egui::Modifiers::NONE));
                                action = Action::OpenPhoto(photo.id.clone());
                            }
                        }
                    }
                });
                self.photos = photos;
                if let Some((id, modifiers)) = clicked_selection {
                    self.click_select(&id, modifiers);
                }
            });
        ctx.data_mut(|d| d.insert_temp(focus_id, focus));
        self.set_visible(visible, worker);
        self.request_visible(worker);
        action
    }

    /// 이미 받은/요청한 버전은 재요청하지 않으며 라이브러리와 사진 이동 영역이 큐를 공유한다.
    fn request_visible(&mut self, worker: Option<&Worker>) {
        if let Some(worker) = worker {
            for photo in &self.photos {
                if self.visible.contains(&(photo.id.clone(), photo.revision))
                    && !self.textures.contains_key(&photo.id)
                    && !self.requested.contains_key(&photo.id)
                    && worker.thumbnail(photo.clone())
                {
                    self.requested.insert(photo.id.clone(), photo.revision);
                }
            }
            let visible_indices: Vec<_> = self
                .photos
                .iter()
                .enumerate()
                .filter(|(_, photo)| self.visible.contains(&(photo.id.clone(), photo.revision)))
                .map(|(index, _)| index)
                .collect();
            if let (Some(first), Some(last)) = (visible_indices.first(), visible_indices.last()) {
                let start = first.saturating_sub(4);
                let end = (*last + 5).min(self.photos.len());
                for photo in &self.photos[start..end] {
                    if !self.visible.contains(&(photo.id.clone(), photo.revision))
                        && !self.warming.contains_key(&photo.id)
                        && worker.warm_thumbnail(photo.clone())
                    {
                        self.warming.insert(photo.id.clone(), photo.revision);
                    }
                }
            }
        }
    }

    /// 가시 ID/편집 버전 변화만 새 세대로 만든다. 같은 프레임의 중복 요청을 피한다.
    fn set_visible(&mut self, visible: Vec<(PhotoId, i64)>, worker: Option<&Worker>) {
        if self.visible != visible {
            if let Some(worker) = worker {
                worker.invalidate_thumbnails();
            }
            self.requested.clear();
            self.warming.clear();
            self.textures
                .retain(|id, thumb| visible.contains(&(id.clone(), thumb.revision)));
            self.visible = visible;
        }
    }

    /// 현상 화면으로 전환하면 숨겨진 그리드와 프리뷰 요청을 취소한다.
    pub fn suspend(&mut self, worker: Option<&Worker>) {
        if self.comparison.take().is_some()
            && let Some(worker) = worker
        {
            worker.cancel_preview();
        }
        self.set_visible(Vec::new(), worker);
        if self.preview.take().is_some()
            && let Some(worker) = worker
        {
            worker.cancel_preview();
        }
    }

    /// 두 사진 모달이 배경 입력을 막아야 하는지 알린다.
    pub fn comparing(&self) -> bool {
        self.comparison.is_some()
    }

    /// 새 요청은 이전 프리뷰 텍스처를 즉시 해제하고 준비/오류 상태를 표시한다.
    fn open_preview(&mut self, photo: Photo, worker: &Worker) {
        let result = worker.preview(photo.clone());
        self.preview = Some(Preview {
            id: photo.id,
            revision: photo.revision,
            generation: result.as_ref().copied().unwrap_or(0),
            title: photo
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            image: result.err().map(Err),
            lease: None,
        });
    }

    /// 닫히거나 교체된 요청은 큰 텍스처를 업로드하기 전에 버린다.
    pub fn preview_result(
        &mut self,
        ctx: &egui::Context,
        request: super::library::ImageRequest,
        result: Result<photo_catalog::cache::Image, String>,
    ) {
        if let Some(compare) = self.comparison.as_mut() {
            compare.result(ctx, &request, result);
            return;
        }
        let Some(preview) = self.preview.as_mut().filter(|p| {
            p.id == request.photo.id
                && p.revision == request.photo.revision
                && p.generation == request.generation
        }) else {
            return;
        };
        // 이전 텍스처를 먼저 놓아 교체 중 두 장이 동시에 예약되지 않게 한다.
        preview.image = None;
        preview.lease = None;
        let mut lease = None;
        preview.image = Some(result.and_then(|image| {
            lease = Some(texture_lease(image.width, image.height)?);
            let pixels = egui::ColorImage::from_rgba_unmultiplied(
                [image.width as usize, image.height as usize],
                &image.rgba,
            );
            Ok((
                ctx.load_texture("library-preview", pixels, egui::TextureOptions::LINEAR),
                image.camera,
            ))
        }));
        preview.lease = lease;
    }

    /// 종횡비를 유지하는 읽기 전용 프리뷰. 편집 화면/내보내기와 별도다.
    fn preview_ui(&mut self, ctx: &egui::Context, worker: Option<&Worker>) {
        let Some(preview) = &self.preview else {
            return;
        };
        let mut open = true;
        crate::theme::dialog(
            &format!("미리보기 · {}", preview.title),
            crate::theme::DIALOG_M,
        )
        .id(egui::Id::new("library-preview-window"))
        .open(&mut open)
        .default_size(egui::vec2(900.0, 650.0))
        .show(ctx, |ui| match &preview.image {
            None => {
                ui.spinner();
                ui.label("미리보기 준비 중…");
            }
            Some(Err(error)) => {
                ui.label(error);
            }
            Some(Ok((texture, camera))) => {
                ui.label(if *camera {
                    "카메라 프리뷰"
                } else {
                    "저장된 보정 결과"
                });
                ui.add(
                    egui::Image::from_texture(texture)
                        .max_size(ui.available_size())
                        .shrink_to_fit(),
                );
            }
        });
        if !open {
            self.preview = None;
            if let Some(worker) = worker {
                worker.cancel_preview();
            }
        }
    }
}

/// 이 폭(논리 px) 이상인 창에서만 소스 패널을 기본으로 연다.
const SOURCES_AUTO_WIDTH: f32 = 1000.0;

impl Grid {
    /// 사용자가 고르지 않았으면 창 폭 기준 기본값을 쓰는 실제 소스 패널 표시 상태다.
    pub fn sources_visible(&self, ctx: &egui::Context) -> bool {
        self.sources_open
            .unwrap_or(ctx.content_rect().width() >= SOURCES_AUTO_WIDTH)
    }
}

/// 카드 안쪽 여백.
const CARD_MARGIN: i8 = 6;
/// 카드 테두리(1)와 안쪽 여백의 양쪽 합.
const CARD_CHROME: f32 = CARD_MARGIN as f32 * 2.0 + 2.0;

/// 썸네일 밖 카드 높이: 이름 줄 · 배지 줄 · 여백. 자세히 보기는 한 줄을 더한다.
fn card_extra(details: bool) -> f32 {
    if details { 86.0 } else { 66.0 }
}

/// 썸네일 아래쪽에 경고 띠를 겹쳐 그린다. 도움말이 있으면 마우스를 올려 읽는다.
fn card_warning(ui: &mut egui::Ui, image: egui::Rect, text: &str, help: Option<String>) {
    let band = egui::Rect::from_min_max(
        egui::pos2(image.left(), (image.bottom() - 22.0).max(image.top())),
        image.right_bottom(),
    );
    ui.painter()
        .rect_filled(band, 0.0, crate::theme::CANVAS.gamma_multiply(0.85));
    let galley = ui.painter().layout(
        text.to_owned(),
        egui::FontId::proportional(12.0),
        crate::theme::ERROR,
        band.width() - 8.0,
    );
    ui.painter().galley(
        egui::pos2(band.left() + 4.0, band.center().y - galley.size().y / 2.0),
        galley,
        crate::theme::ERROR,
    );
    if let Some(help) = help {
        ui.interact(band, ui.id().with("card-warning"), egui::Sense::hover())
            .on_hover_text(help);
    }
}

/// 스크롤 트랙을 제외한 폭을 카드에 균등 배분하고 가상화 높이를 함께 계산한다.
struct GridLayout {
    columns: usize,
    inner_width: f32,
    image_height: f32,
    row_height: f32,
}

/// 목록에 보일 이름: 파일 이름, 가상 사본이면 사본 이름을 붙인다(Lightroom 페이지 접힘 표시 대신).
pub fn display_name(photo: &Photo) -> String {
    let name = photo.path.file_name().unwrap_or_default().to_string_lossy();
    if photo.master.is_some() {
        format!("{name} · {}", photo.copy_name)
    } else {
        name.into_owned()
    }
}

impl GridLayout {
    /// 최소 카드 폭을 기준으로 열 수를 정한 다음 남는 폭을 사진 영역에 배분한다.
    #[cfg(test)]
    fn new(width: f32, gap: f32) -> Self {
        Self::with_preferences(width, gap, 1, true)
    }

    /// 사진 크기와 정보량에 맞는 열/가상 행을 한 번에 계산한다.
    fn with_preferences(width: f32, gap: f32, density: u8, details: bool) -> Self {
        let minimum = [180.0, 216.0, 300.0][density.min(2) as usize];
        let columns = ((width + gap) / (minimum + gap)).floor().max(1.0) as usize;
        let inner_width =
            ((width - gap * (columns - 1) as f32) / columns as f32 - CARD_CHROME).max(1.0);
        // 3:2 사진이 칸을 거의 채우는 비율. 이름 줄·배지 줄만 남겨 빈 공간을 줄인다.
        let image_height = inner_width * 2.0 / 3.0;
        Self {
            columns,
            inner_width,
            image_height,
            row_height: image_height + card_extra(details),
        }
    }
}

/// 검색 조건 해제는 적용된 정렬 방향과 라이브러리 범위를 유지하고 검색 필드만 초기화한다.
fn cleared_search(filter: &Filter) -> Filter {
    Filter {
        sort: filter.sort,
        descending: filter.descending,
        source: filter.source.clone(),
        ..Default::default()
    }
}

/// 정렬만 바꾼 빈 카탈로그를 검색 결과 없음으로 오인하지 않는다.
fn has_search(filter: &Filter) -> bool {
    *filter != cleared_search(filter)
}

/// 현상 화면을 열지 않고 선별 값을 바꾸는 요청 스냅숏을 만든다.
pub(crate) fn library_save(
    photo: &Photo,
    selection: photo_catalog::Selection,
) -> super::library::Save {
    super::library::Save {
        journal: None,
        operation: None,
        photo: photo.clone(),
        spec: photo.spec,
        selection,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::{Catalog, PhotoMetadata};

    /// 100장 페이지와 다음 페이지용 ID를 실제 임시 카탈로그에서 만든다.
    fn photos() -> (tempfile::TempDir, Vec<Photo>) {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        for index in 0..101 {
            let path = dir.path().join(format!("IMG_{index:03}.RAW"));
            std::fs::write(&path, b"fixture").unwrap();
            catalog.register(&path, &PhotoMetadata::default()).unwrap();
        }
        (dir, catalog.list(0, 101).unwrap())
    }

    /// 페이지 밖 텍스처는 해제하고 늦게 온 결과를 다시 올리지 않는다.
    #[test]
    fn page_change_evicts_textures_and_discards_stale_results() {
        let (_dir, photos) = photos();
        let mut grid = Grid::default();
        grid.page(0, 101, photos[..100].to_vec());
        let ctx = egui::Context::default();
        let id = photos[0].id.clone();
        grid.thumbnail(
            &ctx,
            id.clone(),
            photos[0].revision,
            Ok((
                Pixels {
                    width: 1,
                    height: 1,
                    rgba: vec![255, 0, 0, 255],
                },
                true,
            )),
        );
        assert_eq!(grid.textures.len(), 1);
        grid.page(100, 101, photos[100..].to_vec());
        assert!(grid.textures.is_empty());
        grid.thumbnail(&ctx, id, photos[0].revision, Err("late result".into()));
        assert!(grid.textures.is_empty());
    }

    /// 이전 편집의 늦은 썸네일이 새 편집의 텍스처나 요청을 지우지 못한다.
    #[test]
    fn old_thumbnail_revision_cannot_replace_new_edit() {
        let (_dir, photos) = photos();
        let mut grid = Grid::default();
        let mut newer = photos[0].clone();
        newer.revision += 1;
        grid.page(0, 1, vec![newer.clone()]);
        grid.requested.insert(newer.id.clone(), newer.revision);
        let ctx = egui::Context::default();
        grid.thumbnail(
            &ctx,
            newer.id.clone(),
            photos[0].revision,
            Err("stale".into()),
        );
        assert!(grid.textures.is_empty());
        assert_eq!(grid.requested.get(&newer.id), Some(&newer.revision));
    }

    /// 교체·닫힌 큰 프리뷰와 이전 편집 결과는 GPU 텍스처로 업로드하지 않는다.
    #[test]
    fn late_preview_cannot_replace_current_or_closed_view() {
        let (_dir, photos) = photos();
        let photo = photos[0].clone();
        let mut grid = Grid {
            preview: Some(Preview {
                id: photo.id.clone(),
                revision: photo.revision,
                generation: 2,
                title: "test".into(),
                image: None,
                lease: None,
            }),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        grid.preview_result(
            &ctx,
            super::super::library::ImageRequest {
                photo: photo.clone(),
                generation: 1,
                deliver: true,
                render: false,
            },
            Err("stale".into()),
        );
        assert!(grid.preview.as_ref().unwrap().image.is_none());
        grid.preview_result(
            &ctx,
            super::super::library::ImageRequest {
                photo: photo.clone(),
                generation: 2,
                deliver: true,
                render: false,
            },
            Ok(photo_catalog::cache::Image {
                width: 2,
                height: 1,
                rgba: vec![100; 8],
                camera: true,
            }),
        );
        assert!(matches!(grid.preview.as_ref().unwrap().image, Some(Ok(_))));
        let mut newer = photo.clone();
        newer.revision += 1;
        grid.saved(&newer);
        assert!(grid.preview.is_none());
        grid.preview_result(
            &ctx,
            super::super::library::ImageRequest {
                photo,
                generation: 2,
                deliver: true,
                render: false,
            },
            Err("closed".into()),
        );
        assert!(grid.preview.is_none());
    }

    /// 그리기 명령 안의 파일명 수를 세어 숨겨진 행까지 구성하지 않았는지 확인한다.
    fn filename_count(shape: &egui::epaint::Shape) -> usize {
        match shape {
            egui::epaint::Shape::Text(text) => usize::from(text.galley.text().starts_with("IMG_")),
            egui::epaint::Shape::Vec(shapes) => shapes.iter().map(filename_count).sum(),
            _ => 0,
        }
    }

    /// 시작 목록을 기다리는 동안 진행 상태와 입력 가능한 검색 화면을 함께 구성한다.
    #[test]
    fn startup_page_progress_does_not_replace_library_controls() {
        let mut grid = Grid::default();
        let ctx = egui::Context::default();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                grid.ui(ctx, None, false);
            },
        );
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|text| text == "목록 조회 중 · 입력 가능"));
        assert!(
            !texts.iter().any(|text| text == "검색 적용"),
            "필터는 즉시 반영하므로 적용 버튼이 없다"
        );
        grid.page(0, 0, Vec::new());
        assert!(!grid.query_pending);
    }

    /// 실제 텍스처가 있는 화면에서도 100개 카드 전체가 아닌 보이는 행만 구성한다.
    #[test]
    fn headless_grid_renders_real_texture_and_virtualizes_rows() {
        let (_dir, photos) = photos();
        let mut grid = Grid::default();
        grid.page(0, 101, photos[..100].to_vec());
        let ctx = egui::Context::default();
        grid.thumbnail(
            &ctx,
            photos[0].id.clone(),
            photos[0].revision,
            Ok((
                Pixels {
                    width: 2,
                    height: 1,
                    rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
                },
                true,
            )),
        );
        grid.thumbnail(
            &ctx,
            photos[99].id.clone(),
            photos[99].revision,
            Ok((
                Pixels {
                    width: 2,
                    height: 1,
                    rgba: vec![0, 255, 0, 255, 0, 0, 0, 255],
                },
                true,
            )),
        );
        grid.selected.insert(photos[99].id.clone());
        // 원본 종류 글자는 "사진 정보 자세히"에서만 보인다(기본 카드는 배지만).
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("grid-details"), true));
        let mut count = 0;
        for _ in 0..2 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    grid.ui(ctx, None, false);
                },
            );
            assert!(output.shapes.iter().any(|shape|matches!(&shape.shape,egui::epaint::Shape::Text(t) if t.galley.text()=="카메라 프리뷰")),"카메라 프리뷰를 중립 RAW 현상과 구분한다");
            count = output
                .shapes
                .iter()
                .map(|shape| filename_count(&shape.shape))
                .sum();
        }
        assert!(count > 0 && count < 30, "구성한 카드 수: {count}");
        assert_eq!(grid.textures.len(), 1, "가시 범위 밖 텍스처 즉시 해제");
        assert!(
            grid.selected.contains(&photos[99].id),
            "가상화가 안정 ID 선택을 지우면 안 됨"
        );
    }

    /// 제한 검색을 지우면 진입 전 페이지를 복원하고 검색끼리 바꾸면 첫 페이지를 쓴다.
    #[test]
    fn clearing_filters_restores_unfiltered_page_position() {
        let mut grid = Grid {
            offset: 700,
            ..Default::default()
        };
        let filtered = Filter {
            rating_min: 3,
            ..Default::default()
        };
        assert_eq!(grid.search_offset(&filtered), 0);
        grid.filter = filtered;
        grid.offset = 0;
        assert_eq!(grid.search_offset(&Filter::default()), 700);
        grid.filter = Filter {
            text: "first".into(),
            ..Default::default()
        };
        assert_eq!(
            grid.search_offset(&Filter {
                text: "second".into(),
                ..Default::default()
            }),
            0
        );
    }
    /// 필터 바는 적용 버튼 없이 조건이 바뀐 첫 프레임에 촬영정보·선별 조건을 함께 전달한다.
    /// 조회 중에는 기다렸다가 끝난 뒤 반영한다. 색 라벨 칩은 누르면 그 색만 거른다.
    #[test]
    fn filter_bar_applies_changes_immediately() {
        let mut grid = Grid {
            query: Filter {
                sort: SortKey::Rating,
                descending: true,
                date_from: "2024-02-29".into(),
                iso_min: 400,
                lens: "Prime".into(),
                label: Some("검토".into()),
                rating_min: 3,
                ..Default::default()
            },
            ..Default::default()
        };
        let expected = grid.query.clone();
        let ctx = egui::Context::default();
        let frame = |grid: &mut Grid, events: Vec<egui::Event>| {
            let mut action = Action::None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 700.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| action = grid.ui(ctx, None, false),
            );
            (action, output)
        };
        assert!(grid.query_pending, "시작 조회 중");
        assert!(
            matches!(frame(&mut grid, vec![]).0, Action::None),
            "조회 중에는 기다린다"
        );
        grid.query_pending = false;
        let (action, output) = frame(&mut grid, vec![]);
        let Action::Search(actual) = action else {
            panic!("검색 동작 누락: {action:?}");
        };
        assert_eq!(actual, expected);
        grid.filter = actual;
        // 빨강 칩(첫 번째 색 칸)을 누르면 빨강만 거른다.
        let chip = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Rect(r) if r.fill == crate::badges::COLOR_LABELS[0].2 => {
                    Some(r.rect.center())
                }
                _ => None,
            })
            .expect("빨강 칩");
        let mut last = Action::None;
        for pressed in [true, false] {
            last = frame(
                &mut grid,
                vec![
                    egui::Event::PointerMoved(chip),
                    egui::Event::PointerButton {
                        pos: chip,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .0;
        }
        assert!(matches!(last, Action::Search(f) if f.label.as_deref() == Some("Red")));
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::*;

    /// 가로·세로 프리뷰가 선택 테두리를 포함한 하단 목록 버튼의 정중앙에 그려진다.
    #[test]
    fn filmstrip_preview_is_centered_for_both_orientations() {
        for (width, height) in [(300, 100), (100, 300)] {
            for selected in [false, true] {
                let ctx = egui::Context::default();
                crate::theme::install(&ctx);
                let texture = ctx.load_texture(
                    "filmstrip-center-test",
                    egui::ColorImage::new(
                        [width, height],
                        vec![egui::Color32::WHITE; width * height],
                    ),
                    egui::TextureOptions::LINEAR,
                );
                let mut button_rect = egui::Rect::NOTHING;
                let output = ctx.run(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        button_rect = filmstrip_thumbnail(
                            ui,
                            &texture,
                            true,
                            selected,
                            egui::vec2(128.0, 88.0),
                        )
                        .rect;
                    });
                });
                let image = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Rect(rect) if rect.fill_texture_id() == texture.id() => {
                            Some(rect.rect)
                        }
                        _ => None,
                    })
                    .expect("하단 목록 프리뷰 텍스처가 그려져야 한다");
                assert!((image.center() - button_rect.center()).length() < 0.1);
                assert!(image.width() > 0.0 && image.height() > 0.0);
                assert!(image.width() <= 122.0 && image.height() <= 82.0);
                assert_eq!(button_rect.size(), egui::vec2(128.0, 88.0));
            }
        }
    }

    /// 하단 목록 위의 세로 휠 입력이 사진 타일을 가로로 이동시킨다.
    #[test]
    fn filmstrip_vertical_wheel_scrolls_photos_horizontally() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..12 {
            let path = dir.path().join(format!("wheel_{i:02}.raw"));
            std::fs::write(&path, b"raw").unwrap();
            grid.photos
                .push(catalog.register(&path, &Default::default()).unwrap());
        }
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut first_x = None;
        for frame in 0..4 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events: if frame == 2 {
                        vec![
                            egui::Event::PointerMoved(egui::pos2(350.0, 530.0)),
                            egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: egui::vec2(0.0, -120.0),
                                modifiers: egui::Modifiers::NONE,
                            },
                        ]
                    } else {
                        vec![]
                    },
                    ..Default::default()
                },
                |ctx| {
                    grid.filmstrip(ctx, None, false, None);
                },
            );
            let x = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == "준비 중" => {
                        Some(text.pos.x)
                    }
                    _ => None,
                })
                .next()
                .unwrap();
            if frame == 1 {
                first_x = Some(x);
            } else if frame == 3 {
                assert!(x < first_x.unwrap() - 30.0, "휠 뒤 첫 타일 위치: {x}");
            }
        }
    }

    /// 긴 한글 이름·로딩/실패가 타일 폭을 바꾸지 않고 실제 클릭은 해당 사진을 연다.
    #[test]
    fn filmstrip_long_names_keep_tiles_aligned_and_clickable() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..6 {
            let path = dir.path().join(format!(
                "여행_아주_긴_사진_파일명_{}_{i}.raw",
                "한글".repeat(20)
            ));
            std::fs::write(&path, b"raw").unwrap();
            grid.photos
                .push(catalog.register(&path, &Default::default()).unwrap());
        }
        for ppp in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            ctx.set_pixels_per_point(ppp);
            let mut positions = Vec::new();
            for _ in 0..3 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        grid.filmstrip(ctx, None, false, None);
                    },
                );
                for shape in &output.shapes {
                    if let egui::Shape::Text(text) = &shape.shape
                        && text.galley.text().starts_with("여행_")
                    {
                        assert!(
                            text.pos.y + text.galley.size().y <= shape.clip_rect.bottom(),
                            "파일명이 필름스트립 아래에서 잘림"
                        );
                    }
                }
                positions = output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) if t.galley.text() == "준비 중" => {
                            Some(t.pos + t.galley.size() / 2.0)
                        }
                        _ => None,
                    })
                    .collect();
            }
            assert_eq!(positions.len(), 6);
            assert!(positions.windows(2).all(|p| (p[1].x - p[0].x - 136.0).abs() < 2.0 && (p[1].y-p[0].y).abs() < 1.0), "{positions:?}");
            assert!(positions.iter().all(|p| p.y > 460.0 && p.y < 580.0));
            for pressed in [true, false] {
                let mut action = Action::None;
                let pos = positions[1];
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 600.0),
                        )),
                        events: vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ctx| {
                        action = grid.filmstrip(ctx, None, false, None);
                    },
                );
                if !pressed {
                    assert!(matches!(action, Action::OpenPhoto(id) if id == grid.photos[1].id));
                }
            }
            let id = grid.photos[1].id.clone();
            grid.thumbnail(&ctx, id, grid.photos[1].revision, Err("읽기 실패".into()));
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    grid.filmstrip(ctx, None, false, None);
                },
            );
            let failed = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == "프리뷰 실패" => {
                        Some(t.pos + t.galley.size() / 2.0)
                    }
                    _ => None,
                })
                .unwrap();
            assert!((failed.y - positions[1].y).abs() < 1.0);
            let loading: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == "준비 중" => {
                        Some(t.pos + t.galley.size() / 2.0)
                    }
                    _ => None,
                })
                .collect();
            assert!(
                (loading[1].x - positions[2].x).abs() < 1.0,
                "실패 타일 뒤의 사진이 이동함: {loading:?}"
            );
            grid.textures.clear();
        }
    }

    /// 사진이 많아도 필름스트립은 보이는 칸만 그리고, 현재 사진이 바뀌면 그 칸으로 스크롤한다.
    #[test]
    fn filmstrip_virtualizes_large_windows() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..300 {
            let path = dir.path().join(format!("{i:03}.raw"));
            std::fs::write(&path, b"raw").unwrap();
            grid.photos
                .push(catalog.register(&path, &Default::default()).unwrap());
        }
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let target = grid.photos[250].id.clone();
        let mut names = Vec::new();
        for _ in 0..3 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    grid.filmstrip(ctx, None, false, Some(&target));
                },
            );
            // 파일명은 툴팁으로 옮겼으므로 그려진 칸 수와 가시 요청 목록으로 확인한다.
            names = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) if t.galley.text() == "준비 중" => {
                        Some(t.galley.text().to_owned())
                    }
                    _ => None,
                })
                .collect();
        }
        assert!(names.len() < 20, "보이는 칸만: {}", names.len());
        assert!(
            grid.visible.iter().any(|(id, _)| id == &target),
            "현재 사진으로 스크롤"
        );
        assert_eq!(grid.photos.len(), 300, "그리기 뒤 목록을 되돌린다");
    }

    /// 목록 순서와 경계를 검증하고 실제 사진 이동 영역의 다음 버튼으로 같은 경로를 연다.
    #[test]
    fn filmstrip_follows_current_page_and_emits_open_action() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..3 {
            let path = dir.path().join(format!("{i}.raw"));
            std::fs::write(&path, b"raw").unwrap();
            grid.photos
                .push(catalog.register(&path, &Default::default()).unwrap());
        }
        let first = grid.photos[0].clone();
        let last = grid.photos[2].clone();
        assert!(grid.adjacent_id(&first.id, -1).is_none());
        assert!(grid.adjacent_id(&last.id, 1).is_none());
        assert_eq!(
            grid.adjacent_id(&first.id, 1),
            Some(grid.photos[1].id.clone())
        );
        for preparing in [false, true] {
            let ctx = egui::Context::default();
            ctx.data_mut(|data| data.insert_temp(egui::Id::new("source-navigation"), preparing));
            crate::theme::install(&ctx);
            let mut pos = None;
            for _ in 0..3 {
                let out = ctx.run(Default::default(), |ctx| {
                    grid.filmstrip(ctx, None, preparing, Some(&first.id));
                });
                pos = out.shapes.iter().find_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) if t.galley.text() == "›" => {
                        Some(t.pos + t.galley.size() / 2.0)
                    }
                    _ => None,
                });
            }
            let pos = pos.unwrap();
            let mut action = Action::None;
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        events: vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ctx| {
                        action = grid.filmstrip(ctx, None, preparing, Some(&first.id));
                    },
                );
            }
            assert!(matches!(action,Action::OpenPhoto(id) if id == grid.photos[1].id));
        }
    }
}

#[cfg(test)]
mod card_layout_tests {
    use super::*;
    /// 창 폭 전체에서 카드가 트랙 앞까지 채워지고 최소 크기와 가상 행 높이를 유지한다.
    #[test]
    fn responsive_cards_fill_available_width() {
        for width in 216..2200 {
            let layout = GridLayout::new(width as f32, 8.0);
            let used = (layout.inner_width + CARD_CHROME) * layout.columns as f32
                + 8.0 * (layout.columns - 1) as f32;
            assert!((used - width as f32).abs() < 0.001);
            assert!(layout.inner_width >= 216.0 - CARD_CHROME - 0.001);
            assert_eq!(layout.row_height, layout.image_height + card_extra(true));
        }
        assert!(GridLayout::new(790.0, 8.0).inner_width > GridLayout::new(760.0, 8.0).inner_width);
    }

    /// 실제 UI의 마지막 카드가 스크롤 트랙에 맞닿고 DPI·창 변경 후에도 같은 행에 정렬된다.
    #[test]
    fn responsive_grid_actual_cards_reach_scroll_track() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..30 {
            let path = dir.path().join(format!("image-{i}.RAW"));
            std::fs::write(&path, b"raw").unwrap();
            grid.photos
                .push(catalog.register(&path, &Default::default()).unwrap());
        }
        grid.sources_open = Some(false);
        for ppp in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            ctx.set_pixels_per_point(ppp);
            for width in [800.0, 1000.0, 1440.0] {
                for pass in 0..3 {
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, 900.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            grid.ui(ctx, None, false);
                        },
                    );
                    if pass < 2 {
                        continue;
                    }
                    let cards: Vec<_> = output
                        .shapes
                        .iter()
                        .filter_map(|shape| match &shape.shape {
                            egui::Shape::Rect(r)
                                if r.fill == crate::theme::PANEL
                                    && r.rect.width() > 200.0
                                    && r.rect.height() > 200.0 =>
                            {
                                Some(r.rect)
                            }
                            _ => None,
                        })
                        .collect();
                    let top = cards[0].top();
                    let last = cards.iter().rfind(|r| (r.top() - top).abs() < 1.0).unwrap();
                    let edge = width - 16.0 - ctx.style().spacing.scroll.allocated_width();
                    assert!(
                        (last.right() - edge).abs() < 1.5,
                        "{width}/{ppp}: {last:?}, edge {edge}"
                    );
                }
            }
        }
    }

    /// 가로·세로 텍스처가 모두 카드 사진 칸의 정중앙에 실제 크기로 그려진다.
    #[test]
    fn thumbnail_image_is_centered_for_both_orientations() {
        for (width, height) in [(300, 100), (100, 300)] {
            let ctx = egui::Context::default();
            let texture = ctx.load_texture(
                "centered-test",
                egui::ColorImage::new([width, height], vec![egui::Color32::WHITE; width * height]),
                egui::TextureOptions::LINEAR,
            );
            let mut button_rect = egui::Rect::NOTHING;
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(198.0);
                    button_rect =
                        centered_thumbnail(ui, &texture, true, egui::vec2(198.0, 146.0)).rect;
                });
            });
            let image = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.fill_texture_id() == texture.id() => {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .expect("썸네일 텍스처가 그려져야 한다");
            assert!((image.center() - button_rect.center()).length() < 0.1);
            assert!(image.width() > 40.0 && image.height() > 40.0);
            assert!(image.width() <= 190.0 && image.height() <= 140.0);
        }
    }

    /// 긴 저장 경고도 카드 폭 안에 표시되고 선택 전후 최소 창의 열 배치가 유지된다.
    #[test]
    fn cards_keep_vertical_layout_and_fit_three_columns() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..9 {
            let path = dir.path().join(format!("IMG_{i:03}.RAW"));
            std::fs::write(&path, b"raw").unwrap();
            let mut photo = catalog.register(&path, &Default::default()).unwrap();
            photo.sync_state = if i % 2 == 0 { "failed" } else { "conflict" }.into();
            grid.photos.push(photo);
        }
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut previous_positions = None;
        for selected in [false, true, false] {
            if selected {
                grid.selected.insert(grid.photos[0].id.clone());
            } else {
                grid.selected.clear();
            }
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    grid.ui(ctx, None, false);
                },
            );
            let positions: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) if t.galley.text().starts_with("IMG_") => {
                        Some(t.pos)
                    }
                    _ => None,
                })
                .collect();
            let warnings: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t)
                        if t.galley.text().starts_with("앱에 저장됨 · 보정 파일") =>
                    {
                        Some(t)
                    }
                    _ => None,
                })
                .collect();
            assert!(warnings.len() >= 3);
            for warning in warnings {
                assert!(warning.galley.size().x <= 240.0);
                assert!(warning.galley.rows.len() <= 2);
            }
            if let Some(previous) = previous_positions.as_ref() {
                assert_eq!(previous, &positions, "체크 선택이 카드 배치를 이동함");
            }
            previous_positions = Some(positions.clone());
            assert!(positions.len() >= 3);
            assert!((positions[0].y - positions[2].y).abs() < 1.0);
            assert!(
                (positions[1].x - positions[0].x - positions[2].x + positions[1].x).abs() < 1.0,
                "{positions:?}"
            );
            assert!(positions.iter().all(|p| p.x < 700.0), "{positions:?}");
        }
    }
}

#[cfg(test)]
mod workflow_tests {
    use super::*;

    /// 실제 카드 입력을 같은 컨텍스트와 시계에서 실행해 클릭 횟수·키보드 포커스를 검증한다.
    fn pointer_frame(
        grid: &mut Grid,
        ctx: &egui::Context,
        time: f64,
        events: Vec<egui::Event>,
        busy: bool,
    ) -> (egui::FullOutput, Action) {
        let mut action = Action::None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| action = grid.ui(ctx, None, busy),
        );
        (output, action)
    }

    /// 준비·실패·완료 카드 모두 단일 클릭은 탐색만 하고 더블클릭/Enter만 현상을 연다.
    #[test]
    fn library_pointer_selects_before_explicit_develop() {
        for ppp in [1., 1.5, 2.] {
            for (preview, clicks) in [(0, 1), (0, 2), (1, 1), (1, 2), (2, 1), (2, 2)] {
                for busy in [false, true] {
                    let (_dir, mut grid) = fixture();
                    grid.page(0, grid.total, grid.photos.clone());
                    let checked = grid.selected.clone();
                    let photo = grid.photos[1].clone();
                    grid.keyboard.id = Some(grid.photos[0].id.clone());
                    let ctx = egui::Context::default();
                    crate::theme::install(&ctx);
                    ctx.set_pixels_per_point(ppp);
                    if preview != 0 {
                        grid.thumbnail(
                            &ctx,
                            photo.id.clone(),
                            photo.revision,
                            if preview == 1 {
                                Err("fixture".into())
                            } else {
                                Ok((
                                    Pixels {
                                        width: 2,
                                        height: 1,
                                        rgba: vec![255; 8],
                                    },
                                    true,
                                ))
                            },
                        );
                    }
                    let mut pos = None;
                    for step in 0..3 {
                        let (out, _) =
                            pointer_frame(&mut grid, &ctx, step as f64 * 0.01, vec![], busy);
                        pos = if preview == 2 {
                            let texture = grid.textures[&photo.id].pixels.as_ref().unwrap().0.id();
                            out.shapes.iter().find_map(|s| match &s.shape {
                                egui::Shape::Rect(rect) if rect.fill_texture_id() == texture => {
                                    Some(rect.rect.center())
                                }
                                _ => None,
                            })
                        } else {
                            let label = if preview == 0 {
                                "준비 중 · 두 번 클릭해 현상"
                            } else {
                                "프리뷰 실패 · 두 번 클릭해 현상"
                            };
                            out.shapes
                                .iter()
                                .filter_map(|s| match &s.shape {
                                    egui::Shape::Text(t) if t.galley.text() == label => {
                                        Some(t.pos + t.galley.size() * 0.5)
                                    }
                                    _ => None,
                                })
                                .nth(if preview == 0 { 1 } else { 0 })
                        };
                    }
                    let pos = pos.unwrap_or_else(|| panic!("두 번째 카드의 실제 클릭 위치: ppp={ppp}, preview={preview}, busy={busy}"));
                    for step in 0..clicks * 2 {
                        let (_, action) = pointer_frame(
                            &mut grid,
                            &ctx,
                            0.1 + step as f64 * 0.05,
                            vec![
                                egui::Event::PointerMoved(pos),
                                egui::Event::PointerButton {
                                    pos,
                                    button: egui::PointerButton::Primary,
                                    pressed: step % 2 == 0,
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ],
                            busy,
                        );
                        if step == 3 && !busy {
                            assert!(matches!(action, Action::OpenPhoto(id) if id == photo.id));
                        } else {
                            assert!(
                                matches!(action, Action::None),
                                "단일 클릭/잠금에서 사진을 열면 안 됨"
                            );
                        }
                        if step == 1 && !busy {
                            assert_eq!(grid.keyboard.id, Some(photo.id.clone()));
                        }
                        // Lightroom 선택: 클릭하면 그 한 장만 선택된다(잠금 중에는 그대로).
                        if step >= 1 && !busy {
                            assert_eq!(grid.selected, std::iter::once(photo.id.clone()).collect());
                        } else if busy {
                            assert_eq!(grid.selected, checked);
                        }
                        assert!(grid.shown);
                    }
                    let (_, action) = pointer_frame(
                        &mut grid,
                        &ctx,
                        0.4,
                        vec![egui::Event::Key {
                            key: egui::Key::Enter,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        busy,
                    );
                    if busy {
                        assert!(matches!(action, Action::None));
                        assert_eq!(grid.keyboard.id, Some(grid.photos[0].id.clone()));
                    } else {
                        assert!(matches!(action, Action::OpenPhoto(id) if id == photo.id));
                    }
                }
            }
        }
    }

    /// 서로 다른 네 사진과 비연속 체크를 만들어 실제 페이지 순서를 검증한다.
    fn fixture() -> (tempfile::TempDir, Grid) {
        let dir = tempfile::tempdir().unwrap();
        let mut db = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..4 {
            let path = dir.path().join(format!("{i}.RAW"));
            std::fs::write(&path, b"raw").unwrap();
            grid.photos
                .push(db.register(&path, &Default::default()).unwrap());
        }
        grid.total = 4;
        grid.selected = [grid.photos[0].id.clone(), grid.photos[2].id.clone()].into();
        (dir, grid)
    }

    /// 최소 창·각 배율에서 실제 텍스트 중앙을 눌러 동작과 클리핑/잠금을 확인한다.
    fn click(grid: &mut Grid, label: &str, strip: bool, busy: bool, ppp: f32) -> Action {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::fonts::install_korean(&ctx).unwrap();
        ctx.set_pixels_per_point(ppp);
        let current = grid.photos.first().map(|p| p.id.clone());
        if matches!(label, "컬렉션에서 빼기" | "카탈로그에서 제거…") {
            let mut point = None;
            for step in 0..5 {
                let events = if step < 3 {
                    vec![]
                } else {
                    let pos = point.unwrap();
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: step == 3,
                            modifiers: Default::default(),
                        },
                    ]
                };
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800., 600.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        grid.ui(ctx, None, busy);
                    },
                );
                if step == 2 {
                    point = output.shapes.iter().find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == "선택 작업" => {
                            Some(t.pos + t.galley.size() * 0.5)
                        }
                        _ => None,
                    });
                }
            }
        }
        let mut pos = None;
        let mut action = Action::None;
        for step in 0..5 {
            let events = if step >= 3 {
                let pos = pos.unwrap();
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: step == 3,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            } else {
                vec![]
            };
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    if strip {
                        crate::ui(
                            ctx,
                            &mut photo_core::edit::EditSpec::neutral(),
                            &mut String::new(),
                            None,
                            "변경됨 · 자동 저장 대기",
                            false,
                            &mut 0,
                            busy,
                            true,
                            &mut photo_catalog::Selection::default(),
                            None,
                        );
                    }
                    action = if strip {
                        grid.filmstrip(ctx, None, busy, current.as_ref())
                    } else {
                        grid.ui(ctx, None, busy)
                    };
                },
            );
            if step == 2 {
                let shape = output.shapes.iter().find(|s| matches!(&s.shape, egui::epaint::Shape::Text(t) if t.galley.text() == label)).expect(label);
                if let egui::epaint::Shape::Text(t) = &shape.shape {
                    let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        shape.clip_rect.contains_rect(rect),
                        "클리핑: {label} {rect:?}"
                    );
                    assert!(
                        ctx.content_rect().contains_rect(rect),
                        "최소 창 밖: {label}"
                    );
                    pos = Some(rect.center());
                }
            }
        }
        action
    }

    /// 소스 패널 항목을 누르면 다른 조건은 유지한 채 범위만 바꾼 검색을 요청하고,
    /// 컬렉션을 보는 중에는 체크한 사진을 컬렉션에서 빼는 요청을 만든다.
    #[test]
    fn source_panel_selects_scope_and_removes_from_collection() {
        let (_dir, mut grid) = fixture();
        grid.restore_filter(Filter {
            rating_min: 2,
            ..Default::default()
        });
        let sources = photo_catalog::Sources {
            total: grid.photos.len() as u64,
            imports: vec![photo_catalog::ImportSummary {
                id: 11,
                root: "/cards/trip".into(),
                started_ms: 0,
                finished_ms: Some(1),
                legacy: false,
                photos: 2,
            }],
            collections: vec![photo_catalog::CollectionSummary {
                id: 5,
                name: "베스트".into(),
                photos: 2,
                quick: false,
            }],
            ..Default::default()
        };
        assert!(
            grid.sources
                .receive(Ok(sources), &grid.filter.source)
                .is_none()
        );
        // 800폭 창은 패널을 기본으로 접는다: 펼침 단추만 보인다.
        assert!(matches!(
            click(&mut grid, "▶ 라이브러리", false, false, 1.0),
            Action::None
        ));
        assert_eq!(grid.sources_open, Some(true));
        let action = click(&mut grid, "베스트", false, false, 1.0);
        let Action::Search(filter) = action else {
            panic!("검색 요청이 아닙니다");
        };
        assert_eq!(filter.source, photo_catalog::Source::Collection(5));
        assert_eq!(filter.rating_min, 2);
        assert!(matches!(
            click(&mut grid, "최근 가져오기", false, false, 1.0),
            Action::Search(f) if f.source == photo_catalog::Source::Import(11)
        ));
        grid.restore_filter(filter);
        let first = grid.photos[1].id.clone();
        grid.selected = [first.clone()].into();
        assert!(matches!(
            click(&mut grid, "컬렉션에서 빼기", false, false, 1.0),
            Action::Collection(crate::library::CollectionChange::Remove { id: 5, photos })
                if photos == vec![first]
        ));
        // 검색 조건 지우기는 범위를 유지한다.
        assert_eq!(
            cleared_search(&grid.filter).source,
            photo_catalog::Source::Collection(5)
        );
        assert_eq!(grid.sources.title(&grid.filter.source), "컬렉션 · 베스트");
    }

    /// 스마트 컬렉션 적용은 입력 폼까지 바꾸고, 사라진 컬렉션을 가리키는 범위는 전체로 돌린다.
    #[test]
    fn smart_collection_apply_restores_form_and_drops_missing_scope() {
        let (_dir, mut grid) = fixture();
        let saved = Filter {
            rating_min: 3,
            source: photo_catalog::Source::Collection(99),
            ..Default::default()
        };
        let sources = photo_catalog::Sources {
            smart: vec![photo_catalog::SmartCollectionSummary {
                id: 1,
                name: "셋 이상".into(),
                filter: crate::workspace::encode_smart_filter(&saved),
            }],
            ..Default::default()
        };
        grid.sources.receive(Ok(sources), &grid.filter.source);
        grid.sources_open = Some(true);
        let Action::Search(applied) = click(&mut grid, "셋 이상", false, false, 1.0) else {
            panic!("검색 요청이 아닙니다");
        };
        assert_eq!(applied.rating_min, 3);
        assert_eq!(applied.source, photo_catalog::Source::All);
        assert_eq!(grid.query, applied);
    }

    /// 카탈로그 제거는 확인 창을 거쳐야만 요청되고, 취소하면 아무것도 요청하지 않는다.
    #[test]
    fn remove_from_catalog_requires_confirmation() {
        let (_dir, mut grid) = fixture();
        let checked = vec![grid.photos[0].id.clone(), grid.photos[2].id.clone()];
        assert!(matches!(
            click(&mut grid, "카탈로그에서 제거…", false, false, 1.0),
            Action::None
        ));
        assert_eq!(grid.remove_pending.as_ref(), Some(&checked));
        assert!(matches!(
            click(&mut grid, "취소", false, false, 1.0),
            Action::None
        ));
        assert!(grid.remove_pending.is_none());
        click(&mut grid, "카탈로그에서 제거…", false, false, 1.0);
        assert!(matches!(
            click(&mut grid, "2장 제거", false, false, 1.0),
            Action::RemovePhotos(ids) if ids == checked
        ));
        assert!(grid.remove_pending.is_none());
        // 디스크에서 삭제는 두 번째 확인을 거치고, 돌아가기는 첫 창으로 돌아간다.
        click(&mut grid, "카탈로그에서 제거…", false, false, 1.0);
        click(&mut grid, "디스크에서 삭제…", false, false, 1.0);
        assert!(grid.trash_confirm);
        click(&mut grid, "돌아가기", false, false, 1.0);
        assert!(!grid.trash_confirm && grid.remove_pending.is_some());
        click(&mut grid, "디스크에서 삭제…", false, false, 1.0);
        assert!(matches!(
            click(&mut grid, "2장 휴지통으로", false, false, 1.0),
            Action::TrashPhotos(ids) if ids == checked
        ));
        assert!(grid.remove_pending.is_none() && !grid.trash_confirm);
    }

    /// 현상 열기는 원래 OpenPhoto 동작만 내며 잠금 중에는 열지 않는다. 선택이 없으면 숨는다.
    #[test]
    fn workflow_selection_buttons_use_real_pointer_and_modal_guard() {
        for ppp in [1.0, 1.5, 2.0] {
            let (_dir, mut grid) = fixture();
            assert!(matches!(
                click(&mut grid, "현상 열기", false, true, ppp),
                Action::None
            ));
            let action = click(&mut grid, "현상 열기", false, false, ppp);
            assert!(matches!(action, Action::OpenPhoto(id) if id == grid.photos[0].id));
            assert_eq!(grid.selected.len(), 2);
            grid.selected.clear();
            let ctx = egui::Context::default();
            let output = ctx.run(Default::default(), |ctx| {
                grid.ui(ctx, None, false);
            });
            assert!(!output.shapes.iter().any(|s| matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == "현상 열기")));
        }
    }

    /// 검색 결과가 있어도 초기화할 수 있고 정렬은 유지하며 검색 입력/적용 조건을 함께 갱신한다.
    #[test]
    fn workflow_clear_search_keeps_sort_with_nonempty_results() {
        let (_dir, mut grid) = fixture();
        grid.restore_filter(Filter {
            text: "RAW".into(),
            rating_min: 3,
            flag: Some(1),
            label: Some("red".into()),
            date_from: "2026-01-01".into(),
            date_to: "2026-12-31".into(),
            iso_min: 100,
            iso_max: 800,
            lens: "50".into(),
            sort: SortKey::Rating,
            source: photo_catalog::Source::All,
            descending: true,
        });
        assert!(matches!(
            click(&mut grid, "검색 조건 지우기", false, true, 1.0),
            Action::None
        ));
        let Action::Search(filter) = click(&mut grid, "검색 조건 지우기", false, false, 1.0)
        else {
            panic!("검색 해제 누락");
        };
        assert_eq!(
            filter,
            Filter {
                sort: SortKey::Rating,
                descending: true,
                ..Default::default()
            }
        );
        assert_eq!(grid.query, filter);
        assert!(
            has_search(&grid.filter),
            "worker 요청 전 적용 조건을 바꾸지 않는다"
        );
        grid.restore_filter(filter);
        assert!(!has_search(&grid.filter));
    }

    /// 최소 창에서도 중단 진행과 재개 버튼을 표시하고 선택한 canonical 루트를 그대로 요청한다.
    #[test]
    fn interrupted_import_exposes_resume_action() {
        let (dir, mut grid) = fixture();
        grid.resume_import = Some(photo_catalog::ImportCheckpoint {
            root: dir.path().to_path_buf(),
            attempt: 2,
            processed: 12_345,
            imported: 12_340,
            failed: 5,
            discovered: None,
            last_error: Some("최근 오류".into()),
            completed: false,
            import_id: None,
        });
        let action = click(&mut grid, "가져오기 재개", false, false, 2.0);
        assert!(matches!(action, Action::ResumeImport(path) if path == dir.path()));
    }

    /// 정렬만 있는 빈 카탈로그·검색 없음·가져오기·빈 페이지의 안내를 구분한다.
    #[test]
    fn workflow_empty_guidance_matches_available_actions() {
        let mut grid = Grid::default();
        grid.filter.sort = SortKey::Rating;
        assert_eq!(grid.empty_guidance().0, "사진으로 작업을 시작하세요");
        grid.filter.rating_min = 5;
        assert_eq!(grid.empty_guidance().0, "검색 결과가 없습니다");
        grid.importing = true;
        assert_eq!(grid.empty_guidance().0, "사진을 가져오고 있습니다");
        grid.importing = false;
        grid.filter = Filter::default();
        grid.total = 101;
        assert_eq!(grid.empty_guidance().0, "이 페이지에 사진이 없습니다");
    }
    /// 실제 필터 칩은 적용된 조건 하나만 해제하고 체크 사진과 폼의 미적용 조건을 섞지 않는다.
    #[test]
    fn active_chip_clears_applied_condition_without_changing_checks() {
        for ppp in [1.0, 1.5, 2.0] {
            let (_dir, mut grid) = fixture();
            grid.restore_filter(Filter {
                rating_min: 4,
                flag: Some(1),
                ..Default::default()
            });
            grid.query.text = "아직 적용하지 않은 이름".into();
            let checked = grid.selected.clone();
            let action = click(&mut grid, "★ 4 이상 ×", false, false, ppp);
            let Action::Search(filter) = action else {
                panic!("검색 요청 필요")
            };
            assert_eq!(filter.rating_min, 0);
            assert_eq!(filter.flag, Some(1));
            assert!(filter.text.is_empty());
            assert_eq!(grid.selected, checked);
            assert_eq!(grid.filter.rating_min, 4, "결과가 오기 전 적용 조건은 유지");
        }
    }

    /// 크기·정보량을 바꿔도 카드 폭의 합과 가상 행 높이가 함께 바뀐다.
    #[test]
    fn density_keeps_rows_and_scroll_geometry_consistent() {
        for density in 0..3 {
            for details in [false, true] {
                let layout = GridLayout::with_preferences(1100.0, 8.0, density, details);
                let used = (layout.inner_width + CARD_CHROME) * layout.columns as f32
                    + 8.0 * (layout.columns - 1) as f32;
                assert!((used - 1100.0).abs() < 0.001);
                assert_eq!(layout.row_height, layout.image_height + card_extra(details));
            }
        }
        assert!(
            GridLayout::with_preferences(1100.0, 8.0, 0, false).columns
                > GridLayout::with_preferences(1100.0, 8.0, 2, false).columns
        );
    }

    /// 현재 사진·체크 대상·채택 평가는 독립적으로 보이고 출력은 체크 집합만 요청한다.
    #[test]
    fn review_current_badge_and_counted_export_preserve_selection() {
        let (_dir, mut grid) = fixture();
        grid.photos[1].selection.flag = 1;
        let checked = grid.selected.clone();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("library-current-photo"),
                grid.photos[1].id.clone(),
            )
        });
        for _ in 0..3 {
            let out = ctx.run(Default::default(), |ctx| {
                grid.ui(ctx, None, false);
            });
            assert!(
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "현재"))
            );
            assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "선택 2장 내보내기…")));
        }
        assert!(matches!(
            click(&mut grid, "선택 2장 내보내기…", false, false, 1.),
            Action::ExportBatch
        ));
        assert_eq!(grid.selected, checked);
        assert_eq!(grid.photos[1].selection.flag, 1);
        assert!(!grid.selected.contains(&grid.photos[1].id));
        assert!(matches!(
            click(&mut grid, "선택 2장 내보내기…", false, true, 1.),
            Action::None
        ));
    }
}
