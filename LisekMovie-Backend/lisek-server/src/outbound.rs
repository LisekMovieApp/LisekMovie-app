//! Faza 49 (SEC-005): downloads from a link that a person or a playlist
//! gave, not a metadata provider's own code.
//!
//! - `http`/`https` only, no user name in the link;
//! - the name is resolved here, *every* address must be public, and the
//!   connection goes to the address that was checked (a second DNS answer
//!   cannot point somewhere else);
//! - redirects are followed by hand, each through the same checks;
//! - limits of size and time.
//!
//! An administrator may allow the local network (`allow_local`, for a NAS
//! or a local IPTV server; Faza 52: a target of messages, [`post`]). Link-local addresses stay closed even then:
//! 169.254.169.254 is where clouds keep a machine's credentials.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use reqwest::header;

const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// Not an http(s) link.
    InvalidUrl,
    /// It leads into this machine or its network.
    BlockedAddress,
    TooLarge,
    Failed,
    /// The other server's answer.
    Status(u16),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidUrl => f.write_str("the link is not a valid http(s) address"),
            Self::BlockedAddress => f.write_str("the link leads into the local network (allow it in Admin → TV → IPTV)"),
            Self::TooLarge => f.write_str("the file is too large"),
            Self::Failed => f.write_str("download failed"),
            Self::Status(code) => write!(f, "the server answered {code}"),
        }
    }
}

/// An address on the public internet.
pub fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19))
                || a >= 240)
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] == 0x0064 && s[1] == 0xff9b)
                // 6to4: an IPv4 address inside.
                || s[0] == 0x2002)
        }
    }
}

/// What `allow_local` opens: this machine and the private networks, never
/// link-local, multicast or reserved addresses.
fn is_local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1])),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

pub(crate) fn allowed(ip: IpAddr, allow_local: bool) -> bool {
    is_public(ip) || (allow_local && is_local(ip))
}

async fn checked_address(url: &reqwest::Url, allow_local: bool) -> Result<SocketAddr, FetchError> {
    let host = url.host_str().ok_or(FetchError::InvalidUrl)?.trim_matches(['[', ']']).to_string();
    let port = url.port_or_known_default().ok_or(FetchError::InvalidUrl)?;
    let addresses: Vec<SocketAddr> = tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((host.as_str(), port)))
        .await
        .map_err(|_| FetchError::Failed)?
        .map_err(|_| FetchError::Failed)?
        .collect();
    // Every address, not just the first: a name with a public and a private
    // address could be pointed at the private one by the resolver.
    if addresses.iter().any(|a| !allowed(a.ip(), allow_local)) {
        return Err(FetchError::BlockedAddress);
    }
    addresses.first().copied().ok_or(FetchError::Failed)
}

pub async fn fetch(link: &str, allow_local: bool, max_bytes: usize, timeout: Duration) -> Result<Vec<u8>, FetchError> {
    tokio::time::timeout(timeout, follow(link, allow_local, max_bytes, timeout)).await.map_err(|_| FetchError::Failed)?
}

async fn follow(link: &str, allow_local: bool, max_bytes: usize, timeout: Duration) -> Result<Vec<u8>, FetchError> {
    let mut url = reqwest::Url::parse(link.trim()).map_err(|_| FetchError::InvalidUrl)?;
    for _ in 0..=MAX_REDIRECTS {
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() || !url.username().is_empty() {
            return Err(FetchError::InvalidUrl);
        }
        let address = checked_address(&url, allow_local).await?;
        let host = url.host_str().unwrap_or_default().to_string();
        let client = reqwest::Client::builder()
            .user_agent(crate::http_client::user_agent())
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            // A proxy from the environment would resolve the name itself.
            .no_proxy()
            .resolve(&host, address)
            .build()
            .map_err(|_| FetchError::Failed)?;
        let mut response = client.get(url.clone()).send().await.map_err(|e| {
            tracing::warn!(error = %e.without_url(), %host, "download failed");
            FetchError::Failed
        })?;
        if response.status().is_redirection() {
            let next = response.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).ok_or(FetchError::Failed)?;
            url = url.join(next).map_err(|_| FetchError::InvalidUrl)?;
            continue;
        }
        if !response.status().is_success() {
            return Err(FetchError::Status(response.status().as_u16()));
        }
        if response.content_length().is_some_and(|len| len > max_bytes as u64) {
            return Err(FetchError::TooLarge);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| FetchError::Failed)? {
            if bytes.len() + chunk.len() > max_bytes {
                return Err(FetchError::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok(bytes);
    }
    Err(FetchError::Failed)
}

// ---- Messages (Faza 52) -------------------------------------------------------------

/// What another server answered to a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub retry_after: Option<String>,
    /// The beginning of the body, for the reason of a refusal.
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendError {
    InvalidUrl,
    /// It leads into this machine or its network.
    BlockedAddress,
    Timeout,
    Failed,
}

impl SendError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidUrl => "invalid_url",
            Self::BlockedAddress => "blocked_address",
            Self::Timeout => "timeout",
            Self::Failed => "connection_failed",
        }
    }
}

const ANSWER_BYTES: usize = 16 * 1024;

fn http_link(link: &str) -> Result<reqwest::Url, SendError> {
    let url = reqwest::Url::parse(link.trim()).map_err(|_| SendError::InvalidUrl)?;
    let plain = matches!(url.scheme(), "http" | "https") && url.host_str().is_some() && url.username().is_empty() && url.password().is_none();
    if plain { Ok(url) } else { Err(SendError::InvalidUrl) }
}

/// Whether an address may be reached now (the panel asks before it saves one).
/// A name that does not resolve is not refused: it may tomorrow.
pub async fn reachable(link: &str, allow_local: bool) -> Result<(), SendError> {
    match checked_address(&http_link(link)?, allow_local).await {
        Err(FetchError::BlockedAddress) => Err(SendError::BlockedAddress),
        _ => Ok(()),
    }
}

/// Sends `body` with POST. The same rules as [`fetch`]: every address the
/// name has must be allowed, checked again when the connection is made (the
/// shared client's resolver), and after every redirect. Only 307 and 308
/// keep a message a message; the target's own headers (its tokens) stay with
/// the first server. The address is in no log line and no error.
pub async fn post(link: &str, headers: &[(String, String)], content_type: &str, body: Vec<u8>, allow_local: bool, timeout: Duration) -> Result<Answer, SendError> {
    tokio::time::timeout(timeout, send(link, headers, content_type, bytes::Bytes::from(body), allow_local)).await.map_err(|_| SendError::Timeout)?
}

async fn send(link: &str, headers: &[(String, String)], content_type: &str, body: bytes::Bytes, allow_local: bool) -> Result<Answer, SendError> {
    let mut url = http_link(link)?;
    let client = crate::http_client::messages(allow_local);
    let mut own_headers = true;
    for _ in 0..=MAX_REDIRECTS {
        checked_address(&url, allow_local).await.map_err(|e| if e == FetchError::BlockedAddress { SendError::BlockedAddress } else { SendError::Failed })?;
        let mut request = client.post(url.clone()).header(header::CONTENT_TYPE, content_type).body(body.clone());
        for (name, value) in headers.iter().filter(|_| own_headers) {
            request = request.header(name, value);
        }
        let mut response = request.send().await.map_err(|e| if e.is_timeout() { SendError::Timeout } else { SendError::Failed })?;
        let status = response.status().as_u16();
        if matches!(status, 307 | 308)
            && let Some(next) = response.headers().get(header::LOCATION).and_then(|v| v.to_str().ok())
        {
            let next = http_link(url.join(next).map_err(|_| SendError::InvalidUrl)?.as_str())?;
            own_headers &= next.origin() == url.origin();
            url = next;
            continue;
        }
        let retry_after = response.headers().get(header::RETRY_AFTER).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let mut answer = Vec::new();
        while let Ok(Some(chunk)) = response.chunk().await {
            answer.extend_from_slice(&chunk[..chunk.len().min(ANSWER_BYTES - answer.len())]);
            if answer.len() >= ANSWER_BYTES {
                break;
            }
        }
        return Ok(Answer { status, retry_after, body: answer });
    }
    Err(SendError::Failed)
}

/// `LISEK_ALLOW_LOCAL_DOWNLOADS=1`: every download may reach the local
/// network, pictures given as a link included.
pub fn local_always_allowed() -> bool {
    std::env::var("LISEK_ALLOW_LOCAL_DOWNLOADS").is_ok_and(|v| v == "1")
}

/// For Live TV (lists, guides, channel logos): the switch in Admin → TV →
/// IPTV. It opens nothing else.
pub async fn local_allowed(pool: &lisek_db::PgPool) -> bool {
    local_always_allowed() || lisek_db::livetv::allow_local_downloads(pool).await.unwrap_or(false)
}

// ---- Files on the server (Live TV lists) ---------------------------------------------

/// Folders from which a channel list may be read as a file: `<config>` and
/// `LISEK_LIVETV_DIRS` (separated like PATH).
fn file_roots() -> Vec<std::path::PathBuf> {
    let mut roots = vec![crate::state::config_dir()];
    if let Some(dirs) = std::env::var_os("LISEK_LIVETV_DIRS") {
        roots.extend(std::env::split_paths(&dirs).filter(|p| p.is_absolute()));
    }
    roots
}

/// The real path of `path` when it is a file inside one of `roots`; links
/// that lead out are refused like any other path outside.
fn inside(path: &std::path::Path, roots: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    let real = path.canonicalize().ok()?;
    (real.is_file() && roots.iter().filter_map(|r| r.canonicalize().ok()).any(|r| real.starts_with(r))).then_some(real)
}

pub async fn read_file(path: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let path = std::path::PathBuf::from(path);
    tokio::task::spawn_blocking(move || {
        // One text for "not there", "not a file" and "not allowed": the
        // panel must not tell which files the server has.
        let real = inside(&path, &file_roots()).ok_or("the file is not in a folder the server may read lists from (its config folder or LISEK_LIVETV_DIRS)")?;
        let size = std::fs::metadata(&real).map_err(|_| "cannot read the file")?.len();
        if size > max_bytes as u64 {
            return Err("the file is too large".to_string());
        }
        std::fs::read(&real).map_err(|_| "cannot read the file".to_string())
    })
    .await
    .map_err(|_| "cannot read the file".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const T: Duration = Duration::from_secs(5);

    #[test]
    fn only_public_addresses() {
        for blocked in ["127.0.0.1", "10.1.2.3", "192.168.1.5", "172.16.0.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fd00::1", "fe80::1", "::ffff:127.0.0.1", "224.0.0.1", "2002:7f00:1::"] {
            assert!(!is_public(blocked.parse().unwrap()), "{blocked}");
        }
        for open in ["93.184.216.34", "1.1.1.1", "2606:4700:4700::1111"] {
            assert!(is_public(open.parse().unwrap()), "{open}");
        }
        for lan in ["127.0.0.1", "192.168.1.5", "fd12::1", "100.64.0.1"] {
            assert!(allowed(lan.parse().unwrap(), true), "{lan}");
        }
        for never in ["169.254.169.254", "fe80::1", "0.0.0.0", "224.0.0.1"] {
            assert!(!allowed(never.parse().unwrap(), true), "{never}");
        }
    }

    #[tokio::test]
    async fn links_into_the_network_are_refused() {
        for link in ["http://127.0.0.1:9/a.jpg", "http://localhost/a.jpg", "http://[::1]/a.jpg", "http://169.254.169.254/latest/meta-data", "http://2130706433/", "http://0x7f.1/"] {
            assert_eq!(fetch(link, false, 10, T).await, Err(FetchError::BlockedAddress), "{link}");
        }
        assert_eq!(fetch("http://169.254.169.254/latest/meta-data", true, 10, T).await, Err(FetchError::BlockedAddress));
        for link in ["file:///etc/passwd", "ftp://example.com/a.jpg", "http://user:pw@example.com/a.jpg", "not a link"] {
            assert_eq!(fetch(link, true, 10, T).await, Err(FetchError::InvalidUrl), "{link}");
        }
    }

    /// Answers every request with `reply`.
    async fn server(reply: String) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(reply.as_bytes()).await;
            }
        });
        base
    }

    #[tokio::test]
    async fn redirects_are_checked_again_and_sizes_limited() {
        let evil = server("HTTP/1.1 302 Found\r\nlocation: http://169.254.169.254/secret\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()).await;
        assert_eq!(fetch(&evil, true, 100, T).await, Err(FetchError::BlockedAddress), "the second address counts too");
        let loops = server("HTTP/1.1 302 Found\r\nlocation: /again\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()).await;
        assert_eq!(fetch(&loops, true, 100, T).await, Err(FetchError::Failed));
        let ok = server("HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello".into()).await;
        assert_eq!(fetch(&ok, true, 5, T).await.unwrap(), b"hello");
        assert_eq!(fetch(&ok, true, 4, T).await, Err(FetchError::TooLarge));
        let endless = server(format!("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n{}", "x".repeat(50_000))).await;
        assert_eq!(fetch(&endless, true, 1000, T).await, Err(FetchError::TooLarge), "no length announced");
    }

    async fn message(link: &str, allow_local: bool) -> Result<Answer, SendError> {
        post(link, &[("Authorization".into(), "Bearer tajny".into())], "application/json", b"{}".to_vec(), allow_local, T).await
    }

    #[tokio::test]
    async fn messages_do_not_go_into_the_network_unless_allowed() {
        let ok = server("HTTP/1.1 429 Too Many\r\nretry-after: 7\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello".into()).await;
        assert_eq!(message(&ok, false).await, Err(SendError::BlockedAddress));
        assert_eq!(message(&ok, true).await, Ok(Answer { status: 429, retry_after: Some("7".into()), body: b"hello".to_vec() }));
        for link in ["http://localhost:9/x", "http://[::1]/", "http://2130706433/", "http://169.254.169.254/latest", "http://[::ffff:10.0.0.1]/"] {
            assert_eq!(message(link, false).await, Err(SendError::BlockedAddress), "{link}");
        }
        assert_eq!(message("http://169.254.169.254/latest", true).await, Err(SendError::BlockedAddress), "never the machine's credentials");
        for link in ["ftp://example.com/", "http://a:b@example.com/", "x"] {
            assert_eq!(message(link, true).await, Err(SendError::InvalidUrl), "{link}");
        }
        assert_eq!(reachable("http://127.0.0.1/", false).await, Err(SendError::BlockedAddress));
        assert_eq!(reachable("http://nie-ma-takiego.invalid/", false).await, Ok(()));
    }

    #[tokio::test]
    async fn a_redirected_message_is_checked_again_and_loses_its_tokens() {
        let evil = server("HTTP/1.1 307 T\r\nlocation: http://169.254.169.254/x\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()).await;
        assert_eq!(message(&evil, true).await, Err(SendError::BlockedAddress));
        // Another server receives the message without the first one's token.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let second = listener.local_addr().unwrap();
        let received = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = s.read(&mut buf).await.unwrap();
            let _ = s.write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n").await;
            String::from_utf8_lossy(&buf[..n]).to_lowercase()
        });
        let first = server(format!("HTTP/1.1 308 P\r\nlocation: http://{second}/dalej\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")).await;
        assert_eq!(message(&first, true).await.unwrap().status, 204);
        let request = received.await.unwrap();
        assert!(request.starts_with("post /dalej") && !request.contains("tajny"), "{request}");
        // A redirect that turns a message into a visit is an answer, not a delivery.
        let see_other = server("HTTP/1.1 302 F\r\nlocation: /login\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()).await;
        assert_eq!(message(&see_other, true).await.unwrap().status, 302);
    }

    /// DNS rebinding: the name was public when it was checked and leads to
    /// this machine when the connection is made. The client's own resolver
    /// refuses it then.
    #[tokio::test]
    async fn the_connection_itself_checks_the_address() {
        let ok = server("HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()).await;
        let port = ok.rsplit(':').next().unwrap();
        let client = crate::http_client::messages(false);
        assert!(client.post(format!("http://localhost:{port}/")).send().await.is_err(), "past the first check");
        assert!(crate::http_client::messages(true).post(format!("http://localhost:{port}/")).send().await.is_ok());
    }

    #[test]
    fn files_only_from_the_allowed_folders() {
        let dir = std::env::temp_dir().join(format!("lisek-outbound-{}", uuid::Uuid::new_v4()));
        let (ok, secret) = (dir.join("ok"), dir.join("secret"));
        std::fs::create_dir_all(&ok).unwrap();
        std::fs::create_dir_all(&secret).unwrap();
        std::fs::write(ok.join("list.m3u"), "x").unwrap();
        std::fs::write(secret.join("key.txt"), "x").unwrap();
        let roots = [ok.clone()];
        assert!(inside(&ok.join("list.m3u"), &roots).is_some());
        assert!(inside(&secret.join("key.txt"), &roots).is_none());
        assert!(inside(&ok.join("../secret/key.txt"), &roots).is_none());
        assert!(inside(&ok, &roots).is_none(), "a folder is no list");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(secret.join("key.txt"), ok.join("link.m3u")).unwrap();
            assert!(inside(&ok.join("link.m3u"), &roots).is_none(), "a link that leads out");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
