//! 실제 디스크 DB에서 저장 계약·재시작·충돌·중단을 검증한다.
use photo_catalog::{Catalog, CatalogError, PhotoMetadata, Selection};
use photo_core::edit::EditSpec;
use rusqlite::Connection;
use std::{path::PathBuf, process::Command};

/// 공백·한글 경로의 테스트 파일과 새 카탈로그를 만든다.
fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf, Catalog) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("사진 카탈로그.sqlite");
    let raw = dir.path().join("원본 사진.ARW");
    std::fs::write(&raw, b"test raw contents").unwrap();
    let catalog = Catalog::open(&db).unwrap();
    (dir, db, raw, catalog)
}

/// XMP 소수점 반올림으로는 보존할 수 없는 값을 포함한 편집 명세를 만든다.
fn edited() -> EditSpec {
    let mut spec = EditSpec::neutral();
    spec.set_denoise(photo_core::denoise::Denoise::new([0.12345679, 0.8, 0.6]).unwrap());
    spec.set_lens(
        photo_core::lens::Lens::new([-0.123_456_79, 0.3, 0.7, 1.234_567_9, 1.25, 0.6]).unwrap(),
    );
    spec.set_exposure_ev(f32::from_bits(0x3eaaaaab));
    spec.set_contrast(1.21);
    spec.set_shadows(-0.2);
    spec.set_highlights(0.3);
    spec.set_highlight_headroom(1.41);
    spec.set_black_point(0.2);
    spec.set_white_point(0.9);
    for i in 0..6 {
        spec.set_hsl_band(i, 0.01 * i as f32, 0.2, -0.3);
    }
    spec
}

/// 저장 후 연결을 닫아도 같은 ID·전체 편집 값·선별·동기화 의도가 복원된다.
#[test]
fn restart_preserves_exact_edits_selection_and_sync_intent() {
    let (_dir, db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let spec = edited();
    let selection = Selection {
        rating: 5,
        flag: -1,
        label: "검토 대상".into(),
    };
    assert_eq!(catalog.save(&photo.id, 0, &spec, &selection).unwrap(), 1);
    drop(catalog);
    let catalog = Catalog::open(&db).unwrap();
    let loaded = catalog.load(&photo.id).unwrap();
    assert_eq!(loaded.spec, spec);
    assert_eq!(loaded.selection, selection);
    assert_eq!(loaded.revision, 1);
    assert_eq!(loaded.sync_state, "pending");
    assert!(!raw.with_extension("xmp").exists());
}

/// 같은 경로를 다시 가져와도 저장한 편집·ID를 초기화하지 않는다.
#[test]
fn reimport_is_idempotent_and_copies_remain_distinct() {
    let (dir, _db, raw, mut catalog) = fixture();
    let p = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    catalog
        .save(&p.id, 0, &edited(), &Selection::default())
        .unwrap();
    let again = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    assert_eq!(again.id, p.id);
    assert_eq!(again.spec, edited());
    let copy = dir.path().join("복사.ARW");
    std::fs::copy(raw, &copy).unwrap();
    let second = catalog.register(&copy, &PhotoMetadata::default()).unwrap();
    assert_ne!(second.id, p.id);
    assert!(second.spec.is_neutral());
    assert_eq!(catalog.list(0, 100).unwrap().len(), 2);
}

/// 두 연결이 같은 버전을 읽고 저장할 때 늦은 편집이 최신 값을 덮어쓰지 않는다.
#[test]
fn stale_writer_cannot_overwrite_newer_edit_or_selection() {
    let (_dir, db, raw, mut first) = fixture();
    let photo = first.register(&raw, &PhotoMetadata::default()).unwrap();
    let mut second = Catalog::open(&db).unwrap();
    first
        .save(
            &photo.id,
            0,
            &edited(),
            &Selection {
                rating: 4,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(matches!(
        second.save(&photo.id, 0, &EditSpec::neutral(), &Selection::default()),
        Err(CatalogError::Conflict)
    ));
    let loaded = second.load(&photo.id).unwrap();
    assert_eq!(loaded.spec, edited());
    assert_eq!(loaded.selection.rating, 4);
}

/// 동기화 상태 갱신 단계에 실패를 주입하면 앞선 편집·선별 변경도 롤백된다.
#[test]
fn sync_failure_rolls_back_whole_save() {
    let (_dir, db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let inspect = Connection::open(&db).unwrap();
    inspect.execute_batch("CREATE TRIGGER fail_sync BEFORE UPDATE ON xmp_sync BEGIN SELECT RAISE(ABORT,'injected sync failure'); END;").unwrap();
    assert!(
        catalog
            .save(
                &photo.id,
                0,
                &edited(),
                &Selection {
                    rating: 5,
                    ..Default::default()
                }
            )
            .is_err()
    );
    let loaded = catalog.load(&photo.id).unwrap();
    assert_eq!(loaded.revision, 0);
    assert!(loaded.spec.is_neutral());
    assert_eq!(loaded.selection.rating, 0);
}

/// 원본 삭제·오프라인 상태에서도 편집 정본은 조회되고 다시 저장된다.
#[test]
fn offline_original_does_not_remove_work() {
    let (_dir, db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    std::fs::remove_file(&raw).unwrap();
    catalog.set_online(&photo.id, false).unwrap();
    catalog
        .save(&photo.id, 0, &edited(), &Selection::default())
        .unwrap();
    drop(catalog);
    let loaded = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
    assert!(!loaded.online);
    assert_eq!(loaded.spec, edited());
}

/// 연결이 열린 WAL 카탈로그를 백업하여 새 파일로 복원할 수 있다.
#[test]
fn online_backup_restores_committed_work_and_refuses_overwrite() {
    let (dir, _db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    catalog
        .save(&photo.id, 0, &edited(), &Selection::default())
        .unwrap();
    let backup = dir.path().join("backup.sqlite");
    catalog.backup(&backup).unwrap();
    let bytes = std::fs::read(&backup).unwrap();
    assert!(catalog.backup(&backup).is_err());
    assert_eq!(std::fs::read(&backup).unwrap(), bytes);
    let restored = Catalog::open(&backup).unwrap();
    assert_eq!(restored.load(&photo.id).unwrap().spec, edited());
}

/// 외부 DB와 미래 버전 DB는 읽기 검사 뒤 거부하며 스키마를 변경하지 않는다.
#[test]
fn foreign_and_future_databases_are_untouched() {
    let dir = tempfile::tempdir().unwrap();
    for version in [0, 99] {
        let db = dir.path().join(format!("foreign-{version}.sqlite"));
        let connection = Connection::open(&db).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE keep_me(value TEXT); INSERT INTO keep_me VALUES('owner data');",
            )
            .unwrap();
        connection
            .pragma_update(None, "user_version", version)
            .unwrap();
        if version == 99 {
            connection
                .pragma_update(None, "application_id", 1346913329)
                .unwrap();
        }
        drop(connection);
        let before = std::fs::read(&db).unwrap();
        assert!(matches!(
            Catalog::open(&db),
            Err(CatalogError::UnsupportedDatabase)
        ));
        assert_eq!(before, std::fs::read(&db).unwrap());
    }
}

/// 잘못된 선별 값과 손상된 편집 payload를 성공이나 중립 편집으로 위장하지 않는다.
#[test]
fn invalid_values_and_corruption_are_reported() {
    let (_dir, db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    assert!(
        catalog
            .save(
                &photo.id,
                0,
                &edited(),
                &Selection {
                    rating: 6,
                    ..Default::default()
                }
            )
            .is_err()
    );
    assert_eq!(catalog.load(&photo.id).unwrap().revision, 0);
    let connection = Connection::open(db).unwrap();
    connection
        .execute("UPDATE edits SET payload=x'50454432'", [])
        .unwrap();
    assert!(catalog.load(&photo.id).is_err());
}

/// 디스크 카탈로그의 WAL 모드와 스키마 버전을 확인한다.
#[test]
fn disk_database_uses_wal_and_versioned_schema() {
    let (_dir, db, _raw, _catalog) = fixture();
    let conn = Connection::open(db).unwrap();
    assert_eq!(
        conn.pragma_query_value(None, "journal_mode", |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    assert_eq!(
        conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        10
    );
}

/// 정상 Drop 없이 중단된 자식 프로세스의 미커밋 변경이 복구 시 사라진다.
#[test]
fn process_exit_recovers_committed_state() {
    let (_dir, db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    catalog
        .save(&photo.id, 0, &edited(), &Selection::default())
        .unwrap();
    drop(catalog);
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "uncommitted_child", "--nocapture"])
        .env("PHOTO_TEST_CRASH_DB", &db)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    let restored = Catalog::open(&db).unwrap();
    assert_eq!(restored.load(&photo.id).unwrap().spec, edited());
    assert_eq!(restored.load(&photo.id).unwrap().revision, 1);
}

/// 부모가 지정한 임시 DB에서 트랜잭션을 연 채 종료하는 별도 프로세스 진입점이다.
#[test]
fn uncommitted_child() {
    let Some(path) = std::env::var_os("PHOTO_TEST_CRASH_DB") else {
        return;
    };
    let conn = Connection::open(path).unwrap();
    conn.execute_batch("BEGIN IMMEDIATE; UPDATE edits SET revision=999,payload=x'00';")
        .unwrap();
    std::process::exit(73);
}

/// 같은 이름에 다른 원본이 들어와도 기존 사진 ID의 편집을 자동으로 붙이지 않는다.
#[test]
fn replaced_original_preserves_work_and_requires_reconnection() {
    let (_dir, _db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    catalog
        .save(&photo.id, 0, &edited(), &Selection::default())
        .unwrap();
    std::fs::write(&raw, b"different raw file with a new size").unwrap();
    assert!(matches!(
        catalog.register(&raw, &PhotoMetadata::default()),
        Err(CatalogError::SourceChanged)
    ));
    assert_eq!(catalog.load(&photo.id).unwrap().spec, edited());
}

/// 가져온 XMP 원문과 경고는 보존하고 두 번째 초기화가 편집을 덮어쓰지 못한다.
#[test]
fn initial_xmp_is_seeded_once_with_original_bytes() {
    let (_dir, db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let bytes = b"unreadable original XMP";
    let seeded = catalog
        .initialize_edit(&photo.id, &edited(), Some(bytes), Some("parse failed"))
        .unwrap();
    assert_eq!(seeded.revision, 1);
    assert_eq!(seeded.spec, edited());
    assert_eq!(seeded.sync_state, "conflict");
    assert!(matches!(
        catalog.initialize_edit(&photo.id, &EditSpec::neutral(), None, None),
        Err(CatalogError::Conflict)
    ));
    drop(catalog);
    let connection = Connection::open(db).unwrap();
    let original: Vec<u8> = connection
        .query_row("SELECT baseline FROM xmp_sync", [], |row| row.get(0))
        .unwrap();
    assert_eq!(original, bytes);
}

/// 대용량 사이드카는 DB에도 무제한 넣지 않으며 초기화 실패 시 버전을 바꾸지 않는다.
#[test]
fn oversized_xmp_seed_does_not_commit() {
    let (_dir, _db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    assert!(
        catalog
            .initialize_edit(&photo.id, &edited(), Some(&vec![0; 1024 * 1024 + 1]), None)
            .is_err()
    );
    assert_eq!(catalog.load(&photo.id).unwrap().revision, 0);
    assert_eq!(catalog.count().unwrap(), 1);
}

/// 검색은 선별·카메라·한글 경로를 결합하고 와일드카드/SQL처럼 보이는 입력도 문자로 다룬다.
#[test]
fn search_combines_selection_and_literal_metadata_filters() {
    use photo_catalog::Filter;
    let (dir, _db, raw, mut catalog) = fixture();
    let first = catalog
        .register(
            &raw,
            &PhotoMetadata {
                make: "Sony".into(),
                model: "ILCE-1".into(),
                ..Default::default()
            },
        )
        .unwrap();
    catalog
        .save(
            &first.id,
            0,
            &EditSpec::neutral(),
            &Selection {
                rating: 4,
                flag: 1,
                label: "검토_100%".into(),
            },
        )
        .unwrap();
    let other = dir.path().join("다른 사진.NEF");
    std::fs::write(&other, b"different").unwrap();
    catalog
        .register(
            &other,
            &PhotoMetadata {
                make: "Nikon".into(),
                model: "Z8".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let filter = Filter {
        text: "sony".into(),
        rating_min: 4,
        flag: Some(1),
        label: Some("검토_100%".into()),
        ..Default::default()
    };
    let result = catalog.search(&filter, 0, 100).unwrap();
    assert_eq!(result.total, 1);
    assert_eq!(result.photos[0].id, first.id);
    assert!(catalog.search(&filter, 1, 100).unwrap().photos.is_empty());
    for text in ["100%", "검토_", "원본 사진"] {
        assert_eq!(
            catalog
                .search(
                    &Filter {
                        text: text.into(),
                        ..Default::default()
                    },
                    0,
                    100
                )
                .unwrap()
                .total,
            1
        );
    }
    assert_eq!(
        catalog
            .search(
                &Filter {
                    text: "' OR 1=1 --".into(),
                    ..Default::default()
                },
                0,
                100
            )
            .unwrap()
            .total,
        0
    );
    assert_eq!(catalog.count().unwrap(), 2);
}

/// 촬영정보 없는 v1 파일을 현재 저장 API의 실제 편집 데이터로 구성한다.
fn legacy_fixture() -> (tempfile::TempDir, PathBuf, photo_catalog::Photo) {
    let (dir, db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    catalog
        .initialize_state(
            &photo.id,
            &edited(),
            &Selection {
                rating: 4,
                flag: 1,
                label: "이행 보존".into(),
            },
            Some(b"<original/>"),
            None,
        )
        .unwrap();
    let photo = catalog.load(&photo.id).unwrap();
    drop(catalog);
    let legacy = dir.path().join("legacy.sqlite");
    let connection = Connection::open(&legacy).unwrap();
    connection
        .execute_batch(include_str!("../src/schema.sql"))
        .unwrap();
    connection
        .execute("ATTACH DATABASE ?1 AS seed", [db.to_str().unwrap()])
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO photos SELECT id,make,model,width,height FROM seed.photos;
        INSERT INTO locations SELECT photo_id,path,byte_size,modified_stamp,online FROM seed.locations;
        INSERT INTO edits SELECT * FROM seed.edits;
        INSERT INTO selections SELECT * FROM seed.selections;
        INSERT INTO xmp_sync SELECT * FROM seed.xmp_sync;",
        )
        .unwrap();
    drop(connection);
    (dir, legacy, photo)
}

/// v1 이행은 원문 백업·ID·편집·선별·XMP 기준을 보존하고 다음 열기에서는 반복하지 않는다.
#[test]
fn migration_backs_up_v1_and_preserves_work() {
    let (_dir, db, before) = legacy_fixture();
    let catalog = Catalog::open(&db).unwrap();
    let backup = catalog.migration_backup().unwrap().to_path_buf();
    let old = Connection::open(&backup).unwrap();
    assert_eq!(
        old.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    let loaded = catalog.load(&before.id).unwrap();
    assert_eq!(loaded.spec, before.spec);
    assert_eq!(loaded.selection, before.selection);
    assert_eq!(loaded.revision, before.revision);
    assert_eq!(loaded.sync_state, before.sync_state);
    assert!(loaded.metadata.capture.is_none());
    let connection = Connection::open(&db).unwrap();
    let baseline: Vec<u8> = connection
        .query_row("SELECT baseline FROM xmp_sync", [], |r| r.get(0))
        .unwrap();
    assert_eq!(baseline, b"<original/>");
    drop(catalog);
    assert!(Catalog::open(&db).unwrap().migration_backup().is_none());
}

/// 중간 DDL 실패를 주입하면 이미 실행한 열 추가까지 롤백하고 복구용 v1 백업을 남긴다.
#[test]
fn failed_migration_rolls_back_and_keeps_backup() {
    let (dir, db, before) = legacy_fixture();
    let connection = Connection::open(&db).unwrap();
    connection
        .execute_batch("ALTER TABLE photos ADD COLUMN iso REAL;")
        .unwrap();
    assert!(Catalog::open(&db).is_err());
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(
        connection
            .prepare("SELECT capture_read FROM photos")
            .is_err()
    );
    let id: String = connection
        .query_row("SELECT id FROM photos", [], |r| r.get(0))
        .unwrap();
    assert_eq!(id, before.id.as_str());
    assert!(std::fs::read_dir(dir.path()).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".photo-catalog-before-v10-")
    }));
}

/// 날짜는 UTC 환산이 아닌 카메라 현지 날짜이며 누락 값은 제한된 검색에 섞이지 않는다.
#[test]
fn capture_round_trip_and_combined_search() {
    use photo_catalog::Filter;
    use photo_core::capture::{CaptureMetadata, CaptureTime};
    let (dir, db, raw, mut catalog) = fixture();
    let capture = CaptureMetadata::from_reported(
        [800.0, 0.008, 2.8, 35.0],
        "한글 Prime 35",
        CaptureTime::from_exif(Some("2024:02:29 00:15:00"), Some("+09:00"), 3),
    );
    let photo = catalog
        .register(
            &raw,
            &PhotoMetadata {
                capture: Some(capture.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    let other = dir.path().join("미보고.ARW");
    std::fs::write(&other, b"other").unwrap();
    catalog
        .register(
            &other,
            &PhotoMetadata {
                capture: Some(CaptureMetadata::default()),
                ..Default::default()
            },
        )
        .unwrap();
    drop(catalog);
    let catalog = Catalog::open(&db).unwrap();
    assert_eq!(
        catalog.load(&photo.id).unwrap().metadata.capture,
        Some(capture)
    );
    let mut filter = Filter {
        date_from: "2024-02-29".into(),
        date_to: "2024-02-29".into(),
        iso_min: 800,
        iso_max: 800,
        lens: "prime".into(),
        ..Default::default()
    };
    let page = catalog.search(&filter, 0, 100).unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.photos[0].id, photo.id);
    filter.date_from = "2024-02-28".into();
    filter.date_to = "2024-02-28".into();
    assert_eq!(catalog.search(&filter, 0, 100).unwrap().total, 0);
    filter.date_from = "2023-02-29".into();
    assert!(catalog.search(&filter, 0, 100).is_err());
    assert_eq!(catalog.search(&Filter::default(), 0, 100).unwrap().total, 2);
}

/// 모순된 파생 시각이나 비유한 숫자가 DB 검색에 침투하지 못한다.
#[test]
fn invalid_capture_does_not_replace_existing_metadata() {
    use photo_core::capture::CaptureMetadata;
    let (_dir, _db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let mut capture = CaptureMetadata {
        iso: Some(f32::INFINITY),
        ..Default::default()
    };
    assert!(
        catalog
            .register(
                &raw,
                &PhotoMetadata {
                    capture: Some(capture.clone()),
                    ..Default::default()
                }
            )
            .is_err()
    );
    capture.iso = Some(100.0);
    capture.time.local = Some("2024-01-01T00:00:00".into());
    assert!(
        catalog
            .register(
                &raw,
                &PhotoMetadata {
                    capture: Some(capture),
                    ..Default::default()
                }
            )
            .is_err()
    );
    assert!(catalog.load(&photo.id).unwrap().metadata.capture.is_none());
}

/// 카메라 곡선이 포함된 새 payload도 WAL 백업과 새 연결에서 비트 그대로 복원한다.
#[test]
fn camera_curve_survives_backup_restore() {
    let (dir, _db, raw, mut catalog) = fixture();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let mut spec = edited();
    let look = photo_core::camera_look::CameraLook::new(std::array::from_fn(|i| {
        [((i as f32 / 32.0).sqrt() * 65535.0).round() as u16; 3]
    }))
    .unwrap();
    spec.set_camera_look(Some(look));
    catalog
        .save(&photo.id, photo.revision, &spec, &Selection::default())
        .unwrap();
    let backup = dir.path().join("look-backup.sqlite");
    catalog.backup(&backup).unwrap();
    let restored = Catalog::open(&backup).unwrap().load(&photo.id).unwrap();
    assert_eq!(restored.spec, spec);
}
