//! 카탈로그나 RAW 파일을 열지 않는 시작 진단.
use crate::*;
use photo_core::raw_frame::*;
use photo_gpu::context::startup_step;

/// 작은 합성 센서로 컴파일 성공과 실제 GPU 실행 성공을 구분한다.
pub(super) fn sample_frame(width: u32, height: u32) -> Arc<RawFrame> {
    Arc::new(
        RawFrame::new(
            RawMetadata {
                make: "Synthetic".into(),
                model: "detail viewport".into(),
                orientation: photo_core::orientation::Orientation::NORMAL,
                sensor_width: width,
                sensor_height: height,
                active_area: ActiveArea {
                    left: 0,
                    top: 0,
                    width,
                    height,
                },
                cfa: CfaPattern::Monochrome,
                colors: 1,
                black_level: BlackLevel::uniform(0, [0; 4]),
                white_level: 65535,
                color: ColorCalibration {
                    white_balance_applied: false,
                    camera_multipliers: [1.; 4],
                    reference_multipliers: [1.; 4],
                    rgb_from_camera: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
                },
                thumbnail: None,
            },
            (0..width * height)
                .map(|i| (8000 + (i % width) * 7 % 40000) as u16)
                .collect(),
            width,
        )
        .unwrap(),
    )
}

/// 현상·float 출력·화면/UI 컴파일과 실제 현상/읽기를 차례로 점검한다.
pub(super) fn run() -> Result<(), String> {
    let ctx = GpuContext::new().map_err(|e| e.to_string())?;
    println!("GPU: {}", ctx.summary());
    println!("GPU 상세: {}", ctx.startup_details());
    let pipeline = startup_step("중립 현상 컴파일", || DevelopPipeline::new(&ctx));
    startup_step("디테일 컴파일", || pipeline.prepare_detail(&ctx));
    let linear = startup_step("float 현상 컴파일", || {
        DevelopPipeline::new_linear(&ctx)
    });
    startup_step("float 디테일 컴파일", || linear.prepare_detail(&ctx));
    startup_step("큐 업로드·완료 대기", || ctx.warm_up());
    let frame = sample_frame(64, 64);
    let mut spec = EditSpec::neutral();
    for label in ["중립 실행·읽기", "디테일 실행·읽기"] {
        let pixels = startup_step(label, || {
            render::preview(&ctx, &pipeline, &frame, &spec, 256)
        })?;
        if pixels.rgba.len() != 64 * 64 * 4
            || !pixels.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
            || !pixels.rgba.as_chunks::<4>().0.iter().any(|p| p[0] > 0)
        {
            return Err(format!(
                "{label}: 합성 센서 출력이 비어 있거나 불완전합니다."
            ));
        }
        spec.set_denoise(photo_core::denoise::Denoise::new([0.4, 0.3, 0.6]).unwrap());
        spec.set_sharpen(photo_core::sharpen::Sharpen::new([0.8, 2., 0.01]).unwrap());
    }
    let pixels = startup_step("float 디테일 실행·읽기", || {
        tiff_export::render(
            &ctx,
            &linear,
            &frame,
            &spec,
            &std::sync::atomic::AtomicBool::new(false),
        )
    })?;
    if pixels.width != 64
        || pixels.height != 64
        || pixels.rgb.len() != 64 * 64 * 3
        || !pixels.rgb.iter().all(|v| v.is_finite())
        || !pixels.rgb.iter().any(|v| *v > 0.)
    {
        return Err("float 현상 결과가 비어 있거나 유효하지 않습니다.".into());
    }
    for format in [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    ] {
        startup_step(&format!("사진 표시 {format:?} 컴파일"), || {
            BlitPipeline::new(&ctx, format)
        });
        startup_step(&format!("UI 표시 {format:?} 컴파일"), || {
            egui_wgpu::Renderer::new(ctx.device(), format, egui_wgpu::RendererOptions::default())
        });
    }
    println!("GPU 점검 완료: 컴파일·합성 실행·읽기 (실제 창 present는 별도 확인)");
    Ok(())
}

/// 실제 GPU 필수 실행에서도 카탈로그 없이 진단 경로가 완주해야 한다.
#[test]
fn diagnostic_executes_synthetic_pixels() {
    if GpuContext::for_tests().is_some() {
        run().unwrap();
    }
}
