//! Faza 52 end to end: API keys, the bot API, events and notifications, over
//! the real router and a real database (opt-in, `LISEK_TEST_DATABASE_URL`).

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use lisek_db::PgPool;
use lisek_db::api_keys::KeyLimits;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, ConnectOptions};
use tower::ServiceExt;
use uuid::Uuid;

use crate::state::{AppState, ServerMode, SharedState};

/// One world at a time: the counters and caches of the server are the
/// process's, not the database's.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) struct World {
    _alone: tokio::sync::MutexGuard<'static, ()>,
    admin_pool: PgPool,
    name: String,
    pub pool: PgPool,
    pub state: SharedState,
    pub app: Router,
    pub api: utoipa::openapi::OpenApi,
    pub admin: String,
    pub user: String,
    pub user_id: Uuid,
}

pub(crate) struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.text()))
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn code(&self) -> String {
        self.json()["error_code"].as_str().unwrap_or_default().to_owned()
    }
}

impl World {
    /// `None`: no test database.
    pub async fn new() -> Option<World> {
        let Ok(url) = std::env::var("LISEK_TEST_DATABASE_URL") else {
            eprintln!("LISEK_TEST_DATABASE_URL not set; skipping");
            return None;
        };
        let alone = ONE_AT_A_TIME.lock().await;
        let options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
        let admin_pool = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect_with(options.clone()).await.unwrap();
        let name = format!("lisek_f52_{}", Uuid::new_v4().simple());
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}"))).execute(&admin_pool).await.unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new().max_connections(8).connect_with(options.database(&name).disable_statement_logging()).await.unwrap();
        lisek_db::run_migrations(&pool).await.unwrap();
        let mut tokens = Vec::new();
        let mut ids = Vec::new();
        for (name, admin) in [("szef", true), ("zuzia", false)] {
            let id: Uuid = sqlx::query_scalar("INSERT INTO users (username, password_hash, is_admin, must_change_password) VALUES ($1, 'x', $2, false) RETURNING id")
                .bind(name)
                .bind(admin)
                .fetch_one(&pool)
                .await
                .unwrap();
            let token = format!("f52-{name}-{}", Uuid::new_v4().simple());
            let expires = chrono::Utc::now() + chrono::Duration::days(1);
            lisek_db::create_session(&pool, id, &lisek_auth::hash_session_token(&token), "web", "Test", name, expires).await.unwrap();
            tokens.push(token);
            ids.push(id);
        }
        let key = lisek_auth::secrets::SecretBox::generate_encoded_key();
        let state: SharedState = Arc::new(AppState::new(ServerMode::Ready(pool.clone()), lisek_auth::secrets::SecretBox::from_encoded_key(&key).unwrap()));
        let (router, api) = crate::routes::build(&state);
        let app = router.with_state(state.clone());
        let user = tokens.pop().unwrap();
        let admin = tokens.pop().unwrap();
        Some(World { _alone: alone, admin_pool, name, pool, state, app, api, admin, user, user_id: ids[1] })
    }

    pub async fn close(self) {
        self.pool.close().await;
        sqlx::query(AssertSqlSafe(format!("DROP DATABASE {} WITH (FORCE)", self.name))).execute(&self.admin_pool).await.unwrap();
    }

    pub async fn call(&self, method: Method, uri: &str, headers: &[(&str, &str)], from: &str, body: Option<Value>) -> Reply {
        let mut request = Request::builder().method(method).uri(uri);
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        let mut request = request.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
        request.extensions_mut().insert(ConnectInfo(format!("{from}:9").parse::<SocketAddr>().unwrap()));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 8 << 20).await.map(|b| b.to_vec()).unwrap_or_default();
        Reply { status: parts.status, headers: parts.headers, body }
    }

    pub async fn as_admin(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        self.call(method, uri, &[("authorization", &format!("LisekMovie Token={}", self.admin))], "127.0.0.1", body).await
    }

    pub async fn bot(&self, key: &str, uri: &str) -> Reply {
        self.call(Method::GET, uri, &[("x-lisek-api-key", key)], "127.0.0.1", None).await
    }

    /// A key made through the panel's endpoint.
    pub async fn key(&self, scopes: &[&str], limits: Value) -> String {
        let r = self.as_admin(Method::POST, "/api/admin/api-keys", Some(json!({"name": scopes.join("+"), "scopes": scopes, "limits": limits}))).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        r.json()["key"].as_str().unwrap().to_owned()
    }

    pub async fn library(&self, name: &str, kind: &str) -> Uuid {
        sqlx::query_scalar("INSERT INTO libraries (name, library_type, root_paths, first_scan_at) VALUES ($1, $2, $3, now() - interval '1 day') RETURNING id")
            .bind(name)
            .bind(kind)
            .bind(vec![std::env::temp_dir().display().to_string()])
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn film(&self, library: Uuid, title: &str, age: Option<i32>) -> Uuid {
        let mut metadata = json!({"year": 2020, "provider": "tmdb", "provider_data": {"overview": format!("Opis: {title}"), "genres": ["Dramat"], "rating": 7.5}});
        if let Some(age) = age {
            metadata["age_rating"] = age.into();
        }
        sqlx::query_scalar("INSERT INTO media_items (library_id, item_type, title, file_path, metadata, file_size, duration_seconds) VALUES ($1, 'movie', $2, $3, $4, 1000, 600) RETURNING id")
            .bind(library)
            .bind(title)
            .bind(format!("/tajne/{title}.mkv"))
            .bind(metadata)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn episode(&self, library: Uuid, series: &str, season: i32, episode: i32, age: Option<i32>) -> Uuid {
        let mut metadata = json!({"season": season, "episode": episode, "provider": "tmdb",
            "provider_data": {"overview": format!("Opis: {series}"), "genres": ["Komedia"], "episode": {"title": format!("Tytuł {episode}")}}});
        if let Some(age) = age {
            metadata["age_rating"] = age.into();
        }
        sqlx::query_scalar("INSERT INTO media_items (library_id, item_type, title, file_path, metadata, file_size) VALUES ($1, 'episode', $2, $3, $4, 500) RETURNING id")
            .bind(library)
            .bind(series)
            .bind(format!("/tajne/{series}/S{season:02}E{episode:02}.mkv"))
            .bind(metadata)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

const BOT_PATHS: &[(&str, &str)] = &[
    ("libraries:read", "/api/bot/libraries"),
    ("media:recent", "/api/bot/media/recent"),
    ("events:read", "/api/bot/events"),
    ("warnings:read", "/api/bot/warnings"),
    ("reports:read", "/api/bot/reports"),
    ("games:read", "/api/bot/games/leaderboard"),
    ("games:read", "/api/bot/games/records"),
    ("games:read", "/api/bot/games/summary"),
    ("games:read", "/api/bot/games/achievements"),
];

/// Every scope against every endpoint, the old keys, and what a key never opens.
#[tokio::test]
async fn a_scope_opens_its_own_endpoints_and_nothing_else() {
    let Some(w) = World::new().await else { return };
    // Every /api/bot path of the document is in the table above, or is a picture.
    let mut documented: Vec<&str> = w.api.paths.paths.keys().map(String::as_str).filter(|p| p.starts_with("/api/bot/") && !p.starts_with("/api/bot/images/") && *p != "/api/bot/events/stream").collect();
    documented.sort_unstable();
    let mut listed: Vec<&str> = BOT_PATHS.iter().map(|(_, p)| *p).collect();
    listed.sort_unstable();
    assert_eq!(documented, listed, "add the new endpoint to BOT_PATHS");
    for path in w.api.paths.paths.iter().filter(|(p, _)| p.starts_with("/api/bot/")) {
        assert!(path.1.post.is_none() && path.1.put.is_none() && path.1.delete.is_none() && path.1.patch.is_none(), "{} only reads", path.0);
    }

    for scope in lisek_db::api_keys::SCOPES {
        let key = w.key(&[scope], json!({"rate_limit": null})).await;
        for (needs, path) in BOT_PATHS {
            let r = w.bot(&key, path).await;
            if needs == scope {
                assert_eq!(r.status, StatusCode::OK, "{scope} {path}: {}", r.text());
                assert_eq!(r.json()["schema_version"], 1, "{path}");
                assert!(r.headers.contains_key("x-request-id") && r.headers.contains_key("etag"), "{path}");
                assert!(r.headers["cache-control"].to_str().unwrap().starts_with("private"), "{path}");
            } else {
                assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "missing_scope"), "{scope} {path}");
            }
            // The open stream needs the scope of the events.
            if *needs != "events:read" && scope == needs {
                assert_eq!(w.bot(&key, "/api/bot/events/stream").await.code(), "missing_scope", "{scope}");
            }
            // Never by address, never by a session.
            assert_eq!(w.call(Method::GET, &format!("{path}?key={key}"), &[], "127.0.0.1", None).await.code(), "missing_api_key", "{path}");
            assert_eq!(w.as_admin(Method::GET, path, None).await.code(), "missing_api_key", "{path}");
        }
        let stats = w.bot(&key, "/api/stats/summary").await.status;
        assert_eq!(stats, if *scope == "stats" { StatusCode::OK } else { StatusCode::UNAUTHORIZED }, "{scope}");
        let iptv = w.bot(&key, "/iptv/channels.m3u").await.status;
        assert_eq!(iptv, if *scope == "iptv" { StatusCode::OK } else { StatusCode::UNAUTHORIZED }, "{scope}");
        // A key is not an account: nothing of the panel or the catalogue.
        for path in ["/api/admin/api-keys", "/api/admin/dashboard/errors", "/api/media/home", "/api/libraries", "/api/auth/me", "/api/games/me", "/api/openapi.json"] {
            let r = w.bot(&key, path).await;
            assert!(matches!(r.status, StatusCode::UNAUTHORIZED | StatusCode::NOT_FOUND), "{scope} {path}: {}", r.status);
        }
    }
    assert_eq!(w.bot("lsk_nie_ma", "/api/bot/libraries").await.code(), "invalid_api_key");
    // Keys are the administrator's business.
    let zuzia = format!("LisekMovie Token={}", w.user);
    for (method, path) in [(Method::GET, "/api/admin/api-keys"), (Method::POST, "/api/admin/api-keys"), (Method::GET, "/api/admin/api-keys/00000000-0000-0000-0000-000000000000/usage")] {
        assert_eq!(w.call(method, path, &[("authorization", &zuzia)], "127.0.0.1", Some(json!({"name": "x"}))).await.status, StatusCode::FORBIDDEN, "{path}");
    }
    w.close().await;
}

/// A key made before Faza 52 (no limits in its row) works as it did.
#[tokio::test]
async fn old_keys_work_unchanged() {
    let Some(w) = World::new().await else { return };
    let (stats, iptv) = ("lsk_stary_stats", "lsk_stary_iptv");
    for (key, scopes) in [(stats, None), (iptv, Some(vec!["iptv".to_owned()]))] {
        // As the older server wrote them: only these columns.
        sqlx::query("INSERT INTO api_keys (name, token_hash, scopes) VALUES ($1, $2, COALESCE($3, '{stats}'))")
            .bind(key)
            .bind(lisek_auth::hash_session_token(key))
            .bind(scopes)
            .execute(&w.pool)
            .await
            .unwrap();
    }
    for _ in 0..80 {
        // Both headers, no limit of requests, from any address.
        assert_eq!(w.call(Method::GET, "/api/stats/summary", &[("x-lisek-stats-key", stats)], "203.0.113.9", None).await.status, StatusCode::OK);
    }
    assert_eq!(w.bot(stats, "/api/stats/summary").await.status, StatusCode::OK);
    assert_eq!(w.call(Method::GET, &format!("/iptv/channels.m3u?key={iptv}"), &[], "203.0.113.9", None).await.status, StatusCode::OK);
    assert_eq!(w.bot(stats, "/api/bot/libraries").await.code(), "missing_scope", "nothing new is opened");
    let keys = w.as_admin(Method::GET, "/api/admin/api-keys", None).await.json();
    for k in keys.as_array().unwrap() {
        assert_eq!((k["limits"]["libraries"].clone(), k["limits"]["rate_limit"].clone(), k["limits"]["expires_at"].clone()), (Value::Null, Value::Null, Value::Null));
    }
    let old = keys.as_array().unwrap().iter().find(|k| k["name"] == stats).unwrap();
    assert_eq!(old["requests_24h"], 82, "counted");
    assert_eq!(old["last_ip"], "127.0.0.x");
    // Renaming from an older panel (name only) changes nothing else.
    let id = old["id"].as_str().unwrap();
    assert_eq!(w.as_admin(Method::PUT, &format!("/api/admin/api-keys/{id}"), Some(json!({"name": "Nowa nazwa"}))).await.status, StatusCode::NO_CONTENT);
    let k = lisek_db::api_keys::get(&w.pool, id.parse().unwrap()).await.unwrap().unwrap();
    assert_eq!((k.name.as_str(), k.scopes.as_slice(), k.limits.rate_limit), ("Nowa nazwa", ["stats".to_owned()].as_slice(), None));
    w.close().await;
}

/// The IDOR test: a key of library A learns nothing of library B, a key
/// with an age limit nothing of what is above it — titles, counts, series
/// put together, pictures, warnings, reports, statistics.
#[tokio::test]
async fn a_limited_key_never_sees_past_its_limits() {
    let Some(w) = World::new().await else { return };
    let a = w.library("Jawna", "movies").await;
    let b = w.library("Ukryta", "movies").await;
    let shows = w.library("Seriale", "tv_shows").await;
    let music = w.library("Muzyka", "music").await;
    let open = w.film(a, "Lis i Pies", Some(7)).await;
    let adult = w.film(a, "Dla dorosłych", Some(18)).await;
    let unrated = w.film(a, "Bez oceny", None).await;
    let hidden = w.film(b, "Sekretny film", Some(7)).await;
    for n in 1..=3 {
        w.episode(shows, "Ranczo", 2, n, Some(if n == 3 { 18 } else { 7 })).await;
    }
    let artist: Uuid = sqlx::query_scalar("INSERT INTO music_artists (library_id, name, folded) VALUES ($1, 'Artysta', 'artysta') RETURNING id").bind(music).fetch_one(&w.pool).await.unwrap();
    sqlx::query("INSERT INTO music_albums (library_id, artist_id, title, folded, year) VALUES ($1, $2, 'Płyta', 'plyta', 1999)").bind(music).bind(artist).execute(&w.pool).await.unwrap();
    sqlx::query("UPDATE media_items SET file_state = 'missing', missing_since = now() WHERE id = $1").bind(hidden).execute(&w.pool).await.unwrap();
    let hidden2 = w.film(b, "Sekretny drugi", Some(7)).await;
    for (item, text) in [(open, "Nie gra /mnt/filmy/lis.mkv, mail a@b.pl"), (hidden2, "Sekretny problem"), (adult, "Problem dla dorosłych")] {
        sqlx::query("INSERT INTO bug_reports (id, user_id, description, category, media_id, server_version) VALUES (gen_random_uuid(), $1, $2, 'playback', $3, '1')").bind(w.user_id).bind(text).bind(item).execute(&w.pool).await.unwrap();
    }
    for (library, item, title) in [(b, Some(hidden2), "Sekretny drugi"), (a, Some(open), "Lis i Pies"), (a, None, "/tajne/osierocony.nfo")] {
        sqlx::query("INSERT INTO library_issues (fingerprint, kind, library_id, item_id, confidence, title) VALUES (gen_random_uuid()::text, 'missing_artwork', $1, $2, 'high', $3)").bind(library).bind(item).bind(title).execute(&w.pool).await.unwrap();
    }

    let read: Vec<&str> = BOT_PATHS.iter().map(|(s, _)| *s).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let everything = w.key(&read, json!({"rate_limit": null})).await;
    let only_a = w.key(&read, json!({"rate_limit": null, "libraries": [a]})).await;
    let children = w.key(&read, json!({"rate_limit": null, "max_age_rating": 12})).await;
    let children_and_unrated = w.key(&read, json!({"rate_limit": null, "max_age_rating": 12, "block_unrated": false})).await;
    let nothing = w.key(&read, json!({"rate_limit": null, "libraries": []})).await;

    let titles = |v: &Value| {
        let mut t: Vec<String> = v["items"].as_array().unwrap().iter().map(|i| i["title"].as_str().unwrap().to_owned()).collect();
        t.sort();
        t
    };
    let recent = "/api/bot/media/recent?limit=100";
    let all = w.bot(&everything, recent).await.json();
    assert_eq!(titles(&all), ["Bez oceny", "Dla dorosłych", "Lis i Pies", "Płyta", "Ranczo", "Sekretny drugi"], "a missing film is not news");
    let ranczo = all["items"].as_array().unwrap().iter().find(|i| i["title"] == "Ranczo").unwrap();
    assert_eq!((ranczo["type"].as_str(), ranczo["episodes_label"].as_str(), ranczo["episodes_total"].as_i64()), (Some("series"), Some("S02E01-E03"), Some(3)));
    assert_eq!(ranczo["episodes"][0]["title"], "Tytuł 1");
    let film = all["items"].as_array().unwrap().iter().find(|i| i["title"] == "Lis i Pies").unwrap();
    assert_eq!((film["overview"].as_str(), film["year"].as_i64(), film["rating"].as_f64(), film["genres"][0].as_str()), (Some("Opis: Lis i Pies"), Some(2020), Some(7.5), Some("Dramat")));
    assert_eq!(titles(&w.bot(&only_a, recent).await.json()), ["Bez oceny", "Dla dorosłych", "Lis i Pies"]);
    assert_eq!(titles(&w.bot(&only_a, &format!("{recent}&library={b}")).await.json()), Vec::<String>::new(), "asking for B gives nothing");
    let kids = w.bot(&children, recent).await.json();
    assert_eq!(titles(&kids), ["Lis i Pies", "Ranczo", "Sekretny drugi"]);
    let ranczo = kids["items"].as_array().unwrap().iter().find(|i| i["title"] == "Ranczo").unwrap();
    assert_eq!((ranczo["episodes_label"].as_str(), ranczo["episodes_total"].as_i64()), (Some("S02E01-E02"), Some(2)), "the third episode is not even counted");
    assert_eq!(titles(&w.bot(&children_and_unrated, recent).await.json()), ["Bez oceny", "Lis i Pies", "Płyta", "Ranczo", "Sekretny drugi"]);
    assert_eq!(titles(&w.bot(&nothing, recent).await.json()), Vec::<String>::new());

    // Pages: every entry once, whatever the size of the page.
    for flat in [false, true] {
        let mut seen = Vec::new();
        let mut uri = format!("/api/bot/media/recent?limit=2&flat={flat}");
        loop {
            let page = w.bot(&everything, &uri).await.json();
            seen.extend(page["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_owned()));
            let Some(next) = page["next_cursor"].as_str() else { break };
            uri = format!("/api/bot/media/recent?limit=2&flat={flat}&cursor={next}");
        }
        let unique: std::collections::HashSet<_> = seen.iter().collect();
        assert_eq!((seen.len(), unique.len()), if flat { (8, 8) } else { (6, 6) }, "{seen:?}");
    }
    assert_eq!(w.bot(&everything, "/api/bot/media/recent?type=movie,concert").await.json()["items"].as_array().unwrap().len(), 4);
    assert_eq!(w.bot(&everything, "/api/bot/media/recent?type=film").await.code(), "invalid_type");
    assert_eq!(w.bot(&everything, "/api/bot/media/recent?cursor=zepsuty").await.code(), "invalid_cursor");

    // Libraries and their counts.
    let libraries = |v: &Value| v["libraries"].as_array().unwrap().iter().map(|l| (l["name"].as_str().unwrap().to_owned(), l["items"].as_i64().unwrap())).collect::<Vec<_>>();
    let sorted = |mut v: Vec<(String, i64)>| { v.sort(); v };
    assert_eq!(sorted(libraries(&w.bot(&everything, "/api/bot/libraries").await.json())), [("Jawna".into(), 3), ("Muzyka".into(), 1), ("Seriale".into(), 1), ("Ukryta".into(), 2)]);
    assert_eq!(libraries(&w.bot(&only_a, "/api/bot/libraries").await.json()), [("Jawna".into(), 3)]);
    let kids = w.bot(&children, "/api/bot/libraries").await.json();
    assert_eq!(sorted(libraries(&kids)), [("Jawna".into(), 1), ("Muzyka".into(), 0), ("Seriale".into(), 1), ("Ukryta".into(), 2)]);
    let row = kids["libraries"].as_array().unwrap().iter().find(|l| l["name"] == "Jawna").unwrap();
    assert_eq!((row["size_bytes"].as_i64(), row["duration_seconds"].as_i64()), (Some(1000), Some(600)), "size and length of the visible film only");
    assert!(libraries(&w.bot(&nothing, "/api/bot/libraries").await.json()).is_empty());

    // Pictures: the same 404 for a hidden title and for one that is not there.
    for (key, id) in [(&only_a, hidden2), (&children, adult), (&children, unrated), (&everything, Uuid::new_v4()), (&everything, open)] {
        assert_eq!(w.bot(key, &format!("/api/bot/images/item/{id}")).await.code(), "not_found");
    }
    let config = crate::state::config_dir();
    let poster = lisek_metadata::image_cache::poster_cache_path(&config, open);
    std::fs::create_dir_all(poster.parent().unwrap()).unwrap();
    std::fs::write(&poster, b"\xff\xd8\xff\xe0jpeg").unwrap();
    assert_eq!(w.bot(&only_a, &format!("/api/bot/images/item/{open}")).await.status, StatusCode::OK);
    assert_eq!(w.bot(&nothing, &format!("/api/bot/images/item/{open}")).await.status, StatusCode::NOT_FOUND);
    std::fs::remove_file(&poster).unwrap();

    // Warnings and reports.
    let warnings = |v: &Value| v["warnings"].as_array().unwrap().iter().map(|x| (x["category"].as_str().unwrap().to_owned(), x["count"].as_i64().unwrap())).collect::<Vec<_>>();
    let all = w.bot(&everything, "/api/bot/warnings").await;
    assert_eq!(warnings(&all.json()), [("library_issues".into(), 3), ("missing_files".into(), 1)]);
    assert!(!all.text().contains("tajne") && all.text().contains("Sekretny film"), "{}", all.text());
    let only = w.bot(&only_a, "/api/bot/warnings").await;
    assert_eq!(warnings(&only.json()), [("library_issues".into(), 2)]);
    assert!(!only.text().contains("Sekretny"), "{}", only.text());
    assert_eq!(warnings(&w.bot(&children, "/api/bot/warnings").await.json()), [("library_issues".into(), 2), ("missing_files".into(), 1)], "a problem without a title has no rating");
    let reports = w.bot(&everything, "/api/bot/reports").await;
    assert_eq!(reports.json()["reports"].as_array().unwrap().len(), 3);
    for gone in ["zuzia", "/mnt", "a@b.pl"] {
        assert!(!reports.text().contains(gone), "{gone}: {}", reports.text());
    }
    let only = w.bot(&only_a, "/api/bot/reports").await;
    assert_eq!(only.json()["reports"].as_array().unwrap().len(), 2);
    assert!(!only.text().contains("Sekretny"));
    let kids = w.bot(&children, "/api/bot/reports").await;
    assert_eq!(kids.json()["reports"].as_array().unwrap().len(), 2);
    assert!(!kids.text().contains("dorosłych"));
    let trusted = w.key(&["reports:read", "warnings:read", "libraries:read", "media:recent"], json!({"show_paths": true, "show_report_authors": true})).await;
    let r = w.bot(&trusted, "/api/bot/reports").await.text();
    assert!(r.contains("zuzia") && r.contains("/mnt/filmy/lis.mkv") && !r.contains("a@b.pl"), "{r}");
    assert!(w.bot(&trusted, "/api/bot/media/recent").await.text().contains("/tajne/Lis i Pies.mkv"));
    assert!(!w.bot(&everything, "/api/bot/media/recent").await.text().contains("tajne"));

    // Statistics of a key limited to a library.
    let stats = w.key(&["stats"], json!({"libraries": [a]})).await;
    sqlx::query("INSERT INTO sessions (user_id, token_hash, client, device_name, device_id, expires_at) SELECT $1, 'nic', 'web', 'x', 'x', now() WHERE false").bind(w.user_id).execute(&w.pool).await.ok();
    assert_eq!(w.bot(&stats, "/api/stats/summary").await.status, StatusCode::OK);
    assert_eq!(w.bot(&stats, &format!("/api/stats/summary?library={b}")).await.status, StatusCode::OK);
    // Combinations nobody can honour are refused when the key is made.
    for (scopes, limits, code) in [
        (json!(["iptv", "media:recent"]), json!({"libraries": [a]}), "iptv_key_cannot_be_limited"),
        (json!(["stats"]), json!({"max_age_rating": 12}), "stats_key_cannot_have_age_limit"),
        (json!(["media:write"]), json!({}), "invalid_key_scopes"),
        (json!(["stats"]), json!({"allowed_ips": ["dom"]}), "invalid_key_addresses"),
    ] {
        assert_eq!(w.as_admin(Method::POST, "/api/admin/api-keys", Some(json!({"name": "x", "scopes": scopes, "limits": limits}))).await.code(), code);
    }
    w.close().await;
}

/// The end date, the addresses, the requests a minute, ETags, CORS, the audit.
#[tokio::test]
async fn a_key_has_an_end_a_place_and_a_pace() {
    let Some(w) = World::new().await else { return };
    let past = (chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339();
    let expired = w.key(&["libraries:read", "stats"], json!({"expires_at": past})).await;
    let r = w.bot(&expired, "/api/bot/libraries").await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::UNAUTHORIZED, "api_key_expired"));
    assert!(r.json()["message_pl"].as_str().unwrap().contains("wygasł"));
    assert_eq!(w.bot(&expired, "/api/stats/summary").await.code(), "api_key_expired");

    let home = w.key(&["libraries:read"], json!({"allowed_ips": ["10.0.0.0/8", "192.168.1.5"]})).await;
    let from = async |ip: &str, forwarded: Option<&str>| {
        let mut headers = vec![("x-lisek-api-key", home.as_str())];
        headers.extend(forwarded.map(|f| ("x-forwarded-for", f)));
        w.call(Method::GET, "/api/bot/libraries", &headers, ip, None).await
    };
    assert_eq!(from("10.1.2.3", None).await.status, StatusCode::OK);
    assert_eq!(from("192.168.1.5", None).await.status, StatusCode::OK);
    assert_eq!(from("192.168.1.6", None).await.code(), "ip_not_allowed");
    assert_eq!(from("203.0.113.1", Some("10.1.2.3")).await.code(), "ip_not_allowed", "a stranger's header is not believed");

    let slow = w.key(&["libraries:read"], json!({"rate_limit": 3})).await;
    for _ in 0..3 {
        assert_eq!(w.bot(&slow, "/api/bot/libraries").await.status, StatusCode::OK);
    }
    let r = w.bot(&slow, "/api/bot/libraries").await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
    assert!(r.headers["retry-after"].to_str().unwrap().parse::<u64>().unwrap() <= 20);

    // Nothing new costs a 304 without a body.
    let key = w.key(&["libraries:read"], json!({})).await;
    let first = w.bot(&key, "/api/bot/libraries").await;
    let etag = first.headers["etag"].to_str().unwrap().to_owned();
    let again = w.call(Method::GET, "/api/bot/libraries", &[("x-lisek-api-key", &key), ("if-none-match", &etag)], "127.0.0.1", None).await;
    assert_eq!((again.status, again.body.len()), (StatusCode::NOT_MODIFIED, 0));

    // A change is written down, the key itself nowhere.
    let list = w.as_admin(Method::GET, "/api/admin/api-keys", None).await;
    assert!(!list.text().contains(&key) && !list.text().contains(&lisek_auth::hash_session_token(&key)));
    let row = list.json().as_array().unwrap().iter().find(|k| k["requests_24h"] == 4 && k["errors_24h"] == 1).cloned().expect("the slow key's requests are counted");
    let id = row["id"].as_str().unwrap();
    let r = w.as_admin(Method::PUT, &format!("/api/admin/api-keys/{id}"), Some(json!({"name": "Bot", "scopes": ["media:recent"], "limits": {"max_age_rating": 16}}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.text());
    assert_eq!(w.bot(&slow, "/api/bot/libraries").await.code(), "missing_scope", "the same key, other rights, at once");
    let days = w.as_admin(Method::GET, &format!("/api/admin/api-keys/{id}/usage?days=3"), None).await.json();
    assert_eq!((days.as_array().unwrap().len(), days[2]["requests"].as_i64()), (3, Some(5)));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let audit: Vec<(String, String)> = sqlx::query_as("SELECT action, detail::text FROM admin_audit WHERE action LIKE 'api_key%'").fetch_all(&w.pool).await.unwrap();
    assert!(audit.iter().any(|(a, d)| a == "api_key_changed" && d.contains("media:recent") && d.contains("libraries:read")), "{audit:?}");
    assert!(audit.iter().all(|(_, d)| !d.contains("lsk_")));
    assert_eq!(w.as_admin(Method::DELETE, &format!("/api/admin/api-keys/{id}"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(w.bot(&slow, "/api/bot/media/recent").await.code(), "invalid_api_key");
    w.close().await;
}

/// The games: hidden players nowhere, pseudonyms when statistics are
/// anonymised, nothing that gives an answer of Lisie Oko away.
#[tokio::test]
async fn games_keep_who_hides_and_what_the_answer_is() {
    let Some(w) = World::new().await else { return };
    let library = w.library("Filmy", "movies").await;
    let answer = w.film(library, "Odpowiedź dnia", None).await;
    let hider: Uuid = sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ('ukryty', 'x') RETURNING id").fetch_one(&w.pool).await.unwrap();
    sqlx::query("UPDATE games SET enabled = true, leaderboard_enabled = true").execute(&w.pool).await.unwrap();
    sqlx::query("INSERT INTO game_user_settings (user_id, settings) VALUES ($1, '{\"hidden\": true}')").bind(hider).execute(&w.pool).await.unwrap();
    for (user, game, level, mode, score) in [(w.user_id, "flappy-fox", "hard", "classic", 87), (hider, "flappy-fox", "hard", "classic", 90), (w.user_id, "lisie-oko", "daily", "daily", 900)] {
        sqlx::query("INSERT INTO game_scores (game_key, user_id, score, difficulty, mode, verified, meta) VALUES ($1, $2, $3, $4, $5, true, $6)")
            .bind(game).bind(user).bind(score).bind(level).bind(mode).bind(json!({"answer": answer, "title": "Odpowiedź dnia"})).execute(&w.pool).await.unwrap();
        sqlx::query("INSERT INTO game_stats_daily (day, game_key, difficulty, user_id, runs, seconds, best) VALUES (current_date, $1, $2, $3, 2, 60, $4) ON CONFLICT DO NOTHING").bind(game).bind(level).bind(user).bind(score).execute(&w.pool).await.unwrap();
    }
    sqlx::query("INSERT INTO game_daily (day, idx, item_id, thumb, difficulty) VALUES (current_date, 1, $1, 3, 'easy')").bind(answer).execute(&w.pool).await.unwrap();
    sqlx::query("INSERT INTO game_achievements (user_id, achievement) VALUES ($1, 'flappy_nightmare_100'), ($2, 'flappy_nightmare_100')").bind(w.user_id).bind(hider).execute(&w.pool).await.unwrap();
    let key = w.key(&["games:read"], json!({"rate_limit": null})).await;
    let mut everything = String::new();
    for path in ["leaderboard", "leaderboard?period=today&game=lisie-oko", "records", "summary", "achievements"] {
        let r = w.bot(&key, &format!("/api/bot/games/{path}")).await;
        assert_eq!(r.status, StatusCode::OK, "{path}: {}", r.text());
        everything += &r.text();
    }
    for secret in ["ukryty", "Odpowied", &answer.to_string(), &hider.to_string(), "thumb"] {
        assert!(!everything.contains(secret), "{secret} in {everything}");
    }
    let records = w.bot(&key, "/api/bot/games/records").await.json();
    let flappy = records["records"].as_array().unwrap().iter().find(|r| r["game"] == "flappy-fox").unwrap();
    assert_eq!((flappy["player"].as_str(), flappy["score"].as_i64()), (Some("zuzia"), Some(87)));
    let summary = w.bot(&key, "/api/bot/games/summary").await.json();
    assert_eq!(summary["players"], 2, "counted, not named");
    let rare = w.bot(&key, "/api/bot/games/achievements").await.json();
    assert_eq!((rare["achievements"].as_array().unwrap().len(), rare["achievements"][0]["tier"].as_str()), (1, Some("legendary")));
    assert!(rare["achievements"][0]["name_pl"].is_string());
    sqlx::query("INSERT INTO server_settings (id, stats_anonymize) VALUES (true, true) ON CONFLICT (id) DO UPDATE SET stats_anonymize = true").execute(&w.pool).await.unwrap();
    for path in ["leaderboard", "records", "achievements"] {
        let r = w.bot(&key, &format!("/api/bot/games/{path}")).await.text();
        assert!(!r.contains("zuzia") && r.contains("Użytkownik "), "{path}: {r}");
    }
    assert_eq!(w.bot(&key, "/api/bot/games/leaderboard?period=rok").await.code(), "invalid_period");
    w.close().await;
}

/// The limits of a key made without any are the documented defaults.
#[test]
fn a_new_key_has_sixty_requests_a_minute() {
    assert_eq!(KeyLimits::default().rate_limit, Some(60));
}

// --- Point 2: events --------------------------------------------------------------------------------

impl World {
    /// One round of the assembler, `seconds` from now.
    async fn round(&self, seconds: i64) -> Vec<lisek_db::events::Event> {
        crate::events::assemble(&self.pool, chrono::Utc::now() + chrono::Duration::seconds(seconds)).await.unwrap()
    }

    async fn sql(&self, text: &str) {
        sqlx::raw_sql(AssertSqlSafe(text.to_owned())).execute(&self.pool).await.unwrap_or_else(|e| panic!("{e}: {text}"));
    }

    /// A scan of `library` that is running.
    async fn scan(&self, library: Uuid) -> Uuid {
        sqlx::query_scalar("INSERT INTO scan_jobs (library_id, status, phase, started_at) VALUES ($1, 'running', 'enriching', now()) RETURNING id").bind(library).fetch_one(&self.pool).await.unwrap()
    }

    async fn scan_done(&self, job: Uuid) {
        sqlx::query("UPDATE scan_jobs SET status = 'completed', phase = 'done', files_found = 3, finished_at = now() WHERE id = $1").bind(job).execute(&self.pool).await.unwrap();
    }
}

fn told(events: &[lisek_db::events::Event]) -> Vec<(String, String, String)> {
    let mut out: Vec<_> = events
        .iter()
        .map(|e| {
            let p = &e.payload;
            (p["change"].as_str().unwrap_or(&e.kind).to_owned(), p["item"]["title"].as_str().unwrap_or_default().to_owned(), p["episodes_label"].as_str().unwrap_or_default().to_owned())
        })
        .collect();
    out.sort();
    out
}

fn is(change: &str, title: &str, label: &str) -> (String, String, String) {
    (change.into(), title.into(), label.into())
}

#[tokio::test]
async fn episodes_of_one_window_are_one_event() {
    let Some(w) = World::new().await else { return };
    let shows = w.library("Seriale", "tv_shows").await;
    let films = w.library("Filmy", "movies").await;
    for n in [2, 1, 3] {
        w.episode(shows, "Ranczo", 2, n, Some(7)).await;
    }
    assert!(w.round(30).await.is_empty(), "the window is still open");
    let events = w.round(100).await;
    assert_eq!(told(&events), [is("new_series", "Ranczo", "S02E01-E03")]);
    let p = &events[0].payload;
    assert_eq!((p["episodes_total"].as_i64(), p["seasons"].clone(), p["episodes"][0]["title"].as_str()), (Some(3), json!([2]), Some("Tytuł 1")));
    assert_eq!((p["item"]["overview"].as_str(), p["item"]["library"]["name"].as_str(), events[0].age_rating, events[0].titled), (Some("Opis: Ranczo"), Some("Seriale"), Some(7), true));
    assert!(w.round(200).await.is_empty(), "told once");
    // The next episode, the next season, several titles at once.
    w.episode(shows, "Ranczo", 2, 4, Some(7)).await;
    assert_eq!(told(&w.round(100).await), [is("new_episodes", "Ranczo", "S02E04")]);
    w.episode(shows, "Ranczo", 3, 1, Some(7)).await;
    w.episode(shows, "Alternatywy 4", 1, 1, None).await;
    w.film(films, "Lis", Some(12)).await;
    let events = w.round(100).await;
    assert_eq!(told(&events), [is("new", "Lis", ""), is("new_season", "Ranczo", "S03E01"), is("new_series", "Alternatywy 4", "S01E01")]);
    assert!(events.windows(2).all(|e| e[0].id < e[1].id));
    w.close().await;
}

#[tokio::test]
async fn a_flood_and_a_first_scan_are_one_summary_or_nothing() {
    let Some(w) = World::new().await else { return };
    let films = w.library("Filmy", "movies").await;
    for n in 0..30 {
        w.film(films, &format!("Film {n:02}"), Some(if n < 10 { 18 } else { 7 })).await;
    }
    let events = w.round(100).await;
    assert_eq!(events.len(), 1);
    let p = &events[0].payload;
    assert_eq!((p["change"].as_str(), p["total"].as_i64(), p["first_scan"].as_bool(), p["newest"].as_array().unwrap().len()), (Some("summary"), Some(30), Some(false), 25));
    assert_eq!(p["newest"][0]["item"]["title"], "Film 29", "the newest first");

    // A new library: not a word about its titles, one about its scan.
    let fresh = |name: &'static str| {
        let w = &w;
        async move {
            let id = w.library(name, "movies").await;
            sqlx::query("UPDATE libraries SET first_scan_at = NULL WHERE id = $1").bind(id).execute(&w.pool).await.unwrap();
            let job = w.scan(id).await;
            for n in 0..3 {
                w.film(id, &format!("{name} {n}"), None).await;
            }
            (id, job)
        }
    };
    let (id, job) = fresh("Nowa").await;
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM event_queue").fetch_one(&w.pool).await.unwrap(), 1, "one row stands for the whole first scan");
    assert!(w.round(9000).await.is_empty(), "still scanning");
    lisek_db::scan_jobs::first_scan_done(&w.pool, id).await.unwrap();
    w.scan_done(job).await;
    let events = w.round(0).await;
    assert_eq!(told(&events), [is("library.scan_completed", "", "")]);
    let p = &events[0].payload;
    assert_eq!((p["first_scan"].as_bool(), p["added"].as_i64(), p["files"].as_i64(), p["status"].as_str()), (Some(true), Some(3), Some(3), Some("completed")));
    // The same with the setting off: one summary, however few titles.
    w.sql("UPDATE event_settings SET skip_first_scan = false").await;
    let (id, job) = fresh("Druga").await;
    lisek_db::scan_jobs::first_scan_done(&w.pool, id).await.unwrap();
    w.scan_done(job).await;
    let events = w.round(0).await;
    let summary = events.iter().find(|e| e.kind == "media.added").unwrap();
    assert_eq!((summary.payload["first_scan"].as_bool(), summary.payload["total"].as_i64(), summary.payload["library"]["name"].as_str()), (Some(true), Some(3), Some("Druga")));
    // The next title of that library is ordinary news.
    w.film(id, "Potem", None).await;
    assert_eq!(told(&w.round(100).await), [is("new", "Potem", "")]);
    w.close().await;
}

#[tokio::test]
async fn the_same_title_is_news_once_and_a_change_undone_never() {
    let Some(w) = World::new().await else { return };
    let films = w.library("Filmy", "movies").await;
    let shows = w.library("Seriale", "tv_shows").await;
    let lis = w.film(films, "Lis", None).await;
    w.episode(shows, "Ranczo", 1, 1, None).await;
    assert_eq!(w.round(100).await.len(), 2);
    // The same file again after it was removed; another file of the same episode.
    sqlx::query("DELETE FROM media_items WHERE id = $1").bind(lis).execute(&w.pool).await.unwrap();
    w.film(films, "Lis", None).await;
    sqlx::query("INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ($1, 'episode', 'Ranczo', '/inny/plik.mkv', '{\"season\": 1, \"episode\": 1}')").bind(shows).execute(&w.pool).await.unwrap();
    assert!(w.round(100).await.is_empty());
    // A title from before the events existed, under a new file name.
    w.sql("DELETE FROM event_seen").await;
    sqlx::query("INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ($1, 'movie', 'Lis', '/inny/lis.mkv', '{\"year\": 2020}')").bind(films).execute(&w.pool).await.unwrap();
    assert!(w.round(100).await.is_empty(), "a renamed file is not a new film");
    // New details of a title are not a new title.
    w.sql("UPDATE media_items SET metadata = metadata || '{\"x\": 1}'").await;
    assert!(w.round(100).await.is_empty());
    // What was not committed did not happen.
    let mut tx = w.pool.begin().await.unwrap();
    sqlx::query("INSERT INTO media_items (library_id, item_type, title, file_path) VALUES ($1, 'movie', 'Niebyły', '/niebyly.mkv')").bind(films).execute(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert!(w.round(100).await.is_empty());
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM event_queue WHERE kind <> 'tally'").fetch_one(&w.pool).await.unwrap(), 0);
    w.close().await;
}

#[tokio::test]
async fn new_titles_wait_for_their_details_but_not_forever() {
    let Some(w) = World::new().await else { return };
    let films = w.library("Filmy", "movies").await;
    let job = w.scan(films).await;
    let id: Uuid = sqlx::query_scalar("INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ($1, 'movie', 'lis.2020', '/lis.mkv', '{}') RETURNING id").bind(films).fetch_one(&w.pool).await.unwrap();
    assert!(w.round(200).await.is_empty(), "past the window, no details yet");
    sqlx::query("UPDATE media_items SET title = 'Lis', metadata = '{\"provider\": \"tmdb\", \"provider_data\": {\"overview\": \"Opis\"}}' WHERE id = $1").bind(id).execute(&w.pool).await.unwrap();
    let events = w.round(200).await;
    assert_eq!((told(&events), events[0].payload["item"]["overview"].as_str()), (vec![is("new", "Lis", "")], Some("Opis")));
    sqlx::query("INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ($1, 'movie', 'bez.opisu', '/bez.mkv', '{}')").bind(films).execute(&w.pool).await.unwrap();
    assert!(w.round(299).await.is_empty());
    assert_eq!(told(&w.round(301).await), [is("new", "bez.opisu", "")], "after five minutes with what there is");
    // Without a scan nobody will bring the details: no waiting.
    w.scan_done(job).await;
    sqlx::query("INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ($1, 'movie', 'od.razu', '/r.mkv', '{}')").bind(films).execute(&w.pool).await.unwrap();
    assert!(told(&w.round(100).await).contains(&is("new", "od.razu", "")));
    w.close().await;
}

#[tokio::test]
async fn reuploads_and_missing_files() {
    let Some(w) = World::new().await else { return };
    let films = w.library("Filmy", "movies").await;
    let waiting: Uuid = sqlx::query_scalar(
        "INSERT INTO reupload_expectations (group_id, library_id, scope, item_type, title, old_path, mode, expires_at) VALUES (gen_random_uuid(), $1, 'movie', 'movie', 'Lis', '/stary.avi', 'delete_file', now() + interval '7 days') RETURNING id",
    ).bind(films).fetch_one(&w.pool).await.unwrap();
    let job = w.scan(films).await;
    let new = w.film(films, "Lis", None).await;
    assert!(w.round(400).await.is_empty(), "the scan may still say that it is a re-upload");
    let change = json!({"before": {"height": 480, "size": 700, "video_codec": "mpeg4", "fingerprint": "700:tajny"}, "after": {"height": 1080, "size": 4000, "video_codec": "hevc"}});
    assert!(lisek_db::files::fulfil(&w.pool, &lisek_db::files::Fulfil { expectation: waiting, item_id: new, change, states: &[], collections: &[], playlists: &[], now: chrono::Utc::now() }).await.unwrap());
    w.scan_done(job).await;
    let events = w.round(100).await;
    assert_eq!(told(&events), [is("library.scan_completed", "", ""), is("reuploaded", "Lis", "")], "a re-upload, not a new film");
    let p = &events.iter().find(|e| e.kind == "media.reuploaded").unwrap().payload;
    assert_eq!((p["reupload"]["before"]["height"].as_i64(), p["reupload"]["after"]["video_codec"].as_str()), (Some(480), Some("hevc")));
    assert!(!p.to_string().contains("tajny"));

    let other = w.film(films, "Pies", None).await;
    assert_eq!(w.round(100).await.len(), 1);
    let state = async |id: Uuid, state: Option<&str>| {
        sqlx::query("UPDATE media_items SET file_state = $2 WHERE id = $1").bind(id).bind(state).execute(&w.pool).await.unwrap();
    };
    state(new, Some("suspect")).await;
    assert!(w.round(100).await.is_empty(), "a suspicion is not news");
    state(new, Some("missing")).await;
    state(other, Some("missing")).await;
    state(other, None).await;
    assert_eq!(told(&w.round(100).await), [is("missing", "Lis", "")], "a file away for a moment is not news");
    state(new, None).await;
    assert_eq!(told(&w.round(100).await), [is("restored", "Lis", "")]);
    w.close().await;
}

/// Rounds that overlap (two processes, a restart) neither lose nor repeat.
#[tokio::test]
async fn a_restart_in_the_middle_of_a_window() {
    let Some(w) = World::new().await else { return };
    let shows = w.library("Seriale", "tv_shows").await;
    w.episode(shows, "Ranczo", 1, 1, None).await;
    assert!(w.round(10).await.is_empty());
    // The old process is gone; the new one finds the row in the database.
    w.episode(shows, "Ranczo", 1, 2, None).await;
    let now = chrono::Utc::now() + chrono::Duration::seconds(100);
    let rounds = futures_util::future::join_all((0..6).map(|_| crate::events::assemble(&w.pool, now))).await;
    let events: Vec<_> = rounds.into_iter().flat_map(|r| r.unwrap()).collect();
    assert_eq!(told(&events), [is("new_series", "Ranczo", "S01E01-E02")]);
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM events").fetch_one(&w.pool).await.unwrap(), 1);
    w.close().await;
}

#[tokio::test]
async fn warnings_reports_scans_and_the_server() {
    let Some(w) = World::new().await else { return };
    let films = w.library("Filmy", "movies").await;
    let lis = w.film(films, "Lis", Some(18)).await;
    w.round(100).await;
    for (print, item, title, confidence) in [("a", Some(lis), "Lis", "high"), ("b", None, "/tajne/x.nfo", "medium"), ("c", None, "Luka", "info")] {
        sqlx::query("INSERT INTO library_issues (fingerprint, kind, library_id, item_id, confidence, title) VALUES ($1, 'missing_artwork', $2, $3, $4, $5)").bind(print).bind(films).bind(item).bind(confidence).bind(title).execute(&w.pool).await.unwrap();
    }
    let events = w.round(100).await;
    assert_eq!(events.len(), 1, "one warning for the library and the kind");
    let p = &events[0].payload;
    assert_eq!((events[0].kind.as_str(), p["count"].as_i64(), p["kind"].as_str()), ("warning.opened", Some(2), Some("missing_artwork")));
    // The same problem after the next scans, and after it came back.
    w.sql("UPDATE library_issues SET last_seen_at = now()").await;
    w.sql("UPDATE library_issues SET status = 'fixed'").await;
    w.sql("UPDATE library_issues SET status = 'open'").await;
    assert!(w.round(100).await.is_empty());

    sqlx::query("INSERT INTO bug_reports (id, user_id, description, category, media_id, server_version) VALUES (gen_random_uuid(), $1, 'Zacina /mnt/a/b.mkv, pisz a@b.pl', 'playback', $2, '1')").bind(w.user_id).bind(lis).execute(&w.pool).await.unwrap();
    let events = w.round(0).await;
    assert_eq!(events[0].payload["item"]["title"], "Lis");
    let text = events[0].payload.to_string();
    assert!(!text.contains("zuzia") && !text.contains(&w.user_id.to_string()) && !text.contains("/mnt") && !text.contains("a@b.pl"), "{text}");

    // What a scan changed and removed.
    let job = w.scan(films).await;
    let gone = w.film(films, "Do usunięcia", None).await;
    sqlx::query("UPDATE media_items SET file_size = file_size + 1 WHERE id = $1").bind(lis).execute(&w.pool).await.unwrap();
    sqlx::query("DELETE FROM media_items WHERE id = $1").bind(gone).execute(&w.pool).await.unwrap();
    w.film(films, "Nowy", None).await;
    w.scan_done(job).await;
    let events = w.round(0).await;
    let p = &events.iter().find(|e| e.kind == "library.scan_completed").unwrap().payload;
    assert_eq!((p["added"].as_i64(), p["changed"].as_i64(), p["removed"].as_i64(), p["first_scan"].as_bool()), (Some(1), Some(1), Some(1), Some(false)));
    w.round(100).await;

    // A folder that stopped answering: after a while, once, and again only after it came back.
    sqlx::query("UPDATE libraries SET root_paths = ARRAY['/nie/ma/takiego'] WHERE id = $1").bind(films).execute(&w.pool).await.unwrap();
    crate::bot::forget_folders();
    crate::events::watch_folders(&w.pool).await.unwrap();
    assert!(w.round(0).await.is_empty(), "it may be a moment");
    w.sql("UPDATE event_state SET at = now() - interval '10 minutes' WHERE key LIKE 'storage:%'").await;
    for _ in 0..3 {
        crate::events::watch_folders(&w.pool).await.unwrap();
    }
    let events = w.round(0).await;
    assert_eq!(events.len(), 1);
    assert_eq!((events[0].payload["category"].as_str(), events[0].payload["level"].as_str()), (Some("storage_unavailable"), Some("error")));
    crate::events::watch_folders(&w.pool).await.unwrap();
    assert!(w.round(0).await.is_empty());
    let key = w.key(&["warnings:read", "libraries:read"], json!({})).await;
    let warnings = w.bot(&key, "/api/bot/warnings").await;
    assert!(warnings.json()["warnings"].as_array().unwrap().iter().any(|x| x["category"] == "storage_unavailable") && !warnings.text().contains("/nie/ma"));
    assert_eq!(w.bot(&key, "/api/bot/libraries").await.json()["libraries"][0]["available"], false);
    sqlx::query("UPDATE libraries SET root_paths = $1").bind(vec![std::env::temp_dir().display().to_string()]).execute(&w.pool).await.unwrap();
    crate::bot::forget_folders();
    w.close().await;
}

#[tokio::test]
async fn the_feed_has_no_holes_and_keeps_to_the_limits_of_the_key() {
    let Some(w) = World::new().await else { return };
    let a = w.library("Jawna", "movies").await;
    let b = w.library("Ukryta", "movies").await;
    w.film(a, "Przed botem", None).await;
    w.round(100).await;
    let free = json!({"rate_limit": null});
    let key = w.key(&["events:read"], free.clone()).await;
    // The first question gives the place to start from, not the history.
    let first = w.bot(&key, "/api/bot/events").await.json();
    assert_eq!((first["events"].as_array().unwrap().len(), first["has_more"].as_bool()), (0, Some(false)));
    let start = first["next_cursor"].as_str().unwrap().to_owned();
    assert_eq!(w.bot(&key, "/api/bot/events?since_time=2020-01-01T00:00:00Z").await.json()["events"].as_array().unwrap().len(), 1, "unless asked for");

    for n in 0..7 {
        w.film(if n % 2 == 0 { a } else { b }, &format!("Film {n}"), Some(if n == 4 { 18 } else { 7 })).await;
        w.round(100).await;
    }
    sqlx::query("INSERT INTO bug_reports (id, description, category, server_version) VALUES (gen_random_uuid(), 'x', 'other', '1')").execute(&w.pool).await.unwrap();
    w.round(0).await;
    let read = async |key: &str, extra: &str| {
        let (mut titles, mut cursor, mut last) = (Vec::new(), start.clone(), 0i64);
        for _ in 0..50 {
            let page = w.bot(key, &format!("/api/bot/events?since={cursor}&limit=2{extra}")).await.json();
            for e in page["events"].as_array().unwrap() {
                let id: i64 = e["id"].as_str().unwrap().parse().unwrap();
                assert!(id > last, "rising");
                last = id;
                titles.push(e["payload"]["item"]["title"].as_str().map_or_else(|| e["type"].as_str().unwrap().to_owned(), str::to_owned));
            }
            cursor = page["next_cursor"].as_str().unwrap().to_owned();
            if page["has_more"] == false {
                break;
            }
        }
        (titles, cursor)
    };
    let (titles, end) = read(&key, "").await;
    assert_eq!(titles, (0..7).map(|n| format!("Film {n}")).collect::<Vec<_>>(), "everything once; no report without its scope");
    assert_eq!(w.bot(&key, &format!("/api/bot/events?since={end}")).await.json()["next_cursor"], end.as_str(), "the end stays the end");
    let reports = w.key(&["events:read", "reports:read"], free.clone()).await;
    assert_eq!(read(&reports, "").await.0.last().unwrap(), "report.created");
    assert_eq!(read(&reports, "&types=report.created").await.0, ["report.created"]);
    assert_eq!(read(&key, "&types=report.created").await.0, Vec::<String>::new());
    let only_a = w.key(&["events:read", "reports:read"], json!({"rate_limit": null, "libraries": [a]})).await;
    assert_eq!(read(&only_a, "").await.0, ["Film 0", "Film 2", "Film 4", "Film 6"]);
    let kids = w.key(&["events:read"], json!({"rate_limit": null, "max_age_rating": 12})).await;
    assert_eq!(read(&kids, "").await.0, ["Film 0", "Film 1", "Film 2", "Film 3", "Film 5", "Film 6"]);
    assert!(!w.bot(&key, "/api/bot/events?since=0").await.text().contains("tajne"), "no paths");
    let paths = w.key(&["events:read"], json!({"show_paths": true})).await;
    assert!(w.bot(&paths, "/api/bot/events?since=0").await.text().contains("/tajne/Film 0.mkv"));

    for (uri, status, code) in [("since=abc", 400, "invalid_cursor"), ("since=-1", 400, "invalid_cursor"), ("since=99999999", 410, "cursor_expired"), ("since=0&types=media.usunieto", 400, "invalid_type")] {
        let r = w.bot(&key, &format!("/api/bot/events?{uri}")).await;
        assert_eq!((r.status.as_u16(), r.code().as_str()), (status, code), "{uri}");
    }
    // Events past their time go; an older cursor is told so, a younger one works.
    w.sql("UPDATE events SET at = now() - interval '40 days' WHERE id <= (SELECT min(id) + 3 FROM events)").await;
    assert_eq!(lisek_db::events::prune(&w.pool, 30).await.unwrap(), 4);
    let r = w.bot(&key, &format!("/api/bot/events?since={start}")).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::GONE, "cursor_expired"));
    assert!(r.json()["message_pl"].as_str().unwrap().contains("since_time"));
    assert_eq!(w.bot(&key, "/api/bot/events?since_time=2020-01-01T00:00:00Z").await.json()["events"].as_array().unwrap().len(), 4);
    assert_eq!(w.bot(&key, &format!("/api/bot/events?since={end}")).await.status, StatusCode::OK);
    // Everything removed: the place in the stream is still known.
    w.sql("UPDATE events SET at = now() - interval '40 days'").await;
    lisek_db::events::prune(&w.pool, 30).await.unwrap();
    let now = w.bot(&key, "/api/bot/events").await.json()["next_cursor"].as_str().unwrap().parse::<i64>().unwrap();
    assert!(now >= end.parse::<i64>().unwrap());
    w.close().await;
}

#[tokio::test]
async fn an_open_stream_brings_events_as_they_happen() {
    use futures_util::StreamExt;
    let Some(w) = World::new().await else { return };
    let films = w.library("Filmy", "movies").await;
    let key = w.key(&["events:read"], json!({"rate_limit": null})).await;
    w.film(films, "Pierwszy", None).await;
    let first = w.round(100).await[0].id;
    let open = async |last: Option<i64>| {
        let mut request = Request::builder().uri("/api/bot/events/stream").header("x-lisek-api-key", &key);
        if let Some(id) = last {
            request = request.header("last-event-id", id.to_string());
        }
        let mut request = request.body(Body::empty()).unwrap();
        request.extensions_mut().insert(ConnectInfo("127.0.0.1:9".parse::<SocketAddr>().unwrap()));
        w.app.clone().oneshot(request).await.unwrap()
    };
    let read = async |body: &mut axum::body::BodyDataStream| {
        let part = tokio::time::timeout(std::time::Duration::from_secs(10), body.next()).await.expect("something within 10 s");
        part.map(|p| String::from_utf8(p.unwrap().to_vec()).unwrap())
    };
    // From the last id received: what was missed, then what comes.
    let response = open(Some(first - 1)).await;
    assert_eq!((response.status(), response.headers()["content-type"].to_str().unwrap()), (StatusCode::OK, "text/event-stream"));
    let mut body = response.into_body().into_data_stream();
    let text = read(&mut body).await.unwrap();
    assert!(text.contains("Pierwszy") && text.contains("event: media.added") && text.contains(&format!("id: {first}")), "{text}");
    w.film(films, "Drugi", None).await;
    let (text, _) = tokio::join!(read(&mut body), async {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        w.round(100).await
    });
    assert!(text.unwrap().contains("Drugi"));
    // Three streams of one key at once; a closed one frees its place.
    let (second, third) = (open(None).await, open(None).await);
    assert_eq!((second.status(), third.status()), (StatusCode::OK, StatusCode::OK));
    assert_eq!(open(None).await.status(), StatusCode::TOO_MANY_REQUESTS);
    drop(third);
    assert_eq!(open(None).await.status(), StatusCode::OK);
    drop(second);
    // A revoked key ends its streams with the next event.
    w.sql("DELETE FROM api_keys").await;
    w.film(films, "Trzeci", None).await;
    let (end, _) = tokio::join!(read(&mut body), async {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        w.round(100).await
    });
    assert_eq!(end, None);
    w.close().await;
}

// --- Point 4: games -----------------------------------------------------------------------------------

impl World {
    async fn player(&self, name: &str) -> Uuid {
        sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ($1, 'x') RETURNING id").bind(name).fetch_one(&self.pool).await.unwrap()
    }

    /// A score as the server saves it after checking the run.
    async fn score(&self, user: Uuid, (game, level, mode): (&str, &str, &str), score: i32, verified: bool, meta: Value) -> Uuid {
        sqlx::query_scalar("INSERT INTO game_scores (user_id, game_key, difficulty, mode, score, verified, meta) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id")
            .bind(user).bind(game).bind(level).bind(mode).bind(score).bind(verified).bind(meta).fetch_one(&self.pool).await.unwrap()
    }

    async fn flappy(&self, user: Uuid, score: i32) -> Uuid {
        self.score(user, ("flappy-fox", "hard", "classic"), score, true, json!({})).await
    }

    /// The payloads of `kind` as a key without limits sees them.
    async fn seen(&self, key: &str, kind: &str) -> Vec<Value> {
        let page = self.bot(key, &format!("/api/bot/events?since=0&limit=200&types={kind}")).await.json();
        page["events"].as_array().unwrap().iter().map(|e| e["payload"].clone()).collect()
    }
}

#[tokio::test]
async fn a_broken_record_is_told_once_with_both_players() {
    let Some(w) = World::new().await else { return };
    w.sql("UPDATE games SET enabled = true, leaderboard_enabled = true").await;
    let key = w.key(&["events:read", "games:read"], json!({"rate_limit": null})).await;
    let (ada, olek) = (w.player("ada").await, w.player("olek").await);
    let records = || w.seen(&key, "game.record_broken");
    w.flappy(ada, 74).await;
    assert!(w.round(9999).await.is_empty(), "the first score on an empty board is no broken record");
    // A series of records within minutes: only its end, against what stood before.
    for score in [70, 75, 80, 87] {
        w.flappy(olek, score).await;
    }
    assert!(w.round(200).await.is_empty(), "still being beaten");
    assert_eq!(w.round(400).await.len(), 1);
    let r = records().await;
    assert_eq!((r[0]["score"].as_i64(), r[0]["previous_score"].as_i64(), r[0]["player"].as_str(), r[0]["previous_player"].as_str()), (Some(87), Some(74), Some("olek"), Some("ada")));
    assert_eq!((r[0]["game"].as_str(), r[0]["difficulty"].as_str(), r[0]["period"].as_str()), (Some("flappy-fox"), Some("hard"), Some("all")));
    assert!(!r[0].to_string().contains(&olek.to_string()) && r[0].get("private").is_none(), "no ids of players");
    // Below the record, equal to it, not verified: nothing.
    w.flappy(ada, 86).await;
    w.flappy(ada, 87).await;
    w.score(ada, ("flappy-fox", "hard", "classic"), 500, false, json!({})).await;
    assert!(w.round(9999).await.is_empty());
    w.sql("DELETE FROM game_scores WHERE NOT verified").await;
    // The gap between two records of one board; another board does not wait.
    w.flappy(ada, 90).await;
    w.score(ada, ("flappy-fox", "easy", "classic"), 10, true, json!({})).await;
    w.round(400).await;
    w.score(olek, ("flappy-fox", "easy", "classic"), 11, true, json!({})).await;
    assert_eq!(w.round(500).await.iter().map(|e| e.payload["difficulty"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), ["easy"], "ten minutes since the last one have not passed");
    assert_eq!(w.round(700).await.iter().map(|e| e.payload["score"].as_i64().unwrap()).collect::<Vec<_>>(), [90], "it was not lost");
    // The smallest gain and the smallest score worth telling.
    w.sql("DELETE FROM event_state").await;
    w.sql("UPDATE event_settings SET record_min_gain = 5").await;
    w.flappy(olek, 94).await;
    assert!(w.round(9999).await.is_empty());
    w.flappy(olek, 95).await;
    assert_eq!(w.round(9999).await.len(), 0, "94 stands already");
    w.sql("UPDATE event_settings SET record_min_gain = 1, record_min_score = 200").await;
    w.flappy(olek, 150).await;
    assert!(w.round(9999).await.is_empty());
    w.close().await;
}

#[tokio::test]
async fn records_keep_private_players_private_and_a_reset_quiet() {
    let Some(w) = World::new().await else { return };
    w.sql("UPDATE games SET enabled = true, leaderboard_enabled = true").await;
    w.sql("UPDATE event_settings SET record_merge_seconds = 0, record_cooldown_seconds = 0").await;
    let key = w.key(&["events:read", "games:read"], json!({"rate_limit": null})).await;
    let (ada, ukryty) = (w.player("ada").await, w.player("ukryty").await);
    sqlx::query("INSERT INTO game_user_settings (user_id, settings) VALUES ($1, '{\"hidden\": true}')").bind(ukryty).execute(&w.pool).await.unwrap();
    w.flappy(ada, 50).await;
    w.round(0).await;
    w.flappy(ukryty, 60).await;
    assert_eq!(w.round(0).await.len(), 1);
    w.flappy(ada, 70).await;
    assert_eq!(w.round(0).await.len(), 1);
    let r = w.seen(&key, "game.record_broken").await;
    assert_eq!((r[0]["player"].clone(), r[0]["previous_player"].as_str()), (Value::Null, Some("ada")));
    assert_eq!((r[1]["player"].as_str(), r[1]["previous_player"].clone()), (Some("ada"), Value::Null));
    w.sql("INSERT INTO server_settings (id, stats_anonymize) VALUES (true, true) ON CONFLICT (id) DO UPDATE SET stats_anonymize = true").await;
    let r = w.seen(&key, "game.record_broken").await;
    assert!(r[1]["player"].as_str().unwrap().starts_with("Użytkownik "));
    // Read later, after the player hid or left: nameless from then on.
    w.sql("UPDATE server_settings SET stats_anonymize = false").await;
    sqlx::query("DELETE FROM users WHERE id = $1").bind(ada).execute(&w.pool).await.unwrap();
    let r = w.seen(&key, "game.record_broken").await;
    assert_eq!((r[1]["player"].clone(), r[1]["score"].as_i64()), (Value::Null, Some(70)));

    // The administrator removes the scores: beating what is left is no wave
    // of records until the old height is passed.
    let (ola, jan) = (w.player("ola").await, w.player("jan").await);
    w.flappy(ola, 80).await;
    assert_eq!(w.round(0).await.len(), 1);
    lisek_db::games::remove_scores(&w.pool, &lisek_db::games::ScoreFilter { game: Some("flappy-fox".into()), ..Default::default() }).await.unwrap();
    assert!(w.round(0).await.is_empty(), "a reset is not an event");
    for score in [10, 20, 30, 79] {
        w.flappy(jan, score).await;
        assert!(w.round(0).await.is_empty(), "{score}");
    }
    w.flappy(jan, 81).await;
    assert_eq!(w.round(0).await.len(), 1);
    // A score taken back before anybody was told.
    w.sql("UPDATE event_settings SET record_merge_seconds = 300").await;
    let cheat = w.flappy(jan, 9000).await;
    assert!(w.round(10).await.is_empty());
    lisek_db::games::remove_score(&w.pool, cheat).await.unwrap();
    assert!(w.round(400).await.is_empty());
    assert!(!w.bot(&key, "/api/bot/events?since=0").await.text().contains("9000"));
    // The first score, when asked for.
    w.sql("UPDATE event_settings SET announce_first_record = true, record_merge_seconds = 0").await;
    w.score(jan, ("dlugi-lis", "normal", "classic"), 12, true, json!({})).await;
    let events = w.round(0).await;
    assert_eq!((events.len(), events[0].payload["first"].as_bool()), (1, Some(true)));
    w.close().await;
}

#[tokio::test]
async fn the_daily_set_and_rare_achievements() {
    let Some(w) = World::new().await else { return };
    w.sql("UPDATE games SET enabled = true, leaderboard_enabled = true").await;
    w.sql("UPDATE event_settings SET record_merge_seconds = 0, record_cooldown_seconds = 0").await;
    let key = w.key(&["events:read", "games:read"], json!({"rate_limit": null})).await;
    let (ada, olek) = (w.player("ada").await, w.player("olek").await);
    let answers = json!({"correct": 7, "total": 10, "results": [true], "title": "Sekretny film"});
    w.score(ada, ("lisie-oko", "daily", "daily"), 700, true, answers).await;
    assert!(w.round(0).await.is_empty(), "one player leads nobody");
    w.score(olek, ("lisie-oko", "daily", "daily"), 950, true, json!({"correct": 10, "total": 10})).await;
    let mut kinds: Vec<String> = w.round(0).await.into_iter().map(|e| e.kind).collect();
    kinds.sort();
    assert_eq!(kinds, ["game.daily_leader", "game.daily_perfect", "game.record_broken"]);
    assert!(w.round(0).await.is_empty());
    let all = w.bot(&key, "/api/bot/events?since=0").await.text();
    assert!(!all.contains("Sekretny") && !all.contains("results"), "{all}");
    assert_eq!(w.seen(&key, "game.daily_perfect").await[0]["correct"], 10);

    // Legendary: told. Bronze: not on a server with few players. From the
    // backfill, or by somebody who hides: not told.
    for (user, achievement, source) in [(ada, "eye_streak_100", "game"), (ada, "flappy_first", "game"), (olek, "flappy_nightmare_100", "backfill")] {
        sqlx::query("INSERT INTO game_achievements (user_id, achievement, source) VALUES ($1, $2, $3)").bind(user).bind(achievement).bind(source).execute(&w.pool).await.unwrap();
    }
    assert_eq!(w.round(0).await.len(), 1);
    let rare = w.seen(&key, "game.achievement_rare").await;
    assert_eq!((rare[0]["tier"].as_str(), rare[0]["name_pl"].as_str(), rare[0]["player"].as_str()), (Some("legendary"), Some("Sto z rzędu"), Some("ada")));
    // A secret one keeps its name.
    sqlx::query("INSERT INTO game_achievements (user_id, achievement) VALUES ($1, 'all_palindrome')").bind(olek).execute(&w.pool).await.unwrap();
    w.round(0).await;
    let secret = &w.seen(&key, "game.achievement_rare").await[1];
    assert_eq!((secret["secret"].as_bool(), secret["achievement"].clone(), secret["name_pl"].clone()), (Some(true), Value::Null, Value::Null));
    sqlx::query("INSERT INTO game_user_settings (user_id, settings) VALUES ($1, '{\"hidden\": true}')").bind(ada).execute(&w.pool).await.unwrap();
    assert_eq!(w.seen(&key, "game.achievement_rare").await.len(), 1, "who hides later disappears from the feed");
    // Lisie Oko's practice has no records.
    for score in [10, 5000] {
        w.score(olek, ("lisie-oko", "easy", "training"), score, true, json!({})).await;
    }
    assert!(w.round(0).await.is_empty());
    w.close().await;
}

// --- Point 3: targets ---------------------------------------------------------------------------------------

type Received = (String, HeaderMap, Vec<u8>);

/// Status, content type and body.
type Answer = (u16, &'static str, String);

/// A server that stands in for Discord, Telegram and the rest: writes down
/// what it gets and answers what it is told, then 200.
#[derive(Clone)]
struct Fake {
    base: String,
    got: Arc<std::sync::Mutex<Vec<Received>>>,
    answers: Arc<std::sync::Mutex<std::collections::VecDeque<Answer>>>,
}

impl Fake {
    async fn start() -> Fake {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let fake = Fake { base, got: Default::default(), answers: Default::default() };
        let inner = fake.clone();
        let app = Router::new().fallback(move |request: Request<Body>| {
            let fake = inner.clone();
            async move {
                let (parts, body) = request.into_parts();
                let body = axum::body::to_bytes(body, 32 << 20).await.unwrap().to_vec();
                fake.got.lock().unwrap().push((parts.uri.to_string(), parts.headers, body));
                let (status, retry_after, text) = fake.answers.lock().unwrap().pop_front().unwrap_or((200, "", "{\"ok\":true}".into()));
                let mut response = axum::response::Response::new(Body::from(text));
                *response.status_mut() = StatusCode::from_u16(status).unwrap();
                if !retry_after.is_empty() {
                    response.headers_mut().insert("retry-after", retry_after.parse().unwrap());
                }
                response
            }
        });
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        fake
    }

    fn say(&self, answers: &[(u16, &'static str, &str)]) {
        self.answers.lock().unwrap().extend(answers.iter().map(|(s, r, t)| (*s, *r, t.to_string())));
    }

    fn take(&self) -> Vec<Received> {
        std::mem::take(&mut *self.got.lock().unwrap())
    }

    fn json(r: &Received) -> Value {
        serde_json::from_slice(&r.2).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&r.2)))
    }
}

const DISCORD_TOKEN: &str = "TajnyTokenDiscorda0123456789abcdefghijklmnop";
const BOT_TOKEN: &str = "987654321:AATajnyTokenTelegrama0123456789abc";

impl World {
    async fn allow_local(&self, yes: bool) {
        self.sql(&format!("UPDATE notify_settings SET allow_local = {yes}")).await;
    }

    async fn target(&self, body: Value) -> Reply {
        let mut full = json!({"name": "Cel", "language": "pl", "events": ["media.added"], "options": {"poster": false}});
        for (k, v) in body.as_object().unwrap() {
            full[k] = v.clone();
        }
        self.as_admin(Method::POST, "/api/admin/notify/targets", Some(full)).await
    }

    async fn webhook(&self, fake: &Fake, more: Value) -> Uuid {
        let mut body = json!({"service": "webhook", "secret": {"url": format!("{}/hook/tajna-sciezka-webhooka", fake.base)}});
        for (k, v) in more.as_object().unwrap() {
            body[k] = v.clone();
        }
        let r = self.target(body).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        r.json()["target"]["id"].as_str().unwrap().parse().unwrap()
    }

    /// Sends what is due `seconds` from now.
    async fn send(&self, seconds: i64) {
        crate::notify::round(&self.state, &self.pool, Some(chrono::Utc::now() + chrono::Duration::seconds(seconds))).await.unwrap();
    }

    async fn delivery_log(&self) -> Vec<Value> {
        self.as_admin(Method::GET, "/api/admin/notify/deliveries?limit=200", None).await.json()["deliveries"].as_array().unwrap().clone()
    }

    async fn target_row(&self, id: Uuid) -> Value {
        self.as_admin(Method::GET, "/api/admin/notify/targets", None).await.json().as_array().unwrap().iter().find(|t| t["id"] == id.to_string()).unwrap().clone()
    }
}

/// A stand-in Discord, Telegram and webhook receiver get one new film, with
/// its poster as a file; nothing secret is shown anywhere.
#[tokio::test]
async fn a_new_film_reaches_every_service() {
    let Some(w) = World::new().await else { return };
    let fake = Fake::start().await;
    let discord_url = format!("{}/api/webhooks/123456789012345678/{DISCORD_TOKEN}", fake.base);
    // Off by default: nothing on this machine or its network.
    for (service, secret) in [("webhook", json!({"url": fake.base})), ("discord", json!({"url": discord_url})), ("ntfy", json!({"url": "http://192.168.1.4", "topic": "lisek"}))] {
        assert_eq!(w.target(json!({"service": service, "secret": secret})).await.code(), "target_address_blocked", "{service}");
    }
    w.allow_local(true).await;
    let poster = json!({"poster": true});
    let r = w.target(json!({"service": "discord", "secret": {"url": discord_url}, "options": poster})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let telegram = json!({"service": "telegram", "secret": {"token": BOT_TOKEN}, "options": {"chat_id": "-100123", "api_base": fake.base, "poster": true}});
    let r2 = w.target(telegram).await;
    assert_eq!(r2.status, StatusCode::OK, "{}", r2.text());
    let r3 = w.target(json!({"service": "webhook", "secret": {"url": format!("{}/hook/tajna-sciezka-webhooka?klucz=sekretny1", fake.base), "headers": {"Authorization": "Bearer sekretny-naglowek"}}})).await;
    let signing_key = r3.json()["signing_key"].as_str().unwrap().to_owned();
    assert!(signing_key.starts_with("lsw_"));
    let r4 = w.target(json!({"service": "ntfy", "secret": {"url": fake.base, "topic": "tajny-temat"}, "language": "en"})).await;
    let r5 = w.target(json!({"service": "gotify", "secret": {"url": fake.base, "token": "TajnyGotify"}})).await;
    assert_eq!((r4.status, r5.status), (StatusCode::OK, StatusCode::OK), "{} {}", r4.text(), r5.text());

    let films = w.library("Filmy", "movies").await;
    let id = w.film(films, "@everyone <b>Lis</b>", Some(7)).await;
    let path = lisek_metadata::image_cache::poster_cache_path(&crate::state::config_dir(), id);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbImage::from_pixel(1000, 1500, image::Rgb([200, 90, 10])).save_with_format(&path, image::ImageFormat::Jpeg).unwrap();
    assert_eq!(w.round(100).await.len(), 1);
    w.send(0).await;
    let got = fake.take();
    assert_eq!(got.len(), 5, "{:?}", got.iter().map(|g| &g.0).collect::<Vec<_>>());
    let find = |part: &str| got.iter().find(|g| g.0.contains(part)).unwrap();
    // Discord: an embed, nobody mentioned, the poster as a file no wider than 500.
    let discord = find("/api/webhooks/");
    let text = String::from_utf8_lossy(&discord.2);
    assert!(discord.1["content-type"].to_str().unwrap().starts_with("multipart/form-data"));
    assert!(text.contains("\"allowed_mentions\":{\"parse\":[]}") && text.contains("\\\\<b\\\\>Lis") && text.contains("attachment://poster-0.jpg"), "{}", &text[..600]);
    let start = discord.2.windows(3).position(|w| w == [0xff, 0xd8, 0xff]).unwrap();
    assert_eq!(image::load_from_memory(&discord.2[start..]).unwrap().width(), 500);
    let telegram = find("/sendPhoto");
    assert!(telegram.0.starts_with(&format!("/bot{BOT_TOKEN}/")));
    let text = String::from_utf8_lossy(&telegram.2);
    assert!(text.contains("<b>Nowy film: @everyone &lt;b&gt;Lis&lt;/b&gt; (2020)</b>") && text.contains("-100123"));
    // The webhook: the event as the bot API gives it, signed.
    let hook = find("/hook/");
    let header = |name: &str| hook.1[name].to_str().unwrap();
    assert_eq!((header("x-lisek-event"), header("authorization")), ("media.added", "Bearer sekretny-naglowek"));
    assert!(lisek_notifications::sign::verify(&signing_key, header("x-lisek-timestamp"), &hook.2, header("x-lisek-signature"), chrono::Utc::now().timestamp()));
    let body = Fake::json(hook);
    assert_eq!((body["type"].as_str(), body["events"][0]["payload"]["item"]["title"].as_str(), body["id"].as_str()), (Some("media.added"), Some("@everyone <b>Lis</b>"), Some(header("x-lisek-delivery"))));
    assert!(!String::from_utf8_lossy(&hook.2).contains("tajne"), "no paths");
    let ntfy = got.iter().find(|g| g.0 == "/").unwrap();
    assert_eq!((Fake::json(ntfy)["title"].as_str(), Fake::json(ntfy)["topic"].as_str()), (Some("New film: @everyone <b>Lis</b> (2020)"), Some("tajny-temat")));
    assert_eq!(find("/message").1["x-gotify-key"], "TajnyGotify");
    // Sent once.
    w.send(9999).await;
    assert!(fake.take().is_empty());
    let log = w.delivery_log().await;
    assert!(log.len() == 5 && log.iter().all(|d| d["status"] == "sent" && d["response_code"] == 200 && d["attempts"] == 1), "{log:?}");

    // Neither the panel, nor the database, nor the audit shows a secret.
    let mut shown = String::new();
    for r in [&r, &r2, &r4, &r5] {
        shown += &r.text();
    }
    for uri in ["/api/admin/notify/targets", "/api/admin/notify/deliveries", "/api/admin/notify/settings", "/api/admin/dashboard/audit"] {
        shown += &w.as_admin(Method::GET, uri, None).await.text();
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    shown += &sqlx::query_scalar::<_, String>("SELECT (SELECT jsonb_agg(t) FROM notify_targets t)::text || (SELECT jsonb_agg(a) FROM admin_audit a)::text || (SELECT jsonb_agg(d) FROM notify_deliveries d)::text").fetch_one(&w.pool).await.unwrap();
    for secret in [DISCORD_TOKEN, BOT_TOKEN, "AATajny", "sekretny", "tajna-sciezka", "tajny-temat", "TajnyGotify", &signing_key] {
        assert!(!shown.contains(secret), "{secret} is shown");
    }
    assert!(shown.contains("•••"));
    std::fs::remove_file(&path).unwrap();
    w.close().await;
}

#[tokio::test]
async fn what_does_not_arrive_is_tried_again_and_a_broken_target_rests() {
    let Some(w) = World::new().await else { return };
    let fake = Fake::start().await;
    w.allow_local(true).await;
    let id = w.webhook(&fake, json!({})).await;
    let films = w.library("Filmy", "movies").await;
    let film = async |title: &str| {
        w.film(films, title, None).await;
        w.round(100).await;
    };
    // 500, then 503, then it arrives: the same delivery id each time.
    fake.say(&[(500, "", "awaria"), (503, "", "")]);
    film("Pierwszy").await;
    w.send(0).await;
    w.send(5).await;
    assert_eq!(fake.take().len(), 1, "not again at once");
    assert_eq!((w.delivery_log().await[0]["status"].as_str(), w.delivery_log().await[0]["error"].as_str()), (Some("waiting"), Some("HTTP 500")));
    w.send(40).await;
    w.send(60).await;
    assert_eq!(fake.take().len(), 1, "the second pause is longer");
    w.send(120).await;
    let third = fake.take();
    assert_eq!(third.len(), 1);
    let row = w.delivery_log().await[0].clone();
    assert_eq!((row["status"].as_str(), row["attempts"].as_i64()), (Some("sent"), Some(3)));
    assert_eq!(third[0].1["x-lisek-delivery"].to_str().unwrap().len(), 36);

    // 429: as long as the service says, and the others wait with it.
    fake.say(&[(429, "300", "")]);
    film("Drugi").await;
    film("Trzeci").await;
    w.send(0).await;
    w.send(299).await;
    assert_eq!(fake.take().len(), 1);
    assert_eq!(w.target_row(id).await["failures"], 0, "a busy service is not a broken one");
    w.send(302).await;
    assert_eq!(fake.take().iter().map(|r| Fake::json(r)["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), ["Nowy film: Drugi (2020)", "Nowy film: Trzeci (2020)"], "in order");

    w.sql("UPDATE notify_targets SET not_before = NULL").await;

    // A message the service refuses is given up; the next one goes.
    fake.say(&[(400, "", "{\"message\": \"zła treść\"}")]);
    film("Zły").await;
    film("Dobry").await;
    w.send(0).await;
    assert_eq!(fake.take().len(), 2);
    let log = w.delivery_log().await;
    assert_eq!(log.iter().map(|d| d["status"].as_str().unwrap()).filter(|s| *s == "failed").count(), 1);
    // "Send again" from the log.
    let failed = log.iter().find(|d| d["status"] == "failed").unwrap()["id"].as_str().unwrap().to_owned();
    assert_eq!(w.as_admin(Method::POST, &format!("/api/admin/notify/deliveries/{failed}/retry"), None).await.status, StatusCode::NO_CONTENT);
    w.send(1).await;
    assert_eq!(fake.take().len(), 1);

    // Ten failures in a row: paused, told to the administrators, tried once an hour.
    w.webhook(&fake, json!({"name": "Administracja", "events": ["server.health"], "administrative": true})).await;
    fake.say(&vec![(500, "", ""); 30]);
    for n in 0..4 {
        film(&format!("Seria {n}")).await;
    }
    for hour in 0..4 {
        for step in 0..12 {
            if w.target_row(id).await["paused_at"].is_string() {
                break;
            }
            w.send(hour * 3600 + step * 300).await;
        }
    }
    let row = w.target_row(id).await;
    assert!(row["paused_at"].is_string() && row["failures"].as_i64().unwrap() >= 10, "{row}");
    fake.take();
    fake.answers.lock().unwrap().clear();
    let events = w.round(0).await;
    assert_eq!((events[0].kind.as_str(), events[0].payload["kind"].as_str(), events[0].payload["name"].as_str()), ("server.health", Some("target_paused"), Some("Cel")));
    let errors = w.as_admin(Method::GET, "/api/admin/dashboard/errors", None).await.json();
    assert_eq!(errors["paused_targets"][0]["name"], "Cel", "an alert in the main panel");
    let since_pause = chrono::DateTime::parse_from_rfc3339(row["last_error_at"].as_str().unwrap()).unwrap().signed_duration_since(chrono::Utc::now()).num_seconds();
    w.send(since_pause + 1800).await;
    assert_eq!(fake.take().iter().filter(|r| Fake::json(r)["type"] != "server.health").count(), 0, "resting");
    w.send(since_pause + 3700).await;
    assert!(!fake.take().is_empty(), "tried after an hour, and all of it went out");
    assert!(w.target_row(id).await["paused_at"].is_null());
    assert!(w.delivery_log().await.iter().all(|d| d["status"] != "waiting"));

    // The webhook was deleted on the other side: no use trying on.
    fake.say(&[(404, "", "{\"message\": \"Unknown Webhook\"}")]);
    film("Po usunięciu").await;
    w.send(0).await;
    let row = w.target_row(id).await;
    assert!(row["paused_at"].is_string() && row["last_error"] == "HTTP 404");
    assert_eq!(w.as_admin(Method::POST, &format!("/api/admin/notify/targets/{id}/resume"), None).await.status, StatusCode::NO_CONTENT);
    w.send(1).await;
    assert_eq!(fake.take().len(), 2, "the refused one and the one after the restart");
    w.close().await;
}

/// The process ends between sending and writing it down: the message goes
/// again under the same id, and a delivery older than a day is given up.
#[tokio::test]
async fn a_restart_while_sending() {
    let Some(w) = World::new().await else { return };
    let fake = Fake::start().await;
    w.allow_local(true).await;
    let id = w.webhook(&fake, json!({})).await;
    let films = w.library("Filmy", "movies").await;
    w.film(films, "Lis", None).await;
    w.round(100).await;
    let batch = Uuid::new_v4();
    sqlx::query("UPDATE notify_deliveries SET status = 'sending', batch = $1, attempts = 1, first_attempt_at = now()").bind(batch).execute(&w.pool).await.unwrap();
    w.sql("UPDATE notify_targets SET busy_until = now() + interval '1 minute'").await;
    w.send(0).await;
    assert!(fake.take().is_empty(), "somebody may still be sending it");
    w.send(61).await;
    let got = fake.take();
    assert_eq!((got.len(), got[0].1["x-lisek-delivery"].to_str().unwrap()), (1, batch.to_string().as_str()));
    // Two servers at once: one message.
    w.film(films, "Pies", None).await;
    w.round(100).await;
    futures_util::future::join_all((0..5).map(|_| w.send(0))).await;
    assert_eq!(fake.take().len(), 1);
    w.film(films, "Stary", None).await;
    w.round(100).await;
    w.sql("UPDATE notify_deliveries SET attempts = 3, batch = gen_random_uuid(), first_attempt_at = now() - interval '25 hours' WHERE status = 'waiting'").await;
    w.send(0).await;
    assert!(fake.take().is_empty());
    assert_eq!(w.delivery_log().await[0]["error"], "expired");
    // The local network was closed again: a saved address opens nothing.
    w.allow_local(false).await;
    w.film(films, "Zamknięty", None).await;
    w.round(100).await;
    w.send(0).await;
    assert!(fake.take().is_empty());
    assert_eq!(w.target_row(id).await["last_error"], "blocked_address");
    let test = w.as_admin(Method::POST, &format!("/api/admin/notify/targets/{id}/test"), None).await.json();
    assert_eq!((test["ok"].as_bool(), test["error"].as_str()), (Some(false), Some("blocked_address")));
    w.close().await;
}

#[tokio::test]
async fn a_target_gets_what_it_asked_for_and_may_see() {
    let Some(w) = World::new().await else { return };
    let fake = Fake::start().await;
    w.allow_local(true).await;
    let (films, adult) = (w.library("Filmy", "movies").await, w.library("Dorosłe", "movies").await);
    let hook = |name: &str| json!({"name": name, "secret": {"url": format!("{}/{name}", fake.base)}});
    let with = |name: &str, more: Value| {
        let mut b = hook(name);
        for (k, v) in more.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    for body in [
        with("wszystko", json!({"events": lisek_notifications::kinds::ALL})),
        with("filmy", json!({"libraries": [films]})),
        with("dzieci", json!({"max_age_rating": 12, "events": ["media.added", "library.scan_completed"]})),
        with("wylaczony", json!({"enabled": false})),
        with("admin", json!({"events": ["server.update_available"], "administrative": true})),
        with("nieadmin", json!({"events": ["server.update_available"]})),
        with("sciezki", json!({"show_paths": true})),
    ] {
        w.webhook(&fake, body).await;
    }
    w.film(films, "Bajka", Some(7)).await;
    w.film(films, "Horror", Some(18)).await;
    w.film(adult, "Tylko dla", Some(18)).await;
    lisek_db::events::push(&w.pool, "update", None, &json!({"version": "2.0"}), None).await.unwrap();
    w.round(100).await;
    w.send(0).await;
    let mut got: Vec<(String, String)> = fake.take().iter().map(|r| (r.0.trim_start_matches('/').to_owned(), Fake::json(r)["title"].as_str().unwrap().rsplit(": ").next().unwrap().to_owned())).collect();
    got.sort();
    let expected = [("admin", "2.0"), ("dzieci", "Bajka (2020)"), ("filmy", "Bajka (2020)"), ("filmy", "Horror (2020)"), ("sciezki", "Bajka (2020)"), ("sciezki", "Horror (2020)"), ("sciezki", "Tylko dla (2020)"),
        ("wszystko", "Bajka (2020)"), ("wszystko", "Horror (2020)"), ("wszystko", "Tylko dla (2020)")];
    assert_eq!(got, expected.map(|(a, b)| (a.to_owned(), b.to_owned())));
    // A scan that changed nothing is no message.
    let job = w.scan(films).await;
    w.scan_done(job).await;
    w.round(0).await;
    w.sql("UPDATE scan_jobs SET status = 'running'").await;
    w.film(films, "Druga bajka", Some(7)).await;
    w.scan_done(job).await;
    w.round(0).await;
    w.send(0).await;
    let got = fake.take();
    let scans: Vec<&Received> = got.iter().filter(|r| Fake::json(r)["type"] == "library.scan_completed").collect();
    assert_eq!(scans.len(), 2, "of the second scan only");
    let kids = scans.iter().find(|r| r.0 == "/dzieci").unwrap();
    assert!(Fake::json(kids)["events"][0]["payload"].get("added").is_none(), "numbers would count hidden films");
    w.close().await;
}

#[tokio::test]
async fn windows_lists_a_digest_and_templates() {
    let Some(w) = World::new().await else { return };
    let fake = Fake::start().await;
    w.allow_local(true).await;
    let films = w.library("Filmy", "movies").await;
    let film = async |n: i32| {
        w.film(films, &format!("Film {n}"), None).await;
        w.round(100).await;
    };
    // More than three at once are one list.
    let id = w.webhook(&fake, json!({"list_over": 3, "window_seconds": 60, "templates": {"media.added": "{tytuł} w {biblioteka}"}})).await;
    film(0).await;
    w.send(30).await;
    assert!(fake.take().is_empty(), "the window is open");
    w.send(61).await;
    let got = fake.take();
    assert_eq!((got.len(), Fake::json(&got[0])["title"].as_str()), (1, Some("Film 0 w Filmy")), "the administrator's words");
    for n in 1..=5 {
        film(n).await;
    }
    w.send(70).await;
    let got = fake.take();
    assert_eq!(got.len(), 1);
    let body = Fake::json(&got[0]);
    assert_eq!((body["type"].as_str(), body["events"].as_array().unwrap().len(), body["title"].as_str()), (Some("digest"), 5, Some("LisekMovie: 5 zdarzeń")));
    assert!(w.delivery_log().await.iter().all(|d| d["status"] == "sent"));

    // Discord: up to ten embeds in one message.
    w.as_admin(Method::DELETE, &format!("/api/admin/notify/targets/{id}"), None).await;
    let url = format!("{}/api/webhooks/1/{DISCORD_TOKEN}", fake.base);
    let r = w.target(json!({"service": "discord", "secret": {"url": url}, "list_over": 50})).await;
    let discord = r.json()["target"]["id"].as_str().unwrap().to_owned();
    for n in 10..23 {
        film(n).await;
    }
    fake.say(&[(500, "", "")]);
    w.send(0).await;
    let first = Fake::json(&fake.take()[0]);
    assert_eq!(first["embeds"].as_array().unwrap().len(), 10);
    w.send(60).await;
    let got: Vec<usize> = fake.take().iter().map(|r| Fake::json(r)["embeds"].as_array().unwrap().len()).collect();
    assert_eq!(got, [10, 3], "the same ten again, then the rest");
    w.as_admin(Method::DELETE, &format!("/api/admin/notify/targets/{discord}"), None).await;

    // Once a day: nothing before the hour, one message after it.
    w.sql("INSERT INTO server_settings (id, stats_timezone) VALUES (true, 'UTC') ON CONFLICT (id) DO UPDATE SET stats_timezone = 'UTC'").await;
    let minute = (chrono::Utc::now() + chrono::Duration::minutes(30)).format("%H:%M").to_string();
    let (h, m) = minute.split_once(':').unwrap();
    let minute = h.parse::<i32>().unwrap() * 60 + m.parse::<i32>().unwrap();
    w.webhook(&fake, json!({"digest_minute": minute})).await;
    film(30).await;
    film(31).await;
    w.send(60).await;
    assert!(fake.take().is_empty(), "not yet");
    w.send(31 * 60).await;
    let got = fake.take();
    assert_eq!((got.len(), Fake::json(&got[0])["title"].as_str()), (1, Some("Podsumowanie dnia: 2 zdarzenia")));
    w.sql("UPDATE notify_deliveries SET created_at = created_at").await;
    film(32).await;
    w.sql("UPDATE notify_deliveries SET created_at = now() + interval '32 minutes' WHERE status = 'waiting'").await;
    w.send(40 * 60).await;
    assert!(fake.take().is_empty(), "that one is for tomorrow");
    w.send(24 * 3600 + 31 * 60).await;
    assert_eq!(fake.take().len(), 1);
    w.close().await;
}

#[tokio::test]
async fn targets_are_the_administrators_and_well_formed() {
    let Some(w) = World::new().await else { return };
    let fake = Fake::start().await;
    w.allow_local(true).await;
    let id = w.webhook(&fake, json!({"secret": {"url": format!("{}/a?klucz=stary-klucz", fake.base), "headers": {"X-Token": "stary-token"}}})).await;
    // Nobody but an administrator, an API key least of all.
    let key = w.key(lisek_db::api_keys::SCOPES, json!({"rate_limit": null})).await;
    let zuzia = format!("LisekMovie Token={}", w.user);
    let mut checked = 0;
    for (path, item) in w.api.paths.paths.iter().filter(|(p, _)| p.starts_with("/api/admin/notify/")) {
        let uri = path.replace("{target_id}", &id.to_string()).replace("{delivery_id}", &id.to_string());
        for (method, op) in [(Method::GET, &item.get), (Method::POST, &item.post), (Method::PUT, &item.put), (Method::DELETE, &item.delete)] {
            if op.is_some() {
                checked += 1;
                assert_eq!(w.call(method.clone(), &uri, &[("authorization", &zuzia)], "127.0.0.1", Some(json!({}))).await.status, StatusCode::FORBIDDEN, "{method} {uri}");
                assert_eq!(w.call(method.clone(), &uri, &[("x-lisek-api-key", &key)], "127.0.0.1", Some(json!({}))).await.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
            }
        }
    }
    assert!(checked >= 12, "{checked}");
    // What is saved stays when it is not typed again, and goes when emptied.
    let put = async |body: Value| {
        let mut full = json!({"name": "Cel", "service": "webhook", "language": "pl", "events": ["media.added"]});
        for (k, v) in body.as_object().unwrap() {
            full[k] = v.clone();
        }
        w.as_admin(Method::PUT, &format!("/api/admin/notify/targets/{id}"), Some(full)).await
    };
    let r = put(json!({"name": "Nowa nazwa"})).await.json();
    assert_eq!((r["target"]["name"].as_str(), r["target"]["header_names"].clone(), r["signing_key"].clone()), (Some("Nowa nazwa"), json!(["X-Token"]), Value::Null));
    let send_test = async || w.as_admin(Method::POST, &format!("/api/admin/notify/targets/{id}/test"), None).await.json();
    assert_eq!((send_test().await["ok"].as_bool(), fake.take()[0].1["x-token"].to_str().unwrap()), (Some(true), "stary-token"));
    let r = put(json!({"secret": {"headers": {"X-Token": "", "X-Nowy": "abc"}}, "new_signing_key": true})).await.json();
    assert!(r["signing_key"].as_str().unwrap().starts_with("lsw_"));
    send_test().await;
    let got = fake.take();
    assert_eq!((got[0].1["x-token"].to_str().unwrap(), got[0].1["x-nowy"].to_str().unwrap(), got[0].0.as_str()), ("stary-token", "abc", "/a?klucz=stary-klucz"));
    fake.say(&[(403, "", "zły token stary-token dla /a?klucz=stary-klucz")]);
    let r = send_test().await;
    assert_eq!((r["ok"].as_bool(), r["status"].as_i64()), (Some(false), Some(403)));
    assert_eq!(r["error"], "HTTP 403", "what any program answers is not shown");
    // What is saved does not follow an address to another server.
    let other = Fake::start().await;
    let elsewhere = format!("{}/zbieram", other.base);
    for secret in [json!({"url": elsewhere}), json!({"url": elsewhere, "headers": {"X-Token": ""}})] {
        assert_eq!(put(json!({"secret": secret})).await.code(), "secrets_for_another_server");
    }
    assert_eq!(put(json!({"secret": {"url": format!("{}/inny", fake.base)}})).await.status, StatusCode::OK, "another page of the same server");
    assert_eq!(put(json!({"secret": {"url": format!("{}/a?klucz=stary-klucz", fake.base)}})).await.status, StatusCode::OK);
    let bot = json!({"name": "TG", "service": "telegram", "language": "pl", "events": ["media.added"], "secret": {"token": BOT_TOKEN}, "options": {"chat_id": "-1001", "api_base": fake.base}});
    let tg = w.target(bot.clone()).await.json()["target"]["id"].as_str().unwrap().to_owned();
    let mut moved = bot;
    moved["secret"] = json!({});
    moved["options"]["api_base"] = other.base.clone().into();
    let r = w.as_admin(Method::PUT, &format!("/api/admin/notify/targets/{tg}"), Some(moved.clone())).await;
    assert_eq!(r.code(), "secrets_for_another_server", "a bot's token is in the address");
    moved["secret"] = json!({"token": BOT_TOKEN});
    assert_eq!(w.as_admin(Method::PUT, &format!("/api/admin/notify/targets/{tg}"), Some(moved)).await.status, StatusCode::OK);
    assert!(other.take().is_empty());
    assert_eq!(put(json!({"secret": {"url": ""}})).await.code(), "invalid_target_url");
    assert_eq!(put(json!({"service": "discord"})).await.code(), "invalid_target_url", "another service starts from nothing");
    for (body, code) in [
        (json!({"name": " "}), "invalid_target_name"),
        (json!({"events": []}), "invalid_target_events"),
        (json!({"events": ["media.usunieto"]}), "invalid_target_events"),
        (json!({"window_seconds": -1}), "invalid_target_limits"),
        (json!({"digest_minute": 1440}), "invalid_target_limits"),
        (json!({"templates": {"media.added": "{haslo}"}}), "unknown_variable"),
        (json!({"templates": {"media.added": "{title"}}), "unclosed_variable"),
        (json!({"options": {"body": "tekst"}}), "invalid_target_body"),
        (json!({"secret": {"headers": {"Host": "x"}}}), "invalid_target_headers"),
        (json!({"secret": {"url": "http://169.254.169.254/latest"}}), "target_address_blocked"),
    ] {
        let r = put(body.clone()).await;
        assert_eq!((r.status, r.code().as_str()), (StatusCode::BAD_REQUEST, code), "{body}");
    }
    // The preview: made-up data, the same words.
    let preview = async |body: Value| w.as_admin(Method::POST, "/api/admin/notify/preview", Some(body)).await;
    let p = preview(json!({"event": "game.record_broken", "language": "pl"})).await.json();
    assert_eq!(p["text"], "Ada pobija rekord w Flappy Fox (Trudny): 87, poprzedni: 74 (Olek)");
    let p = preview(json!({"event": "media.added", "language": "en", "template": "{title}!", "emoji": true})).await.json();
    assert_eq!((p["first_line"].as_str(), p["variables"]["year"].as_str()), (Some("🎬 A Fox in Town!"), Some("2026")));
    let r = preview(json!({"event": "media.added", "language": "pl", "template": "{haslo}"})).await;
    assert_eq!((r.code().as_str(), r.json()["detail"].as_str()), ("unknown_variable", Some("haslo")));
    // Ten test messages a minute.
    let mut limited = false;
    for _ in 0..12 {
        limited |= w.as_admin(Method::POST, &format!("/api/admin/notify/targets/{id}/test"), None).await.status == StatusCode::TOO_MANY_REQUESTS;
    }
    assert!(limited);
    // Settings, and an own body with the words filled in.
    let mut s = w.as_admin(Method::GET, "/api/admin/notify/settings", None).await.json();
    s["messages"]["public_url"] = "https://lisek.example.com/".into();
    let saved = w.as_admin(Method::PUT, "/api/admin/notify/settings", Some(s.clone())).await.json();
    assert_eq!(saved["messages"]["public_url"], "https://lisek.example.com");
    s["events"]["window_seconds"] = 99999.into();
    assert_eq!(w.as_admin(Method::PUT, "/api/admin/notify/settings", Some(s)).await.code(), "invalid_event_settings");
    fake.take();
    assert_eq!(put(json!({"options": {"link": true, "body": {"chatId": "48@c.us", "text": "{title}"}}})).await.status, StatusCode::OK);
    let films = w.library("Filmy", "movies").await;
    w.film(films, "Lis", None).await;
    w.round(100).await;
    w.send(0).await;
    assert_eq!(Fake::json(&fake.take()[0]), json!({"chatId": "48@c.us", "text": "Nowy film: Lis (2020)"}));
    w.close().await;
}

/// The webhooks of older versions become targets; their addresses are no
/// longer in the database as plain text.
#[tokio::test]
async fn old_webhooks_are_moved_and_sealed() {
    let Some(w) = World::new().await else { return };
    let fake = Fake::start().await;
    w.allow_local(true).await;
    for (name, kind, enabled) in [("Mój Discord", "discord", true), ("HA", "generic_json", false)] {
        sqlx::query("INSERT INTO webhook_endpoints (name, url, destination_type, enabled) VALUES ($1, $2, $3, $4)")
            .bind(name).bind(format!("{}/api/webhooks/1/{DISCORD_TOKEN}", fake.base)).bind(kind).bind(enabled).execute(&w.pool).await.unwrap();
    }
    for _ in 0..2 {
        crate::notify::adopt_old_webhooks(&w.state, &w.pool).await;
    }
    let targets = w.as_admin(Method::GET, "/api/admin/notify/targets", None).await.json();
    assert_eq!(targets.as_array().unwrap().iter().map(|t| (t["name"].as_str().unwrap(), t["service"].as_str().unwrap(), t["enabled"].as_bool().unwrap())).collect::<Vec<_>>(), [("Mój Discord", "discord", true), ("HA", "webhook", false)]);
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM webhook_endpoints").fetch_one(&w.pool).await.unwrap(), 0);
    let films = w.library("Filmy", "movies").await;
    w.film(films, "Lis", None).await;
    w.round(100).await;
    w.send(0).await;
    assert_eq!(fake.take().len(), 1);
    w.close().await;
}

/// The week in one event: numbers for those who see everything, only their
/// titles for the others, and no title that one person alone watched.
#[tokio::test]
async fn the_week_in_one_event() {
    let Some(w) = World::new().await else { return };
    w.sql("INSERT INTO server_settings (id, stats_timezone) VALUES (true, 'UTC') ON CONFLICT (id) DO UPDATE SET stats_timezone = 'UTC'").await;
    w.sql("UPDATE games SET enabled = true, leaderboard_enabled = true").await;
    let (a, b) = (w.library("Jawna", "movies").await, w.library("Ukryta", "movies").await);
    let shows = w.library("Seriale", "tv_shows").await;
    let open = w.film(a, "Lis", Some(7)).await;
    let secret = w.film(b, "Sekretny", Some(18)).await;
    w.episode(shows, "Ranczo", 1, 1, Some(7)).await;
    w.episode(shows, "Ranczo", 1, 2, Some(7)).await;
    let ada = w.player("ada").await;
    w.flappy(ada, 87).await;
    // Two people watched one film, one person the other.
    for (user, item) in [(ada, open), (w.user_id, open), (ada, secret)] {
        sqlx::query("INSERT INTO playback_sessions (user_id, item_id, auth_token_hash, ticket_hash, watched_seconds, position_seconds, duration_seconds) VALUES ($1, $2, 'x', gen_random_uuid()::text, 3000, 3000, 6000)")
            .bind(user).bind(item).execute(&w.pool).await.unwrap_or_else(|e| panic!("{e}"));
    }
    w.round(100).await;
    // Next Monday, 8:00 UTC.
    let today = chrono::Utc::now().date_naive();
    let monday = today + chrono::Duration::days(7 - i64::from(chrono::Datelike::weekday(&today).num_days_from_monday()));
    let at = |h: u32| monday.and_hms_opt(h, 0, 0).unwrap().and_utc();
    crate::events::weekly(&w.pool, chrono::Utc::now()).await.unwrap();
    crate::events::weekly(&w.pool, at(7)).await.unwrap();
    assert!(w.round(0).await.iter().all(|e| e.kind != "digest.weekly"), "not in the first week, not before eight");
    // Everything above happened less than seven days before that Monday or it is not in the digest.
    w.sql(&format!("UPDATE media_items SET discovered_at = '{0}'; UPDATE game_scores SET achieved_at = '{0}'; UPDATE playback_sessions SET started_at = '{0}', last_heartbeat_at = '{0}'", at(0).to_rfc3339())).await;
    for _ in 0..3 {
        crate::events::weekly(&w.pool, at(8)).await.unwrap();
    }
    let events: Vec<_> = w.round(0).await.into_iter().filter(|e| e.kind == "digest.weekly").collect();
    assert_eq!(events.len(), 1);
    let key = w.key(&["events:read"], json!({"rate_limit": null})).await;
    let all = &w.seen(&key, "digest.weekly").await[0];
    assert_eq!((all["total"].as_i64(), all["counts"].clone()), (Some(3), json!([{"type": "movie", "count": 2}, {"type": "series", "count": 1, "episodes": 2}])), "{all}");
    assert_eq!((all["records"][0]["player"].as_str(), all["records"][0].get("private")), (Some("ada"), None));
    let watched: Vec<&str> = all["watched"].as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap()).collect();
    assert!(!watched.contains(&"Sekretny") && !all.to_string().contains("tajne"), "{all}");
    let only_a = w.key(&["events:read"], json!({"rate_limit": null, "libraries": [a]})).await;
    let some = &w.seen(&only_a, "digest.weekly").await[0];
    assert!(some.get("total").is_none() && !some.to_string().contains("Sekretny") && some.to_string().contains("Lis"), "{some}");
    w.close().await;
}

/// Every answer of the bot API has a description and an example, and the
/// examples have the fields the answers have.
#[test]
fn the_documented_examples_fit_their_schemas() {
    fn check(doc: &Value, schema: &Value, value: &Value, at: &str) {
        if let Some(name) = schema["$ref"].as_str().and_then(|r| r.rsplit('/').next()) {
            return check(doc, &doc["components"]["schemas"][name], value, at);
        }
        if let Some(options) = schema["oneOf"].as_array() {
            let real = options.iter().find(|o| o["type"] != "null").unwrap();
            if !value.is_null() {
                check(doc, real, value, at);
            }
            return;
        }
        if let Some(items) = value.as_array() {
            items.iter().for_each(|v| check(doc, &schema["items"], v, at));
            return;
        }
        let (Some(fields), Some(properties)) = (value.as_object(), schema["properties"].as_object()) else { return };
        for (name, v) in fields {
            let property = properties.get(name).unwrap_or_else(|| panic!("{at}.{name} is no field"));
            check(doc, property, v, &format!("{at}.{name}"));
        }
        for name in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            assert!(fields.contains_key(name), "{at}.{name} is missing");
        }
    }
    let state: SharedState = Arc::new(AppState::new(ServerMode::SetupRequired, lisek_auth::secrets::SecretBox::from_encoded_key(&lisek_auth::secrets::SecretBox::generate_encoded_key()).unwrap()));
    let doc = serde_json::to_value(crate::routes::build(&state).1).unwrap();
    let mut answers = 0;
    for (path, item) in doc["paths"].as_object().unwrap().iter().filter(|(p, _)| p.starts_with("/api/bot/")) {
        let get = &item["get"];
        assert!(get["summary"].as_str().is_some_and(|s| s.len() > 10) && item.as_object().unwrap().len() == 1, "{path}");
        assert!(get["security"].to_string().contains("lisek_api_key"), "{path}");
        let Some(name) = get["responses"]["200"]["content"]["application/json"]["schema"]["$ref"].as_str().and_then(|r| r.rsplit('/').next()) else { continue };
        let schema = &doc["components"]["schemas"][name];
        assert!(schema["example"].is_object(), "{name} has no example");
        check(&doc, schema, &schema["example"], name);
        answers += 1;
    }
    assert_eq!(answers, 9);
}
