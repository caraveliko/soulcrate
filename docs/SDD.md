# Software Design Document (SDD) — SoulCrate

## 1. Visión Arquitectónica y Flujo Principal

**SoulCrate** es un monolito modular orientado a eventos (*Clean Architecture*) donde toda la lógica de negocio vive en *crates* de Rust independientes de la interfaz. Esto permite operar la plataforma en dos modos con el mismo núcleo:
- **Modo Escritorio:** Binario **Tauri v2** (frontend **Svelte 5**) que embebe el núcleo directamente.
- **Modo Headless / Daemon:** Binario ligero (`soulcrate-daemon`) con servidor HTTP/WebSocket (`axum`) para uso remoto / NAS.

### Pipeline Principal
`Descarga Soulseek (/staging, .soulcrate.part)` -> `Split FLAC+CUE (si aplica)` -> `Consulta Discogs v2 (governor 60 req/min + caché SQLite)` -> `Scoring (0.0-1.0)` -> `(Auto-Tag >= 0.85 o Cola de Revisión Manual < 0.85)` -> `Conversión opcional por perfil (FFmpeg, bloqueo lossy->lossless)` -> `Movimiento atómico (xxh3_64) + Detección duplicados (normalized_key / discogs_master_id)` -> `Indexación SQLite WAL + FTS5` -> `EventBus::AlbumAdded`.

## 2. Decisiones Arquitectónicas Aprobadas
1. **Reproductor (`crates/player`):** Decodificación con `symphonia` hacia un *ring buffer* lock-free (`ringbuf`) consumido por un hilo dedicado de `cpal` (con `rubato` ante cambios de *sample rate*), sin `rodio`, para garantizar *gapless*, *seeking* exacto y *ReplayGain*.
2. **Sincronización FTS5:** Triggers automáticos en `tracks`, `albums` y `album_tags` (`AFTER INSERT` / `AFTER DELETE`) para mantener `library_fts.tags_text` siempre consistente.
3. **Detección de duplicados *lossy -> lossless*:** Columna indexada `albums.normalized_key` + cruce por `discogs_master_id`.
4. **Reanudación Soulseek:** Columna `downloads.resume_offset_bytes` y ficheros temporales `.soulcrate.part`.
5. **Persistencia (`crates/db`):** `sqlx::query` / `sqlx::query_as` (sin macros `query!` en compilación) validados por suite TDD sobre SQLite `:memory:` y archivos `WAL`.
6. **Frontend Fase 5:** **Svelte 5** sobre Tauri v2 para renderizado eficiente de bibliotecas de +50.000 pistas.

## 3. Estructura del Cargo Workspace

```text
soulcrate/
├── Cargo.toml
├── docs/SDD.md
├── migrations/0001_initial_schema.sql
├── fixtures/
└── crates/
    ├── core/       # Dominio puro, EventBus, traits (puertos), errores
    ├── db/         # SQLite WAL + FTS5, repositorios, caché Discogs
    ├── library/    # Watcher (notify), lofty, plantillas, movimiento atómico, duplicados
    ├── player/     # [Fase 2] symphonia + cpal + ringbuf + rubato + souvlaki
    ├── converter/  # [Fase 2] FFmpeg worker pool + splitter FLAC+CUE
    ├── tagger/     # [Fase 3] Discogs v2 + governor + strsim scoring
    ├── soulseek/   # [Fase 4] Protocolo binario TCP Soulseek
    ├── daemon/     # [Fase 4-5] Headless daemon + axum REST/WS + pipeline
    └── ui/         # [Fase 5] Tauri v2 + Svelte 5
```

## 4. Plan de Fases (SDD + TDD)
- **Fase 1:** `core`, `db`, `library` (DB WAL+FTS5, `lofty`, plantillas, movimiento atómico `xxh3_64`, duplicados, scanner/watcher).
- **Fase 2:** `player` (`symphonia` + `cpal` + `ringbuf` + `souvlaki`) + `converter` (FFmpeg + FLAC+CUE + guardia *lossy -> lossless*).
- **Fase 3:** `tagger` (Discogs API v2 + `governor` + caché SQLite + scoring `strsim` + cola revisión manual).
- **Fase 4:** `soulseek` (codec binario TCP, colas con `resume_offset_bytes`, reintentos, `CancellationToken`) + pipeline E2E.
- **Fase 5:** `daemon` (`axum` REST/WS) + `ui` (Tauri v2 + Svelte 5).

## 5. Seguridad de mutaciones de biblioteca (Fases 4.1 / 4.2)

Toda mutación de archivos existentes (etiquetas, conversiones, acciones, carátulas, Discogs, auto-etiquetado y reorganización) sigue el flujo:

`preview (plan persistido)` → `confirmación explícita con diff` → `apply(plan_id)` → `backup + escritura atómica + reindexado`.

- **Modo global `library_write_mode`**: por defecto `read_only`; requiere desbloqueo explícito (`approval_required`) y afecta también a `undo`.
- **Permisos por raíz**: `library_roots.write_enabled` empieza en `0`; toda ruta mutada o creada debe caer dentro de una raíz habilitada (comparación canonicalizada para evitar escapes por symlinks). El permiso se gestiona en `Salud → Seguridad` o vía `PUT /api/library/roots/write`.
- **Planes inmutables**: `mutation_plans` + `mutation_files` en SQLite. El preview guarda tamaño, `mtime_ns` y hash XXH3; el apply revalida tamaño/`mtime` y **reverifica el hash** antes de copiar/escribir. Un plan solo se aplica una vez.
- **Escritura segura**: copia byte a byte a `<backup_root>/<plan_id>/` con verificación de hash, edición sobre archivo temporal en el mismo directorio conservando extensión/permisos, validación con `lofty`, `fsync` y `rename` atómico; rollback si falla el lote.
- **Undo persistente**: basado en el journal SQLite y los backups; verifica `after_hash` para no pisar cambios externos y restaura bytes exactos. Al completarse elimina el backup del plan y las cargas temporales asociadas.
- **Retención de backups**: `mutation_backup_retention_days` (30 por defecto, máx. 3650). `prune_backups` limpia staging, planes deshechos, huérfanos y planes aplicados/fallidos que superen la retención (pasando a estado `expired`, ya no deshacibles). Se ejecuta tras apply/undo y manualmente vía `POST /api/library/safety/prune`.
- **UI**: barra global de bloqueo, panel de raíces y retención en `Salud`, auditoría con undo por plan y diálogo compartido (`ConfirmHost`) con detalle de cambios en lugar de `window.confirm`.

## 6. Soulseek: flujo automático y cobertura de protocolo

- **Pipeline automático de descargas**: `DownloadPipelineService` escucha `DownloadStateChanged`, agrupa descargas por `batch_id`, espera a que el lote termine con al menos un fichero en `Staging`, aísla los archivos en `<staging_root>/.soulcrate-batches/<batch_id>/` y ejecuta `PipelineOrchestrator::process_batch` (split FLAC+CUE, Discogs, auto-tag/revisión, conversión e importación). El resultado actualiza el estado de las descargas (`Completed`, `NeedsReview` o `Failed`). `POST /api/soulseek/downloads/process` y el botón «Procesar staging» reanudan lotes pendientes; `resolve_review` etiqueta con el release elegido (`complete_with_release`) o marca el lote como fallido.
- **Cancelación sin carreras**: la cancelación de descarga solo cancela el `CancellationToken`; el scheduler persiste el estado terminal y `transfer.rs` deja de escribir estados intermedios espurios.
- **Búsquedas entrantes**: `UserSearch`/`RoomSearch` del servidor se responden automáticamente con los shares locales (anti-leecher + `FileSearchResponse` directo por `P`). `RoomSearch` saliente se expone en `POST /api/soulseek/rooms/{room}/search` y en la UI de salas.
- **Red distribuida automática**: al conectar se envía `HaveNoParent(true)` + `AcceptChildren(true)`; ante `PossibleParents` se intentan hasta 3 candidatos por `D` y el primero que envía `DistribSearch` con `BranchLevel`/`BranchRoot` se adopta como padre (`HaveNoParent(false)`), retransmitiendo nivel/raíz a los hijos. Si el padre cae se vuelve a pedir padre al servidor. Las búsquedas distribuidas se deduplican por `usuario:token` durante 120 s.
- **Compartidos**: `SharedIndex::rebuild_with_attrs` añade atributos (`bitrate`, `duration`, `sample rate`, `bit depth`) a partir de la tabla `tracks`. Las carpetas compartidas se persisten en `app_settings.soulseek_shared_dirs` y se reindexan automáticamente en cada conexión; `SharedFoldersFiles` se reenvía al servidor.
- **Subidas**: tras completar una subida se envía `SendUploadSpeed` con la velocidad media; al desconectar se cancelan subidas activas y se vacía la cola.
- **Presencia y anti-leecher configurables**: `away` se persiste (`soulseek_away`) y se reenvía como `SetStatus` en cada (re)conexión. La configuración anti-leecher (`GET/PUT /api/soulseek/anti-leecher`, panel en la UI) se persiste como JSON en `app_settings.soulseek_antileecher` y se aplica al conectar. El perfil de `UserInfoResponse` puede personalizarse con `app_settings.soulseek_profile_description`.
- **Historial social**: al conectar se ejecuta la retención automática (`soulseek_history_retention_days`, 90 días por defecto; `0` la desactiva) que poda mensajes privados, de sala, directorio de salas y subidas terminadas antiguas.
- **Exploración de usuarios**: `GET /api/soulseek/users/{username}/browse` y botón «Explorar» en contactos/salas muestran los archivos del peer y permiten encolarlos; los badges de no leídos marcan chats privados y salas con mensajes nuevos.
