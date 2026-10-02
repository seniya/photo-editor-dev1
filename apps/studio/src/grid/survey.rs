//! 라이브러리 선택 보기(Lightroom Survey, N). roadmap_131 C5.
//!
//! 선택한 사진을 가운데 영역에 타일로 나열해 하나씩 빼며 좁힌다. 타일은 목록 썸네일을 쓴다
//! (크게 확인하려면 C 비교나 E 한 장 보기). ←/→는 활성 사진, `/`와 타일의 ✕는 선택에서 빼기다.
use super::*;

impl Grid {
    /// 선택 보기를 켠다. 두 장 이상 선택해야 한다.
    pub(super) fn open_survey(&mut self) {
        if self.selected.len() >= 2 {
            self.survey = true;
            let first = self
                .photos
                .iter()
                .find(|p| self.selected.contains(&p.id))
                .map(|p| p.id.clone());
            if !self
                .keyboard
                .id
                .as_ref()
                .is_some_and(|id| self.selected.contains(id))
            {
                self.keyboard.id = first;
            }
        }
    }

    /// 목록 순서의 선택 사진.
    fn survey_photos(&self) -> Vec<Photo> {
        self.photos
            .iter()
            .filter(|p| self.selected.contains(&p.id))
            .cloned()
            .collect()
    }

    /// 타일 격자의 열 수. 영역 종횡비와 사진 수로 타일이 가장 크게 되도록 고른다(사진 3:2 가정).
    fn survey_columns(count: usize, area: egui::Vec2) -> usize {
        (1..=count.max(1))
            .max_by(|a, b| {
                let size = |cols: usize| {
                    let rows = count.div_ceil(cols) as f32;
                    let w = area.x / cols as f32;
                    let h = area.y / rows;
                    w.min(h * 1.5)
                };
                size(*a).total_cmp(&size(*b))
            })
            .unwrap_or(1)
    }

    /// 선택 보기를 그린다. 선택이 한 장 이하가 되거나 G·Esc를 누르면 격자로 돌아간다.
    pub(super) fn survey_ui(
        &mut self,
        ctx: &egui::Context,
        worker: Option<&Worker>,
        busy: bool,
    ) -> Action {
        let mut action = Action::None;
        let photos = self.survey_photos();
        if photos.len() < 2 {
            self.survey = false;
            return action;
        }
        let mut remove = None;
        let mut activate = None;
        let mut visible = Vec::new();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(crate::theme::CANVAS)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .button("격자")
                        .on_hover_text("격자로 돌아가기 · G · Esc")
                        .clicked()
                    {
                        self.survey = false;
                    }
                    ui.strong(format!("선택 보기 · {}장", photos.len()));
                    ui.weak("← → 이동 · P/X/U·0~5 판정 · / 또는 × 표시로 빼기 · C 비교");
                });
                let area = ui.available_rect_before_wrap();
                let columns = Self::survey_columns(photos.len(), area.size());
                let rows = photos.len().div_ceil(columns);
                let cell = egui::vec2(area.width() / columns as f32, area.height() / rows as f32);
                for (index, photo) in photos.iter().enumerate() {
                    let origin = area.min
                        + egui::vec2(
                            (index % columns) as f32 * cell.x,
                            (index / columns) as f32 * cell.y,
                        );
                    let rect = egui::Rect::from_min_size(origin, cell).shrink(6.0);
                    visible.push((photo.id.clone(), photo.revision));
                    let active = self.keyboard.id.as_ref() == Some(&photo.id);
                    let response = ui.interact(
                        rect,
                        egui::Id::new(("survey", &photo.id)),
                        egui::Sense::click(),
                    );
                    ui.painter().rect_filled(rect, 4.0, crate::theme::PANEL);
                    if let Some(Ok((texture, _))) = self.textures.get(&photo.id).map(|t| &t.pixels)
                    {
                        let image = rect.shrink2(egui::vec2(6.0, 24.0));
                        let size = texture.size_vec2();
                        let scale = (image.width() / size.x).min(image.height() / size.y);
                        let shown = egui::Rect::from_center_size(image.center(), size * scale);
                        ui.painter().image(
                            texture.id(),
                            shown,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                        crate::badges::dim_rejected(ui, shown, &photo.selection);
                    }
                    ui.painter().rect_stroke(
                        rect,
                        4.0,
                        egui::Stroke::new(
                            if active { 2.0_f32 } else { 1.0_f32 },
                            if active {
                                crate::theme::ACCENT
                            } else {
                                crate::theme::BORDER
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    let mut footer =
                        ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(
                            egui::pos2(rect.left() + 6.0, rect.bottom() - 22.0),
                            rect.max,
                        )));
                    footer.horizontal(|ui| {
                        if let Some(click) = crate::badges::row(ui, &photo.selection, true, !busy) {
                            let mut selection = photo.selection.clone();
                            if crate::badges::apply(&mut selection, click) {
                                action = Action::Select(Box::new(library_save(photo, selection)));
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::badges::cross_button(
                                ui,
                                egui::vec2(20.0, 20.0),
                                crate::theme::MUTED,
                                true,
                                "선택 보기에서 빼기",
                            )
                            .on_hover_text("선택 보기에서 빼기 · /")
                            .clicked()
                            {
                                remove = Some(photo.id.clone());
                            }
                        });
                    });
                    if response.clicked() {
                        activate = Some(photo.id.clone());
                    }
                    if response.double_clicked() {
                        action = Action::OpenPhoto(photo.id.clone());
                    }
                }
            });
        if let Some(id) = activate {
            self.keyboard.id = Some(id);
        }
        let index = self
            .keyboard
            .id
            .as_ref()
            .and_then(|id| photos.iter().position(|p| &p.id == id))
            .unwrap_or(0);
        if !busy && !ctx.wants_keyboard_input() && matches!(action, Action::None) {
            let key = |k| crate::workspace_keyboard::pressed(ctx, k, egui::Modifiers::NONE);
            if key(egui::Key::Escape) || key(egui::Key::G) {
                self.survey = false;
            } else if key(egui::Key::ArrowRight) {
                self.keyboard.id = Some(photos[(index + 1).min(photos.len() - 1)].id.clone());
            } else if key(egui::Key::ArrowLeft) {
                self.keyboard.id = Some(photos[index.saturating_sub(1)].id.clone());
            } else if key(egui::Key::Slash) {
                remove = Some(photos[index].id.clone());
            } else if let Some(cull) = crate::lr_keys::cull(ctx) {
                let photo = &photos[index];
                let mut selection = photo.selection.clone();
                if crate::lr_keys::apply_cull(&mut selection, cull) {
                    action = Action::Select(Box::new(library_save(photo, selection)));
                }
                if cull.advance {
                    self.keyboard.id = Some(photos[(index + 1).min(photos.len() - 1)].id.clone());
                }
            }
        }
        if let Some(id) = remove {
            // 빼면 다음 사진이 활성이 된다.
            let position = photos.iter().position(|p| p.id == id).unwrap_or(0);
            self.selected.remove(&id);
            let rest: Vec<_> = photos.iter().filter(|p| p.id != id).collect();
            self.keyboard.id = rest
                .get(position.min(rest.len().saturating_sub(1)))
                .map(|p| p.id.clone());
        }
        self.set_visible(visible, worker);
        self.request_visible(worker);
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 타일 열 수는 영역에 가장 크게 들어가는 값이다.
    #[test]
    fn survey_columns_fit_area() {
        assert_eq!(Grid::survey_columns(1, egui::vec2(1200.0, 800.0)), 1);
        assert_eq!(Grid::survey_columns(2, egui::vec2(1200.0, 800.0)), 2);
        assert_eq!(Grid::survey_columns(4, egui::vec2(1200.0, 800.0)), 2);
        assert!(Grid::survey_columns(9, egui::vec2(1600.0, 800.0)) >= 3);
    }

    /// 선택 보기는 `/`로 활성 사진을 빼며 좁히고 한 장이 남으면 격자로 돌아간다.
    #[test]
    fn survey_removes_active_and_closes_at_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..3 {
            let path = dir.path().join(format!("{i}.RAW"));
            std::fs::write(&path, b"raw").unwrap();
            grid.photos
                .push(db.register(&path, &Default::default()).unwrap());
        }
        grid.query_pending = false;
        grid.selected = grid.photos.iter().map(|p| p.id.clone()).collect();
        grid.open_survey();
        assert!(grid.survey);
        let ctx = egui::Context::default();
        // 누름과 뗌을 함께 보내야 다음 누름이 반복 입력으로 취급되지 않는다.
        let key = |k| {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key: k,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect::<Vec<_>>()
        };
        let run = |grid: &mut Grid, events: Vec<egui::Event>| {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    grid.ui(ctx, None, false);
                },
            );
        };
        run(&mut grid, vec![]);
        run(&mut grid, key(egui::Key::Slash));
        assert_eq!(grid.selected.len(), 2);
        assert!(grid.survey);
        run(&mut grid, key(egui::Key::Slash));
        run(&mut grid, vec![]);
        assert!(!grid.survey, "한 장이 남으면 격자로 돌아간다");
    }
}

#[cfg(test)]
mod rename_delete_tests {
    use super::*;

    /// F2는 커서 사진 이름 창을 열고 Enter로 이름 바꾸기 동작을 낸다. Delete는 선택을 제거 확인에 올린다.
    #[test]
    fn f2_renames_and_delete_asks_to_remove() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut grid = Grid::default();
        for i in 0..2 {
            let path = dir.path().join(format!("{i}.ARW"));
            std::fs::write(&path, b"raw").unwrap();
            grid.photos
                .push(db.register(&path, &Default::default()).unwrap());
        }
        grid.query_pending = false;
        grid.keyboard.id = Some(grid.photos[1].id.clone());
        let ctx = egui::Context::default();
        let press = |key| {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect::<Vec<_>>()
        };
        let run = |grid: &mut Grid, events: Vec<egui::Event>| {
            let mut action = Action::None;
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| action = grid.ui(ctx, None, false),
            );
            action
        };
        run(&mut grid, press(egui::Key::F2));
        assert!(grid.rename.is_some());
        run(&mut grid, vec![]);
        let mut events = vec![egui::Event::Text("x".into())];
        events.extend(press(egui::Key::Enter));
        let mut action = run(&mut grid, events);
        if matches!(action, Action::None) {
            action = run(&mut grid, press(egui::Key::Enter));
        }
        assert!(
            matches!(action, Action::RenamePhoto { ref id, .. } if *id == grid.photos[1].id),
            "{action:?}"
        );
        assert!(grid.rename.is_none());
        grid.selected = [grid.photos[0].id.clone()].into();
        run(&mut grid, press(egui::Key::Delete));
        assert_eq!(grid.remove_pending, Some(vec![grid.photos[0].id.clone()]));
    }
}
