//! Database-backed tests for Faza 26 TV channels: the timeline survives a
//! restart, rebuilds are atomic and serialized, a refresh keeps what plays
//! now, and the schedule's sources resolve to real items.
//! Opt-in: see `common/mod.rs`.

use chrono::{DateTime, Duration, Utc};
use lisek_db::tv::{self, ChannelInput, FillerPresetRow, RebuildMode, SlotInput};
use sqlx::PgPool;
use uuid::Uuid;

mod common;
use common::TestDb;

async fn library(pool: &PgPool, name: &str, kind: &str) -> Uuid {
    lisek_db::create_library(pool, name, kind, &["/media/x".to_string()], false).await.unwrap().id
}

async fn movie(pool: &PgPool, lib: Uuid, title: &str, minutes: f64) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, item_type, title, file_path, metadata, duration_seconds) \
         VALUES ($1, 'movie', $2, $3, '{\"year\": 2001}', $4) RETURNING id",
    )
    .bind(lib)
    .bind(title)
    .bind(format!("/media/x/{title}.mkv"))
    .bind(minutes * 60.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn episode(pool: &PgPool, lib: Uuid, show: &str, number: i32, minutes: f64) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, item_type, title, file_path, metadata, duration_seconds) \
         VALUES ($1, 'episode', $2, $3, jsonb_build_object('season', 1, 'episode', $4::int), $5) RETURNING id",
    )
    .bind(lib)
    .bind(show)
    .bind(format!("/media/x/{show}.S01E{number:02}.mkv"))
    .bind(number)
    .bind(minutes * 60.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn channel_input(number: &str, name: &str) -> ChannelInput {
    ChannelInput {
        number: number.into(),
        name: name.into(),
        group_title: None,
        enabled: true,
        timezone: "Europe/Warsaw".into(),
        quality: "720p".into(),
        fallback_filler_id: None,
        keep_running: false,
    }
}

fn slot(kind: &str, id: Uuid, mode: &str) -> SlotInput {
    SlotInput {
        start_time: None,
        start_mode: "strict".into(),
        days_of_week: 127,
        source_kind: kind.into(),
        source_id: id,
        play_order: "season_episode".into(),
        mode: mode.into(),
        count: (mode == "multiple").then_some(2),
        duration_minutes: (mode == "duration").then_some(60),
        tail_mode: "offline".into(),
        pre_filler_id: None,
        mid_filler_id: None,
        post_filler_id: None,
        tail_filler_id: None,
        title_override: None,
        in_guide: true,
        mid_mode: "none".into(),
        mid_every_minutes: None,
        post_every: 1,
        filler_rules: vec![],
    }
}

async fn all_items(pool: &PgPool, channel: Uuid) -> Vec<(DateTime<Utc>, DateTime<Utc>, String)> {
    sqlx::query_as("SELECT starts_at, ends_at, kind FROM tv_playout_items WHERE channel_id = $1 ORDER BY starts_at")
        .bind(channel)
        .fetch_all(pool)
        .await
        .unwrap()
}

fn assert_no_overlap(items: &[(DateTime<Utc>, DateTime<Utc>, String)]) {
    for pair in items.windows(2) {
        assert!(pair[0].1 <= pair[1].0, "overlap: {:?} / {:?}", pair[0], pair[1]);
    }
}

#[tokio::test]
async fn a_channel_plays_its_schedule_and_survives_a_restart() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let shows = library(pool, "Seriale", "tv_shows").await;
    for n in 1..=3 {
        episode(pool, shows, "Zdrowie", n, 40.0).await;
    }
    let series: Uuid = sqlx::query_scalar("SELECT id FROM series WHERE title = 'Zdrowie'").fetch_one(pool).await.unwrap();

    let channel = tv::create_channel(pool, &channel_input("7", "Siódemka")).await.unwrap();
    assert!(tv::number_taken(pool, "7", None).await.unwrap());
    assert!(!tv::number_taken(pool, "7", Some(channel.id)).await.unwrap());
    assert_eq!(tv::next_free_number(pool).await.unwrap(), "1");
    let mut flood = slot("series", series, "flood");
    flood.start_time = Some("06:00".into());
    assert!(tv::replace_slots(pool, channel.id, &[flood]).await.unwrap());

    let now: DateTime<Utc> = "2026-11-16T10:10:00Z".parse().unwrap();
    let due = tv::builds_due(pool, now).await.unwrap();
    assert_eq!(due, vec![(channel.id, RebuildMode::Reset)], "a new channel is planned from scratch");
    let result = tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap().unwrap();
    assert!(result.planned > 100, "72 hours of 40 minute episodes");
    assert!(tv::builds_due(pool, now).await.unwrap().is_empty());

    let entry = tv::item_at(pool, channel.id, now + Duration::minutes(5)).await.unwrap().unwrap();
    assert_eq!(entry.title, "Zdrowie");
    assert_eq!(entry.subtitle.as_deref(), Some("S01E01"));
    assert_eq!(entry.path.as_deref(), Some("/media/x/Zdrowie.S01E01.mkv"));
    assert_eq!(entry.starts_at, now, "a flood in progress starts at the first plan");
    let next = tv::item_after(pool, channel.id, now + Duration::minutes(5)).await.unwrap().unwrap();
    assert_eq!(next.subtitle.as_deref(), Some("S01E02"));
    assert_eq!(next.starts_at, entry.ends_at);
    assert_no_overlap(&all_items(pool, channel.id).await);

    // A new connection pool: a restarted server. The same answer, no rebuild.
    let again = db.reconnect().await;
    let same = tv::item_at(&again, channel.id, now + Duration::minutes(5)).await.unwrap().unwrap();
    assert_eq!((same.starts_at, same.title.as_str(), same.subtitle.as_deref()), (entry.starts_at, "Zdrowie", Some("S01E01")));
    assert!(tv::builds_due(&again, now).await.unwrap().is_empty());
    again.close().await;
    db.drop().await;
}

#[tokio::test]
async fn continue_extends_without_touching_what_is_planned() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    for (i, title) in ["A", "B", "C", "D"].iter().enumerate() {
        movie(pool, lib, title, 90.0 + i as f64).await;
    }
    let channel = tv::create_channel(pool, &channel_input("1", "Kino")).await.unwrap();
    let mut s = slot("library", lib, "flood");
    s.play_order = "shuffle".into();
    tv::replace_slots(pool, channel.id, &[s]).await.unwrap();

    let t0: DateTime<Utc> = "2026-11-16T10:00:00Z".parse().unwrap();
    tv::rebuild(pool, channel.id, RebuildMode::Reset, t0).await.unwrap();
    let before = all_items(pool, channel.id).await;

    // Two days later the horizon moved: only the end is added.
    let t1 = t0 + Duration::hours(30);
    assert_eq!(tv::builds_due(pool, t1).await.unwrap(), vec![(channel.id, RebuildMode::Continue)]);
    tv::rebuild(pool, channel.id, RebuildMode::Continue, t1).await.unwrap();
    let after = all_items(pool, channel.id).await;
    // (Entries that ended more than a day ago are pruned.)
    let kept: Vec<_> = before.iter().filter(|i| i.1 > t1 - Duration::hours(24)).cloned().collect();
    assert_eq!(&after[..kept.len()], &kept[..], "nothing already planned changed");
    assert!(after.len() > before.len());
    assert!(after.last().unwrap().1 >= t1 + Duration::hours(71));
    assert_no_overlap(&after);
    db.drop().await;
}

#[tokio::test]
async fn a_refresh_keeps_the_current_item_and_replans_the_rest() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    let a = movie(pool, lib, "Alfa", 100.0).await;
    let b = movie(pool, lib, "Beta", 100.0).await;
    let channel = tv::create_channel(pool, &channel_input("2", "Dwójka")).await.unwrap();
    tv::replace_slots(pool, channel.id, &[slot("movie", a, "flood")]).await.unwrap();
    let t0: DateTime<Utc> = "2026-11-16T10:00:00Z".parse().unwrap();
    tv::rebuild(pool, channel.id, RebuildMode::Reset, t0).await.unwrap();

    let now = t0 + Duration::minutes(130); // inside the second showing of Alfa
    let playing = tv::item_at(pool, channel.id, now).await.unwrap().unwrap();
    assert_eq!(playing.title, "Alfa");

    // The administrator swaps the source for another film.
    tv::replace_slots(pool, channel.id, &[slot("movie", b, "flood")]).await.unwrap();
    assert_eq!(tv::builds_due(pool, now).await.unwrap(), vec![(channel.id, RebuildMode::Refresh)]);
    tv::rebuild(pool, channel.id, RebuildMode::Refresh, now).await.unwrap();

    let still = tv::item_at(pool, channel.id, now).await.unwrap().unwrap();
    assert_eq!((still.title.as_str(), still.starts_at), ("Alfa", playing.starts_at), "the viewer's film is not cut off");
    let next = tv::item_after(pool, channel.id, now).await.unwrap().unwrap();
    assert_eq!((next.title.as_str(), next.starts_at), ("Beta", playing.ends_at), "and the new schedule follows it");
    assert_no_overlap(&all_items(pool, channel.id).await);
    assert!(tv::builds_due(pool, now).await.unwrap().is_empty());
    db.drop().await;
}

#[tokio::test]
async fn concurrent_rebuilds_queue_up_and_leave_one_clean_timeline() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    for n in 0..5 {
        movie(pool, lib, &format!("Film {n}"), 95.0).await;
    }
    let channel = tv::create_channel(pool, &channel_input("3", "Trójka")).await.unwrap();
    tv::replace_slots(pool, channel.id, &[slot("library", lib, "flood")]).await.unwrap();
    let now: DateTime<Utc> = "2026-11-16T10:00:00Z".parse().unwrap();

    let mut tasks = Vec::new();
    for i in 0..6 {
        let pool = pool.clone();
        let mode = if i % 2 == 0 { RebuildMode::Refresh } else { RebuildMode::Continue };
        tasks.push(tokio::spawn(async move { tv::rebuild(&pool, channel.id, mode, now).await }));
    }
    // A reader polls while they run: every answer is a whole timeline.
    let reader = {
        let pool = pool.clone();
        tokio::spawn(async move {
            for _ in 0..40 {
                let items: Vec<(DateTime<Utc>, DateTime<Utc>)> =
                    sqlx::query_as("SELECT starts_at, ends_at FROM tv_playout_items WHERE channel_id = $1 ORDER BY starts_at").bind(channel.id).fetch_all(&pool).await.unwrap();
                for pair in items.windows(2) {
                    assert!(pair[0].1 <= pair[1].0, "a reader saw overlapping entries");
                }
                if let Some(last) = items.last() {
                    assert!(last.1 - items[0].0 >= Duration::hours(70), "a reader saw a partly built timeline");
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
    };
    for task in tasks {
        task.await.unwrap().unwrap().unwrap();
    }
    reader.await.unwrap();
    let items = all_items(pool, channel.id).await;
    assert_no_overlap(&items);
    assert!(items.last().unwrap().1 - items[0].0 >= Duration::hours(70));
    db.drop().await;
}

#[tokio::test]
async fn fillers_come_from_folders_and_are_planned_around_films() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    let film = movie(pool, lib, "Film", 22.0).await;
    let folder = tv::add_folder(pool, "/media/reklamy").await.unwrap().unwrap();
    assert!(tv::add_folder(pool, "/media/reklamy").await.unwrap().is_none(), "no duplicates");
    tv::replace_folder_files(pool, folder.id, &[("/media/reklamy/a.mp4".into(), 30_000, None), ("/media/reklamy/b.mp4".into(), 45_000, None)], &[], None).await.unwrap();
    let files = tv::folder_files(pool, folder.id).await.unwrap();
    assert_eq!(files.len(), 2);
    // A rescan keeps ids of files that are still there.
    tv::replace_folder_files(pool, folder.id, &[("/media/reklamy/a.mp4".into(), 30_000, None)], &[], None).await.unwrap();
    let after = tv::folder_files(pool, folder.id).await.unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, files.iter().find(|f| f.path.ends_with("a.mp4")).unwrap().id);

    let preset = tv::save_preset(
        pool,
        &FillerPresetRow { id: Uuid::nil(), name: "Do pół godziny".into(), kind: "post".into(), mode: "pad".into(), count: None, duration_seconds: None, pad_minutes: Some(30), folder_ids: vec![folder.id], pick: "shuffle".into(), min_gap: 1, categories: vec![], file_ids: vec![], look: Default::default() },
    )
    .await
    .unwrap()
    .unwrap();
    let clash = FillerPresetRow { id: Uuid::nil(), name: "do pół GODZINY".into(), ..preset.clone() };
    assert!(tv::save_preset(pool, &clash).await.unwrap().is_none(), "names are unique, ignoring case");

    let channel = tv::create_channel(pool, &channel_input("4", "Czwórka")).await.unwrap();
    let mut s = slot("movie", film, "multiple");
    s.count = Some(2);
    s.post_filler_id = Some(preset.id);
    tv::replace_slots(pool, channel.id, &[s]).await.unwrap();
    let now: DateTime<Utc> = "2026-11-16T09:00:00Z".parse().unwrap(); // 10:00 in Warsaw
    tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap();
    let entries = tv::items_between(pool, channel.id, now, now + Duration::hours(2)).await.unwrap();
    let kinds: Vec<_> = entries.iter().map(|e| e.kind.as_db()).collect();
    assert_eq!(kinds[0], "content");
    let second = kinds[1..].iter().position(|k| *k == "content").unwrap() + 1;
    assert!(kinds[1..second].iter().all(|k| *k == "post"), "{kinds:?}");
    assert_eq!(entries[second - 1].ends_at, now + Duration::minutes(30), "padded to the half hour of the local clock");
    assert_eq!(entries[second].starts_at, now + Duration::minutes(30));
    assert_eq!(entries[1].path.as_deref(), Some("/media/reklamy/a.mp4"));

    let programmes = tv::guide(pool, channel.id, now, now + Duration::hours(2)).await.unwrap();
    assert_eq!((programmes[0].title.as_str(), programmes[0].starts_at, programmes[0].ends_at), ("Film", now, now + Duration::minutes(30)));

    // Deleting the folder removes the files and the preset's link to it.
    assert!(tv::delete_folder(pool, folder.id).await.unwrap());
    assert!(tv::list_presets(pool).await.unwrap()[0].folder_ids.is_empty());
    assert_eq!(tv::builds_due(pool, now).await.unwrap(), vec![(channel.id, RebuildMode::Refresh)], "the channel is replanned without the ads");
    db.drop().await;
}

/// Faza 30, the bug: a folder of ads and idents scanned into the database
/// showed nothing to choose in the channel editor, because the editor
/// offers sets (presets) and every file had the folder's category. Now
/// subfolders give the category, unreadable files are kept with the
/// reason, and a set by category finds the files.
#[tokio::test]
async fn subfolder_categories_problems_and_sets_by_category() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    let film = movie(pool, lib, "Film", 22.0).await;
    let folder = tv::add_folder(pool, "/media/tv").await.unwrap().unwrap();
    tv::replace_folder_files(
        pool,
        folder.id,
        &[("/media/tv/reklamy/a.mp4".into(), 30_000, Some("ad".into())), ("/media/tv/identy/i.mp4".into(), 5_000, Some("ident".into())), ("/media/tv/x.mp4".into(), 10_000, None)],
        &[("/media/tv/zly.mp4".into(), "probe_failed".into())],
        Some("unreadable_files:1"),
    )
    .await
    .unwrap();
    let files = tv::folder_files(pool, folder.id).await.unwrap();
    let cat = |p: &str| files.iter().find(|f| f.path.ends_with(p)).unwrap().effective_category.clone();
    assert_eq!((cat("a.mp4"), cat("i.mp4"), cat("x.mp4")), ("ad".into(), "ident".into(), "ad".into()), "x.mp4 takes the folder's");
    let listed = tv::list_folders(pool).await.unwrap();
    assert_eq!((listed[0].file_count, listed[0].total_ms, listed[0].problem_count), (3, 45_000, 1));
    let problems = tv::folder_problems(pool, folder.id).await.unwrap();
    assert_eq!((problems[0].path.as_str(), problems[0].reason.as_str()), ("/media/tv/zly.mp4", "probe_failed"));

    // A category set by hand survives a rescan; `None` goes back to automatic.
    let x = files.iter().find(|f| f.path.ends_with("x.mp4")).unwrap().id;
    assert_eq!(tv::set_files_category(pool, &[x], Some("promo")).await.unwrap(), 1);
    tv::replace_folder_files(pool, folder.id, &[("/media/tv/reklamy/a.mp4".into(), 30_000, Some("ad".into())), ("/media/tv/identy/i.mp4".into(), 5_000, Some("ident".into())), ("/media/tv/x.mp4".into(), 10_000, None)], &[], None)
        .await
        .unwrap();
    let again = tv::folder_files(pool, folder.id).await.unwrap();
    let xr = again.iter().find(|f| f.id == x).unwrap();
    assert_eq!((xr.effective_category.as_str(), xr.category_manual), ("promo", true));
    assert!(tv::folder_problems(pool, folder.id).await.unwrap().is_empty(), "the problems are replaced by the rescan");

    // A set by category plays the idents of the subfolder.
    let preset = tv::save_preset(
        pool,
        &FillerPresetRow { id: Uuid::nil(), name: "Identy".into(), kind: "post".into(), mode: "count".into(), count: Some(1), duration_seconds: None, pad_minutes: None, folder_ids: vec![], pick: "shuffle".into(), min_gap: 1, categories: vec!["ident".into()], file_ids: vec![], look: Default::default() },
    )
    .await
    .unwrap()
    .unwrap();
    let channel = tv::create_channel(pool, &channel_input("30", "Trzydziestka")).await.unwrap();
    let mut s = slot("movie", film, "multiple");
    s.count = Some(2);
    s.post_filler_id = Some(preset.id);
    tv::replace_slots(pool, channel.id, &[s]).await.unwrap();
    let now: DateTime<Utc> = "2026-11-16T09:00:00Z".parse().unwrap();
    tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap();
    let entries = tv::items_between(pool, channel.id, now, now + Duration::hours(1)).await.unwrap();
    assert_eq!(entries[1].kind.as_db(), "post");
    assert_eq!(entries[1].path.as_deref(), Some("/media/tv/identy/i.mp4"));

    // A set of single files.
    let single = tv::save_preset(
        pool,
        &FillerPresetRow { name: "Jeden plik".into(), file_ids: vec![x], categories: vec![], ..FillerPresetRow { id: Uuid::nil(), ..preset.clone() } },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(single.file_ids, vec![x]);
    db.drop().await;
}

/// Faza 30: a dry run plans like the playout without saving; the history
/// brings an earlier configuration back.
#[tokio::test]
async fn simulation_saves_nothing_and_history_restores() {
    use lisek_db::tv_studio as studio;
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    let film = movie(pool, lib, "Film", 22.0).await;
    let other = movie(pool, lib, "Inny", 30.0).await;
    let channel = tv::create_channel(pool, &channel_input("31", "Studio")).await.unwrap();
    tv::replace_slots(pool, channel.id, &[slot("movie", film, "multiple")]).await.unwrap();
    let now: DateTime<Utc> = "2026-11-16T09:00:00Z".parse().unwrap();
    let simulated = studio::simulate(pool, channel.id, now, now + Duration::hours(2)).await.unwrap().unwrap();
    assert!(!simulated.is_empty() && simulated[0].title == "Film", "{simulated:?}");
    assert!(tv::items_between(pool, channel.id, now, now + Duration::hours(2)).await.unwrap().is_empty(), "nothing saved");

    let first = studio::record(pool, channel.id, None, Some("admin"), "Pierwsza wersja").await.unwrap().unwrap();
    assert!(studio::record(pool, channel.id, None, Some("admin"), "Bez zmian").await.unwrap().is_none(), "no entry without a change");
    studio::set_epg_templates(pool, channel.id, &studio::EpgTemplates { title: Some("{tytuł}".into()), description: None }).await.unwrap();
    let mut changed = channel_input("31", "Studio 2");
    changed.quality = "1080p".into();
    tv::update_channel(pool, channel.id, &changed).await.unwrap();
    tv::replace_slots(pool, channel.id, &[slot("movie", other, "multiple"), slot("movie", film, "multiple")]).await.unwrap();
    let extra = tv::create_schedule(pool, channel.id, &tv::ScheduleInput { name: "Weekend".into(), color: "#ff0000".into(), days_of_week: 0b1100000, priority: 1, date_from: None, date_to: None, enabled: true }).await.unwrap().unwrap();
    studio::record(pool, channel.id, None, Some("admin"), "Druga wersja").await.unwrap().unwrap();
    assert_eq!(studio::history(pool, channel.id).await.unwrap().len(), 2);

    let snap = studio::stored_snapshot(pool, channel.id, first.id).await.unwrap().unwrap();
    assert!(studio::restore(pool, channel.id, &snap).await.unwrap());
    let back = tv::get_channel(pool, channel.id).await.unwrap().unwrap();
    assert_eq!((back.name.as_str(), back.quality.as_str()), ("Studio", channel.quality.as_str()));
    let slots = tv::list_slots(pool, channel.id).await.unwrap();
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].slot.source_id, film);
    let schedules = tv::list_schedules(pool, channel.id).await.unwrap();
    assert!(!schedules.iter().any(|s| s.id == extra.id), "the schedule added later is gone");
    assert_eq!(studio::epg_templates(pool, channel.id).await.unwrap().unwrap(), studio::EpgTemplates::default());

    // Ending what plays now.
    tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap();
    let mid = now + Duration::minutes(5);
    assert!(studio::end_current(pool, channel.id, mid).await.unwrap());
    let current = tv::items_between(pool, channel.id, now, mid + Duration::seconds(1)).await.unwrap();
    assert_eq!(current[0].ends_at, mid);
    db.drop().await;
}

#[tokio::test]
async fn schedules_are_copied_and_sources_searched() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    let film = movie(pool, lib, "Pan Tadeusz", 100.0).await;
    episode(pool, library(pool, "Seriale", "tv_shows").await, "Pan Samochodzik", 1, 40.0).await;

    let hits = tv::search_sources(pool, "pan ", 10).await.unwrap();
    let kinds: Vec<(&str, &str)> = hits.iter().map(|h| (h.kind.as_str(), h.title.as_str())).collect();
    assert!(kinds.contains(&("movie", "Pan Tadeusz")) && kinds.contains(&("series", "Pan Samochodzik")), "{kinds:?}");
    assert!(tv::search_sources(pool, "100%", 10).await.unwrap().is_empty(), "LIKE wildcards are literal");

    let a = tv::create_channel(pool, &channel_input("1", "A")).await.unwrap();
    let b = tv::create_channel(pool, &channel_input("2", "B")).await.unwrap();
    let mut s = slot("movie", film, "one");
    s.start_time = Some("20:30".into());
    tv::replace_slots(pool, a.id, &[s, slot("library", lib, "flood")]).await.unwrap();
    let before = tv::get_channel(pool, b.id).await.unwrap().unwrap().schedule_version;
    assert!(tv::copy_schedule(pool, a.id, b.id).await.unwrap());
    let copied = tv::list_slots(pool, b.id).await.unwrap();
    assert_eq!(copied.len(), 2);
    assert_eq!(copied[0].slot.start_time.as_deref(), Some("20:30"));
    assert_eq!(copied[0].source_label.as_deref(), Some("Pan Tadeusz"));
    assert_eq!(copied[1].source_label.as_deref(), Some("Filmy"));
    assert_ne!(copied[0].id, tv::list_slots(pool, a.id).await.unwrap()[0].id, "new slots, not shared ones");
    assert!(tv::get_channel(pool, b.id).await.unwrap().unwrap().schedule_version > before);
    assert!(!tv::copy_schedule(pool, a.id, Uuid::new_v4()).await.unwrap());

    // A source that was deleted plays nothing, and the schedule still builds.
    sqlx::query("DELETE FROM media_items WHERE id = $1").bind(film).execute(pool).await.unwrap();
    let result = tv::rebuild(pool, a.id, RebuildMode::Reset, Utc::now()).await.unwrap().unwrap();
    assert!(result.warnings.iter().any(|w| w.contains("slot 1")), "{:?}", result.warnings);
    // Whole-database invariants: deleting a channel takes its rows along.
    assert!(tv::delete_channel(pool, a.id).await.unwrap().is_some());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM tv_slots WHERE channel_id = $1").bind(a.id).fetch_one(pool).await.unwrap();
    assert_eq!(left, 0);
    db.drop().await;
}

#[tokio::test]
async fn a_removed_film_leaves_a_gap_not_a_broken_timeline() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    let a = movie(pool, lib, "Alfa", 50.0).await;
    let channel = tv::create_channel(pool, &channel_input("5", "Piątka")).await.unwrap();
    tv::replace_slots(pool, channel.id, &[slot("movie", a, "flood")]).await.unwrap();
    let now: DateTime<Utc> = "2026-11-16T10:00:00Z".parse().unwrap();
    tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap();
    sqlx::query("DELETE FROM media_items WHERE id = $1").bind(a).execute(pool).await.unwrap();
    let entry = tv::item_at(pool, channel.id, now + Duration::minutes(10)).await.unwrap().unwrap();
    assert_eq!(entry.title, "Alfa");
    assert!(entry.path.is_none(), "the entry stays for the guide; the stream sees no file and shows the fallback");
    db.drop().await;
}

fn schedule_input(name: &str, days: i16) -> tv::ScheduleInput {
    tv::ScheduleInput { name: name.into(), color: "#3366CC".into(), days_of_week: days, priority: 0, date_from: None, date_to: None, enabled: true }
}

#[tokio::test]
async fn a_channel_switches_schedules_by_weekday() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    let a = movie(pool, lib, "Alfa", 50.0).await;
    let b = movie(pool, lib, "Beta", 45.0).await;
    let channel = tv::create_channel(pool, &channel_input("6", "Szóstka")).await.unwrap();

    // A new channel has its default schedule; the Faza 26 API edits it.
    let schedules = tv::list_schedules(pool, channel.id).await.unwrap();
    assert_eq!(schedules.len(), 1);
    assert!(schedules[0].is_default && schedules[0].name == tv::DEFAULT_SCHEDULE_NAME);
    tv::replace_slots(pool, channel.id, &[slot("movie", a, "flood")]).await.unwrap();
    assert_eq!(tv::list_schedule_slots(pool, schedules[0].id).await.unwrap().len(), 1);

    // Tuesday (bit 1) has its own schedule.
    let tuesday = tv::create_schedule(pool, channel.id, &schedule_input("Wtorek", 1 << 1)).await.unwrap().unwrap();
    tv::replace_schedule_slots(pool, tuesday.id, &[slot("movie", b, "flood")]).await.unwrap().unwrap();
    assert!(matches!(tv::delete_schedule(pool, schedules[0].id).await.unwrap(), tv::DeleteSchedule::IsDefault));

    // Monday 11:00 in Warsaw.
    let now: DateTime<Utc> = "2026-11-16T10:00:00Z".parse().unwrap();
    tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap().unwrap();
    assert_no_overlap(&all_items(pool, channel.id).await);
    let tuesday_start: DateTime<Utc> = "2026-11-16T23:00:00Z".parse().unwrap();
    let wednesday_start: DateTime<Utc> = "2026-11-17T23:00:00Z".parse().unwrap();
    let entries = tv::items_between(pool, channel.id, now, now + Duration::hours(60)).await.unwrap();
    for e in &entries {
        let in_tuesday = e.starts_at >= tuesday_start && e.starts_at < wednesday_start;
        assert_eq!(e.title == "Beta", in_tuesday, "{} at {}", e.title, e.starts_at);
        assert_eq!(e.schedule_id == Some(tuesday.id), in_tuesday);
    }
    let first_b = entries.iter().find(|e| e.title == "Beta").unwrap();
    let last_a = entries.iter().rfind(|e| e.title == "Alfa" && e.starts_at < tuesday_start).unwrap();
    assert_eq!(first_b.starts_at, last_a.ends_at.max(tuesday_start), "the film running at midnight is finished first");

    // The week plan and its warnings.
    let plan = tv::week_plan(pool, channel.id, "2026-11-16".parse().unwrap(), 7).await.unwrap().unwrap();
    let ids: Vec<bool> = plan.days.iter().map(|d| d.schedule_id == Some(tuesday.id)).collect();
    assert_eq!(ids, [false, true, false, false, false, false, false]);
    assert!(matches!(plan.issues[..], [lisek_tv::ScheduleIssue::UncoveredDays { days_of_week: 0b1111101 }]), "{:?}", plan.issues);

    // A day beyond the planned 72 hours is simulated, not stored.
    let saturday: DateTime<Utc> = "2026-11-20T23:00:00Z".parse().unwrap();
    let stored_before = all_items(pool, channel.id).await.len();
    let simulated = tv::preview_between(pool, channel.id, saturday, saturday + Duration::hours(24)).await.unwrap().unwrap();
    assert!(simulated.len() > 20 && simulated.iter().all(|e| e.title == "Alfa"));
    assert_eq!(all_items(pool, channel.id).await.len(), stored_before, "a preview saves nothing");

    // Copy one schedule to another channel, and all schedules.
    let other = tv::create_channel(pool, &channel_input("7", "Siódemka")).await.unwrap();
    let copy = tv::duplicate_schedule(pool, tuesday.id, other.id, "Wtorek (kopia)").await.unwrap().unwrap();
    assert_eq!((copy.channel_id, copy.days_of_week, copy.slot_count, copy.is_default), (other.id, 1 << 1, 1, false));
    let same = tv::duplicate_schedule(pool, tuesday.id, channel.id, "Wtorek 2").await.unwrap().unwrap();
    assert_eq!(same.channel_id, channel.id);
    assert!(tv::copy_schedule(pool, channel.id, other.id).await.unwrap());
    let copied = tv::list_schedules(pool, other.id).await.unwrap();
    assert_eq!(copied.iter().map(|s| (s.name.as_str(), s.slot_count)).collect::<Vec<_>>(), [("Domyślna", 1), ("Wtorek", 1), ("Wtorek 2", 1)]);

    // Edits raise the version so the builder replans.
    let version = tv::get_channel(pool, channel.id).await.unwrap().unwrap().schedule_version;
    let mut input = schedule_input("Wtorek i czwartek", (1 << 1) | (1 << 3));
    input.priority = 5;
    let updated = tv::update_schedule(pool, tuesday.id, &input).await.unwrap().unwrap();
    assert_eq!(updated.days_of_week, 0b1010);
    assert!(tv::get_channel(pool, channel.id).await.unwrap().unwrap().schedule_version > version);
    // The default stays the always-on fallback whatever is sent.
    let mut off = schedule_input("Zapas", 1);
    off.enabled = false;
    let default = tv::update_schedule(pool, schedules[0].id, &off).await.unwrap().unwrap();
    assert!(default.enabled && default.days_of_week == 127 && default.name == "Zapas");
    assert!(matches!(tv::delete_schedule(pool, same.id).await.unwrap(), tv::DeleteSchedule::Deleted));
    db.drop().await;
}

#[tokio::test]
async fn filters_ads_breaks_and_cards_come_from_the_database() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    let comedy = movie(pool, lib, "Kiler", 40.0).await;
    let drama = movie(pool, lib, "Dekalog", 40.0).await;
    sqlx::query("UPDATE media_items SET metadata = metadata || '{\"year\": 1997, \"provider_data\": {\"genres\": [\"Komedia\"], \"rating\": 7.5}}' WHERE id = $1")
        .bind(comedy)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE media_items SET metadata = metadata || '{\"year\": 1989, \"provider_data\": {\"genres\": [\"Dramat\"], \"rating\": 8.9}}' WHERE id = $1")
        .bind(drama)
        .execute(pool)
        .await
        .unwrap();
    // Chapters of the comedy: breaks there.
    sqlx::query("INSERT INTO media_chapters (media_item_id, chapter_index, start_seconds) VALUES ($1, 0, 0), ($1, 1, 900), ($1, 2, 1800)")
        .bind(comedy)
        .execute(pool)
        .await
        .unwrap();

    // A saved filter: comedies of the nineties (case does not matter).
    let filter = tv::save_filter(
        pool,
        &tv::TvFilter {
            id: Uuid::nil(),
            name: "Komedie 90.".into(),
            library_ids: vec![],
            item_types: vec!["movie".into()],
            genres: vec!["komedia".into()],
            tags: vec![],
            year_from: Some(1990),
            year_to: Some(1999),
            min_rating: Some(7.0),
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(tv::filter_preview(pool, filter.id).await.unwrap(), (1, vec!["Kiler".to_string()]));
    assert!(tv::search_sources(pool, "komedie", 10).await.unwrap().iter().any(|h| h.kind == "filter"));

    // Ads: a folder of the category "ad", a weighted block preset taking the category.
    let folder = tv::add_folder(pool, "/media/reklamy").await.unwrap().unwrap();
    tv::replace_folder_files(pool, folder.id, &[("/media/reklamy/a.mp4".into(), 30_000, None), ("/media/reklamy/b.mp4".into(), 20_000, None)], &[], None).await.unwrap();
    let files = tv::folder_files(pool, folder.id).await.unwrap();
    let mut heavy = files[0].settings.clone();
    heavy.weight = 9;
    heavy.campaign_time_from = Some("06:00".into());
    let saved = tv::update_filler_file(pool, files[0].id, &heavy).await.unwrap().unwrap();
    assert_eq!((saved.settings.weight, saved.settings.campaign_time_from.as_deref()), (9, Some("06:00")));
    // A rescan keeps the settings.
    tv::replace_folder_files(pool, folder.id, &[("/media/reklamy/a.mp4".into(), 31_000, None), ("/media/reklamy/b.mp4".into(), 20_000, None)], &[], None).await.unwrap();
    assert_eq!(tv::folder_files(pool, folder.id).await.unwrap()[0].settings.weight, 9);
    let block = tv::save_preset(
        pool,
        &FillerPresetRow {
            id: Uuid::nil(),
            name: "Blok 1 min".into(),
            kind: "mid".into(),
            mode: "block".into(),
            count: None,
            duration_seconds: Some(60),
            pad_minutes: None,
            folder_ids: vec![],
            pick: "weighted".into(),
            min_gap: 1,
            categories: vec!["ad".into()],
            file_ids: vec![],
            look: Default::default(),
        },
    )
    .await
    .unwrap()
    .unwrap();

    let channel = tv::create_channel(pool, &channel_input("8", "Ósemka")).await.unwrap();
    let mut s = slot("filter", filter.id, "flood");
    s.mid_filler_id = Some(block.id);
    s.mid_mode = "chapters".into();
    tv::replace_slots(pool, channel.id, &[s]).await.unwrap();
    // A "Coming up" card of 8 s before each programme.
    let mut bumpers = channel.bumpers.clone();
    bumpers.next_up_seconds = 8;
    assert!(tv::set_bumpers(pool, channel.id, &bumpers).await.unwrap());
    let now: DateTime<Utc> = "2026-11-16T10:00:00Z".parse().unwrap();
    tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap().unwrap();
    let entries = tv::items_between(pool, channel.id, now, now + Duration::hours(3)).await.unwrap();
    assert_no_overlap(&all_items(pool, channel.id).await);
    let kinds: Vec<String> = entries.iter().take(6).map(|e| format!("{:?}", e.kind)).collect();
    assert_eq!(kinds[0], "Next", "{kinds:?}");
    assert_eq!(entries[1].title, "Kiler");
    assert!(entries.iter().all(|e| e.title != "Dekalog"), "the filter keeps the drama out");
    let content: Vec<(i32, i32)> = entries.iter().filter(|e| format!("{:?}", e.kind) == "Content").take(3).map(|e| (e.in_ms / 60_000, e.out_ms / 60_000)).collect();
    assert_eq!(content, [(0, 15), (15, 30), (30, 40)], "broken at the chapters");
    let mids: Vec<i32> = entries.iter().filter(|e| format!("{:?}", e.kind) == "Mid").map(|e| e.out_ms).collect();
    assert!(!mids.is_empty() && mids.iter().all(|m| *m == 31_000 || *m == 20_000), "{mids:?}");

    // Where the slot stopped, and starting it over.
    let schedule = tv::default_schedule(pool, channel.id).await.unwrap().unwrap();
    let progress = tv::slot_progress(pool, schedule).await.unwrap().unwrap();
    assert_eq!(progress.len(), 1);
    assert_eq!((progress[0].last_title.as_deref(), progress[0].total), (Some("Kiler"), 1));
    assert!(progress[0].pass > 10, "a one-film flood went round many times");
    tv::reset_slot_progress(pool, progress[0].slot_id).await.unwrap().unwrap();
    let after = tv::slot_progress(pool, schedule).await.unwrap().unwrap();
    assert_eq!((after[0].pass, after[0].last_title.clone()), (0, None));
    assert_eq!(tv::builds_due(pool, now).await.unwrap(), vec![(channel.id, RebuildMode::Refresh)]);
    db.drop().await;
}

#[tokio::test]
async fn a_time_shifted_channel_plays_the_other_one_later() {
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Filmy", "movies").await;
    let a = movie(pool, lib, "Alfa", 50.0).await;
    let b = movie(pool, lib, "Beta", 70.0).await;
    let source = tv::create_channel(pool, &channel_input("1", "Jedynka")).await.unwrap();
    tv::replace_slots(pool, source.id, &[slot("movie", a, "one"), slot("movie", b, "one")]).await.unwrap();
    let plus = tv::create_channel(pool, &channel_input("11", "Jedynka +1")).await.unwrap();
    assert!(tv::set_timeshift(pool, plus.id, Some(source.id), 60).await.unwrap());
    let now: DateTime<Utc> = "2026-11-16T10:00:00Z".parse().unwrap();
    tv::rebuild(pool, source.id, RebuildMode::Reset, now).await.unwrap();
    // Only the source is planned; the copy has no timeline of its own.
    assert!(tv::builds_due(pool, now).await.unwrap().is_empty());
    let skipped = tv::rebuild(pool, plus.id, RebuildMode::Reset, now).await.unwrap().unwrap();
    assert_eq!(skipped.planned, 0);
    let original = tv::item_at(pool, source.id, now + Duration::minutes(10)).await.unwrap().unwrap();
    let later = tv::item_at(pool, plus.id, now + Duration::minutes(70)).await.unwrap().unwrap();
    assert_eq!((later.title.as_str(), later.starts_at), (original.title.as_str(), original.starts_at + Duration::hours(1)));
    let guide = tv::guide(pool, plus.id, now + Duration::hours(1), now + Duration::hours(4)).await.unwrap();
    assert_eq!(guide[0].starts_at, now + Duration::hours(1));
    assert!(tv::item_after(pool, plus.id, now + Duration::minutes(70)).await.unwrap().unwrap().starts_at > now + Duration::minutes(70));
    // Back to a normal channel.
    assert!(tv::set_timeshift(pool, plus.id, None, 60).await.unwrap());
    assert!(tv::item_at(pool, plus.id, now + Duration::minutes(70)).await.unwrap().is_none());
    db.drop().await;
}

/// Faza 49 (SEC-017): an account sees a channel only when it may see all it
/// plays, and when the channel's own settings let it.
#[tokio::test]
async fn channels_follow_the_accounts_restrictions() {
    use lisek_db::access::Restrictions;
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let (family, adults) = (library(pool, "Rodzinne", "movies").await, library(pool, "Dorosłe", "movies").await);
    let fox = movie(pool, family, "Lis", 30.0).await;
    let horror = movie(pool, adults, "Horror", 30.0).await;
    for (id, age) in [(fox, 7), (horror, 18)] {
        sqlx::query("UPDATE media_items SET metadata = metadata || jsonb_build_object('age_rating', $2::int) WHERE id = $1").bind(id).bind(age).execute(pool).await.unwrap();
    }
    let now = Utc::now();
    let mut ids = Vec::new();
    for (n, items) in [vec![fox], vec![horror], vec![fox, horror]].into_iter().enumerate() {
        let channel = tv::create_channel(pool, &channel_input(&(n + 1).to_string(), &format!("K{n}"))).await.unwrap();
        tv::replace_slots(pool, channel.id, &items.iter().map(|i| slot("movie", *i, "one")).collect::<Vec<_>>()).await.unwrap();
        tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap();
        ids.push(channel.id);
    }
    let copy = tv::create_channel(pool, &channel_input("12", "K1 +1")).await.unwrap().id;
    tv::set_timeshift(pool, copy, Some(ids[1]), 60).await.unwrap();
    let empty = tv::create_channel(pool, &channel_input("20", "Pusty")).await.unwrap().id;
    let all = vec![ids[0], ids[1], ids[2], copy, empty];

    let (ola, jan) = (Uuid::new_v4(), Uuid::new_v4());
    let seen = async |user: Uuid, admin: bool, access: &Restrictions| {
        let mut v = tv::visible_channels(pool, user, admin, access, None).await.unwrap();
        v.sort_by_key(|id| all.iter().position(|a| a == id));
        v
    };
    let only_family = Restrictions { libraries: Some(vec![family]), ..Restrictions::NONE };
    let child = Restrictions { max_age_rating: Some(12), ..Restrictions::NONE };
    assert_eq!(seen(ola, false, &Restrictions::NONE).await, all);
    assert_eq!(seen(ola, false, &only_family).await, [ids[0], empty], "the mixed channel and the copy too");
    assert_eq!(seen(ola, false, &child).await, [ids[0], empty]);
    assert!(tv::visible_channels(pool, ola, false, &child, Some(ids[1])).await.unwrap().is_empty());
    assert_eq!(tv::visible_items(pool, &[fox, horror], &child).await.unwrap(), [fox]);

    // The channel's own settings.
    let set = |min_age, users: Option<Vec<Uuid>>| tv::ChannelAccess { allowed_users: users, min_age };
    assert!(tv::set_access(pool, ids[0], &set(Some(16), None)).await.unwrap());
    assert_eq!(seen(ola, false, &child).await, [empty]);
    assert_eq!(seen(ola, false, &Restrictions::NONE).await, all, "without a limit the rating hides nothing");
    tv::set_access(pool, ids[0], &set(None, Some(vec![jan]))).await.unwrap();
    assert!(!seen(ola, false, &Restrictions::NONE).await.contains(&ids[0]));
    assert!(seen(jan, false, &Restrictions::NONE).await.contains(&ids[0]));
    assert!(seen(ola, true, &Restrictions::NONE).await.contains(&ids[0]), "administrators always");
    tv::set_access(pool, ids[1], &set(None, Some(vec![]))).await.unwrap();
    assert!(!seen(jan, false, &Restrictions::NONE).await.contains(&copy), "a copy follows its channel");
    assert_eq!(tv::get_channel(pool, ids[0]).await.unwrap().unwrap().access.allowed_users, Some(vec![jan]));
    sqlx::query("UPDATE tv_channels SET enabled = false WHERE id = $1").bind(ids[2]).execute(pool).await.unwrap();
    assert!(!seen(ola, true, &Restrictions::NONE).await.contains(&ids[2]), "switched off");
    db.drop().await;
}

/// Faza 33, the report: two ident sets with a folder each ("Canal Film",
/// "Canal Seriale", both with the category "station ident"), and a series
/// got the film ident. A set draws only from its own folders now, and the
/// slot's rules pick the set by programme kind; 72 hours of timeline.
#[tokio::test]
async fn film_and_series_idents_never_mix() {
    use lisek_tv::{AppliesTo, FillerPosition, FillerRule};
    let Some(db) = TestDb::create().await else { return };
    let pool = &db.pool;
    let lib = library(pool, "Mix", "movies").await;
    for (i, title) in ["Alfa", "Beta", "Gamma"].into_iter().enumerate() {
        movie(pool, lib, title, 50.0 + i as f64).await;
    }
    for n in 1..=4 {
        episode(pool, lib, "Lisek Show", n, 22.0).await;
    }
    let film_dir = tv::add_folder(pool, "/media/identy/film").await.unwrap().unwrap();
    let series_dir = tv::add_folder(pool, "/media/identy/seriale").await.unwrap().unwrap();
    for (dir, name) in [(&film_dir, "film"), (&series_dir, "seriale")] {
        sqlx::query("UPDATE tv_filler_folders SET category = 'ident' WHERE id = $1").bind(dir.id).execute(pool).await.unwrap();
        let files: Vec<(String, i32, Option<String>)> = (1..=3).map(|i| (format!("/media/identy/{name}/{name}{i}.mp4"), 4_000 + i * 100, None)).collect();
        tv::replace_folder_files(pool, dir.id, &files, &[], None).await.unwrap();
    }
    let set = |name: &str, folder: Uuid, kind: &str, color: &str| FillerPresetRow {
        id: Uuid::nil(),
        name: name.into(),
        kind: "pre".into(),
        mode: "count".into(),
        count: Some(1),
        duration_seconds: None,
        pad_minutes: None,
        folder_ids: vec![folder],
        pick: "shuffle".into(),
        min_gap: 1,
        categories: vec!["ident".into()],
        file_ids: vec![],
        look: tv::PresetLook { color: Some(color.into()), content_kind: kind.into(), ..Default::default() },
    };
    let film_set = tv::save_preset(pool, &set("Canal Film", film_dir.id, "movie", "#2563eb")).await.unwrap().unwrap();
    let series_set = tv::save_preset(pool, &set("Canal Seriale", series_dir.id, "episode", "#dc2626")).await.unwrap().unwrap();
    assert_eq!(film_set.look.color.as_deref(), Some("#2563eb"));

    // 1. The pool: a slot with only the film set plays only the film folder.
    let channel = tv::create_channel(pool, &channel_input("33", "Canal")).await.unwrap();
    let mut s = slot("library", lib, "flood");
    s.play_order = "shuffle".into();
    s.pre_filler_id = Some(film_set.id);
    tv::replace_slots(pool, channel.id, &[s.clone()]).await.unwrap();
    let now: DateTime<Utc> = "2026-11-16T00:00:00Z".parse().unwrap();
    tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap();
    let entries = tv::items_between(pool, channel.id, now, now + Duration::hours(72)).await.unwrap();
    let pres: Vec<&tv::PlayoutEntry> = entries.iter().filter(|e| e.kind.as_db() == "pre").collect();
    assert!(pres.len() > 20);
    assert!(pres.iter().all(|e| e.path.as_deref().unwrap().starts_with("/media/identy/film/")), "a set draws only from its folder");

    // 2. Rules by kind: films get the film set, episodes the series set.
    let rule = |n: u128, applies_to, preset: Uuid| FillerRule {
        id: Uuid::from_u128(n),
        position: FillerPosition::Pre,
        applies_to,
        preset: Some(preset),
        every: 1,
        chance: 100,
        from: None,
        to: None,
        days: 127,
    };
    // A channel of its own: a rebuild keeps what plays at `now` (and its ident).
    let channel = tv::create_channel(pool, &channel_input("34", "Canal 2")).await.unwrap();
    s.pre_filler_id = None;
    s.filler_rules = vec![rule(1, AppliesTo::Movie, film_set.id), rule(2, AppliesTo::Episode, series_set.id)];
    tv::replace_slots(pool, channel.id, &[s]).await.unwrap();
    assert_eq!(tv::list_slots(pool, channel.id).await.unwrap()[0].slot.filler_rules.len(), 2, "the rules are stored");
    tv::rebuild(pool, channel.id, RebuildMode::Reset, now).await.unwrap();
    let entries = tv::items_between(pool, channel.id, now, now + Duration::hours(72)).await.unwrap();
    let (mut films, mut episodes) = (0, 0);
    for (i, e) in entries.iter().enumerate() {
        if e.kind.as_db() != "pre" {
            continue;
        }
        let next = entries[i + 1..].iter().find(|x| x.kind.as_db() == "content").unwrap();
        let next_is_episode = next.title == "Lisek Show";
        let path = e.path.as_deref().unwrap();
        if next_is_episode {
            episodes += 1;
            assert!(path.starts_with("/media/identy/seriale/"), "a series got {path}");
            assert_eq!(e.preset_id, Some(series_set.id));
        } else {
            films += 1;
            assert!(path.starts_with("/media/identy/film/"), "a film got {path}");
            assert_eq!(e.preset_id, Some(film_set.id));
        }
    }
    assert!(films > 10 && episodes > 10, "{films} {episodes}");
    db.drop().await;
}
