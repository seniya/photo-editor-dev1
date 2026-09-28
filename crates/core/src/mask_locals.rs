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
/// 마스크 하나에서 쓰는 슬롯 수. 나머지는 예약(0)이다.
pub const USED: usize = 9;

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
                && if i % PER_MASK < USED {
                    (-1.0..=1.0).contains(v)
                } else {
                    *v == 0.0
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
        values[PER_MASK + 12] = 0.1;
        assert!(MaskLocals::from_values(&values).is_none());
        locals.clear(1);
        assert_eq!(locals.get(1, Local::Clarity), 0.0);
        assert_eq!(locals.get(2, Local::Saturation), 1.0);
    }
}
