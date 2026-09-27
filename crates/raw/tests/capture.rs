//! 실제 코퍼스의 촬영 정보를 읽고 서로 다른 OS 시간대에서 같은 원문/검색 값을 확인한다.
#![cfg(feature = "libraw")]
use photo_raw::LibRawFile;
use std::{path::Path, process::Command};

/// 매니페스트에 등록된 로컬 파일만 읽는다. 원본에 쓰지 않고 부재는 명시적으로 건너뛴다.
#[test]
fn capture_tz_child() {
    if std::env::var_os("PHOTO_CAPTURE_CHILD").is_none() {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test-raw");
    let manifest = include_str!("../../../assets/test-raw/manifest.toml");
    for name in manifest.lines().filter_map(|line| {
        line.strip_prefix("file = \"")
            .and_then(|s| s.strip_suffix('"'))
    }) {
        let path = root.join(name);
        if !path.exists() {
            println!("CAPTURE SKIP {name}");
            continue;
        }
        // libjpeg 없는 빌드는 손실 DNG를 열기부터 거부한다(corpus.rs의 전용 검사가 확인).
        if name == "Adobe_5D3_lossy.DNG" && !photo_raw::BuildInfo::query().supports_lossy_dng() {
            println!("CAPTURE SKIP {name}");
            continue;
        }
        let file = LibRawFile::open(&path).unwrap();
        let capture = file.capture_metadata().unwrap();
        assert!(capture.errors.is_empty(), "{name}: {:?}", capture.errors);
        assert!(capture.time.errors.is_empty(), "{name}: {:?}", capture.time);
        assert!(capture.iso.is_some(), "{name}: ISO 회귀");
        assert_eq!(
            capture.time.local.is_some(),
            !name.starts_with("Sigma_"),
            "{name}: 촬영일 회귀"
        );
        assert_eq!(
            capture.time.offset_minutes.is_some(),
            // Adobe_는 Canon 5D Mark III 원본을 변환한 DNG라 원본처럼 오프셋이 없다.
            !["Canon_5D_", "DJI_", "Sigma_", "Hasselblad_", "Adobe_"]
                .iter()
                .any(|prefix| name.starts_with(prefix)),
            "{name}: 오프셋 회귀"
        );
        assert_eq!(
            capture.lens.is_some(),
            !["DJI_", "Sigma_", "Hasselblad_"]
                .iter()
                .any(|prefix| name.starts_with(prefix)),
            "{name}: 렌즈 회귀"
        );
        println!("CAPTURE {name}: {capture:?}");
    }
}

/// 프로세스 시작 때 TZ를 바꿔 LibRaw의 mktime 영향까지 포함해 회귀를 잡는다.
#[test]
fn capture_is_independent_of_process_timezone() {
    let mut baseline = None;
    for timezone in ["UTC0", "KST-9", "EST5"] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "capture_tz_child", "--nocapture"])
            .env("PHOTO_CAPTURE_CHILD", "1")
            .env("TZ", timezone)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let text = String::from_utf8(output.stdout).unwrap();
        let records = text
            .lines()
            .filter(|line| line.starts_with("CAPTURE "))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!records.is_empty());
        if let Some(expected) = &baseline {
            assert_eq!(&records, expected, "TZ={timezone}");
        } else {
            println!("{records}");
            baseline = Some(records);
        }
    }
}
