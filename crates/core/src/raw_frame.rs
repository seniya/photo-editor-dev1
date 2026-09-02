//! RAW 중립 데이터 모델 — **초안**.
//!
//! 특정 디코더(LibRaw, rawler 등)에 종속되지 않는 형태로 센서 원시 데이터와 캘리브레이션
//! 정보를 표현한다. 디코더를 교체해도 이 모델 위쪽 계층은 영향을 받지 않아야 한다는 것이
//! 설계 목표다(project.md §5).
//!
//! ## 상태: 초안
//!
//! 이 모듈은 W1 스캐폴딩 단계의 최소 골격이다. 실제 필드 구성은 W2에서 LibRaw가 어떤
//! 값을 어떤 단위로 제공하는지 확인한 뒤 ADR-0004로 확정한다. 지금 시점에 필드를 늘려
//! 추측으로 채우면 W2에서 전부 되돌려야 하므로, 확실한 것만 담는다.

/// 컬러 필터 배열(CFA) 패턴.
///
/// 데모자이킹 알고리즘 선택을 좌우하는 값이다. Fujifilm X-Trans는 2x2 베이어가 아닌
/// 6x6 패턴이라 전용 경로가 필요하므로 별도 배리언트로 구분한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfaPattern {
    /// 2x2 베이어 패턴. 배열은 좌상단부터 행 우선(row-major) 순서다.
    Bayer([CfaColor; 4]),
    /// Fujifilm X-Trans 6x6 패턴.
    XTrans,
    /// 컬러 필터가 없는 흑백 센서.
    Monochrome,
}

/// CFA 한 칸의 색.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfaColor {
    /// 적색 필터.
    Red,
    /// 녹색 필터.
    Green,
    /// 청색 필터.
    Blue,
}

/// 디코더가 추출한 센서 프레임 한 장 — **초안**.
///
/// 여기 담기는 값은 아직 현상되지 않은 센서값이다. 데모자이킹·톤매핑은 전량
/// `photo-gpu`의 자체 파이프라인이 담당하며, 디코더의 현상 기능(예: LibRaw의
/// `dcraw_process()`)은 사용하지 않는다(project.md §5).
#[derive(Debug, Clone, PartialEq)]
pub struct RawFrame {
    /// 센서 데이터의 가로 픽셀 수.
    width: u32,
    /// 센서 데이터의 세로 픽셀 수.
    height: u32,
    /// 컬러 필터 배열 패턴.
    cfa: CfaPattern,
}

impl RawFrame {
    /// 프레임 메타데이터를 만든다.
    ///
    /// 가로·세로 중 하나라도 0이면 유효한 이미지가 아니므로 `None`을 반환한다. 손상된
    /// 파일이나 디코더 오류가 0 크기 프레임으로 흘러들어와 이후 계층에서 0으로 나누는
    /// 상황을 입구에서 막는다.
    pub fn new(width: u32, height: u32, cfa: CfaPattern) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        Some(Self { width, height, cfa })
    }

    /// 가로 픽셀 수를 반환한다.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// 세로 픽셀 수를 반환한다.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// 컬러 필터 배열 패턴을 반환한다.
    pub fn cfa(&self) -> CfaPattern {
        self.cfa
    }

    /// 총 픽셀 수를 반환한다.
    ///
    /// `u64`로 계산하는 이유는 고화소 센서에서 `u32` 곱셈이 넘칠 수 있기 때문이다.
    /// 예를 들어 100MP급(약 11600x8700)은 `u32` 범위 안이지만, 향후 스티칭이나
    /// 파노라마 합성 결과를 같은 모델로 다루게 되면 넘칠 수 있다.
    pub fn pixel_count(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 흔한 베이어 배열(RGGB)을 만든다.
    fn rggb() -> CfaPattern {
        CfaPattern::Bayer([
            CfaColor::Red,
            CfaColor::Green,
            CfaColor::Green,
            CfaColor::Blue,
        ])
    }

    /// 정상 크기의 프레임은 생성되고 값이 보존되어야 한다.
    #[test]
    fn valid_dimensions_are_accepted() {
        let frame = RawFrame::new(6000, 4000, rggb()).expect("정상 크기는 생성되어야 한다");
        assert_eq!(frame.width(), 6000);
        assert_eq!(frame.height(), 4000);
        assert_eq!(frame.cfa(), rggb());
    }

    /// 0 크기는 거부되어야 한다.
    #[test]
    fn zero_dimensions_are_rejected() {
        assert!(RawFrame::new(0, 4000, rggb()).is_none());
        assert!(RawFrame::new(6000, 0, rggb()).is_none());
        assert!(RawFrame::new(0, 0, rggb()).is_none());
    }

    /// 픽셀 수 계산이 u32 곱셈 오버플로 없이 이루어져야 한다.
    #[test]
    fn pixel_count_does_not_overflow() {
        // 60MP급 (Phase 0 성능 게이트의 기준 해상도)
        let frame = RawFrame::new(9504, 6336, rggb()).expect("60MP 프레임");
        assert_eq!(frame.pixel_count(), 9504u64 * 6336u64);

        // u32 곱셈이라면 넘치는 크기
        let huge = RawFrame::new(100_000, 100_000, rggb()).expect("초대형 프레임");
        assert_eq!(huge.pixel_count(), 10_000_000_000u64);
    }

    /// X-Trans와 흑백 센서도 표현할 수 있어야 한다.
    #[test]
    fn non_bayer_patterns_are_representable() {
        assert!(RawFrame::new(6240, 4160, CfaPattern::XTrans).is_some());
        assert!(RawFrame::new(7008, 4672, CfaPattern::Monochrome).is_some());
    }
}
