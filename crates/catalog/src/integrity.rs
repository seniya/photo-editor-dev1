//! 카탈로그 SQLite 정본을 변경하지 않는 제한 무결성 검사.
use crate::{APPLICATION_ID, Catalog, CatalogError, Result, SCHEMA_VERSION};
use rusqlite::types::ValueRef;
use sha2::{Digest, Sha256};

const ISSUE_LIMIT: usize = 100;

/// 빠른 페이지 검사와 사용자가 명시한 전체 페이지 검사를 구분한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatabaseCheck {
    Quick,
    Full,
}

/// 한 SQLite 읽기 시점의 스키마·필수 행·외래키 검사와 범위 토큰이다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseIntegrity {
    pub check: DatabaseCheck,
    pub application_id: i64,
    pub schema_version: i64,
    pub photo_count: u64,
    pub location_count: u64,
    pub edit_count: u64,
    pub selection_count: u64,
    pub xmp_count: u64,
    pub missing_required_rows: u64,
    pub foreign_key_errors: u64,
    /// 전체 검사에서 확인한 래스터 마스크 행 수. 빠른 검사에서는 0이다.
    pub mask_raster_rows: u64,
    /// 해시·정규 인코딩·크기가 맞지 않는 래스터 마스크 행 수.
    pub mask_raster_invalid: u64,
    pub issues: Vec<String>,
    pub issues_truncated: bool,
    pub scope_token: String,
}

impl DatabaseIntegrity {
    /// 스키마와 모든 제한 검사 결과가 정상인지 반환한다.
    pub fn healthy(&self) -> bool {
        self.application_id == APPLICATION_ID
            && self.schema_version == SCHEMA_VERSION
            && self.missing_required_rows == 0
            && self.foreign_key_errors == 0
            && self.mask_raster_invalid == 0
            && self.issues.is_empty()
    }
}

impl Catalog {
    /// 현재 연결에서 DB를 쓰지 않고 quick/full, 외래키, 필수 1:1 행을 검사한다.
    pub fn integrity_snapshot(&self, check: DatabaseCheck) -> Result<DatabaseIntegrity> {
        let application_id = self
            .connection
            .pragma_query_value(None, "application_id", |row| row.get(0))?;
        let schema_version = self
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        let pragma = match check {
            DatabaseCheck::Quick => "PRAGMA quick_check",
            DatabaseCheck::Full => "PRAGMA integrity_check",
        };
        let (issues, issues_truncated) = limited_pragma_issues(&self.connection, pragma)?;
        let foreign_key_errors = nonnegative(self.connection.query_row(
            "SELECT count(*) FROM pragma_foreign_key_check",
            [],
            |row| row.get(0),
        )?)?;
        let photo_count = count(&self.connection, "photos")?;
        let location_count = count(&self.connection, "locations")?;
        let edit_count = count(&self.connection, "edits")?;
        let selection_count = count(&self.connection, "selections")?;
        let xmp_count = count(&self.connection, "xmp_sync")?;
        let missing_required_rows = nonnegative(self.connection.query_row(
            "SELECT count(*) FROM photos p \
             LEFT JOIN locations l ON l.photo_id=p.location_id \
             LEFT JOIN edits e ON e.photo_id=p.id \
             LEFT JOIN selections s ON s.photo_id=p.id \
             LEFT JOIN xmp_sync x ON x.photo_id=p.id \
             WHERE l.photo_id IS NULL OR e.photo_id IS NULL OR s.photo_id IS NULL OR x.photo_id IS NULL",
            [],
            |row| row.get(0),
        )?)?;
        // 래스터 행은 모두 해독해야 하므로 사용자가 명시한 전체 검사에서만 확인한다.
        let rasters = match check {
            DatabaseCheck::Quick => crate::MaskRasterCheck::default(),
            DatabaseCheck::Full => self.check_mask_rasters()?,
        };
        let scope_token = scope_token(self)?;
        Ok(DatabaseIntegrity {
            check,
            application_id,
            schema_version,
            photo_count,
            location_count,
            edit_count,
            selection_count,
            xmp_count,
            missing_required_rows,
            foreign_key_errors,
            mask_raster_rows: rasters.rows,
            mask_raster_invalid: rasters.invalid,
            issues,
            issues_truncated,
            scope_token,
        })
    }
}

/// 이름이 고정된 정본 테이블의 행 수를 안전하게 읽는다.
fn count(connection: &rusqlite::Connection, table: &str) -> Result<u64> {
    let sql = match table {
        "photos" => "SELECT count(*) FROM photos",
        "locations" => "SELECT count(*) FROM locations",
        "edits" => "SELECT count(*) FROM edits",
        "selections" => "SELECT count(*) FROM selections",
        "xmp_sync" => "SELECT count(*) FROM xmp_sync",
        _ => return Err(CatalogError::InvalidData("알 수 없는 정본 테이블".into())),
    };
    nonnegative(connection.query_row(sql, [], |row| row.get(0))?)
}

/// SQLite의 음수일 수 없는 집계를 공개 u64 범위로 검증한다.
fn nonnegative(value: i64) -> Result<u64> {
    u64::try_from(value).map_err(|_| CatalogError::InvalidData("음수 DB 집계".into()))
}

/// SQLite 검사 메시지를 100개로 제한하고 단일 `ok`는 정상으로 접는다.
fn limited_pragma_issues(
    connection: &rusqlite::Connection,
    pragma: &str,
) -> Result<(Vec<String>, bool)> {
    let mut statement = connection.prepare(pragma)?;
    let mut rows = statement.query([])?;
    let mut issues = Vec::new();
    let mut truncated = false;
    while let Some(row) = rows.next()? {
        let message: String = row.get(0)?;
        if message == "ok" && issues.is_empty() {
            continue;
        }
        if issues.len() < ISSUE_LIMIT {
            issues.push(message);
        } else {
            truncated = true;
        }
    }
    Ok((issues, truncated))
}

/// 경로·편집 payload를 노출하지 않고 정본 범위 변경을 감지할 SHA-256 토큰을 만든다.
fn scope_token(catalog: &Catalog) -> Result<String> {
    let mut statement = catalog.connection.prepare(
        "SELECT p.id,e.revision,l.byte_size,l.modified_stamp,l.online,x.state,\
         coalesce(x.synced_revision,-1),length(e.payload),coalesce(length(x.baseline),-1),\
         s.rating,s.flag,length(s.label) FROM photos p \
         JOIN locations l ON l.photo_id=p.location_id JOIN edits e ON e.photo_id=p.id \
         JOIN selections s ON s.photo_id=p.id JOIN xmp_sync x ON x.photo_id=p.id ORDER BY p.id",
    )?;
    let mut rows = statement.query([])?;
    let mut hasher = Sha256::new();
    while let Some(row) = rows.next()? {
        for index in 0..12 {
            match row.get_ref(index)? {
                ValueRef::Null => hasher.update([0]),
                ValueRef::Integer(value) => {
                    hasher.update([1]);
                    hasher.update(value.to_le_bytes());
                }
                ValueRef::Real(value) => {
                    hasher.update([2]);
                    hasher.update(value.to_le_bytes());
                }
                ValueRef::Text(value) => {
                    hasher.update([3]);
                    hasher.update(value.len().to_le_bytes());
                    hasher.update(value);
                }
                ValueRef::Blob(value) => {
                    hasher.update([4]);
                    hasher.update(value.len().to_le_bytes());
                    hasher.update(value);
                }
            }
        }
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PhotoMetadata, Selection};
    use photo_core::edit::EditSpec;

    /// 정상 DB는 quick/full 검사와 필수 1:1 행 수가 모두 일치한다.
    #[test]
    fn healthy_database_passes_quick_and_full_checks() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("photo.dng");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        for check in [DatabaseCheck::Quick, DatabaseCheck::Full] {
            let report = catalog.integrity_snapshot(check).unwrap();
            assert!(report.healthy());
            assert_eq!(report.photo_count, 1);
            assert_eq!(report.location_count, 1);
            assert_eq!(report.edit_count, 1);
            assert_eq!(report.selection_count, 1);
            assert_eq!(report.xmp_count, 1);
        }
    }

    /// 정본 편집 변경은 경로를 노출하지 않는 범위 토큰을 바꾼다.
    #[test]
    fn scope_token_changes_after_catalog_write() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("secret-photo.dng");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let before = catalog
            .integrity_snapshot(DatabaseCheck::Quick)
            .unwrap()
            .scope_token;
        let mut spec = EditSpec::neutral();
        spec.set_exposure_ev(1.0);
        catalog
            .save(&photo.id, photo.revision, &spec, &Selection::default())
            .unwrap();
        let after = catalog
            .integrity_snapshot(DatabaseCheck::Quick)
            .unwrap()
            .scope_token;
        assert_ne!(before, after);
        assert!(!after.contains("secret-photo"));
    }

    /// 필수 1:1 행 누락은 SQLite 페이지가 정상이어도 정본 경고로 검출한다.
    #[test]
    fn missing_required_row_is_not_reported_as_healthy() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("photo.dng");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        catalog
            .connection
            .execute(
                "DELETE FROM selections WHERE photo_id=?1",
                [photo.id.as_str()],
            )
            .unwrap();
        let report = catalog.integrity_snapshot(DatabaseCheck::Quick).unwrap();
        assert_eq!(report.missing_required_rows, 1);
        assert!(!report.healthy());
    }
}
