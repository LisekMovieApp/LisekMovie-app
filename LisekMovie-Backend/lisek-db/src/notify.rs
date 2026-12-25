//! Faza 52: the targets of messages, the queue and the log of deliveries
//! (migration 0061).
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::access::Restrictions;
use crate::{DbError, PgConnection, PgPool};

/// Waiting deliveries of one target; more are written down as skipped.
pub const QUEUE_LIMIT: i64 = 1000;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Target {
    pub id: Uuid,
    pub name: String,
    pub service: String,
    pub enabled: bool,
    pub secret_sealed: String,
    pub address_hint: String,
    pub options: Value,
    pub language: String,
    pub events: Vec<String>,
    pub administrative: bool,
    pub libraries: Option<Vec<Uuid>>,
    pub max_age_rating: Option<i32>,
    pub block_unrated: bool,
    pub show_paths: bool,
    pub window_seconds: i32,
    pub list_over: i32,
    pub digest_minute: Option<i32>,
    pub templates: Value,
    pub failures: i32,
    pub paused_at: Option<DateTime<Utc>>,
    pub last_ok_at: Option<DateTime<Utc>>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub not_before: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl Target {
    pub fn restrictions(&self) -> Restrictions {
        Restrictions { libraries: self.libraries.clone(), max_age_rating: self.max_age_rating, block_unrated: self.block_unrated, can_download: false }.normalized()
    }
}

const TARGET: &str = "id, name, service, enabled, secret_sealed, address_hint, options, language, events, administrative, libraries, max_age_rating, \
     block_unrated, show_paths, window_seconds, list_over, digest_minute, templates, failures, paused_at, last_ok_at, last_error_at, \
     last_error, not_before, created_at";

pub async fn targets<'e>(db: impl sqlx::PgExecutor<'e>) -> Result<Vec<Target>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {TARGET} FROM notify_targets ORDER BY created_at, name"))).fetch_all(db).await?)
}

pub async fn target(pool: &PgPool, id: Uuid) -> Result<Option<Target>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {TARGET} FROM notify_targets WHERE id = $1"))).bind(id).fetch_optional(pool).await?)
}

/// Writes a target (new or existing); what the sender keeps about it stays,
/// but a paused target starts again: the administrator has just changed it.
pub async fn save_target(pool: &PgPool, t: &Target) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO notify_targets (id, name, service, enabled, secret_sealed, address_hint, options, language, events, administrative, libraries, max_age_rating, \
                block_unrated, show_paths, window_seconds, list_over, digest_minute, templates) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18) \
         ON CONFLICT (id) DO UPDATE SET name = $2, service = $3, enabled = $4, secret_sealed = $5, address_hint = $6, options = $7, language = $8, events = $9, \
                administrative = $10, libraries = $11, max_age_rating = $12, block_unrated = $13, show_paths = $14, window_seconds = $15, list_over = $16, \
                digest_minute = $17, templates = $18, failures = 0, paused_at = NULL, not_before = NULL",
    )
    .bind(t.id)
    .bind(&t.name)
    .bind(&t.service)
    .bind(t.enabled)
    .bind(&t.secret_sealed)
    .bind(&t.address_hint)
    .bind(&t.options)
    .bind(&t.language)
    .bind(&t.events)
    .bind(t.administrative)
    .bind(&t.libraries)
    .bind(t.max_age_rating)
    .bind(t.block_unrated)
    .bind(t.show_paths)
    .bind(t.window_seconds)
    .bind(t.list_over)
    .bind(t.digest_minute)
    .bind(&t.templates)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_target(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("DELETE FROM notify_targets WHERE id = $1").bind(id).execute(pool).await?.rows_affected() > 0)
}

// --- Settings --------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = NotifySettings)]
pub struct Settings {
    /// Targets may be in the server's own network. Off: only public addresses.
    pub allow_local: bool,
    /// The server's public address, for links to titles.
    pub public_url: Option<String>,
    /// Days the delivery log is kept (1–365).
    pub log_days: i32,
    /// Make a summary of the week (`digest.weekly`).
    pub weekly_digest: bool,
}

pub async fn settings(pool: &PgPool) -> Result<Settings, DbError> {
    Ok(sqlx::query_as("SELECT allow_local, public_url, log_days, weekly_digest FROM notify_settings WHERE id").fetch_one(pool).await?)
}

pub async fn save_settings(pool: &PgPool, s: &Settings) -> Result<(), DbError> {
    sqlx::query("UPDATE notify_settings SET allow_local = $1, public_url = $2, log_days = $3, weekly_digest = $4 WHERE id")
        .bind(s.allow_local)
        .bind(&s.public_url)
        .bind(s.log_days)
        .bind(s.weekly_digest)
        .execute(pool)
        .await?;
    Ok(())
}

// --- The queue ----------------------------------------------------------------------------------------------

/// Puts events into a target's queue (in the transaction that wrote them).
pub async fn enqueue(tx: &mut PgConnection, target: Uuid, events: &[(i64, String, String)]) -> Result<(), DbError> {
    if events.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = events.iter().map(|e| e.0).collect();
    let kinds: Vec<&str> = events.iter().map(|e| e.1.as_str()).collect();
    let titles: Vec<&str> = events.iter().map(|e| e.2.as_str()).collect();
    sqlx::query(
        "INSERT INTO notify_deliveries (target_id, event_id, event_type, title, status, error, finished_at) \
         SELECT $1, e.id, e.kind, e.title, CASE WHEN q.n + e.at > $5 THEN 'skipped' ELSE 'waiting' END, CASE WHEN q.n + e.at > $5 THEN 'queue_full' END, \
                CASE WHEN q.n + e.at > $5 THEN now() END \
         FROM unnest($2::bigint[], $3::text[], $4::text[]) WITH ORDINALITY AS e(id, kind, title, at), \
              (SELECT count(*) AS n FROM notify_deliveries WHERE target_id = $1 AND status IN ('waiting', 'sending')) q \
         ON CONFLICT (target_id, event_id) DO NOTHING",
    )
    .bind(target)
    .bind(ids)
    .bind(kinds)
    .bind(titles)
    .bind(QUEUE_LIMIT)
    .execute(tx)
    .await?;
    Ok(())
}

/// Targets with something due: switched on, not asked to wait. A paused one
/// is tried again every `probe` seconds.
pub async fn due_targets(pool: &PgPool, now: DateTime<Utc>, probe: i64) -> Result<Vec<Uuid>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT t.id FROM notify_targets t WHERE t.enabled AND (t.busy_until IS NULL OR t.busy_until < $1) AND (t.not_before IS NULL OR t.not_before <= $1) \
            AND (t.paused_at IS NULL OR GREATEST(t.paused_at, t.last_error_at) <= $1 - make_interval(secs => $2)) \
            AND EXISTS (SELECT 1 FROM notify_deliveries d WHERE d.target_id = t.id AND d.status IN ('waiting', 'sending') AND d.next_attempt_at <= $1) ORDER BY t.id",
    )
    .bind(now)
    .bind(probe as f64)
    .fetch_all(pool)
    .await?)
}

/// Takes a target: one sender at a time. The place is held for `hold`
/// seconds, so that a sender that died does not keep it.
pub async fn take_target(pool: &PgPool, id: Uuid, now: DateTime<Utc>, hold: i64) -> Result<Option<Target>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE notify_targets SET busy_until = $2 + make_interval(secs => $3) WHERE id = $1 AND enabled AND (busy_until IS NULL OR busy_until < $2) RETURNING {TARGET}"
    )))
    .bind(id)
    .bind(now)
    .bind(hold as f64)
    .fetch_optional(pool)
    .await?)
}

pub async fn free_target(pool: &PgPool, id: Uuid, not_before: Option<DateTime<Utc>>) -> Result<(), DbError> {
    sqlx::query("UPDATE notify_targets SET busy_until = NULL, not_before = GREATEST(not_before, $2) WHERE id = $1").bind(id).bind(not_before).execute(pool).await?;
    Ok(())
}

/// One waiting delivery.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Waiting {
    pub id: Uuid,
    pub event_id: i64,
    pub batch: Option<Uuid>,
    pub attempts: i32,
    pub created_at: DateTime<Utc>,
    pub first_attempt_at: Option<DateTime<Utc>>,
    pub next_attempt_at: DateTime<Utc>,
}

/// What waits for a target, in order; a message that was tried before first.
pub async fn waiting(pool: &PgPool, target: Uuid) -> Result<Vec<Waiting>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, event_id, batch, attempts, created_at, first_attempt_at, next_attempt_at FROM notify_deliveries \
         WHERE target_id = $1 AND status IN ('waiting', 'sending') ORDER BY batch IS NULL, first_attempt_at, batch, event_id LIMIT 500",
    )
    .bind(target)
    .fetch_all(pool)
    .await?)
}

/// These rows are one message now, being sent for the `attempts`-th time.
pub async fn start_batch(pool: &PgPool, ids: &[Uuid], batch: Uuid, now: DateTime<Utc>) -> Result<(), DbError> {
    sqlx::query("UPDATE notify_deliveries SET batch = $2, status = 'sending', attempts = attempts + 1, first_attempt_at = COALESCE(first_attempt_at, $3) WHERE id = ANY($1)")
        .bind(ids)
        .bind(batch)
        .bind(now)
        .execute(pool)
        .await?;
    Ok(())
}

/// The end of deliveries: `sent`, `failed` or `skipped`.
pub async fn finish(pool: &PgPool, ids: &[Uuid], status: &str, code: Option<i32>, error: Option<&str>) -> Result<(), DbError> {
    sqlx::query("UPDATE notify_deliveries SET status = $2, response_code = $3, error = $4, finished_at = now() WHERE id = ANY($1)")
        .bind(ids)
        .bind(status)
        .bind(code)
        .bind(error)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn postpone(pool: &PgPool, ids: &[Uuid], until: DateTime<Utc>, code: Option<i32>, error: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE notify_deliveries SET status = 'waiting', next_attempt_at = $2, response_code = $3, error = $4 WHERE id = ANY($1)")
        .bind(ids)
        .bind(until)
        .bind(code)
        .bind(error)
        .execute(pool)
        .await?;
    Ok(())
}

/// A message arrived: the target works.
pub async fn target_ok(pool: &PgPool, id: Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE notify_targets SET failures = 0, paused_at = NULL, last_ok_at = now(), last_error = NULL WHERE id = $1").bind(id).execute(pool).await?;
    Ok(())
}

/// A message did not arrive. `true`: this paused the target.
pub async fn target_failed(pool: &PgPool, id: Uuid, error: &str, pause_after: i32, now: DateTime<Utc>) -> Result<bool, DbError> {
    let paused: Option<bool> = sqlx::query_scalar(
        "WITH before AS (SELECT id, paused_at FROM notify_targets WHERE id = $1 FOR UPDATE) \
         UPDATE notify_targets t SET failures = t.failures + 1, last_error_at = $4, last_error = $2, \
                paused_at = CASE WHEN t.paused_at IS NULL AND t.failures + 1 >= $3 THEN $4 ELSE t.paused_at END \
         FROM before b WHERE t.id = b.id RETURNING b.paused_at IS NULL AND t.paused_at IS NOT NULL",
    )
    .bind(id)
    .bind(error)
    .bind(pause_after)
    .bind(now)
    .fetch_optional(pool)
    .await?;
    Ok(paused.unwrap_or(false))
}

/// The administrator starts a paused target again: everything waiting is due.
pub async fn resume(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    let found = sqlx::query("UPDATE notify_targets SET failures = 0, paused_at = NULL, not_before = NULL WHERE id = $1").bind(id).execute(&mut *tx).await?.rows_affected() > 0;
    sqlx::query("UPDATE notify_deliveries SET next_attempt_at = now() WHERE target_id = $1 AND status = 'waiting'").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(found)
}

/// The last moment at or before `now` when the clock in `timezone` showed
/// `minute` (of the day).
pub async fn last_moment(pool: &PgPool, now: DateTime<Utc>, timezone: &str, minute: i32) -> Result<DateTime<Utc>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT max(at) FROM (SELECT ((($1 AT TIME ZONE $2)::date - d + make_interval(mins => $3)) AT TIME ZONE $2) AS at FROM generate_series(0, 1) d) x WHERE at <= $1",
    )
    .bind(now)
    .bind(timezone)
    .bind(minute)
    .fetch_one(pool)
    .await?)
}

// --- The log --------------------------------------------------------------------------------------------------

/// One line of the delivery log.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = NotifyDelivery)]
pub struct Delivery {
    pub id: Uuid,
    pub target_id: Uuid,
    pub target: String,
    pub event_id: i64,
    pub event_type: String,
    pub title: String,
    /// `waiting`, `sending`, `sent`, `failed`, `skipped`.
    pub status: String,
    pub attempts: i32,
    pub response_code: Option<i32>,
    /// A code (`timeout`, `blocked_address`) or what the service answered,
    /// without addresses and tokens.
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub next_attempt_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

pub async fn log(pool: &PgPool, target: Option<Uuid>, status: Option<&str>, before: Option<(DateTime<Utc>, Uuid)>, limit: i64) -> Result<Vec<Delivery>, DbError> {
    Ok(sqlx::query_as(
        "SELECT d.id, d.target_id, t.name AS target, d.event_id, d.event_type, d.title, d.status, d.attempts, d.response_code, d.error, d.created_at, d.next_attempt_at, d.finished_at \
         FROM notify_deliveries d JOIN notify_targets t ON t.id = d.target_id \
         WHERE ($1::uuid IS NULL OR d.target_id = $1) AND ($2::text IS NULL OR d.status = $2) AND ($3::timestamptz IS NULL OR (d.created_at, d.id) < ($3, $4)) \
         ORDER BY d.created_at DESC, d.id DESC LIMIT $5",
    )
    .bind(target)
    .bind(status)
    .bind(before.map(|b| b.0))
    .bind(before.map(|b| b.1))
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// Sends a finished delivery again, on its own.
pub async fn retry(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "UPDATE notify_deliveries SET status = 'waiting', attempts = 0, batch = NULL, next_attempt_at = now(), created_at = now(), first_attempt_at = NULL, finished_at = NULL, error = NULL, response_code = NULL \
         WHERE id = $1 AND status IN ('failed', 'skipped', 'waiting', 'sent')",
    )
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}

/// Removes a line; a delivery that is still waiting is not sent any more.
pub async fn delete_delivery(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("DELETE FROM notify_deliveries WHERE id = $1 AND status <> 'sending'").bind(id).execute(pool).await?.rows_affected() > 0)
}

pub async fn prune_log(pool: &PgPool, days: i32) -> Result<u64, DbError> {
    Ok(sqlx::query("DELETE FROM notify_deliveries WHERE status IN ('sent', 'failed', 'skipped') AND created_at < now() - make_interval(days => $1)").bind(days).execute(pool).await?.rows_affected())
}

/// Numbers for the panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = IntegrationNumbers)]
pub struct Numbers {
    /// API keys that work now.
    pub api_keys: i64,
    pub targets: i64,
    /// Switched on and not paused.
    pub targets_active: i64,
    pub targets_paused: i64,
    pub waiting: i64,
    pub sent_24h: i64,
    pub failed_24h: i64,
}

pub async fn numbers(pool: &PgPool) -> Result<Numbers, DbError> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM api_keys WHERE expires_at IS NULL OR expires_at > now()) AS api_keys, \
                (SELECT count(*) FROM notify_targets) AS targets, \
                (SELECT count(*) FROM notify_targets WHERE enabled AND paused_at IS NULL) AS targets_active, \
                (SELECT count(*) FROM notify_targets WHERE enabled AND paused_at IS NOT NULL) AS targets_paused, \
                (SELECT count(*) FROM notify_deliveries WHERE status IN ('waiting', 'sending')) AS waiting, \
                (SELECT count(*) FROM notify_deliveries WHERE status = 'sent' AND finished_at > now() - interval '24 hours') AS sent_24h, \
                (SELECT count(*) FROM notify_deliveries WHERE status = 'failed' AND finished_at > now() - interval '24 hours') AS failed_24h",
    )
    .fetch_one(pool)
    .await?)
}

/// `(name, since, error)` of the paused targets, for the alert in the panel.
pub async fn paused(pool: &PgPool) -> Result<Vec<(String, DateTime<Utc>, Option<String>)>, DbError> {
    Ok(sqlx::query_as("SELECT name, paused_at, last_error FROM notify_targets WHERE enabled AND paused_at IS NOT NULL ORDER BY paused_at").fetch_all(pool).await?)
}

// --- The webhooks of migration 0010 -----------------------------------------------------------------------------

/// `(id, name, address, kind, enabled)` of a webhook not moved yet.
pub type OldWebhook = (Uuid, String, String, String, bool);

pub async fn old_webhooks(pool: &PgPool) -> Result<Vec<OldWebhook>, DbError> {
    Ok(sqlx::query_as("SELECT id, name, url, destination_type, enabled FROM webhook_endpoints ORDER BY created_at").fetch_all(pool).await?)
}

/// The old row (its address in plain text) goes once its target is there.
pub async fn forget_old_webhook(pool: &PgPool, id: Uuid) -> Result<(), DbError> {
    sqlx::query("DELETE FROM webhook_endpoints w WHERE id = $1 AND EXISTS (SELECT 1 FROM notify_targets t WHERE t.id = w.id)").bind(id).execute(pool).await?;
    Ok(())
}
