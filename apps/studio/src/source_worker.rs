//! 원본 I/O 전용 소유자. 활성 한 개와 최신 대기 한 개만 두고 DB는 호출자가 소유한다.
use crate::{library, source_cache};
use photo_catalog::{Photo, Registration};
use photo_core::raw_frame::RawFrame;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Instant, SystemTime},
};

pub type Stamp = (PathBuf, u64, SystemTime);

/// 최종 경로·크기·시각을 비교한다. 내용 검증은 캐시의 전체 해시가 담당한다.
pub fn stamp(path: &Path) -> Result<Stamp, String> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let meta = path.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("일반 원본 파일이 아닙니다.".into());
    }
    Ok((
        path,
        meta.len(),
        meta.modified().map_err(|e| e.to_string())?,
    ))
}

pub enum Job {
    Header(PathBuf),
    Decode(Box<Photo>),
}

pub enum Prepared {
    Header(Registration, Stamp),
    Frame(Photo, Arc<RawFrame>, Stamp),
}

pub struct Reply {
    pub generation: u64,
    pub result: Result<Prepared, String>,
}

struct Task {
    generation: u64,
    started: Instant,
    header: bool,
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<(source_cache::Cache, Result<Prepared, String>)>,
}

/// 작은 상태 잠금에 I/O를 포함하지 않으며 진단에 경로를 넣지 않는다.
#[derive(Clone)]
pub struct Progress {
    pub generation: u64,
    pub phase: &'static str,
    pub started: Instant,
    pub pending: bool,
}

type Decode = Arc<dyn Fn(&Path) -> Result<RawFrame, String> + Send + Sync>;

pub struct Worker {
    decode: Decode,
    cache: Option<source_cache::Cache>,
    active: Option<Task>,
    pending: Option<(u64, Job)>,
    requested: Option<(u64, Instant)>,
    epochs: Arc<Mutex<u64>>,
    stop: Arc<AtomicBool>,
    wake: Arc<dyn Fn() + Send + Sync>,
    progress: Arc<Mutex<Option<Progress>>>,
    purge: bool,
    last_report: String,
    tracking: Vec<std::sync::Weak<RawFrame>>,
    submitted: u64,
    replaced: u64,
    completed: u64,
    cancelled: u64,
    failed: u64,
    header_ms: f64,
    preparation_ms: f64,
}

impl Worker {
    /// 카탈로그 세션별 캐시와 취소 세대를 소유한다.
    pub fn new(
        epochs: Arc<Mutex<u64>>,
        stop: Arc<AtomicBool>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let mut cache = source_cache::Cache::default();
        let last_report = cache.report();
        Self {
            decode: Arc::new(crate::decode),
            cache: Some(cache),
            active: None,
            pending: None,
            requested: None,
            epochs,
            stop,
            wake,
            progress: Arc::new(Mutex::new(None)),
            purge: false,
            last_report,
            tracking: Vec::new(),
            submitted: 0,
            replaced: 0,
            completed: 0,
            cancelled: 0,
            failed: 0,
            header_ms: 0.,
            preparation_ms: 0.,
        }
    }

    /// 진행 I/O를 기다리지 않고 최신 요청만 보관한다.
    pub fn submit(&mut self, generation: u64, job: Job) {
        if self
            .requested
            .is_none_or(|(current, _)| current != generation)
        {
            self.submitted = self.submitted.saturating_add(1);
            if self.busy() {
                self.replaced = self.replaced.saturating_add(1);
            }
            self.requested = Some((generation, Instant::now()));
        }
        self.pending = Some((generation, job));
        if let Some(progress) = self.progress.lock().unwrap().as_mut() {
            progress.pending = true;
        }
        self.start_pending();
    }

    /// 빈 슬롯에서만 작업을 시작하고 캐시를 이동해 잠금 대기를 피한다.
    fn start_pending(&mut self) {
        if self.active.is_some() {
            return;
        }
        let Some((generation, job)) = self.pending.take() else {
            return;
        };
        if *self.epochs.lock().unwrap() != generation {
            return;
        }
        let mut cache = self.cache.take().unwrap();
        self.tracking = cache.tracking();
        let started = Instant::now();
        let header = matches!(&job, Job::Header(_));
        let decode = self.decode.clone();
        let epochs = self.epochs.clone();
        let stop = self.stop.clone();
        let wake = self.wake.clone();
        let progress = self.progress.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancelled_task = cancel.clone();
        *progress.lock().unwrap() = Some(Progress {
            generation,
            phase: "준비 대기",
            started: self.requested.unwrap().1,
            pending: false,
        });
        let handle = std::thread::spawn(move || {
            let cancelled = || {
                cancelled_task.load(Ordering::Relaxed)
                    || stop.load(Ordering::Relaxed)
                    || *epochs.lock().unwrap() != generation
            };
            let phase = |label| {
                if let Some(p) = progress.lock().unwrap().as_mut() {
                    p.phase = label;
                }
                wake();
            };
            let result = (|| {
                if cancelled() {
                    return Err(source_cache::CANCELLED.into());
                }
                match job {
                    Job::Header(path) => {
                        phase("촬영 정보 읽기");
                        let before = stamp(&path)?;
                        let request =
                            library::source_registration(&before.0, cache.metadata(&before.0))?;
                        if cancelled() {
                            return Err(source_cache::CANCELLED.into());
                        }
                        if stamp(&path)? != before {
                            return Err("촬영 정보 준비 중 원본이 바뀌었습니다.".into());
                        }
                        Ok(Prepared::Header(request, before))
                    }
                    Job::Decode(photo) => {
                        let before = stamp(&photo.path)?;
                        let frame = cache.load_progress(
                            &photo.path,
                            photo.id.as_str(),
                            |path| decode(path),
                            &cancelled,
                            &phase,
                        )?;
                        if stamp(&photo.path)? != before {
                            return Err("원본 준비 중 파일 연결이 바뀌었습니다.".into());
                        }
                        cache.remember_metadata(&photo.path, &photo.metadata);
                        Ok(Prepared::Frame(*photo, frame, before))
                    }
                }
            })();
            wake();
            (cache, result)
        });
        self.active = Some(Task {
            generation,
            started,
            header,
            cancel,
            handle,
        });
    }

    /// 완료 스레드만 회수하며 느린 I/O가 writer를 막지 않는다.
    pub fn poll(&mut self) -> Option<Reply> {
        if !self.active.as_ref().is_some_and(|t| t.handle.is_finished()) {
            return None;
        }
        let task = self.active.take().unwrap();
        let elapsed = task.started.elapsed().as_secs_f64() * 1000.;
        if task.header {
            self.header_ms = elapsed;
        } else {
            self.preparation_ms = elapsed;
        }
        let (mut cache, result) = task.handle.join().unwrap_or_else(|_| {
            let mut cache = source_cache::Cache::default();
            cache.restore_tracking(self.tracking.clone());
            (cache, Err("원본 작업자가 비정상 종료했습니다.".into()))
        });
        match &result {
            Ok(Prepared::Frame(..)) => self.completed = self.completed.saturating_add(1),
            Err(error) if error == source_cache::CANCELLED => {
                self.cancelled = self.cancelled.saturating_add(1)
            }
            Err(_) => self.failed = self.failed.saturating_add(1),
            _ => {}
        }
        if self.purge {
            cache.clear();
            self.purge = false;
        }
        self.last_report = cache.report();
        self.cache = Some(cache);
        *self.progress.lock().unwrap() = None;
        self.start_pending();
        Some(Reply {
            generation: task.generation,
            result,
        })
    }

    /// 진행 중 비우기는 완료 경계에 예약하고 공개된 센서는 유지한다.
    pub fn clear(&mut self) {
        if let Some(cache) = &mut self.cache {
            cache.clear();
            self.last_report = cache.report();
        } else {
            self.purge = true;
        }
    }

    /// 카탈로그 교체와 정상 종료는 취소 뒤 소유 스레드를 반드시 회수한다.
    pub fn reset(&mut self) {
        self.pending = None;
        self.requested = None;
        if let Some(task) = self.active.take() {
            task.cancel.store(true, Ordering::Relaxed);
            self.cache = Some(
                task.handle
                    .join()
                    .map(|(cache, _)| cache)
                    .unwrap_or_else(|_| {
                        let mut cache = source_cache::Cache::default();
                        cache.restore_tracking(self.tracking.clone());
                        cache
                    }),
            );
        }
        *self.progress.lock().unwrap() = None;
        self.purge = false;
        self.clear();
    }

    /// 작업 중에는 최대 센서 예약을 반환하고 회수 뒤 실제 살아 있는 바이트를 센다.
    pub fn live_bytes(&self) -> u64 {
        self.cache
            .as_ref()
            .map_or(source_cache::LIVE_BUDGET, source_cache::Cache::live_bytes)
    }

    /// 마지막 확정 값과 현재 예약 상태를 구분한다.
    pub fn report(&mut self) -> String {
        let cache = if self.active.is_some() {
            format!(
                "{}; 원본 작업 중: 센서 예약≤384MiB, 이전 완료 값; 비우기 대기={}",
                self.last_report, self.purge
            )
        } else {
            self.cache.as_mut().unwrap().report()
        };
        format!(
            "{cache}\nsource_workload active={} pending={} submitted={} replaced={} prepared={} cancelled={} failed={} header_task_ms={:.3} sensor_task_ms={:.3}; task time includes completion polling; no paths; sensor reservation excludes scratch/RSS",
            usize::from(self.active.is_some()),
            usize::from(self.pending.is_some()),
            self.submitted,
            self.replaced,
            self.completed,
            self.cancelled,
            self.failed,
            self.header_ms,
            self.preparation_ms
        )
    }

    /// UI와 스케줄러는 I/O 없이 현재 단계를 읽는다.
    pub fn progress(&self) -> Option<Progress> {
        if let Some((generation, _)) = self.pending.as_ref() {
            return Some(Progress {
                generation: *generation,
                phase: "이전 원본 작업 정리 대기",
                started: self.requested.unwrap().1,
                pending: true,
            });
        }
        self.progress.lock().unwrap().clone()
    }

    /// 추가 저우선순위 디코딩을 시작할 수 있는지 판정한다.
    pub fn busy(&self) -> bool {
        self.active.is_some() || self.pending.is_some()
    }
}

impl Drop for Worker {
    /// 결과 채널을 사용하지 않고 회수해 큐가 찼어도 종료할 수 있다.
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    /// 실제 파일 식별과 DB revision을 사용하되 디코더는 작은 합성 센서로 대체한다.
    fn fixture() -> (tempfile::TempDir, Photo, Worker) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.raw");
        std::fs::write(&path, b"source").unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let photo = catalog
            .register(
                &path,
                &photo_catalog::PhotoMetadata {
                    make: "test".into(),
                    model: "test".into(),
                    width: 16,
                    height: 12,
                    capture: None,
                },
            )
            .unwrap();
        let mut worker = Worker::new(
            Arc::new(Mutex::new(1)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(|| {}),
        );
        worker.decode = Arc::new(|_| Ok(frame()));
        (dir, photo, worker)
    }

    /// 공유 참조 없이 디코더 소유권을 넘길 센서를 만든다.
    fn frame() -> RawFrame {
        Arc::try_unwrap(crate::gpu_check::sample_frame(16, 12))
            .ok()
            .unwrap()
    }

    /// 무한 대기를 피하면서 완료 슬롯을 검사한다.
    fn reply(worker: &mut Worker) -> Reply {
        let start = Instant::now();
        loop {
            if let Some(reply) = worker.poll() {
                return reply;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// 한 디코더가 정지해도 최신 대기 한 개만 남고 오래된 결과는 취소된다.
    #[test]
    fn bounded_latest_request_while_decode_is_blocked() {
        let (_dir, photo, mut worker) = fixture();
        let (entered, ready) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        let first = AtomicBool::new(true);
        worker.decode = Arc::new(move |_| {
            if first.swap(false, Ordering::Relaxed) {
                entered.send(()).unwrap();
                gate.lock().unwrap().recv().unwrap();
            }
            Ok(frame())
        });
        worker.submit(1, Job::Decode(Box::new(photo.clone())));
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        for generation in 2..=100 {
            *worker.epochs.lock().unwrap() = generation;
            worker.submit(generation, Job::Decode(Box::new(photo.clone())));
            assert_eq!(worker.active.as_ref().unwrap().generation, 1);
            assert_eq!(worker.pending.as_ref().unwrap().0, generation);
        }
        assert!(worker.poll().is_none());
        release.send(()).unwrap();
        assert!(
            matches!(reply(&mut worker).result, Err(error) if error == source_cache::CANCELLED)
        );
        let latest = reply(&mut worker);
        assert_eq!(latest.generation, 100);
        assert!(matches!(latest.result, Ok(Prepared::Frame(..))));
        assert!(!worker.busy());
    }

    /// 비우기는 진행 센서 공개를 방해하지 않으며 캐시 참조만 완료 경계에서 해제한다.
    #[test]
    fn purge_during_decode_preserves_delivered_frame() {
        let (_dir, photo, mut worker) = fixture();
        let (entered, ready) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        worker.decode = Arc::new(move |_| {
            entered.send(()).unwrap();
            gate.lock().unwrap().recv().unwrap();
            Ok(frame())
        });
        worker.submit(1, Job::Decode(Box::new(photo)));
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.clear();
        assert!(worker.report().contains("비우기 대기=true"));
        release.send(()).unwrap();
        let result = reply(&mut worker);
        let Ok(Prepared::Frame(_, frame, _)) = result.result else {
            panic!("frame expected")
        };
        assert!(
            worker
                .cache
                .as_ref()
                .unwrap()
                .metadata(Path::new("absent"))
                .is_none()
        );
        assert_eq!(
            worker.live_bytes(),
            std::mem::size_of_val(frame.data()) as u64
        );
        drop(frame);
        assert_eq!(worker.live_bytes(), 0);
    }

    /// 비정상 작업자를 회수한 뒤에도 다음 요청과 정상 종료가 가능하다.
    #[test]
    fn decoder_panic_returns_error_and_next_request_recovers() {
        let (_dir, photo, mut worker) = fixture();
        worker.decode = Arc::new(|_| panic!("test decoder failure"));
        worker.submit(1, Job::Decode(Box::new(photo.clone())));
        assert!(matches!(reply(&mut worker).result, Err(error) if error.contains("비정상")));
        worker.decode = Arc::new(|_| Ok(frame()));
        worker.submit(1, Job::Decode(Box::new(photo)));
        assert!(matches!(reply(&mut worker).result, Ok(Prepared::Frame(..))));
        worker.reset();
        assert!(!worker.busy());
        assert!(worker.progress().is_none());
        assert_eq!(worker.live_bytes(), 0);
    }

    /// 캐시가 디코더 panic으로 소실돼도 화면에서 살아 있는 이전 센서는 다음 예산에 남는다.
    #[test]
    fn panic_preserves_accounting_for_previously_published_sensor() {
        let (_dir, photo, mut worker) = fixture();
        worker.submit(1, Job::Decode(Box::new(photo.clone())));
        let Ok(Prepared::Frame(_, held, _)) = reply(&mut worker).result else {
            panic!("frame expected")
        };
        let bytes = std::mem::size_of_val(held.data()) as u64;
        worker.clear();
        worker.decode = Arc::new(|_| panic!("decode failure after prior publication"));
        worker.submit(1, Job::Decode(Box::new(photo)));
        assert!(reply(&mut worker).result.is_err());
        assert_eq!(worker.live_bytes(), bytes);
        worker.reset();
        assert_eq!(worker.live_bytes(), bytes);
        drop(held);
        assert_eq!(worker.live_bytes(), 0);
    }

    /// 카탈로그 교체는 완료되지 않은 결과와 대기 요청을 회수하고 공개하지 않는다.
    #[test]
    fn reset_discards_active_and_pending_results() {
        let (_dir, photo, mut worker) = fixture();
        let (entered, ready) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        worker.decode = Arc::new(move |_| {
            entered.send(()).unwrap();
            gate.lock().unwrap().recv().unwrap();
            Ok(frame())
        });
        worker.submit(1, Job::Decode(Box::new(photo.clone())));
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.submit(1, Job::Decode(Box::new(photo)));
        release.send(()).unwrap();
        worker.reset();
        assert!(worker.poll().is_none());
        assert!(!worker.busy());
        assert_eq!(worker.live_bytes(), 0);
    }
}
