//! 100장 페이지와 보이는 행만 구성하는 소량 라이브러리 화면.
use super::{
    Action,
    library::{PAGE_SIZE, Pixels, Worker},
};
use photo_catalog::{Photo, PhotoId};
use std::collections::{HashMap, HashSet};

/// 페이지 안의 썸네일만 유지한다. 최악의 RGBA8 텍스처 합계는 25 MiB다.
pub struct Grid {
    pub shown: bool,
    pub photos: Vec<Photo>,
    pub offset: u32,
    pub total: u64,
    pub importing: bool,
    pub progress: String,
    textures: HashMap<PhotoId, Result<(egui::TextureHandle, bool), String>>,
    requested: HashSet<PhotoId>,
}
impl Default for Grid {
    /// 시작 화면은 DB 목록이며 사진은 선택했을 때만 센서 디코딩한다.
    fn default() -> Self {
        Self {
            shown: true,
            photos: Vec::new(),
            offset: 0,
            total: 0,
            importing: false,
            progress: String::new(),
            textures: HashMap::new(),
            requested: HashSet::new(),
        }
    }
}
impl Grid {
    /// 페이지 밖 자원을 즉시 해제하며 같은 페이지의 가져오기 갱신에서는 재사용한다.
    pub fn page(&mut self, offset: u32, total: u64, photos: Vec<Photo>) {
        self.offset = offset;
        self.total = total;
        let ids: HashSet<_> = photos.iter().map(|p| p.id.clone()).collect();
        self.textures.retain(|id, _| ids.contains(id));
        self.requested.retain(|id| ids.contains(id));
        self.photos = photos;
    }

    /// 이미 다른 페이지로 이동했다면 오래된 작업 결과를 GPU에 올리지 않는다.
    pub fn thumbnail(
        &mut self,
        ctx: &egui::Context,
        id: PhotoId,
        pixels: Result<(Pixels, bool), String>,
    ) {
        self.requested.remove(&id);
        if !self.photos.iter().any(|p| p.id == id) {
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
        self.textures.insert(id, result);
    }

    /// 보이는 카드만 요청하고 입력을 동기 디코딩으로 막지 않는다.
    pub fn ui(&mut self, ctx: &egui::Context, worker: Option<&Worker>, busy: bool) -> Action {
        let mut action = Action::None;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("라이브러리");
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.importing, egui::Button::new("폴더 가져오기…"))
                    .clicked()
                {
                    action = Action::Import;
                }
                if self.importing && ui.button("가져오기 취소").clicked() {
                    action = Action::CancelImport;
                }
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
            if !self.progress.is_empty() {
                ui.label(&self.progress);
            }
            ui.label("카메라 프리뷰와 중립 현상 썸네일은 저장된 보정을 아직 반영하지 않습니다.");
            ui.separator();
            if self.photos.is_empty() {
                ui.label("폴더를 가져오거나 RAW 파일을 열어 시작하세요.");
            }
            let columns = ((ui.available_width() / 200.0) as usize).max(1);
            egui::ScrollArea::vertical()
                .id_salt("library-grid")
                .show_rows(
                    ui,
                    220.0,
                    self.photos.len().div_ceil(columns),
                    |ui, rows| {
                        for row in rows {
                            ui.horizontal(|ui| {
                                for photo in self.photos.iter().skip(row * columns).take(columns) {
                                    if !self.textures.contains_key(&photo.id)
                                        && !self.requested.contains(&photo.id)
                                        && let Some(worker) = worker
                                        && worker.thumbnail(photo.clone())
                                    {
                                        self.requested.insert(photo.id.clone());
                                    }
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(190.0, 216.0),
                                        egui::Layout::top_down(egui::Align::Center),
                                        |ui| {
                                            ui.set_max_width(190.0);
                                            let response = match self.textures.get(&photo.id) {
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
                                                        "중립 현상"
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
                                            ui.small(format!(
                                                "{} · {}×{}",
                                                photo.metadata.model,
                                                photo.metadata.width,
                                                photo.metadata.height
                                            ));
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
        action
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
        grid.thumbnail(&ctx, id, Err("late result".into()));
        assert!(grid.textures.is_empty());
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
}
