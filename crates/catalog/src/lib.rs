//! 로컬 SQLite 카탈로그. DB 저장 성공과 외부 XMP 동기화 성공은 별개다.
//!
//! 파일 I/O와 SQLite는 photo-core 밖에 둔다. UI에서는 전용 작업 스레드가 소유한다.
#![forbid(unsafe_code)]
pub mod cache;
mod codec;
mod integrity;
pub use integrity::{DatabaseCheck, DatabaseIntegrity};
mod recovery;
pub use recovery::{
    RelinkProof, RelinkSource, SourceStatus, XmpChoice, XmpResolution, XmpReviewSource,
    verify_relink_candidate,
};
mod sync;
pub mod xmp;
pub use sync::{
    RAW_EXTENSIONS, SyncReport, SyncStatus, XmpRebuildSource, preflight_xmp_rebuild, read_sidecar,
};

use photo_core::{
    capture::{CaptureMetadata, CaptureTime},
    edit::EditSpec,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{
    fmt,
    path::{Path, PathBuf},
    time::Duration,
};

/// 카탈로그 API 결과.
pub type Result<T> = std::result::Result<T, CatalogError>;

/// 저장·복원 실패. 충돌은 최신 편집을 읽어 해결하며 덮어쓰지 않는다.
#[derive(Debug)]
pub enum CatalogError {
    /// SQLite 트랜잭션 또는 파일 구조 오류.
    Sql(rusqlite::Error),
    /// 파일 접근 오류.
    Io(std::io::Error),
    /// 사진 또는 편집 버전이 이미 바뀌었다.
    Conflict,
    /// 같은 경로의 원본 변경이 감지되어 기존 편집 연결을 보류한다.
    SourceChanged,
    /// 해당 사진이 없다.
    NotFound,
    /// 다른 앱 또는 미래 스키마의 DB다.
    UnsupportedDatabase,
    /// 잘못된 저장 데이터 또는 지원하지 않는 입력.
    InvalidData(String),
}
impl fmt::Display for CatalogError {
    /// UI와 로그에 데이터 손실 없이 실패한 이유를 제공한다.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sql(e) => write!(f, "카탈로그 오류: {e}"),
            Self::Io(e) => write!(f, "파일 오류: {e}"),
            Self::Conflict => {
                f.write_str("다른 작업이 먼저 저장했습니다. 최신 편집을 다시 읽으세요.")
            }
            Self::SourceChanged => {
                f.write_str("원본 파일이 변경되었습니다. 기존 편집을 보존하고 재연결을 보류합니다.")
            }
            Self::NotFound => f.write_str("카탈로그에 사진이 없습니다."),
            Self::UnsupportedDatabase => f.write_str("이 앱의 지원 가능한 카탈로그가 아닙니다."),
            Self::InvalidData(e) => write!(f, "카탈로그 데이터 오류: {e}"),
        }
    }
}
impl std::error::Error for CatalogError {}
impl From<rusqlite::Error> for CatalogError {
    /// SQLite 오류를 보존한다.
    fn from(e: rusqlite::Error) -> Self {
        Self::Sql(e)
    }
}
impl From<std::io::Error> for CatalogError {
    /// I/O 오류를 보존한다.
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// 파일 경로와 독립적인 카탈로그 내부 사진 ID.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PhotoId(String);
impl PhotoId {
    /// 저장된 불투명 ID를 검증한다. 경로 등록이나 정본 변경은 수행하지 않는다.
    pub fn parse(value: &str) -> Option<Self> {
        (value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| Self(value.to_owned()))
    }

    /// 진단·캐시 키에 사용하는 불투명 식별자다.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 임포트에서 확보한 카메라·촬영 메타데이터.
#[derive(Clone, Debug, Default)]
pub struct PhotoMetadata {
    /// 카메라 제조사.
    pub make: String,
    /// 카메라 모델.
    pub model: String,
    /// 원본 유효 폭. 아직 읽지 않았으면 0.
    pub width: u32,
    /// 원본 유효 높이. 아직 읽지 않았으면 0.
    pub height: u32,
    /// None은 아직 미수집, Some 안의 None 값은 수집했으나 해당 필드 미보고다.
    pub capture: Option<CaptureMetadata>,
}

/// 선별 값. 별점과 선택/거부는 서로 다른 의미다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// 별점 0~5.
    pub rating: u8,
    /// 거부 -1, 미지정 0, 선택 1.
    pub flag: i8,
    /// 색 이름으로 제한하지 않는 사용자 라벨(최대 256 문자).
    pub label: String,
}

/// 질의 정렬 키. 입력 문자열을 SQL에 삽입하지 않는다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Path,
    FileName,
    Captured,
    Imported,
    Rating,
}

impl SortKey {
    /// UI와 측정 로그가 공유하는 정렬 이름이다.
    pub fn label(self) -> &'static str {
        match self {
            Self::Path => "경로",
            Self::FileName => "파일명",
            Self::Captured => "촬영일",
            Self::Imported => "가져온 시간",
            Self::Rating => "별점",
        }
    }

    /// 누락 값은 방향과 무관하게 마지막, 동점은 경로·ID 오름차순이다.
    fn order(self, descending: bool) -> String {
        let column = match self {
            Self::Path => "l.path",
            Self::FileName => "p.file_name",
            Self::Captured => "p.shot_local",
            Self::Imported => "p.imported_ms",
            Self::Rating => "s.rating",
        };
        let direction = if descending { "DESC" } else { "ASC" };
        format!("{column} IS NULL ASC,{column} {direction},l.path ASC,p.id ASC")
    }
}

/// 소량 라이브러리 검색 조건. 문자열 검색은 파일명·경로·카메라·라벨에 적용한다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub sort: SortKey,
    pub descending: bool,
    pub text: String,
    pub rating_min: u8,
    pub flag: Option<i8>,
    pub label: Option<String>,
    /// 카메라 현지 날짜 포함 범위. 빈 값은 제한하지 않는다.
    pub date_from: String,
    pub date_to: String,
    /// ISO 포함 범위. 0은 제한하지 않는다.
    pub iso_min: u32,
    pub iso_max: u32,
    /// 렌즈 이름의 문자 검색. 빈 값은 제한하지 않는다.
    pub lens: String,
}

/// 같은 SQLite 읽기 스냅숏의 검색 결과와 전체 수.
pub struct Page {
    pub photos: Vec<Photo>,
    pub total: u64,
}

/// 재시작 후 복원할 한 사진의 정본.
#[derive(Clone, Debug)]
pub struct Photo {
    /// 안정 ID.
    pub id: PhotoId,
    /// 마지막으로 확인한 원본 위치.
    pub path: PathBuf,
    /// 메타데이터.
    pub metadata: PhotoMetadata,
    /// 현재 편집 버전. 저장할 때 이 값을 함께 전달한다.
    pub revision: i64,
    /// 정본 편집 명세.
    pub spec: EditSpec,
    /// 선별 값.
    pub selection: Selection,
    /// 마지막 확인 당시 원본이 연결되어 있었는지 여부.
    pub online: bool,
    /// XMP 상태: pending/synced/conflict/failed.
    pub sync_state: String,
    /// 마지막 XMP 판독·동기화 오류. 정본 편집의 저장 실패와 구분한다.
    pub sync_error: Option<String>,
}

/// 카탈로그 연결. 스레드 간 공유하지 않고 작업 스레드가 소유한다.
pub struct Catalog {
    connection: Connection,
    migration_backup: Option<PathBuf>,
}

const APPLICATION_ID: i64 = 1346913329;
const SCHEMA_VERSION: i64 = 5;
const PHOTO_QUERY: &str = "SELECT p.id,l.path,p.make,p.model,p.width,p.height,e.revision,e.payload,
    s.rating,s.flag,s.label,l.online,x.state,x.last_error,
    p.capture_read,p.iso,p.exposure_seconds,p.aperture,p.focal_length_mm,p.lens,p.shot_original,p.offset_original,p.capture_flags,p.capture_errors FROM photos p
    JOIN locations l ON l.photo_id=p.id JOIN edits e ON e.photo_id=p.id
    JOIN selections s ON s.photo_id=p.id JOIN xmp_sync x ON x.photo_id=p.id";
const FILTER_CLAUSE: &str = " WHERE s.rating>=?1 AND (?2 IS NULL OR s.flag=?2) AND (?3 IS NULL OR s.label=?3)
    AND (?4='' OR instr(lower(l.path),lower(?4))>0 OR instr(lower(p.make || ' ' || p.model),lower(?4))>0 OR instr(lower(s.label),lower(?4))>0)
    AND (?5='' OR p.shot_local>=?5 || 'T00:00:00') AND (?6='' OR p.shot_local<=?6 || 'T23:59:59')
    AND (?7=0 OR p.iso>=?7) AND (?8=0 OR p.iso<=?8)
    AND (?9='' OR instr(lower(p.lens),lower(?9))>0)";

impl Catalog {
    /// DB를 열거나 최신 스키마로 초기화한다. 이전 버전은 백업 후 이행한다.
    pub fn open(path: &Path) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_millis(250))?;
        let application: i64 =
            connection.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let tables: i64 =
            connection.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
        let empty = application == 0 && version == 0 && tables == 0;
        if !empty && (application != APPLICATION_ID || !(1..=SCHEMA_VERSION).contains(&version)) {
            return Err(CatalogError::UnsupportedDatabase);
        }
        connection.pragma_update(None, "foreign_keys", "ON")?;
        let mode: String = connection.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        if mode != "wal" {
            return Err(CatalogError::InvalidData(
                "WAL을 사용할 수 없는 위치입니다.".into(),
            ));
        }
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.pragma_update(None, "cache_size", -16384)?;
        if empty {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.execute_batch(include_str!("migrations/0002_capture.sql"))?;
            migrate_sort(&tx)?;
            tx.execute_batch(include_str!("migrations/0005_explore.sql"))?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        let mut catalog = Self {
            connection,
            migration_backup: None,
        };
        if !empty && version < SCHEMA_VERSION {
            let suffix: String =
                catalog
                    .connection
                    .query_row("SELECT lower(hex(randomblob(8)))", [], |r| r.get(0))?;
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let backup = parent.join(format!(
                ".photo-catalog-before-v{SCHEMA_VERSION}-{suffix}.sqlite"
            ));
            catalog.backup(&backup)?;
            let tx = catalog
                .connection
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
            if current == 1 {
                tx.execute_batch(include_str!("migrations/0002_capture.sql"))?;
            }
            if matches!(current, 1 | 2) {
                migrate_sort(&tx)?;
            } else if !(3..=SCHEMA_VERSION).contains(&current) {
                return Err(CatalogError::UnsupportedDatabase);
            }
            if current < SCHEMA_VERSION {
                tx.execute_batch(include_str!("migrations/0005_explore.sql"))?;
            }
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
            catalog.migration_backup = Some(backup);
        }
        Ok(catalog)
    }

    /// 이번 열기에서 스키마 이행 전에 만든 백업 위치. 기존 파일은 덮어쓰지 않는다.
    pub fn migration_backup(&self) -> Option<&Path> {
        self.migration_backup.as_deref()
    }

    /// 기존 원본을 등록한다. 같은 정규 경로 재등록은 편집·선별 값을 초기화하지 않는다.
    pub fn register(&mut self, path: &Path, metadata: &PhotoMetadata) -> Result<Photo> {
        validate_capture(metadata.capture.as_ref())?;
        let path = std::fs::canonicalize(path)?;
        let path_text = path
            .to_str()
            .ok_or_else(|| CatalogError::InvalidData("UTF-8로 표현할 수 없는 경로".into()))?;
        let stat = std::fs::metadata(&path)?;
        if !stat.is_file() {
            return Err(CatalogError::InvalidData("일반 파일이 아닙니다.".into()));
        }
        let modified_stamp = match stat.modified()?.duration_since(std::time::UNIX_EPOCH) {
            Ok(duration) => duration.as_nanos().to_string(),
            Err(error) => format!("-{}", error.duration().as_nanos()),
        };
        let size = i64::try_from(stat.len())
            .map_err(|_| CatalogError::InvalidData("파일이 너무 큽니다.".into()))?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found: Option<(String, i64, String, bool)> = tx
            .query_row(
                "SELECT photo_id,byte_size,modified_stamp,online FROM locations WHERE path=?1",
                [path_text],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let id = match found {
            Some((id, old_size, old_stamp, online)) => {
                if !online || size != old_size || modified_stamp != old_stamp {
                    return Err(CatalogError::SourceChanged);
                }
                id
            }
            None => {
                let id: String =
                    tx.query_row("INSERT INTO photos(imported_ms) VALUES(CAST(unixepoch('subsec') * 1000 AS INTEGER)) RETURNING id", [], |r| {
                        r.get(0)
                    })?;
                tx.execute(
                    "INSERT INTO locations(photo_id,path,byte_size,modified_stamp) VALUES(?1,?2,?3,?4)",
                    params![id, path_text, size, modified_stamp],
                )?;
                tx.execute(
                    "INSERT INTO edits(photo_id,payload) VALUES(?1,?2)",
                    params![id, codec::encode(&EditSpec::neutral())],
                )?;
                tx.execute("INSERT INTO selections(photo_id) VALUES(?1)", [&id])?;
                tx.execute("INSERT INTO xmp_sync(photo_id) VALUES(?1)", [&id])?;
                id
            }
        };
        tx.execute(
            "UPDATE photos SET make=?2,model=?3,width=?4,height=?5,file_name=?6 WHERE id=?1",
            params![
                id,
                metadata.make,
                metadata.model,
                metadata.width,
                metadata.height,
                path.file_name().and_then(|name| name.to_str())
            ],
        )?;
        let capture = metadata.capture.clone().unwrap_or_default();
        tx.execute(
            "UPDATE photos SET capture_read=?2,iso=?3,exposure_seconds=?4,aperture=?5,focal_length_mm=?6,lens=?7,shot_original=?8,offset_original=?9,shot_local=?10,shot_offset_minutes=?11,capture_flags=?12,capture_errors=?13 WHERE id=?1",
            params![id, metadata.capture.is_some(), capture.iso, capture.exposure_seconds, capture.aperture,
                capture.focal_length_mm, capture.lens, capture.time.original, capture.time.offset_original,
                capture.time.local, capture.time.offset_minutes, capture.time.source_flags, capture.errors.join("\n")],
        )?;
        tx.execute(
            "UPDATE locations SET online=1,byte_size=?2 WHERE photo_id=?1",
            params![id, size],
        )?;
        tx.commit()?;
        self.load(&PhotoId(id))
    }

    /// 편집·선별·XMP 동기화 대기를 같은 트랜잭션에 저장한다.
    pub fn save(
        &mut self,
        id: &PhotoId,
        expected_revision: i64,
        spec: &EditSpec,
        selection: &Selection,
    ) -> Result<i64> {
        validate_selection(selection)?;
        let next = expected_revision
            .checked_add(1)
            .filter(|_| expected_revision >= 0)
            .ok_or_else(|| CatalogError::InvalidData("편집 버전 범위 오류".into()))?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let count = tx.execute(
            "UPDATE edits SET payload=?3,revision=?4 WHERE photo_id=?1 AND revision=?2",
            params![id.0, expected_revision, codec::encode(spec), next],
        )?;
        if count != 1 {
            return Err(CatalogError::Conflict);
        }
        tx.execute(
            "UPDATE selections SET rating=?2,flag=?3,label=?4 WHERE photo_id=?1",
            params![id.0, selection.rating, selection.flag, selection.label],
        )?;
        tx.execute(
            "UPDATE xmp_sync SET state='pending',last_error=NULL WHERE photo_id=?1",
            [&id.0],
        )?;
        tx.commit()?;
        Ok(next)
    }

    /// 최초 등록 직후에만 XMP의 편집과 원문 기준을 가져온다. 재실행은 DB를 우선한다.
    pub fn initialize_edit(
        &mut self,
        id: &PhotoId,
        spec: &EditSpec,
        baseline: Option<&[u8]>,
        warning: Option<&str>,
    ) -> Result<Photo> {
        self.initialize_state(id, spec, &Selection::default(), baseline, warning)
    }

    /// 최초 XMP의 편집·선별·원문 기준을 한 트랜잭션으로 가져온다.
    pub fn initialize_state(
        &mut self,
        id: &PhotoId,
        spec: &EditSpec,
        selection: &Selection,
        baseline: Option<&[u8]>,
        warning: Option<&str>,
    ) -> Result<Photo> {
        validate_selection(selection)?;
        if baseline.is_some_and(|bytes| bytes.len() > 1024 * 1024) {
            return Err(CatalogError::InvalidData("XMP가 1 MiB를 넘습니다.".into()));
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute(
            "UPDATE edits SET payload=?2,revision=1 WHERE photo_id=?1 AND revision=0",
            params![id.0, codec::encode(spec)],
        )? != 1
        {
            return Err(CatalogError::Conflict);
        }
        tx.execute(
            "UPDATE selections SET rating=?2,flag=?3,label=?4 WHERE photo_id=?1",
            params![id.0, selection.rating, selection.flag, selection.label],
        )?;
        tx.execute(
            "UPDATE xmp_sync SET baseline=?2,state=?3,last_error=?4,synced_revision=?5 WHERE photo_id=?1",
            params![
                id.0,
                baseline,
                if warning.is_some() {
                    "conflict"
                } else {
                    "synced"
                },
                warning,
                if warning.is_none() { Some(1) } else { None }
            ],
        )?;
        tx.commit()?;
        self.load(id)
    }

    /// 원본 파일을 읽지 않고 페이지 탐색에 필요한 전체 사진 수를 반환한다.
    pub fn count(&self) -> Result<u64> {
        let count: i64 = self
            .connection
            .query_row("SELECT count(*) FROM photos", [], |r| r.get(0))?;
        Ok(count as u64)
    }

    /// ID의 편집·선별·원본 위치를 하나의 읽기로 복원한다.
    pub fn load(&self, id: &PhotoId) -> Result<Photo> {
        let sql = format!("{PHOTO_QUERY} WHERE p.id=?1");
        let photo = self
            .connection
            .query_row(&sql, [&id.0], read_photo)
            .optional()?;
        photo.ok_or(CatalogError::NotFound)
    }

    /// 안정된 경로·ID 순서로 제한된 페이지를 읽는다. 파일 I/O나 RAW 디코딩은 하지 않는다.
    pub fn list(&self, offset: u32, limit: u32) -> Result<Vec<Photo>> {
        let sql = format!("{PHOTO_QUERY} ORDER BY l.path,p.id LIMIT ?1 OFFSET ?2");
        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map(params![limit.min(1000), offset], read_photo)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// 사용자 검색어는 SQL 매개변수로 전달하며 와일드카드도 문자 그대로 취급한다.
    pub fn search(&self, filter: &Filter, offset: u32, limit: u32) -> Result<Page> {
        validate_filter(filter)?;
        let tx = self.connection.unchecked_transaction()?;
        let count: i64 = tx.query_row(&format!("SELECT count(*) FROM photos p JOIN locations l ON l.photo_id=p.id JOIN selections s ON s.photo_id=p.id{FILTER_CLAUSE}"),
            params![filter.rating_min, filter.flag, filter.label, filter.text, filter.date_from, filter.date_to, filter.iso_min, filter.iso_max, filter.lens], |row| row.get(0))?;
        let photos = {
            let mut statement = tx.prepare(&format!(
                "{PHOTO_QUERY}{FILTER_CLAUSE} ORDER BY {} LIMIT ?10 OFFSET ?11",
                filter.sort.order(filter.descending)
            ))?;
            let rows = statement.query_map(
                params![
                    filter.rating_min,
                    filter.flag,
                    filter.label,
                    filter.text,
                    filter.date_from,
                    filter.date_to,
                    filter.iso_min,
                    filter.iso_max,
                    filter.lens,
                    limit.min(1000),
                    offset
                ],
                read_photo,
            )?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        };
        tx.commit()?;
        Ok(Page {
            photos,
            total: count as u64,
        })
    }

    /// 지원 필터의 SQLite 실행 계획을 경로·사진 내용 없이 진단할 수 있게 반환한다.
    pub fn search_plan(&self, filter: &Filter) -> Result<Vec<String>> {
        validate_filter(filter)?;
        let sql = format!(
            "EXPLAIN QUERY PLAN SELECT p.id FROM photos p JOIN locations l ON l.photo_id=p.id JOIN selections s ON s.photo_id=p.id{FILTER_CLAUSE} ORDER BY {} LIMIT 100 OFFSET 0",
            filter.sort.order(filter.descending)
        );
        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map(
            params![
                filter.rating_min,
                filter.flag,
                filter.label,
                filter.text,
                filter.date_from,
                filter.date_to,
                filter.iso_min,
                filter.iso_max,
                filter.lens,
            ],
            |row| row.get(3),
        )?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// 원본 부재 상태만 변경한다. 사진 행·편집·선별은 삭제하지 않는다.
    pub fn set_online(&mut self, id: &PhotoId, online: bool) -> Result<()> {
        if self.connection.execute(
            "UPDATE locations SET online=?2 WHERE photo_id=?1",
            params![id.0, online],
        )? != 1
        {
            return Err(CatalogError::NotFound);
        }
        Ok(())
    }

    /// WAL을 포함한 일관된 백업을 새로운 파일에만 생성한다. 기존 파일은 덮어쓰지 않는다.
    pub fn backup(&self, destination: &Path) -> Result<()> {
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let temp = tempfile::NamedTempFile::new_in(parent)?;
        let mut target = Connection::open(temp.path())?;
        {
            let backup = rusqlite::backup::Backup::new(&self.connection, &mut target)?;
            // 다른 쓰기 작업을 기다리며 무한 재시도하지 않는다.
            if !matches!(backup.step(-1)?, rusqlite::backup::StepResult::Done) {
                return Err(CatalogError::InvalidData(
                    "백업이 완료되지 않았습니다. 재시도하세요.".into(),
                ));
            }
        }
        target.execute_batch("PRAGMA journal_mode=DELETE;")?;
        target.close().map_err(|(_, e)| CatalogError::Sql(e))?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(destination)
            .map_err(|e| CatalogError::Io(e.error))?;
        Ok(())
    }
}

/// 과거 가져온 시간은 NULL로 남기며 파일명은 저장된 경로에서만 추출한다.
fn migrate_sort(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("migrations/0003_sort.sql"))?;
    let rows = {
        let mut statement = tx.prepare("SELECT photo_id,path FROM locations")?;
        statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
    };
    for (id, path) in rows {
        // 다른 OS에서 만든 백업도 Windows와 Unix 경로 구분자를 모두 해석한다.
        let name = path.rsplit(['/', '\\']).next().unwrap_or(&path);
        tx.execute(
            "UPDATE photos SET file_name=?2 WHERE id=?1",
            params![id, name],
        )?;
    }
    Ok(())
}

/// 검색과 실행 계획 진단에 같은 입력 범위 계약을 적용한다.
fn validate_filter(filter: &Filter) -> Result<()> {
    if filter.rating_min > 5
        || filter.flag.is_some_and(|flag| !(-1..=1).contains(&flag))
        || filter.text.chars().count() > 512
        || filter.lens.chars().count() > 512
        || filter
            .label
            .as_ref()
            .is_some_and(|label| label.chars().count() > 256)
    {
        return Err(CatalogError::InvalidData("검색 조건 범위 오류".into()));
    }
    for date in [&filter.date_from, &filter.date_to] {
        if !date.is_empty() && !photo_core::capture::valid_date(date) {
            return Err(CatalogError::InvalidData(
                "날짜는 YYYY-MM-DD 형식이어야 합니다.".into(),
            ));
        }
    }
    if (!filter.date_from.is_empty()
        && !filter.date_to.is_empty()
        && filter.date_from > filter.date_to)
        || (filter.iso_max != 0 && filter.iso_min > filter.iso_max)
    {
        return Err(CatalogError::InvalidData(
            "검색 범위의 시작이 끝보다 큽니다.".into(),
        ));
    }
    Ok(())
}

/// 파생 촬영시각과 유한한 측정 값만 DB 검색 열에 저장한다.
fn validate_capture(capture: Option<&CaptureMetadata>) -> Result<()> {
    let Some(capture) = capture else {
        return Ok(());
    };
    if [
        capture.iso,
        capture.exposure_seconds,
        capture.aperture,
        capture.focal_length_mm,
    ]
    .into_iter()
    .flatten()
    .any(|v| !v.is_finite() || v <= 0.0)
        || capture.lens.as_ref().is_some_and(|s| s.len() > 1024)
        || capture
            .time
            .original
            .as_ref()
            .is_some_and(|s| s.len() > 256)
        || capture
            .time
            .offset_original
            .as_ref()
            .is_some_and(|s| s.len() > 64)
        || capture
            .errors
            .iter()
            .any(|e| e.contains(['\n', '\r']) || e.is_empty())
        || capture.errors.iter().map(String::len).sum::<usize>() > 8192
    {
        return Err(CatalogError::InvalidData(
            "촬영 메타데이터 값 범위 오류".into(),
        ));
    }
    let time = CaptureTime::from_exif(
        capture.time.original.as_deref(),
        capture.time.offset_original.as_deref(),
        capture.time.source_flags,
    );
    if time != capture.time {
        return Err(CatalogError::InvalidData(
            "촬영시각 원문과 파생 값이 다릅니다.".into(),
        ));
    }
    Ok(())
}

/// 수집 여부와 누락 값을 구별해 중립 촬영 모델로 복원한다.
fn read_capture(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<CaptureMetadata>> {
    if !row.get::<_, bool>(14)? {
        return Ok(None);
    }
    let original: Option<String> = row.get(20)?;
    let offset: Option<String> = row.get(21)?;
    let errors: String = row.get(23)?;
    Ok(Some(CaptureMetadata {
        iso: row.get(15)?,
        exposure_seconds: row.get(16)?,
        aperture: row.get(17)?,
        focal_length_mm: row.get(18)?,
        lens: row.get(19)?,
        time: CaptureTime::from_exif(original.as_deref(), offset.as_deref(), row.get(22)?),
        errors: if errors.is_empty() {
            Vec::new()
        } else {
            errors.lines().map(str::to_owned).collect()
        },
    }))
}

/// DB와 XMP 가져오기에서 같은 선별 의미 범위를 강제한다.
fn validate_selection(selection: &Selection) -> Result<()> {
    if selection.rating > 5
        || !(-1..=1).contains(&selection.flag)
        || selection.label.chars().count() > 256
    {
        return Err(CatalogError::InvalidData("선별 값 범위 오류".into()));
    }
    Ok(())
}

/// SQLite 행을 해석하며 손상된 편집을 중립으로 위장하지 않는다.
fn read_photo(row: &rusqlite::Row<'_>) -> rusqlite::Result<Photo> {
    let payload: Vec<u8> = row.get(7)?;
    let spec = codec::decode(&payload).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Blob, Box::new(e))
    })?;
    Ok(Photo {
        id: PhotoId(row.get(0)?),
        path: PathBuf::from(row.get::<_, String>(1)?),
        metadata: PhotoMetadata {
            make: row.get(2)?,
            model: row.get(3)?,
            width: row.get(4)?,
            height: row.get(5)?,
            capture: read_capture(row)?,
        },
        revision: row.get(6)?,
        spec,
        selection: Selection {
            rating: row.get(8)?,
            flag: row.get(9)?,
            label: row.get(10)?,
        },
        online: row.get(11)?,
        sync_state: row.get(12)?,
        sync_error: row.get(13)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 실제 카탈로그 연결에서 FULL·외래 키·제한된 SQLite 캐시가 켜져 있다.
    #[test]
    fn connection_settings_protect_commits() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        for (name, expected) in [
            ("synchronous", 2),
            ("foreign_keys", 1),
            ("cache_size", -16384),
        ] {
            let value: i64 = catalog
                .connection
                .pragma_query_value(None, name, |r| r.get(0))
                .unwrap();
            assert_eq!(value, expected, "{name}");
        }
    }

    /// NaN과 범위 밖 payload를 중립으로 고치지 않고 오류로 보고한다.
    #[test]
    fn edit_payload_rejects_nonfinite_and_out_of_range_values() {
        for bad in [f32::NAN, f32::INFINITY, 9.0] {
            let mut bytes = codec::encode(&EditSpec::neutral());
            bytes[4..8].copy_from_slice(&bad.to_le_bytes());
            assert!(codec::decode(&bytes).is_err());
        }
    }
}
