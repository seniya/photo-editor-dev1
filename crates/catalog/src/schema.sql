-- 03-A 스키마 v1: 원본 위치와 안정 ID를 분리하고 편집·선별·동기화 의도를 함께 저장한다.
CREATE TABLE photos (
    id TEXT PRIMARY KEY NOT NULL DEFAULT (lower(hex(randomblob(16)))),
    make TEXT NOT NULL DEFAULT '',
    model TEXT NOT NULL DEFAULT '',
    width INTEGER NOT NULL DEFAULT 0 CHECK(width >= 0),
    height INTEGER NOT NULL DEFAULT 0 CHECK(height >= 0)
) STRICT;
CREATE TABLE locations (
    photo_id TEXT PRIMARY KEY NOT NULL REFERENCES photos(id),
    path TEXT NOT NULL UNIQUE,
    byte_size INTEGER NOT NULL CHECK(byte_size >= 0),
    modified_stamp TEXT NOT NULL,
    online INTEGER NOT NULL DEFAULT 1 CHECK(online IN (0,1))
) STRICT;
CREATE TABLE edits (
    photo_id TEXT PRIMARY KEY NOT NULL REFERENCES photos(id),
    revision INTEGER NOT NULL DEFAULT 0 CHECK(revision >= 0),
    payload BLOB NOT NULL
) STRICT;
CREATE TABLE selections (
    photo_id TEXT PRIMARY KEY NOT NULL REFERENCES photos(id),
    rating INTEGER NOT NULL DEFAULT 0 CHECK(rating BETWEEN 0 AND 5),
    flag INTEGER NOT NULL DEFAULT 0 CHECK(flag BETWEEN -1 AND 1),
    label TEXT NOT NULL DEFAULT '' CHECK(length(label) <= 256)
) STRICT;
CREATE TABLE xmp_sync (
    photo_id TEXT PRIMARY KEY NOT NULL REFERENCES photos(id),
    state TEXT NOT NULL DEFAULT 'pending' CHECK(state IN ('pending','synced','conflict','failed')),
    synced_revision INTEGER CHECK(synced_revision >= 0),
    baseline BLOB,
    last_error TEXT
) STRICT;
CREATE INDEX selections_rating ON selections(rating, photo_id);
PRAGMA application_id = 1346913329;
PRAGMA user_version = 1;
