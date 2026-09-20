use super::*;

/// 마스크 전용 정의의 강도·재시작·이동·작업 공간 참조와 잘못된 버전을 검사한다.
#[test]
fn mask_preset_transfer_restart_strength_and_corruption() {
    use photo_core::masks::{Mask, Masks};
    let mut source = EditSpec::neutral();
    source.set_masks(Masks([
        Mask::new(1).unwrap(),
        Mask::default(),
        Mask::default(),
        Mask::default(),
    ]));
    let mut base = EditSpec::neutral();
    base.set_masks(Masks([
        Mask::new(2).unwrap(),
        Mask::default(),
        Mask::default(),
        Mask::default(),
    ]));
    base.set_exposure_ev(1.5);
    let mut definition = user_presets::Definition::capture("하늘 위치".into(), [false; 3], &source);
    definition.masks = Some(source.masks().values().to_vec());
    assert_eq!(definition.apply(&base, 0).unwrap(), base);
    assert_eq!(
        definition.apply(&base, 100).unwrap().masks(),
        source.masks()
    );
    let half = definition.apply(&base, 50).unwrap();
    assert_eq!(half.exposure_ev(), base.exposure_ev());
    assert_eq!(half.masks().0[0].values()[3], 0.5);
    let package = preset_transfer::Package::from_definitions(&[definition.clone()]);
    let mut json = serde_json::to_value(&package).unwrap();
    assert_eq!(json["version"], 3);
    assert_eq!(package.validate().unwrap()[0], definition);
    json["version"] = 2.into();
    assert!(
        serde_json::from_value::<preset_transfer::Package>(json)
            .unwrap()
            .validate()
            .is_err()
    );
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("catalog.sqlite");
    let (mut store, _) = user_presets::Store::open(&db);
    let saved = store
        .change(user_presets::Change::Add(definition.clone()))
        .unwrap();
    let loaded = user_presets::Store::open(&db).1.unwrap();
    assert_eq!(loaded.definitions, saved.definitions);
    let bytes = store.portable_bytes().unwrap();
    let restored =
        user_presets::restore_portable(&bytes, &dir.path().join("restored.sqlite")).unwrap();
    let collection: user_presets::Collection = serde_json::from_slice(&restored).unwrap();
    assert_eq!(
        collection.definitions[0].apply(&base, 100).unwrap().masks(),
        source.masks()
    );
    let mut preferences = user_preset_browser::Preferences::default();
    preferences.toggle(&definition);
    preferences.applied(&definition, 50);
    assert!(preferences.valid());
    let source_history = batch_history::Source::capture(Some(&batch_review::Source::User {
        definition: definition.clone(),
        strength: 50,
    }));
    assert!(
        source_history
            .retry(&[definition.clone()], None, "", Default::default())
            .is_ok()
    );
    definition.masks.as_mut().unwrap()[0] = 9.;
    assert!(definition.apply(&base, 0).is_err());
    assert!(store.change(user_presets::Change::Add(definition)).is_err());
    assert_eq!(
        user_presets::Store::open(&db).1.unwrap().definitions,
        saved.definitions
    );
}
/// 新 색 편집의 정밀 묶음·구버전·프리셋 이동·이력과 UI 렌더를 검사한다.
#[test]
fn color_precision_presets_history_and_ui() {
    let id = photo_catalog::PhotoId::parse("11111111111111111111111111111111").unwrap();
    let mut spec = EditSpec::neutral();
    let c = photo_core::color_edit::Curve::new(&[[0., 0.], [0.4, 0.3], [1., 1.]]).unwrap();
    spec.set_color_edit(
        photo_core::color_edit::ColorEdit::new([c; 4], [[0.1, 0.2, -0.1]; 3]).unwrap(),
    );
    let mut input = precision::Precision::new(id.clone(), EditSpec::neutral());
    input.paste = precision::Precision::new(id.clone(), spec).copy().unwrap();
    input.review().unwrap();
    assert_eq!(input.result().unwrap(), spec);
    let before = input.result().unwrap();
    let mut bad: serde_json::Value = serde_json::from_str(&input.paste).unwrap();
    bad["color_edit"][0] = 9.into();
    input.paste = bad.to_string();
    assert!(input.review().is_err());
    assert_eq!(input.result().unwrap(), before);
    input.paste = precision::Precision::new(id.clone(), EditSpec::neutral())
        .copy()
        .unwrap();
    input.review().unwrap();
    assert!(input.result().unwrap().color_edit().is_identity());
    let d = user_presets::Definition::capture("색 편집".into(), [false, false, true], &spec);
    let package = preset_transfer::Package::from_definitions(&[d]);
    let defs = package.validate().unwrap();
    assert_eq!(
        defs[0]
            .apply(&EditSpec::neutral(), 100)
            .unwrap()
            .color_edit(),
        spec.color_edit()
    );
    let mut history = history::History::default();
    history.observe(&id, EditSpec::neutral(), false);
    history.observe(&id, spec, false);
    assert_eq!(history.undo(&id), Some(EditSpec::neutral()));
    assert_eq!(history.redo(&id), Some(spec));
    assert!(!snapshot::differences(EditSpec::neutral(), spec).is_empty());
    for scale in [1., 1.5, 2.] {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(scale);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(!color_editor::ui(ui, &mut spec));
            });
        });
    }
}

/// 새 마스크를 정밀 묶음/이력에 보존하고 모든 EXIF 방향과 자르기를 역변환한다.
#[test]
fn mask_packets_history_and_coordinates() {
    use photo_core::{
        geometry::Geometry,
        masks::{Mask, Masks},
        orientation::Orientation,
    };
    let id = photo_catalog::PhotoId::parse("11111111111111111111111111111111").unwrap();
    let mut spec = EditSpec::neutral();
    spec.set_masks(Masks([
        Mask::new(1).unwrap(),
        Mask::new(2).unwrap(),
        Mask::new(3).unwrap(),
        Mask::default(),
    ]));
    let mut input = precision::Precision::new(id.clone(), EditSpec::neutral());
    input.paste = precision::Precision::new(id, spec).copy().unwrap();
    input.review().unwrap();
    assert_eq!(input.result().unwrap(), spec);
    let mut bad: serde_json::Value = serde_json::from_str(&input.paste).unwrap();
    bad["masks"][0] = 9.into();
    input.paste = bad.to_string();
    assert!(input.review().is_err());
    assert_eq!(input.result().unwrap(), spec);
    spec.set_adjustments([0., 0., 0.1, 0.2, 0.9, 0.8, 7.]);
    for flip in 0..8 {
        let o = Orientation::from_libraw_flip(flip);
        let size = o.output_size(400, 300);
        let p = [0.4, 0.6];
        let q = Geometry::new(size.0, size.1, &spec).forward(p);
        let actual = mask_editor::source_point(q, (400, 300), o, &spec).unwrap();
        let mut expected = p;
        if o.swap_xy {
            expected.swap(0, 1);
        }
        if o.flip_x {
            expected[0] = 1. - expected[0];
        }
        if o.flip_y {
            expected[1] = 1. - expected[1];
        }
        for c in 0..2 {
            assert!((actual[c] - expected[c]).abs() < 1e-5);
        }
    }
}

/// 실제 Sony/DJI와 합성60MP를 세 형식으로 출력하고 XMP 재현 픽셀/파일을 대조한다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "실제 RAW/60MP 자원 측정; 명시적으로 실행"]
fn color_masks_output_probe() {
    use photo_core::{
        color_edit::{ColorEdit, Curve},
        masks::{Mask, Masks},
    };
    let stop = std::sync::atomic::AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let mut renderer = render::ThumbnailRenderer::default();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    for name in ["Sony_A4_owner_sample.ARW", "DJI_FC6310.DNG", "synthetic60"] {
        let start = std::time::Instant::now();
        let frame = if name == "synthetic60" {
            tiff_tests::synthetic(10000, 6000)
        } else {
            decode(&root.join(name)).unwrap()
        };
        let mut spec = EditSpec::neutral();
        let curve = Curve::new(&[[0., 0.], [0.4, 0.3], [1., 1.]]).unwrap();
        spec.set_color_edit(ColorEdit::new([curve; 4], [[0.1, -0.1, 0.]; 3]).unwrap());
        let mut mask = Mask::new(3).unwrap();
        for i in 0..16 {
            let x = i as f32 / 16.;
            mask = mask.stroke([x, 0.2, x, 0.8, 0.05, 0.5, 0.5]).unwrap();
        }
        let mut values = mask.values();
        values[9] = 0.4;
        mask = Mask::from_values(&values).unwrap();
        spec.set_masks(Masks([mask; 4]));
        let restored = photo_core::xmp::from_xmp(&photo_core::xmp::to_xmp(&spec)).unwrap();
        assert_eq!(restored, spec);
        let a = renderer.export(&frame, &spec, 320, &stop).unwrap();
        let b = renderer.export(&frame, &restored, 320, &stop).unwrap();
        assert_eq!(a.rgba, b.rgba);
        for format in [export::Format::Png, export::Format::Jpeg] {
            let options = export::Options {
                format,
                long_edge: 320,
                ..Default::default()
            };
            let p = dir.path().join(format!("{name}-{format:?}-a"));
            let q = dir.path().join(format!("{name}-{format:?}-b"));
            export::write(
                &p,
                library::Pixels {
                    width: a.width,
                    height: a.height,
                    rgba: a.rgba.clone(),
                },
                &options,
                &stop,
            )
            .unwrap();
            export::write(
                &q,
                library::Pixels {
                    width: b.width,
                    height: b.height,
                    rgba: b.rgba.clone(),
                },
                &options,
                &stop,
            )
            .unwrap();
            assert_eq!(std::fs::read(p).unwrap(), std::fs::read(q).unwrap());
        }
        let linear = renderer.export_linear(&frame, &spec, &stop).unwrap();
        let p = dir.path().join(format!("{name}.tif"));
        let dims =
            tiff_export::write(&p, &linear, frame.metadata.orientation, &spec, 320, &stop).unwrap();
        assert_eq!(dims.0.max(dims.1), 320);
        println!(
            "color-masks {name} elapsed={:.3}s source={}MP",
            start.elapsed().as_secs_f64(),
            frame.metadata.megapixels()
        );
    }
}
