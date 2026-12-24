//! Faza 49 (GAP-002): playlists of films and episodes: whose they are, what
//! parental controls hide, the order, whole seasons and series, missing
//! files, and a re-uploaded film coming back to its place.
//!
//! Opt-in: see `common/mod.rs`.

use lisek_db::PgPool;
use lisek_db::access::Restrictions;
use lisek_db::video_playlists::{self as lists, What};
use uuid::Uuid;

mod common;
use common::TestDb;

const ANY: Restrictions = Restrictions::NONE;

async fn user(pool: &PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ($1, 'x') RETURNING id").bind(name).fetch_one(pool).await.unwrap()
}

async fn film(pool: &PgPool, library: Uuid, title: &str, age: i32) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, item_type, title, file_path, duration_seconds, metadata) \
         VALUES ($1, 'movie', $2, '/m/' || $2, 6000, jsonb_build_object('age_rating', $3::int, 'year', 2020)) RETURNING id",
    )
    .bind(library)
    .bind(title)
    .bind(age)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn titles(pool: &PgPool, user: Uuid, access: &Restrictions, id: Uuid) -> Vec<String> {
    lists::get(pool, user, access, id).await.unwrap().unwrap().1.into_iter().map(|i| i.title).collect()
}

#[tokio::test]
async fn a_playlist_belongs_to_one_account_and_keeps_its_order() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let (anna, jan) = (user(pool, "anna").await, user(pool, "jan").await);
    let library = lisek_db::create_library(pool, "Filmy", "movies", &["/m".to_string()], false).await.unwrap().id;
    let mut films = Vec::new();
    for title in ["A", "B", "C", "D"] {
        films.push(film(pool, library, title, 7).await);
    }
    let id = lists::create(pool, anna, "Na weekend", "").await.unwrap().unwrap();
    assert_eq!(lists::append(pool, anna, id, &[films[2], films[0], films[2]]).await.unwrap(), Some(2), "a film is there once");
    assert_eq!(lists::append(pool, anna, id, &[films[0], films[1]]).await.unwrap(), Some(1));
    assert_eq!(titles(pool, anna, &ANY, id).await, ["C", "A", "B"]);

    // Somebody else's playlist does not exist.
    assert!(lists::get(pool, jan, &ANY, id).await.unwrap().is_none());
    assert!(lists::list(pool, jan, &ANY, None).await.unwrap().is_empty());
    assert_eq!(lists::append(pool, jan, id, &films).await.unwrap(), None);
    assert!(!lists::update(pool, jan, &ANY, id, Some("Moje"), None, Some(&[])).await.unwrap());
    assert!(!lists::remove_item(pool, jan, id, films[0]).await.unwrap());
    assert!(!lists::delete(pool, jan, id).await.unwrap());
    assert_eq!(titles(pool, anna, &ANY, id).await, ["C", "A", "B"]);

    // A new order; one left out goes, one that was never there is ignored.
    assert!(lists::update(pool, anna, &ANY, id, Some("Piątek"), Some("Opis"), Some(&[films[1], films[3], films[2]])).await.unwrap());
    assert_eq!(titles(pool, anna, &ANY, id).await, ["B", "C"]);
    let all = lists::list(pool, anna, &ANY, Some(films[1])).await.unwrap();
    assert_eq!((all[0].name.as_str(), all[0].description.as_str(), all[0].item_count, all[0].duration_seconds, all[0].contains), ("Piątek", "Opis", 2, 12000.0, true));
    assert_eq!(all[0].cover_items, [films[1], films[2]]);
    assert!(!lists::list(pool, anna, &ANY, Some(films[0])).await.unwrap()[0].contains);

    // A missing file is shown as such; a removed film goes.
    sqlx::query("UPDATE media_items SET file_state = 'missing' WHERE id = $1").bind(films[1]).execute(pool).await.unwrap();
    let items = lists::get(pool, anna, &ANY, id).await.unwrap().unwrap().1;
    assert_eq!(items.iter().map(|i| i.available).collect::<Vec<_>>(), [false, true]);
    assert_eq!((items[0].year, items[0].series_title.as_deref()), (Some(2020), None));
    sqlx::query("DELETE FROM media_items WHERE id = $1").bind(films[1]).execute(pool).await.unwrap();
    assert_eq!(titles(pool, anna, &ANY, id).await, ["C"]);
    // An account that goes takes its playlists along.
    sqlx::query("DELETE FROM users WHERE id = $1").bind(anna).execute(pool).await.unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM video_playlists").fetch_one(pool).await.unwrap();
    assert_eq!(left, 0);
    db.drop().await;
}

#[tokio::test]
async fn parental_controls_hide_items_without_losing_them() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let child = user(pool, "dziecko").await;
    let library = lisek_db::create_library(pool, "Filmy", "movies", &["/m".to_string()], false).await.unwrap().id;
    let (kids, adult, kids2) = (film(pool, library, "Bajka", 7).await, film(pool, library, "Horror", 18).await, film(pool, library, "Lis", 7).await);
    let id = lists::create(pool, child, "Moja", "").await.unwrap().unwrap();
    lists::append(pool, child, id, &[kids, adult, kids2]).await.unwrap();
    let limited = Restrictions { max_age_rating: Some(12), ..Restrictions::NONE };
    assert_eq!(titles(pool, child, &limited, id).await, ["Bajka", "Lis"]);
    let seen = &lists::list(pool, child, &limited, Some(adult)).await.unwrap()[0];
    assert!(seen.item_count == 2 && !seen.contains && !seen.cover_items.contains(&adult), "{seen:?}");
    assert!(lists::expand(pool, &limited, adult, What::Item).await.unwrap().is_empty(), "cannot be added");
    // Reordering without knowing about the hidden one does not remove it.
    assert!(lists::update(pool, child, &limited, id, None, None, Some(&[kids2, kids])).await.unwrap());
    assert_eq!(titles(pool, child, &limited, id).await, ["Lis", "Bajka"]);
    assert_eq!(titles(pool, child, &ANY, id).await, ["Lis", "Bajka", "Horror"]);
    db.drop().await;
}

#[tokio::test]
async fn whole_seasons_and_series_come_in_watching_order() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let library = lisek_db::create_library(pool, "Seriale", "tv_shows", &["/tv".to_string()], false).await.unwrap().id;
    let scanned: Vec<_> = [("S01E02.mkv", 1, 2), ("S01E01.mkv", 1, 1), ("S01E01.1080p.mkv", 1, 1), ("S02E01.mkv", 2, 1), ("S00E01.mkv", 0, 1)]
        .into_iter()
        .map(|(file, season, episode)| {
            lisek_library::ScanResult::Episode(lisek_library::ScannedEpisode { identity: Default::default(), aired: None,
                file_path: format!("/tv/Lisek/{file}").into(),
                series_title: "Lisek".into(),
                season,
                episode,
                end_episode: None,
                file: lisek_library::FileFacts { size_bytes: Some(1), modified: None },
            })
        })
        .collect();
    lisek_db::persist_scan_results(pool, library, &scanned).await.unwrap();
    let path = async |ids: Vec<Uuid>| -> Vec<String> {
        let mut out = Vec::new();
        for id in ids {
            let p: String = sqlx::query_scalar("SELECT file_path FROM media_items WHERE id = $1").bind(id).fetch_one(pool).await.unwrap();
            out.push(p.replace("/tv/Lisek/", "").replace(".1080p", ""));
        }
        out
    };
    let any: Uuid = sqlx::query_scalar("SELECT id FROM media_items WHERE file_path LIKE '%S02E01%'").fetch_one(pool).await.unwrap();
    let series = lists::expand(pool, &ANY, any, What::Series).await.unwrap();
    assert_eq!(path(series).await, ["S01E01.mkv", "S01E02.mkv", "S02E01.mkv", "S00E01.mkv"], "specials last");
    let season = lists::expand(pool, &ANY, any, What::Season(1)).await.unwrap();
    assert_eq!(path(season).await, ["S01E01.mkv", "S01E02.mkv"]);
    assert_eq!(path(lists::expand(pool, &ANY, any, What::Item).await.unwrap()).await, ["S02E01.mkv"]);
    assert!(lists::expand(pool, &ANY, Uuid::new_v4(), What::Series).await.unwrap().is_empty());
    db.drop().await;
}

/// "Re-upload": the film goes, its place waits, the new file takes it.
#[tokio::test]
async fn a_reuploaded_film_comes_back_to_its_place() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let anna = user(pool, "anna").await;
    let library = lisek_db::create_library(pool, "Filmy", "movies", &["/m".to_string()], false).await.unwrap().id;
    let (a, b, c) = (film(pool, library, "A", 7).await, film(pool, library, "B", 7).await, film(pool, library, "C", 7).await);
    let id = lists::create(pool, anna, "Lista", "").await.unwrap().unwrap();
    lists::append(pool, anna, id, &[a, b, c]).await.unwrap();
    assert_eq!(lisek_db::files::impact(pool, &[b]).await.unwrap().playlists, 1);
    let kept = lisek_db::files::user_data(pool, b).await.unwrap();
    assert_eq!(kept.playlists, [(id, 1)]);
    let expectation = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO reupload_expectations (id, group_id, library_id, scope, item_type, title, old_path, mode, expires_at, user_data) \
         VALUES ($1, $1, $2, 'movie', 'movie', 'B', '/m/B', 'delete_file', now() + interval '7 days', $3)",
    )
    .bind(expectation)
    .bind(library)
    .bind(serde_json::to_value(&kept).unwrap())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM media_items WHERE id = $1").bind(b).execute(pool).await.unwrap();
    assert_eq!(titles(pool, anna, &ANY, id).await, ["A", "C"]);
    let new = film(pool, library, "B2", 7).await;
    let data = lisek_db::files::expectation_user_data(pool, expectation).await.unwrap();
    let fulfil = lisek_db::files::Fulfil {
        expectation,
        item_id: new,
        change: serde_json::json!({}),
        states: &data.states,
        collections: &data.collections,
        playlists: &data.playlists,
        now: chrono::Utc::now(),
    };
    assert!(lisek_db::files::fulfil(pool, &fulfil).await.unwrap());
    assert_eq!(titles(pool, anna, &ANY, id).await, ["A", "B2", "C"]);
    // Rows written before playlists existed are still read.
    sqlx::query("UPDATE reupload_expectations SET user_data = '{\"states\": [], \"collections\": []}'").execute(pool).await.unwrap();
    assert!(lisek_db::files::expectation_user_data(pool, expectation).await.unwrap().playlists.is_empty());
    db.drop().await;
}
