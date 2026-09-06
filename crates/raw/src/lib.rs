//! # photo-raw
//!
//! RAW 파일에서 센서 원시 데이터와 캘리브레이션 정보를 꺼내오는 계층이다.
//!
//! ## 이 계층의 책임 경계
//!
//! 디코더는 **추출기 역할만** 수행한다. 데모자이킹과 톤매핑은 전량 `photo-gpu`의
//! 자체 파이프라인이 담당하므로, 백엔드가 제공하는 현상 기능(LibRaw의
//! `dcraw_process()` 등)은 노출하지 않는다. 이는 약속이 아니라 구조로 강제된다 —
//! `csrc/libraw_shim.h`에 해당 함수가 선언되어 있지 않으므로 Rust 측에서 호출할
//! 방법이 없다 (ADR-0004).
//!
//! ## 피처
//!
//! - `libraw` (기본 꺼짐): LibRaw 백엔드를 활성화한다. 활성화하려면 먼저
//!   `scripts/build-libraw.sh`로 LibRaw를 빌드해야 한다. 기본값을 끈 이유는 CI와
//!   신규 개발자의 `cargo build`가 외부 C++ 라이브러리 없이도 성공해야 하기
//!   때문이다.
//!
//! 피처가 꺼진 상태에서도 [`RawDecoder`]와 [`DecodeError`]는 사용할 수 있으므로,
//! 상위 계층은 백엔드 없이도 개발과 테스트를 진행할 수 있다.

#![warn(missing_docs)]
// FFI 경계에는 unsafe가 불가피하다. 다만 각 unsafe 블록은 SAFETY 주석으로 계약을
// 명시해야 하며, unsafe 함수 안에서도 unsafe 블록을 생략할 수 없게 한다.
#![deny(unsafe_op_in_unsafe_fn)]

use photo_core::raw_frame::RawFrame;

#[cfg(feature = "libraw")]
mod ffi;

#[cfg(feature = "libraw")]
pub mod libraw_backend;

/// 임베디드 프리뷰 디코딩. `libraw` 피처에 묶여 있다 — 프리뷰 바이트를 얻는 경로가
/// 그쪽뿐이기 때문이다.
#[cfg(feature = "libraw")]
pub mod preview;

#[cfg(feature = "libraw")]
pub use libraw_backend::{BuildInfo, LibRawFile, ThumbnailEntry};

/// RAW 디코딩 중 발생할 수 있는 오류.
///
/// 백엔드의 세부 오류 코드를 그대로 노출하지 않고 범주로 접는다. 호출 측이 취할
/// 행동이 범주 단위로만 갈리기 때문이다 — 사용자에게 "파일을 읽을 수 없음"과
/// "I/O 오류"는 같은 의미다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// 경로에 파일이 없다.
    ///
    /// `Unreadable`과 나누는 이유는 사용자가 취할 행동이 다르기 때문이다. 파일이
    /// 없으면 경로를 고치거나 파일을 내려받아야 하고, 읽을 수 없으면 권한이나
    /// 매체를 봐야 한다. 실제로 코퍼스를 내려받지 못한 사용자가 "파일을 읽을 수
    /// 없습니다"를 보고 디코더 문제로 오해한 적이 있다.
    NotFound,
    /// 파일이 있으나 열거나 읽을 수 없다 (권한 부족, I/O 오류, 파일이 아닌 경로).
    Unreadable,
    /// 파일 형식을 인식하지 못했다.
    UnsupportedFormat,
    /// 형식은 인식했으나 해당 카메라/변종을 지원하지 않는다.
    UnsupportedCamera,
    /// 데이터가 손상되었다.
    Corrupted,
    /// 메모리 부족.
    OutOfMemory,
    /// 임베디드 썸네일이 없다.
    NoThumbnail,
    /// 디코딩은 성공했으나 데이터가 우리가 처리하는 레이아웃이 아니다.
    ///
    /// "지원하지 않음"과 구분되는 상태다. 예를 들어 이미 색 분리된 linear DNG는
    /// 정상적으로 디코딩되지만 CFA 배열이 아니므로 데모자이킹 경로를 태울 수 없다.
    /// 이 구분이 있어야 카메라 호환성 매트릭스에서 '미지원'과 '별도 경로 필요'를
    /// 가를 수 있다.
    UnsupportedLayout(RawLayout),
    /// 백엔드 내부 오류.
    Internal,
}

/// 언팩된 센서 데이터의 메모리 레이아웃.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawLayout {
    /// 버퍼가 없다.
    None,
    /// 단일 채널 CFA 16비트. 현재 파이프라인이 기대하는 형태다.
    Cfa16,
    /// 3채널 16비트 — 이미 색 분리된 데이터.
    Color3x16,
    /// 4채널 16비트.
    Color4x16,
    /// 단일 채널 부동소수.
    Float,
    /// 3채널 부동소수.
    Float3,
    /// 4채널 부동소수.
    Float4,
}

impl std::fmt::Display for RawLayout {
    /// 진단 출력용 설명.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::None => "버퍼 없음",
            Self::Cfa16 => "단일 채널 CFA 16비트",
            Self::Color3x16 => "3채널 16비트 (색 분리됨)",
            Self::Color4x16 => "4채널 16비트",
            Self::Float => "단일 채널 부동소수",
            Self::Float3 => "3채널 부동소수",
            Self::Float4 => "4채널 부동소수",
        };
        f.write_str(s)
    }
}

impl std::fmt::Display for DecodeError {
    /// 사용자에게 보여줄 수 있는 수준의 설명을 낸다.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            Self::NotFound => "그 경로에 파일이 없습니다",
            Self::Unreadable => "파일을 읽을 수 없습니다",
            Self::UnsupportedFormat => "지원하지 않는 파일 형식입니다",
            Self::UnsupportedCamera => "지원하지 않는 카메라 모델입니다",
            Self::Corrupted => "파일이 손상되었습니다",
            Self::OutOfMemory => "메모리가 부족합니다",
            Self::NoThumbnail => "임베디드 썸네일이 없습니다",
            Self::UnsupportedLayout(layout) => {
                return write!(f, "아직 처리하지 않는 데이터 레이아웃입니다 ({layout})");
            }
            Self::Internal => "디코더 내부 오류입니다",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for DecodeError {}

/// RAW 파일을 읽어 중립 데이터 모델로 변환하는 백엔드.
///
/// 이 트레이트의 존재 이유는 성능이나 편의가 아니라 **교체 가능성**이다. LibRaw를
/// 1순위로 두고 있으나(ADR-0003), 카메라 호환성 테스트 결과에 따라 rawler 또는 다른
/// 백엔드로 갈아탈 수 있어야 한다. 상위 계층이 이 트레이트만 알도록 하여 교체 비용을
/// 이 계층 안에 가둔다.
pub trait RawDecoder {
    /// 센서 원시 데이터를 추출한다.
    ///
    /// 반환되는 프레임은 현상되지 않은 상태다. 구현체는 데모자이킹을 수행해서는
    /// 안 된다.
    ///
    /// `&mut self`인 이유는 백엔드가 내부 버퍼를 채우는 상태 변화를 수반하기
    /// 때문이다. LibRaw의 `unpack()`이 그런 형태다.
    fn unpack(&mut self) -> Result<RawFrame, DecodeError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_core::raw_frame::{
        ActiveArea, BlackLevel, CfaColor, CfaPattern, ColorCalibration, RawMetadata,
    };

    /// 트레이트 검증용 더미 백엔드.
    struct StubDecoder;

    impl RawDecoder for StubDecoder {
        /// 고정된 소형 RGGB 프레임을 반환한다.
        fn unpack(&mut self) -> Result<RawFrame, DecodeError> {
            let metadata = RawMetadata {
                make: "Stub".to_string(),
                model: "Decoder".to_string(),
                orientation: photo_core::orientation::Orientation::NORMAL,
                sensor_width: 8,
                sensor_height: 4,
                active_area: ActiveArea {
                    left: 0,
                    top: 0,
                    width: 8,
                    height: 4,
                },
                cfa: CfaPattern::Bayer([
                    CfaColor::Red,
                    CfaColor::Green,
                    CfaColor::Green,
                    CfaColor::Blue,
                ]),
                colors: 3,
                black_level: BlackLevel::uniform(0, [0; 4]),
                white_level: 4095,
                color: ColorCalibration {
                    white_balance_applied: false,
                    camera_multipliers: [1.0; 4],
                    reference_multipliers: [1.0; 4],
                    rgb_from_camera: [0.0; 12],
                },
                thumbnail: None,
            };
            RawFrame::new(metadata, vec![0u16; 8 * 4], 8).map_err(|_| DecodeError::Corrupted)
        }
    }

    /// `RawDecoder`가 트레이트 객체로 쓸 수 있어야 한다.
    ///
    /// 백엔드를 런타임에 교체하려면 `dyn RawDecoder`가 성립해야 하므로, 이 성질은
    /// 우연이 아니라 유지해야 할 요건이다.
    #[test]
    fn decoder_is_usable_as_trait_object() {
        let mut decoder: Box<dyn RawDecoder> = Box::new(StubDecoder);
        let frame = decoder.unpack().expect("스텁은 성공해야 한다");
        assert_eq!(frame.metadata.sensor_width, 8);
        assert_eq!(frame.data().len(), 32);
    }

    /// 오류 메시지가 사용자에게 보여줄 수 있는 형태여야 한다.
    #[test]
    fn errors_have_display_messages() {
        for err in [
            DecodeError::NotFound,
            DecodeError::Unreadable,
            DecodeError::UnsupportedFormat,
            DecodeError::UnsupportedCamera,
            DecodeError::Corrupted,
            DecodeError::OutOfMemory,
            DecodeError::NoThumbnail,
            DecodeError::Internal,
        ] {
            assert!(!err.to_string().is_empty(), "{err:?}의 메시지가 비어 있다");
        }
    }
}

#[cfg(test)]
mod vendored_build_tests {
    use std::path::{Path, PathBuf};

    /// LibRaw 소스 트리를 찾는다. 없으면 `None`이며 테스트는 건너뛴다.
    fn src_dir() -> Option<PathBuf> {
        if let Ok(dir) = std::env::var("LIBRAW_SRC_DIR") {
            let p = PathBuf::from(dir);
            return p.join("Makefile.am").is_file().then_some(p);
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?;
        let p = root.join("vendor/build/LibRaw-0.22.2");
        p.join("Makefile.am").is_file().then_some(p)
    }

    /// `build.rs`가 컴파일할 파일 목록. 그쪽의 규칙과 **같아야 한다.**
    fn our_list(src: &Path) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            paths.sort();
            for path in paths {
                if path.is_dir() {
                    walk(&path, root, out);
                } else if path.extension().is_some_and(|e| e == "cpp") {
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    if name.ends_with("_ph.cpp") {
                        continue;
                    }
                    if let Ok(rel) = path.strip_prefix(root) {
                        out.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&src.join("src"), src, &mut out);
        out.sort();
        out
    }

    /// LibRaw의 `Makefile.am`이 밝힌 공식 목록.
    fn upstream_list(src: &Path) -> Vec<String> {
        let am = std::fs::read_to_string(src.join("Makefile.am")).expect("Makefile.am");
        // `lib_libraw_a_SOURCES = ...` 블록은 빈 줄에서 끝난다. 줄 끝의 `\`로
        // 이어지므로 블록을 통째로 잘라 경로만 골라낸다.
        let start = am
            .find("lib_libraw_a_SOURCES")
            .expect("소스 목록 변수를 찾을 수 없다");
        let block = &am[start..];
        let end = block.find("\n\n").unwrap_or(block.len());
        let mut out: Vec<String> = block[..end]
            .split_whitespace()
            // 줄 이음 백슬래시가 **공백 없이** 붙어 있는 줄이 있다 —
            // `src/integration/rawspeed_glue.cpp\` 가 그렇다. 떼지 않으면 그 항목을
            // 놓치고 "우리만 컴파일하는 파일"로 잘못 보고한다.
            .map(|t| t.trim_end_matches('\\'))
            .filter(|t| t.starts_with("src/") && t.ends_with(".cpp"))
            .map(|t| t.to_string())
            .collect();
        out.sort();
        out
    }

    /// 우리가 컴파일하는 목록이 LibRaw의 공식 목록과 **정확히 같아야 한다.**
    ///
    /// ## 왜 이 테스트가 필요한가
    ///
    /// `build.rs`는 `src/` 아래의 `.cpp`를 훑고 `*_ph.cpp`만 뺀다. 그 규칙이 지금은
    /// 상류와 일치하지만 **LibRaw 버전을 올리면 어긋날 수 있다.**
    ///
    /// 어긋나는 방향에 따라 증상이 다르다.
    ///
    /// - 우리가 **더 많이** 넣으면 심볼이 중복되어 링크가 깨진다. 시끄럽게 실패하므로
    ///   그나마 낫다 — 실제로 `postprocessing_ph.cpp`가 `LibRaw::fuji_rotate()`를
    ///   중복 정의해 이 규칙을 찾게 되었다
    /// - 우리가 **더 적게** 넣으면 그 기능만 조용히 사라진다. 코퍼스에 그 카메라가
    ///   없으면 아무도 모른다
    ///
    /// 두 번째가 위험하므로 목록 자체를 고정한다.
    #[test]
    fn vendored_source_list_matches_upstream() {
        let Some(src) = src_dir() else {
            // 소스가 없는 환경(피처 없이 빌드, 배포 tarball)에서는 검증할 것이 없다.
            return;
        };
        let ours = our_list(&src);
        let upstream = upstream_list(&src);

        assert!(!upstream.is_empty(), "상류 목록을 읽지 못했다");

        let missing: Vec<_> = upstream.iter().filter(|f| !ours.contains(f)).collect();
        let extra: Vec<_> = ours.iter().filter(|f| !upstream.contains(f)).collect();

        assert!(
            missing.is_empty(),
            "상류가 컴파일하는데 우리가 빠뜨린 파일 (기능이 조용히 사라진다): {missing:?}"
        );
        assert!(
            extra.is_empty(),
            "우리만 컴파일하는 파일 (심볼 중복으로 링크가 깨진다): {extra:?}"
        );
        assert_eq!(ours.len(), upstream.len());
    }

    /// 상류 목록에 `*_ph.cpp`가 없다는 사실을 고정한다.
    ///
    /// 우리 제외 규칙이 이 사실에 기대고 있다. 상류가 그것을 포함하도록 바뀌면
    /// 규칙 자체를 다시 생각해야 한다.
    #[test]
    fn upstream_excludes_placeholder_files() {
        let Some(src) = src_dir() else { return };
        let upstream = upstream_list(&src);
        let placeholders: Vec<_> = upstream.iter().filter(|f| f.ends_with("_ph.cpp")).collect();
        assert!(
            placeholders.is_empty(),
            "상류가 플레이스홀더를 포함하기 시작했다: {placeholders:?}"
        );
    }
}

#[cfg(test)]
mod corpus_script_tests {
    use std::path::{Path, PathBuf};

    fn repo_root() -> Option<PathBuf> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?;
        root.join("scripts/fetch-corpus.sh")
            .is_file()
            .then(|| root.to_path_buf())
    }

    /// `(이름, SHA256)` 쌍을 뽑는다. 두 스크립트의 표기가 달라 각각 뽑는다.
    fn pairs_from(text: &str, name_marker: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for line in text.lines() {
            let Some(i) = line.find(name_marker) else {
                continue;
            };
            let rest = &line[i + name_marker.len()..];
            // 이름은 다음 구분자까지다.
            let name: String = rest
                .chars()
                .take_while(|c| !matches!(c, '|' | '\'' | '"'))
                .collect();
            let Some(j) = line.rfind(|c: char| c.is_ascii_hexdigit()) else {
                continue;
            };
            let start = j + 1;
            if start < 64 {
                continue;
            }
            let sha: String = line[start - 64..start].to_string();
            if sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit()) {
                out.push((name, sha));
            }
        }
        out.sort();
        out
    }

    /// bash와 PowerShell 코퍼스 스크립트가 **같은 파일과 같은 체크섬**을 써야 한다.
    ///
    /// 개발은 Linux에서 하고 실행은 Windows에서도 한다. 두 목록이 어긋나면 한쪽
    /// 환경에서만 재현되는 결과가 나오고, 그것을 알아채기까지 오래 걸린다 —
    /// 체크섬이 다르면 더 나쁘다. 같은 이름의 다른 파일을 보게 된다.
    #[test]
    fn corpus_scripts_agree() {
        let Some(root) = repo_root() else { return };
        let sh = std::fs::read_to_string(root.join("scripts/fetch-corpus.sh")).expect("sh");
        let ps1 = std::fs::read_to_string(root.join("scripts/fetch-corpus.ps1")).expect("ps1");

        let a = pairs_from(&sh, "  \"");
        let b = pairs_from(&ps1, "Name = '");

        assert!(!a.is_empty(), "bash 목록을 읽지 못했다");
        assert_eq!(a, b, "두 코퍼스 스크립트의 파일 목록이나 체크섬이 다르다");
    }
}
