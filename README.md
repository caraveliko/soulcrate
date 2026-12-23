# SoulCrate

Modular music library manager, gapless audio player, Discogs auto-tagger, and Soulseek P2P client built in Rust.

SoulCrate runs in two modes from the same core workspace:

- **Desktop App:** Tauri v2 + Svelte 5 UI embedding the Rust core directly.
- **Headless Daemon:** `soulcrate-daemon` HTTP/WebSocket server (`axum`) for remote or NAS setups.

## Features

- **Library & Indexing:** Incremental filesystem scanning (`notify`), metadata reading/writing (`lofty`), template-based organization, `xxh3_64` hashing, duplicate detection (`normalized_key` / `discogs_master_id`), and SQLite WAL + FTS5 search.
- **Safe Mutations:** All file-modifying operations follow an explicit `preview` → `confirm` → `apply` flow with `library_write_mode` (`read_only` by default), per-root write permissions, immutable SQLite mutation plans, verified backups, atomic renames, persistent undo, and configurable backup retention.
- **Audio Player:** `symphonia` decoding into a lock-free `ringbuf` consumed by a dedicated `cpal` thread with `souvlaki` OS media controls for gapless playback, seeking, and DSP.
- **Converter:** FFmpeg worker pool and FLAC+CUE sheet splitter with guards against lossy-to-lossless transcoding.
- **Discogs Auto-Tagger:** Rate-limited Discogs API v2 client (`governor` + SQLite cache) with `strsim` release scoring and a manual review queue.
- **Soulseek P2P:** Native binary TCP protocol implementation with resumable downloads (`.soulcrate.part` + `resume_offset_bytes`), automatic download-to-library pipeline, distributed network handling, shared folders, uploads, rooms, private messages, browse, and configurable anti-leecher rules.

## Workspace Layout

```text
soulcrate/
├── Cargo.toml
├── docs/SDD.md                 # Software Design Document (Spanish)
├── migrations/                 # SQLite WAL + FTS5 migrations
├── fixtures/                   # Audio & cover test fixtures
└── crates/
    ├── core/                   # Domain models, EventBus, traits (ports), errors
    ├── db/                     # SQLite WAL + FTS5 repositories & Discogs cache
    ├── library/                # Scanner, watcher, lofty tags, organizer, safe mutations
    ├── player/                 # symphonia + cpal + ringbuf + souvlaki player
    ├── converter/              # FFmpeg converter & FLAC+CUE splitter
    ├── tagger/                 # Discogs v2 client, rate limiter, scoring, auto-tagger
    ├── soulseek/               # Soulseek P2P binary protocol, transfers & social
    ├── daemon/                 # Headless axum HTTP/WS daemon & download pipeline
    └── ui/                     # Tauri v2 + Svelte 5 desktop frontend
```

## Prerequisites

- **Rust** `1.85+` (Edition 2024)
- **Bun** (for the Svelte 5 / Vite frontend in `crates/ui`)
- **FFmpeg** (runtime dependency for audio conversion and CUE splitting)
- **System libraries (Linux):** ALSA (`libasound2-dev`), WebKit2GTK & GTK3 (for Tauri desktop builds)

## Getting Started

### Run tests

```bash
cargo test --workspace --exclude soulcrate-ui
```

### Run the headless daemon

```bash
cargo run -p soulcrate-daemon
```

Environment variables:

| Variable | Default | Description |
| --- | --- | --- |
| `SOULCRATE_BIND` | `127.0.0.1:8787` | HTTP/WebSocket bind address |
| `SOULCRATE_DB_PATH` | `./soulcrate.db` | Path to the SQLite database |
| `DISCOGS_TOKEN` | *(unset)* | Optional Discogs personal access token |
| `RUST_LOG` | `info` | `tracing` log filter |

### Frontend development

```bash
cd crates/ui
bun install
bun run check
bun run build
```

For the full desktop app, use the Tauri v2 CLI (`tauri dev` / `tauri build`) from `crates/ui`.

## Documentation

See [docs/SDD.md](docs/SDD.md) for the detailed architecture document, mutation safety model, and Soulseek protocol notes.

## Code Quality

The workspace enforces:

- `unsafe_code = "forbid"`
- `clippy::all` and `clippy::pedantic` warnings
- `clippy::unwrap_used = "deny"` and `clippy::expect_used = "deny"`

## License

Dual-licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.
