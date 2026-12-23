use async_trait::async_trait;
use chrono::{Duration as ChronoDuration, Utc};
use governor::clock::DefaultClock;
use governor::state::{InMemoryState, NotKeyed};
use governor::{Quota, RateLimiter};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use serde::Deserialize;
use soulcrate_core::{
    CoreError, CoreResult, DiscogsClient, DiscogsRelease, DiscogsSearchQuery, DiscogsSearchResult,
    DiscogsTrack,
};
use soulcrate_db::SqliteDb;
use std::num::NonZeroU32;
use std::sync::Arc;

type DirectLimiter = RateLimiter<NotKeyed, InMemoryState, DefaultClock>;

#[derive(Debug, Clone)]
pub struct DiscogsConfig {
    pub base_url: String,
    pub token: Option<String>,
    pub user_agent: String,
    pub requests_per_minute: u32,
}

impl Default for DiscogsConfig {
    fn default() -> Self {
        Self {
            base_url: "https://api.discogs.com".to_string(),
            token: None,
            user_agent: "SoulCrate/0.1.0".to_string(),
            requests_per_minute: 60,
        }
    }
}

/// Discogs API v2 HTTP client with strict `governor` rate limiting and SQLite response cache.
pub struct DiscogsHttpClient {
    http: reqwest::Client,
    config: DiscogsConfig,
    limiter: Arc<DirectLimiter>,
    db: SqliteDb,
}

impl DiscogsHttpClient {
    pub fn new(config: DiscogsConfig, db: SqliteDb) -> CoreResult<Self> {
        let rpm = NonZeroU32::new(config.requests_per_minute.max(1)).ok_or_else(|| {
            CoreError::InvalidInput("requests_per_minute must be > 0".to_string())
        })?;
        let quota = Quota::per_minute(rpm);
        Self::with_quota(config, db, quota)
    }

    pub fn with_burst_for_test(
        config: DiscogsConfig,
        db: SqliteDb,
        burst: u32,
    ) -> CoreResult<Self> {
        let rpm = NonZeroU32::new(config.requests_per_minute.max(1)).ok_or_else(|| {
            CoreError::InvalidInput("requests_per_minute must be > 0".to_string())
        })?;
        let burst_nz = NonZeroU32::new(burst.max(1))
            .ok_or_else(|| CoreError::InvalidInput("burst must be > 0".to_string()))?;
        let quota = Quota::per_minute(rpm).allow_burst(burst_nz);
        Self::with_quota(config, db, quota)
    }

    fn with_quota(config: DiscogsConfig, db: SqliteDb, quota: Quota) -> CoreResult<Self> {
        let http = reqwest::Client::builder()
            .build()
            .map_err(|e| CoreError::Network(format!("reqwest client init failed: {e}")))?;
        let limiter = Arc::new(RateLimiter::direct(quota));
        Ok(Self {
            http,
            config,
            limiter,
            db,
        })
    }

    async fn get_json_text(&self, url: &str) -> CoreResult<String> {
        self.limiter.until_ready().await;

        let mut req = self
            .http
            .get(url)
            .header(USER_AGENT, &self.config.user_agent);
        if let Some(ref token) = self.config.token {
            req = req.header(AUTHORIZATION, format!("Discogs token={token}"));
        }

        let resp = req
            .send()
            .await
            .map_err(|e| CoreError::Network(format!("GET {url}: {e}")))?;

        let status = resp.status();
        if status.as_u16() == 429 {
            return Err(CoreError::RateLimited(
                "Discogs API returned HTTP 429".to_string(),
            ));
        }
        if !status.is_success() {
            return Err(CoreError::Network(format!(
                "Discogs API {url} returned HTTP {status}"
            )));
        }

        resp.text()
            .await
            .map_err(|e| CoreError::Network(format!("read body {url}: {e}")))
    }
}

#[derive(Debug, Deserialize)]
struct ApiSearchResponse {
    results: Vec<ApiSearchItem>,
}

#[derive(Debug, Deserialize)]
struct ApiSearchItem {
    id: u64,
    master_id: Option<u64>,
    title: String,
    year: Option<serde_json::Value>,
    thumb: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiReleaseResponse {
    id: u64,
    master_id: Option<u64>,
    title: String,
    year: Option<i32>,
    country: Option<String>,
    #[serde(default)]
    artists: Vec<ApiArtist>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    styles: Vec<String>,
    #[serde(default)]
    labels: Vec<ApiLabel>,
    #[serde(default)]
    formats: Vec<ApiFormat>,
    #[serde(default)]
    identifiers: Vec<ApiIdentifier>,
    #[serde(default)]
    images: Vec<ApiImage>,
    #[serde(default)]
    tracklist: Vec<ApiTrack>,
}

#[derive(Debug, Deserialize)]
struct ApiIdentifier {
    #[serde(rename = "type")]
    kind: Option<String>,
    value: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiFormat {
    name: String,
    #[serde(default)]
    descriptions: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ApiArtist {
    name: String,
    anv: Option<String>,
    join: Option<String>,
    role: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiLabel {
    name: String,
    catno: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiImage {
    #[serde(rename = "type")]
    kind: Option<String>,
    uri: String,
}

#[derive(Debug, Deserialize)]
struct ApiTrack {
    position: String,
    title: String,
    duration: Option<String>,
    #[serde(rename = "type_")]
    kind: Option<String>,
    #[serde(default)]
    artists: Vec<ApiArtist>,
    #[serde(default)]
    extraartists: Vec<ApiArtist>,
}

fn clean_discogs_artist(name: &str) -> String {
    let trimmed = name.trim();
    if let Some(idx) = trimmed.rfind(" (")
        && trimmed.ends_with(')')
    {
        let inner = &trimmed[idx + 2..trimmed.len() - 1];
        if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
            return trimmed[..idx].to_string();
        }
    }
    trimmed.to_string()
}

fn format_discogs_artists(artists: &[ApiArtist]) -> Option<String> {
    if artists.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (idx, a) in artists.iter().enumerate() {
        let display = a
            .anv
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| clean_discogs_artist(&a.name), str::to_owned);
        out.push_str(&display);

        if idx + 1 < artists.len() {
            let join = a.join.as_deref().map(str::trim).unwrap_or_default();
            if join == "," {
                out.push_str(", ");
            } else if !join.is_empty() {
                out.push(' ');
                out.push_str(join);
                out.push(' ');
            } else {
                out.push_str(", ");
            }
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn extract_extra_artists(extra: &[ApiArtist]) -> (Option<String>, Option<String>) {
    let mut composers: Vec<String> = Vec::new();
    let mut mix_artists: Vec<String> = Vec::new();

    for ea in extra {
        let role_lower = ea.role.as_deref().unwrap_or_default().to_ascii_lowercase();
        let name = ea
            .anv
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| clean_discogs_artist(&ea.name), str::to_owned);
        if name.is_empty() {
            continue;
        }

        if (role_lower.contains("composed")
            || role_lower.contains("music by")
            || role_lower.contains("music-by")
            || role_lower.contains("written-by")
            || role_lower.contains("written by")
            || role_lower.contains("songwriter"))
            && !composers.contains(&name)
        {
            composers.push(name.clone());
        }
        if role_lower.contains("remix") && !mix_artists.contains(&name) {
            mix_artists.push(name);
        }
    }

    let composer = if composers.is_empty() {
        None
    } else {
        Some(composers.join(", "))
    };
    let mix_artist = if mix_artists.is_empty() {
        None
    } else {
        Some(mix_artists.join(", "))
    };
    (composer, mix_artist)
}

fn parse_duration_ms(raw: Option<&str>) -> Option<u64> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.as_slice() {
        [mm, ss] => {
            let m: u64 = mm.parse().ok()?;
            let sec: u64 = ss.parse().ok()?;
            Some((m * 60 + sec) * 1000)
        }
        [hh, mm, ss] => {
            let h: u64 = hh.parse().ok()?;
            let m: u64 = mm.parse().ok()?;
            let sec: u64 = ss.parse().ok()?;
            Some((h * 3600 + m * 60 + sec) * 1000)
        }
        _ => None,
    }
}

fn parse_year_value(val: Option<&serde_json::Value>) -> Option<i32> {
    match val? {
        serde_json::Value::Number(n) => n.as_i64().and_then(|v| i32::try_from(v).ok()),
        serde_json::Value::String(s) => s.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn url_encode_component(raw: &str) -> String {
    raw.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

#[async_trait]
impl DiscogsClient for DiscogsHttpClient {
    async fn search_releases(
        &self,
        query: &DiscogsSearchQuery,
    ) -> CoreResult<Vec<DiscogsSearchResult>> {
        let cache_key = format!(
            "search:{}:{}:{}",
            query.artist.to_ascii_lowercase(),
            query.album.to_ascii_lowercase(),
            query.year.unwrap_or(0)
        );

        let body = if let Some(cached) = self.db.get_discogs_cache(&cache_key).await? {
            cached
        } else {
            let mut url = format!(
                "{}/database/search?type=release&artist={}&release_title={}&per_page=10",
                self.config.base_url.trim_end_matches('/'),
                url_encode_component(&query.artist),
                url_encode_component(&query.album),
            );
            if let Some(y) = query.year {
                use std::fmt::Write;
                let _ = write!(url, "&year={y}");
            }
            let text = self.get_json_text(&url).await?;
            self.db
                .set_discogs_cache(
                    &cache_key,
                    &text,
                    None,
                    Utc::now() + ChronoDuration::hours(24),
                )
                .await?;
            text
        };

        let parsed: ApiSearchResponse = serde_json::from_str(&body)
            .map_err(|e| CoreError::Network(format!("parse discogs search JSON: {e}")))?;

        Ok(parsed
            .results
            .into_iter()
            .map(|item| DiscogsSearchResult {
                release_id: item.id,
                master_id: item.master_id,
                title: item.title,
                year: parse_year_value(item.year.as_ref()),
                thumb_url: item.thumb,
            })
            .collect())
    }

    async fn get_release(&self, release_id: u64) -> CoreResult<DiscogsRelease> {
        let cache_key = format!("release:{release_id}");
        let body = if let Some(cached) = self.db.get_discogs_cache(&cache_key).await? {
            cached
        } else {
            let url = format!(
                "{}/releases/{release_id}",
                self.config.base_url.trim_end_matches('/')
            );
            let text = self.get_json_text(&url).await?;
            self.db
                .set_discogs_cache(
                    &cache_key,
                    &text,
                    None,
                    Utc::now() + ChronoDuration::days(7),
                )
                .await?;
            text
        };

        let raw: ApiReleaseResponse = serde_json::from_str(&body)
            .map_err(|e| CoreError::Network(format!("parse discogs release JSON: {e}")))?;

        let artist =
            format_discogs_artists(&raw.artists).unwrap_or_else(|| "Unknown Artist".to_string());

        let label = raw.labels.first().map(|l| l.name.clone());
        let catalog_number = raw
            .labels
            .first()
            .and_then(|l| l.catno.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"))
            .map(str::to_owned);
        let format = raw.formats.first().map(|f| {
            if f.descriptions.is_empty() {
                f.name.clone()
            } else {
                format!("{}, {}", f.name, f.descriptions.join(", "))
            }
        });
        let barcode = raw
            .identifiers
            .iter()
            .find(|id| {
                id.kind
                    .as_deref()
                    .is_some_and(|k| k.eq_ignore_ascii_case("barcode"))
            })
            .and_then(|id| id.value.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let mut cover_urls: Vec<String> = Vec::new();
        for img in raw
            .images
            .iter()
            .filter(|img| img.kind.as_deref() == Some("primary"))
            .chain(
                raw.images
                    .iter()
                    .filter(|img| img.kind.as_deref() != Some("primary")),
            )
        {
            if !img.uri.trim().is_empty() && !cover_urls.contains(&img.uri) {
                cover_urls.push(img.uri.clone());
            }
        }
        let cover_url = cover_urls.first().cloned();

        let tracklist = raw
            .tracklist
            .into_iter()
            .filter(|t| t.kind.as_deref().unwrap_or("track") == "track")
            .map(|t| {
                let (composer, mix_artist) = extract_extra_artists(&t.extraartists);
                DiscogsTrack {
                    position: t.position,
                    title: t.title,
                    artist: format_discogs_artists(&t.artists),
                    composer,
                    mix_artist,
                    duration_ms: parse_duration_ms(t.duration.as_deref()),
                }
            })
            .collect();

        Ok(DiscogsRelease {
            release_id: raw.id,
            master_id: raw.master_id,
            artist,
            title: raw.title,
            year: raw.year,
            genres: raw.genres,
            styles: raw.styles,
            label,
            catalog_number,
            country: raw.country,
            format,
            barcode,
            cover_url,
            cover_urls,
            tracklist,
        })
    }

    async fn download_cover(&self, url: &str) -> CoreResult<(Vec<u8>, String)> {
        self.limiter.until_ready().await;

        let resp = self
            .http
            .get(url)
            .header(USER_AGENT, &self.config.user_agent)
            .send()
            .await
            .map_err(|e| CoreError::Network(format!("GET cover {url}: {e}")))?;

        if !resp.status().is_success() {
            return Err(CoreError::Network(format!(
                "cover download {url} returned HTTP {}",
                resp.status()
            )));
        }

        let mime = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_string();

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| CoreError::Network(format!("read cover bytes {url}: {e}")))?;

        Ok((bytes.to_vec(), mime))
    }
}
