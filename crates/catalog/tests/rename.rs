//! 파일 이름 바꾸기(Lightroom F2): 디스크·사이드카·위치를 함께 옮기고 잘못된 이름은 거부한다.
use photo_catalog::{Catalog, PhotoMetadata};

/// 이름·사이드카·위치가 함께 바뀌고 편집·ID는 유지된다. 충돌·확장자 변경·구분자는 거부한다.
#[test]
fn rename_moves_file_sidecar_and_location() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = Catalog::open(&dir.path().join("c.sqlite")).unwrap();
    let raw = dir.path().join("DSC001.ARW");
    std::fs::write(&raw, b"raw").unwrap();
    std::fs::write(dir.path().join("DSC001.xmp"), b"<x/>").unwrap();
    std::fs::write(dir.path().join("taken.ARW"), b"other").unwrap();
    let photo = catalog.register(&raw, &PhotoMetadata::default()).unwrap();
    for bad in ["taken.ARW", "a/b.ARW", "new.NEF", "", ".hidden.ARW"] {
        assert!(
            catalog.rename_file(&photo.id, &photo.path, bad).is_err(),
            "{bad}"
        );
    }
    assert!(raw.exists(), "거부하면 원본은 그대로");
    let renamed = catalog
        .rename_file(&photo.id, &photo.path, "jeju_0001.ARW")
        .unwrap();
    assert_eq!(renamed.id, photo.id);
    assert_eq!(renamed.path.file_name().unwrap(), "jeju_0001.ARW");
    assert!(!raw.exists() && renamed.path.exists());
    assert!(dir.path().join("jeju_0001.xmp").exists(), "사이드카도 함께");
    assert!(
        catalog
            .rename_file(&photo.id, &photo.path, "x.ARW")
            .is_err(),
        "옛 경로 기준 요청은 충돌"
    );
    assert_eq!(catalog.load(&photo.id).unwrap().path, renamed.path);
}
