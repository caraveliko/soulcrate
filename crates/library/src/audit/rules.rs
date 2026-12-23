//! Reglas puras del audit instantáneo (spec 2026-12-23 §3).
//!
//! Cada regla recibe filas SQL planas (`AuditTrackRow` / `AuditAlbumRow`) y
//! devuelve hits; sin I/O ni estado. Los stubs se sustituyen por la
//! implementación real en las tareas B2–B7.

use super::RuleHit;
use soulcrate_core::{AuditAlbumRow, AuditTrackRow};

/// R01: identidad ausente o placeholder (critical).
#[must_use]
pub fn r01_missing_identity(_tracks: &[AuditTrackRow]) -> Vec<RuleHit> {
    Vec::new()
}

/// R02: año ausente en el álbum (warning).
#[must_use]
pub fn r02_year_missing(_albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    Vec::new()
}

/// R03: carátula ausente en el álbum (warning).
#[must_use]
pub fn r03_cover_missing(_albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    Vec::new()
}

/// R04: numeración rota por (álbum, disco) (warning).
#[must_use]
pub fn r04_numbering(_tracks: &[AuditTrackRow]) -> Vec<RuleHit> {
    Vec::new()
}

/// R05: artista de pista incoherente con el álbum (warning).
#[must_use]
pub fn r05_artist_mismatch(_tracks: &[AuditTrackRow], _albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    Vec::new()
}

/// R06: álbumes duplicados por `normalized_key` (warning).
#[must_use]
pub fn r06_duplicate_albums(_albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    Vec::new()
}

/// R08 instant: espacios basura en campos almacenados en BD (info).
#[must_use]
pub fn r08_whitespace_instant(
    _tracks: &[AuditTrackRow],
    _albums: &[AuditAlbumRow],
) -> Vec<RuleHit> {
    Vec::new()
}
