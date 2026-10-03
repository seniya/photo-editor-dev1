//! 창 조작과 작업 공간 전환을 고정하고 보조 명령을 메뉴에 모은다.
use crate::{Action, command_palette, source_navigation, theme, window_chrome, workspace_keyboard};

/// 현재 작업 대상을 바꾸지 않고 전역 명령만 기존 Action으로 전달한다.
pub fn show(
    ctx: &egui::Context,
    path_input: &mut String,
    has_photo: bool,
    busy: bool,
    developing: bool,
) -> Action {
    let mut action = Action::None;
    egui::TopBottomPanel::top("workspace-header")
        .exact_height(52.0)
        .frame(
            egui::Frame::new()
                .fill(theme::CANVAS)
                .inner_margin(egui::Margin::symmetric(16, 8)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                window_chrome::title(ui);
                ui.add_space(crate::theme::SPACE_M);
                workspace_keyboard::region(ui, "workspace-tools", ui.max_rect());
                let library_button = theme::tab(
                    ui,
                    "라이브러리",
                    !developing,
                    !busy || source_navigation::enabled(ctx),
                );
                workspace_keyboard::apply(&library_button, "workspace-tools");
                if library_button.clicked() {
                    action = Action::Library;
                }
                if theme::tab(
                    ui,
                    "현상",
                    developing,
                    (!busy || source_navigation::enabled(ctx)) && has_photo,
                )
                .clicked()
                {
                    action = Action::Develop;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let maximized = ctx.data(|data| {
                        data.get_temp::<bool>(egui::Id::new("window-maximized"))
                            .unwrap_or(false)
                    });
                    window_chrome::controls(ui, maximized);
                    let next = catalog_menu(ui, busy, path_input);
                    if !matches!(next, Action::None) {
                        action = next;
                    }
                    ui.menu_button("도움말", |ui| {
                        if ui
                            .add_enabled(
                                crate::keyboard_tools_enabled(ctx),
                                egui::Button::new("명령"),
                            )
                            .on_hover_text("작업 명령 검색 · Ctrl+K")
                            .clicked()
                        {
                            command_palette::open(ctx);
                        }
                        if ui
                            .add_enabled(
                                crate::keyboard_tools_enabled(ctx),
                                egui::Button::new("키보드"),
                            )
                            .on_hover_text("작업별 키보드 안내 · F1")
                            .clicked()
                        {
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(egui::Id::new("keyboard-help"), true));
                        }
                        if ui
                            .button("정보")
                            .on_hover_text("앱 정보 · 진단 기록")
                            .clicked()
                        {
                            action = Action::Support;
                        }
                    });
                    if developing
                        && theme::primary(
                            ui,
                            if ctx.content_rect().width() < 1000.0 {
                                "현재 1장 출력…"
                            } else {
                                "현재 사진 내보내기…"
                            },
                            !busy && has_photo,
                        )
                        .clicked()
                    {
                        action = Action::Export;
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new("＋ 가져오기"))
                        .on_hover_text(
                            "사진 폴더를 카탈로그에 등록합니다. 원본 파일은 옮기지 않습니다.",
                        )
                        .clicked()
                    {
                        action = Action::Import;
                    }
                    window_chrome::drag_area(ui);
                });
            });
        });
    action
}

/// 일상 흐름 밖의 관리·복구 작업을 한 메뉴에 모은다(Lightroom의 카탈로그/파일 메뉴에 해당).
///
/// 가져오기·썸네일 준비 중에는 `library-working` 표시로 막는다.
fn catalog_menu(ui: &mut egui::Ui, busy: bool, path_input: &mut String) -> Action {
    let working = ui.ctx().data(|d| {
        d.get_temp::<bool>(egui::Id::new("library-working"))
            .unwrap_or(false)
    });
    let idle = !busy && !working;
    let mut action = Action::None;
    ui.menu_button("카탈로그", |ui| {
        let id = egui::Id::new("batch-tools-expanded");
        let mut batch = ui.ctx().data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        if ui
            .toggle_value(&mut batch, "일괄 도구")
            .on_hover_text("복사한 보정을 선택한 사진에 적용 · 일괄 결과·이력 · 선택 출력")
            .clicked()
        {
            ui.ctx().data_mut(|d| d.insert_temp(id, batch));
            ui.close();
        }
        ui.add_enabled_ui(!busy, |ui| {
            if ui.button("RAW 파일 열기…").clicked() {
                action = Action::Browse;
                ui.close();
            }
            ui.menu_button("경로로 열기", |ui| {
                let edit = ui.add(
                    crate::theme::field(egui::TextEdit::singleline(path_input))
                        .desired_width(260.0)
                        .hint_text("파일 경로"),
                );
                if ui.button("경로 열기").clicked()
                    || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    action = Action::Open;
                    ui.close();
                }
            });
        });
        ui.separator();
        for (label, next) in [
            ("원본 연결 확인", Action::VerifySources),
            ("원본 루트 일괄 재연결…", Action::BatchRelinkOpen),
            ("XMP sidecar 일괄 검토…", Action::BatchXmpOpen),
            ("카탈로그 정본에서 XMP 재구축…", Action::XmpRebuildOpen),
            ("카탈로그 무결성 점검…", Action::IntegrityOpen),
            ("카탈로그 백업…", Action::Backup),
            ("백업 복원…", Action::Restore),
            ("작업 묶음 백업…", Action::BundleBackupOpen),
            ("작업 묶음 복원…", Action::BundleRestoreOpen),
            ("전체 썸네일 준비", Action::Prepare),
        ] {
            if ui.add_enabled(idle, egui::Button::new(label)).clicked() {
                action = next;
                ui.close();
            }
        }
        if ui
            .add_enabled(!busy, egui::Button::new("마지막 일괄 적용 되돌리기"))
            .clicked()
        {
            action = Action::UndoBatch;
            ui.close();
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 실제 텍스트 도형에서 버튼의 가운데를 찾아 포인터 입력에 쓴다.
    fn text_rect(shape: &egui::Shape, label: &str) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.galley.rect.translate(t.pos.to_vec2()))
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_rect(s, label)),
            _ => None,
        }
    }

    /// 테스트도 앱과 같은 상단 패널 및 처리 중 보호를 사용한다.
    fn frame(
        ctx: &egui::Context,
        width: f32,
        busy: bool,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Action) {
        let mut action = Action::None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                theme::install(ctx);
                crate::begin_keyboard_tools(ctx, false);
                action = show(ctx, &mut String::new(), true, busy, true);
                egui::CentralPanel::default().show(ctx, |_| {});
            },
        );
        (output, action)
    }

    /// 작은 창에서도 창 버튼과 작업이 겹치지 않고 실제 포인터는 현재 사진 출력만 요청한다.
    #[test]
    fn compact_header_keeps_export_and_help_reachable() {
        for width in [800.0, 1440.0] {
            for ppp in [1.0, 1.5, 2.0] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(ppp);
                for _ in 0..3 {
                    frame(&ctx, width, false, vec![]);
                }
                let (output, _) = frame(&ctx, width, false, vec![]);
                let label = if width < 1000.0 {
                    "현재 1장 출력…"
                } else {
                    "현재 사진 내보내기…"
                };
                let labels = [
                    "라이브러리",
                    "현상",
                    "＋ 가져오기",
                    label,
                    "도움말",
                    "─",
                    "□",
                    "×",
                ];
                let rects: Vec<_> = labels
                    .iter()
                    .map(|name| {
                        output
                            .shapes
                            .iter()
                            .find_map(|s| text_rect(&s.shape, name))
                            .unwrap_or_else(|| panic!("{name}"))
                    })
                    .collect();
                for (i, rect) in rects.iter().enumerate() {
                    assert!(
                        rect.left() >= 0.0 && rect.right() <= width && rect.bottom() <= 52.0,
                        "{width}@{ppp}: {rect:?}"
                    );
                    for other in rects.iter().skip(i + 1) {
                        assert!(!rect.intersects(*other));
                    }
                }
                let pos = rects[3].center();
                for busy in [false, true] {
                    let mut action = Action::None;
                    for pressed in [true, false] {
                        (_, action) = frame(
                            &ctx,
                            width,
                            busy,
                            vec![
                                egui::Event::PointerMoved(pos),
                                egui::Event::PointerButton {
                                    pos,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ],
                        );
                    }
                    assert!(if busy {
                        matches!(action, Action::None)
                    } else {
                        matches!(action, Action::Export)
                    });
                }
                let pos = rects[4].center();
                for pressed in [true, false] {
                    frame(
                        &ctx,
                        width,
                        false,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
                let (output, _) = frame(&ctx, width, false, vec![]);
                for label in ["정보", "키보드", "명령"] {
                    assert!(
                        output
                            .shapes
                            .iter()
                            .any(|s| text_rect(&s.shape, label).is_some()),
                        "missing {label}"
                    );
                }
            }
        }
    }
}
