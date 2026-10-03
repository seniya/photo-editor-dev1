//! 기본 제공 사전 설정의 카탈로그별 즐겨찾기/최근 적용. 정의 변경을 자동 재해석하지 않는다.
use photo_core::preset::BUILT_INS;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub id: String,
    pub revision: u32,
}
impl Reference {
    /// 현재 묶음의 안정된 ID와 정의 revision을 고정한다.
    pub fn of(index: usize) -> Self {
        let preset = &BUILT_INS[index];
        Self {
            id: preset.id.into(),
            revision: preset.revision,
        }
    }

    /// 같은 ID라도 정의 revision이 다르면 과거 선택을 새 효과로 자동 해석하지 않는다.
    pub fn resolve(&self) -> Option<usize> {
        BUILT_INS
            .iter()
            .position(|p| p.id == self.id && p.revision == self.revision)
    }

    /// 알 수 없는 정의도 보존하되 저장 문자열/숫자는 제한한다.
    fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 96
            && self.revision > 0
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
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
    /// 제한된 목록과 ID 중복을 검사한다. 미지원 정의는 UI에서 명시적으로 정리한다.
    pub fn valid(&self) -> bool {
        self.favorites.len() <= 16
            && self.recent.len() <= 6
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

    /// 명시적 별표 조작만 즐겨찾기를 바꾼다. 정밀 값/미리보기에는 영향이 없다.
    pub fn toggle(&mut self, index: usize) {
        let reference = Reference::of(index);
        if self.favorites.contains(&reference) {
            self.favorites.retain(|p| p.id != reference.id);
        } else {
            self.favorites.retain(|p| p.id != reference.id);
            if self.favorites.len() < 16 {
                self.favorites.push(reference);
            }
        }
    }

    /// 확정된 단일 적용 또는 성공한 일괄 결과만 최근 목록 맨 앞에 올린다.
    pub fn applied(&mut self, index: usize, strength: u8) {
        let preset = Reference::of(index);
        self.recent.retain(|p| p.preset.id != preset.id);
        self.recent.insert(0, Recent { preset, strength });
        self.recent.truncate(6);
    }

    /// 삭제/갱신된 정의는 사용자가 정리를 누를 때만 목록에서 제거한다.
    pub fn cleanup(&mut self) {
        self.favorites.retain(|p| p.resolve().is_some());
        self.recent.retain(|p| p.preset.resolve().is_some());
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    #[default]
    All,
    Favorites,
    Recent,
}

/// 탭별 목록은 미지원 항목도 유지해 왜 사용할 수 없는지 알린다.
pub fn rows(preferences: &Preferences, tab: Tab) -> Vec<(Reference, Option<u8>)> {
    match tab {
        Tab::All => (0..BUILT_INS.len())
            .map(|i| (Reference::of(i), None))
            .collect(),
        Tab::Favorites => preferences
            .favorites
            .iter()
            .cloned()
            .map(|p| (p, None))
            .collect(),
        Tab::Recent => preferences
            .recent
            .iter()
            .map(|p| (p.preset.clone(), Some(p.strength)))
            .collect(),
    }
}

/// 전체·즐겨찾기·최근 적용 탭. 모듈 탭과 같은 밑줄 탭을 쓴다(사용자 사전 설정 목록도 함께 쓴다).
pub fn tabs(ui: &mut egui::Ui, tab: &mut Tab) {
    ui.horizontal(|ui| {
        for (value, label) in [
            (Tab::All, "전체"),
            (Tab::Favorites, "즐겨찾기"),
            (Tab::Recent, "최근 적용"),
        ] {
            if crate::theme::tab(ui, label, *tab == value, true).clicked() {
                *tab = value;
            }
        }
    });
}

/// 목록 탐색과 즐겨찾기는 사진 위 임시 후보만 바꾼다. 실제 확정은 기존 적용 버튼이 담당한다.
pub fn ui(
    ui: &mut egui::Ui,
    preferences: &mut Preferences,
    tab: &mut Tab,
    draft: &mut crate::presets::Draft,
) {
    tabs(ui, tab);
    if *tab == Tab::Recent {
        crate::theme::caption(ui, "최근에 적용한 강도로 미리 봅니다.");
    }
    let list = rows(preferences, *tab);
    if list.is_empty() {
        ui.label(if *tab == Tab::Favorites {
            "전체에서 ☆를 눌러 추가하세요."
        } else {
            "아직 적용한 사전 설정이 없습니다."
        });
    }
    for (reference, strength) in list {
        ui.push_id(&reference.id, |ui| {
            if let Some(index) = reference.resolve() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = crate::theme::SPACE_XS;
                    let favorite = preferences.favorites.contains(&reference);
                    if crate::theme::icon_button(
                        ui,
                        if favorite { "★" } else { "☆" },
                        "즐겨찾기 추가/해제",
                        true,
                    )
                    .clicked()
                    {
                        preferences.toggle(index);
                    }
                    let amount = strength.map(|s| format!("{s}%")).unwrap_or_default();
                    if crate::theme::list_row(
                        ui,
                        draft.choice == Some(index),
                        BUILT_INS[index].name,
                        &amount,
                    )
                    .on_hover_text(BUILT_INS[index].description)
                    .clicked()
                    {
                        draft.choice = Some(index);
                        draft.user = None;
                        draft.before = false;
                        if let Some(strength) = strength {
                            draft.strength = strength;
                        }
                    }
                });
            } else {
                crate::theme::caption(
                    ui,
                    format!("사용 불가: {} (정의 {})", reference.id, reference.revision),
                );
            }
        });
    }
    let unavailable = preferences.favorites.iter().any(|p| p.resolve().is_none())
        || preferences
            .recent
            .iter()
            .any(|p| p.preset.resolve().is_none());
    if unavailable && ui.button("사용 불가 항목 정리").clicked() {
        preferences.cleanup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 즐겨찾기 토글·중복 없는 최근 순서/강도와 상한을 검사한다.
    #[test]
    fn favorites_and_recent_are_bounded_and_stable() {
        let mut prefs = Preferences::default();
        prefs.toggle(2);
        prefs.toggle(0);
        prefs.toggle(2);
        assert_eq!(prefs.favorites, vec![Reference::of(0)]);
        for i in 0..120 {
            prefs.applied(i % 6, (i % 101) as u8);
        }
        assert_eq!(prefs.recent.len(), 6);
        assert_eq!(prefs.recent[0].preset, Reference::of(5));
        prefs.applied(0, 33);
        assert_eq!(prefs.recent[0].strength, 33);
        assert!(prefs.valid());
        assert_eq!(rows(&prefs, Tab::Recent)[0], (Reference::of(0), Some(33)));
        prefs.recent[0].strength = 101;
        assert!(!prefs.valid());
    }

    /// 정의 갱신/누락은 자동 치환하거나 삭제하지 않고 명시적 정리에서만 제거한다.
    #[test]
    fn changed_and_unknown_definitions_are_preserved_until_cleanup() {
        let mut old = Reference::of(0);
        old.revision += 1;
        let missing = Reference {
            id: "missing.preset".into(),
            revision: 1,
        };
        let mut prefs = Preferences {
            favorites: vec![old.clone(), missing],
            recent: vec![Recent {
                preset: old,
                strength: 77,
            }],
        };
        assert!(prefs.valid());
        assert!(
            rows(&prefs, Tab::Favorites)
                .iter()
                .all(|(p, _)| p.resolve().is_none())
        );
        let restored: Preferences =
            serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        assert_eq!(restored, prefs);
        prefs.cleanup();
        assert_eq!(prefs, Preferences::default());
        prefs.favorites = vec![Reference::of(0), Reference::of(0)];
        assert!(!prefs.valid());
        prefs.favorites = vec![Reference {
            id: "x".repeat(97),
            revision: 1,
        }];
        assert!(!prefs.valid());
    }
}

#[cfg(test)]
mod repeat_tests {
    use super::*;

    /// 합성 사진 행으로 DB/작업 공간 재개와 정밀 묶음 검토를 120회 실행해 정확성과 비용을 기록한다.
    #[test]
    fn repeated_preferences_and_precision_probe() {
        use crate::{precision::Precision, workspace};
        use photo_catalog::{Catalog, PhotoMetadata};
        use photo_core::edit::EditSpec;
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("fixture.ARW");
        std::fs::write(&raw, b"synthetic source, not decoded").unwrap();
        let db = dir.path().join("db");
        let mut catalog = Catalog::open(&db).unwrap();
        let mut photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let mut state = workspace::State::default();
        state.preset_browser.toggle(3);
        let mut times = Vec::new();
        let mut bytes = 0;
        for cycle in 0..120 {
            let start = std::time::Instant::now();
            let choice = cycle % 6;
            let strength = (cycle % 101) as u8;
            let mut spec = BUILT_INS[choice]
                .apply(&EditSpec::neutral(), strength)
                .unwrap();
            if cycle % 3 != 2 {
                let mut curve = crate::curve_editor::CurveEditor::new(None);
                curve.enabled = true;
                curve.values[16][cycle % 3] = "33000".into();
                spec.set_camera_look(curve.result().unwrap());
            }
            photo.revision = catalog
                .save(&photo.id, photo.revision, &spec, &photo.selection)
                .unwrap();
            let restored = Catalog::open(&db).unwrap().load(&photo.id).unwrap();
            assert_eq!(restored.spec, spec);
            state.preset_browser.applied(choice, strength);
            let (mut store, _) = workspace::Store::open(&db);
            store.save(&state).unwrap();
            let (_, restored) = workspace::Store::open(&db);
            assert_eq!(
                restored.unwrap().unwrap().preset_browser,
                state.preset_browser
            );
            let source = Precision::new(photo.id.clone(), spec);
            let mut target = Precision::new(photo.id.clone(), EditSpec::neutral());
            target.paste = source.copy().unwrap();
            bytes = bytes.max(target.paste.len());
            target.review().unwrap();
            assert_eq!(target.result().unwrap(), spec);
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "repeat=120 db_workspace_packet_p95_ms={:.3} total_ms={:.3} max_packet_bytes={bytes} recent={} favorites={} scope=synthetic_rows_no_RAW_GPU",
            times[113],
            times.iter().sum::<f64>(),
            state.preset_browser.recent.len(),
            state.preset_browser.favorites.len()
        );
        assert!(bytes < 16 * 1024);
        assert_eq!(state.preset_browser.recent.len(), 6);
    }
}
