//! 일반 현상의 세션 기준 한 개. 픽셀/파일/영속 이력은 보관하지 않는다.
use crate::{Action, App};
use photo_catalog::PhotoId;
use photo_core::{edit::EditSpec, preset::Field};

#[derive(Default)]
pub struct State {
    baseline: Option<(PhotoId, EditSpec)>,
    viewing_from: Option<EditSpec>,
    review_open: bool,
    tools_open: bool,
    restore_collapsed: bool,
    restore_focus: Option<egui::Id>,
    candidate_view: bool,
    query: String,
    name: String,
    group: Option<Group>,
    restore: Option<Box<RestoreReview>>,
}

/// 검토를 연 시점의 두 명세와 선택을 보관한다. 후속 편집은 재검토해야 한다.
struct RestoreReview {
    id: PhotoId,
    base: EditSpec,
    current: EditSpec,
    selected: [bool; 4],
    stale: bool,
    target: RestoreTarget,
}

/// 캡처 기준과 앱의 추가 보정 초기값을 구분한다. RAW 메타데이터는 바꾸지 않는다.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RestoreTarget {
    Baseline,
    Initial,
}

impl RestoreReview {
    /// 초기값 후보는 기준 캡처 없이도 유효하며 기준 후보는 원래 기준과 일치해야 한다.
    fn matches_target(&self, baseline: Option<EditSpec>) -> bool {
        match self.target {
            RestoreTarget::Baseline => baseline == Some(self.base),
            RestoreTarget::Initial => self.base == EditSpec::neutral(),
        }
    }

    /// 무효/동일 값 그룹은 제외하고 실제 명세 차이가 있는 그룹만 선택한다.
    fn select_changed(&mut self) {
        self.selected = [false; 4];
        for row in differences(self.current, self.base) {
            self.selected[row.group as usize] = true;
        }
    }

    /// 네 그룹의 선택을 반전하며 필터·확정 편집을 건드리지 않는다.
    fn invert_selection(&mut self) {
        self.selected = self.selected.map(|value| !value);
    }

    /// 결합 제약을 보존하는 그룹 하나만 선택한다.
    fn select_only(&mut self, group: Group) {
        self.selected = [false; 4];
        self.selected[group as usize] = true;
    }

    /// 결합 제약이 있는 레벨·구도를 그룹 전체로 병합하고 완성 명세를 원자 검증한다.
    fn candidate(&self) -> Result<EditSpec, &'static str> {
        let values: Vec<_> = Field::all()
            .map(|field| {
                field
                    .value(if self.selected[Group::field(field) as usize] {
                        &self.base
                    } else {
                        &self.current
                    })
                    .expect("공개 필드")
            })
            .collect();
        let mut result = photo_core::preset::from_values(&self.current, &values)?;
        if self.selected[Group::Color as usize] {
            result.set_camera_look(self.base.camera_look());
            result.set_color_edit(self.base.color_edit());
            result.set_masks(self.base.masks());
        }
        Ok(result)
    }
}

impl State {
    /// 통합 검사에서 UI 체크와 같은 선택 상태를 지정한다.
    #[cfg(test)]
    pub(crate) fn select_restore_groups(&mut self, selected: [bool; 4]) {
        self.restore.as_mut().expect("열린 복원 검토").selected = selected;
    }

    /// 통합·화면 검사에서 포인터 접기와 같은 표시 상태만 바꾼다.
    #[cfg(test)]
    pub(crate) fn set_restore_collapsed(&mut self, collapsed: bool) {
        self.restore_collapsed = collapsed;
    }

    /// 현재 열기 수명에 속한 안정 ID의 기준만 반환한다.
    pub fn baseline(&self, id: Option<&PhotoId>) -> Option<EditSpec> {
        self.baseline
            .as_ref()
            .filter(|(key, _)| Some(key) == id)
            .map(|(_, spec)| *spec)
    }

    /// 비교 뒤 수동 편집이 생기면 즉시 현재 보정으로 돌아간다.
    pub fn visible(&self, id: Option<&PhotoId>, current: EditSpec) -> EditSpec {
        if let Some(candidate) = self.preview_candidate(id, current) {
            return candidate;
        }
        // 저장한 기준이 없으면 보정 전(초기값)과 비교한다(Lightroom \\: 준비 없이 전후 비교).
        if self.viewing_from != Some(current) {
            return current;
        }
        match (&self.baseline, self.baseline(id)) {
            (_, Some(base)) => base,
            // 다른 사진의 기준만 있으면 그 사진의 비교 상태를 이 사진에 쓰지 않는다.
            (Some(_), None) => current,
            (None, None) => EditSpec::neutral(),
        }
    }

    /// 유효한 검토만 표시하며 오래된 후보는 저장값으로 즉시 복귀한다.
    fn preview_candidate(&self, id: Option<&PhotoId>, current: EditSpec) -> Option<EditSpec> {
        let review = self.restore.as_ref()?;
        (self.candidate_view
            && !review.stale
            && Some(&review.id) == id
            && review.current == current
            && review.matches_target(self.baseline(id)))
        .then(|| review.candidate().ok())
        .flatten()
    }

    /// 선택한 보기와 실제 공개 명세를 구분해 준비 중 이전 사진을 기준으로 오인하지 않게 한다.
    pub fn bar(
        &mut self,
        ctx: &egui::Context,
        id: Option<&PhotoId>,
        current: EditSpec,
        rendered: Option<EditSpec>,
        blocked: bool,
    ) -> Action {
        if !blocked
            && ctx
                .data_mut(|d| d.remove_temp::<bool>(egui::Id::new("snapshot-tools-open-request")))
                .unwrap_or(false)
        {
            // 도구 막대 `보정 전후`는 열기/닫기를 번갈아 한다.
            self.tools_open = !self.tools_open;
        }
        let before = self.visible(id, current);
        let mut action = Action::None;
        let baseline = self.baseline(id);
        let showing = self.viewing_from == Some(current);
        let ready = rendered == Some(self.visible(id, current));
        // 평소 현상 화면에는 막대를 그리지 않는다. 도구 막대의 `보정 전후`로 열었거나,
        // 기준/후보를 보이는 중이거나, 복원·차이 검토 중일 때만 상태와 단추를 보인다.
        let shown = self.tools_open
            || showing
            || self.candidate_view
            || self.preview_candidate(id, current).is_some()
            || self.restore.is_some();
        if shown {
            egui::TopBottomPanel::top("snapshot-bar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(if self.preview_candidate(id, current).is_some() {
                    if ready {
                        "C · 복원 후보 (미적용)"
                    } else {
                        "C · 후보 준비 중…"
                    }
                } else {
                    match (showing, ready) {
                        (true, true) if baseline.is_some() => "저장한 기준 표시",
                        (true, false) if baseline.is_some() => "저장한 기준 준비 중…",
                        (true, true) => "보정 전 표시 · \\",
                        (true, false) => "보정 전 준비 중…",
                        (false, true) => "현재 보정 표시",
                        (false, false) => "현재 보정 준비 중…",
                    }
                });
                // 한 줄의 직접 자식으로 배치해 좁은 창에서도 중첩 줄바꿈의 빈 높이가 생기지 않게 한다.
                if blocked { ui.disable(); }
                    crate::workspace_keyboard::region(ui, "snapshot-tools", ui.max_rect());
                    let tools = ui
                        .selectable_label(self.tools_open, "비교 설정")
                        .on_hover_text("비교 도구 펼치기/접기 · 접으면 막대를 숨깁니다(도구 막대 ‘보정 전후’로 다시 엽니다)");
                    crate::workspace_keyboard::apply(&tools, "snapshot-tools");
                    if tools.clicked() {
                        self.tools_open = !self.tools_open;
                    }
                    if baseline.is_none() && ui.button("비교 기준 저장").on_hover_text("현재 보정 상태를 비교용으로 기억합니다. 이후 편집과 나란히 전후 전환할 수 있습니다.").clicked() {
                        action = Action::SnapshotCapture;
                    }
                    for (label, selected, enabled) in [
                        ("저장한 기준", showing, baseline.is_some()),
                        ("현재 보정", !showing, true),
                    ] {
                        if ui.add_enabled(enabled, egui::Button::new(label).selected(selected))
                            .on_hover_text("같은 사진의 저장한 기준과 현재 편집을 전환합니다. 단축키 B")
                            .clicked() && !selected {
                            action = Action::SnapshotToggle;
                        }
                    }
                    let history = ui.button("보정 이력…");
                    crate::workspace_keyboard::register(&history, "edit-history-opener");
                    if history.clicked() {
                        history.request_focus();
                        action = Action::HistoryOpen;
                    }
                    if ui.button("초기값으로…").clicked() {
                        action = Action::SnapshotInitialReview;
                    }
                if baseline.is_some()
                    && ui
                        .add_enabled(
                            !blocked,
                            egui::Button::new("보정 차이 검토").selected(self.review_open),
                        )
                        .clicked()
                    {
                        action = Action::SnapshotReview;
                }
            });
            if self.tools_open {
            ui.add(egui::Label::new(egui::RichText::new(if baseline.is_some() {
                "B: 기준/현재 전환 · 저장·출력은 현재 보정"
            } else {
                "비교 기준 저장 → 보정 → 기준/현재 전환"
            }).small()).truncate()).on_hover_text("기준은 이 사진을 연 동안만 유지됩니다. 저장한 기준은 사용자가 기억한 보정이며 초기 현상이 아닙니다. 저장과 출력에는 현재 편집이 사용됩니다.");
            }
            if self.tools_open {
                egui::ScrollArea::vertical()
                    .id_salt("snapshot-tools-body")
                    // 위쪽 패널은 지금 높이만큼만 자리를 주므로, 최소 높이를 주지 않으면 스크롤 영역이
                    // 첫 높이(약 100px)에 갇혀 펼친 이름 칸이 잘린다. 컨트롤 네 줄을 보장한다.
                    .min_scrolled_height(4.0 * (crate::theme::CONTROL_HEIGHT + crate::theme::SPACE_S + 2.0))
                    .max_height(5.0 * (crate::theme::CONTROL_HEIGHT + crate::theme::SPACE_S + 2.0))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!blocked, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if baseline.is_some() && ui.button("현재를 기준으로 교체").on_hover_text("현재 상태를 새로운 비교 출발점으로 기억합니다.").clicked() {
                                    action = Action::SnapshotCapture;
                                }

                                for (label, next) in [
                                    ("그룹 선택 복원…", Action::SnapshotRestoreReview),
                                    ("기준을 현재로 복원", Action::SnapshotRestore),
                                    ("기준 비우기", Action::SnapshotClear),
                                ] {
                                    if ui
                                        .add_enabled(baseline.is_some(), egui::Button::new(label))
                                        .on_hover_text("복원은 실제 보정값을 바꿉니다. 전후 보기만 하려면 위의 기준/현재를 선택하세요.")
                                        .clicked()
                                    {
                                        action = next;
                                    }
                                }
                            });
                        });
                        if let Some(base) = baseline {
                            ui.label(if base == current {
                                "기준과 현재 명세가 같습니다"
                            } else {
                                "기준과 현재 명세에 변경이 있습니다"
                            });
                            ui.add_enabled_ui(!blocked, |ui| {
                                ui.collapsing("기준 이름 · 이 세션만", |ui| {
                                    ui.add(
                                        crate::theme::field(egui::TextEdit::singleline(&mut self.name))
                                            .char_limit(64)
                                            .hint_text("비교 의도 (최대 64자)")
                                            .desired_width(220.),
                                    );
                                    if ui.button("이름 지우기").clicked() {
                                        self.name.clear();
                                    }
                                });
                                if !self.name.is_empty() {
                                    ui.label(format!("기준: {}", self.name));
                                }
                            });
                        }
                    });
            }
            crate::workspace_keyboard::surface(ctx, "snapshot-restore", self.restore.is_some());
            if self.restore.is_none() {
                self.restore_focus = None;
            }
            if self.restore.is_some() {
                let next = self.restore_ui(ui, id, current, blocked);
                if !matches!(next, Action::None) {
                    action = next;
                }
            }
        });
        }
        // 차이 보고서는 독립된 창에서 확인해 사진 캔버스 높이를 줄이지 않는다.
        if self.restore.is_none()
            && self.review_open
            && let Some(base) = baseline
        {
            let mut open = self.review_open;
            crate::theme::dialog("보정 차이 · 읽기 전용", crate::theme::DIALOG_M)
                .id(egui::Id::new("snapshot-difference-window"))
                .open(&mut open)
                .default_pos(egui::pos2(
                    (ctx.content_rect().right() - 340.).max(16.),
                    190.,
                ))
                .default_width(crate::theme::DIALOG_S)
                .default_height(240.)
                .min_height(120.)
                .max_width((ctx.content_rect().width() - 48.).max(240.))
                .max_height((ctx.content_rect().height() - 240.).max(150.))
                .vscroll(true)
                .show(ctx, |ui| {
                    ui.add_enabled_ui(!blocked, |ui| self.review(ui, base, current));
                });
            self.review_open = open;
        }
        if matches!(action, Action::None) && before != self.visible(id, current) {
            action = Action::SnapshotRefresh;
        }
        action
    }
    /// 필터와 독립된 체크·현재→복원 후보 요약을 표시하며 적용 전까지 편집하지 않는다.
    fn restore_ui(
        &mut self,
        ui: &mut egui::Ui,
        id: Option<&PhotoId>,
        current: EditSpec,
        blocked: bool,
    ) -> Action {
        let base = self.baseline(id);
        // 팝업이 이 프레임에 Escape로 닫혀도 같은 키를 검토 취소에 재사용하지 않는다.
        let popup_open = egui::Popup::is_any_open(ui.ctx());
        let text_input = crate::workspace_keyboard::text_input_active(ui.ctx());
        let review_top = ui.cursor().top();
        let review = self.restore.as_mut().expect("열린 검토");
        review.stale |=
            Some(&review.id) != id || review.current != current || !review.matches_target(base);
        let mut action = Action::None;
        ui.separator();
        let initial = review.target == RestoreTarget::Initial;
        let candidate = review.candidate();
        let mut count = candidate
            .as_ref()
            .map_or(0, |spec| differences(review.current, *spec).len());
        ui.horizontal_wrapped(|ui| {
            let fold = ui.add_enabled(
                !blocked,
                egui::Button::new(if self.restore_collapsed {
                    "검토 펼치기"
                } else {
                    "검토 접기"
                }),
            );
            if fold.clicked() {
                self.restore_collapsed = !self.restore_collapsed;
                if self.restore_collapsed {
                    fold.request_focus();
                } else {
                    crate::workspace_keyboard::request(ui.ctx(), "snapshot-restore-first");
                }
            }
            ui.label(format!(
                "{} · 선택 {}/4그룹 · {}",
                if initial {
                    "앱 초기값"
                } else {
                    "캡처 기준"
                },
                review.selected.iter().filter(|v| **v).count(),
                if review.stale {
                    "다시 검토 필요"
                } else {
                    "미적용"
                }
            ));
        });
        if !self.restore_collapsed {
            egui::ScrollArea::vertical().id_salt("snapshot-restore-body").min_scrolled_height(135.).max_height(135.).show(ui, |ui| {
                ui.label(if initial {
                    "앱 초기값으로 되돌릴 그룹 선택 · 현재 → 초기값 후보"
                } else {
                    "복원할 그룹 선택 · 읽기 필터와 별개 · 현재 → 복원 후보"
                });
                ui.add_enabled_ui(!blocked, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (index, group) in Group::ALL.into_iter().enumerate() {
                            let check = ui.checkbox(&mut review.selected[index], group.label());
                            if index == 0 {
                                crate::workspace_keyboard::entry(&check, "snapshot-restore");
                                crate::workspace_keyboard::apply(&check, "snapshot-restore-first");
                            }
                        }
                        if ui.button("전체 선택").clicked() {
                            review.selected = [true; 4];
                        }
                        if ui.button("선택 해제").clicked() {
                            review.selected = [false; 4];
                        }
                        ui.menu_button("선택 도구", |ui| {
                            if ui.button("변경 그룹 선택").clicked() {
                                review.select_changed();
                                ui.close();
                            }
                            if ui.button("선택 반전").clicked() {
                                review.invert_selection();
                                ui.close();
                            }
                            for group in Group::ALL {
                                if ui.button(format!("{}만", group.label())).clicked() {
                                    review.select_only(group);
                                    ui.close();
                                }
                            }
                        });
                    });
                    let candidate = review.candidate();
                    count = candidate.as_ref().map_or(0, |spec| differences(review.current, *spec).len());
                    if review.stale {
                        ui.label("편집 또는 기준이 바뀌었습니다. 다시 검토하세요.");
                        if ui.button("다시 검토").clicked() {
                            action = if initial {
                                Action::SnapshotInitialReview
                            } else {
                                Action::SnapshotRestoreReview
                            };
                        }
                    } else if !review.selected.iter().any(|v| *v) {
                        ui.label("복원할 그룹을 선택하세요.");
                    } else if count == 0 {
                        ui.label("선택한 그룹에 되돌릴 변경이 없습니다.");
                    }
                    if let Ok(spec) = candidate {
                        if ui
                            .add_enabled(!review.stale, egui::Button::new("후보 변경 보고서 복사"))
                            .clicked()
                        {
                            ui.ctx().copy_text(difference_report(
                                if initial {
                                    "현재 → 앱 초기값 후보 (미적용)"
                                } else {
                                    "현재 → 복원 후보 (미적용)"
                                },
                                review.current,
                                spec,
                            ));
                        }
                        egui::ScrollArea::vertical()
                            .id_salt("snapshot-restore-values")
                            .max_height(100.)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                                for row in differences(review.current, spec) {
                                    ui.label(format!("{}: {} → {}", row.label, row.before, row.after));
                                }
                                if review.current.camera_look() != spec.camera_look() {
                                    for index in 0..photo_core::camera_look::LOOK_POINTS {
                                        let before =
                                            review.current.camera_look().map(|c| c.samples()[index]);
                                        let after = spec.camera_look().map(|c| c.samples()[index]);
                                        if before != after {
                                            ui.label(format!(
                                                "점 {index}: {} → {}",
                                                sample_text(before),
                                                sample_text(after)
                                            ));
                                        }
                                    }
                                }
                            });
                    } else if let Err(error) = candidate {
                        ui.label(error);
                    }
                });
                if initial {
                    ui.collapsing("초기값의 의미", |ui| {
                        ui.label("앱의 추가 보정만 초기화합니다. RAW 촬영 화이트밸런스는 유지하며 카메라 JPEG를 재현하지 않습니다.");
                        ui.label("색상 선택 시 추가 WB·색상 보정·카메라 곡선을 초기화합니다. 캡처한 기준과 별점·플래그는 유지합니다.");
                    });
                }
            });
        }
        ui.add_enabled_ui(!blocked, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !review.stale && (count > 0 || self.candidate_view),
                        egui::Button::new(if self.candidate_view {
                            "현재 보기"
                        } else {
                            "후보 미리보기"
                        }),
                    )
                    .clicked()
                {
                    action = Action::SnapshotPreview;
                }
                if ui
                    .add_enabled(
                        !review.stale && count > 0,
                        egui::Button::new(if initial {
                            format!("선택 그룹 초기값 적용 ({count}항목)")
                        } else {
                            format!("선택 그룹 복원 적용 ({count}항목)")
                        }),
                    )
                    .clicked()
                {
                    action = Action::SnapshotRestoreApply;
                }
                if ui.button("복원 검토 취소").clicked() {
                    action = Action::SnapshotRestoreCancel;
                }
            });
        });
        let review_rect = egui::Rect::from_min_max(
            egui::pos2(ui.min_rect().left(), review_top),
            ui.min_rect().right_bottom(),
        );
        let focused = ui.ctx().memory(|m| m.focused());
        let focused_inside = focused
            .and_then(|id| ui.ctx().read_response(id))
            .is_some_and(|response| {
                response.layer_id == ui.layer_id() && review_rect.contains(response.rect.center())
            });
        // egui는 Escape 프레임 시작에 포커스를 해제한다. 직전 프레임에 실제 소유한
        // 컨트롤만 보완하며 배경 클릭/새 포커스가 있으면 그 입력을 우선한다.
        let escaped_focus = focused.is_none()
            && !ui.ctx().input(|i| i.pointer.any_pressed())
            && self
                .restore_focus
                .is_some_and(|id| ui.ctx().memory(|m| m.had_focus_last_frame(id)));
        self.restore_focus = focused.filter(|_| focused_inside);
        if !blocked
            && !popup_open
            && !text_input
            && (focused_inside || escaped_focus)
            && crate::workspace_keyboard::pressed(
                ui.ctx(),
                egui::Key::Escape,
                egui::Modifiers::NONE,
            )
        {
            action = Action::SnapshotRestoreCancel;
        }
        if matches!(
            action,
            Action::SnapshotRestoreCancel | Action::SnapshotRestoreApply
        ) {
            crate::workspace_keyboard::request(ui.ctx(), "snapshot-tools");
        }
        action
    }

    /// 읽기 전용 차이는 매 프레임 최신 두 명세에서 계산하며 필터는 편집 범위를 바꾸지 않는다.
    fn review(&mut self, ui: &mut egui::Ui, base: EditSpec, current: EditSpec) {
        let rows = differences(base, current);
        ui.separator();
        ui.label("기준 → 현재 · 읽기 전용 · 곡선은 1항목으로 집계");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                crate::theme::field(egui::TextEdit::singleline(&mut self.query))
                    .char_limit(128)
                    .hint_text("변경 이름·값 검색")
                    .desired_width(170.),
            );
            if ui.button("검색 지우기").clicked() {
                self.query.clear();
            }
            if ui.button("전체 변경 보고서 복사").clicked() {
                ui.ctx()
                    .copy_text(difference_report("기준 → 현재 (전체 변경)", base, current));
            }
        });
        ui.horizontal_wrapped(|ui| {
            let all = ui.selectable_value(&mut self.group, None, format!("전체 {}", rows.len()));
            if all.clicked() {
                all.request_focus();
            }
            for group in Group::ALL {
                let count = rows.iter().filter(|r| r.group == group).count();
                let filter = ui.selectable_value(
                    &mut self.group,
                    Some(group),
                    format!("{} {count}", group.label()),
                );
                if filter.clicked() {
                    filter.request_focus();
                }
            }
        });
        egui::ScrollArea::vertical().id_salt("snapshot-differences").max_height(150.).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            let mut count = 0;
            for row in rows.iter().filter(|r| self.group.is_none_or(|g| r.group == g) && r.matches(&self.query)) {
                count += 1;
                ui.label(format!("{}: {} → {}", row.label, row.before, row.after));
            }
            if count == 0 {
                ui.label(if base == current { "변경된 보정이 없습니다." } else if !self.query.trim().is_empty() { "검색과 그룹에 맞는 변경이 없습니다." } else { "이 그룹에는 변경된 보정이 없습니다." });
            }
            if self.group.is_none_or(|g| g == Group::Color) && rows.iter().any(|r| r.label == "카메라 정밀 곡선" && r.matches(&self.query)) {
                ui.weak("곡선 RGB 고정점 0…65535 · 점 번호 0…32 · 없음은 비활성");
                for index in 0..photo_core::camera_look::LOOK_POINTS {
                    let before = base.camera_look().map(|c| c.samples()[index]);
                    let after = current.camera_look().map(|c| c.samples()[index]);
                    if before != after {
                        ui.label(format!("점 {index}: {} → {}", sample_text(before), sample_text(after)));
                    }
                }
            }
            ui.weak(format!("실제 효과 활성(기준 → 현재): 렌즈 {} → {} · 노이즈 감소 {} → {} · 선명화 {} → {}",
                active(!base.lens().is_identity()), active(!current.lens().is_identity()),
                active(!base.denoise().is_identity()), active(!current.denoise().is_identity()),
                active(!base.sharpen().is_identity()), active(!current.sharpen().is_identity())));
            ui.weak("비활성 효과의 설정값도 포함합니다. 명세 차이는 사진 픽셀 차이와 다를 수 있습니다.");
        });
    }
}

/// 공개 필드를 사용자 작업 그룹에 전부 배정한다. 곡선은 색상에 포함한다.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Basic,
    Color,
    Detail,
    Composition,
}
impl Group {
    pub(crate) const ALL: [Self; 4] = [Self::Basic, Self::Color, Self::Detail, Self::Composition];
    /// 필드 열거형으로 분류하여 정밀 입력의 순서 변경에 의존하지 않는다.
    fn field(field: Field) -> Self {
        match field {
            Field::Warmth | Field::Tint | Field::Hsl(..) => Self::Color,
            // 생동감·채도(5, 6)는 색상, 나머지 Basic 확장은 기본 톤이다.
            Field::Basic(5..=7) => Self::Color,
            Field::Basic(_) => Self::Basic,
            Field::Denoise(_) | Field::Sharpen(_) => Self::Detail,
            Field::Left
            | Field::Top
            | Field::Right
            | Field::Bottom
            | Field::Angle
            | Field::Lens(_) => Self::Composition,
            Field::Exposure
            | Field::Contrast
            | Field::Shadows
            | Field::Highlights
            | Field::Headroom
            | Field::Black
            | Field::White => Self::Basic,
        }
    }
    /// 필터와 변경 건수의 동일한 그룹 이름을 제공한다.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Basic => "기본",
            Self::Color => "색상",
            Self::Detail => "디테일",
            Self::Composition => "구도·렌즈",
        }
    }
}
pub(crate) struct Difference {
    pub(crate) group: Group,
    pub(crate) label: String,
    pub(crate) before: String,
    pub(crate) after: String,
}

impl Difference {
    /// 공백으로 나눈 모든 검색어를 이름·정확한 전후 값에서 대소문자 없이 찾는다.
    pub(crate) fn matches(&self, query: &str) -> bool {
        let text = format!("{} {} {}", self.label, self.before, self.after).to_lowercase();
        query
            .split_whitespace()
            .all(|word| text.contains(&word.to_lowercase()))
    }
}

/// 필터와 무관한 전체 변경을 복사하며 사진 ID·경로·사용자 이름은 포함하지 않는다.
pub(crate) fn difference_report(title: &str, before: EditSpec, after: EditSpec) -> String {
    let rows = differences(before, after);
    let mut report = format!(
        "{title}\n{}항목 · 명세 차이이며 픽셀 차이를 보장하지 않습니다.\n",
        rows.len()
    );
    for row in rows {
        report.push_str(&format!("{}: {} → {}\n", row.label, row.before, row.after));
    }
    if before.camera_look() != after.camera_look() {
        for index in 0..photo_core::camera_look::LOOK_POINTS {
            let a = before.camera_look().map(|c| c.samples()[index]);
            let b = after.camera_look().map(|c| c.samples()[index]);
            if a != b {
                report.push_str(&format!(
                    "점 {index}: {} → {}\n",
                    sample_text(a),
                    sample_text(b)
                ));
            }
        }
    }
    report
}

impl State {
    /// 명령 검색도 버튼과 동일한 유효 후보 조건을 사용한다.
    pub(crate) fn can_preview(&self, id: Option<&PhotoId>, current: EditSpec) -> bool {
        self.restore.as_ref().is_some_and(|r| {
            !r.stale
                && Some(&r.id) == id
                && r.current == current
                && r.matches_target(self.baseline(id))
                && r.candidate()
                    .is_ok_and(|c| c != current || self.candidate_view)
        })
    }

    /// 지원용 현재 상태만 출력하며 사용자 텍스트·사진 식별자·명세 값은 수집하지 않는다.
    pub(crate) fn diagnostics(&self, id: Option<&PhotoId>, current: EditSpec) -> String {
        let baseline = self.baseline(id).is_some();
        let candidate = self.preview_candidate(id, current).is_some();
        let stale = self.restore.as_ref().is_some_and(|r| {
            r.stale
                || Some(&r.id) != id
                || r.current != current
                || !r.matches_target(self.baseline(id))
        });
        let selected = self
            .restore
            .as_ref()
            .map_or(0, |r| r.selected.iter().filter(|v| **v).count());
        let view = if candidate {
            "candidate"
        } else if baseline && self.viewing_from == Some(current) {
            "baseline"
        } else {
            "current"
        };
        format!(
            "보정 비교: baseline={baseline} view={view} review={} stale={stale} selected={selected} (세션 상태, GPU 완료 여부 아님)",
            self.restore.is_some()
        )
    }
}

/// 사용자 방향의 한국어 이름.
pub(crate) fn orientation_label(o: photo_core::orientation::Orientation) -> &'static str {
    match o.to_libraw_flip() {
        0 => "원래대로",
        1 => "좌우 뒤집기",
        2 => "상하 뒤집기",
        3 => "180°",
        4 => "대각 뒤집기",
        5 => "왼쪽 90°",
        6 => "오른쪽 90°",
        _ => "반대 대각 뒤집기",
    }
}

/// 허용 오차나 표시 반올림 없이 실제 저장 스칼라와 곡선 유무/값을 비교한다.
pub(crate) fn differences(base: EditSpec, current: EditSpec) -> Vec<Difference> {
    let mut rows: Vec<_> = Field::all()
        .filter_map(|field| {
            let before = field.value(&base).expect("공개 필드");
            let after = field.value(&current).expect("공개 필드");
            (before != after).then(|| Difference {
                group: Group::field(field),
                label: field.label(),
                before: before.to_string(),
                after: after.to_string(),
            })
        })
        .collect();
    for (i, (before, after)) in base
        .color_edit()
        .values()
        .iter()
        .zip(current.color_edit().values())
        .enumerate()
    {
        if *before != after {
            rows.push(Difference {
                group: Group::Color,
                label: format!("자유 곡선/그레이딩 {}", i + 1),
                before: before.to_string(),
                after: after.to_string(),
            });
        }
    }
    for (i, (before, after)) in base
        .masks()
        .values()
        .iter()
        .zip(current.masks().values())
        .enumerate()
    {
        if *before != after {
            rows.push(Difference {
                group: Group::Color,
                label: format!("마스크 값 {}", i + 1),
                before: before.to_string(),
                after: after.to_string(),
            });
        }
    }
    for mask in 0..photo_core::masks::MASK_COUNT {
        for local in photo_core::mask_locals::Local::ALL {
            let (before, after) = (
                base.mask_locals().get(mask, local),
                current.mask_locals().get(mask, local),
            );
            if before != after {
                rows.push(Difference {
                    group: Group::Color,
                    label: format!("마스크 {} {}", mask + 1, local.label()),
                    before: before.to_string(),
                    after: after.to_string(),
                });
            }
        }
    }
    for slot in photo_core::extension::Slot::ALL {
        let (before, after) = (base.extension().get(slot), current.extension().get(slot));
        if before != after {
            rows.push(Difference {
                group: if (slot as usize) < 6 {
                    Group::Color
                } else {
                    Group::Basic
                },
                label: slot.label().to_owned(),
                before: before.to_string(),
                after: after.to_string(),
            });
        }
    }
    for effect in photo_core::basic::Effect::ALL {
        let (before, after) = (base.basic().effect(effect), current.basic().effect(effect));
        if before != after {
            rows.push(Difference {
                group: Group::Detail,
                label: format!("효과 {}", effect.label()),
                before: format!("{:.0}", before * 100.0),
                after: format!("{:.0}", after * 100.0),
            });
        }
    }
    if base.user_orientation() != current.user_orientation() {
        rows.push(Difference {
            group: Group::Composition,
            label: "방향".into(),
            before: orientation_label(base.user_orientation()).into(),
            after: orientation_label(current.user_orientation()).into(),
        });
    }
    if base.camera_look() != current.camera_look() {
        rows.push(Difference {
            group: Group::Color,
            label: "카메라 정밀 곡선".into(),
            before: active(base.camera_look().is_some()).into(),
            after: active(current.camera_look().is_some()).into(),
        });
    }
    rows
}

/// 실제 효과 및 선택 곡선의 활성 여부를 명시적 텍스트로 전달한다.
fn active(value: bool) -> &'static str {
    if value { "활성" } else { "비활성" }
}

/// 곡선 해제를 영점 곡선으로 오인하지 않게 고정점 RGB와 없음을 구분한다.
pub(crate) fn sample_text(sample: Option<[u16; 3]>) -> String {
    sample.map_or_else(
        || "없음".into(),
        |s| format!("R {} / G {} / B {}", s[0], s[1], s[2]),
    )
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
            Action::SnapshotRefresh => {}
            Action::SnapshotPreview => {
                if self.snapshot.candidate_view {
                    self.snapshot.candidate_view = false;
                } else {
                    if !self.snapshot.can_preview(Some(&id), self.spec) {
                        return;
                    }
                    self.snapshot.candidate_view = true;
                }
                self.snapshot.viewing_from = None;
            }
            Action::SnapshotRestoreReview | Action::SnapshotInitialReview => {
                let initial = matches!(action, Action::SnapshotInitialReview);
                let base = if initial {
                    Some(EditSpec::neutral())
                } else {
                    self.snapshot.baseline(Some(&id))
                };
                if let Some(base) = base {
                    self.snapshot.restore_collapsed = false;
                    self.snapshot.tools_open = false;
                    self.snapshot.restore = Some(Box::new(RestoreReview {
                        id,
                        base,
                        current: self.spec,
                        selected: [false; 4],
                        stale: false,
                        target: if initial {
                            RestoreTarget::Initial
                        } else {
                            RestoreTarget::Baseline
                        },
                    }));
                }
                if !self.snapshot.candidate_view {
                    return;
                }
                self.snapshot.candidate_view = false;
            }
            Action::SnapshotRestoreCancel => {
                self.snapshot.restore = None;
                if !self.snapshot.candidate_view {
                    return;
                }
                self.snapshot.candidate_view = false;
            }
            Action::SnapshotRestoreApply => {
                let Some(review) = &self.snapshot.restore else {
                    return;
                };
                if review.stale
                    || review.id != id
                    || review.current != self.spec
                    || !review.matches_target(self.snapshot.baseline(Some(&id)))
                {
                    return;
                }
                let Ok(candidate) = review.candidate() else {
                    return;
                };
                if candidate == self.spec {
                    return;
                }
                self.history.observe(&id, self.spec, false);
                self.spec = candidate;
                self.history.observe(&id, self.spec, false);
                self.snapshot.restore = None;
                self.snapshot.candidate_view = false;
                self.snapshot.viewing_from = None;
            }
            Action::SnapshotReview => {
                if self.snapshot.baseline(Some(&id)).is_some() {
                    self.snapshot.review_open = !self.snapshot.review_open;
                }
                return;
            }
            Action::SnapshotCapture => {
                self.snapshot.candidate_view = false;
                if let Some(review) = &mut self.snapshot.restore {
                    review.stale = true;
                }
                self.snapshot.name.clear();
                self.snapshot.baseline = Some((id, self.spec));
                self.snapshot.viewing_from = None;
            }
            Action::SnapshotToggle => {
                self.snapshot.candidate_view = false;
                self.snapshot.viewing_from = if self.snapshot.viewing_from == Some(self.spec) {
                    None
                } else {
                    Some(self.spec)
                };
            }
            Action::SnapshotRestore => {
                self.snapshot.candidate_view = false;
                if let Some(review) = &mut self.snapshot.restore {
                    review.stale = true;
                }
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
        if let Some(review) = &mut self.snapshot.restore {
            review.stale |= review.current != self.spec;
        }
        if self.snapshot.candidate_view
            && self
                .snapshot
                .preview_candidate(self.current.as_ref().map(|p| &p.id), self.spec)
                .is_none()
        {
            self.suspend_snapshot();
        }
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
        self.history_review = Default::default();
        let candidate = std::mem::take(&mut self.snapshot.candidate_view);
        if self.snapshot.viewing_from.take().is_some() || candidate {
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
        // 두 개의 고정 마스크 포함 명세를 보존하는 후속 계약(ADR0103)은 명세 크기에 따라 늘어난다.
        // 마스크 두 번째 묶음·점 제거·확장 층(roadmap_131·132)으로 명세가 약 6.4KiB가 되어 16KiB로 둔다.
        assert!(std::mem::size_of::<State>() + 32 <= 16384);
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
            let mut state = State {
                tools_open: true,
                baseline: Some((id.clone(), base)),
                viewing_from: Some(current),
                ..Default::default()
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
                        .any(|s| center(&s.shape, "저장한 기준 준비 중…").is_some())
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

    /// 작은 창/세 배율에서 실제 버튼을 클릭하고 준비 상태·잠금·접근 가능한 위치를 검사한다.
    #[test]
    fn snapshot_initial_entry_pointer_and_pending_labels() {
        for scale in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx);
            ctx.set_pixels_per_point(scale);
            let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
            let base = EditSpec::neutral();
            let mut current = base;
            current.set_exposure_ev(1.);
            let mut state = State {
                baseline: None,
                viewing_from: Some(current),
                ..Default::default()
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
                        .any(|s| center(&s.shape, "보정 전 준비 중…").is_some())
                );
                point = output
                    .shapes
                    .iter()
                    .find_map(|s| center(&s.shape, "초기값으로…"));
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
            assert!(matches!(action, Action::SnapshotInitialReview));
        }
    }

    /// 모든 공개 스칼라를 하나씩 바꿔 누락·중복 집계와 반올림 손실을 막는다.
    #[test]
    fn snapshot_differences_cover_every_field_exactly() {
        let base = EditSpec::neutral();
        assert!(differences(base, base).is_empty());
        for (index, field) in Field::all().enumerate() {
            let mut values: Vec<_> = Field::all().map(|f| f.value(&base).unwrap()).collect();
            values[index] = match field {
                Field::White | Field::Right | Field::Bottom => 0.9,
                Field::Sharpen(1) => 2.,
                // 흑백 처리는 0/1만 저장한다.
                Field::Basic(7) => 1.,
                Field::Contrast | Field::Headroom | Field::Lens(4) => 1.1,
                _ => values[index] + 0.01,
            };
            let current = photo_core::preset::from_values(&base, &values).unwrap();
            let rows = differences(base, current);
            assert_eq!(rows.len(), 1, "{}", field.label());
            assert_eq!(rows[0].label, field.label());
            assert_eq!(rows[0].after.parse::<f32>().unwrap(), values[index]);
        }
        let mut tiny = base;
        tiny.set_exposure_ev(f32::from_bits(1));
        assert_eq!(differences(base, tiny).len(), 1);
        let counts: Vec<_> = Group::ALL
            .iter()
            .map(|g| Field::all().filter(|f| Group::field(*f) == *g).count())
            .collect();
        assert_eq!(counts, [12, 23, 6, 11]);
    }

    /// 항등 곡선의 활성/해제와 활성 곡선 내부 변화도 별도 차이이며 비활성 디테일을 숨기지 않는다.
    #[test]
    fn snapshot_curve_and_inactive_settings_are_not_pixel_equality() {
        let base = EditSpec::neutral();
        let samples = std::array::from_fn(|i| [((i as u32 * 65535) / 32) as u16; 3]);
        let mut current = base;
        current.set_camera_look(photo_core::camera_look::CameraLook::new(samples));
        let row = differences(base, current).pop().unwrap();
        assert_eq!(
            (row.before.as_str(), row.after.as_str()),
            ("비활성", "활성")
        );
        let mut changed = samples;
        changed[16][1] += 1;
        let mut second = current;
        second.set_camera_look(photo_core::camera_look::CameraLook::new(changed));
        assert_eq!(differences(current, second).len(), 1);
        assert_eq!(differences(second, base).len(), 1);
        current = base;
        current.set_sharpen(photo_core::sharpen::Sharpen::new([0., 3., 0.2]).unwrap());
        current.set_denoise(photo_core::denoise::Denoise::new([0., 0., 0.9]).unwrap());
        current.set_lens(photo_core::lens::Lens::new([0., 0.6, 0.5, 0., 1., 0.5]).unwrap());
        assert!(
            current.sharpen().is_identity()
                && current.denoise().is_identity()
                && current.lens().is_identity()
        );
        assert_eq!(differences(base, current).len(), 4);
    }

    /// 최소 폭·세 배율에서 필터와 긴 곡선이 읽기 전용으로 갱신되고 내용 폭을 넘지 않는다.
    #[test]
    fn snapshot_review_filters_curves_and_live_values() {
        for scale in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx);
            ctx.set_pixels_per_point(scale);
            let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
            let base = EditSpec::neutral();
            let mut current = base;
            current.set_exposure_ev(0.12345679);
            current.set_camera_look(photo_core::camera_look::CameraLook::new(
                std::array::from_fn(|i| [((i as u32 * 65535) / 32) as u16; 3]),
            ));
            let mut state = State {
                baseline: Some((id.clone(), base)),
                review_open: true,
                ..Default::default()
            };
            for group in [
                None,
                Some(Group::Detail),
                Some(Group::Basic),
                Some(Group::Color),
            ] {
                state.group = group;
                for pass in 0..3 {
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(480., 600.),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            assert!(matches!(
                                state.bar(ctx, Some(&id), current, Some(base), false),
                                Action::None
                            ));
                            egui::CentralPanel::default().show(ctx, |_| {});
                        },
                    );
                    if pass < 2 {
                        continue;
                    }
                    let label = match group {
                        Some(Group::Detail) => "이 그룹에는 변경된 보정이 없습니다.",
                        Some(Group::Color) => "카메라 정밀 곡선: 비활성 → 활성",
                        _ => "노출 EV: 0 → 0.12345679",
                    };
                    assert!(
                        output
                            .shapes
                            .iter()
                            .any(|s| center(&s.shape, label).is_some()),
                        "{label}"
                    );
                    for shape in &output.shapes {
                        if let egui::epaint::Shape::Text(text) = &shape.shape {
                            assert!(text.pos.x + text.galley.size().x <= 480.5);
                        }
                    }
                }
            }
            state.baseline = Some((id.clone(), current));
            let output = ctx.run(Default::default(), |ctx| {
                state.bar(ctx, Some(&id), current, Some(current), false);
            });
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|s| center(&s.shape, "변경된 보정이 없습니다.").is_some())
            );
            assert_eq!(state.visible(Some(&id), current), current);
        }
    }

    /// 실제 포인터로 필터를 선택한 뒤 키보드 Space로 전체로 돌아가도 편집과 보기를 보존한다.
    #[test]
    fn snapshot_review_pointer_and_keyboard_filters() {
        let ctx = egui::Context::default();
        crate::fonts::install_korean(&ctx);
        let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
        let base = EditSpec::neutral();
        let mut current = base;
        current.set_exposure_ev(1.);
        let mut state = State {
            baseline: Some((id.clone(), base)),
            viewing_from: Some(current),
            review_open: true,
            ..Default::default()
        };
        let mut detail = None;
        let mut all = None;
        for _ in 0..3 {
            let output = ctx.run(Default::default(), |ctx| {
                state.bar(ctx, Some(&id), current, Some(base), false);
            });
            detail = output
                .shapes
                .iter()
                .find_map(|s| center(&s.shape, "디테일 0"));
            all = output
                .shapes
                .iter()
                .find_map(|s| center(&s.shape, "전체 1"));
        }
        for point in [detail.unwrap(), all.unwrap()] {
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
                        state.bar(ctx, Some(&id), current, Some(base), false);
                    },
                );
            }
            if point == detail.unwrap() {
                assert!(state.group == Some(Group::Detail));
            }
        }
        assert!(state.group.is_none());
        // 클릭으로 얻은 전체 필터 포커스를 유지한 채 필터를 바꾸고 Space로 재선택한다.
        state.group = Some(Group::Color);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                state.bar(ctx, Some(&id), current, Some(base), false);
            },
        );
        assert!(state.group.is_none());
        assert_eq!(state.visible(Some(&id), current), base);
        assert_eq!(state.baseline(Some(&id)), Some(base));
    }

    /// 16개 그룹 조합에서 결합 레벨/구도·곡선·비활성 설정과 비선택 필드 보존을 검증한다.
    #[test]
    fn snapshot_restore_all_group_combinations_are_exact() {
        let mut base = EditSpec::neutral();
        base.set_black_point(0.7);
        base.set_white_point(0.9);
        base.set_adjustments([0.2, -0.1, 0.6, 0.6, 0.9, 0.9, 3.]);
        base.set_camera_look(photo_core::camera_look::CameraLook::new(
            std::array::from_fn(|i| [((i as u32 * 65535) / 32) as u16; 3]),
        ));
        base.set_sharpen(photo_core::sharpen::Sharpen::new([0., 3., 0.2]).unwrap());
        base.set_denoise(photo_core::denoise::Denoise::new([0., 0., 0.9]).unwrap());
        base.set_lens(photo_core::lens::Lens::new([0., 0.6, 0.5, 0., 1., 0.5]).unwrap());
        let mut current = EditSpec::neutral();
        current.set_white_point(0.3);
        current.set_adjustments([-0.2, 0.1, 0., 0., 0.4, 0.4, -3.]);
        for (base, current) in [
            (base, current),
            (current, base),
            (EditSpec::neutral(), base),
        ] {
            for mask in 0..16 {
                let selected = std::array::from_fn(|i| mask & (1 << i) != 0);
                let review = RestoreReview {
                    id: PhotoId::parse("11111111111111111111111111111111").unwrap(),
                    base,
                    current,
                    selected,
                    stale: false,
                    target: if base == EditSpec::neutral() {
                        RestoreTarget::Initial
                    } else {
                        RestoreTarget::Baseline
                    },
                };
                let candidate = review.candidate().unwrap();
                for field in Field::all() {
                    assert_eq!(
                        field.value(&candidate),
                        field.value(if selected[Group::field(field) as usize] {
                            &base
                        } else {
                            &current
                        }),
                        "{} mask={mask}",
                        field.label()
                    );
                }
                assert_eq!(
                    candidate.camera_look(),
                    if selected[1] {
                        base.camera_look()
                    } else {
                        current.camera_look()
                    }
                );
                if mask == 15 {
                    assert_eq!(candidate, base);
                }
                if mask == 0 {
                    assert_eq!(candidate, current);
                }
            }
        }
    }

    /// 실제 최소 폭 UI에서 선택 체크는 후보만 바꾸며 Space·취소·오래된 검토 안내를 제공한다.
    #[test]
    fn snapshot_restore_ui_selection_keyboard_and_stale() {
        for scale in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx);
            ctx.set_pixels_per_point(scale);
            let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
            let base = EditSpec::neutral();
            let mut current = base;
            current.set_exposure_ev(1.);
            let mut state = State {
                baseline: Some((id.clone(), base)),
                group: Some(Group::Color),
                restore: Some(Box::new(RestoreReview {
                    id: id.clone(),
                    base,
                    current,
                    selected: [false; 4],
                    stale: false,
                    target: RestoreTarget::Baseline,
                })),
                ..Default::default()
            };
            for step in 0..6 {
                let events = if step == 3 {
                    vec![egui::Event::Key {
                        key: egui::Key::Space,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }]
                } else {
                    vec![]
                };
                if step == 5 {
                    current.set_exposure_ev(2.);
                }
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(480., 600.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        state.bar(ctx, Some(&id), current, Some(current), false);
                        egui::CentralPanel::default().show(ctx, |_| {});
                    },
                );
                if step == 4 {
                    assert!(state.restore.as_ref().unwrap().selected[0]);
                    assert!(
                        output
                            .shapes
                            .iter()
                            .any(|s| center(&s.shape, "노출 EV: 1 → 0").is_some())
                    );
                    let button = output
                        .shapes
                        .iter()
                        .find_map(|s| center(&s.shape, "선택 그룹 복원 적용 (1항목)"))
                        .unwrap();
                    assert!(button.y < 400. && button.x < 480.);
                    assert!(state.group == Some(Group::Color));
                    assert_eq!(state.visible(Some(&id), current), current);
                }
            }
            assert!(state.restore.as_ref().unwrap().stale);
            let mut action = Action::None;
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    action = state.bar(ctx, Some(&id), current, Some(current), false);
                },
            );
            assert!(matches!(action, Action::SnapshotRestoreCancel));
        }
    }

    /// 단일 그룹·변경 그룹·반전은 정확한 후보만 바꾸며 읽기 필터와 무관하다.
    #[test]
    fn snapshot_quick_group_selection_and_live_candidate() {
        let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
        let base = EditSpec::neutral();
        let mut current = base;
        current.set_exposure_ev(1.);
        current.set_wb(0.2, -0.1);
        let mut review = RestoreReview {
            id: id.clone(),
            base,
            current,
            selected: [false; 4],
            stale: false,
            target: RestoreTarget::Baseline,
        };
        review.select_changed();
        assert_eq!(review.selected, [true, true, false, false]);
        review.invert_selection();
        assert_eq!(review.selected, [false, false, true, true]);
        assert_eq!(review.candidate().unwrap(), current);
        review.select_only(Group::Basic);
        let mut expected = current;
        expected.set_exposure_ev(0.);
        let mut state = State {
            baseline: Some((id.clone(), base)),
            candidate_view: true,
            restore: Some(Box::new(review)),
            ..Default::default()
        };
        assert_eq!(state.visible(Some(&id), current), expected);
        state.restore.as_mut().unwrap().select_only(Group::Color);
        expected = current;
        expected.set_wb(0., 0.);
        assert_eq!(state.visible(Some(&id), current), expected);
        state.restore.as_mut().unwrap().stale = true;
        assert_eq!(state.visible(Some(&id), current), current);
        assert!(!state.can_preview(Some(&id), current));
    }

    /// 검색은 정확한 값·한글·여러 단어를 사용하고 보고서는 필터 없이 곡선점까지 보존한다.
    #[test]
    fn snapshot_search_and_complete_report() {
        let base = EditSpec::neutral();
        let mut current = base;
        current.set_exposure_ev(0.12345679);
        current.set_camera_look(photo_core::camera_look::CameraLook::new(
            std::array::from_fn(|i| [((i as u32 * 65535) / 32) as u16; 3]),
        ));
        let rows = differences(base, current);
        assert!(rows[0].matches("노출 0.12345679"));
        assert!(rows[0].matches("EV"));
        assert!(rows[0].matches("ev"));
        assert!(!rows[0].matches("노출 없음"));
        let report = difference_report("기준 → 현재 (전체 변경)", base, current);
        assert!(report.contains("2항목"));
        assert!(report.contains("노출 EV: 0 → 0.12345679"));
        assert!(report.contains("점 32: 없음 → R 65535 / G 65535 / B 65535"));
        assert!(report.len() < 16000);
        assert!(difference_report("전체", base, base).contains("0항목"));
    }

    /// 지원 진단은 이름·검색·ID·값을 포함하지 않고 실제 표시 소유권/무효 상태를 설명한다.
    #[test]
    fn snapshot_diagnostics_excludes_private_text() {
        let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
        let base = EditSpec::neutral();
        let mut current = base;
        current.set_exposure_ev(1.2345);
        let mut state = State {
            baseline: Some((id.clone(), base)),
            name: "PRIVATE-NAME".into(),
            query: "PRIVATE-SEARCH".into(),
            candidate_view: true,
            restore: Some(Box::new(RestoreReview {
                id: id.clone(),
                base,
                current,
                selected: [true, false, false, false],
                stale: false,
                target: RestoreTarget::Baseline,
            })),
            ..Default::default()
        };
        let report = state.diagnostics(Some(&id), current);
        for private in ["PRIVATE", "11111111", "1.2345"] {
            assert!(!report.contains(private));
        }
        assert!(report.contains("view=candidate"));
        assert!(report.contains("selected=1"));
        state.restore.as_mut().unwrap().stale = true;
        let report = state.diagnostics(Some(&id), current);
        assert!(report.contains("view=current"));
        assert!(report.contains("stale=true"));
        assert_eq!(state.name, "PRIVATE-NAME");
    }

    /// 세 배율 최소 창에서 후보 전환/준비·검색 빈 결과·보고서 클립보드 명령을 검사한다.
    #[test]
    fn snapshot_candidate_ui_and_report_clipboard() {
        for scale in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx);
            ctx.set_pixels_per_point(scale);
            let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
            let base = EditSpec::neutral();
            let mut current = base;
            current.set_exposure_ev(1.);
            let mut state = State {
                baseline: Some((id.clone(), base)),
                candidate_view: true,
                restore: Some(Box::new(RestoreReview {
                    id: id.clone(),
                    base,
                    current,
                    selected: [true, false, false, false],
                    stale: false,
                    target: RestoreTarget::Baseline,
                })),
                ..Default::default()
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
                    },
                );
                point = output
                    .shapes
                    .iter()
                    .find_map(|s| center(&s.shape, "후보 변경 보고서 복사"));
                if point.is_some() {
                    assert!(
                        output
                            .shapes
                            .iter()
                            .any(|s| center(&s.shape, "C · 후보 준비 중…").is_some())
                    );
                }
            }
            let point = point.unwrap();
            assert!(point.x < 480. && point.y < 500.);
            let mut copied = false;
            for pressed in [true, false] {
                let output = ctx.run(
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
                        state.bar(ctx, Some(&id), current, Some(base), false);
                    },
                );
                copied |= output.platform_output.commands.iter().any(|c| matches!(c,
                    egui::OutputCommand::CopyText(text) if text.contains("현재 → 복원 후보 (미적용)") && text.contains("노출 EV: 1 → 0")));
            }
            assert!(copied);
            for label in ["선택 도구", "색상만"] {
                let mut point = None;
                for _ in 0..3 {
                    let output = ctx.run(Default::default(), |ctx| {
                        state.bar(ctx, Some(&id), current, Some(base), false);
                    });
                    point = output.shapes.iter().find_map(|s| center(&s.shape, label));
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
                            let action = state.bar(ctx, Some(&id), current, Some(base), false);
                            if label == "색상만" && !pressed {
                                assert!(matches!(action, Action::SnapshotRefresh));
                            }
                        },
                    );
                }
            }
            assert_eq!(
                state.restore.as_ref().unwrap().selected,
                [false, true, false, false]
            );
            state.restore = None;
            state.review_open = true;
            state.query = "일치하지않음".into();
            // 새 창은 egui의 첫 배치 프레임을 거쳐 실제 크기를 확정한다.
            for _ in 0..3 {
                let _ = ctx.run(Default::default(), |ctx| {
                    state.bar(ctx, Some(&id), current, Some(current), false);
                });
            }
            let output = ctx.run(Default::default(), |ctx| {
                state.bar(ctx, Some(&id), current, Some(current), false);
            });
            assert!(
                output.shapes.iter().any(|s| center(
                    &s.shape,
                    "검색과 그룹에 맞는 변경이 없습니다."
                )
                .is_some())
            );
        }
    }

    /// 초기값 검토는 기준 없이 작은 창에서 선택 메뉴·미리보기·보고서 복사가 동작한다.
    #[test]
    fn snapshot_initial_candidate_ui_and_report_clipboard() {
        for scale in [1., 1.5, 2.] {
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx);
            ctx.set_pixels_per_point(scale);
            let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
            let base = EditSpec::neutral();
            let mut current = base;
            current.set_exposure_ev(1.);
            let mut state = State {
                baseline: None,
                candidate_view: true,
                restore: Some(Box::new(RestoreReview {
                    id: id.clone(),
                    base,
                    current,
                    selected: [true, false, false, false],
                    stale: false,
                    target: RestoreTarget::Initial,
                })),
                ..Default::default()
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
                    },
                );
                point = output
                    .shapes
                    .iter()
                    .find_map(|s| center(&s.shape, "후보 변경 보고서 복사"));
                if point.is_some() {
                    assert!(
                        output
                            .shapes
                            .iter()
                            .any(|s| center(&s.shape, "C · 후보 준비 중…").is_some())
                    );
                }
            }
            let point = point.unwrap();
            assert!(point.x < 480. && point.y < 500.);
            let mut copied = false;
            for pressed in [true, false] {
                let output = ctx.run(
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
                        state.bar(ctx, Some(&id), current, Some(base), false);
                    },
                );
                copied |= output.platform_output.commands.iter().any(|c| matches!(c,
                    egui::OutputCommand::CopyText(text) if text.contains("현재 → 앱 초기값 후보 (미적용)") && text.contains("노출 EV: 1 → 0")));
            }
            assert!(copied);
            for label in [
                "선택 그룹 초기값 적용 (1항목)",
                "선택 도구",
                "색상만",
                "다시 검토",
            ] {
                if label == "다시 검토" {
                    state.restore.as_mut().unwrap().stale = true;
                }
                let mut point = None;
                for _ in 0..3 {
                    let output = ctx.run(Default::default(), |ctx| {
                        state.bar(ctx, Some(&id), current, Some(base), false);
                    });
                    point = output.shapes.iter().find_map(|s| center(&s.shape, label));
                }
                let point = point.unwrap();
                assert!(point.x < 480. && point.y < 600.);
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
                            let action = state.bar(ctx, Some(&id), current, Some(base), false);
                            if !pressed {
                                match label {
                                    "선택 그룹 초기값 적용 (1항목)" => {
                                        assert!(matches!(action, Action::SnapshotRestoreApply))
                                    }
                                    "색상만" => {
                                        assert!(matches!(action, Action::SnapshotRefresh))
                                    }
                                    "다시 검토" => {
                                        assert!(matches!(action, Action::SnapshotInitialReview))
                                    }
                                    _ => {}
                                }
                            }
                        },
                    );
                }
            }
            assert_eq!(
                state.restore.as_ref().unwrap().selected,
                [false, true, false, false]
            );
        }
    }

    /// 기준 이름 입력은 유니코드 64자로 제한되며 명세·보기·검토를 보존한다.
    #[test]
    fn snapshot_name_input_is_bounded_and_read_only() {
        let ctx = egui::Context::default();
        crate::fonts::install_korean(&ctx);
        let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
        let base = EditSpec::neutral();
        let mut state = State {
            tools_open: true,
            baseline: Some((id.clone(), base)),
            ..Default::default()
        };
        for label in ["기준 이름 · 이 세션만", "비교 의도 (최대 64자)"] {
            let mut point = None;
            for _ in 0..4 {
                let output = ctx.run(Default::default(), |ctx| {
                    state.bar(ctx, Some(&id), base, Some(base), false);
                });
                point = output.shapes.iter().find_map(|s| center(&s.shape, label));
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
                        state.bar(ctx, Some(&id), base, Some(base), false);
                    },
                );
            }
        }
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Paste("이름".repeat(100))],
                ..Default::default()
            },
            |ctx| {
                assert!(matches!(
                    state.bar(ctx, Some(&id), base, Some(base), false),
                    Action::None
                ));
            },
        );
        assert_eq!(state.name.chars().count(), 64);
        assert_eq!(state.baseline(Some(&id)), Some(base));
        assert_eq!(state.visible(Some(&id), base), base);
        assert!(state.restore.is_none());
    }

    /// 작은 창에서 도구 접기 전후의 실제 배치와 명시 행동을 반복 측정한다.
    struct CompactUi {
        ctx: egui::Context,
        state: State,
        id: PhotoId,
        current: EditSpec,
        canvas: egui::Rect,
    }

    impl CompactUi {
        /// 고정 헤더/상태 영역을 포함한 800×600 검사 환경을 준비한다.
        fn new(scale: f32) -> Self {
            let ctx = egui::Context::default();
            crate::fonts::install_korean(&ctx);
            crate::theme::install(&ctx);
            ctx.set_pixels_per_point(scale);
            let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
            let base = EditSpec::neutral();
            let mut current = base;
            current.set_exposure_ev(1.);
            Self {
                ctx,
                state: State {
                    baseline: Some((id.clone(), base)),
                    ..Default::default()
                },
                id,
                current,
                canvas: egui::Rect::NOTHING,
            }
        }

        /// 입력을 실제 egui 프레임에 전달하고 사진 영역을 기록한다.
        fn frame(&mut self, events: Vec<egui::Event>) -> (egui::FullOutput, Action) {
            let mut action = Action::None;
            let output = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::TopBottomPanel::top("test-header")
                        .exact_height(95.)
                        .show(ctx, |_| {});
                    egui::TopBottomPanel::bottom("test-status")
                        .exact_height(30.)
                        .show(ctx, |_| {});
                    crate::workspace_keyboard::start_regions(ctx);
                    action = self.state.bar(
                        ctx,
                        Some(&self.id),
                        self.current,
                        Some(self.current),
                        false,
                    );
                    self.canvas = egui::CentralPanel::default()
                        .show(ctx, |ui| ui.max_rect())
                        .inner;
                    crate::workspace_keyboard::cycle(ctx, false);
                },
            );
            (output, action)
        }

        /// 안정된 도형에서 잘리지 않은 버튼을 찾아 포인터로 누른다.
        fn click(&mut self, label: &str) -> Action {
            let mut pos = None;
            for _ in 0..4 {
                let (output, _) = self.frame(vec![]);
                pos = output.shapes.iter().find_map(|s| {
                    let point = center(&s.shape, label)?;
                    assert!(s.clip_rect.contains(point), "{label} clipped");
                    Some(point)
                });
            }
            let pos = pos.unwrap_or_else(|| panic!("missing {label}"));
            let mut action = Action::None;
            for pressed in [true, false] {
                action = self
                    .frame(vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ])
                    .1;
            }
            action
        }
    }

    /// 숨긴 기준 관리가 사진 높이를 반환하고 다시 열어도 읽기 상태를 보존한다.
    #[test]
    fn snapshot_compact_toolbar_preserves_photo_space() {
        for scale in [1., 1.5, 2.] {
            let mut ui = CompactUi::new(scale);
            for _ in 0..4 {
                ui.frame(vec![]);
            }
            let compact = ui.canvas.height();
            assert!(
                compact > 420.,
                "숨긴 막대는 사진 높이를 쓰지 않는다: {compact}"
            );
            ui.ctx
                .data_mut(|d| d.insert_temp(egui::Id::new("snapshot-tools-open-request"), true));
            ui.frame(vec![]);
            ui.frame(vec![]);
            assert!(ui.state.tools_open);
            assert!(ui.canvas.height() < compact - 30.);
            assert!(matches!(
                ui.click("그룹 선택 복원…"),
                Action::SnapshotRestoreReview
            ));
            ui.state.name = "노출 비교".into();
            ui.click("비교 설정");
            for _ in 0..3 {
                ui.frame(vec![]);
            }
            assert_eq!(ui.state.name, "노출 비교");
            assert!((ui.canvas.height() - compact).abs() < 1.);
            assert_eq!(ui.state.visible(Some(&ui.id), ui.current), ui.current);
        }
    }

    /// 차이 검토는 사진 높이를 바꾸지 않으며 기준과 현재 보정도 그대로 유지한다.
    #[test]
    fn review_window_preserves_canvas_and_comparison_state() {
        for scale in [1., 1.5, 2.] {
            let mut ui = CompactUi::new(scale);
            for _ in 0..4 {
                ui.frame(vec![]);
            }
            let compact = ui.canvas;
            let baseline = ui.state.baseline(Some(&ui.id));
            ui.state.review_open = true;
            for _ in 0..4 {
                ui.frame(vec![]);
            }
            assert_eq!(ui.canvas, compact);
            let window = ui
                .ctx
                .memory(|m| m.area_rect(egui::Id::new("snapshot-difference-window")))
                .unwrap();
            assert!(
                window.left() >= 400.,
                "차이 창이 사진의 왼쪽을 덮음: {window:?}"
            );
            assert!(window.height() < 420., "초기 차이 창이 너무 큼: {window:?}");
            assert_eq!(ui.state.baseline(Some(&ui.id)), baseline);
            assert_eq!(ui.state.visible(Some(&ui.id), ui.current), ui.current);
            ui.state.review_open = false;
            for _ in 0..3 {
                ui.frame(vec![]);
            }
            assert_eq!(ui.canvas, compact);
        }
    }

    /// 접기/재개는 선택과 후보를 유지하고 오래된 검토의 적용은 접힌 상태에서도 막는다.
    #[test]
    fn snapshot_compact_review_retains_candidate_and_stale_guard() {
        for scale in [1., 1.5, 2.] {
            for target in [RestoreTarget::Baseline, RestoreTarget::Initial] {
                let mut ui = CompactUi::new(scale);
                ui.state.query = "노출".into();
                ui.state.group = Some(Group::Color);
                ui.state.candidate_view = true;
                ui.state.restore = Some(Box::new(RestoreReview {
                    id: ui.id.clone(),
                    base: EditSpec::neutral(),
                    current: ui.current,
                    selected: [true, false, false, false],
                    stale: false,
                    target,
                }));
                for _ in 0..4 {
                    ui.frame(vec![]);
                }
                let expanded = ui.canvas.height();
                let candidate = ui.state.visible(Some(&ui.id), ui.current);
                assert_eq!(candidate, EditSpec::neutral());
                assert!(matches!(ui.click("검토 접기"), Action::None));
                for _ in 0..3 {
                    ui.frame(vec![]);
                }
                assert!(ui.canvas.height() > expanded + 70.);
                assert!(ui.canvas.height() > 290.);
                assert_eq!(ui.state.visible(Some(&ui.id), ui.current), candidate);
                assert!(matches!(ui.click("현재 보기"), Action::SnapshotPreview));
                assert!(matches!(
                    ui.click(if target == RestoreTarget::Initial {
                        "선택 그룹 초기값 적용 (1항목)"
                    } else {
                        "선택 그룹 복원 적용 (1항목)"
                    }),
                    Action::SnapshotRestoreApply
                ));
                ui.click("검토 펼치기");
                assert_eq!(
                    ui.state.restore.as_ref().unwrap().selected,
                    [true, false, false, false]
                );
                assert_eq!(ui.state.query, "노출");
                assert!(ui.state.group == Some(Group::Color));
                ui.click("검토 접기");
                ui.current.set_exposure_ev(2.);
                let (output, _) = ui.frame(vec![]);
                assert!(ui.state.restore.as_ref().unwrap().stale);
                assert_eq!(ui.state.visible(Some(&ui.id), ui.current), ui.current);
                assert!(output.shapes.iter().any(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) => t.galley.text().contains("다시 검토 필요"),
                    _ => false,
                }));
                assert!(matches!(
                    ui.click(if target == RestoreTarget::Initial {
                        "선택 그룹 초기값 적용 (1항목)"
                    } else {
                        "선택 그룹 복원 적용 (1항목)"
                    }),
                    Action::None
                ));
                assert!(matches!(
                    ui.click("복원 검토 취소"),
                    Action::SnapshotRestoreCancel
                ));
            }
        }
    }

    /// 반복 없는 실제 키 이벤트로 포커스·팝업의 키 소유권을 검사한다.
    fn compact_key(key: egui::Key) -> Vec<egui::Event> {
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            })
            .collect()
    }

    /// 접힌 도구의 F6 진입, 재개 체크박스, Escape 후 보이는 도구로의 복귀를 확인한다.
    #[test]
    fn snapshot_compact_keyboard_resume_and_return() {
        let mut ui = CompactUi::new(1.);
        // 막대는 기준을 보이는 중(B)일 때 나타나 키보드 영역에 들어간다.
        ui.state.viewing_from = Some(ui.current);
        for _ in 0..3 {
            ui.frame(vec![]);
        }
        // 영역 순환은 Ctrl+F6이다(F6은 필름스트립).
        ui.frame(
            compact_key(egui::Key::F6)
                .into_iter()
                .map(|event| match event {
                    egui::Event::Key {
                        key,
                        physical_key,
                        pressed,
                        repeat,
                        ..
                    } => egui::Event::Key {
                        key,
                        physical_key,
                        pressed,
                        repeat,
                        modifiers: egui::Modifiers::COMMAND,
                    },
                    other => other,
                })
                .collect(),
        );
        ui.frame(vec![]);
        assert_eq!(
            ui.ctx.memory(|m| m.focused()),
            crate::workspace_keyboard::target(&ui.ctx, "snapshot-tools")
        );
        assert_eq!(
            crate::workspace_keyboard::region_label(&ui.ctx),
            "비교 설정"
        );
        ui.frame(compact_key(egui::Key::Space));
        assert!(ui.state.tools_open);
        ui.state.restore = Some(Box::new(RestoreReview {
            id: ui.id.clone(),
            base: EditSpec::neutral(),
            current: ui.current,
            selected: [false; 4],
            stale: false,
            target: RestoreTarget::Initial,
        }));
        ui.state.tools_open = false;
        ui.click("검토 접기");
        assert!(ui.state.restore_collapsed);
        ui.frame(compact_key(egui::Key::Space));
        ui.frame(vec![]);
        assert!(!ui.state.restore_collapsed);
        assert_eq!(
            ui.ctx.memory(|m| m.focused()),
            crate::workspace_keyboard::target(&ui.ctx, "snapshot-restore-first")
        );
        ui.frame(compact_key(egui::Key::Space));
        assert!(ui.state.restore.as_ref().unwrap().selected[0]);
        assert!(matches!(
            ui.frame(compact_key(egui::Key::Escape)).1,
            Action::SnapshotRestoreCancel
        ));
        ui.state.restore = None;
        for _ in 0..2 {
            ui.frame(vec![]);
        }
        assert_eq!(
            ui.ctx.memory(|m| m.focused()),
            crate::workspace_keyboard::target(&ui.ctx, "snapshot-tools")
        );
        assert!(!ui.state.tools_open);
        // 기준 보기를 끝내면 막대가 사라진다.
        ui.state.viewing_from = None;
        let (output, _) = ui.frame(vec![]);
        assert!(!output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text() == "비교 설정")));
    }

    /// 메뉴/배경 입력의 Escape가 비모달 복원 검토를 취소하지 않게 한다.
    #[test]
    fn snapshot_compact_escape_respects_popup_and_background() {
        let mut ui = CompactUi::new(1.);
        ui.state.restore = Some(Box::new(RestoreReview {
            id: ui.id.clone(),
            base: EditSpec::neutral(),
            current: ui.current,
            selected: [true, false, false, false],
            stale: false,
            target: RestoreTarget::Initial,
        }));
        ui.click("선택 도구");
        assert!(egui::Popup::is_any_open(&ui.ctx));
        assert!(matches!(
            ui.frame(compact_key(egui::Key::Escape)).1,
            Action::None
        ));
        assert!(!egui::Popup::is_any_open(&ui.ctx));
        ui.click("비교 설정");
        assert!(matches!(
            ui.frame(compact_key(egui::Key::Escape)).1,
            Action::None
        ));
        ui.click("기준 이름 · 이 세션만");
        ui.click("비교 의도 (최대 64자)");
        assert!(matches!(
            ui.frame(compact_key(egui::Key::Escape)).1,
            Action::None
        ));
        ui.click("검토 접기");
        assert!(matches!(
            ui.frame(compact_key(egui::Key::Escape)).1,
            Action::SnapshotRestoreCancel
        ));
    }

    /// 실제 보정 패널 폭을 제외한 공간에서도 복원 하단 행동이 잘리지 않아야 한다.
    #[test]
    fn snapshot_compact_footer_with_develop_panel() {
        for scale in [1., 1.5, 2.] {
            let mut ui = CompactUi::new(scale);
            ui.state.restore = Some(Box::new(RestoreReview {
                id: ui.id.clone(),
                base: EditSpec::neutral(),
                current: ui.current,
                selected: [true, false, false, false],
                stale: false,
                target: RestoreTarget::Initial,
            }));
            for pass in 0..8 {
                let output = ui.ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800., 600.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::TopBottomPanel::top("header")
                            .exact_height(117.)
                            .show(ctx, |_| {});
                        egui::TopBottomPanel::bottom("status")
                            .exact_height(30.)
                            .show(ctx, |_| {});
                        egui::SidePanel::right("develop")
                            .exact_width(320.)
                            .show(ctx, |_| {});
                        ui.state
                            .bar(ctx, Some(&ui.id), ui.current, Some(ui.current), false);
                        egui::CentralPanel::default().show(ctx, |_| {});
                    },
                );
                if pass >= 2 {
                    for label in [
                        "후보 미리보기",
                        "선택 그룹 초기값 적용 (1항목)",
                        "복원 검토 취소",
                    ] {
                        let found = output.shapes.iter().find_map(|s| match &s.shape {
                            egui::epaint::Shape::Text(t) if t.galley.text() == label => Some((
                                s.clip_rect,
                                egui::Rect::from_min_size(t.pos, t.galley.size()),
                            )),
                            _ => None,
                        });
                        assert!(
                            found.is_some_and(|(clip, rect)| clip.contains_rect(rect)),
                            "{scale} pass={pass} {label}: {found:?}"
                        );
                    }
                }
            }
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

#[cfg(test)]
mod guided_tests {
    use super::*;

    /// 첫 사용은 설정을 열지 않아도 기준을 저장하며 전/후를 명시적으로 선택한다.
    #[test]
    fn comparison_has_direct_capture_and_idempotent_before_after_buttons() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let id = PhotoId::parse("11111111111111111111111111111111").unwrap();
        let mut state = State::default();
        let current = EditSpec::neutral();
        // 평소에는 막대가 없다. 도구 막대 `보정 전후`가 보내는 요청으로 연다(roadmap_133 U3).
        let output = ctx.run(Default::default(), |ctx| {
            state.bar(ctx, Some(&id), current, Some(current), false);
        });
        assert!(!output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text() == "비교 기준 저장")));
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("snapshot-tools-open-request"), true));
        assert!(matches!(
            click(&ctx, &mut state, &id, current, "비교 기준 저장"),
            Action::SnapshotCapture
        ));
        assert!(state.tools_open);
        state.baseline = Some((id.clone(), current));
        let mut changed = current;
        changed.set_exposure_ev(1.0);
        assert!(matches!(
            click(&ctx, &mut state, &id, changed, "현재 보정"),
            Action::None
        ));
        assert!(matches!(
            click(&ctx, &mut state, &id, changed, "저장한 기준"),
            Action::SnapshotToggle
        ));
        state.viewing_from = Some(changed);
        assert!(matches!(
            click(&ctx, &mut state, &id, changed, "저장한 기준"),
            Action::None
        ));
        assert!(matches!(
            click(&ctx, &mut state, &id, changed, "현재 보정"),
            Action::SnapshotToggle
        ));
        assert_eq!(state.baseline(Some(&id)), Some(current));
    }

    /// 보이는 비교 바의 버튼을 실제 포인터 이벤트로 누른다.
    fn click(
        ctx: &egui::Context,
        state: &mut State,
        id: &PhotoId,
        current: EditSpec,
        label: &str,
    ) -> Action {
        let mut action = Action::None;
        let output = ctx.run(Default::default(), |ctx| {
            action = state.bar(ctx, Some(id), current, Some(current), false);
        });
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("비교 버튼");
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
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
                |ctx| {
                    action = state.bar(ctx, Some(id), current, Some(current), false);
                },
            );
        }
        action
    }
}
