//! 현재 사진의 보존된 undo 위치를 읽기 전용으로 탐색한다.
use crate::{
    Action,
    history::{History, Timeline},
    snapshot::{self, Group},
    workspace_keyboard as keys,
};
use photo_catalog::PhotoId;
use photo_core::edit::EditSpec;

#[derive(Default)]
pub struct State {
    pub shown: bool,
    id: Option<PhotoId>,
    timeline: Option<Timeline>,
    selected: usize,
    group: Option<Group>,
    focus: Option<egui::Id>,
}

impl State {
    /// 현재 사진/명세/세대가 달라지면 오래된 선택을 버린다. 유휴 조회는 명세를 복제하지 않는다.
    pub fn sync(&mut self, history: &History, id: Option<&PhotoId>, current: EditSpec) {
        if self.id.as_ref() != id {
            *self = Self::default();
            self.id = id.cloned();
        }
        let revision = id.and_then(|id| history.revision(id, current));
        if revision != self.timeline.as_ref().map(|t| t.revision) {
            self.timeline = id.and_then(|id| history.timeline(id, current));
            self.selected = self.timeline.as_ref().map_or(0, |t| t.cursor);
            self.group = None;
        }
        if self.timeline.is_none() {
            self.shown = false;
        }
    }

    /// 현재 사진의 정확한 보존 명세가 있을 때만 창을 연다.
    pub fn available(&self) -> bool {
        self.timeline.is_some()
    }

    /// 선택 위치로 들어온 인접 변경을 반환한다. 첫 보존 위치의 이전 값은 만들지 않는다.
    fn pair(&self) -> Option<(EditSpec, EditSpec)> {
        let t = self.timeline.as_ref()?;
        Some((
            *t.specs.get(self.selected.checked_sub(1)?)?,
            *t.specs.get(self.selected)?,
        ))
    }

    /// 현재/이전/redo 위치와 네 작업 그룹의 실제 변경 수를 요약한다.
    fn label(t: &Timeline, index: usize) -> String {
        let location = match index.cmp(&t.cursor) {
            std::cmp::Ordering::Less => "이전",
            std::cmp::Ordering::Equal => "현재",
            std::cmp::Ordering::Greater => "이후 · redo",
        };
        if index == 0 {
            return format!("0 · {location} · 첫 보존 위치");
        }
        let rows = snapshot::differences(t.specs[index - 1], t.specs[index]);
        let groups = Group::ALL
            .into_iter()
            .filter_map(|g| {
                let count = rows.iter().filter(|r| r.group == g).count();
                (count > 0).then(|| format!("{} {count}", g.label()))
            })
            .collect::<Vec<_>>()
            .join(" · ");
        format!("{index} · {location} · {}항목 · {groups}", rows.len())
    }

    /// 읽기 도구만 제공하고 배경 편집/단축키는 App의 dialog 경계로 막는다.
    pub fn ui(&mut self, ctx: &egui::Context) -> Action {
        keys::surface(ctx, "edit-history", self.shown);
        if !self.shown {
            return Action::None;
        }
        let mut action = Action::None;
        let popup = egui::Popup::is_any_open(ctx);
        let text = keys::text_input_active(ctx);
        let escaped_focus = ctx.memory(|m| m.focused()).is_none()
            && !ctx.input(|i| i.pointer.any_pressed())
            && self
                .focus
                .is_some_and(|id| ctx.memory(|m| m.had_focus_last_frame(id)));
        let mut owned_focus = false;
        egui::Window::new("현재 사진 보정 이력")
            .id(egui::Id::new("edit-history-window"))
            .default_width(510.).max_width((ctx.content_rect().width()-40.).max(240.))
            .resizable(false).collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let close = ui.button("이력 닫기");
                    keys::entry(&close, "edit-history");
                    if close.clicked() { action = Action::HistoryClose; }
                    ui.weak("읽기 전용 · 선택으로 사진이 바뀌지 않습니다");
                });
                owned_focus = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id))
                    .is_some_and(|r| r.layer_id == ui.layer_id());
                let Some(t) = &self.timeline else { return; };
                ui.label(format!("현재 위치 {} / {} · undo {} · redo {}", t.cursor, t.specs.len()-1,
                    if t.cursor > 0 { "가능" } else { "없음" },
                    if t.cursor+1 < t.specs.len() { "가능" } else { "없음" }));
                ui.weak("세션 내 최근 100조작·100사진. 드래그 중간 값은 병합됩니다.\n저장 시점·완전한 작업 기록이 아닙니다. 닫은 뒤 Ctrl+Z/Y로 한 단계씩 이동하세요.");
                let budget = (ctx.content_rect().height()-220.).clamp(120., 330.);
                egui::ScrollArea::vertical().id_salt("edit-history-body").max_height(budget).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    egui::ScrollArea::vertical().id_salt("edit-history-list").max_height(105.).show(ui, |ui| {
                        let t = self.timeline.as_ref().expect("validated timeline");
                        for i in 0..t.specs.len() {
                            let row = ui.selectable_label(self.selected == i, Self::label(t, i));
                            if row.clicked() { self.selected = i; row.request_focus(); }
                        }
                    });
                    ui.separator();
                    self.detail(ui);
                });
            });
        self.focus = ctx.memory(|m| m.focused()).filter(|_| owned_focus);
        if (owned_focus || escaped_focus)
            && !text
            && !popup
            && keys::pressed(ctx, egui::Key::Escape, egui::Modifiers::NONE)
        {
            action = Action::HistoryClose;
        }
        action
    }

    /// 기존 차이 계산과 곡선 고정점을 공유하며 필터는 읽는 행에만 적용한다.
    fn detail(&mut self, ui: &mut egui::Ui) {
        let Some((before, after)) = self.pair() else {
            ui.label("첫 보존 위치입니다. 이전 값은 보관되어 있지 않습니다.");
            return;
        };
        ui.label(format!(
            "위치 {} → {} · 인접 변경",
            self.selected - 1,
            self.selected
        ));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.group, None, "전체");
            for g in Group::ALL {
                ui.selectable_value(&mut self.group, Some(g), g.label());
            }
        });
        let rows = snapshot::differences(before, after);
        let mut count = 0;
        for row in rows
            .iter()
            .filter(|r| self.group.is_none_or(|g| g == r.group))
        {
            count += 1;
            ui.label(format!("{}: {} → {}", row.label, row.before, row.after));
        }
        if count == 0 {
            ui.label("이 그룹에는 변경된 보정이 없습니다.");
        }
        if before.camera_look() != after.camera_look()
            && self.group.is_none_or(|g| g == Group::Color)
        {
            for i in 0..photo_core::camera_look::LOOK_POINTS {
                let a = before.camera_look().map(|c| c.samples()[i]);
                let b = after.camera_look().map(|c| c.samples()[i]);
                if a != b {
                    ui.label(format!(
                        "점 {i}: {} → {}",
                        snapshot::sample_text(a),
                        snapshot::sample_text(b)
                    ));
                }
            }
        }
        ui.weak("비활성 효과 설정도 포함합니다. 곡선은 1항목이며 명세 차이는 픽셀 차이와 다를 수 있습니다.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 서로 다른 저장소 없이 사진 ID와 세 단계 이력을 만든다.
    fn fixture() -> (History, PhotoId, EditSpec) {
        let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
        let mut h = History::default();
        let mut spec = EditSpec::neutral();
        h.observe(&id, spec, false);
        spec.set_exposure_ev(1.);
        h.observe(&id, spec, false);
        spec.set_wb(0.2, -0.3);
        h.observe(&id, spec, false);
        (h, id, spec)
    }

    /// 읽기/선택/필터는 이력과 명세를 보존하며 undo/redo 분기에서 선택을 새로 잡는다.
    #[test]
    fn history_read_only_and_branch_lifetime() {
        let (mut h, id, spec) = fixture();
        let original = h.timeline(&id, spec).unwrap();
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        state.shown = true;
        state.selected = 1;
        state.group = Some(Group::Color);
        for _ in 0..10 {
            state.sync(&h, Some(&id), spec);
        }
        assert_eq!(state.selected, 1);
        assert_eq!(h.timeline(&id, spec).unwrap(), original);
        let previous = h.undo(&id).unwrap();
        state.sync(&h, Some(&id), previous);
        assert_eq!(state.selected, 1);
        assert!(state.group.is_none());
        assert!(State::label(state.timeline.as_ref().unwrap(), 2).contains("redo"));
        let mut changed = previous;
        changed.set_exposure_ev(-0.5);
        h.observe(&id, changed, false);
        state.sync(&h, Some(&id), changed);
        assert_eq!(state.selected, 2);
        assert!(h.redo(&id).is_none());
        state.sync(&h, None, changed);
        assert!(!state.shown);
        assert!(!state.available());
    }

    /// 상한·드래그 병합 및 현재 명세 불일치에서 이전 데이터를 차단한다.
    #[test]
    fn history_bounds_drag_and_mismatch() {
        let (mut h, id, mut spec) = fixture();
        for i in 0..120 {
            spec.set_exposure_ev(i as f32 / 40.);
            h.observe(&id, spec, false);
        }
        let t = h.timeline(&id, spec).unwrap();
        assert_eq!(t.specs.len(), 101);
        for v in [0.4, 0.8, 1.2] {
            spec.set_exposure_ev(v);
            h.observe(&id, spec, true);
        }
        h.observe(&id, spec, false);
        assert_eq!(h.undo(&id), t.specs.last().copied());
        assert_eq!(h.redo(&id), Some(spec));
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        state.shown = true;
        state.sync(&h, Some(&id), EditSpec::neutral());
        assert!(!state.shown);
        assert!(!state.available());
        for i in 2..=102 {
            let other = PhotoId::parse(&format!("{i:032x}")).unwrap();
            h.observe(&other, spec, false);
        }
        assert!(h.timeline(&id, spec).is_none());
        h.observe(&id, spec, false);
        assert_ne!(h.timeline(&id, spec).unwrap().revision, t.revision);
        assert_eq!(h.timeline(&id, spec).unwrap().specs.len(), 1);
    }

    /// 현재 위치/인접 값/닫기를 최소 창 세 배율에서 읽고 키보드로 복귀한다.
    #[test]
    fn history_small_window_keyboard_close() {
        for scale in [1., 1.5, 2.] {
            let (h, id, spec) = fixture();
            let mut state = State::default();
            state.sync(&h, Some(&id), spec);
            state.shown = true;
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx);
            ctx.set_pixels_per_point(scale);
            for step in 0..4 {
                let mut action = Action::None;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800., 600.),
                        )),
                        events: if step == 3 {
                            vec![egui::Event::Key {
                                key: egui::Key::Escape,
                                physical_key: None,
                                pressed: true,
                                repeat: false,
                                modifiers: egui::Modifiers::NONE,
                            }]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    },
                    |ctx| {
                        action = state.ui(ctx);
                    },
                );
                if step == 2 {
                    assert!(output.shapes.iter().any(|s| {
                        match &s.shape {
                            egui::epaint::Shape::Text(t) if t.galley.text() == "이력 닫기" => {
                                s.clip_rect.contains_rect(egui::Rect::from_min_size(
                                    t.pos,
                                    t.galley.size(),
                                )) && t.pos.y < 600.
                            }
                            _ => false,
                        }
                    }));
                }
                if step == 3 {
                    assert!(matches!(action, Action::HistoryClose));
                }
            }
        }
    }
}
