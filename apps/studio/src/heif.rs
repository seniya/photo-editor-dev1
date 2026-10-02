//! HEIC·HEIF 가져오기(roadmap_132 G7).
//!
//! 컨테이너(ISO BMFF `meta` 상자)는 여기서 직접 읽는다: 주 그림의 크기(`ispe`), 회전(`irot`),
//! 색 프로파일(`colr`), EXIF 항목. 압축 해제(HEVC)만 OS에 맡긴다.
//! - Windows: WIC(HEIF 이미지 확장 + HEVC 비디오 확장이 설치된 경우) — [`wic`]
//! - 그 밖: 시스템 libheif를 실행 중에 불러온다(링크하지 않는다) — [`libheif`]
//!
//! 앱이 HEVC 코덱이나 libheif를 함께 배포하지 않으므로 특허·LGPL 배포 조건이 생기지 않는다
//! (ADR-0152). 코덱이 없으면 설치 안내와 함께 실패한다.

/// 확장자(소문자).
pub const EXTENSIONS: [&str; 3] = ["heic", "heif", "hif"];

/// 컨테이너에서 읽은 주 그림 정보.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Container {
    /// 저장된(회전 전) 너비.
    pub width: u32,
    /// 저장된(회전 전) 높이.
    pub height: u32,
    /// 반시계 회전(0·90·180·270도). 표시할 때 적용해야 하는 변환이다.
    pub rotation: u16,
    /// ICC 프로파일(`colr` prof/rICC). nclx Display P3는 생성한 ICC로 바꿔 둔다.
    pub icc: Option<Vec<u8>>,
    /// EXIF(TIFF 머리글부터).
    pub exif: Option<Vec<u8>>,
}

impl Container {
    /// 표시 방향 크기(90·270도면 가로세로를 바꾼다).
    pub fn display_size(&self) -> (u32, u32) {
        if self.rotation % 180 == 90 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// 해독한 그림: 회전을 적용한 부호화 RGB(16비트로 늘린 값).
pub struct Decoded {
    /// 너비.
    pub width: u32,
    /// 높이.
    pub height: u32,
    /// 행 우선 RGB.
    pub rgb: Vec<u16>,
    /// 해독기가 회전을 이미 적용했는지.
    pub rotated: bool,
}

/// HEIF 확장자인지.
pub fn is_heif(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// 큰 끝(big-endian) 읽기 도우미.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// 새 읽기.
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }
    /// `n`바이트.
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let out = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(out)
    }
    /// `n`바이트 부호 없는 정수(0~8).
    fn uint(&mut self, n: usize) -> Option<u64> {
        Some(
            self.bytes(n)?
                .iter()
                .fold(0u64, |acc, &b| (acc << 8) | u64::from(b)),
        )
    }
    /// u8.
    fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }
    /// u16.
    fn u16(&mut self) -> Option<u16> {
        Some(self.uint(2)? as u16)
    }
    /// u32.
    fn u32(&mut self) -> Option<u32> {
        Some(self.uint(4)? as u32)
    }
    /// 판 상자 머리(버전, 플래그).
    fn full(&mut self) -> Option<(u8, u32)> {
        let v = self.u32()?;
        Some(((v >> 24) as u8, v & 0x00ff_ffff))
    }
}

/// 상자 목록: (종류, 본문 시작, 본문 끝). 본문은 `data` 기준 위치다.
fn boxes(data: &[u8], start: usize, end: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut out = Vec::new();
    let mut at = start;
    while at + 8 <= end {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as u64;
        let kind: [u8; 4] = data[at + 4..at + 8].try_into().unwrap();
        let (header, size) = match size {
            1 if at + 16 <= end => (
                16,
                u64::from_be_bytes(data[at + 8..at + 16].try_into().unwrap()),
            ),
            0 => (8, (end - at) as u64),
            n => (8, n),
        };
        let Some(stop) = usize::try_from(size).ok().and_then(|s| at.checked_add(s)) else {
            break;
        };
        if size < header as u64 || stop > end {
            break;
        }
        out.push((kind, at + header, stop));
        at = stop;
    }
    out
}

/// 한 항목의 위치(구성 방식, 조각들).
struct Location {
    /// 0: 파일 위치, 1: `idat` 안 위치.
    method: u8,
    /// (위치, 길이) 조각.
    extents: Vec<(u64, u64)>,
}

/// 파일 앞부분(상자 `meta`가 들어 있는)을 해석한다.
pub fn parse(data: &[u8]) -> Result<Container, String> {
    let bad = || "HEIF 구조를 읽을 수 없습니다.".to_string();
    let top = boxes(data, 0, data.len());
    if !top.iter().any(|(k, ..)| k == b"ftyp") {
        return Err("HEIF 파일이 아닙니다.".into());
    }
    let &(_, meta_start, meta_end) = top.iter().find(|(k, ..)| k == b"meta").ok_or_else(bad)?;
    // meta는 판 상자: 4바이트 버전·플래그 뒤에 자식 상자가 온다.
    let children = boxes(data, meta_start + 4, meta_end);
    let find = |kind: &[u8; 4]| children.iter().find(|(k, ..)| k == kind).copied();
    // 주 항목 번호.
    let (_, s, e) = find(b"pitm").ok_or_else(bad)?;
    let mut r = Reader::new(&data[s..e]);
    let (version, _) = r.full().ok_or_else(bad)?;
    let primary = if version == 0 {
        u32::from(r.u16().ok_or_else(bad)?)
    } else {
        r.u32().ok_or_else(bad)?
    };
    // 항목 종류(EXIF 찾기).
    let mut exif_ids = Vec::new();
    if let Some((_, s, e)) = find(b"iinf") {
        let mut r = Reader::new(&data[s..e]);
        let (version, _) = r.full().ok_or_else(bad)?;
        let _count = if version == 0 {
            u32::from(r.u16().ok_or_else(bad)?)
        } else {
            r.u32().ok_or_else(bad)?
        };
        for (kind, s2, e2) in boxes(data, s + r.at, e) {
            if &kind != b"infe" {
                continue;
            }
            let mut r = Reader::new(&data[s2..e2]);
            let Some((version, _)) = r.full() else {
                continue;
            };
            if version < 2 {
                continue;
            }
            let id = if version == 2 {
                r.u16().map(u32::from)
            } else {
                r.u32()
            };
            let (Some(id), Some(_), Some(item_type)) = (id, r.u16(), r.bytes(4)) else {
                continue;
            };
            if item_type == b"Exif" {
                exif_ids.push(id);
            }
        }
    }
    // 항목 위치.
    let mut locations: std::collections::HashMap<u32, Location> = Default::default();
    if let Some((_, s, e)) = find(b"iloc") {
        let mut r = Reader::new(&data[s..e]);
        let (version, _) = r.full().ok_or_else(bad)?;
        let a = r.u8().ok_or_else(bad)?;
        let b = r.u8().ok_or_else(bad)?;
        let (offset_size, length_size) = ((a >> 4) as usize, (a & 15) as usize);
        let (base_size, index_size) = ((b >> 4) as usize, (b & 15) as usize);
        let count = if version < 2 {
            u32::from(r.u16().ok_or_else(bad)?)
        } else {
            r.u32().ok_or_else(bad)?
        };
        for _ in 0..count {
            let id = if version < 2 {
                u32::from(r.u16().ok_or_else(bad)?)
            } else {
                r.u32().ok_or_else(bad)?
            };
            let method = if version == 1 || version == 2 {
                (r.u16().ok_or_else(bad)? & 15) as u8
            } else {
                0
            };
            let _data_reference = r.u16().ok_or_else(bad)?;
            let base = r.uint(base_size).ok_or_else(bad)?;
            let extent_count = r.u16().ok_or_else(bad)?;
            let mut extents = Vec::new();
            for _ in 0..extent_count {
                if (version == 1 || version == 2) && index_size > 0 {
                    r.uint(index_size).ok_or_else(bad)?;
                }
                let offset = r.uint(offset_size).ok_or_else(bad)?;
                let length = r.uint(length_size).ok_or_else(bad)?;
                extents.push((base + offset, length));
            }
            locations.insert(id, Location { method, extents });
        }
    }
    // 격자(grid) 주 그림의 타일 번호(`iref`의 `dimg`). 색 정보가 타일에만 있는 파일(iPhone)이 있다.
    let mut tiles = Vec::new();
    if let Some((_, s, e)) = find(b"iref") {
        let mut r = Reader::new(&data[s..e]);
        let (version, _) = r.full().ok_or_else(bad)?;
        for (kind, s2, e2) in boxes(data, s + r.at, e) {
            let mut r = Reader::new(&data[s2..e2]);
            let id = |r: &mut Reader| {
                if version == 0 {
                    r.u16().map(u32::from)
                } else {
                    r.u32()
                }
            };
            if &kind != b"dimg" || id(&mut r) != Some(primary) {
                continue;
            }
            for _ in 0..r.u16().unwrap_or(0) {
                tiles.extend(id(&mut r));
            }
        }
    }
    // 항목 속성.
    let mut container = Container::default();
    let mut tile_icc = None;
    if let Some((_, s, e)) = find(b"iprp") {
        let inner = boxes(data, s, e);
        let properties: Vec<([u8; 4], usize, usize)> = inner
            .iter()
            .find(|(k, ..)| k == b"ipco")
            .map(|&(_, s, e)| boxes(data, s, e))
            .unwrap_or_default();
        for &(kind, s, e) in inner.iter().filter(|(k, ..)| k == b"ipma") {
            let _ = kind;
            let mut r = Reader::new(&data[s..e]);
            let (version, flags) = r.full().ok_or_else(bad)?;
            let count = r.u32().ok_or_else(bad)?;
            for _ in 0..count {
                let id = if version < 1 {
                    u32::from(r.u16().ok_or_else(bad)?)
                } else {
                    r.u32().ok_or_else(bad)?
                };
                let n = r.u8().ok_or_else(bad)?;
                for _ in 0..n {
                    let index = if flags & 1 == 1 {
                        usize::from(r.u16().ok_or_else(bad)? & 0x7fff)
                    } else {
                        usize::from(r.u8().ok_or_else(bad)? & 0x7f)
                    };
                    let Some(&(kind, ps, pe)) =
                        index.checked_sub(1).and_then(|i| properties.get(i))
                    else {
                        continue;
                    };
                    if id == primary {
                        apply_property(&mut container, &kind, &data[ps..pe]);
                    } else if tile_icc.is_none() && tiles.first() == Some(&id) && &kind == b"colr" {
                        let mut tile = Container::default();
                        apply_property(&mut tile, &kind, &data[ps..pe]);
                        tile_icc = tile.icc;
                    }
                }
            }
        }
    }
    if container.width == 0 || container.height == 0 {
        return Err("HEIF 주 그림의 크기(ispe)가 없습니다.".into());
    }
    if container.icc.is_none() {
        container.icc = tile_icc;
    }
    let idat = find(b"idat");
    for id in exif_ids {
        let Some(location) = locations.get(&id) else {
            continue;
        };
        let mut bytes = Vec::new();
        for &(offset, length) in &location.extents {
            let base = match (location.method, idat) {
                (0, _) => 0,
                (1, Some((_, s, _))) => s as u64,
                _ => continue,
            };
            let start = usize::try_from(base + offset).map_err(|_| bad())?;
            let end = start
                .checked_add(usize::try_from(length).map_err(|_| bad())?)
                .ok_or_else(bad)?;
            bytes.extend_from_slice(data.get(start..end).ok_or_else(bad)?);
        }
        // 앞 4바이트는 TIFF 머리글까지의 거리다.
        if bytes.len() > 4 {
            let skip = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
            if let Some(tiff) = bytes.get(4 + skip..) {
                container.exif = Some(tiff.to_vec());
            }
        }
        break;
    }
    Ok(container)
}

/// 주 그림 속성 하나를 반영한다.
fn apply_property(container: &mut Container, kind: &[u8; 4], body: &[u8]) {
    let mut r = Reader::new(body);
    match kind {
        b"ispe" => {
            if let (Some(_), Some(w), Some(h)) = (r.full(), r.u32(), r.u32()) {
                container.width = w;
                container.height = h;
            }
        }
        b"irot" => {
            if let Some(v) = r.u8() {
                container.rotation = u16::from(v & 3) * 90;
            }
        }
        b"colr" => match r.bytes(4) {
            Some(b"prof" | b"rICC") => {
                container.icc = Some(body[4..].to_vec());
            }
            // 원색 12(Display P3)만 따로 다룬다. 1·2(sRGB·미지정)는 sRGB로 둔다.
            Some(b"nclx") if container.icc.is_none() && r.u16() == Some(12) => {
                container.icc =
                    Some(photo_core::output_space::OutputSpace::DisplayP3.icc_profile());
            }
            _ => {}
        },
        _ => {}
    }
}

/// 컨테이너만 읽는다(메타가 파일 앞부분에 있지 않으면 전체를 읽는다).
pub fn read_container(path: &std::path::Path) -> Result<Container, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut head = Vec::new();
    (&mut file)
        .take(4 * 1024 * 1024)
        .read_to_end(&mut head)
        .map_err(|e| e.to_string())?;
    match parse(&head) {
        Ok(c) => Ok(c),
        Err(_) => {
            let all = std::fs::read(path).map_err(|e| e.to_string())?;
            parse(&all)
        }
    }
}

/// 화소를 해독한다(플랫폼 해독기).
pub fn decode_pixels(path: &std::path::Path) -> Result<Decoded, String> {
    #[cfg(windows)]
    {
        // WIC가 irot를 적용했는지는 크기로 판정한다. 180도와 정사각형은 크기로 알 수 없어
        // 적용했다고 본다(HEIF 규격상 변환 속성은 해독기가 적용해야 한다).
        let mut decoded = wic::decode(path)?;
        let container = read_container(path)?;
        decoded.rotated = !(container.rotation % 180 == 90
            && container.width != container.height
            && (decoded.width, decoded.height) == (container.width, container.height));
        Ok(decoded)
    }
    #[cfg(not(windows))]
    {
        libheif::decode(path)
    }
}

#[cfg(windows)]
#[path = "heif_wic.rs"]
mod wic;

#[cfg(not(windows))]
#[path = "heif_libheif.rs"]
mod libheif;

#[cfg(test)]
mod tests {
    use super::*;

    /// 상자 하나를 만든다.
    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    /// 판 상자.
    fn full(kind: &[u8; 4], version: u8, body: &[u8]) -> Vec<u8> {
        let mut b = vec![version, 0, 0, 0];
        b.extend_from_slice(body);
        bx(kind, &b)
    }

    /// 크기·회전·nclx P3·EXIF(파일 위치) 항목을 가진 최소 HEIF.
    fn sample() -> Vec<u8> {
        let mut exif = vec![0, 0, 0, 6];
        exif.extend_from_slice(b"Exif\0\0II*\0");
        let infe_hvc = full(b"infe", 2, &[0, 1, 0, 0, b'h', b'v', b'c', b'1', 0]);
        let infe_exif = full(b"infe", 2, &[0, 2, 0, 0, b'E', b'x', b'i', b'f', 0]);
        let mut iinf_body = vec![0, 2];
        iinf_body.extend(infe_hvc);
        iinf_body.extend(infe_exif);
        let iinf = full(b"iinf", 0, &iinf_body);
        let pitm = full(b"pitm", 0, &[0, 1]);
        let mut ispe_body = 4000u32.to_be_bytes().to_vec();
        ispe_body.extend(3000u32.to_be_bytes());
        let ipco = bx(
            b"ipco",
            &[
                full(b"ispe", 0, &ispe_body),
                bx(b"irot", &[3]),
                bx(b"colr", &[b'n', b'c', b'l', b'x', 0, 12, 0, 13, 0, 1, 0x80]),
            ]
            .concat(),
        );
        let ipma = full(b"ipma", 0, &[0, 0, 0, 1, 0, 1, 3, 0x81, 2, 3]);
        let iprp = bx(b"iprp", &[ipco, ipma].concat());
        // iloc: v0, 오프셋·길이 4바이트, 기준 0. 위치는 나중에 채운다.
        let iloc_len = 8 + 4 + 2 + 2 + 2 + 2 + 2 + 4 + 4;
        let ftyp = bx(b"ftyp", b"heic\0\0\0\0mif1heic");
        let meta_body_len = 4 + pitm.len() + iinf.len() + iprp.len() + iloc_len;
        let exif_at = ftyp.len() + 8 + meta_body_len + 8;
        let mut iloc_body = vec![0x44, 0x00, 0, 1, 0, 2, 0, 0, 0, 1];
        iloc_body.extend((exif_at as u32).to_be_bytes());
        iloc_body.extend((exif.len() as u32).to_be_bytes());
        let iloc = full(b"iloc", 0, &iloc_body);
        assert_eq!(iloc.len(), iloc_len);
        let meta = full(b"meta", 0, &[pitm, iinf, iprp, iloc].concat());
        [ftyp, meta, bx(b"mdat", &exif)].concat()
    }

    /// 크기·회전·nclx P3·EXIF 위치를 읽는다.
    #[test]
    fn parses_size_rotation_colour_and_exif() {
        let c = parse(&sample()).unwrap();
        assert_eq!((c.width, c.height, c.rotation), (4000, 3000, 270));
        assert_eq!(c.display_size(), (3000, 4000));
        assert_eq!(
            c.icc,
            Some(photo_core::output_space::OutputSpace::DisplayP3.icc_profile())
        );
        assert_eq!(c.exif.as_deref(), Some(&b"II*\0"[..]));
        assert!(parse(b"not a heif file at all").is_err());
        let mut cut = sample();
        cut.truncate(40);
        assert!(parse(&cut).is_err());
    }

    /// 실제 HEIC(환경 변수 `PHOTO_HEIC_SAMPLE`, 쉼표로 여러 개)를 해독한다. 샘플은 저장소에 넣지 않는다.
    #[test]
    #[ignore = "PHOTO_HEIC_SAMPLE과 시스템 HEIF 해독기가 필요하다"]
    fn decodes_real_samples() {
        let list = std::env::var("PHOTO_HEIC_SAMPLE").expect("PHOTO_HEIC_SAMPLE");
        for path in list.split(',') {
            let path = std::path::Path::new(path);
            let container = read_container(path).unwrap();
            let decoded = decode_pixels(path).unwrap();
            let expected = if decoded.rotated {
                container.display_size()
            } else {
                (container.width, container.height)
            };
            assert_eq!((decoded.width, decoded.height), expected, "{path:?}");
            assert_eq!(
                decoded.rgb.len(),
                (decoded.width * decoded.height * 3) as usize
            );
            let mean =
                decoded.rgb.iter().map(|&v| f64::from(v)).sum::<f64>() / decoded.rgb.len() as f64;
            assert!(mean > 1000.0 && mean < 64000.0, "{path:?} 평균 {mean}");
            // 앱 경로: 등록 메타데이터와 현상 프레임.
            assert!(crate::raster::is_raster(path) && crate::raster::importable(path));
            let meta = crate::raster::metadata(path).unwrap();
            let frame = crate::raster::decode(path).unwrap();
            assert_eq!(
                (meta.width, meta.height),
                (frame.metadata.sensor_width, frame.metadata.sensor_height)
            );
            if let Some(exif) = &container.exif {
                assert!(crate::exif::parse_bytes(exif).is_some(), "EXIF 해석");
            }
            eprintln!(
                "{path:?}: {}×{} 회전 {} ICC {} EXIF {} → {}×{}",
                container.width,
                container.height,
                container.rotation,
                container.icc.is_some(),
                container.exif.is_some(),
                decoded.width,
                decoded.height
            );
        }
    }
}
