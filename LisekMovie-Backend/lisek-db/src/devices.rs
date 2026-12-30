//! Faza 37: devices, sessions with refresh tokens, the sign-in log, lockouts,
//! device codes and the client settings of the server.
//!
//! Tokens never reach this module in clear: callers pass SHA-256 hashes.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::{DbError, PgPool, UserRow, user_from_row};
use lisek_core::User;

/// What a client declared about itself, ready to store.
#[derive(Debug, Clone, Default)]
pub struct DeviceInfo {
    /// `device_id` of the client, or a key derived from what it declared.
    pub device_key: String,
    pub app: String,
    pub client: String,
    pub platform: String,
    pub app_version: Option<String>,
    pub os_version: Option<String>,
    pub arch: Option<String>,
    pub browser: Option<String>,
    pub guessed: bool,
    pub reported_name: Option<String>,
    pub ip: Option<String>,
    pub ip_local: Option<bool>,
}

/// A device after an upsert.
#[derive(Debug, Clone, Copy)]
pub struct DeviceRef {
    pub id: Uuid,
    /// First time this account signs in from it.
    pub new: bool,
    pub blocked: bool,
}

/// Creates the device or refreshes what it reported. A guess (from the
/// User-Agent) never replaces a declared application.
pub async fn upsert_device(conn: &mut PgConnection, user_id: Uuid, d: &DeviceInfo) -> Result<DeviceRef, DbError> {
    let (id, new, blocked): (Uuid, bool, bool) = sqlx::query_as(
        "INSERT INTO devices (user_id, device_key, reported_name, app, client, platform, app_version, os_version, arch, browser, guessed, last_ip, last_ip_local) \
         VALUES ($1, left($2, 80), left($3, 64), $4, left($5, 64), $6, left($7, 32), left($8, 64), left($9, 16), $10, $11, left($12, 64), $13) \
         ON CONFLICT (user_id, device_key) DO UPDATE SET \
            app = CASE WHEN EXCLUDED.guessed AND NOT devices.guessed THEN devices.app ELSE EXCLUDED.app END, \
            client = CASE WHEN EXCLUDED.guessed AND NOT devices.guessed THEN devices.client ELSE COALESCE(NULLIF(EXCLUDED.client, ''), devices.client) END, \
            platform = CASE WHEN EXCLUDED.platform = 'unknown' OR (EXCLUDED.guessed AND NOT devices.guessed) THEN devices.platform ELSE EXCLUDED.platform END, \
            guessed = devices.guessed AND EXCLUDED.guessed, \
            reported_name = COALESCE(EXCLUDED.reported_name, devices.reported_name), \
            app_version = COALESCE(EXCLUDED.app_version, devices.app_version), \
            os_version = COALESCE(EXCLUDED.os_version, devices.os_version), \
            arch = COALESCE(EXCLUDED.arch, devices.arch), \
            browser = COALESCE(EXCLUDED.browser, devices.browser), \
            last_ip = COALESCE(EXCLUDED.last_ip, devices.last_ip), \
            last_ip_local = COALESCE(EXCLUDED.last_ip_local, devices.last_ip_local), \
            last_seen_at = now() \
         RETURNING id, (xmax = 0), blocked",
    )
    .bind(user_id)
    .bind(&d.device_key)
    .bind(&d.reported_name)
    .bind(&d.app)
    .bind(&d.client)
    .bind(&d.platform)
    .bind(&d.app_version)
    .bind(&d.os_version)
    .bind(&d.arch)
    .bind(&d.browser)
    .bind(d.guessed)
    .bind(&d.ip)
    .bind(d.ip_local)
    .fetch_one(&mut *conn)
    .await?;
    Ok(DeviceRef { id, new, blocked })
}

/// A refresh token to issue with a new session.
#[derive(Debug, Clone)]
pub struct RefreshGrant {
    pub token_hash: String,
    pub ttl_seconds: i64,
}

/// One new session.
#[derive(Debug, Clone)]
pub struct NewSession<'a> {
    pub token_hash: &'a str,
    pub access_ttl_seconds: i64,
    /// `password`, `device_code`.
    pub method: &'a str,
    pub device: &'a DeviceInfo,
    /// The free-text columns of Faza 3, kept for old readers.
    pub legacy_client: &'a str,
    pub legacy_device: &'a str,
    pub legacy_device_id: &'a str,
    pub refresh: Option<RefreshGrant>,
}

#[derive(Debug, Clone, Copy)]
pub enum SessionOutcome {
    Created { session_id: Uuid, device: DeviceRef },
    DeviceBlocked { device: DeviceRef },
}

/// Inserts the device and the session in `conn` (part of the caller's
/// transaction).
pub async fn insert_session(conn: &mut PgConnection, user_id: Uuid, s: &NewSession<'_>) -> Result<SessionOutcome, DbError> {
    let device = upsert_device(conn, user_id, s.device).await?;
    if device.blocked {
        return Ok(SessionOutcome::DeviceBlocked { device });
    }
    let (family, refresh_ttl) = match &s.refresh {
        Some(r) => (Some(Uuid::new_v4()), Some(r.ttl_seconds)),
        None => (None, None),
    };
    let (session_id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO sessions (user_id, token_hash, client, device, device_id, expires_at, device_ref, login_method, refresh_family, refresh_expires_at, app_version) \
         VALUES ($1, $2, left($3, 64), left($4, 64), left($5, 64), now() + $6::bigint * interval '1 second', $7, $8, $9, \
                 now() + $10::bigint * interval '1 second', $11) RETURNING id",
    )
    .bind(user_id)
    .bind(s.token_hash)
    .bind(s.legacy_client)
    .bind(s.legacy_device)
    .bind(s.legacy_device_id)
    .bind(s.access_ttl_seconds)
    .bind(device.id)
    .bind(s.method)
    .bind(family)
    .bind(refresh_ttl)
    .bind(&s.device.app_version)
    .fetch_one(&mut *conn)
    .await?;
    if let Some(r) = &s.refresh {
        sqlx::query("INSERT INTO refresh_tokens (token_hash, session_id, expires_at) VALUES ($1, $2, now() + $3::bigint * interval '1 second')")
            .bind(&r.token_hash)
            .bind(session_id)
            .bind(r.ttl_seconds)
            .execute(&mut *conn)
            .await?;
    }
    Ok(SessionOutcome::Created { session_id, device })
}

/// Result of presenting a refresh token.
#[derive(Debug)]
pub enum RefreshOutcome {
    Refreshed { user: User, session_id: Uuid, device_id: Option<Uuid> },
    /// No such token (or its session is gone).
    Invalid,
    /// The token was used before: the session is revoked.
    Reused,
    Expired,
    /// The account is disabled or the device blocked (session revoked).
    Refused,
}

/// Rotates a refresh token: the old one is spent, the session gets a new
/// access token and a new refresh token, and its life moves forward.
pub async fn refresh(
    pool: &PgPool,
    refresh_hash: &str,
    new_access_hash: &str,
    access_ttl_seconds: i64,
    new_refresh_hash: &str,
    refresh_ttl_seconds: i64,
    app_version: Option<&str>,
) -> Result<RefreshOutcome, DbError> {
    let mut tx = pool.begin().await?;
    #[derive(sqlx::FromRow)]
    struct Row {
        session_id: Uuid,
        used: bool,
        expired: bool,
        disabled: bool,
        must_change_password: bool,
        blocked: bool,
        device_ref: Option<Uuid>,
    }
    let row = sqlx::query_as::<_, Row>(
        "SELECT r.session_id, r.used_at IS NOT NULL AS used, \
                (r.expires_at <= now() OR COALESCE(s.refresh_expires_at, s.expires_at) <= now()) AS expired, \
                u.disabled, u.must_change_password, COALESCE(d.blocked, false) AS blocked, s.device_ref \
         FROM refresh_tokens r JOIN sessions s ON s.id = r.session_id JOIN users u ON u.id = s.user_id \
         LEFT JOIN devices d ON d.id = s.device_ref \
         WHERE r.token_hash = $1 FOR UPDATE OF r, s",
    )
    .bind(refresh_hash)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        return Ok(RefreshOutcome::Invalid);
    };
    let outcome = if row.used {
        Some(RefreshOutcome::Reused)
    } else if row.expired {
        Some(RefreshOutcome::Expired)
    } else if row.disabled || row.blocked || row.must_change_password {
        Some(RefreshOutcome::Refused)
    } else {
        None
    };
    if let Some(outcome) = outcome {
        sqlx::query("DELETE FROM sessions WHERE id = $1").bind(row.session_id).execute(&mut *tx).await?;
        tx.commit().await?;
        return Ok(outcome);
    }
    sqlx::query("UPDATE refresh_tokens SET used_at = now() WHERE token_hash = $1").bind(refresh_hash).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO refresh_tokens (token_hash, session_id, expires_at) VALUES ($1, $2, now() + $3::bigint * interval '1 second')")
        .bind(new_refresh_hash)
        .bind(row.session_id)
        .bind(refresh_ttl_seconds)
        .execute(&mut *tx)
        .await?;
    let user = sqlx::query_as::<_, UserRow>(
        "WITH s AS (UPDATE sessions SET token_hash = $2, expires_at = now() + $3::bigint * interval '1 second', \
                        refresh_expires_at = now() + $4::bigint * interval '1 second', last_seen_at = now(), \
                        app_version = COALESCE($5, app_version) \
                    WHERE id = $1 RETURNING user_id) \
         SELECT u.id, u.username, u.is_admin, u.ui_language, u.email, u.created_at, u.must_change_password, u.disabled \
         FROM users u JOIN s ON s.user_id = u.id",
    )
    .bind(row.session_id)
    .bind(new_access_hash)
    .bind(access_ttl_seconds)
    .bind(refresh_ttl_seconds)
    .bind(app_version)
    .fetch_one(&mut *tx)
    .await?;
    if let Some(device) = row.device_ref {
        sqlx::query("UPDATE devices SET last_seen_at = now(), app_version = COALESCE($2, app_version) WHERE id = $1")
            .bind(device)
            .bind(app_version)
            .execute(&mut *tx)
            .await?;
    }
    // Spent tokens of this session older than the newest are kept only for
    // reuse detection while they could still be presented.
    sqlx::query("DELETE FROM refresh_tokens WHERE session_id = $1 AND used_at IS NOT NULL AND expires_at <= now()")
        .bind(row.session_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(RefreshOutcome::Refreshed { user: user_from_row(user), session_id: row.session_id, device_id: row.device_ref })
}

/// What a request's session is, for statistics and "this device".
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SessionContext {
    pub session_id: Uuid,
    pub device_ref: Option<Uuid>,
    pub app: String,
    pub app_version: Option<String>,
}

pub async fn session_context(pool: &PgPool, token_hash: &str) -> Result<Option<SessionContext>, DbError> {
    Ok(sqlx::query_as(
        "SELECT s.id AS session_id, s.device_ref, COALESCE(d.app, 'unknown') AS app, COALESCE(d.app_version, s.app_version) AS app_version \
         FROM sessions s LEFT JOIN devices d ON d.id = s.device_ref WHERE s.token_hash = $1",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?)
}

/// Updates what a signed-in device reports (at most once a minute per
/// session, from the presence touch). Values that are `None` are kept.
/// Faza 53: the administrator's panel inside an app is the web app, on the
/// app's device; that does not make the phone a browser.
pub async fn touch_device(pool: &PgPool, token_hash: &str, d: &DeviceInfo) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE devices SET last_seen_at = now(), \
            app_version = COALESCE($2, app_version), os_version = COALESCE($3, os_version), arch = COALESCE($4, arch), \
            last_ip = COALESCE($5, last_ip), last_ip_local = COALESCE($6, last_ip_local), \
            app = CASE WHEN $7 = 'unknown' OR ($8 AND NOT guessed) OR ($7 = 'web' AND app IN ('android', 'androidtv', 'desktop', 'ios')) THEN app ELSE $7 END, \
            platform = CASE WHEN $9 = 'unknown' OR ($8 AND NOT guessed) OR ($7 = 'web' AND app IN ('android', 'androidtv', 'desktop', 'ios')) THEN platform ELSE $9 END \
         WHERE id = (SELECT device_ref FROM sessions WHERE token_hash = $1)",
    )
    .bind(token_hash)
    .bind(&d.app_version)
    .bind(&d.os_version)
    .bind(&d.arch)
    .bind(&d.ip)
    .bind(d.ip_local)
    .bind(&d.app)
    .bind(d.guessed)
    .bind(&d.platform)
    .execute(pool)
    .await?;
    Ok(())
}

// --- Devices and sessions, as listed -------------------------------------------------

#[derive(Debug, Clone, Serialize, serde::Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct SessionEntry {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    /// When the session ends without use (refresh sessions: moved by each refresh).
    pub expires_at: DateTime<Utc>,
    pub login_method: String,
    /// Uses refresh tokens (else an older 30-day token).
    pub refreshing: bool,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct DeviceEntry {
    pub id: Uuid,
    pub user_id: Uuid,
    /// The owner's name for it; empty: `reported_name`.
    pub name: String,
    pub reported_name: Option<String>,
    pub app: String,
    pub client: String,
    pub platform: String,
    pub app_version: Option<String>,
    pub os_version: Option<String>,
    pub arch: Option<String>,
    pub browser: Option<String>,
    pub guessed: bool,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub last_ip: Option<String>,
    pub last_ip_local: Option<bool>,
    pub blocked: bool,
    #[sqlx(json)]
    pub sessions: Vec<SessionEntry>,
}

/// Devices of an account, most recent first, with their live sessions.
/// Devices without a session and unseen for 90 days are left out (they
/// stay in the sign-in log).
pub async fn list_devices(pool: &PgPool, user_id: Uuid) -> Result<Vec<DeviceEntry>, DbError> {
    Ok(sqlx::query_as(
        "SELECT d.id, d.user_id, d.name, d.reported_name, d.app, d.client, d.platform, d.app_version, d.os_version, d.arch, d.browser, \
                d.guessed, d.first_seen_at, GREATEST(d.last_seen_at, x.last_seen) AS last_seen_at, d.last_ip, d.last_ip_local, d.blocked, \
                COALESCE(x.sessions, '[]'::json) AS sessions \
         FROM devices d \
         LEFT JOIN LATERAL ( \
            SELECT json_agg(json_build_object('id', s.id, 'created_at', s.created_at, 'last_seen_at', s.last_seen_at, \
                     'expires_at', COALESCE(s.refresh_expires_at, s.expires_at), 'login_method', s.login_method, \
                     'refreshing', s.refresh_family IS NOT NULL) ORDER BY s.last_seen_at DESC) AS sessions, \
                   max(s.last_seen_at) AS last_seen \
            FROM sessions s WHERE s.device_ref = d.id AND COALESCE(s.refresh_expires_at, s.expires_at) > now()) x ON true \
         WHERE d.user_id = $1 AND (x.sessions IS NOT NULL OR d.blocked OR d.last_seen_at > now() - interval '90 days') \
         ORDER BY (x.sessions IS NOT NULL) DESC, GREATEST(d.last_seen_at, x.last_seen) DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?)
}

/// Renames a device of `user_id` (empty: back to the reported name).
pub async fn rename_device(pool: &PgPool, user_id: Uuid, device_id: Uuid, name: &str) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE devices SET name = left($3, 64) WHERE id = $2 AND user_id = $1")
        .bind(user_id)
        .bind(device_id)
        .bind(name)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

/// Ends every session of a device of `user_id`; the number ended, or
/// `None` when the device is not theirs.
pub async fn sign_out_device(pool: &PgPool, user_id: Uuid, device_id: Uuid) -> Result<Option<u64>, DbError> {
    let owned: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM devices WHERE id = $2 AND user_id = $1").bind(user_id).bind(device_id).fetch_optional(pool).await?;
    if owned.is_none() {
        return Ok(None);
    }
    Ok(Some(sqlx::query("DELETE FROM sessions WHERE device_ref = $1").bind(device_id).execute(pool).await?.rows_affected()))
}

/// Ends one session of `user_id`.
pub async fn sign_out_session(pool: &PgPool, user_id: Uuid, session_id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("DELETE FROM sessions WHERE id = $2 AND user_id = $1").bind(user_id).bind(session_id).execute(pool).await?.rows_affected() > 0)
}

/// Ends every session of `user_id` except the one with `keep_token_hash`.
pub async fn sign_out_others(pool: &PgPool, user_id: Uuid, keep_token_hash: &str) -> Result<u64, DbError> {
    Ok(sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token_hash <> $2").bind(user_id).bind(keep_token_hash).execute(pool).await?.rows_affected())
}

/// Ends every session of `user_id`.
pub async fn sign_out_all(pool: &PgPool, user_id: Uuid) -> Result<u64, DbError> {
    Ok(sqlx::query("DELETE FROM sessions WHERE user_id = $1").bind(user_id).execute(pool).await?.rows_affected())
}

/// The account a device belongs to (administrator actions).
pub async fn device_owner(pool: &PgPool, device_id: Uuid) -> Result<Option<Uuid>, DbError> {
    Ok(sqlx::query_scalar("SELECT user_id FROM devices WHERE id = $1").bind(device_id).fetch_optional(pool).await?)
}

/// The account a session belongs to (administrator actions).
pub async fn session_owner(pool: &PgPool, session_id: Uuid) -> Result<Option<Uuid>, DbError> {
    Ok(sqlx::query_scalar("SELECT user_id FROM sessions WHERE id = $1").bind(session_id).fetch_optional(pool).await?)
}

/// Blocks or unblocks a device; blocking ends its sessions.
pub async fn set_blocked(pool: &PgPool, device_id: Uuid, blocked: bool) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    let changed = sqlx::query("UPDATE devices SET blocked = $2 WHERE id = $1").bind(device_id).bind(blocked).execute(&mut *tx).await?.rows_affected() > 0;
    if changed && blocked {
        sqlx::query("DELETE FROM sessions WHERE device_ref = $1").bind(device_id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(changed)
}

// --- Sign-in log ------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct LoginEvent<'a> {
    pub user_id: Option<Uuid>,
    pub username: &'a str,
    pub success: bool,
    pub reason: Option<&'a str>,
    pub method: &'a str,
    pub app: &'a str,
    pub client: &'a str,
    pub platform: &'a str,
    pub app_version: Option<&'a str>,
    pub device_ref: Option<Uuid>,
    pub device_name: Option<&'a str>,
    pub ip: Option<&'a str>,
    pub ip_local: Option<bool>,
}

/// Returns the row's id (for `count_logins`).
pub async fn record_login(pool: &PgPool, e: &LoginEvent<'_>) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "INSERT INTO login_events (user_id, username, success, reason, method, app, client, platform, app_version, device_ref, device_name, ip, ip_local) \
         VALUES ($1, left($2, 64), $3, $4, $5, $6, left($7, 64), $8, left($9, 32), $10, left($11, 64), left($12, 64), $13) RETURNING id",
    )
    .bind(e.user_id)
    .bind(e.username)
    .bind(e.success)
    .bind(e.reason)
    .bind(e.method)
    .bind(e.app)
    .bind(e.client)
    .bind(e.platform)
    .bind(e.app_version)
    .bind(e.device_ref)
    .bind(e.device_name)
    .bind(e.ip)
    .bind(e.ip_local)
    .fetch_one(pool)
    .await?)
}

/// The counter of a row that stands for many refused sign-ins.
pub async fn count_logins(pool: &PgPool, id: i64, attempts: i32) -> Result<(), DbError> {
    sqlx::query("UPDATE login_events SET attempts = greatest(attempts, $2), last_at = now() WHERE id = $1").bind(id).bind(attempts).execute(pool).await?;
    Ok(())
}

/// Filter of the sign-in log. Empty lists: all.
#[derive(Debug, Clone, Default)]
pub struct LoginFilter {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub users: Vec<Uuid>,
    pub apps: Vec<String>,
    pub platforms: Vec<String>,
    /// `Some(true)`: successes only; `Some(false)`: failures only.
    pub success: Option<bool>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct LoginEntry {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub user_id: Option<Uuid>,
    /// The account's current name, else the name that was typed.
    pub username: String,
    pub known_user: bool,
    pub success: bool,
    pub reason: Option<String>,
    pub method: String,
    pub app: String,
    pub client: String,
    pub platform: String,
    pub app_version: Option<String>,
    pub device_id: Option<Uuid>,
    pub device_name: Option<String>,
    pub ip: Option<String>,
    pub ip_local: Option<bool>,
    /// Faza 49: how many refused sign-ins this row stands for (1: just one).
    pub attempts: i32,
    /// The latest of them.
    pub last_at: Option<DateTime<Utc>>,
}

fn push_login_filter(q: &mut QueryBuilder<Postgres>, f: &LoginFilter) {
    q.push(" WHERE true");
    if let Some(from) = f.from {
        q.push(" AND e.at >= ").push_bind(from);
    }
    if let Some(to) = f.to {
        q.push(" AND e.at < ").push_bind(to);
    }
    if !f.users.is_empty() {
        q.push(" AND e.user_id = ANY(").push_bind(f.users.clone()).push(")");
    }
    if !f.apps.is_empty() {
        q.push(" AND e.app = ANY(").push_bind(f.apps.clone()).push(")");
    }
    if !f.platforms.is_empty() {
        q.push(" AND e.platform = ANY(").push_bind(f.platforms.clone()).push(")");
    }
    if let Some(success) = f.success {
        q.push(" AND e.success = ").push_bind(success);
    }
}

/// Newest first; `limit` rows after `before_id` (paging).
pub async fn list_logins(pool: &PgPool, f: &LoginFilter, limit: i64, before_id: Option<i64>) -> Result<Vec<LoginEntry>, DbError> {
    let mut q = QueryBuilder::<Postgres>::new(
        "SELECT e.id, e.at, e.user_id, COALESCE(u.username, e.username) AS username, u.id IS NOT NULL AS known_user, e.success, e.reason, e.method, \
                e.app, e.client, e.platform, e.app_version, e.device_ref AS device_id, COALESCE(NULLIF(d.name, ''), e.device_name) AS device_name, e.ip, e.ip_local, e.attempts, e.last_at \
         FROM login_events e LEFT JOIN users u ON u.id = e.user_id LEFT JOIN devices d ON d.id = e.device_ref",
    );
    push_login_filter(&mut q, f);
    if let Some(before) = before_id {
        q.push(" AND e.id < ").push_bind(before);
    }
    q.push(" ORDER BY e.id DESC LIMIT ").push_bind(limit.clamp(1, 10_000));
    Ok(q.build_query_as().fetch_all(pool).await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct LoginDay {
    pub day: chrono::NaiveDate,
    pub succeeded: i64,
    pub failed: i64,
    /// Distinct addresses with a failure that day.
    pub failing_addresses: i64,
}

/// Successes and failures per local day (`timezone`): the brute-force chart.
pub async fn login_days(pool: &PgPool, f: &LoginFilter, timezone: &str) -> Result<Vec<LoginDay>, DbError> {
    let mut q = QueryBuilder::<Postgres>::new("SELECT (e.at AT TIME ZONE ");
    q.push_bind(timezone.to_owned()).push(
        ")::date AS day, count(*) FILTER (WHERE e.success) AS succeeded, COALESCE(sum(e.attempts) FILTER (WHERE NOT e.success), 0)::int8 AS failed, \
         count(DISTINCT e.ip) FILTER (WHERE NOT e.success) AS failing_addresses FROM login_events e",
    );
    push_login_filter(&mut q, f);
    q.push(" GROUP BY 1 ORDER BY 1");
    Ok(q.build_query_as().fetch_all(pool).await?)
}

/// Newest sign-ins kept, whatever the retention setting says.
const MAX_LOGIN_ROWS: i64 = 200_000;

/// Deletes sign-ins older than the setting, spent device codes and
/// sessions that ended more than a day ago.
pub async fn purge(pool: &PgPool) -> Result<u64, DbError> {
    let logins = sqlx::query(
        "DELETE FROM login_events WHERE at < now() - (SELECT login_retention_days FROM server_settings LIMIT 1) * interval '1 day'",
    )
    .execute(pool)
    .await?
    .rows_affected()
        // Faza 49: also a limit on the number of rows, whatever the setting says.
        + sqlx::query("DELETE FROM login_events WHERE id <= (SELECT id FROM login_events ORDER BY id DESC OFFSET $1 LIMIT 1)")
            .bind(MAX_LOGIN_ROWS)
            .execute(pool)
            .await?
            .rows_affected();
    sqlx::query("DELETE FROM device_codes WHERE expires_at < now() - interval '1 day'").execute(pool).await?;
    sqlx::query("DELETE FROM sessions WHERE COALESCE(refresh_expires_at, expires_at) < now() - interval '1 day'").execute(pool).await?;
    sqlx::query("DELETE FROM login_lockouts WHERE COALESCE(locked_until, window_start) < now() - interval '1 day'").execute(pool).await?;
    Ok(logins)
}

// --- Lockouts ------------------------------------------------------------------------------

/// How long `keys` are locked out, if any is.
pub async fn locked_for(pool: &PgPool, keys: &[String]) -> Result<Option<std::time::Duration>, DbError> {
    let secs: Option<f64> = sqlx::query_scalar(
        "SELECT max(extract(epoch FROM locked_until - now()))::float8 FROM login_lockouts WHERE key = ANY($1) AND locked_until > now()",
    )
    .bind(keys)
    .fetch_one(pool)
    .await?;
    Ok(secs.map(|s| std::time::Duration::from_secs_f64(s.max(1.0))))
}

/// Keeps a lock across a restart (the counting itself is in memory, see
/// `rate_limit::LoginLimiter`).
pub async fn save_lock(pool: &PgPool, key: &str, lock: std::time::Duration) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO login_lockouts (key, failures, window_start, locked_until) VALUES ($1, 1, now(), now() + $2::float8 * interval '1 second') \
         ON CONFLICT (key) DO UPDATE SET failures = login_lockouts.failures + 1, window_start = now(), locked_until = greatest(login_lockouts.locked_until, EXCLUDED.locked_until)",
    )
    .bind(key)
    .bind(lock.as_secs_f64())
    .execute(pool)
    .await?;
    Ok(())
}

// --- Device codes ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct DeviceCodeInfo {
    pub id: Uuid,
    pub user_code: String,
    pub app: String,
    pub client: String,
    pub platform: String,
    pub app_version: Option<String>,
    pub device_name: Option<String>,
    pub ip: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub status: String,
}

/// The full device code row (what the waiting device declared).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DeviceCodeRow {
    pub id: Uuid,
    pub status: String,
    pub expired: bool,
    pub approved_by: Option<Uuid>,
    pub app: String,
    pub client: String,
    pub platform: String,
    pub app_version: Option<String>,
    pub os_version: Option<String>,
    pub arch: Option<String>,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    /// Seconds since the previous poll (None: first poll).
    pub since_poll: Option<f64>,
    pub poll_interval: i32,
}

#[allow(clippy::too_many_arguments)]
pub async fn create_device_code(
    pool: &PgPool,
    device_code_hash: &str,
    user_code: &str,
    d: &DeviceInfo,
    device_id: Option<&str>,
    ttl_seconds: i64,
    interval: i32,
) -> Result<Option<DateTime<Utc>>, DbError> {
    let row: Option<(DateTime<Utc>,)> = sqlx::query_as(
        "INSERT INTO device_codes (device_code_hash, user_code, app, client, platform, app_version, os_version, arch, device_id, device_name, ip, expires_at, poll_interval) \
         VALUES ($1, $2, $3, left($4, 64), $5, $6, $7, $8, $9, left($10, 64), $11, now() + $12::bigint * interval '1 second', $13) \
         ON CONFLICT DO NOTHING RETURNING expires_at",
    )
    .bind(device_code_hash)
    .bind(user_code)
    .bind(&d.app)
    .bind(&d.client)
    .bind(&d.platform)
    .bind(&d.app_version)
    .bind(&d.os_version)
    .bind(&d.arch)
    .bind(device_id)
    .bind(&d.reported_name)
    .bind(&d.ip)
    .bind(ttl_seconds)
    .bind(interval)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| r.0))
}

/// A pending code by what the person typed (already normalised).
pub async fn find_user_code(pool: &PgPool, user_code: &str) -> Result<Option<DeviceCodeInfo>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, user_code, app, client, platform, app_version, device_name, ip, created_at, expires_at, status \
         FROM device_codes WHERE user_code = $1 AND status = 'pending' AND expires_at > now()",
    )
    .bind(user_code)
    .fetch_optional(pool)
    .await?)
}

/// Approves (or denies) a pending code for `user_id`; false when the code
/// is no longer pending.
pub async fn decide_user_code(pool: &PgPool, user_code: &str, user_id: Uuid, approve: bool) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "UPDATE device_codes SET status = $3, approved_by = CASE WHEN $3 = 'approved' THEN $2 END \
         WHERE user_code = $1 AND status = 'pending' AND expires_at > now()",
    )
    .bind(user_code)
    .bind(user_id)
    .bind(if approve { "approved" } else { "denied" })
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}

/// Reads a code for a poll and records the poll time.
pub async fn poll_device_code(pool: &PgPool, device_code_hash: &str) -> Result<Option<DeviceCodeRow>, DbError> {
    Ok(sqlx::query_as(
        "WITH old AS (SELECT id, last_poll_at FROM device_codes WHERE device_code_hash = $1 FOR UPDATE) \
         UPDATE device_codes c SET last_poll_at = now() FROM old WHERE c.id = old.id \
         RETURNING c.id, c.status, c.expires_at <= now() AS expired, c.approved_by, c.app, c.client, c.platform, c.app_version, c.os_version, c.arch, \
                   c.device_id, c.device_name, extract(epoch FROM now() - old.last_poll_at)::float8 AS since_poll, c.poll_interval",
    )
    .bind(device_code_hash)
    .fetch_optional(pool)
    .await?)
}

/// Polling too fast: the interval grows by 5 s (RFC 8628 `slow_down`).
pub async fn slow_down(pool: &PgPool, id: Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE device_codes SET poll_interval = least(poll_interval + 5, 60) WHERE id = $1").bind(id).execute(pool).await?;
    Ok(())
}

/// Turns an approved code into a session (once), in one transaction.
pub async fn redeem_device_code(pool: &PgPool, code_id: Uuid, session: &NewSession<'_>) -> Result<Option<(User, SessionOutcome)>, DbError> {
    let mut tx = pool.begin().await?;
    let user_id: Option<Uuid> = sqlx::query_scalar(
        "UPDATE device_codes SET status = 'used' WHERE id = $1 AND status = 'approved' AND expires_at > now() RETURNING approved_by",
    )
    .bind(code_id)
    .fetch_optional(&mut *tx)
    .await?
    .flatten();
    let Some(user_id) = user_id else {
        return Ok(None);
    };
    let user = sqlx::query_as::<_, UserRow>(
        "SELECT id, username, is_admin, ui_language, email, created_at, must_change_password, disabled FROM users WHERE id = $1 AND NOT disabled",
    )
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(user) = user else {
        return Ok(None);
    };
    let outcome = insert_session(&mut tx, user_id, session).await?;
    tx.commit().await?;
    Ok(Some((user_from_row(user), outcome)))
}

// --- Client settings ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ClientSettings {
    pub server_id: Uuid,
    pub server_name: String,
    /// `{"android": {"min": "…", "recommended": "…", "url": "…", "message": "…"}}`.
    #[schema(value_type = std::collections::HashMap<String, std::collections::HashMap<String, String>>)]
    pub client_versions: serde_json::Value,
    pub discovery_enabled: bool,
    pub login_retention_days: i32,
    pub store_full_ip: bool,
    pub notify_new_device: bool,
    pub stats_hide_devices: bool,
}

pub async fn client_settings(pool: &PgPool) -> Result<ClientSettings, DbError> {
    Ok(sqlx::query_as(
        "SELECT server_id, server_name, client_versions, discovery_enabled, login_retention_days, store_full_ip, notify_new_device, stats_hide_devices \
         FROM server_settings LIMIT 1",
    )
    .fetch_one(pool)
    .await?)
}

pub async fn save_client_settings(pool: &PgPool, s: &ClientSettings) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE server_settings SET server_name = left($1, 64), client_versions = $2, discovery_enabled = $3, login_retention_days = $4, \
            store_full_ip = $5, notify_new_device = $6, stats_hide_devices = $7",
    )
    .bind(&s.server_name)
    .bind(&s.client_versions)
    .bind(s.discovery_enabled)
    .bind(s.login_retention_days)
    .bind(s.store_full_ip)
    .bind(s.notify_new_device)
    .bind(s.stats_hide_devices)
    .execute(pool)
    .await?;
    Ok(())
}

/// The current access token hash of a session that is still alive (media
/// tokens name the session, not the token).
pub async fn token_hash_of_session(pool: &PgPool, session_id: Uuid) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar("SELECT token_hash FROM sessions WHERE id = $1 AND COALESCE(refresh_expires_at, expires_at) > now()")
        .bind(session_id)
        .fetch_optional(pool)
        .await?)
}

/// How many devices the account had before (0: its first sign-in).
pub async fn device_count(pool: &PgPool, user_id: Uuid) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM devices WHERE user_id = $1").bind(user_id).fetch_one(pool).await?)
}

/// An enabled account by id.
pub async fn user_by_id(pool: &PgPool, id: Uuid) -> Result<Option<User>, DbError> {
    Ok(sqlx::query_as::<_, UserRow>(
        "SELECT id, username, is_admin, ui_language, email, created_at, must_change_password, disabled FROM users WHERE id = $1 AND NOT disabled",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?
    .map(user_from_row))
}
