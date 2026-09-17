//! XMP 검토의 행과 보관 원문 논리 예산. 프로세스 전체 RSS 제한은 아니다.
use std::sync::atomic::{AtomicUsize, Ordering};

pub const MAX_REVIEW_ROWS: usize = 10_000;
pub const MAX_REVIEW_BYTES: usize = 32 * 1024 * 1024;
pub const LIMIT_MESSAGE: &str = "XMP 검토 자원 한도(10,000장, 기준 원문/파일 원문 각각 32 MiB)를 넘었습니다. 묶음 크기나 체크 사진 범위를 줄여 다시 검토하세요. 기존 검토는 유지됩니다.";

/// 병렬 파일 조사에서 승인한 원문만 누적하며 실패 시 카운터를 바꾸지 않는다.
pub struct ByteBudget {
    used: AtomicUsize,
    limit: usize,
}
impl ByteBudget {
    /// 호출별 독립 예산을 만들어 이전 검토와 회계를 섞지 않는다.
    pub fn new(limit: usize) -> Self {
        Self {
            used: AtomicUsize::new(0),
            limit,
        }
    }

    /// 덧셈 오버플로와 동시 승인 경합에서도 예산을 초과하지 않는다.
    pub fn reserve(&self, bytes: usize) -> Result<(), String> {
        self.used
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes).filter(|&next| next <= self.limit)
            })
            .map(|_| ())
            .map_err(|_| LIMIT_MESSAGE.into())
    }
}

/// 이미 물질화된 입력에도 같은 행 상한을 적용한다.
pub fn check_rows(count: usize) -> Result<(), String> {
    if count > MAX_REVIEW_ROWS {
        Err(LIMIT_MESSAGE.into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 정확한 경계·거절 뒤 회계·산술 오버플로를 검사한다.
    #[test]
    fn exact_limit_and_overflow_are_safe() {
        let budget = ByteBudget::new(10);
        budget.reserve(9).unwrap();
        assert!(budget.reserve(2).is_err());
        budget.reserve(1).unwrap();
        assert!(budget.reserve(usize::MAX).is_err());
        budget.reserve(0).unwrap();
        assert!(check_rows(MAX_REVIEW_ROWS).is_ok());
        assert!(check_rows(MAX_REVIEW_ROWS + 1).is_err());
    }

    /// 네 작업자의 경합에서도 정확히 한도만 승인한다.
    #[test]
    fn concurrent_reservations_do_not_oversubscribe() {
        let budget = ByteBudget::new(1000);
        let successes = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..1000 {
                        if budget.reserve(1).is_ok() {
                            successes.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        assert_eq!(successes.load(Ordering::Relaxed), 1000);
    }
}
