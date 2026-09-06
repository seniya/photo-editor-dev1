use photo_core::{
    edit::EditSpec,
    xmp::{from_xmp, to_xmp},
};

/// 중립은 기존값이며 WB와 구도 확장은 정확하게 XMP로 왕복한다.
#[test]
fn adjustment_validation_and_xmp_roundtrip() {
    let mut spec = EditSpec::neutral();
    assert_eq!(spec.wb_gains(), [1.0; 4]);
    spec.set_wb(1.0, -1.0);
    assert_eq!(spec.wb_gains(), [2.0, 2.0, 0.5, 2.0]);
    assert!(!spec.is_neutral());
    assert!(spec.set_adjustments([0.125, -0.25, 0.1, 0.2, 0.9, 0.8, 12.0]));
    assert_eq!(from_xmp(&to_xmp(&spec)).unwrap(), spec);
    let before = spec;
    assert!(!spec.set_adjustments([0.0, 0.0, 0.9, 0.0, 0.1, 1.0, 0.0]));
    assert_eq!(before, spec);
    spec.set_wb(f32::NAN, 1.0);
    assert_eq!(before, spec);
    let bad = to_xmp(&spec).replace("0.125 -0.25", "NaN -0.25");
    assert!(from_xmp(&bad).is_err());
    assert_eq!(
        from_xmp(&to_xmp(&EditSpec::neutral()))
            .unwrap()
            .adjustments(),
        EditSpec::neutral().adjustments()
    );
}
