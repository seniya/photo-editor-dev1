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
    restore_review: Option<(u64, usize)>,
    id: Option<PhotoId>,
    timeline: Option<Timeline>,
    selected: usize,
    group: Option<Group>,
    focus: Option<egui::Id>,
    query: String,
    scope: Scope,
    scroll_selected: bool,
    report: Option<Report>,
    report_error: Option<&'static str>,
    compare_current: bool,
    rows: Vec<Row>,
    page: Page,
}

/// 현재 사진 한 세대의 읽기 전용 요약/검색 텍스트다.
struct Row {
    label: String,
    search: String,
}

/// 좁은 창에서 목록/값/보고서를 독립적으로 읽되 선택은 공유한다.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Browse,
    Detail,
    Report,
}

/// 자동 저장/전송 없이 명시 검토한 한 보고서만 보관한다.
struct Report {
    revision: u64,
    selected: Option<usize>,
    text: String,
    compare_current: bool,
}

const MAX_REPORT_BYTES: usize = 256 * 1024;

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
    /// 명시 화면 검증에서 선택/상세/보고서만 구성하고 제품 편집 명세는 건드리지 않는다.
    #[cfg(test)]
    pub(crate) fn capture_mode(&mut self, page: &str) {
        self.selected = 0;
        self.compare_current = true;
        self.page = match page {
            "detail" => Page::Detail,
            "report" => Page::Report,
            _ => Page::Browse,
        };
        if self.page == Page::Report {
            self.report = self.make_report(false).ok();
        }
    }

    /// 현재 사진/명세/세대가 달라지면 오래된 선택을 버린다. 유휴 조회는 명세를 복제하지 않는다.
    pub fn sync(&mut self, history: &History, id: Option<&PhotoId>, current: EditSpec) {
        if self.id.as_ref() != id {
            *self = Self::default();
            self.id = id.cloned();
        }
        let revision = id.and_then(|id| history.revision(id, current));
        if revision != self.timeline.as_ref().map(|t| t.revision) {
            self.timeline = id.and_then(|id| history.timeline(id, current));
            self.rows = self.timeline.as_ref().map(Self::index).unwrap_or_default();
            self.selected = self.timeline.as_ref().map_or(0, |t| t.cursor);
            self.group = None;
            self.query.clear();
            self.scope = Scope::All;
            self.scroll_selected = true;
            self.report = None;
            self.report_error = None;
            self.compare_current = false;
            self.restore_review = None;
        }
        if self.timeline.is_none() {
            self.shown = false;
        }
    }

    /// 검토한 위치/세대/현재 값이 그대로일 때만 명시 복원 값을 준다.
    pub fn restore_value(
        &self,
        history: &History,
        id: &PhotoId,
        current: EditSpec,
    ) -> Option<EditSpec> {
        let (revision, index) = self.restore_review?;
        let timeline = history.timeline(id, current)?;
        if self.id.as_ref() != Some(id) || timeline.revision != revision || index != self.selected {
            return None;
        }
        timeline.specs.get(index).copied().filter(|s| *s != current)
    }

    /// 현재 사진의 정확한 보존 명세가 있을 때만 창을 연다.
    pub fn available(&self) -> bool {
        self.timeline.is_some()
    }

    /// 기본은 인접 변경이며 순변경 모드에서는 선택 명세에서 실제 현재 명세로 비교한다.
    fn pair(&self) -> Option<(EditSpec, EditSpec)> {
        let t = self.timeline.as_ref()?;
        if self.compare_current {
            Some((*t.specs.get(self.selected)?, *t.specs.get(t.cursor)?))
        } else {
            Some((
                *t.specs.get(self.selected.checked_sub(1)?)?,
                *t.specs.get(self.selected)?,
            ))
        }
    }

    /// 비교 방향을 위치 번호와 함께 명시하여 redo 역방향도 같은 계약으로 읽는다.
    fn comparison_title(&self) -> String {
        if self.compare_current {
            format!(
                "선택 위치 {} → 현재 위치 {} · 순변경",
                self.selected,
                self.timeline.as_ref().map_or(0, |t| t.cursor)
            )
        } else {
            format!(
                "위치 {} → {} · 인접 변경",
                self.selected.saturating_sub(1),
                self.selected
            )
        }
    }

    /// 비교 모드는 읽기 선택/검색을 보존하고 모드가 달라진 선택 보고서만 폐기한다.
    fn comparison_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.compare_current, false, "인접 변경");
            ui.selectable_value(&mut self.compare_current, true, "선택 → 현재 비교");
        });
        self.invalidate_report();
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

    /// 요약과 정확한 변경 검색 자료는 사진별 변경 세대당 한 번만 생성한다.
    fn index(t: &Timeline) -> Vec<Row> {
        (0..t.specs.len())
            .map(|i| {
                let label = Self::label(t, i);
                let mut search = label.clone();
                if i > 0 {
                    search.push_str(&snapshot::difference_report("", t.specs[i - 1], t.specs[i]));
                }
                Row {
                    label,
                    search: search.to_lowercase(),
                }
            })
            .collect()
    }

    /// 이미 생성한 색인에 검색어와 범위만 대조하며 명세 포맷/곡선 비교를 반복하지 않는다.
    fn visible(&self) -> Vec<usize> {
        let Some(t) = &self.timeline else {
            return Vec::new();
        };
        let words: Vec<_> = self
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                (self.scope.includes(i, t.cursor) && words.iter().all(|w| row.search.contains(w)))
                    .then_some(i)
            })
            .collect()
    }

    /// 현재 조회 캐시의 논리 사용량만 측정한다. allocator 용량/전체 프로세스 RSS는 아니다.
    pub(crate) fn logical_bytes(&self) -> usize {
        self.timeline
            .as_ref()
            .map_or(0, |t| t.specs.len() * std::mem::size_of::<EditSpec>())
            + self
                .rows
                .iter()
                .map(|r| r.label.len() + r.search.len())
                .sum::<usize>()
            + self.query.len()
            + self.report.as_ref().map_or(0, |r| r.text.len())
    }

    /// 지원 기록에 사용자 검색어·경로·ID·명세 값 없이 제한된 조회 상태를 전달한다.
    pub(crate) fn diagnostics(&self) -> String {
        format!(
            "edit_history_view: open={} retained_positions={} cursor={} cached_rows={} report_bytes={} logical_bytes={}",
            self.shown,
            self.timeline.as_ref().map_or(0, |t| t.specs.len()),
            self.timeline.as_ref().map_or(0, |t| t.cursor),
            self.rows.len(),
            self.report.as_ref().map_or(0, |r| r.text.len()),
            self.logical_bytes()
        )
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
                crate::theme::field(egui::TextEdit::singleline(&mut self.query))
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

    /// 선택 인접 변경 또는 전체 보존 변경을 경로/ID/추정 시간 없이 제한 크기로 만든다.
    fn make_report(&self, all: bool) -> Result<Report, &'static str> {
        let t = self.timeline.as_ref().ok_or("현재 사진 이력이 없습니다.")?;
        let mut text = format!(
            "studio 세션 보정 이력 v1\n범위: {}\n현재 위치 {} · 보존 위치 {}개\n드래그 중간 값은 병합됩니다. 저장 시점/영속 undo 백업이 아닙니다.\n비활성 설정 포함 · 명세 차이는 픽셀 차이를 보장하지 않습니다.\n",
            if all {
                "전체 보존 이력 (검색·그룹 필터 무관)"
            } else if self.compare_current {
                "선택 위치 → 현재 보정의 순변경 (상세 그룹 필터 무관)"
            } else {
                "선택 위치의 인접 변경 (상세 그룹 필터 무관)"
            },
            t.cursor,
            t.specs.len()
        );
        if !all && self.compare_current {
            let (before, after) = self
                .pair()
                .ok_or("선택 위치가 더 이상 유효하지 않습니다.")?;
            text.push_str(&snapshot::difference_report(
                &self.comparison_title(),
                before,
                after,
            ));
            if text.len() > MAX_REPORT_BYTES {
                return Err("보고서가 256KiB를 초과합니다.");
            }
            return Ok(Report {
                revision: t.revision,
                selected: Some(self.selected),
                text,
                compare_current: true,
            });
        }
        let indices: Vec<_> = if all {
            (0..t.specs.len()).collect()
        } else {
            vec![self.selected]
        };
        for i in indices {
            let after = *t
                .specs
                .get(i)
                .ok_or("선택 위치가 더 이상 유효하지 않습니다.")?;
            text.push_str(&format!("\n{}\n", Self::label(t, i)));
            if i == 0 {
                text.push_str("첫 보존 위치 · 이전 값 없음. 앱 초기값이라는 뜻이 아닙니다.\n");
            } else {
                text.push_str(&snapshot::difference_report(
                    &format!("위치 {} → {i}", i - 1),
                    t.specs[i - 1],
                    after,
                ));
            }
            if text.len() > MAX_REPORT_BYTES {
                return Err("보고서가 256KiB를 초과합니다. 선택 변경 보고서로 범위를 줄이세요.");
            }
        }
        Ok(Report {
            revision: t.revision,
            selected: (!all).then_some(self.selected),
            compare_current: false,
            text,
        })
    }

    /// 선택/세대가 바뀐 미리보기는 복사 직전에 폐기한다. 검색은 보고서 범위를 바꾸지 않는다.
    fn invalidate_report(&mut self) {
        if self.report.as_ref().is_some_and(|r| {
            self.timeline
                .as_ref()
                .is_none_or(|t| t.revision != r.revision)
                || r.selected.is_some_and(|i| {
                    i != self.selected || r.compare_current != self.compare_current
                })
        }) {
            self.report = None;
            self.report_error = None;
        }
    }

    /// 생성 대상을 검토한 뒤에만 OS 클립보드로 복사하며 실패 때 기존 클립보드를 건드리지 않는다.
    fn report_ui(&mut self, ui: &mut egui::Ui) {
        self.invalidate_report();
        ui.horizontal_wrapped(|ui| {
            for (label, all) in [
                ("선택 변경 보고서 검토", false),
                ("전체 이력 보고서 검토", true),
            ] {
                if ui.button(label).clicked() {
                    match self.make_report(all) {
                        Ok(report) => {
                            self.report = Some(report);
                            self.report_error = None;
                        }
                        Err(error) => {
                            self.report = None;
                            self.report_error = Some(error);
                        }
                    }
                }
            }
        });
        if let Some(error) = self.report_error {
            ui.label(error);
        }
        let mut close = false;
        if let Some(report) = &self.report {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{} · {}바이트",
                    if report.selected.is_some() {
                        "선택 변경"
                    } else {
                        "전체 보존 이력"
                    },
                    report.text.len()
                ));
                if ui.button("검토한 보고서 복사").clicked() {
                    ui.ctx().copy_text(report.text.clone());
                    self.report_error = Some("검토한 보고서를 클립보드로 복사했습니다.");
                }
                if ui.button("보고서 접기").clicked() {
                    close = true;
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("history-report-preview")
                .max_height(100.)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(&report.text).selectable(true));
                });
        }
        if close {
            self.report = None;
            self.report_error = None;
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
        crate::theme::dialog("현재 사진 보정 이력", crate::theme::DIALOG_M)
            .id(egui::Id::new("edit-history-window"))
            .default_pos(egui::pos2(24., 60.)).constrain_to(ctx.content_rect().shrink(8.))
            .default_width(crate::theme::DIALOG_M).max_width((ctx.content_rect().width()-40.).max(240.))
            .resizable(false).collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let close = ui.button("이력 닫기");
                    keys::entry(&close, "edit-history");
                    if close.clicked() { action = Action::HistoryClose; }
                    if ui.button("검토 비우고 닫기").clicked() { action = Action::HistoryForget; }
                    ui.weak("읽기 전용 · 선택으로 사진이 바뀌지 않습니다");
                });
                owned_focus = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id))
                    .is_some_and(|r| r.layer_id == ui.layer_id());
                let Some(t) = &self.timeline else { return; };
                ui.label(format!("현재 위치 {} / {} · undo {} · redo {}", t.cursor, t.specs.len()-1,
                    if t.cursor > 0 { "가능" } else { "없음" },
                    if t.cursor+1 < t.specs.len() { "가능" } else { "없음" }));
                ui.weak("최근 100조작·100사진. 저장/이동/정상 종료 시 이력을 함께 보존합니다.\n조작을 멈추면 약 1초 뒤 자동 저장합니다. Ctrl+Z/Y는 현재 사진만 이동합니다.");
                if ui.add_enabled(self.selected != t.cursor, egui::Button::new("선택 시점 복원 검토")).clicked() {
                    self.restore_review = Some((t.revision, self.selected));
                    self.compare_current = true;
                    self.page = Page::Detail;
                }
                if self.restore_review == Some((t.revision, self.selected)) {
                    ui.weak("선택→현재 차이를 확인하세요. 적용은 새 한 작업이며 undo 가능합니다.");
                    if ui.button("검토한 시점 적용").clicked() { action = Action::HistoryRestore; }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.page,Page::Browse,"이력 목록");
                    ui.selectable_value(&mut self.page,Page::Detail,"선택 상세");
                    ui.selectable_value(&mut self.page,Page::Report,"보고서");
                });
                let budget = (ctx.content_rect().height()-270.).clamp(120., 330.);
                egui::ScrollArea::vertical().id_salt("edit-history-body").max_height(budget).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    match self.page {
                        Page::Browse => {
                            self.filters(ui);
                            let visible = self.visible();
                            self.list_navigation(ui, &visible);
                            egui::ScrollArea::vertical().id_salt("edit-history-list").max_height(145.).show(ui, |ui| {
                                for i in visible.iter().copied() {
                                    let row = ui.selectable_label(self.selected == i, &self.rows[i].label);
                                    if row.clicked() { self.selected = i; row.request_focus(); }
                                    if row.double_clicked() { self.page = Page::Detail; }
                                    if self.selected == i && self.scroll_selected { row.scroll_to_me(Some(egui::Align::Center)); }
                                }
                                if visible.is_empty() { ui.label("검색·범위에 맞는 이력이 없습니다."); }
                                if !visible.is_empty() { self.scroll_selected = false; }
                            });
                        }
                        Page::Detail => { self.comparison_ui(ui); self.detail(ui); }
                        Page::Report => { self.comparison_ui(ui); self.report_ui(ui); }
                    }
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
        ui.label(self.comparison_title());
        if before == after {
            ui.label("선택한 비교 범위의 명세 차이가 없습니다.");
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.group, None, "전체");
            for g in Group::ALL {
                ui.selectable_value(&mut self.group, Some(g), g.label());
            }
        });
        let rows = snapshot::differences(before, after);
        ui.label(format!("변경 {}항목 · 곡선은 1항목", rows.len()));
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
    /// 선택/전체 범위를 명시하고 검색·그룹과 독립된 정확한 값/곡선 및 경로 없는 내용을 검증한다.
    #[test]
    fn history_reports_scope_curve_and_selection_lifetime() {
        let (mut h, id, mut spec) = fixture();
        let samples = std::array::from_fn(|i| [((i as u32 * 65535) / 32) as u16; 3]);
        spec.set_camera_look(photo_core::camera_look::CameraLook::new(samples));
        spec.set_sharpen(photo_core::sharpen::Sharpen::new([0., 3., 0.2]).unwrap());
        h.observe(&id, spec, false);
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        state.query = "없는 결과".into();
        state.group = Some(Group::Basic);
        let selected = state.make_report(false).unwrap();
        assert!(selected.text.contains("선택 위치의 인접 변경"));
        assert!(
            selected
                .text
                .contains("점 32: 없음 → R 65535 / G 65535 / B 65535")
        );
        assert!(selected.text.contains("선명화"));
        assert!(!selected.text.contains(id.as_str()));
        let all = state.make_report(true).unwrap();
        assert!(all.text.contains("전체 보존 이력"));
        assert!(all.text.contains("노출 EV: 0 → 1"));
        assert!(all.text.contains("첫 보존 위치 · 이전 값 없음"));
        state.report = Some(selected);
        state.selected = 0;
        state.invalidate_report();
        assert!(state.report.is_none());
        assert!(
            state
                .make_report(false)
                .unwrap()
                .text
                .contains("이전 값 없음")
        );
        state.report = Some(all);
        state.query.clear();
        state.invalidate_report();
        assert!(state.report.is_some());
        let before = h.undo(&id).unwrap();
        state.sync(&h, Some(&id), before);
        assert!(state.report.is_none());
        assert_eq!(h.redo(&id), Some(spec));
    }

    /// 상한을 넘는 합성 입력에서는 잘린 보고서를 반환하지 않는다.
    #[test]
    fn history_report_overflow_is_explicit() {
        let (h, id, spec) = fixture();
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        let t = state.timeline.as_mut().unwrap();
        t.specs = (0..5000)
            .map(|i| {
                if i % 2 == 0 {
                    EditSpec::neutral()
                } else {
                    spec
                }
            })
            .collect();
        assert!(state.make_report(true).is_err());
        assert!(state.make_report(false).unwrap().text.len() < MAX_REPORT_BYTES);
    }

    /// 복사 버튼의 실제 포인터 release는 검토한 전체 텍스트만 OS 출력 명령에 담는다.
    #[test]
    fn history_report_clipboard_is_explicit_and_exact() {
        let (h, id, spec) = fixture();
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        state.report = Some(state.make_report(true).unwrap());
        let expected = state.report.as_ref().unwrap().text.clone();
        let ctx = egui::Context::default();
        crate::fonts::install_korean(&ctx);
        let mut point = None;
        for _ in 0..3 {
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| state.report_ui(ui));
            });
            assert!(
                !output
                    .platform_output
                    .commands
                    .iter()
                    .any(|c| matches!(c, egui::OutputCommand::CopyText(_)))
            );
            point = output.shapes.iter().find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == "검토한 보고서 복사" => {
                    Some(egui::Rect::from_min_size(t.pos, t.galley.size()).center())
                }
                _ => None,
            });
        }
        let point = point.unwrap();
        let mut copied = false;
        for pressed in [true, false] {
            let output = ctx.run(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| state.report_ui(ui));
                },
            );
            for command in output.platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = command {
                    assert_eq!(text, expected);
                    copied = true;
                }
            }
        }
        assert!(copied);
        assert_eq!(h.timeline(&id, spec).unwrap().specs.last(), Some(&spec));
    }
    /// 노출을 원래 값으로 돌린 이력에서는 중간 변경과 현재에 남은 순변경을 구분한다.
    #[test]
    fn history_net_comparison_cancels_intermediate_changes() {
        let (mut h, id, mut spec) = fixture();
        spec.set_exposure_ev(0.);
        h.observe(&id, spec, false);
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        state.selected = 0;
        assert!(state.pair().is_none());
        state.compare_current = true;
        let (before, after) = state.pair().unwrap();
        assert_eq!(after, spec);
        let rows = snapshot::differences(before, after);
        assert!(rows.iter().all(|r| r.group == Group::Color));
        let report = state.make_report(false).unwrap();
        assert!(report.text.contains("선택 위치 0 → 현재 위치 3"));
        assert!(report.text.contains("범위: 선택 위치 → 현재 보정의 순변경"));
        assert!(!report.text.contains("노출 EV:"));
        state.report = Some(report);
        state.compare_current = false;
        state.invalidate_report();
        assert!(state.report.is_none());
        state.selected = 3;
        state.compare_current = true;
        assert_eq!(state.pair(), Some((spec, spec)));
        assert!(state.make_report(false).unwrap().text.contains("0항목"));
        assert!(
            state
                .make_report(true)
                .unwrap()
                .text
                .contains("노출 EV: 1 → 0")
        );
    }

    /// redo에만 남은 곡선 상태에서 현재로 비교하면 활성/해제와 고정점 방향이 반대다.
    #[test]
    fn history_redo_comparison_has_exact_reverse_curve() {
        let (mut h, id, mut spec) = fixture();
        spec.set_camera_look(photo_core::camera_look::CameraLook::new(
            std::array::from_fn(|i| [(i as u32 * 65535 / 32) as u16; 3]),
        ));
        h.observe(&id, spec, false);
        let current = h.undo(&id).unwrap();
        let mut state = State::default();
        state.sync(&h, Some(&id), current);
        state.selected = 3;
        state.compare_current = true;
        assert_eq!(state.pair(), Some((spec, current)));
        let report = state.make_report(false).unwrap();
        assert!(report.text.contains("카메라 정밀 곡선: 활성 → 비활성"));
        assert!(
            report
                .text
                .contains("점 32: R 65535 / G 65535 / B 65535 → 없음")
        );
        assert!(
            state
                .make_report(true)
                .unwrap()
                .text
                .contains("카메라 정밀 곡선: 비활성 → 활성")
        );
        let original = h.timeline(&id, current).unwrap();
        state.query = "색상".into();
        state.group = Some(Group::Color);
        state.report = Some(state.make_report(true).unwrap());
        state.compare_current = false;
        state.invalidate_report();
        assert!(state.report.is_some());
        assert_eq!(state.query, "색상");
        assert_eq!(state.selected, 3);
        assert_eq!(h.timeline(&id, current).unwrap(), original);
    }

    /// 모드 선택 버튼은 포인터 release로만 전환하고 다른 읽기 상태를 보존한다.
    #[test]
    fn history_comparison_mode_pointer_is_read_only() {
        let (h, id, spec) = fixture();
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        state.selected = 1;
        state.query = "노출".into();
        let ctx = egui::Context::default();
        crate::fonts::install_korean(&ctx);
        let mut point = None;
        for _ in 0..2 {
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| state.comparison_ui(ui));
            });
            point = output.shapes.iter().find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == "선택 → 현재 비교" => {
                    Some(egui::Rect::from_min_size(t.pos, t.galley.size()).center())
                }
                _ => None,
            });
        }
        let point = point.unwrap();
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| state.comparison_ui(ui));
                },
            );
        }
        assert!(state.compare_current);
        assert_eq!(state.selected, 1);
        assert_eq!(state.query, "노출");
        assert_eq!(h.timeline(&id, spec).unwrap().cursor, 2);
    }
    /// 대용량 곡선 이력을 여러 번 검색해도 같은 세대의 명세/검색 문자열 할당은 재사용한다.
    #[test]
    fn history_cache_reuse_and_private_diagnostics() {
        let (mut h, id, mut spec) = fixture();
        let curve = photo_core::camera_look::CameraLook::new(std::array::from_fn(|i| {
            [(i as u32 * 65535 / 32) as u16; 3]
        }));
        for i in 0..120 {
            spec.set_camera_look(if i % 2 == 0 { curve } else { None });
            spec.set_exposure_ev(i as f32 / 40.);
            h.observe(&id, spec, false);
        }
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        state.query = "PRIVATE-USER-PATH".into();
        state.report = Some(state.make_report(true).unwrap());
        let row_ptr = state.rows.as_ptr();
        let spec_ptr = state.timeline.as_ref().unwrap().specs.as_ptr();
        let string_ptr = state.rows[50].search.as_ptr();
        let bytes = state.logical_bytes();
        let start = std::time::Instant::now();
        for _ in 0..2000 {
            state.sync(&h, Some(&id), spec);
            assert!(state.visible().is_empty());
        }
        assert_eq!(state.rows.as_ptr(), row_ptr);
        assert_eq!(state.rows[50].search.as_ptr(), string_ptr);
        assert_eq!(state.timeline.as_ref().unwrap().specs.as_ptr(), spec_ptr);
        assert_eq!(state.logical_bytes(), bytes);
        assert!(
            bytes < 1024 * 1024,
            "representative bounded fixture: {bytes}"
        );
        let diagnostics = state.diagnostics();
        assert!(!diagnostics.contains("PRIVATE-USER-PATH"));
        assert!(!diagnostics.contains(id.as_str()));
        println!(
            "history positions=101 searches=2000 elapsed_ms={:.3} logical_bytes={bytes}",
            start.elapsed().as_secs_f64() * 1000.
        );
        let previous = h.undo(&id).unwrap();
        state.sync(&h, Some(&id), previous);
        assert!(state.report.is_none());
        assert!(state.query.is_empty());
        assert!(state.rows.last().unwrap().label.contains("redo"));
    }

    /// 세 탭의 필수 행동과 보고서 복사는 작은 창 세 배율에서 클립 안에 남는다.
    #[test]
    fn history_tabs_minimum_window_controls() {
        for scale in [1., 1.5, 2.] {
            for page in ["browse", "detail", "report"] {
                let (h, id, spec) = fixture();
                let mut state = State::default();
                state.sync(&h, Some(&id), spec);
                state.shown = true;
                state.capture_mode(page);
                let ctx = egui::Context::default();
                crate::fonts::install_korean(&ctx);
                ctx.set_pixels_per_point(scale);
                for pass in 0..3 {
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(800., 600.),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            state.ui(ctx);
                        },
                    );
                    if pass == 2 {
                        let mut labels = vec![
                            "이력 닫기",
                            "검토 비우고 닫기",
                            "이력 목록",
                            "선택 상세",
                            "보고서",
                        ];
                        labels.push(match page {
                            "browse" => "목록 탐색",
                            "detail" => "선택 → 현재 비교",
                            _ => "검토한 보고서 복사",
                        });
                        for label in labels {
                            assert!(
                                output.shapes.iter().any(|s| match &s.shape {
                                    egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                                        let rect =
                                            egui::Rect::from_min_size(t.pos, t.galley.size());
                                        s.clip_rect.contains_rect(rect)
                                            && ctx.content_rect().contains_rect(rect)
                                    }
                                    _ => false,
                                }),
                                "{page} {scale} clipped {label}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Escape는 팝업/배경 입력을 재사용하지 않고 명시 닫기는 실제 진입 버튼으로 복귀한다.
    #[test]
    fn history_focus_return_and_background_escape() {
        let (h, id, spec) = fixture();
        let mut state = State::default();
        state.sync(&h, Some(&id), spec);
        let ctx = egui::Context::default();
        let mut opener = egui::Id::NULL;
        for _ in 0..2 {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    opener = ui.button("opener").id;
                });
                state.ui(ctx);
            });
        }
        ctx.memory_mut(|m| m.request_focus(opener));
        state.shown = true;
        for _ in 0..3 {
            frame(&ctx, &mut state, vec![]);
        }
        assert!(matches!(
            frame(&ctx, &mut state, vec![key(egui::Key::Escape, true)]),
            Action::HistoryClose
        ));
        state.shown = false;
        frame(&ctx, &mut state, vec![key(egui::Key::Escape, false)]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(opener));
        state.shown = true;
        for _ in 0..3 {
            frame(&ctx, &mut state, vec![]);
        }
        ctx.memory_mut(|m| m.request_focus(opener));
        assert!(matches!(
            frame(&ctx, &mut state, vec![key(egui::Key::Escape, true)]),
            Action::None
        ));
    }
    /// 선택은 읽기이며 명시 복원 검토의 세대가 바뀌면 적용 후보를 폐기한다.
    #[test]
    fn restore_review_rejects_changed_generation_and_keeps_selection_read_only() {
        let (mut history, id, current) = fixture();
        let mut state = State::default();
        state.sync(&history, Some(&id), current);
        state.selected = 0;
        assert!(state.restore_value(&history, &id, current).is_none());
        let revision = state.timeline.as_ref().unwrap().revision;
        state.restore_review = Some((revision, 0));
        assert_eq!(
            state.restore_value(&history, &id, current),
            Some(EditSpec::neutral())
        );
        let mut changed = current;
        changed.set_exposure_ev(2.);
        history.observe(&id, changed, false);
        assert!(state.restore_value(&history, &id, changed).is_none());
    }
    /// 명시 복원은 앱의 새 한 작업이며 별점을 유지하고 Ctrl+Z로 되돌릴 수 있다.
    #[test]
    fn explicit_restore_is_one_undo_and_preserves_selection() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("photo.raw");
        std::fs::write(&raw, b"raw").unwrap();
        let photo = photo_catalog::Catalog::open(&dir.path().join("db"))
            .unwrap()
            .register(&raw, &Default::default())
            .unwrap();
        let mut app = crate::App::new(None);
        app.current = Some(photo.clone());
        app.grid.shown = false;
        app.selection.rating = 4;
        app.history.observe(&photo.id, app.spec, false);
        app.spec.set_exposure_ev(1.);
        app.history.observe(&photo.id, app.spec, false);
        let current = app.spec;
        app.history_review
            .sync(&app.history, Some(&photo.id), current);
        app.history_review.shown = true;
        app.history_review.selected = 0;
        app.history_review.restore_review =
            Some((app.history_review.timeline.as_ref().unwrap().revision, 0));
        app.handle(Action::HistoryRestore);
        assert_eq!(app.spec, EditSpec::neutral());
        assert_eq!(app.selection.rating, 4);
        app.handle(Action::Undo);
        assert_eq!(app.spec, current);
        assert_eq!(app.selection.rating, 4);
    }
}
