//! # photo-raw
//!
//! RAW 파일에서 센서 원시 데이터와 캘리브레이션 정보를 꺼내오는 계층이다.
//!
//! ## 이 계층의 책임 경계
//!
//! 디코더는 **추출기 역할만** 수행한다. 데모자이킹과 톤매핑은 전량 `photo-gpu`의
//! 자체 파이프라인이 담당하므로, 백엔드가 제공하는 현상 기능(LibRaw의
//! `dcraw_process()` 등)은 래핑 시 외부로 노출하지 않는다. 이는 project.md §5에서
//! 확정된 원칙이며 ADR-0004에서 근거를 남긴다.
//!
//! ## 상태: 스캐폴딩
//!
//! [`RawDecoder`] 트레이트는 초안이다. LibRaw가 실제로 어떤 값을 어떤 단위로 주는지
//! W2에서 확인한 뒤 확정한다. 백엔드 구현은 아직 없다.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use photo_core::raw_frame::RawFrame;

/// RAW 디코딩 중 발생할 수 있는 오류 — **초안**.
///
/// W2에서 백엔드를 붙이며 배리언트를 확정한다. 지금은 호출 측 코드가 오류 처리 구조를
/// 갖출 수 있을 만큼만 정의한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// 파일을 열 수 없다 (경로 오류, 권한 부족 등).
    Unreadable,
    /// 파일 형식을 인식하지 못했다.
    UnsupportedFormat,
    /// 형식은 인식했으나 해당 카메라 모델을 지원하지 않는다.
    UnsupportedCamera,
    /// 데이터가 손상되었다.
    Corrupted,
}

/// RAW 파일을 읽어 중립 데이터 모델로 변환하는 백엔드 — **초안**.
///
/// 이 트레이트의 존재 이유는 성능이나 편의가 아니라 **교체 가능성**이다. LibRaw를 1순위로
/// 두고 있으나 라이선스 검토(ADR-0003)나 카메라 호환성 테스트(W3) 결과에 따라 rawler
/// 또는 다른 백엔드로 갈아탈 수 있어야 한다. 상위 계층이 이 트레이트만 알도록 하여
/// 교체 비용을 이 계층 안에 가둔다.
pub trait RawDecoder {
    /// 센서 원시 데이터를 추출한다.
    ///
    /// 반환되는 프레임은 현상되지 않은 상태다. 데모자이킹을 수행해서는 안 된다.
    fn unpack(&self) -> Result<RawFrame, DecodeError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_core::raw_frame::{CfaColor, CfaPattern};

    /// 트레이트 검증용 더미 백엔드.
    struct StubDecoder;

    impl RawDecoder for StubDecoder {
        /// 고정된 6000x4000 RGGB 프레임을 반환한다.
        fn unpack(&self) -> Result<RawFrame, DecodeError> {
            RawFrame::new(
                6000,
                4000,
                CfaPattern::Bayer([
                    CfaColor::Red,
                    CfaColor::Green,
                    CfaColor::Green,
                    CfaColor::Blue,
                ]),
            )
            .ok_or(DecodeError::Corrupted)
        }
    }

    /// `RawDecoder`가 트레이트 객체로 쓸 수 있어야 한다.
    ///
    /// 백엔드를 런타임에 교체하려면 `dyn RawDecoder`가 성립해야 하므로, 이 성질은
    /// 우연이 아니라 유지해야 할 요건이다.
    #[test]
    fn decoder_is_usable_as_trait_object() {
        let decoder: Box<dyn RawDecoder> = Box::new(StubDecoder);
        let frame = decoder.unpack().expect("스텁은 성공해야 한다");
        assert_eq!(frame.width(), 6000);
        assert_eq!(frame.height(), 4000);
    }
}
