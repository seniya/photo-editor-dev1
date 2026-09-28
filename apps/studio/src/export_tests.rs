//! 실제 RAW를 직렬 출력 큐에 넣어 부분 실패·취소와 파일 생성을 확인한다.
use crate::{
    export,
    library::{Command, Event, Worker},
};
use photo_catalog::{Catalog, PhotoMetadata, Selection};
use photo_core::edit::EditSpec;
use std::{path::Path, sync::Arc, time::Duration};

/// 검사 실패 시에도 GPU 작업 스레드를 종료한 뒤 프로세스 자원을 해제한다.
struct WorkerGuard(Worker);
impl std::ops::Deref for WorkerGuard {
    type Target = Worker;
    /// 평소에는 실제 Worker API를 그대로 사용한다.
    fn deref(&self) -> &Worker {
        &self.0
    }
}
impl Drop for WorkerGuard {
    /// 패닉 중에도 결과 큐를 비워 작업 스레드의 종료 응답을 기다린다.
    fn drop(&mut self) {
        if self.0.request(Command::Shutdown(None)).is_ok() {
            while let Ok(event) = self.0.events.recv_timeout(Duration::from_secs(10)) {
                if matches!(event, Event::Stopped) {
                    break;
                }
            }
        }
    }
}

/// 보정 복사·재시작 뒤 두 사진을 출력하며 이름 충돌과 취소에서 파일을 보존한다.
#[test]
fn actual_raw_queue_continues_after_collision() {
    queue_case(export::Format::Png);
}

/// 같은 worker 큐의 TIFF 부분 실패와 취소도 기존 파일을 보존한다.
#[test]
fn tiff_raw_queue_continues_after_collision() {
    queue_case(export::Format::Tiff16);
}

/// JPEG와 다른 형식을 섞어 worker 스냅숏·충돌/취소 계약을 실행한다.
fn queue_case(second_format: export::Format) {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
    assert!(
        corpus.is_file(),
        "출력 통합 검사에 DJI 코퍼스가 필요합니다."
    );
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let raw = dir.path().join("테스트 RAW.DNG");
    std::fs::copy(corpus, &raw).unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let mut spec = EditSpec::neutral();
    spec.set_adjustments([0.4, -0.2, 0.1, 0.2, 0.9, 0.8, 5.0]);
    let photo = catalog
        .initialize_state(&photo.id, &spec, &Selection::default(), None, None)
        .unwrap();
    let second_raw = dir.path().join("두 번째 RAW.DNG");
    std::fs::copy(&raw, &second_raw).unwrap();
    let second = catalog
        .register(&second_raw, &PhotoMetadata::default())
        .unwrap();
    let second = catalog
        .initialize_state(
            &second.id,
            &EditSpec::neutral(),
            &Selection {
                rating: 5,
                ..Default::default()
            },
            None,
            None,
        )
        .unwrap();
    let copied = photo_core::copy_edits::CopyGroups::default().apply(&spec, &second.spec);
    let (saved, failed, _) = crate::library::batch_save(
        &mut catalog,
        vec![crate::library::Save {
            journal: None,
            operation: None,
            photo: second.clone(),
            spec: copied,
            selection: second.selection.clone(),
        }],
        false,
    );
    assert!(failed.is_empty());
    assert_eq!(saved[0].selection.rating, 5);
    drop(catalog);
    let catalog = Catalog::open(&db).unwrap();
    let photo = catalog.load(&photo.id).unwrap();
    let second = catalog.load(&second.id).unwrap();
    assert_eq!(photo.spec, spec);
    assert_eq!(second.spec, copied);
    assert_ne!(&spec.adjustments()[2..], &copied.adjustments()[2..]);
    drop(catalog);
    let options = export::Options {
        long_edge: 120,
        ..Default::default()
    };
    let mut items = export::items(vec![photo.clone()], dir.path(), &options).unwrap();
    let destination = items[0].destination.clone();
    let png_items = export::items(
        vec![second],
        dir.path(),
        &export::Options {
            format: second_format,
            ..options.clone()
        },
    )
    .unwrap();
    let png_destination = png_items[0].destination.clone();
    items.extend(png_items);
    let mut collision = items[0].clone();
    collision.destination = dir.path().join("보존.jpg");
    std::fs::write(&collision.destination, b"existing bytes").unwrap();
    items.insert(0, collision.clone());
    let worker = WorkerGuard(Worker::start(db, Arc::new(|| {})));
    worker.request(Command::Export(items)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        assert!(std::time::Instant::now() < deadline, "출력 큐 시간 초과");
        let event = match worker.events.recv_timeout(Duration::from_secs(10)) {
            Ok(event) => event,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(error) => panic!("출력 worker 연결 종료: {error}"),
        };
        match event {
            Event::Export {
                completed,
                total,
                failed,
                finished: true,
                canceled,
            } => {
                assert_eq!((completed, total, failed.len(), canceled), (3, 3, 1, 0));
                break;
            }
            Event::Error { message, .. } => panic!("작업 스레드 오류: {message}"),
            _ => {}
        }
    }
    assert_eq!(
        std::fs::read(&collision.destination).unwrap(),
        b"existing bytes"
    );
    let bytes = std::fs::read(destination).unwrap();
    let mut decoder = jpeg_decoder::Decoder::new(bytes.as_slice());
    decoder.read_info().unwrap();
    assert_eq!(
        (
            decoder.info().unwrap().width,
            decoder.info().unwrap().height
        ),
        (120, 60)
    );
    if second_format == export::Format::Png {
        let png = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(png_destination).unwrap(),
        ))
        .read_info()
        .unwrap();
        assert_eq!((png.info().width, png.info().height), (120, 80));
    } else {
        let mut tiff = tiff::decoder::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(png_destination).unwrap(),
        ))
        .unwrap();
        assert_eq!(tiff.dimensions().unwrap(), (120, 80));
        assert_eq!(tiff.colortype().unwrap(), tiff::ColorType::RGB(16));
    }
    // 이미 취소한 작업은 기존 성공 파일을 삭제하거나 새 파일을 공개하지 않는다.
    let cancel_options = export::Options {
        suffix: "_cancel".into(),
        format: second_format,
        ..options
    };
    let canceled = export::items(vec![photo], dir.path(), &cancel_options).unwrap();
    let destination = canceled[0].destination.clone();
    worker.request(Command::Export(canceled)).unwrap();
    worker.cancel_export();
    loop {
        match worker.events.recv_timeout(Duration::from_secs(10)).unwrap() {
            Event::Export { finished: true, .. } => break,
            Event::Error { message, .. } => panic!("취소 검사: {message}"),
            _ => {}
        }
    }
    assert!(!destination.exists());
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
        Event::Stopped
    ) {}
}

/// 실제 보정 히스토그램을 계산하고 사진/명세/세대가 지난 응답을 UI 상태에서 버린다.
#[test]
fn histogram_updates_and_discards_stale_results() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
    let frame = Arc::new(crate::decode(&path).unwrap());
    let ctx = photo_gpu::GpuContext::for_tests().expect("실제 GPU가 필요합니다.");
    let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
    let mut app = crate::App::new(None);
    app.photo = Some(
        crate::render::OpenPhoto::build(&ctx, &pipeline, path.clone(), frame.clone(), 512).unwrap(),
    );
    app.histogram_generation = 7;
    let dir = tempfile::tempdir().unwrap();
    let worker = WorkerGuard(Worker::start(
        dir.path().join("histogram.sqlite"),
        Arc::new(|| {}),
    ));
    let mut edited = EditSpec::neutral();
    edited.set_adjustments([0.5, -0.3, 0.1, 0.2, 0.9, 0.8, 5.0]);
    edited.set_exposure_ev(-1.0);
    app.spec = edited;
    let mut histograms = Vec::new();
    for spec in [EditSpec::neutral(), edited] {
        let started = std::time::Instant::now();
        worker
            .request(Command::Histogram {
                generation: 7,
                path: path.clone(),
                frame: frame.clone(),
                spec,
            })
            .unwrap();
        loop {
            let event = worker.events.recv_timeout(Duration::from_secs(10)).unwrap();
            if let Event::Histogram { result, sample, .. } = &event {
                let sample = sample.as_ref().expect("전체 구도 표본");
                assert!(sample.image.width <= 512 && sample.image.height <= 512);
                assert_eq!(
                    sample.image.rgba.len(),
                    (sample.image.width * sample.image.height * 4) as usize
                );
                let histogram = result.as_ref().unwrap().as_ref().clone();
                for bins in &histogram.bins {
                    assert_eq!(bins.iter().sum::<u32>() as usize, histogram.samples);
                }
                eprintln!(
                    "histogram update: {:.3}ms, {} samples",
                    started.elapsed().as_secs_f64() * 1000.0,
                    histogram.samples
                );
                histograms.push(histogram);
                app.receive(event);
                break;
            }
        }
        if spec != edited {
            assert!(app.photo.as_ref().unwrap().histogram.is_none());
        }
    }
    assert_ne!(histograms[0], histograms[1]);
    assert_eq!(
        app.photo.as_ref().unwrap().histogram.as_ref().unwrap().1,
        histograms[1]
    );
    app.histogram_pending = true;
    app.receive(Event::Histogram {
        sample: None,
        generation: 7,
        path: path.clone(),
        spec: edited,
        result: Err("GPU error".into()),
    });
    assert!(!app.histogram_pending);
    assert_eq!(app.histogram_error.as_deref(), Some("GPU error"));
    assert_eq!(
        app.photo.as_ref().unwrap().histogram.as_ref().unwrap().1,
        histograms[1]
    );
    for (generation, response_path) in [(6, path), (7, dir.path().join("different.DNG"))] {
        app.receive(Event::Histogram {
            sample: None,
            generation,
            path: response_path,
            spec: edited,
            result: Ok(Box::new(histograms[0].clone())),
        });
        assert_eq!(
            app.photo.as_ref().unwrap().histogram.as_ref().unwrap().1,
            histograms[1]
        );
    }
}

/// 같은 실제 RAW를 8회 보정·저장·출력·종료·재시작하고 따뜻한 반복의 RSS 증가를 제한한다.
#[test]
#[ignore = "로드맵 05 반복 자원 기준선: release에서 명시 실행"]
fn repeated_edit_export_restart_probe() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
    assert!(source.is_file(), "DJI 실제 RAW 코퍼스 필요");
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("반복 원본.DNG");
    std::fs::copy(source, &raw).unwrap();
    let original = std::fs::read(&raw).unwrap();
    let db = dir.path().join("repeat.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let id = photo.id;
    drop(catalog);
    let mut rss = Vec::new();
    let mut durations = Vec::new();
    for cycle in 0..8 {
        let started = std::time::Instant::now();
        let mut catalog = Catalog::open(&db).unwrap();
        let previous = catalog.load(&id).unwrap();
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(cycle as f32 / 8.0);
        spec.set_wb(0.2, -0.1);
        catalog
            .save(&id, previous.revision, &spec, &Selection::default())
            .unwrap();
        let photo = catalog.load(&id).unwrap();
        drop(catalog);
        let options = export::Options {
            long_edge: 320,
            suffix: format!("_{cycle}"),
            ..Default::default()
        };
        let items = export::items(vec![photo], dir.path(), &options).unwrap();
        let destination = items[0].destination.clone();
        let worker = WorkerGuard(Worker::start(db.clone(), Arc::new(|| {})));
        worker.request(Command::Export(items)).unwrap();
        loop {
            assert!(started.elapsed() < Duration::from_secs(60));
            match worker.events.recv_timeout(Duration::from_secs(10)).unwrap() {
                Event::Export {
                    completed,
                    total,
                    failed,
                    canceled,
                    finished: true,
                } => {
                    assert_eq!((completed, total, canceled), (1, 1, 0));
                    assert!(
                        failed.is_empty(),
                        "cycle {cycle}: {}",
                        failed.first().map(|(_, e)| e.as_str()).unwrap_or("")
                    );
                    break;
                }
                Event::Error { message, .. } | Event::OpenFailed { message, .. } => {
                    panic!("{message}")
                }
                _ => {}
            }
        }
        drop(worker); // 종료 응답은 XMP flush까지 포함한다.
        let stored = Catalog::open(&db).unwrap().load(&id).unwrap();
        assert_eq!(stored.spec, spec);
        assert_eq!(stored.sync_state, "synced");
        assert_eq!(
            photo_catalog::xmp::parse(&std::fs::read(raw.with_extension("xmp")).unwrap())
                .unwrap()
                .spec,
            spec
        );
        let mut decoder = jpeg_decoder::Decoder::new(std::fs::File::open(destination).unwrap());
        assert!(!decoder.decode().unwrap().is_empty());
        assert_eq!(decoder.info().unwrap().width, 320);
        let duration = started.elapsed().as_secs_f64() * 1000.0;
        durations.push(duration);
        if let Some(value) = current_rss_mib() {
            rss.push(value);
        }
        println!(
            "repeat cycle={cycle} elapsed_ms={duration:.3} rss_mib={:?}",
            rss.last()
        );
    }
    assert_eq!(std::fs::read(&raw).unwrap(), original);
    durations.sort_by(f64::total_cmp);
    println!("repeat cycles=8 p95_ms={:.3} rss_mib={rss:?}", durations[7]);
    if rss.len() == 8 {
        // 엔진 전체 예산과 별개인 DJI 8회 소량 작업 기준선. 측정 후 기준을 낮추지 않는다.
        assert!(
            rss.iter().all(|v| *v < 1024.0),
            "반복 후 RSS 1GiB 초과: {rss:?}"
        );
        assert!(
            rss[7] - rss[1] < 128.0,
            "따뜻한 반복 RSS 증가 128MiB 초과: {rss:?}"
        );
    }
}

/// Linux 현재 프로세스 RSS를 읽고 다른 OS에서는 미측정으로 남긴다.
pub(crate) fn current_rss_mib() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|line| line.starts_with("VmRSS:"))?
        .split_whitespace()
        .nth(1)?
        .parse::<f64>()
        .ok()
        .map(|kib| kib / 1024.0)
}

/// 별도 프로세스에서 지정 코퍼스의 디코더·현상·축소/인코더 시간과 예산을 기록한다.
#[test]
#[ignore = "로드맵 07 release 코퍼스 측정: PHOTO_EXPORT_PROBE/PHOTO_EXPORT_EDGE 지정"]
fn large_raw_export_probe() {
    let name = std::env::var("PHOTO_EXPORT_PROBE").expect("코퍼스 파일명 필요");
    let edge = std::env::var("PHOTO_EXPORT_EDGE").unwrap().parse().unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/test-raw")
        .join(&name);
    let start = std::time::Instant::now();
    let frame = match crate::decode(&path) {
        Ok(frame) => frame,
        Err(error) => {
            println!("probe name={name} decode_error={error}");
            return;
        }
    };
    let decode_ms = start.elapsed().as_secs_f64() * 1000.0;
    let a = frame.metadata.active_area;
    let sensor = frame.data().len() as u64 * 2;
    println!(
        "probe name={name} edge={edge} size={}x{} sensor_bytes={sensor} rgba_bytes={} old_budget_bytes={} decode_ms={decode_ms:.3} rss_mib={:?}",
        a.width,
        a.height,
        a.width as u64 * a.height as u64 * 4,
        sensor + a.width as u64 * a.height as u64 * 12,
        current_rss_mib()
    );
    let mut renderer = crate::render::ThumbnailRenderer::default();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let start = std::time::Instant::now();
    let pixels = match renderer.export(&frame, &EditSpec::neutral(), edge, &cancel) {
        Ok(pixels) => pixels,
        Err(error) => {
            println!("probe rejected={error}");
            return;
        }
    };
    println!(
        "probe render_ms={:.3} rss_mib={:?}",
        start.elapsed().as_secs_f64() * 1000.0,
        current_rss_mib()
    );
    drop(frame); // 실제 작업 큐처럼 인코딩 전에 센서 버퍼를 놓는다.
    let dir = tempfile::tempdir().unwrap();
    let start = std::time::Instant::now();
    let size = export::write(
        &dir.path().join("output.jpg"),
        pixels,
        &export::Options {
            long_edge: edge,
            ..Default::default()
        },
        &cancel,
    )
    .unwrap();
    println!(
        "probe output={}x{} resize_encode_ms={:.3} rss_mib={:?}",
        size.0,
        size.1,
        start.elapsed().as_secs_f64() * 1000.0,
        current_rss_mib()
    );
}

/// 실제 Sony/DJI에서 출력 중 저장·사진 왕복·취소·재시작을 60초 반복한다.
#[test]
#[ignore = "release 60초 혼합 작업·자원/원본 보존 측정"]
fn mixed_edit_export_cancel_restart_probe() {
    use sha2::{Digest, Sha256};
    use std::time::Instant;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("mixed.sqlite");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let names = ["Sony_A4_owner_sample.ARW", "DJI_FC6310.DNG"];
    let mut paths = Vec::new();
    let mut hashes = Vec::new();
    for name in names {
        let path = dir.path().join(name);
        std::fs::copy(root.join(name), &path).unwrap();
        hashes.push(Sha256::digest(std::fs::read(&path).unwrap()));
        paths.push(path);
    }
    let mut xmp_catalog = photo_catalog::Catalog::open(&db).unwrap();
    let mut xmp_ids = Vec::new();
    for index in 0..32 {
        let path = dir.path().join(format!("xmp-mixed-{index}.DNG"));
        std::fs::write(&path, format!("XMP scheduling fixture {index}")).unwrap();
        xmp_ids.push(xmp_catalog.register(&path, &Default::default()).unwrap().id);
    }
    drop(xmp_catalog);
    let mut xmp_rounds = 0;
    let worker = WorkerGuard(Worker::start(db.clone(), Arc::new(|| {})));
    let started = Instant::now();
    let mut rounds = 0;
    let mut latencies = Vec::new();
    let mut saved_versions = std::collections::HashMap::new();
    let mut cancellations = 0;
    let mut successes = 0;
    let mut source_cache = String::new();
    let mut image_successes = 0;
    let mut image_stale = 0;
    let mut image_overlap_requests = 0;
    let mut analysis_successes = 0;
    let mut analysis_overlap = 0;
    while rounds < 6 || started.elapsed() < Duration::from_secs(60) {
        worker
            .request(Command::Open {
                photo: None,
                path: paths[rounds % 2].clone(),
                save: None,
            })
            .unwrap();
        let photo = loop {
            match worker.events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Opened { photo, .. } => break photo,
                Event::Error { message, .. } | Event::OpenFailed { message, .. } => {
                    panic!("{message}")
                }
                _ => {}
            }
        };
        // 활성 이미지 렌더 관측 또는 실제 완료를 기다려 단순 대기 요청만 혼합으로 세지 않는다.
        assert!(worker.thumbnail(photo.clone()));
        let preview_generation = worker.preview(photo.clone()).unwrap();
        let mut thumbnail_done = false;
        let mut preview_done = false;
        let mut fresh_image_done = false;
        let image_wait = Instant::now();
        loop {
            let image_report = worker.command_report();
            if image_report.contains("image_workload active=1")
                && image_report.contains("phase=render")
            {
                image_overlap_requests += 1;
                break;
            }
            match worker.events.try_recv() {
                Ok(Event::Thumbnail { result, .. }) => {
                    result.unwrap();
                    thumbnail_done = true;
                    image_successes += 1;
                }
                Ok(Event::Preview { request, result })
                    if request.generation == preview_generation =>
                {
                    result.unwrap();
                    preview_done = true;
                    image_successes += 1;
                }
                Ok(Event::Error { message, .. } | Event::OpenFailed { message, .. }) => {
                    panic!("{message}")
                }
                _ => {}
            }
            if thumbnail_done && preview_done {
                break;
            }
            assert!(image_wait.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(1));
        }
        let options = export::Options {
            format: [
                export::Format::Png,
                export::Format::Jpeg,
                export::Format::Tiff16,
            ][rounds % 3],
            long_edge: if rounds == 0 { 0 } else { 640 },
            suffix: format!("_round_{rounds}"),
            ..Default::default()
        };
        let items = export::items(vec![photo.clone()], dir.path(), &options).unwrap();
        let destination = items[0].destination.clone();
        let catalog = photo_catalog::Catalog::open(&db).unwrap();
        let sources = catalog.xmp_rebuild_sources(Some(&xmp_ids)).unwrap();
        for source in &sources {
            let path = source.photo.path.with_extension("xmp");
            if path.exists() {
                std::fs::remove_file(path).unwrap();
            }
        }
        let mut review = crate::xmp_rebuild::inventory(sources, &|| false).unwrap();
        for row in &mut review.rows {
            row.included = true;
        }
        worker.request(Command::XmpRebuildApply(review)).unwrap();
        let mut xmp_done = false;
        worker.request(Command::Export(items.clone())).unwrap();
        loop {
            match worker.events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Thumbnail { result, .. } => {
                    result.unwrap();
                    thumbnail_done = true;
                    image_successes += 1;
                }
                Event::Preview { request, result } if request.generation == preview_generation => {
                    result.unwrap();
                    preview_done = true;
                    image_successes += 1;
                }
                Event::ExportResults(rows)
                    if rows
                        .iter()
                        .any(|row| row.status == crate::export_queue::Status::Running) =>
                {
                    break;
                }
                Event::XmpRebuildApplied(result) => {
                    let outcome = result.unwrap();
                    assert_eq!(
                        outcome
                            .review
                            .rows
                            .iter()
                            .filter(|r| r.status == crate::xmp_rebuild::RowStatus::Rebuilt)
                            .count(),
                        32
                    );
                    xmp_done = true;
                }
                Event::Error { message, .. } | Event::OpenFailed { message, .. } => {
                    panic!("{message}")
                }
                _ => {}
            }
        }
        let mut spec = photo.spec;
        spec.set_exposure_ev(if rounds % 2 == 0 { 0.7 } else { -0.3 });
        let save_requested = Instant::now();
        worker
            .request(Command::Save(crate::library::Save {
                journal: None,
                operation: None,
                photo: photo.clone(),
                spec,
                selection: photo.selection.clone(),
            }))
            .unwrap();
        if rounds % 4 == 0 {
            worker
                .request(Command::Open {
                    photo: None,
                    path: paths[rounds % 2].clone(),
                    save: None,
                })
                .unwrap();
            worker.request(Command::CancelOpen).unwrap();
        }
        worker
            .request(Command::Open {
                photo: None,
                path: paths[(rounds + 1) % 2].clone(),
                save: None,
            })
            .unwrap();
        let cancel = rounds % 3 == 2;
        if cancel {
            worker.cancel_export();
        }
        // 중복 요청은 기존 큐의 취소를 해제하지 않는다.
        assert!(worker.request(Command::Export(items)).is_err());
        let page_generation = worker.page(0, photo_catalog::Filter::default()).unwrap();
        let mut paged = false;
        let mut saved = false;
        let mut opened = false;
        let mut finished = false;
        let mut analysis_done = false;
        let mut canceled_count = 0;
        let mut workload = String::new();
        while !saved
            || !opened
            || !finished
            || !thumbnail_done
            || !preview_done
            || !paged
            || !fresh_image_done
            || !analysis_done
            || !xmp_done
        {
            match worker.events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Page { generation, .. } if generation == page_generation => paged = true,
                Event::Thumbnail {
                    revision, result, ..
                } => {
                    match result {
                        Ok(_) => image_successes += 1,
                        Err(error) => {
                            assert_eq!(revision, photo.revision, "새 정본 이미지 실패: {error}");
                            assert!(error.contains("편집 또는 원본 연결"), "{error}");
                            image_stale += 1;
                        }
                    }
                    if revision == photo.revision {
                        thumbnail_done = true;
                    } else {
                        assert_eq!(revision, photo.revision + 1);
                        fresh_image_done = true;
                    }
                }
                Event::Preview { request, result } if request.generation == preview_generation => {
                    match result {
                        Ok(_) => image_successes += 1,
                        Err(error) => {
                            assert!(error.contains("편집 또는 원본 연결"), "{error}");
                            image_stale += 1;
                        }
                    }
                    preview_done = true;
                }
                Event::Saved(photo) => {
                    assert_eq!(photo.spec, spec);
                    assert!(worker.thumbnail(photo.clone()));
                    saved_versions.insert(photo.id.as_str().to_owned(), photo.clone());
                    latencies.push(save_requested.elapsed().as_secs_f64() * 1000.);
                    if rounds == 0 {
                        assert!(
                            !finished,
                            "저장 응답은 원본 PNG 출력 완료를 기다리지 않아야 한다"
                        );
                    }
                    saved = true;
                }
                Event::Opened {
                    photo: other,
                    frame,
                    ..
                } => {
                    assert_ne!(other.id, photo.id);
                    worker
                        .request(Command::Histogram {
                            generation: rounds as u64 + 1,
                            path: other.path.clone(),
                            frame,
                            spec: other.spec,
                        })
                        .unwrap();
                    opened = true;
                }
                Event::Histogram {
                    generation, result, ..
                } if generation == rounds as u64 + 1 => {
                    assert!(result.unwrap().samples > 0);
                    analysis_done = true;
                    analysis_successes += 1;
                    analysis_overlap += usize::from(!finished);
                }
                Event::Workload(report) => workload = report,
                Event::SourceCache(report) => source_cache = report,
                Event::Export {
                    finished: done,
                    failed,
                    canceled,
                    ..
                } => {
                    assert!(
                        failed.is_empty(),
                        "혼합 출력 오류: {}",
                        failed
                            .first()
                            .map(|(_, error)| error.as_str())
                            .unwrap_or("")
                    );
                    finished |= done;
                    if done {
                        canceled_count = canceled;
                    }
                }
                Event::XmpRebuildApplied(result) => {
                    let outcome = result.unwrap();
                    assert_eq!(
                        outcome
                            .review
                            .rows
                            .iter()
                            .filter(|r| r.status == crate::xmp_rebuild::RowStatus::Rebuilt)
                            .count(),
                        32
                    );
                    xmp_done = true;
                }
                Event::Error { message, .. } | Event::OpenFailed { message, .. } => {
                    panic!("{message}")
                }
                _ => {}
            }
        }
        xmp_rounds += usize::from(xmp_done);
        assert!(canceled_count <= 1);
        assert_eq!(destination.is_file(), canceled_count == 0);
        cancellations += canceled_count;
        successes += usize::from(canceled_count == 0);
        assert!(workload.contains("export_sensor_reserved_bytes=0"));
        assert!(workload.contains("running=0"));
        if canceled_count == 0 {
            assert!(
                workload.contains("Hardware"),
                "실제 하드웨어 GPU에서만 혼합 측정을 인정: {workload}"
            );
        }
        println!(
            "mixed round={rounds} save_ms={:.3} {workload} {source_cache}",
            latencies.last().unwrap()
        );
        #[cfg(target_os = "linux")]
        println!(
            "mixed_rss round={rounds} {}",
            std::fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .find(|line| line.starts_with("VmRSS:"))
                .unwrap()
        );
        rounds += 1;
    }
    assert_eq!(xmp_rounds, rounds);
    println!("mixed_xmp rounds={xmp_rounds} rows_per_round=32");
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(60)).unwrap(),
        Event::Stopped
    ) {}
    println!("mixed_commands {}", worker.command_report());
    println!(
        "mixed_images succeeded={image_successes} stale={image_stale} export_requested_after_image_active={image_overlap_requests}"
    );
    println!(
        "mixed_analysis succeeded={analysis_successes} completed_before_export={analysis_overlap}"
    );
    assert_eq!(analysis_successes, rounds);
    assert!(analysis_overlap > 0);
    assert!(
        worker
            .command_report()
            .lines()
            .any(|line| line.starts_with("analysis_last_gpu=") && line.contains("Hardware"))
    );
    assert!(image_overlap_requests > 0);
    assert!(image_successes >= rounds);
    assert!(
        worker
            .command_report()
            .lines()
            .any(|line| line.starts_with("image_gpu=") && line.contains("Hardware"))
    );
    assert_eq!(image_successes + image_stale, rounds * 3);
    let catalog = Catalog::open(&db).unwrap();
    for photo in saved_versions.values() {
        let reopened = catalog.load(&photo.id).unwrap();
        assert_eq!(reopened.spec, photo.spec);
        assert_eq!(reopened.revision, photo.revision);
    }
    for (path, hash) in paths.iter().zip(hashes) {
        assert_eq!(Sha256::digest(std::fs::read(path).unwrap()), hash);
    }
    assert!(cancellations > 0 && successes > 0);
    latencies.sort_by(f64::total_cmp);
    println!(
        "mixed_summary rounds={rounds} cancellations={cancellations} successes={successes} elapsed_s={:.3} save_p95_ms={:.3}; Linux worker CPU elapsed, not Windows input latency",
        started.elapsed().as_secs_f64(),
        latencies[(latencies.len() - 1) * 95 / 100]
    );
}

/// 출력 중 정상 종료는 작업자가 반환한 뒤에만 완료되며 재실행 DB의 보정을 유지한다.
#[test]
fn shutdown_during_export_joins_and_preserves_saved_edit() {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
    let raw = dir.path().join("shutdown.DNG");
    std::fs::copy(source, &raw).unwrap();
    let db = dir.path().join("catalog.sqlite");
    let worker = WorkerGuard(Worker::start(db.clone(), Arc::new(|| {})));
    worker
        .request(Command::Open {
            photo: None,
            path: raw,
            save: None,
        })
        .unwrap();
    let photo = loop {
        match worker.events.recv_timeout(Duration::from_secs(30)).unwrap() {
            Event::Opened { photo, .. } => break photo,
            Event::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    };
    let items = export::items(
        vec![photo.clone()],
        dir.path(),
        &export::Options {
            format: export::Format::Png,
            ..Default::default()
        },
    )
    .unwrap();
    let destination = items[0].destination.clone();
    worker.request(Command::Export(items)).unwrap();
    loop {
        if let Event::ExportResults(rows) =
            worker.events.recv_timeout(Duration::from_secs(30)).unwrap()
            && rows
                .iter()
                .any(|row| row.status == crate::export_queue::Status::Running)
        {
            break;
        }
    }
    let mut spec = photo.spec;
    spec.set_exposure_ev(0.6);
    worker
        .request(Command::Shutdown(Some(crate::library::Save {
            journal: None,
            operation: None,
            photo: photo.clone(),
            spec,
            selection: photo.selection.clone(),
        })))
        .unwrap();
    loop {
        match worker.events.recv_timeout(Duration::from_secs(30)).unwrap() {
            Event::Stopped => break,
            Event::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert!(!destination.exists());
    assert_eq!(
        Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
        spec
    );
}

/// 대상 조정(TAT): 주황 사진을 누르고 끌면 그 색 밴드의 채도만 움직이고, 떼면 끝난다(E4).
/// 끄는 동안 값은 누른 순간의 편집에 더해지므로 같은 거리는 같은 결과다.
#[test]
fn targeted_adjustment_moves_bands_under_the_pointer() {
    use crate::{Action, TatInput};
    use photo_core::tat::Target;
    let ctx = photo_gpu::GpuContext::for_tests().expect("실제 GPU가 필요합니다.");
    let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orange.jpg");
    let rgb: Vec<u8> = (0..32 * 32).flat_map(|_| [230u8, 130, 30]).collect();
    jpeg_encoder::Encoder::new_file(&path, 100)
        .unwrap()
        .encode(&rgb, 32, 32, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let frame = Arc::new(crate::decode(&path).unwrap());
    let mut app = crate::App::new(None);
    app.photo = Some(crate::render::OpenPhoto::build(&ctx, &pipeline, path, frame, 256).unwrap());
    app.handle(Action::Tat(TatInput::Start(Target::Saturation, [0.5, 0.5])));
    assert!(app.tat.is_some());
    app.handle(Action::Tat(TatInput::Drag(-0.5)));
    let once = app.spec;
    let moved: f32 = once.hsl().iter().map(|b| b[1]).sum::<f32>()
        + once
            .extension()
            .get(photo_core::extension::Slot::OrangeSaturation);
    assert!(moved < -0.2, "주황 계열 채도가 내려간다: {:?}", once.hsl());
    assert_eq!(once.hsl()[4], [0.0; 3], "파랑 밴드는 그대로");
    app.handle(Action::Tat(TatInput::Drag(-0.5)));
    assert_eq!(app.spec, once, "같은 거리는 같은 값");
    app.handle(Action::Tat(TatInput::End));
    assert!(app.tat.is_none());
}

/// 범위 마스크 색 스포이트: 사진의 한 점을 고르면 그 마스크의 범위가 그 색상의 색 범위가 된다(E6).
#[test]
fn range_color_pick_sets_mask_hue() {
    use crate::Action;
    use photo_core::mask_locals::Range;
    let ctx = photo_gpu::GpuContext::for_tests().expect("실제 GPU가 필요합니다.");
    let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blue.jpg");
    let rgb: Vec<u8> = (0..32 * 32).flat_map(|_| [30u8, 60, 200]).collect();
    jpeg_encoder::Encoder::new_file(&path, 100)
        .unwrap()
        .encode(&rgb, 32, 32, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let frame = Arc::new(crate::decode(&path).unwrap());
    let mut app = crate::App::new(None);
    app.photo = Some(crate::render::OpenPhoto::build(&ctx, &pipeline, path, frame, 256).unwrap());
    app.handle(Action::PickRangeColor(1, [0.5, 0.5]));
    let range = app.spec.mask_locals().range(1);
    assert_eq!(range.kind, Range::Color);
    let blue = photo_core::tat::hue_turns([0.012, 0.045, 0.58]).unwrap();
    let mut d = range.hue - blue;
    d -= d.round();
    assert!(d.abs() < 0.05, "{} vs {blue}", range.hue);
}

/// 점 제거는 열린 사진의 화면 현상에도 들어간다: 점을 더하면 센서를 다시 올려 먼지가 사라진다(E7).
#[test]
fn spot_removal_reaches_open_photo_render() {
    use photo_core::spots::{Spot, Spots};
    let ctx = photo_gpu::GpuContext::for_tests().expect("실제 GPU가 필요합니다.");
    let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dust.jpg");
    let rgb: Vec<u8> = (0..64 * 64)
        .flat_map(|i| {
            let (x, y) = (i % 64, i / 64);
            if (x - 20i32).pow(2) + (y - 32i32).pow(2) <= 9 {
                [250u8; 3]
            } else {
                [90u8; 3]
            }
        })
        .collect();
    jpeg_encoder::Encoder::new_file(&path, 100)
        .unwrap()
        .encode(&rgb, 64, 64, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let frame = Arc::new(crate::decode(&path).unwrap());
    let mut photo = crate::render::OpenPhoto::build(&ctx, &pipeline, path, frame, 64).unwrap();
    let center = |photo: &crate::render::OpenPhoto| {
        let tiles = pipeline.read_frame(&ctx, &photo.targets).unwrap();
        let w = photo.plan.out_width();
        let (x, y) = (20 * w / 64, 32 * photo.plan.out_height() / 64);
        let mut full = vec![0u8; (w * photo.plan.out_height() * 4) as usize];
        for (tile, data) in photo.plan.tiles().iter().zip(&tiles) {
            for row in 0..tile.height {
                let src = (row * tile.width * 4) as usize;
                let dst = (((tile.y + row) * w + tile.x) * 4) as usize;
                full[dst..dst + (tile.width * 4) as usize]
                    .copy_from_slice(&data[src..src + (tile.width * 4) as usize]);
            }
        }
        full[((y * w + x) * 4) as usize]
    };
    photo.render(&ctx, &pipeline, &EditSpec::neutral()).unwrap();
    assert!(center(&photo) > 200, "먼지");
    let mut spec = EditSpec::neutral();
    let mut spot = Spot::new([20.5 / 64.0, 32.5 / 64.0], 6.0 / 64.0, 1.0);
    spot.source = [44.0 / 64.0, 32.5 / 64.0];
    spec.set_spots(Spots::from_list(&[spot]).unwrap());
    photo.render(&ctx, &pipeline, &spec).unwrap();
    assert!(center(&photo) < 120, "먼지가 사라진다: {}", center(&photo));
}
