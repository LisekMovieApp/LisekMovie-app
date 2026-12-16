//! Faza 41: one HTTP client for the server's own downloads (provider
//! artwork during scans and refreshes, "Fix match", people's photos):
//! a shared connection pool with keep-alive and TLS sessions instead of a
//! new client per scan, explicit time limits and LisekMovie's User-Agent.
//! Metadata providers keep their own clients (one instance per provider,
//! see `provider_registry`); webhooks keep theirs (fixed addresses, no
//! redirects, `lisek-notifications`).

use std::sync::OnceLock;
use std::time::Duration;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const TOTAL_TIMEOUT: Duration = Duration::from_secs(60);

pub fn user_agent() -> String {
    format!("LisekMovie/{} (+https://github.com/LisekMovieApp/LisekMovie-app)", env!("CARGO_PKG_VERSION"))
}

/// The shared client (cheap to clone: an `Arc` inside).
pub fn shared() -> reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent(user_agent())
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(TOTAL_TIMEOUT)
                .pool_max_idle_per_host(8)
                .pool_idle_timeout(Duration::from_secs(90))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
        .clone()
}
