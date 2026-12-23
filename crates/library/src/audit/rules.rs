//! Reglas puras del audit instantáneo (spec 2026-12-23 §3).
//!
//! Cada regla recibe filas SQL planas (`AuditTrackRow` / `AuditAlbumRow`) y
//! devuelve hits; sin I/O ni estado. Los stubs se sustituyen por la
//! implementación real en las tareas B2–B7.

use super::RuleHit;
use soulcrate_core::{AuditAlbumRow, AuditSeverity, AuditTrackRow, EntityKind};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Placeholders de identidad reconocidos (spec §3 R01, case-insensitive).
const PLACEHOLDERS: &[&str] = &[
    "unknown artist",
    "unknown album",
    "untitled",
    "no title",
    "artista desconocido",
    "desconocido",
];

fn is_placeholder(value: &str) -> bool {
    let v = value.trim().to_lowercase();
    if v.is_empty() {
        return true;
    }
    if PLACEHOLDERS.contains(&v.as_str()) {
        return true;
    }
    // "track 01", "track 1", "Track 12"
    if let Some(rest) = v.strip_prefix("track ") {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    false
}

/// R01: identidad ausente o placeholder (critical).
#[must_use]
pub fn r01_missing_identity(tracks: &[AuditTrackRow]) -> Vec<RuleHit> {
    let mut hits = Vec::new();
    for t in tracks {
        for (field, value) in [("title", &t.title), ("artist", &t.artist)] {
            if is_placeholder(value) {
                hits.push(RuleHit {
                    rule_id: "R01",
                    severity: AuditSeverity::Critical,
                    entity_kind: EntityKind::Track,
                    entity_id: t.id,
                    observed: format!("{}:{}", t.id, field),
                    evidence: serde_json::json!({
                        "field": field,
                        "value": value,
                        "file_path": t.file_path,
                    }),
                });
            }
        }
    }
    hits
}

/// R02: año ausente en el álbum (warning). `year IS NULL AND release_date IS NULL`.
#[must_use]
pub fn r02_year_missing(albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    albums
        .iter()
        .filter(|a| a.year.is_none() && a.release_date.is_none())
        .map(|a| RuleHit {
            rule_id: "R02",
            severity: AuditSeverity::Warning,
            entity_kind: EntityKind::Album,
            entity_id: a.id,
            observed: a.id.to_string(),
            evidence: serde_json::json!({"album": a.title, "root_path": a.root_path}),
        })
        .collect()
}

/// R03: carátula ausente en el álbum (warning). `cover_path IS NULL`.
#[must_use]
pub fn r03_cover_missing(albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    albums
        .iter()
        .filter(|a| a.cover_path.is_none())
        .map(|a| RuleHit {
            rule_id: "R03",
            severity: AuditSeverity::Warning,
            entity_kind: EntityKind::Album,
            entity_id: a.id,
            observed: a.id.to_string(),
            evidence: serde_json::json!({"album": a.title, "root_path": a.root_path}),
        })
        .collect()
}

/// R04: numeración rota por (álbum, disco) con ≥2 pistas (warning):
/// `track_number` duplicado o huecos en 1..max.
#[must_use]
pub fn r04_numbering(tracks: &[AuditTrackRow]) -> Vec<RuleHit> {
    let mut groups: BTreeMap<(Uuid, i32), Vec<&AuditTrackRow>> = BTreeMap::new();
    for t in tracks {
        groups
            .entry((t.album_id, t.disc_number))
            .or_default()
            .push(t);
    }
    let mut hits = Vec::new();
    for ((album_id, disc), group) in groups {
        if group.len() < 2 {
            continue;
        }
        let mut numbers: Vec<i32> = group.iter().map(|t| t.track_number).collect();
        numbers.sort_unstable();
        let max = *numbers.last().unwrap_or(&0);
        let duplicates = numbers.windows(2).any(|w| w[0] == w[1]);
        let expected: Vec<i32> = (1..=max).collect();
        let gaps = numbers != expected;
        if duplicates || gaps {
            hits.push(RuleHit {
                rule_id: "R04",
                severity: AuditSeverity::Warning,
                entity_kind: EntityKind::Album,
                entity_id: album_id,
                observed: format!("{album_id}:{disc}"),
                evidence: serde_json::json!({
                    "disc": disc,
                    "numbers": numbers,
                    "duplicates": duplicates,
                    "gaps": gaps,
                }),
            });
        }
    }
    hits
}

/// Normalización para comparar artistas: trim + case-fold.
fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

/// R05: artista de pista incoherente con `album_artist` (warning).
///
/// Heurística de compilación (spec §3): si el álbum tiene >2 artistas
/// distintos normalizados entre sus pistas, se omite la regla.
#[must_use]
pub fn r05_artist_mismatch(tracks: &[AuditTrackRow], albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    let album_map: BTreeMap<Uuid, &AuditAlbumRow> = albums.iter().map(|a| (a.id, a)).collect();
    let mut by_album: BTreeMap<Uuid, Vec<&AuditTrackRow>> = BTreeMap::new();
    for t in tracks {
        by_album.entry(t.album_id).or_default().push(t);
    }
    let mut hits = Vec::new();
    for (album_id, group) in by_album {
        let Some(album) = album_map.get(&album_id) else {
            continue;
        };
        let distinct: BTreeSet<String> = group.iter().map(|t| norm(&t.artist)).collect();
        if distinct.len() > 2 {
            continue; // compilación/varios artistas → no flaggear
        }
        let expected = norm(&album.album_artist);
        for t in group {
            if norm(&t.artist) != expected {
                hits.push(RuleHit {
                    rule_id: "R05",
                    severity: AuditSeverity::Warning,
                    entity_kind: EntityKind::Track,
                    entity_id: t.id,
                    observed: format!("{}:{}", t.id, norm(&t.artist)),
                    evidence: serde_json::json!({
                        "track_artist": t.artist,
                        "album_artist": album.album_artist,
                    }),
                });
            }
        }
    }
    hits
}

/// R06: dos álbumes con mismo `normalized_key` y distinto `root_path`
/// (warning). Se flaggean todos los miembros del grupo duplicado.
#[must_use]
pub fn r06_duplicate_albums(albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    let mut by_key: BTreeMap<&str, Vec<&AuditAlbumRow>> = BTreeMap::new();
    for a in albums {
        by_key.entry(a.normalized_key.as_str()).or_default().push(a);
    }
    let mut hits = Vec::new();
    for group in by_key.values() {
        let roots: BTreeSet<&str> = group.iter().map(|a| a.root_path.as_str()).collect();
        if roots.len() > 1 {
            for a in group {
                hits.push(RuleHit {
                    rule_id: "R06",
                    severity: AuditSeverity::Warning,
                    entity_kind: EntityKind::Album,
                    entity_id: a.id,
                    observed: format!("{}:{}", a.id, a.root_path),
                    evidence: serde_json::json!({
                        "normalized_key": a.normalized_key,
                        "roots": roots,
                    }),
                });
            }
        }
    }
    hits
}

/// Espacio basura: inicial/final o doble espacio interior (spec §3 R08).
fn has_bad_whitespace(s: &str) -> bool {
    s != s.trim() || s.contains("  ")
}

/// R08 instant: espacios basura en los campos de texto almacenados en BD
/// (info). El resto de campos los cubre el audit profundo (lote E).
#[must_use]
pub fn r08_whitespace_instant(tracks: &[AuditTrackRow], albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    let mut hits = Vec::new();
    for t in tracks {
        for (field, value) in [("title", &t.title), ("artist", &t.artist)] {
            if has_bad_whitespace(value) {
                hits.push(RuleHit {
                    rule_id: "R08",
                    severity: AuditSeverity::Info,
                    entity_kind: EntityKind::Track,
                    entity_id: t.id,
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
                    rule_id: "R08",
                    severity: AuditSeverity::Info,
                    entity_kind: EntityKind::Album,
                    entity_id: a.id,
                    observed: format!("{}:{}:{}", a.id, field, value),
                    evidence: serde_json::json!({"field": field, "value": value}),
                });
            }
        }
    }
    hits
}

/// Colapso de espacios: trim + espacios interiores múltiples → uno solo.
fn normalize_collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Normalización de artista para claves de comparación (R10):
/// lowercase + trim + colapso de espacios. Helper puro.
#[must_use]
pub fn normalize_artist(s: &str) -> String {
    normalize_collapse(s).to_lowercase()
}

/// Normalización de título para claves de comparación (R10):
/// lowercase + trim + colapso de espacios. Helper puro.
#[must_use]
pub fn normalize_title(s: &str) -> String {
    normalize_collapse(s).to_lowercase()
}

/// R10: álbumes duplicados por clave normalizada `album_artist` + `title`
/// (info, instantáneo). SOLO INFORMA: no tiene fixer mecánico porque la
/// decisión de fusionar/descartar duplicados es humana (hay que comparar
/// ediciones, formatos y carátulas). Complementa a R06 (mismo
/// `normalized_key` del escáner en raíces distintas) capturando además las
/// variantes de case/espacios, en la misma raíz o en raíces distintas.
#[must_use]
pub fn r10_duplicate_album_keys(albums: &[AuditAlbumRow]) -> Vec<RuleHit> {
    let mut by_key: BTreeMap<(String, String), Vec<&AuditAlbumRow>> = BTreeMap::new();
    for a in albums {
        by_key
            .entry((normalize_artist(&a.album_artist), normalize_title(&a.title)))
            .or_default()
            .push(a);
    }
    let mut hits = Vec::new();
    for ((artist_key, title_key), group) in by_key {
        if group.len() < 2 {
            continue;
        }
        let duplicate_ids: Vec<String> = group.iter().map(|a| a.id.to_string()).collect();
        for a in group {
            hits.push(RuleHit {
                rule_id: "R10",
                severity: AuditSeverity::Info,
                entity_kind: EntityKind::Album,
                entity_id: a.id,
                observed: format!("{}:{artist_key}:{title_key}", a.id),
                evidence: serde_json::json!({
                    "album_artist": a.album_artist,
                    "title": a.title,
                    "artist_key": artist_key,
                    "title_key": title_key,
                    "duplicate_ids": duplicate_ids,
                    "root_path": a.root_path,
                }),
            });
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use soulcrate_core::AuditSeverity;
    use uuid::Uuid;

    pub(super) fn track_row_disc(
        album_id: Uuid,
        disc: i32,
        num: i32,
        title: &str,
        artist: &str,
    ) -> AuditTrackRow {
        AuditTrackRow {
            id: Uuid::from_u128(u128::from(num.unsigned_abs())),
            album_id,
            disc_number: disc,
            track_number: num,
            title: title.to_string(),
            artist: artist.to_string(),
            duration_ms: 200_000,
            file_path: format!("/music/{album_id}/{disc}-{num:02} - {title}.flac"),
            file_size_bytes: 25_000_000,
            file_mtime_unix: 1_700_000_000,
        }
    }

    pub(super) fn track_row(album_id: Uuid, num: i32, title: &str, artist: &str) -> AuditTrackRow {
        track_row_disc(album_id, 1, num, title, artist)
    }

    pub(super) fn album_row(
        id: Uuid,
        artist: &str,
        title: &str,
        year: Option<i32>,
        release_date: Option<&str>,
        cover_path: Option<&str>,
        root_path: &str,
    ) -> AuditAlbumRow {
        AuditAlbumRow {
            id,
            album_artist: artist.to_string(),
            title: title.to_string(),
            normalized_key: format!("{artist}::{title}").to_lowercase(),
            year,
            release_date: release_date.map(str::to_string),
            cover_path: cover_path.map(str::to_string),
            root_path: root_path.to_string(),
        }
    }

    #[test]
    fn r01_flags_placeholder_and_empty_identity() {
        let album_id = Uuid::from_u128(1);
        let tracks = vec![
            track_row(album_id, 1, "Track 01", "Portishead"),
            track_row(album_id, 2, "Sour Times", "Unknown Artist"),
            track_row(album_id, 3, "", "Portishead"),
            track_row(album_id, 4, "Glory Box", "Portishead"),
        ];
        let hits = r01_missing_identity(&tracks);
        assert_eq!(hits.len(), 3);
        assert!(hits.iter().all(|h| h.rule_id == "R01"));
        assert!(hits.iter().all(|h| h.severity == AuditSeverity::Critical));
        let fields: Vec<&str> = hits
            .iter()
            .map(|h| {
                h.evidence
                    .get("field")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
            })
            .collect();
        assert_eq!(fields, vec!["title", "artist", "title"]);
    }

    #[test]
    fn r01_accepts_case_insensitive_placeholders() {
        let album_id = Uuid::from_u128(1);
        let tracks = vec![
            track_row(album_id, 1, "  TRACK 12  ", "Portishead"),
            track_row(album_id, 2, "Untitled", "Desconocido"),
            track_row(album_id, 3, "No Title", "Artista Desconocido"),
            track_row(album_id, 4, "Track ", "Portishead"),
            track_row(album_id, 5, "Mysterons", "Portishead"),
        ];
        let hits = r01_missing_identity(&tracks);
        // 1 (title) + 2 (title+artist) + 2 (title+artist); "Track " sin dígitos no es placeholder.
        assert_eq!(hits.len(), 5);
    }

    #[test]
    fn r02_flags_albums_without_year_or_release_date() {
        let sin_fecha = Uuid::from_u128(1);
        let con_year = Uuid::from_u128(2);
        let con_release = Uuid::from_u128(3);
        let albums = vec![
            album_row(
                sin_fecha,
                "Portishead",
                "Dummy",
                None,
                None,
                None,
                "/music/a",
            ),
            album_row(
                con_year,
                "Björk",
                "Homogenic",
                Some(1997),
                None,
                None,
                "/music/b",
            ),
            album_row(
                con_release,
                "Massive Attack",
                "Mezzanine",
                None,
                Some("1998-04-20"),
                None,
                "/music/c",
            ),
        ];
        let hits = r02_year_missing(&albums);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entity_id, sin_fecha);
        assert_eq!(hits[0].rule_id, "R02");
        assert_eq!(hits[0].severity, AuditSeverity::Warning);
        assert_eq!(hits[0].entity_kind, EntityKind::Album);
    }

    #[test]
    fn r03_flags_albums_without_cover() {
        let sin_cover = Uuid::from_u128(1);
        let con_cover = Uuid::from_u128(2);
        let albums = vec![
            album_row(
                sin_cover,
                "Portishead",
                "Dummy",
                Some(1994),
                None,
                None,
                "/music/a",
            ),
            album_row(
                con_cover,
                "Björk",
                "Homogenic",
                Some(1997),
                None,
                Some("/music/b/cover.jpg"),
                "/music/b",
            ),
        ];
        let hits = r03_cover_missing(&albums);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entity_id, sin_cover);
        assert_eq!(hits[0].rule_id, "R03");
        assert_eq!(hits[0].severity, AuditSeverity::Warning);
    }

    #[test]
    fn r04_accepts_consecutive_numbering() {
        let album_id = Uuid::from_u128(7);
        let ok = vec![
            track_row(album_id, 1, "A", "X"),
            track_row(album_id, 2, "B", "X"),
            track_row(album_id, 3, "C", "X"),
        ];
        assert_eq!(r04_numbering(&ok), [] as [RuleHit; 0]);

        // Un solo track no se evalúa (≥2 pistas).
        let single = vec![track_row(album_id, 5, "A", "X")];
        assert_eq!(r04_numbering(&single), [] as [RuleHit; 0]);
    }

    #[test]
    fn r04_flags_duplicates_and_gaps() {
        let album_id = Uuid::from_u128(7);

        let dup = vec![
            track_row(album_id, 1, "A", "X"),
            track_row(album_id, 1, "B", "X"),
            track_row(album_id, 3, "C", "X"),
        ];
        let hits = r04_numbering(&dup);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rule_id, "R04");
        assert_eq!(hits[0].severity, AuditSeverity::Warning);
        assert_eq!(hits[0].entity_kind, EntityKind::Album);
        assert_eq!(hits[0].entity_id, album_id);
        assert_eq!(
            hits[0].evidence.get("duplicates"),
            Some(&serde_json::json!(true))
        );
        assert_eq!(hits[0].evidence.get("gaps"), Some(&serde_json::json!(true)));

        let gap = vec![
            track_row(album_id, 1, "A", "X"),
            track_row(album_id, 3, "C", "X"),
        ];
        let hits = r04_numbering(&gap);
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits[0].evidence.get("duplicates"),
            Some(&serde_json::json!(false))
        );
        assert_eq!(hits[0].evidence.get("gaps"), Some(&serde_json::json!(true)));
    }

    #[test]
    fn r04_evaluates_each_disc_separately() {
        let album_id = Uuid::from_u128(7);
        let discs = vec![
            track_row_disc(album_id, 1, 1, "A", "X"),
            track_row_disc(album_id, 1, 2, "B", "X"),
            track_row_disc(album_id, 2, 1, "C", "X"),
            track_row_disc(album_id, 2, 3, "D", "X"),
        ];
        let hits = r04_numbering(&discs);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].observed, format!("{album_id}:2"));
    }

    #[test]
    fn r05_flags_artist_mismatch_with_normalized_comparison() {
        let album_id = Uuid::from_u128(20);
        let albums = vec![album_row(
            album_id,
            "Portishead",
            "Dummy",
            Some(1994),
            None,
            None,
            "/music/a",
        )];
        let tracks = vec![
            track_row(album_id, 1, "Mysterons", "Portishead"),
            // Mismo artista con distinto case/espacios → no es mismatch.
            track_row(album_id, 2, "Sour Times", "  portishead  "),
            track_row(album_id, 3, "Glory Box", "Someone Else"),
        ];
        let hits = r05_artist_mismatch(&tracks, &albums);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rule_id, "R05");
        assert_eq!(hits[0].severity, AuditSeverity::Warning);
        assert_eq!(hits[0].entity_kind, EntityKind::Track);
        assert_eq!(hits[0].entity_id, tracks[2].id);
    }

    #[test]
    fn r05_skips_compilations_with_more_than_two_artists() {
        let album_id = Uuid::from_u128(21);
        let albums = vec![album_row(
            album_id,
            "Varios",
            "Compilado",
            Some(2000),
            None,
            None,
            "/music/b",
        )];
        let tracks = vec![
            track_row(album_id, 1, "A", "Artist One"),
            track_row(album_id, 2, "B", "Artist Two"),
            track_row(album_id, 3, "C", "Artist Three"),
        ];
        // >2 artistas distintos normalizados → compilación, no se flaggea.
        assert_eq!(r05_artist_mismatch(&tracks, &albums), [] as [RuleHit; 0]);
    }

    #[test]
    fn r05_skips_tracks_without_album_row() {
        let missing = Uuid::from_u128(99);
        let tracks = vec![track_row(missing, 1, "A", "Nobody")];
        assert_eq!(r05_artist_mismatch(&tracks, &[]), [] as [RuleHit; 0]);
    }

    #[test]
    fn r06_flags_same_key_in_different_roots() {
        let a = Uuid::from_u128(30);
        let b = Uuid::from_u128(31);
        let albums = vec![
            album_row(
                a,
                "Portishead",
                "Dummy",
                Some(1994),
                None,
                None,
                "/nas/music/dummy",
            ),
            album_row(
                b,
                "Portishead",
                "Dummy",
                None,
                Some("1994"),
                None,
                "/local/dummy",
            ),
        ];
        let hits = r06_duplicate_albums(&albums);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|h| h.rule_id == "R06"));
        assert!(hits.iter().all(|h| h.severity == AuditSeverity::Warning));
        let ids: Vec<Uuid> = hits.iter().map(|h| h.entity_id).collect();
        assert!(ids.contains(&a) && ids.contains(&b));
    }

    #[test]
    fn r06_ignores_same_root_and_different_keys() {
        let a = Uuid::from_u128(30);
        let b = Uuid::from_u128(31);
        let c = Uuid::from_u128(32);
        // Misma key, mismo root → no es duplicado.
        let same_root = vec![
            album_row(
                a,
                "Portishead",
                "Dummy",
                Some(1994),
                None,
                None,
                "/nas/music/dummy",
            ),
            album_row(
                b,
                "Portishead",
                "Dummy",
                None,
                None,
                None,
                "/nas/music/dummy",
            ),
        ];
        assert_eq!(r06_duplicate_albums(&same_root), [] as [RuleHit; 0]);

        // Keys distintas → sin hits.
        let different = vec![
            album_row(
                a,
                "Portishead",
                "Dummy",
                Some(1994),
                None,
                None,
                "/nas/music/dummy",
            ),
            album_row(
                c,
                "Massive Attack",
                "Mezzanine",
                Some(1998),
                None,
                None,
                "/nas/music/mezz",
            ),
        ];
        assert_eq!(r06_duplicate_albums(&different), [] as [RuleHit; 0]);
    }

    #[test]
    fn r08_instant_flags_leading_trailing_and_double_spaces() {
        let album_id = Uuid::from_u128(40);
        let tracks = vec![
            track_row(album_id, 1, "  Titulo", "Portishead"),
            track_row(album_id, 2, "Titulo  Doble", "Portishead"),
            track_row(album_id, 3, "Titulo", "Portishead"),
            track_row(album_id, 4, "Otro", "Portishead "),
        ];
        let albums = vec![album_row(
            album_id,
            "Portishead ",
            "  Dummy",
            Some(1994),
            None,
            None,
            "/music/a",
        )];
        let hits = r08_whitespace_instant(&tracks, &albums);
        // t1 title, t2 title, t4 artist, álbum title y album_artist.
        assert_eq!(hits.len(), 5);
        assert!(hits.iter().all(|h| h.rule_id == "R08"));
        assert!(hits.iter().all(|h| h.severity == AuditSeverity::Info));
        assert_eq!(
            hits.iter()
                .filter(|h| h.entity_kind == EntityKind::Track)
                .count(),
            3
        );
        assert_eq!(
            hits.iter()
                .filter(|h| h.entity_kind == EntityKind::Album)
                .count(),
            2
        );
    }

    #[test]
    fn r08_instant_accepts_clean_values() {
        let album_id = Uuid::from_u128(40);
        let tracks = vec![
            track_row(album_id, 1, "Mysterons", "Portishead"),
            track_row(album_id, 2, "Sour Times", "Portishead"),
        ];
        let albums = vec![album_row(
            album_id,
            "Portishead",
            "Dummy",
            Some(1994),
            None,
            None,
            "/music/a",
        )];
        assert_eq!(r08_whitespace_instant(&tracks, &albums), [] as [RuleHit; 0]);
    }

    #[test]
    fn normalize_helpers_lowercase_trim_and_collapse() {
        assert_eq!(normalize_artist("  Portishead "), "portishead");
        assert_eq!(normalize_artist("Massive   Attack"), "massive attack");
        assert_eq!(normalize_title("  Dummy "), "dummy");
        assert_eq!(normalize_title("Mezzanine  Deluxe"), "mezzanine deluxe");
        // Variantes de case/espacios convergen en la misma clave.
        assert_eq!(
            normalize_artist("PORTISHEAD"),
            normalize_artist("  portishead  ")
        );
        assert_eq!(normalize_title("DUMMY"), normalize_title("dummy"));
    }

    #[test]
    fn r10_flags_albums_with_same_normalized_artist_title() {
        let a = Uuid::from_u128(50);
        let b = Uuid::from_u128(51);
        let c = Uuid::from_u128(52);
        let albums = vec![
            album_row(a, "Portishead", "Dummy", Some(1994), None, None, "/music/a"),
            // Variante de case/espacios de la misma clave → duplicado.
            album_row(b, "  portishead", "Dummy  ", None, None, None, "/music/a2"),
            // Clave distinta → no entra.
            album_row(
                c,
                "Massive Attack",
                "Mezzanine",
                Some(1998),
                None,
                None,
                "/music/c",
            ),
        ];
        let hits = r10_duplicate_album_keys(&albums);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|h| h.rule_id == "R10"));
        assert!(hits.iter().all(|h| h.severity == AuditSeverity::Info));
        assert!(hits.iter().all(|h| h.entity_kind == EntityKind::Album));
        let ids: Vec<Uuid> = hits.iter().map(|h| h.entity_id).collect();
        assert!(ids.contains(&a) && ids.contains(&b));
        // La evidencia lista los ids duplicados (para la revisión humana).
        let duplicates = hits[0]
            .evidence
            .get("duplicate_ids")
            .and_then(|v| v.as_array())
            .map_or(0, Vec::len);
        assert_eq!(duplicates, 2);
    }

    #[test]
    fn r10_ignores_unique_albums() {
        let a = Uuid::from_u128(50);
        let b = Uuid::from_u128(51);
        let albums = vec![
            album_row(a, "Portishead", "Dummy", Some(1994), None, None, "/music/a"),
            album_row(
                b,
                "Portishead",
                "Different Title",
                None,
                None,
                None,
                "/music/b",
            ),
        ];
        assert_eq!(r10_duplicate_album_keys(&albums), [] as [RuleHit; 0]);

        // Un solo álbum tampoco es duplicado.
        assert_eq!(r10_duplicate_album_keys(&albums[..1]), [] as [RuleHit; 0]);
    }
}
