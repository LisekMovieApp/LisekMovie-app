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
    /// `game` (earned while playing) or `backfill` (found in past games).
    pub source: String,
}

pub async fn achievements(pool: &PgPool, user_id: Uuid) -> Result<Vec<Unlocked>, DbError> {
    Ok(sqlx::query_as("SELECT achievement, unlocked_at, source FROM game_achievements WHERE user_id = $1 ORDER BY unlocked_at")
        .bind(user_id)
        .fetch_all(pool)
        .await?)
}

/// Records achievements; returns the ones that are new. `source`: `game`
/// or `backfill` (Faza 40). Idempotent: one row per account and key.
pub async fn unlock(pool: &PgPool, user_id: Uuid, keys: &[&str], source: &str) -> Result<Vec<String>, DbError> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let keys: Vec<String> = keys.iter().map(|k| (*k).to_owned()).collect();
    Ok(sqlx::query_scalar(
        "INSERT INTO game_achievements (user_id, achievement, source) SELECT $1, k, $3 FROM unnest($2::text[]) k \
         ON CONFLICT DO NOTHING RETURNING achievement",
    )
    .bind(user_id)
    .bind(&keys)
    .bind(source)
    .fetch_all(pool)
    .await?)
}

/// Faza 40: when a best-score achievement was first earned, from the history
/// (the backfill dates them): the first live score at or above `threshold`
/// in `game` (optionally one level or mode).
pub async fn first_reached(pool: &PgPool, user_id: Uuid, game: &str, difficulty: Option<&str>, mode: Option<&str>, threshold: i64) -> Result<Option<DateTime<Utc>>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT min(achieved_at) FROM game_scores WHERE user_id = $1 AND game_key = $2 AND removed_at IS NULL AND score >= $3 \
           AND ($4::text IS NULL OR difficulty = $4) AND ($5::text IS NULL OR mode = $5)",
    )
    .bind(user_id)
    .bind(game)
    .bind(threshold)
    .bind(difficulty)
    .bind(mode)
    .fetch_one(pool)
    .await?)
}

/// Sets when a backfilled achievement was earned (only rows the backfill made just now).
pub async fn date_unlock(pool: &PgPool, user_id: Uuid, key: &str, at: DateTime<Utc>) -> Result<(), DbError> {
    sqlx::query("UPDATE game_achievements SET unlocked_at = $3 WHERE user_id = $1 AND achievement = $2 AND source = 'backfill'")
        .bind(user_id)
        .bind(key)
        .bind(at)
        .execute(pool)
        .await?;
    Ok(())
}

// --- Achievement switches, rarity, backfill (Faza 40) -------------------------------------

/// The administrator's switches: (`a:<key>` / `c:<category>` / `o:<option>`, enabled, value).
pub async fn achievement_config(pool: &PgPool) -> Result<Vec<(String, bool, Option<i32>)>, DbError> {
    Ok(sqlx::query_as("SELECT scope, enabled, value FROM game_achievement_config ORDER BY scope").fetch_all(pool).await?)
}

pub async fn set_achievement_config(pool: &PgPool, scope: &str, enabled: bool, value: Option<i32>) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO game_achievement_config (scope, enabled, value) VALUES ($1, $2, $3) \
         ON CONFLICT (scope) DO UPDATE SET enabled = EXCLUDED.enabled, value = EXCLUDED.value, updated_at = now()",
    )
    .bind(scope)
    .bind(enabled)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

/// How many players hold each achievement, and how many players there are
/// (accounts with at least one live score).
pub async fn achievement_holders(pool: &PgPool) -> Result<(i64, Vec<(String, i64)>), DbError> {
    achievement_holders_in(&mut *pool.acquire().await?).await
}

/// The same inside a transaction (Faza 52).
pub async fn achievement_holders_in(db: &mut sqlx::PgConnection) -> Result<(i64, Vec<(String, i64)>), DbError> {
    let players: i64 = sqlx::query_scalar("SELECT count(DISTINCT user_id) FROM game_scores WHERE removed_at IS NULL").fetch_one(&mut *db).await?;
    let rows = sqlx::query_as("SELECT achievement, count(*) FROM game_achievements GROUP BY achievement").fetch_all(&mut *db).await?;
    Ok((players, rows))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct RecentUnlock {
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub achievement: String,
    pub unlocked_at: DateTime<Utc>,
}

/// The latest achievements earned (players in `users` only, when given).
pub async fn recent_unlocks(pool: &PgPool, users: &[Uuid], limit: i64) -> Result<Vec<RecentUnlock>, DbError> {
    Ok(sqlx::query_as(
        "SELECT a.user_id, u.username, u.avatar_version, a.achievement, a.unlocked_at FROM game_achievements a JOIN users u ON u.id = a.user_id \
         WHERE (cardinality($1::uuid[]) = 0 OR a.user_id = ANY($1)) ORDER BY a.unlocked_at DESC LIMIT $2",
    )
    .bind(users)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct BadgeRow {
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub badges: i64,
}

/// Players by the number of achievements.
pub async fn badge_ranking(pool: &PgPool, users: &[Uuid], limit: i64) -> Result<Vec<BadgeRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT a.user_id, u.username, u.avatar_version, count(*) AS badges FROM game_achievements a JOIN users u ON u.id = a.user_id \
         WHERE (cardinality($1::uuid[]) = 0 OR a.user_id = ANY($1)) GROUP BY 1, 2, 3 ORDER BY badges DESC, u.username LIMIT $2",
    )
    .bind(users)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// Removes an account's achievements (the administrator's reset); returns how many.
pub async fn reset_achievements(pool: &PgPool, user_id: Uuid) -> Result<u64, DbError> {
    Ok(sqlx::query("DELETE FROM game_achievements WHERE user_id = $1").bind(user_id).execute(pool).await?.rows_affected())
}

/// Accounts with any game history (the backfill walks them in batches).
pub async fn players_after(pool: &PgPool, after: Option<Uuid>, limit: i64) -> Result<Vec<Uuid>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM users u WHERE ($1::uuid IS NULL OR id > $1) \
           AND (EXISTS (SELECT 1 FROM game_scores s WHERE s.user_id = u.id) OR EXISTS (SELECT 1 FROM game_guesses g WHERE g.user_id = u.id)) \
         ORDER BY id LIMIT $2",
    )
    .bind(after)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct BackfillRun {
    pub version: i32,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub users: i32,
    pub unlocked: i32,
}

pub async fn backfill_run(pool: &PgPool, version: i32) -> Result<Option<BackfillRun>, DbError> {
    Ok(sqlx::query_as("SELECT version, started_at, finished_at, users, unlocked FROM game_achievement_backfill WHERE version = $1")
        .bind(version)
        .fetch_optional(pool)
        .await?)
}

/// Starts (or restarts) a backfill run of a version.
pub async fn backfill_start(pool: &PgPool, version: i32) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO game_achievement_backfill (version) VALUES ($1) \
         ON CONFLICT (version) DO UPDATE SET started_at = now(), finished_at = NULL, users = 0, unlocked = 0",
    )
    .bind(version)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn backfill_progress(pool: &PgPool, version: i32, users: i32, unlocked: i32, done: bool) -> Result<(), DbError> {
    sqlx::query("UPDATE game_achievement_backfill SET users = $2, unlocked = $3, finished_at = CASE WHEN $4 THEN now() END WHERE version = $1")
        .bind(version)
        .bind(users)
        .bind(unlocked)
        .bind(done)
        .execute(pool)
        .await?;
    Ok(())
}


/// The numbers the achievements are checked against (`lisek_games::achievements::Metric`, by name).
/// Faza 40: everything the achievements are counted from, for one account.
/// Only live (not removed) scores count; days are calendar days in the
/// server's time zone (`AT TIME ZONE`, summer time included).
#[derive(Debug, Clone, Default)]
pub struct RawFacts {
    /// Metric name (as in `lisek_games::achievements::Metric`) to value.
    pub values: Vec<(String, i64)>,
    /// Days (numbers since 1970-01-01) with a finished game.
    pub play_days: Vec<i32>,
    /// Days with Flappy Fox flights and none that died at the first obstacle.
    pub clean_days: Vec<i32>,
    /// Obstacles passed in each Flappy Fox flight, oldest first (-1: unknown).
    pub flappy_passed: Vec<i64>,
}

fn json_values(v: &serde_json::Value, out: &mut Vec<(String, i64)>) {
    if let Some(map) = v.as_object() {
        for (k, x) in map {
            out.push((k.clone(), x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)).unwrap_or(0)));
        }
    }
}

/// One calendar day of an account's games (`facts`). Read by column name,
/// so a decoding error names the column.
#[derive(sqlx::FromRow)]
struct PlayDay {
    day: chrono::NaiveDate,
    games: i64,
    /// A Flappy Fox flight with a known obstacle count.
    flappy_counted: bool,
    /// A Flappy Fox flight that died at the first obstacle.
    flappy_zero: bool,
    minutes: i64,
}

pub async fn facts(pool: &PgPool, user_id: Uuid, timezone: &str) -> Result<RawFacts, DbError> {
    let mut out = RawFacts::default();
    // Scores: Flappy Fox, Długi Lis, time of day.
    let scores: serde_json::Value = sqlx::query_scalar(
        "WITH s AS (SELECT s.*, s.achieved_at AT TIME ZONE $2 AS local FROM game_scores s WHERE s.user_id = $1 AND s.removed_at IS NULL), \
              f AS (SELECT * FROM s WHERE game_key = 'flappy-fox'), \
              k AS (SELECT * FROM s WHERE game_key = 'dlugi-lis') \
         SELECT jsonb_build_object( \
           'flappy_runs', (SELECT count(*) FROM f), \
           'flappy_best', (SELECT COALESCE(max(score), 0) FROM f), \
           'flappy_best_normal', (SELECT COALESCE(max(score), 0) FROM f WHERE difficulty = 'normal'), \
           'flappy_best_hard', (SELECT COALESCE(max(score), 0) FROM f WHERE difficulty = 'hard'), \
           'flappy_best_nightmare', (SELECT COALESCE(max(score), 0) FROM f WHERE difficulty = 'nightmare'), \
           'flappy_best_classic', (SELECT COALESCE(max(score), 0) FROM f WHERE mode = 'classic'), \
           'flappy_feathers_in_run', (SELECT COALESCE(max((meta->>'feathers')::bigint), 0) FROM f), \
           'flappy_feathers_total', (SELECT COALESCE(sum((meta->>'feathers')::bigint), 0) FROM f), \
           'flappy_combo_in_run', (SELECT COALESCE(max((meta->>'combo')::bigint), 0) FROM f), \
           'flappy_power_ups', (SELECT COALESCE(sum((meta->>'powerups')::bigint), 0) FROM f), \
           'flappy_zero_runs', (SELECT count(*) FROM f WHERE (meta->>'passed')::bigint = 0), \
           'flappy_near_in_run', (SELECT COALESCE(max((meta->>'near')::bigint), 0) FROM f), \
           'flappy_zen_best', (SELECT COALESCE(max((meta->>'passed')::bigint), 0) FROM f WHERE meta ? 'near' AND (meta->>'near')::bigint = 0), \
           'flappy_longest_seconds', (SELECT COALESCE(max(duration_ms) / 1000, 0) FROM f), \
           'snake_runs', (SELECT count(*) FROM k), \
           'snake_length', (SELECT COALESCE(max((meta->>'length')::bigint), 0) FROM k), \
           'snake_best', (SELECT COALESCE(max(score), 0) FROM k), \
           'snake_best_hard', (SELECT COALESCE(max(score), 0) FROM k WHERE difficulty = 'hard'), \
           'snake_best_nightmare', (SELECT COALESCE(max(score), 0) FROM k WHERE difficulty = 'nightmare'), \
           'snake_best_obstacles', (SELECT COALESCE(max(score), 0) FROM k WHERE mode = 'obstacles'), \
           'snake_best_marathon', (SELECT COALESCE(max(score), 0) FROM k WHERE mode = 'marathon'), \
           'snake_best_timed', (SELECT COALESCE(max(score), 0) FROM k WHERE mode = 'timed'), \
           'snake_goldens', (SELECT COALESCE(sum((meta->>'goldens')::bigint), 0) FROM k), \
           'snake_goldens_in_run', (SELECT COALESCE(max((meta->>'goldens')::bigint), 0) FROM k), \
           'snake_fill_percent', (SELECT COALESCE(max((meta->>'length')::bigint * 100 / NULLIF((meta->>'cells')::bigint, 0)), 0) FROM k), \
           'snake_per_minute', (SELECT COALESCE(max((meta->>'per_minute')::bigint), 0) FROM k), \
           'snake_almost', (SELECT count(*) FROM k WHERE meta->>'death' = 'body' AND (meta->>'since_eat')::bigint <= 30), \
           'snake_modes', (SELECT count(DISTINCT mode) FROM k), \
           'games_tried', (SELECT count(DISTINCT game_key) FROM s), \
           'total_minutes', (SELECT COALESCE(sum(duration_ms), 0) / 60000 FROM s), \
           'midnight_runs', (SELECT count(*) FROM s WHERE extract(hour FROM local) = 0), \
           'night_owl_runs', (SELECT count(*) FROM s WHERE extract(hour FROM local) IN (2, 3)), \
           'magic_hour_runs', (SELECT count(*) FROM s WHERE extract(hour FROM local) = 3 AND extract(minute FROM local) = 33), \
           'early_bird_runs', (SELECT count(*) FROM s WHERE extract(hour FROM local) IN (4, 5)), \
           'new_years_eve_runs', (SELECT count(*) FROM s WHERE extract(month FROM local) = 12 AND extract(day FROM local) = 31 AND extract(hour FROM local) = 23), \
           'hours_covered', (SELECT count(DISTINCT extract(hour FROM local)) FROM s), \
           'game_levels', (SELECT count(DISTINCT (game_key, difficulty)) FROM s WHERE game_key IN ('flappy-fox', 'dlugi-lis')))",
    )
    .bind(user_id)
    .bind(timezone)
    .fetch_one(pool)
    .await?;
    json_values(&scores, &mut out.values);

    // Lisie Oko: every answered frame.
    let eye: serde_json::Value = sqlx::query_scalar(
        "WITH g AS (SELECT * FROM game_guesses WHERE user_id = $1) \
         SELECT jsonb_build_object( \
           'eye_correct', (SELECT count(*) FROM g WHERE correct), \
           'eye_very_hard_correct', (SELECT count(*) FROM g WHERE correct AND difficulty = 'very_hard'), \
           'eye_full_series', (SELECT count(*) FROM g WHERE correct AND series_id IS NOT NULL AND season_ok AND episode_ok), \
           'eye_no_zoom_hard', (SELECT count(*) FROM g WHERE correct AND difficulty IN ('hard', 'very_hard') AND zooms = 0), \
           'eye_very_hard_full_first', (SELECT count(*) FROM g WHERE correct AND difficulty = 'very_hard' AND series_id IS NOT NULL AND season_ok AND episode_ok AND attempts = 1), \
           'eye_minimal_clean', (SELECT count(*) FROM g WHERE correct AND difficulty = 'very_hard' AND zooms = 0 AND NOT choices), \
           'eye_series', (SELECT count(DISTINCT series_id) FROM g WHERE correct), \
           'eye_fast', (SELECT count(*) FROM g WHERE correct AND response_ms > 0 AND response_ms < 3000), \
           'eye_third_try', (SELECT count(*) FROM g WHERE correct AND attempts = 3), \
           'eye_levels', (SELECT count(DISTINCT difficulty) FROM g), \
           'eye_genres', (SELECT count(DISTINCT lower(CASE jsonb_typeof(x) WHEN 'string' THEN x #>> '{}' ELSE x->>'name' END)) \
                          FROM g JOIN media_items m ON m.id = g.item_id \
                          LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series sr ON sr.id = e.series_id \
                          LEFT JOIN media_items r ON r.id = sr.representative_item_id \
                          CROSS JOIN LATERAL jsonb_array_elements(CASE \
                              WHEN jsonb_typeof(COALESCE(r.metadata, m.metadata)->'provider_data'->'genres') = 'array' THEN COALESCE(r.metadata, m.metadata)->'provider_data'->'genres' \
                              WHEN jsonb_typeof(COALESCE(r.metadata, m.metadata)->'genres') = 'array' THEN COALESCE(r.metadata, m.metadata)->'genres' \
                              ELSE '[]'::jsonb END) x \
                          WHERE g.correct), \
           'eye_streak', COALESCE((SELECT max(c) FROM (SELECT count(*) AS c FROM ( \
                SELECT correct, row_number() OVER (ORDER BY created_at, id) - row_number() OVER (PARTITION BY correct ORDER BY created_at, id) AS grp \
                FROM g) z WHERE correct GROUP BY grp) y), 0))",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    json_values(&eye, &mut out.values);

    // Lisie Oko daily sets: perfect ones, days, the longest run, the clean perfect ones, days won.
    let daily: serde_json::Value = sqlx::query_scalar(
        "WITH d AS (SELECT DISTINCT r.id, r.day, s.meta FROM game_runs r JOIN game_scores s ON s.run_id = r.id \
                    WHERE r.user_id = $1 AND r.day IS NOT NULL AND r.status = 'finished' AND s.removed_at IS NULL), \
              g AS (SELECT day, day - (row_number() OVER (ORDER BY day))::int AS grp FROM (SELECT DISTINCT day FROM d) x), \
              best AS (SELECT r.day, s.user_id, max(s.score) AS sc FROM game_scores s JOIN game_runs r ON r.id = s.run_id \
                       WHERE s.game_key = 'lisie-oko' AND r.day IS NOT NULL AND s.removed_at IS NULL GROUP BY 1, 2), \
              top AS (SELECT day, max(sc) AS m FROM best GROUP BY day) \
         SELECT jsonb_build_object( \
           'eye_daily_perfect', (SELECT count(*) FROM d WHERE (meta->>'correct')::int >= 10 AND (meta->>'correct')::int = (meta->>'total')::int), \
           'eye_daily_days', (SELECT count(DISTINCT day) FROM d), \
           'eye_daily_streak', COALESCE((SELECT max(c) FROM (SELECT count(*) AS c FROM g GROUP BY grp) y), 0), \
           'eye_daily_perfect_clean', (SELECT count(*) FROM (SELECT q.run_id FROM game_guesses q JOIN d ON d.id = q.run_id \
                GROUP BY q.run_id HAVING count(*) >= 10 AND bool_and(q.correct) AND sum(q.zooms) = 0 AND NOT bool_or(q.choices)) w), \
           'eye_daily_wins', (SELECT count(*) FROM best b JOIN top t USING (day) WHERE b.user_id = $1 AND b.sc = t.m AND b.sc > 0))",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    json_values(&daily, &mut out.values);

    // Leaderboards: games where the player is first / in the top three on some board
    // (players who hide from the boards are not counted, as on the boards).
    let boards: (i64, i64) = sqlx::query_as(
        "WITH best AS (SELECT s.game_key, s.difficulty, s.mode, s.user_id, max(s.score) AS sc FROM game_scores s \
                       LEFT JOIN game_user_settings gs ON gs.user_id = s.user_id \
                       WHERE s.removed_at IS NULL AND s.score > 0 AND NOT COALESCE((gs.settings->>'hidden')::boolean, false) \
                       GROUP BY 1, 2, 3, 4), \
              r AS (SELECT *, rank() OVER (PARTITION BY game_key, difficulty, mode ORDER BY sc DESC) AS rk FROM best) \
         SELECT count(DISTINCT game_key) FILTER (WHERE rk = 1), count(DISTINCT game_key) FILTER (WHERE rk <= 3) FROM r WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    out.values.push(("top_games".into(), boards.0));
    out.values.push(("top_three_games".into(), boards.1));

    // Days: which, which were "clean" Flappy days, the longest day, days with all three games.
    // Faza 42: a Flappy flight counts for "clean" days only if its obstacle count is
    // known. Faza 8 scores (migrated by 0042 with `meta = '{}'`) have none: before,
    // `bool_or(... (meta->>'passed')::bigint = 0)` over only such flights was NULL,
    // read as `bool`, and `/api/games/me` answered 500 for their players.
    let days: Vec<PlayDay> = sqlx::query_as(
        "SELECT (achieved_at AT TIME ZONE $2)::date AS day, count(DISTINCT game_key) AS games, \
                COALESCE(bool_or(game_key = 'flappy-fox' AND meta ? 'passed'), false) AS flappy_counted, \
                COALESCE(bool_or(game_key = 'flappy-fox' AND (meta->>'passed')::bigint = 0), false) AS flappy_zero, \
                (COALESCE(sum(duration_ms), 0) / 60000)::bigint AS minutes \
         FROM game_scores WHERE user_id = $1 AND removed_at IS NULL GROUP BY 1 ORDER BY 1",
    )
    .bind(user_id)
    .bind(timezone)
    .fetch_all(pool)
    .await?;
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or_default();
    let mut max_minutes = 0;
    let mut all_three = 0;
    for d in &days {
        let n = (d.day - epoch).num_days() as i32;
        out.play_days.push(n);
        if d.flappy_counted && !d.flappy_zero {
            out.clean_days.push(n);
        }
        max_minutes = max_minutes.max(d.minutes);
        if d.games >= 3 {
            all_three += 1;
        }
    }
    out.values.push(("max_minutes_in_day".into(), max_minutes));
    out.values.push(("all_three_days".into(), all_three));

    out.flappy_passed = sqlx::query_scalar(
        "SELECT COALESCE((meta->>'passed')::bigint, -1) FROM game_scores \
         WHERE user_id = $1 AND game_key = 'flappy-fox' AND removed_at IS NULL ORDER BY achieved_at, id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(out)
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
