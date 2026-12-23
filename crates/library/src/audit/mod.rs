//! Motor de auditoría de salud de tags (spec 2026-12-23).
//!
//! `run_instant` evalúa reglas puras sobre filas SQL (cero I/O de ficheros),
//! deduplica incidencias por huella xxh3 y resuelve las `open` stale cuya
//! huella ya no aparece en el run. `propose_fix` fusiona los fixers
//! mecánicos (lote C) con precedencia y `preview_fix` muestra el diff
//! resultante; ambos son de solo lectura. `apply_fix` (lote D) crea el plan
//! definitivo, lo aplica con verificación de re-lectura y resuelve las
//! incidencias solo si el informe no tiene errores.

pub mod deep;
pub mod fixers;
pub mod rules;

use crate::tag_editor::TagEditorService;
use chrono::Utc;
use soulcrate_core::{
    AuditMode, AuditRun, AuditSeverity, AuditTrackRow, BatchTagApplyReport, BatchTagPatch,
    BatchTagPreview, CoreError, CoreResult, EntityKind, IssueStatus, TagIssue,
    ports::AuditRepository,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// Reglas evaluadas por `run_instant` (dedup y stale-resolution por regla).
const INSTANT_RULES: [&str; 7] = ["R01", "R02", "R03", "R04", "R05", "R06", "R08"];

/// Prioridades de fusión (spec §4.3): gana el número menor. Texto
/// (mojibake + espacios, compuestos en `fixers::fix_text`) > numeración.
/// La identidad (Discogs, fase 2) usará prioridad 0 cuando exista.
const PRIO_TEXT: u8 = 1;
const PRIO_NUMBERING: u8 = 2;

/// Propuesta mecánica: (fichero, clave de tag, prioridad, valor propuesto).
type Proposal = (PathBuf, String, u8, String);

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

/// Motor de auditoría: reglas instantáneas + persistencia vía `AuditRepository`
/// + propuestas de corrección mecánica vía `TagEditorService`.
pub struct TagAudit {
    repo: Arc<dyn AuditRepository>,
    tag_editor: Arc<TagEditorService>,
}

impl TagAudit {
    #[must_use]
    pub fn new(repo: Arc<dyn AuditRepository>, tag_editor: Arc<TagEditorService>) -> Self {
        Self { repo, tag_editor }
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

    /// Genera una propuesta de corrección mecánica para las incidencias
    /// dadas (spec §4): todas deben existir y estar `open`. Fusiona los
    /// fixers con precedencia (spec §4.3) y persiste el resultado.
    ///
    /// Reglas con fixer en fase 1:
    /// - R08 (espacios): lee el fichero afectado y aplica `fixers::fix_text`.
    /// - R04 (numeración): desde el nombre de fichero, solo si el parseo es
    ///   inequívoco para TODAS las pistas del (álbum, disco).
    ///
    /// Sin fixer mecánico (se ignoran en la propuesta): R01/R02/R03/R05/R06
    /// — la identidad llega con Discogs en fase 2; el resto es edición
    /// manual. R07/R10 existen en el audit profundo (lote E): ver hueco en
    /// el `match`.
    pub async fn propose_fix(&self, issue_ids: &[Uuid]) -> CoreResult<Uuid> {
        if issue_ids.is_empty() {
            return Err(CoreError::InvalidInput(
                "selección de incidencias vacía".to_string(),
            ));
        }
        let issues = self.repo.get_issues(issue_ids).await?;
        if issues.len() != issue_ids.len() {
            return Err(CoreError::InvalidInput(
                "alguna incidencia seleccionada no existe".to_string(),
            ));
        }
        if let Some(issue) = issues.iter().find(|i| i.status != IssueStatus::Open) {
            return Err(CoreError::InvalidInput(format!(
                "la incidencia {} no está abierta (estado: {})",
                issue.id,
                issue.status.as_str()
            )));
        }

        let tracks = self.repo.audit_track_rows().await?;

        // Objetivos por regla: campos de texto a limpiar (R08) y grupos de
        // numeración (álbum, disco) con R04.
        let mut text_targets: BTreeMap<PathBuf, BTreeSet<&'static str>> = BTreeMap::new();
        let mut numbering_groups: BTreeSet<(Uuid, i64)> = BTreeSet::new();
        for issue in &issues {
            match issue.rule_id.as_str() {
                "R08" => collect_text_targets(issue, &tracks, &mut text_targets),
                "R04" => {
                    if let Some(group) = numbering_group(issue) {
                        numbering_groups.insert(group);
                    }
                }
                // Hueco documentado (lote E): R07 (mojibake profundo) se
                // fusionará aquí como texto con PRIO_TEXT usando su propia
                // evidencia, y R10 (nombre↔tag) no propondrá en fase 1
                // (spec §3: solo informativo). R01/R02/R03/R05/R06 no tienen
                // fixer mecánico en fase 1 (spec §4.1): la identidad llega
                // con Discogs en fase 2 y el resto es edición manual.
                _ => {}
            }
        }

        let mut proposals = self.text_proposals(&text_targets)?;
        proposals.extend(numbering_proposals(&numbering_groups, &tracks));

        let patches: Vec<(PathBuf, BTreeMap<String, String>)> =
            fixers::merge_proposals(proposals).into_iter().collect();
        let patches_json = serde_json::to_string(&patches)
            .map_err(|e| CoreError::Internal(format!("serializar propuesta: {e}")))?;
        let proposal_id = Uuid::new_v4();
        self.repo
            .save_proposal(proposal_id, issue_ids, &patches_json)
            .await?;
        Ok(proposal_id)
    }

    /// Preview de solo lectura de una propuesta: diff campo a campo por
    /// fichero. No exige write-mode ni toca los ficheros (para aplicar usa
    /// `apply_fix`). Cada fichero genera su propio plan de preview; el
    /// `plan_id` devuelto es el del primero (informativo — el plan
    /// definitivo se crea en el apply vía `plan_per_file_patches`).
    pub async fn preview_fix(&self, proposal_id: Uuid) -> CoreResult<BatchTagPreview> {
        let (_issue_ids, patches_json) = self.repo.load_proposal(proposal_id).await?;
        let patches: Vec<(PathBuf, BTreeMap<String, String>)> = serde_json::from_str(&patches_json)
            .map_err(|e| CoreError::Database(format!("propuesta inválida: {e}")))?;
        if patches.is_empty() {
            return Err(CoreError::InvalidInput(
                "la propuesta no contiene ninguna corrección aplicable".to_string(),
            ));
        }
        let mut items = Vec::new();
        let mut first_plan: Option<Uuid> = None;
        for (path, fields) in patches {
            let patch = BatchTagPatch {
                file_paths: vec![path],
                set_fields: fields,
                remove_fields: Vec::new(),
            };
            let preview = self.tag_editor.preview_patch(&patch).await?;
            if first_plan.is_none() {
                first_plan = Some(preview.plan_id);
            }
            items.extend(preview.items);
        }
        let file_count = i64::try_from(items.len()).unwrap_or(0);
        Ok(BatchTagPreview {
            plan_id: first_plan.unwrap_or(Uuid::nil()),
            file_count,
            items,
        })
    }

    /// Aplica una propuesta tras la revisión (flujo sagrado, spec §4.2):
    /// crea el plan definitivo por fichero, lo aplica con verificación de
    /// re-lectura (lote D2) y resuelve las incidencias de la propuesta SOLO
    /// si el informe no tiene errores. Requiere write-mode y permiso de
    /// escritura de la raíz; en caso contrario devuelve
    /// `CoreError::PolicyViolation` sin tocar nada. Los backups quedan en el
    /// directorio del host y el undo del lote sigue disponible.
    pub async fn apply_fix(&self, proposal_id: Uuid) -> CoreResult<BatchTagApplyReport> {
        let (issue_ids, patches_json) = self.repo.load_proposal(proposal_id).await?;
        let patches: Vec<(PathBuf, BTreeMap<String, String>)> = serde_json::from_str(&patches_json)
            .map_err(|e| CoreError::InvalidInput(format!("propuesta inválida: {e}")))?;
        if patches.is_empty() {
            return Err(CoreError::InvalidInput(
                "la propuesta no contiene ninguna corrección aplicable".to_string(),
            ));
        }
        let created = self
            .tag_editor
            .plan_per_file_patches("tag_health", "Corrección de salud de tags", &patches, None)
            .await?;
        let report = self.tag_editor.apply_patch(created.plan_id, None).await?;
        if report.errors.is_empty() {
            self.repo.resolve_issues(&issue_ids).await?;
        }
        Ok(report)
    }

    /// Lee los ficheros objetivo (una sola inspección) y propone el valor
    /// limpio de `fixers::fix_text` por campo; los ficheros ausentes o sin
    /// el campo, y los valores ya limpios, se omiten.
    fn text_proposals(
        &self,
        targets: &BTreeMap<PathBuf, BTreeSet<&'static str>>,
    ) -> CoreResult<Vec<Proposal>> {
        if targets.is_empty() {
            return Ok(Vec::new());
        }
        let paths: Vec<PathBuf> = targets.keys().cloned().collect();
        let inspection = self.tag_editor.inspect_files(&paths)?;
        let mut out = Vec::new();
        for rec in &inspection.files {
            let Some(keys) = targets.get(&rec.file_path) else {
                continue;
            };
            for key in keys {
                let Some(value) = rec.extended_tags.get(*key).map(|v| v.join("; ")) else {
                    continue;
                };
                if let Some(clean) = fixers::fix_text(&value) {
                    out.push((rec.file_path.clone(), (*key).to_string(), PRIO_TEXT, clean));
                }
            }
        }
        Ok(out)
    }
}

/// Mapa del campo de evidencia R08 (columna de BD) a la clave de tag que
/// entiende el editor (`read_extended_tags` / `apply_tag_patch`).
fn r08_tag_key(kind: EntityKind, field: Option<&str>) -> Option<&'static str> {
    match (kind, field) {
        (EntityKind::Track, Some("title")) => Some("TITLE"),
        (EntityKind::Track, Some("artist")) => Some("ARTIST"),
        // R08 de álbum: el campo vive repetido en los tags de cada pista.
        (EntityKind::Album, Some("title")) => Some("ALBUM"),
        (EntityKind::Album, Some("album_artist")) => Some("ALBUMARTIST"),
        _ => None,
    }
}

/// R08 → ficheros a inspeccionar y claves de tag a limpiar. Incidencia de
/// pista: su fichero; de álbum: todos los ficheros del álbum (decisión de
/// implementación: ALBUM/ALBUMARTIST se corrigen en cada pista).
fn collect_text_targets(
    issue: &TagIssue,
    tracks: &[AuditTrackRow],
    targets: &mut BTreeMap<PathBuf, BTreeSet<&'static str>>,
) {
    let Ok(evidence) = serde_json::from_str::<serde_json::Value>(&issue.evidence_json) else {
        return;
    };
    let field = evidence.get("field").and_then(serde_json::Value::as_str);
    let Some(tag_key) = r08_tag_key(issue.entity_kind, field) else {
        return;
    };
    for t in tracks.iter().filter(|t| match issue.entity_kind {
        EntityKind::Track => t.id == issue.entity_id,
        EntityKind::Album => t.album_id == issue.entity_id,
    }) {
        targets
            .entry(PathBuf::from(&t.file_path))
            .or_default()
            .insert(tag_key);
    }
}

/// (álbum, disco) de una incidencia R04 a partir de su evidencia.
fn numbering_group(issue: &TagIssue) -> Option<(Uuid, i64)> {
    if issue.entity_kind != EntityKind::Album {
        return None;
    }
    let evidence = serde_json::from_str::<serde_json::Value>(&issue.evidence_json).ok()?;
    let disc = evidence.get("disc").and_then(serde_json::Value::as_i64)?;
    Some((issue.entity_id, disc))
}

/// Propuestas de numeración (R04, plan C2): para cada grupo (álbum, disco),
/// parsear TODOS los nombres de fichero; solo proponer si todos parsean y
/// el conjunto es exactamente 1..N (N = nº de pistas del grupo). En
/// cualquier otro caso el grupo es ambiguo y no se propone nada. Se omite
/// la pista cuyo `track_number` en BD ya coincide con el parseado.
fn numbering_proposals(groups: &BTreeSet<(Uuid, i64)>, tracks: &[AuditTrackRow]) -> Vec<Proposal> {
    let mut out = Vec::new();
    for &(album_id, disc) in groups {
        let group: Vec<&AuditTrackRow> = tracks
            .iter()
            .filter(|t| t.album_id == album_id && i64::from(t.disc_number) == disc)
            .collect();
        let Some(count) = u32::try_from(group.len()).ok().filter(|n| *n >= 2) else {
            continue;
        };
        let Some(parsed) = group
            .iter()
            .map(|t| {
                Path::new(&t.file_path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(fixers::parse_track_number)
            })
            .collect::<Option<Vec<u32>>>()
        else {
            continue; // algún nombre no parsea → ambiguo
        };
        let mut sorted = parsed.clone();
        sorted.sort_unstable();
        let expected: Vec<u32> = (1..=count).collect();
        if sorted != expected {
            continue; // el conjunto no es exactamente 1..N → ambiguo
        }
        for (t, num) in group.iter().zip(parsed) {
            if i64::from(t.track_number) == i64::from(num) {
                continue; // ya coincide con lo propuesto
            }
            out.push((
                PathBuf::from(&t.file_path),
                "TRACKNUMBER".to_string(),
                PRIO_NUMBERING,
                num.to_string(),
            ));
        }
    }
    out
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
