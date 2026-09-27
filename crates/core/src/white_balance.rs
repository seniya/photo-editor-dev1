//! 켈빈·색조 표시, WB 사전 설정, 스포이트·자동 WB(roadmap_131 B3).
//!
//! 편집 명세의 WB는 촬영 WB에 곱하는 상대 승수(`warmth`, `tint`, 각 −1~1, 2의 거듭제곱)다.
//! 이 모듈은 그 값을 **광원 색도**로 바꿔 Lightroom처럼 켈빈(K)과 색조로 보여 주고, 반대로
//! 켈빈·색조나 "이 점을 회색으로"라는 요청을 상대 승수로 되돌린다. 저장 형식은 바뀌지 않는다.
//!
//! 광원 추정: 중성 물체의 카메라 응답 `c ∝ 1/m`(m은 적용 WB)에 주광 기준 승수를 곱하고
//! 카메라→sRGB 행렬로 옮기면 광원의 선형 sRGB가 된다(행렬은 주광 기준 승수를 곱한 데이터를
//! 전제로 만들어져 있다). 그 색도에서 흑체 궤적(Krystek 근사)의 가장 가까운 온도가 켈빈이고,
//! 궤적으로부터의 거리(Duv)가 색조다. 주광 기준 승수가 없는 파일은 켈빈을 제공하지 않는다.
use crate::raw_frame::ColorCalibration;

/// 표시·입력 켈빈 범위(Lightroom과 같다).
pub const KELVIN_MIN: f32 = 2000.0;
/// 표시·입력 켈빈 상한.
pub const KELVIN_MAX: f32 = 50000.0;
/// 색조 표시 범위(±150, 양수가 자홍).
pub const TINT_LIMIT: f32 = 150.0;
/// Duv 1이 색조 몇 단위인가. Lightroom 색조 ±150이 대략 Duv ±0.05에 해당한다.
const TINT_PER_DUV: f32 = 3000.0;

/// Lightroom WB 사전 설정. `None` 켈빈은 촬영 설정 또는 자동이다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preset {
    /// 표시 이름.
    pub label: &'static str,
    /// 켈빈과 색조. 촬영 설정·자동은 `None`.
    pub target: Option<(f32, f32)>,
}

/// 촬영 설정·자동·주광·흐림·그늘·텅스텐·형광등·플래시.
pub const PRESETS: [Preset; 8] = [
    Preset {
        label: "촬영 설정",
        target: None,
    },
    Preset {
        label: "자동",
        target: None,
    },
    Preset {
        label: "주광",
        target: Some((5500.0, 10.0)),
    },
    Preset {
        label: "흐림",
        target: Some((6500.0, 10.0)),
    },
    Preset {
        label: "그늘",
        target: Some((7500.0, 10.0)),
    },
    Preset {
        label: "텅스텐",
        target: Some((2850.0, 0.0)),
    },
    Preset {
        label: "형광등",
        target: Some((3800.0, 21.0)),
    },
    Preset {
        label: "플래시",
        target: Some((5500.0, 0.0)),
    },
];

const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.4124564, 0.3575761, 0.1804375],
    [0.2126729, 0.7151522, 0.0721750],
    [0.0193339, 0.1191920, 0.9503041],
];

/// 녹색을 1로 둔 [R, B] 비율. 녹색이 0 이하이거나 값이 비정상이면 `None`.
fn ratios(m: [f32; 4]) -> Option<[f64; 2]> {
    let g = f64::from(m[1]);
    let r = f64::from(m[0]) / g;
    let b = f64::from(m[2]) / g;
    (g > 0.0 && r.is_finite() && b.is_finite() && r > 0.0 && b > 0.0).then_some([r, b])
}

/// 3×3 행렬.
type Mat3 = [[f64; 3]; 3];

/// 카메라→sRGB 행렬(3×3)과 그 역행렬.
fn matrix(color: &ColorCalibration) -> Option<(Mat3, Mat3)> {
    let m = color.rgb_from_camera;
    let a: [[f64; 3]; 3] =
        std::array::from_fn(|r| std::array::from_fn(|c| f64::from(m[r * 4 + c])));
    let inv = invert(a)?;
    Some((a, inv))
}

/// 3×3 역행렬. 특이하면 `None`.
fn invert(a: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let c =
        |r0: usize, c0: usize, r1: usize, c1: usize| a[r0][c0] * a[r1][c1] - a[r0][c1] * a[r1][c0];
    Some([
        [
            c(1, 1, 2, 2) / det,
            -c(0, 1, 2, 2) / det,
            c(0, 1, 1, 2) / det,
        ],
        [
            -c(1, 0, 2, 2) / det,
            c(0, 0, 2, 2) / det,
            -c(0, 0, 1, 2) / det,
        ],
        [
            c(1, 0, 2, 1) / det,
            -c(0, 0, 2, 1) / det,
            c(0, 0, 1, 1) / det,
        ],
    ])
}

/// 행렬 × 벡터.
fn apply(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

/// Krystek(1985) 흑체 궤적 CIE 1960 (u, v).
fn planck_uv(kelvin: f64) -> [f64; 2] {
    let t = kelvin;
    let u = (0.860117757 + 1.54118254e-4 * t + 1.28641212e-7 * t * t)
        / (1.0 + 8.42420235e-4 * t + 7.08145163e-7 * t * t);
    let v = (0.317398726 + 4.22806245e-5 * t + 4.20481691e-8 * t * t)
        / (1.0 - 2.89741816e-5 * t + 1.61456053e-7 * t * t);
    [u, v]
}

/// 궤적의 단위 법선(녹색 쪽, v가 커지는 방향).
fn planck_normal(kelvin: f64) -> [f64; 2] {
    let a = planck_uv(kelvin * 0.999);
    let b = planck_uv(kelvin * 1.001);
    let (du, dv) = (b[0] - a[0], b[1] - a[1]);
    let len = (du * du + dv * dv).sqrt().max(1e-12);
    let n = [-dv / len, du / len];
    if n[1] >= 0.0 { n } else { [-n[0], -n[1]] }
}

/// 원본 센서 기준의 촬영 WB(녹색 1). 디코더가 WB를 이미 적용한 픽셀이면 촬영 계수를 쓴다.
fn shot(color: &ColorCalibration) -> Option<[f64; 2]> {
    if color.white_balance_applied {
        ratios(color.camera_multipliers)
    } else {
        ratios(color.effective_multipliers())
    }
}

/// 켈빈을 믿을 수 있는 캘리브레이션인가. 주광 기준 승수와 실제 색 행렬이 모두 있어야 한다.
///
/// LibRaw에 색 자료가 없는 기종은 행렬이 항등이고 기준 승수가 모두 1이다. 그 값으로 켈빈을
/// 계산하면 그럴듯한 틀린 숫자가 나오므로 켈빈을 제공하지 않는다.
fn calibrated(color: &ColorCalibration) -> bool {
    let m = color.rgb_from_camera;
    let identity = m == [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let flat = color.reference_multipliers[..3]
        .iter()
        .all(|v| *v == color.reference_multipliers[1]);
    color.has_usable_reference() && !identity && !flat
}

/// 원본 센서 기준 적용 WB(촬영 WB × 상대 조정, 녹색 1)를 만든다.
fn applied(color: &ColorCalibration, adjust: [f32; 2]) -> Option<[f64; 2]> {
    let [r, b] = shot(color)?;
    let [w, t] = adjust.map(f64::from);
    Some([r * (w + t).exp2(), b * (t - w).exp2()])
}

/// 적용 WB가 중성으로 만드는 광원의 CIE 1960 (u, v).
fn illuminant_uv(color: &ColorCalibration, applied: [f64; 2]) -> Option<[f64; 2]> {
    if !calibrated(color) {
        return None;
    }
    let [rr, rb] = ratios(color.reference_multipliers)?;
    let (m, _) = matrix(color)?;
    let camera = [rr / applied[0], 1.0, rb / applied[1]];
    let srgb = apply(&m, camera);
    let xyz = apply(&SRGB_TO_XYZ, srgb);
    let denom = xyz[0] + 15.0 * xyz[1] + 3.0 * xyz[2];
    (xyz.iter().all(|v| v.is_finite()) && xyz[1] > 0.0 && denom > 0.0)
        .then(|| [4.0 * xyz[0] / denom, 6.0 * xyz[1] / denom])
}

/// 상대 조정의 켈빈·색조(Lightroom 표시). 기준 승수나 행렬이 없으면 `None`.
pub fn kelvin_tint(color: &ColorCalibration, adjust: [f32; 2]) -> Option<(f32, f32)> {
    let uv = illuminant_uv(color, applied(color, adjust)?)?;
    // 미레드 공간에서 가장 가까운 궤적 온도를 찾고 황금 분할로 다듬는다.
    let distance = |k: f64| {
        let p = planck_uv(k);
        (p[0] - uv[0]).powi(2) + (p[1] - uv[1]).powi(2)
    };
    let mut best = f64::from(KELVIN_MIN);
    for step in 0..=240 {
        let mired = 1e6 / f64::from(KELVIN_MIN)
            - (1e6 / f64::from(KELVIN_MIN) - 1e6 / f64::from(KELVIN_MAX)) * f64::from(step) / 240.0;
        let k = 1e6 / mired;
        if distance(k) < distance(best) {
            best = k;
        }
    }
    let (mut lo, mut hi) = ((best * 0.97).max(1000.0), best * 1.03);
    for _ in 0..60 {
        let a = lo + (hi - lo) * 0.382;
        let b = lo + (hi - lo) * 0.618;
        if distance(a) < distance(b) {
            hi = b;
        } else {
            lo = a;
        }
    }
    let kelvin = (lo + hi) / 2.0;
    let p = planck_uv(kelvin);
    let n = planck_normal(kelvin);
    let duv = (uv[0] - p[0]) * n[0] + (uv[1] - p[1]) * n[1];
    let tint = (-duv * f64::from(TINT_PER_DUV)) as f32;
    Some((
        (kelvin as f32).clamp(KELVIN_MIN, KELVIN_MAX),
        tint.clamp(-TINT_LIMIT, TINT_LIMIT),
    ))
}

/// 적용 WB를 `base`(녹색 1) 대비 상대 조정으로 되돌린다(범위 제한 없음).
fn relative(base: [f64; 2], target: [f64; 2]) -> Option<[f32; 2]> {
    let [r, b] = base;
    let (lr, lb) = ((target[0] / r).log2(), (target[1] / b).log2());
    let adjust = [((lr - lb) / 2.0) as f32, ((lr + lb) / 2.0) as f32];
    adjust.iter().all(|v| v.is_finite()).then_some(adjust)
}

/// 켈빈·색조를 만드는 상대 조정. 저장 범위(−1~1)를 넘으면 호출자가 자른다.
pub fn adjust_for(color: &ColorCalibration, kelvin: f32, tint: f32) -> Option<[f32; 2]> {
    if !calibrated(color) {
        return None;
    }
    let k = f64::from(kelvin.clamp(KELVIN_MIN, KELVIN_MAX));
    let p = planck_uv(k);
    let n = planck_normal(k);
    let duv = -f64::from(tint.clamp(-TINT_LIMIT, TINT_LIMIT)) / f64::from(TINT_PER_DUV);
    let (u, v) = (p[0] + n[0] * duv, p[1] + n[1] * duv);
    let d = 2.0 * u - 8.0 * v + 4.0;
    let (x, y) = (3.0 * u / d, 2.0 * v / d);
    if y.is_nan() || y <= 0.0 {
        return None;
    }
    let xyz = [x / y, 1.0, (1.0 - x - y) / y];
    let to_srgb = invert(SRGB_TO_XYZ)?;
    let srgb = apply(&to_srgb, xyz);
    let (_, inv) = matrix(color)?;
    let camera = apply(&inv, srgb);
    let [rr, rb] = ratios(color.reference_multipliers)?;
    // camera = ref ⊙ (1/applied) 이므로 applied = ref / camera(녹색 기준).
    let g = camera[1];
    if !(g > 0.0 && camera[0] > 0.0 && camera[2] > 0.0) {
        return None;
    }
    relative(shot(color)?, [rr / (camera[0] / g), rb / (camera[2] / g)])
}

/// 카메라 RGB `sample`(블랙 차감·정규화)이 회색이 되는 상대 조정(스포이트·자동 WB).
pub fn adjust_for_neutral(color: &ColorCalibration, sample: [f32; 3]) -> Option<[f32; 2]> {
    let (_, inv) = matrix(color)?;
    // 행렬 출력이 회색이 되려면 WB 적용 카메라 값이 M⁻¹·(1,1,1) 방향이어야 한다.
    let n = apply(&inv, [1.0, 1.0, 1.0]);
    let c = sample.map(f64::from);
    if !(c.iter().all(|v| *v > 1e-6) && n.iter().all(|v| *v > 0.0)) {
        return None;
    }
    let m = [n[0] / c[0], n[1] / c[1], n[2] / c[2]];
    // 표본은 셰이더가 읽는 데이터 공간이므로 그 데이터에 실제로 곱하는 WB가 기준이다.
    relative(
        ratios(color.effective_multipliers())?,
        [m[0] / m[1], m[2] / m[1]],
    )
}

/// 회색 세계 가정의 평균 카메라 RGB(자동 WB). 너무 어둡거나 잘린 칸은 뺀다.
pub fn gray_world(layer: &crate::guide::Layer) -> Option<[f32; 3]> {
    let mut sum = [0f64; 3];
    let mut n = 0.0;
    for c in &layer.cells {
        let max = c[0].max(c[1]).max(c[2]);
        if max > 0.02 && max < 0.95 {
            for k in 0..3 {
                sum[k] += f64::from(c[k]);
            }
            n += 1.0;
        }
    }
    (n > 0.0).then(|| sum.map(|v| (v / n) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 주광 기준 승수(2, 1, 1.5)와 행 합이 1인 가상 카메라 행렬.
    fn camera() -> ColorCalibration {
        ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [2.0, 1.0, 1.5, 1.0],
            reference_multipliers: [2.0, 1.0, 1.5, 1.0],
            rgb_from_camera: [
                1.6, -0.5, -0.1, 0.0, //
                -0.2, 1.4, -0.2, 0.0, //
                0.0, -0.4, 1.4, 0.0,
            ],
        }
    }

    /// 촬영 WB가 주광 기준이면 켈빈은 D65 근처이고, 켈빈·색조 왕복은 원래 값으로 돌아온다.
    #[test]
    fn kelvin_roundtrip_and_daylight_reference() {
        let color = camera();
        let (k, tint) = kelvin_tint(&color, [0.0, 0.0]).unwrap();
        assert!((6200.0..6800.0).contains(&k), "D65 근처: {k}");
        assert!(tint.abs() < 10.0, "색조: {tint}");
        for (kelvin, tint) in [
            (2850.0, 0.0),
            (5500.0, 10.0),
            (7500.0, -20.0),
            (3800.0, 21.0),
        ] {
            let adjust = adjust_for(&color, kelvin, tint).unwrap();
            let (k, t) = kelvin_tint(&color, adjust).unwrap();
            assert!((k - kelvin).abs() / kelvin < 0.01, "{kelvin} → {k}");
            assert!((t - tint).abs() < 1.0, "{tint} → {t}");
        }
        let warm = adjust_for(&color, 3000.0, 0.0).unwrap();
        let cool = adjust_for(&color, 9000.0, 0.0).unwrap();
        assert!(
            warm[0] < 0.0 && cool[0] > 0.0,
            "낮은 K 광원은 차갑게 보정: {warm:?} {cool:?}"
        );
    }

    /// 스포이트는 고른 카메라 값이 행렬을 거쳐 회색이 되는 조정을 만든다.
    #[test]
    fn neutral_pick_makes_sample_grey() {
        let color = camera();
        let sample = [0.2, 0.35, 0.25];
        let [w, t] = adjust_for_neutral(&color, sample).unwrap();
        let base = color.effective_multipliers();
        let gains = [base[0] * (w + t).exp2(), base[1], base[2] * (t - w).exp2()];
        let balanced = [
            sample[0] * gains[0],
            sample[1] * gains[1],
            sample[2] * gains[2],
        ];
        let m = color.rgb_from_camera;
        let out: Vec<f32> = (0..3)
            .map(|r| {
                m[r * 4] * balanced[0] + m[r * 4 + 1] * balanced[1] + m[r * 4 + 2] * balanced[2]
            })
            .collect();
        assert!(
            (out[0] - out[1]).abs() < 1e-3 && (out[1] - out[2]).abs() < 1e-3,
            "{out:?}"
        );
        assert!(adjust_for_neutral(&color, [0.0, 0.2, 0.2]).is_none());
    }

    /// 주광 기준 승수나 색 행렬이 없으면 켈빈을 만들지 않는다(추측하지 않는다).
    #[test]
    fn missing_reference_has_no_kelvin() {
        let mut color = camera();
        color.reference_multipliers = [0.0; 4];
        assert!(kelvin_tint(&color, [0.0, 0.0]).is_none());
        assert!(adjust_for(&color, 5000.0, 0.0).is_none());
        let mut uncalibrated = camera();
        uncalibrated.reference_multipliers = [1.0, 1.0, 1.0, 0.0];
        uncalibrated.rgb_from_camera = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        assert!(
            kelvin_tint(&uncalibrated, [0.0, 0.0]).is_none(),
            "LibRaw 색 자료 없음"
        );
    }

    /// 디코더가 WB를 이미 적용했으면 촬영 계수로 켈빈을 계산해 같은 촬영의 두 표현이 같은 켈빈을 낸다.
    #[test]
    fn pre_applied_white_balance_uses_camera_multipliers() {
        let raw = camera();
        let mut applied = camera();
        applied.white_balance_applied = true;
        applied.camera_multipliers = raw.camera_multipliers;
        let a = kelvin_tint(&raw, [0.2, 0.1]).unwrap();
        let b = kelvin_tint(&applied, [0.2, 0.1]).unwrap();
        assert!(
            (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 0.1,
            "{a:?} {b:?}"
        );
    }
}
