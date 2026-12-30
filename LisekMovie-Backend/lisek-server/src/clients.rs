//! Faza 37: who is calling (application, device, address), the public
//! handshake for apps, and the device lists of accounts and administrators.
//!
//! What a client says about itself is a declaration, not proof: it names
//! devices and fills statistics, and never decides access.

use std::net::IpAddr;

use crate::json::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use lisek_db::devices::{self as db, ClientSettings, DeviceEntry, DeviceInfo, LoginEntry, LoginFilter};
use lisek_telemetry::identity::{self, App, Declared, Identity};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::auth::{AdminUser, AuthUser};
use crate::state::SharedState;

/// The API level. Raised only for a breaking change; additions (new
/// fields, new endpoints) keep it. Clients send nothing; the server sends it
/// in every response as `X-Lisek-Api-Version` and in the handshake.
pub const API_VERSION: u32 = 1;
/// The oldest API level this server still answers in full.
pub const MIN_API_VERSION: u32 = 1;

/// The declared identity of a request (headers, then `Authorization`).
pub fn declared(headers: &HeaderMap) -> Declared {
    Declared::from_headers(|name| headers.get(name).and_then(|v| v.to_str().ok()))
}

pub fn user_agent(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok())
}

/// The identity of a request, with what the login body adds.
pub fn identify(headers: &HeaderMap, body: Declared) -> Identity {
    identity::identify(&declared(headers).or(body), user_agent(headers))
}

/// The client's address: `X-Forwarded-For` only from the web app and
/// trusted proxies (`client_addr`).
pub async fn client_ip(pool: &lisek_db::PgPool, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    let trusted = lisek_db::playback::settings(pool).await.map(|s| s.trusted_proxies).unwrap_or_default();
    crate::client_addr::trust().resolve(peer, headers, &trusted)
}

/// A device key for a client that sent no `device_id`: the same kind of
/// client with the same name reuses one device instead of a new row per
/// sign-in.
pub fn device_key(id: &Identity) -> String {
    match &id.device_id {
        Some(key) => key.clone(),
        None => {
            let basis = format!(
                "{}|{}|{}|{}|{}",
                id.app.as_str(),
                id.platform,
                id.browser.as_deref().unwrap_or(""),
                id.client,
                id.device_name.as_deref().unwrap_or("")
            );
            format!("auto:{}", &lisek_auth::hash_session_token(&basis)[..22])
        }
    }
}

/// What gets stored about the device of a request.
pub fn device_info(id: &Identity, ip: Option<IpAddr>, store_full_ip: bool) -> DeviceInfo {
    let usable = ip.filter(|ip| !ip.is_unspecified());
    DeviceInfo {
        device_key: device_key(id),
        app: id.app.as_str().to_owned(),
        client: id.client.clone(),
        platform: id.platform.clone(),
        app_version: id.version.clone(),
        os_version: id.os_version.clone(),
        arch: id.arch.clone(),
        browser: id.browser.clone(),
        guessed: id.guessed,
        reported_name: id.device_name.clone(),
        ip: usable.map(|ip| identity::short_ip(ip, store_full_ip)),
        ip_local: usable.map(identity::is_local),
    }
}

/// The settings key of an application's version policy.
fn policy_key(app: App) -> &'static str {
    match app {
        App::Android => "android",
        App::AndroidTv => "androidtv",
        App::Desktop => "desktop",
        App::Ios => "ios",
        App::Web => "web",
        App::Api | App::Unknown => "",
    }
}

/// How a client's version compares with the administrator's policy.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct VersionVerdict {
    /// `ok`, `update_recommended`, `update_required` or `unknown`.
    pub status: &'static str,
    pub min_version: Option<String>,
    pub recommended_version: Option<String>,
    pub update_url: Option<String>,
    /// A message for the user (Polish), when an update is recommended or required.
    pub message: Option<String>,
}

pub fn verdict(settings: &ClientSettings, id: &Identity) -> VersionVerdict {
    let policy = settings.client_versions.get(policy_key(id.app)).cloned().unwrap_or(Value::Null);
    // Android TV falls back to the Android policy (one APK).
    let policy = if policy.is_null() && id.app == App::AndroidTv { settings.client_versions.get("android").cloned().unwrap_or(Value::Null) } else { policy };
    let text = |k: &str| policy.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let (min, recommended, url, message) = (text("min"), text("recommended"), text("url"), text("message"));
    let below = |limit: &Option<String>| match (id.version.as_deref(), limit.as_deref()) {
        (Some(v), Some(l)) => identity::compare_versions(v, l) == Some(std::cmp::Ordering::Less),
        _ => false,
    };
    let status = if id.version.is_none() || policy.is_null() {
        if id.version.is_none() { "unknown" } else { "ok" }
    } else if below(&min) {
        "update_required"
    } else if below(&recommended) {
        "update_recommended"
    } else {
        "ok"
    };
    let message = match status {
        "update_required" => Some(message.unwrap_or_else(|| {
            format!("Ta wersja aplikacji nie jest już obsługiwana przez serwer. Zaktualizuj ją do wersji {} lub nowszej.", min.clone().unwrap_or_default())
        })),
        "update_recommended" => Some(message.unwrap_or_else(|| {
            format!("Dostępna jest nowsza wersja aplikacji ({}). Zalecamy aktualizację.", recommended.clone().unwrap_or_default())
        })),
        _ => None,
    };
    VersionVerdict { status, min_version: min, recommended_version: recommended, update_url: url, message }
}

// --- Handshake ------------------------------------------------------------------------

/// Library types this server can hold.
const LIBRARY_TYPES: [&str; 7] = ["movies", "tv_shows", "concerts", "music", "audiobooks", "ebooks", "live_tv"];

/// Feature flags (strings, so a client ignores the ones it does not know).
const FEATURES: [&str; 32] = [
    "password_login",
    "device_code",
    "refresh_tokens",
    "media_tokens",
    "client_headers",
    "devices",
    "hls",
    "direct_play",
    "remux",
    "transcode",
    "subtitles",
    "trickplay",
    "chapters",
    "syncplay",
    "downloads",
    "music",
    "audiobooks",
    "ebooks",
    "concerts",
    "livetv",
    "tv_channels",
    "notifications_socket",
    // Faza 49: playlists of films and episodes (`/api/playlists`).
    "video_playlists",
    // Faza 49: `/api/me/continue` (films and the next episode).
    "continue_watching",
    // Faza 41: `?w=` copies of pictures (widths in `image_variants`).
    "image_variants",
    // Faza 43: commands from the admin panel over the notification socket
    // (`remote_commands`, `remote_protocol`; docs/API_KLIENTOW.md, section 9).
    "remote_commands",
    // Faza 41: gzip/brotli JSON for clients that send `Accept-Encoding`.
    "http_compression",
    // Faza 53: `POST /api/admin/panel-ticket` (the panel from the apps).
    "panel_ticket",
    // Faza 42: `POST /api/reports` (the apps' "Zgłoś problem"); limits in
    // the handshake's `bug_reports`.
    "bug_reports",
    // Faza 46: an item's file status (`GET /api/media/{id}/file-status`,
    // `/api/media/file-flags`: "Niedostępne", "Zreuploadowano") and, for
    // administrators, removal and re-upload (`/api/admin/files/*`).
    "file_status",
    "item_removal",
    // `?convert=true` on music and audiobook streams: MP3 whatever the file is.
    "audio_convert",
];

#[derive(Serialize, utoipa::ToSchema)]
pub struct HelloAuth {
    pub access_ttl_seconds: u64,
    pub refresh_ttl_seconds: u64,
    pub device_code_ttl_seconds: u64,
    pub media_token_ttl_seconds: u64,
    /// Where a person approves a device code (`{server}/link?code=…`).
    pub link_path: &'static str,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct HelloClient {
    /// How the server sees the caller.
    pub app: App,
    pub platform: String,
    pub version: Option<String>,
    #[serde(flatten)]
    pub verdict: VersionVerdict,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct HelloResponse {
    /// Always `lisek-server`: "this is a LisekMovie server".
    pub product: &'static str,
    /// Stable id of this installation (the same server under two addresses).
    pub server_id: Option<Uuid>,
    pub server_name: String,
    pub version: &'static str,
    pub api_version: u32,
    pub min_api_version: u32,
    pub features: Vec<&'static str>,
    /// Faza 41: the widths `?w=` is rounded up to on picture addresses.
    pub image_variants: Vec<u32>,
    /// Faza 43: commands the admin panel can send (an app announces the ones it carries out).
    pub remote_commands: Vec<&'static str>,
    /// Faza 43: version of the command frames (`remote_command.v`).
    pub remote_protocol: u32,
    pub library_types: Vec<&'static str>,
    /// The First-Run Wizard has not been finished.
    pub setup_required: bool,
    /// The request arrived over HTTPS (directly or through a proxy that said so).
    pub https: bool,
    pub auth: HelloAuth,
    /// The caller's version against the administrator's policy.
    pub client: HelloClient,
    /// The policy per application: `{"android": {"min", "recommended", "url"}}`.
    #[schema(value_type = std::collections::HashMap<String, std::collections::HashMap<String, String>>)]
    pub clients: Value,
    /// The local network announcement (`_lisek._tcp`) is on.
    pub discovery: bool,
    /// Faza 42: the limits of `POST /api/reports`.
    pub bug_reports: HelloBugReports,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct HelloBugReports {
    /// Characters.
    pub max_description: usize,
    /// Bytes; a longer log keeps its end.
    pub max_log_bytes: usize,
    pub max_screenshot_bytes: usize,
}

async fn hello_response(state: &SharedState, headers: &HeaderMap) -> HelloResponse {
    let id = identify(headers, Declared::default());
    let settings = match state.pool() {
        Some(pool) => db::client_settings(&pool).await.ok(),
        None => None,
    };
    let https = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("https"));
    let verdict_value = settings.as_ref().map(|s| verdict(s, &id)).unwrap_or(VersionVerdict {
        status: if id.version.is_some() { "ok" } else { "unknown" },
        min_version: None,
        recommended_version: None,
        update_url: None,
        message: None,
    });
    HelloResponse {
        product: "lisek-server",
        server_id: settings.as_ref().map(|s| s.server_id),
        server_name: settings.as_ref().map(|s| s.server_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(host_name),
        version: env!("CARGO_PKG_VERSION"),
        api_version: API_VERSION,
        min_api_version: MIN_API_VERSION,
        features: FEATURES.to_vec(),
        image_variants: crate::images::STEPS.to_vec(),
        remote_commands: crate::remote::COMMANDS.to_vec(),
        remote_protocol: crate::remote::PROTOCOL,
        library_types: LIBRARY_TYPES.to_vec(),
        setup_required: state.pool().is_none(),
        https,
        auth: HelloAuth {
            access_ttl_seconds: lisek_auth::ACCESS_TTL.as_secs(),
            refresh_ttl_seconds: lisek_auth::REFRESH_TTL.as_secs(),
            device_code_ttl_seconds: lisek_auth::DEVICE_CODE_TTL.as_secs(),
            media_token_ttl_seconds: lisek_auth::MEDIA_TOKEN_TTL.as_secs(),
            link_path: "/link",
        },
        client: HelloClient { app: id.app, platform: id.platform.clone(), version: id.version.clone(), verdict: verdict_value },
        clients: settings.as_ref().map(|s| s.client_versions.clone()).unwrap_or(Value::Object(Default::default())),
        discovery: settings.as_ref().is_some_and(|s| s.discovery_enabled),
        bug_reports: HelloBugReports {
            max_description: crate::bug_reports::MAX_DESCRIPTION,
            max_log_bytes: crate::bug_reports::MAX_LOG_BYTES,
            max_screenshot_bytes: crate::bug_reports::MAX_SCREENSHOT_BYTES,
        },
    }
}

pub fn host_name() -> String {
    std::env::var("LISEK_SERVER_NAME")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|n| identity::clean(&n, 64))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "LisekMovie".to_owned())
}

/// Public handshake for apps: is this a LisekMovie server, what can it do,
/// and is the calling app's version supported. No session needed; nothing
/// private in it.
#[utoipa::path(get, path = "/api/client/hello", tag = "clients", responses((status = 200, body = HelloResponse)))]
pub async fn hello(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(hello_response(&state, &headers).await)).into_response()
}

/// The same handshake under the path the desktop app asks first
/// (`proposals/SERVER_TODO.md` P1-1).
#[utoipa::path(get, path = "/api/system/info", tag = "clients", responses((status = 200, body = HelloResponse)))]
pub async fn system_info(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    hello(State(state), headers).await
}

// --- Errors ----------------------------------------------------------------------------

/// Error of the endpoints here: `{error_code, message, message_pl}`.
#[derive(Debug)]
pub struct ClientsError(pub StatusCode, pub &'static str);

impl From<lisek_db::DbError> for ClientsError {
    fn from(e: lisek_db::DbError) -> Self {
        tracing::error!(error = %e, "devices query failed");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

impl IntoResponse for ClientsError {
    fn into_response(self) -> Response {
        crate::auth::error_body(self.0, self.1, None)
    }
}

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, ClientsError> {
    state.pool().ok_or(ClientsError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

// --- My devices ----------------------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct MyDevicesResponse {
    pub devices: Vec<DeviceEntry>,
    /// The device and session of this request.
    pub current_device: Option<Uuid>,
    pub current_session: Option<Uuid>,
}

/// The account's devices and their sessions.
#[utoipa::path(get, path = "/api/auth/devices", tag = "auth", responses((status = 200, body = MyDevicesResponse), (status = 401)), security(("lisek_auth" = [])))]
pub async fn my_devices(auth: AuthUser, State(state): State<SharedState>) -> Result<Json<MyDevicesResponse>, ClientsError> {
    let pool = pool(&state)?;
    Ok(Json(MyDevicesResponse { devices: db::list_devices(&pool, auth.user.id).await?, current_device: auth.device, current_session: Some(auth.session_id) }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RenameRequest {
    /// Up to 64 characters; empty: back to the name the app reported.
    pub name: String,
}

#[utoipa::path(put, path = "/api/auth/devices/{device_id}", tag = "auth", params(("device_id" = Uuid, Path)), request_body = RenameRequest, responses((status = 204), (status = 400), (status = 404)), security(("lisek_auth" = [])))]
pub async fn rename_device(auth: AuthUser, State(state): State<SharedState>, Path(device_id): Path<Uuid>, Json(req): Json<RenameRequest>) -> Result<StatusCode, ClientsError> {
    let name = identity::clean(&req.name, identity::MAX_DEVICE_NAME);
    if req.name.chars().count() > 200 {
        return Err(ClientsError(StatusCode::BAD_REQUEST, "invalid_name"));
    }
    if db::rename_device(&pool(&state)?, auth.user.id, device_id, &name).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ClientsError(StatusCode::NOT_FOUND, "device_not_found"))
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct SignedOut {
    /// Sessions ended.
    pub sessions: u64,
}

/// Signs a device of the account out (every session on it).
#[utoipa::path(delete, path = "/api/auth/devices/{device_id}", tag = "auth", params(("device_id" = Uuid, Path)), responses((status = 200, body = SignedOut), (status = 404)), security(("lisek_auth" = [])))]
pub async fn sign_out_device(auth: AuthUser, State(state): State<SharedState>, Path(device_id): Path<Uuid>) -> Result<Json<SignedOut>, ClientsError> {
    let sessions = db::sign_out_device(&pool(&state)?, auth.user.id, device_id).await?.ok_or(ClientsError(StatusCode::NOT_FOUND, "device_not_found"))?;
    announce_revoked(&state, auth.user.id);
    Ok(Json(SignedOut { sessions }))
}

/// Ends one session of the account.
#[utoipa::path(delete, path = "/api/auth/sessions/{session_id}", tag = "auth", params(("session_id" = Uuid, Path)), responses((status = 200, body = SignedOut), (status = 404)), security(("lisek_auth" = [])))]
pub async fn sign_out_session(auth: AuthUser, State(state): State<SharedState>, Path(session_id): Path<Uuid>) -> Result<Json<SignedOut>, ClientsError> {
    if !db::sign_out_session(&pool(&state)?, auth.user.id, session_id).await? {
        return Err(ClientsError(StatusCode::NOT_FOUND, "session_not_found"));
    }
    announce_revoked(&state, auth.user.id);
    Ok(Json(SignedOut { sessions: 1 }))
}

/// "Wyloguj wszystkie inne": every session except this one.
#[utoipa::path(post, path = "/api/auth/sessions/revoke-others", tag = "auth", responses((status = 200, body = SignedOut)), security(("lisek_auth" = [])))]
pub async fn sign_out_others(auth: AuthUser, State(state): State<SharedState>) -> Result<Json<SignedOut>, ClientsError> {
    let sessions = db::sign_out_others(&pool(&state)?, auth.user.id, &auth.token_hash).await?;
    announce_revoked(&state, auth.user.id);
    Ok(Json(SignedOut { sessions }))
}

/// Tells open sockets of the account to re-check their session now.
pub fn announce_revoked(state: &SharedState, user_id: Uuid) {
    let _ = state.events.send(crate::state::ServerEvent::SessionsRevoked { user_id });
}

// --- Administrator ---------------------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct AdminDevicesResponse {
    pub devices: Vec<DeviceEntry>,
    /// The latest sign-ins of the account (successful and failed).
    pub logins: Vec<LoginEntry>,
}

/// An account's devices, sessions and latest sign-ins.
#[utoipa::path(get, path = "/api/admin/users/{user_id}/devices", tag = "admin", params(("user_id" = Uuid, Path)), responses((status = 200, body = AdminDevicesResponse)), security(("lisek_auth" = [])))]
pub async fn admin_user_devices(_admin: AdminUser, State(state): State<SharedState>, Path(user_id): Path<Uuid>) -> Result<Json<AdminDevicesResponse>, ClientsError> {
    let pool = pool(&state)?;
    let filter = LoginFilter { users: vec![user_id], ..LoginFilter::default() };
    Ok(Json(AdminDevicesResponse { devices: db::list_devices(&pool, user_id).await?, logins: db::list_logins(&pool, &filter, 50, None).await? }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct BlockRequest {
    pub blocked: bool,
}

/// Blocks a device (its sessions end and it cannot sign in) or unblocks it.
#[utoipa::path(put, path = "/api/admin/devices/{device_id}/blocked", tag = "admin", params(("device_id" = Uuid, Path)), request_body = BlockRequest, responses((status = 204), (status = 404)), security(("lisek_auth" = [])))]
pub async fn admin_block_device(admin: AdminUser, State(state): State<SharedState>, Path(device_id): Path<Uuid>, Json(req): Json<BlockRequest>) -> Result<StatusCode, ClientsError> {
    let pool = pool(&state)?;
    let owner = db::device_owner(&pool, device_id).await?.ok_or(ClientsError(StatusCode::NOT_FOUND, "device_not_found"))?;
    db::set_blocked(&pool, device_id, req.blocked).await?;
    // Faza 43: in the admin panel's activity.
    crate::dashboard::audit(&state, &admin, if req.blocked { "block_device" } else { "unblock_device" }, Some(format!("device {device_id}")), serde_json::json!({"user_id": owner}), Some("ok".into()));
    if req.blocked {
        announce_revoked(&state, owner);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Ends every session of a device.
#[utoipa::path(delete, path = "/api/admin/devices/{device_id}/sessions", tag = "admin", params(("device_id" = Uuid, Path)), responses((status = 200, body = SignedOut), (status = 404)), security(("lisek_auth" = [])))]
pub async fn admin_sign_out_device(_admin: AdminUser, State(state): State<SharedState>, Path(device_id): Path<Uuid>) -> Result<Json<SignedOut>, ClientsError> {
    let pool = pool(&state)?;
    let owner = db::device_owner(&pool, device_id).await?.ok_or(ClientsError(StatusCode::NOT_FOUND, "device_not_found"))?;
    let sessions = db::sign_out_device(&pool, owner, device_id).await?.unwrap_or(0);
    announce_revoked(&state, owner);
    Ok(Json(SignedOut { sessions }))
}

/// Ends one session of any account.
#[utoipa::path(delete, path = "/api/admin/sessions/{session_id}", tag = "admin", params(("session_id" = Uuid, Path)), responses((status = 200, body = SignedOut), (status = 404)), security(("lisek_auth" = [])))]
pub async fn admin_sign_out_session(admin: AdminUser, State(state): State<SharedState>, Path(session_id): Path<Uuid>) -> Result<Json<SignedOut>, ClientsError> {
    let pool = pool(&state)?;
    let owner = db::session_owner(&pool, session_id).await?.ok_or(ClientsError(StatusCode::NOT_FOUND, "session_not_found"))?;
    db::sign_out_session(&pool, owner, session_id).await?;
    announce_revoked(&state, owner);
    // Faza 43: in the admin panel's activity.
    crate::dashboard::audit(&state, &admin, "sign_out_session", Some(format!("session {session_id}")), serde_json::json!({"user_id": owner}), Some("ok".into()));
    Ok(Json(SignedOut { sessions: 1 }))
}

/// Ends every session of an account.
#[utoipa::path(delete, path = "/api/admin/users/{user_id}/sessions", tag = "admin", params(("user_id" = Uuid, Path)), responses((status = 200, body = SignedOut)), security(("lisek_auth" = [])))]
pub async fn admin_sign_out_user(_admin: AdminUser, State(state): State<SharedState>, Path(user_id): Path<Uuid>) -> Result<Json<SignedOut>, ClientsError> {
    let sessions = db::sign_out_all(&pool(&state)?, user_id).await?;
    announce_revoked(&state, user_id);
    Ok(Json(SignedOut { sessions }))
}

// --- Sign-in log ---------------------------------------------------------------------------------

#[derive(Deserialize, utoipa::IntoParams)]
pub struct LoginQuery {
    /// RFC 3339.
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    /// Comma-separated account ids.
    pub users: Option<String>,
    /// Comma-separated `web`, `android`, `androidtv`, `desktop`, `ios`, `api`, `unknown`.
    pub apps: Option<String>,
    pub platforms: Option<String>,
    /// `success` or `failure`.
    pub result: Option<String>,
    pub limit: Option<i64>,
    /// Rows older than this id (paging).
    pub before: Option<i64>,
    /// `csv` for a file.
    pub format: Option<String>,
}

fn list(value: &Option<String>) -> impl Iterator<Item = &str> {
    value.as_deref().unwrap_or("").split(',').map(str::trim).filter(|s| !s.is_empty())
}

fn login_filter(q: &LoginQuery) -> Result<LoginFilter, ClientsError> {
    let bad = |code| ClientsError(StatusCode::BAD_REQUEST, code);
    let mut f = LoginFilter { from: q.from, to: q.to, ..LoginFilter::default() };
    for id in list(&q.users) {
        f.users.push(Uuid::parse_str(id).map_err(|_| bad("invalid_user"))?);
    }
    for app in list(&q.apps) {
        f.apps.push(App::parse(app).ok_or(bad("invalid_app"))?.as_str().to_owned());
    }
    for p in list(&q.platforms) {
        if p.len() > 16 || !p.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            return Err(bad("invalid_platform"));
        }
        f.platforms.push(p.to_owned());
    }
    f.success = match q.result.as_deref() {
        None | Some("") => None,
        Some("success") => Some(true),
        Some("failure") => Some(false),
        _ => return Err(bad("invalid_result")),
    };
    if f.users.len() + f.apps.len() + f.platforms.len() > 200 {
        return Err(bad("too_many_values"));
    }
    Ok(f)
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct LoginsResponse {
    pub logins: Vec<LoginEntry>,
    /// Per local day: successes, failures, failing addresses.
    pub days: Vec<db::LoginDay>,
}

/// The sign-in log with filters; `format=csv` downloads it.
#[utoipa::path(get, path = "/api/admin/logins", tag = "admin", params(LoginQuery), responses((status = 200, body = LoginsResponse), (status = 400)), security(("lisek_auth" = [])))]
pub async fn admin_logins(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<LoginQuery>) -> Result<Response, ClientsError> {
    let pool = pool(&state)?;
    let f = login_filter(&q)?;
    let anonymize = lisek_db::analytics::settings::get(&pool).await.map(|s| s.anonymize).unwrap_or(false);
    if q.format.as_deref() == Some("csv") {
        let rows = db::list_logins(&pool, &f, 10_000, None).await?;
        let mut out = String::from("at,username,success,reason,method,app,client,platform,app_version,device,ip\n");
        for r in rows {
            let name = if anonymize { pseudonym(r.user_id) } else { r.username.clone() };
            let cells = [
                r.at.to_rfc3339(),
                name,
                r.success.to_string(),
                r.reason.unwrap_or_default(),
                r.method,
                r.app,
                r.client,
                r.platform,
                r.app_version.unwrap_or_default(),
                r.device_name.unwrap_or_default(),
                r.ip.unwrap_or_default(),
            ];
            out.push_str(&cells.iter().map(|c| crate::analytics::csv_field(c)).collect::<Vec<_>>().join(","));
            out.push('\n');
        }
        let day = Utc::now().format("%Y-%m-%d");
        return Ok((
            [(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"lisek-logowania-{day}.csv\""))],
            out,
        )
            .into_response());
    }
    let tz = crate::analytics::timezone(&pool).await;
    let mut logins = db::list_logins(&pool, &f, q.limit.unwrap_or(100), q.before).await?;
    if anonymize {
        for l in &mut logins {
            l.username = pseudonym(l.user_id);
        }
    }
    let days = db::login_days(&pool, &f, &tz).await?;
    Ok(Json(LoginsResponse { logins, days }).into_response())
}

/// A stable pseudonym for an account in anonymised statistics.
pub(crate) fn pseudonym(user: Option<Uuid>) -> String {
    match user {
        Some(id) => format!("Użytkownik {}", &id.simple().to_string()[..6]),
        None => "Nieznane konto".to_owned(),
    }
}

// --- Settings -------------------------------------------------------------------------------------

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ClientSettingsRequest {
    pub server_name: String,
    /// `{"android": {"min": "0.3.0", "recommended": "0.5.0", "url": "https://…", "message": "…"}}`
    /// for `android`, `androidtv`, `desktop`, `ios`, `web`.
    #[schema(value_type = std::collections::HashMap<String, std::collections::HashMap<String, String>>)]
    pub client_versions: Value,
    pub discovery_enabled: bool,
    pub login_retention_days: i32,
    pub store_full_ip: bool,
    pub notify_new_device: bool,
    pub stats_hide_devices: bool,
}

#[utoipa::path(get, path = "/api/admin/clients/settings", tag = "admin", responses((status = 200, body = ClientSettings)), security(("lisek_auth" = [])))]
pub async fn get_settings(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<ClientSettings>, ClientsError> {
    Ok(Json(db::client_settings(&pool(&state)?).await?))
}

/// Validates the version policy: known applications, versions, https URLs.
fn valid_policy(value: &Value) -> Option<Value> {
    let map = value.as_object()?;
    let mut out = serde_json::Map::new();
    for (app, policy) in map {
        if !matches!(app.as_str(), "android" | "androidtv" | "desktop" | "ios" | "web") {
            return None;
        }
        let policy = policy.as_object()?;
        let mut clean = serde_json::Map::new();
        for (key, v) in policy {
            let text = v.as_str()?.trim();
            if text.is_empty() {
                continue;
            }
            let ok = match key.as_str() {
                "min" | "recommended" => identity::compare_versions(text, "0").is_some() && text.len() <= 32,
                "url" => (text.starts_with("https://") || text.starts_with("http://")) && text.len() <= 300 && !text.contains(['"', '<', '>', ' ']),
                "message" => text.chars().count() <= 300,
                _ => false,
            };
            if !ok {
                return None;
            }
            let text = if key == "message" { identity::clean(text, 300) } else { text.to_owned() };
            clean.insert(key.clone(), Value::String(text));
        }
        if !clean.is_empty() {
            out.insert(app.clone(), Value::Object(clean));
        }
    }
    Some(Value::Object(out))
}

#[utoipa::path(put, path = "/api/admin/clients/settings", tag = "admin", request_body = ClientSettingsRequest, responses((status = 200, body = ClientSettings), (status = 400)), security(("lisek_auth" = [])))]
pub async fn put_settings(_admin: AdminUser, State(state): State<SharedState>, Json(req): Json<ClientSettingsRequest>) -> Result<Json<ClientSettings>, ClientsError> {
    let pool = pool(&state)?;
    let versions = valid_policy(&req.client_versions).ok_or(ClientsError(StatusCode::BAD_REQUEST, "invalid_client_versions"))?;
    if !(7..=3650).contains(&req.login_retention_days) {
        return Err(ClientsError(StatusCode::BAD_REQUEST, "invalid_retention"));
    }
    let mut s = db::client_settings(&pool).await?;
    let discovery_changed = s.discovery_enabled != req.discovery_enabled;
    s.server_name = identity::clean(&req.server_name, 64);
    s.client_versions = versions;
    s.discovery_enabled = req.discovery_enabled;
    s.login_retention_days = req.login_retention_days;
    s.store_full_ip = req.store_full_ip;
    s.notify_new_device = req.notify_new_device;
    s.stats_hide_devices = req.stats_hide_devices;
    db::save_client_settings(&pool, &s).await?;
    if discovery_changed {
        crate::discovery::refresh(&state).await;
    }
    Ok(Json(db::client_settings(&pool).await?))
}

// --- Media tokens ---------------------------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct MediaTokenResponse {
    /// Put in `?token=` of images, audio and book files instead of the
    /// session token. Read-only, ends with the session.
    pub media_token: String,
    pub expires_in: u64,
}

/// A short-lived token for resources a browser or player fetches without
/// headers (`<img>`, `<audio>`), so the session token stays out of URLs,
/// proxy logs and history.
#[utoipa::path(post, path = "/api/auth/media-token", tag = "auth", responses((status = 200, body = MediaTokenResponse), (status = 401)), security(("lisek_auth" = [])))]
pub async fn media_token(auth: AuthUser, State(state): State<SharedState>) -> Response {
    let expires = Utc::now().timestamp() + lisek_auth::MEDIA_TOKEN_TTL.as_secs() as i64;
    let token = lisek_auth::media_token(&state.media_key, *auth.session_id.as_bytes(), expires);
    ([(header::CACHE_CONTROL, "no-store")], Json(MediaTokenResponse { media_token: token, expires_in: lisek_auth::MEDIA_TOKEN_TTL.as_secs() })).into_response()
}

/// Tells the account's open apps that a new device signed in (when the
/// setting is on and it is not the account's first device).
pub async fn new_device_signed_in(state: &SharedState, pool: &lisek_db::PgPool, user_id: Uuid, id: &Identity) {
    let notify = db::client_settings(pool).await.map(|s| s.notify_new_device).unwrap_or(false);
    if notify && db::device_count(pool, user_id).await.unwrap_or(0) > 1 {
        let _ = state.events.send(crate::state::ServerEvent::NewDevice {
            user_id,
            app: id.app.as_str().to_owned(),
            platform: id.platform.clone(),
            name: id.device_name.clone(),
        });
    }
}

/// Every API answer carries `X-Lisek-Api-Version`; an error without a body
/// (an unknown path, a rejected method, an extractor's plain-text
/// rejection) gets the uniform JSON `{error_code, message, message_pl}`,
/// so a client can tell "old server" from "wrong proxy path" (Faza 37).
pub async fn api_meta(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let api = request.uri().path().starts_with("/api/");
    let mut response = next.run(request).await;
    if !api {
        return response;
    }
    let status = response.status();
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("application/json"));
    if (status.is_client_error() || status.is_server_error()) && !is_json && !matches!(status, StatusCode::UPGRADE_REQUIRED) {
        let code = match status {
            StatusCode::NOT_FOUND => "not_found",
            StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
            StatusCode::UNAUTHORIZED => "unauthorized",
            StatusCode::FORBIDDEN => "forbidden",
            StatusCode::PAYLOAD_TOO_LARGE => "payload_too_large",
            StatusCode::UNSUPPORTED_MEDIA_TYPE => "unsupported_media_type",
            StatusCode::TOO_MANY_REQUESTS => "rate_limited",
            StatusCode::SERVICE_UNAVAILABLE => "service_unavailable",
            s if s.is_client_error() => "bad_request",
            _ => "internal_error",
        };
        let retry = response.headers().get(header::RETRY_AFTER).cloned();
        let mut replaced = crate::auth::error_body(status, code, None);
        if let Some(retry) = retry {
            replaced.headers_mut().insert(header::RETRY_AFTER, retry);
        }
        response = replaced;
    }
    response.headers_mut().insert("x-lisek-api-version", axum::http::HeaderValue::from(API_VERSION));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(versions: Value) -> ClientSettings {
        ClientSettings {
            server_id: Uuid::nil(),
            server_name: String::new(),
            client_versions: versions,
            discovery_enabled: true,
            login_retention_days: 180,
            store_full_ip: false,
            notify_new_device: true,
            stats_hide_devices: false,
        }
    }

    fn id(app: App, version: Option<&str>) -> Identity {
        Identity { app, version: version.map(str::to_owned), ..Identity::unknown() }
    }

    #[test]
    fn versions_are_judged_against_the_policy() {
        let s = settings(serde_json::json!({"android": {"min": "0.3.0", "recommended": "0.5.0", "url": "https://x/apk"}}));
        assert_eq!(verdict(&s, &id(App::Android, Some("0.2.9"))).status, "update_required");
        assert_eq!(verdict(&s, &id(App::Android, Some("0.4.0"))).status, "update_recommended");
        assert_eq!(verdict(&s, &id(App::Android, Some("0.5.0"))).status, "ok");
        assert_eq!(verdict(&s, &id(App::AndroidTv, Some("0.2.0"))).status, "update_required", "TV follows the Android policy");
        assert_eq!(verdict(&s, &id(App::Android, None)).status, "unknown", "an old app without a version is never blocked");
        assert_eq!(verdict(&s, &id(App::Desktop, Some("0.1.0"))).status, "ok", "no policy for the desktop");
        let v = verdict(&s, &id(App::Android, Some("0.1.0")));
        assert!(v.message.unwrap().contains("0.3.0"));
        assert_eq!(v.update_url.as_deref(), Some("https://x/apk"));
    }

    #[test]
    fn the_policy_is_validated() {
        assert!(valid_policy(&serde_json::json!({"android": {"min": "0.3.0"}})).is_some());
        assert!(valid_policy(&serde_json::json!({"symbian": {"min": "1"}})).is_none());
        assert!(valid_policy(&serde_json::json!({"ios": {"min": "abc"}})).is_none());
        assert!(valid_policy(&serde_json::json!({"ios": {"url": "javascript:alert(1)"}})).is_none());
        assert!(valid_policy(&serde_json::json!({"ios": {"other": "x"}})).is_none());
        let cleaned = valid_policy(&serde_json::json!({"web": {"message": "<b>Hej</b>", "min": ""}})).unwrap();
        assert_eq!(cleaned["web"]["message"], "bHej/b");
        assert!(cleaned["web"].get("min").is_none());
    }

    #[test]
    fn device_keys_reuse_one_row_per_kind_of_client() {
        let a = Identity { app: App::Web, platform: "windows".into(), browser: Some("chrome".into()), ..Identity::unknown() };
        assert_eq!(device_key(&a), device_key(&a.clone()));
        let b = Identity { browser: Some("firefox".into()), ..a.clone() };
        assert_ne!(device_key(&a), device_key(&b));
        let c = Identity { device_id: Some("dev-1".into()), ..a };
        assert_eq!(device_key(&c), "dev-1");
        assert!(device_key(&b).starts_with("auto:") && device_key(&b).len() <= 80);
    }

    #[test]
    fn stored_addresses_are_shortened() {
        let ip: IpAddr = "192.168.1.20".parse().unwrap();
        let info = device_info(&Identity::unknown(), Some(ip), false);
        assert_eq!((info.ip.as_deref(), info.ip_local), (Some("192.168.1.x"), Some(true)));
        let info = device_info(&Identity::unknown(), Some(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)), false);
        assert_eq!(info.ip, None);
    }
}
