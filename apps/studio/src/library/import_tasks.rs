//! DB를 열지 않는 폴더 순회·RAW/XMP 준비 작업자. 채널과 writer chunk는 각각 32개다.
use super::*;

pub(super) enum Reply {
    Discovered(u32),
    Finished,
    Input(Result<Box<Prepared>, String>),
}

pub(super) struct Prepared {
    request: Registration,
    stamp: (u64, std::time::SystemTime),
}

/// 준비 전후의 파일 크기·수정 시각을 비교한다. 기존 등록의 크기·수정 시각 계약을 확장한다.
fn stamp(path: &Path) -> Result<(u64, std::time::SystemTime), String> {
    let value = fs::metadata(path).map_err(|e| e.to_string())?;
    Ok((value.len(), value.modified().map_err(|e| e.to_string())?))
}

impl Prepared {
    /// 디코더 없는 등록 회귀에 동일한 파일 stamp를 제공한다.
    #[cfg(test)]
    pub(super) fn fixture(path: &Path) -> Self {
        Self {
            request: Registration {
                path: path.into(),
                metadata: PhotoMetadata::default(),
                initial: None,
            },
            stamp: stamp(path).unwrap(),
        }
    }

    /// 헤더/XMP를 읽는 동안 원본이 교체되면 준비 입력을 거부한다.
    fn read(path: &Path) -> Result<Self, String> {
        let before = stamp(path)?;
        let request = import_request(path)?;
        if stamp(path)? != before {
            return Err("입력 준비 중 원본이 변경되었습니다.".into());
        }
        Ok(Self {
            request,
            stamp: before,
        })
    }

    /// 소비 시점에도 원본을 재대조하고 정본 등록은 writer에 넘긴다.
    pub(super) fn accept(self) -> Result<Registration, String> {
        let current = stamp(&self.request.path)
            .map_err(|error| format!("{}: {error}", self.request.path.display()))?;
        if current != self.stamp {
            return Err(format!(
                "{}: 입력 준비 뒤 원본이 변경되었습니다.",
                self.request.path.display()
            ));
        }
        Ok(self.request)
    }
}

pub(super) struct Task {
    receiver: Option<Receiver<Reply>>,
    cancel: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Task {
    /// 순회 소유권을 이동한다. 생산자는 채널이 가득 차면 추가 파일을 읽지 않는다.
    pub(super) fn start(walker: Scan) -> Self {
        Self::start_with(walker, Prepared::read)
    }

    /// 입력 함수를 주입해 느린 I/O·취소·채널 역압을 결정적으로 검증한다.
    pub(super) fn start_with(
        mut walker: Scan,
        prepare: impl Fn(&Path) -> Result<Prepared, String> + Send + 'static,
    ) -> Self {
        let (sender, receiver) = mpsc::sync_channel(REGISTER_CHUNK_LIMIT);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let handle = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let discovering = walker.discovering;
                let reply = match walker.next() {
                    Some(Ok(Some(path))) => Some(Reply::Input(
                        prepare(&path)
                            .map(Box::new)
                            .map_err(|e| format!("{}: {e}", path.display())),
                    )),
                    Some(Ok(None)) if discovering && !walker.discovering => {
                        Some(Reply::Discovered(walker.discovered))
                    }
                    Some(Ok(None)) => None,
                    Some(Err(error)) => Some(Reply::Input(Err(error))),
                    None => break,
                };
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(reply) = reply
                    && sender.send(reply).is_err()
                {
                    break;
                }
            }
            if !stop.load(Ordering::Relaxed) {
                let _ = sender.send(Reply::Finished);
            }
        });
        Self {
            receiver: Some(receiver),
            cancel,
            handle: Some(handle),
        }
    }

    /// writer는 수신을 기다리지 않고 다음 명령/이미지 작업으로 돌아간다.
    pub(super) fn poll(&self) -> Result<Reply, TryRecvError> {
        self.receiver.as_ref().unwrap().try_recv()
    }

    /// 취소는 대기 입력을 즉시 폐기한다. 활성 OS/디코더 호출의 반환은 비동기로 기다린다.
    pub(super) fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.receiver.take();
    }

    /// 취소 완료 공개는 활성 입력의 반환 이후에만 허용한다.
    pub(super) fn finished(&self) -> bool {
        self.handle.as_ref().unwrap().is_finished()
    }
}

impl Drop for Task {
    /// 채널을 먼저 닫아 생산자 send를 깨운 뒤 카탈로그 경계 전에 회수한다.
    fn drop(&mut self) {
        self.cancel();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// 디코더 없이 입력/채널 계약을 검사할 파일과 스캔을 만든다.
    fn fixture(count: usize) -> (tempfile::TempDir, Scan) {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..count {
            fs::write(dir.path().join(format!("{i}.ARW")), b"raw").unwrap();
        }
        let scan = super::super::tests::scan_for(dir.path());
        (dir, scan)
    }

    /// 메타데이터 준비를 대신하되 원본 교체 검증은 제품과 동일하게 유지한다.
    fn prepared(path: &Path) -> Result<Prepared, String> {
        Ok(Prepared {
            request: Registration {
                path: path.into(),
                metadata: PhotoMetadata::default(),
                initial: None,
            },
            stamp: stamp(path)?,
        })
    }

    /// 채널이 가득 차면 최대 32개와 활성 1개만 준비하며 drop은 send를 해제한다.
    #[test]
    fn bounded_production_and_drop_release_blocked_sender() {
        let (_dir, scan) = fixture(100);
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = reads.clone();
        let task = Task::start_with(scan, move |path| {
            count.fetch_add(1, Ordering::Relaxed);
            prepared(path)
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while reads.load(Ordering::Relaxed) < 32 && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_eq!(reads.load(Ordering::Relaxed), 32); // 발견 이벤트가 한 칸을 사용한다.
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(reads.load(Ordering::Relaxed), 32);
        drop(task);
    }

    /// 활성 입력은 취소 후 공개되지 않으며 회수 완료 전에는 완료 상태를 내지 않는다.
    #[test]
    fn cancel_discards_active_input_and_waits_for_return() {
        let (_dir, scan) = fixture(1);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let mut task = Task::start_with(scan, move |path| {
            entered_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            prepared(path)
        });
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        task.cancel();
        assert!(!task.finished());
        release_tx.send(()).unwrap();
        drop(task);
    }

    /// 준비 뒤 교체·오프라인 입력은 등록 전에 거부한다.
    #[test]
    fn changed_and_missing_inputs_are_rejected() {
        let (dir, _scan) = fixture(1);
        let path = dir.path().join("0.ARW");
        let input = prepared(&path).unwrap();
        fs::write(&path, b"replacement").unwrap();
        assert!(input.accept().is_err());
        let input = prepared(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(input.accept().unwrap_err().contains("0.ARW"));
    }

    /// 비정상 종료는 정상 완료 메시지를 내지 않아 writer가 재개 가능한 중단으로 처리한다.
    #[test]
    fn panicked_input_does_not_publish_successful_completion() {
        let (_dir, scan) = fixture(1);
        let task = Task::start_with(scan, |_| panic!("injected input panic"));
        assert!(matches!(
            task.receiver
                .as_ref()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap(),
            Reply::Discovered(1)
        ));
        assert!(matches!(
            task.receiver
                .as_ref()
                .unwrap()
                .recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        drop(task);
    }

    /// 파일 오류 뒤 정상 입력과 명시적 종료를 모두 전달한다.
    #[test]
    fn input_failure_is_isolated_and_completion_explicit() {
        let (_dir, scan) = fixture(3);
        let task = Task::start_with(scan, |path| {
            if path.file_name().unwrap() == "1.ARW" {
                Err("손상 RAW".into())
            } else {
                prepared(path)
            }
        });
        let mut counts = (0, 0);
        loop {
            match task
                .receiver
                .as_ref()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
            {
                Reply::Discovered(total) => assert_eq!(total, 3),
                Reply::Input(Ok(value)) => {
                    value.accept().unwrap();
                    counts.0 += 1;
                }
                Reply::Input(Err(_)) => counts.1 += 1,
                Reply::Finished => break,
            }
        }
        assert_eq!(counts, (2, 1));
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// 이벤트 대기를 제한해 작업자 정지·결과 누락을 테스트 실패로 만든다.
    #[cfg(feature = "libraw")]
    fn event(worker: &Worker) -> Event {
        worker.events.recv_timeout(Duration::from_secs(15)).unwrap()
    }

    /// 등록 직전 교체된 입력도 실패로 격리하고 정상 chunk와 체크포인트는 보존한다.
    #[test]
    fn replacement_while_waiting_for_chunk_is_not_registered() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let mut scan = Scan::new(catalog.start_import(dir.path()).unwrap()).unwrap();
        for index in 0..2 {
            let path = dir.path().join(format!("{index}.ARW"));
            fs::write(&path, b"raw").unwrap();
            scan.pending.push(Prepared::fixture(&path));
        }
        scan.processed = 2;
        fs::write(dir.path().join("0.ARW"), b"changed").unwrap();
        flush_import(&mut catalog, &mut scan).unwrap();
        assert_eq!((scan.imported, scan.failed), (1, 1));
        assert_eq!(catalog.count().unwrap(), 1);
        assert!(scan.last_error.unwrap().contains("변경"));
    }

    /// 5만 실제 작은 파일을 순회·32입력 채널·FULL 등록으로 처리하고 재시작한다.
    #[test]
    #[ignore = "5만 파일 생성과 FULL 등록을 측정하는 Linux 수동 검사"]
    fn import_fifty_thousand_files_probe() {
        let start = Instant::now();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("photos");
        fs::create_dir(&root).unwrap();
        for index in 0..50_000 {
            fs::write(root.join(format!("{index:05}.ARW")), b"synthetic raw input").unwrap();
        }
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let checkpoint = catalog.start_import(&root).unwrap();
        let mut writer = Scan::new(checkpoint.clone()).unwrap();
        let task = Task::start_with(Scan::new(checkpoint).unwrap(), |path| {
            Ok(Prepared::fixture(path))
        });
        let mut high_water = 0;
        loop {
            match task
                .receiver
                .as_ref()
                .unwrap()
                .recv_timeout(Duration::from_secs(15))
                .unwrap()
            {
                Reply::Discovered(total) => {
                    assert_eq!(total, 50_000);
                    writer.discovered = total;
                    writer.discovering = false;
                }
                Reply::Input(Ok(value)) => {
                    writer.processed += 1;
                    writer.pending.push(*value);
                    high_water = high_water.max(writer.pending.len());
                    if writer.pending.len() == REGISTER_CHUNK_LIMIT {
                        flush_import(&mut catalog, &mut writer).unwrap();
                    }
                }
                Reply::Input(Err(error)) => panic!("{error}"),
                Reply::Finished => break,
            }
        }
        flush_import(&mut catalog, &mut writer).unwrap();
        assert_eq!(
            (writer.imported, writer.failed, high_water),
            (50_000, 0, 32)
        );
        assert_eq!(catalog.pending_import().unwrap().unwrap().processed, 50_000);
        catalog.finish_import(&root).unwrap();
        drop(catalog);
        let catalog = Catalog::open(&db).unwrap();
        assert_eq!(catalog.count().unwrap(), 50_000);
        assert!(catalog.pending_import().unwrap().is_none());
        eprintln!(
            "IMPORT_50K seconds={:.3} writer_high_water={high_water} channel_limit=32 active_limit=1",
            start.elapsed().as_secs_f64()
        );
    }

    /// 실제 RAW 폴더에서 명령 응답·취소·재개·ID와 편집 보존을 한 worker로 확인한다.
    #[cfg(feature = "libraw")]
    #[test]
    #[ignore = "실제 로컬 RAW 코퍼스와 release 명령 응답 측정"]
    fn import_corpus_commands_cancel_resume_probe() {
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
        let names: Vec<_> = include_str!("../../../../assets/test-raw/manifest.toml")
            .lines()
            .filter_map(|line| line.strip_prefix("file = \"")?.strip_suffix('"'))
            .collect();
        assert_eq!(names.len(), 13);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("photos");
        fs::create_dir(&root).unwrap();
        let serial = Instant::now();
        for name in &names {
            import_request(&corpus.join(name)).unwrap();
        }
        eprintln!(
            "IMPORT_BASELINE serial_13_headers_xmp_ms={:.3}",
            serial.elapsed().as_secs_f64() * 1000.
        );
        for repeat in 0..3 {
            for name in &names {
                fs::hard_link(corpus.join(name), root.join(format!("{repeat}-{name}"))).unwrap();
            }
        }
        fs::write(root.join("broken.ARW"), b"invalid raw").unwrap();
        fs::write(
            root.join(format!("0-{}", names[0])).with_extension("xmp"),
            b"broken xmp",
        )
        .unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = register_source(
            &mut catalog,
            import_request(&root.join(format!("0-{}", names[0]))).unwrap(),
        )
        .unwrap();
        drop(catalog);
        let worker = Worker::start(db.clone(), Arc::new(|| {}));
        while !matches!(event(&worker), Event::Page { .. }) {}
        worker.request(Command::Import(root.clone())).unwrap();
        let mut canceled = false;
        loop {
            if let Event::Progress {
                imported,
                done,
                canceled: result,
                ..
            } = event(&worker)
            {
                if imported >= 32 && !canceled {
                    worker.cancel_import();
                    canceled = true;
                }
                if done {
                    assert!(result && canceled);
                    break;
                }
            }
        }
        let mut spec = photo.spec;
        spec.set_exposure_ev(1.25);
        worker
            .request(Command::Save(Save {
                journal: None,
                operation: None,
                photo: photo.clone(),
                spec,
                selection: photo.selection,
            }))
            .unwrap();
        let saved = loop {
            if let Event::Saved(value) = event(&worker) {
                break value;
            }
        };
        worker.request(Command::Import(root)).unwrap();
        let mut final_spec = saved.spec;
        final_spec.set_exposure_ev(1.5);
        let save_started = Instant::now();
        worker
            .request(Command::Save(Save {
                journal: None,
                operation: None,
                photo: saved.clone(),
                spec: final_spec,
                selection: saved.selection.clone(),
            }))
            .unwrap();
        let mut saved = saved;
        let mut save_ms = None;
        let mut page_start = None;
        let mut pages = 0;
        let mut max_ms = 0_f64;
        let (mut import_done, mut source_done, mut image_done, mut export_done) =
            (false, false, false, false);
        let mut export_overlap = false;
        let deadline = Instant::now() + Duration::from_secs(60);
        while !(import_done && source_done && image_done && export_done) {
            assert!(Instant::now() < deadline);
            if page_start.is_none() && !import_done {
                let started = Instant::now();
                let generation = worker.page(0, Filter::default()).unwrap();
                page_start = Some((generation, started));
            }
            match event(&worker) {
                Event::Saved(value) => {
                    assert!(!import_done);
                    save_ms = Some(save_started.elapsed().as_secs_f64() * 1000.);
                    saved = value;
                    worker
                        .request(Command::Open {
                            photo: None,
                            path: saved.path.clone(),
                            save: None,
                        })
                        .unwrap();
                    assert!(worker.thumbnail(saved.clone()));
                    let options = crate::export::Options {
                        long_edge: 640,
                        ..Default::default()
                    };
                    let items =
                        crate::export::items(vec![saved.clone()], dir.path(), &options).unwrap();
                    worker.request(Command::Export(items)).unwrap();
                }
                Event::Opened { photo, .. } => {
                    assert_eq!(photo.spec, final_spec);
                    source_done = true;
                }
                Event::Thumbnail { result, .. } => {
                    result.unwrap();
                    image_done = true;
                }
                Event::ExportResults(rows) => {
                    if !import_done
                        && rows
                            .iter()
                            .any(|row| row.status == crate::export_queue::Status::Running)
                    {
                        export_overlap = true;
                    }
                }
                Event::Export {
                    completed,
                    failed,
                    finished: true,
                    canceled,
                    ..
                } => {
                    assert_eq!((completed, failed.len(), canceled), (1, 0, 0));
                    export_done = true;
                }
                Event::Page { generation, .. } => {
                    if let Some((expected, started)) = page_start
                        && generation == expected
                    {
                        max_ms = max_ms.max(started.elapsed().as_secs_f64() * 1000.);
                        page_start = None;
                        pages += 1;
                    }
                }
                Event::Progress {
                    imported,
                    failed,
                    done: true,
                    canceled,
                    attempt,
                    ..
                } => {
                    assert_eq!((imported, failed, canceled, attempt), (39, 1, false, 2));
                    import_done = true;
                }
                Event::Error { message, .. } | Event::OpenFailed { message, .. } => {
                    panic!("{message}")
                }
                _ => {}
            }
        }
        assert!(export_overlap);
        eprintln!(
            "IMPORT_MIXED save_ms={:.3} source=true image=true export=true export_overlap=true",
            save_ms.unwrap()
        );
        worker.request(Command::Shutdown(None)).unwrap();
        while !matches!(event(&worker), Event::Stopped) {}
        let catalog = Catalog::open(&db).unwrap();
        assert_eq!(catalog.count().unwrap(), 39);
        let current = catalog.load(&photo.id).unwrap();
        assert_eq!(current.spec, saved.spec);
        assert_eq!(current.revision, saved.revision);
        assert!(catalog.pending_import().unwrap().is_none());
        assert!(pages > 0);
        eprintln!(
            "IMPORT_CORPUS kinds=13 inputs=40 registered=39 failures=1 resumed_attempt=2 page_responses={pages} max_page_ms={max_ms:.3}"
        );
    }
}
