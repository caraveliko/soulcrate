-- ============================================================================
-- 1. ALBUMS
-- ============================================================================
CREATE TABLE albums (
    id                  TEXT PRIMARY KEY NOT NULL, -- UUID v4
    album_artist        TEXT NOT NULL,
    title               TEXT NOT NULL,
    normalized_key      TEXT NOT NULL,             -- Clave normalizada artista::titulo para deduplicación
    year                INTEGER,
    release_date        TEXT,                      -- ISO-8601 parcial o completo
    format              TEXT NOT NULL,             -- FLAC, ALAC, MP3, OPUS, WAV, etc.
    is_lossless         INTEGER NOT NULL CHECK (is_lossless IN (0, 1)),
    total_discs         INTEGER NOT NULL DEFAULT 1,
    total_tracks        INTEGER NOT NULL DEFAULT 0,
    total_duration_ms   INTEGER NOT NULL DEFAULT 0,
    root_path           TEXT NOT NULL UNIQUE,      -- Ruta absoluta de la carpeta del álbum
    cover_path          TEXT,                      -- Ruta a carátula local/cacheada
    cover_hash          TEXT,                      -- xxh3_64 de la imagen
    discogs_release_id  INTEGER,
    discogs_master_id   INTEGER,
    label               TEXT,
    catalog_number      TEXT,
    match_score         REAL,                      -- 0.0 - 1.0 si fue auto-etiquetado
    added_at            TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_albums_artist_year ON albums (album_artist COLLATE NOCASE, year);
CREATE INDEX idx_albums_discogs_release ON albums (discogs_release_id) WHERE discogs_release_id IS NOT NULL;
CREATE INDEX idx_albums_discogs_master ON albums (discogs_master_id) WHERE discogs_master_id IS NOT NULL;
CREATE INDEX idx_albums_normalized_key ON albums (normalized_key);

-- ============================================================================
-- 2. TRACKS
-- ============================================================================
CREATE TABLE tracks (
    id                      TEXT PRIMARY KEY NOT NULL, -- UUID v4
    album_id                TEXT NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
    disc_number             INTEGER NOT NULL DEFAULT 1,
    track_number            INTEGER NOT NULL DEFAULT 1,
    title                   TEXT NOT NULL,
    artist                  TEXT NOT NULL,
    duration_ms             INTEGER NOT NULL,
    file_path               TEXT NOT NULL UNIQUE,
    file_size_bytes         INTEGER NOT NULL,
    file_mtime_unix         INTEGER NOT NULL,
    xxh3_hash               TEXT NOT NULL,             -- Verificación integridad y duplicados exactos
    codec                   TEXT NOT NULL,             -- flac, alac, mp3, opus, aac, vorbis, wav, aiff, wv
    is_lossless             INTEGER NOT NULL CHECK (is_lossless IN (0, 1)),
    sample_rate_hz          INTEGER NOT NULL,
    bit_depth               INTEGER,                   -- NULL para formatos lossy
    bitrate_kbps            INTEGER,
    channels                INTEGER NOT NULL DEFAULT 2,
    rg_track_gain_db        REAL,                      -- ReplayGain track gain
    rg_track_peak           REAL,                      -- ReplayGain track peak
    rg_album_gain_db        REAL,                      -- ReplayGain album gain
    rg_album_peak           REAL,                      -- ReplayGain album peak
    play_count              INTEGER NOT NULL DEFAULT 0,
    last_played_at          TEXT,
    integrity_verified_at   TEXT,
    added_at                TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at              TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX idx_tracks_album_order ON tracks (album_id, disc_number, track_number);
CREATE INDEX idx_tracks_xxh3 ON tracks (xxh3_hash);
CREATE INDEX idx_tracks_artist ON tracks (artist COLLATE NOCASE);

-- ============================================================================
-- 3. TAGS & ALBUM_TAGS (Géneros, Estilos, Etiquetas de usuario)
-- ============================================================================
CREATE TABLE tags (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    name    TEXT NOT NULL COLLATE NOCASE,
    kind    TEXT NOT NULL CHECK (kind IN ('genre', 'style', 'mood', 'custom')),
    UNIQUE (name, kind)
);

CREATE TABLE album_tags (
    album_id    TEXT NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
    tag_id      INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (album_id, tag_id)
);

CREATE INDEX idx_album_tags_tag_id ON album_tags (tag_id);

-- ============================================================================
-- 4. DOWNLOADS (Cola Soulseek + Reanudación + Máquina de estados Pipeline)
-- ============================================================================
CREATE TABLE downloads (
    id                  TEXT PRIMARY KEY NOT NULL, -- UUID v4
    batch_id            TEXT,                      -- Agrupa ficheros de una misma carpeta/álbum P2P
    soulseek_username   TEXT NOT NULL,
    remote_path         TEXT NOT NULL,
    staging_path        TEXT,                      -- Ruta local en /staging (.soulcrate.part durante descarga)
    total_bytes         INTEGER NOT NULL DEFAULT 0,
    downloaded_bytes    INTEGER NOT NULL DEFAULT 0,
    resume_offset_bytes INTEGER NOT NULL DEFAULT 0,
    status              TEXT NOT NULL CHECK (status IN (
                            'queued', 'connecting', 'downloading', 'paused',
                            'staging', 'splitting', 'matching', 'needs_review',
                            'converting', 'importing', 'completed', 'failed', 'cancelled'
                        )),
    priority            INTEGER NOT NULL DEFAULT 0,
    retry_count         INTEGER NOT NULL DEFAULT 0,
    max_retries         INTEGER NOT NULL DEFAULT 5,
    next_retry_at       TEXT,
    error_message       TEXT,
    conversion_profile  TEXT,                      -- NULL = sin transcodificación
    album_id            TEXT REFERENCES albums(id) ON DELETE SET NULL,
    created_at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (soulseek_username, remote_path)
);

CREATE INDEX idx_downloads_status_priority ON downloads (status, priority DESC, created_at ASC);
CREATE INDEX idx_downloads_batch ON downloads (batch_id) WHERE batch_id IS NOT NULL;

-- ============================================================================
-- 5. REVIEW_QUEUE (Candidatos Discogs cuando score < 0.85)
-- ============================================================================
CREATE TABLE review_queue (
    id                  TEXT PRIMARY KEY NOT NULL, -- UUID v4
    batch_id            TEXT NOT NULL UNIQUE,
    staging_dir         TEXT NOT NULL,
    detected_artist     TEXT,
    detected_album      TEXT,
    track_count         INTEGER NOT NULL,
    best_score          REAL NOT NULL,
    candidates_json     TEXT NOT NULL,             -- JSON con Top 5 candidatos + desglose
    status              TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected')),
    selected_release_id INTEGER,
    created_at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    resolved_at         TEXT
);

-- ============================================================================
-- 6. DISCOGS_CACHE (Caché local para respetar límite 60 req/min)
-- ============================================================================
CREATE TABLE discogs_cache (
    cache_key       TEXT PRIMARY KEY NOT NULL,
    payload_json    TEXT NOT NULL,
    etag            TEXT,
    fetched_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    expires_at      TEXT NOT NULL
);

CREATE INDEX idx_discogs_cache_expires ON discogs_cache (expires_at);

-- ============================================================================
-- 7. LIBRARY_FTS (Índice FTS5 para búsqueda instantánea en +50.000 pistas)
-- ============================================================================
CREATE VIRTUAL TABLE library_fts USING fts5(
    track_id UNINDEXED,
    album_id UNINDEXED,
    artist,
    album_artist,
    album_title,
    track_title,
    tags_text,
    year,
    format,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER trg_tracks_ai AFTER INSERT ON tracks BEGIN
    INSERT INTO library_fts (
        track_id, album_id, artist, album_artist, album_title, track_title, tags_text, year, format
    )
    SELECT
        NEW.id,
        NEW.album_id,
        NEW.artist,
        a.album_artist,
        a.title,
        NEW.title,
        COALESCE((
            SELECT group_concat(t.name, ' ')
            FROM album_tags at
            JOIN tags t ON t.id = at.tag_id
            WHERE at.album_id = NEW.album_id
        ), ''),
        COALESCE(CAST(a.year AS TEXT), ''),
        a.format
    FROM albums a
    WHERE a.id = NEW.album_id;
END;

CREATE TRIGGER trg_tracks_ad AFTER DELETE ON tracks BEGIN
    DELETE FROM library_fts WHERE track_id = OLD.id;
END;

CREATE TRIGGER trg_tracks_au AFTER UPDATE OF title, artist, album_id ON tracks BEGIN
    DELETE FROM library_fts WHERE track_id = OLD.id;
    INSERT INTO library_fts (
        track_id, album_id, artist, album_artist, album_title, track_title, tags_text, year, format
    )
    SELECT
        NEW.id,
        NEW.album_id,
        NEW.artist,
        a.album_artist,
        a.title,
        NEW.title,
        COALESCE((
            SELECT group_concat(t.name, ' ')
            FROM album_tags at
            JOIN tags t ON t.id = at.tag_id
            WHERE at.album_id = NEW.album_id
        ), ''),
        COALESCE(CAST(a.year AS TEXT), ''),
        a.format
    FROM albums a
    WHERE a.id = NEW.album_id;
END;

CREATE TRIGGER trg_albums_au AFTER UPDATE OF album_artist, title, year, format ON albums BEGIN
    DELETE FROM library_fts WHERE album_id = NEW.id;
    INSERT INTO library_fts (
        track_id, album_id, artist, album_artist, album_title, track_title, tags_text, year, format
    )
    SELECT
        tr.id,
        NEW.id,
        tr.artist,
        NEW.album_artist,
        NEW.title,
        tr.title,
        COALESCE((
            SELECT group_concat(t.name, ' ')
            FROM album_tags at
            JOIN tags t ON t.id = at.tag_id
            WHERE at.album_id = NEW.id
        ), ''),
        COALESCE(CAST(NEW.year AS TEXT), ''),
        NEW.format
    FROM tracks tr
    WHERE tr.album_id = NEW.id;
END;

CREATE TRIGGER trg_album_tags_ai AFTER INSERT ON album_tags BEGIN
    DELETE FROM library_fts WHERE album_id = NEW.album_id;
    INSERT INTO library_fts (
        track_id, album_id, artist, album_artist, album_title, track_title, tags_text, year, format
    )
    SELECT
        tr.id,
        a.id,
        tr.artist,
        a.album_artist,
        a.title,
        tr.title,
        COALESCE((
            SELECT group_concat(t.name, ' ')
            FROM album_tags at
            JOIN tags t ON t.id = at.tag_id
            WHERE at.album_id = a.id
        ), ''),
        COALESCE(CAST(a.year AS TEXT), ''),
        a.format
    FROM tracks tr
    JOIN albums a ON a.id = tr.album_id
    WHERE a.id = NEW.album_id;
END;

CREATE TRIGGER trg_album_tags_ad AFTER DELETE ON album_tags BEGIN
    DELETE FROM library_fts WHERE album_id = OLD.album_id;
    INSERT INTO library_fts (
        track_id, album_id, artist, album_artist, album_title, track_title, tags_text, year, format
    )
    SELECT
        tr.id,
        a.id,
        tr.artist,
        a.album_artist,
        a.title,
        tr.title,
        COALESCE((
            SELECT group_concat(t.name, ' ')
            FROM album_tags at
            JOIN tags t ON t.id = at.tag_id
            WHERE at.album_id = a.id
        ), ''),
        COALESCE(CAST(a.year AS TEXT), ''),
        a.format
    FROM tracks tr
    JOIN albums a ON a.id = tr.album_id
    WHERE a.id = OLD.album_id;
END;
