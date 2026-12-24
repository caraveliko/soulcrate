# Handoff de desarrollo — SoulCrate (24-dic-2026, tarde)

Prompt de continuidad para el agente que retoma el desarrollo. Escrito por Olg4 tras la ventana nocturna autónoma (02:40–04:13) y el cierre diurno de pendientes (13:19–13:51). Todo lo afirmado aquí está verificado en código, CI o informes del repo; si algo no cuadra con el repo, **manda el repo**: anota la desviación y sigue.

---

## 0. Tu misión

Retomar el desarrollo de SoulCrate donde lo dejamos: el próximo gran trabajo es la **función estrella «Completar discografía»** (adquisición Soulseek guiada por Discogs), cuyo spec está escrito y **esperando la aprobación de Miguel** (8 decisiones, §7 del spec). Sin esa aprobación no se implementa la feature. Mientras tanto hay backlog menor (§8). Trabajas para Miguel, en **español de España**, con criterio propio pero sin saltarte sus reglas.

## 1. Producto y rumbo (no negociable)

- SoulCrate es una **app de escritorio LOCAL** para Linux: **Tauri v2 + Svelte 5** de frontend, workspace **Rust** de backend. **NO es un servidor ni una web app** (decisión explícita de Miguel, 21-dic). El daemon HTTP existe como adaptador y para desarrollo headless, no como producto.
- Gestiona la biblioteca musical de Miguel (está en un NAS Synology, ~72.000 pistas) y su función diferencial es la **adquisición P2P por Soulseek**: bajar álbumes que faltan de un artista o completar discografías enteras.
- **La biblioteca es SAGRADA**: cualquier cambio en archivos o tags requiere aprobación de Miguel o el raíl de respaldo/restauración (planes de mutación con backup xxh3 + undo). Los backups viven en el almacenamiento local donde corre SoulCrate, **nunca en el NAS**. La música tiene copia en Google Drive; no hace falta diseñar para fallos del NAS.
- El cliente Soulseek ya es maduro: login, búsqueda, browse, descargas con resume, scheduler con semáforos y token-bucket, anti-leecher, salas/chat/contactos, uploads. No se reescribe.

## 2. Estado actual (verificado a 24-dic ~14:30)

- Repo canónico: **github.com/caraveliko/soulcrate**, rama `main`. Copia de trabajo en la Pi: `~/proyectos/soulcrate`. HEAD al escribir esto: `5bc1b3b` (local == remoto, árbol limpio).
- **CI verde** en todos los heads de código recientes (último verificado: `6bcde8d`, run 51588394645, ambos jobs success). El CI corre: Rust fmt/clippy/test (workspace excluyendo `soulcrate-ui`) + frontend check/build/vitest/**svelte-check**.
- Puertas locales finales: **203 tests Rust / 0 fallos**, vitest **33/33**, svelte-check **0 errores / 0 warnings**, clippy solo 3 warnings preexistentes (mockall sin uso, `map_unwrap_or`, struct con >3 bools).
- Lee ANTES de tocar nada, en este orden:
  1. `docs/informes/2026-12-24-noche.md` — qué se hizo de noche, hallazgos y capturas de la UI.
  2. `docs/informes/2026-12-24-dia.md` — cierre de pendientes diurnos (PC verde, lotes D1/D2).
  3. `docs/specs/2026-12-24-discography-completion-design.md` — **el spec de la función estrella** (estado actual auditado con citas fichero:línea, diseño L1–L7, 8 decisiones, fases F1–F6).
  4. `crates/core/src/ports.rs` — los 9 puertos del núcleo.

### Cadena de commits reciente (qué hizo cada uno)
- `bbe1714` player headless sin dbus (souvlaki bloqueaba el CI sin bus de sesión).
- `3a549ed` spec BORRADOR de completar discografía.
- `1bca7e4` **gates de escritura en `import_album`**: el pipeline respeta la biblioteca sagrada (doble pasada sin efectos parciales; `PolicyViolation` → lote Failed + SystemError).
- `13ba7e4` **coherencia undo↔incidencias**: deshacer una corrección de tags reabre la incidencia por huella (`run_instant` best-effort tras undo exitoso), en el handler HTTP y en el comando Tauri. Espejo Tauri **compile-verificado en el PC** (clippy EXIT=0, test 1/0).
- `40fc964` Soulseek: `group_is_lossless` = todos los audios lossless (no «any») + `sidecars` `.cue/.log/.m3u` por grupo de álbum; «Descargar álbum» encola audio+sidecars; ruta CUE+FLAC verificada e2e.
- `64cad52`/`fc5aad0`/`7bf1459` (D1): 13 errores de svelte-check corregidos (incluido **bug real de runtime**: imports de `TagConvertersPanel`/`TagDiscogsPanel` que faltaban → ReferenceError en producción), svelte-check añadido al CI, checkout@v5.
- `5c91e5e`/`86c0787`/`509ee00`/`6bcde8d` (D2): copy «Escanear NAS»→«Escanear», puerto configurable `VITE_DAEMON_HTTP`, columna «Códec» muestra el codec real de la pista (el `format` de la fila es el del álbum, denormalizado por diseño), fixture `sample.mp3` re-etiquetado («Track Two», pista 2).

## 3. Arquitectura que debes entender

**Hexagonal (ports & adapters) literal**, con flavor clean architecture:

- `crates/core` = dominio: modelos, eventos (`events.rs`), errores y **`ports.rs` con 9 traits-puerto**: `LibraryRepository`, `MetadataStore`, `FileOrganizer`, `AudioPlayer`, `AudioConverter`, `DiscogsClient`, `ReleaseMatcher`, `SoulseekClient`, `AuditRepository`. **Core no depende de ningún otro crate**; todas las dependencias apuntan hacia dentro.
- Adaptadores driven: `db` (SqliteDb implementa LibraryRepository + AuditRepository; patrón repository, FTS5), `library` (LoftyMetadataStore para tags, LibraryOrganizer para ficheros; además servicios de dominio: tag_editor, reorganizer, play_tracker, motor de mutaciones, policy, auditoría), `player` (NativeAudioPlayer, con modo headless), `converter` (FfmpegConverter), `soulseek` (NativeSoulseekClient), `tagger` (DiscogsHttpClient con rate-limit 60 rpm + caché SQLite, DefaultReleaseMatcher).
- `daemon` = **composition root** (`main.rs` cablea `Arc<dyn Puerto>`) + adaptador de entrada HTTP (axum, `api/`, CORS permisivo) + `download_pipeline.rs` (orquestación por lotes).
- `ui/src-tauri` = **segundo adaptador de entrada** (comandos Tauri) sobre el mismo núcleo; `ui/` = Svelte 5. Todo endpoint nuevo va por la **doble vía Tauri/HTTP** (patrón en `api/soulseek.ts`).
- Config del daemon por env: `SOULCRATE_BIND` (default 127.0.0.1:8787), `SOULCRATE_DB_PATH`, `SOULCRATE_CACHE_DIR`, `SOULCRATE_BACKUP_DIR`, `SOULCRATE_STAGING_DIR`. Frontend: `VITE_DAEMON_HTTP` (default http://127.0.0.1:8787; el WS se deriva).

**Conceptos de dominio clave:**
- **Motor de mutaciones** (`library/src/mutations/`): planes propose→preview→apply→undo, backups xxh3, bitácora. `creates` ya modelado (`PlannedCreate{path, source_file}`) pero el raíl completo de import por MutationManager es diseño objetivo pendiente de aprobación (spec §4.5).
- **Gates de escritura** (`mutations/policy.rs`): `resolve_write_mode`, `ensure_write_mode_allows`, `ensure_paths_under_writable_roots`. Global `library_write_mode` (default **read_only**, UI fail-closed) + `write_enabled` por raíz (default 0). Los comparten mutaciones e import. Mensajes de política en español.
- **Auditoría de tags** (`library/src/audit/`): `run_instant` es SQL puro sobre lo escaneado (no lee ficheros); las incidencias se reabren por huella (`upsert_issue`, ON CONFLICT fingerprint). La salud de tags es **desktop-only** (Tauri); en navegador puro degrada con mensaje claro.
- **Pipeline de descarga** (`daemon/src/download_pipeline.rs` + `pipeline.rs`): staging → aislamiento `.soulcrate-batches/<batch_id>` → split CUE+FLAC (`find_cue_and_flac`→`split_flac_cue`) → matching Discogs → cola de revisión humana si score < 0.85 → import con gates. Dedupe por `normalized_key`/`discogs_master_id` con políticas Skip/ReplaceLossyWithLossless/KeepBoth.
- **Agregador Soulseek** (`soulseek/src/search.rs`): agrupa por (usuario, carpeta), scoring heurístico (bonus lossless solo si TODO el audio es lossless), TTL 30 min, tope 500 grupos; cada `AlbumSearchGroup` lleva `sidecars` (no-audio de la misma carpeta).

## 4. Entornos de trabajo

**Raspberry Pi 5 (donde vive este repo de trabajo, `~/proyectos/soulcrate`):**
- Compila y testea el core/daemon y el frontend; **NO puede compilar `soulcrate-ui`** (aarch64 sin cabeceras glib dev) ni ejecutar la GUI Tauri (sin entorno gráfico). El CI también excluye `soulcrate-ui`.
- Rust: `source ~/local-deps/env.sh` ANTES de cualquier comando cargo. Sin sudo. RAM ~7,7 GiB **sin swap**: no apiles builds (una sola instancia de agente de código a la vez).
- Frontend: bun (`export PATH="$HOME/.bun/bin:$PATH"`), vite en puerto 1420 strictPort. **Ojo: vite enlaza solo `::1`** → acceder por `http://localhost:1420`, no por 127.0.0.1.
- **El puerto 8787 lo ocupa hermes-webui** (infraestructura de Hermes, NO tocar). Para pruebas del daemon usa otro puerto (p. ej. 8788) + `VITE_DAEMON_HTTP=http://127.0.0.1:8788` al lanzar vite. Ya no hace falta parchear `transport.ts`.
- Verificación de UI sin PC (receta completa ejercitada, ver informe noche §N5): `cargo build -p soulcrate-daemon` → lanzarlo con app-data TEMPORAL (env vars) y raíz de prueba con `fixtures/` → vite → navegador headless → registrar raíz y escanear por API (`POST /api/library/roots` `{root_path,label}` → `POST /api/library/scan` `{root}` → `GET /api/library/albums`). Salud: `GET /api/health`.
- Auth git: helper de gh configurado (`gh auth setup-git`); push normal funciona. Cambios en `.github/workflows/` requieren PAT con scope `workflow` (usado en D1; está en el entorno de Hermes, no lo imprimas ni lo commitees).

**PC C0nr4D (Arch/Omarchy + Hyprland, IP 192.168.1.190):**
- Es la máquina objetivo del producto: ahí corre la GUI Tauri real con la biblioteca del NAS. cargo/rustc en `/usr/bin` (paquete Arch). Repo sincronizado desde la Pi por SSH.
- Puertas extra que SOLO se pueden verificar aquí: `cargo clippy -p soulcrate-ui --no-deps --all-targets` y `cargo test -p soulcrate-ui`. El PC no está siempre encendido: si no responde, no bloquees el trabajo por ello.
- rustfmt del repo alineado a 1.11 (rustc 1.100.1 de la Pi/CI); si el toolchain del PC difiere, cuidado con diffs de fmt.

## 5. Reglas innegociables

1. **NAS y biblioteca sagrados**: en tests y runs autónomos, SIEMPRE raíces temporales (TempDir) y fixtures del repo. Nunca escrituras reales en el NAS sin aprobación explícita de Miguel en el turno.
2. **Sin descargas P2P reales ni login Soulseek real** en pruebas/autonomía. Sin credenciales nuevas persistentes por iniciativa propia.
3. **No debilitar ni borrar tests ni aserciones existentes**; los arreglos fortalecen tests. 0 `ts-ignore`, 0 `#[allow]` nuevos para silenciar lints.
4. Lints del workspace: edition 2024, rust-version 1.85, `unsafe_code = forbid`, clippy pedantic, `unwrap_used`/`expect_used` deny. No se relajan.
5. **Todo en español**: mensajes al usuario, mensajes de política, commits (convencionales: `feat/fix/test/docs/ci(scope): …`), informes y prompts.
6. Todo lo que necesitas está en el repo local: **sin web search/fetch ni herramientas que requieran confirmación interactiva** durante los lotes.
7. Si un enfoque falla 2 veces seguidas: para, lee el error completo, comprueba rutas/permisos y cambia de enfoque. No reintentes lo mismo en bucle.
8. **exit 0 ≠ puertas verdes**: los self-reports se verifican re-ejecutando las puertas y leyendo el diff. Un commit no se sube sin puertas verdes comprobadas.
9. Push siempre verificado: `git ls-remote origin main` == HEAD local. CI vigilado hasta conclusión (ambos jobs).

## 6. Puertas de calidad (comandos exactos)

En la Pi, desde `~/proyectos/soulcrate` con `source ~/local-deps/env.sh`:
```bash
cargo fmt --all -- --check
cargo clippy --workspace --exclude soulcrate-ui --all-targets   # 3 warnings preexistentes tolerados; 0 nuevos
cargo test --workspace --exclude soulcrate-ui                    # 203 passed / 0 failed (baseline)
cd crates/ui
bun run check && bun run build && bunx vitest run                # 33/33 baseline
bunx svelte-check --threshold error                              # 0 errores (ya está en el CI)
```
En el PC, además: `cargo clippy -p soulcrate-ui --no-deps --all-targets` y `cargo test -p soulcrate-ui`.
Cuenta de tests: suma los `test result:` de cargo; no te fíes de un número heredado sin re-ejecutar.

## 7. Trabajo inmediato: el spec y las 8 decisiones

El spec (`docs/specs/2026-12-24-discography-completion-design.md`) está en BORRADOR. **Primer paso: presentar las 8 decisiones de §7 a Miguel y recoger su aprobación** (una a una o en bloque, como él prefiera). Resumen con las recomendaciones ya hechas:

1. **Formato/calidad**: ¿solo lossless? ¿mínimo bitrate lossy (p. ej. MP3 ≥ 320)? ¿aceptar lossy tras N intentos sin lossless?
2. **Ediciones**: ¿original first / remaster first / cualquiera válida? Si ya tiene otra edición del mismo master: ¿saltar u ofrecer upgrade?
3. **Aprobación**: ¿auto-import con matching ≥ 0.85 o aprobar cada álbum en adquisiciones masivas? (Recomendación: por álbum en discografías; automático en descargas sueltas.)
4. **Raíl de import**: ¿MutationManager con `creates` (undo+backup+bitácora uniformes; lote grande) o gates+organizer (intermedio, ya implementado en `1bca7e4`)?
5. **Credenciales Soulseek persistentes**: ¿keyring del SO (Secret Service), fichero cifrado o seguir manual? Sin esto no hay discografías desatendidas.
6. **Concurrencia**: lotes activos (propuesta: 2) y búsquedas simultáneas (propuesta: secuencial, 1 álbum a la vez).
7. **Completitud**: ¿descartar grupos incompletos o enviarlos a revisión? (Propuesta: revisión; nunca import silencioso.)
8. **Staging root**: ¿setting en DB además del env? (Propuesta: sí, en Ajustes.)

Aprobadas las decisiones: escribir el plan de lotes y ejecutar las fases **F1–F6** del spec (§9), en orden, con puertas y commits atómicos por fase:
- F1: cliente Discogs de artista (puerto ampliado, paginación, 429 con backoff, wiremock).
- F2: esquema `artist_refs` + `wanted_releases` (migración aditiva) + motor de huecos (match por master, «tengo otra edición», legacy NULL → aproximado).
- F3: orquestador de adquisición (queries por álbum, completitud vs tracklist, scoring extendido, límite global de lotes, scan periódico anti-Lagged).
- F4: raíl de import según decisión 4 + trazabilidad (`downloads.album_id`, `wanted_releases.album_id`).
- F5: UI (vista artista con badges, panel de adquisición, ajustes) por doble vía Tauri/HTTP + vitest.
- F6: robustez (integridad FLAC en todas las pistas, completitud post-descarga, credenciales según decisión 5).

## 8. Backlog secundario (si hay hueco, o antes de F1 si Miguel lo pide)

- Micro-lote: `fixtures/sample.m4a` sigue con «Track One»/pista 1 (igual que el flac); re-etiquetar como se hizo con el mp3 (`ffmpeg -c copy`, audio intacto) y actualizar el test dependiente si lo hay.
- Los 3 warnings preexistentes de clippy (mockall sin uso en workspace deps, `map_unwrap_or`, struct con >3 bools): limpieza menor, sin cambiar semántica.
- Hallazgos N1 NO corregidos aún (todos cubiertos por F1–F6, no duplicar): lote incompleto importable (`download_pipeline.rs:141-162`), `Lagged` descartado (`:91`), sin límite global de lotes (`:169-174`), `downloads.album_id` siempre None, credenciales solo en memoria, Discogs 429 sin retry, estados reservados sin emisor (Connecting/Splitting/Matching/Converting/Importing), puertos ofuscados no soportados (fuera de alcance declarado), políticas de import hardcodeadas.

## 9. Flujo de trabajo esperado

1. Un lote a la vez, acotado y con prompt claro (si delegas en un ejecutor de código, le das el contexto del repo y las reglas de §5; nada de herramientas externas).
2. Antes de commitear: lee el diff completo, comprueba que no se debilitó ningún test, re-ejecuta las puertas de §6.
3. Commit atómico en español → push → `ls-remote` == HEAD → vigilar CI hasta conclusión (ambos jobs). Si rojo: leer el log entero, arreglar, repetir; no dejar rojos pendientes.
4. Documenta lo hecho en `docs/informes/` (patrón de los informes noche/día) y mantén el spec actualizado con las decisiones aprobadas (fecha y autor).
5. Informa a Miguel en español, con honestidad: lo verificado se dice verificado; lo no verificado se etiqueta como tal. Nada de inventar resultados.

---

*Contexto de producto en una frase: SoulCrate es el crate donde la música de Miguel vive segura y se completa sola — con él siempre al mando de cada escritura. Cuídalo.* 🖤
