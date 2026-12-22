//! Faza 35: administrator statistics ("premium" dashboard) and the
//! recording of activity outside the video player.
//!
//! Endpoints (administrator only, checked on every one):
//! - `GET /api/admin/analytics/options` — filter choices: libraries (with
//!   type and item count), own TV channels, accounts with avatars, seen
//!   platforms / devices / browsers, the effective time zone;
//! - `GET /api/admin/analytics/{overview,content,users,devices,tv,library,server,live,alerts}`
//!   — one section each, for the filter in the query string;
//! - `GET /api/admin/analytics/users/{id}`, `GET /api/admin/analytics/item`
//!   — drill-down of an account / a title;
//! - `GET /api/admin/analytics/export?section=…&format=csv|json`;
//! - `GET|PUT /api/admin/analytics/settings`, `GET|POST /api/admin/analytics/views`,
//!   `DELETE /api/admin/analytics/views/{id}`.
//!
//! Recording: `POST /api/activity/heartbeat` (the music player), the
//! audiobook and e-book progress saves (`book_progress`), the TV viewer
//! registry (`tv_opened`, `tv_closed`, `run_tv`).
//!
//! Background (`run`): the aggregates every minute, one server sample a
//! minute, the retention once a day. Answers are cached for 30 s per
//! query and aggregate generation, so a new refresh invalidates them.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::json::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use lisek_db::analytics::collect::{self, ActivityKind, Beat, ClientInfo};
use lisek_db::analytics::content::{self, Category, Order};
use lisek_db::analytics::{self as an, Filter, Granularity, devices, library, overview, people, rollup, settings, tv};
use lisek_telemetry::client::{DeviceType, Platform};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::auth::{AdminUser, AuthUser};
use crate::playback::{PlaybackError, pool};
use crate::state::SharedState;

const MAX_RANGE_DAYS: i64 = 1100;
const MAX_LIST: usize = 100;

fn bad(code: &'static str) -> PlaybackError {
    PlaybackError(StatusCode::BAD_REQUEST, code)
}

fn client_of(auth: &AuthUser, headers: &HeaderMap) -> ClientInfo {
    auth.client_info(headers)
}

// --- Recording ------------------------------------------------------------------

/// A TV / IPTV channel was opened (the viewer registry's session).
#[allow(clippy::too_many_arguments)]
pub async fn tv_opened(pool: &lisek_db::PgPool, session_id: Uuid, auth: &AuthUser, iptv: bool, channel_id: Uuid, library_id: Option<Uuid>, name: &str, headers: &HeaderMap) {
    if let Err(error) = collect::tv_open(pool, session_id, auth.user.id, iptv, channel_id, library_id, name, &client_of(auth, headers)).await {
        tracing::debug!(%error, "recording a TV viewer failed");
    }
}

pub async fn tv_closed(state: &SharedState, session_id: Uuid) {
    if let Some(pool) = state.pool() {
        let _ = collect::tv_close(&pool, session_id).await;
    }
}

/// An audiobook or e-book progress save (position in seconds, or the
/// read fraction of an e-book).
pub async fn book_progress(pool: &lisek_db::PgPool, auth: &AuthUser, kind: ActivityKind, book_id: Uuid, position: f64, finished: bool, headers: &HeaderMap) {
    let Ok(Some((library_id, group, title))) = collect::subject_info(pool, kind, book_id).await else { return };
    let duration = match kind {
        ActivityKind::Ebook => 1.0,
        _ => settings::audiobook_duration(pool, book_id).await.unwrap_or(0.0),
    };
    let beat = Beat {
        user_id: auth.user.id,
        kind,
        library_id: Some(library_id),
        subject_id: book_id,
        group_id: group,
        title,
        position,
        duration,
        playing: true,
        finished,
        ended: false,
        client: client_of(auth, headers),
    };
    if let Err(error) = collect::beat(pool, &beat).await {
        tracing::debug!(%error, "recording book activity failed");
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct HeartbeatRequest {
    /// `music` (other kinds are recorded by the server itself).
    pub kind: String,
    /// The track.
    pub subject_id: Uuid,
    pub position_seconds: f64,
    pub duration_seconds: Option<f64>,
    /// Playing now (false: paused).
    pub playing: bool,
    /// The player let go of it (next track, closed).
    #[serde(default)]
    pub ended: bool,
}

/// The audio player reports what it plays (every ~30 s, on pause, at the end).
#[utoipa::path(post, path = "/api/activity/heartbeat", tag = "media", request_body = HeartbeatRequest, responses((status = 204), (status = 400), (status = 401), (status = 404)), security(("lisek_auth" = [])))]
pub async fn heartbeat(auth: AuthUser, State(state): State<SharedState>, headers: HeaderMap, Json(body): Json<HeartbeatRequest>) -> Result<StatusCode, PlaybackError> {
    if body.kind != "music" {
        return Err(bad("invalid_kind"));
    }
    if !body.position_seconds.is_finite() || body.position_seconds < 0.0 || body.duration_seconds.is_some_and(|d| !d.is_finite() || d < 0.0) {
        return Err(bad("invalid_position"));
    }
    let pool = pool(&state).await?;
    let (library_id, album, title) = collect::subject_info(&pool, ActivityKind::Music, body.subject_id)
        .await?
        .ok_or(PlaybackError(StatusCode::NOT_FOUND, "not_found"))?;
    if !auth.access.allows_library(library_id) {
        return Err(PlaybackError(StatusCode::NOT_FOUND, "not_found"));
    }
    let duration = match body.duration_seconds {
        Some(d) if d > 0.0 => d,
        _ => settings::track_duration(&pool, body.subject_id).await.unwrap_or(0.0),
    };
    let beat = Beat {
        user_id: auth.user.id,
        kind: ActivityKind::Music,
        library_id: Some(library_id),
        subject_id: body.subject_id,
        group_id: album,
        title,
        position: body.position_seconds.min(1e7),
        duration,
        playing: body.playing,
        finished: false,
        ended: body.ended,
        client: client_of(&auth, &headers),
    };
    collect::beat(&pool, &beat).await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- Background -------------------------------------------------------------------

/// The statistics' time zone: the setting, else the server's `TZ`, else
/// Europe/Warsaw.
pub async fn timezone(pool: &lisek_db::PgPool) -> String {
    if let Ok(s) = settings::get(pool).await
        && let Some(tz) = s.timezone.filter(|t| !t.is_empty())
    {
        return tz;
    }
    if let Ok(tz) = std::env::var("TZ")
        && settings::valid_timezone(pool, &tz).await
    {
        return tz;
    }
    "Europe/Warsaw".into()
}

/// Aggregates every minute, a server sample every minute, the retention daily.
pub async fn run(state: SharedState) {
    let mut sampler = Sampler::default();
    let mut last_prune: Option<Instant> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let Some(pool) = state.pool() else { continue };
        let tz = timezone(&pool).await;
        match rollup::refresh(&pool, &tz).await {
            Ok(r) if r.hours > 0 => tracing::debug!(hours = r.hours, days = r.days, "statistics aggregates refreshed"),
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "refreshing the statistics aggregates failed"),
        }
        // Faza 49: libraries that changed outside a scan (removed files, an
        // update from an older version) are counted here, not while somebody waits.
        if let Err(error) = library::formats(&pool, &[]).await {
            tracing::debug!(%error, "counting library formats failed");
        }
        if let Some(sample) = sampler.sample() {
            let _ = settings::add_sample(&pool, &sample).await;
        }
        if last_prune.is_none_or(|t| t.elapsed() > Duration::from_secs(24 * 3600)) {
            last_prune = Some(Instant::now());
            let days = settings::get(&pool).await.ok().and_then(|s| s.retention_days);
            match rollup::prune(&pool, days).await {
                Ok(p) if p.sessions > 0 => tracing::info!(sessions = p.sessions, "old statistics sessions removed (aggregates kept)"),
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "statistics retention failed"),
            }
        }
    }
}

/// Every 15 s: TV viewers who fetched their stream in the last 30 s.
pub async fn run_tv(state: SharedState) {
    let mut last = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_secs(15)).await;
        let elapsed = last.elapsed().as_secs_f64();
        last = Instant::now();
        let Some(pool) = state.pool() else { continue };
        let watching = state.tv.watching(Duration::from_secs(30));
        if let Err(error) = collect::tv_tick(&pool, &watching, elapsed).await {
            tracing::debug!(%error, "recording TV viewers failed");
        }
    }
}

/// CPU, memory, disk, FFmpeg processes and network, from `/proc` (Linux;
/// elsewhere the fields stay empty).
#[derive(Default)]
struct Sampler {
    cpu: Option<(u64, u64)>,
    net: Option<(Instant, u64, u64)>,
}

impl Sampler {
    fn sample(&mut self) -> Option<settings::Sample> {
        let mut s = settings::Sample { at: Utc::now(), ..Default::default() };
        let mut any = false;
        if let Ok(stat) = std::fs::read_to_string("/proc/stat")
            && let Some(line) = stat.lines().next()
        {
            let values: Vec<u64> = line.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
            if values.len() >= 4 {
                let idle = values[3] + values.get(4).copied().unwrap_or(0);
                let total: u64 = values.iter().sum();
                if let Some((prev_idle, prev_total)) = self.cpu
                    && total > prev_total
                {
                    let busy = 1.0 - (idle.saturating_sub(prev_idle)) as f64 / (total - prev_total) as f64;
                    s.cpu_percent = Some((busy * 100.0).clamp(0.0, 100.0) as f32);
                }
                self.cpu = Some((idle, total));
                any = true;
            }
        }
        if let Ok(mem) = std::fs::read_to_string("/proc/meminfo") {
            let field = |name: &str| {
                mem.lines().find(|l| l.starts_with(name)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<i64>().ok()).map(|kb| kb * 1024)
            };
            if let (Some(total), Some(available)) = (field("MemTotal:"), field("MemAvailable:")) {
                s.mem_total_bytes = Some(total);
                s.mem_used_bytes = Some(total - available);
                any = true;
            }
        }
        if let Some((total, free)) = disk_space(&crate::state::config_dir()) {
            s.disk_total_bytes = Some(total);
            s.disk_used_bytes = Some(total - free);
            any = true;
        }
        if let Ok(dir) = std::fs::read_dir("/proc") {
            let count = dir
                .filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit()))
                .filter(|e| std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim() == "ffmpeg"))
                .count();
            s.ffmpeg_processes = i32::try_from(count).ok();
            any = true;
        }
        if let Ok(net) = std::fs::read_to_string("/proc/net/dev") {
            let (mut rx, mut tx) = (0u64, 0u64);
            for line in net.lines().skip(2) {
                let Some((name, rest)) = line.split_once(':') else { continue };
                if name.trim() == "lo" {
                    continue;
                }
                let v: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if v.len() >= 9 {
                    rx += v[0];
                    tx += v[8];
                }
            }
            let now = Instant::now();
            if let Some((at, prev_rx, prev_tx)) = self.net {
                let secs = now.duration_since(at).as_secs_f64().max(1.0);
                s.rx_bytes_per_second = Some(rx.saturating_sub(prev_rx) as f64 / secs);
                s.tx_bytes_per_second = Some(tx.saturating_sub(prev_tx) as f64 / secs);
            }
            self.net = Some((now, rx, tx));
            any = true;
        }
        any.then_some(s)
    }
}

#[cfg(unix)]
fn disk_space(path: &std::path::Path) -> Option<(i64, i64)> {
    // `df` is everywhere on Linux and needs no unsafe code here.
    let out = std::process::Command::new("df").arg("-Pk").arg(path).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().nth(1)?;
    let v: Vec<i64> = line.split_whitespace().skip(1).take(3).filter_map(|x| x.parse().ok()).collect();
    (v.len() == 3).then(|| (v[0] * 1024, v[2] * 1024))
}

#[cfg(not(unix))]
fn disk_space(_path: &std::path::Path) -> Option<(i64, i64)> {
    None
}

// --- Filters ------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
pub struct AnalyticsQuery {
    /// `today`, `7d`, `30d` (default), `90d`, `365d`; ignored with `from`/`to`.
    pub range: Option<String>,
    /// First day (local, inclusive), `YYYY-MM-DD`.
    pub from: Option<NaiveDate>,
    /// Last day (local, inclusive).
    pub to: Option<NaiveDate>,
    /// Account ids, comma-separated.
    pub users: Option<String>,
    /// Library ids and `tv` (own channels), comma-separated.
    pub sources: Option<String>,
    /// movie, episode, concert, music, audiobook, ebook, tv, iptv.
    pub kinds: Option<String>,
    pub platforms: Option<String>,
    pub devices: Option<String>,
    pub browsers: Option<String>,
    /// direct_play, remux, transcode.
    pub methods: Option<String>,
    /// Faza 37: web, android, androidtv, desktop, ios, api, unknown.
    pub apps: Option<String>,
    /// hour, day, week, month (default: from the range).
    pub granularity: Option<String>,
    /// Rows per ranking, 1–100 (default 10).
    pub limit: Option<i64>,
}

fn list(value: &Option<String>) -> Vec<&str> {
    value.as_deref().map(|v| v.split(',').map(str::trim).filter(|s| !s.is_empty()).collect()).unwrap_or_default()
}

/// A filter and the one it is compared with.
pub struct Parsed {
    pub filter: Filter,
    pub previous: Filter,
    pub granularity: Granularity,
    pub limit: i64,
}

pub async fn parse(pool: &lisek_db::PgPool, q: &AnalyticsQuery) -> Result<Parsed, PlaybackError> {
    let tz = timezone(pool).await;
    let local_midnight = |day: NaiveDate| {
        let tz = tz.clone();
        async move { settings::local_midnight(pool, day, &tz).await.map_err(|_| bad("invalid_range")) }
    };
    let today: NaiveDate = settings::today(pool, &tz).await.map_err(|_| bad("invalid_range"))?;
    let now = Utc::now();
    let (from, to, shift) = match (q.from, q.to) {
        (Some(from), Some(to)) => {
            if to < from {
                return Err(bad("invalid_range"));
            }
            let start = local_midnight(from).await?;
            let end = local_midnight(to + TimeDelta::days(1)).await?;
            (start, end, None)
        }
        (None, None) => {
            let days = match q.range.as_deref().unwrap_or("30d") {
                "today" => 1,
                "7d" => 7,
                "30d" => 30,
                "90d" => 90,
                "365d" => 365,
                _ => return Err(bad("invalid_range")),
            };
            let start = local_midnight(today - TimeDelta::days(days - 1)).await?;
            (start, now, Some(TimeDelta::days(days)))
        }
        _ => return Err(bad("invalid_range")),
    };
    if from >= to || to - from > TimeDelta::days(MAX_RANGE_DAYS) {
        return Err(bad("invalid_range"));
    }
    let mut f = Filter::range(from, to, &tz);
    for id in list(&q.users) {
        f.users.push(Uuid::parse_str(id).map_err(|_| bad("invalid_user"))?);
    }
    for source in list(&q.sources) {
        if source == "tv" {
            f.own_tv = true;
        } else {
            f.libraries.push(Uuid::parse_str(source).map_err(|_| bad("invalid_source"))?);
        }
    }
    for kind in list(&q.kinds) {
        if !an::KINDS.contains(&kind) {
            return Err(bad("invalid_kind"));
        }
        f.kinds.push(kind.to_owned());
    }
    for p in list(&q.platforms) {
        f.platforms.push(Platform::parse(p).ok_or(bad("invalid_platform"))?.as_str().to_owned());
    }
    for d in list(&q.devices) {
        f.device_types.push(DeviceType::parse(d).ok_or(bad("invalid_device_type"))?.as_str().to_owned());
    }
    for b in list(&q.browsers) {
        if b.len() > 24 || !b.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            return Err(bad("invalid_browser"));
        }
        f.browsers.push(b.to_owned());
    }
    for m in list(&q.methods) {
        if !matches!(m, "direct_play" | "remux" | "transcode") {
            return Err(bad("invalid_method"));
        }
        f.methods.push(m.to_owned());
    }
    for a in list(&q.apps) {
        f.apps.push(lisek_telemetry::identity::App::parse(a).ok_or(bad("invalid_app"))?.as_str().to_owned());
    }
    if [f.users.len(), f.libraries.len(), f.kinds.len(), f.platforms.len(), f.device_types.len(), f.browsers.len(), f.methods.len(), f.apps.len()].iter().any(|n| *n > MAX_LIST) {
        return Err(bad("too_many_values"));
    }
    let granularity = match q.granularity.as_deref().filter(|g| !g.is_empty()) {
        Some(g) => Granularity::parse(g).ok_or(bad("invalid_granularity"))?,
        None => Granularity::auto(f.from, f.to),
    };
    // Hours over years would be tens of thousands of points.
    let granularity = if granularity == Granularity::Hour && f.to - f.from > TimeDelta::days(14) { Granularity::Day } else { granularity };
    let previous = match shift {
        Some(days) => Filter { from: f.from - days, to: f.to - days, ..f.clone() },
        None => f.previous(),
    };
    Ok(Parsed { filter: f, previous, granularity, limit: q.limit.unwrap_or(10).clamp(1, 100) })
}

// --- Cache and anonymising ------------------------------------------------------------

struct Cached {
    at: Instant,
    generation: i64,
    value: Value,
}

static CACHE: LazyLock<Mutex<HashMap<String, Cached>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
const CACHE_TTL: Duration = Duration::from_secs(30);

fn cache_get(key: &str, generation: i64) -> Option<Value> {
    let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.get(key).filter(|c| c.generation == generation && c.at.elapsed() < CACHE_TTL).map(|c| c.value.clone())
}

fn cache_put(key: String, generation: i64, value: &Value) {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache.len() > 500 {
        cache.retain(|_, c| c.at.elapsed() < CACHE_TTL);
    }
    cache.insert(key, Cached { at: Instant::now(), generation, value: value.clone() });
}

/// A stable pseudonym for an account (`#3F2A`), for screenshots.
pub fn pseudonym(id: Uuid) -> String {
    let bytes = id.as_bytes();
    format!("#{:02X}{:02X}", bytes[0] ^ bytes[7] ^ bytes[13], bytes[3] ^ bytes[9] ^ bytes[15])
}

/// Replaces names and avatars of every object that names an account.
pub fn anonymize(value: &mut Value) {
    match value {
        Value::Object(map) => {
            let id = map.get("user_id").or_else(|| map.get("id").filter(|_| map.contains_key("username"))).and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok());
            if let Some(id) = id
                && map.contains_key("username")
            {
                map.insert("username".into(), Value::String(pseudonym(id)));
                map.insert("anonymized".into(), Value::Bool(true));
                if map.contains_key("avatar_version") {
                    map.insert("avatar_version".into(), Value::Null);
                }
            }
            for v in map.values_mut() {
                anonymize(v);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(anonymize),
        _ => {}
    }
}

/// Faza 37: device names (and addresses) out of anonymised statistics.
pub fn hide_device_names(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if map.contains_key("device_name") {
                map.insert("device_name".into(), Value::Null);
            }
            if map.contains_key("device_id") && map.contains_key("name") {
                map.insert("name".into(), Value::Null);
            }
            if map.contains_key("ip") {
                map.insert("ip".into(), Value::Null);
            }
            map.values_mut().for_each(hide_device_names);
        }
        Value::Array(items) => items.iter_mut().for_each(hide_device_names),
        _ => {}
    }
}

/// Runs `build` unless the answer for this query and aggregate generation
/// is cached; anonymises it when the setting says so.
pub async fn cached<F, Fut>(pool: &lisek_db::PgPool, key: String, build: F) -> Result<Json<Value>, PlaybackError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Value, PlaybackError>>,
{
    let generation = rollup::generation(pool).await.unwrap_or(0);
    let anonymize_on = settings::get(pool).await.map(|s| s.anonymize).unwrap_or(false);
    let hide_devices = anonymize_on && lisek_db::devices::client_settings(pool).await.map(|s| s.stats_hide_devices).unwrap_or(false);
    let key = format!("{key}|{anonymize_on}|{hide_devices}");
    if let Some(value) = cache_get(&key, generation) {
        return Ok(Json(value));
    }
    let mut value = build().await?;
    if anonymize_on {
        anonymize(&mut value);
    }
    if hide_devices {
        hide_device_names(&mut value);
    }
    cache_put(key, generation, &value);
    Ok(Json(value))
}

pub fn to_value<T: Serialize>(value: &T) -> Result<Value, PlaybackError> {
    serde_json::to_value(value).map_err(|_| PlaybackError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"))
}

fn key_of(section: &str, q: &AnalyticsQuery) -> String {
    format!("{section}|{q:?}")
}

// --- Sections ---------------------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct Range {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub previous_from: DateTime<Utc>,
    pub previous_to: DateTime<Utc>,
    pub timezone: String,
    pub granularity: Granularity,
    /// Every bucket start (local time) for charts over time.
    pub buckets: Vec<chrono::NaiveDateTime>,
}

async fn range_of(pool: &lisek_db::PgPool, p: &Parsed) -> Result<Range, PlaybackError> {
    let buckets = overview::buckets(pool, &p.filter, p.granularity).await?;
    Ok(Range {
        from: p.filter.from,
        to: p.filter.to,
        previous_from: p.previous.from,
        previous_to: p.previous.to,
        timezone: p.filter.timezone.clone(),
        granularity: p.granularity,
        buckets,
    })
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct OverviewResponse {
    pub range: Range,
    pub kpis: overview::Kpis,
    pub previous: overview::Kpis,
    /// Per local day (sparklines), this and the previous period.
    pub days: Vec<overview::DayValue>,
    pub previous_days: Vec<overview::DayValue>,
    /// Per bucket and family (video, music, audiobook, ebook, tv).
    pub series: Vec<overview::Point>,
    pub active: overview::ActiveUsers,
    pub heatmap: Vec<overview::HeatCell>,
    pub kinds: Vec<an::Breakdown>,
    /// Sessions going on right now (no filter).
    pub online: i64,
}

#[utoipa::path(get, path = "/api/admin/analytics/overview", params(AnalyticsQuery), responses((status = 200, body = OverviewResponse), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn overview_section(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    cached(&pool, key_of("overview", &q), || async {
        let f = &p.filter;
        let (kpis, previous, days, previous_days, series, active, heatmap, kinds, live) = tokio::try_join!(
            overview::kpis(&pool, f),
            overview::kpis(&pool, &p.previous),
            overview::by_day(&pool, f),
            overview::by_day(&pool, &p.previous),
            overview::series(&pool, f, p.granularity),
            overview::active_users(&pool, f),
            overview::heatmap(&pool, f),
            devices::breakdown(&pool, f, "kind"),
            overview::live(&pool),
        )?;
        to_value(&OverviewResponse { range: range_of(&pool, &p).await?, kpis, previous, days, previous_days, series, active, heatmap, kinds, online: live.len() as i64 })
    })
    .await
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct RankingGroup {
    pub category: Category,
    pub rows: Vec<content::Ranked>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ContentResponse {
    pub range: Range,
    pub top: Vec<RankingGroup>,
    pub abandoned: Vec<content::Ranked>,
    pub longest: Vec<content::Ranked>,
    pub completion: Vec<content::Completion>,
    pub genres: Vec<content::Share>,
    pub years: Vec<content::Share>,
    pub unwatched: content::UnwatchedSummary,
    pub games: Vec<content::GameRounds>,
}

#[utoipa::path(get, path = "/api/admin/analytics/content", params(AnalyticsQuery), responses((status = 200, body = ContentResponse), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn content_section(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    cached(&pool, key_of("content", &q), || async {
        let f = &p.filter;
        let mut top = Vec::new();
        for category in Category::ALL {
            let rows = content::ranking(&pool, f, category, Order::Seconds, p.limit).await?;
            if !rows.is_empty() {
                top.push(RankingGroup { category, rows });
            }
        }
        let mut abandoned = Vec::new();
        let mut longest = Vec::new();
        for category in [Category::Movies, Category::Series, Category::Concerts, Category::Albums, Category::Audiobooks, Category::Ebooks] {
            abandoned.extend(content::ranking(&pool, f, category, Order::Abandoned, p.limit).await?);
            longest.extend(content::ranking(&pool, f, category, Order::AverageSeconds, p.limit).await?);
        }
        abandoned.sort_by(|a, b| {
            let share = |r: &content::Ranked| r.abandoned as f64 / r.sessions.max(1) as f64;
            share(b).total_cmp(&share(a)).then(b.abandoned.cmp(&a.abandoned))
        });
        abandoned.truncate(p.limit as usize);
        longest.sort_by(|a, b| (b.seconds / b.sessions.max(1) as f64).total_cmp(&(a.seconds / a.sessions.max(1) as f64)));
        longest.truncate(p.limit as usize);
        let (completion, genres, years, unwatched, games) = tokio::try_join!(
            content::completion(&pool, f),
            content::genres(&pool, f, 20),
            content::years(&pool, f),
            content::unwatched(&pool, &f.libraries, 20),
            content::games(&pool, f),
        )?;
        to_value(&ContentResponse { range: range_of(&pool, &p).await?, top, abandoned, longest, completion, genres, years, unwatched, games })
    })
    .await
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ItemQuery {
    /// movies, series, episodes, concerts, tracks, albums, artists, audiobooks, ebooks, channels.
    pub category: String,
    pub id: Uuid,
}

#[utoipa::path(get, path = "/api/admin/analytics/item", params(AnalyticsQuery, ItemQuery), responses((status = 200, body = content::ItemDetail), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn item(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>, Query(i): Query<ItemQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    let category = Category::parse(&i.category).ok_or(bad("invalid_category"))?;
    cached(&pool, format!("{}|{}|{}", key_of("item", &q), i.category, i.id), || async {
        to_value(&content::item(&pool, &p.filter, category, i.id).await?)
    })
    .await
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct UsersResponse {
    pub range: Range,
    pub users: Vec<people::UserActivity>,
    pub previous: Vec<people::UserActivity>,
}

#[utoipa::path(get, path = "/api/admin/analytics/users", params(AnalyticsQuery), responses((status = 200, body = UsersResponse), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn users_section(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    cached(&pool, key_of("users", &q), || async {
        let limit = p.limit.max(50);
        let (users, previous) = tokio::try_join!(people::ranking(&pool, &p.filter, limit), people::ranking(&pool, &p.previous, limit))?;
        to_value(&UsersResponse { range: range_of(&pool, &p).await?, users, previous })
    })
    .await
}

#[utoipa::path(get, path = "/api/admin/analytics/users/{user_id}", params(("user_id" = Uuid, Path), AnalyticsQuery), responses((status = 200, body = people::UserDetail), (status = 400), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn user_detail(_admin: AdminUser, State(state): State<SharedState>, Path(user_id): Path<Uuid>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    cached(&pool, format!("{}|{user_id}", key_of("user", &q)), || async {
        let detail = people::detail(&pool, &p.filter, user_id).await?.ok_or(PlaybackError(StatusCode::NOT_FOUND, "user_not_found"))?;
        // Faza 37: apps and devices, and the latest sign-ins.
        let used = an::apps::user_devices(&pool, &p.filter, user_id).await?;
        let logins = lisek_db::devices::list_logins(&pool, &lisek_db::devices::LoginFilter { users: vec![user_id], ..Default::default() }, 20, None).await?;
        let mut value = to_value(&detail)?;
        if let Value::Object(map) = &mut value {
            map.insert("app_devices".into(), to_value(&used)?);
            map.insert("logins".into(), to_value(&logins)?);
        }
        Ok(value)
    })
    .await
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DevicesResponse {
    pub range: Range,
    pub platforms: Vec<an::Breakdown>,
    pub device_types: Vec<an::Breakdown>,
    pub browsers: Vec<an::Breakdown>,
    pub methods: Vec<an::Breakdown>,
    pub clients: Vec<an::Breakdown>,
    pub reasons: Vec<an::Breakdown>,
    pub resolutions: Vec<an::Breakdown>,
    pub video_codecs: Vec<an::Breakdown>,
    pub audio_codecs: Vec<an::Breakdown>,
    pub quality: devices::VideoQuality,
    /// Video sessions per play method over time.
    pub methods_over_time: Vec<overview::Point>,
}

#[utoipa::path(get, path = "/api/admin/analytics/devices", params(AnalyticsQuery), responses((status = 200, body = DevicesResponse), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn devices_section(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    cached(&pool, key_of("devices", &q), || async {
        let f = &p.filter;
        let (platforms, device_types, browsers, methods, clients, reasons, resolutions, video_codecs, audio_codecs, quality, methods_over_time) = tokio::try_join!(
            devices::breakdown(&pool, f, "platform"),
            devices::breakdown(&pool, f, "device_type"),
            devices::breakdown(&pool, f, "browser"),
            devices::breakdown(&pool, f, "play_method"),
            devices::video_breakdown(&pool, f, "client"),
            devices::video_breakdown(&pool, f, "reason"),
            devices::video_breakdown(&pool, f, "resolution"),
            devices::video_breakdown(&pool, f, "video_codec"),
            devices::video_breakdown(&pool, f, "audio_codec"),
            devices::quality(&pool, f),
            devices::methods_over_time(&pool, f, p.granularity),
        )?;
        to_value(&DevicesResponse { range: range_of(&pool, &p).await?, platforms, device_types, browsers, methods, clients, reasons, resolutions, video_codecs, audio_codecs, quality, methods_over_time })
    })
    .await
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct AppsResponse {
    pub range: Range,
    /// Time, sessions and people per application.
    pub apps: Vec<an::Breakdown>,
    pub previous: Vec<an::Breakdown>,
    /// Activity per application over time.
    pub series: Vec<overview::Point>,
    /// Versions in use (devices seen in the range), with the verdict of
    /// the administrator's policy (`ok`, `update_recommended`, `update_required`).
    pub versions: Vec<VersionRow>,
    /// Versions over time (adoption of new releases).
    pub adoption: Vec<an::apps::AdoptionPoint>,
    pub architectures: Vec<an::Breakdown>,
    pub systems: Vec<an::Breakdown>,
    /// Direct play vs remux vs transcoding per application.
    pub methods: Vec<an::apps::AppMethod>,
    pub reasons: Vec<an::apps::AppReason>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct VersionRow {
    #[serde(flatten)]
    pub row: an::apps::AppVersion,
    pub status: &'static str,
}

/// Faza 37: applications and devices.
#[utoipa::path(get, path = "/api/admin/analytics/apps", params(AnalyticsQuery), responses((status = 200, body = AppsResponse), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn apps_section(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    cached(&pool, key_of("apps", &q), || async {
        let f = &p.filter;
        let (apps, previous, series, versions, adoption, architectures, systems, methods, reasons) = tokio::try_join!(
            an::apps::by_app(&pool, f),
            an::apps::by_app(&pool, &p.previous),
            an::apps::over_time(&pool, f, p.granularity),
            an::apps::versions(&pool, f),
            an::apps::adoption(&pool, f, p.granularity),
            an::apps::device_breakdown(&pool, f, "arch"),
            an::apps::device_breakdown(&pool, f, "os"),
            an::apps::methods_by_app(&pool, f),
            an::apps::reasons_by_app(&pool, f),
        )?;
        let policy = lisek_db::devices::client_settings(&pool).await?;
        let versions = versions
            .into_iter()
            .map(|row| {
                let id = lisek_telemetry::identity::Identity {
                    app: lisek_telemetry::identity::App::parse(&row.app).unwrap_or(lisek_telemetry::identity::App::Unknown),
                    version: Some(row.version.clone()).filter(|v| !v.is_empty()),
                    ..lisek_telemetry::identity::Identity::unknown()
                };
                VersionRow { status: crate::clients::verdict(&policy, &id).status, row }
            })
            .collect();
        to_value(&AppsResponse { range: range_of(&pool, &p).await?, apps, previous, series, versions, adoption, architectures, systems, methods, reasons })
    })
    .await
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct TvResponse {
    pub range: Range,
    pub summary: tv::TvSummary,
    /// Busiest channels over time (`sessions`: most viewers at once).
    pub series: Vec<overview::Point>,
}

#[utoipa::path(get, path = "/api/admin/analytics/tv", params(AnalyticsQuery), responses((status = 200, body = TvResponse), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn tv_section(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    cached(&pool, key_of("tv", &q), || async {
        let (summary, series) = tokio::try_join!(tv::summary(&pool, &p.filter, p.limit), tv::viewers_over_time(&pool, &p.filter, p.granularity, 5))?;
        to_value(&TvResponse { range: range_of(&pool, &p).await?, summary, series })
    })
    .await
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct LibraryStatsResponse {
    pub libraries: Vec<library::LibraryRow>,
    pub formats: Vec<an::Breakdown>,
    pub scans: Vec<library::ScanRow>,
    pub attention: Vec<library::Attention>,
}

#[utoipa::path(get, path = "/api/admin/analytics/library", params(AnalyticsQuery), responses((status = 200, body = LibraryStatsResponse), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn library_section(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    cached(&pool, key_of("library", &q), || async {
        let libs = &p.filter.libraries;
        let (libraries, formats, scans, attention) = tokio::try_join!(library::libraries(&pool), library::formats(&pool, libs), library::scans(&pool, 15), library::attention(&pool, libs))?;
        to_value(&LibraryStatsResponse { libraries, formats, scans, attention })
    })
    .await
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ServerResponse {
    pub range: Range,
    pub samples: Vec<settings::Sample>,
    pub latest: Option<settings::Sample>,
    /// Transcoding sessions running now.
    pub transcodes: i64,
}

#[utoipa::path(get, path = "/api/admin/analytics/server", params(AnalyticsQuery), responses((status = 200, body = ServerResponse), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn server_section(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    let samples = settings::samples(&pool, p.filter.from, p.filter.to, 400).await?;
    let latest = settings::samples(&pool, Utc::now() - TimeDelta::minutes(3), Utc::now() + TimeDelta::minutes(1), 1).await?.pop();
    let transcodes = settings::running_transcodes(&pool).await?;
    Ok(Json(to_value(&ServerResponse { range: range_of(&pool, &p).await?, samples, latest, transcodes })?))
}

/// The newest sessions of the filter (where each one stopped).
#[utoipa::path(get, path = "/api/admin/analytics/sessions", params(AnalyticsQuery), responses((status = 200, body = Vec<content::ItemSession>), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn sessions(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let p = parse(&pool, &q).await?;
    cached(&pool, key_of("sessions", &q), || async { to_value(&content::session_rows(&pool, &p.filter, "true", None, p.limit).await?) }).await
}

#[utoipa::path(get, path = "/api/admin/analytics/live", responses((status = 200, body = Vec<overview::LiveRow>), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn live(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let mut value = to_value(&overview::live(&pool).await?)?;
    if settings::get(&pool).await.map(|s| s.anonymize).unwrap_or(false) {
        anonymize(&mut value);
        if lisek_db::devices::client_settings(&pool).await.map(|s| s.stats_hide_devices).unwrap_or(false) {
            hide_device_names(&mut value);
        }
    }
    Ok(Json(value))
}

#[utoipa::path(get, path = "/api/admin/analytics/alerts", responses((status = 200, body = Vec<settings::Alert>), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn alerts(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let tz = timezone(&pool).await;
    cached(&pool, "alerts".into(), || async { to_value(&settings::alerts(&pool, &tz).await?) }).await
}

// --- Options and settings ---------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct OptionsResponse {
    pub libraries: Vec<library::LibraryRow>,
    /// Own TV channels (the `tv` source).
    pub tv_channels: i64,
    pub users: Vec<settings::OptionUser>,
    pub platforms: Vec<String>,
    pub device_types: Vec<String>,
    pub browsers: Vec<String>,
    pub timezone: String,
    pub settings: settings::StatsSettings,
}

#[utoipa::path(get, path = "/api/admin/analytics/options", responses((status = 200, body = OptionsResponse), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn options(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Value>, PlaybackError> {
    let pool = pool(&state).await?;
    let tz = timezone(&pool).await;
    let year = Filter::range(Utc::now() - TimeDelta::days(365), Utc::now() + TimeDelta::minutes(1), &tz);
    let (libraries, platforms, device_types, browsers, s) = tokio::try_join!(
        library::libraries(&pool),
        settings::seen_values(&pool, &year, "platform"),
        settings::seen_values(&pool, &year, "device_type"),
        settings::seen_values(&pool, &year, "browser"),
        settings::get(&pool),
    )?;
    let tv_channels = settings::tv_channel_count(&pool).await?;
    let users = settings::option_users(&pool).await?;
    let anonymize_on = s.anonymize;
    let mut value = to_value(&OptionsResponse {
        libraries,
        tv_channels,
        users,
        platforms,
        device_types,
        browsers,
        timezone: tz,
        settings: s,
    })?;
    if anonymize_on {
        anonymize(&mut value);
    }
    Ok(Json(value))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SettingsRequest {
    /// IANA zone, or empty / null for the server's.
    pub timezone: Option<String>,
    pub anonymize: bool,
    /// 30–3650, or null to keep every session.
    pub retention_days: Option<i32>,
}

#[utoipa::path(get, path = "/api/admin/analytics/settings", responses((status = 200, body = settings::StatsSettings), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn get_settings(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<settings::StatsSettings>, PlaybackError> {
    Ok(Json(settings::get(&pool(&state).await?).await?))
}

#[utoipa::path(put, path = "/api/admin/analytics/settings", request_body = SettingsRequest, responses((status = 200, body = settings::StatsSettings), (status = 400, description = "invalid_timezone / invalid_retention"), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn put_settings(_admin: AdminUser, State(state): State<SharedState>, Json(body): Json<SettingsRequest>) -> Result<Json<settings::StatsSettings>, PlaybackError> {
    let pool = pool(&state).await?;
    let timezone = body.timezone.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    if let Some(tz) = &timezone
        && !settings::valid_timezone(&pool, tz).await
    {
        return Err(bad("invalid_timezone"));
    }
    if body.retention_days.is_some_and(|d| !(30..=3650).contains(&d)) {
        return Err(bad("invalid_retention"));
    }
    let s = settings::StatsSettings { timezone, anonymize: body.anonymize, retention_days: body.retention_days };
    settings::set(&pool, &s).await?;
    // A changed zone: the days are rebuilt now, not in a minute.
    let tz = self::timezone(&pool).await;
    rollup::refresh(&pool, &tz).await?;
    Ok(Json(s))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ViewRequest {
    pub name: String,
    /// The page's filter query string.
    pub query: String,
}

#[utoipa::path(get, path = "/api/admin/analytics/views", responses((status = 200, body = Vec<settings::SavedView>), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn views(admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<settings::SavedView>>, PlaybackError> {
    Ok(Json(settings::views(&pool(&state).await?, admin.0.user.id).await?))
}

/// Saved views hold only filter parameters (no section, no other keys).
pub fn clean_view_query(query: &str) -> Option<String> {
    const KEYS: [&str; 13] = ["range", "from", "to", "users", "sources", "kinds", "platforms", "devices", "browsers", "methods", "apps", "granularity", "compare"];
    let query = query.trim_start_matches('?');
    if query.len() > 2000 {
        return None;
    }
    let mut out = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if !KEYS.contains(&key) || !value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ',' | '_' | '%')) {
            return None;
        }
        out.push(format!("{key}={value}"));
    }
    Some(out.join("&"))
}

#[utoipa::path(post, path = "/api/admin/analytics/views", request_body = ViewRequest, responses((status = 201, body = settings::SavedView), (status = 400, description = "invalid_name / invalid_query / too_many_views"), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn add_view(admin: AdminUser, State(state): State<SharedState>, Json(body): Json<ViewRequest>) -> Result<(StatusCode, Json<settings::SavedView>), PlaybackError> {
    let pool = pool(&state).await?;
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(bad("invalid_name"));
    }
    let query = clean_view_query(&body.query).ok_or(bad("invalid_query"))?;
    if settings::count_views(&pool, admin.0.user.id).await? >= 50 {
        return Err(bad("too_many_views"));
    }
    Ok((StatusCode::CREATED, Json(settings::add_view(&pool, admin.0.user.id, name, &query).await?)))
}

#[utoipa::path(delete, path = "/api/admin/analytics/views/{view_id}", params(("view_id" = Uuid, Path)), responses((status = 204), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn delete_view(admin: AdminUser, State(state): State<SharedState>, Path(view_id): Path<Uuid>) -> Result<StatusCode, PlaybackError> {
    if settings::delete_view(&pool(&state).await?, admin.0.user.id, view_id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(PlaybackError(StatusCode::NOT_FOUND, "not_found"))
    }
}

// --- Export ---------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ExportQuery {
    /// overview, content, users, devices, tv, library, sessions.
    pub section: String,
    /// `csv` (default) or `json`.
    pub format: Option<String>,
}

/// One CSV field (RFC 4180; leading `=+-@` neutralised against formula injection).
pub fn csv_field(value: &str) -> String {
    let value = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) && value.parse::<f64>().is_err() { format!("'{value}") } else { value.to_owned() };
    if value.contains([',', '"', '\n', '\r', ';']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

fn cell(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(cell).collect::<Vec<_>>().join(" | "),
        other => other.to_string(),
    }
}

/// Rows (objects) to CSV: columns are the keys of the first row, plus
/// `group` when the rows came from several tables.
pub fn to_csv(rows: &[(String, Value)]) -> String {
    let mut columns: Vec<String> = Vec::new();
    for (_, row) in rows {
        if let Value::Object(map) = row {
            for key in map.keys() {
                if !columns.contains(key) {
                    columns.push(key.clone());
                }
            }
        }
    }
    let mut out = String::from("\u{feff}group");
    for c in &columns {
        out.push(',');
        out.push_str(&csv_field(c));
    }
    out.push_str("\r\n");
    for (group, row) in rows {
        out.push_str(&csv_field(group));
        for c in &columns {
            out.push(',');
            out.push_str(&csv_field(&cell(row.get(c).unwrap_or(&Value::Null))));
        }
        out.push_str("\r\n");
    }
    out
}

fn rows_of(group: &str, value: &Value) -> Vec<(String, Value)> {
    value.as_array().map(|a| a.iter().map(|r| (group.to_owned(), r.clone())).collect()).unwrap_or_default()
}

#[utoipa::path(get, path = "/api/admin/analytics/export", params(AnalyticsQuery, ExportQuery), responses((status = 200, description = "CSV or JSON file"), (status = 400, description = "invalid_section / invalid_format"), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn export(admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AnalyticsQuery>, Query(e): Query<ExportQuery>) -> Result<Response, PlaybackError> {
    let csv = match e.format.as_deref() {
        None | Some("csv") => true,
        Some("json") => false,
        Some(_) => return Err(bad("invalid_format")),
    };
    let section = e.section.as_str();
    let s = state.clone();
    let value = match section {
        "overview" => overview_section(AdminUser(admin.0), State(s), Query(q.clone())).await?.0,
        "content" => content_section(AdminUser(admin.0), State(s), Query(q.clone())).await?.0,
        "users" => users_section(AdminUser(admin.0), State(s), Query(q.clone())).await?.0,
        "devices" => devices_section(AdminUser(admin.0), State(s), Query(q.clone())).await?.0,
        "apps" => apps_section(AdminUser(admin.0), State(s), Query(q.clone())).await?.0,
        "tv" => tv_section(AdminUser(admin.0), State(s), Query(q.clone())).await?.0,
        "library" => library_section(AdminUser(admin.0), State(s), Query(q.clone())).await?.0,
        "games" => to_value(&crate::games::stats(AdminUser(admin.0), State(s), Query(q.clone())).await.map_err(|_| bad("invalid_range"))?.0)?,
        "sessions" => {
            let pool = pool(&state).await?;
            let p = parse(&pool, &q).await?;
            let mut v = to_value(&content::session_rows(&pool, &p.filter, "true", None, 10_000).await?)?;
            if settings::get(&pool).await.map(|s| s.anonymize).unwrap_or(false) {
                anonymize(&mut v);
            }
            v
        }
        _ => return Err(bad("invalid_section")),
    };
    let day = Utc::now().format("%Y-%m-%d");
    if !csv {
        let body = serde_json::to_vec_pretty(&value).unwrap_or_default();
        return Ok((
            [(header::CONTENT_TYPE, "application/json".to_owned()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"lisek-stats-{section}-{day}.json\""))],
            body,
        )
            .into_response());
    }
    let rows: Vec<(String, Value)> = match section {
        "overview" => [rows_of("series", &value["series"]), rows_of("days", &value["days"]), rows_of("heatmap", &value["heatmap"])].concat(),
        "content" => {
            let mut rows = Vec::new();
            for group in value["top"].as_array().into_iter().flatten() {
                rows.extend(rows_of(group["category"].as_str().unwrap_or(""), &group["rows"]));
            }
            rows.extend(rows_of("abandoned", &value["abandoned"]));
            rows.extend(rows_of("genres", &value["genres"]));
            rows
        }
        "users" => rows_of("users", &value["users"]),
        "devices" => ["platforms", "device_types", "browsers", "methods", "clients", "reasons", "resolutions", "video_codecs", "audio_codecs"]
            .iter()
            .flat_map(|g| rows_of(g, &value[*g]))
            .collect(),
        "apps" => ["apps", "versions", "architectures", "systems", "methods", "reasons", "adoption"].iter().flat_map(|g| rows_of(g, &value[*g])).collect(),
        "tv" => [rows_of("channels", &value["summary"]["channels"]), rows_of("programmes", &value["summary"]["programmes"])].concat(),
        "library" => [rows_of("libraries", &value["libraries"]), rows_of("formats", &value["formats"])].concat(),
        "games" => ["days", "games", "players", "eye_accuracy", "hardest", "mistakes", "achievement_rarity", "recent_achievements", "badge_ranking"].iter().flat_map(|g| rows_of(g, &value[*g])).collect(),
        _ => rows_of("sessions", &value),
    };
    Ok((
        [(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"lisek-stats-{section}-{day}.csv\""))],
        to_csv(&rows),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pseudonyms_are_stable_and_short() {
        let id = Uuid::parse_str("0f3c2a10-1111-4222-8333-944455556666").unwrap();
        assert_eq!(pseudonym(id), pseudonym(id));
        assert_eq!(pseudonym(id).len(), 5);
        assert!(pseudonym(id).starts_with('#'));
    }

    #[test]
    fn anonymizing_replaces_names_and_avatars() {
        let id = Uuid::new_v4();
        let mut v = json!({ "users": [{ "user_id": id, "username": "Alicja", "avatar_version": 5, "seconds": 3 }], "live": [{ "id": id, "username": "Alicja" }] });
        anonymize(&mut v);
        assert_eq!(v["users"][0]["username"], pseudonym(id));
        assert_eq!(v["users"][0]["avatar_version"], Value::Null);
        assert_eq!(v["users"][0]["seconds"], 3);
        assert_eq!(v["live"][0]["username"], pseudonym(id));
        assert!(!v.to_string().contains("Alicja"));
    }

    #[test]
    fn csv_is_escaped() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("=cmd()"), "'=cmd()");
        assert_eq!(csv_field("-12.5"), "-12.5");
        let rows = vec![("users".to_owned(), json!({ "username": "Ola, K.", "seconds": 12.5 })), ("users".to_owned(), json!({ "username": "Jan", "seconds": 1 }))];
        let csv = to_csv(&rows);
        // columns: `group`, then the keys in the order JSON objects keep them (alphabetical)
        assert!(csv.starts_with("\u{feff}group,seconds,username\r\n"), "{csv}");
        assert!(csv.contains("users,12.5,\"Ola, K.\"\r\n"));
        assert!(csv.contains("users,1,Jan\r\n"));
    }

    #[test]
    fn saved_views_keep_only_filters() {
        assert_eq!(clean_view_query("?range=30d&users=a,b&kinds=music").as_deref(), Some("range=30d&users=a,b&kinds=music"));
        assert!(clean_view_query("range=30d&section=x").is_none());
        assert!(clean_view_query("range=<script>").is_none());
        assert!(clean_view_query(&"a".repeat(3000)).is_none());
    }
}
