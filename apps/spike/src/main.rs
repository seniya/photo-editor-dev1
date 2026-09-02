//! # spike — Phase 0 검증 데모
//!
//! Phase 0의 성능 게이트와 기술 실현 가능성을 확인하기 위한 **폐기 전제 코드**다.
//! 여기 있는 코드는 Phase 1에서 재사용하지 않고 버린다(roadmap_01 R6). 제품 품질의
//! 구조를 갖추려 애쓰지 말고, 측정하고 싶은 것을 최단 경로로 측정하는 데 집중한다.
//!
//! 현재는 빌드 환경을 보고하는 것만 수행한다. 성능 측정의 전제는 측정 환경을 아는
//! 것이므로(ADR-0001 D3), 이 출력은 벤치마크 리포트에 함께 기록한다.

use photo_core::edit::EditSpec;
use photo_gpu::PipelineTier;

/// 빌드 시점에 확정되는 타겟 트리플을 반환한다.
///
/// Linux에서 개발하고 Windows로 출시하는 구조(ADR-0001)이므로, 측정값이 어느 타겟에서
/// 나온 것인지 혼동하지 않도록 명시한다.
fn target_triple() -> &'static str {
    // cfg 기반 판별. build.rs 없이 표준 기능만으로 얻을 수 있는 수준으로 유지한다.
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else {
        "unknown"
    }
}

/// 빌드 프로파일 이름을 반환한다.
///
/// 성능 수치는 릴리스 빌드에서만 유효하다. 디버그 빌드로 측정한 값을 게이트 판정에
/// 쓰는 사고를 막기 위해 실행 시점에 드러낸다.
fn build_profile() -> &'static str {
    if cfg!(debug_assertions) {
        "debug (성능 측정에 사용 금지)"
    } else {
        "release"
    }
}

/// 환경 정보를 표준 출력에 보고한다.
fn main() {
    println!("=== Phase 0 spike ===");
    println!("photo-core   : v{}", photo_core::version());
    println!("target       : {}", target_triple());
    println!("profile      : {}", build_profile());

    // 계층 구조가 실제로 연결되어 있는지 확인하는 최소 호출.
    let spec = EditSpec::neutral();
    println!(
        "edit spec    : exposure {:+.2} EV (neutral={})",
        spec.exposure_ev(),
        spec.is_neutral()
    );
    println!(
        "preview tier : interactive={} (목표 p95 < 16ms)",
        PipelineTier::Preview.is_interactive()
    );

    println!();
    println!("다음 단계: NVIDIA 드라이버 복구 후 wgpu 서피스 초기화 (roadmap_01 W1/W4)");
}
