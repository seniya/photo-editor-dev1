//! 카메라 호환성 회귀 테스트.
//!
//! 실제 RAW 파일을 대상으로 디코더가 무엇을 어디까지 처리하는지 고정한다. 여기서
//! 확인하는 것은 "이미지가 예쁘게 나오는가"가 아니라 **디코딩 결과가 이전과 달라지지
//! 않았는가**이다. LibRaw 버전을 올리거나 백엔드를 교체할 때 이 테스트가 회귀를
//! 잡아낸다(roadmap_01 W3).
//!
//! ## 코퍼스가 없으면 건너뛴다
//!
//! RAW 파일은 저장소에 커밋하지 않으므로(용량·저작권) CI와 신규 개발 환경에는 없다.
//! 파일이 없을 때 실패시키면 "테스트가 빨간 것이 정상"인 상태가 만들어져 신호가
//! 죽는다. 그래서 없으면 건너뛰고 그 사실을 출력한다.
//! 파일을 받으려면 `./scripts/fetch-corpus.sh`를 실행한다.

#![cfg(feature = "libraw")]

use std::path::{Path, PathBuf};

use photo_core::raw_frame::CfaPattern;
use photo_raw::{DecodeError, LibRawFile, RawDecoder, RawLayout};

/// 코퍼스 디렉터리 경로.
fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/test-raw")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("assets/test-raw"))
}

/// 코퍼스 파일 경로를 반환한다. 없으면 `None`이며 호출 측이 건너뛴다.
fn sample(name: &str) -> Option<PathBuf> {
    let path = corpus_dir().join(name);
    if path.exists() {
        Some(path)
    } else {
        eprintln!("건너뜀: {name} 없음 (./scripts/fetch-corpus.sh 로 받을 수 있다)");
        None
    }
}

/// Canon CR3 — 신형 압축 RAW. RawSpeed가 지원하지 않는 형식이라 디코더 선택을 좌우한다.
#[test]
fn canon_cr3_decodes() {
    let Some(path) = sample("Canon_EOS_R5m2_CRAW.CR3") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("CR3를 열 수 있어야 한다");

    let meta = file.metadata().expect("메타데이터");
    assert_eq!(meta.make, "Canon");
    assert_eq!(meta.model, "EOS R5 Mark II");
    assert_eq!((meta.sensor_width, meta.sensor_height), (8480, 5650));
    assert!(matches!(meta.cfa, CfaPattern::Bayer(_)));

    let frame = file.unpack().expect("센서 데이터 언팩");
    // 45MP급이므로 픽셀 수가 이 범위를 벗어나면 디코딩이 잘못된 것이다.
    assert!(
        (44.0..46.0).contains(&frame.metadata.megapixels()),
        "예상 밖 해상도: {:.1} MP",
        frame.metadata.megapixels()
    );
    // 블랙 레벨은 언팩 이후에 확정된다. 0이면 순서 회귀가 발생한 것이다.
    assert_eq!(
        frame.metadata.black_level.global, 512,
        "블랙 레벨이 언팩 후에도 확정되지 않았다"
    );
    assert_eq!(frame.metadata.white_level, 16383);
}

/// Canon CR3의 임베디드 프리뷰는 JPEG이 아니다 — 그리드 경로 설계에 영향을 준다.
///
/// 이 테스트는 "고쳐야 할 버그"가 아니라 **알려진 제약을 고정**하는 것이다. 언젠가
/// LibRaw가 JPEG 프리뷰를 주게 되면 이 테스트가 실패하고, 그때 그리드 경로를 단순화할
/// 수 있다는 신호가 된다.
#[test]
fn canon_cr3_preview_is_not_jpeg() {
    let Some(path) = sample("Canon_EOS_R5m2_CRAW.CR3") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("CR3를 열 수 있어야 한다");

    let entries = file.thumbnail_list();
    assert!(!entries.is_empty(), "CR3는 썸네일 목록을 제공해야 한다");

    let (bytes, info) = file.thumbnail().expect("썸네일 추출");
    assert!(!bytes.is_empty());
    assert!(
        !info.is_usable_for_grid(),
        "CR3 프리뷰가 그리드에서 바로 쓸 수 있게 되었다 — 제약이 해소되었는지 확인할 것"
    );
}

/// Nikon 무손실 압축 NEF — HE와 비교하기 위한 기준선.
#[test]
fn nikon_lossless_nef_decodes() {
    let Some(path) = sample("Nikon_Z8_lossless_14bit.NEF") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("NEF를 열 수 있어야 한다");

    let frame = file.unpack().expect("무손실 압축 NEF는 언팩되어야 한다");
    assert_eq!(frame.metadata.make, "Nikon");
    assert_eq!(frame.metadata.model, "Z 8");
    assert_eq!(frame.metadata.black_level.global, 1008);
    assert!(matches!(frame.metadata.cfa, CfaPattern::Bayer(_)));
}

/// Nikon High Efficiency NEF는 **디코딩되지 않는다** — 알려진 제약.
///
/// LibRaw 0.22.2는 NEF의 HE/HE* 압축(compression 13/14)을 태그로 인식만 하고 실제
/// 디코딩은 하지 못한다. 이는 우리 코드의 결함이 아니라 디코더의 한계이며,
/// 제품 차원의 판단이 필요한 사안이다(ADR-0004 §4, camera-matrix.md).
///
/// 이 테스트는 그 제약을 명시적으로 고정한다. LibRaw가 훗날 HE를 지원하게 되면
/// 실패하고, 그것이 곧 좋은 소식의 알림이 된다.
#[test]
fn nikon_high_efficiency_nef_is_not_decodable() {
    let Some(path) = sample("Nikon_Z8_high_efficiency.NEF") else {
        return;
    };
    // 파일을 여는 것과 메타데이터를 읽는 것은 성공한다. 그리드에는 띄울 수 있다.
    let mut file = LibRawFile::open(&path).expect("HE NEF도 열리기는 해야 한다");
    let meta = file.metadata().expect("메타데이터는 읽혀야 한다");
    assert_eq!(meta.model, "Z 8");
    assert!(file.thumbnail().is_ok(), "썸네일은 추출되어야 한다");

    // 그러나 센서 데이터 언팩은 실패한다.
    let err = file.unpack().unwrap_err();
    assert_eq!(
        err,
        DecodeError::UnsupportedFormat,
        "Nikon HE가 디코딩 가능해졌다면 제품 판단을 갱신할 것"
    );
}

/// Sony 무손실 압축 ARW — 세대별로 압축 스킴이 달라 회귀가 잦은 지점이다.
#[test]
fn sony_lossless_arw_decodes() {
    let Some(path) = sample("Sony_A1_lossless_compressed.ARW") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("ARW를 열 수 있어야 한다");

    let frame = file.unpack().expect("무손실 압축 ARW는 언팩되어야 한다");
    assert_eq!(frame.metadata.make, "Sony");
    assert_eq!(frame.metadata.model, "ILCE-1");
    assert_eq!(frame.metadata.black_level.global, 512);
    assert!(
        (49.0..51.0).contains(&frame.metadata.megapixels()),
        "예상 밖 해상도: {:.1} MP",
        frame.metadata.megapixels()
    );
}

/// Fujifilm X-Trans — 6x6 CFA로 전용 데모자이킹 경로가 필요하다.
#[test]
fn fujifilm_xtrans_raf_decodes_with_6x6_pattern() {
    let Some(path) = sample("Fujifilm_X-T50_xtrans.RAF") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("RAF를 열 수 있어야 한다");

    let frame = file.unpack().expect("RAF는 언팩되어야 한다");
    assert_eq!(frame.metadata.make, "Fujifilm");

    // X-Trans로 인식되어야 한다. 베이어로 잘못 인식하면 데모자이킹이 완전히 틀어진다.
    let CfaPattern::XTrans(pattern) = frame.metadata.cfa else {
        panic!("X-Trans로 인식되어야 한다: {:?}", frame.metadata.cfa);
    };
    // X-Trans는 6x6 안에 녹색이 20개다. 이 성질이 깨지면 패턴 변환이 잘못된 것이다.
    let greens = pattern
        .iter()
        .filter(|c| **c == photo_core::raw_frame::CfaColor::Green)
        .count();
    assert_eq!(greens, 20, "X-Trans 6x6의 녹색 개수가 20이어야 한다");
}

/// Apple linear DNG — 이미 색 분리된 데이터라 CFA 경로를 탈 수 없다.
///
/// 이것은 "지원하지 않음"이 아니라 "다른 경로가 필요함"이다. 그 구분을 코드가
/// 유지하는지 확인한다.
#[test]
fn apple_dng_reports_non_cfa_layout() {
    let Some(path) = sample("Apple_iPhone12Pro.DNG") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("DNG를 열 수 있어야 한다");

    let meta = file.metadata().expect("메타데이터");
    assert_eq!(meta.make, "Apple");
    // 이미 색 분리된 데이터이므로 데모자이킹이 필요 없다고 보고해야 한다.
    assert!(!meta.cfa.needs_demosaic());

    let err = file.unpack().unwrap_err();
    assert_eq!(
        err,
        DecodeError::UnsupportedLayout(RawLayout::Color4x16),
        "linear DNG는 4채널 레이아웃으로 보고되어야 한다"
    );
}

/// 코퍼스 전체에 대해 최소 계약을 확인한다.
///
/// 개별 테스트가 카메라별 세부를 다룬다면, 이 테스트는 **어떤 파일도 프로세스를
/// 죽이지 않는다**는 성질을 지킨다. 새 샘플을 추가했을 때 가장 먼저 깨지는 곳이다.
#[test]
fn every_sample_opens_and_reports_metadata() {
    let dir = corpus_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("건너뜀: 코퍼스 디렉터리 없음 ({})", dir.display());
        return;
    };

    let mut checked = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_uppercase();
        if !matches!(ext.as_str(), "CR3" | "NEF" | "ARW" | "RAF" | "DNG") {
            continue;
        }

        let file = LibRawFile::open(&path).unwrap_or_else(|e| {
            panic!("{}: 열기 실패 {e}", path.display());
        });
        let meta = file.metadata().unwrap_or_else(|e| {
            panic!("{}: 메타데이터 실패 {e}", path.display());
        });

        assert!(
            !meta.make.is_empty(),
            "{}: 제조사가 비어 있다",
            path.display()
        );
        assert!(meta.sensor_width > 0 && meta.sensor_height > 0);
        assert!(
            meta.white_level > 0,
            "{}: 화이트 레벨이 0이다",
            path.display()
        );
        checked += 1;
    }

    if checked == 0 {
        eprintln!("건너뜀: 코퍼스 파일 없음 (./scripts/fetch-corpus.sh 로 받을 수 있다)");
    }
}
