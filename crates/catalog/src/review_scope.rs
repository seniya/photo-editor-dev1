//! 안정 ID 커서로 작은 검토 묶음을 읽는다. 묶음 사이에는 최신 DB를 관찰한다.
use super::*;

/// 성공한 묶음의 범위 정보. 전체 건수는 해당 요청 시점의 값이다.
#[derive(Clone, Debug)]
pub struct XmpReviewPage {
    pub after: Option<PhotoId>,
    pub next: Option<PhotoId>,
    pub total: usize,
    pub remaining: usize,
    pub limit: usize,
}

impl Catalog {
    /// 선택 ID는 PK로 직접 조회하고 전체 조회도 행 상한까지만 물질화한다.
    pub(crate) fn review_photos(
        &self,
        ids: Option<&[PhotoId]>,
        conflicts: bool,
    ) -> Result<Vec<Photo>> {
        if let Some(ids) = ids {
            review_budget::check_rows(ids.len()).map_err(CatalogError::InvalidData)?;
            let mut ordered: Vec<_> = ids.iter().collect();
            ordered.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            if ordered.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err(CatalogError::InvalidData("중복 사진 ID가 있습니다.".into()));
            }
            let mut statement = self
                .connection
                .prepare_cached(&format!("{PHOTO_QUERY} WHERE p.id=?1"))?;
            return ordered
                .into_iter()
                .map(|id| {
                    statement
                        .query_row([id.as_str()], read_photo)
                        .optional()?
                        .ok_or(CatalogError::NotFound)
                })
                .collect();
        }
        let filter = if conflicts {
            " WHERE x.state='conflict'"
        } else {
            ""
        };
        let mut statement = self
            .connection
            .prepare(&format!("{PHOTO_QUERY}{filter} ORDER BY p.id LIMIT ?1"))?;
        let photos = statement
            .query_map([(review_budget::MAX_REVIEW_ROWS + 1) as i64], read_photo)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        review_budget::check_rows(photos.len()).map_err(CatalogError::InvalidData)?;
        Ok(photos)
    }

    /// OFFSET 없이 커서 뒤 ID만 읽으며 현재 전체·남은 수를 같은 스냅숏에서 센다.
    fn review_page_ids(
        &self,
        after: Option<&PhotoId>,
        limit: usize,
        conflicts: bool,
    ) -> Result<(Vec<PhotoId>, XmpReviewPage)> {
        if !(1..=100).contains(&limit) {
            return Err(CatalogError::InvalidData(
                "검토 묶음은 1~100장이어야 합니다.".into(),
            ));
        }
        let filter = if conflicts {
            " AND state='conflict'"
        } else {
            ""
        };
        let cursor = after.map_or("", PhotoId::as_str);
        let total: i64 = self.connection.query_row(
            &format!("SELECT count(*) FROM xmp_sync WHERE 1=1{filter}"),
            [],
            |r| r.get(0),
        )?;
        let remaining: i64 = self.connection.query_row(
            &format!("SELECT count(*) FROM xmp_sync WHERE photo_id>?1{filter}"),
            [cursor],
            |r| r.get(0),
        )?;
        let mut statement = self.connection.prepare(&format!(
            "SELECT photo_id FROM xmp_sync WHERE photo_id>?1{filter} ORDER BY photo_id LIMIT ?2"
        ))?;
        let strings = statement
            .query_map(params![cursor, limit as i64], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let ids = strings
            .into_iter()
            .map(|s| {
                PhotoId::parse(&s)
                    .ok_or_else(|| CatalogError::InvalidData("사진 ID 형식 오류".into()))
            })
            .collect::<Result<Vec<_>>>()?;
        let remaining = (remaining as usize).saturating_sub(ids.len());
        let next = if remaining > 0 {
            ids.last().cloned()
        } else {
            None
        };
        Ok((
            ids,
            XmpReviewPage {
                after: after.cloned(),
                next,
                total: total as usize,
                remaining,
                limit,
            },
        ))
    }

    /// 정합 묶음의 범위와 정본을 한 읽기 트랜잭션으로 가져온다.
    pub fn xmp_review_batch(
        &self,
        after: Option<&PhotoId>,
        limit: usize,
    ) -> Result<(Vec<XmpReviewSource>, XmpReviewPage)> {
        let tx = self.connection.unchecked_transaction()?;
        let (ids, page) = self.review_page_ids(after, limit, true)?;
        let sources = self.xmp_review_sources(Some(&ids))?;
        tx.commit()?;
        Ok((sources, page))
    }

    /// 재구축 묶음마다 baseline 예산을 새로 검사하며 초과 시 묶음 전체를 거절한다.
    pub fn xmp_rebuild_batch(
        &self,
        after: Option<&PhotoId>,
        limit: usize,
    ) -> Result<(Vec<XmpRebuildSource>, XmpReviewPage)> {
        let tx = self.connection.unchecked_transaction()?;
        let (ids, page) = self.review_page_ids(after, limit, false)?;
        let sources = self.xmp_rebuild_sources(Some(&ids))?;
        tx.commit()?;
        Ok((sources, page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 파일 접근 없이 많은 정상 DB 행을 만들어 질의와 커서 계약을 검사한다.
    fn fixture(count: usize) -> (tempfile::TempDir, Catalog) {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(&dir.path().join("catalog.sqlite")).unwrap();
        let path = dir.path().join("seed.dng");
        std::fs::write(&path, b"raw").unwrap();
        let seed = catalog.register(&path, &PhotoMetadata::default()).unwrap();
        let tx = catalog.connection.transaction().unwrap();
        for index in 1..=count {
            let id = format!("{index:032x}");
            tx.execute("INSERT INTO photos(id) VALUES(?1)", [&id])
                .unwrap();
            tx.execute(
                "INSERT INTO locations(photo_id,path,byte_size,modified_stamp) VALUES(?1,?1,3,'0')",
                [&id],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO edits SELECT ?1,revision,payload FROM edits WHERE photo_id=?2",
                params![id, seed.id.as_str()],
            )
            .unwrap();
            tx.execute("INSERT INTO selections(photo_id) VALUES(?1)", [&id])
                .unwrap();
            tx.execute(
                "INSERT INTO xmp_sync(photo_id,state) VALUES(?1,'conflict')",
                [&id],
            )
            .unwrap();
        }
        for table in ["xmp_sync", "selections", "edits", "locations"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE photo_id=?1"),
                [seed.id.as_str()],
            )
            .unwrap();
        }
        tx.execute("DELETE FROM photos WHERE id=?1", [seed.id.as_str()])
            .unwrap();
        tx.commit().unwrap();
        (dir, catalog)
    }

    /// ID 직접 조회가 미선택 손상 payload를 읽지 않고 중복·누락 입력을 거절한다.
    #[test]
    fn selected_lookup_does_not_decode_unselected_rows() {
        let (_dir, catalog) = fixture(3);
        let id = PhotoId::parse(&format!("{:032x}", 2)).unwrap();
        catalog
            .connection
            .execute(
                "UPDATE edits SET payload=x'00' WHERE photo_id<>?1",
                [id.as_str()],
            )
            .unwrap();
        assert_eq!(
            catalog
                .xmp_review_sources(Some(std::slice::from_ref(&id)))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            catalog
                .xmp_rebuild_sources(Some(std::slice::from_ref(&id)))
                .unwrap()
                .len(),
            1
        );
        assert!(
            catalog
                .xmp_review_sources(Some(&[id.clone(), id.clone()]))
                .is_err()
        );
        assert!(
            catalog
                .xmp_rebuild_sources(Some(&[PhotoId::parse(&"f".repeat(32)).unwrap()]))
                .is_err()
        );
        assert!(catalog.xmp_review_sources(Some(&[])).unwrap().is_empty());
    }

    /// 충돌 해소·중간 추가·삭제가 OFFSET 이동에 따른 중복/누락을 만들지 않는다.
    #[test]
    fn cursor_traversal_observes_changes_without_offset_skips() {
        let (_dir, catalog) = fixture(205);
        let (first, page) = catalog.xmp_review_batch(None, 100).unwrap();
        assert_eq!((first.len(), page.total, page.remaining), (100, 205, 105));
        let cursor = page.next.unwrap();
        catalog
            .connection
            .execute(
                "UPDATE xmp_sync SET state='synced' WHERE photo_id<=?1",
                [cursor.as_str()],
            )
            .unwrap();
        // 커서 앞에 새 충돌이 생겨도 후속 묶음에 섞지 않으며 새 범위에서 다시 보인다.
        catalog
            .connection
            .execute(
                "UPDATE xmp_sync SET state='conflict' WHERE photo_id=?1",
                [first[0].photo.id.as_str()],
            )
            .unwrap();
        let deleted = format!("{:032x}", 101);
        for table in ["xmp_sync", "selections", "edits", "locations"] {
            catalog
                .connection
                .execute(
                    &format!("DELETE FROM {table} WHERE photo_id=?1"),
                    [&deleted],
                )
                .unwrap();
        }
        catalog
            .connection
            .execute("DELETE FROM photos WHERE id=?1", [&deleted])
            .unwrap();
        let (second, page) = catalog.xmp_review_batch(Some(&cursor), 100).unwrap();
        assert_eq!((second.len(), page.total, page.remaining), (100, 105, 4));
        assert_eq!(second[0].photo.id.as_str(), format!("{:032x}", 102));
        let (last, last_page) = catalog.xmp_review_batch(page.next.as_ref(), 100).unwrap();
        assert_eq!(last.len(), 4);
        assert!(last_page.next.is_none());
        assert_eq!(
            catalog.xmp_review_batch(None, 1).unwrap().0[0].photo.id,
            first[0].photo.id
        );
        let (all, _) = catalog.xmp_rebuild_batch(None, 100).unwrap();
        assert_eq!(all.len(), 100);
        assert!(catalog.xmp_review_batch(None, 0).is_err());
        assert!(catalog.xmp_rebuild_batch(None, 101).is_err());
    }

    /// 고정 범위는 마지막 빈 묶음까지 중복·누락 없이 순회하고 후속 저장값을 읽는다.
    #[test]
    fn complete_traversal_and_later_revision() {
        let (_dir, mut catalog) = fixture(205);
        let mut cursor = None;
        let mut found = Vec::new();
        loop {
            let (rows, page) = catalog.xmp_rebuild_batch(cursor.as_ref(), 37).unwrap();
            found.extend(rows.into_iter().map(|s| s.photo.id));
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(found.len(), 205);
        assert!(
            found
                .windows(2)
                .all(|pair| pair[0].as_str() < pair[1].as_str())
        );
        let id = &found[100];
        let before = catalog.load(id).unwrap();
        let mut edit = before.spec.clone();
        edit.set_exposure_ev(1.5);
        catalog
            .save(id, before.revision, &edit, &before.selection)
            .unwrap();
        let (rows, _) = catalog.xmp_rebuild_batch(Some(&found[99]), 1).unwrap();
        assert_eq!(rows[0].photo.id, *id);
        assert_eq!(rows[0].photo.revision, before.revision + 1);
        assert!(
            catalog
                .xmp_rebuild_batch(found.last(), 100)
                .unwrap()
                .0
                .is_empty()
        );
    }

    /// baseline 누적 초과는 커서를 전진하지 않고 작은 묶음으로 같은 범위를 복귀한다.
    #[test]
    fn batch_budget_failure_can_retry_same_cursor_with_smaller_limit() {
        let (_dir, catalog) = fixture(2);
        catalog
            .connection
            .execute(
                "UPDATE xmp_sync SET baseline=zeroblob(?1)",
                [(review_budget::MAX_REVIEW_BYTES / 2 + 1) as i64],
            )
            .unwrap();
        assert!(catalog.xmp_rebuild_batch(None, 2).is_err());
        let (first, page) = catalog.xmp_rebuild_batch(None, 1).unwrap();
        assert_eq!(first.len(), 1);
        let (second, page) = catalog.xmp_rebuild_batch(page.next.as_ref(), 1).unwrap();
        assert_ne!(first[0].photo.id, second[0].photo.id);
        assert!(page.next.is_none());
        assert_eq!(second[0].photo.revision, 0);
    }

    /// 과거 전체 순회와 선택 PK 조회를 같은 5만 행·100 ID·따뜻한 캐시에서 비교한다.
    #[test]
    #[ignore = "수동 질의 비용 측정"]
    fn selected_query_benchmark() {
        let (_dir, catalog) = fixture(50_000);
        let ids: Vec<_> = (1..=100)
            .map(|i| PhotoId::parse(&format!("{i:032x}")).unwrap())
            .collect();
        let mut legacy = Vec::new();
        let mut direct = Vec::new();
        let mut batch = Vec::new();
        for _ in 0..11 {
            let start = std::time::Instant::now();
            let mut statement = catalog
                .connection
                .prepare(&format!("{PHOTO_QUERY} ORDER BY p.id"))
                .unwrap();
            let requested: std::collections::HashSet<_> = ids.iter().collect();
            let count = statement
                .query_map([], read_photo)
                .unwrap()
                .filter(|p| requested.contains(&p.as_ref().unwrap().id))
                .count();
            assert_eq!(count, 100);
            legacy.push(start.elapsed().as_secs_f64() * 1000.0);
            let start = std::time::Instant::now();
            assert_eq!(catalog.xmp_review_sources(Some(&ids)).unwrap().len(), 100);
            direct.push(start.elapsed().as_secs_f64() * 1000.0);
            let start = std::time::Instant::now();
            let (sources, page) = catalog.xmp_rebuild_batch(None, 100).unwrap();
            assert_eq!(
                (sources.len(), page.total, page.remaining),
                (100, 50_000, 49_900)
            );
            batch.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        legacy.sort_by(f64::total_cmp);
        direct.sort_by(f64::total_cmp);
        batch.sort_by(f64::total_cmp);
        eprintln!(
            "50000 rows / 100 selected / 11 samples: legacy median {:.3} ms, direct median {:.3} ms, rebuild batch with counts median {:.3} ms",
            legacy[5], direct[5], batch[5]
        );
    }
}
