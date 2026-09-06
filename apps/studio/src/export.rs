//! 출력 스냅숏과 기존 파일을 덮지 않는 JPEG/PNG 저장.
use crate::library::Pixels;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub format: Format,
    pub quality: u8,
    pub long_edge: u32,
    pub suffix: String,
}

impl Default for Options {
    /// 기존 파일과 충돌을 줄이는 접미사와 sRGB JPEG 기본값.
    fn default() -> Self {
        Self {
            format: Format::Jpeg,
            quality: 90,
            long_edge: 0,
            suffix: "_edited".into(),
        }
    }
}

#[derive(Clone)]
pub struct Item {
    pub photo: photo_catalog::Photo,
    pub destination: PathBuf,
    pub options: Options,
}

/// 사진 순서와 식별을 고정하고 경로 구분자를 포함한 접미사를 거부한다.
pub fn items(
    photos: Vec<photo_catalog::Photo>,
    directory: &Path,
    options: &Options,
) -> Result<Vec<Item>, String> {
    if photos.is_empty() || photos.len() > 100 {
        return Err("1~100사진을 선택하세요.".into());
    }
    if !directory.is_dir()
        || options
            .suffix
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        || options.suffix.len() > 80
    {
        return Err("출력 폴더 또는 파일명 접미사를 확인하세요.".into());
    }
    if !(1..=100).contains(&options.quality) {
        return Err("JPEG 품질은 1~100입니다.".into());
    }
    photos
        .into_iter()
        .map(|photo| {
            let stem = photo
                .path
                .file_stem()
                .ok_or("원본 파일명이 없습니다.")?
                .to_string_lossy();
            let extension = match options.format {
                Format::Jpeg => "jpg",
                Format::Png => "png",
            };
            let destination = directory.join(format!("{stem}{}.{extension}", options.suffix));
            Ok(Item {
                photo,
                destination,
                options: options.clone(),
            })
        })
        .collect()
}

/// 긴 변을 제한하며 확대하지 않는다. 출력은 최근접 sRGB 표본이다.
fn resize(pixels: Pixels, edge: u32) -> Pixels {
    let longest = pixels.width.max(pixels.height);
    if edge == 0 || longest <= edge {
        return pixels;
    }
    let w =
        ((pixels.width as u64 * edge as u64 + longest as u64 / 2) / longest as u64).max(1) as u32;
    let h =
        ((pixels.height as u64 * edge as u64 + longest as u64 / 2) / longest as u64).max(1) as u32;
    let mut rgba = vec![0; w as usize * h as usize * 4];
    for y in 0..h {
        for x in 0..w {
            let sx = x as u64 * pixels.width as u64 / w as u64;
            let sy = y as u64 * pixels.height as u64 / h as u64;
            let from = (sy * pixels.width as u64 + sx) as usize * 4;
            let to = (y as usize * w as usize + x as usize) * 4;
            rgba[to..to + 4].copy_from_slice(&pixels.rgba[from..from + 4]);
        }
    }
    Pixels {
        width: w,
        height: h,
        rgba,
    }
}

/// EXIF TIFF: IFD0의 ExifIFD 포인터와 ColorSpace=sRGB만 포함한다. GPS/원본 메타는 없다.
fn srgb_exif() -> Vec<u8> {
    let mut bytes = b"II\x2a\0\x08\0\0\0".to_vec();
    bytes.extend_from_slice(&[1, 0, 0x69, 0x87, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend_from_slice(&[1, 0, 1, 0xa0, 3, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    bytes
}

/// 완성한 임시 파일만 공개하며 목적지 존재·취소·오류에서 기존 파일을 보존한다.
pub fn write(
    destination: &Path,
    pixels: Pixels,
    options: &Options,
    cancel: &AtomicBool,
) -> Result<(u32, u32), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("출력 취소됨".into());
    }
    if destination.exists() {
        return Err("같은 이름의 출력 파일이 이미 있습니다.".into());
    }
    if pixels.width == 0
        || pixels.height == 0
        || pixels.rgba.len() as u64 != pixels.width as u64 * pixels.height as u64 * 4
    {
        return Err("출력 픽셀 배열 오류".into());
    }
    let pixels = resize(pixels, options.long_edge);
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    encode(temp.as_file_mut(), &pixels, options)?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("출력 취소됨".into());
    }
    temp.persist_noclobber(destination)
        .map_err(|e| e.error.to_string())?;
    Ok((pixels.width, pixels.height))
}

/// 인코딩과 flush 오류를 호출자에게 전달해 불완전한 파일의 공개를 막는다.
fn encode(destination: impl Write, pixels: &Pixels, options: &Options) -> Result<(), String> {
    let mut writer = std::io::BufWriter::new(destination);
    match options.format {
        Format::Png => {
            let mut encoder = png::Encoder::new(&mut writer, pixels.width, pixels.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            let mut png = encoder.write_header().map_err(|e| e.to_string())?;
            png.write_image_data(&pixels.rgba)
                .map_err(|e| e.to_string())?;
            png.finish().map_err(|e| e.to_string())?;
        }
        Format::Jpeg => {
            let w = u16::try_from(pixels.width).map_err(|_| "JPEG 폭이 65535를 넘습니다.")?;
            let h = u16::try_from(pixels.height).map_err(|_| "JPEG 높이가 65535를 넘습니다.")?;
            if !(1..=100).contains(&options.quality) {
                return Err("JPEG 품질 범위 오류".into());
            }
            let mut encoder = jpeg_encoder::Encoder::new(&mut writer, options.quality);
            encoder
                .add_exif_metadata(&srgb_exif())
                .map_err(|e| e.to_string())?;
            encoder
                .encode(&pixels.rgba, w, h, jpeg_encoder::ColorType::Rgba)
                .map_err(|e| e.to_string())?;
        }
    }
    writer.flush().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 비정수 배율의 축소는 가까운 크기로 반올림해 1픽셀의 체계적 손실을 피한다.
    #[test]
    fn resize_rounds_fractional_dimensions() {
        let resized = resize(
            Pixels {
                width: 33,
                height: 16,
                rgba: vec![0; 33 * 16 * 4],
            },
            16,
        );
        assert_eq!((resized.width, resized.height), (16, 8));
    }

    /// JPEG를 독립 디코더로 열고 크기·색·sRGB 식별과 덮어쓰기/취소 보존을 확인한다.
    #[test]
    fn jpeg_png_dimensions_color_and_atomic_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("사진.jpg");
        let pixels = || Pixels {
            width: 32,
            height: 16,
            rgba: [120, 80, 40, 255].repeat(512),
        };
        let options = Options {
            long_edge: 16,
            ..Default::default()
        };
        assert_eq!(
            write(&path, pixels(), &options, &AtomicBool::new(false)).unwrap(),
            (16, 8)
        );
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.windows(4).any(|w| w == b"Exif"));
        let mut decoder = jpeg_decoder::Decoder::new(bytes.as_slice());
        let rgb = decoder.decode().unwrap();
        let info = decoder.info().unwrap();
        assert_eq!((info.width, info.height), (16, 8));
        assert!(
            rgb[..3]
                .iter()
                .zip([120_u8, 80, 40])
                .all(|(a, b)| a.abs_diff(b) < 4)
        );
        assert!(write(&path, pixels(), &options, &AtomicBool::new(false)).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let canceled = dir.path().join("취소.jpg");
        assert!(write(&canceled, pixels(), &options, &AtomicBool::new(true)).is_err());
        assert!(!canceled.exists());
        let png = dir.path().join("사진.png");
        write(
            &png,
            pixels(),
            &Options {
                format: Format::Png,
                ..options
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(png).unwrap()));
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (16, 8));
        assert!(reader.info().srgb.is_some());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    /// 공간 부족과 같은 쓰기 오류가 인코더/버퍼에서 숨겨지지 않는지 확인한다.
    #[test]
    fn encoding_write_failure_and_temp_cleanup() {
        struct FailedDisk;
        impl Write for FailedDisk {
            /// 운영체제 저장 공간 부족 오류를 재현하는 출력 장치다.
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::StorageFull,
                    "disk full probe",
                ))
            }
            /// 쓰기 전에 별도 flush 오류는 만들지 않는다.
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let pixels = Pixels {
            width: 2,
            height: 2,
            rgba: vec![128; 16],
        };
        for format in [Format::Jpeg, Format::Png] {
            let error = encode(
                FailedDisk,
                &pixels,
                &Options {
                    format,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert!(error.contains("disk full probe"), "{error}");
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid.jpg");
        assert!(
            write(
                &path,
                pixels,
                &Options {
                    quality: 0,
                    ..Default::default()
                },
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(!path.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// Linux 개발 계정에서 쓰기 권한이 없는 폴더는 결과를 남기지 않는다.
    #[cfg(unix)]
    #[test]
    fn unwritable_directory_preserves_contents() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let result = write(
            &dir.path().join("denied.png"),
            Pixels {
                width: 2,
                height: 2,
                rgba: vec![128; 16],
            },
            &Options::default(),
            &AtomicBool::new(false),
        );
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(result.is_err(), "권한 검사에는 비관리자 계정이 필요합니다.");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
