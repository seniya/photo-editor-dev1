//! 원본 좌표의 제한 마스크 입력. 사진 위 포인터와 정밀 수치는 같은 명세를 쓴다.
use photo_core::{
    edit::EditSpec, geometry::Geometry, lens::LensTransform, masks::Mask, orientation::Orientation,
};

/// 세션 내 선택 도구를 반환한다. 작업 공간에 영속화하지 않는다.
pub fn active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("mask-draw")))
        .unwrap_or(false)
}

/// 최대4슬롯의 설정/해제·좌표·강도·보정값을 편집한다.
pub fn controls(ui: &mut egui::Ui, spec: &mut EditSpec, allow_draw: bool) -> bool {
    let before = spec.masks();
    let mut masks = before;
    ui.collapsing("국소 마스크", |ui| {
        ui.weak("원본 센서 좌표 · 4개 마스크 · 브러시당 16선분");
        let mut selected = ui
            .ctx()
            .data(|d| d.get_temp::<usize>(egui::Id::new("mask-selected")))
            .unwrap_or(0)
            .min(3);
        ui.horizontal(|ui| {
            for i in 0..4 {
                ui.selectable_value(&mut selected, i, format!("{}", i + 1));
            }
        });
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("mask-selected"), selected));
        ui.horizontal_wrapped(|ui| {
            for (kind, name) in [(1, "선형"), (2, "방사형"), (3, "브러시")] {
                if ui.button(name).clicked() {
                    masks.0[selected] = Mask::new(kind).unwrap();
                }
            }
            if ui.button("삭제").clicked() {
                masks.0[selected] = Mask::default();
            }
        });
        let mut v = masks.0[selected].values();
        if v[0] != 0. {
            let mut enabled = v[1] != 0.;
            let mut invert = v[2] != 0.;
            ui.checkbox(&mut enabled, "활성");
            ui.checkbox(&mut invert, "반전");
            v[1] = u32::from(enabled) as f32;
            v[2] = u32::from(invert) as f32;
            for (i, label) in [
                (3, "강도"),
                (4, "시작 X"),
                (5, "시작 Y"),
                (6, "끝 X"),
                (7, "끝 Y"),
                (8, "페더"),
            ] {
                crate::theme::adjustment(
                    ui,
                    label,
                    &mut v[i],
                    0.0..=1.0,
                    if i == 3 { 1. } else { 0.5 },
                );
            }
            for (i, label) in [(9, "노출 EV"), (10, "빨강 EV"), (11, "파랑 EV")] {
                let bound = if i == 9 { 5. } else { 2. };
                crate::theme::adjustment(ui, label, &mut v[i], -bound..=bound, 0.);
            }
            if let Some(mask) = Mask::from_values(&v) {
                masks.0[selected] = mask;
            } else {
                ui.colored_label(crate::theme::ERROR, "시작과 끝을 다르게 지정하세요.");
            }
            if v[0] == 3. {
                ui.label(format!("사용 선분 {}/16", v[12]));
                if ui.button("브러시 지우기").clicked() {
                    v[12] = 0.;
                    v[16..].fill(0.);
                    masks.0[selected] = Mask::from_values(&v).unwrap();
                }
                let mut settings = ui
                    .ctx()
                    .data(|d| d.get_temp::<[f32; 3]>(egui::Id::new("mask-brush")))
                    .unwrap_or([0.05, 0.5, 1.]);
                crate::theme::adjustment(ui, "크기", &mut settings[0], 0.001..=0.5, 0.05);
                crate::theme::adjustment(ui, "경도", &mut settings[1], 0.0..=1.0, 0.5);
                crate::theme::adjustment(ui, "불투명도", &mut settings[2], 0.0..=1.0, 1.);
                let mut erase = ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(egui::Id::new("mask-erase")))
                    .unwrap_or(false);
                ui.checkbox(&mut erase, "지우개");
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new("mask-brush"), settings);
                    d.insert_temp(egui::Id::new("mask-erase"), erase);
                });
            }
            if allow_draw {
                let mut drawing = active(ui.ctx());
                ui.checkbox(&mut drawing, "사진 위에서 그리기 · Esc 취소");
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), drawing));
            }
        }
    });
    spec.set_masks(masks);
    before != masks
}

/// 표시 좌표를 자르기/수평→렌즈→EXIF 역변환해 정규 센서 좌표로 옮긴다.
pub fn source_point(
    p: [f32; 2],
    size: (u32, u32),
    orientation: Orientation,
    spec: &EditSpec,
) -> Option<[f32; 2]> {
    let oriented = orientation.output_size(size.0, size.1);
    let p = Geometry::new(oriented.0, oriented.1, spec).inverse(p);
    let mut p = LensTransform::new(oriented.0, oriented.1, spec.lens())?.source_coordinates(p)?;
    if orientation.swap_xy {
        p.swap(0, 1);
    }
    if orientation.flip_x {
        p[0] = 1. - p[0];
    }
    if orientation.flip_y {
        p[1] = 1. - p[1];
    }
    Some(p)
}

/// 캔버스를 표시하며 포인터 한 동작을 저장 명세로 만들고 Esc는 동작 이전 값으로 되돌린다.
pub fn canvas(
    ctx: &egui::Context,
    view: &crate::view::ViewState,
    spec: &mut EditSpec,
    size: (u32, u32),
    orientation: Orientation,
    photo_id: &str,
) -> bool {
    let before = spec.masks();
    let identity = egui::Id::new("mask-photo");
    let previous_photo = ctx.data(|d| d.get_temp::<String>(identity));
    let changed_photo = previous_photo.as_deref().is_some_and(|old| old != photo_id);
    if previous_photo.as_deref() != Some(photo_id) {
        ctx.data_mut(|d| {
            d.remove::<(photo_core::masks::Masks, [f32; 2])>(egui::Id::new("mask-stroke"));
            d.insert_temp(identity, photo_id.to_string());
            if changed_photo {
                d.insert_temp(egui::Id::new("mask-draw"), false);
            }
        });
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let area = ui.available_rect_before_wrap();
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("photo-canvas"), area));
            let oriented = orientation.output_size(size.0, size.1);
            let dims = Geometry::new(oriented.0, oriented.1, spec).output_size();
            let ppp = ctx.pixels_per_point();
            let physical = egui::Rect::from_min_max(area.min * ppp, area.max * ppp);
            let r = view.rect(physical, dims, ppp);
            let rect = egui::Rect::from_min_max(r.min / ppp, r.max / ppp);
            let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
            if changed_photo {
                return;
            }
            let slot = ctx
                .data(|d| d.get_temp::<usize>(egui::Id::new("mask-selected")))
                .unwrap_or(0)
                .min(3);
            let stroke_id = egui::Id::new("mask-stroke");
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                if let Some((base, _)) = ctx
                    .data_mut(|d| d.remove_temp::<(photo_core::masks::Masks, [f32; 2])>(stroke_id))
                {
                    spec.set_masks(base);
                }
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), false));
                return;
            }
            if let Some(pos) = response
                .interact_pointer_pos()
                .filter(|p| rect.contains(*p))
            {
                let q = [
                    (pos.x - rect.left()) / rect.width(),
                    (pos.y - rect.top()) / rect.height(),
                ];
                if let Some(p) = source_point(q, size, orientation, spec) {
                    if response.drag_started() || response.clicked() {
                        let start = ctx
                            .input(|i| i.pointer.press_origin())
                            .filter(|pos| rect.contains(*pos))
                            .and_then(|pos| {
                                source_point(
                                    [
                                        (pos.x - rect.left()) / rect.width(),
                                        (pos.y - rect.top()) / rect.height(),
                                    ],
                                    size,
                                    orientation,
                                    spec,
                                )
                            })
                            .unwrap_or(p);
                        ctx.data_mut(|d| d.insert_temp(stroke_id, (spec.masks(), start)));
                    }
                    if response.dragged() || response.clicked() {
                        let (base, last) = ctx
                            .data(|d| d.get_temp::<(photo_core::masks::Masks, [f32; 2])>(stroke_id))
                            .unwrap_or((spec.masks(), p));
                        let mut masks = spec.masks();
                        let mut v = masks.0[slot].values();
                        if v[0] == 3. {
                            let settings = ctx
                                .data(|d| d.get_temp::<[f32; 3]>(egui::Id::new("mask-brush")))
                                .unwrap_or([0.05, 0.5, 1.]);
                            let erase = ctx
                                .data(|d| d.get_temp::<bool>(egui::Id::new("mask-erase")))
                                .unwrap_or(false);
                            if let Some(mask) = masks.0[slot].stroke([
                                last[0],
                                last[1],
                                p[0],
                                p[1],
                                settings[0],
                                settings[1],
                                settings[2] * if erase { -1. } else { 1. },
                            ]) {
                                masks.0[slot] = mask;
                            } else {
                                ui.painter().text(
                                    area.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "선분 상한입니다. 다른 마스크를 사용하세요.",
                                    egui::FontId::proportional(16.),
                                    crate::theme::ERROR,
                                );
                            }
                        } else if v[0] != 0. {
                            let (_, start) = ctx
                                .data(|d| {
                                    d.get_temp::<(photo_core::masks::Masks, [f32; 2])>(stroke_id)
                                })
                                .unwrap_or((base, last));
                            v[4..8].copy_from_slice(&[start[0], start[1], p[0], p[1]]);
                            if let Some(mask) = Mask::from_values(&v) {
                                masks.0[slot] = mask;
                            }
                        }
                        spec.set_masks(masks);
                        ctx.data_mut(|d| {
                            d.insert_temp(stroke_id, (base, if v[0] == 3. { p } else { last }))
                        });
                    }
                }
            }
            // 동일한 역변환으로 선택 마스크를 화면에 겹친다. 출력 명세에는 오버레이가 없다.
            let painter = ui.painter().with_clip_rect(area);
            for y in 0..24 {
                for x in 0..32 {
                    let q = [(x as f32 + 0.5) / 32., (y as f32 + 0.5) / 24.];
                    if let Some(p) = source_point(q, size, orientation, spec) {
                        let w = spec.masks().0[slot].weight(p);
                        if w > 0.01 {
                            let r = egui::Rect::from_min_size(
                                egui::pos2(
                                    rect.left() + x as f32 * rect.width() / 32.,
                                    rect.top() + y as f32 * rect.height() / 24.,
                                ),
                                egui::vec2(rect.width() / 32., rect.height() / 24.),
                            );
                            painter.rect_filled(
                                r,
                                0.,
                                egui::Color32::from_rgba_unmultiplied(255, 50, 50, (w * 70.) as u8),
                            );
                        }
                    }
                }
            }
            if response.drag_stopped() || response.clicked() {
                ctx.data_mut(|d| d.remove::<(photo_core::masks::Masks, [f32; 2])>(stroke_id));
            }
        });
    before != spec.masks()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 실제 egui 포인터/키 이벤트를 동일한 표시 좌표에서 전달한다.
    fn frame(
        ctx: &egui::Context,
        spec: &mut EditSpec,
        dpi: f32,
        events: Vec<egui::Event>,
        photo_id: &str,
    ) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                events,
                viewports: [(
                    egui::ViewportId::ROOT,
                    egui::ViewportInfo {
                        native_pixels_per_point: Some(dpi),
                        ..Default::default()
                    },
                )]
                .into_iter()
                .collect(),
                ..Default::default()
            },
            |ctx| {
                canvas(
                    ctx,
                    &Default::default(),
                    spec,
                    (600, 600),
                    Orientation::NORMAL,
                    photo_id,
                );
            },
        );
    }

    /// 빠른 첫 이동도 눌렀던 점에서 이어지고 DPI별 Escape가 동작 이전 명세를 복원한다.
    #[test]
    fn pointer_first_segment_and_escape_at_three_dpis() {
        for dpi in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            let mut spec = EditSpec::neutral();
            let mut masks = spec.masks();
            masks.0[0] = Mask::new(3).unwrap();
            spec.set_masks(masks);
            let before = spec;
            frame(&ctx, &mut spec, dpi, vec![], "photo-a");
            let area = crate::view::canvas(&ctx).unwrap();
            let start = area.center() - egui::vec2(100., 0.);
            let end = area.center() + egui::vec2(100., 0.);
            frame(
                &ctx,
                &mut spec,
                dpi,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                "photo-a",
            );
            frame(
                &ctx,
                &mut spec,
                dpi,
                vec![egui::Event::PointerMoved(end)],
                "photo-a",
            );
            assert!(
                spec.masks().0[0].weight([0.5, 0.5]) > 0.99,
                "first segment lost at dpi={dpi}"
            );
            frame(
                &ctx,
                &mut spec,
                dpi,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                "photo-a",
            );
            assert_eq!(spec, before);
        }
    }

    /// 같은 포인터가 눌린 채로 사진이 바뀌어도 새 사진에는 선분을 만들지 않는다.
    #[test]
    fn photo_change_cancels_held_pointer() {
        let ctx = egui::Context::default();
        let mut spec = EditSpec::neutral();
        let mut masks = spec.masks();
        masks.0[0] = Mask::new(3).unwrap();
        spec.set_masks(masks);
        let base = spec;
        frame(&ctx, &mut spec, 1., vec![], "photo-a");
        let start = egui::pos2(300., 300.);
        frame(
            &ctx,
            &mut spec,
            1.,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            "photo-a",
        );
        frame(
            &ctx,
            &mut spec,
            1.,
            vec![egui::Event::PointerMoved(egui::pos2(500., 300.))],
            "photo-a",
        );
        assert_ne!(spec, base);
        let mut next = base;
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("mask-draw"), true));
        frame(
            &ctx,
            &mut next,
            1.,
            vec![egui::Event::PointerMoved(egui::pos2(550., 300.))],
            "photo-b",
        );
        assert_eq!(next, base);
        assert!(!active(&ctx));
    }
}
