//! Reglas puras del audit profundo (lote E, spec §2.2).
//!
//! Catálogo revisado por las instrucciones del lote E (desviación del spec §3
//! documentada en el informe): R07 = duración real vs etiquetada; R09 =
//! mojibake/espacios basura en los valores leídos del fichero (fixer
//! `fixers::fix_text`); R10 = duplicados por clave normalizada (instantánea,
//! vive en `rules.rs`). La orquestación incremental/pausable está en
//! `TagAudit::run_deep` (`audit/mod.rs`).

use super::{RuleHit, fixers};
use soulcrate_core::{AuditSeverity, AuditTrackRow, EntityKind, TrackTagRecord};

/// R07: desviación máxima tolerada entre duración real y etiquetada (ms).
const DURATION_TOLERANCE_MS: i64 = 2000;

/// R07: duración desviada (warning, deep).
///
/// Compara la duración decodificada del fichero (`rec.metadata.duration_ms`)
/// con la almacenada en BD (`row.duration_ms`): flaggea si |Δ| > 2000 ms.
/// Solo si AMBAS existen: una duración de 0 significa "desconocida" (lofty no
/// pudo decodificarla o el escáner no la calculó) y no hay nada que comparar.
#[must_use]
pub fn r07_duration(row: &AuditTrackRow, rec: &TrackTagRecord) -> Vec<RuleHit> {
    if rec.metadata.duration_ms == 0 || row.duration_ms <= 0 {
        return Vec::new();
    }
    let file_ms = i64::try_from(rec.metadata.duration_ms).unwrap_or(i64::MAX);
    let delta = (file_ms - row.duration_ms).abs();
    if delta <= DURATION_TOLERANCE_MS {
        return Vec::new();
    }
    vec![RuleHit {
        rule_id: "R07",
        severity: AuditSeverity::Warning,
        entity_kind: EntityKind::Track,
        entity_id: row.id,
        observed: format!("{}:{}", row.id, file_ms),
        evidence: serde_json::json!({
            "db_ms": row.duration_ms,
            "file_ms": file_ms,
            "delta_ms": delta,
            "file_path": row.file_path,
        }),
    }]
}

/// R09: mojibake/espacios basura en los valores leídos del fichero (info, deep).
///
/// Recorre TODOS los extended tags (incluidos los campos que la BD no
/// almacena: GENRE, STYLE, LABEL, comentarios, etc.) y flaggea los valores
/// para los que `fixers::fix_text` propone una variante limpia (mojibake con
/// round-trip exacto, espacios iniciales/finales o dobles interiores). La
/// evidencia usa la clave de tag tal cual la lee `read_extended_tags`, que es
/// la misma que acepta `apply_tag_patch` (flujo de propuesta de `propose_fix`).
#[must_use]
pub fn r09_dirty_text(row: &AuditTrackRow, rec: &TrackTagRecord) -> Vec<RuleHit> {
    let mut hits = Vec::new();
    for (field, values) in &rec.extended_tags {
        for value in values {
            if fixers::fix_text(value).is_some() {
                hits.push(RuleHit {
                    rule_id: "R09",
                    severity: AuditSeverity::Info,
                    entity_kind: EntityKind::Track,
                    entity_id: row.id,
                    observed: format!("{}:{}:{}", row.id, field, value),
                    evidence: serde_json::json!({
                        "field": field,
                        "value": value,
                        "file_path": row.file_path,
                    }),
                });
            }
        }
    }
    hits
}

/// Todas las reglas deep sobre un fichero (R07 + R09), en orden de regla.
#[must_use]
pub fn deep_hits(row: &AuditTrackRow, rec: &TrackTagRecord) -> Vec<RuleHit> {
    let mut hits = r07_duration(row, rec);
    hits.extend(r09_dirty_text(row, rec));
    hits
}

#[cfg(test)]
mod tests {
    use super::{deep_hits, r07_duration, r09_dirty_text};
    use crate::audit::RuleHit;
    use soulcrate_core::{
        AudioFileMetadata, AudioFormat, AuditSeverity, AuditTrackRow, EntityKind, ReplayGainInfo,
        TrackTagRecord,
    };
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use uuid::Uuid;

    fn row(duration_ms: i64) -> AuditTrackRow {
        AuditTrackRow {
            id: Uuid::from_u128(7),
            album_id: Uuid::from_u128(1),
            disc_number: 1,
            track_number: 1,
            title: "Mysterons".to_string(),
            artist: "Portishead".to_string(),
            duration_ms,
            file_path: "/music/a/01 - Mysterons.flac".to_string(),
            file_size_bytes: 25_000_000,
            file_mtime_unix: 1_700_000_000,
        }
    }

    fn rec(duration_ms: u64, ext: &[(&str, &str)]) -> TrackTagRecord {
        let mut extended_tags: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (key, value) in ext {
            extended_tags.insert((*key).to_string(), vec![(*value).to_string()]);
        }
        TrackTagRecord {
            file_path: PathBuf::from("/music/a/01 - Mysterons.flac"),
            file_name: "01 - Mysterons.flac".to_string(),
            metadata: AudioFileMetadata {
                title: Some("Mysterons".to_string()),
                artist: Some("Portishead".to_string()),
                album_artist: Some("Portishead".to_string()),
                album: Some("Dummy".to_string()),
                year: Some(1994),
                track_number: Some(1),
                total_tracks: Some(11),
                disc_number: Some(1),
                total_discs: Some(1),
                genre: Some("Trip Hop".to_string()),
                style: None,
                label: None,
                catalog_number: None,
                country: None,
                discogs_release_id: None,
                discogs_format: None,
                duration_ms,
                sample_rate_hz: 44_100,
                bit_depth: Some(16),
                bitrate_kbps: None,
                channels: 2,
                format: AudioFormat::Flac,
                replay_gain: ReplayGainInfo::default(),
                has_cover_art: true,
            },
            extended_tags,
        }
    }

    #[test]
    fn r07_flags_deviation_over_two_seconds() {
        // Δ = +3000 ms → hit warning.
        let hits = r07_duration(&row(240_000), &rec(243_000, &[]));
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rule_id, "R07");
        assert_eq!(hits[0].severity, AuditSeverity::Warning);
        assert_eq!(hits[0].entity_kind, EntityKind::Track);
        assert_eq!(hits[0].entity_id, Uuid::from_u128(7));
        assert_eq!(
            hits[0].evidence.get("db_ms"),
            Some(&serde_json::json!(240_000))
        );
        assert_eq!(
            hits[0].evidence.get("file_ms"),
            Some(&serde_json::json!(243_000))
        );

        // Δ = -10_000 ms (fichero más corto que la BD) → hit.
        assert_eq!(r07_duration(&row(240_000), &rec(230_000, &[])).len(), 1);

        // Δ = 2000 ms exactos → dentro de la tolerancia, sin hit.
        assert_eq!(
            r07_duration(&row(240_000), &rec(242_000, &[])),
            [] as [RuleHit; 0]
        );
        assert_eq!(
            r07_duration(&row(240_000), &rec(240_000, &[])),
            [] as [RuleHit; 0]
        );
    }

    #[test]
    fn r07_skips_unknown_durations() {
        // Duración 0 = "no existe" (desconocida): solo flaggea si AMBAS existen.
        assert_eq!(
            r07_duration(&row(240_000), &rec(0, &[])),
            [] as [RuleHit; 0]
        );
        assert_eq!(
            r07_duration(&row(0), &rec(243_000, &[])),
            [] as [RuleHit; 0]
        );
    }

    #[test]
    fn r09_flags_mojibake_and_whitespace_in_file_values() {
        let record = rec(
            240_000,
            &[
                ("GENRE", "M\u{c3}\u{ba}sica"),   // mojibake de "Música"
                ("STYLE", "  Trip  Hop "),        // espacios basura
                ("ALBUM", "Dummy"),               // limpio
                ("COMMENT", "Comentario normal"), // limpio
            ],
        );
        let hits = r09_dirty_text(&row(240_000), &record);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|h| h.rule_id == "R09"));
        assert!(hits.iter().all(|h| h.severity == AuditSeverity::Info));
        assert!(hits.iter().all(|h| h.entity_kind == EntityKind::Track));
        let fields: Vec<&str> = hits
            .iter()
            .map(|h| {
                h.evidence
                    .get("field")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
            })
            .collect();
        assert_eq!(fields, vec!["GENRE", "STYLE"]);
        // La evidencia incluye la ruta y el valor observado (para el fixer).
        assert_eq!(
            hits[0].evidence.get("file_path"),
            Some(&serde_json::json!("/music/a/01 - Mysterons.flac"))
        );
    }

    #[test]
    fn r09_accepts_clean_values() {
        let record = rec(
            240_000,
            &[
                ("GENRE", "Trip Hop"),
                ("TITLE", "Mysterons"),
                ("ARTIST", "Portishead"),
            ],
        );
        assert_eq!(r09_dirty_text(&row(240_000), &record), [] as [RuleHit; 0]);
    }

    #[test]
    fn deep_hits_combines_duration_and_text_rules() {
        let record = rec(250_000, &[("GENRE", "M\u{c3}\u{ba}sica")]);
        let hits = deep_hits(&row(240_000), &record);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].rule_id, "R07");
        assert_eq!(hits[1].rule_id, "R09");
    }
}
