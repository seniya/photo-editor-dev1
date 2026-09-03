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
//! develop <RAW 파일> [-o 출력.png] [--exposure <EV>] [--max-width <픽셀>]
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
    DevelopParams, DevelopPipeline, DevelopTargets, GpuContext, SensorUpload, Tile, tiling,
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
    /// 출력 폭 상한. 초과하면 GPU에서 정수 배수로 축소해 처리한다.
    max_width: Option<u32>,
    /// 지정하면 현상을 이 횟수만큼 반복해 지연 분포를 측정한다.
    bench_iterations: Option<u32>,
}

/// 인자를 해석한다. 형식이 맞지 않으면 사용법을 반환한다.
#[cfg(feature = "libraw")]
fn parse_args() -> Result<Args, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut exposure_ev = 0.0f32;
    let mut max_width = None;
    let mut bench_iterations = None;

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
            "--max-width" => {
                max_width = Some(
                    it.next()
                        .ok_or("--max-width 다음에 픽셀 수가 필요합니다")?
                        .parse()
                        .map_err(|_| "픽셀 수를 숫자로 해석할 수 없습니다".to_string())?,
                );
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
        max_width,
        bench_iterations,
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
    let plan = TilePlan::build(ctx, pipeline, frame, params)?;
    if verbose {
        println!(
            "  출력 크기  : {} x {} (배율 1/{})",
            plan.out_width, plan.out_height, plan.scale
        );
        println!(
            "  타일       : {}개 (출력 최대 {}px)",
            plan.tiles.len(),
            plan.max_tile
        );
    }

    let uploads = plan.upload(ctx, pipeline, frame)?;
    if verbose {
        let total: u64 = uploads.iter().map(|u| u.byte_size()).sum();
        println!("  센서 업로드: {:.1} MB", total as f64 / 1_048_576.0);
    }

    let targets = plan.create_targets(ctx, pipeline, frame, &uploads)?;
    if verbose {
        println!(
            "  출력 버퍼  : {:.1} MB (상주)",
            targets.output_byte_size() as f64 / 1_048_576.0
        );
    }

    Ok((plan, uploads, targets))
}

/// 타일 분할 계획.
///
/// 업로드와 렌더링을 나누려면 "어떤 타일들을 처리할지"가 먼저 확정되어야 한다.
/// 계획을 값으로 분리해 두면 같은 계획으로 파라미터만 바꿔 반복 렌더링할 수 있고,
/// 그것이 슬라이더 조작의 실제 형태다.
#[cfg(feature = "libraw")]
struct TilePlan {
    scale: u32,
    out_width: u32,
    out_height: u32,
    max_tile: u32,
    /// 출력 좌표계의 타일 목록.
    tiles: Vec<Tile>,
    /// 각 타일의 센서 좌표 원점.
    sensor_origins: Vec<(u32, u32)>,
}

#[cfg(feature = "libraw")]
impl TilePlan {
    /// 프레임과 파라미터로부터 계획을 세운다.
    fn build(
        ctx: &GpuContext,
        _pipeline: &DevelopPipeline,
        frame: &RawFrame,
        params: DevelopParams,
    ) -> Result<Self, String> {
        let area = frame.metadata.active_area;
        let scale = params.scale.max(1);

        let out_width = (area.width / scale).max(1);
        let out_height = (area.height / scale).max(1);

        // 타일 크기는 **배율을 반영해야** 한다. 출력 타일이 덮는 센서 범위는 배율만큼
        // 넓어지므로, 배율을 무시하면 텍스처 한계를 넘는다.
        let device_max = DevelopPipeline::max_output_tile(ctx, scale);
        // 한계를 꽉 채우면 드라이버가 여유 메모리를 확보하지 못해 실패하는 경우가
        // 있어 절반으로 잡되, 너무 작으면 타일 수가 폭증하므로 하한을 둔다.
        let max_tile = (device_max / 2).max(256).min(device_max);

        let tiles = tiling::split(
            Tile {
                x: 0,
                y: 0,
                width: out_width,
                height: out_height,
            },
            max_tile,
        );
        if tiles.is_empty() {
            return Err("처리할 영역이 없습니다".to_string());
        }

        let sensor_origins = tiles
            .iter()
            .map(|t| (area.left + t.x * scale, area.top + t.y * scale))
            .collect();

        Ok(Self {
            scale,
            out_width,
            out_height,
            max_tile,
            tiles,
            sensor_origins,
        })
    }

    /// 모든 타일의 센서 데이터를 GPU에 올린다.
    ///
    /// 파라미터가 바뀌어도 이 결과는 재사용할 수 있다.
    /// 파이프라인에 넘길 타일 목록. `x`/`y`는 센서 좌표, 크기는 출력 픽셀 수다.
    ///
    /// 업로드와 상주 자원 생성이 **같은 목록**을 봐야 순서가 대응한다. 두 곳에서
    /// 따로 계산하면 어긋나도 컴파일러가 잡아 주지 않으므로 한곳에 모았다.
    fn render_tiles(&self) -> Vec<Tile> {
        self.tiles
            .iter()
            .zip(&self.sensor_origins)
            .map(|(tile, origin)| Tile {
                x: origin.0,
                y: origin.1,
                width: tile.width,
                height: tile.height,
            })
            .collect()
    }

    fn upload(
        &self,
        ctx: &GpuContext,
        pipeline: &DevelopPipeline,
        frame: &RawFrame,
    ) -> Result<Vec<SensorUpload>, String> {
        let mut uploads = Vec::with_capacity(self.tiles.len());
        for (i, render_tile) in self.render_tiles().into_iter().enumerate() {
            uploads.push(
                pipeline
                    .upload(ctx, frame, render_tile, self.scale)
                    .map_err(|e| format!("타일 {i} 업로드 실패: {e}"))?,
            );
        }
        Ok(uploads)
    }

    /// 반복 렌더링용 상주 GPU 자원을 만든다.
    fn create_targets(
        &self,
        ctx: &GpuContext,
        pipeline: &DevelopPipeline,
        frame: &RawFrame,
        uploads: &[SensorUpload],
    ) -> Result<DevelopTargets, String> {
        pipeline
            .create_targets(ctx, &frame.metadata, &self.render_tiles(), uploads)
            .map_err(|e| format!("렌더 대상 생성 실패: {e}"))
    }

    /// 한 프레임을 렌더링한다. 결과는 GPU에 남고 CPU로 읽어오지 않는다.
    ///
    /// 슬라이더 조작 한 번이 이 호출 하나에 대응한다. 리드백을 넣지 않는 이유는
    /// 실제 에디터가 결과를 화면 서피스에 그리기 때문이다 — CPU가 픽셀을 보는 일이
    /// 없으므로, 측정 루프에 리드백을 넣으면 존재하지 않는 비용을 재게 된다.
    fn render(
        &self,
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
    fn read_assembled(
        &self,
        ctx: &GpuContext,
        pipeline: &DevelopPipeline,
        targets: &DevelopTargets,
    ) -> Result<Vec<u8>, String> {
        let tiles = pipeline
            .read_frame(ctx, targets)
            .map_err(|e| format!("결과 읽기 실패: {e}"))?;

        let mut out = vec![0u8; (self.out_width as usize) * (self.out_height as usize) * 4];
        for (tile, pixels) in self.tiles.iter().zip(&tiles) {
            tiling::blit(
                &mut out,
                self.out_width,
                self.out_height,
                tile.x,
                tile.y,
                tile.width,
                tile.height,
                pixels,
            );
        }
        Ok(out)
    }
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
    plan: &TilePlan,
    frame: &RawFrame,
    base: DevelopParams,
    targets: &DevelopTargets,
    iterations: u32,
) -> Result<Latency, String> {
    // 첫 실행은 셰이더 캐시와 메모리 할당 때문에 느리다. 워밍업으로 제외한다.
    plan.render(ctx, pipeline, frame, base, targets)?;

    let mut samples = Vec::with_capacity(iterations as usize);
    for i in 0..iterations {
        // 매 반복마다 값을 조금씩 바꾼다. 같은 값을 반복하면 구현이 결과를 캐시할 때
        // 측정이 무의미해진다. 실제 사용자도 슬라이더를 끌며 매번 다른 값을 보낸다.
        let params = DevelopParams {
            exposure_ev: base.exposure_ev + (i as f32) * 0.01,
            ..base
        };
        let start = Instant::now();
        plan.render(ctx, pipeline, frame, params, targets)?;
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }

    Latency::from_samples(samples).ok_or_else(|| "표본이 없습니다".to_string())
}

#[cfg(feature = "libraw")]
fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("오류: {msg}\n");
            eprintln!(
                "사용법: develop <RAW 파일> [-o 출력.png] [--exposure <EV>] [--max-width <픽셀>]"
            );
            return ExitCode::FAILURE;
        }
    };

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
    let decode_start = Instant::now();
    let mut file = match LibRawFile::open(&args.input) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{}: 열기 실패 — {e}", args.input.display());
            return ExitCode::FAILURE;
        }
    };
    let frame = match file.unpack() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{}: 언팩 실패 — {e}", args.input.display());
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
    let scale = match args.max_width {
        Some(max) if meta.active_area.width > max => meta.active_area.width.div_ceil(max),
        _ => 1,
    };
    let params = DevelopParams {
        exposure_ev: args.exposure_ev,
        scale,
    };

    println!("\n현상       : 노출 {:+.2} EV", args.exposure_ev);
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
    if let Err(msg) = plan.render(&ctx, &pipeline, &frame, params, &targets) {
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
        match run_benchmark(&ctx, &pipeline, &plan, &frame, params, &targets, iterations) {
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
                } else if plan.out_width > PREVIEW_MAX_WIDTH {
                    // 성능 게이트는 "슬라이더 조작 → **프리뷰** 갱신"을 대상으로 한다
                    // (roadmap_01 §2). 전체 해상도 렌더링은 내보내기 경로이며 사용자가
                    // 대기를 감수하는 작업이므로, 같은 기준으로 판정하면 통과할 수 없는
                    // 것을 실패로 보고하게 된다.
                    println!(
                        "  게이트 판정: 해당 없음 — 출력 폭 {}px는 프리뷰 계층(≤{}px)을",
                        plan.out_width, PREVIEW_MAX_WIDTH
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
    let (out_w, out_h) = (plan.out_width, plan.out_height);
    let out_pixels = match plan
        .render(&ctx, &pipeline, &frame, params, &targets)
        .and_then(|()| plan.read_assembled(&ctx, &pipeline, &targets))
    {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("결과 읽기 실패: {msg}");
            return ExitCode::FAILURE;
        }
    };

    if let Err(msg) = write_png(&args.output, out_w, out_h, &out_pixels) {
        eprintln!("저장 실패: {msg}");
        return ExitCode::FAILURE;
    }
    println!(
        "\n저장       : {} ({} x {})",
        args.output.display(),
        out_w,
        out_h
    );

    ExitCode::SUCCESS
}
