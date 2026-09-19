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
    query: String,
    scope: Scope,
    scroll_selected: bool,
}

/// 편집 커서와 비교한 목록 범위이며 선택/편집 커서를 바꾸지 않는다.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    All,
    Before,
    Current,
    Redo,
}

impl Scope {
    /// 세션 현재 위치와의 순서로만 필터한다.
    fn includes(self, index: usize, cursor: usize) -> bool {
        match self {
            Self::All => true,
            Self::Before => index < cursor,
            Self::Current => index == cursor,
            Self::Redo => index > cursor,
        }
    }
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
            self.query.clear();
            self.scope = Scope::All;
            self.scroll_selected = true;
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

    /// 제한된 보존 목록의 그룹·항목명·정확한 전후 값에서 모든 검색어를 찾는다.
    fn visible(&self) -> Vec<usize> {
        let Some(t) = &self.timeline else {
            return Vec::new();
        };
        let words: Vec<_> = self
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        (0..t.specs.len())
            .filter(|&i| {
                if !self.scope.includes(i, t.cursor) {
                    return false;
                }
                if words.is_empty() {
                    return true;
                }
                let mut text = Self::label(t, i);
                if i > 0 {
                    text.push_str(&snapshot::difference_report("", t.specs[i - 1], t.specs[i]));
                }
                let text = text.to_lowercase();
                words.iter().all(|word| text.contains(word))
            })
            .collect()
    }

    /// 검색 결과 안에서 읽기 선택만 이동한다. 숨겨진 선택은 이동 방향의 첫 경계에서 재진입한다.
    fn navigate(&mut self, visible: &[usize], key: egui::Key) {
        if visible.is_empty() {
            return;
        }
        let last = visible.len() - 1;
        let position = visible.iter().position(|i| *i == self.selected);
        let index = match key {
            egui::Key::Home => 0,
            egui::Key::End => last,
            egui::Key::ArrowUp => position.map_or(last, |p| p.saturating_sub(1)),
            egui::Key::ArrowDown => position.map_or(0, |p| (p + 1).min(last)),
            egui::Key::PageUp => position.map_or(last, |p| p.saturating_sub(10)),
            egui::Key::PageDown => position.map_or(0, |p| (p + 10).min(last)),
            _ => return,
        };
        self.selected = visible[index];
        self.scroll_selected = true;
    }

    /// 검색을 해제하고 실제 현재 보정 위치를 읽기 선택으로 찾는다.
    fn locate_current(&mut self) {
        self.query.clear();
        self.scope = Scope::All;
        self.selected = self.timeline.as_ref().map_or(0, |t| t.cursor);
        self.scroll_selected = true;
    }

    /// 목록 검색/범위 도구는 상세 그룹 필터와 독립적으로 유지한다.
    fn filters(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id_salt("history-query")
                    .char_limit(128)
                    .desired_width(200.)
                    .hint_text("이력의 변경 이름·값 검색"),
            );
            keys::register(&input, "edit-history-search");
            if ui.button("검색·범위 지우기").clicked() {
                self.query.clear();
                self.scope = Scope::All;
            }
            if ui.button("현재 위치 찾기").clicked() {
                self.locate_current();
            }
        });
        ui.horizontal_wrapped(|ui| {
            let cursor = self.timeline.as_ref().map_or(0, |t| t.cursor);
            let len = self.timeline.as_ref().map_or(0, |t| t.specs.len());
            for (scope, label) in [
                (Scope::All, "전체 위치"),
                (Scope::Before, "이전"),
                (Scope::Current, "현재"),
                (Scope::Redo, "이후 redo"),
            ] {
                let count = (0..len).filter(|&i| scope.includes(i, cursor)).count();
                ui.selectable_value(&mut self.scope, scope, format!("{label} {count}"));
            }
        });
    }

    /// 목록에 포커스가 있을 때만 이동 키를 소비하여 숫자/검색/배경 입력을 보호한다.
    fn list_navigation(&mut self, ui: &mut egui::Ui, visible: &[usize]) {
        ui.horizontal_wrapped(|ui| {
            let focus = ui.button("목록 탐색");
            keys::register(&focus, "edit-history-list-focus");
            keys::lock_arrows(&focus);
            if focus.clicked() {
                focus.request_focus();
            }
            if focus.has_focus() {
                for key in [
                    egui::Key::Home,
                    egui::Key::End,
                    egui::Key::ArrowUp,
                    egui::Key::ArrowDown,
                    egui::Key::PageUp,
                    egui::Key::PageDown,
                ] {
                    if keys::pressed(ui.ctx(), key, egui::Modifiers::NONE) {
                        self.navigate(visible, key);
                    }
                }
            }
            for (label, key) in [
                ("첫 결과", egui::Key::Home),
                ("이전 결과", egui::Key::ArrowUp),
                ("다음 결과", egui::Key::ArrowDown),
                ("마지막 결과", egui::Key::End),
            ] {
                if ui
                    .add_enabled(!visible.is_empty(), egui::Button::new(label))
                    .clicked()
                {
                    self.navigate(visible, key);
                }
            }
        });
        ui.weak(format!(
            "검색 결과 {}개 · 선택 위치 {} · 목록 탐색에서 ↑↓/Home/End/Page 키",
            visible.len(),
            self.selected
        ));
        if !visible.contains(&self.selected) {
            ui.label("선택 위치가 검색·범위에 가려져 있습니다. 상세 값은 기존 선택입니다.");
        }
    }

    /// 읽기 도구만 제공하고 배경 편집/단축키는 App의 dialog 경계로 막는다.
    pub fn ui(&mut self, ctx: &egui::Context) -> Action {
        keys::surface(ctx, "edit-history", self.shown);
        if !self.shown {
            return Action::None;
        }
        let mut action = Action::None;
        let popup = egui::Popup::is_any_open(ctx);
        let text = keys::text_input_active(ctx)
            || (ctx.memory(|m| m.focused()).is_none()
                && self.focus.is_some_and(|id| {
                    ctx.memory(|m| m.had_focus_last_frame(id))
                        && egui::TextEdit::load_state(ctx, id).is_some()
                }));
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
                    self.filters(ui);
                    let visible = self.visible();
                    self.list_navigation(ui, &visible);
                    egui::ScrollArea::vertical().id_salt("edit-history-list").max_height(105.).show(ui, |ui| {
                        let t = self.timeline.as_ref().expect("validated timeline");
                        for i in visible.iter().copied() {
                            let row = ui.selectable_label(self.selected == i, Self::label(t, i));
                            if row.clicked() { self.selected = i; row.request_focus(); }
                            if self.selected == i && self.scroll_selected { row.scroll_to_me(Some(egui::Align::Center)); }
                        }
                        if visible.is_empty() { ui.label("검색·범위에 맞는 이력이 없습니다."); }
                        if !visible.is_empty() { self.scroll_selected = false;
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
    /// 검색 조건은 읽기 선택과 undo 커서를 바꾸지 않고 redo/값/그룹을 함께 찾는다.
    #[test]
    fn history_search_scope_and_hidden_selection() {
        let (mut h, id, spec) = fixture();
        let before = h.undo(&id).unwrap();
        let mut state = State::default();
        state.sync(&h, Some(&id), before);
        let timeline = state.timeline.clone();
        state.query = "색상 0.2".into();
        state.scope = Scope::Redo;
        assert_eq!(state.visible(), vec![2]);
        assert_eq!(state.selected, 1);
        state.navigate(&state.visible(), egui::Key::ArrowDown);
        assert_eq!(state.selected, 2);
        state.group = Some(Group::Basic);
        assert_eq!(state.visible(), vec![2]);
        state.query = "없는 조건".into();
        assert!(state.visible().is_empty());
        state.navigate(&[], egui::Key::End);
        assert_eq!(state.selected, 2);
        state.locate_current();
        assert_eq!(state.selected, 1);
        assert_eq!(state.visible(), vec![0, 1, 2]);
        assert_eq!(state.timeline, timeline);
        assert_eq!(h.redo(&id), Some(spec));
        state.query = "노출".into();
        state.sync(&h, Some(&id), spec);
        assert!(state.query.is_empty());
    }

    /// 100단계 경계·페이지 이동·숨겨진 선택에서의 방향 재진입을 확인한다.
    #[test]
    fn history_navigation_bounds_and_current_lookup() {
        let (mut h, id, mut spec) = fixture();
        for i in 0..120 {
            spec.set_exposure_ev(i as f32 / 40.);
            h.observe(&id, spec, false);
        }
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        let rows = state.visible();
        state.navigate(&rows, egui::Key::Home);
        assert_eq!(state.selected, 0);
        state.navigate(&rows, egui::Key::ArrowUp);
        assert_eq!(state.selected, 0);
        state.navigate(&rows, egui::Key::PageDown);
        assert_eq!(state.selected, 10);
        state.navigate(&rows, egui::Key::End);
        assert_eq!(state.selected, 100);
        state.navigate(&rows, egui::Key::ArrowDown);
        assert_eq!(state.selected, 100);
        state.navigate(&[1, 3, 5], egui::Key::ArrowUp);
        assert_eq!(state.selected, 5);
        state.navigate(&[1, 3, 5], egui::Key::PageUp);
        assert_eq!(state.selected, 1);
        state.locate_current();
        assert_eq!(state.selected, 100);
    }

    /// 고정된 작은 창에서 실제 egui 입력 이벤트를 전달한다.
    fn frame(ctx: &egui::Context, state: &mut State, events: Vec<egui::Event>) -> Action {
        let mut action = Action::None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                action = state.ui(ctx);
            },
        );
        action
    }

    /// 반복 없는 키 누름/해제를 구성해 실제 제품 입력 경로로 검사한다.
    fn key(key: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// 목록의 키만 읽기 선택을 옮기며 검색칸의 방향키·긴 붙여넣기·Escape를 보호한다.
    #[test]
    fn history_keyboard_navigation_and_search_input() {
        let (h, id, spec) = fixture();
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        state.shown = true;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut state, vec![]);
        }
        let focus = keys::target(&ctx, "edit-history-list-focus").unwrap();
        ctx.memory_mut(|m| m.request_focus(focus));
        frame(&ctx, &mut state, vec![key(egui::Key::Home, true)]);
        assert_eq!(state.selected, 0);
        frame(&ctx, &mut state, vec![key(egui::Key::Home, false)]);
        frame(&ctx, &mut state, vec![key(egui::Key::ArrowDown, true)]);
        assert_eq!(state.selected, 1);
        frame(&ctx, &mut state, vec![key(egui::Key::ArrowDown, false)]);
        let search = keys::target(&ctx, "edit-history-search").unwrap();
        ctx.memory_mut(|m| m.request_focus(search));
        frame(&ctx, &mut state, vec![egui::Event::Text("가".repeat(200))]);
        assert_eq!(state.query.chars().count(), 128);
        frame(&ctx, &mut state, vec![key(egui::Key::ArrowDown, true)]);
        assert_eq!(state.selected, 1);
        frame(&ctx, &mut state, vec![key(egui::Key::ArrowDown, false)]);
        assert!(matches!(
            frame(&ctx, &mut state, vec![key(egui::Key::Escape, true)]),
            Action::None
        ));
    }
}
