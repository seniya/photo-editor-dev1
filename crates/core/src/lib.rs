//! # photo-core
//!
//! 플랫폼에 의존하지 않는 코어 계층이다. 편집 명세(edit spec)와 RAW 중립 데이터 모델,
//! 그리고 순수 계산 로직만을 담는다.
//!
//! ## 이 크레이트의 제약
//!
//! 파일 시스템·GPU·FFI 등 OS API에 직접 의존해서는 안 된다. 이는 취향이 아니라 검증되는
//! 제약으로, CI가 `wasm32-unknown-unknown` 타겟 빌드를 통해 지속적으로 강제한다
//! (ADR-0001 D4-1). 플랫폼 의존 코드는 `photo-raw`, `photo-gpu`, 또는 애플리케이션
//! 계층의 어댑터에 둔다.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod camera_look;
pub mod capture;
pub mod color;
pub mod edit;
pub mod orientation;
pub mod raw_frame;
pub mod xmp;

/// 크레이트 이름. 진단 출력과 로그에서 계층을 식별하는 데 쓴다.
pub const CRATE_NAME: &str = "photo-core";

/// 크레이트 버전 문자열을 반환한다.
///
/// 워크스페이스가 공유하는 `version` 필드를 컴파일 타임에 주입받아 그대로 돌려준다.
/// 스파이크 앱이 실행 환경을 보고할 때 사용한다.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 버전 문자열이 비어 있지 않은지 확인한다.
    #[test]
    fn version_is_not_empty() {
        assert!(!version().is_empty());
    }
}

pub mod histogram;

pub mod geometry;

pub mod denoise;
pub mod lens;
pub mod sharpen;

pub mod copy_edits;

pub mod preset;

pub mod color_edit;

// Lightroom Basic 패널의 확장 값(흰색·검정 계열, 외관). PED10(ADR-0137).
pub mod basic;
/// 편집 확장 층(PED11): 색상 믹서 주황·보라, 파라메트릭 곡선.
pub mod extension;
/// 마스크별 로컬 Basic 세트(PED12).
pub mod mask_locals;
/// 점 제거(PED13).
pub mod spots;
/// 대상 조정 도구(TAT).
pub mod tat;
// 텍스처·부분 대비·안개 제거용 저해상도 안내 영상.
pub mod guide;
// 켈빈·색조 표시와 WB 사전 설정·스포이트.
pub mod white_balance;
// 자동 톤(Ctrl+U).
pub mod auto_tone;

pub mod masks;
// 자유 브러시/모델 경계를 담는 원본 좌표 래스터 마스크의 저장 형식.
/// 렌즈 프로필(DNG 내장 보정·lensfun) → 수동 렌즈 값 맞춤(G8).
pub mod lens_profile;
/// 출력 색공간(sRGB·Display P3·Adobe RGB)과 ICC 생성(G3).
pub mod output_space;
pub mod raster_mask;
/// 자동 Upright: 직선 검출과 수평·원근 값 탐색(G6).
pub mod upright;
