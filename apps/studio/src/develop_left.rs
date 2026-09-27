//! 현상 왼쪽 패널: 이력(Lightroom History, roadmap_131 D2).
//!
//! 세션 편집 이력을 최신순으로 보인다. 단계를 누르면 그 단계로 이동하고(Ctrl+Z/Y와 같은 이력),
//! 마우스를 올리면 그 단계를 화면에만 미리 보인다. 이름은 앞 단계와의 첫 차이로 만든다.
use crate::history::Timeline;
use photo_core::edit::EditSpec;

/// 패널에서 일어난 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// 이 단계(타임라인 위치)로 이동.
    Jump(usize),
}

/// 왼쪽 패널을 보일지(F7). 기본은 넓은 창에서만 보인다.
pub fn visible(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("develop-left-visible")))
        .unwrap_or(ctx.content_rect().width() >= 1400.0)
}

/// 왼쪽 패널 표시를 바꾼다.
pub fn set_visible(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("develop-left-visible"), on));
}

/// 한 단계의 이름: 앞 단계와 달라진 첫 항목과 새 값(여러 개면 개수를 붙인다).
pub fn step_label(before: EditSpec, after: EditSpec) -> String {
    let rows = crate::snapshot::differences(before, after);
    match rows.as_slice() {
        [] => "변경 없음".into(),
        [one] => format!("{} {}", one.label, one.after),
        [first, rest @ ..] => format!("{} {} 외 {}개", first.label, first.after, rest.len()),
    }
}

/// 패널을 그린다. 반환: (이벤트, 마우스를 올린 단계의 명세).
pub fn show(
    ctx: &egui::Context,
    timeline: Option<&Timeline>,
    busy: bool,
) -> (Option<Event>, Option<EditSpec>) {
    let mut event = None;
    let mut hover = None;
    if !visible(ctx) {
        return (None, None);
    }
    egui::SidePanel::left("develop-left")
        .default_width(220.0)
        .resizable(true)
        .frame(
            egui::Frame::new()
                .fill(crate::theme::PANEL)
                .inner_margin(egui::Margin::same(10)),
        )
        .show(ctx, |ui| {
            ui.strong("이력");
            ui.weak("누르면 그 단계로 · 올리면 미리 보기 · F7 접기");
            ui.separator();
            let Some(timeline) = timeline else {
                ui.weak("사진을 열면 보정 단계가 쌓입니다.");
                return;
            };
            egui::ScrollArea::vertical()
                .id_salt("develop-history")
                .show(ui, |ui| {
                    for index in (0..timeline.specs.len()).rev() {
                        let label = if index == 0 {
                            "시작".to_owned()
                        } else {
                            step_label(timeline.specs[index - 1], timeline.specs[index])
                        };
                        let current = index == timeline.cursor;
                        let text = egui::RichText::new(label).size(12.0);
                        let text = if index > timeline.cursor {
                            text.weak()
                        } else {
                            text
                        };
                        let response = ui
                            .add_enabled(!busy, egui::Button::selectable(current, text).truncate());
                        if response.hovered() && !current {
                            hover = Some(timeline.specs[index]);
                        }
                        if response.clicked() && !current {
                            event = Some(Event::Jump(index));
                        }
                    }
                });
        });
    (event, hover)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 단계 이름은 첫 차이와 새 값, 여러 차이는 개수를 붙인다.
    #[test]
    fn step_labels_name_the_change() {
        let before = EditSpec::neutral();
        let mut after = before;
        after.set_exposure_ev(0.5);
        assert!(
            step_label(before, after).starts_with("노출"),
            "{}",
            step_label(before, after)
        );
        after.set_shadows(0.2);
        assert!(step_label(before, after).contains("외 1개"));
        assert_eq!(step_label(before, before), "변경 없음");
    }

    /// 단계를 누르면 이동 이벤트, 마우스를 올리면 그 단계를 미리 보기로 돌려준다.
    #[test]
    fn click_jumps_and_hover_previews() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        set_visible(&ctx, true);
        let mut a = EditSpec::neutral();
        a.set_exposure_ev(0.5);
        let mut b = a;
        b.set_exposure_ev(1.0);
        let timeline = Timeline {
            revision: 1,
            cursor: 2,
            specs: vec![EditSpec::neutral(), a, b],
        };
        let mut pos = None;
        for _ in 0..2 {
            let out = ctx.run(Default::default(), |ctx| {
                show(ctx, Some(&timeline), false);
            });
            pos = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "시작" => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            });
        }
        let pos = pos.expect("시작 단계");
        let mut result = (None, None);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::PointerMoved(pos)],
                ..Default::default()
            },
            |ctx| result = show(ctx, Some(&timeline), false),
        );
        assert_eq!(result.1, Some(EditSpec::neutral()), "올리면 미리 보기");
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    }],
                    ..Default::default()
                },
                |ctx| {
                    let r = show(ctx, Some(&timeline), false);
                    if r.0.is_some() {
                        result = r;
                    }
                },
            );
        }
        assert_eq!(result.0, Some(Event::Jump(0)));
    }
}
