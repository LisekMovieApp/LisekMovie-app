//! Where messages go: the services, what each needs to be reached, what of
//! that is secret, and how it is shown without giving it away.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::text::clip;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Discord,
    Telegram,
    Webhook,
    Ntfy,
    Gotify,
    Slack,
}

impl Service {
    pub fn parse(name: &str) -> Option<Service> {
        Some(match name {
            "discord" => Service::Discord,
            "telegram" => Service::Telegram,
            "webhook" => Service::Webhook,
            "ntfy" => Service::Ntfy,
            "gotify" => Service::Gotify,
            "slack" => Service::Slack,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Service::Discord => "discord",
            Service::Telegram => "telegram",
            Service::Webhook => "webhook",
            Service::Ntfy => "ntfy",
            Service::Gotify => "gotify",
            Service::Slack => "slack",
        }
    }

    /// The shortest gap between two messages: the services' own limits
    /// (Discord 30 a minute per webhook, Telegram 20 a minute per group).
    pub fn gap(self) -> std::time::Duration {
        std::time::Duration::from_millis(match self {
            Service::Discord => 2_100,
            Service::Telegram => 3_100,
            Service::Slack => 1_100,
            Service::Webhook | Service::Ntfy | Service::Gotify => 300,
        })
    }
}

/// What must not be shown again: sealed in the database, never in an
/// answer, a log line or an error text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Secret {
    /// Discord and Slack: the webhook's address; webhook: where to post;
    /// ntfy and Gotify: the server.
    #[serde(default)]
    pub url: Option<String>,
    /// Telegram: the bot's token; ntfy: an access token; Gotify: the
    /// application's token.
    #[serde(default)]
    pub token: Option<String>,
    /// Webhook: the key of the signature.
    #[serde(default)]
    pub signing_key: Option<String>,
    /// Webhook: headers the receiver wants (`Authorization`).
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// ntfy: the topic; whoever knows it reads the messages.
    #[serde(default)]
    pub topic: Option<String>,
}

/// What may be shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Telegram: `-1001234567890` or `@channel`.
    pub chat_id: Option<String>,
    /// Telegram: a topic of a group.
    pub thread_id: Option<i64>,
    /// Telegram: another Bot API server than api.telegram.org.
    pub api_base: Option<String>,
    /// Discord: `embed` or `text`.
    pub style: String,
    /// Send the poster along (Discord, Telegram).
    pub poster: bool,
    /// Emoji in front of the headline.
    pub emoji: bool,
    /// Link to the title's page, when the server's address is set.
    pub link: bool,
    /// ntfy 1–5, Gotify 0–10.
    pub priority: Option<i32>,
    /// Telegram and Discord: without a sound.
    pub silent: bool,
    /// Webhook: an own JSON body, `{title}` and `{text}` filled in inside
    /// its strings. Missing: the event as it is.
    pub body: Option<Value>,
}

impl Default for Options {
    fn default() -> Self {
        Self { chat_id: None, thread_id: None, api_base: None, style: "embed".into(), poster: true, emoji: false, link: false, priority: None, silent: false, body: None }
    }
}

const TELEGRAM: &str = "https://api.telegram.org";

/// An http(s) address without a user name or a fragment.
fn address(value: &str) -> Result<reqwest::Url, &'static str> {
    if value.len() > 2048 {
        return Err("invalid_target_url");
    }
    let url = reqwest::Url::parse(value.trim()).map_err(|_| "invalid_target_url")?;
    let plain = matches!(url.scheme(), "http" | "https") && url.host_str().is_some() && url.username().is_empty() && url.password().is_none() && url.fragment().is_none();
    if plain { Ok(url) } else { Err("invalid_target_url") }
}

fn needed<'a>(value: &'a Option<String>, error: &'static str) -> Result<&'a str, &'static str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty()).ok_or(error)
}

/// Letters, digits and the few marks tokens are made of.
fn token_like(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
}

/// Headers the server sets itself, or that would change how the request is read.
const RESERVED_HEADERS: &[&str] = &["host", "content-length", "content-type", "transfer-encoding", "connection", "x-lisek-event", "x-lisek-delivery", "x-lisek-timestamp", "x-lisek-signature"];

/// Checks what the administrator typed. The error is a code for the panel.
pub fn check(service: Service, secret: &Secret, options: &Options) -> Result<(), &'static str> {
    match service {
        Service::Discord => {
            let url = address(needed(&secret.url, "invalid_target_url")?)?;
            let parts: Vec<&str> = url.path_segments().map(|p| p.collect()).unwrap_or_default();
            let at = parts.iter().position(|p| *p == "webhooks").ok_or("invalid_discord_url")?;
            match parts.get(at + 1..) {
                Some([id, token, ..]) if id.bytes().all(|b| b.is_ascii_digit()) && !id.is_empty() && token_like(token, 200) => {}
                _ => return Err("invalid_discord_url"),
            }
            if !matches!(options.style.as_str(), "embed" | "text") {
                return Err("invalid_target_options");
            }
        }
        Service::Telegram => {
            let token = needed(&secret.token, "invalid_telegram_token")?;
            let good = token.split_once(':').is_some_and(|(id, key)| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && key.len() >= 20 && token_like(key, 200));
            if !good {
                return Err("invalid_telegram_token");
            }
            let chat = needed(&options.chat_id, "invalid_chat_id")?;
            let number = chat.strip_prefix('-').unwrap_or(chat);
            let named = chat.strip_prefix('@').is_some_and(|n| n.len() >= 4 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
            if !(named || (!number.is_empty() && number.len() <= 20 && number.bytes().all(|b| b.is_ascii_digit()))) {
                return Err("invalid_chat_id");
            }
            if let Some(base) = &options.api_base {
                address(base)?;
            }
        }
        Service::Webhook => {
            address(needed(&secret.url, "invalid_target_url")?)?;
            if secret.headers.len() > 10 {
                return Err("invalid_target_headers");
            }
            for (name, value) in &secret.headers {
                let good = reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_ok()
                    && reqwest::header::HeaderValue::from_str(value).is_ok()
                    && value.len() <= 1000
                    && !RESERVED_HEADERS.contains(&name.to_lowercase().as_str());
                if !good {
                    return Err("invalid_target_headers");
                }
            }
            if options.body.as_ref().is_some_and(|b| !(b.is_object() || b.is_array()) || b.to_string().len() > 4000) {
                return Err("invalid_target_body");
            }
        }
        Service::Ntfy => {
            address(needed(&secret.url, "invalid_target_url")?)?;
            let topic = needed(&secret.topic, "invalid_ntfy_topic")?;
            if topic.len() > 64 || !topic.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) {
                return Err("invalid_ntfy_topic");
            }
            if secret.token.as_deref().is_some_and(|t| !t.is_empty() && !token_like(t, 200)) {
                return Err("invalid_target_token");
            }
        }
        Service::Gotify => {
            address(needed(&secret.url, "invalid_target_url")?)?;
            if !token_like(needed(&secret.token, "invalid_target_token")?, 200) {
                return Err("invalid_target_token");
            }
        }
        Service::Slack => {
            address(needed(&secret.url, "invalid_target_url")?)?;
        }
    }
    let highest = if service == Service::Gotify { 10 } else { 5 };
    if options.priority.is_some_and(|p| !(0..=highest).contains(&p)) {
        return Err("invalid_target_options");
    }
    Ok(())
}

/// Where a message to Telegram goes. Holds the token: never logged.
pub fn telegram_url(secret: &Secret, options: &Options, method: &str) -> String {
    let base = options.api_base.as_deref().filter(|b| !b.trim().is_empty()).unwrap_or(TELEGRAM).trim().trim_end_matches('/');
    format!("{base}/bot{}/{method}", secret.token.as_deref().unwrap_or_default().trim())
}

/// The last characters of a secret, enough to tell two apart.
fn tail(value: &str) -> String {
    let n = value.chars().count();
    let shown = if n >= 24 { 4 } else { 0 };
    format!("•••{}", value.chars().skip(n - shown).collect::<String>())
}

/// "discord.com/…/•••x7Qa": the server, never the path or the query.
fn masked(url: &str) -> String {
    match reqwest::Url::parse(url) {
        Ok(u) => {
            let host = u.host_str().unwrap_or("?").to_owned();
            let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
            let rest = format!("{}{}", u.path(), u.query().unwrap_or_default());
            if rest.len() <= 1 { format!("{}://{host}{port}", u.scheme()) } else { format!("{}://{host}{port}/{}", u.scheme(), tail(&rest)) }
        }
        Err(_) => "•••".into(),
    }
}

/// What the panel shows of a target's address.
pub fn hint(service: Service, secret: &Secret, options: &Options) -> String {
    let url = secret.url.as_deref().map(masked).unwrap_or_default();
    match service {
        Service::Telegram => {
            let bot = secret.token.as_deref().and_then(|t| t.split_once(':')).map(|(id, _)| id.to_owned()).unwrap_or_default();
            format!("bot {bot}:•••, {}", options.chat_id.as_deref().unwrap_or_default())
        }
        Service::Ntfy => format!("{url}/{}", tail(secret.topic.as_deref().unwrap_or_default())),
        _ => url,
    }
}

/// `text` without anything of `secret` in it (what a service answered, an
/// error of the HTTP library).
pub fn redact(text: &str, secret: &Secret) -> String {
    let mut parts: Vec<String> = [&secret.token, &secret.signing_key, &secret.topic].into_iter().flatten().cloned().collect();
    parts.extend(secret.headers.values().cloned());
    parts.extend(secret.headers.values().filter_map(|v| v.split_once(' ')).map(|(_, v)| v.to_owned()));
    if let Some(url) = &secret.url {
        parts.push(url.clone());
        if let Ok(u) = reqwest::Url::parse(url) {
            parts.push(format!("{}{}", u.path(), u.query().map(|q| format!("?{q}")).unwrap_or_default()));
            parts.extend(u.path_segments().into_iter().flatten().filter(|s| s.len() >= 12).map(str::to_owned));
            parts.extend(u.query_pairs().map(|(_, v)| v.into_owned()));
        }
    }
    parts.retain(|p| p.trim().len() >= 6);
    parts.sort_by_key(|p| std::cmp::Reverse(p.len()));
    let mut out = text.to_owned();
    for p in parts {
        out = out.replace(p.as_str(), "•••");
    }
    clip(&out, 300)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // In two parts, so that nobody scanning the repository takes them for real ones.
    const HOOK: &str = concat!("https://discord.com/api/webhooks/123456789012345678/", "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdEfGhIjKlMnOpQrStUvWxYz0123");
    const BOT: &str = concat!("123456789:", "AAExampleExampleExampleExampleExample");

    fn url(u: &str) -> Secret {
        Secret { url: Some(u.into()), ..Secret::default() }
    }

    #[test]
    fn addresses_of_each_service() {
        let o = Options::default();
        assert_eq!(check(Service::Discord, &url(HOOK), &o), Ok(()));
        assert_eq!(check(Service::Discord, &url(&format!("{HOOK}?thread_id=5")), &o), Ok(()));
        assert_eq!(check(Service::Discord, &url("https://discord.com/channels/1/2"), &o), Err("invalid_discord_url"));
        for bad in ["", "discord", "ftp://a/b", "https://user:pw@example.com/x", "https://example.com/x#y", "file:///etc/passwd"] {
            assert_eq!(check(Service::Webhook, &url(bad), &o), Err("invalid_target_url"), "{bad}");
        }
        assert_eq!(check(Service::Webhook, &url("http://192.168.1.5:8123/api/webhook/abc"), &o), Ok(()), "whether it may be reached is decided when it is");
        let telegram = |token: &str, chat: &str| check(Service::Telegram, &Secret { token: Some(token.into()), ..Secret::default() }, &Options { chat_id: Some(chat.into()), ..Options::default() });
        for chat in ["-1001234567890", "42", "@lisek_kanal"] {
            assert_eq!(telegram(BOT, chat), Ok(()), "{chat}");
        }
        for chat in ["", "@a", "x", "-", "12 34", "@zły"] {
            assert_eq!(telegram(BOT, chat), Err("invalid_chat_id"), "{chat}");
        }
        for token in ["", "123", "123:short", "abc:AAExampleExampleExampleExample", "123:AAExample/../Example/Example"] {
            assert_eq!(telegram(token, "42"), Err("invalid_telegram_token"), "{token}");
        }
        let ntfy = |topic: &str| check(Service::Ntfy, &Secret { url: Some("https://ntfy.sh".into()), topic: Some(topic.into()), ..Secret::default() }, &o);
        assert_eq!((ntfy("lisek-film_1"), ntfy("a/b"), ntfy("")), (Ok(()), Err("invalid_ntfy_topic"), Err("invalid_ntfy_topic")));
    }

    #[test]
    fn headers_cannot_break_the_request() {
        let with = |name: &str, value: &str| check(Service::Webhook, &Secret { headers: [(name.to_owned(), value.to_owned())].into(), ..url("https://example.com/h") }, &Options::default());
        assert_eq!(with("Authorization", "Bearer abc"), Ok(()));
        for (name, value) in [("Host", "x"), ("content-length", "0"), ("X-Lisek-Signature", "x"), ("a b", "x"), ("X-A", "a\r\nX-B: c")] {
            assert_eq!(with(name, value), Err("invalid_target_headers"), "{name}");
        }
        let body = |b: Value| check(Service::Webhook, &url("https://example.com/h"), &Options { body: Some(b), ..Options::default() });
        assert_eq!((body(json!({"text": "{text}"})), body(json!("x"))), (Ok(()), Err("invalid_target_body")));
    }

    #[test]
    fn what_is_shown_does_not_open_anything() {
        let secret = url(HOOK);
        let shown = hint(Service::Discord, &secret, &Options::default());
        assert_eq!(shown, "https://discord.com/•••0123");
        let bot = Secret { token: Some(BOT.into()), ..Secret::default() };
        assert_eq!(hint(Service::Telegram, &bot, &Options { chat_id: Some("42".into()), ..Options::default() }), "bot 123456789:•••, 42");
        assert_eq!(hint(Service::Ntfy, &Secret { topic: Some("lisek".into()), ..url("https://ntfy.sh") }, &Options::default()), "https://ntfy.sh/•••");
        assert_eq!(hint(Service::Webhook, &url("http://192.168.1.5:8123/api/webhook/krotki"), &Options::default()), "http://192.168.1.5:8123/•••");
    }

    #[test]
    fn nothing_secret_stays_in_a_text() {
        let secret = Secret { token: Some(BOT.into()), headers: [("Authorization".into(), "Bearer tajnytoken123".into())].into(), ..url(HOOK) };
        let text = format!("error for {HOOK} and https://api.telegram.org/bot{BOT}/sendMessage; Bearer tajnytoken123; path /api/webhooks/123456789012345678/AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdEfGhIjKlMnOpQrStUvWxYz0123");
        let out = redact(&text, &secret);
        for gone in ["AbCdEf", "AAExample", "tajnytoken", "123456789012345678"] {
            assert!(!out.contains(gone), "{out}");
        }
        assert!(telegram_url(&secret, &Options::default(), "sendPhoto").starts_with("https://api.telegram.org/bot123456789:"));
    }
}
