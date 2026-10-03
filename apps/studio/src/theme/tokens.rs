//! 디자인 토큰(ADR-0154): 색 역할·간격·글자·크기의 유일한 출처.
//!
//! 화면 코드는 여기 이름만 쓴다. 숫자를 화면 코드에 직접 쓰지 않아야 고칠 때 한 곳만 바뀐다.
//! 기준은 Lightroom Classic의 어두운 작업 공간(사진이 주인공, 패널은 낮은 대비, 강조는 드물게)이다.
//! 모든 크기는 논리 px이며 4px 격자를 따른다. Windows 배율은 egui가 곱한다.
use egui::Color32;

// ── 색 역할 ──────────────────────────────────────────────────────────
// 배경은 어두운 순서로 캔버스 < 입력 칸 < 패널 < 표면 < 버튼 < 호버 < 선택이다.

/// 사진 뒤 배경. 가장 어둡게 두어 사진 대비를 해치지 않는다.
pub const CANVAS: Color32 = Color32::from_gray(24);
/// 입력 칸·히스토그램 바탕. 패널보다 한 단계 들어가 보인다.
pub const FIELD: Color32 = Color32::from_gray(30);
/// 패널·도구 막대 바탕.
pub const PANEL: Color32 = Color32::from_gray(38);
/// 패널 안 묶음 머리·카드처럼 한 단계 올라온 면.
pub const CARD: Color32 = Color32::from_gray(46);
/// 떠 있는 창 바탕. 패널보다 살짝 밝아 겹쳐도 구분된다.
pub const WINDOW: Color32 = Color32::from_gray(42);
/// 일반 버튼 바탕. 패널과 확실히 구분되어 "누를 수 있다"가 보여야 한다.
pub const BUTTON: Color32 = Color32::from_gray(58);
/// 마우스를 올린 컨트롤.
pub const HOVER: Color32 = Color32::from_gray(68);
/// 선택·눌림 상태.
pub const SELECTED: Color32 = Color32::from_gray(78);
/// 슬라이더 막대. 패널 바탕에서 막대 위치가 읽혀야 한다.
pub const RAIL: Color32 = Color32::from_gray(84);
/// 구분선·테두리.
pub const BORDER: Color32 = Color32::from_gray(56);

/// 본문·값 글자.
pub const TEXT: Color32 = Color32::from_gray(222);
/// 이름표·보조 설명. Lightroom처럼 이름은 값보다 한 단계 흐리다.
pub const MUTED: Color32 = Color32::from_gray(160);
/// 비활성 글자.
pub const DISABLED: Color32 = Color32::from_gray(108);

/// 포커스·현재 위치 표시. 화면에서 드물게만 쓴다.
pub const ACCENT: Color32 = Color32::from_rgb(151, 185, 210);
/// 주 동작 버튼 바탕(창마다 하나).
pub const PRIMARY: Color32 = Color32::from_rgb(58, 92, 120);
/// 오류·실패 글자.
pub const ERROR: Color32 = Color32::from_rgb(255, 157, 142);
/// 켜져 있는 동안 결과가 넓게 퍼지는 상태(자동 동기화 등) 경고.
pub const WARNING: Color32 = Color32::from_rgb(240, 190, 60);

// ── 간격(4px 격자) ───────────────────────────────────────────────────

/// 붙어 있는 요소 사이(아이콘과 글자).
pub const SPACE_XS: f32 = 2.0;
/// 같은 묶음 안 컨트롤 사이.
pub const SPACE_S: f32 = 4.0;
/// 줄과 줄 사이, 기본 간격.
pub const SPACE_M: f32 = 8.0;
/// 패널 안쪽 여백.
pub const SPACE_L: f32 = 12.0;
/// 묶음과 묶음 사이, 창 안쪽 여백.
pub const SPACE_XL: f32 = 16.0;
/// 큰 영역 사이(빈 화면 안내 위아래).
pub const SPACE_XXL: f32 = 24.0;

// ── 글자 크기 ────────────────────────────────────────────────────────
// 한글은 같은 크기의 라틴 글자보다 빽빽하므로 본문을 14로 둔다.

/// 보조 설명·배지·단축키 안내.
pub const FONT_CAPTION: f32 = 12.0;
/// 본문·이름표·버튼.
pub const FONT_BODY: f32 = 14.0;
/// 패널 묶음 머리(기본·톤 곡선 등).
pub const FONT_SECTION: f32 = 15.0;
/// 창 제목.
pub const FONT_TITLE: f32 = 17.0;
/// 별점·깃발 같은 기호. 글자보다 조금 커야 눌러 볼 크기가 된다.
pub const FONT_GLYPH: f32 = 17.0;
/// 빈 화면의 큰 안내.
pub const FONT_DISPLAY: f32 = 20.0;

// ── 크기 ─────────────────────────────────────────────────────────────

/// 모든 버튼·입력·선택 상자의 높이. 줄마다 컨트롤 크기가 달라 보이지 않게 한다.
pub const CONTROL_HEIGHT: f32 = 28.0;
/// 도구 막대 아이콘 단추처럼 빽빽한 줄의 컨트롤 높이.
pub const CONTROL_COMPACT: f32 = 24.0;
/// 한 줄 슬라이더·목록 줄의 높이.
pub const ROW_HEIGHT: f32 = 24.0;
/// 패널 묶음 머리의 높이.
pub const SECTION_HEIGHT: f32 = 32.0;
/// 슬라이더 숫자 칸 폭. 모든 슬라이더의 숫자가 같은 세로선에 선다.
pub const VALUE_WIDTH: f32 = 52.0;
/// 이름 칸 폭의 하한·상한. 슬라이더·이름-값 줄이 같은 x에서 시작한다.
pub const LABEL_MIN: f32 = 64.0;
/// 이름 칸 폭 상한.
pub const LABEL_MAX: f32 = 96.0;
/// 입력 칸 위아래 여백. 본문 한 줄(약 18) + 2×5 = [`CONTROL_HEIGHT`].
pub const FIELD_PAD_Y: i8 = 5;
/// 모서리 반경.
pub const RADIUS: u8 = 3;
/// 창 모서리 반경.
pub const WINDOW_RADIUS: u8 = 6;

/// 오른쪽(현상) 패널 기본 폭.
pub const PANEL_WIDTH: f32 = 360.0;
/// 오른쪽 패널 최소 폭. 저장된 작업 공간의 허용 범위이기도 하다.
pub const PANEL_MIN: f32 = 280.0;
/// 오른쪽 패널 최대 폭.
pub const PANEL_MAX: f32 = 480.0;
/// 왼쪽(소스·사전 설정) 패널 기본 폭.
pub const SIDE_WIDTH: f32 = 240.0;

/// 창 폭 단계. 같은 종류의 창은 같은 폭을 쓴다.
pub const DIALOG_S: f32 = 360.0;
/// 일반 설정·확인 창.
pub const DIALOG_M: f32 = 480.0;
/// 목록·검토 창.
pub const DIALOG_L: f32 = 640.0;
/// 표가 넓은 검토 창.
pub const DIALOG_XL: f32 = 760.0;

/// 창 제목줄과 창 위아래 여백의 높이(본문 높이를 정할 때 창 전체에서 뺀다).
pub const DIALOG_TITLE_HEIGHT: f32 = FONT_TITLE * 2.0 + 2.0 * SPACE_XL + SPACE_XXL;
/// 창 바닥 실행 줄([`super::footer`])이 차지하는 높이: 위 간격·구분선·아래 간격·단추와 줄 간격.
pub const FOOTER_HEIGHT: f32 = SPACE_S * 2.0 + 1.0 + CONTROL_HEIGHT + (SPACE_S + SPACE_XS) * 4.0;

// ── 기준 화면 ────────────────────────────────────────────────────────

/// 설계·캡처 기준 화면 하나. `width`·`height`는 Windows가 보고하는 물리 해상도, `scale`은 배율이다.
/// 앱 실행에는 쓰지 않고 배치 테스트·캡처가 쓴다.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// 캡처 파일과 문서에서 부르는 이름.
    pub name: &'static str,
    /// 물리 폭(px).
    pub width: u32,
    /// 물리 높이(px).
    pub height: u32,
    /// Windows 배율(1.25 = 125%).
    pub scale: f32,
}

#[cfg(test)]
impl Screen {
    /// egui가 보는 논리 크기와 배율 `(폭, 높이, 배율)`.
    pub fn logical(self) -> (u32, u32, f32) {
        (
            (self.width as f32 / self.scale).round() as u32,
            (self.height as f32 / self.scale).round() as u32,
            self.scale,
        )
    }
}

/// 사용 비중이 큰 Windows 화면 순서. 첫 줄이 설계 기준, `최소`는 깨지지 않아야 하는 하한이다.
/// 오너 화면(5120×1440 125%)은 넓은 화면 점검용이며 기준이 아니다.
#[cfg(test)]
pub const REFERENCE_SCREENS: [Screen; 7] = [
    Screen {
        name: "기준 FHD",
        width: 1920,
        height: 1080,
        scale: 1.0,
    },
    Screen {
        name: "노트북 FHD 125%",
        width: 1920,
        height: 1080,
        scale: 1.25,
    },
    Screen {
        name: "QHD",
        width: 2560,
        height: 1440,
        scale: 1.0,
    },
    Screen {
        name: "4K 150%",
        width: 3840,
        height: 2160,
        scale: 1.5,
    },
    Screen {
        name: "최소 HD",
        width: 1366,
        height: 768,
        scale: 1.0,
    },
    Screen {
        name: "최소 FHD 150%",
        width: 1920,
        height: 1080,
        scale: 1.5,
    },
    Screen {
        name: "울트라와이드 125%",
        width: 5120,
        height: 1440,
        scale: 1.25,
    },
];
