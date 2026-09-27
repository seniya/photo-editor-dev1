//! 사진 정보: 제목·설명(캡션)·저작권·키워드(roadmap_131 C8, Lightroom Metadata·Keywording).
//!
//! `photo_info` 행이 있는 사진만 XMP `dc:title`·`dc:description`·`dc:rights`·`dc:subject`를 소유한다.
//! 행이 없는(이 기능 전에 가져온) 사진은 다른 도구가 쓴 `dc:` 값을 그대로 둔다.
//! 정보 변경은 편집 revision을 바꾸지 않고 XMP 대기만 만든다. XMP 공개 직전에 정보가 바뀌었으면 다시 대기한다.
use super::{Catalog, CatalogError, PhotoId, Result};
use rusqlite::{OptionalExtension, params};

/// 제목·설명·저작권 최대 문자 수.
pub const INFO_TEXT_LIMIT: usize = 2000;
/// 사진 한 장의 최대 키워드 수와 키워드 하나의 최대 문자 수.
pub const KEYWORD_LIMIT: usize = 200;
pub const KEYWORD_LENGTH: usize = 100;

/// 사진 정보.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub title: String,
    pub caption: String,
    pub copyright: String,
    /// 앞뒤 공백이 없고 비어 있지 않은 키워드. 순서를 지킨다.
    pub keywords: Vec<String>,
}

impl Info {
    /// 길이·개수·제어 문자를 검사한다(줄바꿈은 설명에만 허용).
    pub fn validate(&self) -> std::result::Result<(), String> {
        for (name, value, newline) in [
            ("제목", &self.title, false),
            ("설명", &self.caption, true),
            ("저작권", &self.copyright, false),
        ] {
            if value.chars().count() > INFO_TEXT_LIMIT {
                return Err(format!("{name}은 {INFO_TEXT_LIMIT}자까지입니다."));
            }
            if value
                .chars()
                .any(|c| c.is_control() && !(newline && matches!(c, '\n' | '\r' | '\t')))
            {
                return Err(format!("{name}에 제어 문자가 있습니다."));
            }
        }
        if self.keywords.len() > KEYWORD_LIMIT {
            return Err(format!("키워드는 {KEYWORD_LIMIT}개까지입니다."));
        }
        for keyword in &self.keywords {
            if keyword.is_empty()
                || keyword.trim() != keyword
                || keyword.chars().count() > KEYWORD_LENGTH
                || keyword.chars().any(char::is_control)
            {
                return Err(format!(
                    "키워드 `{keyword}`는 1~{KEYWORD_LENGTH}자 한 줄이어야 합니다."
                ));
            }
        }
        Ok(())
    }

    /// 쉼표·줄바꿈으로 나눈 입력을 키워드 목록으로 바꾼다. 빈 항목과 중복(대소문자 무시)은 뺀다.
    pub fn parse_keywords(text: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for keyword in text.split([',', '\n', ';']).map(str::trim) {
            if !keyword.is_empty()
                && !out
                    .iter()
                    .any(|k| k.to_lowercase() == keyword.to_lowercase())
            {
                out.push(keyword.to_owned());
            }
        }
        out
    }
}

/// 한 사진의 정보 행. 없으면 `None`이다.
pub(crate) fn load_info(connection: &rusqlite::Connection, id: &str) -> Result<Option<Info>> {
    Ok(connection
        .query_row(
            "SELECT title,caption,copyright,keywords FROM photo_info WHERE photo_id=?1",
            [id],
            |r| {
                let keywords: String = r.get(3)?;
                Ok(Info {
                    title: r.get(0)?,
                    caption: r.get(1)?,
                    copyright: r.get(2)?,
                    keywords: keywords
                        .split('\n')
                        .filter(|k| !k.is_empty())
                        .map(str::to_owned)
                        .collect(),
                })
            },
        )
        .optional()?)
}

/// 정보 행을 쓴다(없으면 만든다). XMP 상태는 바꾸지 않는다.
pub(crate) fn store_info(connection: &rusqlite::Connection, id: &str, info: &Info) -> Result<()> {
    info.validate().map_err(CatalogError::InvalidData)?;
    connection.execute(
        "INSERT INTO photo_info(photo_id,title,caption,copyright,keywords) VALUES(?1,?2,?3,?4,?5)
         ON CONFLICT(photo_id) DO UPDATE SET title=?2,caption=?3,copyright=?4,keywords=?5",
        params![
            id,
            info.title,
            info.caption,
            info.copyright,
            info.keywords.join("\n")
        ],
    )?;
    Ok(())
}

impl Catalog {
    /// 최초 가져오기에서 XMP의 정보를 한 번만 심는다. 이미 행이 있으면 DB 값을 지킨다. XMP 상태는 그대로다.
    pub fn import_info(&mut self, id: &PhotoId, info: &Info) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let exists: i64 = tx.query_row(
            "SELECT count(*) FROM photo_info WHERE photo_id=?1",
            [&id.0],
            |r| r.get(0),
        )?;
        if exists == 0 {
            store_info(&tx, &id.0, info)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 사진 정보를 바꾸고 XMP 대기로 둔다(가상 사본은 XMP를 쓰지 않는다). 새 사진 상태를 돌려준다.
    pub fn set_info(&mut self, id: &PhotoId, info: &Info) -> Result<super::Photo> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let copy: Option<Option<String>> = tx
            .query_row("SELECT master_id FROM photos WHERE id=?1", [&id.0], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(copy) = copy else {
            return Err(CatalogError::NotFound);
        };
        store_info(&tx, &id.0, info)?;
        if copy.is_none() {
            tx.execute(
                "UPDATE xmp_sync SET state='pending',last_error=NULL WHERE photo_id=?1",
                [&id.0],
            )?;
        }
        tx.commit()?;
        self.load(id)
    }
}
