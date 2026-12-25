//! Faza 25: named API keys for scripts and automations — Discord and
//! Telegram bots, Home Assistant, own dashboards.
//!
//! - `GET/POST /api/admin/api-keys`, `PUT/DELETE /api/admin/api-keys/{id}`:
//!   the administrator lists, creates (the key is shown once, only its hash
//!   is stored), changes and revokes keys.
//! - [`ApiClient`]: a request carrying a key in `X-Lisek-Api-Key` (or the
//!   older `X-Lisek-Stats-Key`). A valid key marks the key as used
//!   (`last_used_at`, at most once a minute), so the panel shows which keys
//!   are still in use.
//!
//! Faza 52: a key only ever reads. Its limits (end date, addresses, requests
//! a minute) are checked in one place, [`ApiClient::admit`], for every
//! endpoint a key opens; the libraries and the age limit travel with the
//! client ([`ApiClient::access`]) into the queries. Requests are counted per
//! key ([`usage`]).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::json::Json;
use axum::extract::{ConnectInfo, FromRequestParts, Path, Query, Request, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;
use chrono::Utc;
use lisek_db::access::Restrictions;
use lisek_db::api_keys::KeyLimits;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::auth::{AdminUser, AuthError};
use crate::playback::PlaybackError;
use crate::state::SharedState;

/// The header a script sends its key in.
pub const API_KEY_HEADER: &str = "x-lisek-api-key";
/// The stats key's header before Faza 25; still accepted.
pub const LEGACY_STATS_KEY_HEADER: &str = "x-lisek-stats-key";
/// What every key starts with, so it is recognizable in a config file.
const KEY_PREFIX: &str = "lsk_";

/// Why a known key was refused (Faza 52).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRefusal {
    Expired,
    /// The request came from an address the key does not work from.
    Address,
    RateLimited(Duration),
    /// The key does not have the scope of this endpoint.
    Scope,
    /// The scope cannot honour the key's libraries or age limit.
    Limited,
}

/// A request authorized by an API key.
#[derive(Clone)]
pub struct ApiClient {
    pub key_id: Uuid,
    pub name: String,
    pub scopes: Vec<String>,
    pub limits: Arc<KeyLimits>,
}

impl ApiClient {
    pub fn has(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == scope)
    }

    /// What of the catalogue the key sees.
    pub fn access(&self) -> Restrictions {
        self.limits.restrictions()
    }

    /// Checks `key` for one request: known, not expired, from an allowed
    /// address, within its requests a minute. `counted: false` (segments and
    /// pictures of an IPTV player) skips the counting, never the rest.
    pub async fn admit(state: &SharedState, key: &str, parts: &Parts, counted: bool) -> Result<ApiClient, AuthError> {
        let pool = state.pool().ok_or(AuthError::ServerNotReady)?;
        let failed = |err: lisek_db::DbError| {
            tracing::error!(%err, "API key lookup failed");
            AuthError::Internal
        };
        let found = lisek_db::api_keys::find(&pool, &lisek_auth::hash_session_token(key)).await.map_err(failed)?;
        let Some(row) = found else {
            return Err(AuthError::InvalidToken);
        };
        let slot = parts.extensions.get::<KeySlot>().filter(|_| counted);
        let restricted = row.limits.allowed_ips.as_ref().is_some_and(|list| !list.is_empty());
        let mut address = None;
        if (slot.is_some() || restricted)
            && let Some(ConnectInfo(peer)) = parts.extensions.get::<ConnectInfo<SocketAddr>>()
        {
            address = Some(crate::clients::client_ip(&pool, peer.ip(), &parts.headers).await);
        }
        if let Some(slot) = slot {
            let _ = slot.0.set((row.id, address.map(|a| crate::dashboard::short_ip(&a.to_string()))));
        }
        if row.limits.expires_at.is_some_and(|at| at <= Utc::now()) {
            return Err(AuthError::ApiKey(KeyRefusal::Expired));
        }
        if restricted && !address.is_some_and(|a| allowed_from(row.limits.allowed_ips.as_deref().unwrap_or(&[]), a)) {
            return Err(AuthError::ApiKey(KeyRefusal::Address));
        }
        if counted && let Some(limit) = row.limits.rate_limit {
            take_token(row.id, limit, Instant::now()).map_err(|wait| AuthError::ApiKey(KeyRefusal::RateLimited(wait)))?;
        }
        lisek_db::api_keys::touch(&pool, row.id, row.last_used_at).await.map_err(failed)?;
        Ok(ApiClient { key_id: row.id, name: row.name, scopes: row.scopes, limits: Arc::new(row.limits) })
    }
}

/// `list` holds addresses and networks; an entry that no longer parses
/// allows nothing.
pub fn allowed_from(list: &[String], address: IpAddr) -> bool {
    let address = address.to_canonical();
    list.iter().filter_map(|entry| network(entry)).any(|net| net.contains(&address))
}

/// "192.168.1.10", "10.0.0.0/8", "fd00::/8".
fn network(entry: &str) -> Option<ipnet::IpNet> {
    let entry = entry.trim();
    match entry.parse::<ipnet::IpNet>() {
        Ok(net) => Some(net.trunc()),
        Err(_) => entry.parse::<IpAddr>().ok().map(|ip| ipnet::IpNet::from(ip.to_canonical())),
    }
}

// --- Requests a minute ----------------------------------------------------------------------

struct Bucket {
    limit: f64,
    tokens: f64,
    at: Instant,
}

static BUCKETS: LazyLock<Mutex<HashMap<Uuid, Bucket>>> = LazyLock::new(Default::default);

/// A token bucket per key: `limit` requests at once, refilled evenly over a
/// minute. `Err`: how long until the next request passes.
fn take_token(key: Uuid, limit: i32, now: Instant) -> Result<(), Duration> {
    let limit = f64::from(limit.max(1));
    let Ok(mut buckets) = BUCKETS.lock() else { return Ok(()) };
    let bucket = buckets.entry(key).or_insert(Bucket { limit, tokens: limit, at: now });
    // The administrator changed the limit: start over with the new one.
    if bucket.limit != limit {
        *bucket = Bucket { limit, tokens: limit, at: now };
    }
    let passed = now.saturating_duration_since(bucket.at).as_secs_f64();
    bucket.tokens = (bucket.tokens + passed * limit / 60.0).min(limit);
    bucket.at = now;
    if bucket.tokens >= 1.0 {
        bucket.tokens -= 1.0;
        Ok(())
    } else {
        Err(Duration::from_secs_f64(((1.0 - bucket.tokens) * 60.0 / limit).max(1.0).ceil()))
    }
}

// --- Counting --------------------------------------------------------------------------------

/// Filled by [`ApiClient::admit`] with the key of the request and the
/// shortened address, read by [`meter`] after the answer.
#[derive(Clone, Default)]
pub struct KeySlot(Arc<OnceLock<(Uuid, Option<String>)>>);

/// Middleware: counts the requests of API keys (and which of them failed).
pub async fn meter(mut request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if !(path.starts_with("/api/bot/") || path.starts_with("/iptv/") || path.starts_with("/api/stats/")) {
        return next.run(request).await;
    }
    let slot = KeySlot::default();
    request.extensions_mut().insert(slot.clone());
    let response = next.run(request).await;
    if let Some((key, ip)) = slot.0.get() {
        let status = response.status();
        usage::record(*key, status.is_client_error() || status.is_server_error(), ip.clone());
    }
    response
}

/// Requests per key and hour: counted in memory, written every half a minute.
pub mod usage {
    use super::*;
    use chrono::{DateTime, DurationRound, TimeDelta};

    /// `(requests, errors, shortened address)`.
    type Counts = HashMap<(Uuid, DateTime<Utc>), (i64, i64, Option<String>)>;
    static COUNTS: LazyLock<Mutex<Counts>> = LazyLock::new(Default::default);
    const KEEP_DAYS: i32 = 90;

    pub fn record(key: Uuid, failed: bool, ip: Option<String>) {
        let now = Utc::now();
        let hour = now.duration_trunc(TimeDelta::hours(1)).unwrap_or(now);
        if let Ok(mut counts) = COUNTS.lock() {
            let row = counts.entry((key, hour)).or_default();
            row.0 += 1;
            row.1 += i64::from(failed);
            row.2 = ip.or(row.2.take());
        }
    }

    /// Writes what was counted since the last call. What could not be
    /// written is counted again next time.
    pub async fn flush(pool: &lisek_db::PgPool) {
        let taken: Counts = COUNTS.lock().map(|mut c| std::mem::take(&mut *c)).unwrap_or_default();
        if taken.is_empty() {
            return;
        }
        let rows: Vec<lisek_db::api_keys::Usage> = taken
            .iter()
            .map(|((key_id, hour), (requests, errors, last_ip))| lisek_db::api_keys::Usage {
                key_id: *key_id,
                hour: *hour,
                requests: *requests,
                errors: *errors,
                last_ip: last_ip.clone(),
            })
            .collect();
        if let Err(err) = lisek_db::api_keys::add_usage(pool, &rows).await {
            tracing::warn!(%err, "API key usage was not saved, trying again later");
            if let Ok(mut counts) = COUNTS.lock() {
                for (k, (requests, errors, ip)) in taken {
                    let row = counts.entry(k).or_default();
                    row.0 += requests;
                    row.1 += errors;
                    row.2 = row.2.take().or(ip);
                }
            }
        }
    }

    /// The background worker.
    pub async fn run(state: SharedState) {
        let mut round = 0u64;
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let Some(pool) = state.pool() else { continue };
            flush(&pool).await;
            if round.is_multiple_of(120)
                && let Err(err) = lisek_db::api_keys::prune_usage(&pool, KEEP_DAYS).await
            {
                tracing::warn!(%err, "old API key usage was not removed");
            }
            round += 1;
        }
    }
}

/// The key a request carries, if any.
pub fn presented_key(parts: &Parts) -> Option<String> {
    [API_KEY_HEADER, LEGACY_STATS_KEY_HEADER].iter().find_map(|header| {
        parts
            .headers
            .get(*header)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    })
}

impl FromRequestParts<SharedState> for ApiClient {
    type Rejection = AuthError;

    /// Admitted once per request: the guard of a route group and the handler
    /// share one admission.
    async fn from_request_parts(parts: &mut Parts, state: &SharedState) -> Result<Self, Self::Rejection> {
        if let Some(client) = parts.extensions.get::<ApiClient>() {
            return Ok(client.clone());
        }
        let key = presented_key(parts).ok_or(AuthError::MissingToken)?;
        let client = ApiClient::admit(state, &key, parts, true).await?;
        parts.extensions.insert(client.clone());
        Ok(client)
    }
}

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, PlaybackError> {
    state
        .pool()
        .ok_or(PlaybackError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

/// A key name: trimmed, 1–100 characters.
fn clean_name(name: &str) -> Result<String, PlaybackError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(PlaybackError(StatusCode::BAD_REQUEST, "invalid_key_name"));
    }
    Ok(name.to_owned())
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ApiKeyRequest {
    /// "Statystyki Discord", "Home Assistant" …
    pub name: String,
    /// Missing: `stats` for a new key (as before scopes), unchanged for an
    /// existing one.
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    /// Faza 52. Missing: the defaults for a new key, unchanged for an
    /// existing one.
    #[serde(default)]
    pub limits: Option<KeyLimits>,
}

fn bad(code: &'static str) -> PlaybackError {
    PlaybackError(StatusCode::BAD_REQUEST, code)
}

/// Scopes checked: known, deduplicated, at least one.
fn clean_scopes(scopes: Option<Vec<String>>) -> Result<Vec<String>, PlaybackError> {
    let mut scopes = scopes.unwrap_or_else(|| vec!["stats".to_string()]);
    scopes.sort();
    scopes.dedup();
    if scopes.is_empty() || scopes.iter().any(|s| !lisek_db::api_keys::SCOPES.contains(&s.as_str())) {
        return Err(bad("invalid_key_scopes"));
    }
    Ok(scopes)
}

/// Limits checked and in their stored form.
fn clean_limits(mut limits: KeyLimits) -> Result<KeyLimits, PlaybackError> {
    if let Some(libraries) = limits.libraries.as_mut() {
        libraries.sort();
        libraries.dedup();
        if libraries.len() > 200 {
            return Err(bad("invalid_key_libraries"));
        }
    }
    if limits.max_age_rating.is_some_and(|age| !(0..=lisek_db::access::MAX_AGE_RATING).contains(&age)) {
        return Err(bad("invalid_key_age"));
    }
    if limits.rate_limit.is_some_and(|rate| !(1..=6000).contains(&rate)) {
        return Err(bad("invalid_key_rate"));
    }
    if limits.allowed_ips.as_ref().is_some_and(|list| list.len() > 50) {
        return Err(bad("invalid_key_addresses"));
    }
    limits.allowed_ips = match limits.allowed_ips.take() {
        Some(list) => {
            let mut out: Vec<String> = Vec::new();
            for entry in list.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
                let net = network(entry).ok_or(bad("invalid_key_addresses"))?;
                let text = if net.prefix_len() == net.max_prefix_len() { net.addr().to_string() } else { net.to_string() };
                if !out.contains(&text) {
                    out.push(text);
                }
            }
            (!out.is_empty()).then_some(out)
        }
        None => None,
    };
    Ok(limits)
}

/// Scopes that cannot honour a limit are refused with it, instead of
/// quietly showing more than the administrator allowed: the IPTV channels
/// are built from every library, and the statistics carry no age rating.
fn check_together(scopes: &[String], limits: &KeyLimits) -> Result<(), PlaybackError> {
    let has = |scope: &str| scopes.iter().any(|s| s == scope);
    if has("iptv") && limits.narrows_catalogue() {
        return Err(bad("iptv_key_cannot_be_limited"));
    }
    if has("stats") && limits.max_age_rating.is_some() {
        return Err(bad("stats_key_cannot_have_age_limit"));
    }
    Ok(())
}

/// What the audit log says about a key: never the key itself.
fn audit_detail(scopes: &[String], limits: &KeyLimits) -> serde_json::Value {
    json!({
        "scopes": scopes,
        "libraries": limits.libraries.as_ref().map(Vec::len),
        "max_age_rating": limits.max_age_rating,
        "allowed_ips": limits.allowed_ips.as_ref().map(Vec::len),
        "expires_at": limits.expires_at,
        "rate_limit": limits.rate_limit,
        "show_paths": limits.show_paths,
        "show_report_authors": limits.show_report_authors,
    })
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct NewApiKey {
    /// Shown once; only its hash is stored. Send it as `X-Lisek-Api-Key`.
    pub key: String,
    #[serde(flatten)]
    pub item: lisek_db::api_keys::ApiKey,
}

#[utoipa::path(get, path = "/api/admin/api-keys", tag = "admin", responses((status = 200, body = Vec<lisek_db::api_keys::ApiKey>), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn list(
    _admin: AdminUser,
    State(state): State<SharedState>,
) -> Result<Json<Vec<lisek_db::api_keys::ApiKey>>, PlaybackError> {
    let pool = pool(&state)?;
    usage::flush(&pool).await;
    Ok(Json(lisek_db::api_keys::list(&pool).await?))
}

#[utoipa::path(post, path = "/api/admin/api-keys", tag = "admin", request_body = ApiKeyRequest, responses((status = 200, body = NewApiKey), (status = 400, description = "invalid_key_name / invalid_key_scopes / invalid_key_age / invalid_key_rate / invalid_key_addresses / invalid_key_libraries / iptv_key_cannot_be_limited / stats_key_cannot_have_age_limit"), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn create(
    admin: AdminUser,
    State(state): State<SharedState>,
    Json(req): Json<ApiKeyRequest>,
) -> Result<Json<NewApiKey>, PlaybackError> {
    let name = clean_name(&req.name)?;
    let scopes = clean_scopes(req.scopes)?;
    let limits = clean_limits(req.limits.unwrap_or_default())?;
    check_together(&scopes, &limits)?;
    let key = format!("{KEY_PREFIX}{}", lisek_auth::generate_session_token());
    let prefix: String = key.chars().take(KEY_PREFIX.len() + 4).collect();
    let item = lisek_db::api_keys::create(
        &pool(&state)?,
        &name,
        &lisek_auth::hash_session_token(&key),
        &prefix,
        Some(admin.0.user.id),
        &scopes,
        &limits,
    )
    .await?;
    tracing::info!(key_id = %item.id, name, admin = %admin.0.user.username, "API key created");
    crate::dashboard::audit(&state, &admin, "api_key_created", Some(name), audit_detail(&scopes, &limits), None);
    Ok(Json(NewApiKey { key, item }))
}

/// Changes a key's name, scopes and limits. The key itself stays the same
/// and is not shown again.
#[utoipa::path(put, path = "/api/admin/api-keys/{key_id}", tag = "admin", params(("key_id" = Uuid, Path)), request_body = ApiKeyRequest, responses((status = 204), (status = 400), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn rename(
    admin: AdminUser,
    State(state): State<SharedState>,
    Path(key_id): Path<Uuid>,
    Json(req): Json<ApiKeyRequest>,
) -> Result<StatusCode, PlaybackError> {
    let not_found = PlaybackError(StatusCode::NOT_FOUND, "api_key_not_found");
    let name = clean_name(&req.name)?;
    let pool = pool(&state)?;
    let Some(before) = lisek_db::api_keys::get(&pool, key_id).await? else {
        return Err(not_found);
    };
    let scopes = match req.scopes {
        Some(scopes) => clean_scopes(Some(scopes))?,
        None => before.scopes.clone(),
    };
    let limits = match req.limits {
        Some(limits) => clean_limits(limits)?,
        None => before.limits.clone(),
    };
    check_together(&scopes, &limits)?;
    if !lisek_db::api_keys::update(&pool, key_id, &name, &scopes, &limits).await? {
        return Err(not_found);
    }
    let detail = json!({
        "before": audit_detail(&before.scopes, &before.limits),
        "after": audit_detail(&scopes, &limits),
        "previous_name": (before.name != name).then_some(&before.name),
    });
    crate::dashboard::audit(&state, &admin, "api_key_changed", Some(name), detail, None);
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/api/admin/api-keys/{key_id}", tag = "admin", params(("key_id" = Uuid, Path)), responses((status = 204), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn delete(
    admin: AdminUser,
    State(state): State<SharedState>,
    Path(key_id): Path<Uuid>,
) -> Result<StatusCode, PlaybackError> {
    let pool = pool(&state)?;
    let before = lisek_db::api_keys::get(&pool, key_id).await?;
    if lisek_db::api_keys::delete(&pool, key_id).await? {
        tracing::info!(%key_id, admin = %admin.0.user.username, "API key revoked");
        crate::dashboard::audit(&state, &admin, "api_key_revoked", before.map(|k| k.name), json!({}), None);
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(PlaybackError(StatusCode::NOT_FOUND, "api_key_not_found"))
    }
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct UsageQuery {
    /// Days back, 1–90 (default 14).
    pub days: Option<i32>,
}

/// Requests of one key per day.
#[utoipa::path(get, path = "/api/admin/api-keys/{key_id}/usage", tag = "admin", params(("key_id" = Uuid, Path), UsageQuery), responses((status = 200, body = Vec<lisek_db::api_keys::UsageDay>), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn usage_days(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(key_id): Path<Uuid>,
    Query(q): Query<UsageQuery>,
) -> Result<Json<Vec<lisek_db::api_keys::UsageDay>>, PlaybackError> {
    let pool = pool(&state)?;
    if lisek_db::api_keys::get(&pool, key_id).await?.is_none() {
        return Err(PlaybackError(StatusCode::NOT_FOUND, "api_key_not_found"));
    }
    usage::flush(&pool).await;
    let tz = crate::analytics::timezone(&pool).await;
    Ok(Json(lisek_db::api_keys::usage_days(&pool, key_id, q.days.unwrap_or(14), &tz).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_networks() {
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let home = list(&["192.168.1.10", "10.0.0.0/8", "fd00::/8"]);
        for yes in ["192.168.1.10", "10.200.3.4", "fd00::7", "::ffff:192.168.1.10"] {
            assert!(allowed_from(&home, ip(yes)), "{yes}");
        }
        for no in ["192.168.1.11", "11.0.0.1", "fe80::1", "8.8.8.8"] {
            assert!(!allowed_from(&home, ip(no)), "{no}");
        }
        assert!(!allowed_from(&list(&["nonsense"]), ip("10.0.0.1")), "a broken entry opens nothing");
    }

    #[test]
    fn limits_are_checked_and_kept_in_one_form() {
        let l = clean_limits(KeyLimits { allowed_ips: Some(vec![" 10.1.2.3/8 ".into(), "10.0.0.0/8".into(), "".into(), "192.168.0.5/32".into()]), ..Default::default() }).ok().unwrap();
        assert_eq!(l.allowed_ips.unwrap(), ["10.0.0.0/8", "192.168.0.5"]);
        assert!(clean_limits(KeyLimits { allowed_ips: Some(vec!["10.0.0.0/64".into()]), ..Default::default() }).is_err());
        assert_eq!(clean_limits(KeyLimits { allowed_ips: Some(vec![" ".into()]), ..Default::default() }).ok().unwrap().allowed_ips, None);
        assert!(clean_limits(KeyLimits { max_age_rating: Some(22), ..Default::default() }).is_err());
        assert!(clean_limits(KeyLimits { rate_limit: Some(0), ..Default::default() }).is_err());
        assert!(clean_limits(KeyLimits { rate_limit: None, ..Default::default() }).is_ok());
    }

    #[test]
    fn scopes_that_cannot_honour_a_limit_are_refused_with_it() {
        let scopes = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let library = KeyLimits { libraries: Some(vec![Uuid::nil()]), ..Default::default() };
        let age = KeyLimits { max_age_rating: Some(12), ..Default::default() };
        assert!(check_together(&scopes(&["iptv"]), &KeyLimits::default()).is_ok());
        assert_eq!(check_together(&scopes(&["iptv", "media:recent"]), &library).unwrap_err().1, "iptv_key_cannot_be_limited");
        assert_eq!(check_together(&scopes(&["iptv"]), &age).unwrap_err().1, "iptv_key_cannot_be_limited");
        assert!(check_together(&scopes(&["stats"]), &library).is_ok(), "statistics filter by library");
        assert_eq!(check_together(&scopes(&["stats"]), &age).unwrap_err().1, "stats_key_cannot_have_age_limit");
        assert!(check_together(&scopes(&["media:recent", "events:read"]), &age).is_ok());
    }

    #[test]
    fn the_defaults_of_a_missing_field_are_the_safe_ones() {
        let l: KeyLimits = serde_json::from_str("{}").unwrap();
        assert_eq!(l, KeyLimits::default());
        assert_eq!(l.rate_limit, Some(60));
        assert!(l.block_unrated && !l.show_paths && !l.show_report_authors);
        let l: KeyLimits = serde_json::from_str(r#"{"rate_limit": null, "block_unrated": false}"#).unwrap();
        assert_eq!((l.rate_limit, l.block_unrated), (None, false));
    }

    #[test]
    fn a_minute_has_its_requests() {
        let key = Uuid::new_v4();
        let start = Instant::now();
        for _ in 0..60 {
            assert!(take_token(key, 60, start).is_ok());
        }
        assert_eq!(take_token(key, 60, start), Err(Duration::from_secs(1)));
        assert!(take_token(key, 60, start + Duration::from_secs(1)).is_ok(), "one a second comes back");
        assert!(take_token(key, 60, start + Duration::from_secs(1)).is_err());
        let slow = Uuid::new_v4();
        assert!(take_token(slow, 1, start).is_ok());
        assert_eq!(take_token(slow, 1, start), Err(Duration::from_secs(60)));
        assert!(take_token(slow, 5, start).is_ok(), "a changed limit counts at once");
    }
}
