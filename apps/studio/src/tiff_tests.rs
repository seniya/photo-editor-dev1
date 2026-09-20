//! TIFF 실제 GPU·대형 출력·저장 재현 검증.
use crate::tiff_export::{self, LinearPixels};
use crate::*;
use photo_core::{orientation::Orientation, raw_frame::*};
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// CPU 기준을 계산할 수 있는 중립 단색 센서 프레임을 만든다.
pub(crate) fn synthetic(width: u32, height: u32) -> RawFrame {
    RawFrame::new(
        RawMetadata {
            make: "Synthetic".into(),
            model: "TIFF precision".into(),
            orientation: Orientation::NORMAL,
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
        vec![32768; width as usize * height as usize],
        width,
    )
    .unwrap()
}

/// 디코더는 한 strip씩 읽어 대형 검증 자체가 전체 RGB16 사본을 만들지 않게 한다.
fn verify(path: &Path, size: (u32, u32), neutral: bool) {
    let mut decoder =
        tiff::decoder::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
            .unwrap();
    assert_eq!(decoder.dimensions().unwrap(), size);
    assert_eq!(decoder.colortype().unwrap(), tiff::ColorType::RGB(16));
    assert_eq!(
        decoder.get_tag_u8_vec(tiff::tags::Tag::IccProfile).unwrap(),
        tiff_export::ICC
    );
    for strip in 0..decoder.strip_count().unwrap() {
        let tiff::decoder::DecodingResult::U16(rgb) = decoder.read_chunk(strip).unwrap() else {
            panic!("RGB16 expected")
        };
        if neutral {
            assert!(rgb.iter().all(|v| v.abs_diff(48192) <= 1));
        }
    }
}

/// 60MP 원본/축소·렌즈/구도 TIFF를 실제 GPU로 기록하고 계조/자원을 측정한다.
#[test]
#[ignore = "release 60MP TIFF 자원 측정"]
fn tiff_60mp_probe() {
    large_probe(Default::default(), Default::default());
}

/// 동일 60MP 하네스로 노이즈와 렌즈 결합의 전체 출력 비용을 측정한다.
pub(crate) fn large_probe(
    denoise: photo_core::denoise::Denoise,
    sharpen: photo_core::sharpen::Sharpen,
) {
    let frame = synthetic(10000, 6000);
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let mut renderer = render::ThumbnailRenderer::default();
    for lens in [false, true] {
        let mut spec = EditSpec::neutral();
        spec.set_denoise(denoise);
        spec.set_sharpen(sharpen);
        if lens {
            spec.set_lens(photo_core::lens::Lens::new([0.3, 0.3, 0.7, 1., 1., 0.5]).unwrap());
            spec.set_adjustments([0., 0., 0.1, 0.1, 0.9, 0.9, 3.]);
        }
        let start = std::time::Instant::now();
        let pixels = renderer.export_linear(&frame, &spec, &cancel).unwrap();
        println!(
            "tiff60 lens={lens} render_seconds={:.3}",
            start.elapsed().as_secs_f64()
        );
        for edge in [0, 1600] {
            let path = dir.path().join(format!("{lens}-{edge}.tif"));
            let start = std::time::Instant::now();
            let size = tiff_export::write(
                &path,
                &pixels,
                Orientation::from_libraw_flip(6),
                &spec,
                edge,
                &cancel,
            )
            .unwrap();
            println!(
                "tiff60 lens={lens} edge={edge} size={size:?} write_seconds={:.3} bytes={}",
                start.elapsed().as_secs_f64(),
                std::fs::metadata(&path).unwrap().len()
            );
            verify(&path, size, !lens);
        }
    }
}

/// 13종 실제 RAW의 DB/XMP/재현 결과를 full 정밀 현상·축소 TIFF 바이트로 대조한다.
#[cfg(feature = "libraw")]
#[test]
#[ignore = "release 실제 RAW TIFF 재현 코퍼스"]
fn tiff_corpus_replay() {
    corpus_replay(Default::default(), Default::default());
}

/// 원본 해시·DB/XMP/별도 카탈로그 재현과 세 출력 형식의 바이트를 대조한다.
#[cfg(feature = "libraw")]
pub(crate) fn corpus_replay(
    denoise: photo_core::denoise::Denoise,
    sharpen: photo_core::sharpen::Sharpen,
) {
    use sha2::{Digest, Sha256};
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let dir = tempfile::tempdir().unwrap();
    let mut renderer = render::ThumbnailRenderer::default();
    let stop = AtomicBool::new(false);
    let mut count = 0;
    let mut rejected = 0;
    let mut paths: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| !["md", "toml"].contains(&e.to_str().unwrap_or("")))
        })
        .collect();
    paths.sort();
    for original in paths {
        let hash = Sha256::digest(std::fs::read(&original).unwrap());
        let frame = match decode(&original) {
            Ok(f) => f,
            Err(e) => {
                assert!(
                    original.file_name().unwrap().to_string_lossy()
                        == "Nikon_Z8_high_efficiency.NEF",
                    "{e}"
                );
                rejected += 1;
                continue;
            }
        };
        let raw = dir.path().join(original.file_name().unwrap());
        std::fs::copy(&original, &raw).unwrap();
        let db = dir.path().join(format!("{count}.db"));
        let mut catalog = photo_catalog::Catalog::open(&db).unwrap();
        let photo = catalog.register(&raw, &Default::default()).unwrap();
        let mut spec = EditSpec::neutral();
        spec.set_denoise(denoise);
        spec.set_sharpen(sharpen);
        spec.set_exposure_ev(-0.3);
        spec.set_hsl_band(1, 0.02, 0.1, -0.05);
        spec.set_lens(photo_core::lens::Lens::new([-0.15, 0.3, 0.7, 0.5, 1., 0.5]).unwrap());
        spec.set_adjustments([0., 0., 0.1, 0.1, 0.9, 0.9, 2.]);
        let revision = catalog
            .save(&photo.id, photo.revision, &spec, &Default::default())
            .unwrap();
        catalog.sync_xmp(&photo.id, revision).unwrap();
        drop(catalog);
        let mut catalog = photo_catalog::Catalog::open(&db).unwrap();
        let photo = catalog.load(&photo.id).unwrap();
        let xmp = photo_catalog::xmp::parse(&std::fs::read(raw.with_extension("xmp")).unwrap())
            .unwrap()
            .spec;
        let record_path = dir.path().join(format!("{count}.json"));
        replay::run(
            &mut catalog,
            replay::Job {
                id: 1,
                photo: photo.clone(),
                cancel: Arc::new(AtomicBool::new(false)),
                task: replay::Task::Save {
                    destination: record_path.clone(),
                    record: replay::Record::new(
                        &spec,
                        "TIFF corpus",
                        &export::Options {
                            format: export::Format::Tiff16,
                            ..Default::default()
                        },
                    ),
                },
            },
            &stop,
        )
        .unwrap();
        let record = replay::Record::read(&record_path).unwrap();
        let mut other =
            photo_catalog::Catalog::open(&dir.path().join(format!("other-{count}.db"))).unwrap();
        let target = other.register(&raw, &Default::default()).unwrap();
        let restored = replay::run(
            &mut other,
            replay::Job {
                id: 2,
                photo: target,
                cancel: Arc::new(AtomicBool::new(false)),
                task: replay::Task::Verify(record),
            },
            &stop,
        )
        .unwrap()
        .unwrap()
        .spec()
        .unwrap();
        let specs = [spec, photo.spec, xmp, restored];
        // 모든 RAW의 네 저장 경로가 동일한 명세인지 먼저 검사한다. 선명화 원본 현상은
        // 고비용이므로 반복 GPU/파일 대조는 DJI에 집중하고 나머지는 세 형식 출력을 검증한다.
        assert!(specs.iter().all(|value| *value == spec));
        let stages = if !sharpen.is_identity() && original.file_name().unwrap() != "DJI_FC6310.DNG"
        {
            1
        } else {
            4
        };
        let mut expected = None;
        let mut encoded = std::collections::BTreeMap::new();
        for (stage, spec) in specs.iter().take(stages).enumerate() {
            let pixels = renderer.export_linear(&frame, spec, &stop).unwrap();
            let path = dir.path().join(format!("{count}-{stage}.tif"));
            let size =
                tiff_export::write(&path, &pixels, frame.metadata.orientation, spec, 320, &stop)
                    .unwrap();
            verify(&path, size, false);
            if !denoise.is_identity() || !sharpen.is_identity() {
                let image = renderer.export(&frame, spec, 320, &stop).unwrap();
                for format in [export::Format::Png, export::Format::Jpeg] {
                    let output = dir.path().join(format!("{count}-{stage}-{format:?}.out"));
                    export::write(
                        &output,
                        image.clone(),
                        &export::Options {
                            format,
                            long_edge: 0,
                            ..Default::default()
                        },
                        &stop,
                    )
                    .unwrap();
                    let bytes = std::fs::read(output).unwrap();
                    let key = format!("{format:?}");
                    if let Some(previous) = encoded.get(&key) {
                        assert_eq!(&bytes, previous);
                    } else {
                        encoded.insert(key, bytes);
                    }
                }
            }

            let bytes = std::fs::read(path).unwrap();
            if let Some(ref previous) = expected {
                assert_eq!(&bytes, previous);
            } else {
                expected = Some(bytes);
            }
        }
        assert_eq!(hash, Sha256::digest(std::fs::read(&original).unwrap()));
        assert_eq!(hash, Sha256::digest(std::fs::read(&raw).unwrap()));
        count += 1;
        println!("tiff_corpus_ok={}", original.display());
    }
    assert_eq!((count, rejected), (13, 1));
}

/// TIFF 포맷의 8-bit 우회와 취소 후 새 파일 공개를 금지한다.
#[test]
fn tiff_rejects_eight_bit_entry_and_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.tif");
    assert!(
        export::write(
            &path,
            library::Pixels {
                width: 1,
                height: 1,
                rgba: vec![128; 4]
            },
            &export::Options {
                format: export::Format::Tiff16,
                ..Default::default()
            },
            &AtomicBool::new(false)
        )
        .is_err()
    );
    let pixels = LinearPixels {
        width: 1,
        height: 1,
        rgb: vec![0.5; 3],
    };
    assert!(
        tiff_export::write(
            &path,
            &pixels,
            Orientation::NORMAL,
            &EditSpec::neutral(),
            0,
            &AtomicBool::new(true)
        )
        .is_err()
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
