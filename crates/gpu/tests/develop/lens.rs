//! 실제 GPU와 독립 CPU 기준의 렌즈 표본·선형 승수·타일 경계 대조.
use super::*;
use photo_core::{
    lens::{Lens, LensTransform},
    orientation::Orientation,
};

/// 활성 영역에 홀수 마진을 두고 선형 그라디언트와 고대비 격자를 만든다.
fn gradient(orientation: Orientation) -> RawFrame {
    let mut meta = test_metadata(67, 59, BlackLevel::uniform(0, [0; 4]), 65535);
    meta.active_area = ActiveArea {
        left: 3,
        top: 5,
        width: 61,
        height: 47,
    };
    meta.cfa = CfaPattern::NoCfa;
    meta.colors = 3;
    meta.orientation = orientation;
    let data = (0..59)
        .flat_map(|y| {
            (0..67).flat_map(move |x| {
                [
                    500 + x * 30,
                    600 + y * 40,
                    400 + ((x / 7 + y / 5) % 2) * 2000,
                ]
            })
        })
        .collect();
    RawFrame::new_interleaved(meta, data, 67 * 3, 3).unwrap()
}

/// 센서 방향 출력 위치를 독립 방향/렌즈 CPU footprint로 계산하고 선형 보간 뒤 감마를 적용한다.
fn expected(frame: &RawFrame, lens: Lens, q: [f32; 2]) -> [u8; 4] {
    let orientation = frame.metadata.orientation;
    let (w, h) = orientation.output_size(61, 47);
    let transform = LensTransform::new(w, h, lens).unwrap();
    let mut oriented = q;
    if orientation.flip_x {
        oriented[0] = 1.0 - oriented[0];
    }
    if orientation.flip_y {
        oriented[1] = 1.0 - oriented[1];
    }
    if orientation.swap_xy {
        oriented.swap(0, 1);
    }
    let Some(footprint) = transform.footprint(oriented, w, h) else {
        return [0, 0, 0, 255];
    };
    let mut linear = [0.0; 3];
    for ([x, y], weight) in footprint.pixels.into_iter().zip(footprint.weights) {
        let gain = transform
            .vignette_gain([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32])
            .unwrap();
        let (sx, sy) = orientation.source_coords(x, y, 61, 47);
        let index = (((sy + 5) * 67 + sx + 3) * 3) as usize;
        for (c, sum) in linear.iter_mut().enumerate() {
            *sum += frame.data()[index + c] as f32 / 65535.0 * gain * weight;
        }
    }
    [
        expected_byte(linear[0]),
        expected_byte(linear[1]),
        expected_byte(linear[2]),
        255,
    ]
}

/// 전 방향·극값/중심 이동·홀수 축소에서 CPU 식과 GPU가 같고 작은 출력 타일의 이음새가 없다.
#[test]
fn lens_gpu_cpu_and_tiled_pixels_match() {
    let Some(ctx) = context() else {
        return;
    };
    let pipeline = pipeline(ctx);
    for flip in 0..8 {
        let frame = gradient(Orientation::from_libraw_flip(flip));
        for k in [-0.25, 0.0, 0.5] {
            let lens = Lens::new([k, 0.3, 0.7, 1.75, 0.7, 0.4]).unwrap();
            for scale in [1, 3] {
                let params = DevelopParams {
                    lens,
                    scale,
                    ..Default::default()
                };
                let (w, h) = (61 / scale, 47 / scale);
                let tile = Tile {
                    x: 3,
                    y: 5,
                    width: w,
                    height: h,
                };
                let full = pipeline.render_tile(ctx, &frame, params, tile).unwrap();
                for y in 0..h {
                    for x in 0..w {
                        let expected = expected(
                            &frame,
                            lens,
                            [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32],
                        );
                        let i = ((y * w + x) * 4) as usize;
                        for c in 0..4 {
                            assert_close(full[i + c], expected[c], 1, "렌즈 CPU/GPU");
                        }
                    }
                }
                for y in (0..h).step_by(11) {
                    for x in (0..w).step_by(13) {
                        let tile = Tile {
                            x: 3 + x * scale,
                            y: 5 + y * scale,
                            width: (w - x).min(13),
                            height: (h - y).min(11),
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
            }
        }
    }
}

/// 센서 업로드가 렌즈 표본을 포함하지 않으면 저장된 타깃을 조용히 잘못 읽지 않고 거부한다.
#[test]
fn lens_stale_upload_is_rejected_and_zero_strength_is_identical() {
    let Some(ctx) = context() else {
        return;
    };
    let pipeline = pipeline(ctx);
    let frame = gradient(Orientation::NORMAL);
    let tile = Tile {
        x: 16,
        y: 16,
        width: 13,
        height: 11,
    };
    let upload = pipeline.upload(ctx, &frame, tile, 1).unwrap();
    let lens = Lens::new([0.5, 0.75, 0.75, 0.0, 1.0, 0.5]).unwrap();
    assert!(
        pipeline
            .render(
                ctx,
                &upload,
                &frame.metadata,
                DevelopParams {
                    lens,
                    ..Default::default()
                },
                tile
            )
            .is_err()
    );
    let neutral = pipeline
        .render_tile(ctx, &frame, Default::default(), tile)
        .unwrap();
    let inactive = Lens::new([0.0, 0.3, 0.7, 0.0, 1.25, 0.4]).unwrap();
    let unchanged = pipeline
        .render_tile(
            ctx,
            &frame,
            DevelopParams {
                lens: inactive,
                ..Default::default()
            },
            tile,
        )
        .unwrap();
    assert_eq!(neutral, unchanged);
}
