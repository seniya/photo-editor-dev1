//! 원본 이동·내용 변경·취소·복원·XMP 충돌 해결의 데이터 보존 회귀.
use photo_catalog::{
    Catalog, Photo, PhotoMetadata, Selection, SourceStatus, XmpChoice, XmpResolution,
};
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

/// 일괄 증거는 모든 후보가 최신일 때만 한 번에 적용되고 편집·선별을 보존한다.
#[test]
fn batch_relink_is_atomic_and_preserves_photo_state() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let old = dir.path().join("old");
    let new = dir.path().join("new");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::create_dir_all(&new).unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    let mut photos = Vec::new();
    for index in 0..2 {
        let path = old.join(format!("photo-{index}.raw"));
        std::fs::write(&path, format!("unique batch raw {index}")).unwrap();
        let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
        catalog.verify_source(&photo.id, || false).unwrap();
        let selection = Selection {
            rating: index + 3,
            ..Default::default()
        };
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(index as f32 + 0.5);
        catalog
            .save(&photo.id, photo.revision, &spec, &selection)
            .unwrap();
        let candidate = new.join(format!("photo-{index}.raw"));
        std::fs::copy(&path, &candidate).unwrap();
        std::fs::write(path.with_extension("xmp"), b"old sidecar bytes").unwrap();
        std::fs::write(candidate.with_extension("xmp"), b"new sidecar bytes").unwrap();
        std::fs::remove_file(path).unwrap();
        photos.push((catalog.load(&photo.id).unwrap(), candidate));
    }
    let sources = catalog.relink_sources(None).unwrap();
    let proofs = sources
        .iter()
        .map(|source| {
            let candidate = photos
                .iter()
                .find(|(photo, _)| photo.id == source.id)
                .unwrap()
                .1
                .clone();
            photo_catalog::verify_relink_candidate(source, &candidate, || false).unwrap()
        })
        .collect::<Vec<_>>();
    let updated = catalog.apply_relink_proofs(&proofs, || false).unwrap();
    assert_eq!(updated.len(), 2);
    for (before, candidate) in photos {
        let after = catalog.load(&before.id).unwrap();
        assert_eq!(after.path, std::fs::canonicalize(candidate).unwrap());
        assert_eq!(after.spec, before.spec);
        assert_eq!(after.selection, before.selection);
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.sync_state, "conflict");
        assert_eq!(
            std::fs::read(before.path.with_extension("xmp")).unwrap(),
            b"old sidecar bytes"
        );
        assert_eq!(
            std::fs::read(after.path.with_extension("xmp")).unwrap(),
            b"new sidecar bytes"
        );
    }
}

/// 적용 직전 한 후보가 바뀌면 다른 후보도 포함해 기존 경로를 모두 유지한다.
#[test]
fn batch_relink_rejects_late_change_without_partial_commit() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let mut candidates = Vec::new();
    for index in 0..2 {
        let source = dir.path().join(format!("old-{index}.raw"));
        std::fs::write(&source, format!("atomic source bytes {index}")).unwrap();
        let photo = catalog
            .register(&source, &PhotoMetadata::default())
            .unwrap();
        catalog.verify_source(&photo.id, || false).unwrap();
        let candidate = dir.path().join(format!("new-{index}.raw"));
        std::fs::copy(&source, &candidate).unwrap();
        candidates.push((photo, candidate));
    }
    let sources = catalog.relink_sources(None).unwrap();
    let proofs = sources
        .iter()
        .map(|source| {
            let candidate = &candidates
                .iter()
                .find(|(photo, _)| photo.id == source.id)
                .unwrap()
                .1;
            photo_catalog::verify_relink_candidate(source, candidate, || false).unwrap()
        })
        .collect::<Vec<_>>();
    std::fs::write(&candidates[1].1, b"late replacement bytes!").unwrap();
    assert!(catalog.apply_relink_proofs(&proofs, || false).is_err());
    for (photo, _) in candidates {
        assert_eq!(catalog.load(&photo.id).unwrap().path, photo.path);
    }
}

/// 적용 직전 취소는 첫 후보 읽기에서 멈추고 모든 기존 위치를 유지한다.
#[test]
fn batch_relink_cancel_preserves_all_locations() {
    let (dir, _db, mut catalog, photo) = fixture();
    catalog.verify_source(&photo.id, || false).unwrap();
    let candidate = dir.path().join("cancel-candidate.raw");
    std::fs::copy(&photo.path, &candidate).unwrap();
    let source = catalog.relink_sources(None).unwrap().remove(0);
    let proof = photo_catalog::verify_relink_candidate(&source, &candidate, || false).unwrap();
    assert!(catalog.apply_relink_proofs(&[proof], || true).is_err());
    assert_eq!(catalog.load(&photo.id).unwrap().path, photo.path);
}

/// 다른 카탈로그 연결이 한 위치를 먼저 바꾸면 오래된 일괄 스냅숏 전체를 거부한다.
#[test]
fn batch_relink_rejects_concurrent_catalog_writer() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let mut entries = Vec::new();
    for index in 0..2 {
        let old = dir.path().join(format!("writer-old-{index}.raw"));
        let first = dir.path().join(format!("writer-first-{index}.raw"));
        let second = dir.path().join(format!("writer-second-{index}.raw"));
        std::fs::write(&old, format!("writer source {index}")).unwrap();
        let photo = catalog.register(&old, &PhotoMetadata::default()).unwrap();
        catalog.verify_source(&photo.id, || false).unwrap();
        std::fs::copy(&old, &first).unwrap();
        std::fs::copy(&old, &second).unwrap();
        entries.push((photo, first, second));
    }
    let sources = catalog.relink_sources(None).unwrap();
    let stale_proofs = sources
        .iter()
        .map(|source| {
            let candidate = &entries
                .iter()
                .find(|(photo, _, _)| photo.id == source.id)
                .unwrap()
                .2;
            photo_catalog::verify_relink_candidate(source, candidate, || false).unwrap()
        })
        .collect::<Vec<_>>();
    let mut writer = Catalog::open(&db).unwrap();
    let changed_source = sources
        .iter()
        .find(|source| source.id == entries[0].0.id)
        .unwrap();
    let first_proof =
        photo_catalog::verify_relink_candidate(changed_source, &entries[0].1, || false).unwrap();
    writer
        .apply_relink_proofs(&[first_proof], || false)
        .unwrap();
    let mut later_edit = EditSpec::neutral();
    later_edit.set_exposure_ev(2.25);
    writer
        .save(
            &entries[1].0.id,
            entries[1].0.revision,
            &later_edit,
            &entries[1].0.selection,
        )
        .unwrap();
    assert!(
        catalog
            .apply_relink_proofs(&stale_proofs, || false)
            .is_err()
    );
    assert_eq!(
        Catalog::open(&db)
            .unwrap()
            .load(&entries[0].0.id)
            .unwrap()
            .path,
        std::fs::canonicalize(&entries[0].1).unwrap()
    );
    assert_eq!(
        Catalog::open(&db)
            .unwrap()
            .load(&entries[1].0.id)
            .unwrap()
            .path,
        entries[1].0.path
    );
    assert_eq!(
        Catalog::open(&db)
            .unwrap()
            .load(&entries[1].0.id)
            .unwrap()
            .spec,
        later_edit
    );
}

/// 지정 인벤토리는 없는 ID를 조용히 누락하지 않고 해시 유무를 그대로 보고한다.
#[test]
fn relink_inventory_is_stable_and_rejects_unknown_ids() {
    let (_dir, _db, mut catalog, photo) = fixture();
    let before = catalog
        .relink_sources(Some(std::slice::from_ref(&photo.id)))
        .unwrap();
    assert_eq!(before.len(), 1);
    assert!(before[0].sha256.is_none());
    catalog.verify_source(&photo.id, || false).unwrap();
    assert!(catalog.relink_sources(None).unwrap()[0].sha256.is_some());
    let unknown = photo_catalog::PhotoId::parse("00000000000000000000000000000000").unwrap();
    assert!(catalog.relink_sources(Some(&[unknown])).is_err());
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

/// 지정 ID 인벤토리는 안정 순서를 지키고 중복·없는 사진을 조용히 누락하지 않는다.
#[test]
fn xmp_batch_inventory_is_stable_and_exact() {
    let (dir, _db, mut catalog, first) = fixture();
    let second_path = dir.path().join("두 번째.NEF");
    std::fs::write(&second_path, b"second raw content").unwrap();
    let second = catalog
        .register(&second_path, &PhotoMetadata::default())
        .unwrap();
    let sources = catalog
        .xmp_review_sources(Some(&[second.id.clone(), first.id.clone()]))
        .unwrap();
    assert_eq!(sources.len(), 2);
    assert!(sources[0].photo.id.as_str() < sources[1].photo.id.as_str());
    assert!(
        catalog
            .xmp_review_sources(Some(&[first.id.clone(), first.id.clone()]))
            .is_err()
    );
    let unknown = photo_catalog::PhotoId::parse("00000000000000000000000000000000").unwrap();
    assert!(catalog.xmp_review_sources(Some(&[unknown])).is_err());
}

/// 외부/카탈로그 선택 묶음은 한 번에 DB에 반영되고 파일 쓰기는 이후 별도로 완료한다.
#[test]
fn xmp_batch_atomically_applies_mixed_choices_before_file_sync() {
    let (dir, db, mut catalog, first) = fixture();
    let second_path = dir.path().join("두 번째.NEF");
    std::fs::write(&second_path, b"second raw content").unwrap();
    let second = catalog
        .register(&second_path, &PhotoMetadata::default())
        .unwrap();
    let mut external_spec = EditSpec::neutral();
    external_spec.set_exposure_ev(-1.5);
    external_spec.set_wb(0.25, -0.5);
    let external_selection = Selection {
        rating: 2,
        flag: 1,
        label: "외부 선택".into(),
    };
    let external = photo_catalog::xmp::merge(
        Some(b"<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:Description rdf:about='' xmlns:dc='http://purl.org/dc/elements/1.1/' dc:rights='keep'/></rdf:RDF></x:xmpmeta>"),
        &external_spec,
        &external_selection,
    )
    .unwrap();
    std::fs::write(first.path.with_extension("xmp"), &external).unwrap();
    let sources = catalog
        .xmp_review_sources(Some(&[first.id.clone(), second.id.clone()]))
        .unwrap();
    let resolutions = sources
        .into_iter()
        .map(|source| {
            let first_source = source.photo.id == first.id;
            XmpResolution {
                source,
                reviewed: first_source.then(|| external.clone().into()),
                choice: if first_source {
                    XmpChoice::External
                } else {
                    XmpChoice::Catalog
                },
            }
        })
        .collect::<Vec<_>>();
    let updated = catalog.resolve_xmp_batch(&resolutions, || false).unwrap();
    assert_eq!(updated.len(), 2);
    let imported = catalog.load(&first.id).unwrap();
    assert_eq!(imported.spec, external_spec);
    assert_eq!(imported.selection, external_selection);
    assert_eq!(imported.sync_state, "synced");
    let kept = catalog.load(&second.id).unwrap();
    assert_eq!(kept.spec, second.spec);
    assert_eq!(kept.sync_state, "pending");
    assert!(!second.path.with_extension("xmp").exists());
    let report = catalog.sync_xmp(&kept.id, kept.revision).unwrap();
    assert_eq!(report.status, photo_catalog::SyncStatus::Synced);
    assert!(second.path.with_extension("xmp").exists());
    drop(catalog);
    let catalog = Catalog::open(&db).unwrap();
    assert_eq!(catalog.load(&first.id).unwrap().spec, external_spec);
    assert_eq!(catalog.load(&second.id).unwrap().spec, second.spec);
    let history: i64 = Connection::open(&db)
        .unwrap()
        .query_row("SELECT count(*) FROM recovery_edits", [], |row| row.get(0))
        .unwrap();
    assert_eq!(history, 2);
}

/// 후속 편집·원문 변경·취소 중 하나라도 있으면 선택 묶음 전체를 보존한다.
#[test]
fn xmp_batch_rejects_stale_or_cancelled_selection_without_partial_commit() {
    let (dir, db, mut catalog, first) = fixture();
    let second_path = dir.path().join("atomic-second.NEF");
    std::fs::write(&second_path, b"atomic second raw").unwrap();
    let second = catalog
        .register(&second_path, &PhotoMetadata::default())
        .unwrap();
    let sources = catalog
        .xmp_review_sources(Some(&[first.id.clone(), second.id.clone()]))
        .unwrap();
    let resolutions = sources
        .into_iter()
        .map(|source| XmpResolution {
            source,
            reviewed: None,
            choice: XmpChoice::Catalog,
        })
        .collect::<Vec<_>>();
    assert!(catalog.resolve_xmp_batch(&resolutions, || true).is_err());
    assert_eq!(catalog.load(&first.id).unwrap().revision, first.revision);
    let mut writer = Catalog::open(&db).unwrap();
    let mut later = first.spec;
    later.set_exposure_ev(2.5);
    writer
        .save(&first.id, first.revision, &later, &first.selection)
        .unwrap();
    assert!(catalog.resolve_xmp_batch(&resolutions, || false).is_err());
    let current = Catalog::open(&db).unwrap();
    assert_eq!(current.load(&first.id).unwrap().spec, later);
    assert_eq!(current.load(&second.id).unwrap().revision, second.revision);
    assert!(!second.path.with_extension("xmp").exists());
    std::fs::write(first.path.with_extension("xmp"), b"late invalid XMP").unwrap();
    assert!(catalog.resolve_xmp_batch(&resolutions, || false).is_err());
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
