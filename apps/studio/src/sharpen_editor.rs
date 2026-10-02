//! 수동 선명화 그룹과 명시적 초기화.
use photo_core::{
    edit::EditSpec,
    preset::Field,
    sharpen::{NEUTRAL, Sharpen},
};
/// 검증된 세 값을 기존 편집/undo 경로로 전달한다.
pub fn ui(ui: &mut egui::Ui, spec: &mut EditSpec) -> bool {
    let before = spec.sharpen();
    let mut values = before.values();
    crate::theme::help(
        ui,
        "100% 보기에서 전후를 비교하세요. 강도를 높이면 노이즈와 밝은 테두리가 늘 수 있습니다. 반경은 원본의 정수 픽셀입니다.",
    );
    for i in 0..3 {
        crate::theme::adjustment(
            ui,
            &Field::Sharpen(i).label(),
            &mut values[i],
            [0.0..=2.0, 1.0..=3.0, 0.0..=0.2][i].clone(),
            NEUTRAL[i],
        );
    }
    if ui.button("선명화 그룹 초기화").clicked() {
        values = NEUTRAL;
    }
    values[1] = values[1].round();
    if let Some(value) = Sharpen::new(values) {
        spec.set_sharpen(value);
    }
    spec.sharpen() != before
}
#[cfg(test)]
mod tests {
    use super::*;

    /// 최소 논리 창의 실제 선명화 그룹을 입력 이벤트와 함께 구성한다.
    fn frame(
        ctx: &egui::Context,
        spec: &mut EditSpec,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::SidePanel::right("sharpen-test-panel")
                    .exact_width(312.0)
                    .show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            super::ui(ui, spec);
                        });
                    });
            },
        )
    }

    /// 실제 텍스트가 그려진 범위에서만 포인터 대상을 찾는다.
    fn point(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                    assert!(shape.clip_rect.contains_rect(rect), "잘린 컨트롤: {label}");
                    Some(rect.center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("컨트롤 없음: {label}"))
    }

    /// 세 배율의 최소 창에서 슬라이더 입력과 그룹 초기화가 선명화만 바꾼다.
    #[test]
    fn sharpen_controls_pointer_reset_and_minimum_window() {
        for ppp in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(ppp);
            crate::fonts::install_korean(&ctx);
            crate::theme::install(&ctx);
            let mut spec = EditSpec::neutral();
            spec.set_exposure_ev(1.0);
            spec.set_sharpen(Sharpen::new([0.2, 2.0, 0.06]).unwrap());
            let mut output = frame(&ctx, &mut spec, vec![]);
            for _ in 0..3 {
                output = frame(&ctx, &mut spec, vec![]);
            }
            let label = point(&output, "선명화 강도");
            let pos = egui::pos2(610.0, label.y + 23.0);
            let before = spec.sharpen();
            for pressed in [true, false] {
                output = frame(
                    &ctx,
                    &mut spec,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            assert_ne!(spec.sharpen(), before, "슬라이더가 입력을 받지 못함");
            let reset = point(&output, "선명화 그룹 초기화");
            for pressed in [true, false] {
                let _ = frame(
                    &ctx,
                    &mut spec,
                    vec![
                        egui::Event::PointerMoved(reset),
                        egui::Event::PointerButton {
                            pos: reset,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            assert_eq!(spec.sharpen(), Sharpen::default());
            assert_eq!(spec.exposure_ev(), 1.0);
        }
    }
}
