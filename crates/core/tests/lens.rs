//! 로드맵 28-A의 독립 좌표/경계/비네팅 기준. GPU와 제품 연결 검증은 후속 단계다.
use photo_core::lens::{Lens, LensTransform, NEUTRAL};

/// 비교 수치가 허용된 절대 오차 안인지 확인한다.
fn close(actual: f32, expected: f64) {
    assert!(
        (f64::from(actual) - expected).abs() < 0.000_001,
        "{actual} != {expected}"
    );
}

/// 여섯 필드의 범위와 비유한 수를 검사하고 원래 f32 값을 보존한다.
#[test]
fn parameters_are_atomic_finite_and_exact() {
    let values = [-0.123_456_79, 0.3, 0.7, 1.234_567_9, 1.25, 0.6];
    assert_eq!(Lens::new(values).unwrap().values(), values);
    for (index, outside) in [-0.251, 0.249, 0.751, -0.001, 0.249, 0.901]
        .into_iter()
        .enumerate()
    {
        for invalid in [outside, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut bad = NEUTRAL;
            bad[index] = invalid;
            assert!(Lens::new(bad).is_none(), "field {index}: {invalid}");
        }
    }
    assert!(Lens::new([-0.25, 0.25, 0.25, 0.0, 0.25, 0.1]).is_some());
    assert!(Lens::new([0.5, 0.75, 0.75, 3.0, 2.0, 0.9]).is_some());
}

/// 공개 정밀 값/XMP가 여섯 값을 정확히 보존하며 기본·명시 복사의 렌즈 범위를 구분한다.
#[test]
fn lens_edit_xmp_precision_and_copy_are_exact() {
    use photo_core::{
        copy_edits::CopyGroups,
        edit::EditSpec,
        preset::{BUILT_INS, Field, from_values},
        xmp,
    };
    let mut spec = EditSpec::neutral();
    spec.set_lens(Lens::new([-0.123_456_79, 0.3, 0.7, 1.234_567_9, 1.25, 0.6]).unwrap());
    assert!(!spec.is_neutral());
    let values: Vec<_> = Field::all().map(|f| f.value(&spec).unwrap()).collect();
    assert_eq!(values.len(), photo_core::preset::FULL);
    assert_eq!(from_values(&EditSpec::neutral(), &values).unwrap(), spec);
    let xml = xmp::to_xmp(&spec);
    assert_eq!(xmp::from_xmp(&xml).unwrap(), spec);
    assert!(xmp::from_xmp(&xml.replace("-0.12345679", "NaN")).is_err());
    let neutral = EditSpec::neutral();
    assert_eq!(CopyGroups::default().apply(&spec, &neutral), neutral);
    assert_eq!(
        CopyGroups {
            lens: true,
            ..Default::default()
        }
        .apply(&spec, &neutral),
        spec
    );
    for preset in BUILT_INS {
        for strength in [0, 50, 100] {
            assert_eq!(preset.apply(&spec, strength).unwrap().lens(), spec.lens());
        }
    }
}

/// 중심/반경만 바꿔도 강도 0은 좌표와 승수의 정확한 항등이다.
#[test]
fn identity_is_exact_at_all_sizes() {
    let lens = Lens::new([0.0, 0.3, 0.7, 0.0, 0.25, 0.9]).unwrap();
    assert!(lens.is_identity());
    for (w, h) in [(1, 1), (3, 7), (6000, 4000), (u32::MAX, 1), (1, u32::MAX)] {
        let transform = LensTransform::new(w, h, lens).unwrap();
        for p in [
            [0.0, 0.0],
            [1.0, 1.0],
            [0.5, 0.5],
            [0.123_456_79, 0.654_321],
        ] {
            assert_eq!(transform.source_coordinates(p), Some(p));
            assert_eq!(transform.vignette_gain(p), Some(1.0));
        }
    }
}

/// CPU 실수 배정밀도 식으로 격자 위치를 대조한다. 가장자리 밖 결과도 감추지 않는다.
#[test]
fn distorted_grid_matches_independent_double_precision_equation() {
    for (w, h) in [(601, 401), (401, 601), (1, 1000)] {
        for k in [-0.25, 0.0, 0.5] {
            let values = [k, 0.25, 0.75, 0.0, 1.0, 0.5];
            let transform = LensTransform::new(w, h, Lens::new(values).unwrap()).unwrap();
            let cx = 0.25_f64 * f64::from(w);
            let cy = 0.75_f64 * f64::from(h);
            let radius2 = (0.75 * f64::from(w)).powi(2) + cy.powi(2);
            for y in 0..=20 {
                for x in 0..=20 {
                    let p = [x as f32 / 20.0, y as f32 / 20.0];
                    let dx = f64::from(p[0]) * f64::from(w) - cx;
                    let dy = f64::from(p[1]) * f64::from(h) - cy;
                    let factor = 1.0 + f64::from(k) * (dx * dx + dy * dy) / radius2;
                    let actual = transform.source_coordinates(p).unwrap();
                    close(actual[0], (cx + dx * factor) / f64::from(w));
                    close(actual[1], (cy + dy * factor) / f64::from(h));
                }
            }
        }
    }
}

/// 가로/세로의 같은 픽셀 거리는 직사각형에서도 같은 방사 배율을 갖는다.
#[test]
fn radial_distance_is_isotropic_and_scale_independent() {
    let lens = Lens::new([0.5, 0.5, 0.5, 0.0, 1.0, 0.5]).unwrap();
    let full = LensTransform::new(6000, 4000, lens).unwrap();
    let preview = LensTransform::new(600, 400, lens).unwrap();
    let x = full.source_coordinates([0.6, 0.5]).unwrap();
    let y = full.source_coordinates([0.5, 0.65]).unwrap();
    close((x[0] - 0.5) * 6.0, f64::from((y[1] - 0.5) * 4.0));
    assert_eq!(x, preview.source_coordinates([0.6, 0.5]).unwrap());
    assert_eq!(y, preview.source_coordinates([0.5, 0.65]).unwrap());
}

/// 최대 음의 계수에서도 중심에서 모서리까지 반경 순서가 뒤집히지 않는다.
#[test]
fn minimum_distortion_does_not_fold_grid() {
    for center in [[0.25, 0.25], [0.75, 0.75], [0.5, 0.5]] {
        let lens = Lens::new([-0.25, center[0], center[1], 0.0, 1.0, 0.5]).unwrap();
        let transform = LensTransform::new(6000, 4000, lens).unwrap();
        for corner in [[0.0, 0.0], [1.0, 1.0], [0.0, 1.0], [1.0, 0.0]] {
            let mut previous = -1.0;
            for step in 0..=100 {
                let t = step as f32 / 100.0;
                let point = std::array::from_fn(|i| center[i] + t * (corner[i] - center[i]));
                let source = transform.source_coordinates(point).unwrap();
                let distance = (source[0] - center[0]).powi(2) + (source[1] - center[1]).powi(2);
                assert!(distance > previous);
                previous = distance;
            }
        }
    }
}

/// 양의 왜곡의 바깥 표본은 검정 정책으로 분리하고 중립의 반 픽셀 경계는 복제한다.
#[test]
fn empty_edges_are_not_stretched_into_image() {
    let lens = Lens::new([0.5, 0.5, 0.5, 0.0, 1.0, 0.5]).unwrap();
    let transform = LensTransform::new(4, 4, lens).unwrap();
    assert_eq!(
        transform.source_coordinates([0.0, 0.0]),
        Some([-0.25, -0.25])
    );
    assert!(transform.footprint([0.0, 0.0], 4, 4).is_none());
    let neutral = LensTransform::new(4, 4, Lens::default()).unwrap();
    let edge = neutral.footprint([1.0, 1.0], 4, 4).unwrap();
    assert_eq!(edge.pixels, [[3, 3]; 4]);
    assert_eq!(edge.weights, [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(
        neutral.footprint([0.5, 0.5], 1, 1).unwrap().pixels,
        [[0, 0]; 4]
    );
}

/// 선형 그라디언트 보간이 해석값과 같고 타일 경계에서도 전체 좌표를 참조한다.
#[test]
fn bilinear_gradient_and_tile_boundary_use_global_coordinates() {
    let transform = LensTransform::new(8, 4, Lens::default()).unwrap();
    let sample = transform.footprint([0.5, 0.5], 8, 4).unwrap();
    assert_eq!(sample.pixels, [[3, 1], [4, 1], [3, 2], [4, 2]]);
    assert_eq!(sample.weights, [0.25; 4]);
    let gradient: f32 = sample
        .pixels
        .iter()
        .zip(sample.weights)
        .map(|(p, weight)| (p[0] + p[1] * 10) as f32 * weight)
        .sum();
    assert_eq!(gradient, 18.5);
    for x in 0..8 {
        let p = [(x as f32 + 0.5) / 8.0, 0.375];
        let sample = transform.footprint(p, 8, 4).unwrap();
        assert_eq!(sample.pixels[0], [x, 1]);
        assert_eq!(sample.weights[0], 1.0);
    }
}

/// 비네팅의 중간·포화·단조성을 대각선 위의 독립 해석값으로 확인한다.
#[test]
fn vignette_is_bounded_monotone_and_has_exact_endpoints() {
    let lens = Lens::new([0.0, 0.5, 0.5, 3.0, 1.0, 0.5]).unwrap();
    let transform = LensTransform::new(100, 100, lens).unwrap();
    assert_eq!(transform.vignette_gain([0.5, 0.5]), Some(1.0));
    assert_eq!(transform.vignette_gain([0.75, 0.75]), Some(1.0));
    close(
        transform.vignette_gain([0.875, 0.875]).unwrap(),
        2.0_f64.powf(1.5),
    );
    assert_eq!(transform.vignette_gain([1.0, 1.0]), Some(8.0));
    let mut previous = 1.0;
    for step in 0..=100 {
        let p = 0.5 + step as f32 / 200.0;
        let gain = transform.vignette_gain([p, p]).unwrap();
        assert!((1.0..=8.0).contains(&gain) && gain >= previous);
        previous = gain;
    }
}

/// 빈 크기와 비유한/영역 밖 입력은 좌표, 표본과 승수 모두에서 거부한다.
#[test]
fn invalid_dimensions_and_coordinates_are_rejected() {
    assert!(LensTransform::new(0, 1, Lens::default()).is_none());
    assert!(LensTransform::new(1, 0, Lens::default()).is_none());
    let transform = LensTransform::new(3, 7, Lens::default()).unwrap();
    assert!(transform.footprint([0.5, 0.5], 0, 7).is_none());
    for bad in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
        for p in [[bad, 0.5], [0.5, bad]] {
            assert!(transform.source_coordinates(p).is_none());
            assert!(transform.footprint(p, 3, 7).is_none());
            assert!(transform.vignette_gain(p).is_none());
        }
    }
}

/// f32 정밀도보다 큰 해상도에서도 footprint의 정수 주소가 사진 밖으로 넘지 않는다.
#[test]
fn footprint_addresses_stay_bounded_at_large_dimensions() {
    let transform = LensTransform::new(u32::MAX, u32::MAX, Lens::default()).unwrap();
    for size in [16_777_217, u32::MAX - 1, u32::MAX] {
        let sample = transform.footprint([1.0, 1.0], size, size).unwrap();
        assert!(sample.pixels.iter().flatten().all(|&v| v < size));
        close(sample.weights.iter().sum(), 1.0);
    }
}

/// EXIF 방향의 크기를 먼저 고정하고 구도 역변환 뒤 렌즈를 계산하는 합성 순서를 확인한다.
#[test]
fn orientation_crop_and_lens_use_full_oriented_dimensions() {
    use photo_core::{edit::EditSpec, geometry::Geometry, orientation::Orientation};
    let lens = Lens::new([0.5, 0.5, 0.5, 0.0, 1.0, 0.5]).unwrap();
    let mut spec = EditSpec::neutral();
    assert!(spec.set_adjustments([0.0, 0.0, 0.25, 0.0, 0.75, 1.0, 0.0]));
    for flip in 0..8 {
        let orientation = Orientation::from_libraw_flip(flip);
        let (w, h) = orientation.output_size(800, 400);
        let geometry = Geometry::new(w, h, &spec);
        let transform = LensTransform::new(w, h, lens).unwrap();
        let corrected = geometry.inverse([1.0, 0.5]);
        assert_eq!(corrected, [0.75, 0.5]);
        let source = transform.source_coordinates(corrected).unwrap();
        // 크롭된 크기가 아닌 원래 방향 적용 크기를 사용하는 독립식이다.
        let r2 = (0.25 * f64::from(w)).powi(2)
            / ((0.5 * f64::from(w)).powi(2) + (0.5 * f64::from(h)).powi(2));
        close(source[0], 0.5 + 0.25 * (1.0 + 0.5 * r2));
        assert_eq!(source[1], 0.5);
        let sample = transform.footprint(corrected, w, h).unwrap();
        for [x, y] in sample.pixels {
            let (sx, sy) = orientation.source_coords(x, y, 800, 400);
            assert!(sx < 800 && sy < 400);
        }
    }
}
