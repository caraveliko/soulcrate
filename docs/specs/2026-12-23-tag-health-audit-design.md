# Diseño: Auditoría y corrección de salud de tags

- **Fecha:** 2026-12-23
- **Estado:** Aprobado por Miguel (23-dic-2026, 21:54 CET). Fase 1 de 3.
- **Alcance:**detección de música mal etiquetada y corrección asistida con aprobación humana obligatoria.

## 1. Contexto y objetivos

La biblioteca musical de Miguel (~1 TB+) vive en el NAS y ya está añadida a SoulCrate. La app se ejecuta como escritorio local (Tauri) en su PC C0nr4D; la Pi solo compila/testea el core headless.

**Objetivo:** detectar música mal etiquetada (tags ausentes, erróneas, corruptas o incoherentes) y proponer correcciones con evidencia, sin escribir jamás sin aprobación explícita de Miguel.

**Restricciones sagradas:**

1. Toda escritura de tags/archivos requiere aprobación explícita de Miguel (por ahora; el modo `read_only` por defecto se mantiene).
2. Los backups verificados viven en el almacenamiento del equipo que ejecuta SoulCrate (`app_data_dir` en el PC), nunca en el NAS. Comportamiento ya existente en `ui/src-tauri/src/lib.rs` (backup_root = app_data_dir); se hace visible en la UI.
3. Cada lote aplicado es revertible (undo persistente ya existente en el motor de mutaciones).

**No-objetivos de fase 1:**

- Renombrado de ficheros desde tags (el organizer existente ya cubre plantillas; fuera de alcance).
- Mejoras del matcher Discogs (fase 2: huella de álbum agregada + reintentos 429).
- Huella acústica Chromaprint/AcoustID + MusicBrainz (fase 3).
- Auto-aplicado de correcciones sin aprobación, ni siquiera las de confianza alta.
- Normalización de mayúsculas/minúsculas automática: solo sugerencia (el case es subjetivo).

## 2. Arquitectura

### 2.1 Módulo nuevo

`crates/library/src/audit.rs` (con submódulo `audit/rules.rs` si el tamaño lo pide): motor de reglas puro. Entrada: filas de SQLite (`tracks`, `albums`, vocabulario de tags) y, en modo profundo, lecturas de fichero vía lofty/symphonia. Salida: `TagIssue`.

Sin dependencias externas nuevas en fase 1.

### 2.2 Dos velocidades

- **Audit instantáneo:** solo SQL sobre lo que el escáner ya almacenó. Segundos; cero I/O al NAS. Reglas R01–R06 y R08 sobre campos almacenados.
- **Audit profundo:** job en background (`tokio::spawn` con cancelación) que lee ficheros para lo que la BD no tiene: mojibake en campos no almacenados, duración real, carátula embebida. Incremental por clave `(file_path, file_size_bytes, file_mtime_unix)` — el mismo criterio del escáner (`scanner.rs`). Reanudable: cursor persistido en `audit_runs.cursor_json`. Progreso y finalización vía EventBus existente (`AppEvent`). Si el NAS no responde: pausa y reanudación, no fallo del run.

### 2.3 Persistencia (migración `0009_tag_health.sql`)

```sql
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
    id            TEXT PRIMARY KEY NOT NULL,
    created_at    TEXT NOT NULL,
    issue_ids_json TEXT NOT NULL,                      -- incidencias que la originan
    patches_json  TEXT NOT NULL                       -- [(file_path, {field: value})] fusionado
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
```

Deduplicación: re-auditar no crea incidencias duplicadas; la huella identifica (regla, entidad, valor). Si el valor cambia, es una incidencia nueva y la anterior se marca `resolved` si la regla ya no matchea.

### 2.4 Comandos Tauri (`crates/ui/src-tauri/src/commands/audit.rs`)

Siguiendo la convención por dominio existente (`commands/soulseek.rs`, etc.):

- `run_audit(mode: "instant"|"deep") -> audit_run_id` (deep: job en background).
- `get_audit_status(run_id) -> AuditRunStatus` (progreso, ficheros leídos, errores).
- `list_issues(filter{severity, status, album_id}, paginación) -> Vec<TagIssue>`.
- `ignore_issue(issue_id, reason)`.
- `propose_fix(issue_ids) -> proposal_id` (fusiona fixers; ver §4.3).
- `preview_fix(proposal_id) -> BatchTagPreview` (delega en `tag_editor.preview_patch`).
- `apply_fix(proposal_id) -> BatchTagApplyReport` (delega en `tag_editor.apply_patch` → `mutations.apply_plan`; exige permiso de escritura por raíz).
- `undo_fix(plan_id)` (delega en `mutations.undo_plan`).

## 3. Catálogo de reglas (fase 1)

Severidades: `critical` = rompe la identificación; `warning` = rompe la experiencia; `info` = cosmética.

| ID | Regla | Severidad | Velocidad | Definición exacta |
|----|-------|-----------|-----------|-------------------|
| R01 | Identidad ausente o placeholder | critical | instant | `title` o `artist` vacío, o placeholder case-insensitive: "unknown artist", "unknown album", "untitled", "no title", "track NN" (NN dígitos), "artista desconocido", "desconocido". |
| R02 | Año ausente | warning | instant | `albums.year IS NULL AND albums.release_date IS NULL`. |
| R03 | Carátula ausente | warning | instant | `albums.cover_path IS NULL`. |
| R04 | Numeración rota | warning | instant | Por `(album_id, disc_number)` con ≥2 pistas: `track_number` duplicado, o huecos en 1..max. |
| R05 | Artista incoherente | warning | instant | `tracks.artist` ≠ `albums.album_artist` (comparación normalizada: trim + case-fold) Y el álbum no es compilación. Heurística de compilación: >2 artistas distintos entre las pistas del álbum → se omite la regla. |
| R06 | Álbum duplicado | warning | instant | Dos `albums` con mismo `normalized_key` y distinto `root_path`. |
| R07 | Duración desviada | warning | deep | Duración real leída del fichero (lofty) vs `tracks.duration_ms`: \|Δ\| > 2000 ms. Solo si ambas duraciones existen (>0). Solo informa; sin fixer en fase 1. |
| R08 | Espacios basura | info | instant | Espacios iniciales/finales o dobles en campos de texto de la BD (title/artist/album/album_artist). Fixer: trim + colapso de espacios. La variante deep vive en R09. |
| R09 | Texto sucio en fichero | info | deep | Mojibake y espacios en los valores leídos del fichero (`extended_tags`): `fix_text` = decodificación mojibake con round-trip obligatorio + limpieza de espacios. Con fixer. |
| R10 | Duplicado por clave normalizada | info | instant | Dos álbumes con mismo `album_artist` y `title` normalizados (trim + case-fold + colapso de espacios). Solo informa; sin fixer. |

> **Refinamiento de implementación (23-dic-2026, lote E):** el catálogo implementado renumera R07/R09 respecto al diseño original: R07 pasó de mojibake a duración desviada, y el mojibake deep + espacios deep se unificaron en R09 vía `fix_text`. La regla «nombre ↔ tag incoherente» del diseño original queda aplazada fuera de la fase 1. R06 (duplicado entre raíces por `normalized_key`) y R10 (duplicado por clave normalizada en caliente) coexisten: la primera usa la clave persistida, la segunda normaliza en el momento.

Cada regla es una función pura con test unitario (caso positivo y negativo sobre filas sintéticas). La evidencia (`evidence_json`) guarda el valor observado y el contexto necesario para que la UI explique *por qué* está flagged.

## 4. Fixers y flujo de seguridad

### 4.1 Fixers mecánicos (fase 1)

Generan `BatchTagPatch` / parches por fichero (`plan_per_file_patches`):

- **Mojibake:** decodificación inversa determinista con round-trip obligatorio. Confianza alta.
- **Espacios:** trim + colapso de espacios dobles. Confianza alta.
- **Numeración:** desde el patrón del nombre de fichero, solo cuando el parseo es inequívoco para todas las pistas del disco. Confianza media; siempre revisable.
- **Case:** solo sugerencia visual en el diff; nunca entra en un parche aplicado automáticamente.

### 4.2 Flujo sagrado (inalterable)

```
incidencia → propose_fix → preview (diff campo a campo)
  → revisión de Miguel → su clic de aprobación
  → apply_plan → backup verificado en app_data_dir del PC
  → escritura atómica → RE-LECTURA con lofty
  → ¿coincide con lo pretendido? sí → resolved + undo disponible
                               no → restauración automática desde backup + informe de error
```

- `library_write_mode` sigue `read_only` por defecto; sin permiso explícito por raíz, cualquier escritura devuelve `CoreError::PolicyViolation` (comportamiento existente, `mutations/policy.rs`).
- **Verificación de re-lectura (nuevo):** tras escribir, volver a leer los tags con lofty y comparar con el parche pretendido. Si no coincide, restaurar desde el backup verificado y reportar el fichero como fallido en `BatchTagApplyReport.errors`.
- Undo persistente por lote (`undo_plan`, ya existente).
- Ruta de backups y retención (`backup_retention_days`, ya existente) visibles en ajustes.

### 4.3 Fusión de propuestas

Varias reglas pueden proponer valores distintos para el mismo campo. `propose_fix` fusiona en una propuesta única por fichero con precedencia explícita:

1. Identidad (Discogs, fase 2) — gana siempre.
2. Texto (R08 instantánea / R09 profunda): mojibake con round-trip + espacios, vía `fix_text`.
3. Numeración (R04).

El diff muestra el valor final propuesto y qué reglas contribuyeron; los conflictos descartados se muestran como nota.

## 5. UI de revisión

Vista nueva **"Salud de tags"** junto al TagEditor (`crates/ui/src/lib/tag_editor/`, API en `api/audit.ts` siguiendo la convención de `api/tags.ts`):

- Lista de incidencias agrupadas por álbum, con filtro por severidad/estado y contadores.
- Evidencia visible por incidencia (el "por qué").
- Panel de diff campo a campo: valor actual → propuesto, con fuente y confianza.
- Aceptar/rechazar por campo o por álbum entero; aprobación por lotes con preview global.
- Ignorar con motivo (persistido en `ignore_reason`).
- Estado de write-mode por raíz siempre a la vista; ruta de backups y retención en ajustes.
- Nada se escribe sin aprobación explícita.

## 6. Manejo de errores

- Audit profundo: errores por fichero coleccionados en `audit_runs.errors_json`; nunca abortan el run.
- NAS caído: el job pausa (cursor persistido) y reanuda al volver; evento de progreso lo refleja.
- Conflictos entre reglas: fusión con precedencia (§4.3), visible en el diff.
- Fallos al aplicar: informe por fichero en `BatchTagApplyReport.errors`; backup intacto; undo disponible.
- Fallo de verificación de re-lectura: restauración automática + error reportado (§4.2).

## 7. Tests

**Unitarios (crate library):**
- Cada regla R01–R10: caso positivo y negativo sobre filas sintéticas.
- Fixer mojibake: round-trip exacto; rechaza si el resultado no es UTF-8 válido o no cambia.
- Fixer espacios y numeración: casos inequívocos y ambiguos (el ambiguo NO propone).
- Deduplicación por fingerprint: re-auditar no duplica; valor cambiado → incidencia nueva.
- Fusión de propuestas: precedencia correcta y nota de conflicto.

**Integración (headless, sin NAS):**
- Audit instantáneo sobre SQLite sembrada: produce las incidencias esperadas sin I/O de ficheros.
- Audit profundo sobre ficheros temporales: incremental, reanudable tras interrupción, errores por fichero coleccionados.
- Ciclo completo proponer → preview → aplicar → verificar → undo sobre ficheros temporales.
- `PolicyViolation` sin permiso de escritura (write_mode read_only).
- Camino de fallo de re-lectura: fuerza mismatch y comprueba restauración desde backup.
- Backup creado en el directorio de backups del host (no junto al fichero fuente).

**Puertas:** `cargo fmt`, `cargo clippy` pedantic sin warnings nuevos, `cargo test` por crate; edition 2024; `unsafe_code = forbid`; `unwrap_used`/`expect_used` = deny también en tests nuevos.

## 8. Fases siguientes (aprobadas en orden)

- **Fase 2 — Identidad con Discogs:** pagar las dos deudas del tagger (huella de álbum agregando todos los ficheros del álbum, no solo el primero; reintentos con backoff en 429) + confianza por campo en cada propuesta. Las propuestas de identidad entran en el mismo flujo de revisión.
- **Fase 3 — Huella acústica:** Chromaprint (`fpcalc`) + AcoustID + MusicBrainz para identificar canciones por su audio aunque los tags estén vacíos o sean erróneos. Única fase que añade dependencia externa; requiere preflight de `fpcalc` al arrancar.

## 9. Criterios de aceptación (fase 1)

1. El audit instantáneo produce incidencias sobre la biblioteca sin leer ficheros (cero I/O al NAS).
2. El audit profundo es reanudable tras interrupción y colecciona errores por fichero sin abortar.
3. Ninguna corrección se escribe sin preview + aprobación explícita + permiso de escritura por raíz; sin permiso, `PolicyViolation` (testado).
4. Todo fix aplicado deja backup verificado en `app_data_dir` del host y pasa la verificación de re-lectura; un mismatch fuerza restauración automática (testado).
5. El undo revierte el lote completo y las incidencias afectadas quedan `resolved`.
6. La vista Salud muestra evidencia, diff campo a campo y permite aceptar/rechazar/ignorar por campo, álbum y lote.
7. Puertas verdes: fmt, clippy pedantic, tests; sin `unwrap`/`expect` nuevos.
