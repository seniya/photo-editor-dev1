//! 하이라이트 복원 측정 — 포화 영역에서 디테일이 얼마나 살아남는가.
//!
//! ## 이 도구가 답하는 질문
//!
//! 하이라이트가 포화되면 두 가지가 망가진다. **색**이 틀어지고 **디테일**이 사라진다.
//! 색은 색역 압축으로 해결했다(ADR-0007 §5.7 — 마젠타 화소 65.5% → 0.06%). 남은 것은
//! 디테일이며, 그것을 재는 수단이 없어 착수하지 못하고 있었다.
//!
//! 이 도구가 그 수단이다.
//!
//! ## 방법
//!
//! 1. 화이트 레벨을 **넘는** 복사량을 가진 장면을 만든다
//! 2. 센서가 채널마다 다른 시점에 자르는 과정을 흉내 낸다 — 화이트밸런스 승수가
//!    다르므로 중성 하이라이트에서도 녹색이 먼저, 적색이 나중에 잘린다
//! 3. 파이프라인으로 현상한다
//! 4. **포화 채널 수로 구역을 나누어** 각 구역에서 밝기 순서가 살아 있는지 잰다
//!
//! ## 왜 순위 상관인가
//!
//! 절대값을 비교할 수 없다. 화이트 레벨을 넘는 밝기를 0~1로 어떻게 눌러 담을지는
//! 취향의 문제이고, 그 차이가 오차로 잡히면 측정이 무의미해진다.
//!
//! **순위 상관은 단조 변환에 불변이다.** 어떤 톤 곡선을 써도 순서가 유지되면 1이
//! 나온다. 그래서 룩과 무관하게 **정보가 남아 있는가**만 잰다. 자세한 근거는
//! [`spearman`] 모듈에 있다.
//!
//! ## 구역이 알려 주는 것
//!
//! | 포화 채널 수 | 뜻 |
//! |---|---|
//! | 0 | 복원이 필요 없다. 여기서 상관이 1이 아니면 기본 산술이 틀렸다 |
//! | 1~2 | **실제 과제.** 남은 채널에 밝기 정보가 있으므로 복원할 수 있다 |
//! | 3 | 정보가 하나도 없다. 어떤 알고리즘도 복원할 수 없다 |
//!
//! 3개 구역을 따로 보고하는 이유는 **그것을 개선 목표로 잡지 않게** 하기 위해서다.
//! 전체 평균만 내면 불가능한 영역이 점수를 끌어내리고, 그것을 고치려 들게 된다.

mod scenes;
mod spearman;

use std::process::ExitCode;

use photo_core::color::srgb_to_linear;
use photo_core::raw_frame::{
    ActiveArea, BlackLevel, CfaPattern, ColorCalibration, RawFrame, RawMetadata,
};
use photo_gpu::context::AdapterClass;
use photo_gpu::{DevelopParams, DevelopPipeline, GpuContext, Tile};

use scenes::{Scene, WHITE_LEVEL};

/// 결과의 선형 휘도.
///
/// 8비트 sRGB를 선형으로 되돌린 뒤 휘도를 계산한다. 순위 상관은 단조 변환에
/// 불변이지만 **휘도는 채널의 합**이므로 비선형을 그대로 두면 가중이 틀어진다.
fn output_luminance(rgba: &[u8], pixels: usize) -> Vec<f64> {
    (0..pixels)
        .map(|i| {
            let r = srgb_to_linear(rgba[i * 4]);
            let g = srgb_to_linear(rgba[i * 4 + 1]);
            let b = srgb_to_linear(rgba[i * 4 + 2]);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        })
        .collect()
}

/// 장면을 파이프라인에 넣을 프레임으로 바꾼다.
fn frame(scene: &Scene) -> RawFrame {
    let metadata = RawMetadata {
        make: "highlightcheck".to_string(),
        model: scene.name.to_string(),
        sensor_width: scene.width,
        sensor_height: scene.height,
        active_area: ActiveArea {
            left: 0,
            top: 0,
            width: scene.width,
            height: scene.height,
        },
        // 채널이 분리된 입력이다. 데모자이킹을 끼우면 그 오차가 섞인다.
        cfa: CfaPattern::NoCfa,
        colors: 3,
        black_level: BlackLevel::uniform(0, [0; 4]),
        white_level: WHITE_LEVEL,
        color: ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [scene.wb[0], scene.wb[1], scene.wb[2], 0.0],
            reference_multipliers: [scene.wb[0], scene.wb[1], scene.wb[2], 0.0],
            // 항등 행렬. 색 변환을 끼우면 하이라이트 처리만 따로 볼 수 없다.
            rgb_from_camera: [
                1.0, 0.0, 0.0, 0.0, //
                0.0, 1.0, 0.0, 0.0, //
                0.0, 0.0, 1.0, 0.0,
            ],
        },
        orientation: Default::default(),
        thumbnail: None,
    };
    RawFrame::new_interleaved(metadata, scene.sensor(), scene.width * 3, 3)
        .expect("합성 장면은 항상 유효하다")
}

/// 한 구역의 측정 결과.
struct ZoneReport {
    clipped: u8,
    pixels: usize,
    /// 밝기 순서가 살아 있는 정도. `None`이면 결과가 완전히 평탄하다.
    correlation: Option<f64>,
}

fn measure(scene: &Scene, output: &[u8]) -> Vec<ZoneReport> {
    let pixels = (scene.width * scene.height) as usize;
    let truth = scene.luminance();
    let actual = output_luminance(output, pixels);
    let counts = scene.clipped_counts();

    (0..=3u8)
        .map(|clipped| {
            let mut t = Vec::new();
            let mut a = Vec::new();
            for i in 0..pixels {
                if counts[i] == clipped {
                    t.push(truth[i]);
                    a.push(actual[i]);
                }
            }
            ZoneReport {
                clipped,
                pixels: t.len(),
                correlation: spearman::rank_correlation(&t, &a),
            }
        })
        .collect()
}

fn run() -> Result<(), String> {
    // 대비를 바꿀 수 있게 한다. 톤 곡선의 숄더가 하이라이트 여유를 만드는지
    // 확인하려면 대비 1.0(항등)과 그 이상을 나란히 봐야 한다.
    let mut contrast = 1.0f32;
    let mut highlights = 0.0f32;
    let mut exposure_ev = 0.0f32;
    let mut headroom = 1.0f32;
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--contrast" => {
                contrast = it
                    .next()
                    .ok_or("--contrast 다음에 값이 필요합니다")?
                    .parse()
                    .map_err(|_| "대비를 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--highlights" => {
                highlights = it
                    .next()
                    .ok_or("--highlights 다음에 값이 필요합니다")?
                    .parse()
                    .map_err(|_| "하이라이트를 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--exposure" => {
                exposure_ev = it
                    .next()
                    .ok_or("--exposure 다음에 값이 필요합니다")?
                    .parse()
                    .map_err(|_| "노출을 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--headroom" => {
                headroom = it
                    .next()
                    .ok_or("--headroom 다음에 값이 필요합니다")?
                    .parse()
                    .map_err(|_| "여유를 숫자로 해석할 수 없습니다".to_string())?;
            }
            other => return Err(format!("알 수 없는 옵션: {other}")),
        }
    }

    let ctx = GpuContext::new().map_err(|e| format!("GPU 초기화 실패: {e}"))?;
    println!("GPU        : {}", ctx.summary());
    if ctx.class() == AdapterClass::Software {
        println!("             참고: 소프트웨어 렌더러입니다. 결과는 정확합니다.");
    }
    let pipeline = DevelopPipeline::new(&ctx);
    println!(
        "고정 조건  : 항등 색 변환 / 채널 분리 / 노출 {exposure_ev:+.2}EV / 대비 {contrast:.2} / 하이라이트 {highlights:+.2} / 여유 {headroom:.2}"
    );

    for scene in scenes::all() {
        let f = frame(&scene);
        let out = pipeline
            .render_tile(
                &ctx,
                &f,
                DevelopParams {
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
                    exposure_ev,
                    contrast,
                    shadows: 0.0,
                    highlights,
                    highlight_headroom: headroom,
                    scale: 1,
                    hsl: [[0.0; 3]; 6],
                    black_point: 0.0,
                    white_point: 1.0,
                },
                Tile {
                    x: 0,
                    y: 0,
                    width: scene.width,
                    height: scene.height,
                },
            )
            .map_err(|e| format!("{} 현상 실패: {e}", scene.name))?;

        println!("\n═══ {} ═══", scene.name);
        println!("  겨냥      : {}", scene.targets);
        println!("  포화 채널 |    화소 |   순위 상관 | 판정");
        println!("  ---------|---------|------------|------------------------------");
        for z in measure(&scene, &out) {
            let (value, verdict) = match z.correlation {
                None => ("     평탄".to_string(), "정보가 남지 않았다".to_string()),
                Some(r) => {
                    let v = format!("{r:+9.3}");
                    let verdict = if z.clipped == 0 {
                        if r > 0.99 {
                            "기준선 정상".to_string()
                        } else {
                            format!("⚠ 포화가 없는데 {r:.3}이다 — 기본 산술 확인 필요")
                        }
                    } else if z.clipped == 3 {
                        "복원 불가 — 목표가 아니다".to_string()
                    } else if r > 0.9 {
                        "잘 살아 있다".to_string()
                    } else if r > 0.5 {
                        "부분적으로 살아 있다".to_string()
                    } else {
                        "**개선 대상**".to_string()
                    };
                    (v, verdict)
                }
            };
            println!(
                "  {:>8} | {:>7} | {} | {}",
                z.clipped, z.pixels, value, verdict
            );
        }
    }

    println!("\n읽는 법");
    println!("  · 순위 상관은 톤 곡선에 불변하다. 어떤 룩을 쓰든 밝기 순서가 유지되면 1이다");
    println!("  · 포화 0개 구역은 **기준선**이다. 1이 아니면 하이라이트가 아닌 곳이 틀렸다");
    println!("  · 포화 1~2개가 실제 과제다 — 남은 채널에 밝기 정보가 있다");
    println!("  · 포화 3개는 정보가 없다. 개선 목표로 잡으면 안 된다");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("오류: {e}");
            ExitCode::FAILURE
        }
    }
}
