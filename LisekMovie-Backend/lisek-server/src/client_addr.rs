//! Faza 49 (SEC-001): whose address a request comes from.
//!
//! The web app's `server.js` stands in front of this server and passes the
//! browser's address on in `X-Forwarded-For`. That header is believed only
//! from:
//!
//! - this machine (loopback) and the compose network (`LISEK_SUBNET`), where
//!   `server.js` runs. When `LISEK_PROXY_SECRET` is set, those callers must
//!   also send it in `X-Lisek-Proxy-Secret`;
//! - any address that sends the right secret;
//! - the proxies an administrator listed (Admin → Playback → trusted proxies).
//!
//! Everyone else gets the address of their connection, whatever they claim.

use std::net::{IpAddr, Ipv6Addr};
use std::sync::LazyLock;

use axum::http::HeaderMap;

pub const SECRET_HEADER: &str = "x-lisek-proxy-secret";

#[derive(Debug, Default, Clone)]
pub struct ProxyTrust {
    /// CIDR networks where the web app runs.
    pub networks: Vec<String>,
    pub secret: Option<String>,
}

impl ProxyTrust {
    pub fn from_vars(subnet: Option<String>, secret: Option<String>) -> Self {
        let mut networks = vec!["127.0.0.0/8".to_string(), "::1/128".to_string()];
        for part in subnet.unwrap_or_default().split(',').map(str::trim).filter(|p| !p.is_empty()) {
            if part.parse::<ipnet::IpNet>().is_ok() {
                networks.push(part.to_string());
            } else {
                tracing::error!(value = part, "ignoring an invalid network in LISEK_SUBNET");
            }
        }
        Self { networks, secret: secret.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) }
    }

    fn secret_matches(&self, headers: &HeaderMap) -> bool {
        match (&self.secret, headers.get(SECRET_HEADER)) {
            (Some(expected), Some(sent)) => constant_time_eq(expected.as_bytes(), sent.as_bytes()),
            _ => false,
        }
    }

    /// Whether `peer` is the web app's own proxy.
    pub fn is_web_app(&self, peer: IpAddr, headers: &HeaderMap) -> bool {
        if self.secret.is_some() {
            self.secret_matches(headers)
        } else {
            lisek_core::playback_settings::in_networks(peer, &self.networks)
        }
    }

    /// Whether headers such as `X-Forwarded-Host` from `peer` are believed.
    pub fn trusts(&self, peer: IpAddr, headers: &HeaderMap, configured: &[String]) -> bool {
        self.is_web_app(peer, headers) || lisek_core::playback_settings::in_networks(peer, configured)
    }

    /// The caller's address. `configured`: the administrator's proxies.
    pub fn resolve(&self, peer: IpAddr, headers: &HeaderMap, configured: &[String]) -> IpAddr {
        // A dual-stack listener reports IPv4 callers as `::ffff:a.b.c.d`.
        let peer = peer.to_canonical();
        let forwarded = headers.get("x-forwarded-for").and_then(|h| h.to_str().ok());
        let address = if self.is_web_app(peer, headers) {
            match forwarded {
                // A program on this machine that talks to the API directly.
                None => peer,
                Some(chain) => {
                    // The nearest hop is what the web app saw; from there on
                    // only the administrator's proxies are walked through.
                    let mut trusted = configured.to_vec();
                    trusted.push(ipnet::IpNet::from(peer).to_string());
                    lisek_core::playback_settings::client_address(peer, Some(chain), &trusted)
                }
            }
        } else {
            lisek_core::playback_settings::client_address(peer, forwarded, configured)
        };
        address.to_canonical()
    }
}

static TRUST: LazyLock<ProxyTrust> = LazyLock::new(|| ProxyTrust::from_vars(std::env::var("LISEK_SUBNET").ok(), std::env::var("LISEK_PROXY_SECRET").ok()));

pub fn trust() -> &'static ProxyTrust {
    &TRUST
}

/// The bucket of an address for limits: one IPv6 customer owns a whole /64.
pub fn bucket(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => {
            let s = v6.segments();
            format!("{}/64", Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
    }
}

/// Compares without telling by its time where the difference is.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Whether a browser page of `Origin` may open a WebSocket here: the same
/// host as the request, this machine (development), or an origin from
/// `LISEK_CORS_ORIGINS`. Apps send no `Origin`.
pub fn origin_allowed(headers: &HeaderMap, extra: &[String]) -> bool {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let Some(origin) = headers.get(axum::http::header::ORIGIN) else { return true };
    let Ok(origin) = origin.to_str() else { return false };
    if extra.iter().any(|e| e.trim_end_matches('/') == origin) {
        return true;
    }
    let Ok(url) = reqwest::Url::parse(origin) else { return false };
    let Some(host) = url.host_str() else { return false };
    let loopback = |h: &str| matches!(h, "localhost" | "127.0.0.1" | "[::1]");
    // Default ports are left out of `Origin` but may be in `Host`.
    let same = |sent: &str| {
        let sent = sent.trim().to_ascii_lowercase();
        reqwest::Url::parse(&format!("{}://{sent}", url.scheme()))
            .is_ok_and(|s| s.host_str() == Some(host) && s.port_or_known_default() == url.port_or_known_default())
    };
    let sent = [text("x-forwarded-host"), text("host")];
    sent.iter().flatten().any(|h| h.split(',').any(same))
        || (loopback(host) && sent.iter().flatten().any(|h| h.split(',').any(|h| loopback(h.trim().rsplit_once(':').map_or(h.trim(), |x| x.0)))))
}

pub fn cors_origins() -> &'static [String] {
    static ORIGINS: LazyLock<Vec<String>> = LazyLock::new(|| {
        std::env::var("LISEK_CORS_ORIGINS").unwrap_or_default().split(',').map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect()
    });
    &ORIGINS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        pairs.iter().map(|(k, v)| (axum::http::HeaderName::from_static(k), v.parse().unwrap())).collect()
    }
    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn the_web_app_is_believed_and_nobody_else() {
        let trust = ProxyTrust::from_vars(Some("172.30.96.0/24, nonsense".into()), None);
        let forwarded = headers(&[("x-forwarded-for", "203.0.113.9")]);
        for web in ["127.0.0.1", "::1", "172.30.96.3", "::ffff:127.0.0.1"] {
            assert_eq!(trust.resolve(ip(web), &forwarded, &[]), ip("203.0.113.9"), "{web}");
        }
        for stranger in ["198.51.100.7", "192.168.1.5", "172.31.0.2"] {
            assert_eq!(trust.resolve(ip(stranger), &forwarded, &[]), ip(stranger), "{stranger}");
        }
        assert_eq!(trust.resolve(ip("127.0.0.1"), &HeaderMap::new(), &[]), ip("127.0.0.1"), "a local program without the header");
    }

    #[test]
    fn only_the_hop_the_web_app_saw_counts() {
        let trust = ProxyTrust::from_vars(None, None);
        // The left part is whatever the client wrote itself.
        let chain = headers(&[("x-forwarded-for", "1.1.1.1, 203.0.113.9")]);
        assert_eq!(trust.resolve(ip("127.0.0.1"), &chain, &[]), ip("203.0.113.9"));
        // An outer proxy the administrator listed is walked through.
        let chain = headers(&[("x-forwarded-for", "9.9.9.9, 203.0.113.9, 10.0.0.2")]);
        assert_eq!(trust.resolve(ip("127.0.0.1"), &chain, &["10.0.0.0/8".into()]), ip("203.0.113.9"));
        let broken = headers(&[("x-forwarded-for", "garbage")]);
        assert!(trust.resolve(ip("127.0.0.1"), &broken, &[]).is_unspecified(), "never the proxy's own address");
    }

    #[test]
    fn with_a_secret_the_network_alone_is_not_enough() {
        let trust = ProxyTrust::from_vars(Some("172.30.96.0/24".into()), Some(" s3cret-value ".into()));
        let without = headers(&[("x-forwarded-for", "203.0.113.9")]);
        assert_eq!(trust.resolve(ip("172.30.96.3"), &without, &[]), ip("172.30.96.3"));
        let wrong = headers(&[("x-forwarded-for", "203.0.113.9"), (SECRET_HEADER, "s3cret-valuX")]);
        assert_eq!(trust.resolve(ip("127.0.0.1"), &wrong, &[]), ip("127.0.0.1"));
        let right = headers(&[("x-forwarded-for", "203.0.113.9"), (SECRET_HEADER, "s3cret-value")]);
        assert_eq!(trust.resolve(ip("198.51.100.7"), &right, &[]), ip("203.0.113.9"), "a web app on another machine");
    }

    #[test]
    fn ipv6_customers_share_a_bucket() {
        assert_eq!(bucket(ip("2001:db8:1:2:3:4:5:6")), bucket(ip("2001:db8:1:2:ffff::1")));
        assert_ne!(bucket(ip("2001:db8:1:2::1")), bucket(ip("2001:db8:1:3::1")));
        assert_eq!(bucket(ip("192.0.2.1")), "192.0.2.1");
    }

    #[test]
    fn sockets_only_from_the_same_site() {
        let ok = |pairs: &[(&'static str, &str)]| origin_allowed(&headers(pairs), &["https://extra.example".into()]);
        assert!(ok(&[("host", "x")]), "apps send no Origin");
        assert!(ok(&[("origin", "http://nas:8096"), ("host", "lisek-server:8080"), ("x-forwarded-host", "nas:8096")]));
        assert!(ok(&[("origin", "https://kino.example.com"), ("host", "kino.example.com")]));
        assert!(ok(&[("origin", "https://kino.example.com"), ("host", "kino.example.com:443")]));
        assert!(ok(&[("origin", "http://localhost:5173"), ("host", "localhost:8080")]), "npm run dev");
        assert!(ok(&[("origin", "https://extra.example"), ("host", "nas")]));
        for bad in ["http://evil.example", "null", "https://kino.example.com.evil.com", "http://localhost:5173"] {
            assert!(!ok(&[("origin", bad), ("host", "kino.example.com")]), "{bad}");
        }
    }
}
