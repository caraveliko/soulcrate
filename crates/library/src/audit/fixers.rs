//! Fixers mecánicos de confianza alta (lote C). Ninguno escribe: producen
//! valores propuestos para el flujo preview → aprobación → apply.

/// Mapa cp1252 de bytes altos (0x80–0x9F) a su carácter Unicode. El resto de
/// bytes coincide con latin1 (U+0000–U+00FF).
const CP1252_HIGH: &[(char, u8)] = &[
    ('\u{20AC}', 0x80),
    ('\u{201A}', 0x82),
    ('\u{192}', 0x83),
    ('\u{201E}', 0x84),
    ('\u{2026}', 0x85),
    ('\u{2020}', 0x86),
    ('\u{2021}', 0x87),
    ('\u{2C6}', 0x88),
    ('\u{2030}', 0x89),
    ('\u{160}', 0x8A),
    ('\u{2039}', 0x8B),
    ('\u{152}', 0x8C),
    ('\u{17D}', 0x8E),
    ('\u{2018}', 0x91),
    ('\u{2019}', 0x92),
    ('\u{201C}', 0x93),
    ('\u{201D}', 0x94),
    ('\u{2022}', 0x95),
    ('\u{2013}', 0x96),
    ('\u{2014}', 0x97),
    ('\u{2DC}', 0x98),
    ('\u{2122}', 0x99),
    ('\u{161}', 0x9A),
    ('\u{203A}', 0x9B),
    ('\u{153}', 0x9C),
    ('\u{17E}', 0x9E),
    ('\u{178}', 0x9F),
];

fn char_to_byte(c: char) -> Option<u8> {
    let u = u32::from(c);
    if u <= 0xFF {
        return u8::try_from(u).ok();
    }
    CP1252_HIGH.iter().find(|(ch, _)| *ch == c).map(|(_, b)| *b)
}

fn byte_to_char(b: u8) -> char {
    CP1252_HIGH
        .iter()
        .find(|(_, byte)| *byte == b)
        .map_or_else(|| char::from(b), |(ch, _)| *ch)
}

/// Decodifica mojibake UTF-8-leído-como-latin1/cp1252 (spec §3 R07).
///
/// Solo devuelve `Some` si el round-trip reproduce EXACTAMENTE la entrada
/// (requisito de seguridad): re-codificar el resultado debe devolver el
/// string original byte a byte. Si algún carácter no es mapeable, el
/// resultado no es UTF-8 válido o no hay cambio, devuelve `None`.
#[must_use]
pub fn fix_mojibake(s: &str) -> Option<String> {
    let bytes: Option<Vec<u8>> = s.chars().map(char_to_byte).collect();
    let bytes = bytes?;
    let decoded = String::from_utf8(bytes).ok()?;
    if decoded == s {
        return None;
    }
    let roundtrip: String = decoded
        .as_bytes()
        .iter()
        .map(|b| byte_to_char(*b))
        .collect();
    if roundtrip == s { Some(decoded) } else { None }
}

/// Trim + colapso de espacios interiores múltiples (spec §3 R08).
/// Devuelve `None` si el valor ya está limpio.
#[must_use]
pub fn fix_whitespace(s: &str) -> Option<String> {
    let trimmed = s.trim();
    let mut collapsed = String::with_capacity(trimmed.len());
    let mut prev_space = false;
    for c in trimmed.chars() {
        if c == ' ' {
            if !prev_space {
                collapsed.push(' ');
            }
            prev_space = true;
        } else {
            collapsed.push(c);
            prev_space = false;
        }
    }
    if collapsed == s {
        None
    } else {
        Some(collapsed)
    }
}

/// Extrae el número de pista inicial del nombre de fichero:
/// `01 - Title.flac`, `1. Title.mp3`, `02_Title.m4a`, `3 Title.flac`.
///
/// Devuelve `None` si es ambiguo: sin dígitos iniciales, más de 3 dígitos
/// (p. ej. un año), sin separador tras los dígitos, o valor 0.
#[must_use]
pub fn parse_track_number(file_name: &str) -> Option<u32> {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let digits: String = stem.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let rest = &stem[digits.len()..];
    // Separadores aceptados tras los dígitos (' ' y '-' cubren " - ";
    // '.' cubre ". ").
    let sep_ok = rest.starts_with([' ', '_', '-', '.']);
    if !sep_ok {
        return None;
    }
    digits.parse::<u32>().ok().filter(|n| *n > 0)
}

/// Composición para un campo de texto: primero mojibake, luego espacios
/// (precedencia del spec §4.3: mojibake > espacios). Devuelve `None` si el
/// valor ya está limpio.
#[must_use]
pub fn fix_text(s: &str) -> Option<String> {
    let demojibaked = fix_mojibake(s).unwrap_or_else(|| s.to_string());
    fix_whitespace(&demojibaked).or_else(|| {
        if demojibaked == s {
            None
        } else {
            Some(demojibaked)
        }
    })
}

/// Fusión de propuestas con precedencia (spec §4.3).
///
/// Precedencia fase 1: mojibake > espacios (ambos compuestos vía
/// [`fix_text`], prioridad 1) > numeración (prioridad 2). La identidad
/// (Discogs, fase 2) ganará siempre cuando exista (prioridad 0).
///
/// Entrada: propuestas `(fichero, campo, prioridad, valor)`; gana la
/// prioridad numérica menor y, a igual prioridad, la primera insertada.
/// Salida: valor final por `(fichero, campo)`.
#[must_use]
pub fn merge_proposals(
    mut proposals: Vec<(std::path::PathBuf, String, u8, String)>,
) -> std::collections::BTreeMap<std::path::PathBuf, std::collections::BTreeMap<String, String>> {
    proposals.sort_by_key(|p| p.2); // orden estable: menor prioridad numérica gana
    let mut out: std::collections::BTreeMap<
        std::path::PathBuf,
        std::collections::BTreeMap<String, String>,
    > = std::collections::BTreeMap::new();
    for (path, field, _prio, value) in proposals {
        out.entry(path).or_default().entry(field).or_insert(value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{fix_mojibake, fix_text, fix_whitespace, merge_proposals, parse_track_number};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    #[test]
    fn merge_prefers_lower_priority_number() {
        let path = PathBuf::from("/music/a/01 - Song.flac");
        // Se inserta primero la de prioridad 2 para verificar que el orden
        // de entrada no importa: gana la prioridad numérica menor.
        let merged = merge_proposals(vec![
            (
                path.clone(),
                "TITLE".to_string(),
                2,
                "numeración".to_string(),
            ),
            (path.clone(), "TITLE".to_string(), 1, "texto".to_string()),
        ]);
        assert_eq!(
            merged
                .get(&path)
                .and_then(|f| f.get("TITLE"))
                .map(String::as_str),
            Some("texto")
        );
    }

    #[test]
    fn merge_keeps_distinct_fields_and_paths() {
        let a = PathBuf::from("/music/a/01 - Song.flac");
        let b = PathBuf::from("/music/b/02 - Other.flac");
        let merged = merge_proposals(vec![
            (a.clone(), "TITLE".to_string(), 1, "Título".to_string()),
            (a.clone(), "TRACKNUMBER".to_string(), 2, "1".to_string()),
            (b.clone(), "ARTIST".to_string(), 1, "Artista".to_string()),
        ]);
        assert_eq!(merged.len(), 2);
        assert_eq!(
            merged.get(&a).map(BTreeMap::len),
            Some(2),
            "campos distintos coexisten en el mismo fichero"
        );
        assert_eq!(
            merged
                .get(&a)
                .and_then(|f| f.get("TRACKNUMBER"))
                .map(String::as_str),
            Some("1")
        );
        assert_eq!(
            merged
                .get(&b)
                .and_then(|f| f.get("ARTIST"))
                .map(String::as_str),
            Some("Artista")
        );
    }

    #[test]
    fn merge_of_empty_input_is_empty() {
        let empty: BTreeMap<PathBuf, BTreeMap<String, String>> = BTreeMap::new();
        assert_eq!(merge_proposals(Vec::new()), empty);
    }

    #[test]
    fn parses_leading_track_number_from_file_name() {
        assert_eq!(parse_track_number("01 - Song.flac"), Some(1));
        assert_eq!(parse_track_number("1. Song.mp3"), Some(1));
        assert_eq!(parse_track_number("02_Song.m4a"), Some(2));
        assert_eq!(parse_track_number("3 Title.flac"), Some(3));
        assert_eq!(parse_track_number("07-Song.flac"), Some(7));
        assert_eq!(parse_track_number("123 - X.flac"), Some(123));
    }

    #[test]
    fn rejects_ambiguous_or_absent_numbers() {
        assert_eq!(parse_track_number("Song.flac"), None);
        // Más de 3 dígitos iniciales (p. ej. un año) → ambiguo.
        assert_eq!(parse_track_number("1234 - X.flac"), None);
        // El cero no es un número de pista válido.
        assert_eq!(parse_track_number("00 - X.flac"), None);
        // Sin separador tras los dígitos → ambiguo ("01Song").
        assert_eq!(parse_track_number("01Song.flac"), None);
        assert_eq!(parse_track_number(""), None);
    }

    #[test]
    fn mojibake_decodes_utf8_read_as_latin1() {
        assert_eq!(fix_mojibake("MÃºsica").as_deref(), Some("Música"));
        assert_eq!(fix_mojibake("BjÃ¶rk").as_deref(), Some("Björk"));
        assert_eq!(fix_mojibake("CafÃ© Tacvba").as_deref(), Some("Café Tacvba"));
    }

    #[test]
    fn mojibake_rejects_clean_unmappable_and_ascii() {
        // Ya es UTF-8 correcto: la decodificación inversa no es válida.
        assert_eq!(fix_mojibake("Música"), None);
        // Chars > 0xFF no mapeables a latin1/cp1252.
        assert_eq!(fix_mojibake("日本語"), None);
        // Vacío y ASCII puro: sin cambio posible.
        assert_eq!(fix_mojibake(""), None);
        assert_eq!(fix_mojibake("Portishead"), None);
    }

    #[test]
    fn mojibake_decodes_cp1252_high_range() {
        // "—" (U+2014) = bytes UTF-8 E2 80 94 leídos como cp1252: â + € + ”
        assert_eq!(
            fix_mojibake("â\u{20AC}\u{201D}").as_deref(),
            Some("\u{2014}")
        );
    }

    #[test]
    fn mojibake_rejects_when_roundtrip_is_not_exact() {
        // "Â" + U+0080 decodifica a U+0080, pero al re-codificar 0x80 la
        // tabla cp1252 devuelve '€': el round-trip no reproduce la entrada
        // → rechazado (requisito de seguridad del spec §3 R07).
        assert_eq!(fix_mojibake("Â\u{80}"), None);
    }

    #[test]
    fn whitespace_trims_and_collapses() {
        assert_eq!(
            fix_whitespace("  Hola  Mundo  ").as_deref(),
            Some("Hola Mundo")
        );
        assert_eq!(fix_whitespace("Titulo ").as_deref(), Some("Titulo"));
        assert_eq!(fix_whitespace(" Titulo").as_deref(), Some("Titulo"));
        // Valor ya limpio → None.
        assert_eq!(fix_whitespace("Titulo"), None);
        assert_eq!(fix_whitespace(""), None);
    }

    #[test]
    fn text_composes_mojibake_then_whitespace() {
        assert_eq!(fix_text("  MÃºsica  ").as_deref(), Some("Música"));
        assert_eq!(fix_text("MÃºsica").as_deref(), Some("Música"));
        assert_eq!(fix_text("  Hola  ").as_deref(), Some("Hola"));
        assert_eq!(fix_text("Limpio"), None);
        // Sin mojibake posible ni espacios basura → ninguna propuesta.
        assert_eq!(fix_text("日本語"), None);
    }
}
