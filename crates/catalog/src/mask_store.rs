//! 원본 좌표 래스터 마스크의 내용 주소 저장소(DB v8 `mask_rasters`).
//!
//! 정본 DB 안에 두므로 백업·복원·재연결이 기존 DB 경계를 그대로 따른다(ADR-0103이
//! 외부 부속 파일을 기각한 이유). 행의 키는 정규 인코딩 바이트의 SHA-256이다. 같은
//! 격자는 한 번만 저장되고, 읽을 때마다 해시·정규 인코딩·머리글 크기를 다시 확인해
//! 손상된 값을 편집에 쓰지 않는다.
//!
//! 편집 명세는 아직 이 키를 참조하지 않는다. 참조가 생기기 전까지 정리는 호출 측이
//! 넘긴 보존 집합으로만 한다.
use crate::{Catalog, CatalogError, Result};
use photo_core::raster_mask::RasterMask;
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

/// 한 행의 인코딩 바이트 상한. 최악의 4096² 원값 격자(약 16.1MiB)를 담는다.
pub const MAX_ENCODED_BYTES: usize = 17 * 1024 * 1024;

/// 래스터 마스크의 내용 주소(정규 인코딩의 SHA-256).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaskRasterId(pub [u8; 32]);

impl MaskRasterId {
    /// 인코딩 바이트에서 주소를 계산한다.
    pub fn of(encoded: &[u8]) -> Self {
        Self(Sha256::digest(encoded).into())
    }

    /// 소문자 16진수 표기(진단·로그용).
    pub fn hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// 저장소의 전체 검사 결과. 경로·픽셀 없이 개수만 담는다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaskRasterCheck {
    /// 검사한 행 수.
    pub rows: u64,
    /// 해시·정규 인코딩·크기 열이 맞지 않는 행 수.
    pub invalid: u64,
}

/// 저장된 한 행을 검증하고 해독한다. 어떤 불일치든 손상으로 본다.
fn verify(id: &MaskRasterId, width: i64, height: i64, encoded: &[u8]) -> Result<RasterMask> {
    let corrupted = || CatalogError::InvalidData("래스터 마스크 행이 손상되었습니다.".into());
    if encoded.len() > MAX_ENCODED_BYTES || MaskRasterId::of(encoded) != *id {
        return Err(corrupted());
    }
    let mask = RasterMask::decode(encoded).map_err(|_| corrupted())?;
    if i64::from(mask.width()) != width || i64::from(mask.height()) != height {
        return Err(corrupted());
    }
    Ok(mask)
}

impl Catalog {
    /// 격자를 저장하고 주소를 돌려준다. 이미 같은 주소가 있으면 새로 쓰지 않는다.
    ///
    /// 빈 격자도 저장할 수 있지만, 호출 측은 효과 없는 마스크를 참조하지 않는 편이 낫다.
    /// 기존 행이 손상되어 있으면 덮어쓰지 않고 오류로 알린다.
    pub fn put_mask_raster(&mut self, mask: &RasterMask) -> Result<MaskRasterId> {
        let encoded = mask.encode();
        if encoded.len() > MAX_ENCODED_BYTES {
            return Err(CatalogError::InvalidData(
                "래스터 마스크가 저장 상한을 넘습니다.".into(),
            ));
        }
        let id = MaskRasterId::of(&encoded);
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let existing: Option<(i64, i64, Vec<u8>)> = tx
            .query_row(
                "SELECT width,height,encoded FROM mask_rasters WHERE id=?1",
                [&id.0[..]],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match existing {
            Some((w, h, bytes)) => {
                verify(&id, w, h, &bytes)?;
            }
            None => {
                tx.execute(
                    "INSERT INTO mask_rasters(id,width,height,encoded) VALUES (?1,?2,?3,?4)",
                    params![&id.0[..], mask.width(), mask.height(), encoded],
                )?;
            }
        }
        tx.commit()?;
        Ok(id)
    }

    /// 주소의 격자를 읽는다. 없으면 `None`, 손상되었으면 오류다.
    pub fn mask_raster(&self, id: &MaskRasterId) -> Result<Option<RasterMask>> {
        let row: Option<(i64, i64, Vec<u8>)> = self
            .connection
            .query_row(
                "SELECT width,height,encoded FROM mask_rasters WHERE id=?1",
                [&id.0[..]],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        row.map(|(w, h, bytes)| verify(id, w, h, &bytes))
            .transpose()
    }

    /// `keep`에 없는 행을 지우고 지운 수를 돌려준다. 한 트랜잭션으로 수행한다.
    pub fn prune_mask_rasters(&mut self, keep: &HashSet<MaskRasterId>) -> Result<usize> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let ids = {
            let mut statement = tx.prepare("SELECT id FROM mask_rasters")?;
            statement
                .query_map([], |r| r.get::<_, Vec<u8>>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut removed = 0;
        for raw in ids {
            let keep_row = <[u8; 32]>::try_from(raw.as_slice())
                .is_ok_and(|id| keep.contains(&MaskRasterId(id)));
            if !keep_row {
                removed += tx.execute("DELETE FROM mask_rasters WHERE id=?1", [&raw])?;
            }
        }
        tx.commit()?;
        Ok(removed)
    }

    /// 모든 행을 한 번씩 읽어 해시·정규 인코딩·크기 열을 검사한다. DB를 쓰지 않는다.
    pub fn check_mask_rasters(&self) -> Result<MaskRasterCheck> {
        let mut statement = self
            .connection
            .prepare("SELECT id,width,height,encoded FROM mask_rasters")?;
        let mut rows = statement.query([])?;
        let mut check = MaskRasterCheck::default();
        while let Some(row) = rows.next()? {
            check.rows += 1;
            let raw: Vec<u8> = row.get(0)?;
            let valid = <[u8; 32]>::try_from(raw.as_slice()).is_ok_and(|id| {
                row.get::<_, Vec<u8>>(3)
                    .ok()
                    .zip(row.get::<_, i64>(1).ok().zip(row.get::<_, i64>(2).ok()))
                    .is_some_and(|(bytes, (w, h))| verify(&MaskRasterId(id), w, h, &bytes).is_ok())
            });
            if !valid {
                check.invalid += 1;
            }
        }
        Ok(check)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 임시 디렉터리의 새 카탈로그.
    fn catalog() -> (tempfile::TempDir, Catalog) {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        (dir, catalog)
    }

    /// 대각선 경사 격자.
    fn gradient(w: u32, h: u32) -> RasterMask {
        let alpha = (0..w * h).map(|i| ((i % w + i / w) * 7) as u8).collect();
        RasterMask::from_alpha(w, h, alpha).unwrap()
    }

    /// 저장·재열기·읽기 왕복과 같은 격자의 중복 저장 방지.
    #[test]
    fn put_is_content_addressed_and_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        let mask = gradient(300, 200);
        let id = {
            let mut catalog = Catalog::open(&path).unwrap();
            let id = catalog.put_mask_raster(&mask).unwrap();
            assert_eq!(catalog.put_mask_raster(&mask.clone()).unwrap(), id);
            let count: i64 = catalog
                .connection
                .query_row("SELECT count(*) FROM mask_rasters", [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 1);
            id
        };
        let catalog = Catalog::open(&path).unwrap();
        assert_eq!(catalog.mask_raster(&id).unwrap(), Some(mask));
        assert_eq!(catalog.mask_raster(&MaskRasterId([0; 32])).unwrap(), None);
        assert_eq!(id, MaskRasterId::of(&gradient(300, 200).encode()));
        assert_eq!(id.hex().len(), 64);
    }

    /// 바뀐 바이트·크기 열은 읽기와 검사에서 손상으로 보고되며 덮어쓰기로 숨기지 않는다.
    #[test]
    fn corrupted_rows_are_rejected_not_repaired() {
        let (_dir, mut catalog) = catalog();
        let good = catalog.put_mask_raster(&gradient(20, 10)).unwrap();
        let bad = catalog.put_mask_raster(&gradient(21, 10)).unwrap();
        let sized = catalog.put_mask_raster(&gradient(22, 10)).unwrap();
        catalog
            .connection
            .execute(
                "UPDATE mask_rasters SET encoded=substr(encoded,1,length(encoded)-1)||x'00' WHERE id=?1",
                [&bad.0[..]],
            )
            .unwrap();
        catalog
            .connection
            .execute(
                "UPDATE mask_rasters SET width=23 WHERE id=?1",
                [&sized.0[..]],
            )
            .unwrap();
        assert!(catalog.mask_raster(&good).unwrap().is_some());
        assert!(catalog.mask_raster(&bad).is_err());
        assert!(catalog.mask_raster(&sized).is_err());
        assert!(catalog.put_mask_raster(&gradient(21, 10)).is_err());
        assert_eq!(
            catalog.check_mask_rasters().unwrap(),
            MaskRasterCheck {
                rows: 3,
                invalid: 2
            }
        );
        // 빠른 검사는 래스터를 해독하지 않고, 전체 검사는 손상을 비정상으로 보고한다.
        assert!(
            catalog
                .integrity_snapshot(crate::DatabaseCheck::Quick)
                .unwrap()
                .healthy()
        );
        let full = catalog
            .integrity_snapshot(crate::DatabaseCheck::Full)
            .unwrap();
        assert_eq!((full.mask_raster_rows, full.mask_raster_invalid), (3, 2));
        assert!(!full.healthy());
    }

    /// 보존 집합 밖의 행만 지운다.
    #[test]
    fn prune_keeps_only_listed_rows() {
        let (_dir, mut catalog) = catalog();
        let a = catalog.put_mask_raster(&gradient(4, 4)).unwrap();
        let b = catalog.put_mask_raster(&gradient(5, 4)).unwrap();
        assert_eq!(catalog.prune_mask_rasters(&HashSet::from([a])).unwrap(), 1);
        assert!(catalog.mask_raster(&a).unwrap().is_some());
        assert!(catalog.mask_raster(&b).unwrap().is_none());
        assert_eq!(catalog.prune_mask_rasters(&HashSet::new()).unwrap(), 1);
        assert_eq!(catalog.check_mask_rasters().unwrap().rows, 0);
    }

    /// v7 DB는 이행 전 백업을 남기고 빈 래스터 저장소를 얻는다. 기존 사진은 그대로다.
    #[test]
    fn v7_database_migrates_to_mask_raster_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite");
        {
            let catalog = Catalog::open(&path).unwrap();
            catalog
                .connection
                .execute_batch("DROP TABLE mask_rasters; PRAGMA user_version=7;")
                .unwrap();
        }
        let mut catalog = Catalog::open(&path).unwrap();
        let backup = catalog.migration_backup().unwrap().to_path_buf();
        let old = rusqlite::Connection::open(&backup).unwrap();
        assert_eq!(
            old.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            7
        );
        let version: i64 = catalog
            .connection
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 8);
        let id = catalog.put_mask_raster(&gradient(3, 3)).unwrap();
        assert!(catalog.mask_raster(&id).unwrap().is_some());
        assert!(
            catalog
                .integrity_snapshot(crate::DatabaseCheck::Quick)
                .unwrap()
                .healthy()
        );
    }

    /// 백업 사본에도 래스터 행이 포함된다(정본 DB 안에 두는 이유).
    #[test]
    fn backup_contains_mask_rasters() {
        let (dir, mut catalog) = catalog();
        let mask = gradient(64, 32);
        let id = catalog.put_mask_raster(&mask).unwrap();
        let backup = dir.path().join("backup.sqlite");
        catalog.backup(&backup).unwrap();
        let restored = Catalog::open(&backup).unwrap();
        assert_eq!(restored.mask_raster(&id).unwrap(), Some(mask));
    }
}
