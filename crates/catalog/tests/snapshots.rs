//! 스냅샷(roadmap_131 D3)의 저장 계약과 v9 → v10 이행을 검사한다.
use photo_catalog::{Catalog, PhotoMetadata, SNAPSHOT_NAME_LIMIT};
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

/// 추가·목록·이름 바꾸기·삭제가 사진별로 나뉘고 편집 정본은 바뀌지 않는다.
#[test]
fn add_list_rename_delete_roundtrip() {
    let (_dir, mut catalog, photo) = catalog();
    let mut spec = EditSpec::neutral();
    spec.set_exposure_ev(0.8);
    let first = catalog
        .add_snapshot(&photo.id, " 따뜻하게 ", &spec)
        .unwrap();
    let second = catalog
        .add_snapshot(&photo.id, "원본", &EditSpec::neutral())
        .unwrap();
    let list = catalog.snapshots(&photo.id).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, first);
    assert_eq!(list[0].name, "따뜻하게");
    assert_eq!(list[0].spec, spec);
    assert_eq!(list[1].id, second);
    assert_eq!(catalog.load(&photo.id).unwrap().spec, EditSpec::neutral());

    catalog.rename_snapshot(&photo.id, first, "밝게").unwrap();
    assert_eq!(catalog.snapshots(&photo.id).unwrap()[0].name, "밝게");
    catalog.delete_snapshot(&photo.id, second).unwrap();
    assert_eq!(catalog.snapshots(&photo.id).unwrap().len(), 1);
    assert!(catalog.delete_snapshot(&photo.id, second).is_err());
}

/// 이름은 1~128자이고, 없는 사진에는 만들 수 없으며, 사진을 제거하면 함께 지운다.
#[test]
fn names_are_bounded_and_rows_follow_photo_removal() {
    let (_dir, mut catalog, photo) = catalog();
    let spec = EditSpec::neutral();
    assert!(catalog.add_snapshot(&photo.id, "   ", &spec).is_err());
    let long = "가".repeat(SNAPSHOT_NAME_LIMIT + 1);
    assert!(catalog.add_snapshot(&photo.id, &long, &spec).is_err());
    let missing = photo_catalog::PhotoId::parse(&"0".repeat(32)).unwrap();
    assert!(catalog.add_snapshot(&missing, "x", &spec).is_err());
    catalog.add_snapshot(&photo.id, "하나", &spec).unwrap();
    assert_eq!(
        catalog
            .remove_photos(std::slice::from_ref(&photo.id))
            .unwrap(),
        1
    );
    assert!(catalog.snapshots(&photo.id).unwrap().is_empty());
}

/// v9 DB는 백업을 남기고 스냅샷 표를 얻는다. 기존 사진은 그대로다.
#[test]
fn v9_database_migrates_with_backup() {
    let (dir, catalog, photo) = catalog();
    drop(catalog);
    let db = dir.path().join("db");
    {
        let old = rusqlite::Connection::open(&db).unwrap();
        old.execute_batch("DROP TABLE snapshots; PRAGMA user_version=9;")
            .unwrap();
    }
    let mut catalog = Catalog::open(&db).unwrap();
    let backup = catalog.migration_backup().unwrap().to_path_buf();
    assert!(backup.exists());
    assert_eq!(catalog.load(&photo.id).unwrap().id, photo.id);
    catalog
        .add_snapshot(&photo.id, "이행 후", &EditSpec::neutral())
        .unwrap();
    let version: i64 = rusqlite::Connection::open(&db)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 11);
}
