-- 과거 가져온 시각은 복원할 근거가 없어 NULL로 보존한다.
ALTER TABLE photos ADD COLUMN file_name TEXT;
ALTER TABLE photos ADD COLUMN imported_ms INTEGER;
CREATE INDEX photos_file_name ON photos(file_name, id);
CREATE INDEX photos_imported_ms ON photos(imported_ms, id);
PRAGMA user_version = 3;
-- 원본을 읽은 뒤 확보하는 내용 증거. 최초 가져오기에 전체 해시를 강제하지 않는다.
CREATE TABLE source_fingerprints (
    photo_id TEXT PRIMARY KEY NOT NULL REFERENCES photos(id),
    sha256 BLOB NOT NULL CHECK(length(sha256)=32)
) STRICT;
-- 충돌 해결 전 편집·선별·외부 원문을 보존한다. 재생성 캐시가 아니다.
CREATE TABLE recovery_edits (
    recovery_id INTEGER PRIMARY KEY,
    photo_id TEXT NOT NULL REFERENCES photos(id),
    revision INTEGER NOT NULL,
    payload BLOB NOT NULL,
    rating INTEGER NOT NULL,
    flag INTEGER NOT NULL,
    label TEXT NOT NULL,
    external_xmp BLOB NOT NULL,
    created_ms INTEGER NOT NULL
) STRICT;
