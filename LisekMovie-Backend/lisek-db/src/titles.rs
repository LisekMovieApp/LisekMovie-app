//! Faza 51: titles from metadata providers.
//!
//! A file called "Ciezarowka przez Route 66" is the film "Ciężarówką przez
//! Route 66"; once a provider has told that for certain, the item gets the
//! provider's title in the metadata language. A title an administrator
//! typed or locked never changes, and a series is renamed as a whole.
//! `metadata.title_from` keeps a rescan from putting the name back.

use sqlx::PgPool;
use uuid::Uuid;

use lisek_library::naming::title::read_title;

use crate::DbError;

/// Gives a film, or the whole series of an episode, the title of its
/// provider. Returns whether anything changed; a series keeps its title when
/// another one of the library has the new title (the two are duplicates, for
/// the administrator to merge).
pub async fn apply_provider_title(pool: &PgPool, item_id: Uuid, title: &str) -> Result<bool, DbError> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 500 {
        return Ok(false);
    }
    let row: Option<(String, Uuid, Option<Uuid>)> = sqlx::query_as(
        "SELECT m.item_type, m.library_id, e.series_id FROM media_items m LEFT JOIN episodes e ON e.media_item_id = m.id WHERE m.id = $1",
    )
    .bind(item_id)
    .fetch_optional(pool)
    .await?;
    let Some((item_type, library_id, series_id)) = row else { return Ok(false) };
    let Some(series_id) = series_id else {
        if item_type != "movie" {
            return Ok(false);
        }
        let done = sqlx::query(
            "UPDATE media_items SET title = new.title, metadata = metadata || jsonb_build_object('title_from', 'provider'), updated_at = now() \
             FROM (SELECT $2::text || CASE WHEN m.metadata ? 'part' THEN ' \u{2013} CD ' || (m.metadata->>'part') ELSE '' END AS title \
                   FROM media_items m WHERE m.id = $1) new \
             WHERE id = $1 AND NOT metadata_locked AND NOT ('title' = ANY(locked_fields)) AND NOT (metadata ? 'concert') \
               AND (media_items.title <> new.title)",
        )
        .bind(item_id)
        .bind(title)
        .execute(pool)
        .await?;
        return Ok(done.rows_affected() > 0);
    };

    let mut tx = pool.begin().await?;
    crate::series_identity::lock_series(&mut tx, library_id).await?;
    let current: Option<String> = sqlx::query_scalar(
        "SELECT s.title FROM series s WHERE s.id = $1 AND s.title <> $2 \
           AND NOT EXISTS (SELECT 1 FROM series o WHERE o.library_id = s.library_id AND o.title = $2) \
           AND NOT EXISTS (SELECT 1 FROM episodes e JOIN media_items m ON m.id = e.media_item_id \
                           WHERE e.series_id = s.id AND (m.metadata_locked OR 'title' = ANY(m.locked_fields)))",
    )
    .bind(series_id)
    .bind(title)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(current) = current else { return Ok(false) };
    sqlx::query("UPDATE series SET title = $2, updated_at = now() WHERE id = $1").bind(series_id).bind(title).execute(&mut *tx).await?;
    sqlx::query(
        "UPDATE media_items m SET title = $2, metadata = m.metadata || jsonb_build_object('title_from', 'provider'), updated_at = now() \
         FROM episodes e WHERE e.media_item_id = m.id AND e.series_id = $1",
    )
    .bind(series_id)
    .bind(title)
    .execute(&mut *tx)
    .await?;
    // A folder of the new title is this series too.
    let base = lisek_library::compact_key(&read_title(title).title);
    if !base.is_empty() {
        sqlx::query(
            "INSERT INTO series_keys (library_id, key, base, year, series_id) \
             SELECT $1, left($3, 1000), left($3, 1000), (SELECT min(k.year) FROM series_keys k WHERE k.series_id = $2), $2 ON CONFLICT DO NOTHING",
        )
        .bind(library_id)
        .bind(series_id)
        .bind(&base)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    tracing::info!(%series_id, from = %current, to = %title, "series titled as its metadata provider calls it");
    Ok(true)
}

/// After two series one scan found under two names were joined: when the one
/// that is gone had the provider's title, the other can have it now.
pub async fn title_after_join(pool: &PgPool, series_id: Uuid, gone: &[String]) -> Result<(), DbError> {
    let row: Option<(Uuid, Option<String>)> = sqlx::query_as(
        "SELECT m.id, m.metadata->'provider_data'->>'title' FROM series s JOIN media_items m ON m.id = s.representative_item_id WHERE s.id = $1",
    )
    .bind(series_id)
    .fetch_optional(pool)
    .await?;
    if let Some((item, Some(title))) = row
        && gone.contains(&title)
    {
        apply_provider_title(pool, item, &title).await?;
    }
    Ok(())
}
