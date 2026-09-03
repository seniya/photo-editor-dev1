//! `photo-raw` 빌드 스크립트.
//!
//! `libraw` 피처가 켜졌을 때만 C++ 심(shim)을 컴파일하고 LibRaw 정적 라이브러리를
//! 링크한다. 피처가 꺼져 있으면 아무 일도 하지 않으므로, LibRaw가 없는 환경에서도
//! `cargo build`가 성공한다 (ADR-0004 D5).

/// LibRaw 설치 경로를 찾는다.
///
/// 우선순위는 `LIBRAW_INSTALL_DIR` 환경 변수, 그다음 저장소의 기본 위치다. 환경
/// 변수를 먼저 보는 이유는 CI나 패키징 환경에서 설치 경로가 달라지기 때문이다.
#[cfg(feature = "libraw")]
fn libraw_install_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("LIBRAW_INSTALL_DIR") {
        println!("cargo:rerun-if-env-changed=LIBRAW_INSTALL_DIR");
        return std::path::PathBuf::from(dir);
    }

    // crates/raw/ 에서 두 단계 위가 워크스페이스 루트다.
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    manifest
        .parent()
        .and_then(|p| p.parent())
        .expect("워크스페이스 루트를 찾을 수 없다")
        .join("vendor/libraw-install")
}

#[cfg(feature = "libraw")]
fn main() {
    println!("cargo:rerun-if-changed=csrc/libraw_shim.cpp");
    println!("cargo:rerun-if-changed=csrc/libraw_shim.h");

    let install = libraw_install_dir();
    let include = install.join("include");
    let lib = install.join("lib");

    // 스레드 안전 변형(libraw_r)을 우선한다.
    //
    // 기본 `libraw`는 pkg-config가 스스로 "non-thread-safe"라고 밝히는 빌드다.
    // Rust 테스트 하네스도, 장차 병렬 임포트도 여러 스레드에서 디코더를 쓰게 되므로
    // 안전한 쪽을 링크한다. 없으면 기본 변형으로 되돌아간다.
    let lib_name = if lib.join("libraw_r.a").exists() || lib.join("raw_r.lib").exists() {
        "raw_r"
    } else if lib.join("libraw.a").exists() || lib.join("raw.lib").exists() {
        println!("cargo:warning=스레드 안전 LibRaw(libraw_r)를 찾지 못해 기본 변형을 링크합니다.");
        "raw"
    } else {
        panic!(
            "LibRaw 정적 라이브러리를 찾을 수 없다: {}\n\
             먼저 ./scripts/build-libraw.sh 를 실행하거나 LIBRAW_INSTALL_DIR을 지정하라.",
            lib.display()
        );
    };

    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("csrc/libraw_shim.cpp")
        .include("csrc")
        .include(&include)
        .warnings(true)
        .compile("libraw_shim");

    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static={lib_name}");

    // LibRaw가 어떤 라이브러리에 의존하는지는 **빌드 구성에 따라 달라진다.**
    // libjpeg가 있는 환경에서 빌드하면 configure가 그것을 켜므로 jpeg 심볼이
    // 필요해지고, 없는 환경에서는 필요하지 않다. 손으로 나열하면 한쪽 환경에서
    // 반드시 깨진다 — 실제로 개발 머신(libjpeg 없음)에서는 통과하고 CI(libjpeg
    // 있음)에서 링크 오류가 났다.
    //
    // 그래서 LibRaw가 스스로 설치하는 pkg-config 파일을 근거로 삼는다.
    for dep in libraw_link_deps(&lib) {
        println!("cargo:rustc-link-lib={dep}");
    }

    // C++ 표준 라이브러리. 플랫폼마다 이름이 다르다.
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match target.as_str() {
        "macos" | "ios" => println!("cargo:rustc-link-lib=c++"),
        "windows" => { /* MSVC는 표준 라이브러리를 자동 링크한다 */ }
        _ => println!("cargo:rustc-link-lib=stdc++"),
    }
}

/// LibRaw가 필요로 하는 외부 라이브러리 이름을 알아낸다.
///
/// LibRaw의 의존성은 **빌드 구성에 따라 달라지므로** 손으로 나열할 수 없다.
/// `libraw.pc`를 근거로 삼되, 두 곳을 모두 읽어야 한다는 점이 중요하다.
///
/// - `Libs.private:` — libjpeg가 여기에 `-ljpeg`로 들어간다
/// - `Requires:` — zlib이 여기에 pkg-config 모듈 이름으로 들어간다 (`-lz`가 아니다)
///
/// 실제로 이 차이 때문에 한 번 깨졌다. `Libs.private`만 읽으면 libjpeg가 없는
/// 개발 머신에서는 통과하고, 있는 CI에서는 zlib 심볼이 빠져 링크가 실패한다.
#[cfg(feature = "libraw")]
fn libraw_link_deps(lib_dir: &std::path::Path) -> Vec<String> {
    /// pkg-config 모듈 이름을 링커가 아는 라이브러리 이름으로 옮긴다.
    fn module_to_lib(module: &str) -> Option<&'static str> {
        match module {
            "zlib" => Some("z"),
            "libjpeg" | "libturbojpeg" => Some("jpeg"),
            _ => None,
        }
    }

    let pc_path = lib_dir.join("pkgconfig/libraw.pc");
    println!("cargo:rerun-if-changed={}", pc_path.display());

    let Ok(contents) = std::fs::read_to_string(&pc_path) else {
        println!(
            "cargo:warning=libraw.pc를 찾지 못했습니다({}). 기본 링크 구성을 사용합니다.",
            pc_path.display()
        );
        return vec!["z".to_string()];
    };

    let mut deps: Vec<String> = Vec::new();
    let mut push = |name: &str| {
        if !deps.iter().any(|d| d == name) {
            deps.push(name.to_string());
        }
    };

    for line in contents.lines() {
        if let Some(value) = line.strip_prefix("Requires:") {
            for module in value.split(|c: char| c.is_whitespace() || c == ',') {
                let module = module.trim();
                if module.is_empty() {
                    continue;
                }
                match module_to_lib(module) {
                    Some(lib) => push(lib),
                    None => println!(
                        "cargo:warning=libraw.pc의 Requires에 알 수 없는 모듈 '{module}'이 있습니다. \
                         링크에서 누락될 수 있습니다."
                    ),
                }
            }
            continue;
        }

        let Some(value) = line
            .strip_prefix("Libs.private:")
            .or_else(|| line.strip_prefix("Libs:"))
        else {
            continue;
        };
        for token in value.split_whitespace() {
            let Some(name) = token.strip_prefix("-l") else {
                continue;
            };
            // libraw 자신과 C++ 표준 라이브러리는 호출 측이 따로 처리한다.
            if matches!(name, "raw" | "raw_r" | "stdc++" | "c++" | "m") {
                continue;
            }
            push(name);
        }
    }

    if deps.is_empty() {
        // zlib은 압축 DNG의 deflate 해제에 쓰이며 사실상 항상 필요하다.
        deps.push("z".to_string());
    }
    deps
}

#[cfg(not(feature = "libraw"))]
fn main() {
    // 피처가 꺼져 있으면 심을 컴파일하지 않는다. LibRaw 없이도 크레이트가 빌드되어야
    // 하며(ADR-0004 D5), 트레이트 정의만으로도 상위 계층 개발이 가능하다.
}
