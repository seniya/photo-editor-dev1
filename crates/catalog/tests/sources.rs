//! 라이브러리 소스(가져오기 단위·폴더·컬렉션)의 사용자 계약과 v8 이행을 검사한다.
use photo_catalog::{Catalog, Filter, PhotoId, PhotoMetadata, Registration, Source};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// 폴더 아래에 내용이 다른 가짜 RAW 파일을 만든다.
fn touch(root: &Path, relative: &str) -> PathBuf {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, relative).unwrap();
    path
}

/// 가져오기 한 번을 시작부터 완료까지 재현한다.
fn import(catalog: &mut Catalog, root: &Path, files: &[PathBuf]) -> i64 {
    let checkpoint = catalog.start_import(root).unwrap();
    let requests = files
        .iter()
        .map(|path| Registration {
            path: path.clone(),
            metadata: PhotoMetadata::default(),
            initial: None,
        })
        .collect();
    let batch = catalog.register_many(requests).unwrap();
    assert!(batch.failures.is_empty());
    catalog
        .finish_import(&std::fs::canonicalize(root).unwrap())
        .unwrap();
    checkpoint.import_id.unwrap()
}

/// 범위만 바꾼 검색의 결과 파일명을 정렬해 돌려준다.
fn names(catalog: &Catalog, source: Source) -> Vec<String> {
    let page = catalog
        .search(
            &Filter {
                source,
                ..Default::default()
            },
            0,
            100,
        )
        .unwrap();
    assert_eq!(page.total as usize, page.photos.len());
    let mut names: Vec<_> = page
        .photos
        .iter()
        .map(|p| p.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// 가져오기마다 새 사진만 그 단위에 속하고, 이미 있는 사진은 처음 단위를 유지한다.
#[test]
fn imports_separate_previous_current_and_later_photos() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = Catalog::open(&dir.path().join("c.sqlite")).unwrap();
    let trip = dir.path().join("trip");
    let a = touch(&trip, "a.arw");
    let b = touch(&trip, "b.arw");
    let first = import(&mut catalog, &trip, &[a.clone(), b.clone()]);
    let home = dir.path().join("home");
    let c = touch(&home, "c.arw");
    let second = import(&mut catalog, &home, &[c]);
    assert_ne!(first, second);
    // 같은 폴더를 다시 가져오면 새로 생긴 파일만 새 단위가 된다.
    let d = touch(&trip, "d.arw");
    let third = import(&mut catalog, &trip, &[a, b, d]);
    assert_ne!(third, first);

    assert_eq!(names(&catalog, Source::Import(first)), ["a.arw", "b.arw"]);
    assert_eq!(names(&catalog, Source::Import(second)), ["c.arw"]);
    assert_eq!(names(&catalog, Source::Import(third)), ["d.arw"]);
    assert_eq!(names(&catalog, Source::All).len(), 4);

    let sources = catalog.sources().unwrap();
    assert_eq!(sources.total, 4);
    let listed: Vec<_> = sources.imports.iter().map(|i| (i.id, i.photos)).collect();
    assert_eq!(listed, [(third, 1), (second, 1), (first, 2)]);
    assert_eq!(sources.latest_import().unwrap().id, third);
    assert!(
        sources
            .imports
            .iter()
            .all(|i| i.finished_ms.is_some() && !i.legacy)
    );
    assert_eq!(
        sources.imports[1].root,
        std::fs::canonicalize(&home).unwrap()
    );
}

/// 중단 뒤 같은 루트를 재개하면 같은 단위에 이어서 등록하고, 아무것도 새로 없으면 목록에서 빠진다.
#[test]
fn resumed_import_keeps_unit_and_empty_import_is_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = Catalog::open(&dir.path().join("c.sqlite")).unwrap();
    let root = dir.path().join("card");
    let a = touch(&root, "a.arw");
    let b = touch(&root, "b.arw");
    let started = catalog.start_import(&root).unwrap();
    catalog
        .register_many(vec![Registration {
            path: a.clone(),
            metadata: PhotoMetadata::default(),
            initial: None,
        }])
        .unwrap();
    // 진행 중인 가져오기는 목록에 나타난다(완료 시각 없음).
    let live = catalog.sources().unwrap();
    assert_eq!(live.latest_import().unwrap().id, started.import_id.unwrap());
    assert_eq!(live.latest_import().unwrap().finished_ms, None);
    let resumed = catalog.start_import(&root).unwrap();
    assert_eq!(resumed.attempt, 2);
    assert_eq!(resumed.import_id, started.import_id);
    let unit = import(&mut catalog, &root, &[a.clone(), b]);
    assert_eq!(unit, started.import_id.unwrap());
    assert_eq!(names(&catalog, Source::Import(unit)), ["a.arw", "b.arw"]);

    let again = import(&mut catalog, &root, &[a]);
    assert_ne!(again, unit);
    let sources = catalog.sources().unwrap();
    assert!(sources.imports.iter().all(|i| i.id != again));
    assert_eq!(sources.latest_import().unwrap().id, unit);
}

/// 직접 연 파일은 그 폴더의 1장짜리 완료 가져오기가 된다.
#[test]
fn single_registration_gets_its_own_finished_import() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = Catalog::open(&dir.path().join("c.sqlite")).unwrap();
    let path = touch(dir.path(), "x/one.arw");
    let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
    let unit = catalog.photo_import(&photo.id).unwrap().unwrap();
    catalog.register(&path, &PhotoMetadata::default()).unwrap();
    assert_eq!(catalog.photo_import(&photo.id).unwrap(), Some(unit));
    let sources = catalog.sources().unwrap();
    assert_eq!(sources.imports.len(), 1);
    assert_eq!(sources.imports[0].photos, 1);
    assert!(sources.imports[0].finished_ms.is_some());
}

/// 폴더 범위는 하위 포함 여부를 지키고 이름이 비슷한 형제 폴더를 섞지 않는다.
#[test]
fn folder_source_respects_recursion_and_sibling_prefixes() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = Catalog::open(&dir.path().join("c.sqlite")).unwrap();
    for name in [
        "2026/a.arw",
        "2026/sub/b.arw",
        "2026/sub/deep/c.arw",
        "2026-x/d.arw",
        "20260/e.arw",
    ] {
        let path = touch(dir.path(), name);
        catalog.register(&path, &PhotoMetadata::default()).unwrap();
    }
    let sources = catalog.sources().unwrap();
    assert!(!sources.folders_truncated);
    let root = sources
        .folders
        .iter()
        .find(|f| {
            f.path
                .ends_with(&format!("2026{}", std::path::MAIN_SEPARATOR))
        })
        .unwrap()
        .clone();
    assert_eq!(root.photos, 1);
    assert_eq!(sources.folders.len(), 5);
    let flat = Source::Folder {
        path: root.path.clone(),
        recursive: false,
    };
    assert_eq!(names(&catalog, flat), ["a.arw"]);
    let tree = Source::Folder {
        path: root.path.clone(),
        recursive: true,
    };
    assert_eq!(names(&catalog, tree), ["a.arw", "b.arw", "c.arw"]);
    // 목록이 만든 형태(구분자로 끝남)가 아니면 검색 입력 오류다.
    let bad = Filter {
        source: Source::Folder {
            path: root.path.trim_end_matches(std::path::MAIN_SEPARATOR).into(),
            recursive: true,
        },
        ..Default::default()
    };
    assert!(catalog.search(&bad, 0, 10).is_err());
}

/// 컬렉션은 사진을 옮기지 않고 모으며, 지워도 사진·다른 컬렉션은 남는다.
#[test]
fn collections_group_without_moving_photos() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = Catalog::open(&dir.path().join("c.sqlite")).unwrap();
    let ids: Vec<PhotoId> = ["a.arw", "b.arw", "c.arw"]
        .iter()
        .map(|name| {
            let path = touch(dir.path(), name);
            catalog
                .register(&path, &PhotoMetadata::default())
                .unwrap()
                .id
        })
        .collect();
    let best = catalog.create_collection("  베스트 ").unwrap();
    let print = catalog.create_collection("인화").unwrap();
    assert!(catalog.create_collection("베스트").is_err());
    assert!(catalog.create_collection("   ").is_err());
    assert!(catalog.create_collection(&"가".repeat(129)).is_err());
    assert_eq!(catalog.add_to_collection(best, &ids[..2]).unwrap(), 2);
    assert_eq!(catalog.add_to_collection(best, &ids[1..]).unwrap(), 1);
    assert_eq!(catalog.add_to_collection(print, &ids[..1]).unwrap(), 1);
    assert!(catalog.add_to_collection(9999, &ids[..1]).is_err());
    assert_eq!(
        names(&catalog, Source::Collection(best)),
        ["a.arw", "b.arw", "c.arw"]
    );
    assert_eq!(catalog.remove_from_collection(best, &ids[..1]).unwrap(), 1);
    assert_eq!(
        names(&catalog, Source::Collection(best)),
        ["b.arw", "c.arw"]
    );

    catalog.rename_collection(best, "최종").unwrap();
    assert!(catalog.rename_collection(best, "인화").is_err());
    let sources = catalog.sources().unwrap();
    let listed: Vec<_> = sources
        .collections
        .iter()
        .map(|c| (c.name.as_str(), c.photos))
        .collect();
    assert_eq!(listed, [("빠른 컬렉션", 0), ("인화", 1), ("최종", 2)]);
    assert!(sources.contains(&Source::Collection(best)));

    catalog.delete_collection(best).unwrap();
    assert!(catalog.delete_collection(best).is_err());
    assert_eq!(names(&catalog, Source::All).len(), 3);
    assert_eq!(names(&catalog, Source::Collection(print)), ["a.arw"]);
    assert!(names(&catalog, Source::Collection(best)).is_empty());
    assert!(
        !catalog
            .sources()
            .unwrap()
            .contains(&Source::Collection(best))
    );
}

/// v8 카탈로그의 사진은 백업 후 "이전 버전에서 가져온 사진" 한 묶음이 되고 폴더로도 찾아진다.
#[test]
fn v8_catalog_upgrades_into_legacy_import() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("old.sqlite");
    let raw = touch(dir.path(), "old/a.arw");
    let raw_text = std::fs::canonicalize(&raw)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    {
        let old = Connection::open(&db).unwrap();
        old.pragma_update(None, "journal_mode", "WAL").unwrap();
        for sql in [
            include_str!("../src/schema.sql"),
            include_str!("../src/migrations/0002_capture.sql"),
            include_str!("../src/migrations/0003_sort.sql"),
            include_str!("../src/migrations/0005_explore.sql"),
            include_str!("../src/migrations/0006_import.sql"),
            include_str!("../src/migrations/0007_history.sql"),
            include_str!("../src/migrations/0008_mask_rasters.sql"),
        ] {
            old.execute_batch(sql).unwrap();
        }
        old.pragma_update(None, "user_version", 8).unwrap();
        old.execute(
            "INSERT INTO photos(id,file_name,imported_ms) VALUES('00112233445566778899aabbccddeeff','a.arw',1000)",
            [],
        )
        .unwrap();
        let id = "00112233445566778899aabbccddeeff";
        let meta = std::fs::metadata(&raw).unwrap();
        let stamp = meta
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        old.execute(
            "INSERT INTO locations(photo_id,path,byte_size,modified_stamp) VALUES(?1,?2,?3,?4)",
            rusqlite::params![id, raw_text, meta.len() as i64, stamp],
        )
        .unwrap();
        let payload = {
            // 중립 편집 payload는 새 카탈로그에서 한 장 등록해 얻는다.
            let scratch = tempfile::tempdir().unwrap();
            let path = touch(scratch.path(), "n.arw");
            let mut fresh = Catalog::open(&scratch.path().join("n.sqlite")).unwrap();
            fresh.register(&path, &PhotoMetadata::default()).unwrap();
            drop(fresh);
            let c = Connection::open(scratch.path().join("n.sqlite")).unwrap();
            c.query_row("SELECT payload FROM edits", [], |r| r.get::<_, Vec<u8>>(0))
                .unwrap()
        };
        old.execute(
            "INSERT INTO edits(photo_id,payload) VALUES(?1,?2)",
            rusqlite::params![id, payload],
        )
        .unwrap();
        old.execute("INSERT INTO selections(photo_id) VALUES(?1)", [id])
            .unwrap();
        old.execute("INSERT INTO xmp_sync(photo_id) VALUES(?1)", [id])
            .unwrap();
    }
    let mut catalog = Catalog::open(&db).unwrap();
    let backup = catalog.migration_backup().unwrap();
    assert!(
        backup
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".photo-catalog-before-v10-")
    );
    let sources = catalog.sources().unwrap();
    assert_eq!(sources.imports.len(), 1);
    let legacy = &sources.imports[0];
    assert!(legacy.legacy && legacy.photos == 1 && legacy.started_ms == 1000);
    assert_eq!(names(&catalog, Source::Import(legacy.id)), ["a.arw"]);
    assert_eq!(sources.folders.len(), 1);
    assert!(raw_text.starts_with(&sources.folders[0].path));
    // 이행 뒤 새 가져오기는 이전 묶음과 분리된다.
    let fresh = touch(dir.path(), "new/b.arw");
    let unit = import(&mut catalog, &dir.path().join("new"), &[fresh]);
    assert_ne!(unit, legacy.id);
    assert_eq!(names(&catalog, Source::Import(unit)), ["b.arw"]);
    drop(catalog);
    // 두 번째 열기는 다시 이행하지 않는다.
    let reopened = Catalog::open(&db).unwrap();
    assert!(reopened.migration_backup().is_none());
    assert_eq!(reopened.sources().unwrap().imports.len(), 2);
}

/// 빠른 컬렉션은 하나이며 넣고 빼기를 토글하고, 비울 수는 있지만 이름 변경·삭제는 거부한다.
#[test]
fn quick_collection_toggles_and_cannot_be_renamed_or_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("c.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let ids: Vec<PhotoId> = ["a.arw", "b.arw"]
        .iter()
        .map(|name| {
            let path = touch(dir.path(), name);
            catalog
                .register(&path, &PhotoMetadata::default())
                .unwrap()
                .id
        })
        .collect();
    let quick = catalog
        .sources()
        .unwrap()
        .quick_collection()
        .unwrap()
        .clone();
    assert_eq!(quick.name, photo_catalog::QUICK_COLLECTION_NAME);
    assert_eq!(
        catalog.toggle_in_collection(quick.id, &ids[..1]).unwrap(),
        (1, 0)
    );
    assert_eq!(
        catalog.toggle_in_collection(quick.id, &ids).unwrap(),
        (1, 1)
    );
    assert_eq!(names(&catalog, Source::Collection(quick.id)), ["b.arw"]);
    assert!(catalog.rename_collection(quick.id, "다른 이름").is_err());
    assert!(catalog.delete_collection(quick.id).is_err());
    assert!(
        catalog
            .create_collection(photo_catalog::QUICK_COLLECTION_NAME)
            .is_err()
    );
    assert_eq!(catalog.clear_collection(quick.id).unwrap(), 1);
    assert!(names(&catalog, Source::Collection(quick.id)).is_empty());
    drop(catalog);
    // 다시 열어도 빠른 컬렉션은 하나다.
    let reopened = Catalog::open(&db).unwrap();
    let sources = reopened.sources().unwrap();
    assert_eq!(sources.collections.iter().filter(|c| c.quick).count(), 1);
    assert_eq!(sources.quick_collection().unwrap().id, quick.id);
}

/// 카탈로그에서 제거는 원본 파일을 남기고 그 사진의 모든 행만 지운다. 같은 묶음의 다른 사진 기록과
/// 무결성은 유지되며, 같은 경로를 다시 등록하면 새 ID·새 가져오기로 들어온다.
#[test]
fn removing_photos_keeps_files_and_other_photos_intact() {
    use photo_catalog::{DatabaseCheck, EditJournal, Selection};
    use photo_core::edit::EditSpec;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("c.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let paths: Vec<_> = ["a.arw", "b.arw", "c.arw"]
        .iter()
        .map(|name| touch(dir.path(), name))
        .collect();
    let photos: Vec<_> = paths
        .iter()
        .map(|path| catalog.register(path, &PhotoMetadata::default()).unwrap())
        .collect();
    let mut edited = EditSpec::neutral();
    edited.set_exposure_ev(0.5);
    for photo in &photos[..2] {
        let journal = EditJournal {
            cursor: 1,
            specs: vec![photo.spec, edited],
        };
        catalog
            .save_with_journal(
                &photo.id,
                photo.revision,
                &edited,
                &Selection {
                    rating: 3,
                    ..Default::default()
                },
                Some(&journal),
                Some("0123456789abcdef0123456789abcdef"),
            )
            .unwrap();
    }
    let best = catalog.create_collection("베스트").unwrap();
    catalog
        .add_to_collection(best, &[photos[0].id.clone(), photos[1].id.clone()])
        .unwrap();
    let unknown = PhotoId::parse("ffffffffffffffffffffffffffffffff").unwrap();
    assert_eq!(
        catalog
            .remove_photos(&[photos[0].id.clone(), unknown])
            .unwrap(),
        1
    );
    assert!(paths[0].exists());
    assert!(catalog.load(&photos[0].id).is_err());
    assert_eq!(catalog.load(&photos[1].id).unwrap().selection.rating, 3);
    assert_eq!(names(&catalog, Source::All), ["b.arw", "c.arw"]);
    assert_eq!(names(&catalog, Source::Collection(best)), ["b.arw"]);
    let integrity = catalog.integrity_snapshot(DatabaseCheck::Quick).unwrap();
    assert!(integrity.healthy(), "{:?}", integrity.issues);
    {
        let raw = Connection::open(&db).unwrap();
        let operations: i64 = raw
            .query_row("SELECT count(*) FROM edit_operations WHERE operation='0123456789abcdef0123456789abcdef'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(operations, 1);
        for table in [
            "locations",
            "edits",
            "selections",
            "xmp_sync",
            "edit_history",
        ] {
            let left: i64 = raw
                .query_row(
                    &format!("SELECT count(*) FROM {table} WHERE photo_id=?1"),
                    [photos[0].id.as_str()],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(left, 0, "{table}");
        }
    }
    let again = catalog
        .register(&paths[0], &PhotoMetadata::default())
        .unwrap();
    assert_ne!(again.id, photos[0].id);
    assert_eq!(again.revision, 0);
    assert!(
        catalog
            .remove_photos(&vec![photos[1].id.clone(); 1001])
            .is_err()
    );
}

/// 스마트 컬렉션은 조건 문자열을 그대로 보존하고 이름 중복·크기·개수 상한을 지킨다.
#[test]
fn smart_collections_store_opaque_filters_with_limits() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("c.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let filter = r#"{"version":1,"filter":{"rating_min":4}}"#;
    let id = catalog
        .create_smart_collection(" 별 4개 이상 ", filter)
        .unwrap();
    assert!(
        catalog
            .create_smart_collection("별 4개 이상", filter)
            .is_err()
    );
    assert!(catalog.create_smart_collection("빈 조건", "").is_err());
    assert!(
        catalog
            .create_smart_collection(
                "큰 조건",
                &"x".repeat(photo_catalog::SMART_FILTER_LIMIT + 1)
            )
            .is_err()
    );
    drop(catalog);
    let mut catalog = Catalog::open(&db).unwrap();
    let smart = catalog.sources().unwrap().smart;
    assert_eq!(smart.len(), 1);
    assert_eq!((smart[0].id, smart[0].name.as_str()), (id, "별 4개 이상"));
    assert_eq!(smart[0].filter, filter);
    for index in 1..photo_catalog::SMART_COLLECTION_LIMIT {
        catalog
            .create_smart_collection(&format!("조건 {index}"), filter)
            .unwrap();
    }
    assert!(catalog.create_smart_collection("넘침", filter).is_err());
    catalog.delete_smart_collection(id).unwrap();
    assert!(catalog.delete_smart_collection(id).is_err());
    assert_eq!(
        catalog.sources().unwrap().smart.len(),
        photo_catalog::SMART_COLLECTION_LIMIT - 1
    );
}
