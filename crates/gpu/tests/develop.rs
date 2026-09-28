//! 현상 파이프라인 실행 테스트.
//!
//! 합성 센서 데이터를 만들어 셰이더가 기대한 값을 내는지 확인한다. 실제 RAW 파일을
//! 쓰지 않는 이유는 **기대값을 계산할 수 있어야** 검증이 되기 때문이다. 사진으로는
//! "그럴듯해 보인다"까지만 확인할 수 있다.
//!
//! GPU 어댑터가 없는 환경에서는 건너뛴다. 소프트웨어 렌더러(llvmpipe)에서도
//! 정확성 검증은 유효하다 — 같은 셰이더가 같은 산술을 수행하기 때문이다.
//! 성능 수치만 무효하다(ADR-0005).

use photo_core::raw_frame::{
    ActiveArea, BlackLevel, BlackPattern, CfaColor, CfaPattern, ColorCalibration, RawFrame,
    RawMetadata,
};
use photo_gpu::{DevelopParams, DevelopPipeline, GpuContext, GpuError, Tile};

#[path = "develop/basic.rs"]
mod basic_tests;
#[path = "develop/lens.rs"]
mod lens_tests;
#[path = "develop/mask_raster.rs"]
mod mask_raster_tests;

/// 프로세스당 하나만 만드는 공유 컨텍스트.
///
/// 테스트마다 컨텍스트를 만들면 소프트웨어 렌더러(llvmpipe)가 **크래시한다**
/// (SIGSEGV). 여러 wgpu 디바이스를 동시에 들고 있는 상황을 견디지 못하는 것으로
/// 보인다. 실제 애플리케이션도 컨텍스트를 하나만 만들 것이므로, 테스트도 같은
/// 형태로 맞춰 두는 편이 현실을 반영한다.
static CONTEXT: std::sync::OnceLock<Option<GpuContext>> = std::sync::OnceLock::new();

/// 테스트용 컨텍스트를 얻는다. 어댑터가 없으면 `None`.
fn context() -> Option<&'static GpuContext> {
    // 건너뛸지 실패할지의 정책은 라이브러리가 한곳에서 정한다
    // ([`GpuContext::for_tests`] 참고). 여기서 따로 판단하면 CI에서 테스트가 조용히
    // 건너뛴 채 초록색이 되는 구멍이 다시 생긴다.
    CONTEXT.get_or_init(GpuContext::for_tests).as_ref()
}

/// 파이프라인도 한 번만 컴파일한다. 셰이더 컴파일은 저렴하지 않다.
static PIPELINE: std::sync::OnceLock<DevelopPipeline> = std::sync::OnceLock::new();

/// 공유 파이프라인을 얻는다.
fn pipeline(ctx: &GpuContext) -> &'static DevelopPipeline {
    PIPELINE.get_or_init(|| DevelopPipeline::new(ctx))
}

/// RGGB 베이어 패턴.
fn rggb() -> CfaPattern {
    CfaPattern::Bayer([
        CfaColor::Red,
        CfaColor::Green,
        CfaColor::Green,
        CfaColor::Blue,
    ])
}

/// 항등 색 변환 행렬 (카메라 색공간 = sRGB로 가정).
///
/// 색 변환을 항등으로 두면 데모자이킹과 레벨 처리만 따로 검증할 수 있다. 여러 단계를
/// 한꺼번에 검증하려 하면 어디가 틀렸는지 알 수 없다.
fn identity_matrix() -> [f32; 12] {
    [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0,
    ]
}

/// 지정한 크기와 캘리브레이션으로 테스트 프레임을 만든다.
/// 합성 프레임용 메타데이터를 만든다.
///
/// 프레임과 따로 둔 이유는 CFA가 아닌 입력을 시험할 때 `cfa`와 `colors`만 바꿔
/// 재사용하기 때문이다. 프레임을 통째로 만들어 메타데이터만 꺼내는 것보다 낫다.
fn test_metadata(width: u32, height: u32, black: BlackLevel, white: u32) -> RawMetadata {
    RawMetadata {
        make: "Test".to_string(),
        model: "Synthetic".to_string(),
        orientation: photo_core::orientation::Orientation::NORMAL,
        sensor_width: width,
        sensor_height: height,
        active_area: ActiveArea {
            left: 0,
            top: 0,
            width,
            height,
        },
        cfa: rggb(),
        colors: 3,
        black_level: black,
        white_level: white,
        color: ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [1.0, 1.0, 1.0, 1.0],
            reference_multipliers: [1.0, 1.0, 1.0, 1.0],
            rgb_from_camera: identity_matrix(),
        },
        thumbnail: None,
    }
}

fn frame(width: u32, height: u32, data: Vec<u16>, black: BlackLevel, white: u32) -> RawFrame {
    let metadata = test_metadata(width, height, black, white);
    RawFrame::new(metadata, data, width).expect("합성 프레임")
}

/// sRGB 전달 함수. 셰이더와 같은 식을 CPU에서 계산해 기대값을 만든다.
fn linear_to_srgb(c: f32) -> f32 {
    let x = c.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// 선형 값을 8비트 sRGB로 변환한다.
fn expected_byte(linear: f32) -> u8 {
    (linear_to_srgb(linear) * 255.0).round() as u8
}

/// 두 바이트 값이 허용 오차 안인지 확인한다.
///
/// GPU와 CPU의 부동소수 연산 순서가 달라 1~2 LSB 차이는 정상이다. 그보다 큰 차이는
/// 로직 오류다.
fn assert_close(actual: u8, expected: u8, tolerance: u8, what: &str) {
    let diff = actual.abs_diff(expected);
    assert!(
        diff <= tolerance,
        "{what}: 실제 {actual}, 기대 {expected} (차이 {diff} > 허용 {tolerance})"
    );
}

/// 균일한 회색 센서는 균일한 회색으로 현상되어야 한다.
///
/// 모든 채널이 같은 값이면 데모자이킹 결과도 모든 채널이 같아야 한다. 이것이
/// 깨지면 CFA 패턴 해석이나 가중 평균에 문제가 있다.
#[test]
fn uniform_sensor_produces_uniform_gray() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    // 블랙 512, 화이트 1536 → 값 1024는 정확히 중간(0.5)이다.
    let w = 32;
    let h = 32;
    let f = frame(
        w,
        h,
        vec![1024u16; (w * h) as usize],
        BlackLevel::uniform(512, [0; 4]),
        1536,
    );

    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let pixels = pipeline
        .render_tile(ctx, &f, DevelopParams::default(), tile)
        .expect("현상 성공");

    assert_eq!(pixels.len(), (w * h * 4) as usize);
    let expected = expected_byte(0.5);

    // 가장자리는 표본이 줄어 값이 달라질 수 있으므로 안쪽만 검사한다.
    for y in 4..h - 4 {
        for x in 4..w - 4 {
            let i = ((y * w + x) * 4) as usize;
            assert_close(pixels[i], expected, 2, "R");
            assert_close(pixels[i + 1], expected, 2, "G");
            assert_close(pixels[i + 2], expected, 2, "B");
            assert_eq!(pixels[i + 3], 255, "알파는 불투명이어야 한다");
        }
    }
}

/// 블랙 레벨 이하의 값은 검게 나와야 한다.
///
/// 차감 결과가 음수가 되는 경우를 0으로 클램프하지 않으면 이후 행렬 연산에서 색이
/// 뒤집힌다.
#[test]
fn values_below_black_clamp_to_zero() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    // 센서값 300 < 블랙 512.
    let f = frame(
        w,
        h,
        vec![300u16; (w * h) as usize],
        BlackLevel::uniform(512, [0; 4]),
        16383,
    );

    let pixels = pipeline
        .render_tile(
            ctx,
            &f,
            DevelopParams::default(),
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .expect("현상 성공");

    for y in 2..h - 2 {
        for x in 2..w - 2 {
            let i = ((y * w + x) * 4) as usize;
            assert_eq!(pixels[i], 0, "R이 0이어야 한다");
            assert_eq!(pixels[i + 1], 0, "G가 0이어야 한다");
            assert_eq!(pixels[i + 2], 0, "B가 0이어야 한다");
        }
    }
}

/// 노출 보정 +1 EV는 선형 값을 두 배로 만들어야 한다.
#[test]
fn exposure_doubles_linear_value() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    // 블랙 0, 화이트 1000, 값 250 → 선형 0.25.
    let f = frame(
        w,
        h,
        vec![250u16; (w * h) as usize],
        BlackLevel::uniform(0, [0; 4]),
        1000,
    );
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    let base = pipeline
        .render_tile(
            ctx,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("기준 현상");
    let brighter = pipeline
        .render_tile(
            ctx,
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
                exposure_ev: 1.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("+1EV 현상");

    let center = ((8 * w + 8) * 4) as usize;
    assert_close(base[center], expected_byte(0.25), 2, "기준 R");
    assert_close(brighter[center], expected_byte(0.5), 2, "+1EV R");
}

/// 2D 블랙 패턴이 실제로 차감에 쓰여야 한다.
///
/// Leica·DJI·Fujifilm이 이 형태다(ADR-0004 §4.5). 이들은 **스칼라 블랙이 0**이면서
/// 패턴에 실제 값을 담고 있어, 패턴을 무시하면 차감이 전혀 일어나지 않는다.
///
/// 검증 방식이 중요하다. "패턴 위치마다 결과가 다른가"로는 확인할 수 없다 —
/// 데모자이킹이 반경 2의 표본을 평균하므로 2x2 패턴의 차이가 상쇄되어 균일한
/// 결과가 나온다. 그래서 **같은 차감량을 스칼라로 준 경우와 결과가 일치하는지,
/// 그리고 차감하지 않은 경우와는 다른지**를 본다.
#[test]
fn black_pattern_is_used_for_subtraction() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    let data = vec![1000u16; (w * h) as usize];
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    // (A) 스칼라 500으로 차감.
    let scalar = frame(w, h, data.clone(), BlackLevel::uniform(500, [0; 4]), 1500);
    // (B) 스칼라는 0이고 패턴 전부 500 — 실제 카메라(Leica/DJI)의 형태.
    let patterned = frame(
        w,
        h,
        data.clone(),
        BlackLevel {
            global: 0,
            per_channel: [0; 4],
            pattern: Some(BlackPattern::new(2, 2, vec![500; 4]).expect("2x2 패턴")),
        },
        1500,
    );
    // (C) 차감 없음 — 패턴이 무시되면 (B)가 이것과 같아진다.
    let none = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), 1500);

    let a = pipeline
        .render_tile(ctx, &scalar, DevelopParams::default(), tile)
        .expect("스칼라 현상");
    let b = pipeline
        .render_tile(ctx, &patterned, DevelopParams::default(), tile)
        .expect("패턴 현상");
    let c = pipeline
        .render_tile(ctx, &none, DevelopParams::default(), tile)
        .expect("무차감 현상");

    let center = ((8 * w + 8) * 4) as usize;

    // 패턴 결과는 같은 양을 스칼라로 준 결과와 일치해야 한다.
    for ch in 0..3 {
        assert_close(
            b[center + ch],
            a[center + ch],
            2,
            &format!("패턴 vs 스칼라 채널 {ch}"),
        );
    }

    // 그리고 차감하지 않은 결과와는 분명히 달라야 한다.
    // 1000/1500 = 0.667 vs (1000-500)/1000 = 0.5 → 8비트에서 큰 차이다.
    let diff = b[center].abs_diff(c[center]);
    assert!(
        diff > 10,
        "패턴이 차감에 쓰이지 않았다 — 무차감 결과와 거의 같다 (차이 {diff})"
    );
}

/// 타일이 달라도 같은 좌표의 결과가 같아야 한다.
///
/// 타일 경계에서 이음선이 생기지 않는다는 것을 보장한다. 데모자이킹이 타일 밖
/// 표본을 읽어야 하므로, 이 성질이 깨지면 전체 이미지를 조립할 수 없다.
#[test]
fn tiling_produces_seamless_result() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 32;
    let h = 32;
    // 위치마다 값이 다른 데이터. 균일한 데이터로는 이음선을 발견할 수 없다.
    let data: Vec<u16> = (0..w * h).map(|i| ((i * 37) % 1024) as u16).collect();
    let f = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), 1023);

    // 전체를 한 번에.
    let whole = pipeline
        .render_tile(
            ctx,
            &f,
            DevelopParams::default(),
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .expect("전체 현상");

    // 오른쪽 아래 16x16 타일만.
    let quadrant = pipeline
        .render_tile(
            ctx,
            &f,
            DevelopParams::default(),
            Tile {
                x: 16,
                y: 16,
                width: 16,
                height: 16,
            },
        )
        .expect("타일 현상");

    for ty in 0..16u32 {
        for tx in 0..16u32 {
            let ti = ((ty * 16 + tx) * 4) as usize;
            let wi = (((ty + 16) * w + (tx + 16)) * 4) as usize;
            for c in 0..3 {
                assert_eq!(
                    quadrant[ti + c],
                    whole[wi + c],
                    "타일 ({tx},{ty}) 채널 {c}에서 이음선"
                );
            }
        }
    }
}

/// 텍스처 한계를 넘는 센서도 **작은 타일로는 처리할 수 있어야** 한다.
///
/// 타일 + 여유분만 업로드하므로 센서 전체 크기는 제약이 아니다. 이것이 부분 업로드로
/// 바꾼 이유다 — Leica SL2(센서 폭 8424)가 소프트웨어 렌더러의 한계 8192를 넘어
/// 현상 자체가 실패했었다.
#[test]
fn oversized_sensor_works_with_small_tiles() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let limit = ctx.max_texture_dimension();
    // 한계를 넘는 폭. 높이를 작게 두어 메모리를 아낀다.
    let w = limit + 200;
    let h = 8;
    let data: Vec<u16> = (0..(w * h)).map(|i| (i % 1024) as u16).collect();
    let f = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), 1023);

    // 센서 오른쪽 끝의 타일. 한계를 넘는 좌표에서도 동작해야 한다.
    let tile = Tile {
        x: w - 64,
        y: 0,
        width: 64,
        height: h,
    };
    let pixels = pipeline
        .render_tile(ctx, &f, DevelopParams::default(), tile)
        .expect("작은 타일은 센서 크기와 무관하게 처리되어야 한다");

    assert_eq!(pixels.len(), (64 * h * 4) as usize);
    // 알파가 채워졌다는 것은 셰이더가 실제로 실행되었다는 뜻이다.
    assert!(pixels.chunks(4).all(|p| p[3] == 255));
}

/// 타일 자체가 텍스처 한계를 넘으면 분명한 오류를 내야 한다.
///
/// 조용히 잘린 이미지를 내는 것보다 실패하는 편이 낫다. 호출 측은 타일 크기를
/// 줄여 다시 시도할 수 있다.
#[test]
fn oversized_tile_reports_limit_error() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let limit = ctx.max_texture_dimension();
    let w = limit + 200;
    let h = 4;
    let f = frame(
        w,
        h,
        vec![0u16; (w * h) as usize],
        BlackLevel::uniform(0, [0; 4]),
        1023,
    );

    // 타일 폭이 한계를 넘는다.
    let tile = Tile {
        x: 0,
        y: 0,
        width: limit + 100,
        height: h,
    };
    let err = pipeline
        .render_tile(ctx, &f, DevelopParams::default(), tile)
        .unwrap_err();

    match err {
        GpuError::ExceedsLimits { limit: l, .. } => assert_eq!(l, limit),
        other => panic!("한계 초과 오류를 기대했다: {other:?}"),
    }
}

/// 축소 배율이 출력 크기와 표본 위치에 반영되어야 한다.
///
/// 다중 해상도 파이프라인의 Preview 계층이 이 경로다. 슬라이더 응답성을 책임지는
/// 것은 전체 해상도가 아니라 화면 크기의 Preview이므로, 성능 게이트의 실제 대상이
/// 여기다.
#[test]
fn scale_produces_decimated_output() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 64;
    let h = 64;
    // 왼쪽 절반은 어둡고 오른쪽 절반은 밝은 데이터. 축소해도 구조가 유지되어야 한다.
    let data: Vec<u16> = (0..w * h)
        .map(|i| if (i % w) < w / 2 { 100u16 } else { 900u16 })
        .collect();
    let f = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), 1000);

    // 배율 4 → 출력 16x16.
    let out = 16u32;
    let pixels = pipeline
        .render_tile(
            ctx,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 4,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            Tile {
                x: 0,
                y: 0,
                width: out,
                height: out,
            },
        )
        .expect("축소 현상");

    assert_eq!(pixels.len(), (out * out * 4) as usize);

    // 출력 왼쪽은 어둡고 오른쪽은 밝아야 한다. 축소가 좌표를 잘못 매핑하면 이
    // 구조가 무너진다.
    let left = pixels[((8 * out + 2) * 4) as usize];
    let right = pixels[((8 * out + 13) * 4) as usize];
    assert!(
        right > left + 40,
        "축소 후 밝기 구조가 유지되지 않았다: 왼쪽 {left}, 오른쪽 {right}"
    );
}

/// 상주 자원을 재사용해 파라미터만 바꿔도 결과가 갱신되어야 한다.
///
/// 슬라이더 응답성을 위해 출력 텍스처와 유니폼 버퍼를 한 번만 만들어 재사용하는데,
/// 유니폼을 `queue.write_buffer`로 덮어쓰는 것이 실제로 반영되지 않으면 **슬라이더가
/// 죽는다**. 결과는 항상 같은데 오류는 나지 않으므로, 테스트 없이는 조용히 통과하는
/// 종류의 버그다.
#[test]
fn reused_targets_reflect_parameter_changes() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    // 블랙 0, 화이트 1000, 값 250 → 선형 0.25.
    let f = frame(
        w,
        h,
        vec![250u16; (w * h) as usize],
        BlackLevel::uniform(0, [0; 4]),
        1000,
    );
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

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
    let upload = pipeline.upload(ctx, &f, tile, 1).expect("센서 업로드");
    let targets = pipeline
        .create_targets(ctx, &f.metadata, &[tile], std::slice::from_ref(&upload))
        .expect("상주 자원");
    assert_eq!(targets.tile_count(), 1, "타일 하나");

    pipeline
        .render_frame(ctx, &f.metadata, params, &targets)
        .expect("기준 렌더링");
    let base = pipeline.read_frame(ctx, &targets).expect("기준 읽기");

    // 같은 자원으로 노출만 올린다.
    pipeline
        .render_frame(
            ctx,
            &f.metadata,
            DevelopParams {
                lens: Default::default(),
                denoise: Default::default(),
                sharpen: Default::default(),
                exposure_ev: 1.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                ..params
            },
            &targets,
        )
        .expect("+1EV 렌더링");
    let brighter = pipeline.read_frame(ctx, &targets).expect("+1EV 읽기");

    let center = ((8 * w + 8) * 4) as usize;
    assert_close(base[0][center], expected_byte(0.25), 2, "기준 R");
    assert_close(brighter[0][center], expected_byte(0.5), 2, "+1EV R");
}

/// 여러 타일을 한 번에 제출한 결과가 타일을 하나씩 처리한 결과와 같아야 한다.
///
/// 성능을 위해 모든 타일을 하나의 컴퓨트 패스에 담아 디스패치하는데, 바인드 그룹을
/// 바꿔 가며 연속 디스패치하는 형태라 타일 간에 자원이 섞이면 엉뚱한 영역이 그려진다.
/// 단일 타일 경로([`DevelopPipeline::render_tile`])를 기준으로 대조한다.
#[test]
fn batched_tiles_match_individual_rendering() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 32;
    let h = 16;
    // 위치마다 다른 값을 넣는다. 균일한 데이터로는 타일이 섞여도 알 수 없다.
    let data: Vec<u16> = (0..w * h).map(|i| (i % 900) as u16).collect();
    let f = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), 1000);

    // 좌우 절반으로 나눈다.
    let tiles = [
        Tile {
            x: 0,
            y: 0,
            width: 16,
            height: h,
        },
        Tile {
            x: 16,
            y: 0,
            width: 16,
            height: h,
        },
    ];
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
        exposure_ev: 0.3,
        contrast: 1.0,
        shadows: 0.0,
        highlights: 0.0,
        scale: 1,

        highlight_headroom: 1.0,
        hsl: [[0.0; 3]; 6],
        black_point: 0.0,
        white_point: 1.0,
    };

    let uploads: Vec<_> = tiles
        .iter()
        .map(|t| pipeline.upload(ctx, &f, *t, 1).expect("센서 업로드"))
        .collect();
    let targets = pipeline
        .create_targets(ctx, &f.metadata, &tiles, &uploads)
        .expect("상주 자원");
    assert_eq!(targets.tile_count(), 2, "타일 두 개");

    pipeline
        .render_frame(ctx, &f.metadata, params, &targets)
        .expect("일괄 렌더링");
    let batched = pipeline.read_frame(ctx, &targets).expect("일괄 읽기");

    for (i, tile) in tiles.iter().enumerate() {
        let single = pipeline
            .render_tile(ctx, &f, params, *tile)
            .expect("단일 타일 현상");
        assert_eq!(
            batched[i], single,
            "타일 {i}의 일괄 렌더링 결과가 단일 렌더링과 달라졌다"
        );
    }
}

/// 0 이하의 대비는 항등(1.0)으로 보정되어야 한다.
///
/// 0이면 모든 입력이 한 점으로 접히고 음수는 계조가 뒤집힌다. 둘 다 사용자가 의도할
/// 수 없는 결과이므로 셰이더에 넘기기 전에 막는다.
///
/// **이 테스트는 "기본값이 이전 파이프라인과 같다"를 뜻하지 않는다.** 색역 맞춤
/// (`fit_to_gamut`)은 대비와 무관하게 항상 적용되므로, 하이라이트가 있는 이미지의
/// 출력은 톤 곡선 도입 전과 다르다. 그것은 의도된 개선이다 —
/// [`highlight_desaturates_instead_of_shifting_hue`] 참고.
#[test]
fn non_positive_contrast_is_coerced_to_identity() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 24;
    let h = 24;
    // 위치마다 다른 값. 균일한 데이터로는 곡선의 영향을 볼 수 없다.
    let data: Vec<u16> = (0..w * h).map(|i| ((i * 7) % 1000) as u16).collect();
    let f = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), 1000);
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    let identity = pipeline
        .render_tile(
            ctx,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("대비 1.0 현상");

    for bad in [0.0f32, -1.0] {
        let coerced = pipeline
            .render_tile(
                ctx,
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
                    exposure_ev: 0.0,
                    contrast: bad,
                    shadows: 0.0,
                    highlights: 0.0,
                    scale: 1,

                    highlight_headroom: 1.0,
                    hsl: [[0.0; 3]; 6],
                    black_point: 0.0,
                    white_point: 1.0,
                },
                tile,
            )
            .expect("현상");
        assert_eq!(
            identity, coerced,
            "대비 {bad}은 항등(1.0)으로 보정되어야 한다"
        );
    }
}

/// 대비를 바꿔도 중성색은 중성으로 남아야 한다.
///
/// 톤 곡선을 휘도에만 걸고 채널 비율을 유지하므로, `r == g == b`인 입력은 같은 배수가
/// 세 채널에 걸려 결과도 `r == g == b`가 된다. 이것이 색 측정의 E2a 판정이 톤 곡선과
/// 무관하게 유지되는 근거이며, 채널별로 곡선을 걸었다면 깨진다.
#[test]
fn contrast_preserves_neutrality() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    // 여러 밝기의 균일 회색을 각각 현상한다. 항등 행렬과 중성 WB이므로 입력이
    // 균일하면 출력도 중성이어야 한다.
    for level in [80u16, 250, 500, 800, 990] {
        let f = frame(
            w,
            h,
            vec![level; (w * h) as usize],
            BlackLevel::uniform(0, [0; 4]),
            1000,
        );
        for contrast in [0.7f32, 1.0, 1.4, 2.0] {
            let out = pipeline
                .render_tile(
                    ctx,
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
                        exposure_ev: 0.0,
                        contrast,
                        shadows: 0.0,
                        highlights: 0.0,
                        scale: 1,

                        highlight_headroom: 1.0,
                        hsl: [[0.0; 3]; 6],
                        black_point: 0.0,
                        white_point: 1.0,
                    },
                    tile,
                )
                .expect("현상");
            let center = ((8 * w + 8) * 4) as usize;
            let (r, g, b) = (out[center], out[center + 1], out[center + 2]);
            let spread = r.max(g).max(b) - r.min(g).min(b);
            assert!(
                spread <= 1,
                "레벨 {level} 대비 {contrast}에서 중성이 깨졌다: {r},{g},{b}"
            );
        }
    }
}

/// 대비를 올려도 명도 순서가 뒤집히지 않아야 한다.
///
/// 톤 곡선의 도함수가 항상 양수여서 엄격히 단조 증가한다는 성질을 실제 실행으로
/// 확인한다. 뒤집히면 그레이 램프 판정(E2b)이 깨지고, 무엇보다 계조가 반전된 부분이
/// 생긴다.
#[test]
fn contrast_preserves_tonal_order() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let levels = [50u16, 150, 300, 500, 700, 850, 999];

    for contrast in [0.6f32, 1.0, 1.5, 2.5] {
        let mut previous = -1i32;
        for level in levels {
            let f = frame(
                w,
                h,
                vec![level; (w * h) as usize],
                BlackLevel::uniform(0, [0; 4]),
                1000,
            );
            let out = pipeline
                .render_tile(
                    ctx,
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
                        exposure_ev: 0.0,
                        contrast,
                        shadows: 0.0,
                        highlights: 0.0,
                        scale: 1,

                        highlight_headroom: 1.0,
                        hsl: [[0.0; 3]; 6],
                        black_point: 0.0,
                        white_point: 1.0,
                    },
                    tile,
                )
                .expect("현상");
            let center = ((8 * w + 8) * 4) as usize;
            let value = i32::from(out[center + 1]);
            assert!(
                value > previous,
                "대비 {contrast}에서 명도가 역전되었다: 레벨 {level} → {value} (이전 {previous})"
            );
            previous = value;
        }
    }
}

/// 대비와 무관하게 최대 입력은 흰색으로 가야 한다.
///
/// 곡선의 어깨 백색점을 "기울기 적용 후 입력 1.0이 도달하는 값"으로 잡았기 때문에
/// 성립하는 성질이다. 이것이 깨지면 대비를 올릴 때마다 하이라이트가 타거나 회색으로
/// 남는다.
#[test]
fn white_stays_white_across_contrast() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    // 화이트 레벨과 같은 값 = 선형 1.0.
    let f = frame(
        w,
        h,
        vec![1000u16; (w * h) as usize],
        BlackLevel::uniform(0, [0; 4]),
        1000,
    );
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    for contrast in [0.6f32, 1.0, 1.5, 2.5] {
        let out = pipeline
            .render_tile(
                ctx,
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
                    exposure_ev: 0.0,
                    contrast,
                    shadows: 0.0,
                    highlights: 0.0,
                    scale: 1,

                    highlight_headroom: 1.0,
                    hsl: [[0.0; 3]; 6],
                    black_point: 0.0,
                    white_point: 1.0,
                },
                tile,
            )
            .expect("현상");
        let center = ((8 * w + 8) * 4) as usize;
        assert_close(out[center + 1], 255, 1, &format!("대비 {contrast}의 흰색"));
    }
}

/// 하이라이트가 포화될 때 **색상이 틀어지지 않고 흰색으로 수렴**해야 한다.
///
/// 이전에는 채널을 각각 1로 잘라냈다. 그러면 세 채널이 서로 다른 시점에 멈추므로
/// 채널 비율이 깨져 하이라이트에 색이 낀다 — 밝은 하늘이 분홍빛이 되던 원인이다
/// (ADR-0005 §4.5). 실측에서 Nikon Z 8의 하이라이트 픽셀 65.5%가 마젠타였다.
///
/// 지금은 목표 휘도의 회색 쪽으로 필요한 만큼만 섞으므로, 노출을 계속 올리면 색이
/// **중성 흰색으로 수렴**한다. 그것을 값으로 고정한다.
#[test]
fn highlight_desaturates_instead_of_shifting_hue() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    // 빨강 화소만 밝고 나머지는 어두운 CFA 데이터. 데모자이킹 후 강하게 빨간 색이
    // 되므로, 노출을 올리면 R이 먼저 범위를 넘는다.
    let mut data = vec![120u16; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            // RGGB에서 (짝수 행, 짝수 열)이 빨강이다.
            if y % 2 == 0 && x % 2 == 0 {
                data[(y * w + x) as usize] = 980;
            }
        }
    }
    let f = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), 1000);
    let center = ((8 * w + 8) * 4) as usize;

    let mut previous_spread = u8::MAX;
    for ev in [0.0f32, 1.0, 2.0, 3.0, 4.0] {
        let out = pipeline
            .render_tile(
                ctx,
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
                    exposure_ev: ev,
                    contrast: 1.0,
                    shadows: 0.0,
                    highlights: 0.0,
                    scale: 1,

                    highlight_headroom: 1.0,
                    hsl: [[0.0; 3]; 6],
                    black_point: 0.0,
                    white_point: 1.0,
                },
                tile,
            )
            .expect("현상");
        let (r, g, b) = (out[center], out[center + 1], out[center + 2]);
        let spread = r.max(g).max(b) - r.min(g).min(b);

        // 노출이 오를수록 채널 간 차이가 줄어야 한다 = 흰색으로 수렴한다.
        assert!(
            spread <= previous_spread,
            "{ev}EV에서 채널 편차가 늘었다: {r},{g},{b} (편차 {spread}, 이전 {previous_spread})"
        );
        previous_spread = spread;
    }

    // 충분히 밝히면 거의 중성이어야 한다.
    assert!(
        previous_spread <= 8,
        "고노출에서 중성 흰색으로 수렴해야 한다 (편차 {previous_spread})"
    );
}

/// 한 방향으로만 변하는 무채색 무늬는 **거의 정확히** 복원되어야 한다.
///
/// 방향성 데모자이킹의 핵심 성질이다. 세로로 균일한 무늬에서는 세로 방향 기울기가
/// 0이므로 그 방향이 선택되고, 세로 이웃이 모두 같은 값이라 보간이 정확해진다.
///
/// 거리 가중 평균은 두 방향을 함께 섞으므로 이 경우에도 흐려진다. 실측에서 무채색
/// 주파수 스윕의 PSNR이 15.4dB였는데 방향성 경로에서 **완전일치**가 되었다
/// (docs/validation/demosaic-quality.md §6).
#[test]
fn directional_demosaic_reconstructs_one_dimensional_pattern() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 32u32;
    let h = 16u32;
    // 열마다 값이 다르고 행 방향으로는 균일한 무채색 무늬.
    let mut data = vec![0u16; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            // 주기 8의 계단 무늬. 부드러운 경사보다 경계가 많아 더 어려운 입력이다.
            let level = if (x / 4) % 2 == 0 { 250u16 } else { 750 };
            data[(y * w + x) as usize] = level;
        }
    }
    let f = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), 1000);
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    let out = pipeline
        .render_tile(
            ctx,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("현상");

    // 가장자리는 되접기 때문에 위상이 달라질 수 있으므로 안쪽만 본다.
    let mut worst = 0u8;
    let mut worst_at = (0u32, 0u32);
    for y in 4..h - 4 {
        for x in 4..w - 4 {
            let i = ((y * w + x) * 4) as usize;
            let expected = if (x / 4) % 2 == 0 {
                expected_byte(0.25)
            } else {
                expected_byte(0.75)
            };
            for c in 0..3 {
                let d = out[i + c].abs_diff(expected);
                if d > worst {
                    worst = d;
                    worst_at = (x, y);
                }
            }
        }
    }
    assert!(
        worst <= 2,
        "1차원 무늬가 정확히 복원되지 않았다: 최대 오차 {worst} @ {worst_at:?}"
    );
}

/// 세로 색 경계에서 **색이 옆으로 새지 않아야** 한다.
///
/// 녹색을 정확히 구해도 색차를 경계 양쪽에서 평균하면 색이 새어 나온다. 실측에서
/// 유채색 막대의 경계 픽셀이 정답 (225,69,69) 자리에 (69,69,69)로 나왔고, 녹색은
/// 전 구간 정확했으므로 원인이 색차 단계임이 드러났다. 녹색 유사도로 이웃을 가려내
/// 고쳤으며(`green_guided_weight`), 그 성질을 값으로 고정한다.
#[test]
fn chroma_does_not_bleed_across_color_edge() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 32u32;
    let h = 16u32;
    // 왼쪽 절반은 빨강만, 오른쪽 절반은 녹색만 밝은 CFA 데이터.
    //
    // RGGB에서 (짝수 행, 짝수 열)=빨강, (짝수 행, 홀수 열)·(홀수 행, 짝수 열)=녹색,
    // (홀수 행, 홀수 열)=파랑이다.
    let mut data = vec![80u16; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let is_red = y % 2 == 0 && x % 2 == 0;
            let is_green = (y % 2 == 0) != (x % 2 == 0);
            let bright = if x < w / 2 { is_red } else { is_green };
            if bright {
                data[(y * w + x) as usize] = 900;
            }
        }
    }
    let f = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), 1000);
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let out = pipeline
        .render_tile(
            ctx,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("현상");

    let at = |x: u32, y: u32, c: usize| -> u8 { out[(((y * w + x) * 4) + c as u32) as usize] };

    // 경계에서 멀리 떨어진 곳은 각 영역의 성격이 뚜렷해야 한다.
    // 왼쪽은 적색이 우세하고, 오른쪽은 녹색이 우세하다.
    let y = h / 2;
    assert!(
        at(4, y, 0) > at(4, y, 1),
        "왼쪽 영역은 적색이 우세해야 한다: {} vs {}",
        at(4, y, 0),
        at(4, y, 1)
    );
    assert!(
        at(w - 5, y, 1) > at(w - 5, y, 0),
        "오른쪽 영역은 녹색이 우세해야 한다: {} vs {}",
        at(w - 5, y, 1),
        at(w - 5, y, 0)
    );

    // 경계 바로 왼쪽에서도 적색 우세가 유지되어야 한다. 색이 새면 여기서 뒤집힌다.
    let edge_left = w / 2 - 1;
    assert!(
        at(edge_left, y, 0) > at(edge_left, y, 1),
        "경계 왼쪽에서 색이 새어 적녹이 뒤집혔다: R {} vs G {}",
        at(edge_left, y, 0),
        at(edge_left, y, 1)
    );
}

/// 이미 색이 분리된 입력은 데모자이킹 없이 채널을 그대로 읽어야 한다.
///
/// Foveon(3채널)이나 linear DNG(4채널)처럼 화소마다 이미 여러 값이 있는 데이터를 위한
/// 경로다. **추정할 것이 없으므로 데모자이킹을 하지 않는다** — 하면 오히려 흐려진다.
///
/// 이 테스트가 지키는 것은 채널이 **뒤섞이지 않는다**는 것이다. 인터리브 순서나
/// 텍스처 성분 대응이 어긋나면 적색과 청색이 바뀌는데, 오류가 나지 않고 색만 틀린다.
#[test]
fn separated_channels_pass_through_without_demosaic() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16u32;
    let h = 16u32;
    // 화소마다 (R, G, B) = (900, 500, 100). 세 값이 뚜렷이 달라야 섞임을 알 수 있다.
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&[900u16, 500, 100]);
    }

    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 1000);
    // CFA가 아님을 선언한다. 이것이 파이프라인의 분기를 결정한다.
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;

    let f = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    let out = pipeline
        .render_tile(
            ctx,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("현상");

    // 항등 행렬과 중성 WB이므로 선형값 0.9 / 0.5 / 0.1이 그대로 감마를 거쳐 나온다.
    let center = ((8 * w + 8) * 4) as usize;
    assert_close(out[center], expected_byte(0.9), 2, "적색");
    assert_close(out[center + 1], expected_byte(0.5), 2, "녹색");
    assert_close(out[center + 2], expected_byte(0.1), 2, "청색");

    // 채널 순서가 유지되어야 한다 — R > G > B.
    assert!(
        out[center] > out[center + 1] && out[center + 1] > out[center + 2],
        "채널이 뒤섞였다: {},{},{}",
        out[center],
        out[center + 1],
        out[center + 2]
    );
}

/// 섀도·하이라이트 보정의 어떤 조합에서도 **계조가 뒤집히지 않아야** 한다.
///
/// 이것이 영역 보정 설계의 핵심 보장이다. 보정은 `y = x + a·w(x)` 형태이고, 단조
/// 증가하려면 모든 x에서 `1 + a·w'(x) > 0`이어야 한다. 두 가중 함수의 도함수 절댓값
/// 상한이 4이므로 계수를 1/4로 제한해 이를 보장한다(셰이더의 `REGION_GAIN_LIMIT`).
///
/// 증명이 있어도 실행으로 확인한다 — 부동소수 연산과 클램프가 끼어들기 때문이다.
#[test]
fn region_adjustments_never_invert_tonal_order() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let levels = [20u16, 80, 180, 320, 500, 700, 850, 950, 999];

    // 양 극단과 그 조합을 모두 본다. 한쪽만 보면 서로 상쇄되는 경우를 놓친다.
    for shadows in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
        for highlights in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
            let mut previous = -1i32;
            for level in levels {
                let f = frame(
                    w,
                    h,
                    vec![level; (w * h) as usize],
                    BlackLevel::uniform(0, [0; 4]),
                    1000,
                );
                let out = pipeline
                    .render_tile(
                        ctx,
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
                            exposure_ev: 0.0,
                            contrast: 1.0,
                            shadows,
                            highlights,
                            scale: 1,

                            highlight_headroom: 1.0,
                            hsl: [[0.0; 3]; 6],
                            black_point: 0.0,
                            white_point: 1.0,
                        },
                        tile,
                    )
                    .expect("현상");
                let value = i32::from(out[((8 * w + 8) * 4 + 1) as usize]);
                assert!(
                    value >= previous,
                    "섀도 {shadows} 하이라이트 {highlights}에서 계조가 역전되었다: \
                     레벨 {level} → {value} (이전 {previous})"
                );
                previous = value;
            }
        }
    }
}

/// 영역 보정은 **검정과 흰색을 움직이지 않아야** 한다.
///
/// 두 가중 함수가 0과 1에서 0이 되도록 설계했기 때문에 성립하는 성질이다. 이것이
/// 깨지면 섀도를 올릴 때 검정이 들뜨고 하이라이트를 내릴 때 흰색이 회색이 된다 —
/// 사진 편집에서 가장 눈에 거슬리는 결과다.
#[test]
fn region_adjustments_preserve_black_and_white() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    for (level, expected, label) in [(0u16, 0u8, "검정"), (1000, 255, "흰색")] {
        let f = frame(
            w,
            h,
            vec![level; (w * h) as usize],
            BlackLevel::uniform(0, [0; 4]),
            1000,
        );
        for shadows in [-1.0f32, 1.0] {
            for highlights in [-1.0f32, 1.0] {
                let out = pipeline
                    .render_tile(
                        ctx,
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
                            exposure_ev: 0.0,
                            contrast: 1.0,
                            shadows,
                            highlights,
                            scale: 1,

                            highlight_headroom: 1.0,
                            hsl: [[0.0; 3]; 6],
                            black_point: 0.0,
                            white_point: 1.0,
                        },
                        tile,
                    )
                    .expect("현상");
                let value = out[((8 * w + 8) * 4 + 1) as usize];
                assert_close(
                    value,
                    expected,
                    1,
                    &format!("{label} (섀도 {shadows} 하이라이트 {highlights})"),
                );
            }
        }
    }
}

/// 영역 보정도 중성색을 중성으로 남겨야 한다.
///
/// 휘도에만 걸고 채널 비율을 유지하는 설계가 대비뿐 아니라 영역 보정에도 적용된다는
/// 것을 확인한다. 색 측정의 E2a 판정이 톤 설정 전체와 무관하게 유지되는 근거다.
#[test]
fn region_adjustments_preserve_neutrality() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    for level in [120u16, 400, 700, 950] {
        let f = frame(
            w,
            h,
            vec![level; (w * h) as usize],
            BlackLevel::uniform(0, [0; 4]),
            1000,
        );
        for (shadows, highlights) in [(1.0f32, -1.0f32), (-1.0, 1.0), (0.7, 0.7)] {
            let out = pipeline
                .render_tile(
                    ctx,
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
                        exposure_ev: 0.0,
                        contrast: 1.0,
                        shadows,
                        highlights,
                        scale: 1,

                        highlight_headroom: 1.0,
                        hsl: [[0.0; 3]; 6],
                        black_point: 0.0,
                        white_point: 1.0,
                    },
                    tile,
                )
                .expect("현상");
            let i = ((8 * w + 8) * 4) as usize;
            let (r, g, b) = (out[i], out[i + 1], out[i + 2]);
            let spread = r.max(g).max(b) - r.min(g).min(b);
            assert!(
                spread <= 1,
                "레벨 {level} 섀도 {shadows} 하이라이트 {highlights}에서 중성이 깨졌다: {r},{g},{b}"
            );
        }
    }
}

/// 섀도 보정은 **어두운 쪽에 더 크게** 작용해야 한다.
///
/// 대비와 구별되는 성질이다. 대비는 전 계조를 한꺼번에 기울이지만 영역 보정은 치우쳐
/// 있어야 한다 — 그것이 "그림자만 살리고 하늘은 그대로 두는" 조절을 가능하게 한다.
#[test]
fn shadow_lift_affects_dark_tones_more() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16;
    let h = 16;
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let center = ((8 * w + 8) * 4 + 1) as usize;

    let render = |level: u16, shadows: f32| -> u8 {
        let f = frame(
            w,
            h,
            vec![level; (w * h) as usize],
            BlackLevel::uniform(0, [0; 4]),
            1000,
        );
        pipeline
            .render_tile(
                ctx,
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
                    exposure_ev: 0.0,
                    contrast: 1.0,
                    shadows,
                    highlights: 0.0,
                    scale: 1,

                    highlight_headroom: 1.0,
                    hsl: [[0.0; 3]; 6],
                    black_point: 0.0,
                    white_point: 1.0,
                },
                tile,
            )
            .expect("현상")[center]
    };

    // 어두운 톤과 밝은 톤에서 섀도를 올릴 때의 변화량을 비교한다.
    let dark_gain = i32::from(render(100, 1.0)) - i32::from(render(100, 0.0));
    let bright_gain = i32::from(render(900, 1.0)) - i32::from(render(900, 0.0));

    assert!(
        dark_gain > 0,
        "섀도를 올리면 어두운 톤이 밝아져야 한다: {dark_gain}"
    );
    assert!(
        dark_gain > bright_gain,
        "섀도 보정이 어두운 쪽에 더 크게 작용해야 한다: 어두움 {dark_gain} vs 밝음 {bright_gain}"
    );
}

/// 색역 밖의 색(행렬이 음수로 보내는 색)은 **잘라내지 않고 압축**되어야 한다.
///
/// ## 왜 중요한가
///
/// 카메라 센서는 sRGB보다 넓은 범위를 담을 수 있다. 그래서 카메라→sRGB 행렬은 비대각
/// 성분에 큰 음수를 갖고(실측 −0.94, −5.28), 채도가 높은 색에서 결과가 음수가 된다.
///
/// 음수를 0으로 자르면 **채널 비율이 깨져 색상이 틀어진다.** 하이라이트의 마젠타와 같은
/// 원리이며, 이쪽은 밝은 영역이 아니라 **선명한 색**에서 나타난다 — 꽃이나 조명처럼.
///
/// 실측에서 Leica SL2의 5.85%, Nikon Z 8의 1.22% 픽셀이 영향을 받았고 최대 차이가
/// 36~59계조였다.
///
/// ## 기대값을 손으로 계산한다
///
/// 입력 `(0.2, 0.8, 0.4)`에 행렬 `R = 1.5r − 0.5g`를 적용하면 `R = −0.1`이 된다.
/// 휘도는 `0.2126(−0.1) + 0.7152(0.8) + 0.0722(0.4) = 0.5798`이고, 최소 채널을
/// 정확히 0으로 만드는 혼합 비율은 `0.1 / (0.5798 + 0.1) = 0.1471`이다. 따라서
///
/// ```text
/// R = −0.1 + 0.1471(0.5798 + 0.1) = 0.0000
/// G =  0.8 + 0.1471(0.5798 − 0.8) = 0.7676
/// B =  0.4 + 0.1471(0.5798 − 0.4) = 0.4264
/// ```
///
/// 잘라냈다면 `(0, 0.8, 0.4)`가 되므로 G와 B에서 구분된다.
#[test]
fn out_of_gamut_colors_are_compressed_not_clipped() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16u32;
    let h = 16u32;
    // 데모자이킹을 거치지 않는 3채널 입력을 쓴다. 모자이크를 통해 정확한 RGB를
    // 만들어 넣기는 어렵지만, 색역 처리는 데모자이킹과 무관하다.
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&[200u16, 800, 400]);
    }

    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 1000);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;
    // R 행에 음수를 넣어 색역 밖으로 보낸다. 실제 카메라 행렬이 이런 형태다.
    metadata.color.rgb_from_camera = [
        1.5, -0.5, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0,
    ];

    let f = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let out = pipeline
        .render_tile(
            ctx,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("현상");

    let i = ((8 * w + 8) * 4) as usize;
    assert_close(out[i], expected_byte(0.0), 2, "적색 (0으로 압축)");
    assert_close(
        out[i + 1],
        expected_byte(0.7676),
        2,
        "녹색 (회색 쪽으로 당겨짐)",
    );
    assert_close(
        out[i + 2],
        expected_byte(0.4264),
        2,
        "청색 (회색 쪽으로 당겨짐)",
    );

    // 잘라내기였다면 녹색이 0.8, 청색이 0.4였을 것이다. 구분되는지 확인한다.
    assert!(
        out[i + 1] < expected_byte(0.8) - 2,
        "녹색이 잘라내기 값(0.8)과 구분되어야 한다: {} vs {}",
        out[i + 1],
        expected_byte(0.8)
    );
    assert!(
        out[i + 2] > expected_byte(0.4) + 2,
        "청색이 잘라내기 값(0.4)과 구분되어야 한다: {} vs {}",
        out[i + 2],
        expected_byte(0.4)
    );
}

/// 출력 색공간(G3): sRGB 결과를 선형으로 되돌려 목표 원색 행렬과 전달 함수를 적용한 값이
/// P3·Adobe RGB 렌더와 같아야 한다. sRGB 밖의 색(순수 적색 쪽)은 목표 공간 안이면 잘리지 않는다.
#[test]
fn output_space_converts_primaries_before_gamut_fit() {
    use photo_core::output_space::OutputSpace;
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);
    let (w, h) = (8u32, 8u32);
    let data = [800u16, 100, 100].repeat((w * h) as usize);
    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), 1000);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;
    metadata.color.rgb_from_camera = [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0,
    ];
    let f = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let render = |space| {
        pipeline
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    output_space: space,
                    ..DevelopParams::default()
                },
                tile,
            )
            .expect("현상")
    };
    let srgb = render(OutputSpace::Srgb);
    let i = ((4 * w + 4) * 4) as usize;
    let decode = |b: u8| {
        let v = b as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let linear = [0, 1, 2].map(|c| decode(srgb[i + c]));
    for space in [OutputSpace::DisplayP3, OutputSpace::AdobeRgb] {
        let out = render(space);
        let m = space.from_srgb();
        for c in 0..3 {
            let target: f64 = (0..3).map(|k| m[c][k] * linear[k]).sum();
            let expected = (space.encode(target) * 255.0).round() as u8;
            assert_close(out[i + c], expected, 3, &format!("{space:?} 채널 {c}"));
        }
        assert_ne!(&out[i..i + 3], &srgb[i..i + 3], "{space:?}");
    }
}

/// 사본 없이 올린 4채널 센서에서, **행 중간에서 시작하는 타일**이 올바른 픽셀을
/// 읽어야 한다.
///
/// 무복사 업로드는 원본 버퍼의 부분 사각형을 `offset`과 `bytes_per_row`로 가리킨다.
/// 잘라 담은 사본을 올릴 때와 달리 두 값 중 하나만 틀려도 이미지가 밀리거나
/// 기울어진다 — 그런데도 오류는 나지 않고 **그럴듯하게 틀린** 그림이 나온다.
///
/// 그래서 화소마다 자기 좌표를 값으로 갖게 만든다. 적색은 x에만, 녹색은 y에만
/// 의존하므로, 가로로 밀리면 적색이 틀리고 세로로 기울어지면 녹색이 틀린다.
/// 어느 쪽이 깨졌는지까지 구분된다.
#[test]
fn zero_copy_tile_reads_correct_pixels_at_nonzero_origin() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 48u32;
    let h = 48u32;
    let white = 1000u32;

    // R = 40 + 20x, G = 40 + 10y, B = 500. 계수를 달리해 x·y 혼동도 잡는다.
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            data.extend_from_slice(&[
                (40 + 20 * x) as u16,
                (40 + 10 * y) as u16,
                500,
                0, // LibRaw의 4번째 성분처럼 쓰이지 않는 자리
            ]);
        }
    }

    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;

    // stride가 타일 폭보다 넓다 — 이것이 bytes_per_row가 필요한 이유다.
    let frame = RawFrame::new_interleaved(metadata, data, w * 4, 4).expect("4채널 프레임");

    // 타일을 (20, 12)에서 시작한다. HALO를 빼도 센서 원점이 아니므로 offset이
    // 실제로 쓰인다. x와 y를 **다르게** 잡는 것이 중요하다 — 같게 두면 두 값을
    // 맞바꾼 계산 오류가 같은 결과를 내 그대로 통과한다.
    let tile = Tile {
        x: 20,
        y: 12,
        width: 16,
        height: 16,
    };

    let out = pipeline
        .render_tile(
            ctx,
            &frame,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("현상");

    // 타일 안의 여러 지점을 본다. 한 점만 보면 상수 오프셋 오류를 놓친다.
    for (ox, oy) in [(0u32, 0u32), (7, 3), (15, 15)] {
        let sx = tile.x + ox;
        let sy = tile.y + oy;
        let expect_r = (40 + 20 * sx) as f32 / white as f32;
        let expect_g = (40 + 10 * sy) as f32 / white as f32;

        let base = ((oy * tile.width + ox) * 4) as usize;
        assert_close(
            out[base],
            expected_byte(expect_r),
            2,
            &format!("({ox},{oy}) 적색 — 가로로 밀렸다면 여기가 틀린다"),
        );
        assert_close(
            out[base + 1],
            expected_byte(expect_g),
            2,
            &format!("({ox},{oy}) 녹색 — 세로로 기울어졌다면 여기가 틀린다"),
        );
        assert_close(out[base + 2], expected_byte(0.5), 2, "청색(상수)");
    }
}

/// Fujifilm X-Trans의 6x6 배치.
///
/// 실측값이다 — X-T50에서 `raw_dump`으로 확인했다. 이 배치의 성질이 전용 경로 설계의
/// 근거이므로 테스트가 그것을 고정한다.
fn xtrans_pattern() -> CfaPattern {
    const ROWS: [&str; 6] = ["GGRGGB", "GGBGGR", "BRGRBG", "GGBGGR", "GGRGGB", "RBGBRG"];
    let mut cells = [CfaColor::Green; 36];
    for (r, row) in ROWS.iter().enumerate() {
        for (c, ch) in row.chars().enumerate() {
            cells[r * 6 + c] = match ch {
                'R' => CfaColor::Red,
                'B' => CfaColor::Blue,
                _ => CfaColor::Green,
            };
        }
    }
    CfaPattern::XTrans(cells)
}

/// X-Trans 전용 경로의 전제 두 가지를 배치에서 직접 확인한다.
///
/// 설계가 이 성질에 기대고 있다. 다른 배치가 들어오면 셰이더의 가정이 깨지므로
/// **셰이더를 실행하지 않고도** 검증되어야 한다.
///
/// 1. 비녹색 자리는 한 축에만 ±1 녹색이 있다 — 방향을 고를 수 없고 패턴이 강제한다
/// 2. 그 축을 따라 −2, −1, +1, +2가 모두 녹색이다 — 라그랑주 4탭이 성립한다
#[test]
fn xtrans_layout_forces_exactly_one_green_axis() {
    let CfaPattern::XTrans(cells) = xtrans_pattern() else {
        panic!("X-Trans 배치여야 한다");
    };
    let at = |r: i32, c: i32| cells[(r.rem_euclid(6) * 6 + c.rem_euclid(6)) as usize];
    let is_green = |r: i32, c: i32| at(r, c) == CfaColor::Green;

    let mut non_green = 0;
    let mut horizontal = 0;
    for r in 0..6i32 {
        for c in 0..6i32 {
            if is_green(r, c) {
                continue;
            }
            non_green += 1;

            let h = is_green(r, c - 1) && is_green(r, c + 1);
            let v = is_green(r - 1, c) && is_green(r + 1, c);
            assert!(h || v, "({r},{c})에 ±1 녹색 축이 없다");
            assert!(
                !(h && v),
                "({r},{c})에 축이 둘 있다 — 베이어식 방향 선택이 성립한다는 뜻"
            );

            if h {
                horizontal += 1;
            }
            // 강제된 축을 따라 네 표본이 모두 녹색이어야 라그랑주 4탭이 성립한다.
            let (dr, dc) = if h { (0, 1) } else { (1, 0) };
            for d in [-2, -1, 1, 2] {
                assert!(
                    is_green(r + dr * d, c + dc * d),
                    "({r},{c})의 강제 축 {d} 위치가 녹색이 아니다"
                );
            }
        }
    }
    assert_eq!(non_green, 16, "6x6에 비녹색이 16칸이어야 한다");
    assert_eq!(horizontal, 8, "가로 강제와 세로 강제가 같은 수여야 한다");
}

/// 색차 창(다이아몬드 반경 2)에 어느 위치에서나 적색과 청색이 들어 있어야 한다.
///
/// 없으면 그 화소의 색차를 0으로 두게 되어 채도가 빠진다. 3x3으로 줄이면 최소 1개로
/// 떨어져 잡음에 흔들리는데, 다이아몬드 13자리는 최소 2개를 보장한다.
#[test]
fn xtrans_color_difference_window_always_has_red_and_blue() {
    let CfaPattern::XTrans(cells) = xtrans_pattern() else {
        panic!("X-Trans 배치여야 한다");
    };
    let at = |r: i32, c: i32| cells[(r.rem_euclid(6) * 6 + c.rem_euclid(6)) as usize];

    let mut worst_red = usize::MAX;
    let mut worst_blue = usize::MAX;
    for r in 0..6i32 {
        for c in 0..6i32 {
            let mut red = 0;
            let mut blue = 0;
            for dr in -2..=2i32 {
                let span = 2 - dr.abs();
                for dc in -span..=span {
                    match at(r + dr, c + dc) {
                        CfaColor::Red => red += 1,
                        CfaColor::Blue => blue += 1,
                        _ => {}
                    }
                }
            }
            worst_red = worst_red.min(red);
            worst_blue = worst_blue.min(blue);
        }
    }
    assert!(worst_red >= 2, "최악의 위치에서 적색이 {worst_red}개뿐이다");
    assert!(
        worst_blue >= 2,
        "최악의 위치에서 청색이 {worst_blue}개뿐이다"
    );
}

/// X-Trans 전용 경로가 1차원 무늬를 복원해야 한다.
///
/// 강제 축을 따라 −2, −1, +1, +2의 녹색으로 라그랑주 4탭 보간을 한다. 세로로 일정하고
/// 가로로만 변하는 무늬라면 그 보간이 원래 값을 되살려야 한다 — 거리 가중 평균은
/// 이것을 흐린다.
#[test]
fn xtrans_reconstructs_one_dimensional_pattern() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 48u32;
    let h = 48u32;
    let white = 1000u32;

    // 세로로 일정하고 가로로만 변하는 사인파. 주기를 **6**으로 둔다.
    //
    // 주기가 이 값이어야 4탭과 2탭이 갈린다. 0.167 cyc/px에서 라그랑주 4탭의 응답은
    // 0.833이고 2탭 평균은 0.500이다 — 진폭의 3분의 1이 차이 난다. 주기 12로 두면
    // 2탭도 0.866을 내므로 4탭을 검증하지 못한다(실제로 외곽 계수를 0으로 만들어도
    // 통과했다).
    let value_at = |x: u32| -> u16 {
        let phase = (x % 6) as f32 / 6.0 * std::f32::consts::TAU;
        (500.0 + 300.0 * phase.sin()) as u16
    };
    let mut data = Vec::with_capacity((w * h) as usize);
    for _ in 0..h {
        for x in 0..w {
            data.push(value_at(x));
        }
    }

    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = xtrans_pattern();

    let frame = RawFrame::new(metadata, data, w).expect("X-Trans 프레임");
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    let out = pipeline
        .render_tile(
            ctx,
            &frame,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("현상");

    // 가장자리를 피해 안쪽만 본다. 되접기 경계는 별개의 문제다.
    let mut worst = 0.0f32;
    for y in 8..h - 8 {
        for x in 8..w - 8 {
            let expected = value_at(x) as f32 / white as f32;
            let base = ((y * w + x) * 4) as usize;
            // 무채색 무늬이므로 세 채널이 모두 같은 값이어야 한다.
            for channel in 0..3usize {
                let got = out[base + channel] as f32;
                let want = expected_byte(expected) as f32;
                worst = worst.max((got - want).abs());
            }
        }
    }
    // 라그랑주 4탭이면 최대 오차가 19이고, 외곽 계수를 0으로 만들어 2탭으로
    // 퇴화시키면 30이다. 상한을 그 사이인 24로 잡아 4탭이 실제로 걸려 있는지 지킨다.
    assert!(
        worst <= 24.0,
        "주기 6 사인파 최대 오차 {worst} — 2탭으로 퇴화했다"
    );
}

/// 무채색 입력은 X-Trans에서도 무채색으로 나와야 한다.
///
/// 색차 보간과 채도 감쇠가 함께 걸리는 경로이므로, 어느 쪽이 틀려도 색이 생긴다.
#[test]
fn xtrans_uniform_sensor_stays_neutral() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 36u32;
    let h = 36u32;
    let white = 1000u32;
    let data = vec![500u16; (w * h) as usize];

    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = xtrans_pattern();

    let frame = RawFrame::new(metadata, data, w).expect("X-Trans 프레임");
    let out = pipeline
        .render_tile(
            ctx,
            &frame,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .expect("현상");

    for y in 4..h - 4 {
        for x in 4..w - 4 {
            let base = ((y * w + x) * 4) as usize;
            let (r, g, b) = (out[base], out[base + 1], out[base + 2]);
            assert!(
                r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1,
                "({x},{y})에 색이 생겼다: {r},{g},{b}"
            );
            assert_close(g, expected_byte(0.5), 2, "밝기");
        }
    }
}

/// 나이키스트 교대 무늬에서는 **색을 만들지 않고** 무채색으로 무너져야 한다.
///
/// CFA가 담지 못한 정보는 복원할 수 없다. 그때 없는 색을 만들어내면 사람 눈에 가장
/// 거슬리는 인공물이 된다. 셰이더는 복원된 녹색 평면의 교대 진동을 재서 채도를
/// 줄인다 — 이 테스트가 그 장치의 존재를 고정한다.
#[test]
fn xtrans_nyquist_pattern_collapses_toward_neutral() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 36u32;
    let h = 36u32;
    let white = 1000u32;

    // 주기 2 체커보드 — 복원이 불가능한 영역이다.
    let mut data = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            data.push(if (x + y) % 2 == 0 { 900u16 } else { 100 });
        }
    }

    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = xtrans_pattern();

    let frame = RawFrame::new(metadata, data, w).expect("X-Trans 프레임");
    let out = pipeline
        .render_tile(
            ctx,
            &frame,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                scale: 1,

                highlight_headroom: 1.0,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .expect("현상");

    // 채널 간 차이의 **평균**을 본다. 최댓값이 아니라 평균인 이유가 있다 — 감쇠는
    // 판별식이 반응하는 화소에서만 걸리므로 최악의 한 점은 거의 그대로다(실측
    // 154 → 145). 넓게 퍼진 위색이 줄어드는 것이 이 장치가 실제로 하는 일이며,
    // 화질 하네스에서도 평균이 75.3에서 32.2로 줄었다.
    let mut total = 0u64;
    let mut count = 0u64;
    for y in 6..h - 6 {
        for x in 6..w - 6 {
            let base = ((y * w + x) * 4) as usize;
            let (r, g, b) = (out[base], out[base + 1], out[base + 2]);
            total += u64::from(r.max(g).max(b) - r.min(g).min(b));
            count += 1;
        }
    }
    let mean = total as f64 / count as f64;

    // 감쇠를 끄면(한계를 1000으로 두고 확인) 평균 차이가 144.9이고, 켜면 60.4다 —
    // 58% 줄어든다. 상한을 그 사이인 90으로 잡아 **장치가 걸려 있다는 사실**을
    // 지킨다. 60에 붙여 잡으면 무관한 개선에도 깨지고, 145에 붙이면 장치가 빠져도
    // 통과한다.
    //
    // 위색을 0으로 만드는 것은 이 항목의 목표가 아니다 — 그것은 별도 항목이며,
    // 색차 분산으로 시도했다가 실제 색 경계가 무너져 되돌린 기록이 셰이더에 있다.
    assert!(
        mean < 90.0,
        "나이키스트에서 평균 채널 차이 {mean:.1} — 색 감쇠가 동작하지 않는다"
    );
}

/// 하이라이트 여유 1.0은 **한 비트도** 바꾸지 않아야 한다.
///
/// `f(y) = y(1 + y/H²)/(1 + y)`에서 `H = 1`이면 `f(y) = y(1+y)/(1+y) = y`로 대수적으로
/// 정확히 항등이다. 근사가 아니므로 결과가 완전히 같아야 한다.
///
/// 이것이 기본값을 안전하게 만드는 근거다. 여유를 넣으면서 모든 사진의 룩이 바뀌면
/// 화질·색 하네스의 기준선이 전부 무효가 된다.
///
/// 셰이더의 조기 반환(`headroom <= 1.0`)을 없애도 이 테스트는 통과한다 — 대수적
/// 항등이 부동소수에서도 성립한다. 조기 반환은 계산을 아끼는 것이고 정확성을
/// 책임지는 것이 아니다.
#[test]
fn neutral_headroom_changes_nothing() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 32u32;
    let h = 32u32;
    let white = 1000u32;
    // 화이트 레벨에 닿는 값까지 포함한다 — 여유가 걸린다면 여기서 티가 난다.
    let data: Vec<u16> = (0..(w * h))
        .map(|i| ((i * 997) % (white + 1)) as u16)
        .collect();

    let frame = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), white);
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let base = DevelopParams {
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
        highlight_headroom: 1.0,
        scale: 1,
        hsl: [[0.0; 3]; 6],
        black_point: 0.0,
        white_point: 1.0,
    };

    let a = pipeline.render_tile(ctx, &frame, base, tile).expect("현상");
    // 명시적으로 1.0을 준 경우와 0.5(클램프되어 1.0)를 준 경우가 모두 같아야 한다.
    for headroom in [1.0f32, 0.5, 0.0, -2.0] {
        let b = pipeline
            .render_tile(
                ctx,
                &frame,
                DevelopParams {
                    lens: Default::default(),
                    denoise: Default::default(),
                    sharpen: Default::default(),
                    highlight_headroom: headroom,
                    ..base
                },
                tile,
            )
            .expect("현상");
        assert_eq!(a, b, "여유 {headroom}에서 결과가 바뀌었다");
    }
}

/// 하이라이트 여유는 **색상을 유지**해야 한다.
///
/// 휘도에만 걸고 RGB를 비례로 조정하므로 채널 비율이 보존된다. 채널마다 따로 걸면
/// 비율이 바뀌어 색상이 틀어진다 — `fit_to_gamut`이 고친 것과 같은 종류의 실수다.
#[test]
fn headroom_preserves_channel_ratios() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16u32;
    let h = 16u32;
    let white = 1000u32;

    // 채널이 분리된 유채색 입력. 비율 (900, 600, 300) = 3 : 2 : 1이다.
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&[900u16, 600, 300]);
    }

    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;
    let frame = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");

    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let params = |headroom: f32| DevelopParams {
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
        highlight_headroom: headroom,
        scale: 1,
        hsl: [[0.0; 3]; 6],
        black_point: 0.0,
        white_point: 1.0,
    };

    // 여유를 넣으면 전체가 어두워지지만 **비율은 유지되어야** 한다.
    let base = pipeline
        .render_tile(ctx, &frame, params(1.0), tile)
        .expect("현상");
    let rolled = pipeline
        .render_tile(ctx, &frame, params(2.0), tile)
        .expect("현상");

    let center = ((8 * w + 8) * 4) as usize;
    // 선형으로 되돌려 비율을 본다. sRGB 감마가 걸린 값끼리 나누면 의미가 없다.
    let lin = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let ratio = |out: &[u8]| {
        let g = lin(out[center + 1]);
        (lin(out[center]) / g, lin(out[center + 2]) / g)
    };
    let (rg_a, bg_a) = ratio(&base);
    let (rg_b, bg_b) = ratio(&rolled);

    assert!(
        (rg_a - rg_b).abs() < 0.02,
        "적/녹 비율이 바뀌었다: {rg_a} → {rg_b}"
    );
    assert!(
        (bg_a - bg_b).abs() < 0.02,
        "청/녹 비율이 바뀌었다: {bg_a} → {bg_b}"
    );

    // 여유가 실제로 걸렸는지 확인한다. 걸리지 않았다면 위 검사가 무의미하다.
    assert!(
        rolled[center + 1] < base[center + 1],
        "여유 2.0에서 어두워져야 한다: {} → {}",
        base[center + 1],
        rolled[center + 1]
    );
}

/// 하이라이트 여유는 계조를 뒤집지 않아야 한다.
///
/// 확장 Reinhard는 단조 증가이지만, 휘도 기반 비례 조정과 8비트 양자화가 끼면
/// 실행으로 확인하는 편이 안전하다.
#[test]
fn headroom_never_inverts_tonal_order() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 64u32;
    let h = 4u32;
    let white = 1000u32;
    // 가로로 단조 증가하는 무채색 램프.
    let mut data = Vec::with_capacity((w * h) as usize);
    for _ in 0..h {
        for x in 0..w {
            data.push((x * white / (w - 1)) as u16);
        }
    }

    let frame = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), white);
    for headroom in [1.0f32, 1.2, 1.41, 2.0, 4.0] {
        let out = pipeline
            .render_tile(
                ctx,
                &frame,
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
                    exposure_ev: 0.0,
                    contrast: 1.0,
                    shadows: 0.0,
                    highlights: 0.0,
                    highlight_headroom: headroom,
                    scale: 1,
                    hsl: [[0.0; 3]; 6],
                    black_point: 0.0,
                    white_point: 1.0,
                },
                Tile {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                },
            )
            .expect("현상");

        let y = 2u32;
        for x in 1..w {
            let prev = out[((y * w + x - 1) * 4 + 1) as usize];
            let cur = out[((y * w + x) * 4 + 1) as usize];
            assert!(
                cur >= prev,
                "여유 {headroom}, x={x}에서 계조가 뒤집혔다: {prev} → {cur}"
            );
        }
    }
}

/// 톤 단계는 **유채색의 채널 비율**을 유지해야 한다.
///
/// 기존 테스트들은 `r == g == b`인 입력이 무채색으로 남는 것을 확인한다. 그것은 필요
/// 조건이지만 충분하지 않다 — 무채색은 어떤 per-channel 곡선을 걸어도 무채색으로
/// 남는다. 유채색에서 비율이 유지되는지가 실제 성질이다.
///
/// ## 왜 이 성질이 중요한가
///
/// 이것이 **작업 색공간이 필요하지 않다는 근거**다(roadmap_02 B3). 톤 단계가
/// `rgb * g(Y(rgb))` 형태이면, 원색 집합을 바꾸는 선형 변환 `M`에 대해
///
/// ```text
///   M · (w · g(Y_W(w))) = (M · w) · g(Y(M · w))
/// ```
///
/// 가 성립한다. `g`가 스칼라이고 휘도 `Y`는 물리량이라 원색 집합에 불변이기 때문이다.
/// 즉 넓은 작업 색공간을 끼워도 결과가 **수학적으로 같다.**
///
/// 이 성질이 깨지는 순간(per-channel 곡선, HSL, 컬러 그레이딩) 작업 색공간이 실제로
/// 필요해진다. 그래서 이 테스트는 **B3을 다시 열어야 하는 시점을 알려 주는 경보**다.
#[test]
fn tone_stage_preserves_chromatic_channel_ratios() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16u32;
    let h = 16u32;
    let white = 1000u32;

    // 유채색 입력. 색역 안에 머무르는 수준으로 잡아 색역 맞춤이 끼지 않게 한다.
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&[700u16, 400, 200]);
    }
    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;
    let frame = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");

    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let lin = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let center = ((8 * w + 8) * 4) as usize;
    let ratios = |out: &[u8]| {
        let g = lin(out[center + 1]);
        (lin(out[center]) / g, lin(out[center + 2]) / g)
    };

    let base = pipeline
        .render_tile(
            ctx,
            &frame,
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
                exposure_ev: 0.0,
                contrast: 1.0,
                shadows: 0.0,
                highlights: 0.0,
                highlight_headroom: 1.0,
                scale: 1,
                hsl: [[0.0; 3]; 6],
                black_point: 0.0,
                white_point: 1.0,
            },
            tile,
        )
        .expect("현상");
    let (rg0, bg0) = ratios(&base);
    // 입력 비율은 700:400:200 = 1.75 : 1 : 0.5다. 항등 행렬이므로 그대로 나와야 한다.
    assert!((rg0 - 1.75).abs() < 0.02, "기준 적/녹 비율 {rg0}");
    assert!((bg0 - 0.5).abs() < 0.02, "기준 청/녹 비율 {bg0}");

    // 대비·섀도·하이라이트를 각각 크게 흔들어도 비율이 유지되어야 한다.
    for (contrast, shadows, highlights) in [
        (1.5f32, 0.0f32, 0.0f32),
        (0.5, 0.0, 0.0),
        (1.0, 1.0, 0.0),
        (1.0, 0.0, -1.0),
        (1.8, -0.7, 0.7),
    ] {
        let out = pipeline
            .render_tile(
                ctx,
                &frame,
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
                    exposure_ev: 0.0,
                    contrast,
                    shadows,
                    highlights,
                    highlight_headroom: 1.0,
                    scale: 1,
                    hsl: [[0.0; 3]; 6],
                    black_point: 0.0,
                    white_point: 1.0,
                },
                tile,
            )
            .expect("현상");
        let (rg, bg) = ratios(&out);
        assert!(
            (rg - rg0).abs() < 0.03,
            "대비 {contrast} 섀도 {shadows} 하이라이트 {highlights}: 적/녹 비율이 {rg0} → {rg}"
        );
        assert!(
            (bg - bg0).abs() < 0.03,
            "대비 {contrast} 섀도 {shadows} 하이라이트 {highlights}: 청/녹 비율이 {bg0} → {bg}"
        );
        // 톤이 실제로 걸렸는지 확인한다. 아무 변화가 없으면 위 검사가 무의미하다.
        if (contrast - 1.0).abs() > 1e-6 || shadows != 0.0 || highlights != 0.0 {
            assert_ne!(
                out[center + 1],
                base[center + 1],
                "톤이 밝기를 바꾸지 않았다 — 검사가 무의미하다"
            );
        }
    }
}

/// 색상 밴드 조절이 모두 0이면 **한 비트도** 바꾸지 않아야 한다.
///
/// 색상 회전을 Cb·Cr 평면의 회전으로, 채도를 그 벡터의 배율로 잡았기 때문에 0에서
/// 정확히 항등 행렬이 된다. RGB→HSL→RGB 왕복이었다면 부동소수 오차가 남았을 것이다.
///
/// 셰이더는 그 위에 `hsl_active == 0`이면 즉시 돌아가는 경로를 두어 화소마다 여섯
/// 밴드를 도는 비용도 없앤다.
#[test]
fn neutral_hsl_changes_nothing() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 32u32;
    let h = 32u32;
    let white = 1000u32;
    let data: Vec<u16> = (0..(w * h))
        .map(|i| ((i * 997) % (white + 1)) as u16)
        .collect();
    let frame = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), white);
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let base = DevelopParams {
        lens: Default::default(),
        denoise: Default::default(),
        sharpen: Default::default(),
        hsl: [[0.0; 3]; 6],
        ..DevelopParams::default()
    };

    let a = pipeline.render_tile(ctx, &frame, base, tile).expect("현상");
    // NaN이 섞여 들어와도 0으로 취급되어 결과가 같아야 한다.
    let with_nan = DevelopParams {
        lens: Default::default(),
        denoise: Default::default(),
        sharpen: Default::default(),
        hsl: [[f32::NAN, 0.0, 0.0]; 6],
        ..base
    };
    let b = pipeline
        .render_tile(ctx, &frame, with_nan, tile)
        .expect("현상");
    assert_eq!(a, b, "NaN이 결과를 바꿨다");
}

/// 채도 조절은 **휘도를 유지하면서** 색만 진하게/옅게 해야 한다.
#[test]
fn hsl_saturation_scales_chroma_and_keeps_luminance() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16u32;
    let h = 16u32;
    let white = 1000u32;
    // 유채색 입력. 색역 안에 머무르게 잡아 색역 맞춤이 끼지 않게 한다.
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&[600u16, 400, 250]);
    }
    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;
    let f = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let center = ((8 * w + 8) * 4) as usize;

    let lin = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    // 휘도와 채도(Cb·Cr 벡터의 길이)를 잰다.
    let measure = |out: &[u8]| {
        let (r, g, b) = (lin(out[center]), lin(out[center + 1]), lin(out[center + 2]));
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let cb = (b - y) / 1.8556;
        let cr = (r - y) / 1.5748;
        (y, (cb * cb + cr * cr).sqrt())
    };
    let render = |sat: f32| {
        pipeline
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    lens: Default::default(),
                    denoise: Default::default(),
                    sharpen: Default::default(),
                    hsl: [[0.0, sat, 0.0]; 6],
                    ..DevelopParams::default()
                },
                tile,
            )
            .expect("현상")
    };

    let (y0, c0) = measure(&render(0.0));
    let (y_up, c_up) = measure(&render(0.5));
    let (y_dn, c_dn) = measure(&render(-0.8));

    assert!(c_up > c0 * 1.3, "채도가 오르지 않았다: {c0} → {c_up}");
    assert!(c_dn < c0 * 0.4, "채도가 내리지 않았다: {c0} → {c_dn}");
    // 휘도는 유지되어야 한다. 8비트 양자화 때문에 완전히 같지는 않다.
    assert!(
        (y_up - y0).abs() < 0.01 && (y_dn - y0).abs() < 0.01,
        "휘도가 움직였다: {y0} → {y_up} / {y_dn}"
    );
}

/// 채도를 −1로 내리면 무채색이 되어야 한다.
#[test]
fn hsl_saturation_minus_one_makes_neutral() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16u32;
    let h = 16u32;
    let white = 1000u32;
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&[700u16, 400, 200]);
    }
    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;
    let f = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");

    let out = pipeline
        .render_tile(
            ctx,
            &f,
            DevelopParams {
                lens: Default::default(),
                denoise: Default::default(),
                sharpen: Default::default(),
                hsl: [[0.0, -1.0, 0.0]; 6],
                ..DevelopParams::default()
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .expect("현상");
    let center = ((8 * w + 8) * 4) as usize;
    let (r, g, b) = (out[center], out[center + 1], out[center + 2]);
    assert!(
        r.abs_diff(g) <= 2 && g.abs_diff(b) <= 2,
        "무채색이 되지 않았다: {r},{g},{b}"
    );
}

/// 무채색 화소는 어떤 색상 조절에도 움직이지 않아야 한다.
///
/// 채도가 0이면 색상이 정의되지 않는다. 그런 화소에 회전을 걸면 수치 잡음이 색으로
/// 증폭된다 — 회색 하늘에 색 얼룩이 생기는 종류의 결함이다.
#[test]
fn hsl_leaves_achromatic_pixels_alone() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16u32;
    let h = 16u32;
    let white = 1000u32;
    // 세 채널이 정확히 같은 무채색.
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&[500u16, 500, 500]);
    }
    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;
    let f = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    let base = pipeline
        .render_tile(ctx, &f, DevelopParams::default(), tile)
        .expect("현상");
    // 색상 회전과 채도를 크게 걸어도 무채색은 그대로여야 한다.
    let moved = pipeline
        .render_tile(
            ctx,
            &f,
            DevelopParams {
                lens: Default::default(),
                denoise: Default::default(),
                sharpen: Default::default(),
                hsl: [[0.25, 1.0, 0.0]; 6],
                ..DevelopParams::default()
            },
            tile,
        )
        .expect("현상");
    assert_eq!(base, moved, "무채색 화소가 색상 조절에 움직였다");
}

/// 여섯 밴드에 **같은 값**을 주면 색상과 무관하게 같은 배율이 걸려야 한다.
///
/// 이것이 밴드 가중치가 **합이 1인 분할**임을 확인하는 방법이다. 폭이나 간격이
/// 어긋나면 밴드 사이에서 가중치 합이 1보다 작거나 커져, 같은 값을 주었는데도
/// 색상에 따라 효과가 달라진다 — 무지개 띠 같은 인공물로 나타난다.
#[test]
fn hsl_uniform_bands_apply_evenly_across_hues() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 64u32;
    let h = 8u32;
    let white = 1000u32;

    // 가로로 색상이 한 바퀴 도는 띠. 채도와 밝기는 일정하게 둔다.
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..h {
        for x in 0..w {
            let hue = x as f32 / w as f32 * std::f32::consts::TAU;
            // 중심 0.5, 진폭 0.25로 세 채널을 120도씩 어긋나게 흔든다.
            let ch = |phase: f32| ((0.5 + 0.25 * (hue + phase).sin()) * white as f32) as u16;
            data.extend_from_slice(&[
                ch(0.0),
                ch(std::f32::consts::TAU / 3.0),
                ch(2.0 * std::f32::consts::TAU / 3.0),
            ]);
        }
    }
    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;
    let f = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    let render = |hsl: [[f32; 3]; 6]| {
        pipeline
            .render_tile(
                ctx,
                &f,
                DevelopParams {
                    lens: Default::default(),
                    denoise: Default::default(),
                    sharpen: Default::default(),
                    hsl,
                    ..DevelopParams::default()
                },
                tile,
            )
            .expect("현상")
    };

    let base = render([[0.0; 3]; 6]);
    let boosted = render([[0.0, 0.4, 0.0]; 6]);

    let lin = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    // 색상마다 채도 배율을 재고, 그 배율이 색상에 따라 흔들리지 않는지 본다.
    let y = 4u32;
    let mut ratios = Vec::new();
    for x in 0..w {
        let i = ((y * w + x) * 4) as usize;
        let chroma = |out: &[u8]| {
            let (r, g, b) = (lin(out[i]), lin(out[i + 1]), lin(out[i + 2]));
            let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let cb = (b - l) / 1.8556;
            let cr = (r - l) / 1.5748;
            (cb * cb + cr * cr).sqrt()
        };
        let c0 = chroma(&base);
        if c0 < 0.02 {
            continue; // 무채색에 가까운 지점은 배율이 불안정하다
        }
        ratios.push(chroma(&boosted) / c0);
    }

    assert!(ratios.len() > 40, "표본이 부족하다: {}", ratios.len());
    let min = ratios.iter().cloned().fold(f32::INFINITY, f32::min);
    let max = ratios.iter().cloned().fold(0.0f32, f32::max);
    // 가중치 합이 1이면 배율이 어디서나 1.4다. 8비트 양자화만큼의 흔들림은 허용한다.
    assert!(
        (max - min) < 0.12,
        "색상에 따라 채도 배율이 달라진다 (가중치 합이 1이 아니다): {min} ~ {max}"
    );
    assert!(
        min > 1.25 && max < 1.55,
        "배율이 의도(1.4)와 다르다: {min} ~ {max}"
    );
}

/// 블랙·화이트 포인트가 중립(0, 1)이면 **한 비트도** 바꾸지 않아야 한다.
///
/// `(y − 0) / (1 − 0) = y`로 대수적으로 항등이다. 나눗셈이 1로 나누는 것이 되므로
/// 근사가 아니다.
#[test]
fn neutral_levels_change_nothing() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 32u32;
    let h = 32u32;
    let white = 1000u32;
    let data: Vec<u16> = (0..(w * h))
        .map(|i| ((i * 997) % (white + 1)) as u16)
        .collect();
    let frame = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), white);
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };

    let a = pipeline
        .render_tile(ctx, &frame, DevelopParams::default(), tile)
        .expect("현상");
    let b = pipeline
        .render_tile(
            ctx,
            &frame,
            DevelopParams {
                lens: Default::default(),
                denoise: Default::default(),
                sharpen: Default::default(),
                black_point: 0.0,
                white_point: 1.0,
                ..DevelopParams::default()
            },
            tile,
        )
        .expect("현상");
    assert_eq!(a, b);
}

/// 블랙 포인트보다 어두운 것은 **검정으로 잘려야** 한다.
///
/// 색역 맞춤이 색상을 유지하려고 회색을 섞어 되살리면 잘라내려던 의도와 반대가 된다.
/// 그래서 레벨 단계에서 0으로 눌러 둔다.
#[test]
fn black_point_clips_to_black() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 64u32;
    let h = 4u32;
    let white = 1000u32;
    // 가로로 0부터 화이트까지 오르는 무채색 램프.
    let mut data = Vec::with_capacity((w * h) as usize);
    for _ in 0..h {
        for x in 0..w {
            data.push((x * white / (w - 1)) as u16);
        }
    }
    let frame = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), white);
    let out = pipeline
        .render_tile(
            ctx,
            &frame,
            DevelopParams {
                lens: Default::default(),
                denoise: Default::default(),
                sharpen: Default::default(),
                // 선형 0.25 아래는 검정으로.
                black_point: 0.25,
                ..DevelopParams::default()
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .expect("현상");

    let y = 2u32;
    let at = |x: u32| out[((y * w + x) * 4 + 1) as usize];
    // 램프의 4분의 1 지점(선형 0.25) 아래는 모두 0이어야 한다.
    let cut = w / 4;
    for x in 0..cut.saturating_sub(1) {
        assert_eq!(at(x), 0, "x={x}에서 검정으로 잘리지 않았다: {}", at(x));
    }
    // 그 위는 살아 있어야 한다.
    assert!(at(w - 1) > 200, "밝은 쪽이 사라졌다: {}", at(w - 1));
}

/// 화이트 포인트를 낮추면 그보다 밝은 것이 **흰색으로** 가야 한다.
#[test]
fn white_point_lifts_to_white() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 64u32;
    let h = 4u32;
    let white = 1000u32;
    let mut data = Vec::with_capacity((w * h) as usize);
    for _ in 0..h {
        for x in 0..w {
            data.push((x * white / (w - 1)) as u16);
        }
    }
    let frame = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), white);
    let out = pipeline
        .render_tile(
            ctx,
            &frame,
            DevelopParams {
                lens: Default::default(),
                denoise: Default::default(),
                sharpen: Default::default(),
                white_point: 0.5,
                ..DevelopParams::default()
            },
            Tile {
                x: 0,
                y: 0,
                width: w,
                height: h,
            },
        )
        .expect("현상");
    let y = 2u32;
    let at = |x: u32| out[((y * w + x) * 4 + 1) as usize];
    // 절반 지점(선형 0.5) 위는 모두 흰색이어야 한다.
    for x in (w / 2 + 2)..w {
        assert_eq!(at(x), 255, "x={x}에서 흰색이 되지 않았다: {}", at(x));
    }
}

/// 레벨 조절이 계조를 뒤집지 않아야 한다.
#[test]
fn levels_never_invert_tonal_order() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 64u32;
    let h = 4u32;
    let white = 1000u32;
    let mut data = Vec::with_capacity((w * h) as usize);
    for _ in 0..h {
        for x in 0..w {
            data.push((x * white / (w - 1)) as u16);
        }
    }
    let frame = frame(w, h, data, BlackLevel::uniform(0, [0; 4]), white);

    for (black, white_pt) in [(0.0f32, 1.0f32), (0.2, 0.8), (0.4, 2.0), (0.0, 0.3)] {
        let out = pipeline
            .render_tile(
                ctx,
                &frame,
                DevelopParams {
                    lens: Default::default(),
                    denoise: Default::default(),
                    sharpen: Default::default(),
                    black_point: black,
                    white_point: white_pt,
                    ..DevelopParams::default()
                },
                Tile {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                },
            )
            .expect("현상");
        let y = 2u32;
        for x in 1..w {
            let prev = out[((y * w + x - 1) * 4 + 1) as usize];
            let cur = out[((y * w + x) * 4 + 1) as usize];
            assert!(
                cur >= prev,
                "블랙 {black} 화이트 {white_pt}, x={x}에서 뒤집혔다: {prev} → {cur}"
            );
        }
    }
}

/// 레벨 조절은 유채색의 채널 비율을 유지해야 한다.
///
/// 채널마다 따로 걸면 채널이 서로 다른 시점에 잘려 색상이 틀어진다.
#[test]
fn levels_preserve_channel_ratios() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);

    let w = 16u32;
    let h = 16u32;
    let white = 1000u32;
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&[700u16, 400, 200]);
    }
    let mut metadata = test_metadata(w, h, BlackLevel::uniform(0, [0; 4]), white);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.colors = 3;
    let f = RawFrame::new_interleaved(metadata, data, w * 3, 3).expect("3채널 프레임");
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let center = ((8 * w + 8) * 4) as usize;
    let lin = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let ratios = |out: &[u8]| {
        let g = lin(out[center + 1]);
        (lin(out[center]) / g, lin(out[center + 2]) / g)
    };

    let base = pipeline
        .render_tile(ctx, &f, DevelopParams::default(), tile)
        .expect("현상");
    let leveled = pipeline
        .render_tile(
            ctx,
            &f,
            DevelopParams {
                lens: Default::default(),
                denoise: Default::default(),
                sharpen: Default::default(),
                black_point: 0.05,
                white_point: 0.7,
                ..DevelopParams::default()
            },
            tile,
        )
        .expect("현상");

    let (rg0, bg0) = ratios(&base);
    let (rg1, bg1) = ratios(&leveled);
    assert!(
        (rg0 - rg1).abs() < 0.03,
        "적/녹 비율이 바뀌었다: {rg0} → {rg1}"
    );
    assert!(
        (bg0 - bg1).abs() < 0.03,
        "청/녹 비율이 바뀌었다: {bg0} → {bg1}"
    );
    assert_ne!(
        base[center + 1],
        leveled[center + 1],
        "레벨이 밝기를 바꾸지 않았다 — 검사가 무의미하다"
    );
}

/// WB 적용 완료 플래그는 실제 GPU의 RGB/베이어 양쪽에서 중복 보정을 막고 색 행렬은 유지한다.
#[test]
fn applied_white_balance_avoids_color_cast_on_gpu() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);
    for separated in [false, true] {
        for applied in [false, true] {
            let mut metadata = test_metadata(16, 16, BlackLevel::uniform(1024, [0; 4]), 17408);
            metadata.color.white_balance_applied = applied;
            metadata.color.camera_multipliers = [1692.0, 1024.0, 2622.0, 1024.0];
            // 행렬도 건너뛰는 잘못된 수정은 빨강 기대값에서 실패한다.
            metadata.color.rgb_from_camera[0] = 0.8;
            let f = if separated {
                metadata.cfa = CfaPattern::NoCfa;
                let data = [3072, 3072, 3072, 0].repeat(16 * 16);
                RawFrame::new_interleaved(metadata, data, 16 * 4, 4).unwrap()
            } else {
                RawFrame::new(metadata, vec![3072; 16 * 16], 16).unwrap()
            };
            let pixels = pipeline
                .render_tile(
                    ctx,
                    &f,
                    DevelopParams::default(),
                    Tile {
                        x: 0,
                        y: 0,
                        width: 16,
                        height: 16,
                    },
                )
                .unwrap();
            let expected = if applied {
                [0.125 * 0.8, 0.125, 0.125]
            } else {
                [
                    0.125 * (1692.0 / 1024.0) * 0.8,
                    0.125,
                    0.125 * (2622.0 / 1024.0),
                ]
            };
            for rgba in pixels.as_chunks::<4>().0 {
                for channel in 0..3 {
                    assert_close(
                        rgba[channel],
                        expected_byte(expected[channel]),
                        2,
                        "WB 적용 여부·색 행렬",
                    );
                }
                assert_eq!(rgba[3], 255);
            }
        }
    }
}

/// RGB 곡선은 CPU 정의와 일치하고 XMP 복원/끄기 뒤에도 같은 픽셀을 만든다.
#[test]
fn camera_look_gpu_matches_cpu_and_restores_neutral() {
    use photo_core::{camera_look::CameraLook, edit::EditSpec, xmp};
    let Some(ctx) = context() else {
        return;
    };
    let pipeline = pipeline(ctx);
    let mut meta = test_metadata(32, 16, BlackLevel::uniform(0, [0; 4]), 65535);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let data: Vec<u16> = (0..32 * 16)
        .flat_map(|i| {
            let v = ((i % 32) * 1600 + 1000) as u16;
            [v, v, v]
        })
        .collect();
    let frame = RawFrame::new_interleaved(meta, data, 32 * 3, 3).unwrap();
    let tile = Tile {
        x: 0,
        y: 0,
        width: 32,
        height: 16,
    };
    let look = CameraLook::new(std::array::from_fn(|i| {
        std::array::from_fn(|c| {
            ((i as f32 / 32.0).powf(0.75 + c as f32 * 0.1) * 65535.0).round() as u16
        })
    }))
    .unwrap();
    let mut spec = EditSpec::neutral();
    spec.set_camera_look(Some(look));
    let neutral = pipeline
        .render_tile(ctx, &frame, DevelopParams::default(), tile)
        .unwrap();
    let params = DevelopParams {
        lens: Default::default(),
        denoise: Default::default(),
        sharpen: Default::default(),
        camera_look: Some(look),
        ..DevelopParams::default()
    };
    let output = pipeline.render_tile(ctx, &frame, params, tile).unwrap();
    for (a, b) in neutral
        .as_chunks::<4>()
        .0
        .iter()
        .zip(output.as_chunks::<4>().0)
    {
        for c in 0..3 {
            let expected = (look.map(f32::from(a[c]) / 255.0, c) * 255.0).round();
            assert!(
                (f32::from(b[c]) - expected).abs() <= 2.0,
                "{a:?} -> {b:?}, expected {expected}"
            );
        }
    }
    let restored = xmp::from_xmp(&xmp::to_xmp(&spec)).unwrap();
    assert_eq!(
        output,
        pipeline
            .render_tile(
                ctx,
                &frame,
                DevelopParams {
                    lens: Default::default(),
                    denoise: Default::default(),
                    sharpen: Default::default(),
                    camera_look: restored.camera_look(),
                    ..DevelopParams::default()
                },
                tile
            )
            .unwrap()
    );
    assert_eq!(
        neutral,
        pipeline
            .render_tile(ctx, &frame, DevelopParams::default(), tile)
            .unwrap()
    );
}

/// 촬영 WB가 적용된 입력에도 사용자 WB는 한 번 적용되고 중립 결과는 변하지 않는다.
#[test]
fn user_wb_with_applied_capture_balance() {
    let Some(ctx) = context() else {
        return;
    };
    let pipeline = pipeline(ctx);
    let mut metadata = test_metadata(8, 8, BlackLevel::uniform(0, [0; 4]), 10000);
    metadata.cfa = CfaPattern::NoCfa;
    metadata.color.white_balance_applied = true;
    metadata.color.camera_multipliers = [3.0, 1.0, 4.0, 1.0];
    let frame = RawFrame::new(metadata, vec![1000; 8 * 8 * 3], 8 * 3).unwrap();
    let mut spec = photo_core::edit::EditSpec::neutral();
    let baseline = pipeline
        .render_tile(
            ctx,
            &frame,
            DevelopParams::from_edit(&spec, 1),
            Tile {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
        )
        .unwrap();
    spec.set_wb(1.0, 0.0);
    let warm = pipeline
        .render_tile(
            ctx,
            &frame,
            DevelopParams::from_edit(&spec, 1),
            Tile {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
        )
        .unwrap();
    assert!(baseline[0].abs_diff(baseline[2]) <= 1);
    assert!(warm[0] > baseline[0] + 15 && warm[2] + 15 < baseline[2]);
    assert!(warm[1].abs_diff(baseline[1]) <= 1);
}

/// 선형 float는 8-bit 계단 없이 센서 ramp를 유지하며 중립/톤/HSL/렌즈의 기존 픽셀과 일치한다.
#[test]
fn linear_float_precision_and_existing_output() {
    let Some(ctx) = context() else { return };
    let linear = DevelopPipeline::new_linear(ctx);
    let mut meta = test_metadata(1031, 19, BlackLevel::uniform(0, [0; 4]), 65535);
    meta.cfa = CfaPattern::Monochrome;
    meta.colors = 1;
    let frame = RawFrame::new(
        meta,
        (0..1031 * 19).map(|i| ((i % 1031) * 63) as u16).collect(),
        1031,
    )
    .unwrap();
    let tile = Tile {
        x: 0,
        y: 0,
        width: 1031,
        height: 19,
    };
    for adjusted in [false, true] {
        let mut spec = photo_core::edit::EditSpec::neutral();
        if adjusted {
            spec.set_exposure_ev(-0.3);
            spec.set_hsl_band(2, 0.05, 0.1, -0.1);
            spec.set_lens(photo_core::lens::Lens::new([0.3, 0.3, 0.7, 1.0, 1.0, 0.5]).unwrap());
        }
        let params = DevelopParams::from_edit(&spec, 1);
        let bytes = linear.render_tile(ctx, &frame, params, tile).unwrap();
        let old = pipeline(ctx)
            .render_tile(ctx, &frame, params, tile)
            .unwrap();
        assert_eq!(bytes.len(), old.len() * 4);
        let values: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        for (i, p) in values.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(p[3], 1.0);
            for c in 0..3 {
                assert!(p[c].is_finite() && (0.0..=1.0).contains(&p[c]));
                assert!(expected_byte(p[c]).abs_diff(old[i * 4 + c]) <= 1);
            }
        }
        if !adjusted {
            let codes: std::collections::HashSet<_> = values
                .as_chunks::<4>()
                .0
                .iter()
                .take(1031)
                .map(|p| (linear_to_srgb(p[0]) * 65535.).round() as u16)
                .collect();
            assert!(codes.len() > 1000);
            for x in [0, 1, 100, 1000] {
                assert!((values[x * 4] - ((x * 63) as f32 / 65535.)).abs() < 0.00001);
            }
        }
        let split = Tile { width: 512, ..tile };
        let part = linear.render_tile(ctx, &frame, params, split).unwrap();
        for y in 0..19 {
            assert_eq!(
                &part[y * 512 * 16..(y + 1) * 512 * 16],
                &bytes[y * 1031 * 16..y * 1031 * 16 + 512 * 16]
            );
        }
    }
}

#[path = "develop/denoise.rs"]
mod denoise_tests;

#[path = "develop/sharpen.rs"]
mod sharpen;

/// 자유 곡선·그레이딩 CPU 참조, XMP 재현, 타일 경계, 해제 항등을 실제 GPU에서 검사한다.
#[test]
fn color_edit_gpu_cpu_and_tiles() {
    use photo_core::{
        color_edit::{ColorEdit, Curve},
        edit::EditSpec,
        xmp,
    };
    let Some(ctx) = context() else {
        return;
    };
    let pipeline = pipeline(ctx);
    let mut meta = test_metadata(32, 16, BlackLevel::uniform(0, [0; 4]), 65535);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let data: Vec<u16> = (0..512)
        .flat_map(|i| {
            let v = (2000 + (i % 32) * 900) as u16;
            [v, v, v]
        })
        .collect();
    let frame = RawFrame::new_interleaved(meta, data.clone(), 96, 3).unwrap();
    let tile = Tile {
        x: 0,
        y: 0,
        width: 32,
        height: 16,
    };
    let neutral = pipeline
        .render_tile(ctx, &frame, DevelopParams::default(), tile)
        .unwrap();
    let c = Curve::new(&[[0., 0.], [0.4, 0.5], [1., 1.]]).unwrap();
    let edit = ColorEdit::new(
        [c, Curve::default(), Curve::default(), Curve::default()],
        [[0.1, 0., -0.1], [-0.1, 0.1, 0.], [0., -0.1, 0.1]],
    )
    .unwrap();
    let mut spec = EditSpec::neutral();
    spec.set_color_edit(edit);
    let output = pipeline
        .render_tile(ctx, &frame, DevelopParams::from_edit(&spec, 1), tile)
        .unwrap();
    assert_ne!(output, neutral);
    for (i, pixel) in output.as_chunks::<4>().0.iter().enumerate() {
        let rgb = edit.apply([data[i * 3] as f32 / 65535.; 3]);
        for c in 0..3 {
            assert_close(pixel[c], expected_byte(rgb[c]), 2, "자유 곡선 CPU/GPU");
        }
    }
    let restored = xmp::from_xmp(&xmp::to_xmp(&spec)).unwrap();
    assert_eq!(
        output,
        pipeline
            .render_tile(ctx, &frame, DevelopParams::from_edit(&restored, 1), tile)
            .unwrap()
    );
    for x in [0, 16] {
        let part = pipeline
            .render_tile(
                ctx,
                &frame,
                DevelopParams::from_edit(&spec, 1),
                Tile {
                    x,
                    y: 0,
                    width: 16,
                    height: 16,
                },
            )
            .unwrap();
        for y in 0..16 {
            assert_eq!(
                &part[y * 64..(y + 1) * 64],
                &output[y * 128 + x as usize * 4..y * 128 + x as usize * 4 + 64]
            );
        }
    }
    spec.set_color_edit(Default::default());
    assert_eq!(
        neutral,
        pipeline
            .render_tile(ctx, &frame, DevelopParams::from_edit(&spec, 1), tile)
            .unwrap()
    );
}

/// 원본 정규 좌표의 선형/방사/브러시가 CPU와 일치하고 타일 분할에 불변이다.
#[test]
fn masks_gpu_cpu_and_tiles() {
    use photo_core::{
        edit::EditSpec,
        masks::{Mask, Masks},
    };
    let Some(ctx) = context() else {
        return;
    };
    let pipeline = pipeline(ctx);
    let mut meta = test_metadata(32, 16, BlackLevel::uniform(0, [0; 4]), 65535);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let frame = RawFrame::new_interleaved(meta, vec![8000; 32 * 16 * 3], 96, 3).unwrap();
    for case in 1..=6 {
        let kind = (case - 1) % 3 + 1;
        let mut mask = Mask::new(kind).unwrap();
        if kind == 3 {
            mask = mask.stroke([0.1, 0.4, 0.9, 0.6, 0.1, 0.3, 0.8]).unwrap();
        }
        let mut v = mask.values();
        v[9] = 0.7;
        v[10] = 0.1;
        v[11] = -0.1;
        mask = Mask::from_values(&v).unwrap();
        let masks = Masks([mask, Mask::default(), Mask::default(), Mask::default()]);
        let mut spec = EditSpec::neutral();
        spec.set_masks(masks);
        if case > 3 {
            spec.set_denoise(photo_core::denoise::Denoise::new([0.1, 0.1, 0.5]).unwrap());
        }
        let params = DevelopParams::from_edit(&spec, 1);
        let output = pipeline
            .render_tile(
                ctx,
                &frame,
                params,
                Tile {
                    x: 0,
                    y: 0,
                    width: 32,
                    height: 16,
                },
            )
            .unwrap();
        for (i, pixel) in output.as_chunks::<4>().0.iter().enumerate() {
            let rgb = masks.apply(
                [((i % 32) as f32 + 0.5) / 32., ((i / 32) as f32 + 0.5) / 16.],
                [8000. / 65535.; 3],
            );
            for c in 0..3 {
                assert_close(pixel[c], expected_byte(rgb[c]), 2, "마스크 CPU/GPU");
            }
        }
        for x in [0, 16] {
            let part = pipeline
                .render_tile(
                    ctx,
                    &frame,
                    params,
                    Tile {
                        x,
                        y: 0,
                        width: 16,
                        height: 16,
                    },
                )
                .unwrap();
            for y in 0..16 {
                assert_eq!(
                    &part[y * 64..(y + 1) * 64],
                    &output[y * 128 + x as usize * 4..y * 128 + x as usize * 4 + 64]
                );
            }
        }
    }
}
