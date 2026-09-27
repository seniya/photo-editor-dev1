//! 선명화 값·원자 저장·독립 합성 품질 계약.
use photo_core::{
    copy_edits::CopyGroups,
    edit::EditSpec,
    preset::{self, Field},
    sharpen::{NEUTRAL, Sharpen},
    xmp,
};
/// 유효 범위와 구버전 중립, 정밀/XMP 왕복, 사전 설정/명시적 복사를 검사한다.
#[test]
fn sharpen_values_and_storage() {
    for (i, bad) in [
        (0, -0.1),
        (0, 2.01),
        (1, 0.0),
        (1, 1.5),
        (1, 4.0),
        (2, -0.1),
        (2, 0.21),
    ] {
        let mut v = NEUTRAL;
        v[i] = bad;
        assert!(Sharpen::new(v).is_none());
    }
    for i in 0..3 {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut v = NEUTRAL;
            v[i] = bad;
            assert!(Sharpen::new(v).is_none());
        }
    }
    let mut spec = EditSpec::neutral();
    spec.set_sharpen(Sharpen::new([1.1234568, 3.0, 0.012345679]).unwrap());
    assert!(!spec.is_neutral(), "선명화 단독 편집은 중립이 아니다");
    let values: Vec<_> = Field::all().map(|f| f.value(&spec).unwrap()).collect();
    assert_eq!(values.len(), photo_core::preset::FULL);
    assert_eq!(
        preset::from_values(&EditSpec::neutral(), &values).unwrap(),
        spec
    );
    for n in [32, 38, 41] {
        assert_eq!(
            preset::from_values(&spec, &values[..n]).unwrap().sharpen(),
            Sharpen::default()
        );
    }
    let xml = xmp::to_xmp(&spec);
    assert_eq!(xmp::from_xmp(&xml).unwrap(), spec);
    for bad in ["NaN", "2.01"] {
        assert!(xmp::from_xmp(&xml.replace("1.1234568", bad)).is_err());
    }
    assert_eq!(
        CopyGroups::default().apply(&EditSpec::neutral(), &spec),
        spec
    );
    assert_eq!(
        CopyGroups {
            sharpen: true,
            ..Default::default()
        }
        .apply(&spec, &EditSpec::neutral()),
        spec
    );
    for preset in preset::BUILT_INS {
        assert_eq!(preset.apply(&spec, 100).unwrap().sharpen(), spec.sharpen());
    }
}
/// 평탄/경계/미세 패턴·문턱의 노이즈 억제와 최대 overshoot를 독립 계산한다.
#[test]
fn sharpen_quality_edges_noise_and_cost() {
    let start = std::time::Instant::now();
    for r in 1..=3 {
        let sharpen = Sharpen::new([2.0, r as f32, 0.0]).unwrap();
        assert_eq!(
            Sharpen::new([0.0, r as f32, 0.2])
                .unwrap()
                .filter(|_, _| [0.123, 0.4, 0.8]),
            [0.123, 0.4, 0.8]
        );
        for x in -5..=5 {
            let center = if x < 0 { 0.2 } else { 0.8 };
            let out = sharpen.filter(|dx, _| [if x + dx < 0 { 0.2 } else { 0.8 }; 3]);
            assert!((out[0] - center).abs() <= 0.100000000001);
            if x == -1 {
                assert!(out[0] < center);
            }
            if x == 0 {
                assert!(out[0] > center);
            }
        }
        let mut before = 0.0;
        let mut after = 0.0;
        let mut guarded = 0.0;
        for seed in 0..1000 {
            let sample = |dx: i32, dy: i32| {
                [0.3 + f64::from((seed + dx * 17 + dy * 31).rem_euclid(101) - 50) * 0.0002; 3]
            };
            before += (sample(0, 0)[0] - 0.3).powi(2);
            after += (sharpen.filter(sample)[0] - 0.3).powi(2);
            guarded +=
                (Sharpen::new([2.0, r as f32, 0.02]).unwrap().filter(sample)[0] - 0.3).powi(2);
        }
        assert!(after > before);
        assert!((guarded - before).abs() < 1e-12);
        eprintln!(
            "radius={r} noise_mse_ratio={} threshold_ratio={}",
            after / before,
            guarded / before
        );
    }
    eprintln!(
        "cpu_quality_elapsed_ms={}",
        start.elapsed().as_secs_f64() * 1000.0
    );
}
