//! 자동 톤(Lightroom Ctrl+U, roadmap_131 B4).
//!
//! 안내 영상의 칸별 선형 휘도(현재 WB·색 행렬 적용) 분위수로 노출·밝은 영역·어두운 영역·
//! 흰색 계열·검정 계열을 정한다. 결과는 **슬라이더 값**으로 편집 명세에 들어가므로 사용자가
//! 그대로 고치거나 되돌릴 수 있다(제품 목표의 "자동 값 확인·해제"). Lightroom의 자동 톤과 같은
//! 값을 내지 않으며, 한 번 계산으로 끝나는 단순한 규칙이다.
use crate::basic::Slot;
use crate::edit::EditSpec;
use crate::guide::Layer;
use crate::raw_frame::ColorCalibration;

/// 중간 톤 목표(선형). 18% 회색보다 약간 낮게 두어 밝은 장면이 날아가지 않게 한다.
const MID_TARGET: f64 = 0.16;
/// 자동 노출의 절댓값 상한(EV).
const EV_LIMIT: f64 = 3.0;

/// 자동 톤 결과. 모든 값은 편집 명세의 저장 척도다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoTone {
    /// 노출(EV).
    pub exposure_ev: f32,
    /// 밝은 영역(−1~1).
    pub highlights: f32,
    /// 어두운 영역(−1~1).
    pub shadows: f32,
    /// 흰색 계열(−1~1).
    pub whites: f32,
    /// 검정 계열(−1~1).
    pub blacks: f32,
}

impl AutoTone {
    /// 안내 영상 한 층과 현재 WB·색 행렬로 계산한다. 유효한 칸이 없으면 `None`.
    pub fn from_layer(layer: &Layer, color: &ColorCalibration, wb_gains: [f32; 4]) -> Option<Self> {
        let base = normalized(color.effective_multipliers());
        let m = color.rgb_from_camera;
        let mut lums: Vec<f64> = layer
            .cells
            .iter()
            .map(|c| {
                let cam: [f64; 3] =
                    std::array::from_fn(|k| f64::from(c[k]) * base[k] * f64::from(wb_gains[k]));
                let rgb: [f64; 3] = std::array::from_fn(|r| {
                    (0..3)
                        .map(|k| f64::from(m[r * 4 + k]) * cam[k])
                        .sum::<f64>()
                });
                0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
            })
            .filter(|l| l.is_finite() && *l > 0.0)
            .collect();
        if lums.len() < 4 {
            return None;
        }
        lums.sort_by(f64::total_cmp);
        let at = |q: f64| lums[((lums.len() - 1) as f64 * q).round() as usize];
        let (median, p02, p995) = (at(0.5), at(0.02), at(0.995));
        // 노출: 중간값을 목표로 올리거나 내리되, 가장 밝은 0.5%가 크게 넘치지 않게 제한한다.
        let mut ev = (MID_TARGET / median).log2().clamp(-EV_LIMIT, EV_LIMIT);
        let bright = p995 * ev.exp2();
        if bright > 2.0 {
            ev -= (bright / 2.0).log2().min(1.0);
        }
        let gain = ev.exp2();
        let (bright, dark) = (p995 * gain, p02 * gain);
        // 밝은 영역: 넘치는 만큼 눌러 담는다. 어두운 영역: 가장 어두운 2%가 너무 깊으면 띄운다.
        // 선형 0.5는 sRGB 약 0.73이다. 그 위부터 눌러 흰색 근처의 계조를 남긴다.
        let highlights = if bright > 0.5 {
            -((bright - 0.5) / 1.5).clamp(0.0, 1.0) * 0.8
        } else {
            0.0
        };
        let shadows = if dark < 0.01 {
            ((0.01 - dark) / 0.01).clamp(0.0, 1.0) * 0.5
        } else {
            0.0
        };
        // 흰색·검정 계열: 양 끝을 표현 범위 가까이로 편다(넘치면 흰색을 조금 당긴다).
        let whites = if bright < 0.7 {
            ((0.7 - bright) / 0.7).clamp(0.0, 1.0) * 0.6
        } else if bright > 1.0 {
            -((bright - 1.0) / 1.0).clamp(0.0, 1.0) * 0.3
        } else {
            0.0
        };
        let blacks = if dark > 0.02 {
            -((dark - 0.02) / 0.05).clamp(0.0, 1.0) * 0.4
        } else {
            0.0
        };
        Some(Self {
            exposure_ev: ev as f32,
            highlights: highlights as f32,
            shadows: shadows as f32,
            whites: whites as f32,
            blacks: blacks as f32,
        })
    }

    /// 편집 명세에 적용한다. 대비·색·구도 등 다른 값은 그대로 둔다.
    pub fn apply(self, spec: &mut EditSpec) {
        spec.set_exposure_ev(self.exposure_ev);
        spec.set_highlights(self.highlights);
        spec.set_shadows(self.shadows);
        let mut basic = spec.basic();
        basic.set(Slot::Whites, self.whites);
        basic.set(Slot::Blacks, self.blacks);
        spec.set_basic(basic);
    }
}

/// 녹색을 1로 정규화한 승수(R, G, B).
fn normalized(m: [f32; 4]) -> [f64; 3] {
    let g = f64::from(m[1]).max(1e-6);
    [f64::from(m[0]) / g, 1.0, f64::from(m[2]) / g]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 항등 행렬·중성 WB의 가상 캘리브레이션.
    fn color() -> ColorCalibration {
        ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [1.0; 4],
            reference_multipliers: [1.0; 4],
            rgb_from_camera: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        }
    }

    /// 휘도 분포를 가진 층.
    fn layer(values: &[f32]) -> Layer {
        Layer {
            width: values.len() as u32,
            height: 1,
            cells: values.iter().map(|v| [*v, *v, *v, 1.0]).collect(),
        }
    }

    /// 어두운 사진은 노출을 올리고, 밝은 사진은 내리며, 넘치는 밝은 끝은 누른다.
    #[test]
    fn exposure_follows_midtones_and_protects_highlights() {
        let dark: Vec<f32> = (0..100).map(|i| 0.01 + i as f32 * 0.0004).collect();
        let auto = AutoTone::from_layer(&layer(&dark), &color(), [1.0; 4]).unwrap();
        assert!(auto.exposure_ev > 1.5, "{auto:?}");
        let bright: Vec<f32> = (0..100).map(|i| 0.4 + i as f32 * 0.006).collect();
        let auto = AutoTone::from_layer(&layer(&bright), &color(), [1.0; 4]).unwrap();
        assert!(auto.exposure_ev < -0.5, "{auto:?}");
        let contrasty: Vec<f32> = (0..100)
            .map(|i| {
                if i < 50 {
                    0.02
                } else if i < 97 {
                    0.2
                } else {
                    1.0
                }
            })
            .collect();
        let auto = AutoTone::from_layer(&layer(&contrasty), &color(), [1.0; 4]).unwrap();
        assert!(auto.highlights < 0.0, "넘치는 밝은 끝을 누른다: {auto:?}");
        assert!(AutoTone::from_layer(&layer(&[0.0, 0.0]), &color(), [1.0; 4]).is_none());
    }

    /// 적용은 톤 값만 바꾸고 결과는 편집 가능한 슬라이더 값이다.
    #[test]
    fn apply_changes_only_tone_fields() {
        let mut spec = EditSpec::neutral();
        spec.set_contrast(1.4);
        spec.set_wb(0.3, 0.0);
        let auto = AutoTone {
            exposure_ev: 0.7,
            highlights: -0.3,
            shadows: 0.2,
            whites: 0.1,
            blacks: -0.1,
        };
        auto.apply(&mut spec);
        assert_eq!(spec.exposure_ev(), 0.7);
        assert_eq!(spec.contrast(), 1.4);
        assert_eq!(spec.adjustments()[0], 0.3);
        assert_eq!(spec.basic().get(Slot::Whites), 0.1);
    }
}
