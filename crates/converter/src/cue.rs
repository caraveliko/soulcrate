use soulcrate_core::{CoreError, CoreResult, CueSheet, CueTrack};

/// Parses a standard `.cue` sheet into `CueSheet` with millisecond track offsets.
///
/// CUE timestamps use `MM:SS:FF` where `FF` is CD frames (75 frames = 1 second).
pub fn parse_cue_sheet(content: &str) -> CoreResult<CueSheet> {
    let mut album_performer: Option<String> = None;
    let mut album_title: Option<String> = None;
    let mut file_name = String::new();
    let mut tracks: Vec<CueTrack> = Vec::new();
    let mut current: Option<CueTrack> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("REM ") {
            continue;
        }

        if let Some(rest) = strip_keyword(line, "PERFORMER") {
            let val = unquote(rest);
            if let Some(ref mut tr) = current {
                tr.performer = Some(val);
            } else {
                album_performer = Some(val);
            }
        } else if let Some(rest) = strip_keyword(line, "TITLE") {
            let val = unquote(rest);
            if let Some(ref mut tr) = current {
                tr.title = Some(val);
            } else {
                album_title = Some(val);
            }
        } else if let Some(rest) = strip_keyword(line, "FILE") {
            if let Some(quoted) = extract_first_quoted(rest) {
                file_name = quoted;
            } else if let Some(first) = rest.split_whitespace().next() {
                file_name = first.to_string();
            }
        } else if let Some(rest) = strip_keyword(line, "TRACK") {
            if let Some(prev) = current.take() {
                tracks.push(prev);
            }
            let num_str = rest
                .split_whitespace()
                .next()
                .ok_or_else(|| CoreError::Conversion(format!("invalid TRACK line: {line}")))?;
            let track_number = num_str
                .parse::<u32>()
                .map_err(|_| CoreError::Conversion(format!("invalid track number: {num_str}")))?;
            current = Some(CueTrack {
                track_number,
                title: None,
                performer: None,
                start_ms: 0,
            });
        } else if let Some(rest) = strip_keyword(line, "INDEX") {
            let mut parts = rest.split_whitespace();
            let index_num = parts.next().unwrap_or_default();
            let time_str = parts.next().unwrap_or_default();
            if index_num == "01"
                && let Some(ref mut tr) = current
            {
                tr.start_ms = parse_cue_timestamp_ms(time_str)?;
            }
        }
    }

    if let Some(last) = current.take() {
        tracks.push(last);
    }

    if tracks.is_empty() {
        return Err(CoreError::Conversion(
            "cue sheet contains no tracks".to_string(),
        ));
    }

    Ok(CueSheet {
        performer: album_performer,
        title: album_title,
        file_name,
        tracks,
    })
}

fn strip_keyword<'a>(line: &'a str, kw: &str) -> Option<&'a str> {
    if line.len() > kw.len()
        && line[..kw.len()].eq_ignore_ascii_case(kw)
        && line.as_bytes()[kw.len()].is_ascii_whitespace()
    {
        Some(line[kw.len()..].trim())
    } else {
        None
    }
}

fn unquote(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn extract_first_quoted(s: &str) -> Option<String> {
    let start = s.find('"')?;
    let rest = &s[start + 1..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn parse_cue_timestamp_ms(ts: &str) -> CoreResult<u64> {
    let mut parts = ts.split(':');
    let mins: u64 = parts
        .next()
        .and_then(|p| p.parse().ok())
        .ok_or_else(|| CoreError::Conversion(format!("invalid CUE timestamp: {ts}")))?;
    let secs: u64 = parts
        .next()
        .and_then(|p| p.parse().ok())
        .ok_or_else(|| CoreError::Conversion(format!("invalid CUE timestamp: {ts}")))?;
    let frames: u64 = parts
        .next()
        .and_then(|p| p.parse().ok())
        .ok_or_else(|| CoreError::Conversion(format!("invalid CUE timestamp: {ts}")))?;

    // 75 CD frames per second -> floor(frames * 1000 / 75)
    Ok((mins * 60 + secs) * 1000 + (frames * 1000) / 75)
}
