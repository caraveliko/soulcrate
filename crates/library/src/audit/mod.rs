//! Motor de auditoría de salud de tags (spec 2026-12-23).
//!
//! `run_instant` evalúa reglas puras sobre filas SQL (cero I/O de ficheros),
//! deduplica incidencias por huella xxh3 y resuelve las `open` stale cuya
//! huella ya no aparece en el run. `run_deep` (lote E) lee los ficheros por
//! lotes ordenados por id: incremental, pausable con `CancellationToken`,
//! reanudable desde el cursor persistido en `audit_runs.cursor_json` y con
//! errores por fichero coleccionados (nunca abortan). `propose_fix` fusiona
//! los fixers mecánicos (lote C) con precedencia y `preview_fix` muestra el
//! diff resultante; ambos son de solo lectura. `apply_fix` (lote D) crea el
//! plan definitivo, lo aplica con verificación de re-lectura y resuelve las
//! incidencias solo si el informe no tiene errores.

pub mod deep;
pub mod fixers;
pub mod rules;

use crate::tag_editor::TagEditorService;
use chrono::Utc;
use soulcrate_core::{
    AppEvent, AuditDeepCursor, AuditIssueFilter, AuditMode, AuditRun, AuditSeverity, AuditTrackRow,
    BatchTagApplyReport, BatchTagPatch, BatchTagPreview, CoreError, CoreResult, EntityKind,
    EventBus, IssueStatus, MetadataStore, TagIssue, TrackTagRecord, ports::AuditRepository,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Reglas evaluadas por `run_instant` (dedup y stale-resolution por regla).
const INSTANT_RULES: [&str; 8] = ["R01", "R02", "R03", "R04", "R05", "R06", "R08", "R10"];

/// Reglas evaluadas por `run_deep` (stale-resolution al completar el run).
const DEEP_RULES: [&str; 2] = ["R07", "R09"];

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

/// Convierte un hit crudo en incidencia persistible (dedup por huella).
fn issue_from_hit(hit: &RuleHit) -> TagIssue {
    TagIssue {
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
    }
}

/// Sincroniza los contadores del run con el estado (`files_read`,
/// `issues_found`, `errors_json`).
fn sync_run_counters(run: &mut AuditRun, st: &DeepState) -> CoreResult<()> {
    run.files_read = i64::try_from(st.processed_run).unwrap_or(i64::MAX);
    run.issues_found = st.new_issues;
    run.errors_json = serde_json::to_string(&st.errors)
        .map_err(|e| CoreError::Internal(format!("serializar errores del audit: {e}")))?;
    Ok(())
}

/// JSON del cursor parcial para `audit_runs.cursor_json`. `None` si aún no se
/// procesó ninguna pista (no hay nada que reanudar).
fn deep_cursor_json(run_id: Uuid, st: &DeepState) -> CoreResult<Option<String>> {
    let Some(last_track_id) = st.last_track_id else {
        return Ok(None);
    };
    let cursor = AuditDeepCursor {
        run_id,
        last_track_id,
        processed: st.processed_chain,
        errors: st.errors.clone(),
    };
    serde_json::to_string(&cursor)
        .map(Some)
        .map_err(|e| CoreError::Internal(format!("serializar cursor del audit: {e}")))
}

/// Estado mutable de un run profundo: cursor, contadores y hits del run.
#[derive(Default)]
struct DeepState {
    /// Última pista procesada (cursor de paginación por `id`).
    last_track_id: Option<Uuid>,
    /// Pistas procesadas en ESTE run (→ `AuditRun.files_read`).
    processed_run: u64,
    /// Pistas procesadas acumulativas de la cadena pausa/reanudación
    /// (→ `AuditProgress.processed` y `AuditDeepCursor.processed`).
    processed_chain: u64,
    /// Errores por fichero acumulativos de la cadena (→ `errors_json`).
    errors: Vec<String>,
    /// Incidencias nuevas de este run (→ `AuditRun.issues_found`).
    new_issues: i64,
    /// Hits de este run: huellas vivas para la stale-resolution.
    hits: Vec<RuleHit>,
    /// Pistas leídas con éxito en este run: universo de la stale-resolution
    /// (las ilegibles conservan sus incidencias previas).
    scanned: BTreeSet<Uuid>,
    /// El run terminó por cancelación (pausa) en vez de completar el recorrido.
    paused: bool,
}

/// Motor de auditoría: reglas instantáneas + profundas, persistencia vía
/// `AuditRepository`, propuestas de corrección mecánica vía
/// `TagEditorService`, lectura de ficheros vía `MetadataStore` y progreso vía
/// `EventBus`.
pub struct TagAudit {
    repo: Arc<dyn AuditRepository>,
    tag_editor: Arc<TagEditorService>,
    metadata: Arc<dyn MetadataStore>,
    events: Arc<EventBus>,
}

impl TagAudit {
    #[must_use]
    pub fn new(
        repo: Arc<dyn AuditRepository>,
        tag_editor: Arc<TagEditorService>,
        metadata: Arc<dyn MetadataStore>,
        events: Arc<EventBus>,
    ) -> Self {
        Self {
            repo,
            tag_editor,
            metadata,
            events,
        }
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
        hits.extend(rules::r10_duplicate_album_keys(&albums));

        let mut new_count = 0i64;
        for hit in &hits {
            if self.repo.upsert_issue(&issue_from_hit(hit)).await? {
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

    /// Audit profundo (spec §2.2): lee los ficheros y aplica las reglas deep
    /// (`deep::deep_hits`: R07 duración, R09 mojibake/espacios).
    ///
    /// - **Incremental:** lotes de `batch_size` pistas ordenadas por `id`, con
    ///   filtro opcional por raíz (la propia o descendientes).
    /// - **Pausable:** chequea `cancel` entre lotes Y entre ficheros del lote;
    ///   al cancelar persiste el cursor parcial y cierra el run (pausar no es
    ///   un error).
    /// - **Reanudable:** con `cursor` `None` lee `latest_deep_cursor()`; la
    ///   reanudación crea un run NUEVO que continúa la cadena (`processed` y
    ///   `errors` acumulativos). Un cursor ilegible (p. ej. de una versión
    ///   anterior) se ignora con un warn y se empieza de cero.
    /// - **Tolerante a errores:** los errores por fichero se coleccionan en
    ///   `errors_json` y nunca abortan el run (spec §6); el cursor avanza
    ///   también tras un fichero ilegible para no atascar la reanudación.
    ///
    /// Emite `AppEvent::AuditProgress` al final de cada lote, en la pausa y al
    /// terminar. Al completar limpia el cursor (el siguiente run profundo
    /// empieza una pasada completa nueva) y resuelve las incidencias deep
    /// stale sobre el universo de pistas leídas en este run.
    pub async fn run_deep(
        &self,
        root_path: Option<&str>,
        cursor: Option<AuditDeepCursor>,
        cancel: CancellationToken,
        batch_size: u32,
    ) -> CoreResult<AuditRun> {
        let batch_size = batch_size.max(1);
        let resume = match cursor {
            Some(c) => Some(c),
            None => self.resume_cursor().await?,
        };
        let mut st = DeepState::default();
        if let Some(resume) = resume {
            st.last_track_id = Some(resume.last_track_id);
            st.processed_chain = resume.processed;
            st.errors = resume.errors;
        }

        let mut run = AuditRun {
            id: Uuid::new_v4(),
            mode: AuditMode::Deep,
            started_at: Utc::now(),
            finished_at: None,
            cursor_json: None,
            files_read: 0,
            errors_json: "[]".to_string(),
            issues_found: 0,
        };
        self.repo.create_audit_run(&run).await?;
        let total = self.repo.count_audit_track_rows(root_path).await?.max(0);

        let page_len = usize::try_from(batch_size).unwrap_or(usize::MAX);
        loop {
            if cancel.is_cancelled() {
                st.paused = true;
                break;
            }
            let page = self
                .repo
                .audit_track_rows_page(root_path, st.last_track_id, batch_size)
                .await?;
            if page.is_empty() {
                break;
            }
            self.scan_page(&page, &cancel, &mut st).await?;
            self.persist_deep_progress(&mut run, &st, total).await?;
            if st.paused || page.len() < page_len {
                break;
            }
        }

        self.finish_deep(&mut run, &st, total).await?;
        Ok(run)
    }

    /// Cursor de reanudación desde el repositorio (último run deep pausado
    /// con cursor). El JSON inválido se ignora con un warn (se empieza de cero).
    async fn resume_cursor(&self) -> CoreResult<Option<AuditDeepCursor>> {
        let Some(json) = self.repo.latest_deep_cursor().await? else {
            return Ok(None);
        };
        match serde_json::from_str::<AuditDeepCursor>(&json) {
            Ok(cursor) => Ok(Some(cursor)),
            Err(e) => {
                tracing::warn!("cursor de audit profundo ilegible, se empieza de cero: {e}");
                Ok(None)
            }
        }
    }

    /// Procesa un lote: lectura por fichero + reglas deep + upsert con dedup
    /// por huella. Chequea `cancel` entre ficheros (pausa a mitad de lote).
    async fn scan_page(
        &self,
        page: &[AuditTrackRow],
        cancel: &CancellationToken,
        st: &mut DeepState,
    ) -> CoreResult<()> {
        for row in page {
            if cancel.is_cancelled() {
                st.paused = true;
                return Ok(());
            }
            match self.read_file_record(row) {
                Ok(rec) => {
                    st.scanned.insert(row.id);
                    let hits = deep::deep_hits(row, &rec);
                    for hit in &hits {
                        if self.repo.upsert_issue(&issue_from_hit(hit)).await? {
                            st.new_issues += 1;
                        }
                    }
                    st.hits.extend(hits);
                }
                Err(e) => {
                    st.errors.push(format!("{}: {e}", row.file_path));
                }
            }
            st.last_track_id = Some(row.id);
            st.processed_run += 1;
            st.processed_chain += 1;
        }
        Ok(())
    }

    /// Lee un fichero como `TrackTagRecord` (metadatos + extended tags), la
    /// misma forma que usa `TagEditorService::inspect_files` por fichero.
    fn read_file_record(&self, row: &AuditTrackRow) -> CoreResult<TrackTagRecord> {
        let path = Path::new(&row.file_path);
        let metadata = self.metadata.read_track_metadata(path)?;
        let extended_tags = self.metadata.read_extended_tags(path)?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        Ok(TrackTagRecord {
            file_path: path.to_path_buf(),
            file_name,
            metadata,
            extended_tags,
        })
    }

    /// Persiste el estado parcial del run (contadores, errores, cursor) y
    /// emite el evento de progreso. Se llama al final de cada lote.
    async fn persist_deep_progress(
        &self,
        run: &mut AuditRun,
        st: &DeepState,
        total: i64,
    ) -> CoreResult<()> {
        sync_run_counters(run, st)?;
        run.cursor_json = deep_cursor_json(run.id, st)?;
        self.repo.update_audit_run(run).await?;
        self.publish_progress(run.id, st, total);
        Ok(())
    }

    /// Cierra el run: en pausa persiste el cursor parcial; al completar limpia
    /// el cursor y resuelve las incidencias deep stale. Siempre marca
    /// `finished_at` y emite el evento final.
    async fn finish_deep(&self, run: &mut AuditRun, st: &DeepState, total: i64) -> CoreResult<()> {
        if st.paused {
            sync_run_counters(run, st)?;
            run.cursor_json = deep_cursor_json(run.id, st)?;
        } else {
            self.resolve_deep_stale(st).await?;
            sync_run_counters(run, st)?;
            // Completado: el cursor se limpia para que el siguiente run
            // profundo empiece una pasada completa nueva.
            run.cursor_json = None;
        }
        run.finished_at = Some(Utc::now());
        self.repo.update_audit_run(run).await?;
        self.publish_progress(run.id, st, total);
        Ok(())
    }

    /// Stale-resolution deep (solo con el run completado): de las incidencias
    /// `open` de cada regla deep, resuelve las cuya entidad fue leída en ESTE
    /// run y cuya huella ya no aparece entre los hits. Restringir el universo
    /// a `st.scanned` hace seguros los runs parciales por raíz y las
    /// reanudaciones a mitad de cadena; los ficheros ilegibles tampoco pierden
    /// sus incidencias.
    async fn resolve_deep_stale(&self, st: &DeepState) -> CoreResult<()> {
        for rule_id in DEEP_RULES {
            let live: BTreeSet<String> = st
                .hits
                .iter()
                .filter(|h| h.rule_id == rule_id)
                .map(fingerprint)
                .collect();
            let open = self.repo.open_fingerprints(rule_id).await?;
            if open.is_empty() {
                continue;
            }
            let ids: Vec<Uuid> = open.iter().map(|(id, _)| *id).collect();
            let stale: Vec<Uuid> = self
                .repo
                .get_issues(&ids)
                .await?
                .into_iter()
                .filter(|i| st.scanned.contains(&i.entity_id) && !live.contains(&i.fingerprint))
                .map(|i| i.id)
                .collect();
            if !stale.is_empty() {
                self.repo.resolve_issues(&stale).await?;
            }
        }
        Ok(())
    }

    /// Emite `AuditProgress` (best-effort: el bus descarta sin suscriptores).
    fn publish_progress(&self, run_id: Uuid, st: &DeepState, total: i64) {
        self.events.publish(AppEvent::AuditProgress {
            run_id,
            processed: usize::try_from(st.processed_chain).unwrap_or(usize::MAX),
            total: usize::try_from(total).unwrap_or(usize::MAX),
            issues_found: usize::try_from(st.new_issues.max(0)).unwrap_or(usize::MAX),
        });
    }

    /// Listado de incidencias para la UI (lote F).
    pub async fn list_issues(&self, filter: &AuditIssueFilter) -> CoreResult<Vec<TagIssue>> {
        self.repo.list_issues(filter).await
    }

    /// Cambio manual de estado (ignorar/resolver) para la UI (lote F).
    pub async fn set_issue_status(
        &self,
        id: Uuid,
        status: IssueStatus,
        reason: Option<&str>,
    ) -> CoreResult<()> {
        self.repo.set_issue_status(id, status, reason).await
    }

    /// Genera una propuesta de corrección mecánica para las incidencias
    /// dadas (spec §4): todas deben existir y estar `open`. Fusiona los
    /// fixers con precedencia (spec §4.3) y persiste el resultado.
    ///
    /// Reglas con fixer en fase 1:
    /// - R08 (espacios instantáneos): lee el fichero afectado y aplica
    ///   `fixers::fix_text` al campo de la evidencia.
    /// - R09 (mojibake/espacios profundos, lote E): igual que R08, con la
    ///   clave de tag ya resuelta en la evidencia (campos que la BD no
    ///   almacena incluidos).
    /// - R04 (numeración): desde el nombre de fichero, solo si el parseo es
    ///   inequívoco para TODAS las pistas del (álbum, disco).
    ///
    /// Sin fixer mecánico (se ignoran en la propuesta): R01/R02/R03/R05/R06
    /// — la identidad llega con Discogs en fase 2; el resto es edición
    /// manual. R07 (duración real vs etiquetada) y R10 (álbumes duplicados
    /// por clave normalizada) SOLO INFORMAN: ver ramas documentadas del
    /// `match`.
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

        // Objetivos por regla: campos de texto a limpiar (R08/R09) y grupos de
        // numeración (álbum, disco) con R04. Las claves de tag son dinámicas
        // (String) porque R09 cubre cualquier campo de `extended_tags`.
        let mut text_targets: BTreeMap<PathBuf, BTreeSet<String>> = BTreeMap::new();
        let mut numbering_groups: BTreeSet<(Uuid, i64)> = BTreeSet::new();
        for issue in &issues {
            match issue.rule_id.as_str() {
                "R08" => collect_text_targets(issue, &tracks, &mut text_targets),
                "R09" => collect_r09_targets(issue, &mut text_targets),
                "R04" => {
                    if let Some(group) = numbering_group(issue) {
                        numbering_groups.insert(group);
                    }
                }
                // R07 (duración real vs etiquetada) SOLO INFORMA: la duración
                // no es un tag parcheable aquí (la manda el audio real;
                // corregirla pasa por re-escanear o retag manual con fuente).
                // R10 (álbumes duplicados por clave normalizada) SOLO INFORMA
                // (spec §3): la fusión/descarte de duplicados es decisión
                // humana (ediciones, formatos, carátulas).
                // R01/R02/R03/R05/R06 no tienen fixer mecánico en fase 1
                // (spec §4.1): la identidad llega con Discogs en fase 2 y el
                // resto es edición manual.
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
        targets: &BTreeMap<PathBuf, BTreeSet<String>>,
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
                let Some(value) = rec.extended_tags.get(key).map(|v| v.join("; ")) else {
                    continue;
                };
                if let Some(clean) = fixers::fix_text(&value) {
                    out.push((rec.file_path.clone(), key.clone(), PRIO_TEXT, clean));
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
    targets: &mut BTreeMap<PathBuf, BTreeSet<String>>,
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
            .insert(tag_key.to_string());
    }
}

/// R09 (lote E) → fichero y clave de tag directamente desde la evidencia:
/// la regla ya leyó el fichero y guardó `{field, value, file_path}` con la
/// clave tal cual la devuelve `read_extended_tags` (la misma que acepta
/// `apply_tag_patch`), sin necesidad del mapa `r08_tag_key` ni de filas de BD.
fn collect_r09_targets(issue: &TagIssue, targets: &mut BTreeMap<PathBuf, BTreeSet<String>>) {
    let Ok(evidence) = serde_json::from_str::<serde_json::Value>(&issue.evidence_json) else {
        return;
    };
    let (Some(field), Some(file_path)) = (
        evidence.get("field").and_then(serde_json::Value::as_str),
        evidence
            .get("file_path")
            .and_then(serde_json::Value::as_str),
    ) else {
        return;
    };
    targets
        .entry(PathBuf::from(file_path))
        .or_default()
        .insert(field.to_string());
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
