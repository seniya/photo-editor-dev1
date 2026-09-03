//! 화질 지표 — 정답과 결과를 대조해 오차를 성격별로 나눈다.
//!
//! 단일 숫자 하나로는 데모자이킹 품질을 말할 수 없다. PSNR이 같아도 오차가 평탄면에
//! 퍼져 있는 것과 경계에 몰려 있는 것은 전혀 다른 문제이며, 고쳐야 할 곳도 다르다.
//! 그래서 **오차를 위치와 성격으로 나눠** 보고한다.

use photo_core::color::srgb8_to_lab;

/// 한 패턴에 대한 측정 결과.
pub struct Report {
    /// 전체 PSNR (dB). 높을수록 정답에 가깝다.
    pub psnr: f64,
    /// 채널 단위 최대 절대 오차 (0~255).
    pub max_error: u8,
    /// 평균 절대 오차 (0~255).
    pub mean_error: f64,
    /// 경계 근처 픽셀의 평균 절대 오차.
    pub edge_error: f64,
    /// 평탄면 픽셀의 평균 절대 오차.
    pub flat_error: f64,
    /// 경계로 분류된 픽셀 비율.
    pub edge_fraction: f64,
    /// 위색 — 정답이 무채색인 패턴에서 결과에 나타난 최대 채도 C*ab.
    ///
    /// `None`이면 정답이 유채색이라 이 지표가 의미가 없는 경우다.
    pub false_color_max: Option<f64>,
    /// 위색 평균 C*ab.
    pub false_color_mean: Option<f64>,
}

/// 두 이미지의 PSNR을 계산한다.
///
/// 완전히 같으면 무한대이므로, 그 경우 관례적으로 큰 값을 돌려주는 대신 `f64::INFINITY`를
/// 그대로 반환한다. 호출 측이 "완전 일치"를 구분해 보고할 수 있게 하는 편이 정직하다.
fn psnr(a: &[u8], b: &[u8]) -> f64 {
    debug_assert_eq!(a.len(), b.len());
    let mut sum = 0.0f64;
    for (x, y) in a.iter().zip(b) {
        let d = f64::from(*x) - f64::from(*y);
        sum += d * d;
    }
    let mse = sum / a.len() as f64;
    if mse == 0.0 {
        return f64::INFINITY;
    }
    10.0 * (255.0 * 255.0 / mse).log10()
}

/// 정답 이미지에서 경계 근처 픽셀을 표시한다.
///
/// 판정 기준은 **정답의 국소 기울기**다. 결과가 아니라 정답을 기준으로 삼는 이유는,
/// 데모자이킹 인공물이 만들어 낸 가짜 경계를 경계로 세지 않기 위해서다 — 그러면
/// 인공물이 스스로를 "경계 오차"로 분류해 평탄면 오차를 깨끗하게 보이게 만든다.
fn mark_edges(truth: &[u8], width: u32, height: u32, threshold: i32) -> Vec<bool> {
    let n = (width * height) as usize;
    let mut edge = vec![false; n];
    let lum = |x: u32, y: u32| -> i32 {
        let i = ((y * width + x) * 3) as usize;
        // 정수 근사 휘도. 경계 판정에는 정밀도가 필요하지 않다.
        (i32::from(truth[i]) * 54 + i32::from(truth[i + 1]) * 183 + i32::from(truth[i + 2]) * 19)
            >> 8
    };

    for y in 0..height {
        for x in 0..width {
            let c = lum(x, y);
            let mut gradient = 0;
            if x > 0 {
                gradient = gradient.max((c - lum(x - 1, y)).abs());
            }
            if x + 1 < width {
                gradient = gradient.max((c - lum(x + 1, y)).abs());
            }
            if y > 0 {
                gradient = gradient.max((c - lum(x, y - 1)).abs());
            }
            if y + 1 < height {
                gradient = gradient.max((c - lum(x, y + 1)).abs());
            }
            if gradient >= threshold {
                edge[(y * width + x) as usize] = true;
            }
        }
    }
    edge
}

/// 정답이 무채색인 패턴에서 결과의 채도를 잰다.
///
/// 정답에 색이 없으므로 **결과에 나타난 채도는 전부 인공물이다.** 외부 기준값이
/// 필요하지 않은 지표이며, 색 측정 하네스의 중성 축 판정과 같은 원리다.
fn false_color(actual: &[u8]) -> (f64, f64) {
    let mut max = 0.0f64;
    let mut sum = 0.0f64;
    let n = actual.len() / 3;
    for i in 0..n {
        let c = srgb8_to_lab([actual[i * 3], actual[i * 3 + 1], actual[i * 3 + 2]]).chroma();
        sum += c;
        if c > max {
            max = c;
        }
    }
    (max, sum / n as f64)
}

/// 정답과 결과를 대조해 지표를 계산한다.
///
/// `edge_threshold`는 경계로 볼 휘도 기울기의 하한이다. 값이 낮으면 잡음까지 경계로
/// 세고, 높으면 완만한 경계를 놓친다.
pub fn compare(
    truth: &[u8],
    actual: &[u8],
    width: u32,
    height: u32,
    neutral: bool,
    edge_threshold: i32,
) -> Report {
    let edges = mark_edges(truth, width, height, edge_threshold);

    let mut max_error = 0u8;
    let mut total = 0.0f64;
    let mut edge_sum = 0.0f64;
    let mut edge_count = 0usize;
    let mut flat_sum = 0.0f64;
    let mut flat_count = 0usize;

    for i in 0..(width * height) as usize {
        // 한 픽셀의 오차는 세 채널 중 최대값으로 본다. 사람이 보는 것은 채널 평균이
        // 아니라 가장 크게 어긋난 성분이다.
        let mut pixel_error = 0u8;
        for c in 0..3 {
            let d = truth[i * 3 + c].abs_diff(actual[i * 3 + c]);
            pixel_error = pixel_error.max(d);
        }
        max_error = max_error.max(pixel_error);
        let e = f64::from(pixel_error);
        total += e;
        if edges[i] {
            edge_sum += e;
            edge_count += 1;
        } else {
            flat_sum += e;
            flat_count += 1;
        }
    }

    let n = (width * height) as f64;
    let (fc_max, fc_mean) = if neutral {
        let (m, a) = false_color(actual);
        (Some(m), Some(a))
    } else {
        (None, None)
    };

    Report {
        psnr: psnr(truth, actual),
        max_error,
        mean_error: total / n,
        edge_error: if edge_count > 0 {
            edge_sum / edge_count as f64
        } else {
            0.0
        },
        flat_error: if flat_count > 0 {
            flat_sum / flat_count as f64
        } else {
            0.0
        },
        edge_fraction: edge_count as f64 / n,
        false_color_max: fc_max,
        false_color_mean: fc_mean,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 같은 이미지의 PSNR은 무한대여야 한다.
    ///
    /// 이 경우를 큰 유한값으로 뭉개면 "완전 일치"와 "거의 일치"를 구분할 수 없다.
    #[test]
    fn identical_images_have_infinite_psnr() {
        let a = vec![10u8, 20, 30, 40, 50, 60];
        assert!(psnr(&a, &a).is_infinite());
    }

    /// 오차가 커지면 PSNR이 낮아져야 한다.
    #[test]
    fn psnr_decreases_with_error() {
        let a = vec![100u8; 300];
        let mut small = a.clone();
        let mut large = a.clone();
        for v in small.iter_mut().take(150) {
            *v = 105;
        }
        for v in large.iter_mut().take(150) {
            *v = 150;
        }
        let ps = psnr(&a, &small);
        let pl = psnr(&a, &large);
        assert!(ps > pl, "작은 오차의 PSNR이 더 높아야 한다: {ps} vs {pl}");
    }

    /// 알려진 오차의 PSNR이 정의와 맞아야 한다.
    ///
    /// 모든 픽셀이 정확히 1씩 틀리면 MSE = 1이고 PSNR = 20·log10(255) ≈ 48.13dB다.
    #[test]
    fn psnr_matches_definition() {
        let a = vec![100u8; 1000];
        let b = vec![101u8; 1000];
        let expected = 20.0 * 255.0f64.log10();
        assert!(
            (psnr(&a, &b) - expected).abs() < 1e-9,
            "{} != {expected}",
            psnr(&a, &b)
        );
    }

    /// 무채색 결과에는 위색이 없어야 한다.
    #[test]
    fn neutral_output_has_no_false_color() {
        let mut img = Vec::new();
        for v in [0u8, 40, 128, 200, 255] {
            img.extend_from_slice(&[v, v, v]);
        }
        let (max, mean) = false_color(&img);
        assert!(max < 1e-3, "무채색인데 채도가 나왔다: {max}");
        assert!(mean < 1e-3);
    }

    /// 색이 낀 픽셀이 위색으로 잡혀야 한다.
    #[test]
    fn colored_output_is_detected_as_false_color() {
        let img = vec![160u8, 120, 160]; // 마젠타 쪽으로 치우친 한 픽셀
        let (max, _) = false_color(&img);
        assert!(max > 5.0, "위색이 잡히지 않았다: {max}");
    }

    /// 경계 판정이 평탄면과 경계를 갈라야 한다.
    #[test]
    fn edges_are_marked_only_at_transitions() {
        // 왼쪽 절반은 어둡고 오른쪽 절반은 밝은 4x1 이미지.
        let (w, h) = (4u32, 1u32);
        let truth: Vec<u8> = [10u8, 10, 10, 10, 10, 10, 200, 200, 200, 200, 200, 200].to_vec();
        let edges = mark_edges(&truth, w, h, 32);
        assert!(!edges[0], "왼쪽 끝은 평탄면이다");
        assert!(edges[1], "경계 왼쪽 픽셀은 경계다");
        assert!(edges[2], "경계 오른쪽 픽셀은 경계다");
        assert!(!edges[3], "오른쪽 끝은 평탄면이다");
    }

    /// 평탄면에서는 경계가 잡히지 않아야 한다.
    #[test]
    fn flat_image_has_no_edges() {
        let truth = vec![128u8; 3 * 16];
        let edges = mark_edges(&truth, 4, 4, 32);
        assert!(edges.iter().all(|e| !e), "평탄면에 경계가 잡혔다");
    }

    /// 경계에 몰린 오차와 평탄면에 퍼진 오차를 구분해야 한다.
    ///
    /// 이 구분이 지표의 존재 이유다. PSNR이 같아도 고쳐야 할 곳이 다르다.
    #[test]
    fn error_is_split_by_location() {
        let (w, h) = (4u32, 1u32);
        let truth: Vec<u8> = [10u8, 10, 10, 10, 10, 10, 200, 200, 200, 200, 200, 200].to_vec();
        // 경계 픽셀(인덱스 1, 2)에만 오차를 준다.
        let mut actual = truth.clone();
        actual[3] = 40;
        actual[6] = 170;
        let r = compare(&truth, &actual, w, h, true, 32);
        assert!(r.edge_error > 0.0, "경계 오차가 잡혀야 한다");
        assert_eq!(r.flat_error, 0.0, "평탄면에는 오차가 없다");
        assert!(
            (r.edge_fraction - 0.5).abs() < 1e-9,
            "4픽셀 중 2개가 경계다"
        );
    }
}
