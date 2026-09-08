//! 재생성 가능한 RGBA8 썸네일·프리뷰 전용 SQLite LRU. 정본 DB·XMP·복구 백업을 열지 않는다.
use crate::{CatalogError, Photo, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

/// 캐시 파일의 주 데이터 페이지 상한. SQLite 연결/임시 메모리는 별도다.
pub const DISK_BUDGET: u64 = 1024 * 1024 * 1024;
const APP_ID: i64 = 1346913330;
/// 큰 프리뷰는 썸네일과 별도 파일/예산으로 보관한다.
pub const PREVIEW_DISK_BUDGET: u64 = 2 * DISK_BUDGET;
pub const PREVIEW_EDGE: u32 = 1600;

/// 캐시 파일을 변경하지 않고 확인한 재생성 가능 경계 상태다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Integrity {
    pub present: bool,
    pub healthy: bool,
    pub entries: u64,
    pub bytes: u64,
    pub detail: String,
}

/// 캐시 파일을 읽기 전용 연결로 열어 형식·페이지·행 범위를 검사한다.
pub fn inspect(path: &Path, preview: bool) -> Integrity {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Integrity {
                present: false,
                healthy: true,
                entries: 0,
                bytes: 0,
                detail: "없음 · 필요할 때 재생성".into(),
            };
        }
        Err(error) => {
            return cache_failure(false, 0, format!("메타데이터 읽기 실패: {error}"));
        }
    };
    if !metadata.is_file() {
        return cache_failure(true, metadata.len(), "일반 파일이 아님".into());
    }
    let result = (|| -> Result<(u64, String)> {
        let connection = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_millis(50))?;
        let expected = if preview { APP_ID + 1 } else { APP_ID };
        let app: i64 = connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let quick: String = connection.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        if app != expected || version != 1 || quick != "ok" {
            return Err(CatalogError::InvalidData(format!(
                "형식/페이지 검사 실패 (app={app}, version={version}, check={quick})"
            )));
        }
        let invalid: i64 = connection.query_row(
            "SELECT count(*) FROM thumbs WHERE weight<=0 OR length(payload)>?1",
            [if preview {
                PREVIEW_EDGE as i64 * PREVIEW_EDGE as i64 * 4 + 17
            } else {
                256_i64 * 256 * 4 + 17
            }],
            |row| row.get(0),
        )?;
        if invalid != 0 {
            return Err(CatalogError::InvalidData(format!(
                "범위를 벗어난 캐시 행 {invalid}개"
            )));
        }
        let mut statement = connection.prepare("SELECT payload FROM thumbs")?;
        let mut rows = statement.query([])?;
        let edge = if preview { PREVIEW_EDGE } else { 256 };
        let mut total = 0_u64;
        while let Some(row) = rows.next()? {
            let payload: Vec<u8> = row.get(0)?;
            if decode(&payload, edge).is_none() {
                return Err(CatalogError::InvalidData(
                    "체크섬 또는 이미지 범위가 손상된 캐시 행".into(),
                ));
            }
            total = total
                .checked_add(1)
                .ok_or_else(|| CatalogError::InvalidData("캐시 행 집계 상한".into()))?;
        }
        Ok((total, "페이지·형식·행 범위 정상".into()))
    })();
    match result {
        Ok((entries, detail)) => Integrity {
            present: true,
            healthy: true,
            entries,
            bytes: metadata.len(),
            detail,
        },
        Err(error) => cache_failure(true, metadata.len(), error.to_string()),
    }
}

/// 캐시 오류를 정본 손상과 구분되는 제한 결과로 만든다.
fn cache_failure(present: bool, bytes: u64, detail: String) -> Integrity {
    Integrity {
        present,
        healthy: false,
        entries: 0,
        bytes,
        detail,
    }
}

/// 처리 버전·사진·편집 버전·빠른 원본 지문이 포함된 캐시 키.
/// v3는 사용자 WB/구도 명세를 포함한다. 이전 변색 픽셀은 정본을 건드리지 않고 재생성한다.
#[derive(Clone, Debug)]
pub struct Key(String);
impl Key {
    /// 출력 크기가 다른 프리뷰는 기존 256px 키와 분리한다.
    pub fn for_preview(photo: &Photo) -> Result<Self> {
        Ok(Self(Self::for_photo(photo)?.0.replacen(
            "thumb-rgba-v3",
            "preview-1600-rgba-v3",
            1,
        )))
    }

    /// RAW를 열기 전에 현재 파일 크기/mtime으로 구성한다. 전체 내용 해시를 대신하지 않는다.
    pub fn for_photo(photo: &Photo) -> Result<Self> {
        let stat = std::fs::metadata(&photo.path)?;
        let stamp = match stat.modified()?.duration_since(UNIX_EPOCH) {
            Ok(duration) => duration.as_nanos().to_string(),
            Err(error) => format!("-{}", error.duration().as_nanos()),
        };
        Ok(Self(format!(
            "thumb-rgba-v3/{}/{}/{}/{stamp}/{:x}",
            photo.id.as_str(),
            photo.revision,
            stat.len(),
            <sha2::Sha256 as sha2::Digest>::digest(crate::codec::encode(&photo.spec))
        )))
    }
}

/// 방향 적용이 끝난 작은 RGBA8 버퍼와 표시 출처.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub camera: bool,
}

/// 한 작업 스레드가 소유하는 폐기 가능한 캐시. 실패 시 원본에서 재생성한다.
pub struct Cache {
    connection: Connection,
    payload_budget: i64,
    edge: u32,
}
impl Cache {
    /// 전용 application_id를 확인한다. 알 수 없는 파일을 초기화하거나 삭제하지 않는다.
    pub fn open(path: &Path, budget: u64) -> Result<Self> {
        Self::open_sized(path, budget, 256)
    }

    /// 1600px 캐시의 페이지 상한은 2GiB이며 별도 application_id로 잘못된 파일 사용을 거부한다.
    pub fn open_preview(path: &Path) -> Result<Self> {
        Self::open_sized(path, PREVIEW_DISK_BUDGET, PREVIEW_EDGE)
    }

    /// 크기별 파일 식별과 페이지/픽셀 예산을 함께 설정한다.
    fn open_sized(path: &Path, budget: u64, edge: u32) -> Result<Self> {
        let (app_id, max_budget) = if edge == 256 {
            (APP_ID, DISK_BUDGET)
        } else {
            (APP_ID + 1, PREVIEW_DISK_BUDGET)
        };
        if !(64 * 1024..=max_budget).contains(&budget) {
            return Err(CatalogError::InvalidData("캐시 예산 범위 오류".into()));
        }
        let connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_millis(20))?;
        let app: i64 = connection.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let tables: i64 =
            connection.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
        if app == 0 && version == 0 && tables == 0 {
            connection.execute_batch("PRAGMA page_size=4096; PRAGMA auto_vacuum=INCREMENTAL;
                CREATE TABLE thumbs (key TEXT PRIMARY KEY, payload BLOB NOT NULL, weight INTEGER NOT NULL, used INTEGER NOT NULL) STRICT;
                CREATE INDEX thumbs_used ON thumbs(used);
                PRAGMA user_version=1;")?;
            connection.pragma_update(None, "application_id", app_id)?;
        } else if app != app_id || version != 1 {
            return Err(CatalogError::UnsupportedDatabase);
        }
        let page_size: i64 = connection.pragma_query_value(None, "page_size", |r| r.get(0))?;
        let actual: i64 = connection.query_row(
            &format!("PRAGMA max_page_count={}", budget as i64 / page_size),
            [],
            |r| r.get(0),
        )?;
        if actual * page_size > budget as i64 {
            return Err(CatalogError::InvalidData(
                "기존 캐시 파일이 새 예산보다 큽니다.".into(),
            ));
        }
        // 캐시는 재생성 가능하다. 디스크 journal 대신 메모리 rollback을 사용해 디스크 상한을 지킨다.
        connection.execute_batch(
            "PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF; PRAGMA cache_size=-4096;",
        )?;
        Ok(Self {
            connection,
            // 큰 BLOB 행의 used 갱신도 새 overflow 페이지를 요구할 수 있어 한 장의 여유를 둔다.
            payload_budget: (budget * 7 / 8) as i64
                - 16 * 1024
                - if edge > 256 {
                    edge as i64 * edge as i64 * 4 + 17
                } else {
                    0
                },
            edge,
        })
    }

    /// 크기와 체크섬을 검증한 항목만 반환한다. 손상된 항목은 제거하고 miss로 돌린다.
    pub fn get(&mut self, key: &Key) -> Result<Option<Image>> {
        let bytes: Option<Vec<u8>> = self
            .connection
            .query_row(
                "SELECT payload FROM thumbs WHERE key=?1 AND length(payload)<=?2",
                params![key.0, (self.edge as i64 * self.edge as i64 * 4 + 17)],
                |r| r.get(0),
            )
            .optional()?;
        let Some(bytes) = bytes else {
            return Ok(None);
        };
        let Some(image) = decode(&bytes, self.edge) else {
            self.connection
                .execute("DELETE FROM thumbs WHERE key=?1", [&key.0])?;
            return Ok(None);
        };
        self.connection.execute(
            "UPDATE thumbs SET used=(SELECT coalesce(max(used),0)+1 FROM thumbs) WHERE key=?1",
            [&key.0],
        )?;
        Ok(Some(image))
    }

    /// 항목의 최신 접근 순서를 기록하고 예산만큼 오래된 항목을 먼저 제거한다.
    pub fn put(&mut self, key: &Key, image: &Image) -> Result<()> {
        let bytes = encode(image, self.edge)?;
        let weight = bytes.len() as i64 + key.0.len() as i64 + 256;
        if weight > self.payload_budget {
            return Ok(());
        }
        let tx = self.connection.transaction()?;
        tx.execute("DELETE FROM thumbs WHERE key=?1", [&key.0])?;
        let mut used: i64 =
            tx.query_row("SELECT coalesce(sum(weight),0) FROM thumbs", [], |r| {
                r.get(0)
            })?;
        while used + weight > self.payload_budget {
            let oldest: (String, i64) = tx.query_row(
                "SELECT key,weight FROM thumbs ORDER BY used LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            tx.execute("DELETE FROM thumbs WHERE key=?1", [oldest.0])?;
            used = used.saturating_sub(oldest.1);
        }
        tx.execute(
            "INSERT INTO thumbs VALUES(?1,?2,?3,(SELECT coalesce(max(used),0)+1 FROM thumbs))",
            params![key.0, bytes, weight],
        )?;
        tx.commit()?;
        self.connection
            .execute_batch("PRAGMA incremental_vacuum(32);")?;
        Ok(())
    }
}

/// 비암호학적 체크섬이다. 표준 해셔 구현 변경은 재생성 가능한 캐시 miss로 처리한다.
fn checksum(bytes: &[u8]) -> [u8; 8] {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish().to_le_bytes()
}

/// 캐시별 최대 치수와 RGBA 길이를 먼저 검사해 큰 버퍼를 복사하지 않는다.
fn encode(image: &Image, edge: u32) -> Result<Vec<u8>> {
    if !(1..=edge).contains(&image.width)
        || !(1..=edge).contains(&image.height)
        || image.rgba.len() != image.width as usize * image.height as usize * 4
    {
        return Err(CatalogError::InvalidData("썸네일 크기/버퍼 오류".into()));
    }
    let mut bytes = Vec::with_capacity(image.rgba.len() + 17);
    bytes.extend(image.width.to_le_bytes());
    bytes.extend(image.height.to_le_bytes());
    bytes.push(u8::from(image.camera));
    bytes.extend(&image.rgba);
    bytes.extend(checksum(&bytes));
    Ok(bytes)
}

/// 파손·잘못된 치수/출처/체크섬은 이미지 대신 None이다.
fn decode(bytes: &[u8], edge: u32) -> Option<Image> {
    if bytes.len() < 21 || bytes.len() > edge as usize * edge as usize * 4 + 17 {
        return None;
    }
    let end = bytes.len() - 8;
    if checksum(&bytes[..end]) != bytes[end..] {
        return None;
    }
    let width = u32::from_le_bytes(bytes[..4].try_into().ok()?);
    let height = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    if !(1..=edge).contains(&width)
        || !(1..=edge).contains(&height)
        || bytes[8] > 1
        || end != 9 + width as usize * height as usize * 4
    {
        return None;
    }
    Some(Image {
        width,
        height,
        rgba: bytes[9..end].to_vec(),
        camera: bytes[8] == 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 읽기 전용 점검은 정상·누락·손상 캐시를 구분하고 기존 바이트를 바꾸지 않는다.
    #[test]
    fn read_only_integrity_distinguishes_missing_and_damage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.sqlite");
        let missing = inspect(&path, false);
        assert!(!missing.present && missing.healthy);
        let cache = Cache::open(&path, 128 * 1024).unwrap();
        drop(cache);
        let before = std::fs::read(&path).unwrap();
        let healthy = inspect(&path, false);
        assert!(healthy.present && healthy.healthy);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let connection = Connection::open(&path).unwrap();
        connection
            .execute(
                "INSERT INTO thumbs VALUES('damaged',?1,1,1)",
                [b"bad".as_slice()],
            )
            .unwrap();
        drop(connection);
        assert!(!inspect(&path, false).healthy);
        let damaged = dir.path().join("damaged.sqlite");
        std::fs::write(&damaged, b"not a sqlite cache").unwrap();
        let report = inspect(&damaged, false);
        assert!(report.present && !report.healthy);
        assert_eq!(std::fs::read(&damaged).unwrap(), b"not a sqlite cache");
    }
    /// 작은 캐시에서 최근 읽은 항목을 보존하고 실제 파일도 예산을 넘지 않는다.
    #[test]
    fn restart_lru_and_disk_budget() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.sqlite");
        let budget = 128 * 1024;
        let image = Image {
            width: 64,
            height: 64,
            rgba: vec![7; 64 * 64 * 4],
            camera: false,
        };
        let mut cache = Cache::open(&path, budget).unwrap();
        for i in 0..5 {
            cache.put(&Key(i.to_string()), &image).unwrap();
        }
        assert_eq!(cache.get(&Key("0".into())).unwrap(), Some(image.clone()));
        for i in 5..7 {
            cache.put(&Key(i.to_string()), &image).unwrap();
        }
        assert!(cache.get(&Key("1".into())).unwrap().is_none());
        assert!(cache.get(&Key("0".into())).unwrap().is_some());
        drop(cache);
        assert!(std::fs::metadata(&path).unwrap().len() <= budget);
        let mut cache = Cache::open(&path, budget).unwrap();
        assert_eq!(cache.get(&Key("6".into())).unwrap(), Some(image.clone()));
        for i in 7..200 {
            cache.put(&Key(i.to_string()), &image).unwrap();
        }
        assert_eq!(cache.get(&Key("199".into())).unwrap(), Some(image));
        drop(cache);
        assert!(std::fs::metadata(&path).unwrap().len() <= budget);
    }
    /// 큰 프리뷰 파일도 재열기·LRU·페이지 예산을 지키며 썸네일로 잘못 열 수 없다.
    #[test]
    fn preview_size_restart_lru_and_file_identity() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preview.sqlite");
        let budget = 36 * 1024 * 1024;
        let mut cache = Cache::open_sized(&path, budget, PREVIEW_EDGE).unwrap();
        let image = Image {
            width: 1600,
            height: 1600,
            rgba: vec![42; 1600 * 1600 * 4],
            camera: true,
        };
        cache.put(&Key("a".into()), &image).unwrap();
        cache.put(&Key("b".into()), &image).unwrap();
        assert_eq!(cache.get(&Key("a".into())).unwrap(), Some(image.clone()));
        cache.put(&Key("c".into()), &image).unwrap();
        assert!(cache.get(&Key("b".into())).unwrap().is_none());
        drop(cache);
        assert!(std::fs::metadata(&path).unwrap().len() <= budget);
        assert!(Cache::open(&path, DISK_BUDGET).is_err());
        let mut cache = Cache::open_sized(&path, budget, PREVIEW_EDGE).unwrap();
        assert_eq!(cache.get(&Key("a".into())).unwrap(), Some(image.clone()));
        assert!(encode(&image, 256).is_err());
        assert!(decode(&encode(&image, PREVIEW_EDGE).unwrap(), 256).is_none());
        assert!(
            encode(
                &Image {
                    width: 1601,
                    ..image
                },
                PREVIEW_EDGE
            )
            .is_err()
        );
    }

    /// v1의 변색 썸네일/큰 프리뷰를 재사용하지 않고 새 픽셀만 읽으며 편집 정본을 보존한다.
    #[test]
    fn old_render_cache_is_missed_without_changing_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("sample.ARW");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = crate::Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let mut photo = catalog
            .register(&raw, &crate::PhotoMetadata::default())
            .unwrap();
        photo.spec.set_exposure_ev(0.5);
        photo.revision = catalog
            .save(&photo.id, photo.revision, &photo.spec, &photo.selection)
            .unwrap();
        let image = Image {
            width: 1,
            height: 1,
            rgba: vec![180, 40, 200, 255],
            camera: false,
        };
        let updated = Image {
            rgba: vec![120, 110, 100, 255],
            ..image.clone()
        };
        let thumb = Key::for_photo(&photo).unwrap();
        let preview = Key::for_preview(&photo).unwrap();
        let legacy_thumb = Key(thumb.0.replacen("thumb-rgba-v3", "thumb-rgba-v1", 1));
        let legacy_preview =
            Key(preview
                .0
                .replacen("preview-1600-rgba-v3", "preview-1600-rgba-v1", 1));
        let path = dir.path().join("cache.sqlite");
        let mut cache = Cache::open(&path, 128 * 1024).unwrap();
        for legacy in [&legacy_thumb, &legacy_preview] {
            cache.put(legacy, &image).unwrap();
        }
        drop(cache);
        let mut cache = Cache::open(&path, 128 * 1024).unwrap();
        for key in [&thumb, &preview] {
            assert!(
                cache.get(key).unwrap().is_none(),
                "이전 현상 픽셀은 cache miss여야 한다"
            );
            cache.put(key, &updated).unwrap();
            assert_eq!(cache.get(key).unwrap(), Some(updated.clone()));
        }
        let restored = catalog.load(&photo.id).unwrap();
        assert_eq!(restored.spec, photo.spec);
        assert_eq!(restored.revision, photo.revision);
        assert_eq!(restored.selection, photo.selection);
        assert_eq!(std::fs::read(&raw).unwrap(), b"raw");
    }

    /// 픽셀 손상·과대 입력과 정본 DB의 오인 사용을 거부한다.
    #[test]
    fn corrupt_cache_is_a_miss_and_catalog_is_never_modified() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.sqlite");
        let mut cache = Cache::open(&path, 128 * 1024).unwrap();
        let key = Key("sample".into());
        let image = Image {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
            camera: true,
        };
        cache.put(&key, &image).unwrap();
        let mut bad = encode(&image, 256).unwrap();
        bad[9] ^= 1;
        cache
            .connection
            .execute("UPDATE thumbs SET payload=?1", [bad])
            .unwrap();
        assert!(cache.get(&key).unwrap().is_none());
        assert!(
            cache
                .put(
                    &key,
                    &Image {
                        width: 257,
                        ..image
                    }
                )
                .is_err()
        );
        let catalog_path = dir.path().join("catalog.sqlite");
        let catalog = crate::Catalog::open(&catalog_path).unwrap();
        assert!(matches!(
            Cache::open(&catalog_path, DISK_BUDGET),
            Err(CatalogError::UnsupportedDatabase)
        ));
        assert_eq!(catalog.count().unwrap(), 0);
    }
    /// 다른 편집 버전과 변경된 원본을 이전 이미지 캐시에 연결하지 않는다.
    #[test]
    fn key_tracks_revision_and_source() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("test.ARW");
        std::fs::write(&raw, b"raw").unwrap();
        let mut catalog = crate::Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let mut photo = catalog
            .register(&raw, &crate::PhotoMetadata::default())
            .unwrap();
        let first = Key::for_photo(&photo).unwrap().0;
        assert_ne!(first, Key::for_preview(&photo).unwrap().0);
        photo.revision += 1;
        assert_ne!(first, Key::for_photo(&photo).unwrap().0);
        photo.revision -= 1;
        std::fs::write(&raw, b"changed raw").unwrap();
        assert_ne!(first, Key::for_photo(&photo).unwrap().0);
    }
}
