//! 실제 소유 수명의 센서/GPU 논리 예약. 임시 작업 예산과 별개이며 RSS 상한이 아니다.
use photo_core::raw_frame::RawFrame;
use std::sync::{Arc, Mutex, OnceLock, Weak};

const LIMIT: u64 = 1024 * 1024 * 1024;

#[derive(Default)]
struct State {
    used: u64,
    peak: u64,
    rejected: u64,
    sensors: Vec<(Weak<RawFrame>, u64)>,
}

pub struct Budget {
    limit: u64,
    state: Mutex<State>,
}

/// 필드 소유자보다 뒤에 배치해 GPU/픽셀 해제 후 예약을 반납한다.
pub struct Lease<'a> {
    budget: &'a Budget,
    bytes: u64,
}

impl State {
    /// 마지막 Arc가 사라진 센서를 회수한다. Weak는 센서의 수명을 연장하지 않는다.
    fn reap(&mut self) {
        self.sensors.retain(|(sensor, bytes)| {
            if sensor.strong_count() == 0 {
                self.used -= bytes;
                false
            } else {
                true
            }
        });
    }
}

impl Budget {
    /// 독립 테스트와 프로세스 공유 예약에 같은 회계를 사용한다.
    pub(crate) fn new(limit: u64) -> Self {
        Self {
            limit,
            state: Mutex::new(State::default()),
        }
    }

    /// UI/작업자가 기존 자원을 들고 기다리지 않도록 즉시 성공 또는 거절한다.
    pub fn reserve(&self, bytes: u64) -> Result<Lease<'_>, String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.admit(&mut state, bytes)?;
        Ok(Lease {
            budget: self,
            bytes,
        })
    }

    /// 살아 있는 동일 센서의 Arc는 표시/분석/캐시 공유 횟수와 무관하게 한 번만 센다.
    pub fn sensor(&self, frame: &Arc<RawFrame>) -> Result<(), String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.reap();
        let weak = Arc::downgrade(frame);
        if state.sensors.iter().any(|(other, _)| other.ptr_eq(&weak)) {
            return Ok(());
        }
        let bytes = frame.data().len() as u64 * 2;
        self.admit(&mut state, bytes)?;
        state.sensors.push((weak, bytes));
        Ok(())
    }

    /// 원자적으로 남은 용량을 확인하며 초과 실패는 기존 예약을 보존한다.
    fn admit(&self, state: &mut State, bytes: u64) -> Result<(), String> {
        state.reap();
        if bytes > self.limit.saturating_sub(state.used) {
            state.rejected = state.rejected.saturating_add(1);
            return Err("공유 센서/미리보기 자원 여유가 부족합니다. 비교 보기를 닫거나 화면 맞춤으로 다시 시도하세요.".into());
        }
        state.used += bytes;
        state.peak = state.peak.max(state.used);
        Ok(())
    }

    /// 수명 테스트에서 소멸 센서를 정리한 현재 논리 예약을 확인한다.
    #[cfg(test)]
    pub(crate) fn used(&self) -> u64 {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.reap();
        state.used
    }

    /// 경로 없는 수명 회계와 드라이버/OS 비포함 범위를 보고한다.
    pub fn report(&self) -> String {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.reap();
        format!(
            "resident_budget used={} peak={} limit={} sensors={} rejected={}; logical sensor/preview/export-buffer reservations; excludes UI textures/driver/RSS",
            s.used,
            s.peak,
            self.limit,
            s.sensors.len(),
            s.rejected
        )
    }
}

impl Lease<'_> {
    /// 기존 예약을 보존한 채 증분만 승인한다. 실패하면 기존 크기를 유지한다.
    pub fn resize(&mut self, bytes: u64) -> Result<(), String> {
        let mut state = self.budget.state.lock().unwrap_or_else(|e| e.into_inner());
        if bytes > self.bytes {
            self.budget.admit(&mut state, bytes - self.bytes)?;
        } else {
            state.used -= self.bytes - bytes;
        }
        self.bytes = bytes;
        Ok(())
    }
}

impl Drop for Lease<'_> {
    /// 성공/실패/취소/패닉에서 소유자가 놓는 예약을 자동 반납한다.
    fn drop(&mut self) {
        self.budget
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .used -= self.bytes;
    }
}

/// 모든 원본 작업자와 프리뷰/후보가 하나의 상주 예산을 공유한다.
pub fn global() -> &'static Budget {
    static BUDGET: OnceLock<Budget> = OnceLock::new();
    BUDGET.get_or_init(|| Budget::new(LIMIT))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 複製 Arc와 독립 작업자 등록을 중복 계산하지 않고 마지막 참조만 회수한다.
    #[test]
    fn shared_sensor_lifetime_and_rejection() {
        let frame = crate::gpu_check::sample_frame(16, 12);
        let bytes = frame.data().len() as u64 * 2;
        let budget = Budget::new(bytes);
        budget.sensor(&frame).unwrap();
        let other = frame.clone();
        budget.sensor(&other).unwrap();
        assert_eq!(budget.state.lock().unwrap().used, bytes);
        assert!(budget.reserve(1).is_err());
        drop(frame);
        assert!(budget.reserve(1).is_err());
        drop(other);
        let lease = budget.reserve(bytes).unwrap();
        assert!(budget.state.lock().unwrap().sensors.is_empty());
        drop(lease);
        assert_eq!(budget.state.lock().unwrap().used, 0);
    }

    /// 거절된 증분은 기존 예약을 보존하고 축소·패닉은 용량을 반환한다.
    #[test]
    fn growth_failure_and_unwind_preserve_accounting() {
        let budget = Budget::new(10);
        let mut a = budget.reserve(4).unwrap();
        let b = budget.reserve(5).unwrap();
        assert!(a.resize(6).is_err());
        assert_eq!(budget.state.lock().unwrap().used, 9);
        a.resize(2).unwrap();
        drop(b);
        a.resize(10).unwrap();
        drop(a);
        assert!(
            std::panic::catch_unwind(|| {
                let _a = budget.reserve(10).unwrap();
                panic!("fixture");
            })
            .is_err()
        );
        assert_eq!(budget.state.lock().unwrap().used, 0);
    }

    /// 여러 작업자의 동시 입장은 합계 상한을 넘지 않으며 기다리지 않는다.
    #[test]
    fn concurrent_admission_is_atomic() {
        let budget = Budget::new(10);
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let lease = budget.reserve(6);
                    barrier.wait();
                    assert!(budget.state.lock().unwrap().used <= 10);
                    barrier.wait();
                    drop(lease);
                });
            }
        });
        let state = budget.state.lock().unwrap();
        assert_eq!(state.used, 0);
        assert_eq!(state.rejected, 7);
    }
}
