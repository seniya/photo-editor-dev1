//! # develop
//!
//! RAW 파일을 GPU 파이프라인으로 현상해 PNG로 저장한다.
//!
//! Phase 0의 D1("RAW 1장을 열어 GPU로 현상해 화면에 띄운다")을 **화면 없이** 달성하는
//! 도구다. 개발 환경에 디스플레이가 없고 GPU 드라이버도 쓸 수 없어, 오프스크린으로
//! 렌더링한 뒤 파일로 남겨 눈으로 확인한다(ADR-0005).
//!
//! ## 사용법
//!
//! ```text
//! develop <RAW 파일> [-o 출력.png] [--exposure <EV>] [--contrast <기울기>]
//!         [--shadows <-1~1>] [--highlights <-1~1>] [--headroom <1~4>]
//!         [--max-width <픽셀>] [--bench <n>] [--save-xmp] [--load-xmp <파일>]
//!         [--fast-preview] [--preview]
//! ```

#![cfg_attr(not(feature = "libraw"), allow(unused))]

use std::process::ExitCode;

#[cfg(feature = "libraw")]
use std::path::{Path, PathBuf};
#[cfg(feature = "libraw")]
use std::time::Instant;

#[cfg(feature = "libraw")]
use photo_core::raw_frame::RawFrame;
#[cfg(feature = "libraw")]
use photo_gpu::context::AdapterClass;
#[cfg(feature = "libraw")]
use photo_gpu::{
    DevelopParams, DevelopPipeline, DevelopTargets, GpuContext, SensorUpload, TilePlan, tiling,
};
#[cfg(feature = "libraw")]
use photo_raw::{LibRawFile, RawDecoder};

/// LibRaw 백엔드 없이 빌드된 경우의 진입점.
///
/// 이 도구는 RAW를 읽어야 의미가 있지만, 피처를 강제하면 워크스페이스 전체 빌드가
/// LibRaw 설치를 요구하게 된다(ADR-0004 D5).
#[cfg(not(feature = "libraw"))]
fn main() -> ExitCode {
    eprintln!("이 빌드에는 LibRaw 백엔드가 포함되어 있지 않습니다.");
    eprintln!();
    eprintln!("다음 순서로 다시 빌드하세요:");
    eprintln!("  1) ./scripts/build-libraw.sh");
    eprintln!("  2) cargo run -p develop --features libraw --release -- <RAW 파일>");
    ExitCode::FAILURE
}

/// 프리뷰 계층으로 볼 출력 폭의 상한 (픽셀).
///
/// 성능 게이트(p95 < 16ms)는 "슬라이더 조작 → 프리뷰 갱신"을 대상으로 한다
/// (roadmap_01 §2). 4K 디스플레이의 가로 해상도를 상한으로 두어, 화면에 보여 줄 수
/// 있는 크기까지를 프리뷰로 보고 그보다 큰 출력은 내보내기 경로로 구분한다.
#[cfg(feature = "libraw")]
const PREVIEW_MAX_WIDTH: u32 = 3840;

/// 명령줄 인자.
#[cfg(feature = "libraw")]
struct Args {
    input: PathBuf,
    output: PathBuf,
    exposure_ev: f32,
    /// 톤 곡선의 로그 공간 기울기. 1.0이면 곡선이 항등이다.
    contrast: f32,
    /// 섀도 보정 (−1 ~ +1).
    shadows: f32,
    /// 하이라이트 보정 (−1 ~ +1).
    highlights: f32,
    /// 화이트 레벨을 넘는 밝기를 담을 여유. 1.0이면 여유 없음.
    highlight_headroom: f32,
    /// 모든 색상 밴드의 채도를 한꺼번에 조절한다 (−1 ~ 1).
    ///
    /// 밴드별 조절은 UI의 일이고, 여기서는 **색상 밴드 경로의 비용을 재기 위한**
    /// 최소 수단이다. 0이 아니면 셰이더가 그 단계를 실행한다.
    hsl_saturation: f32,
    /// 입력의 어느 밝기를 검정으로 볼지 (선형). 0이 중립.
    black_point: f32,
    /// 입력의 어느 밝기를 흰색으로 볼지 (선형). 1이 중립.
    white_point: f32,
    /// 출력 폭 상한. 초과하면 GPU에서 정수 배수로 축소해 처리한다.
    max_width: Option<u32>,
    /// 화면 표시용 배율 정책으로 이 폭의 창을 채운다.
    ///
    /// `--max-width`와 계약이 다르다. 그쪽은 "이 폭을 넘기지 않는다"이고 이쪽은
    /// "이 폭의 화면에 올릴 최선을 예산 안에 그린다"다. 홀수 배율을 피하고 목표를
    /// 넘겨 그릴 수도 있다 — 근거는 [`photo_gpu::tiling::scale_for_display`].
    display_target: Option<u32>,
    /// 지정하면 현상을 이 횟수만큼 반복해 지연 분포를 측정한다.
    bench_iterations: Option<u32>,
    /// 현상 후 편집 명세를 XMP 사이드카로 저장한다.
    save_xmp: bool,
    /// 센서를 디코딩하지 않고 임베디드 프리뷰만 꺼내 저장한다.
    ///
    /// 열기 체감 속도를 재고 확인하기 위한 경로다. 결과는 **카메라의 렌더링**이며
    /// 우리 색 파이프라인을 거치지 않는다.
    fast_preview: bool,
    /// 프리뷰를 만든다. 임베디드가 쓸 만하면 그것을, 아니면 센서에서 직접 만든다.
    ///
    /// 실제 앱이 파일을 열 때 하는 판단과 같다 — 빠른 쪽을 먼저 시도하고 안 되면
    /// 정확한 쪽으로 되돌아간다.
    preview: bool,
    /// 지정한 XMP 사이드카에서 편집 명세를 읽어 쓴다.
    ///
    /// 읽은 값이 `--exposure`·`--contrast`를 **대체한다.** 파일에 담긴 것이 사용자가
    /// 이전에 저장한 편집이므로, 명령줄 기본값보다 우선하는 편이 자연스럽다.
    load_xmp: Option<PathBuf>,
}

/// 인자를 해석한다. 형식이 맞지 않으면 사용법을 반환한다.
#[cfg(feature = "libraw")]
fn parse_args() -> Result<Args, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut exposure_ev = 0.0f32;
    let mut contrast = 1.0f32;
    let mut shadows = 0.0f32;
    let mut highlights = 0.0f32;
    let mut highlight_headroom = 1.0f32;
    let mut hsl_saturation = 0.0f32;
    let mut black_point = 0.0f32;
    let mut white_point = 1.0f32;
    let mut max_width = None;
    let mut display_target = None;
    let mut bench_iterations = None;
    let mut fast_preview = false;
    let mut preview = false;
    let mut save_xmp = false;
    let mut load_xmp = None;

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" | "--output" => {
                output = Some(PathBuf::from(
                    it.next().ok_or("-o 다음에 파일 경로가 필요합니다")?,
                ));
            }
            "--exposure" => {
                exposure_ev = it
                    .next()
                    .ok_or("--exposure 다음에 EV 값이 필요합니다")?
                    .parse()
                    .map_err(|_| "EV 값을 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--contrast" => {
                contrast = it
                    .next()
                    .ok_or("--contrast 다음에 기울기 값이 필요합니다")?
                    .parse()
                    .map_err(|_| "기울기를 숫자로 해석할 수 없습니다".to_string())?;
                if contrast <= 0.0 {
                    return Err("--contrast는 0보다 커야 합니다".to_string());
                }
            }
            "--shadows" => {
                shadows = it
                    .next()
                    .ok_or("--shadows 다음에 값이 필요합니다 (−1 ~ +1)")?
                    .parse()
                    .map_err(|_| "섀도 값을 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--highlights" => {
                highlights = it
                    .next()
                    .ok_or("--highlights 다음에 값이 필요합니다 (−1 ~ +1)")?
                    .parse()
                    .map_err(|_| "하이라이트 값을 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--headroom" => {
                highlight_headroom = it
                    .next()
                    .ok_or("--headroom 다음에 값이 필요합니다 (1 ~ 4)")?
                    .parse()
                    .map_err(|_| "여유 값을 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--hsl-saturation" => {
                hsl_saturation = it
                    .next()
                    .ok_or("--hsl-saturation 다음에 값이 필요합니다 (−1 ~ 1)")?
                    .parse()
                    .map_err(|_| "채도 값을 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--black-point" => {
                black_point = it
                    .next()
                    .ok_or("--black-point 다음에 값이 필요합니다 (0 ~ 0.5)")?
                    .parse()
                    .map_err(|_| "블랙 포인트를 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--white-point" => {
                white_point = it
                    .next()
                    .ok_or("--white-point 다음에 값이 필요합니다 (0.1 ~ 2)")?
                    .parse()
                    .map_err(|_| "화이트 포인트를 숫자로 해석할 수 없습니다".to_string())?;
            }
            "--max-width" => {
                max_width = Some(
                    it.next()
                        .ok_or("--max-width 다음에 픽셀 수가 필요합니다")?
                        .parse()
                        .map_err(|_| "픽셀 수를 숫자로 해석할 수 없습니다".to_string())?,
                );
            }
            "--display-target" => {
                display_target = Some(
                    it.next()
                        .ok_or("--display-target 다음에 픽셀 수가 필요합니다")?
                        .parse()
                        .map_err(|_| "픽셀 수를 숫자로 해석할 수 없습니다".to_string())?,
                );
            }
            "--fast-preview" => fast_preview = true,
            "--preview" => preview = true,
            "--save-xmp" => save_xmp = true,
            "--load-xmp" => {
                load_xmp = Some(PathBuf::from(
                    it.next()
                        .ok_or("--load-xmp 다음에 파일 경로가 필요합니다")?,
                ));
            }
            "--bench" => {
                bench_iterations = Some(
                    it.next()
                        .ok_or("--bench 다음에 반복 횟수가 필요합니다")?
                        .parse()
                        .map_err(|_| "반복 횟수를 숫자로 해석할 수 없습니다".to_string())?,
                );
            }
            other if other.starts_with('-') => {
                return Err(format!("알 수 없는 옵션: {other}"));
            }
            other => {
                if input.is_some() {
                    return Err("입력 파일은 하나만 지정할 수 있습니다".to_string());
                }
                input = Some(PathBuf::from(other));
            }
        }
    }

    let input = input.ok_or("입력 RAW 파일이 필요합니다")?;
    // 출력 경로를 주지 않으면 입력 이름에 .png를 붙인다.
    let output = output.unwrap_or_else(|| input.with_extension("png"));

    Ok(Args {
        input,
        output,
        exposure_ev,
        contrast,
        shadows,
        highlights,
        highlight_headroom,
        hsl_saturation,
        black_point,
        white_point,
        max_width,
        display_target,
        bench_iterations,
        fast_preview,
        preview,
        save_xmp,
        load_xmp,
    })
}

/// 현상 결과를 PNG로 저장한다.
#[cfg(feature = "libraw")]
fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("파일 생성 실패: {e}"))?;
    let writer = std::io::BufWriter::new(file);

    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    // 출력은 이미 sRGB 전달 함수를 적용한 상태다. 뷰어가 색을 다시 변환하지 않도록
    // 색공간을 명시한다.
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);

    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("PNG 헤더 쓰기 실패: {e}"))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| format!("PNG 데이터 쓰기 실패: {e}"))?;
    Ok(())
}

/// 프레임의 유효 영역을 현상해 RGBA8 버퍼로 반환한다.
///
/// 타일로 나눠 처리한 뒤 하나의 버퍼로 조립한다. 타일 크기는 디바이스 한계의 절반을
/// 쓴다 — 한계를 꽉 채우면 드라이버가 여유 메모리를 확보하지 못해 실패하는 경우가
/// 있어, 보수적으로 잡는 편이 안전하다.
///
/// `scale`이 1보다 크면 GPU에서 바로 축소해 처리한다. CPU에서 나중에 줄이는 것보다
/// 처리량이 배율의 제곱만큼 줄어들어, 이것이 다중 해상도 파이프라인의 실제 이득이다.
#[cfg(feature = "libraw")]
fn prepare(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    params: DevelopParams,
    verbose: bool,
) -> Result<(TilePlan, Vec<SensorUpload>, DevelopTargets), String> {
    let plan = TilePlan::build(ctx, frame, params).map_err(|e| format!("타일 계획 실패: {e}"))?;
    if verbose {
        println!(
            "  출력 크기  : {} x {} (배율 1/{})",
            plan.out_width(),
            plan.out_height(),
            plan.scale()
        );
        println!(
            "  타일       : {}개 (출력 최대 {}px)",
            plan.tiles().len(),
            plan.max_tile()
        );
    }

    let upload_start = Instant::now();
    let mut uploads = Vec::with_capacity(plan.tiles().len());
    for (i, tile) in plan.render_tiles().into_iter().enumerate() {
        uploads.push(
            pipeline
                .upload(ctx, frame, tile, plan.scale())
                .map_err(|e| format!("타일 {i} 업로드 실패: {e}"))?,
        );
    }
    let upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;
    if verbose {
        let total: u64 = uploads.iter().map(|u| u.byte_size()).sum();
        // 시간을 함께 낸다. 업로드 최적화(roadmap_02 D1)의 이득을 판단하려면 크기가
        // 아니라 **시간**을 알아야 한다.
        println!(
            "  센서 업로드: {:.1} MB / {:.1}ms",
            total as f64 / 1_048_576.0,
            upload_ms
        );
    }

    let targets = pipeline
        .create_targets(ctx, &frame.metadata, &plan.render_tiles(), &uploads)
        .map_err(|e| format!("렌더 대상 생성 실패: {e}"))?;
    if verbose {
        println!(
            "  출력 버퍼  : {:.1} MB (상주)",
            targets.output_byte_size() as f64 / 1_048_576.0
        );
    }

    Ok((plan, uploads, targets))
}

/// 한 프레임을 렌더링한다. 결과는 GPU에 남고 CPU로 읽어오지 않는다.
///
/// 슬라이더 조작 한 번이 이 호출 하나에 대응한다. 리드백을 넣지 않는 이유는
/// 실제 에디터가 결과를 화면 서피스에 그리기 때문이다 — CPU가 픽셀을 보는 일이
/// 없으므로, 측정 루프에 리드백을 넣으면 존재하지 않는 비용을 재게 된다.
#[cfg(feature = "libraw")]
fn render_frame(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    params: DevelopParams,
    targets: &DevelopTargets,
) -> Result<(), String> {
    pipeline
        .render_frame(ctx, &frame.metadata, params, targets)
        .map_err(|e| format!("현상 실패: {e}"))
}

/// 마지막으로 렌더링한 결과를 CPU로 읽어 하나의 이미지로 조립한다.
///
/// PNG 저장에만 쓴다. 측정 루프에는 넣지 않는다.
#[cfg(feature = "libraw")]
fn read_assembled(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    plan: &TilePlan,
    targets: &DevelopTargets,
) -> Result<Vec<u8>, String> {
    let tiles = pipeline
        .read_frame(ctx, targets)
        .map_err(|e| format!("결과 읽기 실패: {e}"))?;

    let (w, h) = (plan.out_width(), plan.out_height());
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    for (tile, pixels) in plan.tiles().iter().zip(&tiles) {
        tiling::blit(
            &mut out,
            w,
            h,
            tile.x,
            tile.y,
            tile.width,
            tile.height,
            pixels,
        );
    }
    Ok(out)
}

/// 지연 분포를 요약한다.
///
/// 평균이 아니라 백분위를 보는 이유는, 슬라이더 조작에서 사용자가 체감하는 것이
/// 평균이 아니라 **가장 느린 프레임**이기 때문이다. 평균 10ms라도 열 번에 한 번
/// 50ms가 걸리면 끊긴다고 느낀다(roadmap_01 W5).
#[cfg(feature = "libraw")]
struct Latency {
    p50: f64,
    p95: f64,
    p99: f64,
    min: f64,
    max: f64,
}

#[cfg(feature = "libraw")]
impl Latency {
    /// 밀리초 표본에서 백분위를 계산한다.
    fn from_samples(mut samples: Vec<f64>) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }
        samples.sort_by(|a, b| a.partial_cmp(b).expect("측정값에 NaN이 없다"));

        // 최근접 순위 방식. 표본이 적을 때 보간보다 해석이 단순하다.
        let at = |q: f64| -> f64 {
            let idx = ((samples.len() as f64) * q).ceil() as usize;
            samples[idx.saturating_sub(1).min(samples.len() - 1)]
        };

        Some(Self {
            p50: at(0.50),
            p95: at(0.95),
            p99: at(0.99),
            min: samples[0],
            max: samples[samples.len() - 1],
        })
    }
}

/// 슬라이더 조작을 흉내 내어 지연 분포를 측정한다.
///
/// 매 반복마다 노출값을 조금씩 바꾼다. 같은 값을 반복하면 구현이 결과를 캐시하는
/// 경우 측정이 무의미해지기 때문이다. 실제 사용자도 슬라이더를 끌면서 매번 다른
/// 값을 보낸다.
///
/// ## 측정 루프에 넣지 않는 것과 그 이유
///
/// - **센서 업로드** — 슬라이더를 끄는 동안 센서는 바뀌지 않는다. 반복 안에 넣으면
///   실제 편집 동작과 다른 것을 재게 된다.
/// - **상주 자원 생성** — 출력 텍스처와 유니폼은 한 번 만들어 재사용한다. 매 프레임
///   다시 만드는 것은 구현의 낭비일 뿐 사용자가 겪는 비용이 아니다.
/// - **결과 리드백** — 실제 에디터는 결과를 화면 서피스에 그린다. CPU로 픽셀을
///   가져오는 일이 없으므로, 측정에 넣으면 존재하지 않는 비용을 재게 된다.
///
/// 반대로 **GPU 완료 대기는 반드시 포함한다**. 기다리지 않으면 제출에 걸린 CPU
/// 시간만 재게 되어 실제보다 훨씬 빠른 숫자가 나온다.
#[cfg(feature = "libraw")]
fn run_benchmark(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
    frame: &RawFrame,
    base: DevelopParams,
    targets: &DevelopTargets,
    iterations: u32,
) -> Result<Latency, String> {
    // 첫 실행은 셰이더 캐시와 메모리 할당 때문에 느리다. 워밍업으로 제외한다.
    render_frame(ctx, pipeline, frame, base, targets)?;

    let mut samples = Vec::with_capacity(iterations as usize);
    for i in 0..iterations {
        // 매 반복마다 값을 조금씩 바꾼다. 같은 값을 반복하면 구현이 결과를 캐시할 때
        // 측정이 무의미해진다. 실제 사용자도 슬라이더를 끌며 매번 다른 값을 보낸다.
        let params = DevelopParams {
            exposure_ev: base.exposure_ev + (i as f32) * 0.01,
            ..base
        };
        let start = Instant::now();
        render_frame(ctx, pipeline, frame, params, targets)?;
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }

    Latency::from_samples(samples).ok_or_else(|| "표본이 없습니다".to_string())
}

/// 임베디드 프리뷰만 꺼내 저장한다. 센서를 디코딩하지 않는다.
///
/// ## 무엇을 위한 경로인가
///
/// 열기 경로의 병목은 **CPU 센서 디코딩**이다 — 실측에서 45~51MP 파일이 670~903ms를
/// 쓴다. 그런데 대부분의 RAW는 카메라가 만든 JPEG 프리뷰를 이미 품고 있으므로, 그것을
/// 먼저 보여주면 센서를 기다리지 않아도 화면이 채워진다.
///
/// ## 결과는 우리 현상이 아니다
///
/// 임베디드 프리뷰는 **카메라 제조사의 렌더링**이다. 우리 색 파이프라인을 거치지
/// 않았고 카메라의 색 취향과 톤 곡선이 들어 있다. 편집도 적용할 수 없다 — 편집은 센서
/// 데이터에 걸리기 때문이다. 이 경로는 "파일이 무엇인지"를 즉시 보여줄 뿐이다.
/// 임베디드 프리뷰 시도의 결과.
#[cfg(feature = "libraw")]
enum EmbeddedOutcome {
    /// 프리뷰를 만들어 저장했다 (또는 저장 중 실패했다).
    Done(ExitCode),
    /// 쓸 수 없다. 호출 측이 센서 경로로 되돌아갈지 결정한다.
    Inadequate(String),
}

#[cfg(feature = "libraw")]
fn try_embedded_preview(args: &Args) -> EmbeddedOutcome {
    let total_start = Instant::now();

    let open_start = Instant::now();
    let mut file = match LibRawFile::open(&args.input) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{}: 열기 실패 — {e}", args.input.display());
            return EmbeddedOutcome::Done(ExitCode::FAILURE);
        }
    };
    let metadata = match file.metadata() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("메타데이터 실패: {e}");
            return EmbeddedOutcome::Done(ExitCode::FAILURE);
        }
    };
    let open_ms = open_start.elapsed().as_secs_f64() * 1000.0;

    println!("입력       : {} {}", metadata.make, metadata.model);
    println!(
        "센서       : {} x {} ({:.1} MP)",
        metadata.sensor_width,
        metadata.sensor_height,
        (f64::from(metadata.sensor_width) * f64::from(metadata.sensor_height)) / 1e6
    );
    println!("열기+메타  : {open_ms:.1}ms");

    let target = args.max_width.unwrap_or(PREVIEW_MAX_WIDTH.min(1600));
    let extract_start = Instant::now();
    let (bytes, info) = match file.preview_for_width(target) {
        Ok(v) => v,
        Err(e) => return EmbeddedOutcome::Inadequate(format!("추출 실패 — {e}")),
    };
    let extract_ms = extract_start.elapsed().as_secs_f64() * 1000.0;

    // "그릴 수 있는가"와 "쓸 만큼 큰가"는 다르다. 160x120 썸네일은 그릴 수 있지만
    // 1600px로 늘리면 뭉개진다.
    if !info.format.is_directly_displayable() {
        return EmbeddedOutcome::Inadequate(format!("그릴 수 없는 형식 {:?}", info.format));
    }
    if !info.is_adequate_for_width(target) {
        return EmbeddedOutcome::Inadequate(format!(
            "너무 작다 ({} x {}, 목표 {target})",
            info.width, info.height
        ));
    }

    println!("프리뷰 원본: **임베디드** — 카메라가 넣어 둔 JPEG");
    println!(
        "프리뷰 선택: {} x {} / {:.1} KB / 형식={:?} (목표 폭 {target})",
        info.width,
        info.height,
        info.byte_len as f64 / 1024.0,
        info.format
    );
    println!("추출       : {extract_ms:.1}ms");

    let decode_start = Instant::now();
    let image = match photo_raw::preview::decode_jpeg_scaled(&bytes, target) {
        Ok(v) => v,
        // 형식이 맞다고 보고했는데 디코딩이 실패하면 그 보고를 신뢰할 수 없다는 뜻이다.
        // 센서 경로가 있으므로 실패로 끝내지 않는다.
        Err(e) => return EmbeddedOutcome::Inadequate(format!("디코딩 실패 — {e}")),
    };
    let decode_ms = decode_start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "디코딩     : {decode_ms:.1}ms → {} x {}",
        image.width, image.height
    );

    // RGB를 RGBA로 넓힌다. 방향 변환과 PNG 저장이 모두 RGBA를 다룬다.
    let mut rgba = Vec::with_capacity(image.pixel_count() * 4);
    for px in image.rgb.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }

    // 프리뷰에 방향이 이미 적용되어 있는지는 **종횡비로 판별한다.**
    //
    // 임베디드 프리뷰는 카메라에 따라 회전된 상태로 저장되기도 하고 센서 방향 그대로
    // 저장되기도 한다. 무조건 적용하면 이미 회전된 프리뷰가 이중으로 돌아간다.
    //
    // 실측 근거: Apple linear DNG의 가장 큰 프리뷰가 4032x3024로 **센서와 같은 가로
    // 방향**이었다(방향 코드는 90도 시계). 즉 적용해야 하는 경우가 실제로 존재한다.
    //
    // 정사각형에 가까운 센서에서는 두 종횡비가 구별되지 않는다. 그 경우 센서 방향으로
    // 저장되었다고 보고 적용한다 — 회전이 필요한 쪽이 더 흔하다.
    let orientation = metadata.orientation;
    let sensor_landscape = metadata.sensor_width >= metadata.sensor_height;
    let preview_landscape = image.width >= image.height;
    let already_oriented = orientation.swap_xy && sensor_landscape != preview_landscape;

    let (pixels, out_w, out_h) = if already_oriented {
        println!("방향       : 프리뷰에 이미 적용된 것으로 판단 (종횡비 불일치)");
        (rgba, image.width, image.height)
    } else {
        let (p, w, h) = orientation.apply_rgba8(rgba, image.width, image.height);
        if !orientation.is_identity() {
            println!("방향       : 적용 → {w} x {h}");
        }
        (p, w, h)
    };

    if let Err(msg) = write_png(&args.output, out_w, out_h, &pixels) {
        eprintln!("저장 실패: {msg}");
        return EmbeddedOutcome::Done(ExitCode::FAILURE);
    }

    let total_ms = total_start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "\n저장       : {} ({} x {})",
        args.output.display(),
        out_w,
        out_h
    );
    println!("합계       : {total_ms:.1}ms");
    println!();
    println!("⚠ 이 이미지는 **카메라의 렌더링**입니다. 우리 색 파이프라인을 거치지");
    println!("  않았으므로 현상 결과와 색이 다르며, 편집을 적용할 수 없습니다.");

    EmbeddedOutcome::Done(ExitCode::SUCCESS)
}

#[cfg(feature = "libraw")]
fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("오류: {msg}\n");
            eprintln!(
                "사용법: develop <RAW 파일> [-o 출력.png] [--exposure <EV>] [--contrast <기울기>]\n         [--shadows <-1~1>] [--highlights <-1~1>] [--max-width <픽셀>] [--display-target <픽셀>] [--hsl-saturation <-1~1>]\n         [--black-point <0~0.5>] [--white-point <0.1~2>]\n         [--bench <n>] [--save-xmp] [--load-xmp <파일>] [--fast-preview] [--preview]"
            );
            return ExitCode::FAILURE;
        }
    };

    // 프리뷰 경로는 GPU를 쓰지 않는다. 초기화 전에 갈라 그 비용도 재지 않는다.
    if args.fast_preview || args.preview {
        match try_embedded_preview(&args) {
            EmbeddedOutcome::Done(code) => return code,
            EmbeddedOutcome::Inadequate(reason) => {
                if args.fast_preview {
                    eprintln!();
                    eprintln!("임베디드 프리뷰를 쓸 수 없습니다: {reason}");
                    eprintln!("센서에서 만들려면 `--preview`를 쓰세요 (느리지만 항상 됩니다).");
                    return ExitCode::FAILURE;
                }
                // `--preview`는 센서 경로로 되돌아간다. 아래로 흘러간다.
                println!("프리뷰 원본: **센서** — 임베디드를 쓸 수 없습니다 ({reason})");
                println!("             느리지만 우리 색 파이프라인을 거친 정확한 결과입니다.");
            }
        }
    }

    // ── GPU 준비 ──────────────────────────────────────────────────────
    let ctx = match GpuContext::new() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("GPU 초기화 실패: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("GPU        : {}", ctx.summary());
    if ctx.class() == AdapterClass::Software {
        println!(
            "             ⚠ 소프트웨어 렌더러입니다. 결과는 정확하지만 **속도는 무의미**합니다."
        );
    }

    let compile_start = Instant::now();
    let pipeline = DevelopPipeline::new(&ctx);
    println!(
        "셰이더 컴파일: {:.1}ms",
        compile_start.elapsed().as_secs_f64() * 1000.0
    );

    // ── RAW 디코딩 ────────────────────────────────────────────────────
    //
    // 큐 워밍업을 디코딩과 겹친다. 디코딩은 CPU만 쓰고 워밍업은 드라이버를
    // 기다리는 일이므로, 겹쳐 두면 첫 업로드의 일회성 34ms가 디코딩 시간
    // 안에 묻혀 사라진다. 왜 34ms인지는 [`GpuContext::warm_up`]에 있다.
    let decode_start = Instant::now();
    let decoded = std::thread::scope(|scope| {
        scope.spawn(|| ctx.warm_up());
        let mut file = LibRawFile::open(&args.input)
            .map_err(|e| format!("{}: 열기 실패 — {e}", args.input.display()))?;
        file.unpack()
            .map_err(|e| format!("{}: 언팩 실패 — {e}", args.input.display()))
    });
    let frame = match decoded {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::FAILURE;
        }
    };
    let decode_ms = decode_start.elapsed().as_secs_f64() * 1000.0;

    let meta = &frame.metadata;
    println!("\n입력       : {}", args.input.display());
    println!("  카메라     : {} {}", meta.make, meta.model);
    println!(
        "  유효 영역  : {} x {} ({:.1} MP)",
        meta.active_area.width,
        meta.active_area.height,
        meta.megapixels()
    );
    println!(
        "  블랙/화이트: {} / {}",
        meta.black_level.global, meta.white_level
    );
    println!(
        "  패턴       : {}",
        if meta.black_level.pattern.is_some() {
            "2D 블랙 패턴 사용"
        } else {
            "스칼라"
        }
    );
    println!("  디코딩     : {decode_ms:.1}ms");

    // ── 현상 ─────────────────────────────────────────────────────────
    //
    // 축소는 CPU가 아니라 GPU에서 한다. 처리량이 배율의 제곱만큼 줄어들어, 이것이
    // 다중 해상도 파이프라인의 실제 이득이다.
    let scale = match (args.display_target, args.max_width) {
        // 표시 정책이 지정되면 그것이 우선한다. 둘의 계약이 다르므로 섞지 않는다.
        (Some(target), _) => {
            let area = &frame.metadata.active_area;
            let cost = photo_gpu::tiling::RenderCost::of(&frame.metadata);
            println!(
                "  비용 등급  : {cost:?} ({:.2}ms/MP)",
                cost.ms_per_megapixel()
            );
            photo_gpu::tiling::scale_for_display(
                area.width,
                area.height,
                target,
                cost,
                photo_gpu::tiling::PREVIEW_BUDGET_MS,
            )
        }
        (None, Some(max)) => TilePlan::scale_for_max_width(&frame, max),
        (None, None) => 1,
    };
    // 명령줄 값을 편집 명세에 넣어 검증·클램프를 한곳에서 받는다. 사이드카를 읽으면
    // 그 값이 명령줄을 대체한다 — 파일에 담긴 것이 사용자가 이전에 저장한 편집이다.
    let mut spec = photo_core::edit::EditSpec::neutral();
    spec.set_exposure_ev(args.exposure_ev);
    spec.set_contrast(args.contrast);
    spec.set_shadows(args.shadows);
    spec.set_highlights(args.highlights);
    spec.set_highlight_headroom(args.highlight_headroom);
    for band in 0..photo_core::edit::HSL_BANDS {
        spec.set_hsl_band(band, 0.0, args.hsl_saturation, 0.0);
    }
    // 화이트를 먼저 설정한다. 두 설정자가 서로를 밀어내므로 순서가 결과를 바꾼다.
    spec.set_white_point(args.white_point);
    spec.set_black_point(args.black_point);

    if let Some(path) = &args.load_xmp {
        match std::fs::read_to_string(path)
            .map_err(|e| format!("읽기 실패: {e}"))
            .and_then(|text| photo_core::xmp::from_xmp(&text).map_err(|e| e.to_string()))
        {
            Ok(loaded) => {
                spec = loaded;
                println!(
                    "XMP 읽기   : {} → 노출 {:+.2} EV / 대비 {:.2} / 섀도 {:+.2} / 하이라이트 {:+.2}",
                    path.display(),
                    spec.exposure_ev(),
                    spec.contrast(),
                    spec.shadows(),
                    spec.highlights()
                );
            }
            Err(msg) => {
                eprintln!("XMP 읽기 실패: {}: {msg}", path.display());
                return ExitCode::FAILURE;
            }
        }
    }

    let params = DevelopParams {
        exposure_ev: spec.exposure_ev(),
        contrast: spec.contrast(),
        shadows: spec.shadows(),
        highlights: spec.highlights(),
        highlight_headroom: spec.highlight_headroom(),
        scale,
        hsl: spec.hsl(),
        black_point: spec.black_point(),
        white_point: spec.white_point(),
    };

    println!(
        "\n현상       : 노출 {:+.2} EV / 대비 {:.2} / 섀도 {:+.2} / 하이라이트 {:+.2} / 여유 {:.2}{}",
        spec.exposure_ev(),
        spec.contrast(),
        spec.shadows(),
        spec.highlights(),
        spec.highlight_headroom(),
        if spec.is_neutral() {
            " (항등 — 파이프라인이 색채측정적으로 중립이다)"
        } else {
            ""
        }
    );
    // 업로드와 상주 자원 생성은 한 번만 한다. 이후 PNG 저장과 계측이 같은 자원을
    // 재사용하므로, 45MP에서 87MB에 달하는 센서 업로드가 중복되지 않는다.
    let (plan, _uploads, targets) = match prepare(&ctx, &pipeline, &frame, params, true) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("준비 실패: {msg}");
            return ExitCode::FAILURE;
        }
    };

    let develop_start = Instant::now();
    if let Err(msg) = render_frame(&ctx, &pipeline, &frame, params, &targets) {
        eprintln!("현상 실패: {msg}");
        return ExitCode::FAILURE;
    }
    let develop_ms = develop_start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "  소요       : {develop_ms:.1}ms{}",
        if ctx.class() == AdapterClass::Software {
            " (소프트웨어 — 참고용)"
        } else {
            ""
        }
    );

    // ── 지연 측정 (선택) ─────────────────────────────────────────────
    if let Some(iterations) = args.bench_iterations {
        println!("\n계측       : {iterations}회 반복 (슬라이더 조작 모사)");
        match run_benchmark(&ctx, &pipeline, &frame, params, &targets, iterations) {
            Ok(lat) => {
                println!("  p50        : {:.2}ms", lat.p50);
                println!("  p95        : {:.2}ms", lat.p95);
                println!("  p99        : {:.2}ms", lat.p99);
                println!("  최소/최대  : {:.2}ms / {:.2}ms", lat.min, lat.max);
                println!();
                if !ctx.class().is_performance_valid() {
                    println!("  게이트 판정: **무효** — 소프트웨어 렌더러의 수치는 GPU 성능과");
                    println!(
                        "               무관하므로 Go/No-Go 근거로 쓸 수 없습니다 (ADR-0005)."
                    );
                } else if plan.out_width() > PREVIEW_MAX_WIDTH {
                    // 성능 게이트는 "슬라이더 조작 → **프리뷰** 갱신"을 대상으로 한다
                    // (roadmap_01 §2). 전체 해상도 렌더링은 내보내기 경로이며 사용자가
                    // 대기를 감수하는 작업이므로, 같은 기준으로 판정하면 통과할 수 없는
                    // 것을 실패로 보고하게 된다.
                    println!(
                        "  게이트 판정: 해당 없음 — 출력 폭 {}px는 프리뷰 계층(≤{}px)을",
                        plan.out_width(),
                        PREVIEW_MAX_WIDTH
                    );
                    println!(
                        "               넘어 내보내기 경로입니다. 프리뷰 게이트의 대상이 아닙니다."
                    );
                } else {
                    let verdict = if lat.p95 < 16.0 {
                        "통과 (목표 p95 < 16ms)"
                    } else if lat.p95 < 33.0 {
                        "조건부 통과 (p95 < 33ms) — 원인이 아키텍처 한계인지 미최적화인지 규명 필요"
                    } else {
                        "실패 (p95 >= 33ms)"
                    };
                    println!("  게이트 판정: {verdict}");
                }
            }
            Err(msg) => {
                eprintln!("계측 실패: {msg}");
                return ExitCode::FAILURE;
            }
        }
    }

    // 계측 루프가 노출값을 조금씩 바꿔 두었으므로, 저장 전에 기준 파라미터로 다시
    // 렌더링한다. 그러지 않으면 PNG가 마지막 계측 프레임의 노출로 저장된다.
    let (rendered_w, rendered_h) = (plan.out_width(), plan.out_height());
    let rendered = match render_frame(&ctx, &pipeline, &frame, params, &targets)
        .and_then(|()| read_assembled(&ctx, &pipeline, &plan, &targets))
    {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("결과 읽기 실패: {msg}");
            return ExitCode::FAILURE;
        }
    };

    // 촬영 방향을 적용한다. 파이프라인은 센서 좌표계에서 동작하므로 이 변환은 결과
    // 픽셀에 건다 — 90도 계열에서는 폭과 높이가 뒤바뀐다.
    let orientation = frame.metadata.orientation;
    let (out_pixels, out_w, out_h) = orientation.apply_rgba8(rendered, rendered_w, rendered_h);
    if !orientation.is_identity() {
        println!(
            "방향       : 적용 (교환={} 좌우={} 상하={}) → {} x {}",
            orientation.swap_xy, orientation.flip_x, orientation.flip_y, out_w, out_h
        );
    }

    if let Err(msg) = write_png(&args.output, out_w, out_h, &out_pixels) {
        eprintln!("저장 실패: {msg}");
        return ExitCode::FAILURE;
    }
    if args.save_xmp {
        // 사이드카는 이미지 옆에 두고 확장자를 바꾼다 — Lightroom과 같은 규약이다.
        let name = args
            .output
            .file_name()
            .map(|n| photo_core::xmp::sidecar_name(&n.to_string_lossy()))
            .unwrap_or_else(|| "sidecar.xmp".to_string());
        let path = args.output.with_file_name(name);
        match std::fs::write(&path, photo_core::xmp::to_xmp(&spec)) {
            Ok(()) => println!("XMP 저장   : {}", path.display()),
            Err(e) => {
                eprintln!("XMP 저장 실패: {}: {e}", path.display());
                return ExitCode::FAILURE;
            }
        }
    }

    println!(
        "\n저장       : {} ({} x {})",
        args.output.display(),
        out_w,
        out_h
    );

    ExitCode::SUCCESS
}
