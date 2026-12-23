-- ============================================================================
-- Fase 4: Biblioteca personal — playlists, favoritos, ratings, historial y cola
-- ============================================================================

CREATE TABLE playlists (
    id          TEXT PRIMARY KEY NOT NULL, -- UUID v4
    name        TEXT NOT NULL,
    description TEXT,
    kind        TEXT NOT NULL DEFAULT 'static' CHECK (kind IN ('static', 'smart')),
    filter_json TEXT,                      -- TrackQuery JSON para listas inteligentes
    created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE UNIQUE INDEX idx_playlists_name_nocase ON playlists (name COLLATE NOCASE);

CREATE TABLE playlist_items (
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id    TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    added_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    PRIMARY KEY (playlist_id, track_id)
);

CREATE INDEX idx_playlist_items_order ON playlist_items (playlist_id, position);

CREATE TABLE favorites (
    item_type  TEXT NOT NULL CHECK (item_type IN ('track', 'album')),
    item_id    TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    PRIMARY KEY (item_type, item_id)
);

CREATE TABLE ratings (
    item_type  TEXT NOT NULL CHECK (item_type IN ('track', 'album')),
    item_id    TEXT NOT NULL,
    rating     INTEGER NOT NULL CHECK (rating BETWEEN 1 AND 5),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    PRIMARY KEY (item_type, item_id)
);

CREATE TABLE play_history (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id  TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    album_id  TEXT NOT NULL,
    played_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_play_history_played_at ON play_history (played_at DESC);
CREATE INDEX idx_play_history_track ON play_history (track_id, played_at DESC);

CREATE TABLE player_queue (
    position INTEGER PRIMARY KEY,
    track_id TEXT NOT NULL
);

CREATE TABLE player_state (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    queue_index INTEGER NOT NULL DEFAULT 0,
    updated_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
