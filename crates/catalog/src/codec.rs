//! 카탈로그 편집 명세 v1. XMP의 소수점 반올림 없이 f32 비트를 보존한다.
use crate::{CatalogError, Result};
use photo_core::edit::EditSpec;

/// 버전 헤더와 25개 f32 값을 little-endian으로 기록한다.
pub(crate) fn encode(spec: &EditSpec) -> Vec<u8> {
    let mut bytes = b"PED1".to_vec();
    let values = [
        spec.exposure_ev(),
        spec.contrast(),
        spec.shadows(),
        spec.highlights(),
        spec.highlight_headroom(),
        spec.black_point(),
        spec.white_point(),
    ];
    for value in values.into_iter().chain(spec.hsl().into_iter().flatten()) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// 길이·버전·유한 값·허용 범위를 확인하고 잘못된 DB 값을 조용히 클램프하지 않는다.
pub(crate) fn decode(bytes: &[u8]) -> Result<EditSpec> {
    if bytes.len() != 104 || &bytes[..4] != b"PED1" {
        return Err(CatalogError::InvalidData("지원하지 않는 편집 형식".into()));
    }
    let values: Vec<f32> = bytes[4..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| f32::from_le_bytes(*v))
        .collect();
    if values.iter().any(|v| !v.is_finite()) {
        return Err(CatalogError::InvalidData("유한하지 않은 편집 값".into()));
    }
    let mut spec = EditSpec::neutral();
    spec.set_exposure_ev(values[0]);
    spec.set_contrast(values[1]);
    spec.set_shadows(values[2]);
    spec.set_highlights(values[3]);
    spec.set_highlight_headroom(values[4]);
    // 화이트를 먼저 설정한다. setter 사이의 유효 범위 제약을 지킨다.
    spec.set_white_point(values[6]);
    spec.set_black_point(values[5]);
    for (band, v) in values[7..].as_chunks::<3>().0.iter().enumerate() {
        spec.set_hsl_band(band, v[0], v[1], v[2]);
    }
    if encode(&spec) != bytes {
        return Err(CatalogError::InvalidData("범위를 벗어난 편집 값".into()));
    }
    Ok(spec)
}
