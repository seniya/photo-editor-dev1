use super::*;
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
