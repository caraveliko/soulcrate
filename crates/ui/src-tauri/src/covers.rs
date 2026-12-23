use serde::Deserialize;
use soulcrate_core::{AlbumWithTracks, LibraryRepository, MetadataStore};
use soulcrate_db::SqliteDb;
use soulcrate_library::{CoverCache, LoftyMetadataStore};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub struct CoverImage {
    pub bytes: Vec<u8>,
    pub mime: String,
}

fn online_dir(cache: &CoverCache) -> PathBuf {
    cache.dir().join("online")
}

fn mime_for_ext(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    }
}

fn ext_for_mime(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        m if m.contains("png") => "png",
        m if m.contains("webp") => "webp",
        _ => "jpg",
    }
}

const MISS_TTL_SECS: u64 = 30 * 24 * 60 * 60; // 30 days

fn artist_key(name: &str) -> String {
    CoverCache::hash_bytes(name.trim().to_lowercase().as_bytes())
}

async fn has_fresh_miss(cache: &CoverCache, stem: &str) -> bool {
    let path = online_dir(cache).join(format!("{stem}.miss"));
    let Ok(meta) = tokio::fs::metadata(&path).await else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    modified
        .elapsed()
        .map(|age| age.as_secs() < MISS_TTL_SECS)
        .unwrap_or(false)
}

async fn write_miss(cache: &CoverCache, stem: &str) {
    let dir = online_dir(cache);
    if tokio::fs::create_dir_all(&dir).await.is_ok() {
        let _ = tokio::fs::write(dir.join(format!("{stem}.miss")), b"").await;
    }
}

async fn clear_miss(cache: &CoverCache, stem: &str) {
    let _ = tokio::fs::remove_file(online_dir(cache).join(format!("{stem}.miss"))).await;
}

async fn read_online_cached(cache: &CoverCache, stem: &str) -> Option<CoverImage> {
    let dir = online_dir(cache);
    for ext in ["jpg", "png", "webp"] {
        let path = dir.join(format!("{stem}.{ext}"));
        if let Ok(bytes) = tokio::fs::read(&path).await
            && !bytes.is_empty()
        {
            return Some(CoverImage {
                bytes,
                mime: mime_for_ext(ext).to_string(),
            });
        }
    }
    None
}

async fn write_online_cached(
    cache: &CoverCache,
    stem: &str,
    bytes: &[u8],
    mime: &str,
) -> Result<(), String> {
    let dir = online_dir(cache);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    let ext = ext_for_mime(mime);
    let path = dir.join(format!("{stem}.{ext}"));
    let tmp = dir.join(format!(".{stem}-{}.tmp", Uuid::new_v4()));
    tokio::fs::write(&tmp, bytes)
        .await
        .map_err(|e| e.to_string())?;
    tokio::fs::rename(&tmp, &path)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

async fn load_local_album_cover(album: &AlbumWithTracks) -> Option<CoverImage> {
    if let Some(ref cover_path) = album.album.cover_path {
        let p = PathBuf::from(cover_path);
        if p.is_file()
            && let Ok(bytes) = tokio::fs::read(&p).await
            && !bytes.is_empty()
        {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            return Some(CoverImage {
                bytes,
                mime: mime_for_ext(&ext).to_string(),
            });
        }
    }

    let track_path = album
        .tracks
        .iter()
        .find(|t| t.missing_at.is_none())
        .or_else(|| album.tracks.first())
        .map(|t| PathBuf::from(&t.file_path));

    if let Some(path) = track_path
        && path.is_file()
    {
        let cover = tokio::task::spawn_blocking(move || LoftyMetadataStore.read_cover_art(&path))
            .await
            .ok()?;
        if let Ok(Some((bytes, mime))) = cover
            && !bytes.is_empty()
        {
            return Some(CoverImage { bytes, mime });
        }
    }

    None
}

pub async fn resolve_album_cover(
    db: &SqliteDb,
    cache: &CoverCache,
    album_id: Uuid,
    size: Option<u32>,
) -> Option<CoverImage> {
    let source = if let Some(cached) = read_online_cached(cache, &format!("album-{album_id}")).await
    {
        cached
    } else {
        let album = db.get_album(album_id).await.ok()??;
        load_local_album_cover(&album).await?
    };

    maybe_resize(cache, source, size).await
}

pub async fn resolve_track_cover(
    db: &SqliteDb,
    cache: &CoverCache,
    track_id: Uuid,
    size: Option<u32>,
) -> Option<CoverImage> {
    let tracks = db.list_tracks_by_ids(&[track_id]).await.ok()?;
    let album_id = tracks.first()?.album_id;
    resolve_album_cover(db, cache, album_id, size).await
}

pub async fn resolve_artist_photo(
    cache: &CoverCache,
    artist_name: &str,
    size: Option<u32>,
) -> Option<CoverImage> {
    let key = artist_key(artist_name);
    let source = read_online_cached(cache, &format!("artist-{key}")).await?;
    maybe_resize(cache, source, size).await
}

async fn maybe_resize(cache: &CoverCache, source: CoverImage, size: Option<u32>) -> Option<CoverImage> {
    let Some(size) = size else {
        return Some(source);
    };
    let source_hash = CoverCache::hash_bytes(&source.bytes);
    match cache
        .thumbnail(&source_hash, &source.bytes, &source.mime, size)
        .await
    {
        Ok(bytes) => Some(CoverImage {
            bytes,
            mime: "image/jpeg".to_string(),
        }),
        Err(e) => {
            tracing::warn!(error = %e, "cover thumbnail generation failed; serving original");
            Some(source)
        }
    }
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent("SoulCrate/0.1 (local music library)")
        .build()
        .map_err(|e| e.to_string())
}

async fn download_image(client: &reqwest::Client, url: &str) -> Result<CoverImage, String> {
    let res = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("image request failed with status {}", res.status()));
    }
    let mime = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .to_string();
    if !mime.starts_with("image/") {
        return Err(format!("unexpected content-type: {mime}"));
    }
    let bytes = res.bytes().await.map_err(|e| e.to_string())?.to_vec();
    if bytes.is_empty() {
        return Err("empty image response".to_string());
    }
    Ok(CoverImage { bytes, mime })
}

#[derive(Deserialize)]
struct ItunesResponse {
    results: Vec<ItunesAlbum>,
}

#[derive(Deserialize)]
struct ItunesAlbum {
    #[serde(rename = "artworkUrl100")]
    artwork_url_100: Option<String>,
    #[serde(rename = "artistName")]
    artist_name: Option<String>,
    #[serde(rename = "collectionName")]
    collection_name: Option<String>,
}

#[derive(Deserialize)]
struct DeezerAlbumResponse {
    data: Vec<DeezerAlbum>,
}

#[derive(Deserialize)]
struct DeezerAlbum {
    title: Option<String>,
    cover_xl: Option<String>,
    cover_big: Option<String>,
    artist: Option<DeezerArtistRef>,
}

#[derive(Deserialize)]
struct DeezerArtistRef {
    name: Option<String>,
}

#[derive(Deserialize)]
struct DeezerArtistResponse {
    data: Vec<DeezerArtist>,
}

#[derive(Deserialize)]
struct DeezerArtist {
    name: Option<String>,
    picture_xl: Option<String>,
    picture_big: Option<String>,
}

fn norm(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn match_score(expected_artist: &str, expected_title: &str, got_artist: &str, got_title: &str) -> u8 {
    let ea = norm(expected_artist);
    let et = norm(expected_title);
    let ga = norm(got_artist);
    let gt = norm(got_title);
    let mut score = 0u8;
    if !ea.is_empty() && !ga.is_empty() {
        if ea == ga {
            score += 2;
        } else if ga.contains(&ea) || ea.contains(&ga) {
            score += 1;
        }
    }
    if !et.is_empty() && !gt.is_empty() {
        if et == gt {
            score += 2;
        } else if gt.contains(&et) || et.contains(&gt) {
            score += 1;
        }
    }
    score
}

async fn search_itunes_album_cover(
    client: &reqwest::Client,
    artist: &str,
    title: &str,
) -> Option<String> {
    let term = format!("{artist} {title}");
    let res = client
        .get("https://itunes.apple.com/search")
        .query(&[("term", term.as_str()), ("entity", "album"), ("limit", "5")])
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let body: ItunesResponse = res.json().await.ok()?;
    body.results
        .into_iter()
        .filter_map(|item| {
            let url = item.artwork_url_100?;
            let score = match_score(
                artist,
                title,
                item.artist_name.as_deref().unwrap_or(""),
                item.collection_name.as_deref().unwrap_or(""),
            );
            (score >= 2).then_some((score, url))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, url)| url.replace("100x100bb", "600x600bb"))
}

async fn search_deezer_album_cover(
    client: &reqwest::Client,
    artist: &str,
    title: &str,
) -> Option<String> {
    let q = format!("{artist} {title}");
    let res = client
        .get("https://api.deezer.com/search/album")
        .query(&[("q", q.as_str()), ("limit", "5")])
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let body: DeezerAlbumResponse = res.json().await.ok()?;
    body.data
        .into_iter()
        .filter_map(|item| {
            let url = item.cover_xl.or(item.cover_big)?;
            let score = match_score(
                artist,
                title,
                item.artist
                    .as_ref()
                    .and_then(|a| a.name.as_deref())
                    .unwrap_or(""),
                item.title.as_deref().unwrap_or(""),
            );
            (score >= 2).then_some((score, url))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, url)| url)
}

async fn search_deezer_artist_photo(client: &reqwest::Client, artist: &str) -> Option<String> {
    let res = client
        .get("https://api.deezer.com/search/artist")
        .query(&[("q", artist), ("limit", "5")])
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let body: DeezerArtistResponse = res.json().await.ok()?;
    let target = norm(artist);
    body.data
        .into_iter()
        .filter_map(|item| {
            let url = item.picture_xl.or(item.picture_big)?;
            // Skip Deezer's generic placeholder silhouette (contains empty hash).
            if url.contains("/images/artist//") || url.contains("000000") {
                return None;
            }
            let got = norm(item.name.as_deref().unwrap_or(""));
            let score: u8 = if got == target {
                3
            } else if !got.is_empty() && (got.contains(&target) || target.contains(&got)) {
                1
            } else {
                0
            };
            (score >= 1).then_some((score, url))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, url)| url)
}

/// Fetches an album cover from iTunes or Deezer and stores it in the internal app cache.
/// Never modifies files on the user's NAS.
pub async fn fetch_and_cache_album_cover(
    db: &SqliteDb,
    cache: &Arc<CoverCache>,
    album_id: Uuid,
    force: bool,
) -> Result<bool, String> {
    let stem = format!("album-{album_id}");
    if !force {
        if read_online_cached(cache, &stem).await.is_some() {
            return Ok(true);
        }
        if has_fresh_miss(cache, &stem).await {
            return Ok(false);
        }
    }

    let album = db
        .get_album(album_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("album {album_id} not found"))?;

    if !force && load_local_album_cover(&album).await.is_some() {
        return Ok(true);
    }

    let artist = album.album.album_artist.trim();
    let title = album.album.title.trim();
    let client = http_client()?;

    let url = match search_itunes_album_cover(&client, artist, title).await {
        Some(u) => Some(u),
        None => search_deezer_album_cover(&client, artist, title).await,
    };

    let Some(url) = url else {
        write_miss(cache, &stem).await;
        return Ok(false);
    };

    let image = download_image(&client, &url).await?;
    write_online_cached(cache, &stem, &image.bytes, &image.mime).await?;
    clear_miss(cache, &stem).await;
    Ok(true)
}

/// Fetches an artist photo from Deezer and stores it in the internal app cache.
pub async fn fetch_and_cache_artist_photo(
    cache: &Arc<CoverCache>,
    artist_name: &str,
    force: bool,
) -> Result<bool, String> {
    let key = artist_key(artist_name);
    let stem = format!("artist-{key}");
    if !force {
        if read_online_cached(cache, &stem).await.is_some() {
            return Ok(true);
        }
        if has_fresh_miss(cache, &stem).await {
            return Ok(false);
        }
    }

    let client = http_client()?;
    let Some(url) = search_deezer_artist_photo(&client, artist_name).await else {
        write_miss(cache, &stem).await;
        return Ok(false);
    };

    let image = download_image(&client, &url).await?;
    write_online_cached(cache, &stem, &image.bytes, &image.mime).await?;
    clear_miss(cache, &stem).await;
    Ok(true)
}

/// Minimal percent-decoding for URI path segments.
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h1), Some(h2)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((h1 << 4) | h2);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(10 + b - b'a'),
        b'A'..=b'F' => Some(10 + b - b'A'),
        _ => None,
    }
}

pub fn parse_size_param(query: Option<&str>) -> Option<u32> {
    let q = query?;
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == "size"
            && let Ok(n) = v.parse::<u32>()
        {
            return Some(n);
        }
    }
    None
}
