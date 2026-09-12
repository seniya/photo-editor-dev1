//! 정본 DB 없이 파생 캐시와 GPU를 소유하는 단일 활성 이미지 작업자.
use super::*;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    thread::JoinHandle,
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

/// 한 작업만 보유하는 SQLite 연결과 세션 GPU. 활성 작업에 이동했다가 돌아온다.
struct Resources {
    cache: Option<Cache>,
    previews: Option<Cache>,
    renderer: super::super::render::ThumbnailRenderer,
}
impl Resources {
    /// 기존 파일명/키/예산을 그대로 사용한다.
    fn new(path: &Path) -> Self {
        let (cache, previews) = open_caches(path);
        Self {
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
    ) -> Result<(CachedImage, bool), String> {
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
        let hit = match cache.as_mut().map(|store| store.get(&key)) {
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
                let edited = (!photo.spec.is_neutral()).then_some(photo.spec);
                if edge == THUMB_EDGE {
                    thumbnail(&photo.path, edited)?
                } else {
                    image(&photo.path, edited, edge)?
                }
            }
        };
        if cancelled() {
            return Err("이미지 준비 취소".into());
        }
        let image = if edge == THUMB_EDGE {
            self.renderer.finish(thumb)?
        } else {
            self.renderer.finish_sized(thumb, edge)?
        };
        if cancelled() {
            return Err("이미지 준비 취소".into());
        }
        if before != super::super::source_worker::stamp(&photo.path)? {
            return Err("이미지 준비 중 원본이 변경되었습니다.".into());
        }
        if !cache_hit
            && let Some(store) = cache.as_mut()
            && let Err(error) = store.put(&key, &image)
        {
            eprintln!("파생 캐시 쓰기 실패 · 실행 중 비활성: {error}");
            *cache = None;
        }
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
        let kind = job.kind;
        let mut resources = self.resources.take().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let stop = self.stop.clone();
        let wake = self.wake.clone();
        #[cfg(test)]
        let before = self.before.take();
        let handle = std::thread::spawn(move || {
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
                resources.prepare(&job, &cancelled)
            }))
            .unwrap_or_else(|_| {
                // 패닉 이후 GPU 내부 상태를 다음 요청에서 재사용하지 않는다.
                resources.renderer = Default::default();
                Err("이미지 작업자가 비정상 종료했습니다. 다시 요청하세요.".into())
            });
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
        Some(reply)
    }
    /// 활성 배경 준비를 이전 실행과 구별한다.
    pub fn background_id(&self) -> Option<u64> {
        self.active.as_ref().and_then(|task| match task.kind {
            Kind::Background(id) => Some(id),
            _ => None,
        })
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
    pub thumbnails: VecDeque<ImageRequest>,
    pub preview: Option<ImageRequest>,
}
impl Pending {
    /// 현재 세대만 남기고 가시 요청을 워밍보다 앞에 둔다.
    pub fn receive(&mut self, thumbs: &Receiver<ImageRequest>, epochs: &ImageEpochs) {
        self.thumbnails
            .retain(|r| r.generation == epochs.thumbnails.load(Ordering::Relaxed));
        if self
            .preview
            .as_ref()
            .is_some_and(|r| r.generation != epochs.preview.load(Ordering::Relaxed))
        {
            self.preview = None;
        }
        // 수신 큐도 8개이므로 stale 입력 연속 도착으로 writer를 독점하지 않는다.
        for _ in 0..8 {
            if self.thumbnails.len() == 8 {
                break;
            }
            let Ok(request) = thumbs.try_recv() else {
                break;
            };
            if request.generation != epochs.thumbnails.load(Ordering::Relaxed) {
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
    }
    /// 프리뷰를 우선하고 그 다음 가시 썸네일·워밍 순서로 선택한다.
    pub fn next(&mut self) -> Option<Job> {
        self.preview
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
            })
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
}
