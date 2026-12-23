-- ============================================================================
-- Fase 4.2: permisos de escritura por raíz y retención de copias de seguridad
-- ============================================================================

ALTER TABLE library_roots
    ADD COLUMN write_enabled INTEGER NOT NULL DEFAULT 0 CHECK (write_enabled IN (0, 1));

INSERT OR IGNORE INTO app_settings (key, value)
VALUES ('mutation_backup_retention_days', '30');
