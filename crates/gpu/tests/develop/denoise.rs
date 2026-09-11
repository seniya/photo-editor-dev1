//! 실제 Vulkan의 CPU 기준·중립·타일/렌즈 결합 검사.
use super::*;
use photo_core::denoise::Denoise;
/// 센서 마진과 결정적 밝기/색 노이즈를 가진 선형 RGB fixture.
fn noisy() -> RawFrame {
    let mut meta = test_metadata(41, 37, BlackLevel::uniform(0, [0; 4]), 65535);
    meta.active_area = ActiveArea {
        left: 3,
        top: 5,
        width: 35,
        height: 29,
    };
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let data = (0..41 * 37 * 3)
        .map(|i| (15000 + (i * 137 % 4001)) as u16)
        .collect();
    RawFrame::new_interleaved(meta, data, 41 * 3, 3).unwrap()
}
/// 원본 좌표 3×3 CPU와 GPU 및 작은 타일 경계를 대조한다.
#[test]
fn denoise_cpu_gpu_and_lens_tiles() {
    let Some(ctx) = context() else {
        return;
    };
    let pipeline = pipeline(ctx);
    let frame = noisy();
    for values in [[0., 0., 0.], [1., 0., 0.3], [0., 1., 0.7], [0.8, 0.6, 0.5]] {
        let denoise = Denoise::new(values).unwrap();
        for lens in [
            Default::default(),
            photo_core::lens::Lens::new([0.3, 0.3, 0.7, 0.5, 1., 0.5]).unwrap(),
        ] {
            for scale in [1, 3] {
                let params = DevelopParams {
                    denoise,
                    lens,
                    scale,
                    ..Default::default()
                };
                let w = 35 / scale;
                let h = 29 / scale;
                let full = pipeline
                    .render_tile(
                        ctx,
                        &frame,
                        params,
                        Tile {
                            x: 3,
                            y: 5,
                            width: w,
                            height: h,
                        },
                    )
                    .unwrap();
                if lens.is_identity() {
                    for y in 0..h {
                        for x in 0..w {
                            let patch = std::array::from_fn(|i| {
                                let sx = (3 + x * scale) as i32 + i as i32 % 3 - 1;
                                let sy = (5 + y * scale) as i32 + i as i32 / 3 - 1;
                                let offset = (sy.clamp(5, 33) * 41 + sx.clamp(3, 37)) as usize * 3;
                                std::array::from_fn(|c| {
                                    f64::from(frame.data()[offset + c]) / 65535.0
                                })
                            });
                            let expected = denoise.filter(patch);
                            for c in 0..3 {
                                assert_close(
                                    full[((y * w + x) * 4) as usize + c],
                                    expected_byte(expected[c] as f32),
                                    1,
                                    "noise CPU/GPU",
                                );
                            }
                        }
                    }
                }
                for y in (0..h).step_by(7) {
                    for x in (0..w).step_by(9) {
                        let tile = Tile {
                            x: 3 + x * scale,
                            y: 5 + y * scale,
                            width: (w - x).min(9),
                            height: (h - y).min(7),
                        };
                        let part = pipeline.render_tile(ctx, &frame, params, tile).unwrap();
                        for row in 0..tile.height {
                            let a = (row * tile.width * 4) as usize;
                            let b = (((row + y) * w + x) * 4) as usize;
                            assert_eq!(
                                &part[a..a + tile.width as usize * 4],
                                &full[b..b + tile.width as usize * 4]
                            );
                        }
                    }
                }
                if denoise.is_identity() {
                    let plain = pipeline
                        .render_tile(
                            ctx,
                            &frame,
                            DevelopParams {
                                denoise: Default::default(),
                                ..params
                            },
                            Tile {
                                x: 3,
                                y: 5,
                                width: w,
                                height: h,
                            },
                        )
                        .unwrap();
                    assert_eq!(plain, full);
                }
            }
        }
    }
}

/// Bayer/X-Trans의 이웃 데모자이킹까지 포함한 halo를 비균일 입력의 타일 경계에서 확인한다.
#[test]
fn denoise_cfa_halo_is_seamless() {
    let Some(ctx) = context() else {
        return;
    };
    let pipeline = pipeline(ctx);
    for cfa in [rggb(), xtrans_pattern()] {
        let mut meta = test_metadata(47, 43, BlackLevel::uniform(0, [0; 4]), 65535);
        meta.cfa = cfa;
        let frame = RawFrame::new(
            meta,
            (0..47 * 43)
                .map(|i| (12000 + i * 137 % 6001) as u16)
                .collect(),
            47,
        )
        .unwrap();
        let params = DevelopParams {
            denoise: Denoise::new([0.7, 0.8, 0.4]).unwrap(),
            ..Default::default()
        };
        let full = pipeline
            .render_tile(
                ctx,
                &frame,
                params,
                Tile {
                    x: 0,
                    y: 0,
                    width: 47,
                    height: 43,
                },
            )
            .unwrap();
        for (x, y) in [(0, 0), (13, 11), (29, 27)] {
            let part = pipeline
                .render_tile(
                    ctx,
                    &frame,
                    params,
                    Tile {
                        x,
                        y,
                        width: 17,
                        height: 15,
                    },
                )
                .unwrap();
            for row in 0..15 {
                let a = row * 17 * 4;
                let b = ((row + y as usize) * 47 + x as usize) * 4;
                assert_eq!(&part[a..a + 17 * 4], &full[b..b + 17 * 4]);
            }
        }
    }
}
