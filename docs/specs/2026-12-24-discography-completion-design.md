# Spec — «Completar discografía» (adquisición Soulseek guiada por Discogs)

**Fecha:** 2026-12-24 (noche) · **Autora:** Olg4 · **Estado:** BORRADOR para aprobación de Miguel
**Evidencia base:** auditoría read-only N1 del 2026-12-24 (`~/n1_soulseek_audit.log`, copia en scratch `noche_20261224/n1_informe.md`), con citas fichero:línea verificadas. Este documento NO implementa nada; el plan de lotes solo se escribirá tras la aprobación.

---

## 1. Propósito y contexto de producto

Miguel quiere que SoulCrate pueda **detectar qué álbumes le faltan de un artista y completar su discografía** bajándolos por Soulseek. Es la función estrella que distingue a SoulCrate de un simple gestor de biblioteca: el ciclo completo *descubrir hueco → buscar en P2P → elegir buena copia → aprobar → importar con raíles sagrados → trazabilidad*.

El motor P2P ya existe y es maduro (§2). Lo que falta es la **capa de decisión**: qué buscar, contra qué comparar, y cómo orquestar la adquisición con el humano al mando.

## 2. Estado actual verificado (resumen de la auditoría)

### 2.1 Lo que YA existe y se reutiliza tal cual

| Pieza | Cita |
|---|---|
| Cliente Soulseek nativo completo (login, search, browse, enqueue, cancel, salas, chat, contactos, anti-leecher, uploads) | `crates/soulseek/src/client.rs:376-932`; ~4.550 líneas src + ~3.980 de tests, cero `todo!`/`FIXME` |
| Reconexión con backoff exponencial 2s→120s | `session.rs:153-227`, `config.rs:67-70` |
| Descargas con resume (`.part` + offset), guarda anti-oversend, `Paused` si el peer cierra pronto | `transfer.rs:24-28,292,320-325,369-399` |
| Scheduler: semáforo global 4 + 1 por peer, ancho de banda token-bucket, 5 reintentos con backoff | `scheduler.rs:20-38,140-250`, `transfer.rs:77-163` |
| Agregador de resultados por `(usuario, carpeta)` con scoring heurístico, TTL 30 min, tope 500 grupos | `search.rs:9-11,98-126,142-151,193-201` |
| Pipeline por lotes: staging → aislamiento `.soulcrate-batches/<batch_id>` → split CUE → Discogs → tag → import/review | `download_pipeline.rs:76-306`, `pipeline.rs:80-225` |
| Cola de revisión con approve/reject por release (humano en el loop para matching < 0.85) | `download_pipeline.rs:354-453`, `api/library.rs:446-456`, `ReviewsView.svelte:36-39` |
| Motor de mutaciones con planes, backups xxh3, undo, y **`creates` ya modelado** (`PlannedCreate{path, source_file}`) | `mutations/plan.rs:59-278`, `core/src/models/mutations.rs:176-194` |
| Gates de escritura: global `library_write_mode` (default `read_only`, UI fail-closed) + `write_enabled` por raíz (default 0) | `mutations/policy.rs:52-88`, `migrations/0005:5`, `0006:5-6`, `commands/library.rs:222` |
| Dedupe por `normalized_key` / `discogs_master_id` + políticas Skip/ReplaceLossyWithLossless/KeepBoth | `library_repo.rs:384-405`, `organizer.rs:105-130` |
| Facets de artista (qué tengo de X, derivado por GROUP BY) | `queries.rs:198-241`, `library.rs:441-449` |
| Cliente Discogs con rate-limit 60 rpm + caché SQLite (search 24 h, release 7 días) | `tagger/src/client.rs:46-112,338-496`, `migrations/0001:140-148` |
| UI Soulseek completa (conexión, búsqueda, cola, staging, browse, anti-leecher, contactos/chat/salas) | `SoulseekView.svelte` (~950 líneas) + 4 paneles en `soulseek/` (1.665 líneas) |
| Tests E2E del pipeline con fixtures FLAC+CUE y Discogs mockeado (wiremock) | `daemon/tests/pipeline_e2e.rs:34,266` |

### 2.2 Lo que NO existe (hay que construir)

1. **Cliente Discogs de artista**: solo hay `search_releases`, `get_release`, `download_cover` (`core/src/ports.rs:184-191`). Cero endpoints `/artists/{id}/releases`, `/masters/{id}` ni búsqueda de artistas (grep `masters|/artists|get_artist` vacío). `search_releases` es `per_page=10` fijo sin paginación (`client.rs:352-361`).
2. **Persistencia de discografía objetivo**: no hay tabla `artists`, ni `discogs_artist_id`, ni nada «wanted/missing/gap» (grep exhaustivo vacío, §4 auditoría). `albums` solo tiene `discogs_release_id`/`discogs_master_id` (`0001:19-20`).
3. **Motor de detección de huecos**: nadie cruza discografía externa vs biblioteca. Los mimbres existen (`normalize_key`, master_id, facets).
4. **Orquestador de búsquedas por álbum faltante**: hoy todo es manual, 1 query → 1 click (`SoulseekView.svelte:678-729`). Nada automatiza N búsquedas + elección de grupo + enqueue por álbum.
5. **Raíl sagrado para imports**: el import del pipeline **no pasa por MutationManager ni comprueba los gates** (`organizer.rs:90` sin `ensure_writable`; grep vacío en organizer/pipeline/download_pipeline). Con el default `read_only`, un lote con score ≥ 0.85 importaría igual. **Fisura de seguridad grave** → arreglo mínimo esta noche (lote N6, §8); diseño objetivo en §4.5.
6. **Trazabilidad descarga→álbum**: `downloads.album_id` siempre `None` (`client.rs:646`, `transfer.rs:195`); nadie lo rellena al importar.

### 2.3 Debilidades verificadas relevantes para la feature

- **`is_lossless` por «any»**: basta un FLAC para etiquetar el grupo como lossless (`search.rs:165-167`) → engañoso para elegir copia.
- **`.cue`/`.log`/`.m3u` excluidos del agrupado** (`search.rs:146-148`): una imagen FLAC+CUE encontrada por búsqueda pierde el `.cue` al encolar «el álbum» (el sidecar solo se rescata si ya está en staging, `download_pipeline.rs:251-271`).
- **Lote se procesa con descargas `Failed`/`Cancelled`** si ≥1 quedó en `Staging` (`download_pipeline.rs:141-162`) → puede importarse un álbum incompleto; nadie cuenta pistas vs tracklist. Integridad FLAC solo se verifica en pistas splitteadas (`pipeline.rs:92-100`); lofty lee tags, no valida audio (`organizer.rs:143`).
- **`normalize_key` colapsa ediciones** (strippea `(Remastered)`/`[FLAC]`/`(Deluxe)`, `library.rs:126-133`) y los álbumes legacy tienen `discogs_master_id NULL` → el «ya lo tengo» será aproximado para biblioteca no matcheada.
- **Credenciales Soulseek solo en memoria** (`session.rs:129,186`; grep de persistencia vacío) → un flujo largo no sobrevive a un restart sin re-login manual.
- **Discogs 429 sin retry** (`client.rs:98-102`) → listar una discografía (muchas peticiones) puede abortar en seco.
- **Bus broadcast con `Lagged` descartado en silencio** (`download_pipeline.rs:91`) + **sin límite global de lotes activos** (`download_pipeline.rs:169-174`) → una discografía de 10-20 álbumes multiplicaría lotes; un evento perdido retrasa el pipeline hasta el próximo `scan_pending_batches`.
- **Puertos ofuscados no soportados** (`session.rs:601-618` ignora `obfuscated_port`) → peers tras clientes modernos que solo anuncian puerto ofuscado serán inalcanzables.
- **Estados reservados sin emisor**: `Connecting/Splitting/Matching/Converting/Importing` existen en el CHECK (`0001:99-103`) pero el pipeline nunca los establece (`download_pipeline.rs:282-306`) → la UI no puede mostrar progreso fino del lote.
- **Staging root solo por env** `SOULCRATE_STAGING_DIR` (default `./staging`, `config.rs:54-57`), sin setting en DB.
- **Políticas de import hardcodeadas**: `ReplaceLossyWithLossless`/`Block`, `conversion_profile` siempre `None` (`download_pipeline.rs:486-492`).

## 3. Diseño de la experiencia (UX)

Flujo propuesto, todo dentro de la app de escritorio Tauri (rumbo local, sin servidor):

1. **Vista de artista** (ya existe el artists grid derivado): botón **«Completar discografía»**.
2. **Resolver artista en Discogs**: búsqueda `type=artist` por nombre; si hay ambigüedad (varios candidatos, ANV/alias), **Miguel confirma cuál es** (lista con imágenes/descripciones). Nunca se asume el primer resultado. El vínculo `artista local ↔ discogs_artist_id` se persiste para no volver a preguntar.
3. **Obtener discografía**: `/artists/{id}/releases` paginado, agrupado por **master** (release-groups), con año, título, formatos y país. Caché SQLite reutilizando `discogs_cache`.
4. **Cruce con la biblioteca** → lista de tres estados por álbum:
   - **Lo tengo** (match exacto por `discogs_master_id`, o aproximado por `normalized_key` marcado como «match aproximado — revisar edición»),
   - **Me falta** (candidato a adquisición),
   - **Tengo otra edición** (mismo master, distinta edición/año/formato → se muestra, no se pisa).
5. **Miguel elige qué faltantes buscar** (checkbox por álbum, «todos», filtros: solo lossless, año mínimo, excluir ediciones que ya tiene en otro formato). Confirmación explícita antes de lanzar nada.
6. **Orquestación**: por cada álbum seleccionado, búsqueda Soulseek con plantilla `artista + título` (+ variantes si no hay resultados), espera de agregación, **verificación de completitud del grupo contra la tracklist del master** (nº de pistas, duraciones aproximadas), inclusión de sidecars `.cue`/`.log`, y selección del mejor grupo con scoring extendido (§4.4). Encolado con `batch_id` por álbum.
7. **Progreso visible**: panel de adquisición con estado por álbum (buscando / descargando / en staging / en revisión / importado / fallido), eventos por WS (ya existe el bus), y los estados reservados por fin emitidos (§2.3).
8. **Aprobación e importación por raíl sagrado**: el lote pasa por el pipeline existente (split CUE, matching Discogs, cola de revisión si < 0.85). El import final **respeta los gates** y se registra en bitácora con undo (§4.5). Para discografías, opción de «aprobar álbum por álbum» aunque el matching sea automático (decisión de Miguel, §7).
9. **Cierre**: `wanted_releases` pasa a `imported` con `album_id` y `batch_id`; `downloads.album_id` se rellena; la vista de artista muestra la discografía completa con lo nuevo destacado.

## 4. Arquitectura por capas (piezas nuevas)

### 4.1 L1 — Cliente Discogs de artista (bloqueante)
- Puerto ampliado en `core/src/ports.rs`: `search_artists(name)`, `get_artist_releases(artist_id, page, per_page, sort)`, `get_master(master_id)` (opcional para tracklist).
- Modelos nuevos en `core/src/models/discogs.rs`: `DiscogsArtist`, `ArtistRelease` (role: Main/TrackAppearance/etc., formato, año, país, master_id), `DiscogsMaster` con tracklist.
- Paginación real (`per_page`/`page`) en el cliente; reutilizar rate-limit governor + caché (`client.rs:81-112`).
- **429 con backoff propio** (respetar `Retry-After` si viene; 3 intentos máx.) — hoy aborta en seco.
- Tests con wiremock (patrón existente en `pipeline_e2e.rs`): paginación, caché, 429+retry, roles de artista.

### 4.2 L2 — Esquema de persistencia
- `artist_refs` (o columna en una tabla de artistas derivada): `local_artist_name` (clave normalizada) ↔ `discogs_artist_id`, confirmado por el usuario, fecha.
- `wanted_releases`: `id`, `artist_ref`, `discogs_master_id`, `title`, `year`, `status` (wanted/searching/downloading/staging/review/imported/failed/skipped), `batch_id`, `album_id`, `created_at`, `updated_at`, `error`.
- Migración aditiva (patrón `migrations/000X`), sin tocar datos existentes. `albums.discogs_master_id` ya existe.
- Tests de repositorio + migración (patrón `db/tests/db_integration.rs`).

### 4.3 L3 — Motor de detección de huecos
- Entrada: discografía Discogs (masters) + biblioteca local del artista.
- Match exacto por `discogs_master_id`; fallback `normalize_key(artist, title)` marcado como aproximado.
- **Ediciones**: agrupar por master; si el álbum local matchea el master pero difiere edición/año/formato → estado «tengo otra edición» (no «lo tengo» sin más). Los legacy con master NULL solo pueden matchear aproximado → se marcan para revisión.
- Salida: lista tipada de huecos con confianza de match. Tests unitarios con fixtures (ediciones, remasters, legacy NULL, artistas con nombres plegados).

### 4.4 L4 — Orquestador de adquisición
- Cola de trabajos por álbum (secuencial o concurrencia limitada configurable, §7), reutilizando `client.search` + agregador.
- Plantillas de query: `"{artist} {title}"`, fallback `"{artist} {title} {year}"`, fallback solo título si el artista es Various Artists.
- **Completitud**: comparar nº de ficheros de audio del grupo vs tracklist del master (tolerancia para bonus tracks); grupos incompletos se penalizan o descartan (decisión §7).
- **Sidecars**: al encolar un grupo, incluir `.cue`/`.log`/`.m3u` de la misma carpeta (arregla la exclusión de `search.rs:146-148` en el camino de enqueue, sin cambiar el agrupado de audio).
- **Scoring extendido**: partir de `search.rs:98-126`; arreglar `is_lossless` a «all» (todos los ficheros de audio lossless); añadir completitud y preferencia de formato de Miguel (§7).
- Encolado con `batch_id` por álbum + registro en `wanted_releases` (status searching→downloading).
- **Límite global de lotes activos** (nuevo, p.ej. 2-3) para que una discografía no sature el pipeline; recuperación de `Lagged` con scan periódico (ya existe `scan_pending_batches`, hacerlo periódico además de manual).
- Tests con server/peer falsos (patrón `soulseek_integration/helpers.rs`): orquestación de 2-3 álbumes, grupo incompleto descartado, sidecars incluidos, límite de lotes.

### 4.5 L5 — Raíl sagrado de importación (decisión de diseño)
**Esta noche (N6, arreglo mínimo de seguridad):** `import_album` comprueba `ensure_writable` + raíz `write_enabled` antes de mover nada; `PolicyViolation` si no; el pipeline maneja el error con elegancia (lote a error/revisión). Esto cierra la fisura sin rediseñar el import.

**Diseño objetivo (requiere aprobación, lote futuro):** routear el import final por **MutationManager con `creates`** (`PlannedCreate` ya modelado, `mutations.rs:176-194`):
- Plan kind `discography_import` (o `pipeline_import`) con los ficheros staging→destino, hash xxh3 antes/después, backup del estado previo (para `creates`, deshacer = retirar los ficheros añadidos y sus filas DB), undo completo, entrada en bitácora.
- Ventajas: un solo modelo de seguridad para TODA escritura de biblioteca (ediciones, covers, reorganize, imports), undo uniforme, auditoría uniforme.
- Coste: el organizer deja de escribir DB directamente en el camino de import; el plan de mutación debe cubrir alta de álbum/pistas/FTS5 (hoy `organizer.rs:262-284`) — requiere extensión del motor para `creates` con reindexado. Es el lote más grande de la feature; se planifica aparte tras aprobar el spec.
- **Alternativa intermedia aceptable**: mantener el organizer pero con gates (N6) + entrada manual en bitácora + `downloads.album_id` rellenado. Menos undo, menos superficie. Miguel decide.

### 4.6 L6 — UI (Tauri/Svelte 5, local)
- Vista de artista: panel «Discografía» con badges lo tengo / me falta / otra edición, botón «Completar discografía», diálogo de confirmación de artista Discogs, selección de huecos con filtros.
- Panel de adquisición: progreso por álbum (estados reservados por fin emitidos), acciones pausar/cancelar/reintentar, enlace a la cola de descargas existente.
- Ajustes: preferencias de formato/calidad, concurrencia, política de ediciones, aprobación por álbum, staging root (hoy solo env), credenciales Soulseek persistentes (§7).
- Todo por la doble vía Tauri/HTTP existente (`api/soulseek.ts:18-39` patrón a seguir para los nuevos endpoints).
- Tests vitest de la lógica de vista (patrón lote F/A3).

### 4.7 L7 — Robustez transversal
- **Integridad de audio**: verificación FLAC (decode completo o checksum STREAMINFO) para TODAS las pistas importadas, no solo las splitteadas (`pipeline.rs:92-100` es el patrón a extender). Coste CPU aceptable en la Pi para lotes pequeños; configurable.
- **Completitud post-descarga**: antes de importar, contar pistas vs tracklist del release Discogs; si faltan → revisión humana, nunca import silencioso (arregla `download_pipeline.rs:141-162`).
- **Credenciales persistentes**: decisión de Miguel (§7). Opciones: keyring del SO (Secret Service en Linux), fichero cifrado con clave derivada, o env. Sin persistencia, la feature no sobrevive a restarts.
- **Trazabilidad**: rellenar `downloads.album_id` al importar; `wanted_releases.album_id`; bitácora enlaza plan↔lote↔álbum.

## 5. Lo que NO se hace en esta feature
- No se convierte SoulCrate en servidor ni web (rumbo local Tauri, decisión de Miguel 21:35).
- No se toca el cliente P2P núcleo (protocolo, scheduler, transfer) salvo los arreglos acotados citados (is_lossless, sidecars en enqueue, estados, límite de lotes).
- No se implementa soporte de puertos ofuscados (hueco conocido del protocolo; lote aparte si se quiere).
- No se automatiza nada que escriba en la biblioteca sin gates y sin aprobación humana cuando corresponda.

## 6. Riesgos y mitigaciones (de la auditoría, con dueño)
| Riesgo | Mitigación | Capa |
|---|---|---|
| Import de álbum incompleto (Failed/Cancelled en el lote) | Completitud vs tracklist antes de importar; revisión si falta | L7 |
| FLAC corrupto «completo» pasa (lofty solo lee tags) | Verificación de integridad en todas las pistas | L7 |
| Pérdida de `.cue` en imágenes FLAC+CUE | Sidecars en el enqueue del grupo | L4 |
| Grupo «lossless» engañoso (any) | is_lossless = all | L4 |
| Colapso de ediciones / legacy NULL | Match por master + estado «otra edición» + revisión de aproximados | L3 |
| 429 Discogs aborta la discografía | Backoff + Retry-After + caché | L1 |
| Restart pierde sesión Soulseek | Credenciales persistentes (decisión Miguel) | L7 |
| Saturación de lotes / Lagged perdido | Límite global de lotes + scan periódico | L4 |
| Import sin gates (fisura actual) | N6 esta noche; raíl creates como objetivo | L5 |

## 7. Decisiones que necesita Miguel (pendientes de aprobación)
1. **Formato/calidad preferida**: ¿solo lossless (FLAC/ALAC)? ¿mínimo bitrate para lossy (p.ej. MP3 ≥ 320)? ¿acechar lossy si no hay lossless tras N intentos?
2. **Política de ediciones**: ¿original first, remaster first, o «cualquiera válida»? ¿qué hacer si ya tiene otra edición del mismo master (saltar / ofrecer upgrade)?
3. **Aprobación**: ¿auto-import con matching ≥ 0.85 (como hoy) o **aprobar cada álbum** de una discografía aunque el matching sea bueno? (Recomendación de Olg4: aprobar por álbum en adquisiciones masivas; el matching automático sigue valiendo para descargas sueltas.)
4. **Raíl de import**: ¿MutationManager con `creates` (undo+backup+bitácora uniformes, lote grande) o gates+organizer (intermedio, ya cubierto por N6 esta noche)?
5. **Credenciales Soulseek persistentes**: ¿keyring del SO, fichero cifrado, o seguir manual? (Sin esto, no hay discografías desatendidas.)
6. **Concurrencia**: límite de lotes activos (propuesta: 2) y búsquedas simultáneas (propuesta: 1 álbum a la vez, secuencial).
7. **Completitud**: ¿descartar grupos incompletos o enviarlos a revisión con aviso? (Propuesta: revisión, nunca import silencioso.)
8. **Staging root**: ¿setting en DB además del env? (Propuesta: sí, en Ajustes.)

## 8. Trabajo de esta noche (24-dic, autonomía delegada) — NO es la feature
- **N1** ✅ auditoría read-only completa (este spec se apoya en ella).
- **N1.5** 🔄 arreglo del último fallo de CI (test de volumen: headless sin dbus + sondeo acotado).
- **N6** ⏳ **fisura de seguridad**: gates de escritura en `import_album` (arreglo mínimo de §4.5) + tests read_only/raíz-deshabilitada. Prioridad máxima tras CI.
- **N3** ⏳ coherencia undo↔incidencias: reabrir por huella tras deshacer una corrección de salud (run_instant best-effort).
- **N2** ✅ verificado: `files_read=0` en audit instantáneo es por diseño (solo SQL, sin I/O al NAS, `audit/mod.rs:169-181`). No es bug.
- **N5** ⏳ verificación headless de la UI en la Pi (chromium + daemon + vite, raíz de prueba, nunca NAS).
- Arreglos pequeños candidatos si hay tiempo: `is_lossless` any→all, sidecars `.cue` en enqueue (ambos con tests; son precursores de L4).
- **La feature «Completar discografía» NO se implementa esta noche.** Solo este spec + los arreglos de seguridad/coherencia citados. El plan de lotes (F1…F6) se escribirá tras la aprobación de Miguel.

## 9. Fases propuestas (BORRADOR — solo tras aprobación)
- **F1**: L1 cliente Discogs de artista + modelos + paginación + 429 retry + tests wiremock.
- **F2**: L2 esquema (artist_refs, wanted_releases) + L3 motor de huecos + tests.
- **F3**: L4 orquestador + scoring extendido + sidecars + is_lossless + límite de lotes + tests con peers falsos.
- **F4**: L5 raíl de import según decisión §7.4 + trazabilidad album_id + tests.
- **F5**: L6 UI (vista artista, panel adquisición, ajustes) + vitest.
- **F6**: L7 robustez (integridad FLAC, completitud, credenciales según §7.5) + tests.
Cada fase con puertas: fmt + clippy pedantic + tests workspace verdes, commits atómicos, push verificado, CI verde.

---

*Generado en la noche del 24-dic-2026 bajo la libertad delegada por Miguel. Todas las citas del estado actual provienen de la auditoría N1 (modo lectura, sin builds ni red). Las decisiones de §7 son suyas; las recomendaciones de Olg4 están marcadas como propuestas.*