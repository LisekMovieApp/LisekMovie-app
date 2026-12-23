//! Faza 50: what a provider sends is data from strangers. The server runs
//! every match through [`clean_match`] and its siblings before anything is
//! stored or shown: no HTML, no control characters, no endless texts, and
//! only `http(s)` links.

use serde_json::Value;

use crate::{ProviderCandidate, ProviderEpisode, ProviderMatch, ProviderPersonDetails};

/// Longest description kept (characters).
pub const MAX_TEXT: usize = 20_000;
/// Longest title or name kept (characters).
pub const MAX_NAME: usize = 500;
/// Longest link kept (bytes).
const MAX_URL: usize = 2_000;
const MAX_LIST: usize = 1_000;
const MAX_DEPTH: usize = 12;

const TAGS: &[&str] = &[
    "a",
    "b",
    "i",
    "u",
    "p",
    "br",
    "em",
    "strong",
    "span",
    "div",
    "ul",
    "ol",
    "li",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "img",
    "script",
    "style",
    "iframe",
    "svg",
    "object",
    "embed",
    "form",
    "input",
    "button",
    "link",
    "meta",
    "center",
    "font",
    "small",
    "sup",
    "sub",
    "blockquote",
    "code",
    "pre",
    "table",
    "tr",
    "td",
    "th",
    "hr",
    "video",
    "audio",
    "source",
    "base",
    "math",
    "body",
    "html",
    "head",
    "title",
    "textarea",
    "details",
    "marquee",
    "s",
    "del",
];

/// The length of the HTML tag at the start of `text` (`<br />`, `</i>`),
/// and whether it breaks a line. A `<` that starts no known tag ("5 < 6",
/// "<3") is text.
fn tag_at(text: &str) -> Option<(usize, bool, &str)> {
    let rest = text.strip_prefix('<')?;
    let name_part = rest.strip_prefix('/').unwrap_or(rest);
    if name_part.starts_with("!--") {
        let end = text.find("-->").map_or(text.len(), |e| e + 3);
        return Some((end, false, ""));
    }
    let len = name_part
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(name_part.len());
    let name = TAGS
        .iter()
        .find(|t| t.eq_ignore_ascii_case(&name_part[..len]))?;
    let after = &name_part[len..];
    if !after.is_empty() && !after.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/')
    {
        return None;
    }
    let end = text.find('>').map_or(text.len(), |e| e + 1);
    Some((end, matches!(*name, "br" | "p" | "li" | "div"), name))
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "hellip" => '…',
        "ndash" => '–',
        "mdash" => '—',
        "rsquo" => '’',
        "lsquo" => '‘',
        "rdquo" => '”',
        "ldquo" => '“',
        _ => {
            let code = name.strip_prefix('#')?;
            let n = match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => code.parse().ok()?,
            };
            char::from_u32(n)?
        }
    })
}

/// Characters that never belong in shown text: control characters and the
/// invisible ones that turn the reading direction around.
fn hidden(c: char) -> bool {
    (c.is_control() && c != '\n')
        || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// Plain text out of a provider's text: HTML tags go (`<br>` becomes a new
/// line, the content of `<script>` and `<style>` goes with them), entities
/// are resolved, control characters dropped, at most `max` characters.
pub fn plain(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max * 4));
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && let Some((len, breaks, name)) = tag_at(rest)
        {
            if breaks && !out.ends_with('\n') {
                out.push('\n');
            }
            let opened = !rest.starts_with("</");
            rest = &rest[len..];
            if opened && matches!(name, "script" | "style") {
                let close = format!("</{name}");
                let lower = rest.to_ascii_lowercase();
                rest = lower.find(&close).map_or("", |at| &rest[at..]);
            }
            continue;
        }
        if c == '&'
            && let Some(end) = rest.bytes().take(12).position(|b| b == b';')
            && let Some(resolved) = rest.get(1..end).and_then(entity)
        {
            if !hidden(resolved) {
                out.push(resolved);
            }
            rest = &rest[end + 1..];
            continue;
        }
        match c {
            '\r' => {}
            '\t' => out.push(' '),
            c if hidden(c) => {}
            c => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    let mut trimmed = out.trim().to_owned();
    while trimmed.contains("\n\n\n") {
        trimmed = trimmed.replace("\n\n\n", "\n\n");
    }
    if let Some((cut, _)) = trimmed.char_indices().nth(max) {
        trimmed.truncate(cut);
    }
    trimmed
}

/// One line: a title, a name.
pub fn line(text: &str) -> String {
    plain(text, MAX_NAME)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// An `http(s)` link with a host and without a user name, else nothing.
pub fn url(value: &str) -> Option<String> {
    let value = value.trim();
    if value.len() > MAX_URL
        || value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let parsed = reqwest::Url::parse(value).ok()?;
    let ok = matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some_and(|h| !h.is_empty())
        && parsed.username().is_empty()
        && parsed.password().is_none();
    ok.then(|| value.to_owned())
}

fn is_url_key(key: &str) -> bool {
    key == "url" || key.ends_with("_url")
}

fn is_long_key(key: &str) -> bool {
    matches!(
        key,
        "overview" | "biography" | "description" | "plot" | "content"
    )
}

/// Cleans a JSON value in place; keys keep their names.
pub fn value(value: &mut Value) {
    walk("", value, 0);
}

fn walk(key: &str, value: &mut Value, depth: usize) {
    if depth > MAX_DEPTH {
        *value = Value::Null;
        return;
    }
    match value {
        Value::String(s) => {
            if is_url_key(key) {
                // An empty link stays empty (some fields say "none" so).
                if !s.is_empty() {
                    *value = url(s).map_or(Value::Null, Value::String);
                }
            } else if is_long_key(key) {
                *s = plain(s, MAX_TEXT);
            } else {
                *s = line(s);
            }
        }
        Value::Array(items) => {
            items.truncate(MAX_LIST);
            items.iter_mut().for_each(|v| walk(key, v, depth + 1));
        }
        Value::Object(map) => map.iter_mut().for_each(|(k, v)| walk(k, v, depth + 1)),
        _ => {}
    }
}

fn opt_url(field: &mut Option<String>) {
    *field = field.take().and_then(|u| url(&u));
}

fn opt_line(field: &mut Option<String>) {
    *field = field.take().map(|t| line(&t)).filter(|t| !t.is_empty());
}

fn opt_text(field: &mut Option<String>) {
    *field = field
        .take()
        .map(|t| plain(&t, MAX_TEXT))
        .filter(|t| !t.is_empty());
}

pub fn clean_match(matched: &mut ProviderMatch) {
    value(&mut matched.fields);
    opt_url(&mut matched.poster_url);
    opt_url(&mut matched.backdrop_url);
    opt_url(&mut matched.logo_url);
    opt_url(&mut matched.banner_url);
    for person in matched.people.iter_mut().flatten() {
        person.name = line(&person.name);
        opt_line(&mut person.character);
        opt_url(&mut person.profile_url);
    }
    matched.seasons.truncate(MAX_LIST);
    for season in &mut matched.seasons {
        opt_line(&mut season.name);
        opt_text(&mut season.overview);
        opt_url(&mut season.poster_url);
    }
}

pub fn clean_candidate(candidate: &mut ProviderCandidate) {
    candidate.title = line(&candidate.title);
    candidate.overview = plain(&candidate.overview, MAX_TEXT);
    opt_url(&mut candidate.poster_url);
}

pub fn clean_episode(episode: &mut ProviderEpisode) {
    opt_line(&mut episode.title);
    opt_text(&mut episode.overview);
    opt_url(&mut episode.still_url);
    opt_line(&mut episode.air_date);
}

pub fn clean_person(person: &mut ProviderPersonDetails) {
    person.name = line(&person.name);
    person.biography = plain(&person.biography, MAX_TEXT);
    opt_line(&mut person.birth_place);
    opt_url(&mut person.profile_url);
}
