//! 대량 행의 작업 스레드 페이지 전환과 가시 카드 캐시 경계를 측정한다.
use super::*;
use photo_catalog::{Catalog, Filter, PhotoMetadata, Registration, SortKey};
use std::time::{Duration, Instant};

/// 5만 합성 행을 실제 작업 큐로 끝까지 왕복하며 헤드리스 UI와 텍스처 논리 상한을 검증한다.
#[test]
#[ignore = "5만 파일/행 성능 측정: release에서 명시적으로 실행"]
fn fifty_thousand_rows_page_and_grid_probe() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("probe.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let start = Instant::now();
    let mut pending = Vec::new();
    for index in 0..50_000 {
        let raw = dir.path().join(format!("SYNTHETIC_{index:05}.ARW"));
        std::fs::write(&raw, b"synthetic fixture, not a RAW decoder input").unwrap();
        pending.push(Registration {
            path: raw,
            metadata: PhotoMetadata::default(),
            initial: None,
        });
        if pending.len() == photo_catalog::REGISTER_CHUNK_LIMIT {
            let batch = catalog.register_many(std::mem::take(&mut pending)).unwrap();
            assert!(batch.failures.is_empty());
        }
    }
    if !pending.is_empty() {
        catalog.register_many(pending).unwrap();
    }
    println!("probe_seed_seconds={:.3}", start.elapsed().as_secs_f64());
    drop(catalog);
    let worker = library::Worker::start(db, Arc::new(|| {}));
    assert!(matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        library::Event::Page { .. }
    ));
    let mut grid = grid::Grid::default();
    let ctx = egui::Context::default();
    let mut page_times = Vec::new();
    let mut ui_times = Vec::new();
    let mut peak = 0;
    for page in 0..500 {
        let filter = Filter {
            sort: SortKey::FileName,
            descending: page % 2 == 1,
            ..Default::default()
        };
        let start = Instant::now();
        worker.page(page * 100, filter.clone()).unwrap();
        let library::Event::Page {
            offset,
            total,
            photos,
            filter: received,
            ..
        } = worker.events.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("페이지 응답 누락")
        };
        page_times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(total, 50_000);
        assert_eq!(photos.len(), 100);
        assert_eq!(filter, received);
        let expected = if filter.descending {
            49_999 - page * 100
        } else {
            page * 100
        };
        assert_eq!(
            photos[0].path.file_name().unwrap(),
            format!("SYNTHETIC_{expected:05}.ARW").as_str()
        );
        grid.page(offset, total, photos.clone());
        for photo in photos {
            grid.thumbnail(
                &ctx,
                photo.id,
                photo.revision,
                Ok((
                    library::Pixels {
                        width: 256,
                        height: 256,
                        rgba: vec![128; 256 * 256 * 4],
                    },
                    true,
                )),
            );
        }
        let (thumb, preview) = grid.texture_bytes();
        peak = peak.max(thumb);
        assert!(thumb <= 100 * 256 * 256 * 4);
        assert_eq!(preview, 0);
        for _ in 0..3 {
            let start = Instant::now();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1600.0, 1000.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    grid.ui(ctx, None, false);
                },
            );
            ui_times.push(start.elapsed().as_secs_f64() * 1000.0);
            assert!(!output.shapes.is_empty());
        }
        let (resident, _) = grid.texture_bytes();
        assert!(
            resident < 50 * 256 * 256 * 4,
            "가시 행 밖 텍스처가 남음: {resident}"
        );
    }
    page_times.sort_by(f64::total_cmp);
    ui_times.sort_by(f64::total_cmp);
    println!(
        "worker_page_p95_ms={:.3} headless_ui_p95_ms={:.3} logical_thumb_peak_bytes={peak} pages=500 rows=50000",
        page_times[474], ui_times[1424]
    );
    println!(
        "scope=synthetic rows + egui CPU; excludes RAW decode, GPU upload, native presentation and Windows"
    );
    assert!(page_times[474] < 200.0, "페이지 질의 p95 목표 초과");
    assert!(ui_times[1424] < 16.0, "헤드리스 UI 프레임 p95 목표 초과");
    worker.request(library::Command::Shutdown(None)).unwrap();
    assert!(matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        library::Event::Stopped
    ));
}
