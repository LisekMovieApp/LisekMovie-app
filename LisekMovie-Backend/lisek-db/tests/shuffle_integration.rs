//! Faza 36 — the library's "Shuffle": unwatched titles first, a series and
//! one of its episodes in a library of series, restrictions respected,
//! nothing in an empty library.
//!
//! Opt-in: see `common/mod.rs`.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use lisek_db::access::Restrictions;
use lisek_library::{FileFacts, ScanResult, ScannedEpisode, ScannedMovie};
use uuid::Uuid;

mod common;
use common::TestDb;

fn facts() -> FileFacts {
    FileFacts { size_bytes: Some(1), modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1)) }
}

#[tokio::test]
async fn shuffle_picks() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let films = lisek_db::create_library(pool, "Filmy", "movies", &["/m".to_string()], false).await.unwrap().id;
    let shows = lisek_db::create_library(pool, "Seriale", "tv_shows", &["/t".to_string()], false).await.unwrap().id;
    let empty = lisek_db::create_library(pool, "Puste", "movies", &["/e".to_string()], false).await.unwrap().id;
    let movie = |name: &str| ScanResult::Movie(ScannedMovie { ids: Default::default(), part: None, file_path: PathBuf::from(format!("/m/{name}.mkv")), title: name.into(), year: Some(2001), file: facts(), concert: None });
    lisek_db::persist_scan_results(pool, films, &[movie("Alfa"), movie("Beta")]).await.unwrap();
    let episode = |n: i32| ScanResult::Episode(ScannedEpisode { identity: Default::default(), aired: None, file_path: PathBuf::from(format!("/t/s/S01E0{n}.mkv")), series_title: "Serial".into(), season: 1, episode: n, end_episode: None, file: facts() });
    lisek_db::persist_scan_results(pool, shows, &[episode(1), episode(2)]).await.unwrap();
    let user: Uuid = sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ('ola', 'x') RETURNING id").fetch_one(pool).await.unwrap();
    let alfa: Uuid = sqlx::query_scalar("SELECT id FROM media_items WHERE title = 'Alfa'").fetch_one(pool).await.unwrap();
    sqlx::query("INSERT INTO user_media_state (user_id, item_id, watched) VALUES ($1, $2, true)").bind(user).bind(alfa).execute(pool).await.unwrap();
    let all = Restrictions::NONE;

    for _ in 0..10 {
        let pick = lisek_db::random_pick(pool, films, user, true, &all).await.unwrap().unwrap();
        assert_eq!(pick.title, "Beta", "unwatched first");
        assert_eq!(pick.item_type, "movie");
    }
    let mut seen = std::collections::HashSet::new();
    for _ in 0..40 {
        seen.insert(lisek_db::random_pick(pool, films, user, false, &all).await.unwrap().unwrap().title);
    }
    assert_eq!(seen.len(), 2, "without the preference both come up");

    let pick = lisek_db::random_pick(pool, shows, user, true, &all).await.unwrap().unwrap();
    assert_eq!((pick.item_type.as_str(), pick.title.as_str()), ("episode", "Serial"));
    assert!(pick.series_id.is_some());

    assert!(lisek_db::random_pick(pool, empty, user, true, &all).await.unwrap().is_none());
    let other_only = Restrictions { libraries: Some(vec![shows]), ..Restrictions::NONE };
    assert!(lisek_db::random_pick(pool, films, user, true, &other_only).await.unwrap().is_none());
    db.drop().await;
}
