//! Faza 25: named API keys (`api_keys`). A key is a random token shown
//! once; only its hash is stored, so a lookup is by hash. `last_used_at`
//! tells the administrator whether a key is still in use; it is written at
//! most once a minute per key, not on every request.
//!
//! Faza 52: what a key may read is narrowed by its [`KeyLimits`] (libraries,
//! age rating, addresses, an end date, requests a minute), and its use is
//! counted per hour (`api_key_usage`).
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::access::Restrictions;
use crate::{DbError, PgPool};

/// Requests a minute of a new key, unless the administrator says otherwise.
pub const DEFAULT_RATE_LIMIT: i32 = 60;

fn yes() -> bool {
    true
}

fn default_rate() -> Option<i32> {
    Some(DEFAULT_RATE_LIMIT)
}

/// What narrows a key. Nothing here for a key made before Faza 52.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct KeyLimits {
    /// Only these libraries. Missing or `null`: every library.
    #[serde(default)]
    pub libraries: Option<Vec<Uuid>>,
    /// Hide what is rated above this age. `null`: no limit.
    #[serde(default)]
    pub max_age_rating: Option<i32>,
    /// With an age limit, also hide what has no rating (default: yes).
    #[serde(default = "yes")]
    pub block_unrated: bool,
    /// Addresses or networks the key works from (`192.168.1.10`,
    /// `10.0.0.0/8`). `null` or empty: anywhere.
    #[serde(default)]
    pub allowed_ips: Option<Vec<String>>,
    /// The key stops working then. `null`: never.
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    /// Requests a minute, 1–6000 (default 60). `null`: no limit.
    #[serde(default = "default_rate")]
    pub rate_limit: Option<i32>,
    /// Answers may contain file paths of the server.
    #[serde(default)]
    pub show_paths: bool,
    /// Problem reports carry the name of the account that sent them.
    #[serde(default)]
    pub show_report_authors: bool,
}

impl Default for KeyLimits {
    fn default() -> Self {
        Self {
            libraries: None,
            max_age_rating: None,
            block_unrated: true,
            allowed_ips: None,
            expires_at: None,
            rate_limit: default_rate(),
            show_paths: false,
            show_report_authors: false,
        }
    }
}

impl KeyLimits {
    /// The rule the catalogue queries take.
    pub fn restrictions(&self) -> Restrictions {
        Restrictions {
            libraries: self.libraries.clone(),
            max_age_rating: self.max_age_rating,
            block_unrated: self.block_unrated,
            can_download: false,
        }
        .normalized()
    }

    /// The key does not see the whole catalogue.
    pub fn narrows_catalogue(&self) -> bool {
        self.libraries.is_some() || self.max_age_rating.is_some()
    }
}

/// One key as the administrator sees it (never the key itself).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ApiKey {
    pub id: Uuid,
    pub name: String,
    /// The key's first characters (`lsk_AbC1`), to tell keys apart.
    pub prefix: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    /// What the key may do: `stats` (read statistics), `iptv` (the channel
    /// list, guide and streams for IPTV players), and the read-only scopes of
    /// the bot API (`libraries:read`, `media:recent`, `warnings:read`,
    /// `reports:read`, `games:read`, `events:read`).
    pub scopes: Vec<String>,
    /// Faza 52.
    #[sqlx(flatten)]
    pub limits: KeyLimits,
    /// Where the key was last used from, shortened (`192.168.1.x`).
    pub last_ip: Option<String>,
    pub requests_24h: i64,
    pub errors_24h: i64,
}

/// The scopes a key can have.
pub const SCOPES: &[&str] = &[
    "stats",
    "iptv",
    "libraries:read",
    "media:recent",
    "warnings:read",
    "reports:read",
    "games:read",
    "events:read",
];

const COLUMNS: &str = "k.id, k.name, k.prefix, k.created_at, k.last_used_at, k.scopes, k.libraries, k.max_age_rating, \
     k.block_unrated, k.allowed_ips, k.expires_at, k.rate_limit, k.show_paths, k.show_report_authors, k.last_ip";

/// Every key, newest first, with its use in the last 24 hours.
pub async fn list(pool: &PgPool) -> Result<Vec<ApiKey>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS}, COALESCE(u.requests, 0)::bigint AS requests_24h, COALESCE(u.errors, 0)::bigint AS errors_24h \
         FROM api_keys k LEFT JOIN (SELECT key_id, sum(requests) AS requests, sum(errors) AS errors FROM api_key_usage \
                                    WHERE hour > now() - interval '24 hours' GROUP BY key_id) u ON u.key_id = k.id \
         ORDER BY k.created_at DESC, k.name"
    )))
    .fetch_all(pool)
    .await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<ApiKey>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS}, 0::bigint AS requests_24h, 0::bigint AS errors_24h FROM api_keys k WHERE k.id = $1"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// Stores a new key (its hash) under `name`.
pub async fn create(
    pool: &PgPool,
    name: &str,
    token_hash: &str,
    prefix: &str,
    created_by: Option<Uuid>,
    scopes: &[String],
    limits: &KeyLimits,
) -> Result<ApiKey, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO api_keys AS k (name, token_hash, prefix, created_by, scopes, libraries, max_age_rating, block_unrated, \
                                    allowed_ips, expires_at, rate_limit, show_paths, show_report_authors) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) \
         RETURNING {COLUMNS}, 0::bigint AS requests_24h, 0::bigint AS errors_24h"
    )))
    .bind(name)
    .bind(token_hash)
    .bind(prefix)
    .bind(created_by)
    .bind(scopes)
    .bind(&limits.libraries)
    .bind(limits.max_age_rating)
    .bind(limits.block_unrated)
    .bind(&limits.allowed_ips)
    .bind(limits.expires_at)
    .bind(limits.rate_limit)
    .bind(limits.show_paths)
    .bind(limits.show_report_authors)
    .fetch_one(pool)
    .await?)
}

/// Changes a key's name, scopes and limits together. `false`: no such key.
pub async fn update(pool: &PgPool, id: Uuid, name: &str, scopes: &[String], limits: &KeyLimits) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "UPDATE api_keys SET name = $2, scopes = $3, libraries = $4, max_age_rating = $5, block_unrated = $6, allowed_ips = $7, \
                expires_at = $8, rate_limit = $9, show_paths = $10, show_report_authors = $11 WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(scopes)
    .bind(&limits.libraries)
    .bind(limits.max_age_rating)
    .bind(limits.block_unrated)
    .bind(&limits.allowed_ips)
    .bind(limits.expires_at)
    .bind(limits.rate_limit)
    .bind(limits.show_paths)
    .bind(limits.show_report_authors)
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}

/// Revokes a key. `false`: no such key.
pub async fn delete(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("DELETE FROM api_keys WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

/// The key a request carried.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Authenticated {
    pub id: Uuid,
    pub name: String,
    pub last_used_at: Option<DateTime<Utc>>,
    pub scopes: Vec<String>,
    #[sqlx(flatten)]
    pub limits: KeyLimits,
}

/// The key with this hash, if any. Nothing is written: a key that is then
/// refused (expired, wrong address) was not used.
pub async fn find(pool: &PgPool, token_hash: &str) -> Result<Option<Authenticated>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, name, last_used_at, scopes, libraries, max_age_rating, block_unrated, allowed_ips, expires_at, rate_limit, \
                show_paths, show_report_authors FROM api_keys WHERE token_hash = $1",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?)
}

/// Marks a key as used now, at most once a minute.
pub async fn touch(pool: &PgPool, id: Uuid, last_used_at: Option<DateTime<Utc>>) -> Result<(), DbError> {
    if last_used_at.is_none_or(|at| Utc::now() - at > chrono::TimeDelta::seconds(60)) {
        sqlx::query("UPDATE api_keys SET last_used_at = now() WHERE id = $1").bind(id).execute(pool).await?;
    }
    Ok(())
}

/// Counted requests of one key in one hour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub key_id: Uuid,
    pub hour: DateTime<Utc>,
    pub requests: i64,
    pub errors: i64,
    pub last_ip: Option<String>,
}

/// Adds counted requests. Keys deleted meanwhile are skipped.
pub async fn add_usage(pool: &PgPool, rows: &[Usage]) -> Result<(), DbError> {
    if rows.is_empty() {
        return Ok(());
    }
    let ids: Vec<Uuid> = rows.iter().map(|r| r.key_id).collect();
    let hours: Vec<DateTime<Utc>> = rows.iter().map(|r| r.hour).collect();
    let requests: Vec<i64> = rows.iter().map(|r| r.requests).collect();
    let errors: Vec<i64> = rows.iter().map(|r| r.errors).collect();
    let ips: Vec<Option<String>> = rows.iter().map(|r| r.last_ip.clone()).collect();
    sqlx::query(
        "WITH added AS (SELECT * FROM unnest($1::uuid[], $2::timestamptz[], $3::bigint[], $4::bigint[], $5::text[]) AS a(key_id, hour, requests, errors, ip) \
                        WHERE EXISTS (SELECT 1 FROM api_keys k WHERE k.id = a.key_id)), \
              seen AS (UPDATE api_keys k SET last_ip = a.ip FROM added a WHERE k.id = a.key_id AND a.ip IS NOT NULL AND k.last_ip IS DISTINCT FROM a.ip) \
         INSERT INTO api_key_usage (key_id, hour, requests, errors) \
         SELECT key_id, hour, sum(requests)::bigint, sum(errors)::bigint FROM added GROUP BY key_id, hour \
         ON CONFLICT (key_id, hour) DO UPDATE SET requests = api_key_usage.requests + EXCLUDED.requests, errors = api_key_usage.errors + EXCLUDED.errors",
    )
    .bind(ids)
    .bind(hours)
    .bind(requests)
    .bind(errors)
    .bind(ips)
    .execute(pool)
    .await?;
    Ok(())
}

/// Requests of one key on one day (of the server's time zone).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct UsageDay {
    pub day: chrono::NaiveDate,
    pub requests: i64,
    pub errors: i64,
}

/// The last `days` days of a key, days without requests included.
pub async fn usage_days(pool: &PgPool, id: Uuid, days: i32, timezone: &str) -> Result<Vec<UsageDay>, DbError> {
    Ok(sqlx::query_as(
        "SELECT d::date AS day, COALESCE(sum(u.requests), 0)::bigint AS requests, COALESCE(sum(u.errors), 0)::bigint AS errors \
         FROM generate_series((now() AT TIME ZONE $3)::date - ($2 - 1), (now() AT TIME ZONE $3)::date, interval '1 day') d \
         LEFT JOIN api_key_usage u ON u.key_id = $1 AND (u.hour AT TIME ZONE $3)::date = d::date \
         GROUP BY d ORDER BY d",
    )
    .bind(id)
    .bind(days.clamp(1, 90))
    .bind(timezone)
    .fetch_all(pool)
    .await?)
}

/// Forgets counters older than `days` days.
pub async fn prune_usage(pool: &PgPool, days: i32) -> Result<u64, DbError> {
    Ok(sqlx::query("DELETE FROM api_key_usage WHERE hour < now() - make_interval(days => $1)")
        .bind(days)
        .execute(pool)
        .await?
        .rows_affected())
}
