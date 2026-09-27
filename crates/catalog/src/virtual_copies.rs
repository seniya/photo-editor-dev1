//! 가상 사본(roadmap_131 D4, Lightroom Virtual Copy).
//!
//! 가상 사본은 원본 파일을 공유하고 편집·선별만 따로 가진 사진 행이다. 위치(`locations`) 행은
//! 마스터만 가지며, 조회는 생성 열 `photos.location_id = coalesce(master_id, id)`로 마스터 위치를
//! 잇는다. 따라서 원본 재연결·이름 바꾸기·온라인 상태는 사본이 자동으로 따른다.
//! 사본은 XMP를 쓰지 않는다(마스터 사이드카를 덮어쓰지 않는다). 스냅샷·이력은 사본마다 따로다.
use super::{Catalog, CatalogError, Photo, PhotoId, Result, codec, mask_store};
use photo_core::edit::EditSpec;
use rusqlite::{OptionalExtension, TransactionBehavior, params};

/// 마스터 한 장이 가질 수 있는 가상 사본 수.
pub const VIRTUAL_COPY_LIMIT: usize = 99;

/// v11: 사본 열과 위치 생성 열·인덱스를 없을 때만 더한다. 다시 실행해도 안전하다.
pub(crate) fn migrate(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    for (column, definition) in [
        ("master_id", "TEXT REFERENCES photos(id)"),
        (
            "copy_name",
            "TEXT NOT NULL DEFAULT '' CHECK(length(copy_name) <= 128)",
        ),
        (
            "location_id",
            "TEXT GENERATED ALWAYS AS (coalesce(master_id, id)) VIRTUAL",
        ),
    ] {
        let present: bool = tx.query_row(
            "SELECT count(*) FROM pragma_table_xinfo('photos') WHERE name=?1",
            [column],
            |row| row.get::<_, i64>(0).map(|n| n > 0),
        )?;
        if !present {
            tx.execute_batch(&format!(
                "ALTER TABLE photos ADD COLUMN {column} {definition};"
            ))?;
        }
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS photos_location ON photos(location_id);
         CREATE INDEX IF NOT EXISTS photos_master ON photos(master_id);",
    )?;
    Ok(())
}

impl Catalog {
    /// 가상 사본을 만든다. 사본의 사본은 같은 마스터의 사본이 된다(Lightroom과 같다).
    ///
    /// 편집은 `spec`(보통 화면의 현재 값), 선별은 기본값으로 시작한다. 새 사진을 돌려준다.
    pub fn create_virtual_copy(&mut self, from: &PhotoId, spec: &EditSpec) -> Result<Photo> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let master: String = tx
            .query_row(
                "SELECT location_id FROM photos WHERE id=?1",
                [&from.0],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(CatalogError::NotFound)?;
        let copies: i64 = tx.query_row(
            "SELECT count(*) FROM photos WHERE master_id=?1",
            [&master],
            |r| r.get(0),
        )?;
        if copies as usize >= VIRTUAL_COPY_LIMIT {
            return Err(CatalogError::InvalidData(format!(
                "가상 사본은 사진마다 {VIRTUAL_COPY_LIMIT}개까지 만듭니다."
            )));
        }
        // 지운 사본 번호를 다시 쓰지 않도록 기존 이름의 최대 번호 다음을 쓴다.
        let used: Vec<String> = tx
            .prepare("SELECT copy_name FROM photos WHERE master_id=?1")?
            .query_map([&master], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let next = used
            .iter()
            .filter_map(|n| n.strip_prefix("사본 ")?.parse::<u32>().ok())
            .max()
            .unwrap_or(0)
            + 1;
        mask_store::ensure_mask_rasters(&tx, spec)?;
        // 생성 열·ID·사본 열을 뺀 나머지 열(메타데이터·가져오기 단위 등)을 마스터에서 복사한다.
        let columns: Vec<String> = tx
            .prepare("SELECT name FROM pragma_table_xinfo('photos') WHERE hidden=0")?
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?
            .into_iter()
            .filter(|c| !matches!(c.as_str(), "id" | "master_id" | "copy_name"))
            .collect();
        let list = columns.join(",");
        let id: String = tx.query_row(
            &format!(
                "INSERT INTO photos(master_id,copy_name,{list}) SELECT id,?2,{list} FROM photos WHERE id=?1 RETURNING id"
            ),
            params![master, format!("사본 {next}")],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO edits(photo_id,revision,payload) VALUES(?1,1,?2)",
            params![id, codec::encode(spec)],
        )?;
        tx.execute("INSERT INTO selections(photo_id) VALUES(?1)", [&id])?;
        tx.execute(
            "INSERT INTO xmp_sync(photo_id,state,synced_revision) VALUES(?1,'synced',1)",
            [&id],
        )?;
        // 정보(제목·키워드 등)는 만들 때의 마스터 값을 복사해 따로 둔다.
        tx.execute(
            "INSERT INTO photo_info(photo_id,title,caption,copyright,keywords)
             SELECT ?2,title,caption,copyright,keywords FROM photo_info WHERE photo_id=?1",
            params![master, id],
        )?;
        // 마스터가 든 컬렉션에 사본도 넣는다(컬렉션에서 만든 사본이 그 자리에서 보이도록).
        tx.execute(
            "INSERT INTO collection_photos(collection_id,photo_id,added_ms)
             SELECT collection_id,?2,CAST(unixepoch('subsec') * 1000 AS INTEGER)
             FROM collection_photos WHERE photo_id=?1",
            params![master, id],
        )?;
        tx.commit()?;
        self.load(&PhotoId(id))
    }

    /// 위치를 가진 사진(가상 사본이면 마스터)의 ID.
    pub fn location_owner(&self, id: &PhotoId) -> Result<PhotoId> {
        self.connection
            .query_row("SELECT location_id FROM photos WHERE id=?1", [&id.0], |r| {
                r.get(0)
            })
            .optional()?
            .map(PhotoId)
            .ok_or(CatalogError::NotFound)
    }
}
