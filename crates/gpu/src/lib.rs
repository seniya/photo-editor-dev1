//! # photo-gpu
//!
//! GPU 현상 파이프라인 계층이다. `photo-core`의 편집 명세를 받아 WGSL 셰이더 파라미터로
//! 변환하고, wgpu를 통해 실행한다.
//!
//! ## 파이프라인 처리 순서 (project.md §4.2)
//!
//! ```text
//! 블랙/화이트 레벨 → 화이트밸런스 → 데모자이킹 → 색공간 변환
//! → 노출/톤 → 컬러 조정 → 로컬 조정 → 디테일 → 지오메트리 → 출력 색공간
//! ```
//!
//! W4에서는 이 중 최소 경로(블랙/화이트 레벨 → WB → 데모자이킹 → 색공간 → 노출 → 감마)만
//! 구현하며, 데모자이킹은 품질보다 동작을 우선한다.
//!
//! ## 상태: 스캐폴딩
//!
//! 아직 구현이 없다. wgpu 의존성 추가와 파이프라인 구현은 W4 과제이며, 그 전에
//! 개발 머신의 GPU 드라이버 복구(roadmap_01 R8)가 선행되어야 한다. 드라이버가 없는
//! 상태에서 작성한 GPU 코드는 검증할 수 없으므로 의도적으로 비워 둔다.

// GPU 버퍼에 POD를 올릴 때 바이트 변환이 필요하다. 각 unsafe 블록은 SAFETY
// 주석으로 근거를 남기며, unsafe 함수 안에서도 블록을 생략할 수 없게 한다.
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(missing_docs)]

mod compiler;
pub mod context;
pub mod develop;
pub mod surface;
pub mod tiling;

pub use context::{AdapterClass, GpuContext, GpuError, REQUIRE_GPU_ENV};
pub use develop::{
    DevelopParams, DevelopPipeline, DevelopTargets, OUTPUT_FORMAT, SensorUpload, Tile,
};
pub use surface::{BlitFit, BlitPipeline, SurfaceSetup, choose_surface_setup};
pub use tiling::TilePlan;

/// 파이프라인이 처리하는 해상도 계층.
///
/// darktable식 다중 해상도 파이프라인 분리(project.md §4.2)의 기반이 되는 구분이다.
/// 동일한 편집 명세를 계층별로 다른 비용으로 적용하기 위해 존재한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineTier {
    /// 라이브러리 그리드용 썸네일. 임베디드 JPEG을 그대로 쓰며 현상하지 않는다.
    Thumbnail,
    /// 화면 표시용 축소본. 슬라이더 응답성(<16ms)을 책임지는 계층이다.
    Preview,
    /// 100% 확대 및 최종 판단용 전체 해상도.
    Full,
    /// 내보내기용. 품질을 최우선하며 실시간성 요건이 없다.
    Export,
}

impl PipelineTier {
    /// 이 계층이 실시간 응답성(<16ms) 요건을 갖는지 여부를 반환한다.
    ///
    /// 슬라이더 조작에 직접 반응하는 계층만 참이다. `Full`은 팬·줌 시에만 갱신되고
    /// `Export`는 비대화형이므로 실시간 대상이 아니다.
    pub fn is_interactive(&self) -> bool {
        matches!(self, Self::Preview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Preview 계층만 실시간 요건을 갖는다.
    #[test]
    fn only_preview_is_interactive() {
        assert!(PipelineTier::Preview.is_interactive());
        assert!(!PipelineTier::Thumbnail.is_interactive());
        assert!(!PipelineTier::Full.is_interactive());
        assert!(!PipelineTier::Export.is_interactive());
    }
}
