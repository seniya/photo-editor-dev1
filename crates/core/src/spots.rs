//! 점 제거(Lightroom Spot Removal: Heal·Clone, 비생성형, roadmap_131 E7).
//!
//! 점마다 대상·원본 중심(원본 활성 영역 정규 좌표), 반지름(활성 영역 짧은 변 대비), 페더,
//! 불투명도, 방식(복제·힐링)을 둔다. 현상은 **센서 원본 값**에서 한다. GPU 업로드 직전에
//! 대상 원 안의 화소를 원본 원의 같은 CFA 위상 화소로 바꾸므로(이동량을 CFA 주기로 맞춘다),
//! 뒤의 데모자이크·톤·색·출력이 모두 그대로 따른다. 힐링은 두 원 둘레의 채널 평균 차이를
//! 더해 밝기·색을 대상 주변에 맞춘다. 편집 형식 PED13(`PEDD`)에 담는다.

/// 최대 점 수.
pub const SPOT_COUNT: usize = 16;
/// 점 하나의 값 수: 대상 x·y, 원본 x·y, 반지름, 페더, 불투명도, 방식.
pub const SPOT_VALUES: usize = 8;
/// 전체 값 수.
pub const VALUE_COUNT: usize = SPOT_COUNT * SPOT_VALUES;
/// 반지름 상한(짧은 변 대비).
pub const MAX_RADIUS: f32 = 0.2;

/// 점 하나.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// 대상 중심(활성 영역 정규 좌표).
    pub target: [f32; 2],
    /// 원본 중심.
    pub source: [f32; 2],
    /// 반지름(활성 영역 짧은 변 대비, 0.002~0.2).
    pub radius: f32,
    /// 페더(0 딱딱함 ~ 1 부드러움).
    pub feather: f32,
    /// 불투명도(0~1).
    pub opacity: f32,
    /// 참이면 힐링(주변 밝기·색 맞춤), 거짓이면 복제.
    pub heal: bool,
}

impl Spot {
    /// 대상 점에 원본을 오른쪽(가장자리면 왼쪽)으로 반지름 2.5배 떨어뜨린 힐링 점.
    pub fn new(target: [f32; 2], radius: f32, aspect: f32) -> Self {
        let radius = radius.clamp(0.002, MAX_RADIUS);
        // 반지름은 짧은 변 기준이라 x 정규 좌표에서는 aspect(짧은 변/폭)만큼 줄어든다.
        let dx = 2.5 * radius * aspect;
        let sx = if target[0] + dx <= 1.0 {
            target[0] + dx
        } else {
            target[0] - dx
        };
        Self {
            target,
            source: [sx.clamp(0.0, 1.0), target[1]],
            radius,
            feather: 0.5,
            opacity: 1.0,
            heal: true,
        }
    }

    /// 대상 원 안의 가중치(중심 1, 가장자리 0). `d`는 반지름 단위 거리다.
    pub fn weight(&self, d: f32) -> f32 {
        if d >= 1.0 {
            return 0.0;
        }
        let inner = 1.0 - self.feather.clamp(0.0, 1.0) * 0.8;
        if d <= inner {
            return self.opacity;
        }
        let t = (d - inner) / (1.0 - inner);
        self.opacity * (1.0 - t * t * (3.0 - 2.0 * t))
    }
}

/// 검증된 점 목록(빈 칸은 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spots {
    values: [f32; VALUE_COUNT],
}

impl Default for Spots {
    /// 점이 없다.
    fn default() -> Self {
        Self {
            values: [0.0; VALUE_COUNT],
        }
    }
}

impl Spots {
    /// 저장 값 전체를 원자 검증한다. 빈 칸 뒤의 점, 범위 밖 값은 거부한다.
    pub fn from_values(values: &[f32]) -> Option<Self> {
        let values: [f32; VALUE_COUNT] = values.try_into().ok()?;
        let mut ended = false;
        for chunk in values.chunks(SPOT_VALUES) {
            if chunk.iter().all(|v| *v == 0.0) {
                ended = true;
                continue;
            }
            if ended
                || chunk.iter().any(|v| !v.is_finite())
                || chunk[..4].iter().any(|v| !(0.0..=1.0).contains(v))
                || !(0.002..=MAX_RADIUS).contains(&chunk[4])
                || !(0.0..=1.0).contains(&chunk[5])
                || !(0.0..=1.0).contains(&chunk[6])
                || ![0.0, 1.0].contains(&chunk[7])
            {
                return None;
            }
        }
        Some(Self { values })
    }

    /// 저장 순서의 값.
    pub fn values(&self) -> [f32; VALUE_COUNT] {
        self.values
    }

    /// 점 목록.
    pub fn list(&self) -> Vec<Spot> {
        self.values
            .chunks(SPOT_VALUES)
            .take_while(|c| c.iter().any(|v| *v != 0.0))
            .map(|c| Spot {
                target: [c[0], c[1]],
                source: [c[2], c[3]],
                radius: c[4],
                feather: c[5],
                opacity: c[6],
                heal: c[7] != 0.0,
            })
            .collect()
    }

    /// 목록으로 다시 만든다. 상한을 넘거나 값이 범위 밖이면 `None`.
    pub fn from_list(list: &[Spot]) -> Option<Self> {
        if list.len() > SPOT_COUNT {
            return None;
        }
        let mut values = [0.0; VALUE_COUNT];
        for (i, s) in list.iter().enumerate() {
            values[i * SPOT_VALUES..(i + 1) * SPOT_VALUES].copy_from_slice(&[
                s.target[0],
                s.target[1],
                s.source[0],
                s.source[1],
                s.radius,
                s.feather,
                s.opacity,
                if s.heal { 1.0 } else { 0.0 },
            ]);
        }
        Self::from_values(&values)
    }

    /// 점이 없는가.
    pub fn is_empty(&self) -> bool {
        self.values.iter().all(|v| *v == 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 목록 왕복·상한·빈 칸 뒤의 점 거부·원본 기본 위치를 확인한다.
    #[test]
    fn list_round_trip_and_validation() {
        let spot = Spot::new([0.99, 0.5], 0.02, 0.66);
        assert!(
            spot.source[0] < spot.target[0],
            "가장자리면 원본을 왼쪽에 둔다"
        );
        let spots = Spots::from_list(&[spot, Spot::new([0.2, 0.2], 0.05, 1.0)]).unwrap();
        assert_eq!(spots.list().len(), 2);
        assert_eq!(Spots::from_values(&spots.values()), Some(spots));
        let mut gap = spots.values();
        gap.copy_within(SPOT_VALUES..2 * SPOT_VALUES, 2 * SPOT_VALUES);
        gap[SPOT_VALUES..2 * SPOT_VALUES].fill(0.0);
        assert!(Spots::from_values(&gap).is_none(), "빈 칸 뒤 점 거부");
        assert!(Spots::from_list(&vec![spot; SPOT_COUNT + 1]).is_none());
        assert_eq!(spot.weight(0.0), 1.0);
        assert_eq!(spot.weight(1.0), 0.0);
    }
}
