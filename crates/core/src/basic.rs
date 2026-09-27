//! Lightroom Basic 패널의 확장 값: 흰색·검정 계열, 외관(텍스처·부분 대비·안개 제거·생동감·채도).
//!
//! 이름과 −100~+100 척도는 Lightroom Classic을 따르지만 저장 값은 −1~1이고 렌더 결과가
//! Lightroom과 같다고 약속하지 않는다(ADR-0136). 모든 값이 0이면 **정확히 항등**이며,
//! 편집 형식은 이전 태그를 그대로 쓴다(PED10은 값이 하나라도 있을 때만 붙는다).
//!
//! 슬롯 8은 사용자 방향(90° 회전·뒤집기, LibRaw flip 코드 k의 k/8, roadmap_131 B8)이다.
//! 보정 값이 아니므로 [`Slot`]에 넣지 않는다(사전 설정·자동 톤·톤 복사가 건드리지 않는다).
//! 슬롯 9~15는 자르기 후 효과(비네팅 4개·그레인 3개, roadmap_131 E1)다. 기본값을 뺀 차이로
//! 저장해 모든 값이 0이면 효과가 없다. 이것도 [`Slot`]에 넣지 않는다([`Effect`] 참고). 이후 기능이 예약 슬롯을 쓰면 그것을 모르는 빌드는
//! 이 형식을 거부한다 — 모르는 값을 조용히 버리지 않기 위해서다.

/// 저장 슬롯 수.
pub const VALUE_COUNT: usize = 16;

/// 사용 중인 보정 슬롯 수. 슬롯 8은 방향, 나머지는 예약(0)이다.
pub const USED: usize = 8;
/// 사용자 방향 슬롯. 값은 LibRaw flip 코드(0~7)의 1/8이다.
pub const ORIENTATION_SLOT: usize = 8;
/// 첫 효과 슬롯.
pub const EFFECT_SLOT: usize = 9;

/// 자르기 후 효과(Lightroom Effects: Post-Crop Vignetting·Grain).
///
/// 표시 값은 Lightroom 척도(양 −100~100, 나머지 0~100)를 따르고, 저장 값은 기본값을 뺀 차이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    /// 비네팅 양(−1 어둡게 ~ 1 밝게). 기본 0.
    VignetteAmount = 0,
    /// 비네팅 중간점(0~1). 기본 0.5.
    VignetteMidpoint = 1,
    /// 비네팅 원형도(−1 사진 모양 ~ 1 원). 기본 0.
    VignetteRoundness = 2,
    /// 비네팅 페더(0~1). 기본 0.5.
    VignetteFeather = 3,
    /// 그레인 양(0~1). 기본 0.
    GrainAmount = 4,
    /// 그레인 크기(0~1). 기본 0.25.
    GrainSize = 5,
    /// 그레인 거칠기(0~1). 기본 0.5.
    GrainRoughness = 6,
}

impl Effect {
    /// 저장 순서의 모든 효과.
    pub const ALL: [Effect; 7] = [
        Effect::VignetteAmount,
        Effect::VignetteMidpoint,
        Effect::VignetteRoundness,
        Effect::VignetteFeather,
        Effect::GrainAmount,
        Effect::GrainSize,
        Effect::GrainRoughness,
    ];

    /// 기본값과 허용 범위(표시 값).
    pub fn range(self) -> (f32, f32, f32) {
        match self {
            Effect::VignetteAmount | Effect::VignetteRoundness => (0.0, -1.0, 1.0),
            Effect::VignetteMidpoint | Effect::VignetteFeather | Effect::GrainRoughness => {
                (0.5, 0.0, 1.0)
            }
            Effect::GrainAmount => (0.0, 0.0, 1.0),
            Effect::GrainSize => (0.25, 0.0, 1.0),
        }
    }

    /// 한국어 이름.
    pub fn label(self) -> &'static str {
        match self {
            Effect::VignetteAmount => "비네팅 양",
            Effect::VignetteMidpoint => "중간점",
            Effect::VignetteRoundness => "원형도",
            Effect::VignetteFeather => "페더",
            Effect::GrainAmount => "그레인 양",
            Effect::GrainSize => "크기",
            Effect::GrainRoughness => "거칠기",
        }
    }
}

/// 슬롯 이름. 저장 순서와 같다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    /// 흰색 계열(Whites). 밝은 끝을 밀거나 당긴다.
    Whites = 0,
    /// 검정 계열(Blacks). 어두운 끝을 밀거나 당긴다.
    Blacks = 1,
    /// 텍스처(Texture). 중간 크기 세부 대비.
    Texture = 2,
    /// 부분 대비(Clarity). 큰 반경 국소 대비.
    Clarity = 3,
    /// 안개 제거(Dehaze).
    Dehaze = 4,
    /// 생동감(Vibrance). 채도가 낮은 색을 더 많이 올린다.
    Vibrance = 5,
    /// 채도(Saturation). 모든 색을 고르게 올리거나 내린다.
    Saturation = 6,
    /// 흑백 처리(Treatment: Black & White, V). 0 컬러 · 1 흑백. 다른 값은 거부한다.
    Monochrome = 7,
}

impl Slot {
    /// 저장 순서의 모든 사용 슬롯.
    pub const ALL: [Slot; USED] = [
        Slot::Whites,
        Slot::Blacks,
        Slot::Texture,
        Slot::Clarity,
        Slot::Dehaze,
        Slot::Vibrance,
        Slot::Saturation,
        Slot::Monochrome,
    ];

    /// 한국어 Lightroom 이름.
    pub fn label(self) -> &'static str {
        match self {
            Slot::Whites => "흰색 계열",
            Slot::Blacks => "검정 계열",
            Slot::Texture => "텍스처",
            Slot::Clarity => "부분 대비",
            Slot::Dehaze => "안개 제거",
            Slot::Vibrance => "생동감",
            Slot::Saturation => "채도",
            Slot::Monochrome => "흑백",
        }
    }
}

/// 검증된 확장 값 묶음. 모든 사용 슬롯은 −1~1, 예약 슬롯은 0이다.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Basic {
    values: [f32; VALUE_COUNT],
}

impl Basic {
    /// 저장 값 전체를 원자 검증한다. 비유한 값·범위 밖·예약 슬롯 사용은 거부한다.
    pub fn from_values(values: &[f32]) -> Option<Self> {
        let values: [f32; VALUE_COUNT] = values.try_into().ok()?;
        let valid = values.iter().enumerate().all(|(i, v)| {
            v.is_finite()
                && if i == Slot::Monochrome as usize {
                    *v == 0.0 || *v == 1.0
                } else if i < USED {
                    (-1.0..=1.0).contains(v)
                } else if i == ORIENTATION_SLOT {
                    (0..8).any(|k| *v == k as f32 / 8.0)
                } else {
                    let (default, low, high) = Effect::ALL[i - EFFECT_SLOT].range();
                    (low - default..=high - default).contains(v)
                }
        });
        valid.then_some(Self { values })
    }

    /// 저장 순서의 값.
    pub fn values(&self) -> [f32; VALUE_COUNT] {
        self.values
    }

    /// 한 슬롯의 값.
    pub fn get(&self, slot: Slot) -> f32 {
        self.values[slot as usize]
    }

    /// 한 슬롯을 −1~1로 설정한다(흑백은 0.5 이상이면 1). 비유한 값은 무시한다.
    pub fn set(&mut self, slot: Slot, value: f32) {
        if value.is_finite() {
            self.values[slot as usize] = if slot == Slot::Monochrome {
                if value >= 0.5 { 1.0 } else { 0.0 }
            } else {
                value.clamp(-1.0, 1.0)
            };
        }
    }

    /// 사용자 방향(LibRaw flip 코드 0~7). 0은 회전 없음이다.
    pub fn orientation_code(&self) -> u32 {
        (self.values[ORIENTATION_SLOT] * 8.0).round() as u32
    }

    /// 사용자 방향을 정한다. 7보다 큰 값은 무시한다.
    pub fn set_orientation_code(&mut self, code: u32) {
        if code < 8 {
            self.values[ORIENTATION_SLOT] = code as f32 / 8.0;
        }
    }

    /// 효과 하나의 표시 값(기본값 포함).
    pub fn effect(&self, effect: Effect) -> f32 {
        effect.range().0 + self.values[EFFECT_SLOT + effect as usize]
    }

    /// 효과 하나를 표시 값으로 정한다(범위로 자른다). 비유한 값은 무시한다.
    pub fn set_effect(&mut self, effect: Effect, value: f32) {
        if value.is_finite() {
            let (default, low, high) = effect.range();
            self.values[EFFECT_SLOT + effect as usize] = value.clamp(low, high) - default;
        }
    }

    /// 비네팅·그레인이 켜져 있는가(양이 0이 아님).
    pub fn has_effects(&self) -> bool {
        self.effect(Effect::VignetteAmount) != 0.0 || self.effect(Effect::GrainAmount) != 0.0
    }

    /// 흑백 처리인가.
    pub fn monochrome(&self) -> bool {
        self.get(Slot::Monochrome) != 0.0
    }

    /// 텍스처·부분 대비·안개 제거처럼 넓은 이웃(안내 영상)이 필요한 값이 있는가.
    pub fn needs_guide(&self) -> bool {
        [Slot::Texture, Slot::Clarity, Slot::Dehaze]
            .iter()
            .any(|slot| self.get(*slot) != 0.0)
    }

    /// 모든 값이 0인가. 참이면 렌더와 저장 형식이 이전과 같다.
    pub fn is_identity(&self) -> bool {
        self.values.iter().all(|v| *v == 0.0)
    }
}

/// 흰색·검정 계열의 지각 공간 곡선 계수 상한. 단조성을 보장하는 범위다.
///
/// 흰색 `p + a·p⁴`는 `a > −1/4`, 검정 `p + b·(1−p)⁴`는 `b < 1/4`에서 단조 증가한다.
pub const WHITES_GAIN: f32 = 0.25;
/// 검정 계열 계수 상한. [`WHITES_GAIN`] 참고.
pub const BLACKS_GAIN: f32 = 0.15;

/// 흰색·검정 계열을 선형 휘도에 적용한다(CPU 기준 구현, 셰이더와 같은 식).
///
/// 감마 2.2 지각 공간에서 양 끝을 움직인다. 흰색 +는 밝은 끝을 1 위로 밀어 잘리게 하고
/// −는 1 아래로 당긴다. 검정 +는 어두운 끝을 띄우고 −는 0 아래로 눌러 잘리게 한다.
/// 두 값이 0이면 입력을 그대로 돌려준다(왕복 오차 없이).
pub fn whites_blacks(lum: f32, whites: f32, blacks: f32) -> f32 {
    if whites == 0.0 && blacks == 0.0 || lum <= 0.0 {
        return lum;
    }
    let p = lum.powf(1.0 / 2.2);
    let a = whites.clamp(-1.0, 1.0) * WHITES_GAIN;
    let b = blacks.clamp(-1.0, 1.0) * BLACKS_GAIN;
    let inv = 1.0 - p.min(1.0);
    let q = (p + a * p.min(1.0).powi(4) + b * inv.powi(4)).max(0.0);
    q.powf(2.2)
}

/// 생동감·채도를 선형 RGB에 적용한다(CPU 기준 구현, 셰이더와 같은 식).
///
/// 휘도를 축으로 색 차이를 늘이거나 줄인다. 채도 −1은 흑백이다. 생동감은 이미 채도가
/// 높은 색일수록 덜 움직이고, 주황 계열(피부)은 절반만 움직인다.
pub fn vibrance_saturation(rgb: [f32; 3], vibrance: f32, saturation: f32) -> [f32; 3] {
    if vibrance == 0.0 && saturation == 0.0 {
        return rgb;
    }
    let lum = rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    let min = rgb[0].min(rgb[1]).min(rgb[2]);
    let sat = if max > 1e-6 {
        ((max - min) / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    // 주황(피부) 판정: R ≥ G ≥ B이고 G가 R과 B의 가운데 근처.
    let skin = if rgb[0] >= rgb[1] && rgb[1] >= rgb[2] && max - min > 1e-6 {
        let t = (rgb[1] - rgb[2]) / (rgb[0] - rgb[2]);
        (1.0 - ((t - 0.45) / 0.3).abs()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let v = vibrance.clamp(-1.0, 1.0) * (1.0 - sat) * (1.0 - 0.5 * skin);
    let factor = ((1.0 + saturation.clamp(-1.0, 1.0)) * (1.0 + v)).max(0.0);
    rgb.map(|c| lum + (c - lum) * factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 기본값은 항등이고 예약 슬롯·범위 밖·비유한 값은 원자적으로 거부한다.
    #[test]
    fn values_are_strict_and_default_is_identity() {
        let basic = Basic::default();
        assert!(basic.is_identity());
        let mut values = [0.0; VALUE_COUNT];
        values[Slot::Vibrance as usize] = 0.4;
        let parsed = Basic::from_values(&values).unwrap();
        assert_eq!(parsed.get(Slot::Vibrance), 0.4);
        assert!(!parsed.is_identity());
        values[USED] = 0.1;
        assert!(Basic::from_values(&values).is_none(), "예약 슬롯");
        values[USED] = 0.0;
        values[0] = 1.5;
        assert!(Basic::from_values(&values).is_none(), "범위");
        values[0] = f32::NAN;
        assert!(Basic::from_values(&values).is_none(), "비유한");
        assert!(Basic::from_values(&values[..8]).is_none(), "길이");
        let mut basic = Basic::default();
        basic.set(Slot::Whites, 3.0);
        basic.set(Slot::Blacks, f32::NAN);
        assert_eq!(
            (basic.get(Slot::Whites), basic.get(Slot::Blacks)),
            (1.0, 0.0)
        );
    }

    /// 흰색·검정은 중립에서 정확히 항등이고 모든 값에서 단조 증가한다.
    #[test]
    fn whites_blacks_is_identity_and_monotone() {
        for lum in [0.0, 0.001, 0.18, 0.5, 1.0, 1.4] {
            assert_eq!(whites_blacks(lum, 0.0, 0.0), lum);
        }
        for (w, b) in [
            (1.0, 0.0),
            (-1.0, 0.0),
            (0.0, 1.0),
            (0.0, -1.0),
            (1.0, -1.0),
            (-1.0, 1.0),
        ] {
            let mut previous = -1.0;
            for i in 0..=400 {
                let y = whites_blacks(i as f32 / 400.0, w, b);
                assert!(y >= previous, "{w} {b} {i}");
                previous = y;
            }
        }
        assert!(
            whites_blacks(0.9, 1.0, 0.0) > 0.9,
            "흰색 +는 밝은 끝을 올린다"
        );
        assert!(whites_blacks(0.9, -1.0, 0.0) < 0.9);
        assert!(
            whites_blacks(0.01, 0.0, 1.0) > 0.01,
            "검정 +는 어두운 끝을 띄운다"
        );
        assert_eq!(
            whites_blacks(0.001, 0.0, -1.0),
            0.0,
            "검정 −는 가장 어두운 곳을 잘라 낸다"
        );
        let mid = whites_blacks(0.18, 1.0, 0.0);
        assert!(
            (mid - 0.18).abs() < 0.01,
            "중간 회색은 거의 그대로다: {mid}"
        );
    }

    /// 채도 −1은 흑백, 생동감은 채도 낮은 색을 더 올리고 회색은 그대로 둔다.
    #[test]
    fn vibrance_and_saturation_follow_lightroom_intent() {
        let grey = [0.3, 0.3, 0.3];
        assert_eq!(vibrance_saturation(grey, 1.0, 1.0), grey);
        let color = [0.6, 0.2, 0.1];
        assert_eq!(vibrance_saturation(color, 0.0, 0.0), color);
        let mono = vibrance_saturation(color, 0.0, -1.0);
        assert!((mono[0] - mono[1]).abs() < 1e-6 && (mono[1] - mono[2]).abs() < 1e-6);
        let spread = |c: [f32; 3]| c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
        let muted = [0.35, 0.3, 0.4];
        let vivid = [0.8, 0.1, 0.9];
        let gain = |c: [f32; 3]| spread(vibrance_saturation(c, 1.0, 0.0)) / spread(c);
        assert!(
            gain(muted) > gain(vivid),
            "생동감은 채도 낮은 색을 더 올린다"
        );
        let skin = [0.8, 0.5, 0.3];
        let sky = [0.3, 0.5, 0.8];
        assert!(gain(skin) < gain(sky), "피부 계열은 덜 올린다");
    }

    /// 효과는 기본값을 뺀 차이로 저장해 기본 상태가 항등이고, 표시 범위로 자른다.
    #[test]
    fn effects_store_offsets_and_clamp() {
        let mut basic = Basic::default();
        assert_eq!(basic.effect(Effect::VignetteMidpoint), 0.5);
        assert_eq!(basic.effect(Effect::GrainSize), 0.25);
        assert!(basic.is_identity() && !basic.has_effects());
        basic.set_effect(Effect::GrainSize, 2.0);
        assert_eq!(basic.effect(Effect::GrainSize), 1.0);
        assert!(
            !basic.is_identity() && !basic.has_effects(),
            "양이 0이면 효과 없음"
        );
        basic.set_effect(Effect::VignetteAmount, -0.4);
        assert!(basic.has_effects());
        let parsed = Basic::from_values(&basic.values()).unwrap();
        assert_eq!(parsed, basic);
        let mut values = basic.values();
        values[EFFECT_SLOT + Effect::GrainSize as usize] = 0.9;
        assert!(Basic::from_values(&values).is_none(), "크기 차이 상한 0.75");
    }
}
