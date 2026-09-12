use photo_catalog::{Catalog, PhotoMetadata, Selection};
use photo_core::edit::EditSpec;

/// 기존 v3 DB를 백업하고 새 WB·구도를 저장·재시작·XMP 동기화·복원한다.
#[test]
fn v3_backup_adjustments_sync_and_restore() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.sqlite");
    let raw = dir.path().join("사진.ARW");
    std::fs::write(&raw, b"fixture").unwrap();
    let mut catalog = Catalog::open(&path).unwrap();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    let photo = catalog
        .initialize_state(
            &photo.id,
            &EditSpec::neutral(),
            &Selection::default(),
            None,
            None,
        )
        .unwrap();
    drop(catalog);
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.pragma_update(None, "user_version", 3).unwrap();
    drop(connection);
    let mut catalog = Catalog::open(&path).unwrap();
    let backup = catalog.migration_backup().unwrap().to_owned();
    let old = rusqlite::Connection::open(&backup).unwrap();
    assert_eq!(
        old.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        3
    );
    let mut spec = EditSpec::neutral();
    spec.set_adjustments([0.5, -0.5, 0.1, 0.2, 0.9, 0.8, -3.5]);
    spec.set_sharpen(photo_core::sharpen::Sharpen::new([1.2345679, 3.0, 0.01]).unwrap());
    spec.set_denoise(photo_core::denoise::Denoise::new([0.12345679, 0.8, 0.6]).unwrap());
    spec.set_lens(photo_core::lens::Lens::new([0.234_567_9, 0.3, 0.7, 1.25, 0.75, 0.6]).unwrap());
    let saved = catalog
        .save(&photo.id, photo.revision, &spec, &Selection::default())
        .unwrap();
    let report = catalog.sync_xmp(&photo.id, saved).unwrap();
    assert_eq!(
        report.status,
        photo_catalog::SyncStatus::Synced,
        "{report:?}"
    );
    let sidecar = std::fs::read_to_string(raw.with_extension("xmp")).unwrap();
    assert_eq!(
        photo_catalog::xmp::parse(sidecar.as_bytes()).unwrap().spec,
        spec
    );
    drop(catalog);
    let catalog = Catalog::open(&path).unwrap();
    assert_eq!(catalog.load(&photo.id).unwrap().spec, spec);
    let new_backup = dir.path().join("with-sharpen.sqlite");
    catalog.backup(&new_backup).unwrap();
    let new_restore = Catalog::restore_backup(
        &new_backup,
        &dir.path().join("with-sharpen-restored.sqlite"),
    )
    .unwrap();
    assert_eq!(new_restore.load(&photo.id).unwrap().spec, spec);
    let restored = Catalog::restore_backup(&backup, &dir.path().join("restored.sqlite")).unwrap();
    assert!(restored.load(&photo.id).unwrap().spec.is_neutral());
}
