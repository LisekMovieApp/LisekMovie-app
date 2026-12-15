//! Faza 38 — mini-games in the database: the Faza 8 migration, tickets,
//! boards (privacy, periods), achievements' facts, soft resets and
//! restoring, the statistics summary, and Lisie Oko's pool and suggestions
//! with the account's restrictions.
//!
//! Opt-in: see `common/mod.rs`.

use chrono::{Duration, Utc};
use lisek_db::access::Restrictions;
use lisek_db::eye::{self, Frame, Scope};
use lisek_db::games::{self as g, NewRun, NewScore, ScoreFilter};
use uuid::Uuid;

mod common;
use common::TestDb;

async fn user(pool: &lisek_db::PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ($1, 'hash') RETURNING id").bind(name).fetch_one(pool).await.unwrap()
}

async fn score(pool: &lisek_db::PgPool, user: Uuid, game: &str, difficulty: &str, mode: &str, points: i32, meta: serde_json::Value) -> Uuid {
    g::insert_score(pool, &NewScore { game, user_id: user, difficulty, mode, score: points, run_id: None, duration_ms: 90_000, meta, verified: true }, "Europe/Warsaw")
        .await
        .unwrap()
}

#[tokio::test]
async fn registry_runs_boards_and_resets() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let games = g::list(pool, true).await.unwrap();
    let keys: Vec<&str> = games.iter().map(|x| x.game_key.as_str()).collect();
    assert_eq!(keys, vec!["flappy-fox", "dlugi-lis", "lisie-oko"], "Faza 8's flappy-bird became flappy-fox");

    let ola = user(pool, "ola").await;
    let ewa = user(pool, "ewa").await;
    let ida = user(pool, "ida").await;

    // A ticket is used once.
    let id = g::create_run(pool, &NewRun { token_hash: "h1", user_id: ola, game: "flappy-fox", difficulty: "hard", mode: "classic", seed: 42, params: serde_json::json!({}), state: None, day: None })
        .await
        .unwrap();
    assert!(g::run_by_token(pool, "h1").await.unwrap().is_some_and(|r| r.seed == 42 && r.status == "open"));
    assert!(g::close_run(pool, id, "finished", None).await.unwrap());
    assert!(!g::close_run(pool, id, "finished", None).await.unwrap(), "one use only");
    assert_eq!(g::runs_today(pool, ola, "flappy-fox", "Europe/Warsaw").await.unwrap(), 1);

    score(pool, ola, "flappy-fox", "hard", "classic", 30, serde_json::json!({"feathers": 4})).await;
    score(pool, ola, "flappy-fox", "hard", "classic", 12, serde_json::json!({})).await;
    score(pool, ewa, "flappy-fox", "hard", "classic", 50, serde_json::json!({})).await;
    score(pool, ida, "flappy-fox", "hard", "classic", 40, serde_json::json!({})).await;
    score(pool, ida, "flappy-fox", "easy", "classic", 99, serde_json::json!({})).await;

    let (rows, me) = g::board(pool, "flappy-fox", "hard", "classic", None, 10, ola).await.unwrap();
    assert_eq!(rows.iter().map(|r| (r.username.as_str(), r.score)).collect::<Vec<_>>(), vec![("ewa", 50), ("ida", 40), ("ola", 30)], "best per player, one level");
    assert_eq!(me.map(|m| m.rank), Some(3));
    let (top, me) = g::board(pool, "flappy-fox", "hard", "classic", None, 1, ola).await.unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!(me.map(|m| m.rank), Some(3), "own place outside the top");

    // Hiding from the board: others do not see ewa, ewa still sees herself.
    g::save_user_settings(pool, ewa, &serde_json::json!({"hidden": true})).await.unwrap();
    let (rows, _) = g::board(pool, "flappy-fox", "hard", "classic", None, 10, ola).await.unwrap();
    assert!(rows.iter().all(|r| r.username != "ewa"));
    assert_eq!(rows[0].username, "ida");
    let (_, me) = g::board(pool, "flappy-fox", "hard", "classic", None, 10, ewa).await.unwrap();
    assert!(me.is_some());

    // Periods.
    sqlx::query("UPDATE game_scores SET achieved_at = now() - interval '40 days' WHERE user_id = $1").bind(ida).execute(pool).await.unwrap();
    let (rows, _) = g::board(pool, "flappy-fox", "hard", "classic", Some(Utc::now() - Duration::days(30)), 10, ola).await.unwrap();
    assert!(rows.iter().all(|r| r.username != "ida"));

    // Records and the personal best.
    assert_eq!(g::personal_best(pool, ola, "flappy-fox", "hard", "classic", None).await.unwrap(), Some(30));
    let rec = g::records(pool, ida).await.unwrap();
    assert_eq!(rec.len(), 2);

    // Resetting own scores (soft), and restoring them.
    let (batch, n) = g::remove_scores(pool, &ScoreFilter { users: vec![ola], game: Some("flappy-fox".into()), ..Default::default() }).await.unwrap();
    assert_eq!(n, 2);
    assert_eq!(g::personal_best(pool, ola, "flappy-fox", "hard", "classic", None).await.unwrap(), None);
    let (removed, total) = g::admin_scores(pool, &ScoreFilter { removed: true, ..Default::default() }, "score", 50, 0).await.unwrap();
    assert_eq!(total, 2);
    assert!(removed.iter().all(|r| r.removed_batch == Some(batch)));
    assert_eq!(g::restore(pool, None, Some(batch)).await.unwrap(), 2);
    assert_eq!(g::personal_best(pool, ola, "flappy-fox", "hard", "classic", None).await.unwrap(), Some(30));

    // One suspicious score.
    let (all, _) = g::admin_scores(pool, &ScoreFilter::default(), "score", 50, 0).await.unwrap();
    assert_eq!(all[0].score, 99);
    assert!(g::remove_score(pool, all[0].id).await.unwrap());
    assert!(!g::remove_score(pool, all[0].id).await.unwrap());

    // Statistics summary (per local day) and the admin log.
    let range = g::StatsRange { from: Utc::now() - Duration::days(1), to: Utc::now() + Duration::days(1), timezone: "Europe/Warsaw", users: &[] };
    let games = g::stats_games(pool, &range).await.unwrap();
    assert!(games.iter().any(|s| s.game_key == "flappy-fox" && s.difficulty == "hard" && s.runs == 4));
    assert!(!g::stats_players(pool, &range, 10).await.unwrap().is_empty());
    g::log(pool, Some(ola), "reset", &serde_json::json!({"batch": batch})).await.unwrap();
    assert_eq!(g::admin_log(pool, 10).await.unwrap()[0].admin.as_deref(), Some("ola"));
    db.drop().await;
}

#[tokio::test]
async fn achievement_facts() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let ola = user(pool, "ola").await;
    score(pool, ola, "flappy-fox", "nightmare", "extended", 14, serde_json::json!({"feathers": 21, "combo": 5, "powerups": 3})).await;
    score(pool, ola, "dlugi-lis", "hard", "marathon", 61, serde_json::json!({"length": 52, "goldens": 2})).await;
    let raw = g::facts(pool, ola, "Europe/Warsaw").await.unwrap();
    assert_eq!(raw.play_days.len(), 1, "one local day with games");
    let facts: std::collections::HashMap<String, i64> = raw.values.into_iter().collect();
    assert_eq!(facts["flappy_best_nightmare"], 14);
    assert_eq!(facts["flappy_feathers_in_run"], 21);
    assert_eq!(facts["flappy_combo_in_run"], 5);
    assert_eq!(facts["snake_length"], 52);
    assert_eq!(facts["snake_best_marathon"], 61);
    assert_eq!(facts["games_tried"], 2);
    assert_eq!(facts["total_minutes"], 3);
    let new = g::unlock(pool, ola, &["flappy_first", "snake_len_50"], "game").await.unwrap();
    assert_eq!(new.len(), 2);
    assert!(g::unlock(pool, ola, &["flappy_first"], "backfill").await.unwrap().is_empty(), "once");
    let source: String = sqlx::query_scalar("SELECT source FROM game_achievements WHERE user_id = $1 AND achievement = 'flappy_first'").bind(ola).fetch_one(pool).await.unwrap();
    assert_eq!(source, "game", "a repeated unlock keeps the first source");
    assert_eq!(g::reset_achievements(pool, ola).await.unwrap(), 2);
    db.drop().await;
}

#[tokio::test]
async fn eye_pool_suggestions_and_restrictions() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let films: Uuid = sqlx::query_scalar("INSERT INTO libraries (name, library_type, root_paths) VALUES ('Filmy', 'movies', ARRAY['/f']) RETURNING id").fetch_one(pool).await.unwrap();
    let anime: Uuid = sqlx::query_scalar("INSERT INTO libraries (name, library_type, root_paths) VALUES ('Anime', 'movies', ARRAY['/a']) RETURNING id").fetch_one(pool).await.unwrap();
    let mut items = Vec::new();
    for (lib, title, year, age) in [(films, "Żółć", 1999, 12), (films, "Matrix", 1999, 16), (films, "Matrix", 2021, 16), (anime, "Akira", 1988, 18)] {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO media_items (library_id, item_type, title, file_path, metadata) \
             VALUES ($1, 'movie', $2, $3, jsonb_build_object('year', $4::int, 'age_rating', $5::int, 'provider_data', jsonb_build_object('original_title', 'Orig ' || $2))) RETURNING id",
        )
        .bind(lib)
        .bind(title)
        .bind(format!("/x/{title}{year}.mkv"))
        .bind(year)
        .bind(age)
        .fetch_one(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO media_trickplay (item_id, status, interval_seconds, tile_width, tile_height, grid_columns, grid_rows, thumbnail_count, sheet_count) VALUES ($1, 'ready', 10, 320, 180, 10, 10, 100, 1)")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
        items.push(id);
    }
    assert_eq!(eye::scan_todo(pool, 10).await.unwrap().len(), 4);
    for id in &items {
        let gen_at: chrono::DateTime<Utc> = sqlx::query_scalar("SELECT generated_at FROM media_trickplay WHERE item_id = $1").bind(id).fetch_one(pool).await.unwrap();
        eye::save_frames(pool, *id, gen_at, &[Frame { thumb: 30, quality: 9.0, focus_x: 0.5, focus_y: 0.5 }, Frame { thumb: 50, quality: 8.0, focus_x: 0.2, focus_y: 0.7 }]).await.unwrap();
    }
    assert!(eye::scan_todo(pool, 10).await.unwrap().is_empty(), "measured once per trickplay set");

    let everyone = Scope::default();
    // Polish letters and case do not matter; the original title matches too.
    let s = eye::suggest(pool, &everyone, "zolc", false, 8).await.unwrap();
    assert_eq!(s.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), vec!["Żółć"]);
    assert_eq!(eye::suggest(pool, &everyone, "ORIG AKI", false, 8).await.unwrap().len(), 1);
    let matrix = eye::suggest(pool, &everyone, "matrix", false, 8).await.unwrap();
    assert_eq!(matrix.iter().map(|x| x.year).collect::<Vec<_>>().len(), 2, "same title, years tell them apart");

    // The player excludes Anime: no frames, no suggestions from it.
    let no_anime = Scope { excluded: vec![anime], ..Scope::default() };
    assert!(eye::suggest(pool, &no_anime, "akira", false, 8).await.unwrap().is_empty());
    for _ in 0..20 {
        let f = eye::random_frame(pool, &no_anime, &[], &[]).await.unwrap().unwrap();
        assert_ne!(f.item_id, items[3]);
    }
    // An account limited to 12+ sees only Żółć.
    let kid = Scope { access: Restrictions { max_age_rating: Some(12), ..Restrictions::default() }, excluded: vec![] };
    for _ in 0..10 {
        assert_eq!(eye::random_frame(pool, &kid, &[], &[]).await.unwrap().unwrap().item_id, items[0]);
    }
    assert!(eye::suggest(pool, &kid, "matrix", false, 8).await.unwrap().is_empty());
    assert!(!eye::frame_visible(pool, &kid, items[1]).await.unwrap());
    assert!(eye::picked(pool, &kid, "movie", items[1]).await.unwrap().is_none(), "cannot answer with a hidden title");
    // Titles already used are skipped; with everything used there is none.
    assert!(eye::random_frame(pool, &kid, &[items[0]], &[]).await.unwrap().is_none());

    // Coverage per library; the daily draw stores the set once.
    let cov = eye::coverage(pool, None).await.unwrap();
    assert_eq!(cov.iter().map(|c| (c.name.as_str(), c.movies, c.frames)).collect::<Vec<_>>(), vec![("Anime", 1, 2), ("Filmy", 3, 6)]);
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    eye::save_daily(pool, day, &[(items[0], 30, "easy".into()), (items[1], 50, "hard".into())]).await.unwrap();
    eye::save_daily(pool, day, &[(items[2], 30, "easy".into())]).await.unwrap();
    let set = eye::daily(pool, day).await.unwrap();
    assert_eq!(set.iter().map(|d| d.item_id).collect::<Vec<_>>(), vec![items[0], items[1]], "the first draw stays");

    // The answer of a frame.
    let a = eye::answer(pool, items[0]).await.unwrap().unwrap();
    assert_eq!((a.title.as_str(), a.folded.as_str(), a.year), ("Żółć", "zolc", Some(1999)));
    db.drop().await;
}
