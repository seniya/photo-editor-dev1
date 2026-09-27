//! 기본 제공 사전 설정. 공개 정밀 필드만 바꾸며 적용 전 상태에서 비누적으로 계산한다.
use crate::edit::EditSpec;

/// 정밀 입력/재현 표와 사전 설정이 공유하는 편집 스칼라. 카메라 곡선은 별도 의존성이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    /// 노출 EV.
    Exposure,
    /// 대비 기울기.
    Contrast,
    /// 섀도 조절.
    Shadows,
    /// 하이라이트 조절.
    Highlights,
    /// 하이라이트 여유.
    Headroom,
    /// 블랙 포인트.
    Black,
    /// 화이트 포인트.
    White,
    /// WB 따뜻함.
    Warmth,
    /// WB 색조.
    Tint,
    /// 자르기 왼쪽.
    Left,
    /// 자르기 위.
    Top,
    /// 자르기 오른쪽.
    Right,
    /// 자르기 아래.
    Bottom,
    /// 수평 각도.
    Angle,
    /// HSL 밴드와 채널(색상/채도/휘도).
    Hsl(usize, usize),
    /// 렌즈 왜곡/중심/비네팅 여섯 값.
    Lens(usize),
    /// 밝기/색 노이즈 강도·세부 보존.
    Denoise(usize),
    /// 선명화 강도/정수 반경/문턱값.
    Sharpen(usize),
    /// Lightroom Basic 확장 슬롯(흰색·검정 계열, 텍스처·부분 대비·안개 제거·생동감·채도).
    Basic(usize),
}

impl Field {
    /// 보고서와 수동 입력의 고정 순서. 레벨/구도는 전체 배열로 원자 검증한다.
    pub fn all() -> impl Iterator<Item = Self> {
        [
            Self::Exposure,
            Self::Contrast,
            Self::Shadows,
            Self::Highlights,
            Self::Headroom,
            Self::Black,
            Self::White,
            Self::Warmth,
            Self::Tint,
            Self::Left,
            Self::Top,
            Self::Right,
            Self::Bottom,
            Self::Angle,
        ]
        .into_iter()
        .chain((0..6).flat_map(|band| (0..3).map(move |channel| Self::Hsl(band, channel))))
        .chain((0..6).map(Self::Lens))
        .chain((0..3).map(Self::Denoise))
        .chain((0..3).map(Self::Sharpen))
        .chain((0..crate::basic::USED).map(Self::Basic))
    }

    /// 공개 정밀 도구의 표시 이름과 단위다.
    pub fn label(self) -> String {
        match self {
            Self::Exposure => "노출 EV".into(),
            Self::Contrast => "대비".into(),
            Self::Shadows => "섀도".into(),
            Self::Highlights => "하이라이트".into(),
            Self::Headroom => "하이라이트 여유".into(),
            Self::Black => "블랙 포인트".into(),
            Self::White => "화이트 포인트".into(),
            Self::Warmth => "따뜻함".into(),
            Self::Tint => "색조".into(),
            Self::Left => "자르기 왼쪽".into(),
            Self::Top => "자르기 위".into(),
            Self::Right => "자르기 오른쪽".into(),
            Self::Bottom => "자르기 아래".into(),
            Self::Angle => "수평 도".into(),
            Self::Hsl(b, c) if b < 6 && c < 3 => format!(
                "{} {}",
                ["적", "황", "녹", "청록", "청", "자홍"][b],
                ["색상 회전", "채도", "휘도"][c]
            ),
            Self::Hsl(_, _) => "지원하지 않는 HSL 필드".into(),
            Self::Sharpen(i) => ["선명화 강도", "선명화 반경 px", "선명화 문턱값"]
                .get(i)
                .unwrap_or(&"지원하지 않는 선명화 필드")
                .to_string(),
            Self::Denoise(i) => ["밝기 노이즈 감소", "색 노이즈 감소", "세부 보존"]
                .get(i)
                .unwrap_or(&"지원하지 않는 노이즈 필드")
                .to_string(),
            Self::Basic(i) => crate::basic::Slot::ALL
                .get(i)
                .map_or("지원하지 않는 Basic 필드", |slot| slot.label())
                .to_string(),
            Self::Lens(i) => [
                "렌즈 왜곡",
                "렌즈 중심 X",
                "렌즈 중심 Y",
                "비네팅 EV",
                "비네팅 반경",
                "비네팅 중간점",
            ]
            .get(i)
            .unwrap_or(&"지원하지 않는 렌즈 필드")
            .to_string(),
        }
    }

    /// 명세의 실제 f32 값을 반환한다. 유효하지 않은 HSL 식별은 거부한다.
    pub fn value(self, spec: &EditSpec) -> Option<f32> {
        Some(match self {
            Self::Exposure => spec.exposure_ev(),
            Self::Contrast => spec.contrast(),
            Self::Shadows => spec.shadows(),
            Self::Highlights => spec.highlights(),
            Self::Headroom => spec.highlight_headroom(),
            Self::Black => spec.black_point(),
            Self::White => spec.white_point(),
            Self::Warmth => spec.adjustments()[0],
            Self::Tint => spec.adjustments()[1],
            Self::Left => spec.adjustments()[2],
            Self::Top => spec.adjustments()[3],
            Self::Right => spec.adjustments()[4],
            Self::Bottom => spec.adjustments()[5],
            Self::Angle => spec.adjustments()[6],
            Self::Hsl(b, c) => *spec.hsl().get(b)?.get(c)?,
            Self::Lens(i) => *spec.lens().values().get(i)?,
            Self::Denoise(i) => *spec.denoise().values().get(i)?,
            Self::Sharpen(i) => *spec.sharpen().values().get(i)?,
            Self::Basic(i) => spec.basic().get(*crate::basic::Slot::ALL.get(i)?),
        })
    }
}

/// 현재 필드 전체 개수(44개 + Basic 확장 8개).
pub const FULL: usize = 44 + crate::basic::USED;

/// 모든 정밀 입력을 검증한 후 반환한다. 클램프/부분 적용으로 사용자의 값을 바꾸지 않는다.
pub fn from_values(base: &EditSpec, values: &[f32]) -> Result<EditSpec, &'static str> {
    if ![32, 38, 41, 44, FULL].contains(&values.len()) || values.iter().any(|v| !v.is_finite()) {
        return Err("32/38/41/44개 또는 Basic 확장 포함 52개 유한 숫자가 필요합니다.");
    }
    let mut result = *base;
    result.set_exposure_ev(values[0]);
    result.set_contrast(values[1]);
    result.set_shadows(values[2]);
    result.set_highlights(values[3]);
    result.set_highlight_headroom(values[4]);
    result.set_black_point(0.0);
    result.set_white_point(values[6]);
    result.set_black_point(values[5]);
    if !result.set_adjustments(values[7..14].try_into().unwrap()) {
        return Err("WB·자르기·수평 범위를 확인하세요.");
    }
    for (i, v) in values[14..32].as_chunks::<3>().0.iter().enumerate() {
        result.set_hsl_band(i, v[0], v[1], v[2]);
    }
    if values.len() >= 38 {
        result.set_lens(
            crate::lens::Lens::new(values[32..38].try_into().unwrap())
                .ok_or("렌즈 범위를 확인하세요.")?,
        );
    }
    result.set_denoise(if values.len() >= 41 {
        crate::denoise::Denoise::new(values[38..41].try_into().unwrap())
            .ok_or("노이즈 감소 범위를 확인하세요.")?
    } else {
        Default::default()
    });
    // 이전 개수(44개 이하)는 Basic 확장이 없던 시점의 기록이므로 중립으로 읽는다.
    let mut basic = crate::basic::Basic::default();
    if values.len() == FULL {
        for (slot, value) in crate::basic::Slot::ALL.iter().zip(&values[44..FULL]) {
            basic.set(*slot, *value);
        }
    }
    result.set_basic(basic);
    result.set_sharpen(if values.len() >= 44 {
        crate::sharpen::Sharpen::new(values[41..44].try_into().unwrap())
            .ok_or("선명화 범위를 확인하세요.")?
    } else {
        Default::default()
    });
    if Field::all()
        .zip(values)
        .any(|(field, value)| field.value(&result) != Some(*value))
    {
        return Err("정밀 값이 허용 범위를 벗어났습니다.");
    }
    Ok(result)
}

/// 설치된 고정 묶음. 최종 사진은 이 정의를 참조하지 않고 계산된 EditSpec으로 저장한다.
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    /// 영문 안정 식별자.
    pub id: &'static str,
    /// 정의 버전. 같은 ID의 수치를 바꿀 때 올린다.
    pub revision: u32,
    /// 사용자 이름.
    pub name: &'static str,
    /// 표현 의도와 포함 필드 설명.
    pub description: &'static str,
    /// 명시한 필드만 목표값으로 교체한다. 누락 필드는 보존한다.
    pub values: &'static [(Field, f32)],
}
impl Preset {
    /// 연속 스칼라만 B+t(P−B)로 계산한다. 0/100%는 정확한 끝값, 범위 밖은 오류다.
    pub fn apply(&self, base: &EditSpec, percent: u8) -> Result<EditSpec, &'static str> {
        if percent > 100 || self.id.is_empty() || self.revision == 0 {
            return Err("지원하지 않는 사전 설정 또는 강도입니다.");
        }
        let original: Vec<_> = Field::all().map(|f| f.value(base).unwrap()).collect();
        let mut values = original.clone();
        for (index, (field, target)) in self.values.iter().enumerate() {
            if !target.is_finite() || self.values[..index].iter().any(|(f, _)| f == field) {
                return Err("손상된 사전 설정 필드입니다.");
            }
            let slot = Field::all()
                .position(|f| f == *field)
                .ok_or("지원하지 않는 사전 설정 필드입니다.")?;
            values[slot] = *target;
        }
        // 낮은 강도가 잘못된 목표값을 숨기지 않도록 전체 목표를 먼저 원자 검증한다.
        from_values(base, &values)?;
        for (value, original) in values.iter_mut().zip(original) {
            *value = match percent {
                0 => original,
                100 => *value,
                _ => original + (f32::from(percent) / 100.0) * (*value - original),
            };
        }
        from_values(base, &values)
    }
}

use Field::*;

/// 자체 표현 후보 6개. 노출·구도·레벨·헤드룸·카메라 곡선을 포함하지 않는다.
pub const BUILT_INS: [Preset; 6] = [
    Preset {
        id: "studio.soft-contrast",
        revision: 1,
        name: "부드러운 대비",
        description: "명암을 완만하게 하고 밝은 영역을 조금 낮춥니다.",
        values: &[(Contrast, 0.88), (Shadows, 0.12), (Highlights, -0.12)],
    },
    Preset {
        id: "studio.warm",
        revision: 1,
        name: "따뜻한 색감",
        description: "상대 WB 따뜻함을 0.12로 조절합니다. 피부와 흰색을 확인하세요.",
        values: &[(Warmth, 0.12)],
    },
    Preset {
        id: "studio.calm",
        revision: 1,
        name: "차분한 색감",
        description: "대비와 여섯 색상 밴드의 채도를 낮춥니다.",
        values: &[
            (Contrast, 0.94),
            (Hsl(0, 1), -0.2),
            (Hsl(1, 1), -0.2),
            (Hsl(2, 1), -0.2),
            (Hsl(3, 1), -0.2),
            (Hsl(4, 1), -0.2),
            (Hsl(5, 1), -0.2),
        ],
    },
    Preset {
        id: "studio.vivid",
        revision: 1,
        name: "선명한 색감",
        description: "대비와 채도를 높입니다. 포화된 색과 밝은 영역을 확인하세요.",
        values: &[
            (Contrast, 1.14),
            (Hsl(0, 1), 0.15),
            (Hsl(1, 1), 0.15),
            (Hsl(2, 1), 0.15),
            (Hsl(3, 1), 0.15),
            (Hsl(4, 1), 0.15),
            (Hsl(5, 1), 0.15),
        ],
    },
    Preset {
        id: "studio.soft-mono",
        revision: 1,
        name: "부드러운 흑백",
        description: "여섯 밴드의 채도를 없애고 명암을 완만하게 합니다. 100%에서 흑백입니다.",
        values: &[
            (Contrast, 0.9),
            (Hsl(0, 1), -1.0),
            (Hsl(1, 1), -1.0),
            (Hsl(2, 1), -1.0),
            (Hsl(3, 1), -1.0),
            (Hsl(4, 1), -1.0),
            (Hsl(5, 1), -1.0),
        ],
    },
    Preset {
        id: "studio.contrast-mono",
        revision: 1,
        name: "대비 있는 흑백",
        description: "여섯 밴드의 채도를 없애고 명암을 강조합니다. 100%에서 흑백입니다.",
        values: &[
            (Contrast, 1.25),
            (Hsl(0, 1), -1.0),
            (Hsl(1, 1), -1.0),
            (Hsl(2, 1), -1.0),
            (Hsl(3, 1), -1.0),
            (Hsl(4, 1), -1.0),
            (Hsl(5, 1), -1.0),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// 전량 수동 숫자 입력이 비중립 구도/레벨에서도 정확히 같은 명세를 만든다.
    #[test]
    fn precision_roundtrip_and_atomic_invalid_values() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(0.7);
        spec.set_wb(0.33, -0.22);
        spec.set_adjustments([0.33, -0.22, 0.3, 0.2, 0.8, 0.7, 12.0]);
        spec.set_black_point(0.05);
        spec.set_white_point(0.6);
        spec.set_hsl_band(3, 0.12, -0.33333334, 0.02);
        let values: Vec<f32> = Field::all()
            .map(|f| f.value(&spec).unwrap().to_string().parse().unwrap())
            .collect();
        assert_eq!(from_values(&EditSpec::neutral(), &values).unwrap(), spec);
        for (slot, value) in [(0, f32::NAN), (1, 10.0), (5, 0.9), (9, 0.99), (16, -2.0)] {
            let mut invalid = values.clone();
            invalid[slot] = value;
            assert!(from_values(&spec, &invalid).is_err());
        }
    }

    /// 값 교체·강도 양끝·같은 기준의 후보 왕복과 비포함 필드 보존을 확인한다.
    #[test]
    fn built_ins_are_bounded_non_accumulating_and_preserve_exclusions() {
        let mut base = EditSpec::neutral();
        base.set_exposure_ev(1.4);
        base.set_wb(-0.4, 0.15);
        base.set_contrast(1.4);
        base.set_hsl_band(0, 0.04, 0.3, 0.12);
        base.set_adjustments([-0.4, 0.15, 0.1, 0.2, 0.8, 0.9, 3.0]);
        base.set_camera_look(crate::camera_look::CameraLook::new(std::array::from_fn(
            |i| [(i as u32 * 65535 / 32) as u16; 3],
        )));
        for preset in BUILT_INS {
            assert_eq!(preset.apply(&base, 0).unwrap(), base);
            assert!(preset.apply(&base, 101).is_err());
            for amount in [1, 33, 50, 99, 100] {
                let first = preset.apply(&base, amount).unwrap();
                let _ = BUILT_INS[3].apply(&base, amount).unwrap();
                assert_eq!(preset.apply(&base, amount).unwrap(), first);
                assert_eq!(first.camera_look(), base.camera_look());
                for field in Field::all()
                    .filter(|f| !preset.values.iter().any(|(included, _)| included == f))
                {
                    assert_eq!(field.value(&base), field.value(&first));
                }
            }
            let applied = preset.apply(&base, 100).unwrap();
            assert_eq!(preset.apply(&applied, 100).unwrap(), applied);
        }
        assert_eq!(BUILT_INS[0].apply(&base, 50).unwrap().contrast(), 1.14);
    }

    /// 미지원/손상 정의는 낮은 강도에서도 부분 적용하지 않는다.
    #[test]
    fn invalid_definitions_do_not_hide_behind_zero_strength() {
        for values in [
            &[(Contrast, 4.0)][..],
            &[(Contrast, 1.1), (Contrast, 1.2)],
            &[(Hsl(6, 0), 0.1)],
            &[(Shadows, f32::NAN)],
        ] {
            let preset = Preset {
                id: "bad",
                revision: 1,
                name: "bad",
                description: "bad",
                values,
            };
            assert!(preset.apply(&EditSpec::neutral(), 0).is_err());
        }
    }
}
