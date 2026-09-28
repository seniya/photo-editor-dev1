//! 정본 DB 없이 파생 캐시와 GPU를 소유하는 단일 활성 이미지 작업자.
use super::*;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    thread::JoinHandle,
    time::Instant,
};

/// 배경 준비는 실행 식별자로 늦은 집계를 격리한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Thumbnail,
    Preview,
    Background(u64),
}

/// 사진 명세와 표시 세대를 실행 동안 고정한다.
pub(super) struct Job {
    pub request: ImageRequest,
    pub kind: Kind,
}
impl Job {
    /// 표시 대상에 맞는 폐기 세대만 검사한다.
    pub fn current(&self, epochs: &ImageEpochs) -> bool {
        match self.kind {
            Kind::Thumbnail => self.request.generation == epochs.thumbnails.load(Ordering::Relaxed),
            Kind::Preview => self.request.generation == epochs.preview.load(Ordering::Relaxed),
            Kind::Background(_) => true,
        }
    }
}

/// 실제 센서 페이로드와 완료 단계 시간을 기록한다. RAW 내부 scratch는 포함하지 않는다.
#[derive(Default)]
struct Trace {
    phase: &'static str,
    sensor_bytes: u64,
    peak_sensor_bytes: u64,
    result_bytes: usize,
    task_ms: f64,
    read_ms: f64,
    render_ms: f64,
    write_ms: f64,
}

/// 한 작업만 보유하는 SQLite 연결과 세션 GPU. 활성 작업에 이동했다가 돌아온다.
struct Resources {
    #[cfg(test)]
    after_read: Option<Box<dyn FnOnce() + Send>>,
    cache: Option<Cache>,
    previews: Option<Cache>,
    renderer: super::super::render::ThumbnailRenderer,
}
impl Resources {
    /// 기존 파일명/키/예산을 그대로 사용한다.
    fn new(path: &Path) -> Self {
        let (cache, previews) = open_caches(path);
        Self {
            #[cfg(test)]
            after_read: None,
            cache,
            previews,
            renderer: Default::default(),
        }
    }

    /// 파일 I/O와 렌더를 수행하되 정본 카탈로그에 접근하지 않는다.
    fn prepare(
        &mut self,
        job: &Job,
        cancelled: &dyn Fn() -> bool,
        trace: &std::sync::Mutex<Trace>,
    ) -> Result<(CachedImage, bool), String> {
        let read_start = Instant::now();
        trace.lock().unwrap().phase = "cache/RAW read";
        let photo = &job.request.photo;
        let before = super::super::source_worker::stamp(&photo.path)?;
        let edge = if job.kind == Kind::Preview {
            photo_catalog::cache::PREVIEW_EDGE
        } else {
            THUMB_EDGE
        };
        let cache = if job.kind == Kind::Preview {
            &mut self.previews
        } else {
            &mut self.cache
        };
        let key = if edge == THUMB_EDGE {
            CacheKey::for_photo(photo)
        } else {
            CacheKey::for_preview(photo)
        }
        .map_err(|e| e.to_string())?;
        if cancelled() {
            return Err("이미지 준비 취소".into());
        }
        // 보정 전 보기(G1)의 중립 현상은 카메라 미리 보기와 같은 캐시 키를 쓰므로 캐시를 거친다.
        let bypass = job.request.render && photo.spec.is_neutral();
        let hit = match cache
            .as_mut()
            .filter(|_| !bypass)
            .map(|store| store.get(&key))
        {
            Some(Ok(image)) => image,
            Some(Err(error)) => {
                eprintln!("파생 캐시 읽기 실패 · 실행 중 비활성: {error}");
                *cache = None;
                None
            }
            None => None,
        };
        let cache_hit = hit.is_some();
        let thumb = match hit {
            Some(image) => Thumb::Cached(image),
            None => {
                let edited = (job.request.render || !photo.spec.is_neutral()).then_some(photo.spec);
                #[cfg(feature = "libraw")]
                {
                    super::image_cancelable(&photo.path, edited, edge, cancelled)?
                }
                #[cfg(not(feature = "libraw"))]
                {
                    image(&photo.path, edited, edge)?
                }
            }
        };
        if cancelled() {
            return Err("이미지 준비 취소".into());
        }
        {
            let mut trace = trace.lock().unwrap();
            trace.read_ms = read_start.elapsed().as_secs_f64() * 1000.;
            trace.sensor_bytes = match &thumb {
                Thumb::Sensor { frame, .. } => std::mem::size_of_val(frame.data()) as u64,
                _ => 0,
            };
            trace.peak_sensor_bytes = trace.sensor_bytes;
            trace.phase = "render";
        }
        #[cfg(test)]
        if let Some(after_read) = self.after_read.take() {
            after_read();
        }
        let render_start = Instant::now();
        let image = if edge == THUMB_EDGE {
            self.renderer.finish(thumb)?
        } else {
            self.renderer.finish_sized(thumb, edge)?
        };
        {
            let mut trace = trace.lock().unwrap();
            trace.sensor_bytes = 0;
            trace.render_ms = render_start.elapsed().as_secs_f64() * 1000.;
            trace.phase = "source check/cache write";
        }
        let write_start = Instant::now();
        if cancelled() {
            return Err("이미지 준비 취소".into());
        }
        if before != super::super::source_worker::stamp(&photo.path)? {
            return Err("이미지 준비 중 원본이 변경되었습니다.".into());
        }
        if !cache_hit
            && !bypass
            && let Some(store) = cache.as_mut()
            && let Err(error) = store.put(&key, &image)
        {
            eprintln!("파생 캐시 쓰기 실패 · 실행 중 비활성: {error}");
            *cache = None;
        }
        trace.lock().unwrap().write_ms = write_start.elapsed().as_secs_f64() * 1000.;
        Ok((image, cache_hit))
    }
}

/// 완성된 작은 픽셀만 writer에 전달한다.
pub(super) struct Reply {
    pub job: Job,
    pub result: Result<(CachedImage, bool), String>,
}

/// 결과를 채널에 넣지 않으므로 UI 이벤트가 가득 차도 join이 막히지 않는다.
struct Active {
    kind: Kind,
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<(Resources, Reply)>,
}

/// 활성 작업 한 개와 회수 가능한 자원만 가진다. 대기 요청은 writer가 제한한다.
pub(super) struct Worker {
    trace: Arc<std::sync::Mutex<Trace>>,
    submitted: u64,
    completed: u64,
    failed: u64,
    cancelled: u64,
    discarded: u64,
    #[cfg(test)]
    before: Option<Box<dyn FnOnce() + Send>>,
    resources: Option<Resources>,
    active: Option<Active>,
    stop: Arc<AtomicBool>,
    wake: Arc<dyn Fn() + Send + Sync>,
}
impl Worker {
    /// 카탈로그별 파생 파일을 열고 활성 작업 없이 시작한다.
    pub fn new(path: &Path, stop: Arc<AtomicBool>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            trace: Default::default(),
            submitted: 0,
            completed: 0,
            failed: 0,
            cancelled: 0,
            discarded: 0,
            #[cfg(test)]
            before: None,
            resources: Some(Resources::new(path)),
            active: None,
            stop,
            wake,
        }
    }
    /// 실제 작업 중에는 캐시 소유권이 이동해도 가용성을 잃지 않는다.
    pub fn cache_available(&self) -> bool {
        self.resources.as_ref().is_none_or(|r| r.cache.is_some())
    }
    /// 새 작업 시작 가능 여부이며 완료됐어도 회수 전에는 활성이다.
    pub fn busy(&self) -> bool {
        self.active.is_some()
    }
    /// 한 번에 한 이미지만 처리하며 캐시와 GPU를 소유권 이동으로 직렬화한다.
    pub fn start(&mut self, job: Job, epoch: Arc<AtomicU64>) {
        assert!(!self.busy());
        self.submitted = self.submitted.saturating_add(1);
        *self.trace.lock().unwrap() = Trace::default();
        let trace = self.trace.clone();
        let kind = job.kind;
        let mut resources = self.resources.take().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let stop = self.stop.clone();
        let wake = self.wake.clone();
        #[cfg(test)]
        let before = self.before.take();
        let handle = crate::spawn(move || {
            let start = Instant::now();
            let generation = job.request.generation;
            let cancelled = || {
                flag.load(Ordering::Relaxed)
                    || stop.load(Ordering::Relaxed)
                    || (!matches!(job.kind, Kind::Background(_))
                        && epoch.load(Ordering::Relaxed) != generation)
            };
            let result = catch_unwind(AssertUnwindSafe(|| {
                #[cfg(test)]
                if let Some(before) = before {
                    before();
                }
                resources.prepare(&job, &cancelled, &trace)
            }))
            .unwrap_or_else(|_| {
                // 패닉 이후 GPU 내부 상태를 다음 요청에서 재사용하지 않는다.
                resources.renderer = Default::default();
                Err("이미지 작업자가 비정상 종료했습니다. 다시 요청하세요.".into())
            });
            {
                let mut trace = trace.lock().unwrap();
                trace.sensor_bytes = 0;
                trace.result_bytes = result
                    .as_ref()
                    .map(|(image, _)| image.rgba.len())
                    .unwrap_or(0);
                trace.task_ms = start.elapsed().as_secs_f64() * 1000.;
                trace.phase = "ready";
            }
            wake();
            (resources, Reply { job, result })
        });
        self.active = Some(Active {
            kind,
            cancel,
            handle,
        });
    }
    /// 완료된 작업만 join하여 writer의 제어 명령을 기다리게 하지 않는다.
    pub fn poll(&mut self) -> Option<Reply> {
        if !self
            .active
            .as_ref()
            .is_some_and(|task| task.handle.is_finished())
        {
            return None;
        }
        let task = self.active.take().unwrap();
        let (resources, reply) = task
            .handle
            .join()
            .expect("이미지 작업 패닉은 작업 내부에서 회수");
        self.resources = Some(resources);
        self.trace.lock().unwrap().result_bytes = 0;
        match &reply.result {
            Ok(_) => self.completed = self.completed.saturating_add(1),
            Err(error) if error.contains("취소") => {
                self.cancelled = self.cancelled.saturating_add(1)
            }
            Err(_) => self.failed = self.failed.saturating_add(1),
        }
        Some(reply)
    }
    /// 활성 배경 준비를 이전 실행과 구별한다.
    pub fn background_id(&self) -> Option<u64> {
        self.active.as_ref().and_then(|task| match task.kind {
            Kind::Background(id) => Some(id),
            _ => None,
        })
    }
    /// 완료됐지만 현재 세대/정본에 연결하지 못한 결과를 별도 집계한다.
    pub fn discard(&mut self) {
        self.discarded = self.discarded.saturating_add(1);
    }

    /// 경로 없이 작업 슬롯·단계 시간·논리 자원을 공개한다. 전체 RSS/VRAM 합계를 만들지 않는다.
    pub fn report(&self, pending: &Pending, source_bytes: u64, export_active: bool) -> String {
        let trace = self.trace.lock().unwrap();
        let kind = self
            .active
            .as_ref()
            .map(|task| match task.kind {
                Kind::Thumbnail => "thumbnail",
                Kind::Preview => "large_preview",
                Kind::Background(_) => "background",
            })
            .unwrap_or("idle");
        format!(
            "image_workload active={} kind={kind} phase={} pending_thumb={}/8 pending_preview={}/1 submitted={} prepared={} failed={} cancelled={} discarded={} stale_pending={} task_ms={:.3} read_ms={:.3} render_ms={:.3} write_ms={:.3}\nimage_sensor_bytes={} last_peak_sensor_bytes={} image_result_bytes={} image_gpu_plan_ceiling_bytes=536870912 source_live_or_reserved_bytes={} export_active={} ; RAW read sensor payload unknown until decode returns; excludes decoder scratch/driver/RSS; display textures and source/export are separate\nimage_gpu={}",
            u8::from(self.busy()),
            trace.phase,
            pending.thumbnails.len(),
            u8::from(pending.preview.is_some()),
            self.submitted,
            self.completed,
            self.failed,
            self.cancelled,
            self.discarded,
            pending.discarded,
            trace.task_ms,
            trace.read_ms,
            trace.render_ms,
            trace.write_ms,
            trace.sensor_bytes,
            trace.peak_sensor_bytes,
            trace.result_bytes,
            source_bytes,
            u8::from(export_active),
            self.resources
                .as_ref()
                .map(|r| r.renderer.environment())
                .unwrap_or_else(|| "active task owns session GPU".into()),
        )
    }
    /// 취소는 단계 사이에 반영하며 단일 LibRaw/GPU 호출을 강제 종료하지 않는다.
    pub fn cancel(&self) {
        if let Some(task) = &self.active {
            task.cancel.store(true, Ordering::Relaxed);
        }
    }
    /// 카탈로그 전환과 종료 전에 결과를 버리고 자원을 회수한다.
    pub fn reset(&mut self) {
        self.cancel();
        if let Some(task) = self.active.take() {
            let (resources, _) = task
                .handle
                .join()
                .expect("이미지 작업 패닉은 작업 내부에서 회수");
            self.resources = Some(resources);
            self.discard();
            self.trace.lock().unwrap().result_bytes = 0;
        }
    }
}
impl Drop for Worker {
    /// 외부 종료 플래그 또는 채널 해제 경로에서도 작업을 남기지 않는다.
    fn drop(&mut self) {
        self.reset();
    }
}

/// 현재 DB 편집과 연결을 재확인하며 늦은 픽셀은 새 카드에 연결하지 않는다.
pub(super) fn validate(catalog: &mut Catalog, photo: &Photo) -> Result<(), String> {
    let current = catalog.load(&photo.id).map_err(|e| e.to_string())?;
    if current.path != photo.path
        || current.revision != photo.revision
        || current.spec != photo.spec
    {
        return Err(
            "사진의 편집 또는 원본 연결이 변경되었습니다. 이미지를 다시 요청하세요.".into(),
        );
    }
    validate_source(catalog, &current)
}

/// 가시 썸네일 최대 8개와 큰 프리뷰 최신 1개만 writer에 보관한다.
#[derive(Default)]
pub(super) struct Pending {
    discarded: u64,
    foreground_streak: u8,
    pub thumbnails: VecDeque<ImageRequest>,
    pub preview: Option<ImageRequest>,
}
impl Pending {
    /// 현재 세대만 남기고 가시 요청을 워밍보다 앞에 둔다.
    pub fn receive(&mut self, thumbs: &Receiver<ImageRequest>, epochs: &ImageEpochs) -> bool {
        let previous_discarded = self.discarded;
        let mut received = false;
        let before = self.thumbnails.len();
        self.thumbnails
            .retain(|r| r.generation == epochs.thumbnails.load(Ordering::Relaxed));
        self.discarded = self
            .discarded
            .saturating_add((before - self.thumbnails.len()) as u64);
        if self
            .preview
            .as_ref()
            .is_some_and(|r| r.generation != epochs.preview.load(Ordering::Relaxed))
        {
            self.preview = None;
            self.discarded = self.discarded.saturating_add(1);
        }
        // 수신 큐도 8개이므로 stale 입력 연속 도착으로 writer를 독점하지 않는다.
        for _ in 0..8 {
            if self.thumbnails.len() == 8 {
                break;
            }
            let Ok(request) = thumbs.try_recv() else {
                break;
            };
            received = true;
            if request.generation != epochs.thumbnails.load(Ordering::Relaxed) {
                self.discarded = self.discarded.saturating_add(1);
                continue;
            }
            if request.deliver {
                let index = self
                    .thumbnails
                    .iter()
                    .position(|r| !r.deliver)
                    .unwrap_or(self.thumbnails.len());
                self.thumbnails.insert(index, request);
            } else {
                self.thumbnails.push_back(request);
            }
        }
        received || self.discarded != previous_discarded
    }
    /// 최신 큰 프리뷰 하나로 교체하고 폐기 수를 기록한다.
    pub fn preview(&mut self, request: ImageRequest) {
        if self.preview.replace(request).is_some() {
            self.discarded = self.discarded.saturating_add(1);
        }
    }

    /// 프리뷰를 우선하고 그 다음 가시 썸네일·워밍 순서로 선택한다.
    pub fn next(&mut self) -> Option<Job> {
        let job = self
            .preview
            .take()
            .map(|request| Job {
                request,
                kind: Kind::Preview,
            })
            .or_else(|| {
                self.thumbnails.pop_front().map(|request| Job {
                    request,
                    kind: Kind::Thumbnail,
                })
            });
        if job.is_some() {
            self.foreground_streak = self.foreground_streak.saturating_add(1).min(4);
        }
        job
    }

    /// 가시 작업 네 개 뒤에는 한 장의 배경 준비에 차례를 준다. 시간 상한은 아니다.
    pub fn background_turn(&self, preparation: &Option<Preparation>) -> bool {
        self.foreground_streak >= 4
            && preparation
                .as_ref()
                .is_some_and(|job| !job.verifying && !job.waiting)
    }

    /// 배경 한 장을 시도한 뒤 새 가시 요청의 우선권을 회복한다.
    pub fn background_started(&mut self) {
        self.foreground_streak = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// 실제 파생 캐시를 채워 디코더 없이 스케줄러와 회수 경계를 검증한다.
    fn fixture() -> (tempfile::TempDir, PathBuf, Photo, Worker) {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("fixture.ARW");
        fs::write(&raw, b"not a RAW").unwrap();
        let db = dir.path().join("catalog.sqlite");
        let photo = Catalog::open(&db)
            .unwrap()
            .register(&raw, &PhotoMetadata::default())
            .unwrap();
        let mut worker = Worker::new(&db, Arc::new(AtomicBool::new(false)), Arc::new(|| {}));
        let resources = worker.resources.as_mut().unwrap();
        let image = CachedImage {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
            camera: true,
        };
        resources
            .cache
            .as_mut()
            .unwrap()
            .put(&CacheKey::for_photo(&photo).unwrap(), &image)
            .unwrap();
        resources
            .previews
            .as_mut()
            .unwrap()
            .put(&CacheKey::for_preview(&photo).unwrap(), &image)
            .unwrap();
        (dir, db, photo, worker)
    }
    /// 같은 사진의 서로 다른 세대와 작업 종류를 만든다.
    fn job(photo: &Photo, generation: u64, kind: Kind) -> Job {
        Job {
            request: ImageRequest {
                photo: photo.clone(),
                generation,
                deliver: true,
                render: false,
            },
            kind,
        }
    }
    /// 타임아웃이 있는 회수로 실패 시 테스트가 영구 정지하지 않는다.
    fn complete(worker: &mut Worker) -> Reply {
        let start = Instant::now();
        loop {
            if let Some(reply) = worker.poll() {
                return reply;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    /// 디코더 진입 직전 멈춰서 활성 작업과 DB 제어가 실제로 겹치도록 한다.
    fn block(worker: &mut Worker) -> (Receiver<()>, SyncSender<()>) {
        let (entered_tx, entered) = mpsc::sync_channel(1);
        let (release, released) = mpsc::sync_channel(1);
        worker.before = Some(Box::new(move || {
            entered_tx.send(()).unwrap();
            released.recv_timeout(Duration::from_secs(5)).unwrap();
        }));
        (entered, release)
    }

    /// 작업이 막혀 있어도 목록·정본 저장이 완료되며 늦은 이전 revision은 거절한다.
    #[test]
    fn blocked_image_allows_page_save_and_rejects_old_revision() {
        let (_dir, db, photo, mut worker) = fixture();
        let (entered, release) = block(&mut worker);
        worker.start(job(&photo, 0, Kind::Thumbnail), Arc::new(AtomicU64::new(0)));
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        assert_eq!(catalog.list(0, PAGE_SIZE).unwrap().len(), 1);
        let mut spec = photo.spec;
        spec.set_exposure_ev(0.5);
        let saved = save_edit(
            &mut catalog,
            Save {
                journal: None,
                operation: None,
                photo: photo.clone(),
                spec,
                selection: photo.selection.clone(),
            },
        )
        .unwrap();
        assert!(worker.busy());
        release.send(()).unwrap();
        let reply = complete(&mut worker);
        assert!(reply.result.unwrap().1);
        assert!(validate(&mut catalog, &reply.job.request.photo).is_err());
        assert_eq!(catalog.load(&photo.id).unwrap().revision, saved.revision);
    }

    /// 캐시 hit도 닫힌 큰 프리뷰 세대에서는 공개할 수 없다.
    /// 보정 전 보기의 중립 현상(`render`)은 카메라 미리 보기 캐시를 쓰지 않는다(G1).
    #[test]
    fn render_request_bypasses_camera_cache() {
        let (_dir, _db, photo, mut worker) = fixture();
        let epoch = Arc::new(AtomicU64::new(1));
        worker.start(job(&photo, 1, Kind::Preview), epoch.clone());
        assert!(complete(&mut worker).result.unwrap().1, "일반 요청은 캐시");
        let mut render = job(&photo, 1, Kind::Preview);
        render.request.render = true;
        worker.start(render, epoch);
        let result = complete(&mut worker).result;
        assert!(!matches!(result, Ok((_, true))), "캐시를 쓰지 않는다");
    }

    #[test]
    fn closing_preview_cancels_blocked_cache_hit() {
        let (_dir, _db, photo, mut worker) = fixture();
        let epoch = Arc::new(AtomicU64::new(1));
        let (entered, release) = block(&mut worker);
        worker.start(job(&photo, 1, Kind::Preview), epoch.clone());
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        epoch.store(2, Ordering::Relaxed);
        release.send(()).unwrap();
        assert!(complete(&mut worker).result.unwrap_err().contains("취소"));
        worker.start(job(&photo, 2, Kind::Preview), epoch);
        assert!(complete(&mut worker).result.unwrap().1);
    }

    /// 잘못된 worker 작업이 패닉나도 캐시와 활성 슬롯을 회수하여 다음 요청을 처리한다.
    #[test]
    fn panic_is_recovered_and_next_request_uses_cache() {
        let (_dir, _db, photo, mut worker) = fixture();
        worker.before = Some(Box::new(|| panic!("controlled image panic")));
        worker.start(job(&photo, 0, Kind::Thumbnail), Arc::new(AtomicU64::new(0)));
        assert!(complete(&mut worker).result.unwrap_err().contains("비정상"));
        worker.start(job(&photo, 0, Kind::Thumbnail), Arc::new(AtomicU64::new(0)));
        assert!(complete(&mut worker).result.unwrap().1);
    }

    /// 종료는 채널 결과 소비 없이 join하고 결과와 활성 작업을 남기지 않는다.
    #[test]
    fn reset_joins_and_discards_unconsumed_result() {
        let (_dir, _db, photo, mut worker) = fixture();
        worker.start(job(&photo, 0, Kind::Thumbnail), Arc::new(AtomicU64::new(0)));
        worker.reset();
        assert!(!worker.busy());
        assert!(worker.poll().is_none());
        assert!(worker.cache_available());
    }

    /// 현재 원본이 없어지면 캐시가 있어도 표시하지 않고 정본 사진은 보존한다.
    #[test]
    fn missing_source_rejects_cached_pixels_and_marks_offline() {
        let (_dir, db, photo, mut worker) = fixture();
        fs::remove_file(&photo.path).unwrap();
        worker.start(job(&photo, 0, Kind::Thumbnail), Arc::new(AtomicU64::new(0)));
        assert!(complete(&mut worker).result.is_err());
        let mut catalog = Catalog::open(&db).unwrap();
        assert!(validate(&mut catalog, &photo).is_err());
        assert!(!catalog.load(&photo.id).unwrap().online);
        assert_eq!(catalog.count().unwrap(), 1);
    }

    /// 최신 가시 요청은 워밍보다 앞서며 두 단계 대기 큐가 각각 8개를 넘지 않는다.
    #[test]
    fn pending_is_bounded_visible_first_and_drops_stale_generations() {
        let (_dir, _db, photo, _worker) = fixture();
        let (tx, rx) = mpsc::sync_channel(8);
        let epochs = ImageEpochs::default();
        let mut pending = Pending::default();
        let mut warm = job(&photo, 0, Kind::Thumbnail).request;
        warm.deliver = false;
        tx.send(warm).unwrap();
        tx.send(job(&photo, 0, Kind::Thumbnail).request).unwrap();
        pending.receive(&rx, &epochs);
        assert!(pending.next().unwrap().request.deliver);
        assert!(!pending.next().unwrap().request.deliver);
        for _ in 0..8 {
            tx.try_send(job(&photo, 0, Kind::Thumbnail).request)
                .unwrap();
        }
        pending.receive(&rx, &epochs);
        for _ in 0..8 {
            tx.try_send(job(&photo, 0, Kind::Thumbnail).request)
                .unwrap();
        }
        assert!(
            tx.try_send(job(&photo, 0, Kind::Thumbnail).request)
                .is_err()
        );
        pending.receive(&rx, &epochs);
        assert_eq!(pending.thumbnails.len(), 8);
        epochs.thumbnails.store(1, Ordering::Relaxed);
        pending.receive(&rx, &epochs);
        assert!(pending.next().is_none());
    }
    /// 원본을 읽은 뒤 파일이 교체되면 작은 캐시 픽셀도 공개하지 않는다.
    #[test]
    fn source_changed_after_cache_read_cannot_publish() {
        let (_dir, _db, photo, mut worker) = fixture();
        let path = photo.path.clone();
        worker.resources.as_mut().unwrap().after_read = Some(Box::new(move || {
            fs::write(path, b"changed original content").unwrap();
        }));
        worker.start(job(&photo, 0, Kind::Thumbnail), Arc::new(AtomicU64::new(0)));
        assert!(
            complete(&mut worker)
                .result
                .unwrap_err()
                .contains("원본이 변경")
        );
    }

    /// 재연결은 같은 ID/편집이어도 이전 위치에서 만든 픽셀을 받지 않는다.
    #[test]
    fn relink_during_image_work_rejects_old_path() {
        let (dir, db, photo, mut worker) = fixture();
        let mut catalog = Catalog::open(&db).unwrap();
        catalog.verify_source(&photo.id, || false).unwrap();
        let (entered, release) = block(&mut worker);
        worker.start(job(&photo, 0, Kind::Thumbnail), Arc::new(AtomicU64::new(0)));
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let candidate = dir.path().join("relinked.ARW");
        fs::copy(&photo.path, &candidate).unwrap();
        let relinked = catalog
            .relink(&photo.id, &photo.path, &candidate, || false)
            .unwrap();
        release.send(()).unwrap();
        assert!(complete(&mut worker).result.is_ok());
        assert!(validate(&mut catalog, &photo).is_err());
        assert_eq!(catalog.load(&photo.id).unwrap().path, relinked.path);
    }

    /// 이전 준비가 활성인 동안 새 준비를 시작해도 늦은 완료를 새 집계에 더하지 않는다.
    #[test]
    fn background_restart_isolates_late_completion() {
        let (_dir, _db, photo, mut worker) = fixture();
        let old = Preparation::new(1);
        let (entered, release) = block(&mut worker);
        worker.start(
            job(&photo, 0, Kind::Background(old.id)),
            Arc::new(AtomicU64::new(0)),
        );
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut current = Preparation::new(1);
        worker.cancel();
        release.send(()).unwrap();
        let reply = complete(&mut worker);
        assert!(reply.result.is_err());
        assert!(!current.accept(old.id, &photo, reply.result.map(|_| ())));
        assert_eq!(
            (current.completed, current.failed, current.waiting),
            (0, 0, false)
        );
        worker.start(
            job(&photo, 0, Kind::Background(current.id)),
            Arc::new(AtomicU64::new(0)),
        );
        let reply = complete(&mut worker);
        assert!(current.accept(current.id, &photo, reply.result.map(|_| ())));
        assert_eq!((current.completed, current.failed), (1, 0));
    }

    /// 연속 가시 작업 네 개 뒤 배경 차례가 생기고 한 장 시도 뒤 우선권이 돌아온다.
    #[test]
    fn foreground_burst_gives_background_a_turn() {
        let (_dir, _db, photo, _worker) = fixture();
        let preparation = Some(Preparation::new(10));
        let mut pending = Pending::default();
        for _ in 0..4 {
            assert!(!pending.background_turn(&preparation));
            pending.preview(job(&photo, 0, Kind::Preview).request);
            assert!(pending.next().is_some());
        }
        assert!(pending.background_turn(&preparation));
        pending.background_started();
        assert!(!pending.background_turn(&preparation));
    }

    /// 진단은 완료 픽셀 회수 후 상주 0과 재사용 장치 상태를 구분하고 경로를 포함하지 않는다.
    #[test]
    fn diagnostics_separate_payloads_and_bound_replacement_counts() {
        let (_dir, _db, photo, mut worker) = fixture();
        let mut pending = Pending::default();
        for generation in 0..100 {
            pending.preview(job(&photo, generation, Kind::Preview).request);
        }
        assert_eq!(pending.preview.as_ref().unwrap().generation, 99);
        worker.start(job(&photo, 0, Kind::Thumbnail), Arc::new(AtomicU64::new(0)));
        complete(&mut worker).result.unwrap();
        let report = worker.report(&pending, 1234, true);
        assert!(report.contains("active=0"));
        assert!(report.contains("image_sensor_bytes=0"));
        assert!(report.contains("image_result_bytes=0"));
        assert!(report.contains("source_live_or_reserved_bytes=1234 export_active=1"));
        assert!(report.contains("stale_pending=99"));
        assert!(!report.contains(photo.path.to_str().unwrap()));
    }

    /// 형식을 알 수 없는 파생 파일은 덮어쓰지 않고 정본 DB와 다음 제어를 보존한다.
    #[test]
    fn invalid_cache_does_not_modify_canonical_catalog() {
        let (dir, db, photo, worker) = fixture();
        drop(worker);
        let path = PathBuf::from(format!("{}.thumb-cache.sqlite", db.display()));
        fs::write(&path, b"unrecognized cache bytes").unwrap();
        let worker = Worker::new(&db, Arc::new(AtomicBool::new(false)), Arc::new(|| {}));
        assert!(!worker.cache_available());
        let mut catalog = Catalog::open(&db).unwrap();
        let mut spec = photo.spec;
        spec.set_exposure_ev(1.0);
        save_edit(
            &mut catalog,
            Save {
                journal: None,
                operation: None,
                photo: photo.clone(),
                spec,
                selection: photo.selection.clone(),
            },
        )
        .unwrap();
        assert_eq!(catalog.load(&photo.id).unwrap().spec, spec);
        assert_eq!(fs::read(path).unwrap(), b"unrecognized cache bytes");
        assert!(dir.path().exists());
    }
}
