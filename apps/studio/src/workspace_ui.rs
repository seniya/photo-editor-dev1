//! 사진 작업 공간의 보기 선택과 실제 처리 상태. 편집 정본과 독립적인 세션 UI다.
use egui::{Context, Id};

/// 사진 목록을 숨겨도 선택과 현재 사진은 그대로 유지한다.
pub fn filmstrip_visible(ctx: &Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(Id::new("filmstrip-visible"))
            .unwrap_or(true)
    })
}

/// 언제든 목록을 다시 펼칠 수 있는 도구 막대 스위치다.
pub fn filmstrip_toggle(ui: &mut egui::Ui) {
    let mut visible = filmstrip_visible(ui.ctx());
    ui.toggle_value(&mut visible, "사진 목록")
        .on_hover_text("아래 사진 목록 숨기기 / 펼치기");
    ui.ctx()
        .data_mut(|d| d.insert_temp(Id::new("filmstrip-visible"), visible));
}

/// 분류별로 같은 보정값을 보여 주고 각 분류의 스크롤 위치를 독립적으로 보존한다.
pub fn categories(ui: &mut egui::Ui) -> usize {
    let id = Id::new("adjustment-category");
    let mut category = ui
        .ctx()
        .data(|d| d.get_temp::<usize>(id).unwrap_or(0))
        .min(4);
    ui.horizontal_wrapped(|ui| {
        for (index, label) in ["기본", "색상", "디테일", "구도", "전체"]
            .iter()
            .enumerate()
        {
            ui.selectable_value(&mut category, index, *label);
        }
    });
    ui.separator();
    ui.ctx().data_mut(|d| d.insert_temp(id, category));
    category
}

/// 실제 작업 플래그에서 표시 상태를 고르며 저장 완료와 화면 준비 완료를 혼동하지 않는다.
pub fn activity(
    exporting: bool,
    importing: bool,
    preparing: bool,
    busy: bool,
    pending: bool,
) -> &'static str {
    if exporting {
        "내보내는 중"
    } else if importing {
        "가져오는 중"
    } else if preparing {
        "사진 준비 중"
    } else if busy {
        "작업 처리 중"
    } else if pending {
        "보정 반영 중"
    } else {
        "준비됨"
    }
}

/// 고정 높이 상태 줄과 별도 상세 창으로 긴 오류·저장/XMP 메시지의 접근성을 유지한다.
pub fn status_bar(ctx: &Context, status: &str, error: bool) {
    let id = Id::new("workspace-status-details");
    let mut details = ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let activity = ctx
        .data(|d| d.get_temp::<String>(Id::new("workspace-activity")))
        .unwrap_or_else(|| "준비됨".into());
    egui::TopBottomPanel::bottom("workspace-status")
        .exact_height(32.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let color = if error {
                    crate::theme::ERROR
                } else {
                    crate::theme::MUTED
                };
                ui.colored_label(color, if error { "확인 필요" } else { &activity });
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("상세")
                        .on_hover_text("저장·처리 상태 전체 보기")
                        .clicked()
                    {
                        details = !details;
                    }
                    ui.add(egui::Label::new(egui::RichText::new(status).color(color)).truncate())
                        .on_hover_text(status);
                });
            });
        });
    if details {
        egui::Window::new("작업 상태")
            .open(&mut details)
            .default_width(420.0)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label(&activity);
                if let Some(Some(progress)) =
                    ctx.data(|d| d.get_temp::<Option<String>>(Id::new("preview-progress")))
                {
                    ui.label(progress);
                }
                let enabled = ctx.data(|d| {
                    d.get_temp::<bool>(Id::new("preview-recovery-enabled"))
                        .unwrap_or(false)
                });
                ui.add_enabled_ui(enabled, |ui| {
                    if ui.button("미리보기 다시 시도").clicked() {
                        ctx.data_mut(|d| d.insert_temp(Id::new("preview-retry"), false));
                    }
                    if ui.button("미리보기 자원 비우고 재준비").clicked() {
                        ctx.data_mut(|d| d.insert_temp(Id::new("preview-retry"), true));
                    }
                });
                ui.weak("진행 중인 GPU 작업이 끝난 뒤 다시 시도할 수 있습니다.");
                ui.separator();
                ui.add(egui::Label::new(status).wrap().selectable(true));
            });
    }
    ctx.data_mut(|d| d.insert_temp(id, details));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 모달 표시 여부가 아닌 실제 작업 플래그로 상태 우선순위를 결정한다.
    #[test]
    fn activity_distinguishes_pending_and_completed_work() {
        assert_eq!(activity(false, false, false, false, false), "준비됨");
        assert_eq!(activity(false, false, false, false, true), "보정 반영 중");
        assert_eq!(activity(false, false, true, false, true), "사진 준비 중");
        assert_eq!(activity(false, true, true, false, true), "가져오는 중");
        assert_eq!(activity(true, true, true, true, true), "내보내는 중");
        assert_eq!(activity(false, false, false, true, false), "작업 처리 중");
    }

    /// 실제 보정 패널 분류를 바꿔도 편집 명세를 변경하지 않고 해당 그룹만 노출한다.
    #[test]
    fn categories_filter_real_panel_without_mutating_edits() {
        let ctx = Context::default();
        let mut spec = photo_core::edit::EditSpec::default();
        spec.set_exposure_ev(1.25);
        let before = spec;
        let mut path = String::new();
        let mut band = 0;
        let mut selection = photo_catalog::Selection::default();
        for (category, label) in [
            (0usize, "기본 보정"),
            (1, "색상 믹서"),
            (2, "선명화"),
            (3, "수동 렌즈 보정"),
            (4, "카메라 색감"),
        ] {
            ctx.data_mut(|d| d.insert_temp(Id::new("adjustment-category"), category));
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1440.0, 3000.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        crate::ui(
                            ctx,
                            &mut spec,
                            &mut path,
                            None,
                            "저장됨",
                            false,
                            &mut band,
                            false,
                            true,
                            &mut selection,
                            None,
                        );
                    },
                ));
            }
            position(output.as_ref().unwrap(), label);
            assert_eq!(spec, before);
        }
    }

    /// 실제 작업 공간을 구성하고 사진 영역을 측정한다.
    fn layout_frame(ctx: &Context, app: &mut crate::App, events: Vec<egui::Event>) -> egui::Rect {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                crate::ui(
                    ctx,
                    &mut app.spec,
                    &mut app.path_input,
                    None,
                    "저장됨",
                    false,
                    &mut app.hsl_band,
                    false,
                    true,
                    &mut app.selection,
                    None,
                );
                if filmstrip_visible(ctx) {
                    app.grid.filmstrip(ctx, None, false, None);
                }
                app.view.ui(ctx, true);
            },
        );
        crate::view::canvas(ctx).unwrap()
    }

    /// 패널 경계 드래그와 사진 목록 숨김이 실제 사진 영역을 바꾸며 편집값은 유지한다.
    #[test]
    fn panel_drag_and_filmstrip_visibility_change_actual_canvas() {
        let ctx = Context::default();
        let mut app = crate::App::new(None);
        let before = app.spec;
        for _ in 0..3 {
            layout_frame(&ctx, &mut app, vec![]);
        }
        let initial = crate::view::canvas(&ctx).unwrap();
        let edge = initial.right();
        for (x, pressed) in [(edge, true), (edge - 70.0, true), (edge - 70.0, false)] {
            let pos = egui::pos2(x, 300.0);
            layout_frame(
                &ctx,
                &mut app,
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
        let resized = layout_frame(&ctx, &mut app, vec![]);
        assert!(
            resized.width() < initial.width() - 30.0,
            "{initial:?} -> {resized:?}"
        );
        assert!(resized.width() >= 375.0);
        ctx.data_mut(|d| d.insert_temp(Id::new("filmstrip-visible"), false));
        let hidden = layout_frame(&ctx, &mut app, vec![]);
        assert!(hidden.height() > resized.height() + 100.0);
        assert_eq!(app.spec, before);
    }

    /// egui 텍스트 중심을 찾아 실제 사용자 입력을 보낸다.
    fn position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("라벨 없음: {label}"))
    }

    /// 목록과 분류를 포인터로 바꾸고 긴 오류 상세에 접근한다.
    #[test]
    fn view_controls_and_status_details_accept_pointer_input() {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let message = "저장 오류 · ".repeat(80);
        let mut output = None;
        let mut selected = 0;
        for label in ["사진 목록", "디테일", "상세"] {
            for _ in 0..2 {
                output = Some(ctx.run(Default::default(), |ctx| {
                    status_bar(ctx, &message, true);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        filmstrip_toggle(ui);
                        selected = categories(ui);
                    });
                }));
            }
            let pos = position(output.as_ref().unwrap(), label);
            for pressed in [true, false] {
                let input = egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                };
                output = Some(ctx.run(input, |ctx| {
                    status_bar(ctx, &message, true);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        filmstrip_toggle(ui);
                        selected = categories(ui);
                    });
                }));
            }
        }
        assert!(!filmstrip_visible(&ctx));
        assert_eq!(selected, 2);
        assert!(ctx.data(|d| {
            d.get_temp::<bool>(Id::new("workspace-status-details"))
                .unwrap()
        }));
    }
}
