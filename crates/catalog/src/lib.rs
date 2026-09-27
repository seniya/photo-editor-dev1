//! 로컬 SQLite 카탈로그. DB 저장 성공과 외부 XMP 동기화 성공은 별개다.
//!
//! 파일 I/O와 SQLite는 photo-core 밖에 둔다. UI에서는 전용 작업 스레드가 소유한다.
#![forbid(unsafe_code)]
pub mod cache;
mod codec;
mod journal;
pub use journal::{EditJournal, EditOperation};
mod integrity;
pub use integrity::{DatabaseCheck, DatabaseIntegrity};
pub mod mask_delta;
mod mask_store;
pub use mask_store::{MAX_ENCODED_BYTES, MaskRasterCheck, MaskRasterId, MaskRasterUsage};
mod recovery;
pub mod review_budget;
mod review_scope;
pub use review_scope::XmpReviewPage;
mod info;
pub use info::{INFO_TEXT_LIMIT, Info, KEYWORD_LENGTH, KEYWORD_LIMIT};
mod snapshots;
mod virtual_copies;
pub use snapshots::{SNAPSHOT_LIMIT, SNAPSHOT_NAME_LIMIT, Snapshot};
pub use virtual_copies::VIRTUAL_COPY_LIMIT;
mod sources;
pub use sources::{
    COLLECTION_CHANGE_LIMIT, COLLECTION_NAME_LIMIT, CollectionSummary, FolderSummary,
    ImportSummary, QUICK_COLLECTION_NAME, SMART_COLLECTION_LIMIT, SMART_FILTER_LIMIT,
    SmartCollectionSummary, Source, Sources,
};

/// 불변 검토 원문을 UI·사진별 작업 간 바이트 복사 없이 공유한다.
pub type XmpBytes = std::sync::Arc<[u8]>;
pub use recovery::{
    RelinkProof, RelinkSource, SourceStatus, XmpChoice, XmpResolution, XmpReviewSource,
    verify_relink_candidate,
};
mod sync;
pub mod xmp;
pub use sync::{
    PreparedXmpRebuild, PreparedXmpSync, RAW_EXTENSIONS, SyncReport, SyncStatus, XmpRebuildSource,
    XmpSyncInput, preflight_xmp_rebuild, read_sidecar,
};

use photo_core::{
    capture::{CaptureMetadata, CaptureTime},
    edit::EditSpec,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params, types::Value};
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

/// 새 사진에만 적용할 XMP 기반 최초 편집·선별 상태다.
#[derive(Clone, Debug)]
pub struct InitialState {
    pub spec: EditSpec,
    pub selection: Selection,
    pub baseline: Option<Vec<u8>>,
    pub warning: Option<String>,
    /// XMP에서 읽은 정보(`dc:`). 있으면 정보 행을 만든다.
    pub info: Option<Info>,
}

/// 제한 일괄 등록의 한 입력이다. 한 chunk에서 최대 32개만 받는다.
#[derive(Clone, Debug)]
pub struct Registration {
    pub path: PathBuf,
    pub metadata: PhotoMetadata,
    pub initial: Option<InitialState>,
}

/// 한 입력만 거부된 이유다. 다른 유효 입력은 같은 chunk에서 계속 처리한다.
#[derive(Clone, Debug)]
pub struct RegistrationFailure {
    pub index: usize,
    pub message: String,
}

/// 원자 chunk 등록 결과다. 성공 사진과 제한된 입력별 실패만 반환한다.
#[derive(Debug, Default)]
pub struct RegistrationBatch {
    pub photos: Vec<Photo>,
    pub failures: Vec<RegistrationFailure>,
}

/// 중단된 폴더 가져오기를 재시작할 수 있는 제한 체크포인트다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportCheckpoint {
    pub root: PathBuf,
    pub attempt: u32,
    pub processed: u64,
    pub imported: u64,
    pub failed: u64,
    pub discovered: Option<u64>,
    pub last_error: Option<String>,
    pub completed: bool,
    /// 이 시도가 사진을 등록하는 가져오기 단위(ADR-0125). v8 이전 체크포인트는 없다.
    pub import_id: Option<i64>,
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

    /// 누락 값은 방향과 무관하게 마지막, 동점은 5만 장에서도 인덱스를 쓰는 안정 ID 순서다.
    fn order(self, descending: bool) -> String {
        let column = match self {
            Self::Path => "l.path",
            Self::FileName => "p.file_name",
            Self::Captured => "p.shot_local",
            Self::Imported => "p.imported_ms",
            Self::Rating => "s.rating",
        };
        let direction = if descending { "DESC" } else { "ASC" };
        match self {
            // 같은 경로(마스터와 가상 사본)는 마스터 다음에 사본 번호 순으로 둔다.
            Self::Path => format!(
                "{column} {direction},p.master_id IS NOT NULL ASC,length(p.copy_name) ASC,p.copy_name ASC,p.id ASC"
            ),
            Self::Rating => format!("{column} {direction},s.photo_id ASC"),
            _ => format!("{column} IS NULL ASC,{column} {direction},p.id ASC"),
        }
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
    /// 가져오기·폴더·컬렉션 범위. 다른 조건과 AND로 결합한다.
    pub source: Source,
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
    /// 개별 열기에서만 읽는 제한 영속 이력. 목록 조회는 비워 둔다.
    pub history: Option<EditJournal>,
    /// 손상/외부 revision 불일치 이력은 정본 편집과 분리한다.
    pub history_warning: Option<String>,
    /// 가상 사본이면 원본(마스터) 사진 ID. 원본 파일·위치는 마스터와 같다(roadmap_131 D4).
    pub master: Option<PhotoId>,
    /// 가상 사본 이름(예: "사본 1"). 마스터는 빈 문자열이다.
    pub copy_name: String,
    /// 제목·설명·저작권·키워드. 개별 열기(`load`)에서만 읽고 목록 조회는 `None`이다.
    /// 행이 없는 사진도 `None`이며, 그런 사진은 XMP `dc:`를 건드리지 않는다.
    pub info: Option<Info>,
}

/// 카탈로그 연결. 스레드 간 공유하지 않고 작업 스레드가 소유한다.
pub struct Catalog {
    connection: Connection,
    migration_backup: Option<PathBuf>,
}

const APPLICATION_ID: i64 = 1346913329;
const SCHEMA_VERSION: i64 = 12;
/// 검색에 맞춘 사진 조회문. 경로 정렬은 위치 표를 바깥 반복으로 고정해 경로 인덱스 순서대로 읽는다.
///
/// 가상 사본 때문에 위치는 `p.location_id`로 잇는다. 통계가 없으면 SQLite는 사진 표를 모두 읽고
/// 정렬하는 계획을 골라 5만 장 끝 페이지가 세 배 느려졌다. `CROSS JOIN`은 SQLite에서 조인 순서를 고정한다.
/// 별점·깃발·라벨·날짜·ISO·가져오기·컬렉션처럼 인덱스로 좁히는 조건이 있으면 고정하지 않는다
/// (고정하면 5만 행을 모두 훑어 별점+깃발 검색이 수 초가 된다).
fn photo_query(filter: &Filter) -> String {
    let narrowing = filter.rating_min > 0
        || filter.flag.is_some()
        || filter.label.is_some()
        || !filter.date_from.is_empty()
        || !filter.date_to.is_empty()
        || filter.iso_min > 0
        || filter.iso_max > 0
        || !matches!(filter.source, Source::All | Source::Folder { .. });
    if filter.sort == SortKey::Path && !narrowing {
        PHOTO_QUERY.replacen(
            "FROM photos p\n    JOIN locations l ON l.photo_id=p.location_id",
            "FROM locations l CROSS JOIN photos p ON p.location_id=l.photo_id",
            1,
        )
    } else {
        PHOTO_QUERY.to_owned()
    }
}

/// 한 SQLite 트랜잭션이 오래 writer 잠금을 잡지 않도록 제한한 등록 장수다.
pub const REGISTER_CHUNK_LIMIT: usize = 32;
const PHOTO_QUERY: &str = "SELECT p.id,l.path,p.make,p.model,p.width,p.height,e.revision,e.payload,
    s.rating,s.flag,s.label,l.online,x.state,x.last_error,
    p.capture_read,p.iso,p.exposure_seconds,p.aperture,p.focal_length_mm,p.lens,p.shot_original,p.offset_original,p.capture_flags,p.capture_errors,
    p.master_id,p.copy_name FROM photos p
    JOIN locations l ON l.photo_id=p.location_id JOIN edits e ON e.photo_id=p.id
    JOIN selections s ON s.photo_id=p.id JOIN xmp_sync x ON x.photo_id=p.id";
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
            tx.execute_batch(include_str!("migrations/0006_import.sql"))?;
            tx.execute_batch(include_str!("migrations/0007_history.sql"))?;
            tx.execute_batch(include_str!("migrations/0008_mask_rasters.sql"))?;
            migrate_sources(&tx)?;
            tx.execute_batch(include_str!("migrations/0010_snapshots.sql"))?;
            virtual_copies::migrate(&tx)?;
            tx.execute_batch(include_str!("migrations/0012_info.sql"))?;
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
                if current < 5 {
                    tx.execute_batch(include_str!("migrations/0005_explore.sql"))?;
                }
                tx.execute_batch(include_str!("migrations/0006_import.sql"))?;
            }
            tx.execute_batch(include_str!("migrations/0007_history.sql"))?;
            tx.execute_batch(include_str!("migrations/0008_mask_rasters.sql"))?;
            migrate_sources(&tx)?;
            tx.execute_batch(include_str!("migrations/0010_snapshots.sql"))?;
            virtual_copies::migrate(&tx)?;
            tx.execute_batch(include_str!("migrations/0012_info.sql"))?;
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
        let request = Registration {
            path: path.to_path_buf(),
            metadata: metadata.clone(),
            initial: None,
        };
        let prepared = prepare_registration(0, request)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let unit = LazyImport::Single(
            prepared
                .path
                .parent()
                .and_then(|parent| parent.to_str())
                .unwrap_or_default()
                .to_owned(),
        );
        let id = register_prepared(&tx, &prepared, &unit)?;
        tx.commit()?;
        self.load(&PhotoId(id))
    }

    /// 유효 입력 최대 32개를 한 FULL 트랜잭션으로 커밋하고 입력 오류는 행별로 제한한다.
    pub fn register_many(&mut self, requests: Vec<Registration>) -> Result<RegistrationBatch> {
        if requests.len() > REGISTER_CHUNK_LIMIT {
            return Err(CatalogError::InvalidData(format!(
                "등록 chunk는 최대 {REGISTER_CHUNK_LIMIT}장입니다."
            )));
        }
        let mut batch = RegistrationBatch::default();
        let mut prepared = Vec::with_capacity(requests.len());
        for (index, request) in requests.into_iter().enumerate() {
            match prepare_registration(index, request) {
                Ok(value) => prepared.push(value),
                Err(error) => batch.failures.push(RegistrationFailure {
                    index,
                    message: error.to_string(),
                }),
            }
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut ids = Vec::with_capacity(prepared.len());
        let unit = LazyImport::Active(Default::default());
        for value in &prepared {
            match register_prepared(&tx, value, &unit) {
                Ok(id) => ids.push(id),
                Err(CatalogError::SourceChanged | CatalogError::InvalidData(_)) => {
                    batch.failures.push(RegistrationFailure {
                        index: value.index,
                        message: "원본 파일이 변경되었거나 등록 값이 잘못되었습니다.".into(),
                    });
                }
                Err(error) => return Err(error),
            }
        }
        tx.commit()?;
        for id in ids {
            batch.photos.push(self.load(&PhotoId(id))?);
        }
        batch.failures.sort_by_key(|failure| failure.index);
        Ok(batch)
    }

    /// 새 가져오기 시도를 기록한다. 같은 미완료 루트는 시도 번호를 올려 재검증한다.
    pub fn start_import(&mut self, root: &Path) -> Result<ImportCheckpoint> {
        let root = std::fs::canonicalize(root)?;
        if !root.is_dir() {
            return Err(CatalogError::InvalidData(
                "가져오기 루트가 폴더가 아닙니다.".into(),
            ));
        }
        let root = root
            .to_str()
            .ok_or_else(|| CatalogError::InvalidData("UTF-8로 표현할 수 없는 경로".into()))?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO import_checkpoint(slot,root,updated_ms) VALUES(1,?1,CAST(unixepoch('subsec') * 1000 AS INTEGER))
             ON CONFLICT(slot) DO UPDATE SET root=excluded.root,attempt=CASE WHEN import_checkpoint.root=excluded.root AND import_checkpoint.completed=0 THEN import_checkpoint.attempt+1 ELSE 1 END,processed=0,imported=0,failed=0,discovered=NULL,last_error=NULL,completed=0,updated_ms=excluded.updated_ms",
            [root],
        )?;
        // 같은 루트의 재개는 처음 시도의 가져오기 단위를 이어 쓰고, 새 시도는 새 단위를 연다.
        tx.execute(
            "UPDATE import_checkpoint SET import_id=?1 WHERE slot=1 AND (attempt=1 OR import_id IS NULL)",
            [None::<i64>],
        )?;
        let unit: Option<i64> = tx.query_row(
            "SELECT import_id FROM import_checkpoint WHERE slot=1",
            [],
            |row| row.get(0),
        )?;
        if unit.is_none() {
            let id = new_import(&tx, root, false)?;
            tx.execute(
                "UPDATE import_checkpoint SET import_id=?1 WHERE slot=1",
                [id],
            )?;
        }
        tx.commit()?;
        self.pending_import()?.ok_or(CatalogError::NotFound)
    }

    /// 처리한 파일 경계에서만 진행을 갱신해 재시작 시 부분 chunk를 완료로 오인하지 않는다.
    pub fn update_import(
        &mut self,
        root: &Path,
        processed: u64,
        imported: u64,
        failed: u64,
        discovered: Option<u64>,
        last_error: Option<&str>,
    ) -> Result<()> {
        let processed = sqlite_count(processed)?;
        let imported = sqlite_count(imported)?;
        let failed = sqlite_count(failed)?;
        let discovered = discovered.map(sqlite_count).transpose()?;
        let changed = self.connection.execute(
            "UPDATE import_checkpoint SET processed=?2,imported=?3,failed=?4,discovered=?5,last_error=?6,updated_ms=CAST(unixepoch('subsec') * 1000 AS INTEGER) WHERE slot=1 AND root=?1 AND completed=0",
            params![path_text(root)?, processed, imported, failed, discovered, last_error],
        )?;
        if changed != 1 {
            return Err(CatalogError::Conflict);
        }
        Ok(())
    }

    /// 정상 완주만 완료로 표시한다. 취소·종료는 미완료 체크포인트를 남긴다.
    pub fn finish_import(&mut self, root: &Path) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute(
            "UPDATE import_checkpoint SET completed=1,discovered=processed,updated_ms=CAST(unixepoch('subsec') * 1000 AS INTEGER) WHERE slot=1 AND root=?1 AND completed=0",
            [path_text(root)?],
        )? != 1
        {
            return Err(CatalogError::Conflict);
        }
        tx.execute(
            "UPDATE imports SET finished_ms=CAST(unixepoch('subsec') * 1000 AS INTEGER)
             WHERE id=(SELECT import_id FROM import_checkpoint WHERE slot=1)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 마지막 미완료 가져오기만 반환하며 완료된 과거 루트는 재개 대상으로 노출하지 않는다.
    pub fn pending_import(&self) -> Result<Option<ImportCheckpoint>> {
        Ok(self
            .connection
            .query_row(
                "SELECT root,attempt,processed,imported,failed,discovered,last_error,completed,import_id FROM import_checkpoint WHERE slot=1 AND completed=0",
                [],
                read_import_checkpoint,
            )
            .optional()?)
    }

    /// 현재 WAL 파일의 논리 크기와 수동 passive checkpoint 결과를 제한 진단에 제공한다.
    pub fn wal_status(&self) -> Result<(u64, u64)> {
        let (busy, log, checkpointed): (i64, i64, i64) =
            self.connection
                .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?;
        let pending = log.saturating_sub(checkpointed) as u64;
        Ok((busy.max(0) as u64, pending))
    }

    /// 편집·선별·XMP 동기화 대기를 같은 트랜잭션에 저장한다.
    pub fn save(
        &mut self,
        id: &PhotoId,
        expected_revision: i64,
        spec: &EditSpec,
        selection: &Selection,
    ) -> Result<i64> {
        self.save_with_journal(id, expected_revision, spec, selection, None, None)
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
        let mut photo = photo.ok_or(CatalogError::NotFound)?;
        photo.info = info::load_info(&self.connection, &id.0)?;
        match self.edit_journal(id, photo.revision, &photo.spec) {
            Ok(history) => photo.history = history,
            Err(error) => photo.history_warning = Some(error.to_string()),
        }
        Ok(photo)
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
        let (clause, mut values) = filter_clause(filter);
        let tx = self.connection.unchecked_transaction()?;
        let count: i64 = tx.query_row(
            // 모든 사진은 (사본이면 마스터의) 위치를 가지므로 위치 조건이 없으면 조인하지 않고 센다.
            &format!(
                "SELECT count(*) FROM photos p{} JOIN selections s ON s.photo_id=p.id{clause}",
                if clause.contains("l.") {
                    " JOIN locations l ON l.photo_id=p.location_id"
                } else {
                    ""
                }
            ),
            rusqlite::params_from_iter(values.iter()),
            |row| row.get(0),
        )?;
        let photos = {
            values.push(Value::Integer(i64::from(limit.min(1000))));
            let limit_parameter = values.len();
            values.push(Value::Integer(i64::from(offset)));
            let offset_parameter = values.len();
            let mut statement = tx.prepare(&format!(
                "{}{clause} ORDER BY {} LIMIT ?{limit_parameter} OFFSET ?{offset_parameter}",
                photo_query(filter),
                filter.sort.order(filter.descending)
            ))?;
            let rows =
                statement.query_map(rusqlite::params_from_iter(values.iter()), read_photo)?;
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
        let (clause, values) = filter_clause(filter);
        let sql = format!(
            "EXPLAIN QUERY PLAN SELECT p.id FROM photos p JOIN locations l ON l.photo_id=p.location_id JOIN selections s ON s.photo_id=p.id{clause} ORDER BY {} LIMIT 100 OFFSET 0",
            filter.sort.order(filter.descending)
        );
        let mut statement = self.connection.prepare(&sql)?;
        let rows =
            statement.query_map(rusqlite::params_from_iter(values.iter()), |row| row.get(3))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// 원본 부재 상태만 변경한다. 사진 행·편집·선별은 삭제하지 않는다.
    pub fn set_online(&mut self, id: &PhotoId, online: bool) -> Result<()> {
        let id = &self.location_owner(id)?;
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

/// 파일 시스템 확인을 SQLite writer 잠금 밖에서 마친 등록 입력이다.
struct PreparedRegistration {
    index: usize,
    path: PathBuf,
    path_text: String,
    size: i64,
    modified_stamp: String,
    metadata: PhotoMetadata,
    initial: Option<InitialState>,
}

/// 한 등록 입력의 경로·크기·초기 상태를 검증하고 트랜잭션용 값으로 고정한다.
fn prepare_registration(index: usize, request: Registration) -> Result<PreparedRegistration> {
    validate_capture(request.metadata.capture.as_ref())?;
    if let Some(initial) = &request.initial {
        validate_selection(&initial.selection)?;
        if initial
            .baseline
            .as_ref()
            .is_some_and(|bytes| bytes.len() > 1024 * 1024)
        {
            return Err(CatalogError::InvalidData("XMP가 1 MiB를 넘습니다.".into()));
        }
    }
    let path = std::fs::canonicalize(request.path)?;
    let path_text = path
        .to_str()
        .ok_or_else(|| CatalogError::InvalidData("UTF-8로 표현할 수 없는 경로".into()))?
        .to_owned();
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
    Ok(PreparedRegistration {
        index,
        path,
        path_text,
        size,
        modified_stamp,
        metadata: request.metadata,
        initial: request.initial,
    })
}

/// 한 검증 입력을 열린 chunk 트랜잭션에 추가하거나 같은 경로의 안정 ID를 재확인한다.
fn register_prepared(
    connection: &rusqlite::Connection,
    prepared: &PreparedRegistration,
    unit: &LazyImport,
) -> Result<String> {
    let found: Option<(String, i64, String, bool)> = connection
        .query_row(
            "SELECT photo_id,byte_size,modified_stamp,online FROM locations WHERE path=?1",
            [&prepared.path_text],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let (id, inserted) = match found {
        Some((id, old_size, old_stamp, online)) => {
            if !online || prepared.size != old_size || prepared.modified_stamp != old_stamp {
                return Err(CatalogError::SourceChanged);
            }
            (id, false)
        }
        None => {
            let import = unit.resolve(connection, &prepared.path)?;
            let id: String = connection.query_row(
                "INSERT INTO photos(imported_ms,import_id) VALUES(CAST(unixepoch('subsec') * 1000 AS INTEGER),?1) RETURNING id",
                [import],
                |row| row.get(0),
            )?;
            connection.execute(
                "INSERT INTO locations(photo_id,path,byte_size,modified_stamp) VALUES(?1,?2,?3,?4)",
                params![
                    id,
                    prepared.path_text,
                    prepared.size,
                    prepared.modified_stamp
                ],
            )?;
            connection.execute(
                "INSERT INTO edits(photo_id,payload) VALUES(?1,?2)",
                params![id, codec::encode(&EditSpec::neutral())],
            )?;
            connection.execute("INSERT INTO selections(photo_id) VALUES(?1)", [&id])?;
            connection.execute("INSERT INTO xmp_sync(photo_id) VALUES(?1)", [&id])?;
            (id, true)
        }
    };
    connection.execute(
        "UPDATE photos SET make=?2,model=?3,width=?4,height=?5,file_name=?6 WHERE id=?1",
        params![
            id,
            prepared.metadata.make,
            prepared.metadata.model,
            prepared.metadata.width,
            prepared.metadata.height,
            prepared.path.file_name().and_then(|name| name.to_str())
        ],
    )?;
    let capture = prepared.metadata.capture.clone().unwrap_or_default();
    connection.execute(
        "UPDATE photos SET capture_read=?2,iso=?3,exposure_seconds=?4,aperture=?5,focal_length_mm=?6,lens=?7,shot_original=?8,offset_original=?9,shot_local=?10,shot_offset_minutes=?11,capture_flags=?12,capture_errors=?13 WHERE id=?1",
        params![id, prepared.metadata.capture.is_some(), capture.iso, capture.exposure_seconds, capture.aperture,
            capture.focal_length_mm, capture.lens, capture.time.original, capture.time.offset_original,
            capture.time.local, capture.time.offset_minutes, capture.time.source_flags, capture.errors.join("\n")],
    )?;
    connection.execute(
        "UPDATE locations SET online=1,byte_size=?2 WHERE photo_id=?1",
        params![id, prepared.size],
    )?;
    if inserted && let Some(initial) = &prepared.initial {
        connection.execute(
            "UPDATE edits SET payload=?2,revision=1 WHERE photo_id=?1",
            params![id, codec::encode(&initial.spec)],
        )?;
        connection.execute(
            "UPDATE selections SET rating=?2,flag=?3,label=?4 WHERE photo_id=?1",
            params![
                id,
                initial.selection.rating,
                initial.selection.flag,
                initial.selection.label
            ],
        )?;
        connection.execute(
            "UPDATE xmp_sync SET baseline=?2,state=?3,last_error=?4,synced_revision=?5 WHERE photo_id=?1",
            params![
                id,
                initial.baseline,
                if initial.warning.is_some() { "conflict" } else { "synced" },
                initial.warning,
                if initial.warning.is_none() { Some(1) } else { None }
            ],
        )?;
        if let Some(info) = &initial.info {
            info::store_info(connection, &id, info)?;
        }
    }
    Ok(id)
}

/// 새 사진을 실제로 넣을 때만 가져오기 단위를 정해 빈 단위를 만들지 않는다.
enum LazyImport {
    /// 직접 연 파일 한 장: 첫 삽입 때 그 폴더의 완료된 가져오기를 만든다.
    Single(String),
    /// 묶음 등록: 진행 중 체크포인트의 단위를 쓰고, 없으면 첫 삽입 때 새로 만든다.
    Active(std::cell::Cell<Option<i64>>),
}

impl LazyImport {
    /// 이번 등록이 쓸 가져오기 ID를 한 번만 정해 재사용한다.
    fn resolve(&self, connection: &rusqlite::Connection, path: &Path) -> Result<i64> {
        match self {
            Self::Single(root) => {
                let id = new_import(connection, root, true)?;
                Ok(id)
            }
            Self::Active(cached) => {
                if let Some(id) = cached.get() {
                    return Ok(id);
                }
                let active: Option<i64> = connection
                    .query_row(
                        "SELECT import_id FROM import_checkpoint WHERE slot=1 AND completed=0",
                        [],
                        |row| row.get(0),
                    )
                    .optional()?
                    .flatten();
                let id = match active {
                    Some(id) => id,
                    None => {
                        let root = path.parent().and_then(|p| p.to_str()).unwrap_or_default();
                        new_import(connection, root, true)?
                    }
                };
                cached.set(Some(id));
                Ok(id)
            }
        }
    }
}

/// 가져오기 단위 한 행을 만든다. `finished`면 시작과 같은 시각에 완료로 둔다.
fn new_import(connection: &rusqlite::Connection, root: &str, finished: bool) -> Result<i64> {
    Ok(connection.query_row(
        "INSERT INTO imports(root,started_ms,finished_ms) VALUES(?1,CAST(unixepoch('subsec') * 1000 AS INTEGER),
         CASE WHEN ?2 THEN CAST(unixepoch('subsec') * 1000 AS INTEGER) END) RETURNING id",
        params![root, finished],
        |row| row.get(0),
    )?)
}

/// 체크포인트 루트는 시작 시 canonicalize한 UTF-8 경로만 허용한다.
fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| CatalogError::InvalidData("UTF-8로 표현할 수 없는 경로".into()))
}

/// 공개 누적 수를 SQLite signed 정수 범위 안으로 제한한다.
fn sqlite_count(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(|_| CatalogError::InvalidData("가져오기 수 범위 오류".into()))
}

/// 활성 조건만 포함한 매개변수 SQL을 만들어 비활성 OR 조건의 잘못된 query plan을 피한다.
fn filter_clause(filter: &Filter) -> (String, Vec<Value>) {
    let mut clauses = Vec::new();
    let mut values = Vec::new();
    let mut parameter = |value: Value| {
        values.push(value);
        format!("?{}", values.len())
    };
    if filter.rating_min > 0 {
        let value = parameter(Value::Integer(i64::from(filter.rating_min)));
        clauses.push(format!("s.rating>={value}"));
    }
    if let Some(flag) = filter.flag {
        let value = parameter(Value::Integer(i64::from(flag)));
        clauses.push(format!("s.flag={value}"));
    }
    if let Some(label) = &filter.label {
        let value = parameter(Value::Text(label.clone()));
        clauses.push(format!("s.label={value}"));
    }
    if !filter.text.is_empty() {
        let value = parameter(Value::Text(filter.text.clone()));
        clauses.push(format!(
            "(instr(lower(l.path),lower({value}))>0 OR instr(lower(p.make || ' ' || p.model),lower({value}))>0 OR instr(lower(s.label),lower({value}))>0 \
             OR EXISTS(SELECT 1 FROM photo_info i WHERE i.photo_id=p.id AND instr(lower(i.title || char(10) || i.caption || char(10) || i.keywords),lower({value}))>0))"
        ));
    }
    if !filter.date_from.is_empty() {
        let value = parameter(Value::Text(filter.date_from.clone()));
        clauses.push(format!("p.shot_local>={value} || 'T00:00:00'"));
    }
    if !filter.date_to.is_empty() {
        let value = parameter(Value::Text(filter.date_to.clone()));
        clauses.push(format!("p.shot_local<={value} || 'T23:59:59'"));
    }
    if filter.iso_min > 0 {
        let value = parameter(Value::Integer(i64::from(filter.iso_min)));
        clauses.push(format!("p.iso>={value}"));
    }
    if filter.iso_max > 0 {
        let value = parameter(Value::Integer(i64::from(filter.iso_max)));
        clauses.push(format!("p.iso<={value}"));
    }
    if !filter.lens.is_empty() {
        let value = parameter(Value::Text(filter.lens.clone()));
        clauses.push(format!("instr(lower(p.lens),lower({value}))>0"));
    }
    if let Some(clause) = sources::source_clause(&filter.source, &mut parameter) {
        clauses.push(clause);
    }
    let clause = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    (clause, values)
}

/// SQLite 행을 공개 가져오기 체크포인트 값으로 변환한다.
fn read_import_checkpoint(row: &rusqlite::Row<'_>) -> rusqlite::Result<ImportCheckpoint> {
    let attempt: i64 = row.get(1)?;
    let processed: i64 = row.get(2)?;
    let imported: i64 = row.get(3)?;
    let failed: i64 = row.get(4)?;
    let discovered: Option<i64> = row.get(5)?;
    Ok(ImportCheckpoint {
        root: PathBuf::from(row.get::<_, String>(0)?),
        attempt: attempt as u32,
        processed: processed as u64,
        imported: imported as u64,
        failed: failed as u64,
        discovered: discovered.map(|value| value as u64),
        last_error: row.get(6)?,
        completed: row.get(7)?,
        import_id: row.get(8)?,
    })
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

/// v9 소스 열을 없을 때만 더한 뒤 나머지(다시 실행해도 안전한) 이행을 적용한다.
fn migrate_sources(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    for (table, column, definition) in [
        ("photos", "import_id", "INTEGER REFERENCES imports(id)"),
        (
            "import_checkpoint",
            "import_id",
            "INTEGER REFERENCES imports(id)",
        ),
        // 폴더는 경로에서 마지막 구분자까지를 잘라 만든다(구분자 포함). 원본 재연결로 경로가
        // 바뀌면 별도 갱신 없이 따라가며, 하위 폴더 포함 조회는 접두사 범위로 인덱스를 쓴다.
        (
            "locations",
            "folder",
            "TEXT GENERATED ALWAYS AS (rtrim(path, replace(replace(path, '/', ''), '\\', ''))) VIRTUAL",
        ),
    ] {
        let present: bool = tx.query_row(
            "SELECT count(*) FROM pragma_table_xinfo(?1) WHERE name=?2",
            [table, column],
            |row| row.get::<_, i64>(0).map(|n| n > 0),
        )?;
        if !present {
            tx.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {column} {definition};"
            ))?;
        }
    }
    tx.execute_batch(include_str!("migrations/0009_sources.sql"))?;
    let quick_column: bool = tx.query_row(
        "SELECT count(*) FROM pragma_table_xinfo('collections') WHERE name='quick'",
        [],
        |row| row.get::<_, i64>(0).map(|n| n > 0),
    )?;
    if !quick_column {
        tx.execute_batch(
            "ALTER TABLE collections ADD COLUMN quick INTEGER NOT NULL DEFAULT 0 CHECK(quick IN (0,1));",
        )?;
    }
    // 빠른 컬렉션은 하나만 둔다. 같은 이름의 사용자 컬렉션이 이미 있으면 그 행을 빠른 컬렉션으로 삼지 않고 건너뛴다.
    tx.execute(
        "INSERT OR IGNORE INTO collections(name,created_ms,quick)
         SELECT ?1,CAST(unixepoch('subsec') * 1000 AS INTEGER),1
         WHERE NOT EXISTS (SELECT 1 FROM collections WHERE quick=1)",
        [sources::QUICK_COLLECTION_NAME],
    )?;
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
        || !sources::valid_source(&filter.source)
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
        history: None,
        history_warning: None,
        master: row.get::<_, Option<String>>(24)?.map(PhotoId),
        copy_name: row.get(25)?,
        info: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DB 원문은 복사 전에 누적 제한되며 거절은 정본과 원문을 수정하지 않는다.
    #[test]
    fn review_budget_rejects_large_baseline_without_mutation() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let path = dir.path().join("test.dng");
        std::fs::write(&path, b"raw").unwrap();
        let photo = catalog.register(&path, &PhotoMetadata::default()).unwrap();
        catalog
            .connection
            .execute(
                "UPDATE xmp_sync SET baseline=zeroblob(?1) WHERE photo_id=?2",
                params![
                    review_budget::MAX_REVIEW_BYTES as i64 + 1,
                    photo.id.as_str()
                ],
            )
            .unwrap();
        assert!(
            catalog
                .xmp_rebuild_sources(None)
                .unwrap_err()
                .to_string()
                .contains("32 MiB")
        );
        assert_eq!(catalog.load(&photo.id).unwrap().revision, photo.revision);
        let size: i64 = catalog
            .connection
            .query_row("SELECT length(baseline) FROM xmp_sync", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(size, review_budget::MAX_REVIEW_BYTES as i64 + 1);
        assert_eq!(std::fs::read(path).unwrap(), b"raw");
    }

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

    /// PED9는 래스터 참조가 있을 때만 쓰며 태그와 내용이 어긋나면 거부한다.
    #[test]
    fn ped9_is_reserved_for_raster_references() {
        use photo_core::masks::{Mask, Masks};
        let mut raster = EditSpec::neutral();
        raster.set_masks(Masks([
            Mask::default(),
            Mask::raster([3; 32]),
            Mask::default(),
            Mask::default(),
        ]));
        let mut vector = EditSpec::neutral();
        vector.set_masks(Masks([
            Mask::new(1).unwrap(),
            Mask::default(),
            Mask::default(),
            Mask::default(),
        ]));
        let raster_bytes = codec::encode(&raster);
        let vector_bytes = codec::encode(&vector);
        assert!(raster_bytes.starts_with(b"PED9") && vector_bytes.starts_with(b"PED8"));
        assert_eq!(codec::decode(&raster_bytes).unwrap(), raster);
        // 태그만 바꾼 PED8(래스터 포함)·PED9(벡터만)는 비정규로 거부한다.
        let mut swapped = raster_bytes.clone();
        swapped[..4].copy_from_slice(b"PED8");
        assert!(codec::decode(&swapped).is_err());
        let mut swapped = vector_bytes.clone();
        swapped[..4].copy_from_slice(b"PED9");
        assert!(codec::decode(&swapped).is_err());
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
