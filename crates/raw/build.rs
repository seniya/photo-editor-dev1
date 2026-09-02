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

    // 경로가 없으면 링크 단계에서 알아보기 어려운 오류가 나므로 여기서 멈춘다.
    if !lib.join("libraw.a").exists() && !lib.join("raw.lib").exists() {
        panic!(
            "LibRaw 정적 라이브러리를 찾을 수 없다: {}\n\
             먼저 ./scripts/build-libraw.sh 를 실행하거나 LIBRAW_INSTALL_DIR을 지정하라.",
            lib.display()
        );
    }

    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("csrc/libraw_shim.cpp")
        .include("csrc")
        .include(&include)
        .warnings(true)
        .compile("libraw_shim");

    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static=raw");

    // LibRaw는 zlib에 의존한다 (압축 DNG의 deflate 해제).
    println!("cargo:rustc-link-lib=z");

    // libjpeg는 손실 압축 DNG에만 필요하며, LibRaw가 그것 없이 빌드되었을 수 있다.
    // 링크 실패를 피하기 위해 명시적으로 요청받았을 때만 링크한다.
    if std::env::var("LIBRAW_WITH_JPEG").is_ok() {
        println!("cargo:rerun-if-env-changed=LIBRAW_WITH_JPEG");
        println!("cargo:rustc-link-lib=jpeg");
    }

    // C++ 표준 라이브러리. 플랫폼마다 이름이 다르다.
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match target.as_str() {
        "macos" | "ios" => println!("cargo:rustc-link-lib=c++"),
        "windows" => { /* MSVC는 표준 라이브러리를 자동 링크한다 */ }
        _ => println!("cargo:rustc-link-lib=stdc++"),
    }
}

#[cfg(not(feature = "libraw"))]
fn main() {
    // 피처가 꺼져 있으면 심을 컴파일하지 않는다. LibRaw 없이도 크레이트가 빌드되어야
    // 하며, 트레이트 정의만으로도 상위 계층 개발이 가능하다.
}
