//! Faza 50: seasons end to end — from what a plugin answers to the picture
//! a client is served — against a real database (opt-in,
//! `LISEK_TEST_DATABASE_URL`). The plugins are stand-ins
//! (`provider_registry::install_for_tests`), the pictures come from a small
//! server of the test; nothing leaves the machine.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use lisek_db::{EnrichTarget, PgPool};
use lisek_plugin_api::{
    MediaKind, MetadataProvider, MovieQuery, ProviderCandidate, ProviderEpisode, ProviderError,
    ProviderImage, ProviderMatch, ProviderSeason, ProviderSeasonDetails, SeriesQuery, extended,
};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, ConnectOptions};
use tower::ServiceExt;
use uuid::Uuid;

use crate::metadata_enrichment::{EnrichCache, enrich_item_cached};
use crate::state::{AppState, ServerMode, SharedState};

fn picture(width: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(width, 3)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn width_of(bytes: &[u8]) -> u32 {
    image::load_from_memory(bytes).unwrap().width()
}

/// `GET /<n>.png` answers a picture `n` pixels wide.
async fn picture_server() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let read = socket.read(&mut buf).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..read]).into_owned();
            let width = request
                .split(['/', '.'])
                .nth(1)
                .and_then(|n| n.parse().ok())
                .unwrap_or(1);
            let body = picture(width);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(&body).await;
        }
    });
    base
}

/// What a stand-in plugin knows.
#[derive(Default)]
struct Script {
    key: &'static str,
    fields: Mutex<Value>,
    poster: Mutex<Option<String>>,
    /// By season number.
    seasons: Mutex<Vec<ProviderSeasonDetails>>,
    calls: AtomicUsize,
    failing: AtomicU32,
}

struct Scripted(Arc<Script>);

impl Scripted {
    fn answer(&self) -> Result<Option<ProviderMatch>, ProviderError> {
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Some(ProviderMatch {
            fields: self.0.fields.lock().unwrap().clone(),
            poster_url: self.0.poster.lock().unwrap().clone(),
            ..ProviderMatch::default()
        }))
    }
}

#[async_trait]
impl MetadataProvider for Scripted {
    fn provider_key(&self) -> &'static str {
        self.0.key
    }
    async fn find_movie(
        &self,
        _: &MovieQuery<'_>,
        _: &str,
    ) -> Result<Option<ProviderMatch>, ProviderError> {
        self.answer()
    }
    async fn find_series(
        &self,
        _: &SeriesQuery<'_>,
        _: &str,
    ) -> Result<Option<ProviderMatch>, ProviderError> {
        self.answer()
    }
    async fn search(
        &self,
        _: MediaKind,
        _: &str,
        _: Option<i32>,
        _: &str,
    ) -> Result<Vec<ProviderCandidate>, ProviderError> {
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Vec::new())
    }
    async fn lookup(
        &self,
        _: MediaKind,
        _: &str,
        _: &str,
    ) -> Result<Option<ProviderMatch>, ProviderError> {
        self.answer()
    }
    async fn season_details(
        &self,
        _: &str,
        season: i32,
        _: &str,
    ) -> Result<ProviderSeasonDetails, ProviderError> {
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        if self.0.failing.load(Ordering::SeqCst) > 0 {
            return Err(ProviderError::Request("down".into()));
        }
        let seasons = self.0.seasons.lock().unwrap();
        Ok(seasons
            .get(usize::try_from(season).unwrap())
            .cloned()
            .unwrap_or_default())
    }
    fn capabilities(&self) -> &'static [extended::Capability] {
        const ALL: &[extended::Capability] =
            &[extended::free("videos"), extended::request("images")];
        ALL
    }
    async fn extended(
        &self,
        _: MediaKind,
        id: &str,
        kind: &str,
        _: &str,
    ) -> Result<Option<Value>, ProviderError> {
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Some(json!({ "of": id, "kind": kind })))
    }
    async fn season_posters(
        &self,
        _: &str,
        _: i32,
        _: &str,
    ) -> Result<Vec<ProviderImage>, ProviderError> {
        Ok(vec![
            ProviderImage {
                url: "https://img.example/a.jpg".into(),
                language: Some("pl".into()),
                ..ProviderImage::default()
            },
            ProviderImage {
                url: "javascript:alert(1)".into(),
                ..ProviderImage::default()
            },
        ])
    }
}

fn season(number: i32, poster: Option<String>, titles: &[&str]) -> ProviderSeasonDetails {
    ProviderSeasonDetails {
        season: Some(ProviderSeason {
            number,
            name: Some(format!("Sezon {number}")),
            poster_url: poster,
            air_year: Some(2000 + number),
            ..ProviderSeason::default()
        }),
        episodes: titles
            .iter()
            .zip(1..)
            .map(|(t, episode)| ProviderEpisode {
                season: number,
                episode,
                title: Some((*t).into()),
                ..ProviderEpisode::default()
            })
            .collect(),
    }
}

/// A server on a database of its own with one series: three seasons of one
/// episode each, on disk in a folder of its own.
struct Lab {
    admin: PgPool,
    database: String,
    pool: PgPool,
    app: Router,
    root: PathBuf,
    library: Uuid,
    token: String,
    viewer: String,
    /// One episode per season, in order.
    episodes: Vec<(Uuid, PathBuf)>,
    target: EnrichTarget,
}

impl Lab {
    async fn new() -> Option<Self> {
        let Ok(url) = std::env::var("LISEK_TEST_DATABASE_URL") else {
            eprintln!("LISEK_TEST_DATABASE_URL not set; skipping database test");
            return None;
        };
        let options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
        let admin = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_with(options.clone())
            .await
            .unwrap();
        let database = format!("lisek_f50_{}", Uuid::new_v4().simple());
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {database}")))
            .execute(&admin)
            .await
            .unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options.database(&database).disable_statement_logging())
            .await
            .unwrap();
        lisek_db::run_migrations(&pool).await.unwrap();

        let root = std::env::temp_dir().join(&database);
        let library = lisek_db::create_library(
            &pool,
            "Seriale",
            "tv_shows",
            &[root.display().to_string()],
            true,
        )
        .await
        .unwrap()
        .id;
        for number in 1..=3 {
            let folder = root.join(format!("Rojbers/Season {number:02}"));
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("S{number:02}E01.mkv")), b"video").unwrap();
        }
        let mut lab = Self {
            admin,
            database,
            app: Router::new(),
            root,
            library,
            token: String::new(),
            viewer: String::new(),
            episodes: Vec::new(),
            target: EnrichTarget::Series {
                title: "Rojbers".into(),
                year: None,
            },
            pool,
        };
        lab.scan().await;
        lab.episodes = sqlx::query_as::<_, (Uuid, String)>(
            "SELECT m.id, m.file_path FROM episodes e JOIN media_items m ON m.id = e.media_item_id ORDER BY e.season_number",
        )
        .fetch_all(&lab.pool)
        .await
        .unwrap()
        .into_iter()
        .map(|(id, file)| (id, file.into()))
        .collect();
        assert_eq!(lab.episodes.len(), 3);

        for (name, admin) in [("szef", true), ("widz", false)] {
            let id: Uuid = sqlx::query_scalar("INSERT INTO users (username, password_hash, is_admin) VALUES ($1, 'x', $2) RETURNING id")
                .bind(name)
                .bind(admin)
                .fetch_one(&lab.pool)
                .await
                .unwrap();
            let token = format!("faza50-{name}-{}", Uuid::new_v4().simple());
            let expires = chrono::Utc::now() + chrono::Duration::days(1);
            lisek_db::create_session(
                &lab.pool,
                id,
                &lisek_auth::hash_session_token(&token),
                "web",
                "Test",
                name,
                expires,
            )
            .await
            .unwrap();
            *(if admin {
                &mut lab.token
            } else {
                &mut lab.viewer
            }) = token;
        }
        let secrets = lisek_auth::secrets::SecretBox::from_encoded_key(
            &lisek_auth::secrets::SecretBox::generate_encoded_key(),
        )
        .unwrap();
        let state: SharedState =
            Arc::new(AppState::new(ServerMode::Ready(lab.pool.clone()), secrets));
        lab.app = crate::routes::build(&state).0.with_state(state);
        Some(lab)
    }

    async fn scan(&self) {
        let found: Vec<_> = (1..=3)
            .map(|number| {
                lisek_library::ScanResult::Episode(lisek_library::ScannedEpisode { identity: Default::default(), aired: None,
                    file_path: self
                        .root
                        .join(format!("Rojbers/Season {number:02}/S{number:02}E01.mkv")),
                    series_title: "Rojbers".into(),
                    season: number,
                    episode: 1,
                    end_episode: None,
                    file: lisek_library::FileFacts {
                        size_bytes: Some(5),
                        modified: None,
                    },
                })
            })
            .collect();
        lisek_db::persist_scan_results(&self.pool, self.library, &found)
            .await
            .unwrap();
    }

    /// A plugin of this lab, enabled in the database too.
    async fn plugin(&self, key: &'static str, priority: i32, fields: Value) -> Arc<Script> {
        let script = Arc::new(Script {
            key,
            fields: Mutex::new(fields),
            ..Script::default()
        });
        crate::provider_registry::install_for_tests(
            &self.database,
            Box::new(Scripted(script.clone())),
        );
        sqlx::query("UPDATE provider_config SET enabled = true, priority = $2, settings = jsonb_build_object('api_key', $3::text) WHERE provider_key = $1")
            .bind(key)
            .bind(priority)
            .bind(&self.database)
            .execute(&self.pool)
            .await
            .unwrap();
        script
    }

    /// One pass over the series, as a scan or a refresh does it.
    async fn enrich(&self, plugins: &[&str]) {
        let providers: Vec<_> = plugins
            .iter()
            .map(|k| ((*k).to_owned(), self.database.clone()))
            .collect();
        let mut cache = EnrichCache::default();
        for (id, file) in &self.episodes {
            let outcome = enrich_item_cached(
                &mut cache,
                &self.pool,
                &crate::http_client::pictures(),
                &self.root.join("config"),
                &providers,
                *id,
                &self.target,
                file,
                true,
                "pl",
                None,
            )
            .await;
            assert!(outcome.matched);
        }
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Vec<u8>) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("LisekMovie Token={token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        (
            status,
            axum::body::to_bytes(response.into_body(), 4 << 20)
                .await
                .unwrap()
                .to_vec(),
        )
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        let (status, body) = self.call(Method::GET, path, &self.token, None).await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// The width of the poster a client is served for a season.
    async fn served(&self, season: i32) -> u32 {
        let path = format!("/api/media/{}/seasons/{season}/poster", self.episodes[0].0);
        let (status, body) = self.call(Method::GET, &path, &self.token, None).await;
        assert_eq!(status, StatusCode::OK, "season {season}");
        width_of(&body)
    }

    async fn names(&self) -> Vec<Option<String>> {
        sqlx::query_scalar("SELECT name FROM seasons ORDER BY season_number")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    async fn close(self) {
        drop(self.app);
        self.pool.close().await;
        sqlx::query(AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            self.database
        )))
        .execute(&self.admin)
        .await
        .unwrap();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn every_season_shows_its_own_poster_and_a_chosen_one_stays() {
    let Some(lab) = Lab::new().await else { return };
    let img = picture_server().await;
    let tmdb = lab
        .plugin(
            "tmdb",
            1,
            json!({ "tmdb_id": 7, "overview": "x", "genres": ["Drama"] }),
        )
        .await;
    *tmdb.poster.lock().unwrap() = Some(format!("{img}/100.png"));
    *tmdb.seasons.lock().unwrap() = vec![
        ProviderSeasonDetails::default(),
        season(1, Some(format!("{img}/11.png")), &["Pierwszy"]),
        season(2, Some(format!("{img}/12.png")), &["Drugi"]),
        season(3, None, &["Trzeci"]),
    ];
    lab.enrich(&["tmdb"]).await;

    // Two posters of their own, and the series' one where there is none.
    assert_eq!(
        (
            lab.served(1).await,
            lab.served(2).await,
            lab.served(3).await
        ),
        (11, 12, 100)
    );
    assert_eq!(
        lab.names().await,
        ["Sezon 1", "Sezon 2", "Sezon 3"].map(|n| Some(n.to_owned()))
    );
    let first = lab.episodes[0].0;
    let (_, page) = lab
        .get(&format!("/api/media/{first}/seasons/2/episodes"))
        .await;
    assert_eq!(page["episodes"][0]["title"], "Drugi", "{page}");
    // One match and three seasons, each asked for in Polish and at most once
    // more in English for what Polish lacks.
    let calls = tmdb.calls.load(Ordering::SeqCst);
    assert!((4..=8).contains(&calls), "{calls} requests");

    // The list to choose from: clean addresses, for administrators only.
    let choices = format!("/api/admin/media/{first}/seasons/1/posters");
    let (status, list) = lab.get(&choices).await;
    assert_eq!(
        (status, list["posters"].as_array().unwrap().len()),
        (StatusCode::OK, 1),
        "{list}"
    );
    assert_eq!(
        (
            &list["posters"][0]["provider"],
            &list["posters"][0]["language"]
        ),
        (&json!("tmdb"), &json!("pl"))
    );
    assert_eq!(
        lab.call(Method::GET, &choices, &lab.viewer, None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        lab.get(&format!("/api/admin/media/{first}/seasons/9/posters"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // A poster set by hand on season 1.
    let mut request = Request::builder()
        .method(Method::PUT)
        .uri(format!("/api/admin/media/{first}/seasons/1/poster"))
        .header(
            header::AUTHORIZATION,
            format!("LisekMovie Token={}", lab.token),
        )
        .header(header::CONTENT_TYPE, "image/png")
        .body(Body::from(picture(55)))
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
    assert_eq!(
        lab.app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(lab.served(1).await, 55);

    // It survives a rescan and a refresh; season 2 follows the provider.
    *tmdb.seasons.lock().unwrap() = vec![
        ProviderSeasonDetails::default(),
        season(1, Some(format!("{img}/21.png")), &["Pierwszy"]),
        season(2, Some(format!("{img}/22.png")), &["Drugi"]),
        season(3, None, &["Trzeci"]),
    ];
    lab.scan().await;
    lab.enrich(&["tmdb"]).await;
    assert_eq!((lab.served(1).await, lab.served(2).await), (55, 22));

    // The provider is down: nothing is taken away.
    tmdb.failing.store(1, Ordering::SeqCst);
    lab.enrich(&["tmdb"]).await;
    assert_eq!((lab.served(1).await, lab.served(2).await), (55, 22));
    tmdb.failing.store(0, Ordering::SeqCst);

    // The provider dropped season 2's poster: back to the series' one.
    tmdb.seasons.lock().unwrap()[2] = season(2, None, &["Drugi"]);
    lab.enrich(&["tmdb"]).await;
    assert_eq!((lab.served(2).await, lab.served(3).await), (100, 100));
    tmdb.seasons.lock().unwrap()[2] = season(2, Some(format!("{img}/22.png")), &["Drugi"]);
    lab.enrich(&["tmdb"]).await;

    // Fix match to a plugin that knows nothing about seasons.
    sqlx::query("UPDATE provider_config SET enabled = false WHERE provider_key = 'tmdb'")
        .execute(&lab.pool)
        .await
        .unwrap();
    let anisearch = lab
        .plugin(
            "anilist",
            2,
            json!({ "anilist_id": 5, "title": "Rojbers", "overview": "y" }),
        )
        .await;
    *anisearch.poster.lock().unwrap() = Some(format!("{img}/200.png"));
    let (status, body) = lab
        .call(
            Method::POST,
            &format!("/api/media/{first}/identify"),
            &lab.token,
            Some(json!({ "provider": "anilist", "provider_id": "5" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    // The old match's season name and poster are gone, the chosen one stays.
    assert_eq!((lab.served(1).await, lab.served(2).await), (55, 200));
    assert_eq!(lab.names().await, [None, None, None]);
    let (_, page) = lab
        .get(&format!("/api/media/{first}/seasons/2/episodes"))
        .await;
    assert_ne!(
        page["episodes"][0]["title"], "Drugi",
        "the old match's episode titles are gone: {page}"
    );
    lab.close().await;
}

/// AniList knows covers of seasons and no episodes; another plugin whose id
/// is known fills them in.
#[tokio::test]
async fn a_plugin_without_episodes_is_completed_by_the_next_one() {
    let Some(lab) = Lab::new().await else { return };
    let img = picture_server().await;
    let anilist = lab
        .plugin(
            "anilist",
            1,
            json!({ "anilist_id": 5, "overview": "x", "genres": ["Anime"] }),
        )
        .await;
    *anilist.poster.lock().unwrap() = Some(format!("{img}/100.png"));
    *anilist.seasons.lock().unwrap() = vec![
        ProviderSeasonDetails::default(),
        season(1, Some(format!("{img}/31.png")), &[]),
        season(2, Some(format!("{img}/32.png")), &[]),
    ];
    let tmdb = lab
        .plugin("tmdb", 2, json!({ "tmdb_id": 7, "overview": "z" }))
        .await;
    *tmdb.seasons.lock().unwrap() = vec![
        ProviderSeasonDetails::default(),
        season(1, Some(format!("{img}/41.png")), &["Jeden"]),
        season(2, None, &["Dwa"]),
        season(3, Some(format!("{img}/43.png")), &["Trzy"]),
    ];
    lab.enrich(&["anilist", "tmdb"]).await;
    // Both entries' own covers from AniList, the third season from TMDB.
    assert_eq!(
        (
            lab.served(1).await,
            lab.served(2).await,
            lab.served(3).await
        ),
        (31, 32, 43)
    );
    let (_, page) = lab
        .get(&format!(
            "/api/media/{}/seasons/2/episodes",
            lab.episodes[0].0
        ))
        .await;
    assert_eq!(page["episodes"][0]["title"], "Dwa", "{page}");
    // A switched-off plugin is not asked at all.
    let before = tmdb.calls.load(Ordering::SeqCst);
    lab.enrich(&["anilist"]).await;
    assert_eq!(tmdb.calls.load(Ordering::SeqCst), before);
    lab.close().await;
}

/// Extra data: what comes for free is kept once per series and readable
/// from every episode; what costs a request waits for the switch.
#[tokio::test]
async fn extra_data_is_kept_and_costly_kinds_wait_for_the_switch() {
    let Some(lab) = Lab::new().await else { return };
    let videos = json!([{ "site": "YouTube", "key": "abc" }]);
    let tmdb = lab
        .plugin(
            "tmdb",
            1,
            json!({ "tmdb_id": 7, "overview": "x", "_extended": { "videos": videos } }),
        )
        .await;
    lab.enrich(&["tmdb"]).await;
    let last = lab.episodes[2].0;
    let path = format!("/api/admin/media/{last}/external-metadata");
    let (status, found) = lab.get(&path).await;
    assert_eq!(
        (status, found["items"].as_array().unwrap().len()),
        (StatusCode::OK, 1),
        "{found}"
    );
    let row = &found["items"][0];
    assert_eq!(
        (&row["provider"], &row["kind"], &row["locale"]),
        (&json!("tmdb"), &json!("videos"), &json!("pl"))
    );
    assert_eq!(row["payload"], videos);
    let count = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM item_external_metadata")
            .fetch_one(&lab.pool)
            .await
            .unwrap()
    };
    assert_eq!(count().await, 1, "once per series, not per episode");
    // The hidden key never reaches the item itself.
    let leaked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM media_items WHERE metadata::text LIKE '%_extended%'",
    )
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    assert_eq!(leaked, 0);
    assert_eq!(
        lab.call(Method::GET, &path, &lab.viewer, None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        lab.get(&format!(
            "/api/admin/media/{}/external-metadata",
            Uuid::new_v4()
        ))
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // Off by default: no request.
    let providers = vec![("tmdb".to_owned(), lab.database.clone())];
    let before = tmdb.calls.load(Ordering::SeqCst);
    crate::external_metadata::fetch_missing(&lab.pool, &providers, "pl").await;
    assert_eq!(tmdb.calls.load(Ordering::SeqCst), before);
    let switch = "/api/admin/extended-metadata";
    let (_, categories) = lab.get(switch).await;
    assert_eq!(
        categories["categories"][0],
        json!({ "kind": "images", "providers": ["TMDB"], "enabled": false })
    );
    let (status, _) = lab
        .call(
            Method::PUT,
            switch,
            &lab.token,
            Some(json!({ "kinds": ["nonsense"] })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = lab
        .call(
            Method::PUT,
            switch,
            &lab.token,
            Some(json!({ "kinds": ["images"] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // On: one request for the series, and none while it is fresh.
    for _ in 0..2 {
        crate::external_metadata::fetch_missing(&lab.pool, &providers, "pl").await;
        assert_eq!(
            (tmdb.calls.load(Ordering::SeqCst), count().await),
            (before + 1, 2)
        );
    }
    // Too large a payload is refused, the stored one stays.
    let big = Value::String("x".repeat(lisek_db::external_metadata::MAX_PAYLOAD));
    assert!(
        !lisek_db::external_metadata::save(
            &lab.pool,
            lab.episodes[0].0,
            "tmdb",
            "videos",
            "pl",
            &big
        )
        .await
        .unwrap()
    );
    assert_eq!(lab.get(&path).await.1["items"].as_array().unwrap().len(), 2);
    // A removed item takes its data along.
    sqlx::query("DELETE FROM media_items")
        .execute(&lab.pool)
        .await
        .unwrap();
    assert_eq!(count().await, 0);
    lab.close().await;
}

/// The connection test: for administrators, with a code instead of the
/// provider's own words, and never the key.
#[tokio::test]
async fn a_plugin_is_tested_from_the_panel() {
    let Some(lab) = Lab::new().await else { return };
    let plugin = lab.plugin("tvdb", 1, json!({})).await;
    sqlx::query("UPDATE provider_config SET enabled = false WHERE provider_key = 'tvdb'")
        .execute(&lab.pool)
        .await
        .unwrap();
    let test = |key: &'static str, token: String| {
        let lab = &lab;
        async move {
            let (status, body) = lab
                .call(
                    Method::POST,
                    &format!("/api/admin/providers/{key}/test"),
                    &token,
                    None,
                )
                .await;
            (
                status,
                serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null)["code"].clone(),
            )
        }
    };
    let admin = || lab.token.clone();
    assert_eq!(
        test("tvdb", lab.viewer.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(plugin.calls.load(Ordering::SeqCst), 0);
    assert_eq!(test("tvdb", admin()).await, (StatusCode::OK, json!("ok")));
    assert_eq!(
        test("tvdb", admin()).await,
        (StatusCode::OK, json!("too_soon"))
    );
    assert_eq!(plugin.calls.load(Ordering::SeqCst), 1);
    assert_eq!(test("audiodb", admin()).await.1, "not_implemented");
    assert_eq!(test("imvdb", admin()).await.1, "no_key");
    assert_eq!(test("nothing", admin()).await.0, StatusCode::NOT_FOUND);
    let (_, list) = lab.get("/api/admin/providers").await;
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["provider_key"] == "tvdb")
        .unwrap()
        .clone();
    assert_eq!(row["last_state"], "ok", "{row}");
    assert!(
        !list.to_string().contains(&lab.database),
        "the key is never part of an answer"
    );
    lab.close().await;
}

/// The pass every six hours leaves fresh items alone; one started by hand
/// does not.
#[tokio::test]
async fn fresh_items_are_not_fetched_again_by_the_timer() {
    let Some(lab) = Lab::new().await else { return };
    let tmdb = lab
        .plugin("tmdb", 1, json!({ "tmdb_id": 7, "overview": "x" }))
        .await;
    *tmdb.seasons.lock().unwrap() = vec![
        ProviderSeasonDetails::default(),
        season(1, None, &["Jeden"]),
        season(2, None, &["Dwa"]),
    ];
    let due = |stale| {
        let pool = lab.pool.clone();
        async move {
            lisek_db::list_unlocked_items_for_refresh(&pool, stale)
                .await
                .unwrap()
                .len()
        }
    };
    assert_eq!(due(true).await, 3, "never matched");
    lab.enrich(&["tmdb"]).await;
    assert_eq!((due(true).await, due(false).await), (0, 3));
    // A day later only the episode without a title yet; after three, all.
    sqlx::query("UPDATE media_items SET updated_at = now() - interval '1 day'")
        .execute(&lab.pool)
        .await
        .unwrap();
    assert_eq!(due(true).await, 1);
    sqlx::query("UPDATE media_items SET updated_at = now() - interval '4 days'")
        .execute(&lab.pool)
        .await
        .unwrap();
    assert_eq!(due(true).await, 3);
    assert!(Path::new(&lab.root).exists());
    lab.close().await;
}
