-- ============================================================================
-- Fase 3: Salud de biblioteca — carátula embebida por pista
-- ============================================================================

-- Permite distinguir «sin carátula en absoluto» de «carátula solo embebida»
-- sin abrir los archivos durante el informe de salud.
ALTER TABLE tracks ADD COLUMN has_cover_art INTEGER NOT NULL DEFAULT 0
    CHECK (has_cover_art IN (0, 1));
