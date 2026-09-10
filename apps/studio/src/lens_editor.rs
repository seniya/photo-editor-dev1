//! 수동 렌즈 그룹. 일반 슬라이더와 정밀 값은 같은 검증된 명세를 사용한다.
use photo_core::{
    edit::EditSpec,
    lens::{Lens, NEUTRAL},
    preset::Field,
};

/// 렌즈 여섯 필드와 전체 그룹 초기화를 표시하고 실제 명세 변경만 반환한다.
pub fn ui(ui: &mut egui::Ui, spec: &mut EditSpec) -> bool {
    let before = spec.lens();
    let mut values = before.values();
    ui.weak("수동 보정 · 자동 렌즈 프로파일 아님");
    ui.weak("화면 맞춤은 축소 표본이며 출력은 원본 해상도에서 계산합니다.");
    ui.weak("양의 왜곡은 바깥 표본, 음의 왜곡은 중심 표본을 사용합니다. 빈 가장자리는 검정이며 자르기로 제외할 수 있습니다.");
    if before != Lens::default() {
        ui.label("렌즈 설정 변경됨");
    }
    for (i, (min, max)) in [
        (-0.25, 0.5),
        (0.25, 0.75),
        (0.25, 0.75),
        (0.0, 3.0),
        (0.25, 2.0),
        (0.1, 0.9),
    ]
    .into_iter()
    .enumerate()
    {
        crate::theme::adjustment(
            ui,
            &Field::Lens(i).label(),
            &mut values[i],
            min..=max,
            NEUTRAL[i],
        );
    }
    if ui.button("렌즈 그룹 초기화").clicked() {
        values = NEUTRAL;
    }
    if let Some(lens) = Lens::new(values) {
        spec.set_lens(lens);
    }
    before != spec.lens()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 최소 논리 창의 실제 렌즈 그룹을 입력 이벤트와 함께 구성한다.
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
                egui::SidePanel::right("lens-test-panel")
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

    /// 세 배율의 최소 창에서 슬라이더 입력과 그룹 초기화가 렌즈만 바꾼다.
    #[test]
    fn lens_controls_pointer_reset_and_minimum_window() {
        for ppp in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(ppp);
            crate::fonts::install_korean(&ctx);
            crate::theme::install(&ctx);
            let mut spec = EditSpec::neutral();
            spec.set_exposure_ev(1.0);
            spec.set_lens(Lens::new([0.2, 0.4, 0.6, 1.0, 1.0, 0.5]).unwrap());
            let mut output = frame(&ctx, &mut spec, vec![]);
            for _ in 0..3 {
                output = frame(&ctx, &mut spec, vec![]);
            }
            let label = point(&output, "렌즈 왜곡");
            let pos = egui::pos2(610.0, label.y + 23.0);
            let before = spec.lens();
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
            assert_ne!(spec.lens(), before, "슬라이더가 입력을 받지 못함");
            let reset = point(&output, "렌즈 그룹 초기화");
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
            assert_eq!(spec.lens(), Lens::default());
            assert_eq!(spec.exposure_ev(), 1.0);
        }
    }
}
