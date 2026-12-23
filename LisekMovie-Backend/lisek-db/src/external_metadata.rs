//! Faza 50: what the metadata plugins deliver beyond what LisekMovie shows
//! (`item_external_metadata`). A series keeps it on its first episode's
//! item; readers may ask with any episode.

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::{DbError, PgPool};

/// The largest payload stored, as JSON text.
pub const MAX_PAYLOAD: usize = 256 * 1024;
/// The shape of the payloads written now.
pub const SCHEMA_VERSION: i32 = 1;
/// How long a payload counts as fresh.
pub const FRESH_DAYS: i64 = 30;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ExternalMetadata {
    pub provider: String,
    pub kind: String,
    pub locale: String,
    pub schema_version: i32,
    pub payload: Value,
    pub fetched_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// The item a film, or an episode's whole series, keeps its data on.
pub async fn home(pool: &PgPool, item_id: Uuid) -> Result<Uuid, DbError> {
    let first: Option<Uuid> = sqlx::query_scalar(
        "SELECT media_item_id FROM episodes \
         WHERE series_id = (SELECT series_id FROM episodes WHERE media_item_id = $1) \
         ORDER BY season_number, episode_number, media_item_id LIMIT 1",
    )
    .bind(item_id)
    .fetch_optional(pool)
    .await?;
    Ok(first.unwrap_or(item_id))
}

/// Writes one payload; false when it is larger than [`MAX_PAYLOAD`] (then
/// what was stored stays).
pub async fn save(
    pool: &PgPool,
    item_id: Uuid,
    provider: &str,
    kind: &str,
    locale: &str,
    payload: &Value,
) -> Result<bool, DbError> {
    if payload.to_string().len() > MAX_PAYLOAD {
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO item_external_metadata (item_id, provider, kind, locale, schema_version, payload, fetched_at, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, now(), $7) \
         ON CONFLICT (item_id, provider, kind, locale) DO UPDATE SET \
             schema_version = EXCLUDED.schema_version, payload = EXCLUDED.payload, \
             fetched_at = EXCLUDED.fetched_at, expires_at = EXCLUDED.expires_at",
    )
    .bind(item_id)
    .bind(provider)
    .bind(kind)
    .bind(locale)
    .bind(SCHEMA_VERSION)
    .bind(payload)
    .bind(Utc::now() + Duration::days(FRESH_DAYS))
    .execute(pool)
    .await?;
    Ok(true)
}

/// Everything stored for a film or for an episode's series, the newest row
/// of each plugin, kind and language.
pub async fn list(pool: &PgPool, item_id: Uuid) -> Result<Vec<ExternalMetadata>, DbError> {
    let scope = crate::identity::identity_scope(pool, item_id).await?;
    Ok(sqlx::query_as(
        "SELECT DISTINCT ON (provider, kind, locale) \
                provider, kind, locale, schema_version, payload, fetched_at, expires_at \
         FROM item_external_metadata WHERE item_id = ANY($1) \
         ORDER BY provider, kind, locale, fetched_at DESC",
    )
    .bind(&scope)
    .fetch_all(pool)
    .await?)
}

/// Drops everything stored for `items` (Fix match: it described another
/// title).
pub async fn clear(pool: &PgPool, items: &[Uuid]) -> Result<u64, DbError> {
    let done = sqlx::query("DELETE FROM item_external_metadata WHERE item_id = ANY($1)")
        .bind(items)
        .execute(pool)
        .await?;
    Ok(done.rows_affected())
}

/// The kinds needing a request of their own that the administrator
/// switched on.
pub async fn enabled_kinds(pool: &PgPool) -> Result<Vec<String>, DbError> {
    let stored: Option<Option<Value>> =
        sqlx::query_scalar("SELECT extended_metadata FROM server_settings WHERE id")
            .fetch_optional(pool)
            .await?;
    Ok(stored
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

pub async fn set_enabled_kinds(pool: &PgPool, kinds: &[String]) -> Result<(), DbError> {
    sqlx::query("INSERT INTO server_settings (id, extended_metadata) VALUES (true, $1) ON CONFLICT (id) DO UPDATE SET extended_metadata = $1")
        .bind(Value::from(kinds.to_vec()))
        .execute(pool)
        .await?;
    Ok(())
}

/// Films and series (their first episode) with an id of `provider` whose
/// `kind` was never fetched or has expired: `(item, is a film)`.
pub async fn missing(
    pool: &PgPool,
    provider: &str,
    kind: &str,
    limit: i64,
) -> Result<Vec<(Uuid, bool)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT DISTINCT ON (COALESCE(e.series_id, m.id)) m.id, m.item_type = 'movie' \
         FROM media_items m LEFT JOIN episodes e ON e.media_item_id = m.id \
         WHERE m.metadata->'provider_data' ? ($1 || '_id') AND NOT m.metadata_locked \
           AND (m.item_type = 'movie' OR e.series_id IS NOT NULL) \
           AND NOT EXISTS (SELECT 1 FROM item_external_metadata x \
                           LEFT JOIN episodes xe ON xe.media_item_id = x.item_id \
                           WHERE x.provider = $1 AND x.kind = $2 AND x.expires_at > now() \
                             AND COALESCE(xe.series_id, x.item_id) = COALESCE(e.series_id, m.id)) \
         ORDER BY COALESCE(e.series_id, m.id), e.season_number, e.episode_number, m.id LIMIT $3",
    )
    .bind(provider)
    .bind(kind)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}
