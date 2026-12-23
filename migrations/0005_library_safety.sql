-- ============================================================================
-- Fase 4.1: Seguridad de biblioteca — modo de escritura, planes y auditoría
-- ============================================================================

CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY NOT NULL,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

INSERT OR IGNORE INTO app_settings (key, value)
VALUES ('library_write_mode', 'read_only');

CREATE TABLE mutation_plans (
    id           TEXT PRIMARY KEY NOT NULL, -- UUID v4
    kind         TEXT NOT NULL,
    status       TEXT NOT NULL DEFAULT 'preview',
    description  TEXT,
    payload_json TEXT NOT NULL,
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    applied_at   TEXT,
    undone_at    TEXT
);

CREATE INDEX idx_mutation_plans_created ON mutation_plans (created_at DESC);
CREATE INDEX idx_mutation_plans_status ON mutation_plans (status, applied_at DESC);

CREATE TABLE mutation_files (
    plan_id         TEXT NOT NULL REFERENCES mutation_plans(id) ON DELETE CASCADE,
    position        INTEGER NOT NULL,
    path            TEXT NOT NULL,
    action          TEXT NOT NULL, -- edit | move | create
    before_hash     TEXT,
    before_size     INTEGER,
    before_mtime_ns INTEGER,
    backup_path     TEXT,
    after_path      TEXT,
    after_hash      TEXT,
    status          TEXT NOT NULL DEFAULT 'pending',
    PRIMARY KEY (plan_id, position)
);
