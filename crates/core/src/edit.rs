//! 논파괴 편집 명세(edit spec).
//!
//! 원본 픽셀은 절대 변경하지 않고 "무엇을 어떻게 바꿀지"만 값으로 기술한다는 것이
//! 이 프로젝트의 확정된 원칙이다(project.md §4.3). 이 모듈은 그 명세의 최소 형태를
//! 정의한다.
//!
//! 현재는 Phase 0 스파이크에 필요한 노출(exposure)만 담는다. 톤 커브·컬러 그레이딩·
//! 마스크 등은 각각 Phase 1 이후 과제이며, 이 구조체를 확장하는 방식으로 추가한다.

/// 노출 보정의 하한값 (EV).
pub const EXPOSURE_EV_MIN: f32 = -5.0;

/// 노출 보정의 상한값 (EV).
pub const EXPOSURE_EV_MAX: f32 = 5.0;

/// 한 장의 사진에 적용할 편집 명세.
///
/// 이 구조체 자체는 픽셀을 알지 못한다. 렌더링 계층(`photo-gpu`)이 이 값을 읽어
/// 파이프라인 파라미터로 변환한다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditSpec {
    /// 노출 보정량 (EV, exposure value). 0.0이 원본 그대로를 뜻한다.
    exposure_ev: f32,
}

impl EditSpec {
    /// 아무 보정도 적용하지 않은 편집 명세를 만든다.
    ///
    /// 임포트 직후의 사진이 갖는 초기 상태이며, `Default`와 동일한 값을 돌려준다.
    pub fn neutral() -> Self {
        Self { exposure_ev: 0.0 }
    }

    /// 현재 노출 보정량(EV)을 반환한다.
    pub fn exposure_ev(&self) -> f32 {
        self.exposure_ev
    }

    /// 노출 보정량을 설정한다.
    ///
    /// 입력값은 [`EXPOSURE_EV_MIN`]~[`EXPOSURE_EV_MAX`] 범위로 클램프된다. UI 슬라이더가
    /// 범위를 벗어난 값을 보내더라도 렌더링 파이프라인이 비정상 파라미터를 받지 않도록
    /// 하기 위함이다. `NaN`은 무시하고 기존 값을 유지한다 — 슬라이더 드래그 중 발생한
    /// 계산 오류가 편집 상태를 오염시키는 것을 막는다.
    pub fn set_exposure_ev(&mut self, ev: f32) {
        if ev.is_nan() {
            return;
        }
        self.exposure_ev = ev.clamp(EXPOSURE_EV_MIN, EXPOSURE_EV_MAX);
    }

    /// 원본과 동일한 결과를 내는 명세인지 판단한다.
    ///
    /// 참이면 렌더링 계층이 보정 단계를 건너뛸 수 있어, 임포트 직후 그리드를 그릴 때
    /// 불필요한 연산을 피할 수 있다.
    pub fn is_neutral(&self) -> bool {
        self.exposure_ev == 0.0
    }
}

impl Default for EditSpec {
    /// 보정 없는 상태를 기본값으로 삼는다.
    fn default() -> Self {
        Self::neutral()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 초기 상태는 보정이 없는 중립 상태여야 한다.
    #[test]
    fn neutral_spec_has_no_adjustment() {
        let spec = EditSpec::neutral();
        assert_eq!(spec.exposure_ev(), 0.0);
        assert!(spec.is_neutral());
        assert_eq!(spec, EditSpec::default());
    }

    /// 범위 안의 값은 그대로 저장되어야 한다.
    #[test]
    fn exposure_within_range_is_stored_as_is() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.25);
        assert_eq!(spec.exposure_ev(), 1.25);
        assert!(!spec.is_neutral());
    }

    /// 범위를 벗어난 값은 경계값으로 클램프되어야 한다.
    #[test]
    fn exposure_out_of_range_is_clamped() {
        let mut spec = EditSpec::neutral();

        spec.set_exposure_ev(100.0);
        assert_eq!(spec.exposure_ev(), EXPOSURE_EV_MAX);

        spec.set_exposure_ev(-100.0);
        assert_eq!(spec.exposure_ev(), EXPOSURE_EV_MIN);
    }

    /// NaN 입력은 무시하고 직전 값을 유지해야 한다.
    #[test]
    fn nan_exposure_is_ignored() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(2.0);
        spec.set_exposure_ev(f32::NAN);
        assert_eq!(spec.exposure_ev(), 2.0);
    }
}
