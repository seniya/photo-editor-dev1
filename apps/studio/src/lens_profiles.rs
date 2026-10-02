//! 렌즈 프로필 자동 보정의 자료 읽기(roadmap_132 G8).
//!
//! 1. DNG 내장 보정: 파일의 OpcodeList3(태그 51022)을 IFD0·SubIFD에서 찾는다.
//! 2. lensfun 자료: 사용자가 지정한 폴더의 XML(lensfun `data/db`)을 읽어 카메라·렌즈를 찾는다.
//!    앱은 lensfun 자료를 배포하지 않는다(CC BY-SA 자료는 사용자가 받는다, ADR-0153).
//!
//! 찾은 곡선은 core [`photo_core::lens_profile`]이 수동 렌즈 값에 맞춘다.
use photo_core::lens_profile::{
    DngOpcodes, LensfunDistortion, LensfunVignetting, Sensor, fit_distortion, fit_vignette,
    lens_values, parse_opcode_list,
};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// DNG OpcodeList3 태그.
const OPCODE_LIST3: u16 = 51022;
/// SubIFDs 태그.
const SUB_IFDS: u16 = 330;

/// DNG 파일의 렌즈 보정 opcode. DNG가 아니거나 없으면 `None`.
pub fn dng_opcodes(path: &Path) -> Option<DngOpcodes> {
    let ext = path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("dng") {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut read = |offset: u64, n: usize| -> Option<Vec<u8>> {
        if n > 16 * 1024 * 1024 || offset.checked_add(n as u64)? > len {
            return None;
        }
        let mut buf = vec![0; n];
        file.seek(SeekFrom::Start(offset)).ok()?;
        file.read_exact(&mut buf).ok()?;
        Some(buf)
    };
    let head = read(0, 8)?;
    let little = match &head[..4] {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_of = |b: &[u8]| {
        let a = [b[0], b[1]];
        if little {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        }
    };
    let u32_of = |b: &[u8]| {
        let a = [b[0], b[1], b[2], b[3]];
        if little {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        }
    };
    let mut queue = vec![(u64::from(u32_of(&head[4..8])), 0u8)];
    let mut seen = 0;
    while let Some((offset, depth)) = queue.pop() {
        seen += 1;
        if seen > 32 || offset == 0 {
            continue;
        }
        let count = u16_of(&read(offset, 2)?) as usize;
        let entries = read(offset + 2, count.min(1000) * 12)?;
        for entry in entries.as_chunks::<12>().0 {
            let (tag, kind, n) = (
                u16_of(&entry[..2]),
                u16_of(&entry[2..4]),
                u32_of(&entry[4..8]),
            );
            match tag {
                OPCODE_LIST3 if kind == 7 => {
                    let n = n as usize;
                    let bytes = if n <= 4 {
                        entry[8..8 + n].to_vec()
                    } else {
                        read(u64::from(u32_of(&entry[8..12])), n)?
                    };
                    let opcodes = parse_opcode_list(&bytes);
                    if opcodes.warp.is_some() || opcodes.vignette.is_some() {
                        return Some(opcodes);
                    }
                }
                SUB_IFDS if depth < 2 && (kind == 4 || kind == 13) => {
                    if n == 1 {
                        queue.push((u64::from(u32_of(&entry[8..12])), depth + 1));
                    } else if let Some(list) =
                        read(u64::from(u32_of(&entry[8..12])), n.min(16) as usize * 4)
                    {
                        queue.extend(
                            list.as_chunks::<4>()
                                .0
                                .iter()
                                .map(|c| (u64::from(u32_of(c)), depth + 1)),
                        );
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// lensfun 카메라.
#[derive(Clone, Debug)]
struct Camera {
    maker: String,
    model: String,
    crop: f64,
}

/// lensfun 왜곡 항목.
#[derive(Clone, Copy, Debug)]
struct DistortionEntry {
    focal: f64,
    model: LensfunDistortion,
}

/// lensfun 비네팅 항목.
#[derive(Clone, Copy, Debug)]
struct VignettingEntry {
    focal: f64,
    aperture: f64,
    distance: f64,
    model: LensfunVignetting,
}

/// lensfun 렌즈.
#[derive(Clone, Debug)]
struct LensEntry {
    maker: String,
    model: String,
    sensor: Sensor,
    distortion: Vec<(DistortionEntry, Sensor)>,
    vignetting: Vec<(VignettingEntry, Sensor)>,
}

/// 읽은 lensfun 자료.
#[derive(Clone, Debug, Default)]
pub struct Database {
    cameras: Vec<Camera>,
    lenses: Vec<LensEntry>,
}

/// 자동 보정 결과.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// 맞춘 렌즈 값.
    pub lens: photo_core::lens::Lens,
    /// 사용자에게 보일 출처.
    pub source: String,
}

/// 소문자 영숫자 낱말(글자·숫자 경계도 나눈다). `EF24-105mm` → ef, 24, 105, mm.
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut digit = None;
    for c in text.to_lowercase().chars() {
        let is_digit = c.is_ascii_digit() || (c == '.' && digit == Some(true));
        if !(c.is_alphanumeric() || is_digit) {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            digit = None;
            continue;
        }
        if digit.is_some_and(|d| d != is_digit) && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        digit = Some(is_digit);
        word.push(c);
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// 가로세로비 표기("3:2" 또는 "1.5").
fn aspect(text: &str) -> Option<f64> {
    let v = match text.split_once(':') {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
        None => text.trim().parse().ok()?,
    };
    (v.is_finite() && v > 0.0).then_some(v.max(1.0 / v))
}

impl Database {
    /// 폴더(하위 폴더 포함)의 XML을 모두 읽는다. 읽은 렌즈가 없으면 오류다.
    pub fn load(folder: &Path) -> Result<Self, String> {
        let mut db = Self::default();
        let mut stack = vec![folder.to_path_buf()];
        let mut files = 0;
        while let Some(dir) = stack.pop() {
            let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    files += 1;
                    db.parse(&text);
                }
            }
        }
        if db.lenses.is_empty() {
            return Err(format!(
                "lensfun 자료를 찾지 못했습니다(XML {files}개). lensfun의 data/db 폴더를 고르세요."
            ));
        }
        Ok(db)
    }

    /// XML 하나를 더한다. 형식이 맞지 않는 항목은 건너뛴다.
    fn parse(&mut self, text: &str) {
        // lensfun 파일은 외부 DTD를 선언한다(내용은 읽지 않는다).
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        let Ok(doc) = roxmltree::Document::parse_with_options(text, options) else {
            return;
        };
        let child_text = |node: roxmltree::Node, name: &str| {
            node.children()
                .find(|c| c.has_tag_name(name) && c.attribute("lang").is_none())
                .and_then(|c| c.text())
                .map(|t| t.trim().to_string())
        };
        let number = |node: roxmltree::Node, name: &str| -> Option<f64> {
            node.attribute(name)?
                .parse()
                .ok()
                .filter(|v: &f64| v.is_finite())
        };
        for node in doc.root_element().children().filter(|n| n.is_element()) {
            match node.tag_name().name() {
                "camera" => {
                    if let (Some(maker), Some(model)) =
                        (child_text(node, "maker"), child_text(node, "model"))
                    {
                        let crop = child_text(node, "cropfactor")
                            .and_then(|c| c.parse().ok())
                            .unwrap_or(1.0);
                        self.cameras.push(Camera { maker, model, crop });
                    }
                }
                "lens" => {
                    let (Some(maker), Some(model)) =
                        (child_text(node, "maker"), child_text(node, "model"))
                    else {
                        continue;
                    };
                    let sensor = Sensor {
                        crop: child_text(node, "cropfactor")
                            .and_then(|c| c.parse().ok())
                            .unwrap_or(1.0),
                        aspect: child_text(node, "aspect-ratio")
                            .and_then(|a| aspect(&a))
                            .unwrap_or(1.5),
                    };
                    let mut lens = LensEntry {
                        maker,
                        model,
                        sensor,
                        distortion: Vec::new(),
                        vignetting: Vec::new(),
                    };
                    for calibration in node.children().filter(|c| c.has_tag_name("calibration")) {
                        // 보정 묶음이 자기 센서를 적으면 그것을 쓴다(lensfun 자료 형식 2).
                        let sensor = Sensor {
                            crop: number(calibration, "cropfactor").unwrap_or(sensor.crop),
                            aspect: calibration
                                .attribute("aspect-ratio")
                                .and_then(aspect)
                                .unwrap_or(sensor.aspect),
                        };
                        for item in calibration.children().filter(|c| c.is_element()) {
                            let Some(focal) = number(item, "focal") else {
                                continue;
                            };
                            let get = |name| number(item, name).unwrap_or(0.0);
                            match (item.tag_name().name(), item.attribute("model")) {
                                ("distortion", Some(model)) => {
                                    let model = match model {
                                        "poly3" => LensfunDistortion::Poly3(get("k1")),
                                        "poly5" => LensfunDistortion::Poly5(get("k1"), get("k2")),
                                        "ptlens" => {
                                            LensfunDistortion::PtLens(get("a"), get("b"), get("c"))
                                        }
                                        _ => continue,
                                    };
                                    lens.distortion
                                        .push((DistortionEntry { focal, model }, sensor));
                                }
                                ("vignetting", Some("pa")) => lens.vignetting.push((
                                    VignettingEntry {
                                        focal,
                                        aperture: number(item, "aperture").unwrap_or(8.0),
                                        distance: number(item, "distance").unwrap_or(1000.0),
                                        model: LensfunVignetting {
                                            k: [get("k1"), get("k2"), get("k3")],
                                        },
                                    },
                                    sensor,
                                )),
                                _ => {}
                            }
                        }
                    }
                    if !lens.distortion.is_empty() || !lens.vignetting.is_empty() {
                        self.lenses.push(lens);
                    }
                }
                _ => {}
            }
        }
    }

    /// 렌즈 수.
    pub fn lens_count(&self) -> usize {
        self.lenses.len()
    }

    /// EXIF 카메라와 같은 lensfun 카메라의 크롭 팩터.
    fn camera_crop(&self, make: &str, model: &str) -> Option<f64> {
        let make_first = tokens(make).into_iter().next()?;
        let model_tokens = tokens(model);
        self.cameras
            .iter()
            .filter(|c| tokens(&c.maker).first() == Some(&make_first))
            .find(|c| {
                let t = tokens(&c.model);
                t == model_tokens || t.ends_with(&model_tokens) || model_tokens.ends_with(&t)
            })
            .map(|c| c.crop)
    }

    /// EXIF 렌즈 이름과 가장 잘 맞는 렌즈. 숫자(초점거리·조리개)는 모두 같아야 한다.
    /// 같은 렌즈가 센서별로 여럿이면 카메라 크롭 이하 중 가장 가까운 보정을 고른다(lensfun 규칙:
    /// 더 작은 센서로 잰 보정은 모서리를 덮지 못한다). 카메라 크롭을 모르면 가장 큰 센서다.
    fn find_lens(&self, name: &str, camera_crop: Option<f64>) -> Option<&LensEntry> {
        let wanted = tokens(name);
        let numbers = |t: &[String]| -> Vec<String> {
            t.iter()
                .filter(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))
                .cloned()
                .collect()
        };
        let wanted_numbers = numbers(&wanted);
        if wanted_numbers.is_empty() {
            return None;
        }
        self.lenses
            .iter()
            .filter_map(|lens| {
                let maker = tokens(&lens.maker);
                let model: Vec<String> = tokens(&lens.model)
                    .into_iter()
                    .filter(|t| !maker.contains(t))
                    .collect();
                let model_numbers = numbers(&model);
                if model_numbers.is_empty()
                    || model_numbers.iter().any(|n| !wanted_numbers.contains(n))
                    || wanted_numbers.iter().any(|n| !model_numbers.contains(n))
                {
                    return None;
                }
                let common = model.iter().filter(|t| wanted.contains(t)).count();
                let score = common as f64 / model.len().max(wanted.len()) as f64;
                (score >= 0.5).then_some((score, lens))
            })
            .max_by(|a, b| {
                // 점수가 같으면 크롭이 맞는 쪽.
                let fit = |l: &LensEntry| match camera_crop {
                    Some(c) if l.sensor.crop <= c + 0.01 => l.sensor.crop,
                    Some(_) => -l.sensor.crop - 100.0,
                    None => -l.sensor.crop,
                };
                a.0.total_cmp(&b.0).then(fit(a.1).total_cmp(&fit(b.1)))
            })
            .map(|(_, lens)| lens)
    }
}

/// 초점거리로 왜곡 항목을 보간한다(같은 모델끼리만).
fn interpolate(
    entries: &[(DistortionEntry, Sensor)],
    focal: f64,
) -> Option<(LensfunDistortion, Sensor)> {
    let mut sorted = entries.to_vec();
    sorted.sort_by(|a, b| a.0.focal.total_cmp(&b.0.focal));
    let below = sorted.iter().rev().find(|e| e.0.focal <= focal);
    let above = sorted.iter().find(|e| e.0.focal >= focal);
    match (below, above) {
        (Some(a), Some(b)) if b.0.focal > a.0.focal => {
            let t = (focal - a.0.focal) / (b.0.focal - a.0.focal);
            Some((a.0.model.lerp(b.0.model, t), a.1))
        }
        (Some(e), _) | (None, Some(e)) => Some((e.0.model, e.1)),
        (None, None) => None,
    }
}

/// 사진의 렌즈 값을 프로필에서 찾는다. DNG 내장 보정을 먼저, 없으면 lensfun 자료를 쓴다.
///
/// `orientation`은 사진 표시 방향(광학 중심을 렌즈 좌표로 옮긴다), `size`는 원본 활성 영역 크기다.
pub fn find(
    photo: &photo_catalog::Photo,
    database: Option<&Database>,
    orientation: photo_core::orientation::Orientation,
    size: (u32, u32),
) -> Result<Found, String> {
    if let Some(opcodes) = dng_opcodes(&photo.path) {
        let center = opcodes
            .warp
            .map(|w| w.center)
            .or(opcodes.vignette.map(|v| v.center))
            .unwrap_or([0.5, 0.5]);
        let center = orientation.forward([center[0] as f32, center[1] as f32]);
        let k = opcodes.warp.map(|w| fit_distortion(|r| w.factor(r)));
        let v = opcodes.vignette.map(|v| fit_vignette(|r| v.gain(r)));
        let lens = lens_values(k, v, center).ok_or("DNG 렌즈 보정 값이 범위를 벗어났습니다.")?;
        return Ok(Found {
            lens,
            source: "DNG 내장 렌즈 보정".into(),
        });
    }
    let capture = photo.metadata.capture.clone().unwrap_or_default();
    let Some(database) = database else {
        return Err("이 사진에는 내장 렌즈 보정이 없습니다. lensfun 자료 폴더를 지정하면 렌즈 프로필로 보정합니다.".into());
    };
    let name = capture
        .lens
        .filter(|l| !l.trim().is_empty())
        .ok_or("사진에 렌즈 이름(EXIF)이 없어 프로필을 찾을 수 없습니다.")?;
    let camera_crop = database.camera_crop(&photo.metadata.make, &photo.metadata.model);
    let lens = database
        .find_lens(&name, camera_crop)
        .ok_or_else(|| format!("lensfun 자료에 '{name}'과 맞는 렌즈가 없습니다."))?;
    let focal = match capture.focal_length_mm.map(f64::from) {
        Some(f) if f > 0.0 => f,
        _ => lens
            .distortion
            .first()
            .map(|d| d.0.focal)
            .or(lens.vignetting.first().map(|v| v.0.focal))
            .ok_or("초점거리가 없습니다.")?,
    };
    let (w, h) = (size.0.max(1) as f64, size.1.max(1) as f64);
    let camera = Sensor {
        crop: camera_crop.unwrap_or(lens.sensor.crop),
        aspect: w.max(h) / w.min(h),
    };
    let k = interpolate(&lens.distortion, focal)
        .map(|(model, sensor)| fit_distortion(model.factor_for(sensor, camera)));
    let aperture = capture.aperture.map(f64::from).unwrap_or(8.0).max(0.5);
    let v = lens
        .vignetting
        .iter()
        .min_by(|a, b| {
            let score = |e: &VignettingEntry| {
                2.0 * (e.focal / focal).ln().abs() + (e.aperture / aperture).log2().abs()
                    - 1e-6 * e.distance
            };
            score(&a.0).total_cmp(&score(&b.0))
        })
        .map(|(entry, sensor)| fit_vignette(entry.model.gain_for(*sensor, camera)));
    let lens_values = lens_values(k, v, [0.5, 0.5]).ok_or("렌즈 값이 범위를 벗어났습니다.")?;
    Ok(Found {
        lens: lens_values,
        source: if tokens(&lens.model).first() == tokens(&lens.maker).first() {
            format!("lensfun · {} · {focal:.0}mm", lens.model)
        } else {
            format!("lensfun · {} {} · {focal:.0}mm", lens.maker, lens.model)
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 작은 lensfun 자료.
    const XML: &str = r#"<lensdatabase version="2">
  <camera><maker>Sony</maker><model>ILCE-7M3</model><mount>Sony E</mount><cropfactor>1.0</cropfactor></camera>
  <camera><maker>Sony</maker><model>ILCE-6400</model><mount>Sony E</mount><cropfactor>1.534</cropfactor></camera>
  <lens>
    <maker>Sony</maker><model>FE 28-70mm f/3.5-5.6 OSS</model><mount>Sony E</mount><cropfactor>1.0</cropfactor>
    <calibration>
      <distortion model="ptlens" focal="28" a="0.01" b="-0.04" c="0"/>
      <distortion model="ptlens" focal="70" a="0" b="0.01" c="0"/>
      <vignetting model="pa" focal="28" aperture="3.5" distance="10" k1="-0.6" k2="0.2" k3="-0.1"/>
      <vignetting model="pa" focal="28" aperture="8" distance="10" k1="-0.2" k2="0" k3="0"/>
    </calibration>
  </lens>
  <lens>
    <maker>Sony</maker><model>FE 50mm f/1.8</model><mount>Sony E</mount><cropfactor>1.0</cropfactor>
    <calibration><distortion model="poly3" focal="50" k1="0.01"/></calibration>
  </lens>
</lensdatabase>"#;

    /// 사진 하나.
    fn photo(
        make: &str,
        model: &str,
        lens: &str,
        focal: f32,
        aperture: f32,
    ) -> photo_catalog::Photo {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.ARW");
        std::fs::write(&path, b"raw").unwrap();
        let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
        let metadata = photo_catalog::PhotoMetadata {
            make: make.into(),
            model: model.into(),
            width: 6000,
            height: 4000,
            capture: Some(photo_core::capture::CaptureMetadata {
                lens: Some(lens.into()),
                focal_length_mm: Some(focal),
                aperture: Some(aperture),
                ..Default::default()
            }),
        };
        catalog.register(&path, &metadata).unwrap()
    }

    /// 렌즈 이름 낱말 맞춤, 카메라 크롭, 초점거리 보간, 비네팅 선택.
    #[test]
    fn lensfun_lookup_and_fit() {
        assert_eq!(
            tokens("FE 28-70mm F3.5-5.6 OSS"),
            ["fe", "28", "70", "mm", "f", "3.5", "5.6", "oss"]
        );
        let mut db = Database::default();
        db.parse(XML);
        assert_eq!(db.lens_count(), 2);
        assert_eq!(db.camera_crop("SONY", "ILCE-6400"), Some(1.534));
        assert!(db.find_lens("FE 28-70mm F3.5-5.6 OSS", None).is_some());
        assert_eq!(
            db.find_lens("FE 50mm F1.8", None).unwrap().model,
            "FE 50mm f/1.8"
        );
        assert!(
            db.find_lens("FE 24-70mm F2.8 GM", None).is_none(),
            "숫자가 다르면 다른 렌즈"
        );

        let wide = photo("SONY", "ILCE-7M3", "FE 28-70mm F3.5-5.6 OSS", 28.0, 3.5);
        let found = find(
            &wide,
            Some(&db),
            photo_core::orientation::Orientation::NORMAL,
            (6000, 4000),
        )
        .unwrap();
        let v = found.lens.values();
        assert!(v[0] < 0.0, "28mm 술통형 왜곡은 음의 k: {v:?}");
        assert!(v[3] > 0.3, "개방 조리개 비네팅 보정: {v:?}");
        assert!(found.source.contains("28-70"));
        let tele = photo("SONY", "ILCE-7M3", "FE 28-70mm F3.5-5.6 OSS", 70.0, 8.0);
        let v70 = find(
            &tele,
            Some(&db),
            photo_core::orientation::Orientation::NORMAL,
            (6000, 4000),
        )
        .unwrap()
        .lens
        .values();
        assert!(v70[0] > 0.0 && v70[3] < v[3], "{v70:?}");
        // 크롭 바디는 렌즈 가운데만 보므로 왜곡이 작다.
        let crop = photo("SONY", "ILCE-6400", "FE 28-70mm F3.5-5.6 OSS", 28.0, 3.5);
        let vc = find(
            &crop,
            Some(&db),
            photo_core::orientation::Orientation::NORMAL,
            (6000, 4000),
        )
        .unwrap()
        .lens
        .values();
        assert!(vc[0].abs() < v[0].abs(), "{vc:?} {v:?}");
        let unknown = photo("SONY", "ILCE-7M3", "Samyang 35mm", 35.0, 2.0);
        assert!(
            find(
                &unknown,
                Some(&db),
                photo_core::orientation::Orientation::NORMAL,
                (6000, 4000)
            )
            .is_err()
        );
        assert!(
            find(
                &wide,
                None,
                photo_core::orientation::Orientation::NORMAL,
                (6000, 4000)
            )
            .is_err()
        );
    }

    /// 실제 lensfun 자료 폴더(`PHOTO_LENSFUN_DB`)에서 흔한 렌즈를 찾아 값이 그럴듯한지 본다.
    #[test]
    #[ignore = "PHOTO_LENSFUN_DB(lensfun data/db 폴더)가 필요하다"]
    fn real_lensfun_database() {
        let folder = std::env::var("PHOTO_LENSFUN_DB").expect("PHOTO_LENSFUN_DB");
        let db = Database::load(Path::new(&folder)).unwrap();
        assert!(db.lens_count() > 50, "{}", db.lens_count());
        for (make, model, lens, focal, aperture) in [
            ("SONY", "ILCE-7M3", "FE 28-70mm F3.5-5.6 OSS", 28.0, 3.5),
            (
                "Canon",
                "EOS 5D Mark II",
                "EF24-105mm f/4L IS USM",
                24.0,
                4.0,
            ),
            ("FUJIFILM", "X-T3", "XF18-55mmF2.8-4 R LM OIS", 18.0, 2.8),
        ] {
            let photo = photo(make, model, lens, focal, aperture);
            let found = find(
                &photo,
                Some(&db),
                photo_core::orientation::Orientation::NORMAL,
                (6000, 4000),
            )
            .unwrap_or_else(|e| panic!("{lens}: {e}"));
            let v = found.lens.values();
            eprintln!("{lens}: {} → {v:?}", found.source);
            assert!(v[0] < 0.0, "광각 끝 술통형: {lens} {v:?}");
            assert!(v[3] > 0.5, "개방 비네팅: {lens} {v:?}");
        }
    }

    /// DNG의 SubIFD 안 OpcodeList3를 찾는다(작은 끝 TIFF).
    #[test]
    fn finds_opcode_list_in_sub_ifd() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.dng");
        // OpcodeList: 왜곡 하나(큰 끝).
        let mut list = 1u32.to_be_bytes().to_vec();
        list.extend(1u32.to_be_bytes());
        list.extend(0x0103_0000u32.to_be_bytes());
        list.extend(0u32.to_be_bytes());
        let mut body = 1u32.to_be_bytes().to_vec();
        for v in [1.0f64, -0.05, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5] {
            body.extend(v.to_be_bytes());
        }
        list.extend((body.len() as u32).to_be_bytes());
        list.extend(body);
        // 머리글 8 + IFD0(항목 1개: SubIFDs) 18 → SubIFD at 26(항목 1개: OpcodeList3) 18 → 자료 at 44.
        let mut tiff = b"II*\0".to_vec();
        tiff.extend(8u32.to_le_bytes());
        tiff.extend(1u16.to_le_bytes());
        tiff.extend(SUB_IFDS.to_le_bytes());
        tiff.extend(4u16.to_le_bytes());
        tiff.extend(1u32.to_le_bytes());
        tiff.extend(26u32.to_le_bytes());
        tiff.extend(0u32.to_le_bytes());
        tiff.extend(1u16.to_le_bytes());
        tiff.extend(OPCODE_LIST3.to_le_bytes());
        tiff.extend(7u16.to_le_bytes());
        tiff.extend((list.len() as u32).to_le_bytes());
        tiff.extend(44u32.to_le_bytes());
        tiff.extend(0u32.to_le_bytes());
        tiff.extend(&list);
        std::fs::write(&path, &tiff).unwrap();
        let opcodes = dng_opcodes(&path).unwrap();
        assert_eq!(opcodes.warp.unwrap().radial[1], -0.05);
        assert!(dng_opcodes(&dir.path().join("a.ARW")).is_none());
    }
}
