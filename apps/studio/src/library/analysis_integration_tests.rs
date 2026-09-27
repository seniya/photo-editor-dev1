//! 실제 RAW 분석의 동기 기준값·비동기 결과와 writer 응답을 비교한다.
use super::*;
use std::time::{Duration, Instant};

/// 코퍼스13종의 히스토그램·색감 기준값과 저장/페이지 응답·원본 보존을 검증한다.
#[test]
#[ignore = "release 실제 RAW 분석 기준값·명령 응답"]
fn analysis_corpus_commands_probe() {
    use sha2::{Digest, Sha256};
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let mut names: Vec<_> = include_str!("../../../../assets/test-raw/manifest.toml")
        .lines()
        .filter_map(|line| line.strip_prefix("file = \"")?.strip_suffix('"'))
        .filter(|name| *name != "Nikon_Z8_high_efficiency.NEF")
        .collect();
    names.push("Sony_A4_owner_sample.ARW");
    assert_eq!(names.len(), 13);
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("analysis.sqlite");
    let worker = Worker::start(db.clone(), Arc::new(|| {}));
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Page { .. }
    ) {}
    let mut renderer = super::super::render::ThumbnailRenderer::default();
    let mut save_times = Vec::new();
    let mut page_times = Vec::new();
    let mut camera_ok = 0;
    for (index, name) in names.iter().enumerate() {
        let path = dir.path().join(name);
        fs::copy(root.join(name), &path).unwrap();
        let original = Sha256::digest(fs::read(&path).unwrap());
        worker
            .request(Command::Open {
                photo: None,
                path: path.clone(),
                save: None,
            })
            .unwrap();
        let (mut photo, frame) = loop {
            match worker.events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Opened { photo, frame, .. } => break (photo, frame),
                Event::OpenFailed { message, .. } => panic!("{name}: {message}"),
                _ => {}
            }
        };
        for round in 0..2 {
            let mut spec = photo.spec;
            spec.set_exposure_ev(round as f32 * 0.75);
            let baseline_start = Instant::now();
            let image = renderer
                .finish_sized(
                    Thumb::Sensor {
                        frame: frame.clone(),
                        spec,
                    },
                    512,
                )
                .unwrap();
            let expected = photo_core::histogram::Histogram::from_rgba(&image.rgba).unwrap();
            let baseline_ms = baseline_start.elapsed().as_secs_f64() * 1000.;
            let generation = (index * 2 + round + 1) as u64;
            worker
                .request(Command::Histogram {
                    generation,
                    path: path.clone(),
                    frame: frame.clone(),
                    spec,
                })
                .unwrap();
            let started = Instant::now();
            let page_generation = worker.page(0, Filter::default()).unwrap();
            let mut saved_spec = photo.spec;
            saved_spec.set_exposure_ev(0.1 * (round + 1) as f32);
            worker
                .request(Command::Save(Save {
                    journal: None,
                    operation: None,
                    photo: photo.clone(),
                    spec: saved_spec,
                    selection: photo.selection.clone(),
                }))
                .unwrap();
            let (mut histogram, mut saved, mut page) = (false, false, false);
            while !(histogram && saved && page) {
                match worker.events.recv_timeout(Duration::from_secs(60)).unwrap() {
                    Event::Histogram {
                        generation: actual,
                        result,
                        ..
                    } if actual == generation => {
                        assert_eq!(*result.unwrap(), expected);
                        histogram = true;
                    }
                    Event::Saved(updated) => {
                        assert_eq!(updated.spec, saved_spec);
                        photo = updated;
                        saved = true;
                        save_times.push(started.elapsed().as_secs_f64() * 1000.);
                    }
                    Event::Page {
                        generation: actual, ..
                    } if actual == page_generation => {
                        page = true;
                        page_times.push(started.elapsed().as_secs_f64() * 1000.);
                    }
                    Event::Error { message, .. } => panic!("{message}"),
                    _ => {}
                }
            }
            println!(
                "analysis_baseline sample={index} round={round} direct_histogram_ms={baseline_ms:.3} async_exact=true"
            );
        }
        let baseline = match_camera_input(&mut renderer, &photo, frame.clone());
        let generation = index as u64 + 100;
        worker
            .request(Command::MatchCamera {
                generation,
                photo: photo.clone(),
                frame,
            })
            .unwrap();
        loop {
            if let Event::CameraMatched {
                generation: actual,
                result,
                ..
            } = worker.events.recv_timeout(Duration::from_secs(60)).unwrap()
            {
                assert_eq!(actual, generation);
                match (baseline, result) {
                    (Ok(a), Ok(b)) => {
                        assert_eq!(a.look, b.look);
                        assert_eq!(a.error_before, b.error_before);
                        assert_eq!(a.error_after, b.error_after);
                        camera_ok += 1;
                    }
                    (Err(a), Err(b)) => assert_eq!(a, b),
                    _ => panic!("색감 동기/비동기 결과 불일치"),
                }
                break;
            }
        }
        assert_eq!(Sha256::digest(fs::read(&path).unwrap()), original);
        assert_eq!(
            Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
            photo.spec
        );
    }
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(60)).unwrap(),
        Event::Stopped
    ) {}
    save_times.sort_by(f64::total_cmp);
    page_times.sort_by(f64::total_cmp);
    println!(
        "analysis_summary raw={} histograms={} camera_success={} camera_expected_failure={} save_p95_ms={:.3} page_p95_ms={:.3}; Linux request-to-event, not input-to-present",
        names.len(),
        save_times.len(),
        camera_ok,
        names.len() - camera_ok,
        save_times[(save_times.len() * 95).div_ceil(100) - 1],
        page_times[(page_times.len() * 95).div_ceil(100) - 1]
    );
    println!("{}", worker.command_report());
}
