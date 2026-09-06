//! 카탈로그 편집 명세. PED1/PED2와 WB·구도를 추가한 PED3를 엄격하게 읽는다.
use crate::{CatalogError, Result};
use photo_core::edit::EditSpec;

/// 확장 보정이 없으면 PED1/PED2를 유지하고 WB·구도가 있으면 PED3로 감싼다.
pub(crate) fn encode(spec: &EditSpec) -> Vec<u8> {
    let neutral = EditSpec::neutral().adjustments();
    if spec.adjustments() != neutral {
        let mut base = *spec;
        base.set_adjustments(neutral);
        let legacy = encode(&base);
        let mut bytes = b"PED3".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.adjustments() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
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
    if let Some(look) = spec.camera_look() {
        bytes[..4].copy_from_slice(b"PED2");
        for value in look.samples().iter().flatten() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

/// 길이·버전·유한 값·허용 범위를 확인하고 잘못된 DB 값을 조용히 클램프하지 않는다.
pub(crate) fn decode(bytes: &[u8]) -> Result<EditSpec> {
    if bytes.starts_with(b"PED3") {
        if ![138, 336].contains(&bytes.len()) {
            return Err(CatalogError::InvalidData("잘린 PED3".into()));
        }
        let size = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        if ![104, 302].contains(&size)
            || size + 34 != bytes.len()
            || (&bytes[6..10] != b"PED1" && &bytes[6..10] != b"PED2")
        {
            return Err(CatalogError::InvalidData("잘못된 PED3 기반 형식".into()));
        }
        let mut spec = decode(&bytes[6..6 + size])?;
        let values = std::array::from_fn(|i| {
            f32::from_le_bytes(
                bytes[6 + size + i * 4..10 + size + i * 4]
                    .try_into()
                    .unwrap(),
            )
        });
        if !spec.set_adjustments(values) || encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("잘못된 WB/구도 값".into()));
        }
        return Ok(spec);
    }
    let with_look = bytes.len() == 302 && bytes.starts_with(b"PED2");
    if !with_look && !(bytes.len() == 104 && bytes.starts_with(b"PED1")) {
        return Err(CatalogError::InvalidData("지원하지 않는 편집 형식".into()));
    }
    let values: Vec<f32> = bytes[4..104]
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
    if with_look {
        let samples = std::array::from_fn(|i| {
            std::array::from_fn(|c| {
                let index = 104 + (i * 3 + c) * 2;
                u16::from_le_bytes([bytes[index], bytes[index + 1]])
            })
        });
        let look = photo_core::camera_look::CameraLook::new(samples)
            .ok_or_else(|| CatalogError::InvalidData("잘못된 카메라 색감 곡선".into()))?;
        spec.set_camera_look(Some(look));
    }
    if encode(&spec) != bytes {
        return Err(CatalogError::InvalidData("범위를 벗어난 편집 값".into()));
    }
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 두 payload 버전을 왕복하고 잘린 곡선·범위 역전·미지원 버전을 거부한다.
    #[test]
    fn camera_curve_payload_preserves_legacy_and_rejects_corruption() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(0.875);
        let legacy = encode(&spec);
        assert_eq!(&legacy[..4], b"PED1");
        assert_eq!(decode(&legacy).unwrap(), spec);
        let look = photo_core::camera_look::CameraLook::new(std::array::from_fn(|i| {
            [((i as f32 / 32.0).sqrt() * 65535.0).round() as u16; 3]
        }))
        .unwrap();
        spec.set_camera_look(Some(look));
        let bytes = encode(&spec);
        assert_eq!(&bytes[..4], b"PED2");
        assert_eq!(decode(&bytes).unwrap(), spec);
        assert!(decode(&bytes[..300]).is_err());
        let mut bad = bytes.clone();
        bad[104] = 1;
        assert!(decode(&bad).is_err());
        let mut bad = bytes;
        bad[..4].copy_from_slice(b"PED9");
        assert!(decode(&bad).is_err());
        spec.set_camera_look(None);
        assert_eq!(encode(&spec), legacy);
    }
}

#[cfg(test)]
mod adjustment_tests {
    use super::*;
    /// 확장 명세의 정확한 왕복과 악성 중첩·잘린 버퍼·비유한 수를 거부한다.
    #[test]
    fn extension_payload_validation() {
        let mut spec = EditSpec::neutral();
        spec.set_wb(0.5, -0.25);
        let bytes = encode(&spec);
        assert_eq!(decode(&bytes).unwrap(), spec);
        let mut nested = bytes.clone();
        nested[6..10].copy_from_slice(b"PED3");
        assert!(decode(&nested).is_err());
        let mut invalid = bytes.clone();
        invalid[110..114].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode(&invalid).is_err());
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
    }
}
