//! 순위 상관 — 톤 곡선에 흔들리지 않는 디테일 보존 측정.
//!
//! ## 왜 순위 상관인가
//!
//! 하이라이트 복원을 측정하려면 "포화 영역에서 디테일이 살아 있는가"를 물어야 한다.
//! 그런데 **정답 렌더가 무엇인지는 정의되지 않는다.** 화이트 레벨을 넘는 밝기를
//! 0~1로 어떻게 눌러 담을지는 취향의 문제이고, 톤 곡선·색역 압축이 모두 관여한다.
//! 절대값을 비교하면 그 취향 차이가 오차로 잡힌다.
//!
//! **순위 상관은 단조 변환에 불변이다.** 어떤 톤 곡선을 적용해도 밝은 곳이 더 밝게
//! 남기만 하면 순위가 유지되므로 상관이 1이다. 그래서 "이 파이프라인이 어떤 룩을
//! 쓰는가"와 무관하게 **정보가 남아 있는가**만 잰다.
//!
//! 판정은 명확하다.
//!
//! - 1.0에 가까우면 밝기 변화가 순서대로 살아 있다
//! - 0에 가까우면 평탄하게 뭉개졌다 — 복원이 전혀 되지 않았다
//! - 음수면 순서가 뒤집혔다. 복원이 아니라 인공물이다

/// 값의 평균 순위를 계산한다. 같은 값은 순위를 나눠 가진다.
///
/// 동순위 처리가 중요하다. 포화 영역에서는 결과가 완전히 평탄해 **모든 값이 같을 수**
/// 있고, 그때 순위를 임의로 매기면 상관이 우연히 커진다.
fn average_ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| {
        values[a]
            .partial_cmp(&values[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut ranks = vec![0.0; values.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i + 1;
        while j < order.len() && values[order[j]] == values[order[i]] {
            j += 1;
        }
        // i..j가 같은 값이다. 평균 순위를 나눠 준다.
        let mean = (i + j - 1) as f64 / 2.0;
        for &idx in &order[i..j] {
            ranks[idx] = mean;
        }
        i = j;
    }
    ranks
}

/// 두 계열의 순위 상관 (Spearman). 표본이 2개 미만이거나 한쪽이 완전히 평탄하면
/// `None`이다.
///
/// 평탄한 경우를 `None`으로 두는 이유는 **0으로 보고하면 오해를 부르기 때문**이다.
/// 결과가 평탄한 것은 "상관이 0"이 맞지만, 정답이 평탄한 것은 측정 자체가 성립하지
/// 않는 상황이다. 호출 측이 둘을 구분할 수 있어야 한다.
pub fn rank_correlation(a: &[f64], b: &[f64]) -> Option<f64> {
    if a.len() != b.len() || a.len() < 2 {
        return None;
    }
    let ra = average_ranks(a);
    let rb = average_ranks(b);

    let n = a.len() as f64;
    let ma = ra.iter().sum::<f64>() / n;
    let mb = rb.iter().sum::<f64>() / n;

    let mut cov = 0.0;
    let mut va = 0.0;
    let mut vb = 0.0;
    for i in 0..a.len() {
        let da = ra[i] - ma;
        let db = rb[i] - mb;
        cov += da * db;
        va += da * da;
        vb += db * db;
    }
    if va <= 0.0 || vb <= 0.0 {
        // 한쪽이 전부 동순위다 — 완전히 평탄하다.
        return None;
    }
    Some(cov / (va * vb).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 완전히 같은 순서면 상관이 1이어야 한다.
    #[test]
    fn identical_order_gives_one() {
        let a = [1.0, 2.0, 3.0, 4.0];
        let b = [10.0, 20.0, 30.0, 40.0];
        let r = rank_correlation(&a, &b).expect("계산됨");
        assert!((r - 1.0).abs() < 1e-9, "{r}");
    }

    /// 단조 변환을 거쳐도 상관이 1이어야 한다.
    ///
    /// **이것이 이 지표를 고른 이유다.** 톤 곡선(제곱, 로그, 감마)이 어떻게 걸려도
    /// 순서가 유지되면 1이 나온다.
    #[test]
    fn monotone_transform_preserves_correlation() {
        let a = [0.1, 0.5, 1.2, 3.0, 7.5];
        for transform in [
            |v: f64| v * v,
            |v: f64| v.sqrt(),
            |v: f64| (1.0 + v).ln(),
            |v: f64| v / (1.0 + v),
        ] {
            let b: Vec<f64> = a.iter().map(|&v| transform(v)).collect();
            let r = rank_correlation(&a, &b).expect("계산됨");
            assert!((r - 1.0).abs() < 1e-9, "{r}");
        }
    }

    /// 순서가 뒤집히면 −1이어야 한다.
    #[test]
    fn reversed_order_gives_minus_one() {
        let a = [1.0, 2.0, 3.0, 4.0];
        let b = [4.0, 3.0, 2.0, 1.0];
        let r = rank_correlation(&a, &b).expect("계산됨");
        assert!((r + 1.0).abs() < 1e-9, "{r}");
    }

    /// 결과가 완전히 평탄하면 `None`이어야 한다.
    ///
    /// 복원이 전혀 되지 않은 경우가 이것이다. 0으로 보고하면 "상관이 없다"로 읽히지만
    /// 실제로는 "값이 하나뿐"이므로 구분해야 한다.
    #[test]
    fn flat_result_is_none() {
        let a = [1.0, 2.0, 3.0, 4.0];
        let b = [0.5, 0.5, 0.5, 0.5];
        assert_eq!(rank_correlation(&a, &b), None);
    }

    /// 동순위를 평균 순위로 나눠야 한다.
    ///
    /// 임의로 순위를 매기면 부분적으로 평탄한 결과에서 상관이 실제보다 커진다.
    #[test]
    fn ties_share_average_rank() {
        // 값 2가 세 번 나온다 — 순위 1, 2, 3의 평균인 2가 되어야 한다(0부터 세면 1, 2, 3).
        let ranks = average_ranks(&[1.0, 2.0, 2.0, 2.0, 5.0]);
        assert_eq!(ranks[0], 0.0);
        assert_eq!(ranks[1], 2.0);
        assert_eq!(ranks[2], 2.0);
        assert_eq!(ranks[3], 2.0);
        assert_eq!(ranks[4], 4.0);
    }

    /// 절반만 평탄한 결과는 절반만큼의 상관을 내야 한다.
    ///
    /// 동순위 처리가 실제로 값을 낮추는지 확인한다.
    #[test]
    fn partially_flat_result_lowers_correlation() {
        let a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        // 앞 세 값은 순서가 살아 있고 뒤 세 값은 뭉개졌다.
        let b = [1.0, 2.0, 3.0, 9.0, 9.0, 9.0];
        let r = rank_correlation(&a, &b).expect("계산됨");
        assert!(r > 0.5, "부분적으로는 살아 있어야 한다: {r}");
        assert!(r < 1.0, "완전하다고 보고하면 안 된다: {r}");
    }

    /// 표본이 모자라면 `None`이다.
    #[test]
    fn too_few_samples_is_none() {
        assert_eq!(rank_correlation(&[1.0], &[1.0]), None);
        assert_eq!(rank_correlation(&[], &[]), None);
    }
}
