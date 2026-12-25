//! Faza 52: the bot API, `/api/bot/*` — read-only endpoints for programs
//! (Discord and Telegram bots, Home Assistant, n8n, own scripts), opened by
//! an API key in the `X-Lisek-Api-Key` header and by nothing else: no
//! session, no `?key=`, no CORS.
//!
//! One scope opens one group of endpoints ([`Bot`] with a [`Scope`]). The
//! key's libraries and age limit go into every query, counts included
//! (`lisek_db::bot`); file paths and the names of people who report problems
//! are left out unless the key was made to carry them.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, TimeDelta, Utc};
use lisek_db::bot as db;
use lisek_db::bot::Card;
use lisek_notifications::text;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::api_keys::{ApiClient, KeyRefusal};
use crate::auth::{AuthError, error_body};
use crate::state::SharedState;

/// Version of the answers' shape. Fields may be added; one is never renamed,
/// removed or given another meaning without a new number.
pub const SCHEMA_VERSION: u32 = 1;

// --- Who asks ---------------------------------------------------------------------------------

/// A scope of the bot API.
pub trait Scope: Send + Sync + 'static {
    const NAME: &'static str;
}

macro_rules! scopes {
    ($($name:ident = $text:literal),* $(,)?) => {$(
        pub struct $name;
        impl Scope for $name { const NAME: &'static str = $text; }
    )*};
}
scopes!(
    Libraries = "libraries:read",
    Media = "media:recent",
    Warnings = "warnings:read",
    Reports = "reports:read",
    Games = "games:read",
    Events = "events:read",
);

/// A key with the scope `S`.
pub struct Bot<S: Scope>(pub ApiClient, pub(crate) PhantomData<S>);

/// In front of the whole group: a known, admitted key, whatever its scopes.
pub struct BotGuard;

async fn admitted(parts: &mut Parts, state: &SharedState) -> Result<ApiClient, AuthErrorForBots> {
    if crate::api_keys::presented_key(parts).is_none() {
        return Err(AuthErrorForBots(None));
    }
    ApiClient::from_request_parts(parts, state).await.map_err(|e| AuthErrorForBots(Some(e)))
}

/// The refusals of a key in words about keys, not about sessions.
pub struct AuthErrorForBots(Option<AuthError>);

impl IntoResponse for AuthErrorForBots {
    fn into_response(self) -> Response {
        match self.0 {
            None | Some(AuthError::MissingToken) => error_body(StatusCode::UNAUTHORIZED, "missing_api_key", None),
            Some(AuthError::InvalidToken) => error_body(StatusCode::UNAUTHORIZED, "invalid_api_key", None),
            Some(other) => other.into_response(),
        }
    }
}

impl FromRequestParts<SharedState> for BotGuard {
    type Rejection = AuthErrorForBots;

    async fn from_request_parts(parts: &mut Parts, state: &SharedState) -> Result<Self, Self::Rejection> {
        admitted(parts, state).await.map(|_| BotGuard)
    }
}

impl<S: Scope> FromRequestParts<SharedState> for Bot<S> {
    type Rejection = AuthErrorForBots;

    async fn from_request_parts(parts: &mut Parts, state: &SharedState) -> Result<Self, Self::Rejection> {
        let client = admitted(parts, state).await?;
        if !client.has(S::NAME) {
            return Err(AuthErrorForBots(Some(AuthError::ApiKey(KeyRefusal::Scope))));
        }
        Ok(Bot(client, PhantomData))
    }
}

// --- Answers ----------------------------------------------------------------------------------

/// `{error_code, message, message_pl}`; the request id is in `X-Request-Id`.
#[derive(Debug)]
pub struct BotError(pub StatusCode, pub &'static str);

impl IntoResponse for BotError {
    fn into_response(self) -> Response {
        error_body(self.0, self.1, None)
    }
}

impl From<lisek_db::DbError> for BotError {
    fn from(err: lisek_db::DbError) -> Self {
        tracing::error!(%err, "a bot API query failed");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

pub(crate) fn bad(code: &'static str) -> BotError {
    BotError(StatusCode::BAD_REQUEST, code)
}

pub(crate) fn pool(state: &SharedState) -> Result<lisek_db::PgPool, BotError> {
    state.pool().ok_or(BotError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

/// May be kept by the program that asked, and asked about again (`ETag`).
const REVALIDATE: &str = "private, no-cache";
/// People's words, what is broken on the server: not to be stored on the way.
pub(crate) const NO_STORE: &str = "private, no-store";

/// JSON with an `ETag` of its content, so an unchanged answer costs a 304
/// without a body (`http_cache::not_modified`).
pub(crate) fn answer<T: Serialize>(value: &T, cache: &'static str) -> Result<Response, BotError> {
    let bytes = serde_json::to_vec(value).map_err(|err| {
        tracing::error!(%err, "a bot API answer did not serialize");
        BotError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    })?;
    let etag = crate::http_cache::etag(&bytes);
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if let Ok(etag) = HeaderValue::from_str(&etag) {
        headers.insert(header::ETAG, etag);
    }
    Ok(response)
}

/// Opaque to clients: a time and what breaks a tie.
fn cursor(at: DateTime<Utc>, key: &str) -> String {
    URL_SAFE_NO_PAD.encode(format!("{}|{key}", at.timestamp_micros()))
}

fn parse_cursor(text: &str) -> Result<(DateTime<Utc>, String), BotError> {
    let invalid = || bad("invalid_cursor");
    if text.len() > 400 {
        return Err(invalid());
    }
    let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| invalid())?;
    let plain = String::from_utf8(bytes).map_err(|_| invalid())?;
    let (micros, key) = plain.split_once('|').ok_or_else(invalid)?;
    let at = micros.parse().ok().and_then(DateTime::from_timestamp_micros).ok_or_else(invalid)?;
    if key.is_empty() || key.chars().any(char::is_control) {
        return Err(invalid());
    }
    Ok((at, key.to_owned()))
}

/// "a,b,c" of known words.
fn words(list: Option<&str>, known: &[&str], error: &'static str) -> Result<Option<Vec<String>>, BotError> {
    let mut out: Vec<String> = Vec::new();
    for word in list.unwrap_or("").split(',').map(str::trim).filter(|w| !w.is_empty()) {
        if !known.contains(&word) {
            return Err(bad(error));
        }
        out.push(word.to_owned());
    }
    Ok((!out.is_empty()).then_some(out))
}

fn uuids(list: Option<&str>) -> Result<Option<Vec<Uuid>>, BotError> {
    let mut out = Vec::new();
    for id in list.unwrap_or("").split(',').map(str::trim).filter(|w| !w.is_empty()).take(200) {
        out.push(Uuid::parse_str(id).map_err(|_| bad("invalid_library"))?);
    }
    Ok((!out.is_empty()).then_some(out))
}

// --- Titles -----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BotLibraryRef {
    pub id: Uuid,
    pub name: String,
}

/// A file before or after a re-upload.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BotFileFacts {
    /// Lines of the picture: 1080, 2160 …
    pub height: Option<i64>,
    pub size_bytes: Option<i64>,
    pub video_codec: Option<String>,
    pub bitrate_kbps: Option<i64>,
    pub duration_seconds: Option<f64>,
}

/// What a re-upload changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BotReupload {
    pub before: BotFileFacts,
    pub after: BotFileFacts,
}

/// The stored change without the file's date and fingerprint.
pub(crate) fn reupload(change: Option<&Value>) -> Option<BotReupload> {
    let side = |name: &str| {
        let v = change?.get(name)?;
        Some(BotFileFacts {
            height: v["height"].as_i64(),
            size_bytes: v["size"].as_i64(),
            video_codec: v["video_codec"].as_str().map(|c| text::clip(&text::line(c), 40)),
            bitrate_kbps: v["bitrate_kbps"].as_i64(),
            duration_seconds: v["duration"].as_f64(),
        })
    };
    Some(BotReupload { before: side("before")?, after: side("after")? })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct BotEpisode {
    pub item_id: Uuid,
    pub season: i32,
    pub episode: i32,
    /// The last episode of a file with several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_episode: Option<i32>,
    pub title: Option<String>,
}

pub(crate) const OVERVIEW: usize = 500;

pub(crate) fn short(value: Option<&str>, max: usize) -> Option<String> {
    value.map(text::line).filter(|v| !v.is_empty()).map(|v| text::clip(&v, max))
}

/// The address of a picture for a key (relative: the program knows the
/// server's address). A 404 there means there is no picture.
pub(crate) fn picture_link(kind: &str, id: Uuid) -> String {
    let kind = match kind {
        "album" | "audiobook" | "ebook" => kind,
        _ => "item",
    };
    format!("/api/bot/images/{kind}/{id}")
}

pub(crate) fn episode_of(card: &Card) -> Option<BotEpisode> {
    Some(BotEpisode {
        item_id: card.id,
        season: card.season?,
        episode: card.episode?,
        end_episode: card.end_episode.filter(|e| Some(*e) != card.episode),
        title: short(card.episode_title.as_deref(), 200),
    })
}

pub(crate) fn ranges(episodes: &[BotEpisode]) -> String {
    let list: Vec<text::Episode> = episodes.iter().map(|e| text::Episode { season: e.season, number: e.episode, end: e.end_episode }).collect();
    text::episode_ranges(&list)
}

// --- GET /api/bot/libraries ----------------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
#[schema(example = json!({"schema_version": 1, "libraries": [{"id": "a1f20000-0000-4000-8000-000000000001", "name": "Filmy", "subtitle": null, "type": "movies", "items": 412,
    "counts": {"movies": 412, "series": 0, "episodes": 0, "concerts": 0, "albums": 0, "tracks": 0, "audiobooks": 0, "ebooks": 0, "missing": 3},
    "size_bytes": 5120000000000i64, "duration_seconds": 2664000, "last_scan": {"status": "completed", "finished_at": "2026-12-24T18:02:11Z", "files": 415, "unreadable_files": 0}, "available": true, "paths": null}]}))]
pub struct BotLibraries {
    pub schema_version: u32,
    pub libraries: Vec<BotLibrary>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotLibrary {
    pub id: Uuid,
    pub name: String,
    pub subtitle: Option<String>,
    /// `movies`, `tv_shows`, `concerts`, `music`, `audiobooks`, `ebooks`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Titles: films, series, concerts, albums or books.
    pub items: i64,
    pub counts: BotLibraryCounts,
    pub size_bytes: i64,
    pub duration_seconds: i64,
    /// Every folder of the library answers.
    pub available: bool,
    pub last_scan: Option<BotScan>,
    /// Only for a key that may show paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotLibraryCounts {
    pub movies: i64,
    pub concerts: i64,
    pub series: i64,
    pub episodes: i64,
    pub albums: i64,
    pub tracks: i64,
    pub audiobooks: i64,
    pub ebooks: i64,
    /// Films and episodes whose file is gone.
    pub missing: i64,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotScan {
    /// `completed`, `failed`, `cancelled`.
    pub status: String,
    pub finished_at: Option<DateTime<Utc>>,
    /// Files in the library's folders. Missing for a key with an age limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unreadable_files: Option<i32>,
}

/// Libraries with folders that do not answer: their names and those folders.
type Silent = HashMap<Uuid, (String, Vec<String>)>;
static FOLDERS: LazyLock<Mutex<Option<(Instant, Silent)>>> = LazyLock::new(Default::default);

#[cfg(test)]
pub(crate) fn forget_folders() {
    *FOLDERS.lock().unwrap() = None;
}

/// Which libraries' folders do not answer, asked at most every 30 seconds.
pub(crate) async fn folders_answer(pool: &lisek_db::PgPool) -> Result<Silent, lisek_db::DbError> {
    if let Ok(kept) = FOLDERS.lock()
        && let Some((at, value)) = kept.as_ref()
        && at.elapsed() < Duration::from_secs(30)
    {
        return Ok(value.clone());
    }
    let libraries = lisek_db::bot::library_folders(pool).await?;
    let checks = libraries.into_iter().map(|(id, name, folders)| async move {
        let answers = futures_util::future::join_all(folders.iter().map(|f| crate::dashboard::reachable(f.clone()))).await;
        let silent: Vec<String> = folders.into_iter().zip(answers).filter(|(_, ok)| !ok).map(|(f, _)| f).collect();
        (id, name, silent)
    });
    let silent: Silent =
        futures_util::future::join_all(checks).await.into_iter().filter(|(_, _, silent)| !silent.is_empty()).map(|(id, name, silent)| (id, (name, silent))).collect();
    if let Ok(mut kept) = FOLDERS.lock() {
        *kept = Some((Instant::now(), silent.clone()));
    }
    Ok(silent)
}

/// The libraries the key sees: how much is in them, the last scan, whether
/// their folders answer.
#[utoipa::path(get, path = "/api/bot/libraries", tag = "Bot API",
    responses((status = 200, body = BotLibraries), (status = 304), (status = 401, description = "missing_api_key / invalid_api_key / api_key_expired", body = crate::auth::ErrorBody),
        (status = 403, description = "missing_scope / ip_not_allowed", body = crate::auth::ErrorBody), (status = 429, description = "rate_limited, with Retry-After", body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["libraries:read"])))]
pub async fn libraries(Bot(client, _): Bot<Libraries>, State(state): State<SharedState>) -> Result<Response, BotError> {
    let pool = pool(&state)?;
    let silent = folders_answer(&pool).await?;
    let limited = client.limits.max_age_rating.is_some();
    let rows = db::libraries(&pool, &client.access()).await?;
    let libraries = rows
        .into_iter()
        .map(|r| {
            let concerts = r.kind == "concerts";
            let counts = BotLibraryCounts {
                movies: if concerts { 0 } else { r.movies },
                concerts: if concerts { r.movies } else { 0 },
                series: r.series,
                episodes: r.episodes,
                albums: r.albums,
                tracks: r.tracks,
                audiobooks: r.audiobooks,
                ebooks: r.ebooks,
                missing: r.missing,
            };
            BotLibrary {
                id: r.id,
                name: r.name,
                subtitle: r.subtitle,
                kind: r.kind,
                items: r.movies + r.series + r.albums + r.audiobooks + r.ebooks,
                counts,
                size_bytes: r.size_bytes,
                duration_seconds: r.duration_seconds as i64,
                available: !silent.contains_key(&r.id),
                last_scan: r.scan_status.map(|status| BotScan {
                    status,
                    finished_at: r.scan_finished_at,
                    // They count files the age limit hides.
                    files: r.scan_files.filter(|_| !limited),
                    unreadable_files: r.scan_failed_files.filter(|_| !limited),
                }),
                paths: client.limits.show_paths.then_some(r.root_paths),
            }
        })
        .collect();
    answer(&BotLibraries { schema_version: SCHEMA_VERSION, libraries }, REVALIDATE)
}

// --- GET /api/bot/media/recent ---------------------------------------------------------------------

const RECENT_TYPES: &[&str] = &["movie", "series", "episode", "concert", "album", "audiobook", "ebook"];
const RECENT_DAYS: i64 = 90;

#[derive(Deserialize, utoipa::IntoParams)]
pub struct RecentQuery {
    /// Comma-separated: `movie`, `series`, `concert`, `album`, `audiobook`, `ebook`.
    #[serde(rename = "type")]
    #[param(rename = "type", example = "movie,series")]
    pub kind: Option<String>,
    /// Library ids, comma-separated.
    pub library: Option<String>,
    /// Added or re-uploaded at or after this moment (RFC 3339). Default: the last 90 days.
    #[param(example = "2026-12-20T00:00:00Z")]
    pub since: Option<DateTime<Utc>>,
    /// Every episode on its own (`type: "episode"`) instead of a series and a day together.
    #[serde(default)]
    pub flat: bool,
    /// `next_cursor` of the previous page.
    pub cursor: Option<String>,
    /// 1–100 (default 20).
    pub limit: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(example = json!({"schema_version": 1, "items": [{"id": "movie:77aa0000-0000-4000-8000-000000000002", "event": "added", "type": "movie", "item_id": "77aa0000-0000-4000-8000-000000000002",
    "library": {"id": "a1f20000-0000-4000-8000-000000000001", "name": "Filmy"}, "title": "Lis w mieście", "year": 2026, "overview": "Młody lis trafia do wielkiego miasta…",
    "genres": ["Przygodowy"], "rating": 7.8, "age_rating": 7, "duration_seconds": 5880, "poster": "/api/bot/images/item/77aa0000-0000-4000-8000-000000000002", "at": "2026-12-24T18:02:11Z"}], "next_cursor": null}))]
pub struct BotRecent {
    pub schema_version: u32,
    /// Newest first.
    pub items: Vec<BotRecentItem>,
    /// Missing on the last page.
    pub next_cursor: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotRecentItem {
    /// Stays the same while the entry does (a series: one per day).
    pub id: String,
    /// `added` or `reuploaded` ("Zreuploadowano": the file was replaced).
    pub event: &'static str,
    pub at: DateTime<Utc>,
    /// `movie`, `series`, `episode`, `concert`, `album`, `audiobook`, `ebook`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The film, concert, album or book; for a series, the item its picture belongs to.
    pub item_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_id: Option<Uuid>,
    pub library: BotLibraryRef,
    pub title: String,
    pub year: Option<i32>,
    /// The artist of an album or concert, the author of a book.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// At most 500 characters.
    pub overview: Option<String>,
    pub genres: Vec<String>,
    /// 0–10.
    pub rating: Option<f64>,
    pub age_rating: Option<i32>,
    pub duration_seconds: Option<i64>,
    /// The picture's address on this server; needs the same key. `?w=342`,
    /// `500`, `780`, `1280` for a smaller copy. 404: there is no picture.
    pub poster: String,
    /// "S02E04-E06".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episodes_label: Option<String>,
    /// At most 200, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub episodes: Vec<BotEpisode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episodes_total: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reupload: Option<BotReupload>,
    /// Only for a key that may show paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

fn recent_item(entry: db::RecentEntry, cards: &HashMap<Uuid, Card>, paths: bool) -> Option<BotRecentItem> {
    let first = entry.ids.iter().find_map(|id| cards.get(id))?;
    let series = entry.kind == "series";
    let mut episodes: Vec<BotEpisode> = if first.kind == "episode" { entry.ids.iter().filter_map(|id| cards.get(id)).filter_map(episode_of).collect() } else { Vec::new() };
    episodes.sort_by_key(|e| (e.season, e.episode));
    let single = !series || entry.total == 1;
    Some(BotRecentItem {
        id: entry.key,
        event: if entry.reuploaded { "reuploaded" } else { "added" },
        at: entry.at,
        kind: entry.kind,
        item_id: if series { first.series_item_id.unwrap_or(first.id) } else { first.id },
        series_id: first.series_id,
        library: BotLibraryRef { id: first.library_id, name: first.library.clone() },
        title: text::clip(&text::line(&first.title), 300),
        year: first.year,
        author: short(first.author.as_deref(), 200),
        overview: short(first.overview.as_deref(), OVERVIEW),
        genres: first.genres.iter().take(10).map(|g| text::clip(&text::line(g), 60)).collect(),
        rating: first.rating,
        age_rating: entry.ids.iter().filter_map(|id| cards.get(id)).filter_map(|c| c.age_rating).max(),
        duration_seconds: single.then_some(first.duration_seconds).flatten().map(|d| d as i64),
        poster: picture_link(&first.kind, if series { first.series_item_id.unwrap_or(first.id) } else { first.id }),
        episodes_label: (!episodes.is_empty()).then(|| ranges(&episodes)),
        episodes_total: series.then_some(entry.total),
        episodes,
        reupload: (entry.reuploaded && single).then(|| reupload(first.reupload_change.as_ref())).flatten(),
        path: first.file_path.clone().filter(|_| paths && single),
    })
}

/// Recently added and re-uploaded titles, newest first. Episodes of one
/// series added on one day are one entry, unless `flat=true`.
#[utoipa::path(get, path = "/api/bot/media/recent", tag = "Bot API", params(RecentQuery),
    responses((status = 200, body = BotRecent), (status = 304), (status = 400, description = "invalid_type / invalid_library / invalid_cursor", body = crate::auth::ErrorBody),
        (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody), (status = 429, body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["media:recent"])))]
pub async fn recent(Bot(client, _): Bot<Media>, State(state): State<SharedState>, Query(q): Query<RecentQuery>) -> Result<Response, BotError> {
    let pool = pool(&state)?;
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let mut kinds = words(q.kind.as_deref(), RECENT_TYPES, "invalid_type")?;
    // A series is its episodes either way; `flat` only decides how they are listed.
    if let Some(kinds) = kinds.as_mut()
        && kinds.iter().any(|k| k == "series" || k == "episode")
    {
        kinds.retain(|k| k != "series" && k != "episode");
        kinds.extend(["series".to_owned(), "episode".to_owned()]);
    }
    let filter = db::RecentFilter {
        kinds,
        libraries: uuids(q.library.as_deref())?,
        since: q.since.unwrap_or_else(|| {
            // Whole days, so that the same question has the same answer.
            let day = Utc::now().date_naive() - TimeDelta::days(RECENT_DAYS);
            day.and_time(chrono::NaiveTime::MIN).and_utc()
        }),
        flat: q.flat,
        before: q.cursor.as_deref().map(parse_cursor).transpose()?,
        limit: limit + 1,
    };
    let mut entries = db::recent(&pool, &client.access(), &filter).await?;
    let more = entries.len() as i64 > limit;
    entries.truncate(limit as usize);
    let next_cursor = more.then(|| entries.last().map(|e| cursor(e.at, &e.key))).flatten();
    let cards = cards_of(&pool, &entries).await?;
    let items = entries.into_iter().filter_map(|e| recent_item(e, &cards, client.limits.show_paths)).collect();
    answer(&BotRecent { schema_version: SCHEMA_VERSION, items, next_cursor }, REVALIDATE)
}

async fn cards_of(pool: &lisek_db::PgPool, entries: &[db::RecentEntry]) -> Result<HashMap<Uuid, Card>, lisek_db::DbError> {
    let (shelf, video): (Vec<_>, Vec<_>) = entries.iter().partition(|e| matches!(e.kind.as_str(), "album" | "audiobook" | "ebook"));
    let ids = |list: Vec<&db::RecentEntry>| list.into_iter().flat_map(|e| e.ids.iter().copied()).collect::<Vec<_>>();
    let (shelf, video) = (ids(shelf), ids(video));
    let mut out = HashMap::new();
    if !video.is_empty() {
        out.extend(db::video_cards(pool, &video).await?.into_iter().map(|c| (c.id, c)));
    }
    if !shelf.is_empty() {
        out.extend(db::shelf_cards(pool, &shelf).await?.into_iter().map(|c| (c.id, c)));
    }
    Ok(out)
}

// --- GET /api/bot/images/{kind}/{id} -----------------------------------------------------------------

/// The picture of a title, access not checked: `item`, `album`,
/// `audiobook`, `ebook`.
pub(crate) async fn picture(state: &SharedState, pool: &lisek_db::PgPool, kind: &str, id: Uuid) -> Option<Response> {
    match kind {
        "item" => {
            let response = crate::media::serve_item_image(state, id, "poster.jpg", lisek_metadata::image_cache::poster_cache_path, "image/jpeg").await;
            response.status().is_success().then_some(response)
        }
        "album" => crate::music::picture(pool, id).await,
        "audiobook" => crate::audiobooks::picture(pool, id).await,
        "ebook" => crate::ebooks::picture(pool, id).await,
        _ => None,
    }
}

/// A poster or cover, for a key with `media:recent` or `events:read`.
#[utoipa::path(get, path = "/api/bot/images/{kind}/{id}", tag = "Bot API",
    params(("kind" = String, Path, description = "`item`, `album`, `audiobook`, `ebook`"), ("id" = Uuid, Path), ("w" = Option<u32>, Query, description = "Width: 342, 500, 780, 1280")),
    responses((status = 200, description = "JPEG or PNG"), (status = 304), (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody), (status = 404, body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["media:recent"])))]
pub async fn image(client: ApiClient, State(state): State<SharedState>, Path((kind, id)): Path<(String, Uuid)>) -> Result<Response, Response> {
    let not_found = || BotError(StatusCode::NOT_FOUND, "not_found").into_response();
    if !client.has(Media::NAME) && !client.has(Events::NAME) {
        return Err(AuthError::ApiKey(KeyRefusal::Scope).into_response());
    }
    let pool = pool(&state).map_err(IntoResponse::into_response)?;
    // A title the key does not see and one that does not exist look the same.
    if !db::picture_allowed(&pool, &client.access(), &kind, id).await.map_err(|e| BotError::from(e).into_response())? {
        return Err(not_found());
    }
    picture(&state, &pool, &kind, id).await.ok_or_else(not_found)
}

// --- GET /api/bot/warnings --------------------------------------------------------------------------

#[derive(Deserialize, utoipa::IntoParams)]
pub struct WarningsQuery {
    /// Titles listed per warning, 0–50 (default 5).
    pub examples: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(example = json!({"schema_version": 1, "warnings": [{"category": "missing_files", "level": "warning", "count": 3, "first_seen_at": "2026-12-20T07:00:00Z",
    "examples": [{"item_id": "77aa0000-0000-4000-8000-000000000002", "library_id": "a1f20000-0000-4000-8000-000000000001", "title": "Lis w mieście", "seen_at": "2026-12-20T07:00:00Z"}]}]}))]
pub struct BotWarnings {
    pub schema_version: u32,
    pub warnings: Vec<BotWarning>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotWarning {
    /// `missing_files`, `waiting_reuploads`, `library_issues`,
    /// `unrecognized`, `read_errors`, `storage_unavailable`,
    /// `update_available`.
    pub category: &'static str,
    /// Within `library_issues`: what is wrong (`missing_poster`, `duplicate` …).
    pub kind: Option<String>,
    /// `info`, `warning`, `error`.
    pub level: &'static str,
    pub count: i64,
    pub first_seen_at: Option<DateTime<Utc>>,
    pub examples: Vec<BotWarningItem>,
    /// `update_available`: the newest version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotWarningItem {
    pub item_id: Option<Uuid>,
    pub library_id: Option<Uuid>,
    /// Missing when only the file's path is known and the key may not show it.
    pub title: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub seen_at: Option<DateTime<Utc>>,
    /// Only for a key that may show paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

const CATEGORIES: &[&str] = &["missing_files", "waiting_reuploads", "library_issues", "unrecognized", "read_errors"];

fn grouped(rows: Vec<db::WarningRow>, examples: usize, paths: bool) -> Vec<BotWarning> {
    let mut out: Vec<BotWarning> = Vec::new();
    for r in rows {
        let Some(category) = CATEGORIES.iter().copied().find(|c| *c == r.category) else { continue };
        let same = out.last().is_some_and(|w| w.category == category && w.kind == r.kind);
        if !same {
            out.push(BotWarning {
                category,
                kind: r.kind.clone(),
                level: if r.info_only { "info" } else { "warning" },
                count: r.total,
                first_seen_at: r.first_seen_at,
                examples: Vec::new(),
                version: None,
            });
        }
        let Some(warning) = out.last_mut() else { continue };
        if warning.examples.len() < examples {
            // A problem without a title is named after its file.
            let from_path = text::looks_like_path(&r.title);
            warning.examples.push(BotWarningItem {
                item_id: r.item_id,
                library_id: Some(r.library_id),
                title: (!from_path || paths).then(|| text::clip(&text::line(&r.title), 300)).filter(|t| !t.is_empty()),
                season: r.season,
                episode: r.episode,
                seen_at: Some(r.seen_at),
                path: r.path.filter(|_| paths),
            });
        }
    }
    out
}

/// What needs attention: missing files, re-uploads still awaited, problems
/// with the library, unrecognised titles, unreadable files, folders that do
/// not answer, a newer server version.
#[utoipa::path(get, path = "/api/bot/warnings", tag = "Bot API", params(WarningsQuery),
    responses((status = 200, body = BotWarnings), (status = 304), (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody), (status = 429, body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["warnings:read"])))]
pub async fn warnings(Bot(client, _): Bot<Warnings>, State(state): State<SharedState>, Query(q): Query<WarningsQuery>) -> Result<Response, BotError> {
    let pool = pool(&state)?;
    let examples = q.examples.unwrap_or(5).clamp(0, 50);
    let access = client.access();
    let mut warnings = grouped(db::warnings(&pool, &access, examples).await?, examples as usize, client.limits.show_paths);
    let mut silent: Vec<(Uuid, (String, Vec<String>))> = folders_answer(&pool).await?.into_iter().filter(|(id, _)| access.allows_library(*id)).collect();
    silent.sort_by(|a, b| a.1.0.cmp(&b.1.0));
    if !silent.is_empty() {
        warnings.push(BotWarning {
            category: "storage_unavailable",
            kind: None,
            level: "error",
            count: silent.len() as i64,
            first_seen_at: None,
            examples: silent
                .into_iter()
                .take(examples as usize)
                .map(|(id, (name, folders))| BotWarningItem {
                    item_id: None,
                    library_id: Some(id),
                    title: Some(name),
                    season: None,
                    episode: None,
                    seen_at: None,
                    path: folders.into_iter().next().filter(|_| client.limits.show_paths),
                })
                .collect(),
            version: None,
        });
    }
    if let Some(version) = crate::updates::newer() {
        warnings.push(BotWarning { category: "update_available", kind: None, level: "info", count: 1, first_seen_at: None, examples: Vec::new(), version: Some(version) });
    }
    answer(&BotWarnings { schema_version: SCHEMA_VERSION, warnings }, NO_STORE)
}

// --- GET /api/bot/reports ------------------------------------------------------------------------------

#[derive(Deserialize, utoipa::IntoParams)]
pub struct ReportsQuery {
    /// `new`, `seen` or `resolved`.
    pub status: Option<String>,
    /// Sent at or after this moment (RFC 3339).
    pub since: Option<DateTime<Utc>>,
    pub cursor: Option<String>,
    /// 1–100 (default 20).
    pub limit: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(example = json!({"schema_version": 1, "reports": [{"id": "c3d40000-0000-4000-8000-000000000003", "category": "playback", "status": "new", "excerpt": "Film zatrzymuje się w dziesiątej minucie.",
    "item": {"id": "77aa0000-0000-4000-8000-000000000002", "title": "Lis w mieście", "library_id": "a1f20000-0000-4000-8000-000000000001"}, "author": null, "app": "LisekMovie Android TV", "app_version": "0.5.0", "created_at": "2026-12-24T20:15:00Z"}], "next_cursor": null}))]
pub struct BotReports {
    pub schema_version: u32,
    /// Newest first.
    pub reports: Vec<BotReport>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotReport {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub status: String,
    pub category: String,
    /// At most 280 characters, without addresses, e-mail addresses and
    /// (unless the key may show them) file paths.
    pub excerpt: String,
    pub app: Option<String>,
    pub app_version: Option<String>,
    /// `null` unless the key may show who sent a report.
    pub author: Option<String>,
    pub item: Option<BotReportItem>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotReportItem {
    pub id: Uuid,
    pub library_id: Option<Uuid>,
    pub title: String,
    pub season: Option<i32>,
    pub episode: Option<i32>,
}

/// Problem reports sent from the apps, newest first. No screenshots, logs,
/// device names or administrator's notes.
#[utoipa::path(get, path = "/api/bot/reports", tag = "Bot API", params(ReportsQuery),
    responses((status = 200, body = BotReports), (status = 304), (status = 400, description = "invalid_status / invalid_cursor", body = crate::auth::ErrorBody),
        (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody), (status = 429, body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["reports:read"])))]
pub async fn reports(Bot(client, _): Bot<Reports>, State(state): State<SharedState>, Query(q): Query<ReportsQuery>) -> Result<Response, BotError> {
    let pool = pool(&state)?;
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let status = q.status.filter(|s| !s.is_empty());
    if status.as_deref().is_some_and(|s| !["new", "seen", "resolved"].contains(&s)) {
        return Err(bad("invalid_status"));
    }
    let before = match q.cursor.as_deref().map(parse_cursor).transpose()? {
        Some((at, id)) => Some((at, Uuid::parse_str(&id).map_err(|_| bad("invalid_cursor"))?)),
        None => None,
    };
    let mut rows = db::reports(&pool, &client.access(), &db::ReportFilter { status, since: q.since, before, limit: limit + 1 }).await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next_cursor = more.then(|| rows.last().map(|r| cursor(r.created_at, &r.id.to_string()))).flatten();
    let reports = rows
        .into_iter()
        .map(|r| BotReport {
            id: r.id,
            created_at: r.created_at,
            status: r.status,
            category: r.category,
            excerpt: text::clip(&text::line(&text::scrub(&r.description, client.limits.show_paths)), 280),
            app: r.app,
            app_version: r.app_version,
            author: r.author.filter(|_| client.limits.show_report_authors),
            item: r.item_id.zip(r.item_title).map(|(id, title)| BotReportItem { id, library_id: r.library_id, title, season: r.season, episode: r.episode }),
        })
        .collect();
    answer(&BotReports { schema_version: SCHEMA_VERSION, reports, next_cursor }, NO_STORE)
}

// --- GET /api/bot/games/* ---------------------------------------------------------------------------------

/// How players are named: the administrator's "anonymise statistics" gives
/// a stable pseudonym. Who hides from the leaderboards is not in the rows.
async fn names(pool: &lisek_db::PgPool) -> bool {
    lisek_db::analytics::settings::get(pool).await.map(|s| s.anonymize).unwrap_or(true)
}

fn player(anonymize: bool, id: Uuid, username: String) -> String {
    if anonymize { crate::clients::pseudonym(Some(id)) } else { username }
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct LeaderboardQuery {
    /// `flappy-fox`, `dlugi-lis`, `lisie-oko`. Missing: every game.
    pub game: Option<String>,
    pub difficulty: Option<String>,
    pub mode: Option<String>,
    /// `today` (24 hours), `week`, `month`, `all` (default).
    pub period: Option<String>,
    /// Places per board, 1–50 (default 10).
    pub limit: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(example = json!({"schema_version": 1, "period": "week", "boards": [{"game": "flappy-fox", "difficulty": "hard", "mode": "classic", "scores": [{"rank": 1, "player": "Ada", "score": 87, "achieved_at": "2026-12-23T19:40:00Z"}]}]}))]
pub struct BotLeaderboards {
    pub schema_version: u32,
    pub period: String,
    /// One per game, level and mode with at least one score.
    pub boards: Vec<BotBoard>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotBoard {
    pub game: String,
    pub difficulty: String,
    pub mode: String,
    pub scores: Vec<BotScore>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotScore {
    pub rank: i64,
    /// A pseudonym when the administrator anonymises statistics.
    pub player: String,
    pub score: i32,
    pub achieved_at: DateTime<Utc>,
}

fn boards_of(rows: Vec<db::ScoreRow>, anonymize: bool) -> Vec<BotBoard> {
    let mut boards: Vec<BotBoard> = Vec::new();
    for r in rows {
        if boards.last().is_none_or(|b| (&b.game, &b.difficulty, &b.mode) != (&r.game, &r.difficulty, &r.mode)) {
            boards.push(BotBoard { game: r.game, difficulty: r.difficulty, mode: r.mode, scores: Vec::new() });
        }
        if let Some(board) = boards.last_mut() {
            board.scores.push(BotScore { rank: r.rank, player: player(anonymize, r.user_id, r.username), score: r.score, achieved_at: r.achieved_at });
        }
    }
    boards
}

/// The leaderboards of the games. Players who chose "hide me" are not in them.
#[utoipa::path(get, path = "/api/bot/games/leaderboard", tag = "Bot API", params(LeaderboardQuery),
    responses((status = 200, body = BotLeaderboards), (status = 304), (status = 400, description = "invalid_period", body = crate::auth::ErrorBody),
        (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody), (status = 429, body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["games:read"])))]
pub async fn leaderboard(_bot: Bot<Games>, State(state): State<SharedState>, Query(q): Query<LeaderboardQuery>) -> Result<Response, BotError> {
    let pool = pool(&state)?;
    let period = q.period.filter(|p| !p.is_empty()).unwrap_or_else(|| "all".into());
    let days = match period.as_str() {
        "today" => Some(1),
        "week" => Some(7),
        "month" => Some(30),
        "all" => None,
        _ => return Err(bad("invalid_period")),
    };
    let game = q.game.as_deref().filter(|g| !g.is_empty()).map(lisek_games::canonical);
    let since = days.map(|d| Utc::now() - TimeDelta::days(d));
    let rows = db::boards(&pool, game, q.difficulty.as_deref().filter(|v| !v.is_empty()), q.mode.as_deref().filter(|v| !v.is_empty()), since, q.limit.unwrap_or(10).clamp(1, 50)).await?;
    let anonymize = names(&pool).await;
    answer(&BotLeaderboards { schema_version: SCHEMA_VERSION, period, boards: boards_of(rows, anonymize) }, REVALIDATE)
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(example = json!({"schema_version": 1, "records": [{"game": "flappy-fox", "difficulty": "hard", "mode": "classic", "score": 87, "player": "Ada", "achieved_at": "2026-12-23T19:40:00Z"}]}))]
pub struct BotRecords {
    pub schema_version: u32,
    pub records: Vec<BotRecord>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotRecord {
    pub game: String,
    pub difficulty: String,
    pub mode: String,
    pub player: String,
    pub score: i32,
    pub achieved_at: DateTime<Utc>,
}

/// The server's record of every game, level and mode.
#[utoipa::path(get, path = "/api/bot/games/records", tag = "Bot API",
    responses((status = 200, body = BotRecords), (status = 304), (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody), (status = 429, body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["games:read"])))]
pub async fn records(_bot: Bot<Games>, State(state): State<SharedState>) -> Result<Response, BotError> {
    let pool = pool(&state)?;
    let anonymize = names(&pool).await;
    let records = db::boards(&pool, None, None, None, None, 1)
        .await?
        .into_iter()
        .map(|r| BotRecord { game: r.game, difficulty: r.difficulty, mode: r.mode, player: player(anonymize, r.user_id, r.username), score: r.score, achieved_at: r.achieved_at })
        .collect();
    answer(&BotRecords { schema_version: SCHEMA_VERSION, records }, REVALIDATE)
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(example = json!({"schema_version": 1, "players": 6, "runs": 214, "games": [{"game": "flappy-fox", "name": "Flappy Fox", "players": 5, "players_30d": 3, "runs": 180, "runs_30d": 42, "seconds": 9200}]}))]
pub struct BotGamesSummary {
    pub schema_version: u32,
    /// Accounts that played at least once.
    pub players: i64,
    pub runs: i64,
    pub games: Vec<BotGame>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotGame {
    pub game: String,
    pub name: String,
    pub players: i64,
    pub runs: i64,
    pub seconds: i64,
    pub players_30d: i64,
    pub runs_30d: i64,
}

/// How much is played. Numbers only.
#[utoipa::path(get, path = "/api/bot/games/summary", tag = "Bot API",
    responses((status = 200, body = BotGamesSummary), (status = 304), (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody), (status = 429, body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["games:read"])))]
pub async fn games_summary(_bot: Bot<Games>, State(state): State<SharedState>) -> Result<Response, BotError> {
    let pool = pool(&state)?;
    let games: Vec<BotGame> = db::game_totals(&pool)
        .await?
        .into_iter()
        .map(|g| BotGame { game: g.game, name: g.name, players: g.players, runs: g.runs, seconds: g.seconds, players_30d: g.players_30d, runs_30d: g.runs_30d })
        .collect();
    let players = db::game_players(&pool).await?;
    answer(&BotGamesSummary { schema_version: SCHEMA_VERSION, players, runs: games.iter().map(|g| g.runs).sum(), games }, REVALIDATE)
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct AchievementsQuery {
    /// 1–50 (default 20).
    pub limit: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(example = json!({"schema_version": 1, "achievements": [{"key": "eye_streak_100", "name_pl": "Sto z rzędu", "name_en": "A hundred in a row", "secret": false, "game": "lisie-oko", "tier": "legendary", "rarity": 0.5, "player": "Ada", "unlocked_at": "2026-12-23T19:40:00Z"}]}))]
pub struct BotAchievements {
    pub schema_version: u32,
    /// Newest first: platinum and legendary ones, and any other held by at
    /// most 5% of the players (on servers with at least 5 of them).
    pub achievements: Vec<BotAchievement>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BotAchievement {
    /// Stable key; missing for a secret achievement.
    pub key: Option<String>,
    /// Its name in both languages; missing for a secret one.
    pub name_pl: Option<String>,
    pub name_en: Option<String>,
    pub game: String,
    /// `bronze`, `silver`, `gold`, `platinum`, `legendary`.
    pub tier: String,
    pub secret: bool,
    /// Share of players who have it, in percent (at least 5 players).
    pub rarity: Option<f64>,
    pub player: String,
    pub unlocked_at: DateTime<Utc>,
}

const RARE_PERCENT: f64 = 5.0;

/// Rare achievements earned lately.
#[utoipa::path(get, path = "/api/bot/games/achievements", tag = "Bot API", params(AchievementsQuery),
    responses((status = 200, body = BotAchievements), (status = 304), (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody), (status = 429, body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["games:read"])))]
pub async fn achievements(_bot: Bot<Games>, State(state): State<SharedState>, Query(q): Query<AchievementsQuery>) -> Result<Response, BotError> {
    use lisek_games::achievements::{ALL, Tier, find};
    let pool = pool(&state)?;
    let (_, held) = crate::achievements::rarity(&pool).await.map_err(|_| BotError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"))?;
    let rarity = |key: &str| held.get(key).and_then(|h| h.1);
    let keys: Vec<String> = ALL
        .iter()
        .filter(|a| matches!(a.tier, Tier::Platinum | Tier::Legendary) || rarity(a.key).is_some_and(|r| r <= RARE_PERCENT))
        .map(|a| a.key.to_owned())
        .collect();
    let anonymize = names(&pool).await;
    let achievements = db::unlocks(&pool, &keys, q.limit.unwrap_or(20).clamp(1, 50))
        .await?
        .into_iter()
        .filter_map(|(key, user, username, unlocked_at)| {
            let def = find(&key)?;
            let open = !def.secret;
            Some(BotAchievement {
                name_pl: open.then(|| lisek_notifications::i18n::achievement(lisek_notifications::Lang::Pl, &key)).flatten(),
                name_en: open.then(|| lisek_notifications::i18n::achievement(lisek_notifications::Lang::En, &key)).flatten(),
                rarity: rarity(&key),
                key: open.then_some(key),
                game: def.game.to_owned(),
                tier: tier_name(def.tier).to_owned(),
                secret: def.secret,
                player: player(anonymize, user, username),
                unlocked_at,
            })
        })
        .collect();
    answer(&BotAchievements { schema_version: SCHEMA_VERSION, achievements }, REVALIDATE)
}

pub(crate) fn tier_name(tier: lisek_games::achievements::Tier) -> &'static str {
    use lisek_games::achievements::Tier;
    match tier {
        Tier::Bronze => "bronze",
        Tier::Silver => "silver",
        Tier::Gold => "gold",
        Tier::Platinum => "platinum",
        Tier::Legendary => "legendary",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_come_back_as_they_went() {
        let at = DateTime::from_timestamp_micros(1_766_600_000_123_456).unwrap();
        let text = cursor(at, "series:abc:2026-12-24:r");
        assert!(text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "safe in an address");
        assert_eq!(parse_cursor(&text).unwrap(), (at, "series:abc:2026-12-24:r".to_owned()));
        for broken in ["", "x", "!!!", &URL_SAFE_NO_PAD.encode("abc"), &URL_SAFE_NO_PAD.encode("abc|d"), &URL_SAFE_NO_PAD.encode("1|"), &"A".repeat(500)] {
            assert_eq!(parse_cursor(broken).unwrap_err().1, "invalid_cursor", "{broken}");
        }
    }

    #[test]
    fn a_reupload_is_shown_without_the_fingerprint_and_the_date() {
        let change = serde_json::json!({
            "before": {"size": 700, "modified": "2020-01-01T00:00:00Z", "fingerprint": "700:abc", "duration": 100.5, "height": 480, "video_codec": "mpeg4", "bitrate_kbps": 900},
            "after": {"size": 4000, "height": 2160, "video_codec": "hevc"},
        });
        let out = reupload(Some(&change)).unwrap();
        assert_eq!((out.before.height, out.after.height), (Some(480), Some(2160)));
        assert_eq!(out.after.bitrate_kbps, None);
        let text = serde_json::to_string(&out).unwrap();
        assert!(!text.contains("abc") && !text.contains("2020"), "{text}");
        assert_eq!(reupload(None), None);
        assert_eq!(reupload(Some(&serde_json::json!({"before": {}}))), None);
    }

    #[test]
    fn warnings_group_and_hide_paths() {
        let row = |category: &str, kind: Option<&str>, title: &str, info: bool| db::WarningRow {
            category: category.into(),
            kind: kind.map(str::to_owned),
            info_only: info,
            total: 7,
            first_seen_at: None,
            item_id: None,
            library_id: Uuid::nil(),
            title: title.into(),
            season: None,
            episode: None,
            path: Some("/mnt/a.mkv".into()),
            seen_at: Utc::now(),
        };
        let rows = || vec![row("library_issues", Some("duplicate"), "Lis", false), row("library_issues", Some("orphan"), "/mnt/x/y.nfo", true), row("library_issues", Some("orphan"), "Pies", true)];
        let out = grouped(rows(), 5, false);
        assert_eq!(out.iter().map(|w| (w.kind.as_deref(), w.level, w.count, w.examples.len())).collect::<Vec<_>>(), [(Some("duplicate"), "warning", 7, 1), (Some("orphan"), "info", 7, 2)]);
        assert_eq!(out[1].examples[0].title, None);
        assert!(!serde_json::to_string(&out).unwrap().contains("/mnt"));
        let out = grouped(rows(), 1, true);
        assert_eq!((out[1].examples.len(), out[1].examples[0].title.as_deref()), (1, Some("/mnt/x/y.nfo")));
        assert!(grouped(rows(), 0, false).iter().all(|w| w.examples.is_empty() && w.count == 7));
    }
}
