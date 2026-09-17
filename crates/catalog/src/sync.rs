//! DB 버전·기준 원문을 확인하고 같은 폴더의 임시 파일로 XMP를 교체한다.
use super::{Catalog, CatalogError, PHOTO_QUERY, Photo, PhotoId, Result, read_photo, xmp};
use rusqlite::params;
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// RAW 임포트 필터와 같은 파일명의 사이드카 충돌 검사에 사용하는 확장자다.
pub const RAW_EXTENSIONS: &[&str] = &[
    "arw", "srf", "sr2", "cr2", "cr3", "crw", "nef", "nrw", "raf", "dng", "orf", "rw2", "raw",
    "x3f", "3fr", "fff", "pef", "srw", "erf", "mrw", "iiq", "mos", "kdc", "dcr", "rwl", "gpr",
];

/// 정본 저장과 구분하는 외부 파일 동기화 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStatus {
    Synced,
    Conflict,
    Failed,
}
impl SyncStatus {
    /// DB에 쓰는 상태 이름.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Synced => "synced",
            Self::Conflict => "conflict",
            Self::Failed => "failed",
        }
    }
}

/// 어느 편집 버전에 대한 결과인지 UI가 확인할 수 있도록 ID·버전을 포함한다.
#[derive(Debug)]
pub struct SyncReport {
    pub id: PhotoId,
    pub revision: i64,
    pub path: PathBuf,
    pub status: SyncStatus,
    pub message: Option<String>,
    pub backup: Option<PathBuf>,
}

/// XMP 재구축 검토가 파일 I/O 전에 고정하는 DB 정본과 원본 stamp다.
#[derive(Clone, Debug)]
pub struct XmpRebuildSource {
    pub photo: Photo,
    pub baseline: Option<crate::XmpBytes>,
    pub synced_revision: Option<i64>,
    pub raw_byte_size: i64,
    pub raw_modified_stamp: String,
}

/// 재구축 병합 결과와 검토 원문을 소유하며 DB/파일 공개는 하지 않는다.
pub struct PreparedXmpRebuild {
    source: XmpRebuildSource,
    reviewed: Option<crate::XmpBytes>,
    generated: std::result::Result<Vec<u8>, Failure>,
}

impl XmpRebuildSource {
    /// 검토 입력을 DB 없는 작업자에서 검사·병합하고 공개 직전 재검사할 근거를 보존한다.
    pub fn prepare_rebuild(self, reviewed: Option<crate::XmpBytes>) -> PreparedXmpRebuild {
        let generated = (|| {
            source_unchanged(
                &self.photo.path,
                self.raw_byte_size,
                &self.raw_modified_stamp,
            )?;
            check_name_collision(&self.photo.path)?;
            if read(&self.photo.path.with_extension("xmp"))?.as_deref() != reviewed.as_deref() {
                return Err(conflict("검토 뒤 외부 XMP가 바뀌었습니다."));
            }
            xmp::merge(
                reviewed.as_deref().or(self.baseline.as_deref()),
                &self.photo.spec,
                &self.photo.selection,
            )
            .map_err(|error| conflict(&error))
        })();
        PreparedXmpRebuild {
            source: self,
            reviewed,
            generated,
        }
    }
}

/// DB에서 고정한 단일 동기화 입력. 작업자는 DB 연결을 소유하지 않는다.
pub struct XmpSyncInput {
    photo: Photo,
    baseline: Option<Vec<u8>>,
    size: i64,
    stamp: String,
}

/// 제한 읽기·병합을 마친 입력. 공개는 최신 정본을 확인하는 writer만 수행한다.
pub struct PreparedXmpSync {
    preparation_ms: f64,
    input: XmpSyncInput,
    generated: std::result::Result<Vec<u8>, Failure>,
}

impl PreparedXmpSync {
    /// DB 대기·파일 공개와 구분하는 입력 읽기·병합의 벽시계 경과다.
    pub fn preparation_ms(&self) -> f64 {
        self.preparation_ms
    }
}

impl XmpSyncInput {
    /// 파일 준비 중 새 저장을 허용하며 원본·동명·외부 원문 충돌을 미리 검사한다.
    pub fn prepare(self) -> PreparedXmpSync {
        let started = std::time::Instant::now();
        let generated = (|| {
            source_unchanged(&self.photo.path, self.size, &self.stamp)?;
            check_name_collision(&self.photo.path)?;
            let generated = xmp::merge(
                self.baseline.as_deref(),
                &self.photo.spec,
                &self.photo.selection,
            )
            .map_err(|error| conflict(&error))?;
            let current = read(&self.photo.path.with_extension("xmp"))?;
            if current.as_deref() != self.baseline.as_deref()
                && current.as_deref() != Some(generated.as_slice())
            {
                return Err(conflict(
                    "외부 XMP가 기준 문서와 다릅니다. 두 편집을 보존했습니다.",
                ));
            }
            Ok(generated)
        })();
        PreparedXmpSync {
            preparation_ms: started.elapsed().as_secs_f64() * 1000.,
            input: self,
            generated,
        }
    }
}

struct Written {
    bytes: Vec<u8>,
    backup: Option<PathBuf>,
}
struct Failure {
    status: SyncStatus,
    message: String,
}
impl From<std::io::Error> for Failure {
    /// I/O 실패는 외부 충돌과 구분하고 정본 편집을 유지한다.
    fn from(error: std::io::Error) -> Self {
        Self {
            status: SyncStatus::Failed,
            message: error.to_string(),
        }
    }
}

/// 최초 가져오기에서도 사용한다. 링크를 따라 쓰게 될 기준이나 무제한 문서를 만들지 않는다.
pub fn read_sidecar(path: &Path) -> std::result::Result<Option<Vec<u8>>, String> {
    read(path).map_err(|e| e.message)
}

/// 심볼릭 링크와 큰 문서는 자동 저장 대상에서 제외한다.
fn read(path: &Path) -> std::result::Result<Option<Vec<u8>>, Failure> {
    let stat = match fs::symlink_metadata(path) {
        Ok(stat) => stat,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if stat.file_type().is_symlink() || !stat.is_file() {
        return Err(conflict("XMP가 일반 파일이 아닙니다."));
    }
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((xmp::MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > xmp::MAX_BYTES {
        return Err(conflict("XMP가 1 MiB를 넘습니다."));
    }
    Ok(Some(bytes))
}

/// 충돌은 자동 재시도나 덮어쓰기로 해결하지 않는다.
fn conflict(message: &str) -> Failure {
    Failure {
        status: SyncStatus::Conflict,
        message: message.into(),
    }
}

/// 카탈로그 미등록 JPEG/다른 RAW까지 검사해 동명 사이드카 공유를 막는다.
fn check_name_collision(source: &Path) -> std::result::Result<(), Failure> {
    let parent = source
        .parent()
        .ok_or_else(|| conflict("원본 폴더가 없습니다."))?;
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| conflict("원본 이름 오류"))?;
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        if entry.path() == source {
            continue;
        }
        #[cfg(windows)]
        if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(&source.file_name().unwrap_or_default().to_string_lossy())
        {
            continue;
        }
        let path = entry.path();
        let same_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|other| other.eq_ignore_ascii_case(stem));
        let photo = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| {
                RAW_EXTENSIONS
                    .iter()
                    .chain(["jpg", "jpeg"].iter())
                    .any(|known| known.eq_ignore_ascii_case(ext))
            });
        if same_stem && photo && !entry.file_type()?.is_dir() {
            return Err(conflict(
                "같은 이름의 RAW/JPEG가 XMP를 공유합니다. 자동 동기화를 보류합니다.",
            ));
        }
    }
    Ok(())
}

/// 재구축 계획 전에 RAW stamp·동명 sidecar·폴더와 대상 권한을 쓰기 없이 제한 검사한다.
pub fn preflight_xmp_rebuild(source: &XmpRebuildSource) -> std::result::Result<(), String> {
    if !source.photo.online
        || source_unchanged(
            &source.photo.path,
            source.raw_byte_size,
            &source.raw_modified_stamp,
        )
        .is_err()
    {
        return Err("원본 위치 또는 stamp가 카탈로그 기준과 다릅니다.".into());
    }
    check_name_collision(&source.photo.path).map_err(|error| error.message)?;
    let destination = source.photo.path.with_extension("xmp");
    let parent = destination
        .parent()
        .ok_or_else(|| "XMP 폴더가 없습니다.".to_string())?;
    if fs::metadata(parent)
        .map_err(|error| error.to_string())?
        .permissions()
        .readonly()
    {
        return Err("XMP 폴더가 읽기 전용입니다.".into());
    }
    if destination.exists()
        && fs::metadata(&destination)
            .map_err(|error| error.to_string())?
            .permissions()
            .readonly()
    {
        return Err("XMP가 읽기 전용입니다.".into());
    }
    Ok(())
}

/// 준비한 바이트도 공개 직전 원문·동명 검사를 다시 거쳐 원자 교체한다.
fn write_generated(
    photo: &Photo,
    expected_current: Option<&[u8]>,
    generated: Vec<u8>,
) -> std::result::Result<Written, Failure> {
    check_name_collision(&photo.path)?;
    let destination = photo.path.with_extension("xmp");
    let current = read(&destination)?;
    // 파일 교체 후 DB 완료 기록 전에 중단된 경우 같은 생성 결과임을 확인하고 복구한다.
    if current.as_deref() == Some(generated.as_slice()) {
        return Ok(Written {
            bytes: generated,
            backup: None,
        });
    }
    if current.as_deref() != expected_current {
        return Err(conflict(
            "외부 XMP가 기준 문서와 다릅니다. 두 편집을 보존했습니다.",
        ));
    }
    if current.is_some() && fs::metadata(&destination)?.permissions().readonly() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "XMP가 읽기 전용입니다.",
        )
        .into());
    }
    let parent = destination
        .parent()
        .ok_or_else(|| conflict("XMP 폴더가 없습니다."))?;
    let mut temp = tempfile::Builder::new()
        .prefix(".photo-xmp-")
        .tempfile_in(parent)?;
    temp.write_all(&generated)?;
    temp.as_file().sync_all()?;
    let mut backup = None;
    if let Some(bytes) = current.as_ref() {
        let mut previous = tempfile::Builder::new()
            .prefix(&format!(
                ".photo-xmp-{}-r{}-previous-",
                photo.id.as_str(),
                photo.revision
            ))
            .suffix(".xmp")
            .tempfile_in(parent)?;
        previous.write_all(bytes)?;
        previous.as_file().sync_all()?;
        // 기존 XMP의 파일 권한은 교체본에도 유지한다.
        temp.as_file()
            .set_permissions(fs::metadata(&destination)?.permissions())?;
        let (file, path) = previous.keep().map_err(|e| e.error)?;
        drop(file);
        backup = Some(path);
    }
    // 임시 파일/백업을 준비하는 사이 외부 문서가 바뀌었는지 다시 확인한다.
    if read(&destination)?.as_deref() != expected_current {
        return Err(conflict("저장 준비 중 XMP가 변경되었습니다."));
    }
    let file = if expected_current.is_none() {
        temp.persist_noclobber(&destination).map_err(|e| e.error)?
    } else {
        temp.persist(&destination).map_err(|e| e.error)?
    };
    file.sync_all()?;
    #[cfg(unix)]
    fs::File::open(parent)?.sync_all()?;
    let published =
        read(&destination)?.ok_or_else(|| conflict("공개한 XMP를 다시 읽을 수 없습니다."))?;
    if published != generated {
        return Err(conflict("공개한 XMP 바이트가 쓰기 계획과 다릅니다."));
    }
    let reparsed = xmp::parse(&published).map_err(|error| conflict(&error))?;
    if reparsed.spec != photo.spec || reparsed.selection != photo.selection {
        return Err(conflict("공개한 XMP 소유 값이 카탈로그 정본과 다릅니다."));
    }
    Ok(Written {
        bytes: generated,
        backup,
    })
}

impl Catalog {
    /// 전체 또는 지정 ID의 재구축 정본·baseline·RAW stamp를 안정 ID 순서로 읽는다.
    pub fn xmp_rebuild_sources(&self, ids: Option<&[PhotoId]>) -> Result<Vec<XmpRebuildSource>> {
        if let Some(ids) = ids {
            crate::review_budget::check_rows(ids.len()).map_err(CatalogError::InvalidData)?;
        }
        let requested = ids.map(|ids| ids.iter().cloned().collect::<HashSet<_>>());
        if ids.is_some_and(|ids| ids.len() != requested.as_ref().map_or(0, HashSet::len)) {
            return Err(CatalogError::InvalidData("중복 사진 ID가 있습니다.".into()));
        }
        let mut statement = self
            .connection
            .prepare(&format!("{PHOTO_QUERY} ORDER BY p.id"))?;
        let rows = statement.query_map([], read_photo)?;
        let mut details = self.connection.prepare(
            "SELECT x.baseline,x.synced_revision,l.byte_size,l.modified_stamp \
             FROM xmp_sync x JOIN locations l ON l.photo_id=x.photo_id WHERE x.photo_id=?1",
        )?;
        let mut sources = Vec::new();
        let budget = crate::review_budget::ByteBudget::new(crate::review_budget::MAX_REVIEW_BYTES);
        for row in rows {
            let photo = row?;
            if requested
                .as_ref()
                .is_some_and(|ids| !ids.contains(&photo.id))
            {
                continue;
            }
            crate::review_budget::check_rows(sources.len() + 1)
                .map_err(CatalogError::InvalidData)?;
            // BLOB 복사 전에 SQLite 길이로 예산을 승인한다. 이 메서드는 읽기만 한다.
            let bytes: i64 = self.connection.query_row(
                "SELECT COALESCE(length(baseline),0) FROM xmp_sync WHERE photo_id=?1",
                [photo.id.as_str()],
                |row| row.get(0),
            )?;
            budget
                .reserve(usize::try_from(bytes).unwrap_or(usize::MAX))
                .map_err(CatalogError::InvalidData)?;
            let (baseline, synced_revision, raw_byte_size, raw_modified_stamp) = details
                .query_row([photo.id.as_str()], |row| {
                    Ok((
                        row.get::<_, Option<Vec<u8>>>(0)?.map(crate::XmpBytes::from),
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                    ))
                })?;
            sources.push(XmpRebuildSource {
                photo,
                baseline,
                synced_revision,
                raw_byte_size,
                raw_modified_stamp,
            });
        }
        if requested
            .as_ref()
            .is_some_and(|ids| ids.len() != sources.len())
        {
            return Err(CatalogError::NotFound);
        }
        Ok(sources)
    }

    /// 적용 직전 DB/RAW/현재 XMP를 다시 확인하고 파일 검증 뒤에만 동기화 완료를 기록한다.
    pub fn rebuild_xmp(
        &mut self,
        source: &XmpRebuildSource,
        reviewed: Option<&[u8]>,
    ) -> Result<SyncReport> {
        self.finish_xmp_rebuild(
            source
                .clone()
                .prepare_rebuild(reviewed.map(crate::XmpBytes::from)),
        )
    }

    /// 준비 이후 최신 DB·RAW·검토 원문을 다시 대조하고 writer에서만 파일을 공개한다.
    pub fn finish_xmp_rebuild(&mut self, prepared: PreparedXmpRebuild) -> Result<SyncReport> {
        let PreparedXmpRebuild {
            source,
            reviewed,
            generated,
        } = prepared;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let photo = tx.query_row(
            &format!("{PHOTO_QUERY} WHERE p.id=?1"),
            [source.photo.id.as_str()],
            read_photo,
        )?;
        let (baseline, synced_revision, byte_size, modified_stamp): (
            Option<Vec<u8>>,
            Option<i64>,
            i64,
            String,
        ) = tx.query_row(
            "SELECT x.baseline,x.synced_revision,l.byte_size,l.modified_stamp \
             FROM xmp_sync x JOIN locations l ON l.photo_id=x.photo_id WHERE x.photo_id=?1",
            [source.photo.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        if photo.path != source.photo.path
            || photo.revision != source.photo.revision
            || photo.spec != source.photo.spec
            || photo.selection != source.photo.selection
            || photo.sync_state != source.photo.sync_state
            || baseline.as_deref() != source.baseline.as_deref()
            || synced_revision != source.synced_revision
            || byte_size != source.raw_byte_size
            || modified_stamp != source.raw_modified_stamp
            || !photo.online
        {
            return Err(CatalogError::Conflict);
        }
        source_unchanged(&photo.path, byte_size, &modified_stamp)
            .map_err(|_| CatalogError::SourceChanged)?;
        if read(&photo.path.with_extension("xmp"))
            .map_err(|error| CatalogError::InvalidData(error.message))?
            .as_deref()
            != reviewed.as_deref()
        {
            return Err(CatalogError::Conflict);
        }
        let result =
            generated.and_then(|bytes| write_generated(&photo, reviewed.as_deref(), bytes));
        let (status, message, backup) = match result {
            Ok(written) => {
                tx.execute(
                    "UPDATE xmp_sync SET state='synced',synced_revision=?2,baseline=?3,last_error=NULL WHERE photo_id=?1",
                    params![photo.id.as_str(), photo.revision, written.bytes],
                )?;
                (SyncStatus::Synced, None, written.backup)
            }
            Err(error) => {
                tx.execute(
                    "UPDATE xmp_sync SET state=?2,last_error=?3 WHERE photo_id=?1",
                    params![photo.id.as_str(), error.status.as_str(), error.message],
                )?;
                (error.status, Some(error.message), None)
            }
        };
        tx.commit()?;
        Ok(SyncReport {
            id: photo.id,
            revision: photo.revision,
            path: photo.path.with_extension("xmp"),
            status,
            message,
            backup,
        })
    }

    /// 파일 접근 없이 한 사진의 최신 정본과 baseline을 고정한다.
    pub fn xmp_sync_input(&self, id: &PhotoId, revision: i64) -> Result<XmpSyncInput> {
        let photo = self.load(id)?;
        if photo.revision != revision {
            return Err(CatalogError::Conflict);
        }
        if !photo.online {
            return Err(CatalogError::SourceChanged);
        }
        let (baseline, size, stamp) = self.connection.query_row(
            "SELECT x.baseline,l.byte_size,l.modified_stamp FROM xmp_sync x JOIN locations l ON l.photo_id=x.photo_id WHERE x.photo_id=?1",
            [id.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        Ok(XmpSyncInput {
            photo,
            baseline,
            size,
            stamp,
        })
    }

    /// 동기 호출도 같은 준비/최신 정본 확인 계약을 사용한다.
    pub fn sync_xmp(&mut self, id: &PhotoId, revision: i64) -> Result<SyncReport> {
        let prepared = self.xmp_sync_input(id, revision)?.prepare();
        self.finish_xmp_sync(prepared)
    }

    /// 이전 revision·경로·baseline 결과를 쓰기 전에 거절하고 파일 공개 뒤 완료를 기록한다.
    pub fn finish_xmp_sync(&mut self, prepared: PreparedXmpSync) -> Result<SyncReport> {
        let XmpSyncInput {
            photo: expected,
            baseline,
            size,
            stamp,
        } = prepared.input;
        let id = &expected.id;
        let revision = expected.revision;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let photo = tx.query_row(
            &format!("{PHOTO_QUERY} WHERE p.id=?1"),
            [id.as_str()],
            read_photo,
        )?;
        let current: (Option<Vec<u8>>, i64, String) = tx.query_row(
            "SELECT x.baseline,l.byte_size,l.modified_stamp FROM xmp_sync x JOIN locations l ON l.photo_id=x.photo_id WHERE x.photo_id=?1",
            [id.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        if photo.revision != revision
            || photo.path != expected.path
            || !photo.online
            || photo.spec != expected.spec
            || photo.selection != expected.selection
            || current != (baseline.clone(), size, stamp.clone())
        {
            return Err(CatalogError::Conflict);
        }
        let result = prepared.generated.and_then(|generated| {
            source_unchanged(&photo.path, size, &stamp)?;
            write_generated(&photo, baseline.as_deref(), generated)
        });
        let (status, message, backup) = match result {
            Ok(written) => {
                tx.execute("UPDATE xmp_sync SET state='synced',synced_revision=?2,baseline=?3,last_error=NULL WHERE photo_id=?1",
                    params![id.as_str(), revision, written.bytes])?;
                (SyncStatus::Synced, None, written.backup)
            }
            Err(error) => {
                tx.execute(
                    "UPDATE xmp_sync SET state=?2,last_error=?3 WHERE photo_id=?1",
                    params![id.as_str(), error.status.as_str(), error.message],
                )?;
                (error.status, Some(error.message), None)
            }
        };
        tx.commit()?;
        Ok(SyncReport {
            id: id.clone(),
            revision,
            path: photo.path.with_extension("xmp"),
            status,
            message,
            backup,
        })
    }

    /// 명시적 재시도는 최신 버전만 pending으로 돌리고 외부 baseline은 보존한다.
    pub fn retry_xmp(&mut self, id: &PhotoId, revision: i64) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE xmp_sync SET state='pending',last_error=NULL WHERE photo_id=?1 AND EXISTS (SELECT 1 FROM edits WHERE photo_id=?1 AND revision=?2)",
            params![id.as_str(), revision],
        )?;
        if changed != 1 {
            return Err(CatalogError::Conflict);
        }
        Ok(())
    }

    /// 준비를 시작하지 못한 사진을 격리하며 더 최신 저장의 pending은 건드리지 않는다.
    pub fn fail_xmp_preparation(
        &mut self,
        id: &PhotoId,
        revision: i64,
        message: &str,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE xmp_sync SET state='failed',last_error=?3 WHERE photo_id=?1 AND state='pending' AND EXISTS (SELECT 1 FROM edits WHERE photo_id=?1 AND revision=?2)",
            params![id.as_str(), revision, message],
        )?;
        Ok(())
    }

    /// 재시작 후 미완료 동기화만 소량 재개하며 충돌/실패를 무한 재시도하지 않는다.
    pub fn pending_xmp(&self, limit: u32) -> Result<Vec<Photo>> {
        self.pending_xmp_after(None, limit)
    }

    /// 안정 ID 커서로 반복 저장 사진이 다른 pending 사진의 준비를 굶기지 않게 한다.
    pub fn pending_xmp_after(&self, after: Option<&PhotoId>, limit: u32) -> Result<Vec<Photo>> {
        let mut statement = self.connection.prepare(&format!(
            "{PHOTO_QUERY} WHERE x.state='pending' AND e.revision>0 AND (?2 IS NULL OR p.id>?2) ORDER BY p.id LIMIT ?1"
        ))?;
        let rows = statement.query_map(
            params![limit.min(16), after.map(PhotoId::as_str)],
            read_photo,
        )?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }
}

/// 원본이 교체되었거나 분리된 상태에서는 원래 편집의 XMP를 새 파일 옆에 쓰지 않는다.
fn source_unchanged(path: &Path, size: i64, stamp: &str) -> std::result::Result<(), Failure> {
    let stat = fs::metadata(path)?;
    let modified = match stat.modified()?.duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos().to_string(),
        Err(error) => format!("-{}", error.duration().as_nanos()),
    };
    if !stat.is_file() || stat.len() != size as u64 || modified != stamp {
        return Err(conflict("원본 변경이 감지되어 XMP 동기화를 보류합니다."));
    }
    Ok(())
}
