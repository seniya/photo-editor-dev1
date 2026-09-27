use photo_catalog::{Catalog, EditJournal, PhotoMetadata, Selection};

/// 독립 DB와 원본 fixture를 만든다.
fn fixture() -> (
    tempfile::TempDir,
    std::path::PathBuf,
    Catalog,
    photo_catalog::Photo,
) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let raw = dir.path().join("one.raw");
    std::fs::write(&raw, b"raw").unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    (dir, db, catalog, photo)
}

/// v6 백업/이행 뒤 cursor/redo·XMP pending·백업 왕복을 보존한다.
#[test]
fn journal_migration_restart_and_backup() {
    let (dir, db, catalog, photo) = fixture();
    drop(catalog);
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute_batch("DROP TABLE edit_history; DROP TABLE history_quarantine; DROP TABLE edit_operations; PRAGMA user_version=6;").unwrap();
    drop(sql);
    let mut catalog = Catalog::open(&db).unwrap();
    assert!(catalog.migration_backup().unwrap().is_file());
    let mut edited = photo.spec;
    edited.set_exposure_ev(1.);
    let mut future = edited;
    future.set_contrast(0.3);
    let journal = EditJournal {
        cursor: 1,
        specs: vec![photo.spec, edited, future],
    };
    catalog
        .save_with_journal(
            &photo.id,
            photo.revision,
            &edited,
            &photo.selection,
            Some(&journal),
            None,
        )
        .unwrap();
    let loaded = catalog.load(&photo.id).unwrap();
    assert_eq!(loaded.history, Some(journal.clone()));
    assert_eq!(loaded.sync_state, "pending");
    let backup = dir.path().join("backup.sqlite");
    catalog.backup(&backup).unwrap();
    drop(catalog);
    assert_eq!(
        Catalog::open(&db).unwrap().load(&photo.id).unwrap().history,
        Some(journal.clone())
    );
    assert_eq!(
        Catalog::open(&backup)
            .unwrap()
            .load(&photo.id)
            .unwrap()
            .history,
        Some(journal)
    );
}

/// 이력 손상·쓰기 실패·동시 충돌에서도 현재 정본 편집은 보존한다.
#[test]
fn journal_corruption_and_failed_transaction_preserve_current() {
    let (_dir, db, mut catalog, photo) = fixture();
    let mut spec = photo.spec;
    spec.set_exposure_ev(1.);
    let revision = catalog
        .save(&photo.id, photo.revision, &spec, &photo.selection)
        .unwrap();
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute("UPDATE edit_history SET payload=x'00'", [])
        .unwrap();
    let loaded = catalog.load(&photo.id).unwrap();
    assert_eq!(loaded.spec, spec);
    assert!(loaded.history.is_none());
    assert!(loaded.history_warning.is_some());
    sql.execute_batch("CREATE TRIGGER fail_history BEFORE INSERT ON edit_history BEGIN SELECT RAISE(ABORT,'injected disk write failure'); END;").unwrap();
    let mut next = spec;
    next.set_exposure_ev(2.);
    assert!(
        catalog
            .save(&photo.id, revision, &next, &photo.selection)
            .is_err()
    );
    assert_eq!(catalog.load(&photo.id).unwrap().spec, spec);
    assert_eq!(catalog.latest_edit_operation().unwrap()[0].after, spec);
    sql.execute_batch("DROP TRIGGER fail_history").unwrap();
    catalog
        .save(&photo.id, revision, &next, &photo.selection)
        .unwrap();
    let quarantined: i64 = sql
        .query_row("SELECT count(*) FROM history_quarantine", [], |r| r.get(0))
        .unwrap();
    assert_eq!(quarantined, 1);
    let mut other = Catalog::open(&db).unwrap();
    assert!(
        other
            .save(&photo.id, revision, &spec, &photo.selection)
            .is_err()
    );
    assert_eq!(other.load(&photo.id).unwrap().spec, next);
}

/// 동일 작업의 성공분만 되돌리고 외부 변경과 별점을 보존한다.
#[test]
fn global_operation_partial_conflict_and_repeated_undo() {
    let (dir, _db, mut catalog, first) = fixture();
    let raw = dir.path().join("two.raw");
    std::fs::write(&raw, b"two").unwrap();
    let second = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let operation = catalog.new_edit_operation().unwrap();
    let mut spec = first.spec;
    spec.set_exposure_ev(1.);
    for photo in [&first, &second] {
        catalog
            .save_with_journal(
                &photo.id,
                photo.revision,
                &spec,
                &Selection {
                    rating: 4,
                    ..Default::default()
                },
                None,
                Some(&operation),
            )
            .unwrap();
    }
    let review = catalog.latest_edit_operation().unwrap();
    assert_eq!(review.len(), 2);
    let second = catalog.load(&second.id).unwrap();
    let mut external = spec;
    external.set_contrast(0.4);
    catalog
        .save(&second.id, second.revision, &external, &second.selection)
        .unwrap();
    assert!(catalog.undo_edit_operation(&review[0]).is_ok());
    assert!(catalog.undo_edit_operation(&review[1]).is_err());
    assert!(catalog.undo_edit_operation(&review[0]).is_err());
    assert_eq!(catalog.load(&first.id).unwrap().spec, first.spec);
    assert_eq!(catalog.load(&first.id).unwrap().selection.rating, 4);
    assert_eq!(catalog.load(&second.id).unwrap().spec, external);
    let later = catalog.latest_edit_operation().unwrap();
    catalog.undo_edit_operation(&later[0]).unwrap();
    let remaining = catalog.latest_edit_operation().unwrap();
    assert_eq!(remaining.len(), 1);
    catalog.undo_edit_operation(&remaining[0]).unwrap();
    assert_eq!(catalog.load(&second.id).unwrap().spec, first.spec);
    assert!(catalog.latest_edit_operation().unwrap().is_empty());
}

/// 최근 100작업·101위치를 넘는 성장을 제한한다.
#[test]
fn journal_bounds_and_invalid_cursor() {
    let (_dir, db, mut catalog, photo) = fixture();
    let invalid = EditJournal {
        cursor: 2,
        specs: vec![photo.spec],
    };
    assert!(
        catalog
            .save_with_journal(
                &photo.id,
                0,
                &photo.spec,
                &photo.selection,
                Some(&invalid),
                None
            )
            .is_err()
    );
    for i in 0..130 {
        let mut spec = photo.spec;
        spec.set_exposure_ev((i % 20) as f32 / 10.);
        catalog.save(&photo.id, i, &spec, &photo.selection).unwrap();
    }
    let loaded = catalog.load(&photo.id).unwrap();
    assert_eq!(loaded.history.unwrap().specs.len(), 101);
    let sql = rusqlite::Connection::open(&db).unwrap();
    let count: i64 = sql
        .query_row(
            "SELECT count(DISTINCT operation) FROM edit_operations",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 100);
}

/// 커밋 전 프로세스 종료는 편집/이력/작업 행을 모두 이전 상태로 되돌린다.
#[test]
fn journal_process_exit_recovers_same_boundary() {
    let (_dir, db, mut catalog, photo) = fixture();
    let mut spec = photo.spec;
    spec.set_exposure_ev(1.);
    catalog.save(&photo.id, 0, &spec, &photo.selection).unwrap();
    let expected = catalog.load(&photo.id).unwrap().history;
    drop(catalog);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "journal_crash_child", "--nocapture"])
        .env("PHOTO_JOURNAL_CRASH_DB", &db)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    let catalog = Catalog::open(&db).unwrap();
    let restored = catalog.load(&photo.id).unwrap();
    assert_eq!(restored.spec, spec);
    assert_eq!(restored.history, expected);
    assert_eq!(catalog.latest_edit_operation().unwrap().len(), 1);
}

/// 별도 프로세스에서 정본/저널/작업 목록을 미커밋으로 변경한 뒤 강제 종료한다.
#[test]
fn journal_crash_child() {
    let Some(db) = std::env::var_os("PHOTO_JOURNAL_CRASH_DB") else {
        return;
    };
    let sql = rusqlite::Connection::open(db).unwrap();
    sql.execute_batch("BEGIN IMMEDIATE; UPDATE edits SET revision=999,payload=x'00'; UPDATE edit_history SET payload=x'00'; DELETE FROM edit_operations;").unwrap();
    std::process::exit(73);
}

/// 장기 다사진 저장에서 저널 행/바이트와 작업 수가 제한 안에 머무는지 측정한다.
#[test]
fn journal_photo_eviction_and_storage_growth() {
    let (dir, db, mut catalog, first) = fixture();
    let start = std::time::Instant::now();
    for i in 0..140 {
        let raw = dir.path().join(format!("{i}.raw"));
        std::fs::write(&raw, b"raw").unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let specs: Vec<_> = (0..101)
            .map(|n| {
                let mut s = photo.spec;
                s.set_exposure_ev(n as f32 / 100.);
                s
            })
            .collect();
        let journal = EditJournal { cursor: 100, specs };
        catalog
            .save_with_journal(
                &photo.id,
                0,
                &journal.specs[100],
                &photo.selection,
                Some(&journal),
                None,
            )
            .unwrap();
    }
    let sql = rusqlite::Connection::open(&db).unwrap();
    let (rows, bytes): (i64, i64) = sql
        .query_row(
            "SELECT count(*),sum(length(payload)) FROM edit_history",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(rows, 100);
    assert!(bytes <= 100 * 65536);
    assert!(catalog.load(&first.id).unwrap().history.is_none());
    let pages: i64 = sql
        .pragma_query_value(None, "page_count", |r| r.get(0))
        .unwrap();
    let page_size: i64 = sql
        .pragma_query_value(None, "page_size", |r| r.get(0))
        .unwrap();
    println!(
        "journal_growth photos=141 rows={rows} payload_bytes={bytes} db_page_bytes={} elapsed_ms={:.3}",
        pages * page_size,
        start.elapsed().as_secs_f64() * 1000.
    );
}

/// 알 수 없는 저널 버전과 과대 payload는 읽기 할당 전에 격리하고 현재 편집을 보존한다.
#[test]
fn future_and_oversized_journals_are_isolated() {
    let (_dir, db, mut catalog, photo) = fixture();
    let mut spec = photo.spec;
    spec.set_exposure_ev(1.);
    let revision = catalog.save(&photo.id, 0, &spec, &photo.selection).unwrap();
    let sql = rusqlite::Connection::open(&db).unwrap();
    for payload in [b"PJH2".to_vec(), vec![0; 1024 * 1024]] {
        sql.execute("UPDATE edit_history SET payload=?1", [&payload])
            .unwrap();
        let current = catalog.load(&photo.id).unwrap();
        assert_eq!(current.spec, spec);
        assert!(current.history_warning.is_some());
        assert!(current.history.is_none());
    }
    catalog
        .save(&photo.id, revision, &spec, &photo.selection)
        .unwrap();
    let quarantined: i64 = sql
        .query_row(
            "SELECT length(payload) FROM history_quarantine ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(quarantined, 65536);
    assert_eq!(catalog.load(&photo.id).unwrap().spec, spec);
}
