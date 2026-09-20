//! 111 실험: sRGB와 BT.2020 원색에서 동일 수치 곡선/EV의 차이를 비교한다.
//! 새 작업 공간을 제품에 채택하거나 차트 ΔE 품질을 판정하는 도구가 아니다.
use photo_core::color_edit::{ColorEdit, Curve};
use std::{hint::black_box, time::Instant};

type Matrix = [[f64; 3]; 3];

/// 행 우선 3×3 행렬로 선형 색을 변환한다.
fn transform(m: Matrix, v: [f64; 3]) -> [f64; 3] {
    m.map(|r| r.into_iter().zip(v).map(|(a, b)| a * b).sum())
}

/// 비특이 원색 행렬의 역행렬을 구한다.
fn inverse(m: Matrix) -> Matrix {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    assert!(det.abs() > 1e-12);
    [
        [e * i - f * h, c * h - b * i, b * f - c * e],
        [f * g - d * i, a * i - c * g, c * d - a * f],
        [d * h - e * g, b * g - a * h, a * e - b * d],
    ]
    .map(|r| r.map(|v| v / det))
}

/// 공통 D65와 CIE xy 원색으로 RGB→XYZ를 유도해 반올림된 변환 상수를 피한다.
fn rgb_to_xyz(primaries: [[f64; 2]; 3]) -> Matrix {
    let columns = primaries.map(|[x, y]| [x / y, 1., (1. - x - y) / y]);
    let m = std::array::from_fn(|r| std::array::from_fn(|c| columns[c][r]));
    let white = [0.3127 / 0.3290, 1., (1. - 0.3127 - 0.3290) / 0.3290];
    let scale = transform(inverse(m), white);
    std::array::from_fn(|r| std::array::from_fn(|c| m[r][c] * scale[c]))
}

/// BT.2020의 물리 휘도 가중치로 같은 곡선/영역 EV 연산을 수행한다.
fn candidate(edit: ColorEdit, mut rgb: [f32; 3], weights: [f64; 3]) -> [f32; 3] {
    let curves = edit.curves();
    for (c, value) in rgb.iter_mut().enumerate() {
        *value = curves[c + 1].apply(curves[0].apply(*value));
    }
    let y = rgb
        .into_iter()
        .zip(weights)
        .map(|(v, w)| f64::from(v) * w)
        .sum::<f64>()
        .clamp(0., 1.) as f32;
    let blend = [(1. - y) * (1. - y), 2. * y * (1. - y), y * y];
    let grading = edit.grading();
    for (c, value) in rgb.iter_mut().enumerate() {
        let ev: f32 = (0..3).map(|r| blend[r] * grading[r][c]).sum();
        *value *= ev.exp2();
    }
    rgb
}

/// 색역 밖/HDR를 포함하는 고정 격자에서 차이·유한성·시간을 출력한다.
fn main() {
    // ITU-R BT.2020-2 및 ICC sRGB/BT.2020 등록소의 원색과 D65.
    let srgb = rgb_to_xyz([[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]]);
    let wide = rgb_to_xyz([[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]]);
    let s_inverse = inverse(srgb);
    let w_inverse = inverse(wide);
    let curve = Curve::new(&[[0., 0.], [0.25, 0.15], [0.75, 0.9], [1., 1.]]).unwrap();
    let cases = [
        ("identity", ColorEdit::default()),
        (
            "master",
            ColorEdit::new(
                [curve, Curve::default(), Curve::default(), Curve::default()],
                [[0.; 3]; 3],
            )
            .unwrap(),
        ),
        (
            "red_curve",
            ColorEdit::new(
                [Curve::default(), curve, Curve::default(), Curve::default()],
                [[0.; 3]; 3],
            )
            .unwrap(),
        ),
        (
            "grading",
            ColorEdit::new(
                [Curve::default(); 4],
                [[0.5, 0., -0.5], [0., 0.25, 0.], [-0.5, 0., 0.5]],
            )
            .unwrap(),
        ),
    ];
    println!(
        "case,samples,max_linear_difference,mean_linear_difference,srgb_outside,bt2020_outside,elapsed_ms"
    );
    for (name, edit) in cases {
        let start = Instant::now();
        let mut max = 0_f32;
        let mut sum = 0_f64;
        let mut outside = [0_u32; 2];
        for r in 0..33 {
            for g in 0..33 {
                for b in 0..33 {
                    let input = [r, g, b].map(|v| v as f32 / 32. * 1.75 - 0.25);
                    let baseline = black_box(edit.apply(black_box(input)));
                    let work = transform(w_inverse, transform(srgb, input.map(f64::from)))
                        .map(|v| v as f32);
                    let output = candidate(edit, work, wide[1]);
                    let result = transform(s_inverse, transform(wide, output.map(f64::from)))
                        .map(|v| v as f32);
                    for (i, value) in [baseline, result].into_iter().enumerate() {
                        assert!(value.into_iter().all(f32::is_finite));
                        outside[i] +=
                            u32::from(value.into_iter().any(|v| !(0.0..=1.0).contains(&v)));
                    }
                    for (a, b) in baseline.into_iter().zip(result) {
                        let d = (a - b).abs();
                        max = max.max(d);
                        sum += f64::from(d);
                    }
                }
            }
        }
        if name == "identity" {
            assert!(max < 2e-6, "matrix round-trip: {max}");
        }
        println!(
            "{name},35937,{max:.8},{:.8},{},{},{:.3}",
            sum / (35937. * 3.),
            outside[0],
            outside[1],
            start.elapsed().as_secs_f64() * 1000.
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 독립적인 BT.2020 백색/휘도 참조와 원색 역변환을 검사한다.
    #[test]
    fn primary_matrix_reference() {
        let m = rgb_to_xyz([[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]]);
        for (actual, expected) in m[1]
            .into_iter()
            .zip([0.262700212, 0.677998072, 0.059301716])
        {
            assert!((actual - expected).abs() < 1e-8);
        }
        let white = transform(m, [1.; 3]);
        assert!((white[0] - 0.950455927).abs() < 1e-8);
        assert!((white[2] - 1.089057751).abs() < 1e-8);
        let rgb = [-0.2, 0.5, 2.];
        for (a, b) in transform(inverse(m), transform(m, rgb))
            .into_iter()
            .zip(rgb)
        {
            assert!((a - b).abs() < 1e-12);
        }
    }
}
