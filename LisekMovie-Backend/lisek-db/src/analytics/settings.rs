//! Statistics settings (time zone, anonymising, retention), saved
//! filter views, server resource samples and simple alerts.

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::{Filter, rollup_from, sql};
use crate::{DbError, PgPool};

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StatsSettings {
    /// Set by the admin; `None`: the server's zone.
    pub timezone: Option<String>,
    pub anonymize: bool,
    pub retention_days: Option<i32>,
}

pub async fn get(pool: &PgPool) -> Result<StatsSettings, DbError> {
    let row: Option<(Option<String>, bool, Option<i32>)> =
        sqlx::query_as("SELECT stats_timezone, stats_anonymize, stats_retention_days FROM server_settings WHERE id")
            .fetch_optional(pool)
            .await?;
    let (timezone, anonymize, retention_days) = row.unwrap_or((None, false, None));
    Ok(StatsSettings { timezone, anonymize, retention_days })
}

pub async fn set(pool: &PgPool, s: &StatsSettings) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO server_settings (id, stats_timezone, stats_anonymize, stats_retention_days) VALUES (true, $1, $2, $3) \
         ON CONFLICT (id) DO UPDATE SET stats_timezone = $1, stats_anonymize = $2, stats_retention_days = $3",
    )
    .bind(&s.timezone)
    .bind(s.anonymize)
    .bind(s.retention_days)
    .execute(pool)
    .await?;
    Ok(())
}

/// `true` when PostgreSQL knows `name` as a time zone.
pub async fn valid_timezone(pool: &PgPool, name: &str) -> bool {
    if name.is_empty() || name.len() > 64 {
        return false;
    }
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap_or(false)
}

// --- Saved views ------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct SavedView {
    pub id: Uuid,
    pub name: String,
    pub query: String,
    pub created_at: DateTime<Utc>,
}

pub async fn views(pool: &PgPool, user_id: Uuid) -> Result<Vec<SavedView>, DbError> {
    Ok(sqlx::query_as("SELECT id, name, query, created_at FROM stats_saved_views WHERE user_id = $1 ORDER BY created_at")
        .bind(user_id)
        .fetch_all(pool)
        .await?)
}

pub async fn add_view(pool: &PgPool, user_id: Uuid, name: &str, query: &str) -> Result<SavedView, DbError> {
    Ok(sqlx::query_as(
        "INSERT INTO stats_saved_views (user_id, name, query) VALUES ($1, $2, $3) RETURNING id, name, query, created_at",
    )
    .bind(user_id)
    .bind(name)
    .bind(query)
    .fetch_one(pool)
    .await?)
}

pub async fn count_views(pool: &PgPool, user_id: Uuid) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM stats_saved_views WHERE user_id = $1").bind(user_id).fetch_one(pool).await?)
}

pub async fn delete_view(pool: &PgPool, user_id: Uuid, id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("DELETE FROM stats_saved_views WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user_id)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

// --- Server samples -----------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Sample {
    pub at: DateTime<Utc>,
    pub cpu_percent: Option<f32>,
    pub mem_used_bytes: Option<i64>,
    pub mem_total_bytes: Option<i64>,
    pub disk_used_bytes: Option<i64>,
    pub disk_total_bytes: Option<i64>,
    pub ffmpeg_processes: Option<i32>,
    pub tx_bytes_per_second: Option<f64>,
    pub rx_bytes_per_second: Option<f64>,
}

pub async fn add_sample(pool: &PgPool, s: &Sample) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO stats_server_samples (at, cpu_percent, mem_used_bytes, mem_total_bytes, disk_used_bytes, disk_total_bytes, \
            ffmpeg_processes, tx_bytes_per_second, rx_bytes_per_second) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) ON CONFLICT (at) DO NOTHING",
    )
    .bind(s.at)
    .bind(s.cpu_percent)
    .bind(s.mem_used_bytes)
    .bind(s.mem_total_bytes)
    .bind(s.disk_used_bytes)
    .bind(s.disk_total_bytes)
    .bind(s.ffmpeg_processes)
    .bind(s.tx_bytes_per_second)
    .bind(s.rx_bytes_per_second)
    .execute(pool)
    .await?;
    Ok(())
}

/// Samples in the range, averaged into at most ~`points` buckets
/// (peaks: the maximum of the ffmpeg count and of the bandwidth).
pub async fn samples(pool: &PgPool, from: DateTime<Utc>, to: DateTime<Utc>, points: i64) -> Result<Vec<Sample>, DbError> {
    let step = ((to - from).num_seconds() / points.max(1)).max(60);
    Ok(sqlx::query_as(
        "SELECT to_timestamp(floor(extract(epoch FROM at) / $3) * $3) AS at, avg(cpu_percent)::real AS cpu_percent, \
                avg(mem_used_bytes)::int8 AS mem_used_bytes, max(mem_total_bytes) AS mem_total_bytes, \
                max(disk_used_bytes) AS disk_used_bytes, max(disk_total_bytes) AS disk_total_bytes, \
                max(ffmpeg_processes) AS ffmpeg_processes, max(tx_bytes_per_second) AS tx_bytes_per_second, \
                max(rx_bytes_per_second) AS rx_bytes_per_second \
         FROM stats_server_samples WHERE at >= $1 AND at < $2 GROUP BY 1 ORDER BY 1",
    )
    .bind(from)
    .bind(to)
    .bind(step as f64)
    .fetch_all(pool)
    .await?)
}

// --- Alerts ---------------------------------------------------------------------

/// Something worth a look. `code` names the rule; numbers in `values`.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Alert {
    /// `transcode_spike`, `inactive_users`, `idle_library`.
    pub code: String,
    /// `warning` or `info`.
    pub level: String,
    pub values: serde_json::Value,
}

/// Simple rules over the last days (independent of the page's range):
/// - transcoding in the last 24 h is at least twice the share of the 7
///   days before, and over 20 %;
/// - accounts active in the 30 days before the last 14, but not since;
/// - libraries with titles and no activity in 30 days.
pub async fn alerts(pool: &PgPool, timezone: &str) -> Result<Vec<Alert>, DbError> {
    let mut out = Vec::new();
    let (recent, recent_all, before, before_all): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(sum(sessions) FILTER (WHERE play_method = 'transcode' AND bucket >= now() - interval '1 day'), 0)::int8, \
                COALESCE(sum(sessions) FILTER (WHERE bucket >= now() - interval '1 day'), 0)::int8, \
                COALESCE(sum(sessions) FILTER (WHERE play_method = 'transcode' AND bucket < now() - interval '1 day'), 0)::int8, \
                COALESCE(sum(sessions) FILTER (WHERE bucket < now() - interval '1 day'), 0)::int8 \
         FROM stats_hourly WHERE bucket >= now() - interval '8 days' AND kind IN ('movie', 'episode', 'concert')",
    )
    .fetch_one(pool)
    .await?;
    let share = |part: i64, all: i64| if all > 0 { part as f64 / all as f64 } else { 0.0 };
    let (now_share, before_share) = (share(recent, recent_all), share(before, before_all));
    if recent_all >= 5 && now_share > 0.2 && now_share >= 2.0 * before_share.max(0.05) {
        out.push(Alert {
            code: "transcode_spike".into(),
            level: "warning".into(),
            values: serde_json::json!({ "percent": (now_share * 100.0).round(), "before": (before_share * 100.0).round(), "sessions": recent_all }),
        });
    }
    let inactive: Vec<String> = sqlx::query_scalar(
        "SELECT u.username FROM users u WHERE NOT u.disabled \
           AND EXISTS (SELECT 1 FROM stats_hourly h WHERE h.user_id = u.id AND h.bucket >= now() - interval '44 days' AND h.bucket < now() - interval '14 days') \
           AND NOT EXISTS (SELECT 1 FROM stats_hourly h WHERE h.user_id = u.id AND h.bucket >= now() - interval '14 days') \
         ORDER BY u.username LIMIT 20",
    )
    .fetch_all(pool)
    .await?;
    if !inactive.is_empty() {
        out.push(Alert {
            code: "inactive_users".into(),
            level: "info".into(),
            values: serde_json::json!({ "count": inactive.len(), "users": inactive, "days": 14 }),
        });
    }
    let idle: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT l.id, l.name FROM libraries l WHERE l.created_at < now() - interval '30 days' \
           AND NOT EXISTS (SELECT 1 FROM stats_hourly h WHERE h.library_key = l.id AND h.bucket >= now() - interval '30 days') \
           AND (EXISTS (SELECT 1 FROM media_items m WHERE m.library_id = l.id) OR EXISTS (SELECT 1 FROM music_tracks t WHERE t.library_id = l.id) \
                OR EXISTS (SELECT 1 FROM audiobooks b WHERE b.library_id = l.id) OR EXISTS (SELECT 1 FROM ebooks b WHERE b.library_id = l.id) \
                OR EXISTS (SELECT 1 FROM live_channels c WHERE c.library_id = l.id)) \
         ORDER BY l.sort_order",
    )
    .fetch_all(pool)
    .await?;
    for (id, name) in idle {
        out.push(Alert {
            code: "idle_library".into(),
            level: "info".into(),
            values: serde_json::json!({ "library_id": id, "name": name, "days": 30 }),
        });
    }
    let _ = timezone;
    Ok(out)
}

/// Distinct values of a dimension seen in the range (filter choices).
pub async fn seen_values(pool: &PgPool, f: &Filter, column: &str) -> Result<Vec<String>, DbError> {
    let column = match column {
        "platform" => "h.platform",
        "device_type" => "h.device_type",
        "browser" => "h.browser",
        _ => return Ok(Vec::new()),
    };
    let mut all = f.clone();
    all.platforms.clear();
    all.device_types.clear();
    all.browsers.clear();
    all.methods.clear();
    Ok(super::bind_filter!(
        sqlx::query_scalar::<_, String>(sql(format!(
            "SELECT DISTINCT {column} FROM {} WHERE true ORDER BY 1",
            rollup_from(&all, false)
        ))),
        all
    )
    .fetch_all(pool)
    .await?)
}

// --- Small lookups for the server ------------------------------------------------

/// Length of an audiobook (0 when unknown).
pub async fn audiobook_duration(pool: &PgPool, id: Uuid) -> Result<f64, DbError> {
    Ok(sqlx::query_scalar::<_, f64>("SELECT duration_seconds FROM audiobooks WHERE id = $1").bind(id).fetch_optional(pool).await?.unwrap_or(0.0))
}

/// Length of a track (0 when unknown).
pub async fn track_duration(pool: &PgPool, id: Uuid) -> Result<f64, DbError> {
    Ok(sqlx::query_scalar::<_, Option<f64>>("SELECT duration_seconds FROM music_tracks WHERE id = $1").bind(id).fetch_optional(pool).await?.flatten().unwrap_or(0.0))
}

/// Midnight of a local date in `timezone`.
pub async fn local_midnight(pool: &PgPool, day: chrono::NaiveDate, timezone: &str) -> Result<DateTime<Utc>, DbError> {
    Ok(sqlx::query_scalar("SELECT $1::date::timestamp AT TIME ZONE $2").bind(day).bind(timezone).fetch_one(pool).await?)
}

/// Today in `timezone`.
pub async fn today(pool: &PgPool, timezone: &str) -> Result<chrono::NaiveDate, DbError> {
    Ok(sqlx::query_scalar("SELECT (now() AT TIME ZONE $1)::date").bind(timezone).fetch_one(pool).await?)
}

/// Remuxing / transcoding video sessions going on now.
pub async fn running_transcodes(pool: &PgPool) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM playback_sessions WHERE play_method <> 'direct_play' AND ended_at IS NULL AND last_heartbeat_at > now() - interval '2 minutes'",
    )
    .fetch_one(pool)
    .await?)
}

pub async fn tv_channel_count(pool: &PgPool) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM tv_channels").fetch_one(pool).await?)
}

/// Every account for the user filter.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct OptionUser {
    pub id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub disabled: bool,
}

pub async fn option_users(pool: &PgPool) -> Result<Vec<OptionUser>, DbError> {
    Ok(sqlx::query_as("SELECT id, username, avatar_version, disabled FROM users ORDER BY lower(username)").fetch_all(pool).await?)
}
