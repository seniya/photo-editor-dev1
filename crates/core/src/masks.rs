//! 원본 센서 정규화 좌표의 제한 비파괴 마스크. 외부 부속 파일을 사용하지 않는다.

/// 한 사진의 독립 마스크 슬롯 수. 슬롯 번호가 안정 ID다.
pub const MASK_COUNT: usize = 4;
/// 마스크당 브러시 선분 수. 상한 도달 시 입력을 거부하며 기존 명세를 보존한다.
pub const SEGMENTS: usize = 16;
/// 마스크 하나의 정규 payload: 헤더16 + 선분16×8.
pub const MASK_VALUES: usize = 144;
/// 전체 정규 payload 길이.
pub const VALUE_COUNT: usize = MASK_COUNT * MASK_VALUES;

/// 헤더: 종류(0없음/1선형/2방사/3브러시), 활성, 반전, 강도, ax,ay,bx,by,
/// 페더, 노출EV, 빨강EV, 파랑EV, 선분 수, 예약0×3.
/// 선분: ax,ay,bx,by,반경,경도,불투명도(음수=지우기),예약0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mask {
    values: [f32; MASK_VALUES],
}
impl Default for Mask {
    /// 비활성 슬롯은 모두0인 정규 payload다.
    fn default() -> Self {
        Self {
            values: [0.; MASK_VALUES],
        }
    }
}
impl Mask {
    /// 종류별 중립 보정 마스크를 생성한다.
    pub fn new(kind: u32) -> Option<Self> {
        if !(1..=3).contains(&kind) {
            return None;
        }
        let mut values = [0.; MASK_VALUES];
        values[..13].copy_from_slice(&[
            kind as f32,
            1.,
            0.,
            1.,
            0.25,
            0.5,
            0.75,
            0.5,
            0.5,
            0.,
            0.,
            0.,
            0.,
        ]);
        Self::from_values(&values)
    }
    /// 유한 범위·길이·미사용 슬롯을 검사해 정규 명세만 허용한다.
    pub fn from_values(values: &[f32]) -> Option<Self> {
        if values.len() != MASK_VALUES || values.iter().any(|v| !v.is_finite()) {
            return None;
        }
        if values[0] == 0. {
            return values.iter().all(|v| *v == 0.).then_some(Self::default());
        }
        if ![1., 2., 3.].contains(&values[0])
            || ![0., 1.].contains(&values[1])
            || ![0., 1.].contains(&values[2])
            || !(0.0..=1.0).contains(&values[3])
            || values[4..9].iter().any(|v| !(0.0..=1.0).contains(v))
            || !(-5.0..=5.0).contains(&values[9])
            || values[10..12].iter().any(|v| !(-2.0..=2.0).contains(v))
            || !(0.0..=SEGMENTS as f32).contains(&values[12])
            || values[12].fract() != 0.
            || values[13..16].iter().any(|v| *v != 0.)
        {
            return None;
        }
        if values[0] != 3.
            && (values[12] != 0. || (values[6] - values[4]).hypot(values[7] - values[5]) < 0.001)
        {
            return None;
        }
        let n = values[12] as usize;
        for i in 0..n {
            let s = &values[16 + i * 8..24 + i * 8];
            if s[..4].iter().any(|v| !(0.0..=1.0).contains(v))
                || !(0.001..=1.0).contains(&s[4])
                || !(0.0..=1.0).contains(&s[5])
                || !(-1.0..=1.0).contains(&s[6])
                || s[7] != 0.
            {
                return None;
            }
        }
        if values[16 + n * 8..].iter().any(|v| *v != 0.) {
            return None;
        }
        Some(Self {
            values: values.try_into().ok()?,
        })
    }
    /// 정밀 입력/영속 저장의 전체 값을 반환한다.
    pub fn values(self) -> [f32; MASK_VALUES] {
        self.values
    }
    /// 유효 선분을 추가한다. 실패 시 원래 명세는 변하지 않는다.
    pub fn stroke(self, segment: [f32; 7]) -> Option<Self> {
        let mut v = self.values;
        let n = v[12] as usize;
        if v[0] != 3. || n >= SEGMENTS {
            return None;
        }
        if n > 0 {
            let j = 16 + (n - 1) * 8;
            let dx = v[j + 2] - v[j];
            let dy = v[j + 3] - v[j + 1];
            let ex = segment[2] - segment[0];
            let ey = segment[3] - segment[1];
            if v[j + 2..j + 4] == segment[..2]
                && v[j + 4..j + 7] == segment[4..]
                && (dx * ey - dy * ex).abs() < 1e-6
                && dx * ex + dy * ey > 0.
            {
                v[j + 2] = segment[2];
                v[j + 3] = segment[3];
                return Self::from_values(&v);
            }
        }
        v[16 + n * 8..23 + n * 8].copy_from_slice(&segment);
        v[12] += 1.;
        Self::from_values(&v)
    }
    /// 부드러운 경계 함수를 계산한다. 경도1도 최소 페더로 나눗셈0을 피한다.
    fn feather(distance: f32, hardness: f32) -> f32 {
        let t = ((1. - distance) / (1. - hardness).max(0.0001)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }
    /// 원본 좌표에서 활성/반전/불투명도/지우기를 적용한 가중치를 계산한다.
    pub fn weight(self, p: [f32; 2]) -> f32 {
        let v = self.values;
        if v[0] == 0. || v[1] == 0. {
            return 0.;
        }
        let dx = v[6] - v[4];
        let dy = v[7] - v[5];
        let len = (dx * dx + dy * dy).max(1e-6);
        let mut weight = match v[0] as u32 {
            1 => {
                let t = (((p[0] - v[4]) * dx + (p[1] - v[5]) * dy) / len).clamp(0., 1.);
                let width = v[8].max(0.0001);
                let a = ((t - 0.5) / width + 0.5).clamp(0., 1.);
                a * a * (3. - 2. * a)
            }
            2 => Self::feather((p[0] - v[4]).hypot(p[1] - v[5]) / len.sqrt(), 1. - v[8]),
            _ => 0.,
        };
        if v[0] == 3. {
            for i in 0..v[12] as usize {
                let s = &v[16 + i * 8..24 + i * 8];
                let dx = s[2] - s[0];
                let dy = s[3] - s[1];
                let t = (((p[0] - s[0]) * dx + (p[1] - s[1]) * dy)
                    / (dx * dx + dy * dy).max(1e-12))
                .clamp(0., 1.);
                let coverage = Self::feather(
                    (p[0] - s[0] - t * dx).hypot(p[1] - s[1] - t * dy) / s[4],
                    s[5],
                ) * s[6].abs();
                if s[6] >= 0. {
                    weight += coverage * (1. - weight);
                } else {
                    weight *= 1. - coverage;
                }
            }
        }
        if v[2] != 0. {
            weight = 1. - weight;
        }
        weight * v[3]
    }
    /// 한 슬롯의 국소 노출/색 EV를 선형 RGB에 적용한다.
    pub fn apply(self, p: [f32; 2], rgb: [f32; 3]) -> [f32; 3] {
        let w = self.weight(p);
        let v = self.values;
        [
            rgb[0] * ((v[9] + v[10]) * w).exp2(),
            rgb[1] * (v[9] * w).exp2(),
            rgb[2] * ((v[9] + v[11]) * w).exp2(),
        ]
    }
}

/// 네 슬롯의 합성 순서는 ID 오름차순이며 정본에 모두 포함한다.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Masks(pub [Mask; MASK_COUNT]);
impl Masks {
    /// 빈 마스크 집합인지 반환한다.
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
    /// 길이와 모든 슬롯을 검사한다.
    pub fn from_values(values: &[f32]) -> Option<Self> {
        if values.len() != VALUE_COUNT {
            return None;
        }
        let mut masks = Self::default();
        for i in 0..MASK_COUNT {
            masks.0[i] = Mask::from_values(&values[i * MASK_VALUES..(i + 1) * MASK_VALUES])?;
        }
        Some(masks)
    }
    /// payload와 GPU vec4 정렬이 동일한 전체 값을 반환한다.
    pub fn values(self) -> [f32; VALUE_COUNT] {
        std::array::from_fn(|i| self.0[i / MASK_VALUES].values[i % MASK_VALUES])
    }
    /// CPU 기준의 순서 있는 국소 합성을 수행한다.
    pub fn apply(self, p: [f32; 2], mut rgb: [f32; 3]) -> [f32; 3] {
        for mask in self.0 {
            rgb = mask.apply(p, rgb);
        }
        rgb
    }
    /// GPU uniform을 위한 vec4 배열을 만든다.
    pub fn uniform(self) -> [[f32; 4]; VALUE_COUNT / 4] {
        let v = self.values();
        std::array::from_fn(|i| std::array::from_fn(|j| v[i * 4 + j]))
    }
}
