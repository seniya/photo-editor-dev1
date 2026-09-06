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

/// 선형 sRGB의 면적 평균으로 축소한다. 정수 겹침 가중치와 premultiplied alpha로
/// 비정수 축척의 에너지와 투명 경계를 보존하며 확대·무축소는 원래 바이트를 유지한다.
fn resize(pixels: Pixels, edge: u32, cancel: &AtomicBool) -> Result<Pixels, String> {
    let longest = pixels.width.max(pixels.height);
    if edge == 0 || longest <= edge {
        return Ok(pixels);
    }
    let w =
        ((pixels.width as u64 * edge as u64 + longest as u64 / 2) / longest as u64).max(1) as u32;
    let h =
        ((pixels.height as u64 * edge as u64 + longest as u64 / 2) / longest as u64).max(1) as u32;
    let linear: [f64; 256] = std::array::from_fn(|i| {
        let s = i as f64 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    let mut rgba = vec![0; w as usize * h as usize * 4];
    let area = pixels.width as f64 * pixels.height as f64;
    for y in 0..h as u64 {
        let top = y * pixels.height as u64;
        let bottom = (y + 1) * pixels.height as u64;
        for x in 0..w as u64 {
            let left = x * pixels.width as u64;
            let right = (x + 1) * pixels.width as u64;
            let mut sum = [0.0; 4];
            for sy in top / h as u64..bottom.div_ceil(h as u64) {
                // 한 출력 픽셀이 원본 전체를 덮을 때에도 원본 행마다 취소를 확인한다.
                if cancel.load(Ordering::Relaxed) {
                    return Err("출력 취소됨".into());
                }
                let wy = bottom.min((sy + 1) * h as u64) - top.max(sy * h as u64);
                for sx in left / w as u64..right.div_ceil(w as u64) {
                    let wx = right.min((sx + 1) * w as u64) - left.max(sx * w as u64);
                    let from = (sy * pixels.width as u64 + sx) as usize * 4;
                    let alpha_weight = pixels.rgba[from + 3] as f64 / 255.0 * (wx * wy) as f64;
                    for c in 0..3 {
                        sum[c] += linear[pixels.rgba[from + c] as usize] * alpha_weight;
                    }
                    sum[3] += alpha_weight;
                }
            }
            let to = (y * w as u64 + x) as usize * 4;
            if sum[3] > 0.0 {
                for c in 0..3 {
                    rgba[to + c] = linear_to_srgb(sum[c] / sum[3]);
                }
                rgba[to + 3] = (sum[3] / area * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok(Pixels {
        width: w,
        height: h,
        rgba,
    })
}

/// 평균한 선형 광량을 출력 sRGB 코드 값으로 바꾸고 반올림한다.
fn linear_to_srgb(value: f64) -> u8 {
    let encoded = if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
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
    let pixels = resize(pixels, options.long_edge, cancel)?;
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
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((resized.width, resized.height), (16, 8));
    }

    /// 흑백 미세 무늬를 선형 광량 50%로 보존하며 PNG 재디코딩 결과까지 확인한다.
    #[test]
    fn checkerboard_reduction_preserves_light_and_png_output() {
        let mut rgba = Vec::new();
        for y in 0..64 {
            for x in 0..64 {
                let v = if (x + y) % 2 == 0 { 0 } else { 255 };
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("checkerboard.png");
        let options = Options {
            format: Format::Png,
            long_edge: 8,
            ..Default::default()
        };
        write(
            &path,
            Pixels {
                width: 64,
                height: 64,
                rgba,
            },
            &options,
            &AtomicBool::new(false),
        )
        .unwrap();
        let mut decoder =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
                .read_info()
                .unwrap();
        let mut decoded = vec![0; decoder.output_buffer_size().unwrap()];
        let info = decoder.next_frame(&mut decoded).unwrap();
        assert_eq!((info.width, info.height), (8, 8));
        assert!(
            decoded[..info.buffer_size()]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [188, 188, 188, 255])
        );
    }

    /// 3→2 비정수 축소의 경계 가중치를 확인한다. 두 번째 픽셀 광량은 정확히 2/3이다.
    #[test]
    fn fractional_area_weights_cover_every_source_pixel() {
        let pixels = Pixels {
            width: 3,
            height: 1,
            rgba: vec![0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255],
        };
        let out = resize(pixels, 2, &AtomicBool::new(false)).unwrap();
        assert_eq!((out.width, out.height), (2, 1));
        assert_eq!(out.rgba, [0, 0, 0, 255, 213, 213, 213, 255]);
    }

    /// 투명 픽셀의 숨은 빨강이 파란 경계에 번지지 않고 완전 투명은 0으로 정규화된다.
    #[test]
    fn transparent_edges_use_premultiplied_light() {
        let pixels = Pixels {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 0, 0, 0, 255, 255],
        };
        assert_eq!(
            resize(pixels, 1, &AtomicBool::new(false)).unwrap().rgba,
            [0, 0, 255, 128]
        );
        let transparent = Pixels {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 0, 0, 255, 0, 0],
        };
        assert_eq!(
            resize(transparent, 1, &AtomicBool::new(false))
                .unwrap()
                .rgba,
            [0, 0, 0, 0]
        );
    }

    /// 무축소는 숨은 RGB까지 보존하며 축소 도중 확인하는 취소는 오류로 전달된다.
    #[test]
    fn resize_noop_preserves_bytes_and_reduction_honors_cancel() {
        for edge in [0, 2, 20] {
            let pixels = Pixels {
                width: 2,
                height: 1,
                rgba: vec![123, 4, 50, 0, 90, 80, 70, 128],
            };
            let expected = pixels.rgba.clone();
            assert_eq!(
                resize(pixels, edge, &AtomicBool::new(false)).unwrap().rgba,
                expected
            );
        }
        let pixels = Pixels {
            width: 2,
            height: 1,
            rgba: vec![0; 8],
        };
        assert!(resize(pixels, 1, &AtomicBool::new(true)).is_err());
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
