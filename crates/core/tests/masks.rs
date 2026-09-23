use photo_core::{
    edit::EditSpec,
    masks::{Mask, Masks},
    xmp,
};

/// 원본 상대 좌표 복사는 명시 선택 때만 교체하고 대상의 구도·전역 편집은 보존한다.
#[test]
fn explicit_copy_replaces_masks_and_empty_source_clears() {
    use photo_core::copy_edits::CopyGroups;
    let mut source = EditSpec::neutral();
    source.set_masks(Masks([
        Mask::new(1).unwrap(),
        Mask::default(),
        Mask::default(),
        Mask::default(),
    ]));
    let mut target = EditSpec::neutral();
    target.set_exposure_ev(1.25);
    target.set_masks(Masks([
        Mask::new(2).unwrap(),
        Mask::default(),
        Mask::default(),
        Mask::default(),
    ]));
    target.set_adjustments([0., 0., 0.1, 0.2, 0.9, 0.8, 4.]);
    assert_eq!(
        CopyGroups::default().apply(&source, &target).masks(),
        target.masks()
    );
    let groups = CopyGroups {
        wb: false,
        tone: false,
        hsl: false,
        masks: true,
        ..Default::default()
    };
    assert!(groups.any());
    let result = groups.apply(&source, &target);
    assert_eq!(result.masks(), source.masks());
    assert_eq!(result.adjustments(), target.adjustments());
    assert_eq!(result.exposure_ev(), target.exposure_ev());
    assert_eq!(xmp::from_xmp(&xmp::to_xmp(&result)).unwrap(), result);
    assert!(
        groups
            .apply(&EditSpec::neutral(), &target)
            .masks()
            .is_empty()
    );
}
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

/// 래스터 슬롯은 주소를 손실 없이 담고, 보정 값만 바꿔도 주소를 유지하며, 비정규 값을 거부한다.
#[test]
fn raster_slot_carries_address_and_rejects_noncanonical_values() {
    let id: [u8; 32] = std::array::from_fn(|i| (i * 37 + 255 - i) as u8);
    let mask = Mask::raster(id);
    assert_eq!(mask.raster_id(), Some(id));
    assert_eq!(Mask::from_values(&mask.values()), Some(mask));
    assert_eq!(Mask::new(1).unwrap().raster_id(), None);
    // 최대 단어(0xffff)와 0 주소도 정확히 왕복한다.
    for extreme in [[0u8; 32], [0xff; 32]] {
        assert_eq!(Mask::raster(extreme).raster_id(), Some(extreme));
    }
    let mut values = mask.values();
    values[9] = 1.25;
    values[2] = 1.;
    let edited = Mask::from_values(&values).unwrap();
    let other: [u8; 32] = [7; 32];
    let moved = edited.with_raster_id(other).unwrap();
    assert_eq!(moved.raster_id(), Some(other));
    assert_eq!(moved.values()[9], 1.25);
    assert_eq!(moved.values()[2], 1.);
    assert!(Mask::new(3).unwrap().with_raster_id(other).is_none());
    for (index, bad) in [
        (4, 0.5),     // 기하 값은 0이어야 한다
        (12, 1.),     // 선분 수는 0이어야 한다
        (16, 0.5),    // 주소 단어는 정수
        (16, 65536.), // 주소 단어는 16비트
        (16, -1.),
        (32, 1.), // 주소 뒤는 0
    ] {
        let mut v = mask.values();
        v[index] = bad;
        assert!(Mask::from_values(&v).is_none(), "{index}={bad}");
    }
}

/// 격자 없는 래스터 슬롯은 덮음 0이고, 격자를 주면 반전·강도·EV가 벡터 마스크와 같은 규칙을 따른다.
#[test]
fn raster_weight_samples_grid_with_invert_and_strength() {
    use photo_core::raster_mask::RasterMask;
    let grid = RasterMask::from_alpha(2, 1, vec![0, 255]).unwrap();
    let mut values = Mask::raster([1; 32]).values();
    values[3] = 0.5;
    values[9] = 1.;
    let mask = Mask::from_values(&values).unwrap();
    assert_eq!(mask.weight([0.9, 0.5]), 0.);
    assert_eq!(mask.weight_with([0.9, 0.5], Some(&grid)), 0.5);
    assert_eq!(mask.weight_with([0.1, 0.5], Some(&grid)), 0.);
    // 칸 중심 사이(0.5)는 쌍선형 중간값.
    assert!((mask.weight_with([0.5, 0.5], Some(&grid)) - 0.25).abs() < 1e-6);
    values[2] = 1.;
    let inverted = Mask::from_values(&values).unwrap();
    assert_eq!(inverted.weight_with([0.1, 0.5], Some(&grid)), 0.5);
    let masks = Masks([Mask::default(), mask, Mask::default(), Mask::default()]);
    let out = masks.apply_with([0.9, 0.5], [0.25; 3], &[None, Some(&grid), None, None]);
    assert!((out[1] - 0.25 * 0.5f32.exp2()).abs() < 1e-6);
    assert_eq!(masks.apply([0.9, 0.5], [0.25; 3]), [0.25; 3]);
    assert!(masks.has_raster());
    assert_eq!(masks.raster_ids(), [None, Some([1; 32]), None, None]);
}

/// 래스터 참조는 XMP MasksV2로만 왕복한다. V1에 래스터·V2에 벡터만·두 태그 동시는 거부한다.
#[test]
fn raster_masks_use_xmp_v2_tag() {
    let mut spec = EditSpec::neutral();
    spec.set_masks(Masks([
        Mask::new(2).unwrap(),
        Mask::raster([9; 32]),
        Mask::default(),
        Mask::default(),
    ]));
    let text = xmp::to_xmp(&spec);
    assert!(text.contains("MasksV2") && !text.contains("MasksV1"));
    assert_eq!(xmp::from_xmp(&text).unwrap(), spec);
    assert!(xmp::from_xmp(&text.replace("MasksV2", "MasksV1")).is_err());
    let mut vector = EditSpec::neutral();
    vector.set_masks(Masks([
        Mask::new(2).unwrap(),
        Mask::default(),
        Mask::default(),
        Mask::default(),
    ]));
    let vector_text = xmp::to_xmp(&vector);
    assert!(xmp::from_xmp(&vector_text.replace("MasksV1", "MasksV2")).is_err());
    let line = vector_text
        .lines()
        .find(|l| l.contains("MasksV1"))
        .unwrap()
        .to_owned();
    let both = text.replacen("<pdev:MasksV2>", &format!("{line}\n   <pdev:MasksV2>"), 1);
    assert!(xmp::from_xmp(&both).is_err());
}

/// 벡터 브러시를 격자로 옮겨 래스터 슬롯으로 바꾸면 격자 해상도만큼의 오차 안에서 같은
/// 가중치가 되고, 격자에 직접 칠한 선분도 벡터 브러시와 같은 규칙을 따른다.
#[test]
fn brush_conversion_and_raster_painting_match_vector_brush() {
    use photo_core::raster_mask::RasterMask;
    let segment = [0.2, 0.3, 0.8, 0.6, 0.12, 0.4, 0.9];
    let mut values = Mask::new(3).unwrap().stroke(segment).unwrap().values();
    values[2] = 1.; // 반전
    values[3] = 0.7; // 강도
    values[9] = -0.5;
    let brush = Mask::from_values(&values).unwrap();
    let grid = brush.coverage_grid(400, 300).unwrap();
    let raster = brush.to_raster([4; 32]);
    assert_eq!(raster.raster_id(), Some([4; 32]));
    assert_eq!(raster.values()[2..4], [1., 0.7]);
    assert_eq!(raster.values()[9], -0.5);
    let mut painted = RasterMask::empty(400, 300).unwrap();
    assert!(painted.paint_segment(segment));
    let mut worst: f32 = 0.;
    for y in 0..30 {
        for x in 0..40 {
            let p = [(x as f32 + 0.5) / 40., (y as f32 + 0.5) / 30.];
            let expected = brush.weight(p);
            worst = worst.max((raster.weight_with(p, Some(&grid)) - expected).abs());
            worst = worst.max((raster.weight_with(p, Some(&painted)) - expected).abs());
        }
    }
    assert!(worst < 0.02, "최대 차이 {worst}");
    assert!(Mask::default().coverage_grid(4, 4).is_none());
    assert!(raster.coverage_grid(4, 4).is_none());
    assert_eq!(Mask::default().to_raster([1; 32]), Mask::default());
    // 지우개는 칠한 값을 줄이고, 잘못된 선분은 격자를 바꾸지 않는다.
    let before = painted.clone();
    assert!(!painted.paint_segment([0.5, 0.5, 0.5, 0.5, 0.0, 0.5, 1.]));
    assert_eq!(painted, before);
    assert!(painted.paint_segment([0.2, 0.3, 0.8, 0.6, 0.12, 1.0, -1.]));
    assert!(painted.alpha().iter().all(|a| *a == 0));
}
