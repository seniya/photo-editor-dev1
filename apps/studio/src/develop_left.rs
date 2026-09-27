//! 현상 왼쪽 패널: 사전 설정(Lightroom Presets, D6), 스냅샷(Snapshots, D3), 이력(History, D2).
//!
//! 사전 설정은 마우스를 올리면 화면에만 미리 보이고, 누르면 바로 적용한다(Ctrl+Z 가능).
//! 방금 적용한 사전 설정은 아래 "양" 슬라이더로 0~100%를 다시 고를 수 있다. 다른 보정을 바꾸면 사라진다.
//!
//! 스냅샷은 카탈로그에 영구 저장한 이름 붙인 편집 상태다. 누르면 일반 편집으로 적용하고(Ctrl+Z 가능),
//! 마우스를 올리면 화면에만 미리 보인다. 오른쪽 클릭으로 이름 바꾸기·지우기를 한다.
//!
//! 이력은 세션 편집 이력을 최신순으로 보인다. 단계를 누르면 그 단계로 이동하고(Ctrl+Z/Y와 같은 이력),
//! 마우스를 올리면 그 단계를 화면에만 미리 보인다. 이름은 앞 단계와의 첫 차이로 만든다.
use crate::history::Timeline;
use photo_core::edit::EditSpec;

/// 패널에서 일어난 일.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// 이 단계(타임라인 위치)로 이동.
    Jump(usize),
    /// 이 스냅샷의 보정을 적용.
    SnapshotApply(Box<EditSpec>),
    /// 현재 보정을 이 이름으로 스냅샷에 저장.
    SnapshotAdd(String),
    SnapshotRename(i64, String),
    SnapshotDelete(i64),
    /// 사전 설정 적용 또는 양 변경 결과(이름은 상태 줄 안내용).
    Preset(Box<EditSpec>, String),
}

/// 왼쪽 패널 사전 설정 하나.
#[derive(Clone, Debug, PartialEq)]
pub enum PresetSource {
    BuiltIn(usize),
    User(crate::user_presets::Definition),
}

impl PresetSource {
    /// 표시 이름.
    pub fn name(&self) -> String {
        match self {
            Self::BuiltIn(i) => photo_core::preset::BUILT_INS[*i].name.to_owned(),
            Self::User(d) => d.name.clone(),
        }
    }

    /// 기준 편집에 양(0~100%)만큼 적용한 결과.
    pub fn apply(&self, base: &EditSpec, amount: u8) -> Option<EditSpec> {
        match self {
            Self::BuiltIn(i) => photo_core::preset::BUILT_INS
                .get(*i)?
                .apply(base, amount)
                .ok(),
            Self::User(d) => d.apply(base, amount).ok(),
        }
    }
}

/// 방금 적용한 사전 설정의 양 조절 상태.
#[derive(Clone, Debug, PartialEq)]
pub struct Amount {
    pub source: PresetSource,
    /// 적용 전 편집.
    pub base: EditSpec,
    pub amount: u8,
    /// 지금 양으로 적용한 결과. 현재 편집과 다르면(다른 보정을 바꿨으면) 양 조절을 닫는다.
    pub result: EditSpec,
}

/// 사전 설정 구역 상태.
#[derive(Default)]
pub struct Presets {
    pub amount: Option<Amount>,
}

/// 열린 사진의 스냅샷 목록과 이름 입력 상태.
#[derive(Default)]
pub struct Snapshots {
    /// 목록이 가리키는 사진. 다른 사진을 열면 다시 읽는다.
    pub photo: Option<photo_catalog::PhotoId>,
    /// 읽기를 요청한 사진(응답 전 중복 요청 방지).
    pub requested: Option<photo_catalog::PhotoId>,
    pub rows: Vec<photo_catalog::Snapshot>,
    /// 새 스냅샷 이름 입력 중이면 그 글자.
    pub naming: Option<String>,
    /// 이름을 바꾸는 중인 스냅샷과 글자.
    pub renaming: Option<(i64, String)>,
}

impl Snapshots {
    /// 새 스냅샷의 기본 이름(Lightroom은 날짜를 쓰지만 짧은 번호가 목록에서 읽기 쉽다).
    pub fn default_name(&self) -> String {
        format!("스냅샷 {}", self.rows.len() + 1)
    }

    /// 다른 사진이면 목록을 비우고 새로 읽을 사진을 돌려준다(요청 중이면 없음).
    pub fn needs_load(
        &mut self,
        current: Option<&photo_catalog::PhotoId>,
    ) -> Option<photo_catalog::PhotoId> {
        let current = current?;
        if self.photo.as_ref() == Some(current) || self.requested.as_ref() == Some(current) {
            return None;
        }
        self.rows.clear();
        self.naming = None;
        self.renaming = None;
        self.requested = Some(current.clone());
        Some(current.clone())
    }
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
    snapshots: &mut Snapshots,
    presets: (&mut Presets, &[crate::user_presets::Definition], EditSpec),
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
            presets_ui(ui, presets, busy, &mut event, &mut hover);
            ui.add_space(8.0);
            snapshots_ui(ui, snapshots, busy, &mut event, &mut hover);
            ui.add_space(8.0);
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

/// 사전 설정 목록: 올리면 미리 보기, 누르면 적용, 방금 적용한 것은 양 조절.
fn presets_ui(
    ui: &mut egui::Ui,
    (state, users, current): (&mut Presets, &[crate::user_presets::Definition], EditSpec),
    busy: bool,
    event: &mut Option<Event>,
    hover: &mut Option<EditSpec>,
) {
    if state.amount.as_ref().is_some_and(|a| a.result != current) {
        state.amount = None;
    }
    egui::CollapsingHeader::new(egui::RichText::new("사전 설정").strong())
        .id_salt("develop-presets")
        .default_open(true)
        .show(ui, |ui| {
            let sources: Vec<PresetSource> = (0..photo_core::preset::BUILT_INS.len())
                .map(PresetSource::BuiltIn)
                .chain(users.iter().cloned().map(PresetSource::User))
                .collect();
            egui::ScrollArea::vertical()
                .id_salt("develop-preset-list")
                .max_height(180.0)
                .show(ui, |ui| {
                    for (index, source) in sources.iter().enumerate() {
                        if index == photo_core::preset::BUILT_INS.len() {
                            ui.weak("사용자");
                        }
                        let applied = state.amount.as_ref().is_some_and(|a| a.source == *source);
                        let response = ui.add_enabled(
                            !busy,
                            egui::Button::selectable(
                                applied,
                                egui::RichText::new(source.name()).size(12.0),
                            )
                            .truncate(),
                        );
                        // 미리 보기와 적용은 방금 적용한 사전 설정을 뺀 기준에 겹친다(바꿔 보기).
                        let base = state.amount.as_ref().map_or(current, |a| a.base);
                        if response.hovered() {
                            *hover = source.apply(&base, 100);
                        }
                        if response.clicked()
                            && let Some(result) = source.apply(&base, 100)
                        {
                            state.amount = Some(Amount {
                                source: source.clone(),
                                base,
                                amount: 100,
                                result,
                            });
                            *event = Some(Event::Preset(Box::new(result), source.name()));
                        }
                    }
                });
            if let Some(amount) = &mut state.amount {
                let before = amount.amount;
                ui.add(egui::Slider::new(&mut amount.amount, 0..=100).text("양 %"))
                    .on_hover_text("방금 적용한 사전 설정의 세기");
                if amount.amount != before
                    && let Some(result) = amount.source.apply(&amount.base, amount.amount)
                {
                    amount.result = result;
                    *event = Some(Event::Preset(Box::new(result), amount.source.name()));
                }
            }
        });
}

/// 스냅샷 목록과 추가·이름 바꾸기 입력.
fn snapshots_ui(
    ui: &mut egui::Ui,
    snapshots: &mut Snapshots,
    busy: bool,
    event: &mut Option<Event>,
    hover: &mut Option<EditSpec>,
) {
    ui.horizontal(|ui| {
        ui.strong("스냅샷");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(
                    !busy && snapshots.naming.is_none(),
                    egui::Button::new("＋").small(),
                )
                .on_hover_text("현재 보정을 스냅샷으로 저장")
                .clicked()
            {
                snapshots.naming = Some(snapshots.default_name());
            }
        });
    });
    if let Some(name) = &mut snapshots.naming {
        let response = ui.add(
            egui::TextEdit::singleline(name)
                .id(egui::Id::new("snapshot-name"))
                .char_limit(photo_catalog::SNAPSHOT_NAME_LIMIT)
                .desired_width(f32::INFINITY),
        );
        if !response.has_focus() && !response.lost_focus() {
            response.request_focus();
        }
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let (mut save, mut cancel) = (enter, escape);
        ui.horizontal(|ui| {
            save |= ui
                .add_enabled(!busy, egui::Button::new("저장").small())
                .clicked();
            cancel |= ui.button("취소").clicked();
        });
        if save && !cancel {
            *event = Some(Event::SnapshotAdd(name.clone()));
        }
        if save || cancel {
            snapshots.naming = None;
        }
    }
    if snapshots.rows.is_empty() && snapshots.naming.is_none() {
        ui.weak("＋로 지금 보정을 이름 붙여 남깁니다.");
    }
    let mut finish_rename = None;
    egui::ScrollArea::vertical()
        .id_salt("develop-snapshots")
        .max_height(160.0)
        .show(ui, |ui| {
            for row in &snapshots.rows {
                if let Some((id, name)) = &mut snapshots.renaming
                    && *id == row.id
                {
                    let response = ui.add(
                        egui::TextEdit::singleline(name)
                            .id(egui::Id::new(("snapshot-rename", row.id)))
                            .char_limit(photo_catalog::SNAPSHOT_NAME_LIMIT)
                            .desired_width(f32::INFINITY),
                    );
                    if !response.has_focus() && !response.lost_focus() {
                        response.request_focus();
                    }
                    if response.lost_focus() {
                        let keep = !ui.input(|i| i.key_pressed(egui::Key::Escape));
                        finish_rename = Some(keep.then(|| (row.id, name.clone())));
                    }
                    continue;
                }
                let response = ui.add_enabled(
                    !busy,
                    egui::Button::selectable(false, egui::RichText::new(&row.name).size(12.0))
                        .truncate(),
                );
                if response.hovered() {
                    *hover = Some(row.spec);
                }
                if response.clicked() {
                    *event = Some(Event::SnapshotApply(Box::new(row.spec)));
                }
                response.context_menu(|ui| {
                    if ui.button("이름 바꾸기").clicked() {
                        snapshots.renaming = Some((row.id, row.name.clone()));
                        ui.close();
                    }
                    if ui.button("지우기").clicked() {
                        *event = Some(Event::SnapshotDelete(row.id));
                        ui.close();
                    }
                });
            }
        });
    if let Some(done) = finish_rename {
        snapshots.renaming = None;
        if let Some((id, name)) = done {
            *event = Some(Event::SnapshotRename(id, name));
        }
    }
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
                show(
                    ctx,
                    Some(&timeline),
                    &mut Snapshots::default(),
                    (&mut Presets::default(), &[], EditSpec::neutral()),
                    false,
                );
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
            |ctx| {
                result = show(
                    ctx,
                    Some(&timeline),
                    &mut Snapshots::default(),
                    (&mut Presets::default(), &[], EditSpec::neutral()),
                    false,
                )
            },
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
                    let r = show(
                        ctx,
                        Some(&timeline),
                        &mut Snapshots::default(),
                        (&mut Presets::default(), &[], EditSpec::neutral()),
                        false,
                    );
                    if r.0.is_some() {
                        result = r;
                    }
                },
            );
        }
        assert_eq!(result.0, Some(Event::Jump(0)));
    }

    /// ＋는 이름 입력을 열고 Enter로 저장 요청, 목록을 누르면 적용, 올리면 미리 보기다.
    #[test]
    fn snapshot_rows_add_apply_and_preview() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        set_visible(&ctx, true);
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(0.4);
        let mut snapshots = Snapshots {
            rows: vec![photo_catalog::Snapshot {
                id: 7,
                name: "따뜻하게".into(),
                created_ms: 0,
                spec,
            }],
            ..Default::default()
        };
        let find = |out: &egui::FullOutput, label: &str| {
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
        };
        let run = |events: Vec<egui::Event>, snapshots: &mut Snapshots| {
            let mut result = (None, None);
            let out = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    result = show(
                        ctx,
                        None,
                        snapshots,
                        (&mut Presets::default(), &[], EditSpec::neutral()),
                        false,
                    )
                },
            );
            (out, result)
        };
        let click = |pos| {
            [true, false]
                .map(|pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                })
                .to_vec()
        };
        run(vec![], &mut snapshots);
        let (out, _) = run(vec![], &mut snapshots);
        let row = find(&out, "따뜻하게").expect("스냅샷 행");
        let plus = find(&out, "＋").expect("추가 단추");
        let (_, (_, hover)) = run(vec![egui::Event::PointerMoved(row)], &mut snapshots);
        assert_eq!(hover, Some(spec));
        let (_, (event, _)) = run(click(row), &mut snapshots);
        assert_eq!(event, Some(Event::SnapshotApply(Box::new(spec))));

        run(click(plus), &mut snapshots);
        assert_eq!(snapshots.naming.as_deref(), Some("스냅샷 2"));
        run(vec![], &mut snapshots);
        let enter = [true, false]
            .map(|pressed| egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            })
            .to_vec();
        let (_, (event, _)) = run(enter, &mut snapshots);
        assert_eq!(event, Some(Event::SnapshotAdd("스냅샷 2".into())));
        assert!(snapshots.naming.is_none());
    }

    /// 사전 설정은 올리면 미리 보기, 누르면 적용 이벤트이고, 적용 뒤 양 슬라이더가 생긴다.
    /// 다른 보정을 바꾸면(현재 편집이 결과와 다르면) 양 조절은 닫힌다.
    #[test]
    fn presets_preview_apply_and_amount() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        set_visible(&ctx, true);
        let preset = &photo_core::preset::BUILT_INS[0];
        let base = EditSpec::neutral();
        let full = preset.apply(&base, 100).unwrap();
        let mut state = Presets::default();
        let mut current = base;
        let run = |events: Vec<egui::Event>, state: &mut Presets, current: EditSpec| {
            let mut result = (None, None);
            let out = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    result = show(
                        ctx,
                        None,
                        &mut Snapshots::default(),
                        (state, &[], current),
                        false,
                    )
                },
            );
            (out, result)
        };
        run(vec![], &mut state, current);
        let (out, _) = run(vec![], &mut state, current);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == preset.name => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
            .expect("사전 설정 행");
        let (_, (_, hover)) = run(vec![egui::Event::PointerMoved(pos)], &mut state, current);
        assert_eq!(hover, Some(full));
        let click = [true, false]
            .map(|pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            })
            .to_vec();
        let (_, (event, _)) = run(click, &mut state, current);
        assert_eq!(
            event,
            Some(Event::Preset(Box::new(full), preset.name.into()))
        );
        current = full;
        assert_eq!(state.amount.as_ref().map(|a| a.amount), Some(100));
        // 양 50%는 적용 전 기준에서 다시 계산한다.
        let half = state
            .amount
            .as_ref()
            .unwrap()
            .source
            .apply(&base, 50)
            .unwrap();
        assert_ne!(half, full);
        // 다른 보정을 바꾸면 양 조절이 사라진다.
        current.set_exposure_ev(0.5);
        run(vec![], &mut state, current);
        assert!(state.amount.is_none());
    }
}
