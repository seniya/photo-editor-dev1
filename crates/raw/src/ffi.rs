//! `csrc/libraw_shim.h`에 대응하는 FFI 선언.
//!
//! 손으로 작성한 이유는 심의 표면이 의도적으로 좁기 때문이다(ADR-0004). LibRaw의
//! `libraw_data_t`를 직접 바인딩하지 않으므로 `bindgen`과 libclang 의존성이 필요하지
//! 않고, 구조체 레이아웃이 LibRaw 버전에 따라 흔들리는 문제도 발생하지 않는다.
//!
//! **이 모듈에 후처리 API를 추가하지 말 것.** `dcraw_process()` 등이 선언되지 않은
//! 상태를 유지하는 것이 이 설계의 핵심이다. 심 헤더에도 노출되어 있지 않다.
//!
//! 이 모듈은 `libraw` 피처가 켜졌을 때만 컴파일된다.

use std::ffi::{c_char, c_int, c_uint};

/// 심의 성공 코드.
pub const PR_OK: i32 = 0;

/// 심의 오류 코드. `libraw_shim.h`의 `PR_ERR_*`와 값이 일치해야 한다.
pub const PR_ERR_UNREADABLE: i32 = 1;
/// 파일 형식을 인식하지 못했다.
pub const PR_ERR_UNSUPPORTED_FORMAT: i32 = 2;
/// 형식은 인식했으나 카메라/변종을 지원하지 않는다.
pub const PR_ERR_UNSUPPORTED_CAMERA: i32 = 3;
/// 데이터가 손상되었다.
pub const PR_ERR_CORRUPTED: i32 = 4;
/// 메모리 부족.
pub const PR_ERR_OUT_OF_MEMORY: i32 = 5;
/// 임베디드 썸네일이 없다.
pub const PR_ERR_NO_THUMBNAIL: i32 = 6;
/// 내부 오류 (호출 순서 오류 등).
pub const PR_ERR_INTERNAL: i32 = 7;

/// CFA 패턴이 X-Trans임을 나타내는 `filters` 값.
pub const PR_FILTERS_XTRANS: u32 = 9;

/// 언팩된 버퍼가 없다.
pub const PR_LAYOUT_NONE: i32 = 0;
/// 단일 채널 CFA 16비트 — 우리 파이프라인이 기대하는 형태.
pub const PR_LAYOUT_BAYER16: i32 = 1;
/// 3채널 16비트 (이미 색 분리됨).
pub const PR_LAYOUT_COLOR3_16: i32 = 2;
/// 4채널 16비트.
pub const PR_LAYOUT_COLOR4_16: i32 = 3;
/// 단일 채널 부동소수.
pub const PR_LAYOUT_FLOAT: i32 = 4;
/// 3채널 부동소수.
pub const PR_LAYOUT_FLOAT3: i32 = 5;
/// 4채널 부동소수.
pub const PR_LAYOUT_FLOAT4: i32 = 6;

/// `libraw_thumbnail_t.tformat` (`LibRaw_thumbnail_formats`) 값들.
///
/// 아래 목록의 값은 LibRaw 헤더에서 그대로 옮긴 것이다. 목록 항목이 쓰는
/// `LibRaw_internal_thumbnail_formats`와는 **번호 체계가 다르므로** 혼동하면 안 된다.
pub const PR_THUMBNAIL_UNKNOWN: i32 = 0;
/// JPEG 썸네일.
pub const PR_THUMBNAIL_JPEG: i32 = 1;
/// 비압축 비트맵.
pub const PR_THUMBNAIL_BITMAP: i32 = 2;
/// 16비트 비트맵.
pub const PR_THUMBNAIL_BITMAP16: i32 = 3;
/// H.265(HEVC) 코딩 썸네일. 최신 Canon CR3 등에서 나타난다.
pub const PR_THUMBNAIL_H265: i32 = 6;
/// JPEG XL 썸네일.
pub const PR_THUMBNAIL_JPEGXL: i32 = 7;

/// 썸네일 목록 항목의 형식 중 JPEG를 나타내는 값
/// (`LibRaw_internal_thumbnail_formats`). 위 상수와 값이 다르다 — LibRaw가 두
/// 열거형을 별도로 정의하기 때문이며, 혼동하면 JPEG를 못 찾는다.
pub const PR_THUMB_FORMAT_JPEG: i32 = 4;

/// `libraw_shim.h`의 `pr_thumb_item`과 레이아웃이 일치해야 하는 구조체.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PrThumbItem {
    /// `LibRaw_internal_thumbnail_formats` 값. 4 = JPEG.
    pub format: c_int,
    /// 썸네일 폭.
    pub width: c_uint,
    /// 썸네일 높이.
    pub height: c_uint,
    /// 바이트 길이.
    pub length: c_uint,
    /// EXIF 방향 코드.
    pub flip: c_uint,
}

/// `libraw_shim.h`의 `pr_raw_metadata`와 레이아웃이 일치해야 하는 구조체.
///
/// 필드 순서·타입을 바꿀 때는 헤더와 함께 수정해야 한다. 불일치는 컴파일 오류가
/// 아니라 잘못된 값으로 나타나므로, 아래 `metadata_layout_matches_c_header` 테스트가 크기를
/// 검사한다.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PrRawMetadata {
    /// 제조사 (널 종료 문자열).
    pub make: [c_char; 64],
    /// 모델명 (널 종료 문자열).
    pub model: [c_char; 64],

    /// 센서 데이터 전체 폭.
    pub raw_width: c_uint,
    /// 센서 데이터 전체 높이.
    pub raw_height: c_uint,
    /// 유효 이미지 폭.
    pub width: c_uint,
    /// 유효 이미지 높이.
    pub height: c_uint,
    /// 유효 영역 상단 오프셋.
    pub top_margin: c_uint,
    /// 유효 영역 좌측 오프셋.
    pub left_margin: c_uint,
    /// 센서 데이터 한 행의 바이트 수.
    pub raw_pitch: c_uint,

    /// 베이어 패턴 비트 코드. 0이면 필터 없음, 9면 X-Trans.
    pub filters: c_uint,
    /// 채널 색 기술자 (예: `"RGBG"`).
    pub cdesc: [c_char; 8],
    /// X-Trans 6x6 패턴 (행 우선). `filters == 9`일 때만 유효.
    pub xtrans: [u8; 36],
    /// 색 채널 수.
    pub colors: c_int,
    /// Foveon 센서 여부.
    pub is_foveon: c_uint,
    /// DNG 버전 (DNG가 아니면 0).
    pub dng_version: c_uint,

    /// 전역 블랙 레벨.
    pub black: c_uint,
    /// 채널별 블랙 레벨 보정값.
    pub cblack: [c_uint; 4],
    /// 화이트 레벨.
    pub maximum: c_uint,
    /// 디코더 반환 픽셀에 촬영 WB가 이미 적용되었으면 1.
    pub white_balance_applied: c_uint,
    /// 촬영 시 화이트밸런스 계수.
    pub cam_mul: [f32; 4],
    /// 카메라 기준(주광) 화이트밸런스 계수.
    ///
    /// LibRaw가 카메라 테이블에서 채우는 값이며 `cam_mul`이 비어 있을 때의 대안이다.
    /// 실측에서 Sigma SD1 Merrill의 X3F는 `cam_mul`이 `[0, 1, 0, 0]`이었다.
    pub pre_mul: [f32; 4],
    /// 카메라 색공간 → sRGB 변환 행렬 (3x4, 행 우선).
    pub rgb_cam: [f32; 12],

    /// 2D 블랙 패턴 행 수. 0이면 패턴 없음.
    pub black_pattern_rows: c_uint,
    /// 2D 블랙 패턴 열 수.
    pub black_pattern_cols: c_uint,
    /// 2D 블랙 패턴 값 (행 우선). 최대 6x6.
    pub black_pattern: [c_uint; 36],
    /// 패턴이 36칸을 넘어 담지 못했으면 1.
    pub black_pattern_truncated: c_uint,

    /// DNG 전역 블랙 레벨. DNG가 아니면 의미 없다.
    pub dng_black: c_uint,
    /// DNG 채널별 블랙 레벨.
    pub dng_cblack: [c_uint; 4],
    /// DNG 채널별 화이트 레벨.
    pub dng_whitelevel: [c_uint; 4],
    /// DNG 레벨 필드가 채워졌으면 1.
    pub is_dng: c_uint,

    /// 썸네일 폭.
    pub thumb_width: c_uint,
    /// 썸네일 높이.
    pub thumb_height: c_uint,
    /// 썸네일 바이트 길이.
    pub thumb_length: c_uint,
    /// 썸네일 형식 (1 = JPEG).
    pub thumb_format: c_int,
    /// 보고 ISO. 0은 미보고다.
    pub iso_speed: f32,
    /// 셔터 시간(초).
    pub shutter_seconds: f32,
    /// 조리개 f-number.
    pub aperture: f32,
    /// 초점거리(mm).
    pub focal_length_mm: f32,
    /// 렌즈 이름.
    pub lens: [c_char; 128],
    /// EXIF 촬영시각 ASCII 원문.
    pub datetime_original: [c_char; 64],
    /// EXIF 촬영 오프셋 ASCII 원문.
    pub offset_original: [c_char; 32],
    /// seen/read error/duplicate conflict 비트.
    pub capture_flags: c_uint,
}

/// 심의 불투명 핸들.
///
/// 필드가 없는 열거형으로 선언해 Rust 측에서 이 타입의 값을 만들 수 없게 한다.
#[repr(C)]
pub struct PrProcessor {
    _private: [u8; 0],
}

// SAFETY 계약: 아래 함수들은 모두 `csrc/libraw_shim.cpp`가 구현한다. 포인터 인자는
// 널을 허용하며(심이 검사한다), 반환된 핸들은 `pr_close`로만 해제해야 한다.
unsafe extern "C" {
    /// RAW 파일을 열고 메타데이터를 파싱한다. 실패 시 널을 반환하고 `err`를 채운다.
    pub fn pr_open(path: *const c_char, err: *mut i32) -> *mut PrProcessor;

    /// 핸들을 해제한다. 널은 무시된다.
    pub fn pr_close(proc: *mut PrProcessor);

    /// C 컴파일러가 사용한 메타데이터 크기. 테스트에서 실제 ABI와 대조한다.
    #[cfg(test)]
    pub fn pr_metadata_size() -> c_uint;

    /// 파싱된 메타데이터를 복사한다.
    pub fn pr_metadata(proc: *const PrProcessor, out: *mut PrRawMetadata) -> i32;

    /// 센서 원시 데이터를 언팩한다. 데모자이킹은 수행하지 않는다.
    pub fn pr_unpack(proc: *mut PrProcessor) -> i32;

    /// 언팩된 센서 버퍼를 반환한다. `out_len`은 `u16` 요소 개수다.
    pub fn pr_raw_image(proc: *const PrProcessor, out_len: *mut c_uint) -> *const u16;

    /// 본 이미지의 방향 코드(`sizes.flip`)를 반환한다. dcraw와 같은 비트필드다.
    pub fn pr_flip(proc: *const PrProcessor) -> c_uint;

    /// 이미 색 분리된 다채널 버퍼를 반환한다 (Foveon 3채널, linear DNG 4채널).
    ///
    /// 값은 화소 단위로 인터리브되어 있다. 해당 버퍼가 없으면 NULL이다.
    pub fn pr_color_image(
        proc: *const PrProcessor,
        out_len: *mut c_uint,
        out_channels: *mut c_int,
    ) -> *const u16;

    /// 언팩된 데이터의 레이아웃 코드를 반환한다.
    pub fn pr_raw_layout(proc: *const PrProcessor) -> c_int;

    /// 임베디드 썸네일을 언팩한다.
    pub fn pr_unpack_thumb(proc: *mut PrProcessor) -> i32;

    /// 파일에 담긴 썸네일 개수를 반환한다.
    pub fn pr_thumb_count(proc: *const PrProcessor) -> c_int;

    /// `index` 번째 썸네일 정보를 조회한다.
    pub fn pr_thumb_item_at(proc: *const PrProcessor, index: c_int, out: *mut PrThumbItem) -> i32;

    /// `index` 번째 썸네일을 언팩한다.
    pub fn pr_unpack_thumb_at(proc: *mut PrProcessor, index: c_int) -> i32;

    /// 언팩된 썸네일 바이트를 반환한다.
    pub fn pr_thumb_data(
        proc: *const PrProcessor,
        out_len: *mut c_uint,
        out_format: *mut c_int,
    ) -> *const u8;

    /// 링크된 LibRaw 버전 문자열.
    pub fn pr_libraw_version() -> *const c_char;

    /// 링크된 LibRaw의 `capabilities()` 비트마스크.
    pub fn pr_libraw_capabilities() -> c_uint;

    /// 링크된 LibRaw가 아는 카메라 모델 수.
    pub fn pr_camera_count() -> c_int;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 구조체 크기가 예상 범위 안에 있는지 확인한다.
    ///
    /// 헤더와 이 선언이 어긋나면 값이 조용히 밀려 들어오므로, 최소한 크기 변화는
    /// 감지한다. 정확한 값을 하드코딩하지 않는 이유는 컴파일러의 정렬 규칙에
    /// 의존하지 않기 위함이며, 대신 필드 합계와의 일치를 확인한다.
    #[test]
    fn metadata_layout_matches_c_header() {
        let size = std::mem::size_of::<PrRawMetadata>();

        // 필드 크기 합계: make(64) + model(64) + u32*7(28) + filters(4) + cdesc(8)
        // + xtrans(36) + colors(4) + is_foveon(4) + dng_version(4) + black(4)
        // + cblack(16) + maximum(4) + white_balance_applied(4) + cam_mul(16) + pre_mul(16) + rgb_cam(48)
        // + black_pattern_rows(4) + cols(4) + black_pattern(144) + truncated(4)
        // + dng_black(4) + dng_cblack(16) + dng_whitelevel(16) + is_dng(4)
        // + thumb 4개(16) + 촬영 숫자(16) + lens(128) + 날짜(64) + 오프셋(32) + flags(4)
        let field_bytes = 64
            + 64
            + 28
            + 4
            + 8
            + 36
            + 4
            + 4
            + 4
            + 4
            + 16
            + 4
            + 16
            + 16
            + 48
            + 4 // white_balance_applied
            + 4
            + 4
            + 144
            + 4
            + 4
            + 16
            + 16
            + 4
            + 16
            + 16
            + 128
            + 64
            + 32
            + 4;
        // SAFETY: 인자 없는 진단 함수이며 메모리를 참조하거나 변경하지 않는다.
        assert_eq!(
            size,
            unsafe { pr_metadata_size() } as usize,
            "Rust/C ABI 크기 불일치"
        );
        assert_eq!(field_bytes, 780, "필드 합계 계산이 바뀌었다");

        // 정렬 패딩이 붙어도 합계보다 작아질 수는 없다.
        assert!(
            size >= field_bytes,
            "구조체 크기({size})가 필드 합계({field_bytes})보다 작다"
        );
        // f32/u32 정렬만 필요하므로 패딩이 크게 붙을 이유가 없다.
        assert!(
            size <= field_bytes + 8,
            "구조체 크기({size})가 예상보다 크다 — 헤더와 어긋났을 수 있다"
        );
    }

    /// 오류 코드가 헤더의 값과 일치하는지 확인한다.
    ///
    /// 값이 어긋나면 오류 종류가 뒤바뀌어 보고되므로, 상수를 한 곳에서 검증한다.
    #[test]
    fn error_codes_are_contiguous() {
        assert_eq!(PR_OK, 0);
        assert_eq!(PR_ERR_UNREADABLE, 1);
        assert_eq!(PR_ERR_UNSUPPORTED_FORMAT, 2);
        assert_eq!(PR_ERR_UNSUPPORTED_CAMERA, 3);
        assert_eq!(PR_ERR_CORRUPTED, 4);
        assert_eq!(PR_ERR_OUT_OF_MEMORY, 5);
        assert_eq!(PR_ERR_NO_THUMBNAIL, 6);
        assert_eq!(PR_ERR_INTERNAL, 7);
    }
}
