//! 디코딩/현상 임시 작업의 프로세스 공유 예약. RSS/상주 GPU의 절대 상한이 아니다.
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const LIMIT: u64 = 1024 * 1024 * 1024;
/// LibRaw 내부 상한과 반환 센서의 순간 중복을 보수적으로 예약한다.
pub const DECODE_BYTES: u64 = 768 * 1024 * 1024;
/// 순서를 앞지를 수 있는 작은 요청의 크기 상한(임베디드 JPEG 해독 등).
const SMALL_REQUEST: u64 = 64 * 1024 * 1024;
/// 작은 요청 차선의 동시 합계 상한. 차선이 가득 차도 `LIMIT - SMALL_LANE` 이하 요청은
/// 다른 큰 예약이 반납되면 반드시 들어갈 수 있으므로 굶지 않는다.
const SMALL_LANE: u64 = 128 * 1024 * 1024;

#[derive(Default)]
struct State {
    used: u64,
    peak: u64,
    sequence: u64,
    /// 대기 순서의 (티켓, 요청 바이트).
    queue: VecDeque<(u64, u64)>,
    /// 작은 요청 차선으로 앞질러 들어간 예약의 합계.
    small_used: u64,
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
    /// 작은 요청 차선으로 들어왔는지. 반납 때 차선 합계에서도 뺀다.
    small: bool,
}

/// 반환된 출력 버퍼가 인코더/호출자에게 이동해도 상주 예약의 수명을 유지한다.
pub struct Retained<T> {
    pub value: T,
    pub lease: Option<crate::resident_budget::Lease<'static>>,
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
    ///
    /// 64MiB 이하의 작은 요청은 합계 128MiB 차선 안에서 순서를 앞지를 수 있다. 작은
    /// 임베디드 JPEG 해독이 768MiB 센서 해독 뒤에서 기다리지 않게 하려는 것이다. 맨 앞
    /// 대기 요청이 `LIMIT - SMALL_LANE`보다 크면 차선을 쓰지 않아 그 요청도 굶지 않는다.
    pub fn acquire(&self, bytes: u64, cancelled: &dyn Fn() -> bool) -> Result<Lease<'_>, String> {
        if bytes > self.limit || bytes == 0 {
            return Err("공유 임시 작업 예산을 넘습니다. 출력 크기를 줄여 주세요.".into());
        }
        let started = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let ticket = state.sequence;
        state.sequence = state.sequence.wrapping_add(1);
        state.queue.push_back((ticket, bytes));
        loop {
            if cancelled() {
                state.queue.retain(|(t, _)| *t != ticket);
                state.canceled += 1;
                self.changed.notify_all();
                return Err("자원 대기 취소됨".into());
            }
            let fits = bytes <= self.limit - state.used;
            let first = state.queue.front().map(|(t, _)| *t) == Some(ticket);
            let head_bytes = state.queue.front().map_or(0, |(_, b)| *b);
            let small = !first
                && fits
                && bytes <= SMALL_REQUEST
                && state.small_used + bytes <= SMALL_LANE
                && head_bytes <= self.limit.saturating_sub(SMALL_LANE);
            if (first && fits) || small {
                state.queue.retain(|(t, _)| *t != ticket);
                if small {
                    state.small_used += bytes;
                }
                state.used += bytes;
                state.peak = state.peak.max(state.used);
                state.waited_ms = state
                    .waited_ms
                    .saturating_add(started.elapsed().as_millis() as u64);
                self.changed.notify_all();
                return Ok(Lease {
                    budget: self,
                    bytes,
                    small,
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
        if self.small {
            s.small_used -= self.bytes;
        }
        self.budget.changed.notify_all();
    }
}

/// 모든 작업 스레드가 하나의 임시 작업 예산을 공유한다.
///
/// 검사 빌드는 병렬 검사들이 한 프로세스에서 이 예산을 나눠 써서, 실제 RAW 검사들의
/// 768MiB 디코딩 예약이 줄을 서는 동안 짧은 대기 제한 검사가 실패했다(로드맵117·118).
/// 상주 예산과 같이 검사 빌드에서만 전역 한도를 8배로 둔다. 대기·거절 계약은 지역
/// 예산 검사로 확인한다.
pub fn global() -> &'static Budget {
    static BUDGET: OnceLock<Budget> = OnceLock::new();
    BUDGET.get_or_init(|| Budget::new(if cfg!(test) { LIMIT * 8 } else { LIMIT }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// 렌더가 반환된 뒤 인코더 실패가 나도 버퍼와 함께 예약을 유지·반납한다.
    #[test]
    fn returned_pixels_keep_lease_through_encoder_failure() {
        let budget = Box::leak(Box::new(crate::resident_budget::Budget::new(8)));
        let pixels = Retained {
            value: crate::library::Pixels {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            },
            lease: Some(budget.reserve(8).unwrap()),
        };
        assert_eq!(budget.used(), 8);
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
        assert_eq!(budget.used(), 0);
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

    /// 작은 요청은 막힌 큰 요청을 앞지르되 차선 상한을 지키고, 차선이 차면 순서를 기다린다.
    #[test]
    fn small_requests_use_bounded_lane_ahead_of_blocked_head() {
        const MIB: u64 = 1024 * 1024;
        let budget = Budget::new(LIMIT);
        let decode = budget.acquire(DECODE_BYTES, &|| false).unwrap();
        std::thread::scope(|scope| {
            // 두 번째 센서 해독은 768+768 > 1024라 맨 앞에서 기다린다.
            let head = scope.spawn(|| budget.acquire(DECODE_BYTES, &|| false).map(drop));
            while budget.state.lock().unwrap().queue.is_empty() {
                std::thread::yield_now();
            }
            // 작은 JPEG 해독 두 개는 기다리지 않고 들어간다(합계 128MiB 차선).
            let a = budget.acquire(64 * MIB, &|| false).unwrap();
            let b = budget.acquire(64 * MIB, &|| false).unwrap();
            assert!(a.small && b.small);
            // 차선이 가득 차면 세 번째 작은 요청은 순서를 기다린다.
            let entered = AtomicBool::new(false);
            std::thread::scope(|inner| {
                let c = inner.spawn(|| {
                    let lease = budget.acquire(MIB, &|| false).unwrap();
                    entered.store(true, Ordering::SeqCst);
                    drop(lease);
                });
                std::thread::sleep(Duration::from_millis(60));
                assert!(
                    !entered.load(Ordering::SeqCst),
                    "차선 상한을 넘으면 안 된다"
                );
                drop((a, b));
                c.join().unwrap();
            });
            // 차선이 비고 첫 해독이 반납되면 맨 앞 요청이 들어간다.
            drop(decode);
            head.join().unwrap().unwrap();
        });
        let state = budget.state.lock().unwrap();
        assert_eq!((state.used, state.small_used), (0, 0));
        assert!(state.peak <= LIMIT);
    }

    /// 차선보다 큰 작은-아닌 요청이나, 차선을 허용하면 굶을 수 있는 큰 맨 앞 요청 뒤에서는 앞지르지 않는다.
    #[test]
    fn lane_is_closed_behind_requests_that_could_starve() {
        const MIB: u64 = 1024 * 1024;
        let budget = Budget::new(LIMIT);
        let hold = budget.acquire(MIB, &|| false).unwrap();
        std::thread::scope(|scope| {
            // 전체 예산을 요구하는 맨 앞 요청(예: 큰 TIFF 출력).
            let head = scope.spawn(|| budget.acquire(LIMIT, &|| false).map(drop));
            while budget.state.lock().unwrap().queue.is_empty() {
                std::thread::yield_now();
            }
            let entered = AtomicBool::new(false);
            std::thread::scope(|inner| {
                let small = inner.spawn(|| {
                    let lease = budget.acquire(MIB, &|| false).unwrap();
                    entered.store(true, Ordering::SeqCst);
                    drop(lease);
                });
                std::thread::sleep(Duration::from_millis(60));
                assert!(!entered.load(Ordering::SeqCst));
                drop(hold);
                head.join().unwrap().unwrap();
                small.join().unwrap();
            });
        });
        assert_eq!(budget.state.lock().unwrap().used, 0);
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
