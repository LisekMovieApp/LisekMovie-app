//! Faza 41: notices from the database (`pg_notify`, migration 0045) for the
//! server's live events: a session deleted, new items announced.

use sqlx::postgres::PgListener;
use uuid::Uuid;

use crate::{DbError, PgPool};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveEvent {
    /// A session of this account was deleted.
    SessionGone(Uuid),
    /// New items were announced (`browser_notification_events`).
    ItemsAdded,
}

/// A connection listening on the server's channels.
#[derive(Debug)]
pub struct Listener(PgListener);

pub async fn listen(pool: &PgPool) -> Result<Listener, DbError> {
    let mut listener = PgListener::connect_with(pool).await?;
    listener.listen_all(["lisek_sessions", "lisek_items"]).await?;
    Ok(Listener(listener))
}

impl Listener {
    /// The next notice (reconnects by itself after a dropped connection).
    pub async fn next(&mut self) -> Result<LiveEvent, DbError> {
        loop {
            let notice = self.0.recv().await?;
            match notice.channel() {
                "lisek_items" => return Ok(LiveEvent::ItemsAdded),
                "lisek_sessions" => {
                    if let Ok(user) = notice.payload().parse() {
                        return Ok(LiveEvent::SessionGone(user));
                    }
                }
                _ => {}
            }
        }
    }
}
