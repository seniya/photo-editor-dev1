//! 원본 이동·내용 변경·취소·복원·XMP 충돌 해결의 데이터 보존 회귀.
use photo_catalog::{Catalog, Photo, PhotoMetadata, Selection, SourceStatus, XmpChoice};
use photo_core::edit::EditSpec;
use rusqlite::Connection;
use std::path::PathBuf;

/// 별점과 보정을 가진 독립 카탈로그를 만들어 실제 사용자 파일을 건드리지 않는다.
fn fixture() -> (tempfile::TempDir, PathBuf, Catalog, Photo) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let raw = dir.path().join("원본 사진.ARW");
    std::fs::write(&raw, b"unique raw content").unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let mut edit = EditSpec::neutral();
    edit.set_exposure_ev(1.25);
    catalog
        .save(
            &photo.id,
            0,
            &edit,
            &Selection {
                rating: 4,
                ..Default::default()
            },
        )
        .unwrap();
    let photo = catalog.load(&photo.id).unwrap();
    (dir, db, catalog, photo)
}

/// 이동한 파일은 mtime이 달라도 내용이 같으면 연결하고 새 XMP를 자동 덮지 않는다.
#[test]
fn reconnects_identical_content_and_preserves_edit_after_restart() {
    let (dir, db, mut catalog, before) = fixture();
    assert_eq!(
        catalog.verify_source(&before.id, || false).unwrap(),
        SourceStatus::Online
    );
    let moved = dir.path().join("다른 드라이브 대체 사진.ARW");
    std::fs::copy(&before.path, &moved).unwrap();
    std::fs::remove_file(&before.path).unwrap();
    assert_eq!(
        catalog.verify_source(&before.id, || false).unwrap(),
        SourceStatus::Missing
    );
    let bad = dir.path().join("wrong.ARW");
    std::fs::write(&bad, b"wrong raw content!").unwrap();
    assert!(
        catalog
            .relink(&before.id, &before.path, &bad, || false)
            .is_err()
    );
    assert!(
        catalog
            .relink(&before.id, &before.path, &moved, || true)
            .is_err()
    );
    let photo = catalog
        .relink(&before.id, &before.path, &moved, || false)
        .unwrap();
    assert!(photo.online);
    assert_eq!(photo.sync_state, "conflict");
    assert_eq!(photo.spec, before.spec);
    assert_eq!(photo.selection, before.selection);
    assert_eq!(photo.revision, before.revision);
    drop(catalog);
    let catalog = Catalog::open(&db).unwrap();
    assert_eq!(
        catalog.load(&before.id).unwrap().path,
        std::fs::canonicalize(moved).unwrap()
    );
    assert_eq!(catalog.count().unwrap(), 1);
}

/// 내용 증거 부재·이미 등록한 경로·읽기 취소는 기존 연결을 유지한다.
#[test]
fn refuses_unproven_or_already_registered_reconnection() {
    let (dir, _db, mut catalog, photo) = fixture();
    let other = dir.path().join("copy.ARW");
    std::fs::copy(&photo.path, &other).unwrap();
    assert!(
        catalog
            .relink(&photo.id, &photo.path, &other, || false)
            .is_err()
    );
    assert!(catalog.verify_source(&photo.id, || true).is_err());
    catalog.verify_source(&photo.id, || false).unwrap();
    let copy = catalog.register(&other, &PhotoMetadata::default()).unwrap();
    assert!(
        catalog
            .relink(&photo.id, &photo.path, &other, || false)
            .is_err()
    );
    assert_eq!(catalog.load(&photo.id).unwrap().path, photo.path);
    assert_ne!(copy.id, photo.id);
}

/// 크기·수정시각이 같아도 저장한 내용 해시와 다르면 변경을 감지한다.
#[test]
fn full_verification_detects_change_hidden_from_fast_stamp() {
    let (_dir, _db, mut catalog, photo) = fixture();
    catalog.verify_source(&photo.id, || false).unwrap();
    let modified = std::fs::metadata(&photo.path).unwrap().modified().unwrap();
    std::fs::write(&photo.path, b"different content!").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&photo.path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_eq!(
        catalog.verify_source(&photo.id, || false).unwrap(),
        SourceStatus::Changed
    );
    assert_eq!(catalog.load(&photo.id).unwrap().spec, photo.spec);
    assert!(!catalog.load(&photo.id).unwrap().online);
    assert!(
        catalog
            .register(&photo.path, &PhotoMetadata::default())
            .is_err()
    );
    assert!(catalog.sync_xmp(&photo.id, photo.revision).is_err());
}

/// 복원은 새 파일로만 공개하고 손상·다른 앱·기존 파일을 거부한다.
#[test]
fn restore_validates_backup_without_overwriting_existing_files() {
    let (dir, db, catalog, photo) = fixture();
    let backup = dir.path().join("backup.sqlite");
    catalog.backup(&backup).unwrap();
    let bytes = std::fs::read(&backup).unwrap();
    let restored = dir.path().join("restored.sqlite");
    let recovered = Catalog::restore_backup(&backup, &restored).unwrap();
    recovered.validate().unwrap();
    assert_eq!(recovered.load(&photo.id).unwrap().spec, photo.spec);
    assert_eq!(std::fs::read(&backup).unwrap(), bytes);
    assert!(Catalog::restore_backup(&backup, &db).is_err());
    let corrupt = dir.path().join("corrupt.sqlite");
    catalog.backup(&corrupt).unwrap();
    let conn = Connection::open(&corrupt).unwrap();
    conn.execute("UPDATE edits SET payload=x'0011'", [])
        .unwrap();
    drop(conn);
    let dest = dir.path().join("must-not-exist.sqlite");
    assert!(Catalog::restore_backup(&corrupt, &dest).is_err());
    assert!(!dest.exists());
    let foreign = dir.path().join("foreign.sqlite");
    Connection::open(&foreign).unwrap();
    assert!(Catalog::restore_backup(&foreign, &dest).is_err());
    assert!(!dest.exists());
}

/// 검토 원문과 버전을 재확인하고 두 선택 모두 이전 편집·외부 원문을 보관한다.
#[test]
fn resolves_reviewed_xmp_and_keeps_recovery_history() {
    let (_dir, db, mut catalog, photo) = fixture();
    let mut external = EditSpec::neutral();
    external.set_exposure_ev(-0.75);
    let bytes = photo_core::xmp::to_xmp(&external).into_bytes();
    std::fs::write(photo.path.with_extension("xmp"), &bytes).unwrap();
    assert!(
        catalog
            .resolve_xmp(
                &photo.id,
                photo.revision,
                Some(b"stale"),
                XmpChoice::External
            )
            .is_err()
    );
    let updated = catalog
        .resolve_xmp(&photo.id, photo.revision, Some(&bytes), XmpChoice::External)
        .unwrap();
    assert_eq!(updated.spec, external);
    assert_eq!(updated.sync_state, "synced");
    assert_eq!(
        std::fs::read(photo.path.with_extension("xmp")).unwrap(),
        bytes
    );
    assert!(
        catalog
            .resolve_xmp(&photo.id, photo.revision, Some(&bytes), XmpChoice::Catalog)
            .is_err()
    );
    let restored = catalog
        .resolve_xmp(
            &photo.id,
            updated.revision,
            Some(&bytes),
            XmpChoice::Catalog,
        )
        .unwrap();
    assert_eq!(restored.spec, external);
    assert_eq!(restored.sync_state, "pending");
    let conn = Connection::open(&db).unwrap();
    let (count, rating, original): (i64, u8, Vec<u8>) = conn
        .query_row(
            "SELECT count(*),min(rating),external_xmp FROM recovery_edits",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(count, 2);
    assert_eq!(rating, 0);
    assert_eq!(original, bytes);
    let first_rating: u8 = conn
        .query_row(
            "SELECT rating FROM recovery_edits ORDER BY recovery_id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(first_rating, 4);
}

/// 재현용 해시는 전체 원본 확인 후 반환하며 재시작·취소·동일 크기 변조를 구분한다.
#[test]
fn verified_hash_matches_source_and_refuses_mutation() {
    use sha2::{Digest, Sha256};
    let (_dir, db, mut catalog, photo) = fixture();
    let expected = format!("{:x}", Sha256::digest(std::fs::read(&photo.path).unwrap()));
    assert!(catalog.verified_source_hash(&photo.id, || true).is_err());
    assert_eq!(
        catalog.verified_source_hash(&photo.id, || false).unwrap(),
        expected
    );
    drop(catalog);
    let mut catalog = Catalog::open(&db).unwrap();
    assert_eq!(
        catalog.verified_source_hash(&photo.id, || false).unwrap(),
        expected
    );
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&photo.path)
        .unwrap();
    let modified = file.metadata().unwrap().modified().unwrap();
    std::fs::write(&photo.path, b"changed raw bytes!").unwrap();
    file.set_modified(modified).unwrap();
    assert!(catalog.verified_source_hash(&photo.id, || false).is_err());
    assert_eq!(catalog.load(&photo.id).unwrap().spec, photo.spec);
}
