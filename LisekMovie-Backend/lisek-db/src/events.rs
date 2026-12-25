//! Faza 52: the event stream (migration 0060). The triggers fill
//! `event_queue`; the server's one assembler (`lisek_server::events`) turns
//! it into `events` in transactions of its own, under [`lock`].
use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{DbError, PgPool};

/// How raw changes become events (`event_settings`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = EventSettings)]
pub struct Settings {
    /// Seconds without anything new before a group is closed (0–3600).
    pub window_seconds: i32,
    /// How long to wait for titles, descriptions and posters (0–3600).
    pub details_wait_seconds: i32,
    /// More titles than this in one group make one summary (1–200).
    pub summary_over: i32,
    /// Nothing is announced from the first scan of a library.
    pub skip_first_scan: bool,
    /// Days events are kept (1–365).
    pub retention_days: i32,
    /// A record beaten again within this many seconds is announced once.
    pub record_merge_seconds: i32,
    /// The shortest gap between two records of one game and level.
    pub record_cooldown_seconds: i32,
    /// By how much a record must be beaten.
    pub record_min_gain: i32,
    /// Scores below this are not announced.
    pub record_min_score: i32,
    /// The first score on an empty board counts as a record.
    pub announce_first_record: bool,
    /// `all`, `today`, `week`.
    pub record_periods: Vec<String>,
    /// An achievement held by at most this percent of the players is rare.
    pub rare_percent: f32,
}

const SETTINGS: &str = "window_seconds, details_wait_seconds, summary_over, skip_first_scan, retention_days, record_merge_seconds, \
     record_cooldown_seconds, record_min_gain, record_min_score, announce_first_record, record_periods, rare_percent";

pub async fn settings<'e>(db: impl sqlx::PgExecutor<'e>) -> Result<Settings, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {SETTINGS} FROM event_settings WHERE id"))).fetch_one(db).await?)
}

pub async fn save_settings(pool: &PgPool, s: &Settings) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE event_settings SET window_seconds = $1, details_wait_seconds = $2, summary_over = $3, skip_first_scan = $4, retention_days = $5, \
                record_merge_seconds = $6, record_cooldown_seconds = $7, record_min_gain = $8, record_min_score = $9, announce_first_record = $10, \
                record_periods = $11, rare_percent = $12 WHERE id",
    )
    .bind(s.window_seconds)
    .bind(s.details_wait_seconds)
    .bind(s.summary_over)
    .bind(s.skip_first_scan)
    .bind(s.retention_days)
    .bind(s.record_merge_seconds)
    .bind(s.record_cooldown_seconds)
    .bind(s.record_min_gain)
    .bind(s.record_min_score)
    .bind(s.announce_first_record)
    .bind(&s.record_periods)
    .bind(s.rare_percent)
    .execute(pool)
    .await?;
    Ok(())
}

// --- The queue -------------------------------------------------------------------------------------

/// One raw change.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Raw {
    pub id: i64,
    pub kind: String,
    pub library_id: Option<Uuid>,
    pub item_id: Option<Uuid>,
    pub detail: Value,
    pub created_at: DateTime<Utc>,
}

/// Anything waiting at all (asked every few seconds; cheap when there is
/// nothing). Counts of changed files alone wait for the scan they belong to.
pub async fn waiting(pool: &PgPool) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM event_queue WHERE kind <> 'tally')").fetch_one(pool).await?)
}

/// The one writer of events: `false` when another process holds the lock.
pub async fn lock(tx: &mut PgConnection) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(5200052)").fetch_one(tx).await?)
}

/// Everything waiting, oldest first (at most 50 000 at once).
pub async fn queue(tx: &mut PgConnection) -> Result<Vec<Raw>, DbError> {
    Ok(sqlx::query_as("SELECT id, kind, library_id, item_id, detail, created_at FROM event_queue ORDER BY id LIMIT 50000").fetch_all(tx).await?)
}

pub async fn unqueue(tx: &mut PgConnection, ids: &[i64]) -> Result<(), DbError> {
    sqlx::query("DELETE FROM event_queue WHERE id = ANY($1)").bind(ids).execute(tx).await?;
    Ok(())
}

/// Puts a change the database does not see by itself into the queue; `once`
/// keeps it from waiting there twice.
pub async fn push(pool: &PgPool, kind: &str, library_id: Option<Uuid>, detail: &Value, once: Option<&str>) -> Result<(), DbError> {
    sqlx::query("INSERT INTO event_queue (kind, library_id, detail, once) VALUES ($1, $2, $3, $4) ON CONFLICT (once) DO NOTHING")
        .bind(kind)
        .bind(library_id)
        .bind(detail)
        .bind(once)
        .execute(pool)
        .await?;
    Ok(())
}

// --- Events ----------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct NewEvent {
    pub kind: &'static str,
    pub library_id: Option<Uuid>,
    pub item_id: Option<Uuid>,
    pub titled: bool,
    pub age_rating: Option<i32>,
    pub unrated: bool,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Event {
    pub id: i64,
    #[sqlx(rename = "type")]
    pub kind: String,
    pub schema_version: i32,
    pub at: DateTime<Utc>,
    pub library_id: Option<Uuid>,
    pub item_id: Option<Uuid>,
    pub titled: bool,
    pub age_rating: Option<i32>,
    pub unrated: bool,
    pub payload: Value,
}

const EVENT: &str = "id, type, schema_version, at, library_id, item_id, titled, age_rating, unrated, payload";

pub async fn insert(tx: &mut PgConnection, e: &NewEvent, at: DateTime<Utc>) -> Result<Event, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO events (type, at, library_id, item_id, titled, age_rating, unrated, payload) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING {EVENT}"
    )))
    .bind(e.kind)
    .bind(at)
    .bind(e.library_id)
    .bind(e.item_id)
    .bind(e.titled)
    .bind(e.age_rating)
    .bind(e.unrated)
    .bind(&e.payload)
    .fetch_one(tx)
    .await?)
}

/// Events after `id`, in order.
pub async fn after(pool: &PgPool, id: i64, kinds: &[String], limit: i64) -> Result<Vec<Event>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {EVENT} FROM events WHERE id > $1 AND type = ANY($2) ORDER BY id LIMIT $3")))
        .bind(id)
        .bind(kinds)
        .bind(limit)
        .fetch_all(pool)
        .await?)
}

pub async fn by_ids(pool: &PgPool, ids: &[i64]) -> Result<Vec<Event>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {EVENT} FROM events WHERE id = ANY($1) ORDER BY id"))).bind(ids).fetch_all(pool).await?)
}

/// Where the stream starts and ends now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// Everything up to this id has been removed.
    pub removed: i64,
    /// The newest id given out (or `removed`).
    pub last: i64,
}

const REMOVED: &str = "removed_through";

pub async fn bounds(pool: &PgPool) -> Result<Bounds, DbError> {
    let (removed, last): (i64, i64) = sqlx::query_as(
        "SELECT r.id, GREATEST(r.id, COALESCE((SELECT max(id) FROM events), 0)) \
         FROM (SELECT COALESCE((SELECT (value->>'id')::bigint FROM event_state WHERE key = $1), 0) AS id) r",
    )
    .bind(REMOVED)
    .fetch_one(pool)
    .await?;
    Ok(Bounds { removed, last })
}

/// The cursor just before the first event at or after `at`.
pub async fn before(pool: &PgPool, at: DateTime<Utc>) -> Result<i64, DbError> {
    let bounds = bounds(pool).await?;
    let first: Option<i64> = sqlx::query_scalar("SELECT min(id) FROM events WHERE at >= $1").bind(at).fetch_one(pool).await?;
    Ok(first.map_or(bounds.last, |id| id - 1))
}

/// Removes events, and what was announced, older than `days`; remembers how
/// far the stream was cut, so an older cursor is told so.
pub async fn prune(pool: &PgPool, days: i32) -> Result<u64, DbError> {
    let mut tx = pool.begin().await?;
    if !lock(&mut tx).await? {
        return Ok(0);
    }
    let removed: (i64, Option<i64>) =
        sqlx::query_as("WITH gone AS (DELETE FROM events WHERE at < now() - make_interval(days => $1) RETURNING id) SELECT count(*), max(id) FROM gone")
            .bind(days)
            .fetch_one(&mut *tx)
            .await?;
    if let Some(through) = removed.1 {
        set_state(&mut *tx, REMOVED, &serde_json::json!({ "id": through })).await?;
    }
    sqlx::query("DELETE FROM event_seen WHERE at < now() - make_interval(days => $1)").bind(days).execute(&mut *tx).await?;
    // Changes outside any scan never meet the scan that would count them.
    sqlx::query("DELETE FROM event_queue WHERE kind = 'tally' AND created_at < now() - interval '2 days'").execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(removed.0 as u64)
}

// --- What was said already ---------------------------------------------------------------------------

/// Those of `keys` that were announced before.
pub async fn seen(tx: &mut PgConnection, keys: &[String]) -> Result<HashSet<String>, DbError> {
    let rows: Vec<String> = sqlx::query_scalar("SELECT key FROM event_seen WHERE key = ANY($1)").bind(keys).fetch_all(tx).await?;
    Ok(rows.into_iter().collect())
}

pub async fn mark_seen(tx: &mut PgConnection, keys: &[String]) -> Result<(), DbError> {
    sqlx::query("INSERT INTO event_seen (key) SELECT DISTINCT unnest($1::text[]) ON CONFLICT (key) DO UPDATE SET at = now()").bind(keys).execute(tx).await?;
    Ok(())
}

pub async fn state<'e>(db: impl sqlx::PgExecutor<'e>, key: &str) -> Result<Option<(Value, DateTime<Utc>)>, DbError> {
    Ok(sqlx::query_as("SELECT value, at FROM event_state WHERE key = $1").bind(key).fetch_optional(db).await?)
}

/// Every fact whose key starts with `prefix`.
pub async fn states(pool: &PgPool, prefix: &str) -> Result<HashMap<String, (Value, DateTime<Utc>)>, DbError> {
    let rows: Vec<(String, Value, DateTime<Utc>)> = sqlx::query_as("SELECT key, value, at FROM event_state WHERE starts_with(key, $1)").bind(prefix).fetch_all(pool).await?;
    Ok(rows.into_iter().map(|(k, v, at)| (k, (v, at))).collect())
}

pub async fn set_state<'e>(db: impl sqlx::PgExecutor<'e>, key: &str, value: &Value) -> Result<(), DbError> {
    sqlx::query("INSERT INTO event_state (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = $2, at = now()").bind(key).bind(value).execute(db).await?;
    Ok(())
}

pub async fn clear_state<'e>(db: impl sqlx::PgExecutor<'e>, key: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM event_state WHERE key = $1").bind(key).execute(db).await?;
    Ok(())
}

// --- Facts for the assembler -----------------------------------------------------------------------------

/// Libraries with a scan running now, and libraries that wait for a re-upload.
pub async fn busy_libraries(tx: &mut PgConnection) -> Result<(HashSet<Uuid>, HashSet<Uuid>), DbError> {
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT library_id, true FROM scan_jobs WHERE status = 'running' \
         UNION SELECT library_id, false FROM reupload_expectations WHERE status = 'waiting' AND expires_at > now()",
    )
    .fetch_all(tx)
    .await?;
    let pick = |scan: bool| rows.iter().filter(|r| r.1 == scan).map(|r| r.0).collect();
    Ok((pick(true), pick(false)))
}

/// Of the new films and episodes `ids`: those the library already had under
/// another file (a renamed or replaced file is not a new title).
pub async fn had_before(tx: &mut PgConnection, ids: &[Uuid]) -> Result<HashSet<Uuid>, DbError> {
    let rows: Vec<Uuid> = sqlx::query_scalar(
        "SELECT m.id FROM media_items m WHERE m.id = ANY($1) AND m.item_type = 'movie' AND EXISTS ( \
             SELECT 1 FROM media_items o WHERE o.library_id = m.library_id AND o.title = m.title AND o.year IS NOT DISTINCT FROM m.year AND o.item_type = 'movie' \
                AND o.id <> ALL($1) AND COALESCE(o.discovered_at, o.created_at) < COALESCE(m.discovered_at, m.created_at)) \
         UNION \
         SELECT m.id FROM media_items m JOIN episodes e ON e.media_item_id = m.id WHERE m.id = ANY($1) AND EXISTS ( \
             SELECT 1 FROM episodes x JOIN media_items o ON o.id = x.media_item_id WHERE x.series_id = e.series_id AND x.season_number = e.season_number \
                AND x.episode_number = e.episode_number AND o.id <> ALL($1) AND COALESCE(o.discovered_at, o.created_at) < COALESCE(m.discovered_at, m.created_at))",
    )
    .bind(ids)
    .fetch_all(tx)
    .await?;
    Ok(rows.into_iter().collect())
}

/// The seasons each series had before `at`, without the episodes `ids`.
pub async fn earlier_seasons(tx: &mut PgConnection, series: &[Uuid], ids: &[Uuid], at: DateTime<Utc>) -> Result<HashMap<Uuid, HashSet<i32>>, DbError> {
    let rows: Vec<(Uuid, i32)> = sqlx::query_as(
        "SELECT DISTINCT e.series_id, e.season_number FROM episodes e JOIN media_items m ON m.id = e.media_item_id \
         WHERE e.series_id = ANY($1) AND e.media_item_id <> ALL($2) AND COALESCE(m.discovered_at, m.created_at) < $3",
    )
    .bind(series)
    .bind(ids)
    .bind(at)
    .fetch_all(tx)
    .await?;
    let mut out: HashMap<Uuid, HashSet<i32>> = HashMap::new();
    for (series, season) in rows {
        out.entry(series).or_default().insert(season);
    }
    Ok(out)
}

/// `(name, first scan finished at, scan running)` of a library.
pub async fn library(tx: &mut PgConnection, id: Uuid) -> Result<Option<(String, Option<DateTime<Utc>>, bool)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT name, first_scan_at, EXISTS (SELECT 1 FROM scan_jobs j WHERE j.library_id = l.id AND j.status IN ('queued', 'running')) FROM libraries l WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(tx)
    .await?)
}

/// How many titles of one kind and age rating a library holds.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Facet {
    pub kind: String,
    pub age_rating: Option<i32>,
    pub count: i64,
    /// Of series: their episodes.
    pub episodes: i64,
}

pub async fn library_facets(tx: &mut PgConnection, id: Uuid) -> Result<Vec<Facet>, DbError> {
    Ok(sqlx::query_as(
        "SELECT CASE WHEN l.library_type = 'concerts' THEN 'concert' ELSE 'movie' END AS kind, m.age_rating, count(*) AS count, 0::bigint AS episodes \
         FROM media_items m JOIN libraries l ON l.id = m.library_id WHERE m.library_id = $1 AND m.item_type = 'movie' GROUP BY 1, 2 \
         UNION ALL \
         SELECT 'series', s.age, count(*), sum(s.episodes)::bigint FROM (SELECT max(m.age_rating) AS age, count(*) AS episodes FROM episodes e JOIN media_items m ON m.id = e.media_item_id \
                WHERE m.library_id = $1 GROUP BY e.series_id) s GROUP BY 2 \
         UNION ALL SELECT 'album', NULL, count(*), 0 FROM music_albums WHERE library_id = $1 HAVING count(*) > 0 \
         UNION ALL SELECT 'audiobook', NULL, count(*), 0 FROM audiobooks WHERE library_id = $1 HAVING count(*) > 0 \
         UNION ALL SELECT 'ebook', NULL, count(*), 0 FROM ebooks WHERE library_id = $1 HAVING count(*) > 0",
    )
    .bind(id)
    .fetch_all(tx)
    .await?)
}

/// The newest titles of a library: item ids (a series by the item that
/// stands for it) and whether they are on the shelf (albums, books).
pub async fn library_newest(tx: &mut PgConnection, id: Uuid, limit: i64) -> Result<Vec<(Uuid, bool)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, shelf FROM ( \
            (SELECT id, false AS shelf, created_at AS at FROM media_items WHERE library_id = $1 AND item_type = 'movie' ORDER BY created_at DESC LIMIT $2) \
            UNION ALL (SELECT representative_item_id, false, last_episode_added_at FROM series WHERE library_id = $1 AND representative_item_id IS NOT NULL ORDER BY last_episode_added_at DESC LIMIT $2) \
            UNION ALL (SELECT id, true, created_at FROM music_albums WHERE library_id = $1 ORDER BY created_at DESC LIMIT $2) \
            UNION ALL (SELECT id, true, created_at FROM audiobooks WHERE library_id = $1 ORDER BY created_at DESC LIMIT $2) \
            UNION ALL (SELECT id, true, created_at FROM ebooks WHERE library_id = $1 ORDER BY created_at DESC LIMIT $2)) x ORDER BY at DESC, id LIMIT $2",
    )
    .bind(id)
    .bind(limit)
    .fetch_all(tx)
    .await?)
}

/// `file_state = 'missing'` of these items (those that still exist).
pub async fn missing_now(tx: &mut PgConnection, ids: &[Uuid]) -> Result<HashMap<Uuid, bool>, DbError> {
    let rows: Vec<(Uuid, bool)> = sqlx::query_as("SELECT id, COALESCE(file_state = 'missing', false) FROM media_items WHERE id = ANY($1)").bind(ids).fetch_all(tx).await?;
    Ok(rows.into_iter().collect())
}

/// A finished scan with what it changed.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct FinishedScan {
    pub library_id: Uuid,
    pub library: String,
    pub status: String,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub files_found: i32,
    pub probe_failed: i32,
    /// It was the library's first one that finished.
    pub first_scan: bool,
    pub added: i64,
}

pub async fn finished_scan(tx: &mut PgConnection, job: Uuid) -> Result<Option<FinishedScan>, DbError> {
    Ok(sqlx::query_as(
        "SELECT j.library_id, l.name AS library, j.status, j.started_at, j.finished_at, j.files_found, j.probe_failed, \
                COALESCE(l.first_scan_at >= j.started_at, false) AS first_scan, \
                (SELECT count(*) FROM media_items m WHERE m.library_id = j.library_id AND m.item_type IN ('movie', 'episode') AND m.discovered_at >= j.started_at) \
                + (SELECT count(*) FROM music_albums m WHERE m.library_id = j.library_id AND m.created_at >= j.started_at) \
                + (SELECT count(*) FROM audiobooks m WHERE m.library_id = j.library_id AND m.created_at >= j.started_at) \
                + (SELECT count(*) FROM ebooks m WHERE m.library_id = j.library_id AND m.created_at >= j.started_at) AS added \
         FROM scan_jobs j JOIN libraries l ON l.id = j.library_id WHERE j.id = $1",
    )
    .bind(job)
    .fetch_optional(tx)
    .await?)
}

/// `(id, category, description, app, item, title, season, episode, library, age)`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ReportFacts {
    pub category: String,
    pub description: String,
    pub app: Option<String>,
    pub item_id: Option<Uuid>,
    pub title: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub library_id: Option<Uuid>,
    pub age_rating: Option<i32>,
}

pub async fn report(tx: &mut PgConnection, id: Uuid) -> Result<Option<ReportFacts>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.category, r.description, r.app, m.id AS item_id, m.title, m.season_number AS season, m.episode_number AS episode, m.library_id, m.age_rating \
         FROM bug_reports r LEFT JOIN media_items m ON m.id = r.media_id WHERE r.id = $1",
    )
    .bind(id)
    .fetch_optional(tx)
    .await?)
}

// --- Games -------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ScoreFacts {
    pub id: Uuid,
    pub user_id: Uuid,
    pub game: String,
    pub difficulty: String,
    pub mode: String,
    pub score: i32,
    pub achieved_at: DateTime<Utc>,
    pub correct: Option<i64>,
    pub total: Option<i64>,
}

/// These scores, without those removed meanwhile and games switched off.
pub async fn scores(tx: &mut PgConnection, ids: &[Uuid]) -> Result<Vec<ScoreFacts>, DbError> {
    Ok(sqlx::query_as(
        "SELECT s.id, s.user_id, s.game_key AS game, s.difficulty, s.mode, s.score, s.achieved_at, \
                CASE WHEN jsonb_typeof(s.meta->'correct') = 'number' THEN (s.meta->>'correct')::bigint END AS correct, \
                CASE WHEN jsonb_typeof(s.meta->'total') = 'number' THEN (s.meta->>'total')::bigint END AS total \
         FROM game_scores s JOIN games g ON g.game_key = s.game_key AND g.enabled AND g.leaderboard_enabled \
         WHERE s.id = ANY($1) AND s.removed_at IS NULL AND s.verified ORDER BY s.achieved_at, s.id",
    )
    .bind(ids)
    .fetch_all(tx)
    .await?)
}

/// The best score on a board achieved before `before` (and since `since`).
pub async fn best_before(tx: &mut PgConnection, board: (&str, &str, &str), since: Option<DateTime<Utc>>, before: DateTime<Utc>, without: &[Uuid]) -> Result<Option<(i32, Uuid)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT score, user_id FROM game_scores WHERE game_key = $1 AND difficulty = $2 AND mode = $3 AND removed_at IS NULL \
           AND achieved_at < $4 AND ($5::timestamptz IS NULL OR achieved_at >= $5) AND id <> ALL($6) ORDER BY score DESC, achieved_at LIMIT 1",
    )
    .bind(board.0)
    .bind(board.1)
    .bind(board.2)
    .bind(before)
    .bind(since)
    .bind(without)
    .fetch_optional(tx)
    .await?)
}

/// The highest score on a board that was removed in the last week: beating
/// what is left after a reset is not a record until it beats this.
pub async fn best_removed(tx: &mut PgConnection, board: (&str, &str, &str), now: DateTime<Utc>) -> Result<Option<i32>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT max(score) FROM game_scores WHERE game_key = $1 AND difficulty = $2 AND mode = $3 AND removed_at > $4::timestamptz - interval '7 days'",
    )
    .bind(board.0)
    .bind(board.1)
    .bind(board.2)
    .bind(now)
    .fetch_one(tx)
    .await?)
}

/// The best two players of a day's set who do not hide: `(player, best score)`.
pub async fn leaders(tx: &mut PgConnection, game: &str, mode: &str, since: DateTime<Utc>) -> Result<Vec<(Uuid, i32)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT user_id, score FROM (SELECT user_id, max(score) AS score, min(achieved_at) AS at FROM game_scores \
             WHERE game_key = $1 AND mode = $2 AND removed_at IS NULL AND achieved_at >= $3 \
               AND NOT EXISTS (SELECT 1 FROM game_user_settings gs WHERE gs.user_id = game_scores.user_id AND (gs.settings->>'hidden')::boolean) GROUP BY user_id) x ORDER BY score DESC, at LIMIT 2",
    )
    .bind(game)
    .bind(mode)
    .bind(since)
    .fetch_all(tx)
    .await?)
}

/// The players' day of `at` in `timezone`, and when it began.
pub async fn local_day(tx: &mut PgConnection, at: DateTime<Utc>, timezone: &str) -> Result<(NaiveDate, DateTime<Utc>), DbError> {
    Ok(sqlx::query_as("SELECT ($1 AT TIME ZONE $2)::date, date_trunc('day', $1 AT TIME ZONE $2) AT TIME ZONE $2").bind(at).bind(timezone).fetch_one(tx).await?)
}

/// `(username, hides from the leaderboards)` of these accounts.
pub async fn players(pool: &PgPool, ids: &[Uuid]) -> Result<HashMap<Uuid, (String, bool)>, DbError> {
    let rows: Vec<(Uuid, String, bool)> = sqlx::query_as(
        "SELECT u.id, u.username, COALESCE((gs.settings->>'hidden')::boolean, false) FROM users u LEFT JOIN game_user_settings gs ON gs.user_id = u.id WHERE u.id = ANY($1)",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(id, name, hidden)| (id, (name, hidden))).collect())
}

// --- The week -------------------------------------------------------------------------------------------------

/// Titles of the last days: new ones by kind and age rating.
pub async fn week_facets(pool: &PgPool, since: DateTime<Utc>) -> Result<Vec<Facet>, DbError> {
    Ok(sqlx::query_as(
        "SELECT CASE WHEN l.library_type = 'concerts' THEN 'concert' ELSE 'movie' END AS kind, m.age_rating, count(*) AS count, 0::bigint AS episodes \
         FROM media_items m JOIN libraries l ON l.id = m.library_id \
         WHERE m.item_type = 'movie' AND m.discovered_at >= $1 AND (l.first_scan_at IS NULL OR m.discovered_at > l.first_scan_at) GROUP BY 1, 2 \
         UNION ALL \
         SELECT 'series', s.age, count(*), sum(s.episodes)::bigint FROM (SELECT max(m.age_rating) AS age, count(*) AS episodes FROM episodes e JOIN media_items m ON m.id = e.media_item_id \
                JOIN libraries l ON l.id = m.library_id WHERE m.discovered_at >= $1 AND (l.first_scan_at IS NULL OR m.discovered_at > l.first_scan_at) GROUP BY e.series_id) s GROUP BY 2 \
         UNION ALL SELECT 'album', NULL, count(*), 0 FROM music_albums a JOIN libraries l ON l.id = a.library_id WHERE a.created_at >= $1 AND a.created_at > l.first_scan_at HAVING count(*) > 0 \
         UNION ALL SELECT 'audiobook', NULL, count(*), 0 FROM audiobooks a JOIN libraries l ON l.id = a.library_id WHERE a.created_at >= $1 AND a.created_at > l.first_scan_at HAVING count(*) > 0 \
         UNION ALL SELECT 'ebook', NULL, count(*), 0 FROM ebooks a JOIN libraries l ON l.id = a.library_id WHERE a.created_at >= $1 AND a.created_at > l.first_scan_at HAVING count(*) > 0",
    )
    .bind(since)
    .fetch_all(pool)
    .await?)
}

/// The newest films, and series by the item that stands for them, since
/// `since` (a library's first scan left out).
pub async fn week_newest(pool: &PgPool, since: DateTime<Utc>, limit: i64) -> Result<Vec<Uuid>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM ( \
            SELECT COALESCE(s.representative_item_id, m.id) AS id, max(m.discovered_at) AS at FROM media_items m JOIN libraries l ON l.id = m.library_id \
            LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series s ON s.id = e.series_id \
            WHERE m.item_type IN ('movie', 'episode') AND m.discovered_at >= $1 AND (l.first_scan_at IS NULL OR m.discovered_at > l.first_scan_at) GROUP BY 1) x \
         ORDER BY at DESC, id LIMIT $2",
    )
    .bind(since)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}
