//! Faza 40: achievements, counted by the server. After every finished game
//! (and by the backfill, for history from before) the account's facts are
//! read from verified scores and Lisie Oko's answers, days are counted in
//! the server's time zone, and every achievement reached is recorded once.
//! The administrator can switch single achievements or whole categories off,
//! forgive missed days in day streaks (off by default), reset an account's
//! achievements and see anyone's; rarity is the share of players holding one.
//!
//! Texts never come from here: the web app words everything by the key.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use crate::json::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use lisek_db::games as db;
use lisek_games::achievements::{self, Achievement, Category, Facts, Metric};
use lisek_games::days;

use crate::auth::{AdminUser, AuthUser};
use crate::games::{GamesError, err, pool};
use crate::state::SharedState;

/// The achievement pack the backfill last counted (bump when criteria change).
pub const PACK_VERSION: i32 = 40;
/// Below this many players a rarity is not shown (too few to mean anything).
pub const MIN_SAMPLE: i64 = 5;

/// The administrator's switches.
#[derive(Debug, Clone, Default)]
pub struct Switches {
    off_keys: HashSet<String>,
    off_categories: HashSet<String>,
    /// Missed days a day streak forgives per 30 days (0: none).
    pub grace_per_30: u32,
}

impl Switches {
    pub async fn load(pool: &lisek_db::PgPool) -> Result<Self, GamesError> {
        let mut s = Switches::default();
        for (scope, enabled, value) in db::achievement_config(pool).await? {
            if let Some(k) = scope.strip_prefix("a:") {
                if !enabled {
                    s.off_keys.insert(k.to_owned());
                }
            } else if let Some(c) = scope.strip_prefix("c:") {
                if !enabled {
                    s.off_categories.insert(c.to_owned());
                }
            } else if scope == "o:grace_per_30" {
                s.grace_per_30 = value.unwrap_or(0).clamp(0, 5) as u32;
            }
        }
        Ok(s)
    }

    pub fn category_on(&self, c: Category) -> bool {
        !self.off_categories.contains(c.key())
    }

    pub fn enabled(&self, a: &Achievement) -> bool {
        self.category_on(a.category) && !self.off_keys.contains(a.key)
    }
}

pub fn metric_name(m: Metric) -> String {
    serde_json::to_value(m).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// The longest run of a value in a sequence (`Pech w rodzinie`: zeros in a row).
fn longest_run(values: &[i64], target: i64) -> i64 {
    let (mut best, mut cur) = (0, 0);
    for &v in values {
        cur = if v == target { cur + 1 } else { 0 };
        best = best.max(cur);
    }
    best
}

/// Every metric of an account (the progress bars show these too).
pub async fn facts(pool: &lisek_db::PgPool, user_id: Uuid, timezone: &str, grace_per_30: u32) -> Result<Facts, GamesError> {
    let raw = db::facts(pool, user_id, timezone).await.map_err(crate::games::failed("achievement facts"))?;
    let mut by_name: HashMap<String, i64> = raw.values.into_iter().collect();
    let d = &raw.play_days;
    by_name.insert("play_days_streak".into(), days::longest_streak(d, grace_per_30));
    by_name.insert("play_days".into(), d.len() as i64);
    by_name.insert("play_days_in_year".into(), days::most_in_a_year(d));
    by_name.insert("weekend_streak".into(), days::weekend_streak(d));
    by_name.insert("new_year_runs".into(), days::new_years_days(d));
    by_name.insert("palindrome_days".into(), days::palindrome_days(d));
    by_name.insert("clean_days_streak".into(), days::longest_streak(&raw.clean_days, 0));
    by_name.insert("flappy_zero_streak".into(), longest_run(&raw.flappy_passed, 0));
    let levels = by_name.get("game_levels").copied().unwrap_or(0) + by_name.get("eye_levels").copied().unwrap_or(0);
    by_name.insert("levels_played".into(), levels);
    let top = by_name.get("top_games").copied().unwrap_or(0);
    by_name.insert("top_ranks".into(), top);
    let mut facts = Facts::default();
    for a in achievements::ALL.iter() {
        if let Some(v) = by_name.get(&metric_name(a.metric)) {
            facts.0.insert(a.metric, *v);
        }
    }
    Ok(facts)
}

/// Checks every achievement of an account; records and returns the new ones.
pub async fn award(pool: &lisek_db::PgPool, user_id: Uuid, timezone: &str, source: &str) -> Result<Vec<String>, GamesError> {
    let switches = Switches::load(pool).await?;
    let facts = facts(pool, user_id, timezone, switches.grace_per_30).await?;
    let held: Vec<String> = db::achievements(pool, user_id).await?.into_iter().map(|a| a.achievement).collect();
    let reached = achievements::reached_all(&facts, &held, &|a| switches.enabled(a));
    let fresh: Vec<&str> = reached.into_iter().filter(|k| !held.iter().any(|h| h == k)).collect();
    Ok(db::unlock(pool, user_id, &fresh, source).await?)
}

/// For a best-score achievement: the game, level and mode of its scores
/// (the backfill dates it by the first such score).
fn score_scope(m: Metric) -> Option<(&'static str, Option<&'static str>, Option<&'static str>)> {
    Some(match m {
        Metric::FlappyBest => ("flappy-fox", None, None),
        Metric::FlappyBestNormal => ("flappy-fox", Some("normal"), None),
        Metric::FlappyBestHard => ("flappy-fox", Some("hard"), None),
        Metric::FlappyBestNightmare => ("flappy-fox", Some("nightmare"), None),
        Metric::FlappyBestClassic => ("flappy-fox", None, Some("classic")),
        Metric::SnakeBest => ("dlugi-lis", None, None),
        Metric::SnakeBestHard => ("dlugi-lis", Some("hard"), None),
        Metric::SnakeBestNightmare => ("dlugi-lis", Some("nightmare"), None),
        Metric::SnakeBestObstacles => ("dlugi-lis", None, Some("obstacles")),
        Metric::SnakeBestMarathon => ("dlugi-lis", None, Some("marathon")),
        Metric::SnakeBestTimed => ("dlugi-lis", None, Some("timed")),
        _ => return None,
    })
}

/// Recounts one account from its history; dates what can be dated.
pub async fn backfill_user(pool: &lisek_db::PgPool, user_id: Uuid, timezone: &str) -> Result<usize, GamesError> {
    let fresh = award(pool, user_id, timezone, "backfill").await?;
    for key in &fresh {
        let Some(a) = achievements::find(key) else { continue };
        if let Some((game, level, mode)) = score_scope(a.metric)
            && let Some(at) = db::first_reached(pool, user_id, game, level, mode, a.threshold).await?
        {
            db::date_unlock(pool, user_id, key, at).await?;
        }
    }
    Ok(fresh.len())
}

/// The backfill: every account with game history, in small batches with
/// pauses (the server keeps serving), once per pack version; a log line per
/// batch. Safe to run again (nothing is earned twice).
pub async fn run_backfill(state: SharedState, force: bool) {
    let Some(pool) = state.pool() else { return };
    if !force && matches!(db::backfill_run(&pool, PACK_VERSION).await, Ok(Some(r)) if r.finished_at.is_some()) {
        return;
    }
    if let Err(error) = db::backfill_start(&pool, PACK_VERSION).await {
        tracing::warn!(%error, "achievements backfill: could not start");
        return;
    }
    let tz = crate::analytics::timezone(&pool).await;
    let (mut after, mut users, mut unlocked) = (None, 0i32, 0i32);
    loop {
        let batch = match db::players_after(&pool, after, 25).await {
            Ok(b) => b,
            Err(error) => {
                tracing::warn!(%error, "achievements backfill: stopped");
                return;
            }
        };
        let Some(&last) = batch.last() else { break };
        for user in &batch {
            match backfill_user(&pool, *user, &tz).await {
                Ok(n) => unlocked += n as i32,
                Err(e) => tracing::warn!(user = %user, error = e.1, "achievements backfill: one account skipped"),
            }
            users += 1;
        }
        let _ = db::backfill_progress(&pool, PACK_VERSION, users, unlocked, false).await;
        tracing::info!(users, unlocked, "achievements backfill: batch done");
        after = Some(last);
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let _ = db::backfill_progress(&pool, PACK_VERSION, users, unlocked, true).await;
    tracing::info!(users, unlocked, version = PACK_VERSION, "achievements backfill finished");
}

/// At start-up: the backfill of this pack, unless it already ran.
pub async fn backfill_on_start(state: SharedState) {
    tokio::time::sleep(Duration::from_secs(10)).await;
    run_backfill(state, false).await;
}

// --- Rarity and the player's view ----------------------------------------------------------

/// Share of players holding each achievement (percent), when there are enough players.
pub async fn rarity(pool: &lisek_db::PgPool) -> Result<(i64, HashMap<String, (i64, Option<f64>)>), GamesError> {
    let (players, rows) = db::achievement_holders(pool).await?;
    let map = rows
        .into_iter()
        .map(|(k, n)| {
            let pct = (players >= MIN_SAMPLE).then(|| ((n as f64 * 1000.0 / players.max(1) as f64).round() / 10.0).min(100.0));
            (k, (n, pct))
        })
        .collect();
    Ok((players, map))
}

/// An achievement as the players' pages get it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AchievementInfo {
    #[serde(flatten)]
    pub def: Achievement,
    /// Percent of players holding it; `null` with too few players.
    pub rarity: Option<f64>,
}

pub async fn infos(pool: &lisek_db::PgPool) -> Result<Vec<AchievementInfo>, GamesError> {
    let switches = Switches::load(pool).await?;
    let (players, held) = rarity(pool).await?;
    Ok(achievements::ALL
        .iter()
        .filter(|a| switches.enabled(a))
        .map(|a| AchievementInfo { def: *a, rarity: (players >= MIN_SAMPLE).then(|| held.get(a.key).and_then(|r| r.1).unwrap_or(0.0)) })
        .collect())
}

// --- Administrator ------------------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct AdminAchievement {
    #[serde(flatten)]
    pub def: Achievement,
    pub enabled: bool,
    pub holders: i64,
    pub rarity: Option<f64>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct CategorySwitch {
    pub category: Category,
    pub enabled: bool,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct AdminAchievementsResponse {
    pub achievements: Vec<AdminAchievement>,
    pub categories: Vec<CategorySwitch>,
    pub grace_per_30: u32,
    pub players: i64,
    pub min_sample: i64,
    pub backfill: Option<db::BackfillRun>,
    pub pack_version: i32,
}

#[utoipa::path(get, path = "/api/admin/games/achievements", tag = "admin", responses((status = 200, body = AdminAchievementsResponse)), security(("lisek_auth" = [])))]
pub async fn admin_list(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<AdminAchievementsResponse>, GamesError> {
    let pool = pool(&state)?;
    let switches = Switches::load(&pool).await?;
    let (players, rarity) = rarity(&pool).await?;
    Ok(Json(AdminAchievementsResponse {
        achievements: achievements::ALL
            .iter()
            .map(|a| {
                let (holders, pct) = rarity.get(a.key).copied().unwrap_or((0, (players >= MIN_SAMPLE).then_some(0.0)));
                AdminAchievement { def: *a, enabled: switches.enabled(a), holders, rarity: pct }
            })
            .collect(),
        categories: Category::ALL.iter().map(|c| CategorySwitch { category: *c, enabled: switches.category_on(*c) }).collect(),
        grace_per_30: switches.grace_per_30,
        players,
        min_sample: MIN_SAMPLE,
        backfill: db::backfill_run(&pool, PACK_VERSION).await?,
        pack_version: PACK_VERSION,
    }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct SwitchRequest {
    /// `a:<key>` (one achievement), `c:<category>` or `o:grace_per_30`.
    pub scope: String,
    pub enabled: bool,
    pub value: Option<i32>,
}

#[utoipa::path(put, path = "/api/admin/games/achievements", tag = "admin", request_body = SwitchRequest, responses((status = 204), (status = 400)), security(("lisek_auth" = [])))]
pub async fn admin_switch(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<SwitchRequest>) -> Result<StatusCode, GamesError> {
    let pool = pool(&state)?;
    let valid = match req.scope.split_once(':') {
        Some(("a", k)) => achievements::find(k).is_some(),
        Some(("c", c)) => Category::ALL.iter().any(|x| x.key() == c),
        Some(("o", "grace_per_30")) => req.value.is_none_or(|v| (0..=5).contains(&v)),
        _ => false,
    };
    if !valid {
        return Err(err(StatusCode::BAD_REQUEST, "invalid_settings"));
    }
    db::set_achievement_config(&pool, &req.scope, req.enabled, req.value).await?;
    db::log(&pool, Some(admin.0.user.id), "achievements_switch", &json!({"scope": req.scope, "enabled": req.enabled, "value": req.value})).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PlayerAchievements {
    pub achievements: Vec<db::Unlocked>,
    pub progress: HashMap<String, i64>,
}

#[utoipa::path(get, path = "/api/admin/games/achievements/players/{user_id}", tag = "admin", params(("user_id" = Uuid, Path)), responses((status = 200, body = PlayerAchievements)), security(("lisek_auth" = [])))]
pub async fn admin_player(_admin: AdminUser, State(state): State<SharedState>, Path(user_id): Path<Uuid>) -> Result<Json<PlayerAchievements>, GamesError> {
    let pool = pool(&state)?;
    let tz = crate::analytics::timezone(&pool).await;
    let switches = Switches::load(&pool).await?;
    let facts = facts(&pool, user_id, &tz, switches.grace_per_30).await?;
    Ok(Json(PlayerAchievements {
        achievements: db::achievements(&pool, user_id).await?,
        progress: facts.0.into_iter().map(|(m, v)| (metric_name(m), v)).collect(),
    }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ConfirmRequest {
    /// `RESET` (or `RESETUJ`).
    pub confirm: String,
}

#[utoipa::path(post, path = "/api/admin/games/achievements/players/{user_id}/reset", tag = "admin", params(("user_id" = Uuid, Path)), request_body = ConfirmRequest, responses((status = 200), (status = 400)), security(("lisek_auth" = [])))]
pub async fn admin_reset_player(admin: AdminUser, State(state): State<SharedState>, Path(user_id): Path<Uuid>, Json(req): Json<ConfirmRequest>) -> Result<Json<serde_json::Value>, GamesError> {
    if !crate::games::confirmed(&req.confirm) {
        return Err(err(StatusCode::BAD_REQUEST, "confirmation_required"));
    }
    let pool = pool(&state)?;
    let removed = db::reset_achievements(&pool, user_id).await?;
    db::log(&pool, Some(admin.0.user.id), "achievements_reset", &json!({"user": user_id, "removed": removed})).await?;
    Ok(Json(json!({"removed": removed})))
}

#[utoipa::path(post, path = "/api/admin/games/achievements/backfill", tag = "admin", responses((status = 202)), security(("lisek_auth" = [])))]
pub async fn admin_backfill(admin: AdminUser, State(state): State<SharedState>) -> Result<StatusCode, GamesError> {
    let pool = pool(&state)?;
    db::log(&pool, Some(admin.0.user.id), "achievements_backfill", &json!({"version": PACK_VERSION})).await?;
    tokio::spawn(run_backfill(state.clone(), true));
    Ok(StatusCode::ACCEPTED)
}


/// Progress of the logged-in player (the page "Moje osiągnięcia").
pub async fn progress(pool: &lisek_db::PgPool, auth: &AuthUser, timezone: &str) -> Result<HashMap<String, i64>, GamesError> {
    let switches = Switches::load(pool).await?;
    let facts = facts(pool, auth.user.id, timezone, switches.grace_per_30).await?;
    Ok(facts.0.into_iter().map(|(m, v)| (metric_name(m), v)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_of_zeros() {
        assert_eq!(longest_run(&[0, 0, 3, 0, 0, 0, -1, 0], 0), 3);
        assert_eq!(longest_run(&[], 0), 0);
        assert_eq!(longest_run(&[-1, -1], 0), 0, "old flights with no count are not zeros");
    }

    #[test]
    fn every_metric_has_a_name_the_database_fills() {
        let names: HashSet<String> = achievements::ALL.iter().map(|a| metric_name(a.metric)).collect();
        assert!(names.iter().all(|n| !n.is_empty()));
        assert!(names.contains("play_days_streak") && names.contains("eye_daily_wins") && names.contains("snake_per_minute"));
    }

    #[test]
    fn switches() {
        let mut s = Switches::default();
        let a = achievements::find("all_top").unwrap();
        assert!(s.enabled(a));
        s.off_categories.insert("meta".into());
        assert!(!s.enabled(a));
        s.off_categories.clear();
        s.off_keys.insert("all_top".into());
        assert!(!s.enabled(a) && s.enabled(achievements::find("flappy_first").unwrap()));
    }

    /// A fresh database (opt-in, `LISEK_TEST_DATABASE_URL`), dropped by the caller.
    async fn database() -> Option<(lisek_db::PgPool, sqlx::PgPool, String)> {
        use sqlx::{AssertSqlSafe, ConnectOptions};
        let Ok(url) = std::env::var("LISEK_TEST_DATABASE_URL") else {
            eprintln!("LISEK_TEST_DATABASE_URL not set; skipping database test");
            return None;
        };
        let admin_options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
        let admin = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect_with(admin_options.clone()).await.unwrap();
        let name = format!("lisek_test_{}", Uuid::new_v4().simple());
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_with(admin_options.database(&name).disable_statement_logging())
            .await
            .unwrap();
        lisek_db::run_migrations(&pool).await.unwrap();
        Some((pool, admin, name))
    }

    async fn drop_database(pool: lisek_db::PgPool, admin: sqlx::PgPool, name: String) {
        pool.close().await;
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))).execute(&admin).await.unwrap();
    }

    async fn player(pool: &lisek_db::PgPool, name: &str) -> Uuid {
        sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ($1, 'hash') RETURNING id").bind(name).fetch_one(pool).await.unwrap()
    }

    /// Scores at the given local times (`YYYY-MM-DD HH:MM:SS` in Europe/Warsaw).
    async fn played_at(pool: &lisek_db::PgPool, user: Uuid, game: &str, score: i32, meta: serde_json::Value, local: &[&str]) {
        sqlx::query(
            "INSERT INTO game_scores (game_key, user_id, score, difficulty, mode, duration_ms, meta, verified, achieved_at) \
             SELECT $1, $2, $3, 'normal', 'classic', 60000, $4, true, (t::timestamp AT TIME ZONE 'Europe/Warsaw') FROM unnest($5::text[]) t",
        )
        .bind(game)
        .bind(user)
        .bind(score)
        .bind(meta)
        .bind(local)
        .execute(pool)
        .await
        .unwrap();
    }

    /// Streaks over generated data: a whole year played every day at 23:30
    /// local time (two DST changes on the way), days counted in the
    /// server's timezone at the edges of midnight, grace days, secret
    /// achievements, switches, and a backfill that dates and never repeats.
    #[tokio::test]
    async fn streaks_dst_backfill_and_switches() {
        let Some((pool, admin, name)) = database().await else { return };
        let tz = "Europe/Warsaw";

        // 365 days in a row, 2025-12-01 .. 2026-11-30: DST starts 2026-03-29, ends 2026-10-25.
        let year = player(&pool, "rok").await;
        sqlx::query(
            "INSERT INTO game_scores (game_key, user_id, score, difficulty, mode, duration_ms, meta, verified, achieved_at) \
             SELECT 'dlugi-lis', $1, 5, 'normal', 'classic', 60000, '{}'::jsonb, true, ((d::date + time '23:30') AT TIME ZONE 'Europe/Warsaw') \
             FROM generate_series(date '2025-12-01', date '2026-11-30', interval '1 day') d",
        )
        .bind(year)
        .execute(&pool)
        .await
        .unwrap();
        let f = facts(&pool, year, tz, 0).await.unwrap();
        assert_eq!(f.get(Metric::PlayDaysStreak), 365, "every local day, across both DST changes");
        assert_eq!(f.get(Metric::PlayDays), 365);
        assert_eq!(f.get(Metric::PlayDaysInYear), 334, "2026 from January 1 to November 30");
        let got = award(&pool, year, tz, "game").await.unwrap();
        for key in ["all_streak_7", "all_streak_30", "all_streak_100", "all_streak_365", "all_days_365"] {
            assert!(got.iter().any(|k| k == key), "{key} in {got:?}");
        }
        assert!(!got.iter().any(|k| k == "all_year_365"), "not a full calendar year");
        assert!(award(&pool, year, tz, "game").await.unwrap().is_empty(), "nothing twice");
        // One day missing breaks the streak...
        sqlx::query("DELETE FROM game_scores WHERE user_id = $1 AND (achieved_at AT TIME ZONE 'Europe/Warsaw')::date = date '2026-06-15'")
            .bind(year)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(facts(&pool, year, tz, 0).await.unwrap().get(Metric::PlayDaysStreak), 196, "the longer part: 2025-12-01 .. 2026-06-14");
        // ... unless the administrator allows a grace day per 30.
        assert_eq!(facts(&pool, year, tz, 1).await.unwrap().get(Metric::PlayDaysStreak), 365);

        // Midnight: 23:59:59 and 00:00:01 are two local days (one in UTC).
        let edge = player(&pool, "polnoc").await;
        played_at(&pool, edge, "dlugi-lis", 3, serde_json::json!({}), &["2026-01-10 23:59:59", "2026-01-11 00:00:01"]).await;
        assert_eq!(facts(&pool, edge, tz, 0).await.unwrap().get(Metric::PlayDaysStreak), 2);
        assert_eq!(facts(&pool, edge, "UTC", 0).await.unwrap().get(Metric::PlayDaysStreak), 1, "the server's timezone decides");
        // The night DST starts (02:00 -> 03:00): 01:30 and 03:30 are the same day.
        let dst = player(&pool, "zmiana").await;
        played_at(&pool, dst, "dlugi-lis", 3, serde_json::json!({}), &["2026-03-28 23:30:00", "2026-03-29 01:30:00", "2026-03-29 03:30:00", "2026-03-30 00:10:00"]).await;
        assert_eq!(facts(&pool, dst, tz, 0).await.unwrap().get(Metric::PlayDaysStreak), 3);

        // A secret achievement: ten crashes at the first obstacle in a row.
        let unlucky = player(&pool, "pech").await;
        let times: Vec<String> = (0..10).map(|i| format!("2026-02-01 12:{i:02}:00")).collect();
        let times: Vec<&str> = times.iter().map(String::as_str).collect();
        played_at(&pool, unlucky, "flappy-fox", 0, serde_json::json!({"passed": 0}), &times[..9]).await;
        assert!(!award(&pool, unlucky, tz, "game").await.unwrap().iter().any(|k| k == "flappy_bad_luck"), "nine are not enough");
        played_at(&pool, unlucky, "flappy-fox", 0, serde_json::json!({"passed": 0}), &times[9..]).await;
        assert!(award(&pool, unlucky, tz, "game").await.unwrap().iter().any(|k| k == "flappy_bad_luck"));
        assert!(achievements::find("flappy_bad_luck").unwrap().secret);

        // Switched off: a category and one achievement are not awarded.
        let off = player(&pool, "wylaczony").await;
        played_at(&pool, off, "flappy-fox", 60, serde_json::json!({"passed": 60}), &["2025-06-01 10:00:00"]).await;
        db::set_achievement_config(&pool, "c:flappy", false, None).await.unwrap();
        assert!(!award(&pool, off, tz, "game").await.unwrap().iter().any(|k| k.starts_with("flappy_")));
        db::set_achievement_config(&pool, "c:flappy", true, None).await.unwrap();
        db::set_achievement_config(&pool, "a:flappy_50", false, None).await.unwrap();

        // Backfill: earned from history, dated by the first score that reached it, once.
        let old = player(&pool, "dawny").await;
        played_at(&pool, old, "flappy-fox", 12, serde_json::json!({"passed": 12}), &["2025-05-01 10:00:00"]).await;
        played_at(&pool, old, "flappy-fox", 120, serde_json::json!({"passed": 120}), &["2025-06-01 10:00:00"]).await;
        let first = backfill_user(&pool, old, tz).await.unwrap();
        assert!(first > 0);
        let rows = db::achievements(&pool, old).await.unwrap();
        let get = |k: &str| rows.iter().find(|r| r.achievement == k);
        assert!(get("flappy_50").is_none(), "switched off");
        assert_eq!(get("flappy_10").unwrap().unlocked_at.date_naive().to_string(), "2025-05-01");
        assert_eq!(get("flappy_100").unwrap().unlocked_at.date_naive().to_string(), "2025-06-01");
        assert!(rows.iter().all(|r| r.source == "backfill"));
        assert_eq!(backfill_user(&pool, old, tz).await.unwrap(), 0, "idempotent");
        assert_eq!(db::achievements(&pool, old).await.unwrap().len(), rows.len());

        drop_database(pool, admin, name).await;
    }
}
