-- roadmap_131 D3: Lightroom 스냅샷. 사진마다 이름 붙인 편집 상태를 여러 개 영구 저장한다.
-- payload는 edits.payload와 같은 PED 인코딩이다. 다시 실행해도 안전하다.
CREATE TABLE IF NOT EXISTS snapshots (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 128),
    created_ms INTEGER NOT NULL,
    payload BLOB NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS snapshots_photo ON snapshots(photo_id, id);
