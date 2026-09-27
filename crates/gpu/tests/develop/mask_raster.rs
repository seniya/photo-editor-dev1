//! 래스터 마스크 슬롯의 GPU 표본화를 CPU 기준(`RasterMask::sample`)과 대조한다.
use super::*;
use photo_core::masks::{Mask, Masks};
use photo_core::raster_mask::RasterMask;

/// 슬롯1에 +1EV 래스터 마스크를 둔 명세. 주소 값은 GPU 대조에 영향이 없다.
fn raster_masks(ev: f32) -> Masks {
    let mut values = Mask::raster([5; 32]).values();
    values[9] = ev;
    let mut masks = Masks::default();
    masks.0[1] = Mask::from_values(&values).unwrap();
    masks
}

/// 균일 회색(선형 0.25) 16×16 프레임과 한 타일 타깃, 기본 파라미터.
fn gray_target(
    ctx: &GpuContext,
    pipeline: &DevelopPipeline,
) -> (RawFrame, photo_gpu::DevelopTargets, DevelopParams) {
    let (w, h) = (16, 16);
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
    let upload = pipeline.upload(ctx, &f, tile, 1).expect("센서 업로드");
    let targets = pipeline
        .create_targets(ctx, &f.metadata, &[tile], std::slice::from_ref(&upload))
        .expect("상주 자원");
    let params = DevelopParams::from_edit(&photo_core::edit::EditSpec::neutral(), 1);
    (f, targets, params)
}

/// 쌍선형 보간이 드러나도록 출력보다 거친 5×3 격자에서 픽셀마다 CPU 가중치와 비교한다.
/// 직접 경로와 노이즈 감소(디테일 톤 단계) 경로 모두 같은 규칙이어야 한다.
#[test]
fn raster_mask_matches_cpu_sampling_on_direct_and_detail_paths() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);
    let (f, targets, base) = gray_target(ctx, pipeline);
    let grid = RasterMask::from_alpha(
        5,
        3,
        vec![
            0, 64, 255, 128, 0, 255, 0, 32, 200, 255, 10, 90, 170, 250, 40,
        ],
    )
    .unwrap();
    let masks = raster_masks(1.0);
    pipeline
        .set_mask_rasters(ctx, &targets, masks, &[None, Some(&grid), None, None])
        .expect("격자 업로드");
    assert!(targets.mask_raster_byte_size() >= 15);
    assert!(targets.mask_rasters_ready(masks));
    assert!(!targets.mask_rasters_ready(Masks::default()));
    for denoise in [false, true] {
        let mut params = DevelopParams { masks, ..base };
        if denoise {
            params.denoise = photo_core::denoise::Denoise::new([0.5, 0.5, 0.5]).unwrap();
        }
        pipeline
            .render_frame(ctx, &f.metadata, params, &targets)
            .expect("래스터 마스크 렌더");
        let out = pipeline.read_frame(ctx, &targets).expect("읽기");
        let mut worst = 0u8;
        for y in 0..16u32 {
            for x in 0..16u32 {
                let p = [(x as f32 + 0.5) / 16., (y as f32 + 0.5) / 16.];
                let w = grid.sample(p);
                let expected = expected_byte(0.25 * w.exp2());
                let actual = out[0][((y * 16 + x) * 4) as usize];
                worst = worst.max(actual.abs_diff(expected));
            }
        }
        assert!(worst <= 2, "denoise={denoise}: 최대 차이 {worst}");
    }
}

/// 격자 없이 준비한 래스터 슬롯은 CPU처럼 덮음 0이고, 준비한 참조와 다른 명세는 렌더를
/// 거부하며, 래스터가 아닌 슬롯에 격자를 주는 것도 거부한다.
#[test]
fn raster_mask_missing_mismatch_and_misuse() {
    let Some(ctx) = context() else { return };
    let pipeline = pipeline(ctx);
    let (f, targets, base) = gray_target(ctx, pipeline);
    let masks = raster_masks(1.0);
    // 준비하지 않은 참조는 오래된 격자로 그리지 않는다.
    assert!(
        pipeline
            .render_frame(ctx, &f.metadata, DevelopParams { masks, ..base }, &targets)
            .is_err()
    );
    pipeline
        .set_mask_rasters(ctx, &targets, masks, &[None; 4])
        .expect("누락 격자 준비");
    assert!(
        !targets.mask_rasters_ready(masks),
        "누락 격자는 준비 완료가 아니다"
    );
    pipeline
        .render_frame(ctx, &f.metadata, DevelopParams { masks, ..base }, &targets)
        .expect("누락 격자 렌더");
    let missing = pipeline.read_frame(ctx, &targets).expect("읽기");
    pipeline
        .render_frame(ctx, &f.metadata, base, &targets)
        .expect_err("래스터 없는 명세는 준비한 참조와 다르다");
    let grid = RasterMask::from_alpha(1, 1, vec![255]).unwrap();
    assert!(
        pipeline
            .set_mask_rasters(
                ctx,
                &targets,
                Masks::default(),
                &[Some(&grid), None, None, None]
            )
            .is_err()
    );
    pipeline
        .set_mask_rasters(ctx, &targets, Masks::default(), &[None; 4])
        .unwrap();
    pipeline
        .render_frame(ctx, &f.metadata, base, &targets)
        .expect("마스크 없는 렌더");
    let plain = pipeline.read_frame(ctx, &targets).expect("읽기");
    assert_eq!(missing, plain);
    // 단일 타일 출력 경로도 같은 격자 규칙을 따른다.
    let full = RasterMask::from_alpha(1, 1, vec![255]).unwrap();
    let tile = Tile {
        x: 0,
        y: 0,
        width: 16,
        height: 16,
    };
    let bright = pipeline
        .render_tile_with_masks(
            ctx,
            &f,
            DevelopParams { masks, ..base },
            tile,
            &[None, Some(&full), None, None],
            &|| false,
        )
        .expect("단일 타일 래스터");
    assert_close(
        bright[(8 * 16 + 8) * 4],
        expected_byte(0.5),
        2,
        "+1EV 전체 격자",
    );
}
