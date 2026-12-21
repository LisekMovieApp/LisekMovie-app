//! Faza 46 (P4): checking that files are still there. Only `stat` (never a
//! read), off the async runtime, in chunks; the scheduled check pauses
//! between chunks so a NAS is not hammered.
//!
//! When: after every scan of a library, on a schedule (off / hourly / daily),
//! from the "Sprawdź pliki" button (a library, a series, an item, all), and
//! when playback finds no file.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::missing::{self, Level, Reason, Seen, State, Thresholds, Verdict};
use super::paths;
use lisek_db::files::{FileSettings, FileStateUpdate};

#[derive(Debug, Clone)]
pub enum Target {
    All,
    Library(Uuid),
    Items(Vec<Uuid>),
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct CheckProgress {
    pub running: bool,
    pub total: usize,
    pub done: usize,
    /// Items that are missing after this check.
    pub missing: usize,
    /// Folders found unavailable.
    pub unavailable: usize,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub cancelled: bool,
}

static PROGRESS: LazyLock<Mutex<CheckProgress>> = LazyLock::new(Default::default);
static CANCEL: AtomicBool = AtomicBool::new(false);

pub fn progress() -> CheckProgress {
    PROGRESS.lock().map(|p| p.clone()).unwrap_or_default()
}

pub fn running() -> bool {
    progress().running
}

pub fn cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}

fn update(f: impl FnOnce(&mut CheckProgress)) {
    if let Ok(mut p) = PROGRESS.lock() {
        f(&mut p);
    }
}

/// Starts a check in the background; `false` when one is running.
pub fn start(state: crate::state::SharedState, target: Target, gentle: bool) -> bool {
    {
        let Ok(mut p) = PROGRESS.lock() else { return false };
        if p.running {
            return false;
        }
        *p = CheckProgress { running: true, started_at: Some(Utc::now()), ..CheckProgress::default() };
    }
    CANCEL.store(false, Ordering::Relaxed);
    tokio::spawn(async move {
        let result = run(&state, target, gentle).await;
        if let Err(error) = result {
            tracing::warn!(%error, "file check failed");
        }
        update(|p| {
            p.running = false;
            p.finished_at = Some(Utc::now());
            p.cancelled = CANCEL.load(Ordering::Relaxed);
        });
    });
    true
}

async fn run(state: &crate::state::SharedState, target: Target, gentle: bool) -> Result<(), lisek_db::DbError> {
    let Some(pool) = state.pool() else { return Ok(()) };
    let settings = super::settings(&pool).await;
    let libraries = lisek_db::files::video_libraries(&pool).await?;
    let (only, library): (Option<HashSet<Uuid>>, Option<Uuid>) = match &target {
        Target::All => (None, None),
        Target::Library(id) => (None, Some(*id)),
        Target::Items(ids) => {
            let rows = lisek_db::files::items_by_ids(&pool, ids).await?;
            let lib = rows.first().map(|r| r.library_id);
            (Some(ids.iter().copied().collect()), lib)
        }
    };
    for (id, name, roots) in libraries {
        if library.is_some_and(|l| l != id) {
            continue;
        }
        if CANCEL.load(Ordering::Relaxed) {
            break;
        }
        check_library(&pool, id, &name, &roots, only.as_ref(), &settings, Utc::now(), gentle).await?;
    }
    Ok(())
}

/// What one `stat` says.
fn look(path: &str) -> Seen {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => Seen::Present,
        Ok(_) => Seen::Absent(Reason::NotFound),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Seen::Absent(Reason::NoAccess),
        Err(_) => Seen::Absent(Reason::NotFound),
    }
}

fn root_readable(root: &str) -> bool {
    std::fs::read_dir(root).is_ok()
}

/// Checks a library's items (or `only` some of them) and stores what changed.
#[allow(clippy::too_many_arguments)]
pub async fn check_library(
    pool: &lisek_db::PgPool,
    library_id: Uuid,
    library_name: &str,
    roots: &[String],
    only: Option<&HashSet<Uuid>>,
    settings: &FileSettings,
    now: DateTime<Utc>,
    gentle: bool,
) -> Result<usize, lisek_db::DbError> {
    let stored: Vec<_> = lisek_db::files::stored_states(pool, library_id).await?.into_iter().filter(|s| only.is_none_or(|o| o.contains(&s.id))).collect();
    let root_paths: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
    update(|p| p.total += stored.len());
    // Root readability, then every file, off the runtime.
    let roots_owned = roots.to_vec();
    let readable: Vec<bool> = tokio::task::spawn_blocking(move || roots_owned.iter().map(|r| root_readable(r)).collect()).await.unwrap_or_default();
    let mut seen: Vec<(usize, Option<usize>, Seen)> = Vec::with_capacity(stored.len());
    for (chunk_index, chunk) in stored.chunks(200).enumerate() {
        if CANCEL.load(Ordering::Relaxed) {
            return Ok(0);
        }
        let paths_chunk: Vec<String> = chunk.iter().map(|s| s.file_path.clone()).collect();
        let looks: Vec<Seen> = tokio::task::spawn_blocking(move || paths_chunk.iter().map(|p| look(p)).collect()).await.unwrap_or_default();
        for (k, s) in chunk.iter().enumerate() {
            let root = paths::check_lexical(std::path::Path::new(&s.file_path), &root_paths, paths::CASE_INSENSITIVE).ok();
            seen.push((chunk_index * 200 + k, root, looks.get(k).copied().unwrap_or(Seen::Present)));
        }
        update(|p| p.done += chunk.len());
        if gentle {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let thresholds = Thresholds { mass_percent: settings.mass_percent, mass_min: settings.mass_min as usize };
    let mut verdicts: Vec<Verdict> = Vec::with_capacity(roots.len());
    for (r, root) in roots.iter().enumerate() {
        let total = seen.iter().filter(|(_, root_i, _)| *root_i == Some(r)).count();
        let absent = seen.iter().filter(|(_, root_i, s)| *root_i == Some(r) && matches!(s, Seen::Absent(_))).count();
        let ok = readable.get(r).copied().unwrap_or(false);
        // A partial check (a few items) judges only what it saw, but an
        // unreadable folder is always "unavailable".
        let v = if only.is_some() && ok { Verdict::Apply } else { missing::verdict(ok, total, absent, thresholds) };
        match v {
            Verdict::Apply => {
                if ok {
                    super::clear_alert(root);
                }
            }
            Verdict::FolderUnavailable | Verdict::MassMissing => {
                super::raise_alert(super::StorageAlert {
                    library_id,
                    library_name: library_name.to_owned(),
                    root: root.clone(),
                    kind: if v == Verdict::FolderUnavailable { "folder_unavailable" } else { "mass_missing" }.into(),
                    absent,
                    total,
                    since: now,
                    checked_at: now,
                });
                update(|p| p.unavailable += 1);
            }
        }
        verdicts.push(v);
    }
    let gap = chrono::Duration::minutes(i64::from(settings.missing_gap_minutes));
    let mut updates = Vec::new();
    let mut missing_now = 0;
    for (index, root, look) in seen {
        let Some(r) = root else { continue };
        if verdicts.get(r) != Some(&Verdict::Apply) {
            continue;
        }
        let s = &stored[index];
        let prev = State {
            level: Level::from_db(s.file_state.as_deref()),
            since: s.missing_since,
            checked: s.missing_checked_at,
            reason: None,
        };
        let next = missing::next(prev, look, now, gap);
        if next.level == Level::Missing {
            missing_now += 1;
        }
        if next.level != prev.level || next.since != prev.since || (next.level != Level::Present && next.checked != prev.checked) {
            if prev.level == Level::Missing && next.level == Level::Present {
                tracing::info!(item = %s.id, path = %s.file_path, "file is back: no longer missing");
            }
            if prev.level != Level::Missing && next.level == Level::Missing {
                tracing::warn!(item = %s.id, path = %s.file_path, reason = ?next.reason.map(Reason::as_str), "file missing");
            }
            updates.push(FileStateUpdate { id: s.id, state: next.level.db(), since: next.since, checked: next.checked, reason: next.reason.map(Reason::as_str) });
        }
    }
    lisek_db::files::apply_file_states(pool, &updates).await?;
    update(|p| p.missing += missing_now);
    Ok(missing_now)
}

/// After a scan: check the library's known files (not gentle: the disk is busy anyway).
pub async fn after_scan(pool: &lisek_db::PgPool, library_id: Uuid) {
    let settings = super::settings(pool).await;
    let Ok(libraries) = lisek_db::files::video_libraries(pool).await else { return };
    if let Some((id, name, roots)) = libraries.into_iter().find(|l| l.0 == library_id)
        && let Err(error) = check_library(pool, id, &name, &roots, None, &settings, Utc::now(), false).await
    {
        tracing::warn!(%error, %library_id, "file check after the scan failed");
    }
}

/// Playback found no file: check that one item (it may become suspect, then missing).
pub fn observe_item(state: &crate::state::SharedState, item_id: Uuid) {
    let Some(pool) = state.pool() else { return };
    tokio::spawn(async move {
        let settings = super::settings(&pool).await;
        let Ok(rows) = lisek_db::files::items_by_ids(&pool, &[item_id]).await else { return };
        let Some(row) = rows.first() else { return };
        let Ok(libraries) = lisek_db::files::video_libraries(&pool).await else { return };
        if let Some((id, name, roots)) = libraries.into_iter().find(|l| l.0 == row.library_id) {
            let only: HashSet<Uuid> = [item_id].into();
            let _ = check_library(&pool, id, &name, &roots, Some(&only), &settings, Utc::now(), false).await;
        }
    });
}
