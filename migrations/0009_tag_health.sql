-- ============================================================================
-- Salud de tags (spec 2026-12-23): incidencias, propuestas de corrección y runs
-- ============================================================================
CREATE TABLE tag_issues (
    id            TEXT PRIMARY KEY NOT NULL,           -- UUID v4
    fingerprint   TEXT NOT NULL UNIQUE,                -- hash(regla + entidad + valor observado)
    rule_id       TEXT NOT NULL,
    severity      TEXT NOT NULL CHECK (severity IN ('critical','warning','info')),
    entity_kind   TEXT NOT NULL CHECK (entity_kind IN ('track','album')),
    entity_id     TEXT NOT NULL,                       -- tracks.id o albums.id
    evidence_json TEXT NOT NULL,                       -- valor observado + contexto para la UI
    status        TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','ignored','resolved')),
    ignore_reason TEXT,
    detected_at   TEXT NOT NULL,
    resolved_at   TEXT
);
CREATE INDEX idx_tag_issues_status_severity ON tag_issues(status, severity);
CREATE INDEX idx_tag_issues_entity ON tag_issues(entity_kind, entity_id);

-- Refinamiento de planificación (23-dic-2026): el flujo propose_fix → preview_fix
-- → apply_fix necesita persistir la propuesta entre comandos Tauri.
CREATE TABLE tag_proposals (
    id             TEXT PRIMARY KEY NOT NULL,
    created_at     TEXT NOT NULL,
    issue_ids_json TEXT NOT NULL,                      -- incidencias que la originan
    patches_json   TEXT NOT NULL                       -- [(file_path, {field: value})] fusionado
);

CREATE TABLE audit_runs (
    id           TEXT PRIMARY KEY NOT NULL,
    mode         TEXT NOT NULL CHECK (mode IN ('instant','deep')),
    started_at   TEXT NOT NULL,
    finished_at  TEXT,
    cursor_json  TEXT,                                 -- reanudación del modo profundo
    files_read   INTEGER NOT NULL DEFAULT 0,
    errors_json  TEXT NOT NULL DEFAULT '[]',           -- errores por fichero, nunca abortan el run
    issues_found INTEGER NOT NULL DEFAULT 0
);
