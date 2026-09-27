//! 가상 사본(roadmap_131 D4): 원본 공유, 따로 저장되는 편집, XMP 제외, 제거·이름 바꾸기 연동.
use photo_catalog::{Catalog, Filter, PhotoMetadata, Selection};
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

/// 사본은 마스터 경로를 공유하고, 편집을 따로 저장하며, 저장해도 XMP 대기에 들어가지 않는다.
#[test]
fn copy_shares_source_and_keeps_own_edit() {
    let (_dir, mut catalog, master) = catalog();
    let mut mono = EditSpec::neutral();
    mono.set_exposure_ev(0.3);
    let copy = catalog.create_virtual_copy(&master.id, &mono).unwrap();
    assert_eq!(copy.master.as_ref(), Some(&master.id));
    assert_eq!(copy.copy_name, "사본 1");
    assert_eq!(copy.path, master.path);
    assert_eq!(copy.spec, mono);
    assert_eq!(catalog.load(&master.id).unwrap().spec, EditSpec::neutral());

    let page = catalog.search(&Filter::default(), 0, 100).unwrap();
    assert_eq!(page.total, 2);

    let mut next = mono;
    next.set_exposure_ev(1.0);
    catalog
        .save(&copy.id, copy.revision, &next, &Selection::default())
        .unwrap();
    let saved = catalog.load(&copy.id).unwrap();
    assert_eq!(saved.spec, next);
    assert_eq!(saved.sync_state, "synced");
    assert!(
        catalog
            .pending_xmp(10)
            .unwrap()
            .iter()
            .all(|p| p.id != copy.id)
    );
    assert!(catalog.xmp_sync_input(&copy.id, saved.revision).is_err());

    // 사본의 사본은 같은 마스터의 다음 번호다.
    let second = catalog.create_virtual_copy(&copy.id, &next).unwrap();
    assert_eq!(second.master.as_ref(), Some(&master.id));
    assert_eq!(second.copy_name, "사본 2");

    // 경로 정렬에서 마스터 다음에 사본이 번호 순으로 온다(필터가 있어도 사본을 포함한다).
    for filter in [
        Filter::default(),
        Filter {
            text: "a.arw".into(),
            ..Default::default()
        },
    ] {
        let page = catalog.search(&filter, 0, 100).unwrap();
        let ids: Vec<_> = page.photos.iter().map(|p| p.id.clone()).collect();
        assert_eq!(ids, [master.id.clone(), copy.id.clone(), second.id.clone()]);
        assert_eq!(page.total, 3);
    }
}

/// 위치 연산은 마스터를 따른다. 마스터를 제거하면 사본도 함께, 사본만 제거하면 사본만 지운다.
#[test]
fn location_changes_follow_master_and_removal_cascades() {
    let (_dir, mut catalog, master) = catalog();
    let copy = catalog
        .create_virtual_copy(&master.id, &EditSpec::neutral())
        .unwrap();
    catalog.set_online(&copy.id, false).unwrap();
    assert!(!catalog.load(&master.id).unwrap().online);
    catalog.set_online(&master.id, true).unwrap();

    let renamed = catalog
        .rename_file(&copy.id, &master.path, "b.arw")
        .unwrap();
    assert_eq!(renamed.id, master.id);
    assert_eq!(catalog.load(&copy.id).unwrap().path, renamed.path);

    let other = catalog
        .create_virtual_copy(&master.id, &EditSpec::neutral())
        .unwrap();
    assert_eq!(
        catalog
            .remove_photos(std::slice::from_ref(&other.id))
            .unwrap(),
        1
    );
    assert!(catalog.load(&master.id).is_ok());
    assert_eq!(
        catalog
            .remove_photos(std::slice::from_ref(&master.id))
            .unwrap(),
        2
    );
    assert!(catalog.load(&copy.id).is_err());
    assert_eq!(catalog.count().unwrap(), 0);
}

/// v10 DB는 백업 뒤 사본 열을 얻고 기존 사진은 마스터로 남는다.
#[test]
fn v10_database_migrates_to_virtual_copies() {
    let (dir, catalog, photo) = catalog();
    drop(catalog);
    let db = dir.path().join("db");
    {
        let old = rusqlite::Connection::open(&db).unwrap();
        old.execute_batch(
            "DROP INDEX photos_location; DROP INDEX photos_master;
             ALTER TABLE photos DROP COLUMN location_id;
             ALTER TABLE photos DROP COLUMN copy_name;
             ALTER TABLE photos DROP COLUMN master_id;
             PRAGMA user_version=10;",
        )
        .unwrap();
    }
    let mut catalog = Catalog::open(&db).unwrap();
    assert!(catalog.migration_backup().is_some());
    let loaded = catalog.load(&photo.id).unwrap();
    assert!(loaded.master.is_none());
    assert!(loaded.copy_name.is_empty());
    catalog
        .create_virtual_copy(&photo.id, &EditSpec::neutral())
        .unwrap();
}
