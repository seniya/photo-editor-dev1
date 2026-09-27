//! 노이즈 감소의 값/품질/저장 독립 기준.
use photo_core::{
    copy_edits::CopyGroups,
    denoise::{Denoise, NEUTRAL},
    edit::EditSpec,
    preset::{self, Field},
    xmp,
};
/// 세 필드의 범위, 기본 해제, 정밀 왕복과 명시적 복사 계약을 검사한다.
#[test]
fn denoise_values_storage_and_copy() {
    for i in 0..3 {
        for bad in [-0.01, 1.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut values = NEUTRAL;
            values[i] = bad;
            assert!(Denoise::new(values).is_none());
        }
    }
    let mut spec = EditSpec::neutral();
    spec.set_denoise(Denoise::new([0.12345679, 0.75, 0.3]).unwrap());
    let values: Vec<_> = Field::all().map(|f| f.value(&spec).unwrap()).collect();
    assert_eq!(values.len(), preset::FULL);
    assert_eq!(
        preset::from_values(&EditSpec::neutral(), &values).unwrap(),
        spec
    );
    for size in [32, 38] {
        assert_eq!(
            preset::from_values(&spec, &values[..size])
                .unwrap()
                .denoise(),
            Denoise::default()
        );
    }
    let xml = xmp::to_xmp(&spec);
    assert_eq!(xmp::from_xmp(&xml).unwrap(), spec);
    assert!(xmp::from_xmp(&xml.replace("0.12345679", "NaN")).is_err());
    assert!(xmp::from_xmp(&xml.replace("0.12345679", "1.01")).is_err());
    assert_eq!(
        CopyGroups::default()
            .apply(&EditSpec::neutral(), &spec)
            .denoise(),
        spec.denoise()
    );
    assert_eq!(
        CopyGroups {
            denoise: true,
            ..Default::default()
        }
        .apply(&spec, &EditSpec::neutral()),
        spec
    );
    for preset in preset::BUILT_INS {
        assert_eq!(preset.apply(&spec, 100).unwrap().denoise(), spec.denoise());
    }
}
/// 합성 평탄부 MSE·경계 누출·등휘도 색 노이즈와 세부 손실을 정량화한다.
#[test]
fn denoise_quality_flat_edges_chroma_and_detail() {
    let soft = Denoise::new([1.0, 1.0, 0.0]).unwrap();
    let detail = Denoise::new([1.0, 1.0, 1.0]).unwrap();
    let mut before = 0.0;
    let mut after = 0.0;
    for seed in 0..200 {
        let patch = std::array::from_fn(|i| {
            let n = (((seed * 71 + i * 137 + 19) % 251) as f64 / 250.0 - 0.5) * 0.08;
            [0.3 + n; 3]
        });
        before += (patch[4][0] - 0.3).powi(2);
        after += (soft.filter(patch)[0] - 0.3).powi(2);
    }
    assert!(after < before * 0.5, "flat MSE {before} -> {after}");
    let mut edge = [[0.1; 3]; 9];
    for i in [2, 5, 8] {
        edge[i] = [0.8; 3];
    }
    let leakage = detail.filter(edge)[0] - 0.1;
    assert!(leakage.abs() < 0.0001);
    let mut texture = [[0.3; 3]; 9];
    texture[4] = [0.34; 3];
    let soft_detail = soft.filter(texture)[0];
    let protected = detail.filter(texture)[0];
    assert!(protected > soft_detail && soft_detail < 0.32);
    let mut chroma = [[0.3; 3]; 9];
    chroma[4] = [0.4, 0.3 - 0.1 * 0.2126 / 0.7152, 0.3];
    let filtered = Denoise::new([0.0, 1.0, 0.5]).unwrap().filter(chroma);
    assert!((filtered[0] - 0.3).abs() < 0.03);
    let y = |p: [f64; 3]| p[0] * 0.2126 + p[1] * 0.7152 + p[2] * 0.0722;
    assert!((y(filtered) - y(chroma[4])).abs() < 1e-12);
    for value in [0.0, 0.3, 1.0] {
        assert_eq!(
            Denoise::new([0.0, 0.0, value]).unwrap().filter(chroma),
            chroma[4]
        );
    }
    eprintln!(
        "flat MSE ratio={} edge_leakage={leakage} texture 0.34 -> {soft_detail} / {protected}",
        after / before
    );
}
