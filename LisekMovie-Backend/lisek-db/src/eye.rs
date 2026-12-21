//! Lisie Oko (Faza 38): the pool of usable frames (from trickplay), the
//! daily set, suggestions for answers, what is revealed after a round, and
//! the statistics of guesses. Every query for a player goes through the
//! account's restrictions (`lisek_visible`) and the excluded libraries.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::access::Restrictions;
use crate::{DbError, PgPool};

/// Trickplay sets whose frames were not measured yet (or changed since).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ScanTodo {
    pub item_id: Uuid,
    pub generated_at: DateTime<Utc>,
    pub interval_seconds: i32,
    pub tile_width: i32,
    pub tile_height: i32,
    pub grid_columns: i32,
    pub grid_rows: i32,
    pub thumbnail_count: i32,
    pub sheet_count: i32,
}

pub async fn scan_todo(pool: &PgPool, limit: i64) -> Result<Vec<ScanTodo>, DbError> {
    Ok(sqlx::query_as(
        "SELECT t.item_id, t.generated_at, t.interval_seconds, t.tile_width, t.tile_height, t.grid_columns, t.grid_rows, t.thumbnail_count, t.sheet_count \
         FROM media_trickplay t JOIN media_items m ON m.id = t.item_id \
         LEFT JOIN game_frame_scans s ON s.item_id = t.item_id \
         WHERE t.status = 'ready' AND m.item_type IN ('movie', 'episode') AND t.thumbnail_count > 0 \
           AND (s.item_id IS NULL OR s.generated_at <> t.generated_at) \
         ORDER BY t.generated_at LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub thumb: i32,
    pub quality: f32,
    pub focus_x: f32,
    pub focus_y: f32,
}

pub async fn save_frames(pool: &PgPool, item_id: Uuid, generated_at: DateTime<Utc>, frames: &[Frame]) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM game_frames WHERE item_id = $1").bind(item_id).execute(&mut *tx).await?;
    if !frames.is_empty() {
        let thumbs: Vec<i32> = frames.iter().map(|f| f.thumb).collect();
        let q: Vec<f32> = frames.iter().map(|f| f.quality).collect();
        let fx: Vec<f32> = frames.iter().map(|f| f.focus_x).collect();
        let fy: Vec<f32> = frames.iter().map(|f| f.focus_y).collect();
        sqlx::query(
            "INSERT INTO game_frames (item_id, thumb, quality, focus_x, focus_y) \
             SELECT $1, * FROM unnest($2::int[], $3::real[], $4::real[], $5::real[])",
        )
        .bind(item_id)
        .bind(&thumbs)
        .bind(&q)
        .bind(&fx)
        .bind(&fy)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "INSERT INTO game_frame_scans (item_id, generated_at, frames) VALUES ($1, $2, $3) \
         ON CONFLICT (item_id) DO UPDATE SET generated_at = $2, frames = $3, scanned_at = now()",
    )
    .bind(item_id)
    .bind(generated_at)
    .bind(frames.len() as i32)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Forgets every measurement (the administrator's "Przelicz pulę").
pub async fn reset_scans(pool: &PgPool) -> Result<(), DbError> {
    sqlx::query("DELETE FROM game_frame_scans").execute(pool).await?;
    Ok(())
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TrickplayGeometry {
    pub interval_seconds: i32,
    pub tile_width: i32,
    pub tile_height: i32,
    pub grid_columns: i32,
    pub grid_rows: i32,
    pub sheet_count: i32,
}

pub async fn geometry(pool: &PgPool, item_id: Uuid) -> Result<Option<TrickplayGeometry>, DbError> {
    Ok(sqlx::query_as(
        "SELECT interval_seconds, tile_width, tile_height, grid_columns, grid_rows, sheet_count FROM media_trickplay WHERE item_id = $1 AND status = 'ready'",
    )
    .bind(item_id)
    .fetch_optional(pool)
    .await?)
}

/// Which libraries count for an account: the account's restrictions,
/// minus the administrator's and the player's exclusions.
#[derive(Debug, Clone, Default)]
pub struct Scope {
    pub access: Restrictions,
    pub excluded: Vec<Uuid>,
}

/// The visibility condition for `m` (the item) and `r` (its series' representative).
const VISIBLE: &str = "NOT (m.library_id = ANY($1::uuid[])) AND m.file_state IS DISTINCT FROM 'missing' \
    AND lisek_visible(m.library_id, CASE WHEN m.item_type = 'episode' THEN r.age_rating ELSE m.age_rating END, $2, $3, $4)";
const JOIN_SERIES: &str = "LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series x ON x.id = e.series_id \
    LEFT JOIN media_items r ON r.id = x.representative_item_id";

#[derive(Debug, Clone, Copy, sqlx::FromRow)]
pub struct PoolFrame {
    pub item_id: Uuid,
    pub thumb: i32,
    pub focus_x: f32,
    pub focus_y: f32,
}

/// A random frame the account may see, from a title not in `used`.
pub async fn random_frame(pool: &PgPool, scope: &Scope, used: &[Uuid], series_used: &[Uuid]) -> Result<Option<PoolFrame>, DbError> {
    let (libs, age, unrated) = scope.access.binds();
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH items AS ( \
             SELECT DISTINCT m.id, e.series_id FROM game_frames f JOIN media_items m ON m.id = f.item_id {JOIN_SERIES} \
             WHERE {VISIBLE} AND NOT (m.id = ANY($5::uuid[])) AND (e.series_id IS NULL OR NOT (e.series_id = ANY($6::uuid[])))), \
         pick AS (SELECT id FROM items ORDER BY random() LIMIT 1) \
         SELECT f.item_id, f.thumb, f.focus_x, f.focus_y FROM game_frames f JOIN pick ON pick.id = f.item_id ORDER BY random() LIMIT 1"
    )))
    .bind(&scope.excluded)
    .bind(libs)
    .bind(age)
    .bind(unrated)
    .bind(used)
    .bind(series_used)
    .fetch_optional(pool)
    .await?)
}

/// Whether the account may see a frame of this item.
pub async fn frame_visible(pool: &PgPool, scope: &Scope, item_id: Uuid) -> Result<bool, DbError> {
    let (libs, age, unrated) = scope.access.binds();
    let (ok,): (bool,) = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT EXISTS (SELECT 1 FROM media_items m {JOIN_SERIES} WHERE m.id = $5 AND {VISIBLE})")))
        .bind(&scope.excluded)
        .bind(libs)
        .bind(age)
        .bind(unrated)
        .bind(item_id)
        .fetch_one(pool)
        .await?;
    Ok(ok)
}

pub async fn frame(pool: &PgPool, item_id: Uuid, thumb: i32) -> Result<Option<PoolFrame>, DbError> {
    Ok(sqlx::query_as("SELECT item_id, thumb, focus_x, focus_y FROM game_frames WHERE item_id = $1 AND thumb = $2")
        .bind(item_id)
        .bind(thumb)
        .fetch_optional(pool)
        .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct LibraryCoverage {
    pub library_id: Uuid,
    pub name: String,
    pub library_type: String,
    /// Films / episodes with usable frames.
    pub movies: i64,
    pub series: i64,
    pub episodes: i64,
    pub frames: i64,
    /// Titles in the library with trickplay still missing.
    pub without_trickplay: i64,
}

/// How many titles are ready per library. `scope` limits it to what one
/// account sees (exclusions are reported, not applied: `None` for the admin).
pub async fn coverage(pool: &PgPool, scope: Option<&Scope>) -> Result<Vec<LibraryCoverage>, DbError> {
    let (libs, age, unrated) = scope.map(|s| s.access.binds()).unwrap_or((None, None, false));
    Ok(sqlx::query_as(
        "SELECT l.id AS library_id, l.name, l.library_type, \
                count(DISTINCT m.id) FILTER (WHERE m.item_type = 'movie' AND f.item_id IS NOT NULL) AS movies, \
                count(DISTINCT e.series_id) FILTER (WHERE f.item_id IS NOT NULL) AS series, \
                count(DISTINCT m.id) FILTER (WHERE m.item_type = 'episode' AND f.item_id IS NOT NULL) AS episodes, \
                count(f.item_id) AS frames, \
                count(DISTINCT m.id) FILTER (WHERE m.item_type IN ('movie', 'episode') AND t.item_id IS NULL) AS without_trickplay \
         FROM libraries l \
         LEFT JOIN media_items m ON m.library_id = l.id AND m.item_type IN ('movie', 'episode') \
         LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series x ON x.id = e.series_id \
         LEFT JOIN media_items r ON r.id = x.representative_item_id \
         LEFT JOIN media_trickplay t ON t.item_id = m.id AND t.status = 'ready' \
         LEFT JOIN game_frames f ON f.item_id = m.id \
         WHERE l.library_type IN ('movies', 'tv_shows') \
           AND (m.id IS NULL OR lisek_visible(m.library_id, CASE WHEN m.item_type = 'episode' THEN r.age_rating ELSE m.age_rating END, $1, $2, $3)) \
           AND ($1::uuid[] IS NULL OR l.id = ANY($1)) \
         GROUP BY l.id, l.name, l.library_type ORDER BY l.name",
    )
    .bind(libs)
    .bind(age)
    .bind(unrated)
    .fetch_all(pool)
    .await?)
}

// --- Daily set --------------------------------------------------------------------------------

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DailyRound {
    pub idx: i32,
    pub item_id: Uuid,
    pub thumb: i32,
    pub difficulty: String,
}

pub async fn daily(pool: &PgPool, day: NaiveDate) -> Result<Vec<DailyRound>, DbError> {
    Ok(sqlx::query_as("SELECT idx, item_id, thumb, difficulty FROM game_daily WHERE day = $1 ORDER BY idx").bind(day).fetch_all(pool).await?)
}

/// Every usable (item, thumb, series) outside the excluded libraries, in a
/// stable order (the daily draw picks from it with the day's seed).
pub async fn global_pool(pool: &PgPool, excluded: &[Uuid]) -> Result<Vec<(Uuid, i32, Option<Uuid>)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT f.item_id, f.thumb, e.series_id FROM game_frames f JOIN media_items m ON m.id = f.item_id \
         LEFT JOIN episodes e ON e.media_item_id = m.id \
         WHERE NOT (m.library_id = ANY($1::uuid[])) AND m.file_state IS DISTINCT FROM 'missing' ORDER BY f.item_id, f.thumb",
    )
    .bind(excluded)
    .fetch_all(pool)
    .await?)
}

/// Stores the day's set once (a concurrent draw loses quietly).
pub async fn save_daily(pool: &PgPool, day: NaiveDate, rounds: &[(Uuid, i32, String)]) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    let (exists,): (bool,) = sqlx::query_as("SELECT EXISTS (SELECT 1 FROM game_daily WHERE day = $1)").bind(day).fetch_one(&mut *tx).await?;
    if !exists {
        for (i, (item, thumb, difficulty)) in rounds.iter().enumerate() {
            sqlx::query("INSERT INTO game_daily (day, idx, item_id, thumb, difficulty) VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING")
                .bind(day)
                .bind(i as i32)
                .bind(item)
                .bind(thumb)
                .bind(difficulty)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

// --- Picture tokens -----------------------------------------------------------------------------

pub async fn add_frame_token(pool: &PgPool, token_hash: &str, run_id: Uuid, round: i32, step: i32) -> Result<(), DbError> {
    sqlx::query("INSERT INTO game_frame_tokens (token_hash, run_id, round, step, expires_at) VALUES ($1, $2, $3, $4, now() + interval '2 hours')")
        .bind(token_hash)
        .bind(run_id)
        .bind(round)
        .bind(step)
        .execute(pool)
        .await?;
    Ok(())
}

/// `(run, round, step)` of a picture address (its owner only).
pub async fn frame_token(pool: &PgPool, token_hash: &str, user_id: Uuid) -> Result<Option<(Uuid, i32, i32)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT t.run_id, t.round, t.step FROM game_frame_tokens t JOIN game_runs r ON r.id = t.run_id \
         WHERE t.token_hash = $1 AND t.expires_at > now() AND r.user_id = $2",
    )
    .bind(token_hash)
    .bind(user_id)
    .fetch_optional(pool)
    .await?)
}

pub async fn purge_tokens(pool: &PgPool) -> Result<u64, DbError> {
    Ok(sqlx::query("DELETE FROM game_frame_tokens WHERE expires_at < now()").execute(pool).await?.rows_affected())
}

// --- Answers ------------------------------------------------------------------------------------------

/// What a frame shows (never sent before the round ends).
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Answer {
    pub item_id: Uuid,
    pub library_id: Uuid,
    /// The film's or the series' title.
    pub title: String,
    pub folded: String,
    pub year: Option<i32>,
    pub series_id: Option<Uuid>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub episode_title: Option<String>,
    /// Item whose poster is shown (the film, or the series' representative).
    pub poster_item: Uuid,
    #[schema(value_type = Vec<String>)]
    pub genres: serde_json::Value,
}

pub async fn answer(pool: &PgPool, item_id: Uuid) -> Result<Option<Answer>, DbError> {
    Ok(sqlx::query_as(
        "SELECT m.id AS item_id, m.library_id, COALESCE(x.title, m.title) AS title, lisek_fold(COALESCE(x.title, m.title)) AS folded, \
                COALESCE(r.year, m.year) AS year, x.id AS series_id, e.season_number AS season, e.episode_number AS episode, \
                CASE WHEN x.id IS NOT NULL THEN m.metadata->'provider_data'->'episode'->>'title' END AS episode_title, \
                COALESCE(r.id, m.id) AS poster_item, \
                COALESCE(CASE WHEN jsonb_typeof(COALESCE(r.metadata, m.metadata)->'provider_data'->'genres') = 'array' \
                              THEN COALESCE(r.metadata, m.metadata)->'provider_data'->'genres' END, '[]'::jsonb) AS genres \
         FROM media_items m LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series x ON x.id = e.series_id \
         LEFT JOIN media_items r ON r.id = x.representative_item_id WHERE m.id = $1",
    )
    .bind(item_id)
    .fetch_optional(pool)
    .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Suggestion {
    /// `movie`, `series` or `concert`.
    pub kind: String,
    /// The film's item id, or the series' id.
    pub id: Uuid,
    pub title: String,
    pub year: Option<i32>,
    /// Item whose poster to show.
    pub poster_item: Uuid,
    pub library: String,
}

/// Titles matching what the player typed, from the libraries in `scope`
/// (films and series; concerts when allowed). Case and Polish letters do
/// not matter; the original title matches too.
pub async fn suggest(pool: &PgPool, scope: &Scope, query: &str, concerts: bool, limit: i64) -> Result<Vec<Suggestion>, DbError> {
    let (libs, age, unrated) = scope.access.binds();
    Ok(sqlx::query_as(
        "WITH q AS (SELECT lisek_fold($5) AS q), \
         films AS ( \
             SELECT CASE WHEN m.item_type = 'concert' THEN 'concert' ELSE 'movie' END AS kind, m.id, m.title, m.year, m.id AS poster_item, l.name AS library, \
                    lisek_fold(m.title) AS f, lisek_fold(m.metadata->'provider_data'->>'original_title') AS o \
             FROM media_items m JOIN libraries l ON l.id = m.library_id \
             WHERE (m.item_type = 'movie' OR ($6 AND m.item_type = 'concert')) AND NOT (m.library_id = ANY($1::uuid[])) \
               AND lisek_visible(m.library_id, m.age_rating, $2, $3, $4)), \
         shows AS ( \
             SELECT 'series' AS kind, x.id, x.title, r.year, r.id AS poster_item, l.name AS library, lisek_fold(x.title) AS f, \
                    lisek_fold(r.metadata->'provider_data'->>'original_title') AS o \
             FROM series x JOIN media_items r ON r.id = x.representative_item_id JOIN libraries l ON l.id = x.library_id \
             WHERE NOT (x.library_id = ANY($1::uuid[])) AND lisek_visible(x.library_id, r.age_rating, $2, $3, $4)), \
         alltitles AS (SELECT * FROM films UNION ALL SELECT * FROM shows) \
         SELECT kind, id, title, year, poster_item, library FROM alltitles, q \
         WHERE length(q.q) > 0 AND (f LIKE '%' || q.q || '%' OR COALESCE(o, '') LIKE '%' || q.q || '%') \
         ORDER BY (f LIKE q.q || '%') DESC, (f = q.q) DESC, similarity(f, q.q) DESC, title, year LIMIT $7",
    )
    .bind(&scope.excluded)
    .bind(libs)
    .bind(age)
    .bind(unrated)
    .bind(query)
    .bind(concerts)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// What a suggestion stands for, if the account may see it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Picked {
    pub folded: String,
    pub title: String,
    pub year: Option<i32>,
    pub series_id: Option<Uuid>,
}

pub async fn picked(pool: &PgPool, scope: &Scope, kind: &str, id: Uuid) -> Result<Option<Picked>, DbError> {
    let (libs, age, unrated) = scope.access.binds();
    let sql = if kind == "series" {
        "SELECT lisek_fold(x.title) AS folded, x.title, r.year, x.id AS series_id FROM series x JOIN media_items r ON r.id = x.representative_item_id \
         WHERE x.id = $5 AND NOT (x.library_id = ANY($1::uuid[])) AND lisek_visible(x.library_id, r.age_rating, $2, $3, $4)"
    } else {
        "SELECT lisek_fold(m.title) AS folded, m.title, m.year, NULL::uuid AS series_id FROM media_items m \
         WHERE m.id = $5 AND m.item_type IN ('movie', 'concert') AND NOT (m.library_id = ANY($1::uuid[])) AND lisek_visible(m.library_id, m.age_rating, $2, $3, $4)"
    };
    Ok(sqlx::query_as(sql).bind(&scope.excluded).bind(libs).bind(age).bind(unrated).bind(id).fetch_optional(pool).await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct SeasonEpisodes {
    pub season: i32,
    pub episodes: Vec<i32>,
}

/// Seasons and episode numbers of a series the account may see.
pub async fn seasons(pool: &PgPool, scope: &Scope, series_id: Uuid) -> Result<Vec<SeasonEpisodes>, DbError> {
    let (libs, age, unrated) = scope.access.binds();
    Ok(sqlx::query_as(
        "SELECT e.season_number AS season, array_agg(DISTINCT e.episode_number ORDER BY e.episode_number) AS episodes \
         FROM episodes e JOIN series x ON x.id = e.series_id JOIN media_items r ON r.id = x.representative_item_id \
         WHERE e.series_id = $5 AND NOT (x.library_id = ANY($1::uuid[])) AND lisek_visible(x.library_id, r.age_rating, $2, $3, $4) \
         GROUP BY e.season_number ORDER BY e.season_number",
    )
    .bind(&scope.excluded)
    .bind(libs)
    .bind(age)
    .bind(unrated)
    .bind(series_id)
    .fetch_all(pool)
    .await?)
}

pub struct NewGuess<'a> {
    pub run_id: Uuid,
    pub user_id: Uuid,
    pub round: i32,
    pub answer: &'a Answer,
    pub difficulty: &'a str,
    pub correct: bool,
    pub season_ok: bool,
    pub episode_ok: bool,
    pub attempts: i32,
    pub zooms: i32,
    pub skipped: bool,
    pub response_ms: i32,
    pub points: i32,
    pub wrong: &'a [String],
    /// Faza 40: answered from the six-title list.
    pub choices: bool,
}

pub async fn add_guess(pool: &PgPool, g: &NewGuess<'_>) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO game_guesses (run_id, user_id, round, item_id, series_id, title, difficulty, correct, season_ok, episode_ok, attempts, zooms, skipped, response_ms, points, wrong_titles, choices) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
    )
    .bind(g.run_id)
    .bind(g.user_id)
    .bind(g.round)
    .bind(g.answer.item_id)
    .bind(g.answer.series_id)
    .bind(&g.answer.title)
    .bind(g.difficulty)
    .bind(g.correct)
    .bind(g.season_ok)
    .bind(g.episode_ok)
    .bind(g.attempts)
    .bind(g.zooms)
    .bind(g.skipped)
    .bind(g.response_ms)
    .bind(g.points)
    .bind(g.wrong)
    .bind(g.choices)
    .execute(pool)
    .await?;
    Ok(())
}

// --- Statistics ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct LevelAccuracy {
    pub difficulty: String,
    pub rounds: i64,
    pub correct: i64,
    pub avg_response_ms: f64,
    pub avg_zooms: f64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct HardTitle {
    pub title: String,
    pub item_id: Option<Uuid>,
    pub rounds: i64,
    pub correct: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Mistake {
    pub title: String,
    pub answered: String,
    pub times: i64,
}

pub async fn accuracy(pool: &PgPool, from: DateTime<Utc>, to: DateTime<Utc>, users: &[Uuid]) -> Result<Vec<LevelAccuracy>, DbError> {
    Ok(sqlx::query_as(
        "SELECT difficulty, count(*) AS rounds, count(*) FILTER (WHERE correct) AS correct, \
                COALESCE(avg(response_ms), 0)::float8 AS avg_response_ms, COALESCE(avg(zooms), 0)::float8 AS avg_zooms \
         FROM game_guesses WHERE created_at >= $1 AND created_at < $2 AND (cardinality($3::uuid[]) = 0 OR user_id = ANY($3)) \
         GROUP BY difficulty ORDER BY array_position(ARRAY['easy','medium','hard','very_hard'], difficulty)",
    )
    .bind(from)
    .bind(to)
    .bind(users)
    .fetch_all(pool)
    .await?)
}

/// Titles guessed least often (at least `min_rounds` frames shown).
pub async fn hardest(pool: &PgPool, from: DateTime<Utc>, to: DateTime<Utc>, users: &[Uuid], min_rounds: i64, limit: i64) -> Result<Vec<HardTitle>, DbError> {
    Ok(sqlx::query_as(
        "SELECT title, (array_agg(item_id))[1] AS item_id, count(*) AS rounds, count(*) FILTER (WHERE correct) AS correct \
         FROM game_guesses WHERE created_at >= $1 AND created_at < $2 AND (cardinality($3::uuid[]) = 0 OR user_id = ANY($3)) \
         GROUP BY title HAVING count(*) >= $4 \
         ORDER BY count(*) FILTER (WHERE correct)::float8 / count(*), count(*) DESC, title LIMIT $5",
    )
    .bind(from)
    .bind(to)
    .bind(users)
    .bind(min_rounds)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn mistakes(pool: &PgPool, from: DateTime<Utc>, to: DateTime<Utc>, users: &[Uuid], limit: i64) -> Result<Vec<Mistake>, DbError> {
    Ok(sqlx::query_as(
        "SELECT title, w AS answered, count(*) AS times FROM game_guesses, unnest(wrong_titles) w \
         WHERE created_at >= $1 AND created_at < $2 AND (cardinality($3::uuid[]) = 0 OR user_id = ANY($3)) \
         GROUP BY title, w ORDER BY times DESC, title LIMIT $4",
    )
    .bind(from)
    .bind(to)
    .bind(users)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}
