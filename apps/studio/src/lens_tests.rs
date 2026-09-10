//! 렌즈의 정밀/재현·저장·세션/사전 설정 및 실제 RAW 통합 회귀.
use crate::*;
use photo_core::lens::Lens;
use std::sync::atomic::AtomicBool;

/// 반올림 표시로 손실될 수 있는 렌즈 값과 구도를 포함한 명세를 만든다.
fn spec() -> EditSpec {
    let mut spec = EditSpec::neutral();
    spec.set_lens(Lens::new([-0.123_456_79, 0.3, 0.7, 1.234_567_9, 1.25, 0.6]).unwrap());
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
                    "lens fixture",
                    &export::Options::default(),
                ),
            },
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    replay::Record::read(&path).unwrap()
}

/// 신구 숫자/재현 형식, 오류의 원자 거부, undo와 사진별 렌즈 보존을 확인한다.
#[test]
fn lens_precision_replay_legacy_history_and_presets() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("raw");
    std::fs::write(&raw, b"lens fixture").unwrap();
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
    for version in [1, 2] {
        let mut legacy = good.clone();
        legacy["version"] = version.into();
        legacy["values"].as_array_mut().unwrap().truncate(32);
        input.paste = legacy.to_string();
        input.review().unwrap();
        assert_eq!(input.result().unwrap().lens(), Lens::default());
    }
    let before = input.result().unwrap();
    let mut bad = good.clone();
    bad["values"][32] = serde_json::json!(0.51);
    input.paste = bad.to_string();
    assert!(input.review().is_err());
    assert_eq!(input.result().unwrap(), before);
    let record = record(&mut catalog, &photo, dir.path().join("record.json"));
    assert_eq!(record.spec().unwrap(), spec);
    let mut legacy = serde_json::to_value(&record).unwrap();
    legacy["version"] = 1.into();
    legacy["values"].as_array_mut().unwrap().truncate(32);
    let legacy: replay::Record = serde_json::from_value(legacy).unwrap();
    assert_eq!(legacy.spec().unwrap().lens(), Lens::default());
    let mut history = history::History::default();
    history.observe(&photo.id, EditSpec::neutral(), false);
    history.observe(&photo.id, spec, false);
    assert_eq!(history.undo(&photo.id), Some(EditSpec::neutral()));
    assert_eq!(history.redo(&photo.id), Some(spec));
    let definition =
        user_presets::Definition::capture("색감".into(), [true; 3], &EditSpec::neutral());
    for strength in [0, 50, 100] {
        assert_eq!(
            definition.apply(&spec, strength).unwrap().lens(),
            spec.lens()
        );
    }
    let source = batch_review::Source::Clipboard {
        spec: Box::new(spec),
        name: "fixture".into(),
        groups: photo_core::copy_edits::CopyGroups {
            lens: true,
            ..Default::default()
        },
    };
    let stored = batch_history::Source::capture(Some(&source));
    let stored: batch_history::Source =
        serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap();
    assert!(stored.label().contains("수동 렌즈"));
    assert!(
        stored
            .retry(&[], Some(spec), "fixture", Default::default())
            .is_err()
    );
}

/// 실제 DJI의 렌즈 맞춤 프리뷰는 낮춘 해상도에서 반복 타깃을 재사용하며 p95 16ms를 검증한다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "독립 release GPU 응답성 측정"]
fn lens_preview_performance() {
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
        "lens_fit_p95_ms={:.3} scale={} size={}x{} resident_bytes={}",
        times[28],
        photo.plan.scale(),
        photo.plan.out_width(),
        photo.plan.out_height(),
        photo.targets.resident_byte_size()
    );
    assert!(times[28] < 16.0, "렌즈 맞춤 프리뷰 p95 예산 초과");
    photo.render(&gpu, &pipeline, &EditSpec::neutral()).unwrap();
    assert_eq!(photo.plan.scale(), original_scale);
}

/// 보유 RAW 전체의 렌즈 저장/재시작/XMP/별도 카탈로그 재현과 원본 불변을 실제 GPU로 확인한다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "실제 14 RAW 렌즈 통합·출력 표본을 명시 실행"]
fn lens_corpus_restarts_replays_and_exports() {
    use sha2::{Digest, Sha256};
    let started = std::time::Instant::now();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let dir = tempfile::tempdir().unwrap();
    let gpu = photo_gpu::GpuContext::for_tests().expect("실제 GPU 필요");
    let pipeline = photo_gpu::DevelopPipeline::new(&gpu);
    let mut success = 0;
    let mut rejected = 0;
    let mut paths: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| !["md", "toml"].contains(&e.to_str().unwrap_or("")))
        })
        .collect();
    paths.sort();
    for original in paths {
        let hash = Sha256::digest(std::fs::read(&original).unwrap());
        let frame = match decode(&original) {
            Ok(frame) => Arc::new(frame),
            Err(error) => {
                assert!(
                    original
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .contains("high_efficiency"),
                    "{error}"
                );
                rejected += 1;
                continue;
            }
        };
        let raw = dir.path().join(original.file_name().unwrap());
        std::fs::copy(&original, &raw).unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut catalog = photo_catalog::Catalog::open(&db).unwrap();
        let photo = catalog.register(&raw, &Default::default()).unwrap();
        let mut photo = catalog
            .initialize_state(
                &photo.id,
                &EditSpec::neutral(),
                &Default::default(),
                None,
                None,
            )
            .unwrap();
        for (stage, k) in [-0.25, 0.5, 0.0].into_iter().enumerate() {
            let mut spec = spec();
            spec.set_lens(
                Lens::new([k, 0.3, 0.7, if stage == 2 { 0.0 } else { 1.25 }, 1.0, 0.4]).unwrap(),
            );
            let revision = catalog
                .save(&photo.id, photo.revision, &spec, &Default::default())
                .unwrap();
            assert_eq!(
                catalog.sync_xmp(&photo.id, revision).unwrap().status,
                photo_catalog::SyncStatus::Synced
            );
            drop(catalog);
            catalog = photo_catalog::Catalog::open(&db).unwrap();
            photo = catalog.load(&photo.id).unwrap();
            assert_eq!(photo.spec, spec);
            let parsed =
                photo_catalog::xmp::parse(&std::fs::read(raw.with_extension("xmp")).unwrap())
                    .unwrap()
                    .spec;
            assert_eq!(parsed, spec);
            let saved = record(
                &mut catalog,
                &photo,
                dir.path().join(format!("replay-{success}-{stage}.json")),
            );
            let mut other = photo_catalog::Catalog::open(&dir.path().join("other.sqlite")).unwrap();
            let target = other.register(&raw, &Default::default()).unwrap();
            let restored = replay::run(
                &mut other,
                replay::Job {
                    id: 1,
                    photo: target,
                    cancel: Arc::new(AtomicBool::new(false)),
                    task: replay::Task::Verify(saved),
                },
                &AtomicBool::new(false),
            )
            .unwrap()
            .unwrap()
            .spec()
            .unwrap();
            assert_eq!(restored, spec);
            let a = render::preview(&gpu, &pipeline, &frame, &spec, 256).unwrap();
            let b = render::preview(&gpu, &pipeline, &frame, &restored, 256).unwrap();
            assert_eq!(a.rgba, b.rgba);
            if original.file_name().unwrap() == "DJI_FC6310.DNG" && stage == 1 {
                let mut open =
                    render::OpenPhoto::build(&gpu, &pipeline, raw.clone(), frame.clone(), 1000)
                        .unwrap();
                open.render(&gpu, &pipeline, &spec).unwrap();
                let resident = open.targets.resident_byte_size();
                let mut times = Vec::new();
                for _ in 0..30 {
                    open.render(&gpu, &pipeline, &spec).unwrap();
                    times.push(open.last_render_ms);
                }
                times.sort_by(f64::total_cmp);
                println!(
                    "lens_repeat_p95_ms={:.3} resident_bytes={resident}",
                    times[28]
                );
                let mut renderer = render::ThumbnailRenderer::default();
                let output = renderer
                    .export(&frame, &spec, 0, &AtomicBool::new(false))
                    .unwrap();
                let restored_output = renderer
                    .export(&frame, &restored, 0, &AtomicBool::new(false))
                    .unwrap();
                assert_eq!(output.rgba, restored_output.rgba);
                for (name, format) in [
                    ("lens.png", export::Format::Png),
                    ("lens.jpg", export::Format::Jpeg),
                ] {
                    let output = renderer
                        .export(&frame, &spec, 320, &AtomicBool::new(false))
                        .unwrap();
                    let path = dir.path().join(name);
                    export::write(
                        &path,
                        output,
                        &export::Options {
                            format,
                            ..Default::default()
                        },
                        &AtomicBool::new(false),
                    )
                    .unwrap();
                    assert!(std::fs::metadata(path).unwrap().len() > 100);
                }
                assert!(
                    renderer
                        .export(&frame, &spec, 320, &AtomicBool::new(true))
                        .is_err()
                );
            }
        }
        assert_eq!(Sha256::digest(std::fs::read(&original).unwrap()), hash);
        assert_eq!(Sha256::digest(std::fs::read(&raw).unwrap()), hash);
        success += 1;
        println!(
            "lens_corpus_ok={}",
            original.file_name().unwrap().to_string_lossy()
        );
    }
    assert_eq!((success, rejected), (13, 1));
    println!("lens_corpus_seconds={:.3}", started.elapsed().as_secs_f64());
}
