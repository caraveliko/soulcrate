-- ============================================================================
-- 0008: Upload history and Soulseek chat rooms
-- ============================================================================

CREATE TABLE soulseek_uploads (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    username_key    TEXT NOT NULL,
    display_name    TEXT NOT NULL,
    virtual_path    TEXT NOT NULL,
    total_bytes     INTEGER NOT NULL DEFAULT 0,
    uploaded_bytes  INTEGER NOT NULL DEFAULT 0,
    status          TEXT NOT NULL,
    error_message   TEXT,
    started_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_soulseek_uploads_started ON soulseek_uploads (started_at DESC);

CREATE TABLE soulseek_rooms (
    name_key        TEXT PRIMARY KEY NOT NULL,       -- lowercase room name (key)
    display_name    TEXT NOT NULL,
    owner           TEXT,
    operators_json  TEXT NOT NULL DEFAULT '[]',
    joined_at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TABLE soulseek_room_users (
    room_key        TEXT NOT NULL REFERENCES soulseek_rooms(name_key) ON DELETE CASCADE,
    username_key    TEXT NOT NULL,
    display_name    TEXT NOT NULL,
    status          INTEGER NOT NULL DEFAULT 0,
    upload_speed    INTEGER NOT NULL DEFAULT 0,
    shared_files    INTEGER NOT NULL DEFAULT 0,
    shared_folders  INTEGER NOT NULL DEFAULT 0,
    slots_full      INTEGER NOT NULL DEFAULT 0,
    country_code    TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (room_key, username_key)
);

CREATE TABLE soulseek_room_messages (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    room_key        TEXT NOT NULL,
    display_name    TEXT NOT NULL,
    username        TEXT NOT NULL,
    message         TEXT NOT NULL,
    from_self       INTEGER NOT NULL DEFAULT 0 CHECK (from_self IN (0, 1)),
    sent_at         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_soulseek_room_messages_room ON soulseek_room_messages (room_key, id);

CREATE TABLE soulseek_room_directory (
    name_key        TEXT PRIMARY KEY NOT NULL,
    display_name    TEXT NOT NULL,
    users           INTEGER NOT NULL DEFAULT 0,
    updated_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
