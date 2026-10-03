//! 기존 CameraLook 고정점의 공개 입력. 입력 초안은 전체 반영 전까지 사진을 바꾸지 않는다.
use photo_core::camera_look::{CameraLook, LOOK_POINTS};

pub struct CurveEditor {
    pub(crate) enabled: bool,
    pub(crate) values: [[String; 3]; LOOK_POINTS],
    channel: usize,
}

impl CurveEditor {
    /// 곡선 없음은 해제 상태로 열고 새 입력의 출발점만 반올림한 직선으로 준비한다.
    pub fn new(look: Option<CameraLook>) -> Self {
        let samples = look
            .map(|c| *c.samples())
            .unwrap_or_else(|| std::array::from_fn(|i| [((i as u32 * 65535 + 16) / 32) as u16; 3]));
        Self {
            enabled: look.is_some(),
            values: samples.map(|p| p.map(|v| v.to_string())),
            channel: 0,
        }
    }

    /// 활성 곡선은 99개 정수·끝점·단조성을 한 번에 확인한다. 해제는 명시적 None이다.
    pub fn result(&self) -> Result<Option<CameraLook>, &'static str> {
        if !self.enabled {
            return Ok(None);
        }
        let mut samples = [[0; 3]; LOOK_POINTS];
        for (source, target) in self.values.iter().zip(&mut samples) {
            for (value, target) in source.iter().zip(target) {
                *target = value
                    .trim()
                    .parse::<u16>()
                    .map_err(|_| "곡선 값은 0~65535의 정수여야 합니다.")?;
            }
        }
        CameraLook::new(samples)
            .map(Some)
            .ok_or("곡선 끝점은 0/65535이고 각 채널은 이전 점 이상이어야 합니다.")
    }

    /// 선택 채널의 입력 오류도 변경으로 표시하며 곡선 없음과 숫자 0을 구분한다.
    fn changed(&self, base: Option<CameraLook>, index: usize) -> bool {
        base.is_none_or(|c| {
            self.values[index][self.channel].trim().parse::<u16>()
                != Ok(c.samples()[index][self.channel])
        })
    }

    /// 원래 곡선과 현재 입력을 같은 축에 그린다. 잘못된 곡선은 그래프에 보정해 그리지 않는다.
    fn graph(&self, ui: &mut egui::Ui, base: Option<CameraLook>) {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().min(440.0), 96.0),
            egui::Sense::hover(),
        );
        let painter = ui.painter_at(rect);
        let position = |i: usize, y: u16| {
            egui::pos2(
                rect.left() + rect.width() * i as f32 / 32.0,
                rect.bottom() - rect.height() * f32::from(y) / 65535.0,
            )
        };
        painter.line_segment(
            [rect.left_bottom(), rect.right_top()],
            egui::Stroke::new(1.0_f32, egui::Color32::DARK_GRAY),
        );
        for (curve, color) in [
            (base, egui::Color32::GRAY),
            (
                self.result().ok().flatten(),
                [
                    egui::Color32::LIGHT_RED,
                    egui::Color32::LIGHT_GREEN,
                    egui::Color32::LIGHT_BLUE,
                ][self.channel],
            ),
        ] {
            if let Some(curve) = curve {
                let points = curve
                    .samples()
                    .iter()
                    .enumerate()
                    .map(|(i, p)| position(i, p[self.channel]))
                    .collect();
                painter.add(egui::Shape::line(points, egui::Stroke::new(1.5_f32, color)));
            }
        }
    }

    /// 채널·그래프·33점 원래 값과 입력을 표시한다. 끝점은 읽기 전용이며 해제도 반영 전 초안이다.
    pub fn ui(&mut self, ui: &mut egui::Ui, base: Option<CameraLook>, changes_only: bool) {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.enabled, "카메라 곡선 사용");
            ui.weak(format!(
                "기준: {}",
                if base.is_some() { "사용" } else { "없음" }
            ));
        });
        ui.horizontal(|ui| {
            for (i, label) in ["R", "G", "B"].iter().enumerate() {
                ui.selectable_value(&mut self.channel, i, *label);
            }
            if ui.button("직선으로 입력").clicked() {
                *self = Self::new(None);
                self.enabled = true;
            }
        });
        self.graph(ui, base);
        ui.weak("입력 i/32 · 출력 정수/65535 · 회색: 기준, 채널색: 입력");
        ui.collapsing("곡선 입력 안내", |ui| {
            ui.label("sRGB 부호값의 곡선입니다. 해제하려면 사용 체크를 끄고 ‘반영’하세요.");
            ui.label("직선도 정수 반올림과 색 변환이 있어 ‘곡선 없음’과 완전히 같지는 않습니다.");
            ui.label("입력 중에는 사진이 바뀌지 않습니다. 모든 활성 채널의 점을 함께 검증합니다.");
        });
        if let Err(error) = self.result() {
            crate::theme::error_text(ui, error);
        }
        if !self.enabled {
            return;
        }
        egui::Grid::new("curve-values").show(ui, |ui| {
            ui.strong("입력축");
            ui.strong("기준");
            ui.strong("입력값");
            ui.end_row();
            for i in 0..LOOK_POINTS {
                if changes_only && !self.changed(base, i) {
                    continue;
                }
                ui.label(format!("{i}/32"));
                ui.weak(
                    base.map(|c| c.samples()[i][self.channel].to_string())
                        .unwrap_or_else(|| "없음".into()),
                );
                ui.add_enabled_ui(i != 0 && i != 32, |ui| {
                    ui.add_sized(
                        [130.0, 28.0],
                        crate::theme::field(egui::TextEdit::singleline(
                            &mut self.values[i][self.channel],
                        ))
                        .id(egui::Id::new("curve-input").with((i, self.channel)))
                        .char_limit(16),
                    );
                });
                ui.end_row();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 숨은 채널·범위·끝점·역전 오류는 수정 없이 거부하고 해제는 잘못된 초안을 적용하지 않는다.
    #[test]
    fn validates_every_point_and_distinguishes_absent_from_straight() {
        let mut edit = CurveEditor::new(None);
        assert_eq!(edit.result().unwrap(), None);
        edit.enabled = true;
        let straight = edit.result().unwrap().unwrap();
        assert_ne!(straight.map(0.5, 0), 0.5);
        for (i, channel, value) in [
            (1, 0, "-1"),
            (1, 1, "65536"),
            (1, 2, "1.5"),
            (1, 0, "NaN"),
            (0, 0, "1"),
            (32, 0, "65534"),
            (16, 2, "0"),
        ] {
            edit = CurveEditor::new(Some(straight));
            edit.values[i][channel] = value.into();
            assert!(edit.result().is_err(), "{i} {channel} {value}");
            assert_eq!(edit.values[i][channel], value);
            edit.enabled = false;
            assert_eq!(edit.result().unwrap(), None);
        }
        edit = CurveEditor::new(Some(straight));
        edit.values[16][0] = straight.samples()[15][0].to_string();
        assert!(edit.result().is_ok(), "같은 높이의 점은 허용");
    }
}
