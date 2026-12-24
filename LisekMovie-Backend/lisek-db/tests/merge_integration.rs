//! Faza 51: finding duplicates and merging them, on a real database with
//! everything people and the administrator can have on an item.
//!
//! Opt-in: see `common/mod.rs`.

use lisek_db::PgPool;
use lisek_db::health::{self, Filter};
use lisek_db::merge::{self, Actor, MergeError, MergeKind, MergeRequest, SecondFile};
use uuid::Uuid;

mod common;
use common::TestDb;

const NOBODY: Actor<'static> = Actor { id: None, name: "admin" };

async fn library(pool: &PgPool, kind: &str) -> Uuid {
    lisek_db::create_library(pool, kind, kind, &["/m".to_string()], false).await.unwrap().id
}

async fn user(pool: &PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("INSERT INTO users (username, password_hash) VALUES ($1, 'x') RETURNING id").bind(name).fetch_one(pool).await.unwrap()
}

async fn episode(pool: &PgPool, library: Uuid, series: &str, season: i32, number: i32, height: i32) -> Uuid {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, item_type, title, file_path, file_size, duration_seconds, metadata) \
         VALUES ($1, 'episode', $2, '/m/' || $2 || '/Season ' || $3 || '/' || $4 || '-' || $5 || '.mkv', 1000 + $5, 1500, jsonb_build_object('season', $3::int, 'episode', $4::int)) RETURNING id",
    )
    .bind(library)
    .bind(series)
    .bind(season)
    .bind(number)
    .bind(height)
    .fetch_one(pool)
    .await
    .unwrap();
    stream(pool, id, height).await;
    id
}

async fn stream(pool: &PgPool, id: Uuid, height: i32) {
    sqlx::query("INSERT INTO media_streams (media_item_id, stream_index, stream_type, codec, height) VALUES ($1, 0, 'video', 'hevc', $2)").bind(id).bind(height).execute(pool).await.unwrap();
}

async fn film(pool: &PgPool, library: Uuid, title: &str, year: Option<i32>, path: &str, height: i32) -> Uuid {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, item_type, title, file_path, file_size, metadata) VALUES ($1, 'movie', $2, $3, 5, jsonb_build_object('year', $4::int)) RETURNING id",
    )
    .bind(library)
    .bind(title)
    .bind(path)
    .bind(year)
    .fetch_one(pool)
    .await
    .unwrap();
    stream(pool, id, height).await;
    id
}

async fn series_of(pool: &PgPool, item: Uuid) -> Uuid {
    sqlx::query_scalar("SELECT series_id FROM episodes WHERE media_item_id = $1").bind(item).fetch_one(pool).await.unwrap()
}

async fn state(pool: &PgPool, user: Uuid, item: Uuid, position: f64, watched: bool, favorite: bool, age: &str) {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, watched, favorite, updated_at) VALUES ($1, $2, $3, 1500, $4, $5, now() - interval '{age}')"
    )))
    .bind(user)
    .bind(item)
    .bind(position)
    .bind(watched)
    .bind(favorite)
    .execute(pool)
    .await
    .unwrap();
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

fn request(kind: MergeKind, target: Option<Uuid>, ids: Vec<Uuid>) -> MergeRequest {
    MergeRequest { kind, target, ids, second_file: SecondFile::Version, keep_files: vec![] }
}

async fn check(pool: &PgPool, library: Uuid, kind: &str) -> health::Stored {
    let found = health::detect(pool, library, kind, false).await.unwrap();
    let kinds: Vec<&str> = health::GROUPS.iter().flat_map(|g| g.1.iter().copied()).collect();
    health::store(pool, library, &kinds, &found).await.unwrap()
}

async fn open(pool: &PgPool, kind: &str) -> Vec<health::Issue> {
    health::list(pool, &Filter { kinds: vec![kind.into()], status: "open".into(), limit: 100, ..Filter::default() }).await.unwrap().0
}

#[tokio::test]
async fn two_series_become_one_and_nothing_people_have_is_lost() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let tv = library(pool, "tv_shows").await;
    let (anna, jan) = (user(pool, "anna").await, user(pool, "jan").await);
    // The full one, and a second spelling with one episode both have.
    let mut main = Vec::new();
    for n in 1..=4 {
        main.push(episode(pool, tv, "Na ratunek 112", 1, n, 1080).await);
    }
    let twice = episode(pool, tv, "Na Ratunek 112", 1, 4, 2160).await;
    let more = episode(pool, tv, "Na Ratunek 112", 2, 1, 1080).await;
    let (target, source) = (series_of(pool, main[0]).await, series_of(pool, more).await);
    assert_ne!(target, source);

    // People, lists, a channel, statistics, the season's edits.
    state(pool, anna, main[3], 100.0, false, false, "2 days").await;
    state(pool, anna, twice, 700.0, false, true, "1 day").await;
    state(pool, jan, twice, 0.0, true, false, "3 days").await;
    state(pool, jan, more, 300.0, false, true, "1 hour").await;
    let playlist = lisek_db::video_playlists::create(pool, anna, "Wieczór", "").await.unwrap().unwrap();
    lisek_db::video_playlists::append(pool, anna, playlist, &[main[0], twice, more]).await.unwrap();
    let channel: Uuid = sqlx::query_scalar("INSERT INTO tv_channels (number, name) VALUES (1, 'Kanał') RETURNING id").fetch_one(pool).await.unwrap();
    let schedule: Uuid = match sqlx::query_scalar("SELECT id FROM tv_schedules WHERE channel_id = $1").bind(channel).fetch_optional(pool).await.unwrap() {
        Some(id) => id,
        None => sqlx::query_scalar("INSERT INTO tv_schedules (channel_id, name) VALUES ($1, 'x') RETURNING id").bind(channel).fetch_one(pool).await.unwrap(),
    };
    sqlx::query("INSERT INTO tv_slots (channel_id, schedule_id, position, source_kind, source_id) VALUES ($1, $2, 0, 'series', $3)").bind(channel).bind(schedule).bind(source).execute(pool).await.unwrap();
    for (subject, group) in [(main[3], target), (twice, source), (more, source)] {
        sqlx::query("INSERT INTO stats_daily_items (day, user_id, library_key, kind, subject_id, group_id, seconds, sessions, plays, completed, abandoned, last_at) VALUES ('2026-12-01', $1, $2, 'episode', $3, $4, 60, 1, 1, 0, 0, now())")
            .bind(anna).bind(tv).bind(subject).bind(group).execute(pool).await.unwrap();
    }

    // Found, for certain, as one problem.
    assert_eq!(check(pool, tv, "tv_shows").await.open, 1);
    let issue = &open(pool, "duplicate_series").await[0];
    assert_eq!((issue.confidence.as_deref(), issue.details["members"].as_array().unwrap().len()), (Some("high"), 2));

    let mut ask = request(MergeKind::Series, None, vec![source, target]);
    let preview = merge::preview(pool, &ask).await.unwrap();
    assert_eq!((preview.target, preview.target_reason.as_str()), (target, "episodes"));
    assert_eq!((preview.moved_files, preview.moved_episodes, preview.conflict_count), (2, 1, 1));
    assert_eq!((preview.conflicts[0].season, preview.conflicts[0].episode, preview.conflicts[0].keep), (Some(1), Some(4), twice), "the better picture");
    assert_eq!((preview.user_data.users, preview.user_data.my_list, preview.user_data.playlists, preview.user_data.tv_slots), (2, 2, 1, 1));
    assert!(!preview.reversible);

    // Something changed since: refused, nothing done.
    assert!(matches!(merge::merge(pool, &ask, Some("0"), None, &NOBODY).await, Err(MergeError::Stale)));
    assert_eq!(count(pool, "SELECT count(*) FROM series").await, 2);

    sqlx::query("UPDATE seasons SET name = 'Powrót', locked_fields = '{name}' WHERE series_id = $1 AND season_number = 2").bind(source).execute(pool).await.unwrap();
    assert_eq!(merge::preview(pool, &ask).await.unwrap().target_reason, "edited", "a season somebody named counts");
    ask.target = Some(target);
    let plan = merge::preview(pool, &ask).await.unwrap().plan_id;
    let done = merge::merge(pool, &ask, Some(&plan), None, &NOBODY).await.unwrap();
    assert_eq!((done.versions, done.moved_episodes, done.gone.len()), (1, 2, 0));
    let left: Vec<(Uuid, String, i32, i32)> = sqlx::query_as("SELECT id, title, episode_count, season_count FROM series").fetch_all(pool).await.unwrap();
    assert_eq!(left, [(target, "Na ratunek 112".to_string(), 5, 2)]);

    // S01E04 is the 4K file, with everything from both; the other is its version.
    let row: (f64, bool, bool) = sqlx::query_as("SELECT position_seconds, watched, favorite FROM user_media_state WHERE user_id = $1 AND item_id = $2").bind(anna).bind(twice).fetch_one(pool).await.unwrap();
    assert_eq!(row, (700.0, false, true));
    let row: (f64, bool) = sqlx::query_as("SELECT position_seconds, watched FROM user_media_state WHERE user_id = $1 AND item_id = $2").bind(jan).bind(twice).fetch_one(pool).await.unwrap();
    assert_eq!(row, (0.0, true));
    assert_eq!(count(pool, "SELECT count(*) FROM user_media_state").await, 3);
    let kind: (String, Option<Uuid>) = sqlx::query_as("SELECT item_type, version_of FROM media_items WHERE id = $1").bind(main[3]).fetch_one(pool).await.unwrap();
    assert_eq!(kind, ("version".to_string(), Some(twice)));
    let files = merge::versions(pool, main[3]).await.unwrap();
    assert_eq!(files.iter().map(|v| (v.id, v.main, v.height)).collect::<Vec<_>>(), [(twice, true, Some(2160)), (main[3], false, Some(1080))]);
    let page = lisek_db::get_media_item(pool, main[3], &lisek_db::access::Restrictions::NONE).await.unwrap().unwrap();
    assert_eq!(page.item_type, "series", "as the id of any of its episodes");
    // Watching the version counts for the episode.
    lisek_db::playback::set_flags(pool, anna, main[3], Some(true), None).await.unwrap();
    assert!(lisek_db::playback::media_state(pool, anna, twice).await.unwrap().watched);

    assert_eq!(count(pool, "SELECT count(*) FROM video_playlist_items").await, 3);
    assert_eq!(sqlx::query_scalar::<_, Uuid>("SELECT source_id FROM tv_slots").fetch_one(pool).await.unwrap(), target);
    assert_eq!(count(pool, "SELECT count(DISTINCT group_id) FROM stats_daily_items").await, 1);
    assert_eq!(count(pool, "SELECT sum(seconds)::bigint FROM stats_daily_items").await, 180, "no minute watched is lost");
    assert_eq!(sqlx::query_scalar::<_, Option<String>>("SELECT name FROM seasons WHERE season_number = 2").fetch_one(pool).await.unwrap().as_deref(), Some("Powrót"));
    let log = merge::log(pool, 10).await.unwrap();
    assert_eq!((log.len(), log[0].source_titles.as_slice()), (1, ["Na Ratunek 112".to_string()].as_slice()));

    // The problem closes itself; merging again finds nothing to merge.
    assert_eq!(check(pool, tv, "tv_shows").await.open, 0);
    assert!(matches!(merge::merge(pool, &ask, None, None, &NOBODY).await, Err(MergeError::NotFound)));

    // The next scan of the old folder does not bring the second series back.
    let scanned = lisek_library::ScanResult::Episode(lisek_library::ScannedEpisode {
        file_path: "/m/NA RATUNEK 112/Season 3/1.mkv".into(),
        series_title: "NA RATUNEK 112".into(),
        season: 3,
        episode: 1,
        end_episode: None,
        file: Default::default(),
        identity: Default::default(),
        aired: None,
    });
    lisek_db::persist_scan_results(pool, tv, &[scanned]).await.unwrap();
    assert_eq!(count(pool, "SELECT count(*) FROM series").await, 1);
    // The version is found under its path too: still a version, no new item.
    let version: String = sqlx::query_scalar("SELECT file_path FROM media_items WHERE id = $1").bind(main[3]).fetch_one(pool).await.unwrap();
    let again = lisek_library::ScanResult::Episode(lisek_library::ScannedEpisode {
        file_path: version.into(),
        series_title: "Na ratunek 112".into(),
        season: 1,
        episode: 4,
        end_episode: None,
        file: Default::default(),
        identity: Default::default(),
        aired: None,
    });
    let persisted = lisek_db::persist_scan_results(pool, tv, &[again]).await.unwrap();
    assert!(persisted.enrich_targets.is_empty());
    assert_eq!(count(pool, "SELECT count(*) FROM media_items WHERE item_type = 'version'").await, 1);
    db.drop().await;
}

#[tokio::test]
async fn an_edited_series_is_kept_as_edited() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let tv = library(pool, "tv_shows").await;
    for n in 1..=3 {
        episode(pool, tv, "zlomowiskopl", 1, n, 720).await;
    }
    let edited = episode(pool, tv, "Złomowisko PL", 2, 1, 720).await;
    sqlx::query(
        "UPDATE media_items SET locked_fields = '{title,overview,provider_ids}', metadata = metadata || '{\"provider\": \"tvdb\", \"provider_data\": {\"overview\": \"Mój opis\", \"tvdb_id\": 7}}' WHERE id = $1",
    )
    .bind(edited)
    .execute(pool)
    .await
    .unwrap();
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM series").fetch_all(pool).await.unwrap();
    let ask = request(MergeKind::Series, None, ids.clone());
    let preview = merge::preview(pool, &ask).await.unwrap();
    assert_eq!(preview.target_reason, "edited", "fewer episodes, but somebody's work");
    let titled = |t: &'static str| {
        let ids = preview.members.iter().find(|m| m.title == t).unwrap().id;
        async move { ids }
    };
    // The other way round: the edits go over to the one chosen.
    let target = titled("zlomowiskopl").await;
    merge::merge(pool, &MergeRequest { target: Some(target), ..ask }, None, None, &NOBODY).await.unwrap();
    let rows: Vec<(String, Option<String>, Vec<String>)> = sqlx::query_as("SELECT title, overview, locked_fields FROM media_items ORDER BY season_number, episode_number").fetch_all(pool).await.unwrap();
    assert_eq!(rows.len(), 4);
    for (title, overview, locked) in rows {
        assert_eq!((title.as_str(), overview.as_deref()), ("zlomowiskopl", Some("Mój opis")));
        assert_eq!(locked, ["overview", "provider_ids", "title"]);
    }
    db.drop().await;
}

#[tokio::test]
async fn films_become_versions_and_can_be_taken_apart() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let movies = library(pool, "movies").await;
    let anna = user(pool, "anna").await;
    let hd = film(pool, movies, "Obcy", Some(1979), "/m/Obcy (1979)/Obcy (1979) - 1080p.mkv", 1080).await;
    let uhd = film(pool, movies, "Obcy", Some(1979), "/m/Obcy (1979)/Obcy (1979) - 4K.mkv", 2160).await;
    let other = film(pool, movies, "Obcy 2", Some(1986), "/m/Obcy 2 (1986).mkv", 1080).await;
    state(pool, anna, hd, 60.0, false, true, "1 hour").await;
    assert_eq!(check(pool, movies, "movies").await.open, 1);

    let ask = request(MergeKind::Movie, None, vec![hd, uhd]);
    let preview = merge::preview(pool, &ask).await.unwrap();
    assert_eq!((preview.target, preview.reversible), (uhd, true));
    assert!(matches!(merge::preview(pool, &request(MergeKind::Movie, Some(other), vec![hd])).await, Ok(p) if p.target == other));
    merge::merge(pool, &ask, Some(&preview.plan_id), None, &NOBODY).await.unwrap();
    assert!(lisek_db::playback::media_state(pool, anna, uhd).await.unwrap().favorite);
    assert_eq!(check(pool, movies, "movies").await.open, 0);
    let page = lisek_db::list_items_by_library_page(pool, movies, lisek_db::LibrarySort::TitleAsc, lisek_db::LibraryFilter::default(), 10, 0, &lisek_db::access::Restrictions::NONE).await.unwrap();
    assert_eq!(page.iter().map(|i| i.id).collect::<Vec<_>>(), [uhd, other], "one card a film");
    // An old link to the second file shows the film.
    let page = lisek_db::get_media_item(pool, hd, &lisek_db::access::Restrictions::NONE).await.unwrap().unwrap();
    assert_eq!((page.id, page.item_type.as_str()), (uhd, "movie"));

    // Removing the main file leaves the other one, with the favourite.
    assert!(merge::split_version(pool, hd).await.unwrap());
    assert!(!merge::split_version(pool, hd).await.unwrap());
    assert_eq!(check(pool, movies, "movies").await.open, 1, "told again until ignored");
    merge::merge(pool, &ask, None, None, &NOBODY).await.unwrap();
    let rows = lisek_db::files::items_by_ids(pool, &[uhd]).await.unwrap();
    lisek_db::files::remove(pool, &lisek_db::files::Removal { items: rows.iter().collect(), ..Default::default() }).await.unwrap();
    let left: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, item_type FROM media_items WHERE title = 'Obcy'").fetch_all(pool).await.unwrap();
    assert_eq!(left, [(hd, "movie".to_string())]);
    assert!(lisek_db::playback::media_state(pool, anna, hd).await.unwrap().favorite);
    db.drop().await;
}

#[tokio::test]
async fn only_the_chosen_file_can_stay() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let tv = library(pool, "tv_shows").await;
    let a = episode(pool, tv, "Lost", 1, 1, 1080).await;
    let b = episode(pool, tv, "Lost", 1, 1, 720).await;
    let c = episode(pool, tv, "Lost", 1, 2, 720).await;
    assert_eq!(check(pool, tv, "tv_shows").await.open, 1);
    assert_eq!(open(pool, "duplicate_episode").await[0].details["episode"], 1);
    assert!(matches!(merge::preview(pool, &request(MergeKind::Episode, None, vec![a, c])).await, Err(MergeError::Mixed)));
    let ask = MergeRequest { second_file: SecondFile::Exclude, ..request(MergeKind::Episode, Some(b), vec![a, b]) };
    let done = merge::merge(pool, &ask, None, None, &NOBODY).await.unwrap();
    assert_eq!(done.gone, [a]);
    assert_eq!(count(pool, "SELECT count(*) FROM episodes").await, 2);
    assert_eq!(lisek_db::files::excluded_paths(pool, tv).await.unwrap(), ["/m/Lost/Season 1/1-1080.mkv"]);
    assert_eq!(check(pool, tv, "tv_shows").await.open, 0);
    db.drop().await;
}

#[tokio::test]
async fn merging_twice_at_once_merges_once() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let tv = library(pool, "tv_shows").await;
    episode(pool, tv, "Alfa", 1, 1, 720).await;
    episode(pool, tv, "ALFA", 1, 2, 720).await;
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM series").fetch_all(pool).await.unwrap();
    let tasks: Vec<_> = (0..5)
        .map(|_| {
            let (pool, ask) = (pool.clone(), request(MergeKind::Series, None, ids.clone()));
            tokio::spawn(async move { merge::merge(&pool, &ask, None, None, &NOBODY).await.is_ok() })
        })
        .collect();
    let mut merged = 0;
    for task in tasks {
        merged += usize::from(task.await.unwrap());
    }
    assert_eq!((merged, count(pool, "SELECT count(*) FROM series").await, count(pool, "SELECT count(*) FROM media_merge_log").await), (1, 1, 1));
    db.drop().await;
}

#[tokio::test]
async fn problems_open_close_and_stay_ignored() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let tv = library(pool, "tv_shows").await;
    episode(pool, tv, "Alfa", 1, 1, 720).await;
    episode(pool, tv, "ALFA", 1, 2, 720).await;
    let bad = episode(pool, tv, "Beta", 1, 1, 720).await;
    sqlx::query("UPDATE media_items SET probed_at = now(), probe_error = 'Invalid data found when processing input' WHERE id = $1").bind(bad).execute(pool).await.unwrap();
    for n in [2, 3, 6] {
        episode(pool, tv, "Beta", 1, n, 720).await;
    }
    health::set_unplaced(pool, tv, &[("/m/Film (2020).mkv".into(), "film_among_series"), ("/m/wakacje.mp4".into(), "no_episode_number")]).await.unwrap();
    let first = check(pool, tv, "tv_shows").await;
    assert_eq!((first.open, first.new, first.fixed), (5, 5, 0));
    let summary = health::summary(pool).await.unwrap();
    assert_eq!((summary.open, summary.certain_duplicates, summary.groups["naming"], summary.kinds["numbering_gap"]), (4, 1, 3, 1), "gaps are only information");
    assert_eq!(open(pool, "numbering_gap").await[0].details["missing"], serde_json::json!([4, 5]));
    assert_eq!(open(pool, "unreadable").await[0].details["reason"], "damaged");

    // Not a duplicate: for good, and back when asked.
    let issue = open(pool, "duplicate_series").await[0].clone();
    assert_eq!(health::set_ignored(pool, &[issue.id], true, "admin").await.unwrap(), 1);
    let second = check(pool, tv, "tv_shows").await;
    assert_eq!((second.open, second.new), (4, 0));
    assert_eq!(health::summary(pool).await.unwrap().ignored, 1);
    health::set_ignored(pool, &[issue.id], false, "admin").await.unwrap();
    assert_eq!(check(pool, tv, "tv_shows").await.open, 5);
    assert_eq!(open(pool, "duplicate_series").await[0].first_seen_at, issue.first_seen_at);

    // The file was repaired, the odd one is gone.
    sqlx::query("UPDATE media_items SET probe_error = NULL WHERE id = $1").bind(bad).execute(pool).await.unwrap();
    health::set_unplaced(pool, tv, &[]).await.unwrap();
    let third = check(pool, tv, "tv_shows").await;
    assert_eq!((third.open, third.fixed), (2, 3));
    db.drop().await;
}

#[tokio::test]
async fn rows_from_older_versions_are_checked_without_an_error() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    for kind in ["movies", "tv_shows", "concerts"] {
        let library = library(pool, kind).await;
        // No size, no dates, no numbers, broken metadata, a title of signs.
        for (n, metadata) in ["{}", "{\"year\": \"x\", \"provider_data\": null}", "{\"provider_data\": {\"year\": \"2001\", \"tmdb_id\": \"\"}}", "{\"season\": 1}", "{\"season\": 1, \"episode\": 1}"].iter().enumerate() {
            sqlx::query("INSERT INTO media_items (library_id, item_type, title, file_path, metadata, discovered_at) VALUES ($1, $2, '???', '/m/old' || $3 || '.mkv', $4::jsonb, NULL)")
                .bind(library)
                .bind(if kind == "tv_shows" { "episode" } else { "movie" })
                .bind(n as i32)
                .bind(serde_json::from_str::<serde_json::Value>(metadata).unwrap())
                .execute(pool)
                .await
                .unwrap();
        }
        let found = health::detect(pool, library, kind, true).await.unwrap();
        health::store(pool, library, &["unmatched"], &found).await.unwrap();
    }
    db.drop().await;
}
