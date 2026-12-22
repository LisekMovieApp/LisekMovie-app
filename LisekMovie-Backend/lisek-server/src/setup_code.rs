//! Faza 49 (SEC-009): the first-run wizard asks for a code that only the
//! person who runs the server can see.
//!
//! Until the first account exists, `/api/setup/*` answers without signing
//! in: whoever reached a fresh server first became its administrator, and
//! the database test connected to any address they named. The server now
//! prints a one-time code at start (terminal, `docker logs`, journal) and
//! both endpoints want it in `X-Lisek-Setup-Code`. A new start makes a new
//! code; once an account exists the code opens nothing.
//!
//! `LISEK_SETUP_CODE` sets the code instead (`install-linux.sh` does, and
//! shows it at the end), or turns the question off with `off`, for tests
//! and automatic installations on a closed network.

use std::sync::LazyLock;

use axum::http::HeaderMap;

const HEADER: &str = "x-lisek-setup-code";
/// Without 0/O, 1/I/L and U: read from a terminal, typed on a phone.
const LETTERS: &[u8] = b"23456789ABCDEFGHJKMNPQRSTVWXYZ";
const LENGTH: usize = 8;

static CODE: LazyLock<Option<String>> = LazyLock::new(|| {
    let set = std::env::var("LISEK_SETUP_CODE").unwrap_or_default();
    from_setting(&set).unwrap_or_else(|| {
        if !set.trim().is_empty() {
            tracing::warn!("LISEK_SETUP_CODE is shorter than {LENGTH} letters and digits: using a random code");
        }
        Some(random())
    })
});

/// `Some(None)`: turned off. `None`: not set, or too short to protect.
fn from_setting(set: &str) -> Option<Option<String>> {
    if set.trim().eq_ignore_ascii_case("off") {
        return Some(None);
    }
    let code = plain(set);
    (code.len() >= LENGTH).then_some(Some(code))
}

fn random() -> String {
    // 32 random bytes in base64; the few that fall outside are skipped.
    let mut code = String::new();
    while code.len() < LENGTH {
        let token = lisek_auth::generate_session_token();
        code.extend(token.chars().filter(|c| LETTERS.contains(&(*c as u8))).take(LENGTH - code.len()));
    }
    code
}

/// "k7qf-3mpa " and "K7QF3MPA" are the same code.
fn plain(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

pub fn required() -> bool {
    CODE.is_some()
}

/// Shows the code to the person at the terminal.
pub fn announce() {
    match CODE.as_deref() {
        Some(code) => {
            let shown = if code.len() == LENGTH { format!("{}-{}", &code[..4], &code[4..]) } else { code.to_owned() };
            tracing::info!("first run: the setup wizard asks for the code printed here");
            // Not through `tracing`: shown whatever RUST_LOG says, and not kept
            // in the log files.
            println!("\n    Setup code / Kod pierwszej konfiguracji:  {shown}\n");
        }
        None => tracing::warn!("first run: LISEK_SETUP_CODE=off, anybody who reaches this server first becomes its administrator"),
    }
}

/// The error code when the request may not use the wizard.
pub fn check(headers: &HeaderMap) -> Result<(), &'static str> {
    matches(CODE.as_deref(), headers)
}

fn matches(code: Option<&str>, headers: &HeaderMap) -> Result<(), &'static str> {
    let Some(code) = code else { return Ok(()) };
    let sent = headers.get(HEADER).and_then(|v| v.to_str().ok()).map(plain).unwrap_or_default();
    if sent.is_empty() {
        return Err("setup_code_required");
    }
    if crate::client_addr::constant_time_eq(sent.as_bytes(), code.as_bytes()) { Ok(()) } else { Err("setup_code_invalid") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_printed_code_opens_the_wizard() {
        let with = |code: &str| HeaderMap::from_iter([(axum::http::HeaderName::from_static(HEADER), code.parse().unwrap())]);
        assert_eq!(matches(Some("K7QF3MPA"), &HeaderMap::new()), Err("setup_code_required"));
        assert_eq!(matches(Some("K7QF3MPA"), &with(" - ")), Err("setup_code_required"));
        assert_eq!(matches(Some("K7QF3MPA"), &with("K7QF3MPB")), Err("setup_code_invalid"));
        assert_eq!(matches(Some("K7QF3MPA"), &with("K7QF")), Err("setup_code_invalid"));
        assert_eq!(matches(Some("K7QF3MPA"), &with("k7qf-3mpa")), Ok(()));
        assert_eq!(matches(None, &HeaderMap::new()), Ok(()));
    }

    #[test]
    fn random_and_configured_codes() {
        let (a, b) = (random(), random());
        assert!(a != b && a.len() == LENGTH && a.bytes().all(|c| LETTERS.contains(&c)), "{a} {b}");
        assert_eq!(from_setting("off"), Some(None));
        assert_eq!(from_setting(" k7qf-3mpa-22 "), Some(Some("K7QF3MPA22".into())));
        for weak in ["", "1234", "--------"] {
            assert_eq!(from_setting(weak), None, "{weak}");
        }
    }
}
