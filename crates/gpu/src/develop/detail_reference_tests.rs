//! 실제 카메라 메타데이터·활성 가장자리의 선형 float 이전 셰이더 대조.
use super::*;
use photo_raw::{LibRawFile, RawDecoder};

/// 코퍼스의 각 센서 모서리/중앙에서 기존·분리 셰이더의 색/반경/경계 결과를 비교한다.
#[test]
fn actual_raw_legacy_linear_samples_match() {
    let ctx = GpuContext::for_tests().expect("실제 GPU 필요");
    let old = DevelopPipeline::legacy(&ctx, true);
    let new = DevelopPipeline::new_linear(&ctx);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let mut paths = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.is_file()
                && p.extension().and_then(|s| s.to_str()).is_some_and(|e| {
                    [
                        "arw", "dng", "cr2", "cr3", "nef", "raf", "rw2", "x3f", "3fr", "orf",
                    ]
                    .iter()
                    .any(|raw| e.eq_ignore_ascii_case(raw))
                })
        })
        .collect::<Vec<_>>();
    paths.sort();
    let mut count = 0;
    for path in paths {
        let mut raw = LibRawFile::open(&path).unwrap();
        let frame = match raw.unpack() {
            Ok(frame) => frame,
            Err(error) => {
                assert!(
                    path.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .contains("high_efficiency"),
                    "{error}"
                );
                continue;
            }
        };
        let a = frame.metadata.active_area;
        let width = 40.min(a.width);
        let height = 40.min(a.height);
        let right = a.left + a.width - width;
        let bottom = a.top + a.height - height;
        let params = DevelopParams {
            denoise: photo_core::denoise::Denoise::new([0.5, 0.6, 0.4]).unwrap(),
            sharpen: photo_core::sharpen::Sharpen::new([1.3, 3., 0.01]).unwrap(),
            lens: photo_core::lens::Lens::new([-0.1, 0.3, 0.7, 0.5, 1., 0.4]).unwrap(),
            wb_adjust: [1.1, 1., 0.9, 1.],
            exposure_ev: -0.25,
            highlight_headroom: 1.5,
            ..Default::default()
        };
        let mut worst = 0.0_f32;
        for (x, y) in [
            (a.left, a.top),
            (right, a.top),
            (a.left, bottom),
            (right, bottom),
            ((a.left + right) / 2, (a.top + bottom) / 2),
        ] {
            let tile = Tile {
                x,
                y,
                width,
                height,
            };
            let old_upload = old.upload_for_params(&ctx, &frame, tile, params).unwrap();
            let old_targets = old
                .create_targets(&ctx, &frame.metadata, &[tile], &[old_upload])
                .unwrap();
            old.render_direct(
                &ctx,
                &frame.metadata,
                params,
                &old_targets,
                &old_targets.mask_group(params.masks).unwrap(),
            )
            .unwrap();
            let before = old.read_frame(&ctx, &old_targets).unwrap().remove(0);
            let after = new.render_tile(&ctx, &frame, params, tile).unwrap();
            for (a, b) in before
                .as_chunks::<4>()
                .0
                .iter()
                .zip(after.as_chunks::<4>().0.iter())
            {
                let a = f32::from_le_bytes(*a);
                let b = f32::from_le_bytes(*b);
                assert!(a.is_finite() && b.is_finite());
                worst = worst.max((a - b).abs());
            }
        }
        println!(
            "legacy_raw={} float_max_error={worst}",
            path.file_name().unwrap().to_string_lossy()
        );
        assert!(worst <= 2e-5, "{}: {worst}", path.display());
        count += 1;
    }
    assert_eq!(count, 13);
}
