use crate::library::{Save, batch_save};
use photo_catalog::{Catalog, PhotoMetadata, Selection};
use photo_core::edit::EditSpec;

/// 일부 버전 충돌에도 성공 사진을 보존하고 되돌리기가 후속 변경을 덮지 않는다.
#[test]
fn partial_batch_and_conflicting_undo_preserve_new_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = Catalog::open(&dir.path().join("db")).unwrap();
    let photos: Vec<_> = (0..2)
        .map(|i| {
            let path = dir.path().join(format!("{i}.ARW"));
            std::fs::write(&path, b"raw").unwrap();
            catalog.register(&path, &PhotoMetadata::default()).unwrap()
        })
        .collect();
    let mut spec = EditSpec::neutral();
    spec.set_exposure_ev(1.0);
    spec.set_sharpen(photo_core::sharpen::Sharpen::new([1.2, 3.0, 0.01]).unwrap());
    spec.set_denoise(photo_core::denoise::Denoise::new([0.7, 0.8, 0.6]).unwrap());
    catalog
        .save(
            &photos[1].id,
            photos[1].revision,
            &spec,
            &Selection::default(),
        )
        .unwrap();
    let saves = photos
        .iter()
        .map(|p| Save {
            journal: None,
            operation: None,
            photo: p.clone(),
            spec,
            selection: p.selection.clone(),
        })
        .collect();
    let (saved, failed, undo) = batch_save(&mut catalog, saves, false);
    assert_eq!((saved.len(), failed.len(), undo.len()), (1, 1, 1));
    assert_eq!(catalog.load(&photos[0].id).unwrap().spec, spec);
    let mut later = spec;
    later.set_wb(0.4, 0.5);
    later.set_sharpen(photo_core::sharpen::Sharpen::new([0.2, 1.0, 0.02]).unwrap());
    later.set_denoise(photo_core::denoise::Denoise::new([0.2, 0.3, 0.4]).unwrap());
    catalog
        .save(&saved[0].id, saved[0].revision, &later, &saved[0].selection)
        .unwrap();
    let (saved, failed, _) = batch_save(&mut catalog, undo, true);
    assert!(saved.is_empty());
    assert_eq!(failed.len(), 1);
    assert_eq!(catalog.load(&photos[0].id).unwrap().spec, later);
}

/// 일괄 DB 저장 후 작업 스레드가 XMP 동기화를 다시 시작한다.
#[test]
fn batch_worker_resumes_xmp_sync() {
    use crate::library::{Command, Event, Worker};
    use std::{sync::Arc, time::Duration};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let raw = dir.path().join("batch.ARW");
    std::fs::write(&raw, b"source").unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let photo = catalog
        .initialize_state(
            &photo.id,
            &EditSpec::neutral(),
            &Selection::default(),
            None,
            None,
        )
        .unwrap();
    drop(catalog);
    let worker = Worker::start(db, Arc::new(|| {}));
    assert!(matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Page { .. }
    ));
    // 초기 빈 동기화 큐의 유휴 경로도 거친 뒤 새 DB 저장을 요청한다.
    std::thread::sleep(Duration::from_millis(30));
    let mut spec = EditSpec::neutral();
    spec.set_wb(0.3, -0.2);
    worker
        .request(Command::Batch {
            saves: vec![Save {
                journal: None,
                operation: None,
                photo,
                spec,
                selection: Selection::default(),
            }],
            undoing: false,
        })
        .unwrap();
    loop {
        match worker.events.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Synced(report) => {
                assert_eq!(report.status, photo_catalog::SyncStatus::Synced);
                break;
            }
            Event::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    }
    assert_eq!(
        photo_catalog::xmp::parse(&std::fs::read(raw.with_extension("xmp")).unwrap())
            .unwrap()
            .spec,
        spec
    );
    worker.request(Command::Shutdown(None)).unwrap();
    while !matches!(
        worker.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Stopped
    ) {}
}
