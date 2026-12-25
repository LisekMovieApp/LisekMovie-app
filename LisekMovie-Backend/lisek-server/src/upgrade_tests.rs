//! Faza 42: the upgrade path as a standing test. A database left by an
//! older server (schema up to migration 0041, Faza 37) with realistic data
//! (`tests/fixtures/upgrade_seed_0041.sql`: Faza 8 scores, sessions,
//! progress, TV, statistics, music, books, keys, devices) is migrated to the
//! newest version, a few things only the new server writes are added
//! (verified scores with facts, achievements earned in games and found by
//! the backfill), and then every GET endpoint of the API is called as an
//! administrator, an ordinary account, a new account with no data and the
//! players. None may answer 5xx.
//!
//! Tests on a freshly migrated, empty database did not see the Faza 42 bug:
//! `/api/games/me` answered 500 for players with Faza 8 scores, because the
//! migrated scores have no facts of the run and an aggregate over them was
//! NULL. Opt-in like the other database tests: `LISEK_TEST_DATABASE_URL`.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use sqlx::{AssertSqlSafe, ConnectOptions};
use tower::ServiceExt;
use uuid::Uuid;

use crate::state::{AppState, ServerMode, SharedState};

/// The last migration of the older server the seed was written for.
const SEED_SCHEMA: i64 = 41;
const SEED: &str = include_str!("../tests/fixtures/upgrade_seed_0041.sql");
/// Faza 49: the modules the first seed leaves empty, on schema 0049.
const SEED_0049: &str = include_str!("../tests/fixtures/upgrade_seed_0049.sql");

const ADMIN: &str = "00000000-0000-4000-8000-000000000001";
const PLAIN: &str = "00000000-0000-4000-8000-000000000002";
const NEW: &str = "00000000-0000-4000-8000-000000000003";
const FAZA8: &str = "00000000-0000-4000-8000-000000000004";
const FULL: &str = "00000000-0000-4000-8000-000000000005";
const PARTIAL: &str = "00000000-0000-4000-8000-000000000006";

/// Real ids from the seed, by the path segment before the parameter;
/// anything else gets a random id (a 404 is a fine answer, a 500 is not).
fn id_for(previous: &str, name: &str) -> String {
    let id = match (previous, name) {
        (_, "key") | (_, "game_key") | ("games", _) => "flappy-fox",
        ("libraries", _) => "00000000-0000-4000-8000-0000000000a1",
        ("media" | "items" | "movies", _) => "00000000-0000-4000-8000-0000000000b1",
        ("episodes", _) => "00000000-0000-4000-8000-0000000000b4",
        ("series" | "shows", _) => "00000000-0000-4000-8000-0000000000c1",
        ("seasons", _) => "00000000-0000-4000-8000-0000000000c2",
        ("artists", _) => "00000000-0000-4000-8000-0000000000d1",
        ("albums", _) => "00000000-0000-4000-8000-0000000000d2",
        ("tracks", _) => "00000000-0000-4000-8000-0000000000d3",
        ("audiobooks", _) => "00000000-0000-4000-8000-0000000000e1",
        ("ebooks", _) => "00000000-0000-4000-8000-0000000000e2",
        ("channels", _) => "00000000-0000-4000-8000-0000000000f1",
        ("users" | "players", _) => PLAIN,
        // From the 0049 seed; without it, ids nobody has.
        ("people" | "persons", _) => "49000000-0000-4000-8000-000000000002",
        ("scan-jobs", _) => "49000000-0000-4000-8000-000000000003",
        ("bookmarks", _) => "49000000-0000-4000-8000-000000000006",
        ("files", _) => "49000000-0000-4000-8000-000000000007",
        ("annotations", _) => "49000000-0000-4000-8000-000000000008",
        ("playlists", _) => "49000000-0000-4000-8000-000000000009",
        ("folders", _) => "49000000-0000-4000-8000-00000000000b",
        ("presets", _) => "49000000-0000-4000-8000-00000000000d",
        ("filters", _) => "49000000-0000-4000-8000-00000000000e",
        ("history", _) => "49000000-0000-4000-8000-00000000000f",
        ("schedules", _) => "00000000-0000-4000-8000-0000000000f2",
        ("runs", _) => "49000000-0000-4000-8000-000000000011",
        ("reports", _) => "49000000-0000-4000-8000-000000000014",
        ("views", _) => "49000000-0000-4000-8000-000000000015",
        // The old webhook of the seed, a target after the start of the server.
        ("targets", _) => "49000000-0000-4000-8000-000000000016",
        ("collections", _) => "49000000-0000-4000-8000-000000000001",
        (_, "season") | (_, "season_number") | (_, "number") => "1",
        _ => return Uuid::new_v4().to_string(),
    };
    id.to_owned()
}

/// A path with its parameters filled in.
fn concrete_path(path: &str) -> String {
    let mut previous = "";
    let concrete: Vec<String> = path
        .split('/')
        .map(|segment| {
            let filled = match segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                Some(name) => id_for(previous, name),
                None => segment.to_owned(),
            };
            previous = segment;
            filled
        })
        .collect();
    concrete.join("/")
}

/// Every GET path of the API with its parameters filled in.
fn get_paths(api: &utoipa::openapi::OpenApi) -> Vec<String> {
    let mut out = Vec::new();
    for (path, item) in &api.paths.paths {
        if item.get.is_none() {
            continue;
        }
        out.push(concrete_path(path));
    }
    out.sort();
    out
}

async fn send(app: &Router, method: Method, uri: &str, token: &str, body: Option<serde_json::Value>) -> (StatusCode, Vec<u8>) {
    let mut request = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("LisekMovie Token={token}"));
    if body.is_some() {
        request = request.header(header::CONTENT_TYPE, "application/json");
    }
    let mut request = request.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    request.extensions_mut().insert(ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    (status, axum::body::to_bytes(response.into_body(), 4 << 20).await.map(|b| b.to_vec()).unwrap_or_default())
}

async fn get(app: &Router, uri: &str, token: &str) -> Result<(StatusCode, Vec<u8>), String> {
    let mut request = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("LisekMovie Token={token}"))
        .body(Body::empty())
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
    let response = tokio::time::timeout(Duration::from_secs(20), app.clone().oneshot(request))
        .await
        .map_err(|_| format!("{uri}: no answer in 20 s"))?
        .unwrap();
    let status = response.status();
    // Streams (HLS, events) are not read to the end: the status decides.
    let body = match tokio::time::timeout(Duration::from_secs(5), axum::body::to_bytes(response.into_body(), 4 << 20)).await {
        Ok(Ok(bytes)) => bytes.to_vec(),
        _ => Vec::new(),
    };
    Ok((status, body))
}

#[tokio::test]
async fn every_get_endpoint_survives_an_upgrade_from_older_data() {
    let Ok(url) = std::env::var("LISEK_TEST_DATABASE_URL") else {
        eprintln!("LISEK_TEST_DATABASE_URL not set; skipping the upgrade test");
        return;
    };
    let admin_options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
    let admin = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect_with(admin_options.clone()).await.unwrap();
    let name = format!("lisek_upgrade_{}", Uuid::new_v4().simple());
    sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(8)
        .connect_with(admin_options.database(&name).disable_statement_logging())
        .await
        .unwrap();

    // 1. The older server's database with its data, then the newest migrations.
    lisek_db::run_migrations_to(&pool, SEED_SCHEMA).await.unwrap();
    sqlx::raw_sql(SEED).execute(&pool).await.expect("the seed fits the old schema");
    lisek_db::run_migrations(&pool).await.expect("the newest migrations apply over old data");

    // 2. What only the new server writes: verified scores with facts, achievements
    //    earned in games, settings; a player with one achievement from the backfill.
    sqlx::raw_sql(AssertSqlSafe(format!(
        "INSERT INTO game_scores (game_key, user_id, score, difficulty, mode, duration_ms, meta, verified) VALUES \
           ('flappy-fox', '{FULL}', 42, 'hard', 'classic', 61000, '{{\"passed\": 42, \"feathers\": 3, \"combo\": 5}}', true), \
           ('flappy-fox', '{FULL}', 0, 'normal', 'classic', 2000, '{{\"passed\": 0}}', true), \
           ('dlugi-lis', '{FULL}', 18, 'normal', 'classic', 90000, '{{\"length\": 21, \"cells\": 400, \"death\": \"wall\"}}', true); \
         INSERT INTO game_achievements (user_id, achievement, source) VALUES ('{FULL}', 'flappy_first', 'game'), ('{FULL}', 'flappy_10', 'game'), \
           ('{PARTIAL}', 'flappy_first', 'backfill'); \
         INSERT INTO game_user_settings (user_id, settings) VALUES ('{FULL}', '{{\"skin\": \"default\"}}');"
    )))
    .execute(&pool)
    .await
    .unwrap();

    // The achievements backfill counts Faza 8 players again (it skipped them
    // while their facts failed; migration 0047 runs it once more).
    let backfilled = crate::achievements::backfill_user(&pool, FAZA8.parse().unwrap(), "Europe/Warsaw").await;
    assert!(backfilled.is_ok(), "backfill of a Faza 8 player: {:?}", backfilled.err().map(|e| e.1));
    let rerun: Option<bool> = sqlx::query_scalar("SELECT bool_and(finished_at IS NULL) FROM game_achievement_backfill").fetch_one(&pool).await.unwrap();
    assert_ne!(rerun, Some(false), "0047 leaves no backfill marked finished");

    // The TV builder over a channel with no state row (the seed's channel was
    // written straight into the table): it must plan, not fail on a NULL.
    let due = lisek_db::tv::builds_due(&pool, chrono::Utc::now()).await.expect("builds_due reads channels without a state row");
    assert!(due.iter().any(|(id, _)| id.to_string() == "00000000-0000-4000-8000-0000000000f1"), "{due:?}");

    // 3. A session per account.
    let accounts = [("admin", ADMIN), ("zwykly", PLAIN), ("nowy", NEW), ("gracz8", FAZA8), ("pelny", FULL), ("czesciowy", PARTIAL)];
    let mut tokens = Vec::new();
    for (i, (who, id)) in accounts.iter().enumerate() {
        let token = format!("upgrade-test-token-{i}-{}", Uuid::new_v4().simple());
        let expires = chrono::Utc::now() + chrono::Duration::days(1);
        lisek_db::create_session(&pool, id.parse().unwrap(), &lisek_auth::hash_session_token(&token), "web", "Test", &format!("device-{i}"), expires)
            .await
            .unwrap();
        tokens.push((*who, token));
    }

    let key = lisek_auth::secrets::SecretBox::generate_encoded_key();
    let state: SharedState = Arc::new(AppState::new(
        ServerMode::Ready(pool.clone()),
        lisek_auth::secrets::SecretBox::from_encoded_key(&key).unwrap(),
    ));
    let (router, api) = crate::routes::build(&state);
    let app: Router = router.with_state(state.clone());

    // 4. The page that broke: every player gets 200 and the JSON the page reads.
    for (who, token) in &tokens {
        let (status, body) = get(&app, "/api/games/me", token).await.unwrap();
        assert_eq!(status, StatusCode::OK, "/api/games/me as {who}: {}", String::from_utf8_lossy(&body));
        let me: serde_json::Value = serde_json::from_slice(&body).unwrap();
        for field in ["settings", "achievements", "records", "progress"] {
            assert!(me.get(field).is_some(), "{field} for {who}: {me}");
        }
        if *who == "gracz8" {
            let records = me["records"].as_array().unwrap();
            assert_eq!(records.len(), 1, "{me}");
            assert_eq!((records[0]["best"].as_i64(), records[0]["runs"].as_i64()), (Some(31), Some(2)));
            // Faza 8 flights have no obstacle counts: no "clean days" from them.
            assert_eq!(me["progress"]["clean_days_streak"].as_i64(), Some(0), "{me}");
        }
        if *who == "pelny" {
            assert_eq!(me["achievements"].as_array().unwrap().len(), 2);
        }
    }

    // 5. Every GET endpoint, as every account: no 5xx.
    let paths = get_paths(&api);
    assert!(paths.len() > 100, "the whole API is walked: {}", paths.len());
    let mut failures = Vec::new();
    for (who, token) in &tokens {
        let mut ok = 0;
        for path in &paths {
            match get(&app, path, token).await {
                Ok((status, body)) if status.is_server_error() => {
                    failures.push(format!("{who} GET {path}: {status} {}", String::from_utf8_lossy(&body[..body.len().min(300)])));
                }
                Ok((status, _)) => ok += usize::from(status.is_success()),
                Err(timeout) => failures.push(format!("{who} {timeout}")),
            }
        }
        eprintln!("upgrade walk as {who}: {ok} of {} GET endpoints answered 2xx", paths.len());
        if *who == "admin" {
            // Not a walk of 404s: most of the API really answers with the seeded ids.
            assert!(ok * 2 > paths.len(), "{ok} of {} answered 2xx as admin", paths.len());
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));

    // Faza 52: a key of the older server keeps its scope and has no limits; a
    // new key with every scope reads the older data without a 5xx.
    let old = lisek_db::api_keys::list(&pool).await.unwrap().into_iter().find(|k| k.name == "stary klucz").expect("the old key is still there");
    assert_eq!(old.scopes, ["stats"]);
    assert_eq!((&old.limits.libraries, old.limits.max_age_rating, &old.limits.allowed_ips, old.limits.expires_at, old.limits.rate_limit), (&None, None, &None, None, None));
    let bot_key = "lsk_upgrade_test";
    let scopes: Vec<String> = lisek_db::api_keys::SCOPES.iter().map(|s| s.to_string()).collect();
    let limits = lisek_db::api_keys::KeyLimits { rate_limit: None, ..Default::default() };
    lisek_db::api_keys::create(&pool, "bot", &lisek_auth::hash_session_token(bot_key), "lsk_upgr", None, &scopes, &limits).await.unwrap();
    let mut bots = 0;
    for path in paths.iter().filter(|p| p.starts_with("/api/bot/") || p.starts_with("/iptv/") || *p == "/api/stats/summary") {
        let mut request = Request::builder().uri(path).header("x-lisek-api-key", bot_key).body(Body::empty()).unwrap();
        request.extensions_mut().insert(ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
        let response = tokio::time::timeout(Duration::from_secs(20), app.clone().oneshot(request)).await.expect("an answer within 20 s").unwrap();
        assert!(!response.status().is_server_error(), "{path} with a key: {}", response.status());
        bots += usize::from(response.status().is_success());
    }
    assert!(bots >= 9, "{bots} addresses answered a key with 2xx");

    // 6. Faza 43: the main panel. Every one of its endpoints (any method)
    // answers 403 to a non-administrator, checked by the server.
    let plain = &tokens.iter().find(|(w, _)| *w == "zwykly").unwrap().1;
    let admin_token = &tokens.iter().find(|(w, _)| *w == "admin").unwrap().1;
    let mut panel = 0;
    for (path, item) in &api.paths.paths {
        if !path.starts_with("/api/admin/dashboard") {
            continue;
        }
        for (method, op) in [(Method::GET, &item.get), (Method::POST, &item.post), (Method::PUT, &item.put), (Method::DELETE, &item.delete)] {
            if op.is_some() {
                panel += 1;
                let (status, _) = send(&app, method.clone(), path, plain, Some(serde_json::json!({}))).await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path} as an ordinary account");
            }
        }
    }
    assert!(panel >= 15, "{panel} panel endpoints");
    // A command to a session without an app connected: live commands are
    // "offline", a message waits; an ended session is a 404; bad input a 400.
    let session: Uuid = sqlx::query_scalar("SELECT id FROM sessions WHERE token_hash = $1").bind(lisek_auth::hash_session_token(plain)).fetch_one(&pool).await.unwrap();
    let command = |body: serde_json::Value| send(&app, Method::POST, "/api/admin/dashboard/command", admin_token, Some(body));
    let (status, body) = command(serde_json::json!({"command": "pause", "session_id": session})).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["deliveries"][0]["outcome"], "offline");
    let (_, body) = command(serde_json::json!({"command": "message", "session_id": session, "text": "Za chwilę restart"})).await;
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["deliveries"][0]["outcome"], "queued");
    assert_eq!(command(serde_json::json!({"command": "pause", "session_id": Uuid::new_v4()})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(command(serde_json::json!({"command": "pause", "all": true})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(command(serde_json::json!({"command": "rm -rf", "session_id": session})).await.0, StatusCode::BAD_REQUEST);
    // Written to the audit log (in the background).
    tokio::time::sleep(Duration::from_millis(300)).await;
    let audited: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_audit WHERE action IN ('remote_pause', 'remote_message')").fetch_one(&pool).await.unwrap();
    assert_eq!(audited, 2);
    // The rate limit (30 a minute per administrator; 2 used above).
    let mut limited = false;
    for _ in 0..40 {
        if command(serde_json::json!({"command": "pause", "session_id": session})).await.0 == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited, "commands are rate-limited");

    // 7. Faza 45: the update settings on old data (migration 0049): defaults,
    // a GitHub token sealed and never sent back, bad input refused, the audit
    // without the token. (The check itself asks GitHub: tested against a fake
    // GitHub in updates.rs and tools/phase45_ui_check.py.)
    let (status, body) = send(&app, Method::GET, "/api/admin/dashboard/server", admin_token, None).await;
    assert_eq!(status, StatusCode::OK);
    let server: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(server["update_settings"]["source"], "auto");
    assert_eq!(server["update_settings"]["has_token"], false);
    assert!(server["build"]["repo"].as_str().is_some_and(|r| r.contains('/')));
    let settings = |body: serde_json::Value| send(&app, Method::PUT, "/api/admin/dashboard/updates/settings", admin_token, Some(body));
    let secret = "ghp_UpgradeTestToken0123456789abcdef";
    let (status, body) = settings(serde_json::json!({"check": false, "channel": "beta", "source": "commits", "branch": "turbo-repo", "token": secret})).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let saved: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((saved["source"].as_str(), saved["branch"].as_str(), saved["has_token"].as_bool()), (Some("commits"), Some("turbo-repo"), Some(true)));
    assert!(!String::from_utf8_lossy(&body).contains(secret));
    let sealed: String = sqlx::query_scalar("SELECT github_token_sealed FROM server_settings WHERE id").fetch_one(&pool).await.unwrap();
    assert!(sealed.starts_with("v1:") && !sealed.contains(secret), "sealed in the database");
    assert_eq!(state.secrets.open(&sealed, crate::updates::TOKEN_CONTEXT).unwrap(), secret);
    let (_, body) = send(&app, Method::GET, "/api/admin/dashboard/server", admin_token, None).await;
    assert!(!String::from_utf8_lossy(&body).contains(secret), "never in the server info");
    // Without "token" the saved one stays; "" removes it.
    let (_, body) = settings(serde_json::json!({"check": true, "channel": "stable", "source": "auto", "branch": null})).await;
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["has_token"], true);
    let (_, body) = settings(serde_json::json!({"check": true, "channel": "stable", "source": "auto", "branch": null, "token": ""})).await;
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["has_token"], false);
    for bad in [
        serde_json::json!({"check": true, "channel": "stable", "source": "nightly"}),
        serde_json::json!({"check": true, "channel": "stable", "source": "auto", "branch": "a..b"}),
        serde_json::json!({"check": true, "channel": "stable", "source": "auto", "token": "not a token"}),
    ] {
        assert_eq!(settings(bad.clone()).await.0, StatusCode::BAD_REQUEST, "{bad}");
    }
    // Written in the background, each entry by a task of its own: on a busy
    // machine they come late and in any order.
    let mut audit: Vec<serde_json::Value> = Vec::new();
    for _ in 0..100 {
        audit = sqlx::query_scalar("SELECT detail FROM admin_audit WHERE action = 'update_settings'").fetch_all(&pool).await.unwrap();
        if audit.len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(audit.len(), 3);
    for change in ["set", "removed"] {
        assert_eq!(audit.iter().filter(|a| a["token"] == change).count(), 1, "{change}: {audit:?}");
    }
    assert!(!serde_json::to_string(&audit).unwrap().contains(secret), "never in the audit");

    // 7b. Faza 51: a library with duplicates from before the update: found by
    // the check, merged from the preview, and after the merge every GET
    // endpoint answers again (TV, collections, statistics, games had them).
    let tv: Uuid = sqlx::query_scalar("INSERT INTO libraries (name, library_type, sort_order, root_paths) VALUES ('Duplikaty', 'tv_shows', 90, '{/dup}') RETURNING id").fetch_one(&pool).await.unwrap();
    let movies: Uuid = sqlx::query_scalar("INSERT INTO libraries (name, library_type, sort_order, root_paths) VALUES ('Duplikaty 2', 'movies', 91, '{/dupm}') RETURNING id").fetch_one(&pool).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "INSERT INTO media_items (library_id, item_type, title, file_path, metadata) \
           SELECT '{tv}', 'episode', t, '/dup/Na ratunek 112/Season 1/' || t || n || '.mkv', jsonb_build_object('season', 1, 'episode', n) \
           FROM (VALUES ('Na ratunek 112', 1), ('Na ratunek 112', 2), ('Na Ratunek 112', 2), ('Na Ratunek 112', 3)) v(t, n); \
         INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES \
           ('{movies}', 'movie', 'Obcy', '/dupm/Obcy (1979).mkv', '{{\"year\": 1979}}'), ('{movies}', 'movie', 'OBCY', '/dupm/obcy.1979.mkv', '{{\"year\": 1979}}'); \
         INSERT INTO collections (id, provider, provider_id, name) VALUES ('00000000-0000-4000-8000-00000000c051', 'tmdb', '51', 'Dwa razy'); \
         INSERT INTO collection_items (collection_id, media_item_id) SELECT '00000000-0000-4000-8000-00000000c051', id FROM media_items WHERE library_id = '{movies}'; \
         INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, watched, favorite) SELECT '{PLAIN}', id, 60, 600, false, true FROM media_items WHERE library_id IN ('{tv}', '{movies}'); \
         INSERT INTO game_daily (day, idx, item_id, thumb, difficulty) SELECT current_date - 1, row_number() OVER (ORDER BY id), id, 1, 'normal' FROM media_items WHERE library_id = '{tv}'; \
         INSERT INTO tv_playout_items (channel_id, starts_at, ends_at, kind, media_item_id, out_ms, title) \
           SELECT '00000000-0000-4000-8000-0000000000f1', now() + (n + 30) * interval '1 day', now() + (n + 30) * interval '1 day' + interval '1 hour', 'content', id, 3600000, title \
           FROM (SELECT id, title, row_number() OVER (ORDER BY id) AS n FROM media_items WHERE library_id = '{tv}') x; \
         INSERT INTO playback_sessions (user_id, item_id, auth_token_hash, ticket_hash, watched_seconds, started_at, last_heartbeat_at, ended_at) \
           SELECT '{PLAIN}', id, 'x', 'dup-' || id, 120, now() - interval '3 days', now() - interval '3 days', now() - interval '3 days' FROM media_items WHERE library_id IN ('{tv}', '{movies}');"
    )))
    .execute(&pool)
    .await
    .unwrap();
    let post = |path: &'static str, body: serde_json::Value| send(&app, Method::POST, path, admin_token, Some(body));
    let json_of = |body: &[u8]| serde_json::from_slice::<serde_json::Value>(body).unwrap();
    let checked = || async {
        for _ in 0..200 {
            let (status, body) = send(&app, Method::GET, "/api/admin/library-health/summary", admin_token, None).await;
            assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
            let summary = json_of(&body);
            if summary["check"]["running"] == false {
                return summary;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the check does not end");
    };
    let (status, body) = post("/api/admin/library-health/recheck", serde_json::json!({})).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{}", String::from_utf8_lossy(&body));
    let summary = checked().await;
    assert_eq!(summary["certain_duplicates"], 2, "{summary}");
    let (_, body) = send(&app, Method::GET, "/api/admin/library-health?kind=duplicate_series", admin_token, None).await;
    let issue = json_of(&body)["issues"][0].clone();
    let ids: Vec<&str> = issue["details"]["members"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    let request = serde_json::json!({"kind": "series", "ids": ids});
    let (status, body) = post("/api/admin/library-health/merge-preview", request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let preview = json_of(&body);
    assert_eq!((preview["conflict_count"].as_i64(), preview["moved_files"].as_i64()), (Some(1), Some(2)), "{preview}");
    let (status, _) = post("/api/admin/library-health/merge", serde_json::json!({"request": request, "plan_id": "0"})).await;
    assert_eq!(status, StatusCode::CONFLICT, "not without the preview seen");
    let (status, body) = post("/api/admin/library-health/merge", serde_json::json!({"request": request, "plan_id": preview["plan_id"]})).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let page = format!("/api/media/{}", json_of(&body)["item_id"].as_str().unwrap());
    assert_eq!(send(&app, Method::GET, &page, admin_token, None).await.0, StatusCode::OK);
    let (status, _) = post("/api/admin/library-health/merge", serde_json::json!({"request": request, "plan_id": preview["plan_id"]})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a second click finds nothing to merge");
    checked().await;
    // The films with "merge all": not without a copy or the word that none is wanted.
    let (_, body) = send(&app, Method::GET, "/api/admin/library-health?group=duplicates", admin_token, None).await;
    let left: Vec<serde_json::Value> = json_of(&body)["issues"].as_array().unwrap().iter().map(|i| i["id"].clone()).collect();
    assert_eq!(left.len(), 1);
    let (status, body) = post("/api/admin/library-health/merge-all", serde_json::json!({"ids": left})).await;
    assert_eq!((status, json_of(&body)["error_code"].as_str()), (StatusCode::CONFLICT, Some("no_backup")));
    let (status, body) = post("/api/admin/library-health/merge-all", serde_json::json!({"ids": left, "without_backup": true})).await;
    assert_eq!((status, json_of(&body)["merged"].as_i64()), (StatusCode::OK, Some(1)), "{}", String::from_utf8_lossy(&body));
    assert_eq!(checked().await["certain_duplicates"], 0);
    let version: Uuid = sqlx::query_scalar("SELECT id FROM media_items WHERE item_type = 'version' AND library_id = $1").bind(movies).fetch_one(&pool).await.unwrap();
    let mut failures = Vec::new();
    for (who, token) in &tokens {
        let versions = [format!("/api/media/{version}"), format!("/api/media/{version}/versions"), page.clone()];
        for path in paths.iter().chain(&versions) {
            match get(&app, path, token).await {
                Ok((status, body)) if status.is_server_error() => {
                    failures.push(format!("after a merge, {who} GET {path}: {status} {}", String::from_utf8_lossy(&body[..body.len().min(300)])));
                }
                Ok(_) => {}
                Err(timeout) => failures.push(format!("after a merge, {who} {timeout}")),
            }
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
    let mut health_endpoints = 0;
    for (path, item) in &api.paths.paths {
        if !path.starts_with("/api/admin/library-health") {
            continue;
        }
        for (method, op) in [(Method::GET, &item.get), (Method::POST, &item.post), (Method::PUT, &item.put), (Method::DELETE, &item.delete)] {
            if op.is_some() {
                health_endpoints += 1;
                let path = path.replace("{item_id}", &Uuid::new_v4().to_string());
                let (status, _) = send(&app, method.clone(), &path, plain, Some(serde_json::json!({}))).await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path} as an ordinary account");
            }
        }
    }
    assert_eq!(health_endpoints, 12);
    // The rest of the test counts what it made itself.
    sqlx::query("DELETE FROM libraries WHERE id = ANY($1)").bind([tv, movies]).execute(&pool).await.unwrap();

    // 8. Faza 46: after removal. Items used by TV, a collection, "Moja lista",
    // a Lisie Oko daily set and the statistics are removed (a film only from
    // Lisek, the series waiting for a re-upload), another is missing; then
    // every GET endpoint again as every account: no 5xx.
    let film = "00000000-0000-4000-8000-0000000000b1";
    sqlx::raw_sql(AssertSqlSafe(format!(
        "INSERT INTO collections (id, provider, provider_id, name) VALUES ('00000000-0000-4000-8000-00000000c011', 'tmdb', '1', 'Kolekcja'); \
         INSERT INTO collection_items (collection_id, media_item_id) VALUES ('00000000-0000-4000-8000-00000000c011', '{film}'); \
         INSERT INTO game_daily (day, idx, item_id, thumb, difficulty) VALUES (current_date, 0, '{film}', 1, 'normal'), (current_date, 1, '00000000-0000-4000-8000-0000000000b4', 1, 'normal'); \
         INSERT INTO tv_playout_items (channel_id, starts_at, ends_at, kind, media_item_id, out_ms, title) VALUES \
           ('00000000-0000-4000-8000-0000000000f1', now() - interval '10 minutes', now() + interval '50 minutes', 'content', '{film}', 3600000, 'Test Movie'), \
           ('00000000-0000-4000-8000-0000000000f1', now() + interval '50 minutes', now() + interval '2 hours', 'content', '{film}', 3600000, 'Test Movie'); \
         INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, watched, favorite) VALUES ('{PLAIN}', '{film}', 600, 6000, false, true) \
           ON CONFLICT (user_id, item_id) DO UPDATE SET favorite = true; \
         UPDATE media_items SET file_state = 'missing', missing_since = now() - interval '1 day', missing_checked_at = now(), missing_reason = 'not_found' \
           WHERE id = '00000000-0000-4000-8000-0000000000b2';"
    )))
    .execute(&pool)
    .await
    .unwrap();
    let post = |path: &'static str, body: serde_json::Value| send(&app, Method::POST, path, admin_token, Some(body));
    let request = serde_json::json!({"item_id": film, "scope": "item", "mode": "library"});
    let (status, body) = post("/api/admin/files/plan", request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let plan: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(plan["impact"]["collections"].as_i64() == Some(1) && plan["impact"]["my_list"].as_i64() >= Some(1), "{plan}");
    assert!(plan["impact"]["tv_channels"].as_i64() == Some(1) && plan["impact"]["game_daily"].as_i64() == Some(1), "{plan}");
    let stale = post("/api/admin/files/remove", serde_json::json!({"plan": request, "plan_id": "0000"})).await;
    assert_eq!(stale.0, StatusCode::CONFLICT, "an old plan is refused");
    let (status, body) = post("/api/admin/files/remove", serde_json::json!({"plan": request, "plan_id": plan["plan_id"]})).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let again = post("/api/admin/files/remove", serde_json::json!({"plan": request, "plan_id": plan["plan_id"]})).await;
    assert_eq!(again.0, StatusCode::BAD_REQUEST, "a second click finds nothing to remove");
    let series_request = serde_json::json!({"item_id": "00000000-0000-4000-8000-0000000000b4", "scope": "series", "mode": "reupload_keep"});
    let (_, body) = post("/api/admin/files/plan", series_request.clone()).await;
    let series_plan: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(series_plan["typed_confirmation"], true, "a series needs a typed confirmation");
    let unconfirmed = post("/api/admin/files/remove", serde_json::json!({"plan": series_request, "plan_id": series_plan["plan_id"]})).await;
    assert_eq!(unconfirmed.0, StatusCode::BAD_REQUEST);
    let (status, body) = post("/api/admin/files/remove", serde_json::json!({"plan": series_request, "plan_id": series_plan["plan_id"], "confirm": "USUŃ"})).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM reupload_expectations WHERE status = 'waiting'").fetch_one(&pool).await.unwrap();
    assert_eq!(waiting, 1);
    let kept: String = sqlx::query_scalar("SELECT title FROM media_removed WHERE id = $1").bind(film.parse::<Uuid>().unwrap()).fetch_one(&pool).await.unwrap();
    assert_eq!(kept, "Test Movie", "statistics keep the name");
    let mut failures = Vec::new();
    for (who, token) in &tokens {
        for path in &paths {
            match get(&app, path, token).await {
                Ok((status, body)) if status.is_server_error() => {
                    failures.push(format!("after removal, {who} GET {path}: {status} {}", String::from_utf8_lossy(&body[..body.len().min(300)])));
                }
                Ok(_) => {}
                Err(timeout) => failures.push(format!("after removal, {who} {timeout}")),
            }
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
    // Every file-management endpoint (any method) is for administrators only.
    let mut files_endpoints = 0;
    for (path, item) in &api.paths.paths {
        if !path.starts_with("/api/admin/files") {
            continue;
        }
        for (method, op) in [(Method::GET, &item.get), (Method::POST, &item.post), (Method::PUT, &item.put), (Method::DELETE, &item.delete)] {
            if op.is_some() {
                files_endpoints += 1;
                let path = path.replace("{group}", &Uuid::new_v4().to_string());
                let (status, _) = send(&app, method.clone(), &path, plain, Some(serde_json::json!({}))).await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path} as an ordinary account");
            }
        }
    }
    assert!(files_endpoints >= 14, "{files_endpoints} file endpoints");

    pool.close().await;
    sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))).execute(&admin).await.unwrap();
}

/// A body for an operation, made from its schema in OpenAPI. `style` 0: every
/// field with a plausible value; 1: only required fields, empty or zero;
/// 2: every field at an extreme (huge, negative, very long); 3: nullable
/// and optional fields null.
fn sample(root: &serde_json::Value, schema: &serde_json::Value, style: u8, name: &str, depth: u8) -> serde_json::Value {
    use serde_json::{Value, json};
    if depth > 8 {
        return Value::Null;
    }
    if let Some(target) = schema["$ref"].as_str() {
        let key = target.rsplit('/').next().unwrap_or_default();
        return sample(root, &root["components"]["schemas"][key], style, name, depth + 1);
    }
    for of in ["oneOf", "anyOf"] {
        if let Some(options) = schema[of].as_array() {
            let options: Vec<&Value> = options.iter().filter(|o| o["type"] != "null").collect();
            let pick = if style == 2 { options.last() } else { options.first() };
            return pick.map_or(Value::Null, |o| sample(root, o, style, name, depth + 1));
        }
    }
    if let Some(parts) = schema["allOf"].as_array() {
        let mut all = serde_json::Map::new();
        for part in parts {
            if let Value::Object(fields) = sample(root, part, style, name, depth + 1) {
                all.extend(fields);
            }
        }
        return Value::Object(all);
    }
    if let Some(values) = schema["enum"].as_array() {
        return if style == 2 { values.last() } else { values.first() }.cloned().unwrap_or(Value::Null);
    }
    let types: Vec<&str> = match &schema["type"] {
        Value::String(t) => vec![t.as_str()],
        Value::Array(t) => t.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if style == 3 && types.contains(&"null") {
        return Value::Null;
    }
    match types.iter().find(|t| **t != "null").copied() {
        Some("object") => {
            let required: Vec<&str> = schema["required"].as_array().map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let mut out = serde_json::Map::new();
            for (field, inner) in schema["properties"].as_object().into_iter().flatten() {
                if style != 1 || required.contains(&field.as_str()) {
                    out.insert(field.clone(), sample(root, inner, style, field, depth + 1));
                }
            }
            Value::Object(out)
        }
        Some("array") if style == 1 || style == 3 => json!([]),
        Some("array") => json!([sample(root, &schema["items"], style, name.trim_end_matches('s'), depth + 1)]),
        Some("boolean") => json!(style != 1),
        Some("integer") => match (style, schema["format"].as_str()) {
            (2, Some("int64")) => json!(i64::MAX),
            (2, _) => json!(i32::MAX),
            (0, _) => json!(1),
            (3, _) => json!(-1),
            _ => json!(0),
        },
        Some("number") => [json!(1.5), json!(0.0), json!(1e308), json!(-1.0)][usize::from(style)].clone(),
        Some("string") => match schema["format"].as_str() {
            Some("uuid") if style == 2 => json!(Uuid::new_v4()),
            Some("uuid") => json!(id_for(&format!("{}s", name.trim_end_matches("_ids").trim_end_matches("_id")), name)),
            Some("date-time") if style == 2 => json!("9999-12-31T23:59:59Z"),
            Some("date-time") => json!("2026-01-01T00:00:00Z"),
            Some("date") if style == 2 => json!("9999-12-31"),
            Some("date") => json!("2026-01-01"),
            _ => match style {
                0 => json!("tekst"),
                2 => json!("ż'\"\\%_".repeat(2000)),
                3 => json!("a\u{0}b"),
                _ => json!(""),
            },
        },
        _ => json!({}),
    }
}

/// RES-003 and GAP-009 of the audit: the same walk over a server left at
/// schema 0049 (Faza 45) with a row in every table, and not only reading:
/// every operation that writes gets four bodies made from its own schema
/// (plausible, empty, extreme, with nulls), as an administrator and as an
/// ordinary account. Wrong input may be refused (4xx), never break (500).
#[tokio::test]
async fn every_endpoint_and_write_survives_data_of_schema_0049() {
    let Ok(url) = std::env::var("LISEK_TEST_DATABASE_URL") else {
        eprintln!("LISEK_TEST_DATABASE_URL not set; skipping the upgrade test");
        return;
    };
    let admin_options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
    let admin = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect_with(admin_options.clone()).await.unwrap();
    let name = format!("lisek_upgrade_{}", Uuid::new_v4().simple());
    sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(8)
        .connect_with(admin_options.database(&name).disable_statement_logging())
        .await
        .unwrap();
    lisek_db::run_migrations_to(&pool, SEED_SCHEMA).await.unwrap();
    sqlx::raw_sql(SEED).execute(&pool).await.unwrap();
    lisek_db::run_migrations_to(&pool, 49).await.unwrap();
    sqlx::raw_sql(SEED_0049).execute(&pool).await.expect("the seed fits schema 0049");
    // The seed really touches everything: a new table without a row in the
    // seeds belongs to a newer schema.
    let tables: Vec<String> = sqlx::query_scalar("SELECT relname::text FROM pg_class WHERE relkind = 'r' AND relnamespace = 'public'::regnamespace AND relname NOT LIKE '\\_%'").fetch_all(&pool).await.unwrap();
    assert!(tables.len() > 80, "{}", tables.len());
    for table in tables {
        let filled: bool = sqlx::query_scalar(AssertSqlSafe(format!("SELECT EXISTS (SELECT 1 FROM \"{table}\")"))).fetch_one(&pool).await.unwrap();
        assert!(filled, "{table} has no row in the seeds");
    }
    lisek_db::run_migrations(&pool).await.expect("the newest migrations apply over old data");

    let key = lisek_auth::secrets::SecretBox::generate_encoded_key();
    let state: SharedState = Arc::new(AppState::new(ServerMode::Ready(pool.clone()), lisek_auth::secrets::SecretBox::from_encoded_key(&key).unwrap()));
    // Faza 52: what was in the library before the upgrade is not news, and the
    // webhook of the older version is a target now, its address sealed.
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM event_queue").fetch_one(&pool).await.unwrap();
    assert_eq!(waiting, 0, "an upgrade announces nothing");
    crate::notify::adopt_old_webhooks(&state, &pool).await;
    let targets = lisek_db::notify::targets(&pool).await.unwrap();
    let old = targets.iter().find(|t| t.id.to_string() == "49000000-0000-4000-8000-000000000016").expect("the old webhook");
    assert_eq!((old.name.as_str(), old.service.as_str(), old.address_hint.as_str()), ("Stary", "webhook", "https://example.invalid/•••"));
    assert!(old.secret_sealed.starts_with("v1:"));
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM webhook_endpoints").fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0, "no address in plain text stays behind");
    let (router, api) = crate::routes::build(&state);
    let app: Router = router.with_state(state.clone());
    let spec = serde_json::to_value(&api).unwrap();

    // A new session for every request: writes may end or rename the accounts.
    let session = async |id: &str| -> String {
        sqlx::query("UPDATE users SET disabled = false, must_change_password = false, is_admin = (id = $1)").bind(ADMIN.parse::<Uuid>().unwrap()).execute(&pool).await.unwrap();
        let token = format!("upgrade-test-{}", Uuid::new_v4().simple());
        let expires = chrono::Utc::now() + chrono::Duration::days(1);
        lisek_db::create_session(&pool, id.parse().unwrap(), &lisek_auth::hash_session_token(&token), "web", "Test", "device-1", expires).await.unwrap();
        token
    };
    // Left out: what ends this process, goes to the network on purpose or
    // sets the server up; and streams with a body that is not JSON.
    let skipped = ["/api/admin/dashboard/restart", "/api/admin/dashboard/updates/check", "/api/setup/finish", "/api/setup/database/test"];
    let mut failures = Vec::new();
    let mut answered = std::collections::BTreeMap::<u16, usize>::new();
    let gets = get_paths(&api);
    for round in ["before", "after"] {
        for who in [ADMIN, PLAIN, FAZA8] {
            let token = session(who).await;
            for path in &gets {
                match get(&app, path, &token).await {
                    Ok((status, body)) if status.is_server_error() => {
                        failures.push(format!("{round} writes, {who} GET {path}: {status} {}", String::from_utf8_lossy(&body[..body.len().min(300)])));
                    }
                    Ok(_) => {}
                    Err(timeout) => failures.push(format!("{round} writes, {who} {timeout}")),
                }
            }
        }
        if round == "after" {
            break;
        }
        // Deleting comes last, or there would be nothing left to write to.
        for method in ["put", "patch", "post", "delete"] {
            for (path, item) in spec["paths"].as_object().unwrap() {
                let op = &item[method];
                if op.is_null() || skipped.contains(&path.as_str()) {
                    continue;
                }
                let concrete = concrete_path(path);
                let schema = &op["requestBody"]["content"]["application/json"]["schema"];
                for style in 0..if schema.is_null() { 1 } else { 4 } {
                    for who in [PLAIN, ADMIN] {
                        let token = session(who).await;
                        let body = (!schema.is_null()).then(|| sample(&spec, schema, style, "", 0));
                        let shown = body.as_ref().map(|b| b.to_string().chars().take(300).collect::<String>()).unwrap_or_default();
                        let call = send(&app, method.to_uppercase().parse().unwrap(), &concrete, &token, body);
                        let Ok((status, answer)) = tokio::time::timeout(Duration::from_secs(60), call).await else {
                            failures.push(format!("{who} {method} {concrete} {shown}: no answer in 60 s"));
                            continue;
                        };
                        *answered.entry(status.as_u16()).or_default() += 1;
                        // 502 to 504 are answers about another server (a
                        // provider, a channel list), not about this one.
                        if status == StatusCode::INTERNAL_SERVER_ERROR {
                            failures.push(format!("{who} {method} {concrete} {shown}: {}", String::from_utf8_lossy(&answer[..answer.len().min(300)])));
                        }
                    }
                }
            }
        }
    }
    eprintln!("writes over schema 0049: {answered:?}");
    assert!(answered.iter().filter(|(s, _)| **s < 300).map(|(_, n)| n).sum::<usize>() > 100, "not only refusals: {answered:?}");
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));

    pool.close().await;
    sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))).execute(&admin).await.unwrap();
}
