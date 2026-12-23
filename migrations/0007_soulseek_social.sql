-- ============================================================================
-- 0007: Soulseek social features (added users list + private chat history)
-- ============================================================================

CREATE TABLE soulseek_contacts (
    username_key    TEXT PRIMARY KEY NOT NULL,       -- lowercase username (key)
    display_name    TEXT NOT NULL,                   -- username as entered/seen
    status          INTEGER NOT NULL DEFAULT 0,      -- 0 offline, 1 away, 2 online
    privileged      INTEGER NOT NULL DEFAULT 0 CHECK (privileged IN (0, 1)),
    avg_speed_bps   INTEGER NOT NULL DEFAULT 0,
    shared_files    INTEGER NOT NULL DEFAULT 0,
    shared_folders  INTEGER NOT NULL DEFAULT 0,
    added_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    last_seen_at    TEXT
);

CREATE TABLE soulseek_chat_messages (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    username_key        TEXT NOT NULL,               -- lowercase peer username
    display_name        TEXT NOT NULL,               -- peer username as seen
    direction           TEXT NOT NULL CHECK (direction IN ('in', 'out')),
    message             TEXT NOT NULL,
    server_message_id   INTEGER,
    sent_at             TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_soulseek_chat_username ON soulseek_chat_messages (username_key, id);
CREATE UNIQUE INDEX idx_soulseek_chat_server_id
    ON soulseek_chat_messages (server_message_id)
    WHERE server_message_id IS NOT NULL;
