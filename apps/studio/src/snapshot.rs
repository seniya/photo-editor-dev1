//! 일반 현상의 세션 기준 한 개. 픽셀/파일/영속 이력은 보관하지 않는다.
use crate::{Action, App};
use photo_catalog::PhotoId;
use photo_core::edit::EditSpec;

#[derive(Default)]
pub struct State {
    baseline: Option<(PhotoId, EditSpec)>,
    viewing_from: Option<EditSpec>,
}

impl State {
    /// 현재 열기 수명에 속한 안정 ID의 기준만 반환한다.
    pub fn baseline(&self, id: Option<&PhotoId>) -> Option<EditSpec> {
        self.baseline
            .as_ref()
            .filter(|(key, _)| Some(key) == id)
            .map(|(_, spec)| *spec)
    }

    /// 비교 뒤 수동 편집이 생기면 즉시 현재 보정으로 돌아간다.
    pub fn visible(&self, id: Option<&PhotoId>, current: EditSpec) -> EditSpec {
        if self.viewing_from == Some(current) {
            self.baseline(id).unwrap_or(current)
        } else {
            current
        }
    }

    /// 선택한 보기와 실제 공개 명세를 구분해 준비 중 이전 사진을 기준으로 오인하지 않게 한다.
    pub fn bar(
        &self,
        ctx: &egui::Context,
        id: Option<&PhotoId>,
        current: EditSpec,
        rendered: Option<EditSpec>,
        blocked: bool,
    ) -> Action {
        let mut action = Action::None;
        let baseline = self.baseline(id);
        let showing = baseline.is_some() && self.viewing_from == Some(current);
        let ready = rendered == Some(self.visible(id, current));
        egui::TopBottomPanel::top("snapshot-bar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(match (showing, ready) {
                    (true, true) => "A · 기준 보정",
                    (true, false) => "A · 기준 준비 중…",
                    (false, true) => "B · 현재 보정",
                    (false, false) => "B · 현재 준비 중…",
                });
                ui.add_enabled_ui(!blocked, |ui| {
                    crate::workspace_keyboard::region(ui, "snapshot-tools", ui.max_rect());
                    let capture = ui.button(if baseline.is_some() {
                        "현재를 기준으로 교체"
                    } else {
                        "현재를 기준으로 캡처"
                    });
                    crate::workspace_keyboard::apply(&capture, "snapshot-tools");
                    if capture.clicked() {
                        action = Action::SnapshotCapture;
                    }
                    if ui
                        .add_enabled(
                            baseline.is_some(),
                            egui::Button::new(if showing {
                                "현재 보기 (B)"
                            } else {
                                "기준 보기 (B)"
                            }),
                        )
                        .clicked()
                    {
                        action = Action::SnapshotToggle;
                    }
                    if ui
                        .add_enabled(baseline.is_some(), egui::Button::new("기준을 현재로 복원"))
                        .clicked()
                    {
                        action = Action::SnapshotRestore;
                    }
                    if ui
                        .add_enabled(baseline.is_some(), egui::Button::new("기준 비우기"))
                        .clicked()
                    {
                        action = Action::SnapshotClear;
                    }
                });
                ui.weak("저장·출력: 현재 보정 · 편집하면 현재 보기");
            });
        });
        action
    }
}

impl App {
    /// 보기 전환 때 이전 GPU/히스토그램 응답을 무효화하고 최신 명세만 다시 제출한다.
    fn refresh_snapshot_view(&mut self) {
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.preview_pending = false;
        self.preview_requested_view = None;
        self.preview_present = None;
        self.histogram_generation = self.histogram_generation.wrapping_add(1);
        self.histogram_pending = false;
        self.histogram_requested = None;
        self.dirty = true;
    }

    /// 캡처는 확정된 현재 편집만 읽고 복원만 단일 undo 편집으로 기록한다.
    pub(crate) fn snapshot_action(&mut self, action: Action) {
        if self.busy || self.presets.precision.is_some() || self.presets.draft.is_some() {
            return;
        }
        let Some(photo) = &self.current else {
            return;
        };
        let id = photo.id.clone();
        match action {
            Action::SnapshotCapture => {
                self.snapshot.baseline = Some((id, self.spec));
                self.snapshot.viewing_from = None;
            }
            Action::SnapshotToggle => {
                if self.snapshot.baseline(Some(&id)).is_none() {
                    return;
                }
                self.snapshot.viewing_from = if self.snapshot.viewing_from == Some(self.spec) {
                    None
                } else {
                    Some(self.spec)
                };
            }
            Action::SnapshotRestore => {
                let Some(spec) = self.snapshot.baseline(Some(&id)) else {
                    return;
                };
                self.history.observe(&id, self.spec, false);
                self.spec = spec;
                self.history.observe(&id, self.spec, false);
                self.snapshot.viewing_from = None;
            }
            Action::SnapshotClear => self.snapshot = Default::default(),
            _ => return,
        }
        self.refresh_snapshot_view();
    }

    /// 수동 편집이 시작되면 이전 비교 상태를 끝내어 값을 되돌려도 A가 재활성화되지 않게 한다.
    pub(crate) fn snapshot_edit_changed(&mut self) {
        if self
            .snapshot
            .viewing_from
            .is_some_and(|spec| spec != self.spec)
        {
            self.suspend_snapshot();
        }
    }

    /// 오류에서는 기준 표시를 중단하되 재시도 가능한 기준 명세는 유지한다.
    pub(crate) fn suspend_snapshot(&mut self) {
        if self.snapshot.viewing_from.take().is_some() {
            self.refresh_snapshot_view();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 명세 하나와 고정 길이 ID만 보관하며 RAW/GPU 버퍼를 추가하지 않는다.
    #[test]
    fn bounded_snapshot_and_replacement() {
        assert!(std::mem::size_of::<State>() + 32 <= 4096);
        let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
        let mut app = App::new(None);
        let mut state = State::default();
        let current = EditSpec::neutral();
        state.baseline = Some((id.clone(), current));
        state.viewing_from = Some(current);
        assert_eq!(state.visible(Some(&id), current), current);
        app.snapshot = state;
        app.suspend_snapshot();
        assert!(app.snapshot.viewing_from.is_none());
    }

    /// 작은 창/세 배율에서 실제 버튼을 클릭하고 준비 상태·잠금·접근 가능한 위치를 검사한다.
    #[test]
    fn snapshot_bar_pointer_and_pending_labels() {
        for scale in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx);
            ctx.set_pixels_per_point(scale);
            let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
            let base = EditSpec::neutral();
            let mut current = base;
            current.set_exposure_ev(1.);
            let state = State {
                baseline: Some((id.clone(), base)),
                viewing_from: Some(current),
            };
            let mut point = None;
            for _ in 0..3 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(480., 600.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        crate::theme::install(ctx);
                        state.bar(ctx, Some(&id), current, Some(current), false);
                        egui::CentralPanel::default().show(ctx, |_| {});
                    },
                );
                assert!(
                    output
                        .shapes
                        .iter()
                        .any(|s| center(&s.shape, "A · 기준 준비 중…").is_some())
                );
                point = output
                    .shapes
                    .iter()
                    .find_map(|s| center(&s.shape, "기준을 현재로 복원"));
            }
            let point = point.unwrap();
            assert!(point.x < 480. && point.y < 200.);
            let mut action = Action::None;
            for pressed in [true, false] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(480., 600.),
                        )),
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
                        action = state.bar(ctx, Some(&id), current, Some(base), false);
                    },
                );
            }
            assert!(matches!(action, Action::SnapshotRestore));
        }
    }

    /// 실제 출력 도형에서 버튼/상태 텍스트의 중심을 찾는다.
    fn center(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() / 2.)
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter().find_map(|s| center(s, label)),
            _ => None,
        }
    }
}
