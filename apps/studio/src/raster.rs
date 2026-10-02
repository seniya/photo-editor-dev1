//! JPEG·TIFF 원본(roadmap_131 C7a). RAW가 아닌 sRGB 그림을 16비트 선형 3채널 프레임으로 바꿔
//! RAW와 같은 GPU 현상 경로(`CfaPattern::NoCfa`)에 넣는다.
//!
//! 색은 sRGB로 가정하고(내장 ICC는 읽지 않는다), 카메라 행렬은 항등·WB는 이미 적용됨으로 둔다.
//! 그래서 중립 편집은 원본 그림을 그대로 다시 보인다. 켈빈 WB는 제공하지 않는다(색조 상대값만).
//! EXIF에서 방향과 촬영 정보(제조사·모델·ISO·셔터·조리개·초점거리·렌즈·촬영 시각)를 읽는다(G4).
use photo_catalog::PhotoMetadata;
use photo_core::{
    orientation::Orientation,
    raw_frame::{ActiveArea, BlackLevel, CfaPattern, ColorCalibration, RawFrame, RawMetadata},
};
use std::path::Path;

/// 가져올 수 있는 그림 파일 확장자(소문자). HEIC·HEIF는 OS 해독기로 연다(G7).
pub const EXTENSIONS: [&str; 7] = ["jpg", "jpeg", "tif", "tiff", "heic", "heif", "hif"];

/// 한 변 최대 화소 수. 해독 전 머리글로 검사해 비정상 파일이 메모리를 고갈시키지 않게 한다.
const MAX_EDGE: u32 = 30_000;
/// 최대 화소 수(약 200MP).
const MAX_PIXELS: u64 = 200_000_000;

/// 그림 파일(JPEG·TIFF)인지 확장자로 판단한다.
pub fn is_raster(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// 가져오기 대상인지: RAW, 또는 같은 이름의 RAW가 옆에 없는 JPEG·TIFF.
///
/// Lightroom 기본값처럼 RAW+JPEG 쌍의 JPEG는 따로 가져오지 않는다. 두 파일이 같은
/// `이름.xmp`를 쓰게 되어 RAW의 XMP 기록이 충돌하기 때문이다.
pub fn importable(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if photo_catalog::RAW_EXTENSIONS
        .iter()
        .any(|raw| raw.eq_ignore_ascii_case(ext))
    {
        return true;
    }
    is_raster(path) && !paired_with_raw(path)
}

/// 같은 폴더에 같은 이름의 RAW가 있는지.
fn paired_with_raw(path: &Path) -> bool {
    photo_catalog::RAW_EXTENSIONS.iter().any(|raw| {
        path.with_extension(raw).is_file()
            || path.with_extension(raw.to_ascii_uppercase()).is_file()
    })
}

/// JPEG인지.
fn is_jpeg(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
}

/// 치수 상한을 검사한다.
fn check_size(width: u32, height: u32) -> Result<(), String> {
    if width == 0
        || height == 0
        || width > MAX_EDGE
        || height > MAX_EDGE
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(format!("지원하지 않는 그림 크기입니다: {width}×{height}"));
    }
    Ok(())
}

/// 해독하지 않고 치수와 방향만 읽는다(등록용).
pub fn metadata(path: &Path) -> Result<PhotoMetadata, String> {
    let (width, height, _, exif) = header(path)?;
    let exif = exif.unwrap_or_default();
    Ok(PhotoMetadata {
        make: exif.make.clone(),
        model: exif.model.clone(),
        width,
        height,
        capture: Some(exif.capture()),
    })
}

/// 치수·방향(LibRaw flip 표기)과 EXIF.
fn header(path: &Path) -> Result<(u32, u32, Orientation, Option<crate::exif::Exif>), String> {
    if crate::heif::is_heif(path) {
        // 해독기가 HEIF 회전을 적용하므로 표시 크기를 쓰고 방향은 그대로다(EXIF 방향은 무시, HEIF 규격).
        let container = crate::heif::read_container(path)?;
        let (w, h) = container.display_size();
        check_size(w, h)?;
        let exif = container.exif.as_deref().and_then(crate::exif::parse_bytes);
        return Ok((w, h, Orientation::NORMAL, exif));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let reader = std::io::BufReader::new(file);
    if is_jpeg(path) {
        let mut decoder = jpeg_decoder::Decoder::new(reader);
        decoder
            .read_info()
            .map_err(|e| format!("JPEG 머리글 오류: {e}"))?;
        let info = decoder.info().ok_or("JPEG 머리글이 없습니다.")?;
        let (w, h) = (u32::from(info.width), u32::from(info.height));
        check_size(w, h)?;
        let exif = decoder.exif_data().and_then(crate::exif::parse_bytes);
        let orientation = exif
            .as_ref()
            .and_then(|e| e.orientation)
            .map(|v| exif_to_orientation(u32::from(v)))
            .unwrap_or(Orientation::NORMAL);
        Ok((w, h, orientation, exif))
    } else {
        let mut decoder =
            tiff::decoder::Decoder::new(reader).map_err(|e| format!("TIFF 머리글 오류: {e}"))?;
        let (w, h) = decoder
            .dimensions()
            .map_err(|e| format!("TIFF 치수 오류: {e}"))?;
        check_size(w, h)?;
        let orientation = decoder
            .get_tag_u32(tiff::tags::Tag::Orientation)
            .ok()
            .map(exif_to_orientation)
            .unwrap_or(Orientation::NORMAL);
        Ok((w, h, orientation, crate::exif::parse_file(path)))
    }
}

/// EXIF 방향(1~8)을 LibRaw flip 방향으로 바꾼다. 거울 방향(2·4·5·7)은 무시한다.
fn exif_to_orientation(value: u32) -> Orientation {
    Orientation::from_libraw_flip(match value {
        3 => 3,
        6 => 6,
        8 => 5,
        _ => 0,
    })
}

/// sRGB 부호화 값(0~1)을 16비트 선형으로.
fn linear_u16(v: f32) -> u16 {
    let linear = if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    };
    (linear.clamp(0.0, 1.0) * 65535.0).round() as u16
}

/// 그림을 해독해 16비트 선형 RGB 프레임으로 만든다.
pub fn decode(path: &Path) -> Result<RawFrame, String> {
    let (width, height, orientation, _) = header(path)?;
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let reader = std::io::BufReader::new(file);
    // 먼저 부호화 값(16비트로 늘린 RGB)을 모으고, 끝에서 내장 ICC(없으면 sRGB) 곡선으로 선형화한다.
    let mut encoded: Vec<u16> = Vec::with_capacity(width as usize * height as usize * 3);
    let icc: Option<Vec<u8>>;
    let mut orientation = orientation;
    let (mut width, mut height) = (width, height);
    if crate::heif::is_heif(path) {
        let container = crate::heif::read_container(path)?;
        let decoded = crate::heif::decode_pixels(path)?;
        check_size(decoded.width, decoded.height)?;
        if !decoded.rotated {
            // 해독기가 회전을 적용하지 않았으면 표시 방향으로 돌린다(irot는 반시계).
            orientation = Orientation::from_libraw_flip(match container.rotation {
                90 => 5,
                180 => 3,
                270 => 6,
                _ => 0,
            });
        }
        (width, height) = (decoded.width, decoded.height);
        icc = container.icc;
        encoded = decoded.rgb;
    } else if is_jpeg(path) {
        let mut decoder = jpeg_decoder::Decoder::new(reader);
        let bytes = decoder
            .decode()
            .map_err(|e| format!("JPEG 해독 오류: {e}"))?;
        let info = decoder.info().ok_or("JPEG 머리글이 없습니다.")?;
        icc = decoder.icc_profile();
        match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => {
                encoded.extend(bytes.iter().map(|&b| u16::from(b) * 257))
            }
            jpeg_decoder::PixelFormat::L8 => {
                encoded.extend(bytes.iter().flat_map(|&b| [u16::from(b) * 257; 3]))
            }
            jpeg_decoder::PixelFormat::L16 => encoded.extend(
                bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .flat_map(|c| [u16::from_be_bytes(*c); 3]),
            ),
            jpeg_decoder::PixelFormat::CMYK32 => {
                return Err("CMYK JPEG는 지원하지 않습니다.".into());
            }
        }
    } else {
        use tiff::{ColorType, decoder::DecodingResult};
        let mut decoder =
            tiff::decoder::Decoder::new(reader).map_err(|e| format!("TIFF 머리글 오류: {e}"))?;
        let color = decoder
            .colortype()
            .map_err(|e| format!("TIFF 색 형식 오류: {e}"))?;
        icc = decoder.get_tag_u8_vec(tiff::tags::Tag::IccProfile).ok();
        let image = decoder
            .read_image()
            .map_err(|e| format!("TIFF 해독 오류: {e}"))?;
        let channels = match color {
            ColorType::RGB(8 | 16) => 3,
            ColorType::RGBA(8 | 16) => 4,
            ColorType::Gray(8 | 16) => 1,
            ColorType::GrayA(8 | 16) => 2,
            other => return Err(format!("지원하지 않는 TIFF 색 형식입니다: {other:?}")),
        };
        let mut push = |values: &mut dyn Iterator<Item = u16>| {
            let values: Vec<u16> = values.collect();
            for px in values.chunks_exact(channels) {
                if channels >= 3 {
                    encoded.extend_from_slice(&px[..3]);
                } else {
                    encoded.extend_from_slice(&[px[0]; 3]);
                }
            }
        };
        match image {
            DecodingResult::U8(v) => push(&mut v.iter().map(|&b| u16::from(b) * 257)),
            DecodingResult::U16(v) => push(&mut v.iter().copied()),
            _ => return Err("지원하지 않는 TIFF 표본 형식입니다.".into()),
        }
    }
    // sRGB와 다른 행렬/TRC 프로파일만 따로 다룬다. 화소는 선형 프로파일 RGB로 두고, 색 행렬이
    // 선형 sRGB로 옮긴다(넓은 색역을 여기서 자르지 않는다, G4b).
    let profile = icc
        .as_deref()
        .and_then(crate::icc::parse)
        .filter(|p| !p.is_srgb_like());
    let tables: Vec<Vec<u16>> = (0..3)
        .map(|c| {
            (0..=u16::MAX)
                .map(|v| {
                    let x = f32::from(v) / 65535.0;
                    match &profile {
                        Some(p) => (p.linear(c, x).clamp(0.0, 1.0) * 65535.0).round() as u16,
                        None => linear_u16(x),
                    }
                })
                .collect()
        })
        .collect();
    let data: Vec<u16> = encoded
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|px| {
            [
                tables[0][px[0] as usize],
                tables[1][px[1] as usize],
                tables[2][px[2] as usize],
            ]
        })
        .collect();
    let matrix = profile.as_ref().map(|p| p.to_srgb);
    if data.len() != width as usize * height as usize * 3 {
        return Err("그림 해독 결과 크기가 맞지 않습니다.".into());
    }
    let metadata = RawMetadata {
        make: String::new(),
        model: String::new(),
        sensor_width: width,
        sensor_height: height,
        orientation,
        active_area: ActiveArea {
            left: 0,
            top: 0,
            width,
            height,
        },
        cfa: CfaPattern::NoCfa,
        colors: 3,
        black_level: BlackLevel::uniform(0, [0; 4]),
        white_level: 65535,
        color: ColorCalibration {
            white_balance_applied: true,
            camera_multipliers: [1.0; 4],
            reference_multipliers: [1.0; 4],
            rgb_from_camera: match matrix {
                Some(m) => [
                    m[0], m[1], m[2], 0.0, m[3], m[4], m[5], 0.0, m[6], m[7], m[8], 0.0,
                ],
                None => [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            },
        },
        thumbnail: None,
    };
    RawFrame::new_interleaved(metadata, data, width * 3, 3).map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3×2 JPEG을 만든다(품질 100).
    fn jpeg(path: &Path, rgb: &[u8], w: u16, h: u16) {
        jpeg_encoder::Encoder::new_file(path, 100)
            .unwrap()
            .encode(rgb, w, h, jpeg_encoder::ColorType::Rgb)
            .unwrap();
    }

    /// 확장자로 그림 파일을 가리고, JPEG 머리글에서 치수를 읽는다.
    #[test]
    fn jpeg_metadata_and_decode_are_linear_srgb() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.JPG");
        let gray = [128u8; 16 * 8 * 3];
        jpeg(&path, &gray, 16, 8);
        assert!(is_raster(&path) && !is_raster(&dir.path().join("a.ARW")));
        let meta = metadata(&path).unwrap();
        assert_eq!((meta.width, meta.height), (16, 8));
        let frame = decode(&path).unwrap();
        assert_eq!(frame.channels(), 3);
        assert!(!frame.metadata.cfa.needs_demosaic());
        // sRGB 128 ≈ 선형 0.2158.
        let v = f32::from(frame.data()[0]) / 65535.0;
        assert!((v - 0.2158).abs() < 0.01, "{v}");
    }

    /// 16비트 RGB TIFF와 8비트 회색 TIFF를 읽는다.
    #[test]
    fn tiff_rgb16_and_gray8_decode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.tif");
        {
            let file = std::fs::File::create(&path).unwrap();
            let mut encoder = tiff::encoder::TiffEncoder::new(file).unwrap();
            encoder
                .write_image::<tiff::encoder::colortype::RGB16>(2, 2, &[65535u16; 12])
                .unwrap();
        }
        let frame = decode(&path).unwrap();
        assert_eq!(frame.data()[0], 65535);
        let gray = dir.path().join("g.tiff");
        {
            let file = std::fs::File::create(&gray).unwrap();
            let mut encoder = tiff::encoder::TiffEncoder::new(file).unwrap();
            encoder
                .write_image::<tiff::encoder::colortype::Gray8>(2, 1, &[0u8, 255])
                .unwrap();
        }
        let frame = decode(&gray).unwrap();
        assert_eq!(&frame.data()[..6], &[0, 0, 0, 65535, 65535, 65535]);
    }

    /// JPEG의 EXIF에서 제조사·모델·ISO·촬영 시각을 읽는다(G4).
    #[test]
    fn jpeg_exif_fills_capture_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("phone.jpg");
        let mut encoder = jpeg_encoder::Encoder::new_file(&path, 90).unwrap();
        encoder
            .add_exif_metadata(&crate::exif::tests::sample())
            .unwrap();
        encoder
            .encode(&[100u8; 8 * 8 * 3], 8, 8, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        let meta = metadata(&path).unwrap();
        assert_eq!((meta.make.as_str(), meta.model.as_str()), ("Sony", "A7M4"));
        let capture = meta.capture.unwrap();
        assert_eq!(capture.iso, Some(400.0));
        assert_eq!(capture.time.local.as_deref(), Some("2026-09-28T10:30:00"));
        // 방향 6(세로)도 같은 EXIF에서 읽는다.
        assert_eq!(
            decode(&path).unwrap().metadata.orientation,
            Orientation::from_libraw_flip(6)
        );
    }

    /// 내장 Adobe RGB 프로파일: 화소는 선형 프로파일 값, 색 행렬은 프로파일 → sRGB다(G4b).
    /// sRGB 프로파일이나 프로파일 없음은 기존 항등 경로다.
    #[test]
    fn embedded_icc_sets_color_matrix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("adobe.jpg");
        let icc = crate::icc::tests::profile(
            [
                [0.6097, 0.3111, 0.0195],
                [0.2053, 0.6257, 0.0609],
                [0.1492, 0.0632, 0.7446],
            ],
            2.2,
        );
        let mut encoder = jpeg_encoder::Encoder::new_file(&path, 100).unwrap();
        encoder.add_icc_profile(&icc).unwrap();
        encoder
            .encode(&[128u8; 8 * 8 * 3], 8, 8, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        let frame = decode(&path).unwrap();
        let m = frame.metadata.color.rgb_from_camera;
        assert!(m[1] < -0.1, "초록 열의 sRGB 빨강 성분이 음수: {m:?}");
        // 감마 2.2 곡선으로 선형화한다(sRGB 곡선이 아니라).
        let v = f32::from(frame.data()[0]) / 65535.0;
        assert!((v - (128.0f32 / 255.0).powf(2.2)).abs() < 0.01, "{v}");
        let plain = dir.path().join("plain.jpg");
        jpeg_encoder::Encoder::new_file(&plain, 100)
            .unwrap()
            .encode(&[128u8; 8 * 8 * 3], 8, 8, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        assert_eq!(
            decode(&plain).unwrap().metadata.color.rgb_from_camera[1],
            0.0
        );
    }

    /// RAW+JPEG 쌍의 JPEG는 가져오지 않고, 혼자 있는 JPEG·TIFF와 RAW는 가져온다.
    #[test]
    fn raw_jpeg_pairs_import_only_the_raw() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["pair.ARW", "pair.JPG", "solo.jpeg", "scan.tif", "note.txt"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let importable = |name: &str| importable(&dir.path().join(name));
        assert!(importable("pair.ARW"));
        assert!(!importable("pair.JPG"), "RAW 옆 JPEG는 건너뛴다");
        assert!(importable("solo.jpeg") && importable("scan.tif"));
        assert!(!importable("note.txt"));
    }

    /// EXIF 방향 6(시계 방향 90°)을 읽는다.
    #[test]
    fn exif_orientation_is_read() {
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
        exif.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        let value = crate::exif::parse_bytes(&exif)
            .unwrap()
            .orientation
            .unwrap();
        assert_eq!(
            exif_to_orientation(u32::from(value)),
            Orientation::from_libraw_flip(6)
        );
        assert!(crate::exif::parse_bytes(b"junk").is_none());
    }
}
