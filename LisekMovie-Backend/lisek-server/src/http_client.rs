//! Faza 41: one HTTP client for the server's own downloads (provider
//! artwork during scans and refreshes, "Fix match", people's photos):
//! a shared connection pool with keep-alive and TLS sessions instead of a
//! new client per scan, explicit time limits and LisekMovie's User-Agent.
//! Metadata providers keep their own clients (one instance per provider,
//! see `provider_registry`); messages have [`messages`] (Faza 52).

use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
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

/// Faza 50 (PSEC-003): the client for pictures whose address a metadata
/// provider gave. The address is data from outside, so it must not lead
/// into this machine or its network: names are resolved by [`PublicOnly`],
/// redirects are checked like the first address ([`picture_address_ok`])
/// and never go from https to http.
pub fn pictures() -> reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            let redirects = reqwest::redirect::Policy::custom(|attempt| {
                let downgraded = attempt.url().scheme() == "http" && attempt.previous().last().is_some_and(|p| p.scheme() == "https");
                if attempt.previous().len() > 5 || downgraded || !picture_address_ok(attempt.url().as_str()) {
                    attempt.error("redirect refused")
                } else {
                    attempt.follow()
                }
            });
            let builder = || {
                reqwest::Client::builder()
                    .user_agent(user_agent())
                    .connect_timeout(CONNECT_TIMEOUT)
                    .timeout(TOTAL_TIMEOUT)
                    .pool_max_idle_per_host(8)
                    .pool_idle_timeout(Duration::from_secs(90))
            };
            builder()
                .redirect(redirects)
                .dns_resolver(Arc::new(PublicOnly))
                .build()
                .unwrap_or_else(|_| shared())
        })
        .clone()
}

/// Faza 52: the clients for messages to addresses an administrator typed
/// (`outbound::post`): one for public addresses, one that also reaches the
/// local network. Names are checked when a connection is made; redirects are
/// followed, and checked, by the caller; no proxy, which would resolve names
/// by itself.
pub fn messages(allow_local: bool) -> reqwest::Client {
    static PUBLIC: OnceLock<reqwest::Client> = OnceLock::new();
    static LOCAL: OnceLock<reqwest::Client> = OnceLock::new();
    if allow_local { &LOCAL } else { &PUBLIC }
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent(user_agent())
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(TOTAL_TIMEOUT)
                .pool_max_idle_per_host(2)
                .pool_idle_timeout(Duration::from_secs(60))
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .dns_resolver(Arc::new(Checked { allow_local }))
                .build()
                // Without these rules nothing is sent at all.
                .expect("the client for messages is built from fixed settings")
        })
        .clone()
}

struct Checked {
    allow_local: bool,
}

impl reqwest::dns::Resolve for Checked {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let allow_local = self.allow_local;
        Box::pin(async move { resolve_checked(name, allow_local).await })
    }
}

async fn resolve_checked(name: reqwest::dns::Name, allow_local: bool) -> Result<reqwest::dns::Addrs, Box<dyn std::error::Error + Send + Sync>> {
    let found: Vec<std::net::SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
    if found.iter().any(|a| !crate::outbound::allowed(a.ip(), allow_local)) {
        return Err("the name leads into the local network".into());
    }
    Ok(Box::new(found.into_iter()))
}

/// Whether provider pictures may come from the local network: tests, the
/// administrator's `LISEK_ALLOW_LOCAL_DOWNLOADS=1`, or a provider pointed
/// at a mirror of the administrator's own (`LISEK_PROVIDER_URL_…`).
fn local_pictures_allowed() -> bool {
    static ALLOWED: OnceLock<bool> = OnceLock::new();
    cfg!(test)
        || *ALLOWED.get_or_init(|| {
            crate::outbound::local_always_allowed()
                || std::env::vars_os().any(|(name, _)| name.to_string_lossy().starts_with("LISEK_PROVIDER_URL_"))
        })
}

/// An http(s) address without a user name whose host, when it is written
/// as an IP address, is a public one. Names are checked when they are
/// resolved.
pub fn picture_address_ok(address: &str) -> bool {
    address_ok(address, local_pictures_allowed())
}

fn address_ok(address: &str, allow_local: bool) -> bool {
    let Ok(url) = reqwest::Url::parse(address) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let literal: Option<IpAddr> = host.trim_matches(['[', ']']).parse().ok();
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && literal.is_none_or(|ip| crate::outbound::allowed(ip, allow_local))
}

/// Resolves a name only when every address of it may be reached.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move { resolve_checked(name, local_pictures_allowed()).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_provider_cannot_send_the_server_into_its_own_network() {
        for refused in [
            "http://127.0.0.1/x.jpg",
            "https://192.168.1.20/x.jpg",
            "http://169.254.169.254/latest/meta-data",
            "http://[::1]/x.jpg",
            "http://2130706433/",
            "file:///etc/passwd",
            "ftp://example.com/x.jpg",
            "https://user:pw@example.com/x.jpg",
            "/x.jpg",
        ] {
            assert!(!address_ok(refused, false), "{refused}");
        }
        assert!(address_ok("https://image.tmdb.org/t/p/w500/x.jpg", false));
        assert!(address_ok("http://127.0.0.1:9/x.jpg", true));
        assert!(!address_ok("http://169.254.169.254/x", true), "never the machine's credentials");
    }
}
