//! 선형 float 현상·면적 평균 뒤 한 번만 양자화하는 제한 RGB16 sRGB TIFF 출력.
use photo_core::output_space::OutputSpace;
use photo_core::raw_frame::RawFrame;
use photo_core::{edit::EditSpec, geometry::Geometry, orientation::Orientation};
use photo_gpu::{DevelopParams, DevelopPipeline, GpuContext, Tile};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const BUDGET: u64 = 1024 * 1024 * 1024;
const SCRATCH: u64 = 64 * 1024 * 1024;
pub(crate) const ICC: &[u8] = include_bytes!("../assets/srgb.icc");

pub struct LinearPixels {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<f32>,
}

/// 센서·RGB32 원본·타일 복사/리드백·행 인코더를 할당 전에 제한한다.
fn budget(sensor: u64, w: u32, h: u32) -> Result<u64, String> {
    budget_with_scratch(sensor, w, h, SCRATCH)
}

/// 실제 GPU 타일 피크를 포함해 TIFF의 전체 논리 작업 예산을 검산한다.
fn budget_with_scratch(sensor: u64, w: u32, h: u32, scratch: u64) -> Result<u64, String> {
    if w == 0 || h == 0 || w.max(h) > 65535 {
        return Err("TIFF 원본 한 변은 1~65535px여야 합니다.".into());
    }
    let bytes = u64::from(w)
        .checked_mul(u64::from(h))
        .and_then(|v| v.checked_mul(12))
        .and_then(|v| v.checked_add(sensor))
        .and_then(|v| v.checked_add(scratch))
        .ok_or("TIFF 크기 범위 오류")?;
    if bytes > BUDGET {
        return Err("TIFF 작업 메모리 예산(1GiB)을 넘습니다. 원본 현상 버퍼가 필요하여 축소로 해결되지 않습니다.".into());
    }
    Ok(bytes)
}

/// sRGB로 [`render_in`]을 부른다.
pub fn render(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    spec: &EditSpec,
    cancel: &AtomicBool,
) -> Result<super::work_budget::Retained<LinearPixels>, String> {
    render_in(ctx, pipeline, frame, spec, OutputSpace::Srgb, cancel)
}

/// 한 타일씩 float readback을 RGB32 원본으로 합성하며 렌즈의 전체 좌표 계약을 유지한다.
/// 값은 `space` 원색의 선형 값이다(G3).
pub fn render_in(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    spec: &EditSpec,
    space: OutputSpace,
    cancel: &AtomicBool,
) -> Result<super::work_budget::Retained<LinearPixels>, String> {
    let area = frame.metadata.active_area;
    let (w, h) = (area.width, area.height);
    let edge = 512.min(DevelopPipeline::max_output_tile(ctx, 1));
    let params = DevelopParams {
        output_space: space,
        ..DevelopParams::from_edit(spec, 1)
    };
    let scratch = super::render::export_scratch_budget(frame, params, edge, true, cancel)?;
    let reservation = budget_with_scratch(frame.data().len() as u64 * 2, w, h, scratch)?;
    let retained = super::resident_budget::global().reserve_kind(
        super::resident_budget::Kind::Export,
        u64::from(w) * u64::from(h) * 12,
    )?;
    let _lease =
        super::work_budget::global().acquire(reservation, &|| cancel.load(Ordering::Relaxed))?;
    check_cancel(cancel)?;
    // 출력은 누락 격자로 다른 결과를 만들지 않도록 모든 격자를 요구한다.
    let grids = super::mask_grids::required(spec)?;
    let grid_refs: [Option<&photo_core::raster_mask::RasterMask>; photo_core::masks::MASK_COUNT] =
        std::array::from_fn(|i| grids[i].as_deref());
    let mut rgb = Vec::new();
    rgb.try_reserve_exact(w as usize * h as usize * 3)
        .map_err(|_| "TIFF 현상 메모리 할당 실패")?;
    rgb.resize(w as usize * h as usize * 3, 0.0);
    for y in (0..h).step_by(edge as usize) {
        for x in (0..w).step_by(edge as usize) {
            check_cancel(cancel)?;
            let tile = Tile {
                x: area.left + x,
                y: area.top + y,
                width: edge.min(w - x),
                height: edge.min(h - y),
            };
            let bytes = pipeline
                .render_tile_with_masks(ctx, frame, params, tile, &grid_refs, &|| {
                    cancel.load(Ordering::Relaxed)
                })
                .map_err(|e| e.to_string())?;
            if bytes.len() != tile.pixel_count() as usize * 16 {
                return Err("TIFF float 현상 형식 오류".into());
            }
            for row in 0..tile.height as usize {
                for col in 0..tile.width as usize {
                    let from = (row * tile.width as usize + col) * 16;
                    let to = ((y as usize + row) * w as usize + x as usize + col) * 3;
                    for c in 0..3 {
                        let value = f32::from_le_bytes(
                            bytes[from + c * 4..from + c * 4 + 4].try_into().unwrap(),
                        );
                        if !value.is_finite() {
                            return Err("TIFF 현상에 유한하지 않은 값이 있습니다.".into());
                        }
                        rgb[to + c] = value.clamp(0.0, 1.0);
                    }
                }
            }
        }
    }
    Ok(super::work_budget::Retained {
        value: LinearPixels {
            width: w,
            height: h,
            rgb,
        },
        lease: Some(retained),
    })
}

/// 저장 및 긴 표본 반복의 취소를 동일한 오류로 전달한다.
fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("출력 취소됨".into())
    } else {
        Ok(())
    }
}

/// 면적 평균한 선형 값에 출력 공간 전달 함수를 적용하고 unsigned 16-bit로 한 번 반올림한다.
fn quantize(v: f64, space: OutputSpace) -> u16 {
    (space.encode(v) * 65535.0).round().clamp(0.0, 65535.0) as u16
}

/// 한 출력 행만 만든다. EXIF/구도 gather 후 정수 면적 가중치·f64 누산을 사용한다.
fn row(
    pixels: &LinearPixels,
    orientation: Orientation,
    geometry: &Geometry,
    size: (u32, u32),
    y: u32,
    space: OutputSpace,
    cancel: &AtomicBool,
) -> Result<Vec<u16>, String> {
    let (ow, oh) = orientation.output_size(pixels.width, pixels.height);
    let (gw, gh) = geometry.output_size();
    let (w, h) = size;
    let mut out = vec![0; w as usize * 3];
    let top = u64::from(y) * u64::from(gh);
    let bottom = u64::from(y + 1) * u64::from(gh);
    for x in 0..u64::from(w) {
        let left = x * u64::from(gw);
        let right = (x + 1) * u64::from(gw);
        let mut sum = [0.0; 3];
        for sy in top / u64::from(h)..bottom.div_ceil(u64::from(h)) {
            check_cancel(cancel)?;
            let wy = bottom.min((sy + 1) * u64::from(h)) - top.max(sy * u64::from(h));
            for sx in left / u64::from(w)..right.div_ceil(u64::from(w)) {
                let wx = right.min((sx + 1) * u64::from(w)) - left.max(sx * u64::from(w));
                let uv = geometry
                    .inverse([(sx as f32 + 0.5) / gw as f32, (sy as f32 + 0.5) / gh as f32]);
                // 원근 변형이 원본 밖을 가리키는 표본은 검정(0)으로 센다.
                if !(0.0..=1.0).contains(&uv[0]) || !(0.0..=1.0).contains(&uv[1]) {
                    continue;
                }
                let ox = (uv[0] * ow as f32).floor().clamp(0.0, (ow - 1) as f32) as u32;
                let oy = (uv[1] * oh as f32).floor().clamp(0.0, (oh - 1) as f32) as u32;
                let (px, py) = orientation.source_coords(ox, oy, pixels.width, pixels.height);
                let from = (py as usize * pixels.width as usize + px as usize) * 3;
                for (c, value) in sum.iter_mut().enumerate() {
                    *value += f64::from(pixels.rgb[from + c]) * (wx * wy) as f64;
                }
            }
        }
        for c in 0..3 {
            out[x as usize * 3 + c] =
                quantize(sum[c] / (u64::from(gw) * u64::from(gh)) as f64, space);
        }
    }
    Ok(out)
}

/// sRGB로 [`write_in`]을 부른다.
#[cfg(test)]
pub fn write(
    destination: &Path,
    pixels: &LinearPixels,
    orientation: Orientation,
    spec: &EditSpec,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<(u32, u32), String> {
    write_in(
        destination,
        pixels,
        orientation,
        spec,
        edge,
        OutputSpace::Srgb,
        cancel,
    )
}

/// 출력 공간의 ICC 프로파일. sRGB는 기존에 넣던 표준 프로파일을 그대로 쓴다.
pub(crate) fn icc_for(space: OutputSpace) -> std::borrow::Cow<'static, [u8]> {
    match space {
        OutputSpace::Srgb => std::borrow::Cow::Borrowed(ICC),
        other => std::borrow::Cow::Owned(other.icc_profile()),
    }
}

/// RGB16 무압축 TIFF를 행 스트립으로 기록하고 완료/동기화 후에만 새 파일로 공개한다.
/// `pixels`는 `space` 원색의 선형 값이며 전달 함수와 ICC도 그 공간을 따른다.
pub fn write_in(
    destination: &Path,
    pixels: &LinearPixels,
    orientation: Orientation,
    spec: &EditSpec,
    edge: u32,
    space: OutputSpace,
    cancel: &AtomicBool,
) -> Result<(u32, u32), String> {
    budget(0, pixels.width, pixels.height)?;
    check_cancel(cancel)?;
    let _scratch =
        super::work_budget::global().acquire(SCRATCH, &|| cancel.load(Ordering::Relaxed))?;
    if edge > 65535
        || pixels.rgb.len() as u64 != u64::from(pixels.width) * u64::from(pixels.height) * 3
        || pixels
            .rgb
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
    {
        return Err("TIFF 픽셀/크기 범위 오류".into());
    }
    let (ow, oh) = orientation.output_size(pixels.width, pixels.height);
    let geometry = Geometry::new(ow, oh, spec);
    let (gw, gh) = geometry.output_size();
    let size = super::export::output_size(gw, gh, edge);
    // Classic TIFF의 32-bit offset을 넘을 수 있는 출력은 기록 전에 거부한다.
    if u64::from(size.0) * u64::from(size.1) * 6 + u64::from(size.1) * 32 + 65536
        >= u64::from(u32::MAX)
    {
        return Err("TIFF 4GiB 파일 제한을 넘습니다.".into());
    }
    super::export::publish(destination, cancel, |file| {
        let mut encoder = tiff::encoder::TiffEncoder::new(file).map_err(|e| e.to_string())?;
        let mut image = encoder
            .new_image::<tiff::encoder::colortype::RGB16>(size.0, size.1)
            .map_err(|e| e.to_string())?;
        image.rows_per_strip(1).map_err(|e| e.to_string())?;
        image
            .encoder()
            .write_tag(tiff::tags::Tag::IccProfile, &*icc_for(space))
            .map_err(|e| e.to_string())?;
        image
            .encoder()
            .write_tag(tiff::tags::Tag::Orientation, 1u16)
            .map_err(|e| e.to_string())?;
        for y in 0..size.1 {
            check_cancel(cancel)?;
            image
                .write_strip(&row(
                    pixels,
                    orientation,
                    &geometry,
                    size,
                    y,
                    space,
                    cancel,
                )?)
                .map_err(|e| e.to_string())?;
        }
        image.finish().map_err(|e| e.to_string())
    })?;
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// TIFF 디코더로 태그와 RGB16 정밀도·비정수 축소/원자 공개를 확인한다.
    #[test]
    fn tiff_precision_tags_area_and_preservation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("정밀.tif");
        let pixels = LinearPixels {
            width: 1024,
            height: 1,
            rgb: (0..1024).flat_map(|i| [i as f32 / 1023.0; 3]).collect(),
        };
        let cancel = AtomicBool::new(false);
        let spec = EditSpec::neutral();
        let orientation = Orientation::from_libraw_flip(0);
        write(&path, &pixels, orientation, &spec, 0, &cancel).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(&bytes)).unwrap();
        assert_eq!(decoder.dimensions().unwrap(), (1024, 1));
        assert_eq!(decoder.colortype().unwrap(), tiff::ColorType::RGB(16));
        assert_eq!(
            decoder.get_tag_u8_vec(tiff::tags::Tag::IccProfile).unwrap(),
            ICC
        );
        assert_eq!(
            decoder.get_tag_u32(tiff::tags::Tag::RowsPerStrip).unwrap(),
            1
        );
        let tiff::decoder::DecodingResult::U16(rgb) = decoder.read_image().unwrap() else {
            panic!("RGB16 expected")
        };
        assert_eq!(rgb[0], 0);
        assert_eq!(*rgb.last().unwrap(), 65535);
        assert_eq!(
            rgb.as_chunks::<3>()
                .0
                .iter()
                .map(|p| p[0])
                .collect::<std::collections::HashSet<_>>()
                .len(),
            1024
        );
        assert!(write(&path, &pixels, orientation, &spec, 0, &cancel).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        cancel.store(true, Ordering::Relaxed);
        assert!(
            write(
                &dir.path().join("cancel.tif"),
                &pixels,
                orientation,
                &spec,
                1,
                &cancel
            )
            .is_err()
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        let small = LinearPixels {
            width: 3,
            height: 1,
            rgb: vec![0., 0., 0., 0., 0., 0., 1., 1., 1.],
        };
        let geometry = Geometry::new(3, 1, &spec);
        let values = row(
            &small,
            orientation,
            &geometry,
            (2, 1),
            0,
            OutputSpace::Srgb,
            &AtomicBool::new(false),
        )
        .unwrap();
        // 独立 기준: 2/3 광량의 표준 sRGB 값은 약 0.83600697이다.
        assert_eq!(&values[..3], &[0; 3]);
        assert!(values[3].abs_diff(54788) <= 1);
        if let Some(output) = std::env::var_os("PHOTO_TIFF_FIXTURE") {
            std::fs::write(output, bytes).unwrap();
        }
    }

    /// 전체 방향·구도를 독립 정수 표본 기준과 대조하고 예산/NaN 거부를 확인한다.
    /// Adobe RGB TIFF(G3)는 감마 563/256으로 부호화하고 같은 공간의 ICC를 넣는다.
    #[test]
    fn tiff_wide_space_uses_its_transfer_and_icc() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("adobe.tif");
        let pixels = LinearPixels {
            width: 2,
            height: 1,
            rgb: vec![0.18; 6],
        };
        let space = OutputSpace::AdobeRgb;
        write_in(
            &path,
            &pixels,
            Orientation::from_libraw_flip(0),
            &EditSpec::neutral(),
            0,
            space,
            &AtomicBool::new(false),
        )
        .unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(&bytes)).unwrap();
        assert_eq!(
            decoder.get_tag_u8_vec(tiff::tags::Tag::IccProfile).unwrap(),
            space.icc_profile()
        );
        let tiff::decoder::DecodingResult::U16(rgb) = decoder.read_image().unwrap() else {
            panic!("RGB16")
        };
        let expected = (0.18f64.powf(256.0 / 563.0) * 65535.0).round() as u16;
        assert!(rgb.iter().all(|&v| v == expected), "{rgb:?} {expected}");
        assert_ne!(expected, quantize(0.18, OutputSpace::Srgb));
    }

    #[test]
    fn tiff_geometry_budget_and_invalid_samples() {
        assert!(budget(120_000_000, 10000, 6000).is_ok());
        assert!(budget(200_000_000, 10000, 10000).is_err());
        assert!(budget(u64::MAX, 1, 1).is_err());
        assert!(budget(0, 0, 1).is_err());
        let pixels = LinearPixels {
            width: 33,
            height: 17,
            rgb: (0..33 * 17).flat_map(|i| [i as f32 / 561.; 3]).collect(),
        };
        for flip in 0..8 {
            let orientation = Orientation::from_libraw_flip(flip);
            let (w, h) = orientation.output_size(33, 17);
            let geometry = Geometry::new(w, h, &EditSpec::neutral());
            for y in 0..h {
                let actual = row(
                    &pixels,
                    orientation,
                    &geometry,
                    (w, h),
                    y,
                    OutputSpace::Srgb,
                    &AtomicBool::new(false),
                )
                .unwrap();
                for x in 0..w {
                    let (sx, sy) = orientation.source_coords(x, y, 33, 17);
                    assert_eq!(
                        actual[x as usize * 3],
                        quantize(
                            f64::from(pixels.rgb[(sy * 33 + sx) as usize * 3]),
                            OutputSpace::Srgb
                        )
                    );
                }
            }
        }
        let invalid = LinearPixels {
            width: 1,
            height: 1,
            rgb: vec![f32::NAN; 3],
        };
        let dir = tempfile::tempdir().unwrap();
        assert!(
            write(
                &dir.path().join("nan.tif"),
                &invalid,
                Orientation::from_libraw_flip(0),
                &EditSpec::neutral(),
                0,
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[cfg(test)]
mod geometry_tests {
    use super::*;
    /// 기존 독립 RGBA8 좌표 라벨 변환으로 8방향·자르기·수평의 고정밀 gather를 대조한다.
    #[test]
    fn tiff_crop_rotation_matches_coordinate_reference() {
        let (w, h) = (33, 17);
        let pixels = LinearPixels {
            width: w,
            height: h,
            rgb: (0..w * h)
                .flat_map(|i| [i as f32 / (w * h) as f32; 3])
                .collect(),
        };
        let labels: Vec<u8> = (0..w * h)
            .flat_map(|i| [i as u8, (i >> 8) as u8, 0, 255])
            .collect();
        for flip in 0..8 {
            let orientation = Orientation::from_libraw_flip(flip);
            for angle in [-7.5, 0., 31.] {
                let mut spec = EditSpec::neutral();
                spec.set_adjustments([0., 0., 0.13, 0.07, 0.91, 0.84, angle]);
                let (oriented, ow, oh) = orientation.apply_rgba8(labels.clone(), w, h);
                let geometry = Geometry::new(ow, oh, &spec);
                let (reference, gw, gh) = geometry.apply(oriented, ow, oh).unwrap();
                for y in 0..gh {
                    let actual = row(
                        &pixels,
                        orientation,
                        &geometry,
                        (gw, gh),
                        y,
                        OutputSpace::Srgb,
                        &AtomicBool::new(false),
                    )
                    .unwrap();
                    for x in 0..gw {
                        let i = (y * gw + x) as usize * 4;
                        let index = reference[i] as usize + ((reference[i + 1] as usize) << 8);
                        assert_eq!(
                            actual[x as usize * 3],
                            quantize(f64::from(pixels.rgb[index * 3]), OutputSpace::Srgb)
                        );
                    }
                }
            }
        }
    }
}
