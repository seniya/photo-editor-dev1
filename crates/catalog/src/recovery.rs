//! 원본 내용 확인·재연결·복원과 명시적 XMP 충돌 해결. 기존 정본을 자동 폐기하지 않는다.
use crate::{
    APPLICATION_ID, Catalog, CatalogError, PHOTO_QUERY, Photo, PhotoId, Result, SCHEMA_VERSION,
    codec, params, read_photo, xmp,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// 위치, 빠른 변경 감지값, 선택적 내용 해시의 읽기 스냅숏이다.
type SourceIdentity = (PathBuf, (i64, String), Option<Vec<u8>>);

/// 일괄 재연결 검토가 경로와 DB의 최신성을 대조하는 원본 위치 스냅숏이다.
#[derive(Clone, Debug)]
pub struct RelinkSource {
    pub id: PhotoId,
    pub path: PathBuf,
    pub byte_size: i64,
    pub modified_stamp: String,
    pub sha256: Option<[u8; 32]>,
    pub online: bool,
}

/// UI 밖에서 내용까지 확인한 한 후보와 그 확인 시점의 파일 스냅숏이다.
#[derive(Clone, Debug)]
pub struct RelinkProof {
    pub source: RelinkSource,
    pub candidate: PathBuf,
    candidate_stamp: (i64, String),
    sha256: [u8; 32],
}

/// 빠른 위치 확인과 전체 내용 확인을 구분하는 결과다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceStatus {
    Online,
    Missing,
    Changed,
}

/// 검토한 외부 XMP를 가져올지 현재 DB 편집을 유지할지 사용자가 선택한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XmpChoice {
    Catalog,
    External,
}

/// 일괄 XMP 검토가 파일 I/O 전에 고정하는 카탈로그 정본 스냅숏이다.
#[derive(Clone, Debug)]
pub struct XmpReviewSource {
    pub photo: Photo,
}

/// 한 사진의 검토 원문과 명시적 승자를 원자 DB 반영에 전달한다.
#[derive(Clone, Debug)]
pub struct XmpResolution {
    pub source: XmpReviewSource,
    pub reviewed: Option<crate::XmpBytes>,
    pub choice: XmpChoice,
}

/// 일반 파일의 크기와 수정시각을 읽는다. 동일 내용의 증거는 아니다.
fn stamp(path: &Path) -> Result<(i64, String)> {
    let stat = fs::metadata(path)?;
    if !stat.is_file() {
        return Err(CatalogError::InvalidData("일반 파일이 아닙니다.".into()));
    }
    let size = i64::try_from(stat.len())
        .map_err(|_| CatalogError::InvalidData("파일 크기 범위 오류".into()))?;
    let time = match stat.modified()?.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_nanos().to_string(),
        Err(e) => format!("-{}", e.duration().as_nanos()),
    };
    Ok((size, time))
}

/// 256KiB 단위로 내용 해시를 계산하며 취소와 읽는 동안의 원본 변경을 확인한다.
fn digest(path: &Path, cancelled: &impl Fn() -> bool) -> Result<(Vec<u8>, (i64, String))> {
    let before = stamp(path)?;
    let mut source = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        if cancelled() {
            return Err(CatalogError::InvalidData(
                "원본 확인을 취소했습니다.".into(),
            ));
        }
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if stamp(path)? != before {
        return Err(CatalogError::SourceChanged);
    }
    Ok((hasher.finalize().to_vec(), before))
}

/// 저장된 전체 해시가 있는 원본과 후보를 스트리밍 대조해 적용 가능한 증거를 만든다.
pub fn verify_relink_candidate(
    source: &RelinkSource,
    candidate: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<RelinkProof> {
    let known = source.sha256.ok_or_else(|| {
        CatalogError::InvalidData(
            "원본 내용 확인 기록이 없습니다. 이전 위치가 온라인일 때 ‘원본 연결 확인’을 먼저 실행하세요."
                .into(),
        )
    })?;
    let candidate = fs::canonicalize(candidate)?;
    if candidate.to_str().is_none() {
        return Err(CatalogError::InvalidData(
            "UTF-8로 표현할 수 없는 경로".into(),
        ));
    }
    let (hash, candidate_stamp) = digest(&candidate, &cancelled)?;
    let hash: [u8; 32] = hash
        .try_into()
        .map_err(|_| CatalogError::InvalidData("SHA-256 길이 오류".into()))?;
    if hash != known || candidate_stamp.0 != source.byte_size {
        return Err(CatalogError::SourceChanged);
    }
    Ok(RelinkProof {
        source: source.clone(),
        candidate,
        candidate_stamp,
        sha256: hash,
    })
}

impl Catalog {
    /// DB에 저장된 원본 위치·빠른 변경 감지값·내용 증거를 한 스냅숏으로 읽는다.
    fn identity(&self, id: &PhotoId) -> Result<SourceIdentity> {
        self.connection.query_row("SELECT l.path,l.byte_size,l.modified_stamp,f.sha256 FROM locations l LEFT JOIN source_fingerprints f ON f.photo_id=l.photo_id WHERE l.photo_id=?1", [id.as_str()], |r| Ok((PathBuf::from(r.get::<_, String>(0)?), (r.get(1)?,r.get(2)?),r.get(3)?))).optional()?.ok_or(CatalogError::NotFound)
    }

    /// 전체 또는 지정 ID의 위치·해시를 안정 ID 순서로 읽고 파일 I/O는 수행하지 않는다.
    pub fn relink_sources(&self, ids: Option<&[PhotoId]>) -> Result<Vec<RelinkSource>> {
        let requested = ids.map(|ids| ids.iter().collect::<HashSet<_>>());
        let mut statement = self.connection.prepare(
            "SELECT l.photo_id,l.path,l.byte_size,l.modified_stamp,f.sha256,l.online \
             FROM locations l LEFT JOIN source_fingerprints f ON f.photo_id=l.photo_id \
             ORDER BY l.photo_id",
        )?;
        let rows = statement.query_map([], |row| {
            let id: String = row.get(0)?;
            let path: String = row.get(1)?;
            let byte_size: i64 = row.get(2)?;
            let modified_stamp: String = row.get(3)?;
            let hash: Option<Vec<u8>> = row.get(4)?;
            let online: bool = row.get(5)?;
            Ok((id, path, byte_size, modified_stamp, hash, online))
        })?;
        let mut sources = Vec::new();
        for row in rows {
            let (id, path, byte_size, modified_stamp, hash, online) = row?;
            let id = PhotoId::parse(&id)
                .ok_or_else(|| CatalogError::InvalidData("사진 ID 형식 오류".into()))?;
            if requested.as_ref().is_some_and(|ids| !ids.contains(&id)) {
                continue;
            }
            let sha256 = hash
                .map(|bytes| {
                    bytes
                        .try_into()
                        .map_err(|_| CatalogError::InvalidData("저장된 SHA-256 길이 오류".into()))
                })
                .transpose()?;
            sources.push(RelinkSource {
                id,
                path: PathBuf::from(path),
                byte_size,
                modified_stamp,
                sha256,
                online,
            });
        }
        if requested
            .as_ref()
            .is_some_and(|ids| ids.len() != sources.len())
        {
            return Err(CatalogError::NotFound);
        }
        Ok(sources)
    }

    /// 전체 충돌 또는 지정 ID의 XMP 검토 정본을 안정 ID 순서로 읽고 파일은 열지 않는다.
    pub fn xmp_review_sources(&self, ids: Option<&[PhotoId]>) -> Result<Vec<XmpReviewSource>> {
        let photos = self.review_photos(ids, true)?;
        let sources = photos
            .into_iter()
            .map(|photo| XmpReviewSource { photo })
            .collect();
        Ok(sources)
    }

    /// 검토 원문·RAW 위치·revision이 그대로인 선택 묶음을 한 DB 트랜잭션으로 반영한다.
    pub fn resolve_xmp_batch(
        &mut self,
        resolutions: &[XmpResolution],
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<Photo>> {
        if resolutions.is_empty() {
            return Err(CatalogError::InvalidData(
                "반영할 XMP 선택이 없습니다.".into(),
            ));
        }
        let mut ids = HashSet::new();
        let mut parsed = Vec::with_capacity(resolutions.len());
        for resolution in resolutions {
            if !ids.insert(resolution.source.photo.id.clone()) {
                return Err(CatalogError::InvalidData(
                    "중복 사진 선택이 있습니다.".into(),
                ));
            }
            if cancelled() {
                return Err(CatalogError::InvalidData(
                    "XMP 일괄 반영을 취소했습니다.".into(),
                ));
            }
            let reviewed = resolution.reviewed.as_deref();
            let state = reviewed
                .map(xmp::parse)
                .transpose()
                .map_err(CatalogError::InvalidData)?;
            if resolution.choice == XmpChoice::External && state.is_none() {
                return Err(CatalogError::InvalidData(
                    "가져올 외부 XMP가 없습니다.".into(),
                ));
            }
            parsed.push(state);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut expected_stamps = Vec::with_capacity(resolutions.len());
        for (resolution, state) in resolutions.iter().zip(&parsed) {
            if cancelled() {
                return Err(CatalogError::InvalidData(
                    "XMP 일괄 반영을 취소했습니다.".into(),
                ));
            }
            let reviewed = resolution.reviewed.as_deref();
            let current = tx.query_row(
                &format!("{PHOTO_QUERY} WHERE p.id=?1"),
                [resolution.source.photo.id.as_str()],
                read_photo,
            )?;
            let expected: (i64, String) = tx.query_row(
                "SELECT byte_size,modified_stamp FROM locations WHERE photo_id=?1",
                [current.id.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            if current.path != resolution.source.photo.path
                || current.revision != resolution.source.photo.revision
                || current.spec != resolution.source.photo.spec
                || current.selection != resolution.source.photo.selection
                || !current.online
                || stamp(&current.path)? != expected
                || crate::read_sidecar(&current.path.with_extension("xmp"))
                    .map_err(CatalogError::InvalidData)?
                    .as_deref()
                    != reviewed
            {
                return Err(CatalogError::Conflict);
            }
            expected_stamps.push(expected);
            tx.execute("INSERT INTO recovery_edits(photo_id,revision,payload,rating,flag,label,external_xmp,created_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,CAST(unixepoch('subsec')*1000 AS INTEGER))", params![current.id.as_str(),current.revision,codec::encode(&current.spec),current.selection.rating,current.selection.flag,current.selection.label,reviewed.unwrap_or_default()])?;
            let next = current
                .revision
                .checked_add(1)
                .ok_or(CatalogError::Conflict)?;
            let (spec, selection) = if resolution.choice == XmpChoice::External {
                let state = state.as_ref().expect("external XMP was validated");
                (&state.spec, &state.selection)
            } else {
                (&current.spec, &current.selection)
            };
            tx.execute(
                "UPDATE edits SET payload=?2,revision=?3 WHERE photo_id=?1 AND revision=?4",
                params![
                    current.id.as_str(),
                    codec::encode(spec),
                    next,
                    current.revision
                ],
            )?;
            tx.execute(
                "UPDATE selections SET rating=?2,flag=?3,label=?4 WHERE photo_id=?1",
                params![
                    current.id.as_str(),
                    selection.rating,
                    selection.flag,
                    selection.label
                ],
            )?;
            tx.execute(
                "UPDATE xmp_sync SET baseline=?2,state=?3,synced_revision=?4,last_error=NULL WHERE photo_id=?1",
                params![
                    current.id.as_str(),
                    resolution.reviewed.as_deref(),
                    if resolution.choice == XmpChoice::External {
                        "synced"
                    } else {
                        "pending"
                    },
                    if resolution.choice == XmpChoice::External {
                        Some(next)
                    } else {
                        None
                    }
                ],
            )?;
        }
        for (resolution, expected) in resolutions.iter().zip(&expected_stamps) {
            if stamp(&resolution.source.photo.path)? != *expected
                || crate::read_sidecar(&resolution.source.photo.path.with_extension("xmp"))
                    .map_err(CatalogError::InvalidData)?
                    .as_deref()
                    != resolution.reviewed.as_deref()
            {
                return Err(CatalogError::Conflict);
            }
        }
        tx.commit()?;
        resolutions
            .iter()
            .map(|resolution| self.load(&resolution.source.photo.id))
            .collect()
    }

    /// 재검사한 후보만 한 트랜잭션에서 연결하고 충돌 시 어느 기존 경로도 바꾸지 않는다.
    pub fn apply_relink_proofs(
        &mut self,
        proofs: &[RelinkProof],
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<Photo>> {
        if proofs.is_empty() {
            return Err(CatalogError::InvalidData(
                "적용할 확인 완료 후보가 없습니다.".into(),
            ));
        }
        let mut ids = HashSet::new();
        let mut candidates = HashSet::new();
        let mut measured = Vec::with_capacity(proofs.len());
        for proof in proofs {
            if !ids.insert(proof.source.id.clone()) || !candidates.insert(proof.candidate.clone()) {
                return Err(CatalogError::InvalidData(
                    "중복 사진 또는 후보 경로가 있습니다.".into(),
                ));
            }
            let (hash, stamp) = digest(&proof.candidate, &cancelled)?;
            if hash.as_slice() != proof.sha256
                || stamp != proof.candidate_stamp
                || Some(proof.sha256) != proof.source.sha256
            {
                return Err(CatalogError::SourceChanged);
            }
            measured.push(stamp);
        }
        if cancelled() {
            return Err(CatalogError::InvalidData(
                "원본 재연결을 취소했습니다.".into(),
            ));
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for (proof, measured) in proofs.iter().zip(&measured) {
            if stamp(&proof.candidate)? != *measured {
                return Err(CatalogError::SourceChanged);
            }
            let candidate = proof
                .candidate
                .to_str()
                .ok_or_else(|| CatalogError::InvalidData("UTF-8로 표현할 수 없는 경로".into()))?;
            let count = tx.execute(
                "UPDATE locations SET path=?6,byte_size=?7,modified_stamp=?8,online=1 \
                 WHERE photo_id=?1 AND path=?2 AND byte_size=?3 AND modified_stamp=?4 \
                 AND coalesce((SELECT sha256 FROM source_fingerprints WHERE photo_id=?1),x'')=?5",
                params![
                    proof.source.id.as_str(),
                    proof.source.path.to_str(),
                    proof.source.byte_size,
                    proof.source.modified_stamp,
                    proof
                        .source
                        .sha256
                        .map(|hash| hash.to_vec())
                        .unwrap_or_default(),
                    candidate,
                    measured.0,
                    measured.1,
                ],
            )?;
            if count != 1 {
                return Err(CatalogError::Conflict);
            }
            tx.execute(
                "UPDATE photos SET file_name=?2 WHERE location_id=?1",
                params![
                    proof.source.id.as_str(),
                    proof.candidate.file_name().and_then(|value| value.to_str())
                ],
            )?;
            tx.execute(
                "UPDATE xmp_sync SET state='conflict',last_error='원본 위치가 바뀌었습니다. 새 위치의 XMP를 검토하세요.' WHERE photo_id=?1",
                [proof.source.id.as_str()],
            )?;
        }
        tx.commit()?;
        proofs
            .iter()
            .map(|proof| self.load(&proof.source.id))
            .collect()
    }

    /// 원본을 확인하고 최초 전체 해시를 지연 확보한다. 기존 해시 불일치는 변경으로 보류한다.
    pub fn verify_source(
        &mut self,
        id: &PhotoId,
        cancelled: impl Fn() -> bool,
    ) -> Result<SourceStatus> {
        // 가상 사본은 마스터 위치를 쓴다.
        let id = &self.location_owner(id)?;
        let (path, expected, known) = self.identity(id)?;
        let observed = match stamp(&path) {
            Ok(value) => value,
            Err(CatalogError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                self.set_online(id, false)?;
                return Ok(SourceStatus::Missing);
            }
            Err(e) => return Err(e),
        };
        if observed != expected {
            self.set_online(id, false)?;
            return Ok(SourceStatus::Changed);
        }
        let (hash, measured) = digest(&path, &cancelled)?;
        if measured != expected || known.as_ref().is_some_and(|known| *known != hash) {
            self.set_online(id, false)?;
            return Ok(SourceStatus::Changed);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: (String, i64, String) = tx.query_row(
            "SELECT path,byte_size,modified_stamp FROM locations WHERE photo_id=?1",
            [id.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if Path::new(&current.0) != path
            || (current.1, current.2) != expected
            || stamp(&path)? != expected
        {
            return Err(CatalogError::SourceChanged);
        }
        tx.execute("INSERT INTO source_fingerprints(photo_id,sha256) VALUES(?1,?2) ON CONFLICT(photo_id) DO NOTHING", params![id.as_str(),hash])?;
        tx.execute(
            "UPDATE locations SET online=1 WHERE photo_id=?1",
            [id.as_str()],
        )?;
        tx.commit()?;
        Ok(SourceStatus::Online)
    }

    /// 현재 원본 전체를 검증한 뒤 독립 재현 기록에 사용할 SHA-256을 반환한다.
    pub fn verified_source_hash(
        &mut self,
        id: &PhotoId,
        cancelled: impl Fn() -> bool,
    ) -> Result<String> {
        if self.verify_source(id, cancelled)? != SourceStatus::Online {
            return Err(CatalogError::SourceChanged);
        }
        let (path, expected, hash) = self.identity(id)?;
        if stamp(&path)? != expected {
            return Err(CatalogError::SourceChanged);
        }
        let hash = hash.ok_or(CatalogError::SourceChanged)?;
        Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// 저장된 내용 해시가 같은 후보만 연결한다. 편집·선별·ID는 유지하고 XMP는 검토 대기한다.
    pub fn relink(
        &mut self,
        id: &PhotoId,
        expected_path: &Path,
        candidate: &Path,
        cancelled: impl Fn() -> bool,
    ) -> Result<Photo> {
        // 가상 사본은 마스터 위치를 쓴다.
        let id = &self.location_owner(id)?;
        let (old, expected, known) = self.identity(id)?;
        if old != expected_path {
            return Err(CatalogError::Conflict);
        }
        let known = known.ok_or_else(|| CatalogError::InvalidData("원본 내용 확인 기록이 없습니다. 기존 위치를 복구한 뒤 ‘원본 연결 확인’을 먼저 실행하세요.".into()))?;
        let candidate = fs::canonicalize(candidate)?;
        let name = candidate
            .to_str()
            .ok_or_else(|| CatalogError::InvalidData("UTF-8로 표현할 수 없는 경로".into()))?;
        let (hash, measured) = digest(&candidate, &cancelled)?;
        if hash != known || measured.0 != expected.0 {
            return Err(CatalogError::SourceChanged);
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if stamp(&candidate)? != measured {
            return Err(CatalogError::SourceChanged);
        }
        let count = tx.execute("UPDATE locations SET path=?3,byte_size=?4,modified_stamp=?5,online=1 WHERE photo_id=?1 AND path=?2 AND byte_size=?6 AND modified_stamp=?7", params![id.as_str(), old.to_str(), name, measured.0, measured.1, expected.0, expected.1])?;
        if count != 1 {
            return Err(CatalogError::Conflict);
        }
        tx.execute(
            "UPDATE photos SET file_name=?2 WHERE location_id=?1",
            params![id.as_str(), candidate.file_name().and_then(|v| v.to_str())],
        )?;
        tx.execute("UPDATE xmp_sync SET state='conflict',last_error='원본 위치가 바뀌었습니다. 새 위치의 XMP를 검토하세요.' WHERE photo_id=?1", [id.as_str()])?;
        tx.commit()?;
        self.load(id)
    }

    /// 사진 파일 이름을 바꾼다(Lightroom F2). 같은 폴더 안에서만 바꾸고 이름이 같은 XMP 사이드카도 함께 옮긴다.
    ///
    /// 디스크 이름을 먼저 바꾼 뒤 한 트랜잭션으로 위치를 갱신한다. DB 갱신이 실패하면 디스크 이름을
    /// 되돌린다. 목적지 이름이 이미 있거나, 경로 구분자가 들어 있거나, 확장자를 바꾸면 거부한다.
    pub fn rename_file(
        &mut self,
        id: &PhotoId,
        expected_path: &Path,
        new_name: &str,
    ) -> Result<Photo> {
        // 가상 사본은 마스터 위치를 쓴다.
        let id = &self.location_owner(id)?;
        let (old, _, _) = self.identity(id)?;
        if old != expected_path {
            return Err(CatalogError::Conflict);
        }
        let name = new_name.trim();
        let same_ext = Path::new(name).extension().map(|e| e.to_ascii_lowercase())
            == old.extension().map(|e| e.to_ascii_lowercase());
        if name.is_empty()
            || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
            || name.starts_with('.')
            || !same_ext
        {
            return Err(CatalogError::InvalidData(
                "새 이름에는 폴더 구분자·특수 문자를 쓸 수 없고 확장자는 그대로여야 합니다.".into(),
            ));
        }
        let parent = old.parent().ok_or(CatalogError::NotFound)?;
        let new = parent.join(name);
        if new == old {
            return self.load(id);
        }
        if new.exists() {
            return Err(CatalogError::InvalidData(
                "같은 이름의 파일이 이미 있습니다.".into(),
            ));
        }
        let (old_xmp, new_xmp) = (old.with_extension("xmp"), new.with_extension("xmp"));
        if old_xmp.is_file() && new_xmp.exists() {
            return Err(CatalogError::InvalidData(
                "같은 이름의 XMP 파일이 이미 있습니다.".into(),
            ));
        }
        let text = new
            .to_str()
            .ok_or_else(|| CatalogError::InvalidData("UTF-8로 표현할 수 없는 경로".into()))?
            .to_owned();
        fs::rename(&old, &new)?;
        let moved_xmp = old_xmp.is_file() && fs::rename(&old_xmp, &new_xmp).is_ok();
        let update = (|| -> Result<()> {
            let tx = self
                .connection
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let count = tx.execute(
                "UPDATE locations SET path=?3 WHERE photo_id=?1 AND path=?2",
                params![id.as_str(), old.to_str(), text],
            )?;
            if count != 1 {
                return Err(CatalogError::Conflict);
            }
            tx.execute(
                "UPDATE photos SET file_name=?2 WHERE location_id=?1",
                params![id.as_str(), name],
            )?;
            tx.commit()?;
            Ok(())
        })();
        if let Err(error) = update {
            // DB가 옛 경로를 가리키므로 디스크도 되돌린다.
            let _ = fs::rename(&new, &old);
            if moved_xmp {
                let _ = fs::rename(&new_xmp, &old_xmp);
            }
            return Err(error);
        }
        self.load(id)
    }

    /// 읽기 전용 백업을 임시 사본에서 이행·검증한 뒤 새 경로에 공개한다. 덮어쓰지 않는다.
    pub fn restore_backup(source: &Path, destination: &Path) -> Result<Self> {
        if destination.exists() {
            return Err(CatalogError::InvalidData(
                "복원 위치에 이미 파일이 있습니다. 새 이름을 사용하세요.".into(),
            ));
        }
        let connection = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let app: i64 = connection.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if app != APPLICATION_ID || !(1..=SCHEMA_VERSION).contains(&version) {
            return Err(CatalogError::UnsupportedDatabase);
        }
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staging = tempfile::tempdir_in(parent)?;
        let snapshot = staging.path().join("restore.sqlite");
        let source = Self {
            connection,
            migration_backup: None,
        };
        source.backup(&snapshot)?;
        let checked = Self::open(&snapshot)?;
        checked.validate()?;
        checked.backup(destination)?;
        Self::open(destination)
    }

    /// SQLite 무결성과 모든 사진의 편집·선별을 확인한다. 손상을 중립 값으로 숨기지 않는다.
    pub fn validate(&self) -> Result<()> {
        let integrity: String = self
            .connection
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let foreign_errors = self
            .connection
            .prepare("PRAGMA foreign_key_check")?
            .exists([])?;
        if integrity != "ok" || foreign_errors {
            return Err(CatalogError::InvalidData(
                "카탈로그 무결성 검사 실패".into(),
            ));
        }
        let mut offset = 0;
        let mut read = 0;
        loop {
            let photos = self.list(offset, 100)?;
            if photos.is_empty() {
                break;
            }
            for photo in &photos {
                crate::validate_selection(&photo.selection)?;
                crate::validate_capture(photo.metadata.capture.as_ref())?;
            }
            read += photos.len() as u64;
            offset += photos.len() as u32;
        }
        if read != self.count()? {
            return Err(CatalogError::InvalidData(
                "사진과 편집/위치 행의 수가 다릅니다.".into(),
            ));
        }
        Ok(())
    }

    /// 검토한 원문이 그대로일 때만 충돌을 해결하며 이전 편집과 외부 원문을 DB에 보관한다.
    pub fn resolve_xmp(
        &mut self,
        id: &PhotoId,
        revision: i64,
        reviewed: Option<&[u8]>,
        choice: XmpChoice,
    ) -> Result<Photo> {
        let photo = self.load(id)?;
        let (_, expected, _) = self.identity(id)?;
        if !photo.online || stamp(&photo.path)? != expected {
            return Err(CatalogError::SourceChanged);
        }
        let current = crate::read_sidecar(&photo.path.with_extension("xmp"))
            .map_err(CatalogError::InvalidData)?;
        if current.as_deref() != reviewed {
            return Err(CatalogError::Conflict);
        }
        let state = current
            .as_deref()
            .map(xmp::parse)
            .transpose()
            .map_err(CatalogError::InvalidData)?;
        if choice == XmpChoice::External && state.is_none() {
            return Err(CatalogError::InvalidData(
                "가져올 외부 XMP가 없습니다.".into(),
            ));
        }
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current_revision: i64 = tx.query_row(
            "SELECT revision FROM edits WHERE photo_id=?1",
            [id.as_str()],
            |r| r.get(0),
        )?;
        if current_revision != revision || photo.revision != revision {
            return Err(CatalogError::Conflict);
        }
        tx.execute("INSERT INTO recovery_edits(photo_id,revision,payload,rating,flag,label,external_xmp,created_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,CAST(unixepoch('subsec')*1000 AS INTEGER))", params![id.as_str(),revision,codec::encode(&photo.spec),photo.selection.rating,photo.selection.flag,photo.selection.label,current.as_deref().unwrap_or_default()])?;
        let next = revision.checked_add(1).ok_or(CatalogError::Conflict)?;
        let (spec, selection) = if choice == XmpChoice::External {
            let state = state.as_ref().unwrap();
            (&state.spec, &state.selection)
        } else {
            (&photo.spec, &photo.selection)
        };
        tx.execute(
            "UPDATE edits SET payload=?2,revision=?3 WHERE photo_id=?1",
            params![id.as_str(), codec::encode(spec), next],
        )?;
        tx.execute(
            "UPDATE selections SET rating=?2,flag=?3,label=?4 WHERE photo_id=?1",
            params![
                id.as_str(),
                selection.rating,
                selection.flag,
                selection.label
            ],
        )?;
        tx.execute("UPDATE xmp_sync SET baseline=?2,state=?3,synced_revision=?4,last_error=NULL WHERE photo_id=?1", params![id.as_str(),current,if choice == XmpChoice::External {"synced"} else {"pending"},if choice == XmpChoice::External {Some(next)} else {None}])?;
        if crate::read_sidecar(&photo.path.with_extension("xmp"))
            .map_err(CatalogError::InvalidData)?
            .as_deref()
            != reviewed
        {
            return Err(CatalogError::Conflict);
        }
        tx.commit()?;
        self.load(id)
    }
}
