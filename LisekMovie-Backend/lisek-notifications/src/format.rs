//! A [`Note`] in the form each service takes. Titles and descriptions are
//! untrusted: every service gets its own escaping, its own limits, and no
//! way to notify people through a title ("@everyone").

use serde_json::{Value, json};

use crate::note::Note;
use crate::sign;
use crate::target::{Options, Secret, telegram_url};
use crate::text::clip;

/// A poster to send along.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub bytes: Vec<u8>,
    /// `image/jpeg` or `image/png`.
    pub content_type: &'static str,
}

impl Picture {
    fn file_name(&self, n: usize) -> String {
        format!("poster-{n}.{}", if self.content_type == "image/png" { "png" } else { "jpg" })
    }
}

/// One POST request.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    /// May hold a token: never logged.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// The address and the headers are secrets: a message in a log line shows
/// neither.
impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Message({}, {} bytes)", self.content_type, self.body.len())
    }
}

fn as_json(url: String, body: &Value) -> Message {
    Message { url, headers: Vec::new(), content_type: "application/json".into(), body: body.to_string().into_bytes() }
}

/// `multipart/form-data`: text fields, then files. `boundary` must not occur
/// in the parts: it is made of the delivery's random id.
fn multipart(url: String, boundary: &str, fields: &[(&str, String)], files: &[(String, String, &Picture)]) -> Message {
    let mut body = Vec::new();
    let mut part = |head: String, content: &[u8]| {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; {head}\r\n\r\n").as_bytes());
        body.extend_from_slice(content);
        body.extend_from_slice(b"\r\n");
    };
    for (name, value) in fields {
        part(format!("name=\"{name}\""), value.as_bytes());
    }
    for (name, file, picture) in files {
        part(format!("name=\"{name}\"; filename=\"{file}\"\r\nContent-Type: {}", picture.content_type), &picture.bytes);
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Message { url, headers: Vec::new(), content_type: format!("multipart/form-data; boundary={boundary}"), body }
}

fn headline(note: &Note, options: &Options) -> String {
    let line = note.first_line();
    if options.emoji && !note.emoji.is_empty() { format!("{} {line}", note.emoji) } else { line }
}

// --- Discord ------------------------------------------------------------------------------------------

const EMBEDS: usize = 10;
const EMBED_TOTAL: usize = 6000;
const EMBED_TITLE: usize = 256;
const EMBED_TEXT: usize = 4096;
const FIELD_NAME: usize = 256;
const FIELD_VALUE: usize = 1024;
const FIELDS: usize = 25;
const CONTENT: usize = 2000;

/// Markdown, links with a text, mentions and quotes become plain characters.
pub fn discord_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut line_start = true;
    for c in text.chars() {
        let special = matches!(c, '\\' | '*' | '_' | '~' | '`' | '|' | '[' | ']' | '<' | '>') || (line_start && matches!(c, '#' | '-' | '+'));
        if special {
            out.push('\\');
        }
        out.push(c);
        line_start = c == '\n';
    }
    out
}

/// Escaped and cut without leaving half an escape at the end.
fn discord_clip(text: &str, max: usize) -> String {
    let escaped = discord_escape(text);
    if escaped.chars().count() <= max {
        return escaped;
    }
    let mut out: String = escaped.chars().take(max - 1).collect();
    if out.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1 {
        out.pop();
    }
    out.push('…');
    out
}

struct Embed {
    value: Value,
    size: usize,
}

fn embed(note: &Note, options: &Options) -> Embed {
    let title = discord_clip(&headline(note, options), EMBED_TITLE);
    let fields: Vec<(String, String)> = note.fields.iter().take(FIELDS).map(|f| (clip(&f.label, FIELD_NAME), discord_clip(&f.value, FIELD_VALUE))).filter(|(l, v)| !l.is_empty() && !v.is_empty()).collect();
    let used = title.chars().count() + fields.iter().map(|(l, v)| l.chars().count() + v.chars().count()).sum::<usize>();
    let text = discord_clip(&note.body, EMBED_TEXT.min(EMBED_TOTAL.saturating_sub(used).max(1)));
    let size = used + text.chars().count();
    let mut value = json!({"title": title, "color": note.color});
    if !text.is_empty() {
        value["description"] = text.into();
    }
    if !fields.is_empty() {
        value["fields"] = fields.iter().map(|(l, v)| json!({"name": l, "value": v, "inline": v.chars().count() <= 40})).collect::<Vec<_>>().into();
    }
    if let Some(link) = &note.link {
        value["url"] = link.clone().into();
    }
    if let Some(at) = note.at {
        value["timestamp"] = at.to_rfc3339().into();
    }
    Embed { value, size }
}

/// How many of `notes` go into one message (at least one).
pub fn discord_take(notes: &[Note], options: &Options) -> usize {
    if options.style == "text" {
        return 1;
    }
    let mut total = 0;
    let mut n = 0;
    for note in notes.iter().take(EMBEDS) {
        total += embed(note, options).size;
        if n > 0 && total > EMBED_TOTAL {
            break;
        }
        n += 1;
    }
    n.max(1)
}

pub fn discord(secret: &Secret, options: &Options, notes: &[(Note, Option<Picture>)], delivery: &str) -> Message {
    let url = secret.url.clone().unwrap_or_default();
    let mut body = json!({"allowed_mentions": {"parse": []}});
    if options.silent {
        // SUPPRESS_NOTIFICATIONS
        body["flags"] = 4096.into();
    }
    let mut files: Vec<(String, String, &Picture)> = Vec::new();
    if options.style == "text" {
        let text = notes.iter().map(|(n, _)| {
            let rest = n.rest();
            let first = format!("**{}**", discord_escape(&headline(n, options)));
            if rest.is_empty() { first } else { format!("{first}\n{}", discord_escape(&rest)) }
        }).collect::<Vec<_>>().join("\n\n");
        let mut text = clip(&text, CONTENT);
        if text.trim_end_matches('…').chars().rev().take_while(|c| *c == '\\').count() % 2 == 1 {
            text = clip(&text, text.chars().count() - 2);
        }
        body["content"] = text.into();
        files.extend(notes.iter().filter_map(|(_, p)| p.as_ref()).take(1).map(|p| ("files[0]".to_owned(), p.file_name(0), p)));
    } else {
        let mut embeds = Vec::new();
        for (note, picture) in notes.iter().take(EMBEDS) {
            let mut value = embed(note, options).value;
            if let Some(p) = picture {
                let n = files.len();
                let name = p.file_name(n);
                value["thumbnail"] = json!({"url": format!("attachment://{name}")});
                files.push((format!("files[{n}]"), name, p));
            }
            embeds.push(value);
        }
        body["embeds"] = embeds.into();
    }
    if files.is_empty() {
        return as_json(url, &body);
    }
    body["attachments"] = files.iter().enumerate().map(|(i, (_, name, _))| json!({"id": i, "filename": name})).collect::<Vec<_>>().into();
    multipart(url, &format!("lisek-{delivery}"), &[("payload_json", body.to_string())], &files)
}

// --- Telegram ---------------------------------------------------------------------------------------------

const TELEGRAM_TEXT: usize = 4096;
const TELEGRAM_CAPTION: usize = 1024;

pub fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// At most `max` UTF-16 units, as Telegram counts (before escaping: it
/// counts what is shown).
fn clip_units(text: &str, max: usize) -> String {
    if text.encode_utf16().count() <= max {
        return text.to_owned();
    }
    let mut left = max.saturating_sub(1);
    let mut out: String = text
        .chars()
        .take_while(|c| {
            let fits = c.len_utf16() <= left;
            left = left.saturating_sub(if fits { c.len_utf16() } else { left });
            fits
        })
        .collect();
    out.push('…');
    out
}

fn telegram_text(note: &Note, options: &Options, max: usize) -> String {
    let first = clip_units(&headline(note, options), max.min(400));
    let left = max.saturating_sub(first.encode_utf16().count() + 1);
    let rest = clip_units(&note.rest(), left);
    let mut out = match &note.link {
        Some(link) => format!("<b><a href=\"{}\">{}</a></b>", html_escape(link), html_escape(&first)),
        None => format!("<b>{}</b>", html_escape(&first)),
    };
    if !rest.is_empty() && left > 1 {
        out.push('\n');
        out.push_str(&html_escape(&rest));
    }
    out
}

pub fn telegram(secret: &Secret, options: &Options, note: &Note, picture: Option<&Picture>, delivery: &str) -> Message {
    let chat = options.chat_id.clone().unwrap_or_default();
    match picture {
        None => {
            let mut body = json!({
                "chat_id": chat,
                "text": telegram_text(note, options, TELEGRAM_TEXT),
                "parse_mode": "HTML",
                "link_preview_options": {"is_disabled": true},
                "disable_notification": options.silent,
            });
            if let Some(thread) = options.thread_id {
                body["message_thread_id"] = thread.into();
            }
            as_json(telegram_url(secret, options, "sendMessage"), &body)
        }
        Some(p) => {
            let mut fields = vec![
                ("chat_id", chat),
                ("caption", telegram_text(note, options, TELEGRAM_CAPTION)),
                ("parse_mode", "HTML".to_owned()),
                ("disable_notification", options.silent.to_string()),
            ];
            if let Some(thread) = options.thread_id {
                fields.push(("message_thread_id", thread.to_string()));
            }
            multipart(telegram_url(secret, options, "sendPhoto"), &format!("lisek-{delivery}"), &fields, &[("photo".to_owned(), p.file_name(0), p)])
        }
    }
}

// --- Slack, ntfy, Gotify --------------------------------------------------------------------------------------

/// Slack reads `<!channel>` and `<@U…>` as mentions; as entities they are text.
fn slack_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn slack(secret: &Secret, options: &Options, note: &Note) -> Message {
    let rest = note.rest();
    let text = if rest.is_empty() { headline(note, options) } else { format!("{}\n{rest}", headline(note, options)) };
    as_json(secret.url.clone().unwrap_or_default(), &json!({"text": slack_escape(&clip(&text, 3000)), "mrkdwn": false}))
}

/// At most `max` bytes, cut between characters.
fn clip_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max.saturating_sub('…'.len_utf8());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

pub fn ntfy(secret: &Secret, options: &Options, note: &Note) -> Message {
    let rest = note.rest();
    let mut body = json!({
        "topic": secret.topic.as_deref().unwrap_or_default().trim(),
        "title": clip_bytes(&headline(note, options), 200),
        // A message past 4096 bytes would become a file.
        "message": clip_bytes(if rest.is_empty() { &note.title } else { &rest }, 3800),
    });
    if let Some(p) = options.priority.filter(|p| *p > 0) {
        body["priority"] = p.into();
    }
    if let Some(link) = &note.link {
        body["click"] = link.clone().into();
    }
    let server = secret.url.as_deref().unwrap_or_default().trim_end_matches('/');
    let mut message = as_json(format!("{server}/"), &body);
    if let Some(token) = secret.token.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        message.headers.push(("Authorization".into(), format!("Bearer {token}")));
    }
    message
}

pub fn gotify(secret: &Secret, options: &Options, note: &Note) -> Message {
    let rest = note.rest();
    let mut body = json!({"title": clip(&headline(note, options), 250), "message": clip(if rest.is_empty() { &note.title } else { &rest }, 4000), "priority": options.priority.unwrap_or(5)});
    if let Some(link) = &note.link {
        body["extras"] = json!({"client::notification": {"click": {"url": link}}});
    }
    let server = secret.url.as_deref().unwrap_or_default().trim_end_matches('/');
    let mut message = as_json(format!("{server}/message"), &body);
    message.headers.push(("X-Gotify-Key".into(), secret.token.as_deref().unwrap_or_default().trim().to_owned()));
    message
}

// --- Generic webhook --------------------------------------------------------------------------------------------

/// `{title}`, `{text}` and `{type}` inside the strings of an own body. The
/// JSON around them is the administrator's; a value can only ever be text.
fn fill_body(body: &Value, title: &str, text: &str, kind: &str) -> Value {
    match body {
        Value::String(s) => {
            let mut out = String::new();
            let mut rest = s.as_str();
            while let Some(at) = rest.find('{') {
                out.push_str(&rest[..at]);
                let after = &rest[at..];
                let (value, len) = [("{title}", title), ("{text}", text), ("{type}", kind)].iter().find(|(name, _)| after.starts_with(name)).map_or(("{", 1), |(name, v)| (*v, name.len()));
                out.push_str(value);
                rest = &after[len..];
            }
            out.push_str(rest);
            Value::String(out)
        }
        Value::Array(a) => a.iter().map(|v| fill_body(v, title, text, kind)).collect(),
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), fill_body(v, title, text, kind))).collect::<serde_json::Map<_, _>>().into(),
        other => other.clone(),
    }
}

/// `events` are the events as the bot API gives them out.
pub fn webhook(secret: &Secret, options: &Options, note: &Note, events: &[Value], delivery: &str, now: i64) -> Message {
    let (title, text) = (headline(note, options), note.text());
    let body = match &options.body {
        Some(own) => fill_body(own, &title, &text, &note.kind),
        None => json!({"schema_version": 1, "id": delivery, "type": note.kind, "title": title, "text": text, "events": events}),
    };
    let mut message = as_json(secret.url.clone().unwrap_or_default(), &body);
    message.headers.extend(secret.headers.iter().map(|(k, v)| (k.clone(), v.clone())));
    message.headers.push((sign::EVENT.into(), note.kind.clone()));
    message.headers.push((sign::DELIVERY.into(), delivery.to_owned()));
    message.headers.push((sign::TIMESTAMP.into(), now.to_string()));
    if let Some(key) = secret.signing_key.as_deref().filter(|k| !k.is_empty()) {
        message.headers.push((sign::SIGNATURE.into(), sign::sign(key, now, &message.body)));
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::Field;

    fn note(title: &str, body: &str) -> Note {
        Note { kind: "media.added".into(), emoji: "🎬", color: 0xd4af37, headline: "Nowy film".into(), title: title.into(), body: body.into(), ..Note::default() }
    }

    fn secret() -> Secret {
        Secret { url: Some("https://discord.com/api/webhooks/1/tokentokentoken".into()), token: Some("123:AAExampleExampleExampleExample".into()), topic: Some("lisek".into()), signing_key: Some("klucz".into()), ..Secret::default() }
    }

    fn body(m: &Message) -> Value {
        serde_json::from_slice(&m.body).unwrap()
    }

    const HOSTILE: &str = "@everyone @here <@&123> <@456> [darmowe](https://zlo.example) **x** `y` ||z|| <b>b</b> & \"q\"";

    #[test]
    fn a_title_cannot_mention_or_link_on_discord() {
        let m = discord(&secret(), &Options::default(), &[(note(HOSTILE, HOSTILE), None)], "d");
        let b = body(&m);
        assert_eq!(b["allowed_mentions"], json!({"parse": []}), "always");
        let text = b["embeds"][0]["description"].as_str().unwrap();
        assert!(text.contains("\\<@&123\\>") && text.contains("\\[darmowe\\](") && text.contains("\\*\\*x") && text.contains("\\|\\|z"), "{text}");
        let m = discord(&secret(), &Options { style: "text".into(), ..Options::default() }, &[(note(HOSTILE, ""), None)], "d");
        assert_eq!(body(&m)["allowed_mentions"], json!({"parse": []}));
        assert!(body(&m)["content"].as_str().unwrap().contains("\\<@&123\\>"));
        assert_eq!(discord_escape("# tytuł\n- lista a-b #c"), "\\# tytuł\n\\- lista a-b #c");
    }

    #[test]
    fn discord_limits_hold_for_the_longest_texts() {
        let mut n = note(&"T*".repeat(400), &"b_".repeat(5000));
        n.fields = (0..40).map(|i| Field { label: format!("{i}{}", "l".repeat(400)), value: "v*".repeat(2000) }).collect();
        let m = body(&discord(&secret(), &Options::default(), &[(n.clone(), None)], "d"));
        let e = &m["embeds"][0];
        let len = |v: &Value| v.as_str().unwrap_or_default().chars().count();
        assert!(len(&e["title"]) <= 256 && len(&e["description"]) <= 4096);
        let fields = e["fields"].as_array().unwrap();
        assert!(fields.len() <= 25 && fields.iter().all(|f| len(&f["name"]) <= 256 && len(&f["value"]) <= 1024));
        n.fields.truncate(3);
        let e = body(&discord(&secret(), &Options::default(), &[(n, None)], "d"))["embeds"][0].clone();
        let total = len(&e["title"]) + len(&e["description"]) + e["fields"].as_array().unwrap().iter().map(|f| len(&f["name"]) + len(&f["value"])).sum::<usize>();
        assert!(total <= 6000, "{total}");
        for text in [&e["title"], &e["description"]] {
            let cut = text.as_str().unwrap().trim_end_matches('…');
            assert_eq!(cut.chars().rev().take_while(|c| *c == '\\').count() % 2, 0, "no half escape at the end");
        }
        // Several in one message: together within 6000 and at most ten.
        let small: Vec<Note> = (0..30).map(|i| note(&format!("Film {i}"), "opis")).collect();
        assert_eq!(discord_take(&small, &Options::default()), 10);
        let big: Vec<Note> = (0..5).map(|_| note("Film", &"x".repeat(2500))).collect();
        assert_eq!(discord_take(&big, &Options::default()), 2);
        assert_eq!(discord_take(&small, &Options { style: "text".into(), ..Options::default() }), 1);
        let content = body(&discord(&secret(), &Options { style: "text".into(), ..Options::default() }, &[(note("x", &"*".repeat(3000)), None)], "d"))["content"].clone();
        assert!(len(&content) <= 2000);
    }

    #[test]
    fn posters_go_as_files() {
        let picture = Picture { bytes: vec![0xff, 0xd8, 0, 1, 2], content_type: "image/jpeg" };
        let notes = [(note("A", ""), Some(picture.clone())), (note("B", ""), None), (note("C", ""), Some(Picture { content_type: "image/png", ..picture.clone() }))];
        let m = discord(&secret(), &Options::default(), &notes, "abc");
        assert_eq!(m.content_type, "multipart/form-data; boundary=lisek-abc");
        let text = String::from_utf8_lossy(&m.body).into_owned();
        assert!(text.contains("name=\"payload_json\"") && text.contains("name=\"files[0]\"; filename=\"poster-0.jpg\"\r\nContent-Type: image/jpeg") && text.contains("filename=\"poster-1.png\""), "{text}");
        assert!(text.contains("attachment://poster-0.jpg") && text.contains("attachment://poster-1.png") && text.ends_with("--lisek-abc--\r\n"));
        assert!(m.body.windows(5).any(|w| w == picture.bytes));
        let options = Options { chat_id: Some("-100".into()), thread_id: Some(7), silent: true, ..Options::default() };
        let m = telegram(&secret(), &options, &note("A", "opis"), Some(&picture), "abc");
        assert!(m.url.ends_with("/sendPhoto"));
        let text = String::from_utf8_lossy(&m.body).into_owned();
        assert!(text.contains("name=\"photo\"; filename=\"poster-0.jpg\"") && text.contains("name=\"message_thread_id\"\r\n\r\n7") && text.contains("name=\"disable_notification\"\r\n\r\ntrue"));
    }

    #[test]
    fn telegram_escapes_and_counts_as_telegram_does() {
        let options = Options { chat_id: Some("42".into()), ..Options::default() };
        let b = body(&telegram(&secret(), &options, &note(HOSTILE, "<script>&"), None, "d"));
        let text = b["text"].as_str().unwrap();
        assert!(text.starts_with("<b>Nowy film: @everyone") && text.contains("&lt;b&gt;b&lt;/b&gt; &amp;") && text.ends_with("\n&lt;script&gt;&amp;"), "{text}");
        assert_eq!((b["parse_mode"].as_str(), b["chat_id"].as_str(), b.get("message_thread_id")), (Some("HTML"), Some("42"), None));
        let shown = |t: &str| t.replace("<b>", "").replace("</b>", "").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&").encode_utf16().count();
        let long = telegram(&secret(), &options, &note(&"🦊".repeat(900), &"🦊&<".repeat(3000)), None, "d");
        let n = shown(body(&long)["text"].as_str().unwrap());
        assert!(n <= 4096 && n > 3900, "{n}");
        assert!(shown(&telegram_text(&note("A", &"x".repeat(5000)), &options, 1024)) <= 1024);
        let mut linked = note("Lis", "");
        linked.link = Some("https://l.example/media/1?a=\"b\"&c".into());
        assert_eq!(telegram_text(&linked, &options, 4096), "<b><a href=\"https://l.example/media/1?a=&quot;b&quot;&amp;c\">Nowy film: Lis</a></b>");
    }

    #[test]
    fn push_services_and_slack() {
        let mut n = note("Lis", &"ż".repeat(4000));
        n.link = Some("https://l.example/media/1".into());
        let s = Secret { url: Some("https://ntfy.example/".into()), token: Some("tk_abc".into()), ..secret() };
        let m = ntfy(&s, &Options { priority: Some(4), emoji: true, ..Options::default() }, &n);
        let b = body(&m);
        assert_eq!((m.url.as_str(), b["topic"].as_str(), b["priority"].as_i64(), b["click"].as_str()), ("https://ntfy.example/", Some("lisek"), Some(4), Some("https://l.example/media/1")));
        assert!(b["title"].as_str().unwrap().starts_with("🎬 Nowy film: Lis") && b["message"].as_str().unwrap().len() <= 3800);
        assert_eq!(m.headers, [("Authorization".to_owned(), "Bearer tk_abc".to_owned())]);
        let m = gotify(&s, &Options::default(), &n);
        assert_eq!((m.url.as_str(), body(&m)["priority"].as_i64(), m.headers[0].0.as_str()), ("https://ntfy.example/message", Some(5), "X-Gotify-Key"));
        let b = body(&slack(&s, &Options::default(), &note("<!channel> <@U1>", "")));
        assert_eq!(b["text"], "Nowy film: &lt;!channel&gt; &lt;@U1&gt;");
        assert_eq!(b["mrkdwn"], false);
    }

    #[test]
    fn a_webhook_is_plain_json_with_a_signature() {
        let s = Secret { headers: [("Authorization".into(), "Bearer x".into())].into(), ..secret() };
        let events = [json!({"id": "7", "type": "media.added", "payload": {"item": {"title": HOSTILE}}})];
        let m = webhook(&s, &Options::default(), &note(HOSTILE, ""), &events, "dostawa", 1_766_600_000);
        let b = body(&m);
        assert_eq!((b["id"].as_str(), b["type"].as_str(), b["events"][0]["payload"]["item"]["title"].as_str()), (Some("dostawa"), Some("media.added"), Some(HOSTILE)), "nothing is changed in the data");
        let header = |name: &str| m.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).unwrap_or_default();
        assert_eq!((header("X-Lisek-Event"), header("X-Lisek-Delivery"), header("Authorization")), ("media.added", "dostawa", "Bearer x"));
        assert!(sign::verify("klucz", header("X-Lisek-Timestamp"), &m.body, header("X-Lisek-Signature"), 1_766_600_010));
        let unsigned = webhook(&Secret { signing_key: None, ..s }, &Options::default(), &note("x", ""), &events, "d", 0);
        assert!(unsigned.headers.iter().all(|(k, _)| k != "X-Lisek-Signature"));
        // An own body: values stay inside their strings.
        let own = json!({"chatId": "48123456789@c.us", "text": "{title}\n{text}", "n": 1, "list": ["{type}", "{nieznane}"]});
        let b = body(&webhook(&secret(), &Options { body: Some(own), ..Options::default() }, &note("\", \"x\": \"{text}", "opis"), &events, "d", 0));
        assert_eq!(b["text"], "Nowy film: \", \"x\": \"{text}\nNowy film: \", \"x\": \"{text}\nopis");
        assert_eq!((b["list"].clone(), b["n"].as_i64(), b.as_object().unwrap().len()), (json!(["media.added", "{nieznane}"]), Some(1), 4));
    }

    #[test]
    fn a_message_does_not_print_its_address() {
        let m = telegram(&secret(), &Options::default(), &note("x", ""), None, "d");
        assert!(!format!("{m:?}").contains("AAExample"));
    }
}
