//! 원본 공간의 제한된 휘도 unsharp. 노이즈 감소 다음, 리샘플/톤 이전에 적용한다.
/// 강도, 정수 원본 반경, 선형 휘도 문턱값의 기본값.
pub const NEUTRAL: [f32; 3] = [0.0, 1.0, 0.0];
/// 유한 강도 0..2, 정수 반경 1..3, 문턱값 0..0.2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sharpen {
    values: [f32; 3],
}
impl Default for Sharpen {
    /// 새 사진의 선명화를 해제한다.
    fn default() -> Self {
        Self { values: NEUTRAL }
    }
}
impl Sharpen {
    /// 전체 그룹을 원자 검증하며 비유한 값과 분수 반경은 거부한다.
    pub fn new(values: [f32; 3]) -> Option<Self> {
        (values.iter().all(|v| v.is_finite())
            && (0.0..=2.0).contains(&values[0])
            && (1.0..=3.0).contains(&values[1])
            && values[1].fract() == 0.0
            && (0.0..=0.2).contains(&values[2]))
        .then_some(Self { values })
    }
    /// 저장과 정밀 입력의 순서 값을 반환한다.
    pub fn values(self) -> [f32; 3] {
        self.values
    }
    /// 강도 0은 반경/문턱값과 무관하게 산술을 생략한다.
    pub fn is_identity(self) -> bool {
        self.values[0] == 0.0
    }
    /// f64 독립 기준. 호출자는 활성 영역 경계를 복제한 노이즈 감소 후 표본을 제공한다.
    pub fn filter(self, sample: impl Fn(i32, i32) -> [f64; 3]) -> [f64; 3] {
        let center = sample(0, 0);
        if self.is_identity() {
            return center;
        }
        let luma = |p: [f64; 3]| p[0] * 0.2126 + p[1] * 0.7152 + p[2] * 0.0722;
        let r = self.values[1] as i32;
        let mut sum = 0.0;
        let mut weights = 0.0;
        for dy in -r..=r {
            for dx in -r..=r {
                let w = f64::from((r + 1 - dx.abs()) * (r + 1 - dy.abs()));
                sum += luma(sample(dx, dy)) * w;
                weights += w;
            }
        }
        let detail = luma(center) - sum / weights;
        let delta = (f64::from(self.values[0])
            * detail.signum()
            * (detail.abs() - f64::from(self.values[2])).max(0.0))
        .clamp(-0.1, 0.1);
        center.map(|v| v + delta)
    }
}
