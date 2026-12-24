# Diseño: Confianza visible — llave de escritura y Bitácora

- **Fecha:** 2026-12-24
- **Estado:** Aprobado por Miguel (24-dic-2026, 00:39 CET). Pieza A del programa UI/UX (orden A → B → C aprobado 00:36 CET).
- **Alcance:** elevar la confianza de la biblioteca sagrada a primer nivel de interfaz: llave de escritura visible con ritual de armado y bloqueo al arrancar, y Bitácora como vista propia que narra cada mutación con su respaldo y su deshacer.

## 1. Contexto y objetivos

La biblioteca de Miguel (~1 TB+, NAS) es sagrada: toda escritura exige aprobación explícita y respaldo restaurable (reglas del 21-dic). El motor ya cumple; la interfaz lo esconde.

**Lección fundacional (24-dic-2026, smoke de lote F):** la vista Salud tenía dos botones que sonaban a «análisis» («Actualizar» del informe antiguo y «Analizar ahora» de la tarjeta nueva); Miguel pulsó el equivocado y el audit nunca llegó al backend. Lo importante no debe parecer accesorio. Esta pieza aplica esa lección a la seguridad.

**Estado actual verificado:**

- La llave existe como botón discreto al pie de la barra lateral (`App.svelte:416-431`, clase `safety-lock`, escudo + «Solo lectura» / «Escritura activa»).
- El modo global `write_mode` (`read_only` | `approval_required`) se persiste en `app_settings` (`mutations/policy.rs:25-29`, clave `LIBRARY_WRITE_MODE_KEY`) y sobrevive al reinicio.
- Los cerrojos por raíz (`write_enabled`) se gestionan en `HealthSafetyCard.svelte:74-83`.
- La tabla de planes vive enterrada al final de `HealthSafetyCard.svelte` (~132-141); el listado está limitado a 100 sin filtros (`commands/library.rs:194-202` → `mutations.list_plans(100)`).
- El detalle completo ya existe en el núcleo: `mutations.get_plan(plan_id) -> (MutationPlanRecord, Vec<MutationFileRecord>)` (`mutations/policy.rs:146-154`), con `backup_path`, `before_hash`, acción y posición por fichero.
- El deshacer ya existe y enruta por tipo (`commands/library.rs:204-217`: `reorganize` va por su reorganizador; el resto por el motor de mutaciones).

**Objetivo:** que la confianza se vea y se consulte. La llave como gesto deliberado siempre visible; la Bitácora como memoria del archivo que no borra, recuerda.

## 2. La llave

1. **Ubicación:** sube del pie de la barra lateral a la parte superior, bajo el logo y antes de la navegación (`App.svelte`). Es lo primero que se ve al abrir.
2. **Estados:** bloqueada (tinta, escudo cerrado, «Solo lectura») y armada (latón, «Escritura activa · N raíces abiertas»). N = raíces con `write_enabled` según `listLibraryRoots()` (`LibrarySafetyState` no incluye raíces; App carga ambas en `refreshSafety`). Si N = 0 estando armada: aviso «ninguna raíz abierta» con enlace a Salud → Seguridad.
3. **Ritual:** armar abre `confirmDialog`. El ritual YA existe en `toggleWriteMode()` (`App.svelte:209-225`, con `details` y `confirmLabel: "Desbloquear"`): se conserva y se pule el texto para mencionar las raíces abiertas; no se inventa uno nuevo. Bloquear es inmediato y sin confirmación: cerrar nunca pide permiso (comportamiento ya existente).
4. **Bloqueo al arrancar (cambio de comportamiento):** el setup de Tauri (`ui/src-tauri/src/lib.rs`) fuerza `write_mode = read_only` antes de abrir la ventana, ignorando el valor persistido. La biblioteca no amanece desarmada. Reactivar cuesta un clic + una confirmación.
5. **Visual:** transiciones de 200 ms, latón/tinta del sistema «sala de escucha» existente (`app.css`), respeto a `prefers-reduced-motion`. Sin neón ni pulsos.
6. **Sin cambios de semántica:** los cerrojos por raíz, el modo `approval_required`, los backups en `app_data_dir` y la retención siguen exactamente igual.

## 3. La Bitácora

### 3.1 Vista

- Nueva entrada «Bitácora» en la barra lateral (icono de libro). Puntos de toque en `App.svelte`: unión `activeTab` (~36), mapa de etiquetas (~74), botón de navegación (~397), render de vista (~467).
- Componente nuevo `BitacoraView.svelte`.

### 3.2 Backend (sin migraciones)

- `list_mutation_plans` se extiende: recibe `MutationPlanFilter { limit, offset, kind: Option<String>, status: Option<String> }` y devuelve `MutationPlanPage { plans: Vec<MutationPlanSummary>, total: i64 }`. El repositorio gana listado filtrado + conteo; `safety_state` sigue usando su consulta actual.
- Comando nuevo `get_mutation_plan_detail(plan_id) -> MutationPlanDetail { plan: MutationPlanRecord, files: Vec<MutationFileRecord> }`, delegación 1:1 de `mutations.get_plan`.
- Solo Tauri; sin endpoints de daemon.

### 3.3 Entradas

- Cada plan: fecha en serif (display), tipo en lenguaje humano, descripción, nº de ficheros, badge de estado (`preview` / `applied` / `failed` / `undone` / `expired`).
- Expansible: detalle de ficheros con ruta, acción y `backup_path`.
- **Deshacer** por entrada (solo `applied` y no expirado): `confirmDialog` → `undo_mutation_plan` → la entrada queda «deshecho» con su fecha. La bitácora no borra entradas.
- Error de deshacer: visible en la propia entrada, reintentable; nunca se pierde el estado.
- Filtros por tipo y estado; orden cronológico inverso; paginación de 50 (offset se reinicia al cambiar filtro).
- Estado vacío: «Todavía no se ha tocado nada. La biblioteca está intacta.»

### 3.4 Etiquetas de tipo (verificadas en código)

| kind | etiqueta |
|---|---|
| `tag_patch` | Edición de tags |
| `tag_convert` | Conversión de formato |
| `tag_actions` | Acciones de tags |
| `tag_health` | Corrección de salud de tags |
| `cover_export` | Export de carátula |
| `cover_import` | Import de carátula |
| `cover_remove` | Eliminación de carátula |
| `reorganize` | Reorganización |
| `autotag_apply` | Auto-etiquetado Discogs |

Kind desconocido se muestra tal cual (fallback). El kind del lote de corrección de audit es `tag_health`, verificado en `crates/library/src/audit/mod.rs:604` (`plan_per_file_patches("tag_health", "Corrección de salud de tags", …)` dentro de `apply_fix`).

### 3.5 Integraciones

- `HealthSafetyCard`: se jubila su tabla de planes; conserva raíces, permisos y retención.
- `TagHealthCard`: tras aplicar un lote, enlace «Ver en bitácora» → navega a la vista Bitácora y resalta la entrada del `plan_id` recién creado. Para que la tarjeta conozca ese id, `BatchTagApplyReport` gana `plan_id: Uuid` (lo fija `apply_patch`, `tag_editor.rs:281-292`, con el id del plan definitivo que crea `apply_fix`, `audit/mod.rs:589-612`). Único constructor del informe: `tag_editor.rs:288`. El tipo TS (`types/tags.ts:26-30`) se actualiza en el mismo programa.

## 4. Contrato de datos

- TS espeja el serde de Rust en snake_case. Lección del lote F (`AuditIssueFilter`): los filtros se envían completos; los `Option` pueden omitirse, los campos obligatorios (`limit`, `offset`) nunca.
- Tipos nuevos en `types/library.ts` (o `types/mutations.ts`): `MutationPlanFilter`, `MutationPlanPage`, `MutationPlanDetail`, `MutationPlanRecord`, `MutationFileRecord`. `MutationPlanSummary` ya existe.
- API en `api/library.ts`: `listMutationPlansPage(filter)`, `getMutationPlanDetail(planId)`; `requireTauri()` local como en `api/audit.ts` (`transport.ts` solo exporta `isTauri`). La `listMutationPlans` antigua (dual Tauri/daemon, tope 100) se jubila cuando `HealthView` deje de usarla; el endpoint del daemon no se toca.

## 5. Errores y casos límite

- Deshacer fallido → error inline en la entrada + reintento.
- Plan expirado → sin botón de deshacer; se muestra el motivo (retención superada).
- `preview` / `failed` → visibles en bitácora con su estado; sin deshacer.
- Arranque con ajuste persistido `approval_required` → forzado a `read_only` (test dedicado).
- Armada con 0 raíces abiertas → aviso visible.
- Cambio de filtro → offset a 0.

## 6. Pruebas y puertas

- **Rust:** test del bloqueo al arrancar (setup fuerza `read_only` con ajuste previo `approval_required`); tests del listado filtrado + conteo en repositorio.
- **Frontend:** helpers puros (`kindLabel`, `statusLabel`, lógica de filtros) con vitest, patrón `tagHealth.ts`/`tagHealth.test.ts`.
- **Puertas:** cadena Rust de siempre (fmt → clippy `--no-deps` → check workspace → tests core+db+library) y frontend (tsc, build, vitest, svelte-check sin errores nuevos en ficheros del lote; los 13 preexistentes de `LibraryView`/`TagEditor` siguen documentados como deuda ajena).
- Sin migraciones nuevas. Sin debilitar tests existentes.

## 7. Fuera de alcance (YAGNI)

- Buscador de texto dentro de la bitácora, exportación, temporizador de auto-bloqueo, popover de raíces en la llave.
- Pieza B (sesiones de restauración) y pieza C (ficha de archivo, sala de escucha, mota de latón en la rejilla): specs propios.
- Cambios en la semántica de permisos por raíz, backups o retención.

## 8. Anclajes verificados

- `crates/ui/src/App.svelte:416-431` (llave actual), `:36,:74,:397,:467` (registro de vistas).
- `crates/ui/src-tauri/src/commands/library.rs:133-158` (safety + write_mode), `:194-217` (listado + undo).
- `crates/library/src/mutations/policy.rs:25-29` (persistencia write_mode), `:95-106` (safety_state), `:146-154` (get_plan).
- `crates/library/src/mutations/plan.rs:59,:187-195` (create_plan).
- Kinds: `tag_editor.rs:271,560,625,752,784,835`, `reorganizer.rs:261`, `tagger/src/tagger.rs:489`.
- `crates/core/src/models/mutations.rs:75-109` (records y summary); reexports en `models/mod.rs:41`.
- `crates/core/src/ports.rs:21` (trait `LibraryRepository`, único implementador: `SqliteDb`), `:88-104` (bloque safety).
- `crates/db/src/repository/library_repo.rs:811-921` (settings + planes); `helpers.rs:530-545` (`row_to_mutation_plan`, patrón del mapper nuevo); `parse_dt`/`parse_opt_dt`/`fmt_dt` en `helpers.rs:170-174`.
- `migrations/0005_library_safety.sql:14-45` (tablas `mutation_plans`/`mutation_files`; sin migraciones nuevas).
- `crates/library/src/tag_editor.rs:281-292` (`apply_patch` → informe), `crates/library/src/audit/mod.rs:499-530,554-612` (preview/apply; el plan definitivo nace en apply).
- `crates/ui/src-tauri/src/lib.rs:127-135` (setup con `block_on`), `:215-229` (`UiState`), `:241-252` (invoke_handler).
- `crates/ui/src/App.svelte:201-225` (`refreshSafety` + `toggleWriteMode` con ritual), `:265-274` (brand), `:416-431` (llave actual), `:433-447` (now-playing-art: el `sidebar-bottom` se conserva).
- `crates/ui/src/lib/confirm.ts:34` (`confirmDialog`), `types/mutations.ts` + `types/tags.ts:26-30` (reexportados por `types.ts:5,9`).
- Latón = `--accent: #c9a06a` (`app.css:21`), con `--accent-hover`, `--accent-soft`, `--ring`.
- Harness de tests: `crates/library/tests/tag_health_apply.rs` (`SqliteDb::connect_in_memory()`, `MutationManager::new`, raíces escribibles con `touch_library_root` + `set_library_root_write_enabled`).
