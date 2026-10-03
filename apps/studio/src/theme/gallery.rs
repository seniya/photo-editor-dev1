//! 컴포넌트 견본(ADR-0154): 토큰·기본 컴포넌트·패턴을 한 화면에 모아 그린다.
//!
//! 화면 캡처(`ui-kit`)로 오너가 개별 화면과 떨어져 부품만 보고 판단할 수 있게 한다. 앱 실행 경로에서는 쓰지 않는다.
use super::*;
use egui::RichText;

/// 견본 화면의 조작 상태. 캡처 사이에 값이 유지되도록 호출자가 보관한다.
#[derive(Clone, Debug)]
pub struct GalleryState {
    exposure: f32,
    contrast: f32,
    temperature: f32,
    clarity: f32,
    mode: usize,
    band: usize,
    auto: bool,
    name: String,
}

impl Default for GalleryState {
    /// 슬라이더가 중립이 아닌 값을 보이도록 고른 초기값.
    fn default() -> Self {
        Self {
            exposure: 0.35,
            contrast: 1.2,
            temperature: 5600.0,
            clarity: -0.2,
            mode: 0,
            band: 2,
            auto: true,
            name: "여름 여행".into(),
        }
    }
}

/// 견본 전체: 가운데에 글자·버튼·입력·상태, 오른쪽에 패널 패턴, 위에 창 패턴.
pub fn gallery(ctx: &egui::Context, state: &mut GalleryState) {
    install(ctx);
    egui::SidePanel::right("gallery-panel")
        .exact_width(PANEL_WIDTH)
        .frame(side_frame())
        .show(ctx, |ui| panel_samples(ui, state));
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(CANVAS).inner_margin(SPACE_XL as i8))
        .show(ctx, |ui| {
            title(ui, "컴포넌트 견본");
            caption(
                ui,
                "토큰 → 기본 컴포넌트 → 패턴. 화면은 이 부품만으로 짠다.",
            );
            ui.add_space(SPACE_L);
            section(ui, "글자 크기", "");
            ui.label(RichText::new("빈 화면 안내 20").size(FONT_DISPLAY));
            ui.label(RichText::new("창 제목 17").size(FONT_TITLE).strong());
            ui.label(RichText::new("패널 묶음 15").size(FONT_SECTION));
            ui.label(RichText::new("본문·버튼 14").size(FONT_BODY));
            caption(ui, "이름표는 form_row·슬라이더 이름 칸으로만 쓴다");
            caption(ui, "보조 설명 12");
            error_text(ui, "오류 문장 14");
            ui.add_space(SPACE_L);
            section(ui, "버튼", "창마다 주 동작은 하나, 나머지는 일반·글자 단추");
            ui.horizontal(|ui| {
                let _ = primary(ui, "내보내기", true);
                let _ = button(ui, "취소");
                let _ = button_kind(ui, Kind::Quiet, "자세히", true, 0.0);
                let _ = danger(ui, "카탈로그에서 제거", true);
                let _ = icon_button(ui, "+", "새로 만들기", true);
            });
            ui.horizontal(|ui| {
                let _ = primary(ui, "내보내기", false);
                let _ = button_kind(ui, Kind::Secondary, "비활성", false, 0.0);
                let _ = toggle_button(ui, "자동 켜짐", state.auto, true, 0.0);
                let _ = toggle_button(ui, "격자", false, false, 0.0);
            });
            ui.add_space(SPACE_L);
            section(ui, "탭·입력·상태", "");
            ui.horizontal(|ui| {
                let _ = tab(ui, "라이브러리", true, true);
                let _ = tab(ui, "현상", false, true);
                let _ = tab(ui, "지도", false, false);
            });
            ui.horizontal(|ui| {
                let _ = ui.add(
                    field(egui::TextEdit::singleline(&mut state.name))
                        .hint_text("컬렉션 이름")
                        .desired_width(200.0),
                );
                let _ = button(ui, "만들기");
                help(ui, "도움말은 ? 표시에 접어 둔다");
            });
            ui.horizontal(|ui| {
                status_badge(ui, "앱에 저장됨", false);
                status_badge(ui, "보정 파일 저장 실패", true);
            });
            ui.add_space(SPACE_L);
            egui::Frame::new()
                .fill(PANEL)
                .corner_radius(RADIUS)
                .show(ui, |ui| {
                    ui.set_width(DIALOG_M);
                    empty_state(
                        ui,
                        "사진이 없습니다",
                        "가져오기(Ctrl+Shift+I)로 폴더의 사진을 카탈로그에 추가하세요.",
                        |ui| {
                            let _ = primary(ui, "폴더 가져오기…", true);
                        },
                    );
                });
        });
    dialog("창 견본", DIALOG_S)
        .default_pos(egui::pos2(560.0, 420.0))
        .show(ctx, |ui| {
            caption(ui, "창은 제목 · 본문 · 바닥 실행 줄로 짠다.");
            form_row(ui, "파일 형식", |ui| {
                let _ = segmented(ui, &mut state.mode, &["JPEG", "TIFF", "PNG"], 180.0);
            });
            footer(ui, |ui| {
                let _ = primary(ui, "확인", true);
                let _ = button(ui, "취소");
            });
        });
}

/// 오른쪽 패널 견본: 묶음 머리·소제목·슬라이더·이름-값 줄·같은 폭 단추 줄.
fn panel_samples(ui: &mut egui::Ui, state: &mut GalleryState) {
    panel_section(ui, "기본", true, None, |ui| {
        form_row(ui, "처리", |ui| {
            let width = ui.available_width();
            segmented(ui, &mut state.mode, &["컬러", "흑백"], width)
        });
        group_label(ui, "흰색 균형");
        scaled(
            ui,
            "색온도",
            &mut state.temperature,
            2000.0..=50000.0,
            5500.0,
            Scale::Kelvin,
        );
        group_label(ui, "톤");
        scaled(
            ui,
            "노출",
            &mut state.exposure,
            -5.0..=5.0,
            0.0,
            Scale::Plain(2),
        );
        scaled(
            ui,
            "대비",
            &mut state.contrast,
            0.2..=3.0,
            1.0,
            Scale::Contrast,
        );
        group_label(ui, "외관");
        scaled(
            ui,
            "부분 대비",
            &mut state.clarity,
            -1.0..=1.0,
            0.0,
            Scale::Percent,
        );
    });
    panel_section(ui, "색상 믹서", true, None, |ui| {
        let bands: Vec<(usize, &str)> = [
            "빨강",
            "주황",
            "노랑",
            "초록",
            "아쿠아",
            "파랑",
            "보라",
            "자홍",
        ]
        .into_iter()
        .enumerate()
        .collect();
        choice_grid(ui, &mut state.band, &bands, 4);
    });
    panel_header(
        ui,
        "스냅샷",
        Some(("＋", "현재 보정을 스냅샷으로 저장", true)),
    );
    list_row(ui, true, "보정 전", "");
    list_row(ui, false, "따뜻하게", "");
    panel_section(ui, "디테일", false, None, |_| {});
    ui.add_space(SPACE_M);
    fill_row(ui, 4, |ui, width| {
        let _ = button_kind(ui, Kind::Secondary, "이전", true, width);
        let _ = toggle_button(ui, "자동", state.auto, true, width);
        let _ = button_kind(ui, Kind::Secondary, "동기화…", true, width);
        let _ = button_kind(ui, Kind::Secondary, "초기화", true, width);
    });
}
