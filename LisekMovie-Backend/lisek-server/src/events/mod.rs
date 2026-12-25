//! Faza 52: the event stream. The database's triggers write every raw change
//! into `event_queue` inside the transaction of the change; the assembler
//! here turns them into events a person or a program can use.
//!
//! - What belongs together becomes one event: the episodes of a series, a
//!   library's many new titles (a summary past `summary_over`), a series of
//!   records. A group is closed `window_seconds` after its last change.
//! - New titles wait for their details (title, description, poster), at most
//!   `details_wait_seconds`.
//! - One round ([`assemble`]) is one transaction under one lock: the events,
//!   the deliveries to the targets and the removal of the raw rows happen
//!   together or not at all. After a restart the next round finds whatever
//!   was waiting.
//!
//! [`view`] is what a key or a target may see of an event, [`api`] the
//! endpoints.

pub mod api;
mod games;
mod media;
mod other;
pub mod view;

use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use lisek_db::events as db;
use lisek_db::events::{NewEvent, Raw, Settings};
use lisek_db::{DbError, PgConnection, PgPool};

use tokio::sync::watch;
use uuid::Uuid;

use crate::state::SharedState;

pub use other::update_found;
#[cfg(test)]
pub use other::{watch_folders, weekly};

/// How often the queue is looked at.
const ROUND: Duration = Duration::from_secs(4);

/// The newest event's id: open streams and the sender of messages wake up
/// when it changes.
pub static NEWEST: LazyLock<watch::Sender<i64>> = LazyLock::new(|| watch::Sender::new(0));

/// One round of the assembler.
struct Round<'a> {
    tx: &'a mut PgConnection,
    now: DateTime<Utc>,
    settings: Settings,
    timezone: String,
    out: Vec<NewEvent>,
    /// Queue rows that are done with.
    done: Vec<i64>,
    /// What this round announces, for `event_seen`.
    seen: HashSet<String>,
}

impl Round<'_> {
    /// Nothing new for a whole window, or the group has waited long enough.
    fn closed(&self, first: DateTime<Utc>, last: DateTime<Utc>) -> bool {
        let window = TimeDelta::seconds(i64::from(self.settings.window_seconds));
        let longest = window * 5;
        self.now - last >= window || self.now - first >= longest
    }

    fn waited(&self, first: DateTime<Utc>, seconds: i64) -> bool {
        self.now - first >= TimeDelta::seconds(seconds)
    }

    fn finish(&mut self, rows: &[&Raw]) {
        self.done.extend(rows.iter().map(|r| r.id));
    }

    /// Those of `keys` announced neither before nor in this round.
    async fn unseen(&mut self, keys: Vec<String>) -> Result<HashSet<String>, DbError> {
        let before = db::seen(self.tx, &keys).await?;
        Ok(keys.into_iter().filter(|k| !before.contains(k) && !self.seen.contains(k)).collect())
    }
}

/// Rows by library, in the order of the first row of each.
fn by_library<'a>(rows: &[&'a Raw]) -> Vec<(Uuid, Vec<&'a Raw>)> {
    let mut out: Vec<(Uuid, Vec<&Raw>)> = Vec::new();
    for r in rows {
        let Some(library) = r.library_id else { continue };
        match out.iter_mut().find(|(l, _)| *l == library) {
            Some((_, list)) => list.push(r),
            None => out.push((library, vec![r])),
        }
    }
    out
}

/// When the first and the last of these rows were written.
fn span(rows: &[&Raw]) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    Some((rows.iter().map(|r| r.created_at).min()?, rows.iter().map(|r| r.created_at).max()?))
}

/// One round: turns what is ready in the queue into events, as of `now`.
/// Returns the new events.
pub async fn assemble(pool: &PgPool, now: DateTime<Utc>) -> Result<Vec<db::Event>, DbError> {
    if !db::waiting(pool).await? {
        return Ok(Vec::new());
    }
    let timezone = crate::analytics::timezone(pool).await;
    let mut tx = pool.begin().await?;
    if !db::lock(&mut tx).await? {
        return Ok(Vec::new());
    }
    let settings = db::settings(&mut *tx).await?;
    let queue = db::queue(&mut tx).await?;
    let mut round = Round { tx: &mut tx, now, settings, timezone, out: Vec::new(), done: Vec::new(), seen: HashSet::new() };
    let of = |kinds: &[&str]| queue.iter().filter(|r| kinds.contains(&r.kind.as_str())).collect::<Vec<&Raw>>();
    media::added(&mut round, &of(&["added", "shelf_added"])).await?;
    media::first_scans(&mut round, &of(&["first_scan"])).await?;
    media::reuploaded(&mut round, &of(&["reuploaded"])).await?;
    media::availability(&mut round, &of(&["missing", "restored"])).await?;
    other::scans(&mut round, &of(&["scan"]), &of(&["tally"])).await?;
    other::issues(&mut round, &of(&["issue"])).await?;
    other::storage(&mut round, &of(&["storage"])).await?;
    other::reports(&mut round, &of(&["report"])).await?;
    other::server(&mut round, &of(&["update", "health", "weekly"])).await?;
    games::scores(&mut round, &of(&["score"])).await?;
    games::achievements(&mut round, &of(&["achievement"])).await?;
    let Round { out, done, seen, .. } = round;
    let mut events = Vec::with_capacity(out.len());
    for e in &out {
        events.push(db::insert(&mut tx, e, now).await?);
    }
    crate::notify::enqueue(&mut tx, pool, &events).await?;
    if !seen.is_empty() {
        db::mark_seen(&mut tx, &seen.into_iter().collect::<Vec<_>>()).await?;
    }
    if !done.is_empty() {
        db::unqueue(&mut tx, &done).await?;
    }
    tx.commit().await?;
    if let Some(last) = events.last() {
        NEWEST.send_replace(last.id);
    }
    Ok(events)
}

/// The background worker: rounds, folders that stop answering, the
/// server's health, old events.
pub async fn run(state: SharedState) {
    let mut turn = 0u64;
    loop {
        tokio::time::sleep(ROUND).await;
        let Some(pool) = state.pool() else { continue };
        if turn.is_multiple_of(15)
            && let Err(err) = other::watch_folders(&pool).await
        {
            tracing::debug!(%err, "library folders were not checked");
        }
        if turn % 150 == 10 {
            other::watch_health(&pool).await;
            if let Err(err) = other::weekly(&pool, Utc::now()).await {
                tracing::warn!(%err, "the weekly digest was not made");
            }
        }
        match assemble(&pool, Utc::now()).await {
            Ok(events) if !events.is_empty() => tracing::debug!(count = events.len(), "events"),
            Ok(_) => {}
            Err(err) => tracing::warn!(%err, "events were not put together, trying again"),
        }
        if turn % 900 == 5 {
            match db::settings(&pool).await {
                Ok(s) => {
                    if let Err(err) = db::prune(&pool, s.retention_days).await {
                        tracing::warn!(%err, "old events were not removed");
                    }
                }
                Err(err) => tracing::warn!(%err, "event settings could not be read"),
            }
        }
        turn += 1;
    }
}
