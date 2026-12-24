//! Database-backed tests for the Faza 35 statistics: activity recording,
//! the aggregates, every query over a known set of sessions (all kinds),
//! filters (user × library × range), day boundaries across DST, and the
//! timing on a million sessions (opt-in: `LISEK_STATS_PERF=1`).
//!
//! Opt-in: see `common/mod.rs`.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, NaiveDate, TimeDelta, TimeZone, Utc};
use lisek_db::PgPool;
use lisek_db::analytics::collect::{self, ActivityKind, Beat, ClientInfo};
use lisek_db::analytics::content::{self, Category, Order};
use lisek_db::analytics::{Filter, Granularity, devices, library, overview, people, rollup, settings, tv};
use lisek_library::{FileFacts, ScanResult, ScannedEpisode, ScannedMovie};
use uuid::Uuid;

mod common;
use common::TestDb;

const TZ: &str = "Europe/Warsaw";

fn facts() -> FileFacts {
    FileFacts { size_bytes: Some(1000), modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1)) }
}

async fn id_of(pool: &PgPool, sql: &str) -> Uuid {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned())).fetch_one(pool).await.unwrap()
}

#[allow(clippy::too_many_arguments)]
async fn video(pool: &PgPool, user: Uuid, item: Uuid, started: DateTime<Utc>, watched: f64, completed: bool, platform: &str, method: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO playback_sessions (user_id, item_id, auth_token_hash, ticket_hash, started_at, last_heartbeat_at, ended_at, \
            watched_seconds, position_seconds, duration_seconds, completed, platform, device_type, browser, play_method, paused, \
            transcode_reasons, video_codec, source_height) \
         VALUES ($1, $2, 'a', gen_random_uuid()::text, $3, $3 + make_interval(secs => $4), $3 + make_interval(secs => $4), $4, $4, 6000, $5, $6, \
                 'desktop', 'firefox', $7, true, CASE WHEN $7 = 'transcode' THEN ARRAY['video_codec_not_supported'] END, 'hevc', 2160) RETURNING id",
    )
    .bind(user)
    .bind(item)
    .bind(started)
    .bind(watched)
    .bind(completed)
    .bind(platform)
    .bind(method)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// An activity session as `collect::beat` leaves it, placed in time.
#[allow(clippy::too_many_arguments)]
async fn activity(pool: &PgPool, user: Uuid, kind: &str, library: Option<Uuid>, subject: Uuid, group: Uuid, started: DateTime<Utc>, seconds: f64, completed: bool) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO activity_sessions (user_id, kind, library_id, subject_id, group_id, title, started_at, last_heartbeat_at, ended_at, \
            playing, active_seconds, position_seconds, duration_seconds, completed, platform, device_type, browser) \
         VALUES ($1, $2, $3, $4, $5, 't', $6, $6 + make_interval(secs => $7), $6 + make_interval(secs => $7), false, $7, $7, 300, $8, \
                 'android', 'mobile', 'chrome') RETURNING id",
    )
    .bind(user)
    .bind(kind)
    .bind(library)
    .bind(subject)
    .bind(group)
    .bind(started)
    .bind(seconds)
    .bind(completed)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn warsaw(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Utc> {
    // CET (+1) before 2026-03-29 01:00 UTC, CEST (+2) after.
    let local = NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap();
    let offset = if local < NaiveDate::from_ymd_opt(2026, 3, 29).unwrap().and_hms_opt(2, 0, 0).unwrap() { 1 } else { 2 };
    Utc.from_utc_datetime(&(local - TimeDelta::hours(offset)))
}

#[tokio::test]
async fn statistics_over_every_kind() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let films = lisek_db::create_library(pool, "Filmy", "movies", &["/m".to_string()], false).await.unwrap().id;
    let shows = lisek_db::create_library(pool, "Seriale", "tv_shows", &["/t".to_string()], false).await.unwrap().id;
    let music = lisek_db::create_library(pool, "Muzyka", "music", &["/a".to_string()], false).await.unwrap().id;
    let books = lisek_db::create_library(pool, "Audiobooki", "audiobooks", &["/b".to_string()], false).await.unwrap().id;
    lisek_db::persist_scan_results(
        pool,
        films,
        &[
            ScanResult::Movie(ScannedMovie { ids: Default::default(), part: None, file_path: PathBuf::from("/m/a.mkv"), title: "Alfa".into(), year: Some(2001), file: facts(), concert: None }),
            ScanResult::Movie(ScannedMovie { ids: Default::default(), part: None, file_path: PathBuf::from("/m/b.mkv"), title: "Beta".into(), year: Some(2002), file: facts(), concert: None }),
            ScanResult::Movie(ScannedMovie { ids: Default::default(), part: None, file_path: PathBuf::from("/m/c.mkv"), title: "Nieobejrzany".into(), year: Some(2003), file: facts(), concert: None }),
        ],
    )
    .await
    .unwrap();
    lisek_db::persist_scan_results(
        pool,
        shows,
        &[ScanResult::Episode(ScannedEpisode { identity: Default::default(), aired: None,
            file_path: PathBuf::from("/t/s/S01E01.mkv"),
            series_title: "Serial".into(),
            season: 1,
            episode: 1,
            end_episode: None,
            file: facts(),
        })],
    )
    .await
    .unwrap();
    let alice = id_of(pool, "INSERT INTO users (username, password_hash) VALUES ('Alicja', 'x') RETURNING id").await;
    let bob = id_of(pool, "INSERT INTO users (username, password_hash) VALUES ('bob', 'x') RETURNING id").await;
    let alfa = id_of(pool, "SELECT id FROM media_items WHERE title = 'Alfa'").await;
    let beta = id_of(pool, "SELECT id FROM media_items WHERE title = 'Beta'").await;
    let episode = id_of(pool, "SELECT id FROM media_items WHERE item_type = 'episode'").await;
    let series = id_of(pool, "SELECT id FROM series").await;
    let artist = id_of(pool, &format!("INSERT INTO music_artists (library_id, name, folded) VALUES ('{music}', 'Zespół', 'zespol') RETURNING id")).await;
    let album = id_of(pool, &format!("INSERT INTO music_albums (library_id, artist_id, title, folded) VALUES ('{music}', '{artist}', 'Płyta', 'plyta') RETURNING id")).await;
    let track = id_of(
        pool,
        &format!("INSERT INTO music_tracks (library_id, album_id, artist_id, title, folded, file_path, duration_seconds, genre, codec) VALUES ('{music}', '{album}', '{artist}', 'Utwór', 'utwor', '/a/1.flac', 200, 'Rock', 'flac') RETURNING id"),
    )
    .await;
    let book = id_of(pool, &format!("INSERT INTO audiobooks (library_id, source_path, title, author, duration_seconds) VALUES ('{books}', '/b/1', 'Książka', 'Autor', 36000) RETURNING id")).await;

    // Days around the DST change in Warsaw (29 March 2026, 02:00 → 03:00).
    let d28 = warsaw(2026, 3, 28, 23, 30); // 22:30 UTC, still the 28th locally
    let d30 = warsaw(2026, 3, 30, 0, 30); // 22:30 UTC on the 29th, the 30th locally
    video(pool, alice, alfa, d28, 5900.0, true, "windows", "direct_play").await;
    video(pool, bob, alfa, d30, 1200.0, false, "smart_tv", "transcode").await;
    video(pool, bob, beta, d30, 10.0, false, "smart_tv", "transcode").await; // a peek: time, not a play
    video(pool, alice, episode, d30, 2400.0, true, "windows", "remux").await;
    activity(pool, alice, "music", Some(music), track, album, d30, 180.0, true).await;
    activity(pool, bob, "audiobook", Some(books), book, book, d28, 900.0, false).await;
    // Another month: not in the range.
    video(pool, alice, beta, warsaw(2026, 2, 10, 20, 0), 4000.0, true, "windows", "direct_play").await;

    let refreshed = rollup::refresh(pool, TZ).await.unwrap();
    assert!(refreshed.hours >= 3, "{refreshed:?}");
    let first = refreshed.generation;
    // Nothing new: the generation stays.
    assert_eq!(rollup::refresh(pool, TZ).await.unwrap().generation, first);

    let range = Filter::range(warsaw(2026, 3, 28, 0, 0), warsaw(2026, 3, 31, 0, 0), TZ);
    let k = overview::kpis(pool, &range).await.unwrap();
    assert_eq!(k.seconds, 5900.0 + 1200.0 + 10.0 + 2400.0 + 180.0 + 900.0);
    assert_eq!(k.sessions, 6);
    assert_eq!(k.plays, 5);
    assert_eq!(k.users, 2);
    assert_eq!(k.completed, 3);

    // Local days, across the DST change.
    let days = overview::by_day(pool, &range).await.unwrap();
    let day = |s: &str| days.iter().find(|d| d.day.to_string() == s).map(|d| d.seconds);
    assert_eq!(day("2026-03-28"), Some(5900.0 + 900.0));
    assert_eq!(day("2026-03-29"), None);
    assert_eq!(day("2026-03-30"), Some(1200.0 + 10.0 + 2400.0 + 180.0));
    let heat = overview::heatmap(pool, &range).await.unwrap();
    assert!(heat.iter().any(|c| c.weekday == 6 && c.hour == 23), "Saturday 23:30 local: {heat:?}");
    assert!(heat.iter().any(|c| c.weekday == 1 && c.hour == 0), "Monday 00:30 local: {heat:?}");
    let series_by_kind = overview::series(pool, &range, Granularity::Day).await.unwrap();
    assert!(series_by_kind.iter().any(|p| p.key == "music" && p.seconds == 180.0));
    assert!(series_by_kind.iter().any(|p| p.key == "video"));

    // Filters: user × library.
    let mut f = range.clone();
    f.users = vec![bob];
    f.libraries = vec![films];
    let k = overview::kpis(pool, &f).await.unwrap();
    assert_eq!((k.seconds, k.sessions, k.users), (1210.0, 2, 1));
    let mut f = range.clone();
    f.libraries = vec![music, books];
    assert_eq!(overview::kpis(pool, &f).await.unwrap().seconds, 1080.0);
    let mut f = range.clone();
    f.methods = vec!["transcode".into()];
    assert_eq!(overview::kpis(pool, &f).await.unwrap().sessions, 2);
    // A long range reads the daily aggregate: the same numbers.
    let long = Filter::range(warsaw(2026, 2, 1, 0, 0), warsaw(2026, 4, 1, 0, 0), TZ);
    let k = overview::kpis(pool, &long).await.unwrap();
    assert_eq!(k.seconds, 5900.0 + 1200.0 + 10.0 + 2400.0 + 180.0 + 900.0 + 4000.0);
    assert_eq!(k.sessions, 7);
    let long_days = overview::by_day(pool, &long).await.unwrap();
    assert_eq!(long_days.iter().find(|d| d.day.to_string() == "2026-03-30").map(|d| d.seconds), Some(1200.0 + 10.0 + 2400.0 + 180.0));
    assert_eq!(people::ranking(pool, &long, 5).await.unwrap()[0].active_days, 3);
    // the previous period is empty
    assert_eq!(overview::kpis(pool, &range.previous()).await.unwrap().sessions, 0);

    // Rankings, from the aggregate and from the sessions (method filter).
    let movies = content::ranking(pool, &range, Category::Movies, Order::Seconds, 10).await.unwrap();
    assert_eq!(movies[0].title.as_deref(), Some("Alfa"));
    assert_eq!((movies[0].users, movies[0].plays, movies[0].completed), (2, 2, 1));
    let shows_rank = content::ranking(pool, &range, Category::Series, Order::Seconds, 10).await.unwrap();
    assert_eq!(shows_rank[0].id, series);
    assert_eq!(shows_rank[0].title.as_deref(), Some("Serial"));
    let albums = content::ranking(pool, &range, Category::Albums, Order::Seconds, 10).await.unwrap();
    assert_eq!((albums[0].title.as_deref(), albums[0].subtitle.as_deref()), (Some("Płyta"), Some("Zespół")));
    let artists = content::ranking(pool, &range, Category::Artists, Order::Seconds, 10).await.unwrap();
    assert_eq!(artists[0].title.as_deref(), Some("Zespół"));
    let audiobooks = content::ranking(pool, &range, Category::Audiobooks, Order::Seconds, 10).await.unwrap();
    assert_eq!(audiobooks[0].image.as_deref(), Some(format!("/api/audiobooks/books/{book}/cover").as_str()));
    let mut transcoded = range.clone();
    transcoded.methods = vec!["transcode".into()];
    let raw = content::ranking(pool, &transcoded, Category::Movies, Order::Seconds, 10).await.unwrap();
    assert_eq!(raw.len(), 2);
    assert_eq!(raw[0].seconds, 1200.0);
    let abandoned = content::ranking(pool, &range, Category::Movies, Order::Abandoned, 10).await.unwrap();
    assert_eq!(abandoned[0].title.as_deref(), Some("Alfa"));
    let genres = content::genres(pool, &range, 10).await.unwrap();
    assert!(genres.iter().any(|g| g.key == "Rock" && g.seconds == 180.0));
    let years = content::years(pool, &range).await.unwrap();
    assert!(years.iter().any(|y| y.key == "2001"));
    let completion = content::completion(pool, &range).await.unwrap();
    assert!(completion.iter().any(|c| c.kind == "movie" && c.completed == 1 && c.abandoned == 2));
    let never = content::unwatched(pool, &[films], 10).await.unwrap();
    assert_eq!(never.oldest.iter().map(|u| u.title.as_str()).collect::<Vec<_>>(), ["Nieobejrzany"]);
    let detail = content::item(pool, &range, Category::Movies, alfa).await.unwrap();
    assert_eq!(detail.title.as_deref(), Some("Alfa"));
    assert_eq!(detail.viewers.len(), 2);
    assert_eq!(detail.sessions.len(), 2);
    assert_eq!(detail.dropoff.iter().sum::<i64>(), 1, "Bob stopped at 20 %");
    assert_eq!(detail.dropoff[2], 1);
    let series_detail = content::item(pool, &range, Category::Series, series).await.unwrap();
    assert_eq!(series_detail.sessions.len(), 1);
    assert!(content::games(pool, &range).await.unwrap().is_empty());

    // Users.
    let users = people::ranking(pool, &range, 10).await.unwrap();
    assert_eq!(users[0].username, "Alicja");
    assert_eq!(users[0].active_days, 2);
    let card = people::detail(pool, &range, bob).await.unwrap().unwrap();
    assert_eq!(card.sessions, 3);
    assert_eq!(card.history.len(), 3);
    assert!(card.kinds.iter().any(|k| k.key == "audiobook"));
    assert!(people::detail(pool, &range, Uuid::new_v4()).await.unwrap().is_none());

    // Devices and playback.
    let methods = devices::breakdown(pool, &range, "play_method").await.unwrap();
    assert!(methods.iter().any(|m| m.key == "transcode" && m.sessions == 2));
    let reasons = devices::video_breakdown(pool, &range, "reason").await.unwrap();
    assert!(reasons.iter().any(|r| r.key == "video_codec_not_supported" && r.sessions == 2));
    let resolutions = devices::video_breakdown(pool, &range, "resolution").await.unwrap();
    assert_eq!(resolutions[0].key, "4k");
    assert_eq!(devices::quality(pool, &range).await.unwrap().transcoded, 2);
    assert!(!devices::methods_over_time(pool, &range, Granularity::Day).await.unwrap().is_empty());

    // Libraries.
    let libs = library::libraries(pool).await.unwrap();
    let count = |id: Uuid| libs.iter().find(|l| l.id == id).map(|l| (l.items, l.groups));
    assert_eq!(count(films), Some((3, 0)));
    assert_eq!(count(shows), Some((1, 1)));
    assert_eq!(count(music), Some((1, 1)));
    assert_eq!(count(books), Some((1, 0)));
    assert!(library::formats(pool, &[]).await.unwrap().iter().any(|s| s.key == "music_codec:flac"));
    assert!(library::attention(pool, &[]).await.unwrap().iter().any(|a| a.issue == "no_cover" && a.kind == "music"));
    library::scans(pool, 5).await.unwrap();

    // Settings, views, samples, alerts.
    let mut s = settings::get(pool).await.unwrap();
    assert!(!s.anonymize);
    s.anonymize = true;
    s.retention_days = Some(365);
    settings::set(pool, &s).await.unwrap();
    assert_eq!(settings::get(pool).await.unwrap().retention_days, Some(365));
    assert!(settings::valid_timezone(pool, TZ).await);
    assert!(!settings::valid_timezone(pool, "Mars/Olympus").await);
    let view = settings::add_view(pool, alice, "Dzieci — miesiąc", "range=30d&user=x").await.unwrap();
    assert_eq!(settings::views(pool, alice).await.unwrap().len(), 1);
    assert!(!settings::delete_view(pool, bob, view.id).await.unwrap());
    assert!(settings::delete_view(pool, alice, view.id).await.unwrap());
    settings::add_sample(pool, &settings::Sample { at: Utc::now(), cpu_percent: Some(12.5), ffmpeg_processes: Some(2), ..Default::default() }).await.unwrap();
    assert_eq!(settings::samples(pool, Utc::now() - TimeDelta::hours(1), Utc::now() + TimeDelta::minutes(1), 60).await.unwrap().len(), 1);
    settings::alerts(pool, TZ).await.unwrap();
    assert!(settings::seen_values(pool, &range, "platform").await.unwrap().contains(&"smart_tv".to_string()));

    // A changed time zone rebuilds the days.
    rollup::refresh(pool, "UTC").await.unwrap();
    let utc_days = overview::by_day(pool, &Filter::range(warsaw(2026, 3, 28, 0, 0), warsaw(2026, 3, 31, 0, 0), "UTC")).await.unwrap();
    assert!(utc_days.iter().any(|d| d.day.to_string() == "2026-03-29"), "{utc_days:?}");
    db.drop().await;
}

#[tokio::test]
async fn recording_activity_and_tv() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let user = id_of(pool, "INSERT INTO users (username, password_hash) VALUES ('ola', 'x') RETURNING id").await;
    let track = Uuid::new_v4();
    let beat = |position: f64, playing: bool, ended: bool| Beat {
        user_id: user,
        kind: ActivityKind::Music,
        library_id: None,
        subject_id: track,
        group_id: None,
        title: "Utwór".into(),
        position,
        duration: 200.0,
        playing,
        finished: false,
        ended,
        client: ClientInfo { platform: "linux".into(), device_type: "desktop".into(), browser: Some("firefox".into()), ..ClientInfo::default() },
    };
    let first = collect::beat(pool, &beat(0.0, true, false)).await.unwrap();
    // 30 s later, still the same session.
    sqlx::query("UPDATE activity_sessions SET last_heartbeat_at = now() - interval '30 seconds'").execute(pool).await.unwrap();
    let second = collect::beat(pool, &beat(30.0, true, false)).await.unwrap();
    assert_eq!(first, second);
    sqlx::query("UPDATE activity_sessions SET last_heartbeat_at = now() - interval '20 seconds'").execute(pool).await.unwrap();
    collect::beat(pool, &beat(195.0, false, true)).await.unwrap();
    let (active, completed, ended): (f64, bool, bool) =
        sqlx::query_as("SELECT active_seconds, completed, ended_at IS NOT NULL FROM activity_sessions WHERE id = $1").bind(first).fetch_one(pool).await.unwrap();
    assert!((active - 50.0).abs() < 1.0, "{active}");
    assert!(completed && ended);
    // After the end, a new beat starts a new session.
    assert_ne!(collect::beat(pool, &beat(0.0, true, false)).await.unwrap(), first);

    // TV: open, two ticks, the viewer leaves.
    let channel = Uuid::new_v4();
    let session = Uuid::new_v4();
    collect::tv_open(pool, session, user, false, channel, None, "Kanał 1", &ClientInfo::default()).await.unwrap();
    collect::tv_tick(pool, &[session], 15.0).await.unwrap();
    collect::tv_tick(pool, &[session], 15.0).await.unwrap();
    let minutes: i64 = sqlx::query_scalar("SELECT count(*) FROM tv_watch_minutes").fetch_one(pool).await.unwrap();
    assert!((1..=2).contains(&minutes));
    collect::tv_tick(pool, &[], 15.0).await.unwrap();
    let (active, ended): (f64, bool) =
        sqlx::query_as("SELECT active_seconds, ended_at IS NOT NULL FROM activity_sessions WHERE id = $1").bind(session).fetch_one(pool).await.unwrap();
    assert_eq!(active, 30.0);
    assert!(ended);
    let range = Filter::range(Utc::now() - TimeDelta::hours(1), Utc::now() + TimeDelta::minutes(1), TZ);
    let summary = tv::summary(pool, &range, 10).await.unwrap();
    assert_eq!(summary.viewers, 1);
    assert_eq!(summary.peak_viewers, 1);
    assert_eq!(summary.own_minutes, minutes);
    tv::viewers_over_time(pool, &range, Granularity::Hour, 5).await.unwrap();
    rollup::refresh(pool, TZ).await.unwrap();
    assert!(overview::live(pool).await.unwrap().iter().all(|l| l.user_id == user));
    db.drop().await;
}

/// A million sessions: the aggregates, then the page's queries.
#[tokio::test]
async fn timing_on_a_million_sessions() {
    if std::env::var("LISEK_STATS_PERF").is_err() {
        eprintln!("LISEK_STATS_PERF not set; skipping the timing test");
        return;
    }
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let films = lisek_db::create_library(pool, "Filmy", "movies", &["/m".to_string()], false).await.unwrap().id;
    let movies: Vec<_> = (0..2000)
        .map(|i| ScanResult::Movie(ScannedMovie { ids: Default::default(), part: None, file_path: PathBuf::from(format!("/m/{i}.mkv")), title: format!("Film {i}"), year: Some(1990 + i % 30), file: facts(), concert: None }))
        .collect();
    lisek_db::persist_scan_results(pool, films, &movies).await.unwrap();
    sqlx::query("INSERT INTO users (username, password_hash) SELECT 'u' || n, 'x' FROM generate_series(1, 200) n").execute(pool).await.unwrap();
    let start = Instant::now();
    sqlx::query(
        "INSERT INTO playback_sessions (user_id, item_id, auth_token_hash, ticket_hash, started_at, last_heartbeat_at, ended_at, \
            watched_seconds, position_seconds, duration_seconds, completed, platform, device_type, browser, play_method) \
         SELECT u.id, m.id, 'a', 'x' || n, t, t + interval '30 minutes', t + interval '30 minutes', 600 + (n % 5000), 600, 6000, n % 3 = 0, \
                (ARRAY['windows','android','smart_tv','linux'])[1 + (n % 200) % 4], (ARRAY['desktop','mobile','tv'])[1 + (n % 200) % 3], \
                (ARRAY['firefox','chrome','safari'])[1 + (n % 200) % 3], (ARRAY['direct_play','remux','transcode'])[1 + (n % 2000) % 3] \
         FROM generate_series(1, 1000000) n \
         CROSS JOIN LATERAL (SELECT now() - make_interval(secs => (n * 31.5)) AS t) tt \
         JOIN LATERAL (SELECT id FROM users ORDER BY id OFFSET (n % 200) LIMIT 1) u ON true \
         JOIN LATERAL (SELECT id FROM media_items ORDER BY id OFFSET (n % 2000) LIMIT 1) m ON true",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("ANALYZE").execute(pool).await.unwrap();
    eprintln!("generated 1M sessions (~1 year) in {:?}", start.elapsed());
    let start = Instant::now();
    let r = rollup::refresh(pool, TZ).await.unwrap();
    eprintln!("first rollup: {} hours, {} days in {:?}", r.hours, r.days, start.elapsed());
    sqlx::query("ANALYZE").execute(pool).await.unwrap();
    let hourly: i64 = sqlx::query_scalar("SELECT count(*) FROM stats_hourly").fetch_one(pool).await.unwrap();
    let items: i64 = sqlx::query_scalar("SELECT count(*) FROM stats_daily_items").fetch_one(pool).await.unwrap();
    eprintln!("stats_hourly rows: {hourly}, stats_daily_items rows: {items}");

    // A new heartbeat: an incremental refresh touches one hour.
    sqlx::query("UPDATE playback_sessions SET last_heartbeat_at = now() WHERE ticket_hash = 'x1'").execute(pool).await.unwrap();
    let start = Instant::now();
    let r = rollup::refresh(pool, TZ).await.unwrap();
    eprintln!("incremental rollup: {} hours, {} days in {:?}", r.hours, r.days, start.elapsed());
    assert!(r.hours <= 3);

    let now = Utc::now();
    for (label, days) in [("7 days", 7), ("30 days", 30), ("365 days", 365)] {
        let f = Filter::range(now - TimeDelta::days(days), now, TZ);
        let start = Instant::now();
        overview::kpis(pool, &f).await.unwrap();
        overview::kpis(pool, &f.previous()).await.unwrap();
        overview::series(pool, &f, Granularity::auto(f.from, f.to)).await.unwrap();
        overview::heatmap(pool, &f).await.unwrap();
        overview::active_users(pool, &f).await.unwrap();
        let overview_time = start.elapsed();
        let start = Instant::now();
        content::ranking(pool, &f, Category::Movies, Order::Seconds, 10).await.unwrap();
        content::completion(pool, &f).await.unwrap();
        let content_time = start.elapsed();
        let start = Instant::now();
        people::ranking(pool, &f, 20).await.unwrap();
        devices::breakdown(pool, &f, "play_method").await.unwrap();
        let users_time = start.elapsed();
        let mut raw = f.clone();
        raw.methods = vec!["transcode".into()];
        let start = Instant::now();
        content::ranking(pool, &raw, Category::Movies, Order::Seconds, 10).await.unwrap();
        devices::video_breakdown(pool, &raw, "reason").await.unwrap();
        let raw_time = start.elapsed();
        eprintln!("{label}: overview {overview_time:?}, content {content_time:?}, users+devices {users_time:?}, raw-filtered {raw_time:?}");
        assert!(overview_time < Duration::from_secs(3), "{label} overview too slow");
    }
    db.drop().await;
}

/// PERF-001: formats come from the counts kept after a scan; a library
/// marked as changed is counted again, and so is one never counted.
#[tokio::test]
async fn formats_are_counted_once_and_again_after_a_change() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let mut ids = Vec::new();
    for (name, films) in [("Filmy", 3), ("Dokumenty", 1)] {
        let lib = lisek_db::create_library(pool, name, "movies", &[format!("/{name}")], false).await.unwrap().id;
        let scanned: Vec<_> = (0..films)
            .map(|n| ScanResult::Movie(ScannedMovie { ids: Default::default(), part: None, file_path: PathBuf::from(format!("/{name}/{n}.mkv")), title: format!("{name} {n}"), year: None, concert: None, file: facts() }))
            .collect();
        lisek_db::persist_scan_results(pool, lib, &scanned).await.unwrap();
        ids.push(lib);
    }
    sqlx::query("UPDATE media_items SET container = 'matroska'").execute(pool).await.unwrap();
    let count = async |libs: &[Uuid]| library::formats(pool, libs).await.unwrap().into_iter().find(|b| b.key == "container:matroska").map_or(0, |b| b.sessions);
    assert_eq!((count(&[]).await, count(&ids[..1]).await, count(&ids[1..]).await), (4, 3, 1));
    // Kept: a change nobody announced is not looked for…
    sqlx::query("DELETE FROM media_items WHERE file_path = '/Filmy/0.mkv'").execute(pool).await.unwrap();
    assert_eq!(count(&[]).await, 4);
    // …until the library is marked, or a scan counts it.
    library::forget_formats(pool, &ids[..1]).await.unwrap();
    assert_eq!(count(&[]).await, 3);
    sqlx::query("DELETE FROM media_items WHERE file_path = '/Filmy/1.mkv'").execute(pool).await.unwrap();
    library::count_formats(pool, ids[0]).await.unwrap();
    assert_eq!(count(&ids[..1]).await, 1);
    library::count_formats(pool, Uuid::new_v4()).await.expect("a library deleted meanwhile is no error");
    db.drop().await;
}

/// PERF-005: every foreign key whose parent people delete has an index.
#[tokio::test]
async fn deleting_parents_does_not_read_whole_tables() {
    let Some(db) = TestDb::create().await else { return };
    // Parents nobody deletes (games, providers, administrators' names in
    // logs), or children of a few rows.
    let fine = [
        "admin_audit.admin_id", "api_keys.created_by", "device_codes.approved_by", "ebook_files.pinned_ebook_id", "ebook_progress.file_id", "ebooks.default_file_id",
        "game_admin_log.admin_id", "game_runs.game_key", "game_stats_daily.user_id", "media_items.forced_provider", "reupload_expectations.created_by",
        "reupload_expectations.new_item_id", "scan_jobs.requested_by", "transcode_kills.user_id", "tv_channel_history.user_id", "tv_channels.fallback_filler_id",
        "tv_channels.ident_preset_id", "tv_channels.next_up_video_id", "tv_channels.timeshift_of", "tv_slots.mid_filler_id", "tv_slots.post_filler_id",
        "tv_slots.pre_filler_id", "tv_slots.tail_filler_id", "activity_sessions.library_id",
    ];
    let bare: Vec<String> = sqlx::query_scalar(
        "SELECT c.conrelid::regclass::text || '.' || a.attname FROM pg_constraint c \
         JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1] \
         WHERE c.contype = 'f' AND NOT EXISTS (SELECT 1 FROM pg_index i WHERE i.indrelid = c.conrelid AND i.indkey[0] = c.conkey[1]) ORDER BY 1",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    let missing: Vec<_> = bare.iter().filter(|c| !fine.contains(&c.as_str())).collect();
    assert!(missing.is_empty(), "foreign keys without an index: {missing:?}");
    db.drop().await;
}
