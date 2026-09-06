//! UI 현상 디바이스와 썸네일 작업 디바이스의 실제 코퍼스 동시 실행 회귀.
use super::*;
use std::time::Duration;
#[cfg(feature = "libraw")]
use std::{path::Path, time::Instant};

/// 50MP 사진을 계속 현상하는 동안 별도 작업 스레드가 CR3/3FR을 완성하고 캐시에 저장한다.
#[cfg(feature = "libraw")]
#[test]
fn background_sensor_thumbnail_while_developing() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let source = corpus.join("Sony_A1_lossless_compressed.ARW");
    if !source.is_file()
        || ["Canon_EOS_R5m2_CRAW.CR3", "Hasselblad_CFV-50c.3FR"]
            .iter()
            .any(|name| !corpus.join(name).is_file())
    {
        eprintln!("SKIP: 동시 GPU 코퍼스 없음");
        return;
    }
    let Some(ctx) = GpuContext::for_tests() else {
        return;
    };
    let pipeline = DevelopPipeline::new(&ctx);
    let frame = decode(&source).unwrap();
    let mut current = OpenPhoto::build(&ctx, &pipeline, source, Arc::new(frame), 3840).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let mut catalog = photo_catalog::Catalog::open(&db).unwrap();
    let mut photos = Vec::new();
    for name in ["Canon_EOS_R5m2_CRAW.CR3", "Hasselblad_CFV-50c.3FR"] {
        let path = dir.path().join(name);
        std::fs::copy(corpus.join(name), &path).unwrap();
        let photo = catalog
            .register(&path, &photo_catalog::PhotoMetadata::default())
            .unwrap();
        let photo = catalog
            .initialize_edit(&photo.id, &EditSpec::neutral(), None, None)
            .unwrap();
        photos.push(photo);
    }
    drop(catalog);
    let worker = library::Worker::start(db.clone(), Arc::new(|| {}));
    assert!(matches!(
        worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
        library::Event::Page { .. }
    ));
    let mut render_times = Vec::new();
    for photo in &photos {
        let start = Instant::now();
        assert!(worker.thumbnail(photo.clone()));
        let image = loop {
            current
                .render(&ctx, &pipeline, &EditSpec::neutral())
                .unwrap();
            render_times.push(current.last_render_ms);
            match worker.events.try_recv() {
                Ok(library::Event::Thumbnail {
                    id,
                    revision,
                    result,
                    ..
                }) => {
                    assert_eq!(id, photo.id);
                    assert_eq!(revision, photo.revision);
                    break result.unwrap();
                }
                Ok(_) => panic!("예상하지 않은 작업 응답"),
                Err(std::sync::mpsc::TryRecvError::Empty) => assert!(
                    start.elapsed() < Duration::from_secs(60),
                    "썸네일 완료 시간 초과"
                ),
                Err(error) => panic!("작업 스레드 종료: {error}"),
            }
        };
        assert!(!image.camera);
        assert!(image.width <= 256 && image.height <= 256 && !image.rgba.is_empty());
        let mut cache_path = db.as_os_str().to_os_string();
        cache_path.push(".thumb-cache.sqlite");
        let mut cache = photo_catalog::cache::Cache::open(
            Path::new(&cache_path),
            photo_catalog::cache::DISK_BUDGET,
        )
        .unwrap();
        assert_eq!(
            cache
                .get(&photo_catalog::cache::Key::for_photo(photo).unwrap())
                .unwrap(),
            Some(image)
        );
        println!(
            "BACKGROUND {} {:.3} ms",
            photo.path.file_name().unwrap().to_string_lossy(),
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    render_times.sort_by(f64::total_cmp);
    println!(
        "CONCURRENT backend={} current={}x{} samples={} render_p95={:.3}ms max={:.3}ms",
        ctx.summary(),
        current.plan.out_width(),
        current.plan.out_height(),
        render_times.len(),
        render_times[(render_times.len() * 95).div_ceil(100) - 1],
        render_times.last().unwrap()
    );
    worker.request(library::Command::Shutdown(None)).unwrap();
    assert!(matches!(
        worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
        library::Event::Stopped
    ));
}

/// 코퍼스 없이 두 디바이스 경로를 시험할 작은 베이어 프레임을 만든다.
fn synthetic_frame() -> photo_core::raw_frame::RawFrame {
    use photo_core::raw_frame::*;
    RawFrame::new(
        RawMetadata {
            make: "Synthetic".into(),
            model: "Concurrent GPU".into(),
            orientation: photo_core::orientation::Orientation::NORMAL,
            sensor_width: 64,
            sensor_height: 48,
            active_area: ActiveArea {
                left: 0,
                top: 0,
                width: 64,
                height: 48,
            },
            cfa: CfaPattern::Bayer([
                CfaColor::Red,
                CfaColor::Green,
                CfaColor::Green,
                CfaColor::Blue,
            ]),
            colors: 3,
            black_level: BlackLevel::uniform(0, [0; 4]),
            white_level: 1000,
            color: ColorCalibration {
                white_balance_applied: false,
                camera_multipliers: [1.0; 4],
                reference_multipliers: [1.0; 4],
                rgb_from_camera: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            },
            thumbnail: None,
        },
        vec![500; 64 * 48],
        64,
    )
    .unwrap()
}

/// 실제 RAW 없는 Vulkan/D3D12 CI에서도 두 디바이스의 동시 현상·픽셀 분리·정상 해제를 강제한다.
#[test]
fn synthetic_background_gpu_matches_foreground() {
    use std::sync::mpsc;
    let Some(ctx) = GpuContext::for_tests() else {
        return;
    };
    let pipeline = DevelopPipeline::new(&ctx);
    let frame = Arc::new(synthetic_frame());
    let expected = render::thumbnail(&ctx, &pipeline, &frame, &EditSpec::neutral()).unwrap();
    let mut current = OpenPhoto::build(
        &ctx,
        &pipeline,
        PathBuf::from("synthetic"),
        frame.clone(),
        64,
    )
    .unwrap();
    let (ready, received) = mpsc::sync_channel(1);
    let (start, started) = mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || -> Result<(), String> {
        let mut renderer = render::ThumbnailRenderer::default();
        let warm = renderer.finish(library::Thumb::Sensor {
            frame: frame.clone(),
            spec: EditSpec::neutral(),
        });
        ready
            .send(warm.clone())
            .map_err(|error| error.to_string())?;
        let warm = warm?;
        started
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| error.to_string())?;
        for _ in 0..20 {
            let image = renderer.finish(library::Thumb::Sensor {
                frame: frame.clone(),
                spec: EditSpec::neutral(),
            })?;
            assert_eq!(image, warm);
        }
        Ok(())
    });
    let warm = received
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
        .unwrap();
    assert_eq!(warm.rgba, expected.rgba);
    assert!(!warm.camera);
    start.send(()).unwrap();
    for index in 0..20 {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev((index % 7) as f32 / 10.0);
        current.render(&ctx, &pipeline, &spec).unwrap();
    }
    worker.join().unwrap().unwrap();
}
