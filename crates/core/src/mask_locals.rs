//! 마스크별 로컬 Basic 세트(roadmap_131 E5, Lightroom 마스크 보정 슬라이더).
//!
//! 기존 마스크 머리글은 강도·노출·빨강/파랑 EV만 담는다. 이 값들은 편집 형식 PED12(`PEDC`)
//! 층에 마스크 네 개 × 16슬롯으로 따로 저장한다. 모두 0이면 **정확히 항등**이며 층도 붙지 않는다.
//! 셰이더는 화소마다 마스크 가중치로 로컬 값을 전역 값에 더한 뒤 톤 단계에 쓴다(Lightroom처럼
//! 전역 슬라이더와 같은 식을 쓴다). 대비는 기울기에 2^값을 곱하고, 나머지는 더한 뒤 −1~1로 자른다.
use crate::masks::MASK_COUNT;

/// 마스크 하나의 슬롯 수.
pub const PER_MASK: usize = 16;
/// 전체 값 개수.
pub const VALUE_COUNT: usize = MASK_COUNT * PER_MASK;
/// 마스크 하나에서 쓰는 로컬 보정 슬롯 수.
pub const USED: usize = 9;
/// 범위 마스크 슬롯(E6): 9 종류(0 없음 · 0.5 휘도 · 1 색), 10·11 휘도 아래·위(0~1),
/// 12 매끄러움(0~1), 13 목표 색상(회전 수 0~1), 14 색 허용 폭(0~1). 15는 예약(0)이다.
pub const RANGE_SLOT: usize = 9;

/// 범위 마스크 종류.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    /// 범위로 좁히지 않는다.
    None,
    /// 밝기(지각 값) 범위.
    Luminance,
    /// 색상 범위.
    Color,
}

/// 범위 마스크 설정.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeMask {
    /// 종류.
    pub kind: Range,
    /// 휘도 범위 아래·위(0~1).
    pub low: f32,
    /// 휘도 범위 위.
    pub high: f32,
    /// 경계 매끄러움(0~1).
    pub smoothness: f32,
    /// 목표 색상(회전 수 0~1, 빨강 0).
    pub hue: f32,
    /// 색 허용 폭(0~1).
    pub amount: f32,
}

impl Default for RangeMask {
    /// 범위 없음. 값을 켜면 쓰는 기본(휘도 0~1, 매끄러움 0.5, 폭 0.5).
    fn default() -> Self {
        Self {
            kind: Range::None,
            low: 0.0,
            high: 1.0,
            smoothness: 0.5,
            hue: 0.0,
            amount: 0.5,
        }
    }
}

/// 로컬 보정 이름. 마스크 안의 저장 순서와 같다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Local {
    /// 대비(기울기에 2^값).
    Contrast = 0,
    /// 밝은 영역.
    Highlights = 1,
    /// 어두운 영역.
    Shadows = 2,
    /// 흰색 계열.
    Whites = 3,
    /// 검정 계열.
    Blacks = 4,
    /// 텍스처.
    Texture = 5,
    /// 부분 대비.
    Clarity = 6,
    /// 안개 제거.
    Dehaze = 7,
    /// 채도.
    Saturation = 8,
}

impl Local {
    /// 저장 순서의 모든 로컬 보정.
    pub const ALL: [Local; USED] = [
        Local::Contrast,
        Local::Highlights,
        Local::Shadows,
        Local::Whites,
        Local::Blacks,
        Local::Texture,
        Local::Clarity,
        Local::Dehaze,
        Local::Saturation,
    ];

    /// 한국어 이름(전역 Basic 패널과 같다).
    pub fn label(self) -> &'static str {
        match self {
            Local::Contrast => "대비",
            Local::Highlights => "밝은 영역",
            Local::Shadows => "어두운 영역",
            Local::Whites => "흰색 계열",
            Local::Blacks => "검정 계열",
            Local::Texture => "텍스처",
            Local::Clarity => "부분 대비",
            Local::Dehaze => "안개 제거",
            Local::Saturation => "채도",
        }
    }
}

/// 검증된 마스크별 로컬 값.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskLocals {
    values: [f32; VALUE_COUNT],
}

impl Default for MaskLocals {
    /// 모든 값이 0인 항등.
    fn default() -> Self {
        Self {
            values: [0.0; VALUE_COUNT],
        }
    }
}

impl MaskLocals {
    /// 저장 값 전체를 원자 검증한다. 비유한 값·범위 밖·예약 슬롯 사용은 거부한다.
    pub fn from_values(values: &[f32]) -> Option<Self> {
        let values: [f32; VALUE_COUNT] = values.try_into().ok()?;
        let valid = values.iter().enumerate().all(|(i, v)| {
            v.is_finite()
                && match i % PER_MASK {
                    s if s < USED => (-1.0..=1.0).contains(v),
                    RANGE_SLOT => [0.0, 0.5, 1.0].contains(v),
                    10..=14 => (0.0..=1.0).contains(v),
                    _ => *v == 0.0,
                }
        });
        valid.then_some(Self { values })
    }

    /// 저장 순서의 값.
    pub fn values(&self) -> [f32; VALUE_COUNT] {
        self.values
    }

    /// 마스크 `mask`의 로컬 값.
    pub fn get(&self, mask: usize, local: Local) -> f32 {
        self.values
            .get(mask * PER_MASK + local as usize)
            .copied()
            .unwrap_or(0.0)
    }

    /// 마스크 `mask`의 로컬 값을 −1~1로 정한다. 비유한 값·없는 마스크는 무시한다.
    pub fn set(&mut self, mask: usize, local: Local, value: f32) {
        if mask < MASK_COUNT && value.is_finite() {
            self.values[mask * PER_MASK + local as usize] = value.clamp(-1.0, 1.0);
        }
    }

    /// 마스크 `mask`의 범위 마스크. 저장값이 모두 0이면 기본값(없음)이다.
    pub fn range(&self, mask: usize) -> RangeMask {
        let Some(v) = self.values.get(mask * PER_MASK..(mask + 1) * PER_MASK) else {
            return RangeMask::default();
        };
        let kind = match v[RANGE_SLOT] {
            0.5 => Range::Luminance,
            1.0 => Range::Color,
            _ => return RangeMask::default(),
        };
        RangeMask {
            kind,
            low: v[10],
            high: v[11],
            smoothness: v[12],
            hue: v[13],
            amount: v[14],
        }
    }

    /// 마스크 `mask`의 범위 마스크를 정한다. 없음이면 범위 슬롯을 모두 0으로 둔다(정규형).
    pub fn set_range(&mut self, mask: usize, range: RangeMask) {
        if mask >= MASK_COUNT {
            return;
        }
        let at = mask * PER_MASK;
        let slots = &mut self.values[at + RANGE_SLOT..at + RANGE_SLOT + 6];
        if range.kind == Range::None {
            slots.fill(0.0);
            return;
        }
        let low = range.low.clamp(0.0, 1.0);
        slots.copy_from_slice(&[
            if range.kind == Range::Luminance {
                0.5
            } else {
                1.0
            },
            low,
            range.high.clamp(low, 1.0),
            range.smoothness.clamp(0.0, 1.0),
            range.hue.rem_euclid(1.0),
            range.amount.clamp(0.0, 1.0),
        ]);
    }

    /// 범위 마스크 가중치(CPU 기준 구현, 셰이더와 같은 식). `rgb`는 노출을 적용한 선형 sRGB다.
    pub fn range_weight(&self, mask: usize, rgb: [f32; 3]) -> f32 {
        let r = self.range(mask);
        let smooth = |edge0: f32, edge1: f32, x: f32| {
            let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        match r.kind {
            Range::None => 1.0,
            Range::Luminance => {
                let lum = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).clamp(0.0, 1.0);
                let v = lum.powf(1.0 / 2.2);
                let s = 0.01 + 0.2 * r.smoothness;
                smooth(r.low - s, r.low + s, v) * (1.0 - smooth(r.high - s, r.high + s, v))
            }
            Range::Color => {
                let hue = crate::tat::hue_turns(rgb);
                let Some(hue) = hue else {
                    return 0.0;
                };
                let mut d = hue - r.hue;
                d -= d.round();
                let width = 0.02 + 0.2 * r.amount;
                1.0 - smooth(width * 0.5, width, d.abs())
            }
        }
    }

    /// 마스크 하나의 로컬 값을 모두 0으로 한다(마스크를 지울 때).
    pub fn clear(&mut self, mask: usize) {
        if mask < MASK_COUNT {
            self.values[mask * PER_MASK..(mask + 1) * PER_MASK].fill(0.0);
        }
    }

    /// 넓은 이웃(안내 영상)이 필요한 로컬 값(텍스처·부분 대비·안개 제거)이 있는가.
    pub fn needs_guide(&self) -> bool {
        (0..MASK_COUNT).any(|m| {
            [Local::Texture, Local::Clarity, Local::Dehaze]
                .iter()
                .any(|l| self.get(m, *l) != 0.0)
        })
    }

    /// 모든 값이 0인가.
    pub fn is_identity(&self) -> bool {
        self.values.iter().all(|v| *v == 0.0)
    }

    /// 셰이더 유니폼(마스크마다 vec4 넷).
    pub fn uniform(&self) -> [[f32; 4]; VALUE_COUNT / 4] {
        std::array::from_fn(|i| std::array::from_fn(|k| self.values[i * 4 + k]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 기본은 항등, 예약 슬롯·범위 밖은 거부, 지우기는 그 마스크만 0으로 한다.
    #[test]
    fn validation_and_clear() {
        let mut locals = MaskLocals::default();
        assert!(locals.is_identity());
        locals.set(1, Local::Clarity, 0.5);
        locals.set(2, Local::Saturation, 2.0);
        assert_eq!(locals.get(2, Local::Saturation), 1.0);
        assert_eq!(MaskLocals::from_values(&locals.values()), Some(locals));
        let mut values = locals.values();
        values[PER_MASK + 15] = 0.1;
        assert!(MaskLocals::from_values(&values).is_none());
        values[PER_MASK + 15] = 0.0;
        values[PER_MASK + RANGE_SLOT] = 0.3;
        assert!(
            MaskLocals::from_values(&values).is_none(),
            "범위 종류는 0·0.5·1만"
        );
        locals.clear(1);
        assert_eq!(locals.get(1, Local::Clarity), 0.0);
        assert_eq!(locals.get(2, Local::Saturation), 1.0);
    }

    /// 범위 마스크: 켜면 값을 담고, 없음으로 되돌리면 슬롯이 모두 0(정규형)이다.
    #[test]
    fn range_round_trips_and_clears() {
        let mut locals = MaskLocals::default();
        let range = RangeMask {
            kind: Range::Luminance,
            low: 0.2,
            high: 0.6,
            ..RangeMask::default()
        };
        locals.set_range(2, range);
        assert_eq!(locals.range(2), range);
        assert!(MaskLocals::from_values(&locals.values()).is_some());
        assert!(locals.range_weight(2, [0.15, 0.15, 0.15]) > 0.9);
        assert!(locals.range_weight(2, [0.9, 0.9, 0.9]) < 0.01);
        locals.set_range(2, RangeMask::default());
        assert!(locals.is_identity());
    }
}
