//! 원본 센서 정규화 좌표의 제한 비파괴 마스크. 외부 부속 파일을 사용하지 않는다.

/// 한 사진의 독립 마스크 슬롯 수. 슬롯 번호가 안정 ID다.
pub const MASK_COUNT: usize = 4;
/// 마스크당 브러시 선분 수. 상한 도달 시 입력을 거부하며 기존 명세를 보존한다.
pub const SEGMENTS: usize = 16;
/// 마스크 하나의 정규 payload: 헤더16 + 선분16×8.
pub const MASK_VALUES: usize = 144;
/// 전체 정규 payload 길이.
pub const VALUE_COUNT: usize = MASK_COUNT * MASK_VALUES;
/// 래스터 마스크 종류 값.
pub const RASTER_KIND: u32 = 4;
/// 래스터 내용 주소의 payload 시작 위치(선분 영역 시작).
const RASTER_ID_AT: usize = 16;

/// 래스터 격자의 내용 주소(정규 인코딩의 SHA-256). core는 해시를 계산하지 않고 값만 옮긴다.
pub type RasterId = [u8; 32];

/// 헤더: 종류(0없음/1선형/2방사/3브러시/4래스터), 활성, 반전, 강도, ax,ay,bx,by,
/// 페더, 노출EV, 빨강EV, 파랑EV, 선분 수, 예약0×3.
/// 선분: ax,ay,bx,by,반경,경도,불투명도(음수=지우기),예약0.
/// 래스터(종류4)는 기하 값·선분 수가 0이고, 선분 영역 앞 16칸에 내용 주소(SHA-256)를
/// 16비트 정수 16개(빅엔디언 순서)로 담는다. f32는 2^24까지 정수를 정확히 표현하므로
/// 왕복이 손실 없다. 격자 자체는 카탈로그 내용 주소 저장소에 있다(ADR-0114).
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
        if values[0] == RASTER_KIND as f32 {
            return Self::raster_from_values(values);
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
    /// 내용 주소를 참조하는 중립 래스터 마스크를 만든다(활성·강도1·보정0).
    pub fn raster(id: RasterId) -> Self {
        let mut values = [0.; MASK_VALUES];
        values[0] = RASTER_KIND as f32;
        values[1] = 1.;
        values[3] = 1.;
        for (i, pair) in id.as_chunks::<2>().0.iter().enumerate() {
            values[RASTER_ID_AT + i] = f32::from(u16::from_be_bytes([pair[0], pair[1]]));
        }
        Self { values }
    }
    /// 보정 값(활성/반전/강도/EV)은 유지하고 참조 격자만 바꾼다. 래스터가 아니면 `None`.
    pub fn with_raster_id(self, id: RasterId) -> Option<Self> {
        self.raster_id()?;
        let mut values = Self::raster(id).values;
        values[1..4].copy_from_slice(&self.values[1..4]);
        values[9..12].copy_from_slice(&self.values[9..12]);
        Self::from_values(&values)
    }
    /// 종류4의 정규 조건: 기하·선분 수·예약 0, 주소 칸은 0..=65535 정수, 나머지 0.
    fn raster_from_values(values: &[f32]) -> Option<Self> {
        if ![0., 1.].contains(&values[1])
            || ![0., 1.].contains(&values[2])
            || !(0.0..=1.0).contains(&values[3])
            || values[4..9].iter().any(|v| *v != 0.)
            || !(-5.0..=5.0).contains(&values[9])
            || values[10..12].iter().any(|v| !(-2.0..=2.0).contains(v))
            || values[12..16].iter().any(|v| *v != 0.)
            || values[RASTER_ID_AT..RASTER_ID_AT + 16]
                .iter()
                .any(|v| !(0.0..=65535.0).contains(v) || v.fract() != 0.)
            || values[RASTER_ID_AT + 16..].iter().any(|v| *v != 0.)
        {
            return None;
        }
        Some(Self {
            values: values.try_into().ok()?,
        })
    }
    /// 활성·반전·강도·EV를 유지한 채 주어진 격자를 참조하는 래스터 슬롯으로 바꾼다.
    /// 빈 슬롯은 그대로 둔다.
    pub fn to_raster(self, id: RasterId) -> Self {
        if self.values[0] == 0. {
            return self;
        }
        let mut values = Self::raster(id).values;
        values[1..4].copy_from_slice(&self.values[1..4]);
        values[9..12].copy_from_slice(&self.values[9..12]);
        Self { values }
    }
    /// 벡터 슬롯의 덮음(활성·반전·강도를 뺀 0..1)을 칸 중심에서 표본화해 격자로 옮긴다.
    /// 반전·강도는 슬롯 값으로 남으므로 [`Self::to_raster`]와 함께 쓰면 같은 가중치가 된다.
    /// 빈 슬롯·래스터 슬롯은 `None`이다.
    pub fn coverage_grid(self, width: u32, height: u32) -> Option<crate::raster_mask::RasterMask> {
        if self.values[0] == 0. || self.raster_id().is_some() {
            return None;
        }
        let mut plain = self.values;
        plain[1] = 1.;
        plain[2] = 0.;
        plain[3] = 1.;
        let plain = Self { values: plain };
        crate::raster_mask::RasterMask::from_fn(width, height, |p| plain.weight(p)).ok()
    }
    /// 래스터 슬롯이면 참조 주소를 돌려준다.
    pub fn raster_id(self) -> Option<RasterId> {
        if self.values[0] != RASTER_KIND as f32 {
            return None;
        }
        let mut id = [0; 32];
        for i in 0..16 {
            let word = self.values[RASTER_ID_AT + i] as u16;
            id[i * 2..i * 2 + 2].copy_from_slice(&word.to_be_bytes());
        }
        Some(id)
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
    pub(crate) fn feather(distance: f32, hardness: f32) -> f32 {
        let t = ((1. - distance) / (1. - hardness).max(0.0001)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }
    /// 원본 좌표에서 활성/반전/불투명도/지우기를 적용한 가중치를 계산한다.
    /// 래스터 슬롯은 격자 없이 덮음 0으로 본다([`Self::weight_with`] 참고).
    pub fn weight(self, p: [f32; 2]) -> f32 {
        self.weight_with(p, None)
    }
    /// 래스터 슬롯의 격자를 받아 가중치를 계산한다. 격자가 없으면 덮음 0이며,
    /// 누락을 사용자에게 알리는 것은 호출 측 책임이다(조용히 다른 격자로 대체하지 않는다).
    pub fn weight_with(self, p: [f32; 2], raster: Option<&crate::raster_mask::RasterMask>) -> f32 {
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
            RASTER_KIND => raster.map_or(0., |r| r.sample(p)),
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
        self.apply_with(p, rgb, None)
    }
    /// 래스터 격자를 받아 국소 노출/색 EV를 적용한다.
    pub fn apply_with(
        self,
        p: [f32; 2],
        rgb: [f32; 3],
        raster: Option<&crate::raster_mask::RasterMask>,
    ) -> [f32; 3] {
        let w = self.weight_with(p, raster);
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
    pub fn apply(self, p: [f32; 2], rgb: [f32; 3]) -> [f32; 3] {
        self.apply_with(p, rgb, &[None; MASK_COUNT])
    }
    /// 슬롯별 래스터 격자를 받아 순서 있는 국소 합성을 수행한다.
    pub fn apply_with(
        self,
        p: [f32; 2],
        mut rgb: [f32; 3],
        rasters: &[Option<&crate::raster_mask::RasterMask>; MASK_COUNT],
    ) -> [f32; 3] {
        for (mask, raster) in self.0.into_iter().zip(rasters) {
            rgb = mask.apply_with(p, rgb, *raster);
        }
        rgb
    }
    /// 래스터 슬롯이 하나라도 있는지 반환한다(PED9/MasksV2 선택 기준).
    pub fn has_raster(self) -> bool {
        self.0.iter().any(|m| m.raster_id().is_some())
    }
    /// 슬롯 순서의 래스터 참조를 돌려준다.
    pub fn raster_ids(self) -> [Option<RasterId>; MASK_COUNT] {
        self.0.map(Mask::raster_id)
    }
    /// GPU uniform을 위한 vec4 배열을 만든다.
    pub fn uniform(self) -> [[f32; 4]; VALUE_COUNT / 4] {
        let v = self.values();
        std::array::from_fn(|i| std::array::from_fn(|j| v[i * 4 + j]))
    }
}
