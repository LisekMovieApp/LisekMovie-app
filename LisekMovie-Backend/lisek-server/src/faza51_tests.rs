//! Faza 51 end to end: files on disk, the real scan, stand-in metadata
//! plugins, the problems found and the merge, against a real database
//! (opt-in, `LISEK_TEST_DATABASE_URL`). Nothing leaves the machine.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use lisek_db::PgPool;
use lisek_db::health::Filter;
use lisek_plugin_api::{DirectId, MediaKind, MetadataProvider, MovieQuery, ProviderCandidate, ProviderError, ProviderMatch, SeriesQuery};
use serde_json::json;
use sqlx::{AssertSqlSafe, ConnectOptions};
use uuid::Uuid;

use crate::state::{AppState, ServerMode, SharedState};

struct Entry {
    id: &'static str,
    imdb: Option<&'static str>,
    title: &'static str,
    original: &'static str,
    /// What a search finds it by, lower case.
    searches: &'static [&'static str],
    year: i32,
}

/// A plugin with a small catalogue that writes down what it was asked.
struct Catalogue {
    key: &'static str,
    entries: Vec<Entry>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Catalogue {
    fn note(&self, what: String) {
        self.asked.lock().unwrap().push(what);
    }

    fn answer(&self, entry: Option<&Entry>) -> Result<Option<ProviderMatch>, ProviderError> {
        Ok(entry.map(|e| {
            let mut fields = json!({
                "title": e.title, "original_title": e.original, "original_language": "en", "year": e.year, "overview": "Opis", "genres": ["Drama"],
            });
            fields[format!("{}_id", self.key)] = e.id.parse::<i64>().unwrap().into();
            if let Some(imdb) = e.imdb {
                fields["imdb_id"] = imdb.into();
            }
            ProviderMatch { fields, ..ProviderMatch::default() }
        }))
    }
}

#[async_trait]
impl MetadataProvider for Catalogue {
    fn provider_key(&self) -> &'static str {
        self.key
    }
    async fn find_movie(&self, q: &MovieQuery<'_>, _: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        self.note(format!("find {}", q.title));
        self.answer(self.entries.iter().find(|e| e.searches.contains(&q.title.to_lowercase().as_str())))
    }
    async fn find_series(&self, q: &SeriesQuery<'_>, _: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        self.note(format!("find {}", q.title));
        self.answer(self.entries.iter().find(|e| e.searches.contains(&q.title.to_lowercase().as_str())))
    }
    async fn search(&self, _: MediaKind, _: &str, _: Option<i32>, _: &str) -> Result<Vec<ProviderCandidate>, ProviderError> {
        Ok(Vec::new())
    }
    async fn lookup(&self, _: MediaKind, id: &str, _: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        self.note(format!("lookup {id}"));
        self.answer(self.entries.iter().find(|e| e.id == id))
    }
    async fn lookup_by_id(&self, _: MediaKind, id: &DirectId, _: &str) -> Result<Option<ProviderCandidate>, ProviderError> {
        let DirectId::Imdb(imdb) = id else { return Ok(None) };
        self.note(format!("imdb {imdb}"));
        Ok(self.entries.iter().find(|e| e.imdb == Some(imdb.as_str())).map(|e| ProviderCandidate { provider_id: e.id.into(), title: e.title.into(), year: Some(e.year), overview: String::new(), poster_url: None }))
    }
}

struct Lab {
    admin: PgPool,
    database: String,
    pool: PgPool,
    state: SharedState,
    root: PathBuf,
}

impl Lab {
    async fn new() -> Option<Lab> {
        let Ok(url) = std::env::var("LISEK_TEST_DATABASE_URL") else {
            eprintln!("LISEK_TEST_DATABASE_URL not set; skipping database test");
            return None;
        };
        let options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
        let admin = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect_with(options.clone()).await.unwrap();
        let database = format!("lisek_f51_{}", Uuid::new_v4().simple());
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {database}"))).execute(&admin).await.unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new().max_connections(8).connect_with(options.database(&database).disable_statement_logging()).await.unwrap();
        lisek_db::run_migrations(&pool).await.unwrap();
        sqlx::query("UPDATE server_settings SET default_language = 'pl', file_management = '{\"stable_seconds\": 0}'").execute(&pool).await.unwrap();
        let secrets = lisek_auth::secrets::SecretBox::from_encoded_key(&lisek_auth::secrets::SecretBox::generate_encoded_key()).unwrap();
        let state: SharedState = Arc::new(AppState::new(ServerMode::Ready(pool.clone()), secrets));
        let root = std::env::temp_dir().join(&database);
        Some(Lab { admin, database, pool, state, root })
    }

    fn write(&self, files: &[&str]) {
        for file in files {
            let path = self.root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("video {file}")).unwrap();
            // Long settled: the scan does not wait for it to stop growing.
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
            std::fs::File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
        }
    }

    async fn library(&self, kind: &str, folders: &[&str]) -> Uuid {
        let roots: Vec<String> = folders.iter().map(|f| self.root.join(f).display().to_string()).collect();
        lisek_db::create_library(&self.pool, kind, kind, &roots, false).await.unwrap().id
    }

    async fn plugin(&self, key: &'static str, entries: Vec<Entry>) -> Arc<Mutex<Vec<String>>> {
        let asked = Arc::new(Mutex::new(Vec::new()));
        crate::provider_registry::install_for_tests(&self.database, Box::new(Catalogue { key, entries, asked: asked.clone() }));
        sqlx::query("UPDATE provider_config SET enabled = true, priority = 1, settings = jsonb_build_object('api_key', $2::text) WHERE provider_key = $1")
            .bind(key)
            .bind(&self.database)
            .execute(&self.pool)
            .await
            .unwrap();
        asked
    }

    async fn scan(&self, library: Uuid) -> lisek_db::scan_jobs::ScanJob {
        let (job, _) = lisek_db::scan_jobs::enqueue(&self.pool, library, None).await.unwrap();
        crate::scan_jobs::run_next(&self.state, &self.pool).await;
        lisek_db::scan_jobs::get(&self.pool, job.id).await.unwrap().unwrap()
    }

    async fn series(&self) -> Vec<(String, i32)> {
        sqlx::query_as("SELECT title, episode_count FROM series ORDER BY title COLLATE \"C\"").fetch_all(&self.pool).await.unwrap()
    }

    async fn issues(&self, kind: &str) -> Vec<lisek_db::health::Issue> {
        lisek_db::health::list(&self.pool, &Filter { kinds: vec![kind.into()], status: "open".into(), limit: 50, ..Filter::default() }).await.unwrap().0
    }

    async fn end(self) {
        self.pool.close().await;
        let _ = sqlx::query(AssertSqlSafe(format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.database))).execute(&self.admin).await;
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn show(id: &'static str, title: &'static str, original: &'static str, searches: &'static [&'static str], year: i32) -> Entry {
    Entry { id, imdb: None, title, original, searches, year }
}

#[tokio::test]
async fn a_first_scan_of_a_real_collection() {
    let Some(lab) = Lab::new().await else { return };
    let asked = lab
        .plugin(
            "tvdb",
            vec![
                show("10", "Ciężarówką przez Route 66", "Ice Road Truckers", &["ciezarowka przez route 66"], 2010),
                show("20", "Dom z papieru", "La casa de papel", &["la casa de papel", "dom z papieru"], 2017),
                show("30", "Na ratunek 112", "Na ratunek 112", &["na ratunek 112"], 2016),
                show("40", "Battlestar Galactica", "Battlestar Galactica", &["battlestar galactica"], 2004),
            ],
        )
        .await;
    lab.write(&[
        "a/Na ratunek 112/Season 1/Na Ratunek 112 - S01E01.mkv",
        "a/Na ratunek 112/Season 1/Na ratunek 112 - S01E02.mkv",
        "a/Ciezarowka przez Route 66/S01E01.mkv",
        "a/La casa de papel/Season 1/S01E01.mkv",
        "b/Dom z papieru/Sezon 2/S02E01.mkv",
        "a/Battlestar Galactica (1978)/S01E01.mkv",
        "a/Nieznany/S01E01.mkv",
        "a/Jakiś film (2020).mkv",
        "a/Spakowany/film.rar",
    ]);
    let library = lab.library("tv_shows", &["a", "b"]).await;
    let job = lab.scan(library).await;
    assert_eq!((job.status.as_str(), job.episodes_found, job.unrecognized), ("completed", 7, 1), "{job:?}");

    // One series a folder; two names of one id, both new, are one; accents
    // come back; a match of another year is no match.
    let expected = [("Battlestar Galactica", 1), ("Ciężarówką przez Route 66", 1), ("Dom z papieru", 2), ("Na ratunek 112", 2), ("Nieznany", 1)].map(|(t, n)| (t.to_string(), n));
    let mut found = lab.series().await;
    found.sort();
    let mut wanted = expected.to_vec();
    wanted.sort();
    assert_eq!(found, wanted);
    let unmatched = lab.issues("unmatched").await;
    assert_eq!(unmatched.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Battlestar Galactica", "Nieznany"], "the match of 2004 is another series");
    assert_eq!(lab.issues("film_among_series").await.len(), 1);
    assert_eq!(lab.issues("empty_folder").await.len(), 1);
    assert!(lab.issues("duplicate_series").await.is_empty());
    assert_eq!(asked.lock().unwrap().iter().filter(|a| a.as_str() == "find Nieznany").count(), 1, "asked once a series");

    // Nothing of the first scan is "new"; what comes later is.
    let first: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar("SELECT first_scan_at FROM libraries").fetch_one(&lab.pool).await.unwrap();
    assert!(first.is_some());

    // Again: nothing is created, renamed or asked by title.
    asked.lock().unwrap().clear();
    let again = lab.scan(library).await;
    assert_eq!((again.status.as_str(), lab.series().await.len()), ("completed", 5));
    assert!(asked.lock().unwrap().iter().all(|a| !a.contains("Ciężarówką") && !a.contains("papel")), "{:?}", asked.lock().unwrap());
    // A new episode in the folder of the old name, under the new title.
    lab.write(&["a/La casa de papel/Season 1/la.casa.de.papel.s01e02.mkv"]);
    lab.scan(library).await;
    assert!(lab.series().await.contains(&("Dom z papieru".to_string(), 3)));
    lab.end().await;
}

#[tokio::test]
async fn an_id_in_the_name_is_looked_up_before_any_title() {
    let Some(lab) = Lab::new().await else { return };
    let film = |id, imdb, title, searches| Entry { id, imdb, title, original: "In English", searches, year: 2009 };
    let asked = lab
        .plugin(
            "tmdb",
            vec![
                film("900", Some("tt1337032"), "Chłopaki z baraków: Odliczanie", &["nothing"]),
                film("901", Some("tt0000901"), "Zły film", &["chłopaki z baraków countdown to liquor day"]),
                film("902", None, "Alfa", &["alfa"]),
                film("603", Some("tt0133093"), "Matrix", &["matrix"]),
            ],
        )
        .await;
    lab.write(&[
        "Chłopaki_z_baraków_Countdown_to_Liquor_Day (2009) [imdbid-tt1337032]/Chłopaki_z_baraków_Countdown_to_Liquor_Day.mkv",
        // An id nobody knows: the title still finds it.
        "Alfa (2009) [imdbid-tt7777777].mkv",
        "The.Matrix.{tmdb-603}.1999.1080p.mkv",
        // An id nobody knows and a title nobody knows.
        "Beta (2009) [tvdbid-55].mkv",
    ]);
    let library = lab.library("movies", &[""]).await;
    lab.scan(library).await;
    let rows: Vec<(String, Option<String>, Option<i32>)> =
        sqlx::query_as("SELECT title, metadata->'provider_data'->>'imdb_id', (metadata->'provider_data'->>'tmdb_id')::int FROM media_items ORDER BY 1").fetch_all(&lab.pool).await.unwrap();
    assert_eq!(
        rows,
        [
            ("Alfa".to_string(), Some("tt7777777".to_string()), Some(902)),
            ("Beta".to_string(), None, None),
            ("Chłopaki z baraków: Odliczanie".to_string(), Some("tt1337032".to_string()), Some(900)),
            ("Matrix".to_string(), Some("tt0133093".to_string()), Some(603)),
        ]
    );
    let log = asked.lock().unwrap().clone();
    assert!(log.contains(&"imdb tt1337032".to_string()) && log.contains(&"lookup 603".to_string()), "{log:?}");
    assert!(!log.iter().any(|a| a.starts_with("find Chłopaki") || a.starts_with("find The Matrix")), "{log:?}");
    // The id of the name is the item's external id, found or not.
    let kept: Option<i32> = sqlx::query_scalar("SELECT (metadata->'provider_data'->>'tvdb_id')::int FROM media_items WHERE title = 'Beta'").fetch_one(&lab.pool).await.unwrap();
    assert_eq!(kept, Some(55));
    let unmatched = lab.issues("unmatched").await;
    assert_eq!(unmatched.len(), 1);
    assert_eq!(unmatched[0].details["ids"], json!({"tvdb": "55"}));
    lab.end().await;
}

/// A plugin that knows one film by its IMDb id and says just `fields` of it.
struct OneFilm {
    key: &'static str,
    id: &'static str,
    fields: serde_json::Value,
}

#[async_trait]
impl MetadataProvider for OneFilm {
    fn provider_key(&self) -> &'static str {
        self.key
    }
    async fn find_movie(&self, _: &MovieQuery<'_>, _: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        Ok(None)
    }
    async fn find_series(&self, _: &SeriesQuery<'_>, _: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        Ok(None)
    }
    async fn search(&self, _: MediaKind, _: &str, _: Option<i32>, _: &str) -> Result<Vec<ProviderCandidate>, ProviderError> {
        Ok(Vec::new())
    }
    async fn lookup(&self, _: MediaKind, id: &str, _: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        Ok((id == self.id).then(|| ProviderMatch { fields: self.fields.clone(), ..ProviderMatch::default() }))
    }
    async fn lookup_by_id(&self, _: MediaKind, id: &DirectId, _: &str) -> Result<Option<ProviderCandidate>, ProviderError> {
        let known = matches!(id, DirectId::Imdb(imdb) if self.fields["imdb_id"] == imdb.as_str());
        Ok(known.then(|| ProviderCandidate { provider_id: self.id.into(), title: String::new(), year: None, overview: String::new(), poster_url: None }))
    }
}

/// IMDb calls "Listy do M. 4" "Letters to Santa 4", does not say in which
/// language, and knows no collections. Alone it leaves the title of the
/// file's name; with TMDB below it, the title and the collection are TMDB's.
/// Which of the two matches the film is the administrator's order.
#[tokio::test]
async fn an_imdb_id_in_the_name_does_not_make_the_title_english() {
    let Some(lab) = Lab::new().await else { return };
    let imdb = OneFilm { key: "imdb", id: "tt13162484", fields: json!({"imdb_id": "tt13162484", "title": "Letters to Santa 4", "year": 2021}) };
    let tmdb = OneFilm {
        key: "tmdb",
        id: "792219",
        fields: json!({
            "tmdb_id": 792219, "imdb_id": "tt13162484", "title": "Listy do M. 4", "original_title": "Listy do M. 4", "original_language": "pl",
            "year": 2021, "overview": "Opis", "genres": ["Komedia"], "collection": {"id": "1", "name": "Listy do M. - Kolekcja"},
        }),
    };
    for plugin in [imdb, tmdb] {
        crate::provider_registry::install_for_tests(&lab.database, Box::new(plugin));
    }
    let enable = async |key: &str, priority: i32| {
        sqlx::query("UPDATE provider_config SET enabled = true, priority = $2, settings = jsonb_build_object('api_key', $3::text) WHERE provider_key = $1")
            .bind(key)
            .bind(priority)
            .bind(&lab.database)
            .execute(&lab.pool)
            .await
            .unwrap();
    };
    let films = async || -> Vec<(Uuid, String, Option<String>, Option<String>)> {
        sqlx::query_as(
            "SELECT m.id, m.title, m.metadata->>'provider', c.name FROM media_items m \
             LEFT JOIN collection_items ci ON ci.media_item_id = m.id LEFT JOIN collections c ON c.id = ci.collection_id ORDER BY m.file_path",
        )
        .fetch_all(&lab.pool)
        .await
        .unwrap()
    };
    let right = |film: &(Uuid, String, Option<String>, Option<String>), by: &str| {
        assert_eq!((film.1.as_str(), film.2.as_deref(), film.3.as_deref()), ("Listy do M. 4", Some(by), Some("Listy do M. - Kolekcja")));
    };

    enable("imdb", 0).await;
    lab.write(&["a/Listy_do_M_4 (2021) [imdbid-tt13162484]/Listy do M 4 (2021) [imdbid-tt13162484].mkv"]);
    let first = lab.library("movies", &["a"]).await;
    lab.scan(first).await;
    let before = films().await;
    assert_eq!((before[0].1.as_str(), before[0].2.as_deref(), before[0].3.as_deref()), ("Listy do M 4", Some("imdb"), None));

    // IMDb stays the first of the administrator's order.
    enable("tmdb", 1).await;
    crate::refetch::refetch(&lab.state, &lab.pool, &[before[0].0]).await.unwrap();
    right(&films().await[0], "imdb");

    // TMDB first: a new film is TMDB's, the old one stays with its plugin.
    enable("imdb", 2).await;
    lab.write(&["b/Listy_do_M_4 (2021) [imdbid-tt13162484]/Listy do M 4 (2021) [imdbid-tt13162484].mkv"]);
    let second = lisek_db::create_library(&lab.pool, "second", "movies", &[lab.root.join("b").display().to_string()], false).await.unwrap().id;
    lab.scan(second).await;
    let after = films().await;
    assert_eq!(after.len(), 2);
    right(&after[0], "imdb");
    right(&after[1], "tmdb");
    // One collection, not one for each plugin.
    let collections: i64 = sqlx::query_scalar("SELECT count(*) FROM collections").fetch_one(&lab.pool).await.unwrap();
    assert_eq!(collections, 1);
    lab.end().await;
}

/// "Złomowisko PL" is TheTVDB's 319295; TMDB's 319295 is a Dutch series of
/// 1994, and the folder has that number as TMDB's.
#[tokio::test]
async fn a_number_of_another_service_in_the_name_is_found_out() {
    let Some(lab) = Lab::new().await else { return };
    let entry = |id, imdb, title, original, searches, year| Entry { id, imdb: Some(imdb), title, original, searches, year };
    let folder = "a/Złomowisko_PL (2015) [tmdbid-319295]";
    lab.write(&[&format!("{folder}/Season 01/zlomowiskopl s01e01.mkv"), &format!("{folder}/Season 01/zlomowiskopl s01e02.mkv"), "a/Inny (2015) [tmdbid-7]/S01E01.mkv", "a/Trzeci (2015) [tmdbid-8]/S01E01.mkv"]);
    let library = lab.library("tv_shows", &["a"]).await;
    let tmdb = lab
        .plugin(
            "tmdb",
            vec![
                entry("319295", "tt1887233", "Madelief: Throwing with dolls", "Madelief: Met de poppen gooien", &[], 1994),
                entry("88437", "tt12325168", "Złomowisko PL", "Złomowisko PL", &[], 2015),
                // An id is believed when nothing better is known, whatever the title.
                entry("7", "tt0000007", "Something Else", "Something Else", &[], 1990),
                entry("8", "tt0000008", "Zupełnie co innego", "Else", &[], 1990),
                entry("88", "tt0000088", "Trzeci", "Third", &["trzeci"], 2015),
            ],
        )
        .await;
    // With TMDB alone the wrong series is all there is: the panel says so.
    lab.scan(library).await;
    let doubtful = lab.issues("doubtful_match").await;
    assert_eq!(doubtful.len(), 2, "{doubtful:?}");
    let wrong = doubtful.iter().find(|i| i.details["matched_year"] == 1994).unwrap();
    assert_eq!((&wrong.details["asked_title"], &wrong.details["year"]), (&json!("Złomowisko PL"), &json!(2015)));
    // The exact title and year are a better answer than an id of neither.
    assert_eq!(lab.issues("wrong_name_id").await.iter().map(|i| i.details["wrong_ids"].clone()).collect::<Vec<_>>(), [json!({"tmdb": "8"})]);

    // TheTVDB knows the number.
    lab.plugin("tvdb", vec![entry("319295", "tt12325168", "Złomowisko PL", "Złomowisko PL", &["złomowisko pl"], 2015)]).await;
    lab.scan(library).await;
    type Row = (String, Option<String>, Option<String>, Option<String>, Option<String>);
    let rows = || async {
        sqlx::query_as::<_, Row>(
            "SELECT title, metadata->'provider_data'->>'original_title', metadata->'provider_data'->>'tvdb_id', metadata->'provider_data'->>'tmdb_id', metadata->'provider_data'->>'imdb_id' \
             FROM media_items WHERE series_folder LIKE '%319295%' ORDER BY file_path",
        )
        .fetch_all(&lab.pool)
        .await
        .unwrap()
    };
    let right = |t: &str| (t.to_string(), Some(t.to_string()), Some("319295".to_string()), Some("88437".to_string()), Some("tt12325168".to_string()));
    assert_eq!(rows().await, [right("Złomowisko PL"), right("Złomowisko PL")]);
    let named = lab.issues("wrong_name_id").await;
    let named = named.iter().find(|i| i.title == "Złomowisko PL").unwrap();
    assert_eq!(named.details["matched_title"], "Madelief: Throwing with dolls");
    assert_eq!((&named.details["ids"]["tmdb"], &named.details["matched_year"]), (&json!("88437"), &json!(1994)));
    assert!(named.details["path"].as_str().unwrap().ends_with("[tmdbid-319295]"));
    assert_eq!(lab.issues("doubtful_match").await.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Inny"]);

    // Settled: the wrong number is not asked for again and stays away.
    tmdb.lock().unwrap().clear();
    lab.write(&[&format!("{folder}/Season 01/zlomowiskopl s01e03.mkv")]);
    lab.scan(library).await;
    lab.scan(library).await;
    assert_eq!(rows().await, vec![right("Złomowisko PL"); 3]);
    let asked = tmdb.lock().unwrap().iter().filter(|a| *a == "lookup 319295").count();
    assert!(asked <= 1, "only for the new file: {asked}");

    // The folder is put right: nothing is left to say.
    std::fs::rename(lab.root.join(folder), lab.root.join("a/Złomowisko_PL (2015) [tmdbid-88437]")).unwrap();
    lab.scan(library).await;
    assert!(lab.issues("wrong_name_id").await.iter().all(|i| i.title != "Złomowisko PL"));
    lab.end().await;
}

/// A match an older version made by title keeps its ids; the wrong number
/// from the name does not join them.
#[tokio::test]
async fn a_wrong_id_in_the_name_does_not_spoil_a_right_match() {
    let Some(lab) = Lab::new().await else { return };
    let entry = |id, imdb, title, year| Entry { id, imdb: Some(imdb), title, original: title, searches: &["złomowiskopl"], year };
    lab.write(&["a/złomowiskopl (2015) [tmdbid-319295]/S01E01.mkv"]);
    let library = lab.library("tv_shows", &["a"]).await;
    lab.plugin("tvdb", vec![entry("319295", "tt12325168", "Złomowisko PL", 2015)]).await;
    lab.scan(library).await;
    let ids = || async {
        sqlx::query_as::<_, (String, Option<String>, Option<String>)>("SELECT metadata->>'provider', metadata->'provider_data'->>'tvdb_id', metadata->'provider_data'->>'tmdb_id' FROM media_items")
            .fetch_one(&lab.pool)
            .await
            .unwrap()
    };
    assert_eq!(ids().await, ("tvdb".to_string(), Some("319295".to_string()), Some("319295".to_string())));
    lab.plugin("tmdb", vec![entry("319295", "tt1887233", "Madelief", 1994), entry("88437", "tt12325168", "Złomowisko PL", 2015)]).await;
    lab.scan(library).await;
    assert_eq!(ids().await, ("tvdb".to_string(), Some("319295".to_string()), Some("88437".to_string())));
    assert_eq!(lab.issues("wrong_name_id").await.len(), 1);
    assert!(lab.issues("doubtful_match").await.is_empty());
    lab.end().await;
}

/// Every kind of library stops when asked, keeps what it had, and the next
/// scan does the whole work.
#[tokio::test(flavor = "multi_thread")]
async fn a_scan_of_any_library_can_be_stopped() {
    let Some(lab) = Lab::new().await else { return };
    lab.write(&["f/Film (2001).mkv", "s/Serial/Serial S01E01.mkv", "c/Koncert (2001).mkv", "m/Album/01 Piosenka.mp3", "a/Autor/Ksiazka/01.mp3", "e/Ksiazka.epub"]);
    for (kind, folder) in [("movies", "f"), ("tv_shows", "s"), ("concerts", "c"), ("music", "m"), ("audiobooks", "a"), ("ebooks", "e")] {
        let library = lab.library(kind, &[folder]).await;
        let (job, _) = lisek_db::scan_jobs::enqueue(&lab.pool, library, None).await.unwrap();
        // As if somebody had clicked the moment it was taken from the queue.
        sqlx::query("UPDATE scan_jobs SET cancel_requested = true WHERE id = $1").bind(job.id).execute(&lab.pool).await.unwrap();
        crate::scan_jobs::run_next(&lab.state, &lab.pool).await;
        let job = lisek_db::scan_jobs::get(&lab.pool, job.id).await.unwrap().unwrap();
        assert_eq!((job.status.as_str(), job.error, job.finished_at.is_some()), ("cancelled", None, true), "{kind}");
        let first: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar("SELECT first_scan_at FROM libraries WHERE id = $1").bind(library).fetch_one(&lab.pool).await.unwrap();
        assert!(first.is_none(), "{kind}: a stopped scan is not the first scan");
        assert_eq!(lab.scan(library).await.status, "completed", "{kind}");
    }
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM media_items").fetch_one(&lab.pool).await.unwrap(), 3);
    lab.end().await;
}
