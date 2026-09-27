//! 제한 이력 저널과 사진 간 명시 작업. 정본 편집/XMP pending과 같은 트랜잭션이다.
use crate::{Catalog, CatalogError, PhotoId, Result, Selection, codec};
use photo_core::edit::EditSpec;
use rusqlite::{OptionalExtension, Transaction, params};

/// 현재 위치를 포함한 최대 101개 명세. PJH1은 길이로 구분한 PED payload를 담는다.
#[derive(Clone, Debug, PartialEq)]
pub struct EditJournal {
    /// 현재 편집에 해당하는 위치.
    pub cursor: usize,
    /// undo/현재/redo 순서의 명세.
    pub specs: Vec<EditSpec>,
}

/// 최근 명시 작업의 한 사진. 저장된 ID/revision으로만 되돌린다.
#[derive(Clone, Debug)]
pub struct EditOperation {
    /// 단조 증가하는 행 ID.
    pub seq: i64,
    /// 여러 사진의 한 작업을 묶는 불투명 ID.
    pub operation: String,
    /// 안정 사진 ID.
    pub photo_id: PhotoId,
    /// 되돌릴 이전 명세.
    pub before: EditSpec,
    /// 검토 당시 저장 결과.
    pub after: EditSpec,
    /// 적용 전 재확인할 정본 revision.
    pub revision: i64,
}

const MAX_BYTES: usize = 512 * 1024;

/// 일관되지 않은 이력은 현재 편집과 함께 저장하지 않는다.
fn invalid() -> CatalogError {
    CatalogError::InvalidData("편집 이력 버전·크기·현재 위치가 유효하지 않습니다.".into())
}

impl EditJournal {
    /// 사진의 현재 값과 위치·개수 계약을 검증한다.
    pub fn validate(&self, current: &EditSpec) -> Result<()> {
        if self.specs.is_empty()
            || self.specs.len() > 101
            || self.specs.get(self.cursor) != Some(current)
        {
            return Err(invalid());
        }
        Ok(())
    }

    /// 가변 길이 PED를 감싸며 현재 버전의 알 수 없는 편집은 읽기 단계에서 거부한다.
    fn encode(&self, current: &EditSpec) -> Result<Vec<u8>> {
        self.validate(current)?;
        let mut data = b"PJH1".to_vec();
        data.extend_from_slice(&(self.cursor as u32).to_le_bytes());
        data.extend_from_slice(&(self.specs.len() as u32).to_le_bytes());
        for spec in &self.specs {
            let bytes = codec::encode(spec);
            data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(&bytes);
        }
        if data.len() > MAX_BYTES {
            return Err(invalid());
        }
        Ok(data)
    }

    /// 길이를 먼저 제한하고 정확히 소비된 저널만 허용한다.
    fn decode(data: &[u8], current: &EditSpec) -> Result<Self> {
        if data.len() < 12 || data.len() > MAX_BYTES || &data[..4] != b"PJH1" {
            return Err(invalid());
        }
        let cursor = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
        let count = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        if count == 0 || count > 101 {
            return Err(invalid());
        }
        let mut remaining = &data[12..];
        let mut specs = Vec::with_capacity(count);
        for _ in 0..count {
            let len = remaining.get(..4).ok_or_else(invalid)?;
            let len = u32::from_le_bytes(len.try_into().unwrap()) as usize;
            remaining = &remaining[4..];
            specs.push(codec::decode(remaining.get(..len).ok_or_else(invalid)?)?);
            remaining = &remaining[len..];
        }
        let result = Self { cursor, specs };
        result.validate(current)?;
        if !remaining.is_empty() {
            return Err(invalid());
        }
        Ok(result)
    }
}

impl Catalog {
    /// 카탈로그 작업 ID를 만든다. ID 생성은 편집 상태를 변경하지 않는다.
    pub fn new_edit_operation(&self) -> Result<String> {
        Ok(self
            .connection
            .query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0))?)
    }

    /// 손상된 이력은 오류로 격리하고 호출자는 현재 정본 편집을 계속 사용할 수 있다.
    pub fn edit_journal(
        &self,
        id: &PhotoId,
        revision: i64,
        current: &EditSpec,
    ) -> Result<Option<EditJournal>> {
        let row: Option<(i64, i64)> = self
            .connection
            .query_row(
                "SELECT revision,length(payload) FROM edit_history WHERE photo_id=?1",
                [&id.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((stored_revision, len)) = row else {
            return Ok(None);
        };
        if stored_revision != revision || len > MAX_BYTES as i64 {
            return Err(invalid());
        }
        let data: Vec<u8> = self.connection.query_row(
            "SELECT payload FROM edit_history WHERE photo_id=?1",
            [&id.0],
            |r| r.get(0),
        )?;
        EditJournal::decode(&data, current).map(Some)
    }

    /// 명시 저장 경계에서 이력과 정본·XMP pending을 한 번에 커밋한다.
    pub fn save_with_journal(
        &mut self,
        id: &PhotoId,
        revision: i64,
        spec: &EditSpec,
        selection: &Selection,
        journal: Option<&EditJournal>,
        operation: Option<&str>,
    ) -> Result<i64> {
        crate::validate_selection(selection)?;
        let next = revision
            .checked_add(1)
            .filter(|_| revision >= 0)
            .ok_or_else(invalid)?;
        let payload = journal.map(|j| j.encode(spec)).transpose()?;
        let operation = match operation {
            Some(id) if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) => {
                id.to_owned()
            }
            Some(_) => return Err(invalid()),
            None => self.new_edit_operation()?,
        };
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let operation_count: i64 = tx.query_row(
            "SELECT count(*) FROM edit_operations WHERE operation=?1",
            [&operation],
            |r| r.get(0),
        )?;
        if operation_count >= 100 {
            return Err(invalid());
        }
        let before: Vec<u8> = tx
            .query_row(
                "SELECT payload FROM edits WHERE photo_id=?1 AND revision=?2",
                params![id.0, revision],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(CatalogError::Conflict)?;
        let before_spec = codec::decode(&before)?;
        crate::mask_store::ensure_mask_rasters(&tx, spec)?;
        let after = codec::encode(spec);
        write_edit(&tx, id, revision, next, &after)?;
        tx.execute(
            "UPDATE selections SET rating=?2,flag=?3,label=?4 WHERE photo_id=?1",
            params![id.0, selection.rating, selection.flag, selection.label],
        )?;
        if before_spec != *spec {
            tx.execute("INSERT INTO edit_operations(operation,photo_id,before_payload,after_payload,revision) VALUES(?1,?2,?3,?4,?5)",params![operation,id.0,before,after,next])?;
        }
        let fallback = EditJournal {
            cursor: usize::from(before_spec != *spec),
            specs: if before_spec == *spec {
                vec![*spec]
            } else {
                vec![before_spec, *spec]
            },
        };
        // 단순 저장도 기존 저널을 이어가며 외부 변경/손상은 원문을 제한 격리한다.
        let old: Option<(i64,Vec<u8>)> = tx.query_row("SELECT revision,payload FROM edit_history WHERE photo_id=?1 AND length(payload)<=524288", [&id.0], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
        let decoded = old
            .as_ref()
            .filter(|(r, _)| *r == revision)
            .and_then(|(_, d)| EditJournal::decode(d, &before_spec).ok());
        if decoded.is_none() {
            tx.execute("INSERT INTO history_quarantine(photo_id,payload) SELECT photo_id,substr(payload,1,65536) FROM edit_history WHERE photo_id=?1", [&id.0])?;
            tx.execute("DELETE FROM history_quarantine WHERE id NOT IN (SELECT id FROM history_quarantine ORDER BY id DESC LIMIT 8)", [])?;
        }
        let data = if let Some(data) = payload {
            data
        } else if let Some(mut old) = decoded {
            if before_spec != *spec {
                old.specs.truncate(old.cursor + 1);
                old.specs.push(*spec);
                if old.specs.len() > 101 {
                    old.specs.remove(0);
                }
                old.cursor = old.specs.len() - 1;
            }
            old.encode(spec)?
        } else {
            fallback.encode(spec)?
        };
        write_journal(&tx, id, next, &data)?;
        tx.execute("DELETE FROM edit_operations WHERE operation NOT IN (SELECT operation FROM edit_operations GROUP BY operation ORDER BY max(seq) DESC LIMIT 100)", [])?;
        tx.commit()?;
        Ok(next)
    }

    /// 마지막 미취소 작업을 읽어 UI에서 대상과 차이를 검토한다.
    pub fn latest_edit_operation(&self) -> Result<Vec<EditOperation>> {
        let mut statement = self.connection.prepare("SELECT seq,operation,photo_id,CASE WHEN length(before_payload)<=4096 THEN before_payload ELSE x'' END,CASE WHEN length(after_payload)<=4096 THEN after_payload ELSE x'' END,revision FROM edit_operations WHERE undone=0 AND operation=(SELECT operation FROM edit_operations WHERE undone=0 ORDER BY seq DESC LIMIT 1) ORDER BY seq LIMIT 101")?;
        let rows = statement.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, Vec<u8>>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })?;
        let mut output = Vec::new();
        for row in rows {
            let (seq, operation, id, before, after, revision) = row?;
            output.push(EditOperation {
                seq,
                operation,
                photo_id: PhotoId(id),
                before: codec::decode(&before)?,
                after: codec::decode(&after)?,
                revision,
            });
        }
        if output.len() > 100 {
            return Err(invalid());
        }
        Ok(output)
    }

    /// 사진별 revision을 재검사하고 성공분만 취소 완료로 기록하며 선별은 보존한다.
    pub fn undo_edit_operation(&mut self, item: &EditOperation) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let stored: Option<(Vec<u8>,Vec<u8>,i64)> = tx.query_row("SELECT CASE WHEN length(before_payload)<=4096 THEN before_payload ELSE x'' END,CASE WHEN length(after_payload)<=4096 THEN after_payload ELSE x'' END,revision FROM edit_operations WHERE seq=?1 AND operation=?2 AND photo_id=?3 AND undone=0",params![item.seq,item.operation,item.photo_id.0],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        let (before, after, revision) = stored.ok_or(CatalogError::Conflict)?;
        if revision != item.revision
            || codec::decode(&before)? != item.before
            || codec::decode(&after)? != item.after
        {
            return Err(CatalogError::Conflict);
        }
        let current: Vec<u8> = tx
            .query_row(
                "SELECT payload FROM edits WHERE photo_id=?1 AND revision=?2",
                params![item.photo_id.0, revision],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(CatalogError::Conflict)?;
        if current != after {
            return Err(CatalogError::Conflict);
        }
        let next = revision.checked_add(1).ok_or_else(invalid)?;
        write_edit(&tx, &item.photo_id, revision, next, &before)?;
        let journal = EditJournal {
            cursor: 1,
            specs: vec![item.after, item.before],
        };
        write_journal(&tx, &item.photo_id, next, &journal.encode(&item.before)?)?;
        tx.execute(
            "UPDATE edit_operations SET undone=1 WHERE seq=?1",
            [item.seq],
        )?;
        // 직전 동일 사진 작업만 연속 undo를 위해 직접 생성한 revision을 이어받는다.
        tx.execute("UPDATE edit_operations SET revision=?2 WHERE seq=(SELECT max(seq) FROM edit_operations WHERE photo_id=?1 AND seq<?3 AND undone=0) AND after_payload=?4",params![item.photo_id.0,next,item.seq,before])?;
        tx.commit()?;
        Ok(())
    }
}

/// 현재 편집과 pending을 원자 변경하고 충돌 시 모두 rollback한다.
fn write_edit(
    tx: &Transaction<'_>,
    id: &PhotoId,
    revision: i64,
    next: i64,
    data: &[u8],
) -> Result<()> {
    if tx.execute(
        "UPDATE edits SET payload=?3,revision=?4 WHERE photo_id=?1 AND revision=?2",
        params![id.0, revision, data, next],
    )? != 1
    {
        return Err(CatalogError::Conflict);
    }
    tx.execute(
        // 가상 사본은 마스터의 XMP를 덮어쓰지 않도록 XMP를 쓰지 않는다(Lightroom과 같다).
        "UPDATE xmp_sync SET state=CASE WHEN (SELECT master_id FROM photos WHERE id=?1) IS NULL
         THEN 'pending' ELSE 'synced' END,last_error=NULL WHERE photo_id=?1",
        [&id.0],
    )?;
    Ok(())
}

/// 최근 100사진만 보존하고 backup/bundle에서 같은 DB에 포함한다.
fn write_journal(tx: &Transaction<'_>, id: &PhotoId, revision: i64, data: &[u8]) -> Result<()> {
    tx.execute("INSERT OR REPLACE INTO edit_history(photo_id,revision,touched,payload) VALUES(?1,?2,(SELECT coalesce(max(touched),0)+1 FROM edit_history),?3)",params![id.0,revision,data])?;
    tx.execute("DELETE FROM edit_history WHERE photo_id NOT IN (SELECT photo_id FROM edit_history ORDER BY touched DESC LIMIT 100)",[])?;
    Ok(())
}
