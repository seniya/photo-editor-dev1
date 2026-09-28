//! # qualitycheck
//!
//! 합성 패턴으로 **데모자이킹 화질을 정답과 대조해** 측정한다.
//!
//! ## 왜 이 도구가 필요한가
//!
//! Phase 1의 완료 조건 E3은 "데모자이킹 품질이 육안 기준 상용 수준"이다. 그런데
//! 육안 판정은 개선을 확인할 수 없다 — 두 결과를 나란히 놓고 "이쪽이 나은 것 같다"는
//! 말은 알고리즘을 고를 근거가 되지 못한다.
//!
//! 실제 사진으로는 측정할 수도 없다. **정답 이미지가 없기 때문이다.** 센서가 CFA로
//! 걸러진 값만 기록하므로 "이 픽셀의 진짜 색"을 알 방법이 없다.
//!
//! 그래서 순서를 뒤집는다. **먼저 정답을 만들고, CFA로 걸러 모자이크한 뒤, 파이프라인이
//! 얼마나 되살리는지 잰다.** 정답을 우리가 만들었으므로 오차를 정확히 계산할 수 있다.
//! 색 측정 하네스가 "중성의 정답은 정의된다"를 이용한 것과 같은 발상이다.
//!
//! ## 데모자이킹만 분리해서 잰다
//!
//! 파이프라인에는 화이트밸런스·색 변환·톤 곡선도 들어 있다. 그것들이 섞이면 무엇이
//! 오차를 만들었는지 알 수 없으므로, **항등 행렬 · 중성 WB · 대비 1.0**으로 고정해
//! 데모자이킹과 감마만 남긴다. 정답도 같은 감마를 거치게 만들어 같은 공간에서 비교한다.
//!
//! ## 사용법
//!
//! ```text
//! qualitycheck [--size <픽셀>] [--out <디렉터리>]
//! ```
//!
//! `--out`을 주면 패턴별로 정답·결과·오차맵 PNG를 남긴다. 수치가 말해 주지 않는
//! 인공물의 **모양**을 눈으로 확인하기 위한 것이다.

mod metrics;
mod mtf;
mod patterns;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use photo_core::raw_frame::{
    ActiveArea, BlackLevel, CfaColor, CfaPattern, ColorCalibration, RawFrame, RawMetadata,
};
use photo_gpu::context::AdapterClass;
use photo_gpu::{DevelopParams, DevelopPipeline, GpuContext, Tile};

use patterns::Truth;

/// 합성 센서의 화이트 레벨.
///
/// 16비트를 꽉 채워 쓰면 정답을 u16으로 옮길 때의 양자화 오차가 최소가 된다. 실제
/// 카메라의 값(보통 4095~65535)과 무관하며, 여기서는 측정 정밀도만 고려한다.
const WHITE_LEVEL: u32 = 65535;

/// 경계로 볼 휘도 기울기의 하한 (0~255).
///
/// 낮추면 잡음까지 경계로 세고, 높이면 완만한 경계를 놓친다. 합성 패턴의 경계는
/// 뚜렷하므로 넉넉하게 잡아도 놓치지 않는다.
const EDGE_THRESHOLD: i32 = 24;

/// 베이어 RGGB 패턴.
fn rggb() -> CfaPattern {
    CfaPattern::Bayer([
        CfaColor::Red,
        CfaColor::Green,
        CfaColor::Green,
        CfaColor::Blue,
    ])
}

/// Fujifilm X-Trans 6x6 패턴.
///
/// 6x6 안에 녹색이 20개, 빨강과 파랑이 각각 8개다. 이 비율이 X-Trans의 정의이며,
/// 코퍼스의 RAF 회귀 테스트가 같은 성질을 검사한다.
fn xtrans() -> CfaPattern {
    use CfaColor::{Blue as B, Green as G, Red as R};
    let cells = [
        G, B, R, G, R, B, //
        R, G, G, B, G, G, //
        B, G, G, R, G, G, //
        G, R, B, G, B, R, //
        B, G, G, R, G, G, //
        R, G, G, B, G, G,
    ];
    debug_assert_eq!(cells.iter().filter(|c| **c == G).count(), 20);
    CfaPattern::XTrans(cells)
}

/// 선형 값에 sRGB 전달 함수를 적용한다.
///
/// 셰이더의 `linear_to_srgb()`와 같은 식이다. 정답을 결과와 **같은 공간으로** 옮겨야
/// 비교가 성립한다.
fn linear_to_srgb8(c: f32) -> u8 {
    let x = c.clamp(0.0, 1.0);
    let encoded = if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

/// 정답을 CFA로 걸러 합성 센서 데이터를 만든다.
///
/// 각 위치에서 그 위치의 필터 색에 해당하는 채널만 남긴다. 센서가 실제로 하는 일이
/// 그것이다.
fn mosaic(truth: &Truth, cfa: &CfaPattern) -> Vec<u16> {
    let mut data = Vec::with_capacity((truth.width * truth.height) as usize);
    for y in 0..truth.height {
        for x in 0..truth.width {
            let rgb = truth.at(x, y);
            let color = match cfa {
                CfaPattern::Bayer(cells) => cells[((y % 2) * 2 + (x % 2)) as usize],
                CfaPattern::XTrans(cells) => cells[((y % 6) * 6 + (x % 6)) as usize],
                // 이 도구는 데모자이킹을 재는 것이므로 CFA가 아닌 패턴은 쓰지 않는다.
                _ => CfaColor::Green,
            };
            let channel = match color {
                CfaColor::Red => rgb[0],
                // 에메랄드는 셰이더가 녹색으로 취급한다. 정답 생성도 같게 맞춘다.
                CfaColor::Green | CfaColor::Emerald => rgb[1],
                CfaColor::Blue => rgb[2],
            };
            data.push((channel.clamp(0.0, 1.0) * WHITE_LEVEL as f32).round() as u16);
        }
    }
    data
}

/// 합성 센서 데이터로 `RawFrame`을 만든다.
///
/// 색 변환은 항등, WB는 중성, 블랙 레벨은 0으로 둔다. 데모자이킹 외의 단계가 오차에
/// 섞이지 않게 하기 위해서다.
fn frame(truth: &Truth, cfa: CfaPattern) -> RawFrame {
    let metadata = RawMetadata {
        make: "Synthetic".to_string(),
        model: truth.name.to_string(),
        // 합성 패턴은 방향 변환이 없다. 데모자이킹만 재는 것이 목적이다.
        orientation: photo_core::orientation::Orientation::NORMAL,
        sensor_width: truth.width,
        sensor_height: truth.height,
        active_area: ActiveArea {
            left: 0,
            top: 0,
            width: truth.width,
            height: truth.height,
        },
        cfa,
        colors: 3,
        black_level: BlackLevel::uniform(0, [0; 4]),
        white_level: WHITE_LEVEL,
        color: ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [1.0, 1.0, 1.0, 1.0],
            reference_multipliers: [1.0, 1.0, 1.0, 1.0],
            rgb_from_camera: [
                1.0, 0.0, 0.0, 0.0, //
                0.0, 1.0, 0.0, 0.0, //
                0.0, 0.0, 1.0, 0.0,
            ],
        },
        thumbnail: None,
    };
    let data = mosaic(truth, &metadata.cfa);
    RawFrame::new(metadata, data, truth.width).expect("합성 프레임")
}

/// 정답을 결과와 같은 공간(sRGB 8비트)으로 옮긴다.
fn truth_srgb(truth: &Truth) -> Vec<u8> {
    truth.linear.iter().copied().map(linear_to_srgb8).collect()
}

/// RGBA를 RGB로 줄인다. 비교와 PNG 저장에 알파가 필요하지 않다.
fn drop_alpha(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len() / 4 * 3);
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&px[..3]);
    }
    out
}

/// 오차를 눈에 보이게 증폭한 이미지.
///
/// 오차는 보통 몇 계조 수준이라 그대로 그리면 검게만 보인다. 배수를 곱해 **어디에
/// 몰려 있는지**를 드러내는 것이 목적이며, 절대값을 읽기 위한 것이 아니다.
fn error_map(truth: &[u8], actual: &[u8], gain: u32) -> Vec<u8> {
    truth
        .iter()
        .zip(actual)
        .map(|(t, a)| (u32::from(t.abs_diff(*a)) * gain).min(255) as u8)
        .collect()
}

fn write_png(path: &Path, width: u32, height: u32, rgb: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("파일 생성 실패: {e}"))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    encoder
        .write_header()
        .map_err(|e| format!("PNG 헤더 실패: {e}"))?
        .write_image_data(rgb)
        .map_err(|e| format!("PNG 데이터 실패: {e}"))
}

struct Args {
    size: u32,
    out: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    // 128은 6x6 X-Trans 주기와 2x2 베이어 주기를 모두 여러 번 반복하기에 충분하고,
    // 결과를 눈으로 보기에도 적당하다.
    let mut size = 128u32;
    let mut out = None;
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--size" => {
                size = it
                    .next()
                    .ok_or("--size 다음에 픽셀 수가 필요합니다")?
                    .parse()
                    .map_err(|_| "픽셀 수를 숫자로 해석할 수 없습니다".to_string())?;
                if size < 24 {
                    return Err("--size는 24 이상이어야 합니다 (X-Trans 주기 반복 필요)".into());
                }
            }
            "--out" => {
                out = Some(PathBuf::from(
                    it.next().ok_or("--out 다음에 디렉터리가 필요합니다")?,
                ));
            }
            other => return Err(format!("알 수 없는 옵션: {other}")),
        }
    }
    Ok(Args { size, out })
}

fn run() -> Result<(), String> {
    let args = parse_args()?;

    let ctx = GpuContext::new().map_err(|e| format!("GPU 초기화 실패: {e}"))?;
    println!("GPU        : {}", ctx.summary());
    if ctx.class() == AdapterClass::Software {
        // 화질은 산술의 결과이므로 소프트웨어 렌더러에서도 유효하다. 무효한 것은
        // 속도뿐이며 이 도구는 속도를 재지 않는다.
        println!("             (소프트웨어 렌더러 — 화질 측정에는 영향이 없습니다)");
    }
    let pipeline = DevelopPipeline::new(&ctx);

    if let Some(dir) = &args.out {
        std::fs::create_dir_all(dir).map_err(|e| format!("출력 디렉터리 생성 실패: {e}"))?;
    }

    println!("패턴 크기  : {0} x {0}", args.size);
    println!("고정 조건  : 항등 색 변환 / 중성 WB / 대비 1.0 — 데모자이킹만 분리한다");

    let params = DevelopParams {
        clip_overlay: false,
        geometry: [0.0, 0.0, 1.0, 1.0, 0.0],
        extension: Default::default(),
        mask_locals: Default::default(),
        spots: Default::default(),
        extra_masks: Default::default(),
        extra_mask_locals: Default::default(),
        output_space: Default::default(),
        basic: Default::default(),
        lens: Default::default(),
        denoise: Default::default(),
        sharpen: Default::default(),
        wb_adjust: [1.0; 4],
        masks: Default::default(),
        color_edit: Default::default(),
        camera_look: None,
        exposure_ev: 0.0,
        contrast: 1.0,
        shadows: 0.0,
        highlights: 0.0,
        scale: 1,

        highlight_headroom: 1.0,
        hsl: [[0.0; 3]; 6],
        black_point: 0.0,
        white_point: 1.0,
    };

    for (cfa_name, cfa) in [("Bayer RGGB", rggb()), ("X-Trans 6x6", xtrans())] {
        println!("\n═══ {cfa_name} ═══");
        println!(
            "  {:<17} | {:>8} | {:>5} | {:>6} | {:>6} | {:>6} | {:>6} | {:>13}",
            "패턴", "PSNR", "최대", "평균", "경계", "경계%", "평탄", "위색 최대/평균"
        );
        println!(
            "  {:-<17}-|-{:->8}-|-{:->5}-|-{:->6}-|-{:->6}-|-{:->6}-|-{:->6}-|-{:->13}",
            "", "", "", "", "", "", "", ""
        );

        for truth in patterns::all(args.size) {
            let f = frame(&truth, cfa);
            let tile = Tile {
                x: 0,
                y: 0,
                width: truth.width,
                height: truth.height,
            };
            let rendered = pipeline
                .render_tile(&ctx, &f, params, tile)
                .map_err(|e| format!("{} 현상 실패: {e}", truth.name))?;

            let expected = truth_srgb(&truth);
            let actual = drop_alpha(&rendered);
            let r = metrics::compare(
                &expected,
                &actual,
                truth.width,
                truth.height,
                truth.neutral,
                EDGE_THRESHOLD,
            );

            let psnr = if r.psnr.is_infinite() {
                "완전일치".to_string()
            } else {
                format!("{:.1}dB", r.psnr)
            };
            let false_color = match (r.false_color_max, r.false_color_mean) {
                (Some(m), Some(a)) => format!("{m:.1} / {a:.2}"),
                _ => "—".to_string(),
            };
            println!(
                "  {:<17} | {:>8} | {:>5} | {:>6.2} | {:>6.2} | {:>5.1}% | {:>6.2} | {:>13}",
                truth.name,
                psnr,
                r.max_error,
                r.mean_error,
                r.edge_error,
                r.edge_fraction * 100.0,
                r.flat_error,
                false_color
            );

            // 해상력은 사선 경계에서만 잴 수 있다. 정답과 결과를 함께 재서 **파이프라인이
            // 얼마나 번지게 하는지**를 본다 — 정답 자체도 픽셀 개구 때문에 완벽하지 않다.
            if truth.edge_line.is_some() {
                let edge_at = |y: u32| truth.edge_x_at(y).unwrap_or(0.0);
                let t = mtf::measure_slanted_edge(&expected, truth.width, truth.height, edge_at);
                let a = mtf::measure_slanted_edge(&actual, truth.width, truth.height, edge_at);
                match (t, a) {
                    (Some(t), Some(a)) => println!(
                        "  {:<17} | 해상력 MTF50 정답 {:.3} → 결과 {:.3} cyc/px \
                         ({:+.1}%) / 경계 폭 {:.2} → {:.2} px",
                        "",
                        t.mtf50,
                        a.mtf50,
                        (a.mtf50 / t.mtf50 - 1.0) * 100.0,
                        t.edge_width,
                        a.edge_width
                    ),
                    _ => println!("  {:<17} | 해상력: 측정 불가 (표본 부족)", ""),
                }
            }

            if let Some(dir) = &args.out {
                let stem = format!(
                    "{}_{}",
                    if matches!(cfa, CfaPattern::Bayer(_)) {
                        "bayer"
                    } else {
                        "xtrans"
                    },
                    truth.name
                );
                write_png(
                    &dir.join(format!("{stem}_truth.png")),
                    truth.width,
                    truth.height,
                    &expected,
                )?;
                write_png(
                    &dir.join(format!("{stem}_actual.png")),
                    truth.width,
                    truth.height,
                    &actual,
                )?;
                write_png(
                    &dir.join(format!("{stem}_error_x8.png")),
                    truth.width,
                    truth.height,
                    &error_map(&expected, &actual, 8),
                )?;
            }
        }
    }

    println!("\n패턴이 겨냥하는 것");
    for truth in patterns::all(args.size) {
        println!("  · {:<17} {}", truth.name, truth.targets);
    }

    println!("\n지표 읽는 법");
    println!("  · PSNR      전체 정확도. 높을수록 정답에 가깝다");
    println!("  · 최대/평균  채널 단위 절대 오차 (0~255)");
    println!("  · 경계/평탄  오차가 경계에 몰렸는지 평탄면에 퍼졌는지. 고칠 곳이 다르다");
    println!("  · 경계%     정답에서 경계로 분류된 픽셀 비율.");
    println!("              100%에 가까우면 '평탄' 열이 0인 것은 좋은 뜻이 아니라");
    println!("              **평탄면이 아예 없다**는 뜻이다 — 나이키스트 격자가 그 경우다");
    println!("  · 해상력    사선 경계의 MTF50 (cycles/pixel). 높을수록 선명하다.");
    println!("              정답과 나란히 내는 이유는 정답 자체도 픽셀 개구 때문에");
    println!("              완벽하지 않기 때문이다 — 파이프라인이 **추가로** 얼마나");
    println!("              번지게 하는지가 알고 싶은 값이다.");
    println!("              서브픽셀 단면을 쓰므로 0.5 cyc/px를 넘는 값이 나올 수 있다.");
    println!("  · 위색      정답이 무채색인 패턴에서 결과에 나타난 채도 C*ab의 최대/평균.");
    println!("              정답에 색이 없으므로 이 값은 전부 인공물이다.");
    println!("              최대는 최악의 한 점, 평균은 얼마나 넓게 퍼졌는지를 말한다");
    if args.out.is_none() {
        println!("\n  `--out <디렉터리>`를 주면 정답·결과·오차맵 PNG를 남긴다.");
    }

    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("오류: {msg}\n");
            eprintln!("사용법: qualitycheck [--size <픽셀>] [--out <디렉터리>]");
            ExitCode::FAILURE
        }
    }
}
