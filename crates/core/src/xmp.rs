//! XMP 사이드카 — 편집 명세를 파일로 남기고 되읽는다.
//!
//! ## 왜 XMP인가
//!
//! `project.md`가 내세우는 약속이 **"언제든 이 제품을 떠날 수 있다"** 는 것이다. 편집
//! 내용이 우리 전용 데이터베이스에만 있으면 그 약속은 지켜지지 않는다. XMP는 Adobe가
//! 정의하고 사진 도구 전반이 읽는 형식이므로, 사이드카로 남겨 두면 다른 도구가 최소한
//! **무엇을 했는지 알 수 있다.**
//!
//! Phase 1에서는 카탈로그 DB가 없으므로 XMP가 **유일한 영속 저장소**다.
//!
//! ## 호환 범위 — 어디까지 맞추고 어디부터 맞추지 않는가
//!
//! Lightroom과의 완전 호환은 비현실적이다. 파라미터의 의미가 서로 다르고, 맞추려 들면
//! 우리 파이프라인을 남의 구현에 종속시킨다. 그래서 **명시적으로 갈랐다.**
//!
//! | 항목 | 처리 | 이유 |
//! |---|---|---|
//! | 노출 | `crs:Exposure2012`와 우리 네임스페이스에 **모두** 기록 | 둘 다 EV 단위라 의미가 일치한다. 다른 도구가 읽어도 맞다 |
//! | 대비 | **우리 네임스페이스에만** 기록 | Lightroom의 `crs:Contrast2012`는 −100~100의 다른 정의다. 값을 억지로 옮기면 다른 도구가 **틀린 결과를 확신을 갖고** 렌더링한다 |
//!
//! 두 번째가 이 설계의 핵심 판단이다. **의미가 다른 값을 같은 태그에 쓰지 않는다** —
//! 호환의 겉모습을 얻는 대가로 정확성을 잃기 때문이다. 읽을 때 우리 네임스페이스가
//! 없으면 `crs:Exposure2012`만이라도 살린다.
//!
//! ## 읽기 구현의 한계
//!
//! 이 모듈은 **일반 XML 파서가 아니다.** 이름으로 속성을 찾는 좁은 추출기이며, XMP가
//! 쓰는 두 형태를 모두 지원한다.
//!
//! - 속성 형태: `<rdf:Description crs:Exposure2012="1.5"/>`
//! - 요소 형태: `<crs:Exposure2012>1.5</crs:Exposure2012>`
//!
//! 지원하지 않는 것: 네임스페이스 접두사 재정의, CDATA, 엔티티 참조, 주석 안의 유사
//! 속성. 우리가 쓴 파일은 항상 왕복하며, 외부 파일 읽기는 **최선 노력**이다. 그 한계를
//! 감추지 않기 위해 여기에 적는다.

use crate::edit::EditSpec;

/// 우리 파라미터를 담는 XMP 네임스페이스 URI.
///
/// ⚠️ **출시 전에 확정해야 한다.** 네임스페이스 URI는 파일 호환성의 약속이므로 한 번
/// 배포되면 바꿀 수 없다 — 바꾸면 이전에 저장한 사이드카를 읽지 못한다. 제품명이
/// 정해지지 않았으므로(OWNER-ACTIONS #6) 지금은 개발용 값을 쓴다.
pub const NS_URI: &str = "http://ns.photo-editor-dev1.local/develop/1.0/";

/// 우리 네임스페이스의 접두사.
pub const NS_PREFIX: &str = "pdev";

/// Adobe Camera Raw 네임스페이스 URI. 노출 상호 운용에만 쓴다.
const CRS_URI: &str = "http://ns.adobe.com/camera-raw-settings/1.0/";

/// XMP를 읽지 못한 이유.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmpError {
    /// XMP 문서로 보이지 않는다.
    NotXmp,
    /// 우리가 아는 편집 속성이 하나도 없다.
    NoKnownProperties,
    /// 속성 값을 수로 해석할 수 없다.
    InvalidValue {
        /// 문제가 된 속성 이름.
        property: String,
        /// 읽은 원본 문자열.
        value: String,
    },
}

impl std::fmt::Display for XmpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotXmp => f.write_str("XMP 문서가 아닙니다"),
            Self::NoKnownProperties => {
                f.write_str("아는 편집 속성이 없습니다 (다른 도구의 XMP일 수 있습니다)")
            }
            Self::InvalidValue { property, value } => {
                write!(f, "{property}의 값을 수로 해석할 수 없습니다: {value:?}")
            }
        }
    }
}

impl std::error::Error for XmpError {}

/// 사이드카 파일 이름을 만든다.
///
/// Lightroom과 같은 규약으로 **확장자를 바꾼다** — `photo.CR2` → `photo.xmp`. 붙이는
/// 방식(`photo.CR2.xmp`)을 쓰는 도구도 있으나, 널리 쓰이는 쪽을 따르는 편이 다른
/// 도구와 만날 확률이 높다.
///
/// **주의**: 같은 이름의 다른 형식이 한 폴더에 있으면 충돌한다 — `photo.CR2`와
/// `photo.JPG`가 같은 `photo.xmp`를 가리킨다. 이것은 규약 자체의 한계이며 Lightroom도
/// 같은 문제를 갖는다. 카탈로그가 생기는 Phase 2에서 다시 볼 항목이다.
///
/// 경로 조작이 아니라 이름만 다루므로 파일 시스템에 접근하지 않는다.
pub fn sidecar_name(image_name: &str) -> String {
    match image_name.rfind('.') {
        // 마지막 점이 맨 앞이면 확장자가 아니라 숨김 파일 이름이다 (`.profile`).
        Some(i) if i > 0 => format!("{}.xmp", &image_name[..i]),
        _ => format!("{image_name}.xmp"),
    }
}

/// 편집 명세를 XMP 문서로 만든다.
///
/// 출력은 사람이 읽을 수 있는 형태로 정렬한다. 사이드카는 사용자가 열어 볼 수 있는
/// 파일이고, 진단할 때 눈으로 확인하는 것이 중요하기 때문이다.
pub fn to_xmp(spec: &EditSpec) -> String {
    // 기존 여섯 자리 표현을 유지하되 실제 f32를 손실시키는 경우 왕복 가능한 숫자를 쓴다.
    let exposure = exact(spec.exposure_ev());
    let contrast = exact(spec.contrast());
    let shadows = exact(spec.shadows());
    let highlights = exact(spec.highlights());
    let headroom = exact(spec.highlight_headroom());
    // 색상 밴드는 한 줄에 하나씩, 밴드 이름을 태그에 넣는다. 사람이 열어 볼 수 있는
    // 파일이므로 `Hsl0`보다 `HslRed`가 낫다.
    let mut hsl = hsl_elements(spec);
    if !spec.masks().is_empty() {
        let values = spec
            .masks()
            .values()
            .iter()
            .map(f32::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        // 래스터 슬롯은 격자를 사이드카에 담지 않고 내용 주소만 적는다. 이전 앱이 주소를
        // 모르는 채 벡터 마스크로 읽지 않도록 별도 태그(V2)로 구분한다(ADR-0114).
        let version = if spec.masks().has_raster() { 2 } else { 1 };
        hsl.push_str(&format!(
            "   <{NS_PREFIX}:MasksV{version}>{values}</{NS_PREFIX}:MasksV{version}>\n"
        ));
    }
    if !spec.color_edit().is_identity() {
        let values = spec
            .color_edit()
            .values()
            .iter()
            .map(f32::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        hsl.push_str(&format!(
            "   <{NS_PREFIX}:ColorEditV2>{values}</{NS_PREFIX}:ColorEditV2>\n"
        ));
    }
    if !spec.basic().is_identity() {
        let values = spec
            .basic()
            .values()
            .iter()
            .map(f32::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        hsl.push_str(&format!(
            "   <{NS_PREFIX}:BasicV1>{values}</{NS_PREFIX}:BasicV1>\n"
        ));
    }
    if spec.denoise() != crate::denoise::Denoise::default() {
        let values = spec
            .denoise()
            .values()
            .iter()
            .map(f32::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        hsl.push_str(&format!(
            "   <{NS_PREFIX}:DenoiseV1>{values}</{NS_PREFIX}:DenoiseV1>\n"
        ));
    }
    if spec.sharpen() != crate::sharpen::Sharpen::default() {
        let values = spec
            .sharpen()
            .values()
            .iter()
            .map(f32::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        hsl.push_str(&format!(
            "   <{NS_PREFIX}:SharpenV1>{values}</{NS_PREFIX}:SharpenV1>\n"
        ));
    }
    if spec.lens() != crate::lens::Lens::default() {
        let values = spec
            .lens()
            .values()
            .iter()
            .map(f32::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        hsl.push_str(&format!(
            "   <{NS_PREFIX}:LensV1>{values}</{NS_PREFIX}:LensV1>\n"
        ));
    }
    if spec.adjustments() != EditSpec::neutral().adjustments() {
        let values = spec
            .adjustments()
            .iter()
            .map(f32::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        hsl.push_str(&format!(
            "   <{NS_PREFIX}:AdjustmentsV1>{values}</{NS_PREFIX}:AdjustmentsV1>\n"
        ));
    }
    let black_point = exact(spec.black_point());
    let white_point = exact(spec.white_point());
    let camera_look = spec
        .camera_look()
        .map(|look| {
            let values = look
                .samples()
                .iter()
                .flatten()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(" ");
            format!("   <{NS_PREFIX}:CameraLookV1>{values}</{NS_PREFIX}:CameraLookV1>\n")
        })
        .unwrap_or_default();

    format!(
        r#"<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:crs="{CRS_URI}"
    xmlns:{NS_PREFIX}="{NS_URI}">
   <!-- 노출은 EV 단위라 Adobe와 의미가 같다. 두 곳에 함께 기록한다. -->
   <crs:Exposure2012>{exposure}</crs:Exposure2012>
   <{NS_PREFIX}:ExposureEv>{exposure}</{NS_PREFIX}:ExposureEv>
   <!-- 대비는 로그 공간 기울기다. Adobe의 대비 태그는 -100~100의 다른 정의이므로
        그쪽에는 기록하지 않는다 — 의미가 다른 값을 같은 태그에 쓰면 다른 도구가 틀린
        결과를 확신을 갖고 렌더링하게 된다.
        (Adobe 태그 이름을 여기 적지 않는 이유는 태그를 문자열로 찾는 도구가 이 주석에
         걸리지 않게 하기 위해서다.) -->
   <{NS_PREFIX}:ContrastSlope>{contrast}</{NS_PREFIX}:ContrastSlope>
   <!-- 섀도·하이라이트도 우리 정의다. Adobe의 같은 이름 태그는 -100~100 범위이고
        곡선의 모양도 다르므로 그쪽에는 기록하지 않는다. §2.1의 원칙을 따른다. -->
   <{NS_PREFIX}:Shadows>{shadows}</{NS_PREFIX}:Shadows>
   <{NS_PREFIX}:Highlights>{highlights}</{NS_PREFIX}:Highlights>
   <{NS_PREFIX}:HighlightHeadroom>{headroom}</{NS_PREFIX}:HighlightHeadroom>
   <!-- 블랙·화이트 포인트는 선형 공간의 값이다. Adobe의 Blacks2012/Whites2012는
        -100~100의 다른 정의이므로 그쪽에는 기록하지 않는다. -->
   <{NS_PREFIX}:BlackPoint>{black_point}</{NS_PREFIX}:BlackPoint>
   <{NS_PREFIX}:WhitePoint>{white_point}</{NS_PREFIX}:WhitePoint>
   <!-- 색상 밴드별 조절. 값은 `색상회전 채도 휘도` 세 수다. 색상 회전은 회전 수이며
        1.0이 한 바퀴다. Adobe의 HSL 태그는 밴드 구성과 단위가 다르므로 그쪽에는
        기록하지 않는다 — §2.1의 원칙을 따른다. -->
{camera_look}{hsl}
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>
"#
    )
}

/// 기존 읽기 쉬운 표현이 값을 바꾸는 경우에만 f32의 정확한 최단 왕복 문자열을 쓴다.
fn exact(value: f32) -> String {
    let fixed = format!("{value:.6}");
    if fixed
        .parse::<f32>()
        .is_ok_and(|v| v.to_bits() == value.to_bits())
    {
        fixed
    } else {
        value.to_string()
    }
}

/// 색상 밴드 여섯 줄을 만든다.
///
/// 밴드 이름을 태그에 넣는 이유는 사이드카가 **사람이 열어 볼 수 있는 파일**이기
/// 때문이다. 번호만 있으면 어느 색인지 알 수 없다.
fn hsl_elements(spec: &EditSpec) -> String {
    let bands = spec.hsl();
    let mut out = String::new();
    for (name, v) in HSL_BAND_TAGS.iter().zip(&bands) {
        out.push_str(&format!(
            "   <{NS_PREFIX}:Hsl{name}>{} {} {}</{NS_PREFIX}:Hsl{name}>\n",
            exact(v[0]),
            exact(v[1]),
            exact(v[2])
        ));
    }
    // 마지막 줄바꿈은 템플릿이 넣는다.
    out.pop();
    out
}

/// 색상 밴드의 태그 이름. 60도 간격의 RGB 원색과 보색이다.
const HSL_BAND_TAGS: [&str; 6] = ["Red", "Yellow", "Green", "Cyan", "Blue", "Magenta"];

/// XMP 문서에서 편집 명세를 읽는다.
///
/// 우리 네임스페이스를 우선하고, 없으면 `crs:Exposure2012`로 되돌아간다. 다른 도구가
/// 만든 사이드카에서도 노출만이라도 살리기 위한 것이다.
///
/// 값의 범위 검사는 [`EditSpec`]의 설정자가 담당한다 — 파일이 범위를 벗어난 값을
/// 담고 있어도 클램프되어 파이프라인에 비정상 파라미터가 흘러가지 않는다.
pub fn from_xmp(text: &str) -> Result<EditSpec, XmpError> {
    if !text.contains("xmpmeta") && !text.contains("rdf:RDF") {
        return Err(XmpError::NotXmp);
    }

    let mut spec = EditSpec::neutral();
    let mut found = false;
    // V1은 벡터 슬롯만, V2는 래스터 슬롯을 하나 이상 담아야 한다. 둘 다 있으면 모호하므로 거부한다.
    let v1 = format!("{NS_PREFIX}:MasksV1");
    let v2 = format!("{NS_PREFIX}:MasksV2");
    let found_v1 = find_property(text, &v1).map(|raw| (v1, raw, false));
    let found_v2 = find_property(text, &v2).map(|raw| (v2, raw, true));
    if found_v1.is_some() && found_v2.is_some() {
        return Err(XmpError::InvalidValue {
            property: format!("{NS_PREFIX}:MasksV1/V2"),
            value: "both".into(),
        });
    }
    if let Some((tag, raw, raster)) = found_v1.or(found_v2) {
        let values = raw
            .split_whitespace()
            .map(|v| parse_number(&tag, v))
            .collect::<Result<Vec<_>, _>>()?;
        let masks = crate::masks::Masks::from_values(&values)
            .filter(|m| m.has_raster() == raster)
            .ok_or(XmpError::InvalidValue {
                property: tag,
                value: raw,
            })?;
        spec.set_masks(masks);
        found = true;
    }
    let tag = format!("{NS_PREFIX}:ColorEditV2");
    if let Some(raw) = find_property(text, &tag) {
        let values = raw
            .split_whitespace()
            .map(|v| parse_number(&tag, v))
            .collect::<Result<Vec<_>, _>>()?;
        let edit =
            crate::color_edit::ColorEdit::from_values(&values).ok_or(XmpError::InvalidValue {
                property: tag,
                value: raw,
            })?;
        spec.set_color_edit(edit);
        found = true;
    }
    let look_name = format!("{NS_PREFIX}:CameraLookV1");
    if let Some(raw) = find_property(text, &look_name) {
        let values: Result<Vec<u16>, _> = raw.split_whitespace().map(str::parse).collect();
        let look = values
            .ok()
            .filter(|v| v.len() == crate::camera_look::LOOK_POINTS * 3)
            .and_then(|v| {
                crate::camera_look::CameraLook::new(std::array::from_fn(|i| {
                    [v[i * 3], v[i * 3 + 1], v[i * 3 + 2]]
                }))
            });
        spec.set_camera_look(Some(look.ok_or(XmpError::InvalidValue {
            property: look_name,
            value: raw,
        })?));
        found = true;
    }

    // 노출: 우리 속성을 우선하고 없으면 Adobe 속성을 쓴다.
    let exposure_name = format!("{NS_PREFIX}:ExposureEv");
    let exposure = match find_property(text, &exposure_name) {
        Some(raw) => Some((exposure_name, raw)),
        None => {
            find_property(text, "crs:Exposure2012").map(|raw| ("crs:Exposure2012".to_string(), raw))
        }
    };
    if let Some((name, raw)) = exposure {
        spec.set_exposure_ev(parse_number(&name, &raw)?);
        found = true;
    }

    let contrast_name = format!("{NS_PREFIX}:ContrastSlope");
    if let Some(raw) = find_property(text, &contrast_name) {
        spec.set_contrast(parse_number(&contrast_name, &raw)?);
        found = true;
    }

    let shadows_name = format!("{NS_PREFIX}:Shadows");
    if let Some(raw) = find_property(text, &shadows_name) {
        spec.set_shadows(parse_number(&shadows_name, &raw)?);
        found = true;
    }

    let highlights_name = format!("{NS_PREFIX}:Highlights");
    if let Some(raw) = find_property(text, &highlights_name) {
        spec.set_highlights(parse_number(&highlights_name, &raw)?);
        found = true;
    }

    // 여유를 하이라이트 **뒤에** 읽는 순서 자체는 중요하지 않지만, 이름이 서로의
    // 접두사가 아닌지는 중요하다. `Highlights`와 `HighlightHeadroom`은 9번째 글자에서
    // 갈리므로 요소 검색(`<이름>`)이 서로를 잡지 않는다.
    let headroom_name = format!("{NS_PREFIX}:HighlightHeadroom");
    if let Some(raw) = find_property(text, &headroom_name) {
        spec.set_highlight_headroom(parse_number(&headroom_name, &raw)?);
        found = true;
    }

    // 화이트를 먼저 읽는다. 설정자가 서로를 밀어내므로 순서가 결과를 바꾼다 —
    // 블랙을 먼저 읽으면 기본 화이트(1.0)와 비교되어 밀리지 않지만, 반대는
    // 낮은 화이트가 블랙을 끌어내릴 수 있다.
    let white_name = format!("{NS_PREFIX}:WhitePoint");
    if let Some(raw) = find_property(text, &white_name) {
        spec.set_white_point(parse_number(&white_name, &raw)?);
        found = true;
    }
    let black_name = format!("{NS_PREFIX}:BlackPoint");
    if let Some(raw) = find_property(text, &black_name) {
        spec.set_black_point(parse_number(&black_name, &raw)?);
        found = true;
    }

    let tag = format!("{NS_PREFIX}:BasicV1");
    if let Some(raw) = find_property(text, &tag) {
        let values = raw
            .split_whitespace()
            .map(|v| parse_number(&tag, v))
            .collect::<Result<Vec<_>, _>>()?;
        let basic = crate::basic::Basic::from_values(&values).ok_or(XmpError::InvalidValue {
            property: tag,
            value: raw,
        })?;
        spec.set_basic(basic);
        found = true;
    }
    let tag = format!("{NS_PREFIX}:DenoiseV1");
    if let Some(raw) = find_property(text, &tag) {
        let values = raw
            .split_whitespace()
            .map(|v| parse_number(&tag, v))
            .collect::<Result<Vec<_>, _>>()?;
        let denoise = values
            .try_into()
            .ok()
            .and_then(crate::denoise::Denoise::new)
            .ok_or(XmpError::InvalidValue {
                property: tag,
                value: raw,
            })?;
        spec.set_denoise(denoise);
        found = true;
    }
    let tag = format!("{NS_PREFIX}:SharpenV1");
    if let Some(raw) = find_property(text, &tag) {
        let values = raw
            .split_whitespace()
            .map(|v| parse_number(&tag, v))
            .collect::<Result<Vec<_>, _>>()?;
        let sharpen = values
            .try_into()
            .ok()
            .and_then(crate::sharpen::Sharpen::new)
            .ok_or(XmpError::InvalidValue {
                property: tag,
                value: raw,
            })?;
        spec.set_sharpen(sharpen);
        found = true;
    }
    let tag = format!("{NS_PREFIX}:LensV1");
    if let Some(raw) = find_property(text, &tag) {
        let values = raw
            .split_whitespace()
            .map(|v| parse_number(&tag, v))
            .collect::<Result<Vec<_>, _>>()?;
        let lens = values
            .try_into()
            .ok()
            .and_then(crate::lens::Lens::new)
            .ok_or(XmpError::InvalidValue {
                property: tag,
                value: raw,
            })?;
        spec.set_lens(lens);
        found = true;
    }
    let tag = format!("{NS_PREFIX}:AdjustmentsV1");
    if let Some(raw) = find_property(text, &tag) {
        let values = raw
            .split_whitespace()
            .map(|v| parse_number(&tag, v))
            .collect::<Result<Vec<_>, _>>()?;
        let valid = values
            .try_into()
            .ok()
            .is_some_and(|v| spec.set_adjustments(v));
        if !valid {
            return Err(XmpError::InvalidValue {
                property: tag,
                value: raw,
            });
        }
        found = true;
    }

    for (band, name) in HSL_BAND_TAGS.iter().enumerate() {
        let tag = format!("{NS_PREFIX}:Hsl{name}");
        let Some(raw) = find_property(text, &tag) else {
            continue;
        };
        // 세 수가 공백으로 붙어 있다. 개수가 다르면 파일이 손상된 것이므로 거부한다.
        let parts: Vec<&str> = raw.split_whitespace().collect();
        if parts.len() != 3 {
            return Err(XmpError::InvalidValue {
                property: tag,
                value: raw,
            });
        }
        spec.set_hsl_band(
            band,
            parse_number(&tag, parts[0])?,
            parse_number(&tag, parts[1])?,
            parse_number(&tag, parts[2])?,
        );
        found = true;
    }

    if found {
        Ok(spec)
    } else {
        Err(XmpError::NoKnownProperties)
    }
}

/// 속성 값을 수로 해석한다.
fn parse_number(property: &str, raw: &str) -> Result<f32, XmpError> {
    raw.trim()
        .parse::<f32>()
        .map_err(|_| XmpError::InvalidValue {
            property: property.to_string(),
            value: raw.to_string(),
        })
}

/// 이름으로 속성 값을 찾는다. 속성 형태와 요소 형태를 모두 본다.
///
/// 일반 XML 파서가 아니다 — 모듈 문서의 "읽기 구현의 한계"를 참고한다.
fn find_property(text: &str, name: &str) -> Option<String> {
    find_as_element(text, name).or_else(|| find_as_attribute(text, name))
}

/// `<name>값</name>` 형태를 찾는다.
fn find_as_element(text: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].trim().to_string())
}

/// `name="값"` 형태를 찾는다.
///
/// 앞 글자를 확인해 **더 긴 이름의 접미사에 걸리는 것을 막는다** — `Contrast`를 찾을 때
/// `MyContrast="1"`에 걸리면 안 된다. XMP 속성 이름은 공백이나 인용부호 뒤에 온다.
fn find_as_attribute(text: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let mut from = 0usize;
    while let Some(rel) = text[from..].find(&needle) {
        let at = from + rel;
        let boundary_ok = at == 0
            || text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || c == '"' || c == '\'');
        let start = at + needle.len();
        if boundary_ok {
            let end = text[start..].find('"')? + start;
            return Some(text[start..end].trim().to_string());
        }
        from = start;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{CONTRAST_MAX, CONTRAST_NEUTRAL, EXPOSURE_EV_MAX};

    /// 중립 명세가 왕복해야 한다.
    #[test]
    fn basic_extension_round_trips_and_is_strict() {
        use crate::basic::{Basic, Slot};
        let mut spec = EditSpec::neutral();
        assert!(
            !to_xmp(&spec).contains("BasicV1"),
            "값이 없으면 쓰지 않는다"
        );
        let mut basic = Basic::default();
        basic.set(Slot::Whites, 0.3);
        basic.set(Slot::Saturation, -0.45);
        spec.set_basic(basic);
        let text = to_xmp(&spec);
        assert_eq!(from_xmp(&text).unwrap(), spec);
        let broken = text.replace("-0.45", "-1.45");
        assert!(matches!(
            from_xmp(&broken),
            Err(XmpError::InvalidValue { .. })
        ));
    }

    #[test]
    fn neutral_spec_round_trips() {
        let spec = EditSpec::neutral();
        let restored = from_xmp(&to_xmp(&spec)).expect("읽기");
        assert_eq!(restored, spec);
    }

    /// 값이 있는 명세가 왕복해야 한다 — E4의 핵심 조건이다.
    #[test]
    fn adjusted_spec_round_trips() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(-1.75);
        spec.set_contrast(1.42);
        spec.set_shadows(0.35);
        spec.set_highlights(-0.62);
        spec.set_highlight_headroom(1.41);
        spec.set_hsl_band(0, 0.05, -0.3, 0.2);
        spec.set_hsl_band(4, -0.1, 0.6, -0.15);
        spec.set_black_point(0.08);
        spec.set_white_point(0.85);

        let restored = from_xmp(&to_xmp(&spec)).expect("읽기");
        assert!(
            (restored.exposure_ev() - spec.exposure_ev()).abs() < 1e-5,
            "노출: {} vs {}",
            restored.exposure_ev(),
            spec.exposure_ev()
        );
        assert!(
            (restored.contrast() - spec.contrast()).abs() < 1e-5,
            "대비: {} vs {}",
            restored.contrast(),
            spec.contrast()
        );
        assert!(
            (restored.shadows() - spec.shadows()).abs() < 1e-5,
            "섀도: {} vs {}",
            restored.shadows(),
            spec.shadows()
        );
        assert_eq!(restored.hsl(), spec.hsl(), "색상 밴드가 왕복하지 않았다");
        assert!(
            (restored.highlight_headroom() - spec.highlight_headroom()).abs() < 1e-5,
            "여유가 왕복하지 않았다: {} vs {}",
            restored.highlight_headroom(),
            spec.highlight_headroom()
        );
        assert!(
            (restored.highlights() - spec.highlights()).abs() < 1e-5,
            "하이라이트: {} vs {}",
            restored.highlights(),
            spec.highlights()
        );
    }

    /// 섀도·하이라이트도 Adobe 태그에 기록해서는 안 된다.
    ///
    /// Adobe의 같은 이름 태그는 −100~100 범위이고 곡선 모양도 다르다. §2.1의 원칙을
    /// 섀도·하이라이트에도 적용한다는 것을 테스트로 고정한다.
    #[test]
    fn region_adjustments_are_not_written_to_adobe_namespace() {
        let mut spec = EditSpec::neutral();
        spec.set_shadows(0.5);
        spec.set_highlights(-0.5);
        let xmp = to_xmp(&spec);
        assert!(!xmp.contains("crs:Shadows"), "{xmp}");
        assert!(!xmp.contains("crs:Highlights"), "{xmp}");
        assert!(xmp.contains(&format!("{NS_PREFIX}:Shadows")), "{xmp}");
        assert!(xmp.contains(&format!("{NS_PREFIX}:Highlights")), "{xmp}");
    }

    /// 여러 값에서 왕복 오차가 허용 범위 안이어야 한다.
    ///
    /// 소수점 6자리로 기록하므로 f32의 정밀도를 넘지 않는다.
    #[test]
    fn round_trip_precision_holds_across_range() {
        for ev in [-5.0f32, -2.5, -0.333_33, 0.0, 0.75, 3.125, 5.0] {
            for contrast in [0.2f32, 0.85, 1.0, 1.333_33, 3.0] {
                let mut spec = EditSpec::neutral();
                spec.set_exposure_ev(ev);
                spec.set_contrast(contrast);
                let restored = from_xmp(&to_xmp(&spec)).expect("읽기");
                assert!(
                    (restored.exposure_ev() - ev).abs() < 1e-5
                        && (restored.contrast() - contrast).abs() < 1e-5,
                    "EV {ev} / 대비 {contrast} 왕복 실패: {restored:?}"
                );
            }
        }
    }

    /// 노출은 Adobe 태그에도 기록되어야 한다 — 상호 운용의 유일한 통로다.
    #[test]
    fn exposure_is_written_to_adobe_namespace() {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.5);
        let xmp = to_xmp(&spec);
        assert!(xmp.contains("crs:Exposure2012"), "{xmp}");
        assert!(xmp.contains("1.500000"), "{xmp}");
    }

    /// 대비는 Adobe 태그에 기록해서는 **안 된다.**
    ///
    /// `crs:Contrast2012`는 −100~100의 다른 정의다. 의미가 다른 값을 같은 태그에 쓰면
    /// 다른 도구가 틀린 결과를 확신을 갖고 렌더링한다. 이 설계 판단을 테스트로 고정한다.
    #[test]
    fn contrast_is_not_written_to_adobe_namespace() {
        let mut spec = EditSpec::neutral();
        spec.set_contrast(2.0);
        let xmp = to_xmp(&spec);
        assert!(
            !xmp.contains("crs:Contrast"),
            "대비를 Adobe 태그에 쓰면 안 된다:\n{xmp}"
        );
        assert!(xmp.contains("ContrastSlope"), "{xmp}");
    }

    /// 다른 도구의 XMP에서도 노출만이라도 살려야 한다.
    #[test]
    fn foreign_xmp_exposure_is_recovered() {
        let foreign = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    crs:Exposure2012="+0.85"
    crs:Contrast2012="+25"/>
 </rdf:RDF>
</x:xmpmeta>"#;
        let spec = from_xmp(foreign).expect("노출을 살려야 한다");
        assert!((spec.exposure_ev() - 0.85).abs() < 1e-5, "{spec:?}");
        // 대비는 정의가 달라 읽지 않는다 — 중립으로 남아야 한다.
        assert_eq!(spec.contrast(), CONTRAST_NEUTRAL);
    }

    /// 속성 형태와 요소 형태를 모두 읽어야 한다.
    #[test]
    fn both_attribute_and_element_forms_are_read() {
        let attribute = format!(
            r#"<rdf:RDF><rdf:Description {NS_PREFIX}:ExposureEv="2.0" {NS_PREFIX}:ContrastSlope="1.5"/></rdf:RDF>"#
        );
        let element = format!(
            r#"<rdf:RDF><rdf:Description><{NS_PREFIX}:ExposureEv>2.0</{NS_PREFIX}:ExposureEv><{NS_PREFIX}:ContrastSlope>1.5</{NS_PREFIX}:ContrastSlope></rdf:Description></rdf:RDF>"#
        );
        for (label, text) in [("속성", attribute), ("요소", element)] {
            let spec = from_xmp(&text).unwrap_or_else(|e| panic!("{label} 형태 읽기 실패: {e}"));
            assert!((spec.exposure_ev() - 2.0).abs() < 1e-5, "{label}");
            assert!((spec.contrast() - 1.5).abs() < 1e-5, "{label}");
        }
    }

    /// 더 긴 이름의 접미사에 걸리지 않아야 한다.
    ///
    /// `ExposureEv`를 찾을 때 `MyExposureEv`에 걸리면 남의 값을 읽는다. 경계 검사가
    /// 없으면 조용히 틀리는 종류다.
    #[test]
    fn attribute_search_respects_name_boundary() {
        let text = format!(
            r#"<rdf:RDF><rdf:Description other:MyExposureEv="9.0" {NS_PREFIX}:ExposureEv="1.0"/></rdf:RDF>"#
        );
        let spec = from_xmp(&text).expect("읽기");
        assert!(
            (spec.exposure_ev() - 1.0).abs() < 1e-5,
            "접미사에 걸렸다: {spec:?}"
        );
    }

    /// XMP가 아닌 입력은 거부해야 한다.
    #[test]
    fn non_xmp_input_is_rejected() {
        assert_eq!(from_xmp("그냥 텍스트"), Err(XmpError::NotXmp));
        assert_eq!(from_xmp(""), Err(XmpError::NotXmp));
    }

    /// 아는 속성이 없으면 그것을 알려야 한다.
    ///
    /// 조용히 중립 명세를 돌려주면 "편집이 없다"와 "읽지 못했다"를 구분할 수 없다.
    #[test]
    fn xmp_without_known_properties_reports_it() {
        let other = r#"<rdf:RDF><rdf:Description dc:title="사진"/></rdf:RDF>"#;
        assert_eq!(from_xmp(other), Err(XmpError::NoKnownProperties));
    }

    /// 수로 해석할 수 없는 값은 오류로 알려야 한다.
    #[test]
    fn invalid_number_is_reported_with_context() {
        let text =
            format!(r#"<rdf:RDF><rdf:Description {NS_PREFIX}:ExposureEv="밝게"/></rdf:RDF>"#);
        match from_xmp(&text) {
            Err(XmpError::InvalidValue { property, value }) => {
                assert!(property.contains("ExposureEv"), "{property}");
                assert_eq!(value, "밝게");
            }
            other => panic!("오류를 기대했다: {other:?}"),
        }
    }

    /// 범위를 벗어난 값은 클램프되어 들어와야 한다.
    ///
    /// 파일은 사용자가 편집할 수 있으므로 어떤 값이든 담길 수 있다. 파이프라인에
    /// 비정상 파라미터가 흘러가지 않게 하는 것이 `EditSpec` 설정자의 책임이며,
    /// XMP 읽기가 그것을 우회하지 않아야 한다.
    #[test]
    fn out_of_range_file_values_are_clamped() {
        let text = format!(
            r#"<rdf:RDF><rdf:Description {NS_PREFIX}:ExposureEv="999" {NS_PREFIX}:ContrastSlope="999"/></rdf:RDF>"#
        );
        let spec = from_xmp(&text).expect("읽기");
        assert_eq!(spec.exposure_ev(), EXPOSURE_EV_MAX);
        assert_eq!(spec.contrast(), CONTRAST_MAX);
    }

    /// 사이드카 이름은 확장자를 바꿔야 한다.
    #[test]
    fn sidecar_replaces_extension() {
        assert_eq!(sidecar_name("photo.CR2"), "photo.xmp");
        assert_eq!(sidecar_name("a.b.NEF"), "a.b.xmp");
        // 확장자가 없으면 붙인다.
        assert_eq!(sidecar_name("photo"), "photo.xmp");
        // 숨김 파일의 앞 점은 확장자 구분이 아니다.
        assert_eq!(sidecar_name(".profile"), ".profile.xmp");
    }

    /// 출력이 XMP 패킷 구조를 갖춰야 한다.
    ///
    /// 다른 도구가 읽을 수 있으려면 형식을 지켜야 한다. 구조가 깨지면 우리끼리만
    /// 읽히는 파일이 되어 "언제든 떠날 수 있다"는 약속이 무의미해진다.
    #[test]
    fn output_has_xmp_packet_structure() {
        let xmp = to_xmp(&EditSpec::neutral());
        assert!(xmp.starts_with("<?xpacket begin="), "{xmp}");
        assert!(xmp.contains("<x:xmpmeta"), "{xmp}");
        assert!(xmp.contains("<rdf:RDF"), "{xmp}");
        assert!(xmp.contains("<rdf:Description"), "{xmp}");
        assert!(xmp.contains(NS_URI), "{xmp}");
        assert!(xmp.trim_end().ends_with("<?xpacket end=\"w\"?>"), "{xmp}");
    }
}
