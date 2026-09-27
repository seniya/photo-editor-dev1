//! 사진 정보(roadmap_131 C8): 저장·검색·XMP dc: 기록·가져오기 심기·사본·이행.
use photo_catalog::{Catalog, Filter, Info, InitialState, PhotoMetadata, Registration, Selection};
use photo_core::edit::EditSpec;

/// 가짜 RAW 한 장을 등록한 새 카탈로그.
fn catalog() -> (tempfile::TempDir, Catalog, photo_catalog::Photo) {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("a.arw");
    std::fs::write(&raw, b"raw").unwrap();
    let mut catalog = Catalog::open(&dir.path().join("db")).unwrap();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    (dir, catalog, photo)
}

/// 예시 정보.
fn sample() -> Info {
    Info {
        title: "호수 마을".into(),
        caption: "겨울 오후".into(),
        copyright: "© 오너".into(),
        keywords: vec!["드론".into(), "겨울".into()],
    }
}

/// 정보는 저장·다시 읽기·검색되고, 저장하면 XMP 대기가 되며 동기화는 dc:로 쓴다.
#[test]
fn info_is_stored_searchable_and_synced_to_xmp() {
    let (_dir, mut catalog, photo) = catalog();
    assert!(catalog.load(&photo.id).unwrap().info.is_none());
    let saved = catalog.set_info(&photo.id, &sample()).unwrap();
    assert_eq!(saved.info, Some(sample()));
    assert_eq!(saved.sync_state, "pending");
    assert_eq!(saved.revision, photo.revision, "편집 revision은 그대로다");
    for text in ["드론", "호수", "겨울 오후"] {
        let page = catalog
            .search(
                &Filter {
                    text: text.into(),
                    ..Default::default()
                },
                0,
                10,
            )
            .unwrap();
        assert_eq!(page.total, 1, "{text}");
    }
    let report = catalog.sync_xmp(&photo.id, saved.revision).unwrap();
    assert_eq!(report.status.as_str(), "synced", "{:?}", report.message);
    let xmp = std::fs::read(photo.path.with_extension("xmp")).unwrap();
    let text = String::from_utf8(xmp.clone()).unwrap();
    assert!(
        text.contains("dc:subject") && text.contains("드론"),
        "{text}"
    );
    assert_eq!(
        photo_catalog::xmp::parse(&xmp).unwrap().info,
        Some(sample())
    );

    let bad = Info {
        keywords: vec![" 공백".into()],
        ..Default::default()
    };
    assert!(catalog.set_info(&photo.id, &bad).is_err());
    assert_eq!(Info::parse_keywords("a, b;A\nc,,"), ["a", "b", "c"]);
}

/// 동기화 준비 뒤 정보가 바뀌면 공개하지 않고 대기로 남는다.
#[test]
fn info_change_during_sync_keeps_pending() {
    let (_dir, mut catalog, photo) = catalog();
    let saved = catalog.set_info(&photo.id, &sample()).unwrap();
    let prepared = catalog
        .xmp_sync_input(&photo.id, saved.revision)
        .unwrap()
        .prepare();
    let mut next = sample();
    next.title = "바뀐 제목".into();
    catalog.set_info(&photo.id, &next).unwrap();
    assert!(catalog.finish_xmp_sync(prepared).is_err());
    assert_eq!(catalog.load(&photo.id).unwrap().sync_state, "pending");
}

/// 가져오기의 XMP 정보는 한 번만 심고, 가상 사본은 정보를 복사하되 XMP 대기를 만들지 않는다.
/// 사진을 제거하면 정보도 지운다.
#[test]
fn import_seed_copy_and_removal() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("b.arw");
    std::fs::write(&raw, b"raw").unwrap();
    let mut catalog = Catalog::open(&dir.path().join("db")).unwrap();
    let batch = catalog
        .register_many(vec![Registration {
            path: raw,
            metadata: PhotoMetadata::default(),
            initial: Some(InitialState {
                spec: EditSpec::neutral(),
                selection: Selection::default(),
                baseline: None,
                warning: None,
                info: Some(sample()),
            }),
        }])
        .unwrap();
    let master = batch.photos[0].clone();
    assert_eq!(catalog.load(&master.id).unwrap().info, Some(sample()));
    let mut other = sample();
    other.title = "다른".into();
    catalog.import_info(&master.id, &other).unwrap();
    assert_eq!(
        catalog.load(&master.id).unwrap().info,
        Some(sample()),
        "DB 값 우선"
    );

    let copy = catalog
        .create_virtual_copy(&master.id, &EditSpec::neutral())
        .unwrap();
    assert_eq!(copy.info, Some(sample()));
    let copy = catalog.set_info(&copy.id, &other).unwrap();
    assert_eq!(copy.sync_state, "synced", "사본은 XMP를 쓰지 않는다");
    assert_eq!(catalog.load(&master.id).unwrap().info, Some(sample()));

    catalog
        .remove_photos(std::slice::from_ref(&master.id))
        .unwrap();
    let rows: i64 = rusqlite::Connection::open(dir.path().join("db"))
        .unwrap()
        .query_row("SELECT count(*) FROM photo_info", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

/// v11 DB는 백업 뒤 정보 표를 얻는다.
#[test]
fn v11_database_migrates_to_info() {
    let (dir, catalog, photo) = catalog();
    drop(catalog);
    let db = dir.path().join("db");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("DROP TABLE photo_info; PRAGMA user_version=11;")
        .unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    assert!(catalog.migration_backup().is_some());
    catalog.set_info(&photo.id, &sample()).unwrap();
}
