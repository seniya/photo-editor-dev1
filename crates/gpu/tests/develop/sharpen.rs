//! 실제 Vulkan 선명화의 f64 독립 기준·중립·반경별 타일 경계.
use super::*;
use photo_core::{denoise::Denoise, sharpen::Sharpen};
/// 활성 경계 복제와 노이즈 감소 후 CPU/GPU 결과, 렌즈/축소 타일의 동일성을 검사한다.
#[test]
fn sharpen_cpu_gpu_and_lens_tiles() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);
    let mut meta = test_metadata(25, 21, BlackLevel::uniform(0, [0; 4]), 65535);
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    let frame = RawFrame::new_interleaved(
        meta,
        (0..25 * 21 * 3)
            .map(|i| (12000 + i * 137 % 17001) as u16)
            .collect(),
        25 * 3,
        3,
    )
    .unwrap();
    for r in [1., 2., 3.] {
        for amount in [0., 1.5] {
            for denoise in [Default::default(), Denoise::new([0.5, 0.6, 0.4]).unwrap()] {
                let sharpen = Sharpen::new([amount, r, 0.01]).unwrap();
                for lens in [
                    Default::default(),
                    photo_core::lens::Lens::new([0.2, 0.3, 0.7, 0.5, 1., 0.5]).unwrap(),
                ] {
                    for scale in [1, 2] {
                        let params = DevelopParams {
                            sharpen,
                            denoise,
                            lens,
                            scale,
                            ..Default::default()
                        };
                        let (w, h) = (25 / scale, 21 / scale);
                        let tile = Tile {
                            x: 0,
                            y: 0,
                            width: w,
                            height: h,
                        };
                        let full = pipeline.render_tile(ctx, &frame, params, tile).unwrap();
                        if lens.is_identity() {
                            for y in 0..h {
                                for x in 0..w {
                                    let sample = |dx: i32, dy: i32| {
                                        let sx = (x as i32 * scale as i32 + dx).clamp(0, 24);
                                        let sy = (y as i32 * scale as i32 + dy).clamp(0, 20);
                                        denoise.filter(std::array::from_fn(|i| {
                                            let px = (sx + i as i32 % 3 - 1).clamp(0, 24);
                                            let py = (sy + i as i32 / 3 - 1).clamp(0, 20);
                                            std::array::from_fn(|c| {
                                                f64::from(
                                                    frame.data()[((py * 25 + px) * 3) as usize + c],
                                                ) / 65535.
                                            })
                                        }))
                                    };
                                    let expected = sharpen.filter(sample);
                                    for c in 0..3 {
                                        assert_close(
                                            full[((y * w + x) * 4) as usize + c],
                                            expected_byte(expected[c] as f32),
                                            1,
                                            "sharpen CPU/GPU",
                                        );
                                    }
                                }
                            }
                        }
                        for y in (0..h).step_by(7) {
                            for x in (0..w).step_by(9) {
                                let part_tile = Tile {
                                    x: x * scale,
                                    y: y * scale,
                                    width: (w - x).min(9),
                                    height: (h - y).min(7),
                                };
                                let part = pipeline
                                    .render_tile(ctx, &frame, params, part_tile)
                                    .unwrap();
                                for row in 0..part_tile.height {
                                    let a = (row * part_tile.width * 4) as usize;
                                    let b = (((row + y) * w + x) * 4) as usize;
                                    assert_eq!(
                                        &part[a..a + part_tile.width as usize * 4],
                                        &full[b..b + part_tile.width as usize * 4]
                                    );
                                }
                            }
                        }
                        if amount == 0. {
                            assert_eq!(
                                full,
                                pipeline
                                    .render_tile(
                                        ctx,
                                        &frame,
                                        DevelopParams {
                                            sharpen: Default::default(),
                                            ..params
                                        },
                                        tile
                                    )
                                    .unwrap()
                            );
                        }
                    }
                }
            }
        }
    }
}
