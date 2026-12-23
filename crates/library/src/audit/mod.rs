//! Motor de auditoría de salud de tags (spec 2026-12-23).
//!
//! `run_instant` evalúa reglas puras sobre filas SQL (cero I/O de ficheros),
//! deduplica incidencias por huella xxh3 y resuelve las `open` stale cuya
//! huella ya no aparece en el run.

pub mod deep;
pub mod fixers;
pub mod rules;

use chrono::Utc;
use soulcrate_core::{
    AuditMode, AuditRun, AuditSeverity, CoreResult, EntityKind, IssueStatus, TagIssue,
    ports::AuditRepository,
};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

/// Reglas evaluadas por `run_instant` (dedup y stale-resolution por regla).
const INSTANT_RULES: [&str; 7] = ["R01", "R02", "R03", "R04", "R05", "R06", "R08"];

/// Hit crudo de una regla; el motor lo convierte en `TagIssue`.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleHit {
    pub rule_id: &'static str,
    pub severity: AuditSeverity,
    pub entity_kind: EntityKind,
    pub entity_id: Uuid,
    /// Valor observado que identifica la incidencia (entra en la huella).
    pub observed: String,
    pub evidence: serde_json::Value,
}

/// Huella determinista xxh3 de (regla, entidad, valor observado).
///
/// Dos runs sobre los mismos datos producen la misma huella → dedup
/// (spec §2.3). Si el valor observado cambia, la huella cambia y la
/// incidencia anterior se resuelve como stale.
#[must_use]
pub fn fingerprint(hit: &RuleHit) -> String {
    let canonical = format!(
        "{}|{}|{}|{}",
        hit.rule_id,
        hit.entity_kind.as_str(),
        hit.entity_id,
        hit.observed
    );
    format!("{:016x}", xxhash_rust::xxh3::xxh3_64(canonical.as_bytes()))
}

/// Motor de auditoría: reglas instantáneas + persistencia vía `AuditRepository`.
pub struct TagAudit {
    repo: Arc<dyn AuditRepository>,
}

impl TagAudit {
    #[must_use]
    pub fn new(repo: Arc<dyn AuditRepository>) -> Self {
        Self { repo }
    }

    /// Audit instantáneo: solo SQL sobre lo que el escáner ya almacenó
    /// (spec §2.2). Sin I/O al NAS.
    pub async fn run_instant(&self) -> CoreResult<AuditRun> {
        let mut run = AuditRun {
            id: Uuid::new_v4(),
            mode: AuditMode::Instant,
            started_at: Utc::now(),
            finished_at: None,
            cursor_json: None,
            files_read: 0,
            errors_json: "[]".to_string(),
            issues_found: 0,
        };
        self.repo.create_audit_run(&run).await?;

        let tracks = self.repo.audit_track_rows().await?;
        let albums = self.repo.audit_album_rows().await?;

        let mut hits: Vec<RuleHit> = Vec::new();
        hits.extend(rules::r01_missing_identity(&tracks));
        hits.extend(rules::r02_year_missing(&albums));
        hits.extend(rules::r03_cover_missing(&albums));
        hits.extend(rules::r04_numbering(&tracks));
        hits.extend(rules::r05_artist_mismatch(&tracks, &albums));
        hits.extend(rules::r06_duplicate_albums(&albums));
        hits.extend(rules::r08_whitespace_instant(&tracks, &albums));

        let mut new_count = 0i64;
        for hit in &hits {
            let issue = TagIssue {
                id: Uuid::new_v4(),
                fingerprint: fingerprint(hit),
                rule_id: hit.rule_id.to_string(),
                severity: hit.severity,
                entity_kind: hit.entity_kind,
                entity_id: hit.entity_id,
                evidence_json: hit.evidence.to_string(),
                status: IssueStatus::Open,
                ignore_reason: None,
                detected_at: Utc::now(),
                resolved_at: None,
            };
            if self.repo.upsert_issue(&issue).await? {
                new_count += 1;
            }
        }

        // Resolver stale: por regla, las open cuya huella ya no aparece en este run.
        for rule_id in INSTANT_RULES {
            let live: BTreeSet<String> = hits
                .iter()
                .filter(|h| h.rule_id == rule_id)
                .map(fingerprint)
                .collect();
            let stale: Vec<Uuid> = self
                .repo
                .open_fingerprints(rule_id)
                .await?
                .into_iter()
                .filter(|(_, fp)| !live.contains(fp))
                .map(|(id, _)| id)
                .collect();
            if !stale.is_empty() {
                self.repo.resolve_issues(&stale).await?;
            }
        }

        run.issues_found = new_count;
        run.finished_at = Some(Utc::now());
        self.repo.update_audit_run(&run).await?;
        Ok(run)
    }
}

#[cfg(test)]
mod tests {
    use super::{RuleHit, fingerprint};
    use soulcrate_core::{AuditSeverity, EntityKind};
    use uuid::Uuid;

    fn hit(observed: &str) -> RuleHit {
        RuleHit {
            rule_id: "R01",
            severity: AuditSeverity::Critical,
            entity_kind: EntityKind::Track,
            entity_id: Uuid::from_u128(42),
            observed: observed.to_string(),
            evidence: serde_json::json!({"field": "title"}),
        }
    }

    #[test]
    fn fingerprint_is_deterministic_and_discriminating() {
        let a = fingerprint(&hit("1:title"));
        let b = fingerprint(&hit("1:title"));
        let c = fingerprint(&hit("1:artist"));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 16);
        assert!(a.chars().all(|ch| ch.is_ascii_hexdigit()));
    }

    #[test]
    fn fingerprint_changes_with_entity_and_rule() {
        let mut h = hit("x");
        let base = fingerprint(&h);

        h.entity_id = Uuid::from_u128(43);
        assert_ne!(base, fingerprint(&h));

        h.entity_id = Uuid::from_u128(42);
        h.rule_id = "R08";
        assert_ne!(base, fingerprint(&h));

        h.rule_id = "R01";
        h.entity_kind = EntityKind::Album;
        assert_ne!(base, fingerprint(&h));
    }
}
