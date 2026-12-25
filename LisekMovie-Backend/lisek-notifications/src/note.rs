//! What a message says, before it takes the form of one service: an event's
//! payload (as its target may see it) put into words of one language.

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::i18n::{Lang, count, fill, find, t};
use crate::template::Values;
use crate::{kinds, text};

/// One line of details: "Library: Films".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub label: String,
    pub value: String,
}

/// A message ready to be formatted. Plain text throughout: every service
/// escapes it in its own way.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Note {
    pub kind: String,
    pub emoji: &'static str,
    /// 0xRRGGBB.
    pub color: u32,
    /// "New film".
    pub headline: String,
    /// "The Fox (2020)".
    pub title: String,
    /// The description, or the list of a summary.
    pub body: String,
    pub fields: Vec<Field>,
    /// `(item | album | audiobook | ebook, id)`.
    pub picture: Option<(String, String)>,
    /// The title's page in the web app, when the server's address is known.
    pub link: Option<String>,
    pub at: Option<DateTime<Utc>>,
    pub values: Values,
}

impl Note {
    /// "New film: The Fox (2020)".
    pub fn first_line(&self) -> String {
        match (self.headline.is_empty(), self.title.is_empty()) {
            (false, false) => format!("{}: {}", self.headline, self.title),
            (false, true) => self.headline.clone(),
            _ => self.title.clone(),
        }
    }

    /// Everything as plain text, the first line apart.
    pub fn rest(&self) -> String {
        let mut parts = Vec::new();
        if !self.fields.is_empty() {
            parts.push(self.fields.iter().map(|f| format!("{}: {}", f.label, f.value)).collect::<Vec<_>>().join("\n"));
        }
        if !self.body.is_empty() {
            parts.push(self.body.clone());
        }
        parts.join("\n\n")
    }

    pub fn text(&self) -> String {
        let rest = self.rest();
        if rest.is_empty() { self.first_line() } else { format!("{}\n{rest}", self.first_line()) }
    }

    /// The administrator's template instead of the usual words: its first
    /// line is the headline, the rest the body.
    pub fn with_template(mut self, template: &str) -> Result<Note, crate::template::TemplateError> {
        let text = crate::template::render(template, &self.values)?;
        if text.is_empty() {
            return Ok(self);
        }
        let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
        self.headline = String::new();
        self.title = first.to_owned();
        self.body = rest.trim_start_matches('\n').to_owned();
        self.fields = Vec::new();
        Ok(self)
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key].as_str().filter(|s| !s.trim().is_empty())
}

/// One line, clipped: everything that comes from titles, files and people.
fn clean(value: &str, max: usize) -> String {
    text::clip(&text::line(value), max)
}

fn field(out: &mut Vec<Field>, lang: Lang, label: &str, value: Option<String>) {
    if let Some(value) = value.filter(|v| !v.is_empty()) {
        out.push(Field { label: t(lang, label), value });
    }
}

fn title_of(item: &Value, lang: Lang) -> String {
    let title = str_of(item, "title").map_or_else(|| t(lang, "unknown_title"), |v| clean(v, 200));
    match item["year"].as_i64() {
        Some(year) => format!("{title} ({year})"),
        None => title,
    }
}

/// "1 h 38 min".
fn length(seconds: i64) -> Option<String> {
    let minutes = seconds / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => None,
        (0, m) => Some(format!("{m} min")),
        (h, 0) => Some(format!("{h} h")),
        (h, m) => Some(format!("{h} h {m} min")),
    }
}

/// "4.2 GB".
pub fn size(bytes: i64) -> String {
    let units = ["B", "kB", "MB", "GB", "TB"];
    let mut value = bytes.max(0) as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < units.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit < 2 || value >= 100.0 { format!("{value:.0} {}", units[unit]) } else { format!("{value:.1} {}", units[unit]) }
}

/// "1080p, HEVC, 4.2 GB".
fn file_facts(v: &Value) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(h) = v["height"].as_i64() {
        parts.push(format!("{h}p"));
    }
    if let Some(c) = str_of(v, "video_codec") {
        parts.push(clean(c, 20).to_uppercase());
    }
    if let Some(b) = v["size_bytes"].as_i64() {
        parts.push(size(b));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// "60 films, 12 series".
fn counts(counts: &Value, lang: Lang) -> String {
    let mut out: Vec<(i64, String)> = counts
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let (kind, n) = (c["type"].as_str()?, c["count"].as_i64()?);
            find(lang, &format!("count.{kind}.many"))?;
            (n > 0).then(|| (n, count(lang, &format!("count.{kind}"), n)))
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.0));
    out.into_iter().map(|c| c.1).collect::<Vec<_>>().join(", ")
}

/// The titles of a summary, a line each, and how many more there are.
fn list(items: &Value, total: i64, lang: Lang, max: usize) -> String {
    let all: Vec<&Value> = items.as_array().into_iter().flatten().collect();
    let mut lines: Vec<String> = all
        .iter()
        .take(max)
        .map(|entry| {
            let title = title_of(&entry["item"], lang);
            match str_of(entry, "episodes_label") {
                Some(label) => format!("• {title}, {}", clean(label, 120)),
                None => format!("• {title}"),
            }
        })
        .collect();
    let more = total - lines.len() as i64;
    if more > 0 && !lines.is_empty() {
        lines.push(fill(lang, "text.more", &[("n", &more.to_string())]));
    }
    lines.join("\n")
}

fn game_name(v: &Value, lang: Lang) -> String {
    let key = v["game"].as_str().unwrap_or_default();
    find(lang, &format!("game.{key}")).map_or_else(|| clean(key, 60), str::to_owned)
}

/// "Hard", "Hard, no walls".
fn level_name(v: &Value, lang: Lang) -> String {
    let named = |group: &str, key: &str| v[key].as_str().and_then(|k| find(lang, &format!("{group}.{k}")));
    match (named("level", "difficulty"), named("mode", "mode")) {
        (Some(level), Some(mode)) => format!("{level}, {mode}"),
        (Some(one), None) | (None, Some(one)) => one.to_owned(),
        (None, None) => v["difficulty"].as_str().map(|d| clean(d, 40)).unwrap_or_default(),
    }
}

fn player(v: &Value, key: &str, lang: Lang) -> String {
    str_of(v, key).map_or_else(|| t(lang, "somebody"), |n| clean(n, 60))
}

/// How the words of one target are chosen.
#[derive(Debug, Clone, Copy)]
pub struct Style<'a> {
    pub lang: Lang,
    /// `https://lisek.example.com`, for links to titles.
    pub site: Option<&'a str>,
}

fn link(style: Style<'_>, item: &Value) -> Option<String> {
    let site = style.site?.trim_end_matches('/');
    let id = item["item_id"].as_str().or(item["id"].as_str())?;
    // Only the pages of films and series are the same for every kind of item.
    matches!(item["type"].as_str(), Some("movie" | "series" | "episode") | None).then(|| format!("{site}/media/{id}"))
}

fn media(note: &mut Note, p: &Value, style: Style<'_>) {
    let lang = style.lang;
    let change = p["change"].as_str().unwrap_or("new");
    if change == "summary" {
        let total = p["total"].as_i64().unwrap_or(0);
        let what = counts(&p["counts"], lang);
        let titles = count(lang, "count.title", total);
        let key = match note.kind.as_str() {
            kinds::MEDIA_REUPLOADED => "headline.reuploaded",
            kinds::MEDIA_MISSING => "headline.missing_many",
            kinds::MEDIA_RESTORED => "headline.restored_many",
            _ => "headline.summary",
        };
        note.headline = if key == "headline.summary" { fill(lang, key, &[("n", &titles)]) } else { format!("{} ({total})", t(lang, key)) };
        note.title = what;
        note.body = list(&p["newest"], total, lang, 10);
        let library = str_of(&p["library"], "name").map(|n| clean(n, 100));
        if p["first_scan"] == true {
            note.fields.push(Field { label: t(lang, "headline.first_scan"), value: library.clone().unwrap_or_default() });
        } else {
            field(&mut note.fields, lang, "label.library", library.clone());
        }
        note.values.insert("count", total.to_string());
        note.values.insert("library", library.unwrap_or_default());
        return;
    }
    let item = &p["item"];
    let kind = item["type"].as_str().unwrap_or("movie");
    let many = p["episodes_total"].as_i64().unwrap_or(1) > 1;
    note.headline = match change {
        "new_series" => t(lang, "headline.new_series"),
        "new_season" => t(lang, "headline.new_season"),
        "new_episodes" => t(lang, if many { "headline.new_episodes" } else { "headline.new_episode" }),
        "reuploaded" => t(lang, "headline.reuploaded"),
        "missing" => t(lang, if many { "headline.missing_many" } else { "headline.missing" }),
        "restored" => t(lang, if many { "headline.restored_many" } else { "headline.restored" }),
        _ => t(lang, &format!("headline.new.{kind}")),
    };
    note.title = title_of(item, lang);
    note.link = link(style, item);
    note.picture = item["item_id"].as_str().map(|id| (if matches!(kind, "album" | "audiobook" | "ebook") { kind.to_owned() } else { "item".to_owned() }, id.to_owned()));
    let seasons: Vec<String> = p["seasons"].as_array().into_iter().flatten().filter_map(Value::as_i64).map(|s| s.to_string()).collect();
    let label = str_of(p, "episodes_label").map(|l| clean(l, 200));
    let first = &p["episodes"][0];
    let one_title = (!many).then(|| str_of(first, "title").map(|v| clean(v, 120))).flatten();
    let fields = &mut note.fields;
    let author_label = if matches!(kind, "album" | "concert") { "label.artist" } else { "label.author" };
    field(fields, lang, author_label, str_of(item, "author").map(|a| clean(a, 120)));
    field(fields, lang, "label.season", (!seasons.is_empty()).then(|| seasons.join(", ")));
    field(fields, lang, "label.episodes", label.clone().map(|l| one_title.as_ref().map_or(l.clone(), |name| format!("{l} {name}"))));
    let genres = item["genres"].as_array().into_iter().flatten().filter_map(Value::as_str).take(5).map(|g| clean(g, 40)).collect::<Vec<_>>().join(", ");
    let news = matches!(note.kind.as_str(), kinds::MEDIA_ADDED);
    let rating = item["rating"].as_f64().filter(|r| *r > 0.0).map(|r| format!("{r:.1}/10"));
    if news {
        field(fields, lang, "label.genres", Some(genres.clone()));
        field(fields, lang, "label.rating", rating.clone());
        field(fields, lang, "label.duration", item["duration_seconds"].as_i64().and_then(length));
    }
    if change == "reuploaded" {
        let facts = if p["reupload"].is_object() { &p["reupload"] } else { &first["reupload"] };
        field(fields, lang, "label.before", file_facts(&facts["before"]));
        field(fields, lang, "label.after", file_facts(&facts["after"]));
    }
    let library = str_of(&item["library"], "name").map(|n| clean(n, 100));
    field(fields, lang, "label.library", library.clone());
    field(fields, lang, "label.path", str_of(item, "path").or(str_of(first, "path")).map(|v| clean(v, 300)));
    let overview = str_of(item, "overview").map(|o| clean(o, 500)).unwrap_or_default();
    if news {
        note.body = overview.clone();
    }
    let values = &mut note.values;
    values.insert("title", str_of(item, "title").map(|v| clean(v, 200)).unwrap_or_default());
    values.insert("year", item["year"].as_i64().map(|y| y.to_string()).unwrap_or_default());
    values.insert("season", seasons.join(", "));
    values.insert("episodes", label.unwrap_or_default());
    values.insert("type", find(lang, &format!("type.{kind}")).unwrap_or_default().to_owned());
    values.insert("library", library.unwrap_or_default());
    values.insert("overview", overview);
    values.insert("genres", genres);
    values.insert("rating", rating.unwrap_or_default());
    values.insert("author", str_of(item, "author").map(|a| clean(a, 120)).unwrap_or_default());
    values.insert("count", p["episodes_total"].as_i64().unwrap_or(1).to_string());
}

fn other(note: &mut Note, p: &Value, style: Style<'_>) {
    let lang = style.lang;
    match note.kind.as_str() {
        kinds::SCAN_COMPLETED => {
            let status = match p["status"].as_str() {
                Some("failed") => "failed",
                Some("cancelled") => "cancelled",
                _ => "completed",
            };
            note.headline = t(lang, &format!("headline.scan.{status}"));
            note.title = str_of(&p["library"], "name").map(|n| clean(n, 100)).unwrap_or_default();
            for (label, key) in [("label.added", "added"), ("label.changed", "changed"), ("label.removed", "removed"), ("label.errors", "unreadable_files")] {
                field(&mut note.fields, lang, label, p[key].as_i64().filter(|n| *n > 0).map(|n| n.to_string()));
            }
            field(&mut note.fields, lang, "label.duration", p["duration_seconds"].as_i64().and_then(length));
            if p["first_scan"] == true {
                note.body = t(lang, "text.scan_first");
            } else if note.fields.is_empty() {
                note.body = t(lang, "text.no_changes");
            }
            note.values.insert("library", note.title.clone());
            note.values.insert("count", p["added"].as_i64().unwrap_or(0).to_string());
        }
        kinds::WARNING_OPENED => {
            note.headline = t(lang, "headline.warning");
            let kind = p["kind"].as_str().unwrap_or("other");
            note.title = find(lang, &format!("warning.{kind}")).or(find(lang, "warning.other")).unwrap_or_default().to_owned();
            let library = str_of(&p["library"], "name").map(|n| clean(n, 100));
            let n = p["count"].as_i64().unwrap_or(1);
            if n > 1 {
                note.body = fill(lang, "text.warning_count", &[("n", &n.to_string())]);
            }
            let names: Vec<String> = p["examples"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| str_of(e, "title").or(str_of(e, "path")).map(|v| (v, e)))
                .take(5)
                .map(|(v, e)| {
                    let place = text::episode_ranges(&e["season"].as_i64().zip(e["episode"].as_i64()).map(|(s, n)| text::Episode { season: s as i32, number: n as i32, end: None }).into_iter().collect::<Vec<_>>());
                    format!("• {} {place}", clean(v, 200)).trim_end().to_owned()
                })
                .collect();
            if !names.is_empty() {
                note.body = [note.body.clone(), names.join("\n")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
            }
            field(&mut note.fields, lang, "label.library", library.clone());
            field(&mut note.fields, lang, "label.path", str_of(p, "path").map(|v| clean(v, 300)));
            note.values.insert("title", note.title.clone());
            note.values.insert("library", library.unwrap_or_default());
            note.values.insert("count", n.to_string());
        }
        kinds::REPORT_CREATED => {
            note.headline = t(lang, "headline.report");
            let category = p["category"].as_str().unwrap_or("other");
            note.title = str_of(&p["item"], "title").map(|v| clean(v, 200)).unwrap_or_default();
            field(&mut note.fields, lang, "label.category", find(lang, &format!("report.{category}")).or(find(lang, "report.other")).map(str::to_owned));
            note.body = str_of(p, "excerpt").map(|v| clean(v, 280)).unwrap_or_default();
            note.values.insert("title", note.title.clone());
            note.values.insert("overview", note.body.clone());
        }
        kinds::RECORD_BROKEN | kinds::ACHIEVEMENT_RARE | kinds::DAILY_LEADER | kinds::DAILY_PERFECT => game(note, p, lang),
        kinds::UPDATE_AVAILABLE => {
            note.headline = t(lang, "headline.update");
            let version = str_of(p, "version").map(|v| clean(v, 60)).unwrap_or_default();
            note.title = version.clone();
            let key = if p["mode"] == "commits" { "text.update_commits" } else { "text.update_release" };
            note.body = fill(lang, key, &[("version", &version), ("current", &str_of(p, "current").map(|v| clean(v, 60)).unwrap_or_default())]);
            note.link = str_of(p, "url").filter(|u| u.starts_with("https://github.com/")).map(str::to_owned);
            note.values.insert("version", version);
        }
        kinds::HEALTH => {
            note.headline = t(lang, "headline.health");
            note.body = match p["kind"].as_str() {
                Some("disk_low") => {
                    fill(lang, "text.health.disk_low", &[("free", &size(p["free_bytes"].as_i64().unwrap_or(0))), ("total", &size(p["total_bytes"].as_i64().unwrap_or(0)))])
                }
                Some("errors") => fill(lang, "text.health.errors", &[("n", &p["count"].as_i64().unwrap_or(0).to_string())]),
                Some("target_paused") => fill(lang, "text.health.target_paused", &[("name", &str_of(p, "name").map(|v| clean(v, 100)).unwrap_or_default())]),
                _ => String::new(),
            };
            field(&mut note.fields, lang, "label.path", str_of(p, "path").map(|v| clean(v, 300)));
        }
        kinds::WEEKLY => weekly(note, p, lang),
        _ => note.headline = clean(&note.kind, 100),
    }
}

fn game(note: &mut Note, p: &Value, lang: Lang) {
    let game = game_name(p, lang);
    let level = level_name(p, lang);
    let who = player(p, "player", lang);
    let score = p["score"].as_i64().map(|s| s.to_string()).unwrap_or_default();
    match note.kind.as_str() {
        kinds::RECORD_BROKEN => {
            let first = p["first"] == true;
            note.headline = match p["period"].as_str() {
                _ if first => t(lang, "headline.first_record"),
                Some("today") => t(lang, "text.period.today"),
                Some("week") => t(lang, "text.period.week"),
                _ => t(lang, "headline.record"),
            };
            note.title = if level.is_empty() { game.clone() } else { format!("{game} ({level})") };
            let previous = p["previous_score"].as_i64().map(|s| s.to_string()).unwrap_or_default();
            let before = player(p, "previous_player", lang);
            let words = [("player", who.as_str()), ("game", &game), ("level", &level), ("score", &score), ("previous", &previous), ("previous_player", &before)];
            note.body = fill(lang, if first { "text.first_record" } else { "text.record" }, &words);
            note.values.insert("previous", previous);
            if !first {
                note.values.insert("previous_player", before);
            }
        }
        kinds::ACHIEVEMENT_RARE => {
            note.headline = t(lang, "headline.achievement");
            let name = str_of(p, if lang == Lang::Pl { "name_pl" } else { "name_en" }).map(|v| clean(v, 100));
            note.body = match &name {
                Some(name) => fill(lang, "text.achievement", &[("player", &who), ("name", name), ("game", &game)]),
                None => fill(lang, "text.achievement_secret", &[("player", &who), ("game", &game)]),
            };
            if let Some(r) = p["rarity"].as_f64() {
                note.body = format!("{} {}", note.body, fill(lang, "text.achievement_rarity", &[("percent", &format!("{r}"))]));
            }
            note.title = name.unwrap_or_default();
        }
        kinds::DAILY_LEADER => {
            note.headline = t(lang, "headline.daily_leader");
            note.body = fill(lang, "text.daily_leader", &[("player", &who), ("score", &score)]);
        }
        _ => {
            note.headline = t(lang, "headline.daily_perfect");
            let n = |key: &str| p[key].as_i64().unwrap_or(0).to_string();
            note.body = fill(lang, "text.daily_perfect", &[("player", &who), ("correct", &n("correct")), ("total", &n("total"))]);
        }
    }
    note.values.insert("game", game);
    note.values.insert("level", level);
    note.values.insert("player", who);
    note.values.insert("score", score);
    note.values.insert("title", note.title.clone());
}

/// The week in one message: what is new, what was watched, records.
fn weekly(note: &mut Note, p: &Value, lang: Lang) {
    note.headline = t(lang, "headline.weekly");
    let total = p["total"].as_i64().unwrap_or(0);
    if total > 0 {
        note.title = counts(&p["counts"], lang);
    }
    let mut parts = Vec::new();
    let new = list(&p["newest"], total, lang, 8);
    if !new.is_empty() {
        parts.push(new);
    }
    let watched: Vec<String> = p["watched"].as_array().into_iter().flatten().take(5).map(|w| format!("• {}", title_of(w, lang))).collect();
    if !watched.is_empty() {
        parts.push(format!("{}:\n{}", t(lang, "text.weekly.watched"), watched.join("\n")));
    }
    let records: Vec<String> = p["records"]
        .as_array()
        .into_iter()
        .flatten()
        .take(5)
        .map(|r| format!("• {} ({}): {}, {}", game_name(r, lang), level_name(r, lang), r["score"].as_i64().unwrap_or(0), player(r, "player", lang)))
        .collect();
    if !records.is_empty() {
        parts.push(format!("{}:\n{}", t(lang, "text.weekly.records"), records.join("\n")));
    }
    note.body = if parts.is_empty() { t(lang, "text.weekly.empty") } else { parts.join("\n\n") };
    note.values.insert("count", total.to_string());
}

/// Colour and emoji per kind of event.
fn look(kind: &str, payload: &Value) -> (u32, &'static str) {
    match kind {
        kinds::MEDIA_ADDED => match payload["item"]["type"].as_str() {
            Some("series" | "episode") => (0x3b82f6, "📺"),
            Some("concert" | "album") => (0xa855f7, "🎵"),
            Some("audiobook") => (0x14b8a6, "🎧"),
            Some("ebook") => (0x14b8a6, "📖"),
            _ => (0xd4af37, "🎬"),
        },
        kinds::MEDIA_REUPLOADED => (0x22c55e, "♻️"),
        kinds::MEDIA_MISSING => (0xef4444, "❌"),
        kinds::MEDIA_RESTORED => (0x22c55e, "✅"),
        kinds::SCAN_COMPLETED => (if payload["status"] == "completed" { 0x6b7280 } else { 0xef4444 }, "🔍"),
        kinds::WARNING_OPENED | kinds::HEALTH => (0xf59e0b, "⚠️"),
        kinds::REPORT_CREATED => (0xf97316, "📝"),
        kinds::RECORD_BROKEN | kinds::DAILY_LEADER => (0xd4af37, "🏆"),
        kinds::ACHIEVEMENT_RARE | kinds::DAILY_PERFECT => (0xd4af37, "🏅"),
        kinds::UPDATE_AVAILABLE => (0x3b82f6, "⬆️"),
        _ => (0xd4af37, "🦊"),
    }
}

/// An event in words.
pub fn compose(kind: &str, payload: &Value, at: Option<DateTime<Utc>>, style: Style<'_>) -> Note {
    let (color, emoji) = look(kind, payload);
    let mut note = Note { kind: kind.to_owned(), emoji, color, at, ..Note::default() };
    if kind.starts_with("media.") {
        media(&mut note, payload, style);
    } else {
        other(&mut note, payload, style);
    }
    note.values.insert("headline", note.headline.clone());
    note.values.insert("link", note.link.clone().unwrap_or_default());
    note
}

/// Many events in one message: the day's summary, or more at once than a
/// target wants one by one.
pub fn digest(notes: &[Note], daily: bool, style: Style<'_>) -> Note {
    let lang = style.lang;
    let events = count(lang, "count.event", notes.len() as i64);
    let headline = if daily { t(lang, "headline.digest") } else { fill(lang, "headline.batch", &[("n", &events)]) };
    let title = if daily { events } else { String::new() };
    let mut lines: Vec<String> = notes
        .iter()
        .take(25)
        .map(|n| {
            let episodes = n.values.get("episodes").filter(|e| !e.is_empty()).map(|e| format!(", {e}")).unwrap_or_default();
            // A sentence says more than a headline about games and the server.
            let line = if n.kind.starts_with("game.") || n.kind.starts_with("server.") { text::line(&n.body) } else { format!("{}{episodes}", n.first_line()) };
            format!("• {}", text::clip(&line, 200))
        })
        .collect();
    if notes.len() > lines.len() {
        lines.push(fill(lang, "text.more", &[("n", &(notes.len() - lines.len()).to_string())]));
    }
    Note { kind: "digest".into(), emoji: "🦊", color: 0xd4af37, headline, title, body: lines.join("\n"), at: notes.last().and_then(|n| n.at), ..Note::default() }
}

/// The message of the "Send a test" button.
pub fn test(name: &str, lang: Lang) -> Note {
    Note { kind: "test".into(), emoji: "🦊", color: 0xd4af37, headline: t(lang, "headline.test"), body: fill(lang, "text.test", &[("name", &clean(name, 100))]), ..Note::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PL: Style<'static> = Style { lang: Lang::Pl, site: None };
    const EN: Style<'static> = Style { lang: Lang::En, site: Some("https://lisek.example.com/") };

    fn film() -> Value {
        json!({"change": "new", "item": {"type": "movie", "item_id": "11111111-1111-4111-8111-111111111111", "library": {"name": "Filmy"}, "title": "Lis", "year": 2020,
            "overview": "O lisie.", "genres": ["Dramat", "Komedia"], "rating": 7.46, "duration_seconds": 5880}})
    }

    #[test]
    fn a_film_in_two_languages() {
        let note = compose(kinds::MEDIA_ADDED, &film(), None, PL);
        assert_eq!(note.text(), "Nowy film: Lis (2020)\nGatunki: Dramat, Komedia\nOcena: 7.5/10\nCzas: 1 h 38 min\nBiblioteka: Filmy\n\nO lisie.");
        assert_eq!(note.link, None);
        let note = compose(kinds::MEDIA_ADDED, &film(), None, EN);
        assert_eq!((note.first_line().as_str(), note.link.as_deref()), ("New film: Lis (2020)", Some("https://lisek.example.com/media/11111111-1111-4111-8111-111111111111")));
        assert_eq!(note.picture, Some(("item".into(), "11111111-1111-4111-8111-111111111111".into())));
    }

    #[test]
    fn episodes_a_season_and_a_summary() {
        let mut p = json!({"change": "new_episodes", "item": {"type": "series", "title": "Ranczo", "library": {"name": "Seriale"}}, "seasons": [2], "episodes_label": "S02E04-E06", "episodes_total": 3, "episodes": [{"title": "A"}]});
        assert_eq!(compose(kinds::MEDIA_ADDED, &p, None, PL).text(), "Nowe odcinki: Ranczo\nSezon: 2\nOdcinki: S02E04-E06\nBiblioteka: Seriale");
        p["episodes_total"] = 1.into();
        p["episodes_label"] = "S02E04".into();
        assert_eq!(compose(kinds::MEDIA_ADDED, &p, None, PL).text(), "Nowy odcinek: Ranczo\nSezon: 2\nOdcinki: S02E04 A\nBiblioteka: Seriale");
        let p = json!({"change": "summary", "total": 140, "library": {"name": "Nowa"}, "counts": [{"type": "series", "count": 12, "episodes": 400}, {"type": "movie", "count": 128}],
            "newest": [{"item": {"title": "Lis", "year": 2020}}, {"item": {"title": "Ranczo"}, "episodes_label": "S01E01-E10"}]});
        assert_eq!(compose(kinds::MEDIA_ADDED, &p, None, PL).text(), "Dodano 140 pozycji: 128 filmów, 12 seriali\nBiblioteka: Nowa\n\n• Lis (2020)\n• Ranczo, S01E01-E10\ni jeszcze 138");
        assert_eq!(compose(kinds::MEDIA_ADDED, &p, None, EN).first_line(), "Added: 140 titles: 128 films, 12 series");
        assert_eq!(compose(kinds::MEDIA_MISSING, &p, None, EN).headline, "Files missing (140)");
    }

    #[test]
    fn a_reupload_says_what_changed() {
        let p = json!({"change": "reuploaded", "item": {"type": "movie", "title": "Lis"}, "reupload": {"before": {"height": 480, "size_bytes": 734003200, "video_codec": "mpeg4"}, "after": {"height": 2160, "size_bytes": 15200000000i64, "video_codec": "hevc"}}});
        assert_eq!(compose(kinds::MEDIA_REUPLOADED, &p, None, PL).text(), "Zreuploadowano: Lis\nPrzed: 480p, MPEG4, 734 MB\nPo: 2160p, HEVC, 15.2 GB");
    }

    #[test]
    fn games() {
        let mut p = json!({"game": "flappy-fox", "difficulty": "hard", "mode": "classic", "period": "all", "score": 87, "previous_score": 74, "player": "Ada", "previous_player": "Olek"});
        assert_eq!(compose(kinds::RECORD_BROKEN, &p, None, PL).body, "Ada pobija rekord w Flappy Fox (Trudny): 87, poprzedni: 74 (Olek)");
        p["previous_player"] = Value::Null;
        p["player"] = Value::Null;
        assert_eq!(compose(kinds::RECORD_BROKEN, &p, None, PL).body, "Ktoś pobija rekord w Flappy Fox (Trudny): 87, poprzedni: 74 (Ktoś)");
        p["mode"] = "nowalls".into();
        assert_eq!(compose(kinds::RECORD_BROKEN, &p, None, EN).title, "Flappy Fox (Hard, no walls)");
        let p = json!({"game": "lisie-oko", "secret": true, "player": "Ada", "rarity": 1.5});
        assert_eq!(compose(kinds::ACHIEVEMENT_RARE, &p, None, PL).body, "Ada zdobywa tajne osiągnięcie (Lisie Oko) Ma je 1.5% graczy.");
    }

    #[test]
    fn every_kind_says_something_even_without_a_payload() {
        for kind in kinds::ALL {
            for style in [PL, EN] {
                let note = compose(kind, &json!({}), None, style);
                assert!(!note.headline.is_empty(), "{kind}");
                assert!(!note.text().contains('{') && !note.text().contains("headline."), "{kind}: {}", note.text());
            }
        }
    }

    #[test]
    fn a_template_replaces_the_words() {
        let note = compose(kinds::MEDIA_ADDED, &film(), None, PL).with_template("Świeżynka: {tytuł} ({rok})\n{biblioteka}, {ocena}").unwrap();
        assert_eq!((note.first_line().as_str(), note.body.as_str(), note.fields.len()), ("Świeżynka: Lis (2020)", "Filmy, 7.5/10", 0));
        assert!(note.picture.is_some(), "the picture stays");
    }

    #[test]
    fn a_digest_lists_what_happened() {
        let notes: Vec<Note> = (0..30).map(|n| compose(kinds::MEDIA_ADDED, &json!({"item": {"type": "movie", "title": format!("Film {n}")}}), None, PL)).collect();
        let d = digest(&notes, true, PL);
        assert_eq!(d.first_line(), "Podsumowanie dnia: 30 zdarzeń");
        assert!(d.body.starts_with("• Nowy film: Film 0\n") && d.body.ends_with("i jeszcze 5"), "{}", d.body);
        assert_eq!(digest(&notes[..2], false, EN).first_line(), "LisekMovie: 2 events");
    }

    #[test]
    fn hostile_titles_stay_one_line() {
        let p = json!({"change": "new", "item": {"type": "movie", "title": "@everyone\n\n<b>x</b>\u{202E}gpj.exe", "library": {"name": "a\u{0}b"}}});
        let note = compose(kinds::MEDIA_ADDED, &p, None, PL);
        assert_eq!(note.title, "@everyone <b>x</b> gpj.exe");
        assert!(!note.text().chars().any(|c| c.is_control() && c != '\n'));
    }
}
