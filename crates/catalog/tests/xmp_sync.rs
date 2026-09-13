//! 실제 파일·두 DB 연결·오류 주입으로 XMP의 보존과 재시도를 검증한다.
use photo_catalog::{Catalog, CatalogError, Photo, PhotoMetadata, Selection, SyncStatus, xmp};
use photo_core::edit::EditSpec;
use rusqlite::Connection;
use std::{fs, path::PathBuf};

/// 원본·선별·외부 XMP를 담은 임시 카탈로그를 만든다.
fn fixture(with_sidecar: bool) -> (tempfile::TempDir, PathBuf, Photo, Catalog) {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("한글 사진.ARW");
    fs::write(&raw, b"source raw").unwrap();
    let db = dir.path().join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let bytes = if with_sidecar {
        let text = photo_core::xmp::to_xmp(&EditSpec::neutral()).replace("</rdf:Description>", "<dc:subject xmlns:dc='http://purl.org/dc/elements/1.1/'>원문 &amp; 키워드</dc:subject></rdf:Description>");
        fs::write(raw.with_extension("xmp"), &text).unwrap();
        Some(text.into_bytes())
    } else {
        None
    };
    let photo = catalog
        .initialize_state(
            &photo.id,
            &EditSpec::neutral(),
            &Selection::default(),
            bytes.as_deref(),
            None,
        )
        .unwrap();
    (dir, db, photo, catalog)
}

/// DB 변경은 외부 XMP 성공보다 먼저 완료한다.
fn save(catalog: &mut Catalog, photo: &Photo) -> Photo {
    let mut spec = EditSpec::neutral();
    spec.set_exposure_ev(1.25);
    spec.set_hsl_band(2, 0.1, 0.2, -0.3);
    let selection = Selection {
        rating: 4,
        flag: -1,
        label: "검토 & 선택".into(),
    };
    catalog
        .save(&photo.id, photo.revision, &spec, &selection)
        .unwrap();
    catalog.load(&photo.id).unwrap()
}

/// 원문 미지 필드를 유지하고 이전 문서 백업과 새 기준·버전을 함께 남긴다.
#[test]
fn sync_preserves_unknown_fields_and_previous_document() {
    let (_dir, db, photo, mut catalog) = fixture(true);
    let original = fs::read(photo.path.with_extension("xmp")).unwrap();
    let photo = save(&mut catalog, &photo);
    let report = catalog.sync_xmp(&photo.id, photo.revision).unwrap();
    assert_eq!(report.status, SyncStatus::Synced);
    assert_eq!(fs::read(report.backup.unwrap()).unwrap(), original);
    let bytes = fs::read(photo.path.with_extension("xmp")).unwrap();
    assert!(
        std::str::from_utf8(&bytes)
            .unwrap()
            .contains("원문 &amp; 키워드")
    );
    let imported = xmp::parse(&bytes).unwrap();
    assert_eq!(imported.spec, photo.spec);
    assert_eq!(imported.selection, photo.selection);
    let (baseline, revision): (Vec<u8>, i64) = Connection::open(db)
        .unwrap()
        .query_row("SELECT baseline,synced_revision FROM xmp_sync", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(baseline, bytes);
    assert_eq!(revision, photo.revision);
}

/// 외부 변경이 같은 길이·mtime여도 원문 바이트가 다르면 덮어쓰지 않는다.
#[test]
fn external_change_with_same_size_and_time_is_a_conflict() {
    let (_dir, _db, photo, mut catalog) = fixture(true);
    let path = photo.path.with_extension("xmp");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let external = fs::read_to_string(&path)
        .unwrap()
        .replace("0.000000", "2.000000");
    fs::write(&path, &external).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let photo = save(&mut catalog, &photo);
    let report = catalog.sync_xmp(&photo.id, photo.revision).unwrap();
    assert_eq!(report.status, SyncStatus::Conflict);
    assert_eq!(fs::read_to_string(path).unwrap(), external);
    assert_eq!(catalog.load(&photo.id).unwrap().spec, photo.spec);
    assert!(catalog.pending_xmp(16).unwrap().is_empty());
}

/// 신규 XMP 위치에 다른 문서가 생기면 noclobber 의미로 보존한다.
#[test]
fn newly_created_external_sidecar_is_not_overwritten() {
    let (_dir, _db, photo, mut catalog) = fixture(false);
    let photo = save(&mut catalog, &photo);
    fs::write(photo.path.with_extension("xmp"), b"external").unwrap();
    assert_eq!(
        catalog.sync_xmp(&photo.id, photo.revision).unwrap().status,
        SyncStatus::Conflict
    );
    assert_eq!(
        fs::read(photo.path.with_extension("xmp")).unwrap(),
        b"external"
    );
}

/// 원본 분리·교체·동명 JPEG가 있어도 DB의 편집을 잃지 않는다.
#[test]
fn offline_replaced_and_shared_sidecar_sources_are_preserved() {
    for failure in ["offline", "replaced", "jpeg"] {
        let (_dir, _db, photo, mut catalog) = fixture(false);
        let photo = save(&mut catalog, &photo);
        match failure {
            "offline" => fs::remove_file(&photo.path).unwrap(),
            "replaced" => fs::write(&photo.path, b"different raw contents").unwrap(),
            _ => fs::write(photo.path.with_extension("JPG"), b"jpeg").unwrap(),
        }
        assert_ne!(
            catalog.sync_xmp(&photo.id, photo.revision).unwrap().status,
            SyncStatus::Synced
        );
        assert!(!photo.path.with_extension("xmp").exists());
        assert_eq!(catalog.load(&photo.id).unwrap().spec, photo.spec);
    }
}

/// 읽기 전용 XMP를 권한 우회로 교체하지 않는다. 수정 후 명시적으로 재시도할 수 있다.
#[test]
fn read_only_sidecar_can_be_retried_after_permission_is_restored() {
    let (_dir, _db, photo, mut catalog) = fixture(true);
    let path = photo.path.with_extension("xmp");
    let original = fs::read(&path).unwrap();
    let permissions = fs::metadata(&path).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let photo = save(&mut catalog, &photo);
    let report = catalog.sync_xmp(&photo.id, photo.revision).unwrap();
    fs::set_permissions(&path, permissions).unwrap();
    assert_eq!(report.status, SyncStatus::Failed);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        catalog.sync_xmp(&photo.id, photo.revision).unwrap().status,
        SyncStatus::Synced
    );
}

/// 오래된 동기화 요청은 새 DB 편집의 파일을 덮거나 대기 상태를 지우지 않는다.
#[test]
fn stale_sync_request_cannot_clear_newer_pending_edit() {
    let (_dir, _db, photo, mut catalog) = fixture(false);
    let photo = save(&mut catalog, &photo);
    let next = catalog
        .save(
            &photo.id,
            photo.revision,
            &EditSpec::neutral(),
            &Selection::default(),
        )
        .unwrap();
    assert!(matches!(
        catalog.sync_xmp(&photo.id, photo.revision),
        Err(CatalogError::Conflict)
    ));
    assert_eq!(catalog.load(&photo.id).unwrap().revision, next);
    assert_eq!(catalog.load(&photo.id).unwrap().sync_state, "pending");
    assert!(!photo.path.with_extension("xmp").exists());
}

/// 파일 교체 후 DB 완료 기록 실패를 주입하고 재시작 시 중복 교체 없이 복구한다.
#[test]
fn restart_recovers_replace_before_database_acknowledgement() {
    let (_dir, db, photo, mut catalog) = fixture(true);
    let photo = save(&mut catalog, &photo);
    let connection = Connection::open(&db).unwrap();
    connection.execute_batch("CREATE TRIGGER fail_sync BEFORE UPDATE ON xmp_sync WHEN NEW.state='synced' BEGIN SELECT RAISE(ABORT, 'injected'); END;").unwrap();
    assert!(catalog.sync_xmp(&photo.id, photo.revision).is_err());
    assert_eq!(catalog.load(&photo.id).unwrap().sync_state, "pending");
    let written = fs::read(photo.path.with_extension("xmp")).unwrap();
    assert_eq!(xmp::parse(&written).unwrap().spec, photo.spec);
    connection.execute_batch("DROP TRIGGER fail_sync;").unwrap();
    drop(catalog);
    let mut catalog = Catalog::open(&db).unwrap();
    let report = catalog.sync_xmp(&photo.id, photo.revision).unwrap();
    assert_eq!(report.status, SyncStatus::Synced);
    assert!(report.backup.is_none());
    assert_eq!(fs::read(photo.path.with_extension("xmp")).unwrap(), written);
}

/// 처음 가져온 문서는 편집 전까지 그대로 두고, 편집한 뒤에만 대기 작업을 만든다.
#[test]
fn initial_import_does_not_schedule_an_unchanged_sidecar_write() {
    let (_dir, _db, photo, mut catalog) = fixture(false);
    assert!(catalog.pending_xmp(16).unwrap().is_empty());
    save(&mut catalog, &photo);
    assert_eq!(catalog.pending_xmp(16).unwrap().len(), 1);
}

/// 심볼릭 링크 XMP는 대상과 링크 모두 보존한다.
#[cfg(unix)]
#[test]
fn symlink_sidecar_is_not_followed_or_replaced() {
    let (dir, _db, photo, mut catalog) = fixture(false);
    let other = dir.path().join("external.xml");
    fs::write(&other, b"do not alter").unwrap();
    std::os::unix::fs::symlink(&other, photo.path.with_extension("xmp")).unwrap();
    let photo = save(&mut catalog, &photo);
    assert_eq!(
        catalog.sync_xmp(&photo.id, photo.revision).unwrap().status,
        SyncStatus::Conflict
    );
    assert!(
        fs::symlink_metadata(photo.path.with_extension("xmp"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read(other).unwrap(), b"do not alter");
}

/// 유실 sidecar는 저장된 baseline의 비소유 원문을 되살리고 DB 편집 revision은 유지한다.
#[test]
fn rebuild_missing_sidecar_preserves_stored_foreign_bytes() {
    let (_dir, db, photo, mut catalog) = fixture(true);
    let photo = save(&mut catalog, &photo);
    assert_eq!(
        catalog.sync_xmp(&photo.id, photo.revision).unwrap().status,
        SyncStatus::Synced
    );
    let source = catalog
        .xmp_rebuild_sources(Some(std::slice::from_ref(&photo.id)))
        .unwrap()
        .remove(0);
    fs::remove_file(photo.path.with_extension("xmp")).unwrap();
    let report = catalog.rebuild_xmp(&source, None).unwrap();
    assert_eq!(report.status, SyncStatus::Synced);
    let bytes = fs::read(photo.path.with_extension("xmp")).unwrap();
    assert!(
        std::str::from_utf8(&bytes)
            .unwrap()
            .contains("원문 &amp; 키워드")
    );
    let state = xmp::parse(&bytes).unwrap();
    assert_eq!(state.spec, photo.spec);
    assert_eq!(state.selection, photo.selection);
    assert_eq!(catalog.load(&photo.id).unwrap().revision, photo.revision);
    let baseline: Vec<u8> = Connection::open(db)
        .unwrap()
        .query_row("SELECT baseline FROM xmp_sync", [], |row| row.get(0))
        .unwrap();
    assert_eq!(baseline, bytes);
}

/// 첫 writer 뒤의 오래된 두 번째 계획은 같은 파일조차 다시 공개하거나 DB 완료를 덮지 않는다.
#[test]
fn stale_second_rebuild_writer_is_rejected() {
    let (_dir, db, photo, mut first) = fixture(false);
    let photo = save(&mut first, &photo);
    let source = first
        .xmp_rebuild_sources(Some(std::slice::from_ref(&photo.id)))
        .unwrap()
        .remove(0);
    let mut second = Catalog::open(&db).unwrap();
    assert_eq!(
        first.rebuild_xmp(&source, None).unwrap().status,
        SyncStatus::Synced
    );
    let published = fs::read(photo.path.with_extension("xmp")).unwrap();
    assert!(matches!(
        second.rebuild_xmp(&source, None),
        Err(CatalogError::Conflict)
    ));
    assert_eq!(
        fs::read(photo.path.with_extension("xmp")).unwrap(),
        published
    );
    assert_eq!(second.load(&photo.id).unwrap().revision, photo.revision);
}

/// 계획 뒤 RAW·revision·현재 XMP 중 하나라도 바뀌면 그 사진의 쓰기를 시작하지 않는다.
#[test]
fn rebuild_rechecks_raw_revision_and_current_sidecar() {
    for changed in ["raw", "revision", "xmp"] {
        let (_dir, _db, photo, mut catalog) = fixture(false);
        let photo = save(&mut catalog, &photo);
        let source = catalog
            .xmp_rebuild_sources(Some(std::slice::from_ref(&photo.id)))
            .unwrap()
            .remove(0);
        match changed {
            "raw" => fs::write(&photo.path, b"changed raw contents").unwrap(),
            "revision" => {
                catalog
                    .save(
                        &photo.id,
                        photo.revision,
                        &EditSpec::neutral(),
                        &Selection::default(),
                    )
                    .unwrap();
            }
            _ => fs::write(photo.path.with_extension("xmp"), b"external").unwrap(),
        }
        assert!(catalog.rebuild_xmp(&source, None).is_err(), "{changed}");
        if changed != "xmp" {
            assert!(!photo.path.with_extension("xmp").exists(), "{changed}");
        } else {
            assert_eq!(
                fs::read(photo.path.with_extension("xmp")).unwrap(),
                b"external"
            );
        }
    }
}

/// 준비 중 다른 DB 연결의 최신 저장을 오래된 결과가 덮어쓰지 않는다.
#[test]
fn prepared_sync_rejects_newer_revision_without_touching_sidecar() {
    let (_dir, db, photo, mut catalog) = fixture(true);
    let photo = save(&mut catalog, &photo);
    let before = fs::read(photo.path.with_extension("xmp")).unwrap();
    let input = catalog.xmp_sync_input(&photo.id, photo.revision).unwrap();
    let mut other = Catalog::open(&db).unwrap();
    let latest = save(&mut other, &photo);
    let prepared = std::thread::spawn(move || input.prepare()).join().unwrap();
    assert!(matches!(
        catalog.finish_xmp_sync(prepared),
        Err(CatalogError::Conflict)
    ));
    assert_eq!(fs::read(photo.path.with_extension("xmp")).unwrap(), before);
    assert_eq!(catalog.load(&photo.id).unwrap().revision, latest.revision);
    assert_eq!(catalog.load(&photo.id).unwrap().sync_state, "pending");
}

/// 준비가 끝난 뒤 외부에서 생성한 문서는 최종 재대조에서 보존한다.
#[test]
fn prepared_sync_rechecks_external_document_before_publication() {
    let (_dir, _db, photo, mut catalog) = fixture(false);
    let photo = save(&mut catalog, &photo);
    let prepared = catalog
        .xmp_sync_input(&photo.id, photo.revision)
        .unwrap()
        .prepare();
    fs::write(photo.path.with_extension("xmp"), b"external").unwrap();
    assert_eq!(
        catalog.finish_xmp_sync(prepared).unwrap().status,
        SyncStatus::Conflict
    );
    assert_eq!(
        fs::read(photo.path.with_extension("xmp")).unwrap(),
        b"external"
    );
}

/// 새 저장 이후 이전 입력 오류와 재시도 요청은 최신 대기를 바꾸지 않는다.
#[test]
fn preparation_failure_and_retry_are_revision_guarded() {
    let (_dir, _db, photo, mut catalog) = fixture(false);
    let first = save(&mut catalog, &photo);
    catalog
        .fail_xmp_preparation(&first.id, first.revision, "offline")
        .unwrap();
    assert_eq!(catalog.load(&first.id).unwrap().sync_state, "failed");
    catalog.retry_xmp(&first.id, first.revision).unwrap();
    assert_eq!(catalog.pending_xmp(1).unwrap().len(), 1);
    let latest = save(&mut catalog, &first);
    catalog
        .fail_xmp_preparation(&first.id, first.revision, "late")
        .unwrap();
    assert!(matches!(
        catalog.retry_xmp(&first.id, first.revision),
        Err(CatalogError::Conflict)
    ));
    assert_eq!(catalog.load(&first.id).unwrap().revision, latest.revision);
    assert_eq!(catalog.load(&first.id).unwrap().sync_state, "pending");
}

/// 준비 중 원본이 교체되면 기존 RAW 옆에 과거 명세를 공개하지 않는다.
#[test]
fn prepared_sync_rechecks_source_stamp() {
    let (_dir, _db, photo, mut catalog) = fixture(false);
    let photo = save(&mut catalog, &photo);
    let prepared = catalog
        .xmp_sync_input(&photo.id, photo.revision)
        .unwrap()
        .prepare();
    fs::write(&photo.path, b"replacement source").unwrap();
    assert_eq!(
        catalog.finish_xmp_sync(prepared).unwrap().status,
        SyncStatus::Conflict
    );
    assert!(!photo.path.with_extension("xmp").exists());
}

/// 유한 ID 커서는 반복 저장 사진 이후의 pending을 먼저 제공하고 끝에서 호출자가 순환한다.
#[test]
fn pending_cursor_visits_other_photos_before_wrapping() {
    let (dir, _db, first, mut catalog) = fixture(false);
    let path = dir.path().join("second.raw");
    fs::write(&path, b"other raw").unwrap();
    let second = catalog.register(&path, &PhotoMetadata::default()).unwrap();
    save(&mut catalog, &first);
    save(&mut catalog, &second);
    let pending = catalog.pending_xmp(16).unwrap();
    assert_eq!(pending.len(), 2);
    assert_eq!(
        catalog.pending_xmp_after(Some(&pending[0].id), 1).unwrap()[0].id,
        pending[1].id
    );
    assert!(
        catalog
            .pending_xmp_after(Some(&pending[1].id), 1)
            .unwrap()
            .is_empty()
    );
}

/// 큰 외부 문서의 충돌과 정상 사진 동기화는 독립적이며 명시적 재시도만 실패를 다시 연다.
#[test]
fn oversized_conflict_does_not_block_other_photo_and_explicit_retry_recovers() {
    let (dir, _db, photo, mut catalog) = fixture(false);
    let failed = save(&mut catalog, &photo);
    fs::write(
        photo.path.with_extension("xmp"),
        vec![b'x'; xmp::MAX_BYTES + 1],
    )
    .unwrap();
    let prepared = catalog
        .xmp_sync_input(&failed.id, failed.revision)
        .unwrap()
        .prepare();
    let path = dir.path().join("good.raw");
    fs::write(&path, b"good raw").unwrap();
    let other = catalog.register(&path, &PhotoMetadata::default()).unwrap();
    let other = save(&mut catalog, &other);
    assert_eq!(
        catalog.finish_xmp_sync(prepared).unwrap().status,
        SyncStatus::Conflict
    );
    assert_eq!(catalog.pending_xmp(16).unwrap().len(), 1);
    assert_eq!(
        catalog.sync_xmp(&other.id, other.revision).unwrap().status,
        SyncStatus::Synced
    );
    fs::remove_file(photo.path.with_extension("xmp")).unwrap();
    catalog.retry_xmp(&failed.id, failed.revision).unwrap();
    assert_eq!(
        catalog
            .sync_xmp(&failed.id, failed.revision)
            .unwrap()
            .status,
        SyncStatus::Synced
    );
}

/// 준비 완료 뒤 원본·DB revision·외부 XMP 변경을 모두 재대조한다.
#[test]
fn prepared_rebuild_rechecks_changes_after_preparation() {
    for changed in ["raw", "revision", "xmp"] {
        let (_dir, _db, photo, mut catalog) = fixture(false);
        let photo = save(&mut catalog, &photo);
        let source = catalog
            .xmp_rebuild_sources(Some(std::slice::from_ref(&photo.id)))
            .unwrap()
            .remove(0);
        let prepared = source.prepare_rebuild(None);
        match changed {
            "raw" => fs::write(&photo.path, b"changed raw contents").unwrap(),
            "revision" => {
                catalog
                    .save(
                        &photo.id,
                        photo.revision,
                        &EditSpec::neutral(),
                        &Selection::default(),
                    )
                    .unwrap();
            }
            _ => fs::write(photo.path.with_extension("xmp"), b"external").unwrap(),
        }
        assert!(catalog.finish_xmp_rebuild(prepared).is_err(), "{changed}");
        if changed != "xmp" {
            assert!(!photo.path.with_extension("xmp").exists(), "{changed}");
        } else {
            assert_eq!(
                fs::read(photo.path.with_extension("xmp")).unwrap(),
                b"external"
            );
        }
    }
}
