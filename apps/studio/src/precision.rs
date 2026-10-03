//! 정확한 숫자 묶음의 검토/복사·붙여넣기. 편집 정본은 명시적 ‘반영’에서만 바뀐다.
use crate::{Action, diagnostics, theme};
use photo_catalog::PhotoId;
use photo_core::{
    edit::EditSpec,
    preset::{self, Field},
};
use serde::{Deserialize, Serialize};

const MAX_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    All,
    Tone,
    Wb,
    Hsl,
    Crop,
    Curve,
    Lens,
    Denoise,
    Sharpen,
}
impl Group {
    /// 보기 그룹은 44개 값의 일부를 숨길 뿐 전체 원자 반영의 범위를 바꾸지 않는다.
    pub fn contains(self, index: usize) -> bool {
        match self {
            Self::All => true,
            Self::Curve => false,
            Self::Tone => index < 7,
            Self::Wb => (7..9).contains(&index),
            Self::Crop => (9..14).contains(&index),
            Self::Hsl => (14..32).contains(&index),
            Self::Lens => (32..38).contains(&index),
            Self::Sharpen => (41..44).contains(&index),
            Self::Denoise => (38..41).contains(&index),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    format: String,
    version: u32,
    engine: String,
    photo_id: String,
    #[serde(deserialize_with = "required_curve")]
    camera_curve: Option<Vec<[u16; 3]>>,
    values: Vec<f32>,
    #[serde(default)]
    color_edit: Vec<f32>,
    #[serde(default)]
    masks: Vec<f32>,
}

/// 곡선 필드 누락을 null(해제)로 오인하지 않고 명시적 필드를 요구한다.
fn required_curve<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<[u16; 3]>>, D::Error> {
    Option::<Vec<[u16; 3]>>::deserialize(deserializer)
}

pub struct Precision {
    pub(crate) replay: Option<crate::replay::Proof>,
    pub(crate) preview: bool,
    pub(crate) before: bool,
    pub(crate) reuse_output: bool,
    pub(crate) replay_note: Option<String>,
    pub(crate) id: PhotoId,
    pub(crate) base: EditSpec,
    pub(crate) color_edit: photo_core::color_edit::ColorEdit,
    pub(crate) masks: photo_core::masks::Masks,
    pub(crate) values: Vec<String>,
    pub(crate) curve: crate::curve_editor::CurveEditor,
    pub(crate) error: Option<String>,
    pub(crate) group: Group,
    pub(crate) changes_only: bool,
    pub(crate) paste: String,
    message: Option<String>,
}
impl Precision {
    /// 현재 사진과 곡선 기반을 고정하고 모든 숫자를 정확한 왕복 문자열로 연다.
    pub fn new(id: PhotoId, base: EditSpec) -> Self {
        Self {
            replay: None,
            preview: false,
            before: false,
            reuse_output: false,
            replay_note: None,
            id,
            base,
            color_edit: base.color_edit(),
            masks: base.masks(),
            curve: crate::curve_editor::CurveEditor::new(base.camera_look()),
            values: Field::all()
                .map(|f| f.value(&base).unwrap().to_string())
                .collect(),
            error: None,
            group: Group::All,
            changes_only: false,
            paste: String::new(),
            message: None,
        }
    }

    /// 숨겨진 그룹까지 포함해 전체 값을 원자 검증한다.
    pub fn result(&self) -> Result<EditSpec, &'static str> {
        let values = self
            .values
            .iter()
            .map(|s| {
                s.trim()
                    .parse::<f32>()
                    .map_err(|_| "숫자 입력을 확인하세요.")
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut spec = preset::from_values(&self.base, &values)?;
        spec.set_camera_look(self.curve.result()?);
        spec.set_color_edit(self.color_edit);
        spec.set_masks(self.masks);
        Ok(spec)
    }

    /// 원본을 확인한 초안만 임시 표시하며 잘못된 숫자/곡선은 고정 기준으로 복귀한다.
    pub fn visible(&self) -> EditSpec {
        if self.replay.is_some() && self.preview && !self.before {
            self.result().unwrap_or(self.base)
        } else {
            self.base
        }
    }

    /// 사진/엔진/곡선을 명시한 제한된 JSON 숫자 묶음을 만든다. 파일 해시 증명서는 아니다.
    pub fn copy(&self) -> Result<String, String> {
        let spec = self.result()?;
        serde_json::to_string_pretty(&Packet {
            format: "studio-precision".into(),
            // v8은 Basic 확장(52개 값)을 담는다. 확장이 없으면 이전 버전·44개 값 그대로다.
            version: if !spec.basic().is_identity() {
                8
            } else if !spec.masks().is_empty() {
                7
            } else if spec.color_edit().is_identity() {
                5
            } else {
                6
            },
            masks: if spec.masks().is_empty() {
                vec![]
            } else {
                spec.masks().values().to_vec()
            },
            color_edit: if spec.color_edit().is_identity() && spec.masks().is_empty() {
                vec![]
            } else {
                spec.color_edit().values().to_vec()
            },
            engine: diagnostics::version(),
            photo_id: self.id.as_str().into(),
            camera_curve: spec.camera_look().map(|c| c.samples().to_vec()),
            values: Field::all()
                .map(|f| f.value(&spec).unwrap())
                .take(if spec.basic().is_identity() {
                    44
                } else {
                    preset::FULL
                })
                .collect(),
        })
        .map_err(|e| e.to_string())
    }

    /// 출처·버전·곡선·숫자가 모두 유효할 때만 입력칸에 올린다. 실제 사진에는 아직 반영하지 않는다.
    pub fn review(&mut self) -> Result<(), String> {
        if self.paste.len() > MAX_BYTES {
            return Err("숫자 묶음이 16KiB를 넘습니다.".into());
        }
        let mut packet: Packet = serde_json::from_str(&self.paste)
            .map_err(|_| "‘입력값 복사’로 만든 숫자 묶음을 붙여넣으세요.".to_string())?;
        if packet.format != "studio-precision"
            || ![1, 2, 3, 4, 5, 6, 7, 8].contains(&packet.version)
            || packet.engine != diagnostics::version()
            || packet.values.len()
                != if packet.version >= 8 {
                    preset::FULL
                } else if packet.version >= 5 {
                    44
                } else if packet.version == 4 {
                    41
                } else if packet.version == 3 {
                    38
                } else {
                    32
                }
        {
            return Err("형식 또는 앱 버전이 다릅니다. 현재 실행본에서 다시 복사하세요.".into());
        }
        if packet.photo_id != self.id.as_str() {
            return Err(
                "다른 사진의 숫자 묶음입니다. 같은 카탈로그의 같은 사진에서 검토하세요.".into(),
            );
        }
        if packet.version == 1
            && packet.camera_curve != self.base.camera_look().map(|c| c.samples().to_vec())
        {
            return Err(
                "카메라 곡선 기반이 다릅니다. 기존 곡선을 유지하며 붙여넣기를 거부했습니다.".into(),
            );
        }
        let curve = match packet.camera_curve {
            None => None,
            Some(points) => {
                let samples = points
                    .try_into()
                    .map_err(|_| "곡선은 RGB 33점이어야 합니다.")?;
                Some(
                    photo_core::camera_look::CameraLook::new(samples)
                        .ok_or("곡선 끝점 또는 단조성이 잘못되었습니다.")?,
                )
            }
        };
        if packet.version < 3 {
            packet.values.extend(photo_core::lens::NEUTRAL);
        }
        if packet.version < 4 {
            packet.values.extend(photo_core::denoise::NEUTRAL);
        }
        if packet.version < 5 {
            packet.values.extend(photo_core::sharpen::NEUTRAL);
        }
        if packet.version < 8 {
            packet.values.extend([0.0; photo_core::basic::USED]);
        }
        let color_edit = if packet.version == 8 && packet.color_edit.is_empty() {
            Default::default()
        } else if packet.version >= 6 {
            photo_core::color_edit::ColorEdit::from_values(&packet.color_edit)
                .ok_or("색 편집 payload가 잘못되었습니다.")?
        } else {
            if !packet.color_edit.is_empty() {
                return Err("구버전 묶음에 새 색 편집이 있습니다.".into());
            }
            Default::default()
        };
        preset::from_values(&self.base, &packet.values)?;
        let masks = if packet.version == 8 && packet.masks.is_empty() {
            Default::default()
        } else if packet.version >= 7 {
            photo_core::masks::Masks::from_values(&packet.masks)
                .ok_or("마스크 payload가 잘못되었습니다.")?
        } else {
            if !packet.masks.is_empty() {
                return Err("구버전 묶음에 마스크가 있습니다.".into());
            }
            Default::default()
        };
        self.masks = masks;
        self.color_edit = color_edit;
        self.curve = crate::curve_editor::CurveEditor::new(curve);
        self.values = packet.values.iter().map(f32::to_string).collect();
        self.changes_only = true;
        self.group = Group::All;
        self.error = None;
        self.message = Some(
            "입력칸에서 차이를 검토한 뒤 ‘반영’을 누르세요. 사진은 아직 바뀌지 않았습니다.".into(),
        );
        Ok(())
    }

    /// 잘못된 입력도 변경 목록에 남겨 필터가 오류를 감추지 않게 한다.
    pub fn changed(&self, index: usize) -> bool {
        let original = Field::all().nth(index).unwrap().value(&self.base).unwrap();
        self.values[index].trim().parse::<f32>() != Ok(original)
    }

    /// 곡선 탭에서는 묶음 도구를 접어 그래프 공간을 확보하고 같은 검토 계약을 재사용한다.
    fn packet_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if ui.button("입력값 복사").clicked() {
            match self.copy() {
                Ok(text) => {
                    ctx.copy_text(text);
                    self.message = Some(
                        "숫자 묶음을 복사했습니다. 같은 사진에서 붙여넣어 검토할 수 있습니다."
                            .into(),
                    );
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            }
        }
        ui.collapsing("숫자 묶음 붙여넣기", |ui| {
            ui.label("복사한 묶음을 Ctrl+V로 붙여넣으세요. 검토 뒤 반영해야 사진이 바뀝니다.");
            if ui.button("입력 검토").clicked()
                && let Err(e) = self.review()
            {
                self.error = Some(e);
                self.message = None;
            }
            egui::ScrollArea::vertical()
                .id_salt("precision-paste-scroll")
                .max_height(96.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.paste)
                            .id(egui::Id::new("precision-paste"))
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .char_limit(MAX_BYTES),
                    );
                });
        });
    }

    /// 그룹/변경 값·정밀 입력·붙여넣기 검토를 스크롤하고 반영/닫기는 고정한다.
    pub fn ui(&mut self, ctx: &egui::Context, busy: bool) -> Action {
        let old = self.visible();
        let replay = self.replay.is_some();
        let mut action = Action::None;
        let mut contents = |ui: &mut egui::Ui| {
            ui.add_enabled_ui(!busy,|ui| {
                    if replay {
                        ui.heading("재현 검토");
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.preview, "사진 비교");
                            ui.add_enabled(self.preview, egui::Checkbox::new(&mut self.before, "적용 전 보기"));
                        });
                        ui.label(if self.preview && !self.before && self.result().is_ok() { "미반영 초안 · 숫자/곡선 수정 반영" } else { "현재 보정 · 검토 시작 시 기준" });
                        if let Err(error) = self.result() { crate::theme::error_text(ui, format!("{error} 현재 보정을 표시합니다.")); }
                    }
                    let scroll_height = if replay { (ui.available_height()-195.0).max(60.0) } else { (ctx.content_rect().height()-225.0).max(100.0) };
                    egui::ScrollArea::vertical().id_salt("precision-values").max_height(scroll_height).show(ui,|ui| {
                        if let Some(note) = &self.replay_note {ui.collapsing("원본 확인 완료 · 출력 조건 확인", |ui| {ui.label(note);});}
                        ui.label("보기와 관계없이 모든 입력값을 함께 반영합니다.");
                        ui.horizontal_wrapped(|ui| {
                            for (group,label) in [(Group::All,"전체"),(Group::Tone,"노출·톤"),(Group::Wb,"WB"),(Group::Hsl,"HSL"),(Group::Crop,"구도"),(Group::Lens,"렌즈"),(Group::Denoise,"노이즈"),(Group::Sharpen,"선명화"),(Group::Curve,"카메라 곡선")] {ui.selectable_value(&mut self.group,group,label);}
                        });
                        ui.checkbox(&mut self.changes_only,"변경 값만");
                        let count=(0..44).filter(|i|self.changed(*i)).count();ui.label(format!("변경 {count}개 · 기준 → 입력값"));
                        let curve_changed = self.curve.result().map(|c|c != self.base.camera_look()).unwrap_or(true);
                        if curve_changed { ui.colored_label(theme::ACCENT,"카메라 곡선 변경 포함 · ‘카메라 곡선’에서 점과 해제를 확인하세요."); }
                        let mut color_spec = self.base;
                        color_spec.set_color_edit(self.color_edit);
                        crate::color_editor::ui(ui, &mut color_spec);
                        self.color_edit = color_spec.color_edit();
                        color_spec.set_masks(self.masks);
                        crate::mask_editor::controls(ui,&mut color_spec,false);
                        self.masks=color_spec.masks();
                        ui.separator();
                        if replay || self.group == Group::Curve {
                            ui.collapsing("숫자 묶음 복사·검토", |ui| self.packet_ui(ui, ctx));
                        } else { self.packet_ui(ui, ctx); }
                        if self.group != Group::Curve { egui::Grid::new("precision-fields").show(ui,|ui| {
                            for (index,field) in Field::all().enumerate() {
                                if !self.group.contains(index) || (self.changes_only && !self.changed(index)) {continue;}
                                ui.push_id(index,|ui| {
                                    ui.label(field.label());
                                });
                                ui.weak(field.value(&self.base).unwrap().to_string());
                                ui.add_sized([150.0,28.0],crate::theme::field(egui::TextEdit::singleline(&mut self.values[index])).id_salt(("precision",index)).char_limit(64));
                                ui.end_row();
                            }
                        });
                        }
                        if self.group != Group::Curve && !(0..44).any(|i|self.group.contains(i) && (!self.changes_only || self.changed(i))) {ui.weak("이 보기에는 표시할 값이 없습니다. 그룹이나 ‘변경 값만’을 확인하세요.");}
                        if self.group == Group::All || self.group == Group::Curve {
                            self.curve.ui(ui, self.base.camera_look(), self.changes_only);
                        }
                        if let Some(message)=&self.message {ui.label(message);}
                    });
                    if let Some(error)=&self.error {ui.add(egui::Label::new(egui::RichText::new(error).color(theme::ERROR)).truncate()).on_hover_text(error);}
                    ui.separator();
                    if let Some(proof) = &self.replay {
                        ui.label(proof.record.output_label());
                        ui.checkbox(&mut self.reuse_output, "반영·저장 후 이 조건으로 출력 창 열기");
                    }
                    ui.horizontal(|ui| {
                        if theme::primary(ui,"반영",self.result().is_ok()).clicked() {action=Action::PrecisionApply;}
                        if crate::theme::button(ui, "닫기").clicked() {action=Action::PrecisionClose;}
                        if ui.button("재현 기록 저장…").clicked() {action=Action::Reproduction;}
                    });
                    ui.horizontal(|ui| {
                        if ui.button("재현 JSON 저장…").clicked() {action=Action::ReplayExport;}
                        if ui.button("재현 JSON 불러오기…").clicked() {action=Action::ReplayRead;}
                    });
                    ui.weak("재현 기록은 반영을 마친 현재 보정만 기록합니다.");
                });
        };
        if replay {
            egui::SidePanel::right("replay-review-panel")
                .exact_width(420.0)
                .resizable(false)
                .show(ctx, &mut contents);
        } else {
            crate::theme::dialog("정밀 값", crate::theme::DIALOG_M)
                .id(egui::Id::new("precision-dialog"))
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .default_width(crate::theme::DIALOG_M)
                .resizable(false)
                .collapsible(false)
                .show(ctx, &mut contents);
        }
        if matches!(action, Action::None) && old != self.visible() {
            action = Action::PrecisionPreview;
        }
        if !busy && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            action = Action::PrecisionClose;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_core::preset::BUILT_INS;

    /// 실제 카탈로그가 만든 ID를 사용하며 원본 파일 내용은 필요 없는 순수 입력 검사를 구성한다.
    fn fixture() -> (tempfile::TempDir, Precision) {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("raw.ARW");
        std::fs::write(&raw, b"raw").unwrap();
        let photo = photo_catalog::Catalog::open(&dir.path().join("db"))
            .unwrap()
            .register(&raw, &Default::default())
            .unwrap();
        (dir, Precision::new(photo.id, EditSpec::neutral()))
    }

    /// 6개 후보의 모든 강도 숫자를 한 번 복사/검토해도 최종 명세는 정확히 같다.
    #[test]
    fn packet_replays_exact_values_and_review_does_not_commit() {
        let (_dir, mut target) = fixture();
        for preset in BUILT_INS {
            for strength in [0, 33, 65, 100] {
                let expected = preset.apply(&target.base, strength).unwrap();
                let source = Precision::new(target.id.clone(), expected);
                target.paste = source.copy().unwrap();
                target.review().unwrap();
                assert_eq!(target.result().unwrap(), expected);
                assert_eq!(target.base, EditSpec::neutral());
            }
        }
    }

    /// Basic 확장이 있으면 v8·52개 값으로 복사하고, 없으면 이전 형식 그대로라 둘 다 정확히 되읽는다.
    #[test]
    fn basic_extension_packet_uses_v8_and_roundtrips() {
        use photo_core::basic::{Basic, Slot};
        let (_dir, mut target) = fixture();
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(0.4);
        let legacy: serde_json::Value =
            serde_json::from_str(&Precision::new(target.id.clone(), spec).copy().unwrap()).unwrap();
        assert_eq!(legacy["version"], 5);
        assert_eq!(legacy["values"].as_array().unwrap().len(), 44);
        let mut basic = Basic::default();
        basic.set(Slot::Blacks, -0.3);
        basic.set(Slot::Saturation, 0.2);
        spec.set_basic(basic);
        target.paste = Precision::new(target.id.clone(), spec).copy().unwrap();
        let packet: serde_json::Value = serde_json::from_str(&target.paste).unwrap();
        assert_eq!(packet["version"], 8);
        assert_eq!(packet["values"].as_array().unwrap().len(), preset::FULL);
        target.review().unwrap();
        assert_eq!(target.result().unwrap(), spec);
    }

    /// 사진/실행본/곡선/스키마/유한 숫자/범위 오류는 기존 입력 전체를 보존한다.
    #[test]
    fn invalid_or_foreign_packet_preserves_all_input() {
        let (_dir, mut target) = fixture();
        let original = target.values.clone();
        let good: serde_json::Value = serde_json::from_str(&target.copy().unwrap()).unwrap();
        for (key, value) in [
            ("photo_id", serde_json::json!("another")),
            ("engine", serde_json::json!("another engine")),
            ("version", serde_json::json!(99)),
            ("extra", serde_json::json!(true)),
            ("camera_curve", serde_json::json!([[0, 0, 0]])),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            target.paste = bad.to_string();
            assert!(target.review().is_err());
            assert_eq!(target.values, original);
        }
        for value in [
            serde_json::json!(1e300),
            serde_json::json!(10),
            serde_json::Value::Null,
        ] {
            let mut bad = good.clone();
            bad["values"][0] = value;
            target.paste = bad.to_string();
            assert!(target.review().is_err());
            assert_eq!(target.values, original);
        }
        target.paste = " ".repeat(MAX_BYTES + 1);
        assert!(target.review().is_err());
        target.values[0] = "NaN".into();
        assert!(target.copy().is_err());
        assert!(target.changed(0));
    }

    /// 그룹 합집합은 44개이며 숨겨진 잘못된 값도 반영/복사에서 거부한다.
    #[test]
    fn groups_and_difference_filter_never_drop_hidden_values() {
        let (_dir, mut target) = fixture();
        for i in 0..44 {
            assert_eq!(
                [
                    Group::Tone,
                    Group::Wb,
                    Group::Hsl,
                    Group::Crop,
                    Group::Lens,
                    Group::Sharpen,
                    Group::Denoise
                ]
                .iter()
                .filter(|g| g.contains(i))
                .count(),
                1
            );
        }
        target.group = Group::Wb;
        target.values[31] = "invalid".into();
        assert!(target.result().is_err());
        assert!(target.copy().is_err());
        target.values[31] = "0.12345679".into();
        assert!(target.result().is_ok());
        assert!(target.changed(31));
    }
}

#[cfg(test)]
mod input_tests {
    use super::*;

    /// 그려진 글자 중심으로 클릭하며 고정 footer가 클립되지 않는지 확인한다.
    fn position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                    assert!(
                        s.clip_rect
                            .contains_rect(egui::Rect::from_min_size(t.pos, t.galley.size())),
                        "{label} 잘림"
                    );
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{label} 없음"))
    }

    /// 최소 창에서 포인터 또는 OS 붙여넣기 이벤트를 전달한다.
    fn frame(
        ctx: &egui::Context,
        edit: &mut Precision,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                edit.ui(ctx, false);
            },
        )
    }

    /// 실제 포인터 누름/해제로 버튼을 실행하고 클립보드 출력을 반환한다.
    fn click(ctx: &egui::Context, edit: &mut Precision, label: &str) -> egui::FullOutput {
        let output = frame(ctx, edit, vec![]);
        let pos = position(&output, label);
        frame(
            ctx,
            edit,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        frame(
            ctx,
            edit,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ],
        )
    }

    /// 최소 창에서 곡선 선택/생성/해제와 실제 정수 입력을 실행하고 footer 접근을 보장한다.
    #[test]
    fn curve_pointer_keyboard_and_fixed_footer() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("raw");
        std::fs::write(&raw, b"raw").unwrap();
        let photo = photo_catalog::Catalog::open(&dir.path().join("db"))
            .unwrap()
            .register(&raw, &Default::default())
            .unwrap();
        let mut edit = Precision::new(photo.id, EditSpec::neutral());
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for _ in 0..3 {
            frame(&ctx, &mut edit, vec![]);
        }
        click(&ctx, &mut edit, "카메라 곡선");
        for _ in 0..3 {
            frame(&ctx, &mut edit, vec![]);
        }
        click(&ctx, &mut edit, "직선으로 입력");
        assert!(edit.result().unwrap().camera_look().is_some());
        click(&ctx, &mut edit, "B");
        // 사용자 입력칸의 ID로 포커스를 주고 Ctrl+A/Text로 기존 정수를 바꾼다.
        let output = frame(&ctx, &mut edit, vec![]);
        position(&output, "반영");
        position(&output, "닫기");
        position(&output, "재현 JSON 저장…");
        position(&output, "재현 JSON 불러오기…");
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("curve-input").with((1, 2))));
        frame(
            &ctx,
            &mut edit,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text("2000".into()),
            ],
        );
        assert_eq!(edit.curve.values[1][2], "2000");
        assert_eq!(edit.base, EditSpec::neutral());
        // 입력 포커스로 자동 스크롤된 뒤 그룹을 다시 열어 해제 컨트롤을 확인한다.
        edit.group = Group::Tone;
        frame(&ctx, &mut edit, vec![]);
        click(&ctx, &mut edit, "카메라 곡선");
        for _ in 0..3 {
            frame(&ctx, &mut edit, vec![]);
        }
        click(&ctx, &mut edit, "카메라 곡선 사용");
        assert_eq!(edit.result().unwrap(), EditSpec::neutral());
    }

    /// 복사 버튼은 정확한 묶음을 OS 출력으로 보내며 실제 Paste/검토는 아직 사진을 바꾸지 않는다.
    #[test]
    fn pointer_copy_paste_review_and_group_filter_keep_exact_values() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("raw");
        std::fs::write(&raw, b"raw").unwrap();
        let photo = photo_catalog::Catalog::open(&dir.path().join("db"))
            .unwrap()
            .register(&raw, &Default::default())
            .unwrap();
        let mut edit = Precision::new(photo.id, EditSpec::neutral());
        edit.values[0] = "0.12345679".into();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for _ in 0..3 {
            frame(&ctx, &mut edit, vec![]);
        }
        let copied = click(&ctx, &mut edit, "입력값 복사");
        let text = copied
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .expect("OS 클립보드 출력");
        edit.values[0] = "0".into();
        click(&ctx, &mut edit, "숫자 묶음 붙여넣기");
        // 붙여넣기 입력의 명시적 ID로 포커스를 주고 실제 OS Paste 이벤트를 보낸다.
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("precision-paste")));
        frame(&ctx, &mut edit, vec![egui::Event::Paste(text)]);
        assert!(!edit.paste.is_empty());
        for _ in 0..3 {
            frame(&ctx, &mut edit, vec![]);
        }
        click(&ctx, &mut edit, "입력 검토");
        assert_eq!(edit.result().unwrap().exposure_ev(), 0.12345679);
        assert_eq!(edit.base, EditSpec::neutral());
        click(&ctx, &mut edit, "WB");
        assert!(edit.group == Group::Wb);
        let output = frame(&ctx, &mut edit, vec![]);
        position(&output, "반영");
        position(&output, "닫기");
        position(&output, "재현 JSON 저장…");
        position(&output, "재현 JSON 불러오기…");
    }
}

#[cfg(test)]
mod curve_tests {
    use super::*;

    /// v2는 곡선 생성/해제를 초안으로 검토하며 v1의 기반 일치 계약과 실패 보존도 지킨다.
    #[test]
    fn curve_packet_replay_legacy_and_atomic_failure() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("raw");
        std::fs::write(&raw, b"raw").unwrap();
        let photo = photo_catalog::Catalog::open(&dir.path().join("db"))
            .unwrap()
            .register(&raw, &Default::default())
            .unwrap();
        let mut source = Precision::new(photo.id.clone(), EditSpec::neutral());
        source.curve.enabled = true;
        source.curve.values[16][0] = "33000".into();
        source.values[0] = "0.12345679".into();
        let expected = source.result().unwrap();
        let mut target = Precision::new(photo.id.clone(), EditSpec::neutral());
        target.paste = source.copy().unwrap();
        target.review().unwrap();
        assert_eq!(target.result().unwrap(), expected);
        assert_eq!(target.base, EditSpec::neutral());
        let good: serde_json::Value = serde_json::from_str(&target.paste).unwrap();
        let mut legacy = good.clone();
        legacy["version"] = serde_json::json!(1);
        legacy["values"].as_array_mut().unwrap().truncate(32);
        target.paste = legacy.to_string();
        assert!(target.review().is_err());
        let mut based = Precision::new(photo.id.clone(), expected);
        based.paste = legacy.to_string();
        based.review().unwrap();
        assert_eq!(based.result().unwrap(), expected);
        for (index, channel, value) in [(0, 0, 1), (32, 2, 65534), (16, 1, 0), (10, 2, 65536)] {
            let mut bad = good.clone();
            bad["camera_curve"][index][channel] = serde_json::json!(value);
            target.paste = bad.to_string();
            assert!(target.review().is_err());
            assert_eq!(target.result().unwrap(), expected);
        }
        let mut missing = good.clone();
        missing.as_object_mut().unwrap().remove("camera_curve");
        target.paste = missing.to_string();
        assert!(target.review().is_err());
        assert_eq!(target.result().unwrap(), expected);
        target.curve.enabled = false;
        based.paste = target.copy().unwrap();
        based.review().unwrap();
        assert!(based.result().unwrap().camera_look().is_none());
        assert_eq!(based.base, expected);
        based.curve.enabled = true;
        based.curve.values[1][2] = "invalid".into();
        based.group = Group::Tone;
        assert!(based.result().is_err());
        assert!(based.copy().is_err());
    }
}
