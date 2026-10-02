//! 카탈로그별 UI 상태. 편집 정본과 독립적인 버전·원자적 교체·동시 실행 충돌 보호.
use crate::{export, view::ViewState};
use photo_catalog::{Filter, SortKey, Source};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 64 * 1024;
/// 현재 작업 공간 형식. v10은 라이브러리 소스(가져오기·폴더·컬렉션) 범위를 더했다.
pub const VERSION: u32 = 11;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(remote = "Source")]
enum StoredSource {
    All,
    Import(i64),
    Folder { path: String, recursive: bool },
    Collection(i64),
}

/// 스마트 컬렉션 조건 문자열의 형식 버전.
pub const SMART_FILTER_VERSION: u32 = 1;

/// 스마트 컬렉션에 저장하는 검색 조건. 작업 공간과 같은 `Filter` 직렬화를 쓴다.
#[derive(Serialize, Deserialize)]
struct SmartFilter {
    version: u32,
    #[serde(with = "StoredFilter")]
    filter: Filter,
}

/// 검색 조건을 스마트 컬렉션 조건 문자열(버전 포함 JSON)로 만든다.
pub fn encode_smart_filter(filter: &Filter) -> String {
    serde_json::to_string(&SmartFilter {
        version: SMART_FILTER_VERSION,
        filter: filter.clone(),
    })
    .unwrap_or_default()
}

/// 조건 문자열을 읽는다. 모르는 버전·잘못된 JSON은 적용하지 않는다.
pub fn decode_smart_filter(text: &str) -> Result<Filter, String> {
    let stored: SmartFilter = serde_json::from_str(text)
        .map_err(|_| "스마트 컬렉션 조건을 읽을 수 없습니다.".to_string())?;
    if stored.version != SMART_FILTER_VERSION {
        return Err(format!(
            "이 빌드가 모르는 스마트 컬렉션 조건 버전({})입니다.",
            stored.version
        ));
    }
    Ok(stored.filter)
}

/// 소스 필드가 없는 v9 이하 JSON은 카탈로그 전체로 읽는다.
fn all_source() -> Source {
    Source::All
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(remote = "SortKey")]
enum StoredSort {
    Path,
    FileName,
    Captured,
    Imported,
    Rating,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(remote = "Filter", default)]
struct StoredFilter {
    #[serde(with = "StoredSort")]
    sort: SortKey,
    descending: bool,
    text: String,
    rating_min: u8,
    flag: Option<i8>,
    label: Option<String>,
    date_from: String,
    date_to: String,
    iso_min: u32,
    iso_max: u32,
    lens: String,
    #[serde(with = "StoredSource", default = "all_source")]
    source: Source,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(default = "unsupported_version")]
    pub version: u32,
    pub catalog: PathBuf,
    pub current: Option<String>,
    pub library: bool,
    #[serde(with = "StoredFilter")]
    pub filter: Filter,
    pub offset: u32,
    pub selected: Vec<String>,
    pub panel_open: bool,
    pub layout: crate::workspace_ui::Preferences,
    pub hsl_band: usize,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub native: bool,
    pub export: export::Options,
    pub recent_directory: Option<PathBuf>,
    pub copy_groups: [bool; 4],
    #[serde(default)]
    pub copy_lens: bool,
    #[serde(default)]
    pub copy_denoise: bool,
    #[serde(default)]
    pub copy_sharpen: bool,
    #[serde(default)]
    pub copy_masks: bool,
    pub preset_browser: crate::preset_browser::Preferences,
    pub user_preset_browser: crate::user_preset_browser::Preferences,
    /// 사용자 출력 프리셋(F2). 이전 작업 공간에는 없어 빈 목록이다.
    #[serde(default)]
    pub export_presets: Vec<export::ExportPreset>,
    /// lensfun 자료 폴더(G8). 이전 작업 공간에는 없다.
    #[serde(default)]
    pub lensfun_folder: Option<PathBuf>,
}
/// 버전 표시가 빠진 과거/수동 설정은 현재 버전으로 간주하지 않는다.
fn unsupported_version() -> u32 {
    0
}

impl Default for State {
    /// UI 저장이 없는 카탈로그는 라이브러리·중립 보기로 시작한다.
    fn default() -> Self {
        Self {
            version: VERSION,
            catalog: PathBuf::new(),
            current: None,
            library: true,
            filter: Filter::default(),
            offset: 0,
            selected: Vec::new(),
            panel_open: true,
            layout: Default::default(),
            hsl_band: 0,
            zoom: 1.0,
            pan: [0.0; 2],
            native: false,
            export: export::Options::default(),
            recent_directory: None,
            copy_groups: [true, true, true, false],
            copy_lens: false,
            copy_denoise: false,
            copy_sharpen: false,
            copy_masks: false,
            preset_browser: Default::default(),
            user_preset_browser: Default::default(),
            export_presets: Vec::new(),
            lensfun_folder: None,
        }
    }
}
impl State {
    /// JSON이 유효해도 예상 밖 범위·미래 버전은 적용하지 않는다.
    fn validate(&self) -> Result<(), String> {
        if !(1..=VERSION).contains(&self.version)
            || (self.version < 11
                && (self.layout.grid_density != 1
                    || self.layout.grid_details
                    || self.layout.solo
                    || self.layout.category > 4))
            || (self.version < 10 && self.filter.source != Source::All)
            || !self.layout.valid()
            || (self.version < 8 && self.layout != Default::default())
            || (self.version < 9 && self.copy_masks)
            || (self.version < 7 && self.copy_sharpen)
            || (self.version < 6 && self.copy_denoise)
            || (self.version < 4 && self.copy_lens)
            || (self.version < 5 && self.export.format == export::Format::Tiff16)
            || !self.preset_browser.valid()
            || !self.user_preset_browser.valid()
            || self.selected.len() > 100
            || !self.offset.is_multiple_of(100)
            // 0~5는 기본 여섯 밴드, 6·7은 주황·보라(roadmap_131 E2)다.
            || self.hsl_band >= 8
            || !self.zoom.is_finite()
            || !(0.1..=16.0).contains(&self.zoom)
            || self
                .pan
                .iter()
                .any(|v| !v.is_finite() || v.abs() > 1_000_000.0)
            || self.filter.rating_min > 5
            || self.filter.flag.is_some_and(|v| !(-1..=1).contains(&v))
            || self
                .current
                .iter()
                .chain(self.selected.iter())
                .any(|id| photo_catalog::PhotoId::parse(id).is_none())
            || !export::valid_options(&self.export)
            || !export::valid_presets(&self.export_presets)
        {
            return Err("작업 공간 설정 버전 또는 값이 지원 범위를 벗어났습니다.".into());
        }
        Ok(())
    }

    /// 사진을 성공적으로 연 다음에만 해당 사진의 보기를 적용한다.
    pub fn view(&self) -> ViewState {
        ViewState {
            zoom: self.zoom,
            pan: egui::vec2(self.pan[0], self.pan[1]),
            native: self.native,
        }
    }
}

/// 현재 UI 상태를 지정한 카탈로그에 결합한 이동 묶음용 JSON으로 만든다.
pub fn portable_bytes(state: &State, catalog: &Path) -> Result<Vec<u8>, String> {
    let mut state = state.clone();
    state.version = VERSION;
    state.catalog = fs::canonicalize(catalog).unwrap_or_else(|_| catalog.to_path_buf());
    state.validate()?;
    let bytes = serde_json::to_vec_pretty(&state).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("작업 공간 설정이 64KiB를 넘습니다.".into());
    }
    Ok(bytes)
}

/// 이동 묶음의 v1~v8 작업 공간을 검증하고 새 카탈로그 경로로 재결합한다.
pub fn restore_portable(bytes: &[u8], catalog: &Path) -> Result<Vec<u8>, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("작업 공간 설정이 64KiB를 넘습니다.".into());
    }
    let mut state: State = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    state.validate()?;
    state.catalog = catalog.to_path_buf();
    serde_json::to_vec_pretty(&state).map_err(|error| error.to_string())
}

pub struct Store {
    catalog: PathBuf,
    path: PathBuf,
    expected: Option<Vec<u8>>,
    writable: bool,
}
impl Store {
    /// 설정 실패는 경고로 반환하고 파일 원문은 이번 실행에서 덮지 않는다.
    pub fn open(catalog: &Path) -> (Self, Result<Option<State>, String>) {
        let catalog = fs::canonicalize(catalog).unwrap_or_else(|_| catalog.to_path_buf());
        let path = catalog.with_file_name(format!(
            "{}.workspace.json",
            catalog.file_name().unwrap_or_default().to_string_lossy()
        ));
        let mut store = Self {
            catalog,
            path,
            expected: None,
            writable: false,
        };
        let result = store.read().and_then(|bytes| {
            store.expected = bytes.clone();
            bytes
                .map(|bytes| {
                    let state: State = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                    state.validate()?;
                    if state.catalog != store.catalog {
                        return Err("다른 카탈로그의 작업 공간 설정입니다.".into());
                    }
                    Ok(state)
                })
                .transpose()
        });
        store.writable = result.is_ok();
        (store, result)
    }

    /// 크기를 제한한 읽기로 손상·악의적 대형 설정의 메모리 증가를 막는다.
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        match fs::File::open(&self.path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() as u64 > MAX_BYTES {
                    return Err("작업 공간 설정이 64KiB를 넘습니다.".into());
                }
                Ok(Some(bytes))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    /// 편집 커밋 이후 동일 디렉터리 임시 파일을 sync하고 교체한다. 실패 시 이전 파일을 유지한다.
    pub fn save(&mut self, state: &State) -> Result<(), String> {
        if !self.writable {
            return Err("읽지 못한 작업 공간 설정을 보존했습니다.".into());
        }
        let mut state = state.clone();
        state.catalog = self.catalog.clone();
        state.validate()?;
        state.version = VERSION;
        let bytes = serde_json::to_vec_pretty(&state).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("작업 공간 설정이 64KiB를 넘습니다.".into());
        }
        let lock_path = self.path.with_extension("json.lock");
        let lock = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
            .map_err(|e| format!("작업 공간 저장 잠금 실패: {e}"))?;
        let result = (|| {
            if self.read()? != self.expected {
                return Err("다른 실행이 변경한 작업 공간 설정을 보존했습니다.".into());
            }
            let mut temp = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())
                .map_err(|e| e.to_string())?;
            temp.write_all(&bytes)
                .and_then(|()| temp.as_file().sync_all())
                .map_err(|e| e.to_string())?;
            temp.persist(&self.path).map_err(|e| e.to_string())?;
            self.expected = Some(bytes);
            Ok(())
        })();
        drop(lock);
        let _ = fs::remove_file(lock_path);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// v1~v7의 누락 배치는 기본값이고 v8 이행·이동 묶음·재시작은 새 배치를 유지한다.
    #[test]
    fn layout_migration_portable_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let path = db.with_file_name("catalog.sqlite.workspace.json");
        for version in 1..=7 {
            let mut value = serde_json::to_value(State {
                version,
                catalog: db.clone(),
                ..Default::default()
            })
            .unwrap();
            value.as_object_mut().unwrap().remove("layout");
            fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
            let (mut store, loaded) = Store::open(&db);
            let mut loaded = loaded.unwrap().unwrap();
            assert_eq!(loaded.layout, Default::default());
            store.save(&loaded).unwrap();
            loaded.version = 8;
            loaded.layout = crate::workspace_ui::Preferences {
                panel_width: 401.0,
                filmstrip: false,
                category: 4,
                batch_tools: true,
                ..Default::default()
            };
            store.save(&loaded).unwrap();
            assert_eq!(Store::open(&db).1.unwrap().unwrap().layout, loaded.layout);
            let bytes = portable_bytes(&loaded, &db).unwrap();
            let relocated = dir.path().join("moved.sqlite");
            let bytes = restore_portable(&bytes, &relocated).unwrap();
            let restored: State = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(restored.catalog, relocated);
            assert_eq!(restored.layout, loaded.layout);
            assert_eq!(restored.version, VERSION);
        }
    }

    /// 잘못된 배치/구버전 위장·잠금·다른 writer 실패는 새 설정과 기존 파일 모두 보호한다.
    #[test]
    fn invalid_layout_and_conflict_preserve_original() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let (mut store, _) = Store::open(&db);
        let mut state = State::default();
        state.layout.panel_width = 400.0;
        state.layout.category = 4;
        store.save(&state).unwrap();
        let before = fs::read(&store.path).unwrap();
        for width in [f32::NAN, f32::INFINITY, 0.0, 279.0, 481.0] {
            let mut invalid = state.clone();
            invalid.layout.panel_width = width;
            assert!(store.save(&invalid).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), before);
        }
        let mut invalid = state.clone();
        invalid.layout.category = 6;
        assert!(store.save(&invalid).is_err());
        invalid = state.clone();
        invalid.version = 7;
        assert!(store.save(&invalid).is_err());
        let mut corrupt: serde_json::Value = serde_json::from_slice(&before).unwrap();
        corrupt["layout"]["category"] = 6.into();
        let bytes = serde_json::to_vec(&corrupt).unwrap();
        fs::write(&store.path, &bytes).unwrap();
        let (mut blocked, loaded) = Store::open(&db);
        assert!(loaded.is_err());
        assert!(blocked.save(&state).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), bytes);
    }

    /// 한글 경로·필터·보기·출력 설정 왕복과 다른 실행의 변경 보존을 확인한다.
    #[test]
    fn roundtrip_and_concurrent_writer() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("사진.sqlite");
        fs::write(&db, b"database untouched").unwrap();
        let (mut a, loaded) = Store::open(&db);
        assert!(loaded.unwrap().is_none());
        let (mut b, _) = Store::open(&db);
        let mut state = State {
            zoom: 2.0,
            pan: [42.0, -31.0],
            offset: 100,
            ..Default::default()
        };
        state.filter.text = "서울".into();
        state.filter.sort = SortKey::Rating;
        state.export.long_edge = 1600;
        state.export.name_template = "{date}_{seq}".into();
        state.export_presets = vec![export::ExportPreset {
            name: "웹".into(),
            options: state.export.clone(),
        }];
        a.save(&state).unwrap();
        assert!(b.save(&State::default()).is_err());
        let (_, loaded) = Store::open(&db);
        let loaded = loaded.unwrap().unwrap();
        assert_eq!(loaded.filter, state.filter);
        assert_eq!(loaded.view().pan, egui::vec2(42.0, -31.0));
        assert_eq!(loaded.export.long_edge, 1600);
        assert_eq!(loaded.export.name_template, "{date}_{seq}");
        assert_eq!(loaded.export_presets, state.export_presets);
        let bad = State {
            export_presets: vec![export::ExportPreset {
                name: " ".into(),
                options: export::Options::default(),
            }],
            ..Default::default()
        };
        assert!(bad.validate().is_err(), "빈 이름 프리셋 거부");
        assert_eq!(loaded.offset, 100);
        assert_eq!(fs::read(db).unwrap(), b"database untouched");
    }

    /// 손상·이전/미래 버전·다른 카탈로그·범위 초과·큰 파일을 거부하고 원문을 보존한다.
    #[test]
    fn invalid_state_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        fs::write(&db, b"db").unwrap();
        let (store, _) = Store::open(&db);
        let good = State {
            catalog: fs::canonicalize(&db).unwrap(),
            ..Default::default()
        };
        let mut missing_version = serde_json::to_value(&good).unwrap();
        missing_version.as_object_mut().unwrap().remove("version");
        let mut variants = vec![
            serde_json::to_vec(&missing_version).unwrap(),
            b"{".to_vec(),
            vec![b' '; MAX_BYTES as usize + 1],
        ];
        for version in [0, VERSION + 1] {
            variants.push(
                serde_json::to_vec(&State {
                    version,
                    ..good.clone()
                })
                .unwrap(),
            );
        }
        variants.push(
            serde_json::to_vec(&State {
                catalog: dir.path().join("other"),
                ..good.clone()
            })
            .unwrap(),
        );
        variants.push(
            serde_json::to_vec(&State {
                zoom: 0.0,
                ..good.clone()
            })
            .unwrap(),
        );
        for bytes in variants {
            fs::write(&store.path, &bytes).unwrap();
            let (mut store, loaded) = Store::open(&db);
            assert!(loaded.is_err());
            assert!(store.save(&good).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), bytes);
        }
    }

    /// 중단 뒤 잠금·쓰기 거부가 기존 설정과 DB를 변경하지 않는다.
    #[test]
    fn interrupted_writer_and_readonly_directory() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        fs::write(&db, b"db").unwrap();
        let (mut store, _) = Store::open(&db);
        store.save(&State::default()).unwrap();
        let before = fs::read(&store.path).unwrap();
        let lock = store.path.with_extension("json.lock");
        fs::write(&lock, b"interrupted").unwrap();
        assert!(store.save(&State::default()).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), before);
        fs::remove_file(lock).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
            let result = store.save(&State::default());
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
            assert!(result.is_err());
            assert_eq!(fs::read(&store.path).unwrap(), before);
        }
    }
}

#[cfg(test)]
mod preset_tests {
    use super::*;
    use crate::preset_browser::{Preferences, Reference};

    /// v1은 빈 목록으로 읽고 정상 저장에서 v3로 이행하며 카탈로그/원문 충돌 보호를 유지한다.
    #[test]
    fn legacy_upgrade_and_presets_survive_restart_with_conflict_protection() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        fs::write(&db, b"db").unwrap();
        let canonical = fs::canonicalize(&db).unwrap();
        let path = db.with_file_name("db.workspace.json");
        let mut legacy = serde_json::to_value(State {
            version: 1,
            catalog: canonical,
            ..Default::default()
        })
        .unwrap();
        legacy.as_object_mut().unwrap().remove("preset_browser");
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let (mut first, loaded) = Store::open(&db);
        let loaded = loaded.unwrap().unwrap();
        assert_eq!(loaded.version, 1);
        assert_eq!(loaded.preset_browser, Preferences::default());
        first.save(&loaded).unwrap();
        assert_eq!(Store::open(&db).1.unwrap().unwrap().version, VERSION);
        let (mut other, _) = Store::open(&db);
        let mut state = State::default();
        state.preset_browser.toggle(3);
        state.preset_browser.applied(1, 37);
        first.save(&state).unwrap();
        let (_, loaded) = Store::open(&db);
        let loaded = loaded.unwrap().unwrap();
        assert_eq!(loaded.version, VERSION);
        assert_eq!(loaded.preset_browser, state.preset_browser);
        let bytes = fs::read(&path).unwrap();
        assert!(other.save(&State::default()).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let mut invalid = state;
        invalid.preset_browser.favorites = vec![Reference::of(0); 17];
        assert!(first.save(&invalid).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let different = dir.path().join("other");
        fs::write(&different, b"db").unwrap();
        fs::copy(&path, different.with_file_name("other.workspace.json")).unwrap();
        let (mut store, result) = Store::open(&different);
        assert!(result.is_err());
        assert!(store.save(&State::default()).is_err());
    }
}

#[cfg(test)]
mod tiff_tests {
    use super::*;
    /// TIFF 비트 깊이는 형식 자체에 고정하며 v5 재개·v1~4 거부를 확인한다.
    #[test]
    fn tiff_workspace_version_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut state = State::default();
        state.export.format = export::Format::Tiff16;
        assert!(state.validate().is_ok());
        for version in 1..5 {
            state.version = version;
            assert!(state.validate().is_err());
        }
        state.version = VERSION;
        let (mut store, _) = Store::open(&db);
        store.save(&state).unwrap();
        assert_eq!(
            Store::open(&db).1.unwrap().unwrap().export.format,
            export::Format::Tiff16
        );
    }
}

#[cfg(test)]
mod source_tests {
    use super::*;

    /// v10은 라이브러리 범위를 재시작 후에도 복원하고, v9 이하 JSON은 전체 범위로 읽으며
    /// v9 표시에 범위가 붙은 값(수동 편집)은 거부한다.
    #[test]
    fn library_source_round_trips_and_old_versions_read_as_all() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite");
        let mut state = State::default();
        for source in [
            Source::Import(3),
            Source::Folder {
                path: "C:\\사진\\2026\\".into(),
                recursive: false,
            },
            Source::Collection(7),
        ] {
            state.filter.source = source.clone();
            let (mut store, _) = Store::open(&db);
            store.save(&state).unwrap();
            let loaded = Store::open(&db).1.unwrap().unwrap();
            assert_eq!(loaded.filter.source, source);
            assert_eq!(loaded.version, VERSION);
        }
        let mut old = serde_json::to_value(&state).unwrap();
        old["version"] = 9.into();
        old["filter"].as_object_mut().unwrap().remove("source");
        let parsed: State = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(parsed.filter.source, Source::All);
        assert!(parsed.validate().is_ok());
        old["filter"]["source"] = serde_json::json!({"Collection": 7});
        let tagged: State = serde_json::from_value(old).unwrap();
        assert!(tagged.validate().is_err());
    }
}

#[cfg(test)]
mod smart_filter_tests {
    use super::*;

    /// 스마트 컬렉션 조건은 범위·검색·정렬을 모두 왕복하고, 모르는 버전·깨진 문자열은 적용하지 않는다.
    #[test]
    fn smart_filter_round_trips_and_rejects_unknown_versions() {
        let filter = Filter {
            sort: SortKey::Captured,
            descending: true,
            text: "제주".into(),
            rating_min: 4,
            flag: Some(1),
            label: Some("인화".into()),
            date_from: "2026-09-01".into(),
            date_to: "2026-09-30".into(),
            iso_min: 100,
            iso_max: 3200,
            lens: "35mm".into(),
            source: Source::Folder {
                path: "D:\\사진\\".into(),
                recursive: true,
            },
        };
        let text = encode_smart_filter(&filter);
        assert!(text.len() <= photo_catalog::SMART_FILTER_LIMIT);
        assert_eq!(decode_smart_filter(&text).unwrap(), filter);
        let future = text.replacen("\"version\":1", "\"version\":2", 1);
        assert!(decode_smart_filter(&future).unwrap_err().contains("버전"));
        assert!(decode_smart_filter("{").is_err());
        // 필드가 빠진 조건은 기본값으로 채운다(나중 빌드가 필드를 더해도 이전 조건을 읽는다).
        let partial = decode_smart_filter(r#"{"version":1,"filter":{"rating_min":3}}"#).unwrap();
        assert_eq!(partial.rating_min, 3);
        assert_eq!(partial.source, Source::All);
    }
}

#[cfg(test)]
mod workflow_preferences_tests {
    use super::*;

    /// v10의 누락 필드는 기본 보기로 읽고 새 설정은 v11로만 저장·이동·재시작한다.
    #[test]
    fn old_layout_migrates_and_new_view_preferences_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let (store, _) = Store::open(&db);
        let mut old = serde_json::to_value(State {
            version: 10,
            catalog: db.clone(),
            ..Default::default()
        })
        .unwrap();
        for field in ["grid_density", "grid_details", "solo"] {
            old["layout"].as_object_mut().unwrap().remove(field);
        }
        fs::write(&store.path, serde_json::to_vec(&old).unwrap()).unwrap();
        let (mut store, loaded) = Store::open(&db);
        let mut state = loaded.unwrap().unwrap();
        assert_eq!(state.layout.grid_density, 1);
        assert!(!state.layout.grid_details && !state.layout.solo);
        state.version = VERSION;
        state.layout.grid_density = 2;
        state.layout.grid_details = true;
        state.layout.solo = true;
        state.layout.category = 5;
        store.save(&state).unwrap();
        let saved = fs::read(&store.path).unwrap();
        assert_eq!(Store::open(&db).1.unwrap().unwrap().layout, state.layout);
        let moved = dir.path().join("moved");
        let bytes = restore_portable(&portable_bytes(&state, &db).unwrap(), &moved).unwrap();
        assert_eq!(
            serde_json::from_slice::<State>(&bytes).unwrap().layout,
            state.layout
        );
        for bad in [3, u8::MAX] {
            state.layout.grid_density = bad;
            assert!(store.save(&state).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), saved);
        }
        state.layout.grid_density = 2;
        state.version = 10;
        assert!(store.save(&state).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), saved);
    }
}
