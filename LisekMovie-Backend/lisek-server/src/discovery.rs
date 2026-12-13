//! Faza 37: the server announces itself on the local network as
//! `_lisek._tcp` (mDNS / DNS-SD), so a TV or phone app can list servers
//! without typing an address.
//!
//! TXT record: `id` (server id), `name`, `version`, `api` (API level),
//! `path` (`/api`) and `scheme` (`http` unless `LISEK_DISCOVERY_SCHEME`
//! says `https`). The announced port is `LISEK_DISCOVERY_PORT`, else
//! `LISEK_PUBLIC_PORT`, else the port the server listens on — behind the
//! web app's proxy or a reverse proxy set one of those to the port people
//! actually open. On by default; the administrator turns it off in the
//! client settings, `LISEK_DISCOVERY=0` turns it off for good. A failure
//! (no multicast in a container) is logged and changes nothing else.

use std::sync::atomic::{AtomicU16, Ordering};

use mdns_sd::{ServiceDaemon, ServiceInfo};

use crate::state::SharedState;

pub const SERVICE_TYPE: &str = "_lisek._tcp.local.";

static LISTEN_PORT: AtomicU16 = AtomicU16::new(0);

/// The running announcement.
pub struct Announcer {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Drop for Announcer {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

fn disabled_by_env() -> bool {
    std::env::var("LISEK_DISCOVERY").is_ok_and(|v| matches!(v.trim(), "0" | "false" | "off" | "no"))
}

fn announced_port() -> u16 {
    ["LISEK_DISCOVERY_PORT", "LISEK_PUBLIC_PORT"]
        .iter()
        .find_map(|k| std::env::var(k).ok().and_then(|v| v.trim().parse().ok()))
        .unwrap_or_else(|| LISTEN_PORT.load(Ordering::Relaxed))
}

/// An mDNS instance name: letters, digits, spaces and dashes, 1..=40.
pub fn instance_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').take(40).collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() { "LisekMovie".to_owned() } else { cleaned.to_owned() }
}

/// Starts after the listener is bound.
pub async fn start(state: SharedState, port: u16) {
    LISTEN_PORT.store(port, Ordering::Relaxed);
    refresh(&state).await;
}

/// (Re)applies the setting: announce or stop.
pub async fn refresh(state: &SharedState) {
    let Some(pool) = state.pool() else { return };
    let settings = match lisek_db::devices::client_settings(&pool).await {
        Ok(s) => s,
        Err(_) => return,
    };
    let wanted = settings.discovery_enabled && !disabled_by_env() && announced_port() != 0;
    let mut current = state.discovery.lock().unwrap_or_else(|e| e.into_inner());
    // Dropping the old announcer unregisters it.
    *current = None;
    if !wanted {
        return;
    }
    let name = if settings.server_name.is_empty() { crate::clients::host_name() } else { settings.server_name.clone() };
    match announce(&name, &settings.server_id.to_string()) {
        Ok(announcer) => {
            tracing::info!(service = SERVICE_TYPE, port = announced_port(), "announcing the server on the local network");
            *current = Some(announcer);
        }
        Err(error) => tracing::warn!(%error, "local network announcement is not available"),
    }
}

fn announce(name: &str, server_id: &str) -> Result<Announcer, mdns_sd::Error> {
    let daemon = ServiceDaemon::new()?;
    let instance = instance_name(name);
    let host = format!("lisek-{}.local.", server_id.chars().filter(char::is_ascii_alphanumeric).take(12).collect::<String>());
    let scheme = if std::env::var("LISEK_DISCOVERY_SCHEME").is_ok_and(|v| v.trim() == "https") { "https" } else { "http" };
    let api = crate::clients::API_VERSION.to_string();
    let properties = [
        ("id", server_id),
        ("name", name),
        ("version", env!("CARGO_PKG_VERSION")),
        ("api", api.as_str()),
        ("path", "/api"),
        ("scheme", scheme),
    ];
    let info = ServiceInfo::new(SERVICE_TYPE, &instance, &host, "", announced_port(), &properties[..])?.enable_addr_auto();
    let fullname = info.get_fullname().to_owned();
    daemon.register(info)?;
    Ok(Announcer { daemon, fullname })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_names_are_safe() {
        assert_eq!(instance_name("Dom - Lisek"), "Dom - Lisek");
        assert_eq!(instance_name("<script>"), "script");
        assert_eq!(instance_name("..."), "LisekMovie");
        assert_eq!(instance_name(&"x".repeat(100)).len(), 40);
    }
}
