//! Lightroom 구조형 `crs:` 사본(G9): 점 제거 `RetouchInfo`, 선형·방사 마스크
//! `GradientBasedCorrections`·`CircularGradientBasedCorrections`.
//!
//! 정본은 `pdev:` 값이다. 이 사본은 Lightroom이 **무엇을 했는지 알도록** 쓰는 근사이며 렌더가
//! 같다고 약속하지 않는다(ADR-0136, ADR-0150). 좌표는 우리 값(활성 영역·센서 방향 정규 좌표)을
//! 그대로 쓴다. 브러시·래스터 마스크와 색(빨강·파랑 EV)은 옮기지 않는다.
//!
//! 읽기는 우리 값이 없는 Lightroom 사이드카에서만 한다. Lightroom이 쓰는 속성 형태
//! (`<rdf:li crs:What="Mask/Gradient" crs:ZeroX="…"/>`)만 지원한다.

use super::{XmpError, find_as_attribute, parse_number};
use crate::edit::EditSpec;
use crate::mask_locals::{Local, MaskLocals};
use crate::masks::{MASK_COUNT, Mask, Masks};
use crate::spots::{MAX_RADIUS, SPOT_COUNT, Spot, Spots};

/// 병합기가 원문 구조째 소유하는 `crs:` 태그.
pub const STRUCTURED: [&str; 3] = [
    "RetouchInfo",
    "GradientBasedCorrections",
    "CircularGradientBasedCorrections",
];

/// 로컬 보정과 Lightroom 이름(−1~1이 ±100). 대비는 기울기 척도라 따로 옮긴다.
const LOCALS: [(Local, &str); 8] = [
    (Local::Highlights, "LocalHighlights2012"),
    (Local::Shadows, "LocalShadows2012"),
    (Local::Whites, "LocalWhites2012"),
    (Local::Blacks, "LocalBlacks2012"),
    (Local::Texture, "LocalTexture"),
    (Local::Clarity, "LocalClarity2012"),
    (Local::Dehaze, "LocalDehaze"),
    (Local::Saturation, "LocalSaturation"),
];

/// Lightroom 로컬 노출 ±1이 ±4EV다.
const EXPOSURE_SCALE: f32 = 4.0;

/// 여섯 자리 소수.
fn f6(v: f32) -> String {
    format!("{v:.6}")
}

/// 구조형 사본 전체. 쓸 것이 없으면 빈 문자열이다.
pub(super) fn elements(spec: &EditSpec) -> String {
    let mut out = retouch(spec);
    let banks = [
        (spec.masks(), spec.mask_locals()),
        (spec.extra_masks(), spec.extra_mask_locals()),
    ];
    for (kind, tag) in [
        (1u32, "GradientBasedCorrections"),
        (2, "CircularGradientBasedCorrections"),
    ] {
        let items: Vec<String> = banks
            .iter()
            .flat_map(|(masks, locals)| {
                masks
                    .0
                    .iter()
                    .enumerate()
                    .filter(move |(_, m)| m.values()[0] == kind as f32)
                    .map(move |(i, m)| correction(*m, locals, i))
            })
            .collect();
        if !items.is_empty() {
            out.push_str(&format!(
                "   <crs:{tag}>\n    <rdf:Seq>\n{}    </rdf:Seq>\n   </crs:{tag}>\n",
                items.concat()
            ));
        }
    }
    out
}

/// 점 제거 목록(`centerX = …, spotType = heal` 문자열). 페더·불투명도는 Lightroom에 없다.
fn retouch(spec: &EditSpec) -> String {
    let list = spec.spots().list();
    if list.is_empty() {
        return String::new();
    }
    let mut out = String::from("   <crs:RetouchInfo>\n    <rdf:Seq>\n");
    for s in list {
        out.push_str(&format!(
            "     <rdf:li>centerX = {}, centerY = {}, radius = {}, sourceState = sourceSetExplicitly, sourceX = {}, sourceY = {}, spotType = {}</rdf:li>\n",
            f6(s.target[0]),
            f6(s.target[1]),
            f6(s.radius),
            f6(s.source[0]),
            f6(s.source[1]),
            if s.heal { "heal" } else { "clone" }
        ));
    }
    out.push_str("    </rdf:Seq>\n   </crs:RetouchInfo>\n");
    out
}

/// 마스크 하나의 보정 항목. 선형은 0·전체 지점, 방사는 둘레 사각형으로 옮긴다.
fn correction(mask: Mask, locals: &MaskLocals, index: usize) -> String {
    let v = mask.values();
    let mut attributes = vec![
        ("What", "Correction".to_string()),
        ("CorrectionAmount", f6(v[3])),
        (
            "CorrectionActive",
            if v[1] != 0.0 { "true" } else { "false" }.into(),
        ),
        ("LocalExposure2012", f6(v[9] / EXPOSURE_SCALE)),
        (
            "LocalContrast2012",
            f6(
                crate::edit::contrast_to_lightroom(2f32.powf(locals.get(index, Local::Contrast)))
                    / 100.0,
            ),
        ),
    ];
    for (local, name) in LOCALS {
        attributes.push((name, f6(locals.get(index, local))));
    }
    let (a, b) = ([v[4], v[5]], [v[6], v[7]]);
    let geometry: Vec<(&str, String)> = if v[0] == 1.0 {
        // 우리 선형은 a→b 사이 가운데에서 폭(v8)만큼 바뀐다. 반전이면 두 지점을 맞바꾼다.
        let width = v[8].max(0.0001);
        let at = |t: f32| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
        let (mut zero, mut full) = (at(0.5 - width / 2.0), at(0.5 + width / 2.0));
        if v[2] != 0.0 {
            std::mem::swap(&mut zero, &mut full);
        }
        vec![
            ("What", "Mask/Gradient".into()),
            ("MaskValue", "1.000000".into()),
            ("ZeroX", f6(zero[0])),
            ("ZeroY", f6(zero[1])),
            ("FullX", f6(full[0])),
            ("FullY", f6(full[1])),
        ]
    } else {
        // 반지름은 정규 좌표의 |b−a|다. Lightroom은 둘레 사각형(중심 ± 반지름)으로 쓴다.
        // 기존 Lightroom 방사 필터는 바깥에 적용하고 Flipped=True가 안쪽이다(가정, ADR-0150).
        let r = (b[0] - a[0]).hypot(b[1] - a[1]);
        vec![
            ("What", "Mask/CircularGradient".into()),
            ("MaskValue", "1.000000".into()),
            ("Top", f6(a[1] - r)),
            ("Left", f6(a[0] - r)),
            ("Bottom", f6(a[1] + r)),
            ("Right", f6(a[0] + r)),
            ("Angle", "0".into()),
            ("Midpoint", "50".into()),
            ("Roundness", "0".into()),
            ("Feather", format!("{:.0}", v[8] * 100.0)),
            ("Flipped", if v[2] != 0.0 { "False" } else { "True" }.into()),
        ]
    };
    let join = |list: &[(&str, String)], indent: &str| {
        list.iter()
            .map(|(k, v)| format!("{indent}crs:{k}=\"{v}\""))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "     <rdf:li>\n      <rdf:Description\n{}>\n       <crs:CorrectionMasks>\n        <rdf:Seq>\n         <rdf:li\n{}/>\n        </rdf:Seq>\n       </crs:CorrectionMasks>\n      </rdf:Description>\n     </rdf:li>\n",
        join(&attributes, "       "),
        join(&geometry, "          ")
    )
}

/// `<crs:tag>…</crs:tag>` 본문.
fn block<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<crs:{tag}>");
    let close = format!("</crs:{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(&text[start..end])
}

/// Lightroom `RetouchInfo`를 점 목록으로 읽는다. 없으면 `None`, 앞 16개만 쓴다.
pub(super) fn read_spots(text: &str) -> Result<Option<Spots>, XmpError> {
    let Some(body) = block(text, "RetouchInfo") else {
        return Ok(None);
    };
    let mut list = Vec::new();
    for item in body.split("<rdf:li>").skip(1) {
        let item = item.split("</rdf:li>").next().unwrap_or("");
        let field = |name: &str| -> Option<String> {
            item.split(',').find_map(|pair| {
                let (k, v) = pair.split_once('=')?;
                (k.trim() == name).then(|| v.trim().to_string())
            })
        };
        let number = |raw: Option<String>, name: &str| -> Result<f32, XmpError> {
            let property = format!("crs:RetouchInfo/{name}");
            parse_number(&property, raw.as_deref().unwrap_or("")).map(|v| v.clamp(0.0, 1.0))
        };
        let target = [
            number(field("centerX"), "centerX")?,
            number(field("centerY"), "centerY")?,
        ];
        let source = [
            number(field("sourceX"), "sourceX")?,
            number(field("sourceY"), "sourceY")?,
        ];
        let radius = number(field("radius"), "radius")?.clamp(0.002, MAX_RADIUS);
        let heal = field("spotType").as_deref() != Some("clone");
        list.push(Spot {
            target,
            source,
            radius,
            feather: 0.5,
            opacity: 1.0,
            heal,
        });
    }
    list.truncate(SPOT_COUNT);
    Spots::from_list(&list)
        .map(Some)
        .ok_or(XmpError::InvalidValue {
            property: "crs:RetouchInfo".into(),
            value: "spots".into(),
        })
}

/// Lightroom 선형·방사 보정을 두 묶음(8개)으로 읽는다. 없으면 `None`. 넘치는 항목은 버린다.
#[allow(clippy::type_complexity)]
pub(super) fn read_masks(text: &str) -> Result<Option<[(Masks, MaskLocals); 2]>, XmpError> {
    let mut found = Vec::new();
    for (kind, tag) in [
        (1u32, "GradientBasedCorrections"),
        (2, "CircularGradientBasedCorrections"),
    ] {
        let Some(body) = block(text, tag) else {
            continue;
        };
        // 보정 항목마다 `crs:CorrectionMasks` 앞이 보정 값, 뒤가 첫 마스크다.
        for item in body.split("crs:What=\"Correction\"").skip(1) {
            let (head, rest) = item.split_once("CorrectionMasks").unwrap_or((item, ""));
            found.push((kind, head.to_string(), rest.to_string()));
        }
    }
    if found.is_empty() {
        return Ok(None);
    }
    let mut banks = [
        (Masks::default(), MaskLocals::default()),
        (Masks::default(), MaskLocals::default()),
    ];
    for (n, (kind, head, rest)) in found.into_iter().take(2 * MASK_COUNT).enumerate() {
        let number = |text: &str, name: &str, default: f32| -> Result<f32, XmpError> {
            find_as_attribute(text, &format!("crs:{name}"))
                .map(|raw| parse_number(&format!("crs:{name}"), &raw))
                .transpose()
                .map(|v| v.unwrap_or(default))
        };
        let Some(mut values) = Mask::new(kind).map(|m| m.values()) else {
            continue;
        };
        values[1] = match find_as_attribute(&head, "crs:CorrectionActive").as_deref() {
            Some("false" | "False") => 0.0,
            _ => 1.0,
        };
        values[3] = number(&head, "CorrectionAmount", 1.0)?.clamp(0.0, 1.0);
        let exposure = match find_as_attribute(&head, "crs:LocalExposure2012") {
            Some(_) => number(&head, "LocalExposure2012", 0.0)?,
            None => number(&head, "LocalExposure", 0.0)?,
        };
        values[9] = (exposure * EXPOSURE_SCALE).clamp(-5.0, 5.0);
        let unit = |v: f32| v.clamp(0.0, 1.0);
        if kind == 1 {
            let zero = [number(&rest, "ZeroX", 0.5)?, number(&rest, "ZeroY", 0.0)?];
            let full = [number(&rest, "FullX", 0.5)?, number(&rest, "FullY", 1.0)?];
            values[4..8].copy_from_slice(&[
                unit(zero[0]),
                unit(zero[1]),
                unit(full[0]),
                unit(full[1]),
            ]);
            values[8] = 1.0;
        } else {
            let (top, left) = (number(&rest, "Top", 0.25)?, number(&rest, "Left", 0.25)?);
            let (bottom, right) = (
                number(&rest, "Bottom", 0.75)?,
                number(&rest, "Right", 0.75)?,
            );
            let center = [unit((left + right) / 2.0), unit((top + bottom) / 2.0)];
            // 우리 방사는 정규 좌표의 원이라 타원은 두 반지름의 평균으로 근사한다.
            let r = ((right - left).abs() + (bottom - top).abs()) / 4.0;
            let edge = if center[0] + r <= 1.0 {
                center[0] + r
            } else {
                center[0] - r
            };
            values[4..8].copy_from_slice(&[center[0], center[1], unit(edge), center[1]]);
            values[8] = unit(number(&rest, "Feather", 50.0)? / 100.0);
            values[2] = match find_as_attribute(&rest, "crs:Flipped").as_deref() {
                Some("False" | "false") => 1.0,
                _ => 0.0,
            };
        }
        let Some(mask) = Mask::from_values(&values) else {
            // 길이가 0인 선형·방사처럼 우리 형식으로 옮길 수 없는 항목은 버린다.
            continue;
        };
        let (bank, slot) = (n / MASK_COUNT, n % MASK_COUNT);
        banks[bank].0.0[slot] = mask;
        let locals = &mut banks[bank].1;
        let lr_contrast = number(&head, "LocalContrast2012", 0.0)? * 100.0;
        locals.set(
            slot,
            Local::Contrast,
            crate::edit::contrast_from_lightroom(lr_contrast.clamp(-100.0, 100.0)).log2(),
        );
        for (local, name) in LOCALS {
            locals.set(slot, local, number(&head, name, 0.0)?);
        }
    }
    Ok(Some(banks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xmp::{from_xmp, to_xmp};

    /// 우리 값(`pdev:`)을 지워 Lightroom만 쓴 사이드카처럼 만든다.
    fn lightroom_only(text: &str) -> String {
        text.lines()
            .filter(|line| !line.contains("<pdev:"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// 점·선형/방사 마스크·변형을 쓴 명세가 Lightroom 사본만으로 되살아난다(근사 포함).
    #[test]
    fn spots_masks_and_transform_survive_lightroom_copy() {
        let mut spec = EditSpec::neutral();
        let mut heal = Spot::new([0.3, 0.4], 0.03, 0.66);
        heal.source = [0.35, 0.45];
        let mut clone = Spot::new([0.7, 0.2], 0.05, 0.66);
        clone.heal = false;
        spec.set_spots(Spots::from_list(&[heal, clone]).unwrap());
        let mut linear = Mask::new(1).unwrap().values();
        linear[4..10].copy_from_slice(&[0.5, 0.2, 0.5, 0.6, 1.0, 1.5]);
        let mut radial = Mask::new(2).unwrap().values();
        radial[2] = 1.0;
        radial[4..10].copy_from_slice(&[0.4, 0.5, 0.6, 0.5, 0.3, -0.8]);
        let mut masks = Masks::default();
        masks.0[0] = Mask::from_values(&linear).unwrap();
        masks.0[1] = Mask::from_values(&radial).unwrap();
        spec.set_masks(masks);
        let mut locals = MaskLocals::default();
        locals.set(0, Local::Shadows, 0.4);
        locals.set(1, Local::Contrast, 0.5);
        spec.set_mask_locals(locals);
        let mut extra = Masks::default();
        extra.0[2] = Mask::new(2).unwrap();
        spec.set_extra_masks(extra, MaskLocals::default());
        let mut ext = spec.extension();
        ext.set(crate::extension::Slot::TransformVertical, 0.4);
        ext.set(crate::extension::Slot::TransformScale, -0.2);
        spec.set_extension(ext);

        let text = to_xmp(&spec);
        assert!(text.contains("<crs:PerspectiveVertical>-40</crs:PerspectiveVertical>"));
        assert!(text.contains("<crs:PerspectiveScale>90</crs:PerspectiveScale>"));
        assert!(text.contains("spotType = clone"));
        assert!(text.contains("crs:LocalExposure2012=\"0.375000\""));
        assert!(
            text.contains("crs:Flipped=\"False\""),
            "반전 방사는 바깥 적용"
        );
        assert_eq!(from_xmp(&text).unwrap(), spec, "정본 값이 우선한다");

        let restored = from_xmp(&lightroom_only(&text)).unwrap();
        let spots = restored.spots().list();
        assert_eq!(spots.len(), 2);
        assert_eq!(spots[0].target, [0.3, 0.4]);
        assert_eq!(spots[0].source, [0.35, 0.45]);
        assert!(spots[0].heal && !spots[1].heal);
        let m = restored.masks().0;
        let l = m[0].values();
        assert_eq!(&l[4..10], &[0.5, 0.2, 0.5, 0.6, 1.0, 1.5]);
        let r = m[1].values();
        assert_eq!(r[2], 1.0, "반전");
        assert!((r[4] - 0.4).abs() < 1e-5 && (r[6] - 0.6).abs() < 1e-5);
        assert!((r[8] - 0.3).abs() < 1e-5 && (r[9] + 0.8).abs() < 1e-5);
        let locals = restored.mask_locals();
        assert!((locals.get(0, Local::Shadows) - 0.4).abs() < 1e-5);
        assert!((locals.get(1, Local::Contrast) - 0.5).abs() < 1e-3);
        // 세 번째 마스크(두 번째 묶음)는 첫 묶음의 빈 슬롯 다음으로 들어간다.
        assert_eq!(m[2].values()[0], 2.0);
        let ext = restored.extension();
        assert!((ext.get(crate::extension::Slot::TransformVertical) - 0.4).abs() < 1e-5);
        assert!((ext.get(crate::extension::Slot::TransformScale) + 0.2).abs() < 1e-5);
    }

    /// Lightroom(ACR)이 쓴 실제 모양의 점 제거·선형 보정을 읽는다.
    #[test]
    fn reads_lightroom_written_retouch_and_gradient() {
        let text = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/">
   <crs:RetouchInfo>
    <rdf:Seq>
     <rdf:li>centerX = 0.689887, centerY = 0.393189, radius = 0.003902, sourceState = sourceAutoComputed, sourceX = 0.698347, sourceY = 0.390432, spotType = heal</rdf:li>
     <rdf:li>centerX = 0.621703, centerY = 0.432623, radius = 0.007001, sourceState = sourceSetExplicitly, sourceX = 0.649794, sourceY = 0.434076, spotType = heal</rdf:li>
    </rdf:Seq>
   </crs:RetouchInfo>
   <crs:GradientBasedCorrections>
    <rdf:Seq>
     <rdf:li>
      <rdf:Description
       crs:What="Correction"
       crs:CorrectionAmount="1.000000"
       crs:CorrectionActive="true"
       crs:LocalExposure="-0.234000"
       crs:LocalSaturation="0.000000">
      <crs:CorrectionMasks>
       <rdf:Seq>
        <rdf:li
         crs:What="Mask/Gradient"
         crs:MaskValue="1.000000"
         crs:ZeroX="0.515815"
         crs:ZeroY="0.609444"
         crs:FullX="0.527121"
         crs:FullY="0.159252"/>
       </rdf:Seq>
      </crs:CorrectionMasks>
      </rdf:Description>
     </rdf:li>
    </rdf:Seq>
   </crs:GradientBasedCorrections>
  </rdf:Description></rdf:RDF></x:xmpmeta>"#;
        let spec = from_xmp(text).unwrap();
        let spots = spec.spots().list();
        assert_eq!(spots.len(), 2);
        assert_eq!(spots[1].target, [0.621703, 0.432623]);
        assert!((spots[0].radius - 0.003902).abs() < 1e-6);
        let v = spec.masks().0[0].values();
        assert_eq!(v[0], 1.0);
        assert_eq!(&v[4..8], &[0.515815, 0.609444, 0.527121, 0.159252]);
        assert!((v[9] + 0.936).abs() < 1e-5);
    }
}
