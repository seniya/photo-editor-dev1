//! 원본 내용 확인·재연결·복원과 명시적 XMP 충돌 해결. 기존 정본을 자동 폐기하지 않는다.
use crate::{
    APPLICATION_ID, Catalog, CatalogError, Photo, PhotoId, Result, SCHEMA_VERSION, codec, params,
    xmp,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// 위치, 빠른 변경 감지값, 선택적 내용 해시의 읽기 스냅숏이다.
type SourceIdentity = (PathBuf, (i64, String), Option<Vec<u8>>);

/// 빠른 위치 확인과 전체 내용 확인을 구분하는 결과다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceStatus {
    Online,
    Missing,
    Changed,
}

/// 검토한 외부 XMP를 가져올지 현재 DB 편집을 유지할지 사용자가 선택한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XmpChoice {
    Catalog,
    External,
}

/// 일반 파일의 크기와 수정시각을 읽는다. 동일 내용의 증거는 아니다.
fn stamp(path: &Path) -> Result<(i64, String)> {
    let stat = fs::metadata(path)?;
    if !stat.is_file() {
        return Err(CatalogError::InvalidData("일반 파일이 아닙니다.".into()));
    }
    let size = i64::try_from(stat.len())
        .map_err(|_| CatalogError::InvalidData("파일 크기 범위 오류".into()))?;
    let time = match stat.modified()?.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_nanos().to_string(),
        Err(e) => format!("-{}", e.duration().as_nanos()),
    };
    Ok((size, time))
}

/// 256KiB 단위로 내용 해시를 계산하며 취소와 읽는 동안의 원본 변경을 확인한다.
fn digest(path: &Path, cancelled: &impl Fn() -> bool) -> Result<(Vec<u8>, (i64, String))> {
    let before = stamp(path)?;
    let mut source = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        if cancelled() {
            return Err(CatalogError::InvalidData(
                "원본 확인을 취소했습니다.".into(),
            ));
        }
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if stamp(path)? != before {
        return Err(CatalogError::SourceChanged);
    }
    Ok((hasher.finalize().to_vec(), before))
}

impl Catalog {
    /// DB에 저장된 원본 위치·빠른 변경 감지값·내용 증거를 한 스냅숏으로 읽는다.
    fn identity(&self, id: &PhotoId) -> Result<SourceIdentity> {
        self.connection.query_row("SELECT l.path,l.byte_size,l.modified_stamp,f.sha256 FROM locations l LEFT JOIN source_fingerprints f ON f.photo_id=l.photo_id WHERE l.photo_id=?1", [id.as_str()], |r| Ok((PathBuf::from(r.get::<_, String>(0)?), (r.get(1)?,r.get(2)?),r.get(3)?))).optional()?.ok_or(CatalogError::NotFound)
    }

    /// 원본을 확인하고 최초 전체 해시를 지연 확보한다. 기존 해시 불일치는 변경으로 보류한다.
    pub fn verify_source(
        &mut self,
        id: &PhotoId,
        cancelled: impl Fn() -> bool,
    ) -> Result<SourceStatus> {
        let (path, expected, known) = self.identity(id)?;
        let observed = match stamp(&path) {
            Ok(value) => value,
            Err(CatalogError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                self.set_online(id, false)?;
                return Ok(SourceStatus::Missing);
            }
            Err(e) => return Err(e),
        };
        if observed != expected {
            self.set_online(id, false)?;
            return Ok(SourceStatus::Changed);
        }
        let (hash, measured) = digest(&path, &cancelled)?;
        if measured != expected || known.as_ref().is_some_and(|known| *known != hash) {
            self.set_online(id, false)?;
            return Ok(SourceStatus::Changed);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: (String, i64, String) = tx.query_row(
            "SELECT path,byte_size,modified_stamp FROM locations WHERE photo_id=?1",
            [id.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if Path::new(&current.0) != path
            || (current.1, current.2) != expected
            || stamp(&path)? != expected
        {
            return Err(CatalogError::SourceChanged);
        }
        tx.execute("INSERT INTO source_fingerprints(photo_id,sha256) VALUES(?1,?2) ON CONFLICT(photo_id) DO NOTHING", params![id.as_str(),hash])?;
        tx.execute(
            "UPDATE locations SET online=1 WHERE photo_id=?1",
            [id.as_str()],
        )?;
        tx.commit()?;
        Ok(SourceStatus::Online)
    }

    /// 현재 원본 전체를 검증한 뒤 독립 재현 기록에 사용할 SHA-256을 반환한다.
    pub fn verified_source_hash(
        &mut self,
        id: &PhotoId,
        cancelled: impl Fn() -> bool,
    ) -> Result<String> {
        if self.verify_source(id, cancelled)? != SourceStatus::Online {
            return Err(CatalogError::SourceChanged);
        }
        let (path, expected, hash) = self.identity(id)?;
        if stamp(&path)? != expected {
            return Err(CatalogError::SourceChanged);
        }
        let hash = hash.ok_or(CatalogError::SourceChanged)?;
        Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// 저장된 내용 해시가 같은 후보만 연결한다. 편집·선별·ID는 유지하고 XMP는 검토 대기한다.
    pub fn relink(
        &mut self,
        id: &PhotoId,
        expected_path: &Path,
        candidate: &Path,
        cancelled: impl Fn() -> bool,
    ) -> Result<Photo> {
        let (old, expected, known) = self.identity(id)?;
        if old != expected_path {
            return Err(CatalogError::Conflict);
        }
        let known = known.ok_or_else(|| CatalogError::InvalidData("원본 내용 확인 기록이 없습니다. 기존 위치를 복구한 뒤 ‘원본 연결 확인’을 먼저 실행하세요.".into()))?;
        let candidate = fs::canonicalize(candidate)?;
        let name = candidate
            .to_str()
            .ok_or_else(|| CatalogError::InvalidData("UTF-8로 표현할 수 없는 경로".into()))?;
        let (hash, measured) = digest(&candidate, &cancelled)?;
        if hash != known || measured.0 != expected.0 {
            return Err(CatalogError::SourceChanged);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if stamp(&candidate)? != measured {
            return Err(CatalogError::SourceChanged);
        }
        let count = tx.execute("UPDATE locations SET path=?3,byte_size=?4,modified_stamp=?5,online=1 WHERE photo_id=?1 AND path=?2 AND byte_size=?6 AND modified_stamp=?7", params![id.as_str(), old.to_str(), name, measured.0, measured.1, expected.0, expected.1])?;
        if count != 1 {
            return Err(CatalogError::Conflict);
        }
        tx.execute(
            "UPDATE photos SET file_name=?2 WHERE id=?1",
            params![id.as_str(), candidate.file_name().and_then(|v| v.to_str())],
        )?;
        tx.execute("UPDATE xmp_sync SET state='conflict',last_error='원본 위치가 바뀌었습니다. 새 위치의 XMP를 검토하세요.' WHERE photo_id=?1", [id.as_str()])?;
        tx.commit()?;
        self.load(id)
    }

    /// 읽기 전용 백업을 임시 사본에서 이행·검증한 뒤 새 경로에 공개한다. 덮어쓰지 않는다.
    pub fn restore_backup(source: &Path, destination: &Path) -> Result<Self> {
        if destination.exists() {
            return Err(CatalogError::InvalidData(
                "복원 위치에 이미 파일이 있습니다. 새 이름을 사용하세요.".into(),
            ));
        }
        let connection = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let app: i64 = connection.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if app != APPLICATION_ID || !(1..=SCHEMA_VERSION).contains(&version) {
            return Err(CatalogError::UnsupportedDatabase);
        }
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staging = tempfile::tempdir_in(parent)?;
        let snapshot = staging.path().join("restore.sqlite");
        let source = Self {
            connection,
            migration_backup: None,
        };
        source.backup(&snapshot)?;
        let checked = Self::open(&snapshot)?;
        checked.validate()?;
        checked.backup(destination)?;
        Self::open(destination)
    }

    /// SQLite 무결성과 모든 사진의 편집·선별을 확인한다. 손상을 중립 값으로 숨기지 않는다.
    pub fn validate(&self) -> Result<()> {
        let integrity: String = self
            .connection
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let foreign_errors = self
            .connection
            .prepare("PRAGMA foreign_key_check")?
            .exists([])?;
        if integrity != "ok" || foreign_errors {
            return Err(CatalogError::InvalidData(
                "카탈로그 무결성 검사 실패".into(),
            ));
        }
        let mut offset = 0;
        let mut read = 0;
        loop {
            let photos = self.list(offset, 100)?;
            if photos.is_empty() {
                break;
            }
            for photo in &photos {
                crate::validate_selection(&photo.selection)?;
                crate::validate_capture(photo.metadata.capture.as_ref())?;
            }
            read += photos.len() as u64;
            offset += photos.len() as u32;
        }
        if read != self.count()? {
            return Err(CatalogError::InvalidData(
                "사진과 편집/위치 행의 수가 다릅니다.".into(),
            ));
        }
        Ok(())
    }

    /// 검토한 원문이 그대로일 때만 충돌을 해결하며 이전 편집과 외부 원문을 DB에 보관한다.
    pub fn resolve_xmp(
        &mut self,
        id: &PhotoId,
        revision: i64,
        reviewed: Option<&[u8]>,
        choice: XmpChoice,
    ) -> Result<Photo> {
        let photo = self.load(id)?;
        let (_, expected, _) = self.identity(id)?;
        if !photo.online || stamp(&photo.path)? != expected {
            return Err(CatalogError::SourceChanged);
        }
        let current = crate::read_sidecar(&photo.path.with_extension("xmp"))
            .map_err(CatalogError::InvalidData)?;
        if current.as_deref() != reviewed {
            return Err(CatalogError::Conflict);
        }
        let state = current
            .as_deref()
            .map(xmp::parse)
            .transpose()
            .map_err(CatalogError::InvalidData)?;
        if choice == XmpChoice::External && state.is_none() {
            return Err(CatalogError::InvalidData(
                "가져올 외부 XMP가 없습니다.".into(),
            ));
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current_revision: i64 = tx.query_row(
            "SELECT revision FROM edits WHERE photo_id=?1",
            [id.as_str()],
            |r| r.get(0),
        )?;
        if current_revision != revision || photo.revision != revision {
            return Err(CatalogError::Conflict);
        }
        tx.execute("INSERT INTO recovery_edits(photo_id,revision,payload,rating,flag,label,external_xmp,created_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,CAST(unixepoch('subsec')*1000 AS INTEGER))", params![id.as_str(),revision,codec::encode(&photo.spec),photo.selection.rating,photo.selection.flag,photo.selection.label,current.as_deref().unwrap_or_default()])?;
        let next = revision.checked_add(1).ok_or(CatalogError::Conflict)?;
        let (spec, selection) = if choice == XmpChoice::External {
            let state = state.as_ref().unwrap();
            (&state.spec, &state.selection)
        } else {
            (&photo.spec, &photo.selection)
        };
        tx.execute(
            "UPDATE edits SET payload=?2,revision=?3 WHERE photo_id=?1",
            params![id.as_str(), codec::encode(spec), next],
        )?;
        tx.execute(
            "UPDATE selections SET rating=?2,flag=?3,label=?4 WHERE photo_id=?1",
            params![
                id.as_str(),
                selection.rating,
                selection.flag,
                selection.label
            ],
        )?;
        tx.execute("UPDATE xmp_sync SET baseline=?2,state=?3,synced_revision=?4,last_error=NULL WHERE photo_id=?1", params![id.as_str(),current,if choice == XmpChoice::External {"synced"} else {"pending"},if choice == XmpChoice::External {Some(next)} else {None}])?;
        if crate::read_sidecar(&photo.path.with_extension("xmp"))
            .map_err(CatalogError::InvalidData)?
            .as_deref()
            != reviewed
        {
            return Err(CatalogError::Conflict);
        }
        tx.commit()?;
        self.load(id)
    }
}
