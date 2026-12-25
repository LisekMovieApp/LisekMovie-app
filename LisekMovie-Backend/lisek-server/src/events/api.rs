//! `GET /api/bot/events` and its open stream, for bots with `events:read`.
//!
//! The cursor is the id of the last event looked at. Ids are given out by
//! one writer, so they become visible in order: a bot that keeps the last
//! `next_cursor` gets every event at least once, in the same order, for as
//! long as events are kept.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{self, Sse};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use lisek_db::PgPool;
use lisek_db::events as db;
use lisek_notifications::kinds;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::view::{Eyes, Names, payload};
use crate::api_keys::ApiClient;
use crate::bot::{Bot, BotError, Events, NO_STORE, SCHEMA_VERSION, answer, bad, pool};
use crate::state::SharedState;

/// Open streams of one key.
const STREAMS: usize = 3;
/// A stream says something at least this often, and checks its key.
const HEARTBEAT: Duration = Duration::from_secs(25);
/// Events looked at for one answer, seen or not.
const LOOKED_AT: i64 = 1000;

#[derive(Deserialize, utoipa::IntoParams)]
pub struct EventsQuery {
    /// `next_cursor` of the previous answer. Missing: no events, only the
    /// current cursor to start from.
    pub since: Option<String>,
    /// Instead of `since`: everything from this moment on (RFC 3339), as far
    /// back as events are kept.
    pub since_time: Option<DateTime<Utc>>,
    /// Comma-separated types. Missing: every type the key may read.
    #[param(example = "media.added,game.record_broken")]
    pub types: Option<String>,
    /// 1–200 (default 50).
    pub limit: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(example = json!({"schema_version": 1, "types": ["media.added", "media.reuploaded"], "events": [{"id": "1841", "type": "media.added", "schema_version": 1, "at": "2026-12-24T18:03:40Z",
    "library_id": "a1f20000-0000-4000-8000-000000000001", "item_id": "77aa0000-0000-4000-8000-000000000002",
    "payload": {"change": "new", "item": {"type": "movie", "title": "Lis w mieście", "year": 2026, "poster": "/api/bot/images/item/77aa0000-0000-4000-8000-000000000002"}}}], "next_cursor": "1841", "has_more": false}))]
pub struct BotEvents {
    pub schema_version: u32,
    /// Oldest first.
    pub events: Vec<BotEvent>,
    /// Ask with this next time, whether there were events or not.
    pub next_cursor: String,
    /// There is more already: ask again at once.
    pub has_more: bool,
    /// The types this key is given.
    pub types: Vec<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct BotEvent {
    /// Rising; the cursor after this event.
    pub id: String,
    /// `media.added`, `media.reuploaded`, `media.missing`, `media.restored`,
    /// `library.scan_completed`, `warning.opened`, `report.created`,
    /// `game.record_broken`, `game.achievement_rare`, `game.daily_leader`,
    /// `game.daily_perfect`, `server.update_available`, `server.health`,
    /// `digest.weekly`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Of the payload.
    pub schema_version: i32,
    pub at: DateTime<Utc>,
    pub library_id: Option<Uuid>,
    pub item_id: Option<Uuid>,
    /// Depends on `type`: docs/API_BOTY.md.
    #[schema(value_type = Object)]
    pub payload: Value,
}

/// The types a key is given: some need the scope of their subject as well.
fn allowed(client: &ApiClient) -> Vec<String> {
    kinds::ALL.iter().filter(|k| kinds::extra_scope(k).is_none_or(|s| client.has(s))).map(|k| (*k).to_owned()).collect()
}

fn wanted(client: &ApiClient, types: Option<&str>) -> Result<Vec<String>, BotError> {
    let allowed = allowed(client);
    let asked: Vec<&str> = types.unwrap_or("").split(',').map(str::trim).filter(|t| !t.is_empty()).collect();
    if asked.iter().any(|t| !kinds::ALL.contains(t)) {
        return Err(bad("invalid_type"));
    }
    Ok(if asked.is_empty() { allowed } else { allowed.into_iter().filter(|k| asked.contains(&k.as_str())).collect() })
}

fn eyes(client: &ApiClient) -> Eyes {
    Eyes { access: client.access(), paths: client.limits.show_paths }
}

/// Where to read from; `None`: only the current end was asked for.
async fn start(pool: &PgPool, since: Option<&str>, since_time: Option<DateTime<Utc>>) -> Result<(i64, bool), BotError> {
    let bounds = db::bounds(pool).await?;
    match (since.filter(|s| !s.is_empty()), since_time) {
        (Some(text), _) => {
            let id: i64 = text.parse().ok().filter(|id| *id >= 0).ok_or(bad("invalid_cursor"))?;
            // Older than what is kept, or from another life of the database.
            if id < bounds.removed || id > bounds.last {
                return Err(BotError(StatusCode::GONE, "cursor_expired"));
            }
            Ok((id, true))
        }
        (None, Some(at)) => Ok((db::before(pool, at).await?, true)),
        (None, None) => Ok((bounds.last, false)),
    }
}

/// Events after `from` as the key sees them, and the cursor after them.
async fn page(pool: &PgPool, eyes: &Eyes, types: &[String], from: i64, limit: usize) -> Result<(Vec<BotEvent>, i64, bool), BotError> {
    // The end is read first: an event written meanwhile is left for next time.
    let end = db::bounds(pool).await?.last;
    let rows = db::after(pool, from, types, LOOKED_AT).await?;
    let names = Names::load(pool, &rows).await?;
    let all_looked_at = (rows.len() as i64) < LOOKED_AT;
    let mut out = Vec::new();
    let mut cursor = from;
    let total = rows.len();
    for (i, e) in rows.into_iter().enumerate() {
        cursor = e.id;
        if let Some(payload) = payload(&e, eyes, &names) {
            out.push(BotEvent { id: e.id.to_string(), kind: e.kind, schema_version: e.schema_version, at: e.at, library_id: e.library_id, item_id: e.item_id, payload });
        }
        if out.len() >= limit {
            return Ok((out, cursor, i + 1 < total || !all_looked_at));
        }
    }
    // Past events of other types, too: the cursor stays young.
    Ok((out, if all_looked_at { cursor.max(end) } else { cursor }, !all_looked_at))
}

/// Events in order, from a cursor on. Every event is delivered at least
/// once; the cursor is good for as long as events are kept (30 days unless
/// changed), after that the answer is `410 cursor_expired`.
#[utoipa::path(get, path = "/api/bot/events", tag = "Bot API", params(EventsQuery),
    responses((status = 200, body = BotEvents), (status = 304), (status = 400, description = "invalid_cursor / invalid_type", body = crate::auth::ErrorBody),
        (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody), (status = 410, description = "cursor_expired: ask without a cursor, or with since_time", body = crate::auth::ErrorBody),
        (status = 429, body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["events:read"])))]
pub async fn list(Bot(client, _): Bot<Events>, State(state): State<SharedState>, Query(q): Query<EventsQuery>) -> Result<Response, BotError> {
    let pool = pool(&state)?;
    let types = wanted(&client, q.types.as_deref())?;
    let (from, read) = start(&pool, q.since.as_deref(), q.since_time).await?;
    let (events, cursor, has_more) = if read { page(&pool, &eyes(&client), &types, from, q.limit.unwrap_or(50).clamp(1, 200) as usize).await? } else { (Vec::new(), from, false) };
    answer(&BotEvents { schema_version: SCHEMA_VERSION, events, next_cursor: cursor.to_string(), has_more, types }, NO_STORE)
}

static OPEN: LazyLock<Mutex<HashMap<Uuid, usize>>> = LazyLock::new(Default::default);

/// One open stream of a key, counted while it lives.
struct Seat(Uuid);

impl Seat {
    fn take(key: Uuid) -> Option<Seat> {
        let mut open = OPEN.lock().ok()?;
        let n = open.entry(key).or_default();
        (*n < STREAMS).then(|| {
            *n += 1;
            Seat(key)
        })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        if let Ok(mut open) = OPEN.lock()
            && let Some(n) = open.get_mut(&self.0)
        {
            *n -= 1;
            if *n == 0 {
                open.remove(&self.0);
            }
        }
    }
}

struct Tail {
    pool: PgPool,
    key: Uuid,
    types: Vec<String>,
    asked: Option<String>,
    from: i64,
    ready: VecDeque<BotEvent>,
    newest: tokio::sync::watch::Receiver<i64>,
    client: ApiClient,
    more: bool,
    _seat: Seat,
}

impl Tail {
    /// The key as it is now: revoked, expired and re-scoped keys end the stream.
    async fn still_allowed(&mut self) -> bool {
        let Ok(Some(key)) = lisek_db::api_keys::get(&self.pool, self.key).await else { return false };
        if key.limits.expires_at.is_some_and(|at| at <= Utc::now()) {
            return false;
        }
        self.client.scopes = key.scopes;
        self.client.limits = std::sync::Arc::new(key.limits);
        match wanted(&self.client, self.asked.as_deref()) {
            Ok(types) => self.types = types,
            Err(_) => return false,
        }
        self.client.has("events:read")
    }

    async fn next(mut self) -> Option<(Result<sse::Event, Infallible>, Tail)> {
        loop {
            if let Some(e) = self.ready.pop_front() {
                let event = sse::Event::default().id(e.id.clone()).event(e.kind.clone()).json_data(&e).ok()?;
                return Some((Ok(event), self));
            }
            if !self.more {
                self.newest.mark_unchanged();
                // Written between the last page and now?
                let newer = db::bounds(&self.pool).await.is_ok_and(|b| b.last > self.from);
                if !newer {
                    let waited = tokio::time::timeout(HEARTBEAT, self.newest.changed()).await;
                    if !self.still_allowed().await {
                        return None;
                    }
                    if waited.is_err() {
                        return Some((Ok(sse::Event::default().comment("ping")), self));
                    }
                }
            }
            match page(&self.pool, &eyes(&self.client), &self.types, self.from, 50).await {
                Ok((events, cursor, more)) => {
                    self.ready = events.into();
                    self.from = cursor;
                    self.more = more;
                }
                Err(_) => return None,
            }
        }
    }
}

/// The same events as they happen, as Server-Sent Events: `id` is the
/// cursor (`Last-Event-ID` continues after it), `event` the type, `data` an
/// event as in `/api/bot/events`. At most 3 open streams per key.
#[utoipa::path(get, path = "/api/bot/events/stream", tag = "Bot API", params(EventsQuery, ("last-event-id" = Option<String>, Header, description = "The last id received")),
    responses((status = 200, description = "text/event-stream"), (status = 400, body = crate::auth::ErrorBody), (status = 401, body = crate::auth::ErrorBody), (status = 403, body = crate::auth::ErrorBody),
        (status = 410, description = "cursor_expired", body = crate::auth::ErrorBody), (status = 429, description = "rate_limited / too_many_streams", body = crate::auth::ErrorBody)),
    security(("lisek_api_key" = ["events:read"])))]
pub async fn stream(Bot(client, _): Bot<Events>, State(state): State<SharedState>, headers: HeaderMap, Query(q): Query<EventsQuery>) -> Result<Response, BotError> {
    let pool = pool(&state)?;
    let types = wanted(&client, q.types.as_deref())?;
    let last = headers.get("last-event-id").and_then(|v| v.to_str().ok()).map(str::to_owned).or(q.since);
    let newest = super::NEWEST.subscribe();
    let (from, _) = start(&pool, last.as_deref(), q.since_time).await?;
    let seat = Seat::take(client.key_id).ok_or(BotError(StatusCode::TOO_MANY_REQUESTS, "too_many_streams"))?;
    let tail = Tail { pool, key: client.key_id, types, asked: q.types, from, ready: VecDeque::new(), newest, client, more: false, _seat: seat };
    let mut response = Sse::new(futures_util::stream::unfold(tail, Tail::next)).into_response();
    let headers = response.headers_mut();
    headers.insert("cache-control", axum::http::HeaderValue::from_static("private, no-store"));
    // nginx in front of the server passes each event on at once.
    headers.insert("x-accel-buffering", axum::http::HeaderValue::from_static("no"));
    Ok(response)
}
