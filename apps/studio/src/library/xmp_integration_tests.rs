//! 실제 RAW 옆 XMP의 저장·원문 보존·재시작과 명령 응답을 측정한다.
use super::*;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

/// 지원 코퍼스와 Sony 오너 표본에서 실제 DB/XMP를 왕복한다. 센서 디코딩 검사는 별도다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "release 실제 RAW/XMP 저장·페이지·재시작 측정"]
fn xmp_corpus_commands_restart_probe() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let mut names: Vec<_> = include_str!("../../../../assets/test-raw/manifest.toml")
        .lines()
        .filter_map(|line| line.strip_prefix("file = \"")?.strip_suffix('"'))
        .collect();
    names.push("Sony_A4_owner_sample.ARW");
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let mut photos = Vec::new();
    let mut originals = Vec::new();
    for name in names {
        let path = dir.path().join(name);
        fs::copy(root.join(name), &path).unwrap();
        originals.push(Sha256::digest(fs::read(&path).unwrap()));
        let mut photo = catalog.register(&path, &metadata(&path).unwrap()).unwrap();
        let bytes = photo_core::xmp::to_xmp(&photo.spec).replace("</rdf:Description>", "<dc:subject xmlns:dc='http://purl.org/dc/elements/1.1/'>preserved</dc:subject></rdf:Description>").into_bytes();
        fs::write(path.with_extension("xmp"), &bytes).unwrap();
        photo = catalog
            .initialize_state(&photo.id, &photo.spec, &photo.selection, Some(&bytes), None)
            .unwrap();
        photos.push(photo);
    }
    drop(catalog);
    let worker = Worker::start(db.clone(), Arc::new(|| {}));
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Page { .. }
    ) {}
    let mut saves = Vec::new();
    let mut pages = Vec::new();
    for photo in &mut photos {
        for round in 0..3 {
            let mut spec = photo.spec;
            spec.set_exposure_ev(0.25 * (round + 1) as f32);
            let started = Instant::now();
            worker
                .request(Command::Save(Save {
                    journal: None,
                    operation: None,
                    photo: photo.clone(),
                    spec,
                    selection: photo.selection.clone(),
                }))
                .unwrap();
            let generation = worker.page(0, Filter::default()).unwrap();
            let mut saved = false;
            let mut paged = false;
            while !saved || !paged {
                match worker.events.recv_timeout(Duration::from_secs(10)).unwrap() {
                    Event::Saved(updated) => {
                        assert_eq!(updated.spec, spec);
                        *photo = updated;
                        saved = true;
                        saves.push(started.elapsed().as_secs_f64() * 1000.);
                    }
                    Event::Page {
                        generation: actual, ..
                    } if actual == generation => {
                        paged = true;
                        pages.push(started.elapsed().as_secs_f64() * 1000.);
                    }
                    Event::SyncFailed { message, .. } => panic!("{message}"),
                    Event::Synced(report) => {
                        assert_eq!(report.status, photo_catalog::SyncStatus::Synced)
                    }
                    _ => {}
                }
            }
        }
    }
    // 마지막 pending을 정상 종료에 남겨도 재시작에서 정확히 이어가야 한다.
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(10)).unwrap(),
        Event::Stopped
    ) {}
    println!("{}", worker.command_report());
    let restarted = Worker::start(db.clone(), Arc::new(|| {}));
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let catalog = Catalog::open(&db).unwrap();
        if catalog.pending_xmp(1).unwrap().is_empty() {
            break;
        }
        assert!(Instant::now() < deadline);
        let _ = restarted.events.recv_timeout(Duration::from_millis(20));
    }
    for (photo, original) in photos.iter().zip(originals) {
        let bytes = fs::read(photo.path.with_extension("xmp")).unwrap();
        assert!(std::str::from_utf8(&bytes).unwrap().contains("preserved"));
        assert_eq!(photo_catalog::xmp::parse(&bytes).unwrap().spec, photo.spec);
        assert_eq!(Sha256::digest(fs::read(&photo.path).unwrap()), original);
        assert_eq!(
            Catalog::open(&db)
                .unwrap()
                .load(&photo.id)
                .unwrap()
                .sync_state,
            "synced"
        );
    }
    saves.sort_by(f64::total_cmp);
    pages.sort_by(f64::total_cmp);
    println!(
        "RAW/XMP={} saves={} save_response_p95_ms={:.3} page_response_p95_ms={:.3}; worker elapsed, not UI",
        photos.len(),
        saves.len(),
        saves[(saves.len() * 95).div_ceil(100) - 1],
        pages[(pages.len() * 95).div_ceil(100) - 1]
    );
}
