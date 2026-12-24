//! Faza 51: "Problems with the library": finding them after every scan and
//! on request, and the repairs an administrator chooses.
//!
//! Finding is `lisek_db::health` (from the database) plus one look at the
//! disk here: which posters exist. Merging is `lisek_db::merge`; this module
//! makes sure no scan or removal runs in the library meanwhile, takes a copy
//! of the database first when it can, and cleans up after: pictures, TV
//! schedules, statistics.
//!
//! Everything under `/api/admin/library-health` needs an administrator's
//! session (API keys never pass `AdminUser`); every change is in the audit log.

use std::collections::{HashMap, HashSet};
use std::path::{Path as FsPath, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use lisek_db::PgPool;
use lisek_db::health::{self, Filter, Found, Issue, Settings, Summary};
use lisek_db::merge::{self, Actor, MergeError, MergeKind, MergeLogEntry, MergePreview, MergeRequest, Merged, SecondFile, Version};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::auth::{AdminUser, AuthUser};
use crate::dashboard::audit;
use crate::json::Json;
use crate::state::SharedState;

// ---- Finding ------------------------------------------------------------------------------------

/// Checks one library and stores what it finds.
pub async fn check_library(state: &SharedState, pool: &PgPool, library_id: Uuid, library_type: &str) -> Result<health::Stored, lisek_db::DbError> {
    let started = Instant::now();
    let providers = !crate::provider_registry::enabled_provider_keys(pool, &state.secrets).await?.is_empty();
    let mut found = health::detect(pool, library_id, library_type, providers).await?;
    let mut kinds: Vec<&str> = health::GROUPS.iter().flat_map(|(_, kinds)| kinds.iter().copied()).collect();
    match missing_artwork(pool, library_id, health::settings(pool).await?.all_artwork).await {
        Ok(more) => found.extend(more),
        // Nothing learnt about pictures: what was known stays.
        Err(error) => {
            tracing::warn!(%error, "the check for missing pictures failed");
            kinds.retain(|k| *k != "missing_artwork");
        }
    }
    let stored = health::store(pool, library_id, &kinds, &found).await?;
    tracing::info!(
        %library_id, open = stored.open, new = stored.new, fixed = stored.fixed, elapsed_ms = started.elapsed().as_millis() as u64,
        "library checked for problems"
    );
    Ok(stored)
}

/// Films and series without a poster (or, with `all`, backdrop or logo),
/// where a provider was found: the others are reported as unrecognised.
async fn missing_artwork(pool: &PgPool, library_id: Uuid, all: bool) -> Result<Vec<Found>, lisek_db::DbError> {
    let rows = health::artwork_places(pool, library_id).await?;
    let config = crate::state::config_dir();
    tokio::task::spawn_blocking(move || {
        // Lisek's own cache is three folders on the local disk: read once.
        let listing = |kind: &str| -> HashSet<String> {
            std::fs::read_dir(config.join("metadata").join(kind))
                .map(|dir| dir.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                .unwrap_or_default()
        };
        let (posters, backdrops, logos) = (listing("posters"), listing("backdrops"), listing("logos"));
        // And each media folder once, however many files it holds.
        let mut folders: HashMap<PathBuf, HashMap<String, i64>> = HashMap::new();
        let mut out = Vec::new();
        for row in rows {
            let file = FsPath::new(&row.file_path);
            let mut dirs: Vec<PathBuf> = lisek_metadata::layout::series_folder(file).into_iter().collect();
            dirs.extend(file.parent().map(FsPath::to_path_buf));
            let mut has = |name: &str, cached: bool, override_at: Option<i64>| {
                cached
                    || dirs.iter().any(|dir| {
                        let files = folders.entry(dir.clone()).or_insert_with(|| pictures_in(dir));
                        files.get(name).is_some_and(|modified| row.reset_at.max(override_at).is_none_or(|reset| *modified >= reset - 20))
                    })
            };
            let mut missing = Vec::new();
            if !has("poster.jpg", posters.contains(&format!("{}.jpg", row.item_id)), row.poster_at) {
                missing.push("poster");
            }
            if all && !has("backdrop.jpg", backdrops.contains(&format!("{}.jpg", row.item_id)), None) {
                missing.push("backdrop");
            }
            if all && !has("logo.png", logos.contains(&format!("{}.png", row.item_id)), None) {
                missing.push("logo");
            }
            if missing.is_empty() {
                continue;
            }
            out.push(Found {
                fingerprint: health::fingerprint("missing_artwork", &[&row.id.to_string()]),
                kind: "missing_artwork",
                library_id,
                item_id: Some(row.item_id),
                confidence: if missing[0] == "poster" { "medium" } else { "info" },
                title: row.title,
                details: json!({ "missing": missing, "path": row.file_path, "series": row.series }),
            });
        }
        out
    })
    .await
    .map_err(|e| lisek_db::DbError::Other(e.to_string()))
}

/// The pictures of a folder with when they were written (Unix milliseconds).
fn pictures_in(dir: &FsPath) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    for name in ["poster.jpg", "backdrop.jpg", "logo.png"] {
        if let Ok(meta) = std::fs::metadata(dir.join(name))
            && meta.is_file()
        {
            let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
            out.insert(name.to_owned(), modified);
        }
    }
    out
}

/// After a scan: series the scan itself created twice under two names are
/// joined (nobody has anything on them yet), then the library is checked.
pub async fn after_scan(state: &SharedState, pool: &PgPool, library_id: Uuid, library_type: &str, new_series: &[Uuid]) {
    for (target, source) in health::same_id_as_new(pool, library_id, new_series).await.unwrap_or_default() {
        let request = MergeRequest { kind: MergeKind::Series, target: Some(target), ids: vec![target, source], second_file: SecondFile::Version, keep_files: Vec::new() };
        let Ok(preview) = merge::preview(pool, &request).await else { continue };
        // One episode in both, or somebody watching it already: not alone.
        if preview.conflict_count > 0 || preview.user_data.users > 0 || preview.user_data.tv_slots > 0 {
            continue;
        }
        match merge::merge(pool, &request, Some(&preview.plan_id), None, &Actor { id: None, name: "Lisek" }).await {
            Ok(done) => {
                tracing::info!(%library_id, into = %done.target_title, what = ?done.source_titles, "a series this scan found under two names was joined (one id at its metadata provider)");
                let _ = lisek_db::dashboard::audit(pool, None, "Lisek", "library_merge", Some(&done.target_title), &json!({"kind": "series", "sources": done.source_titles, "scan": true}), Some("ok")).await;
                tidy(state, pool, &done).await;
                if let Err(error) = lisek_db::titles::title_after_join(pool, done.target, &done.source_titles).await {
                    tracing::warn!(%error, "a joined series keeps the title of its folder");
                }
            }
            Err(error) => tracing::warn!(%error, "joining a series found twice failed"),
        }
    }
    if let Err(error) = check_library(state, pool, library_id, library_type).await {
        tracing::warn!(%error, %library_id, "checking the library for problems failed");
    }
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
#[schema(as = LibraryHealthProgress)]
pub struct Progress {
    pub running: bool,
    pub done: usize,
    pub total: usize,
    pub finished_at: Option<DateTime<Utc>>,
}

static PROGRESS: LazyLock<Mutex<Progress>> = LazyLock::new(Default::default);
static RUNNING: AtomicBool = AtomicBool::new(false);

fn progress() -> Progress {
    PROGRESS.lock().map(|p| p.clone()).unwrap_or_default()
}

/// Checks every video library (or one) in the background; `items` are read
/// again from the disk first. `false`: a check runs already.
fn start(state: SharedState, pool: PgPool, library: Option<Uuid>, items: Vec<Uuid>) -> bool {
    if RUNNING.swap(true, Ordering::AcqRel) {
        return false;
    }
    let set = |change: &dyn Fn(&mut Progress)| {
        if let Ok(mut p) = PROGRESS.lock() {
            change(&mut p);
        }
    };
    set(&|p| *p = Progress { running: true, finished_at: p.finished_at, ..Progress::default() });
    tokio::spawn(async move {
        /// The next check can start whatever happens to this one.
        struct Over;
        impl Drop for Over {
            fn drop(&mut self) {
                if let Ok(mut p) = PROGRESS.lock() {
                    p.running = false;
                    p.finished_at = Some(Utc::now());
                }
                RUNNING.store(false, Ordering::Release);
            }
        }
        let _over = Over;
        read_again(&pool, &items).await;
        let libraries = health::checked_libraries(&pool).await.unwrap_or_default();
        let libraries: Vec<(Uuid, String)> = libraries.into_iter().filter(|l| library.is_none_or(|id| id == l.0)).collect();
        let total = libraries.len();
        if let Ok(mut p) = PROGRESS.lock() {
            p.total = total;
        }
        for (id, library_type) in libraries {
            if let Err(error) = check_library(&state, &pool, id, &library_type).await {
                tracing::warn!(%error, library_id = %id, "checking the library for problems failed");
            }
            if let Ok(mut p) = PROGRESS.lock() {
                p.done += 1;
            }
        }
    });
    true
}

/// "Check again" on files that could not be read: ffprobe now, and the
/// pictures are tried again when somebody looks.
async fn read_again(pool: &PgPool, items: &[Uuid]) {
    if items.is_empty() {
        return;
    }
    let Ok(settings) = lisek_db::playback::settings(pool).await else { return };
    for (id, path) in health::forget_read_errors(pool, items).await.unwrap_or_default() {
        crate::details::forget_failures(id);
        match lisek_playback::transcode::probe_media(FsPath::new(&path), &settings).await {
            Ok(probe) => {
                if let Err(error) = lisek_db::streams::save_probe(pool, id, &probe, None).await {
                    tracing::warn!(%error, item_id = %id, "failed to store probe result");
                }
            }
            Err(reason) => {
                let _ = lisek_db::streams::save_probe_error(pool, id, &reason).await;
            }
        }
    }
}

// ---- A copy of the database ---------------------------------------------------------------------

const BACKUPS_KEPT: usize = 5;

fn backups_dir() -> PathBuf {
    crate::state::config_dir().join("backups")
}

/// `pg_dump` where the server runs: there on a normal installation, not in
/// the Docker image (the database is another container).
fn pg_dump() -> Option<PathBuf> {
    let name = if cfg!(windows) { "pg_dump.exe" } else { "pg_dump" };
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(name)).find(|p| p.is_file())
}

/// Whether a copy can be made here.
fn can_back_up() -> bool {
    pg_dump().is_some() && std::env::var("DATABASE_URL").is_ok_and(|url| connection(&url).is_some())
}

/// Host, port, user, password and database of a `postgres://` address.
fn connection(url: &str) -> Option<[String; 5]> {
    let rest = url.strip_prefix("postgres://").or_else(|| url.strip_prefix("postgresql://"))?;
    let (login, place) = rest.rsplit_once('@')?;
    let (user, password) = login.split_once(':').unwrap_or((login, ""));
    let (host, database) = place.split_once('/')?;
    let database = database.split('?').next().unwrap_or_default();
    let (host, port) = match host.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) && !port.is_empty() => (host, port),
        _ => (host, "5432"),
    };
    let plain = |text: &str| percent_encoding::percent_decode_str(text).decode_utf8_lossy().into_owned();
    if host.is_empty() || database.is_empty() {
        return None;
    }
    Some([plain(host.trim_matches(['[', ']'])), port.to_owned(), plain(user), plain(password), plain(database)])
}

/// Writes a copy of the whole database into `config/backups` and returns its
/// file name. The password goes to `pg_dump` in its environment, never on
/// the command line; the file is readable by the server's account only.
async fn back_up() -> Result<String, String> {
    let program = pg_dump().ok_or("pg_dump_missing")?;
    let [host, port, user, password, database] =
        std::env::var("DATABASE_URL").ok().as_deref().and_then(connection).ok_or("database_address_unknown")?;
    let dir = backups_dir();
    tokio::fs::create_dir_all(&dir).await.map_err(|e| e.to_string())?;
    let name = format!("lisekmovie-db-{}-before-merge.sql.gz", Utc::now().format("%Y%m%d-%H%M%S"));
    let (partial, path) = (dir.join(format!("{name}.partial")), dir.join(&name));
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&partial).map_err(|e| e.to_string())?;
    }
    let run = tokio::process::Command::new(program)
        .args(["--no-owner", "--no-privileges", "--no-password", "--format=plain", "--compress=6", "-h", &host, "-p", &port, "-U", &user, "-d", &database, "-f"])
        .arg(&partial)
        .env("PGPASSWORD", &password)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let result = match tokio::time::timeout(Duration::from_secs(900), run).await {
        Err(_) => Err("pg_dump_timeout".to_owned()),
        Ok(Err(error)) => Err(error.to_string()),
        Ok(Ok(output)) if output.status.success() => Ok(()),
        Ok(Ok(output)) => Err(String::from_utf8_lossy(&output.stderr).lines().last().unwrap_or("pg_dump failed").to_owned()),
    };
    if let Err(reason) = result {
        let _ = tokio::fs::remove_file(&partial).await;
        tracing::error!(%reason, "the database copy before a merge failed");
        return Err(reason);
    }
    tokio::fs::rename(&partial, &path).await.map_err(|e| e.to_string())?;
    // The newest few are enough; the names sort by time.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let mut old: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with("-before-merge.sql.gz")))
            .collect();
        old.sort();
        for path in old.iter().rev().skip(BACKUPS_KEPT) {
            let _ = std::fs::remove_file(path);
        }
    }
    tracing::info!(file = %path.display(), "database copied before a merge");
    Ok(name)
}

// ---- Merging ------------------------------------------------------------------------------------

/// Pictures, schedules, statistics after a merge. Best effort: the merge
/// itself is done and stays.
async fn tidy(state: &SharedState, pool: &PgPool, done: &Merged) {
    let config = crate::state::config_dir();
    let (artwork, posters) = (done.artwork.clone(), done.season_posters.clone());
    let _ = tokio::task::spawn_blocking(move || {
        use lisek_metadata::image_cache::{backdrop_cache_path, logo_cache_path, poster_cache_path};
        for (from, to) in artwork {
            for path in [poster_cache_path, backdrop_cache_path, logo_cache_path] {
                let (old, new) = (path(&config, from), path(&config, to));
                if old.is_file() {
                    let _ = std::fs::copy(old, new);
                }
            }
        }
        for (from, to, season) in posters {
            let place = |series: Uuid| lisek_metadata::layout::season_poster_cache_path(&config, &series.to_string(), season);
            let (old, new) = (place(from), place(to));
            if old.is_file() && !new.exists() {
                if let Some(dir) = new.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::rename(old, new);
            }
        }
    })
    .await;
    crate::files::remove::forget_artwork(&done.gone).await;
    crate::images::POSTERS_CHANGED.notify_one();
    if let Err(error) = lisek_db::analytics::library::forget_formats(pool, &[done.library_id]).await {
        tracing::warn!(%error, "the library's format counts stay as they were until the next scan");
    }
    // Channels that had any of it are planned again from what is there now.
    for channel in health::channels_playing(pool, done.target, done.library_id).await.unwrap_or_default() {
        if let Err(error) = lisek_db::tv::rebuild(pool, channel, lisek_db::tv::RebuildMode::Refresh, Utc::now()).await {
            tracing::warn!(%error, %channel, "re-planning a channel after a merge failed");
        }
    }
    state.tv_wakeup.notify_one();
}

#[derive(Debug)]
pub struct HealthError(pub StatusCode, pub &'static str);

fn messages(code: &str) -> (&'static str, &'static str) {
    match code {
        "server_not_ready" => ("The server is not ready yet.", "Serwer jeszcze nie jest gotowy."),
        "check_running" => ("A check is already running.", "Sprawdzanie już trwa."),
        "plan_stale" => ("Something changed since the preview. Look at it again.", "Od podglądu coś się zmieniło. Sprawdź go jeszcze raz."),
        "operation_running" => ("Another operation in this library is running. Try again in a moment.", "W tej bibliotece trwa już inna operacja. Spróbuj za chwilę."),
        "scan_running" => ("This library is being scanned. Try again when the scan ends.", "Ta biblioteka jest właśnie skanowana. Spróbuj po zakończeniu skanu."),
        "items_gone" => ("One of the items no longer exists or was merged already.", "Jedna z pozycji już nie istnieje albo została już scalona."),
        "items_mixed" => ("These items do not belong together.", "Te pozycje do siebie nie pasują."),
        "wrong_count" => ("Choose from 2 to 20 items.", "Wybierz od 2 do 20 pozycji."),
        "no_backup" => (
            "No copy of the database can be made here. Confirm that you want to merge without one.",
            "Nie da się tu zrobić kopii bazy danych. Potwierdź, że chcesz scalić bez niej.",
        ),
        "backup_failed" => ("The copy of the database failed; nothing was merged.", "Kopia bazy danych się nie udała; nic nie zostało scalone."),
        "rate_limited" => ("Too many operations; wait a moment.", "Za dużo operacji; odczekaj chwilę."),
        "invalid_request" => ("Invalid request.", "Nieprawidłowe żądanie."),
        "not_found" => ("Not found.", "Nie znaleziono."),
        _ => ("The server could not do that.", "Serwer nie mógł tego zrobić."),
    }
}

impl IntoResponse for HealthError {
    fn into_response(self) -> Response {
        let (en, pl) = messages(self.1);
        (self.0, Json(json!({"error_code": self.1, "message": en, "message_pl": pl}))).into_response()
    }
}

impl From<lisek_db::DbError> for HealthError {
    fn from(error: lisek_db::DbError) -> Self {
        tracing::error!(%error, "library health: database error");
        HealthError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

impl From<MergeError> for HealthError {
    fn from(error: MergeError) -> Self {
        match error {
            MergeError::Count => HealthError(StatusCode::BAD_REQUEST, "wrong_count"),
            MergeError::NotFound => HealthError(StatusCode::NOT_FOUND, "items_gone"),
            MergeError::Mixed => HealthError(StatusCode::BAD_REQUEST, "items_mixed"),
            MergeError::Target => HealthError(StatusCode::BAD_REQUEST, "invalid_request"),
            MergeError::Stale => HealthError(StatusCode::CONFLICT, "plan_stale"),
            MergeError::Db(error) => error.into(),
        }
    }
}

fn pool(state: &SharedState) -> Result<PgPool, HealthError> {
    state.pool().ok_or(HealthError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

/// At most 60 changes a minute per administrator.
fn limited(admin: &AdminUser) -> Result<(), HealthError> {
    static SEEN: LazyLock<Mutex<HashMap<Uuid, Vec<Instant>>>> = LazyLock::new(Default::default);
    let Ok(mut seen) = SEEN.lock() else { return Ok(()) };
    let list = seen.entry(admin.0.user.id).or_default();
    list.retain(|t| t.elapsed() < Duration::from_secs(60));
    if list.len() >= 60 {
        return Err(HealthError(StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
    }
    list.push(Instant::now());
    Ok(())
}

/// Merges once the library is free; refuses while it is scanned.
async fn carry_out(state: &SharedState, pool: &PgPool, request: &MergeRequest, plan_id: Option<&str>, backup: Option<&str>, actor: &Actor<'_>) -> Result<Merged, HealthError> {
    let preview = merge::preview(pool, request).await?;
    let _lock = crate::files::lock_library(preview.library_id).ok_or(HealthError(StatusCode::CONFLICT, "operation_running"))?;
    if lisek_db::files::scan_running(pool, preview.library_id).await.unwrap_or(false) {
        return Err(HealthError(StatusCode::CONFLICT, "scan_running"));
    }
    // What was watched until now is counted before the ids change.
    let tz = crate::analytics::timezone(pool).await;
    let _ = lisek_db::analytics::rollup::refresh(pool, &tz).await;
    let done = merge::merge(pool, request, plan_id, backup, actor).await?;
    tidy(state, pool, &done).await;
    Ok(done)
}

// ---- Endpoints ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
pub struct ListQuery {
    /// `duplicates`, `unmatched`, `artwork`, `read_errors` or `naming`.
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    /// `open` (default) or `ignored`.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub library_id: Option<Uuid>,
    /// Part of the title or the path.
    #[serde(default)]
    pub search: Option<String>,
    /// 1-200, default 50.
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct LibraryHealthPage {
    pub issues: Vec<Issue>,
    pub total: i64,
}

/// The problems found, the surest first.
#[utoipa::path(get, path = "/api/admin/library-health", tag = "admin", params(ListQuery), responses((status = 200, body = LibraryHealthPage), (status = 400), (status = 403)), security(("lisek_auth" = [])))]
pub async fn list(_admin: AdminUser, State(state): State<SharedState>, Query(query): Query<ListQuery>) -> Result<Json<LibraryHealthPage>, HealthError> {
    let invalid = HealthError(StatusCode::BAD_REQUEST, "invalid_request");
    let kinds: Vec<String> = match (&query.group, &query.kind) {
        (_, Some(kind)) if health::GROUPS.iter().any(|(_, k)| k.contains(&kind.as_str())) => vec![kind.clone()],
        (Some(group), None) => match health::GROUPS.iter().find(|(g, _)| g == group) {
            Some((_, kinds)) => kinds.iter().map(|k| (*k).to_owned()).collect(),
            None => return Err(invalid),
        },
        (None, None) => Vec::new(),
        _ => return Err(invalid),
    };
    let status = query.status.unwrap_or_else(|| "open".into());
    if !["open", "ignored"].contains(&status.as_str()) || query.search.as_ref().is_some_and(|s| s.chars().count() > 200) {
        return Err(invalid);
    }
    let filter = Filter {
        kinds,
        status,
        library_id: query.library_id,
        search: query.search.filter(|s| !s.trim().is_empty()),
        limit: query.limit.unwrap_or(50).clamp(1, 200),
        offset: query.offset.unwrap_or(0).clamp(0, 1_000_000),
    };
    let (issues, total) = health::list(&pool(&state)?, &filter).await?;
    Ok(Json(LibraryHealthPage { issues, total }))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct LibraryHealthOverview {
    #[serde(flatten)]
    pub summary: Summary,
    pub check: Progress,
    /// A copy of the database can be made before a merge.
    pub can_back_up: bool,
}

/// How many problems there are: for the tab's badge and the dashboard.
#[utoipa::path(get, path = "/api/admin/library-health/summary", tag = "admin", responses((status = 200, body = LibraryHealthOverview), (status = 403)), security(("lisek_auth" = [])))]
pub async fn summary(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<LibraryHealthOverview>, HealthError> {
    Ok(Json(LibraryHealthOverview { summary: health::summary(&pool(&state)?).await?, check: progress(), can_back_up: can_back_up() }))
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::ToSchema)]
pub struct RecheckRequest {
    /// Only this library; `null`: every one.
    #[serde(default)]
    pub library_id: Option<Uuid>,
    /// Files to read again first (at most 100).
    #[serde(default)]
    pub item_ids: Vec<Uuid>,
}

/// Looks for problems again, in the background.
#[utoipa::path(post, path = "/api/admin/library-health/recheck", tag = "admin", request_body = RecheckRequest, responses((status = 202, body = Progress), (status = 409), (status = 403)), security(("lisek_auth" = [])))]
pub async fn recheck(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<RecheckRequest>) -> Result<(StatusCode, Json<Progress>), HealthError> {
    limited(&admin)?;
    if req.item_ids.len() > 100 {
        return Err(HealthError(StatusCode::BAD_REQUEST, "invalid_request"));
    }
    let pool = pool(&state)?;
    if !start(state.clone(), pool, req.library_id, req.item_ids) {
        return Err(HealthError(StatusCode::CONFLICT, "check_running"));
    }
    Ok((StatusCode::ACCEPTED, Json(progress())))
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct IssueIds {
    /// 1-500 problems.
    pub ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct IssuesChanged {
    pub changed: u64,
}

async fn set_ignored(admin: &AdminUser, state: &SharedState, req: &IssueIds, ignore: bool) -> Result<Json<IssuesChanged>, HealthError> {
    limited(admin)?;
    if req.ids.is_empty() || req.ids.len() > 500 {
        return Err(HealthError(StatusCode::BAD_REQUEST, "invalid_request"));
    }
    let changed = health::set_ignored(&pool(state)?, &req.ids, ignore, &admin.0.user.username).await?;
    audit(state, admin, if ignore { "library_issue_ignore" } else { "library_issue_unignore" }, None, json!({ "issues": changed }), Some("ok".into()));
    Ok(Json(IssuesChanged { changed }))
}

/// Hides problems for good ("not a duplicate", "hide this warning").
#[utoipa::path(post, path = "/api/admin/library-health/ignore", tag = "admin", request_body = IssueIds, responses((status = 200, body = IssuesChanged), (status = 403)), security(("lisek_auth" = [])))]
pub async fn ignore(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<IssueIds>) -> Result<Json<IssuesChanged>, HealthError> {
    set_ignored(&admin, &state, &req, true).await
}

/// Shows hidden problems again.
#[utoipa::path(post, path = "/api/admin/library-health/unignore", tag = "admin", request_body = IssueIds, responses((status = 200, body = IssuesChanged), (status = 403)), security(("lisek_auth" = [])))]
pub async fn unignore(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<IssueIds>) -> Result<Json<IssuesChanged>, HealthError> {
    set_ignored(&admin, &state, &req, false).await
}

/// What a merge would do (reads only).
#[utoipa::path(post, path = "/api/admin/library-health/merge-preview", tag = "admin", request_body = MergeRequest, responses((status = 200, body = MergePreview), (status = 400), (status = 404), (status = 403)), security(("lisek_auth" = [])))]
pub async fn merge_preview(_admin: AdminUser, State(state): State<SharedState>, Json(req): Json<MergeRequest>) -> Result<Json<MergePreview>, HealthError> {
    if req.ids.len() > merge::MAX_SOURCES || req.keep_files.len() > 10_000 {
        return Err(HealthError(StatusCode::BAD_REQUEST, "wrong_count"));
    }
    Ok(Json(merge::preview(&pool(&state)?, &req).await?))
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct MergeOrder {
    pub request: MergeRequest,
    /// Of the preview the administrator saw.
    pub plan_id: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MergeOutcome {
    pub target: Uuid,
    /// The item whose page shows what the merge made.
    pub item_id: Option<Uuid>,
    pub title: String,
    pub moved_episodes: usize,
    pub versions: usize,
    pub excluded_files: usize,
}

/// Merges as previewed (`plan_id` must still match). No file is touched.
#[utoipa::path(post, path = "/api/admin/library-health/merge", tag = "admin", request_body = MergeOrder, responses((status = 200, body = MergeOutcome), (status = 404), (status = 409), (status = 403)), security(("lisek_auth" = [])))]
pub async fn merge_one(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<MergeOrder>) -> Result<Json<MergeOutcome>, HealthError> {
    limited(&admin)?;
    if req.request.ids.len() > merge::MAX_SOURCES || req.request.keep_files.len() > 10_000 {
        return Err(HealthError(StatusCode::BAD_REQUEST, "wrong_count"));
    }
    let pool = pool(&state)?;
    let actor = Actor { id: Some(admin.0.user.id), name: &admin.0.user.username };
    let done = carry_out(&state, &pool, &req.request, Some(&req.plan_id), None, &actor).await?;
    audit(
        &state,
        &admin,
        "library_merge",
        Some(done.target_title.clone()),
        json!({ "kind": req.request.kind, "sources": done.source_titles, "episodes": done.moved_episodes, "versions": done.versions, "excluded": done.gone.len(), "log": done.log_id }),
        Some("ok".into()),
    );
    let outcome = outcome(&pool, req.request.kind, &done).await;
    let _ = health::close_merged(&pool, done.library_id, &req.request.ids).await;
    recheck_soon(&state, &pool, done.library_id);
    Ok(Json(outcome))
}

async fn outcome(pool: &PgPool, kind: MergeKind, done: &Merged) -> MergeOutcome {
    let item_id = match kind {
        MergeKind::Series => health::series_card(pool, done.target).await.ok().flatten(),
        _ => Some(done.target),
    };
    MergeOutcome { target: done.target, item_id, title: done.target_title.clone(), moved_episodes: done.moved_episodes, versions: done.versions, excluded_files: done.gone.len() }
}

/// The list is right again a moment after a change.
fn recheck_soon(state: &SharedState, pool: &PgPool, library: Uuid) {
    let _ = start(state.clone(), pool.clone(), Some(library), Vec::new());
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct MergeAllRequest {
    /// The duplicates to merge, as listed (only certain ones are taken).
    pub ids: Vec<Uuid>,
    #[serde(default)]
    pub second_file: SecondFile,
    /// Merge although no copy of the database can be made.
    #[serde(default)]
    pub without_backup: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MergeAllItem {
    pub issue_id: Uuid,
    pub title: String,
    pub ok: bool,
    /// Why not (`scan_running`, `items_gone` ...).
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MergeAllOutcome {
    /// The copy made first (a file in `config/backups`).
    pub backup: Option<String>,
    pub merged: usize,
    pub results: Vec<MergeAllItem>,
}

/// Merges certain duplicates, each into the one its preview suggests, after
/// a copy of the database (or the administrator's word that none is wanted).
#[utoipa::path(post, path = "/api/admin/library-health/merge-all", tag = "admin", request_body = MergeAllRequest, responses((status = 200, body = MergeAllOutcome), (status = 409), (status = 403)), security(("lisek_auth" = [])))]
pub async fn merge_all(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<MergeAllRequest>) -> Result<Json<MergeAllOutcome>, HealthError> {
    limited(&admin)?;
    if req.ids.is_empty() || req.ids.len() > 500 {
        return Err(HealthError(StatusCode::BAD_REQUEST, "invalid_request"));
    }
    let pool = pool(&state)?;
    let backup = if can_back_up() {
        match back_up().await {
            Ok(name) => Some(name),
            Err(_) if req.without_backup => None,
            Err(_) => return Err(HealthError(StatusCode::CONFLICT, "backup_failed")),
        }
    } else if req.without_backup {
        None
    } else {
        return Err(HealthError(StatusCode::CONFLICT, "no_backup"));
    };
    let actor = Actor { id: Some(admin.0.user.id), name: &admin.0.user.username };
    let (mut results, mut libraries) = (Vec::new(), HashSet::new());
    for id in req.ids {
        let Some(issue) = health::issue(&pool, id).await? else { continue };
        let kind = match issue.kind.as_str() {
            "duplicate_series" => MergeKind::Series,
            "duplicate_movie" => MergeKind::Movie,
            "duplicate_episode" => MergeKind::Episode,
            _ => continue,
        };
        let certain = issue.status == "open" && issue.confidence.as_deref() == Some("high");
        let ids: Vec<Uuid> = issue.details["members"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()?.parse().ok()).collect();
        let result = if certain {
            let request = MergeRequest { kind, target: None, ids, second_file: req.second_file, keep_files: Vec::new() };
            carry_out(&state, &pool, &request, None, backup.as_deref(), &actor).await.map(|done| {
                libraries.insert(done.library_id);
            })
        } else {
            Err(HealthError(StatusCode::CONFLICT, "not_certain"))
        };
        if result.is_ok() {
            let _ = health::close(&pool, &[id]).await;
        }
        results.push(MergeAllItem { issue_id: id, title: issue.title, ok: result.is_ok(), error: result.err().map(|e| e.1.to_owned()) });
    }
    let merged = results.iter().filter(|r| r.ok).count();
    audit(&state, &admin, "library_merge_all", None, json!({ "merged": merged, "failed": results.len() - merged, "backup": backup }), Some(if merged == results.len() { "ok".into() } else { "partial".into() }));
    if let Some(library) = libraries.iter().next() {
        if libraries.len() == 1 {
            recheck_soon(&state, &pool, *library);
        } else {
            let _ = start(state.clone(), pool.clone(), None, Vec::new());
        }
    }
    Ok(Json(MergeAllOutcome { backup, merged, results }))
}

/// Makes another version of a film or episode an item of its own again.
#[utoipa::path(post, path = "/api/admin/library-health/split/{item_id}", tag = "admin", params(("item_id" = Uuid, Path)), responses((status = 204), (status = 404), (status = 403)), security(("lisek_auth" = [])))]
pub async fn split(admin: AdminUser, State(state): State<SharedState>, Path(item_id): Path<Uuid>) -> Result<StatusCode, HealthError> {
    limited(&admin)?;
    if !merge::split_version(&pool(&state)?, item_id).await? {
        return Err(HealthError(StatusCode::NOT_FOUND, "not_found"));
    }
    audit(&state, &admin, "library_split", None, json!({ "item": item_id }), Some("ok".into()));
    Ok(StatusCode::NO_CONTENT)
}

/// The last 100 merges.
#[utoipa::path(get, path = "/api/admin/library-health/merges", tag = "admin", responses((status = 200, body = Vec<MergeLogEntry>), (status = 403)), security(("lisek_auth" = [])))]
pub async fn merges(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<MergeLogEntry>>, HealthError> {
    Ok(Json(merge::log(&pool(&state)?, 100).await?))
}

#[utoipa::path(get, path = "/api/admin/library-health/settings", tag = "admin", responses((status = 200, body = Settings), (status = 403)), security(("lisek_auth" = [])))]
pub async fn get_settings(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Settings>, HealthError> {
    Ok(Json(health::settings(&pool(&state)?).await?))
}

#[utoipa::path(put, path = "/api/admin/library-health/settings", tag = "admin", request_body = Settings, responses((status = 200, body = Settings), (status = 403)), security(("lisek_auth" = [])))]
pub async fn put_settings(admin: AdminUser, State(state): State<SharedState>, Json(body): Json<Settings>) -> Result<Json<Settings>, HealthError> {
    limited(&admin)?;
    let settings = body.clamped();
    health::set_settings(&pool(&state)?, &settings).await?;
    audit(&state, &admin, "library_health_settings", None, serde_json::to_value(&settings).unwrap_or_default(), Some("ok".into()));
    Ok(Json(settings))
}

/// The files of a film or episode (1080p and 4K, a director's cut), the one
/// played by default first; empty when there is only one. Any of their ids
/// can be played with the usual endpoints.
#[utoipa::path(get, path = "/api/media/{item_id}/versions", tag = "media", params(("item_id" = Uuid, Path)), responses((status = 200, body = Vec<Version>), (status = 401), (status = 404)), security(("lisek_auth" = [])))]
pub async fn versions(auth: AuthUser, State(state): State<SharedState>, Path(item_id): Path<Uuid>) -> Result<Json<Vec<Version>>, HealthError> {
    let pool = pool(&state)?;
    crate::media::ensure_visible(&pool, &auth, item_id).await.map_err(|_| HealthError(StatusCode::NOT_FOUND, "not_found"))?;
    Ok(Json(merge::versions(&pool, item_id).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_addresses_are_taken_apart() {
        let parts = |url| connection(url).map(|p| p.to_vec());
        assert_eq!(parts("postgres://lisek:a%40b@db:5433/lisek").unwrap(), ["db", "5433", "lisek", "a@b", "lisek"]);
        assert_eq!(parts("postgresql://lisek@localhost/lisek?sslmode=disable").unwrap(), ["localhost", "5432", "lisek", "", "lisek"]);
        assert_eq!(parts("postgres://u:p@[::1]:5432/d").unwrap(), ["::1", "5432", "u", "p", "d"]);
        assert!(parts("mysql://x").is_none() && parts("postgres://u:p@/d").is_none());
    }

    #[test]
    fn every_error_has_words_in_both_languages() {
        let fallback = messages("?");
        for code in ["server_not_ready", "check_running", "plan_stale", "operation_running", "scan_running", "items_gone", "items_mixed", "wrong_count", "no_backup", "backup_failed", "rate_limited", "invalid_request", "not_found"] {
            assert_ne!(messages(code), fallback, "{code}");
        }
    }
}
