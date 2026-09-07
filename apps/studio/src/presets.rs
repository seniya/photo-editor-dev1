//! 사전 설정 탐색의 임시 명세와 확정 편집을 분리하고 정밀 입력·재현 기록을 제공한다.
use crate::{Action, App, library, theme};
use photo_catalog::{Photo, PhotoId};
use photo_core::{
    edit::EditSpec,
    preset::{BUILT_INS, Field},
};

pub struct Draft {
    pub id: PhotoId,
    pub base: EditSpec,
    pub choice: Option<usize>,
    pub user: Option<crate::user_presets::Definition>,
    pub strength: u8,
    pub before: bool,
}
impl Draft {
    /// 선택 전/전후 비교는 적용 전 상태이며 후보 이동은 항상 같은 상태에서 다시 계산한다.
    pub fn visible(&self) -> EditSpec {
        if self.before {
            return self.base;
        }
        self.result().unwrap_or(self.base)
    }

    /// 적용할 값은 전후 비교 버튼과 무관하게 선택한 후보와 강도로 고정한다.
    pub fn result(&self) -> Option<EditSpec> {
        if let Some(user) = &self.user {
            return user.apply(&self.base, self.strength).ok();
        }
        BUILT_INS
            .get(self.choice?)?
            .apply(&self.base, self.strength)
            .ok()
    }
}

pub struct Applied {
    id: PhotoId,
    base: EditSpec,
    result: EditSpec,
    name: String,
    source: String,
    revision: u32,
    strength: u8,
}

pub(crate) use crate::precision::Precision;

#[derive(Default)]
pub struct State {
    pub users: crate::user_presets::Browser,
    pub draft: Option<Draft>,
    pub precision: Option<Precision>,
    last: Option<Applied>,
    pub preferences: crate::preset_browser::Preferences,
    pub tab: crate::preset_browser::Tab,
    pub pending_batch: Option<(usize, u8)>,
}
impl State {
    /// 한 사진의 적용 전 상태를 캡처하고 이전 임시 후보를 폐기한다.
    pub fn open(&mut self, id: PhotoId, base: EditSpec) {
        self.precision = None;
        self.draft = Some(Draft {
            id,
            base,
            choice: None,
            user: None,
            strength: 100,
            before: false,
        });
    }

    /// 확정 값만 정확한 문자열로 편집하며 임시 사전 설정은 취소한다.
    pub fn precision(&mut self, id: PhotoId, base: EditSpec) {
        self.draft = None;
        self.precision = Some(Precision::new(id, base));
    }

    /// 현재 사진과 기준 명세가 일치하는 임시 보기만 제공한다.
    pub fn visible(&self, id: Option<&PhotoId>, spec: EditSpec) -> EditSpec {
        if let Some(edit) = self
            .precision
            .as_ref()
            .filter(|e| Some(&e.id) == id && e.base == spec)
        {
            return edit.visible();
        }
        self.draft
            .as_ref()
            .filter(|d| Some(&d.id) == id && d.base == spec)
            .map_or(spec, Draft::visible)
    }

    /// 좁은 오른쪽 패널에서 후보/강도/비교를 스크롤하고 적용/취소는 항상 노출한다.
    pub fn panel(&mut self, ctx: &egui::Context, selected: usize, busy: bool) -> Action {
        if let Some(review) = &mut self.users.transfer {
            return review.panel(ctx, &self.users.definitions, busy);
        }
        let Some(draft) = self.draft.as_mut() else {
            return Action::None;
        };
        let old = draft.visible();
        let mut action = Action::None;
        egui::SidePanel::right("preset-panel")
            .exact_width(theme::PANEL_WIDTH).resizable(false).show(ctx,|ui| {
                ui.add_enabled_ui(!busy,|ui| {
                    let height=(ui.available_height()-168.0).max(80.0);
                    egui::ScrollArea::vertical().id_salt("preset-options").max_height(height).show(ui,|ui| {
                        ui.heading("사전 설정");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.users.open, false, "기본 제공");
                            ui.selectable_value(&mut self.users.open, true, "사용자");
                        });
                        if self.users.open { action = self.users.ui(ui, draft); }
                        else { crate::preset_browser::ui(ui,&mut self.preferences,&mut self.tab,draft); }
                        if let Some(user) = &draft.user {
                            ui.collapsing("설명·바뀌는 값", |ui| {
                                ui.label(format!("{} · 정의 {} · {}%", user.name, user.revision, draft.strength));
                                if ui.button("정밀 검토").clicked() { action = Action::PresetPrecision; }
                                if let Ok(result) = user.apply(&draft.base, draft.strength) {
                                    for field in Field::all() {
                                        if field.value(&draft.base) != field.value(&result) {
                                            ui.label(format!("{}: {} → {}", field.label(), field.value(&draft.base).unwrap(), field.value(&result).unwrap()));
                                        }
                                    }
                                }
                            });
                        }
                        if let Some(preset)=draft.choice.and_then(|i|BUILT_INS.get(i)) {
                            ui.collapsing("설명·바뀌는 값",|ui| {
                                ui.label(preset.description);
                                let result=preset.apply(&draft.base,draft.strength).unwrap();
                                for (field,_) in preset.values {
                                    ui.label(format!("{}: {} → {}",field.label(),field.value(&draft.base).unwrap(),field.value(&result).unwrap()));
                                }
                                ui.weak("노출·구도·선별은 유지합니다. 적용 후 일반 보정으로 조절합니다.");
                                if draft.base.camera_look().is_some() {ui.label("기존 카메라 색감 곡선도 유지합니다.");}
                            });
                        }
                    });
                    ui.separator();
                    ui.add_enabled(draft.choice.is_some() || draft.user.is_some(),egui::Slider::new(&mut draft.strength,0..=100).text("강도 %"));
                    ui.horizontal(|ui| {
                        ui.add_enabled(draft.choice.is_some() || draft.user.is_some(),egui::Checkbox::new(&mut draft.before,"적용 전 보기"));
                        if let Some(user) = &draft.user {
                            ui.add(egui::Label::new(format!("선택: {}", user.name)).truncate()).on_hover_text(&user.name);
                        } else { ui.weak(if draft.before {"기준 상태"} else {"미적용 후보"}); }
                    });
                    ui.horizontal(|ui| {
                        if theme::primary(ui,"적용",draft.choice.is_some() || draft.user.is_some()).clicked() {action=Action::PresetApply;}
                        if ui.button("취소").clicked() {action=Action::PresetCancel;}
                    });
                    if ui.add_enabled((draft.choice.is_some() || draft.user.is_some()) && selected>0,egui::Button::new(format!("선택 {selected}장에 적용"))).clicked() {action=Action::PresetBatch;}
                });
            });
        if matches!(action, Action::None) && old != draft.visible() {
            action = Action::PresetPreview;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            action = Action::PresetCancel;
        }
        action
    }

    /// 일반 정밀 도구는 32개 숫자를 한 번에 검증하며 잘못된 입력을 조용히 클램프하지 않는다.
    pub fn precision_ui(&mut self, ctx: &egui::Context, busy: bool) -> Action {
        self.precision
            .as_mut()
            .map_or(Action::None, |edit| edit.ui(ctx, busy))
    }

    /// 이 실행에서 확인한 적용 정보만 표시한다. 정의 ID를 사진 저장의 의존성으로 만들지 않는다.
    pub fn label(&self, id: &PhotoId, spec: &EditSpec) -> Option<String> {
        let last = self.last.as_ref().filter(|p| &p.id == id)?;
        Some(if last.result == *spec {
            format!("{} · {}% 적용됨", last.name, last.strength)
        } else {
            "일반 보정 · 사전 설정 적용 뒤 변경됨".into()
        })
    }

    /// 정밀 재현의 실제 숫자와 기반 의존성을 사람이 읽는 독립 기록으로 만든다.
    pub fn report(
        &self,
        photo: &Photo,
        environment: &str,
        options: &crate::export::Options,
    ) -> String {
        let mut text = format!(
            "# 사진 보정 재현 기록\n\n{}\n{environment}\n\n사진 ID: {}\n원본: {}\n저장 revision: {}\n출력 조건: {:?}, 품질 {}, 긴 변 {} (0=원본), sRGB, 방향/구도 적용\n\n",
            crate::diagnostics::version(),
            photo.id.as_str(),
            photo.path.display(),
            photo.revision,
            options.format,
            options.quality,
            options.long_edge
        );
        text.push_str("같은 원본·LibRaw/현상 엔진·GPU/출력 조건에서 비교하세요. 다른 엔진/백엔드의 픽셀 일치를 보장하지 않습니다.\n");
        if let Some(last) = self.last.as_ref().filter(|p| p.id == photo.id) {
            text.push_str(&format!(
                "\n최근 적용: {} / {} / revision {} / 강도 {}% / 후속 수정 {}\n",
                last.name,
                last.source,
                last.revision,
                last.strength,
                last.result != photo.spec
            ));
            text.push_str("\n## 적용 전 기준 값\n\n");
            append_values(&mut text, &last.base);
        } else {
            text.push_str("\n사전 설정 출처는 이 실행에 없습니다. 아래 최종 숫자는 출처와 독립적으로 재현할 수 있습니다.\n");
        }
        if photo.spec.camera_look().is_some() {
            text.push_str("\n카메라 곡선이 있습니다. 중립부터 정밀 값의 카메라 곡선을 켜고 아래 33점 RGB 정수와 32개 숫자를 입력해 함께 반영하세요. 입력축은 i/32, 출력은 정수/65535입니다.\n");
        } else {
            text.push_str("\n중립 초기 현상에서 ‘정밀 값’에 아래 32개 최종 숫자를 입력하고 함께 반영하세요.\n");
        }
        if let Some(curve) = photo.spec.camera_look() {
            text.push_str("\n## 카메라 곡선 점\n\n| i/32 | R | G | B |\n|---|---:|---:|---:|\n");
            for (i, [r, g, b]) in curve.samples().iter().enumerate() {
                text.push_str(&format!("| {i}/32 | {r} | {g} | {b} |\n"));
            }
        }
        text.push_str("\n## 최종 값\n\n");
        append_values(&mut text, &photo.spec);
        text.push_str(&format!(
            "\n## 전체 보정 XMP\n\n```xml\n{}\n```\n",
            photo_core::xmp::to_xmp(&photo.spec)
        ));
        text
    }
}

/// f32 왕복이 가능한 문자열을 기록하며 UI의 반올림 표시값으로 바꾸지 않는다.
fn append_values(text: &mut String, spec: &EditSpec) {
    text.push_str("| 항목 | 값 |\n|---|---:|\n");
    for field in Field::all() {
        text.push_str(&format!(
            "| {} | {} |\n",
            field.label(),
            field.value(spec).unwrap()
        ));
    }
}

impl App {
    /// GPU/히스토그램에만 임시 명세를 제공한다. 저장과 undo는 self.spec만 사용한다.
    pub(crate) fn display_spec(&self) -> EditSpec {
        if let Some(proof) = self
            .presets
            .precision
            .as_ref()
            .and_then(|e| e.replay.as_ref())
            && !self.current.as_ref().is_some_and(|p| {
                p.id == proof.photo.id
                    && p.path == proof.photo.path
                    && p.revision == proof.photo.revision
            })
        {
            return self.spec;
        }
        self.presets
            .visible(self.current.as_ref().map(|p| &p.id), self.spec)
    }

    /// 사진 이동·저장·수동 작업으로 나가면 임시 보기를 폐기하고 실제 편집을 다시 그린다.
    pub(crate) fn cancel_preset(&mut self) {
        self.presets.users.transfer = None;
        if self.presets.draft.take().is_some() {
            self.dirty = true;
        }
    }

    /// 초안과 임시 화면을 함께 닫고 다음 렌더에서 확정 보정으로 복원한다.
    pub(crate) fn close_precision(&mut self) {
        if self.presets.precision.take().is_some() {
            self.dirty = true;
        }
    }

    /// 파일 검증·GPU 실패 중 임시 비교를 끄되 수정한 입력은 다시 검토할 수 있게 남긴다.
    pub(crate) fn suspend_precision_preview(&mut self) -> bool {
        if let Some(edit) = &mut self.presets.precision {
            let active = edit.preview;
            edit.preview = false;
            self.dirty |= active;
            active
        } else {
            false
        }
    }

    /// 확정 클릭을 단일 undo로 남기고 이후에는 일반 편집값으로 조절한다.
    pub(crate) fn apply_preset(&mut self) {
        let Some(draft) = self.presets.draft.take() else {
            return;
        };
        self.dirty = true;
        if !self.current.as_ref().is_some_and(|p| p.id == draft.id) || self.spec != draft.base {
            self.fail("사진 또는 보정이 바뀌어 사전 설정 적용을 취소했습니다.".into());
            return;
        }
        if let Some(result) = draft.result() {
            if let Some(user) = &draft.user
                && !self.presets.users.definitions.contains(user)
            {
                self.fail("사용자 정의가 바뀌었습니다. 다시 선택하세요.".into());
                return;
            }
            self.history.observe(&draft.id, self.spec, false);
            self.spec = result;
            self.history.observe(&draft.id, self.spec, false);
            let (name, source, revision) = if let Some(user) = &draft.user {
                self.presets.users.preferences.applied(user, draft.strength);
                (
                    user.name.clone(),
                    format!("user.{}", user.id),
                    user.revision,
                )
            } else {
                let choice = draft.choice.unwrap();
                self.presets.preferences.applied(choice, draft.strength);
                let preset = &BUILT_INS[choice];
                (preset.name.into(), preset.id.into(), preset.revision)
            };
            self.presets.last = Some(Applied {
                id: draft.id,
                base: draft.base,
                result,
                name,
                source,
                revision,
                strength: draft.strength,
            });
            self.info(
                "사전 설정을 적용했습니다. 일반 보정이나 ‘정밀 값’으로 계속 조절할 수 있습니다."
                    .into(),
            );
        }
    }

    /// 정밀 입력의 전체 값·사진·기준 상태를 검증하고 성공한 한 번만 이력에 넣는다.
    pub(crate) fn apply_precision(&mut self) {
        let Some(edit) = &mut self.presets.precision else {
            return;
        };
        let result = edit.result();
        if !self.current.as_ref().is_some_and(|p| p.id == edit.id) || self.spec != edit.base {
            edit.error = Some("사진 또는 보정이 바뀌었습니다. 닫고 다시 여세요.".into());
            return;
        }
        match result {
            Ok(result) => {
                if let Some(proof) = &edit.replay {
                    if !self.current.as_ref().is_some_and(|p| {
                        p.revision == proof.photo.revision && p.path == proof.photo.path
                    }) {
                        edit.error = Some("검토 후 사진이 바뀌었습니다. 다시 불러오세요.".into());
                        return;
                    }
                    let record = proof.record.clone();
                    self.start_replay(crate::replay::Task::Verify(record), Some(result));
                    return;
                }
                self.history.observe(&edit.id, self.spec, false);
                self.spec = result;
                self.history.observe(&edit.id, self.spec, false);
                self.presets.precision = None;
                self.dirty = true;
            }
            Err(error) => edit.error = Some(error.into()),
        }
    }

    /// 각 대상의 저장된 기준에서 같은 정의/강도를 계산하고 고정 스냅숏으로 큐에 넣는다.
    pub(crate) fn preset_batch(&mut self, choice: usize, strength: u8) {
        let Some(preset) = BUILT_INS.get(choice) else {
            return;
        };
        if self.queue_preset_batch(|base| preset.apply(base, strength).map_err(String::from)) {
            self.presets.pending_batch = Some((choice, strength));
        }
    }

    /// 현재 페이지의 각 사진 기준과 revision을 고정해 기본/사용자 정의에 같은 저장 계약을 쓴다.
    fn queue_preset_batch(
        &mut self,
        apply: impl Fn(&EditSpec) -> Result<EditSpec, String>,
    ) -> bool {
        let saves = self
            .grid
            .photos
            .iter()
            .filter(|p| self.grid.selected.contains(&p.id))
            .map(|photo| {
                apply(&photo.spec).map(|spec| library::Save {
                    photo: photo.clone(),
                    spec,
                    selection: photo.selection.clone(),
                })
            })
            .collect::<Result<Vec<_>, _>>();
        match saves {
            Ok(saves) if !saves.is_empty() => {
                if self.request(library::Command::Batch {
                    saves,
                    undoing: false,
                }) {
                    self.busy = true;
                    return true;
                }
            }
            Err(error) => self.fail(error),
            _ => self.info("현재 페이지에서 대상 사진을 체크하세요.".into()),
        }
        false
    }

    /// 저장 전 캡처한 사용자 정의를 각 대상의 정본에 적용한다.
    pub(crate) fn user_preset_batch(&mut self) {
        if let Some((definition, strength)) = self.presets.users.pending_batch.take() {
            if !self.presets.users.definitions.contains(&definition) {
                self.fail("사용자 정의가 바뀌었습니다. 다시 선택하세요.".into());
                return;
            }
            if self.queue_preset_batch(|base| definition.apply(base, strength)) {
                self.presets.users.active_batch = Some((definition, strength));
            }
        }
    }

    /// 저장을 마친 정본과 재현 기록 스냅숏을 worker로 보내 새 파일에만 공개한다.
    pub(crate) fn save_reproduction(&mut self) {
        let Some(photo) = self.current.clone() else {
            return;
        };
        let Some(destination) = rfd::FileDialog::new()
            .set_title("보정 재현 기록 저장")
            .set_file_name("photo-reproduction.md")
            .save_file()
        else {
            return;
        };
        let report = self
            .presets
            .report(&photo, &self.environment, &self.export_options);
        if self.request(library::Command::Reproduction {
            photo,
            destination,
            report,
        }) {
            self.busy = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::{Catalog, PhotoMetadata, Selection};
    use photo_core::preset;
    use std::{
        sync::{Arc, atomic::AtomicBool},
        time::{Duration, Instant},
    };

    /// 실제 DB 정본을 연결하되 창/GPU 없이 편집 수명과 worker 저장을 검사한다.
    fn fixture() -> (tempfile::TempDir, std::path::PathBuf, App) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let raw = dir.path().join("source.ARW");
        std::fs::write(&raw, b"raw fixture").unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let photo = catalog
            .initialize_state(
                &photo.id,
                &EditSpec::neutral(),
                &Selection::default(),
                None,
                None,
            )
            .unwrap();
        let mut app = App::new(None);
        app.current = Some(photo.clone());
        app.grid.photos = vec![photo];
        app.worker = Some(library::Worker::start(db.clone(), Arc::new(|| {})));
        (dir, db, app)
    }

    /// worker 저장은 즉시 재개 가능하고 비교/취소/단일 undo·정밀 검토·삭제 후 편집은 독립적이다.
    #[test]
    fn user_definition_app_lifecycle_precision_and_restart() {
        use crate::user_presets::{Change, Definition, Store};
        let (_dir, db, mut app) = fixture();
        app.spec.set_exposure_ev(0.7);
        let source = app.spec;
        app.handle(Action::Presets);
        let definition = Definition::capture("나의 색감".into(), [true; 3], &source);
        app.handle(Action::UserPreset(Change::Add(definition)));
        wait(&mut app);
        assert!(!app.status_is_error, "{}", app.status);
        let definition = app.presets.users.definitions[0].clone();
        assert_eq!(
            Store::open(&db).1.unwrap().definitions,
            vec![definition.clone()]
        );
        assert_eq!(app.spec, source);
        app.spec = EditSpec::neutral();
        let base = app.spec;
        app.handle(Action::Presets);
        app.presets.draft.as_mut().unwrap().user = Some(definition.clone());
        assert_eq!(app.display_spec(), source);
        app.presets.draft.as_mut().unwrap().before = true;
        assert_eq!(app.display_spec(), base);
        app.handle(Action::PresetCancel);
        assert_eq!(app.spec, base);
        assert!(app.presets.users.preferences.recent.is_empty());
        app.handle(Action::Presets);
        app.presets.draft.as_mut().unwrap().user = Some(definition.clone());
        app.handle(Action::PresetApply);
        assert_eq!(app.spec, source);
        assert!(
            app.presets
                .label(&app.current.as_ref().unwrap().id, &app.spec)
                .unwrap()
                .contains("나의 색감")
        );
        assert!(app.presets.preferences.recent.is_empty());
        assert_eq!(app.presets.users.preferences.recent[0].strength, 100);
        let recent = app.presets.users.preferences.recent.clone();
        app.handle(Action::Undo);
        assert_eq!(app.spec, base);
        app.handle(Action::Redo);
        assert_eq!(app.spec, source);
        app.handle(Action::Undo);
        assert_eq!(app.spec, base);
        app.handle(Action::Presets);
        app.presets.draft.as_mut().unwrap().user = Some(definition.clone());
        app.handle(Action::PresetPrecision);
        assert_eq!(
            app.presets.precision.as_ref().unwrap().result().unwrap(),
            source
        );
        assert_eq!(app.spec, base);
        app.handle(Action::PrecisionApply);
        assert_eq!(app.spec, source);
        app.handle(Action::Undo);
        assert_eq!(app.spec, base);
        app.handle(Action::Redo);
        assert_eq!(app.spec, source);
        app.save(crate::AfterSave::None);
        wait(&mut app);
        app.handle(Action::UserPreset(Change::Delete(definition.id)));
        wait(&mut app);
        assert!(app.presets.users.definitions.is_empty());
        let photo = Catalog::open(&db)
            .unwrap()
            .load(&app.current.as_ref().unwrap().id)
            .unwrap();
        assert_eq!(photo.spec, source);
        app.handle(Action::Presets);
        app.presets.draft.as_mut().unwrap().user = Some(definition);
        app.handle(Action::PresetApply);
        assert!(app.status_is_error);
        assert_eq!(app.spec, source);
        assert_eq!(app.presets.users.preferences.recent, recent);
    }

    /// 정의로 만든 일괄 스냅숏은 일부 revision 충돌을 보존하고 성공 항목만 되돌린다.
    #[test]
    fn user_definition_batch_partial_failure_and_undo() {
        use crate::user_presets::{Change, Definition};
        let (dir, db, mut app) = fixture();
        let raw = dir.path().join("second.ARW");
        std::fs::write(&raw, b"second").unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        let second = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let second = catalog
            .initialize_state(
                &second.id,
                &EditSpec::neutral(),
                &Selection::default(),
                None,
                None,
            )
            .unwrap();
        let mut target = EditSpec::neutral();
        target.set_exposure_ev(0.8);
        app.handle(Action::UserPreset(Change::Add(Definition::capture(
            "batch".into(),
            [true; 3],
            &target,
        ))));
        wait(&mut app);
        app.grid.photos = vec![app.current.clone().unwrap(), second.clone()];
        app.grid.selected = app.grid.photos.iter().map(|p| p.id.clone()).collect();
        let mut changed = second.spec;
        changed.set_exposure_ev(-0.5);
        catalog
            .save(&second.id, second.revision, &changed, &second.selection)
            .unwrap();
        let base = app.spec;
        app.handle(Action::Presets);
        app.presets.draft.as_mut().unwrap().user = Some(app.presets.users.definitions[0].clone());
        app.handle(Action::PresetBatch);
        wait(&mut app);
        assert!(app.status_is_error, "partial conflict must be reported");
        assert_eq!(app.spec, target);
        assert_eq!(catalog.load(&second.id).unwrap().spec, changed);
        assert_eq!(app.batch_undo.len(), 1);
        assert!(app.presets.users.active_batch.is_none());
        assert_eq!(app.presets.users.preferences.recent[0].strength, 100);
        assert!(app.presets.preferences.recent.is_empty());
        app.handle(Action::UndoBatch);
        wait(&mut app);
        assert_eq!(app.spec, base);
        assert_eq!(catalog.load(&second.id).unwrap().spec, changed);
    }

    /// 사용자 탭과 후보/적용 고정 영역은 최소 창·세 배율에서 실제 포인터로 선택된다.
    #[test]
    fn user_definition_small_window_pointer() {
        use crate::user_presets::Definition;
        for scale in [1.0, 1.5, 2.0] {
            let (_dir, _db, mut app) = fixture();
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.set_pixels_per_point(scale);
            app.presets.users.definitions = vec![Definition::capture(
                "My preset".into(),
                [true; 3],
                &EditSpec::neutral(),
            )];
            app.handle(Action::Presets);
            let mut output = ctx.run(input(None), |ctx| {
                draw_panel(&mut app.presets, ctx);
            });
            for label in ["사용자", "My preset"] {
                let pos = position(&output, label);
                assert!(pos.y < 568.0);
                for pressed in [true, false] {
                    output = ctx.run(input(Some((pos, pressed))), |ctx| {
                        draw_panel(&mut app.presets, ctx);
                    });
                }
            }
            assert!(app.presets.draft.as_ref().unwrap().user.is_some());
            for label in ["적용", "취소", "강도 %", "선택 2장에 적용"] {
                assert!(position(&output, label).y < 568.0);
            }
            let pos = position(&output, "적용");
            let mut action = Action::None;
            for pressed in [true, false] {
                let _ = ctx.run(input(Some((pos, pressed))), |ctx| {
                    action = draw_panel(&mut app.presets, ctx);
                });
            }
            assert!(matches!(action, Action::PresetApply));
        }
    }

    /// 비동기 저장/일괄 결과의 완료만 제한 시간까지 기다린다.
    fn wait(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.busy && Instant::now() < deadline {
            app.poll_worker();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!app.busy, "{}", app.status);
    }

    /// 선택을 미리보기로 바꾸며 실제 명세는 건드리지 않는다.
    fn choose(app: &mut App, choice: usize, strength: u8) {
        let draft = app.presets.draft.as_mut().unwrap();
        draft.choice = Some(choice);
        draft.strength = strength;
        app.handle(Action::PresetPreview);
    }

    /// 곡선 입력·취소·실패·한 번의 undo/redo·해제와 실제 저장 재개는 전체 명세를 보존한다.
    #[test]
    fn curve_edit_lifecycle_and_restart() {
        let (_dir, db, mut app) = fixture();
        let base = app.spec;
        app.handle(Action::Precision);
        let edit = app.presets.precision.as_mut().unwrap();
        edit.curve.enabled = true;
        edit.curve.values[16][0] = "33000".into();
        let expected = edit.result().unwrap();
        assert_eq!(app.spec, base);
        app.handle(Action::PrecisionClose);
        assert_eq!(app.spec, base);
        app.handle(Action::Precision);
        let edit = app.presets.precision.as_mut().unwrap();
        edit.curve.enabled = true;
        edit.curve.values[16][0] = "0".into();
        app.handle(Action::PrecisionApply);
        assert_eq!(app.spec, base);
        assert!(app.presets.precision.as_ref().unwrap().error.is_some());
        app.presets.precision.as_mut().unwrap().curve.values[16][0] = "33000".into();
        app.handle(Action::PrecisionApply);
        assert_eq!(app.spec, expected);
        app.handle(Action::Undo);
        assert_eq!(app.spec, base);
        app.handle(Action::Redo);
        assert_eq!(app.spec, expected);
        app.save(crate::AfterSave::None);
        wait(&mut app);
        let photo = Catalog::open(&db)
            .unwrap()
            .load(&app.current.as_ref().unwrap().id)
            .unwrap();
        assert_eq!(photo.spec, expected);
        let report = app
            .presets
            .report(&photo, &app.environment, &app.export_options);
        assert!(report.contains("| 16/32 | 33000 | 32768 | 32768 |"));
        assert_eq!(
            photo_core::xmp::from_xmp(&photo_core::xmp::to_xmp(&photo.spec)).unwrap(),
            expected
        );
        app.handle(Action::Precision);
        app.presets.precision.as_mut().unwrap().curve.enabled = false;
        app.handle(Action::PrecisionApply);
        assert_eq!(app.spec, base);
        app.handle(Action::Undo);
        assert_eq!(app.spec, expected);
        app.handle(Action::Redo);
        app.save(crate::AfterSave::None);
        wait(&mut app);
        assert_eq!(
            Catalog::open(&db).unwrap().load(&photo.id).unwrap().spec,
            base
        );
        assert_eq!(std::fs::read(photo.path).unwrap(), b"raw fixture");
        app.handle(Action::Precision);
        app.presets.precision.as_mut().unwrap().curve.enabled = true;
        app.spec.set_exposure_ev(0.5);
        let newer = app.spec;
        app.handle(Action::PrecisionApply);
        assert_eq!(app.spec, newer);
        assert!(app.presets.precision.as_ref().unwrap().error.is_some());
    }

    /// 후보 왕복/강도/전후 비교는 정본과 이력을 바꾸지 않으며 확정은 한 번 되돌린다.
    #[test]
    fn preview_is_transient_and_apply_is_one_undo() {
        let (_dir, _db, mut app) = fixture();
        app.spec.set_exposure_ev(0.75);
        app.spec.set_wb(-0.2, 0.1);
        let base = app.spec;
        app.handle(Action::Presets);
        choose(&mut app, 3, 65);
        let target = app.display_spec();
        assert!(app.presets.preferences.recent.is_empty());
        assert_ne!(target, base);
        choose(&mut app, 4, 100);
        choose(&mut app, 3, 65);
        assert_eq!(app.display_spec(), target);
        assert_eq!(app.spec, base);
        assert_eq!(app.pending_edit().unwrap().spec, base);
        app.presets.draft.as_mut().unwrap().before = true;
        assert_eq!(app.display_spec(), base);
        app.handle(Action::PresetApply);
        assert_eq!(app.spec, target);
        assert_eq!(app.presets.preferences.recent[0].strength, 65);
        app.handle(Action::Undo);
        assert_eq!(app.spec, base);
        app.handle(Action::Redo);
        assert_eq!(app.spec, target);
        app.handle(Action::Presets);
        choose(&mut app, 0, 100);
        app.handle(Action::PresetCancel);
        assert_eq!(app.display_spec(), target);
        app.handle(Action::Presets);
        choose(&mut app, 0, 0);
        assert_eq!(app.display_spec(), target);
    }

    /// 미적용 후보를 저장/종료할 때는 기존 수동 편집만 커밋한다.
    #[test]
    fn save_and_close_discard_preview_without_losing_manual_base() {
        let (_dir, db, mut app) = fixture();
        app.spec.set_wb(0.2, 0.1);
        let base = app.spec;
        app.handle(Action::Presets);
        choose(&mut app, 4, 100);
        app.save(crate::AfterSave::Close);
        wait(&mut app);
        assert!(app.close_ready);
        assert!(app.presets.draft.is_none());
        assert_eq!(
            Catalog::open(&db)
                .unwrap()
                .load(&app.current.as_ref().unwrap().id)
                .unwrap()
                .spec,
            base
        );
    }

    /// 오래된 기준은 화면/확정에 쓰지 않고 정밀 입력은 원자 검증·정확 왕복한다.
    #[test]
    fn stale_draft_and_invalid_precision_preserve_edit() {
        let (_dir, _db, mut app) = fixture();
        app.handle(Action::Presets);
        choose(&mut app, 3, 100);
        app.spec.set_exposure_ev(0.5);
        let base = app.spec;
        assert_eq!(app.display_spec(), base);
        app.handle(Action::PresetApply);
        assert_eq!(app.spec, base);
        assert!(app.status_is_error);
        let expected = BUILT_INS[3].apply(&base, 37).unwrap();
        app.handle(Action::Precision);
        app.presets.precision.as_mut().unwrap().values = Field::all()
            .map(|f| f.value(&expected).unwrap().to_string())
            .collect();
        app.presets.precision.as_mut().unwrap().values[9] = "NaN".into();
        app.handle(Action::PrecisionApply);
        assert_eq!(app.spec, base);
        assert!(app.presets.precision.as_ref().unwrap().error.is_some());
        app.presets.precision.as_mut().unwrap().values[9] = expected.adjustments()[2].to_string();
        app.handle(Action::PrecisionApply);
        assert_eq!(app.spec, expected);
        app.handle(Action::Undo);
        assert_eq!(app.spec, base);
        app.handle(Action::Redo);
        assert_eq!(app.spec, expected);
    }

    /// 사진별 영속 값은 정의 lookup 없이 DB/XMP/정밀 문자열에서 동일하게 복원한다.
    #[test]
    fn frozen_values_survive_catalog_restart_and_manual_replay() {
        let (_dir, db, app) = fixture();
        let mut photo = app.current.unwrap();
        for preset in BUILT_INS {
            for strength in [0, 33, 100] {
                let spec = preset.apply(&EditSpec::neutral(), strength).unwrap();
                photo.revision = Catalog::open(&db)
                    .unwrap()
                    .save(&photo.id, photo.revision, &spec, &photo.selection)
                    .unwrap();
                let restored = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
                assert_eq!(restored.spec, spec);
                let xmp = photo_core::xmp::to_xmp(&spec);
                assert_eq!(photo_core::xmp::from_xmp(&xmp).unwrap(), spec);
                let numbers: Vec<_> = Field::all()
                    .map(|f| f.value(&spec).unwrap().to_string().parse::<f32>().unwrap())
                    .collect();
                assert_eq!(
                    preset::from_values(&EditSpec::neutral(), &numbers).unwrap(),
                    spec
                );
            }
        }
    }

    /// 일괄 적용은 현재 미저장 기준을 먼저 저장하고 각 사진의 제외 필드/선별을 유지한다.
    #[test]
    fn batch_preserves_each_base_and_undo_respects_revision() {
        let (dir, db, mut app) = fixture();
        app.poll_worker();
        let raw = dir.path().join("second.ARW");
        std::fs::write(&raw, b"second raw").unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        let second = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(-0.5);
        spec.set_wb(0.4, 0.2);
        let mut curve = crate::curve_editor::CurveEditor::new(None);
        curve.enabled = true;
        curve.values[16][1] = "33000".into();
        spec.set_camera_look(curve.result().unwrap());
        let second = catalog
            .initialize_state(
                &second.id,
                &spec,
                &Selection {
                    rating: 4,
                    ..Default::default()
                },
                None,
                None,
            )
            .unwrap();
        app.grid.photos = vec![app.current.clone().unwrap(), second.clone()];
        app.grid.selected = app.grid.photos.iter().map(|p| p.id.clone()).collect();
        app.spec.set_wb(-0.3, 0.2);
        let first_base = app.spec;
        app.handle(Action::Presets);
        choose(&mut app, 3, 50);
        app.handle(Action::PresetBatch);
        wait(&mut app);
        assert!(!app.status_is_error, "{}", app.status);
        assert_eq!(app.presets.preferences.recent[0].strength, 50);
        assert_eq!(app.spec, BUILT_INS[3].apply(&first_base, 50).unwrap());
        let newer = catalog.load(&second.id).unwrap();
        assert_eq!(newer.spec, BUILT_INS[3].apply(&spec, 50).unwrap());
        assert_eq!(newer.selection, second.selection);
        let mut later = newer.spec;
        later.set_exposure_ev(1.0);
        catalog
            .save(&newer.id, newer.revision, &later, &newer.selection)
            .unwrap();
        app.handle(Action::UndoBatch);
        wait(&mut app);
        assert!(app.status_is_error);
        assert_eq!(app.spec, first_base);
        assert_eq!(catalog.load(&second.id).unwrap().spec, later);
    }

    /// 그룹 복사의 실제 worker 저장과 일괄 취소는 대상의 장면별 곡선을 유지한다.
    #[test]
    fn group_batch_preserves_target_curve() {
        let (_dir, db, mut app) = fixture();
        app.poll_worker();
        let mut curve = crate::curve_editor::CurveEditor::new(None);
        curve.enabled = true;
        app.spec.set_camera_look(curve.result().unwrap());
        let target = app.spec;
        let mut source = EditSpec::neutral();
        source.set_exposure_ev(0.7);
        app.clipboard = Some(source);
        app.grid
            .selected
            .insert(app.current.as_ref().unwrap().id.clone());
        app.handle(Action::PasteBatch);
        wait(&mut app);
        assert!(!app.status_is_error, "{}", app.status);
        assert_eq!(app.spec.camera_look(), target.camera_look());
        assert_eq!(app.spec.exposure_ev(), 0.7);
        assert_eq!(
            Catalog::open(&db)
                .unwrap()
                .load(&app.current.as_ref().unwrap().id)
                .unwrap()
                .spec,
            app.spec
        );
        app.handle(Action::UndoBatch);
        wait(&mut app);
        assert_eq!(app.spec, target);
    }

    /// 재현 기록은 RAW 해시·정밀 값·최종 XMP를 보존하고 덮어쓰기/충돌/취소를 거부한다.
    #[test]
    fn reproduction_is_verified_atomic_and_self_contained() {
        let (dir, db, mut app) = fixture();
        app.handle(Action::Presets);
        choose(&mut app, 2, 37);
        app.handle(Action::PresetApply);
        app.save(crate::AfterSave::None);
        wait(&mut app);
        let photo = app.current.clone().unwrap();
        let report = app.presets.report(&photo, "GPU: test", &Default::default());
        assert!(report.contains("studio.calm"));
        assert!(report.contains("revision 1"));
        assert!(report.contains(&photo_core::xmp::to_xmp(&photo.spec)));
        let mut catalog = Catalog::open(&db).unwrap();
        let path = dir.path().join("report.md");
        let stop = AtomicBool::new(false);
        library::save_reproduction(&mut catalog, &photo, &path, &report, &stop).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("원본 SHA-256:"));
        assert!(library::save_reproduction(&mut catalog, &photo, &path, "replace", &stop).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let absent = dir.path().join("absent.md");
        assert!(
            library::save_reproduction(
                &mut catalog,
                &photo,
                &absent,
                &report,
                &AtomicBool::new(true)
            )
            .is_err()
        );
        assert!(!absent.exists());
        let mut newer = photo.spec;
        newer.set_exposure_ev(1.0);
        catalog
            .save(&photo.id, photo.revision, &newer, &photo.selection)
            .unwrap();
        assert!(library::save_reproduction(&mut catalog, &photo, &absent, &report, &stop).is_err());
        assert!(!absent.exists());
    }

    /// 화면에서 그려진 문구의 중심점을 찾아 실제 포인터 이벤트의 대상으로 삼는다.
    fn position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                    assert!(
                        s.clip_rect
                            .contains_rect(egui::Rect::from_min_size(t.pos, t.galley.size())),
                        "잘린 버튼: {label}"
                    );
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("보이지 않는 버튼: {label}"))
    }

    /// 최소 창 입력과 버튼 누름/해제를 생성한다.
    fn input(click: Option<(egui::Pos2, bool)>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events: click
                .map(|(pos, pressed)| {
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: Default::default(),
                        },
                    ]
                })
                .unwrap_or_default(),
            ..Default::default()
        }
    }

    /// 실제 공통 상단/하단 패널을 먼저 배치해 최소 창의 남은 높이에서 후보를 검사한다.
    fn draw_panel(state: &mut State, ctx: &egui::Context) -> Action {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("preset-panel-open"), true));
        crate::ui(
            ctx,
            &mut EditSpec::neutral(),
            &mut String::new(),
            None,
            "저장됨",
            false,
            &mut 0,
            false,
            true,
            &mut Selection::default(),
            None,
        );
        state.panel(ctx, 2, false)
    }

    /// 최소 창 세 배율의 이동 검토에서 실행/취소를 실제 포인터로 누르고 충돌은 차단한다.
    #[test]
    fn preset_transfer_review_controls_at_small_window_scales() {
        for scale in [1.0, 1.5, 2.0] {
            for importing in [false, true] {
                let (_dir, _db, mut app) = fixture();
                let ctx = egui::Context::default();
                theme::install(&ctx);
                ctx.set_pixels_per_point(scale);
                app.handle(Action::Presets);
                let definitions = vec![crate::user_presets::Definition::capture(
                    "검토할 정의".into(),
                    [true; 3],
                    &app.spec,
                )];
                app.presets.users.transfer = Some(if importing {
                    crate::preset_transfer::Review::import(
                        crate::preset_transfer::Package::from_definitions(&definitions),
                    )
                } else {
                    crate::preset_transfer::Review::export(&definitions)
                });
                let mut output = ctx.run(input(None), |ctx| {
                    draw_panel(&mut app.presets, ctx);
                });
                for _ in 0..5 {
                    output = ctx.run(input(None), |ctx| {
                        draw_panel(&mut app.presets, ctx);
                    });
                }
                let label = if importing {
                    "선택을 한 번에 추가"
                } else {
                    "새 파일로 내보내기…"
                };
                let submit = position(&output, label);
                position(&output, "정의 이동 취소");
                let _ = ctx.run(input(Some((submit, true))), |ctx| {
                    draw_panel(&mut app.presets, ctx);
                });
                let mut action = Action::None;
                let output = ctx.run(input(Some((submit, false))), |ctx| {
                    action = draw_panel(&mut app.presets, ctx);
                });
                assert!(matches!(action, Action::TransferUserPresets(_)));
                if importing {
                    app.presets.users.definitions = definitions;
                    for _ in 0..3 {
                        let _ = ctx.run(input(None), |ctx| {
                            draw_panel(&mut app.presets, ctx);
                        });
                    }
                    let _ = ctx.run(input(Some((submit, true))), |ctx| {
                        draw_panel(&mut app.presets, ctx);
                    });
                    let _ = ctx.run(input(Some((submit, false))), |ctx| {
                        action = draw_panel(&mut app.presets, ctx);
                    });
                    assert!(matches!(action, Action::None));
                }
                let output = if importing {
                    ctx.run(input(None), |ctx| {
                        draw_panel(&mut app.presets, ctx);
                    })
                } else {
                    output
                };
                let cancel = position(&output, "정의 이동 취소");
                let _ = ctx.run(input(Some((cancel, true))), |ctx| {
                    draw_panel(&mut app.presets, ctx);
                });
                let _ = ctx.run(input(Some((cancel, false))), |ctx| {
                    action = draw_panel(&mut app.presets, ctx);
                });
                assert!(matches!(action, Action::CancelUserTransfer));
            }
        }
    }

    /// 최소 창에서 여섯 후보와 확정/취소·정밀 반영은 실제 클릭으로 도달한다.
    #[test]
    fn candidate_and_precision_footers_are_reachable_by_pointer() {
        let (_dir, _db, mut app) = fixture();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        app.handle(Action::Presets);
        for candidate in BUILT_INS {
            let mut output = ctx.run(input(None), |ctx| {
                draw_panel(&mut app.presets, ctx);
            });
            let pos = position(&output, candidate.name);
            for pressed in [true, false] {
                output = ctx.run(input(Some((pos, pressed))), |ctx| {
                    draw_panel(&mut app.presets, ctx);
                });
            }
            assert_eq!(
                BUILT_INS[app.presets.draft.as_ref().unwrap().choice.unwrap()].id,
                candidate.id
            );
            assert!(position(&output, "적용").y < 600.0);
            assert!(position(&output, "취소").y < 600.0);
            assert!(position(&output, "선택 2장에 적용").y < 568.0);
            assert!(position(&output, "강도 %").y < 568.0);
            assert!(position(&output, "적용 전 보기").y < 568.0);
        }
        let output = ctx.run(input(None), |ctx| {
            draw_panel(&mut app.presets, ctx);
        });
        let pos = position(&output, "적용");
        let mut action = Action::None;
        for pressed in [true, false] {
            let _ = ctx.run(input(Some((pos, pressed))), |ctx| {
                action = draw_panel(&mut app.presets, ctx);
            });
        }
        assert!(matches!(action, Action::PresetApply));
        app.handle(action.clone());
        app.handle(Action::Precision);
        for _ in 0..3 {
            let _ = ctx.run(input(None), |ctx| {
                app.presets.precision_ui(ctx, false);
            });
        }
        let output = ctx.run(input(None), |ctx| {
            app.presets.precision_ui(ctx, false);
        });
        assert!(position(&output, "재현 기록 저장…").y < 600.0);
        let pos = position(&output, "반영");
        for pressed in [true, false] {
            let _ = ctx.run(input(Some((pos, pressed))), |ctx| {
                action = app.presets.precision_ui(ctx, false);
            });
        }
        assert!(matches!(action, Action::PrecisionApply));
    }
    /// 전부 실패한 batch와 편집 오류는 최근 적용을 만들지 않고 다음 작업으로 출처를 누출하지 않는다.
    #[test]
    fn failed_batch_never_records_recent_or_leaks_to_next_batch() {
        let (_dir, _db, mut app) = fixture();
        app.presets.pending_batch = Some((2, 37));
        app.receive(library::Event::Batch {
            photos: vec![],
            failed: vec!["conflict".into()],
            undo: vec![],
        });
        assert!(app.presets.preferences.recent.is_empty());
        assert!(app.presets.pending_batch.is_none());
        app.presets.pending_batch = Some((2, 37));
        app.receive(library::Event::Error {
            message: "worker error".into(),
            operation: library::Operation::Edit,
        });
        app.receive(library::Event::Batch {
            photos: vec![app.current.clone().unwrap()],
            failed: vec![],
            undo: vec![],
        });
        assert!(app.presets.preferences.recent.is_empty());
    }

    /// 최근/즐겨찾기 선택은 기록된 강도로 후보만 바꾸고 취소 시 실제 보정은 유지한다.
    #[test]
    fn recent_and_favorites_use_real_pointer_without_committing() {
        let (_dir, _db, mut app) = fixture();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        app.presets.preferences.applied(3, 37);
        app.handle(Action::Presets);
        app.presets.tab = crate::preset_browser::Tab::Recent;
        let base = app.spec;
        for label in ["선명한 색감", "☆", "즐겨찾기"] {
            for _ in 0..3 {
                let _ = ctx.run(input(None), |ctx| {
                    draw_panel(&mut app.presets, ctx);
                });
            }
            let output = ctx.run(input(None), |ctx| {
                draw_panel(&mut app.presets, ctx);
            });
            let pos = position(&output, label);
            for pressed in [true, false] {
                let _ = ctx.run(input(Some((pos, pressed))), |ctx| {
                    draw_panel(&mut app.presets, ctx);
                });
            }
        }
        assert_eq!(app.presets.draft.as_ref().unwrap().strength, 37);
        assert_eq!(
            app.presets.preferences.favorites,
            vec![crate::preset_browser::Reference::of(3)]
        );
        assert_eq!(app.display_spec(), BUILT_INS[3].apply(&base, 37).unwrap());
        assert_eq!(app.spec, base);
        app.handle(Action::PresetCancel);
        assert_eq!(app.display_spec(), base);
    }
    /// 사용자 기록은 전부 실패·worker 오류·요청 실패 뒤 다음 일반 batch로 누출되지 않는다.
    #[test]
    fn user_recent_rejects_failed_batches_and_stale_definition() {
        let (_dir, _db, mut app) = fixture();
        let d = crate::user_presets::Definition::capture("test".into(), [true; 3], &app.spec);
        app.presets.users.active_batch = Some((d.clone(), 37));
        app.receive(library::Event::Batch {
            photos: vec![],
            failed: vec!["conflict".into()],
            undo: vec![],
        });
        assert!(app.presets.users.preferences.recent.is_empty());
        assert!(app.presets.users.active_batch.is_none());
        app.presets.users.active_batch = Some((d.clone(), 37));
        app.receive(library::Event::Error {
            message: "error".into(),
            operation: library::Operation::Edit,
        });
        app.receive(library::Event::Batch {
            photos: vec![app.current.clone().unwrap()],
            failed: vec![],
            undo: vec![],
        });
        assert!(app.presets.users.preferences.recent.is_empty());
        app.presets.users.pending_batch = Some((d.clone(), 37));
        app.user_preset_batch();
        assert!(app.status_is_error);
        assert!(app.presets.users.active_batch.is_none());
        app.presets.users.definitions = vec![d.clone()];
        app.presets.users.pending_batch = Some((d, 37));
        app.user_preset_batch();
        assert!(
            app.presets.users.active_batch.is_none(),
            "empty selection must not record"
        );
    }

    /// 64개 목록에서도 검색/빈 결과/해제와 최근 강도 선택·별표가 실제 포인터로 작동한다.
    #[test]
    fn user_search_recent_small_window_pointer() {
        for scale in [1.0, 1.5, 2.0] {
            let (_dir, _db, mut app) = fixture();
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.set_pixels_per_point(scale);
            app.presets.users.open = true;
            for id in 1..=64 {
                let mut d = crate::user_presets::Definition::capture(
                    format!("Preset {id:02}"),
                    [true; 3],
                    &app.spec,
                );
                d.id = id;
                app.presets.users.definitions.push(d);
            }
            app.presets
                .users
                .preferences
                .applied(&app.presets.users.definitions[63], 37);
            app.handle(Action::Presets);
            let base = app.spec;
            app.presets.users.search.text = "no match".into();
            for label in ["검색 해제", "최근 적용", "Preset 64", "☆", "즐겨찾기"] {
                for _ in 0..3 {
                    let _ = ctx.run(input(None), |ctx| {
                        draw_panel(&mut app.presets, ctx);
                    });
                }
                let output = ctx.run(input(None), |ctx| {
                    draw_panel(&mut app.presets, ctx);
                });
                let pos = position(&output, label);
                assert!(pos.y < 568.0);
                for pressed in [true, false] {
                    let _ = ctx.run(input(Some((pos, pressed))), |ctx| {
                        draw_panel(&mut app.presets, ctx);
                    });
                }
            }
            assert_eq!(app.presets.draft.as_ref().unwrap().strength, 37);
            assert_eq!(
                app.presets
                    .draft
                    .as_ref()
                    .unwrap()
                    .user
                    .as_ref()
                    .unwrap()
                    .id,
                64
            );
            assert_eq!(app.presets.users.preferences.favorites.len(), 1);
            assert_eq!(app.presets.users.preferences.recent.len(), 1);
            assert_eq!(app.spec, base);
            app.handle(Action::PresetCancel);
            assert_eq!(app.display_spec(), base);
        }
    }
}
