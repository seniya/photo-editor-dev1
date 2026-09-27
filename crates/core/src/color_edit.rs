//! 렌더 v2: 선형 sRGB 자유 곡선 뒤 연속적인 세 영역 RGB 그레이딩.

/// 채널별 제어점 상한. 끝점 두 개를 포함한다.
pub const MAX_POINTS: usize = 8;
/// 정규 저장 값 수: 네 곡선 × (점 수 + xy 8쌍) + 영역별 RGB EV.
pub const VALUE_COUNT: usize = 77;

/// 유한·정렬된 점만 담는 제한된 자유 곡선. 빈 곡선은 정확한 항등이다.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Curve {
    points: [[f32; 2]; MAX_POINTS],
    len: usize,
}
impl Curve {
    /// 끝점 x=0/1, 최소 간격 0.0001, y=0..1을 검증한다. 역전은 허용한다.
    pub fn new(points: &[[f32; 2]]) -> Option<Self> {
        if points.is_empty() {
            return Some(Self::default());
        }
        if !(2..=MAX_POINTS).contains(&points.len())
            || points[0][0] != 0.0
            || points.last()?[0] != 1.0
            || points
                .iter()
                .flatten()
                .any(|x| !x.is_finite() || !(0.0..=1.0).contains(x))
            || points.windows(2).any(|p| p[1][0] - p[0][0] < 0.0001)
        {
            return None;
        }
        let mut result = Self {
            len: points.len(),
            ..Self::default()
        };
        result.points[..points.len()].copy_from_slice(points);
        Some(result)
    }
    /// 활성 제어점을 정밀 편집 및 직렬화에 제공한다.
    pub fn points(&self) -> &[[f32; 2]] {
        &self.points[..self.len]
    }
    /// 구간 선형 보간. 음수/HDR은 끝점의 이동량을 연장해 계조를 보존한다.
    pub fn apply(&self, x: f32) -> f32 {
        if self.len == 0 {
            return x;
        }
        if x <= 0.0 {
            return x + self.points[0][1];
        }
        if x >= 1.0 {
            return x + self.points[self.len - 1][1] - 1.0;
        }
        for pair in self.points().windows(2) {
            let [a, b] = [pair[0], pair[1]];
            if x <= b[0] {
                if a[0] == a[1] && b[0] == b[1] {
                    return x;
                }
                return a[1] + (x - a[0]) / (b[0] - a[0]) * (b[1] - a[1]);
            }
        }
        x
    }
}

/// 마스터/R/G/B 곡선과 섀도/중간/하이라이트 RGB EV(-2..2).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ColorEdit {
    curves: [Curve; 4],
    grading: [[f32; 3]; 3],
}
impl ColorEdit {
    /// 검증된 곡선 및 유한한 영역별 RGB EV로 명세를 만든다.
    pub fn new(curves: [Curve; 4], grading: [[f32; 3]; 3]) -> Option<Self> {
        grading
            .iter()
            .flatten()
            .all(|v| v.is_finite() && (-2.0..=2.0).contains(v))
            .then_some(Self { curves, grading })
    }
    /// 마스터/R/G/B 곡선을 반환한다.
    pub fn curves(self) -> [Curve; 4] {
        self.curves
    }
    /// 섀도/중간/하이라이트의 RGB EV를 반환한다.
    pub fn grading(self) -> [[f32; 3]; 3] {
        self.grading
    }
    /// 기본 명세이면 이전 렌더 연산을 그대로 유지한다.
    pub fn is_identity(self) -> bool {
        self == Self::default()
    }
    /// CPU 기준 연산. 그레이딩 가중치는 합이 1인 연속 Bernstein 다항식이다.
    pub fn apply(self, mut rgb: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return rgb;
        }
        for (c, value) in rgb.iter_mut().enumerate() {
            *value = self.curves[c + 1].apply(self.curves[0].apply(*value));
        }
        let y = (rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722).clamp(0.0, 1.0);
        let weights = [(1.0 - y) * (1.0 - y), 2.0 * y * (1.0 - y), y * y];
        for (c, value) in rgb.iter_mut().enumerate() {
            let ev: f32 = (0..3).map(|r| weights[r] * self.grading[r][c]).sum();
            *value *= ev.exp2();
        }
        rgb
    }
    /// 정규 고정 길이 payload를 만든다. 비활성 점 슬롯은 0이다.
    pub fn values(self) -> [f32; VALUE_COUNT] {
        let mut values = [0.0; VALUE_COUNT];
        for (c, curve) in self.curves.iter().enumerate() {
            let start = c * 17;
            values[start] = curve.len as f32;
            for (i, p) in curve.points().iter().enumerate() {
                values[start + 1 + i * 2..start + 3 + i * 2].copy_from_slice(p);
            }
        }
        for (r, grade) in self.grading.iter().enumerate() {
            values[68 + r * 3..71 + r * 3].copy_from_slice(grade);
        }
        values
    }
    /// 길이·점 수·미사용 슬롯까지 검증하고 비정규 payload를 거부한다.
    pub fn from_values(values: &[f32]) -> Option<Self> {
        if values.len() != VALUE_COUNT || values.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let mut curves = [Curve::default(); 4];
        for (c, curve) in curves.iter_mut().enumerate() {
            let n = values[c * 17];
            if !(0.0..=8.0).contains(&n) || n.fract() != 0.0 {
                return None;
            }
            let points: Vec<_> = (0..n as usize)
                .map(|i| [values[c * 17 + 1 + i * 2], values[c * 17 + 2 + i * 2]])
                .collect();
            *curve = Curve::new(&points)?;
        }
        let result = Self::new(
            curves,
            std::array::from_fn(|r| std::array::from_fn(|c| values[68 + r * 3 + c])),
        )?;
        (result.values().as_slice() == values).then_some(result)
    }
    /// 두 곡선의 모든 꺾임을 보존해 강도를 혼합한다. 8점을 넘으면 근사하지 않고 거부한다.
    pub fn blend(self, target: Self, percent: u8) -> Option<Self> {
        if percent > 100 {
            return None;
        }
        if percent == 0 {
            return Some(self);
        }
        if percent == 100 {
            return Some(target);
        }
        let t = f32::from(percent) / 100.0;
        let mut curves = [Curve::default(); 4];
        for (c, curve) in curves.iter_mut().enumerate() {
            if self.curves[c] == target.curves[c] {
                *curve = self.curves[c];
                continue;
            }
            let mut xs: Vec<_> = self.curves[c]
                .points()
                .iter()
                .chain(target.curves[c].points())
                .map(|p| p[0])
                .chain([0., 1.])
                .collect();
            xs.sort_by(f32::total_cmp);
            xs.dedup();
            let points: Vec<_> = xs
                .iter()
                .map(|x| {
                    let a = self.curves[c].apply(*x);
                    [*x, a + t * (target.curves[c].apply(*x) - a)]
                })
                .collect();
            *curve = Curve::new(&points)?;
        }
        Self::new(
            curves,
            std::array::from_fn(|r| {
                std::array::from_fn(|c| {
                    self.grading[r][c] + t * (target.grading[r][c] - self.grading[r][c])
                })
            }),
        )
    }
    /// GPU uniform 정렬에 맞춘 20개 vec4를 반환한다.
    pub fn uniform(self) -> [[f32; 4]; 20] {
        let values = self.values();
        std::array::from_fn(|r| {
            std::array::from_fn(|c| values.get(r * 4 + c).copied().unwrap_or(0.0))
        })
    }
}
