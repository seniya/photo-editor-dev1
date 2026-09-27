use photo_catalog::{Catalog, EditJournal};
use photo_core::{
    color_edit::{ColorEdit, Curve},
    edit::EditSpec,
};

/// 101개 최대 색 편집 저널·XMP 병합·재시작·백업 복구를 함께 검증한다.
#[test]
fn color_edit_restart_journal_and_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let raw = dir.path().join("사진.ARW");
    std::fs::write(&raw, b"fixture").unwrap();
    let mut db = Catalog::open(&path).unwrap();
    let photo = db.register(&raw, &Default::default()).unwrap();
    let photo = db
        .initialize_state(
            &photo.id,
            &EditSpec::neutral(),
            &Default::default(),
            None,
            None,
        )
        .unwrap();
    let mut specs = vec![];
    for i in 0..101 {
        let mut spec = EditSpec::neutral();
        let c = Curve::new(&[
            [0., 0.],
            [0.2, 0.1],
            [0.4, 0.5],
            [0.6, 0.7],
            [0.8, 0.9],
            [1., 1.],
        ])
        .unwrap();
        spec.set_color_edit(ColorEdit::new([c; 4], [[i as f32 / 100., 0.1, -0.1]; 3]).unwrap());
        spec.set_sharpen(photo_core::sharpen::Sharpen::new([1., 3., 0.1]).unwrap());
        spec.set_denoise(photo_core::denoise::Denoise::new([0.3, 0.4, 0.5]).unwrap());
        spec.set_lens(photo_core::lens::Lens::new([0.1, 0.4, 0.6, 1., 0.7, 0.6]).unwrap());
        spec.set_camera_look(photo_core::camera_look::CameraLook::new(
            std::array::from_fn(|j| [(j * 65535 / 32) as u16; 3]),
        ));
        spec.set_masks(photo_core::masks::Masks(
            [photo_core::masks::Mask::new(3).unwrap(); 4],
        ));
        spec.set_wb(0.1, 0.2);
        specs.push(spec);
    }
    let spec = specs[100];
    let journal = EditJournal { cursor: 100, specs };
    let rev = db
        .save_with_journal(
            &photo.id,
            photo.revision,
            &spec,
            &Default::default(),
            Some(&journal),
            None,
        )
        .unwrap();
    let sync = db.sync_xmp(&photo.id, rev).unwrap();
    assert_eq!(sync.status, photo_catalog::SyncStatus::Synced, "{sync:?}");
    assert_eq!(
        photo_catalog::xmp::parse(&std::fs::read(raw.with_extension("xmp")).unwrap())
            .unwrap()
            .spec,
        spec
    );
    drop(db);
    let db = Catalog::open(&path).unwrap();
    assert_eq!(db.load(&photo.id).unwrap().spec, spec);
    assert_eq!(
        db.edit_journal(&photo.id, rev, &spec).unwrap(),
        Some(journal)
    );
    let backup = dir.path().join("backup");
    db.backup(&backup).unwrap();
    let restored = Catalog::restore_backup(&backup, &dir.path().join("restored")).unwrap();
    assert_eq!(restored.load(&photo.id).unwrap().spec, spec);
}
