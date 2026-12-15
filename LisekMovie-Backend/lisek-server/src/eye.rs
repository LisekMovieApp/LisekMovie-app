//! Lisie Oko (Faza 38): name the film or series from a frame. Played on
//! the server: it draws frames from trickplay thumbnails, crops them, takes
//! answers by id (never by text), scores them and reveals the title only
//! when the round is over.
//!
//! Anti-leak: a picture is served under a random one-time-ish address
//! (`/api/games/lisie-oko/frame/{token}`) that maps to the round on the
//! server; no item id, title or file name reaches the browser before the
//! round ends, and a zoomed level never sends the whole frame.

use std::path::PathBuf;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use image::{DynamicImage, GrayImage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use lisek_db::eye as edb;
use lisek_db::games as db;
use lisek_games::eye::{Answered, EyeConfig, Hit, crop_window, max_points, score, zoom_steps};
use lisek_games::rng::Rng;

use crate::auth::{AdminUser, AuthUser};
use crate::games::{GamesError, err, enabled_game, eye_config, load_settings, may_start, new_token, pool, random_seed, save_and_award, token_hash};
use crate::state::{SharedState, config_dir};

const GAME: &str = lisek_games::EYE;

fn trickplay_root() -> PathBuf {
    config_dir().join("trickplay")
}

// --- Measuring frames ---------------------------------------------------------------------

/// Pixel rectangle of thumbnail `n` on its sheet, and the sheet's index.
pub fn tile(n: i32, g: &edb::TrickplayGeometry) -> (u32, u32, u32, u32, u32) {
    let per = (g.grid_columns * g.grid_rows).max(1);
    let sheet = n / per;
    let i = n % per;
    let x = (i % g.grid_columns.max(1)) * g.tile_width;
    let y = (i / g.grid_columns.max(1)) * g.tile_height;
    (sheet as u32, x as u32, y as u32, g.tile_width as u32, g.tile_height as u32)
}

/// Brightness, contrast, detail and a fingerprint of one thumbnail.
#[derive(Debug, Clone, Copy)]
pub struct Measure {
    pub mean: f32,
    pub std: f32,
    pub edges: f32,
    pub hash: u64,
    pub focus: (f32, f32),
}

const GW: usize = 64;
const GH: usize = 36;

/// Measures a thumbnail (a grayscale crop of the sheet).
pub fn measure(img: &GrayImage) -> Measure {
    let (w, h) = img.dimensions();
    let mut grid = [[0f32; GW]; GH];
    for (gy, row) in grid.iter_mut().enumerate() {
        for (gx, cell) in row.iter_mut().enumerate() {
            let x0 = gx as u32 * w / GW as u32;
            let x1 = ((gx as u32 + 1) * w / GW as u32).max(x0 + 1).min(w);
            let y0 = gy as u32 * h / GH as u32;
            let y1 = ((gy as u32 + 1) * h / GH as u32).max(y0 + 1).min(h);
            let mut sum = 0u32;
            let mut n = 0u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += u32::from(img.get_pixel(x, y).0[0]);
                    n += 1;
                }
            }
            *cell = sum as f32 / n.max(1) as f32;
        }
    }
    let n = (GW * GH) as f32;
    let mean = grid.iter().flatten().sum::<f32>() / n;
    let var = grid.iter().flatten().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n;
    // Detail: gradient energy, also per 8×6 block for the focus.
    let mut edges = 0f32;
    let mut blocks = [[0f32; 8]; 6];
    for y in 0..GH - 1 {
        for x in 0..GW - 1 {
            let e = (grid[y][x + 1] - grid[y][x]).abs() + (grid[y + 1][x] - grid[y][x]).abs();
            edges += e;
            blocks[y * 6 / GH][x * 8 / GW] += e;
        }
    }
    edges /= ((GW - 1) * (GH - 1)) as f32;
    let mut best = (0usize, 0usize, -1f32);
    for by in 0..6 {
        for bx in 0..8 {
            let mut s = 0f32;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (yy, xx) = (by as i32 + dy, bx as i32 + dx);
                    if (0..6).contains(&yy) && (0..8).contains(&xx) {
                        s += blocks[yy as usize][xx as usize] * if dx == 0 && dy == 0 { 2.0 } else { 1.0 };
                    }
                }
            }
            if s > best.2 {
                best = (bx, by, s);
            }
        }
    }
    // dHash: 9×8 averages, each compared with its right neighbour.
    let mut hash = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            let cell = |cx: usize| {
                let (x0, x1) = (cx * GW / 9, ((cx + 1) * GW / 9).max(cx * GW / 9 + 1));
                let (y0, y1) = (y * GH / 8, ((y + 1) * GH / 8).max(y * GH / 8 + 1));
                let mut s = 0f32;
                for row in &grid[y0..y1] {
                    s += row[x0..x1].iter().sum::<f32>();
                }
                s / ((x1 - x0) * (y1 - y0)) as f32
            };
            if cell(x) > cell(x + 1) {
                hash |= 1 << (y * 8 + x);
            }
        }
    }
    Measure { mean, std: var.sqrt(), edges, hash, focus: ((best.0 as f32 + 0.5) / 8.0, (best.1 as f32 + 0.5) / 6.0) }
}

/// Whether a thumbnail is worth showing: not black, not washed out, not flat.
pub fn usable(m: &Measure) -> bool {
    m.mean > 28.0 && m.mean < 225.0 && m.std >= 20.0 && m.edges >= 5.0
}

pub const KEEP_PER_TITLE: usize = 24;

/// Picks the frames of one title: usable, best first, no near duplicates,
/// a few thumbnails apart.
pub fn choose(measured: &[(i32, Measure)]) -> Vec<edb::Frame> {
    let mut candidates: Vec<&(i32, Measure)> = measured.iter().filter(|(_, m)| usable(m)).collect();
    candidates.sort_by(|a, b| (b.1.std * b.1.edges).total_cmp(&(a.1.std * a.1.edges)).then(a.0.cmp(&b.0)));
    let mut kept: Vec<(i32, Measure)> = Vec::new();
    for (n, m) in candidates {
        if kept.len() >= KEEP_PER_TITLE {
            break;
        }
        if kept.iter().any(|(k, km)| (k - n).abs() < 3 || (km.hash ^ m.hash).count_ones() <= 10) {
            continue;
        }
        kept.push((*n, *m));
    }
    kept.into_iter()
        .map(|(thumb, m)| edb::Frame { thumb, quality: (m.std * m.edges / 100.0).min(1000.0), focus_x: m.focus.0, focus_y: m.focus.1 })
        .collect()
}

/// Measures every thumbnail between 9% and 91% of a title (titles and
/// credits are skipped).
fn scan_item(todo: &edb::ScanTodo) -> Vec<edb::Frame> {
    let g = edb::TrickplayGeometry {
        interval_seconds: todo.interval_seconds,
        tile_width: todo.tile_width,
        tile_height: todo.tile_height,
        grid_columns: todo.grid_columns,
        grid_rows: todo.grid_rows,
        sheet_count: todo.sheet_count,
    };
    let count = todo.thumbnail_count;
    let (first, last) = (count * 9 / 100, count * 91 / 100);
    let dir = lisek_playback::trickplay::item_dir(&trickplay_root(), &todo.item_id.to_string());
    let mut measured = Vec::new();
    let mut sheet_index = u32::MAX;
    let mut sheet: Option<GrayImage> = None;
    for n in first..last.max(first) {
        let (s, x, y, w, h) = tile(n, &g);
        if s != sheet_index {
            sheet_index = s;
            sheet = std::fs::read(dir.join(lisek_playback::trickplay::sheet_name(s))).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| i.to_luma8());
        }
        let Some(img) = &sheet else { continue };
        if x + w > img.width() || y + h > img.height() || w < 8 || h < 8 {
            continue;
        }
        let crop = image::imageops::crop_imm(img, x, y, w, h).to_image();
        measured.push((n, measure(&crop)));
    }
    choose(&measured)
}

/// Background: measures new trickplay sets, drops old picture addresses.
pub async fn run_worker(state: SharedState) {
    tokio::time::sleep(Duration::from_secs(20)).await;
    loop {
        let mut idle = true;
        if let Some(pool) = state.pool() {
            let _ = edb::purge_tokens(&pool).await;
            match edb::scan_todo(&pool, 6).await {
                Ok(todo) => {
                    for t in todo {
                        idle = false;
                        let item = t.clone();
                        let frames = tokio::task::spawn_blocking(move || scan_item(&item)).await.unwrap_or_default();
                        if let Err(error) = edb::save_frames(&pool, t.item_id, t.generated_at, &frames).await {
                            tracing::warn!(%error, "Lisie Oko: saving frames failed");
                        }
                    }
                }
                Err(error) => tracing::debug!(%error, "Lisie Oko: frame scan skipped"),
            }
        }
        tokio::time::sleep(Duration::from_secs(if idle { 300 } else { 2 })).await;
    }
}

/// The picture of a round: the thumbnail cropped to the zoom step, scaled
/// smoothly to 800 px wide, as JPEG without metadata.
pub fn render(sheet: &DynamicImage, rect: (u32, u32, u32, u32), area: f64, focus: (f64, f64), jitter: (f64, f64)) -> Option<Vec<u8>> {
    let (x, y, w, h) = rect;
    if x + w > sheet.width() || y + h > sheet.height() || w < 4 || h < 4 {
        return None;
    }
    let tile = sheet.crop_imm(x, y, w, h);
    let (cx, cy, cw, ch) = crop_window(area, focus, jitter);
    let px = (cx * f64::from(w)).round() as u32;
    let py = (cy * f64::from(h)).round() as u32;
    let pw = ((cw * f64::from(w)).round() as u32).clamp(2, w - px.min(w - 2));
    let ph = ((ch * f64::from(h)).round() as u32).clamp(2, h - py.min(h - 2));
    let part = tile.crop_imm(px.min(w - 2), py.min(h - 2), pw, ph);
    let out_w = 800u32;
    let out_h = (f64::from(out_w) * f64::from(ph) / f64::from(pw)).round().max(2.0) as u32;
    let scaled = part.resize_exact(out_w, out_h, image::imageops::FilterType::CatmullRom).to_rgb8();
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85);
    encoder.encode_image(&scaled).ok()?;
    Some(bytes)
}

// --- Sessions -------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoundState {
    pub item_id: Uuid,
    pub thumb: i32,
    pub difficulty: String,
    pub focus: (f64, f64),
    pub jitter: (f64, f64),
    pub zoom: usize,
    pub attempts: i64,
    pub wrong: Vec<String>,
    pub done: bool,
    pub started_ms: i64,
    pub hit: Hit,
    pub points: i64,
    pub skipped: bool,
    pub timed_out: bool,
    pub response_ms: i64,
    /// The daily frame was replaced (the account cannot see the original).
    #[serde(default)]
    pub substituted: bool,
    /// Faza 39: the six-title list was asked for (fewer points, one try).
    #[serde(default)]
    pub choices: Option<Vec<EyeChoice>>,
}

/// Faza 39: one title of the list a TV remote picks from (no typing).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EyeChoice {
    /// `movie` or `series` (as a suggestion: send it back with `guess`).
    pub kind: String,
    pub id: Uuid,
    pub title: String,
    pub year: Option<i32>,
    pub poster_url: String,
}

fn choice_of(a: &edb::Answer) -> EyeChoice {
    EyeChoice {
        kind: if a.series_id.is_some() { "series".into() } else { "movie".into() },
        id: a.series_id.unwrap_or(a.item_id),
        title: a.title.clone(),
        year: a.year,
        poster_url: format!("/api/media/{}/poster", a.poster_item),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionState {
    pub mode: String,
    pub rounds: Vec<RoundState>,
    pub current: usize,
    /// `None`: endless training.
    pub total: Option<usize>,
    pub score: i64,
    pub combo: i64,
    pub best_combo: i64,
    pub correct: i64,
    pub excluded: Vec<Uuid>,
    pub finished: bool,
    pub time_limit: Option<i64>,
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

async fn scope_for(pool: &lisek_db::PgPool, auth: &AuthUser, cfg: &EyeConfig) -> Result<edb::Scope, GamesError> {
    let settings = load_settings(pool, auth.user.id).await?;
    let mut excluded: Vec<Uuid> = cfg.excluded_libraries.iter().filter_map(|s| s.parse().ok()).collect();
    excluded.extend(settings.eye_excluded_libraries.iter().copied());
    excluded.sort_unstable();
    excluded.dedup();
    Ok(edb::Scope { access: auth.access.clone(), excluded })
}

fn new_round(f: edb::PoolFrame, difficulty: &str, rng: &mut Rng, substituted: bool) -> RoundState {
    let jitter = |r: &mut Rng| (r.below(2001) as f64 - 1000.0) / 1000.0;
    RoundState {
        item_id: f.item_id,
        thumb: f.thumb,
        difficulty: difficulty.to_owned(),
        focus: (f64::from(f.focus_x), f64::from(f.focus_y)),
        jitter: (jitter(rng), jitter(rng)),
        zoom: 0,
        attempts: 0,
        wrong: Vec::new(),
        done: false,
        started_ms: 0,
        hit: Hit::default(),
        points: 0,
        skipped: false,
        timed_out: false,
        response_ms: 0,
        substituted,
        choices: None,
    }
}

/// The day's set, drawn once with the day's seed from every usable frame
/// outside the excluded libraries.
async fn daily_set(pool: &lisek_db::PgPool, day: chrono::NaiveDate, cfg: &EyeConfig) -> Result<Vec<edb::DailyRound>, GamesError> {
    let existing = edb::daily(pool, day).await?;
    if !existing.is_empty() {
        return Ok(existing);
    }
    let excluded: Vec<Uuid> = cfg.excluded_libraries.iter().filter_map(|s| s.parse().ok()).collect();
    let all = edb::global_pool(pool, &excluded).await?;
    let plan = cfg.daily_plan();
    let mut titles: Vec<(Uuid, Option<Uuid>, Vec<i32>)> = Vec::new();
    for (item, thumb, series) in all {
        match titles.last_mut() {
            Some(last) if last.0 == item => last.2.push(thumb),
            _ => titles.push((item, series, vec![thumb])),
        }
    }
    if titles.len() < plan.len() {
        return Ok(Vec::new());
    }
    let seed = (day.signed_duration_since(chrono::NaiveDate::from_ymd_opt(2000, 1, 1).unwrap_or_default()).num_days() as u32).wrapping_mul(2_654_435_761) ^ 0x4c15_e0c0;
    let mut rng = Rng::new(seed);
    let mut picked: Vec<(Uuid, i32, String)> = Vec::new();
    let mut used_series: Vec<Uuid> = Vec::new();
    let mut tries = 0;
    while picked.len() < plan.len() && tries < 10_000 {
        tries += 1;
        let (item, series, thumbs) = &titles[rng.below(titles.len() as u32) as usize];
        if picked.iter().any(|p| p.0 == *item) || series.is_some_and(|s| used_series.contains(&s)) {
            continue;
        }
        if let Some(s) = series {
            used_series.push(*s);
        }
        let thumb = thumbs[rng.below(thumbs.len() as u32) as usize];
        picked.push((*item, thumb, plan[picked.len()].clone()));
    }
    edb::save_daily(pool, day, &picked).await?;
    Ok(edb::daily(pool, day).await?)
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct RevealedAnswer {
    pub kind: String,
    pub title: String,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub episode_title: Option<String>,
    pub genres: Vec<String>,
    pub poster_url: String,
    /// The item, for "Zobacz na Lisku" (the account may see it: the frame came from its scope).
    pub item_id: Uuid,
    pub series_id: Option<Uuid>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct RoundView {
    pub index: usize,
    pub difficulty: String,
    /// `title`, `season` or `episode` (what a series answer needs).
    pub series_mode: String,
    pub frame_url: String,
    pub zoom: usize,
    pub zoom_steps: usize,
    pub attempts_left: i64,
    pub done: bool,
    pub correct: Option<bool>,
    pub hit: Option<Hit>,
    pub points: i64,
    pub wrong: Vec<String>,
    pub answer: Option<RevealedAnswer>,
    pub substituted: bool,
    /// The six-title list, once asked for (Faza 39).
    pub choices: Option<Vec<EyeChoice>>,
    /// The answer came too late (timed mode).
    pub timed_out: bool,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct SessionView {
    pub token: String,
    pub mode: String,
    pub total: Option<usize>,
    pub score: i64,
    pub combo: i64,
    pub correct: i64,
    pub finished: bool,
    pub time_limit: Option<i64>,
    pub round: Option<RoundView>,
    /// Per finished round: `true` hit, `false` miss (the spoiler-free summary).
    pub results: Vec<bool>,
    /// After the end: record, rank, new achievements.
    pub summary: Option<crate::games::RunFinishResponse>,
}

async fn round_view(pool: &lisek_db::PgPool, run: &db::Run, token: &str, st: &SessionState, cfg: &EyeConfig) -> Result<Option<RoundView>, GamesError> {
    let Some(r) = st.rounds.get(st.current) else { return Ok(None) };
    let level = cfg.level(&r.difficulty).cloned().unwrap_or_default();
    let steps = zoom_steps(level.area);
    let frame_token = new_token();
    edb::add_frame_token(pool, &token_hash(&frame_token), run.id, st.current as i32, r.zoom.min(steps.len() - 1) as i32).await?;
    let answer = if r.done {
        edb::answer(pool, r.item_id).await?.map(|a| RevealedAnswer {
            kind: if a.series_id.is_some() { "series".into() } else { "movie".into() },
            genres: serde_json::from_value(a.genres.clone()).unwrap_or_default(),
            poster_url: format!("/api/media/{}/poster", a.poster_item),
            title: a.title,
            year: a.year,
            season: a.season,
            episode: a.episode,
            episode_title: a.episode_title,
            item_id: a.item_id,
            series_id: a.series_id,
        })
    } else {
        None
    };
    let _ = token;
    Ok(Some(RoundView {
        index: st.current,
        difficulty: r.difficulty.clone(),
        series_mode: level.series_mode.clone(),
        frame_url: format!("/api/games/lisie-oko/frame/{frame_token}"),
        zoom: r.zoom,
        zoom_steps: steps.len(),
        attempts_left: (cfg.max_attempts - r.attempts).max(0),
        done: r.done,
        correct: r.done.then_some(r.hit.title),
        hit: r.done.then_some(r.hit),
        points: r.points,
        wrong: r.wrong.clone(),
        answer,
        substituted: r.substituted,
        choices: r.choices.clone(),
        timed_out: r.timed_out,
    }))
}

async fn view(pool: &lisek_db::PgPool, run: &db::Run, token: &str, st: &SessionState, cfg: &EyeConfig, summary: Option<crate::games::RunFinishResponse>) -> Result<SessionView, GamesError> {
    Ok(SessionView {
        token: token.to_owned(),
        mode: st.mode.clone(),
        total: st.total,
        score: st.score,
        combo: st.combo,
        correct: st.correct,
        finished: st.finished,
        time_limit: st.time_limit,
        round: if st.finished { None } else { round_view(pool, run, token, st, cfg).await? },
        results: st.rounds.iter().filter(|r| r.done).map(|r| r.hit.title).collect(),
        summary,
    })
}

fn state_of(run: &db::Run) -> Result<SessionState, GamesError> {
    run.state.clone().and_then(|v| serde_json::from_value(v).ok()).ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))
}

async fn load(pool: &lisek_db::PgPool, auth: &AuthUser, token: &str) -> Result<(db::Run, SessionState), GamesError> {
    let run = db::run_by_token(pool, &token_hash(token)).await?.filter(|r| r.user_id == auth.user.id && r.game_key == GAME);
    let run = run.ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
    let st = state_of(&run)?;
    Ok((run, st))
}

async fn config(pool: &lisek_db::PgPool) -> Result<EyeConfig, GamesError> {
    let game = enabled_game(pool, GAME).await?;
    Ok(eye_config(&game.settings))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PoolResponse {
    /// Titles ready for the account (after exclusions).
    pub movies: i64,
    pub series: i64,
    pub libraries: Vec<PoolLibrary>,
    pub daily_count: usize,
    /// `none`, `open` (started, can be resumed) or `finished`.
    pub daily: String,
    pub daily_token: Option<String>,
    pub levels: Value,
    pub max_attempts: i64,
    pub timed_seconds: i64,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PoolLibrary {
    #[serde(flatten)]
    pub coverage: edb::LibraryCoverage,
    /// Excluded by the administrator (cannot be chosen) or by the player.
    pub excluded_by_admin: bool,
    pub excluded_by_player: bool,
}

/// What the player can play: titles ready per library, today's set.
#[utoipa::path(get, path = "/api/games/lisie-oko/pool", tag = "games", responses((status = 200, body = PoolResponse)), security(("lisek_auth" = [])))]
pub async fn pool_info(auth: AuthUser, State(state): State<SharedState>) -> Result<Json<PoolResponse>, GamesError> {
    let pool = pool(&state)?;
    let cfg = config(&pool).await?;
    let settings = load_settings(&pool, auth.user.id).await?;
    let scope = edb::Scope { access: auth.access.clone(), excluded: Vec::new() };
    let coverage = edb::coverage(&pool, Some(&scope)).await?;
    let admin_excluded: Vec<Uuid> = cfg.excluded_libraries.iter().filter_map(|s| s.parse().ok()).collect();
    let libraries: Vec<PoolLibrary> = coverage
        .into_iter()
        .map(|c| PoolLibrary {
            excluded_by_admin: admin_excluded.contains(&c.library_id),
            excluded_by_player: settings.eye_excluded_libraries.contains(&c.library_id),
            coverage: c,
        })
        .collect();
    let counted = libraries.iter().filter(|l| !l.excluded_by_admin && !l.excluded_by_player);
    let (movies, series) = counted.fold((0, 0), |(m, s), l| (m + l.coverage.movies, s + l.coverage.series));
    let tz = crate::analytics::timezone(&pool).await;
    let today = lisek_db::analytics::settings::today(&pool, &tz).await?;
    let daily = db::daily_run(&pool, auth.user.id, today).await?;
    let (status, daily_token) = match &daily {
        None => ("none", None),
        Some(r) if r.status == "open" => ("open", None),
        Some(_) => ("finished", None),
    };
    Ok(Json(PoolResponse {
        movies,
        series,
        libraries,
        daily_count: cfg.daily_plan().len(),
        daily: status.into(),
        daily_token,
        levels: json!({"easy": cfg.easy, "medium": cfg.medium, "hard": cfg.hard, "very_hard": cfg.very_hard}),
        max_attempts: cfg.max_attempts,
        timed_seconds: cfg.timed_seconds,
    }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct EyeStartRequest {
    /// `daily`, `training` or `timed`.
    pub mode: String,
    pub difficulty: Option<String>,
    /// 5, 10, 20, or 0 for endless (training).
    pub rounds: Option<usize>,
}

/// Starts (or resumes) a game: the daily set, training or the timed challenge.
#[utoipa::path(post, path = "/api/games/lisie-oko/start", tag = "games", request_body = EyeStartRequest, responses((status = 200, body = SessionView), (status = 409), (status = 422)), security(("lisek_auth" = [])))]
pub async fn start(auth: AuthUser, State(state): State<SharedState>, Json(req): Json<EyeStartRequest>) -> Result<Json<SessionView>, GamesError> {
    let pool = pool(&state)?;
    let game = enabled_game(&pool, GAME).await?;
    let cfg = eye_config(&game.settings);
    let scope = scope_for(&pool, &auth, &cfg).await?;
    let mut rng = Rng::new(random_seed());
    let token = new_token();
    let (difficulty, day, rounds, total, time_limit) = match req.mode.as_str() {
        "daily" => {
            let tz = crate::analytics::timezone(&pool).await;
            let today = lisek_db::analytics::settings::today(&pool, &tz).await?;
            if let Some(run) = db::daily_run(&pool, auth.user.id, today).await? {
                if run.status != "open" {
                    return Err(err(StatusCode::CONFLICT, "daily_done"));
                }
                // Resume: a new address for the same game.
                sqlx_rotate(&pool, run.id, &token).await?;
                let st = state_of(&run)?;
                return Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?));
            }
            let set = daily_set(&pool, today, &cfg).await?;
            if set.is_empty() {
                return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "pool_too_small"));
            }
            let mut rounds = Vec::new();
            let mut used: Vec<Uuid> = set.iter().map(|d| d.item_id).collect();
            for d in &set {
                let own = edb::frame(&pool, d.item_id, d.thumb).await?;
                match own {
                    Some(f) if edb::frame_visible(&pool, &scope, d.item_id).await? => rounds.push(new_round(f, &d.difficulty, &mut rng, false)),
                    _ => {
                        let sub = edb::random_frame(&pool, &scope, &used, &[]).await?.ok_or(err(StatusCode::UNPROCESSABLE_ENTITY, "pool_too_small"))?;
                        used.push(sub.item_id);
                        rounds.push(new_round(sub, &d.difficulty, &mut rng, true));
                    }
                }
            }
            let total = rounds.len();
            ("daily".to_owned(), Some(today), rounds, Some(total), None)
        }
        "training" | "timed" => {
            let difficulty = req.difficulty.clone().filter(|d| lisek_games::eye::DIFFICULTIES.contains(&d.as_str())).unwrap_or_else(|| "medium".into());
            let total = match req.rounds.unwrap_or(10) {
                0 if req.mode == "training" => None,
                n => Some(n.clamp(1, 50)),
            };
            let first = edb::random_frame(&pool, &scope, &[], &[]).await?.ok_or(err(StatusCode::UNPROCESSABLE_ENTITY, "pool_too_small"))?;
            let limit = (req.mode == "timed").then_some(cfg.timed_seconds);
            (difficulty.clone(), None, vec![new_round(first, &difficulty, &mut rng, false)], total, limit)
        }
        _ => return Err(err(StatusCode::BAD_REQUEST, "invalid_difficulty")),
    };
    may_start(&pool, &game, auth.user.id).await?;
    let mut st = SessionState {
        mode: req.mode.clone(),
        rounds,
        current: 0,
        total,
        score: 0,
        combo: 0,
        best_combo: 0,
        correct: 0,
        excluded: scope.excluded.clone(),
        finished: false,
        time_limit,
    };
    st.rounds[0].started_ms = now_ms();
    let created = db::create_run(
        &pool,
        &db::NewRun {
            token_hash: &token_hash(&token),
            user_id: auth.user.id,
            game: GAME,
            difficulty: &difficulty,
            mode: &req.mode,
            seed: 0,
            params: json!({}),
            state: Some(serde_json::to_value(&st).unwrap_or(Value::Null)),
            day,
        },
    )
    .await;
    let run_id = match created {
        Ok(id) => id,
        // Two tabs started the daily set at once: the other one won.
        Err(_) if day.is_some() => return Err(err(StatusCode::CONFLICT, "daily_done")),
        Err(e) => return Err(e.into()),
    };
    let run = db::run_by_token(&pool, &token_hash(&token)).await?.filter(|r| r.id == run_id).ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
    Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?))
}

/// A resumed daily game gets a new address (the old one is forgotten).
async fn sqlx_rotate(pool: &lisek_db::PgPool, run_id: Uuid, token: &str) -> Result<(), GamesError> {
    lisek_db::games::rotate_token(pool, run_id, &token_hash(token)).await?;
    Ok(())
}

#[utoipa::path(get, path = "/api/games/lisie-oko/sessions/{token}", tag = "games", params(("token" = String, Path)), responses((status = 200, body = SessionView), (status = 404)), security(("lisek_auth" = [])))]
pub async fn session(auth: AuthUser, State(state): State<SharedState>, Path(token): Path<String>) -> Result<Json<SessionView>, GamesError> {
    let pool = pool(&state)?;
    let cfg = config(&pool).await?;
    let (run, st) = load(&pool, &auth, &token).await?;
    Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?))
}

/// One more zoom step (a wider part of the frame); costs points.
#[utoipa::path(post, path = "/api/games/lisie-oko/sessions/{token}/zoom", tag = "games", params(("token" = String, Path)), responses((status = 200, body = SessionView), (status = 409)), security(("lisek_auth" = [])))]
pub async fn zoom(auth: AuthUser, State(state): State<SharedState>, Path(token): Path<String>) -> Result<Json<SessionView>, GamesError> {
    let pool = pool(&state)?;
    let cfg = config(&pool).await?;
    let (run, mut st) = load(&pool, &auth, &token).await?;
    let r = st.rounds.get_mut(st.current).filter(|r| !r.done && !st.finished).ok_or(err(StatusCode::CONFLICT, "round_finished"))?;
    let steps = zoom_steps(cfg.level(&r.difficulty).map_or(1.0, |l| l.area)).len();
    if r.zoom + 1 >= steps {
        return Err(err(StatusCode::CONFLICT, "no_more_zoom"));
    }
    r.zoom += 1;
    db::save_state(&pool, run.id, &serde_json::to_value(&st).unwrap_or(Value::Null)).await?;
    Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct GuessRequest {
    /// `movie`, `series` or `concert` (from a suggestion).
    pub kind: String,
    pub id: Uuid,
    pub season: Option<i32>,
    pub episode: Option<i32>,
}

async fn finish_round(pool: &lisek_db::PgPool, auth: &AuthUser, run: &db::Run, st: &mut SessionState, cfg: &EyeConfig, answer: &edb::Answer) -> Result<(), GamesError> {
    let i = st.current;
    let r = &mut st.rounds[i];
    r.done = true;
    r.response_ms = (now_ms() - r.started_ms).max(0);
    if r.hit.title {
        st.correct += 1;
    }
    st.score += r.points;
    edb::add_guess(
        pool,
        &edb::NewGuess {
            run_id: run.id,
            user_id: auth.user.id,
            round: i as i32,
            answer,
            difficulty: &r.difficulty,
            correct: r.hit.title,
            season_ok: r.hit.season,
            episode_ok: r.hit.episode,
            attempts: r.attempts as i32,
            zooms: r.zoom as i32,
            skipped: r.skipped,
            response_ms: r.response_ms.min(i64::from(i32::MAX)) as i32,
            points: r.points as i32,
            wrong: &r.wrong,
            choices: r.choices.is_some(),
        },
    )
    .await?;
    let _ = cfg;
    Ok(())
}

/// An answer for the current frame (checked by id on the server).
#[utoipa::path(post, path = "/api/games/lisie-oko/sessions/{token}/guess", tag = "games", params(("token" = String, Path)), request_body = GuessRequest, responses((status = 200, body = SessionView), (status = 404), (status = 409), (status = 429)), security(("lisek_auth" = [])))]
pub async fn guess(auth: AuthUser, State(state): State<SharedState>, Path(token): Path<String>, Json(req): Json<GuessRequest>) -> Result<Json<SessionView>, GamesError> {
    let pool = pool(&state)?;
    let cfg = config(&pool).await?;
    let (run, mut st) = load(&pool, &auth, &token).await?;
    if st.finished || st.rounds.get(st.current).is_none_or(|r| r.done) {
        return Err(err(StatusCode::CONFLICT, "round_finished"));
    }
    let scope = edb::Scope { access: auth.access.clone(), excluded: st.excluded.clone() };
    let picked = edb::picked(&pool, &scope, &req.kind, req.id).await?.ok_or(err(StatusCode::NOT_FOUND, "invalid_guess"))?;
    let answer = edb::answer(&pool, st.rounds[st.current].item_id).await?.ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
    let i = st.current;
    let level = cfg.level(&st.rounds[i].difficulty).cloned().unwrap_or_default();
    let is_series = answer.series_id.is_some();
    let title_ok = if is_series {
        picked.series_id.is_some() && (picked.series_id == answer.series_id || picked.folded == answer.folded)
    } else {
        picked.series_id.is_none()
            && picked.folded == answer.folded
            && (picked.year == answer.year || (!level.full_identification && (picked.year.is_none() || answer.year.is_none())))
    };
    let season_ok = !is_series || req.season.is_some_and(|s| Some(s) == answer.season);
    let episode_ok = !is_series || (season_ok && req.episode.is_some_and(|e| Some(e) == answer.episode));
    let seconds = (now_ms() - st.rounds[i].started_ms) as f64 / 1000.0;
    let timed_out = st.time_limit.is_some_and(|l| seconds > l as f64 + 2.0);
    let r = &mut st.rounds[i];
    r.attempts += 1;
    if title_ok && !timed_out {
        r.hit = Hit { title: true, season: season_ok, episode: episode_ok };
        st.combo += 1;
        st.best_combo = st.best_combo.max(st.combo);
        r.points = score(&cfg, &level, Answered { is_series, hit: r.hit, zooms: r.zoom as i64, wrong: r.attempts - 1, seconds, combo: st.combo - 1 });
        if r.choices.is_some() {
            r.points = r.points * (100 - cfg.choices_penalty_percent) / 100;
        }
    } else {
        // Faza 40: titles only (metadata); "out of time" is a flag, worded by the app.
        if !timed_out {
            r.wrong.push(picked.title.clone());
        }
        r.timed_out = timed_out;
        if r.attempts < cfg.max_attempts && !timed_out && r.choices.is_none() {
            db::save_state(&pool, run.id, &serde_json::to_value(&st).unwrap_or(Value::Null)).await?;
            return Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?));
        }
        st.combo = 0;
    }
    finish_round(&pool, &auth, &run, &mut st, &cfg, &answer).await?;
    db::save_state(&pool, run.id, &serde_json::to_value(&st).unwrap_or(Value::Null)).await?;
    Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?))
}

/// Faza 39: six titles to pick from (the right one among them, shuffled),
/// for a TV remote where typing is a chore. The round then gives fewer
/// points (`choices_penalty_percent`) and one try. Asking again returns the
/// same list.
#[utoipa::path(post, path = "/api/games/lisie-oko/sessions/{token}/choices", tag = "games", params(("token" = String, Path)), responses((status = 200, body = SessionView), (status = 409)), security(("lisek_auth" = [])))]
pub async fn choices(auth: AuthUser, State(state): State<SharedState>, Path(token): Path<String>) -> Result<Json<SessionView>, GamesError> {
    let pool = pool(&state)?;
    let cfg = config(&pool).await?;
    let (run, mut st) = load(&pool, &auth, &token).await?;
    if st.finished || st.rounds.get(st.current).is_none_or(|r| r.done) {
        return Err(err(StatusCode::CONFLICT, "round_finished"));
    }
    let i = st.current;
    if st.rounds[i].choices.is_none() {
        let right = edb::answer(&pool, st.rounds[i].item_id).await?.ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
        let scope = edb::Scope { access: auth.access.clone(), excluded: st.excluded.clone() };
        let mut used = vec![right.item_id];
        let mut series_used: Vec<Uuid> = right.series_id.into_iter().collect();
        let mut list = vec![choice_of(&right)];
        for _ in 0..12 {
            if list.len() >= 6 {
                break;
            }
            let Some(f) = edb::random_frame(&pool, &scope, &used, &series_used).await? else { break };
            used.push(f.item_id);
            let Some(a) = edb::answer(&pool, f.item_id).await? else { continue };
            if let Some(s) = a.series_id {
                series_used.push(s);
            }
            if list.iter().any(|c| c.title == a.title && c.year == a.year) {
                continue;
            }
            list.push(choice_of(&a));
        }
        let mut rng = Rng::new(random_seed());
        for k in (1..list.len()).rev() {
            list.swap(k, rng.below(k as u32 + 1) as usize);
        }
        st.rounds[i].choices = Some(list);
        db::save_state(&pool, run.id, &serde_json::to_value(&st).unwrap_or(Value::Null)).await?;
    }
    Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?))
}

/// Gives up on the current frame (the answer is revealed).
#[utoipa::path(post, path = "/api/games/lisie-oko/sessions/{token}/skip", tag = "games", params(("token" = String, Path)), responses((status = 200, body = SessionView)), security(("lisek_auth" = [])))]
pub async fn skip(auth: AuthUser, State(state): State<SharedState>, Path(token): Path<String>) -> Result<Json<SessionView>, GamesError> {
    let pool = pool(&state)?;
    let cfg = config(&pool).await?;
    let (run, mut st) = load(&pool, &auth, &token).await?;
    if st.finished || st.rounds.get(st.current).is_none_or(|r| r.done) {
        return Err(err(StatusCode::CONFLICT, "round_finished"));
    }
    let answer = edb::answer(&pool, st.rounds[st.current].item_id).await?.ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
    let i = st.current;
    st.rounds[i].skipped = true;
    st.combo = 0;
    finish_round(&pool, &auth, &run, &mut st, &cfg, &answer).await?;
    db::save_state(&pool, run.id, &serde_json::to_value(&st).unwrap_or(Value::Null)).await?;
    Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?))
}

/// Next frame, or the end of the game (the score is saved).
#[utoipa::path(post, path = "/api/games/lisie-oko/sessions/{token}/next", tag = "games", params(("token" = String, Path)), responses((status = 200, body = SessionView)), security(("lisek_auth" = [])))]
pub async fn next(auth: AuthUser, State(state): State<SharedState>, Path(token): Path<String>) -> Result<Json<SessionView>, GamesError> {
    advance(auth, state, token, false).await
}

/// Ends the game now (endless training), saving the score.
#[utoipa::path(post, path = "/api/games/lisie-oko/sessions/{token}/end", tag = "games", params(("token" = String, Path)), responses((status = 200, body = SessionView)), security(("lisek_auth" = [])))]
pub async fn end(auth: AuthUser, State(state): State<SharedState>, Path(token): Path<String>) -> Result<Json<SessionView>, GamesError> {
    advance(auth, state, token, true).await
}

async fn advance(auth: AuthUser, state: SharedState, token: String, stop: bool) -> Result<Json<SessionView>, GamesError> {
    let pool = pool(&state)?;
    let cfg = config(&pool).await?;
    let (run, mut st) = load(&pool, &auth, &token).await?;
    if st.finished {
        return Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?));
    }
    let current_done = st.rounds.get(st.current).is_some_and(|r| r.done);
    if !current_done && !stop {
        return Err(err(StatusCode::CONFLICT, "round_finished"));
    }
    let more = !stop && st.total.is_none_or(|t| st.current + 1 < t);
    if more {
        if st.current + 1 >= st.rounds.len() {
            let scope = edb::Scope { access: auth.access.clone(), excluded: st.excluded.clone() };
            let used: Vec<Uuid> = st.rounds.iter().map(|r| r.item_id).collect();
            let mut series_used = Vec::new();
            for id in &used {
                if let Some(a) = edb::answer(&pool, *id).await?
                    && let Some(s) = a.series_id
                {
                    series_used.push(s);
                }
            }
            let mut rng = Rng::new(random_seed());
            let frame = match edb::random_frame(&pool, &scope, &used, &series_used).await? {
                Some(f) => Some(f),
                // Fewer titles than rounds: titles may come back (another frame).
                None => edb::random_frame(&pool, &scope, &[], &[]).await?,
            };
            match frame {
                Some(f) => {
                    let difficulty = run.difficulty.clone();
                    st.rounds.push(new_round(f, &difficulty, &mut rng, false));
                }
                None => return finish_session(&pool, &auth, &run, &token, st, &cfg).await,
            }
        }
        st.current += 1;
        st.rounds[st.current].started_ms = now_ms();
        db::save_state(&pool, run.id, &serde_json::to_value(&st).unwrap_or(Value::Null)).await?;
        return Ok(Json(view(&pool, &run, &token, &st, &cfg, None).await?));
    }
    // An unanswered frame at "end" does not count.
    if !current_done && st.rounds.len() == st.current + 1 {
        st.rounds.pop();
    }
    finish_session(&pool, &auth, &run, &token, st, &cfg).await
}

async fn finish_session(pool: &lisek_db::PgPool, auth: &AuthUser, run: &db::Run, token: &str, mut st: SessionState, cfg: &EyeConfig) -> Result<Json<SessionView>, GamesError> {
    st.finished = true;
    db::save_state(pool, run.id, &serde_json::to_value(&st).unwrap_or(Value::Null)).await?;
    if !db::close_run(pool, run.id, "finished", None).await? {
        return Ok(Json(view(pool, run, token, &st, cfg, None).await?));
    }
    let played: Vec<&RoundState> = st.rounds.iter().filter(|r| r.done).collect();
    // Plausibility: never more than the frames could give.
    let ceiling: i64 = played.iter().map(|r| cfg.level(&r.difficulty).map_or(0, |l| max_points(cfg, l))).sum();
    let total = st.score.min(ceiling).clamp(0, 100_000) as i32;
    let duration: i64 = played.iter().map(|r| r.response_ms).sum();
    let meta = json!({
        "correct": st.correct,
        "total": played.len(),
        "best_combo": st.best_combo,
        "results": played.iter().map(|r| r.hit.title).collect::<Vec<_>>(),
    });
    let summary = save_and_award(pool, auth, run, total, duration.min(i64::from(i32::MAX)) as i32, meta, true).await?;
    Ok(Json(view(pool, run, token, &st, cfg, Some(summary)).await?))
}

/// The picture of a round: cropped on the server, under a random address.
#[utoipa::path(get, path = "/api/games/lisie-oko/frame/{token}", tag = "games", params(("token" = String, Path)), responses((status = 200, description = "JPEG"), (status = 404)), security(("lisek_auth" = [])))]
pub async fn frame(auth: AuthUser, State(state): State<SharedState>, Path(token): Path<String>) -> Result<Response, GamesError> {
    let pool = pool(&state)?;
    let cfg = config(&pool).await?;
    let (run_id, round, step) = edb::frame_token(&pool, &token_hash(&token), auth.user.id).await?.ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
    let run = lisek_db::games::run_by_id(&pool, run_id).await?.ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
    let st = state_of(&run)?;
    let r = st.rounds.get(round as usize).ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
    let g = edb::geometry(&pool, r.item_id).await?.ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
    let level = cfg.level(&r.difficulty).cloned().unwrap_or_default();
    let steps = zoom_steps(level.area);
    // A finished round may show the whole frame; an open one only its step.
    let area = if r.done { 1.0 } else { steps[(step as usize).min(r.zoom).min(steps.len() - 1)] };
    let (sheet, x, y, w, h) = tile(r.thumb, &g);
    let path = lisek_playback::trickplay::item_dir(&trickplay_root(), &r.item_id.to_string()).join(lisek_playback::trickplay::sheet_name(sheet));
    let (focus, jitter) = (r.focus, r.jitter);
    let bytes = tokio::task::spawn_blocking(move || {
        let data = std::fs::read(path).ok()?;
        let img = image::load_from_memory(&data).ok()?;
        render(&img, (x, y, w, h), area, focus, jitter)
    })
    .await
    .ok()
    .flatten()
    .ok_or(err(StatusCode::NOT_FOUND, "session_not_found"))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], bytes).into_response())
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct SuggestQuery {
    pub q: String,
    /// The game (its libraries); without it, the player's settings.
    pub token: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct SuggestionEntry {
    #[serde(flatten)]
    pub s: edb::Suggestion,
    pub poster_url: String,
}

fn limited(state: &SharedState, key: String, max: u32) -> Result<(), GamesError> {
    let keys = [(key, max)];
    state.auth_failures.check(&keys).map_err(|_| err(StatusCode::TOO_MANY_REQUESTS, "rate_limited"))?;
    state.auth_failures.record_failure(&keys);
    Ok(())
}

/// Titles for the answer box: only from the libraries the game uses.
#[utoipa::path(get, path = "/api/games/lisie-oko/suggest", tag = "games", params(SuggestQuery), responses((status = 200, body = Vec<SuggestionEntry>), (status = 429)), security(("lisek_auth" = [])))]
pub async fn suggest(auth: AuthUser, State(state): State<SharedState>, Query(q): Query<SuggestQuery>) -> Result<Json<Vec<SuggestionEntry>>, GamesError> {
    limited(&state, format!("eye-suggest:{}", auth.user.id), 600)?;
    let pool = pool(&state)?;
    let cfg = config(&pool).await?;
    let text: String = q.q.chars().take(64).collect();
    if text.trim().chars().count() < 2 {
        return Ok(Json(Vec::new()));
    }
    let scope = match &q.token {
        Some(t) => {
            let (_, st) = load(&pool, &auth, t).await?;
            edb::Scope { access: auth.access.clone(), excluded: st.excluded }
        }
        None => scope_for(&pool, &auth, &cfg).await?,
    };
    let rows = edb::suggest(&pool, &scope, text.trim(), cfg.suggest_concerts, 8).await?;
    Ok(Json(rows.into_iter().map(|s| SuggestionEntry { poster_url: format!("/api/media/{}/poster", s.poster_item), s }).collect()))
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct SeasonsQuery {
    pub token: String,
}

/// Seasons and episodes of a chosen series (for the season / episode pickers).
#[utoipa::path(get, path = "/api/games/lisie-oko/series/{series_id}/seasons", tag = "games", params(("series_id" = Uuid, Path), SeasonsQuery), responses((status = 200, body = Vec<edb::SeasonEpisodes>)), security(("lisek_auth" = [])))]
pub async fn seasons(auth: AuthUser, State(state): State<SharedState>, Path(series_id): Path<Uuid>, Query(q): Query<SeasonsQuery>) -> Result<Json<Vec<edb::SeasonEpisodes>>, GamesError> {
    limited(&state, format!("eye-seasons:{}", auth.user.id), 300)?;
    let pool = pool(&state)?;
    let (_, st) = load(&pool, &auth, &q.token).await?;
    let scope = edb::Scope { access: auth.access.clone(), excluded: st.excluded };
    Ok(Json(edb::seasons(&pool, &scope, series_id).await?))
}

// --- Administrator --------------------------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct CoverageResponse {
    pub libraries: Vec<edb::LibraryCoverage>,
    pub movies: i64,
    pub series: i64,
    pub frames: i64,
}

/// "Do gry gotowe": titles with usable frames per library.
#[utoipa::path(get, path = "/api/admin/games/lisie-oko/coverage", tag = "admin", responses((status = 200, body = CoverageResponse)), security(("lisek_auth" = [])))]
pub async fn coverage(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<CoverageResponse>, GamesError> {
    let pool = pool(&state)?;
    let libraries = edb::coverage(&pool, None).await?;
    let (movies, series, frames) = libraries.iter().fold((0, 0, 0), |a, l| (a.0 + l.movies, a.1 + l.series, a.2 + l.frames));
    Ok(Json(CoverageResponse { libraries, movies, series, frames }))
}

/// Measures every frame again (after changing the rules or restoring files).
#[utoipa::path(post, path = "/api/admin/games/lisie-oko/rescan", tag = "admin", responses((status = 202)), security(("lisek_auth" = [])))]
pub async fn rescan(admin: AdminUser, State(state): State<SharedState>) -> Result<StatusCode, GamesError> {
    let pool = pool(&state)?;
    edb::reset_scans(&pool).await?;
    db::log(&pool, Some(admin.0.user.id), "eye_rescan", &json!({})).await?;
    Ok(StatusCode::ACCEPTED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Luma, Rgb, RgbImage};

    fn geometry() -> edb::TrickplayGeometry {
        edb::TrickplayGeometry { interval_seconds: 10, tile_width: 320, tile_height: 180, grid_columns: 10, grid_rows: 10, sheet_count: 3 }
    }

    #[test]
    fn tiles_follow_the_sheet_layout() {
        assert_eq!(tile(0, &geometry()), (0, 0, 0, 320, 180));
        assert_eq!(tile(13, &geometry()), (0, 960, 180, 320, 180));
        assert_eq!(tile(205, &geometry()), (2, 1600, 0, 320, 180));
    }

    fn picture(f: impl Fn(u32, u32) -> u8) -> GrayImage {
        GrayImage::from_fn(320, 180, |x, y| Luma([f(x, y)]))
    }

    #[test]
    fn black_flat_and_bright_frames_are_refused() {
        assert!(!usable(&measure(&picture(|_, _| 3))), "black");
        assert!(!usable(&measure(&picture(|_, _| 128))), "flat grey");
        assert!(!usable(&measure(&picture(|_, _| 250))), "white");
        let detailed = picture(|x, y| (((x / 7 + y / 5) % 2) * 160 + 40) as u8);
        assert!(usable(&measure(&detailed)), "detailed");
    }

    #[test]
    fn focus_finds_the_detailed_corner() {
        // Detail only in the bottom right corner.
        let img = picture(|x, y| if x > 240 && y > 135 { (((x + y) / 3 % 2) * 200 + 30) as u8 } else { 90 });
        let m = measure(&img);
        assert!(m.focus.0 > 0.7 && m.focus.1 > 0.7, "{:?}", m.focus);
    }

    #[test]
    fn near_duplicates_and_neighbours_are_dropped() {
        let a = measure(&picture(|x, y| (((x / 9 + y / 9) % 2) * 170 + 40) as u8));
        let b = measure(&picture(|x, y| (((x / 23) % 2) * 170 + 40 + (y % 3)) as u8));
        let measured = vec![(10, a), (11, a), (40, a), (60, b)];
        let kept: Vec<i32> = choose(&measured).iter().map(|f| f.thumb).collect();
        assert!(kept.contains(&60));
        assert_eq!(kept.iter().filter(|&&t| t == 10 || t == 11 || t == 40).count(), 1, "one of the same picture");
    }

    #[test]
    fn render_crops_the_zoomed_part_only() {
        let sheet = DynamicImage::ImageRgb8(RgbImage::from_fn(640, 360, |x, y| if x < 320 && y < 180 { Rgb([200, (x % 255) as u8, (y % 255) as u8]) } else { Rgb([0, 0, 0]) }));
        let full = render(&sheet, (0, 0, 320, 180), 1.0, (0.5, 0.5), (0.0, 0.0)).unwrap();
        let zoom = render(&sheet, (0, 0, 320, 180), 0.25, (0.9, 0.9), (0.0, 0.0)).unwrap();
        let f = image::load_from_memory(&full).unwrap();
        let z = image::load_from_memory(&zoom).unwrap();
        assert_eq!(f.width(), 800);
        assert_eq!(z.width(), 800);
        assert_eq!(f.height(), 450);
        // The zoomed picture shows the lower right part: its first pixel is not the tile's corner.
        let corner = z.to_rgb8().get_pixel(0, 0).0;
        assert!(corner[1] > 100 && corner[2] > 60, "{corner:?}");
        assert!(render(&sheet, (600, 0, 320, 180), 1.0, (0.5, 0.5), (0.0, 0.0)).is_none(), "outside the sheet");
    }
}
