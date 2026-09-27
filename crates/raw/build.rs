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

/// LibRaw 소스 트리를 찾는다.
///
/// 우선순위는 `LIBRAW_SRC_DIR` 환경 변수, 그다음 저장소의 기본 위치다.
#[cfg(feature = "libraw")]
fn libraw_src_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("LIBRAW_SRC_DIR") {
        return std::path::PathBuf::from(dir);
    }
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    manifest
        .parent()
        .and_then(|p| p.parent())
        .expect("워크스페이스 루트를 찾을 수 없다")
        .join(format!("vendor/build/LibRaw-{LIBRAW_VERSION}"))
}

/// 함께 쓰는 LibRaw 버전. 소스 디렉터리 이름과 스크립트의 값이 같아야 한다.
#[cfg(feature = "libraw")]
const LIBRAW_VERSION: &str = "0.22.2";

/// 디렉터리 아래의 `.cpp` 파일을 모두 모은다.
#[cfg(feature = "libraw")]
fn collect_cpp(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    // 파일 목록의 순서를 고정한다. 순서가 흔들리면 재빌드가 불필요하게 일어난다.
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_cpp(&path, out);
        } else if path.extension().is_some_and(|e| e == "cpp") {
            // `*_ph.cpp`는 **플레이스홀더**다. GPL 데모자이킹 팩을 함께 빌드할 때
            // 쓰이는 대체 구현이며, 정규 파일과 같은 심볼을 정의한다. 함께 넣으면
            // `LibRaw::fuji_rotate()` 같은 심볼이 중복되어 링크가 깨진다.
            //
            // LibRaw의 `Makefile.am`도 이 셋을 빼고 79개만 컴파일한다. 우리 목록이
            // 상류와 정확히 일치하는지는 테스트가 확인한다.
            if path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with("_ph.cpp"))
            {
                continue;
            }
            out.push(path);
        }
    }
}

/// LibRaw를 소스에서 직접 컴파일한다.
///
/// ## 왜 이 경로가 필요한가
///
/// `scripts/build-libraw.sh`는 bash + autotools다. **Windows에서 돌지 않는다.**
/// LibRaw가 함께 주는 `Makefile.msvc`는 nmake와 Visual Studio 개발자 프롬프트를
/// 요구하고, 산출물 이름과 pkg-config 파일이 유닉스 빌드와 다르다.
///
/// 그래서 외부 빌드 시스템을 아예 쓰지 않는다. `cc` 크레이트는 Rust가 이미 요구하는
/// 컴파일러를 그대로 쓰므로 **Windows·Linux·macOS가 같은 경로**를 탄다.
///
/// ## 라이선스가 구성으로 보장된다
///
/// [ADR-0003](../../docs/adr/ADR-0003-LibRaw-라이선스-선택-및-배포-조건.md)이 금지한
/// 컴포넌트(RawSpeed, DNG SDK, GoPro SDK)는 모두 `USE_*` 매크로로 켜진다. 여기서는
/// **그 매크로를 정의하지 않으므로** 켜질 방법이 없다. autotools 경로는 빌드 후
/// `capabilities()`를 읽어 검증했지만, 이쪽은 애초에 켤 수단이 없다.
///
/// `src/integration/` 아래의 글루 코드는 그 매크로가 없으면 빈 파일로 컴파일된다.
///
/// ## libjpeg는 설치본이 있을 때만 켠다
///
/// 손실 압축 DNG(JPEG 타일)는 LibRaw의 `USE_JPEG`가 있어야 풀린다. vendor 설치본
/// (`scripts/build-libjpeg.sh` / `scripts\build-libjpeg.ps1`)이 있으면 그 헤더로
/// `USE_JPEG`를 정의하고 정적 라이브러리를 링크한다. 없으면 이전과 같이 꺼진 채로
/// 빌드되며 손실 DNG는 오류로 거부된다. 시스템 경로는 보지 않는다 — 빌드 결과가 기계의
/// 설치 상태에 따라 조용히 달라지면 배포 고지와 어긋나기 때문이다.
///
/// ## zlib은 넣지 않는다
///
/// LibRaw에서 zlib은 **부동소수 DNG**(deflate 압축)에만 쓰인다 —
/// `src/decoders/fp_dng.cpp`와 `utils_libraw.cpp` 두 곳뿐이다. 코퍼스 13개에 그
/// 형식이 없으므로 코퍼스 전체의 동작은 유닉스 빌드와 같다. 의존성을 하나 줄이는
/// 대가로 부동소수 DNG를 잃는다.
#[cfg(feature = "libraw")]
fn compile_libraw_from_source(src: &std::path::Path) {
    let mut files = Vec::new();
    collect_cpp(&src.join("src"), &mut files);
    assert!(
        !files.is_empty(),
        "LibRaw 소스를 찾을 수 없다: {}\n\
         Windows: powershell -ExecutionPolicy Bypass -File scripts\\fetch-libraw.ps1\n\
         그 외  : ./scripts/build-libraw.sh (또는 LIBRAW_SRC_DIR 지정)",
        src.display()
    );

    println!("cargo:rerun-if-changed={}", src.join("src").display());

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .include(src)
        // 정적 링크. 이것이 없으면 Windows에서 심볼에 dllimport가 붙어 링크가 깨진다.
        .define("LIBRAW_NODLL", None)
        // `LIBRAW_NOTHREADS`를 **정의하지 않는다.** 그것이 스레드 안전 변형이다 —
        // 상류의 `libraw_r`가 그 매크로 없이 빌드되고, 우리 파이프라인은 테스트
        // 하네스와 장차 병렬 임포트에서 여러 스레드가 디코더를 쓴다.
        //
        // Foveon(X3F) 지원. `scripts/build-libraw.sh`가 configure에 넘기는 것과
        // 같은 값이며, **없으면 Sigma 파일이 "지원하지 않는 형식"으로 거부된다** —
        // 실측에서 코퍼스 12개 중 이 파일만 실패해 발견했다. 카메라 수도
        // 1274에서 1258로 줄어든다.
        .define("USE_X3FTOOLS", None)
        // LibRaw는 경고가 많고 우리가 고칠 코드가 아니다.
        .warnings(false)
        .files(&files);

    let jpeg = find_vendored_libjpeg();
    if let Some(jpeg) = &jpeg {
        build.define("USE_JPEG", None).include(&jpeg.include);
    }

    // `WIN32`(밑줄 없음)를 정의한다.
    //
    // MSVC는 `_WIN32`만 자동으로 정의하는데, LibRaw의 `libraw_datastream.cpp`와
    // `utils/open.cpp`는 **밑줄 없는 `WIN32`** 를 본다. 정의하지 않으면 그 파일들이
    // POSIX 경로를 타서 Windows에 없는 헤더와 함수를 찾는다. LibRaw가 함께 주는
    // `Makefile.msvc`도 `/DWIN32`를 넘긴다.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        build.define("WIN32", None);
        // LibRaw는 `sprintf` 같은 함수를 그대로 쓴다. MSVC의 안전 경고를 끄지 않으면
        // 경고가 쏟아진다 — 우리가 고칠 코드가 아니다.
        build.define("_CRT_SECURE_NO_WARNINGS", None);
    }

    build.compile("raw_vendored");
    // LibRaw 뒤에 와야 한다. 정적 라이브러리는 링크 순서대로 미해결 심볼을 채운다.
    if let Some(jpeg) = &jpeg {
        println!("cargo:rustc-link-search=native={}", jpeg.lib_dir.display());
        println!("cargo:rustc-link-lib=static={}", jpeg.link_name);
    }
    println!(
        "cargo:warning=LibRaw {LIBRAW_VERSION}를 소스에서 컴파일했습니다 ({}개 파일, libjpeg {}). \
              금지 컴포넌트는 매크로를 정의하지 않아 켜질 수 없습니다.",
        files.len(),
        if jpeg.is_some() { "켬" } else { "끔" }
    );
}

#[cfg(feature = "libraw")]
/// 설치본/소스 경로의 최초 설정·해제도 감시해 패키징 시 이전 네이티브 캐시를 재사용하지 않는다.
fn main() {
    println!("cargo:rerun-if-env-changed=LIBRAW_INSTALL_DIR");
    println!("cargo:rerun-if-env-changed=LIBRAW_SRC_DIR");
    println!("cargo:rerun-if-changed=csrc/libraw_shim.cpp");
    println!("cargo:rerun-if-changed=csrc/libraw_shim.h");

    let install = libraw_install_dir();
    let include = install.join("include");
    let lib = install.join("lib");

    // 설치본이 생기는 것을 감시한다. 이것이 없으면 `build-libraw.sh`를 나중에 돌려도
    // cargo가 빌드 스크립트를 다시 실행하지 않아 소스 컴파일 경로에 머문다.
    //
    // **존재하는 경로를 가리켜야 한다.** cargo는 `rerun-if-changed`가 없는 경로를
    // 가리키면 "항상 다시 실행"으로 해석한다. 설치본이 없는 환경(Windows)에서
    // 그것을 그대로 두면 매 빌드마다 LibRaw 79개가 재컴파일된다 — 실측에서 studio
    // 한 줄을 고칠 때마다 42초가 걸렸다.
    //
    // 그래서 가장 가까운 **존재하는 조상**을 감시한다. 설치본이 생기면 그 조상의
    // mtime이 바뀌므로 감시 목적은 그대로 달성된다.
    let mut watch = lib.as_path();
    while !watch.exists() {
        match watch.parent() {
            Some(parent) => watch = parent,
            None => break,
        }
    }
    if watch.exists() {
        println!("cargo:rerun-if-changed={}", watch.display());
    }

    // 미리 빌드된 설치본이 없으면 소스에서 직접 컴파일한다.
    //
    // 순서가 중요하다. 유닉스에서 이미 검증된 autotools 산출물이 있으면 그것을
    // 쓴다 — CI와 개발 머신의 동작을 바꾸지 않기 위해서다. 없을 때만 새 경로를 탄다.
    let prebuilt = lib.join("libraw_r.a").exists()
        || lib.join("raw_r.lib").exists()
        || lib.join("libraw.a").exists()
        || lib.join("raw.lib").exists();

    if !prebuilt {
        let src = libraw_src_dir();
        compile_libraw_from_source(&src);

        // 심에도 **같은 매크로**를 준다.
        //
        // `LIBRAW_NODLL`이 라이브러리 쪽에만 있으면, 심은 LibRaw 심볼을
        // `__declspec(dllimport)`로 참조하고 라이브러리는 평범한 심볼을 내보내
        // 링크가 깨진다. 실제로 CI에서 `unresolved external symbol
        // __imp_??0LibRaw@@QEAA@I@Z` 아홉 개로 실패했다.
        let mut shim = cc::Build::new();
        shim.cpp(true)
            .std("c++17")
            .file("csrc/libraw_shim.cpp")
            .include("csrc")
            .include(&src)
            .define("LIBRAW_NODLL", None)
            .warnings(true);
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            shim.define("WIN32", None);
            shim.define("_CRT_SECURE_NO_WARNINGS", None);
        }
        shim.compile("libraw_shim");

        // C++ 표준 라이브러리. MSVC는 자동으로 링크한다.
        let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
        match target.as_str() {
            "macos" | "ios" => println!("cargo:rustc-link-lib=c++"),
            "windows" => {}
            _ => println!("cargo:rustc-link-lib=stdc++"),
        }
        return;
    }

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

    // 정적 라이브러리를 링크하므로 심도 dllimport를 쓰면 안 된다. 유닉스에서는
    // 아무 효과가 없다 — `libraw.h`가 이 매크로를 Windows 경로에서만 본다.
    let mut shim = cc::Build::new();
    shim.cpp(true)
        .std("c++17")
        .file("csrc/libraw_shim.cpp")
        .include("csrc")
        .include(&include)
        .define("LIBRAW_NODLL", None)
        .warnings(true);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        shim.define("WIN32", None);
        shim.define("_CRT_SECURE_NO_WARNINGS", None);
    }
    shim.compile("libraw_shim");

    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static={lib_name}");

    // LibRaw가 어떤 라이브러리에 의존하는지는 **빌드 구성에 따라 달라진다.**
    // libjpeg가 있는 환경에서 빌드하면 configure가 그것을 켜므로 jpeg 심볼이
    // 필요해지고, 없는 환경에서는 필요하지 않다. 손으로 나열하면 한쪽 환경에서
    // 반드시 깨진다 — 실제로 개발 머신(libjpeg 없음)에서는 통과하고 CI(libjpeg
    // 있음)에서 링크 오류가 났다.
    //
    // 그래서 LibRaw가 스스로 설치하는 pkg-config 파일을 근거로 삼는다.
    let deps = libraw_link_deps(&lib);
    if deps.iter().any(|d| d == "jpeg") {
        link_vendored_libjpeg();
    }
    for dep in deps {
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

/// vendor에 설치된 정적 libjpeg의 위치와 링크 이름.
#[cfg(feature = "libraw")]
struct VendoredJpeg {
    /// `jpeglib.h`가 있는 디렉터리.
    include: std::path::PathBuf,
    /// 정적 라이브러리가 있는 디렉터리.
    lib_dir: std::path::PathBuf,
    /// 링커에 넘길 이름. MSVC 빌드는 `jpeg-static.lib`, 유닉스는 `libjpeg.a`다.
    link_name: &'static str,
}

/// libjpeg 설치 경로를 정한다. `LIBJPEG_INSTALL_DIR`이 우선이고, 없으면 저장소의
/// `vendor/libjpeg-install`이다. 패키징은 이 변수를 빈 디렉터리로 두어 명시적으로 끈다.
#[cfg(feature = "libraw")]
fn libjpeg_install_dir() -> std::path::PathBuf {
    println!("cargo:rerun-if-env-changed=LIBJPEG_INSTALL_DIR");
    if let Ok(dir) = std::env::var("LIBJPEG_INSTALL_DIR") {
        return std::path::PathBuf::from(dir);
    }
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    manifest
        .parent()
        .and_then(|p| p.parent())
        .expect("워크스페이스 루트를 찾을 수 없다")
        .join("vendor/libjpeg-install")
}

/// 설치 디렉터리에서 헤더와 정적 라이브러리를 찾는다. 둘 중 하나라도 없으면 `None`이다.
///
/// 설치본이 나중에 생기거나 지워져도 빌드 스크립트가 다시 돌도록, 가장 가까운 **존재하는**
/// 조상을 감시한다(없는 경로를 감시하면 cargo가 매번 다시 실행한다 — `main`의 설명 참고).
#[cfg(feature = "libraw")]
fn find_vendored_libjpeg() -> Option<VendoredJpeg> {
    let dir = libjpeg_install_dir();
    let lib_dir = dir.join("lib");
    let mut watch = lib_dir.as_path();
    while !watch.exists() {
        watch = watch.parent()?;
    }
    println!("cargo:rerun-if-changed={}", watch.display());

    let include = dir.join("include");
    if !include.join("jpeglib.h").exists() {
        return None;
    }
    // MSVC용 cmake 빌드는 정적 라이브러리를 `jpeg-static.lib`로 만든다(libjpeg-turbo
    // CMakeLists의 `MSVC_LIKE` 분기). 다른 이름은 유닉스·MinGW 산출물이다.
    let link_name = [
        ("jpeg-static.lib", "jpeg-static"),
        ("jpeg.lib", "jpeg"),
        ("libjpeg.a", "jpeg"),
    ]
    .into_iter()
    .find(|(file, _)| lib_dir.join(file).exists())
    .map(|(_, name)| name)?;
    Some(VendoredJpeg {
        include,
        lib_dir,
        link_name,
    })
}

/// 미리 빌드된 LibRaw가 `-ljpeg`를 요구할 때 vendor libjpeg의 검색 경로를 링커에 넘긴다.
///
/// LibRaw의 `libraw.pc`는 `-ljpeg`만 적고 경로를 적지 않는다. 시스템 패키지를 설치할 수
/// 없는 개발 머신은 libjpeg를 `vendor/libjpeg-install`에 빌드하므로 그 경로를 알려 준다.
/// 설치본이 없으면 시스템 기본 경로의 libjpeg를 링커가 찾는다.
#[cfg(feature = "libraw")]
fn link_vendored_libjpeg() {
    if let Some(jpeg) = find_vendored_libjpeg() {
        println!("cargo:rustc-link-search=native={}", jpeg.lib_dir.display());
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
