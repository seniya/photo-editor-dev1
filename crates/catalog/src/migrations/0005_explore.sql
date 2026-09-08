-- 1만 장 탐색에서 범위 필터와 안정 정렬의 후보 집합을 먼저 줄인다.
CREATE INDEX IF NOT EXISTS photos_shot_local ON photos(shot_local, id);
CREATE INDEX IF NOT EXISTS photos_iso ON photos(iso, id);
CREATE INDEX IF NOT EXISTS photos_lens_nocase ON photos(lens COLLATE NOCASE, id);
CREATE INDEX IF NOT EXISTS selections_flag_rating ON selections(flag, rating, photo_id);
CREATE INDEX IF NOT EXISTS selections_label ON selections(label, photo_id);
PRAGMA user_version = 5;
