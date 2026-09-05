-- 촬영 메타데이터를 편집과 분리한다. 기존 행은 capture_read=0(미수집)이며 편집은 유지한다.
ALTER TABLE photos ADD COLUMN capture_read INTEGER NOT NULL DEFAULT 0 CHECK(capture_read IN (0,1));
ALTER TABLE photos ADD COLUMN iso REAL CHECK(iso > 0);
ALTER TABLE photos ADD COLUMN exposure_seconds REAL CHECK(exposure_seconds > 0);
ALTER TABLE photos ADD COLUMN aperture REAL CHECK(aperture > 0);
ALTER TABLE photos ADD COLUMN focal_length_mm REAL CHECK(focal_length_mm > 0);
ALTER TABLE photos ADD COLUMN lens TEXT;
ALTER TABLE photos ADD COLUMN shot_original TEXT;
ALTER TABLE photos ADD COLUMN offset_original TEXT;
ALTER TABLE photos ADD COLUMN shot_local TEXT;
ALTER TABLE photos ADD COLUMN shot_offset_minutes INTEGER;
ALTER TABLE photos ADD COLUMN capture_flags INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN capture_errors TEXT NOT NULL DEFAULT '';
CREATE INDEX photos_shot_local ON photos(shot_local, id);
CREATE INDEX photos_iso ON photos(iso, id);
CREATE INDEX photos_lens ON photos(lens, id);
PRAGMA user_version = 2;
