//! Faza 49 (SEC-022): WebSockets that have not signed in yet.
//!
//! A socket used to take one of the 512 places before it said who it is, so
//! anonymous connections could keep everybody else's notifications out. Now
//! an unknown socket waits in a small separate room, few per address and for
//! a short time, and takes a real place only after its token was accepted.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode};

use crate::state::SharedState;

/// Sockets that may be waiting for their first frame.
pub const MAX_PENDING: usize = 32;
/// …from one address.
pub const MAX_PENDING_PER_ADDRESS: usize = 8;
/// How long the first frame may take.
pub const FIRST_FRAME: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Room(Mutex<HashMap<String, usize>>);

static ROOM: LazyLock<Arc<Room>> = LazyLock::new(Arc::default);

/// A place in the waiting room, given back when dropped.
pub struct Pending {
    room: Arc<Room>,
    address: String,
}

impl Room {
    pub fn enter(self: &Arc<Self>, address: String) -> Option<Pending> {
        let mut waiting = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if waiting.values().sum::<usize>() >= MAX_PENDING || waiting.get(&address).is_some_and(|n| *n >= MAX_PENDING_PER_ADDRESS) {
            return None;
        }
        *waiting.entry(address.clone()).or_default() += 1;
        Some(Pending { room: self.clone(), address })
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let mut waiting = self.room.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = waiting.get_mut(&self.address) {
            *n -= 1;
            if *n == 0 {
                waiting.remove(&self.address);
            }
        }
    }
}

/// Before the upgrade: 403 for a page of another site, 503 when too many
/// unknown sockets are waiting.
pub async fn admit(state: &SharedState, peer: SocketAddr, headers: &HeaderMap) -> Result<Pending, StatusCode> {
    // The browser's own word counts too: a reverse proxy may change `Host`.
    let own_page = headers.get("sec-fetch-site").is_some_and(|v| v == "same-origin");
    if !own_page && !crate::client_addr::origin_allowed(headers, crate::client_addr::cors_origins()) {
        return Err(StatusCode::FORBIDDEN);
    }
    let pool = state.pool().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let address = crate::client_addr::bucket(crate::clients::client_ip(&pool, peer.ip(), headers).await);
    ROOM.enter(address).ok_or(StatusCode::SERVICE_UNAVAILABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_address_cannot_fill_the_room() {
        let room = Arc::new(Room::default());
        let attacker: Vec<_> = (0..100).filter_map(|_| room.enter("203.0.113.9".into())).collect();
        assert_eq!(attacker.len(), MAX_PENDING_PER_ADDRESS);
        let guest = room.enter("192.0.2.1".into());
        assert!(guest.is_some());
        drop(attacker);
        assert!(room.enter("203.0.113.9".into()).is_some(), "places come back");
        drop(guest);
        let many: Vec<_> = (0..100).filter_map(|n| room.enter(format!("a{n}"))).collect();
        assert_eq!(many.len(), MAX_PENDING);
        drop(many);
        assert!(room.0.lock().unwrap().is_empty());
    }
}
