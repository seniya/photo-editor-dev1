//! 현재 사진·복사 원본·일괄 대상과 그룹을 같은 작업 공간에서 연결한다.
use crate::{Action, App, library};

/// 라이브러리와 현상에서 같은 복사 그룹·선택 대상·실행 위치를 제공한다.
pub fn bar(
    ctx: &egui::Context,
    source: &str,
    groups: &mut photo_core::copy_edits::CopyGroups,
    selected: usize,
    can_paste: bool,
    can_undo: bool,
    busy: bool,
) -> Action {
    let mut action = Action::None;
    egui::TopBottomPanel::top("copy-context").show(ctx, |ui| {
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
                });
                if ui
                    .add_enabled(
                        can_paste
                            && selected > 0
                            && (groups.wb || groups.tone || groups.hsl || groups.crop),
                        egui::Button::new("선택에 적용"),
                    )
                    .clicked()
                {
                    action = Action::PasteBatch;
                }
                if ui
                    .add_enabled(can_undo, egui::Button::new("일괄 적용 취소"))
                    .clicked()
                {
                    action = Action::UndoBatch;
                }
                if ui
                    .add_enabled(selected > 0, egui::Button::new("선택 출력…"))
                    .clicked()
                {
                    action = Action::ExportBatch;
                }
            });
        });
    });
    action
}

impl App {
    /// 현재 사진의 미저장 값을 확정한 뒤 그룹별 대상 스냅숏을 만든다.
    pub(crate) fn paste_batch(&mut self) {
        if let Some(source) = self.clipboard {
            let saves = self
                .grid
                .photos
                .iter()
                .filter(|p| self.grid.selected.contains(&p.id))
                .map(|p| library::Save {
                    photo: p.clone(),
                    spec: self.copy_groups.apply(&source, &p.spec),
                    selection: p.selection.clone(),
                })
                .collect();
            if self.request(library::Command::Batch {
                saves,
                undoing: false,
            }) {
                self.busy = true;
            }
        } else {
            self.info("편집 화면에서 먼저 보정을 복사하세요.".into());
        }
    }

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

    /// 현상 화면에서 선택 출력도 현재 편집 저장 후 최신 페이지 사진으로 고정한다.
    pub(crate) fn export_batch(&mut self) {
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

    /// 실제 그룹 체크박스·적용 버튼 입력과 모달 잠금의 차단을 확인한다.
    #[test]
    fn group_controls_and_apply_are_in_context_and_protected() {
        let ctx = egui::Context::default();
        let mut groups = photo_core::copy_edits::CopyGroups::default();
        let mut latest = None;
        for _ in 0..3 {
            latest = Some(ctx.run(Default::default(), |ctx| {
                bar(ctx, "촬영.DNG", &mut groups, 2, true, true, false);
            }));
        }
        for (label, blocked) in [
            ("자르기·수평", false),
            ("선택에 적용", true),
            ("선택에 적용", false),
        ] {
            // 활성 여부가 바뀐 UI를 먼저 제시한 뒤 다음 입력 프레임을 보낸다.
            for _ in 0..2 {
                latest = Some(ctx.run(Default::default(), |ctx| {
                    bar(ctx, "촬영.DNG", &mut groups, 2, true, true, blocked);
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
                        action = bar(ctx, "촬영.DNG", &mut groups, 2, true, true, blocked);
                    },
                ));
            }
            if label == "자르기·수평" {
                assert!(groups.crop);
            } else if blocked {
                assert!(matches!(action, Action::None));
            } else {
                assert!(matches!(action, Action::PasteBatch));
            }
        }
    }
}
