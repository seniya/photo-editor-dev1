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
//! (docs/plan/color-accuracy.md §3).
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
}

impl Truth {
    fn new(
        name: &'static str,
        neutral: bool,
        targets: &'static str,
        width: u32,
        height: u32,
        f: impl Fn(u32, u32) -> [f32; 3],
    ) -> Self {
        let mut linear = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height {
            for x in 0..width {
                linear.extend_from_slice(&f(x, y));
            }
        }
        Self {
            width,
            height,
            linear,
            name,
            neutral,
            targets,
        }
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
        "지퍼링 — 사선 경계에서의 계단 인공물",
        size,
        size,
        |x, y| {
            // 경계선: x = size/2 + y/8. 완만한 사선이다.
            let boundary = size as f32 * 0.5 + y as f32 / 8.0;
            let v = if (x as f32) < boundary { 0.06 } else { 0.78 };
            [v, v, v]
        },
    )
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
            let t = x as f32 / size as f32;
            // 주파수를 t에 비례해 올린다. 위상은 적분값이어야 매끄럽다.
            let phase = std::f32::consts::PI * (t * t) * size as f32 * 0.5;
            let v = 0.42 + 0.34 * phase.sin();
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
            let bar = ((x * BARS.len() as u32) / size) as usize;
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
            let v = if (x + y) % 2 == 0 { 0.72 } else { 0.10 };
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
