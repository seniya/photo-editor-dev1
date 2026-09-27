//! 사용자가 선택한 보정 그룹만 복사한다. 사진 식별과 선별 정보는 다루지 않는다.
use crate::edit::EditSpec;

/// 복사할 편집 그룹. 장면별 카메라 외관 근사 곡선은 전송하지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyGroups {
    /// 사용자 상대 WB.
    pub wb: bool,
    /// 노출·톤·레벨.
    pub tone: bool,
    /// 여섯 색상 밴드.
    pub hsl: bool,
    /// 수평·정규화 구도. 기본 제외.
    pub crop: bool,
    /// 사진/렌즈별 수동 보정. 기본 제외하며 명시적으로 복사한다.
    pub lens: bool,
    /// 수동 노이즈 감소. 기본 제외.
    pub denoise: bool,
    /// 선명화의 명시적 포함.
    pub sharpen: bool,
    /// 원본 정규화 좌표로 대상 마스크 전체 교체. 기본 제외.
    pub masks: bool,
}

impl Default for CopyGroups {
    /// 구도를 제외한 전역 보정부터 복사한다.
    fn default() -> Self {
        Self {
            wb: true,
            tone: true,
            hsl: true,
            crop: false,
            lens: false,
            denoise: false,
            sharpen: false,
            masks: false,
        }
    }
}

impl CopyGroups {
    /// 확장 그룹까지 포함해 명시한 보정이 하나라도 있는지 공통 판정한다.
    pub fn any(self) -> bool {
        self.wb
            || self.tone
            || self.hsl
            || self.crop
            || self.lens
            || self.denoise
            || self.sharpen
            || self.masks
    }

    /// 선택한 그룹만 대상 명세에 적용하고 그 밖의 값은 보존한다.
    pub fn apply(self, source: &EditSpec, target: &EditSpec) -> EditSpec {
        let mut result = *target;
        if self.masks {
            result.set_masks(source.masks());
        }
        if self.sharpen {
            result.set_sharpen(source.sharpen());
        }
        if self.denoise {
            result.set_denoise(source.denoise());
        }
        if self.lens {
            result.set_lens(source.lens());
        }
        let mut a = target.adjustments();
        let src = source.adjustments();
        if self.wb {
            a[..2].copy_from_slice(&src[..2]);
        }
        if self.crop {
            a[2..].copy_from_slice(&src[2..]);
        }
        result.set_adjustments(a);
        if self.tone {
            result.set_exposure_ev(source.exposure_ev());
            result.set_contrast(source.contrast());
            result.set_shadows(source.shadows());
            result.set_highlights(source.highlights());
            result.set_highlight_headroom(source.highlight_headroom());
            result.set_black_point(0.0);
            result.set_white_point(source.white_point());
            result.set_black_point(source.black_point());
        }
        if self.hsl {
            result.set_color_edit(source.color_edit());
            for (i, v) in source.hsl().iter().enumerate() {
                result.set_hsl_band(i, v[0], v[1], v[2]);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 기본 복사는 대상 구도를 보존하고 명시한 구도 복사만 이를 변경한다.
    #[test]
    fn selected_groups_preserve_geometry() {
        let mut source = EditSpec::neutral();
        source.set_wb(0.4, -0.2);
        source.set_exposure_ev(1.0);
        let mut target = EditSpec::neutral();
        target.set_adjustments([0.0, 0.0, 0.1, 0.2, 0.9, 0.8, 3.0]);
        let copied = CopyGroups::default().apply(&source, &target);
        assert_eq!(&copied.adjustments()[2..], &target.adjustments()[2..]);
        assert_eq!(copied.exposure_ev(), 1.0);
        assert_eq!(
            CopyGroups {
                crop: true,
                ..Default::default()
            }
            .apply(&source, &target),
            source
        );
    }
}
