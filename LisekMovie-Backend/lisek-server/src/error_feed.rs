//! Faza 43: the latest warnings and errors for the administrator's panel,
//! collected as they are logged (a `tracing` layer), never by reading the
//! log file per request.
//!
//! - Only WARN and ERROR, kept in memory: the same message (numbers, ids and
//!   paths replaced) is one group with a count and the first and last time.
//! - Secrets (tokens, keys, passwords, long random strings) are masked
//!   before anything is kept; entries are cut to a fixed size.
//! - At most `MAX_GROUPS` groups; the least recent go first.
//! - Lines logged during an API request keep its `request_id`, `path` and
//!   `user_id` (Faza 42 span).
//! - Known messages get a `code` the panel explains in plain Polish or
//!   English; harmless ones (a missing picture, an empty subtitle output)
//!   are marked `noise` and hidden by default.
//! - Faza 47: a browser tab older than the server (its files are gone after
//!   an update: "Failed to fetch dynamically imported module", or the app's
//!   own `stale_client` INFO line) is information, not an error: level
//!   `info`, code `stale_client`, outside the error counters. The rule reads
//!   the message, so older lines of the same kind are sorted the same way.

use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};

use chrono::{DateTime, Utc};
use serde::Serialize;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

pub const MAX_GROUPS: usize = 500;
const MAX_MESSAGE: usize = 1000;
const MAX_FIELD: usize = 300;
/// Error times kept for the "last 24 hours" counter.
const MAX_ERROR_TIMES: usize = 10_000;

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Group {
    /// Stable for the same message: what "hide" remembers.
    pub key: String,
    /// `warn`, `error`, or `info` (a stale browser tab, Faza 47).
    pub level: String,
    /// server, http, client, transcode, metadata, scan, auth, tv, games, database.
    pub source: String,
    pub target: String,
    /// A known message (`image_download_failed`, `http_5xx`...), explained by the panel.
    pub code: Option<String>,
    /// Harmless and frequent: hidden unless asked for.
    pub noise: bool,
    /// The latest message, masked and cut.
    pub message: String,
    pub count: u64,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
    /// The latest occurrence's fields (request id, path, item...), masked.
    #[schema(value_type = Object)]
    pub fields: serde_json::Map<String, serde_json::Value>,
    /// Accounts it happened to (at most 20), for "how many users".
    pub users: Vec<String>,
}

#[derive(Default)]
struct Feed {
    groups: HashMap<String, Group>,
    error_times: VecDeque<DateTime<Utc>>,
    warn_times: VecDeque<DateTime<Utc>>,
}

static FEED: LazyLock<Mutex<Feed>> = LazyLock::new(Default::default);

/// The layer for `logging::init`: stacked on the log file's layer under its
/// filter (`and_then`), so it sees what the file sees; it keeps only warnings,
/// errors and the fields of `request` spans.
pub struct Capture;

/// Fields of a `request` span, kept on the span.
#[derive(Default, Clone)]
struct SpanFields(serde_json::Map<String, serde_json::Value>);

#[derive(Default)]
struct Collect {
    message: String,
    fields: serde_json::Map<String, serde_json::Value>,
}

impl Visit for Collect {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let text = format!("{value:?}");
        if field.name() == "message" {
            self.message = text;
        } else {
            self.fields.insert(field.name().to_owned(), serde_json::Value::String(cut(&mask(text.trim_matches('"')), MAX_FIELD)));
        }
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_owned();
        } else {
            self.fields.insert(field.name().to_owned(), serde_json::Value::String(cut(&mask(value), MAX_FIELD)));
        }
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.fields.insert(field.name().to_owned(), value.into());
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.fields.insert(field.name().to_owned(), value.into());
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.fields.insert(field.name().to_owned(), value.into());
    }
}

impl Visit for SpanFields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.insert(field.name().to_owned(), serde_json::Value::String(cut(&format!("{value:?}").replace('"', ""), MAX_FIELD)));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), serde_json::Value::String(cut(value, MAX_FIELD)));
    }
}

impl<S> Layer<S> for Capture
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &tracing::span::Attributes<'_>, id: &tracing::span::Id, ctx: Context<'_, S>) {
        if attrs.metadata().name() != "request" {
            return;
        }
        let mut fields = SpanFields::default();
        attrs.record(&mut fields);
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(fields);
        }
    }

    fn on_record(&self, id: &tracing::span::Id, values: &tracing::span::Record<'_>, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id)
            && let Some(fields) = span.extensions_mut().get_mut::<SpanFields>()
        {
            values.record(fields);
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let level = *event.metadata().level();
        // INFO only for the browser's "stale tab" lines (Faza 47).
        let browser_info = level == Level::INFO && event.metadata().target() == "frontend";
        if level > Level::WARN && !browser_info {
            return;
        }
        let mut collect = Collect::default();
        event.record(&mut collect);
        if browser_info && collect.fields.get("kind").and_then(|k| k.as_str()) != Some("stale_client") {
            return;
        }
        if let Some(span) = ctx.event_span(event) {
            for s in span.scope() {
                if let Some(fields) = s.extensions().get::<SpanFields>() {
                    for (k, v) in &fields.0 {
                        collect.fields.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                }
            }
        }
        record(level, event.metadata().target(), &collect.message, collect.fields, Utc::now());
    }
}

/// Adds one warning or error (the layer, and tests).
pub fn record(level: Level, target: &str, message: &str, fields: serde_json::Map<String, serde_json::Value>, at: DateTime<Utc>) {
    let message = cut(&mask(message), MAX_MESSAGE);
    let stale = is_stale_client(target, &message, &fields);
    let level_name = if stale {
        "info"
    } else if level == Level::ERROR {
        "error"
    } else {
        "warn"
    };
    let code = if stale { Some("stale_client".to_owned()) } else { code_of(target, &message) };
    // One group for every stale tab, whatever file it missed.
    let key = if stale { format!("info|{target}|stale_client") } else { format!("{level_name}|{target}|{}", normalize(&message)) };
    let key = format!("{:016x}", fxhash(&key));
    let user = fields.get("user").and_then(|u| u.as_str()).filter(|u| !u.is_empty()).map(str::to_owned);
    let Ok(mut feed) = FEED.lock() else { return };
    if !stale {
        let times = if level == Level::ERROR { &mut feed.error_times } else { &mut feed.warn_times };
        times.push_back(at);
        if times.len() > MAX_ERROR_TIMES {
            times.pop_front();
        }
    }
    if let Some(group) = feed.groups.get_mut(&key) {
        group.count += 1;
        group.last_at = at;
        group.message = message;
        group.fields = fields;
        if let Some(user) = user
            && !group.users.contains(&user)
            && group.users.len() < 20
        {
            group.users.push(user);
        }
        return;
    }
    if feed.groups.len() >= MAX_GROUPS
        && let Some(oldest) = feed.groups.values().min_by_key(|g| g.last_at).map(|g| g.key.clone())
    {
        feed.groups.remove(&oldest);
    }
    let noise = code.as_deref().is_some_and(is_noise);
    feed.groups.insert(
        key.clone(),
        Group {
            key,
            level: level_name.into(),
            source: source_of(target, &message).into(),
            target: target.chars().take(80).collect(),
            code,
            noise,
            message,
            count: 1,
            first_at: at,
            last_at: at,
            fields,
            users: user.into_iter().collect(),
        },
    );
}

/// The browser messages of a module file that did not load (Chrome,
/// Firefox, Safari): after an update, the tab's files are gone.
const STALE_MESSAGES: &[&str] = &[
    "failed to fetch dynamically imported module",
    "error loading dynamically imported module",
    "importing a module script failed",
    "unable to preload css",
];

/// A browser tab older than the server (Faza 47), not an error of the app.
pub fn is_stale_client(target: &str, message: &str, fields: &serde_json::Map<String, serde_json::Value>) -> bool {
    if target != "frontend" {
        return false;
    }
    if fields.get("kind").and_then(|k| k.as_str()) == Some("stale_client") {
        return true;
    }
    // "chunk_load" is the app's own report of a file that should be there.
    if fields.get("kind").and_then(|k| k.as_str()) == Some("chunk_load") {
        return false;
    }
    let lower = message.to_lowercase();
    STALE_MESSAGES.iter().any(|m| lower.contains(m))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Summary {
    pub errors_24h: usize,
    pub warnings_24h: usize,
    pub last_error_at: Option<DateTime<Utc>>,
}

/// Groups, newest first.
pub fn groups() -> Vec<Group> {
    let Ok(feed) = FEED.lock() else { return Vec::new() };
    let mut out: Vec<Group> = feed.groups.values().cloned().collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.last_at));
    out
}

pub fn summary(now: DateTime<Utc>) -> Summary {
    let Ok(feed) = FEED.lock() else { return Summary { errors_24h: 0, warnings_24h: 0, last_error_at: None } };
    let since = now - chrono::Duration::hours(24);
    Summary {
        errors_24h: feed.error_times.iter().filter(|t| **t > since).count(),
        warnings_24h: feed.warn_times.iter().filter(|t| **t > since).count(),
        last_error_at: feed.error_times.back().copied(),
    }
}

/// Errors since `since` (Faza 52: a series of them within an hour).
pub fn errors_since(since: DateTime<Utc>) -> usize {
    FEED.lock().map_or(0, |feed| feed.error_times.iter().filter(|t| **t > since).count())
}

fn fxhash(s: &str) -> u64 {
    // FNV-1a: stable across runs (std's hasher is randomly seeded).
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_owned() } else { format!("{}…", s.chars().take(max).collect::<String>()) }
}

/// The same message with other numbers, ids, paths and addresses is the same group.
pub fn normalize(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    for word in message.split_inclusive(|c: char| c.is_whitespace() || "(),;=\"'[]{}".contains(c)) {
        let (body, tail) = match word.char_indices().last() {
            Some((i, c)) if c.is_whitespace() || "(),;=\"'[]{}".contains(c) => (&word[..i], &word[i..]),
            _ => (word, ""),
        };
        let replaced = if body.contains('/') && body.len() > 1 {
            "<path>".to_owned()
        } else if body.chars().any(|c| c.is_ascii_digit()) {
            let letters = body.chars().filter(|c| c.is_alphabetic()).count();
            if letters * 2 < body.chars().count() || body.len() >= 16 { "#".to_owned() } else { body.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect() }
        } else {
            body.to_owned()
        };
        out.push_str(&replaced);
        out.push_str(tail);
    }
    out
}

const SECRET_KEYS: &[&str] = &["token", "api_key", "apikey", "api-key", "password", "passwd", "secret", "authorization", "bearer", "x-api-key", "key"];

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// Hides secrets: the value after `token=`, `api_key:`, `password `,
/// `Bearer `...; and long random strings (but not UUIDs).
pub fn mask(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut hide = vec![false; bytes.len()];
    for key in SECRET_KEYS {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(key) {
            let start = from + pos;
            let mut i = start + key.len();
            // A whole word only ("monkey=" is not "key=").
            let word_start = start == 0 || !lower.as_bytes()[start - 1].is_ascii_alphanumeric();
            let mut j = i;
            while j < bytes.len() && matches!(bytes[j], b'=' | b':' | b' ' | b'"' | b'\'') {
                j += 1;
            }
            if word_start && j > i && j < bytes.len() {
                i = j;
                while i < bytes.len() && !matches!(bytes[i], b' ' | b'&' | b',' | b';' | b'"' | b'\'' | b')' | b'}' | b'\n') {
                    hide[i] = true;
                    i += 1;
                }
            }
            from = start + key.len();
        }
    }
    // Long runs of token characters.
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-' | b'+' | b'/' | b'=') {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-' | b'+' | b'=')) {
                i += 1;
            }
            let run = &text[start..i];
            let mixed = run.chars().any(|c| c.is_ascii_digit()) && run.chars().any(|c| c.is_ascii_alphabetic());
            if i - start >= 32 && mixed && !is_uuid(run) {
                for h in hide.iter_mut().take(i).skip(start) {
                    *h = true;
                }
            }
            if i == start {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut hidden = false;
    for (index, c) in text.char_indices() {
        if hide[index] {
            if !hidden {
                out.push_str("•••");
                hidden = true;
            }
        } else {
            hidden = false;
            out.push(c);
        }
    }
    out
}

fn source_of(target: &str, message: &str) -> &'static str {
    match target {
        "ffmpeg" | "ffprobe" => "transcode",
        "frontend" => "client",
        "lisek_server::request_id" => "http",
        t if t.contains("scan") => "scan",
        t if t.contains("metadata") || t.contains("enrich") || t.contains("refresh") || t.contains("identify") => "metadata",
        t if t.contains("auth") || t.contains("device") => "auth",
        t if t.contains("::tv") || t.contains("livetv") || t.contains("iptv") => "tv",
        t if t.contains("games") || t.contains("eye") || t.contains("achievements") => "games",
        t if t.starts_with("sqlx") || t.starts_with("lisek_db") || message.contains("database") => "database",
        _ => "server",
    }
}

/// Known messages, by a piece of their text.
const CODES: &[(&str, &str)] = &[
    ("failed to download image", "image_download_failed"),
    ("failed to save image", "image_save_failed"),
    ("request failed with a server error", "http_5xx"),
    ("games: database error", "games_db"),
    ("TV channel has nothing to plan", "tv_nothing_to_plan"),
    ("planning a TV timeline failed", "tv_plan_failed"),
    ("no image at the media-folder location", "missing_image"),
    ("Output file is empty", "empty_output"),
    ("achievements backfill: one account skipped", "backfill_skipped"),
    ("database pool exhausted", "db_pool"),
    ("slow statement", "slow_query"),
    ("media-folder image write denied", "media_folder_read_only"),
    ("hardware", "hardware"),
    ("login rate limit", "login_limited"),
];

pub fn code_of(target: &str, message: &str) -> Option<String> {
    if let Some((_, code)) = CODES.iter().find(|(text, _)| message.contains(text)) {
        return Some((*code).into());
    }
    match target {
        "ffmpeg" | "ffprobe" => Some("ffmpeg".into()),
        "frontend" => Some("client_error".into()),
        t if t.contains("scan") && message.contains("fail") => Some("scan_failed".into()),
        _ => None,
    }
}

/// Harmless and frequent (Faza 42 made them rare, but old servers' lines
/// and repeats after the window still come).
pub fn is_noise(code: &str) -> bool {
    matches!(code, "missing_image" | "empty_output" | "slow_query")
}

#[cfg(test)]
pub fn clear() {
    if let Ok(mut feed) = FEED.lock() {
        *feed = Feed::default();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The feed is one for the process: tests that fill it take turns.
    pub(crate) static TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn secrets_are_masked() {
        let masked = mask("GET /api/x?token=abc123SECRET&w=342 failed, api_key: 9f8e7d6c5b4a, password=hunter2 Authorization: LisekMovie Token=zzz");
        for secret in ["abc123SECRET", "9f8e7d6c5b4a", "hunter2", "zzz"] {
            assert!(!masked.contains(secret), "{secret} in {masked}");
        }
        assert!(masked.contains("w=342"), "other parameters stay: {masked}");
        let long = mask("sealed AAAAbbbbCCCC1111dddd2222eeee3333ffff4444 end");
        assert!(long.contains("•••") && !long.contains("AAAAbbbb"), "{long}");
        let id = "1a2b3c4d-1111-4222-8333-444455556666";
        assert!(mask(&format!("item {id} missing")).contains(id), "UUIDs stay readable");
        assert_eq!(mask("monkey=banana"), "monkey=banana", "a whole word only");
    }

    #[test]
    fn the_same_message_is_one_group() {
        assert_eq!(normalize("item 12 failed after 300 ms"), normalize("item 7 failed after 41 ms"));
        assert_eq!(
            normalize("no image /var/lib/lisekmovie/config/a.jpg id 1a2b3c4d-1111-4222-8333-444455556666"),
            normalize("no image /var/lib/lisekmovie/config/b.jpg id 9a2b3c4d-1111-4222-8333-444455556666")
        );
        assert_ne!(normalize("scan failed"), normalize("scan finished"));
    }

    /// Faza 47: the report of 21.12.2026 (an old tab after the update) and
    /// the app's own `stale_client` line are one INFO group, outside the
    /// error counters; a `chunk_load` (the file should be there) stays an error.
    #[test]
    fn a_stale_tab_is_information_not_an_error() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let now = Utc::now();
        let with = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), serde_json::Value::String((*v).to_owned()))).collect::<serde_json::Map<_, _>>();
        record(Level::ERROR, "frontend", "[FRONTEND] TypeError: Failed to fetch dynamically imported module: http://10.0.0.250:8096/_app/immutable/nodes/16.DpE7q3t6.js (500 on /admin/notifications)", with(&[("kind", "handle_error"), ("user", "lemon")]), now);
        record(Level::INFO, "frontend", "[FRONTEND] Stale tab after a server update: /_app/immutable/nodes/3.x.js (client a, server b)", with(&[("kind", "stale_client"), ("user", "ala")]), now);
        record(Level::ERROR, "frontend", "[FRONTEND] TypeError: error loading dynamically imported module: /_app/immutable/nodes/4.y.js", with(&[("kind", "handle_error"), ("user", "lemon")]), now);
        record(Level::ERROR, "frontend", "[FRONTEND] TypeError: Failed to fetch dynamically imported module: /x.js (version a)", with(&[("kind", "chunk_load")]), now);
        let groups = groups();
        let stale: Vec<_> = groups.iter().filter(|g| g.code.as_deref() == Some("stale_client")).collect();
        assert_eq!(stale.len(), 1, "one group for every stale tab");
        assert_eq!((stale[0].level.as_str(), stale[0].count, stale[0].users.len()), ("info", 3, 2));
        assert_eq!(groups.iter().filter(|g| g.level == "error").count(), 1, "chunk_load stays an error");
        assert_eq!(summary(now).errors_24h, 1, "stale tabs are not counted");
        clear();
    }

    #[test]
    fn groups_count_and_codes_explain() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let now = Utc::now();
        let field = |k: &str, v: &str| {
            let mut m = serde_json::Map::new();
            m.insert(k.into(), v.into());
            m
        };
        for i in 0..3 {
            record(Level::WARN, "lisek_server::metadata_enrichment", &format!("failed to download image {i}"), field("item_id", "x"), now + chrono::Duration::seconds(i));
        }
        record(Level::ERROR, "lisek_server::request_id", "request failed with a server error", field("request_id", "0123456789abcdef"), now);
        record(Level::WARN, "lisek_server::media", "no image at the media-folder location or the local cache", serde_json::Map::new(), now);
        let groups = groups();
        assert_eq!(groups.len(), 3);
        let image = groups.iter().find(|g| g.code.as_deref() == Some("image_download_failed")).unwrap();
        assert_eq!((image.count, image.source.as_str(), image.noise), (3, "metadata", false));
        assert_eq!(image.last_at, now + chrono::Duration::seconds(2));
        let http = groups.iter().find(|g| g.code.as_deref() == Some("http_5xx")).unwrap();
        assert_eq!((http.level.as_str(), http.source.as_str()), ("error", "http"));
        assert_eq!(http.fields["request_id"], "0123456789abcdef");
        assert!(groups.iter().find(|g| g.code.as_deref() == Some("missing_image")).unwrap().noise);
        let s = summary(now + chrono::Duration::seconds(5));
        assert_eq!((s.errors_24h, s.warnings_24h), (1, 4));
        assert_eq!(summary(now + chrono::Duration::days(2)).errors_24h, 0, "only the last 24 hours");
    }

    #[test]
    fn many_events_stay_bounded_and_quick() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let started = std::time::Instant::now();
        for i in 0..20_000 {
            // Different words: different groups.
            let word: String = i.to_string().chars().map(|c| char::from(b'a' + (c as u8 - b'0'))).collect();
            record(Level::WARN, "lisek_server::x", &format!("problem {word}"), serde_json::Map::new(), Utc::now());
        }
        assert!(groups().len() <= MAX_GROUPS);
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
        clear();
    }
}
