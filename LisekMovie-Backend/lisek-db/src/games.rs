//! Mini-games (Faza 8, rebuilt in Faza 38): the registry, tickets, scores,
//! leaderboards, player settings, achievements, administration and the
//! games' statistics. Lisie Oko's frames and rounds are in `eye.rs`.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use sqlx::{Postgres, QueryBuilder};
use uuid::Uuid;

use crate::{DbError, PgPool};

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Game {
    pub game_key: String,
    pub name: String,
    pub enabled: bool,
    pub sort_order: i32,
    pub leaderboard_enabled: bool,
    /// Games an account may start per day (`null`: no limit).
    pub daily_limit: Option<i32>,
    #[schema(value_type = Object)]
    pub settings: serde_json::Value,
}

const GAME_COLS: &str = "game_key, name, enabled, sort_order, leaderboard_enabled, daily_limit, settings";

/// Faza 8's row (kept for old callers of the leaderboard).
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Score {
    pub username: String,
    pub score: i32,
}

pub async fn list(pool: &PgPool, admin: bool) -> Result<Vec<Game>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {GAME_COLS} FROM games WHERE enabled OR $1 ORDER BY sort_order, name")))
        .bind(admin)
        .fetch_all(pool)
        .await?)
}

pub async fn get(pool: &PgPool, key: &str) -> Result<Option<Game>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {GAME_COLS} FROM games WHERE game_key = $1"))).bind(key).fetch_optional(pool).await?)
}

pub async fn set_enabled(pool: &PgPool, key: &str, enabled: bool) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE games SET enabled = $2 WHERE game_key = $1").bind(key).bind(enabled).execute(pool).await?.rows_affected() > 0)
}

pub struct GameUpdate {
    pub enabled: bool,
    pub leaderboard_enabled: bool,
    pub daily_limit: Option<i32>,
    pub settings: Option<serde_json::Value>,
}

pub async fn update(pool: &PgPool, key: &str, u: &GameUpdate) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "UPDATE games SET enabled = $2, leaderboard_enabled = $3, daily_limit = $4, settings = COALESCE($5, settings) WHERE game_key = $1",
    )
    .bind(key)
    .bind(u.enabled)
    .bind(u.leaderboard_enabled)
    .bind(u.daily_limit)
    .bind(&u.settings)
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}

pub async fn enabled(pool: &PgPool, key: &str) -> Result<bool, DbError> {
    let (enabled,): (bool,) = sqlx::query_as("SELECT EXISTS(SELECT 1 FROM games WHERE game_key = $1 AND enabled)").bind(key).fetch_one(pool).await?;
    Ok(enabled)
}

/// Faza 8's leaderboard: the best score of each account.
pub async fn leaderboard(pool: &PgPool, key: &str) -> Result<Vec<Score>, DbError> {
    Ok(sqlx::query_as(
        "SELECT u.username, MAX(s.score) AS score FROM game_scores s JOIN users u ON u.id = s.user_id \
         WHERE game_key = $1 AND s.removed_at IS NULL GROUP BY u.id, u.username ORDER BY score DESC, u.username LIMIT 50",
    )
    .bind(key)
    .fetch_all(pool)
    .await?)
}

// --- Tickets ---------------------------------------------------------------------------

/// Games the account started today (local day of `timezone`).
pub async fn runs_today(pool: &PgPool, user_id: Uuid, key: &str, timezone: &str) -> Result<i64, DbError> {
    let (n,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM game_runs WHERE user_id = $1 AND game_key = $2 \
           AND (started_at AT TIME ZONE $3)::date = (now() AT TIME ZONE $3)::date",
    )
    .bind(user_id)
    .bind(key)
    .bind(timezone)
    .fetch_one(pool)
    .await?;
    Ok(n)
}

/// Tickets asked for in the last minute (a flood limit).
pub async fn runs_last_minute(pool: &PgPool, user_id: Uuid) -> Result<i64, DbError> {
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM game_runs WHERE user_id = $1 AND started_at > now() - interval '1 minute'")
        .bind(user_id)
        .fetch_one(pool)
        .await?;
    Ok(n)
}

pub struct NewRun<'a> {
    pub token_hash: &'a str,
    pub user_id: Uuid,
    pub game: &'a str,
    pub difficulty: &'a str,
    pub mode: &'a str,
    pub seed: u32,
    pub params: serde_json::Value,
    pub state: Option<serde_json::Value>,
    pub day: Option<NaiveDate>,
}

pub async fn create_run(pool: &PgPool, r: &NewRun<'_>) -> Result<Uuid, DbError> {
    let (id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO game_runs (token_hash, user_id, game_key, difficulty, mode, seed, params, state, day) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(r.token_hash)
    .bind(r.user_id)
    .bind(r.game)
    .bind(r.difficulty)
    .bind(r.mode)
    .bind(i64::from(r.seed))
    .bind(&r.params)
    .bind(&r.state)
    .bind(r.day)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Run {
    pub id: Uuid,
    pub user_id: Uuid,
    pub game_key: String,
    pub difficulty: String,
    pub mode: String,
    pub seed: i64,
    pub params: serde_json::Value,
    pub started_at: DateTime<Utc>,
    pub status: String,
    pub state: Option<serde_json::Value>,
    pub day: Option<NaiveDate>,
}

const RUN_COLS: &str = "id, user_id, game_key, difficulty, mode, seed, params, started_at, status, state, day";

pub async fn run_by_token(pool: &PgPool, token_hash: &str) -> Result<Option<Run>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {RUN_COLS} FROM game_runs WHERE token_hash = $1"))).bind(token_hash).fetch_optional(pool).await?)
}

pub async fn daily_run(pool: &PgPool, user_id: Uuid, day: NaiveDate) -> Result<Option<Run>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {RUN_COLS} FROM game_runs WHERE user_id = $1 AND day = $2"))).bind(user_id).bind(day).fetch_optional(pool).await?)
}

/// Closes an open ticket; `false` when it was already used (one use only).
pub async fn close_run(pool: &PgPool, id: Uuid, status: &str, reason: Option<&str>) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE game_runs SET status = $2, reject_reason = $3, finished_at = now() WHERE id = $1 AND status = 'open'")
        .bind(id)
        .bind(status)
        .bind(reason)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

pub async fn save_state(pool: &PgPool, id: Uuid, state: &serde_json::Value) -> Result<(), DbError> {
    sqlx::query("UPDATE game_runs SET state = $2 WHERE id = $1").bind(id).bind(state).execute(pool).await?;
    Ok(())
}

// --- Scores ----------------------------------------------------------------------------

pub struct NewScore<'a> {
    pub game: &'a str,
    pub user_id: Uuid,
    pub difficulty: &'a str,
    pub mode: &'a str,
    pub score: i32,
    pub run_id: Option<Uuid>,
    pub duration_ms: i32,
    pub meta: serde_json::Value,
    pub verified: bool,
}

/// Saves a score and the day's summary; returns the score's id.
pub async fn insert_score(pool: &PgPool, s: &NewScore<'_>, timezone: &str) -> Result<Uuid, DbError> {
    let mut tx = pool.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO game_scores (game_key, user_id, score, difficulty, mode, run_id, duration_ms, meta, verified) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(s.game)
    .bind(s.user_id)
    .bind(s.score)
    .bind(s.difficulty)
    .bind(s.mode)
    .bind(s.run_id)
    .bind(s.duration_ms)
    .bind(&s.meta)
    .bind(s.verified)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_stats_daily (day, game_key, difficulty, user_id, runs, seconds, best) \
         VALUES ((now() AT TIME ZONE $1)::date, $2, $3, $4, 1, $5, $6) \
         ON CONFLICT (day, game_key, difficulty, user_id) DO UPDATE SET runs = game_stats_daily.runs + 1, \
           seconds = game_stats_daily.seconds + EXCLUDED.seconds, best = GREATEST(game_stats_daily.best, EXCLUDED.best)",
    )
    .bind(timezone)
    .bind(s.game)
    .bind(s.difficulty)
    .bind(s.user_id)
    .bind(i64::from(s.duration_ms / 1000))
    .bind(s.score)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

/// Best score of the account on one board before `excluding` (a new score).
pub async fn personal_best(pool: &PgPool, user_id: Uuid, game: &str, difficulty: &str, mode: &str, excluding: Option<Uuid>) -> Result<Option<i32>, DbError> {
    let (best,): (Option<i32>,) = sqlx::query_as(
        "SELECT max(score) FROM game_scores WHERE user_id = $1 AND game_key = $2 AND difficulty = $3 AND mode = $4 \
           AND removed_at IS NULL AND ($5::uuid IS NULL OR id <> $5)",
    )
    .bind(user_id)
    .bind(game)
    .bind(difficulty)
    .bind(mode)
    .bind(excluding)
    .fetch_one(pool)
    .await?;
    Ok(best)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct BoardRow {
    pub rank: i64,
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub score: i32,
    pub achieved_at: DateTime<Utc>,
    /// Latest achievements (keys), shown as badges.
    pub badges: Vec<String>,
}

/// One board (game, level, mode) since `since`: the best score of each
/// account, accounts hiding from the board left out (except `me`).
/// Returns the top `limit` and `me`'s own row.
pub async fn board(pool: &PgPool, game: &str, difficulty: &str, mode: &str, since: Option<DateTime<Utc>>, limit: i64, me: Uuid) -> Result<(Vec<BoardRow>, Option<BoardRow>), DbError> {
    let rows: Vec<BoardRow> = sqlx::query_as(
        "WITH best AS ( \
             SELECT DISTINCT ON (user_id) user_id, score, achieved_at FROM game_scores \
             WHERE game_key = $1 AND difficulty = $2 AND mode = $3 AND removed_at IS NULL AND ($4::timestamptz IS NULL OR achieved_at >= $4) \
             ORDER BY user_id, score DESC, achieved_at), \
         shown AS ( \
             SELECT b.*, u.username, u.avatar_version FROM best b JOIN users u ON u.id = b.user_id \
             LEFT JOIN game_user_settings gs ON gs.user_id = b.user_id \
             WHERE NOT COALESCE((gs.settings->>'hidden')::boolean, false) OR b.user_id = $5), \
         ranked AS (SELECT rank() OVER (ORDER BY score DESC, achieved_at) AS rank, * FROM shown) \
         SELECT r.rank, r.user_id, r.username, r.avatar_version, r.score, r.achieved_at, \
                COALESCE((SELECT array_agg(achievement) FROM (SELECT achievement FROM game_achievements a \
                          WHERE a.user_id = r.user_id ORDER BY unlocked_at DESC LIMIT 3) x), '{}') AS badges \
         FROM ranked r WHERE r.rank <= $6 OR r.user_id = $5 ORDER BY r.rank, r.username",
    )
    .bind(game)
    .bind(difficulty)
    .bind(mode)
    .bind(since)
    .bind(me)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let mine = rows.iter().find(|r| r.user_id == me).cloned();
    Ok((rows.into_iter().filter(|r| r.rank <= limit).collect(), mine))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct HistoryRow {
    pub id: Uuid,
    pub game_key: String,
    pub difficulty: String,
    pub mode: String,
    pub score: i32,
    pub duration_ms: i32,
    pub verified: bool,
    #[schema(value_type = Object)]
    pub meta: serde_json::Value,
    pub achieved_at: DateTime<Utc>,
}

pub async fn history(pool: &PgPool, user_id: Uuid, game: Option<&str>, limit: i64) -> Result<Vec<HistoryRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, game_key, difficulty, mode, score, duration_ms, verified, meta, achieved_at FROM game_scores \
         WHERE user_id = $1 AND removed_at IS NULL AND ($2::text IS NULL OR game_key = $2) ORDER BY achieved_at DESC LIMIT $3",
    )
    .bind(user_id)
    .bind(game)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Record {
    pub game_key: String,
    pub difficulty: String,
    pub mode: String,
    pub best: i32,
    pub runs: i64,
}

pub async fn records(pool: &PgPool, user_id: Uuid) -> Result<Vec<Record>, DbError> {
    Ok(sqlx::query_as(
        "SELECT game_key, difficulty, mode, max(score) AS best, count(*) AS runs FROM game_scores \
         WHERE user_id = $1 AND removed_at IS NULL GROUP BY game_key, difficulty, mode ORDER BY game_key, difficulty, mode",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?)
}

// --- Player settings and achievements ----------------------------------------------------

pub async fn user_settings(pool: &PgPool, user_id: Uuid) -> Result<Option<serde_json::Value>, DbError> {
    Ok(sqlx::query_scalar("SELECT settings FROM game_user_settings WHERE user_id = $1").bind(user_id).fetch_optional(pool).await?)
}

pub async fn save_user_settings(pool: &PgPool, user_id: Uuid, settings: &serde_json::Value) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO game_user_settings (user_id, settings) VALUES ($1, $2) \
         ON CONFLICT (user_id) DO UPDATE SET settings = $2, updated_at = now()",
    )
    .bind(user_id)
    .bind(settings)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Unlocked {
    pub achievement: String,
    pub unlocked_at: DateTime<Utc>,
}

pub async fn achievements(pool: &PgPool, user_id: Uuid) -> Result<Vec<Unlocked>, DbError> {
    Ok(sqlx::query_as("SELECT achievement, unlocked_at FROM game_achievements WHERE user_id = $1 ORDER BY unlocked_at")
        .bind(user_id)
        .fetch_all(pool)
        .await?)
}

/// Records achievements; returns the ones that are new.
pub async fn unlock(pool: &PgPool, user_id: Uuid, keys: &[&str]) -> Result<Vec<String>, DbError> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let keys: Vec<String> = keys.iter().map(|k| (*k).to_owned()).collect();
    Ok(sqlx::query_scalar(
        "INSERT INTO game_achievements (user_id, achievement) SELECT $1, k FROM unnest($2::text[]) k \
         ON CONFLICT DO NOTHING RETURNING achievement",
    )
    .bind(user_id)
    .bind(&keys)
    .fetch_all(pool)
    .await?)
}

type ScoreFacts = (i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64);

/// The numbers the achievements are checked against (`lisek_games::achievements::Metric`, by name).
pub async fn facts(pool: &PgPool, user_id: Uuid, timezone: &str) -> Result<Vec<(String, i64)>, DbError> {
    let row: ScoreFacts = sqlx::query_as(
        "SELECT \
           count(*) FILTER (WHERE game_key = 'flappy-fox'), \
           COALESCE(max(score) FILTER (WHERE game_key = 'flappy-fox'), 0)::bigint, \
           COALESCE(max(score) FILTER (WHERE game_key = 'flappy-fox' AND difficulty = 'hard'), 0)::bigint, \
           COALESCE(max(score) FILTER (WHERE game_key = 'flappy-fox' AND difficulty = 'nightmare'), 0)::bigint, \
           COALESCE(max((meta->>'feathers')::bigint) FILTER (WHERE game_key = 'flappy-fox'), 0), \
           COALESCE(max((meta->>'combo')::bigint) FILTER (WHERE game_key = 'flappy-fox'), 0), \
           COALESCE(sum((meta->>'powerups')::bigint) FILTER (WHERE game_key = 'flappy-fox'), 0)::bigint, \
           count(*) FILTER (WHERE game_key = 'dlugi-lis'), \
           COALESCE(max((meta->>'length')::bigint) FILTER (WHERE game_key = 'dlugi-lis'), 0), \
           COALESCE(max(score) FILTER (WHERE game_key = 'dlugi-lis'), 0)::bigint, \
           COALESCE(max(score) FILTER (WHERE game_key = 'dlugi-lis' AND difficulty = 'hard'), 0)::bigint, \
           COALESCE(max(score) FILTER (WHERE game_key = 'dlugi-lis' AND difficulty = 'nightmare'), 0)::bigint, \
           COALESCE(max(score) FILTER (WHERE game_key = 'dlugi-lis' AND mode = 'obstacles'), 0)::bigint, \
           COALESCE(max(score) FILTER (WHERE game_key = 'dlugi-lis' AND mode = 'marathon'), 0)::bigint, \
           COALESCE(sum((meta->>'goldens')::bigint) FILTER (WHERE game_key = 'dlugi-lis'), 0)::bigint \
         FROM game_scores WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    let totals: (i64, i64) = sqlx::query_as("SELECT count(DISTINCT game_key), (COALESCE(sum(duration_ms), 0) / 60000)::bigint FROM game_scores WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(pool)
        .await?;
    let eye: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE correct), \
                count(*) FILTER (WHERE correct AND difficulty = 'very_hard'), \
                count(*) FILTER (WHERE correct AND series_id IS NOT NULL AND season_ok AND episode_ok), \
                count(*) FILTER (WHERE correct AND difficulty IN ('hard', 'very_hard') AND zooms = 0), \
                COALESCE((SELECT max(c) FROM (SELECT count(*) AS c FROM ( \
                    SELECT correct, row_number() OVER (ORDER BY created_at, id) - row_number() OVER (PARTITION BY correct ORDER BY created_at, id) AS grp \
                    FROM game_guesses WHERE user_id = $1) g WHERE correct GROUP BY grp) x), 0) \
         FROM game_guesses WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    let daily: (i64, i64, i64) = sqlx::query_as(
        "WITH d AS (SELECT DISTINCT r.day, s.meta FROM game_runs r JOIN game_scores s ON s.run_id = r.id \
                    WHERE r.user_id = $1 AND r.day IS NOT NULL AND r.status = 'finished'), \
              g AS (SELECT day, day - (row_number() OVER (ORDER BY day))::int AS grp FROM (SELECT DISTINCT day FROM d) x) \
         SELECT (SELECT count(*) FROM d WHERE (meta->>'correct')::int >= 10 AND (meta->>'correct')::int = (meta->>'total')::int), \
                (SELECT count(DISTINCT day) FROM d), \
                COALESCE((SELECT max(c) FROM (SELECT count(*) AS c FROM g GROUP BY grp) y), 0)",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    let general: (i64, i64) = sqlx::query_as(
        "WITH d AS (SELECT DISTINCT (achieved_at AT TIME ZONE $2)::date AS day FROM game_scores WHERE user_id = $1), \
              g AS (SELECT day, day - (row_number() OVER (ORDER BY day))::int AS grp FROM d) \
         SELECT COALESCE((SELECT max(c) FROM (SELECT count(*) AS c FROM g GROUP BY grp) x), 0), \
                (SELECT count(*) FROM game_scores WHERE user_id = $1 AND extract(hour FROM achieved_at AT TIME ZONE $2) = 0)",
    )
    .bind(user_id)
    .bind(timezone)
    .fetch_one(pool)
    .await?;
    let n = |s: &str, v: i64| (s.to_owned(), v);
    Ok(vec![
        n("flappy_runs", row.0),
        n("flappy_best", row.1),
        n("flappy_best_hard", row.2),
        n("flappy_best_nightmare", row.3),
        n("flappy_feathers_in_run", row.4),
        n("flappy_combo_in_run", row.5),
        n("flappy_power_ups", row.6),
        n("snake_runs", row.7),
        n("snake_length", row.8),
        n("snake_best", row.9),
        n("snake_best_hard", row.10),
        n("snake_best_nightmare", row.11),
        n("snake_best_obstacles", row.12),
        n("snake_best_marathon", row.13),
        n("snake_goldens", row.14),
        n("games_tried", totals.0),
        n("total_minutes", totals.1),
        n("eye_correct", eye.0),
        n("eye_very_hard_correct", eye.1),
        n("eye_full_series", eye.2),
        n("eye_no_zoom_hard", eye.3),
        n("eye_streak", eye.4),
        n("eye_daily_perfect", daily.0),
        n("eye_daily_days", daily.1),
        n("eye_daily_streak", daily.2),
        n("play_days_streak", general.0),
        n("midnight_runs", general.1),
    ])
}

// --- Resets, removals, export ------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct ScoreFilter {
    pub users: Vec<Uuid>,
    pub game: Option<String>,
    pub difficulty: Option<String>,
    pub mode: Option<String>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    /// Removed scores instead of the live ones.
    pub removed: bool,
    pub verified: Option<bool>,
}

fn push_filter(q: &mut QueryBuilder<Postgres>, f: &ScoreFilter) {
    q.push(if f.removed { " WHERE s.removed_at IS NOT NULL" } else { " WHERE s.removed_at IS NULL" });
    if !f.users.is_empty() {
        q.push(" AND s.user_id = ANY(").push_bind(f.users.clone()).push(")");
    }
    if let Some(g) = &f.game {
        q.push(" AND s.game_key = ").push_bind(g.clone());
    }
    if let Some(d) = &f.difficulty {
        q.push(" AND s.difficulty = ").push_bind(d.clone());
    }
    if let Some(m) = &f.mode {
        q.push(" AND s.mode = ").push_bind(m.clone());
    }
    if let Some(from) = f.from {
        q.push(" AND s.achieved_at >= ").push_bind(from);
    }
    if let Some(to) = f.to {
        q.push(" AND s.achieved_at < ").push_bind(to);
    }
    if let Some(v) = f.verified {
        q.push(" AND s.verified = ").push_bind(v);
    }
}

/// Removes (softly) the scores matching the filter; returns `(batch, count)`.
pub async fn remove_scores(pool: &PgPool, f: &ScoreFilter) -> Result<(Uuid, u64), DbError> {
    let batch = Uuid::new_v4();
    let mut q = QueryBuilder::<Postgres>::new("UPDATE game_scores s SET removed_at = now(), removed_batch = ");
    q.push_bind(batch);
    push_filter(&mut q, &ScoreFilter { removed: false, ..f.clone() });
    let n = q.build().execute(pool).await?.rows_affected();
    Ok((batch, n))
}

pub async fn remove_score(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE game_scores SET removed_at = now(), removed_batch = gen_random_uuid() WHERE id = $1 AND removed_at IS NULL")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

/// Restores one removed score, or a whole reset (its batch).
pub async fn restore(pool: &PgPool, id: Option<Uuid>, batch: Option<Uuid>) -> Result<u64, DbError> {
    Ok(sqlx::query(
        "UPDATE game_scores SET removed_at = NULL, removed_batch = NULL \
         WHERE removed_at IS NOT NULL AND (($1::uuid IS NOT NULL AND id = $1) OR ($2::uuid IS NOT NULL AND removed_batch = $2))",
    )
    .bind(id)
    .bind(batch)
    .execute(pool)
    .await?
    .rows_affected())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct AdminScore {
    pub id: Uuid,
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub game_key: String,
    pub difficulty: String,
    pub mode: String,
    pub score: i32,
    pub duration_ms: i32,
    pub verified: bool,
    #[schema(value_type = Object)]
    pub meta: serde_json::Value,
    pub achieved_at: DateTime<Utc>,
    pub removed_at: Option<DateTime<Utc>>,
    pub removed_batch: Option<Uuid>,
}

/// Scores of every account (administrator), filtered, sorted, paged.
pub async fn admin_scores(pool: &PgPool, f: &ScoreFilter, sort: &str, limit: i64, offset: i64) -> Result<(Vec<AdminScore>, i64), DbError> {
    let order = match sort {
        "score_asc" => "s.score ASC, s.achieved_at DESC",
        "recent" => "s.achieved_at DESC",
        "oldest" => "s.achieved_at ASC",
        "user" => "u.username, s.score DESC",
        "duration" => "s.duration_ms DESC",
        _ => "s.score DESC, s.achieved_at",
    };
    let mut q = QueryBuilder::<Postgres>::new(
        "SELECT s.id, s.user_id, u.username, u.avatar_version, s.game_key, s.difficulty, s.mode, s.score, s.duration_ms, s.verified, s.meta, \
                s.achieved_at, s.removed_at, s.removed_batch FROM game_scores s JOIN users u ON u.id = s.user_id",
    );
    push_filter(&mut q, f);
    q.push(" ORDER BY ").push(order).push(" LIMIT ").push_bind(limit).push(" OFFSET ").push_bind(offset);
    let rows = q.build_query_as::<AdminScore>().fetch_all(pool).await?;
    let mut c = QueryBuilder::<Postgres>::new("SELECT count(*) FROM game_scores s");
    push_filter(&mut c, f);
    let (total,): (i64,) = c.build_query_as().fetch_one(pool).await?;
    Ok((rows, total))
}

pub async fn log(pool: &PgPool, admin: Option<Uuid>, action: &str, detail: &serde_json::Value) -> Result<(), DbError> {
    sqlx::query("INSERT INTO game_admin_log (admin_id, action, detail) VALUES ($1, $2, $3)").bind(admin).bind(action).bind(detail).execute(pool).await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct GameLogEntry {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub admin: Option<String>,
    pub action: String,
    #[schema(value_type = Object)]
    pub detail: serde_json::Value,
}

pub async fn admin_log(pool: &PgPool, limit: i64) -> Result<Vec<GameLogEntry>, DbError> {
    Ok(sqlx::query_as(
        "SELECT l.id, l.at, u.username AS admin, l.action, l.detail FROM game_admin_log l LEFT JOIN users u ON u.id = l.admin_id ORDER BY l.at DESC LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

// --- Statistics (administrator, Faza 35 filters) --------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct DayPoint {
    pub day: NaiveDate,
    pub runs: i64,
    pub players: i64,
    pub seconds: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct GameSlice {
    pub game_key: String,
    pub difficulty: String,
    pub runs: i64,
    pub players: i64,
    pub seconds: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct PlayerRow {
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub runs: i64,
    pub seconds: i64,
    pub achievements: i64,
}

pub struct StatsRange<'a> {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub timezone: &'a str,
    pub users: &'a [Uuid],
}

/// Local days of the range (the summaries are per local day).
const DAYS: &str = "day >= ($1 AT TIME ZONE $4)::date AND day <= (($2 - interval '1 second') AT TIME ZONE $4)::date";

pub async fn stats_days(pool: &PgPool, r: &StatsRange<'_>) -> Result<Vec<DayPoint>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT day, sum(runs)::bigint AS runs, count(DISTINCT user_id) AS players, sum(seconds)::bigint AS seconds FROM game_stats_daily \
         WHERE {DAYS} AND (cardinality($3::uuid[]) = 0 OR user_id = ANY($3)) GROUP BY day ORDER BY day"
    )))
    .bind(r.from)
    .bind(r.to)
    .bind(r.users)
    .bind(r.timezone)
    .fetch_all(pool)
    .await?)
}

pub async fn stats_games(pool: &PgPool, r: &StatsRange<'_>) -> Result<Vec<GameSlice>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT game_key, difficulty, sum(runs)::bigint AS runs, count(DISTINCT user_id) AS players, sum(seconds)::bigint AS seconds FROM game_stats_daily \
         WHERE {DAYS} AND (cardinality($3::uuid[]) = 0 OR user_id = ANY($3)) GROUP BY game_key, difficulty ORDER BY runs DESC"
    )))
    .bind(r.from)
    .bind(r.to)
    .bind(r.users)
    .bind(r.timezone)
    .fetch_all(pool)
    .await?)
}

pub async fn stats_players(pool: &PgPool, r: &StatsRange<'_>, limit: i64) -> Result<Vec<PlayerRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT d.user_id, u.username, u.avatar_version, sum(d.runs)::bigint AS runs, sum(d.seconds)::bigint AS seconds, \
                (SELECT count(*) FROM game_achievements a WHERE a.user_id = d.user_id) AS achievements \
         FROM game_stats_daily d JOIN users u ON u.id = d.user_id \
         WHERE {DAYS} AND (cardinality($3::uuid[]) = 0 OR d.user_id = ANY($3)) \
         GROUP BY d.user_id, u.username, u.avatar_version ORDER BY runs DESC, seconds DESC LIMIT $5"
    )))
    .bind(r.from)
    .bind(r.to)
    .bind(r.users)
    .bind(r.timezone)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn run_by_id(pool: &PgPool, id: Uuid) -> Result<Option<Run>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {RUN_COLS} FROM game_runs WHERE id = $1"))).bind(id).fetch_optional(pool).await?)
}

/// A new ticket for an open game (a resumed daily set); the old one stops working.
pub async fn rotate_token(pool: &PgPool, id: Uuid, token_hash: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE game_runs SET token_hash = $2 WHERE id = $1").bind(id).bind(token_hash).execute(pool).await?;
    Ok(())
}
