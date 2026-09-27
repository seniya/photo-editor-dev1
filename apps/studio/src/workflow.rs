//! 현재 사진·복사 원본·일괄 대상과 그룹을 같은 작업 공간에서 연결한다.
use crate::{Action, App, library};

/// 복사 도구 막대가 표시할 현재 선택·결과·작업 잠금 상태다.
pub struct BarContext {
    /// 현재 페이지에서 체크한 사진 수.
    pub selected: usize,
    /// 복사 원본이 준비됐는가.
    pub can_paste: bool,
    /// 마지막 성공 일괄 적용에서 되돌릴 후보 수.
    pub undo_count: usize,
    /// 실행 중 보존한 최근 일괄 결과가 있는가.
    pub has_result: bool,
    /// 이 카탈로그에 저장되었거나 메모리에 보존된 이력이 있는가.
    pub has_history: bool,
    /// 저장 또는 모달 때문에 배경 작업을 잠그는가.
    pub busy: bool,
}

/// 라이브러리와 현상에서 같은 복사 그룹·선택 대상·실행 위치를 제공한다.
pub fn bar(
    ctx: &egui::Context,
    source: &str,
    groups: &mut photo_core::copy_edits::CopyGroups,
    context: BarContext,
) -> Action {
    let BarContext {
        selected,
        can_paste,
        undo_count,
        has_result,
        has_history,
        busy,
    } = context;
    let mut action = Action::None;
    egui::TopBottomPanel::top("copy-context").show(ctx, |ui| {
        let id = egui::Id::new("batch-tools-expanded");
        let mut expanded = ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        ui.horizontal(|ui| {
            ui.toggle_value(&mut expanded, "일괄 도구")
                .on_hover_text("선택한 사진 보정 적용·출력·이력");
            ui.weak(format!("선택 {selected}장"));
        });
        ctx.data_mut(|d| d.insert_temp(id, expanded));
        if !expanded {
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("batch-tools-scroll")
            .max_height(160.0)
            .show(ui, |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("일괄 대상 {selected}장"));
                        if can_paste {
                            ui.add(egui::Label::new(format!("복사 원본: {source}")).truncate())
                                .on_hover_text(source);
                        } else {
                            ui.weak("현상 화면의 ‘복사’로 보정을 가져오세요.");
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.add_enabled_ui(can_paste, |ui| {
                            ui.checkbox(&mut groups.wb, "WB");
                            ui.checkbox(&mut groups.tone, "노출·톤");
                            ui.checkbox(&mut groups.hsl, "HSL");
                            ui.checkbox(&mut groups.crop, "자르기·수평");
                            ui.checkbox(&mut groups.lens, "수동 렌즈");
                            ui.checkbox(&mut groups.denoise, "노이즈 감소");
                            ui.checkbox(&mut groups.sharpen, "선명화");
                            ui.checkbox(&mut groups.masks, "마스크 전체 교체")
                                .on_hover_text("원본 센서의 상대 위치로 복사합니다. 대상 사진의 방향·구도에 따라 보이는 위치가 달라집니다. 빈 원본은 대상 마스크를 지웁니다.");
                        });
                        if ui
                            .add_enabled(
                                can_paste && selected > 0 && groups.any(),
                                egui::Button::new("선택한 사진에 적용"),
                            )
                            .clicked()
                        {
                            action = Action::PasteBatch;
                        }
                        if ui
                            .add_enabled(undo_count > 0, egui::Button::new("일괄 적용 취소"))
                            .clicked()
                        {
                            action = Action::UndoBatch;
                        }
                        if ui
                            .add_enabled(has_result, egui::Button::new("최근 일괄 결과…"))
                            .clicked()
                        {
                            action = Action::BatchOpenResult;
                        }
                        if ui
                            .add_enabled(has_history, egui::Button::new("일괄 이력…"))
                            .clicked()
                        {
                            action = Action::BatchHistoryOpen;
                        }
                        if ui
                            .add_enabled(selected > 0, egui::Button::new("선택한 사진 출력…"))
                            .clicked()
                        {
                            action = Action::ExportBatch;
                        }
                    });
                });
            });
    });
    action
}

impl App {
    /// 후속 편집을 먼저 저장해 일괄 취소의 버전 충돌 보호에 포함한다.
    pub(crate) fn undo_batch(&mut self) {
        if !self.batch_undo.is_empty()
            && self.request(library::Command::Batch {
                saves: self.batch_undo.clone(),
                undoing: true,
            })
        {
            self.busy = true;
        }
    }

    /// 현상 화면에서 체크 사진 출력도 현재 편집 저장 후 최신 페이지 사진으로 고정한다.
    pub(crate) fn export_batch(&mut self) {
        self.export_from_checks = true;
        self.invalidate_export_plan();
        self.export_directory = None;
        self.export_selection = Some(
            self.grid
                .photos
                .iter()
                .filter(|p| self.grid.selected.contains(&p.id))
                .cloned()
                .collect(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// egui 출력 텍스트의 중심을 찾아 실제 포인터 입력을 같은 위젯에 보낸다.
    fn position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("라벨 없음: {label}"))
    }

    /// 최소 창에서 접힌 도구가 한 줄만 차지하고 펼쳐도 사진 공간을 제한적으로 사용한다.
    #[test]
    fn collapsed_batch_toolbar_preserves_canvas_and_groups() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut groups = photo_core::copy_edits::CopyGroups::default();
        let original = groups;
        let mut height = 0.0;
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
                |ctx| {
                    bar(
                        ctx,
                        "소니 사진.ARW",
                        &mut groups,
                        BarContext {
                            selected: 2,
                            can_paste: true,
                            undo_count: 0,
                            has_result: false,
                            has_history: false,
                            busy: false,
                        },
                    );
                    height = ctx.available_rect().height();
                },
            ));
        }
        assert!(height > 550.0, "접힌 도구 높이: {}", 600.0 - height);
        let pos = position(output.as_ref().unwrap(), "일괄 도구");
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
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
                },
                |ctx| {
                    bar(
                        ctx,
                        "소니 사진.ARW",
                        &mut groups,
                        BarContext {
                            selected: 2,
                            can_paste: true,
                            undo_count: 0,
                            has_result: false,
                            has_history: false,
                            busy: false,
                        },
                    );
                    height = ctx.available_rect().height();
                },
            );
        }
        assert!(ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::new("batch-tools-expanded"))
                .unwrap()
        }));
        assert!(height > 380.0);
        assert_eq!(groups, original);
    }

    /// 실제 그룹 체크박스·적용 버튼 입력과 모달 잠금의 차단을 확인한다.
    #[test]
    fn group_controls_and_apply_are_in_context_and_protected() {
        let ctx = egui::Context::default();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("batch-tools-expanded"), true));
        let mut groups = photo_core::copy_edits::CopyGroups::default();
        let mut latest = None;
        for _ in 0..3 {
            latest = Some(ctx.run(Default::default(), |ctx| {
                bar(
                    ctx,
                    "촬영.DNG",
                    &mut groups,
                    BarContext {
                        selected: 2,
                        can_paste: true,
                        undo_count: 2,
                        has_result: true,
                        has_history: true,
                        busy: false,
                    },
                );
            }));
        }
        for (label, blocked) in [
            ("자르기·수평", false),
            ("선택한 사진에 적용", true),
            ("선택한 사진에 적용", false),
            ("최근 일괄 결과…", false),
            ("일괄 이력…", false),
        ] {
            // 활성 여부가 바뀐 UI를 먼저 제시한 뒤 다음 입력 프레임을 보낸다.
            for _ in 0..2 {
                latest = Some(ctx.run(Default::default(), |ctx| {
                    bar(
                        ctx,
                        "촬영.DNG",
                        &mut groups,
                        BarContext {
                            selected: 2,
                            can_paste: true,
                            undo_count: 2,
                            has_result: true,
                            has_history: true,
                            busy: blocked,
                        },
                    );
                }));
            }
            let pos = position(latest.as_ref().unwrap(), label);
            let mut action = Action::None;
            for pressed in [true, false] {
                latest = Some(ctx.run(
                    egui::RawInput {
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
                    },
                    |ctx| {
                        action = bar(
                            ctx,
                            "촬영.DNG",
                            &mut groups,
                            BarContext {
                                selected: 2,
                                can_paste: true,
                                undo_count: 2,
                                has_result: true,
                                has_history: true,
                                busy: blocked,
                            },
                        );
                    },
                ));
            }
            if label == "자르기·수평" {
                assert!(groups.crop);
            } else if label == "최근 일괄 결과…" {
                assert!(matches!(action, Action::BatchOpenResult));
            } else if label == "일괄 이력…" {
                assert!(matches!(action, Action::BatchHistoryOpen));
            } else if blocked {
                assert!(matches!(action, Action::None));
            } else {
                assert!(matches!(action, Action::PasteBatch));
            }
        }
    }
}
