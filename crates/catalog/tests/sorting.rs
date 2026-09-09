//! 정렬 방향·누락·동점·페이지·구버전 이행의 사용자 계약을 검사한다.
use photo_catalog::{Catalog, Filter, PhotoMetadata, Selection, SortKey};
use photo_core::{
    capture::{CaptureMetadata, CaptureTime},
    edit::EditSpec,
};
use rusqlite::Connection;

/// 파일명은 디렉터리 순서와 별도로 정렬하고 날짜 누락은 양방향 마지막에 둔다.
#[test]
fn sorts_pages_with_missing_values_and_stable_ties() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let mut ids = Vec::new();
    for (name, day, rating) in [
        ("a/Z.ARW", Some("2024:02:01 12:00:00"), 2),
        ("b/A.ARW", None, 5),
        ("c/A.ARW", Some("2024:01:01 12:00:00"), 2),
    ] {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, name).unwrap();
        let meta = PhotoMetadata {
            capture: Some(CaptureMetadata {
                time: CaptureTime::from_exif(day, None, 0),
                ..Default::default()
            }),
            ..Default::default()
        };
        let photo = catalog.register(&path, &meta).unwrap();
        catalog
            .save(
                &photo.id,
                0,
                &EditSpec::neutral(),
                &Selection {
                    rating,
                    ..Default::default()
                },
            )
            .unwrap();
        ids.push(photo.id);
    }
    // 고정 시각으로 동점·누락을 만들며 실제 시계의 진행에 의존하지 않는다.
    let connection = Connection::open(&db).unwrap();
    connection
        .execute("UPDATE photos SET imported_ms=100", [])
        .unwrap();
    connection
        .execute(
            "UPDATE photos SET imported_ms=NULL WHERE id=?1",
            [ids[1].as_str()],
        )
        .unwrap();
    let rating_tie = if ids[0].as_str() < ids[2].as_str() {
        [0, 2]
    } else {
        [2, 0]
    };
    let name_tie = if ids[1].as_str() < ids[2].as_str() {
        [1, 2]
    } else {
        [2, 1]
    };
    for (sort, descending, expected) in [
        (SortKey::Path, false, [0, 1, 2]),
        (SortKey::Path, true, [2, 1, 0]),
        (SortKey::FileName, false, [name_tie[0], name_tie[1], 0]),
        (SortKey::FileName, true, [0, name_tie[0], name_tie[1]]),
        (SortKey::Captured, false, [2, 0, 1]),
        (SortKey::Captured, true, [0, 2, 1]),
        (SortKey::Imported, false, [rating_tie[0], rating_tie[1], 1]),
        (SortKey::Imported, true, [rating_tie[0], rating_tie[1], 1]),
        (SortKey::Rating, false, [rating_tie[0], rating_tie[1], 1]),
        (SortKey::Rating, true, [1, rating_tie[0], rating_tie[1]]),
    ] {
        let filter = Filter {
            sort,
            descending,
            ..Default::default()
        };
        for (offset, index) in expected.into_iter().enumerate() {
            let page = catalog.search(&filter, offset as u32, 1).unwrap();
            assert_eq!(page.total, 3);
            assert_eq!(
                page.photos[0].id, ids[index],
                "{sort:?} {descending} {offset}"
            );
        }
        let page = catalog
            .search(
                &Filter {
                    rating_min: 5,
                    ..filter
                },
                0,
                100,
            )
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.photos[0].id, ids[1]);
    }
}

/// v2 이행은 가져온 시각을 추측하지 않고 파일명과 편집을 보존하며 백업을 남긴다.
#[test]
fn upgrades_v2_and_preserves_unknown_import_time() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("legacy.sqlite");
    let connection = Connection::open(&db).unwrap();
    connection
        .execute_batch(include_str!("../src/schema.sql"))
        .unwrap();
    connection
        .execute_batch(include_str!("../src/migrations/0002_capture.sql"))
        .unwrap();
    connection
        .execute("INSERT INTO photos(id) VALUES('legacy')", [])
        .unwrap();
    connection.execute("INSERT INTO locations(photo_id,path,byte_size,modified_stamp) VALUES('legacy',?1,10,'0')", ["C:\\오너 사진\\A.ARW"]).unwrap();
    drop(connection);
    let catalog = Catalog::open(&db).unwrap();
    assert!(catalog.migration_backup().unwrap().exists());
    let connection = Connection::open(&db).unwrap();
    let (name, imported): (String, Option<i64>) = connection
        .query_row("SELECT file_name,imported_ms FROM photos", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(name, "A.ARW");
    assert_eq!(imported, None);
}

/// v5 이행은 복합 탐색 인덱스를 만들고 실행 계획을 개인정보 없이 조회한다.
#[test]
fn upgrades_search_indexes_and_reports_query_plan() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let catalog = Catalog::open(&db).unwrap();
    let plan = catalog
        .search_plan(&Filter {
            rating_min: 3,
            flag: Some(1),
            date_from: "2024-01-01".into(),
            date_to: "2024-12-31".into(),
            iso_min: 100,
            iso_max: 1600,
            lens: "prime".into(),
            ..Default::default()
        })
        .unwrap();
    assert!(!plan.is_empty());
    assert!(
        plan.iter()
            .all(|line| !line.contains(dir.path().to_string_lossy().as_ref()))
    );
    let connection = Connection::open(db).unwrap();
    let indexes: Vec<String> = connection
        .prepare("SELECT name FROM sqlite_master WHERE type='index' AND name LIKE 'photos_%' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(indexes.contains(&"photos_shot_local".to_string()));
    assert!(indexes.contains(&"photos_iso".to_string()));
    assert!(indexes.contains(&"photos_lens_nocase".to_string()));
}
