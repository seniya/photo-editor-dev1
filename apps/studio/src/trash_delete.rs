//! 디스크에서 삭제(roadmap_132 G7): 원본과 XMP 사이드카를 OS 휴지통으로 보내고 카탈로그에서 뺀다.
//!
//! 영구 삭제는 하지 않는다. 휴지통에 넣지 못한 사진은 카탈로그에도 남긴다(파일과 카탈로그가
//! 어긋나지 않게). 가상 사본은 마스터와 파일을 함께 쓰므로 카탈로그에서만 뺀다. 마스터를 지우면
//! 그 가상 사본도 카탈로그에서 빠진다.
use photo_catalog::{Catalog, PhotoId};
use std::path::{Path, PathBuf};

/// 결과: 카탈로그에서 뺀 수, 휴지통으로 보낸 파일 수, 실패 문구.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// 카탈로그에서 뺀 사진 수(가상 사본 포함).
    pub removed: u64,
    /// 휴지통으로 보낸 파일 수(원본·사이드카).
    pub trashed: usize,
    /// 휴지통에 넣지 못해 남긴 사진의 경로와 이유.
    pub failed: Vec<String>,
}

/// 원본과 함께 보낼 사이드카. 같은 이름의 다른 원본(`a.CR2`·`a.JPG`)이 있으면 그 사진의
/// 사이드카이기도 하므로 남긴다.
fn sidecar(path: &Path) -> Option<PathBuf> {
    let xmp = path.with_extension("xmp");
    if !xmp.is_file() || xmp == path {
        return None;
    }
    let stem = path.file_stem()?;
    let shared = std::fs::read_dir(path.parent()?)
        .ok()?
        .flatten()
        .any(|entry| {
            let other = entry.path();
            other != path && other != xmp && other.file_stem() == Some(stem) && other.is_file()
        });
    (!shared).then_some(xmp)
}

/// 사진들을 휴지통으로 보내고 성공한 것만 카탈로그에서 뺀다.
pub fn trash(catalog: &mut Catalog, ids: &[PhotoId]) -> Result<Report, String> {
    let mut remove = Vec::new();
    let mut trashed = 0;
    let mut failed = Vec::new();
    for id in ids {
        let photo = catalog.load(id).map_err(|e| e.to_string())?;
        if photo.master.is_some() {
            remove.push(id.clone());
            continue;
        }
        let mut files = Vec::new();
        if photo.path.exists() {
            files.push(photo.path.clone());
        }
        files.extend(sidecar(&photo.path));
        if files.is_empty() {
            // 원본이 이미 없으면 카탈로그에서만 뺀다.
            remove.push(id.clone());
            continue;
        }
        match ::trash::delete_all(&files) {
            Ok(()) => {
                trashed += files.len();
                remove.push(id.clone());
            }
            Err(error) => failed.push(format!("{}: {error}", photo.path.display())),
        }
    }
    let removed = if remove.is_empty() {
        0
    } else {
        catalog.remove_photos(&remove).map_err(|e| e.to_string())?
    };
    Ok(Report {
        removed,
        trashed,
        failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use photo_catalog::PhotoMetadata;

    /// 공유 사이드카는 남기고 단독 사이드카만 원본과 함께 보낸다.
    #[test]
    fn sidecar_is_kept_when_another_original_shares_it() {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("a.ARW");
        std::fs::write(&raw, b"raw").unwrap();
        std::fs::write(dir.path().join("a.xmp"), b"xmp").unwrap();
        assert_eq!(sidecar(&raw), Some(dir.path().join("a.xmp")));
        std::fs::write(dir.path().join("a.JPG"), b"jpg").unwrap();
        assert_eq!(sidecar(&raw), None);
        assert_eq!(sidecar(&dir.path().join("b.ARW")), None);
    }

    /// 실제 휴지통(격리한 XDG_DATA_HOME)으로 원본·사이드카를 옮기고 가상 사본까지 카탈로그에서 뺀다.
    /// 휴지통이 같은 파일 시스템에 있어야 하므로 작업 공간의 target 아래에 만든다.
    #[test]
    #[cfg(target_os = "linux")]
    fn trash_moves_files_and_removes_catalog_rows() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(&root).unwrap();
        let data = dir.path().join("data");
        // 이 테스트만 휴지통 위치를 읽는다. 다른 테스트는 XDG_DATA_HOME을 쓰지 않는다.
        unsafe { std::env::set_var("XDG_DATA_HOME", &data) };
        let photos = dir.path().join("photos");
        std::fs::create_dir_all(&photos).unwrap();
        let raw = photos.join("a.ARW");
        std::fs::write(&raw, b"raw").unwrap();
        std::fs::write(photos.join("a.xmp"), b"xmp").unwrap();
        let mut catalog = Catalog::open(&dir.path().join("db")).unwrap();
        let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
        let copy = catalog
            .create_virtual_copy(&photo.id, &photo_core::edit::EditSpec::neutral())
            .unwrap();
        let report = trash(&mut catalog, std::slice::from_ref(&photo.id)).unwrap();
        assert_eq!(report.trashed, 2);
        assert!(report.failed.is_empty());
        assert_eq!(report.removed, 2, "마스터와 가상 사본");
        assert!(!raw.exists() && !photos.join("a.xmp").exists());
        assert!(data.join("Trash/files/a.ARW").exists());
        assert!(catalog.load(&copy.id).is_err());
    }
}
