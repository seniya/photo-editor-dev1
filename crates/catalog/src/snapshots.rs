//! 사진별 스냅샷(roadmap_131 D3, Lightroom Snapshots 패널).
//!
//! 스냅샷은 이름 붙인 편집 상태의 사본이다. 편집 정본(`edits`)·이력·XMP를 바꾸지 않으며,
//! 적용은 studio가 일반 편집으로 처리한다(되돌리기 가능). 사진을 카탈로그에서 제거하면 함께 지운다.
use super::{Catalog, CatalogError, PhotoId, Result, codec, mask_store};
use photo_core::edit::EditSpec;
use rusqlite::params;

/// 스냅샷 이름 최대 문자 수.
pub const SNAPSHOT_NAME_LIMIT: usize = 128;
/// 사진 한 장의 최대 스냅샷 수. 목록이 한 패널 안에서 끝나도록 제한한다.
pub const SNAPSHOT_LIMIT: usize = 200;

/// 저장된 스냅샷 하나.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub id: i64,
    pub name: String,
    pub created_ms: i64,
    pub spec: EditSpec,
}

/// 앞뒤 공백을 지운 이름을 검사한다.
fn snapshot_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > SNAPSHOT_NAME_LIMIT {
        return Err(CatalogError::InvalidData(format!(
            "스냅샷 이름은 1~{SNAPSHOT_NAME_LIMIT}자여야 합니다."
        )));
    }
    Ok(name)
}

impl Catalog {
    /// 사진의 스냅샷을 만든 순서대로 읽는다. 해독할 수 없는 행은 오류로 알린다(고치지 않는다).
    pub fn snapshots(&self, photo: &PhotoId) -> Result<Vec<Snapshot>> {
        let mut statement = self.connection.prepare(
            "SELECT id,name,created_ms,payload FROM snapshots WHERE photo_id=?1 ORDER BY id",
        )?;
        let rows = statement
            .query_map([&photo.0], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Vec<u8>>(3)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(id, name, created_ms, payload)| {
                Ok(Snapshot {
                    id,
                    name,
                    created_ms,
                    spec: codec::decode(&payload)?,
                })
            })
            .collect()
    }

    /// 스냅샷을 추가하고 새 ID를 돌려준다. 참조하는 격자 마스크가 저장되어 있어야 한다.
    pub fn add_snapshot(&mut self, photo: &PhotoId, name: &str, spec: &EditSpec) -> Result<i64> {
        let name = snapshot_name(name)?;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let exists: i64 =
            tx.query_row("SELECT count(*) FROM photos WHERE id=?1", [&photo.0], |r| {
                r.get(0)
            })?;
        if exists == 0 {
            return Err(CatalogError::NotFound);
        }
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM snapshots WHERE photo_id=?1",
            [&photo.0],
            |r| r.get(0),
        )?;
        if count as usize >= SNAPSHOT_LIMIT {
            return Err(CatalogError::InvalidData(format!(
                "스냅샷은 사진마다 {SNAPSHOT_LIMIT}개까지 저장합니다."
            )));
        }
        mask_store::ensure_mask_rasters(&tx, spec)?;
        let id = tx.query_row(
            "INSERT INTO snapshots(photo_id,name,created_ms,payload)
             VALUES(?1,?2,CAST(unixepoch('subsec') * 1000 AS INTEGER),?3) RETURNING id",
            params![photo.0, name, codec::encode(spec)],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// 스냅샷 이름을 바꾼다. 다른 사진의 스냅샷은 바꾸지 않는다.
    pub fn rename_snapshot(&mut self, photo: &PhotoId, id: i64, name: &str) -> Result<()> {
        let name = snapshot_name(name)?;
        let changed = self.connection.execute(
            "UPDATE snapshots SET name=?3 WHERE id=?1 AND photo_id=?2",
            params![id, photo.0, name],
        )?;
        if changed != 1 {
            return Err(CatalogError::NotFound);
        }
        Ok(())
    }

    /// 스냅샷을 지운다. 편집 정본은 그대로다.
    pub fn delete_snapshot(&mut self, photo: &PhotoId, id: i64) -> Result<()> {
        let changed = self.connection.execute(
            "DELETE FROM snapshots WHERE id=?1 AND photo_id=?2",
            params![id, photo.0],
        )?;
        if changed != 1 {
            return Err(CatalogError::NotFound);
        }
        Ok(())
    }
}
