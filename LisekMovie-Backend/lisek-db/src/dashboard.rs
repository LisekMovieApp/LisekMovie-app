//! Faza 43: what the administrator's main panel ("Panel główny") reads
//! from the database. Every read is one query; the server caches the
//! answers for a few seconds (`lisek-server/src/dashboard.rs`), so an open
//! panel does not ask the database every second. Columns that can be NULL
//! (left joins, aggregates, old rows) are read as `Option` (Faza 42).

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::analytics::{image_sql, subtitle_sql, title_sql};
use crate::{DbError, PgPool};

// --- Audit log ------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct AuditEntry {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub admin_id: Option<Uuid>,
    pub admin_name: String,
    pub action: String,
    pub target: Option<String>,
    #[schema(value_type = Object)]
    pub detail: serde_json::Value,
    pub outcome: Option<String>,
}

/// One administrator action. `target` and `outcome` are cut to the column limits.
pub async fn audit(
    pool: &PgPool,
    admin_id: impl Into<Option<Uuid>>,
    admin_name: &str,
    action: &str,
    target: Option<&str>,
    detail: &serde_json::Value,
    outcome: Option<&str>,
) -> Result<(), DbError> {
    let admin_id: Option<Uuid> = admin_id.into();
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    sqlx::query("INSERT INTO admin_audit (admin_id, admin_name, action, target, detail, outcome) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(admin_id)
        .bind(cut(admin_name, 64))
        .bind(cut(action, 64))
        .bind(target.map(|t| cut(t, 200)))
        .bind(detail)
        .bind(outcome.map(|o| cut(o, 200)))
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn audit_recent(pool: &PgPool, limit: i64) -> Result<Vec<AuditEntry>, DbError> {
    Ok(sqlx::query_as("SELECT id, at, admin_id, admin_name, action, target, detail, outcome FROM admin_audit ORDER BY at DESC, id DESC LIMIT $1")
        .bind(limit)
        .fetch_all(pool)
        .await?)
}

// --- Settings ---------------------------------------------------------------------------------

/// The panel's layout of one administrator (free-form, checked by the server).
pub async fn settings(pool: &PgPool, user_id: Uuid) -> Result<Option<serde_json::Value>, DbError> {
    Ok(sqlx::query_scalar("SELECT settings FROM admin_dashboard_settings WHERE user_id = $1").bind(user_id).fetch_optional(pool).await?)
}

pub async fn save_settings(pool: &PgPool, user_id: Uuid, settings: &serde_json::Value) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO admin_dashboard_settings (user_id, settings) VALUES ($1, $2) \
         ON CONFLICT (user_id) DO UPDATE SET settings = $2, updated_at = now()",
    )
    .bind(user_id)
    .bind(settings)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, utoipa::ToSchema)]
pub struct UpdateSettings {
    /// Check once a day.
    pub check: bool,
    /// `stable` or `beta` (pre-releases too), for the releases check.
    pub channel: String,
    /// Faza 45: `auto`, `releases` or `commits`.
    #[serde(default = "auto")]
    pub source: String,
    /// The branch to follow; None: the build's, else main.
    #[serde(default)]
    pub branch: Option<String>,
    /// A GitHub token is saved (the token itself is never sent back).
    #[serde(default)]
    pub has_token: bool,
}

fn auto() -> String {
    "auto".into()
}

pub async fn update_settings(pool: &PgPool) -> Result<UpdateSettings, DbError> {
    let row: Option<(bool, String, String, Option<String>, bool)> = sqlx::query_as(
        "SELECT update_check, update_channel, update_source, update_branch, github_token_sealed IS NOT NULL FROM server_settings WHERE id",
    )
    .fetch_optional(pool)
    .await?;
    Ok(match row {
        Some((check, channel, source, branch, has_token)) => UpdateSettings { check, channel, source, branch, has_token },
        None => UpdateSettings { check: true, channel: "stable".into(), source: auto(), branch: None, has_token: false },
    })
}

/// Saves the settings; `token`: None keeps the saved one, Some(None) removes
/// it, Some(Some(sealed)) replaces it (sealed by the caller).
pub async fn save_update_settings(pool: &PgPool, s: &UpdateSettings, token: Option<Option<&str>>) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO server_settings (id, update_check, update_channel, update_source, update_branch) VALUES (true, $1, $2, $3, $4) \
         ON CONFLICT (id) DO UPDATE SET update_check = $1, update_channel = $2, update_source = $3, update_branch = $4",
    )
    .bind(s.check)
    .bind(&s.channel)
    .bind(&s.source)
    .bind(&s.branch)
    .execute(pool)
    .await?;
    if let Some(token) = token {
        sqlx::query("UPDATE server_settings SET github_token_sealed = $1 WHERE id").bind(token).execute(pool).await?;
    }
    Ok(())
}

/// The sealed GitHub token, if one is saved.
pub async fn github_token_sealed(pool: &PgPool) -> Result<Option<String>, DbError> {
    let row: Option<(Option<String>,)> = sqlx::query_as("SELECT github_token_sealed FROM server_settings WHERE id").fetch_optional(pool).await?;
    Ok(row.and_then(|r| r.0))
}

// --- Who is online ------------------------------------------------------------------------------

/// A login session seen in the last 24 hours, with what it plays now.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = DashboardSession)]
pub struct SessionRow {
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub app: String,
    pub platform: String,
    pub client: String,
    pub app_version: Option<String>,
    pub device_id: Option<Uuid>,
    pub device_name: Option<String>,
    pub ip: Option<String>,
    pub ip_local: Option<bool>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    /// What plays (heartbeat in the last 2 minutes): movie, episode, concert,
    /// music, audiobook, ebook, tv, iptv; or a game (`game_key`).
    pub kind: Option<String>,
    pub subject_id: Option<Uuid>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub image: Option<String>,
    pub position_seconds: Option<f64>,
    pub duration_seconds: Option<f64>,
    pub paused: Option<bool>,
    pub play_method: Option<String>,
    pub transcode_reasons: Option<Vec<String>>,
    pub bitrate_kbps: Option<i32>,
    pub source_height: Option<i32>,
    pub activity_started_at: Option<DateTime<Utc>>,
    pub heartbeat_at: Option<DateTime<Utc>>,
    pub game_key: Option<String>,
}

pub async fn sessions(pool: &PgPool) -> Result<Vec<SessionRow>, DbError> {
    let q = format!(
        "SELECT s.id AS session_id, s.user_id, u.username, u.avatar_version, \
                COALESCE(d.app, 'unknown') AS app, COALESCE(d.platform, 'unknown') AS platform, s.client, \
                COALESCE(d.app_version, s.app_version) AS app_version, d.id AS device_id, \
                COALESCE(NULLIF(d.name, ''), d.reported_name, NULLIF(s.device, '')) AS device_name, \
                d.last_ip AS ip, d.last_ip_local AS ip_local, s.created_at, s.last_seen_at, \
                act.kind, act.subject_id, {title} AS title, {subtitle} AS subtitle, {image} AS image, \
                act.position_seconds, act.duration_seconds, act.paused, act.play_method, act.transcode_reasons, \
                act.bitrate_kbps, act.source_height, act.started_at AS activity_started_at, act.last_heartbeat_at AS heartbeat_at, \
                (SELECT r.game_key FROM game_runs r WHERE r.user_id = s.user_id AND r.status = 'open' \
                   AND r.started_at > now() - interval '15 minutes' ORDER BY r.started_at DESC LIMIT 1) AS game_key \
         FROM sessions s JOIN users u ON u.id = s.user_id \
         LEFT JOIN devices d ON d.id = s.device_ref \
         LEFT JOIN LATERAL ( \
             SELECT * FROM ( \
                 SELECT (SELECT CASE WHEN l.library_type = 'concerts' THEN 'concert' WHEN m.item_type = 'episode' THEN 'episode' ELSE 'movie' END \
                           FROM media_items m JOIN libraries l ON l.id = m.library_id WHERE m.id = p.item_id) AS kind, \
                        p.item_id AS subject_id, p.position_seconds, p.duration_seconds, p.paused, p.play_method, p.transcode_reasons, \
                        p.source_bitrate_kbps AS bitrate_kbps, p.source_height, p.started_at, p.last_heartbeat_at \
                 FROM playback_sessions p \
                 WHERE (p.session_ref = s.id OR p.auth_token_hash = s.token_hash) \
                   AND p.ended_at IS NULL AND p.last_heartbeat_at > now() - interval '2 minutes' \
                 UNION ALL \
                 SELECT a.kind, a.subject_id, a.position_seconds, a.duration_seconds, NOT a.playing, 'direct_play', NULL::text[], \
                        NULL::int, NULL::int, a.started_at, a.last_heartbeat_at \
                 FROM activity_sessions a \
                 WHERE s.device_ref IS NOT NULL AND a.device_ref = s.device_ref AND a.user_id = s.user_id \
                   AND a.ended_at IS NULL AND a.last_heartbeat_at > now() - interval '2 minutes' \
             ) x ORDER BY x.last_heartbeat_at DESC LIMIT 1 \
         ) act ON true \
         WHERE s.expires_at > now() AND s.last_seen_at > now() - interval '24 hours' AND NOT u.disabled \
         ORDER BY s.last_seen_at DESC LIMIT 300",
        title = title_sql("act.kind", "act.subject_id", false),
        subtitle = subtitle_sql("act.kind", "act.subject_id", false),
        image = image_sql("act.kind", "act.subject_id", false),
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(q)).fetch_all(pool).await?)
}

/// The login session behind a session id, if it is still valid: its account.
pub async fn session_owner(pool: &PgPool, session_id: Uuid) -> Result<Option<Uuid>, DbError> {
    Ok(sqlx::query_scalar("SELECT user_id FROM sessions WHERE id = $1 AND expires_at > now()").bind(session_id).fetch_optional(pool).await?)
}

// --- Activity ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ActivityRow {
    /// login, login_failed, device, scan, admin, added.
    pub kind: String,
    pub at: DateTime<Utc>,
    pub user_id: Option<Uuid>,
    pub name: Option<String>,
    pub avatar_version: Option<i64>,
    pub detail: Option<String>,
    pub extra: Option<String>,
}

pub async fn activity(pool: &PgPool, limit: i64) -> Result<Vec<ActivityRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT * FROM ( \
           (SELECT CASE WHEN e.success THEN 'login' ELSE 'login_failed' END AS kind, e.at, e.user_id, \
                   COALESCE(u.username, e.username) AS name, u.avatar_version, e.reason AS detail, e.app AS extra \
            FROM login_events e LEFT JOIN users u ON u.id = e.user_id ORDER BY e.at DESC LIMIT 40) \
           UNION ALL \
           (SELECT 'device', d.first_seen_at, d.user_id, u.username, u.avatar_version, d.app, d.platform \
            FROM devices d JOIN users u ON u.id = d.user_id ORDER BY d.first_seen_at DESC LIMIT 15) \
           UNION ALL \
           (SELECT 'scan', j.finished_at, NULL::uuid, l.name, NULL::bigint, j.status, j.files_found::text \
            FROM scan_jobs j JOIN libraries l ON l.id = j.library_id WHERE j.finished_at IS NOT NULL ORDER BY j.finished_at DESC LIMIT 15) \
           UNION ALL \
           (SELECT 'admin', a.at, a.admin_id, a.admin_name, u.avatar_version, a.action, \
                   concat_ws(' · ', a.target, a.outcome) \
            FROM admin_audit a LEFT JOIN users u ON u.id = a.admin_id ORDER BY a.at DESC LIMIT 40) \
           UNION ALL \
           (SELECT 'added', max(e.created_at), NULL::uuid, NULL::text, NULL::bigint, count(*)::text, NULL::text \
            FROM browser_notification_events e WHERE e.created_at > now() - interval '7 days' \
            GROUP BY date_trunc('hour', e.created_at) ORDER BY 2 DESC LIMIT 10) \
         ) x ORDER BY at DESC LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

// --- Recently added, libraries, quick numbers ------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct RecentItem {
    pub id: Uuid,
    pub title: String,
    pub item_type: String,
    pub subtitle: Option<String>,
    pub created_at: DateTime<Utc>,
    pub image: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RecentlyAdded {
    pub items: Vec<RecentItem>,
    pub last_day: i64,
    pub last_week: i64,
}

pub async fn recently_added(pool: &PgPool) -> Result<RecentlyAdded, DbError> {
    let items: Vec<RecentItem> = sqlx::query_as(
        "SELECT m.id, m.title, m.item_type, x.title AS subtitle, m.created_at, \
                COALESCE('/api/media/' || x.representative_item_id || '/poster', '/api/media/' || m.id || '/poster') AS image \
         FROM media_items m LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series x ON x.id = e.series_id \
         ORDER BY m.created_at DESC, m.id LIMIT 12",
    )
    .fetch_all(pool)
    .await?;
    let (last_day, last_week): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE created_at > now() - interval '1 day'), count(*) FILTER (WHERE created_at > now() - interval '7 days') \
         FROM media_items WHERE created_at > now() - interval '7 days'",
    )
    .fetch_one(pool)
    .await?;
    Ok(RecentlyAdded { items, last_day, last_week })
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct LibrarySize {
    pub id: Uuid,
    pub name: String,
    pub library_type: String,
    pub root_paths: Vec<String>,
    pub items: i64,
    pub bytes: i64,
    pub seconds: f64,
    pub scan_status: Option<String>,
    pub scan_phase: Option<String>,
    pub scan_finished_at: Option<DateTime<Utc>>,
    pub scan_error: Option<String>,
}

pub async fn library_sizes(pool: &PgPool) -> Result<Vec<LibrarySize>, DbError> {
    Ok(sqlx::query_as(
        "SELECT l.id, l.name, l.library_type, l.root_paths, \
                ((SELECT count(*) FROM media_items m WHERE m.library_id = l.id) \
                 + (SELECT count(*) FROM music_tracks t WHERE t.library_id = l.id) \
                 + (SELECT count(*) FROM audiobooks b WHERE b.library_id = l.id) \
                 + (SELECT count(*) FROM ebooks b WHERE b.library_id = l.id))::bigint AS items, \
                COALESCE((SELECT sum(m.file_size) FROM media_items m WHERE m.library_id = l.id), 0)::bigint AS bytes, \
                COALESCE((SELECT sum(m.duration_seconds) FROM media_items m WHERE m.library_id = l.id), 0)::float8 AS seconds, \
                j.status AS scan_status, j.phase AS scan_phase, j.finished_at AS scan_finished_at, j.error AS scan_error \
         FROM libraries l \
         LEFT JOIN LATERAL (SELECT status, phase, finished_at, error FROM scan_jobs WHERE library_id = l.id ORDER BY created_at DESC LIMIT 1) j ON true \
         ORDER BY l.sort_order, l.name",
    )
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct QuickStats {
    pub today_seconds: f64,
    pub today_users: i64,
    pub today_sessions: i64,
    pub week_seconds: f64,
    pub week_users: i64,
    pub week_sessions: i64,
    /// Hours watched per day, the last 7 days (oldest first).
    pub week_days: Vec<DayHours>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct DayHours {
    pub day: NaiveDate,
    pub seconds: f64,
}

/// From the daily statistics (Faza 35). `today` is the server's day in `timezone`.
pub async fn quick_stats(pool: &PgPool, timezone: &str) -> Result<QuickStats, DbError> {
    let today: NaiveDate = sqlx::query_scalar("SELECT (now() AT TIME ZONE $1)::date").bind(timezone).fetch_one(pool).await?;
    let row: (Option<f64>, i64, Option<i64>, Option<f64>, i64, Option<i64>) = sqlx::query_as(
        "SELECT sum(seconds) FILTER (WHERE day = $1), count(DISTINCT user_id) FILTER (WHERE day = $1), sum(sessions) FILTER (WHERE day = $1)::bigint, \
                sum(seconds), count(DISTINCT user_id), sum(sessions)::bigint \
         FROM stats_daily WHERE day > $1 - 7",
    )
    .bind(today)
    .fetch_one(pool)
    .await?;
    let week_days: Vec<DayHours> = sqlx::query_as(
        "SELECT g.day::date AS day, COALESCE(sum(s.seconds), 0)::float8 AS seconds \
         FROM generate_series($1::date - 6, $1::date, interval '1 day') g(day) \
         LEFT JOIN stats_daily s ON s.day = g.day::date GROUP BY 1 ORDER BY 1",
    )
    .bind(today)
    .fetch_all(pool)
    .await?;
    Ok(QuickStats {
        today_seconds: row.0.unwrap_or(0.0),
        today_users: row.1,
        today_sessions: row.2.unwrap_or(0),
        week_seconds: row.3.unwrap_or(0.0),
        week_users: row.4,
        week_sessions: row.5.unwrap_or(0),
        week_days,
    })
}

// --- Alerts from the database -------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DbAlerts {
    pub failed_logins_24h: i64,
    pub last_failed_login_at: Option<DateTime<Utc>>,
    pub locked_keys: i64,
    pub failed_scans_24h: i64,
    /// Enabled channels with nothing on the timeline (Faza 42).
    pub empty_channels: Vec<NamedId>,
    /// Faza 51: open problems of the libraries (duplicates, unrecognised
    /// titles ...), without the merely informative ones.
    #[serde(default)]
    pub library_problems: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct NamedId {
    pub id: Uuid,
    pub name: String,
}

pub async fn alerts(pool: &PgPool) -> Result<DbAlerts, DbError> {
    let (failed, last, locked, scans): (i64, Option<DateTime<Utc>>, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COALESCE(sum(attempts), 0)::int8 FROM login_events WHERE NOT success AND at > now() - interval '24 hours'), \
                (SELECT max(COALESCE(last_at, at)) FROM login_events WHERE NOT success), \
                (SELECT count(*) FROM login_lockouts WHERE locked_until > now()), \
                (SELECT count(*) FROM scan_jobs WHERE status = 'failed' AND finished_at > now() - interval '24 hours')",
    )
    .fetch_one(pool)
    .await?;
    let empty_channels: Vec<NamedId> = sqlx::query_as(
        "SELECT c.id, c.name FROM tv_channels c \
         WHERE c.enabled AND c.timeshift_of IS NULL AND EXISTS (SELECT 1 FROM tv_slots s WHERE s.channel_id = c.id) \
           AND NOT EXISTS (SELECT 1 FROM tv_playout_items i WHERE i.channel_id = c.id AND i.ends_at > now()) \
         ORDER BY c.position LIMIT 20",
    )
    .fetch_all(pool)
    .await?;
    let library_problems: i64 =
        sqlx::query_scalar("SELECT count(*) FROM library_issues WHERE status = 'open' AND confidence IS DISTINCT FROM 'info'").fetch_one(pool).await?;
    Ok(DbAlerts { failed_logins_24h: failed, last_failed_login_at: last, locked_keys: locked, failed_scans_24h: scans, empty_channels, library_problems })
}

// --- TV and games -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ChannelViewers {
    pub id: Uuid,
    pub number: String,
    pub name: String,
    pub viewers: i64,
    pub now_title: Option<String>,
}

pub async fn tv_now(pool: &PgPool) -> Result<Vec<ChannelViewers>, DbError> {
    Ok(sqlx::query_as(
        "SELECT c.id, c.number, c.name, \
                (SELECT count(DISTINCT a.user_id) FROM activity_sessions a WHERE a.kind = 'tv' AND a.subject_id = c.id \
                   AND a.ended_at IS NULL AND a.playing AND a.last_heartbeat_at > now() - interval '2 minutes') AS viewers, \
                (SELECT i.title FROM tv_playout_items i WHERE i.channel_id = COALESCE(c.timeshift_of, c.id) \
                   AND i.starts_at <= now() - make_interval(mins => CASE WHEN c.timeshift_of IS NULL THEN 0 ELSE c.timeshift_minutes END) \
                   AND i.ends_at > now() - make_interval(mins => CASE WHEN c.timeshift_of IS NULL THEN 0 ELSE c.timeshift_minutes END) \
                   ORDER BY i.starts_at DESC LIMIT 1) AS now_title \
         FROM tv_channels c WHERE c.enabled ORDER BY c.position, c.sort_number LIMIT 50",
    )
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct GamesNow {
    pub playing: Vec<PlayerNow>,
    pub daily_ready: bool,
    pub runs_today: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct PlayerNow {
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub game_key: String,
    pub started_at: DateTime<Utc>,
}

pub async fn games_now(pool: &PgPool, timezone: &str) -> Result<GamesNow, DbError> {
    let playing: Vec<PlayerNow> = sqlx::query_as(
        "SELECT DISTINCT ON (r.user_id) r.user_id, u.username, u.avatar_version, r.game_key, r.started_at \
         FROM game_runs r JOIN users u ON u.id = r.user_id \
         WHERE r.status = 'open' AND r.started_at > now() - interval '15 minutes' ORDER BY r.user_id, r.started_at DESC LIMIT 50",
    )
    .fetch_all(pool)
    .await?;
    let (daily, runs): (bool, i64) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM game_daily WHERE day = (now() AT TIME ZONE $1)::date), \
                (SELECT count(*) FROM game_runs WHERE started_at >= ((now() AT TIME ZONE $1)::date::timestamp AT TIME ZONE $1))",
    )
    .bind(timezone)
    .fetch_one(pool)
    .await?;
    Ok(GamesNow { playing, daily_ready: daily, runs_today: runs })
}

/// Server version of PostgreSQL (`SHOW server_version`).
pub async fn postgres_version(pool: &PgPool) -> Result<String, DbError> {
    Ok(sqlx::query_scalar("SHOW server_version").fetch_one(pool).await?)
}
