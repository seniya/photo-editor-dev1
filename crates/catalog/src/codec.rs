//! 카탈로그 편집 명세. PED1~10의 곡선·구도·렌즈·노이즈·선명화·마스크·Basic 확장을 엄격하게 읽는다.
use crate::{CatalogError, Result};
use photo_core::edit::EditSpec;

/// 확장 보정이 없으면 PED1/PED2를 유지하고 WB·구도가 있으면 PED3로 감싼다.
pub(crate) fn encode(spec: &EditSpec) -> Vec<u8> {
    // PED14(태그 `PEDE`)는 가장 바깥층이다. 두 번째 마스크 묶음(5~8)과 그 로컬 값이 없으면 붙이지 않는다.
    if !spec.extra_masks().is_empty() || !spec.extra_mask_locals().is_identity() {
        let mut base = *spec;
        base.set_extra_masks(Default::default(), Default::default());
        let legacy = encode(&base);
        let mut bytes = b"PEDE".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec
            .extra_masks()
            .values()
            .into_iter()
            .chain(spec.extra_mask_locals().values())
        {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    // PED13(태그 `PEDD`)는 가장 바깥층이다. 점 제거가 없으면 붙이지 않는다.
    if !spec.spots().is_empty() {
        let mut base = *spec;
        base.set_spots(Default::default());
        let legacy = encode(&base);
        let mut bytes = b"PEDD".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.spots().values() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    // PED12(태그 `PEDC`)는 가장 바깥층이다. 마스크별 로컬 값이 모두 0이면 붙이지 않는다.
    if !spec.mask_locals().is_identity() {
        let mut base = *spec;
        base.set_mask_locals(Default::default());
        let legacy = encode(&base);
        let mut bytes = b"PEDC".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.mask_locals().values() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    // PED11(태그 `PEDB`)은 PED10보다도 바깥층이다. 확장 층 값이 모두 0이면 붙이지 않는다.
    // 기반 길이는 u32다(마스크·곡선을 담은 PED10이 u16을 넘을 여지를 남긴다).
    if !spec.extension().is_identity() {
        let mut base = *spec;
        base.set_extension(Default::default());
        let legacy = encode(&base);
        let mut bytes = b"PEDB".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.extension().values() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    // PED10(태그 `PEDA`)은 가장 바깥 층이다. Basic 확장 값이 모두 0이면 붙이지 않으므로
    // 새 도구를 쓰지 않은 편집은 이전 빌드에서도 그대로 열린다(ADR-0137).
    if !spec.basic().is_identity() {
        let mut base = *spec;
        base.set_basic(Default::default());
        let legacy = encode(&base);
        let mut bytes = b"PEDA".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.basic().values() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    if !spec.masks().is_empty() {
        let mut base = *spec;
        base.set_masks(Default::default());
        let legacy = encode(&base);
        // 래스터 참조가 있으면 PED9다. 이전 앱은 PED9를 모르는 형식으로 거부한다(ADR-0114).
        let tag = if spec.masks().has_raster() {
            b"PED9"
        } else {
            b"PED8"
        };
        let mut bytes = tag.to_vec();
        bytes.extend_from_slice(&(legacy.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.masks().values() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    if !spec.color_edit().is_identity() {
        let mut base = *spec;
        base.set_color_edit(Default::default());
        let legacy = encode(&base);
        let mut bytes = b"PED7".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.color_edit().values() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    if spec.sharpen() != photo_core::sharpen::Sharpen::default() {
        let mut base = *spec;
        base.set_sharpen(Default::default());
        let legacy = encode(&base);
        let mut bytes = b"PED6".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.sharpen().values() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    if spec.denoise() != photo_core::denoise::Denoise::default() {
        let mut base = *spec;
        base.set_denoise(Default::default());
        let legacy = encode(&base);
        let mut bytes = b"PED5".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.denoise().values() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    if spec.lens() != photo_core::lens::Lens::default() {
        let mut base = *spec;
        base.set_lens(Default::default());
        let legacy = encode(&base);
        let mut bytes = b"PED4".to_vec();
        bytes.extend_from_slice(&(legacy.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&legacy);
        for value in spec.lens().values() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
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
    if bytes.starts_with(b"PEDE") {
        let masks = photo_core::masks::VALUE_COUNT;
        let extra = (masks + photo_core::mask_locals::VALUE_COUNT) * 4;
        if bytes.len() < 8 + 104 + extra {
            return Err(CatalogError::InvalidData("잘린 PED14".into()));
        }
        let size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        if size.checked_add(8 + extra) != Some(bytes.len())
            || ![
                b"PED1", b"PED2", b"PED3", b"PED4", b"PED5", b"PED6", b"PED7", b"PED8", b"PED9",
                b"PEDA", b"PEDB", b"PEDC", b"PEDD",
            ]
            .contains(&bytes[8..12].try_into().unwrap())
        {
            return Err(CatalogError::InvalidData("잘못된 PED14 기반".into()));
        }
        let mut spec = decode(&bytes[8..8 + size])?;
        let values: Vec<_> = bytes[8 + size..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        let extra_masks = photo_core::masks::Masks::from_values(&values[..masks])
            .ok_or_else(|| CatalogError::InvalidData("잘못된 두 번째 마스크".into()))?;
        let locals = photo_core::mask_locals::MaskLocals::from_values(&values[masks..])
            .ok_or_else(|| CatalogError::InvalidData("잘못된 두 번째 마스크 로컬 값".into()))?;
        if !spec.set_extra_masks(extra_masks, locals) {
            return Err(CatalogError::InvalidData(
                "두 번째 마스크 묶음에는 격자를 쓸 수 없습니다".into(),
            ));
        }
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED14".into()));
        }
        return Ok(spec);
    }
    if bytes.starts_with(b"PEDD") {
        let extra = photo_core::spots::VALUE_COUNT * 4;
        if bytes.len() < 8 + 104 + extra {
            return Err(CatalogError::InvalidData("잘린 PED13".into()));
        }
        let size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        if size.checked_add(8 + extra) != Some(bytes.len())
            || ![
                b"PED1", b"PED2", b"PED3", b"PED4", b"PED5", b"PED6", b"PED7", b"PED8", b"PED9",
                b"PEDA", b"PEDB", b"PEDC",
            ]
            .contains(&bytes[8..12].try_into().unwrap())
        {
            return Err(CatalogError::InvalidData("잘못된 PED13 기반".into()));
        }
        let mut spec = decode(&bytes[8..8 + size])?;
        let values: Vec<_> = bytes[8 + size..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        spec.set_spots(
            photo_core::spots::Spots::from_values(&values)
                .ok_or_else(|| CatalogError::InvalidData("잘못된 점 제거 값".into()))?,
        );
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED13".into()));
        }
        return Ok(spec);
    }
    if bytes.starts_with(b"PEDC") {
        let extra = photo_core::mask_locals::VALUE_COUNT * 4;
        if bytes.len() < 8 + 104 + extra {
            return Err(CatalogError::InvalidData("잘린 PED12".into()));
        }
        let size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        if size.checked_add(8 + extra) != Some(bytes.len())
            || ![
                b"PED1", b"PED2", b"PED3", b"PED4", b"PED5", b"PED6", b"PED7", b"PED8", b"PED9",
                b"PEDA", b"PEDB",
            ]
            .contains(&bytes[8..12].try_into().unwrap())
        {
            return Err(CatalogError::InvalidData("잘못된 PED12 기반".into()));
        }
        let mut spec = decode(&bytes[8..8 + size])?;
        let values: Vec<_> = bytes[8 + size..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        spec.set_mask_locals(
            photo_core::mask_locals::MaskLocals::from_values(&values)
                .ok_or_else(|| CatalogError::InvalidData("잘못된 마스크 로컬 값".into()))?,
        );
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED12".into()));
        }
        return Ok(spec);
    }
    if bytes.starts_with(b"PEDB") {
        let extra = photo_core::extension::VALUE_COUNT * 4;
        if bytes.len() < 8 + 104 + extra {
            return Err(CatalogError::InvalidData("잘린 PED11".into()));
        }
        let size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        if size.checked_add(8 + extra) != Some(bytes.len())
            || ![
                b"PED1", b"PED2", b"PED3", b"PED4", b"PED5", b"PED6", b"PED7", b"PED8", b"PED9",
                b"PEDA",
            ]
            .contains(&bytes[8..12].try_into().unwrap())
        {
            return Err(CatalogError::InvalidData("잘못된 PED11 기반".into()));
        }
        let mut spec = decode(&bytes[8..8 + size])?;
        let values: Vec<_> = bytes[8 + size..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        spec.set_extension(
            photo_core::extension::Extension::from_values(&values)
                .ok_or_else(|| CatalogError::InvalidData("잘못된 확장 층 값".into()))?,
        );
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED11".into()));
        }
        return Ok(spec);
    }
    if bytes.starts_with(b"PEDA") {
        let extra = photo_core::basic::VALUE_COUNT * 4;
        if bytes.len() < 6 + 104 + extra {
            return Err(CatalogError::InvalidData("잘린 PED10".into()));
        }
        let size = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        if size + 6 + extra != bytes.len()
            || ![
                b"PED1", b"PED2", b"PED3", b"PED4", b"PED5", b"PED6", b"PED7", b"PED8", b"PED9",
            ]
            .contains(&bytes[6..10].try_into().unwrap())
        {
            return Err(CatalogError::InvalidData("잘못된 PED10 기반".into()));
        }
        let mut spec = decode(&bytes[6..6 + size])?;
        let values: Vec<_> = bytes[6 + size..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        spec.set_basic(
            photo_core::basic::Basic::from_values(&values)
                .ok_or_else(|| CatalogError::InvalidData("잘못된 Basic 확장 값".into()))?,
        );
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED10".into()));
        }
        return Ok(spec);
    }
    // PED8(벡터 마스크)과 PED9(래스터 참조 포함)는 같은 배치다. 어느 쪽인지는 정규
    // 재인코딩 비교가 강제한다: 래스터를 담은 PED8·래스터 없는 PED9는 거부된다.
    if bytes.starts_with(b"PED8") || bytes.starts_with(b"PED9") {
        let extra = photo_core::masks::VALUE_COUNT * 4;
        if bytes.len() < 6 + 104 + extra || bytes.len() > 6 + 716 + extra {
            return Err(CatalogError::InvalidData("잘린 PED8/9".into()));
        }
        let size = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        if size + 6 + extra != bytes.len()
            || ![
                b"PED1", b"PED2", b"PED3", b"PED4", b"PED5", b"PED6", b"PED7",
            ]
            .contains(&bytes[6..10].try_into().unwrap())
        {
            return Err(CatalogError::InvalidData("잘못된 PED8/9 기반".into()));
        }
        let mut spec = decode(&bytes[6..6 + size])?;
        let values: Vec<_> = bytes[6 + size..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        spec.set_masks(
            photo_core::masks::Masks::from_values(&values)
                .ok_or_else(|| CatalogError::InvalidData("잘못된 마스크".into()))?,
        );
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED8/9".into()));
        }
        return Ok(spec);
    }
    if bytes.starts_with(b"PED7") {
        let extra = photo_core::color_edit::VALUE_COUNT * 4;
        if bytes.len() < 6 + 104 + extra || bytes.len() > 6 + 402 + extra {
            return Err(CatalogError::InvalidData("잘린 PED7".into()));
        }
        let size = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        if size + 6 + extra != bytes.len()
            || ![b"PED1", b"PED2", b"PED3", b"PED4", b"PED5", b"PED6"]
                .contains(&bytes[6..10].try_into().unwrap())
        {
            return Err(CatalogError::InvalidData("잘못된 PED7 기반 형식".into()));
        }
        let mut spec = decode(&bytes[6..6 + size])?;
        let values: Vec<_> = bytes[6 + size..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v))
            .collect();
        spec.set_color_edit(
            photo_core::color_edit::ColorEdit::from_values(&values)
                .ok_or_else(|| CatalogError::InvalidData("잘못된 색 편집".into()))?,
        );
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED7".into()));
        }
        return Ok(spec);
    }
    if bytes.starts_with(b"PED6") {
        if ![
            122, 156, 320, 354, 152, 186, 350, 384, 140, 174, 338, 372, 170, 204, 368, 402,
        ]
        .contains(&bytes.len())
        {
            return Err(CatalogError::InvalidData("잘린 PED6".into()));
        }
        let size = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        if ![
            104, 138, 302, 336, 134, 168, 332, 366, 122, 156, 320, 354, 152, 186, 350, 384,
        ]
        .contains(&size)
            || size + 18 != bytes.len()
            || ![
                b"PED1".as_slice(),
                b"PED2".as_slice(),
                b"PED3".as_slice(),
                b"PED4".as_slice(),
                b"PED5".as_slice(),
            ]
            .contains(&&bytes[6..10])
        {
            return Err(CatalogError::InvalidData("잘못된 PED6 기반 형식".into()));
        }
        let mut spec = decode(&bytes[6..6 + size])?;
        let values = std::array::from_fn(|i| {
            f32::from_le_bytes(
                bytes[6 + size + i * 4..10 + size + i * 4]
                    .try_into()
                    .unwrap(),
            )
        });
        spec.set_sharpen(
            photo_core::sharpen::Sharpen::new(values)
                .ok_or_else(|| CatalogError::InvalidData("잘못된 선명화 값".into()))?,
        );
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED6".into()));
        }
        return Ok(spec);
    }
    if bytes.starts_with(b"PED5") {
        if ![122, 156, 320, 354, 152, 186, 350, 384].contains(&bytes.len()) {
            return Err(CatalogError::InvalidData("잘린 PED5".into()));
        }
        let size = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        if ![104, 138, 302, 336, 134, 168, 332, 366].contains(&size)
            || size + 18 != bytes.len()
            || ![
                b"PED1".as_slice(),
                b"PED2".as_slice(),
                b"PED3".as_slice(),
                b"PED4".as_slice(),
            ]
            .contains(&&bytes[6..10])
        {
            return Err(CatalogError::InvalidData("잘못된 PED5 기반 형식".into()));
        }
        let mut spec = decode(&bytes[6..6 + size])?;
        let values = std::array::from_fn(|i| {
            f32::from_le_bytes(
                bytes[6 + size + i * 4..10 + size + i * 4]
                    .try_into()
                    .unwrap(),
            )
        });
        spec.set_denoise(
            photo_core::denoise::Denoise::new(values)
                .ok_or_else(|| CatalogError::InvalidData("잘못된 노이즈 감소 값".into()))?,
        );
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED5".into()));
        }
        return Ok(spec);
    }
    if bytes.starts_with(b"PED4") {
        if ![134, 168, 332, 366].contains(&bytes.len()) {
            return Err(CatalogError::InvalidData("잘린 PED4".into()));
        }
        let size = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        if ![104, 138, 302, 336].contains(&size)
            || size + 30 != bytes.len()
            || ![b"PED1".as_slice(), b"PED2".as_slice(), b"PED3".as_slice()]
                .contains(&&bytes[6..10])
        {
            return Err(CatalogError::InvalidData("잘못된 PED4 기반 형식".into()));
        }
        let mut spec = decode(&bytes[6..6 + size])?;
        let values = std::array::from_fn(|i| {
            f32::from_le_bytes(
                bytes[6 + size + i * 4..10 + size + i * 4]
                    .try_into()
                    .unwrap(),
            )
        });
        spec.set_lens(
            photo_core::lens::Lens::new(values)
                .ok_or_else(|| CatalogError::InvalidData("잘못된 렌즈 값".into()))?,
        );
        if encode(&spec) != bytes {
            return Err(CatalogError::InvalidData("비정규 PED4".into()));
        }
        return Ok(spec);
    }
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
    /// PED6에서 모든 하위 payload와 강도 0 설정도 보존하며 절단/중첩을 거부한다.
    #[test]
    fn sharpen_payload_roundtrip_and_corruption() {
        for denoise in [
            Default::default(),
            photo_core::denoise::Denoise::new([0.3, 0.7, 0.4]).unwrap(),
        ] {
            for radius in [1.0, 2.0, 3.0] {
                let mut spec = EditSpec::neutral();
                spec.set_denoise(denoise);
                let legacy = encode(&spec);
                assert_eq!(decode(&legacy).unwrap().sharpen(), Default::default());
                spec.set_sharpen(
                    photo_core::sharpen::Sharpen::new([1.2345679, radius, 0.01]).unwrap(),
                );
                let bytes = encode(&spec);
                assert_eq!(&bytes[..4], b"PED6");
                assert_eq!(decode(&bytes).unwrap(), spec);
                for n in 0..bytes.len() {
                    assert!(decode(&bytes[..n]).is_err());
                }
                let mut bad = bytes.clone();
                bad[6..10].copy_from_slice(b"PED6");
                assert!(decode(&bad).is_err());
                let n = bad.len();
                bad = bytes;
                bad[n - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
                assert!(decode(&bad).is_err());
                spec.set_sharpen(Default::default());
                assert_eq!(encode(&spec), legacy);
            }
        }
    }

    /// PED1~3 기반별 렌즈 정확 왕복, 모든 절단/비정규 중첩/비유한/범위 오류를 거부한다.
    #[test]
    fn denoise_payload_preserves_legacy_and_rejects_corruption() {
        for curve in [false, true] {
            for adjusted in [false, true] {
                let mut spec = EditSpec::neutral();
                if curve {
                    spec.set_camera_look(photo_core::camera_look::CameraLook::new(
                        std::array::from_fn(|i| {
                            [((i as f32 / 32.0).sqrt() * 65535.0).round() as u16; 3]
                        }),
                    ));
                }
                if adjusted {
                    spec.set_wb(0.25, -0.25);
                }
                let legacy = encode(&spec);
                assert_eq!(decode(&legacy).unwrap().denoise(), Default::default());
                spec.set_denoise(
                    photo_core::denoise::Denoise::new([0.123_456_79, 0.8, 0.6]).unwrap(),
                );
                for lens in [
                    photo_core::lens::Lens::default(),
                    photo_core::lens::Lens::new([0.2, 0.3, 0.7, 1.0, 1.0, 0.5]).unwrap(),
                ] {
                    let mut combined = spec;
                    combined.set_lens(lens);
                    assert_eq!(decode(&encode(&combined)).unwrap(), combined);
                }
                let encoded = encode(&spec);
                assert_eq!(&encoded[..4], b"PED5");
                assert_eq!(decode(&encoded).unwrap(), spec);
                for end in 0..encoded.len() {
                    assert!(decode(&encoded[..end]).is_err());
                }
                for invalid in [f32::NAN, f32::INFINITY, 1.01] {
                    let mut bad = encoded.clone();
                    let start = encoded.len() - 12;
                    bad[start..start + 4].copy_from_slice(&invalid.to_le_bytes());
                    assert!(decode(&bad).is_err());
                }
                let mut nested = encoded.clone();
                nested[6..10].copy_from_slice(b"PED5");
                assert!(decode(&nested).is_err());
                spec.set_denoise(Default::default());
                assert_eq!(encode(&spec), legacy);
            }
        }
    }
    /// PED1~3 기반별 렌즈 정확 왕복, 모든 절단/비정규 중첩/비유한/범위 오류를 거부한다.
    #[test]
    fn lens_payload_preserves_legacy_and_rejects_corruption() {
        for curve in [false, true] {
            for adjusted in [false, true] {
                let mut spec = EditSpec::neutral();
                if curve {
                    spec.set_camera_look(photo_core::camera_look::CameraLook::new(
                        std::array::from_fn(|i| {
                            [((i as f32 / 32.0).sqrt() * 65535.0).round() as u16; 3]
                        }),
                    ));
                }
                if adjusted {
                    spec.set_wb(0.25, -0.25);
                }
                let legacy = encode(&spec);
                assert_eq!(decode(&legacy).unwrap().lens(), Default::default());
                spec.set_lens(
                    photo_core::lens::Lens::new([-0.123_456_79, 0.3, 0.7, 1.234_567_9, 1.25, 0.6])
                        .unwrap(),
                );
                let encoded = encode(&spec);
                assert_eq!(&encoded[..4], b"PED4");
                assert_eq!(decode(&encoded).unwrap(), spec);
                for end in 0..encoded.len() {
                    assert!(decode(&encoded[..end]).is_err());
                }
                for invalid in [f32::NAN, f32::INFINITY, 0.51] {
                    let mut bad = encoded.clone();
                    let start = encoded.len() - 24;
                    bad[start..start + 4].copy_from_slice(&invalid.to_le_bytes());
                    assert!(decode(&bad).is_err());
                }
                let mut nested = encoded.clone();
                nested[6..10].copy_from_slice(b"PED4");
                assert!(decode(&nested).is_err());
                spec.set_lens(Default::default());
                assert_eq!(encode(&spec), legacy);
            }
        }
    }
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
mod basic_tests {
    use super::*;
    use photo_core::basic::{Basic, Slot};

    /// PED10은 값이 있을 때만 붙고, 모든 이전 형식을 감싸며, 손상·예약 슬롯·비정규 바이트를 거부한다.
    #[test]
    fn ped10_wraps_any_legacy_payload_and_is_strict() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(0.5);
        let legacy = encode(&spec);
        assert!(legacy.starts_with(b"PED1"), "Basic 확장이 없으면 이전 태그");
        let mut basic = Basic::default();
        basic.set(Slot::Vibrance, 0.4);
        basic.set(Slot::Whites, -0.25);
        spec.set_basic(basic);
        let bytes = encode(&spec);
        assert!(bytes.starts_with(b"PEDA"));
        assert_eq!(decode(&bytes).unwrap(), spec);
        // 마스크(PED8)까지 감싼다.
        let mut masks = spec.masks();
        masks.0[0] = photo_core::masks::Mask::new(1).unwrap();
        spec.set_masks(masks);
        let nested = encode(&spec);
        assert_eq!(&nested[6..10], b"PED8");
        assert_eq!(decode(&nested).unwrap(), spec);
        let mut truncated = bytes.clone();
        truncated.pop();
        assert!(decode(&truncated).is_err());
        let mut reserved = bytes.clone();
        let at = bytes.len() - 4;
        // 마지막 슬롯(그레인 거칠기 차이)은 −0.5~0.5만 허용한다.
        reserved[at..].copy_from_slice(&0.9f32.to_le_bytes());
        assert!(decode(&reserved).is_err(), "범위 밖 슬롯 값 거부");
        // 값이 모두 0인 PED10은 정규형이 아니다(정규형은 이전 태그).
        let mut zero = bytes.clone();
        let tail = zero.len() - photo_core::basic::VALUE_COUNT * 4;
        zero[tail..].fill(0);
        assert!(decode(&zero).is_err());
        let mut nested_tag = bytes.clone();
        nested_tag[6..10].copy_from_slice(b"PEDA");
        assert!(decode(&nested_tag).is_err(), "PED10 안의 PED10 거부");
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

#[cfg(test)]
mod color_tests {
    use super::*;
    /// PED7 왕복·절단·중첩·비정규 값과 기존 바이트 보존을 검증한다.
    #[test]
    fn color_payload_is_strict_and_legacy_bytes_survive() {
        let mut spec = EditSpec::neutral();
        let legacy = encode(&spec);
        spec.set_color_edit(
            photo_core::color_edit::ColorEdit::new([Default::default(); 4], [[0.1; 3]; 3]).unwrap(),
        );
        let bytes = encode(&spec);
        assert_eq!(decode(&bytes).unwrap(), spec);
        for n in 0..bytes.len() {
            assert!(decode(&bytes[..n]).is_err());
        }
        let mut bad = bytes.clone();
        bad[6..10].copy_from_slice(b"PED7");
        assert!(decode(&bad).is_err());
        let mut bad = bytes.clone();
        bad.extend([0; 4]);
        assert!(decode(&bad).is_err());
        let mut bad = bytes;
        let n = bad.len();
        bad[n - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode(&bad).is_err());
        spec.set_color_edit(Default::default());
        assert_eq!(encode(&spec), legacy);
    }

    /// PED11(`PEDB`)은 확장 층 값이 있을 때만 PED10까지 감싸고, 예약 슬롯·손상·비정규 바이트를 거부한다.
    #[test]
    fn ped11_wraps_ped10_and_is_strict() {
        use photo_core::basic::{Basic, Slot};
        use photo_core::extension::{Extension, Slot as E};
        let mut spec = EditSpec::neutral();
        let mut basic = Basic::default();
        basic.set(Slot::Clarity, 0.3);
        spec.set_basic(basic);
        assert!(encode(&spec).starts_with(b"PEDA"));
        let mut ext = Extension::default();
        ext.set(E::OrangeSaturation, -0.5);
        ext.set(E::CurveShadows, 0.4);
        spec.set_extension(ext);
        let bytes = encode(&spec);
        assert!(bytes.starts_with(b"PEDB"));
        assert_eq!(&bytes[8..12], b"PEDA");
        assert_eq!(decode(&bytes).unwrap(), spec);
        let mut reserved = bytes.clone();
        let at = bytes.len() - 4;
        reserved[at..].copy_from_slice(&0.5f32.to_le_bytes());
        assert!(decode(&reserved).is_err(), "예약 슬롯 거부");
        let mut truncated = bytes.clone();
        truncated.pop();
        assert!(decode(&truncated).is_err());
        let mut zero = bytes.clone();
        let tail = zero.len() - photo_core::extension::VALUE_COUNT * 4;
        zero[tail..].fill(0);
        assert!(decode(&zero).is_err(), "값이 모두 0인 PED11은 비정규");
        // XMP 왕복(pdev:ExtensionV1)과 Lightroom 태그.
        let xmp = photo_core::xmp::to_xmp(&spec);
        assert!(
            xmp.contains("ExtensionV1") && xmp.contains("<crs:SaturationAdjustmentOrange>-50<"),
            "{xmp}"
        );
        assert!(
            xmp.contains("<crs:ParametricShadows>+40<")
                && xmp.contains("<crs:ParametricMidtoneSplit>50<")
        );
        assert_eq!(photo_core::xmp::from_xmp(&xmp).unwrap().extension(), ext);
    }

    /// PED12(`PEDC`)는 마스크 로컬 값이 있을 때만 PED11까지 감싸고 예약 슬롯·비정규 바이트를 거부한다.
    #[test]
    fn ped12_wraps_mask_locals_and_is_strict() {
        use photo_core::extension::{Extension, Slot as E};
        use photo_core::mask_locals::{Local, MaskLocals};
        let mut spec = EditSpec::neutral();
        let mut masks = spec.masks();
        masks.0[0] = photo_core::masks::Mask::new(2).unwrap();
        spec.set_masks(masks);
        let mut ext = Extension::default();
        ext.set(E::CurveDarks, 0.2);
        spec.set_extension(ext);
        let mut locals = MaskLocals::default();
        locals.set(0, Local::Clarity, 0.6);
        spec.set_mask_locals(locals);
        let bytes = encode(&spec);
        assert!(bytes.starts_with(b"PEDC"));
        assert_eq!(&bytes[8..12], b"PEDB");
        assert_eq!(decode(&bytes).unwrap(), spec);
        let mut reserved = bytes.clone();
        let at = bytes.len() - 4;
        reserved[at..].copy_from_slice(&0.5f32.to_le_bytes());
        assert!(decode(&reserved).is_err());
        let mut zero = bytes.clone();
        let tail = zero.len() - photo_core::mask_locals::VALUE_COUNT * 4;
        zero[tail..].fill(0);
        assert!(decode(&zero).is_err());
        let xmp = photo_core::xmp::to_xmp(&spec);
        assert!(xmp.contains("MaskLocalsV1"));
        assert_eq!(
            photo_core::xmp::from_xmp(&xmp).unwrap().mask_locals(),
            locals
        );
    }

    /// PED14(`PEDE`)는 두 번째 마스크 묶음이 있을 때만 붙고, 그 묶음의 격자 마스크는 거부한다.
    #[test]
    fn ped14_wraps_second_mask_bank() {
        use photo_core::mask_locals::{Local, MaskLocals};
        use photo_core::masks::{Mask, Masks};
        let mut spec = EditSpec::neutral();
        let mut extra = Masks::default();
        extra.0[1] = Mask::new(2).unwrap();
        let mut locals = MaskLocals::default();
        locals.set(1, Local::Dehaze, 0.4);
        assert!(spec.set_extra_masks(extra, locals));
        let bytes = encode(&spec);
        assert!(bytes.starts_with(b"PEDE"));
        assert_eq!(decode(&bytes).unwrap(), spec);
        let mut raster = Masks::default();
        raster.0[0] = Mask::raster([7; 32]);
        assert!(
            !spec.set_extra_masks(raster, MaskLocals::default()),
            "격자 거부"
        );
        let xmp = photo_core::xmp::to_xmp(&spec);
        assert!(xmp.contains("MasksExtraV1"));
        let back = photo_core::xmp::from_xmp(&xmp).unwrap();
        assert_eq!(back.extra_masks(), extra);
        assert_eq!(back.extra_mask_locals(), locals);
    }
}
