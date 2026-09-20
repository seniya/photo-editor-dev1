use photo_core::{
    color_edit::{ColorEdit, Curve},
    edit::EditSpec,
    xmp,
};

/// 중립·HDR·음수·역전·보간 참조와 전 영역의 유한성을 확인한다.
#[test]
fn free_curve_reference_and_invalid_points() {
    let c = Curve::new(&[[0., 0.1], [0.5, 0.8], [1., 0.7]]).unwrap();
    assert!((c.apply(0.25) - 0.45).abs() < 1e-6);
    assert!((c.apply(-0.2) + 0.1).abs() < 1e-6);
    assert!((c.apply(2.) - 1.7).abs() < 1e-6);
    for p in [
        vec![[0., 0.], [0., 1.]],
        vec![[0., 0.], [0.5, f32::NAN], [1., 1.]],
        vec![[0.1, 0.], [1., 1.]],
        vec![[0., 0.], [0.7, 0.], [0.2, 1.], [1., 1.]],
    ] {
        assert!(Curve::new(&p).is_none());
    }
    assert!(Curve::new(&[[0., 0.]; 9]).is_none());
    let neutral = ColorEdit::default();
    assert_eq!(neutral.apply([-0.1, 0.37, 5.]), [-0.1, 0.37, 5.]);
    let edit = ColorEdit::new([c; 4], [[0.1, -0.1, 0.2]; 3]).unwrap();
    for i in -100..1000 {
        assert!(
            edit.apply([i as f32 / 100.; 3])
                .iter()
                .all(|v| v.is_finite())
        );
    }
    assert!(ColorEdit::new([c; 4], [[f32::INFINITY; 3]; 3]).is_none());
}

/// payload/XMP 손상·비정규 슬롯 거부와 기존 명세·복사 그룹을 검사한다.
#[test]
fn color_edit_storage_and_neutral_compatibility() {
    let mut spec = EditSpec::neutral();
    let legacy = xmp::to_xmp(&spec);
    let curve = Curve::new(&[[0., 0.], [0.4, 0.3], [1., 1.]]).unwrap();
    let edit = ColorEdit::new([curve; 4], [[0.1, 0.2, -0.1]; 3]).unwrap();
    spec.set_color_edit(edit);
    assert_eq!(spec.render_version(), 2);
    assert!(!spec.is_neutral());
    assert_eq!(xmp::from_xmp(&xmp::to_xmp(&spec)).unwrap(), spec);
    assert_eq!(ColorEdit::from_values(&edit.values()), Some(edit));
    for i in [0, 3, 17, 68] {
        let mut v = edit.values();
        v[i] = f32::NAN;
        assert!(ColorEdit::from_values(&v).is_none());
    }
    let mut v = edit.values();
    v[16] = 1.;
    assert!(ColorEdit::from_values(&v).is_none());
    let copied = photo_core::copy_edits::CopyGroups {
        hsl: true,
        ..Default::default()
    }
    .apply(&spec, &EditSpec::neutral());
    assert_eq!(copied.color_edit(), edit);
    spec.set_color_edit(Default::default());
    assert_eq!(spec.render_version(), 1);
    assert_eq!(xmp::to_xmp(&spec), legacy);
}

/// 그레이딩 가중치 합/연속성과 정확한 제어점 혼합을 검증한다.
#[test]
fn grading_continuity_and_curve_blend() {
    let edit = ColorEdit::new([Curve::default(); 4], [[1., 0., -1.]; 3]).unwrap();
    for i in 1..1000 {
        let x = i as f32 / 1000.;
        let actual = edit.apply([x; 3]);
        assert!((actual[0] - x * 2.).abs() < 1e-6);
        assert!((actual[2] - x * 0.5).abs() < 1e-6);
    }
    let c = Curve::new(&[[0., 0.], [0.4, 0.6], [1., 1.]]).unwrap();
    let target = ColorEdit::new([c; 4], [[0.2; 3]; 3]).unwrap();
    let blended = ColorEdit::default().blend(target, 50).unwrap();
    assert!((blended.curves()[0].apply(0.4) - 0.5).abs() < 1e-6);
    assert_eq!(ColorEdit::default().blend(target, 100), Some(target));
}
