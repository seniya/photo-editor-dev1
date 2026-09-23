//! 카탈로그별 사용자 보정 정의. 파일 수명과 사진의 최종 편집 수명을 분리한다.
use photo_core::{
    edit::EditSpec,
    preset::{self, Field},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub id: u64,
    pub revision: u32,
    pub name: String,
    pub groups: [bool; 3],
    pub values: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_edit: Option<Vec<f32>>,
    /// 명시적으로 선택한 원본 정규화 마스크. None이면 대상 마스크 보존.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masks: Option<Vec<f32>>,
}
impl Definition {
    /// 공개 필드 중 명암/WB/HSL만 선택하고 구도와 곡선은 항상 제외한다.
    pub(crate) fn includes(&self, index: usize) -> bool {
        match index {
            0..=6 => self.groups[0],
            7..=8 => self.groups[1],
            14..=31 => self.groups[2],
            _ => false,
        }
    }

    /// 선택 그룹의 목표값만 캡처한다. 제외 그룹은 파일에도 보관하지 않는다.
    pub fn capture(name: String, groups: [bool; 3], spec: &EditSpec) -> Self {
        let mut definition = Self {
            id: 1,
            revision: 1,
            name: name.trim().into(),
            groups,
            color_edit: (groups[2] && !spec.color_edit().is_identity())
                .then(|| spec.color_edit().values().to_vec()),
            values: vec![],
            masks: None,
        };
        definition.values = Field::all()
            .enumerate()
            .filter(|(i, _)| definition.includes(*i))
            .map(|(_, field)| field.value(spec).unwrap())
            .collect();
        definition
    }

    /// 목표 전체를 먼저 검증하고 기준과 비누적 보간한다. 제외 값은 대상 사진 것을 보존한다.
    pub fn apply(&self, base: &EditSpec, strength: u8) -> Result<EditSpec, String> {
        if strength > 100 || (!self.groups.iter().any(|v| *v) && self.masks.is_none()) {
            return Err("보정 그룹과 0~100% 강도를 확인하세요.".into());
        }
        let original: Vec<_> = Field::all().map(|f| f.value(base).unwrap()).collect();
        let mut target = original.clone();
        let mut stored = self.values.iter();
        for (i, value) in target.iter_mut().enumerate() {
            if self.includes(i) {
                *value = *stored.next().ok_or("보정 값이 부족합니다.")?;
            }
        }
        if stored.next().is_some() {
            return Err("보정 값이 너무 많습니다.".into());
        }
        preset::from_values(base, &target)?;
        for (value, original) in target.iter_mut().zip(original) {
            *value = match strength {
                0 => original,
                100 => *value,
                _ => original + f32::from(strength) / 100.0 * (*value - original),
            };
        }
        let mut result = preset::from_values(base, &target)?;
        if let Some(values) = &self.color_edit {
            if !self.groups[2] {
                return Err("색 그룹이 없는 새 색 편집입니다.".into());
            }
            let color = photo_core::color_edit::ColorEdit::from_values(values)
                .ok_or("색 편집 값이 잘못되었습니다.")?;
            result.set_color_edit(
                base.color_edit()
                    .blend(color, strength)
                    .ok_or("혼합 곡선이 8점을 넘습니다. 0% 또는 100% 강도를 사용하세요.")?,
            );
        }
        if let Some(values) = &self.masks {
            let mut masks = photo_core::masks::Masks::from_values(values)
                .ok_or("마스크 명세가 잘못되었습니다.")?;
            if strength > 0 {
                for mask in &mut masks.0 {
                    let mut values = mask.values();
                    values[3] *= f32::from(strength) / 100.;
                    *mask = photo_core::masks::Mask::from_values(&values)
                        .ok_or("마스크 강도가 잘못되었습니다.")?;
                }
                result.set_masks(masks);
            }
        }
        Ok(result)
    }

    /// 목록 메타데이터와 실제 목표값을 모두 검증한다.
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.id == 0
            || self.revision == 0
            || self.name.is_empty()
            || self.name.len() > 80
            || self.name.trim() != self.name
            || self.name.chars().any(char::is_control)
        {
            return Err(
                "이름은 공백 없이 시작/끝나는 1~80바이트이며 제어 문자를 포함할 수 없습니다."
                    .into(),
            );
        }
        self.apply(&EditSpec::neutral(), 100).map(|_| ())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    version: u32,
    catalog: PathBuf,
    next_id: u64,
    pub definitions: Vec<Definition>,
}
impl Collection {
    /// 알 수 없는 형식과 ID/이름 중복을 거부하며 손상된 항목만 조용히 삭제하지 않는다.
    fn validate(&self) -> Result<(), String> {
        if self.version
            != if self.definitions.iter().any(|d| d.masks.is_some()) {
                3
            } else if self.definitions.iter().any(|d| d.color_edit.is_some()) {
                2
            } else {
                1
            }
            || (self.version == 1 && self.definitions.iter().any(|d| d.color_edit.is_some()))
            || self.next_id == 0
            || self.definitions.len() > 64
        {
            return Err("사용자 사전 설정 버전 또는 64개 상한을 확인하세요.".into());
        }
        for (i, d) in self.definitions.iter().enumerate() {
            d.validate()?;
            if d.id >= self.next_id
                || self.definitions[..i]
                    .iter()
                    .any(|p| p.id == d.id || p.name.to_lowercase() == d.name.to_lowercase())
            {
                return Err("사전 설정 ID 또는 이름이 중복됩니다.".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub enum Change {
    Reload,
    Add(Definition),
    Import(Vec<Definition>),
    Rename(u64, String),
    Delete(u64),
}

pub struct Store {
    path: PathBuf,
    expected: Option<Vec<u8>>,
    state: Collection,
    writable: bool,
}
impl Store {
    /// worker가 직렬화한 현재 정의 정본을 이동 묶음용 JSON으로 반환한다.
    pub fn portable_bytes(&self) -> Result<Vec<u8>, String> {
        if !self.writable {
            return Err("읽지 못한 사용자 사전 설정 원문은 묶음에 넣지 않았습니다.".into());
        }
        self.state.validate()?;
        let bytes = serde_json::to_vec_pretty(&self.state).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("사전 설정 파일이 64KiB를 넘습니다.".into());
        }
        Ok(bytes)
    }

    /// 마스크를 포함한 정의가 참조하는 래스터 격자 주소. 파일을 읽지 못해 쓰기 금지
    /// 상태이면 참조를 알 수 없으므로 오류다(격자 정리가 이 오류로 멈춘다).
    pub fn raster_ids(
        &self,
    ) -> Result<std::collections::HashSet<photo_catalog::MaskRasterId>, String> {
        if !self.writable {
            return Err("사용자 사전 설정 파일을 읽지 못했습니다.".into());
        }
        let mut ids = std::collections::HashSet::new();
        for definition in &self.state.definitions {
            if let Some(values) = &definition.masks {
                let masks = photo_core::masks::Masks::from_values(values)
                    .ok_or("사전 설정의 마스크 값이 손상되었습니다.")?;
                ids.extend(
                    masks
                        .raster_ids()
                        .into_iter()
                        .flatten()
                        .map(photo_catalog::MaskRasterId),
                );
            }
        }
        Ok(ids)
    }

    /// worker가 이미 읽어 둔 정의와 검토 스냅숏이 일치하는지 저장 직전에 검사한다.
    pub fn contains(&self, definition: &Definition) -> bool {
        self.state.definitions.contains(definition)
    }

    /// 카탈로그마다 독립된 파일을 열고 실패한 원문은 쓰기 금지로 보존한다.
    pub fn open(catalog: &Path) -> (Self, Result<Collection, String>) {
        let catalog = fs::canonicalize(catalog).unwrap_or_else(|_| catalog.to_path_buf());
        let path = catalog.with_file_name(format!(
            "{}.presets.json",
            catalog.file_name().unwrap_or_default().to_string_lossy()
        ));
        let mut store = Self {
            path,
            expected: None,
            state: Collection {
                version: 1,
                catalog,
                next_id: 1,
                definitions: vec![],
            },
            writable: false,
        };
        let result = store.read().and_then(|bytes| {
            if let Some(bytes) = &bytes {
                let state: Collection = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
                state.validate()?;
                if state.catalog != store.state.catalog {
                    return Err("다른 카탈로그의 사전 설정입니다.".into());
                }
                store.state = state;
            }
            store.expected = bytes;
            store.writable = true;
            Ok(store.state.clone())
        });
        (store, result)
    }

    /// 파일 전체 크기를 제한하며 읽기 오류를 빈 목록으로 바꾸지 않는다.
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        match fs::File::open(&self.path) {
            Ok(file) => {
                let mut bytes = vec![];
                file.take(MAX_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() as u64 > MAX_BYTES {
                    return Err("사전 설정 파일이 64KiB를 넘습니다.".into());
                }
                Ok(Some(bytes))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    /// 명시적 변경만 잠금·기존 바이트 대조·원자 교체 후 메모리에 반영한다.
    pub fn change(&mut self, change: Change) -> Result<Collection, String> {
        if matches!(change, Change::Reload) {
            let (store, result) = Self::open(&self.state.catalog);
            *self = store;
            return result;
        }
        if !self.writable {
            return Err(
                "읽지 못한 사전 설정을 보존했습니다. 파일을 확인하고 목록을 다시 읽으세요.".into(),
            );
        }
        let mut state = self.state.clone();
        match change {
            Change::Import(definitions) => {
                if definitions.is_empty() || definitions.len() + state.definitions.len() > 64 {
                    return Err("가져올 정의는 기존 항목을 포함해 1~64개여야 합니다.".into());
                }
                for mut definition in definitions {
                    definition.id = state.next_id;
                    definition.revision = 1;
                    state.next_id = state.next_id.checked_add(1).ok_or("ID 상한입니다.")?;
                    state.definitions.push(definition);
                }
            }
            Change::Add(mut definition) => {
                definition.id = state.next_id;
                definition.revision = 1;
                state.next_id = state.next_id.checked_add(1).ok_or("ID 상한입니다.")?;
                state.definitions.push(definition);
            }
            Change::Rename(id, name) => {
                let definition = state
                    .definitions
                    .iter_mut()
                    .find(|d| d.id == id)
                    .ok_or("정의가 없습니다.")?;
                definition.name = name.trim().into();
                definition.revision = definition
                    .revision
                    .checked_add(1)
                    .ok_or("정의 버전 상한입니다.")?;
            }
            Change::Delete(id) => {
                if !state.definitions.iter().any(|d| d.id == id) {
                    return Err("정의가 없습니다.".into());
                }
                state.definitions.retain(|d| d.id != id);
            }
            Change::Reload => unreachable!(),
        }
        state.version = if state.definitions.iter().any(|d| d.masks.is_some()) {
            3
        } else if state.definitions.iter().any(|d| d.color_edit.is_some()) {
            2
        } else {
            1
        };
        state.validate()?;
        let bytes = serde_json::to_vec_pretty(&state).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("사전 설정 파일이 64KiB를 넘습니다.".into());
        }
        let lock_path = self.path.with_extension("json.lock");
        let lock = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
            .map_err(|e| format!("사전 설정 저장 잠금 실패: {e}"))?;
        let result = (|| {
            if self.read()? != self.expected {
                return Err(
                    "다른 실행이 변경한 사전 설정을 보존했습니다. 목록을 다시 읽으세요.".into(),
                );
            }
            let mut temp = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())
                .map_err(|e| e.to_string())?;
            temp.write_all(&bytes)
                .and_then(|()| temp.as_file().sync_all())
                .map_err(|e| e.to_string())?;
            temp.persist(&self.path).map_err(|e| e.to_string())?;
            self.expected = Some(bytes);
            self.state = state;
            Ok(self.state.clone())
        })();
        drop(lock);
        let _ = fs::remove_file(lock_path);
        result
    }
}

/// 이동 묶음의 정의를 검증하고 내부 카탈로그 결합을 새 DB로 바꾼다.
pub fn restore_portable(bytes: &[u8], catalog: &Path) -> Result<Vec<u8>, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("사전 설정 파일이 64KiB를 넘습니다.".into());
    }
    let mut state: Collection = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    state.validate()?;
    state.catalog = catalog.to_path_buf();
    serde_json::to_vec_pretty(&state).map_err(|error| error.to_string())
}

#[derive(Default)]
pub struct Browser {
    pub preferences: crate::user_preset_browser::Preferences,
    pub search: crate::user_preset_browser::Search,
    pub active_batch: Option<(Definition, u8)>,
    pub transfer: Option<crate::preset_transfer::Review>,
    pub definitions: Vec<Definition>,
    pub name: String,
    pub groups: [bool; 3],
    pub include_masks: bool,
    pub open: bool,
    pub delete: Option<u64>,
    pub error: Option<String>,
}
impl Browser {
    /// 저장 대상은 패널을 연 시점의 확정 보정이며 목록은 worker 성공 후에만 바꾼다.
    pub fn ui(&mut self, ui: &mut egui::Ui, draft: &mut crate::presets::Draft) -> crate::Action {
        use crate::Action;
        let mut action = Action::None;
        ui.collapsing("저장·이름·이동 관리", |ui| {
            ui.label("이 카탈로그의 사용자 설정");
            ui.weak(
                "렌즈·카메라 곡선·구도·선별은 유지합니다. 다른 사진의 같은 색을 보증하지 않습니다.",
            );
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.definitions.is_empty(),
                        egui::Button::new("정의 내보내기…"),
                    )
                    .clicked()
                {
                    self.transfer = Some(crate::preset_transfer::Review::export(&self.definitions));
                }
                if ui.button("정의 가져오기…").clicked() {
                    action = Action::ReadUserPresets;
                }
            });
            if let Some(error) = &self.error {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
            }
            ui.text_edit_singleline(&mut self.name)
                .on_hover_text("새 이름 · 최대 80 UTF-8 바이트");
            ui.horizontal(|ui| {
                for (group, label) in self.groups.iter_mut().zip(["명암", "WB", "HSL"]) {
                    ui.checkbox(group, label);
                }
            });
            ui.checkbox(
                &mut self.include_masks,
                "마스크 포함 · 대상 마스크 전체 교체",
            );
            if self.include_masks {
                ui.weak("원본 상대 위치로 적용 · 강도는 마스크 효과에 적용 · 0%는 대상 유지");
            }
            ui.horizontal(|ui| {
                if ui.button("현재 보정 저장").clicked() {
                    let mut definition =
                        Definition::capture(self.name.clone(), self.groups, &draft.base);
                    if self.include_masks {
                        definition.masks = Some(draft.base.masks().values().to_vec());
                    }
                    action = Action::UserPreset(Change::Add(definition));
                }
                if ui.button("목록 다시 읽기").clicked() {
                    action = Action::UserPreset(Change::Reload);
                }
            });
        });
        self.search.ui(ui);
        let rows = self.search.rows(&self.definitions, &self.preferences);
        ui.weak(format!(
            "{}개 표시 · 전체 {}개",
            rows.len(),
            self.definitions.len()
        ));
        if rows.is_empty() {
            ui.label("표시할 설정이 없습니다. 검색을 해제하거나 전체 탭에서 찾아보세요.");
        }
        if self
            .preferences
            .favorites
            .iter()
            .any(|p| p.resolve(&self.definitions).is_none())
            || self
                .preferences
                .recent
                .iter()
                .any(|p| p.preset.resolve(&self.definitions).is_none())
        {
            ui.weak("삭제되거나 이름/정의가 바뀐 항목이 있습니다. 전체에서 다시 선택하세요.");
            if ui.button("사용 불가 항목 정리").clicked() {
                self.preferences.cleanup(&self.definitions);
            }
        }
        for (reference, strength) in rows {
            let Some(definition) = reference.resolve(&self.definitions) else {
                ui.weak(format!(
                    "사용 불가: {} · 정의 {}",
                    reference.name, reference.revision
                ));
                continue;
            };
            ui.push_id(definition.id, |ui| {
                ui.horizontal(|ui| {
                    let favorite = self.preferences.favorites.contains(&reference);
                    if ui
                        .add_enabled(favorite || self.preferences.favorites.len() < 64 || self.preferences.favorites.iter().any(|p| p.id == definition.id), egui::Button::new(if favorite { "★" } else { "☆" }))
                        .on_hover_text("즐겨찾기 추가/해제 · 최대 64개, 사용 불가 항목을 정리해 공간을 확보하세요.")
                        .clicked()
                    {
                        self.preferences.toggle(definition);
                    }
                    if ui
                        .selectable_label(draft.user.as_ref() == Some(definition), &definition.name)
                        .clicked()
                    {
                        draft.user = Some(definition.clone());
                        draft.choice = None;
                        draft.before = false;
                        if let Some(strength) = strength {
                            draft.strength = strength;
                        }
                    }
                    if let Some(strength) = strength {
                        ui.weak(format!("{strength}%"));
                    }
                });
                if draft.user.as_ref() == Some(definition) {
                    if definition.masks.is_some() {
                        ui.weak("마스크 전체 교체 · 원본 상대 위치 · 0%는 대상 유지");
                    }
                    ui.horizontal(|ui| {
                        if ui.button("이름 변경").clicked() {
                            action = Action::UserPreset(Change::Rename(
                                definition.id,
                                self.name.clone(),
                            ));
                        }
                        if ui.button("삭제…").clicked() {
                            self.delete = Some(definition.id);
                        }
                    });
                    if self.delete == Some(definition.id) {
                        ui.label("정의만 삭제합니다. 적용한 사진은 유지됩니다.");
                        ui.horizontal(|ui| {
                            if ui.button("삭제 확인").clicked() {
                                action = Action::UserPreset(Change::Delete(definition.id));
                                self.delete = None;
                            }
                            if ui.button("삭제 취소").clicked() {
                                self.delete = None;
                            }
                        });
                    }
                }
            });
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 기본 제공 값에서 재사용할 사용자 명암·WB·HSL 정의를 만든다.
    fn definition(name: &str) -> Definition {
        let mut spec = photo_core::preset::BUILT_INS[3]
            .apply(&EditSpec::neutral(), 100)
            .unwrap();
        spec.set_exposure_ev(0.75);
        Definition::capture(name.into(), [true; 3], &spec)
    }

    /// 그룹 제외/강도 끝값/재선택은 대상의 구도·곡선을 보존하고 잘못된 값을 거부한다.
    #[test]
    fn groups_strength_validation_and_target_dependencies() {
        let mut base = EditSpec::neutral();
        base.set_wb(-0.1, 0.2);
        base.set_exposure_ev(-0.4);
        base.set_adjustments([-0.1, 0.2, 0.1, 0.2, 0.9, 0.8, 3.0]);
        let mut curve = crate::curve_editor::CurveEditor::new(None);
        curve.enabled = true;
        base.set_camera_look(curve.result().unwrap());
        for groups in [
            [true, false, false],
            [false, true, false],
            [false, false, true],
            [true; 3],
        ] {
            let d = Definition::capture(
                "test".into(),
                groups,
                &definition("source").apply(&base, 100).unwrap(),
            );
            let expected = d.apply(&base, 100).unwrap();
            assert_eq!(d.apply(&base, 0).unwrap(), base);
            assert_eq!(expected.camera_look(), base.camera_look());
            for (i, f) in Field::all().enumerate() {
                if !d.includes(i) {
                    assert_eq!(f.value(&expected), f.value(&base));
                }
            }
            assert_eq!(d.apply(&base, 37).unwrap(), d.apply(&base, 37).unwrap());
        }
        let mut bad = definition("bad");
        bad.values[0] = 1000.0;
        assert!(bad.apply(&base, 0).is_err());
        bad.values[0] = f32::NAN;
        assert!(bad.apply(&base, 1).is_err());
        assert!(definition("bad").apply(&base, 101).is_err());
        assert!(
            Definition::capture("none".into(), [false; 3], &base)
                .validate()
                .is_err()
        );
    }

    /// 저장/이름 변경/삭제/재시작과 오래된 작성자의 거부가 사진 및 기존 정의를 보존한다.
    #[test]
    fn lifecycle_restart_and_concurrent_writer() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("사진 db");
        fs::write(&db, b"database").unwrap();
        let (mut first, loaded) = Store::open(&db);
        assert!(loaded.unwrap().definitions.is_empty());
        let (mut other, _) = Store::open(&db);
        let saved = first.change(Change::Add(definition("서울"))).unwrap();
        let snapshot = saved.definitions[0].clone();
        let before = fs::read(&first.path).unwrap();
        assert!(other.change(Change::Add(definition("other"))).is_err());
        assert_eq!(fs::read(&first.path).unwrap(), before);
        assert_eq!(Store::open(&db).1.unwrap(), saved);
        other.change(Change::Reload).unwrap();
        let renamed = other
            .change(Change::Rename(snapshot.id, "Busan".into()))
            .unwrap();
        assert_eq!(renamed.definitions[0].revision, 2);
        assert_eq!(renamed.definitions[0].values, snapshot.values);
        let before = fs::read(&first.path).unwrap();
        assert!(other.change(Change::Add(definition("busan"))).is_err());
        assert_eq!(fs::read(&first.path).unwrap(), before);
        other.change(Change::Delete(snapshot.id)).unwrap();
        assert!(Store::open(&db).1.unwrap().definitions.is_empty());
        let next = other.change(Change::Add(definition("new"))).unwrap();
        assert!(next.definitions[0].id > snapshot.id);
        assert_eq!(
            snapshot
                .apply(&EditSpec::neutral(), 100)
                .unwrap()
                .exposure_ev(),
            0.75
        );
        assert_eq!(fs::read(&db).unwrap(), b"database");
    }

    /// 손상/미래 버전/다른 카탈로그/대형 파일/잠금/쓰기 실패에서 원문과 메모리를 유지한다.
    #[test]
    fn invalid_files_and_interrupted_writes_preserve_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        fs::write(&db, b"db").unwrap();
        let (mut store, _) = Store::open(&db);
        let good = store.change(Change::Add(definition("good"))).unwrap();
        let mut future = good.clone();
        future.version = 2;
        let mut foreign = good.clone();
        foreign.catalog = dir.path().join("elsewhere");
        let mut missing = serde_json::to_value(&good).unwrap();
        missing.as_object_mut().unwrap().remove("version");
        for bytes in [
            b"{".to_vec(),
            vec![b' '; MAX_BYTES as usize + 1],
            serde_json::to_vec(&future).unwrap(),
            serde_json::to_vec(&foreign).unwrap(),
            serde_json::to_vec(&missing).unwrap(),
        ] {
            fs::write(&store.path, &bytes).unwrap();
            let (mut broken, result) = Store::open(&db);
            assert!(result.is_err());
            assert!(broken.change(Change::Add(definition("new"))).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), bytes);
        }
        fs::write(&store.path, serde_json::to_vec_pretty(&good).unwrap()).unwrap();
        store.change(Change::Reload).unwrap();
        let before = fs::read(&store.path).unwrap();
        let lock = store.path.with_extension("json.lock");
        fs::write(&lock, b"interrupted").unwrap();
        assert!(store.change(Change::Delete(1)).is_err());
        assert_eq!(store.state, good);
        assert_eq!(fs::read(&store.path).unwrap(), before);
        assert_eq!(fs::read(&lock).unwrap(), b"interrupted");
        fs::remove_file(lock).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
            let result = store.change(Change::Delete(1));
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
            assert!(result.is_err());
            assert_eq!(fs::read(&store.path).unwrap(), before);
        }
    }

    /// 이름/개수/숫자 길이 상한을 검사하고 반복 저장 시 ID를 재사용하지 않는다.
    #[test]
    fn bounds_and_repeated_store_probe() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        fs::write(&db, b"db").unwrap();
        let (mut store, _) = Store::open(&db);
        let mut times = vec![];
        for i in 0..64 {
            let start = std::time::Instant::now();
            store
                .change(Change::Add(definition(&format!("preset {i}"))))
                .unwrap();
            assert_eq!(Store::open(&db).1.unwrap(), store.state);
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let before = fs::read(&store.path).unwrap();
        assert!(store.change(Change::Add(definition("overflow"))).is_err());
        for name in ["".into(), "x".repeat(81), "bad\nname".into()] {
            assert!(store.change(Change::Rename(1, name)).is_err());
        }
        let mut bad = definition("bad");
        bad.values.push(1.0);
        assert!(bad.validate().is_err());
        assert_eq!(fs::read(&store.path).unwrap(), before);
        times.sort_by(f64::total_cmp);
        println!(
            "user_preset_save_restart=64 p95_ms={:.3} bytes={} scope=definitions_no_GPU",
            times[60],
            before.len()
        );
    }
}
