//! 디테일 경로 출력의 지문(64비트 FNV-1a)을 여러 조건에서 찍는다.
//!
//! 셰이더를 구조만 바꾸는 최적화(ADR-0123 등)는 결과가 **비트 단위로** 같아야 한다. 동결 셰이더
//! 대조(RGBA8 1LSB·선형 2e-5 허용)로는 1ULP 차이를 잡지 못하므로, 변경 전·후 코드에서 이 검사를
//! 실행해 출력 지문을 비교한다:
//!
//! ```text
//! PHOTO_REQUIRE_GPU=1 cargo test -p photo-gpu --test detail_digest -- --ignored --nocapture > after.txt
//! git stash; (같은 명령) > before.txt; git stash pop; diff before.txt after.txt
//! ```
//!
//! 입력은 WB 승수·색 행렬·블랙 레벨이 항등이 아닌 합성 베이어로, 적용 순서의 차이가 값에 드러난다.

use photo_core::denoise::Denoise;
use photo_core::lens::Lens;
use photo_core::raw_frame::{
    ActiveArea, BlackLevel, CfaColor, CfaPattern, ColorCalibration, RawFrame, RawMetadata,
};
use photo_core::sharpen::Sharpen;
use photo_gpu::{DevelopParams, DevelopPipeline, GpuContext, Tile};

/// 64비트 FNV-1a. 같은 바이트면 같은 값이다(암호학적 강도는 필요 없다).
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// 항등이 아닌 WB·색 행렬·블랙을 가진 합성 베이어 센서. 결정적 잡음과 경계를 섞는다.
fn fixture(width: u32, height: u32) -> RawFrame {
    let metadata = RawMetadata {
        make: "Test".into(),
        model: "digest".into(),
        orientation: photo_core::orientation::Orientation::NORMAL,
        sensor_width: width,
        sensor_height: height,
        active_area: ActiveArea {
            left: 2,
            top: 2,
            width: width - 4,
            height: height - 4,
        },
        cfa: CfaPattern::Bayer([
            CfaColor::Red,
            CfaColor::Green,
            CfaColor::Green,
            CfaColor::Blue,
        ]),
        colors: 3,
        black_level: BlackLevel::uniform(512, [0, 8, 8, 16]),
        white_level: 16383,
        color: ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [2.1, 1.0, 1.55, 1.0],
            reference_multipliers: [2.0, 1.0, 1.5, 1.0],
            rgb_from_camera: [
                1.62, -0.41, -0.21, 0., -0.19, 1.47, -0.28, 0., 0.04, -0.52, 1.48, 0.,
            ],
        },
        thumbnail: None,
    };
    let data = (0..width * height)
        .map(|i| {
            let (x, y) = (i % width, i / width);
            let edge = if (x / 37 + y / 23) % 2 == 0 {
                3000
            } else {
                9000
            };
            (600 + edge + i.wrapping_mul(7919) % 4000) as u16
        })
        .collect();
    RawFrame::new(metadata, data, width).unwrap()
}

/// 여러 배율(희소·조밀 배치 모두)·NR/선명화/렌즈·WB 조합에서 출력 지문을 찍는다.
#[test]
#[ignore = "변경 전·후 출력 비트 대조용 지문(ADR-0123)"]
fn detail_output_digest_probe() {
    let Some(ctx) = GpuContext::for_tests() else {
        return;
    };
    let frame = fixture(613, 419);
    let lens = Lens::new([-0.05, 0.5, 0.5, 0.6, 1., 0.5]).unwrap();
    for linear in [false, true] {
        let pipeline = if linear {
            DevelopPipeline::new_linear(&ctx)
        } else {
            DevelopPipeline::new(&ctx)
        };
        for scale in [1u32, 2, 3, 4, 5, 8] {
            // 렌즈 경로는 출력 타일이 활성 영역 안에 있어야 한다.
            let area = frame.metadata.active_area;
            let tile = Tile {
                x: area.left,
                y: area.top,
                width: area.width / scale,
                height: area.height / scale,
            };
            // 렌즈 경우는 역매핑 영역을 따로 올려야 하므로(앱의 `upload_for_params`와 같다) 자기 타깃을 쓴다.
            let targets_for = |params: DevelopParams| {
                let upload = pipeline
                    .upload_for_params(&ctx, &frame, tile, params)
                    .unwrap();
                pipeline
                    .create_targets(&ctx, &frame.metadata, &[tile], &[upload])
                    .unwrap()
            };
            let plain = targets_for(DevelopParams {
                scale,
                ..Default::default()
            });
            let with_lens = targets_for(DevelopParams {
                scale,
                lens,
                ..Default::default()
            });
            let base = DevelopParams {
                scale,
                denoise: Denoise::new([0.6, 0.7, 0.3]).unwrap(),
                ..Default::default()
            };
            let cases: Vec<(&str, DevelopParams)> = vec![
                ("nr", base),
                (
                    "nr_wb",
                    DevelopParams {
                        wb_adjust: [1.13, 1.0, 0.87, 1.0],
                        ..base
                    },
                ),
                (
                    "nr_sharpen_wb",
                    DevelopParams {
                        wb_adjust: [0.91, 1.0, 1.21, 1.0],
                        sharpen: Sharpen::new([1.4, 2., 0.01]).unwrap(),
                        ..base
                    },
                ),
                (
                    "nr_lens_wb",
                    DevelopParams {
                        wb_adjust: [1.07, 1.0, 0.95, 1.0],
                        lens,
                        ..base
                    },
                ),
                (
                    "sharpen_only",
                    DevelopParams {
                        denoise: Default::default(),
                        sharpen: Sharpen::new([0.8, 1., 0.]).unwrap(),
                        ..base
                    },
                ),
                (
                    "neutral_wb",
                    DevelopParams {
                        denoise: Default::default(),
                        wb_adjust: [1.13, 1.0, 0.87, 1.0],
                        ..base
                    },
                ),
            ];
            // 캐시 재사용 경로(순서대로)와 새로 계산한 경로를 모두 찍는다.
            for (name, params) in &cases {
                let targets = if params.lens.is_identity() {
                    &plain
                } else {
                    &with_lens
                };
                pipeline
                    .render_frame(&ctx, &frame.metadata, *params, targets)
                    .unwrap();
                let pixels = pipeline.read_frame(&ctx, targets).unwrap().remove(0);
                println!(
                    "digest linear={linear} scale={scale} case={name} cached fnv={:016x}",
                    fnv(&pixels)
                );
            }
            for (name, params) in cases.iter().rev() {
                let targets = if params.lens.is_identity() {
                    &plain
                } else {
                    &with_lens
                };
                targets.clear_detail_cache();
                pipeline
                    .render_frame(&ctx, &frame.metadata, *params, targets)
                    .unwrap();
                let pixels = pipeline.read_frame(&ctx, targets).unwrap().remove(0);
                println!(
                    "digest linear={linear} scale={scale} case={name} fresh fnv={:016x}",
                    fnv(&pixels)
                );
            }
        }
    }
}
