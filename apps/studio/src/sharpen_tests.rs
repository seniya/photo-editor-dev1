//! 노이즈의 정밀/재현·저장·세션/사전 설정 및 실제 RAW 통합 회귀.
use crate::*;
use photo_core::sharpen::Sharpen;
use std::sync::atomic::AtomicBool;

/// 반올림 표시로 손실될 수 있는 노이즈 값과 구도를 포함한 명세를 만든다.
fn spec() -> EditSpec {
    let mut spec = EditSpec::neutral();
    spec.set_sharpen(Sharpen::new([0.123_456_79, 3.0, 0.06]).unwrap());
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
                    "sharpen fixture",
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
fn sharpen_precision_replay_legacy_history_and_presets() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("raw");
    std::fs::write(&raw, b"sharpen fixture").unwrap();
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
        assert_eq!(input.result().unwrap().sharpen(), Sharpen::default());
    }
    let before = input.result().unwrap();
    let mut bad = good.clone();
    bad["values"][41] = serde_json::json!(2.01);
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
        assert_eq!(legacy.spec().unwrap().sharpen(), Sharpen::default());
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
            definition.apply(&spec, strength).unwrap().sharpen(),
            spec.sharpen()
        );
    }
    let source = batch_review::Source::Clipboard {
        spec: Box::new(spec),
        name: "fixture".into(),
        groups: photo_core::copy_edits::CopyGroups {
            sharpen: true,
            ..Default::default()
        },
    };
    let stored = batch_history::Source::capture(Some(&source));
    let stored: batch_history::Source =
        serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap();
    assert!(stored.label().contains("선명화"));
    assert!(
        stored
            .retry(&[], Some(spec), "fixture", Default::default())
            .is_err()
    );
}

/// 실제 13종 RAW의 결합 편집·DB/XMP/별도 카탈로그·세 형식 재현을 검사한다.
#[test]
#[cfg(feature = "libraw")]
#[ignore = "release 실제 RAW 비용 검사"]
fn sharpen_corpus_replay() {
    crate::tiff_tests::corpus_replay(
        photo_core::denoise::Denoise::new([0.3, 0.4, 0.6]).unwrap(),
        Sharpen::new([0.8, 2.0, 0.01]).unwrap(),
    );
}
/// 60MP 최대 반경의 원본/축소·렌즈 결합을 측정한다.
#[test]
#[ignore = "release 60MP 비용 검사"]
fn sharpen_60mp_probe() {
    crate::tiff_tests::large_probe(
        photo_core::denoise::Denoise::new([0.3, 0.4, 0.6]).unwrap(),
        Sharpen::new([0.8, 3.0, 0.01]).unwrap(),
    );
}
