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
            if let Event::Histogram { result, .. } = &event {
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
    for (generation, response_path) in [(6, path), (7, dir.path().join("different.DNG"))] {
        app.receive(Event::Histogram {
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
                Event::Error { message, .. } => panic!("{message}"),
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
