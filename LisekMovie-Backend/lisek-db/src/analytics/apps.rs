//! Faza 37: applications and devices — which app viewing comes from, which
//! versions are in use (and how fast new ones are adopted), systems and
//! architectures, and which app needs transcoding.

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::{Breakdown, Filter, Granularity, bind_filter, rollup_from, sql, where_raw};
use crate::{DbError, PgPool};

/// Time and sessions per application (from the aggregates).
pub async fn by_app(pool: &PgPool, f: &Filter) -> Result<Vec<Breakdown>, DbError> {
    let q = sql(format!(
        "SELECT h.app AS key, sum(h.seconds)::float8 AS seconds, sum(h.sessions)::int8 AS sessions, count(DISTINCT h.user_id) AS users \
         FROM {} WHERE true GROUP BY 1 ORDER BY 2 DESC",
        rollup_from(f, false)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Breakdown>(q), f).fetch_all(pool).await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct AppMethod {
    pub app: String,
    /// `direct_play`, `remux`, `transcode`.
    pub method: String,
    pub seconds: f64,
    pub sessions: i64,
}

/// Direct play vs remux vs transcoding per application (video only).
pub async fn methods_by_app(pool: &PgPool, f: &Filter) -> Result<Vec<AppMethod>, DbError> {
    let q = sql(format!(
        "SELECT h.app, h.play_method AS method, sum(h.seconds)::float8 AS seconds, sum(h.sessions)::int8 AS sessions \
         FROM {} WHERE h.kind IN ('movie', 'episode', 'concert') GROUP BY 1, 2 ORDER BY 1, 2",
        rollup_from(f, false)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, AppMethod>(q), f).fetch_all(pool).await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct AppReason {
    pub app: String,
    pub reason: String,
    pub sessions: i64,
}

/// Why each application got a transcode or remux (video sessions).
pub async fn reasons_by_app(pool: &PgPool, f: &Filter) -> Result<Vec<AppReason>, DbError> {
    let q = sql(format!(
        "SELECT s.app, r.reason, count(*) AS sessions \
         FROM stat_sessions s CROSS JOIN LATERAL unnest(COALESCE(NULLIF(s.transcode_reasons, '{{}}'), ARRAY['unknown'])) AS r(reason) \
         WHERE {} AND s.kind IN ('movie', 'episode', 'concert') AND s.play_method <> 'direct_play' \
         GROUP BY 1, 2 ORDER BY 1, 3 DESC",
        where_raw()
    ));
    Ok(bind_filter!(sqlx::query_as::<_, AppReason>(q), f).fetch_all(pool).await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct AppVersion {
    pub app: String,
    pub version: String,
    pub devices: i64,
    pub users: i64,
    pub last_seen: DateTime<Utc>,
}

/// Devices seen in the range, by application and version (the user filter
/// applies; content filters do not — a device is not a title).
pub async fn versions(pool: &PgPool, f: &Filter) -> Result<Vec<AppVersion>, DbError> {
    Ok(sqlx::query_as(
        "SELECT d.app, COALESCE(d.app_version, '') AS version, count(*) AS devices, count(DISTINCT d.user_id) AS users, max(d.last_seen_at) AS last_seen \
         FROM devices d WHERE d.last_seen_at >= $1 AND d.first_seen_at < $2 \
           AND (cardinality($3::uuid[]) = 0 OR d.user_id = ANY($3)) AND (cardinality($4::text[]) = 0 OR d.app = ANY($4)) \
         GROUP BY 1, 2 ORDER BY 1, 3 DESC",
    )
    .bind(f.from)
    .bind(f.to)
    .bind(&f.users)
    .bind(&f.apps)
    .fetch_all(pool)
    .await?)
}

/// Devices seen in the range by `what`: `arch`, `os` (system and its
/// version) or `platform`.
pub async fn device_breakdown(pool: &PgPool, f: &Filter, what: &str) -> Result<Vec<Breakdown>, DbError> {
    let expr = match what {
        "arch" => "COALESCE(d.arch, 'unknown')",
        "os" => "d.platform || COALESCE(' ' || d.os_version, '')",
        "platform" => "d.platform",
        _ => return Ok(Vec::new()),
    };
    let q = sql(format!(
        "SELECT {expr} AS key, 0::float8 AS seconds, count(*) AS sessions, count(DISTINCT d.user_id) AS users \
         FROM devices d WHERE d.last_seen_at >= $1 AND d.first_seen_at < $2 \
           AND (cardinality($3::uuid[]) = 0 OR d.user_id = ANY($3)) AND (cardinality($4::text[]) = 0 OR d.app = ANY($4)) \
         GROUP BY 1 ORDER BY 3 DESC LIMIT 30"
    ));
    Ok(sqlx::query_as(q).bind(f.from).bind(f.to).bind(&f.users).bind(&f.apps).fetch_all(pool).await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct AdoptionPoint {
    pub bucket: chrono::NaiveDateTime,
    pub app: String,
    pub version: String,
    /// Devices that played something with this version in the bucket.
    pub devices: i64,
}

/// Versions in use over time (sessions that played; native apps only).
pub async fn adoption(pool: &PgPool, f: &Filter, g: Granularity) -> Result<Vec<AdoptionPoint>, DbError> {
    let q = sql(format!(
        "SELECT date_trunc('{g}', s.started_at AT TIME ZONE $11::text) AS bucket, s.app, COALESCE(s.app_version, '') AS version, \
                count(DISTINCT COALESCE(s.device_ref::text, s.user_id::text)) AS devices \
         FROM stat_sessions s WHERE {} AND s.app NOT IN ('web', 'unknown') AND s.app_version IS NOT NULL \
         GROUP BY 1, 2, 3 ORDER BY 1, 2, 3",
        where_raw(),
        g = g.as_str()
    ));
    Ok(bind_filter!(sqlx::query_as::<_, AdoptionPoint>(q), f).fetch_all(pool).await?)
}

/// Activity per application over time (from the aggregates).
pub async fn over_time(pool: &PgPool, f: &Filter, g: Granularity) -> Result<Vec<super::overview::Point>, DbError> {
    let q = sql(format!(
        "SELECT date_trunc('{}', h.bucket AT TIME ZONE $11::text) AS bucket, h.app AS key, sum(h.seconds)::float8 AS seconds, \
                sum(h.sessions)::int8 AS sessions, count(DISTINCT h.user_id) AS users \
         FROM {} WHERE true GROUP BY 1, 2 ORDER BY 1, 2",
        g.as_str(),
        rollup_from(f, g == Granularity::Hour)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, super::overview::Point>(q), f).fetch_all(pool).await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct UserDevice {
    pub device_id: Option<Uuid>,
    pub app: String,
    pub platform: String,
    pub name: Option<String>,
    pub app_version: Option<String>,
    pub seconds: f64,
    pub sessions: i64,
    pub last_at: Option<DateTime<Utc>>,
}

/// Which applications and devices an account used in the range, most used
/// first (the first is its favourite device).
pub async fn user_devices(pool: &PgPool, f: &Filter, user_id: Uuid) -> Result<Vec<UserDevice>, DbError> {
    let q = sql(format!(
        "SELECT s.device_ref AS device_id, s.app, COALESCE(d.platform, min(s.platform)) AS platform, \
                COALESCE(NULLIF(d.name, ''), d.reported_name) AS name, COALESCE(d.app_version, max(s.app_version)) AS app_version, \
                sum(s.active_seconds)::float8 AS seconds, count(*) AS sessions, max(s.last_heartbeat_at) AS last_at \
         FROM stat_sessions s LEFT JOIN devices d ON d.id = s.device_ref \
         WHERE {} AND s.user_id = $13 \
         GROUP BY s.device_ref, s.app, d.platform, d.name, d.reported_name, d.app_version ORDER BY seconds DESC LIMIT 20",
        where_raw()
    ));
    Ok(bind_filter!(sqlx::query_as::<_, UserDevice>(q), f).bind(user_id).fetch_all(pool).await?)
}
