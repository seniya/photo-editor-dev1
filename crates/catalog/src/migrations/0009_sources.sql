-- 로드맵122 라이브러리 소스: 가져오기 단위·폴더·컬렉션으로 사진 범위를 나눈다(ADR-0125).
-- 열 추가(photos.import_id, import_checkpoint.import_id, locations.folder)는 이 파일 전에
-- `migrate_sources`가 없는 경우에만 한다. 이 파일의 나머지는 다시 실행해도 안전하다.
-- 가져오기 한 번은 imports 한 행이다. 같은 경로 재등록은 처음 가져온 단위를 바꾸지 않는다.
CREATE TABLE IF NOT EXISTS imports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    root TEXT NOT NULL,
    started_ms INTEGER NOT NULL,
    finished_ms INTEGER,
    legacy INTEGER NOT NULL DEFAULT 0 CHECK(legacy IN (0,1))
) STRICT;
CREATE INDEX IF NOT EXISTS photos_import ON photos(import_id, id);
CREATE INDEX IF NOT EXISTS locations_folder ON locations(folder, photo_id);
CREATE TABLE IF NOT EXISTS collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE CHECK(length(name) BETWEEN 1 AND 128),
    created_ms INTEGER NOT NULL,
    -- 라이트룸 빠른 컬렉션처럼 단축키로 넣고 빼는 기본 컬렉션(한 개, 이름 변경·삭제 불가).
    quick INTEGER NOT NULL DEFAULT 0 CHECK(quick IN (0,1))
) STRICT;
CREATE TABLE IF NOT EXISTS collection_photos (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    added_ms INTEGER NOT NULL,
    PRIMARY KEY(collection_id, photo_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS collection_photos_photo ON collection_photos(photo_id);
-- 스마트 컬렉션: 이름 붙인 검색 조건. 조건 문자열은 studio가 버전을 붙여 만들고 해석한다(카탈로그는 저장만 한다).
CREATE TABLE IF NOT EXISTS smart_collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE CHECK(length(name) BETWEEN 1 AND 128),
    filter TEXT NOT NULL CHECK(length(filter) BETWEEN 1 AND 8192),
    created_ms INTEGER NOT NULL
) STRICT;
-- 이전 버전에서 가져온 사진은 어느 가져오기였는지 복원할 근거가 없어 한 묶음으로 둔다.
INSERT INTO imports(root, started_ms, finished_ms, legacy)
    SELECT '', coalesce(min(imported_ms), CAST(unixepoch('subsec') * 1000 AS INTEGER)),
           coalesce(max(imported_ms), CAST(unixepoch('subsec') * 1000 AS INTEGER)), 1
    FROM photos WHERE import_id IS NULL HAVING count(*) > 0;
UPDATE photos SET import_id = (SELECT max(id) FROM imports WHERE legacy = 1) WHERE import_id IS NULL;
