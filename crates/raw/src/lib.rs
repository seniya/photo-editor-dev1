//! # photo-raw
//!
//! RAW 파일에서 센서 원시 데이터와 캘리브레이션 정보를 꺼내오는 계층이다.
//!
//! ## 이 계층의 책임 경계
//!
//! 디코더는 **추출기 역할만** 수행한다. 데모자이킹과 톤매핑은 전량 `photo-gpu`의
//! 자체 파이프라인이 담당하므로, 백엔드가 제공하는 현상 기능(LibRaw의
//! `dcraw_process()` 등)은 노출하지 않는다. 이는 약속이 아니라 구조로 강제된다 —
//! `csrc/libraw_shim.h`에 해당 함수가 선언되어 있지 않으므로 Rust 측에서 호출할
//! 방법이 없다 (ADR-0004).
//!
//! ## 피처
//!
//! - `libraw` (기본 꺼짐): LibRaw 백엔드를 활성화한다. 활성화하려면 먼저
//!   `scripts/build-libraw.sh`로 LibRaw를 빌드해야 한다. 기본값을 끈 이유는 CI와
//!   신규 개발자의 `cargo build`가 외부 C++ 라이브러리 없이도 성공해야 하기
//!   때문이다.
//!
//! 피처가 꺼진 상태에서도 [`RawDecoder`]와 [`DecodeError`]는 사용할 수 있으므로,
//! 상위 계층은 백엔드 없이도 개발과 테스트를 진행할 수 있다.

#![warn(missing_docs)]
// FFI 경계에는 unsafe가 불가피하다. 다만 각 unsafe 블록은 SAFETY 주석으로 계약을
// 명시해야 하며, unsafe 함수 안에서도 unsafe 블록을 생략할 수 없게 한다.
#![deny(unsafe_op_in_unsafe_fn)]

use photo_core::raw_frame::RawFrame;

#[cfg(feature = "libraw")]
mod ffi;

#[cfg(feature = "libraw")]
pub mod libraw_backend;

/// 임베디드 프리뷰 디코딩. `libraw` 피처에 묶여 있다 — 프리뷰 바이트를 얻는 경로가
/// 그쪽뿐이기 때문이다.
#[cfg(feature = "libraw")]
pub mod preview;

#[cfg(feature = "libraw")]
pub use libraw_backend::{BuildInfo, LibRawFile, ThumbnailEntry};

/// RAW 디코딩 중 발생할 수 있는 오류.
///
/// 백엔드의 세부 오류 코드를 그대로 노출하지 않고 범주로 접는다. 호출 측이 취할
/// 행동이 범주 단위로만 갈리기 때문이다 — 사용자에게 "파일을 읽을 수 없음"과
/// "I/O 오류"는 같은 의미다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// 파일을 열거나 읽을 수 없다 (경로 오류, 권한 부족, I/O 오류).
    Unreadable,
    /// 파일 형식을 인식하지 못했다.
    UnsupportedFormat,
    /// 형식은 인식했으나 해당 카메라/변종을 지원하지 않는다.
    UnsupportedCamera,
    /// 데이터가 손상되었다.
    Corrupted,
    /// 메모리 부족.
    OutOfMemory,
    /// 임베디드 썸네일이 없다.
    NoThumbnail,
    /// 디코딩은 성공했으나 데이터가 우리가 처리하는 레이아웃이 아니다.
    ///
    /// "지원하지 않음"과 구분되는 상태다. 예를 들어 이미 색 분리된 linear DNG는
    /// 정상적으로 디코딩되지만 CFA 배열이 아니므로 데모자이킹 경로를 태울 수 없다.
    /// 이 구분이 있어야 카메라 호환성 매트릭스에서 '미지원'과 '별도 경로 필요'를
    /// 가를 수 있다.
    UnsupportedLayout(RawLayout),
    /// 백엔드 내부 오류.
    Internal,
}

/// 언팩된 센서 데이터의 메모리 레이아웃.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawLayout {
    /// 버퍼가 없다.
    None,
    /// 단일 채널 CFA 16비트. 현재 파이프라인이 기대하는 형태다.
    Cfa16,
    /// 3채널 16비트 — 이미 색 분리된 데이터.
    Color3x16,
    /// 4채널 16비트.
    Color4x16,
    /// 단일 채널 부동소수.
    Float,
    /// 3채널 부동소수.
    Float3,
    /// 4채널 부동소수.
    Float4,
}

impl std::fmt::Display for RawLayout {
    /// 진단 출력용 설명.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::None => "버퍼 없음",
            Self::Cfa16 => "단일 채널 CFA 16비트",
            Self::Color3x16 => "3채널 16비트 (색 분리됨)",
            Self::Color4x16 => "4채널 16비트",
            Self::Float => "단일 채널 부동소수",
            Self::Float3 => "3채널 부동소수",
            Self::Float4 => "4채널 부동소수",
        };
        f.write_str(s)
    }
}

impl std::fmt::Display for DecodeError {
    /// 사용자에게 보여줄 수 있는 수준의 설명을 낸다.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            Self::Unreadable => "파일을 읽을 수 없습니다",
            Self::UnsupportedFormat => "지원하지 않는 파일 형식입니다",
            Self::UnsupportedCamera => "지원하지 않는 카메라 모델입니다",
            Self::Corrupted => "파일이 손상되었습니다",
            Self::OutOfMemory => "메모리가 부족합니다",
            Self::NoThumbnail => "임베디드 썸네일이 없습니다",
            Self::UnsupportedLayout(layout) => {
                return write!(f, "아직 처리하지 않는 데이터 레이아웃입니다 ({layout})");
            }
            Self::Internal => "디코더 내부 오류입니다",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for DecodeError {}

/// RAW 파일을 읽어 중립 데이터 모델로 변환하는 백엔드.
///
/// 이 트레이트의 존재 이유는 성능이나 편의가 아니라 **교체 가능성**이다. LibRaw를
/// 1순위로 두고 있으나(ADR-0003), 카메라 호환성 테스트 결과에 따라 rawler 또는 다른
/// 백엔드로 갈아탈 수 있어야 한다. 상위 계층이 이 트레이트만 알도록 하여 교체 비용을
/// 이 계층 안에 가둔다.
pub trait RawDecoder {
    /// 센서 원시 데이터를 추출한다.
    ///
    /// 반환되는 프레임은 현상되지 않은 상태다. 구현체는 데모자이킹을 수행해서는
    /// 안 된다.
    ///
    /// `&mut self`인 이유는 백엔드가 내부 버퍼를 채우는 상태 변화를 수반하기
    /// 때문이다. LibRaw의 `unpack()`이 그런 형태다.
    fn unpack(&mut self) -> Result<RawFrame, DecodeError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_core::raw_frame::{
        ActiveArea, BlackLevel, CfaColor, CfaPattern, ColorCalibration, RawMetadata,
    };

    /// 트레이트 검증용 더미 백엔드.
    struct StubDecoder;

    impl RawDecoder for StubDecoder {
        /// 고정된 소형 RGGB 프레임을 반환한다.
        fn unpack(&mut self) -> Result<RawFrame, DecodeError> {
            let metadata = RawMetadata {
                make: "Stub".to_string(),
                model: "Decoder".to_string(),
                orientation: photo_core::orientation::Orientation::NORMAL,
                sensor_width: 8,
                sensor_height: 4,
                active_area: ActiveArea {
                    left: 0,
                    top: 0,
                    width: 8,
                    height: 4,
                },
                cfa: CfaPattern::Bayer([
                    CfaColor::Red,
                    CfaColor::Green,
                    CfaColor::Green,
                    CfaColor::Blue,
                ]),
                colors: 3,
                black_level: BlackLevel::uniform(0, [0; 4]),
                white_level: 4095,
                color: ColorCalibration {
                    camera_multipliers: [1.0; 4],
                    reference_multipliers: [1.0; 4],
                    rgb_from_camera: [0.0; 12],
                },
                thumbnail: None,
            };
            RawFrame::new(metadata, vec![0u16; 8 * 4], 8).map_err(|_| DecodeError::Corrupted)
        }
    }

    /// `RawDecoder`가 트레이트 객체로 쓸 수 있어야 한다.
    ///
    /// 백엔드를 런타임에 교체하려면 `dyn RawDecoder`가 성립해야 하므로, 이 성질은
    /// 우연이 아니라 유지해야 할 요건이다.
    #[test]
    fn decoder_is_usable_as_trait_object() {
        let mut decoder: Box<dyn RawDecoder> = Box::new(StubDecoder);
        let frame = decoder.unpack().expect("스텁은 성공해야 한다");
        assert_eq!(frame.metadata.sensor_width, 8);
        assert_eq!(frame.data().len(), 32);
    }

    /// 오류 메시지가 사용자에게 보여줄 수 있는 형태여야 한다.
    #[test]
    fn errors_have_display_messages() {
        for err in [
            DecodeError::Unreadable,
            DecodeError::UnsupportedFormat,
            DecodeError::UnsupportedCamera,
            DecodeError::Corrupted,
            DecodeError::OutOfMemory,
            DecodeError::NoThumbnail,
            DecodeError::Internal,
        ] {
            assert!(!err.to_string().is_empty(), "{err:?}의 메시지가 비어 있다");
        }
    }
}
