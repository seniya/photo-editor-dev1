use std::{path::PathBuf, process::Command};

/// 실행본에 소스 커밋을 넣고 존재하는 Git 경로만 추적해 불필요한 반복 빌드를 피한다.
fn main() {
    // Windows 주 스레드 기본 스택은 1MiB다. 편집 명세가 커져 UI 함수의 스택 사용이 늘었으므로
    // Linux 기본(8MiB)보다 넉넉한 16MiB로 링크한다(roadmap_132 G2).
    match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => println!("cargo:rustc-link-arg-bin=studio=/STACK:16777216"),
        Ok("gnu") if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") => {
            println!("cargo:rustc-link-arg-bin=studio=-Wl,--stack,16777216")
        }
        _ => {}
    }
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=../../assets/icon/studio.ico");
        winresource::WindowsResource::new()
            .set_icon("../../assets/icon/studio.ico")
            .compile()
            .expect("Windows 실행 파일 아이콘 포함 실패");
    }
    if let Some(directory) = git(&["rev-parse", "--git-dir"]) {
        let directory = PathBuf::from(directory);
        // worktree의 Git 디렉터리와 공통 refs 위치가 다를 수 있다.
        println!("cargo:rerun-if-changed={}", directory.display());
        if let Some(common) = git(&["rev-parse", "--git-common-dir"]) {
            println!("cargo:rerun-if-changed={common}");
        }
    } else {
        println!("cargo:rerun-if-changed=build.rs");
    }
    println!(
        "cargo:rustc-env=STUDIO_REVISION={}",
        git(&["rev-parse", "--short=12", "HEAD"]).unwrap_or_else(|| "unknown".into())
    );
}

/// Git 부재·소스 아카이브 빌드는 실패시키지 않고 알 수 없는 소스 상태로 구분한다.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()
        .map(|s| s.trim().to_owned())
}
