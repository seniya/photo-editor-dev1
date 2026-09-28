//! JPEG·TIFF의 EXIF(TIFF 구조) 해석(roadmap_132 G4). 촬영 정보와 방향만 읽는다.
//!
//! IFD0에서 제조사·모델·방향·ExifIFD 위치를, ExifIFD에서 셔터·조리개·ISO·촬영 시각·오프셋·
//! 초점거리·렌즈를 읽는다. 위치 읽기 함수로 추상화해 JPEG APP1(메모리)과 TIFF 파일(필요한
//! 조각만 파일에서 읽기)을 같은 코드로 다룬다. 이상한 값은 버리고 읽기를 멈추지 않는다.

/// 읽은 촬영 정보. 없는 값은 비워 둔다.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exif {
    pub make: String,
    pub model: String,
    /// EXIF 방향(1~8).
    pub orientation: Option<u16>,
    pub iso: Option<f32>,
    pub exposure_seconds: Option<f32>,
    pub aperture: Option<f32>,
    pub focal_length_mm: Option<f32>,
    pub lens: String,
    /// DateTimeOriginal 원문("YYYY:MM:DD HH:MM:SS").
    pub original: Option<String>,
    /// OffsetTimeOriginal 원문("+09:00").
    pub offset: Option<String>,
}

/// IFD 항목 수 상한(손상 파일 방어).
const MAX_ENTRIES: usize = 512;

/// 위치 읽기: `read(offset, len)`이 TIFF 머리 기준 위치의 바이트를 돌려준다.
pub fn parse(read: &dyn Fn(u64, usize) -> Option<Vec<u8>>) -> Option<Exif> {
    let head = read(0, 8)?;
    let little = match head.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_of = |b: &[u8]| -> u16 {
        let a = [b[0], b[1]];
        if little {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        }
    };
    let u32_of = |b: &[u8]| -> u32 {
        let a = [b[0], b[1], b[2], b[3]];
        if little {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        }
    };
    if u16_of(&head[2..4]) != 42 {
        return None;
    }
    // IFD 하나를 (태그, 형식, 개수, 값 또는 위치 4바이트) 목록으로 읽는다.
    let entries = |offset: u64| -> Vec<(u16, u16, u32, [u8; 4])> {
        let Some(count) = read(offset, 2).map(|b| u16_of(&b) as usize) else {
            return Vec::new();
        };
        let count = count.min(MAX_ENTRIES);
        let Some(table) = read(offset + 2, count * 12) else {
            return Vec::new();
        };
        table
            .as_chunks::<12>()
            .0
            .iter()
            .map(|e| {
                (
                    u16_of(&e[0..2]),
                    u16_of(&e[2..4]),
                    u32_of(&e[4..8]),
                    [e[8], e[9], e[10], e[11]],
                )
            })
            .collect()
    };
    // 값 크기(형식별 바이트 × 개수)가 4바이트 이하면 항목 안에, 넘으면 위치에 있다.
    let value = |kind: u16, count: u32, raw: [u8; 4]| -> Option<Vec<u8>> {
        let size = match kind {
            1 | 2 | 7 => 1,
            3 => 2,
            4 | 9 => 4,
            5 | 10 => 8,
            _ => return None,
        } * count as usize;
        if size > 4096 {
            return None;
        }
        if size <= 4 {
            Some(raw[..size].to_vec())
        } else {
            read(u64::from(u32_of(&raw)), size)
        }
    };
    let ascii = |kind: u16, count: u32, raw: [u8; 4]| -> Option<String> {
        let bytes = value(kind, count, raw)?;
        let text: String = String::from_utf8_lossy(&bytes)
            .trim_end_matches('\0')
            .trim()
            .to_owned();
        (!text.is_empty()).then_some(text)
    };
    let number = |kind: u16, count: u32, raw: [u8; 4]| -> Option<f32> {
        let bytes = value(kind, count.min(1), raw)?;
        match kind {
            3 => Some(f32::from(u16_of(&bytes))),
            4 => Some(u32_of(&bytes) as f32),
            5 => {
                let (n, d) = (u32_of(&bytes[0..4]), u32_of(&bytes[4..8]));
                (d != 0).then(|| n as f32 / d as f32)
            }
            10 => {
                let (n, d) = (u32_of(&bytes[0..4]) as i32, u32_of(&bytes[4..8]) as i32);
                (d != 0).then(|| n as f32 / d as f32)
            }
            _ => None,
        }
    };
    let mut exif = Exif::default();
    let mut sub = None;
    for (tag, kind, count, raw) in entries(u64::from(u32_of(&head[4..8]))) {
        match tag {
            0x010F => exif.make = ascii(kind, count, raw).unwrap_or_default(),
            0x0110 => exif.model = ascii(kind, count, raw).unwrap_or_default(),
            0x0112 => exif.orientation = number(kind, count, raw).map(|v| v as u16),
            0x8769 => sub = number(kind, count, raw).map(|v| v as u64),
            0x0132 if exif.original.is_none() => exif.original = ascii(kind, count, raw),
            _ => {}
        }
    }
    if let Some(sub) = sub {
        for (tag, kind, count, raw) in entries(sub) {
            match tag {
                0x829A => exif.exposure_seconds = number(kind, count, raw),
                0x829D => exif.aperture = number(kind, count, raw),
                0x8827 => exif.iso = number(kind, count, raw),
                0x9003 => exif.original = ascii(kind, count, raw).or(exif.original.take()),
                0x9011 => exif.offset = ascii(kind, count, raw),
                0x920A => exif.focal_length_mm = number(kind, count, raw),
                0xA434 => exif.lens = ascii(kind, count, raw).unwrap_or_default(),
                _ => {}
            }
        }
    }
    Some(exif)
}

/// 메모리의 EXIF(JPEG APP1, 앞의 `Exif\0\0`는 있어도 된다).
pub fn parse_bytes(bytes: &[u8]) -> Option<Exif> {
    let tiff = bytes.strip_prefix(b"Exif\0\0").unwrap_or(bytes);
    parse(&|offset, len| {
        let start = usize::try_from(offset).ok()?;
        tiff.get(start..start.checked_add(len)?).map(<[u8]>::to_vec)
    })
}

/// TIFF 파일에서 필요한 조각만 읽는다.
pub fn parse_file(path: &std::path::Path) -> Option<Exif> {
    use std::io::{Read, Seek, SeekFrom};
    let file = std::cell::RefCell::new(std::fs::File::open(path).ok()?);
    parse(&|offset, len| {
        let mut file = file.borrow_mut();
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut buffer = vec![0; len];
        file.read_exact(&mut buffer).ok()?;
        Some(buffer)
    })
}

impl Exif {
    /// 카탈로그 촬영 정보로 바꾼다.
    pub fn capture(&self) -> photo_core::capture::CaptureMetadata {
        photo_core::capture::CaptureMetadata::from_reported(
            [
                self.iso.unwrap_or(0.0),
                self.exposure_seconds.unwrap_or(0.0),
                self.aperture.unwrap_or(0.0),
                self.focal_length_mm.unwrap_or(0.0),
            ],
            &self.lens,
            photo_core::capture::CaptureTime::from_exif(
                self.original.as_deref(),
                self.offset.as_deref(),
                0,
            ),
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 작은 리틀엔디언 EXIF를 만든다: IFD0(제조사·모델·방향·ExifIFD) + ExifIFD(셔터·조리개·ISO·시각·렌즈).
    pub(crate) fn sample() -> Vec<u8> {
        let mut b = b"II\x2a\0\x08\0\0\0".to_vec();
        let entry = |b: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
            b.extend_from_slice(&tag.to_le_bytes());
            b.extend_from_slice(&kind.to_le_bytes());
            b.extend_from_slice(&count.to_le_bytes());
            b.extend_from_slice(&value.to_le_bytes());
        };
        // IFD0 at 8: 4 entries → 2 + 48 + 4 = 54 bytes → data from 62.
        b.extend_from_slice(&4u16.to_le_bytes());
        entry(&mut b, 0x010F, 2, 5, 200);
        entry(&mut b, 0x0110, 2, 5, 210);
        entry(&mut b, 0x0112, 3, 1, 6);
        entry(&mut b, 0x8769, 4, 1, 100);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(100, 0);
        // ExifIFD at 100: 6 entries.
        b.extend_from_slice(&6u16.to_le_bytes());
        entry(&mut b, 0x829A, 5, 1, 220);
        entry(&mut b, 0x829D, 5, 1, 228);
        entry(&mut b, 0x8827, 3, 1, 400);
        entry(&mut b, 0x9003, 2, 20, 250);
        entry(&mut b, 0x920A, 5, 1, 236);
        entry(&mut b, 0xA434, 2, 3, u32::from_le_bytes(*b"50\0\0"));
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(200, 0);
        b.extend_from_slice(b"Sony\0");
        b.resize(210, 0);
        b.extend_from_slice(b"A7M4\0");
        b.resize(220, 0);
        for (n, d) in [(1u32, 250u32), (28, 10), (35, 1)] {
            b.extend_from_slice(&n.to_le_bytes());
            b.extend_from_slice(&d.to_le_bytes());
        }
        b.resize(250, 0);
        b.extend_from_slice(b"2026:09:28 10:30:00\0");
        b
    }

    /// 촬영 정보와 방향을 읽고, 손상된 머리는 거부한다.
    #[test]
    fn parses_capture_fields() {
        let exif = parse_bytes(&sample()).unwrap();
        assert_eq!(exif.make, "Sony");
        assert_eq!(exif.model, "A7M4");
        assert_eq!(exif.orientation, Some(6));
        assert_eq!(exif.iso, Some(400.0));
        assert!((exif.exposure_seconds.unwrap() - 0.004).abs() < 1e-6);
        assert!((exif.aperture.unwrap() - 2.8).abs() < 1e-6);
        assert_eq!(exif.focal_length_mm, Some(35.0));
        assert_eq!(exif.lens, "50");
        assert_eq!(exif.original.as_deref(), Some("2026:09:28 10:30:00"));
        let capture = exif.capture();
        assert_eq!(capture.iso, Some(400.0));
        assert_eq!(capture.time.local.as_deref(), Some("2026-09-28T10:30:00"));
        assert!(parse_bytes(b"junk").is_none());
        let mut broken = sample();
        broken.truncate(60);
        assert!(
            parse_bytes(&broken).is_some_and(|e| e.iso.is_none()),
            "잘린 뒤쪽은 비운다"
        );
    }
}
