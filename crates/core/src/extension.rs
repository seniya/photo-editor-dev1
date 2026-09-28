//! 편집 확장 층(PED11, roadmap_131 E2·E3): 색상 믹서 주황·보라 밴드와 파라메트릭 톤 곡선.
//!
//! Basic 확장(16슬롯)이 모두 찬 뒤의 새 값 자리다. 32슬롯 중 13개를 쓰고 나머지는 예약(0)이다.
//! 모든 값이 0이면 **정확히 항등**이며 편집 형식도 이전 태그 그대로다(층은 값이 있을 때만 붙는다).
//!
//! - 주황(30°)·보라(270°)는 기존 여섯 밴드(60° 간격) **위에 겹쳐 더하는** 좁은 밴드다. 그래서
//!   두 밴드가 0이면 기존 6밴드 편집의 결과가 한 비트도 바뀌지 않는다.
//! - 파라메트릭 곡선은 Lightroom처럼 네 구간(밝은 영역·밝음·어두움·어두운 영역)과 세 분할점이다.
//!   분할점은 기본값(25·50·75%)을 뺀 차이로 저장한다.

/// 저장 슬롯 수.
pub const VALUE_COUNT: usize = 32;
/// 사용 중인 슬롯 수. 나머지는 예약(0)이다.
pub const USED: usize = 17;
/// 분할점 차이의 허용 폭(기본값 ±).
pub const SPLIT_RANGE: f32 = 0.2;

/// 슬롯 이름. 저장 순서와 같다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    /// 주황 색조(회전 수).
    OrangeHue = 0,
    /// 주황 채도(배율 증분).
    OrangeSaturation = 1,
    /// 주황 광도(배율 증분).
    OrangeLuminance = 2,
    /// 보라 색조(회전 수).
    PurpleHue = 3,
    /// 보라 채도(배율 증분).
    PurpleSaturation = 4,
    /// 보라 광도(배율 증분).
    PurpleLuminance = 5,
    /// 파라메트릭 곡선: 밝은 영역(Highlights).
    CurveHighlights = 6,
    /// 밝음(Lights).
    CurveLights = 7,
    /// 어두움(Darks).
    CurveDarks = 8,
    /// 어두운 영역(Shadows).
    CurveShadows = 9,
    /// 어두운 분할점(기본 0.25에서의 차이).
    SplitShadows = 10,
    /// 가운데 분할점(기본 0.5에서의 차이).
    SplitMidtones = 11,
    /// 밝은 분할점(기본 0.75에서의 차이).
    SplitHighlights = 12,
    /// 변형: 수직 원근(+는 위쪽을 넓혀 모이는 세로선을 세운다).
    TransformVertical = 13,
    /// 변형: 수평 원근(+는 오른쪽을 넓힌다).
    TransformHorizontal = 14,
    /// 변형: 가로세로비(+는 가로로 늘린다).
    TransformAspect = 15,
    /// 변형: 배율(−1~1 → 50~150%).
    TransformScale = 16,
}

impl Slot {
    /// 저장 순서의 모든 사용 슬롯.
    pub const ALL: [Slot; USED] = [
        Slot::OrangeHue,
        Slot::OrangeSaturation,
        Slot::OrangeLuminance,
        Slot::PurpleHue,
        Slot::PurpleSaturation,
        Slot::PurpleLuminance,
        Slot::CurveHighlights,
        Slot::CurveLights,
        Slot::CurveDarks,
        Slot::CurveShadows,
        Slot::SplitShadows,
        Slot::SplitMidtones,
        Slot::SplitHighlights,
        Slot::TransformVertical,
        Slot::TransformHorizontal,
        Slot::TransformAspect,
        Slot::TransformScale,
    ];

    /// 허용 범위(저장 값).
    pub fn range(self) -> (f32, f32) {
        match self {
            Slot::OrangeHue | Slot::PurpleHue => {
                (-crate::edit::HSL_HUE_LIMIT, crate::edit::HSL_HUE_LIMIT)
            }
            Slot::SplitShadows | Slot::SplitMidtones | Slot::SplitHighlights => {
                (-SPLIT_RANGE, SPLIT_RANGE)
            }
            _ => (-1.0, 1.0),
        }
    }

    /// 한국어 이름.
    pub fn label(self) -> &'static str {
        match self {
            Slot::OrangeHue => "주황 색조",
            Slot::OrangeSaturation => "주황 채도",
            Slot::OrangeLuminance => "주황 광도",
            Slot::PurpleHue => "보라 색조",
            Slot::PurpleSaturation => "보라 채도",
            Slot::PurpleLuminance => "보라 광도",
            Slot::CurveHighlights => "곡선 밝은 영역",
            Slot::CurveLights => "곡선 밝음",
            Slot::CurveDarks => "곡선 어두움",
            Slot::CurveShadows => "곡선 어두운 영역",
            Slot::SplitShadows => "어두운 분할점",
            Slot::SplitMidtones => "가운데 분할점",
            Slot::SplitHighlights => "밝은 분할점",
            Slot::TransformVertical => "수직",
            Slot::TransformHorizontal => "수평",
            Slot::TransformAspect => "가로세로비",
            Slot::TransformScale => "배율",
        }
    }
}

/// 검증된 확장 값 묶음.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extension {
    values: [f32; VALUE_COUNT],
}

impl Extension {
    /// 저장 값 전체를 원자 검증한다. 비유한 값·범위 밖·예약 슬롯 사용은 거부한다.
    pub fn from_values(values: &[f32]) -> Option<Self> {
        let values: [f32; VALUE_COUNT] = values.try_into().ok()?;
        let valid = values.iter().enumerate().all(|(i, v)| {
            v.is_finite()
                && match Slot::ALL.get(i) {
                    Some(slot) => {
                        let (low, high) = slot.range();
                        (low..=high).contains(v)
                    }
                    None => *v == 0.0,
                }
        });
        valid.then_some(Self { values })
    }

    /// 저장 순서의 값.
    pub fn values(&self) -> [f32; VALUE_COUNT] {
        self.values
    }

    /// 한 슬롯의 저장 값.
    pub fn get(&self, slot: Slot) -> f32 {
        self.values[slot as usize]
    }

    /// 한 슬롯을 범위로 잘라 정한다. 비유한 값은 무시한다.
    pub fn set(&mut self, slot: Slot, value: f32) {
        if value.is_finite() {
            let (low, high) = slot.range();
            self.values[slot as usize] = value.clamp(low, high);
        }
    }

    /// 주황·보라 밴드 조절이 있는가.
    pub fn has_hsl(&self) -> bool {
        self.values[..6].iter().any(|v| *v != 0.0)
    }

    /// 파라메트릭 곡선 구간 조절이 있는가(분할점만 옮긴 것은 결과가 같으므로 거짓이다).
    pub fn has_curve(&self) -> bool {
        self.values[6..10].iter().any(|v| *v != 0.0)
    }

    /// 원근 변형(Upright 수동) 값이 있는가.
    pub fn has_transform(&self) -> bool {
        self.values[13..17].iter().any(|v| *v != 0.0)
    }

    /// 세 분할점(0~1, 오름차순이 되도록 앞 값보다 작지 않게 맞춘다).
    pub fn splits(&self) -> [f32; 3] {
        let a = 0.25 + self.get(Slot::SplitShadows);
        let b = (0.5 + self.get(Slot::SplitMidtones)).max(a + 0.01);
        let c = (0.75 + self.get(Slot::SplitHighlights)).max(b + 0.01);
        [a, b, c.min(0.99)]
    }

    /// 모든 값이 0인가. 참이면 렌더와 저장 형식이 이전과 같다.
    pub fn is_identity(&self) -> bool {
        self.values.iter().all(|v| *v == 0.0)
    }
}

/// 파라메트릭 곡선의 제어점(지각 값 x·y와 접선). 셰이더는 이 값으로 같은 보간을 한다.
///
/// 네 구간의 가운데(분할점으로 나뉜 구간의 중점)에 제어점을 두고, 구간 값 ±1은 그 점을
/// 이웃 간격의 45%까지 올리거나 내린다. 제어점의 y가 항상 증가하므로 Fritsch–Carlson
/// 단조 3차 보간으로 곡선 전체가 단조이고 끝점(0·1)은 움직이지 않는다.
pub fn parametric_points(ext: &Extension) -> ([f32; 6], [f32; 6], [f32; 6]) {
    let [s, m, h] = ext.splits();
    let x = [
        0.0,
        s * 0.5,
        (s + m) * 0.5,
        (m + h) * 0.5,
        (h + 1.0) * 0.5,
        1.0,
    ];
    let amounts = [
        0.0,
        ext.get(Slot::CurveShadows),
        ext.get(Slot::CurveDarks),
        ext.get(Slot::CurveLights),
        ext.get(Slot::CurveHighlights),
        0.0,
    ];
    let mut y = x;
    for i in 1..5 {
        let room = (x[i] - x[i - 1]).min(x[i + 1] - x[i]) * 0.45;
        y[i] = x[i] + amounts[i] * room;
    }
    // Fritsch–Carlson: 할선 기울기로 시작해 이웃 할선과 부호가 다르거나 과하면 줄인다.
    let delta: [f32; 5] = std::array::from_fn(|i| (y[i + 1] - y[i]) / (x[i + 1] - x[i]));
    let mut t = [0.0f32; 6];
    t[0] = delta[0];
    t[5] = delta[4];
    for i in 1..5 {
        t[i] = if delta[i - 1] * delta[i] <= 0.0 {
            0.0
        } else {
            (delta[i - 1] + delta[i]) * 0.5
        };
    }
    for i in 0..5 {
        if delta[i] == 0.0 {
            t[i] = 0.0;
            t[i + 1] = 0.0;
            continue;
        }
        let a = t[i] / delta[i];
        let b = t[i + 1] / delta[i];
        let r = a * a + b * b;
        if r > 9.0 {
            let k = 3.0 / r.sqrt();
            t[i] = k * a * delta[i];
            t[i + 1] = k * b * delta[i];
        }
    }
    (x, y, t)
}

/// 파라메트릭 곡선을 지각(감마 2.2) 값 `x`(0~1)에 적용한다(CPU 기준 구현, 셰이더와 같은 식).
pub fn parametric(x: f32, ext: &Extension) -> f32 {
    if !ext.has_curve() {
        return x;
    }
    let (px, py, pt) = parametric_points(ext);
    let x = x.clamp(0.0, 1.0);
    let i = (0..5).find(|i| x <= px[i + 1]).unwrap_or(4);
    let h = px[i + 1] - px[i];
    let u = (x - px[i]) / h;
    let (u2, u3) = (u * u, u * u * u);
    let y = (2.0 * u3 - 3.0 * u2 + 1.0) * py[i]
        + (u3 - 2.0 * u2 + u) * h * pt[i]
        + (-2.0 * u3 + 3.0 * u2) * py[i + 1]
        + (u3 - u2) * h * pt[i + 1];
    y.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 기본은 항등, 예약 슬롯·범위 밖은 거부, 분할점은 오름차순이다.
    #[test]
    fn validation_identity_and_splits() {
        let ext = Extension::default();
        assert!(ext.is_identity() && !ext.has_hsl() && !ext.has_curve());
        assert_eq!(ext.splits(), [0.25, 0.5, 0.75]);
        let mut values = ext.values();
        values[20] = 0.1;
        assert!(Extension::from_values(&values).is_none());
        values[20] = 0.0;
        values[Slot::SplitMidtones as usize] = 0.3;
        assert!(Extension::from_values(&values).is_none());
        let mut ext = Extension::default();
        ext.set(Slot::SplitShadows, 0.2);
        ext.set(Slot::SplitMidtones, -0.2);
        let [a, b, c] = ext.splits();
        assert!(a < b && b < c, "{a} {b} {c}");
    }

    /// 파라메트릭 곡선: 0이면 항등, 끝점 고정, 구간 값은 그 구간을 가장 많이 민다.
    #[test]
    fn parametric_curve_moves_its_region() {
        let ext = Extension::default();
        assert_eq!(parametric(0.3, &ext), 0.3);
        let mut ext = Extension::default();
        ext.set(Slot::CurveShadows, 1.0);
        assert_eq!(parametric(0.0, &ext), 0.0);
        assert_eq!(parametric(1.0, &ext), 1.0);
        let dark = parametric(0.12, &ext) - 0.12;
        let bright = parametric(0.85, &ext) - 0.85;
        assert!(dark > 0.05 && bright.abs() < 0.01, "{dark} {bright}");
        let mut last = 0.0;
        for i in 0..=100 {
            let y = parametric(i as f32 / 100.0, &ext);
            assert!(y >= last - 1e-6, "단조");
            last = y;
        }
    }
}
