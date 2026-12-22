//! Faza 46 (P2): carrying out a removal.
//!
//! 1. One operation per library at a time (`lock_library`); not during a scan
//!    of that library (the scan waits for us, we refuse to start during one).
//! 2. The plan is built again and must have the id the administrator saw.
//! 3. Snapshots and users' data are taken while the files still exist.
//! 4. People watching: their apps go to the home screen with a note (when
//!    asked); transcodes of the files stop (an open file cannot be deleted on
//!    Windows).
//! 5. Files first, each with its own result. An item whose file could not be
//!    removed stays in Lisek (nothing half-gone); the report says why.
//! 6. The rows of the rest go in one transaction.
//! 7. Then the rest: empty folders, posters and trickplay of the items, TV
//!    channels planned again, the audit log.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::paths;
use super::plan::{self, DiskFact, Plan, PlanRequest, Scope};
use super::reupload::{self, Snapshot};
use crate::state::SharedState;
use lisek_db::files::{ItemRow, NewExpectation, Removal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    PlanStale,
    Busy,
    ScanRunning,
    ConfirmationRequired,
    ReadOnly,
    NothingToRemove,
    AlreadyWaiting,
    Gone,
}

impl Refused {
    pub fn code(self) -> &'static str {
        match self {
            Refused::PlanStale => "plan_stale",
            Refused::Busy => "operation_running",
            Refused::ScanRunning => "scan_running",
            Refused::ConfirmationRequired => "confirmation_required",
            Refused::ReadOnly => "read_only_storage",
            Refused::NothingToRemove => "nothing_to_remove",
            Refused::AlreadyWaiting => "already_waiting",
            Refused::Gone => "items_gone",
        }
    }
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct FileResult {
    pub path: String,
    pub ok: bool,
    /// Why not (`permission_denied`, `file_busy`, `path_escapes_library`, ...).
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[schema(as = RemoveOutcome)]
pub struct Outcome {
    pub removed_items: usize,
    /// Items kept because their file could not be removed.
    pub kept_items: Vec<Uuid>,
    pub files: Vec<FileResult>,
    pub files_removed: usize,
    pub bytes_removed: u64,
    pub folders_removed: Vec<String>,
    /// Where the page should go: `library` (its id) or `series` (the series card's item id).
    pub redirect_kind: String,
    pub redirect_id: Option<Uuid>,
    /// The re-upload group (re-upload modes).
    pub reupload_group: Option<Uuid>,
    pub sessions_ended: usize,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ExecuteRequest {
    pub plan: PlanRequest,
    pub plan_id: String,
    /// Typed confirmation (`USUŃ` or the title) when the plan asks for it.
    #[serde(default)]
    pub confirm: Option<String>,
    /// Send the people watching to the home screen with a note.
    #[serde(default)]
    pub end_sessions: bool,
}

/// What the disk says about a path (blocking: call off the runtime).
pub fn disk_fact(path: &Path, roots: &[PathBuf]) -> DiskFact {
    DiskFact {
        check: paths::check_on_disk(path, roots).map(|d| d.size),
        dir_writable: path.parent().is_some_and(paths::dir_writable),
    }
}

/// Builds the plan for a request (reads the database and the disk).
pub async fn build_plan(pool: &lisek_db::PgPool, request: &PlanRequest) -> Result<Plan, lisek_db::DbError> {
    let scope = match request.scope {
        Scope::Item => "item",
        Scope::Season => "season",
        Scope::Series => "series",
    };
    let mut items = lisek_db::files::items_for(pool, request.item_id, scope, request.season).await?;
    // A series card's id is an episode's; `item` on a series page means the series.
    items.retain(|i| i.item_type == "movie" || i.item_type == "episode");
    let library_id = items.first().map(|i| i.library_id);
    let roots: Vec<PathBuf> = match library_id {
        Some(id) => lisek_db::files::library_roots(pool, id).await?.into_iter().map(PathBuf::from).collect(),
        None => Vec::new(),
    };
    let ids: Vec<Uuid> = items.iter().filter(|i| !request.skip_items.contains(&i.id)).map(|i| i.id).collect();
    let impact = lisek_db::files::impact(pool, &ids).await?;
    let waiting_group = match library_id {
        Some(lib) => {
            let paths: Vec<String> = items.iter().map(|i| i.file_path.clone()).collect();
            lisek_db::files::waiting_paths(pool, lib, &paths).await?.first().map(|w| w.1)
        }
        None => None,
    };
    let settings = super::settings(pool).await;
    let request = request.clone();
    let plan = tokio::task::spawn_blocking(move || {
        let disk = |p: &Path| disk_fact(p, &roots);
        plan::build(&plan::Inputs {
            request: &request,
            items: &items,
            roots: &roots,
            impact,
            disk: &disk,
            listing: &paths::read_entries,
            waiting_group,
            reupload_days: settings.reupload_days,
        })
    })
    .await
    .map_err(|e| lisek_db::DbError::Other(e.to_string()))?;
    Ok(plan)
}

/// The old file, as the re-upload will compare it.
fn snapshot(item: &ItemRow) -> Snapshot {
    let path = PathBuf::from(&item.file_path);
    let fingerprint = item.file_fingerprint.clone().or_else(|| reupload::fingerprint(&path).ok());
    Snapshot {
        size: item.file_size,
        modified: item.file_modified_at,
        fingerprint,
        duration: item.duration_seconds,
        height: item.height,
        video_codec: item.video_codec.clone(),
        bitrate_kbps: item.bitrate_kbps,
    }
}

fn io_code(e: &std::io::Error) -> &'static str {
    match e.kind() {
        std::io::ErrorKind::NotFound => "file_not_found",
        std::io::ErrorKind::PermissionDenied => "permission_denied",
        std::io::ErrorKind::ReadOnlyFilesystem => "read_only_storage",
        std::io::ErrorKind::ResourceBusy => "file_busy",
        // A folder on the way became a symlink after the check.
        std::io::ErrorKind::NotADirectory => "path_escapes_library",
        _ => "io_error",
    }
}

/// Removes one file after both path checks, from the folder that was
/// checked (blocking).
fn remove_file(path: &Path, roots: &[PathBuf]) -> FileResult {
    let text = path.to_string_lossy().into_owned();
    match paths::check_on_disk(path, roots).and_then(|_| paths::locate(path, roots)) {
        // Already gone: nothing to do, that is fine.
        Err(paths::PathError::NotFound) => FileResult { path: text, ok: true, error: None },
        Err(e) => FileResult { path: text, ok: false, error: Some(e.code().into()) },
        Ok(located) => match located.remove_file() {
            Ok(()) => FileResult { path: text, ok: true, error: None },
            Err(e) => FileResult { path: text, ok: false, error: Some(io_code(&e).into()) },
        },
    }
}

pub struct Actor<'a> {
    pub id: Option<Uuid>,
    pub name: &'a str,
}

/// Carries out a removal planned with `request` (see the module comment).
pub async fn execute(state: &SharedState, pool: &lisek_db::PgPool, req: &ExecuteRequest, actor: Actor<'_>) -> Result<(Outcome, Plan), Refused> {
    let fresh = build_plan(pool, &req.plan).await.map_err(|_| Refused::Gone)?;
    if fresh.items.is_empty() {
        return Err(Refused::NothingToRemove);
    }
    let _lock = super::lock_library(fresh.library_id).ok_or(Refused::Busy)?;
    let scanning = lisek_db::files::scan_running(pool, fresh.library_id).await.unwrap_or(false);
    if scanning {
        return Err(Refused::ScanRunning);
    }
    if fresh.plan_id != req.plan_id {
        return Err(Refused::PlanStale);
    }
    if fresh.typed_confirmation && !plan::confirmed(req.confirm.as_deref(), &fresh.title) {
        return Err(Refused::ConfirmationRequired);
    }
    let mode = req.plan.mode;
    if mode.touches_disk() && !fresh.disk_writable {
        return Err(Refused::ReadOnly);
    }
    if mode.reupload().is_some() && fresh.waiting_group.is_some() {
        return Err(Refused::AlreadyWaiting);
    }
    let ids: Vec<Uuid> = fresh.items.iter().map(|i| i.id).collect();
    let items = lisek_db::files::items_by_ids(pool, &ids).await.map_err(|_| Refused::Gone)?;
    let roots: Vec<PathBuf> = lisek_db::files::library_roots(pool, fresh.library_id).await.unwrap_or_default().into_iter().map(PathBuf::from).collect();

    // Snapshots and users' data while everything is still there.
    let mut expectations = Vec::new();
    if mode.reupload().is_some() {
        for item in &items {
            let snap = {
                let item = item.clone();
                tokio::task::spawn_blocking(move || snapshot(&item)).await.unwrap_or_default()
            };
            let user_data = lisek_db::files::user_data(pool, item.id).await.unwrap_or_default();
            let ids_map: BTreeMap<String, String> = item.provider_data.as_ref().map(lisek_db::identity::ids_of).unwrap_or_default();
            expectations.push(NewExpectation {
                item_id: item.id,
                scope: match (req.plan.scope, item.item_type.as_str(), item.library_type.as_str()) {
                    (Scope::Series, ..) => "series",
                    (Scope::Season, ..) => "season",
                    (_, "episode", _) => "episode",
                    (_, _, "concerts") => "concert",
                    _ => "movie",
                }
                .into(),
                external_ids: ids_map,
                snapshot: serde_json::to_value(snap).unwrap_or_default(),
                user_data,
            });
        }
    }

    // People watching.
    let mut sessions_ended = 0;
    if req.end_sessions {
        let sessions = lisek_db::files::watching_sessions(pool, &ids).await.unwrap_or_default();
        let note = "Ten materiał został usunięty przez administratora.";
        for session in sessions {
            let frame = serde_json::json!({"command": "goto_home", "note": note});
            let delivery = state.remote.send(session, Uuid::new_v4(), &frame, Duration::from_secs(3)).await;
            if matches!(delivery.outcome, crate::remote::Outcome::Ok) {
                sessions_ended += 1;
            }
        }
    }
    for item in &items {
        lisek_playback::session::stop_for_input(Path::new(&item.file_path)).await;
        if let Ok(real) = tokio::fs::canonicalize(&item.file_path).await {
            lisek_playback::session::stop_for_input(&real).await;
        }
    }

    // Statistics first: sessions of these items are rolled up before they go.
    let tz = crate::analytics::timezone(pool).await;
    let _ = lisek_db::analytics::rollup::refresh(pool, &tz).await;

    // Files.
    let mut results: Vec<FileResult> = Vec::new();
    let mut kept: Vec<Uuid> = Vec::new();
    let mut folders_removed = Vec::new();
    if mode.touches_disk() {
        let mains: Vec<(Uuid, PathBuf)> = items.iter().map(|i| (i.id, PathBuf::from(&i.file_path))).collect();
        let companions: Vec<PathBuf> = fresh.companions.iter().filter(|c| c.selected && c.problem.is_none()).map(|c| PathBuf::from(&c.path)).collect();
        let roots_b = roots.clone();
        let (main_results, companion_results) = tokio::task::spawn_blocking(move || {
            let m: Vec<(Uuid, FileResult)> = mains.iter().map(|(id, p)| (*id, remove_file(p, &roots_b))).collect();
            let c: Vec<FileResult> = companions.iter().map(|p| remove_file(p, &roots_b)).collect();
            (m, c)
        })
        .await
        .unwrap_or_default();
        for (id, r) in &main_results {
            if !r.ok {
                kept.push(*id);
            }
        }
        results.extend(main_results.into_iter().map(|(_, r)| r));
        results.extend(companion_results);
        let removed_paths: Vec<PathBuf> = results.iter().filter(|r| r.ok).map(|r| PathBuf::from(&r.path)).collect();
        let roots_c = roots.clone();
        folders_removed = tokio::task::spawn_blocking(move || {
            // Folders empty now (listing the disk again, after the removal).
            let dirs = paths::empty_after(&removed_paths, &roots_c, &paths::read_entries);
            paths::cleanup_dirs(&dirs, &roots_c)
        })
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    }

    // Rows.
    let removable: Vec<&ItemRow> = items.iter().filter(|i| !kept.contains(&i.id)).collect();
    let settings = super::settings(pool).await;
    let group_id = Uuid::new_v4();
    let now = Utc::now();
    let removal = Removal {
        items: removable.clone(),
        expectations: expectations.into_iter().filter(|e| !kept.contains(&e.item_id)).collect(),
        mode: mode.reupload(),
        group_id,
        expires_at: mode.reupload().map(|_| reupload::expires(now, settings.reupload_days)),
        created_by: actor.id,
        created_by_name: actor.name.to_owned(),
        exclude_from_scan: fresh.exclude_from_scan,
    };
    let tv_channels = lisek_db::files::tv_channels_with(pool, &ids).await.unwrap_or_default();
    let series_left = lisek_db::files::remove(pool, &removal).await.map_err(|_| Refused::Gone)?;
    let removed_ids: Vec<Uuid> = removable.iter().map(|i| i.id).collect();

    // The rest.
    forget_artwork(&removed_ids).await;
    if let Err(error) = lisek_db::analytics::library::forget_formats(pool, &[fresh.library_id]).await {
        tracing::warn!(%error, "the library's format counts stay as they were until the next scan");
    }
    for channel in tv_channels {
        if let Err(error) = lisek_db::tv::rebuild(pool, channel, lisek_db::tv::RebuildMode::Refresh, Utc::now()).await {
            tracing::warn!(%error, %channel, "re-planning a channel after a removal failed");
        }
    }
    state.tv_wakeup.notify_one();
    let first = items.first();
    let (redirect_kind, redirect_id) = match (req.plan.scope, first.and_then(|i| i.series_id)) {
        (Scope::Series, _) | (_, None) => ("library".to_owned(), first.map(|i| i.library_id)),
        (_, Some(series)) => match series_left.iter().find(|(id, _)| *id == series).and_then(|(_, rep)| *rep) {
            Some(rep) => ("series".to_owned(), Some(rep)),
            None => ("library".to_owned(), first.map(|i| i.library_id)),
        },
    };
    let files_removed = results.iter().filter(|r| r.ok).count();
    let bytes_removed = fresh
        .files
        .iter()
        .chain(fresh.companions.iter())
        .filter(|f| results.iter().any(|r| r.ok && r.path == f.path))
        .map(|f| f.size)
        .sum();
    tracing::info!(
        mode = mode.as_str(),
        items = removed_ids.len(),
        kept = kept.len(),
        files = files_removed,
        admin = actor.name,
        "items removed"
    );
    Ok((
        Outcome {
            removed_items: removed_ids.len(),
            kept_items: kept,
            files: results,
            files_removed,
            bytes_removed,
            folders_removed,
            redirect_kind,
            redirect_id,
            reupload_group: mode.reupload().map(|_| group_id),
            sessions_ended,
        },
        fresh,
    ))
}

/// Posters, backdrops, logos, trickplay sheets and chapter pictures of
/// removed items (best effort; image variants age out of their own cache).
pub async fn forget_artwork(ids: &[Uuid]) {
    let config = crate::state::config_dir();
    let ids = ids.to_vec();
    let _ = tokio::task::spawn_blocking(move || {
        for id in ids {
            for p in [
                lisek_metadata::image_cache::poster_cache_path(&config, id),
                lisek_metadata::image_cache::backdrop_cache_path(&config, id),
                config.join("metadata").join("logos").join(format!("{id}.png")),
            ] {
                let _ = std::fs::remove_file(p);
            }
            for dir in [config.join("trickplay").join(id.to_string()), config.join("chapters").join(id.to_string())] {
                // Lisek's own folders under the configuration directory.
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    })
    .await;
}

/// A file replaced in place: its trickplay sheets and chapter pictures are
/// of the old file (posters stay: it is the same film).
pub async fn forget_artwork_derived(ids: &[Uuid]) {
    let config = crate::state::config_dir();
    let ids = ids.to_vec();
    let _ = tokio::task::spawn_blocking(move || {
        for id in ids {
            for dir in [config.join("trickplay").join(id.to_string()), config.join("chapters").join(id.to_string())] {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    })
    .await;
}

/// "Usuń z bazy pozycje brakujące dłużej niż N dni" (off by default): only
/// rows, never files, and never while a folder of theirs is unavailable.
pub async fn auto_remove(state: &SharedState, pool: &lisek_db::PgPool, days: u32) {
    let before = Utc::now() - chrono::Duration::days(i64::from(days));
    let Ok(ids) = lisek_db::files::missing_before(pool, before).await else { return };
    if ids.is_empty() || !super::alerts().is_empty() {
        return;
    }
    let Ok(items) = lisek_db::files::items_by_ids(pool, &ids).await else { return };
    let removal = Removal { items: items.iter().collect(), group_id: Uuid::new_v4(), created_by_name: "auto".into(), ..Removal::default() };
    match lisek_db::files::remove(pool, &removal).await {
        Ok(_) => {
            forget_artwork(&ids).await;
            let _ = lisek_db::dashboard::audit(pool, None, "auto", "files_auto_remove", None, &serde_json::json!({"items": ids.len(), "days": days}), Some("ok")).await;
            tracing::info!(items = ids.len(), days, "items missing for long removed from Lisek");
            state.tv_wakeup.notify_one();
        }
        Err(error) => tracing::warn!(%error, "automatic removal of missing items failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_files_only_inside_the_library() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("lib");
        std::fs::create_dir_all(root.join("Film")).unwrap();
        std::fs::write(root.join("Film/a.mkv"), b"x").unwrap();
        std::fs::write(tmp.path().join("outside.mkv"), b"x").unwrap();
        let roots = vec![root.clone()];
        let ok = remove_file(&root.join("Film/a.mkv"), &roots);
        assert!(ok.ok && !root.join("Film/a.mkv").exists());
        let again = remove_file(&root.join("Film/a.mkv"), &roots);
        assert!(again.ok, "already gone is fine (idempotent)");
        let outside = remove_file(&tmp.path().join("outside.mkv"), &roots);
        assert_eq!(outside.error.as_deref(), Some("path_outside_library"));
        assert!(tmp.path().join("outside.mkv").exists());
        let dir = remove_file(&root.join("Film"), &roots);
        assert_eq!(dir.error.as_deref(), Some("path_not_a_file"));
        assert!(root.join("Film").exists());
        let root_itself = remove_file(&root, &roots);
        assert_eq!(root_itself.error.as_deref(), Some("path_is_library_root"));
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_folder_is_reported_per_file() {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::read_to_string("/proc/self/status").map(|s| s.lines().any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(1) == Some("0"))).unwrap_or(false) {
            // root may write anywhere: nothing to show here.
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("lib");
        std::fs::create_dir_all(root.join("ro")).unwrap();
        std::fs::write(root.join("ro/a.mkv"), b"x").unwrap();
        std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = remove_file(&root.join("ro/a.mkv"), std::slice::from_ref(&root));
        assert_eq!(r.error.as_deref(), Some("permission_denied"));
        assert!(!disk_fact(&root.join("ro/a.mkv"), std::slice::from_ref(&root)).dir_writable);
        std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}
