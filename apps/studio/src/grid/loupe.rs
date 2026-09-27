//! 라이브러리 한 장 보기(Lightroom Loupe, E). roadmap_131 A4.
//!
//! 격자와 같은 탐색 커서·선별 키를 쓰며 현상으로 전환하지 않는다. 큰 이미지는 기존 미리보기
//! 경로(저장된 보정 결과 또는 카메라 프리뷰, 긴 변 1600px)를 그대로 쓰므로 RAW를 디코딩하지 않는다.
use super::*;

impl Grid {
    /// 한 장 보기를 켜거나 끈다. 끌 때는 큰 프리뷰를 놓아 격자에서 창으로 다시 뜨지 않게 한다.
    pub fn set_loupe(&mut self, on: bool, worker: Option<&Worker>) {
        if self.loupe == on {
            return;
        }
        self.loupe = on;
        if !on
            && self.preview.take().is_some()
            && let Some(worker) = worker
        {
            worker.cancel_preview();
        }
        if on && self.keyboard.id.is_none() {
            self.keyboard.id = self.photos.first().map(|p| p.id.clone());
        }
    }

    /// 화면 기록용: 준비된 표시 픽셀로 한 장 보기를 연다(RAW·작업자 없이).
    #[cfg(all(test, feature = "libraw"))]
    pub(crate) fn captured_loupe(
        &mut self,
        ctx: &egui::Context,
        image: &photo_catalog::cache::Image,
    ) {
        self.loupe = true;
        let Some(photo) = self.loupe_photo().cloned() else {
            return;
        };
        let pixels = egui::ColorImage::from_rgba_unmultiplied(
            [image.width as usize, image.height as usize],
            &image.rgba,
        );
        self.preview = Some(Preview {
            id: photo.id,
            revision: photo.revision,
            generation: 0,
            title: String::new(),
            image: Some(Ok((
                ctx.load_texture("library-preview", pixels, egui::TextureOptions::LINEAR),
                false,
            ))),
            lease: None,
        });
    }

    /// 탐색 커서가 가리키는 사진.
    fn loupe_photo(&self) -> Option<&Photo> {
        self.keyboard
            .id
            .as_ref()
            .and_then(|id| self.photos.iter().find(|p| &p.id == id))
            .or_else(|| self.photos.first())
    }

    /// 경로의 사진으로 커서를 옮긴다. 필름스트립 클릭과 이전/다음 버튼이 쓴다.
    fn loupe_point_to(&mut self, path: &std::path::Path) {
        if let Some(id) = self
            .photos
            .iter()
            .find(|p| p.path == path)
            .map(|p| p.id.clone())
        {
            self.keyboard.point_to(id);
        }
    }

    /// 필름스트립·정보 패널·큰 사진을 그린다. 선별 키와 화살표는 격자와 같다.
    pub(super) fn loupe_ui(
        &mut self,
        ctx: &egui::Context,
        worker: Option<&Worker>,
        busy: bool,
    ) -> Action {
        let mut action = Action::None;
        if let (Some(photo), Some(worker)) = (self.loupe_photo().cloned(), worker)
            && self
                .preview
                .as_ref()
                .is_none_or(|p| p.id != photo.id || p.revision != photo.revision)
        {
            self.open_preview(photo, worker);
        }
        let focused = self.loupe_photo().map(|p| p.id.clone());
        match self.filmstrip(ctx, worker, busy, focused.as_ref()) {
            Action::OpenPath(path) => self.loupe_point_to(&path),
            Action::Navigate(delta) => {
                if let Some(path) = focused
                    .as_ref()
                    .and_then(|id| self.adjacent_path(id, delta))
                {
                    self.loupe_point_to(&path);
                }
            }
            Action::None => {}
            other => action = other,
        }
        let photo = self.loupe_photo().cloned();
        egui::SidePanel::right("library-info")
            .default_width(260.0)
            .resizable(true)
            .frame(
                egui::Frame::new()
                    .fill(crate::theme::PANEL)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                let Some(photo) = &photo else {
                    ui.weak("사진이 없습니다");
                    return;
                };
                ui.strong("선별");
                let mut selection = photo.selection.clone();
                ui.horizontal(|ui| {
                    for rating in 0..=5u8 {
                        let label = if rating == 0 {
                            "☆".to_owned()
                        } else {
                            "★".repeat(rating as usize)
                        };
                        if ui
                            .selectable_label(selection.rating == rating, label)
                            .on_hover_text(format!("별점 {rating} · {rating} 키"))
                            .clicked()
                        {
                            selection.rating = rating;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    for (flag, label, key) in
                        [(1, "채택", "P"), (0, "미지정", "U"), (-1, "거부", "X")]
                    {
                        if ui
                            .selectable_label(selection.flag == flag, label)
                            .on_hover_text(format!("{key} · Shift+{key}: 판정 후 다음 사진"))
                            .clicked()
                        {
                            selection.flag = flag;
                        }
                    }
                });
                crate::color_label_ui(ui, &mut selection.label);
                if selection != photo.selection && !busy {
                    action = Action::Select(Box::new(crate::library::Save {
                        journal: None,
                        operation: None,
                        photo: photo.clone(),
                        spec: photo.spec,
                        selection,
                    }));
                }
                ui.separator();
                ui.strong("정보");
                ui.add(
                    egui::Label::new(photo.path.file_name().unwrap_or_default().to_string_lossy())
                        .truncate(),
                )
                .on_hover_text(photo.path.display().to_string());
                let m = &photo.metadata;
                ui.label(format!("{} {}", m.make, m.model).trim().to_owned());
                ui.label(crate::capture_text(m.capture.as_ref()));
                if m.width > 0 {
                    ui.weak(format!("{} × {}", m.width, m.height));
                }
                if !photo.online {
                    ui.colored_label(crate::theme::ERROR, "원본 연결 끊김");
                }
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(crate::theme::CANVAS))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .button("격자")
                        .on_hover_text("격자 보기로 돌아가기 · G")
                        .clicked()
                    {
                        action = Action::LibraryView(false);
                    }
                    let index = photo
                        .as_ref()
                        .and_then(|p| self.photos.iter().position(|q| q.id == p.id));
                    if let (Some(photo), Some(index)) = (&photo, index) {
                        ui.strong(photo.path.file_name().unwrap_or_default().to_string_lossy());
                        ui.weak(format!("{} / {}", index + 1, self.photos.len()));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                photo.is_some() && !busy,
                                egui::Button::new("현상에서 열기"),
                            )
                            .on_hover_text("D · Enter · 사진 더블클릭")
                            .clicked()
                            && let Some(photo) = &photo
                        {
                            action = Action::OpenPath(photo.path.clone());
                        }
                    });
                });
                let rect = ui.available_rect_before_wrap();
                let response = ui.allocate_rect(rect, egui::Sense::click());
                match self.preview.as_ref().and_then(|p| p.image.as_ref()) {
                    Some(Ok((texture, _))) => {
                        let size = texture.size_vec2();
                        let scale = (rect.width() / size.x).min(rect.height() / size.y);
                        let shown = egui::Rect::from_center_size(rect.center(), size * scale);
                        ui.painter().image(
                            texture.id(),
                            shown,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    Some(Err(error)) => {
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            error,
                            egui::FontId::proportional(14.0),
                            crate::theme::MUTED,
                        );
                    }
                    None => {
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "미리보기 준비 중…",
                            egui::FontId::proportional(14.0),
                            crate::theme::MUTED,
                        );
                    }
                }
                if response.double_clicked()
                    && !busy
                    && let Some(photo) = &photo
                {
                    action = Action::OpenPath(photo.path.clone());
                }
            });
        if !busy && !ctx.wants_keyboard_input() && matches!(action, Action::None) {
            action = self.keyboard_action(ctx, 1, busy);
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 한 장 보기 한 프레임을 실제 키·포인터 입력으로 실행한다.
    fn frame(
        grid: &mut Grid,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Action) {
        let mut action = Action::None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                events,
                ..Default::default()
            },
            |ctx| action = grid.ui(ctx, None, false),
        );
        (output, action)
    }

    /// 키 누름 이벤트.
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]
    }

    /// 한 장 보기는 화살표로 커서를 옮기고 선별 키로 저장 요청을 만들며 현상으로 가지 않는다.
    #[test]
    fn loupe_navigates_and_culls_without_opening_develop() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..3 {
            let path = dir.path().join(format!("{i}.RAW"));
            std::fs::write(&path, b"raw").unwrap();
            grid.photos
                .push(db.register(&path, &Default::default()).unwrap());
        }
        grid.total = 3;
        grid.shown = true;
        grid.query_pending = false;
        grid.set_loupe(true, None);
        assert_eq!(grid.keyboard.id.as_ref(), Some(&grid.photos[0].id));
        let ctx = egui::Context::default();
        let (output, _) = frame(&mut grid, &ctx, vec![]);
        let has = |label: &str| {
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label))
        };
        assert!(has("1 / 3") && has("선별") && has("정보"));
        let (_, action) = frame(
            &mut grid,
            &ctx,
            key(egui::Key::ArrowRight, egui::Modifiers::NONE),
        );
        assert!(matches!(action, Action::None));
        assert_eq!(grid.keyboard.id.as_ref(), Some(&grid.photos[1].id));
        let (_, action) = frame(&mut grid, &ctx, key(egui::Key::P, egui::Modifiers::NONE));
        let Action::Select(save) = action else {
            panic!("채택 요청");
        };
        assert_eq!(
            (save.photo.id.clone(), save.selection.flag),
            (grid.photos[1].id.clone(), 1)
        );
        let (_, action) = frame(
            &mut grid,
            &ctx,
            key(egui::Key::Enter, egui::Modifiers::NONE),
        );
        assert!(matches!(action, Action::OpenPath(path) if path == grid.photos[1].path));
        grid.set_loupe(false, None);
        assert!(grid.preview.is_none(), "격자로 돌아가면 큰 프리뷰를 놓는다");
    }
}
