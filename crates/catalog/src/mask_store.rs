//! 원본 좌표 래스터 마스크의 내용 주소 저장소(DB v8 `mask_rasters`).
//!
//! 정본 DB 안에 두므로 백업·복원·재연결이 기존 DB 경계를 그대로 따른다(ADR-0103이
//! 외부 부속 파일을 기각한 이유). 행의 키는 정규 인코딩 바이트의 SHA-256이다. 같은
//! 격자는 한 번만 저장되고, 읽을 때마다 해시·정규 인코딩·머리글 크기를 다시 확인해
//! 손상된 값을 편집에 쓰지 않는다.
//!
//! 편집 명세는 마스크 슬롯 종류4로 이 키를 참조한다(PED9/MasksV2, ADR-0114). 정리는
//! 편집을 담는 모든 열(현재 편집·이력·작업 undo·복구 기록·격리 이력·XMP 기준)을
//! 보수적으로 훑어, 어느 한 곳에라도 주소가 나타나면 남긴다.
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

/// 편집 payload를 담을 수 있는 모든 (표, 열). 새 표가 생기면 여기와 검사를 함께 갱신한다.
const REFERENCE_SOURCES: [(&str, &str); 9] = [
    ("edits", "payload"),
    ("edit_history", "payload"),
    ("history_quarantine", "payload"),
    ("edit_operations", "before_payload"),
    ("edit_operations", "after_payload"),
    ("recovery_edits", "payload"),
    ("recovery_edits", "external_xmp"),
    ("xmp_sync", "baseline"),
    ("snapshots", "payload"),
];

/// 한 주소가 payload에 나타날 수 있는 두 표기.
///
/// PED8/9·PJH1은 16개 정수를 f32 LE로, XMP(MasksV2)는 공백으로 이은 십진수로 담는다.
/// 해독 대신 부분 문자열로 찾으므로 해독되지 않는 격리 이력·외부 편집된 XMP도 참조로
/// 인정한다. 오탐은 행을 남길 뿐이고 미탐만 데이터 손실이므로 이 방향을 택한다.
struct Signature {
    id: MaskRasterId,
    binary: Vec<u8>,
    text: String,
}

impl Signature {
    /// 마스크 슬롯 정규 표기와 같은 16비트 단어 분해로 두 표기를 만든다.
    fn new(id: MaskRasterId) -> Self {
        let words: Vec<f32> =
            id.0.as_chunks::<2>()
                .0
                .iter()
                .map(|p| f32::from(u16::from_be_bytes(*p)))
                .collect();
        Self {
            id,
            binary: words.iter().flat_map(|v| v.to_le_bytes()).collect(),
            text: words
                .iter()
                .map(f32::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

/// 이진 payload 안에 바늘이 있는지 찾는다.
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || haystack.windows(needle.len()).any(|w| w == needle)
}

/// 공백 연속을 한 칸으로 줄인 UTF-8 텍스트(외부 도구가 줄바꿈한 XMP 대비).
fn normalized_text(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// 저장소의 전체 검사 결과. 경로·픽셀 없이 개수만 담는다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaskRasterCheck {
    /// 검사한 행 수.
    pub rows: u64,
    /// 해시·정규 인코딩·크기 열이 맞지 않는 행 수.
    pub invalid: u64,
}

/// 정리 대상 현황. 경로·픽셀 없이 개수와 바이트만 담는다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaskRasterUsage {
    /// 저장된 전체 행 수.
    pub rows: u64,
    /// 어디서도 참조되지 않는 행 수.
    pub unreferenced: u64,
    /// 미참조 행의 인코딩 바이트 합.
    pub unreferenced_bytes: u64,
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

    /// 명세가 참조하는 격자 중 저장소에 없는 주소를 슬롯 순서로 돌려준다.
    pub fn missing_mask_rasters(
        &self,
        spec: &photo_core::edit::EditSpec,
    ) -> Result<Vec<MaskRasterId>> {
        missing(&self.connection, spec)
    }

    /// 격자를 읽어 슬롯 순서로 돌려준다. 래스터가 아닌 슬롯은 `None`이고,
    /// 참조 격자가 없거나 손상되었으면 오류다(조용히 빈 마스크로 대체하지 않는다).
    pub fn mask_rasters_for(
        &self,
        spec: &photo_core::edit::EditSpec,
    ) -> Result<[Option<RasterMask>; photo_core::masks::MASK_COUNT]> {
        let mut out: [Option<RasterMask>; photo_core::masks::MASK_COUNT] = Default::default();
        for (slot, id) in spec.masks().raster_ids().into_iter().enumerate() {
            if let Some(id) = id {
                out[slot] = Some(self.mask_raster(&MaskRasterId(id))?.ok_or_else(|| {
                    CatalogError::InvalidData("참조한 래스터 마스크가 없습니다.".into())
                })?);
            }
        }
        Ok(out)
    }

    /// 편집을 담는 어느 열에서든 참조되는 저장 격자의 주소 집합.
    pub fn referenced_mask_rasters(&self) -> Result<HashSet<MaskRasterId>> {
        referenced(&self.connection)
    }

    /// 어디서도 참조되지 않고 `extra_keep`(예: 앱 밖 사전 설정)에도 없는 행을 지운다.
    /// 참조 수집과 삭제를 한 쓰기 트랜잭션에서 하므로 동시 저장과 경합하지 않는다.
    pub fn prune_unreferenced_mask_rasters(
        &mut self,
        extra_keep: &HashSet<MaskRasterId>,
    ) -> Result<usize> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut keep = referenced(&tx)?;
        keep.extend(extra_keep.iter().copied());
        let removed = prune(&tx, &keep)?;
        tx.commit()?;
        Ok(removed)
    }

    /// 정리 전에 보여 줄 사용 현황: 전체 행 수와 참조·`extra_keep` 어디에도 없는 행의 수·
    /// 인코딩 바이트 합. DB를 쓰지 않으며, 표시 뒤 실제 정리는 다시 수집한 참조로 한다.
    pub fn mask_raster_usage(&self, extra_keep: &HashSet<MaskRasterId>) -> Result<MaskRasterUsage> {
        let mut keep = referenced(&self.connection)?;
        keep.extend(extra_keep.iter().copied());
        let mut statement = self
            .connection
            .prepare("SELECT id,length(encoded) FROM mask_rasters")?;
        let mut rows = statement.query([])?;
        let mut usage = MaskRasterUsage::default();
        while let Some(row) = rows.next()? {
            usage.rows += 1;
            let raw: Vec<u8> = row.get(0)?;
            let kept = <[u8; 32]>::try_from(raw.as_slice())
                .is_ok_and(|id| keep.contains(&MaskRasterId(id)));
            if !kept {
                usage.unreferenced += 1;
                usage.unreferenced_bytes +=
                    row.get::<_, Option<i64>>(1)?.unwrap_or(0).max(0) as u64;
            }
        }
        Ok(usage)
    }

    /// `keep`에 없는 행을 지우고 지운 수를 돌려준다. 한 트랜잭션으로 수행한다.
    pub fn prune_mask_rasters(&mut self, keep: &HashSet<MaskRasterId>) -> Result<usize> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let removed = prune(&tx, keep)?;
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

/// 저장된 모든 행의 주소. 길이가 틀린 키는 손상 검사가 보고하므로 여기서는 건너뛴다.
fn stored_ids(connection: &rusqlite::Connection) -> Result<Vec<Vec<u8>>> {
    let mut statement = connection.prepare("SELECT id FROM mask_rasters")?;
    let ids = statement
        .query_map([], |r| r.get::<_, Vec<u8>>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(ids)
}

/// `keep`에 없는 행을 호출 측 트랜잭션 안에서 지운다.
fn prune(connection: &rusqlite::Connection, keep: &HashSet<MaskRasterId>) -> Result<usize> {
    let mut removed = 0;
    for raw in stored_ids(connection)? {
        let keep_row =
            <[u8; 32]>::try_from(raw.as_slice()).is_ok_and(|id| keep.contains(&MaskRasterId(id)));
        if !keep_row {
            removed += connection.execute("DELETE FROM mask_rasters WHERE id=?1", [&raw])?;
        }
    }
    Ok(removed)
}

/// 모든 참조 열을 한 행씩 흘려 읽으며 아직 찾지 못한 주소만 대조한다.
fn referenced(connection: &rusqlite::Connection) -> Result<HashSet<MaskRasterId>> {
    let mut pending: Vec<Signature> = stored_ids(connection)?
        .into_iter()
        .filter_map(|raw| <[u8; 32]>::try_from(raw.as_slice()).ok())
        .map(|id| Signature::new(MaskRasterId(id)))
        .collect();
    let mut found = HashSet::new();
    for (table, column) in REFERENCE_SOURCES {
        if pending.is_empty() {
            break;
        }
        let mut statement = connection.prepare(&format!(
            "SELECT {column} FROM {table} WHERE {column} IS NOT NULL"
        ))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let bytes = match row.get_ref(0)? {
                rusqlite::types::ValueRef::Blob(b) | rusqlite::types::ValueRef::Text(b) => b,
                _ => continue,
            };
            let text = normalized_text(bytes);
            pending.retain(|sig| {
                let hit = contains(bytes, &sig.binary)
                    || text.as_deref().is_some_and(|t| t.contains(&sig.text));
                if hit {
                    found.insert(sig.id);
                }
                !hit
            });
            if pending.is_empty() {
                break;
            }
        }
    }
    Ok(found)
}

/// 명세의 래스터 참조 중 저장소에 없는 것.
fn missing(
    connection: &rusqlite::Connection,
    spec: &photo_core::edit::EditSpec,
) -> Result<Vec<MaskRasterId>> {
    let mut out = Vec::new();
    for id in spec.masks().raster_ids().into_iter().flatten() {
        let exists: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM mask_rasters WHERE id=?1)",
            [&id[..]],
            |r| r.get(0),
        )?;
        if !exists {
            out.push(MaskRasterId(id));
        }
    }
    Ok(out)
}

/// 사용자 저장 경로의 계약: 참조하는 격자가 같은 트랜잭션에서 보여야 한다.
/// XMP 최초 가져오기·복구는 원래 값을 보존해야 하므로 이 검사를 쓰지 않는다.
pub(crate) fn ensure_mask_rasters(
    connection: &rusqlite::Connection,
    spec: &photo_core::edit::EditSpec,
) -> Result<()> {
    if missing(connection, spec)?.is_empty() {
        Ok(())
    } else {
        Err(CatalogError::InvalidData(
            "저장되지 않은 래스터 마스크를 참조합니다.".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 편집 payload가 아닌 BLOB 열(격자 자체·해시 등).
    const NON_EDIT_BLOBS: &[&str] = &[
        "mask_rasters.id",
        "mask_rasters.encoded",
        "source_fingerprints.sha256",
    ];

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

    /// 사용 현황은 참조·추가 보존 밖의 행만 세고 DB를 바꾸지 않는다.
    #[test]
    fn usage_counts_only_unkept_rows_without_writing() {
        let (_dir, mut catalog) = catalog();
        assert_eq!(
            catalog.mask_raster_usage(&HashSet::new()).unwrap(),
            MaskRasterUsage::default()
        );
        let a = catalog.put_mask_raster(&gradient(4, 4)).unwrap();
        let b = catalog.put_mask_raster(&gradient(5, 4)).unwrap();
        let b_bytes = gradient(5, 4).encode().len() as u64;
        let usage = catalog.mask_raster_usage(&HashSet::from([a])).unwrap();
        assert_eq!(
            usage,
            MaskRasterUsage {
                rows: 2,
                unreferenced: 1,
                unreferenced_bytes: b_bytes
            }
        );
        assert_eq!(
            catalog
                .mask_raster_usage(&HashSet::from([a, b]))
                .unwrap()
                .unreferenced,
            0
        );
        assert_eq!(catalog.check_mask_rasters().unwrap().rows, 2);
    }

    /// 래스터 슬롯 하나를 담은 명세.
    fn raster_spec(id: MaskRasterId, ev: f32) -> photo_core::edit::EditSpec {
        let mut spec = photo_core::edit::EditSpec::neutral();
        let mut values = photo_core::masks::Mask::raster(id.0).values();
        values[9] = ev;
        let mut masks = photo_core::masks::Masks::default();
        masks.0[1] = photo_core::masks::Mask::from_values(&values).unwrap();
        spec.set_masks(masks);
        spec
    }

    /// 등록된 사진 하나와 카탈로그.
    fn photo() -> (tempfile::TempDir, Catalog, crate::Photo) {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("photo.dng");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let photo = catalog
            .register(&raw, &crate::PhotoMetadata::default())
            .unwrap();
        (dir, catalog, photo)
    }

    /// 사용자 저장은 저장된 격자만 참조할 수 있고, PED9로 왕복하며 격자를 슬롯별로 읽는다.
    #[test]
    fn save_requires_stored_raster_and_roundtrips_as_ped9() {
        let (_dir, mut catalog, photo) = photo();
        let mask = gradient(64, 32);
        let id = MaskRasterId::of(&mask.encode());
        let spec = raster_spec(id, 1.5);
        assert!(matches!(
            catalog.save(&photo.id, photo.revision, &spec, &photo.selection),
            Err(CatalogError::InvalidData(_))
        ));
        assert_eq!(catalog.missing_mask_rasters(&spec).unwrap(), vec![id]);
        assert_eq!(catalog.put_mask_raster(&mask).unwrap(), id);
        assert!(catalog.missing_mask_rasters(&spec).unwrap().is_empty());
        catalog
            .save(&photo.id, photo.revision, &spec, &photo.selection)
            .unwrap();
        let loaded = catalog.load(&photo.id).unwrap();
        assert_eq!(loaded.spec, spec);
        let payload: Vec<u8> = catalog
            .connection
            .query_row(
                "SELECT payload FROM edits WHERE photo_id=?1",
                [photo.id.as_str()],
                |r| r.get(0),
            )
            .unwrap();
        assert!(payload.starts_with(b"PED9"));
        let rasters = catalog.mask_rasters_for(&loaded.spec).unwrap();
        assert!(rasters[0].is_none() && rasters[2].is_none());
        assert_eq!(rasters[1].as_ref(), Some(&mask));
    }

    /// 현재 편집에서 빠져도 작업 undo 기록·XMP 기준 텍스트가 참조하면 남기고,
    /// 모든 참조가 사라진 뒤에만 지운다.
    #[test]
    fn prune_unreferenced_scans_every_edit_column() {
        let (_dir, mut catalog, photo) = photo();
        let kept = catalog.put_mask_raster(&gradient(8, 8)).unwrap();
        let orphan = catalog.put_mask_raster(&gradient(9, 8)).unwrap();
        let xmp_only = catalog.put_mask_raster(&gradient(10, 8)).unwrap();
        let revision = catalog
            .save(
                &photo.id,
                photo.revision,
                &raster_spec(kept, 1.),
                &photo.selection,
            )
            .unwrap();
        // 외부 도구가 줄바꿈해 다시 쓴 XMP도 참조로 인정한다.
        let xmp = photo_core::xmp::to_xmp(&raster_spec(xmp_only, 0.5)).replace(' ', "\n  ");
        catalog
            .connection
            .execute(
                "UPDATE xmp_sync SET baseline=?2 WHERE photo_id=?1",
                rusqlite::params![photo.id.as_str(), xmp.as_bytes()],
            )
            .unwrap();
        assert_eq!(
            catalog.referenced_mask_rasters().unwrap(),
            HashSet::from([kept, xmp_only])
        );
        assert_eq!(
            catalog
                .prune_unreferenced_mask_rasters(&HashSet::new())
                .unwrap(),
            1
        );
        assert!(catalog.mask_raster(&orphan).unwrap().is_none());
        // 현재 편집을 비워도 작업 기록(before)·영속 이력이 참조하므로 남는다.
        catalog
            .save(
                &photo.id,
                revision,
                &photo_core::edit::EditSpec::neutral(),
                &photo.selection,
            )
            .unwrap();
        assert!(catalog.referenced_mask_rasters().unwrap().contains(&kept));
        catalog
            .connection
            .execute_batch(
                "DELETE FROM edit_operations; DELETE FROM edit_history; UPDATE xmp_sync SET baseline=NULL;",
            )
            .unwrap();
        // 사전 설정처럼 DB 밖 보존 집합도 존중한다.
        assert_eq!(
            catalog
                .prune_unreferenced_mask_rasters(&HashSet::from([xmp_only]))
                .unwrap(),
            1
        );
        assert!(catalog.mask_raster(&kept).unwrap().is_none());
        assert!(catalog.mask_raster(&xmp_only).unwrap().is_some());
    }

    /// 편집 payload를 담을 수 있는 BLOB 열이 모두 참조 수집 대상이거나 명시적 제외인지 확인한다.
    /// 새 표를 추가하고 여기를 갱신하지 않으면 정리가 참조를 놓칠 수 있으므로 실패시킨다.
    #[test]
    fn reference_sources_cover_every_blob_column() {
        let (_dir, catalog) = catalog();
        let tables: Vec<String> = catalog
            .connection
            .prepare(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        let mut blobs = HashSet::new();
        for table in tables {
            let mut statement = catalog
                .connection
                .prepare(&format!("PRAGMA table_info({table})"))
                .unwrap();
            let columns: Vec<(String, String)> = statement
                .query_map([], |r| Ok((r.get(1)?, r.get(2)?)))
                .unwrap()
                .collect::<std::result::Result<_, _>>()
                .unwrap();
            for (column, kind) in columns {
                if kind.eq_ignore_ascii_case("BLOB") {
                    blobs.insert(format!("{table}.{column}"));
                }
            }
        }
        let mut expected: HashSet<String> = REFERENCE_SOURCES
            .iter()
            .map(|(t, c)| format!("{t}.{c}"))
            .collect();
        expected.extend(NON_EDIT_BLOBS.iter().map(|s| s.to_string()));
        assert_eq!(blobs, expected);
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
        assert_eq!(version, crate::SCHEMA_VERSION);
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
