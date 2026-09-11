//! 수동 3×3 노이즈 감소. 선형 sRGB, 원본 픽셀 반경 1, 경계 복제.
/// 밝기·색 강도와 세부 보존의 기본값. 강도 0은 산술 없이 입력을 반환한다.
pub const NEUTRAL: [f32; 3] = [0.0, 0.0, 0.5];
/// 검증된 밝기/색/세부 보존 값(각 0..=1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Denoise {
    values: [f32; 3],
}
impl Default for Denoise {
    /// 초기 사진의 필터를 해제한다.
    fn default() -> Self {
        Self { values: NEUTRAL }
    }
}
impl Denoise {
    /// 비유한 수와 범위 밖 값을 부분 적용 없이 거부한다.
    pub fn new(values: [f32; 3]) -> Option<Self> {
        values
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            .then_some(Self { values })
    }
    /// 저장/정밀 입력의 고정 순서 값을 반환한다.
    pub fn values(self) -> [f32; 3] {
        self.values
    }
    /// 세부 값과 관계없이 두 강도가 0이면 픽셀 항등이다.
    pub fn is_identity(self) -> bool {
        self.values[0] == 0.0 && self.values[1] == 0.0
    }
    /// GPU와 독립적인 f64 CPU 기준. 행 우선 3×3의 중심은 4번이다.
    pub fn filter(self, samples: [[f64; 3]; 9]) -> [f64; 3] {
        let center = samples[4];
        if self.is_identity() {
            return center;
        }
        let luma = |p: [f64; 3]| p[0] * 0.2126 + p[1] * 0.7152 + p[2] * 0.0722;
        let y = luma(center);
        let sigma = 0.005 + 0.195 * (1.0 - f64::from(self.values[2]));
        let mut sum = [0.0; 3];
        let mut weight = 0.0;
        for (i, p) in samples.into_iter().enumerate() {
            let delta = luma(p) - y;
            let spatial = if i == 4 {
                1.0
            } else if i % 2 == 1 {
                0.5
            } else {
                0.25
            };
            let w = spatial / (1.0 + delta * delta / (sigma * sigma));
            for c in 0..3 {
                sum[c] += p[c] * w;
            }
            weight += w;
        }
        let average = sum.map(|v| v / weight);
        let ay = luma(average);
        std::array::from_fn(|c| {
            center[c]
                + f64::from(self.values[0]) * (ay - y)
                + f64::from(self.values[1]) * ((average[c] - ay) - (center[c] - y))
        })
    }
}
