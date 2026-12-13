//! Keeping the aggregates up to date, and the retention of sessions.
//!
//! `refresh` runs every minute: it finds the hours (UTC) and local days
//! of every session that reported since the previous run — a few minutes
//! back, so a session that stopped reporting is counted once more after
//! it turned "abandoned" — and rebuilds just those hours and days from
//! the sessions. The first run builds everything.

use chrono::{DateTime, NaiveDate, Utc};

use super::{MIN_PLAY_SECONDS, NO_LIBRARY, sql};
use crate::{DbError, PgPool};

/// What one refresh did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    pub hours: usize,
    pub days: usize,
    /// Bumped whenever anything changed: caches key on it.
    pub generation: i64,
}

/// Current aggregate generation (caches compare it).
pub async fn generation(pool: &PgPool) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar("SELECT generation FROM stats_rollup_state WHERE id").fetch_one(pool).await?)
}

/// Rebuilds the hours and days touched since the last run.
pub async fn refresh(pool: &PgPool, timezone: &str) -> Result<Refreshed, DbError> {
    let mut tx = pool.begin().await?;
    // One refresh at a time (two server instances, or a test).
    let (watermark, stored_tz, generation): (DateTime<Utc>, String, i64) = sqlx::query_as(
        "SELECT CASE WHEN watermark = '-infinity' THEN '1970-01-01'::timestamptz ELSE watermark END, timezone, generation \
         FROM stats_rollup_state WHERE id FOR UPDATE",
    )
    .fetch_one(&mut *tx)
    .await?;
    let started: DateTime<Utc> = sqlx::query_scalar("SELECT now()").fetch_one(&mut *tx).await?;
    let tz_changed = stored_tz != timezone;
    if tz_changed {
        // Days in the new zone: rebuilt from the sessions still kept
        // (older days stay as they were counted).
        for table in ["stats_daily_items", "stats_daily"] {
            sqlx::query(sql(format!(
                "DELETE FROM {table} WHERE day >= COALESCE((SELECT (min(started_at) AT TIME ZONE $1)::date - 1 FROM stat_sessions), 'infinity'::date)"
            )))
            .bind(timezone)
            .execute(&mut *tx)
            .await?;
        }
    }

    let since = watermark - chrono::TimeDelta::minutes(3);
    let hours: Vec<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT DISTINCT date_trunc('hour', started_at) FROM playback_sessions WHERE last_heartbeat_at >= $1 \
         UNION SELECT DISTINCT date_trunc('hour', started_at) FROM activity_sessions WHERE last_heartbeat_at >= $1",
    )
    .bind(since)
    .fetch_all(&mut *tx)
    .await?;
    let mut days: Vec<NaiveDate> = sqlx::query_scalar(
        "SELECT DISTINCT (h AT TIME ZONE $2)::date FROM unnest($1::timestamptz[]) h \
         UNION SELECT DISTINCT ((h + interval '59 minutes 59 seconds') AT TIME ZONE $2)::date FROM unnest($1::timestamptz[]) h",
    )
    .bind(&hours)
    .bind(timezone)
    .fetch_all(&mut *tx)
    .await?;
    if tz_changed {
        let all: Vec<NaiveDate> = sqlx::query_scalar("SELECT DISTINCT (started_at AT TIME ZONE $1)::date FROM stat_sessions")
            .bind(timezone)
            .fetch_all(&mut *tx)
            .await?;
        days.extend(all);
        days.sort_unstable();
        days.dedup();
    }

    if !hours.is_empty() {
        sqlx::query("DELETE FROM stats_hourly WHERE bucket = ANY($1)").bind(&hours).execute(&mut *tx).await?;
        sqlx::query(sql(format!(
            "INSERT INTO stats_hourly (bucket, user_id, library_key, kind, platform, device_type, browser, play_method, app, seconds, sessions, plays, completed) \
             SELECT date_trunc('hour', s.started_at), s.user_id, COALESCE(s.library_id, {NO_LIBRARY}), s.kind, s.platform, s.device_type, \
                    COALESCE(s.browser, 'unknown'), s.play_method, s.app, sum(s.active_seconds), count(*), \
                    count(*) FILTER (WHERE s.active_seconds >= {MIN_PLAY_SECONDS}), count(*) FILTER (WHERE s.completed) \
             FROM stat_sessions s \
             WHERE s.started_at >= (SELECT min(h) FROM unnest($1::timestamptz[]) h) \
               AND s.started_at < (SELECT max(h) FROM unnest($1::timestamptz[]) h) + interval '1 hour' \
               AND date_trunc('hour', s.started_at) = ANY($1) AND s.active_seconds > 0 \
             GROUP BY 1, 2, 3, 4, 5, 6, 7, 8, 9"
        )))
        .bind(&hours)
        .execute(&mut *tx)
        .await?;
    }
    if !days.is_empty() {
        sqlx::query("DELETE FROM stats_daily_items WHERE day = ANY($1)").bind(&days).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM stats_daily WHERE day = ANY($1)").bind(&days).execute(&mut *tx).await?;
        sqlx::query(sql(format!(
            "INSERT INTO stats_daily (day, user_id, library_key, kind, platform, device_type, browser, play_method, app, seconds, sessions, plays, completed, last_at) \
             SELECT (s.started_at AT TIME ZONE $2)::date, s.user_id, COALESCE(s.library_id, {NO_LIBRARY}), s.kind, s.platform, s.device_type, \
                    COALESCE(s.browser, 'unknown'), s.play_method, s.app, sum(s.active_seconds), count(*), \
                    count(*) FILTER (WHERE s.active_seconds >= {MIN_PLAY_SECONDS}), count(*) FILTER (WHERE s.completed), max(s.last_heartbeat_at) \
             FROM stat_sessions s \
             WHERE s.started_at >= ((SELECT min(d) FROM unnest($1::date[]) d)::timestamp AT TIME ZONE $2) \
               AND s.started_at < (((SELECT max(d) FROM unnest($1::date[]) d) + 1)::timestamp AT TIME ZONE $2) \
               AND (s.started_at AT TIME ZONE $2)::date = ANY($1) AND s.active_seconds > 0 \
             GROUP BY 1, 2, 3, 4, 5, 6, 7, 8, 9"
        )))
        .bind(&days)
        .bind(timezone)
        .execute(&mut *tx)
        .await?;
        sqlx::query(sql(format!(
            "INSERT INTO stats_daily_items (day, user_id, library_key, kind, subject_id, group_id, seconds, sessions, plays, completed, abandoned, last_at) \
             SELECT (s.started_at AT TIME ZONE $2)::date, s.user_id, COALESCE(min(s.library_id::text)::uuid, {NO_LIBRARY}), s.kind, s.subject_id, \
                    min(s.group_id::text)::uuid, sum(s.active_seconds), count(*), \
                    count(*) FILTER (WHERE s.active_seconds >= {MIN_PLAY_SECONDS}), count(*) FILTER (WHERE s.completed), \
                    count(*) FILTER (WHERE NOT s.completed AND (s.ended_at IS NOT NULL OR s.last_heartbeat_at <= now() - interval '2 minutes')), \
                    max(s.last_heartbeat_at) \
             FROM stat_sessions s \
             WHERE s.started_at >= ((SELECT min(d) FROM unnest($1::date[]) d)::timestamp AT TIME ZONE $2) \
               AND s.started_at < (((SELECT max(d) FROM unnest($1::date[]) d) + 1)::timestamp AT TIME ZONE $2) \
               AND (s.started_at AT TIME ZONE $2)::date = ANY($1) AND s.active_seconds > 0 \
             GROUP BY 1, 2, 4, 5"
        )))
        .bind(&days)
        .bind(timezone)
        .execute(&mut *tx)
        .await?;
    }
    let changed = !hours.is_empty() || !days.is_empty() || tz_changed;
    let generation: i64 = sqlx::query_scalar(
        "UPDATE stats_rollup_state SET watermark = $1, timezone = $2, generation = generation + $3::int RETURNING generation",
    )
    .bind(started)
    .bind(timezone)
    .bind(i32::from(changed))
    .fetch_one(&mut *tx)
    .await
    .unwrap_or(generation);
    tx.commit().await?;
    Ok(Refreshed { hours: hours.len(), days: days.len(), generation })
}

/// What the retention removed.
#[derive(Debug, Clone, Default)]
pub struct Pruned {
    pub sessions: u64,
    pub samples: u64,
}

/// Deletes finished sessions older than `days` (the aggregates keep
/// them), and server samples older than 90 days.
pub async fn prune(pool: &PgPool, days: Option<i32>) -> Result<Pruned, DbError> {
    let mut pruned = Pruned::default();
    if let Some(days) = days.filter(|d| *d >= 30) {
        let cutoff = format!("now() - make_interval(days => {days})");
        // Rolled up first: the hours and days of these sessions are already
        // in the aggregates, which a refresh never rebuilds from nothing.
        pruned.sessions += sqlx::query(sql(format!(
            "DELETE FROM playback_sessions WHERE started_at < {cutoff} AND (ended_at IS NOT NULL OR last_heartbeat_at < now() - interval '1 day')"
        )))
        .execute(pool)
        .await?
        .rows_affected();
        pruned.sessions += sqlx::query(sql(format!(
            "DELETE FROM activity_sessions WHERE started_at < {cutoff} AND (ended_at IS NOT NULL OR last_heartbeat_at < now() - interval '1 day')"
        )))
        .execute(pool)
        .await?
        .rows_affected();
    }
    pruned.samples = sqlx::query("DELETE FROM stats_server_samples WHERE at < now() - interval '90 days'")
        .execute(pool)
        .await?
        .rows_affected();
    Ok(pruned)
}
