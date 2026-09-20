//! 경로와 내부 ID 없는 사용자 정의 이동 형식 및 명시적 검토 화면.
use crate::user_presets::{Collection, Definition, Store};
use photo_core::{edit::EditSpec, preset::Field};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_BYTES: u64 = 64 * 1024;
// 필드 순서·범위·그룹 및 적용 수학이 바뀌면 호환 근거 없이 이 식별자를 재사용하지 않는다.
const ENGINE: &str = "photo-core/user-style-v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    name: String,
    groups: [bool; 3],
    values: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color_edit: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    masks: Option<Vec<f32>>,
}
impl Entry {
    /// 이동 문서에는 ID/revision을 담지 않고 대상 저장소가 새 ID를 발급한다.
    fn definition(&self) -> Definition {
        Definition {
            id: 1,
            revision: 1,
            name: self.name.clone(),
            groups: self.groups,
            values: self.values.clone(),
            color_edit: self.color_edit.clone(),
            masks: self.masks.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    format: String,
    version: u32,
    engine: String,
    definition_version: u32,
    definitions: Vec<Entry>,
}
impl Package {
    /// 검토한 내부 정의를 경로·사진·ID와 독립된 이동 스냅숏으로 만든다.
    pub fn from_definitions(definitions: &[Definition]) -> Self {
        Self {
            format: "photo-editor-user-presets".into(),
            version: if definitions.iter().any(|d| d.masks.is_some()) {
                3
            } else if definitions.iter().any(|d| d.color_edit.is_some()) {
                2
            } else {
                1
            },
            engine: ENGINE.into(),
            definition_version: 1,
            definitions: definitions
                .iter()
                .map(|d| Entry {
                    name: d.name.clone(),
                    groups: d.groups,
                    values: d.values.clone(),
                    color_edit: d.color_edit.clone(),
                    masks: d.masks.clone(),
                })
                .collect(),
        }
    }

    /// 파일 전체를 검증하며 중복/잘못된 항목을 조용히 제외하지 않는다.
    pub fn validate(&self) -> Result<Vec<Definition>, String> {
        if self.format != "photo-editor-user-presets"
            || self.version
                != if self.definitions.iter().any(|d| d.masks.is_some()) {
                    3
                } else if self.definitions.iter().any(|d| d.color_edit.is_some()) {
                    2
                } else {
                    1
                }
            || (self.version == 1 && self.definitions.iter().any(|d| d.color_edit.is_some()))
            || self.engine != ENGINE
            || self.definition_version != 1
        {
            return Err("지원하지 않는 이동 형식·정의·보정 엔진 버전입니다.".into());
        }
        let definitions: Vec<_> = self.definitions.iter().map(Entry::definition).collect();
        validate_names(&definitions, &[])?;
        Ok(definitions)
    }
}

/// 대상 목록을 포함해 이름/개수/모든 숫자를 검사한다. 덮어쓰기와 자동 이름 변경은 하지 않는다.
fn validate_names(definitions: &[Definition], existing: &[Definition]) -> Result<(), String> {
    if definitions.is_empty() || definitions.len() + existing.len() > 64 {
        return Err("1개 이상 선택하고 기존 정의를 포함해 64개 이내로 가져오세요.".into());
    }
    for (i, d) in definitions.iter().enumerate() {
        d.validate()?;
        if existing
            .iter()
            .chain(&definitions[..i])
            .any(|p| p.name.to_lowercase() == d.name.to_lowercase())
        {
            return Err(format!(
                "이름 중복: {}. 이름을 바꾸거나 선택을 해제하세요.",
                d.name
            ));
        }
    }
    Ok(())
}

/// 크기를 읽기 전에 확인하고 읽는 동안에도 상한을 적용한다. 원문은 수정하지 않는다.
pub fn read(path: &Path) -> Result<Package, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return Err("이동 파일은 64KiB 이하의 일반 파일이어야 합니다.".into());
    }
    let mut bytes = vec![];
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("이동 파일이 64KiB를 넘습니다.".into());
    }
    let package: Package = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    package.validate()?;
    Ok(package)
}

/// 임시 파일 동기화 후 취소를 재확인하고 새 이름으로만 공개해 기존 파일을 보존한다.
pub fn write(path: &Path, package: &Package, cancelled: impl Fn() -> bool) -> Result<(), String> {
    package.validate()?;
    let bytes = serde_json::to_vec_pretty(package).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("이동 파일이 64KiB를 넘습니다.".into());
    }
    if cancelled() {
        return Err("정의 내보내기를 취소했습니다.".into());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    file.write_all(&bytes)
        .and_then(|()| file.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    if cancelled() {
        return Err("정의 내보내기를 취소했습니다.".into());
    }
    file.persist_noclobber(path)
        .map_err(|e| e.error.to_string())?;
    Ok(())
}

#[derive(Clone, Debug)]
pub enum Task {
    Read(PathBuf),
    Export(PathBuf, Package),
    Import(Package),
}
pub enum Outcome {
    Review(Package),
    Exported,
    Imported(Collection),
}

/// 모든 파일 I/O를 카탈로그 worker에서 실행하며 검토된 스냅숏만 원자 추가한다.
pub fn run(store: &mut Store, task: Task, stop: &AtomicBool) -> Result<Outcome, String> {
    if stop.load(Ordering::Relaxed) {
        return Err("정의 이동 작업을 취소했습니다.".into());
    }
    match task {
        Task::Read(path) => read(&path).map(Outcome::Review),
        Task::Export(path, package) => {
            write(&path, &package, || stop.load(Ordering::Relaxed)).map(|()| Outcome::Exported)
        }
        Task::Import(package) => store
            .change(crate::user_presets::Change::Import(package.validate()?))
            .map(Outcome::Imported),
    }
}

pub struct Review {
    pub importing: bool,
    entries: Vec<Definition>,
    selected: Vec<bool>,
    pub error: Option<String>,
}
impl Review {
    /// 내부 목록의 고정 복사본을 검토하며 기본으로 전체를 선택한다.
    pub fn export(definitions: &[Definition]) -> Self {
        Self {
            importing: false,
            entries: definitions.to_vec(),
            selected: vec![true; definitions.len()],
            error: None,
        }
    }

    /// 읽기를 마친 유효한 스냅숏을 이름 충돌 해결용 초안으로 만든다.
    pub fn import(package: Package) -> Self {
        let entries = package.validate().expect("worker validated package");
        Self {
            selected: vec![true; entries.len()],
            entries,
            importing: true,
            error: None,
        }
    }

    /// 선택 항목만 대상 목록과 대조하고 사용자 이름 변경을 포함한 새 묶음을 만든다.
    fn package(&self, existing: &[Definition]) -> Result<Package, String> {
        let entries: Vec<_> = self
            .entries
            .iter()
            .zip(&self.selected)
            .filter(|(_, selected)| **selected)
            .map(|(d, _)| d.clone())
            .collect();
        validate_names(&entries, if self.importing { existing } else { &[] })?;
        Ok(Package::from_definitions(&entries))
    }

    /// 긴 숫자 목록은 스크롤하고 실행/취소를 고정해 작은 창에서도 명시적으로 완료한다.
    pub fn panel(
        &mut self,
        ctx: &egui::Context,
        existing: &[Definition],
        busy: bool,
    ) -> crate::Action {
        let mut action = crate::Action::None;
        egui::SidePanel::right("preset-panel")
            .exact_width(crate::theme::PANEL_WIDTH)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    ui.heading(if self.importing {
                        "정의 가져오기 검토"
                    } else {
                        "정의 내보내기 검토"
                    });
                    ui.weak(if self.importing {
                        "중복 이름은 수정하거나 선택 해제하세요. 사진에는 자동 적용하지 않습니다."
                    } else {
                        "선택한 이름과 값만 새 파일에 보관합니다."
                    });
                    let height = (ui.available_height() - 140.0).max(60.0);
                    egui::ScrollArea::vertical()
                        .id_salt("transfer-entries")
                        .max_height(height)
                        .show(ui, |ui| {
                            for (i, (d, selected)) in
                                self.entries.iter_mut().zip(&mut self.selected).enumerate()
                            {
                                ui.push_id(i, |ui| {
                                    ui.checkbox(selected, &d.name);
                                    if self.importing {
                                        ui.text_edit_singleline(&mut d.name);
                                    }
                                    ui.collapsing("그룹·정확한 값", |ui| {
                                        ui.label(format!(
                                            "명암 {} · WB {} · HSL {}",
                                            d.groups[0], d.groups[1], d.groups[2]
                                        ));
                                        let spec = d.apply(&EditSpec::neutral(), 100).unwrap();
                                        for (i, f) in Field::all().enumerate() {
                                            if d.includes(i) {
                                                ui.label(format!(
                                                    "{}: {}",
                                                    f.label(),
                                                    f.value(&spec).unwrap()
                                                ));
                                            }
                                        }
                                    });
                                });
                            }
                        });
                    ui.separator();
                    let package = self.package(existing);
                    if let Err(error) = &package {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    }
                    if let Some(error) = &self.error {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    }
                    if ui
                        .add_enabled(
                            package.is_ok(),
                            egui::Button::new(if self.importing {
                                "선택을 한 번에 추가"
                            } else {
                                "새 파일로 내보내기…"
                            }),
                        )
                        .clicked()
                    {
                        action = crate::Action::TransferUserPresets(if self.importing {
                            Task::Import(package.unwrap())
                        } else {
                            Task::Export(PathBuf::new(), package.unwrap())
                        });
                    }
                    if ui.button("정의 이동 취소").clicked() {
                        action = crate::Action::CancelUserTransfer;
                    }
                });
            });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_presets::Change;

    /// 정밀 소수와 그룹을 포함한 독립 정의를 만든다.
    fn definition(name: &str) -> Definition {
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(0.12345679);
        spec.set_wb(-0.15, 0.23);
        Definition::capture(name.into(), [true; 3], &spec)
    }

    /// 다른 카탈로그 이동/재개·새 ID와 원문/DB 보존을 검사한다.
    #[test]
    fn transfer_roundtrip_new_ids_and_source_preservation() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.sqlite");
        let target = dir.path().join("target.sqlite");
        fs::write(&source, b"source DB").unwrap();
        fs::write(&target, b"target DB").unwrap();
        let (mut store, _) = Store::open(&source);
        let original = store
            .change(Change::Add(definition("한글 스타일")))
            .unwrap();
        let path = dir.path().join("백업.json");
        write(
            &path,
            &Package::from_definitions(&original.definitions),
            || false,
        )
        .unwrap();
        let bytes = fs::read(&path).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        for excluded in ["catalog", "next_id", "revision", "\"id\"", "source.sqlite"] {
            assert!(!text.contains(excluded));
        }
        let (mut destination, _) = Store::open(&target);
        destination.change(Change::Add(definition("기존"))).unwrap();
        let package = read(&path).unwrap();
        let Outcome::Imported(imported) = run(
            &mut destination,
            Task::Import(package),
            &AtomicBool::new(false),
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(imported.definitions.len(), 2);
        assert_eq!(imported.definitions[1].id, 2);
        assert_eq!(imported.definitions[1].revision, 1);
        assert_eq!(
            imported.definitions[1].values,
            original.definitions[0].values
        );
        assert_eq!(Store::open(&target).1.unwrap(), imported);
        assert_eq!(Store::open(&source).1.unwrap(), original);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(&source).unwrap(), b"source DB");
        assert_eq!(fs::read(&target).unwrap(), b"target DB");
    }

    /// 이름 중복은 명시적 수정/선택 해제로만 해결하며 취소한 검토는 저장하지 않는다.
    #[test]
    fn review_conflicts_rename_skip_and_exact_values() {
        let original = vec![definition("Seoul"), definition("Busan")];
        let package = Package::from_definitions(&original);
        let mut review = Review::import(package);
        assert!(review.package(&[definition("seoul")]).is_err());
        review.entries[0].name = "Seoul copy".into();
        let accepted = review
            .package(&[definition("seoul")])
            .unwrap()
            .validate()
            .unwrap();
        assert_eq!(accepted[0].values, original[0].values);
        review.entries[0].name = "busan".into();
        assert!(review.package(&[]).is_err());
        review.selected[0] = false;
        assert_eq!(review.package(&[]).unwrap().validate().unwrap().len(), 1);
        review.selected[1] = false;
        assert!(review.package(&[]).is_err());
        let mut app = crate::App::new(None);
        app.presets.users.transfer = Some(review);
        let before = app.spec;
        app.handle(crate::Action::CancelUserTransfer);
        assert!(app.presets.users.transfer.is_none());
        assert_eq!(app.spec, before);
    }

    /// 모든 외부 필드/버전/숫자/이름/상한을 검사하고 잘못된 파일을 그대로 보존한다.
    #[test]
    fn malformed_versions_fields_values_and_bounds_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input.json");
        let valid =
            serde_json::to_value(Package::from_definitions(&[definition("valid")])).unwrap();
        let mut invalid = vec![];
        for (field, value) in [
            ("version", serde_json::json!(2)),
            ("definition_version", serde_json::json!(2)),
            ("engine", serde_json::json!("unknown")),
            ("format", serde_json::json!("foreign")),
            ("catalog", serde_json::json!("private-path")),
        ] {
            let mut data = valid.clone();
            data[field] = value;
            invalid.push(serde_json::to_vec(&data).unwrap());
        }
        for value in [
            serde_json::json!([999.0]),
            serde_json::json!([null]),
            serde_json::json!([]),
        ] {
            let mut data = valid.clone();
            data["definitions"][0]["values"] = value;
            invalid.push(serde_json::to_vec(&data).unwrap());
        }
        for name in ["".into(), "x".repeat(81), "a\nb".into(), " space ".into()] {
            let mut data = valid.clone();
            data["definitions"][0]["name"] = serde_json::json!(name);
            invalid.push(serde_json::to_vec(&data).unwrap());
        }
        for key in ["engine", "version", "definition_version", "definitions"] {
            let mut data = valid.clone();
            data.as_object_mut().unwrap().remove(key);
            invalid.push(serde_json::to_vec(&data).unwrap());
        }
        let mut data = valid.clone();
        data["definitions"][0]["id"] = serde_json::json!(1);
        invalid.push(serde_json::to_vec(&data).unwrap());
        let mut data = valid.clone();
        data["definitions"][0]["groups"] = serde_json::json!([false, false, false]);
        invalid.push(serde_json::to_vec(&data).unwrap());
        invalid.extend([
            vec![b' '; MAX_BYTES as usize + 1],
            b"{".to_vec(),
            vec![0xff],
        ]);
        for bytes in invalid {
            fs::write(&path, &bytes).unwrap();
            assert!(read(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        assert!(Package::from_definitions(&[]).validate().is_err());
        assert!(
            Package::from_definitions(&[definition("same"), definition("SAME")])
                .validate()
                .is_err()
        );
        let full: Vec<_> = (0..64).map(|i| definition(&format!("style {i}"))).collect();
        write(
            &path.with_extension("full.json"),
            &Package::from_definitions(&full),
            || false,
        )
        .unwrap();
        assert_eq!(
            read(&path.with_extension("full.json"))
                .unwrap()
                .validate()
                .unwrap()
                .len(),
            64
        );
        let mut over = full;
        over.push(definition("overflow"));
        assert!(Package::from_definitions(&over).validate().is_err());
    }

    /// 전체 추가의 마지막 항목 오류/동시 변경/중단 잠금에서 앞 항목도 쓰지 않는다.
    #[test]
    fn import_is_atomic_on_invalid_last_entry_conflict_and_lock() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        fs::write(&db, b"db").unwrap();
        let (mut store, _) = Store::open(&db);
        let before = store.change(Change::Add(definition("existing"))).unwrap();
        let path = dir.path().join("db.presets.json");
        let bytes = fs::read(&path).unwrap();
        let mut bad = definition("bad");
        bad.values[0] = f32::NAN;
        for entries in [
            vec![definition("first"), bad],
            vec![definition("first"), definition("EXISTING")],
        ] {
            assert!(store.change(Change::Import(entries)).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert_eq!(Store::open(&db).1.unwrap(), before);
        }
        let package = Package::from_definitions(&[definition("new")]);
        let lock = path.with_extension("json.lock");
        fs::write(&lock, b"interrupted").unwrap();
        assert!(
            run(
                &mut store,
                Task::Import(package.clone()),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(&lock).unwrap(), b"interrupted");
        fs::remove_file(lock).unwrap();
        let (mut other, _) = Store::open(&db);
        other.change(Change::Add(definition("external"))).unwrap();
        let external = fs::read(&path).unwrap();
        assert!(
            run(
                &mut store,
                Task::Import(package.clone()),
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), external);
        store.change(Change::Reload).unwrap();
        assert!(run(&mut store, Task::Import(package), &AtomicBool::new(false)).is_ok());
    }

    /// 기존 파일 충돌과 공개 전 두 취소 시점에서 원문 보존·임시 파일 정리를 확인한다.
    #[test]
    fn export_collision_and_cancellation_preserve_destination() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.json");
        let package = Package::from_definitions(&[definition("one")]);
        fs::write(&path, b"original").unwrap();
        assert!(write(&path, &package, || false).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        let new = dir.path().join("new.json");
        assert!(write(&new, &package, || true).is_err());
        let calls = std::cell::Cell::new(0);
        assert!(
            write(&new, &package, || {
                calls.set(calls.get() + 1);
                calls.get() == 2
            })
            .is_err()
        );
        assert!(!new.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        // 공개 직전 외부 작성자가 같은 목적지를 생성해도 덮어쓰지 않는다.
        let calls = std::cell::Cell::new(0);
        assert!(
            write(&new, &package, || {
                calls.set(calls.get() + 1);
                if calls.get() == 2 {
                    fs::write(&new, b"racer").unwrap();
                }
                false
            })
            .is_err()
        );
        assert_eq!(fs::read(&new).unwrap(), b"racer");
    }
}
