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

use photo_core::raw_frame::{CfaPattern, ThumbnailFormat};
use photo_raw::{DecodeError, LibRawFile, RawDecoder};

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
    assert!(
        frame.metadata.black_level.pattern.is_none(),
        "CR3는 스칼라 블랙 레벨을 쓴다"
    );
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
    assert!(!frame.metadata.color.white_balance_applied);
    assert_eq!(
        frame.metadata.color.effective_multipliers(),
        frame.metadata.color.camera_multipliers
    );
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

    // 블랙 레벨이 6x6 패턴으로 온다. 스칼라만 보면 0이라 차감이 전혀 일어나지 않는다.
    let black = &frame.metadata.black_level;
    assert_eq!(black.global, 0, "RAF의 스칼라 블랙은 0이다");
    let bp = black.pattern.as_ref().expect("6x6 블랙 패턴이 있어야 한다");
    assert_eq!((bp.rows(), bp.cols()), (6, 6));
    assert!(
        bp.values().iter().all(|v| *v == 1020),
        "X-T50의 블랙 패턴은 전부 1020이다"
    );
    assert_eq!(black.at(0, 0, 0), 1020);
}

/// Apple linear DNG — 이미 색 분리된 데이터라 CFA 경로를 탈 수 없다.
///
/// 이것은 "지원하지 않음"이 아니라 "다른 경로가 필요함"이다. 그 구분을 코드가
/// 유지하는지 확인한다.
#[test]
fn apple_linear_dng_decodes_as_four_channels() {
    let Some(path) = sample("Apple_iPhone12Pro.DNG") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("DNG를 열 수 있어야 한다");

    let meta = file.metadata().expect("메타데이터");
    assert_eq!(meta.make, "Apple");
    // 이미 색 분리된 데이터이므로 데모자이킹이 필요 없다고 보고해야 한다.
    assert!(!meta.cfa.needs_demosaic());

    // 이제 다채널 경로로 언팩된다. 이전에는 `UnsupportedLayout(Color4x16)`으로
    // 거부했고, 그 테스트가 깨진 것이 **좋은 소식**이었다 — 제약이 해소된 신호다.
    let frame = file.unpack().expect("linear DNG가 언팩되어야 한다");
    assert_eq!(frame.channels(), 4, "linear DNG는 화소당 4채널이다");
    assert_eq!(
        frame.stride(),
        frame.metadata.sensor_width * 4,
        "한 행은 폭 × 채널 수만큼의 값을 갖는다"
    );
    assert_eq!(
        frame.data().len(),
        (frame.metadata.sensor_width * frame.metadata.sensor_height * 4) as usize
    );

    // 메타데이터가 보고하는 유효 채널 수는 4가 아니라 3이다. LibRaw는 버퍼를 항상
    // 4채널로 두고 `colors`로 의미 있는 개수를 알린다.
    assert_eq!(meta.colors, 3, "유효 색 채널은 3개다");

    // 이 파일은 코퍼스에서 **유일하게 방향 값이 있는** 파일이다. 세로로 들고 촬영해
    // 90도 시계 방향 회전이 필요하며, 그것을 적용하지 않으면 지평선이 세로로 눕는다.
    //
    // 나머지 12개 파일이 모두 방향 없음이어서 이 결함이 오래 드러나지 않았다. 값을
    // 고정해 두는 이유는 방향 처리가 회귀하면 이 파일에서만 티가 나기 때문이다.
    let o = meta.orientation;
    assert!(!o.is_identity(), "Apple DNG에는 방향 값이 있다");
    assert!(o.swap_xy, "90도 계열이므로 축을 교환한다");
    assert!(o.flip_y, "90도 시계 방향은 행을 뒤집는다");
    assert!(!o.flip_x);
    // 90도 계열이므로 표시 크기는 센서와 폭·높이가 뒤바뀐다.
    assert_eq!(
        o.output_size(meta.sensor_width, meta.sensor_height),
        (meta.sensor_height, meta.sensor_width)
    );
}

/// 코퍼스에서 방향 값이 있는 파일은 Apple DNG 하나뿐이어야 한다.
///
/// 이 사실이 **방향 미처리 결함이 오래 숨어 있던 이유**다. 기록해 두는 목적은 코퍼스를
/// 늘릴 때 세로 촬영본을 의도적으로 넣게 하는 것이다 — 지금은 표본이 하나뿐이라
/// 방향 처리의 회귀를 잡을 여력이 좁다.
#[test]
fn only_one_corpus_file_has_orientation() {
    let dir = corpus_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("건너뜀: 코퍼스 디렉터리 없음 ({})", dir.display());
        return;
    };

    let mut with_orientation = Vec::new();
    let mut checked = 0usize;

    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_uppercase();
        if !matches!(
            ext.as_str(),
            "CR2" | "CR3" | "NEF" | "ARW" | "RAF" | "DNG" | "ORF" | "RW2" | "3FR" | "X3F"
        ) {
            continue;
        }
        let Ok(file) = LibRawFile::open(&path) else {
            continue;
        };
        let Ok(meta) = file.metadata() else { continue };
        checked += 1;
        if !meta.orientation.is_identity() {
            with_orientation.push(
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
        }
    }

    if checked == 0 {
        return;
    }
    with_orientation.sort();
    assert_eq!(
        with_orientation,
        vec!["Apple_iPhone12Pro.DNG".to_string()],
        "방향 값이 있는 파일 목록이 바뀌었다 (검사 {checked}개)"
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

    let jpeg = photo_raw::BuildInfo::query().supports_lossy_dng();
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
        // libjpeg 없는 빌드는 손실 DNG를 열기부터 거부한다. 그 거부는
        // `lossy_dng_decodes_when_libjpeg_is_linked`가 확인하므로 여기서는 건너뛴다.
        if !jpeg && path.file_name().is_some_and(|n| n == LOSSY_DNG) {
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

/// Canon CR2 — 구형 경로. CR3와 다른 디코더를 탄다.
#[test]
fn canon_cr2_decodes() {
    let Some(path) = sample("Canon_5D_Mark_IV.CR2") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("CR2를 열 수 있어야 한다");

    let frame = file.unpack().expect("CR2는 언팩되어야 한다");
    assert_eq!(frame.metadata.make, "Canon");
    assert_eq!(frame.metadata.model, "EOS 5D Mark IV");
    assert_eq!(frame.metadata.black_level.global, 511);
    // 채널별 보정이 있는 사례다. 이를 무시하면 미세한 색 틀어짐이 생긴다.
    assert_eq!(frame.metadata.black_level.per_channel, [1, 0, 0, 1]);
}

/// Panasonic RW2 — 화이트 레벨이 16383이 아니라 16319다.
///
/// 화이트 레벨을 16비트 최댓값이나 관행값으로 가정하면 하이라이트가 잘못 잘린다.
/// 파일이 보고하는 값을 그대로 써야 한다는 것을 이 사례가 보여준다.
#[test]
fn panasonic_rw2_has_non_standard_white_level() {
    let Some(path) = sample("Panasonic_S5M2.RW2") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("RW2를 열 수 있어야 한다");

    let frame = file.unpack().expect("RW2는 언팩되어야 한다");
    assert_eq!(frame.metadata.make, "Panasonic");
    assert_eq!(frame.metadata.white_level, 16319, "관행값 16383이 아니다");
    assert_eq!(frame.metadata.black_level.global, 512);
}

/// Olympus/OM ORF — 12비트 센서다. 14비트로 가정하면 노출이 4배 어긋난다.
#[test]
fn om_orf_is_12bit() {
    let Some(path) = sample("OM_System_OM-3.ORF") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("ORF를 열 수 있어야 한다");

    let frame = file.unpack().expect("ORF는 언팩되어야 한다");
    assert_eq!(frame.metadata.white_level, 4095, "12비트 센서");
    assert_eq!(frame.metadata.black_level.global, 254);
    assert_eq!(frame.metadata.black_level.per_channel, [1, 0, 1, 1]);
}

/// 코퍼스의 손실 압축 DNG 파일 이름. libjpeg 없는 빌드에서는 열리지 않는다.
const LOSSY_DNG: &str = "Adobe_5D3_lossy.DNG";

/// Adobe DNG Converter 손실 압축 DNG — JPEG 타일로 저장된 색 분리(linear) 데이터다.
///
/// libjpeg가 링크된 빌드에서만 열린다. vendor 설치본(`scripts/build-libjpeg.sh`,
/// Windows는 `scripts\build-libjpeg.ps1`)이 있을 때 빌드가 libjpeg를 켠다.
/// 그래서 빌드 구성에 따라 기대를 나눈다 — 켜졌으면 반드시 디코딩되고, 꺼졌으면
/// 조용히 빈 영상을 내지 않고 **오류로 거부**되어야 한다.
///
/// 꺼진 빌드의 LibRaw는 `identify` 단계에서 손실 DNG를 RAW가 아닌 것으로 표시한다
/// (`NO_JPEG` → `is_raw = 0`). 그래서 언팩이 아니라 **열기부터** 형식 미지원으로 거부된다.
#[test]
fn lossy_dng_decodes_when_libjpeg_is_linked() {
    let (Some(lossy), Some(lossless)) = (sample(LOSSY_DNG), sample("Adobe_5D3_lossless.DNG"))
    else {
        return;
    };
    if !photo_raw::BuildInfo::query().supports_lossy_dng() {
        let result = LibRawFile::open(&lossy);
        assert!(
            matches!(result, Err(DecodeError::UnsupportedFormat)),
            "libjpeg 없는 빌드는 손실 DNG를 형식 미지원으로 거부해야 한다: {:?}",
            result.err()
        );
        eprintln!("참고: libjpeg 미포함 빌드 — 손실 DNG 거부만 확인했다");
        return;
    }
    let mut file = LibRawFile::open(&lossy).expect("손실 DNG 메타데이터");
    let meta = file.metadata().expect("메타데이터");
    assert_eq!(
        (meta.make.as_str(), meta.model.as_str()),
        ("Canon", "EOS 5D Mark III")
    );
    // 손실 압축 DNG는 Adobe 변환기가 데모자이킹한 뒤 저장한다.
    assert!(!meta.cfa.needs_demosaic(), "손실 DNG는 색 분리 데이터다");

    let frame = file
        .unpack()
        .expect("libjpeg 빌드는 손실 DNG를 언팩해야 한다");
    assert_eq!(frame.channels(), 4);
    assert_eq!(frame.metadata.colors, 3);
    assert_eq!(
        (frame.metadata.sensor_width, frame.metadata.sensor_height),
        (5760, 3840)
    );
    // 실제로 압축이 풀렸는지 본다. 해제에 실패한 타일은 0으로 남는다.
    let data = frame.data();
    let mut sums = [0u64; 4];
    let mut zero_rgb = 0u64;
    for px in data.as_chunks::<4>().0 {
        for c in 0..4 {
            sums[c] += u64::from(px[c]);
        }
        if px[0] == 0 && px[1] == 0 && px[2] == 0 {
            zero_rgb += 1;
        }
    }
    let n = (data.len() / 4) as u64;
    for (c, sum) in sums.iter().take(3).enumerate() {
        let mean = *sum / n;
        assert!(
            (1000..20000).contains(&mean),
            "채널 {c} 평균 {mean}이 실제 장면 범위를 벗어났다"
        );
    }
    assert_eq!(sums[3], 0, "네 번째 채널은 쓰이지 않는다");
    assert!(
        zero_rgb * 1000 < n,
        "검은 화소가 0.1%를 넘으면 타일 해제 누락이다: {zero_rgb}"
    );

    // 같은 원본의 무손실판과 장면이 대응해야 한다. 무손실판은 CFA 원본이라 LibRaw의
    // 유효 영역(5796×3870)이 Adobe 기본 자르기를 적용한 손실판(5760×3840)보다 조금 크다.
    // 손실판이 무손실판 유효 영역 안에 들어가고 각 변 차이가 1% 이내인지 확인한다.
    let base = LibRawFile::open(&lossless).expect("무손실 DNG");
    let base_meta = base.metadata().expect("무손실 메타데이터");
    assert!(base_meta.cfa.needs_demosaic(), "무손실판은 CFA 원본이다");
    let (bw, bh) = (base_meta.active_area.width, base_meta.active_area.height);
    assert!(bw >= 5760 && bh >= 3840, "무손실 유효 영역 {bw}x{bh}");
    assert!(
        (bw - 5760) * 100 <= bw && (bh - 3840) * 100 <= bh,
        "두 판의 치수 차이가 1%를 넘는다: {bw}x{bh}"
    );
}

/// Leica SL2 DNG — 2D 블랙 패턴과 GB/RG 베이어 배열.
///
/// 스칼라 블랙이 0이라 패턴을 놓치면 차감이 전혀 일어나지 않는다.
#[test]
fn leica_dng_uses_black_pattern() {
    let Some(path) = sample("Leica_SL2.DNG") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("DNG를 열 수 있어야 한다");

    let frame = file.unpack().expect("Leica DNG는 언팩되어야 한다");
    assert_eq!(frame.metadata.make, "Leica");

    let black = &frame.metadata.black_level;
    assert_eq!(black.global, 0, "스칼라 블랙은 0이다");
    let bp = black.pattern.as_ref().expect("2x2 블랙 패턴이 있어야 한다");
    assert_eq!((bp.rows(), bp.cols()), (2, 2));
    assert!(bp.values().iter().all(|v| *v == 511));

    // GB/RG 배열이다. RG/GB로 잘못 읽으면 색이 뒤바뀐다.
    use photo_core::raw_frame::CfaColor;
    assert_eq!(
        frame.metadata.cfa,
        CfaPattern::Bayer([
            CfaColor::Green,
            CfaColor::Blue,
            CfaColor::Red,
            CfaColor::Green
        ])
    );
}

/// DJI DNG — 위치마다 다른 블랙 패턴.
///
/// Leica와 달리 패턴 값이 균일하지 않아, 위치별 조회가 실제로 필요한 사례다.
#[test]
fn dji_dng_black_pattern_varies_by_position() {
    let Some(path) = sample("DJI_FC6310.DNG") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("DNG를 열 수 있어야 한다");

    let frame = file.unpack().expect("DJI DNG는 언팩되어야 한다");
    let black = &frame.metadata.black_level;
    let bp = black.pattern.as_ref().expect("2x2 블랙 패턴");
    assert_eq!(bp.values(), &[3198, 3193, 3193, 3198]);

    // 위치에 따라 실제로 다른 값이 나와야 한다.
    assert_eq!(black.at(0, 0, 0), 3198);
    assert_eq!(black.at(0, 1, 0), 3193);
    assert_ne!(black.at(0, 0, 0), black.at(0, 1, 0));
}

/// Sigma Foveon X3F — 3채널 레이아웃이라 CFA 경로를 탈 수 없다.
///
/// 파일이 열린다는 것 자체가 `USE_X3FTOOLS` 빌드 옵션이 켜져 있음을 뜻한다.
/// 이 옵션이 빠지면 열기부터 실패한다.
#[test]
fn sigma_foveon_decodes_as_three_channels() {
    let Some(path) = sample("Sigma_SD1_Merrill_foveon.X3F") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("X3F를 열 수 있어야 한다 (USE_X3FTOOLS 필요)");

    let meta = file.metadata().expect("메타데이터");
    assert_eq!(meta.make, "Sigma");
    assert!(
        !meta.cfa.needs_demosaic(),
        "Foveon은 데모자이킹이 필요 없다"
    );

    // 이제 다채널 경로로 언팩된다.
    let frame = file.unpack().expect("Foveon이 언팩되어야 한다");
    assert_eq!(frame.channels(), 3, "Foveon은 화소당 3개의 층 값을 갖는다");
    assert_eq!(frame.stride(), frame.metadata.sensor_width * 3);

    // 화이트밸런스가 쓸 수 없는 값으로 온다 — 실측 `[0, 1, 0, 0]`이다. 중립으로
    // 되돌리는 경로가 동작해야 한다.
    assert!(
        !frame.metadata.color.has_usable_multipliers(),
        "Foveon의 WB 계수는 사용 불가로 판정되어야 한다"
    );

    // ⚠ 언팩과 현상은 되지만 **색은 아직 틀리다.** Foveon의 세 층은 누적 흡수 값이라
    // 3x3 행렬만으로 RGB가 되지 않는다. 실측에서 적색 채널이 사실상 0으로 죽었다
    // (출력 평균 RGB 2.8 / 57.8 / 90.8). LibRaw는 이 분리를 자체 처리 경로에서만
    // 수행하는데 우리는 그것을 쓰지 않는다(ADR-0004). 전용 처리가 필요하다 —
    // docs/validation/camera-matrix.md §3.3 참고.
}

/// Hasselblad 3FR — 썸네일이 JPEG이 아니라 비트맵이다.
///
/// Canon CR3(H.265)와 함께, 그리드가 임베디드 JPEG만 가정해서는 안 된다는 것을
/// 보여주는 두 번째 사례다.
#[test]
fn hasselblad_thumbnail_is_not_jpeg() {
    let Some(path) = sample("Hasselblad_CFV-50c.3FR") else {
        return;
    };
    let mut file = LibRawFile::open(&path).expect("3FR을 열 수 있어야 한다");

    let frame = file.unpack().expect("3FR은 언팩되어야 한다");
    assert_eq!(frame.metadata.make, "Hasselblad");
    assert_eq!(frame.metadata.white_level, 65535, "16비트 스케일");

    let (_, info) = file.thumbnail().expect("썸네일 추출");
    assert_eq!(info.format, ThumbnailFormat::Bitmap);
    assert!(!info.is_usable_for_grid());
}

/// 임베디드 프리뷰 경로가 코퍼스 전체에서 동작해야 한다.
///
/// 이 경로가 존재하는 이유는 **열기 시간의 병목이 CPU 센서 디코딩**이라는 실측이다
/// (443~903ms). 카메라가 넣어 둔 JPEG 프리뷰를 꺼내 먼저 보여주면 그것을 기다리지
/// 않아도 된다.
///
/// 여기서 고정하는 것은 두 가지다 — 쓸 수 있는 프리뷰는 **실제로 디코딩되고**, 쓸 수
/// 없는 파일은 **그렇다고 보고한다.** 후자를 조용히 넘기면 화면이 비어 있는 이유를
/// 알 수 없다.
#[test]
fn embedded_preview_path_works_across_corpus() {
    let dir = corpus_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("건너뜀: 코퍼스 디렉터리 없음 ({})", dir.display());
        return;
    };

    let mut usable = Vec::new();
    let mut unusable = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_uppercase();
        if !matches!(
            ext.as_str(),
            "CR2" | "CR3" | "NEF" | "ARW" | "RAF" | "DNG" | "ORF" | "RW2" | "3FR" | "X3F"
        ) {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Ok(mut file) = LibRawFile::open(&path) else {
            continue;
        };
        let Ok((bytes, info)) = file.preview_for_width(1600) else {
            unusable.push(name);
            continue;
        };

        // "그릴 수 있는가"와 "쓸 만큼 큰가"는 다르다. 후자까지 봐야 실제 정책과
        // 같은 판정이 된다 — 160x120 썸네일은 그릴 수 있지만 1600px로 늘리면 뭉개진다.
        if !info.is_adequate_for_width(1600) {
            unusable.push(name);
            continue;
        }

        // 쓸 수 있다고 보고했으면 실제로 디코딩되어야 한다. 형식 보고만 믿고 넘기면
        // 화면에 그리려는 순간 실패한다.
        let image = photo_raw::preview::decode_jpeg_scaled(&bytes, 1600)
            .unwrap_or_else(|e| panic!("{name}: 프리뷰 디코딩 실패 {e}"));
        assert!(image.width > 0 && image.height > 0, "{name}: 크기가 0이다");
        assert_eq!(
            image.rgb.len(),
            image.pixel_count() * 3,
            "{name}: RGB 버퍼 길이가 크기와 맞지 않는다"
        );
        // 축소 디코딩은 **목표보다 작게 줄이지 않는다.** 화질을 잃고 되돌릴 수 없기
        // 때문이다. 원본 프리뷰 자체가 목표보다 작은 경우만 예외다.
        assert!(
            image.width >= 1600 || info.width < 1600,
            "{name}: 목표(1600)보다 작게 디코딩되었다 ({} x {}, 원본 {} 폭)",
            image.width,
            image.height,
            info.width
        );
        usable.push(name);
    }

    if usable.is_empty() && unusable.is_empty() {
        return;
    }

    usable.sort();
    unusable.sort();
    eprintln!("프리뷰 사용 가능 {}개: {usable:?}", usable.len());
    eprintln!("프리뷰 사용 불가 {}개: {unusable:?}", unusable.len());

    // 실측에서 쓸 수 없는 것은 두 개다 — Canon R5 II(H.265)와 Hasselblad(비압축
    // 비트맵). 이 목록이 바뀌면 프리뷰 판정이나 파일 구성이 달라진 것이다.
    assert_eq!(
        unusable,
        vec![
            "Canon_EOS_R5m2_CRAW.CR3".to_string(),
            "Hasselblad_CFV-50c.3FR".to_string(),
        ],
        "프리뷰를 쓸 수 없는 파일 목록이 바뀌었다"
    );

    // **센서 디코딩이 불가한 파일도 프리뷰는 나와야 한다.** Nikon HE는 LibRaw가
    // 압축을 풀지 못해 현상할 수 없지만(camera-matrix §3.1), 임베디드 JPEG은 온전하다.
    // 그리드에 띄우는 것까지는 된다는 주장의 실제 근거다.
    assert!(
        usable.contains(&"Nikon_Z8_high_efficiency.NEF".to_string()),
        "센서를 못 읽는 파일도 프리뷰는 나와야 한다: {usable:?}"
    );
}

/// 오너 제공 α7 IV 축소 YCC RAW는 이미 WB가 적용된 RGB이며 촬영 계수는 진단용으로 보존한다.
#[test]
fn sony_owner_ycc_white_balance_is_not_applied_twice() {
    let path = corpus_dir().join("Sony_A4_owner_sample.ARW");
    if !path.exists() {
        eprintln!(
            "건너뜀: 비공개 오너 표본 Sony_A4_owner_sample.ARW 없음; 공개 다운로드 대상 아님"
        );
        return;
    }
    let mut file = LibRawFile::open(&path).expect("오너 ARW 열기");
    let before = file.metadata().unwrap();
    assert_eq!(before.model, "ILCE-7M4");
    assert!(before.color.white_balance_applied);
    let frame = file.unpack().expect("Sony YCC 언팩");
    assert_eq!(frame.metadata.cfa, CfaPattern::NoCfa);
    assert_eq!(frame.channels(), 4);
    assert_eq!(frame.metadata.black_level.global, 1024);
    assert_eq!(
        frame.metadata.color.camera_multipliers,
        [1692.0, 1024.0, 2622.0, 1024.0]
    );
    assert!(frame.metadata.color.white_balance_applied);
    assert_eq!(frame.metadata.color.effective_multipliers(), [1.0; 4]);
    assert_eq!(
        frame.metadata.color.rgb_from_camera,
        before.color.rgb_from_camera
    );
}
