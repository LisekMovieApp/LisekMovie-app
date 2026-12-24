//! Background library scans.
//!
//! `POST /api/admin/libraries/{id}/scan` only queues a job (`scan_jobs`
//! table) and returns 202. One worker task drains the queue, one job at a
//! time, through these phases:
//!
//! 1. `walking`   — filesystem walk on a blocking thread (`spawn_blocking`),
//!    so a slow network share never stalls the async runtime;
//! 2. `saving`    — batched upserts (`lisek_db::persist_scan_results_*`);
//! 3. `enriching` — metadata providers, one lookup per series;
//! 4. `probing`   — ffprobe for new or changed files only, results stored
//!    in `media_streams`, a few files in parallel;
//! 5. `done`.
//!
//! Progress is written to the job row and broadcast as a `scan_progress`
//! event to admin WebSockets at most once per [`PROGRESS_INTERVAL`] and on
//! every phase change. A job left `running` by a crash is re-queued when the
//! worker starts.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::json::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{Datelike, Utc};
use lisek_core::media_probe::MediaProbe;
use lisek_db::PgPool;
use lisek_db::scan_jobs::{self as db, ScanJob};
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::admin::{
    AdminError, apply_provider_order, item_type_for_library, map_db_error,
};
use crate::auth::AdminUser;
use crate::metadata_enrichment::{self, EnrichCache};
use crate::state::{ServerEvent, SharedState};

const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);
/// Parallel ffprobe processes. Probing is I/O-bound (it reads headers,
/// often over the network); a handful overlaps latency without thrashing
/// a spinning disk.
const PROBE_CONCURRENCY: usize = 4;
/// Fallback poll when no wake-up arrives (e.g. a job queued while the
/// server was still in setup mode).
const IDLE_RECHECK: Duration = Duration::from_secs(60);
/// Finished jobs are kept this long for the admin panel's history.
const KEEP_FINISHED_DAYS: i32 = 30;

/// Queues a scan of one library. Returns the job immediately (202); an
/// already pending scan of the same library is returned instead of a
/// second one. Follow progress via `GET /api/admin/scan-jobs/{id}` or the
/// `scan_progress` events on `/api/notifications/socket`.
#[utoipa::path(post,path="/api/admin/libraries/{library_id}/scan",tag="admin",params(("library_id"=Uuid,Path)),responses((status=202,body=ScanJob),(status=401),(status=403),(status=404),(status=500),(status=503)),security(("lisek_auth"=[])))]
pub async fn scan_library(
    AdminUser(auth): AdminUser,
    State(state): State<SharedState>,
    Path(library_id): Path<Uuid>,
) -> Result<(StatusCode, Json<ScanJob>), AdminError> {
    let pool = state.pool().ok_or(AdminError::ServerNotReady)?;
    let library = lisek_db::get_library(&pool, library_id)
        .await
        .map_err(map_db_error)?
        .ok_or(AdminError::LibraryNotFound)?;
    if library.library_type == lisek_db::livetv::LIVE_TV {
        return Err(AdminError::InvalidInput(
            "a Live TV library is refreshed with POST /api/admin/livetv/{library_id}/refresh".to_string(),
        ));
    }

    let (job, created) = db::enqueue(&pool, library_id, Some(auth.user.id))
        .await
        .map_err(map_db_error)?;
    if created {
        tracing::info!(%library_id, job_id = %job.id, admin = %auth.user.username, "library scan queued");
        state.scan_wakeup.notify_one();
    }
    Ok((StatusCode::ACCEPTED, Json(job)))
}

/// The 50 most recent scan jobs, newest first.
#[utoipa::path(get,path="/api/admin/scan-jobs",tag="admin",responses((status=200,body=Vec<ScanJob>),(status=401),(status=403),(status=503)),security(("lisek_auth"=[])))]
pub async fn list(
    _admin: AdminUser,
    State(state): State<SharedState>,
) -> Result<Json<Vec<ScanJob>>, AdminError> {
    let pool = state.pool().ok_or(AdminError::ServerNotReady)?;
    Ok(Json(db::list_recent(&pool, 50).await.map_err(map_db_error)?))
}

#[utoipa::path(get,path="/api/admin/scan-jobs/{job_id}",tag="admin",params(("job_id"=Uuid,Path)),responses((status=200,body=ScanJob),(status=401),(status=403),(status=404),(status=503)),security(("lisek_auth"=[])))]
pub async fn get(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(job_id): Path<Uuid>,
) -> Result<Json<ScanJob>, AdminError> {
    let pool = state.pool().ok_or(AdminError::ServerNotReady)?;
    db::get(&pool, job_id)
        .await
        .map_err(map_db_error)?
        .map(Json)
        .ok_or(AdminError::ItemNotFound)
}

/// Stops a scan: one in the queue at once, a running one between two files.
/// What it saved so far stays, and the next scan goes on from there.
#[utoipa::path(post,path="/api/admin/scan-jobs/{job_id}/cancel",tag="admin",params(("job_id"=Uuid,Path)),responses((status=202,body=ScanJob),(status=401),(status=403),(status=404),(status=409),(status=503)),security(("lisek_auth"=[])))]
pub async fn cancel(
    AdminUser(auth): AdminUser,
    State(state): State<SharedState>,
    Path(job_id): Path<Uuid>,
) -> Result<(StatusCode, Json<ScanJob>), AdminError> {
    let pool = state.pool().ok_or(AdminError::ServerNotReady)?;
    db::get(&pool, job_id).await.map_err(map_db_error)?.ok_or(AdminError::ItemNotFound)?;
    if !db::cancel(&pool, job_id).await.map_err(map_db_error)? {
        return Err(AdminError::InvalidInput("this scan is over already".to_string()));
    }
    tracing::info!(%job_id, admin = %auth.user.username, "library scan: asked to stop");
    let job = db::get(&pool, job_id).await.map_err(map_db_error)?.ok_or(AdminError::ItemNotFound)?;
    let _ = state.events.send(ServerEvent::ScanProgress { job: job.clone() });
    Ok((StatusCode::ACCEPTED, Json(job)))
}

/// Runs for the life of the process. Started once from `main`.
pub async fn run_worker(state: SharedState) {
    let mut recovered = false;
    loop {
        let Some(pool) = state.pool() else {
            wait_for_work(&state).await;
            continue;
        };
        if !recovered {
            match db::requeue_interrupted(&pool).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(jobs = n, "re-queued scans interrupted by a restart"),
                Err(err) => tracing::warn!(%err, "could not re-queue interrupted scans"),
            }
            recovered = true;
        }
        match db::claim_next(&pool).await {
            Ok(Some(job)) => {
                // Its own task: a panic inside a scan fails that job (and is
                // logged) instead of silently ending this worker loop.
                let fallback = job.clone();
                let task = tokio::spawn(run_job(state.clone(), pool.clone(), job));
                if let Err(err) = task.await {
                    tracing::error!(
                        job_id = %fallback.id,
                        library_id = %fallback.library_id,
                        %err,
                        "scan job crashed; marking it failed"
                    );
                    let mut failed = fallback;
                    failed.status = "failed".into();
                    failed.error = Some("scan_task_failed".into());
                    failed.finished_at = Some(Utc::now());
                    if let Err(err) = db::save(&pool, &failed).await {
                        tracing::warn!(%err, "failed to record the crashed scan job");
                    }
                }
            }
            Ok(None) => wait_for_work(&state).await,
            Err(err) => {
                tracing::warn!(%err, "scan queue unavailable");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

/// The next queued scan, run to its end (tests).
#[cfg(test)]
pub(crate) async fn run_next(state: &SharedState, pool: &PgPool) {
    if let Ok(Some(job)) = db::claim_next(pool).await {
        run_job(state.clone(), pool.clone(), job).await;
    }
}

async fn wait_for_work(state: &SharedState) {
    tokio::select! {
        _ = state.scan_wakeup.notified() => {}
        _ = tokio::time::sleep(IDLE_RECHECK) => {}
    }
}

/// The in-memory job plus throttled persistence and broadcasting.
pub(crate) struct Progress<'a> {
    pub(crate) state: &'a SharedState,
    pub(crate) pool: &'a PgPool,
    pub(crate) job: ScanJob,
    last_flush: Instant,
    /// Faza 51: an administrator asked it to stop.
    pub(crate) cancelled: Arc<AtomicBool>,
}

/// How a cancelled scan ends its steps.
const CANCELLED: &str = "cancelled";

impl Progress<'_> {
    pub(crate) async fn phase(&mut self, phase: &str, total: usize) {
        self.job.phase = phase.to_owned();
        self.job.phase_done = 0;
        self.job.phase_total = clamp(total);
        self.flush().await;
    }

    pub(crate) async fn tick(&mut self, done: usize) {
        self.job.phase_done = clamp(done);
        if self.last_flush.elapsed() >= PROGRESS_INTERVAL {
            self.flush().await;
        }
    }

    pub(crate) fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Between two steps: ends a scan that was asked to stop.
    pub(crate) fn go_on(&self) -> Result<(), String> {
        if self.stopped() { Err(CANCELLED.into()) } else { Ok(()) }
    }

    async fn flush(&mut self) {
        if !self.stopped() && self.job.status == "running" && db::cancel_requested(self.pool, self.job.id).await.unwrap_or(false) {
            self.cancelled.store(true, Ordering::Relaxed);
        }
        if let Err(err) = db::save(self.pool, &self.job).await {
            tracing::warn!(job_id = %self.job.id, %err, "failed to save scan progress");
        }
        // No receivers is normal (no admin connected).
        let _ = self.state.events.send(ServerEvent::ScanProgress {
            job: self.job.clone(),
        });
        self.last_flush = Instant::now();
    }
}

fn clamp(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

async fn run_job(state: SharedState, pool: PgPool, job: ScanJob) {
    let started = Instant::now();
    tracing::info!(job_id = %job.id, library_id = %job.library_id, "library scan started");
    let state = &state;
    let pool = &pool;
    let mut progress = Progress {
        state,
        pool,
        job,
        last_flush: Instant::now(),
        cancelled: Arc::default(),
    };
    progress.flush().await;

    // Faza 46: a removal in this library finishes first.
    while crate::files::library_busy(progress.job.library_id) {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    let outcome = execute(&mut progress).await;
    let job = &mut progress.job;
    match &outcome {
        Ok(()) => {
            job.status = "completed".into();
            job.phase = "done".into();
            job.phase_done = job.phase_total;
        }
        Err(error) if error == CANCELLED => job.status = "cancelled".into(),
        Err(error) => {
            job.status = "failed".into();
            job.error = Some(error.clone());
        }
    }
    job.finished_at = Some(Utc::now());
    if job.status == "completed"
        && let Err(err) = db::first_scan_done(pool, job.library_id).await
    {
        tracing::warn!(%err, "could not note the library's first scan");
    }
    progress.flush().await;
    // New or changed files: the trickplay worker takes over (it skips
    // whatever already has current thumbnails).
    state.trickplay_wakeup.notify_one();
    // Faza 49: the statistics' formats and the grids' small posters are
    // ready before anybody asks for them.
    if let Err(err) = lisek_db::analytics::library::count_formats(pool, progress.job.library_id).await {
        tracing::warn!(%err, "counting the library's formats failed");
    }
    crate::images::POSTERS_CHANGED.notify_one();
    // Removed films can leave a collection empty.
    crate::metadata_enrichment::prune_collections(pool, &crate::state::config_dir()).await;
    // Removed files leave their scene thumbnails behind.
    crate::details::sweep_chapter_images(pool).await;

    if let Err(err) = db::prune_finished(pool, KEEP_FINISHED_DAYS).await {
        tracing::warn!(%err, "failed to prune old scan jobs");
    }

    let job = &progress.job;
    tracing::info!(
        job_id = %job.id,
        library_id = %job.library_id,
        status = %job.status,
        error = ?job.error,
        files_found = job.files_found,
        movies_found = job.movies_found,
        episodes_found = job.episodes_found,
        unrecognized = job.unrecognized,
        metadata_matched = job.metadata_matched,
        images_saved = job.images_saved,
        probed = job.probed,
        probe_failed = job.probe_failed,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "library scan finished"
    );
}

/// Polls `counter` into the job's progress until `task` finishes.
async fn drive<T>(
    progress: &mut Progress<'_>,
    counter: &AtomicUsize,
    mut task: tokio::task::JoinHandle<T>,
) -> Result<T, String> {
    loop {
        tokio::select! {
            result = &mut task => {
                return result.map_err(|err| {
                    tracing::error!(job_id = %progress.job.id, %err, "scan step crashed");
                    "scan_task_failed".to_string()
                });
            }
            _ = tokio::time::sleep(PROGRESS_INTERVAL) => {
                progress.tick(counter.load(Ordering::Relaxed)).await;
                if progress.stopped() {
                    // A folder walk runs out by itself; a database step ends
                    // at its next statement.
                    task.abort();
                    return Err(CANCELLED.into());
                }
            }
        }
    }
}

async fn execute(progress: &mut Progress<'_>) -> Result<(), String> {
    let pool = progress.pool.clone();
    let library_id = progress.job.library_id;
    let library = lisek_db::get_library(&pool, library_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("library_not_found")?;
    let library_type = lisek_library::LibraryType::from_db_str(&library.library_type)
        .ok_or("invalid_library_type")?;
    let job_id = progress.job.id;
    // Faza 28: audio and book libraries have their own scanners.
    match library_type {
        lisek_library::LibraryType::Music => return crate::music::scan(progress, &library).await,
        lisek_library::LibraryType::Audiobooks => return crate::audiobooks::scan(progress, &library).await,
        lisek_library::LibraryType::Ebooks => return crate::ebooks::scan(progress, &library).await,
        _ => {}
    }

    // 1. Walk the disk on a blocking thread.
    tracing::info!(%job_id, roots = ?library.root_paths, library_type = %library.library_type, "scan: walking folders");
    progress.phase("walking", 0).await;
    let found = Arc::new(AtomicUsize::new(0));
    let walk = {
        let found = found.clone();
        let roots = library.root_paths.clone();
        let now_year = Utc::now().year();
        tokio::task::spawn_blocking(move || {
            for root in &roots {
                if !std::path::Path::new(root).is_dir() {
                    tracing::warn!(%job_id, root = %root, "library folder is missing or not a folder");
                }
            }
            let walked = lisek_library::scan_library_with_progress(&roots, library_type, now_year, |n| {
                found.store(n, Ordering::Relaxed)
            });
            let unplaced = unplaced(&roots, &walked, library_type, now_year);
            (walked, unplaced)
        })
    };
    let (walked, unplaced) = drive(progress, &found, walk).await?;
    progress.go_on()?;
    // Faza 46: uploads still in progress, temporary names and excluded paths
    // wait; files replaced in place are noted (their derived data goes).
    let settings = crate::files::settings(&pool).await;
    let excluded: std::collections::HashSet<String> = lisek_db::files::excluded_paths(&pool, library_id).await.unwrap_or_default().into_iter().collect();
    let now = Utc::now();
    let mut uploading = Vec::new();
    // A file changed within `stable_seconds` may still be copying: it is
    // looked at twice, a moment apart. Still growing (size or time moves)
    // means it waits, and a scan comes back for it on its own.
    let mut fresh = Vec::new();
    let mut results: Vec<lisek_library::ScanResult> = Vec::with_capacity(walked.len());
    for r in walked {
        let (path, facts) = match &r {
            lisek_library::ScanResult::Movie(m) => (&m.file_path, Some(&m.file)),
            lisek_library::ScanResult::Episode(e) => (&e.file_path, Some(&e.file)),
            lisek_library::ScanResult::Unrecognized(p) => (p, None),
        };
        let text = path.to_string_lossy();
        if excluded.contains(text.as_ref()) {
            continue;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if crate::files::missing::is_temporary(&name, &settings.temp_suffixes) {
            continue;
        }
        let modified = facts.and_then(|f| f.modified).map(chrono::DateTime::<Utc>::from);
        if crate::files::missing::settled(modified, now, i64::from(settings.stable_seconds)) {
            results.push(r);
        } else {
            let seen = (facts.and_then(|f| f.size_bytes), facts.and_then(|f| f.modified));
            fresh.push((r, seen.0, seen.1));
        }
    }
    if !fresh.is_empty() {
        tokio::time::sleep(crate::files::missing::growth_probe(settings.stable_seconds)).await;
        for (r, size, modified) in fresh {
            let path = match &r {
                lisek_library::ScanResult::Movie(m) => m.file_path.clone(),
                lisek_library::ScanResult::Episode(e) => e.file_path.clone(),
                lisek_library::ScanResult::Unrecognized(p) => p.clone(),
            };
            let again = tokio::fs::metadata(&path).await.ok();
            let still = again.as_ref().is_some_and(|m| Some(m.len()) == size && m.modified().ok() == modified);
            if still {
                results.push(r);
            } else {
                uploading.push(path.to_string_lossy().into_owned());
            }
        }
    }
    crate::files::set_uploading(&library.root_paths, uploading.clone(), now);
    if !uploading.is_empty() {
        tracing::info!(%job_id, files = uploading.len(), "scan: files still being uploaded wait for the next scan");
        let state = progress.state.clone();
        let wait = std::time::Duration::from_secs(u64::from(settings.stable_seconds.max(10)) + 5);
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            if let Some(pool) = state.pool()
                && let Ok((_, true)) = db::enqueue(&pool, library_id, None).await
            {
                state.scan_wakeup.notify_one();
            }
        });
    }
    type Facts = (Uuid, Option<i64>, Option<chrono::DateTime<Utc>>);
    let before: std::collections::HashMap<String, Facts> = lisek_db::files::file_facts(&pool, library_id)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(id, path, size, modified)| (path, (id, size, modified)))
        .collect();
    let changed: Vec<Uuid> = results
        .iter()
        .filter_map(|r| {
            let (path, facts) = match r {
                lisek_library::ScanResult::Movie(m) => (&m.file_path, &m.file),
                lisek_library::ScanResult::Episode(e) => (&e.file_path, &e.file),
                lisek_library::ScanResult::Unrecognized(_) => return None,
            };
            let (id, size, modified) = before.get(path.to_string_lossy().as_ref())?;
            let new_size = facts.size_bytes.and_then(|s| i64::try_from(s).ok());
            let new_modified = facts.modified.map(|t| chrono::DateTime::<Utc>::from(t).timestamp());
            (size.is_some() && new_size.is_some() && (*size != new_size || modified.map(|m| m.timestamp()) != new_modified)).then_some(*id)
        })
        .collect();
    drop(before);
    let results = Arc::new(results);
    progress.job.files_found = clamp(results.len());
    tracing::info!(%job_id, files = results.len(), "scan: saving to the database");

    // 2. Persist in batches.
    let recognized = results
        .iter()
        .filter(|r| !matches!(r, lisek_library::ScanResult::Unrecognized(_)))
        .count();
    progress.phase("saving", recognized).await;
    let saved = Arc::new(AtomicUsize::new(0));
    let persist = {
        let saved = saved.clone();
        let results = results.clone();
        let pool = pool.clone();
        tokio::spawn(async move {
            lisek_db::persist_scan_results_with_progress(&pool, library_id, &results, |n| {
                saved.store(n, Ordering::Relaxed)
            })
            .await
        })
    };
    let persisted = drive(progress, &saved, persist)
        .await?
        .map_err(|e| e.to_string())?;
    drop(results);
    if let Err(err) = lisek_db::health::set_unplaced(&pool, library_id, &unplaced).await {
        tracing::warn!(%job_id, %err, "scan: could not note the files nothing can be made of");
    }
    progress.job.movies_found = clamp(persisted.summary.movies_found);
    progress.job.episodes_found = clamp(persisted.summary.episodes_found);
    progress.job.unrecognized = clamp(persisted.summary.unrecognized);

    // 3. Metadata providers, before probing: posters are what users notice.
    tracing::info!(
        %job_id,
        movies = persisted.summary.movies_found,
        episodes = persisted.summary.episodes_found,
        unrecognized = persisted.summary.unrecognized,
        to_enrich = persisted.enrich_targets.len(),
        "scan: fetching metadata"
    );
    // Concerts have no film provider: their name and NFO are the metadata.
    if library_type != lisek_library::LibraryType::Concerts {
        enrich(progress, &library, &persisted.enrich_targets).await?;
    }

    // 4. ffprobe for new or changed files.
    tracing::info!(%job_id, to_probe = persisted.probe_targets.len(), "scan: analysing streams (ffprobe)");
    progress.go_on()?;
    probe(progress, persisted.probe_targets).await;

    // Faza 46: files replaced in place lose their old thumbnails; files gone
    // are checked (two checks, never a whole unavailable folder); new files
    // fulfil waiting re-uploads.
    if !changed.is_empty() {
        tracing::info!(%job_id, files = changed.len(), "scan: files replaced in place (users' data kept)");
        let _ = lisek_db::files::forget_derived(&pool, &changed).await;
        crate::files::remove::forget_artwork_derived(&changed).await;
        let _ = lisek_db::dashboard::audit(&pool, None, "Lisek", "file_replaced", None, &serde_json::json!({"items": changed.len()}), Some("ok")).await;
    }
    progress.go_on()?;
    crate::files::check::after_scan(&pool, library_id).await;
    let fulfilled = crate::files::reupload::after_scan(&pool, library_id, &changed, Utc::now()).await;
    if fulfilled > 0 {
        tracing::info!(%job_id, fulfilled, "scan: re-uploads fulfilled");
    }
    // Faza 51: duplicates, unrecognised titles, unreadable files, odd names.
    crate::library_health::after_scan(progress.state, &pool, library_id, &library.library_type, &persisted.new_series).await;
    Ok(())
}

/// Faza 51: what the panel lists as names nothing can be made of: files of a
/// series library without a season or episode, and folders with nothing in
/// them the library takes.
fn unplaced(roots: &[String], results: &[lisek_library::ScanResult], library_type: lisek_library::LibraryType, now_year: i32) -> Vec<(String, &'static str)> {
    use lisek_library::ScanResult;
    use lisek_library::scanner::{idle_folders, unplaced_reason};
    let paths: Vec<&std::path::Path> = results
        .iter()
        .map(|r| match r {
            ScanResult::Movie(m) => m.file_path.as_path(),
            ScanResult::Episode(e) => e.file_path.as_path(),
            ScanResult::Unrecognized(p) => p.as_path(),
        })
        .collect();
    let mut out: Vec<(String, &'static str)> = idle_folders(roots, &paths).into_iter().map(|p| (p.to_string_lossy().into_owned(), "empty_folder")).collect();
    for result in results {
        if let ScanResult::Unrecognized(path) = result {
            let reason = if library_type == lisek_library::LibraryType::TvShows { unplaced_reason(path, now_year) } else { "no_episode_number" };
            out.push((path.to_string_lossy().into_owned(), reason));
        }
    }
    out
}

async fn enrich(
    progress: &mut Progress<'_>,
    library: &lisek_core::Library,
    targets: &[(Uuid, lisek_db::EnrichTarget, PathBuf, Option<String>)],
) -> Result<(), String> {
    let pool = progress.pool.clone();
    let global = crate::provider_registry::enabled_provider_keys(&pool, &progress.state.secrets)
        .await
        .map_err(|e| e.to_string())?;
    // A library can override the admin's global priority order for its own
    // item type; a provider disabled since that order was saved drops out.
    let item_type = item_type_for_library(&library.library_type);
    let library_order = lisek_db::get_library_provider_order(&pool, library.id, item_type)
        .await
        .map_err(|e| e.to_string())?;
    let providers = apply_provider_order(global, library_order.as_deref());
    if providers.is_empty() {
        tracing::warn!(
            library_id = %library.id,
            "no enabled/configured metadata provider — skipping enrichment for this scan; \
             set an API key for at least one provider under Admin Panel \u{2192} Plugins"
        );
        return Ok(());
    }
    if targets.is_empty() {
        return Ok(());
    }

    // Metadata is fetched in the server's default language (Faza 19), not
    // in the UI language of whoever queued the scan.
    let language = lisek_db::profiles::default_language(&pool)
        .await
        .unwrap_or_else(|_| "en".to_owned());
    let http = crate::http_client::pictures();
    let config_dir = crate::state::config_dir();

    // Faza 41: several items at once (`enrich_parallelism`), each provider
    // within its shared request budget (`provider_limits`). Items that share
    // lookups (the episodes of one series) stay together, in order, in one
    // worker with its own cache, so nothing is asked twice; different films
    // and series go to different workers.
    let workers = plan_workers(targets, enrich_parallelism());
    progress.phase("enriching", targets.len()).await;
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<metadata_enrichment::EnrichOutcome>();
    let stop = progress.cancelled.clone();
    let run_workers = futures_util::future::join_all(workers.into_iter().map(|list| {
        let (sender, stop) = (sender.clone(), stop.clone());
        let (pool, http, config_dir, providers, language) = (&pool, &http, &config_dir, &providers, &language);
        async move {
            let mut cache = EnrichCache::default();
            for index in list {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let (item_id, target, file_path, forced_provider) = &targets[index];
                tracing::debug!(%item_id, ?target, file = %file_path.display(), "scan: enriching item");
                let outcome = metadata_enrichment::enrich_item_cached(
                    &mut cache,
                    pool,
                    http,
                    config_dir,
                    providers,
                    *item_id,
                    target,
                    file_path,
                    library.save_metadata_in_media_folder,
                    language,
                    forced_provider.as_deref(),
                )
                .await;
                let _ = sender.send(outcome);
            }
        }
    }));
    drop(sender);
    let count = async {
        let mut done = 0;
        while let Some(outcome) = receiver.recv().await {
            done += 1;
            progress.job.metadata_matched += i32::from(outcome.matched);
            progress.job.images_saved += i32::from(outcome.image_saved);
            progress.tick(done).await;
        }
    };
    tokio::join!(run_workers, count);
    Ok(())
}

/// Items enriched at once: `LISEK_ENRICH_PARALLELISM` (1-8), default 4.
pub(crate) fn enrich_parallelism() -> usize {
    std::env::var("LISEK_ENRICH_PARALLELISM")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map_or(4, |n| n.clamp(1, 8))
}

/// Splits the items over `workers`: the episodes of one series (same
/// lookup) in one group, kept in scan order; groups go, largest first, to
/// the least loaded worker. Deterministic for the same input.
pub(crate) fn plan_workers(
    targets: &[(Uuid, lisek_db::EnrichTarget, PathBuf, Option<String>)],
    workers: usize,
) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut by_key: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (index, (item_id, target, _, forced)) in targets.iter().enumerate() {
        let key = match target {
            lisek_db::EnrichTarget::Series { title, .. } => format!("s:{}:{}", title.to_lowercase(), forced.as_deref().unwrap_or("")),
            lisek_db::EnrichTarget::Movie { .. } => format!("m:{item_id}"),
        };
        let group = *by_key.entry(key).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[group].push(index);
    }
    let workers = workers.max(1).min(groups.len().max(1));
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|&g| (std::cmp::Reverse(groups[g].len()), groups[g][0]));
    let mut plan: Vec<Vec<usize>> = vec![Vec::new(); workers];
    for g in order {
        let lightest = (0..workers).min_by_key(|&w| (plan[w].len(), w)).unwrap_or(0);
        plan[lightest].extend(&groups[g]);
    }
    plan.retain(|w| !w.is_empty());
    plan
}

type ProbeResult = (Uuid, Result<MediaProbe, String>);

async fn probe(progress: &mut Progress<'_>, targets: Vec<(Uuid, PathBuf)>) {
    if targets.is_empty() {
        return;
    }
    let pool = progress.pool.clone();
    let settings = match lisek_db::playback::settings(&pool).await {
        Ok(settings) => Arc::new(settings),
        Err(err) => {
            tracing::warn!(%err, "cannot read playback settings; skipping ffprobe for this scan");
            return;
        }
    };

    progress.phase("probing", targets.len()).await;
    let mut pending = targets.into_iter();
    let mut running: JoinSet<ProbeResult> = JoinSet::new();
    let mut done = 0usize;
    let spawn = |running: &mut JoinSet<ProbeResult>, (id, path): (Uuid, PathBuf)| {
        tracing::debug!(item_id = %id, file = %path.display(), "scan: probing file");
        let settings = settings.clone();
        running.spawn(async move {
            (id, lisek_playback::transcode::probe_media(&path, &settings).await)
        });
    };
    for target in pending.by_ref().take(PROBE_CONCURRENCY) {
        spawn(&mut running, target);
    }

    while let Some(joined) = running.join_next().await {
        let (item_id, result) = match joined {
            Ok(done) => done,
            Err(err) => {
                tracing::error!(%err, "ffprobe task crashed");
                continue;
            }
        };
        match result {
            Ok(probe) => match lisek_db::streams::save_probe(&pool, item_id, &probe, None).await {
                Ok(()) => progress.job.probed += 1,
                Err(err) => tracing::warn!(%item_id, %err, "failed to store probe result"),
            },
            Err(reason) if reason == "ffprobe_unavailable" => {
                // A configuration problem, not a property of the file: do not
                // mark anything, playback will probe lazily once fixed.
                tracing::warn!(
                    "ffprobe is not available (Admin Panel \u{2192} Playback); \
                     skipping stream analysis for this scan"
                );
                running.abort_all();
                return;
            }
            Err(reason) => {
                progress.job.probe_failed += 1;
                if let Err(err) = lisek_db::streams::save_probe_error(&pool, item_id, &reason).await {
                    tracing::warn!(%item_id, %err, "failed to record probe error");
                }
            }
        }
        done += 1;
        progress.tick(done).await;
        if progress.stopped() {
            continue;
        }
        if let Some(next) = pending.next() {
            spawn(&mut running, next);
        }
    }
}

#[cfg(test)]
mod enrich_plan_tests {
    use super::*;
    use lisek_db::EnrichTarget;

    fn movie(n: u128) -> (Uuid, EnrichTarget, PathBuf, Option<String>) {
        (Uuid::from_u128(n), EnrichTarget::Movie { title: format!("Film {n}"), year: None }, PathBuf::from(format!("/f/{n}.mkv")), None)
    }

    fn episode(n: u128, series: &str) -> (Uuid, EnrichTarget, PathBuf, Option<String>) {
        (Uuid::from_u128(n), EnrichTarget::Series { title: series.into(), year: None }, PathBuf::from(format!("/s/{series}/{n}.mkv")), None)
    }

    #[test]
    fn one_series_stays_in_one_worker_in_order_and_every_item_is_planned_once() {
        let mut targets = vec![movie(1), episode(2, "Lis"), movie(3), episode(4, "Lis"), episode(5, "Las"), episode(6, "lis"), movie(7)];
        targets.extend((10..20).map(movie));
        let plan = plan_workers(&targets, 4);
        assert_eq!(plan.len(), 4);
        let mut all: Vec<usize> = plan.iter().flatten().copied().collect();
        all.sort();
        assert_eq!(all, (0..targets.len()).collect::<Vec<_>>(), "each item once");
        let lis: Vec<&Vec<usize>> = plan.iter().filter(|w| w.contains(&1)).collect();
        assert_eq!(lis.len(), 1);
        let positions: Vec<usize> = lis[0].iter().copied().filter(|i| [1, 3, 5].contains(i)).collect();
        assert_eq!(positions, vec![1, 3, 5], "one series, one worker, scan order (title case ignored)");
        assert_eq!(plan, plan_workers(&targets, 4), "deterministic");
        // Sizes stay close.
        let sizes: Vec<usize> = plan.iter().map(Vec::len).collect();
        assert!(sizes.iter().max().unwrap() - sizes.iter().min().unwrap() <= 3, "{sizes:?}");
        // One worker: every item in it.
        let single = plan_workers(&targets, 1);
        assert_eq!((single.len(), single[0].len()), (1, targets.len()));
        assert!(plan_workers(&[], 4).is_empty());
    }
}
