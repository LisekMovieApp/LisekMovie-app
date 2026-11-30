//! Faza 28: concerts — `media_items` rows of a `concerts` library with
//! `metadata.concert`.

use uuid::Uuid;

use crate::access::Restrictions;
use crate::{DbError, PgPool};

/// id, title, metadata.concert, year, duration, progress (0..1).
pub type ConcertRow = (Uuid, String, Option<serde_json::Value>, Option<i32>, Option<f64>, Option<f64>);

/// Every concert of a library the account may see, newest first.
pub async fn list(pool: &PgPool, library_id: Uuid, user_id: Uuid, access: &Restrictions) -> Result<Vec<ConcertRow>, DbError> {
    let (libraries, max_age, block_unrated) = access.binds();
    Ok(sqlx::query_as(
        "SELECT m.id, m.title, m.metadata->'concert', m.year, m.duration_seconds, \
             (SELECT CASE WHEN p.watched THEN 1.0 WHEN m.duration_seconds > 0 THEN least(p.position_seconds / m.duration_seconds, 1.0) END \
              FROM user_media_state p WHERE p.item_id = m.id AND p.user_id = $4) \
         FROM media_items m WHERE m.library_id = $5 AND lisek_visible(m.library_id, m.age_rating, $1, $2, $3) \
         ORDER BY m.created_at DESC",
    )
    .bind(libraries)
    .bind(max_age)
    .bind(block_unrated)
    .bind(user_id)
    .bind(library_id)
    .fetch_all(pool)
    .await?)
}

/// library, title, metadata.concert, year, file path.
pub async fn item(pool: &PgPool, item_id: Uuid) -> Result<Option<(Uuid, String, Option<serde_json::Value>, Option<i32>, Option<String>)>, DbError> {
    Ok(sqlx::query_as("SELECT library_id, title, metadata->'concert', year, file_path FROM media_items WHERE id = $1")
        .bind(item_id)
        .fetch_optional(pool)
        .await?)
}

/// The chapters of an item: title, start.
pub async fn chapters(pool: &PgPool, item_id: Uuid) -> Result<Vec<(Option<String>, f64)>, DbError> {
    Ok(sqlx::query_as("SELECT title, start_seconds FROM media_chapters WHERE media_item_id = $1 ORDER BY chapter_index")
        .bind(item_id)
        .fetch_all(pool)
        .await?)
}

/// Stores a concert edited by hand; it and the title are kept by later
/// scans. `false`: not a concert.
pub async fn save(pool: &PgPool, item_id: Uuid, title: &str, concert: &serde_json::Value, year: Option<i32>, description: Option<&str>) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "UPDATE media_items m SET title = $2, \
             metadata = jsonb_set(m.metadata || jsonb_build_object('year', $4::int), '{concert}', $3::jsonb) \
                 || CASE WHEN $5::text IS NULL THEN '{}'::jsonb \
                         ELSE jsonb_build_object('provider_data', COALESCE(m.metadata->'provider_data', '{}'::jsonb) || jsonb_build_object('overview', $5::text)) END, \
             locked_fields = ARRAY(SELECT DISTINCT unnest(m.locked_fields || ARRAY['concert', 'title', 'year'])), updated_at = now() \
         FROM libraries l WHERE m.id = $1 AND l.id = m.library_id AND l.library_type = 'concerts'",
    )
    .bind(item_id)
    .bind(title)
    .bind(concert)
    .bind(year)
    .bind(description)
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}
