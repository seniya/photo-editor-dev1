//! 출력 스냅숏과 기존 파일을 덮지 않는 JPEG/PNG 저장.
use crate::library::Pixels;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Format {
    Jpeg,
    Png,
    Tiff16,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    pub format: Format,
    pub quality: u8,
    pub long_edge: u32,
    pub suffix: String,
    /// 파일 이름 템플릿(roadmap_131 F1). `{name}` 원본 이름, `{seq}` 순번(001~), `{date}` 촬영일
    /// (YYYYMMDD, 없으면 비움), `{copy}` 가상 사본 이름. 뒤에 접미사가 붙는다.
    pub name_template: String,
    /// 출력 선명화 대상(roadmap_131 F3). 없음이면 끈다.
    pub sharpen_for: SharpenFor,
    /// 출력 선명화 양.
    pub sharpen_amount: SharpenAmount,
    /// 출력 파일에 넣을 메타데이터 범위(roadmap_131 F4).
    pub metadata: MetadataScope,
    /// 출력 색공간(roadmap_132 G3). 파일에는 그 공간의 ICC를 넣는다.
    pub color_space: ColorSpace,
}

/// 출력 색공간(Lightroom Color Space). 저장 형식을 core 타입과 분리해 이름을 고정한다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ColorSpace {
    /// sRGB(기본값).
    #[default]
    Srgb,
    /// Display P3.
    DisplayP3,
    /// Adobe RGB (1998).
    AdobeRgb,
}

impl ColorSpace {
    /// 선택 목록 순서.
    pub const ALL: [Self; 3] = [Self::Srgb, Self::DisplayP3, Self::AdobeRgb];

    /// 현상·ICC 계산에 쓰는 core 값.
    pub fn space(self) -> photo_core::output_space::OutputSpace {
        use photo_core::output_space::OutputSpace;
        match self {
            Self::Srgb => OutputSpace::Srgb,
            Self::DisplayP3 => OutputSpace::DisplayP3,
            Self::AdobeRgb => OutputSpace::AdobeRgb,
        }
    }
}

/// 출력 메타데이터 범위(Lightroom Include: Copyright Only / All). 원본 EXIF·GPS는 어느 쪽에도 넣지 않는다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MetadataScope {
    /// 넣지 않는다(sRGB 표시만).
    #[default]
    None,
    /// 저작권만.
    Copyright,
    /// 제목·설명·저작권·키워드와 카메라·촬영일.
    All,
}

/// XML 문자 데이터를 인코딩한다.
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 출력 파일에 넣을 XMP 패킷. 넣을 값이 없으면 `None`이다.
pub fn metadata_packet(photo: &photo_catalog::Photo, scope: MetadataScope) -> Option<String> {
    let info = photo.info.clone().unwrap_or_default();
    let mut body = String::new();
    let alt = |name: &str, value: &str| {
        format!(
            "<dc:{name}><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:{name}>",
            xml_escape(value)
        )
    };
    if scope == MetadataScope::None {
        return None;
    }
    if !info.copyright.is_empty() {
        body.push_str(&alt("rights", &info.copyright));
    }
    if scope == MetadataScope::All {
        if !info.title.is_empty() {
            body.push_str(&alt("title", &info.title));
        }
        if !info.caption.is_empty() {
            body.push_str(&alt("description", &info.caption));
        }
        if !info.keywords.is_empty() {
            body.push_str("<dc:subject><rdf:Bag>");
            for k in &info.keywords {
                body.push_str(&format!("<rdf:li>{}</rdf:li>", xml_escape(k)));
            }
            body.push_str("</rdf:Bag></dc:subject>");
        }
        let m = &photo.metadata;
        if !m.make.is_empty() {
            body.push_str(&format!("<tiff:Make>{}</tiff:Make>", xml_escape(&m.make)));
        }
        if !m.model.is_empty() {
            body.push_str(&format!(
                "<tiff:Model>{}</tiff:Model>",
                xml_escape(&m.model)
            ));
        }
        if let Some(local) = m.capture.as_ref().and_then(|c| c.time.local.as_deref()) {
            body.push_str(&format!(
                "<exif:DateTimeOriginal>{}</exif:DateTimeOriginal>",
                xml_escape(local)
            ));
        }
    }
    if body.is_empty() {
        return None;
    }
    Some(format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:tiff=\"http://ns.adobe.com/tiff/1.0/\" xmlns:exif=\"http://ns.adobe.com/exif/1.0/\">{body}</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
    ))
}

/// 출력 선명화 대상(Lightroom Output Sharpening). 인쇄는 화면보다 반경과 양이 크다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SharpenFor {
    #[default]
    None,
    Screen,
    Matte,
    Glossy,
}

/// 출력 선명화 양.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SharpenAmount {
    Low,
    #[default]
    Standard,
    High,
}

/// 축소가 끝난 sRGB 8비트 출력에 휘도 언샤프 마스크를 건다(가우스 흐림과의 차이를 더한다).
///
/// 반경(σ)은 화면 0.6·유광 0.9·무광 1.2px, 양은 약 0.35·표준 0.6·강 0.9(인쇄는 1.3배)다.
/// 휘도 차이만 더해 색 번짐을 만들지 않는다. 알파는 그대로다.
pub fn sharpen_output(pixels: &mut Pixels, target: SharpenFor, amount: SharpenAmount) {
    let (sigma, print) = match target {
        SharpenFor::None => return,
        SharpenFor::Screen => (0.6f32, 1.0f32),
        SharpenFor::Glossy => (0.9, 1.3),
        SharpenFor::Matte => (1.2, 1.3),
    };
    let strength = print
        * match amount {
            SharpenAmount::Low => 0.35,
            SharpenAmount::Standard => 0.6,
            SharpenAmount::High => 0.9,
        };
    let (w, h) = (pixels.width as usize, pixels.height as usize);
    if w < 3 || h < 3 {
        return;
    }
    let radius = (sigma * 3.0).ceil() as isize;
    let kernel: Vec<f32> = (-radius..=radius)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let norm: f32 = kernel.iter().sum();
    let luma: Vec<f32> = pixels
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]))
        .collect();
    let blur = |data: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0.0;
                for (k, weight) in kernel.iter().enumerate() {
                    let d = k as isize - radius;
                    let (sx, sy) = if horizontal {
                        ((x as isize + d).clamp(0, w as isize - 1) as usize, y)
                    } else {
                        (x, (y as isize + d).clamp(0, h as isize - 1) as usize)
                    };
                    sum += weight * data[sy * w + sx];
                }
                out[y * w + x] = sum / norm;
            }
        }
        out
    };
    let blurred = blur(&blur(&luma, true), false);
    for (i, p) in pixels.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let detail = strength * (luma[i] - blurred[i]);
        for c in p.iter_mut().take(3) {
            *c = (f32::from(*c) + detail).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// 이름 붙인 출력 설정(Lightroom 사용자 내보내기 사전 설정, roadmap_131 F2).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExportPreset {
    pub name: String,
    pub options: Options,
}

/// 저장할 수 있는 출력 프리셋 수와 이름 길이.
pub const PRESET_LIMIT: usize = 20;
pub const PRESET_NAME_LIMIT: usize = 40;

/// 프리셋 목록이 유효한지(개수·이름·설정).
pub fn valid_presets(presets: &[ExportPreset]) -> bool {
    presets.len() <= PRESET_LIMIT
        && presets.iter().all(|p| {
            !p.name.trim().is_empty()
                && p.name.chars().count() <= PRESET_NAME_LIMIT
                && valid_options(&p.options)
        })
}

/// 템플릿 최대 문자 수.
pub const TEMPLATE_LIMIT: usize = 120;

/// 템플릿이 쓸 수 있는 글자와 길이인지.
pub fn valid_template(template: &str) -> bool {
    !template.trim().is_empty()
        && template.chars().count() <= TEMPLATE_LIMIT
        && !template
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
}

/// 사진 한 장의 출력 파일 이름(확장자·접미사 앞). `index`는 0부터의 순번이다.
///
/// 템플릿에 `{copy}`가 없으면 가상 사본은 이름 뒤에 `-사본N`을 붙여 마스터와 겹치지 않게 한다.
pub fn render_name(template: &str, photo: &photo_catalog::Photo, index: usize) -> String {
    let stem = photo
        .path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let copy = photo.copy_name.replace(' ', "");
    let date = photo
        .metadata
        .capture
        .as_ref()
        .and_then(|c| c.time.local.as_deref())
        .map(|t| t.get(..10).unwrap_or("").replace('-', ""))
        .unwrap_or_default();
    let mut name = template
        .replace("{name}", &stem)
        .replace("{seq}", &format!("{:03}", index + 1))
        .replace("{date}", &date)
        .replace("{copy}", &copy);
    if photo.master.is_some() && !template.contains("{copy}") {
        name.push('-');
        name.push_str(&copy);
    }
    let trimmed = name.trim().to_owned();
    if trimmed.is_empty() { stem } else { trimmed }
}

impl Default for Options {
    /// 기존 파일과 충돌을 줄이는 접미사와 sRGB JPEG 기본값.
    fn default() -> Self {
        Self {
            format: Format::Jpeg,
            quality: 90,
            long_edge: 0,
            suffix: "_edited".into(),
            name_template: "{name}".into(),
            sharpen_for: SharpenFor::None,
            sharpen_amount: SharpenAmount::Standard,
            metadata: MetadataScope::None,
            color_space: ColorSpace::Srgb,
        }
    }
}

#[derive(Clone)]
pub struct Item {
    pub photo: photo_catalog::Photo,
    pub destination: PathBuf,
    pub options: Options,
}

/// 설정 복원과 실제 출력이 동일한 파일명·품질·크기 범위를 검사한다.
pub fn valid_options(options: &Options) -> bool {
    (1..=100).contains(&options.quality)
        && options.long_edge <= 65535
        && options.suffix.len() <= 80
        && !options
            .suffix
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && valid_template(&options.name_template)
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
    if !directory.is_dir() || !valid_options(options) {
        return Err("출력 폴더·품질·긴 변·접미사를 확인하세요.".into());
    }
    photos
        .into_iter()
        .enumerate()
        .map(|(index, photo)| {
            if photo.path.file_stem().is_none() {
                return Err("원본 파일명이 없습니다.".to_string());
            }
            let name = render_name(&options.name_template, &photo, index);
            let extension = match options.format {
                Format::Jpeg => "jpg",
                Format::Png => "png",
                Format::Tiff16 => "tif",
            };
            let destination = directory.join(format!("{name}{}.{extension}", options.suffix));
            Ok(Item {
                photo,
                destination,
                options: options.clone(),
            })
        })
        .collect()
}

/// 긴 변을 넘지 않는 반올림 치수. 0은 원본이며 확대하지 않는다.
pub fn output_size(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if edge == 0 || longest <= edge {
        return (width, height);
    }
    (
        ((width as u64 * edge as u64 + longest as u64 / 2) / longest as u64).max(1) as u32,
        ((height as u64 * edge as u64 + longest as u64 / 2) / longest as u64).max(1) as u32,
    )
}

/// 방향·구도·축소를 gather 한 번으로 연결해 방향/구도용 전체 이미지 사본을 없앤다.
pub fn transform(
    pixels: Pixels,
    orientation: photo_core::orientation::Orientation,
    spec: &photo_core::edit::EditSpec,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Pixels, String> {
    let (ow, oh) = orientation.output_size(pixels.width, pixels.height);
    let geometry = photo_core::geometry::Geometry::new(ow, oh, spec);
    let (w, h) = geometry.output_size();
    let neutral =
        spec.adjustments()[2..] == [0.0, 0.0, 1.0, 1.0, 0.0] && !geometry.has_perspective();
    if neutral && orientation.is_identity() {
        return resize(pixels, edge, cancel);
    }
    sample_resize(w, h, edge, cancel, |x, y| {
        let (x, y) = if neutral {
            (x, y)
        } else {
            let uv = geometry.inverse([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32]);
            // 원근 변형이 원본 밖을 가리키면 검정이다(표시·썸네일과 같다).
            if !(0.0..=1.0).contains(&uv[0]) || !(0.0..=1.0).contains(&uv[1]) {
                return [0, 0, 0, 255];
            }
            (
                (uv[0] * ow as f32).floor().clamp(0.0, (ow - 1) as f32) as u32,
                (uv[1] * oh as f32).floor().clamp(0.0, (oh - 1) as f32) as u32,
            )
        };
        let (sx, sy) = orientation.source_coords(x, y, pixels.width, pixels.height);
        let from = (sy as usize * pixels.width as usize + sx as usize) * 4;
        pixels.rgba[from..from + 4].try_into().unwrap()
    })
}

/// 선형 sRGB의 면적 평균. 무축소는 숨은 RGB와 원래 버퍼를 그대로 보존한다.
fn resize(pixels: Pixels, edge: u32, cancel: &AtomicBool) -> Result<Pixels, String> {
    if output_size(pixels.width, pixels.height, edge) == (pixels.width, pixels.height) {
        return Ok(pixels);
    }
    sample_resize(pixels.width, pixels.height, edge, cancel, |x, y| {
        let from = (y as usize * pixels.width as usize + x as usize) * 4;
        pixels.rgba[from..from + 4].try_into().unwrap()
    })
}

/// 가상 원본의 픽셀을 읽어 최종 버퍼만 할당한다. 가중치·누적 순서는 기존 축소와 같다.
fn sample_resize(
    width: u32,
    height: u32,
    edge: u32,
    cancel: &AtomicBool,
    mut sample: impl FnMut(u32, u32) -> [u8; 4],
) -> Result<Pixels, String> {
    let (w, h) = output_size(width, height, edge);
    let linear: [f64; 256] = std::array::from_fn(|i| {
        let s = i as f64 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(w as usize * h as usize * 4)
        .map_err(|_| "출력 메모리 할당 실패")?;
    rgba.resize(w as usize * h as usize * 4, 0);
    let area = width as f64 * height as f64;
    for y in 0..h as u64 {
        if cancel.load(Ordering::Relaxed) {
            return Err("출력 취소됨".into());
        }
        let top = y * height as u64;
        let bottom = (y + 1) * height as u64;
        for x in 0..w as u64 {
            let to = (y * w as u64 + x) as usize * 4;
            if (w, h) == (width, height) {
                rgba[to..to + 4].copy_from_slice(&sample(x as u32, y as u32));
                continue;
            }
            let left = x * width as u64;
            let right = (x + 1) * width as u64;
            let mut sum = [0.0; 4];
            for sy in top / h as u64..bottom.div_ceil(h as u64) {
                if cancel.load(Ordering::Relaxed) {
                    return Err("출력 취소됨".into());
                }
                let wy = bottom.min((sy + 1) * h as u64) - top.max(sy * h as u64);
                for sx in left / w as u64..right.div_ceil(w as u64) {
                    let wx = right.min((sx + 1) * w as u64) - left.max(sx * w as u64);
                    let pixel = sample(sx as u32, sy as u32);
                    let alpha_weight = pixel[3] as f64 / 255.0 * (wx * wy) as f64;
                    for c in 0..3 {
                        sum[c] += linear[pixel[c] as usize] * alpha_weight;
                    }
                    sum[3] += alpha_weight;
                }
            }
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

/// EXIF TIFF: IFD0의 ExifIFD 포인터와 ColorSpace만 포함한다. GPS/원본 메타는 없다.
/// sRGB가 아니면 ColorSpace는 0xFFFF(Uncalibrated)이고 색은 ICC가 정한다.
fn color_exif(srgb: bool) -> Vec<u8> {
    let mut bytes = b"II\x2a\0\x08\0\0\0".to_vec();
    bytes.extend_from_slice(&[1, 0, 0x69, 0x87, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
    let [lo, hi] = if srgb { 1u16 } else { 0xffff }.to_le_bytes();
    bytes.extend_from_slice(&[1, 0, 1, 0xa0, 3, 0, 1, 0, 0, 0, lo, hi, 0, 0, 0, 0, 0, 0]);
    bytes
}

/// 완성한 임시 파일만 공개하며 목적지 존재·취소·오류에서 기존 파일을 보존한다.
#[cfg(test)]
pub fn write(
    destination: &Path,
    pixels: impl Into<super::work_budget::Retained<Pixels>>,
    options: &Options,
    cancel: &AtomicBool,
) -> Result<(u32, u32), String> {
    write_with(destination, pixels, options, None, cancel)
}

/// [`write`]에 XMP 메타데이터 패킷(`metadata_packet`)을 더한다. JPEG는 APP1, PNG는 iTXt에 넣는다.
pub fn write_with(
    destination: &Path,
    pixels: impl Into<super::work_budget::Retained<Pixels>>,
    options: &Options,
    xmp: Option<&str>,
    cancel: &AtomicBool,
) -> Result<(u32, u32), String> {
    let super::work_budget::Retained {
        value: pixels,
        lease: _lease,
    } = pixels.into();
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
    let scratch_bytes = (pixels.rgba.len() as u64)
        .saturating_mul(2)
        .saturating_add(64 * 1024 * 1024);
    let _scratch =
        super::work_budget::global().acquire(scratch_bytes, &|| cancel.load(Ordering::Relaxed))?;
    let mut pixels = resize(pixels, options.long_edge, cancel)?;
    sharpen_output(&mut pixels, options.sharpen_for, options.sharpen_amount);
    publish(destination, cancel, |file| {
        encode(
            CancelWriter {
                inner: file,
                cancel,
            },
            &pixels,
            options,
            xmp,
        )
    })?;
    Ok((pixels.width, pixels.height))
}

/// 완료한 파일만 공개한다. 인코더 실패·공간 부족·경합·취소는 RAII로 임시 파일을 지운다.
pub(crate) fn publish(
    destination: &Path,
    cancel: &AtomicBool,
    encode_file: impl FnOnce(&mut std::fs::File) -> Result<(), String>,
) -> Result<(), String> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    encode_file(temp.as_file_mut())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("출력 취소됨".into());
    }
    temp.persist_noclobber(destination)
        .map_err(|e| e.error.to_string())?;
    Ok(())
}

/// 인코더의 블록 쓰기마다 취소를 확인한다. Interrupted는 write_all이 재시도하므로 쓰지 않는다.
struct CancelWriter<'a, W> {
    inner: W,
    cancel: &'a AtomicBool,
}
impl<W: Write> Write for CancelWriter<'_, W> {
    /// 취소 뒤에는 새 압축 데이터를 기록하지 않는다.
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("출력 취소됨"));
        }
        self.inner.write(bytes)
    }
    /// 마지막 압축 블록 직후의 취소도 전달하고 실제 장치의 flush 오류를 보존한다.
    fn flush(&mut self) -> std::io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("출력 취소됨"));
        }
        self.inner.flush()
    }
}

/// 인코딩과 flush 오류를 호출자에게 전달해 불완전한 파일의 공개를 막는다.
fn encode(
    destination: impl Write,
    pixels: &Pixels,
    options: &Options,
    xmp: Option<&str>,
) -> Result<(), String> {
    let mut writer = std::io::BufWriter::new(destination);
    let srgb = options.color_space == ColorSpace::Srgb;
    match options.format {
        Format::Tiff16 => return Err("TIFF는 고정밀 현상 경로가 필요합니다.".into()),
        Format::Png => {
            let mut info = png::Info::with_size(pixels.width, pixels.height);
            info.color_type = png::ColorType::Rgba;
            info.bit_depth = png::BitDepth::Eight;
            let mut encoder = if srgb {
                let mut encoder =
                    png::Encoder::with_info(&mut writer, info).map_err(|e| e.to_string())?;
                encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
                encoder
            } else {
                // sRGB 청크와 iCCP는 함께 두지 않는다(PNG 규격).
                info.icc_profile = Some(options.color_space.space().icc_profile().into());
                png::Encoder::with_info(&mut writer, info).map_err(|e| e.to_string())?
            };
            if let Some(xmp) = xmp {
                encoder
                    .add_itxt_chunk("XML:com.adobe.xmp".into(), xmp.into())
                    .map_err(|e| e.to_string())?;
            }
            let mut png = encoder.write_header().map_err(|e| e.to_string())?;
            let mut stream = png.stream_writer().map_err(|e| e.to_string())?;
            for row in pixels.rgba.chunks(pixels.width as usize * 4) {
                stream.write_all(row).map_err(|e| e.to_string())?;
            }
            stream.finish().map_err(|e| e.to_string())?;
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
                .add_exif_metadata(&color_exif(srgb))
                .map_err(|e| e.to_string())?;
            if !srgb {
                encoder
                    .add_icc_profile(&options.color_space.space().icc_profile())
                    .map_err(|e| e.to_string())?;
            }
            if let Some(xmp) = xmp {
                let mut segment = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
                segment.extend_from_slice(xmp.as_bytes());
                encoder
                    .add_app_segment(1, segment)
                    .map_err(|e| e.to_string())?;
            }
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
                None,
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

#[cfg(test)]
mod fused_tests {
    use super::*;
    use photo_core::{edit::EditSpec, geometry::Geometry, orientation::Orientation};

    /// 8방향·비정수 축소·회전/자르기를 기존 순차 버퍼 경로와 바이트 단위로 대조한다.
    #[test]
    fn fused_geometry_matches_sequential_reference() {
        let cancel = AtomicBool::new(false);
        for (w, h) in [(33, 17), (1, 13), (1031, 19)] {
            let rgba: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    [
                        (i % 251) as u8,
                        (i % 127) as u8,
                        (i % 67) as u8,
                        (i % 256) as u8,
                    ]
                })
                .collect();
            for flip in 0..8 {
                let orientation = Orientation::from_libraw_flip(flip);
                for angle in [0.0, -7.5, 31.0] {
                    let mut spec = EditSpec::neutral();
                    if angle != 0.0 {
                        spec.set_adjustments([0.0, 0.0, 0.13, 0.07, 0.91, 0.84, angle]);
                    }
                    for edge in [0, 1, 7, 16, 2000] {
                        let (oriented, ow, oh) = orientation.apply_rgba8(rgba.clone(), w, h);
                        let (transformed, tw, th) = Geometry::new(ow, oh, &spec)
                            .apply(oriented, ow, oh)
                            .unwrap();
                        let expected = resize(
                            Pixels {
                                width: tw,
                                height: th,
                                rgba: transformed,
                            },
                            edge,
                            &cancel,
                        )
                        .unwrap();
                        let actual = transform(
                            Pixels {
                                width: w,
                                height: h,
                                rgba: rgba.clone(),
                            },
                            orientation,
                            &spec,
                            edge,
                            &cancel,
                        )
                        .unwrap();
                        assert_eq!(
                            (actual.width, actual.height),
                            (expected.width, expected.height)
                        );
                        assert_eq!(
                            actual.rgba, expected.rgba,
                            "size={w}x{h} flip={flip} angle={angle} edge={edge}"
                        );
                    }
                }
            }
        }
    }

    /// 축소의 안쪽 반복에서 발생한 취소를 다음 원본 행에서 받아 중단한다.
    #[test]
    fn cancellation_during_sampling_stops_work() {
        let cancel = AtomicBool::new(false);
        let mut count = 0;
        let result = sample_resize(2048, 2048, 1, &cancel, |_, _| {
            count += 1;
            if count == 10 {
                cancel.store(true, Ordering::Relaxed);
            }
            [128, 128, 128, 255]
        });
        assert!(result.err().unwrap().contains("취소"));
        assert_eq!(count, 2048);
    }

    /// 실제 임시 파일에 일부 쓴 뒤 실패/취소/동명 경합을 주입하고 공개·정리를 확인한다.
    #[test]
    fn partial_write_failure_cancel_and_publish_race_preserve_files() {
        for failure in [0, 1, 2] {
            let dir = tempfile::tempdir().unwrap();
            let dest = dir.path().join("사진.png");
            let cancel = AtomicBool::new(false);
            let result = publish(&dest, &cancel, |file| {
                file.write_all(b"incomplete").unwrap();
                match failure {
                    0 => Err(std::io::Error::new(
                        std::io::ErrorKind::StorageFull,
                        "disk full injection",
                    )
                    .to_string()),
                    1 => {
                        cancel.store(true, Ordering::Relaxed);
                        Ok(())
                    }
                    _ => {
                        std::fs::write(&dest, b"concurrent owner output").unwrap();
                        Ok(())
                    }
                }
            });
            assert!(result.is_err());
            if failure == 2 {
                assert_eq!(std::fs::read(&dest).unwrap(), b"concurrent owner output");
            } else {
                assert!(!dest.exists());
            }
            assert_eq!(
                std::fs::read_dir(dir.path()).unwrap().count(),
                usize::from(failure == 2)
            );
        }
    }

    /// JPEG/PNG의 실제 인코더가 취소 플래그를 확인하는 writer 오류를 전파한다.
    #[test]
    fn encoders_observe_mid_write_cancellation() {
        struct CancelDisk<'a>(&'a AtomicBool);
        impl Write for CancelDisk<'_> {
            /// 첫 압축 블록만 수락하고 다음 쓰기에서 취소하도록 플래그를 바꾼다.
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.store(true, Ordering::Relaxed);
                Ok(bytes.len())
            }
            /// 저장 완료 자체의 실패는 주입하지 않는다.
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let pixels = Pixels {
            width: 512,
            height: 512,
            rgba: (0_u32..512 * 512 * 4)
                .map(|i| {
                    let n = i.wrapping_mul(0x9e3779b9);
                    (n ^ (n >> 11) ^ (n >> 23)) as u8
                })
                .collect(),
        };
        for format in [Format::Jpeg, Format::Png] {
            let cancel = AtomicBool::new(false);
            let result = encode(
                CancelWriter {
                    inner: CancelDisk(&cancel),
                    cancel: &cancel,
                },
                &pixels,
                &Options {
                    format,
                    ..Default::default()
                },
                None,
            );
            assert!(result.err().unwrap().contains("취소"));
        }
    }
}

/// 아직 시작하지 않은 출력 계획. 경로 검사는 worker에서 한 번만 수행한다.
pub struct Plan {
    pub items: Vec<Item>,
    pub conflicts: Vec<PathBuf>,
}

/// 출력 시작 전에 실제 경로와 기존 파일·선택 사진끼리의 동명을 확인한다.
pub fn plan(
    photos: Vec<photo_catalog::Photo>,
    directory: &Path,
    options: &Options,
) -> Result<Plan, String> {
    let items = items(photos, directory, options)?;
    let targets: std::collections::HashSet<_> = items
        .iter()
        .map(|item| {
            item.destination
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_lowercase()
        })
        .collect();
    let mut occupied = std::collections::HashSet::new();
    for entry in std::fs::read_dir(directory).map_err(|e| e.to_string())? {
        let name = entry
            .map_err(|e| e.to_string())?
            .file_name()
            .to_string_lossy()
            .to_lowercase();
        if targets.contains(&name) {
            occupied.insert(name);
        }
    }
    let mut names = std::collections::HashSet::new();
    let conflicts = items
        .iter()
        .filter(|item| {
            // Windows에서 대소문자만 다른 이름도 충돌하므로 Linux 사전 확인도 보수적으로 맞춘다.
            let name = item
                .destination
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_lowercase();
            let duplicate = !names.insert(name.clone());
            duplicate || occupied.contains(&name)
        })
        .map(|item| item.destination.clone())
        .collect();
    Ok(Plan { items, conflicts })
}

#[cfg(test)]
mod plan_tests {
    use super::*;
    /// 원근 변형은 출력에도 들어가고 원본 밖은 검정이다(E8).
    #[test]
    fn perspective_reaches_export_with_black_outside() {
        use photo_core::extension::{Extension, Slot};
        let pixels = Pixels {
            width: 40,
            height: 20,
            rgba: vec![200; 40 * 20 * 4],
        };
        let mut spec = photo_core::edit::EditSpec::neutral();
        let mut ext = Extension::default();
        ext.set(Slot::TransformVertical, 1.0);
        spec.set_extension(ext);
        let out = transform(
            pixels,
            photo_core::orientation::Orientation::NORMAL,
            &spec,
            0,
            &AtomicBool::new(false),
        )
        .unwrap();
        let at = |x: u32, y: u32| out.rgba[((y * out.width + x) * 4) as usize];
        assert!(
            at(0, out.height - 1) < 20,
            "아래 왼쪽 모서리는 원본 밖(검정)"
        );
        assert!(at(out.width / 2, out.height / 2) > 150, "가운데는 원본");
    }

    /// 이름 템플릿: 순번·원본 이름·사본 토큰을 채우고, 경로 문자는 거부한다.
    #[test]
    fn name_template_renders_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("IMG_1.arw");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let master = catalog
            .register(&raw, &photo_catalog::PhotoMetadata::default())
            .unwrap();
        let copy = catalog
            .create_virtual_copy(&master.id, &master.spec)
            .unwrap();
        assert_eq!(render_name("{name}", &master, 0), "IMG_1");
        assert_eq!(render_name("여행_{seq}", &master, 11), "여행_012");
        assert_eq!(render_name("{name}_{copy}", &copy, 0), "IMG_1_사본1");
        assert_eq!(render_name("{name}", &copy, 0), "IMG_1-사본1");
        assert_eq!(
            render_name("{date}", &master, 0),
            "IMG_1",
            "촬영일이 없으면 원본 이름"
        );
        assert!(!valid_template("a/b") && !valid_template(" ") && valid_template("{name}"));
        let options = Options {
            name_template: "{seq}".into(),
            ..Options::default()
        };
        let out = items(vec![master, copy], dir.path(), &options).unwrap();
        assert_eq!(
            out[1].destination.file_name().unwrap(),
            "002-사본1_edited.jpg"
        );
    }

    /// 출력 선명화: 없음은 그대로, 켜면 경계 대비가 커지고 평탄한 면은 그대로다(F3).
    #[test]
    fn output_sharpening_raises_edge_contrast_only() {
        let (w, h) = (16u32, 8u32);
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                if i % w < 8 {
                    [60u8, 60, 60, 255]
                } else {
                    [180, 180, 180, 255]
                }
            })
            .collect();
        let make = || Pixels {
            width: w,
            height: h,
            rgba: rgba.clone(),
        };
        let mut none = make();
        sharpen_output(&mut none, SharpenFor::None, SharpenAmount::High);
        assert_eq!(none.rgba, rgba);
        let mut sharp = make();
        sharpen_output(&mut sharp, SharpenFor::Matte, SharpenAmount::High);
        let at = |p: &Pixels, x: u32| p.rgba[((4 * w + x) * 4) as usize];
        assert!(
            at(&sharp, 7) < 60 && at(&sharp, 8) > 180,
            "경계 양쪽이 벌어진다"
        );
        assert_eq!(at(&sharp, 0), 60, "평탄한 면은 그대로");
        assert_eq!(sharp.rgba[3], 255);
    }

    /// 메타데이터 범위: 없음은 패킷이 없고, 저작권만은 dc:rights만, 전체는 제목·키워드·카메라를 넣는다.
    /// JPEG APP1·PNG iTXt에 들어가고 파일은 그대로 해독된다(F4).
    #[test]
    fn metadata_scope_embeds_xmp() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("a.arw");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let photo = catalog
            .register(
                &raw,
                &photo_catalog::PhotoMetadata {
                    make: "Sony".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let info = photo_catalog::Info {
            title: "호수 & 마을".into(),
            copyright: "© 오너".into(),
            keywords: vec!["드론".into()],
            ..Default::default()
        };
        let photo = catalog.set_info(&photo.id, &info).unwrap();
        assert!(metadata_packet(&photo, MetadataScope::None).is_none());
        let copyright = metadata_packet(&photo, MetadataScope::Copyright).unwrap();
        assert!(copyright.contains("© 오너") && !copyright.contains("드론"));
        let all = metadata_packet(&photo, MetadataScope::All).unwrap();
        assert!(
            all.contains("호수 &amp; 마을")
                && all.contains("<rdf:li>드론</rdf:li>")
                && all.contains("<tiff:Make>Sony")
        );
        for format in [Format::Jpeg, Format::Png] {
            let path = dir.path().join(match format {
                Format::Jpeg => "o.jpg",
                _ => "o.png",
            });
            let pixels = Pixels {
                width: 8,
                height: 8,
                rgba: vec![128; 8 * 8 * 4],
            };
            let options = Options {
                format,
                ..Default::default()
            };
            write_with(&path, pixels, &options, Some(&all), &AtomicBool::new(false)).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("<rdf:li>드론</rdf:li>"), "{format:?}");
            if format == Format::Jpeg {
                jpeg_decoder::Decoder::new(bytes.as_slice())
                    .decode()
                    .unwrap();
            }
        }
    }

    /// 넓은 색공간 출력(G3)은 그 공간의 ICC를 넣고 sRGB 표시를 빼며, EXIF ColorSpace는 Uncalibrated다.
    #[test]
    fn wide_color_space_embeds_matching_icc() {
        let dir = tempfile::tempdir().unwrap();
        let pixels = || Pixels {
            width: 8,
            height: 8,
            rgba: [200, 60, 30, 255].repeat(64),
        };
        for space in [ColorSpace::DisplayP3, ColorSpace::AdobeRgb] {
            let options = Options {
                color_space: space,
                ..Default::default()
            };
            let jpg = dir.path().join(format!("{space:?}.jpg"));
            write(&jpg, pixels(), &options, &AtomicBool::new(false)).unwrap();
            let bytes = std::fs::read(&jpg).unwrap();
            let mut decoder = jpeg_decoder::Decoder::new(bytes.as_slice());
            decoder.decode().unwrap();
            let icc = decoder.icc_profile().unwrap();
            assert_eq!(icc, space.space().icc_profile());
            // ExifIFD의 ColorSpace(0xA001) = 0xFFFF.
            assert!(bytes.windows(8).any(|w| w == [1, 0xa0, 3, 0, 1, 0, 0, 0]));
            let at = bytes
                .windows(8)
                .position(|w| w == [1, 0xa0, 3, 0, 1, 0, 0, 0])
                .unwrap();
            assert_eq!(&bytes[at + 8..at + 10], &[0xff, 0xff]);
            // 파일의 ICC를 다시 읽으면 목표 → sRGB 행렬이 core 행렬의 역이다.
            let profile = crate::icc::parse(&icc).unwrap();
            assert!(!profile.is_srgb_like());
            let m = space.space().from_srgb();
            let back = profile.to_srgb;
            for i in 0..9 {
                let (r, c) = (i / 3, i % 3);
                let v: f64 = (0..3).map(|k| f64::from(back[r * 3 + k]) * m[k][c]).sum();
                let id = if r == c { 1.0 } else { 0.0 };
                assert!((v - id).abs() < 2e-3, "{space:?} {r}{c} {v}");
            }
            let png = dir.path().join(format!("{space:?}.png"));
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
            let decoder =
                png::Decoder::new(std::io::BufReader::new(std::fs::File::open(png).unwrap()));
            let reader = decoder.read_info().unwrap();
            assert!(reader.info().srgb.is_none());
            assert_eq!(
                reader.info().icc_profile.as_deref(),
                Some(space.space().icc_profile().as_slice())
            );
        }
        // sRGB 기본값은 이전과 같다: ICC 없이 EXIF ColorSpace = 1.
        let jpg = dir.path().join("srgb.jpg");
        write(&jpg, pixels(), &Options::default(), &AtomicBool::new(false)).unwrap();
        let bytes = std::fs::read(&jpg).unwrap();
        let mut decoder = jpeg_decoder::Decoder::new(bytes.as_slice());
        decoder.decode().unwrap();
        assert!(decoder.icc_profile().is_none());
        let at = bytes
            .windows(8)
            .position(|w| w == [1, 0xa0, 3, 0, 1, 0, 0, 0])
            .unwrap();
        assert_eq!(&bytes[at + 8..at + 10], &[1, 0]);
        // 색공간 필드가 없던 저장 옵션은 sRGB로 읽힌다.
        let old: Options = serde_json::from_str(r#"{"format":"Jpeg","quality":80}"#).unwrap();
        assert_eq!(old.color_space, ColorSpace::Srgb);
    }

    /// 가상 사본 출력 이름은 마스터와 겹치지 않는다.
    #[test]
    fn virtual_copy_exports_do_not_collide_with_master() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("a.arw");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let master = catalog
            .register(&raw, &photo_catalog::PhotoMetadata::default())
            .unwrap();
        let copy = catalog
            .create_virtual_copy(&master.id, &master.spec)
            .unwrap();
        let out = items(vec![master, copy], dir.path(), &Options::default()).unwrap();
        assert_eq!(out[0].destination.file_name().unwrap(), "a_edited.jpg");
        assert_eq!(
            out[1].destination.file_name().unwrap(),
            "a-사본1_edited.jpg"
        );
    }

    /// 동명 RAW·기존 파일 대소문자·잘못된 접미사를 출력 전에 검출한다.
    #[test]
    fn preflight_reports_collisions_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let mut photos = Vec::new();
        for folder in ["a", "b"] {
            let folder = dir.path().join(folder);
            std::fs::create_dir(&folder).unwrap();
            let raw = folder.join("한글.DNG");
            std::fs::write(&raw, b"raw").unwrap();
            photos.push(catalog.register(&raw, &Default::default()).unwrap());
        }
        let options = Options::default();
        let preview = plan(photos.clone(), dir.path(), &options).unwrap();
        assert_eq!(preview.conflicts.len(), 1);
        assert!(!preview.items[0].destination.exists());
        std::fs::write(dir.path().join("한글_EDITED.JPG"), b"owner output").unwrap();
        assert_eq!(
            plan(photos.clone(), dir.path(), &options)
                .unwrap()
                .conflicts
                .len(),
            2
        );
        assert!(
            plan(
                photos.clone(),
                dir.path(),
                &Options {
                    suffix: "../oops".into(),
                    ..options.clone()
                }
            )
            .is_err()
        );
        assert!(plan(photos, &dir.path().join("offline"), &options).is_err());
        assert_eq!(
            std::fs::read(dir.path().join("한글_EDITED.JPG")).unwrap(),
            b"owner output"
        );
    }
}
