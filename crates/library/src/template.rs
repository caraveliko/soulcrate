use soulcrate_core::{CoreError, CoreResult, PathTemplateContext};
use std::path::PathBuf;

/// Sanitizes a single path segment by replacing OS-unsafe characters with `_`
/// and trimming leading/trailing dots or whitespace.
#[must_use]
pub fn sanitize_path_component(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "Unknown".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Renders a configurable path template into a destination `PathBuf`.
///
/// Supported placeholders:
/// `{LibraryRoot}`, `{Genre}`, `{AlbumArtist}`, `{Artist}`, `{Year}`, `{Album}`,
/// `{Format}`, `{Disc}`, `{Track}`, `{Track:02d}`, `{Title}`, `{ext}`.
pub fn render_track_path(template: &str, ctx: &PathTemplateContext) -> CoreResult<PathBuf> {
    if template.trim().is_empty() {
        return Err(CoreError::InvalidInput(
            "path template cannot be empty".to_string(),
        ));
    }

    let year_str = ctx
        .year
        .map_or_else(|| "0000".to_string(), |y| format!("{y:04}"));

    let root_str = ctx.library_root.to_string_lossy();
    let mut rendered = template
        .replace("{LibraryRoot}", &root_str)
        .replace("{Genre}", &sanitize_path_component(&ctx.genre))
        .replace("{AlbumArtist}", &sanitize_path_component(&ctx.album_artist))
        .replace("{Artist}", &sanitize_path_component(&ctx.artist))
        .replace("{Year}", &year_str)
        .replace("{Album}", &sanitize_path_component(&ctx.album))
        .replace("{Format}", &sanitize_path_component(&ctx.format))
        .replace("{Disc}", &ctx.disc.to_string())
        .replace("{Track:02d}", &format!("{:02}", ctx.track))
        .replace("{Track}", &ctx.track.to_string())
        .replace("{Title}", &sanitize_path_component(&ctx.title))
        .replace("{ext}", &sanitize_path_component(&ctx.ext));

    // Collapse accidental double slashes if LibraryRoot had a trailing slash
    while rendered.contains("//") {
        rendered = rendered.replace("//", "/");
    }

    Ok(PathBuf::from(rendered))
}
