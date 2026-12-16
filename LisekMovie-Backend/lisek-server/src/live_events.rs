//! Faza 41: database notices turned into server events for the open
//! notification sockets (`browser_notifications.rs`): a deleted session
//! (logout, a disabled account, a password change, a revoked device) closes
//! that session's sockets at once; new items are announced at once. Item
//! notices are merged: at most one event a second, however big the scan.

use std::time::Duration;

use lisek_db::live::{LiveEvent, listen};
use tokio::time::Instant;

use crate::state::{ServerEvent, SharedState};

/// The shortest gap between two "new items" events.
const ITEMS_GAP: Duration = Duration::from_secs(1);

pub async fn run(state: SharedState) {
    loop {
        let Some(pool) = state.pool() else {
            // Setup mode: the pool comes with the First-Run Wizard.
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        };
        let mut listener = match listen(&pool).await {
            Ok(listener) => listener,
            Err(error) => {
                tracing::debug!(%error, "live events: cannot listen yet");
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
        };
        // Notices sent while nobody listened (the first seconds after the
        // wizard, a dropped connection) are lost: the sockets check for new
        // items once, now, so a quick first scan is still announced at once.
        let _ = state.events.send(ServerEvent::ItemsAdded);
        let mut last_items = Some(Instant::now());
        let mut pending_items = false;
        loop {
            let wait = match (pending_items, last_items) {
                (true, Some(at)) => (at + ITEMS_GAP).saturating_duration_since(Instant::now()),
                _ => Duration::from_secs(3600),
            };
            tokio::select! {
                notice = listener.next() => match notice {
                    Ok(LiveEvent::SessionGone(user_id)) => {
                        let _ = state.events.send(ServerEvent::SessionsRevoked { user_id });
                    }
                    Ok(LiveEvent::ItemsAdded) => {
                        if last_items.is_some_and(|at| at.elapsed() < ITEMS_GAP) {
                            pending_items = true;
                        } else {
                            last_items = Some(Instant::now());
                            let _ = state.events.send(ServerEvent::ItemsAdded);
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "live events: the database listener stopped; listening again");
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        break;
                    }
                },
                _ = tokio::time::sleep(wait), if pending_items => {
                    pending_items = false;
                    last_items = Some(Instant::now());
                    let _ = state.events.send(ServerEvent::ItemsAdded);
                }
            }
        }
    }
}
