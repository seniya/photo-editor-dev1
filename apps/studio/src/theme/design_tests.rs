//! 디자인 시스템(ADR-0154) 계약 검사: 한 높이, 같은 세로선, 패널 밀어내기 없음, 원시 스타일 값 증가 금지.
use super::*;

/// 한 프레임을 주어진 논리 화면 크기로 그린다.
fn frame(
    ctx: &egui::Context,
    size: egui::Vec2,
    events: Vec<egui::Event>,
    ui: impl FnMut(&egui::Context),
) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        ui,
    );
}

/// 테마와 한글 글꼴을 설치한 새 컨텍스트.
fn context() -> egui::Context {
    let ctx = egui::Context::default();
    crate::fonts::install_korean(&ctx).unwrap();
    install(&ctx);
    ctx
}

/// 버튼 종류·토글·분할 선택·입력·선택 상자·탭이 모두 같은 높이를 쓴다.
#[test]
fn controls_share_one_height() {
    let ctx = context();
    let mut heights = Vec::new();
    let mut text = String::from("값");
    let mut choice = 0;
    for _ in 0..2 {
        heights.clear();
        frame(&ctx, egui::vec2(900.0, 600.0), vec![], |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for kind in [Kind::Primary, Kind::Secondary, Kind::Quiet, Kind::Danger] {
                        heights.push((
                            "버튼",
                            button_kind(ui, kind, "확인", true, 0.0).rect.height(),
                        ));
                    }
                    heights.push((
                        "토글",
                        toggle_button(ui, "자동", true, true, 0.0).rect.height(),
                    ));
                    heights.push(("탭", tab(ui, "현상", true, true).rect.height()));
                    heights.push((
                        "입력",
                        ui.add(
                            field(egui::TextEdit::singleline(&mut text))
                                .hint_text("힌트")
                                .desired_width(120.0),
                        )
                        .rect
                        .height(),
                    ));
                    heights.push((
                        "선택",
                        select("design-test-select", "촬영 설정", 120.0)
                            .show_ui(ui, |_| {})
                            .response
                            .rect
                            .height(),
                    ));
                });
                let row = ui.scope(|ui| segmented(ui, &mut choice, &["컬러", "흑백"], 200.0));
                heights.push(("분할", row.response.rect.height()));
            });
        });
    }
    for (name, height) in heights {
        assert!((height - CONTROL_HEIGHT).abs() < 0.5, "{name}: {height}");
    }
}

/// 이름-값 줄의 컨트롤과 슬라이더 막대가 같은 x에서 시작한다(패널 안 세로선 하나).
#[test]
fn form_rows_and_sliders_share_label_column() {
    let ctx = context();
    let mut value = 0.3;
    let mut starts = (0.0, 0.0);
    for _ in 0..2 {
        frame(&ctx, egui::vec2(900.0, 600.0), vec![], |ctx| {
            egui::SidePanel::right("design-panel")
                .exact_width(PANEL_WIDTH)
                .frame(side_frame())
                .show(ctx, |ui| {
                    starts.0 = form_row(ui, "처리", |ui| button(ui, "컬러")).rect.left();
                    ui.horizontal(|ui| {
                        let width = label_width(ui);
                        let label = row_label(ui, "노출", width, ROW_HEIGHT);
                        starts.1 = label.rect.right() + ui.spacing().item_spacing.x;
                    });
                    scaled(ui, "노출", &mut value, -1.0..=1.0, 0.0, Scale::Plain(2));
                });
        });
    }
    assert!((starts.0 - starts.1).abs() < 0.5, "{starts:?}");
}

/// 좁은 패널에서도 패턴이 패널을 매 프레임 밀어내지 않는다(egui 패널은 내용 폭을 따라 커진다).
#[test]
fn patterns_never_push_a_narrow_panel_wider() {
    let ctx = context();
    let mut widths = Vec::new();
    let mut choice = 0;
    for _ in 0..8 {
        frame(&ctx, egui::vec2(800.0, 600.0), vec![], |ctx| {
            let response = egui::SidePanel::right("design-narrow")
                .resizable(true)
                .default_width(PANEL_MIN)
                .frame(side_frame())
                .show(ctx, |ui| {
                    panel_section(
                        ui,
                        "아주 긴 묶음 제목이 패널 폭을 넘는 경우",
                        true,
                        None,
                        |ui| {
                            form_row(ui, "처리", |ui| {
                                let half =
                                    (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                                segmented(ui, &mut choice, &["컬러", "흑백"], half);
                                select(
                                    "design-long",
                                    "아주 긴 프로필 이름이 칸을 넘는 경우",
                                    ui.available_width(),
                                )
                                .show_ui(ui, |_| {});
                            });
                            let _ = group_label_action(ui, "톤", "자동", "자동 톤");
                            fill_row(ui, 4, |ui, width| {
                                for label in ["이전", "자동 켜짐", "동기화…", "초기화"]
                                {
                                    let _ = button_kind(ui, Kind::Secondary, label, true, width);
                                }
                            });
                        },
                    );
                });
            widths.push(response.response.rect.width());
        });
    }
    assert!(
        widths.windows(2).skip(2).all(|w| (w[0] - w[1]).abs() < 0.5),
        "{widths:?}"
    );
    assert!(widths.last().unwrap() <= &(PANEL_MIN + 1.0), "{widths:?}");
}

/// 창 바닥 줄은 한 줄 높이만 차지하고 주 동작이 오른쪽 끝에 온다.
#[test]
fn footer_is_one_row_with_primary_rightmost() {
    let ctx = context();
    let mut rects = (
        egui::Rect::NOTHING,
        egui::Rect::NOTHING,
        egui::Rect::NOTHING,
    );
    for _ in 0..3 {
        frame(&ctx, egui::vec2(900.0, 700.0), vec![], |ctx| {
            dialog("견본", DIALOG_M).show(ctx, |ui| {
                ui.label("본문");
                let top = ui.min_rect().bottom();
                footer(ui, |ui| {
                    rects.1 = primary(ui, "확인", true).rect;
                    rects.2 = button(ui, "취소").rect;
                });
                rects.0 = egui::Rect::from_x_y_ranges(
                    ui.min_rect().x_range(),
                    top..=ui.min_rect().bottom(),
                );
            });
        });
    }
    assert!(rects.0.height() < 2.0 * CONTROL_HEIGHT, "{:?}", rects.0);
    assert!(rects.1.left() > rects.2.right(), "{rects:?}");
}

/// 패널 묶음은 머리줄 클릭으로 접히고 `forced`가 있으면 그 상태를 따른다.
#[test]
fn panel_section_toggles_and_honors_forced_state() {
    /// 한 프레임을 그려 (본문 표시 여부, 머리줄 영역)을 돌려준다.
    fn draw(
        ctx: &egui::Context,
        forced: Option<bool>,
        events: Vec<egui::Event>,
    ) -> (bool, egui::Rect) {
        let mut shown = false;
        let mut header = egui::Rect::NOTHING;
        frame(ctx, egui::vec2(600.0, 400.0), events, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                header = panel_section(ui, "기본", true, forced, |ui| {
                    shown = true;
                    ui.label("본문");
                })
                .rect;
            });
        });
        (shown, header)
    }
    let ctx = context();
    let (open, header) = draw(&ctx, None, vec![]);
    assert!(open);
    let click = |pressed| egui::Event::PointerButton {
        pos: header.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    draw(
        &ctx,
        None,
        vec![egui::Event::PointerMoved(header.center()), click(true)],
    );
    assert!(!draw(&ctx, None, vec![click(false)]).0);
    assert!(!draw(&ctx, None, vec![]).0);
    assert!(draw(&ctx, Some(true), vec![]).0);
    assert!(!draw(&ctx, Some(false), vec![]).0);
}

/// 기준 화면 행렬: 첫 줄은 FHD 100%, 모든 화면의 논리 크기가 최소(1280×720) 이상이다.
#[test]
fn reference_screens_cover_common_windows_setups() {
    assert_eq!(REFERENCE_SCREENS[0].logical(), (1920, 1080, 1.0));
    for screen in REFERENCE_SCREENS {
        let (width, height, _) = screen.logical();
        assert!(width >= 1280 && height >= 720, "{screen:?}");
    }
}

/// 화면 코드(테마 밖)에 새 원시 색·글자 크기·간격 숫자를 늘리지 않는다. 줄이면 기준값도 줄인다.
#[test]
fn raw_style_literals_do_not_grow_outside_theme() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut counts = [0usize; 3];
    for entry in std::fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name.contains("tests") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let code = &text[..inline_tests_start(&text)];
        counts[0] += code.matches("Color32::from_rgb(").count()
            + code.matches("Color32::from_gray(").count()
            + code.matches("Color32::from_rgba_unmultiplied(").count();
        counts[1] += numeric_calls(code, ".size(") + numeric_calls(code, "FontId::proportional(");
        counts[2] += numeric_calls(code, "add_space(");
    }
    // 2026-10-03 roadmap_134 기준. 화면을 옮기며 줄어든 만큼 함께 낮춘다.
    let limits = [14, 8, 0];
    for (index, name) in ["색", "글자 크기", "간격"].iter().enumerate() {
        assert!(
            counts[index] <= limits[index],
            "{name}: {} > {}",
            counts[index],
            limits[index]
        );
    }
}

/// 파일 안 테스트 모듈(`#[cfg(test)] mod 이름 {`)이 시작하는 위치. 없으면 파일 끝.
/// `#[cfg(test)] mod 이름;` 같은 선언은 건너뛴다(main.rs는 앞부분에 이런 선언이 많다).
fn inline_tests_start(text: &str) -> usize {
    text.match_indices("#[cfg(test)]")
        .find(|(index, attr)| {
            let rest = text[index + attr.len()..].trim_start();
            rest.starts_with("mod ")
                && rest
                    .find('{')
                    .is_some_and(|brace| rest.find(';').is_none_or(|semi| brace < semi))
        })
        .map_or(text.len(), |(index, _)| index)
}

/// `call` 뒤에 바로 숫자가 오는 호출 수.
fn numeric_calls(code: &str, call: &str) -> usize {
    code.match_indices(call)
        .filter(|(index, _)| {
            code[index + call.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
        })
        .count()
}
