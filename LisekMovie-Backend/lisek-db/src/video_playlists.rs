//! Faza 49 (GAP-002): playlists of films and episodes. Every function takes
//! the account and answers only for its own playlists; what the account may
//! not see (parental controls) is left out of every answer, and stays in the
//! playlist in case the restriction goes.

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::access::Restrictions;
use crate::{DbError, PgPool};

pub const MAX_PLAYLISTS: i64 = 500;
pub const MAX_ITEMS: i64 = 5_000;

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct VideoPlaylist {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    /// Films and episodes the account can see.
    pub item_count: i64,
    pub duration_seconds: f64,
    /// The first items, for a cover (`/api/media/{id}/poster`).
    pub cover_items: Vec<Uuid>,
    /// With `?contains=`: this item is in the playlist.
    pub contains: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct VideoPlaylistItem {
    pub id: Uuid,
    pub title: String,
    /// `movie`, `episode` or `concert`.
    pub item_type: String,
    pub series_title: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub year: Option<i32>,
    pub duration_seconds: Option<f64>,
    /// Where this account stopped; 0 when not started or watched to the end.
    pub position_seconds: f64,
    pub watched: bool,
    /// False: the file is missing ("Niedostępne"); players skip it.
    pub available: bool,
}

pub async fn list(pool: &PgPool, user: Uuid, access: &Restrictions, contains: Option<Uuid>) -> Result<Vec<VideoPlaylist>, DbError> {
    let (libraries, max_age, block_unrated) = access.binds();
    Ok(sqlx::query_as(
        "SELECT p.id, p.name, p.description, p.created_at, p.updated_at, coalesce(i.n, 0) AS item_count, \
                coalesce(i.seconds, 0)::float8 AS duration_seconds, coalesce(i.covers, '{}') AS cover_items, coalesce(i.has, false) AS contains \
         FROM video_playlists p LEFT JOIN LATERAL ( \
           SELECT count(*) AS n, sum(m.duration_seconds) AS seconds, (array_agg(m.id ORDER BY v.position, v.added_at))[1:4] AS covers, \
                  bool_or(m.id = $5) AS has \
           FROM video_playlist_items v JOIN media_items m ON m.id = v.media_item_id \
           WHERE v.playlist_id = p.id AND lisek_visible(m.library_id, m.age_rating, $2, $3, $4)) i ON true \
         WHERE p.user_id = $1 ORDER BY p.updated_at DESC, p.id",
    )
    .bind(user)
    .bind(libraries)
    .bind(max_age)
    .bind(block_unrated)
    .bind(contains)
    .fetch_all(pool)
    .await?)
}

/// `None`: there is no such playlist, or it is somebody else's.
pub async fn get(pool: &PgPool, user: Uuid, access: &Restrictions, id: Uuid) -> Result<Option<(VideoPlaylist, Vec<VideoPlaylistItem>)>, DbError> {
    let Some(playlist) = list(pool, user, access, None).await?.into_iter().find(|p| p.id == id) else { return Ok(None) };
    let (libraries, max_age, block_unrated) = access.binds();
    let items = sqlx::query_as(
        "SELECT m.id, m.title, m.item_type, x.title AS series_title, m.season_number AS season, m.episode_number AS episode, \
                CASE WHEN m.metadata->>'year' ~ '^[0-9]{4}$' THEN (m.metadata->>'year')::int END AS year, m.duration_seconds, \
                coalesce(u.position_seconds, 0) AS position_seconds, \
                coalesce(u.watched, false) AS watched, m.file_state IS DISTINCT FROM 'missing' AS available \
         FROM video_playlist_items v JOIN media_items m ON m.id = v.media_item_id \
         LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series x ON x.id = e.series_id \
         LEFT JOIN user_media_state u ON u.item_id = m.id AND u.user_id = $2 \
         WHERE v.playlist_id = $1 AND lisek_visible(m.library_id, m.age_rating, $3, $4, $5) ORDER BY v.position, v.added_at, m.id",
    )
    .bind(id)
    .bind(user)
    .bind(libraries)
    .bind(max_age)
    .bind(block_unrated)
    .fetch_all(pool)
    .await?;
    Ok(Some((playlist, items)))
}

/// `None`: the account has as many as it may.
pub async fn create(pool: &PgPool, user: Uuid, name: &str, description: &str) -> Result<Option<Uuid>, DbError> {
    Ok(sqlx::query_scalar(
        "INSERT INTO video_playlists (user_id, name, description) SELECT $1, $2, $3 \
         WHERE (SELECT count(*) FROM video_playlists WHERE user_id = $1) < $4 RETURNING id",
    )
    .bind(user)
    .bind(name)
    .bind(description)
    .bind(MAX_PLAYLISTS)
    .fetch_optional(pool)
    .await?)
}

pub async fn delete(pool: &PgPool, user: Uuid, id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("DELETE FROM video_playlists WHERE id = $1 AND user_id = $2").bind(id).bind(user).execute(pool).await?.rows_affected() > 0)
}

/// Locks the playlist for a change; false when it is not the account's.
async fn touch(tx: &mut sqlx::PgTransaction<'_>, user: Uuid, id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE video_playlists SET updated_at = now() WHERE id = $1 AND user_id = $2").bind(id).bind(user).execute(&mut **tx).await?.rows_affected() > 0)
}

/// A new name, description and order. `order`: every visible item that
/// stays, in its new place; a visible one left out goes. Items the account
/// cannot see now are not its business here: they stay, at the end.
pub async fn update(pool: &PgPool, user: Uuid, access: &Restrictions, id: Uuid, name: Option<&str>, description: Option<&str>, order: Option<&[Uuid]>) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    if !touch(&mut tx, user, id).await? {
        return Ok(false);
    }
    sqlx::query("UPDATE video_playlists SET name = coalesce($2, name), description = coalesce($3, description) WHERE id = $1")
        .bind(id)
        .bind(name)
        .bind(description)
        .execute(&mut *tx)
        .await?;
    if let Some(order) = order {
        let (libraries, max_age, block_unrated) = access.binds();
        sqlx::query(
            "DELETE FROM video_playlist_items v USING media_items m WHERE v.playlist_id = $1 AND m.id = v.media_item_id \
             AND NOT (m.id = ANY($2)) AND lisek_visible(m.library_id, m.age_rating, $3, $4, $5)",
        )
        .bind(id)
        .bind(order)
        .bind(libraries)
        .bind(max_age)
        .bind(block_unrated)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE video_playlist_items v SET position = n.place FROM ( \
               SELECT i.media_item_id, row_number() OVER (ORDER BY o.at NULLS LAST, i.position, i.added_at) - 1 AS place \
               FROM video_playlist_items i LEFT JOIN (SELECT id, min(at) AS at FROM unnest($2::uuid[]) WITH ORDINALITY AS u(id, at) GROUP BY id) o ON o.id = i.media_item_id \
               WHERE i.playlist_id = $1) n WHERE v.playlist_id = $1 AND v.media_item_id = n.media_item_id",
        )
        .bind(id)
        .bind(order)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// What "Dodaj do playlisty" was pressed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Item,
    /// The season of this number of the item's series.
    Season(i32),
    /// Every episode of the item's series.
    Series,
}

/// The films or episodes behind an item, in watching order, as far as the
/// account can see them.
pub async fn expand(pool: &PgPool, access: &Restrictions, item: Uuid, what: What) -> Result<Vec<Uuid>, DbError> {
    let (libraries, max_age, block_unrated) = access.binds();
    let season = if let What::Season(n) = what { Some(n) } else { None };
    // Specials (season 0) come last when a whole series is added; of several
    // files of one episode, one is enough.
    Ok(sqlx::query_scalar(
        "SELECT id FROM ( \
           (SELECT DISTINCT ON (e.season_number, e.episode_number) m.id, e.season_number AS s, e.episode_number AS n FROM episodes me \
             JOIN episodes e ON e.series_id = me.series_id JOIN media_items m ON m.id = e.media_item_id \
             WHERE me.media_item_id = $1 AND $2 AND ($3::int IS NULL OR e.season_number = $3) AND lisek_visible(m.library_id, m.age_rating, $4, $5, $6) \
             ORDER BY e.season_number, e.episode_number, m.file_state IS NOT DISTINCT FROM 'missing', m.created_at, m.id) \
           UNION ALL SELECT m.id, 1, 1 FROM media_items m WHERE m.id = $1 AND NOT $2 AND m.item_type IN ('movie', 'episode', 'concert') \
             AND lisek_visible(m.library_id, m.age_rating, $4, $5, $6)) x ORDER BY s = 0, s, n",
    )
    .bind(item)
    .bind(what != What::Item)
    .bind(season)
    .bind(libraries)
    .bind(max_age)
    .bind(block_unrated)
    .fetch_all(pool)
    .await?)
}

/// Adds items at the end, in the given order; ones already there stay where
/// they are. The number added; `None`: not the account's playlist.
pub async fn append(pool: &PgPool, user: Uuid, id: Uuid, items: &[Uuid]) -> Result<Option<u64>, DbError> {
    let mut tx = pool.begin().await?;
    if !touch(&mut tx, user, id).await? {
        return Ok(None);
    }
    let added = sqlx::query(
        "INSERT INTO video_playlist_items (playlist_id, media_item_id, position) \
         SELECT $1, n.id, (SELECT coalesce(max(position), -1) FROM video_playlist_items WHERE playlist_id = $1) + n.at::int \
         FROM (SELECT id, min(at) AS at FROM unnest($2::uuid[]) WITH ORDINALITY AS u(id, at) GROUP BY id) n JOIN media_items m ON m.id = n.id \
         WHERE NOT EXISTS (SELECT 1 FROM video_playlist_items v WHERE v.playlist_id = $1 AND v.media_item_id = n.id) \
         ORDER BY n.at LIMIT greatest(0, $3 - (SELECT count(*) FROM video_playlist_items WHERE playlist_id = $1)) \
         ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(items)
    .bind(MAX_ITEMS)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(Some(added))
}

/// Takes one item out. False: not the account's playlist, or not in it.
pub async fn remove_item(pool: &PgPool, user: Uuid, id: Uuid, item: Uuid) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    if !touch(&mut tx, user, id).await? {
        return Ok(false);
    }
    let gone = sqlx::query("DELETE FROM video_playlist_items WHERE playlist_id = $1 AND media_item_id = $2").bind(id).bind(item).execute(&mut *tx).await?.rows_affected();
    tx.commit().await?;
    Ok(gone > 0)
}
