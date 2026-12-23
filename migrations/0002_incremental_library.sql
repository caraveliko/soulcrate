-- ============================================================================
-- Fase 1: Identidad estable de biblioteca, escaneo incremental y roots
-- ============================================================================

-- 1. TRACKS: marcar archivos ausentes sin borrar la fila
--    (preserva play_count, last_played_at, added_at e historial)
ALTER TABLE tracks ADD COLUMN missing_at TEXT;

CREATE INDEX idx_tracks_missing ON tracks (missing_at) WHERE missing_at IS NOT NULL;
CREATE INDEX idx_tracks_file_identity ON tracks (file_path, file_size_bytes, file_mtime_unix);

-- 2. ALBUMS: última vez visto por el scanner
ALTER TABLE albums ADD COLUMN last_scanned_at TEXT;

-- 3. LIBRARY_ROOTS: rutas configuradas de la biblioteca
CREATE TABLE library_roots (
    root_path       TEXT PRIMARY KEY NOT NULL,
    label           TEXT,
    scan_enabled    INTEGER NOT NULL DEFAULT 1 CHECK (scan_enabled IN (0, 1)),
    last_scanned_at TEXT,
    created_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

-- 4. SCAN_RUNS: historial observable de cada escaneo
CREATE TABLE scan_runs (
    id               TEXT PRIMARY KEY NOT NULL, -- UUID v4
    root_path        TEXT NOT NULL,
    started_at       TEXT NOT NULL,
    finished_at      TEXT,
    status           TEXT NOT NULL DEFAULT 'running'
                     CHECK (status IN ('running', 'completed', 'failed', 'cancelled')),
    scanned_files    INTEGER NOT NULL DEFAULT 0,
    unchanged_tracks INTEGER NOT NULL DEFAULT 0,
    indexed_tracks   INTEGER NOT NULL DEFAULT 0,
    missing_tracks   INTEGER NOT NULL DEFAULT 0,
    error_message    TEXT
);

CREATE INDEX idx_scan_runs_root_started ON scan_runs (root_path, started_at DESC);

-- 5. FTS5: mantener library_fts consistente con tracks.missing_at
CREATE TRIGGER trg_tracks_missing_on AFTER UPDATE OF missing_at ON tracks
WHEN NEW.missing_at IS NOT NULL AND OLD.missing_at IS NULL
BEGIN
    DELETE FROM library_fts WHERE track_id = NEW.id;
END;

CREATE TRIGGER trg_tracks_missing_off AFTER UPDATE OF missing_at ON tracks
WHEN NEW.missing_at IS NULL AND OLD.missing_at IS NOT NULL
BEGIN
    DELETE FROM library_fts WHERE track_id = NEW.id;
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
