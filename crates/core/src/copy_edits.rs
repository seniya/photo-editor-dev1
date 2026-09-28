//! 사용자가 선택한 보정 그룹만 복사한다. 사진 식별과 선별 정보는 다루지 않는다.
use crate::edit::EditSpec;

/// 복사할 편집 그룹. 장면별 카메라 외관 근사 곡선은 전송하지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyGroups {
    /// 사용자 상대 WB.
    pub wb: bool,
    /// 노출·톤·레벨·흰색/검정 계열·텍스처·부분 대비·안개 제거.
    pub tone: bool,
    /// 여섯 색상 밴드·자유 곡선·생동감·채도.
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
    /// Lightroom Previous: 마스크를 뺀 모든 보정(구도·렌즈·디테일 포함).
    pub fn previous() -> Self {
        Self {
            wb: true,
            tone: true,
            hsl: true,
            crop: true,
            lens: true,
            denoise: true,
            sharpen: true,
            masks: false,
        }
    }

    /// Lightroom Sync의 "변경 항목만": 중립에서 바뀐 그룹만 고른다. 마스크·구도는 사진마다 달라 뺀다.
    pub fn modified(spec: &EditSpec) -> Self {
        let neutral = EditSpec::neutral();
        // 그룹 하나만 중립에 옮겼을 때 달라지면 그 그룹은 바뀐 것이다(적용 규칙과 같은 기준).
        let changed = |group: Self| group.apply(spec, &neutral) != neutral;
        let none = Self {
            wb: false,
            tone: false,
            hsl: false,
            crop: false,
            lens: false,
            denoise: false,
            sharpen: false,
            masks: false,
        };
        Self {
            wb: changed(Self { wb: true, ..none }),
            tone: changed(Self { tone: true, ..none }),
            hsl: changed(Self { hsl: true, ..none }),
            lens: changed(Self { lens: true, ..none }),
            denoise: changed(Self {
                denoise: true,
                ..none
            }),
            sharpen: changed(Self {
                sharpen: true,
                ..none
            }),
            ..none
        }
    }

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
            result.set_mask_locals(source.mask_locals());
            // 점 제거는 사진마다 위치가 달라 마스크와 함께 옮긴다(Lightroom 복사 대화상자의 Spot Removal).
            result.set_spots(source.spots());
            result.set_extra_masks(source.extra_masks(), source.extra_mask_locals());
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
        // Basic 확장: 흰색·검정·텍스처·부분 대비·안개 제거는 톤, 생동감·채도는 색 그룹을 따른다.
        let mut basic = target.basic();
        for slot in crate::basic::Slot::ALL {
            let color = matches!(
                slot,
                crate::basic::Slot::Vibrance
                    | crate::basic::Slot::Saturation
                    | crate::basic::Slot::Monochrome
            );
            if (color && self.hsl) || (!color && self.tone) {
                basic.set(slot, source.basic().get(slot));
            }
        }
        // 확장 층: 주황·보라 밴드는 색 그룹, 파라메트릭 곡선은 톤 그룹과 함께 옮긴다.
        let mut extension = result.extension();
        for slot in crate::extension::Slot::ALL {
            let color = (slot as usize) < 6;
            // 원근 변형(13~16)은 구도 그룹을 따른다.
            let transform = (13..17).contains(&(slot as usize));
            if (transform && self.crop)
                || (!transform && color && self.hsl)
                || (!transform && !color && self.tone)
            {
                extension.set(slot, source.extension().get(slot));
            }
        }
        result.set_extension(extension);
        // 자르기 후 효과(비네팅·그레인)는 톤 그룹과 함께 옮긴다.
        if self.tone {
            for effect in crate::basic::Effect::ALL {
                basic.set_effect(effect, source.basic().effect(effect));
            }
        }
        // 사용자 방향(90° 회전·뒤집기)은 구도와 함께 옮긴다.
        if self.crop {
            basic.set_orientation_code(source.basic().orientation_code());
        }
        result.set_basic(basic);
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

    /// 확장 층: 주황·보라는 색 그룹, 파라메트릭 곡선은 톤 그룹과 함께 옮긴다.
    #[test]
    fn extension_follows_color_and_tone_groups() {
        use crate::extension::{Extension, Slot};
        let mut source = EditSpec::neutral();
        let mut ext = Extension::default();
        ext.set(Slot::PurpleHue, 0.1);
        ext.set(Slot::CurveLights, 0.5);
        source.set_extension(ext);
        let tone_only = CopyGroups {
            hsl: false,
            ..CopyGroups::default()
        }
        .apply(&source, &EditSpec::neutral());
        assert_eq!(tone_only.extension().get(Slot::CurveLights), 0.5);
        assert_eq!(tone_only.extension().get(Slot::PurpleHue), 0.0);
        let modified = CopyGroups::modified(&source);
        assert!(modified.hsl && modified.tone);
    }

    /// 사용자 방향은 구도 그룹과 함께 옮기고 톤 복사는 건드리지 않는다.
    #[test]
    fn orientation_follows_crop_group() {
        let mut source = EditSpec::neutral();
        source.reorient(crate::orientation::Orientation::ROTATE_CW);
        let target = EditSpec::neutral();
        let tone_only = CopyGroups::default().apply(&source, &target);
        assert_eq!(tone_only.user_orientation(), target.user_orientation());
        let all = CopyGroups::previous().apply(&source, &target);
        assert_eq!(
            all.user_orientation(),
            crate::orientation::Orientation::ROTATE_CW
        );
    }

    /// Previous는 마스크만 빼고 모두, Sync "변경 항목만"은 바뀐 그룹만 고른다.
    #[test]
    fn previous_and_modified_groups() {
        let p = CopyGroups::previous();
        assert!(p.crop && p.lens && !p.masks);
        let mut spec = EditSpec::neutral();
        assert!(!CopyGroups::modified(&spec).any());
        spec.set_exposure_ev(0.5);
        spec.set_wb(0.2, 0.0);
        let m = CopyGroups::modified(&spec);
        assert!(m.tone && m.wb && !m.hsl && !m.crop && !m.lens);
    }

    /// Basic 확장은 흰색·검정·외관이 톤, 생동감·채도가 색 그룹을 따른다.
    #[test]
    fn basic_extension_follows_tone_and_color_groups() {
        use crate::basic::{Basic, Slot};
        let mut source = EditSpec::neutral();
        let mut basic = Basic::default();
        basic.set(Slot::Whites, 0.5);
        basic.set(Slot::Vibrance, 0.7);
        source.set_basic(basic);
        let target = EditSpec::neutral();
        let tone_only = CopyGroups {
            hsl: false,
            ..Default::default()
        }
        .apply(&source, &target)
        .basic();
        assert_eq!(
            (tone_only.get(Slot::Whites), tone_only.get(Slot::Vibrance)),
            (0.5, 0.0)
        );
        let color_only = CopyGroups {
            tone: false,
            ..Default::default()
        }
        .apply(&source, &target)
        .basic();
        assert_eq!(
            (color_only.get(Slot::Whites), color_only.get(Slot::Vibrance)),
            (0.0, 0.7)
        );
    }
}
