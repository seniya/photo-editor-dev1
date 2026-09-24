//! 로드맵 32 가시 영역·미리보기·출력 취소의 통합 회귀.
use crate::*;
use photo_core::raw_frame::*;

/// 100% 가시 영역과 CPU 좌표를 검증할 수 있는 단일 채널 합성 사진을 만든다.
pub(super) fn frame(width: u32, height: u32) -> Arc<RawFrame> {
    crate::gpu_check::sample_frame(width, height)
}

/// 작은 팬은 같은 영역을 유지하며 회전/방향/배율 변화에도 원본 범위를 벗어나지 않는다.
#[test]
fn viewport_bounds_follow_pan_orientation_and_crop() {
    let mut frame = frame(3000, 1800);
    let canvas = egui::Rect::from_min_size(egui::pos2(0., 60.), egui::vec2(800., 500.));
    let mut view = view::ViewState {
        native: true,
        ..Default::default()
    };
    let spec = EditSpec::neutral();
    let initial = render::visible_region(&frame, &spec, &view, canvas, 1.);
    assert!(initial.width <= 1824 && initial.height <= 1524);
    view.pan = egui::vec2(1., 1.);
    assert_eq!(
        initial,
        render::visible_region(&frame, &spec, &view, canvas, 1.)
    );
    view.pan = egui::vec2(900., 0.);
    assert_ne!(
        initial,
        render::visible_region(&frame, &spec, &view, canvas, 1.)
    );
    for flip in 0..8 {
        Arc::get_mut(&mut frame).unwrap().metadata.orientation =
            photo_core::orientation::Orientation::from_libraw_flip(flip);
        let mut spec = EditSpec::neutral();
        assert!(spec.set_adjustments([0., 0., 0.1, 0.15, 0.9, 0.85, 7.]));
        for ppp in [1., 1.5, 2.] {
            let r = render::visible_region(&frame, &spec, &view, canvas, ppp);
            assert!(r.width > 0 && r.height > 0 && r.x + r.width <= 3000 && r.y + r.height <= 1800);
        }
    }
}

/// 100%는 가시 타일만 현상하고 팬·사진/맞춤 전환 후 출력 좌표와 픽셀을 유지한다.
#[test]
fn native_viewport_renders_only_visible_tiles_and_returns_to_fit() {
    let Some(ctx) = photo_gpu::GpuContext::for_tests() else {
        return;
    };
    let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
    let frame = frame(3000, 1800);
    let mut photo = render::OpenPhoto::build(
        &ctx,
        &pipeline,
        PathBuf::from("viewport.raw"),
        frame.clone(),
        800,
    )
    .unwrap();
    let mut spec = EditSpec::neutral();
    spec.set_denoise(photo_core::denoise::Denoise::new([0.4, 0.3, 0.6]).unwrap());
    spec.set_sharpen(photo_core::sharpen::Sharpen::new([0.8, 3., 0.]).unwrap());
    for x in [512, 1536, 512] {
        photo.built_for_width = 3000;
        photo.requested_viewport = Some(photo_gpu::Tile {
            x,
            y: 512,
            width: 512,
            height: 512,
        });
        photo.render(&ctx, &pipeline, &spec).unwrap();
        assert_eq!(photo.plan.scale(), 1);
        assert_eq!(
            photo
                .plan
                .tiles()
                .iter()
                .map(|t| t.pixel_count())
                .sum::<u64>(),
            512 * 512
        );
        let pixels = pipeline.read_frame(&ctx, &photo.targets).unwrap();
        for (tile, data) in photo.plan.render_tiles().into_iter().zip(pixels) {
            let expected = pipeline
                .render_tile(&ctx, &frame, photo.params(&spec), tile)
                .unwrap();
            assert_eq!(data, expected);
        }
        assert!(photo.targets.resident_byte_size() < 512 * 1024 * 1024);
    }
    photo.requested_viewport = None;
    photo.built_for_width = 800;
    photo.render(&ctx, &pipeline, &spec).unwrap();
    assert!(photo.plan.scale() > 1);
    assert_eq!(
        photo
            .plan
            .tiles()
            .iter()
            .map(|t| t.pixel_count())
            .sum::<u64>(),
        u64::from(photo.plan.out_width()) * u64::from(photo.plan.out_height())
    );
}

/// 활성 디테일 출력의 사전 취소는 CPU/GPU 결과를 공개하지 않는다.
#[test]
fn detail_export_cancel_preserves_followup_render() {
    let Some(ctx) = photo_gpu::GpuContext::for_tests() else {
        return;
    };
    let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
    let frame = frame(67, 53);
    let tile = photo_gpu::Tile {
        x: 0,
        y: 0,
        width: 67,
        height: 53,
    };
    let p = photo_gpu::DevelopParams {
        sharpen: photo_core::sharpen::Sharpen::new([1., 3., 0.]).unwrap(),
        ..Default::default()
    };
    assert!(
        pipeline
            .render_tile_cancellable(&ctx, &frame, p, tile, &|| true)
            .is_err()
    );
    let pixels = pipeline
        .render_tile_cancellable(&ctx, &frame, p, tile, &|| false)
        .unwrap();
    assert_eq!(pixels.len(), 67 * 53 * 4);
}

/// 실제 RAW의 초기 준비·톤/선명화/노이즈 조작을 분리 측정하며 해상도와 자원을 함께 보고한다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "release 실제 RAW 디테일 단계 응답성"]
fn detail_preview_cost_probe() {
    let ctx = photo_gpu::GpuContext::for_tests().expect("실제 GPU 필요");
    let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
    pipeline.prepare_detail(&ctx);
    for name in ["DJI_FC6310.DNG", "Sony_A4_owner_sample.ARW"] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw")
            .join(name);
        let frame = Arc::new(decode(&path).unwrap());
        let mut photo = render::OpenPhoto::build(&ctx, &pipeline, path, frame, 1000).unwrap();
        let mut spec = EditSpec::neutral();
        spec.set_denoise(photo_core::denoise::Denoise::new([0.4, 0.3, 0.6]).unwrap());
        spec.set_sharpen(photo_core::sharpen::Sharpen::new([0.8, 3., 0.]).unwrap());
        photo.render(&ctx, &pipeline, &spec).unwrap();
        println!(
            "detail_probe file={name} cold_ms={:.3} size={}x{} scale={}",
            photo.last_render_ms,
            photo.plan.out_width(),
            photo.plan.out_height(),
            photo.plan.scale()
        );
        assert!(photo.plan.out_width() >= 800);
        for mode in ["tone", "sharpen", "denoise"] {
            let mut times = Vec::new();
            for i in 0..16 {
                match mode {
                    "tone" => spec.set_exposure_ev(i as f32 * 0.02),
                    "sharpen" => spec.set_sharpen(
                        photo_core::sharpen::Sharpen::new([0.5 + i as f32 * 0.02, 3., 0.]).unwrap(),
                    ),
                    _ => spec.set_denoise(
                        photo_core::denoise::Denoise::new([0.3 + i as f32 * 0.02, 0.4, 0.6])
                            .unwrap(),
                    ),
                };
                photo.render(&ctx, &pipeline, &spec).unwrap();
                if i > 0 {
                    times.push(photo.last_render_ms);
                }
            }
            times.sort_by(f64::total_cmp);
            println!(
                "detail_probe file={name} mode={mode} p95_ms={:.3} resident={} cache={}",
                times[14],
                photo.targets.resident_byte_size(),
                photo.targets.detail_cache_byte_size()
            );
            if mode == "tone" {
                assert!(times[14] < 16.0);
            }
        }
    }
}

/// 같은 명세는 계산하지 않지만 취소·새 값·영역 변경은 정확히 처리한다.
#[test]
fn repeated_preview_preserves_pixels_and_cancellation() {
    let Some(ctx) = photo_gpu::GpuContext::for_tests() else {
        return;
    };
    let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
    let frame = frame(96, 64);
    let mut photo =
        render::OpenPhoto::build(&ctx, &pipeline, "repeat.raw".into(), frame, 96).unwrap();
    let mut spec = EditSpec::neutral();
    spec.set_denoise(photo_core::denoise::Denoise::new([0.4, 0.3, 0.6]).unwrap());
    photo.render(&ctx, &pipeline, &spec).unwrap();
    let before = pipeline.read_frame(&ctx, &photo.targets).unwrap();
    let bytes = photo.targets.resident_byte_size();
    photo.render(&ctx, &pipeline, &spec).unwrap();
    assert_eq!(photo.last_render_ms, 0.0);
    assert_eq!(photo.targets.resident_byte_size(), bytes);
    assert_eq!(pipeline.read_frame(&ctx, &photo.targets).unwrap(), before);
    assert!(
        photo
            .render_cancellable(&ctx, &pipeline, &spec, &|| true)
            .is_err()
    );
    spec.set_exposure_ev(1.0);
    photo.render(&ctx, &pipeline, &spec).unwrap();
    assert!(photo.last_render_ms > 0.0);
    assert_ne!(pipeline.read_frame(&ctx, &photo.targets).unwrap(), before);
    photo.requested_viewport = Some(photo_gpu::Tile {
        x: 0,
        y: 0,
        width: 96,
        height: 64,
    });
    photo.render(&ctx, &pipeline, &spec).unwrap();
    assert!(photo.last_render_ms > 0.0);
    photo.render(&ctx, &pipeline, &spec).unwrap();
    assert_eq!(photo.last_render_ms, 0.0);
}

/// 실제 Sony/DJI 1/4 미리보기의 NR 전체 재계산과 NR 끔을 GPU 완료까지 잰다(로드맵120 D2).
#[cfg(feature = "libraw")]
#[test]
#[ignore = "release 실제 RAW NR 단계 비용 비교"]
fn real_raw_denoise_stage_probe() {
    let ctx = photo_gpu::GpuContext::for_tests().expect("실제 GPU 필요");
    let pipeline = photo_gpu::DevelopPipeline::new(&ctx);
    pipeline.prepare_detail(&ctx);
    for name in ["DJI_FC6310.DNG", "Sony_A4_owner_sample.ARW"] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/test-raw")
            .join(name);
        let frame = Arc::new(decode(&path).unwrap());
        let meta = &frame.metadata;
        println!(
            "stage_probe file={name} active={}x{} cfa={:?} black_pattern={:?}",
            meta.active_area.width, meta.active_area.height, meta.cfa, meta.black_level
        );
        // 같은 센서를 한 타일·균일 블랙으로 바꿔 타일 분할과 블랙 패턴의 몫을 가른다.
        let scale = 4;
        let tile = photo_gpu::Tile {
            x: meta.active_area.left,
            y: meta.active_area.top,
            width: meta.active_area.width / scale,
            height: meta.active_area.height / scale,
        };
        let mut uniform = (*frame).clone();
        uniform.metadata.black_level = BlackLevel::uniform(3196, [0; 4]);
        for (label, raw) in [("single", &*frame), ("single_uniform_black", &uniform)] {
            let upload = pipeline.upload(&ctx, raw, tile, scale).unwrap();
            let targets = pipeline
                .create_targets(&ctx, &raw.metadata, &[tile], &[upload])
                .unwrap();
            let params = photo_gpu::DevelopParams {
                scale,
                denoise: photo_core::denoise::Denoise::new([0.4, 0.3, 0.6]).unwrap(),
                ..Default::default()
            };
            let mut times = Vec::new();
            for i in 0..13 {
                targets.clear_detail_cache();
                let start = std::time::Instant::now();
                pipeline
                    .render_frame(&ctx, &raw.metadata, params, &targets)
                    .unwrap();
                ctx.device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: None,
                    })
                    .unwrap();
                if i > 0 {
                    times.push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            times.sort_by(f64::total_cmp);
            println!(
                "stage_probe file={name} mode=nr_full_{label} p50_ms={:.3} p95_ms={:.3}",
                times[6], times[11]
            );
        }
        let mut photo =
            render::OpenPhoto::build(&ctx, &pipeline, path, frame.clone(), 1000).unwrap();
        println!(
            "stage_probe file={name} plan_tiles={}",
            photo.plan.render_tiles().len()
        );
        let mut spec = EditSpec::neutral();
        let wait = || {
            ctx.device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                })
                .unwrap();
        };
        // nr_wb: NR을 켠 채 WB 슬라이더를 움직이는 실제 조작(캐시는 비우지 않는다, roadmap_121 B4).
        for mode in ["nr_off", "nr_full", "nr_wb"] {
            let mut times = Vec::new();
            for i in 0..13 {
                spec.set_exposure_ev(0.01 * i as f32);
                if mode == "nr_full" {
                    spec.set_denoise(photo_core::denoise::Denoise::new([0.4, 0.3, 0.6]).unwrap());
                    photo.targets.clear_detail_cache();
                }
                if mode == "nr_wb" {
                    spec.set_exposure_ev(0.0);
                    spec.set_wb(0.02 * (1 + i % 2) as f32, 0.0);
                }
                let start = std::time::Instant::now();
                photo.render(&ctx, &pipeline, &spec).unwrap();
                wait();
                if i > 0 {
                    times.push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            times.sort_by(f64::total_cmp);
            println!(
                "stage_probe file={name} mode={mode} scale={} p50_ms={:.3} p95_ms={:.3} cache={}",
                photo.plan.scale(),
                times[6],
                times[11],
                photo.targets.detail_cache_byte_size()
            );
        }
    }
}
