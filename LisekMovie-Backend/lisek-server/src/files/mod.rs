//! Faza 46: file management. Removing items (from Lisek, from the disk),
//! re-uploads ("Zreuploadowano"), missing files and their self-healing,
//! uploads still in progress.
//!
//! - `paths`: which paths may ever be deleted (and how).
//! - `plan`: what a removal will do (read-only, a `plan_id`).
//! - `remove`: doing it (locks, files first, then the rows, then the rest).
//! - `reupload`: matching new files to what is awaited.
//! - `missing`: the missing-file state machine, the mass-alarm guard,
//!   uploads in progress.
//! - `check`: checking files (scans, a schedule, the button, playback).
//! - `api`: the administrator's endpoints.

pub mod api;
pub mod check;
#[cfg(test)]
mod db_tests;
pub mod missing;
pub mod paths;
pub mod plan;
pub mod remove;
pub mod reupload;

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

/// Libraries with a removal in progress (one at a time per library).
static BUSY: LazyLock<Mutex<HashSet<Uuid>>> = LazyLock::new(Default::default);

/// Holds a library for one operation; released when dropped.
pub struct LibraryLock(Uuid);

impl Drop for LibraryLock {
    fn drop(&mut self) {
        if let Ok(mut b) = BUSY.lock() {
            b.remove(&self.0);
        }
    }
}

/// Takes the library, or None when another operation holds it.
pub fn lock_library(id: Uuid) -> Option<LibraryLock> {
    let mut b = BUSY.lock().ok()?;
    b.insert(id).then_some(LibraryLock(id))
}

pub fn library_busy(id: Uuid) -> bool {
    BUSY.lock().map(|b| b.contains(&id)).unwrap_or(false)
}

/// A library folder that cannot be trusted right now (P4).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StorageAlert {
    pub library_id: Uuid,
    pub library_name: String,
    pub root: String,
    /// `folder_unavailable` or `mass_missing`.
    pub kind: String,
    /// Files not found at the last check (mass_missing).
    pub absent: usize,
    pub total: usize,
    pub since: DateTime<Utc>,
    pub checked_at: DateTime<Utc>,
}

static ALERTS: LazyLock<Mutex<HashMap<String, StorageAlert>>> = LazyLock::new(Default::default);

pub fn alerts() -> Vec<StorageAlert> {
    let mut list: Vec<StorageAlert> = ALERTS.lock().map(|a| a.values().cloned().collect()).unwrap_or_default();
    list.sort_by(|a, b| a.root.cmp(&b.root));
    list
}

pub(crate) fn raise_alert(mut alert: StorageAlert) {
    if let Ok(mut a) = ALERTS.lock() {
        if let Some(old) = a.get(&alert.root) {
            alert.since = old.since;
        } else {
            tracing::warn!(root = %alert.root, kind = %alert.kind, absent = alert.absent, total = alert.total, "library folder unavailable: files are not marked missing");
        }
        a.insert(alert.root.clone(), alert);
    }
}

pub(crate) fn clear_alert(root: &str) {
    if let Ok(mut a) = ALERTS.lock()
        && a.remove(root).is_some()
    {
        tracing::info!(%root, "library folder is back");
    }
}

/// Uploads not finished at the last scan (shown as "Trwa wgrywanie").
static UPLOADING: LazyLock<Mutex<HashMap<String, DateTime<Utc>>>> = LazyLock::new(Default::default);

pub fn uploading() -> Vec<(String, DateTime<Utc>)> {
    let mut v: Vec<(String, DateTime<Utc>)> = UPLOADING.lock().map(|u| u.iter().map(|(k, v)| (k.clone(), *v)).collect()).unwrap_or_default();
    v.sort();
    v
}

pub(crate) fn set_uploading(library: &[String], seen: Vec<String>, now: DateTime<Utc>) {
    if let Ok(mut u) = UPLOADING.lock() {
        u.retain(|path, _| !library.iter().any(|root| path.starts_with(root.as_str())));
        for p in seen {
            u.insert(p, now);
        }
    }
}

type KeptSettings = Option<(std::time::Instant, lisek_db::files::FileSettings)>;
static KEPT_SETTINGS: LazyLock<Mutex<KeptSettings>> = LazyLock::new(Default::default);

/// The settings, kept 30 s (read by every scan and check).
pub async fn settings(pool: &lisek_db::PgPool) -> lisek_db::files::FileSettings {
    if let Ok(k) = KEPT_SETTINGS.lock()
        && let Some((at, s)) = k.as_ref()
        && at.elapsed() < Duration::from_secs(30)
    {
        return s.clone();
    }
    let s = lisek_db::files::settings(pool).await.unwrap_or_default();
    if let Ok(mut k) = KEPT_SETTINGS.lock() {
        *k = Some((std::time::Instant::now(), s.clone()));
    }
    s
}

/// After a save: the next read asks the database.
pub(crate) fn forget_settings() {
    if let Ok(mut k) = KEPT_SETTINGS.lock() {
        *k = None;
    }
}

/// Background work: re-upload windows (hourly) and the file check schedule.
pub async fn run(state: crate::state::SharedState) {
    tokio::time::sleep(Duration::from_secs(90)).await;
    let mut last_check: Option<DateTime<Utc>> = None;
    loop {
        if let Some(pool) = state.pool() {
            let now = Utc::now();
            match lisek_db::files::expire(&pool, now).await {
                Ok(expired) => {
                    for (group, title) in expired {
                        tracing::info!(%group, %title, "re-upload window ended: nothing kept");
                    }
                }
                Err(error) => tracing::warn!(%error, "re-upload expiry failed"),
            }
            let s = settings(&pool).await;
            let every = match s.check_schedule.as_str() {
                "hourly" => Some(chrono::Duration::hours(1)),
                "daily" => Some(chrono::Duration::hours(24)),
                _ => None,
            };
            if let Some(every) = every
                && last_check.is_none_or(|at| now - at >= every)
                && !check::running()
            {
                last_check = Some(now);
                check::start(state.clone(), check::Target::All, true);
            }
            if let Some(days) = s.auto_remove_days {
                remove::auto_remove(&state, &pool, days).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
}
