//! 카탈로그 세션에만 사는, 내용 재검증을 거치는 제한된 CPU 센서 캐시.
use photo_core::raw_frame::RawFrame;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
    time::{Instant, SystemTime},
};

pub const CANCELLED: &str = "원본 준비 취소됨";

pub const BUDGET: u64 = 192 * 1024 * 1024;
pub const LIVE_BUDGET: u64 = 384 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Key {
    path: PathBuf,
    id: String,
    size: u64,
    modified: SystemTime,
    digest: [u8; 32],
}
impl Key {
    /// 해시 앞뒤 파일 상태와 최종 경로를 대조한다. 시간만 복원한 내용 교체도 해시로 검출한다.
    pub(crate) fn read(
        path: &Path,
        id: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self, String> {
        check_cancel(cancelled)?;
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let mut file = File::open(&path).map_err(|e| e.to_string())?;
        let before = file.metadata().map_err(|e| e.to_string())?;
        if !before.is_file() {
            return Err("일반 원본 파일이 아닙니다.".into());
        }
        let modified = before.modified().map_err(|e| e.to_string())?;
        let mut digest = Sha256::new();
        let mut buffer = [0; 64 * 1024];
        let mut read = 0u64;
        loop {
            check_cancel(cancelled)?;
            let count = file.read(&mut buffer).map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
            read += count as u64;
            if read > before.len() {
                return Err("원본 확인 중 파일 크기가 늘었습니다.".into());
            }
        }
        check_cancel(cancelled)?;
        let after = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if read != before.len()
            || after.len() != before.len()
            || after.modified().map_err(|e| e.to_string())? != modified
        {
            return Err("원본 확인 중 파일이 바뀌었습니다. 다시 연결해 주세요.".into());
        }
        Ok(Self {
            path,
            id: id.into(),
            size: read,
            modified,
            digest: digest.finalize().into(),
        })
    }
}
struct Entry {
    key: Key,
    frame: Arc<RawFrame>,
    metadata: Option<photo_catalog::PhotoMetadata>,
}

/// 캐시와 활성/대기/표시의 Arc를 한 센서 할당으로 세고, 해제된 Weak는 정리한다.
#[derive(Default)]
pub struct Cache {
    entries: VecDeque<Entry>,
    tracked: Vec<Weak<RawFrame>>,
    hits: u64,
    misses: u64,
    evictions: u64,
    verify_ms: f64,
    decode_ms: f64,
    cancellations: u64,
    failures: u64,
}
impl Cache {
    /// 재사용 전에도 내용을 읽으며, 실패한 요청의 캐시를 보존하지 않는다.
    #[cfg(test)]
    pub fn load(
        &mut self,
        path: &Path,
        id: &str,
        decode: impl FnOnce(&Path) -> Result<RawFrame, String>,
    ) -> Result<Arc<RawFrame>, String> {
        self.load_cancelable(path, id, decode, &|| false)
    }

    /// 해시 청크와 디코더 호출 전후에 취소를 확인하며 취소는 정상 캐시를 파괴하지 않는다.
    #[cfg(test)]
    pub fn load_cancelable(
        &mut self,
        path: &Path,
        id: &str,
        decode: impl FnOnce(&Path) -> Result<RawFrame, String>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Arc<RawFrame>, String> {
        self.load_progress(path, id, decode, cancelled, &|_| {})
    }

    /// 원본 확인·디코딩 단계를 잠금 없는 호출 경계에서 알린다.
    pub fn load_progress(
        &mut self,
        path: &Path,
        id: &str,
        decode: impl FnOnce(&Path) -> Result<RawFrame, String>,
        cancelled: &impl Fn() -> bool,
        phase: &impl Fn(&'static str),
    ) -> Result<Arc<RawFrame>, String> {
        self.verify_ms = 0.;
        self.decode_ms = 0.;
        let result = self.load_checked(path, id, decode, cancelled, phase);
        match &result {
            Err(error) if error == CANCELLED => self.cancellations += 1,
            Err(_) => {
                self.failures += 1;
                self.clear();
            }
            Ok(_) => {}
        }
        result
    }

    /// 캐시된 원본의 촬영 메타데이터만 빌린다. 내용 검증은 load_cancelable에서 반드시 한다.
    pub fn metadata(&self, path: &Path) -> Option<photo_catalog::PhotoMetadata> {
        let path = path.canonicalize().ok()?;
        self.entries
            .iter()
            .find(|entry| entry.key.path == path)?
            .metadata
            .clone()
    }

    /// 내용 확인을 마친 캐시 항목에만 촬영 정보를 연결한다. 편집 revision은 보관하지 않는다.
    pub fn remember_metadata(&mut self, path: &Path, metadata: &photo_catalog::PhotoMetadata) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.key.path == path) {
            entry.metadata = Some(metadata.clone());
        }
    }

    /// 변경되지 않은 센서만 공개하며 LRU와 바이트 상한을 모두 적용한다.
    fn load_checked(
        &mut self,
        path: &Path,
        id: &str,
        decode: impl FnOnce(&Path) -> Result<RawFrame, String>,
        cancelled: &impl Fn() -> bool,
        phase: &impl Fn(&'static str),
    ) -> Result<Arc<RawFrame>, String> {
        phase("원본 내용 확인");
        let started = Instant::now();
        let key = Key::read(path, id, cancelled);
        self.verify_ms = started.elapsed().as_secs_f64() * 1000.;
        let key = key?;
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.key.path == key.path && entry.key.id == key.id)
        {
            let entry = self.entries.remove(index).unwrap();
            if entry.key != key {
                return Err("캐시된 원본의 내용이 바뀌었습니다. 원본을 다시 연결해 주세요.".into());
            }
            self.hits += 1;
            let frame = entry.frame.clone();
            self.entries.push_back(entry);
            return Ok(frame);
        }
        self.misses += 1;
        check_cancel(cancelled)?;
        phase("공유 자원 대기");
        let lease =
            crate::work_budget::global().acquire(crate::work_budget::DECODE_BYTES, cancelled)?;
        check_cancel(cancelled)?;
        phase("RAW 디코딩");
        let started = Instant::now();
        let frame = decode(&key.path);
        self.decode_ms = started.elapsed().as_secs_f64() * 1000.;
        check_cancel(cancelled)?;
        let frame = Arc::new(frame?);
        let started = Instant::now();
        phase("디코딩 후 재확인");
        let after = Key::read(path, id, cancelled);
        self.verify_ms += started.elapsed().as_secs_f64() * 1000.;
        let after = after?;
        if key != after {
            return Err("디코딩 중 원본이 바뀌었습니다. 다시 연결해 주세요.".into());
        }
        self.tracked.retain(|frame| frame.strong_count() > 0);
        let bytes = sensor_bytes(&frame);
        self.admit(bytes)?;
        crate::resident_budget::global().sensor(&frame)?;
        drop(lease);
        self.tracked.push(Arc::downgrade(&frame));
        if bytes <= BUDGET {
            while self.entries.len() >= 2 || self.retained_bytes() + bytes > BUDGET {
                self.entries.pop_front();
                self.evictions += 1;
            }
            self.entries.push_back(Entry {
                key,
                frame: frame.clone(),
                metadata: None,
            });
        }
        Ok(frame)
    }

    /// 새 공개 센서를 포함한 상주량을 제한하며 캐시를 비워도 살아 있는 외부 참조는 인정한다.
    fn admit(&mut self, bytes: u64) -> Result<(), String> {
        while self.live_bytes().saturating_add(bytes) > LIVE_BUDGET && !self.entries.is_empty() {
            self.entries.pop_front();
            self.evictions += 1;
        }
        if self.live_bytes().saturating_add(bytes) > LIVE_BUDGET {
            return Err(
                "활성 원본 센서 예산(384MiB)을 넘습니다. 진행 중 작업을 마친 뒤 다시 여세요."
                    .into(),
            );
        }
        Ok(())
    }

    /// 캐시 소유권만 해제한다. 표시/작업 중 공유 센서의 수명은 해당 소유자가 결정한다.
    pub fn clear(&mut self) {
        self.evictions += self.entries.len() as u64;
        self.entries.clear();
        self.tracked.retain(|frame| frame.strong_count() > 0);
    }

    /// 작업자 비정상 종료에도 이미 공개한 센서의 약한 참조 회계를 보존한다.
    pub(crate) fn tracking(&self) -> Vec<Weak<RawFrame>> {
        self.tracked
            .iter()
            .filter(|frame| frame.strong_count() > 0)
            .cloned()
            .collect()
    }

    /// 캐시를 복구할 때 이전 공개 센서를 중복 없이 회계에 연결한다.
    pub(crate) fn restore_tracking(&mut self, tracked: Vec<Weak<RawFrame>>) {
        for frame in tracked {
            if frame.strong_count() > 0 && !self.tracked.iter().any(|other| other.ptr_eq(&frame)) {
                self.tracked.push(frame);
            }
        }
    }

    /// 같은 센서는 캐시에 한 번만 있으므로 보유 센서 바이트를 단순 합산한다.
    fn retained_bytes(&self) -> u64 {
        self.entries
            .iter()
            .map(|entry| sensor_bytes(&entry.frame))
            .sum()
    }

    /// 이 작업자가 공개한 살아 있는 센서를 캐시/표시/대기 참조 수와 무관하게 한 번씩 센다.
    pub fn live_bytes(&self) -> u64 {
        self.tracked
            .iter()
            .filter_map(Weak::upgrade)
            .map(|frame| sensor_bytes(&frame))
            .sum()
    }

    /// 경로/해시 없이 논리 센서 메모리와 마지막 요청 시간을 진단에 남긴다.
    pub fn report(&mut self) -> String {
        self.tracked.retain(|frame| frame.strong_count() > 0);
        let live = self.live_bytes();
        let cached = self.retained_bytes();
        format!(
            "source_cache hits={} misses={} evictions={} entries={} cancellations={} failures={} cached_sensor_bytes={} live_unique_sensor_bytes={} external_only_sensor_bytes={} budget_bytes={} live_budget_bytes=402653184 preview_gpu_ceiling_bytes=805306368 export_ceiling_bytes=805306368 verify_ms={:.3} decode_ms={:.3}; CPU sensor payload only, Arc counted once; excludes decoder scratch/RSS/GPU/export",
            self.hits,
            self.misses,
            self.evictions,
            self.entries.len(),
            self.cancellations,
            self.failures,
            cached,
            live,
            live.saturating_sub(cached),
            BUDGET,
            self.verify_ms,
            self.decode_ms
        ) + "\n"
            + &crate::work_budget::global().report()
            + "\n"
            + &crate::resident_budget::global().report()
    }
}

/// 취소를 파일 오류와 다른 고정 결과로 전달한다. 블로킹 OS 읽기 자체는 강제 중단하지 않는다.
fn check_cancel(cancelled: &impl Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

/// 센서 페이로드 길이를 센다. 메타데이터/할당자 여유/RSS와 혼동하지 않는다.
fn sensor_bytes(frame: &RawFrame) -> u64 {
    std::mem::size_of_val(frame.data()) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 작은 합성 센서를 기존 공통 fixture로 만든다.
    fn frame() -> RawFrame {
        Arc::try_unwrap(crate::gpu_check::sample_frame(16, 12))
            .ok()
            .unwrap()
    }

    /// 해시 중간 취소는 디코더에 도달하지 않고 기존 정상 캐시와 활성 센서를 보존한다.
    #[test]
    fn cancellation_at_hash_chunk_preserves_cache() {
        use std::cell::Cell;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.raw");
        std::fs::write(&path, vec![7; 256 * 1024]).unwrap();
        let mut cache = Cache::default();
        let first = cache.load(&path, "1", |_| Ok(frame())).unwrap();
        let checks = Cell::new(0);
        let result = cache.load_cancelable(&path, "1", |_| panic!("cancelled decode"), &|| {
            checks.set(checks.get() + 1);
            checks.get() == 4
        });
        assert_eq!(result.err().as_deref(), Some(CANCELLED));
        assert_eq!(checks.get(), 4);
        let again = cache.load(&path, "1", |_| panic!("warm decode")).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(cache.cancellations, 1);
        assert_eq!(cache.failures, 0);
    }

    /// 디코더가 반환하는 동안 취소되면 새 센서는 공개/캐시하지 않고 즉시 해제한다.
    #[test]
    fn cancellation_after_decode_discards_unpublished_frame() {
        use std::cell::Cell;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.raw");
        std::fs::write(&path, b"a").unwrap();
        let cancel = Cell::new(false);
        let mut cache = Cache::default();
        let result = cache.load_cancelable(
            &path,
            "1",
            |_| {
                cancel.set(true);
                Ok(frame())
            },
            &|| cancel.get(),
        );
        assert_eq!(result.err().as_deref(), Some(CANCELLED));
        assert_eq!(cache.live_bytes(), 0);
        assert_eq!(cache.entries.len(), 0);
        assert_eq!(cache.cancellations, 1);
        assert_eq!(cache.failures, 0);
    }

    /// 시작 전 취소는 오프라인 오류로 오인하지 않고 파일을 열기 전에 끝난다.
    #[test]
    fn cancellation_precedes_offline_io() {
        let mut cache = Cache::default();
        assert_eq!(
            cache
                .load_cancelable(Path::new("missing.raw"), "1", |_| panic!("decode"), &|| {
                    true
                })
                .err()
                .as_deref(),
            Some(CANCELLED)
        );
    }

    /// 왕복은 센서 Arc를 재사용하고 동일 센서를 여러 소유자로 중복 계상하지 않는다.
    #[test]
    fn revisit_reuses_verified_allocation_and_clear_preserves_active() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.raw");
        let b = dir.path().join("b.raw");
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        let mut cache = Cache::default();
        let first = cache.load(&a, "1", |_| Ok(frame())).unwrap();
        let second = cache.load(&b, "2", |_| Ok(frame())).unwrap();
        let revisit = cache.load(&a, "1", |_| panic!("warm decode")).unwrap();
        assert!(Arc::ptr_eq(&first, &revisit));
        let report = cache.report();
        assert!(report.contains("hits=1 misses=2"));
        assert!(report.contains("live_unique_sensor_bytes=768"));
        cache.clear();
        assert!(cache.report().contains("external_only_sensor_bytes=768"));
        drop((first, second, revisit));
        assert!(cache.report().contains("live_unique_sensor_bytes=0"));
    }

    /// 길이와 수정 시각을 복원한 파일 교체도 이전 센서로 표시하지 않는다.
    #[test]
    fn same_stamp_content_change_and_offline_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.raw");
        std::fs::write(&path, b"before").unwrap();
        let stamp = std::fs::metadata(&path).unwrap().modified().unwrap();
        let mut cache = Cache::default();
        cache.load(&path, "1", |_| Ok(frame())).unwrap();
        std::fs::write(&path, b"after!").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(stamp))
            .unwrap();
        assert!(
            cache
                .load(&path, "1", |_| panic!("changed decode"))
                .is_err()
        );
        assert_eq!(cache.retained_bytes(), 0);
        cache.load(&path, "1", |_| Ok(frame())).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(
            cache
                .load(&path, "1", |_| panic!("offline decode"))
                .is_err()
        );
        assert_eq!(cache.retained_bytes(), 0);
    }

    /// 늦은 디코드 도중 바뀐 파일은 캐시에 삽입하거나 공개하지 않는다.
    #[test]
    fn changed_during_decode_and_decoder_error_leave_no_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.raw");
        std::fs::write(&path, b"before").unwrap();
        let mut cache = Cache::default();
        assert!(
            cache
                .load(&path, "1", |path| {
                    std::fs::write(path, b"changed").unwrap();
                    Ok(frame())
                })
                .is_err()
        );
        assert_eq!(cache.retained_bytes(), 0);
        assert!(
            cache
                .load(&path, "1", |_| Err("decoder failure".into()))
                .is_err()
        );
        assert_eq!(cache.retained_bytes(), 0);
    }

    /// 공개 전 계산 경계와 외부 공유 소유권 때문에 퇴출로 회수할 수 없는 상주량을 확인한다.
    #[test]
    fn live_admission_keeps_external_allocations_and_rejects_overflow() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.raw");
        std::fs::write(&path, b"a").unwrap();
        let mut cache = Cache::default();
        let active = cache.load(&path, "1", |_| Ok(frame())).unwrap();
        assert!(cache.admit(LIVE_BUDGET).is_err());
        assert_eq!(cache.retained_bytes(), 0);
        assert_eq!(cache.live_bytes(), sensor_bytes(&active));
        assert!(cache.admit(u64::MAX).is_err());
        drop(active);
        assert!(cache.admit(LIVE_BUDGET).is_ok());
        assert!(cache.admit(LIVE_BUDGET + 1).is_err());
    }

    /// 실제 페이로드 크기로 두 60MP의 바이트 퇴출과 캐시 초과 원본의 비보관을 확인한다.
    #[test]
    fn sensor_byte_budget_evicts_and_oversize_is_not_retained() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = Cache::default();
        for (index, width, height) in [(0, 10000, 6000), (1, 10000, 6000), (2, 11000, 10000)] {
            let path = dir.path().join(index.to_string());
            std::fs::write(&path, [index]).unwrap();
            let decoded = cache
                .load(&path, "1", |_| {
                    let mut metadata = frame().metadata;
                    metadata.sensor_width = width;
                    metadata.sensor_height = height;
                    metadata.active_area.width = width;
                    metadata.active_area.height = height;
                    RawFrame::new(metadata, vec![0; (width * height) as usize], width)
                        .map_err(|e| format!("{e:?}"))
                })
                .unwrap();
            assert_eq!(cache.entries.len(), 1);
            assert_eq!(cache.retained_bytes(), 120_000_000);
            assert!(cache.retained_bytes() <= BUDGET);
            if index == 2 {
                assert_eq!(sensor_bytes(&decoded), 220_000_000);
            }
        }
        assert_eq!(cache.evictions, 1);
    }

    /// 세 번째 사진과 같은 경로의 새 ID는 LRU를 퇴출하고 디코드한다.
    #[test]
    fn lru_and_identity_scope_are_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = Cache::default();
        for index in 0..3 {
            let path = dir.path().join(index.to_string());
            std::fs::write(&path, [index]).unwrap();
            cache.load(&path, "1", |_| Ok(frame())).unwrap();
        }
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.evictions, 1);
        cache
            .load(&dir.path().join("2"), "new-id", |_| Ok(frame()))
            .unwrap();
        assert_eq!(cache.misses, 4);
        assert_eq!(cache.entries.len(), 2);
    }
}

/// 실제 디스크 Sony/DJI 왕복과 60MP 합성의 검증/디코드/준비/현상/픽셀을 분리 측정한다.
#[cfg(all(test, feature = "libraw"))]
#[test]
#[ignore = "release 원본 왕복·GPU·60MP 측정"]
fn source_roundtrip_probe() {
    use photo_core::{denoise::Denoise, edit::EditSpec};
    use photo_gpu::{DevelopPipeline, GpuContext};
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
    let pipeline = DevelopPipeline::new(&ctx);
    let mut cache = Cache::default();
    let mut baseline = std::collections::HashMap::new();
    let mut spec = EditSpec::neutral();
    spec.set_denoise(Denoise::new([0.4, 0.3, 0.6]).unwrap());
    let mut rounds = 0;
    let started = Instant::now();
    while rounds < 4 || started.elapsed().as_secs() < 60 {
        let name = if rounds % 2 == 0 {
            "Sony_A4_owner_sample.ARW"
        } else {
            "DJI_FC6310.DNG"
        };
        let path = root.join(name);
        let begin = Instant::now();
        let frame = cache.load(&path, name, |path| {
            use photo_raw::{LibRawFile, RawDecoder};
            let started = Instant::now();
            let mut file = LibRawFile::open(path).map_err(|e| e.to_string())?;
            let open_ms = started.elapsed().as_secs_f64() * 1000.;
            let started = Instant::now();
            let frame = file.unpack().map_err(|e| e.to_string())?;
            println!("source_decode name={name} file_open_ms={open_ms:.3} unpack_ms={:.3}; decoder read and parse overlap, OS cache uncontrolled", started.elapsed().as_secs_f64() * 1000.);
            Ok(frame)
        }).unwrap();
        let load_ms = begin.elapsed().as_secs_f64() * 1000.;
        let begin = Instant::now();
        let mut photo =
            crate::render::OpenPhoto::build(&ctx, &pipeline, path, frame, 1000).unwrap();
        let prepare_ms = begin.elapsed().as_secs_f64() * 1000.;
        let begin = Instant::now();
        photo.render(&ctx, &pipeline, &spec).unwrap();
        let develop_ms = begin.elapsed().as_secs_f64() * 1000.;
        let pixels = pipeline.read_frame(&ctx, &photo.targets).unwrap();
        let hash = Sha256::digest(pixels.concat()).to_vec();
        if let Some(expected) = baseline.get(name) {
            assert_eq!(&hash, expected);
        } else {
            baseline.insert(name, hash);
        }
        println!(
            "source_roundtrip round={rounds} name={name} scale={} active={}x{} load_ms={load_ms:.3} prepare_ms={prepare_ms:.3} develop_ms={develop_ms:.3} gpu_bytes={} {}",
            photo.plan.scale(),
            photo.frame.metadata.active_area.width,
            photo.frame.metadata.active_area.height,
            photo.targets.resident_byte_size(),
            cache.report()
        );
        #[cfg(target_os = "linux")]
        println!(
            "source_rss round={rounds} {}",
            std::fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .find(|line| line.starts_with("VmRSS:"))
                .unwrap()
        );
        rounds += 1;
    }
    assert!(cache.hits > 0);
    cache.clear();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("synthetic-60mp");
    std::fs::write(&path, b"synthetic sensor fixture; not RAW disk decode").unwrap();
    for round in 0..2 {
        let frame = cache
            .load(&path, "60mp", |_| {
                Ok(Arc::try_unwrap(crate::gpu_check::sample_frame(10000, 6000))
                    .ok()
                    .unwrap())
            })
            .unwrap();
        assert_eq!(sensor_bytes(&frame), 120_000_000);
        let begin = Instant::now();
        let mut photo =
            crate::render::OpenPhoto::build(&ctx, &pipeline, path.clone(), frame, 1000).unwrap();
        let prepare_ms = begin.elapsed().as_secs_f64() * 1000.;
        let begin = Instant::now();
        photo.render(&ctx, &pipeline, &spec).unwrap();
        let develop_ms = begin.elapsed().as_secs_f64() * 1000.;
        let pixels = pipeline.read_frame(&ctx, &photo.targets).unwrap();
        let hash = Sha256::digest(pixels.concat()).to_vec();
        if round == 0 {
            baseline.insert("60mp", hash);
        } else {
            assert_eq!(baseline["60mp"], hash);
        }
        println!(
            "source_60mp round={round} prepare_ms={prepare_ms:.3} develop_ms={develop_ms:.3} {}",
            cache.report()
        );
    }
    cache.clear();
    assert_eq!(cache.live_bytes(), 0);
}

/// 실제 라이브러리 명령의 왕복/수동 해제/종료에서 캐시가 연결되었는지 검사한다.
#[cfg(all(test, feature = "libraw"))]
#[test]
fn worker_revisit_and_manual_clear_use_session_cache() {
    use crate::library::{Command, Event, Worker};
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let worker = Worker::start(dir.path().join("catalog.sqlite"), Arc::new(|| {}));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let path = root.join("Sony_A4_owner_sample.ARW");
    assert!(path.is_file(), "실제 Sony 원본 필요");
    let mut frames = Vec::new();
    for round in 0..3 {
        if round == 2 {
            worker.request(Command::ClearSourceCache).unwrap();
        }
        worker
            .request(Command::Open {
                photo: None,
                path: path.clone(),
                save: None,
            })
            .unwrap();
        loop {
            match worker.events.recv_timeout(Duration::from_secs(30)).unwrap() {
                Event::Opened { frame, .. } => {
                    frames.push(frame);
                    break;
                }
                Event::Error { message, .. } | Event::OpenFailed { message, .. } => {
                    panic!("{message}")
                }
                _ => {}
            }
        }
    }
    assert!(Arc::ptr_eq(&frames[0], &frames[1]));
    assert!(!Arc::ptr_eq(&frames[0], &frames[2]));
    worker.request(Command::Shutdown(None)).unwrap();
    loop {
        match worker.events.recv_timeout(Duration::from_secs(30)).unwrap() {
            Event::Stopped => break,
            Event::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert_eq!(frames[0].data(), frames[2].data());
}

/// 실제 Sony 출력 시작 뒤 페이지 명령의 응답 시간을 측정한다. 완료 파일은 임시 폴더에만 쓴다.
#[cfg(all(test, feature = "libraw"))]
#[test]
#[ignore = "실제 Sony 출력 중 명령 응답성 측정"]
fn export_command_latency_probe() {
    use crate::library::{Command, Event, Worker};
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let worker = Worker::start(dir.path().join("catalog.sqlite"), Arc::new(|| {}));
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/test-raw/Sony_A4_owner_sample.ARW");
    worker
        .request(Command::Open {
            photo: None,
            path,
            save: None,
        })
        .unwrap();
    let photo = loop {
        match worker.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Opened { photo, .. } => break photo,
            Event::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    };
    let options = crate::export::Options {
        format: crate::export::Format::Png,
        ..Default::default()
    };
    let items = crate::export::items(vec![photo], dir.path(), &options).unwrap();
    let destination = items[0].destination.clone();
    let started = Instant::now();
    worker.request(Command::Export(items)).unwrap();
    loop {
        if matches!(
            worker.events.recv_timeout(Duration::from_secs(60)).unwrap(),
            Event::SourceCache(_)
        ) {
            break;
        }
    }
    let requested = Instant::now();
    let generation = worker.page(0, photo_catalog::Filter::default()).unwrap();
    let mut page_ms = None;
    let mut finished = false;
    while page_ms.is_none() || !finished {
        match worker.events.recv_timeout(Duration::from_secs(60)).unwrap() {
            Event::Page {
                generation: seen, ..
            } if seen == generation => page_ms = Some(requested.elapsed().as_secs_f64() * 1000.),
            Event::Export {
                finished: done,
                failed,
                ..
            } => {
                assert!(failed.is_empty());
                finished |= done;
            }
            Event::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert!(destination.is_file());
    println!(
        "export_command_latency page_ms={:.3} total_ms={:.3}; Sony full PNG; Linux worker response, not native window latency",
        page_ms.unwrap(),
        started.elapsed().as_secs_f64() * 1000.
    );
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(30)).unwrap(),
        Event::Stopped
    ) {}
}
