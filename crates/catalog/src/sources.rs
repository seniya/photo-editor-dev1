//! 라이브러리 소스: 가져오기 단위·폴더·컬렉션(ADR-0125).
//!
//! 라이트룸의 카탈로그/폴더/컬렉션 패널처럼 한 카탈로그 안의 사진을 범위로 나눈다.
//! 소스는 검색 조건의 한 축이며, 편집·선별 정본이나 원본 파일은 바꾸지 않는다.
use super::{Catalog, CatalogError, PhotoId, Result};
use rusqlite::{OptionalExtension, TransactionBehavior, params, types::Value};
use std::path::PathBuf;

/// 한 번에 컬렉션에 넣거나 뺄 수 있는 사진 수. 한 페이지(100장)의 열 배다.
pub const COLLECTION_CHANGE_LIMIT: usize = 1000;
/// 소스 목록이 반환하는 최근 가져오기 수.
pub const IMPORT_LIST_LIMIT: u32 = 200;
/// 소스 목록이 반환하는 폴더 수. 넘으면 `folders_truncated`로 알린다.
pub const FOLDER_LIST_LIMIT: u32 = 5000;
/// 컬렉션 이름 최대 문자 수.
pub const COLLECTION_NAME_LIMIT: usize = 128;
/// 스마트 컬렉션 조건 문자열 최대 바이트.
pub const SMART_FILTER_LIMIT: usize = 8192;
/// 스마트 컬렉션 최대 개수.
pub const SMART_COLLECTION_LIMIT: usize = 100;
/// 빠른 컬렉션 이름. 사용자는 바꿀 수 없다.
pub const QUICK_COLLECTION_NAME: &str = "빠른 컬렉션";

/// 검색 범위. 기본값은 카탈로그 전체다.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Source {
    /// 카탈로그의 모든 사진.
    #[default]
    All,
    /// 한 번의 가져오기로 처음 등록된 사진.
    Import(i64),
    /// 한 폴더의 사진. `path`는 목록이 준 구분자 포함 폴더 문자열이다.
    Folder { path: String, recursive: bool },
    /// 사용자 컬렉션.
    Collection(i64),
}

/// 가져오기 한 번의 요약.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSummary {
    pub id: i64,
    /// 가져온 폴더. 이전 버전 묶음은 빈 경로다.
    pub root: PathBuf,
    pub started_ms: i64,
    /// 정상 완주 시각. 진행 중이거나 중단되면 `None`이다.
    pub finished_ms: Option<i64>,
    /// 이 단위 도입 전에 가져온 사진 묶음인지 여부.
    pub legacy: bool,
    /// 이 가져오기로 처음 등록된 사진 수.
    pub photos: u64,
}

/// 사진이 있는 폴더 하나(하위 폴더 제외 수).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderSummary {
    /// 구분자로 끝나는 폴더 문자열. `Source::Folder`에 그대로 넘긴다.
    pub path: String,
    pub photos: u64,
}

/// 사용자 컬렉션 요약.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionSummary {
    pub id: i64,
    pub name: String,
    pub photos: u64,
    /// 빠른 컬렉션 여부(이름 변경·삭제 불가).
    pub quick: bool,
}

/// 스마트 컬렉션: 이름 붙인 검색 조건. 담긴 사진은 적용할 때 검색으로 정해진다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmartCollectionSummary {
    pub id: i64,
    pub name: String,
    /// studio가 만든 조건 문자열(버전 포함). 카탈로그는 해석하지 않는다.
    pub filter: String,
}

/// 소스 패널이 한 번에 읽는 목록. 같은 읽기 스냅숏에서 만든다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    /// 카탈로그 전체 사진 수.
    pub total: u64,
    /// 최근 가져오기부터(사진이 1장 이상인 것만, 진행 중인 가져오기는 0장이어도 포함).
    pub imports: Vec<ImportSummary>,
    /// 폴더 문자열 순.
    pub folders: Vec<FolderSummary>,
    /// 폴더 수가 제한을 넘어 목록을 자른 경우.
    pub folders_truncated: bool,
    /// 이름 순(빠른 컬렉션이 맨 앞).
    pub collections: Vec<CollectionSummary>,
    /// 이름 순.
    pub smart: Vec<SmartCollectionSummary>,
}

impl Sources {
    /// 가장 최근 가져오기. 라이트룸의 "이전 가져오기"에 해당한다.
    pub fn latest_import(&self) -> Option<&ImportSummary> {
        self.imports.first()
    }

    /// 빠른 컬렉션. 이행이 이름 충돌로 만들지 못했으면 없다.
    pub fn quick_collection(&self) -> Option<&CollectionSummary> {
        self.collections.iter().find(|c| c.quick)
    }

    /// 목록에 없는 가져오기·컬렉션을 가리키는 범위인지 확인한다. 폴더는 비어도 유효하다.
    pub fn contains(&self, source: &Source) -> bool {
        match source {
            Source::All | Source::Folder { .. } => true,
            Source::Import(id) => self.imports.iter().any(|i| i.id == *id),
            Source::Collection(id) => self.collections.iter().any(|c| c.id == *id),
        }
    }
}

impl Catalog {
    /// 소스 패널용 가져오기·폴더·컬렉션 목록을 읽는다. 파일 I/O는 하지 않는다.
    pub fn sources(&self) -> Result<Sources> {
        let tx = self.connection.unchecked_transaction()?;
        let total: i64 = tx.query_row("SELECT count(*) FROM photos", [], |r| r.get(0))?;
        let imports = {
            let mut statement = tx.prepare(
                "SELECT i.id,i.root,i.started_ms,i.finished_ms,i.legacy,
                        (SELECT count(*) FROM photos p WHERE p.import_id=i.id) AS n
                 FROM imports i
                 WHERE n>0 OR i.id=(SELECT import_id FROM import_checkpoint WHERE slot=1 AND completed=0)
                 ORDER BY i.started_ms DESC,i.id DESC LIMIT ?1",
            )?;
            statement
                .query_map([IMPORT_LIST_LIMIT], |row| {
                    Ok(ImportSummary {
                        id: row.get(0)?,
                        root: PathBuf::from(row.get::<_, String>(1)?),
                        started_ms: row.get(2)?,
                        finished_ms: row.get(3)?,
                        legacy: row.get(4)?,
                        photos: row.get::<_, i64>(5)? as u64,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut folders = {
            let mut statement = tx.prepare(
                "SELECT folder,count(*) FROM locations GROUP BY folder ORDER BY folder LIMIT ?1",
            )?;
            statement
                .query_map([FOLDER_LIST_LIMIT + 1], |row| {
                    Ok(FolderSummary {
                        path: row.get(0)?,
                        photos: row.get::<_, i64>(1)? as u64,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        let folders_truncated = folders.len() > FOLDER_LIST_LIMIT as usize;
        folders.truncate(FOLDER_LIST_LIMIT as usize);
        let collections = {
            let mut statement = tx.prepare(
                "SELECT c.id,c.name,(SELECT count(*) FROM collection_photos m WHERE m.collection_id=c.id),c.quick
                 FROM collections c ORDER BY c.quick DESC,c.name COLLATE NOCASE,c.id",
            )?;
            statement
                .query_map([], |row| {
                    Ok(CollectionSummary {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        photos: row.get::<_, i64>(2)? as u64,
                        quick: row.get(3)?,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        let smart = {
            let mut statement = tx.prepare(
                "SELECT id,name,filter FROM smart_collections ORDER BY name COLLATE NOCASE,id",
            )?;
            statement
                .query_map([], |row| {
                    Ok(SmartCollectionSummary {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        filter: row.get(2)?,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        tx.commit()?;
        Ok(Sources {
            total: total as u64,
            imports,
            folders,
            folders_truncated,
            collections,
            smart,
        })
    }

    /// 새 컬렉션을 만든다. 이름은 앞뒤 공백을 지우며 대소문자 무시 중복을 거부한다.
    pub fn create_collection(&mut self, name: &str) -> Result<i64> {
        let name = collection_name(name)?;
        self.connection
            .query_row(
                "INSERT INTO collections(name,created_ms) VALUES(?1,CAST(unixepoch('subsec') * 1000 AS INTEGER)) RETURNING id",
                [name],
                |row| row.get(0),
            )
            .map_err(duplicate_name)
    }

    /// 컬렉션 이름을 바꾼다. 담긴 사진은 그대로다.
    pub fn rename_collection(&mut self, id: i64, name: &str) -> Result<()> {
        let name = collection_name(name)?;
        self.reject_quick(id)?;
        let changed = self
            .connection
            .execute(
                "UPDATE collections SET name=?2 WHERE id=?1",
                params![id, name],
            )
            .map_err(duplicate_name)?;
        if changed != 1 {
            return Err(CatalogError::NotFound);
        }
        Ok(())
    }

    /// 컬렉션과 구성만 지운다. 사진·편집·원본은 지우지 않는다.
    pub fn delete_collection(&mut self, id: i64) -> Result<()> {
        self.reject_quick(id)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM collection_photos WHERE collection_id=?1", [id])?;
        if tx.execute("DELETE FROM collections WHERE id=?1", [id])? != 1 {
            return Err(CatalogError::NotFound);
        }
        tx.commit()?;
        Ok(())
    }

    /// 사진을 컬렉션에 넣는다. 이미 있는 사진은 건너뛰고 새로 넣은 수를 반환한다.
    pub fn add_to_collection(&mut self, id: i64, photos: &[PhotoId]) -> Result<u64> {
        check_change(photos)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx
            .query_row("SELECT 1 FROM collections WHERE id=?1", [id], |_| Ok(()))
            .optional()?
            .is_none()
        {
            return Err(CatalogError::NotFound);
        }
        let mut added = 0;
        for photo in photos {
            let known = tx
                .query_row("SELECT 1 FROM photos WHERE id=?1", [photo.as_str()], |_| {
                    Ok(())
                })
                .optional()?
                .is_some();
            if !known {
                return Err(CatalogError::NotFound);
            }
            added += tx.execute(
                "INSERT OR IGNORE INTO collection_photos(collection_id,photo_id,added_ms)
                 VALUES(?1,?2,CAST(unixepoch('subsec') * 1000 AS INTEGER))",
                params![id, photo.as_str()],
            )? as u64;
        }
        tx.commit()?;
        Ok(added)
    }

    /// 사진을 컬렉션에서 뺀다. 사진 자체는 카탈로그에 남는다. 뺀 수를 반환한다.
    pub fn remove_from_collection(&mut self, id: i64, photos: &[PhotoId]) -> Result<u64> {
        check_change(photos)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut removed = 0;
        for photo in photos {
            removed += tx.execute(
                "DELETE FROM collection_photos WHERE collection_id=?1 AND photo_id=?2",
                params![id, photo.as_str()],
            )? as u64;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// 각 사진을 컬렉션에 있으면 빼고 없으면 넣는다(라이트룸 B 키). (넣은 수, 뺀 수)를 반환한다.
    pub fn toggle_in_collection(&mut self, id: i64, photos: &[PhotoId]) -> Result<(u64, u64)> {
        check_change(photos)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx
            .query_row("SELECT 1 FROM collections WHERE id=?1", [id], |_| Ok(()))
            .optional()?
            .is_none()
        {
            return Err(CatalogError::NotFound);
        }
        let (mut added, mut removed) = (0, 0);
        for photo in photos {
            let gone = tx.execute(
                "DELETE FROM collection_photos WHERE collection_id=?1 AND photo_id=?2",
                params![id, photo.as_str()],
            )?;
            if gone == 1 {
                removed += 1;
                continue;
            }
            if tx
                .query_row("SELECT 1 FROM photos WHERE id=?1", [photo.as_str()], |_| {
                    Ok(())
                })
                .optional()?
                .is_none()
            {
                return Err(CatalogError::NotFound);
            }
            tx.execute(
                "INSERT INTO collection_photos(collection_id,photo_id,added_ms)
                 VALUES(?1,?2,CAST(unixepoch('subsec') * 1000 AS INTEGER))",
                params![id, photo.as_str()],
            )?;
            added += 1;
        }
        tx.commit()?;
        Ok((added, removed))
    }

    /// 컬렉션의 사진을 모두 뺀다(사진은 카탈로그에 남음). 뺀 수를 반환한다.
    pub fn clear_collection(&mut self, id: i64) -> Result<u64> {
        Ok(self
            .connection
            .execute("DELETE FROM collection_photos WHERE collection_id=?1", [id])?
            as u64)
    }

    /// 사진을 카탈로그에서만 제거한다(원본·XMP 파일은 건드리지 않는다). 편집·선별·이력·컬렉션 구성·지문·복구 사본을
    /// 한 트랜잭션으로 지우고 제거한 수를 반환한다. 없는 ID는 건너뛴다. 격자 마스크는 참조가 끊겨 무결성 점검의
    /// 미사용 격자 정리 대상이 된다. 사진 간 작업 되돌리기의 같은 묶음에 속한 다른 사진 기록은 남는다.
    pub fn remove_photos(&mut self, photos: &[PhotoId]) -> Result<u64> {
        check_change(photos)?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut removed = 0;
        // 마스터를 지우면 가상 사본도 함께 지운다(사본은 마스터 위치 없이 남을 수 없다). 사본을 먼저 지운다.
        let mut expanded = Vec::new();
        for photo in photos {
            let mut statement = tx.prepare("SELECT id FROM photos WHERE master_id=?1")?;
            for copy in statement.query_map([photo.as_str()], |r| r.get::<_, String>(0))? {
                expanded.push(PhotoId(copy?));
            }
        }
        expanded.extend(photos.iter().cloned());
        expanded.dedup();
        for photo in &expanded {
            let id = photo.as_str();
            for table in [
                "collection_photos",
                "snapshots",
                "photo_info",
                "history_quarantine",
                "edit_operations",
                "edit_history",
                "recovery_edits",
                "source_fingerprints",
                "xmp_sync",
                "selections",
                "edits",
                "locations",
            ] {
                tx.execute(&format!("DELETE FROM {table} WHERE photo_id=?1"), [id])?;
            }
            removed += tx.execute("DELETE FROM photos WHERE id=?1", [id])? as u64;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// 스마트 컬렉션을 만든다. 이름은 일반 컬렉션과 별도로 대소문자 무시 유일하다.
    pub fn create_smart_collection(&mut self, name: &str, filter: &str) -> Result<i64> {
        let name = collection_name(name)?;
        if filter.is_empty() || filter.len() > SMART_FILTER_LIMIT {
            return Err(CatalogError::InvalidData(format!(
                "스마트 컬렉션 조건은 1~{SMART_FILTER_LIMIT}바이트입니다."
            )));
        }
        let count: i64 =
            self.connection
                .query_row("SELECT count(*) FROM smart_collections", [], |r| r.get(0))?;
        if count as usize >= SMART_COLLECTION_LIMIT {
            return Err(CatalogError::InvalidData(format!(
                "스마트 컬렉션은 최대 {SMART_COLLECTION_LIMIT}개입니다."
            )));
        }
        self.connection
            .query_row(
                "INSERT INTO smart_collections(name,filter,created_ms) VALUES(?1,?2,CAST(unixepoch('subsec') * 1000 AS INTEGER)) RETURNING id",
                params![name, filter],
                |row| row.get(0),
            )
            .map_err(duplicate_name)
    }

    /// 스마트 컬렉션을 지운다. 사진에는 영향이 없다.
    pub fn delete_smart_collection(&mut self, id: i64) -> Result<()> {
        if self
            .connection
            .execute("DELETE FROM smart_collections WHERE id=?1", [id])?
            != 1
        {
            return Err(CatalogError::NotFound);
        }
        Ok(())
    }

    /// 빠른 컬렉션은 이름 변경·삭제를 거부한다.
    fn reject_quick(&self, id: i64) -> Result<()> {
        let quick: Option<bool> = self
            .connection
            .query_row("SELECT quick FROM collections WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        if quick == Some(true) {
            return Err(CatalogError::InvalidData(
                "빠른 컬렉션은 이름을 바꾸거나 지울 수 없습니다. 비우기를 사용하세요.".into(),
            ));
        }
        Ok(())
    }

    /// 사진이 처음 등록된 가져오기 ID. 테스트·진단용이다.
    pub fn photo_import(&self, id: &PhotoId) -> Result<Option<i64>> {
        self.connection
            .query_row(
                "SELECT import_id FROM photos WHERE id=?1",
                [id.as_str()],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(CatalogError::NotFound)
    }
}

/// 컬렉션 이름을 정리하고 길이·제어 문자를 검증한다.
fn collection_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > COLLECTION_NAME_LIMIT
        || name.chars().any(char::is_control)
    {
        return Err(CatalogError::InvalidData(format!(
            "컬렉션 이름은 1~{COLLECTION_NAME_LIMIT}자이며 제어 문자를 쓸 수 없습니다."
        )));
    }
    Ok(name)
}

/// UNIQUE 위반을 사용자에게 보일 이름 중복 오류로 바꾼다.
fn duplicate_name(error: rusqlite::Error) -> CatalogError {
    if let rusqlite::Error::SqliteFailure(code, _) = &error
        && code.code == rusqlite::ErrorCode::ConstraintViolation
    {
        return CatalogError::InvalidData("같은 이름의 컬렉션이 이미 있습니다.".into());
    }
    error.into()
}

/// 컬렉션 변경 한 번의 사진 수를 제한한다.
fn check_change(photos: &[PhotoId]) -> Result<()> {
    if photos.len() > COLLECTION_CHANGE_LIMIT {
        return Err(CatalogError::InvalidData(format!(
            "컬렉션 변경은 한 번에 최대 {COLLECTION_CHANGE_LIMIT}장입니다."
        )));
    }
    Ok(())
}

/// 검색 조건에 소스 범위를 더한다. 폴더 하위 포함은 접두사 범위로 인덱스를 쓴다.
pub(crate) fn source_clause(
    source: &Source,
    parameter: &mut dyn FnMut(Value) -> String,
) -> Option<String> {
    match source {
        Source::All => None,
        Source::Import(id) => {
            let value = parameter(Value::Integer(*id));
            Some(format!("p.import_id={value}"))
        }
        Source::Folder { path, recursive } => {
            if *recursive && let Some(upper) = prefix_upper(path) {
                let low = parameter(Value::Text(path.clone()));
                let high = parameter(Value::Text(upper));
                Some(format!("l.folder>={low} AND l.folder<{high}"))
            } else {
                let value = parameter(Value::Text(path.clone()));
                Some(format!("l.folder={value}"))
            }
        }
        Source::Collection(id) => {
            let value = parameter(Value::Integer(*id));
            Some(format!(
                "EXISTS(SELECT 1 FROM collection_photos m WHERE m.collection_id={value} AND m.photo_id=p.id)"
            ))
        }
    }
}

/// 구분자로 끝나는 폴더 문자열 뒤에 오는 모든 하위 경로보다 큰 첫 문자열을 만든다.
fn prefix_upper(folder: &str) -> Option<String> {
    let last = folder.chars().last()?;
    if last != '/' && last != '\\' {
        return None;
    }
    let mut upper = folder[..folder.len() - last.len_utf8()].to_owned();
    upper.push(char::from_u32(last as u32 + 1)?);
    Some(upper)
}

/// 폴더 문자열 검증: 비었거나 구분자로 끝나지 않으면 목록이 만든 값이 아니다.
pub(crate) fn valid_source(source: &Source) -> bool {
    match source {
        Source::Folder { path, .. } => {
            !path.is_empty() && path.chars().count() <= 4096 && prefix_upper(path).is_some()
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 하위 폴더 범위는 같은 접두사의 형제 폴더를 포함하지 않는다.
    #[test]
    fn prefix_upper_bounds_only_descendants() {
        let upper = prefix_upper("/a/b/").unwrap();
        assert_eq!(upper, "/a/b0");
        for inside in ["/a/b/", "/a/b/c/", "/a/b/zzz/"] {
            assert!(inside >= "/a/b/" && inside < upper.as_str(), "{inside}");
        }
        for outside in ["/a/b-x/", "/a/bb/", "/a/", "/a/c/"] {
            assert!(
                !(outside >= "/a/b/" && outside < upper.as_str()),
                "{outside}"
            );
        }
        assert_eq!(prefix_upper("C:\\x\\").unwrap(), "C:\\x]");
        assert_eq!(prefix_upper("/a/b"), None);
    }
}
