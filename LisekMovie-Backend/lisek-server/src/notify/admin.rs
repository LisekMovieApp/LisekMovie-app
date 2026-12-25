//! The panel's endpoints for notification targets. Administrators only: an
//! API key never reaches them, and no answer contains an address, a token or
//! a key that was saved.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use lisek_db::PgPool;
use lisek_db::notify::{self as db, Target};
use lisek_notifications::note::{Style, compose, test};
use lisek_notifications::target::{Options, Secret, Service, check, hint};
use lisek_notifications::template::{self, TemplateError};
use lisek_notifications::{Lang, kinds, sample};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Opened, local_allowed, open, seal, send};
use crate::auth::AdminUser;
use crate::json::Json;
use crate::state::SharedState;

const MAX_TARGETS: usize = 50;
/// Test messages of one administrator in a minute.
const TESTS_A_MINUTE: usize = 10;

/// `{error_code, message, message_pl, detail?}`.
#[derive(Debug)]
pub struct NotifyError(StatusCode, &'static str, Option<String>);

/// English and Polish texts of the codes.
fn messages(code: &str) -> (&'static str, &'static str) {
    match code {
        "invalid_target_name" => ("Give the target a name of 1-100 characters.", "Nadaj celowi nazwę (1-100 znaków)."),
        "invalid_target_service" => ("Unknown service.", "Nieznana usługa."),
        "invalid_target_url" => ("This is not a valid http(s) address.", "To nie jest prawidłowy adres http(s)."),
        "target_address_blocked" => (
            "The address leads into the server's own network. Allow local addresses in the settings below if that is intended.",
            "Adres prowadzi do sieci lokalnej serwera. Jeśli tak ma być, zezwól na adresy lokalne w ustawieniach poniżej.",
        ),
        "invalid_discord_url" => ("This is not a Discord webhook address.", "To nie jest adres webhooka Discorda."),
        "invalid_telegram_token" => ("This is not a Telegram bot token.", "To nie jest token bota Telegrama."),
        "invalid_chat_id" => ("The chat is a number or @channel.", "Czat to liczba albo @kanał."),
        "invalid_ntfy_topic" => ("The topic has 1-64 letters, digits, _ or -.", "Temat to 1-64 liter, cyfr, _ lub -."),
        "invalid_target_token" => ("The token has characters it cannot have.", "Token zawiera niedozwolone znaki."),
        "invalid_target_headers" => ("One of the headers is not allowed.", "Jeden z nagłówków jest niedozwolony."),
        "invalid_target_body" => ("The body is not a JSON object or list, or it is too long.", "Treść nie jest obiektem ani listą JSON albo jest za długa."),
        "secrets_for_another_server" => (
            "The address leads to another server. Enter the token, topic and header values again, so that they do not go there by accident.",
            "Adres prowadzi do innego serwera. Podaj ponownie token, temat i wartości nagłówków, żeby nie trafiły tam przypadkiem.",
        ),
        "invalid_target_options" => ("One of the options has a wrong value.", "Jedna z opcji ma nieprawidłową wartość."),
        "invalid_target_events" => ("Choose at least one known type of event.", "Wybierz co najmniej jeden znany typ zdarzeń."),
        "invalid_target_limits" => ("One of the numbers is outside its range.", "Jedna z liczb jest poza zakresem."),
        "unknown_variable" => ("The template uses an unknown variable.", "Szablon używa nieznanej zmiennej."),
        "unclosed_variable" => ("The template has a { without its }.", "W szablonie brakuje zamykającego }."),
        "template_too_long" => ("The template is too long.", "Szablon jest za długi."),
        "too_many_targets" => ("There can be at most 50 targets.", "Celów może być najwyżej 50."),
        "target_not_found" => ("No such target.", "Nie ma takiego celu."),
        "delivery_not_found" => ("No such delivery, or it is being sent now.", "Nie ma takiej dostawy albo jest właśnie wysyłana."),
        "secret_unreadable" => ("The saved address cannot be read with this server's key. Enter it again.", "Zapisanego adresu nie da się odczytać kluczem tego serwera. Podaj go ponownie."),
        "invalid_event_settings" => ("One of the settings is outside its range.", "Jedno z ustawień jest poza zakresem."),
        "rate_limited" => ("Too many test messages. Wait a minute.", "Zbyt wiele prób. Odczekaj minutę."),
        "server_not_ready" => ("The server isn't fully configured yet.", "Serwer nie jest jeszcze skonfigurowany."),
        _ => ("Something went wrong.", "Coś poszło nie tak."),
    }
}

impl IntoResponse for NotifyError {
    fn into_response(self) -> Response {
        let (en, pl) = messages(self.1);
        (self.0, Json(json!({"error_code": self.1, "message": en, "message_pl": pl, "detail": self.2}))).into_response()
    }
}

impl From<lisek_db::DbError> for NotifyError {
    fn from(err: lisek_db::DbError) -> Self {
        tracing::error!(%err, "a notification target query failed");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", None)
    }
}

fn bad(code: &'static str) -> NotifyError {
    NotifyError(StatusCode::BAD_REQUEST, code, None)
}

fn pool(state: &SharedState) -> Result<PgPool, NotifyError> {
    state.pool().ok_or(NotifyError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready", None))
}

fn not_found() -> NotifyError {
    NotifyError(StatusCode::NOT_FOUND, "target_not_found", None)
}

/// What is typed once and never shown again. On a change: missing or `null`
/// keeps what is saved, `""` removes it.
#[derive(Default, Deserialize, utoipa::ToSchema)]
pub struct TargetSecret {
    /// Discord, Slack, webhook: the address; ntfy, Gotify: the server.
    pub url: Option<String>,
    /// Telegram bot token, ntfy access token, Gotify application token.
    pub token: Option<String>,
    /// ntfy: the topic.
    pub topic: Option<String>,
    /// Webhook: extra headers; replaces all of them.
    pub headers: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct TargetRequest {
    pub name: String,
    /// `discord`, `telegram`, `webhook`, `ntfy`, `gotify`, `slack`.
    pub service: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub secret: TargetSecret,
    /// `chat_id`, `thread_id`, `api_base` (Telegram), `style`
    /// (`embed`/`text`, Discord), `poster`, `emoji`, `link`, `silent`,
    /// `priority` (ntfy 1-5, Gotify 0-10), `body` (webhook: an own JSON body
    /// with `{title}`, `{text}`, `{type}`).
    #[serde(default)]
    #[schema(value_type = Object)]
    pub options: Value,
    /// `pl` or `en`.
    pub language: String,
    /// Types of events (docs/API_BOTY.md).
    pub events: Vec<String>,
    /// May get `server.*` events.
    #[serde(default)]
    pub administrative: bool,
    /// Only these libraries. `null`: every one.
    #[serde(default)]
    pub libraries: Option<Vec<Uuid>>,
    #[serde(default)]
    pub max_age_rating: Option<i32>,
    #[serde(default = "yes")]
    pub block_unrated: bool,
    #[serde(default)]
    pub show_paths: bool,
    /// Seconds to wait for more events (0-86400).
    #[serde(default)]
    pub window_seconds: i32,
    /// More events than this at once: one list (1-100).
    #[serde(default = "ten")]
    pub list_over: i32,
    /// One message a day at this minute of the day (0-1439) instead of
    /// messages as things happen.
    #[serde(default)]
    pub digest_minute: Option<i32>,
    /// `{"media.added": "{tytuł} ({rok})"}`.
    #[serde(default)]
    pub templates: BTreeMap<String, String>,
    /// Webhook: a new key for the signature, shown once in the answer.
    #[serde(default)]
    pub new_signing_key: bool,
}

fn yes() -> bool {
    true
}
fn ten() -> i32 {
    10
}

/// A target as the panel sees it: nothing here opens the service.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TargetView {
    pub id: Uuid,
    pub name: String,
    pub service: String,
    pub enabled: bool,
    /// Masked: `https://discord.com/•••x7Qa`.
    pub address: String,
    pub has_token: bool,
    pub has_signing_key: bool,
    /// Names of the extra headers, without their values.
    pub header_names: Vec<String>,
    #[schema(value_type = Object)]
    pub options: Value,
    pub language: String,
    pub events: Vec<String>,
    pub administrative: bool,
    pub libraries: Option<Vec<Uuid>>,
    pub max_age_rating: Option<i32>,
    pub block_unrated: bool,
    pub show_paths: bool,
    pub window_seconds: i32,
    pub list_over: i32,
    pub digest_minute: Option<i32>,
    #[schema(value_type = std::collections::HashMap<String, String>)]
    pub templates: Value,
    /// Failures in a row.
    pub failures: i32,
    /// Paused after too many failures; tried again once an hour.
    pub paused_at: Option<DateTime<Utc>>,
    pub last_ok_at: Option<DateTime<Utc>>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
}

fn view(state: &SharedState, t: Target) -> TargetView {
    let secret = open(state, &t).map(|o| o.secret).unwrap_or_default();
    TargetView {
        has_token: secret.token.is_some(),
        has_signing_key: secret.signing_key.is_some(),
        header_names: secret.headers.keys().cloned().collect(),
        id: t.id,
        name: t.name,
        service: t.service,
        enabled: t.enabled,
        address: t.address_hint,
        options: t.options,
        language: t.language,
        events: t.events,
        administrative: t.administrative,
        libraries: t.libraries,
        max_age_rating: t.max_age_rating,
        block_unrated: t.block_unrated,
        show_paths: t.show_paths,
        window_seconds: t.window_seconds,
        list_over: t.list_over,
        digest_minute: t.digest_minute,
        templates: t.templates,
        failures: t.failures,
        paused_at: t.paused_at,
        last_ok_at: t.last_ok_at,
        last_error_at: t.last_error_at,
        last_error: t.last_error,
        created_at: t.created_at,
    }
}

/// A target with the defaults and nothing that opens it yet.
pub(super) fn blank(id: Uuid, name: &str, service: Service, enabled: bool) -> Target {
    Target {
        id,
        name: if name.is_empty() { service.name().to_owned() } else { name.to_owned() },
        service: service.name().to_owned(),
        enabled,
        secret_sealed: String::new(),
        address_hint: String::new(),
        options: json!({}),
        language: "pl".into(),
        events: Vec::new(),
        administrative: false,
        libraries: None,
        max_age_rating: None,
        block_unrated: true,
        show_paths: false,
        window_seconds: 0,
        list_over: 10,
        digest_minute: None,
        templates: json!({}),
        failures: 0,
        paused_at: None,
        last_ok_at: None,
        last_error_at: None,
        last_error: None,
        not_before: None,
        created_at: Utc::now(),
    }
}

/// `new` over `old`: missing keeps, empty removes.
fn merged(old: Option<String>, new: Option<String>) -> Option<String> {
    match new {
        None => old,
        Some(v) if v.trim().is_empty() => None,
        Some(v) => Some(v.trim().to_owned()),
    }
}

/// Scheme, host and port: who receives what is sent to `link`.
fn origin(link: &str) -> Option<String> {
    reqwest::Url::parse(link.trim()).ok().map(|u| u.origin().ascii_serialization())
}

fn check_template(kind: &str, text: &str) -> Result<(), NotifyError> {
    let refuse = |code, detail| Err(NotifyError(StatusCode::BAD_REQUEST, code, detail));
    if !kinds::ALL.contains(&kind) {
        return refuse("invalid_target_events", Some(kind.chars().take(60).collect()));
    }
    match template::check(text) {
        Ok(()) => Ok(()),
        Err(TemplateError::Unknown(name)) => refuse("unknown_variable", Some(name)),
        Err(TemplateError::Unclosed) => refuse("unclosed_variable", None),
        Err(TemplateError::TooLong) => refuse("template_too_long", None),
    }
}

/// Checks a request over what is saved (`old`); returns the target to write
/// and a new signing key to show once.
async fn checked(state: &SharedState, pool: &PgPool, id: Uuid, old: Option<&Target>, req: TargetRequest) -> Result<(Target, Option<String>), NotifyError> {
    let name = req.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(bad("invalid_target_name"));
    }
    let service = Service::parse(&req.service).ok_or(bad("invalid_target_service"))?;
    let lang = Lang::parse(&req.language).ok_or(bad("invalid_target_options"))?;
    // Another service: nothing of the old one's secrets fits.
    let same = old.filter(|t| t.service == service.name());
    let saved = same.and_then(|t| open(state, t)).map(|o| o.secret).unwrap_or_default();
    let given = req.secret;
    let (token_given, topic_given, headers_given) = (given.token.is_some(), given.topic.is_some(), given.headers.is_some());
    let mut secret = Secret {
        url: merged(saved.url.clone(), given.url),
        token: merged(saved.token.clone(), given.token),
        topic: merged(saved.topic.clone(), given.topic),
        headers: given.headers.map_or_else(|| saved.headers.clone(), |h| h.into_iter().map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())).filter(|(k, _)| !k.is_empty()).collect()),
        signing_key: saved.signing_key.clone(),
    };
    // An empty value of a header that is saved keeps it (the panel shows only names).
    let mut kept_header = !headers_given && !secret.headers.is_empty();
    for (name, value) in secret.headers.iter_mut().filter(|(_, v)| v.is_empty()) {
        if let Some(old) = saved.headers.get(name) {
            value.clone_from(old);
            kept_header = true;
        }
    }
    let mut shown = None;
    if service == Service::Webhook && (secret.signing_key.is_none() || req.new_signing_key) {
        let key = format!("lsw_{}", lisek_auth::generate_session_token());
        secret.signing_key = Some(key.clone());
        shown = Some(key);
    }
    if service != Service::Webhook {
        (secret.signing_key, secret.headers) = (None, BTreeMap::new());
    }
    let options: Options = if req.options.is_null() { Options::default() } else { serde_json::from_value(req.options).map_err(|_| bad("invalid_target_options"))? };
    let options = Options { chat_id: options.chat_id.map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()), api_base: options.api_base.map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()), ..options };
    check(service, &secret, &options).map_err(bad)?;
    let settings = db::settings(pool).await?;
    for link in [secret.url.as_deref(), options.api_base.as_deref()].into_iter().flatten() {
        if crate::outbound::reachable(link, local_allowed(&settings)).await == Err(crate::outbound::SendError::BlockedAddress) {
            return Err(bad("target_address_blocked"));
        }
    }
    // What is saved cannot be read in the panel; it must not be possible to
    // have it sent to a server of one's choice either.
    if let Some(old) = same {
        let before: Options = serde_json::from_value(old.options.clone()).unwrap_or_default();
        let server = |secret: &Secret, options: &Options| if service == Service::Telegram { origin(options.api_base.as_deref().unwrap_or("https://api.telegram.org")) } else { origin(secret.url.as_deref().unwrap_or_default()) };
        let kept = (!token_given && secret.token.is_some()) || (!topic_given && secret.topic.is_some()) || (kept_header && service == Service::Webhook);
        if kept && server(&saved, &before) != server(&secret, &options) {
            return Err(bad("secrets_for_another_server"));
        }
    }
    let mut events: Vec<String> = Vec::new();
    for kind in &req.events {
        if !kinds::ALL.contains(&kind.as_str()) {
            return Err(bad("invalid_target_events"));
        }
        if !events.contains(kind) {
            events.push(kind.clone());
        }
    }
    if events.is_empty() {
        return Err(bad("invalid_target_events"));
    }
    let numbers = (0..=86_400).contains(&req.window_seconds)
        && (1..=100).contains(&req.list_over)
        && req.digest_minute.is_none_or(|m| (0..1440).contains(&m))
        && req.max_age_rating.is_none_or(|a| (0..=lisek_db::access::MAX_AGE_RATING).contains(&a))
        && req.libraries.as_ref().is_none_or(|l| l.len() <= 200);
    if !numbers {
        return Err(bad("invalid_target_limits"));
    }
    let templates: BTreeMap<String, String> = req.templates.into_iter().map(|(k, v)| (k, v.trim().to_owned())).filter(|(_, v)| !v.is_empty()).collect();
    for (kind, text) in &templates {
        check_template(kind, text)?;
    }
    let target = Target {
        secret_sealed: seal(state, id, &secret),
        address_hint: hint(service, &secret, &options),
        options: serde_json::to_value(&options).unwrap_or_default(),
        language: lang.code().to_owned(),
        events,
        administrative: req.administrative,
        libraries: req.libraries,
        max_age_rating: req.max_age_rating,
        block_unrated: req.block_unrated,
        show_paths: req.show_paths,
        window_seconds: req.window_seconds,
        list_over: req.list_over,
        digest_minute: req.digest_minute,
        templates: json!(templates),
        ..blank(id, &name, service, req.enabled)
    };
    Ok((target, shown))
}

/// What the audit log says: never an address or a token.
fn detail(t: &Target) -> Value {
    json!({"service": t.service, "enabled": t.enabled, "events": t.events, "administrative": t.administrative, "libraries": t.libraries.as_ref().map(Vec::len),
        "max_age_rating": t.max_age_rating, "show_paths": t.show_paths, "address": t.address_hint})
}

#[utoipa::path(get, path = "/api/admin/notify/targets", tag = "admin", responses((status = 200, body = Vec<TargetView>), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn list(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<TargetView>>, NotifyError> {
    Ok(Json(db::targets(&pool(&state)?).await?.into_iter().map(|t| view(&state, t)).collect()))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct SavedTarget {
    pub target: TargetView,
    /// Webhook: the key of the signature, shown this once.
    pub signing_key: Option<String>,
}

#[utoipa::path(post, path = "/api/admin/notify/targets", tag = "admin", request_body = TargetRequest, responses((status = 200, body = SavedTarget), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn create(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<TargetRequest>) -> Result<Json<SavedTarget>, NotifyError> {
    let pool = pool(&state)?;
    if db::targets(&pool).await?.len() >= MAX_TARGETS {
        return Err(bad("too_many_targets"));
    }
    let (target, signing_key) = checked(&state, &pool, Uuid::new_v4(), None, req).await?;
    db::save_target(&pool, &target).await?;
    crate::dashboard::audit(&state, &admin, "notify_target_created", Some(target.name.clone()), detail(&target), None);
    Ok(Json(SavedTarget { target: view(&state, target), signing_key }))
}

#[utoipa::path(put, path = "/api/admin/notify/targets/{target_id}", tag = "admin", params(("target_id" = Uuid, Path)), request_body = TargetRequest, responses((status = 200, body = SavedTarget), (status = 400), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn change(admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(req): Json<TargetRequest>) -> Result<Json<SavedTarget>, NotifyError> {
    let pool = pool(&state)?;
    let old = db::target(&pool, id).await?.ok_or_else(not_found)?;
    let (target, signing_key) = checked(&state, &pool, id, Some(&old), req).await?;
    db::save_target(&pool, &target).await?;
    crate::dashboard::audit(&state, &admin, "notify_target_changed", Some(target.name.clone()), json!({"before": detail(&old), "after": detail(&target)}), None);
    let saved = db::target(&pool, id).await?.ok_or_else(not_found)?;
    Ok(Json(SavedTarget { target: view(&state, saved), signing_key }))
}

#[utoipa::path(delete, path = "/api/admin/notify/targets/{target_id}", tag = "admin", params(("target_id" = Uuid, Path)), responses((status = 204), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn delete(admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, NotifyError> {
    let pool = pool(&state)?;
    let old = db::target(&pool, id).await?.ok_or_else(not_found)?;
    if !db::delete_target(&pool, id).await? {
        return Err(not_found());
    }
    crate::dashboard::audit(&state, &admin, "notify_target_deleted", Some(old.name), json!({"service": old.service}), None);
    Ok(StatusCode::NO_CONTENT)
}

/// How a test message went.
#[derive(Serialize, utoipa::ToSchema)]
pub struct TestResult {
    pub ok: bool,
    /// The service's status code; missing when it was not reached.
    pub status: Option<u16>,
    /// `timeout`, `connection_failed`, `blocked_address`, or the service's answer.
    pub error: Option<String>,
    pub duration_ms: u64,
}

fn may_test(admin: Uuid) -> bool {
    static SENT: LazyLock<Mutex<HashMap<Uuid, VecDeque<Instant>>>> = LazyLock::new(Default::default);
    let Ok(mut sent) = SENT.lock() else { return false };
    let mine = sent.entry(admin).or_default();
    while mine.front().is_some_and(|at| at.elapsed() >= Duration::from_secs(60)) {
        mine.pop_front();
    }
    if mine.len() >= TESTS_A_MINUTE {
        return false;
    }
    mine.push_back(Instant::now());
    true
}

/// Sends a test message now and says how it went.
#[utoipa::path(post, path = "/api/admin/notify/targets/{target_id}/test", tag = "admin", params(("target_id" = Uuid, Path)), responses((status = 200, body = TestResult), (status = 401), (status = 403), (status = 404), (status = 429)), security(("lisek_auth" = [])))]
pub async fn send_test(admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<TestResult>, NotifyError> {
    let pool = pool(&state)?;
    let target = db::target(&pool, id).await?.ok_or_else(not_found)?;
    if !may_test(admin.0.user.id) {
        return Err(NotifyError(StatusCode::TOO_MANY_REQUESTS, "rate_limited", None));
    }
    let opened: Opened = open(&state, &target).ok_or(NotifyError(StatusCode::CONFLICT, "secret_unreadable", None))?;
    let settings = db::settings(&pool).await?;
    let note = test(&target.name, opened.lang);
    let message = send::build(&state, &pool, &opened, Some(note), Vec::new(), Uuid::new_v4()).await;
    let sent = send::deliver(&opened, message, local_allowed(&settings)).await;
    let ok = sent.outcome == lisek_notifications::retry::Outcome::Delivered;
    if ok {
        db::target_ok(&pool, id).await?;
    }
    crate::dashboard::audit(&state, &admin, "notify_target_tested", Some(target.name), json!({"status": sent.status}), Some(if ok { "ok" } else { "failed" }.to_owned()));
    Ok(Json(TestResult { ok, status: sent.status, error: sent.error, duration_ms: sent.took.as_millis() as u64 }))
}

/// Starts a paused target again.
#[utoipa::path(post, path = "/api/admin/notify/targets/{target_id}/resume", tag = "admin", params(("target_id" = Uuid, Path)), responses((status = 204), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn resume(admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, NotifyError> {
    let pool = pool(&state)?;
    let target = db::target(&pool, id).await?.ok_or_else(not_found)?;
    db::resume(&pool, id).await?;
    crate::dashboard::audit(&state, &admin, "notify_target_resumed", Some(target.name), json!({}), None);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct PreviewRequest {
    /// The type of event.
    pub event: String,
    pub language: String,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub emoji: bool,
    #[serde(default)]
    pub show_paths: bool,
}

/// A made-up event in the words the target would get.
#[derive(Serialize, utoipa::ToSchema)]
pub struct Preview {
    pub first_line: String,
    pub text: String,
    pub fields: Vec<PreviewField>,
    pub color: String,
    /// The variables with a value for this type of event.
    #[schema(value_type = std::collections::HashMap<String, String>)]
    pub variables: Value,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PreviewField {
    pub label: String,
    pub value: String,
}

#[utoipa::path(post, path = "/api/admin/notify/preview", tag = "admin", request_body = PreviewRequest, responses((status = 200, body = Preview), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn preview(_admin: AdminUser, Json(req): Json<PreviewRequest>) -> Result<Json<Preview>, NotifyError> {
    let lang = Lang::parse(&req.language).ok_or(bad("invalid_target_options"))?;
    if !kinds::ALL.contains(&req.event.as_str()) {
        return Err(bad("invalid_target_events"));
    }
    let mut payload = sample::payload(&req.event, lang);
    if !req.show_paths
        && let Some(item) = payload.get_mut("item").and_then(Value::as_object_mut)
    {
        item.remove("path");
    }
    let mut note = compose(&req.event, &payload, None, Style { lang, site: None });
    let variables: BTreeMap<&str, String> = note.values.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (*k, v.clone())).collect();
    if let Some(text) = req.template.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        check_template(&req.event, text)?;
        note = note.clone().with_template(text).unwrap_or(note);
    }
    let first = note.first_line();
    Ok(Json(Preview {
        first_line: if req.emoji { format!("{} {first}", note.emoji) } else { first },
        text: note.body.clone(),
        fields: note.fields.iter().map(|f| PreviewField { label: f.label.clone(), value: f.value.clone() }).collect(),
        color: format!("#{:06x}", note.color),
        variables: json!(variables),
    }))
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct DeliveriesQuery {
    pub target: Option<Uuid>,
    /// `waiting`, `sending`, `sent`, `failed`, `skipped`.
    pub status: Option<String>,
    /// `next_cursor` of the previous page.
    pub cursor: Option<String>,
    /// 1-200 (default 50).
    pub limit: Option<i64>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct Deliveries {
    pub deliveries: Vec<db::Delivery>,
    pub next_cursor: Option<String>,
}

#[utoipa::path(get, path = "/api/admin/notify/deliveries", tag = "admin", params(DeliveriesQuery), responses((status = 200, body = Deliveries), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn deliveries(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<DeliveriesQuery>) -> Result<Json<Deliveries>, NotifyError> {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let before = match q.cursor.as_deref().filter(|c| !c.is_empty()) {
        Some(text) => {
            let parsed = text.split_once('_').and_then(|(at, id)| Some((DateTime::from_timestamp_micros(at.parse().ok()?)?, Uuid::parse_str(id).ok()?)));
            Some(parsed.ok_or(bad("invalid_cursor"))?)
        }
        None => None,
    };
    let mut rows = db::log(&pool(&state)?, q.target, q.status.as_deref().filter(|s| !s.is_empty()), before, limit + 1).await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next_cursor = more.then(|| rows.last().map(|r| format!("{}_{}", r.created_at.timestamp_micros(), r.id))).flatten();
    Ok(Json(Deliveries { deliveries: rows, next_cursor }))
}

/// Sends a delivery again.
#[utoipa::path(post, path = "/api/admin/notify/deliveries/{delivery_id}/retry", tag = "admin", params(("delivery_id" = Uuid, Path)), responses((status = 204), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn retry_delivery(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, NotifyError> {
    if db::retry(&pool(&state)?, id).await? { Ok(StatusCode::NO_CONTENT) } else { Err(NotifyError(StatusCode::NOT_FOUND, "delivery_not_found", None)) }
}

/// Removes a line of the log; what still waits is not sent.
#[utoipa::path(delete, path = "/api/admin/notify/deliveries/{delivery_id}", tag = "admin", params(("delivery_id" = Uuid, Path)), responses((status = 204), (status = 401), (status = 403), (status = 404)), security(("lisek_auth" = [])))]
pub async fn delete_delivery(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, NotifyError> {
    if db::delete_delivery(&pool(&state)?, id).await? { Ok(StatusCode::NO_CONTENT) } else { Err(NotifyError(StatusCode::NOT_FOUND, "delivery_not_found", None)) }
}

/// How events are put together, and where messages may go.
#[derive(Serialize, Deserialize, utoipa::ToSchema)]
pub struct IntegrationSettings {
    pub events: lisek_db::events::Settings,
    pub messages: db::Settings,
}

#[utoipa::path(get, path = "/api/admin/notify/settings", tag = "admin", responses((status = 200, body = IntegrationSettings), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn settings(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<IntegrationSettings>, NotifyError> {
    let pool = pool(&state)?;
    Ok(Json(IntegrationSettings { events: lisek_db::events::settings(&pool).await?, messages: db::settings(&pool).await? }))
}

fn settings_ok(s: &IntegrationSettings) -> bool {
    let e = &s.events;
    (0..=3600).contains(&e.window_seconds)
        && (0..=3600).contains(&e.details_wait_seconds)
        && (1..=200).contains(&e.summary_over)
        && (1..=365).contains(&e.retention_days)
        && (0..=3600).contains(&e.record_merge_seconds)
        && (0..=86_400).contains(&e.record_cooldown_seconds)
        && (1..=100_000).contains(&e.record_min_gain)
        && (0..=100_000).contains(&e.record_min_score)
        && (0.0..=100.0).contains(&e.rare_percent)
        && e.record_periods.iter().all(|p| ["all", "today", "week"].contains(&p.as_str()))
        && (1..=365).contains(&s.messages.log_days)
}

#[utoipa::path(put, path = "/api/admin/notify/settings", tag = "admin", request_body = IntegrationSettings, responses((status = 200, body = IntegrationSettings), (status = 400), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn save_settings(admin: AdminUser, State(state): State<SharedState>, Json(mut req): Json<IntegrationSettings>) -> Result<Json<IntegrationSettings>, NotifyError> {
    let pool = pool(&state)?;
    req.events.record_periods.sort();
    req.events.record_periods.dedup();
    req.messages.public_url = req.messages.public_url.map(|u| u.trim().trim_end_matches('/').to_owned()).filter(|u| !u.is_empty());
    let site_ok = req.messages.public_url.as_deref().is_none_or(|u| {
        u.len() <= 300 && reqwest::Url::parse(u).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some() && u.username().is_empty() && u.query().is_none() && u.fragment().is_none())
    });
    if !site_ok {
        return Err(bad("invalid_target_url"));
    }
    if !settings_ok(&req) {
        return Err(bad("invalid_event_settings"));
    }
    let before = db::settings(&pool).await?;
    lisek_db::events::save_settings(&pool, &req.events).await?;
    db::save_settings(&pool, &req.messages).await?;
    crate::dashboard::audit(&state, &admin, "notify_settings", None, json!({"allow_local": {"before": before.allow_local, "after": req.messages.allow_local}, "events": req.events}), None);
    Ok(Json(req))
}

/// Numbers for the tile of the main panel.
#[utoipa::path(get, path = "/api/admin/notify/numbers", tag = "admin", responses((status = 200, body = db::Numbers), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn numbers(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<db::Numbers>, NotifyError> {
    Ok(Json(db::numbers(&pool(&state)?).await?))
}
