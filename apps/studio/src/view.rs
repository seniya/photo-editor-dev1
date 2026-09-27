//! 출력과 분리된 확대·팬 및 구도 조작.
use photo_core::{edit::EditSpec, geometry::Geometry};

#[derive(Clone)]
pub struct ViewState {
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub native: bool,
}

impl Default for ViewState {
    /// 사진 전환 시 화면 맞춤으로 시작한다.
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            native: false,
        }
    }
}

impl ViewState {
    /// 물리 픽셀 공간의 표시 사각형. 100%는 원본 한 픽셀을 화면 한 픽셀에 대응한다.
    pub fn rect(&self, area: egui::Rect, image: (u32, u32), ppp: f32) -> egui::Rect {
        let size = egui::vec2(image.0 as f32, image.1 as f32);
        let base = if self.native {
            1.0
        } else {
            (area.width() / size.x).min(area.height() / size.y)
        };
        egui::Rect::from_center_size(area.center() + self.pan * ppp, size * base * self.zoom)
    }

    /// 포인터 아래 사진 지점을 유지하며 확대한다.
    fn zoom_at(&mut self, factor: f32, pointer: egui::Pos2, center: egui::Pos2) {
        let next = (self.zoom * factor).clamp(0.1, 16.0);
        let ratio = next / self.zoom;
        self.pan = (self.pan + (center - pointer)) * ratio + (pointer - center);
        self.zoom = next;
    }

    /// 중앙 사진 영역만 입력을 받아 패널 스크롤과 팬을 분리한다.
    pub fn ui(&mut self, ctx: &egui::Context, enabled: bool) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("photo-canvas"), rect));
                if !enabled {
                    ui.disable();
                }
                let response = ui.allocate_rect(rect, egui::Sense::drag());
                if response.dragged() {
                    self.pan += ui.input(|i| i.pointer.delta());
                }
                if enabled && response.hovered() {
                    let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll != 0.0 {
                        self.zoom_at(
                            (scroll * 0.003).exp(),
                            response.hover_pos().unwrap_or(rect.center()),
                            rect.center(),
                        );
                    }
                }
                if response.double_clicked() {
                    *self = Self::default();
                }
            });
    }
}

/// 수평과 정규화 사각형을 유효한 원자 단위로 바꾸며 전체/고정 비율을 제공한다.
pub fn crop_ui(ui: &mut egui::Ui, spec: &mut EditSpec, size: (u32, u32)) -> bool {
    let before = *spec;
    egui::CollapsingHeader::new(egui::RichText::new("자르기·수평").strong())
        .default_open(true)
        .show_unindented(ui, |ui| {
            let id = egui::Id::new("crop-overlay-enabled");
            let mut enabled = ui.ctx().data(|d| d.get_temp::<bool>(id).unwrap_or(true));
            if ui
                .button(if enabled {
                    "자르기 완료 · 결과 보기"
                } else {
                    "사진 위에서 자르기 조절"
                })
                .clicked()
            {
                enabled = !enabled;
            }
            ui.ctx().data_mut(|d| {
                d.insert_temp(id, enabled);
                d.insert_temp(egui::Id::new("crop-active"), enabled);
            });
            ui.weak("모서리·변을 끌어 자르고, 안쪽을 끌어 이동합니다. Esc: 현재 드래그 취소");
            let mut a = spec.adjustments();
            let aspect_id = egui::Id::new("crop-aspect");
            let mut aspect = ui
                .data_mut(|d| d.get_persisted::<f32>(aspect_id))
                .unwrap_or(0.0);
            crate::theme::adjustment(ui, "수평 · 도", &mut a[6], -45.0..=45.0, 0.0);
            ui.label(egui::RichText::new("자르기 비율").strong());
            ui.horizontal_wrapped(|ui| {
                for (label, ratio) in [
                    ("자유", 0.0),
                    ("1:1", 1.0),
                    ("3:2", 1.5),
                    ("4:3", 4.0 / 3.0),
                    ("16:9", 16.0 / 9.0),
                ] {
                    if ui
                        .add(egui::Button::selectable(aspect == ratio, label).frame(true))
                        .clicked()
                    {
                        aspect = ratio;
                        a[2..6].copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
                        if ratio > 0.0 {
                            let source = size.0 as f32 / size.1.max(1) as f32;
                            if source > ratio {
                                let margin = (1.0 - ratio / source) * 0.5;
                                a[2] = margin;
                                a[4] = 1.0 - margin;
                            } else {
                                let margin = (1.0 - source / ratio) * 0.5;
                                a[3] = margin;
                                a[5] = 1.0 - margin;
                            }
                        }
                    }
                }
            });
            for (index, label) in [(2, "왼쪽"), (3, "위"), (4, "오른쪽"), (5, "아래")] {
                if crate::theme::adjustment(
                    ui,
                    label,
                    &mut a[index],
                    0.0..=1.0,
                    if index < 4 { 0.0 } else { 1.0 },
                ) && aspect > 0.0
                {
                    constrain_aspect(&mut a, aspect, size, index);
                }
            }
            if aspect > 0.0 && ui.button("비율 잠금 해제").clicked() {
                aspect = 0.0;
            }
            if ui.button("구도 초기화").clicked() {
                aspect = 0.0;
                a[2..].copy_from_slice(&[0.0, 0.0, 1.0, 1.0, 0.0]);
            }
            ui.data_mut(|d| d.insert_persisted(aspect_id, aspect));
            if !spec.set_adjustments(a) {
                ui.label("자르기 폭과 높이는 각각 1% 이상이어야 합니다.");
            }
            let (w, h) = Geometry::new(size.0, size.1, spec).output_size();
            ui.label(format!("출력 영역 {w} × {h}"));
        });
    before != *spec
}

/// 선택한 실제 픽셀 비율을 유지하며 반대 축을 조절하고 이미지 경계 안에 둔다.
fn constrain_aspect(a: &mut [f32; 7], aspect: f32, size: (u32, u32), edge: usize) {
    if a[4] - a[2] < 0.01 || a[5] - a[3] < 0.01 {
        return;
    }
    let ratio = aspect * size.1.max(1) as f32 / size.0.max(1) as f32;
    let (mut w, mut h) = if edge == 2 || edge == 4 {
        (a[4] - a[2], (a[4] - a[2]) / ratio)
    } else {
        ((a[5] - a[3]) * ratio, a[5] - a[3])
    };
    let factor = 1.0_f32.min(1.0 / w).min(1.0 / h);
    w *= factor;
    h *= factor;
    let cx = ((a[2] + a[4]) * 0.5).clamp(w * 0.5, 1.0 - w * 0.5);
    let cy = ((a[3] + a[5]) * 0.5).clamp(h * 0.5, 1.0 - h * 0.5);
    a[2..6].copy_from_slice(&[cx - w * 0.5, cy - h * 0.5, cx + w * 0.5, cy + h * 0.5]);
}

/// 입력과 GPU 표시가 공유하는 최신 논리 사진 영역을 반환한다.
pub fn canvas(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp(egui::Id::new("photo-canvas")))
}

/// 사진 전환 시 이전 사진의 비율 잠금·드래그를 해제한다. 편집값은 사진별 정본을 따른다.
pub fn prepare_crop_photo(ctx: &egui::Context, photo_id: &str) {
    let id = egui::Id::new("crop-photo");
    ctx.data_mut(|d| {
        let previous = d.get_temp::<String>(id);
        if previous.as_deref() != Some(photo_id) {
            if let Some(previous) = previous {
                d.remove::<CropDrag>(egui::Id::new(("crop-drag", previous.as_str())));
            }
            d.remove::<f32>(egui::Id::new("crop-aspect"));
            d.insert_temp(id, photo_id.to_owned());
        }
    });
}

/// 현재 프레임에서 자르기 도구가 사진 입력을 소유하는지 확인한다.
pub fn crop_active(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::new("crop-active"))
            .unwrap_or(false)
    })
}

/// 자르기 도구의 한 프레임 표시 상태를 초기화해 탭·패널 전환 시 입력을 반환한다.
pub fn clear_crop_frame(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("crop-active"), false);
        d.remove::<egui::Rect>(egui::Id::new("crop-image-rect"));
    });
}

/// 원본 전체를 그릴 때만 구도를 중립화한다. 편집 명세와 저장값은 바꾸지 않는다.
pub fn crop_display_spec(spec: &EditSpec) -> EditSpec {
    let mut result = *spec;
    let mut a = result.adjustments();
    a[2..].copy_from_slice(&[0.0, 0.0, 1.0, 1.0, 0.0]);
    result.set_adjustments(a);
    result
}

/// 표시와 입력이 공유하는 사진 영역. 편집 중에는 원본 방향 비율로 맞춘다.
pub fn crop_image_rect(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp(egui::Id::new("crop-image-rect")))
}

#[derive(Clone)]
struct CropDrag {
    start: EditSpec,
    pointer: [f32; 2],
    handle: usize,
}

/// 방향 적용 원본 좌표를 수평 보정 후의 전체 자르기 좌표로 바꾼다.
fn crop_pointer(pos: egui::Pos2, rect: egui::Rect, size: (u32, u32), spec: &EditSpec) -> [f32; 2] {
    let mut full = *spec;
    let mut a = full.adjustments();
    a[2..6].copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
    full.set_adjustments(a);
    Geometry::new(size.0, size.1, &full).forward([
        (pos.x - rect.left()) / rect.width(),
        (pos.y - rect.top()) / rect.height(),
    ])
}

/// 시작값 기준 이동으로 프레임별 누적 오차를 막고 최소 영역·원본 경계를 지킨다.
fn drag_crop(drag: &CropDrag, pointer: [f32; 2], aspect: f32, size: (u32, u32)) -> EditSpec {
    let mut result = drag.start;
    let mut a = result.adjustments();
    let dx = pointer[0] - drag.pointer[0];
    let dy = pointer[1] - drag.pointer[1];
    if drag.handle == 8 {
        let dx = dx.clamp(-a[2], 1.0 - a[4]);
        let dy = dy.clamp(-a[3], 1.0 - a[5]);
        a[2] += dx;
        a[4] += dx;
        a[3] += dy;
        a[5] += dy;
    } else {
        // 시계 방향: 왼쪽 위, 위, 오른쪽 위, 오른쪽, 오른쪽 아래, 아래, 왼쪽 아래, 왼쪽.
        if matches!(drag.handle, 0 | 6 | 7) {
            a[2] = (a[2] + dx).clamp(0.0, a[4] - 0.01);
        }
        if matches!(drag.handle, 2..=4) {
            a[4] = (a[4] + dx).clamp(a[2] + 0.01, 1.0);
        }
        if matches!(drag.handle, 0..=2) {
            a[3] = (a[3] + dy).clamp(0.0, a[5] - 0.01);
        }
        if matches!(drag.handle, 4..=6) {
            a[5] = (a[5] + dy).clamp(a[3] + 0.01, 1.0);
        }
        if aspect > 0.0 {
            constrain_aspect(
                &mut a,
                aspect,
                size,
                if matches!(drag.handle, 1 | 5) { 3 } else { 2 },
            );
        }
    }
    result.set_adjustments(a);
    result
}

/// 원본 위에 출력과 동일한 역변환 격자를 그리고 모서리·변·내부 드래그를 편집에 연결한다.
pub fn crop_canvas(
    ctx: &egui::Context,
    spec: &mut EditSpec,
    size: (u32, u32),
    photo_id: &str,
    enabled: bool,
) -> bool {
    let before = *spec;
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let area = ui.available_rect_before_wrap();
            let rect = ViewState::default().rect(area.shrink(24.0), size, 1.0);
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("photo-canvas"), area);
                d.insert_temp(egui::Id::new("crop-image-rect"), rect);
            });
            let response = ui.allocate_rect(area, egui::Sense::drag());
            let id = egui::Id::new(("crop-drag", photo_id));
            let geometry = Geometry::new(size.0, size.1, spec);
            let point = |uv| {
                let p = geometry.inverse(uv);
                rect.min + egui::vec2(p[0] * rect.width(), p[1] * rect.height())
            };
            let handles = [
                [0., 0.],
                [0.5, 0.],
                [1., 0.],
                [1., 0.5],
                [1., 1.],
                [0.5, 1.],
                [0., 1.],
                [0., 0.5],
            ]
            .map(point);
            if enabled
                && response.drag_started()
                && let Some(pos) = ui.input(|i| i.pointer.press_origin())
            {
                let handle = handles.iter().position(|p| p.distance(pos) <= 14.0);
                let p = crop_pointer(pos, rect, size, spec);
                let a = spec.adjustments();
                if let Some(handle) = handle.or_else(|| {
                    (p[0] >= a[2] && p[0] <= a[4] && p[1] >= a[3] && p[1] <= a[5]).then_some(8)
                }) {
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            id,
                            CropDrag {
                                start: *spec,
                                pointer: p,
                                handle,
                            },
                        )
                    });
                }
            }
            if let Some(drag) = ctx.data(|d| d.get_temp::<CropDrag>(id)) {
                if !enabled || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    *spec = drag.start;
                    ctx.data_mut(|d| d.remove::<CropDrag>(id));
                } else {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let aspect = ctx
                            .data_mut(|d| d.get_persisted::<f32>(egui::Id::new("crop-aspect")))
                            .unwrap_or(0.0);
                        *spec = drag_crop(
                            &drag,
                            crop_pointer(pos, rect, size, &drag.start),
                            aspect,
                            size,
                        );
                    }
                    if response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                        ctx.data_mut(|d| d.remove::<CropDrag>(id));
                    }
                }
            }
            let geometry = Geometry::new(size.0, size.1, spec);
            let point = |uv| {
                let p = geometry.inverse(uv);
                rect.min + egui::vec2(p[0] * rect.width(), p[1] * rect.height())
            };
            let corners = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(point);
            let outer = [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ];
            let painter = ui.painter().with_clip_rect(area);
            // 한 메시로 음영을 이어 그려 삼각형 사이의 반투명 안티앨리어싱 이음선을 없앤다.
            let mut shade = egui::Mesh::default();
            for pos in outer.into_iter().chain(corners) {
                shade.colored_vertex(pos, egui::Color32::from_black_alpha(150));
            }
            for i in 0..4_u32 {
                let j = (i + 1) % 4;
                shade.add_triangle(i, j, j + 4);
                shade.add_triangle(i, j + 4, i + 4);
            }
            painter.add(egui::Shape::mesh(shade));
            for i in 0..=3 {
                let t = i as f32 / 3.0;
                for line in [
                    [point([t, 0.]), point([t, 1.])],
                    [point([0., t]), point([1., t])],
                ] {
                    painter.line_segment(
                        line,
                        egui::Stroke::new(3.0_f32, egui::Color32::from_black_alpha(170)),
                    );
                    painter.line_segment(line, egui::Stroke::new(1.0_f32, egui::Color32::WHITE));
                }
            }
            for uv in [
                [0., 0.],
                [0.5, 0.],
                [1., 0.],
                [1., 0.5],
                [1., 1.],
                [0.5, 1.],
                [0., 1.],
                [0., 0.5],
            ] {
                painter.circle(
                    point(uv),
                    4.5,
                    egui::Color32::WHITE,
                    egui::Stroke::new(1.0_f32, egui::Color32::BLACK),
                );
            }
            if enabled && response.hovered() {
                let handle = response
                    .hover_pos()
                    .and_then(|pos| handles.iter().position(|p| p.distance(pos) <= 14.0));
                ctx.set_cursor_icon(match handle {
                    Some(0 | 4) => egui::CursorIcon::ResizeNwSe,
                    Some(2 | 6) => egui::CursorIcon::ResizeNeSw,
                    Some(1 | 5) => egui::CursorIcon::ResizeVertical,
                    Some(3 | 7) => egui::CursorIcon::ResizeHorizontal,
                    _ => egui::CursorIcon::Move,
                });
            }
        });
    before != *spec
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 다른 사진으로 전환하면 이전 비율과 미완료 드래그를 이어받지 않는다.
    #[test]
    fn crop_photo_switch_clears_only_interaction_state() {
        let ctx = egui::Context::default();
        prepare_crop_photo(&ctx, "first");
        ctx.data_mut(|d| {
            d.insert_persisted(egui::Id::new("crop-aspect"), 1.5_f32);
            d.insert_temp(
                egui::Id::new(("crop-drag", "first")),
                CropDrag {
                    start: EditSpec::neutral(),
                    pointer: [0., 0.],
                    handle: 0,
                },
            );
        });
        prepare_crop_photo(&ctx, "first");
        assert_eq!(
            ctx.data_mut(|d| d.get_persisted::<f32>(egui::Id::new("crop-aspect"))),
            Some(1.5)
        );
        prepare_crop_photo(&ctx, "second");
        assert_eq!(
            ctx.data_mut(|d| d.get_persisted::<f32>(egui::Id::new("crop-aspect"))),
            None
        );
        assert!(
            ctx.data(|d| d.get_temp::<CropDrag>(egui::Id::new(("crop-drag", "first"))))
                .is_none()
        );
    }

    /// 출력 역변환과 격자 좌표가 가로·세로 원본, 수평 각도, 자르기 위치에서 왕복한다.
    #[test]
    fn crop_overlay_matches_export_geometry() {
        for size in [(600, 400), (400, 600)] {
            for angle in [-45.0, -12.0, 0.0, 31.0, 45.0] {
                let mut spec = EditSpec::neutral();
                spec.set_adjustments([0.2, -0.3, 0.1, 0.2, 0.9, 0.8, angle]);
                let rect =
                    egui::Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(800.0, 500.0));
                let geometry = Geometry::new(size.0, size.1, &spec);
                for uv in [[0., 0.], [1., 0.], [1., 1.], [0., 1.], [0.5, 0.5]] {
                    let source = geometry.inverse(uv);
                    let p = crop_pointer(
                        rect.min + egui::vec2(source[0] * rect.width(), source[1] * rect.height()),
                        rect,
                        size,
                        &spec,
                    );
                    assert!((p[0] - (0.1 + uv[0] * 0.8)).abs() < 0.00001);
                    assert!((p[1] - (0.2 + uv[1] * 0.6)).abs() < 0.00001);
                }
                let display = crop_display_spec(&spec);
                assert_eq!(&display.adjustments()[..2], &spec.adjustments()[..2]);
                assert_eq!(&display.adjustments()[2..], &[0., 0., 1., 1., 0.]);
            }
        }
    }

    /// 이동은 크기를 유지하고 모든 손잡이는 경계 안에서 비율 잠금과 최소 영역을 지킨다.
    #[test]
    fn crop_drag_bounds_and_aspect_lock() {
        let mut start = EditSpec::neutral();
        start.set_adjustments([0., 0., 0.2, 0.2, 0.8, 0.8, 12.]);
        for handle in 0..=8 {
            for pointer in [[-2., -2.], [2., 2.], [0.55, 0.6]] {
                let drag = CropDrag {
                    start,
                    pointer: [0.5, 0.5],
                    handle,
                };
                let result = drag_crop(&drag, pointer, 1.5, (600, 400));
                let a = result.adjustments();
                assert!(a[2] >= 0.0 && a[3] >= 0.0 && a[4] <= 1.0 && a[5] <= 1.0);
                assert!(a[4] - a[2] >= 0.00999 && a[5] - a[3] >= 0.00999);
                assert!(((a[4] - a[2]) / (a[5] - a[3]) - 1.0).abs() < 0.001);
                if handle == 8 {
                    assert!((a[4] - a[2] - 0.6).abs() < 0.00001);
                }
                assert_eq!(a[6], 12.0);
            }
        }
    }

    /// 실제 포인터로 크기 변경·이동·Esc 취소를 검사하고 DPI와 비활성 입력 경계를 확인한다.
    #[test]
    fn crop_canvas_pointer_resize_move_cancel_and_disabled() {
        for ppp in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(ppp);
            let mut spec = EditSpec::neutral();
            let frame = |spec: &mut EditSpec, events, enabled| {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800., 600.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        crop_canvas(ctx, spec, (600, 400), "test", enabled);
                    },
                );
            };
            for _ in 0..3 {
                frame(&mut spec, vec![], true);
            }
            let rect = crop_image_rect(&ctx).unwrap();
            let start = rect.left_top();
            let end = start + rect.size() * 0.15;
            frame(&mut spec, crop_pointer_events(start, true), true);
            frame(&mut spec, vec![egui::Event::PointerMoved(end)], true);
            frame(&mut spec, crop_pointer_events(end, false), true);
            assert!(
                (spec.adjustments()[2] - 0.15).abs() < 0.001,
                "{:?}",
                spec.adjustments()
            );
            assert!((spec.adjustments()[3] - 0.15).abs() < 0.001);
            let saved = spec;
            frame(&mut spec, crop_pointer_events(rect.center(), true), true);
            frame(
                &mut spec,
                vec![egui::Event::PointerMoved(
                    rect.center() - egui::vec2(25., 25.),
                )],
                true,
            );
            assert_ne!(spec, saved);
            frame(
                &mut spec,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                true,
            );
            assert_eq!(spec, saved);
            frame(&mut spec, crop_pointer_events(rect.center(), false), true);
            frame(&mut spec, crop_pointer_events(rect.center(), true), false);
            frame(
                &mut spec,
                vec![egui::Event::PointerMoved(
                    rect.center() - egui::vec2(25., 25.),
                )],
                false,
            );
            frame(&mut spec, crop_pointer_events(rect.center(), false), false);
            assert_eq!(spec, saved);
            clear_crop_frame(&ctx);
            assert!(!crop_active(&ctx));
            assert!(crop_image_rect(&ctx).is_none());
        }
    }

    /// 포인터 이동과 주 단추 상태를 실제 egui 입력 이벤트로 구성한다.
    fn crop_pointer_events(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    /// 가로·세로 변을 바꿔도 실제 픽셀 비율과 경계를 유지한다.
    #[test]
    fn aspect_lock_respects_dimensions_and_edges() {
        for edge in 2..6 {
            let mut a = [0.0, 0.0, 0.1, 0.2, 0.9, 0.8, 15.0];
            constrain_aspect(&mut a, 1.0, (1200, 800), edge);
            assert!(((a[4] - a[2]) * 1200.0 - (a[5] - a[3]) * 800.0).abs() < 0.01);
            assert!(a[2..6].iter().all(|v| (0.0..=1.0).contains(v)));
        }
    }

    /// 고 DPI에서도 100% 픽셀 크기를 지키며 포인터 중심 확대를 보존한다.
    #[test]
    fn native_pixels_and_anchor() {
        let mut view = ViewState {
            native: true,
            ..Default::default()
        };
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        assert_eq!(
            view.rect(area, (1200, 900), 2.0).size(),
            egui::vec2(1200.0, 900.0)
        );
        view.zoom_at(2.0, egui::pos2(500.0, 300.0), area.center());
        assert_eq!(view.pan, egui::vec2(-100.0, 0.0));
        assert_eq!(view.zoom, 2.0);
    }
}
