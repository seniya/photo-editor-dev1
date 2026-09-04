//! 한글 글리프를 가진 폰트를 찾아 egui에 붙인다.
//!
//! ## 왜 필요한가
//!
//! egui의 기본 폰트는 라틴 문자와 일부 기호만 담고 있다. UI 문구가 한국어인데 그대로
//! 두면 **모든 글자가 빈 사각형(□)으로 나온다.** 오류는 나지 않으므로 실행해 보지
//! 않으면 알 수 없다 — 실제로 첫 실행 스크린샷에서 발견했다.
//!
//! ## 왜 시스템 폰트를 찾는가
//!
//! 폰트를 바이너리에 넣으면 확실하지만 Noto Sans CJK가 19MB다. 실행 파일이 그만큼
//! 커지고, 대부분의 데스크톱에는 이미 한글 폰트가 있다.
//!
//! 대신 **찾지 못하는 경우를 조용히 넘기지 않는다.** 안내와 설치 명령을 표준 오류로
//! 낸다. 사각형만 보이는 화면을 두고 원인을 짐작하게 만드는 것이 최악이다.
//!
//! ## 찾는 순서
//!
//! 배포판마다 경로가 다르므로 후보를 나열하고, 그것이 모두 없으면 `fc-match`에 묻는다.
//! 후보 목록은 Debian/Ubuntu/Mint, Fedora, Arch, macOS, Windows를 덮는다.

use std::path::PathBuf;

/// 후보 폰트 경로. 앞에서부터 시도한다.
///
/// `.ttc`는 여러 서체를 담은 컬렉션이다. Noto Sans CJK의 각 서체(SC/TC/JP/KR/HK)는
/// 한자 이체자만 다르고 **한글은 같으므로** 인덱스 0으로 충분하다.
const CANDIDATES: &[&str] = &[
    // Debian / Ubuntu / Linux Mint — fonts-noto-cjk
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJKkr-Regular.otf",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    // Debian / Ubuntu — fonts-nanum
    "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
    // Fedora
    "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/nanum/NanumGothic.ttf",
    // Arch
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    // macOS
    "/System/Library/Fonts/AppleSDGothicNeo.ttc",
    "/Library/Fonts/AppleGothic.ttf",
    // Windows
    "C:/Windows/Fonts/malgun.ttf",
    "C:/Windows/Fonts/gulim.ttc",
];

/// 한글 폰트를 찾아 egui 컨텍스트에 붙인다.
///
/// 붙인 폰트 경로를 반환한다. 찾지 못하면 `None`이며, 그때는 안내를 표준 오류로 낸다.
pub fn install_korean(ctx: &egui::Context) -> Option<PathBuf> {
    let path = find()?;
    let bytes = std::fs::read(&path).ok()?;

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "korean".to_owned(),
        std::sync::Arc::new(egui::FontData {
            font: bytes.into(),
            index: 0,
            tweak: egui::FontTweak::default(),
        }),
    );
    // **대체 폰트로 뒤에 붙인다.** 앞에 넣으면 라틴 문자까지 이 폰트로 그려져
    // egui의 기본 서체와 어긋난다. 뒤에 두면 기본 폰트에 없는 글자만 여기서 온다.
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push("korean".to_owned());
    }
    ctx.set_fonts(fonts);
    Some(path)
}

/// 후보 경로를 훑고, 없으면 `fc-match`에 묻는다.
fn find() -> Option<PathBuf> {
    for c in CANDIDATES {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
    }

    // fontconfig가 있으면 그것이 가장 정확하다. 없거나 실패하면 조용히 포기한다.
    if let Some(p) = ask_fontconfig() {
        return Some(p);
    }

    eprintln!("경고: 한글 글리프를 가진 폰트를 찾지 못했습니다. UI 문구가 사각형으로 보입니다.");
    eprintln!("  Debian/Ubuntu/Mint: sudo apt install fonts-noto-cjk");
    eprintln!("  Fedora            : sudo dnf install google-noto-sans-cjk-fonts");
    eprintln!("  Arch              : sudo pacman -S noto-fonts-cjk");
    None
}

/// `fc-match`에 한국어를 지원하는 sans 폰트를 묻는다.
fn ask_fontconfig() -> Option<PathBuf> {
    let out = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", "sans-serif:lang=ko"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    // `.ttc`의 인덱스는 알 수 없으므로 0으로 쓴다. 한글은 어느 서체에도 있다.
    path.is_file().then_some(path)
}
