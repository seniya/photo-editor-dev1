//! 사용자 정의의 탐색과 카탈로그별 사용 이력. 정의를 자동 치환하거나 사진에 적용하지 않는다.
use crate::{preset_browser::Tab, user_presets::Definition};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub id: u64,
    pub revision: u32,
    pub name: String,
    pub groups: [bool; 3],
    #[serde(default)]
    pub masks: bool,
}
impl Reference {
    /// 삭제·이름 변경 뒤에도 과거 선택을 설명할 수 있도록 제한된 메타데이터만 남긴다.
    pub fn of(definition: &Definition) -> Self {
        Self {
            id: definition.id,
            revision: definition.revision,
            name: definition.name.clone(),
            groups: definition.groups,
            masks: definition.masks.is_some(),
        }
    }

    /// ID와 revision이 모두 같은 정의만 후보로 선택할 수 있다.
    pub fn resolve<'a>(&self, definitions: &'a [Definition]) -> Option<&'a Definition> {
        definitions
            .iter()
            .find(|d| d.id == self.id && d.revision == self.revision)
    }

    /// 메타데이터와 목록 크기를 제한해 손상 설정을 통째로 보존한다.
    fn valid(&self) -> bool {
        self.id > 0
            && self.revision > 0
            && !self.name.is_empty()
            && self.name.len() <= 80
            && self.name.trim() == self.name
            && !self.name.chars().any(char::is_control)
            && (self.masks || self.groups.iter().any(|v| *v))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recent {
    pub preset: Reference,
    pub strength: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub favorites: Vec<Reference>,
    pub recent: Vec<Recent>,
}
impl Preferences {
    /// 즐겨찾기 64개·최근 12개와 ID 유일성 및 강도 범위를 검증한다.
    pub fn valid(&self) -> bool {
        self.favorites.len() <= 64
            && self.recent.len() <= 12
            && self
                .favorites
                .iter()
                .enumerate()
                .all(|(i, p)| p.valid() && !self.favorites[..i].iter().any(|q| q.id == p.id))
            && self.recent.iter().enumerate().all(|(i, p)| {
                p.preset.valid()
                    && p.strength <= 100
                    && !self.recent[..i].iter().any(|q| q.preset.id == p.preset.id)
            })
    }

    /// 명시적 별표로만 추가/해제하며 갱신된 정의를 선택하면 해당 ID의 옛 참조를 바꾼다.
    pub fn toggle(&mut self, definition: &Definition) {
        let reference = Reference::of(definition);
        let existed = self.favorites.contains(&reference);
        self.favorites.retain(|p| p.id != reference.id);
        if !existed && self.favorites.len() < 64 {
            self.favorites.push(reference);
        }
    }

    /// 성공한 명시적 적용만 최근 순서와 강도를 갱신한다. 사진 저장과 정의 파일은 별도다.
    pub fn applied(&mut self, definition: &Definition, strength: u8) {
        self.recent.retain(|p| p.preset.id != definition.id);
        self.recent.insert(
            0,
            Recent {
                preset: Reference::of(definition),
                strength,
            },
        );
        self.recent.truncate(12);
    }

    /// 누락/갱신 항목은 사용자가 정리를 누를 때만 지운다.
    pub fn cleanup(&mut self, definitions: &[Definition]) {
        self.favorites.retain(|p| p.resolve(definitions).is_some());
        self.recent
            .retain(|p| p.preset.resolve(definitions).is_some());
    }
}

#[derive(Default)]
pub struct Search {
    pub text: String,
    pub group: Option<usize>,
    pub tab: Tab,
}
impl Search {
    /// 탭 순서를 유지하며 이름의 소문자 부분 문자열과 포함 그룹을 함께 찾는다.
    pub fn rows(
        &self,
        definitions: &[Definition],
        preferences: &Preferences,
    ) -> Vec<(Reference, Option<u8>)> {
        let rows: Vec<_> = match self.tab {
            Tab::All => definitions
                .iter()
                .map(|d| (Reference::of(d), None))
                .collect(),
            Tab::Favorites => preferences
                .favorites
                .iter()
                .map(|p| (p.clone(), None))
                .collect(),
            Tab::Recent => preferences
                .recent
                .iter()
                .map(|p| (p.preset.clone(), Some(p.strength)))
                .collect(),
        };
        let query = self.text.trim().to_lowercase();
        rows.into_iter()
            .filter(|(p, _)| {
                p.name.to_lowercase().contains(&query)
                    && self.group.is_none_or(|i| p.groups.get(i) == Some(&true))
            })
            .collect()
    }

    /// 검색 해제는 현재 탭·임시 후보·강도를 유지한다.
    pub fn clear(&mut self) {
        self.text.clear();
        self.group = None;
    }

    /// 좁은 패널에서 검색·그룹·탭을 보여 주며 관리 도구는 별도 접이식 영역에 둔다.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::All, "전체");
            ui.selectable_value(&mut self.tab, Tab::Favorites, "즐겨찾기");
            ui.selectable_value(&mut self.tab, Tab::Recent, "최근 적용");
        });
        ui.add(
            crate::theme::field(egui::TextEdit::singleline(&mut self.text))
                .hint_text("이름 검색")
                .char_limit(80),
        );
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.group, None, "모든 그룹");
            for (i, label) in ["명암", "WB", "HSL"].iter().enumerate() {
                ui.selectable_value(&mut self.group, Some(i), *label);
            }
        });
        if (!self.text.is_empty() || self.group.is_some()) && ui.button("검색 해제").clicked() {
            self.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_core::edit::EditSpec;

    /// 64개 이름·그룹 검색과 최근 순서/강도, 삭제/갱신 보존 및 새 ID 분리를 확인한다.
    #[test]
    fn search_lifetime_and_bounded_history() {
        let definitions: Vec<_> = (1..=64)
            .map(|id| {
                let mut d = Definition::capture(
                    format!("서울 Color {id:02}"),
                    [id % 2 == 0, true, false],
                    &EditSpec::neutral(),
                );
                d.id = id;
                d
            })
            .collect();
        let mut prefs = Preferences::default();
        for d in &definitions {
            prefs.toggle(d);
            prefs.applied(d, (d.id % 101) as u8);
        }
        assert!(prefs.valid());
        assert_eq!(prefs.favorites.len(), 64);
        assert_eq!(prefs.recent.len(), 12);
        let mut search = Search::default();
        assert_eq!(search.rows(&definitions, &prefs).len(), 64);
        search.text = "  서울 COLOR  ".into();
        search.group = Some(0);
        assert_eq!(search.rows(&definitions, &prefs).len(), 32);
        search.group = Some(2);
        assert!(search.rows(&definitions, &prefs).is_empty());
        search.clear();
        search.tab = Tab::Recent;
        assert_eq!(search.rows(&definitions, &prefs)[0].1, Some(64));
        prefs.applied(&definitions[0], 37);
        assert_eq!(prefs.recent[0].strength, 37);
        assert_eq!(prefs.recent[0].preset.id, 1);
        let mut changed = definitions.clone();
        changed[0].revision += 1;
        changed[0].name = "이름 변경".into();
        changed.remove(1);
        let restored: Preferences =
            serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        assert_eq!(restored, prefs);
        assert!(prefs.recent[0].preset.resolve(&changed).is_none());
        // 가져온 같은 이름은 새 ID여서 과거 즐겨찾기를 상속하지 않는다.
        let mut imported = definitions[0].clone();
        imported.id = 65;
        changed.push(imported.clone());
        assert!(!prefs.favorites.contains(&Reference::of(&imported)));
        prefs.cleanup(&changed);
        assert_eq!(prefs.favorites.len(), 62);
        assert_eq!(prefs.recent.len(), 11);
        prefs.toggle(&changed[0]);
        assert!(prefs.favorites.contains(&Reference::of(&changed[0])));
        prefs.recent[0].strength = 101;
        assert!(!prefs.valid());
    }

    /// v1/v2는 빈 사용자 기록으로 읽고 v3에 저장하며 손상·충돌·다른 카탈로그 원문을 보존한다.
    #[test]
    fn workspace_migration_restart_and_invalid_history_preservation() {
        use crate::workspace::{State, Store};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        std::fs::write(&db, b"db").unwrap();
        let path = dir.path().join("db.workspace.json");
        for version in [1, 2] {
            let mut value = serde_json::to_value(State {
                version,
                catalog: db.clone(),
                ..Default::default()
            })
            .unwrap();
            value.as_object_mut().unwrap().remove("user_preset_browser");
            std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
            let (mut store, loaded) = Store::open(&db);
            let mut state = loaded.unwrap().unwrap();
            assert_eq!(state.user_preset_browser, Preferences::default());
            let d = Definition::capture("한글 이름".into(), [true; 3], &EditSpec::neutral());
            state.user_preset_browser.toggle(&d);
            state.user_preset_browser.applied(&d, 37);
            let (mut stale, _) = Store::open(&db);
            store.save(&state).unwrap();
            let loaded = Store::open(&db).1.unwrap().unwrap();
            assert_eq!(loaded.version, crate::workspace::VERSION);
            assert_eq!(loaded.user_preset_browser, state.user_preset_browser);
            let before = std::fs::read(&path).unwrap();
            assert!(stale.save(&State::default()).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), before);
            let other = dir.path().join("other");
            std::fs::write(&other, b"other db").unwrap();
            assert!(Store::open(&other).1.unwrap().is_none());
            std::fs::write(dir.path().join("other.workspace.json"), &before).unwrap();
            assert!(Store::open(&other).1.is_err());
            std::fs::remove_file(dir.path().join("other.workspace.json")).unwrap();
            let mut invalids = vec![];
            let mut bad = loaded.clone();
            bad.user_preset_browser.recent[0].strength = 101;
            invalids.push(bad);
            let mut bad = loaded.clone();
            bad.user_preset_browser
                .favorites
                .push(bad.user_preset_browser.favorites[0].clone());
            invalids.push(bad);
            let mut bad = loaded.clone();
            bad.user_preset_browser.favorites[0].id = 0;
            invalids.push(bad);
            let mut bad = loaded.clone();
            bad.user_preset_browser.recent[0].preset.name = "x".repeat(81);
            invalids.push(bad);
            let mut bad = loaded;
            bad.user_preset_browser.recent[0].preset.revision = 0;
            invalids.push(bad);
            for bad in invalids {
                let bytes = serde_json::to_vec(&bad).unwrap();
                std::fs::write(&path, &bytes).unwrap();
                let (mut store, loaded) = Store::open(&db);
                assert!(loaded.is_err());
                assert!(store.save(&State::default()).is_err());
                assert_eq!(std::fs::read(&path).unwrap(), bytes);
            }
        }
        assert_eq!(std::fs::read(&db).unwrap(), b"db");
    }
}
