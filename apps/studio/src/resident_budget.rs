//! 실제 소유 수명의 센서/GPU/출력/UI 논리 예약. 임시 작업 예산과 별개이며 RSS 상한이 아니다.
//!
//! 종류별 사용량을 따로 세어 진단 보고서가 어느 소유자가 여유를 쓰는지 보여 준다.
//! 드라이버·OS·할당기 오버헤드는 여기서 셀 수 없으므로 [`crate::memory_snapshot`]이
//! 프로세스 RSS와의 차이를 “회계 밖”으로 따로 보고한다.
use photo_core::raw_frame::RawFrame;
use std::sync::{Arc, Mutex, OnceLock, Weak};

const LIMIT: u64 = 1024 * 1024 * 1024;

/// 상주 예약의 소유자 종류. 보고서 열 순서와 같다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 공유 센서 `RawFrame`(마지막 Arc까지).
    Sensor,
    /// 프리뷰·비교 스냅숏의 GPU 타깃과 디테일 캐시.
    Gpu,
    /// 반환된 출력 픽셀(인코더 소유까지).
    Export,
    /// 라이브러리 썸네일·프리뷰의 egui 텍스처.
    UiTexture,
}

impl Kind {
    /// 보고서 열 이름.
    const NAMES: [&'static str; 4] = ["sensor", "gpu", "export", "ui_texture"];

    /// 종류별 배열 색인.
    fn index(self) -> usize {
        match self {
            Kind::Sensor => 0,
            Kind::Gpu => 1,
            Kind::Export => 2,
            Kind::UiTexture => 3,
        }
    }
}

#[derive(Default)]
struct State {
    used: u64,
    peak: u64,
    rejected: u64,
    by_kind: [u64; 4],
    peak_by_kind: [u64; 4],
    sensors: Vec<(Weak<RawFrame>, u64)>,
}

pub struct Budget {
    limit: u64,
    state: Mutex<State>,
}

/// 필드 소유자보다 뒤에 배치해 GPU/픽셀 해제 후 예약을 반납한다.
pub struct Lease<'a> {
    budget: &'a Budget,
    kind: Kind,
    bytes: u64,
}

impl State {
    /// 마지막 Arc가 사라진 센서를 회수한다. Weak는 센서의 수명을 연장하지 않는다.
    fn reap(&mut self) {
        self.sensors.retain(|(sensor, bytes)| {
            if sensor.strong_count() == 0 {
                self.used -= bytes;
                self.by_kind[Kind::Sensor.index()] -= bytes;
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

    /// 프리뷰/스냅숏 GPU 자원을 예약한다. 종류를 밝히려면 [`Self::reserve_kind`]를 쓴다.
    pub fn reserve(&self, bytes: u64) -> Result<Lease<'_>, String> {
        self.reserve_kind(Kind::Gpu, bytes)
    }

    /// UI/작업자가 기존 자원을 들고 기다리지 않도록 즉시 성공 또는 거절한다.
    pub fn reserve_kind(&self, kind: Kind, bytes: u64) -> Result<Lease<'_>, String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.admit(&mut state, kind, bytes)?;
        Ok(Lease {
            budget: self,
            kind,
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
        self.admit(&mut state, Kind::Sensor, bytes)?;
        state.sensors.push((weak, bytes));
        Ok(())
    }

    /// 원자적으로 남은 용량을 확인하며 초과 실패는 기존 예약을 보존한다.
    fn admit(&self, state: &mut State, kind: Kind, bytes: u64) -> Result<(), String> {
        state.reap();
        if bytes > self.limit.saturating_sub(state.used) {
            state.rejected = state.rejected.saturating_add(1);
            return Err("공유 센서/미리보기 자원 여유가 부족합니다. 비교 보기를 닫거나 화면 맞춤으로 다시 시도하세요.".into());
        }
        state.used += bytes;
        state.peak = state.peak.max(state.used);
        let i = kind.index();
        state.by_kind[i] += bytes;
        state.peak_by_kind[i] = state.peak_by_kind[i].max(state.by_kind[i]);
        Ok(())
    }

    /// 소멸 센서를 정리한 현재 합계와 종류별 사용량. 진단의 RSS 대조에 쓴다.
    pub fn usage(&self) -> (u64, [u64; 4]) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.reap();
        (state.used, state.by_kind)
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
        let kinds = Kind::NAMES
            .iter()
            .enumerate()
            .map(|(i, name)| format!("{name}={}/{}", s.by_kind[i], s.peak_by_kind[i]))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            "resident_budget used={} peak={} limit={} sensors={} rejected={} by_kind(used/peak)[{kinds}]; logical sensor/preview/export/ui-texture reservations; excludes DB/JPEG/driver/allocator (see memory_snapshot)",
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
            self.budget
                .admit(&mut state, self.kind, bytes - self.bytes)?;
        } else {
            state.used -= self.bytes - bytes;
            state.by_kind[self.kind.index()] -= self.bytes - bytes;
        }
        self.bytes = bytes;
        Ok(())
    }
}

impl Drop for Lease<'_> {
    /// 성공/실패/취소/패닉에서 소유자가 놓는 예약을 자동 반납한다.
    fn drop(&mut self) {
        let mut state = self.budget.state.lock().unwrap_or_else(|e| e.into_inner());
        state.used -= self.bytes;
        state.by_kind[self.kind.index()] -= self.bytes;
    }
}

/// 모든 원본 작업자와 프리뷰/후보가 하나의 상주 예산을 공유한다.
///
/// 검사 빌드는 병렬로 도는 여러 검사가 한 프로세스의 전역 예산을 나눠 쓰므로 한도를 8배로
/// 넓힌다. 한 검사의 대형 센서가 다른 검사의 코퍼스 해독 때문에 거절되는 격리 실패를 막기
/// 위해서이며, 입장·거절 규칙 자체는 지역 [`Budget::new`] 검사가 확인한다.
pub fn global() -> &'static Budget {
    static BUDGET: OnceLock<Budget> = OnceLock::new();
    BUDGET.get_or_init(|| Budget::new(if cfg!(test) { LIMIT * 8 } else { LIMIT }))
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

    /// 종류별 사용량은 합계와 일치하고 축소·해제·센서 회수 때 같은 종류에서 빠진다.
    #[test]
    fn per_kind_usage_matches_total() {
        let frame = crate::gpu_check::sample_frame(8, 8);
        let sensor = frame.data().len() as u64 * 2;
        let budget = Budget::new(1 << 20);
        budget.sensor(&frame).unwrap();
        let mut ui = budget.reserve_kind(Kind::UiTexture, 100).unwrap();
        let export = budget.reserve_kind(Kind::Export, 50).unwrap();
        let gpu = budget.reserve(7).unwrap();
        assert_eq!(budget.usage(), (sensor + 157, [sensor, 7, 50, 100]));
        ui.resize(40).unwrap();
        ui.resize(60).unwrap();
        assert_eq!(budget.usage().1, [sensor, 7, 50, 60]);
        drop(export);
        drop(frame);
        assert_eq!(budget.usage(), (67, [0, 7, 0, 60]));
        assert!(budget.report().contains("ui_texture=60/100"));
        drop((ui, gpu));
        assert_eq!(budget.usage(), (0, [0; 4]));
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
