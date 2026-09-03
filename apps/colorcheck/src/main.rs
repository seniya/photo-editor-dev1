//! # colorcheck
//!
//! 현상된 이미지에서 컬러체커 차트를 읽어 **색 정확도를 측정한다.**
//!
//! ## 왜 이미지를 입력으로 받는가
//!
//! 이 도구는 RAW를 읽지 않는다. 이미 현상된 PNG를 받는다. 그 덕에 두 가지가 가능해진다.
//!
//! - 우리 파이프라인이 아닌 **다른 현상기의 출력도 같은 잣대로 측정**할 수 있다.
//!   Phase 1의 완료 조건(E2)이 결국 다른 현상기와의 비교이므로 이것이 필요하다
//! - GPU도 LibRaw도 필요하지 않아, 측정이 개발 환경에 묶이지 않는다
//!
//! ## 기준값 없이 무엇을 판정할 수 있는가
//!
//! 차트 제조사의 공식 기준값은 아직 없다([OWNER-ACTIONS #9]). 그런데 **기준값이 없어도
//! "틀렸다"는 것은 확정할 수 있다.**
//!
//! - **중성 축 오차** — 중성색의 정답은 `a* = b* = 0`으로 정의된다. 그레이 패치의
//!   채도 C*ab가 곧 오차다. 이것이 크면 블랙 레벨 차감·화이트밸런스·색 변환 행렬 중
//!   하나가 틀린 것이다
//! - **그레이 램프 단조성** — 한 열의 패치는 명도 순으로 인쇄되어 있으므로 L*가 단조
//!   감소해야 한다. 어긋나면 톤 경로가 틀린 것이다
//!
//! 유채색 패치의 ΔE는 기준값이 있어야 한다. **기준값을 추측해 넣지 않는다** — 틀린
//! 기준값으로 측정한 색차는 아무 의미가 없고, 틀렸다는 것을 확인할 방법도 없다.
//!
//! ## 사용법
//!
//! ```text
//! colorcheck <이미지.png> --chart <스펙.toml> [--reference <기준값.toml>]
//! ```
//!
//! [OWNER-ACTIONS #9]: ../../../docs/OWNER-ACTIONS.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use photo_core::color::{Lab, srgb8_to_lab};

/// 중성 축 오차의 판정 경계 (C*ab).
///
/// 근거는 **지각 임계값이 ΔE ≈ 1**이라는 점이다. 넓은 평탄면에서는 그보다 작은
/// 색편차도 캐스트로 보일 수 있어 보수적으로 잡되, 촬영본의 조명 불균일과 센서
/// 노이즈가 섞여 들어오는 것을 감안했다.
///
/// **이 경계는 제안이며 확정된 규격이 아니다.** 기준값이 확보되어 유채색 ΔE와 함께
/// 볼 수 있게 되면 재검토한다(roadmap_02 §2.1).
const NEUTRAL_PASS: f64 = 2.0;
/// 조건부 통과 경계 (C*ab).
const NEUTRAL_CONDITIONAL: f64 = 4.0;

// ── 차트 스펙 ────────────────────────────────────────────────────────────

/// 차트 스펙 파일의 구조.
#[derive(Debug, serde::Deserialize)]
struct ChartSpec {
    name: String,
    #[serde(default)]
    source: String,
    /// 패치 간격에 대한 표본 정사각형의 한 변 비율.
    #[serde(default = "default_sample_fraction")]
    sample_fraction: f64,
    panel: Vec<PanelSpec>,
    /// 중성(무채색) 패치 목록.
    #[serde(default)]
    neutral: Vec<String>,
    /// 그레이 램프 — 열 안에서 명도가 단조 감소해야 하는 묶음.
    #[serde(default)]
    ramp: Vec<RampSpec>,
}

fn default_sample_fraction() -> f64 {
    0.25
}

/// 패치 격자 하나. 코너 패치의 중심 네 점으로 정의한다.
#[derive(Debug, serde::Deserialize)]
struct PanelSpec {
    id: String,
    columns: Vec<String>,
    rows: u32,
    top_left: [f64; 2],
    top_right: [f64; 2],
    bottom_left: [f64; 2],
    bottom_right: [f64; 2],
}

#[derive(Debug, serde::Deserialize)]
struct RampSpec {
    id: String,
    patches: Vec<String>,
}

// ── 기준값 ───────────────────────────────────────────────────────────────

/// 제조사 공식 기준값 파일의 구조.
#[derive(Debug, serde::Deserialize)]
struct ReferenceSpec {
    /// 출처. **비어 있으면 거부한다** — 근거 없는 기준값은 쓰지 않는다.
    source: String,
    /// 기준값의 백색점. sRGB 출력과 같은 D65가 아니면 색순응이 필요하다.
    #[serde(default)]
    illuminant: String,
    #[serde(default)]
    patch: Vec<ReferencePatch>,
}

#[derive(Debug, serde::Deserialize)]
struct ReferencePatch {
    id: String,
    /// CIE L*a*b*.
    lab: [f64; 3],
}

// ── 측정 ─────────────────────────────────────────────────────────────────

/// 패치 하나의 측정 결과.
struct Measured {
    /// 표본 중위값 (sRGB 8비트).
    rgb: [u8; 3],
    lab: Lab,
    /// 표본을 뜬 이미지 좌표 (진단용).
    at: (u32, u32),
    /// 표본 안에서 관측된 채널별 최대-최소 폭.
    ///
    /// 크면 패치 경계나 이물이 섞였다는 뜻이므로 그 측정값을 의심해야 한다.
    spread: u8,
}

struct Image {
    width: u32,
    height: u32,
    /// RGB8 (알파는 버린다).
    pixels: Vec<u8>,
}

impl Image {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2]]
    }
}

/// PNG를 읽어 RGB8로 만든다.
fn load_png(path: &Path) -> Result<Image, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("열기 실패: {e}"))?;
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG 헤더 읽기 실패: {e}"))?;

    let mut buf = vec![0u8; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("PNG 데이터 읽기 실패: {e}"))?;

    if info.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "8비트 PNG만 지원합니다 (입력 {:?})",
            info.bit_depth
        ));
    }

    // 채널 수에 맞춰 RGB만 뽑는다. 알파는 측정에 쓰지 않는다.
    let channels = match info.color_type {
        png::ColorType::Rgb => 3usize,
        png::ColorType::Rgba => 4,
        other => return Err(format!("지원하지 않는 색 타입입니다: {other:?}")),
    };

    let n = (info.width as usize) * (info.height as usize);
    let mut pixels = Vec::with_capacity(n * 3);
    for i in 0..n {
        let src = i * channels;
        pixels.extend_from_slice(&buf[src..src + 3]);
    }

    Ok(Image {
        width: info.width,
        height: info.height,
        pixels,
    })
}

/// 격자 안의 상대 위치 `(u, v)`를 정규화 이미지 좌표로 옮긴다.
///
/// 코너 네 점의 이중선형 보간이다. 차트가 약간 기울어져 있어도 코너를 제대로 잡으면
/// 따라간다. 심한 원근 왜곡은 보정하지 못하므로, 그런 촬영본은 패널을 더 잘게 나눠
/// 스펙을 써야 한다.
fn bilerp(p: &PanelSpec, u: f64, v: f64) -> (f64, f64) {
    let top = (
        p.top_left[0] + (p.top_right[0] - p.top_left[0]) * u,
        p.top_left[1] + (p.top_right[1] - p.top_left[1]) * u,
    );
    let bottom = (
        p.bottom_left[0] + (p.bottom_right[0] - p.bottom_left[0]) * u,
        p.bottom_left[1] + (p.bottom_right[1] - p.bottom_left[1]) * u,
    );
    (
        top.0 + (bottom.0 - top.0) * v,
        top.1 + (bottom.1 - top.1) * v,
    )
}

/// 패치 하나를 표본으로 뜬다.
///
/// 평균이 아니라 **중위값**을 쓴다. 패치 안의 먼지나 반사 같은 이상값이 평균은
/// 끌어당기지만 중위값은 거의 흔들지 않기 때문이다.
fn sample(image: &Image, cx: f64, cy: f64, half: i64) -> Measured {
    let ox = (cx * f64::from(image.width)).round() as i64;
    let oy = (cy * f64::from(image.height)).round() as i64;

    let mut channels: [Vec<u8>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for dy in -half..=half {
        for dx in -half..=half {
            let x = (ox + dx).clamp(0, i64::from(image.width) - 1) as u32;
            let y = (oy + dy).clamp(0, i64::from(image.height) - 1) as u32;
            let p = image.at(x, y);
            for c in 0..3 {
                channels[c].push(p[c]);
            }
        }
    }

    let mut rgb = [0u8; 3];
    let mut spread = 0u8;
    for c in 0..3 {
        channels[c].sort_unstable();
        rgb[c] = channels[c][channels[c].len() / 2];
        let s = channels[c][channels[c].len() - 1] - channels[c][0];
        spread = spread.max(s);
    }

    Measured {
        rgb,
        lab: srgb8_to_lab(rgb),
        at: (ox.max(0) as u32, oy.max(0) as u32),
        spread,
    }
}

/// 스펙에 따라 모든 패치를 측정한다.
fn measure(image: &Image, spec: &ChartSpec) -> Result<BTreeMap<String, Measured>, String> {
    let mut out = BTreeMap::new();

    for panel in &spec.panel {
        if panel.columns.len() < 2 || panel.rows < 2 {
            return Err(format!(
                "패널 '{}'은 최소 2x2여야 합니다 (코너 보간에 필요)",
                panel.id
            ));
        }

        // 표본 크기는 패치 간격에 비례하게 잡는다. 해상도가 바뀌어도 같은 면적을 본다.
        let pitch_x =
            (panel.top_right[0] - panel.top_left[0]).abs() / (panel.columns.len() - 1) as f64;
        let pitch_y = (panel.bottom_left[1] - panel.top_left[1]).abs() / (panel.rows - 1) as f64;
        let pitch_px = (pitch_x * f64::from(image.width)).min(pitch_y * f64::from(image.height));
        let half = ((pitch_px * spec.sample_fraction) / 2.0).round().max(1.0) as i64;

        for (ci, col) in panel.columns.iter().enumerate() {
            let u = ci as f64 / (panel.columns.len() - 1) as f64;
            for row in 1..=panel.rows {
                let v = f64::from(row - 1) / f64::from(panel.rows - 1);
                let (nx, ny) = bilerp(panel, u, v);
                let id = format!("{col}{row}");
                out.insert(id, sample(image, nx, ny, half));
            }
        }
    }

    Ok(out)
}

// ── 보고 ─────────────────────────────────────────────────────────────────

/// 중성 축 판정 결과.
struct NeutralVerdict {
    max: f64,
    mean: f64,
    worst: String,
}

fn report_neutral(
    spec: &ChartSpec,
    measured: &BTreeMap<String, Measured>,
) -> Option<NeutralVerdict> {
    if spec.neutral.is_empty() {
        println!("\n중성 축     : 스펙에 중성 패치가 없어 건너뜁니다.");
        return None;
    }

    println!("\n중성 축 오차 (E2a) — 중성색의 정답은 a*=b*=0이므로 기준값이 필요하지 않다");
    println!("  패치 |      sRGB     |    L*  |    a*  |    b*  |  C*ab | 표본폭");
    println!("  -----|---------------|--------|--------|--------|-------|-------");

    let mut sum = 0.0;
    let mut max = 0.0f64;
    let mut worst = String::new();
    let mut count = 0usize;

    for id in &spec.neutral {
        let Some(m) = measured.get(id) else {
            println!("  {id:<4} | (스펙에 없는 패치)");
            continue;
        };
        let c = m.lab.chroma();
        sum += c;
        count += 1;
        if c > max {
            max = c;
            worst = id.clone();
        }
        println!(
            "  {:<4} | {:3},{:3},{:3}   | {:6.2} | {:+6.2} | {:+6.2} | {:5.2} | {:5}",
            id, m.rgb[0], m.rgb[1], m.rgb[2], m.lab.l, m.lab.a, m.lab.b, c, m.spread
        );
    }

    if count == 0 {
        return None;
    }

    let mean = sum / count as f64;
    println!("\n  최대 C*ab  : {max:.2} ({worst})");
    println!("  평균 C*ab  : {mean:.2}");

    let verdict = if max < NEUTRAL_PASS {
        format!("통과 (최대 C*ab < {NEUTRAL_PASS:.1})")
    } else if max < NEUTRAL_CONDITIONAL {
        format!("조건부 통과 (최대 C*ab < {NEUTRAL_CONDITIONAL:.1}) — 원인 규명 필요")
    } else {
        format!("실패 (최대 C*ab >= {NEUTRAL_CONDITIONAL:.1})")
    };
    println!("  E2a 판정   : {verdict}");

    Some(NeutralVerdict { max, mean, worst })
}

/// 램프별 평균 채도. 패널 간 조명 색이 다르면 여기서 갈린다.
fn report_ramp(spec: &ChartSpec, measured: &BTreeMap<String, Measured>) -> bool {
    if spec.ramp.is_empty() {
        return true;
    }

    println!("\n그레이 램프 단조성 (E2b) — 한 열은 명도 순으로 인쇄되어 있다");
    let mut all_ok = true;

    for ramp in &spec.ramp {
        let values: Vec<(String, f64, f64)> = ramp
            .patches
            .iter()
            .filter_map(|id| {
                measured
                    .get(id)
                    .map(|m| (id.clone(), m.lab.l, m.lab.chroma()))
            })
            .collect();
        if values.len() < 2 {
            println!("  램프 {}: 패치가 부족해 건너뜁니다.", ramp.id);
            continue;
        }

        let mut monotonic = true;
        let mut steps = Vec::new();
        for w in values.windows(2) {
            let d = w[0].1 - w[1].1;
            steps.push(d);
            if d <= 0.0 {
                monotonic = false;
            }
        }
        all_ok &= monotonic;

        let chroma_mean = values.iter().map(|v| v.2).sum::<f64>() / values.len() as f64;
        println!(
            "  램프 {} : L* {} {}",
            ramp.id,
            values
                .iter()
                .map(|v| format!("{:.1}", v.1))
                .collect::<Vec<_>>()
                .join(" → "),
            if monotonic {
                "✅ 단조"
            } else {
                "❌ 역전"
            }
        );
        println!(
            "           단계 폭 {} / 평균 C*ab {:.2}",
            steps
                .iter()
                .map(|d| format!("{d:.1}"))
                .collect::<Vec<_>>()
                .join(" "),
            chroma_mean
        );
    }

    println!(
        "  E2b 판정   : {}",
        if all_ok {
            "통과 (모든 램프가 단조 감소)"
        } else {
            "실패 — 명도 역전이 있다. 톤 경로를 확인해야 한다"
        }
    );
    all_ok
}

/// 유채색 패치의 ΔE*ab. 기준값이 있어야 계산할 수 있다.
fn report_chromatic(
    spec: &ChartSpec,
    measured: &BTreeMap<String, Measured>,
    reference: Option<&ReferenceSpec>,
) {
    println!("\n유채색 ΔE*ab (E2c)");

    let Some(reference) = reference else {
        println!("  기준값 미제공 — 판정을 건너뜁니다.");
        println!("  차트 제조사의 공식 기준값이 있어야 계산할 수 있습니다.");
        println!("  기준값을 추측해 넣지 않습니다: 틀린 기준값으로 낸 ΔE는 의미가 없고,");
        println!("  틀렸다는 것을 확인할 방법도 없습니다 (OWNER-ACTIONS #9).");
        println!();
        println!("  참고로 유채색 패치의 측정값을 남겨 둡니다 — 기준값 확보 후 비교용입니다.");
        let neutral: std::collections::BTreeSet<&String> = spec.neutral.iter().collect();
        let mut line = String::new();
        for (id, m) in measured.iter().filter(|(id, _)| !neutral.contains(id)) {
            line.push_str(&format!(
                "  {id} L*{:.1} a*{:+.1} b*{:+.1}",
                m.lab.l, m.lab.a, m.lab.b
            ));
            if line.len() > 90 {
                println!("  {}", line.trim());
                line.clear();
            }
        }
        if !line.is_empty() {
            println!("  {}", line.trim());
        }
        return;
    };

    println!("  기준값 출처: {}", reference.source);
    if !reference.illuminant.is_empty() {
        println!("  기준 백색점: {}", reference.illuminant);
        if !reference.illuminant.eq_ignore_ascii_case("D65") {
            println!("             ⚠ 우리 측정은 D65 기준입니다. 백색점이 다르면 색순응 변환이");
            println!(
                "               필요하며 아직 구현되어 있지 않습니다. 아래 수치는 과대평가됩니다."
            );
        }
    }

    println!("  패치 |  측정 L*a*b*         |  기준 L*a*b*         | ΔE*ab");
    println!("  -----|----------------------|----------------------|------");

    let mut sum = 0.0;
    let mut max = 0.0f64;
    let mut worst = String::new();
    let mut count = 0usize;

    for p in &reference.patch {
        let Some(m) = measured.get(&p.id) else {
            continue;
        };
        let target = Lab {
            l: p.lab[0],
            a: p.lab[1],
            b: p.lab[2],
        };
        let de = m.lab.delta_e_ab(&target);
        sum += de;
        count += 1;
        if de > max {
            max = de;
            worst = p.id.clone();
        }
        println!(
            "  {:<4} | {:6.2} {:+6.2} {:+6.2} | {:6.2} {:+6.2} {:+6.2} | {:5.2}",
            p.id, m.lab.l, m.lab.a, m.lab.b, target.l, target.a, target.b, de
        );
    }

    if count == 0 {
        println!("  기준값에 이 차트의 패치가 없습니다.");
        return;
    }

    let mean = sum / count as f64;
    println!("\n  패치 {count}개 / 평균 ΔE*ab {mean:.2} / 최대 {max:.2} ({worst})");
    println!(
        "  E2c 판정   : {}",
        if mean < 3.0 {
            "통과 (평균 ΔE*ab < 3)"
        } else {
            "미달 (평균 ΔE*ab >= 3)"
        }
    );
}

// ── 진단 ─────────────────────────────────────────────────────────────────

/// 측정을 신뢰할 수 있는지에 대한 경고.
///
/// 수치를 내는 것보다 **그 수치를 믿어도 되는지**가 먼저다. 표본 폭이 크면 패치가
/// 아닌 곳을 재고 있을 수 있고, 클리핑된 패치는 색이 이미 뭉개져 있다.
fn report_diagnostics(measured: &BTreeMap<String, Measured>) {
    let mut wide = Vec::new();
    let mut clipped = Vec::new();
    let mut dark = Vec::new();

    for (id, m) in measured {
        // 표본 폭이 이 정도면 패치 경계나 이물이 섞였을 가능성이 높다.
        if m.spread > 24 {
            // 좌표를 함께 알려 준다. 스펙의 코너를 고칠 때 어디를 봐야 하는지
            // 아는 것이 "폭이 크다"는 사실보다 유용하다.
            wide.push(format!("{id}(폭{} @{},{})", m.spread, m.at.0, m.at.1));
        }
        if m.rgb.iter().any(|&c| c >= 250) {
            clipped.push(id.clone());
        }
        if m.rgb.iter().all(|&c| c <= 8) {
            dark.push(id.clone());
        }
    }

    if wide.is_empty() && clipped.is_empty() && dark.is_empty() {
        println!("\n진단        : 이상 없음 — 모든 패치가 균일하게 표본되었습니다.");
        return;
    }

    println!("\n진단");
    if !wide.is_empty() {
        println!("  ⚠ 표본 폭이 큰 패치: {}", wide.join(" "));
        println!("    패치 경계나 이물이 섞였을 수 있습니다. 차트 스펙의 코너 좌표를 확인하세요.");
    }
    if !clipped.is_empty() {
        println!("  ⚠ 클리핑된 패치: {}", clipped.join(" "));
        println!("    이미 채널이 포화되어 색 정보가 없습니다. 노출을 낮춰 다시 현상하세요.");
    }
    if !dark.is_empty() {
        println!("  ⚠ 지나치게 어두운 패치: {}", dark.join(" "));
        println!("    양자화 오차가 커서 색차 측정이 불안정합니다.");
    }
}

// ── 진입점 ───────────────────────────────────────────────────────────────

struct Args {
    image: PathBuf,
    chart: PathBuf,
    reference: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut image = None;
    let mut chart = None;
    let mut reference = None;

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--chart" => {
                chart = Some(PathBuf::from(
                    it.next().ok_or("--chart 다음에 파일 경로가 필요합니다")?,
                ));
            }
            "--reference" => {
                reference = Some(PathBuf::from(
                    it.next()
                        .ok_or("--reference 다음에 파일 경로가 필요합니다")?,
                ));
            }
            other if other.starts_with('-') => return Err(format!("알 수 없는 옵션: {other}")),
            other => {
                if image.is_some() {
                    return Err("입력 이미지는 하나만 지정할 수 있습니다".to_string());
                }
                image = Some(PathBuf::from(other));
            }
        }
    }

    Ok(Args {
        image: image.ok_or("입력 이미지가 필요합니다")?,
        chart: chart.ok_or("--chart로 차트 스펙을 지정해야 합니다")?,
        reference,
    })
}

fn read_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("읽기 실패: {e}"))?;
    toml::from_str(&text).map_err(|e| format!("파싱 실패: {e}"))
}

fn run() -> Result<(), String> {
    let args = parse_args()?;

    let image = load_png(&args.image)?;
    let spec: ChartSpec = read_toml(&args.chart)?;

    let reference: Option<ReferenceSpec> = match &args.reference {
        Some(path) => {
            let r: ReferenceSpec = read_toml(path)?;
            if r.source.trim().is_empty() {
                // 출처 없는 기준값은 쓰지 않는다. 색 정확도가 제품의 핵심 주장이므로
                // 그 근거의 출처가 분명해야 한다.
                return Err(format!(
                    "{}: `source`가 비어 있습니다. 기준값의 출처를 반드시 적어야 합니다.",
                    path.display()
                ));
            }
            Some(r)
        }
        None => None,
    };

    println!(
        "이미지      : {} ({} x {})",
        args.image.display(),
        image.width,
        image.height
    );
    println!("차트        : {} — {}", spec.name, args.chart.display());
    if !spec.source.is_empty() {
        println!("차트 출처   : {}", spec.source);
    }

    let measured = measure(&image, &spec)?;
    println!(
        "측정        : 패치 {}개 / 표본 정사각형 = 패치 간격의 {:.0}%",
        measured.len(),
        spec.sample_fraction * 100.0
    );

    report_diagnostics(&measured);
    let neutral = report_neutral(&spec, &measured);
    let ramp_ok = report_ramp(&spec, &measured);
    report_chromatic(&spec, &measured, reference.as_ref());

    println!("\n요약");
    match neutral {
        Some(v) => println!(
            "  E2a 중성 축 : 최대 C*ab {:.2} ({}) / 평균 {:.2}",
            v.max, v.worst, v.mean
        ),
        None => println!("  E2a 중성 축 : 측정하지 않음"),
    }
    println!(
        "  E2b 램프    : {}",
        if ramp_ok { "단조 ✅" } else { "역전 ❌" }
    );
    println!(
        "  E2c 유채색  : {}",
        if reference.is_some() {
            "위 표 참고"
        } else {
            "기준값 미제공 (OWNER-ACTIONS #9)"
        }
    );

    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("오류: {msg}\n");
            eprintln!(
                "사용법: colorcheck <이미지.png> --chart <스펙.toml> [--reference <기준값.toml>]"
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> PanelSpec {
        PanelSpec {
            id: "t".to_string(),
            columns: vec!["A".into(), "B".into(), "C".into()],
            rows: 3,
            top_left: [0.1, 0.2],
            top_right: [0.5, 0.2],
            bottom_left: [0.1, 0.8],
            bottom_right: [0.5, 0.8],
        }
    }

    /// 격자의 네 코너가 스펙에 적은 좌표로 정확히 돌아와야 한다.
    ///
    /// 코너가 어긋나면 모든 패치가 어긋나므로, 이것이 보간의 기본 전제다.
    #[test]
    fn corners_map_to_themselves() {
        let p = panel();
        for (u, v, expected) in [
            (0.0, 0.0, p.top_left),
            (1.0, 0.0, p.top_right),
            (0.0, 1.0, p.bottom_left),
            (1.0, 1.0, p.bottom_right),
        ] {
            let (x, y) = bilerp(&p, u, v);
            assert!((x - expected[0]).abs() < 1e-12, "u={u} v={v} x={x}");
            assert!((y - expected[1]).abs() < 1e-12, "u={u} v={v} y={y}");
        }
    }

    /// 격자 중앙은 네 코너의 평균이어야 한다.
    #[test]
    fn center_is_the_average_of_corners() {
        let p = panel();
        let (x, y) = bilerp(&p, 0.5, 0.5);
        assert!((x - 0.3).abs() < 1e-12, "x={x}");
        assert!((y - 0.5).abs() < 1e-12, "y={y}");
    }

    /// 기울어진 격자도 코너를 따라가야 한다.
    ///
    /// 차트가 정면이 아니면 위쪽 변과 아래쪽 변의 길이가 달라진다. 이중선형 보간이
    /// 그것을 따라가는지 확인한다.
    #[test]
    fn skewed_grid_follows_corners() {
        let p = PanelSpec {
            id: "skew".to_string(),
            columns: vec!["A".into(), "B".into()],
            rows: 2,
            top_left: [0.0, 0.0],
            top_right: [1.0, 0.0],
            bottom_left: [0.2, 1.0],
            bottom_right: [0.8, 1.0],
        };
        // 아래쪽 변의 중간은 (0.5, 1.0)이다.
        let (x, y) = bilerp(&p, 0.5, 1.0);
        assert!((x - 0.5).abs() < 1e-12);
        assert!((y - 1.0).abs() < 1e-12);
        // 왼쪽 변의 중간은 위(0,0)와 아래(0.2,1)의 평균이다.
        let (x, y) = bilerp(&p, 0.0, 0.5);
        assert!((x - 0.1).abs() < 1e-12, "x={x}");
        assert!((y - 0.5).abs() < 1e-12, "y={y}");
    }

    /// 표본은 평균이 아니라 중위값이어야 한다.
    ///
    /// 패치 안의 먼지나 반사 같은 이상값이 평균은 끌어당기지만 중위값은 거의 흔들지
    /// 않는다. 이상값 하나를 넣어 그 차이를 확인한다.
    #[test]
    fn sampling_uses_median_not_mean() {
        // 5x5 영역이 모두 100이고 한 픽셀만 250인 이미지.
        let (w, h) = (5u32, 5u32);
        let mut pixels = vec![100u8; (w * h * 3) as usize];
        pixels[0] = 250;
        pixels[1] = 250;
        pixels[2] = 250;
        let image = Image {
            width: w,
            height: h,
            pixels,
        };

        // 반경을 이미지보다 크게 잡는다. 범위를 벗어난 좌표는 클램프되므로 모든
        // 픽셀이 표본에 들어오고, 표본 원점의 반올림 방식에 의존하지 않는다.
        let m = sample(&image, 0.5, 0.5, 10);
        assert_eq!(m.rgb, [100, 100, 100], "이상값이 중위값을 흔들면 안 된다");
        // 표본 폭은 이상값의 존재를 알려 준다.
        assert_eq!(m.spread, 150, "표본 폭이 이상값을 드러내야 한다");
    }

    /// 커밋된 차트 스펙이 파싱되고, 판정에 필요한 항목이 모두 살아 있어야 한다.
    ///
    /// **TOML의 함정을 막는 테스트다.** 루트 수준 키(`neutral`)를 `[[panel]]` 뒤에
    /// 두면 그 키가 루트가 아니라 마지막 패널의 것으로 파싱된다. 오류가 아니라
    /// **조용히 무시**되므로 중성 축 판정이 그냥 건너뛰어진다 — 실제로 한 번 겪었고,
    /// 그때 출력만 보면 "패치가 없다"고 나올 뿐 원인을 알 수 없었다.
    #[test]
    fn committed_chart_spec_is_complete() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/charts/canon_5d4_spydercheckr48.toml"
        );
        let text = std::fs::read_to_string(path).expect("차트 스펙을 읽을 수 있어야 한다");
        let spec: ChartSpec = toml::from_str(&text).expect("차트 스펙이 파싱되어야 한다");

        assert_eq!(spec.panel.len(), 2, "접이식 차트는 패널이 둘이다");
        let patches: usize = spec
            .panel
            .iter()
            .map(|p| p.columns.len() * p.rows as usize)
            .sum();
        assert_eq!(patches, 48, "SpyderCHECKR 48은 패치가 48개다");

        assert!(
            !spec.neutral.is_empty(),
            "중성 패치가 비어 있다 — 루트 키가 [[panel]] 뒤에 있지 않은지 확인하라"
        );
        assert_eq!(spec.neutral.len(), 12, "그레이 램프는 12단이다");
        assert!(!spec.ramp.is_empty(), "램프 정의가 비어 있다");

        // 중성·램프 목록의 패치 이름이 실제 격자에 존재해야 한다. 이름을 잘못 적으면
        // 판정이 조용히 일부만 수행된다.
        let mut known = std::collections::BTreeSet::new();
        for p in &spec.panel {
            for c in &p.columns {
                for r in 1..=p.rows {
                    known.insert(format!("{c}{r}"));
                }
            }
        }
        for id in &spec.neutral {
            assert!(known.contains(id), "중성 목록의 {id}이 격자에 없다");
        }
        for ramp in &spec.ramp {
            for id in &ramp.patches {
                assert!(known.contains(id), "램프 {}의 {id}이 격자에 없다", ramp.id);
            }
        }
    }
}
