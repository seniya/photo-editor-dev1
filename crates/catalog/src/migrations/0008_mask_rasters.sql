-- 원본 좌표 래스터 마스크의 내용 주소 저장소(로드맵117 A5).
-- id는 encoded 바이트의 SHA-256이며 같은 격자는 한 번만 저장한다. 폭·높이는 인코딩
-- 머리글과 같아야 하고, 읽기마다 해시와 정규 인코딩을 다시 확인한다.
CREATE TABLE IF NOT EXISTS mask_rasters (
    id BLOB PRIMARY KEY CHECK (length(id) = 32),
    width INTEGER NOT NULL CHECK (width BETWEEN 1 AND 4096),
    height INTEGER NOT NULL CHECK (height BETWEEN 1 AND 4096),
    encoded BLOB NOT NULL
) WITHOUT ROWID;
