-- 5만 장 가져오기는 완료한 chunk 뒤에서 다시 시작할 수 있도록 한 개의 활성 작업만 기록한다.
CREATE TABLE IF NOT EXISTS import_checkpoint (
    slot INTEGER PRIMARY KEY NOT NULL DEFAULT 1 CHECK(slot = 1),
    root TEXT NOT NULL,
    attempt INTEGER NOT NULL DEFAULT 1 CHECK(attempt > 0),
    processed INTEGER NOT NULL DEFAULT 0 CHECK(processed >= 0),
    imported INTEGER NOT NULL DEFAULT 0 CHECK(imported >= 0),
    failed INTEGER NOT NULL DEFAULT 0 CHECK(failed >= 0),
    discovered INTEGER CHECK(discovered >= 0),
    last_error TEXT,
    completed INTEGER NOT NULL DEFAULT 0 CHECK(completed IN (0,1)),
    updated_ms INTEGER NOT NULL
) STRICT;
-- nullable 정렬 키는 누락 마지막 표현과 안정 ID 동점을 인덱스 자체에서 만족한다.
CREATE INDEX IF NOT EXISTS photos_file_name_order_asc ON photos(file_name IS NULL,file_name ASC,id ASC);
CREATE INDEX IF NOT EXISTS photos_file_name_order_desc ON photos(file_name IS NULL,file_name DESC,id ASC);
CREATE INDEX IF NOT EXISTS photos_captured_order_asc ON photos(shot_local IS NULL,shot_local ASC,id ASC);
CREATE INDEX IF NOT EXISTS photos_captured_order_desc ON photos(shot_local IS NULL,shot_local DESC,id ASC);
CREATE INDEX IF NOT EXISTS photos_imported_order_asc ON photos(imported_ms IS NULL,imported_ms ASC,id ASC);
CREATE INDEX IF NOT EXISTS photos_imported_order_desc ON photos(imported_ms IS NULL,imported_ms DESC,id ASC);
CREATE INDEX IF NOT EXISTS selections_rating_order_desc ON selections(rating DESC,photo_id ASC);
PRAGMA user_version = 6;
