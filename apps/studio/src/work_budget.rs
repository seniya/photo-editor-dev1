//! 디코딩/현상 임시 작업의 프로세스 공유 예약. RSS/상주 GPU의 절대 상한이 아니다.
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const LIMIT: u64 = 1024 * 1024 * 1024;
/// LibRaw 내부 상한과 반환 센서의 순간 중복을 보수적으로 예약한다.
pub const DECODE_BYTES: u64 = 768 * 1024 * 1024;

#[derive(Default)]
struct State {
    used: u64,
    peak: u64,
    sequence: u64,
    queue: VecDeque<u64>,
    waited_ms: u64,
    canceled: u64,
}

pub struct Budget {
    limit: u64,
    state: Mutex<State>,
    changed: Condvar,
}

pub struct Lease<'a> {
    budget: &'a Budget,
    bytes: u64,
}

/// 반환된 출력 버퍼가 인코더/호출자에게 이동해도 임시 예약의 수명을 유지한다.
pub struct Retained<T> {
    pub value: T,
    pub lease: Option<Lease<'static>>,
}

impl<T> std::ops::Deref for Retained<T> {
    type Target = T;
    /// 읽기는 원래 픽셀 인터페이스를 유지한다.
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> From<T> for Retained<T> {
    /// 이미 제한된 썸네일/테스트 입력은 별도 출력 예약 없이 전달한다.
    fn from(value: T) -> Self {
        Self { value, lease: None }
    }
}

impl Budget {
    /// 테스트와 실제 작업에서 동일한 예약 계약을 만든다.
    fn new(limit: u64) -> Self {
        Self {
            limit,
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        }
    }

    /// FIFO 대기로 기아를 막고, 대기 취소는 티켓을 제거한다. 중첩 예약은 금지한다.
    pub fn acquire(&self, bytes: u64, cancelled: &dyn Fn() -> bool) -> Result<Lease<'_>, String> {
        if bytes > self.limit || bytes == 0 {
            return Err("공유 임시 작업 예산을 넘습니다. 출력 크기를 줄여 주세요.".into());
        }
        let started = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let ticket = state.sequence;
        state.sequence = state.sequence.wrapping_add(1);
        state.queue.push_back(ticket);
        loop {
            if cancelled() {
                state.queue.retain(|t| *t != ticket);
                state.canceled += 1;
                self.changed.notify_all();
                return Err("자원 대기 취소됨".into());
            }
            if state.queue.front() == Some(&ticket) && bytes <= self.limit - state.used {
                state.queue.pop_front();
                state.used += bytes;
                state.peak = state.peak.max(state.used);
                state.waited_ms = state
                    .waited_ms
                    .saturating_add(started.elapsed().as_millis() as u64);
                self.changed.notify_all();
                return Ok(Lease {
                    budget: self,
                    bytes,
                });
            }
            state = self
                .changed
                .wait_timeout(state, Duration::from_millis(20))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// 개인정보 없이 예약량/피크/대기와 관측 범위를 보고한다.
    pub fn report(&self) -> String {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        format!(
            "work_budget used={} peak={} limit={} waiting={} wait_ms={} canceled={}; logical transient reservations, excludes retained sensors/returned pixels/UI GPU/driver/RSS",
            s.used,
            s.peak,
            self.limit,
            s.queue.len(),
            s.waited_ms,
            s.canceled
        )
    }
}

impl Drop for Lease<'_> {
    /// 성공·오류·패닉 모두 예약을 자동 반납한다.
    fn drop(&mut self) {
        let mut s = self.budget.state.lock().unwrap_or_else(|e| e.into_inner());
        s.used -= self.bytes;
        self.budget.changed.notify_all();
    }
}

/// 모든 작업 스레드가 하나의 임시 작업 예산을 공유한다.
pub fn global() -> &'static Budget {
    static BUDGET: OnceLock<Budget> = OnceLock::new();
    BUDGET.get_or_init(|| Budget::new(LIMIT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// 렌더가 반환된 뒤 인코더 실패가 나도 버퍼와 함께 예약을 유지·반납한다.
    #[test]
    fn returned_pixels_keep_lease_through_encoder_failure() {
        let budget = Box::leak(Box::new(Budget::new(8)));
        let pixels = Retained {
            value: crate::library::Pixels {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            },
            lease: Some(budget.acquire(8, &|| false).unwrap()),
        };
        assert_eq!(budget.state.lock().unwrap().used, 8);
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("existing.png");
        std::fs::write(&destination, b"preserve").unwrap();
        assert!(
            crate::export::write(
                &destination,
                pixels,
                &Default::default(),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert_eq!(budget.state.lock().unwrap().used, 0);
        assert_eq!(std::fs::read(destination).unwrap(), b"preserve");
    }

    /// 실패/패닉 해제와 초과 요청이 예산을 누수시키지 않는다.
    #[test]
    fn errors_and_unwind_return_reservations() {
        let budget = Budget::new(8);
        assert!(budget.acquire(9, &|| false).is_err());
        let result = std::panic::catch_unwind(|| {
            let _lease = budget.acquire(8, &|| false).unwrap();
            panic!("fixture");
        });
        assert!(result.is_err());
        assert_eq!(budget.state.lock().unwrap().used, 0);
        let _again = budget.acquire(8, &|| false).unwrap();
    }

    /// 대기 취소 뒤 후속 요청이 진행하고 실제 동시 예약은 상한을 지킨다.
    #[test]
    fn canceled_waiter_does_not_starve_following_jobs() {
        let budget = Budget::new(8);
        let lease = budget.acquire(8, &|| false).unwrap();
        let cancel = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let canceled = scope.spawn(|| {
                budget
                    .acquire(8, &|| cancel.load(Ordering::SeqCst))
                    .map(drop)
            });
            while budget.state.lock().unwrap().queue.is_empty() {
                std::thread::yield_now();
            }
            cancel.store(true, Ordering::SeqCst);
            assert!(canceled.join().unwrap().is_err());
            let next = scope.spawn(|| {
                let _lease = budget.acquire(4, &|| false).unwrap();
            });
            drop(lease);
            next.join().unwrap();
        });
        let state = budget.state.lock().unwrap();
        assert_eq!(state.used, 0);
        assert_eq!(state.peak, 8);
        assert!(state.queue.is_empty());
    }
}
