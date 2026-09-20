//! LibRaw 백엔드 — [`RawDecoder`]의 LibRaw 구현.
//!
//! LibRaw는 **추출기로만** 사용한다. 데모자이킹·톤매핑은 전량 `photo-gpu`의 자체
//! 파이프라인이 담당하며, LibRaw의 후처리 API(`dcraw_process()` 등)는 심 헤더에
//! 노출되어 있지 않으므로 이 파일에서도 호출할 수 없다 (ADR-0003 D7, ADR-0004).
//!
//! 이 모듈은 `libraw` 피처가 켜졌을 때만 컴파일된다.

use std::ffi::{CStr, CString, c_char, c_int, c_uint};
use std::path::Path;

use photo_core::orientation::Orientation;
use photo_core::raw_frame::{
    ActiveArea, BlackLevel, BlackPattern, CfaColor, CfaPattern, ColorCalibration, RawFrame,
    RawMetadata, ThumbnailFormat, ThumbnailInfo,
};

use crate::ffi;
use crate::{DecodeError, RawDecoder, RawLayout};

/// 공개 센서 페이로드의 단일 디코딩 상한. LibRaw 임시 버퍼/RSS 상한과 구분한다.
const SENSOR_BUDGET: u64 = 384 * 1024 * 1024;

/// 헤더의 치수·채널·pitch로 보수적인 페이로드를 검사하고 불확실하거나 큰 입력을 거부한다.
fn sensor_preflight(meta: &ffi::PrRawMetadata) -> Result<u64, DecodeError> {
    if meta.raw_width == 0 || meta.raw_height == 0 || !(1..=4).contains(&meta.colors) {
        return Err(DecodeError::Corrupted);
    }
    let channels = if meta.filters != 0 || meta.colors == 1 {
        1u64
    } else {
        4
    };
    let row = u64::from(meta.raw_width)
        .checked_mul(channels * 2)
        .ok_or(DecodeError::OutOfMemory)?;
    let pitch = row.max(u64::from(meta.raw_pitch));
    if !pitch.is_multiple_of(2) {
        return Err(DecodeError::Corrupted);
    }
    let bytes = pitch
        .checked_mul(u64::from(meta.raw_height))
        .ok_or(DecodeError::OutOfMemory)?;
    if bytes > SENSOR_BUDGET {
        return Err(DecodeError::OutOfMemory);
    }
    Ok(bytes)
}

/// 심의 오류 코드를 [`DecodeError`]로 변환한다.
fn map_error(code: i32) -> DecodeError {
    match code {
        ffi::PR_ERR_UNREADABLE => DecodeError::Unreadable,
        ffi::PR_ERR_UNSUPPORTED_FORMAT => DecodeError::UnsupportedFormat,
        ffi::PR_ERR_UNSUPPORTED_CAMERA => DecodeError::UnsupportedCamera,
        ffi::PR_ERR_CORRUPTED => DecodeError::Corrupted,
        ffi::PR_ERR_OUT_OF_MEMORY => DecodeError::OutOfMemory,
        ffi::PR_ERR_NO_THUMBNAIL => DecodeError::NoThumbnail,
        ffi::PR_ERR_INTERNAL => DecodeError::Internal,
        // 심이 정의하지 않은 코드가 오면 내부 오류로 취급한다.
        _ => DecodeError::Internal,
    }
}

/// 블랙 레벨을 고른다 — DNG는 전용 필드를 우선한다.
///
/// # 왜 분기가 필요한가
///
/// DNG 파일은 레벨 정보를 일반 필드가 아니라 DNG 전용 구조체에 담는다. 실측 결과
/// Leica SL2와 DJI FC6310의 DNG는 `color.black`이 0으로 보고되지만 실제 센서값의
/// 바닥은 각각 494와 3296이었다. 0을 그대로 쓰면 차감이 일어나지 않아 검은 부분이
/// 들리고 대비가 무너진다.
///
/// 실제 값은 세 곳 중 하나에 있으며, 구체적인 것부터 순서대로 찾는다.
///
/// 1. `cblack[4]`x`cblack[5]` 2D 패턴 — 있으면 스칼라를 대신한다
/// 2. DNG 전용 필드 (`dng_levels`)
/// 3. 일반 스칼라 필드 (`black`, `cblack[0..4]`)
///
/// 값이 없는 것과 0인 것을 구분할 수 없으므로, 있는 정보 중 더 구체적인 쪽을 택하는
/// 것이 최선이다.
fn black_level_of(meta: &ffi::PrRawMetadata) -> BlackLevel {
    // 1순위: 2D 블랙 패턴. 있으면 스칼라 값을 대신한다.
    //
    // 실측 결과 Leica SL2와 DJI FC6310의 DNG는 스칼라 블랙이 0이면서 2x2 패턴에
    // 511과 3198을 담고 있었다. 패턴을 무시하면 차감이 전혀 일어나지 않는다.
    let pattern = black_pattern_of(meta);
    if pattern.is_some() {
        return BlackLevel {
            global: meta.black,
            per_channel: meta.cblack,
            pattern,
        };
    }

    // 2순위: DNG 전용 필드. 파일에 따라 여기에만 값이 있는 경우가 있다.
    let dng_has_value =
        meta.is_dng != 0 && (meta.dng_black != 0 || meta.dng_cblack.iter().any(|v| *v != 0));
    if dng_has_value {
        return BlackLevel::uniform(meta.dng_black, meta.dng_cblack);
    }

    // 3순위: 일반 스칼라 필드.
    BlackLevel::uniform(meta.black, meta.cblack)
}

/// 2D 블랙 패턴을 중립 모델로 옮긴다.
///
/// 패턴이 없거나, 담을 수 없을 만큼 커서 심이 잘라낸 경우 `None`을 반환한다.
/// 잘린 패턴을 부분적으로 쓰면 잘못된 값을 차감하게 되므로, 그 경우에는 패턴이
/// 없는 것으로 취급해 스칼라 경로로 되돌린다.
fn black_pattern_of(meta: &ffi::PrRawMetadata) -> Option<BlackPattern> {
    if meta.black_pattern_truncated != 0 {
        return None;
    }
    let count = (meta.black_pattern_rows as usize).checked_mul(meta.black_pattern_cols as usize)?;
    if count == 0 || count > meta.black_pattern.len() {
        return None;
    }

    let values: Vec<u32> = meta.black_pattern[..count].to_vec();
    // 값이 전부 0인 패턴은 정보가 없는 것과 같다. 스칼라 경로가 더 나은 값을
    // 가지고 있을 수 있으므로 패턴으로 취급하지 않는다.
    if values.iter().all(|v| *v == 0) {
        return None;
    }
    BlackPattern::new(meta.black_pattern_rows, meta.black_pattern_cols, values)
}

/// 화이트 레벨을 고른다 — DNG는 전용 필드를 우선한다.
///
/// DNG의 화이트 레벨은 채널별로 다를 수 있다. 중립 모델은 아직 단일 값만 다루므로
/// 채널 최댓값을 쓴다. 채널별로 다른 포화값을 구분해야 할 필요가 실제로 드러나면
/// 그때 모델을 확장한다 — 지금 추측으로 넓히지 않는다.
fn white_level_of(meta: &ffi::PrRawMetadata) -> u32 {
    if meta.is_dng != 0 {
        let dng_max = meta.dng_whitelevel.iter().copied().max().unwrap_or(0);
        if dng_max > 0 {
            return dng_max;
        }
    }
    meta.maximum
}

/// 심의 레이아웃 코드를 [`RawLayout`]으로 옮긴다.
fn map_layout(code: i32) -> RawLayout {
    match code {
        ffi::PR_LAYOUT_BAYER16 => RawLayout::Cfa16,
        ffi::PR_LAYOUT_COLOR3_16 => RawLayout::Color3x16,
        ffi::PR_LAYOUT_COLOR4_16 => RawLayout::Color4x16,
        ffi::PR_LAYOUT_FLOAT => RawLayout::Float,
        ffi::PR_LAYOUT_FLOAT3 => RawLayout::Float3,
        ffi::PR_LAYOUT_FLOAT4 => RawLayout::Float4,
        ffi::PR_LAYOUT_NONE => RawLayout::None,
        _ => RawLayout::None,
    }
}

/// LibRaw의 썸네일 형식 코드를 중립 모델의 [`ThumbnailFormat`]으로 옮긴다.
///
/// 실제 바이트의 매직 넘버가 있으면 그것을 우선한다. 실측 결과 LibRaw의 형식 보고와
/// 실제 데이터가 어긋나는 경우가 있었기 때문이다 — Canon EOS R5 Mark II의 CR3는
/// 제한된 최상위 박스에서 실제 HEVC 설정 레코드를 확인한다. 컨테이너 이름만으로 추정하지 않는다.
fn contains_hevc_config(bytes: &[u8]) -> bool {
    let mut offset = 0usize;
    for _ in 0..32 {
        let Some(header) = bytes.get(offset..offset.saturating_add(8)) else {
            return false;
        };
        let size = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        let Some(end) = offset.checked_add(size) else {
            return false;
        };
        if size < 8 || end > bytes.len() || offset > 65536 {
            return false;
        }
        if &header[4..] == b"hvcC" {
            return size >= 31 && bytes[offset + 8] == 1;
        }
        offset = end;
    }
    false
}

/// 목록에서 JPEG으로 보고되었으나 실제로는 JPEG이 아니었다(ADR-0004 §4).
fn to_thumbnail_format(libraw_format: i32, bytes: &[u8]) -> ThumbnailFormat {
    // 1순위: 실제 바이트에서 판별한다. 보고보다 데이터가 믿을 만하다.
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return ThumbnailFormat::Jpeg;
    }
    // ISO BMFF 계열 컨테이너(HEIF/HEVC)는 4바이트 크기 뒤에 박스 타입이 온다.
    // CR3의 프리뷰가 이 형태로 나온다.
    if bytes.len() >= 8 && bytes[..4] != [0xFF, 0xD8, 0xFF, 0xE0][..4] {
        let box_type = &bytes[4..8];
        if matches!(box_type, b"ftyp" | b"CISZ" | b"CMT1" | b"CNCV") {
            return if contains_hevc_config(bytes) {
                ThumbnailFormat::H265
            } else {
                ThumbnailFormat::Unknown
            };
        }
    }

    // 2순위: LibRaw의 형식 보고.
    match libraw_format {
        ffi::PR_THUMBNAIL_JPEG => ThumbnailFormat::Jpeg,
        ffi::PR_THUMBNAIL_BITMAP | ffi::PR_THUMBNAIL_BITMAP16 => ThumbnailFormat::Bitmap,
        ffi::PR_THUMBNAIL_H265 => ThumbnailFormat::H265,
        ffi::PR_THUMBNAIL_JPEGXL => ThumbnailFormat::JpegXl,
        ffi::PR_THUMBNAIL_UNKNOWN => ThumbnailFormat::Unknown,
        // LibRaw가 새 형식을 추가해도 판별 불가로 안전하게 떨어지게 한다.
        _ => ThumbnailFormat::Unknown,
    }
}

/// 고정 크기 C 문자 배열을 Rust `String`으로 변환한다.
///
/// 널 종료를 신뢰하지 않고 배열 끝까지를 상한으로 삼는다. 또한 LibRaw가 돌려주는
/// 문자열에 비UTF-8 바이트가 섞여 있을 수 있으므로 손실 변환을 사용한다 — 카메라
/// 모델명 때문에 파일 열기가 실패하는 것은 받아들일 수 없다.
fn c_array_to_string(bytes: &[c_char]) -> String {
    let raw: Vec<u8> = bytes
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&raw).into_owned()
}

/// LibRaw의 `filters` 비트 코드와 `cdesc`를 [`CfaPattern`]으로 변환한다.
///
/// `filters`는 dcraw에서 유래한 인코딩으로, 2비트씩 묶어 4x2 블록의 채널 인덱스를
/// 담는다. 이 인코딩은 디코더 고유의 표현이므로 중립 모델로 들어가지 않도록 여기서
/// 흡수한다.
///
/// `cdesc`는 채널 인덱스가 어떤 색인지 알려주는 문자열이다(예: `"RGBG"`).
fn to_cfa_pattern(filters: u32, cdesc: &str, xtrans: &[u8; 36], colors: i32) -> CfaPattern {
    /// `cdesc` 문자 하나를 색으로 해석한다.
    fn color_of(cdesc: &str, index: usize) -> CfaColor {
        match cdesc.as_bytes().get(index).copied() {
            Some(b'R') => CfaColor::Red,
            Some(b'G') => CfaColor::Green,
            Some(b'B') => CfaColor::Blue,
            Some(b'E') => CfaColor::Emerald,
            // 알 수 없는 기술자는 녹색으로 둔다. 채널 수가 맞지 않는 희귀 파일에서
            // 패닉을 내는 대신 데모자이킹이 어색해지는 쪽을 택한다.
            _ => CfaColor::Green,
        }
    }

    /// dcraw 규약에 따라 (row, col) 위치의 채널 인덱스를 구한다.
    fn channel_at(filters: u32, row: u32, col: u32) -> usize {
        let shift = (((row << 1) & 14) + (col & 1)) << 1;
        ((filters >> shift) & 3) as usize
    }

    if filters == ffi::PR_FILTERS_XTRANS {
        let mut pattern = [CfaColor::Green; 36];
        for (i, slot) in pattern.iter_mut().enumerate() {
            *slot = color_of(cdesc, xtrans[i] as usize);
        }
        return CfaPattern::XTrans(pattern);
    }

    if filters == 0 {
        // 필터가 없다. 채널이 하나면 흑백 센서, 여러 개면 이미 색 분리된 데이터다
        // (Foveon, linear DNG).
        return if colors <= 1 {
            CfaPattern::Monochrome
        } else {
            CfaPattern::NoCfa
        };
    }

    CfaPattern::Bayer([
        color_of(cdesc, channel_at(filters, 0, 0)),
        color_of(cdesc, channel_at(filters, 0, 1)),
        color_of(cdesc, channel_at(filters, 1, 0)),
        color_of(cdesc, channel_at(filters, 1, 1)),
    ])
}

/// 파일에 담긴 임베디드 썸네일 목록의 한 항목.
///
/// 카메라는 크기가 다른 썸네일을 여러 개 넣어 두는 경우가 많다. 어떤 것을 쓸지
/// 고르려면 목록을 볼 수 있어야 한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbnailEntry {
    /// 목록 내 인덱스. 언팩할 항목을 지정할 때 쓴다.
    pub index: i32,
    /// JPEG 형식인지 여부. 참이면 별도 디코딩 없이 그리드에 넘길 수 있다.
    pub is_jpeg: bool,
    /// 썸네일 폭.
    pub width: u32,
    /// 썸네일 높이.
    pub height: u32,
    /// 바이트 길이.
    pub byte_len: u32,
}

/// 열려 있는 RAW 파일.
///
/// 핸들 소유권을 가지며 `Drop`에서 해제한다. `Send`는 구현하지 않는다 — LibRaw
/// 인스턴스를 스레드 간에 옮기는 것이 안전하다는 보장을 아직 확인하지 않았고,
/// 확인되지 않은 안전성을 가정하지 않는다.
pub struct LibRawFile {
    handle: *mut ffi::PrProcessor,
}

impl std::fmt::Debug for LibRawFile {
    /// 핸들 주소는 진단에 도움이 되지 않으므로 열려 있다는 사실만 표시한다.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LibRawFile(open)")
    }
}

impl LibRawFile {
    /// RAW 파일을 열고 메타데이터를 파싱한다.
    ///
    /// 센서 데이터는 이 단계에서 읽지 않는다. 라이브러리 그리드처럼 메타데이터만
    /// 필요한 경로가 수만 장을 저렴하게 처리할 수 있어야 하기 때문이다.
    pub fn open(path: &Path) -> Result<Self, DecodeError> {
        // 존재 여부를 먼저 확인한다.
        //
        // LibRaw에 없는 경로를 넘기면 파서를 거치며 데이터 오류로 보고되는 경우가
        // 있어(실측: X3F 지원을 켠 빌드에서 `Corrupted` 반환), 사용자에게 "파일이
        // 손상되었습니다"라는 잘못된 메시지가 나간다. 파일 부재는 손상이 아니므로
        // 여기서 확정적으로 구분한다.
        //
        // 부재와 "있지만 파일이 아님"도 나눈다. 앞은 경로를 고치거나 파일을 받아야
        // 하는 상황이고 뒤는 그렇지 않아, 사용자가 취할 다음 행동이 갈린다.
        if !path.exists() {
            return Err(DecodeError::NotFound);
        }
        if !path.is_file() {
            return Err(DecodeError::Unreadable);
        }

        // 경로에 널 바이트가 있으면 C 문자열로 만들 수 없다. 파일 시스템이 허용하지
        // 않는 값이므로 읽을 수 없는 경로로 취급한다.
        let c_path = CString::new(path.as_os_str().as_encoded_bytes())
            .map_err(|_| DecodeError::Unreadable)?;

        let mut err: i32 = 0;
        // SAFETY: c_path는 널 종료된 유효한 문자열이고, err는 유효한 쓰기 가능 포인터다.
        // 심은 실패 시 널을 반환하고 err를 채우는 것을 계약으로 한다.
        let handle = unsafe { ffi::pr_open(c_path.as_ptr(), &mut err) };

        if handle.is_null() {
            return Err(map_error(err));
        }
        Ok(Self { handle })
    }

    /// 파싱된 메타데이터를 중립 모델로 변환해 반환한다.
    ///
    /// # 캘리브레이션 값의 시점 의존성
    ///
    /// **`unpack()` 이전에 호출하면 블랙 레벨이 0으로 보고될 수 있다.** 실측 결과
    /// Canon CR3에서 `open_file()` 직후에는 `color.black`과 `color.cblack`이 모두
    /// 0이었고, `unpack()` 이후에 실제 값이 채워졌다. LibRaw가 언팩 과정에서
    /// 카메라별 블랙 레벨 보정을 확정하기 때문이다.
    ///
    /// 따라서 용도를 나누어 쓴다.
    ///
    /// - **그리드/카탈로그**: 언팩 없이 호출한다. 카메라·치수·CFA·썸네일 정보는
    ///   이 시점에 이미 정확하며, 수만 장을 저렴하게 훑을 수 있다.
    /// - **현상**: [`RawDecoder::unpack`]이 반환하는 프레임의 메타데이터를 쓴다.
    ///   그 구현은 언팩 후에 메타데이터를 읽어 캘리브레이션이 확정된 값을 담는다.
    pub fn metadata(&self) -> Result<RawMetadata, DecodeError> {
        // MaybeUninit을 쓰지 않고 0으로 초기화하는 이유는, 심이 memset 후 채우는
        // 것을 계약으로 하고 있어 부분 초기화 상태가 발생하지 않기 때문이다.
        let mut meta: ffi::PrRawMetadata = unsafe { std::mem::zeroed() };

        // SAFETY: handle은 open()이 성공해 얻은 유효한 핸들이며, meta는 유효한
        // 쓰기 가능 포인터다.
        let rc = unsafe { ffi::pr_metadata(self.handle, &mut meta) };
        if rc != ffi::PR_OK {
            return Err(map_error(rc));
        }

        let cdesc = c_array_to_string(&meta.cdesc);
        let cfa = to_cfa_pattern(meta.filters, &cdesc, &meta.xtrans, meta.colors);

        // 유효 영역이 0으로 보고되는 파일이 있다. 그 경우 센서 전체를 유효 영역으로
        // 간주한다 — 아무것도 보여주지 못하는 것보다 낫다.
        let (active_w, active_h) = if meta.width == 0 || meta.height == 0 {
            (meta.raw_width, meta.raw_height)
        } else {
            (meta.width, meta.height)
        };

        // 언팩 전이라 실제 바이트가 없다. LibRaw의 형식 보고만으로 판단하며,
        // 확정값은 [`Self::thumbnail`]이 돌려주는 쪽을 써야 한다.
        let thumbnail = if meta.thumb_length > 0 {
            Some(ThumbnailInfo {
                width: meta.thumb_width,
                height: meta.thumb_height,
                byte_len: meta.thumb_length,
                format: to_thumbnail_format(meta.thumb_format, &[]),
            })
        } else {
            None
        };

        // 본 이미지 방향. 썸네일의 `tflip`과는 별개이며, 이것을 읽지 않으면 세로로
        // 촬영한 사진이 전부 90도 누워 나온다.
        // SAFETY: handle은 유효한 핸들이다. 언팩 여부와 무관하게 호출할 수 있다.
        let flip = unsafe { ffi::pr_flip(self.handle) };

        Ok(RawMetadata {
            make: c_array_to_string(&meta.make),
            model: c_array_to_string(&meta.model),
            orientation: Orientation::from_libraw_flip(flip),
            sensor_width: meta.raw_width,
            sensor_height: meta.raw_height,
            active_area: ActiveArea {
                left: meta.left_margin,
                top: meta.top_margin,
                width: active_w,
                height: active_h,
            },
            cfa,
            // colors는 이론상 음수가 될 수 없으나 c_int이므로 방어적으로 클램프한다.
            colors: meta.colors.clamp(0, 255) as u8,
            black_level: black_level_of(&meta),
            white_level: white_level_of(&meta),
            color: ColorCalibration {
                white_balance_applied: meta.white_balance_applied != 0,
                camera_multipliers: meta.cam_mul,
                reference_multipliers: meta.pre_mul,
                rgb_from_camera: meta.rgb_cam,
            },
            thumbnail,
        })
    }

    /// 촬영 값을 언팩 없이 읽고 원문 시각을 보존한다. LibRaw timestamp를 UTC로 해석하지 않는다.
    pub fn capture_metadata(&self) -> Result<photo_core::capture::CaptureMetadata, DecodeError> {
        // SAFETY: C 심은 전체 구조체를 초기화하고 현재 핸들의 값을 복사한다.
        let mut metadata: ffi::PrRawMetadata = unsafe { std::mem::zeroed() };
        // SAFETY: self.handle은 열려 있고 metadata는 구조체 크기만큼 쓰기 가능하다.
        let result = unsafe { ffi::pr_metadata(self.handle, &mut metadata) };
        if result != ffi::PR_OK {
            return Err(map_error(result));
        }
        let original = c_array_to_string(&metadata.datetime_original);
        let offset = c_array_to_string(&metadata.offset_original);
        let time = photo_core::capture::CaptureTime::from_exif(
            (metadata.capture_flags & 1 != 0).then_some(original.as_str()),
            (metadata.capture_flags & 2 != 0).then_some(offset.as_str()),
            metadata.capture_flags,
        );
        Ok(photo_core::capture::CaptureMetadata::from_reported(
            [
                metadata.iso_speed,
                metadata.shutter_seconds,
                metadata.aperture,
                metadata.focal_length_mm,
            ],
            &c_array_to_string(&metadata.lens),
            time,
        ))
    }

    /// 임베디드 썸네일을 꺼내 바이트와 확정된 정보를 함께 반환한다.
    ///
    /// 그리드 표시 전용이다. 풀 디코딩을 하지 않으므로 수만 장의 그리드를 빠르게
    /// 채울 수 있다.
    ///
    /// # 왜 정보를 다시 반환하는가
    ///
    /// [`RawMetadata::thumbnail`]의 값은 `unpack_thumb()` **이전**에 읽은 것으로,
    /// 치수와 형식이 아직 확정되지 않았을 수 있다. 실측 결과 Canon CR3에서
    /// 언팩 전에는 `0 x 0`, 형식 미상으로 보고되었다. 이 메서드가 돌려주는
    /// [`ThumbnailInfo`]는 언팩 후의 값이므로 이쪽을 신뢰해야 한다.
    pub fn thumbnail(&mut self) -> Result<(Vec<u8>, ThumbnailInfo), DecodeError> {
        // 큰 것부터 차례로 꺼내 보며 **실제로 그리드에 쓸 수 있는** 항목을 찾는다.
        //
        // 목록의 형식 보고만 믿고 하나만 시도하면 실패한다. 실측 결과 Canon EOS R5
        // Mark II의 CR3는 가장 큰 항목(1620x1080)을 JPEG으로 보고하지만 실제로는
        // HEVC 설정을 담은 컨테이너였고, 그리드는 그 바이트를 그릴 수 없다. 반면 같은 파일의
        // 작은 항목은 진짜 JPEG일 수 있다. 그래서 크기 순으로 시도하되 판정은
        // 언팩된 실제 바이트로 한다.
        let mut candidates = self.thumbnail_list();
        candidates.retain(|e| e.byte_len > 0);
        candidates.sort_by_key(|e| std::cmp::Reverse(u64::from(e.width) * u64::from(e.height)));

        let mut fallback: Option<(Vec<u8>, ThumbnailInfo)> = None;

        for entry in &candidates {
            // SAFETY: handle은 유효하고 index는 목록 범위 안이다.
            let rc = unsafe { ffi::pr_unpack_thumb_at(self.handle, entry.index) };
            if rc != ffi::PR_OK {
                continue;
            }
            let Ok(bytes) = self.thumb_bytes_after_unpack() else {
                continue;
            };
            let info = self.thumb_info(&bytes)?;

            if info.is_usable_for_grid() {
                return Ok((bytes, info));
            }
            // 쓸 수 없는 형식이라도 가장 큰 것 하나는 보관한다. 호출 측이 형식을 보고
            // 별도 경로로 처리할 수 있어야 하며, 아무것도 못 돌려주는 것보다 낫다.
            if fallback.is_none() {
                fallback = Some((bytes, info));
            }
        }

        if let Some(result) = fallback {
            return Ok(result);
        }

        // 목록을 제공하지 않는 형식이면 LibRaw의 기본 선택을 따른다.
        let bytes = self.thumbnail_bytes()?;
        let info = self.thumb_info(&bytes)?;
        Ok((bytes, info))
    }

    /// 언팩된 썸네일 바이트를 근거로 확정 정보를 만든다.
    fn thumb_info(&self, bytes: &[u8]) -> Result<ThumbnailInfo, DecodeError> {
        let mut meta: ffi::PrRawMetadata = unsafe { std::mem::zeroed() };
        // SAFETY: handle은 유효하고 meta는 유효한 쓰기 가능 포인터다.
        let rc = unsafe { ffi::pr_metadata(self.handle, &mut meta) };
        if rc != ffi::PR_OK {
            return Err(map_error(rc));
        }
        Ok(ThumbnailInfo {
            width: meta.thumb_width,
            height: meta.thumb_height,
            byte_len: bytes.len() as u32,
            format: to_thumbnail_format(meta.thumb_format, bytes),
        })
    }

    /// 마지막 언팩 결과의 데이터 레이아웃을 조회한다.
    ///
    /// 언팩 전에는 [`RawLayout::None`]이다. 진단과 카메라 호환성 매트릭스 작성에
    /// 쓴다.
    pub fn raw_layout(&self) -> RawLayout {
        // SAFETY: handle은 유효한 핸들이며, 심이 언팩 전 상태를 스스로 검사한다.
        map_layout(unsafe { ffi::pr_raw_layout(self.handle) })
    }

    /// 목표 폭에 알맞은 프리뷰를 고르는 정렬 기준.
    ///
    /// **가장 큰 것을 고르는 것은 빠른 표시에 반대다.** 실측에서 Sony α1은 썸네일 3개를
    /// 담고 있는데 가장 큰 것이 8640x5760 / 9.7MB이고 그 아래가 1616x1080 / 484KB다.
    /// 프리뷰 목표가 1600px이므로 후자로 충분하며 **20배 작다.**
    ///
    /// 그래서 목표 폭을 덮는 가장 작은 것을 고른다. 없으면 있는 것 중 가장 큰 것을
    /// 쓴다 — 목표보다 작아도 즉시 보여줄 수 있는 편이 아무것도 없는 것보다 낫다.
    fn preview_sort_key(entry: &ThumbnailEntry, target_width: u32) -> (u8, u64) {
        let area = u64::from(entry.width) * u64::from(entry.height);
        if entry.width >= target_width {
            // 1순위: 목표를 덮는 것 중 작은 순.
            (0, area)
        } else {
            // 2순위: 목표에 못 미치는 것 중 큰 순.
            (1, u64::MAX - area)
        }
    }

    /// 목표 폭에 알맞은 임베디드 프리뷰를 꺼낸다.
    ///
    /// [`Self::thumbnail`]과 다른 점은 **선택 기준**뿐이다. 그쪽은 가장 큰 것을 골라
    /// 그리드 화질을 우선하고, 이쪽은 목표 폭을 덮는 가장 작은 것을 골라 **속도를**
    /// 우선한다.
    ///
    /// 형식 판정은 언팩된 실제 바이트로 한다 — 목록의 보고만 믿으면 실패한다. 실측에서
    /// Canon EOS R5 Mark II의 CR3는 가장 큰 항목을 JPEG으로 보고하지만 실제로는 H.265
    /// 컨테이너였다.
    ///
    /// 쓸 수 있는 프리뷰가 없으면 마지막으로 얻은 것을 그대로 돌려준다. 호출 측이
    /// [`ThumbnailInfo::is_usable_for_grid`]로 확인해 센서에서 직접 만드는 경로로
    /// 넘어가야 한다.
    pub fn preview_for_width(
        &mut self,
        target_width: u32,
    ) -> Result<(Vec<u8>, ThumbnailInfo), DecodeError> {
        let mut candidates = self.thumbnail_list();
        candidates.retain(|e| e.byte_len > 0);
        candidates.sort_by_key(|e| Self::preview_sort_key(e, target_width));

        let mut fallback: Option<(Vec<u8>, ThumbnailInfo)> = None;
        for entry in &candidates {
            // SAFETY: handle은 유효하고 index는 목록 범위 안이다.
            let rc = unsafe { ffi::pr_unpack_thumb_at(self.handle, entry.index) };
            if rc != ffi::PR_OK {
                continue;
            }
            let Ok(bytes) = self.thumb_bytes_after_unpack() else {
                continue;
            };
            let info = self.thumb_info(&bytes)?;
            if info.is_usable_for_grid() {
                return Ok((bytes, info));
            }
            if fallback.is_none() {
                fallback = Some((bytes, info));
            }
        }

        if let Some(result) = fallback {
            return Ok(result);
        }

        // 목록을 제공하지 않는 형식이면 LibRaw의 기본 선택을 따른다.
        let bytes = self.thumbnail_bytes()?;
        let info = self.thumb_info(&bytes)?;
        Ok((bytes, info))
    }

    /// 파일에 담긴 썸네일 목록을 조회한다.
    ///
    /// 목록을 제공하지 않는 형식이면 빈 벡터를 반환한다.
    pub fn thumbnail_list(&self) -> Vec<ThumbnailEntry> {
        // SAFETY: handle은 유효한 핸들이다.
        let count = unsafe { ffi::pr_thumb_count(self.handle) };
        if count <= 0 {
            return Vec::new();
        }

        let mut entries = Vec::with_capacity(count as usize);
        for index in 0..count {
            let mut item = ffi::PrThumbItem::default();
            // SAFETY: index가 [0, count) 범위이고 item은 유효한 쓰기 대상이다.
            let rc = unsafe { ffi::pr_thumb_item_at(self.handle, index, &mut item) };
            if rc != ffi::PR_OK {
                continue;
            }
            entries.push(ThumbnailEntry {
                index,
                is_jpeg: item.format == ffi::PR_THUMB_FORMAT_JPEG,
                width: item.width,
                height: item.height,
                byte_len: item.length,
            });
        }
        entries
    }

    /// 언팩된 썸네일 바이트를 복사한다. 언팩이 선행되어야 한다.
    fn thumb_bytes_after_unpack(&self) -> Result<Vec<u8>, DecodeError> {
        let mut len: c_uint = 0;
        let mut format: c_int = 0;
        // SAFETY: 언팩이 성공한 뒤 호출되므로 버퍼가 유효하다.
        let ptr = unsafe { ffi::pr_thumb_data(self.handle, &mut len, &mut format) };
        if ptr.is_null() || len == 0 {
            return Err(DecodeError::NoThumbnail);
        }
        // SAFETY: 심이 ptr과 len의 유효성을 보장한다.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        Ok(bytes.to_vec())
    }

    /// 임베디드 썸네일 바이트만 복사해 반환한다.
    ///
    /// 치수와 형식까지 필요하면 [`Self::thumbnail`]을 쓴다.
    pub fn thumbnail_bytes(&mut self) -> Result<Vec<u8>, DecodeError> {
        // SAFETY: handle은 유효한 핸들이다.
        let rc = unsafe { ffi::pr_unpack_thumb(self.handle) };
        if rc != ffi::PR_OK {
            return Err(map_error(rc));
        }

        let mut len: c_uint = 0;
        let mut format: c_int = 0;
        // SAFETY: unpack_thumb이 성공했으므로 버퍼가 유효하다. 반환 포인터는
        // 핸들이 살아 있는 동안 유효하며, 아래에서 즉시 복사한다.
        let ptr = unsafe { ffi::pr_thumb_data(self.handle, &mut len, &mut format) };
        if ptr.is_null() || len == 0 {
            return Err(DecodeError::NoThumbnail);
        }

        // SAFETY: 심이 ptr과 len의 유효성을 보장한다.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        Ok(bytes.to_vec())
    }
}

impl Drop for LibRawFile {
    /// LibRaw 핸들과 내부 버퍼를 해제한다.
    fn drop(&mut self) {
        // SAFETY: handle은 pr_open이 반환한 값이며 아직 해제되지 않았다.
        // 이 타입이 핸들의 유일한 소유자이므로 이중 해제가 발생할 수 없다.
        unsafe { ffi::pr_close(self.handle) };
    }
}

impl LibRawFile {
    /// 이미 색이 분리된 다채널 버퍼로 프레임을 만든다.
    ///
    /// `pr_raw_image()`가 NULL을 주는 경우 중 **처리 가능한** 경로다. 코퍼스에서
    /// Apple linear DNG가 4채널, Sigma Foveon이 3채널로 디코딩된다
    /// ([camera-matrix.md §3.3](../../../docs/validation/camera-matrix.md)).
    ///
    /// 처리할 수 없는 레이아웃이면 어떤 레이아웃이었는지 담아 오류를 낸다. **"미지원"과
    /// "별도 경로 필요"를 구분하는 것이 중요하다** — 전자는 포기이고 후자는 할 일이다.
    fn unpack_color_image(&mut self, metadata: RawMetadata) -> Result<RawFrame, DecodeError> {
        let mut len: c_uint = 0;
        let mut channels: c_int = 0;
        // SAFETY: handle은 유효하고 언팩이 성공한 상태다.
        let ptr = unsafe { ffi::pr_color_image(self.handle, &mut len, &mut channels) };
        if ptr.is_null() || len == 0 || channels <= 0 {
            // SAFETY: 같은 조건.
            let layout = map_layout(unsafe { ffi::pr_raw_layout(self.handle) });
            return Err(DecodeError::UnsupportedLayout(layout));
        }
        let channels = channels as u32;

        // SAFETY: 심이 ptr과 len의 유효성을 보장한다. len은 심에서
        // `raw_width * raw_height * channels`로 계산되므로 할당 범위 안이다.
        let pixels = unsafe { std::slice::from_raw_parts(ptr, len as usize) };

        let height = metadata.sensor_height as usize;
        if height == 0 || !(len as usize).is_multiple_of(height) {
            return Err(DecodeError::Corrupted);
        }
        let stride = (len as usize / height) as u32;

        // 여기서도 센서 데이터를 한 번 복사한다. 무복사 경로는 D4 과제다.
        if std::mem::size_of_val(pixels) as u64 > SENSOR_BUDGET {
            return Err(DecodeError::OutOfMemory);
        }
        RawFrame::new_interleaved(metadata, pixels.to_vec(), stride, channels)
            .map_err(|_| DecodeError::Corrupted)
    }
}

impl RawDecoder for LibRawFile {
    /// 센서 예산을 unpack 전에 확인하고 캘리브레이션은 unpack 후 확정한다.
    fn unpack(&mut self) -> Result<RawFrame, DecodeError> {
        // SAFETY: 유효한 핸들과 전체 크기의 쓰기 가능한 구조체를 전달한다.
        let mut header: ffi::PrRawMetadata = unsafe { std::mem::zeroed() };
        let rc = unsafe { ffi::pr_metadata(self.handle, &mut header) };
        if rc != ffi::PR_OK {
            return Err(map_error(rc));
        }
        sensor_preflight(&header)?;
        // SAFETY: handle은 유효한 핸들이다.
        let rc = unsafe { ffi::pr_unpack(self.handle) };
        if rc != ffi::PR_OK {
            return Err(map_error(rc));
        }

        // 메타데이터를 **언팩 이후에** 읽는 것이 중요하다. 블랙 레벨 등 캘리브레이션
        // 값은 LibRaw가 언팩 과정에서 확정하므로, 언팩 전에 읽으면 0이 담긴다
        // (실측: Canon CR3에서 open 직후 black=0, cblack=[0,0,0,0]).
        let metadata = self.metadata()?;

        let mut len: c_uint = 0;
        // SAFETY: unpack이 성공했으므로 버퍼가 유효하다.
        let ptr = unsafe { ffi::pr_raw_image(self.handle, &mut len) };
        if ptr.is_null() || len == 0 {
            // 단일 채널 CFA가 아니다. 이미 색이 분리된 데이터일 수 있으므로 그 경로를
            // 먼저 시도한다 — Foveon(3채널)과 linear DNG(4채널)가 여기에 해당한다.
            return self.unpack_color_image(metadata);
        }

        // SAFETY: 심이 ptr과 len의 유효성을 보장한다.
        if u64::from(len) * 2 > SENSOR_BUDGET {
            return Err(DecodeError::OutOfMemory);
        }
        let sensor = unsafe { std::slice::from_raw_parts(ptr, len as usize) };

        // stride는 바이트 단위 pitch를 u16 개수로 환산한 값이다. 높이로 나누어
        // 역산하는 대신 실제 버퍼 길이에서 구해, pitch 보고가 어긋난 파일에서도
        // 일관성을 유지한다.
        let height = metadata.sensor_height as usize;
        if height == 0 || !(len as usize).is_multiple_of(height) {
            return Err(DecodeError::Corrupted);
        }
        let stride = (len as usize / height) as u32;

        // 여기서 센서 데이터를 복사한다. 60MP × 2바이트 ≈ 120MB이므로 무료가 아니다.
        // Phase 0에서는 정확성을 우선하고, GPU에 직접 업로드하는 무복사 경로는
        // W4~W5의 최적화 과제로 남긴다.
        RawFrame::new(metadata, sensor.to_vec(), stride).map_err(|_| DecodeError::Corrupted)
    }
}

/// 링크된 LibRaw의 빌드 정보.
///
/// 라이선스 준수 검증(ADR-0003 D5)과 진단에 쓴다. 문서가 아니라 실제 링크된
/// 바이너리에서 값을 읽는다는 점이 중요하다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildInfo {
    /// LibRaw 버전 문자열.
    pub version: String,
    /// `LibRaw::capabilities()` 비트마스크.
    pub capabilities: u32,
    /// 지원 카메라 모델 수.
    pub camera_count: i32,
}

/// LibRaw `capabilities()` 비트 — RawSpeed v1 (LGPL-2.1).
pub const CAP_RAWSPEED: u32 = 1;
/// LibRaw `capabilities()` 비트 — Adobe DNG SDK.
pub const CAP_DNGSDK: u32 = 1 << 1;
/// LibRaw `capabilities()` 비트 — GoPro GPR SDK.
pub const CAP_GPRSDK: u32 = 1 << 2;
/// LibRaw `capabilities()` 비트 — zlib.
pub const CAP_ZLIB: u32 = 1 << 6;
/// LibRaw `capabilities()` 비트 — libjpeg.
pub const CAP_JPEG: u32 = 1 << 7;
/// LibRaw `capabilities()` 비트 — RawSpeed v3 (LGPL-2.1).
pub const CAP_RAWSPEED3: u32 = 1 << 8;
/// LibRaw `capabilities()` 비트 — RawSpeed 관련 부가 기능.
pub const CAP_RAWSPEED_BITS: u32 = 1 << 9;

/// 활성화되면 라이선스 상태가 바뀌는 컴포넌트 비트 마스크 (ADR-0003 D5).
pub const CAP_LICENSE_FORBIDDEN: u32 =
    CAP_RAWSPEED | CAP_RAWSPEED3 | CAP_RAWSPEED_BITS | CAP_DNGSDK | CAP_GPRSDK;

impl BuildInfo {
    /// 링크된 LibRaw에서 빌드 정보를 읽는다.
    pub fn query() -> Self {
        // SAFETY: 세 함수 모두 인자가 없고 정적 데이터를 반환한다.
        // pr_libraw_version은 LibRaw의 정적 문자열을 돌려주므로 항상 유효하다.
        let version = unsafe {
            let ptr: *const c_char = ffi::pr_libraw_version();
            if ptr.is_null() {
                String::new()
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        };

        Self {
            version,
            // SAFETY: 인자 없는 순수 조회 함수다.
            capabilities: unsafe { ffi::pr_libraw_capabilities() },
            // SAFETY: 동일.
            camera_count: unsafe { ffi::pr_camera_count() },
        }
    }

    /// 라이선스상 금지된 컴포넌트가 링크되어 있는지 확인한다.
    ///
    /// 참이면 이 빌드는 배포할 수 없다. RawSpeed(LGPL-2.1)나 DNG SDK가 섞여 들어오면
    /// CDDL 선택의 이점이 사라지기 때문이다(ADR-0003 D5).
    pub fn has_forbidden_components(&self) -> bool {
        self.capabilities & CAP_LICENSE_FORBIDDEN != 0
    }

    /// 손실 압축 DNG를 디코딩할 수 있는지 여부.
    ///
    /// libjpeg 없이 빌드하면 거짓이 된다. 라이선스 문제는 아니지만 카메라 호환성
    /// 매트릭스의 '압축 DNG' 케이스에 영향을 준다.
    pub fn supports_lossy_dng(&self) -> bool {
        self.capabilities & CAP_JPEG != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 할당 없이 CFA/다채널/pitch와 정확 상한·잘못된 헤더 경계를 검증한다.
    #[test]
    fn sensor_preflight_bounds_and_unknown_headers() {
        // SAFETY: FFI 메타데이터의 모든 필드는 0 비트 패턴이 유효하다.
        let mut meta: ffi::PrRawMetadata = unsafe { std::mem::zeroed() };
        assert!(sensor_preflight(&meta).is_err());
        meta.raw_width = 10000;
        meta.raw_height = 6000;
        meta.colors = 3;
        meta.filters = 1;
        assert_eq!(sensor_preflight(&meta).unwrap(), 120_000_000);
        meta.filters = 0;
        assert!(sensor_preflight(&meta).is_err());
        meta.filters = 1;
        meta.raw_width = 1024;
        meta.raw_height = 196608;
        assert_eq!(sensor_preflight(&meta).unwrap(), SENSOR_BUDGET);
        meta.raw_height += 1;
        assert!(sensor_preflight(&meta).is_err());
        meta.raw_height = 1;
        meta.raw_pitch = 2049;
        assert!(sensor_preflight(&meta).is_err());
        meta.raw_pitch = 4096;
        assert_eq!(sensor_preflight(&meta).unwrap(), 4096);
        meta.colors = 5;
        assert!(sensor_preflight(&meta).is_err());
        meta.colors = 4;
        meta.filters = 0;
        meta.raw_width = u32::MAX;
        meta.raw_height = u32::MAX;
        assert!(sensor_preflight(&meta).is_err());
    }

    /// 링크된 LibRaw가 응답하고 기대한 버전대인지 확인한다.
    #[test]
    fn build_info_is_readable() {
        let info = BuildInfo::query();
        assert!(!info.version.is_empty(), "버전 문자열이 비어 있다");
        assert!(
            info.camera_count > 1000,
            "지원 카메라 수가 비정상적으로 적다: {}",
            info.camera_count
        );
    }

    /// 라이선스 금지 컴포넌트가 링크되어 있지 않아야 한다.
    ///
    /// 이 테스트는 ADR-0003 D5의 이행을 테스트 스위트 안으로 가져온 것이다.
    /// 빌드 스크립트가 같은 검사를 하지만, 개발자가 직접 빌드한 LibRaw를
    /// `LIBRAW_INSTALL_DIR`로 지정하는 경로에서도 위반을 잡아야 한다.
    #[test]
    fn no_license_forbidden_components_are_linked() {
        let info = BuildInfo::query();
        assert!(
            !info.has_forbidden_components(),
            "라이선스 금지 컴포넌트가 링크되었다: capabilities=0x{:08x}",
            info.capabilities
        );
    }

    /// 존재하지 않는 경로는 NotFound로 보고되어야 한다.
    ///
    /// LibRaw에 그대로 넘기면 파서를 거치며 `Corrupted`로 보고될 수 있는데, 그러면
    /// 사용자에게 "파일이 손상되었습니다"라는 틀린 메시지가 나간다. 파일 부재와
    /// 손상은 사용자가 취할 행동이 다르므로 반드시 구분해야 한다.
    ///
    /// `Unreadable`과도 구분한다. 파일을 내려받지 못한 사용자가 "파일을 읽을 수
    /// 없습니다"를 보고 디코더 결함으로 오해한 실제 사례가 있었다.
    #[test]
    fn missing_file_is_not_found() {
        let err = LibRawFile::open(Path::new("/nonexistent/definitely-not-a-raw.cr3")).unwrap_err();
        assert_eq!(err, DecodeError::NotFound);
    }

    /// 디렉터리는 존재하므로 부재가 아니라 읽을 수 없음으로 보고해야 한다.
    #[test]
    fn directory_is_unreadable() {
        let err = LibRawFile::open(&std::env::temp_dir()).unwrap_err();
        assert_eq!(err, DecodeError::Unreadable);
    }

    /// RAW가 아닌 파일은 성공하지도 패닉하지도 않고 오류로 보고되어야 한다.
    ///
    /// 오류 **종류**를 단정하지 않는 이유는 그것이 우리 계약이 아니기 때문이다.
    /// LibRaw는 입력을 어디까지 읽어냈는지에 따라 I/O 오류(→ `Unreadable`)나
    /// 형식 미지원(→ `UnsupportedFormat`)을 돌려주며, 두 경우 모두 호출 측이 취할
    /// 행동은 "이 파일은 열 수 없다"로 동일하다. 여기서 지켜야 할 성질은
    /// **어떤 쓰레기 입력에도 프로세스가 죽지 않고 오류가 나온다**는 것이다.
    #[test]
    fn non_raw_file_is_rejected_without_panic() {
        let dir = std::env::temp_dir();

        // 두 가지 형태를 모두 던져 본다. 짧은 파일은 헤더조차 읽지 못하는 경로를,
        // 64KB 쓰레기는 헤더 파싱까지 진행한 뒤 실패하는 경로를 각각 자극한다.
        let cases: [(&str, Vec<u8>); 2] = [
            ("photo_raw_test_tiny.txt", b"not a raw file".to_vec()),
            ("photo_raw_test_junk.bin", vec![0xA5u8; 64 * 1024]),
        ];

        for (name, content) in cases {
            let path = dir.join(name);
            std::fs::write(&path, &content).expect("임시 파일 생성");

            let result = LibRawFile::open(&path);
            let _ = std::fs::remove_file(&path);

            assert!(
                result.is_err(),
                "{name}: RAW가 아닌 파일이 열려서는 안 된다"
            );
        }
    }

    /// 테스트용 빈 메타데이터.
    fn empty_meta() -> ffi::PrRawMetadata {
        // SAFETY: PrRawMetadata는 POD이며 0으로 초기화해도 유효하다.
        unsafe { std::mem::zeroed() }
    }

    /// 2D 블랙 패턴이 있으면 스칼라보다 우선해야 한다.
    ///
    /// Leica SL2·DJI FC6310의 DNG가 이 형태다. 패턴을 놓치면 차감이 0이 된다.
    #[test]
    fn black_pattern_takes_precedence_over_scalar() {
        let mut meta = empty_meta();
        meta.black = 0;
        meta.black_pattern_rows = 2;
        meta.black_pattern_cols = 2;
        meta.black_pattern[..4].copy_from_slice(&[3198, 3193, 3193, 3198]);

        let black = black_level_of(&meta);
        let pattern = black.pattern.as_ref().expect("패턴이 있어야 한다");
        assert_eq!((pattern.rows(), pattern.cols()), (2, 2));
        assert_eq!(black.at(0, 0, 0), 3198);
        assert_eq!(black.at(0, 1, 0), 3193);
    }

    /// 패턴이 잘렸다면 쓰지 않고 스칼라로 되돌아가야 한다.
    ///
    /// 부분만 쓰면 잘못된 값을 차감하게 되므로, 불완전한 정보보다 스칼라가 낫다.
    #[test]
    fn truncated_black_pattern_is_ignored() {
        let mut meta = empty_meta();
        meta.black = 512;
        meta.black_pattern_rows = 64;
        meta.black_pattern_cols = 64;
        meta.black_pattern_truncated = 1;

        let black = black_level_of(&meta);
        assert!(black.pattern.is_none());
        assert_eq!(black.global, 512);
    }

    /// 값이 전부 0인 패턴은 정보가 없는 것으로 취급한다.
    #[test]
    fn all_zero_black_pattern_is_ignored() {
        let mut meta = empty_meta();
        meta.black = 1008;
        meta.black_pattern_rows = 2;
        meta.black_pattern_cols = 2;

        let black = black_level_of(&meta);
        assert!(black.pattern.is_none());
        assert_eq!(black.global, 1008);
    }

    /// DNG의 블랙 레벨은 전용 필드를 우선해야 한다.
    ///
    /// 실측에서 Leica SL2 DNG가 `black=0`으로 보고되었으나 실제 바닥은 494였다.
    /// 이 분기가 없으면 DNG 계열의 검은 부분이 전부 들린다.
    #[test]
    fn dng_black_level_takes_precedence() {
        let mut meta = empty_meta();
        meta.is_dng = 1;
        meta.black = 0;
        meta.cblack = [0; 4];
        meta.dng_black = 494;
        meta.dng_cblack = [1, 0, 0, 1];

        let black = black_level_of(&meta);
        assert_eq!(black.global, 494);
        assert_eq!(black.per_channel, [1, 0, 0, 1]);
    }

    /// DNG라도 전용 필드가 비어 있으면 일반 필드로 되돌아가야 한다.
    #[test]
    fn dng_falls_back_to_general_black_level() {
        let mut meta = empty_meta();
        meta.is_dng = 1;
        meta.black = 512;
        meta.dng_black = 0;
        meta.dng_cblack = [0; 4];

        assert_eq!(black_level_of(&meta).global, 512);
    }

    /// DNG가 아니면 전용 필드에 값이 있어도 무시해야 한다.
    #[test]
    fn non_dng_ignores_dng_fields() {
        let mut meta = empty_meta();
        meta.is_dng = 0;
        meta.black = 1008;
        meta.dng_black = 9999;

        assert_eq!(black_level_of(&meta).global, 1008);
    }

    /// DNG의 화이트 레벨은 채널 최댓값을 쓴다.
    #[test]
    fn dng_white_level_uses_channel_maximum() {
        let mut meta = empty_meta();
        meta.is_dng = 1;
        meta.maximum = 16383;
        meta.dng_whitelevel = [65535, 65535, 65000, 0];

        assert_eq!(white_level_of(&meta), 65535);

        // 전용 필드가 비어 있으면 일반 필드를 쓴다.
        meta.dng_whitelevel = [0; 4];
        assert_eq!(white_level_of(&meta), 16383);
    }

    /// 썸네일 형식은 보고값보다 실제 바이트를 우선해 판별해야 한다.
    #[test]
    fn thumbnail_format_prefers_actual_bytes() {
        // 보고가 Unknown이어도 JPEG 매직이 있으면 JPEG이다.
        assert_eq!(
            to_thumbnail_format(ffi::PR_THUMBNAIL_UNKNOWN, &[0xFF, 0xD8, 0xFF, 0xE1]),
            ThumbnailFormat::Jpeg
        );

        // ISO BMFF 이름만으로 HEVC를 확정하지 않는다.
        // 이것이 Canon EOS R5 Mark II CR3에서 실제로 관측된 상황이다.
        let cisz = [0x00, 0x00, 0x00, 0x14, b'C', b'I', b'S', b'Z'];
        assert_eq!(
            to_thumbnail_format(ffi::PR_THUMBNAIL_JPEG, &cisz),
            ThumbnailFormat::Unknown
        );
        let mut boxes = vec![0; 20];
        boxes[..8].copy_from_slice(&cisz);
        boxes.extend_from_slice(&31_u32.to_be_bytes());
        boxes.extend_from_slice(b"hvcC");
        boxes.extend_from_slice(&[1; 23]);
        assert_eq!(
            to_thumbnail_format(ffi::PR_THUMBNAIL_JPEG, &boxes),
            ThumbnailFormat::H265
        );
        for n in 0..boxes.len() {
            assert!(!contains_hevc_config(&boxes[..n]));
        }
        boxes[20..24].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(!contains_hevc_config(&boxes));

        // 바이트가 없으면 보고값을 따른다.
        assert_eq!(
            to_thumbnail_format(ffi::PR_THUMBNAIL_JPEG, &[]),
            ThumbnailFormat::Jpeg
        );
        assert_eq!(
            to_thumbnail_format(ffi::PR_THUMBNAIL_JPEGXL, &[]),
            ThumbnailFormat::JpegXl
        );
    }

    /// RGGB 베이어 패턴이 dcraw filters 코드에서 올바르게 복원되어야 한다.
    ///
    /// 0x94949494는 dcraw 규약의 RGGB 코드다. 이 변환이 틀리면 색이 뒤바뀐 이미지가
    /// 나오므로 회귀 테스트로 고정한다.
    #[test]
    fn rggb_filters_code_is_decoded() {
        let pattern = to_cfa_pattern(0x9494_9494, "RGBG", &[0u8; 36], 3);
        assert_eq!(
            pattern,
            CfaPattern::Bayer([
                CfaColor::Red,
                CfaColor::Green,
                CfaColor::Green,
                CfaColor::Blue
            ])
        );
    }

    /// BGGR 패턴도 올바르게 복원되어야 한다.
    #[test]
    fn bggr_filters_code_is_decoded() {
        let pattern = to_cfa_pattern(0x1616_1616, "RGBG", &[0u8; 36], 3);
        assert_eq!(
            pattern,
            CfaPattern::Bayer([
                CfaColor::Blue,
                CfaColor::Green,
                CfaColor::Green,
                CfaColor::Red
            ])
        );
    }

    /// filters == 9는 X-Trans로 해석되어야 한다.
    #[test]
    fn xtrans_filters_code_is_decoded() {
        // cdesc "RGBG"에서 인덱스 1은 Green이다.
        let xtrans = [1u8; 36];
        let pattern = to_cfa_pattern(9, "RGBG", &xtrans, 3);
        assert_eq!(pattern, CfaPattern::XTrans([CfaColor::Green; 36]));
    }

    /// filters == 0 이고 채널이 하나면 흑백 센서다.
    #[test]
    fn no_filters_single_channel_is_monochrome() {
        assert_eq!(
            to_cfa_pattern(0, "G", &[0u8; 36], 1),
            CfaPattern::Monochrome
        );
    }

    /// filters == 0 이고 채널이 여러 개면 이미 색 분리된 데이터다.
    #[test]
    fn no_filters_multi_channel_is_no_cfa() {
        assert_eq!(to_cfa_pattern(0, "RGB", &[0u8; 36], 3), CfaPattern::NoCfa);
    }

    /// 알 수 없는 cdesc 문자는 패닉 없이 녹색으로 대체되어야 한다.
    #[test]
    fn unknown_cdesc_does_not_panic() {
        let pattern = to_cfa_pattern(0x9494_9494, "", &[0u8; 36], 3);
        assert_eq!(pattern, CfaPattern::Bayer([CfaColor::Green; 4]));
    }

    /// 프리뷰 선택은 **목표를 덮는 가장 작은 것**을 골라야 한다.
    ///
    /// 가장 큰 것을 고르면 빠른 표시에 반대다. 실측에서 Sony α1의 가장 큰 프리뷰가
    /// 8640x5760 / 9.7MB인데, 목표 1600px에는 1616x1080 / 484KB로 충분하고 20배 작다.
    #[test]
    fn preview_selection_prefers_smallest_that_covers_target() {
        let entries = vec![
            ThumbnailEntry {
                index: 0,
                is_jpeg: true,
                width: 1616,
                height: 1080,
                byte_len: 484_164,
            },
            ThumbnailEntry {
                index: 1,
                is_jpeg: true,
                width: 160,
                height: 120,
                byte_len: 13_144,
            },
            ThumbnailEntry {
                index: 2,
                is_jpeg: true,
                width: 8640,
                height: 5760,
                byte_len: 9_751_756,
            },
        ];
        let mut sorted = entries.clone();
        sorted.sort_by_key(|e| LibRawFile::preview_sort_key(e, 1600));
        assert_eq!(sorted[0].index, 0, "1616x1080이 먼저여야 한다: {sorted:?}");
        assert_eq!(sorted[1].index, 2, "그다음이 8640x5760이다");
        assert_eq!(sorted[2].index, 1, "목표에 못 미치는 것은 마지막이다");
    }

    /// 목표를 덮는 것이 없으면 가장 큰 것을 골라야 한다.
    ///
    /// 목표보다 작아도 즉시 보여줄 수 있는 편이 아무것도 없는 것보다 낫다.
    #[test]
    fn preview_selection_falls_back_to_largest_available() {
        let entries = vec![
            ThumbnailEntry {
                index: 0,
                is_jpeg: true,
                width: 160,
                height: 120,
                byte_len: 100,
            },
            ThumbnailEntry {
                index: 1,
                is_jpeg: true,
                width: 640,
                height: 480,
                byte_len: 200,
            },
        ];
        let mut sorted = entries.clone();
        sorted.sort_by_key(|e| LibRawFile::preview_sort_key(e, 1600));
        assert_eq!(sorted[0].index, 1, "640x480이 먼저여야 한다: {sorted:?}");
    }

    /// 목표와 정확히 같은 크기는 덮는 것으로 본다.
    #[test]
    fn preview_selection_treats_exact_match_as_covering() {
        let exact = ThumbnailEntry {
            index: 0,
            is_jpeg: true,
            width: 1600,
            height: 1067,
            byte_len: 1,
        };
        let smaller = ThumbnailEntry {
            index: 1,
            is_jpeg: true,
            width: 1599,
            height: 1066,
            byte_len: 1,
        };
        assert!(
            LibRawFile::preview_sort_key(&exact, 1600)
                < LibRawFile::preview_sort_key(&smaller, 1600)
        );
    }
}
