//! Faza 46 (P3): re-uploads ("mam lepszą wersję pliku").
//!
//! An administrator removes an item with "Re-upload": Lisek writes an
//! expectation (the old file's identity and snapshot, the users' data) for
//! `reupload_days` (7 by default, counted from the click). A scan that finds a
//! file for it **and the file is really different** (another size or
//! fingerprint) fulfils it: the new item gets "Zreuploadowano" (with "before
//! -> after") and the users' data. The old file coming back unchanged (removed
//! only from Lisek, never replaced) is **not** a re-upload: the expectation
//! keeps waiting.
//!
//! Matching is a pure function, in this order:
//! 1. the same path (a file replaced over FTP in the same place);
//! 2. the same external ids (TMDB, TVDB, IMDb, ...) once metadata is known;
//! 3. the same normalised title and year (and season/episode).

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// What Lisek remembers about the old file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Snapshot {
    pub size: Option<i64>,
    pub modified: Option<DateTime<Utc>>,
    pub fingerprint: Option<String>,
    pub duration: Option<f64>,
    pub height: Option<i32>,
    pub video_codec: Option<String>,
    pub bitrate_kbps: Option<i32>,
}

/// An expectation as matching sees it.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub item_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub external_ids: BTreeMap<String, String>,
    pub old_path: String,
}

/// A file found by a scan.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub item_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub external_ids: BTreeMap<String, String>,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    Path,
    Ids,
    Title,
}

/// Lower case, letters and digits only, words joined by one space
/// ("Lis i Pies: Powrót!" -> "lis i pies powrót").
pub fn normalize(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn same_place(w: &Wanted, f: &Found) -> bool {
    w.season == f.season && w.episode == f.episode
}

/// How (if at all) a found file is the one an expectation waits for.
pub fn identify(w: &Wanted, f: &Found) -> Option<How> {
    if w.item_type != f.item_type {
        return None;
    }
    if !w.old_path.is_empty() && w.old_path == f.path {
        return Some(How::Path);
    }
    let shared = w.external_ids.iter().any(|(k, v)| !v.is_empty() && f.external_ids.get(k).is_some_and(|x| x == v));
    if shared && same_place(w, f) {
        return Some(How::Ids);
    }
    let title_ok = !w.title.is_empty() && normalize(&w.title) == normalize(&f.title);
    let year_ok = w.year.is_none() || f.year.is_none() || w.year == f.year;
    if title_ok && year_ok && same_place(w, f) {
        return Some(How::Title);
    }
    None
}

/// The best expectation for a found file (path before ids before title);
/// the first one created wins a tie. (A scan picks, per expectation, the
/// best file with the same order: `after_scan`.)
#[cfg(test)]
pub fn best(wanted: &[Wanted], f: &Found) -> Option<(usize, How)> {
    wanted.iter().enumerate().filter_map(|(i, w)| identify(w, f).map(|h| (i, h))).min_by_key(|(i, h)| (*h, *i))
}

/// The new file differs from the old one. With fingerprints: they differ.
/// Without: the size differs. Nothing to compare: different (a new item
/// whose old file is unknown cannot be "the same old file").
pub fn is_new_file(old: &Snapshot, size: Option<i64>, fingerprint: Option<&str>) -> bool {
    match (old.fingerprint.as_deref(), fingerprint) {
        (Some(a), Some(b)) => a != b,
        _ => match (old.size, size) {
            (Some(a), Some(b)) => a != b,
            _ => true,
        },
    }
}

/// The end of the window, counted exactly from the click.
pub fn expires(now: DateTime<Utc>, days: u32) -> DateTime<Utc> {
    now + Duration::days(i64::from(days.clamp(1, 30)))
}

/// The position to give back: the same when the new length is within 2% of
/// the old one, else from the start ("watched" stays either way).
pub fn restore_position(position: f64, old_duration: f64, new_duration: Option<f64>) -> f64 {
    match new_duration {
        Some(new) if old_duration > 0.0 && new > 0.0 && ((new - old_duration).abs() / old_duration) < 0.02 => position.min(new),
        _ => 0.0,
    }
}

/// "Before -> after" for the chip (resolution, size, codec, length).
pub fn change(before: &Snapshot, after: &Snapshot) -> serde_json::Value {
    serde_json::json!({ "before": before, "after": after })
}

/// size + hash of the first and last 64 KiB: cheap, and different for a new
/// encode of the same film (even one with the same size).
pub fn fingerprint(path: &Path) -> std::io::Result<String> {
    const PART: u64 = 64 * 1024;
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; PART as usize];
    let n = read_up_to(&mut file, &mut buf)?;
    hasher.update(&buf[..n]);
    if size > 2 * PART {
        file.seek(SeekFrom::Start(size - PART))?;
        let n = read_up_to(&mut file, &mut buf)?;
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let hex: String = digest.iter().take(12).map(|b| format!("{b:02x}")).collect();
    Ok(format!("{size}:{hex}"))
}

fn read_up_to(file: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut done = 0;
    while done < buf.len() {
        let n = file.read(&mut buf[done..])?;
        if n == 0 {
            break;
        }
        done += n;
    }
    Ok(done)
}

// ---- After a scan -------------------------------------------------------------------------------

fn wanted_of(e: &lisek_db::files::Expectation) -> Wanted {
    Wanted {
        item_type: e.item_type.clone(),
        title: e.title.clone(),
        year: e.year,
        season: e.season_number,
        episode: e.episode_number,
        external_ids: serde_json::from_value(e.external_ids.clone()).unwrap_or_default(),
        old_path: e.old_path.clone(),
    }
}

fn found_of(i: &lisek_db::files::ItemRow) -> Found {
    Found {
        item_type: i.item_type.clone(),
        title: i.series_title.clone().unwrap_or_else(|| i.title.clone()),
        year: i.year,
        season: i.season_number,
        episode: i.episode_number,
        external_ids: i.provider_data.as_ref().map(lisek_db::identity::ids_of).unwrap_or_default(),
        path: i.file_path.clone(),
    }
}

fn snapshot_of(i: &lisek_db::files::ItemRow, fingerprint: Option<String>) -> Snapshot {
    Snapshot {
        size: i.file_size,
        modified: i.file_modified_at,
        fingerprint,
        duration: i.duration_seconds,
        height: i.height,
        video_codec: i.video_codec.clone(),
        bitrate_kbps: i.bitrate_kbps,
    }
}

/// The scan of a library is over (metadata and probes too): fulfil what
/// waits for a re-upload. `changed` are items whose file was replaced in
/// place (same path, another size or time). Returns how many were fulfilled.
pub async fn after_scan(pool: &lisek_db::PgPool, library_id: uuid::Uuid, changed: &[uuid::Uuid], now: DateTime<Utc>) -> usize {
    // A window that ended is over before matching (never fulfilled late).
    let _ = lisek_db::files::expire(pool, now).await;
    let Ok(waiting) = lisek_db::files::waiting(pool, library_id).await else { return 0 };
    if waiting.is_empty() {
        return 0;
    }
    let Ok(items) = lisek_db::files::library_items(pool, library_id).await else { return 0 };
    let oldest = waiting.iter().map(|w| w.created_at).min().unwrap_or(now);
    // Only files that came after the click (or were replaced in place).
    let eligible: Vec<&lisek_db::files::ItemRow> = items.iter().filter(|i| i.created_at >= oldest || changed.contains(&i.id)).collect();
    let found: Vec<Found> = eligible.iter().map(|i| found_of(i)).collect();
    let mut used: std::collections::HashSet<uuid::Uuid> = Default::default();
    let mut fulfilled = 0;
    for w in &waiting {
        let wanted = wanted_of(w);
        // The best candidate for this expectation, created after it.
        let Some((k, how)) = found
            .iter()
            .enumerate()
            .filter(|(k, _)| !used.contains(&eligible[*k].id) && (eligible[*k].created_at >= w.created_at || changed.contains(&eligible[*k].id)))
            .filter_map(|(k, f)| identify(&wanted, f).map(|h| (k, h)))
            .min_by_key(|(k, h)| (*h, *k))
        else {
            continue;
        };
        let item = eligible[k];
        let path = std::path::PathBuf::from(&item.file_path);
        let print = tokio::task::spawn_blocking(move || fingerprint(&path).ok()).await.ok().flatten();
        let old: Snapshot = serde_json::from_value(w.snapshot.clone()).unwrap_or_default();
        if !is_new_file(&old, item.file_size, print.as_deref()) {
            // The old file came back unchanged: not a re-upload, keep waiting.
            continue;
        }
        let data = lisek_db::files::expectation_user_data(pool, w.id).await.unwrap_or_default();
        let old_duration = old.duration.unwrap_or(0.0);
        let states: Vec<lisek_db::files::UserState> = data
            .states
            .iter()
            .map(|s| {
                let length = if s.duration_seconds > 0.0 { s.duration_seconds } else { old_duration };
                lisek_db::files::UserState {
                    position_seconds: restore_position(s.position_seconds, length, item.duration_seconds),
                    duration_seconds: item.duration_seconds.unwrap_or(0.0),
                    ..s.clone()
                }
            })
            .collect();
        let after = snapshot_of(item, print.clone());
        let ok = lisek_db::files::fulfil(
            pool,
            &lisek_db::files::Fulfil { expectation: w.id, item_id: item.id, change: change(&old, &after), states: &states, collections: &data.collections, playlists: &data.playlists, now },
        )
        .await
        .unwrap_or(false);
        if ok {
            used.insert(item.id);
            fulfilled += 1;
            if let Some(p) = &print {
                let _ = lisek_db::files::set_fingerprint(pool, item.id, p).await;
            }
            tracing::info!(item = %item.id, title = %w.title, how = ?how, "re-upload fulfilled");
            let _ = lisek_db::dashboard::audit(
                pool,
                None,
                "Lisek",
                "reupload_fulfilled",
                Some(&w.title),
                &serde_json::json!({"item": item.id, "match": format!("{how:?}").to_lowercase(), "before": old, "after": after}),
                Some("ok"),
            )
            .await;
        }
    }
    fulfilled
}

/// Waiting re-uploads whose old file is still in Lisek unchanged
/// ("stary plik nadal na dysku, czekam na nowy").
pub async fn old_file_still_there(pool: &lisek_db::PgPool, expectations: &[lisek_db::files::Expectation]) -> std::collections::HashSet<uuid::Uuid> {
    let mut out = std::collections::HashSet::new();
    let mut by_library: std::collections::HashMap<uuid::Uuid, Vec<lisek_db::files::ItemRow>> = Default::default();
    for e in expectations.iter().filter(|e| e.status == "waiting") {
        if let std::collections::hash_map::Entry::Vacant(slot) = by_library.entry(e.library_id) {
            slot.insert(lisek_db::files::library_items(pool, e.library_id).await.unwrap_or_default());
        }
        let old: Snapshot = serde_json::from_value(e.snapshot.clone()).unwrap_or_default();
        if let Some(item) = by_library.get(&e.library_id).and_then(|items| items.iter().find(|i| i.file_path == e.old_path))
            && !is_new_file(&old, item.file_size, item.file_fingerprint.as_deref())
        {
            out.insert(e.id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted() -> Wanted {
        Wanted {
            item_type: "movie".into(),
            title: "Lis i Pies".into(),
            year: Some(1981),
            external_ids: [("tmdb".to_string(), "10948".to_string())].into(),
            old_path: "/lib/Lis i Pies (1981)/Lis.avi".into(),
            ..Wanted::default()
        }
    }

    #[test]
    fn matching_order() {
        let w = wanted();
        let same_path = Found { item_type: "movie".into(), title: "Zupełnie inny".into(), path: w.old_path.clone(), ..Found::default() };
        assert_eq!(identify(&w, &same_path), Some(How::Path));
        let ids = Found { item_type: "movie".into(), title: "The Fox and the Hound".into(), year: Some(1981), external_ids: [("tmdb".to_string(), "10948".to_string())].into(), path: "/lib/x/new.mkv".into(), ..Found::default() };
        assert_eq!(identify(&w, &ids), Some(How::Ids));
        let title = Found { item_type: "movie".into(), title: "LIS I PIES!".into(), year: Some(1981), path: "/lib/x/dvd.mkv".into(), ..Found::default() };
        assert_eq!(identify(&w, &title), Some(How::Title));
        let other_year = Found { year: Some(2006), ..title.clone() };
        assert_eq!(identify(&w, &other_year), None);
        let episode = Found { item_type: "episode".into(), ..same_path.clone() };
        assert_eq!(identify(&w, &episode), None, "another kind");
        assert_eq!(normalize("Lis i Pies: Powrót!"), "lis i pies powrót");
    }

    #[test]
    fn episodes_need_the_same_season_and_episode() {
        let w = Wanted { item_type: "episode".into(), title: "Ranczo".into(), season: Some(1), episode: Some(2), old_path: "/s/Ranczo/S01/e02.avi".into(), ..Wanted::default() };
        let e2 = Found { item_type: "episode".into(), title: "Ranczo".into(), season: Some(1), episode: Some(2), path: "/s/Ranczo/S01/e02.mkv".into(), ..Found::default() };
        let e3 = Found { episode: Some(3), path: "/s/Ranczo/S01/e03.mkv".into(), ..e2.clone() };
        assert_eq!(identify(&w, &e2), Some(How::Title));
        assert_eq!(identify(&w, &e3), None);
        let list = vec![w.clone(), Wanted { episode: Some(3), old_path: "/s/Ranczo/S01/e03.avi".into(), ..w.clone() }];
        assert_eq!(best(&list, &e3), Some((1, How::Title)));
        // The same path wins over an earlier title match.
        let by_path = Found { path: "/s/Ranczo/S01/e03.avi".into(), ..e3.clone() };
        assert_eq!(best(&list, &by_path), Some((1, How::Path)));
    }

    #[test]
    fn the_old_file_back_is_not_a_reupload() {
        let old = Snapshot { size: Some(700), fingerprint: Some("700:abc".into()), ..Snapshot::default() };
        assert!(!is_new_file(&old, Some(700), Some("700:abc")), "the same file");
        assert!(is_new_file(&old, Some(700), Some("700:def")), "same size, other content");
        assert!(is_new_file(&old, Some(4000), Some("4000:abc")));
        let no_print = Snapshot { size: Some(700), ..Snapshot::default() };
        assert!(!is_new_file(&no_print, Some(700), None));
        assert!(is_new_file(&no_print, Some(701), None));
        assert!(is_new_file(&Snapshot::default(), None, None));
    }

    #[test]
    fn the_window_and_positions() {
        let now = DateTime::parse_from_rfc3339("2026-12-21T10:00:00Z").unwrap().with_timezone(&Utc);
        assert_eq!(expires(now, 7), now + Duration::days(7));
        assert_eq!(expires(now, 0), now + Duration::days(1), "at least a day");
        assert_eq!(expires(now, 90), now + Duration::days(30), "at most 30");
        assert_eq!(restore_position(600.0, 6000.0, Some(6050.0)), 600.0, "within 2%");
        assert_eq!(restore_position(600.0, 6000.0, Some(5400.0)), 0.0, "another cut");
        assert_eq!(restore_position(600.0, 6000.0, None), 0.0);
        assert_eq!(restore_position(600.0, 0.0, Some(6000.0)), 0.0);
    }

    #[test]
    fn fingerprints() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.mkv");
        let b = tmp.path().join("b.mkv");
        std::fs::write(&a, vec![1u8; 300_000]).unwrap();
        let mut other = vec![1u8; 300_000];
        other[299_000] = 2;
        std::fs::write(&b, &other).unwrap();
        let (fa, fb) = (fingerprint(&a).unwrap(), fingerprint(&b).unwrap());
        assert!(fa.starts_with("300000:") && fa != fb, "the end of the file counts");
        assert_eq!(fingerprint(&a).unwrap(), fa);
        std::fs::write(&a, b"small").unwrap();
        assert!(fingerprint(&a).unwrap().starts_with("5:"));
    }
}
