use regex::Regex;
use soulcrate_core::{CoreError, CoreResult, TrackTagRecord};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Default)]
struct EvalResult {
    text: String,
    had_non_empty_dynamic: bool,
}

fn resolve_placeholder(name: &str, record: &TrackTagRecord) -> String {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "_filename" => {
            return record
                .file_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
        }
        "_filename_ext" => return record.file_name.clone(),
        "_ext" => {
            return record
                .file_path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
        }
        "_directory" => {
            return record
                .file_path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
        }
        "_folderpath" => {
            return record
                .file_path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
        "_path" => return record.file_path.to_string_lossy().into_owned(),
        _ => {}
    }

    let candidates: &[&str] = match lower.as_str() {
        "year" | "date" => &["DATE", "YEAR"],
        "track" | "tracknumber" => &["TRACKNUMBER", "TRACK"],
        "disc" | "discnumber" => &["DISCNUMBER", "DISC"],
        "albumartist" | "album_artist" => &["ALBUMARTIST", "ALBUM ARTIST", "ALBUM_ARTIST"],
        "publisher" | "label" | "organization" => &["LABEL", "PUBLISHER", "ORGANIZATION"],
        "catalognumber" | "catalog #" => &["CATALOGNUMBER", "CATALOG #"],
        _ => &[],
    };

    for cand in candidates {
        if let Some(val) = lookup_extended(&record.extended_tags, cand) {
            return val;
        }
    }

    if let Some(val) = lookup_extended(&record.extended_tags, &lower) {
        return val;
    }

    // Fallback to typed metadata if extended_tags didn't have it
    match lower.as_str() {
        "title" => record.metadata.title.clone().unwrap_or_default(),
        "artist" => record.metadata.artist.clone().unwrap_or_default(),
        "albumartist" | "album_artist" => record.metadata.album_artist.clone().unwrap_or_default(),
        "album" => record.metadata.album.clone().unwrap_or_default(),
        "year" | "date" => record
            .metadata
            .year
            .map_or_else(String::new, |y| y.to_string()),
        "track" | "tracknumber" => record
            .metadata
            .track_number
            .map_or_else(String::new, |t| t.to_string()),
        "disc" | "discnumber" => record
            .metadata
            .disc_number
            .map_or_else(String::new, |d| d.to_string()),
        "genre" => record.metadata.genre.clone().unwrap_or_default(),
        "style" => record.metadata.style.clone().unwrap_or_default(),
        "label" | "publisher" | "organization" => record.metadata.label.clone().unwrap_or_default(),
        "catalognumber" | "catalog #" => record.metadata.catalog_number.clone().unwrap_or_default(),
        "country" => record.metadata.country.clone().unwrap_or_default(),
        "discogs_release_id" => record
            .metadata
            .discogs_release_id
            .map_or_else(String::new, |id| id.to_string()),
        "discogs_format" => record.metadata.discogs_format.clone().unwrap_or_default(),
        _ => String::new(),
    }
}

fn lookup_extended(map: &BTreeMap<String, Vec<String>>, key: &str) -> Option<String> {
    for (k, v) in map {
        if k.eq_ignore_ascii_case(key) {
            let joined = v.join("; ");
            let trimmed = joined.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    record: &'a TrackTagRecord,
}

impl<'a> Parser<'a> {
    fn new(pattern: &str, record: &'a TrackTagRecord) -> Self {
        Self {
            chars: pattern.chars().collect(),
            pos: 0,
            record,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn parse_seq(&mut self, stop_chars: &[char]) -> CoreResult<EvalResult> {
        let mut out = String::new();
        let mut had_non_empty_dynamic = false;

        while let Some(ch) = self.peek() {
            if stop_chars.contains(&ch) {
                break;
            }
            match ch {
                '\'' => {
                    self.next();
                    let quoted = self.parse_quoted();
                    out.push_str(&quoted);
                }
                '%' => {
                    let val = self.parse_placeholder()?;
                    if !val.is_empty() {
                        had_non_empty_dynamic = true;
                        out.push_str(&val);
                    }
                }
                '[' => {
                    self.next();
                    let inner = self.parse_seq(&[']'])?;
                    if self.next() != Some(']') {
                        return Err(CoreError::InvalidInput(
                            "unclosed '[' conditional in format string".to_string(),
                        ));
                    }
                    if inner.had_non_empty_dynamic {
                        had_non_empty_dynamic = true;
                        out.push_str(&inner.text);
                    }
                }
                '$' => {
                    let val = self.parse_function()?;
                    if !val.is_empty() {
                        had_non_empty_dynamic = true;
                        out.push_str(&val);
                    }
                }
                _ => {
                    self.next();
                    out.push(ch);
                }
            }
        }

        Ok(EvalResult {
            text: out,
            had_non_empty_dynamic,
        })
    }

    fn parse_quoted(&mut self) -> String {
        let mut out = String::new();
        while let Some(ch) = self.next() {
            if ch == '\'' {
                if self.peek() == Some('\'') {
                    self.next();
                    out.push('\'');
                } else {
                    break;
                }
            } else {
                out.push(ch);
            }
        }
        out
    }

    fn parse_placeholder(&mut self) -> CoreResult<String> {
        self.next(); // consume opening '%'
        let mut name = String::new();
        let mut closed = false;
        while let Some(ch) = self.next() {
            if ch == '%' {
                closed = true;
                break;
            }
            name.push(ch);
        }
        if !closed {
            return Err(CoreError::InvalidInput(
                "unclosed '%' placeholder in format string".to_string(),
            ));
        }
        if name.is_empty() {
            return Ok("%".to_string());
        }
        Ok(resolve_placeholder(&name, self.record))
    }

    fn parse_function(&mut self) -> CoreResult<String> {
        self.next(); // consume '$'
        let mut name = String::new();
        while let Some(ch) = self.peek() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                name.push(ch);
                self.next();
            } else {
                break;
            }
        }
        if self.next() != Some('(') {
            return Err(CoreError::InvalidInput(format!(
                "expected '(' after function '${name}'"
            )));
        }

        let mut args = Vec::new();
        loop {
            let arg = self.parse_seq(&[',', ')'])?;
            args.push(arg.text);
            match self.next() {
                Some(',') => {}
                Some(')') => break,
                _ => {
                    return Err(CoreError::InvalidInput(format!(
                        "unclosed argument list for '${name}'"
                    )));
                }
            }
        }

        eval_function(&name.to_ascii_lowercase(), &args)
    }
}

fn eval_function(name: &str, args: &[String]) -> CoreResult<String> {
    let arg = |idx: usize| args.get(idx).map(String::as_str).unwrap_or_default();

    match name {
        "if" => {
            if arg(0).is_empty() {
                Ok(arg(2).to_string())
            } else {
                Ok(arg(1).to_string())
            }
        }
        "if2" => {
            if arg(0).is_empty() {
                Ok(arg(1).to_string())
            } else {
                Ok(arg(0).to_string())
            }
        }
        "num" => {
            let raw = arg(0).trim();
            let width = arg(1).trim().parse::<usize>().unwrap_or(1);
            let digits: String = raw
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(char::is_ascii_digit)
                .collect();
            if let Ok(n) = digits.parse::<u64>() {
                Ok(format!("{n:0width$}"))
            } else {
                Ok(raw.to_string())
            }
        }
        "lower" => Ok(arg(0).to_lowercase()),
        "upper" => Ok(arg(0).to_uppercase()),
        "trim" => Ok(arg(0).trim().to_string()),
        "caps" => Ok(title_case(arg(0), true)),
        "caps2" => Ok(title_case(arg(0), false)),
        "left" => {
            let n = arg(1).trim().parse::<usize>().unwrap_or(0);
            Ok(arg(0).chars().take(n).collect())
        }
        "right" => {
            let n = arg(1).trim().parse::<usize>().unwrap_or(0);
            let chars: Vec<char> = arg(0).chars().collect();
            let start = chars.len().saturating_sub(n);
            Ok(chars[start..].iter().collect())
        }
        "len" => Ok(arg(0).chars().count().to_string()),
        "replace" => Ok(arg(0).replace(arg(1), arg(2))),
        "regexp" => {
            let re = Regex::new(arg(1))
                .map_err(|e| CoreError::InvalidInput(format!("invalid regex in $regexp: {e}")))?;
            Ok(re.replace_all(arg(0), arg(2)).into_owned())
        }
        other => Err(CoreError::InvalidInput(format!(
            "unsupported format function '${other}'"
        ))),
    }
}

fn title_case(input: &str, lowercase_rest: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut new_word = true;
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            if new_word {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
                new_word = false;
            } else if lowercase_rest {
                for low in ch.to_lowercase() {
                    out.push(low);
                }
            } else {
                out.push(ch);
            }
        } else {
            new_word = true;
            out.push(ch);
        }
    }
    out
}

/// Evaluates an Mp3tag-style format string (`%field%`, `[...]`, `$func(...)`) against a `TrackTagRecord`.
pub fn evaluate_format(pattern: &str, record: &TrackTagRecord) -> CoreResult<String> {
    let mut parser = Parser::new(pattern, record);
    let res = parser.parse_seq(&[])?;
    if parser.pos < parser.chars.len() {
        return Err(CoreError::InvalidInput(
            "unexpected trailing token in format string".to_string(),
        ));
    }
    Ok(res.text)
}

#[derive(Debug)]
enum PatternToken {
    Literal(String),
    Field(String),
    Dummy,
}

fn canonical_target_field(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "title" => "TITLE".to_string(),
        "artist" => "ARTIST".to_string(),
        "albumartist" | "album_artist" => "ALBUMARTIST".to_string(),
        "album" => "ALBUM".to_string(),
        "year" | "date" => "DATE".to_string(),
        "track" | "tracknumber" => "TRACKNUMBER".to_string(),
        "disc" | "discnumber" => "DISCNUMBER".to_string(),
        "genre" => "GENRE".to_string(),
        "style" => "Style".to_string(),
        "label" | "publisher" | "organization" => "LABEL".to_string(),
        "catalognumber" | "catalog #" => "CATALOGNUMBER".to_string(),
        "country" => "COUNTRY".to_string(),
        _ => raw.trim().to_string(),
    }
}

fn tokenize_inverse_pattern(pattern: &str) -> CoreResult<Vec<PatternToken>> {
    let normalized = pattern.replace('\\', "/");
    let mut tokens = Vec::new();
    let chars: Vec<char> = normalized.chars().collect();
    let mut i = 0;
    let mut lit = String::new();

    while i < chars.len() {
        if chars[i] == '%' {
            if !lit.is_empty() {
                tokens.push(PatternToken::Literal(std::mem::take(&mut lit)));
            }
            i += 1;
            let mut name = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '%' {
                    closed = true;
                    i += 1;
                    break;
                }
                name.push(chars[i]);
                i += 1;
            }
            if !closed || name.trim().is_empty() {
                return Err(CoreError::InvalidInput(
                    "invalid or unclosed '%' placeholder in filename pattern".to_string(),
                ));
            }
            if name.trim().eq_ignore_ascii_case("dummy") {
                tokens.push(PatternToken::Dummy);
            } else {
                tokens.push(PatternToken::Field(canonical_target_field(&name)));
            }
        } else {
            lit.push(chars[i]);
            i += 1;
        }
    }
    if !lit.is_empty() {
        tokens.push(PatternToken::Literal(lit));
    }
    Ok(tokens)
}

/// Extracts tag fields from `file_path` using an Mp3tag-style `Filename -> Tag` pattern.
///
/// Supports both filename-only patterns (e.g. `%track% - %title%`) and multi-segment path
/// patterns (e.g. `%genre%/%albumartist%/%year%. %album%/%track% - %title%`), as well as `%dummy%`.
pub fn match_filename_pattern(
    pattern: &str,
    file_path: &Path,
) -> CoreResult<Option<BTreeMap<String, String>>> {
    let normalized = pattern.trim().replace('\\', "/");
    if normalized.is_empty() {
        return Err(CoreError::InvalidInput(
            "filename pattern cannot be empty".to_string(),
        ));
    }

    let tokens = tokenize_inverse_pattern(&normalized)?;
    let segment_count = normalized.split('/').count();

    let candidate_text = if segment_count > 1 {
        let mut parts: Vec<String> = file_path
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(os) => os.to_str().map(str::to_owned),
                _ => None,
            })
            .collect();
        if let Some(last) = parts.last_mut()
            && let Some(stem) = Path::new(last).file_stem().and_then(|s| s.to_str())
        {
            *last = stem.to_string();
        }
        if parts.len() < segment_count {
            return Ok(None);
        }
        parts[parts.len() - segment_count..].join("/")
    } else {
        file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string()
    };

    let mut re_str = String::from("^");
    let mut capture_fields: Vec<Option<String>> = Vec::new();

    for (idx, tok) in tokens.iter().enumerate() {
        match tok {
            PatternToken::Literal(s) => re_str.push_str(&regex::escape(s)),
            PatternToken::Field(field) => {
                let at_segment_end = match tokens.get(idx + 1) {
                    None => true,
                    Some(PatternToken::Literal(next_lit)) => next_lit.starts_with('/'),
                    _ => false,
                };
                if at_segment_end {
                    re_str.push_str("([^/]+)");
                } else {
                    re_str.push_str("([^/]+?)");
                }
                capture_fields.push(Some(field.clone()));
            }
            PatternToken::Dummy => {
                let at_segment_end = match tokens.get(idx + 1) {
                    None => true,
                    Some(PatternToken::Literal(next_lit)) => next_lit.starts_with('/'),
                    _ => false,
                };
                if at_segment_end {
                    re_str.push_str("([^/]+)");
                } else {
                    re_str.push_str("([^/]+?)");
                }
                capture_fields.push(None);
            }
        }
    }
    re_str.push('$');

    let re = Regex::new(&re_str)
        .map_err(|e| CoreError::InvalidInput(format!("failed to compile pattern regex: {e}")))?;
    let Some(caps) = re.captures(&candidate_text) else {
        return Ok(None);
    };

    let mut extracted = BTreeMap::new();
    for (idx, field_opt) in capture_fields.into_iter().enumerate() {
        if let Some(field) = field_opt
            && let Some(m) = caps.get(idx + 1)
        {
            let val = m.as_str().trim();
            if !val.is_empty() {
                extracted.insert(field, val.to_string());
            }
        }
    }

    Ok(Some(extracted))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use soulcrate_core::{AudioFileMetadata, AudioFormat, ReplayGainInfo};
    use std::path::PathBuf;

    fn sample_record() -> TrackTagRecord {
        let mut ext = BTreeMap::new();
        ext.insert("TITLE".to_string(), vec!["the silver key".to_string()]);
        ext.insert("ARTIST".to_string(), vec!["And Also The Trees".to_string()]);
        ext.insert(
            "ALBUMARTIST".to_string(),
            vec!["And Also The Trees".to_string()],
        );
        ext.insert("ALBUM".to_string(), vec!["The Devil's Door".to_string()]);
        ext.insert("DATE".to_string(), vec!["2026".to_string()]);
        ext.insert("TRACKNUMBER".to_string(), vec!["1".to_string()]);
        ext.insert("GENRE".to_string(), vec!["Post-Punk".to_string()]);

        TrackTagRecord {
            file_path: PathBuf::from(
                "/music/Post-Punk/And Also The Trees/2026. The Devil's Door/01 - The Silver Key.flac",
            ),
            file_name: "01 - The Silver Key.flac".to_string(),
            metadata: AudioFileMetadata {
                title: Some("the silver key".to_string()),
                artist: Some("And Also The Trees".to_string()),
                album_artist: Some("And Also The Trees".to_string()),
                album: Some("The Devil's Door".to_string()),
                year: Some(2026),
                track_number: Some(1),
                total_tracks: Some(11),
                disc_number: Some(1),
                total_discs: Some(1),
                genre: Some("Post-Punk".to_string()),
                style: None,
                label: None,
                catalog_number: None,
                country: None,
                discogs_release_id: None,
                discogs_format: None,
                duration_ms: 200_000,
                sample_rate_hz: 44100,
                bit_depth: Some(16),
                bitrate_kbps: None,
                channels: 2,
                format: AudioFormat::Flac,
                replay_gain: ReplayGainInfo::default(),
                has_cover_art: true,
            },
            extended_tags: ext,
        }
    }

    #[test]
    fn test_evaluate_format_functions_and_conditionals() {
        let rec = sample_record();
        let out = evaluate_format(
            "%genre%/%albumartist%/[%year%. ]%album%/$num(%track%,2) - $caps(%title%)",
            &rec,
        )
        .unwrap();
        assert_eq!(
            out,
            "Post-Punk/And Also The Trees/2026. The Devil's Door/01 - The Silver Key"
        );

        let fallback = evaluate_format("$if2(%style%,%genre%)", &rec).unwrap();
        assert_eq!(fallback, "Post-Punk");

        let rx = evaluate_format("$regexp(%album%,'^The ',)", &rec).unwrap();
        assert_eq!(rx, "Devil's Door");
    }

    #[test]
    fn test_match_filename_pattern_stem_and_nas_path() {
        let p = Path::new("/music/Post-Punk/A Projection/2015. Exit/01 - Exit.flac");

        let stem = match_filename_pattern("%track% - %title%", p)
            .unwrap()
            .unwrap();
        assert_eq!(stem.get("TRACKNUMBER").map(String::as_str), Some("01"));
        assert_eq!(stem.get("TITLE").map(String::as_str), Some("Exit"));

        let full =
            match_filename_pattern("%genre%/%albumartist%/%year%. %album%/%track% - %title%", p)
                .unwrap()
                .unwrap();
        assert_eq!(full.get("GENRE").map(String::as_str), Some("Post-Punk"));
        assert_eq!(
            full.get("ALBUMARTIST").map(String::as_str),
            Some("A Projection")
        );
        assert_eq!(full.get("DATE").map(String::as_str), Some("2015"));
        assert_eq!(full.get("ALBUM").map(String::as_str), Some("Exit"));
        assert_eq!(full.get("TRACKNUMBER").map(String::as_str), Some("01"));
        assert_eq!(full.get("TITLE").map(String::as_str), Some("Exit"));
    }
}
