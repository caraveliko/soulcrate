# Plan de implementación: Salud de tags — núcleo (fase 1, lotes A–E)

> **Para Hermes:** ejecutar con OpenCode (`hermes-opencode`) según la skill `soulcrate-dev`, un lote por sesión, en la Pi (`~/proyectos/soulcrate`). PROHIBIDO Web Search / web fetch / herramientas externas o interactivas. Una sola instancia a la vez (Pi sin swap, ~7.7 GiB RAM). El shell Tauri + UI Svelte (lote F) se planifica y ejecuta DESPUÉS, en el PC C0nr4D, cuando el núcleo esté verde.

**Goal:** motor de auditoría de tags (instantáneo + profundo), fixers mecánicos y verificación de re-lectura con restauración automática, 100% headless y testable en la Pi.

**Architecture:** módulo `audit` en el crate `library` con reglas puras sobre filas SQLite; persistencia vía trait `AuditRepository` implementado en `db`; fixers que producen parches por fichero; el flujo de escritura reutiliza `TagEditorService` + `MutationManager` existentes (preview → apply → backup → undo). La verificación de re-lectura se añade dentro de `apply_plan`.

**Tech Stack:** Rust edition 2024, sqlx 0.8 (SQLite WAL), async-trait, tokio + tokio-util (CancellationToken), xxhash-rust (xxh3), regex, serde_json, lofty (vía MetadataStore), chrono, uuid.

**Spec aprobado:** `docs/specs/2026-12-23-tag-health-audit-design.md` (commit a8c1dcd + refinamiento tag_proposals).

---

## Protocolo de ejecución (cada lote)

```bash
source ~/local-deps/env.sh   # OBLIGATORIO antes de cualquier cargo en la Pi
cd ~/proyectos/soulcrate
```

Puertas al final de cada lote (las tres deben pasar antes del commit final del lote):

```bash
cargo fmt --all
cargo clippy -p soulcrate-core -p soulcrate-db -p soulcrate-library --all-targets -- -D warnings
cargo test -p soulcrate-core -p soulcrate-db -p soulcrate-library
```

Reglas duras:
- Lints workspace: `unsafe_code = forbid`, `unwrap_used`/`expect_used` = deny, clippy pedantic. **Tests nuevos sin `unwrap`/`expect`**: usar `#[tokio::test] async fn x() -> Result<(), Box<dyn std::error::Error>>` con `?`.
- No debilitar ni borrar tests existentes. No tocar crates fuera de core/db/library en estos lotes.
- Commit por tarea (mensajes `feat(audit): ...` / `test(audit): ...`). Identidad git ya configurada repo-local.
- Si un enfoque falla 2 veces seguidas: parar, leer el error completo, cambiar de enfoque. No reintentar a ciegas.

## Interfaces verificadas (no reinventar)

- `SqliteDb::connect_in_memory()` ejecuta TODAS las migraciones (`crates/db/src/pool.rs:48-68`); `.pool()` es público (`:85`).
- Migraciones: `sqlx::migrate!("../../migrations")` — añadir `0009_*.sql` basta.
- Helpers de repositorio `pub(super)` en `crates/db/src/repository/helpers.rs`: `db_err`, `fmt_dt(DateTime<Utc>) -> String`, `parse_uuid(&str) -> CoreResult<Uuid>`.
- `LibraryRepository::upsert_album(&Album, &[Track], &[Tag])` para sembrar datos en tests.
- `TagEditorService::new(Arc<dyn MetadataStore>, Arc<MutationManager>)`; `preview_patch(&BatchTagPatch) -> CoreResult<BatchTagPreview>`; `plan_per_file_patches(kind: &str, description: &str, patches: &[(PathBuf, BTreeMap<String,String>)], cover: Option<(&[u8],&str)>) -> CoreResult<MutationPlanCreated>`; `apply_patch(plan_id: Uuid, scanner: Option<&LibraryScanner>) -> CoreResult<BatchTagApplyReport>`.
- `MutationManager::new(metadata, db, backup_dir)`; `set_write_mode(LibraryWriteMode::ApprovalRequired)`; `apply_plan(plan_id, scanner)` llama `ensure_writable()` (→ `CoreError::PolicyViolation` sin permiso); `undo_plan(plan_id, scanner) -> CoreResult<MutationUndoReport>` restaura desde backups.
- `MetadataStore` (7 métodos, `crates/core/src/ports.rs:106-120`): `read_track_metadata`, `write_track_metadata`, `embed_cover_art`, `read_extended_tags`, `apply_tag_patch`, `read_cover_art`, `remove_cover_art`.
- Valor de un campo en preview/verificación: `record.extended_tags.get(field).map(|v| v.join("; "))` (`tag_editor.rs:233`).
- `MutationFileRecord { plan_id, position, path, action, before_hash, before_size, before_mtime_ns, backup_path, after_path, after_hash, status }` (`core/models/mutations.rs:87-99`).
- `EventBus::publish(AppEvent)` (`core/events.rs:19`).
- Fixtures reales: `fixtures/sample.flac`, `sample.mp3`, `sample.m4a`, `cover.png`. Patrón de helpers de test: `crates/library/tests/library_integration.rs` (`copy_fixture`, `unlocked_mutations`, `register_root`) — copiar ese patrón a los tests nuevos.
- `AudioFileMetadata` (`core/models/library.rs:784+`): title/artist/album_artist/album/genre/style/label `Option<String>`, year `Option<i32>`, track_number/disc_number `Option<u32>`, `duration_ms: u64`.

---

## LOTE A — Persistencia (migración + modelos + trait + repositorio)

### Task A1: Migración 0009

**Files:**
- Create: `migrations/0009_tag_health.sql`
- Test: `crates/db/tests/tag_health_schema.rs`

**Step 1 — test que falla:**

```rust
use soulcrate_db::SqliteDb;
use sqlx::Row;

#[tokio::test]
async fn tag_health_tables_exist() -> Result<(), Box<dyn std::error::Error>> {
    let db = SqliteDb::connect_in_memory().await?;
    let rows = sqlx::query(
        "SELECT name FROM sqlite_master WHERE type='table' AND name IN ('tag_issues','audit_runs','tag_proposals') ORDER BY name",
    )
    .fetch_all(db.pool())
    .await?;
    let names: Vec<String> = rows.iter().map(|r| r.get::<String, _>("name")).collect();
    assert_eq!(names, vec!["audit_runs", "tag_issues", "tag_proposals"]);
    Ok(())
}
```

**Step 2:** `cargo test -p soulcrate-db --test tag_health_schema` → FAIL (tabla no existe).

**Step 3 — migración** (SQL exacto del spec §2.3, incluyendo `tag_proposals`):

```sql
CREATE TABLE tag_issues (
    id            TEXT PRIMARY KEY NOT NULL,
    fingerprint   TEXT NOT NULL UNIQUE,
    rule_id       TEXT NOT NULL,
    severity      TEXT NOT NULL CHECK (severity IN ('critical','warning','info')),
    entity_kind   TEXT NOT NULL CHECK (entity_kind IN ('track','album')),
    entity_id     TEXT NOT NULL,
    evidence_json TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','ignored','resolved')),
    ignore_reason TEXT,
    detected_at   TEXT NOT NULL,
    resolved_at   TEXT
);
CREATE INDEX idx_tag_issues_status_severity ON tag_issues(status, severity);
CREATE INDEX idx_tag_issues_entity ON tag_issues(entity_kind, entity_id);

CREATE TABLE tag_proposals (
    id             TEXT PRIMARY KEY NOT NULL,
    created_at     TEXT NOT NULL,
    issue_ids_json TEXT NOT NULL,
    patches_json   TEXT NOT NULL
);

CREATE TABLE audit_runs (
    id           TEXT PRIMARY KEY NOT NULL,
    mode         TEXT NOT NULL CHECK (mode IN ('instant','deep')),
    started_at   TEXT NOT NULL,
    finished_at  TEXT,
    cursor_json  TEXT,
    files_read   INTEGER NOT NULL DEFAULT 0,
    errors_json  TEXT NOT NULL DEFAULT '[]',
    issues_found INTEGER NOT NULL DEFAULT 0
);
```

**Step 4:** test PASS. **Step 5 — commit:** `feat(audit): migración 0009 tag_issues/audit_runs/tag_proposals`.

### Task A2: Modelos de auditoría en core

**Files:**
- Create: `crates/core/src/models/audit.rs`
- Modify: `crates/core/src/models/mod.rs` (añadir `pub mod audit;` + re-export como los demás modelos) y `crates/core/src/lib.rs` si re-exporta modelos explícitamente (seguir el patrón existente).

**Código completo:**

```rust
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditSeverity { Critical, Warning, Info }

impl AuditSeverity {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self { Self::Critical => "critical", Self::Warning => "warning", Self::Info => "info" }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus { Open, Ignored, Resolved }

impl IssueStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self { Self::Open => "open", Self::Ignored => "ignored", Self::Resolved => "resolved" }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind { Track, Album }

impl EntityKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self { Self::Track => "track", Self::Album => "album" }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditMode { Instant, Deep }

impl AuditMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self { Self::Instant => "instant", Self::Deep => "deep" }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TagIssue {
    pub id: Uuid,
    pub fingerprint: String,
    pub rule_id: String,
    pub severity: AuditSeverity,
    pub entity_kind: EntityKind,
    pub entity_id: Uuid,
    pub evidence_json: String,
    pub status: IssueStatus,
    pub ignore_reason: Option<String>,
    pub detected_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditRun {
    pub id: Uuid,
    pub mode: AuditMode,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub cursor_json: Option<String>,
    pub files_read: i64,
    pub errors_json: String,
    pub issues_found: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AuditIssueFilter {
    pub severity: Option<AuditSeverity>,
    pub status: Option<IssueStatus>,
    pub album_id: Option<Uuid>,
    pub limit: i64,
    pub offset: i64,
}

/// Fila plana de tracks para las reglas (proyección SQL, sin joins).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditTrackRow {
    pub id: Uuid,
    pub album_id: Uuid,
    pub disc_number: i32,
    pub track_number: i32,
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
    pub file_path: String,
    pub file_size_bytes: i64,
    pub file_mtime_unix: i64,
}

/// Fila plana de albums para las reglas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditAlbumRow {
    pub id: Uuid,
    pub album_artist: String,
    pub title: String,
    pub normalized_key: String,
    pub year: Option<i32>,
    pub release_date: Option<String>,
    pub cover_path: Option<String>,
    pub root_path: String,
}
```

**Test** (en el mismo fichero, `#[cfg(test)]`): round-trip serde de `TagIssue` y `AuditRun` con `serde_json::to_string`/`from_str`, asserting eq. Sin unwrap: usar `?` en test que devuelve Result.

**Verificar:** `cargo test -p soulcrate-core` PASS. **Commit:** `feat(audit): modelos de auditoría en core`.

### Task A3: Trait AuditRepository

**Files:**
- Modify: `crates/core/src/ports.rs` (añadir al final, junto a los demás traits). Los traits NO se re-exportan en la raíz de core: se importan como `soulcrate_core::ports::AuditRepository` (mismo patrón que `LibraryRepository`). Añadir los imports de modelos necesarios en ports.rs.

```rust
/// Persistencia de la auditoría de salud de tags (spec 2026-12-23).
#[async_trait]
pub trait AuditRepository: Send + Sync {
    async fn audit_track_rows(&self) -> CoreResult<Vec<AuditTrackRow>>;
    async fn audit_album_rows(&self) -> CoreResult<Vec<AuditAlbumRow>>;
    /// Inserta por fingerprint; si ya existe y estaba `resolved`, la reabre.
    /// Devuelve true si la incidencia es nueva (insert).
    async fn upsert_issue(&self, issue: &TagIssue) -> CoreResult<bool>;
    /// (id, fingerprint) de las incidencias `open` de una regla.
    async fn open_fingerprints(&self, rule_id: &str) -> CoreResult<Vec<(Uuid, String)>>;
    async fn resolve_issues(&self, ids: &[Uuid]) -> CoreResult<()>;
    async fn list_issues(&self, filter: &AuditIssueFilter) -> CoreResult<Vec<TagIssue>>;
    async fn get_issues(&self, ids: &[Uuid]) -> CoreResult<Vec<TagIssue>>;
    async fn set_issue_status(&self, id: Uuid, status: IssueStatus, reason: Option<&str>) -> CoreResult<()>;
    async fn create_audit_run(&self, run: &AuditRun) -> CoreResult<()>;
    async fn update_audit_run(&self, run: &AuditRun) -> CoreResult<()>;
    async fn get_audit_run(&self, id: Uuid) -> CoreResult<AuditRun>;
    /// cursor_json del último run deep finalizado o pausado (para reanudar).
    async fn latest_deep_cursor(&self) -> CoreResult<Option<String>>;
    async fn save_proposal(&self, id: Uuid, issue_ids: &[Uuid], patches_json: &str) -> CoreResult<()>;
    async fn load_proposal(&self, id: Uuid) -> CoreResult<(Vec<Uuid>, String)>;
}
```

**Verificar:** `cargo check -p soulcrate-core` PASS. **Commit:** `feat(audit): trait AuditRepository`.

### Task A4: Implementación en db

**Files:**
- Create: `crates/db/src/repository/audit_repo.rs`
- Modify: `crates/db/src/repository/mod.rs` (`pub mod audit_repo;`)
- Test: `crates/db/tests/tag_health_repo.rs`

Implementación: `#[async_trait] impl AuditRepository for SqliteDb`. Usar `super::helpers::{db_err, fmt_dt, parse_uuid}`, `sqlx::Row`, binds posicionales `?1` como en `library_repo.rs`. Puntos clave:

- `audit_track_rows`: `SELECT id, album_id, disc_number, track_number, title, artist, duration_ms, file_path, file_size_bytes, file_mtime_unix FROM tracks ORDER BY file_path`.
- `audit_album_rows`: `SELECT id, album_artist, title, normalized_key, year, release_date, cover_path, root_path FROM albums ORDER BY root_path`.
- `upsert_issue`:
  ```sql
  INSERT INTO tag_issues (id, fingerprint, rule_id, severity, entity_kind, entity_id, evidence_json, status, detected_at)
  VALUES (?1,?2,?3,?4,?5,?6,?7,'open',?8)
  ON CONFLICT(fingerprint) DO UPDATE SET detected_at=excluded.detected_at, status='open', resolved_at=NULL
  WHERE tag_issues.status='resolved'
  ```
  Para distinguir insert de update: consultar antes `SELECT status FROM tag_issues WHERE fingerprint=?1`; si no existía → tras el INSERT devolver true; si existía → false. (Dos queries, simple y correcto.)
- `open_fingerprints`: `SELECT id, fingerprint FROM tag_issues WHERE rule_id=?1 AND status='open'`.
- `resolve_issues`: para cada id (transacción): `UPDATE tag_issues SET status='resolved', resolved_at=?1 WHERE id=?2 AND status='open'`.
- `list_issues`: WHERE dinámico con binds Option (`severity`, `status`); `album_id`: `AND (entity_id=?3 OR entity_id IN (SELECT id FROM tracks WHERE album_id=?3))`; `ORDER BY CASE severity WHEN 'critical' THEN 0 WHEN 'warning' THEN 1 ELSE 2 END, detected_at DESC LIMIT ?4 OFFSET ?5`.
- `get_issues`: `WHERE id IN (...)` construyendo placeholders dinámicos (patrón existente en el repo) o bucle de gets individuales (más simple; N pequeño).
- `set_issue_status`: UPDATE status + ignore_reason (reason solo si Ignored) + resolved_at si Resolved.
- runs: INSERT/UPDATE/SELECT directos; `errors_json` y `cursor_json` como TEXT.
- `latest_deep_cursor`: `SELECT cursor_json FROM audit_runs WHERE mode='deep' AND cursor_json IS NOT NULL ORDER BY started_at DESC LIMIT 1`.
- proposals: INSERT con `serde_json::to_string(&issue_ids)`; load parsea con `serde_json::from_str` mapeando a `CoreError::Database`.
- Parseo de filas: helper privado `fn row_to_issue(row: &SqliteRow) -> CoreResult<TagIssue>` (severity/status/kind desde TEXT con match → `CoreError::Database` si valor inválido; fechas con `DateTime::parse_from_rfc3339(...).map_err(...)?.with_timezone(&Utc)`).

**Tests mínimos (todos con `?`, sin unwrap):**
1. `upsert_issue_dedupes_by_fingerprint`: insert → true; mismo fingerprint → false; solo 1 fila.
2. `upsert_reopens_resolved`: insert, resolve_issues, upsert mismo fingerprint → status open de nuevo.
3. `resolve_stale_diff`: sembrar 2 issues open de una regla; `open_fingerprints` + `resolve_issues([uno])` → el otro sigue open.
4. `list_issues_filters`: sembrar critical/warning/info + track/album; filtrar por severity y por album_id (vía join tracks).
5. `proposal_roundtrip`: save + load → ids y patches_json idénticos.
6. `audit_run_roundtrip` + `latest_deep_cursor` (insertar 2 runs deep con cursor, devuelve el más reciente).

Sembrar tracks/albums para el test 4 con SQL directo vía `db.pool()` (INSERT mínimo con las columnas NOT NULL del schema 0001) o con `upsert_album` + structs completos (patrón `sample_album` de `db_integration.rs`).

**Verificar:** puertas del lote A completas. **Commit final del lote:** si quedan tareas sueltas, commitear por tarea; el lote termina con las tres puertas verdes.

---

## LOTE B — Reglas instantáneas + orquestación

### Task B1: Esqueleto del motor + fingerprint

**Files:**
- Create: `crates/library/src/audit/mod.rs`, `crates/library/src/audit/rules.rs`
- Modify: `crates/library/src/lib.rs` (`pub mod audit;` + `pub use audit::TagAudit;`)

```rust
// audit/mod.rs
pub mod rules;
pub mod fixers;   // (lote C; crear vacío con `//! Fixers mecánicos.` en B1 para que compile)
pub mod deep;     // (lote E; igual)

use soulcrate_core::{ports::AuditRepository, AuditMode, AuditRun, CoreResult, EntityKind, TagIssue};
use std::sync::Arc;
use uuid::Uuid;

/// Hit crudo de una regla; el motor lo convierte en TagIssue.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleHit {
    pub rule_id: &'static str,
    pub severity: soulcrate_core::AuditSeverity,
    pub entity_kind: EntityKind,
    pub entity_id: Uuid,
    /// Valor observado que identifica la incidencia (entra en la huella).
    pub observed: String,
    pub evidence: serde_json::Value,
}

#[must_use]
pub fn fingerprint(hit: &RuleHit) -> String {
    let canonical = format!("{}|{}|{}|{}", hit.rule_id, hit.entity_kind.as_str(), hit.entity_id, hit.observed);
    format!("{:016x}", xxhash_rust::xxh3::xxh3_64(canonical.as_bytes()))
}

pub struct TagAudit {
    repo: Arc<dyn AuditRepository>,
}

impl TagAudit {
    #[must_use]
    pub fn new(repo: Arc<dyn AuditRepository>) -> Self { Self { repo } }

    pub async fn run_instant(&self) -> CoreResult<AuditRun> {
        let mut run = AuditRun {
            id: Uuid::new_v4(), mode: AuditMode::Instant,
            started_at: chrono::Utc::now(), finished_at: None, cursor_json: None,
            files_read: 0, errors_json: "[]".to_string(), issues_found: 0,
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
                id: Uuid::new_v4(), fingerprint: fingerprint(hit),
                rule_id: hit.rule_id.to_string(), severity: hit.severity,
                entity_kind: hit.entity_kind, entity_id: hit.entity_id,
                evidence_json: hit.evidence.to_string(),
                status: soulcrate_core::IssueStatus::Open, ignore_reason: None,
                detected_at: chrono::Utc::now(), resolved_at: None,
            };
            if self.repo.upsert_issue(&issue).await? { new_count += 1; }
        }
        // Resolver stale: por regla, las open cuya huella ya no aparece en este run.
        for rule_id in ["R01","R02","R03","R04","R05","R06","R08"] {
            let live: std::collections::BTreeSet<String> = hits.iter()
                .filter(|h| h.rule_id == rule_id).map(fingerprint).collect();
            let stale: Vec<Uuid> = self.repo.open_fingerprints(rule_id).await?
                .into_iter().filter(|(_, fp)| !live.contains(fp)).map(|(id, _)| id).collect();
            if !stale.is_empty() { self.repo.resolve_issues(&stale).await?; }
        }
        run.issues_found = new_count;
        run.finished_at = Some(chrono::Utc::now());
        self.repo.update_audit_run(&run).await?;
        Ok(run)
    }
}
```

**Stubs para compilar:** crear `rules.rs` con las 7 funciones instantáneas como stubs que devuelven `Vec::new()` (firmas exactas de B2–B7); cada tarea B2–B7 sustituye UN stub por su implementación real con tests. Crear `fixers.rs` y `deep.rs` como ficheros vacíos con solo `//!` doc comment (se rellenan en lotes C/E).

**Test unitario:** `fingerprint` determinista y distinto para distinto observed. **Commit:** `feat(audit): motor TagAudit + huella xxh3`.

### Task B2: R01 identidad ausente/placeholder

`rules.rs`:

```rust
use soulcrate_core::{AuditAlbumRow, AuditSeverity, AuditTrackRow, EntityKind};
use super::RuleHit;
use uuid::Uuid;

const PLACEHOLDERS: &[&str] = &["unknown artist","unknown album","untitled","no title","artista desconocido","desconocido"];

fn is_placeholder(value: &str) -> bool {
    let v = value.trim().to_lowercase();
    if v.is_empty() { return true; }
    if PLACEHOLDERS.contains(&v.as_str()) { return true; }
    // "track 01", "track 1", "Track 12"
    if let Some(rest) = v.strip_prefix("track ") {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    false
}

pub fn r01_missing_identity(tracks: &[AuditTrackRow]) -> Vec<RuleHit> {
    let mut hits = Vec::new();
    for t in tracks {
        for (field, value) in [("title", &t.title), ("artist", &t.artist)] {
            if is_placeholder(value) {
                hits.push(RuleHit {
                    rule_id: "R01", severity: AuditSeverity::Critical,
                    entity_kind: EntityKind::Track, entity_id: t.id,
                    observed: format!("{}:{}", t.id, field),
                    evidence: serde_json::json!({"field": field, "value": value, "file_path": t.file_path}),
                });
            }
        }
    }
    hits
}
```

**Tests:** fila con title "Track 01" → hit critical; artist "Unknown Artist" → hit; title normal → sin hit; vacío → hit. **Commit.**

### Task B3: R02 año + R03 carátula

```rust
pub fn r02_year_missing(albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    albums.iter().filter(|a| a.year.is_none() && a.release_date.is_none()).map(|a| RuleHit {
        rule_id: "R02", severity: AuditSeverity::Warning,
        entity_kind: EntityKind::Album, entity_id: a.id,
        observed: a.id.to_string(),
        evidence: serde_json::json!({"album": a.title, "root_path": a.root_path}),
    }).collect()
}

pub fn r03_cover_missing(albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    albums.iter().filter(|a| a.cover_path.is_none()).map(|a| RuleHit {
        rule_id: "R03", severity: AuditSeverity::Warning,
        entity_kind: EntityKind::Album, entity_id: a.id,
        observed: a.id.to_string(),
        evidence: serde_json::json!({"album": a.title, "root_path": a.root_path}),
    }).collect()
}
```

**Tests:** year None + release_date None → hit; year Some → no; release_date Some → no. cover None → hit; Some → no. **Commit.**

### Task B4: R04 numeración rota

```rust
pub fn r04_numbering(tracks: &[AuditTrackRow]) -> Vec<RuleHit> {
    use std::collections::BTreeMap;
    let mut groups: BTreeMap<(Uuid, i32), Vec<&AuditTrackRow>> = BTreeMap::new();
    for t in tracks { groups.entry((t.album_id, t.disc_number)).or_default().push(t); }
    let mut hits = Vec::new();
    for ((album_id, disc), group) in groups {
        if group.len() < 2 { continue; }
        let mut numbers: Vec<i32> = group.iter().map(|t| t.track_number).collect();
        numbers.sort_unstable();
        let max = *numbers.last().unwrap_or(&0);
        let duplicates = numbers.windows(2).any(|w| w[0] == w[1]);
        let expected: Vec<i32> = (1..=max).collect();
        let gaps = numbers != expected;
        if duplicates || gaps {
            hits.push(RuleHit {
                rule_id: "R04", severity: AuditSeverity::Warning,
                entity_kind: EntityKind::Album, entity_id: album_id,
                observed: format!("{album_id}:{disc}"),
                evidence: serde_json::json!({"disc": disc, "numbers": numbers, "duplicates": duplicates, "gaps": gaps}),
            });
        }
    }
    hits
}
```

(Nota: `unwrap_or` está permitido; `unwrap`/`expect` no.)

**Tests:** [1,2,3] → sin hit; [1,1,3] → hit duplicado; [1,3] → hit hueco; un solo track → sin hit; dos discos independientes se evalúan por separado. **Commit.**

### Task B5: R05 artista incoherente (con heurística de compilación)

```rust
fn norm(s: &str) -> String { s.trim().to_lowercase() }

pub fn r05_artist_mismatch(tracks: &[AuditTrackRow], albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    use std::collections::{BTreeMap, BTreeSet};
    let album_map: BTreeMap<Uuid, &AuditAlbumRow> = albums.iter().map(|a| (a.id, a)).collect();
    let mut by_album: BTreeMap<Uuid, Vec<&AuditTrackRow>> = BTreeMap::new();
    for t in tracks { by_album.entry(t.album_id).or_default().push(t); }
    let mut hits = Vec::new();
    for (album_id, group) in by_album {
        let Some(album) = album_map.get(&album_id) else { continue };
        let distinct: BTreeSet<String> = group.iter().map(|t| norm(&t.artist)).collect();
        if distinct.len() > 2 { continue; } // compilación/varios artistas → no flaggear
        let expected = norm(&album.album_artist);
        for t in group {
            if norm(&t.artist) != expected {
                hits.push(RuleHit {
                    rule_id: "R05", severity: AuditSeverity::Warning,
                    entity_kind: EntityKind::Track, entity_id: t.id,
                    observed: format!("{}:{}", t.id, norm(&t.artist)),
                    evidence: serde_json::json!({"track_artist": t.artist, "album_artist": album.album_artist}),
                });
            }
        }
    }
    hits
}
```

**Tests:** artista distinto al album_artist → hit; mismo con distinto case/espacios → no hit; 3 artistas distintos en el álbum → ningún hit (compilación). **Commit.**

### Task B6: R06 álbumes duplicados

```rust
pub fn r06_duplicate_albums(albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    use std::collections::BTreeMap;
    let mut by_key: BTreeMap<&str, Vec<&AuditAlbumRow>> = BTreeMap::new();
    for a in albums { by_key.entry(a.normalized_key.as_str()).or_default().push(a); }
    let mut hits = Vec::new();
    for group in by_key.values() {
        let roots: std::collections::BTreeSet<&str> = group.iter().map(|a| a.root_path.as_str()).collect();
        if roots.len() > 1 {
            for a in group {
                hits.push(RuleHit {
                    rule_id: "R06", severity: AuditSeverity::Warning,
                    entity_kind: EntityKind::Album, entity_id: a.id,
                    observed: format!("{}:{}", a.id, a.root_path),
                    evidence: serde_json::json!({"normalized_key": a.normalized_key, "roots": roots}),
                });
            }
        }
    }
    hits
}
```

**Tests:** misma key dos roots → 2 hits; misma key mismo root → 0; keys distintas → 0. **Commit.**

### Task B7: R08 espacios (instant, campos en BD)

```rust
fn has_bad_whitespace(s: &str) -> bool {
    s != s.trim() || s.contains("  ")
}

pub fn r08_whitespace_instant(tracks: &[AuditTrackRow], albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    let mut hits = Vec::new();
    for t in tracks {
        for (field, value) in [("title", &t.title), ("artist", &t.artist)] {
            if has_bad_whitespace(value) {
                hits.push(RuleHit {
                    rule_id: "R08", severity: AuditSeverity::Info,
                    entity_kind: EntityKind::Track, entity_id: t.id,
                    observed: format!("{}:{}:{}", t.id, field, value),
                    evidence: serde_json::json!({"field": field, "value": value}),
                });
            }
        }
    }
    for a in albums {
        for (field, value) in [("title", &a.title), ("album_artist", &a.album_artist)] {
            if has_bad_whitespace(value) {
                hits.push(RuleHit {
                    rule_id: "R08", severity: AuditSeverity::Info,
                    entity_kind: EntityKind::Album, entity_id: a.id,
                    observed: format!("{}:{}:{}", a.id, field, value),
                    evidence: serde_json::json!({"field": field, "value": value}),
                });
            }
        }
    }
    hits
}
```

**Tests:** "  Titulo" → hit; "Titulo  Doble" → hit; "Titulo" → no. **Commit.**

### Task B8: Integración run_instant

**Test:** `crates/library/tests/tag_health_audit.rs` — `SqliteDb::connect_in_memory()`, sembrar 1 álbum + 3 tracks con defectos conocidos vía `upsert_album` (copiar patrón `sample_album`/track de `db_integration.rs`), `TagAudit::new(Arc::new(db.clone()))`, `run_instant()`:
1. issues_found > 0 y las reglas esperadas presentes (list_issues).
2. Segundo `run_instant()` → issues_found == 0 (dedup) y mismo número total de issues open.
3. Corregir los datos (upsert_album con valores limpios) + run → las issues corregidas quedan resolved.

**Puertas lote B.** **Commit:** `feat(audit): reglas instantáneas R01-R06/R08 + orquestación`.

---

## LOTE C — Fixers mecánicos + propuestas

### Task C1: Fixer mojibake (latin1/cp1252 con round-trip)

`audit/fixers.rs`:

```rust
//! Fixers mecánicos de confianza alta. Ninguno escribe: producen valores propuestos.

const CP1252_HIGH: &[(char, u8)] = &[
    ('€',0x80),('‚',0x82),('ƒ',0x83),('„',0x84),('…',0x85),('†',0x86),('‡',0x87),
    ('ˆ',0x88),('‰',0x89),('Š',0x8A),('‹',0x8B),('Œ',0x8C),('Ž',0x8E),(''',0x91),
    (''',0x92),('"',0x93),('"',0x94),('•',0x95),('–',0x96),('—',0x97),('˜',0x98),
    ('™',0x99),('š',0x9A),('›',0x9B),('œ',0x9C),('ž',0x9E),('Ÿ',0x9F),
];

fn char_to_byte(c: char) -> Option<u8> {
    let u = c as u32;
    if u <= 0xFF { return Some(u as u8); }
    CP1252_HIGH.iter().find(|(ch, _)| *ch == c).map(|(_, b)| *b)
}

fn byte_to_char(b: u8) -> char {
    if let Some((ch, _)) = CP1252_HIGH.iter().find(|(_, byte)| *byte == b) { return *ch; }
    b as char
}

/// Decodifica mojibake UTF-8-leído-como-latin1/cp1252.
/// Solo devuelve Some si el round-trip reproduce EXACTAMENTE la entrada.
#[must_use]
pub fn fix_mojibake(s: &str) -> Option<String> {
    let bytes: Option<Vec<u8>> = s.chars().map(char_to_byte).collect();
    let bytes = bytes?;
    let decoded = String::from_utf8(bytes).ok()?;
    if decoded == s { return None; }
    let roundtrip: String = decoded.as_bytes().iter().map(|b| byte_to_char(*b)).collect();
    if roundtrip == s { Some(decoded) } else { None }
}

/// Trim + colapso de espacios interiores múltiples.
#[must_use]
pub fn fix_whitespace(s: &str) -> Option<String> {
    let trimmed = s.trim();
    let mut collapsed = String::with_capacity(trimmed.len());
    let mut prev_space = false;
    for c in trimmed.chars() {
        if c == ' ' {
            if !prev_space { collapsed.push(' '); }
            prev_space = true;
        } else {
            collapsed.push(c);
            prev_space = false;
        }
    }
    if collapsed == s { None } else { Some(collapsed) }
}

/// Composición para un campo de texto: primero mojibake, luego espacios.
#[must_use]
pub fn fix_text(s: &str) -> Option<String> {
    let demojibaked = fix_mojibake(s).unwrap_or_else(|| s.to_string());
    fix_whitespace(&demojibaked).or_else(|| {
        if demojibaked != s { Some(demojibaked) } else { None }
    })
}
```

**Tests:** "MÃºsica" → Some("Música"); "BjÃ¶rk" → Some("Björk"); "CafÃ© Tacvba" → Some("Café Tacvba"); "Música" (ya correcto) → None; "日本語" → None (chars > 0xFF no mapeables); "  Hola  Mundo  " → fix_whitespace Some("Hola Mundo"); fix_text compone ambos. **Commit:** `feat(audit): fixers mojibake/espacios con round-trip`.

### Task C2: Fixer de numeración desde nombre de fichero

```rust
/// Extrae el número de pista inicial del nombre: "01 - Title.flac", "1. Title.mp3",
/// "02_Title.m4a", "3 Title.flac". Devuelve None si ambiguo.
#[must_use]
pub fn parse_track_number(file_name: &str) -> Option<u32> {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let digits: String = stem.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 3 { return None; }
    let rest = &stem[digits.len()..];
    let sep_ok = rest.starts_with(" - ") || rest.starts_with(". ") || rest.starts_with(' ')
        || rest.starts_with('_') || rest.starts_with('-') || rest.starts_with('.');
    if !sep_ok { return None; }
    digits.parse::<u32>().ok().filter(|n| *n > 0)
}
```

**Tests:** "01 - Song.flac" → 1; "1. Song.mp3" → 1; "02_Song.m4a" → 2; "Song.flac" → None; "1234 - X.flac" → None; "00 - X.flac" → None.

Regla de propuesta (en el motor, Task C4): para un grupo (album, disc) con R04, parsear TODOS los nombres; si todos parsean y el conjunto es exactamente 1..N (N = nº pistas del grupo) → proponer track_number por fichero; si no → sin propuesta (ambiguo). **Commit.**

### Task C3: Fusión con precedencia

```rust
/// Precedencia fase 1: mojibake > espacios (se componen vía fix_text) > numeración.
/// Identidad (Discogs, fase 2) ganará siempre cuando exista.
/// Entrada: propuestas por (fichero, campo) con su prioridad; salida: valor final por (fichero, campo).
#[must_use]
pub fn merge_proposals(
    mut proposals: Vec<(std::path::PathBuf, String, u8, String)>, // (path, field, priority, value)
) -> std::collections::BTreeMap<std::path::PathBuf, std::collections::BTreeMap<String, String>> {
    proposals.sort_by(|a, b| a.2.cmp(&b.2)); // menor prioridad numérica = gana
    let mut out: std::collections::BTreeMap<std::path::PathBuf, std::collections::BTreeMap<String, String>> =
        std::collections::BTreeMap::new();
    for (path, field, _prio, value) in proposals {
        out.entry(path).or_default().entry(field).or_insert(value);
    }
    out
}
```

**Tests:** dos propuestas para mismo (path, field) con prioridades 1 y 2 → gana 1; campos distintos coexisten. **Commit.**

### Task C4: propose_fix / preview_fix en el motor

Añadir a `TagAudit` (necesita `tag_editor: Arc<TagEditorService>` — ampliar `TagAudit::new(repo, tag_editor)` y actualizar el call site del test B8; importar `TagEditorService` desde `crate::tag_editor` y `BatchTagPreview`/`BatchTagPatch` desde core):

- `pub async fn propose_fix(&self, issue_ids: &[Uuid]) -> CoreResult<Uuid>`:
  1. `repo.get_issues(issue_ids)`; rechazar ids inexistentes o no open (`CoreError::InvalidInput`).
  2. Para cada issue, generar propuestas según regla:
     - R07 (deep, lote E) y R08: leer el fichero afectado (`tag_editor.inspect_files`), aplicar `fix_text` al campo de la evidencia; si None → skip.
     - R04/R10: agrupar por (album, disc), parsear nombres (C2); solo proponer si inequívoco; campo "track_number" como string decimal.
     - R01/R02/R03/R05/R06: sin fixer mecánico en fase 1 → se ignoran en la propuesta (quedan para fase 2 / edición manual). Documentar en el código.
  3. `merge_proposals` con prioridades: text=1, numbering=2.
  4. Serializar `Vec<(PathBuf, BTreeMap<String,String>)>` a JSON; `repo.save_proposal(id, issue_ids, json)`.
- `pub async fn preview_fix(&self, proposal_id: Uuid) -> CoreResult<BatchTagPreview>`: cargar propuesta; para cada (path, fields) construir `BatchTagPatch { file_paths: vec![path], set_fields: fields, remove_fields: vec![] }` y llamar `tag_editor.preview_patch`; concatenar `items` en un solo `BatchTagPreview`.

**Tests integración** (fixtures): copiar `sample.flac` a tempdir; sembrar DB con una issue R08 inventada para ese fichero (evidence field "title", valor con espacios — escribir el tag sucio antes con `LoftyMetadataStore.apply_tag_patch`); propose → preview muestra diff before→after; el valor propuesto es el limpio. **Commit:** `feat(audit): propose_fix/preview_fix con fusión`.

---

## LOTE D — Verificación de re-lectura + apply_fix

### Task D1: Helper puro de verificación

En `crates/library/src/mutations/plan.rs` (o submódulo `verify.rs` dentro de mutations):

```rust
/// Compara los campos pretendidos con lo realmente leído tras escribir.
/// Devuelve descripciones de mismatch (vacío = todo correcto).
pub(crate) fn verify_written_fields(
    path: &str,
    expected: &std::collections::BTreeMap<String, String>,
    actual: &std::collections::BTreeMap<String, Vec<String>>,
) -> Vec<String> {
    let mut mismatches = Vec::new();
    for (field, value) in expected {
        let got = actual.get(field).map(|v| v.join("; "));
        if got.as_deref() != Some(value.as_str()) {
            mismatches.push(format!("{path}: campo '{field}' esperaba '{value}', leído '{got:?}'"));
        }
    }
    mismatches
}
```

**Tests unitarios:** expected==actual → vacío; valor distinto → 1 mismatch; campo ausente → mismatch. **Commit.**

### Task D2: Verificación dentro de apply_plan + restauración

Modificar `MutationManager::apply_plan` (`plan.rs:160+`): tras escribir cada edit de tags con éxito, leer `self.metadata.read_extended_tags(path)` y llamar `verify_written_fields` con `edit.set_fields`. Si hay mismatches:
1. Restaurar ese fichero desde su backup usando la MISMA primitiva de restauración que usa `undo_plan` (leer su cuerpo en `plan.rs:414+` y reutilizar/extraer el helper existente de `io.rs`; no inventar un restore nuevo).
2. Marcar el fichero como fallido en el plan y añadir los mismatches a `outcome.errors`.
3. No abortar el lote: los demás ficheros continúan (informe por fichero, spec §6).

**Test integración** (`crates/library/tests/tag_health_verify.rs`): decorador de test sobre `MetadataStore` que delega todo al store real pero, tras la primera llamada a `apply_tag_patch`, devuelve valores corruptos en `read_extended_tags` (simula escritura fallida):

```rust
struct CorruptAfterWrite {
    inner: Arc<dyn MetadataStore>,
    wrote: std::sync::atomic::AtomicBool,
}
impl MetadataStore for CorruptAfterWrite {
    fn read_track_metadata(&self, p: &Path) -> CoreResult<AudioFileMetadata> { self.inner.read_track_metadata(p) }
    fn write_track_metadata(&self, p: &Path, t: &EditableTags) -> CoreResult<()> { self.inner.write_track_metadata(p, t) }
    fn embed_cover_art(&self, p: &Path, b: &[u8], m: &str) -> CoreResult<()> { self.inner.embed_cover_art(p, b, m) }
    fn read_extended_tags(&self, p: &Path) -> CoreResult<BTreeMap<String, Vec<String>>> {
        let mut tags = self.inner.read_extended_tags(p)?;
        if self.wrote.load(std::sync::atomic::Ordering::SeqCst) {
            tags.insert("title".to_string(), vec!["VALOR CORRUPTO".to_string()]);
        }
        Ok(tags)
    }
    fn apply_tag_patch(&self, p: &Path, s: &BTreeMap<String,String>, r: &[String]) -> CoreResult<()> {
        self.inner.apply_tag_patch(p, s, r)?;
        self.wrote.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    fn read_cover_art(&self, p: &Path) -> CoreResult<Option<(Vec<u8>, String)>> { self.inner.read_cover_art(p) }
    fn remove_cover_art(&self, p: &Path) -> CoreResult<()> { self.inner.remove_cover_art(p) }
}
```

Assertions: `apply_patch` devuelve errors no vacío; el fichero en disco vuelve a su contenido original (leer con el store REAL, no el decorador); el plan queda en estado no-applied o failed (según marque la implementación) y `undo_plan` sigue siendo coherente. Test feliz separado: apply real sobre copia de `sample.flac` con root write-enabled (patrón `register_root`/`unlocked_mutations` de `library_integration.rs`) → errors vacío y tags nuevos leídos correctamente.

**Test PolicyViolation:** con write_mode ReadOnly (defecto), apply → `Err(CoreError::PolicyViolation(_))` y fichero intacto.

**Commit:** `feat(audit): verificación de re-lectura con restauración automática`.

### Task D3: apply_fix en el motor

```rust
pub async fn apply_fix(&self, proposal_id: Uuid) -> CoreResult<BatchTagApplyReport> {
    let (issue_ids, patches_json) = self.repo.load_proposal(proposal_id).await?;
    let patches: Vec<(PathBuf, BTreeMap<String, String>)> =
        serde_json::from_str(&patches_json).map_err(|e| CoreError::InvalidInput(e.to_string()))?;
    if patches.is_empty() { return Err(CoreError::InvalidInput("propuesta vacía".into())); }
    let created = self.tag_editor.plan_per_file_patches(
        "tag_health", "Corrección de salud de tags", &patches, None).await?;
    let report = self.tag_editor.apply_patch(created.plan_id, None).await?;
    if report.errors.is_empty() {
        self.repo.resolve_issues(&issue_ids).await?;
    }
    Ok(report)
}
```

**Test integración:** ciclo completo sobre fixture: issue R08 sembrada → propose → preview → apply (root write-enabled) → tags corregidos en disco + issue resolved + backup existe en el directorio de backups del test (no junto al fuente). **Commit:** `feat(audit): apply_fix con resolución de incidencias`.

**Puertas lote D.**

---

## LOTE E — Audit profundo + evento de progreso

### Task E1: Variante de evento

Modificar `crates/core/src/events.rs` (añadir al enum `AppEvent`, sección nueva al final):

```rust
    // --- Tag health audit ---
    AuditProgress {
        run_id: Uuid,
        mode: AuditMode,
        files_read: i64,
        issues_found: i64,
        finished: bool,
    },
```

(Importar `AuditMode` donde corresponda; el enum ya usa tipos de core.) **Commit:** `feat(audit): evento AuditProgress`.

### Task E2: Reglas deep puras

`audit/deep.rs` — funciones puras sobre `(&AuditTrackRow, &TrackTagRecord)`:

```rust
/// R07: mojibake en campos de texto del fichero (los que la BD no almacena incluidos).
pub fn r07_mojibake(row: &AuditTrackRow, rec: &TrackTagRecord) -> Vec<RuleHit> { /* title, artist, album, album_artist, genre de rec.metadata + todos los extended_tags; fixers::fix_mojibake(value).is_some() → hit info con evidence {field, value} */ }

/// R08 deep: espacios en genre/style/label y extended_tags (los campos title/artist/album/album_artist ya los cubre el instant).
pub fn r08_whitespace_deep(row: &AuditTrackRow, rec: &TrackTagRecord) -> Vec<RuleHit> { /* has_bad_whitespace sobre esos campos */ }

/// R09: duración real vs BD, |Δ| > 2000 ms.
pub fn r09_duration(row: &AuditTrackRow, rec: &TrackTagRecord) -> Vec<RuleHit> {
    let delta = (rec.metadata.duration_ms as i64 - row.duration_ms).abs();
    if delta > 2000 { vec![RuleHit { rule_id: "R09", severity: Warning, entity_kind: Track, entity_id: row.id,
        observed: format!("{}:{}", row.id, rec.metadata.duration_ms),
        evidence: json!({"db_ms": row.duration_ms, "file_ms": rec.metadata.duration_ms}) }] } else { vec![] }
}

/// R10: número parseado del nombre vs track_number en BD (solo informativo).
pub fn r10_filename(row: &AuditTrackRow, rec: &TrackTagRecord) -> Vec<RuleHit> { /* parse_track_number(rec.file_name); si Some(n) y n != row.track_number → hit info */ }
```

**Tests unitarios** con `TrackTagRecord` sintético (metadata con duration_ms conocida, extended_tags con "MÃºsica" en genre, etc.). **Commit.**

### Task E3: Job deep incremental y reanudable

`TagAudit::run_deep(&self, metadata: Arc<dyn MetadataStore>, bus: EventBus, cancel: CancellationToken) -> CoreResult<AuditRun>`:

1. Crear run mode Deep; cursor inicial = `repo.latest_deep_cursor()` (path del último fichero procesado) o None.
2. `tracks = repo.audit_track_rows()` (ya ordenado por file_path); filtrar `file_path > cursor`.
3. Lotes de 100: para cada fila, si `cancel.is_cancelled()` → persistir cursor (último path procesado), `update_audit_run`, publicar AuditProgress{finished:false}, return run (pausa, no error).
4. Por fichero: `metadata.read_track_metadata` + `read_extended_tags` → `TrackTagRecord`; errores → push a `errors` (Vec<String>), continuar. Reglas E2 → hits → upsert (dedup igual que instant).
5. Al final de cada lote: persistir cursor + files_read + issues_found + errors_json; `bus.publish(AppEvent::AuditProgress{...})`.
6. Al terminar: finished_at, cursor_json=None (completado), publicar finished:true.
7. Stale-resolution de reglas deep igual que B1 (R07/R08deep/R09/R10 — ojo: R08 comparte rule_id con instant; el stale-resolution de R08 debe considerar la UNIÓN de hits instant+deep o resolverse solo en el modo que la cubre; decisión: R08 deep usa rule_id "R08D" interno para evitar conflictos de stale entre modos. Documentar en código.)

**Test integración:** 3 copias de fixtures en tempdir con tags sucios (mojibake en genre vía apply_tag_patch); sembrar DB; run_deep con cancel pre-cancelado tras el primer lote → run pausado con cursor; segundo run_deep → reanuda, procesa el resto, sin duplicar issues; errors de un fichero inexistente coleccionado sin abortar. **Commit:** `feat(audit): audit profundo incremental con pausa/reanudación`.

**Puertas finales del núcleo:**

```bash
cargo fmt --all
cargo clippy -p soulcrate-core -p soulcrate-db -p soulcrate-library --all-targets -- -D warnings
cargo test -p soulcrate-core -p soulcrate-db -p soulcrate-library
cargo test --workspace --exclude soulcrate-ui   # humo general, no debe romper nada existente
```

---

## LOTE F (pendiente de planificar) — Shell Tauri + UI

Se planifica en documento aparte cuando el núcleo esté verde: `commands/audit.rs` (8 comandos del spec §2.4), campo `audit: Arc<TagAudit>` en `UiState`, registro en `generate_handler!`, vista Svelte "Salud de tags" + `api/audit.ts`, ajustes de backups visibles. **Compila y se verifica en C0nr4D** (la Pi no tiene deps de webkit para el crate ui). Flujo de sync: commit en la Pi → `git pull` en el PC (origin SSH ya configurado) → `bun run check && bun run build` + `cargo check -p soulcrate-ui`.

## Criterios de aceptación del núcleo (mapeo spec §9)

1. ✅ run_instant sin I/O de ficheros (solo SQL) — test B8.
2. ✅ run_deep reanudable + errores por fichero — test E3.
3. ✅ PolicyViolation sin permiso — test D2.
4. ✅ backup en directorio del host + verificación de re-lectura + restauración en mismatch — tests D2/D3.
5. ✅ undo revierte lote; issues resolved tras apply limpio — test D3 + undo existente.
6. (UI — lote F.)
7. ✅ puertas verdes sin unwrap/expect nuevos.
