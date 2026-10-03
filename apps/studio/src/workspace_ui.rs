//! 사진 작업 공간의 보기 선택과 실제 처리 상태. 편집 정본과 독립적으로 저장한다.
use egui::{Context, Id};

/// 카탈로그별 배치만 저장한다. 편집값·사진 선택·작업 중인 초안은 포함하지 않는다.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub panel_width: f32,
    pub filmstrip: bool,
    pub category: usize,
    pub batch_tools: bool,
    pub grid_density: u8,
    pub grid_details: bool,
    pub solo: bool,
}
impl Default for Preferences {
    /// 첫 실행은 사진 목록·기본 분류·360폭, 접힌 일괄 도구로 시작한다.
    fn default() -> Self {
        Self {
            panel_width: crate::theme::PANEL_WIDTH,
            filmstrip: true,
            category: 4,
            batch_tools: false,
            grid_density: 1,
            grid_details: false,
            solo: false,
        }
    }
}
impl Preferences {
    /// 손상 설정은 조용히 보정하지 않고 저장소가 원문을 보존하도록 거부한다.
    pub fn valid(&self) -> bool {
        self.panel_width.is_finite()
            && (crate::theme::PANEL_MIN..=crate::theme::PANEL_MAX).contains(&self.panel_width)
            && self.category < 6
            && self.grid_density < 3
    }

    /// 실제 조작한 egui 배치를 복사하며 닫힌 패널도 마지막 폭을 유지한다.
    pub fn capture(ctx: &Context) -> Self {
        Self {
            panel_width: egui::containers::panel::PanelState::load(ctx, Id::new("develop-panel"))
                .map(|p| {
                    p.rect
                        .width()
                        .clamp(crate::theme::PANEL_MIN, crate::theme::PANEL_MAX)
                })
                .unwrap_or(crate::theme::PANEL_WIDTH),
            filmstrip: filmstrip_visible(ctx),
            category: ctx.data(|d| {
                d.get_temp::<usize>(Id::new("adjustment-category"))
                    .unwrap_or(0)
            }),
            batch_tools: ctx.data(|d| {
                d.get_temp::<bool>(Id::new("batch-tools-expanded"))
                    .unwrap_or(false)
            }),
            grid_density: ctx.data(|d| d.get_temp::<u8>(Id::new("grid-density")).unwrap_or(1)),
            grid_details: ctx
                .data(|d| d.get_temp::<bool>(Id::new("grid-details")).unwrap_or(false)),
            solo: ctx.data(|d| d.get_temp::<bool>(Id::new("develop-solo")).unwrap_or(false)),
        }
    }

    /// 새 카탈로그의 설정을 덮어 적용해 이전 카탈로그의 세션 배치가 섞이지 않게 한다.
    pub fn apply(&self, ctx: &Context) {
        ctx.data_mut(|d| {
            d.insert_temp(Id::new("filmstrip-visible"), self.filmstrip);
            d.insert_temp(Id::new("grid-density"), self.grid_density);
            d.insert_temp(Id::new("grid-details"), self.grid_details);
            d.insert_temp(Id::new("develop-solo"), self.solo);
            d.insert_temp(Id::new("adjustment-category"), self.category);
            d.insert_temp(Id::new("batch-tools-expanded"), self.batch_tools);
            // 기본 폭은 저장하지 않고 패널이 창 크기에 맞춰 고르게 둔다(최소 창은 사진 폭 우선).
            if self.panel_width == crate::theme::PANEL_WIDTH {
                d.remove::<egui::containers::panel::PanelState>(Id::new("develop-panel"));
            } else {
                d.insert_persisted(
                    Id::new("develop-panel"),
                    egui::containers::panel::PanelState {
                        rect: egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(self.panel_width, 100.0),
                        ),
                    },
                );
            }
        });
    }
}

/// 작은 창에서도 사진 폭을 남기고 저장된 폭은 지원 범위 안에서 표시한다.
pub fn panel_max_width(ctx: &Context) -> f32 {
    (ctx.content_rect().width() - 320.0).clamp(crate::theme::PANEL_MIN, crate::theme::PANEL_MAX)
}

/// 배치만 기본값으로 돌리고 사진 편집과 선택·배율은 유지한다.
pub fn reset_layout(ctx: &Context) {
    Preferences::default().apply(ctx);
    ctx.data_mut(|d| d.insert_temp(Id::new("develop-panel-visible"), true));
}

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

/// Lightroom 도구 줄: 자르기(R)·마스크. 누르면 도구 서랍을 열고 다시 누르면 닫는다.
///
/// 반환값은 3(자르기)·4(보정 전체)·5(마스크)다. 이전 작업 공간의 탭 번호(0~2)는 4로 읽는다.
/// `width`는 탭 하나의 최소 폭으로, 같은 줄의 다른 도구와 크기를 맞춘다.
pub fn tool_strip(ui: &mut egui::Ui, enabled: bool, width: f32) -> usize {
    crate::workspace_keyboard::region(ui, "develop-controls", ui.max_rect());
    let id = Id::new("adjustment-category");
    let mut category = ui.ctx().data(|d| d.get_temp::<usize>(id).unwrap_or(4));
    if !matches!(category, 3 | 5) {
        category = 4;
    }
    ui.horizontal(|ui| {
        for (label, index, hint) in [
            ("자르기", 3usize, "자르기·수평 · R"),
            ("마스크", 5, "국소 마스크: 선형·방사형·브러시"),
        ] {
            let response = crate::theme::tab_sized(ui, label, category == index, enabled, width)
                .on_hover_text(hint);
            if response.clicked() {
                if category == index {
                    category = 4;
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(Id::new("crop-overlay-enabled"), false);
                        d.insert_temp(Id::new("crop-active"), false);
                        d.insert_temp(Id::new("mask-draw"), false);
                    });
                } else {
                    crate::develop_tools::open(ui.ctx(), index);
                    category = index;
                }
            }
            if index == 3 {
                crate::workspace_keyboard::apply(&response, "develop-controls");
            }
        }
    });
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
        .frame(crate::theme::toolbar_frame())
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let color = if error {
                    crate::theme::ERROR
                } else {
                    crate::theme::MUTED
                };
                crate::theme::status_badge(ui, if error { "확인 필요" } else { &activity }, error);
                // 키보드로 영역을 옮겼을 때만 현재 영역을 알린다. 평소에는 비워 둔다.
                let region = crate::workspace_keyboard::region_label(ctx);
                if region != "작업 영역" {
                    ui.separator();
                    ui.weak(region);
                }
                if ctx.data(|data| {
                    data.get_temp::<bool>(Id::new("source-preparing"))
                        .unwrap_or(false)
                }) && ui.small_button("열기 취소").clicked()
                {
                    ctx.data_mut(|data| data.insert_temp(Id::new("source-cancel"), true));
                }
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
        crate::theme::dialog("작업 상태", crate::theme::DIALOG_M)
            .open(&mut details)
            .default_width(crate::theme::DIALOG_M)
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
                if ui
                    .button("보기 배치 초기화")
                    .on_hover_text("패널 폭·보정 분류·사진 목록·일괄 도구만 기본값으로 되돌립니다.")
                    .clicked()
                {
                    ctx.data_mut(|d| d.insert_temp(Id::new("layout-reset-request"), true));
                }
                ui.separator();
                ui.add(egui::Label::new(status).wrap().selectable(true));
            });
    }
    ctx.data_mut(|d| d.insert_temp(id, details));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 저장한 배치를 새 컨텍스트와 작은 창에서 복원하고 편집값을 보존한다.
    #[test]
    fn layout_roundtrip_small_window_and_reset_preserve_edits() {
        let preferences = Preferences {
            panel_width: 420.0,
            filmstrip: false,
            category: 2,
            batch_tools: true,
            ..Default::default()
        };
        for width in [640.0, 800.0, 1440.0] {
            let ctx = Context::default();
            preferences.apply(&ctx);
            assert_eq!(Preferences::capture(&ctx), preferences);
            let mut spec = photo_core::edit::EditSpec::neutral();
            spec.set_exposure_ev(1.25);
            let before = spec;
            for _ in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        crate::ui(
                            ctx,
                            &mut spec,
                            &mut String::new(),
                            None,
                            "저장됨",
                            false,
                            &mut 0,
                            false,
                            true,
                            &mut Default::default(),
                            None,
                        );
                        egui::CentralPanel::default().show(ctx, |ui| {
                            assert!(ui.available_width() >= 270.0);
                        });
                    },
                );
            }
            let captured = Preferences::capture(&ctx);
            assert!(captured.valid());
            assert_eq!(
                captured.category, 4,
                "이전 탭 번호는 탭 없는 패널(4)로 읽는다"
            );
            assert!(!captured.filmstrip);
            assert!(captured.batch_tools);
            assert_eq!(spec, before);
            reset_layout(&ctx);
            assert_eq!(Preferences::capture(&ctx), Preferences::default());
            assert_eq!(spec, before);
        }
    }

    /// 최소 창의 상세 창에서 재시도/자원 해제/배치 초기화를 실제 포인터로 요청한다.
    #[test]
    fn recovery_and_layout_reset_buttons_are_reachable() {
        for ppp in [1.0, 1.5, 2.0] {
            let ctx = Context::default();
            ctx.set_pixels_per_point(ppp);
            ctx.data_mut(|d| {
                d.insert_temp(Id::new("workspace-status-details"), true);
                d.insert_temp(Id::new("preview-recovery-enabled"), true);
            });
            for (label, key, expected) in [
                ("미리보기 다시 시도", "preview-retry", false),
                ("미리보기 자원 비우고 재준비", "preview-retry", true),
                ("보기 배치 초기화", "layout-reset-request", true),
            ] {
                let mut output = None;
                for _ in 0..3 {
                    output = Some(ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(800.0, 600.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| status_bar(ctx, "미리보기 실패", true),
                    ));
                }
                let pos = position(output.as_ref().unwrap(), label);
                assert!(pos.x > 0.0 && pos.x < 800.0 && pos.y > 0.0 && pos.y < 600.0);
                for pressed in [true, false] {
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(800.0, 600.0),
                            )),
                            events: vec![
                                egui::Event::PointerMoved(pos),
                                egui::Event::PointerButton {
                                    pos,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: Default::default(),
                                },
                            ],
                            ..Default::default()
                        },
                        |ctx| status_bar(ctx, "미리보기 실패", true),
                    );
                }
                assert_eq!(
                    ctx.data_mut(|d| d.remove_temp::<bool>(Id::new(key))),
                    Some(expected)
                );
            }
        }
    }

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

    /// 탭 없는 Lightroom 순서 패널은 모든 보정 그룹을 한 목록에 보이고 편집 명세를 바꾸지 않는다.
    /// 이전 작업 공간의 탭 번호(0~2)도 같은 목록으로 읽는다.
    #[test]
    fn lightroom_panel_lists_every_group_without_mutating_edits() {
        for stored in [0usize, 2, 4] {
            let ctx = Context::default();
            let mut spec = photo_core::edit::EditSpec::default();
            spec.set_exposure_ev(1.25);
            let before = spec;
            let mut path = String::new();
            let mut band = 0;
            let mut selection = photo_catalog::Selection::default();
            ctx.data_mut(|d| d.insert_temp(Id::new("adjustment-category"), stored));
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
            let output = output.unwrap();
            let mut last = f32::MIN;
            for label in [
                "자르기",
                "기본",
                "노출",
                "자유 곡선 · RGB 그레이딩",
                "색상 믹서 · HSL",
                "디테일",
                "렌즈 교정",
                "톤 범위 · 고급",
                "초기화",
            ] {
                let y = position(&output, label).y;
                assert!(y > last, "{label}는 Lightroom 순서 아래에 있어야 한다");
                last = y;
            }
            assert_eq!(spec, before);
            assert_eq!(
                ctx.data(|d| d.get_temp::<usize>(Id::new("adjustment-category"))),
                Some(4)
            );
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
        let captured = Preferences::capture(&ctx);
        // 최소 창의 기본 폭은 320(사진 폭 480 우선)이고 드래그한 70만큼 넓어진 값을 저장한다.
        assert!(captured.panel_width > 320.0 + 30.0);
        let restored = Context::default();
        captured.apply(&restored);
        assert_eq!(Preferences::capture(&restored), captured);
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

    /// 목록과 도구 줄을 포인터로 바꾸고 긴 오류 상세에 접근한다.
    #[test]
    fn view_controls_and_status_details_accept_pointer_input() {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let message = "저장 오류 · ".repeat(80);
        let mut output = None;
        let mut selected = 0;
        for label in ["사진 목록", "마스크", "상세"] {
            for _ in 0..2 {
                output = Some(ctx.run(Default::default(), |ctx| {
                    status_bar(ctx, &message, true);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        filmstrip_toggle(ui);
                        selected = tool_strip(ui, true, 0.0);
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
                        selected = tool_strip(ui, true, 0.0);
                    });
                }));
            }
        }
        assert!(!filmstrip_visible(&ctx));
        assert_eq!(selected, 5);
        assert!(ctx.data(|d| {
            d.get_temp::<bool>(Id::new("workspace-status-details"))
                .unwrap()
        }));
    }
}
