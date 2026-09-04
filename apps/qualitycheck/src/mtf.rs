//! 해상력 측정 — 기울어진 경계에서 MTF를 구한다.
//!
//! ## 왜 오차만으로는 부족한가
//!
//! PSNR과 절대 오차는 "정답과 얼마나 다른가"를 말한다. 그러나 데모자이킹의 절충은
//! **흐림과 인공물 사이**에 있다 — 세게 보간하면 선명하지만 지퍼링이 생기고, 약하게
//! 하면 깨끗하지만 뭉개진다. 두 실패가 오차에는 비슷하게 나타나므로 구분되지 않는다.
//!
//! 해상력을 따로 재야 그 축을 볼 수 있다. X-Trans 전용 경로(roadmap_02 C3)의 설계가
//! 정확히 그 절충이므로, 그것을 하기 전에 이 지표가 필요하다.
//!
//! ## 기울어진 경계법
//!
//! 축에 정렬된 경계로는 픽셀 간격보다 세밀한 정보를 얻을 수 없다. 경계를 살짝 기울이면
//! **행마다 경계가 조금씩 다른 위치에 놓이므로**, 여러 행을 모아 픽셀보다 촘촘한
//! 경계 단면(ESF)을 만들 수 있다. 그것을 미분하면 선 확산 함수(LSF)이고, 푸리에
//! 변환하면 MTF다.
//!
//! ISO 12233이 규정한 방법의 핵심이 이것이다. 여기서는 합성 패턴을 쓰므로 경계의
//! 기울기를 이미 알고 있어 과정이 단순해진다.
//!
//! ## 0.5 cycles/pixel을 넘는 값이 나올 수 있다
//!
//! 픽셀 격자의 나이키스트 주파수는 0.5 cycles/pixel이다. 그런데 기울어진 경계법은
//! 여러 행을 모아 **픽셀보다 촘촘한 단면**을 만들므로 그보다 높은 주파수까지 측정한다.
//! 이 구현은 1/4 픽셀 간격으로 모으므로 최대 2 cycles/pixel까지 나온다.
//!
//! 물리적으로 의미 있는 것은 0.5 이하이지만 그 위의 값도 **비교 지표로는 유효하다** —
//! 두 알고리즘 중 어느 쪽이 더 선명한지 가리는 데 쓸 수 있다.
//!
//! 참고로 **픽셀 개구(aperture)만 있는 이상적인 경우** MTF는 sinc 함수가 되고 그 50%
//! 지점이 약 **0.603 cycles/pixel**이다. 테스트가 이 값을 절대 기준으로 삼는다.
//!
//! ## FFT를 쓰지 않는다
//!
//! 표본이 수십 개 수준이라 단순 DFT로 충분하다. `O(n²)`이지만 n이 작아 무의미한 비용이며,
//! 의존성을 하나 아끼는 편이 낫다.

/// MTF 측정 결과.
#[derive(Debug, Clone, PartialEq)]
pub struct MtfResult {
    /// MTF가 50%로 떨어지는 공간 주파수 (cycles/pixel).
    ///
    /// 이론적 상한은 나이키스트 주파수인 **0.5**다. 높을수록 선명하다.
    pub mtf50: f64,
    /// MTF가 10%로 떨어지는 주파수. 미세 대비의 한계를 본다.
    pub mtf10: f64,
    /// 경계 폭 — ESF가 10%에서 90%로 올라가는 데 걸리는 픽셀 수.
    ///
    /// MTF보다 직관적이다. 작을수록 선명하다.
    pub edge_width: f64,
    /// ESF를 만드는 데 쓴 표본 수. 적으면 결과를 신뢰할 수 없다.
    pub samples: usize,
}

/// ESF를 만들 때 픽셀을 나누는 세밀도.
///
/// 4로 두면 1/4 픽셀 간격의 단면을 얻는다. 크게 하면 세밀하지만 칸마다 표본이 줄어
/// 잡음이 커진다. 기울기 1:8 경계에서 8행마다 위상이 한 바퀴 도므로 4는 넉넉하다.
const SUBPIXEL_BINS: usize = 4;

/// 경계 양쪽으로 볼 범위 (픽셀).
const HALF_WINDOW: i32 = 8;

/// 기울어진 무채색 경계 이미지에서 MTF를 구한다.
///
/// `edge_x_at`은 각 행의 경계 x 좌표를 돌려주는 함수다. 합성 패턴이므로 이미 알고 있고,
/// 그래서 경계를 추정하는 단계를 건너뛸 수 있다 — 추정 오차가 결과에 섞이지 않는다.
///
/// 표본이 부족하면 `None`을 돌려준다. 숫자를 내는 것보다 낼 수 없다고 말하는 편이 낫다.
pub fn measure_slanted_edge(
    rgb: &[u8],
    width: u32,
    height: u32,
    edge_x_at: impl Fn(u32) -> f64,
) -> Option<MtfResult> {
    // ── 1) 경계 단면(ESF)을 서브픽셀 칸에 모은다 ──────────────────────
    let bins = (HALF_WINDOW as usize * 2) * SUBPIXEL_BINS;
    let mut sums = vec![0.0f64; bins];
    let mut counts = vec![0usize; bins];
    let mut samples = 0usize;

    for y in 0..height {
        let edge = edge_x_at(y);
        // 끝점을 포함해야 마지막 칸이 채워진다. `x = floor(edge) + dx`이므로 거리는
        // `[dx-1, dx]` 범위를 갖고, 반열린 구간을 쓰면 위쪽 칸이 비어 측정이 거부된다.
        for dx in -HALF_WINDOW..=HALF_WINDOW {
            // 경계로부터의 부호 있는 거리. 행마다 경계 위치가 달라 칸이 촘촘히 채워진다.
            let x = (edge.floor() as i32) + dx;
            if x < 0 || x >= width as i32 {
                continue;
            }
            let distance = f64::from(x) - edge;
            let bin = ((distance + f64::from(HALF_WINDOW)) * SUBPIXEL_BINS as f64).floor();
            if bin < 0.0 || bin >= bins as f64 {
                continue;
            }
            let i = ((y * width + x as u32) * 3) as usize;
            // 무채색 패턴이므로 녹색 채널을 대표로 쓴다. 세 채널을 평균하면 위색이
            // 섞여 해상력이 실제보다 높게 나올 수 있다.
            sums[bin as usize] += f64::from(rgb[i + 1]);
            counts[bin as usize] += 1;
            samples += 1;
        }
    }

    // 빈 칸이 있으면 미분이 튄다. 모든 칸이 채워졌는지 확인한다.
    let esf: Vec<f64> = sums
        .iter()
        .zip(&counts)
        .map(|(s, c)| if *c > 0 { s / *c as f64 } else { f64::NAN })
        .collect();
    if esf.iter().any(|v| v.is_nan()) || samples < bins * 2 {
        return None;
    }

    // ── 2) 미분해 LSF를 얻는다 ────────────────────────────────────────
    let mut lsf: Vec<f64> = esf.windows(2).map(|w| w[1] - w[0]).collect();
    // 경계 방향에 따라 부호가 뒤집힐 수 있다. 면적이 양수가 되게 맞춘다.
    if lsf.iter().sum::<f64>() < 0.0 {
        for v in &mut lsf {
            *v = -*v;
        }
    }

    // ── 3) DFT로 MTF를 구한다 ─────────────────────────────────────────
    //
    // 표본 간격이 1/SUBPIXEL_BINS 픽셀이므로, 주파수 인덱스 k는
    // k * SUBPIXEL_BINS / n [cycles/pixel]에 대응한다.
    let n = lsf.len();
    let dc: f64 = lsf.iter().sum();
    if dc.abs() < 1e-9 {
        return None;
    }

    let mut mtf = Vec::with_capacity(n / 2);
    for k in 0..n / 2 {
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        for (i, v) in lsf.iter().enumerate() {
            let angle = -2.0 * std::f64::consts::PI * (k as f64) * (i as f64) / (n as f64);
            re += v * angle.cos();
            im += v * angle.sin();
        }
        let frequency = (k as f64) * (SUBPIXEL_BINS as f64) / (n as f64);
        mtf.push((frequency, (re * re + im * im).sqrt() / dc.abs()));
    }

    Some(MtfResult {
        mtf50: crossing(&mtf, 0.5),
        mtf10: crossing(&mtf, 0.1),
        edge_width: edge_width_from_esf(&esf),
        samples,
    })
}

/// MTF 곡선이 주어진 값으로 떨어지는 주파수를 선형 보간으로 찾는다.
///
/// 끝까지 그 값 아래로 내려가지 않으면 마지막 주파수를 돌려준다 — 측정 범위 안에서는
/// 한계에 도달하지 않았다는 뜻이다.
fn crossing(mtf: &[(f64, f64)], level: f64) -> f64 {
    for pair in mtf.windows(2) {
        let (f0, m0) = pair[0];
        let (f1, m1) = pair[1];
        if m0 >= level && m1 < level {
            let t = (m0 - level) / (m0 - m1);
            return f0 + (f1 - f0) * t;
        }
    }
    mtf.last().map(|(f, _)| *f).unwrap_or(0.0)
}

/// ESF가 10%에서 90%로 올라가는 데 걸리는 픽셀 수.
///
/// MTF보다 직관적인 지표다 — "경계가 몇 픽셀에 걸쳐 번지는가"를 바로 말해 준다.
fn edge_width_from_esf(esf: &[f64]) -> f64 {
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    for v in esf {
        low = low.min(*v);
        high = high.max(*v);
    }
    let span = high - low;
    if span <= 1e-9 {
        return 0.0;
    }
    // 단조 방향을 판별한다. 경계가 어두운→밝은지 그 반대인지 모른다.
    let ascending = esf[esf.len() - 1] > esf[0];
    let level = |ratio: f64| -> f64 {
        if ascending {
            low + span * ratio
        } else {
            high - span * ratio
        }
    };
    let find = |target: f64| -> Option<f64> {
        for (i, pair) in esf.windows(2).enumerate() {
            let crossed = if ascending {
                pair[0] < target && pair[1] >= target
            } else {
                pair[0] > target && pair[1] <= target
            };
            if crossed {
                let t = (target - pair[0]) / (pair[1] - pair[0]);
                return Some((i as f64 + t) / SUBPIXEL_BINS as f64);
            }
        }
        None
    };
    match (find(level(0.1)), find(level(0.9))) {
        (Some(a), Some(b)) => (b - a).abs(),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 픽셀 안을 나눠 적분할 표본 수.
    ///
    /// 실제 센서는 픽셀 **면적 전체**의 빛을 모은다. 픽셀 중심의 값만 취하면
    /// 비현실적으로 완벽한 경계가 만들어져 MTF가 측정 범위 끝까지 1에 가깝게 남고,
    /// 그러면 대조할 기준값이 생기지 않는다.
    const APERTURE_SAMPLES: usize = 16;

    /// 지정한 흐림 정도로 기울어진 경계 이미지를 만든다.
    ///
    /// 픽셀 개구를 적분한다 — `blur = 0`이면 **개구만 있는 이상적 경우**이고 MTF는
    /// sinc 함수가 된다(50% 지점 약 0.603 cycles/pixel).
    fn slanted_edge_image(width: u32, height: u32, blur: f64) -> Vec<u8> {
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height {
            let edge = f64::from(width) * 0.5 + f64::from(y) / 8.0;
            for x in 0..width {
                let mut acc = 0.0f64;
                for k in 0..APERTURE_SAMPLES {
                    // 픽셀 [x-0.5, x+0.5] 안을 균등하게 나눠 표본한다.
                    let offset = (k as f64 + 0.5) / APERTURE_SAMPLES as f64 - 0.5;
                    let d = f64::from(x) + offset - edge;
                    acc += if blur <= 1e-9 {
                        if d >= 0.0 { 1.0 } else { 0.0 }
                    } else {
                        1.0 / (1.0 + (-d / blur).exp())
                    };
                }
                let t = acc / APERTURE_SAMPLES as f64;
                let v = (t * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb.extend_from_slice(&[v, v, v]);
            }
        }
        rgb
    }

    fn measure(width: u32, height: u32, blur: f64) -> MtfResult {
        let img = slanted_edge_image(width, height, blur);
        measure_slanted_edge(&img, width, height, |y| {
            f64::from(width) * 0.5 + f64::from(y) / 8.0
        })
        .expect("측정")
    }

    /// 픽셀 개구만 있는 이상적 경계는 **이론값 0.603**에 가까워야 한다.
    ///
    /// 폭 1의 사각 개구의 MTF는 sinc 함수이고 그 50% 지점이 약 0.603 cycles/pixel이다.
    /// 이것이 구현의 **절대 기준**이다 — 단조성 같은 상대 성질만 보면 상수 배 틀린
    /// 계산도 통과하기 때문이다.
    #[test]
    fn aperture_limited_edge_matches_sinc_theory() {
        let r = measure(128, 128, 0.0);
        assert!(
            (r.mtf50 - 0.603).abs() < 0.06,
            "개구 한계 MTF50이 이론값(0.603)과 다르다: {} ({r:?})",
            r.mtf50
        );
        assert!(
            r.edge_width < 1.2,
            "개구만 있는 경계의 폭은 1픽셀 근처여야 한다: {}",
            r.edge_width
        );
    }

    /// 흐릴수록 MTF50이 낮아져야 한다.
    ///
    /// 이 단조 관계가 지표의 존재 이유다. 깨지면 해상력 비교에 쓸 수 없다.
    #[test]
    fn blur_lowers_mtf50_monotonically() {
        let mut previous = f64::MAX;
        for blur in [0.0f64, 0.5, 1.0, 2.0, 4.0] {
            let r = measure(128, 128, blur);
            assert!(
                r.mtf50 < previous,
                "흐림 {blur}에서 MTF50이 낮아지지 않았다: {} (이전 {previous})",
                r.mtf50
            );
            previous = r.mtf50;
        }
    }

    /// 흐릴수록 경계 폭이 넓어져야 한다.
    #[test]
    fn blur_widens_edge_monotonically() {
        let mut previous = f64::MIN;
        for blur in [0.0f64, 0.5, 1.0, 2.0, 4.0] {
            let r = measure(128, 128, blur);
            assert!(
                r.edge_width > previous,
                "흐림 {blur}에서 경계 폭이 넓어지지 않았다: {} (이전 {previous})",
                r.edge_width
            );
            previous = r.edge_width;
        }
    }

    /// MTF10은 MTF50보다 높은 주파수여야 한다 — 정의상 그렇다.
    #[test]
    fn mtf10_is_above_mtf50() {
        let r = measure(128, 128, 1.0);
        assert!(
            r.mtf10 >= r.mtf50,
            "MTF10({})이 MTF50({})보다 낮다",
            r.mtf10,
            r.mtf50
        );
    }

    /// 평탄한 이미지에서는 측정할 수 없다고 말해야 한다.
    ///
    /// 경계가 없으면 LSF의 면적이 0이므로 정규화할 수 없다. 0을 돌려주면 "완전히
    /// 흐리다"로 오해된다.
    #[test]
    fn flat_image_cannot_be_measured() {
        let flat = vec![128u8; (64 * 64 * 3) as usize];
        assert!(measure_slanted_edge(&flat, 64, 64, |_| 32.0).is_none());
    }

    /// 표본이 부족하면 측정하지 않아야 한다.
    #[test]
    fn too_few_rows_are_rejected() {
        let img = slanted_edge_image(64, 2, 1.0);
        assert!(
            measure_slanted_edge(&img, 64, 2, |y| 32.0 + f64::from(y) / 8.0).is_none(),
            "2행으로는 서브픽셀 단면을 채울 수 없다"
        );
    }
}
