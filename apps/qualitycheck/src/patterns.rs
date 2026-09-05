//! 합성 테스트 패턴 — 정답을 알고 있는 입력을 만든다.
//!
//! ## 왜 합성 패턴인가
//!
//! 실제 사진으로는 데모자이킹 품질을 **측정할 수 없다.** 정답 이미지가 없기 때문이다.
//! 센서가 이미 CFA로 걸러진 값만 기록하므로, "이 픽셀의 진짜 색이 무엇이었나"를 알
//! 방법이 없다. 사진 비교로는 "이쪽이 더 선명해 보인다"까지만 말할 수 있다.
//!
//! 합성 패턴은 그 문제를 뒤집는다. **먼저 정답 이미지를 만들고, 그것을 CFA로 걸러
//! 모자이크한 뒤, 파이프라인이 얼마나 되살리는지 잰다.** 정답을 우리가 만들었으므로
//! 오차를 정확히 계산할 수 있다.
//!
//! 색 측정 하네스가 "중성의 정답은 정의된다"는 성질을 이용한 것과 같은 발상이다
//! (docs/validation/color-accuracy.md §3).
//!
//! ## 패턴 선정 기준
//!
//! 데모자이킹이 실패하는 방식은 정해져 있다. 각 패턴은 그중 하나를 겨냥한다.
//!
//! - **평탄면** — 실패할 이유가 없는 경우. 여기서 틀리면 기본 산술이 잘못된 것이다
//! - **사선 경계** — 지퍼링(zippering)이 나타나는 곳. 축에 정렬된 경계는 CFA 격자와
//!   맞아떨어져 오히려 쉽다
//! - **고주파 무채색** — 위색(false color)이 나타나는 곳. 정답이 무채색이므로 **결과에
//!   나타나는 채도가 곧 인공물**이다. 기준값이 필요 없는 강력한 지표다
//! - **유채색 경계** — 색 경계에서의 번짐과 색수차성 인공물
//! - **나이키스트 격자** — 1픽셀 교대 패턴. CFA 샘플링의 이론적 한계이며 어떤
//!   알고리즘도 완전히 복원할 수 없다. **얼마나 우아하게 실패하는지**를 본다

/// 픽셀 개구를 적분할 때 한 변을 나누는 표본 수.
///
/// 4x4 = 16 표본이면 경계가 픽셀을 가로지르는 위치를 충분히 세밀하게 담는다. 늘려도
/// 결과가 거의 바뀌지 않으므로 비용을 아꼈다.
const APERTURE_SAMPLES: usize = 4;

/// 정답 이미지. 선형 RGB(0~1)를 채널 순서로 담는다.
pub struct Truth {
    pub width: u32,
    pub height: u32,
    /// `width * height * 3` 길이의 선형 RGB.
    pub linear: Vec<f32>,
    /// 패턴 이름.
    pub name: &'static str,
    /// 정답이 무채색인지. 참이면 결과의 채도가 전부 위색이다.
    pub neutral: bool,
    /// 이 패턴으로 무엇을 보려는지.
    pub targets: &'static str,
    /// 사선 경계 패턴이면 각 행의 경계 x 좌표를 계산하는 계수 `(절편, 기울기)`.
    ///
    /// 해상력(MTF) 측정에 필요하다. 경계 위치를 추정하지 않고 **이미 아는 값을 쓰면**
    /// 추정 오차가 결과에 섞이지 않는다. 경계가 없는 패턴은 `None`이다.
    pub edge_line: Option<(f64, f64)>,
}

impl Truth {
    fn new(
        name: &'static str,
        neutral: bool,
        targets: &'static str,
        width: u32,
        height: u32,
        f: impl Fn(f64, f64) -> [f32; 3],
    ) -> Self {
        let mut linear = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height {
            for x in 0..width {
                // 픽셀 **면적 전체**를 적분한다.
                //
                // 실제 센서는 픽셀 중심의 한 점이 아니라 면적의 빛을 모은다. 중심값만
                // 취하면 **물리적으로 존재할 수 없는 무한히 날카로운 경계**가 만들어져
                // 두 가지 문제가 생긴다.
                //
                // - 해상력(MTF)이 측정 범위 끝까지 1에 가깝게 남아 판별력이 없다
                // - 데모자이킹의 난이도가 실제보다 과장된다 — 어떤 센서도 그런 입력을
                //   받지 않기 때문이다
                //
                // 적분하면 개구 한계 MTF(sinc, 50% 지점 약 0.603 cyc/px)가 정답의
                // 기준선이 되고, 파이프라인이 **추가로** 얼마나 번지게 하는지 볼 수 있다.
                let mut acc = [0.0f32; 3];
                for sy in 0..APERTURE_SAMPLES {
                    for sx in 0..APERTURE_SAMPLES {
                        // 픽셀 `x`가 연속 좌표 `[x, x+1)`을 덮는다고 본다.
                        //
                        // 중심 기준 `[x-0.5, x+0.5)`으로 두면 표본의 절반이 이웃 칸으로
                        // 넘어가, 1픽셀 격자 같은 패턴이 **평탄하게 뭉개진다.** 실제로
                        // 나이키스트 격자가 균일한 회색이 되어 측정이 무의미해졌다.
                        let ox = (sx as f64 + 0.5) / APERTURE_SAMPLES as f64;
                        let oy = (sy as f64 + 0.5) / APERTURE_SAMPLES as f64;
                        let v = f(f64::from(x) + ox, f64::from(y) + oy);
                        for c in 0..3 {
                            acc[c] += v[c];
                        }
                    }
                }
                let n = (APERTURE_SAMPLES * APERTURE_SAMPLES) as f32;
                linear.extend_from_slice(&[acc[0] / n, acc[1] / n, acc[2] / n]);
            }
        }
        Self {
            width,
            height,
            linear,
            name,
            neutral,
            targets,
            edge_line: None,
        }
    }

    /// 사선 경계의 위치를 알려 준다. 해상력 측정에 쓴다.
    fn with_edge_line(mut self, intercept: f64, slope: f64) -> Self {
        self.edge_line = Some((intercept, slope));
        self
    }

    /// 지정한 행의 경계 x 좌표. 경계가 없는 패턴은 `None`.
    pub fn edge_x_at(&self, y: u32) -> Option<f64> {
        self.edge_line
            .map(|(intercept, slope)| intercept + f64::from(y) * slope)
    }

    /// 픽셀의 선형 RGB.
    pub fn at(&self, x: u32, y: u32) -> [f32; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.linear[i], self.linear[i + 1], self.linear[i + 2]]
    }
}

/// 균일한 무채색 평탄면.
///
/// 데모자이킹이 실패할 이유가 없는 경우다. 여기서 오차가 나오면 알고리즘이 아니라
/// 블랙 레벨·정규화·가중치 같은 기본 산술이 틀린 것이다.
fn flat_gray(size: u32) -> Truth {
    Truth::new(
        "flat_gray",
        true,
        "기본 산술 — 실패할 이유가 없는 경우",
        size,
        size,
        |_, _| [0.5, 0.5, 0.5],
    )
}

/// 사선 무채색 경계.
///
/// 지퍼링을 보기 위한 패턴이다. 기울기를 1:8로 둔 이유는 축 정렬 경계가 CFA 격자와
/// 맞아떨어져 **문제를 숨기기** 때문이다. 사선은 격자와 위상이 계속 어긋나 모든
/// 국면이 한 이미지에 나타난다.
fn slanted_edge(size: u32) -> Truth {
    Truth::new(
        "slanted_edge",
        true,
        "지퍼링·해상력 — 사선 경계에서의 계단 인공물과 번짐",
        size,
        size,
        |x, y| {
            // 경계선: x = size/2 + y/8. 완만한 사선이다.
            let boundary = f64::from(size) * 0.5 + y / 8.0;
            let v = if x < boundary { 0.06f32 } else { 0.78 };
            [v, v, v]
        },
    )
    .with_edge_line(f64::from(size) * 0.5, 1.0 / 8.0)
}

/// 무채색 주파수 스윕.
///
/// 왼쪽에서 오른쪽으로 공간 주파수가 올라가는 무채색 줄무늬다. **정답이 무채색이므로
/// 결과에 나타나는 채도는 전부 위색(false color)이다.** 어느 주파수에서 위색이
/// 시작되는지 볼 수 있다.
fn neutral_sweep(size: u32) -> Truth {
    Truth::new(
        "neutral_sweep",
        true,
        "위색 — 고주파 무채색에서 생기는 색 인공물",
        size,
        size,
        |x, _| {
            let t = x / f64::from(size);
            // 주파수를 t에 비례해 올린다. 위상은 적분값이어야 매끄럽다.
            let phase = std::f64::consts::PI * (t * t) * f64::from(size) * 0.5;
            let v = (0.42 + 0.34 * phase.sin()) as f32;
            [v, v, v]
        },
    )
}

/// 유채색 수직 막대.
///
/// 색 경계에서의 번짐을 본다. 채널마다 표본 밀도가 다르므로(녹색이 두 배) 경계가
/// 채널별로 다르게 흐려지며, 그것이 색 번짐으로 나타난다.
fn color_bars(size: u32) -> Truth {
    const BARS: [[f32; 3]; 6] = [
        [0.75, 0.06, 0.06],
        [0.06, 0.75, 0.06],
        [0.06, 0.06, 0.75],
        [0.75, 0.75, 0.06],
        [0.75, 0.06, 0.75],
        [0.06, 0.75, 0.75],
    ];
    Truth::new(
        "color_bars",
        false,
        "색 번짐 — 유채색 경계에서의 채널별 흐려짐",
        size,
        size,
        move |x, _| {
            let bar = ((x * BARS.len() as f64) / f64::from(size)).floor().max(0.0) as usize;
            BARS[bar.min(BARS.len() - 1)]
        },
    )
}

/// 1픽셀 무채색 격자 — 나이키스트 한계.
///
/// CFA 샘플링이 이론적으로 복원할 수 없는 패턴이다. 어떤 알고리즘도 정답을 되살리지
/// 못하므로 PSNR은 나쁘게 나온다. 여기서 보려는 것은 정확도가 아니라 **실패의 성격**이다
/// — 무채색 얼룩으로 무너지는지, 색이 끼며 무너지는지.
fn nyquist_checker(size: u32) -> Truth {
    Truth::new(
        "nyquist_checker",
        true,
        "나이키스트 한계 — 복원 불가 영역에서 실패하는 방식",
        size,
        size,
        |x, y| {
            // 좌표가 실수이므로 내림해 격자를 판정한다.
            let cell = (x.floor() as i64 + y.floor() as i64).rem_euclid(2);
            let v = if cell == 0 { 0.72f32 } else { 0.10 };
            [v, v, v]
        },
    )
}

/// 측정에 쓰는 패턴 전체.
pub fn all(size: u32) -> Vec<Truth> {
    vec![
        flat_gray(size),
        slanted_edge(size),
        neutral_sweep(size),
        color_bars(size),
        nyquist_checker(size),
    ]
}
