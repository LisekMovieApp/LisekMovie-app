//! Mini-games (Faza 38): the registry, tickets and verified scores,
//! leaderboards, player settings, achievements, the administrator's
//! management and the "Gry" statistics. Lisie Oko's rounds: `eye.rs`.
//!
//! A score of Flappy Fox or Długi Lis is accepted only with a ticket
//! (`POST /api/games/{key}/runs`): one use, a seed chosen by the server, the
//! difficulty's parameters from the server. At the end the browser sends
//! its inputs and the server replays the game (`lisek_games::verify`).

use std::collections::HashMap;

use crate::json::Json;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use lisek_db::games as db;
use lisek_games::achievements::{COSMETICS, Cosmetic};

use crate::auth::{AdminUser, AuthUser};
use crate::state::SharedState;

// --- Errors ------------------------------------------------------------------------------

#[derive(Debug)]
pub struct GamesError(pub StatusCode, pub &'static str);

fn messages(code: &str) -> (&'static str, &'static str) {
    match code {
        "game_not_found" => ("This game does not exist.", "Nie ma takiej gry."),
        "game_disabled" => ("This game is turned off on this server.", "Ta gra jest wyłączona na tym serwerze."),
        "invalid_difficulty" => ("Unknown difficulty or mode.", "Nieznany poziom trudności lub tryb."),
        "daily_limit" => ("You have played this game enough for today.", "Na dziś wykorzystano limit gier w tę grę. Wróć jutro."),
        "too_many_runs" => ("Too many games started in a minute.", "Za dużo gier rozpoczętych w ciągu minuty. Odczekaj chwilę."),
        "run_not_found" => ("This game ticket is unknown or already used.", "Ten bilet gry jest nieznany albo został już użyty."),
        "run_token_required" => ("Scores need a game ticket now; update the page.", "Wyniki wymagają teraz biletu gry. Odśwież stronę."),
        "score_rejected" => ("The score does not match the game's replay.", "Wynik nie zgadza się z przebiegiem gry i nie został zapisany."),
        "invalid_settings" => ("Invalid settings.", "Nieprawidłowe ustawienia."),
        "confirmation_required" => ("Type the confirmation word.", "Wpisz słowo potwierdzające."),
        "leaderboard_disabled" => ("Leaderboards are off for this game.", "Tablica wyników tej gry jest wyłączona."),
        "score_not_found" => ("No such score.", "Nie ma takiego wyniku."),
        "pool_too_small" => ("Not enough frames to play.", "Za mało kadrów do gry. Administrator może wygenerować miniatury (trickplay) w Panelu → Miniatury."),
        "session_not_found" => ("This game is over or unknown.", "Ta rozgrywka się zakończyła albo nie istnieje."),
        "round_finished" => ("This frame is already decided.", "Ta runda jest już rozstrzygnięta."),
        "no_more_zoom" => ("The whole frame is already shown.", "Widać już cały kadr."),
        "invalid_guess" => ("That title cannot be chosen here.", "Tego tytułu nie można tu wybrać."),
        "daily_done" => ("Today's set is finished.", "Dzisiejszy zestaw jest już rozegrany. Nowy jutro."),
        "rate_limited" => ("Too many requests. Wait a moment.", "Za dużo zapytań. Odczekaj chwilę."),
        "server_not_ready" => ("The server is not ready.", "Serwer nie jest gotowy."),
        _ => ("The game could not do that.", "Nie udało się wykonać tej czynności w grze."),
    }
}

impl IntoResponse for GamesError {
    fn into_response(self) -> Response {
        let (en, pl) = messages(self.1);
        (self.0, Json(json!({"error_code": self.1, "message": en, "message_pl": pl}))).into_response()
    }
}

impl From<lisek_db::DbError> for GamesError {
    fn from(error: lisek_db::DbError) -> Self {
        // The request span adds the path, the account and the request id (Faza 42).
        tracing::warn!(%error, "games: database error");
        GamesError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

/// Faza 42: a database error with the name of the query that failed, for
/// the log (`map_err(failed("records"))`).
pub fn failed(query: &'static str) -> impl FnOnce(lisek_db::DbError) -> GamesError {
    move |error| {
        tracing::warn!(%error, query, "games: database error");
        GamesError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

pub fn err(status: StatusCode, code: &'static str) -> GamesError {
    GamesError(status, code)
}

pub fn pool(state: &SharedState) -> Result<lisek_db::PgPool, GamesError> {
    state.pool().ok_or(GamesError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

/// The game row, if it exists and is enabled.
pub async fn enabled_game(pool: &lisek_db::PgPool, key: &str) -> Result<db::Game, GamesError> {
    let key = lisek_games::canonical(key);
    let game = db::get(pool, key).await?.ok_or(err(StatusCode::NOT_FOUND, "game_not_found"))?;
    if !game.enabled {
        return Err(err(StatusCode::NOT_FOUND, "game_disabled"));
    }
    Ok(game)
}

pub fn new_token() -> String {
    lisek_auth::generate_session_token()
}

pub fn token_hash(token: &str) -> String {
    lisek_auth::hash_session_token(token)
}

pub fn random_seed() -> u32 {
    (Uuid::new_v4().as_u128() & 0xffff_ffff) as u32
}

// --- Registry and the player's page --------------------------------------------------------

/// Faza 8: the enabled games (the menu shows "Gry" when the list is not empty).
#[utoipa::path(get, path = "/api/games", tag = "games", responses((status = 200, body = Vec<db::Game>), (status = 401)), security(("lisek_auth" = [])))]
pub async fn list(_auth: AuthUser, State(state): State<SharedState>) -> Result<Json<Vec<db::Game>>, GamesError> {
    let mut games = db::list(&pool(&state)?, false).await?;
    for g in &mut games {
        g.settings = json!({});
    }
    Ok(Json(games))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct GameInfo {
    pub key: String,
    pub name: String,
    pub enabled: bool,
    pub leaderboard_enabled: bool,
    pub difficulties: Vec<&'static str>,
    pub modes: Vec<&'static str>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct MetaResponse {
    pub games: Vec<GameInfo>,
    /// The achievements left on, with their rarity (Faza 40); texts come from the app's language files.
    pub achievements: Vec<crate::achievements::AchievementInfo>,
    pub cosmetics: Vec<Cosmetic>,
}

/// What the games offer: levels, modes, achievements, skins.
#[utoipa::path(get, path = "/api/games/meta", tag = "games", responses((status = 200, body = MetaResponse)), security(("lisek_auth" = [])))]
pub async fn meta(_auth: AuthUser, State(state): State<SharedState>) -> Result<Json<MetaResponse>, GamesError> {
    let games = db::list(&pool(&state)?, false)
        .await?
        .into_iter()
        .filter(|g| lisek_games::GAMES.contains(&g.game_key.as_str()))
        .map(|g| GameInfo {
            difficulties: lisek_games::difficulties(&g.game_key).to_vec(),
            modes: lisek_games::modes(&g.game_key).to_vec(),
            key: g.game_key,
            name: g.name,
            enabled: g.enabled,
            leaderboard_enabled: g.leaderboard_enabled,
        })
        .collect();
    let pool = pool(&state)?;
    Ok(Json(MetaResponse { games, achievements: crate::achievements::infos(&pool).await?, cosmetics: COSMETICS.to_vec() }))
}

/// The player's game settings (stored on the server; the browser keeps a
/// copy for when the server cannot be reached).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct PlayerSettings {
    pub master: f64,
    pub music: f64,
    pub sfx: f64,
    pub muted: bool,
    /// Fewer effects (shaking, flashes, particles); also on with `prefers-reduced-motion`.
    pub reduced_motion: bool,
    /// Colours that do not rely on red and green.
    pub colorblind: bool,
    /// Default level per game.
    pub difficulty: HashMap<String, String>,
    /// Default mode per game.
    pub mode: HashMap<String, String>,
    pub skin: String,
    pub theme: String,
    /// Not shown in leaderboards.
    pub hidden: bool,
    /// Lisie Oko: libraries the player does not want frames or suggestions from.
    pub eye_excluded_libraries: Vec<Uuid>,
    /// Remapped keys: action → `KeyboardEvent.code` values.
    pub keys: HashMap<String, Vec<String>>,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        PlayerSettings {
            master: 0.8,
            music: 0.6,
            sfx: 0.8,
            muted: false,
            reduced_motion: false,
            colorblind: false,
            difficulty: HashMap::new(),
            mode: HashMap::new(),
            skin: "rudy".into(),
            theme: "las".into(),
            hidden: false,
            eye_excluded_libraries: Vec::new(),
            keys: HashMap::new(),
        }
    }
}

impl PlayerSettings {
    pub fn sanitized(mut self, unlocked: &[String]) -> Self {
        let unit = |v: f64| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.8 };
        self.master = unit(self.master);
        self.music = unit(self.music);
        self.sfx = unit(self.sfx);
        self.difficulty.retain(|g, d| lisek_games::difficulties(g).contains(&d.as_str()));
        self.mode.retain(|g, m| lisek_games::modes(g).contains(&m.as_str()));
        if !lisek_games::achievements::cosmetic_allowed(&self.skin, "skin", unlocked) {
            self.skin = "rudy".into();
        }
        if !lisek_games::achievements::cosmetic_allowed(&self.theme, "theme", unlocked) {
            self.theme = "las".into();
        }
        self.eye_excluded_libraries.truncate(200);
        self.keys.retain(|action, codes| {
            codes.retain(|c| c.len() <= 24 && c.chars().all(|ch| ch.is_ascii_alphanumeric()));
            codes.truncate(4);
            action.len() <= 24 && action.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') && !codes.is_empty()
        });
        self.keys = self.keys.into_iter().take(16).collect();
        self
    }
}

pub async fn load_settings(pool: &lisek_db::PgPool, user_id: Uuid) -> Result<PlayerSettings, GamesError> {
    Ok(db::user_settings(pool, user_id).await.map_err(failed("player settings"))?.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default())
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct MeResponse {
    pub settings: PlayerSettings,
    pub achievements: Vec<db::Unlocked>,
    pub records: Vec<db::Record>,
    /// Facts behind the achievements (progress bars), by metric.
    pub progress: HashMap<String, i64>,
}

#[utoipa::path(get, path = "/api/games/me", tag = "games", responses((status = 200, body = MeResponse)), security(("lisek_auth" = [])))]
pub async fn me(auth: AuthUser, State(state): State<SharedState>) -> Result<Json<MeResponse>, GamesError> {
    let pool = pool(&state)?;
    let tz = crate::analytics::timezone(&pool).await;
    let (settings, unlocked, records, progress) = tokio::try_join!(
        load_settings(&pool, auth.user.id),
        async { db::achievements(&pool, auth.user.id).await.map_err(failed("achievements")) },
        async { db::records(&pool, auth.user.id).await.map_err(failed("records")) },
        crate::achievements::progress(&pool, &auth, &tz),
    )?;
    Ok(Json(MeResponse { settings, achievements: unlocked, records, progress }))
}

#[utoipa::path(put, path = "/api/games/me/settings", tag = "games", request_body = PlayerSettings, responses((status = 200, body = PlayerSettings), (status = 400)), security(("lisek_auth" = [])))]
pub async fn save_settings(auth: AuthUser, State(state): State<SharedState>, Json(body): Json<PlayerSettings>) -> Result<Json<PlayerSettings>, GamesError> {
    let pool = pool(&state)?;
    let unlocked: Vec<String> = db::achievements(&pool, auth.user.id).await?.into_iter().map(|a| a.achievement).collect();
    let clean = body.sanitized(&unlocked);
    let value = serde_json::to_value(&clean).map_err(|_| err(StatusCode::BAD_REQUEST, "invalid_settings"))?;
    db::save_user_settings(&pool, auth.user.id, &value).await?;
    Ok(Json(clean))
}

// --- Tickets and scores --------------------------------------------------------------------

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RunRequest {
    pub difficulty: String,
    pub mode: String,
    /// Długi Lis: board size (one of `lisek_games::snake::BOARDS`).
    pub cols: Option<i32>,
    pub rows: Option<i32>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct RunResponse {
    /// One-time ticket: send it back with the score.
    pub run_token: String,
    pub seed: u32,
    pub difficulty: String,
    pub mode: String,
    pub params: lisek_games::RunParams,
    pub personal_best: Option<i32>,
}

/// Checks the daily limit and the flood limit of a new game.
pub async fn may_start(pool: &lisek_db::PgPool, game: &db::Game, user_id: Uuid) -> Result<(), GamesError> {
    if db::runs_last_minute(pool, user_id).await? >= 30 {
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "too_many_runs"));
    }
    if let Some(limit) = game.daily_limit {
        let tz = crate::analytics::timezone(pool).await;
        if db::runs_today(pool, user_id, &game.game_key, &tz).await? >= i64::from(limit) {
            return Err(err(StatusCode::TOO_MANY_REQUESTS, "daily_limit"));
        }
    }
    Ok(())
}

/// A ticket for one game of Flappy Fox or Długi Lis.
#[utoipa::path(post, path = "/api/games/{key}/runs", tag = "games", params(("key" = String, Path)), request_body = RunRequest, responses((status = 200, body = RunResponse), (status = 400), (status = 404), (status = 429)), security(("lisek_auth" = [])))]
pub async fn start_run(auth: AuthUser, State(state): State<SharedState>, Path(key): Path<String>, Json(req): Json<RunRequest>) -> Result<Json<RunResponse>, GamesError> {
    let pool = pool(&state)?;
    let game = enabled_game(&pool, &key).await?;
    let board = req.cols.zip(req.rows);
    let params = lisek_games::run_params(&game.game_key, &req.difficulty, &req.mode, board).ok_or(err(StatusCode::BAD_REQUEST, "invalid_difficulty"))?;
    may_start(&pool, &game, auth.user.id).await?;
    let token = new_token();
    let seed = random_seed();
    db::create_run(
        &pool,
        &db::NewRun {
            token_hash: &token_hash(&token),
            user_id: auth.user.id,
            game: &game.game_key,
            difficulty: &req.difficulty,
            mode: &req.mode,
            seed,
            params: serde_json::to_value(&params).unwrap_or(Value::Null),
            state: None,
            day: None,
        },
    )
    .await?;
    let personal_best = db::personal_best(&pool, auth.user.id, &game.game_key, &req.difficulty, &req.mode, None).await?;
    Ok(Json(RunResponse { run_token: token, seed, difficulty: req.difficulty, mode: req.mode, params, personal_best }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RunFinishRequest {
    pub run_token: String,
    pub score: i64,
    /// Steps the game lasted (60 a second).
    pub ticks: u32,
    #[serde(flatten)]
    pub inputs: lisek_games::RunInputs,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct RunFinishResponse {
    pub score: i64,
    pub verified: bool,
    /// Best before this game (`null`: first game on this board).
    pub previous_best: Option<i32>,
    pub record: bool,
    /// Place on the all-time board (`null` when the board is off or the player hides).
    pub rank: Option<i64>,
    pub new_achievements: Vec<String>,
}

/// Ends a game: the server replays it and saves the score.
#[utoipa::path(post, path = "/api/games/runs/finish", tag = "games", request_body = RunFinishRequest, responses((status = 200, body = RunFinishResponse), (status = 404), (status = 422)), security(("lisek_auth" = [])))]
pub async fn finish_run(auth: AuthUser, State(state): State<SharedState>, Json(req): Json<RunFinishRequest>) -> Result<Json<RunFinishResponse>, GamesError> {
    let pool = pool(&state)?;
    let run = db::run_by_token(&pool, &token_hash(&req.run_token)).await?.filter(|r| r.user_id == auth.user.id && r.status == "open");
    let run = run.ok_or(err(StatusCode::NOT_FOUND, "run_not_found"))?;
    let params: lisek_games::RunParams = serde_json::from_value(run.params.clone()).map_err(|_| err(StatusCode::NOT_FOUND, "run_not_found"))?;
    let elapsed = (Utc::now() - run.started_at).num_milliseconds();
    let verdict = lisek_games::verify(&params, run.seed as u32, &req.inputs, req.ticks, req.score, elapsed);
    let verified = match verdict {
        Ok(v) => v,
        Err(why) => {
            let reason = match why {
                lisek_games::Rejected::Invalid => "invalid_inputs",
                lisek_games::Rejected::Mismatch => "replay_mismatch",
                lisek_games::Rejected::TooFast => "too_fast",
            };
            db::close_run(&pool, run.id, "rejected", Some(reason)).await?;
            tracing::info!(user = %auth.user.username, game = %run.game_key, reason, "a game score was rejected");
            return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "score_rejected"));
        }
    };
    if !db::close_run(&pool, run.id, "finished", None).await? {
        return Err(err(StatusCode::NOT_FOUND, "run_not_found"));
    }
    let duration_ms = (i64::from(verified.ticks) * 1000 / 60).min(i64::from(i32::MAX)) as i32;
    let saved = save_and_award(&pool, &auth, &run, verified.score.clamp(0, 100_000) as i32, duration_ms, verified.meta, true).await?;
    Ok(Json(saved))
}

/// Saves a finished game's score and checks the achievements.
pub async fn save_and_award(pool: &lisek_db::PgPool, auth: &AuthUser, run: &db::Run, score: i32, duration_ms: i32, meta: Value, verified: bool) -> Result<RunFinishResponse, GamesError> {
    let tz = crate::analytics::timezone(pool).await;
    let previous_best = db::personal_best(pool, auth.user.id, &run.game_key, &run.difficulty, &run.mode, None).await?;
    db::insert_score(
        pool,
        &db::NewScore {
            game: &run.game_key,
            user_id: auth.user.id,
            difficulty: &run.difficulty,
            mode: &run.mode,
            score,
            run_id: Some(run.id),
            duration_ms,
            meta,
            verified,
        },
        &tz,
    )
    .await?;
    let game = db::get(pool, &run.game_key).await?;
    let settings = load_settings(pool, auth.user.id).await?;
    let rank = if game.as_ref().is_some_and(|g| g.leaderboard_enabled) {
        let (_, mine) = db::board(pool, &run.game_key, &run.difficulty, &run.mode, None, 1, auth.user.id).await?;
        mine.map(|m| m.rank)
    } else {
        None
    };
    let top = rank == Some(1) && !settings.hidden && score > 0;
    let _ = top;
    let new_achievements = crate::achievements::award(pool, auth.user.id, &tz, "game").await?;
    Ok(RunFinishResponse {
        score: i64::from(score),
        verified,
        previous_best,
        record: previous_best.is_none_or(|b| score > b),
        rank: if settings.hidden { None } else { rank },
        new_achievements,
    })
}

/// Faza 8's score submission: scores now need a ticket.
#[utoipa::path(post, path = "/api/games/{key}/scores", tag = "games", params(("key" = String, Path)), responses((status = 410)), security(("lisek_auth" = [])))]
pub async fn save(_auth: AuthUser) -> GamesError {
    err(StatusCode::GONE, "run_token_required")
}

/// Faza 8's leaderboard (best score of each account, every level).
#[utoipa::path(get, path = "/api/games/{key}/leaderboard", tag = "games", params(("key" = String, Path)), responses((status = 200, body = Vec<db::Score>), (status = 404)), security(("lisek_auth" = [])))]
pub async fn leaderboard(_auth: AuthUser, State(state): State<SharedState>, Path(key): Path<String>) -> Result<Json<Vec<db::Score>>, GamesError> {
    let pool = pool(&state)?;
    let game = enabled_game(&pool, &key).await?;
    Ok(Json(db::leaderboard(&pool, &game.game_key).await?))
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct BoardQuery {
    pub difficulty: String,
    pub mode: String,
    /// `today`, `week`, `month` or `all` (default).
    pub period: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BoardResponse {
    pub rows: Vec<BoardEntry>,
    pub me: Option<BoardEntry>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BoardEntry {
    #[serde(flatten)]
    pub row: db::BoardRow,
    pub avatar_url: Option<String>,
}

fn since(period: Option<&str>) -> Option<chrono::DateTime<Utc>> {
    let now = Utc::now();
    match period {
        Some("today") => Some(now - ChronoDuration::hours(24)),
        Some("week") => Some(now - ChronoDuration::days(7)),
        Some("month") => Some(now - ChronoDuration::days(30)),
        _ => None,
    }
}

/// A leaderboard: one game, level and mode, over a period.
#[utoipa::path(get, path = "/api/games/{key}/board", tag = "games", params(("key" = String, Path), BoardQuery), responses((status = 200, body = BoardResponse), (status = 404)), security(("lisek_auth" = [])))]
pub async fn board(auth: AuthUser, State(state): State<SharedState>, Path(key): Path<String>, Query(q): Query<BoardQuery>) -> Result<Json<BoardResponse>, GamesError> {
    let pool = pool(&state)?;
    let game = enabled_game(&pool, &key).await?;
    if !game.leaderboard_enabled {
        return Err(err(StatusCode::NOT_FOUND, "leaderboard_disabled"));
    }
    // Lisie Oko's daily board counts the local day.
    let from = if game.game_key == lisek_games::EYE && q.period.as_deref() == Some("today") {
        let tz = crate::analytics::timezone(&pool).await;
        let today = lisek_db::analytics::settings::today(&pool, &tz).await?;
        Some(lisek_db::analytics::settings::local_midnight(&pool, today, &tz).await?)
    } else {
        since(q.period.as_deref())
    };
    let (rows, me) = db::board(&pool, &game.game_key, &q.difficulty, &q.mode, from, q.limit.unwrap_or(20).clamp(1, 100), auth.user.id).await?;
    let entry = |row: db::BoardRow| BoardEntry { avatar_url: crate::profile::avatar_url(row.user_id, row.avatar_version), row };
    Ok(Json(BoardResponse { rows: rows.into_iter().map(entry).collect(), me: me.map(entry) }))
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct HistoryQuery {
    pub game: Option<String>,
    pub limit: Option<i64>,
}

#[utoipa::path(get, path = "/api/games/me/history", tag = "games", params(HistoryQuery), responses((status = 200, body = Vec<db::HistoryRow>)), security(("lisek_auth" = [])))]
pub async fn history(auth: AuthUser, State(state): State<SharedState>, Query(q): Query<HistoryQuery>) -> Result<Json<Vec<db::HistoryRow>>, GamesError> {
    Ok(Json(db::history(&pool(&state)?, auth.user.id, q.game.as_deref(), q.limit.unwrap_or(20).clamp(1, 200)).await?))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ResetRequest {
    /// One game, or every game when absent.
    pub game: Option<String>,
    /// Must be `RESETUJ`.
    pub confirm: String,
}

pub const CONFIRM_WORD: &str = "RESETUJ";

/// Faza 40: the confirmation of a reset is a fixed token, not a word of a
/// language: `RESET` (what the web app sends, whatever word the player
/// typed in their language) or `RESETUJ` (Faza 38 clients).
pub fn confirmed(word: &str) -> bool {
    let w = word.trim().to_uppercase();
    w == "RESET" || w == CONFIRM_WORD
}

/// Removes the player's own scores (one game or all).
#[utoipa::path(post, path = "/api/games/me/reset", tag = "games", request_body = ResetRequest, responses((status = 200), (status = 400)), security(("lisek_auth" = [])))]
pub async fn reset_mine(auth: AuthUser, State(state): State<SharedState>, Json(req): Json<ResetRequest>) -> Result<Json<Value>, GamesError> {
    if !confirmed(&req.confirm) {
        return Err(err(StatusCode::BAD_REQUEST, "confirmation_required"));
    }
    let pool = pool(&state)?;
    let filter = db::ScoreFilter { users: vec![auth.user.id], game: req.game.map(|g| lisek_games::canonical(&g).to_owned()), ..Default::default() };
    let (_, removed) = db::remove_scores(&pool, &filter).await?;
    Ok(Json(json!({"removed": removed})))
}

/// The player's own scores, settings and achievements as JSON.
#[utoipa::path(get, path = "/api/games/me/export", tag = "games", responses((status = 200, description = "JSON file")), security(("lisek_auth" = [])))]
pub async fn export_mine(auth: AuthUser, State(state): State<SharedState>) -> Result<Response, GamesError> {
    let pool = pool(&state)?;
    let body = json!({
        "user": auth.user.username,
        "exported_at": Utc::now(),
        "settings": load_settings(&pool, auth.user.id).await?,
        "achievements": db::achievements(&pool, auth.user.id).await?,
        "records": db::records(&pool, auth.user.id).await?,
        "scores": db::history(&pool, auth.user.id, None, 10_000).await?,
    });
    Ok((
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"lisek-games-scores.json\"".to_owned()),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        serde_json::to_string_pretty(&body).unwrap_or_default(),
    )
        .into_response())
}

// --- Administrator -------------------------------------------------------------------------------

#[utoipa::path(get, path = "/api/admin/games", tag = "admin", responses((status = 200, body = Vec<db::Game>), (status = 403)), security(("lisek_auth" = [])))]
pub async fn admin_list(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<db::Game>>, GamesError> {
    let pool = pool(&state)?;
    let mut games = db::list(&pool, true).await?;
    for g in &mut games {
        if g.game_key == lisek_games::EYE {
            g.settings = serde_json::to_value(eye_config(&g.settings)).unwrap_or(Value::Null);
        }
    }
    Ok(Json(games))
}

/// Lisie Oko's settings with the defaults filled in.
pub fn eye_config(raw: &Value) -> lisek_games::eye::EyeConfig {
    serde_json::from_value::<lisek_games::eye::EyeConfig>(raw.clone()).unwrap_or_default().sanitized()
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct GameConfig {
    pub enabled: bool,
    pub leaderboard_enabled: Option<bool>,
    /// `0` or absent with `clear_daily_limit`: no limit.
    pub daily_limit: Option<i32>,
    #[serde(default)]
    pub clear_daily_limit: bool,
    /// Lisie Oko: `EyeConfig`.
    #[schema(value_type = Object)]
    pub settings: Option<Value>,
}

#[utoipa::path(put, path = "/api/admin/games/{key}", tag = "admin", params(("key" = String, Path)), request_body = GameConfig, responses((status = 204), (status = 400), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn configure(admin: AdminUser, State(state): State<SharedState>, Path(key): Path<String>, Json(req): Json<GameConfig>) -> Result<StatusCode, GamesError> {
    let pool = pool(&state)?;
    let key = lisek_games::canonical(&key).to_owned();
    let current = db::get(&pool, &key).await?.ok_or(err(StatusCode::NOT_FOUND, "game_not_found"))?;
    let settings = match (&req.settings, key.as_str()) {
        (Some(v), lisek_games::EYE) => {
            let cfg: lisek_games::eye::EyeConfig = serde_json::from_value(v.clone()).map_err(|_| err(StatusCode::BAD_REQUEST, "invalid_settings"))?;
            Some(serde_json::to_value(cfg.sanitized()).unwrap_or(Value::Null))
        }
        (Some(_), _) => return Err(err(StatusCode::BAD_REQUEST, "invalid_settings")),
        (None, _) => None,
    };
    let daily_limit = if req.clear_daily_limit || req.daily_limit == Some(0) {
        None
    } else {
        req.daily_limit.map(|l| l.clamp(1, 1000)).or(current.daily_limit)
    };
    let update = db::GameUpdate {
        enabled: req.enabled,
        leaderboard_enabled: req.leaderboard_enabled.unwrap_or(current.leaderboard_enabled),
        daily_limit,
        settings,
    };
    db::update(&pool, &key, &update).await?;
    db::log(&pool, Some(admin.0.user.id), "configure", &json!({"game": key, "enabled": update.enabled, "leaderboard": update.leaderboard_enabled, "daily_limit": update.daily_limit, "settings_changed": update.settings.is_some()})).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct AdminScoresQuery {
    pub users: Option<String>,
    pub game: Option<String>,
    pub difficulty: Option<String>,
    pub mode: Option<String>,
    pub from: Option<chrono::DateTime<Utc>>,
    pub to: Option<chrono::DateTime<Utc>>,
    pub removed: Option<bool>,
    pub verified: Option<bool>,
    /// `score` (default), `score_asc`, `recent`, `oldest`, `user`, `duration`.
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    /// `csv` downloads the list.
    pub format: Option<String>,
}

fn score_filter(q: &AdminScoresQuery) -> db::ScoreFilter {
    db::ScoreFilter {
        users: q.users.as_deref().unwrap_or("").split(',').filter_map(|s| s.trim().parse().ok()).collect(),
        game: q.game.clone().filter(|g| !g.is_empty()),
        difficulty: q.difficulty.clone().filter(|d| !d.is_empty()),
        mode: q.mode.clone().filter(|m| !m.is_empty()),
        from: q.from,
        to: q.to,
        removed: q.removed.unwrap_or(false),
        verified: q.verified,
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct AdminScoresResponse {
    pub rows: Vec<AdminScoreEntry>,
    pub total: i64,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct AdminScoreEntry {
    #[serde(flatten)]
    pub row: db::AdminScore,
    pub avatar_url: Option<String>,
}

fn csv_field(v: &str) -> String {
    let v = if v.starts_with(['=', '+', '-', '@']) { format!("'{v}") } else { v.to_owned() };
    format!("\"{}\"", v.replace('"', "\"\""))
}

/// Scores of every player (filters, sorting, paging, CSV).
#[utoipa::path(get, path = "/api/admin/games/scores", tag = "admin", params(AdminScoresQuery), responses((status = 200, body = AdminScoresResponse)), security(("lisek_auth" = [])))]
pub async fn admin_scores(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<AdminScoresQuery>) -> Result<Response, GamesError> {
    let pool = pool(&state)?;
    let f = score_filter(&q);
    let csv = q.format.as_deref() == Some("csv");
    let limit = if csv { 100_000 } else { q.limit.unwrap_or(50).clamp(1, 500) };
    let (rows, total) = db::admin_scores(&pool, &f, q.sort.as_deref().unwrap_or("score"), limit, q.offset.unwrap_or(0).max(0)).await?;
    if csv {
        let mut out = String::from("gracz,gra,poziom,tryb,wynik,czas_s,zweryfikowany,data,usuniety\n");
        for r in &rows {
            out.push_str(&format!(
                "{},{},{},{},{},{},{},{},{}\n",
                csv_field(&r.username),
                r.game_key,
                r.difficulty,
                r.mode,
                r.score,
                r.duration_ms / 1000,
                if r.verified { "tak" } else { "nie" },
                r.achieved_at.to_rfc3339(),
                r.removed_at.map(|t| t.to_rfc3339()).unwrap_or_default()
            ));
        }
        return Ok((
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
                (header::CONTENT_DISPOSITION, "attachment; filename=\"lisek-games-scores.csv\"".to_owned()),
            ],
            out,
        )
            .into_response());
    }
    let rows = rows.into_iter().map(|row| AdminScoreEntry { avatar_url: crate::profile::avatar_url(row.user_id, row.avatar_version), row }).collect();
    Ok(Json(AdminScoresResponse { rows, total }).into_response())
}

#[utoipa::path(delete, path = "/api/admin/games/scores/{id}", tag = "admin", params(("id" = Uuid, Path)), responses((status = 204), (status = 404)), security(("lisek_auth" = [])))]
pub async fn admin_remove_score(admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, GamesError> {
    let pool = pool(&state)?;
    if !db::remove_score(&pool, id).await? {
        return Err(err(StatusCode::NOT_FOUND, "score_not_found"));
    }
    db::log(&pool, Some(admin.0.user.id), "remove_score", &json!({"score": id})).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RestoreRequest {
    pub id: Option<Uuid>,
    pub batch: Option<Uuid>,
}

#[utoipa::path(post, path = "/api/admin/games/scores/restore", tag = "admin", request_body = RestoreRequest, responses((status = 200)), security(("lisek_auth" = [])))]
pub async fn admin_restore(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<RestoreRequest>) -> Result<Json<Value>, GamesError> {
    let pool = pool(&state)?;
    let restored = db::restore(&pool, req.id, req.batch).await?;
    db::log(&pool, Some(admin.0.user.id), "restore", &json!({"score": req.id, "batch": req.batch, "restored": restored})).await?;
    Ok(Json(json!({"restored": restored})))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct AdminResetRequest {
    pub user: Option<Uuid>,
    pub game: Option<String>,
    pub difficulty: Option<String>,
    pub mode: Option<String>,
    /// Must be `RESETUJ`.
    pub confirm: String,
}

/// Removes scores (one player, one game, one level, or everything). They
/// can be restored from the log (`batch`).
#[utoipa::path(post, path = "/api/admin/games/reset", tag = "admin", request_body = AdminResetRequest, responses((status = 200), (status = 400)), security(("lisek_auth" = [])))]
pub async fn admin_reset(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<AdminResetRequest>) -> Result<Json<Value>, GamesError> {
    if !confirmed(&req.confirm) {
        return Err(err(StatusCode::BAD_REQUEST, "confirmation_required"));
    }
    let pool = pool(&state)?;
    let f = db::ScoreFilter {
        users: req.user.into_iter().collect(),
        game: req.game.clone().filter(|g| !g.is_empty()).map(|g| lisek_games::canonical(&g).to_owned()),
        difficulty: req.difficulty.clone().filter(|d| !d.is_empty()),
        mode: req.mode.clone().filter(|m| !m.is_empty()),
        ..Default::default()
    };
    let (batch, removed) = db::remove_scores(&pool, &f).await?;
    db::log(&pool, Some(admin.0.user.id), "reset", &json!({"user": req.user, "game": f.game, "difficulty": f.difficulty, "mode": f.mode, "batch": batch, "removed": removed})).await?;
    Ok(Json(json!({"removed": removed, "batch": batch})))
}

#[utoipa::path(get, path = "/api/admin/games/log", tag = "admin", responses((status = 200, body = Vec<db::GameLogEntry>)), security(("lisek_auth" = [])))]
pub async fn admin_log(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<db::GameLogEntry>>, GamesError> {
    Ok(Json(db::admin_log(&pool(&state)?, 200).await?))
}

// --- Statistics ("Gry" in /admin/stats) ----------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct GamesStatsResponse {
    pub days: Vec<db::DayPoint>,
    pub games: Vec<db::GameSlice>,
    pub players: Vec<StatsPlayer>,
    pub eye_accuracy: Vec<lisek_db::eye::LevelAccuracy>,
    pub hardest: Vec<lisek_db::eye::HardTitle>,
    pub mistakes: Vec<lisek_db::eye::Mistake>,
    pub anonymized: bool,
    /// Faza 40: achievements — how many players hold each (rarity), the
    /// latest earned, players by the number of badges.
    pub achievement_rarity: Vec<RarityRow>,
    pub recent_achievements: Vec<RecentAchievement>,
    pub badge_ranking: Vec<BadgeEntry>,
    pub achievement_players: i64,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct RarityRow {
    pub key: String,
    pub holders: i64,
    /// Percent of players; `null` with too few players.
    pub percent: Option<f64>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct RecentAchievement {
    #[serde(flatten)]
    pub row: db::RecentUnlock,
    pub avatar_url: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct BadgeEntry {
    #[serde(flatten)]
    pub row: db::BadgeRow,
    pub avatar_url: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct StatsPlayer {
    #[serde(flatten)]
    pub row: db::PlayerRow,
    pub avatar_url: Option<String>,
}

/// Faza 35's statistics page, section "Gry" (range and users from the shared filter bar).
#[utoipa::path(get, path = "/api/admin/analytics/games", tag = "admin", params(crate::analytics::AnalyticsQuery), responses((status = 200, body = GamesStatsResponse)), security(("lisek_auth" = [])))]
pub async fn stats(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<crate::analytics::AnalyticsQuery>) -> Result<Json<GamesStatsResponse>, GamesError> {
    let pool = pool(&state)?;
    let p = crate::analytics::parse(&pool, &q).await.map_err(|_| err(StatusCode::BAD_REQUEST, "invalid_range"))?;
    let f = &p.filter;
    let tz = crate::analytics::timezone(&pool).await;
    let range = db::StatsRange { from: f.from, to: f.to, timezone: &tz, users: &f.users };
    let anonymize = lisek_db::analytics::settings::get(&pool).await.map(|s| s.anonymize).unwrap_or(false);
    let (days, games, players, eye_accuracy, hardest, mistakes) = tokio::try_join!(
        db::stats_days(&pool, &range),
        db::stats_games(&pool, &range),
        db::stats_players(&pool, &range, 20),
        lisek_db::eye::accuracy(&pool, f.from, f.to, &f.users),
        lisek_db::eye::hardest(&pool, f.from, f.to, &f.users, 2, 15),
        lisek_db::eye::mistakes(&pool, f.from, f.to, &f.users, 15),
    )?;
    let players = players
        .into_iter()
        .map(|mut row| {
            let avatar_url = if anonymize { None } else { crate::profile::avatar_url(row.user_id, row.avatar_version) };
            if anonymize {
                row.username = crate::analytics::pseudonym(row.user_id);
            }
            StatsPlayer { row, avatar_url }
        })
        .collect();
    let (achievement_players, held) = crate::achievements::rarity(&pool).await?;
    let mut achievement_rarity: Vec<RarityRow> = held.into_iter().map(|(key, (holders, percent))| RarityRow { key, holders, percent }).collect();
    achievement_rarity.sort_by(|a, b| a.holders.cmp(&b.holders).then(a.key.cmp(&b.key)));
    let hide = |user_id: Uuid, name: &mut String, version: Option<i64>| {
        if anonymize {
            *name = crate::analytics::pseudonym(user_id);
            None
        } else {
            crate::profile::avatar_url(user_id, version)
        }
    };
    let recent_achievements = db::recent_unlocks(&pool, &f.users, 20)
        .await?
        .into_iter()
        .map(|mut row| {
            let avatar_url = hide(row.user_id, &mut row.username, row.avatar_version);
            RecentAchievement { row, avatar_url }
        })
        .collect();
    let badge_ranking = db::badge_ranking(&pool, &f.users, 15)
        .await?
        .into_iter()
        .map(|mut row| {
            let avatar_url = hide(row.user_id, &mut row.username, row.avatar_version);
            BadgeEntry { row, avatar_url }
        })
        .collect();
    Ok(Json(GamesStatsResponse { days, games, players, eye_accuracy, hardest, mistakes, anonymized: anonymize, achievement_rarity, recent_achievements, badge_ranking, achievement_players }))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PlayerDetail {
    pub username: String,
    pub records: Vec<db::Record>,
    pub history: Vec<db::HistoryRow>,
    pub achievements: Vec<db::Unlocked>,
    pub minutes: i64,
}

/// Drill-down to one player (statistics).
#[utoipa::path(get, path = "/api/admin/analytics/games/players/{user_id}", tag = "admin", params(("user_id" = Uuid, Path)), responses((status = 200, body = PlayerDetail)), security(("lisek_auth" = [])))]
pub async fn stats_player(_admin: AdminUser, State(state): State<SharedState>, Path(user_id): Path<Uuid>) -> Result<Json<PlayerDetail>, GamesError> {
    let pool = pool(&state)?;
    let tz = crate::analytics::timezone(&pool).await;
    let anonymize = lisek_db::analytics::settings::get(&pool).await.map(|s| s.anonymize).unwrap_or(false);
    let username = if anonymize {
        crate::analytics::pseudonym(user_id)
    } else {
        lisek_db::devices::user_by_id(&pool, user_id).await?.map(|u| u.username).ok_or(err(StatusCode::NOT_FOUND, "score_not_found"))?
    };
    let facts = db::facts(&pool, user_id, &tz).await?;
    let minutes = facts.values.iter().find(|(k, _)| k == "total_minutes").map_or(0, |(_, v)| *v);
    Ok(Json(PlayerDetail {
        username,
        records: db::records(&pool, user_id).await?,
        history: db::history(&pool, user_id, None, 30).await?,
        achievements: db::achievements(&pool, user_id).await?,
        minutes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Faza 40: the server sends ids only, so every achievement, cosmetic and
    /// error code must have a text in every language the web app ships
    /// (`LisekMovie-Frontend/src/lib/i18n/games/<code>.json`).
    #[test]
    fn every_id_has_a_text_in_every_language() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../LisekMovie-Frontend/src/lib/i18n/games");
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        let source = include_str!("games.rs");
        let codes: Vec<&str> = source
            .lines()
            .filter_map(|l| l.trim().strip_prefix('"')?.split_once("\" => ("))
            .map(|(code, _)| code)
            .collect();
        assert!(codes.len() >= 20, "error codes found: {codes:?}");
        let mut languages = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            languages += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            let dict: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
            let has = |pointer: String| dict.pointer(&pointer).and_then(|v| v.as_str()).is_some_and(|v| !v.trim().is_empty());
            let lang = path.display();
            for a in lisek_games::achievements::ALL.iter() {
                assert!(has(format!("/ach/{}/name", a.key)), "{lang}: games.ach.{}.name", a.key);
                assert!(has(format!("/ach/{}/description", a.key)), "{lang}: games.ach.{}.description", a.key);
                let tier = serde_json::to_value(a.tier).unwrap();
                let tier = tier.as_str().unwrap();
                assert!(has(format!("/achievements/tiers/{tier}")), "{lang}: tier {tier}");
                assert!(has(format!("/achievements/categories/{}", a.category.key())), "{lang}: category {}", a.category.key());
            }
            for c in COSMETICS.iter() {
                assert!(has(format!("/cosmetics/{}", c.key)), "{lang}: games.cosmetics.{}", c.key);
            }
            for code in &codes {
                assert!(has(format!("/errors/{code}")), "{lang}: games.errors.{code}");
            }
        }
        assert!(languages >= 2, "en and pl at least");
        // And every icon is drawn by the web app's `GameIcon.svelte`.
        let icons = std::fs::read_to_string(dir.join("../../games/GameIcon.svelte")).unwrap();
        for a in lisek_games::achievements::ALL.iter() {
            assert!(icons.contains(&format!("\t\t{}: ", a.icon)) || icons.contains(&format!("\t\t{}:\n", a.icon)), "GameIcon lacks {}", a.icon);
        }
    }

    #[test]
    fn settings_are_cleaned() {
        let mut s = PlayerSettings { master: 7.0, music: f64::NAN, skin: "polarny".into(), theme: "nope".into(), ..Default::default() };
        s.difficulty.insert("flappy-fox".into(), "nightmare".into());
        s.difficulty.insert("flappy-fox-x".into(), "easy".into());
        s.difficulty.insert("dlugi-lis".into(), "impossible".into());
        s.keys.insert("flap".into(), vec!["Space".into(), "<script>".into()]);
        let c = s.sanitized(&[]);
        assert_eq!(c.master, 1.0);
        assert_eq!(c.music, 0.8);
        assert_eq!(c.skin, "rudy", "locked skin falls back");
        assert_eq!(c.theme, "las");
        assert_eq!(c.difficulty.len(), 1);
        assert_eq!(c.keys["flap"], vec!["Space".to_owned()]);
        let ok = PlayerSettings { skin: "polarny".into(), ..Default::default() }.sanitized(&["flappy_50".into()]);
        assert_eq!(ok.skin, "polarny");
    }

    #[test]
    fn reset_confirmation_is_a_token() {
        assert!(confirmed("RESET") && confirmed(" resetuj ") && confirmed("Reset"));
        assert!(!confirmed("tak") && !confirmed(""));
    }

    #[test]
    fn csv_is_safe_for_spreadsheets() {
        assert_eq!(csv_field("=cmd()"), "\"'=cmd()\"");
        assert_eq!(csv_field("a\"b"), "\"a\"\"b\"");
    }
}
