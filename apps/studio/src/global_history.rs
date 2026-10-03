//! 사진별 Ctrl+Z와 분리한 저장 작업의 명시 검토/부분 되돌리기.
use crate::Action;
use photo_catalog::{Catalog, EditOperation, Photo};

#[derive(Clone)]
pub struct Row {
    pub item: EditOperation,
    pub name: String,
    pub selected: bool,
    pub result: Option<String>,
}

#[derive(Default)]
pub struct State {
    pub shown: bool,
    pub rows: Vec<Row>,
    pub message: String,
}

/// 최신 미취소 작업의 사진을 읽고 충돌 사진은 기본 선택하지 않는다.
pub fn review(catalog: &Catalog) -> Result<Vec<Row>, String> {
    catalog
        .latest_edit_operation()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|item| {
            let photo = catalog.load(&item.photo_id).map_err(|e| e.to_string())?;
            let conflict = photo.revision != item.revision || photo.spec != item.after;
            Ok(Row {
                name: photo
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                item,
                selected: !conflict,
                result: conflict.then(|| "다른 저장과 충돌 · 현재 보정을 보존합니다".into()),
            })
        })
        .collect()
}

/// 각 사진을 독립 트랜잭션으로 되돌리고 성공/실패를 별도로 반환한다.
pub fn apply(catalog: &mut Catalog, mut rows: Vec<Row>) -> (Vec<Row>, Vec<Photo>) {
    let mut photos = Vec::new();
    for row in rows.iter_mut().filter(|r| r.selected) {
        row.selected = false;
        row.result = Some(match catalog.undo_edit_operation(&row.item) {
            Ok(()) => match catalog.load(&row.item.photo_id) {
                Ok(photo) => {
                    photos.push(photo);
                    "되돌림 저장 완료 · XMP 동기화 대기".into()
                }
                Err(error) => format!("되돌림 저장 완료 · 재조회 실패: {error}"),
            },
            Err(error) => format!("실패 · {error}"),
        });
    }
    (rows, photos)
}

impl State {
    /// 대상과 전후 차이를 보여주며 선택/읽기만으로 편집을 바꾸지 않는다.
    pub fn ui(&mut self, ctx: &egui::Context, busy: bool) -> Action {
        crate::workspace_keyboard::surface(ctx, "global-history", self.shown);
        if !self.shown {
            return Action::None;
        }
        let mut action = Action::None;
        crate::theme::dialog("사진 간 저장 작업 되돌리기", crate::theme::DIALOG_M).default_width(crate::theme::DIALOG_M)
            .max_width((ctx.content_rect().width()-32.).max(240.)).collapsible(false)
            .constrain_to(ctx.content_rect().shrink(8.)).show(ctx, |ui| {
                ui.weak("Ctrl+Z는 현재 사진만 되돌립니다. 여기서는 마지막 저장 작업의 체크한 사진을 되돌립니다. 선별 값은 유지합니다.");
                ui.label(&self.message);
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let close=crate::theme::button(ui, "닫기");
                        crate::workspace_keyboard::entry(&close,"global-history");
                        if close.clicked() { action=Action::GlobalHistoryClose; }
                        if ui.button("다시 검토").clicked() { action=Action::GlobalHistoryOpen; }
                        if ui.add_enabled(self.rows.iter().any(|r|r.selected),egui::Button::new("체크한 저장 작업 되돌리기")).clicked() { action=Action::GlobalHistoryApply; }
                    });
                    egui::ScrollArea::vertical().max_height((ctx.content_rect().height()-250.).max(100.)).show(ui,|ui| {
                        for row in &mut self.rows {
                            ui.checkbox(&mut row.selected, &row.name);
                            ui.weak(format!("노출 {:.2} → {:.2} · revision {}",row.item.after.exposure_ev(),row.item.before.exposure_ev(),row.item.revision));
                            ui.collapsing("전체 변경 값", |ui| {
                                ui.label(format!("현재 저장 값: {:?}\n복원할 값: {:?}", row.item.after, row.item.before));
                            });
                            if let Some(result)=&row.result { ui.label(result); }
                            ui.separator();
                        }
                        if self.rows.is_empty() { ui.label("되돌릴 저장 작업이 없습니다."); }
                    });
                });
            });
        if !busy
            && !crate::workspace_keyboard::text_input_active(ctx)
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            action = Action::GlobalHistoryClose;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 최소 창/DPI에서도 검토만으로 쓰지 않고 버튼 클릭에서만 명시 적용을 발생시킨다.
    #[test]
    fn review_pointer_at_minimum_scales_is_explicit() {
        for scale in [1., 1.5, 2.] {
            let dir = tempfile::tempdir().unwrap();
            let raw = dir.path().join("테스트 사진.raw");
            std::fs::write(&raw, b"raw").unwrap();
            let mut catalog = Catalog::open(&dir.path().join("db")).unwrap();
            let photo = catalog.register(&raw, &Default::default()).unwrap();
            let mut spec = photo.spec;
            spec.set_exposure_ev(1.);
            catalog.save(&photo.id, 0, &spec, &photo.selection).unwrap();
            let mut state = State {
                shown: true,
                rows: review(&catalog).unwrap(),
                ..Default::default()
            };
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
            let mut point = None;
            for _ in 0..3 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        assert!(matches!(state.ui(ctx, false), Action::None));
                    },
                );
                point = output.shapes.iter().find_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t)
                        if t.galley.text() == "체크한 저장 작업 되돌리기" =>
                    {
                        let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                        assert!(screen.contains_rect(rect));
                        Some(rect.center())
                    }
                    _ => None,
                });
            }
            let point = point.expect("적용 버튼이 보여야 한다");
            let mut action = Action::None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: Default::default(),
                        },
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: Default::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ctx| action = state.ui(ctx, false),
            );
            assert!(matches!(action, Action::GlobalHistoryApply));
            assert_eq!(catalog.load(&photo.id).unwrap().spec, spec);
        }
    }
}
