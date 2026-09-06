//! 100장 페이지와 보이는 행만 구성하는 소량 라이브러리 화면.
use super::{
    Action,
    library::{PAGE_SIZE, Pixels, Worker},
};
use photo_catalog::{Filter, Photo, PhotoId, SortKey};
use std::collections::HashMap;

/// 페이지 안의 썸네일만 유지한다. 최악의 RGBA8 텍스처 합계는 25 MiB다.
struct CachedThumb {
    revision: i64,
    pixels: Result<(egui::TextureHandle, bool), String>,
}

/// 열린 프리뷰 한 장만 CPU/GPU에 보관한다.
struct Preview {
    id: PhotoId,
    revision: i64,
    generation: u64,
    title: String,
    image: Option<Result<(egui::TextureHandle, bool), String>>,
}

pub struct Grid {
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
    pub filter: Filter,
    query: Filter,
    textures: HashMap<PhotoId, CachedThumb>,
    requested: HashMap<PhotoId, i64>,
    visible: Vec<(PhotoId, i64)>,
    preview: Option<Preview>,
}
impl Default for Grid {
    /// 시작 화면은 DB 목록이며 사진은 선택했을 때만 센서 디코딩한다.
    fn default() -> Self {
        Self {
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
            textures: HashMap::new(),
            requested: HashMap::new(),
            visible: Vec::new(),
            preview: None,
            filter: Filter::default(),
            query: Filter::default(),
        }
    }
}
impl Grid {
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
        (thumbs, preview)
    }

    /// 페이지 밖 자원을 즉시 해제하며 같은 페이지의 가져오기 갱신에서는 재사용한다.
    pub fn page(&mut self, offset: u32, total: u64, photos: Vec<Photo>) {
        self.offset = offset;
        self.total = total;
        let ids: HashMap<_, _> = photos.iter().map(|p| (p.id.clone(), p.revision)).collect();
        self.textures
            .retain(|id, thumb| ids.get(id) == Some(&thumb.revision));
        self.requested
            .retain(|id, revision| ids.get(id) == Some(revision));
        self.selected.retain(|id| ids.contains_key(id));
        self.photos = photos;
    }

    /// 저장한 사진의 버전만 갱신하고 그 사진의 오래된 썸네일을 폐기한다.
    pub fn saved(&mut self, photo: &Photo) {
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
        let result = pixels.map(|(pixels, camera)| {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [pixels.width as usize, pixels.height as usize],
                &pixels.rgba,
            );
            (
                ctx.load_texture(id.as_str(), image, egui::TextureOptions::LINEAR),
                camera,
            )
        });
        self.textures.insert(
            id,
            CachedThumb {
                revision,
                pixels: result,
            },
        );
    }

    /// 보이는 카드만 요청하고 입력을 동기 디코딩으로 막지 않는다.
    pub fn ui(&mut self, ctx: &egui::Context, worker: Option<&Worker>, busy: bool) -> Action {
        let mut action = Action::None;
        let mut visible = Vec::new();
        let mut preview_photo = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("라이브러리");
            ui.horizontal_wrapped(|ui| {
                if ui.button("현재 페이지 모두 선택").clicked() { self.selected=self.photos.iter().map(|p|p.id.clone()).collect(); }
                if ui.button("선택 해제").clicked() { self.selected.clear(); }
                ui.label(format!("{}사진 선택",self.selected.len()));
                if ui.add_enabled(!busy && !self.selected.is_empty(),egui::Button::new("선택 사진 내보내기…")).clicked() {action=Action::ExportBatch;}
                if ui.add_enabled(!busy && !self.selected.is_empty(),egui::Button::new("선택 사진에 보정 붙여넣기")).clicked() { action=Action::PasteBatch; }
                if ui.add_enabled(!busy,egui::Button::new("마지막 일괄 적용 되돌리기")).clicked() { action=Action::UndoBatch; }
            });
            ui.horizontal_wrapped(|ui| {
                let input = ui.add(egui::TextEdit::singleline(&mut self.query.text).hint_text("이름·카메라·라벨 검색"));
                ui.add(egui::Slider::new(&mut self.query.rating_min, 0..=5).text("최소 별점"));
                egui::ComboBox::from_id_salt("flag-filter").selected_text(match self.query.flag { Some(-1) => "거부", Some(1) => "선택", Some(_) => "미지정", None => "모든 플래그" }).show_ui(ui, |ui| {
                    for (value, name) in [(None, "모든 플래그"), (Some(0), "미지정"), (Some(1), "선택"), (Some(-1), "거부")] { ui.selectable_value(&mut self.query.flag, value, name); }
                });
                if ui.button("검색 적용").clicked() || (input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) { action = Action::Search(self.query.clone()); }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("촬영일(카메라 현지)");
                ui.add(egui::TextEdit::singleline(&mut self.query.date_from).desired_width(95.0).hint_text("YYYY-MM-DD"));
                ui.label("~");
                ui.add(egui::TextEdit::singleline(&mut self.query.date_to).desired_width(95.0).hint_text("YYYY-MM-DD"));
                ui.label("ISO");
                ui.add(egui::DragValue::new(&mut self.query.iso_min).range(0..=u32::MAX));
                ui.label("~");
                ui.add(egui::DragValue::new(&mut self.query.iso_max).range(0..=u32::MAX));
                ui.label("0: 제한 없음");
                ui.add(egui::TextEdit::singleline(&mut self.query.lens).desired_width(130.0).hint_text("렌즈 이름"));
            });
            ui.horizontal_wrapped(|ui| {
                let previous = (self.query.sort, self.query.descending);
                egui::ComboBox::from_id_salt("library-sort").selected_text(self.query.sort.label()).show_ui(ui, |ui| {
                    for key in [SortKey::Path, SortKey::FileName, SortKey::Captured, SortKey::Imported, SortKey::Rating] {
                        ui.selectable_value(&mut self.query.sort, key, key.label());
                    }
                });
                ui.checkbox(&mut self.query.descending, "내림차순");
                ui.small("미기록은 마지막 · 같은 값은 경로순");
                if previous != (self.query.sort, self.query.descending) {
                    action = Action::Search(self.query.clone());
                }
            });
            ui.horizontal_wrapped(|ui| {
                let idle = !busy && !self.importing && !self.preparing;
                if ui.add_enabled(idle, egui::Button::new("원본 연결 확인")).on_hover_text("원본 상태와 내용을 확인해 이동 후 재연결에 사용할 기록을 만듭니다.").clicked() { action = Action::VerifySources; }
                if ui.add_enabled(idle, egui::Button::new("카탈로그 백업…")).clicked() { action = Action::Backup; }
                if ui.add_enabled(idle, egui::Button::new("백업 복원…")).clicked() { action = Action::Restore; }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.importing && !busy, egui::Button::new("폴더 가져오기…"))
                    .clicked()
                {
                    action = Action::Import;
                }
                if self.importing && ui.button("가져오기 취소").clicked() {
                    action = Action::CancelImport;
                }
                if self.preparing {
                    if ui.button("썸네일 준비 취소").clicked() { action = Action::CancelImport; }
                } else if ui.add_enabled(!self.importing && !busy, egui::Button::new("전체 썸네일 준비")).clicked() { action = Action::Prepare; }
                ui.label(format!("전체 {}장", self.total));
                if ui
                    .add_enabled(self.offset > 0, egui::Button::new("이전 100장"))
                    .clicked()
                {
                    action = Action::Page(self.offset.saturating_sub(PAGE_SIZE));
                }
                if ui
                    .add_enabled(
                        u64::from(self.offset + PAGE_SIZE) < self.total,
                        egui::Button::new("다음 100장"),
                    )
                    .clicked()
                {
                    action = Action::Page(self.offset.saturating_add(PAGE_SIZE));
                }
            });
            if !self.preparation_progress.is_empty() { ui.label(&self.preparation_progress); }
            if let Some(error) = &self.preparation_error { ui.add(egui::Label::new(error).truncate()).on_hover_text(error); }
            if !self.progress.is_empty() {
                ui.label(&self.progress);
            }
            ui.label("보정한 사진은 현재 현상 썸네일로 표시합니다. 카메라 프리뷰는 카메라의 색 처리가 포함됩니다.");
            ui.separator();
            if self.photos.is_empty() {
                if self.importing {
                    ui.spinner();
                    ui.label("사진을 찾고 있습니다. 가져오기 취소로 중단할 수 있습니다.");
                } else if self.filter != Filter::default() {
                    ui.label("검색 결과가 없습니다. 검색 조건을 지우고 다시 검색하세요.");
                } else {
                    ui.label("폴더 가져오기 또는 왼쪽 ‘찾아보기’로 RAW 사진을 열어 시작하세요.");
                }
            }
            let columns = ((ui.available_width() / 200.0) as usize).max(1);
            egui::ScrollArea::vertical()
                .id_salt("library-grid")
                .show_rows(
                    ui,
                    374.0,
                    self.photos.len().div_ceil(columns),
                    |ui, rows| {
                        for row in rows {
                            ui.horizontal(|ui| {
                                for photo in self.photos.iter().skip(row * columns).take(columns) {
                                    visible.push((photo.id.clone(), photo.revision));
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(190.0, 370.0),
                                        egui::Layout::top_down(egui::Align::Center),
                                        |ui| {
                                            ui.set_max_width(190.0);
                                            let mut checked=self.selected.contains(&photo.id);
                                            if ui.add_enabled(!busy,egui::Checkbox::new(&mut checked,"일괄 작업 선택")).changed() {
                                                if checked { self.selected.insert(photo.id.clone()); } else { self.selected.remove(&photo.id); }
                                            }
                                            let response = match self.textures.get(&photo.id).map(|thumb| &thumb.pixels) {
                                                Some(Ok((texture, camera))) => {
                                                    let image = egui::Image::from_texture(texture)
                                                        .fit_to_exact_size(egui::vec2(
                                                            178.0, 130.0,
                                                        ));
                                                    let response = ui.add_enabled(
                                                        !busy,
                                                        egui::Button::image(image),
                                                    );
                                                    ui.small(if *camera {
                                                        "카메라 프리뷰"
                                                    } else {
                                                        "현재 현상"
                                                    });
                                                    response
                                                }
                                                other => {
                                                    let label = if other.is_some() {
                                                        "프리뷰 실패 · 열기"
                                                    } else {
                                                        "준비 중 · 열기"
                                                    };
                                                    let response = ui.add_enabled(
                                                        !busy,
                                                        egui::Button::new(label)
                                                            .min_size(egui::vec2(178.0, 130.0)),
                                                    );
                                                    if let Some(Err(error)) = other {
                                                        ui.add(egui::Label::new(error).truncate())
                                                            .on_hover_text(error);
                                                    }
                                                    response
                                                }
                                            };
                                            if response.clicked() {
                                                action = Action::OpenPath(photo.path.clone());
                                            }
                                            ui.add(
                                                egui::Label::new(
                                                    photo
                                                        .path
                                                        .file_name()
                                                        .unwrap_or_default()
                                                        .to_string_lossy(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(photo.path.display().to_string());
                                            let capture = super::capture_text(photo.metadata.capture.as_ref());
                                            ui.add(egui::Label::new(capture.lines().next().unwrap_or_default()).truncate()).on_hover_text(capture);
                                            ui.small(format!(
                                                "{} · {}×{}",
                                                photo.metadata.model,
                                                photo.metadata.width,
                                                photo.metadata.height
                                            ));
                                            ui.horizontal(|ui| {
                                                if ui.add_enabled(!busy, egui::Button::new("미리보기")).clicked() {
                                                    preview_photo = Some(photo.clone());
                                                }
                                                if ui.add_enabled(!busy, egui::Button::new(format!("★ {}", photo.selection.rating))).clicked() {
                                                    let mut selection = photo.selection.clone(); selection.rating = (selection.rating + 1) % 6;
                                                    action = Action::Select(Box::new(library_save(photo, selection)));
                                                }
                                                if ui.add_enabled(!busy, egui::Button::new(match photo.selection.flag { -1 => "거부", 1 => "선택", _ => "미지정" })).clicked() {
                                                    let mut selection = photo.selection.clone(); selection.flag = match selection.flag { 0 => 1, 1 => -1, _ => 0 };
                                                    action = Action::Select(Box::new(library_save(photo, selection)));
                                                }
                                            });
                                            if !photo.online { ui.small("원본 미연결/변경"); }
                                            ui.horizontal(|ui| {
                                                if ui.add_enabled(!busy && !self.importing && !self.preparing, egui::Button::new("재연결…")).clicked() { action = Action::Relink(Box::new(photo.clone())); }
                                                if ui.add_enabled(!busy, egui::Button::new("XMP 검토")).clicked() { action = Action::ReviewXmp(photo.id.clone()); }
                                            });
                                            if matches!(photo.sync_state.as_str(), "conflict" | "failed") {
                                                ui.small("XMP 동기화 확인 필요").on_hover_text(photo.sync_error.as_deref().unwrap_or(""));
                                            }
                                            if !photo.spec.is_neutral() {
                                                ui.small("저장된 보정 있음");
                                            }
                                        },
                                    );
                                }
                            });
                        }
                    },
                );
        });
        self.set_visible(visible, worker);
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
        }
        if let (Some(photo), Some(worker)) = (preview_photo, worker) {
            self.open_preview(photo, worker);
        }
        self.preview_ui(ctx, worker);
        action
    }

    /// 가시 ID/편집 버전 변화만 새 세대로 만든다. 같은 프레임의 중복 요청을 피한다.
    fn set_visible(&mut self, visible: Vec<(PhotoId, i64)>, worker: Option<&Worker>) {
        if self.visible != visible {
            if let Some(worker) = worker {
                worker.invalidate_thumbnails();
            }
            self.requested.clear();
            self.visible = visible;
        }
    }

    /// 현상 화면으로 전환하면 숨겨진 그리드와 프리뷰 요청을 취소한다.
    pub fn suspend(&mut self, worker: Option<&Worker>) {
        self.set_visible(Vec::new(), worker);
        if self.preview.take().is_some()
            && let Some(worker) = worker
        {
            worker.cancel_preview();
        }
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
        });
    }

    /// 닫히거나 교체된 요청은 큰 텍스처를 업로드하기 전에 버린다.
    pub fn preview_result(
        &mut self,
        ctx: &egui::Context,
        request: super::library::ImageRequest,
        result: Result<photo_catalog::cache::Image, String>,
    ) {
        let Some(preview) = self.preview.as_mut().filter(|p| {
            p.id == request.photo.id
                && p.revision == request.photo.revision
                && p.generation == request.generation
        }) else {
            return;
        };
        preview.image = Some(result.map(|image| {
            let pixels = egui::ColorImage::from_rgba_unmultiplied(
                [image.width as usize, image.height as usize],
                &image.rgba,
            );
            (
                ctx.load_texture("library-preview", pixels, egui::TextureOptions::LINEAR),
                image.camera,
            )
        }));
    }

    /// 종횡비를 유지하는 읽기 전용 프리뷰. 편집 화면/내보내기와 별도다.
    fn preview_ui(&mut self, ctx: &egui::Context, worker: Option<&Worker>) {
        let Some(preview) = &self.preview else {
            return;
        };
        let mut open = true;
        egui::Window::new(format!("미리보기 · {}", preview.title))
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

/// 현상 화면을 열지 않고 선별 값을 바꾸는 요청 스냅숏을 만든다.
fn library_save(photo: &Photo, selection: photo_catalog::Selection) -> super::library::Save {
    super::library::Save {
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
            }),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        grid.preview_result(
            &ctx,
            super::super::library::ImageRequest {
                photo: photo.clone(),
                generation: 1,
            },
            Err("stale".into()),
        );
        assert!(grid.preview.as_ref().unwrap().image.is_none());
        grid.preview_result(
            &ctx,
            super::super::library::ImageRequest {
                photo: photo.clone(),
                generation: 2,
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
            count = output
                .shapes
                .iter()
                .map(|shape| filename_count(&shape.shape))
                .sum();
        }
        assert!(count > 0 && count < 30, "구성한 카드 수: {count}");
    }
    /// 실제 검색 버튼 클릭이 촬영정보와 기존 선별 조건을 함께 전달한다.
    #[test]
    fn search_button_submits_capture_and_selection_filters() {
        let mut grid = Grid {
            query: Filter {
                sort: SortKey::Rating,
                descending: true,
                date_from: "2024-02-29".into(),
                iso_min: 400,
                lens: "Prime".into(),
                rating_min: 3,
                ..Default::default()
            },
            ..Default::default()
        };
        let expected = grid.query.clone();
        let ctx = egui::Context::default();
        let mut position = None;
        for _ in 0..2 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    grid.ui(ctx, None, false);
                },
            );
            position = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == "검색 적용" => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            });
        }
        let pos = position.expect("실제 검색 버튼 텍스트");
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
                    action = grid.ui(ctx, None, false);
                },
            );
        }
        let Action::Search(actual) = action else {
            panic!("검색 동작 누락: {action:?}");
        };
        assert_eq!(actual, expected);
    }
}
