//! 네임스페이스를 검증하고 소유 속성 범위만 교체하는 XMP 가져오기·병합.
use crate::{Info, Selection};
use photo_core::{edit::EditSpec, xmp::NS_URI};
use std::{collections::BTreeMap, ops::Range};

pub const MAX_BYTES: usize = 1024 * 1024;
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const CRS: &str = "http://ns.adobe.com/camera-raw-settings/1.0/";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const X: &str = "adobe:ns:meta/";
const DC: &str = "http://purl.org/dc/elements/1.1/";
/// 정보(C8)로 소유하는 Dublin Core 태그. `subject`는 목록(Bag), 나머지는 언어 대안(Alt)이다.
const DC_NAMES: [&str; 4] = ["title", "description", "rights", "subject"];
const EDIT_NAMES: [&str; 26] = [
    "BasicV1",
    "MasksExtraV1",
    "SpotsV1",
    "MaskLocalsV1",
    "ExtensionV1",
    "MasksV1",
    "MasksV2",
    "ColorEditV2",
    "LensV1",
    "DenoiseV1",
    "SharpenV1",
    "CameraLookV1",
    "AdjustmentsV1",
    "ExposureEv",
    "ContrastSlope",
    "Shadows",
    "Highlights",
    "HighlightHeadroom",
    "BlackPoint",
    "WhitePoint",
    "HslRed",
    "HslYellow",
    "HslGreen",
    "HslCyan",
    "HslBlue",
    "HslMagenta",
];

thread_local! {
    /// 병합기가 소유하는 crs 태그 이름. core가 쓰고 읽는 목록과 같다.
    static CRS_OWNED: Vec<String> = photo_core::xmp::crs_names();
}

/// True/False 값만 갖는 crs 태그.
const CRS_FLAGS: [&str; 2] = ["crs:ConvertToGrayscale", "crs:HasCrop"];

/// 최초 가져오기에서 복원한 편집과 선별 값. 미지 속성만 있는 정상 문서는 중립이다.
#[derive(Clone, Debug)]
pub struct State {
    pub spec: EditSpec,
    pub selection: Selection,
    /// `dc:` 제목·설명·저작권·키워드가 하나라도 있으면 그 값.
    pub info: Option<Info>,
}

struct Parsed<'a> {
    text: &'a str,
    values: BTreeMap<String, String>,
    /// 우리가 옮길 수 없는 모양(다른 네임스페이스가 섞인)이라 소유하지 않고 남긴 구조형 crs 태그.
    kept_structured: Vec<String>,
    remove: Vec<Range<usize>>,
    insertion: usize,
    close_empty: Option<String>,
}

/// 실제 네임스페이스 URI로 관리 대상 속성을 식별한다. 같은 접두사 이름은 근거가 아니다.
fn owned(namespace: Option<&str>, name: &str, own_dc: bool) -> Option<String> {
    match namespace {
        // 정보 행이 있는 사진만 `dc:`를 소유한다. 없으면 다른 도구가 쓴 값을 그대로 둔다.
        Some(DC) if own_dc && DC_NAMES.contains(&name) => Some(format!("dc:{name}")),
        Some(NS_URI) if EDIT_NAMES.contains(&name) || matches!(name, "Rating" | "Flag") => {
            Some(format!("pdev:{name}"))
        }
        // Lightroom 사본 값(ADR-0136). 우리가 쓰는 crs 태그만 소유하고 나머지(켈빈 등)는 보존한다.
        Some(CRS) if CRS_OWNED.with(|names| names.iter().any(|n| n == name)) => {
            Some(format!("crs:{name}"))
        }
        Some(XMP) if matches!(name, "Rating" | "Label") => Some(format!("xmp:{name}")),
        _ => None,
    }
}

/// 중복 속성은 어느 값을 채택할지 추측하지 않고 충돌로 보류한다.
fn insert(values: &mut BTreeMap<String, String>, key: String, value: String) -> Result<(), String> {
    if values.insert(key.clone(), value).is_some() {
        return Err(format!("XMP 속성이 중복됩니다: {key}"));
    }
    Ok(())
}

/// UTF-8 바이트와 다른 인코딩 선언을 섞어 외부 도구가 문자를 잘못 읽게 하지 않는다.
fn validate_declaration(text: &str) -> Result<(), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.starts_with("<?xml") && text.as_bytes().get(5).is_some_and(u8::is_ascii_whitespace) {
        let end = text.find("?>").ok_or("XML 선언이 닫히지 않았습니다.")?;
        let tag = format!("<declaration{}/>", &text[5..end]);
        let declaration =
            roxmltree::Document::parse(&tag).map_err(|e| format!("XML 선언 오류: {e}"))?;
        let root = declaration.root_element();
        if root.attribute("version") != Some("1.0")
            || root
                .attribute("encoding")
                .is_some_and(|encoding| !encoding.eq_ignore_ascii_case("UTF-8"))
        {
            return Err("XML 1.0 / UTF-8 선언만 지원합니다. 원문을 유지합니다.".into());
        }
    }
    Ok(())
}

/// 문서 구조·크기·네임스페이스와 단순 속성 표현을 검증하고 원문 교체 범위를 구한다.
fn parse_document(bytes: &[u8], own_dc: bool) -> Result<Parsed<'_>, String> {
    if bytes.len() > MAX_BYTES {
        return Err("XMP가 1 MiB를 넘습니다.".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|e| format!("UTF-8 XMP가 아닙니다: {e}"))?;
    validate_declaration(text)?;
    let document = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 50_000,
            ..Default::default()
        },
    )
    .map_err(|e| format!("XMP XML 오류: {e}"))?;
    let root = document.root_element();
    let rdf = if root.has_tag_name((RDF, "RDF")) {
        root
    } else if root.has_tag_name((X, "xmpmeta")) {
        let roots: Vec<_> = root
            .children()
            .filter(|node| node.has_tag_name((RDF, "RDF")))
            .collect();
        if roots.len() != 1 {
            return Err("XMP에 RDF 문서 하나가 필요합니다.".into());
        }
        roots[0]
    } else {
        return Err("XMP/RDF 루트가 아닙니다.".into());
    };
    let descriptions: Vec<_> = rdf
        .children()
        .filter(|node| {
            node.has_tag_name((RDF, "Description"))
                && node.attribute((RDF, "about")).is_none_or(str::is_empty)
        })
        .collect();
    let first = *descriptions
        .first()
        .ok_or("사진 본문의 rdf:Description이 없습니다.")?;
    if descriptions.len() > 1
        && descriptions
            .iter()
            .any(|node| node.attribute((RDF, "about")).is_none())
    {
        return Err("사진 주체가 없는 여러 RDF Description은 합칠 수 없습니다.".into());
    }
    let mut parsed = Parsed {
        text,
        values: BTreeMap::new(),
        kept_structured: Vec::new(),
        remove: Vec::new(),
        insertion: 0,
        close_empty: None,
    };
    for description in descriptions {
        for attribute in description.attributes() {
            if let Some(key) = owned(attribute.namespace(), attribute.name(), own_dc) {
                insert(&mut parsed.values, key, attribute.value().to_string())?;
                parsed.remove.push(attribute.range());
            }
        }
        for node in description.children().filter(|node| node.is_element()) {
            if let Some(key) = owned(node.tag_name().namespace(), node.tag_name().name(), own_dc) {
                let value = if structured(&key) {
                    match canonical(node, false) {
                        Some(value) => value,
                        None => {
                            parsed.kept_structured.push(key);
                            continue;
                        }
                    }
                } else if key.starts_with("dc:") {
                    dc_value(node, &key)?
                } else if node.attributes().len() > 0
                    || node.children().any(|child| !child.is_text())
                {
                    return Err(format!(
                        "구조·한정자가 있는 속성은 보존을 위해 보류합니다: {key}"
                    ));
                } else {
                    node.children().filter_map(|child| child.text()).collect()
                };
                insert(&mut parsed.values, key, value)?;
                let mut range = node.range();
                if let Some(line) = text[..range.start].rfind('\n')
                    && text[line + 1..range.start]
                        .bytes()
                        .all(|b| b == b' ' || b == b'\t')
                {
                    range.start = line;
                }
                parsed.remove.push(range);
            }
        }
    }
    let range = first.range();
    let raw = &text[range.clone()];
    if raw.ends_with("/>") {
        let name_end = raw[1..]
            .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .ok_or("XMP 태그 이름 오류")?
            + 1;
        parsed.insertion = range.end - 2;
        parsed.close_empty = Some(format!("</{}>", &raw[1..name_end]));
    } else {
        parsed.insertion = range.start + raw.rfind("</").ok_or("XMP 닫는 태그가 없습니다.")?;
    }
    Ok(parsed)
}

/// 점 제거·마스크처럼 원문 구조째 소유하는 crs 태그인지(G9).
fn structured(key: &str) -> bool {
    key.strip_prefix("crs:")
        .is_some_and(|name| photo_core::xmp::crs_structured_names().contains(&name))
}

/// crs·rdf 네임스페이스만 쓰는 구조를 고정 접두사(`crs:`·`rdf:`)로 다시 쓴다. 다른 네임스페이스가
/// 섞이면 `None`이다. `declare`면 맨 바깥 요소에 두 네임스페이스를 선언한다(병합 삽입용).
fn canonical(node: roxmltree::Node<'_, '_>, declare: bool) -> Option<String> {
    let prefix = |namespace: Option<&str>| match namespace {
        Some(CRS) => Some("crs"),
        Some(RDF) => Some("rdf"),
        _ => None,
    };
    let name = format!(
        "{}:{}",
        prefix(node.tag_name().namespace())?,
        node.tag_name().name()
    );
    let mut out = format!("<{name}");
    if declare {
        out.push_str(&format!(" xmlns:crs=\"{CRS}\" xmlns:rdf=\"{RDF}\""));
    }
    for attribute in node.attributes() {
        out.push_str(&format!(
            "\n {}:{}=\"{}\"",
            prefix(attribute.namespace())?,
            attribute.name(),
            escape(attribute.value())
        ));
    }
    out.push('>');
    for child in node.children() {
        if child.is_element() {
            out.push_str(&canonical(child, false)?);
        } else if let Some(text) = child.text() {
            out.push_str(&escape(text));
        }
    }
    out.push_str(&format!("</{name}>"));
    Some(out)
}

/// `dc:` 구조 값을 읽는다. Alt는 `x-default`(없으면 첫) 항목, Bag·Seq는 항목을 줄바꿈으로 잇는다.
/// 예상한 모양(rdf 컨테이너 하나 안의 글자 항목)이 아니면 보존을 위해 거부한다.
fn dc_value(node: roxmltree::Node<'_, '_>, key: &str) -> Result<String, String> {
    let odd = || format!("구조를 알 수 없는 XMP 정보 값은 보존을 위해 보류합니다: {key}");
    let containers: Vec<_> = node.children().filter(|c| c.is_element()).collect();
    if node.attributes().len() > 0 {
        return Err(odd());
    }
    let [container] = containers.as_slice() else {
        // 요소 없는 글자만 있으면 단순 값으로 받는다(비표준이지만 흔하다).
        if containers.is_empty() {
            return Ok(node
                .children()
                .filter_map(|c| c.text())
                .collect::<String>()
                .trim()
                .into());
        }
        return Err(odd());
    };
    let kind = container.tag_name();
    if kind.namespace() != Some(RDF) || !matches!(kind.name(), "Alt" | "Bag" | "Seq") {
        return Err(odd());
    }
    let mut items = Vec::new();
    for li in container.children().filter(|c| c.is_element()) {
        if !li.has_tag_name((RDF, "li"))
            || li.children().any(|c| !c.is_text())
            || li.attributes().any(|a| {
                !(a.name() == "lang"
                    && a.namespace() == Some("http://www.w3.org/XML/1998/namespace"))
            })
        {
            return Err(odd());
        }
        let text: String = li.children().filter_map(|c| c.text()).collect();
        let default =
            li.attribute(("http://www.w3.org/XML/1998/namespace", "lang")) == Some("x-default");
        items.push((default, text));
    }
    if kind.name() == "Alt" {
        let chosen = items
            .iter()
            .find(|(default, _)| *default)
            .or(items.first())
            .map(|(_, text)| text.clone())
            .unwrap_or_default();
        Ok(chosen)
    } else {
        if items.iter().any(|(_, t)| t.contains('\n')) {
            return Err(odd());
        }
        Ok(items
            .into_iter()
            .map(|(_, t)| t)
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

/// 숫자는 NaN/무한대와 잘못된 벡터를 거부한다. 유한한 범위 밖 값의 정규화는 core 계약을 따른다.
fn read_state(parsed: &Parsed<'_>) -> Result<State, String> {
    let mut canonical = String::from("<rdf:RDF>");
    let mut known_edit = false;
    for (key, value) in &parsed.values {
        if structured(key) {
            canonical.push_str(value);
            known_edit = true;
            continue;
        }
        if CRS_FLAGS.contains(&key.as_str()) {
            if !matches!(value.as_str(), "True" | "False" | "true" | "false") {
                return Err(format!("XMP 값 오류: {key}"));
            }
            canonical.push_str(&format!("<{key}>{value}</{key}>"));
            known_edit = true;
            continue;
        }
        if key.starts_with("crs:")
            || key
                .strip_prefix("pdev:")
                .is_some_and(|name| EDIT_NAMES.contains(&name))
        {
            let components: Vec<_> = value.split_whitespace().collect();
            let expected = if key == "pdev:MasksV1" || key == "pdev:MasksV2" {
                photo_core::masks::VALUE_COUNT
            } else if key == "pdev:ColorEditV2" {
                photo_core::color_edit::VALUE_COUNT
            } else if key == "pdev:BasicV1" {
                photo_core::basic::VALUE_COUNT
            } else if key == "pdev:ExtensionV1" {
                photo_core::extension::VALUE_COUNT
            } else if key == "pdev:MaskLocalsV1" {
                photo_core::mask_locals::VALUE_COUNT
            } else if key == "pdev:SpotsV1" {
                photo_core::spots::VALUE_COUNT
            } else if key == "pdev:MasksExtraV1" {
                photo_core::masks::VALUE_COUNT + photo_core::mask_locals::VALUE_COUNT
            } else if key == "pdev:CameraLookV1" {
                99
            } else if key == "pdev:DenoiseV1" || key == "pdev:SharpenV1" {
                3
            } else if key == "pdev:LensV1" {
                6
            } else if key == "pdev:AdjustmentsV1" {
                7
            } else if key.starts_with("pdev:Hsl") {
                3
            } else {
                1
            };
            if components.len() != expected
                || components
                    .iter()
                    .any(|number| number.parse::<f32>().map_or(true, |v| !v.is_finite()))
            {
                return Err(format!("XMP 수치 오류: {key}"));
            }
            canonical.push_str(&format!("<{key}>{value}</{key}>"));
            known_edit = true;
        }
    }
    canonical.push_str("</rdf:RDF>");
    let spec = if known_edit {
        photo_core::xmp::from_xmp(&canonical).map_err(|e| e.to_string())?
    } else {
        EditSpec::neutral()
    };
    let adobe_rating = integer(&parsed.values, "xmp:Rating", -1, 5)?;
    let own_rating = integer(&parsed.values, "pdev:Rating", 0, 5)?.unwrap_or(0);
    let own_flag = integer(&parsed.values, "pdev:Flag", -1, 1)?.unwrap_or(0);
    let rating = match adobe_rating {
        Some(value) if value >= 0 => value,
        _ => own_rating,
    } as u8;
    let flag = if adobe_rating == Some(-1) {
        -1
    } else if adobe_rating.is_some() && own_flag == -1 {
        0
    } else {
        own_flag
    } as i8;
    let label = parsed.values.get("xmp:Label").cloned().unwrap_or_default();
    if label.chars().count() > 256 {
        return Err("XMP 라벨이 256문자를 넘습니다.".into());
    }
    let dc = |name: &str| parsed.values.get(&format!("dc:{name}")).cloned();
    let info = if DC_NAMES.iter().any(|name| dc(name).is_some()) {
        let info = Info {
            title: dc("title").unwrap_or_default(),
            caption: dc("description").unwrap_or_default(),
            copyright: dc("rights").unwrap_or_default(),
            keywords: dc("subject")
                .map(|k| {
                    k.split('\n')
                        .map(str::trim)
                        .filter(|k| !k.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        };
        info.validate()
            .map_err(|e| format!("XMP 정보 값 오류: {e}"))?;
        Some(info)
    } else {
        None
    };
    Ok(State {
        spec,
        selection: Selection {
            rating,
            flag,
            label,
        },
        info,
    })
}

/// 선별 정수의 의미 범위를 검사한다. 잘못된 값을 조용히 다른 선별로 바꾸지 않는다.
fn integer(
    values: &BTreeMap<String, String>,
    key: &str,
    low: i32,
    high: i32,
) -> Result<Option<i32>, String> {
    values
        .get(key)
        .map(|value| {
            value
                .trim()
                .parse::<i32>()
                .ok()
                .filter(|v| (low..=high).contains(v))
                .ok_or_else(|| format!("XMP 선별 값 오류: {key}"))
        })
        .transpose()
}

/// 외부 XMP를 읽되 주석·접두사 재정의로 다른 값을 오인하지 않는다.
pub fn parse(bytes: &[u8]) -> Result<State, String> {
    // 다른 도구가 쓴 `dc:` 모양을 모르면 정보만 버리고 편집·선별은 이전처럼 읽는다.
    parse_document(bytes, true)
        .and_then(|parsed| read_state(&parsed))
        .or_else(|error| {
            read_state(&parse_document(bytes, false).map_err(|_| error.clone())?).map_err(|_| error)
        })
}

/// `dc:` 구조 속성 하나를 새로 쓴다. Alt는 `x-default` 항목 하나, Bag은 항목마다 하나다.
fn dc_property(out: &mut String, name: &str, items: &[&str], list: bool) {
    let container = if list { "Bag" } else { "Alt" };
    let lang = if list { "" } else { " xml:lang=\"x-default\"" };
    out.push_str(&format!(
        "\n   <dc:{name} xmlns:dc=\"{DC}\"><rdf:{container} xmlns:rdf=\"{RDF}\">"
    ));
    for item in items {
        out.push_str(&format!("<rdf:li{lang}>{}</rdf:li>", escape(item)));
    }
    out.push_str(&format!("</rdf:{container}></dc:{name}>"));
}

/// XML 문자 데이터를 인코딩한다. 생성 결과 전체를 다시 파싱해 금지 문자도 검사한다.
fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// 각 새 속성에 로컬 네임스페이스를 선언해 조상의 접두사와 충돌하지 않는다.
fn property(out: &mut String, prefix: &str, namespace: &str, name: &str, value: &str) {
    out.push_str(&format!(
        "\n   <{prefix}:{name} xmlns:{prefix}=\"{namespace}\">{}</{prefix}:{name}>",
        escape(value)
    ));
}

/// 소유 속성의 원문 범위만 바꾸고 그 밖의 모든 바이트를 그대로 둔다. `dc:` 정보는 건드리지 않는다.
pub fn merge(
    baseline: Option<&[u8]>,
    spec: &EditSpec,
    selection: &Selection,
) -> Result<Vec<u8>, String> {
    merge_with(baseline, spec, selection, None)
}

/// `merge`에 정보를 더한다. `info`가 있으면 `dc:` 제목·설명·저작권·키워드를 소유해 교체한다
/// (빈 값은 지운다). 없으면 기존 `dc:`를 그대로 둔다.
pub fn merge_with(
    baseline: Option<&[u8]>,
    spec: &EditSpec,
    selection: &Selection,
    info: Option<&Info>,
) -> Result<Vec<u8>, String> {
    if selection.rating > 5
        || !(-1..=1).contains(&selection.flag)
        || selection.label.chars().count() > 256
    {
        return Err("XMP 선별 값 범위 오류".into());
    }
    let empty = format!(
        "<x:xmpmeta xmlns:x=\"{X}\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description rdf:about=\"\"/></rdf:RDF></x:xmpmeta>\n"
    );
    if let Some(info) = info {
        info.validate().map_err(|e| format!("정보 값 오류: {e}"))?;
    }
    let parsed = parse_document(baseline.unwrap_or(empty.as_bytes()), info.is_some())?;
    // 잘못된 기존 소유 값도 자동으로 지우지 않는다. 복구 판단을 별도로 할 수 있게 보류한다.
    read_state(&parsed)?;
    let own_document = photo_core::xmp::to_xmp(spec);
    let own = parse_document(own_document.as_bytes(), false)?;
    let own_root = roxmltree::Document::parse(&own_document).map_err(|e| e.to_string())?;
    let mut new = String::new();
    for (key, value) in own.values {
        if structured(&key) {
            // 다른 도구의 모양을 지키느라 소유하지 않은 같은 태그가 있으면 중복을 만들지 않는다.
            if parsed.kept_structured.contains(&key) {
                continue;
            }
            let name = key.trim_start_matches("crs:");
            let node = own_root
                .descendants()
                .find(|n| n.has_tag_name((CRS, name)))
                .ok_or("XMP 구조 속성 생성 오류")?;
            new.push_str("\n   ");
            new.push_str(&canonical(node, true).ok_or("XMP 구조 속성 생성 오류")?);
            continue;
        }
        let (prefix, name) = key.split_once(':').expect("canonical owned name");
        property(
            &mut new,
            prefix,
            if prefix == "crs" { CRS } else { NS_URI },
            name,
            &value,
        );
    }
    property(
        &mut new,
        "pdev",
        NS_URI,
        "Rating",
        &selection.rating.to_string(),
    );
    property(
        &mut new,
        "pdev",
        NS_URI,
        "Flag",
        &selection.flag.to_string(),
    );
    property(
        &mut new,
        "xmp",
        XMP,
        "Rating",
        &if selection.flag == -1 {
            "-1".into()
        } else {
            selection.rating.to_string()
        },
    );
    property(&mut new, "xmp", XMP, "Label", &selection.label);
    if let Some(info) = info {
        for (name, value) in [
            ("title", &info.title),
            ("description", &info.caption),
            ("rights", &info.copyright),
        ] {
            if !value.is_empty() {
                dc_property(&mut new, name, &[value.as_str()], false);
            }
        }
        if !info.keywords.is_empty() {
            let items: Vec<&str> = info.keywords.iter().map(String::as_str).collect();
            dc_property(&mut new, "subject", &items, true);
        }
    }
    let mut changes: Vec<(Range<usize>, String)> = parsed
        .remove
        .into_iter()
        .map(|range| (range, String::new()))
        .collect();
    if let Some(close) = parsed.close_empty {
        changes.push((
            parsed.insertion..parsed.insertion + 2,
            format!(">{new}{close}"),
        ));
    } else {
        changes.push((parsed.insertion..parsed.insertion, new));
    }
    changes.sort_by_key(|(range, _)| range.start);
    let mut output = String::with_capacity(parsed.text.len() + 3000);
    let mut end = 0;
    for (range, replacement) in changes {
        if range.start < end {
            return Err("XMP 교체 범위가 겹칩니다.".into());
        }
        output.push_str(&parsed.text[end..range.start]);
        output.push_str(&replacement);
        end = range.end;
    }
    output.push_str(&parsed.text[end..]);
    parse(output.as_bytes())?;
    Ok(output.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 접두사를 자유롭게 바꾼 XMP 문서에 외부 소유 데이터를 섞는다.
    fn external(body: &str, attributes: &str) -> String {
        format!(
            "<?xpacket begin='﻿'?>\n<m:xmpmeta xmlns:m='{X}'><r:RDF xmlns:r='{RDF}'><r:Description r:about='' xmlns:edit='{NS_URI}' xmlns:a='{CRS}' xmlns:meta='{XMP}' xmlns:dc='http://purl.org/dc/elements/1.1/' {attributes}>{body}</r:Description></r:RDF></m:xmpmeta><?xpacket end='w'?>"
        )
    }

    /// 실제 URI로 읽어 접두사·CDATA·엔티티를 지원하고 주석의 가짜 값은 무시한다.
    #[test]
    fn namespaces_entities_cdata_and_comments_are_resolved() {
        let input = external(
            "<!-- pdev:ExposureEv=\"9\" --> <edit:ExposureEv><![CDATA[1.25]]></edit:ExposureEv><meta:Label>검토 &amp; 선택</meta:Label>",
            "meta:Rating='4'",
        );
        let state = parse(input.as_bytes()).unwrap();
        assert_eq!(state.spec.exposure_ev(), 1.25);
        assert_eq!(state.selection.rating, 4);
        assert_eq!(state.selection.label, "검토 & 선택");
        let fake = external(
            "<pdev:ExposureEv xmlns:pdev='urn:other'>9</pdev:ExposureEv>",
            "a:Exposure2012='-0.5'",
        );
        assert_eq!(parse(fake.as_bytes()).unwrap().spec.exposure_ev(), -0.5);
    }

    /// Lightroom 점 제거(`RetouchInfo`)를 다른 접두사로 써도 읽고, 병합하면 우리 점으로 한 번만
    /// 교체한다. 다른 네임스페이스가 섞인 구조는 소유하지 않고 그대로 둔다(G9).
    #[test]
    fn structured_crs_is_read_replaced_once_and_foreign_shape_kept() {
        let retouch = "<a:RetouchInfo><r:Seq><r:li>centerX = 0.2, centerY = 0.3, radius = 0.01, sourceState = sourceSetExplicitly, sourceX = 0.25, sourceY = 0.3, spotType = clone</r:li></r:Seq></a:RetouchInfo>";
        let input = external(retouch, "");
        let state = parse(input.as_bytes()).unwrap();
        let spots = state.spec.spots().list();
        assert_eq!(spots.len(), 1);
        assert_eq!(spots[0].target, [0.2, 0.3]);
        assert!(!spots[0].heal);

        let mut spec = state.spec;
        let mut list = spots.clone();
        list.push(photo_core::spots::Spot::new([0.6, 0.6], 0.02, 1.0));
        spec.set_spots(photo_core::spots::Spots::from_list(&list).unwrap());
        let merged = merge(Some(input.as_bytes()), &spec, &Selection::default()).unwrap();
        let text = String::from_utf8(merged.clone()).unwrap();
        assert_eq!(text.matches(":RetouchInfo").count(), 2, "여닫는 태그 한 쌍");
        assert_eq!(parse(&merged).unwrap().spec, spec);
        // 다시 병합해도 같은 바이트다.
        assert_eq!(
            merge(Some(&merged), &spec, &Selection::default()).unwrap(),
            merged
        );

        let foreign = external(
            "<a:RetouchInfo><r:Seq><r:li><o:x xmlns:o='urn:other'>1</o:x></r:li></r:Seq></a:RetouchInfo>",
            "",
        );
        let kept = merge(Some(foreign.as_bytes()), &spec, &Selection::default()).unwrap();
        let text = String::from_utf8(kept).unwrap();
        assert!(text.contains("urn:other") && !text.contains("centerX"));
    }

    /// Lightroom `dc:` 제목·키워드를 읽고, 정보를 줄 때만 소유해 바꾼다. 다른 dc 태그는 보존한다.
    #[test]
    fn lightroom_dc_info_round_trips_and_is_owned_only_with_info() {
        let body = "<dc:title><rdf:Alt xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:li xml:lang='en-US'>영문</rdf:li><rdf:li xml:lang='x-default'>호수 &amp; 마을</rdf:li></rdf:Alt></dc:title>\
            <dc:subject><rdf:Bag xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:li>드론</rdf:li><rdf:li>겨울</rdf:li></rdf:Bag></dc:subject>\
            <dc:creator><rdf:Seq xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:li>작가</rdf:li></rdf:Seq></dc:creator>";
        let input = external(body, "");
        let state = parse(input.as_bytes()).unwrap();
        let info = state.info.clone().unwrap();
        assert_eq!(info.title, "호수 & 마을");
        assert_eq!(info.keywords, ["드론", "겨울"]);
        assert!(info.caption.is_empty());

        // 정보 없이 병합하면 dc:는 원문 그대로다.
        let untouched = merge(Some(input.as_bytes()), &state.spec, &state.selection).unwrap();
        let text = std::str::from_utf8(&untouched).unwrap();
        assert!(
            text.contains("<rdf:li xml:lang='en-US'>영문</rdf:li>"),
            "{text}"
        );

        // 정보를 주면 소유 태그만 바꾸고 dc:creator는 보존한다.
        let mut next = info.clone();
        next.caption = "설명\n두 줄".into();
        next.keywords = vec!["호수".into()];
        next.title.clear();
        let merged = merge_with(
            Some(input.as_bytes()),
            &state.spec,
            &state.selection,
            Some(&next),
        )
        .unwrap();
        let text = std::str::from_utf8(&merged).unwrap();
        assert!(
            text.contains("<rdf:li>작가</rdf:li>"),
            "미소유 dc 보존: {text}"
        );
        assert!(!text.contains("dc:title"), "빈 제목은 지운다: {text}");
        let reread = parse(&merged).unwrap().info.unwrap();
        assert_eq!(reread, next);
        assert_eq!(
            merge_with(Some(&merged), &state.spec, &state.selection, Some(&next)).unwrap(),
            merged,
            "같은 값의 재병합은 바이트가 같다"
        );

        // 모르는 dc 구조는 정보만 버리고 편집·선별은 읽는다.
        let odd = external(
            "<dc:title><rdf:Alt xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'><rdf:li><b>굵게</b></rdf:li></rdf:Alt></dc:title>",
            "meta:Rating='4'",
        );
        let state = parse(odd.as_bytes()).unwrap();
        assert!(state.info.is_none());
        assert_eq!(state.selection.rating, 4);
    }

    /// Lightroom이 만든 사이드카(자체 값 없음)는 crs 톤·외관·흑백을 가져오고, 켈빈 같은 미소유 값은 보존한다.
    #[test]
    fn lightroom_sidecar_imports_crs_values() {
        let input = external(
            "",
            "a:Exposure2012='+0.50' a:Contrast2012='+25' a:Highlights2012='-40' a:Clarity2012='+15' a:ConvertToGrayscale='True' a:Temperature='5200' meta:Rating='3'",
        );
        let state = parse(input.as_bytes()).unwrap();
        assert_eq!(state.spec.exposure_ev(), 0.5);
        assert!((state.spec.highlights() + 0.4).abs() < 1e-6);
        let basic = state.spec.basic();
        assert!((basic.get(photo_core::basic::Slot::Clarity) - 0.15).abs() < 1e-6);
        assert!(basic.monochrome());
        assert_eq!(state.selection.rating, 3);
        let merged = merge(Some(input.as_bytes()), &state.spec, &state.selection).unwrap();
        let text = std::str::from_utf8(&merged).unwrap();
        assert!(
            text.contains("a:Temperature='5200'"),
            "미소유 값 보존: {text}"
        );
        assert_eq!(parse(&merged).unwrap().spec, state.spec);
        let broken = input.replace(
            "a:ConvertToGrayscale='True'",
            "a:ConvertToGrayscale='maybe'",
        );
        assert!(parse(broken.as_bytes()).is_err());
    }

    /// 키워드·저작권·미지 속성·주석의 원문 바이트와 별도 RDF 주체를 보존한다.
    #[test]
    fn merge_preserves_unknown_data_verbatim() {
        let unknown = "<!-- copyright 'A & B' -->\n<dc:subject><r:Bag><r:li>한글 &amp; 공백</r:li></r:Bag></dc:subject>";
        let input = external(
            &format!("{unknown}<edit:ExposureEv>0.25</edit:ExposureEv>"),
            "dc:rights = '이름 &#38; 회사' a:Contrast2012='15' a:Temperature='5200'",
        );
        let other = "<r:Description r:about='urn:other' xmlns:edit='http://ns.photo-editor-dev1.local/develop/1.0/' edit:ExposureEv='7'/>";
        let input = input.replace("</r:RDF>", &format!("{other}</r:RDF>"));
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.75);
        spec.set_sharpen(photo_core::sharpen::Sharpen::new([1.2, 3.0, 0.01]).unwrap());
        spec.set_denoise(photo_core::denoise::Denoise::new([0.3, 0.8, 0.6]).unwrap());
        let mut basic = photo_core::basic::Basic::default();
        basic.set(photo_core::basic::Slot::Vibrance, 0.35);
        spec.set_basic(basic);
        let selection = Selection {
            rating: 4,
            flag: 1,
            label: "검토 <A> & B".into(),
        };
        let result = merge(Some(input.as_bytes()), &spec, &selection).unwrap();
        let text = std::str::from_utf8(&result).unwrap();
        for preserved in [
            unknown,
            "dc:rights = '이름 &#38; 회사'",
            // 우리가 쓰지 않는 Lightroom 값(켈빈)은 원문 그대로 남는다.
            "a:Temperature='5200'",
            other,
            "<?xpacket begin='﻿'?>",
        ] {
            assert!(text.contains(preserved), "보존 실패: {preserved}");
        }
        // 우리가 쓰는 Lightroom 사본(대비)은 이전 값을 지우고 현재 편집의 척도 값으로 바뀐다.
        assert!(!text.contains("a:Contrast2012='15'"), "{text}");
        assert!(text.contains("/\">+0</crs:Contrast2012>"), "{text}");
        let state = parse(&result).unwrap();
        assert_eq!(state.spec, spec);
        assert_eq!(state.selection, selection);
        assert_eq!(
            merge(Some(&result), &spec, &selection).unwrap(),
            result,
            "같은 저장이 공백을 계속 늘려서는 안 된다"
        );
    }

    /// 자기 닫힘·속성 표현·접두사 충돌을 처리하면서 원래 라벨 값도 복원한다.
    #[test]
    fn empty_description_and_all_selection_states_round_trip() {
        let input = format!(
            "<r:RDF xmlns:r='{RDF}'><r:Description xmlns:pdev='urn:other' xmlns:q='{NS_URI}' q:ExposureEv='0.5' pdev:Future='keep'/></r:RDF>"
        );
        for rating in 0..=5 {
            for flag in -1..=1 {
                let selection = Selection {
                    rating,
                    flag,
                    label: "빨강 'A' \"B\"".into(),
                };
                let bytes =
                    merge(Some(input.as_bytes()), &EditSpec::neutral(), &selection).unwrap();
                assert!(
                    std::str::from_utf8(&bytes)
                        .unwrap()
                        .contains("pdev:Future='keep'")
                );
                assert_eq!(parse(&bytes).unwrap().selection, selection);
            }
        }
    }

    /// 손상 XML·미정의 접두사·중복 값·한정자가 있는 소유 값은 자동 교체하지 않는다.
    #[test]
    fn malformed_and_ambiguous_documents_are_not_rewritten() {
        let cases = [
            "<rdf:RDF><rdf:Description/>".into(),
            format!(
                "<?xml version='1.0' encoding='ISO-8859-1'?>{}",
                external("", "")
            ),
            external("<edit:ExposureEv>NaN</edit:ExposureEv>", ""),
            external(
                "<edit:ExposureEv>1</edit:ExposureEv>",
                "edit:ExposureEv='2'",
            ),
            external("<edit:ExposureEv note='keep'>1</edit:ExposureEv>", ""),
            external("<edit:ExposureEv><!-- note -->1</edit:ExposureEv>", ""),
            external("<edit:ExposureEv><r:Seq/></edit:ExposureEv>", ""),
            external("", "meta:Rating='6'"),
            external("<edit:HslRed>1 2</edit:HslRed>", ""),
            format!(
                "<!DOCTYPE x [<!ENTITY ev '1'>]>{}",
                external("<edit:ExposureEv>&ev;</edit:ExposureEv>", "")
            ),
        ];
        for text in cases {
            assert!(parse(text.as_bytes()).is_err(), "읽기 허용: {text}");
            assert!(
                merge(
                    Some(text.as_bytes()),
                    &EditSpec::neutral(),
                    &Selection::default()
                )
                .is_err(),
                "교체 허용: {text}"
            );
        }
    }

    /// 같은 빈 사진 주체의 여러 Description에 흩어진 소유 속성은 한 번만 기록한다.
    #[test]
    fn multiple_descriptions_preserve_foreign_attributes() {
        let input = format!(
            "<r:RDF xmlns:r='{RDF}' xmlns:q='{NS_URI}'><r:Description r:about='' q:ExposureEv='1'/><r:Description r:about='' q:ContrastSlope='1.5' xmlns:z='urn:unknown' z:Keep='yes'/></r:RDF>"
        );
        let spec = parse(input.as_bytes()).unwrap().spec;
        assert_eq!(spec.exposure_ev(), 1.0);
        assert_eq!(spec.contrast(), 1.5);
        let result = merge(Some(input.as_bytes()), &spec, &Selection::default()).unwrap();
        assert_eq!(parse(&result).unwrap().spec, spec);
        assert!(
            std::str::from_utf8(&result)
                .unwrap()
                .contains("z:Keep='yes'")
        );
    }

    /// 생성 후 재검증으로 문자 수와 XML 금지 문자를 외부 파일에 보내지 않는다.
    #[test]
    fn generated_xml_rejects_control_characters_and_size_overflow() {
        let selection = Selection {
            label: "bad\u{0001}label".into(),
            ..Default::default()
        };
        assert!(merge(None, &EditSpec::neutral(), &selection).is_err());
        assert!(parse(&vec![b' '; MAX_BYTES + 1]).is_err());
        let input = external(&format!("<!--{}-->", "a".repeat(MAX_BYTES - 600)), "");
        assert!(input.len() < MAX_BYTES);
        assert!(
            merge(
                Some(input.as_bytes()),
                &EditSpec::neutral(),
                &Selection::default()
            )
            .is_err()
        );
    }
    /// 외부 태그를 보존하며 곡선을 추가·해제하고 중복 없이 반복 동기화한다.
    #[test]
    fn camera_curve_merge_removal_preserves_foreign_properties() {
        let input = external(
            "<edit:FutureSetting>keep</edit:FutureSetting>",
            "dc:rights='owner'",
        );
        let look = photo_core::camera_look::CameraLook::new(std::array::from_fn(|i| {
            [((i as f32 / 32.0).sqrt() * 65535.0).round() as u16; 3]
        }))
        .unwrap();
        let mut spec = EditSpec::neutral();
        spec.set_camera_look(Some(look));
        let merged = merge(Some(input.as_bytes()), &spec, &Selection::default()).unwrap();
        assert_eq!(parse(&merged).unwrap().spec, spec);
        assert_eq!(
            merge(Some(&merged), &spec, &Selection::default()).unwrap(),
            merged
        );
        spec.set_camera_look(None);
        let removed = merge(Some(&merged), &spec, &Selection::default()).unwrap();
        let text = String::from_utf8(removed.clone()).unwrap();
        assert!(text.contains("FutureSetting>keep"));
        assert!(text.contains("dc:rights='owner'"));
        assert!(!text.contains("CameraLookV1"));
        assert!(parse(&removed).unwrap().spec.camera_look().is_none());
    }
}
