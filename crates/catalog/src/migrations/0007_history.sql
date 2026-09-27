CREATE TABLE IF NOT EXISTS edit_history (
    photo_id TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    touched INTEGER NOT NULL,
    payload BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS history_quarantine (
    id INTEGER PRIMARY KEY, photo_id TEXT NOT NULL, payload BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS edit_operations (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    operation TEXT NOT NULL,
    photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    before_payload BLOB NOT NULL,
    after_payload BLOB NOT NULL,
    revision INTEGER NOT NULL,
    undone INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS edit_operation_group ON edit_operations(operation,seq);
CREATE UNIQUE INDEX IF NOT EXISTS edit_operation_photo ON edit_operations(operation,photo_id);
