//! 표시 경로 테스트 — 타일을 화면 포맷 텍스처에 그리는 블릿을 검증한다.
//!
//! ## 왜 창 없이 검증하는가
//!
//! 블릿은 **오류 없이 조용히 틀리기 쉬운** 코드다. 상하가 뒤집히거나 채널 순서가
//! 바뀌거나 타일이 어긋나도 프로그램은 정상 종료하고, 지연 수치도 정상으로 나온다.
//! 화면을 눈으로 봐야만 알 수 있다면 CI가 지킬 수 없다.
//!
//! 그래서 서피스 대신 **같은 포맷의 오프스크린 텍스처**에 그려 결과를 읽어 비교한다.
//! 서피스 텍스처와 일반 텍스처는 렌더 대상으로서 동일하게 동작하므로, 창이 없는
//! 환경에서도 블릿의 정확성을 전부 검증할 수 있다. 실제 창이 필요한 것은 표시 지연
//! 측정뿐이며 그것은 `apps/preview`가 담당한다.
//!
//! 이 테스트는 Vulkan과 D3D12 양쪽 CI에서 돌아간다. 백엔드마다 좌표계 관례가 달라
//! 상하 반전이 한쪽에서만 나타날 수 있어, 그것을 잡는 것이 목적의 하나다.

use photo_core::raw_frame::{
    ActiveArea, BlackLevel, CfaColor, CfaPattern, ColorCalibration, RawFrame, RawMetadata,
};
use photo_gpu::{
    BlitPipeline, DevelopParams, DevelopPipeline, GpuContext, OUTPUT_FORMAT, Tile, tiling,
};

/// 컨텍스트 생성부터 map/poll/readback과 해제까지 직렬화한다.
static READBACK_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 각 검사가 컨텍스트를 소유해 종료 전에 해제한다. 프로세스 종료까지 GPU 스레드를 누수하지 않는다.
fn context() -> Option<GpuContext> {
    GpuContext::for_tests()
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

/// 항등 색 변환 행렬.
fn identity_matrix() -> [f32; 12] {
    [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0,
    ]
}

/// 합성 프레임을 만든다.
fn frame(width: u32, height: u32, data: Vec<u16>) -> RawFrame {
    let metadata = RawMetadata {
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
        black_level: BlackLevel::uniform(0, [0; 4]),
        white_level: 1000,
        color: ColorCalibration {
            white_balance_applied: false,
            camera_multipliers: [1.0, 1.0, 1.0, 1.0],
            reference_multipliers: [1.0, 1.0, 1.0, 1.0],
            rgb_from_camera: identity_matrix(),
        },
        thumbnail: None,
    };
    RawFrame::new(metadata, data, width).expect("합성 프레임")
}

/// 임의 텍스처를 CPU로 읽어온다.
///
/// 파이프라인의 `read_frame`은 자신의 출력 텍스처만 읽으므로, 블릿 대상을 확인하려면
/// 여기서 직접 읽어야 한다.
fn read_texture(ctx: &GpuContext, texture: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (texture.width(), texture.height());
    let unpadded_row = w * 4;
    let padded_row = unpadded_row.div_ceil(256) * 256;

    let device = ctx.device();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test readback"),
        size: u64::from(padded_row) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    ctx.queue().submit(Some(encoder.finish()));

    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .expect("GPU 대기");
    rx.recv().expect("결과 수신").expect("버퍼 매핑");

    let mapped = slice.get_mapped_range();
    let mut out = Vec::with_capacity(unpadded_row as usize * h as usize);
    for y in 0..h {
        let start = y as usize * padded_row as usize;
        out.extend_from_slice(&mapped[start..start + unpadded_row as usize]);
    }
    drop(mapped);
    buffer.unmap();
    out
}

/// 렌더 대상 텍스처를 만든다.
fn render_target(ctx: &GpuContext, w: u32, h: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("blit target"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// 위치마다 다른 값을 갖는 센서 데이터.
///
/// 균일한 데이터로는 상하 반전이나 타일 어긋남을 알 수 없다. 값이 위치에 따라
/// 단조 증가해야 방향이 드러난다.
fn positional_data(w: u32, h: u32) -> Vec<u16> {
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            // y가 지배적으로 커지게 두어 상하 방향이 값에 뚜렷이 나타나게 한다.
            (y * 40 + x * 3).min(999) as u16
        })
        .collect()
}

/// 블릿 결과가 파이프라인 출력과 픽셀 단위로 같아야 한다.
///
/// 검증하는 실패 형태는 세 가지다.
///
/// - **상하 반전** — 셰이더가 NDC를 UV로 옮길 때 y를 뒤집지 않으면 나타난다
/// - **채널 순서** — 대상이 `Bgra8Unorm`인데 R과 B가 바뀌어 그려지는 경우
/// - **타일 어긋남** — 뷰포트 배치가 틀려 타일이 잘못된 위치에 그려지는 경우
///
/// 기준값은 같은 파이프라인의 `read_frame` 결과를 조립한 것이다. 즉 "화면에 그린
/// 것"과 "파일로 저장한 것"이 같은지를 묻는다 — 실제로 어긋나면 사용자가 보는
/// 프리뷰와 내보낸 이미지가 달라진다.
#[test]
fn blit_matches_pipeline_output() {
    let _readback = READBACK_LOCK.lock().expect("블릿 readback 직렬화");
    let Some(owned_ctx) = context() else { return };
    let ctx = &owned_ctx;
    let pipeline = DevelopPipeline::new(ctx);

    let (w, h) = (48u32, 32u32);
    let f = frame(w, h, positional_data(w, h));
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

    // 좌우로 나눈 두 타일. 타일이 하나면 배치 오류가 드러나지 않는다.
    let tiles = [
        Tile {
            x: 0,
            y: 0,
            width: 24,
            height: h,
        },
        Tile {
            x: 24,
            y: 0,
            width: 24,
            height: h,
        },
    ];
    let placements = [(0u32, 0u32), (24u32, 0u32)];

    let uploads: Vec<_> = tiles
        .iter()
        .map(|t| pipeline.upload(ctx, &f, *t, 1).expect("센서 업로드"))
        .collect();
    let targets = pipeline
        .create_targets(ctx, &f.metadata, &tiles, &uploads)
        .expect("상주 자원");
    pipeline
        .render_frame(ctx, &f.metadata, params, &targets)
        .expect("현상");

    // 기준값: 파이프라인이 직접 내놓은 픽셀을 조립한 것.
    let tile_pixels = pipeline.read_frame(ctx, &targets).expect("타일 읽기");
    let mut expected = vec![0u8; (w * h * 4) as usize];
    for (tile, pixels) in tiles.iter().zip(&tile_pixels) {
        tiling::blit(
            &mut expected,
            w,
            h,
            tile.x,
            tile.y,
            tile.width,
            tile.height,
            pixels,
        );
    }

    // 화면과 같은 포맷(BGRA)에 그려 본다. Linux/X11/Vulkan 서피스가 이 포맷만
    // 지원한다는 것이 실측 결과이므로, 이것이 실제 표시 경로다.
    let dest = render_target(ctx, w, h, wgpu::TextureFormat::Bgra8Unorm);
    let view = dest.create_view(&wgpu::TextureViewDescriptor::default());
    let blit = BlitPipeline::new(ctx, wgpu::TextureFormat::Bgra8Unorm);
    blit.draw(ctx, &targets, &view, (w, h), &placements)
        .expect("블릿");
    let actual_bgra = read_texture(ctx, &dest);

    assert_eq!(actual_bgra.len(), expected.len(), "크기가 같아야 한다");

    let mut mismatched = 0usize;
    let mut first: Option<(u32, u32, [u8; 3], [u8; 3])> = None;
    for i in (0..expected.len()).step_by(4) {
        let e = [expected[i], expected[i + 1], expected[i + 2]];
        // BGRA로 읽었으므로 B와 R을 되돌려 비교한다.
        let a = [actual_bgra[i + 2], actual_bgra[i + 1], actual_bgra[i]];
        // 렌더 패스의 포맷 변환에서 1 정도의 반올림 차이는 허용한다.
        if (0..3).any(|c| e[c].abs_diff(a[c]) > 1) {
            mismatched += 1;
            if first.is_none() {
                let p = (i / 4) as u32;
                first = Some((p % w, p / w, e, a));
            }
        }
    }
    assert_eq!(
        mismatched, 0,
        "블릿 결과가 파이프라인 출력과 다르다 ({mismatched}px). 첫 불일치: {first:?}"
    );
}

/// 대상 포맷이 파이프라인 출력과 같아도 결과가 같아야 한다.
///
/// Windows 서피스는 `Rgba8Unorm`을 지원할 수 있어 이 경로도 실제로 쓰인다. 채널
/// 교환이 없는 경우에 오히려 틀리는 구현이 있을 수 있으므로 함께 고정한다.
#[test]
fn blit_works_for_rgba_target() {
    let _readback = READBACK_LOCK.lock().expect("블릿 readback 직렬화");
    let Some(owned_ctx) = context() else { return };
    let ctx = &owned_ctx;
    let pipeline = DevelopPipeline::new(ctx);

    let (w, h) = (32u32, 24u32);
    let f = frame(w, h, positional_data(w, h));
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
    pipeline
        .render_frame(ctx, &f.metadata, params, &targets)
        .expect("현상");

    let expected = pipeline.read_frame(ctx, &targets).expect("타일 읽기")[0].clone();

    let dest = render_target(ctx, w, h, OUTPUT_FORMAT);
    let view = dest.create_view(&wgpu::TextureViewDescriptor::default());
    let blit = BlitPipeline::new(ctx, OUTPUT_FORMAT);
    blit.draw(ctx, &targets, &view, (w, h), &[(0, 0)])
        .expect("블릿");
    let actual = read_texture(ctx, &dest);

    let mismatched = (0..expected.len())
        .step_by(4)
        .filter(|&i| (0..3).any(|c| expected[i + c].abs_diff(actual[i + c]) > 1))
        .count();
    assert_eq!(
        mismatched, 0,
        "RGBA 대상 블릿 결과가 다르다 ({mismatched}px)"
    );
}

/// 배치 좌표 수가 타일 수와 다르면 오류여야 한다.
///
/// 순서 대응이 깨지면 엉뚱한 위치에 그려지는데, 그것은 조용히 틀리는 종류다.
#[test]
fn mismatched_placement_count_is_rejected() {
    let _readback = READBACK_LOCK.lock().expect("블릿 readback 직렬화");
    let Some(owned_ctx) = context() else { return };
    let ctx = &owned_ctx;
    let pipeline = DevelopPipeline::new(ctx);

    let (w, h) = (16u32, 16u32);
    let f = frame(w, h, vec![250u16; (w * h) as usize]);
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

    let dest = render_target(ctx, w, h, OUTPUT_FORMAT);
    let view = dest.create_view(&wgpu::TextureViewDescriptor::default());
    let blit = BlitPipeline::new(ctx, OUTPUT_FORMAT);

    // 타일은 1개인데 배치는 2개.
    assert!(
        blit.draw(ctx, &targets, &view, (w, h), &[(0, 0), (0, 0)])
            .is_err(),
        "배치 좌표 수가 맞지 않으면 거부해야 한다"
    );
}

/// 여덟 방향에서 비대칭 다중 타일 표시가 CPU 방향 적용 결과와 픽셀 단위로 일치한다.
#[test]
fn oriented_blit_matches_export_for_all_eight_orientations() {
    let _readback = READBACK_LOCK.lock().expect("블릿 readback 직렬화");
    let Some(owned_ctx) = context() else {
        return;
    };
    let ctx = &owned_ctx;
    let pipeline = DevelopPipeline::new(ctx);
    let (w, h) = (48, 32);
    let frame = frame(w, h, positional_data(w, h));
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
            width: 32,
            height: h,
        },
    ];
    let uploads = tiles
        .iter()
        .map(|tile| pipeline.upload(ctx, &frame, *tile, 1).unwrap())
        .collect::<Vec<_>>();
    let targets = pipeline
        .create_targets(ctx, &frame.metadata, &tiles, &uploads)
        .unwrap();
    pipeline
        .render_frame(ctx, &frame.metadata, DevelopParams::default(), &targets)
        .unwrap();
    let pixels = pipeline.read_frame(ctx, &targets).unwrap();
    let mut full = vec![0; (w * h * 4) as usize];
    for (tile, data) in tiles.iter().zip(pixels) {
        tiling::blit(
            &mut full,
            w,
            h,
            tile.x,
            tile.y,
            tile.width,
            tile.height,
            &data,
        );
    }
    let blit = BlitPipeline::new(ctx, wgpu::TextureFormat::Rgba8Unorm);
    for flip in 0..8 {
        let orientation = photo_core::orientation::Orientation::from_libraw_flip(flip);
        let (expected, ow, oh) = orientation.apply_rgba8(full.clone(), w, h);
        let dest = render_target(ctx, ow, oh, wgpu::TextureFormat::Rgba8Unorm);
        let view = dest.create_view(&Default::default());
        blit.draw_oriented(
            ctx,
            &targets,
            &view,
            (ow, oh),
            &[(0, 0), (16, 0)],
            ((w, h), (0.0, 0.0, ow as f32, oh as f32)),
            orientation,
        )
        .unwrap();
        let actual = read_texture(ctx, &dest);
        assert!(
            actual
                .iter()
                .zip(&expected)
                .all(|(a, b)| a.abs_diff(*b) <= 1),
            "방향 {flip} 표시 불일치"
        );
    }
}

/// 여덟 방향의 회전·자르기 표시가 공통 CPU 출력과 일치한다.
#[test]
fn edited_blit_matches_rotated_cropped_export() {
    let _readback = READBACK_LOCK.lock().expect("블릿 readback 직렬화");
    let Some(owned_ctx) = context() else {
        return;
    };
    let ctx = &owned_ctx;
    let pipeline = DevelopPipeline::new(ctx);
    let (w, h) = (48, 32);
    let frame = frame(w, h, positional_data(w, h));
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
            width: 32,
            height: h,
        },
    ];
    let uploads = tiles
        .iter()
        .map(|tile| pipeline.upload(ctx, &frame, *tile, 1).unwrap())
        .collect::<Vec<_>>();
    let targets = pipeline
        .create_targets(ctx, &frame.metadata, &tiles, &uploads)
        .unwrap();
    pipeline
        .render_frame(ctx, &frame.metadata, DevelopParams::default(), &targets)
        .unwrap();
    let pixels = pipeline.read_frame(ctx, &targets).unwrap();
    let mut full = vec![0; (w * h * 4) as usize];
    for (tile, data) in tiles.iter().zip(pixels) {
        tiling::blit(
            &mut full,
            w,
            h,
            tile.x,
            tile.y,
            tile.width,
            tile.height,
            &data,
        );
    }
    let blit = BlitPipeline::new(ctx, wgpu::TextureFormat::Rgba8Unorm);
    for angle in [-23.0, 0.0, 17.0] {
        for flip in 0..8 {
            let orientation = photo_core::orientation::Orientation::from_libraw_flip(flip);
            let (expected, ow, oh) = orientation.apply_rgba8(full.clone(), w, h);
            let mut spec = photo_core::edit::EditSpec::neutral();
            spec.set_adjustments([0.0, 0.0, 0.1, 0.15, 0.9, 0.85, angle]);
            let (expected, ow, oh) = photo_core::geometry::Geometry::new(ow, oh, &spec)
                .apply(expected, ow, oh)
                .unwrap();
            let dest = render_target(ctx, ow, oh, wgpu::TextureFormat::Rgba8Unorm);
            let view = dest.create_view(&Default::default());
            blit.draw_edited(
                ctx,
                &targets,
                &view,
                (ow, oh),
                &[(0, 0), (16, 0)],
                ((w, h), (0.0, 0.0, ow as f32, oh as f32)),
                orientation,
                &spec,
                (0, 0, ow, oh),
            )
            .unwrap();
            let actual = read_texture(ctx, &dest);
            let (source_w, source_h) = orientation.output_size(w, h);
            let geometry = photo_core::geometry::Geometry::new(source_w, source_h, &spec);
            for (index, (a, b)) in actual
                .as_chunks::<4>()
                .0
                .iter()
                .zip(expected.as_chunks::<4>().0.iter())
                .enumerate()
            {
                if a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1) {
                    continue;
                }
                // 최근접 표본 경계에서는 GPU 보간 오차로 양옆 픽셀 중 어느 쪽도 가능하다.
                let uv = geometry.inverse([
                    ((index as u32 % ow) as f32 + 0.5) / ow as f32,
                    ((index as u32 / ow) as f32 + 0.5) / oh as f32,
                ]);
                let on_boundary = [uv[0] * source_w as f32, uv[1] * source_h as f32]
                    .iter()
                    .any(|p| (p - p.round()).abs() < 0.0001);
                assert!(
                    on_boundary,
                    "방향 {flip} 각도 {angle} 픽셀 {index}: {a:?} != {b:?}"
                );
            }
        }
    }
}

/// 원근 변형(E8) 표시: 동차 w로 그린 타일이 CPU 호모그래피 출력과 맞는다(원본 밖은 제외).
#[test]
fn edited_blit_matches_perspective_export() {
    let _readback = READBACK_LOCK.lock().expect("블릿 readback 직렬화");
    let Some(owned_ctx) = context() else {
        return;
    };
    let ctx = &owned_ctx;
    let pipeline = DevelopPipeline::new(ctx);
    let (w, h) = (48, 32);
    let frame = frame(w, h, positional_data(w, h));
    let tiles = [
        Tile {
            x: 0,
            y: 0,
            width: 24,
            height: h,
        },
        Tile {
            x: 24,
            y: 0,
            width: 24,
            height: h,
        },
    ];
    let uploads = tiles
        .iter()
        .map(|tile| pipeline.upload(ctx, &frame, *tile, 1).unwrap())
        .collect::<Vec<_>>();
    let targets = pipeline
        .create_targets(ctx, &frame.metadata, &tiles, &uploads)
        .unwrap();
    pipeline
        .render_frame(ctx, &frame.metadata, DevelopParams::default(), &targets)
        .unwrap();
    let pixels = pipeline.read_frame(ctx, &targets).unwrap();
    let mut full = vec![0; (w * h * 4) as usize];
    for (tile, data) in tiles.iter().zip(pixels) {
        tiling::blit(
            &mut full,
            w,
            h,
            tile.x,
            tile.y,
            tile.width,
            tile.height,
            &data,
        );
    }
    let mut spec = photo_core::edit::EditSpec::neutral();
    let mut ext = photo_core::extension::Extension::default();
    ext.set(photo_core::extension::Slot::TransformVertical, 0.9);
    ext.set(photo_core::extension::Slot::TransformHorizontal, -0.4);
    spec.set_extension(ext);
    let geometry = photo_core::geometry::Geometry::new(w, h, &spec);
    let (expected, ow, oh) = geometry.apply(full, w, h).unwrap();
    let blit = BlitPipeline::new(ctx, wgpu::TextureFormat::Rgba8Unorm);
    let dest = render_target(ctx, ow, oh, wgpu::TextureFormat::Rgba8Unorm);
    let view = dest.create_view(&Default::default());
    blit.draw_edited(
        ctx,
        &targets,
        &view,
        (ow, oh),
        &[(0, 0), (24, 0)],
        ((w, h), (0.0, 0.0, ow as f32, oh as f32)),
        photo_core::orientation::Orientation::NORMAL,
        &spec,
        (0, 0, ow, oh),
    )
    .unwrap();
    let actual = read_texture(ctx, &dest);
    let (mut compared, mut wrong) = (0, 0);
    for (index, (a, b)) in actual
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.as_chunks::<4>().0.iter())
        .enumerate()
    {
        let uv = geometry.inverse([
            ((index as u32 % ow) as f32 + 0.5) / ow as f32,
            ((index as u32 / ow) as f32 + 0.5) / oh as f32,
        ]);
        let inside = uv.iter().all(|v| (0.02..=0.98).contains(v));
        if !inside {
            continue;
        }
        compared += 1;
        if a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 1) {
            wrong += 1;
        }
    }
    assert!(compared > 500, "{compared}");
    // 최근접 표본 경계의 반올림 차이만 허용한다.
    assert!(wrong * 20 < compared, "원근 표시 불일치 {wrong}/{compared}");
}

/// 먼지 찾기(G6): 평평한 곳은 검정, 작은 어두운 점 둘레는 흰색으로 표시된다. 끄면 평소 표시다.
#[test]
fn visualize_spots_highlights_small_blemish() {
    let Some(ctx) = context() else { return };
    let ctx = &ctx;
    let pipeline = DevelopPipeline::new(ctx);
    let (w, h) = (32, 32);
    let data = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            if (15..17).contains(&x) && (15..17).contains(&y) {
                100
            } else {
                500
            }
        })
        .collect();
    let frame = frame(w, h, data);
    let tile = Tile {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let upload = pipeline.upload(ctx, &frame, tile, 1).unwrap();
    let targets = pipeline
        .create_targets(ctx, &frame.metadata, &[tile], &[upload])
        .unwrap();
    pipeline
        .render_frame(ctx, &frame.metadata, DevelopParams::default(), &targets)
        .unwrap();
    let blit = BlitPipeline::new(ctx, wgpu::TextureFormat::Rgba8Unorm);
    let spec = photo_core::edit::EditSpec::neutral();
    let draw = |spots: f32| {
        let dest = render_target(ctx, w, h, wgpu::TextureFormat::Rgba8Unorm);
        let view = dest.create_view(&Default::default());
        blit.draw_edited_with(
            ctx,
            &targets,
            &view,
            (w, h),
            &[(0, 0)],
            ((w, h), (0.0, 0.0, w as f32, h as f32)),
            photo_core::orientation::Orientation::NORMAL,
            &spec,
            (0, 0, w, h),
            spots,
        )
        .unwrap();
        read_texture(ctx, &dest)
    };
    let at = |pixels: &[u8], x: u32, y: u32| pixels[((y * w + x) * 4) as usize];
    let spots = draw(0.05);
    assert_eq!(at(&spots, 4, 4), 0, "평평한 곳");
    assert_eq!(at(&spots, 28, 28), 0, "평평한 곳");
    assert!(at(&spots, 15, 15) > 200, "점 {}", at(&spots, 15, 15));
    let normal = draw(0.0);
    assert!(at(&normal, 4, 4) > 60 && at(&normal, 15, 15) < at(&normal, 4, 4));
}
