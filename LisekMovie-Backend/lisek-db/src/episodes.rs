//! Episode order: what a player offers after an episode ends.

use sqlx::PgPool;
use uuid::Uuid;

use crate::DbError;

/// The episode a player offers after `item_id`.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct NextEpisode {
    pub id: Uuid,
    pub title: String,
    pub season: i32,
    pub episode: i32,
    pub end_episode: Option<i32>,
    pub overview: Option<String>,
    pub duration_seconds: Option<f64>,
}

/// The next episode of the same series: the lowest (season, episode) after
/// the current one's last episode (a double episode `E01-E02` is followed
/// by `E03`). Specials (season 0) are only offered after a special. Another
/// copy of the same episode (a second file, other quality) is skipped.
/// `None` for a movie, an unknown id or the last episode.
pub async fn next_episode(pool: &PgPool, item_id: Uuid) -> Result<Option<NextEpisode>, DbError> {
    Ok(sqlx::query_as(
        r#"
        WITH current AS (
            SELECT series_id, season_number, coalesce(end_episode_number, episode_number) AS last_episode
            FROM episodes WHERE media_item_id = $1
        )
        SELECT e.media_item_id AS id, m.title, e.season_number AS season, e.episode_number AS episode,
               e.end_episode_number AS end_episode, m.overview, m.duration_seconds
        FROM current c
        JOIN episodes e ON e.series_id = c.series_id
        JOIN media_items m ON m.id = e.media_item_id
        WHERE (e.season_number, e.episode_number) > (c.season_number, c.last_episode)
          AND (e.season_number > 0 OR c.season_number = 0)
        ORDER BY e.season_number, e.episode_number, m.created_at, e.media_item_id
        LIMIT 1
        "#,
    )
    .bind(item_id)
    .fetch_optional(pool)
    .await?)
}

/// Every episode of the series `item_id` (an episode) belongs to, in
/// season/episode order. Empty for a movie or an unknown id.
pub async fn series_episode_ids(pool: &PgPool, item_id: Uuid) -> Result<Vec<Uuid>, DbError> {
    let rows: Vec<(Uuid,)> = sqlx::query_as(
        "SELECT e.media_item_id FROM episodes e
         WHERE e.series_id = (SELECT series_id FROM episodes WHERE media_item_id = $1)
         ORDER BY e.season_number, e.episode_number, e.media_item_id",
    )
    .bind(item_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

/// The last episode number of a multi-episode file (`S01E01-E02` → 2).
pub async fn end_episode(pool: &PgPool, item_id: Uuid) -> Result<Option<i32>, DbError> {
    let row: Option<(Option<i32>,)> =
        sqlx::query_as("SELECT end_episode_number FROM media_items WHERE id = $1")
            .bind(item_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|(end,)| end))
}

/// Faza 49: one thing to go on with (`/api/me/continue`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ContinueWatching {
    pub id: Uuid,
    /// `resume`: started and not finished. `next_episode`: the episode after
    /// the last one watched.
    pub reason: String,
    /// `movie`, `episode` or `concert`.
    pub item_type: String,
    pub title: String,
    pub series_title: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub position_seconds: f64,
    pub duration_seconds: Option<f64>,
    /// False: the file is missing ("Niedostępne").
    pub available: bool,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// Films and series the account is in the middle of, the last watched
/// first; a series once: the episode it stopped in, or the next one.
pub async fn continue_watching(pool: &PgPool, user_id: Uuid, access: &crate::access::Restrictions, limit: i64) -> Result<Vec<ContinueWatching>, DbError> {
    let (libraries, max_age, block_unrated) = access.binds();
    Ok(sqlx::query_as(
        r#"
        WITH last AS (
            SELECT DISTINCT ON (coalesce(e.series_id, u.item_id)) u.item_id, u.position_seconds, u.updated_at,
                   e.series_id, e.season_number, coalesce(e.end_episode_number, e.episode_number) AS last_episode
            FROM user_media_state u LEFT JOIN episodes e ON e.media_item_id = u.item_id
            WHERE u.user_id = $1 AND (u.position_seconds > 0 OR (u.watched AND e.series_id IS NOT NULL))
            ORDER BY coalesce(e.series_id, u.item_id), u.updated_at DESC, u.item_id
        ), goal AS (
            SELECT item_id AS id, 'resume' AS reason, position_seconds, updated_at FROM last WHERE position_seconds > 0
            UNION ALL
            SELECT n.media_item_id, 'next_episode', 0, l.updated_at FROM last l CROSS JOIN LATERAL (
                SELECT e.media_item_id FROM episodes e JOIN media_items m ON m.id = e.media_item_id
                WHERE e.series_id = l.series_id AND (e.season_number, e.episode_number) > (l.season_number, l.last_episode)
                  AND (e.season_number > 0 OR l.season_number = 0)
                ORDER BY e.season_number, e.episode_number, m.created_at, e.media_item_id LIMIT 1) n
            WHERE l.position_seconds = 0
        )
        SELECT g.id, g.reason, m.item_type, m.title, x.title AS series_title, m.season_number AS season, m.episode_number AS episode,
               g.position_seconds::float8 AS position_seconds, m.duration_seconds, m.file_state IS DISTINCT FROM 'missing' AS available, g.updated_at
        FROM goal g JOIN media_items m ON m.id = g.id
        LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series x ON x.id = e.series_id
        WHERE lisek_visible(m.library_id, m.age_rating, $2, $3, $4)
        ORDER BY g.updated_at DESC, g.id LIMIT $5
        "#,
    )
    .bind(user_id)
    .bind(libraries)
    .bind(max_age)
    .bind(block_unrated)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}
