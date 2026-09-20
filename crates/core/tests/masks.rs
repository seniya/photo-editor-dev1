use photo_core::{
    edit::EditSpec,
    masks::{Mask, Masks},
    xmp,
};
/// 선형/방사/반전/비활성 및 중립 EV의 기준을 검사한다.
#[test]
fn analytic_masks_identity_inverse_and_storage() {
    for kind in [1, 2] {
        let mask = Mask::new(kind).unwrap();
        let v = mask.values();
        assert_eq!(mask.apply([0.4, 0.5], [0.1, 0.2, 0.3]), [0.1, 0.2, 0.3]);
        let mut inverse = v;
        inverse[2] = 1.;
        let inverse = Mask::from_values(&inverse).unwrap();
        for i in 0..101 {
            let p = [i as f32 / 100., 0.5];
            assert!((mask.weight(p) + inverse.weight(p) - 1.).abs() < 1e-6);
        }
        let mut disabled = v;
        disabled[1] = 0.;
        assert_eq!(Mask::from_values(&disabled).unwrap().weight([0.5, 0.5]), 0.);
        let mut spec = EditSpec::neutral();
        spec.set_masks(Masks([
            mask,
            Mask::default(),
            Mask::default(),
            Mask::default(),
        ]));
        assert_eq!(spec.render_version(), 3);
        assert_eq!(xmp::from_xmp(&xmp::to_xmp(&spec)).unwrap(), spec);
    }
}
/// 連続 선분·경도·지우기·명세 상한과 손상 입력을 검사한다.
#[test]
fn brush_segments_erase_and_bounds() {
    let mask = Mask::new(3)
        .unwrap()
        .stroke([0.2, 0.5, 0.8, 0.5, 0.1, 0.5, 1.])
        .unwrap();
    assert_eq!(mask.weight([0.5, 0.5]), 1.);
    assert_eq!(mask.weight([0.5, 0.8]), 0.);
    let erased = mask.stroke([0.5, 0.5, 0.5, 0.5, 0.05, 1., -1.]).unwrap();
    assert_eq!(erased.weight([0.5, 0.5]), 0.);
    assert_eq!(erased.weight([0.3, 0.5]), 1.);
    assert!(mask.stroke([0.1, 0.1, 0.2, 0.2, 0., 0., 1.]).is_none());
    let mut bad = mask.values();
    bad[20] = f32::NAN;
    assert!(Mask::from_values(&bad).is_none());
    let mut bad = mask.values();
    bad[143] = 1.;
    assert!(Mask::from_values(&bad).is_none());
    let mut full = Mask::new(3).unwrap();
    for i in 0..16 {
        let x = i as f32 / 16.;
        full = full.stroke([x, 0.5, x, 0.5, 0.02, 0., 1.]).unwrap();
    }
    assert!(full.stroke([0., 0., 0., 0., 0.1, 1., 1.]).is_none());
}
