//! Faza 52: messages about events, sent to the targets an administrator
//! made (Discord, Telegram, any webhook, ntfy, Gotify, Slack).
//!
//! - [`enqueue`] runs inside the assembler's transaction: an event and its
//!   deliveries appear together. A target gets what it asked for and may see
//!   ([`crate::events::view`]), each event once (`UNIQUE (target, event)`).
//! - [`run`] sends, away from scans and requests: one message at a time per
//!   target, no faster than the service allows. What did not arrive is tried
//!   again with growing pauses, as the service asks (`Retry-After`), at most
//!   8 times in 24 hours; after a restart the same message goes out under
//!   the same delivery id. A target that keeps failing is paused and tried
//!   once an hour.
//! - Addresses, tokens and keys are sealed in the database and never leave
//!   this module: not to the panel, the log or an error text ([`send`]).

pub mod admin;
mod send;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use lisek_db::events::Event;
use lisek_db::notify as db;
use lisek_db::notify::{Target, Waiting};
use lisek_db::{DbError, PgConnection, PgPool};
use lisek_notifications::note::{Style, compose, digest};
use lisek_notifications::retry::{self, Outcome};
use lisek_notifications::target::{Options, Secret, Service};
use lisek_notifications::{Lang, Note, kinds};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::events::view::{Eyes, Names, payload};
use crate::state::SharedState;

/// Failures in a row before a target is paused.
const PAUSE_AFTER: i32 = 10;
/// A paused target is tried this often (seconds).
const PROBE: i64 = 3600;
/// How long one sender keeps a target (seconds); a turn ends well before.
const HOLD: i64 = 180;
const TURN: Duration = Duration::from_secs(90);
/// Targets served at the same time.
const AT_ONCE: usize = 4;
/// Events in one list or digest.
const IN_ONE_LIST: usize = 200;
/// A delivery that never got its turn (a paused target) is given up.
const NEVER_TRIED: i64 = 48;

/// The context the secret of a target is sealed with.
fn context(id: Uuid) -> String {
    format!("notify:{id}")
}

/// A target with its secret opened. Lives only while a message is made.
pub(crate) struct Opened {
    service: Service,
    secret: Secret,
    options: Options,
    lang: Lang,
}

fn open(state: &SharedState, target: &Target) -> Option<Opened> {
    let sealed = state.secrets.open(&target.secret_sealed, &context(target.id)).ok()?;
    Some(Opened {
        service: Service::parse(&target.service)?,
        secret: serde_json::from_str(&sealed).ok()?,
        options: serde_json::from_value(target.options.clone()).unwrap_or_default(),
        lang: Lang::parse(&target.language).unwrap_or(Lang::Pl),
    })
}

fn eyes(target: &Target) -> Eyes {
    Eyes { access: target.restrictions(), paths: target.show_paths }
}

fn wants(target: &Target, kind: &str) -> bool {
    target.events.iter().any(|e| e == kind) && (target.administrative || !kinds::administrative(kind))
}

/// Targets on the local network: the switch in the panel, or the older
/// `LISEK_ALLOW_LOCAL_WEBHOOKS=1`.
pub(crate) fn local_allowed(settings: &db::Settings) -> bool {
    settings.allow_local || std::env::var("LISEK_ALLOW_LOCAL_WEBHOOKS").as_deref() == Ok("1")
}

/// Puts new events into the queues of the targets that want them. Runs in
/// the transaction that writes the events.
pub async fn enqueue(tx: &mut PgConnection, pool: &PgPool, events: &[Event]) -> Result<(), DbError> {
    let targets: Vec<Target> = db::targets(&mut *tx).await?.into_iter().filter(|t| t.enabled).collect();
    if targets.is_empty() || events.is_empty() {
        return Ok(());
    }
    let names = Names::load(pool, events).await?;
    for target in &targets {
        let eyes = eyes(target);
        let lang = Lang::parse(&target.language).unwrap_or(Lang::Pl);
        let rows: Vec<(i64, String, String)> = events
            .iter()
            .filter(|e| wants(target, &e.kind) && worth_telling(e))
            .filter_map(|e| {
                let seen = payload(e, &eyes, &names)?;
                let note = compose(&e.kind, &seen, None, Style { lang, site: None });
                Some((e.id, e.kind.clone(), lisek_notifications::text::clip(&note.first_line(), 200)))
            })
            .collect();
        db::enqueue(tx, target.id, &rows).await?;
    }
    Ok(())
}

/// A scan that found nothing new is in the stream for bots, but nobody wants
/// a message about it.
fn worth_telling(e: &Event) -> bool {
    let n = |key: &str| e.payload[key].as_i64().unwrap_or(0);
    e.kind != kinds::SCAN_COMPLETED || e.payload["status"] != "completed" || n("added") + n("changed") + n("removed") > 0
}

/// What one message is made of.
struct Plan {
    rows: Vec<Waiting>,
    batch: Uuid,
    /// One list of everything instead of a message per event.
    list: Option<bool>,
}

/// The next message for a target: one that was tried before, or what is due
/// now. `None`: nothing yet.
async fn plan(pool: &PgPool, target: &Target, now: DateTime<Utc>) -> Result<Option<Plan>, DbError> {
    let waiting = db::waiting(pool, target.id).await?;
    if let Some(batch) = waiting.iter().filter(|w| w.next_attempt_at <= now).find_map(|w| w.batch) {
        let rows: Vec<Waiting> = waiting.into_iter().filter(|w| w.batch == Some(batch)).collect();
        // The same form as the first time: a list has more rows than `list_over`.
        let list = match target.digest_minute {
            Some(_) => Some(true),
            None => (rows.len() > target.list_over.max(1) as usize).then_some(false),
        };
        return Ok(Some(Plan { rows, batch, list }));
    }
    let fresh: Vec<Waiting> = waiting.into_iter().filter(|w| w.batch.is_none() && w.next_attempt_at <= now).collect();
    let (Some(first), Some(last)) = (fresh.iter().map(|w| w.created_at).min(), fresh.iter().map(|w| w.created_at).max()) else { return Ok(None) };
    if let Some(minute) = target.digest_minute {
        let timezone = crate::analytics::timezone(pool).await;
        let moment = db::last_moment(pool, now, &timezone, minute).await?;
        let rows: Vec<Waiting> = fresh.into_iter().filter(|w| w.created_at < moment).take(IN_ONE_LIST).collect();
        return Ok((!rows.is_empty()).then(|| Plan { rows, batch: Uuid::new_v4(), list: Some(true) }));
    }
    let window = TimeDelta::seconds(i64::from(target.window_seconds));
    if now - last < window && now - first < window * 5 {
        return Ok(None);
    }
    let list = fresh.len() > target.list_over.max(1) as usize;
    let rows = fresh.into_iter().take(if list { IN_ONE_LIST } else { 10 }).collect();
    Ok(Some(Plan { rows, batch: Uuid::new_v4(), list: list.then_some(false) }))
}

/// The events of these rows as the target sees them, in words. Rows whose
/// event is gone, or may no longer be told, are closed.
async fn notes(pool: &PgPool, target: &Target, opened: &Opened, site: Option<&str>, rows: &[Waiting]) -> Result<Vec<(Uuid, Note, Value)>, DbError> {
    let ids: Vec<i64> = rows.iter().map(|r| r.event_id).collect();
    let events: HashMap<i64, Event> = lisek_db::events::by_ids(pool, &ids).await?.into_iter().map(|e| (e.id, e)).collect();
    let names = Names::load(pool, &events.values().cloned().collect::<Vec<_>>()).await?;
    let eyes = eyes(target);
    let style = Style { lang: opened.lang, site: site.filter(|_| opened.options.link) };
    let (mut out, mut gone) = (Vec::new(), Vec::new());
    for r in rows {
        let Some((event, seen)) = events.get(&r.event_id).and_then(|e| Some((e, payload(e, &eyes, &names)?))) else {
            gone.push(r.id);
            continue;
        };
        let mut note = compose(&event.kind, &seen, Some(event.at), style);
        if let Some(template) = target.templates[&event.kind].as_str().filter(|t| !t.trim().is_empty()) {
            // Checked when it was saved.
            note = note.clone().with_template(template).unwrap_or(note);
        }
        let plain = json!({"id": event.id.to_string(), "type": event.kind, "schema_version": event.schema_version, "at": event.at, "library_id": event.library_id, "item_id": event.item_id, "payload": seen});
        out.push((r.id, note, plain));
    }
    if !gone.is_empty() {
        db::finish(pool, &gone, "skipped", None, Some("event_gone")).await?;
    }
    Ok(out)
}

/// Sends the next message of a target. `false`: nothing to send now, or it
/// did not arrive and the target rests.
async fn step(state: &SharedState, pool: &PgPool, target: &Target, now: DateTime<Utc>) -> Result<bool, DbError> {
    let Some(mut plan) = plan(pool, target, now).await? else { return Ok(false) };
    let old = |w: &Waiting| w.first_attempt_at.is_some_and(|at| now - at >= TimeDelta::from_std(retry::LIFETIME).unwrap_or(TimeDelta::days(1))) || now - w.created_at >= TimeDelta::hours(NEVER_TRIED);
    if plan.rows.iter().any(|w| old(w) || w.attempts >= retry::ATTEMPTS) {
        let (late, rest): (Vec<Waiting>, Vec<Waiting>) = plan.rows.into_iter().partition(|w| old(w) || w.attempts >= retry::ATTEMPTS);
        db::finish(pool, &late.iter().map(|w| w.id).collect::<Vec<_>>(), "failed", None, Some("expired")).await?;
        plan.rows = rest;
        if plan.rows.is_empty() {
            return Ok(true);
        }
    }
    let settings = db::settings(pool).await?;
    let Some(opened) = open(state, target) else {
        // Sealed with another key (a database moved without its secret.key).
        let ids: Vec<Uuid> = plan.rows.iter().map(|w| w.id).collect();
        db::postpone(pool, &ids, now + TimeDelta::hours(1), None, "secret_unreadable").await?;
        pause(pool, target, "secret_unreadable", 1, now).await?;
        return Ok(false);
    };
    let mut made = notes(pool, target, &opened, settings.public_url.as_deref(), &plan.rows).await?;
    if made.is_empty() {
        return Ok(true);
    }
    let plain: Vec<Note> = made.iter().map(|m| m.1.clone()).collect();
    // How many of them this message takes; the others wait for the next one.
    let (note, together) = match plan.list {
        Some(daily) => (Some(digest(&plain, daily, Style { lang: opened.lang, site: None })), made.len()),
        None if opened.service == Service::Discord => (None, lisek_notifications::format::discord_take(&plain, &opened.options)),
        None => (None, 1),
    };
    made.truncate(together);
    let ids: Vec<Uuid> = made.iter().map(|m| m.0).collect();
    let attempts = plan.rows.iter().filter(|w| ids.contains(&w.id)).map(|w| w.attempts).max().unwrap_or(0) + 1;
    let message = send::build(state, pool, &opened, note, made, plan.batch).await;
    db::start_batch(pool, &ids, plan.batch, now).await?;
    let result = send::deliver(&opened, message, local_allowed(&settings)).await;
    let code = result.status.map(i32::from);
    let error = result.error.as_deref().unwrap_or("failed");
    match result.outcome {
        Outcome::Delivered => {
            db::finish(pool, &ids, "sent", code, None).await?;
            db::target_ok(pool, target.id).await?;
            return Ok(true);
        }
        Outcome::Refused => {
            // Only this message is wrong: the next one may pass.
            db::finish(pool, &ids, "failed", code, Some(error)).await?;
            pause(pool, target, error, PAUSE_AFTER, now).await?;
            return Ok(true);
        }
        Outcome::TargetGone => {
            db::postpone(pool, &ids, now + TimeDelta::minutes(5), code, error).await?;
            pause(pool, target, error, 1, now).await?;
        }
        Outcome::Later(asked) => {
            let pause_for = asked.unwrap_or_default().max(retry::backoff(attempts, jitter()));
            let until = now + TimeDelta::from_std(pause_for).unwrap_or(TimeDelta::hours(1));
            if attempts >= retry::ATTEMPTS {
                db::finish(pool, &ids, "failed", code, Some(error)).await?;
            } else {
                db::postpone(pool, &ids, until, code, error).await?;
            }
            if result.status == Some(429) {
                // The service is busy with us, not broken.
                db::free_target(pool, target.id, Some(until)).await?;
            } else {
                pause(pool, target, error, PAUSE_AFTER, now).await?;
            }
        }
    }
    tracing::debug!(target = %target.id, code = ?result.status, error, attempts, "a message did not arrive");
    Ok(false)
}

/// Counts a failure; the one that pauses a target is an event for the
/// administrators.
async fn pause(pool: &PgPool, target: &Target, error: &str, after: i32, now: DateTime<Utc>) -> Result<(), DbError> {
    if db::target_failed(pool, target.id, error, after, now).await? {
        tracing::warn!(target = %target.name, error, "a notification target was paused");
        lisek_db::events::push(pool, "health", None, &json!({"kind": "target_paused", "level": "warning", "name": target.name}), Some(&format!("paused:{}", target.id))).await?;
    }
    Ok(())
}

/// 0–1, different for every message.
fn jitter() -> f64 {
    f64::from(Uuid::new_v4().as_bytes()[0]) / 255.0
}

/// One turn of one target: message after message, as fast as its service
/// allows. `now` is fixed by tests.
async fn serve(state: SharedState, pool: PgPool, id: Uuid, now: Option<DateTime<Utc>>) -> Result<(), DbError> {
    let clock = || now.unwrap_or_else(Utc::now);
    let started = std::time::Instant::now();
    while started.elapsed() < TURN {
        // Read again every time: the administrator may have changed it.
        let Some(target) = db::take_target(&pool, id, clock(), HOLD).await? else { return Ok(()) };
        let result = step(&state, &pool, &target, clock()).await;
        db::free_target(&pool, id, None).await?;
        if !result? {
            return Ok(());
        }
        let gap = Service::parse(&target.service).map(Service::gap).unwrap_or_default();
        tokio::time::sleep(if now.is_some() { Duration::ZERO } else { gap }).await;
    }
    Ok(())
}

/// Serves every target that has something due, a few at a time.
pub async fn round(state: &SharedState, pool: &PgPool, now: Option<DateTime<Utc>>) -> Result<(), DbError> {
    use futures_util::StreamExt;
    let due = db::due_targets(pool, now.unwrap_or_else(Utc::now), PROBE).await?;
    let turns = due.into_iter().map(|id| serve(state.clone(), pool.clone(), id, now));
    let results: Vec<Result<(), DbError>> = futures_util::stream::iter(turns).buffer_unordered(AT_ONCE).collect().await;
    results.into_iter().collect::<Result<Vec<()>, _>>().map(|_| ())
}

/// The background worker.
pub async fn run(state: SharedState) {
    let mut newest = crate::events::NEWEST.subscribe();
    let mut pruned = None::<std::time::Instant>;
    loop {
        let _ = tokio::time::timeout(Duration::from_secs(5), newest.changed()).await;
        let Some(pool) = state.pool() else { continue };
        if let Err(err) = round(&state, &pool, None).await {
            tracing::warn!(%err, "messages were not sent, trying again");
        }
        if pruned.is_none_or(|at| at.elapsed() >= Duration::from_secs(3600)) {
            pruned = Some(std::time::Instant::now());
            // New items for the notifications in the browser.
            let _ = lisek_db::notifications::prune_browser_events(&pool).await;
            if let Ok(settings) = db::settings(&pool).await {
                let _ = db::prune_log(&pool, settings.log_days).await;
            }
        }
    }
}

/// The webhooks of older versions become targets: the address is sealed, the
/// old row with the plain one goes. They were told about new items only.
pub async fn adopt_old_webhooks(state: &SharedState, pool: &PgPool) {
    let old = match db::old_webhooks(pool).await {
        Ok(old) => old,
        Err(err) => {
            tracing::error!(%err, "the old webhooks could not be read");
            return;
        }
    };
    let known: HashSet<Uuid> = db::targets(pool).await.unwrap_or_default().into_iter().map(|t| t.id).collect();
    for (id, name, url, kind, enabled) in old {
        let service = match kind.as_str() {
            "discord" => Service::Discord,
            "slack" => Service::Slack,
            _ => Service::Webhook,
        };
        let secret = Secret { url: Some(url), ..Secret::default() };
        let options = Options::default();
        let target = admin::blank(id, &lisek_notifications::text::clip(name.trim(), 100), service, enabled);
        let target = Target {
            secret_sealed: seal(state, id, &secret),
            address_hint: lisek_notifications::target::hint(service, &secret, &options),
            options: serde_json::to_value(&options).unwrap_or_default(),
            events: vec![kinds::MEDIA_ADDED.to_owned()],
            ..target
        };
        let moved = async {
            if !known.contains(&id) {
                db::save_target(pool, &target).await?;
            }
            db::forget_old_webhook(pool, id).await
        };
        match moved.await {
            Ok(()) => tracing::info!(name = %target.name, "a webhook of an older version is now a notification target"),
            Err(err) => tracing::error!(%err, "an old webhook could not be moved"),
        }
    }
}

fn seal(state: &SharedState, id: Uuid, secret: &Secret) -> String {
    state.secrets.seal(&serde_json::to_string(secret).unwrap_or_default(), &context(id))
}
