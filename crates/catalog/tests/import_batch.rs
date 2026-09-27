use photo_catalog::{
    Catalog, InitialState, PhotoMetadata, REGISTER_CHUNK_LIMIT, Registration, Selection,
};
use photo_core::edit::EditSpec;

/// 중립 XMP 초기값을 가진 제한 등록 입력을 만든다.
fn request(path: std::path::PathBuf, rating: u8) -> Registration {
    Registration {
        path,
        metadata: PhotoMetadata {
            make: "Synthetic".into(),
            model: "Batch".into(),
            width: 6000,
            height: 4000,
            capture: None,
        },
        initial: Some(InitialState {
            spec: EditSpec::neutral(),
            selection: Selection {
                rating,
                ..Default::default()
            },
            baseline: None,
            warning: None,
            info: None,
        }),
    }
}

/// 입력 오류 하나가 다른 사진의 원자 chunk 등록과 XMP 초기 상태를 막지 않는다.
#[test]
fn chunk_registration_limits_failures_and_preserves_initial_state() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let first = dir.path().join("first.ARW");
    let second = dir.path().join("second.ARW");
    std::fs::write(&first, b"first").unwrap();
    std::fs::write(&second, b"second").unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let result = catalog
        .register_many(vec![
            request(first.clone(), 4),
            request(dir.path().join("missing.ARW"), 3),
            request(second.clone(), 2),
        ])
        .unwrap();
    assert_eq!(result.photos.len(), 2);
    assert_eq!(result.failures.len(), 1);
    assert_eq!(result.failures[0].index, 1);
    assert_eq!(catalog.count().unwrap(), 2);
    assert_eq!(result.photos[0].revision, 1);
    assert_eq!(result.photos[0].selection.rating, 4);
    assert_eq!(result.photos[0].sync_state, "synced");

    let ids: Vec<_> = result.photos.iter().map(|photo| photo.id.clone()).collect();
    let repeated = catalog
        .register_many(vec![request(first, 0), request(second, 0)])
        .unwrap();
    assert_eq!(
        repeated
            .photos
            .iter()
            .map(|photo| photo.id.clone())
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(repeated.photos[0].selection.rating, 4);
}

/// chunk 상한과 재등록 전 원본 stamp 변경 검사는 기존 편집 연결을 보호한다.
#[test]
fn chunk_limit_and_changed_source_are_rejected_without_duplicate_rows() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let raw = dir.path().join("changed.ARW");
    std::fs::write(&raw, b"before").unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .register_many(vec![request(raw.clone(), 1)])
        .unwrap();
    std::fs::write(&raw, b"changed bytes").unwrap();
    let changed = catalog.register_many(vec![request(raw, 5)]).unwrap();
    assert!(changed.photos.is_empty());
    assert_eq!(changed.failures.len(), 1);
    assert_eq!(catalog.count().unwrap(), 1);

    let too_many = (0..=REGISTER_CHUNK_LIMIT)
        .map(|index| request(dir.path().join(format!("missing-{index}.ARW")), 0))
        .collect();
    assert!(catalog.register_many(too_many).is_err());
}

/// 취소 가능한 진행은 재시작 뒤 남고 같은 루트 재개는 시도 번호와 현재 진행만 갱신한다.
#[test]
fn import_checkpoint_survives_restart_and_only_completion_clears_resume() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let root = dir.path().join("shoot");
    std::fs::create_dir(&root).unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let started = catalog.start_import(&root).unwrap();
    assert_eq!(started.attempt, 1);
    catalog
        .update_import(&started.root, 12, 10, 2, Some(50), Some("두 파일 실패"))
        .unwrap();
    drop(catalog);

    let mut catalog = Catalog::open(&db).unwrap();
    let pending = catalog.pending_import().unwrap().unwrap();
    assert_eq!(
        (pending.processed, pending.imported, pending.failed),
        (12, 10, 2)
    );
    assert_eq!(pending.discovered, Some(50));
    let resumed = catalog.start_import(&root).unwrap();
    assert_eq!(resumed.attempt, 2);
    assert_eq!(resumed.processed, 0);
    catalog
        .update_import(&resumed.root, 50, 48, 2, Some(50), None)
        .unwrap();
    catalog.finish_import(&resumed.root).unwrap();
    assert!(catalog.pending_import().unwrap().is_none());
    let (busy, pending_frames) = catalog.wal_status().unwrap();
    assert_eq!(busy, 0);
    assert_eq!(pending_frames, 0);
}

/// v5 카탈로그는 백업 뒤 재개 표와 정렬 인덱스를 추가하고 기존 사진을 그대로 읽는다.
#[test]
fn v5_migration_adds_import_operation_state() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let raw = dir.path().join("existing.ARW");
    std::fs::write(&raw, b"existing").unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let id = catalog
        .register(&raw, &PhotoMetadata::default())
        .unwrap()
        .id;
    drop(catalog);
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection
        .execute_batch(
            "DROP TABLE import_checkpoint;
             DROP INDEX photos_file_name_order_asc;
             DROP INDEX photos_file_name_order_desc;
             DROP INDEX photos_captured_order_asc;
             DROP INDEX photos_captured_order_desc;
             DROP INDEX photos_imported_order_asc;
             DROP INDEX photos_imported_order_desc;
             DROP INDEX selections_rating_order_desc;
             PRAGMA user_version=5;",
        )
        .unwrap();
    drop(connection);
    let catalog = Catalog::open(&db).unwrap();
    assert!(catalog.migration_backup().unwrap().exists());
    assert_eq!(catalog.load(&id).unwrap().path, raw.canonicalize().unwrap());
    let connection = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM import_checkpoint", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        12
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='index' AND name IN ('photos_file_name_order_asc','photos_file_name_order_desc','photos_captured_order_asc','photos_captured_order_desc','photos_imported_order_asc','photos_imported_order_desc','selections_rating_order_desc')",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap(),
        7
    );
}

/// 짧은 chunk writer와 별도 reader/editor가 겹쳐도 최신 목록과 기존 사진 revision을 보존한다.
#[test]
fn chunk_import_allows_bounded_concurrent_search_and_edit() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let existing = dir.path().join("existing.ARW");
    std::fs::write(&existing, b"existing").unwrap();
    let mut editor = Catalog::open(&db).unwrap();
    let photo = editor
        .register(&existing, &PhotoMetadata::default())
        .unwrap();
    let mut paths = Vec::new();
    for index in 0..96 {
        let path = dir.path().join(format!("batch-{index:03}.ARW"));
        std::fs::write(&path, format!("fixture-{index}")).unwrap();
        paths.push(path);
    }
    let import_db = db.clone();
    let importer = std::thread::spawn(move || {
        let mut catalog = Catalog::open(&import_db).unwrap();
        for chunk in paths.chunks(REGISTER_CHUNK_LIMIT) {
            let batch = catalog
                .register_many(chunk.iter().cloned().map(|path| request(path, 0)).collect())
                .unwrap();
            assert_eq!(batch.photos.len(), chunk.len());
            std::thread::yield_now();
        }
    });
    let mut revision = photo.revision;
    for _ in 0..20 {
        let page = editor
            .search(&photo_catalog::Filter::default(), 0, 100)
            .unwrap();
        assert!(!page.photos.is_empty());
        let current = editor.load(&photo.id).unwrap();
        match editor.save(&photo.id, revision, &current.spec, &current.selection) {
            Ok(next) => revision = next,
            Err(photo_catalog::CatalogError::Sql(_)) => std::thread::yield_now(),
            Err(error) => panic!("동시 편집 오류: {error}"),
        }
    }
    importer.join().unwrap();
    assert_eq!(editor.count().unwrap(), 97);
    assert_eq!(editor.load(&photo.id).unwrap().revision, revision);
}
