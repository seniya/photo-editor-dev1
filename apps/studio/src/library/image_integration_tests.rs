//! 전용 이미지 작업자와 실제 writer 명령 큐의 통합 경계.
use super::*;
use std::time::{Duration, Instant};

/// 실제 DB·파생 캐시에 작은 이미지를 채운다. 정본은 16장이고 RAW 성공은 가장하지 않는다.
fn seeded() -> (tempfile::TempDir, PathBuf, Vec<Photo>) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let (mut cache, mut previews) = open_caches(&db);
    let mut photos = Vec::new();
    for index in 0..16 {
        let path = dir.path().join(format!("photo{index:02}.ARW"));
        fs::write(&path, b"fixture").unwrap();
        let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
        cache
            .as_mut()
            .unwrap()
            .put(
                &CacheKey::for_photo(&photo).unwrap(),
                &CachedImage {
                    width: 1,
                    height: 1,
                    rgba: vec![1, 2, 3, 255],
                    camera: true,
                },
            )
            .unwrap();
        previews
            .as_mut()
            .unwrap()
            .put(
                &CacheKey::for_preview(&photo).unwrap(),
                &CachedImage {
                    width: 1,
                    height: 1,
                    rgba: vec![4, 5, 6, 255],
                    camera: true,
                },
            )
            .unwrap();
        photos.push(photo);
    }
    (dir, db, photos)
}

/// 연속 페이지 명령과 가시 요청이 있어도 전체 준비의 마지막 장과 완료 이벤트가 도착한다.
#[test]
fn continuous_commands_and_visible_requests_do_not_starve_preparation() {
    let (_dir, db, photos) = seeded();
    let worker = Worker::start(db.clone(), Arc::new(|| {}));
    assert!(matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Page { .. }
    ));
    worker.request(Command::Prepare).unwrap();
    let start = Instant::now();
    let mut pages = 0;
    let mut visible = 0;
    let mut progress = Vec::new();
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "전체 준비가 굶음: pages={pages}, visible={visible}"
        );
        for _ in 0..8 {
            let _ = worker.page(0, Filter::default());
        }
        for _ in 0..8 {
            worker.thumbnail(photos[0].clone());
        }
        match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Preparing {
                completed,
                failed,
                done,
                ..
            } => {
                assert_eq!(failed, 0);
                progress.push(completed);
                if done {
                    assert_eq!(completed, 16);
                    break;
                }
            }
            Event::Page { .. } => pages += 1,
            Event::Thumbnail { result, .. } => {
                result.unwrap();
                visible += 1;
            }
            Event::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert!(pages > 0 && visible >= 4);
    assert!(progress.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(progress.contains(&8));
    // 가시 대기 요청을 무효화하고 남은 제어 명령이 빠진 뒤 정상 종료한다.
    worker.invalidate_thumbnails();
    loop {
        if worker.request(Command::Shutdown(None)).is_ok() {
            break;
        }
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Stopped
    ) {}
    assert_eq!(Catalog::open(&db).unwrap().count().unwrap(), 16);
}

/// 취소 전 완료된 장만 집계하고 새 실행은 처음부터 독립적으로 끝낸다.
#[test]
fn preparation_cancel_then_restart_reaches_final_count() {
    let (_dir, db, _) = seeded();
    let worker = Worker::start(db, Arc::new(|| {}));
    worker.events.recv_timeout(Duration::from_secs(5)).unwrap();
    worker.request(Command::Prepare).unwrap();
    loop {
        if let Event::Preparing {
            completed: 8,
            done: false,
            ..
        } = worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        {
            break;
        }
    }
    worker.cancel_import();
    loop {
        if let Event::Preparing {
            completed,
            done: true,
            ..
        } = worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        {
            assert!((8..=16).contains(&completed));
            break;
        }
    }
    worker.request(Command::Prepare).unwrap();
    loop {
        if let Event::Preparing {
            completed,
            failed,
            done: true,
            ..
        } = worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        {
            assert_eq!((completed, failed), (16, 0));
            break;
        }
    }
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Stopped
    ) {}
}

/// 정본 복원 이후에는 새 카탈로그의 캐시만 사용하고 이전 세대 요청을 표시하지 않는다.
#[test]
fn catalog_restore_reopens_image_resources() {
    let (dir, db, photos) = seeded();
    let backup = dir.path().join("backup.sqlite");
    Catalog::open(&db).unwrap().backup(&backup).unwrap();
    let restored = dir.path().join("restored.sqlite");
    let worker = Worker::start(db, Arc::new(|| {}));
    worker.events.recv_timeout(Duration::from_secs(5)).unwrap();
    worker.thumbnail(photos[0].clone());
    worker
        .request(Command::Restore {
            source: backup,
            destination: restored.clone(),
        })
        .unwrap();
    loop {
        match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Restored(path) => {
                assert_eq!(path, restored);
                break;
            }
            Event::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    let generation = worker.preview(photos[0].clone()).unwrap();
    loop {
        match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Preview { request, result } if request.generation == generation => {
                // 새 프리뷰 캐시는 비어 있고 표본은 RAW가 아니므로 옛 캐시로 성공하면 안 된다.
                assert!(result.is_err());
                break;
            }
            Event::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Stopped
    ) {}
    assert_eq!(Catalog::open(&restored).unwrap().count().unwrap(), 16);
}

/// 지원13종과 Nikon HE 실패 복귀의 새 작업자 경로·재방문 캐시·센서 폴백·큰 프리뷰를 확인한다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "release 실제 RAW 이미지 작업자 코퍼스"]
fn image_worker_corpus_probe() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let mut names: Vec<_> = include_str!("../../../../assets/test-raw/manifest.toml")
        .lines()
        .filter_map(|line| line.strip_prefix("file = \"")?.strip_suffix('"'))
        .collect();
    assert_eq!(names.len(), 13);
    names.push("Sony_A4_owner_sample.ARW");
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let mut photos = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let path = dir.path().join(name);
        fs::copy(root.join(name), &path).unwrap();
        let mut photo = catalog.register(&path, &metadata(&path).unwrap()).unwrap();
        if index % 2 == 0 {
            photo.spec.set_exposure_ev(0.25);
        }
        photo = catalog
            .initialize_state(&photo.id, &photo.spec, &photo.selection, None, None)
            .unwrap();
        photos.push(photo);
    }
    drop(catalog);
    let worker = Worker::start(db, Arc::new(|| {}));
    worker.events.recv_timeout(Duration::from_secs(5)).unwrap();
    for (index, photo) in photos.into_iter().enumerate() {
        let unsupported = photo.path.file_name().unwrap() == "Nikon_Z8_high_efficiency.NEF";
        for revisit in [false, true] {
            assert!(worker.thumbnail(photo.clone()));
            loop {
                match worker.events.recv_timeout(Duration::from_secs(60)).unwrap() {
                    Event::Thumbnail {
                        id,
                        cache_hit,
                        result,
                        ..
                    } => {
                        assert_eq!(id, photo.id);
                        assert_eq!(cache_hit, revisit && !unsupported);
                        if unsupported {
                            assert!(result.unwrap_err().contains("지원하지 않는"));
                            break;
                        }
                        let image = result.unwrap();
                        assert!(image.width <= THUMB_EDGE && image.height <= THUMB_EDGE);
                        assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
                        if !photo.spec.is_neutral() {
                            assert!(!image.camera);
                        }
                        break;
                    }
                    Event::Error { message, .. } => panic!("{message}"),
                    _ => {}
                }
            }
        }
        let generation = worker.preview(photo.clone()).unwrap();
        loop {
            if let Event::Preview { request, result } =
                worker.events.recv_timeout(Duration::from_secs(60)).unwrap()
                && request.generation == generation
            {
                if unsupported {
                    assert!(result.unwrap_err().contains("지원하지 않는"));
                } else {
                    let image = result.unwrap();
                    assert!(image.width <= 1600 && image.height <= 1600);
                }
                break;
            }
        }
        println!(
            "image_corpus index={index} edited={} unsupported_expected={unsupported} routes_checked=true",
            !photo.spec.is_neutral()
        );
    }
    worker.page(0, Filter::default()).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Page { .. }
    ) {}
    let report = worker.command_report();
    assert!(report.contains("Hardware"), "{report}");
    println!("image_corpus_report {report}");
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Stopped
    ) {}
}

/// 알 수 없는 파생 파일이 있어도 실제 JPEG를 읽고 파일·정본을 덮어쓰지 않는다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "release 실제 RAW 캐시 비활성 폴백"]
fn image_worker_foreign_cache_fallback_probe() {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/test-raw/Sony_A4_owner_sample.ARW");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Sony.ARW");
    fs::copy(&source, &path).unwrap();
    let db = dir.path().join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let photo = catalog.register(&path, &metadata(&path).unwrap()).unwrap();
    drop(catalog);
    let cache_path = PathBuf::from(format!("{}.thumb-cache.sqlite", db.display()));
    fs::write(&cache_path, b"foreign file, preserve me").unwrap();
    let worker = Worker::start(db.clone(), Arc::new(|| {}));
    worker.events.recv_timeout(Duration::from_secs(5)).unwrap();
    for _ in 0..2 {
        assert!(worker.thumbnail(photo.clone()));
        loop {
            if let Event::Thumbnail {
                result, cache_hit, ..
            } = worker.events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                assert!(!cache_hit);
                assert!(result.unwrap().camera);
                break;
            }
        }
    }
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Stopped
    ) {}
    assert_eq!(fs::read(cache_path).unwrap(), b"foreign file, preserve me");
    assert_eq!(
        Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
        photo.spec
    );
}
