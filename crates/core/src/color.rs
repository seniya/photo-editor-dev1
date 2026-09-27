//! 색 측정 — sRGB 픽셀을 CIELAB으로 옮기고 색차를 계산한다.
//!
//! ## 왜 이것이 필요한가
//!
//! `project.md`가 내세우는 핵심 주장이 색 정확도이고, Phase 1의 관문(E2)이 그
//! 측정이다(roadmap_02 §2, `git show dd864b4:docs/roadmaps/roadmap_02.md`). 그런데 RGB 값의 차이는
//! 사람이 느끼는 색 차이와 비례하지 않는다. 어두운 영역에서 RGB 10의 차이는 눈에
//! 띄지만 밝은 영역에서는 거의 보이지 않는다.
//!
//! CIELAB은 **지각적으로 균등하도록 설계된** 좌표계다. 그래서 "얼마나 틀렸는가"를
//! 하나의 숫자로 말할 수 있다. 이 모듈은 그 변환과 색차 계산만 담당한다.
//!
//! ## 백색점
//!
//! 우리 파이프라인의 출력은 sRGB이고 sRGB의 백색점은 **D65**다. 따라서 여기서
//! 계산하는 Lab도 D65 기준이다. 차트 제조사가 D50 기준값을 주는 경우가 있으므로,
//! 기준값을 비교할 때는 **어느 백색점인지 반드시 확인해야 한다.** 백색점이 다른 값을
//! 그대로 비교하면 색차가 실제보다 크게 나온다. 색순응 변환은 아직 구현하지 않았고,
//! 기준값이 확보되는 시점에 필요 여부를 판단한다([OWNER-ACTIONS #9](../../../docs/OWNER-ACTIONS.md)).

/// sRGB(D65) 백색점의 XYZ 좌표.
///
/// 아래 [`SRGB_TO_XYZ`] 행렬의 각 행 합과 일치해야 한다 — 백색(1,1,1)이 백색점으로
/// 가야 하기 때문이다. 이 일치는 테스트로 고정되어 있으며, 두 상수를 함께 바꾸지
/// 않으면 테스트가 깨진다.
pub const D65_WHITE: [f64; 3] = [0.950_47, 1.0, 1.088_83];

/// 선형 sRGB → CIEXYZ 변환 행렬 (D65).
///
/// 행 우선이며 각 행의 합이 [`D65_WHITE`]의 해당 성분이다.
const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.412_456_4, 0.357_576_1, 0.180_437_5],
    [0.212_672_9, 0.715_152_2, 0.072_175_0],
    [0.019_333_9, 0.119_192_0, 0.950_304_1],
];

/// CIELAB 좌표.
///
/// `l`은 명도(0~100), `a`는 초록–빨강 축, `b`는 파랑–노랑 축이다. 중성색은 정의상
/// `a = b = 0`이며, 이것이 **외부 기준값 없이도 판정할 수 있는 근거**가 된다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lab {
    /// 명도 L* (0 = 검정, 100 = 기준 백색).
    pub l: f64,
    /// a* — 음수는 초록, 양수는 빨강.
    pub a: f64,
    /// b* — 음수는 파랑, 양수는 노랑.
    pub b: f64,
}

impl Lab {
    /// 채도 C*ab = √(a\*² + b\*²).
    ///
    /// **중성 패치의 색 오차를 재는 지표다.** 중성색의 정답이 `a = b = 0`이므로, 이
    /// 값 자체가 곧 오차이며 기준값이 필요하지 않다. 그래서 차트 제조사의 기준값을
    /// 확보하지 못한 상태에서도 색 경로의 정확성을 판정할 수 있다.
    pub fn chroma(&self) -> f64 {
        (self.a * self.a + self.b * self.b).sqrt()
    }

    /// 색상각 h*ab (도 단위, 0~360).
    ///
    /// 하이라이트 클리핑이 어느 방향으로 색을 틀어 놓는지 보는 데 쓴다. 채도가 아주
    /// 작으면 색상각은 의미가 없으므로 호출 측이 [`Self::chroma`]와 함께 봐야 한다.
    pub fn hue_degrees(&self) -> f64 {
        let deg = self.b.atan2(self.a).to_degrees();
        if deg < 0.0 { deg + 360.0 } else { deg }
    }

    /// CIE76 색차 ΔE*ab — Lab 공간에서의 유클리드 거리.
    ///
    /// CIEDE2000(ΔE00)이 지각 균등성 면에서 더 낫지만, 그 구현의 정확성은 공개된
    /// 시험 데이터로 검증해야 한다. 검증되지 않은 색차 계산은 **틀렸는지 알 수 없는
    /// 숫자**를 만들므로, 우선 정의만으로 검증 가능한 CIE76을 쓴다. ΔE00 도입은
    /// 시험 데이터 확보 후의 과제다.
    pub fn delta_e_ab(&self, other: &Lab) -> f64 {
        let dl = self.l - other.l;
        let da = self.a - other.a;
        let db = self.b - other.b;
        (dl * dl + da * da + db * db).sqrt()
    }
}

/// sRGB 8비트 성분을 선형값(0~1)으로 되돌린다.
///
/// sRGB 전달 함수의 역이며, 단순 감마 2.2가 아니라 규격의 조각별 함수를 쓴다. 어두운
/// 영역에서 차이가 눈에 보이며, 이 프로젝트는 색 정확도를 목표로 삼기 때문이다.
/// 현상 셰이더의 `linear_to_srgb()`와 정확히 역함수 관계여야 한다.
pub fn srgb_to_linear(value: u8) -> f64 {
    let c = f64::from(value) / 255.0;
    if c <= 0.040_449_936 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// 선형 sRGB(0~1)를 CIEXYZ로 변환한다 (D65).
pub fn linear_srgb_to_xyz(rgb: [f64; 3]) -> [f64; 3] {
    let m = &SRGB_TO_XYZ;
    [
        m[0][0] * rgb[0] + m[0][1] * rgb[1] + m[0][2] * rgb[2],
        m[1][0] * rgb[0] + m[1][1] * rgb[1] + m[1][2] * rgb[2],
        m[2][0] * rgb[0] + m[2][1] * rgb[1] + m[2][2] * rgb[2],
    ]
}

/// CIEXYZ를 CIELAB으로 변환한다.
///
/// `white`는 기준 백색점의 XYZ다. sRGB 출력을 다룰 때는 [`D65_WHITE`]를 쓴다.
pub fn xyz_to_lab(xyz: [f64; 3], white: [f64; 3]) -> Lab {
    // CIE 표준의 비선형 압축. 임계값 아래에서 선형 구간을 두는 이유는 원점 근처에서
    // 세제곱근의 미분이 발산하기 때문이다.
    const EPSILON: f64 = 216.0 / 24389.0;
    const KAPPA: f64 = 24389.0 / 27.0;

    let f = |t: f64| -> f64 {
        if t > EPSILON {
            t.cbrt()
        } else {
            (KAPPA * t + 16.0) / 116.0
        }
    };

    let fx = f(xyz[0] / white[0]);
    let fy = f(xyz[1] / white[1]);
    let fz = f(xyz[2] / white[2]);

    Lab {
        l: 116.0 * fy - 16.0,
        a: 500.0 * (fx - fy),
        b: 200.0 * (fy - fz),
    }
}

/// sRGB 8비트 픽셀을 CIELAB(D65)으로 변환한다.
///
/// 측정에서 가장 많이 쓰는 경로이므로 편의 함수로 둔다.
pub fn srgb8_to_lab(rgb: [u8; 3]) -> Lab {
    let linear = [
        srgb_to_linear(rgb[0]),
        srgb_to_linear(rgb[1]),
        srgb_to_linear(rgb[2]),
    ];
    xyz_to_lab(linear_srgb_to_xyz(linear), D65_WHITE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 수치 비교 허용 오차.
    ///
    /// [`SRGB_TO_XYZ`]의 상수가 7자리로 반올림된 값이라 백색이 정확히 L\* = 100으로
    /// 가지 않고 4e-6 정도 어긋난다. 그것은 상수의 정밀도에서 오는 것이며 변환식의
    /// 오류가 아니다.
    ///
    /// 1e-4로 두는 근거는 **지각 임계값이 ΔE ≈ 1**이라는 점이다. 그보다 네 자리 아래의
    /// 차이는 어떤 판정에도 영향을 주지 않는다. 반대로 이보다 크게 어긋나면 상수나
    /// 변환식이 잘못된 것이므로 테스트가 잡아낸다.
    const TOL: f64 = 1e-4;

    /// 변환 행렬의 각 행 합이 백색점과 일치해야 한다.
    ///
    /// 두 상수를 따로 관리하면 어긋날 수 있고, 어긋나면 백색이 중성으로 가지 않는다.
    /// 이 관계가 행렬 값의 **자기 검증**이 된다.
    #[test]
    fn matrix_rows_sum_to_white_point() {
        for (i, row) in SRGB_TO_XYZ.iter().enumerate() {
            let sum: f64 = row.iter().sum();
            assert!(
                (sum - D65_WHITE[i]).abs() < 1e-6,
                "{i}행 합 {sum}이 백색점 {}와 다르다",
                D65_WHITE[i]
            );
        }
    }

    /// sRGB 백색은 L* = 100, a* = b* = 0이어야 한다.
    #[test]
    fn white_is_neutral_at_l100() {
        let lab = srgb8_to_lab([255, 255, 255]);
        assert!(
            (lab.l - 100.0).abs() < TOL,
            "L*가 100이어야 한다: {}",
            lab.l
        );
        assert!(lab.chroma() < TOL, "백색은 무채색이어야 한다: {lab:?}");
    }

    /// sRGB 검정은 L* = 0이어야 한다.
    #[test]
    fn black_is_l0() {
        let lab = srgb8_to_lab([0, 0, 0]);
        assert!(lab.l.abs() < TOL, "L*가 0이어야 한다: {}", lab.l);
        assert!(lab.chroma() < TOL, "검정은 무채색이어야 한다: {lab:?}");
    }

    /// 회색 계열은 밝기와 무관하게 항상 무채색이어야 한다.
    ///
    /// 이것이 중성 축 판정의 근거다. R=G=B인 입력이 `a=b=0`으로 가지 않으면 측정
    /// 자체를 신뢰할 수 없다.
    #[test]
    fn all_grays_are_neutral() {
        for v in [1u8, 18, 64, 128, 200, 254] {
            let lab = srgb8_to_lab([v, v, v]);
            assert!(
                lab.chroma() < TOL,
                "회색 {v}가 무채색이 아니다: {lab:?} (C*ab {})",
                lab.chroma()
            );
        }
    }

    /// L*는 밝기에 대해 단조 증가해야 한다.
    #[test]
    fn lightness_increases_with_value() {
        let mut prev = -1.0;
        for v in [0u8, 32, 64, 96, 128, 160, 192, 224, 255] {
            let l = srgb8_to_lab([v, v, v]).l;
            assert!(l > prev, "L*가 단조 증가해야 한다: {v} → {l} (이전 {prev})");
            prev = l;
        }
    }

    /// 중간 회색의 L*는 약 53.6이다.
    ///
    /// sRGB 128은 선형 약 0.2159이고 그 L*는 53.6 근처다. 구체적 수치를 고정해 두면
    /// 전달 함수나 압축 함수를 잘못 건드렸을 때 드러난다.
    #[test]
    fn mid_gray_lightness_is_known() {
        let l = srgb8_to_lab([128, 128, 128]).l;
        assert!((l - 53.585).abs() < 0.05, "중간 회색 L* = {l}");
    }

    /// 전달 함수와 그 역함수를 왕복하면 원래 값으로 돌아와야 한다.
    ///
    /// 현상 셰이더의 `linear_to_srgb()`와 짝이 맞는지 확인하는 것이며, 어긋나면
    /// 측정값 전체가 치우친다.
    #[test]
    fn transfer_function_round_trips() {
        // 셰이더와 같은 식을 여기서 계산한다.
        let to_srgb = |c: f64| -> f64 {
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        };
        for v in 0u8..=255 {
            let linear = srgb_to_linear(v);
            let back = to_srgb(linear) * 255.0;
            assert!(
                (back - f64::from(v)).abs() < 0.51,
                "{v} → {linear} → {back}로 왕복이 깨졌다"
            );
        }
    }

    /// 같은 색의 색차는 0이고, 색차는 대칭이어야 한다.
    #[test]
    fn delta_e_is_zero_for_identical_and_symmetric() {
        let x = srgb8_to_lab([120, 80, 60]);
        let y = srgb8_to_lab([60, 140, 200]);
        assert!(x.delta_e_ab(&x).abs() < 1e-12);
        assert!((x.delta_e_ab(&y) - y.delta_e_ab(&x)).abs() < 1e-12);
        assert!(x.delta_e_ab(&y) > 1.0, "다른 색은 색차가 있어야 한다");
    }

    /// 색차는 Lab 공간의 유클리드 거리와 같아야 한다 — 정의 그대로다.
    #[test]
    fn delta_e_matches_euclidean_distance() {
        let x = Lab {
            l: 50.0,
            a: 10.0,
            b: -20.0,
        };
        let y = Lab {
            l: 53.0,
            a: 14.0,
            b: -20.0,
        };
        // (3, 4, 0) → 5
        assert!((x.delta_e_ab(&y) - 5.0).abs() < 1e-12);
    }

    /// 색상각이 사분면을 올바르게 구분해야 한다.
    #[test]
    fn hue_covers_full_circle() {
        let red = Lab {
            l: 50.0,
            a: 20.0,
            b: 0.0,
        };
        let yellow = Lab {
            l: 50.0,
            a: 0.0,
            b: 20.0,
        };
        let green = Lab {
            l: 50.0,
            a: -20.0,
            b: 0.0,
        };
        let blue = Lab {
            l: 50.0,
            a: 0.0,
            b: -20.0,
        };
        assert!((red.hue_degrees() - 0.0).abs() < 1e-9);
        assert!((yellow.hue_degrees() - 90.0).abs() < 1e-9);
        assert!((green.hue_degrees() - 180.0).abs() < 1e-9);
        assert!((blue.hue_degrees() - 270.0).abs() < 1e-9);
    }
}
