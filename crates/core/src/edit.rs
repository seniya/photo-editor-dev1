//! 논파괴 편집 명세(edit spec).
//!
//! 원본 픽셀은 절대 변경하지 않고 "무엇을 어떻게 바꿀지"만 값으로 기술한다는 것이
//! 이 프로젝트의 확정된 원칙이다(project.md §4.3). 이 모듈은 그 명세의 최소 형태를
//! 정의한다.
//!
//! 현재는 노출과 대비를 담는다 — 현상 파이프라인이 실제로 지원하는 파라미터와 일치한다.
//! 컬러 그레이딩·마스크 등은 각각 이후 과제이며, 이 구조체를 확장하는 방식으로 추가한다.
//!
//! 명세를 파일로 남기는 형식은 [`crate::xmp`]가 담당한다.

/// 노출 보정의 하한값 (EV).
pub const EXPOSURE_EV_MIN: f32 = -5.0;

/// 노출 보정의 상한값 (EV).
pub const EXPOSURE_EV_MAX: f32 = 5.0;

/// 대비(톤 곡선 기울기)의 하한값.
///
/// 0 이하는 계조를 한 점으로 접거나 뒤집으므로 허용하지 않는다. 0.2는 매우 평평한
/// 곡선이며 실용적 하한이다.
pub const CONTRAST_MIN: f32 = 0.2;

/// 대비의 상한값.
///
/// 3.0은 매우 강한 S자 곡선이다. 그 이상은 계조가 뭉개져 쓸 수 없다.
pub const CONTRAST_MAX: f32 = 3.0;

/// 대비의 중립값. 이 값에서 톤 곡선이 항등이 된다 (ADR-0007 D2).
pub const CONTRAST_NEUTRAL: f32 = 1.0;

/// 섀도·하이라이트 보정의 절댓값 상한.
///
/// 셰이더의 영역 가중 보정이 이 범위를 전제로 단조성을 보장한다 — 계수 상한을 넘으면
/// 계조가 뒤집힐 수 있다.
pub const REGION_ADJUST_LIMIT: f32 = 1.0;

/// 한 장의 사진에 적용할 편집 명세.
///
/// 이 구조체 자체는 픽셀을 알지 못한다. 렌더링 계층(`photo-gpu`)이 이 값을 읽어
/// 파이프라인 파라미터로 변환한다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditSpec {
    /// 노출 보정량 (EV, exposure value). 0.0이 원본 그대로를 뜻한다.
    exposure_ev: f32,
    /// 톤 곡선의 로그 공간 기울기. 1.0에서 곡선이 항등이다 (ADR-0007 D2).
    contrast: f32,
    /// 섀도 보정 (−1 ~ +1). 0이 중립이다.
    shadows: f32,
    /// 하이라이트 보정 (−1 ~ +1). 0이 중립이다.
    highlights: f32,
}

impl EditSpec {
    /// 아무 보정도 적용하지 않은 편집 명세를 만든다.
    ///
    /// 임포트 직후의 사진이 갖는 초기 상태이며, `Default`와 동일한 값을 돌려준다.
    pub fn neutral() -> Self {
        Self {
            exposure_ev: 0.0,
            contrast: CONTRAST_NEUTRAL,
            shadows: 0.0,
            highlights: 0.0,
        }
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

    /// 현재 대비(톤 곡선 기울기)를 반환한다.
    pub fn contrast(&self) -> f32 {
        self.contrast
    }

    /// 대비를 설정한다.
    ///
    /// [`CONTRAST_MIN`]~[`CONTRAST_MAX`] 범위로 클램프하고 `NaN`은 무시한다. 노출과
    /// 같은 이유다 — 슬라이더가 보낸 비정상 값이 편집 상태를 오염시키지 않게 한다.
    pub fn set_contrast(&mut self, contrast: f32) {
        if contrast.is_nan() {
            return;
        }
        self.contrast = contrast.clamp(CONTRAST_MIN, CONTRAST_MAX);
    }

    /// 섀도 보정량.
    pub fn shadows(&self) -> f32 {
        self.shadows
    }

    /// 하이라이트 보정량.
    pub fn highlights(&self) -> f32 {
        self.highlights
    }

    /// 섀도 보정을 설정한다. 범위로 클램프하고 `NaN`은 무시한다.
    pub fn set_shadows(&mut self, value: f32) {
        if value.is_nan() {
            return;
        }
        self.shadows = value.clamp(-REGION_ADJUST_LIMIT, REGION_ADJUST_LIMIT);
    }

    /// 하이라이트 보정을 설정한다. 범위로 클램프하고 `NaN`은 무시한다.
    pub fn set_highlights(&mut self, value: f32) {
        if value.is_nan() {
            return;
        }
        self.highlights = value.clamp(-REGION_ADJUST_LIMIT, REGION_ADJUST_LIMIT);
    }

    /// 원본과 동일한 결과를 내는 명세인지 판단한다.
    ///
    /// 참이면 렌더링 계층이 보정 단계를 건너뛸 수 있어, 임포트 직후 그리드를 그릴 때
    /// 불필요한 연산을 피할 수 있다.
    pub fn is_neutral(&self) -> bool {
        self.exposure_ev == 0.0
            && self.contrast == CONTRAST_NEUTRAL
            && self.shadows == 0.0
            && self.highlights == 0.0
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
        assert_eq!(spec.contrast(), CONTRAST_NEUTRAL);
        assert!(spec.is_neutral());
        assert_eq!(spec, EditSpec::default());
    }

    /// 대비도 범위로 클램프되고 NaN은 무시되어야 한다.
    #[test]
    fn contrast_is_clamped_and_nan_safe() {
        let mut spec = EditSpec::neutral();
        spec.set_contrast(1.5);
        assert_eq!(spec.contrast(), 1.5);
        assert!(!spec.is_neutral(), "대비가 1.0이 아니면 중립이 아니다");

        spec.set_contrast(100.0);
        assert_eq!(spec.contrast(), CONTRAST_MAX);
        spec.set_contrast(-1.0);
        assert_eq!(spec.contrast(), CONTRAST_MIN);

        spec.set_contrast(f32::NAN);
        assert_eq!(spec.contrast(), CONTRAST_MIN, "NaN은 무시된다");
    }

    /// 섀도·하이라이트도 범위로 클램프되고 NaN에 안전해야 한다.
    #[test]
    fn region_adjustments_are_clamped_and_nan_safe() {
        let mut spec = EditSpec::neutral();
        spec.set_shadows(0.4);
        spec.set_highlights(-0.6);
        assert_eq!(spec.shadows(), 0.4);
        assert_eq!(spec.highlights(), -0.6);
        assert!(!spec.is_neutral());

        spec.set_shadows(9.0);
        assert_eq!(spec.shadows(), REGION_ADJUST_LIMIT);
        spec.set_highlights(-9.0);
        assert_eq!(spec.highlights(), -REGION_ADJUST_LIMIT);

        spec.set_shadows(f32::NAN);
        assert_eq!(spec.shadows(), REGION_ADJUST_LIMIT, "NaN은 무시된다");
    }

    /// 섀도나 하이라이트만 바뀌어도 중립이 아니어야 한다.
    ///
    /// `is_neutral`이 일부만 보면 그 보정이 걸린 사진의 처리를 건너뛰어 **편집이
    /// 사라진 것처럼** 보인다.
    #[test]
    fn region_adjustment_alone_breaks_neutrality() {
        let mut a = EditSpec::neutral();
        a.set_shadows(0.2);
        assert!(!a.is_neutral());

        let mut b = EditSpec::neutral();
        b.set_highlights(-0.2);
        assert!(!b.is_neutral());
    }

    /// 대비만 바뀌어도 중립이 아니어야 한다.
    ///
    /// `is_neutral`이 노출만 보면 대비가 걸린 사진의 보정 단계를 건너뛰어 **편집이
    /// 사라진 것처럼** 보인다.
    #[test]
    fn contrast_alone_breaks_neutrality() {
        let mut spec = EditSpec::neutral();
        spec.set_contrast(1.3);
        assert!(!spec.is_neutral());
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
