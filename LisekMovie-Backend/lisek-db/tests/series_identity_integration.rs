//! Faza 51: which files belong to one series. Folders and files as people
//! really name them, scanned from disk and saved to a real database.
//!
//! Opt-in: see `common/mod.rs`.

use std::path::Path;

use lisek_db::PgPool;
use lisek_library::{LibraryType, scan_library};
use uuid::Uuid;

mod common;
use common::TestDb;

/// Creates `files` (empty) under `root`.
fn files(root: &Path, files: &[&str]) {
    for file in files {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }
}

async fn library(pool: &PgPool, roots: &[&Path]) -> Uuid {
    let roots: Vec<String> = roots.iter().map(|r| r.to_string_lossy().into_owned()).collect();
    lisek_db::create_library(pool, &format!("Seriale {}", Uuid::new_v4()), "tv_shows", &roots, false).await.unwrap().id
}

fn path_of(found: &lisek_library::ScanResult) -> &Path {
    match found {
        lisek_library::ScanResult::Movie(movie) => &movie.file_path,
        lisek_library::ScanResult::Episode(episode) => &episode.file_path,
        lisek_library::ScanResult::Unrecognized(path) => path,
    }
}

async fn scan(pool: &PgPool, library: Uuid, roots: &[&Path]) {
    let mut found = scan_library(roots, LibraryType::TvShows, 2026);
    // A folder lists its files in any order, and the first one names a series.
    found.sort_by(|a, b| path_of(a).cmp(path_of(b)));
    lisek_db::persist_scan_results(pool, library, &found).await.unwrap();
}

/// `(title, episodes)` of the library's series, by title.
async fn series(pool: &PgPool, library: Uuid) -> Vec<(String, i32)> {
    sqlx::query_as("SELECT title, episode_count FROM series WHERE library_id = $1 ORDER BY title").bind(library).fetch_all(pool).await.unwrap()
}

#[tokio::test]
async fn one_folder_is_one_series_however_its_files_are_spelled() {
    let Some(db) = TestDb::create().await else { return };
    let dir = tempfile::tempdir().unwrap();
    files(
        dir.path(),
        &[
            // The two series of the target machine.
            "Na ratunek 112/Season 1/Na ratunek 112 - S01E01.mkv",
            "Na ratunek 112/Season 1/Na Ratunek 112 - S01E02.mkv",
            "Na ratunek 112/Season 2/Na.Ratunek.112.S02E03.mkv",
            "Złomowisko PL/Sezon 1/Złomowisko PL S01E01.mkv",
            "Złomowisko PL/Sezon 2/złomowiskopl.s02e03.mkv",
        ],
    );
    let library = library(&db.pool, &[dir.path()]).await;
    scan(&db.pool, library, &[dir.path()]).await;
    assert_eq!(series(&db.pool, library).await, [("Na ratunek 112".to_string(), 3), ("Złomowisko PL".to_string(), 2)]);
    db.drop().await;
}

/// Rows of `(series title, file name)`, by file.
async fn placed(pool: &PgPool, library: Uuid) -> Vec<(String, String)> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT s.title, m.file_path FROM media_items m JOIN episodes e ON e.media_item_id = m.id JOIN series s ON s.id = e.series_id \
         WHERE m.library_id = $1 AND m.title = s.title ORDER BY m.file_path",
    )
    .bind(library)
    .fetch_all(pool)
    .await
    .unwrap();
    rows.into_iter().map(|(title, path)| (title, Path::new(&path).file_name().unwrap().to_string_lossy().into_owned())).collect()
}

#[tokio::test]
async fn scans_at_the_same_time_found_a_series_once() {
    let Some(db) = TestDb::create().await else { return };
    let dir = tempfile::tempdir().unwrap();
    // Each folder spells one title in its own way.
    let spellings = ["Złomowisko PL", "złomowisko pl", "zlomowisko.pl", "Zlomowisko_PL", "ZŁOMOWISKO PL", "złomowiskopl", "Złomowisko-PL", "Złomowisko  PL!"];
    let mut roots = Vec::new();
    for (n, name) in spellings.iter().enumerate() {
        let root = dir.path().join(format!("disk{n}"));
        files(&root, &[&format!("{name}/Season 1/{name} S01E{:02}.mkv", n + 1)]);
        roots.push(root);
    }
    let all: Vec<&Path> = roots.iter().map(|r| r.as_path()).collect();
    let library = library(&db.pool, &all).await;
    let tasks: Vec<_> = roots
        .iter()
        .cloned()
        .map(|root| {
            let pool = db.pool.clone();
            tokio::spawn(async move { scan(&pool, library, &[root.as_path()]).await })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
    let found = series(&db.pool, library).await;
    assert_eq!((found.len(), found[0].1), (1, 8), "{found:?}");
    let keys: Vec<String> = sqlx::query_scalar("SELECT key FROM series_keys WHERE library_id = $1").bind(library).fetch_all(&db.pool).await.unwrap();
    assert_eq!(keys, ["zlomowiskopl"]);
    // Scanned again, together: nothing changes.
    scan(&db.pool, library, &all).await;
    assert_eq!(series(&db.pool, library).await, found);
    db.drop().await;
}

/// Two transactions add an episode to one series, and both have before
/// either counts: the second must not write a count without the first's.
#[tokio::test]
async fn episodes_added_at_the_same_time_are_all_counted() {
    let Some(db) = TestDb::create().await else { return };
    let library = library(&db.pool, &[Path::new("/tv")]).await;
    // The steps of the trigger one by one, to hold them apart.
    sqlx::query("ALTER TABLE media_items DISABLE TRIGGER media_items_series_insert").execute(&db.pool).await.unwrap();
    let mut items: Vec<Uuid> = Vec::new();
    for n in 1..=3 {
        let id = sqlx::query_scalar("INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ($1, 'episode', 'Lost', $2, jsonb_build_object('season', $3::int, 'episode', $3::int)) RETURNING id")
            .bind(library)
            .bind(format!("/tv/Lost/{n}.mkv"))
            .bind(n)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        items.push(id);
    }
    let link = |item: Uuid| sqlx::query_scalar::<_, Vec<Uuid>>("SELECT lisek_link_episodes(ARRAY[$1])").bind(item);
    let count = |series: Vec<Uuid>| sqlx::query("SELECT lisek_refresh_series($1)").bind(series);
    let lost = link(items[0]).fetch_one(&db.pool).await.unwrap();
    count(lost.clone()).execute(&db.pool).await.unwrap();

    let (mut first, mut second) = (db.pool.begin().await.unwrap(), db.pool.begin().await.unwrap());
    link(items[1]).fetch_one(&mut *first).await.unwrap();
    link(items[2]).fetch_one(&mut *second).await.unwrap();
    count(lost.clone()).execute(&mut *first).await.unwrap();
    let later = count(lost);
    let second = tokio::spawn(async move {
        later.execute(&mut *second).await.unwrap();
        second.commit().await.unwrap();
    });
    let mut waiting = false;
    for _ in 0..500 {
        waiting = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock')").fetch_one(&db.pool).await.unwrap();
        if waiting {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(waiting, "the second waits for the first");
    first.commit().await.unwrap();
    second.await.unwrap();
    let counted: (i32, i32) = sqlx::query_as("SELECT episode_count, season_count FROM series").fetch_one(&db.pool).await.unwrap();
    assert_eq!(counted, (3, 3));
    db.drop().await;
}

#[tokio::test]
async fn a_scan_does_not_touch_duplicates_the_library_has_but_adds_none() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let dir = tempfile::tempdir().unwrap();
    files(dir.path(), &["Na ratunek 112/Season 1/Na ratunek 112 - S01E01.mkv", "Na ratunek 112/Season 1/Na Ratunek 112 - S01E02.mkv", "Na ratunek 112/Season 1/Na Ratunek 112 - S01E03.mkv"]);
    let library = library(pool, &[dir.path()]).await;
    // As the versions before Faza 51 saved them.
    for (n, title) in [(1, "Na ratunek 112"), (2, "Na Ratunek 112"), (3, "Na Ratunek 112")] {
        sqlx::query("INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ($1, 'episode', $2, $3, jsonb_build_object('season', 1, 'episode', $4::int))")
            .bind(library)
            .bind(title)
            .bind(dir.path().join(format!("Na ratunek 112/Season 1/{title} - S01E0{n}.mkv")).to_string_lossy().into_owned())
            .bind(n)
            .execute(pool)
            .await
            .unwrap();
    }
    let before = series(pool, library).await;
    assert_eq!(before, [("Na Ratunek 112".to_string(), 2), ("Na ratunek 112".to_string(), 1)]);
    scan(pool, library, &[dir.path()]).await;
    assert_eq!(series(pool, library).await, before, "joining them is the administrator's to do");
    // A new episode, in a third spelling, goes to one of the two.
    files(dir.path(), &["Na ratunek 112/Season 2/na.ratunek.112.s02e01.mkv"]);
    scan(pool, library, &[dir.path()]).await;
    assert_eq!(series(pool, library).await, [("Na Ratunek 112".to_string(), 3), ("Na ratunek 112".to_string(), 1)]);
    db.drop().await;
}

#[tokio::test]
async fn a_renamed_series_keeps_its_folder() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let dir = tempfile::tempdir().unwrap();
    files(dir.path(), &["Dom z papieru/Season 1/S01E01.mkv", "Dom z papieru/Season 1/S01E02.mkv"]);
    let library = library(pool, &[dir.path()]).await;
    scan(pool, library, &[dir.path()]).await;
    // Fix match gives every episode the provider's title.
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT media_item_id FROM episodes").fetch_all(pool).await.unwrap();
    lisek_db::apply_identification(pool, &ids, "Money Heist", None, "tmdb").await.unwrap();
    assert_eq!(series(pool, library).await, [("Money Heist".to_string(), 2)]);
    // A new episode of the folder, and one in another folder of the old title.
    files(dir.path(), &["Dom z papieru/Season 2/S02E01.mkv", "other/dom.z.papieru/dom.z.papieru.s03e01.mkv"]);
    scan(pool, library, &[dir.path()]).await;
    assert_eq!(series(pool, library).await, [("Money Heist".to_string(), 4)]);
    db.drop().await;
}

#[tokio::test]
async fn years_and_ids_tell_series_of_one_title_apart() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let dir = tempfile::tempdir().unwrap();
    files(
        dir.path(),
        &[
            "Battlestar Galactica (1978)/Season 1/S01E01.mkv",
            "Battlestar Galactica (2003)/Season 1/S01E01.mkv",
            "a/Kaszëbë {tvdb-1}/S01E01.mkv",
            "b/Kaszebe {tvdb-2}/S01E01.mkv",
            "c/La casa de papel {tvdb-327417}/S01E01.mkv",
            "d/Money Heist [tvdbid-327417]/S01E02.mkv",
        ],
    );
    let library = library(pool, &[dir.path()]).await;
    scan(pool, library, &[dir.path()]).await;
    let found = series(pool, library).await;
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(found.contains(&("La casa de papel".into(), 2)), "one id, one series: {found:?}");
    files(dir.path(), &["disk2/Battlestar.Galactica.2003.S02E01.720p.mkv", "disk2/battlestar galactica (1978)/Season 2/S02E01.mkv"]);
    scan(pool, library, &[dir.path()]).await;
    let of = placed(pool, library).await;
    assert_eq!(series(pool, library).await.len(), 5, "{of:?}");
    assert!(series(pool, library).await.iter().filter(|s| s.0.starts_with("Battlestar")).all(|s| s.1 == 2), "{of:?}");
    db.drop().await;
}

#[tokio::test]
async fn a_path_spelled_another_way_is_the_same_file() {
    use unicode_normalization::UnicodeNormalization;
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let nfc = "/mnt/tv/Żółta łódź/Sezon 1/Żółta łódź S01E01.mkv";
    let nfd: String = nfc.nfd().collect();
    let library = library(pool, &[Path::new("/mnt/tv")]).await;
    let episode = |path: &str| {
        lisek_library::ScanResult::Episode(lisek_library::ScannedEpisode {
            file_path: path.into(),
            series_title: "Żółta łódź".into(),
            season: 1,
            episode: 1,
            end_episode: None,
            file: Default::default(),
            identity: Default::default(),
            aired: None,
        })
    };
    lisek_db::persist_scan_results(pool, library, &[episode(nfc)]).await.unwrap();
    let id: Uuid = sqlx::query_scalar("SELECT id FROM media_items").fetch_one(pool).await.unwrap();
    lisek_db::persist_scan_results(pool, library, &[episode(&nfd)]).await.unwrap();
    let rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, file_path FROM media_items").fetch_all(pool).await.unwrap();
    assert_eq!(rows, [(id, nfd)]);
    db.drop().await;
}

#[tokio::test]
async fn ids_in_names_and_file_dates_are_kept() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let dir = tempfile::tempdir().unwrap();
    files(dir.path(), &["Chłopaki_z_baraków (2009) [imdbid-tt1337032]/Chłopaki_z_baraków.mkv"]);
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(400 * 86400);
    let file = dir.path().join("Chłopaki_z_baraków (2009) [imdbid-tt1337032]/Chłopaki_z_baraków.mkv");
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
    let library = lisek_db::create_library(pool, "Filmy", "movies", &[dir.path().to_string_lossy().into_owned()], false).await.unwrap().id;
    let movies = || scan_library(&[dir.path()], LibraryType::Movies, 2026);
    lisek_db::persist_scan_results(pool, library, &movies()).await.unwrap();
    type Row = (Uuid, String, Option<i32>, bool);
    let row: Row = sqlx::query_as("SELECT id, title, year, created_at < now() - interval '399 days' FROM media_items").fetch_one(pool).await.unwrap();
    assert_eq!((row.1.as_str(), row.2, row.3), ("Chłopaki z baraków", Some(2009), true), "the first scan dates items by their files");
    let ids = |pool: PgPool| async move { lisek_db::identity::stored_identity(&pool, row.0).await.unwrap().ids };
    assert_eq!(ids(pool.clone()).await.get("imdb").map(String::as_str), Some("tt1337032"));
    // A match that does not mention it does not take it away.
    lisek_db::attach_provider_metadata(pool, row.0, "tvdb", &serde_json::json!({"tvdb_id": 5, "overview": "x"})).await.unwrap();
    lisek_db::persist_scan_results(pool, library, &movies()).await.unwrap();
    let kept = ids(pool.clone()).await;
    assert_eq!((kept["imdb"].as_str(), kept["tvdb"].as_str()), ("tt1337032", "5"));
    // Later scans date by the scan, unless the library says otherwise.
    sqlx::query("UPDATE libraries SET first_scan_at = now()").execute(pool).await.unwrap();
    files(dir.path(), &["Drugi (2010).mkv"]);
    std::fs::File::options().write(true).open(dir.path().join("Drugi (2010).mkv")).unwrap().set_modified(old).unwrap();
    lisek_db::persist_scan_results(pool, library, &movies()).await.unwrap();
    let fresh: bool = sqlx::query_scalar("SELECT created_at > now() - interval '1 day' FROM media_items WHERE title = 'Drugi'").fetch_one(pool).await.unwrap();
    assert!(fresh);
    db.drop().await;
}

#[tokio::test]
async fn new_means_after_the_first_scan_and_dates_change_only_when_asked() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let dir = tempfile::tempdir().unwrap();
    files(dir.path(), &["Alfa/Season 1/S01E01.mkv", "Alfa/Season 1/S01E02.mkv"]);
    let library = library(pool, &[dir.path()]).await;
    scan(pool, library, &[dir.path()]).await;
    let badge = |pool: PgPool| async move {
        let card: Uuid = sqlx::query_scalar("SELECT representative_item_id FROM series").fetch_one(&pool).await.unwrap();
        lisek_db::classify_series_badges(&pool, &[card]).await.unwrap().remove(&card)
    };
    assert_eq!(badge(pool.clone()).await, None, "the first scan is going on");
    lisek_db::scan_jobs::first_scan_done(pool, library).await.unwrap();
    assert_eq!(badge(pool.clone()).await, None, "what it found is the collection, not news");
    files(dir.path(), &["Alfa/Season 2/S02E01.mkv", "Beta/Season 1/S01E01.mkv"]);
    scan(pool, library, &[dir.path()]).await;
    let cards: Vec<Uuid> = sqlx::query_scalar("SELECT representative_item_id FROM series ORDER BY title").fetch_all(pool).await.unwrap();
    let badges = lisek_db::classify_series_badges(pool, &cards).await.unwrap();
    assert_eq!((badges.get(&cards[0]), badges.get(&cards[1])), (Some(&lisek_db::SeriesBadge::NewSeason), Some(&lisek_db::SeriesBadge::NewSeries)));

    // Asked for: by the files, and back.
    sqlx::query("UPDATE media_items SET file_modified_at = '2020-05-01' WHERE season_number = 2").execute(pool).await.unwrap();
    let date = |pool: PgPool| async move {
        sqlx::query_scalar::<_, bool>("SELECT s.last_episode_added_at < '2021-01-01' AND m.created_at < '2021-01-01' AND e.created_at < '2021-01-01' \
             FROM series s JOIN episodes e ON e.series_id = s.id AND e.season_number = 2 JOIN media_items m ON m.id = e.media_item_id")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert!(!date(pool.clone()).await);
    sqlx::query("DELETE FROM media_items WHERE season_number = 1").execute(pool).await.unwrap();
    // As a row from before migration 0057: its only date is when it was found.
    sqlx::query("UPDATE media_items SET discovered_at = NULL").execute(pool).await.unwrap();
    assert_eq!(lisek_db::recalculate_dates(pool, library, true).await.unwrap(), 1);
    assert!(date(pool.clone()).await);
    assert_eq!(lisek_db::recalculate_dates(pool, library, false).await.unwrap(), 1);
    assert!(!date(pool.clone()).await);
    db.drop().await;
}

/// What older versions left: one series with the episodes of several
/// productions. The next scan puts them right, with what people have on them;
/// a series an administrator touched stays as it is.
#[tokio::test]
async fn productions_mixed_by_an_older_version_come_apart() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Seriale");
    files(&root, &["Alfa/S01E01.mkv", "Alfa/S01E02.mkv", "Beta/S01E01.mkv", "Galactica (1978)/Galactica S01E01.mkv", "Galactica (2003)/Galactica S01E01.mkv", "Galactica (2003)/Galactica S01E02.mkv"]);
    // As the older version named them.
    let mix = |library: Uuid| {
        let root = root.clone();
        async move {
            for (folder, title) in [("Alfa", "Seriale"), ("Beta", "Seriale"), ("Galactica (1978)", "Galactica"), ("Galactica (2003)", "Galactica")] {
                sqlx::query("UPDATE media_items SET title = $3, series_folder = NULL WHERE library_id = $1 AND file_path LIKE $2 || '%'")
                    .bind(library)
                    .bind(root.join(folder).to_string_lossy().into_owned())
                    .bind(title)
                    .execute(pool)
                    .await
                    .unwrap();
            }
            sqlx::query("DELETE FROM series_keys WHERE library_id = $1").bind(library).execute(pool).await.unwrap();
        }
    };
    let library_id = library(pool, &[&root]).await;
    scan(pool, library_id, &[&root]).await;
    mix(library_id).await;
    assert_eq!(series(pool, library_id).await, [("Galactica".to_string(), 3), ("Seriale".to_string(), 3)]);
    let user: Uuid = sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ('anna', 'x') RETURNING id").fetch_one(pool).await.unwrap();
    sqlx::query("INSERT INTO user_media_state (user_id, item_id, position_seconds, watched) SELECT $1, id, 60, true FROM media_items").bind(user).execute(pool).await.unwrap();

    scan(pool, library_id, &[&root]).await;
    let apart = [("Alfa".to_string(), 2), ("Beta".to_string(), 1), ("Galactica".to_string(), 2), ("Galactica (1978)".to_string(), 1)];
    assert_eq!(series(pool, library_id).await, apart);
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM user_media_state WHERE watched").fetch_one(pool).await.unwrap(), 6);
    scan(pool, library_id, &[&root]).await;
    assert_eq!(series(pool, library_id).await, apart, "and stay so");

    // Somebody edited an episode of each: their word counts.
    mix(library_id).await;
    sqlx::query("UPDATE media_items SET locked_fields = '{overview}' WHERE file_path LIKE '%S01E01.mkv'").execute(pool).await.unwrap();
    scan(pool, library_id, &[&root]).await;
    assert_eq!(series(pool, library_id).await, [("Galactica".to_string(), 3), ("Seriale".to_string(), 3)]);
    db.drop().await;
}
