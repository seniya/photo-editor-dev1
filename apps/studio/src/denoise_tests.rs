//! 노이즈의 정밀/재현·저장·세션/사전 설정 및 실제 RAW 통합 회귀.
use crate::*;
use photo_core::denoise::Denoise;
use std::sync::atomic::AtomicBool;

/// 반올림 표시로 손실될 수 있는 노이즈 값과 구도를 포함한 명세를 만든다.
fn spec() -> EditSpec {
    let mut spec = EditSpec::neutral();
    spec.set_denoise(Denoise::new([0.123_456_79, 0.8, 0.6]).unwrap());
    spec.set_adjustments([0.1, -0.1, 0.1, 0.15, 0.9, 0.85, 3.5]);
    spec.set_exposure_ev(-0.25);
    spec
}

/// 같은 원본의 재현 기록을 작업 API로 만들며 실제 해시/크기는 worker 계약으로 채운다.
fn record(
    catalog: &mut photo_catalog::Catalog,
    photo: &photo_catalog::Photo,
    path: PathBuf,
) -> replay::Record {
    replay::run(
        catalog,
        replay::Job {
            id: 1,
            photo: photo.clone(),
            cancel: Arc::new(AtomicBool::new(false)),
            task: replay::Task::Save {
                destination: path.clone(),
                record: replay::Record::new(
                    &photo.spec,
                    "denoise fixture",
                    &export::Options::default(),
                ),
            },
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    replay::Record::read(&path).unwrap()
}

/// 신구 숫자/재현 형식, 오류의 원자 거부, undo와 사진별 노이즈 보존을 확인한다.
#[test]
fn denoise_precision_replay_legacy_history_and_presets() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("raw");
    std::fs::write(&raw, b"denoise fixture").unwrap();
    let mut catalog = photo_catalog::Catalog::open(&dir.path().join("db")).unwrap();
    let photo = catalog.register(&raw, &Default::default()).unwrap();
    let spec = spec();
    catalog
        .save(&photo.id, photo.revision, &spec, &Default::default())
        .unwrap();
    let photo = catalog.load(&photo.id).unwrap();
    let mut input = precision::Precision::new(photo.id.clone(), EditSpec::neutral());
    input.paste = precision::Precision::new(photo.id.clone(), spec)
        .copy()
        .unwrap();
    input.review().unwrap();
    assert_eq!(input.result().unwrap(), spec);
    let good: serde_json::Value = serde_json::from_str(&input.paste).unwrap();
    for version in [1, 2, 3] {
        let mut legacy = good.clone();
        legacy["version"] = version.into();
        legacy["values"]
            .as_array_mut()
            .unwrap()
            .truncate(if version == 3 { 38 } else { 32 });
        input.paste = legacy.to_string();
        input.review().unwrap();
        assert_eq!(input.result().unwrap().denoise(), Denoise::default());
    }
    let before = input.result().unwrap();
    let mut bad = good.clone();
    bad["values"][38] = serde_json::json!(1.01);
    input.paste = bad.to_string();
    assert!(input.review().is_err());
    assert_eq!(input.result().unwrap(), before);
    let record = record(&mut catalog, &photo, dir.path().join("record.json"));
    assert_eq!(record.spec().unwrap(), spec);
    for version in 1..=3 {
        let mut legacy = serde_json::to_value(&record).unwrap();
        legacy["version"] = version.into();
        legacy["values"]
            .as_array_mut()
            .unwrap()
            .truncate(if version >= 2 { 38 } else { 32 });
        let legacy: replay::Record = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.spec().unwrap().denoise(), Denoise::default());
    }
    let mut history = history::History::default();
    history.observe(&photo.id, EditSpec::neutral(), false);
    history.observe(&photo.id, spec, false);
    assert_eq!(history.undo(&photo.id), Some(EditSpec::neutral()));
    assert_eq!(history.redo(&photo.id), Some(spec));
    let definition =
        user_presets::Definition::capture("색감".into(), [true; 3], &EditSpec::neutral());
    for strength in [0, 50, 100] {
        assert_eq!(
            definition.apply(&spec, strength).unwrap().denoise(),
            spec.denoise()
        );
    }
    let source = batch_review::Source::Clipboard {
        spec: Box::new(spec),
        name: "fixture".into(),
        groups: photo_core::copy_edits::CopyGroups {
            denoise: true,
            ..Default::default()
        },
    };
    let stored = batch_history::Source::capture(Some(&source));
    let stored: batch_history::Source =
        serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap();
    assert!(stored.label().contains("노이즈 감소"));
    assert!(
        stored
            .retry(&[], Some(spec), "fixture", Default::default())
            .is_err()
    );
}

/// 실제 13종 RAW의 노이즈/렌즈·저장·재현·JPEG/PNG/TIFF와 원본 보존을 검증한다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "release 실제 RAW 노이즈 감소 코퍼스"]
fn denoise_corpus_replay() {
    crate::tiff_tests::corpus_replay(Denoise::new([0.65, 0.8, 0.4]).unwrap(), Default::default());
}
/// 60MP 원본과 1600 출력의 노이즈/렌즈 결합 자원을 측정한다.
#[test]
#[ignore = "release 60MP 노이즈 감소 자원 측정"]
fn denoise_60mp_probe() {
    crate::tiff_tests::large_probe(Denoise::new([0.65, 0.8, 0.4]).unwrap(), Default::default());
}

/// 실제 DJI의 노이즈 맞춤 프리뷰는 낮춘 해상도에서 반복 타깃을 재사용하며 p95 16ms를 검증한다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "독립 release GPU 응답성 측정"]
fn denoise_preview_performance() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw/DJI_FC6310.DNG");
    let frame = Arc::new(decode(&path).unwrap());
    let gpu = photo_gpu::GpuContext::for_tests().expect("실제 GPU 필요");
    let pipeline = photo_gpu::DevelopPipeline::new(&gpu);
    let mut photo = render::OpenPhoto::build(&gpu, &pipeline, path, frame, 1000).unwrap();
    let original_scale = photo.plan.scale();
    let spec = spec();
    photo.render(&gpu, &pipeline, &spec).unwrap();
    assert!(photo.plan.scale() >= original_scale);
    let mut times = Vec::new();
    for index in 0..40 {
        photo.render(&gpu, &pipeline, &spec).unwrap();
        if index >= 10 {
            times.push(photo.last_render_ms);
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "denoise_fit_p95_ms={:.3} scale={} size={}x{} resident_bytes={}",
        times[28],
        photo.plan.scale(),
        photo.plan.out_width(),
        photo.plan.out_height(),
        photo.targets.resident_byte_size()
    );
    assert!(times[28] < 16.0, "노이즈 맞춤 프리뷰 p95 예산 초과");
    photo.render(&gpu, &pipeline, &EditSpec::neutral()).unwrap();
    assert_eq!(photo.plan.scale(), original_scale);
}

/// 노이즈/렌즈 단독 선택도 빈 출처로 오인하지 않고 검토·재시도까지 전달한다.
#[test]
fn denoise_only_batch_source_is_valid() {
    use photo_core::copy_edits::CopyGroups;
    let empty = CopyGroups {
        wb: false,
        tone: false,
        hsl: false,
        crop: false,
        lens: false,
        denoise: false,
        sharpen: false,
        masks: false,
    };
    assert!(!empty.any());
    for groups in [
        CopyGroups {
            sharpen: true,
            ..empty
        },
        CopyGroups {
            denoise: true,
            ..empty
        },
        CopyGroups {
            lens: true,
            ..empty
        },
    ] {
        let mut edits = spec();
        edits.set_sharpen(photo_core::sharpen::Sharpen::new([1.2, 3.0, 0.01]).unwrap());
        edits.set_lens(photo_core::lens::Lens::new([0.2, 0.3, 0.7, 0.5, 1.0, 0.5]).unwrap());
        let source = batch_review::Source::Clipboard {
            spec: Box::new(edits),
            name: "fixture".into(),
            groups,
        };
        assert!(groups.any());
        assert!(source.valid(&[]));
        assert_eq!(
            source.apply(&EditSpec::neutral()).unwrap(),
            groups.apply(&edits, &EditSpec::neutral())
        );
        let stored = batch_history::Source::capture(Some(&source));
        assert!(
            stored
                .retry(&[], Some(edits), "fixture", groups)
                .unwrap()
                .valid(&[])
        );
        assert!(stored.retry(&[], Some(edits), "fixture", empty).is_err());
    }
}
