//! Overview: totals with the previous period, time series by kind,
//! active users, the weekday × hour heat map, what is playing now.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::{Filter, Granularity, bind_filter, rollup_from, sql};
use crate::{DbError, PgPool};

#[derive(Debug, Clone, Default, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Kpis {
    pub seconds: f64,
    pub sessions: i64,
    pub plays: i64,
    pub completed: i64,
    /// Different accounts with any activity.
    pub users: i64,
}

pub async fn kpis(pool: &PgPool, f: &Filter) -> Result<Kpis, DbError> {
    let q = sql(format!(
        "SELECT COALESCE(sum(h.seconds), 0)::float8 AS seconds, COALESCE(sum(h.sessions), 0)::int8 AS sessions, \
                COALESCE(sum(h.plays), 0)::int8 AS plays, COALESCE(sum(h.completed), 0)::int8 AS completed, \
                count(DISTINCT h.user_id) AS users FROM {} WHERE true",
        rollup_from(f, false)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Kpis>(q), f).fetch_one(pool).await?)
}

/// Start of a bucket in the statistics zone, as a SQL expression over a
/// UTC timestamp column.
fn bucket_sql(column: &str, g: Granularity) -> String {
    format!(
        "(date_trunc('{}', {column} AT TIME ZONE $11::text))",
        g.as_str()
    )
}

/// One point of a series: local start of the bucket and the value.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Point {
    /// Local date-time of the bucket start (`YYYY-MM-DDTHH:MM:SS`).
    pub bucket: chrono::NaiveDateTime,
    /// `video`, `music`, `audiobook`, `ebook`, `tv` (series) or a key.
    pub key: String,
    pub seconds: f64,
    pub sessions: i64,
    pub users: i64,
}

/// Activity over time, one series per family of kinds.
pub async fn series(pool: &PgPool, f: &Filter, g: Granularity) -> Result<Vec<Point>, DbError> {
    let q = sql(format!(
        "SELECT {} AS bucket, CASE WHEN h.kind IN ('movie', 'episode', 'concert') THEN 'video' \
                WHEN h.kind IN ('tv', 'iptv') THEN 'tv' ELSE h.kind END AS key, \
                sum(h.seconds)::float8 AS seconds, sum(h.sessions)::int8 AS sessions, count(DISTINCT h.user_id) AS users \
         FROM {} WHERE true GROUP BY 1, 2 ORDER BY 1, 2",
        bucket_sql("h.bucket", g),
        rollup_from(f, g == Granularity::Hour)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Point>(q), f).fetch_all(pool).await?)
}

/// Seconds per local day (sparklines of the totals).
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct DayValue {
    pub day: NaiveDate,
    pub seconds: f64,
    pub sessions: i64,
    pub plays: i64,
    pub users: i64,
}

pub async fn by_day(pool: &PgPool, f: &Filter) -> Result<Vec<DayValue>, DbError> {
    let q = sql(format!(
        "SELECT (h.bucket AT TIME ZONE $11::text)::date AS day, sum(h.seconds)::float8 AS seconds, \
                sum(h.sessions)::int8 AS sessions, sum(h.plays)::int8 AS plays, count(DISTINCT h.user_id) AS users \
         FROM {} WHERE true GROUP BY 1 ORDER BY 1",
        rollup_from(f, false)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, DayValue>(q), f).fetch_all(pool).await?)
}

/// Active accounts: in the last day, 7 and 30 days before `f.to`.
#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct ActiveUsers {
    pub dau: i64,
    pub wau: i64,
    pub mau: i64,
}

pub async fn active_users(pool: &PgPool, f: &Filter) -> Result<ActiveUsers, DbError> {
    let mut out = ActiveUsers::default();
    for (days, slot) in [(1, &mut out.dau), (7, &mut out.wau), (30, &mut out.mau)] {
        let mut g = f.clone();
        g.from = f.to - chrono::TimeDelta::days(days);
        let q = sql(format!("SELECT count(DISTINCT h.user_id) FROM {} WHERE true", rollup_from(&g, true)));
        *slot = bind_filter!(sqlx::query_scalar::<_, i64>(q), g).fetch_one(pool).await?;
    }
    Ok(out)
}

/// Weekday (1 = Monday) × hour (0–23) in the statistics zone.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct HeatCell {
    pub weekday: i32,
    pub hour: i32,
    pub seconds: f64,
    pub sessions: i64,
}

pub async fn heatmap(pool: &PgPool, f: &Filter) -> Result<Vec<HeatCell>, DbError> {
    let q = sql(format!(
        "SELECT extract(isodow FROM h.bucket AT TIME ZONE $11::text)::int AS weekday, \
                extract(hour FROM h.bucket AT TIME ZONE $11::text)::int AS hour, \
                sum(h.seconds)::float8 AS seconds, sum(h.sessions)::int8 AS sessions \
         FROM {} WHERE true GROUP BY 1, 2 ORDER BY 1, 2",
        rollup_from(f, true)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, HeatCell>(q), f).fetch_all(pool).await?)
}

/// Someone listening, reading or watching right now.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct LiveRow {
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub kind: String,
    pub subject_id: Uuid,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub image: Option<String>,
    pub started_at: DateTime<Utc>,
    pub platform: String,
    pub device_type: String,
    pub browser: Option<String>,
    pub client: Option<String>,
    pub play_method: String,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub active_seconds: f64,
    /// Faza 37: the application and the device.
    pub app: String,
    pub app_version: Option<String>,
    pub device_name: Option<String>,
}

pub async fn live(pool: &PgPool) -> Result<Vec<LiveRow>, DbError> {
    let q = sql(format!(
        "SELECT s.id AS session_id, s.user_id, u.username, u.avatar_version, s.kind, s.subject_id, \
                {} AS title, {} AS subtitle, {} AS image, s.started_at, s.platform, s.device_type, s.browser, s.client, \
                s.play_method, s.position_seconds, s.duration_seconds, s.active_seconds, \
                s.app, s.app_version, COALESCE(NULLIF(d.name, ''), d.reported_name) AS device_name \
         FROM stat_sessions s JOIN users u ON u.id = s.user_id LEFT JOIN devices d ON d.id = s.device_ref \
         WHERE s.live AND s.last_heartbeat_at > now() - interval '2 minutes' \
         ORDER BY s.started_at DESC LIMIT 200",
        super::title_sql("s.kind", "s.subject_id", false),
        super::subtitle_sql("s.kind", "s.subject_id", false),
        super::image_sql("s.kind", "s.subject_id", false)
    ));
    Ok(sqlx::query_as::<_, LiveRow>(q).fetch_all(pool).await?)
}

/// Every bucket start of the range in the statistics zone, so charts show
/// empty buckets too.
pub async fn buckets(pool: &PgPool, f: &Filter, g: Granularity) -> Result<Vec<chrono::NaiveDateTime>, DbError> {
    let q = sql(format!(
        "SELECT generate_series(date_trunc('{g}', $1::timestamptz AT TIME ZONE $3::text), \
                ($2::timestamptz - interval '1 microsecond') AT TIME ZONE $3::text, interval '1 {g}') LIMIT 5000",
        g = g.as_str()
    ));
    Ok(sqlx::query_scalar(q).bind(f.from).bind(f.to).bind(&f.timezone).fetch_all(pool).await?)
}
