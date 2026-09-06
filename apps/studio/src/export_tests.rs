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
            format: export::Format::Png,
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
        match worker.events.recv_timeout(Duration::from_secs(10)).unwrap() {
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
    let png = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(png_destination).unwrap(),
    ))
    .read_info()
    .unwrap();
    assert_eq!((png.info().width, png.info().height), (120, 80));
    // 이미 취소한 작업은 기존 성공 파일을 삭제하거나 새 파일을 공개하지 않는다.
    let cancel_options = export::Options {
        suffix: "_cancel".into(),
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
