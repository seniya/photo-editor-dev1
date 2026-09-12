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
    ui.collapsing("자르기·수평", |ui| {
        let mut a = spec.adjustments();
        let aspect_id = ui.id().with("crop-aspect");
        let mut aspect = ui
            .data_mut(|d| d.get_persisted::<f32>(aspect_id))
            .unwrap_or(0.0);
        ui.add(egui::Slider::new(&mut a[6], -45.0..=45.0).text("수평 (도)"));
        ui.horizontal(|ui| {
            for (label, ratio) in [
                ("전체", 0.0),
                ("1:1", 1.0),
                ("3:2", 1.5),
                ("4:3", 4.0 / 3.0),
                ("16:9", 16.0 / 9.0),
            ] {
                if ui.selectable_label(aspect == ratio, label).clicked() {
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
            if ui
                .add(
                    egui::Slider::new(&mut a[index], 0.0..=1.0)
                        .text(label)
                        .fixed_decimals(3),
                )
                .changed()
                && aspect > 0.0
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

#[cfg(test)]
mod tests {
    use super::*;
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
