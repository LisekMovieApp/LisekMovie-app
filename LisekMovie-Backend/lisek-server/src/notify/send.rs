//! Making one message and sending it.

use std::time::{Duration, Instant};

use axum::response::Response;
use lisek_db::PgPool;
use lisek_notifications::format::{self, Message, Picture};
use lisek_notifications::retry::{self, Outcome};
use lisek_notifications::target::{Service, redact};
use lisek_notifications::{Note, text};
use serde_json::Value;
use uuid::Uuid;

use super::Opened;
use crate::state::SharedState;

const TIMEOUT: Duration = Duration::from_secs(20);
/// A poster larger than this is left out.
const PICTURE_BYTES: usize = 3 * 1024 * 1024;
const PICTURE_WIDTH: u32 = 500;

/// How it went, without anything secret.
pub struct Sent {
    pub outcome: Outcome,
    pub status: Option<u16>,
    /// A code, or what the service answered.
    pub error: Option<String>,
    pub took: Duration,
}

/// The poster as a file, at most 500 pixels wide (or the next size up).
async fn picture(state: &SharedState, pool: &PgPool, kind: &str, id: &str) -> Option<Picture> {
    let id = Uuid::parse_str(id).ok()?;
    let response: Response = crate::bot::picture(state, pool, kind, id).await?;
    let served = response.extensions().get::<crate::images::Served>()?;
    let (bytes, content_type) = crate::images::small_copy(served, PICTURE_WIDTH).await?;
    (bytes.len() <= PICTURE_BYTES && matches!(content_type, "image/jpeg" | "image/png")).then_some(Picture { bytes, content_type })
}

/// `list`: one note about all of `made`; otherwise a note each (one, but for
/// Discord, which takes up to ten).
pub async fn build(state: &SharedState, pool: &PgPool, target: &Opened, list: Option<Note>, made: Vec<(Uuid, Note, Value)>, batch: Uuid) -> Message {
    let (secret, options) = (&target.secret, &target.options);
    let batch = batch.to_string();
    let events: Vec<Value> = made.iter().map(|m| m.2.clone()).collect();
    let single = list.is_none();
    let notes: Vec<Note> = list.map_or_else(|| made.into_iter().map(|m| m.1).collect(), |n| vec![n]);
    let mut with_pictures = Vec::with_capacity(notes.len());
    let pictures = single && options.poster && matches!(target.service, Service::Discord | Service::Telegram);
    for note in notes {
        let picture = match note.picture.as_ref().filter(|_| pictures) {
            Some((kind, id)) => picture(state, pool, kind, id).await,
            None => None,
        };
        with_pictures.push((note, picture));
    }
    if target.service == Service::Discord {
        return format::discord(secret, options, &with_pictures, &batch);
    }
    let (note, picture) = with_pictures.into_iter().next().unwrap_or_default();
    match target.service {
        Service::Telegram => format::telegram(secret, options, &note, picture.as_ref(), &batch),
        Service::Webhook => format::webhook(secret, options, &note, &events, &batch, chrono::Utc::now().timestamp()),
        Service::Ntfy => format::ntfy(secret, options, &note),
        Service::Gotify => format::gotify(secret, options, &note),
        Service::Slack | Service::Discord => format::slack(secret, options, &note),
    }
}

/// The words of a refusal: `description` (Telegram), `message` (Discord),
/// `error` (ntfy, Gotify), or the one word Slack answers with. Nothing else:
/// an address may lead to any program in the network, and its pages are not
/// for the panel. A webhook is any program at all, so only its code is shown.
fn reason(service: Service, body: &[u8]) -> String {
    if service == Service::Webhook {
        return String::new();
    }
    let json: Value = serde_json::from_slice(body).unwrap_or_default();
    let said = ["description", "message", "errorDescription", "error"].iter().find_map(|k| json[k].as_str().map(str::to_owned));
    let word = || std::str::from_utf8(body).ok().filter(|t| t.len() <= 40 && t.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')).unwrap_or_default().to_owned();
    text::clip(&text::line(&said.unwrap_or_else(word)), 200)
}

pub async fn deliver(target: &Opened, message: Message, allow_local: bool) -> Sent {
    let started = Instant::now();
    let answer = crate::outbound::post(&message.url, &message.headers, &message.content_type, message.body, allow_local, TIMEOUT).await;
    let took = started.elapsed();
    match answer {
        Ok(answer) => {
            let said = reason(target.service, &answer.body);
            let wait = retry::retry_after(answer.retry_after.as_deref(), &answer.body);
            let mut outcome = retry::judge(answer.status, wait);
            if target.service == Service::Telegram && answer.status == 400 && retry::chat_gone(&said) {
                outcome = Outcome::TargetGone;
            }
            let error = (outcome != Outcome::Delivered).then(|| {
                let said = redact(&said, &target.secret);
                if said.is_empty() { format!("HTTP {}", answer.status) } else { format!("HTTP {}: {said}", answer.status) }
            });
            Sent { outcome, status: Some(answer.status), error, took }
        }
        Err(err) => {
            use crate::outbound::SendError::*;
            // An address the server may not reach will not become allowed by waiting.
            let outcome = if matches!(err, BlockedAddress | InvalidUrl) { Outcome::TargetGone } else { Outcome::Later(None) };
            Sent { outcome, status: None, error: Some(err.code().to_owned()), took }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_of_a_refusal() {
        let discord = |body: &[u8]| reason(Service::Discord, body);
        assert_eq!(discord(br#"{"ok":false,"error_code":400,"description":"Bad Request: chat not found"}"#), "Bad Request: chat not found");
        assert_eq!(discord(br#"{"message":"Unknown Webhook","code":10015}"#), "Unknown Webhook");
        assert_eq!(reason(Service::Slack, b"no_service"), "no_service");
        assert_eq!(discord(b"<html>\n<title>Router: admin</title></html>"), "", "no pages of other programs");
        assert_eq!(discord(b""), "");
        assert_eq!(reason(Service::Webhook, br#"{"message":"tajne"}"#), "", "only the code");
    }
}
