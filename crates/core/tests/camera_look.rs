//! 선택적 색감 곡선의 정본 저장 계약과 이전 XMP 호환성.
use photo_core::{camera_look::CameraLook, edit::EditSpec, xmp};

/// 채널별로 다른 단조 곡선을 만들어 고정점 전체가 왕복하는지 검사한다.
#[test]
fn camera_look_roundtrip_and_removal_preserve_other_edits() {
    let look = CameraLook::new(std::array::from_fn(|i| {
        std::array::from_fn(|c| {
            ((i as f32 / 32.0).powf(0.7 + c as f32 * 0.15) * 65535.0).round() as u16
        })
    }))
    .unwrap();
    let mut spec = EditSpec::neutral();
    spec.set_exposure_ev(1.25);
    spec.set_camera_look(Some(look));
    assert!(!spec.is_neutral());
    assert_eq!(xmp::from_xmp(&xmp::to_xmp(&spec)).unwrap(), spec);
    spec.set_camera_look(None);
    assert_eq!(spec.exposure_ev(), 1.25);
    assert!(!xmp::to_xmp(&spec).contains("CameraLookV1"));
    assert_eq!(xmp::from_xmp(&xmp::to_xmp(&spec)).unwrap(), spec);
    assert!(
        xmp::from_xmp("<rdf:RDF><pdev:CameraLookV1>0 NaN 65535</pdev:CameraLookV1></rdf:RDF>")
            .is_err()
    );
    assert!(
        xmp::from_xmp("<rdf:RDF><pdev:CameraLookV1>0 1 2</pdev:CameraLookV1></rdf:RDF>").is_err()
    );
    assert!(
        xmp::from_xmp("<rdf:RDF><pdev:ExposureEv>1</pdev:ExposureEv></rdf:RDF>")
            .unwrap()
            .camera_look()
            .is_none()
    );
}
