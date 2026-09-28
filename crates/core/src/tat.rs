//! 대상 조정 도구(Lightroom TAT, roadmap_131 E4).
//!
//! 사진 위 한 점을 누르고 위·아래로 끌면 그 점의 색이 속한 색상 믹서 밴드(또는 밝기가 속한
//! 파라메트릭 곡선 구간)를 조절한다. 한 점이 여러 밴드에 걸치면 셰이더와 같은 가중치로 나눠
//! 움직인다. 누른 순간의 편집을 기준으로 끈 거리만큼 더하므로 끄는 동안 값이 누적되지 않는다.
use crate::edit::{EditSpec, HSL_GAIN_LIMIT, HSL_HUE_LIMIT};
use crate::extension::Slot;
use crate::raw_frame::ColorCalibration;

/// 조절 대상.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// 색상 믹서 색조.
    Hue,
    /// 색상 믹서 채도.
    Saturation,
    /// 색상 믹서 광도.
    Luminance,
    /// 파라메트릭 곡선 구간.
    Curve,
}

/// 한 번의 끌기. 누른 점의 가중치와 누른 순간의 편집을 기억한다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    /// 조절 대상.
    pub target: Target,
    /// 밴드(0~5 기본, 6 주황, 7 보라) 또는 곡선 구간(0 어두운 영역 ~ 3 밝은 영역) 가중치.
    pub weights: [f32; 8],
    /// 누른 순간의 편집.
    pub start: EditSpec,
}

/// Rec.709 순수 빨강의 Cb·Cr 각도(회전 수). 셰이더 `HSL_RED_TURNS`와 같다.
const RED_TURNS: f32 = 0.2859;

/// 카메라 RGB 표본을 현재 WB·색 행렬로 선형 sRGB로 바꾼다(자동 톤과 같은 식).
pub fn camera_to_linear(
    color: &ColorCalibration,
    wb_gains: [f32; 4],
    camera: [f32; 3],
) -> [f32; 3] {
    let m = color.effective_multipliers();
    let g = if m[1].is_finite() && m[1] > 0.0 {
        m[1]
    } else {
        1.0
    };
    let cam: [f32; 3] = std::array::from_fn(|k| camera[k] * (m[k] / g) * wb_gains[k]);
    std::array::from_fn(|r| {
        (0..3)
            .map(|k| color.rgb_from_camera[r * 4 + k] * cam[k])
            .sum()
    })
}

/// 선형 sRGB 색의 색상(회전 수, 빨강 0, 0~1). 무채색이면 `None`이다(셰이더와 같은 식).
pub fn hue_turns(rgb: [f32; 3]) -> Option<f32> {
    let y = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    let cb = (rgb[2] - y) / 1.8556;
    let cr = (rgb[0] - y) / 1.5748;
    if (cb * cb + cr * cr).sqrt() < 0.001 {
        return None;
    }
    Some((cr.atan2(cb) / std::f32::consts::TAU - RED_TURNS).rem_euclid(1.0))
}

/// 선형 sRGB 색의 밴드 가중치(셰이더 `apply_hsl`과 같은 창). 무채색이면 모두 0이다.
pub fn band_weights(rgb: [f32; 3]) -> [f32; 8] {
    let y = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    let cb = (rgb[2] - y) / 1.8556;
    let cr = (rgb[0] - y) / 1.5748;
    let mut w = [0.0; 8];
    if (cb * cb + cr * cr).sqrt() < 0.001 {
        return w;
    }
    let hue = cr.atan2(cb) / std::f32::consts::TAU - RED_TURNS;
    let window = |center: f32, spacing: f32| {
        let mut d = hue - center;
        d -= d.round();
        let x = d.abs() / spacing;
        if x >= 1.0 {
            0.0
        } else {
            0.5 * (1.0 + (std::f32::consts::PI * x).cos())
        }
    };
    for (b, slot) in w.iter_mut().take(6).enumerate() {
        *slot = window(b as f32 / 6.0, 1.0 / 6.0);
    }
    w[6] = window(1.0 / 12.0, 1.0 / 12.0);
    w[7] = window(0.75, 1.0 / 12.0);
    w
}

/// 선형 밝기(노출 적용 뒤)의 파라메트릭 곡선 구간 가중치. 합은 1이다.
pub fn curve_weights(luminance: f32, splits: [f32; 3]) -> [f32; 8] {
    let v = luminance.clamp(0.0, 1.0).powf(1.0 / 2.2);
    let [s, m, h] = splits;
    let centers = [s * 0.5, (s + m) * 0.5, (m + h) * 0.5, (h + 1.0) * 0.5];
    let mut w = [0.0; 8];
    // 이웃 두 구간 중심 사이를 선형으로 나눈다.
    if v <= centers[0] {
        w[0] = 1.0;
    } else if v >= centers[3] {
        w[3] = 1.0;
    } else {
        for i in 0..3 {
            if v <= centers[i + 1] {
                let t = (v - centers[i]) / (centers[i + 1] - centers[i]);
                w[i] = 1.0 - t;
                w[i + 1] = t;
                break;
            }
        }
    }
    w
}

impl Drag {
    /// 끈 양(`amount`, −1~1: 위로 끌면 +)을 누른 순간의 편집에 더한 결과.
    pub fn apply(&self, amount: f32) -> EditSpec {
        let mut spec = self.start;
        match self.target {
            Target::Curve => {
                let mut ext = spec.extension();
                for (i, slot) in [
                    Slot::CurveShadows,
                    Slot::CurveDarks,
                    Slot::CurveLights,
                    Slot::CurveHighlights,
                ]
                .into_iter()
                .enumerate()
                {
                    if self.weights[i] > 0.0 {
                        ext.set(slot, ext.get(slot) + amount * self.weights[i]);
                    }
                }
                spec.set_extension(ext);
            }
            target => {
                let (index, limit) = match target {
                    Target::Hue => (0, HSL_HUE_LIMIT),
                    Target::Saturation => (1, HSL_GAIN_LIMIT),
                    _ => (2, HSL_GAIN_LIMIT),
                };
                let mut ext = spec.extension();
                for (band, w) in self.weights.iter().enumerate() {
                    if *w <= 0.0 {
                        continue;
                    }
                    let delta = amount * w * limit;
                    if band < 6 {
                        let mut v = spec.hsl()[band];
                        v[index] += delta;
                        spec.set_hsl_band(band, v[0], v[1], v[2]);
                    } else {
                        let slot = match (band, index) {
                            (6, 0) => Slot::OrangeHue,
                            (6, 1) => Slot::OrangeSaturation,
                            (6, _) => Slot::OrangeLuminance,
                            (_, 0) => Slot::PurpleHue,
                            (_, 1) => Slot::PurpleSaturation,
                            _ => Slot::PurpleLuminance,
                        };
                        ext.set(slot, ext.get(slot) + delta);
                    }
                }
                spec.set_extension(ext);
            }
        }
        spec
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 순수 빨강은 빨강 밴드, 주황은 빨강·노랑·주황에 걸치고 무채색은 어디에도 없다.
    #[test]
    fn band_weights_follow_hue() {
        let red = band_weights([0.8, 0.0, 0.0]);
        assert!(red[0] > 0.99 && red[1] < 0.01);
        let orange = band_weights([0.8, 0.35, 0.02]);
        assert!(orange[6] > 0.3, "{orange:?}");
        assert!(band_weights([0.4, 0.4, 0.4]).iter().all(|w| *w == 0.0));
    }

    /// 끌기는 누른 순간의 값에 더하고(누적 없음), 곡선 구간은 밝기로 고른다.
    #[test]
    fn drag_adds_to_start_without_accumulating() {
        let drag = Drag {
            target: Target::Saturation,
            weights: band_weights([0.8, 0.0, 0.0]),
            start: EditSpec::neutral(),
        };
        let once = drag.apply(0.5);
        assert!((once.hsl()[0][1] - 0.5).abs() < 0.02);
        assert_eq!(drag.apply(0.5), once);
        assert_eq!(drag.apply(0.0), EditSpec::neutral());
        let dark = curve_weights(0.005, [0.25, 0.5, 0.75]);
        assert_eq!(dark[0], 1.0);
        let curve = Drag {
            target: Target::Curve,
            weights: dark,
            start: EditSpec::neutral(),
        };
        assert!(curve.apply(0.4).extension().get(Slot::CurveShadows) > 0.39);
        let mid = curve_weights(0.2, [0.25, 0.5, 0.75]);
        assert!((mid.iter().sum::<f32>() - 1.0).abs() < 1e-6);
    }
}
