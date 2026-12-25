//! Faza 43: the administrator's main panel ("Panel główny").
//!
//! One endpoint per tile, so a tile that fails does not take the page down.
//! Every endpoint is in the admin group (`AdminUser`); the reads are cheap:
//! - live state (sockets, resources, the error feed) comes from memory;
//! - the database answers are kept for a few seconds (`Kept`), so a panel
//!   open all day asks the database a few times a minute, not a few times a
//!   second.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::json::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use lisek_db::dashboard as db;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::AdminUser;
use crate::remote::{self, Delivery, Outcome};
use crate::state::SharedState;

// --- Errors and caching -----------------------------------------------------------------------

#[derive(Debug)]
pub struct DashboardError(pub StatusCode, pub &'static str);

fn messages(code: &str) -> (&'static str, &'static str) {
    match code {
        "server_not_ready" => ("The server is not ready yet.", "Serwer jeszcze nie jest gotowy."),
        "rate_limited" => ("Too many commands; wait a moment.", "Za dużo poleceń; odczekaj chwilę."),
        "invalid_command" => ("Unknown command or wrong parameters.", "Nieznane polecenie lub błędne parametry."),
        "invalid_target" => ("Choose one target: a session, an account or everybody.", "Wybierz jeden cel: sesję, konto albo wszystkich."),
        "message_empty" => ("The message is empty.", "Wiadomość jest pusta."),
        "session_gone" => ("This session has ended.", "Ta sesja już się zakończyła."),
        "confirm_required" => ("Confirm the action.", "Potwierdź działanie."),
        "restart_unsupported" => ("This installation cannot restart the server by itself.", "Ta instalacja nie potrafi sama zrestartować serwera."),
        "invalid_settings" => ("Invalid settings.", "Nieprawidłowe ustawienia."),
        "invalid_token" => ("That does not look like a GitHub token.", "To nie wygląda na token GitHub."),
        _ => ("The panel could not do that.", "Panel nie mógł tego zrobić."),
    }
}

impl IntoResponse for DashboardError {
    fn into_response(self) -> Response {
        let (en, pl) = messages(self.1);
        (self.0, Json(json!({"error_code": self.1, "message": en, "message_pl": pl}))).into_response()
    }
}

impl From<lisek_db::DbError> for DashboardError {
    fn from(error: lisek_db::DbError) -> Self {
        tracing::warn!(%error, "dashboard: database error");
        DashboardError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, DashboardError> {
    state.pool().ok_or(DashboardError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

/// Answers kept a few seconds, by name, shared by every administrator.
static KEPT: LazyLock<Mutex<HashMap<&'static str, (Instant, Value)>>> = LazyLock::new(Default::default);

async fn kept<F, Fut>(name: &'static str, ttl: Duration, build: F) -> Result<Value, DashboardError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Value, DashboardError>>,
{
    if let Ok(k) = KEPT.lock()
        && let Some((at, value)) = k.get(name)
        && at.elapsed() < ttl
    {
        return Ok(value.clone());
    }
    let value = build().await?;
    if let Ok(mut k) = KEPT.lock() {
        k.insert(name, (Instant::now(), value.clone()));
    }
    Ok(value)
}

fn forget(name: &'static str) {
    if let Ok(mut k) = KEPT.lock() {
        k.remove(name);
    }
}

/// The audit log, never in the way of the answer.
pub fn audit(state: &SharedState, admin: &AdminUser, action: &'static str, target: Option<String>, detail: Value, outcome: Option<String>) {
    let Some(pool) = state.pool() else { return };
    let (id, name) = (admin.0.user.id, admin.0.user.username.clone());
    tokio::spawn(async move {
        if let Err(error) = db::audit(&pool, id, &name, action, target.as_deref(), &detail, outcome.as_deref()).await {
            tracing::warn!(%error, action, "writing the audit log failed");
        }
    });
}

/// The statistics' "anonymise users" setting, kept 30 s (asked by every tile refresh).
async fn anonymize_on(pool: &lisek_db::PgPool) -> bool {
    kept("anonymize", Duration::from_secs(30), || async {
        Ok(json!(lisek_db::analytics::settings::get(pool).await.map(|s| s.anonymize).unwrap_or(false)))
    })
    .await
    .ok()
    .and_then(|v| v.as_bool())
    .unwrap_or(false)
}

// --- Who is online ------------------------------------------------------------------------------

/// A session for the panel: the database row, the socket and what it can do.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SessionCard {
    #[serde(flatten)]
    pub row: db::SessionRow,
    /// A heartbeat, an open socket or a request in the last 2 minutes.
    pub online: bool,
    /// The app keeps a socket open now (commands can reach it).
    pub connected: bool,
    /// Commands this app carries out (empty: older app, or not connected).
    pub commands: Vec<String>,
    /// `203.0.113.x`, or nothing for a local address (`ip_local`).
    pub ip_short: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SessionsResponse {
    pub sessions: Vec<SessionCard>,
    pub online: usize,
    pub watching: usize,
    pub transcoding: usize,
    pub anonymized: bool,
    pub protocol: u32,
}

/// An address without its last part (IPv4) or its last 5 groups (IPv6).
pub fn short_ip(ip: &str) -> String {
    if let Ok(addr) = ip.parse::<std::net::IpAddr>() {
        return match addr {
            std::net::IpAddr::V4(v4) => {
                let o = v4.octets();
                format!("{}.{}.{}.x", o[0], o[1], o[2])
            }
            std::net::IpAddr::V6(v6) => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}::x", s[0], s[1], s[2])
            }
        };
    }
    ip.chars().take(12).collect()
}

pub fn cards(rows: Vec<db::SessionRow>, connected: &[remote::Connected], now: DateTime<Utc>) -> SessionsResponse {
    let by_session: HashMap<Uuid, &remote::Connected> = connected.iter().map(|c| (c.session_id, c)).collect();
    let recent = now - chrono::Duration::minutes(2);
    let sessions: Vec<SessionCard> = rows
        .into_iter()
        .map(|row| {
            let socket = by_session.get(&row.session_id);
            let online = socket.is_some() || row.last_seen_at > recent || row.heartbeat_at.is_some_and(|h| h > recent);
            let ip_short = match (row.ip.as_deref(), row.ip_local) {
                (Some(_), Some(true)) | (None, _) => None,
                (Some(ip), _) => Some(short_ip(ip)),
            };
            SessionCard { commands: socket.map(|s| s.commands.clone()).unwrap_or_default(), connected: socket.is_some(), online, ip_short, row }
        })
        .collect();
    let video = |k: Option<&str>| matches!(k, Some("movie" | "episode" | "concert" | "tv" | "iptv"));
    SessionsResponse {
        online: sessions.iter().filter(|s| s.online).count(),
        watching: sessions.iter().filter(|s| s.online && video(s.row.kind.as_deref()) && s.row.paused != Some(true)).count(),
        transcoding: sessions.iter().filter(|s| s.online && s.row.play_method.as_deref() == Some("transcode")).count(),
        sessions,
        anonymized: false,
        protocol: remote::PROTOCOL,
    }
}

#[utoipa::path(get, path = "/api/admin/dashboard/sessions", tag = "admin", responses((status = 200, body = SessionsResponse)), security(("lisek_auth" = [])))]
pub async fn sessions(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Value>, DashboardError> {
    let pool = pool(&state)?;
    let rows = kept("sessions", Duration::from_secs(3), || async {
        Ok(serde_json::to_value(db::sessions(&pool).await?).unwrap_or_default())
    })
    .await?;
    let rows: Vec<db::SessionRow> = serde_json::from_value(rows).unwrap_or_default();
    let mut response = serde_json::to_value(cards(rows, &state.remote.connected(), Utc::now())).unwrap_or_default();
    if anonymize_on(&pool).await {
        crate::analytics::anonymize(&mut response);
        crate::analytics::hide_device_names(&mut response);
        response["anonymized"] = true.into();
    }
    Ok(Json(response))
}

// --- Remote commands ----------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct CommandRequest {
    /// pause, resume, stop, seek, goto_home, message, reload.
    pub command: String,
    /// One target: a session, every session of an account, or everybody online.
    pub session_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub all: bool,
    /// `seek`: seconds forward (negative: back), up to an hour.
    pub seconds: Option<f64>,
    /// `message`: title (80), text (500), `info` or `warning`, seconds on
    /// screen (0: until closed), and whether to pause a video meanwhile.
    pub title: Option<String>,
    pub text: Option<String>,
    pub level: Option<String>,
    pub duration_seconds: Option<u32>,
    #[serde(default)]
    pub pause_video: bool,
    /// `goto_home` / `stop`: a short note shown to the user.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CommandResponse {
    pub id: Uuid,
    pub deliveries: Vec<Delivery>,
}

/// The frame for the apps, checked and cleaned; `None`: not valid.
pub fn command_frame(req: &CommandRequest) -> Result<Value, &'static str> {
    if !remote::COMMANDS.contains(&req.command.as_str()) {
        return Err("invalid_command");
    }
    let targets = usize::from(req.session_id.is_some()) + usize::from(req.user_id.is_some()) + usize::from(req.all);
    if targets != 1 {
        return Err("invalid_target");
    }
    // Only a message goes to many sessions at once.
    if req.session_id.is_none() && req.command != "message" {
        return Err("invalid_target");
    }
    let mut frame = json!({"command": req.command});
    match req.command.as_str() {
        "seek" => {
            let s = req.seconds.filter(|s| s.is_finite() && s.abs() <= 3600.0 && *s != 0.0).ok_or("invalid_command")?;
            frame["seconds"] = json!(s.round());
        }
        "message" => {
            let text = remote::clean_text(req.text.as_deref().unwrap_or_default(), remote::TEXT_MAX);
            if text.is_empty() {
                return Err("message_empty");
            }
            let title = remote::clean_text(req.title.as_deref().unwrap_or_default(), remote::TITLE_MAX);
            let level = match req.level.as_deref().unwrap_or("info") {
                l @ ("info" | "warning") => l,
                _ => return Err("invalid_command"),
            };
            let duration = req.duration_seconds.unwrap_or(10);
            if duration > 300 {
                return Err("invalid_command");
            }
            frame["title"] = json!(title);
            frame["text"] = json!(text);
            frame["level"] = json!(level);
            frame["duration_seconds"] = json!(duration);
            frame["pause_video"] = json!(req.pause_video);
        }
        "goto_home" | "stop" => {
            let note = remote::clean_text(req.note.as_deref().unwrap_or_default(), remote::NOTE_MAX);
            if !note.is_empty() {
                frame["note"] = json!(note);
            }
        }
        _ => {}
    }
    Ok(frame)
}

/// A short summary for the audit log: `ok:2 timeout:1`.
pub fn summarize(deliveries: &[Delivery]) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for d in deliveries {
        let name = serde_json::to_value(d.outcome).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        match counts.iter_mut().find(|(n, _)| *n == name) {
            Some((_, c)) => *c += 1,
            None => counts.push((name, 1)),
        }
    }
    if counts.is_empty() {
        return "nobody".into();
    }
    counts.iter().map(|(n, c)| format!("{n}:{c}")).collect::<Vec<_>>().join(" ")
}

#[utoipa::path(post, path = "/api/admin/dashboard/command", tag = "admin", request_body = CommandRequest, responses((status = 200, body = CommandResponse), (status = 400), (status = 404), (status = 429)), security(("lisek_auth" = [])))]
pub async fn command(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<CommandRequest>) -> Result<Json<CommandResponse>, DashboardError> {
    let pool = pool(&state)?;
    let frame = command_frame(&req).map_err(|code| DashboardError(StatusCode::BAD_REQUEST, code))?;
    if !state.remote.allow(admin.0.user.id) {
        return Err(DashboardError(StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
    }
    let (targets, target_text) = if let Some(session) = req.session_id {
        if db::session_owner(&pool, session).await?.is_none() {
            return Err(DashboardError(StatusCode::NOT_FOUND, "session_gone"));
        }
        (vec![session], format!("session {session}"))
    } else if let Some(user) = req.user_id {
        (state.remote.sessions_of(Some(user)), format!("user {user}"))
    } else {
        (state.remote.sessions_of(None), "all online".to_owned())
    };
    let id = Uuid::new_v4();
    let sends = targets.iter().map(|s| state.remote.send(*s, id, &frame, remote::ACK_TIMEOUT));
    let deliveries: Vec<Delivery> = futures_util::future::join_all(sends).await;
    let mut detail = frame.clone();
    detail["targets"] = json!(deliveries.len());
    detail["id"] = json!(id);
    let action = match req.command.as_str() {
        "pause" => "remote_pause",
        "resume" => "remote_resume",
        "stop" => "remote_stop",
        "seek" => "remote_seek",
        "goto_home" => "remote_goto_home",
        "message" => "remote_message",
        _ => "remote_reload",
    };
    audit(&state, &admin, action, Some(target_text), detail, Some(summarize(&deliveries)));
    if deliveries.iter().any(|d| d.outcome == Outcome::Ok) {
        forget("sessions");
    }
    Ok(Json(CommandResponse { id, deliveries }))
}

// --- Server, version, updates --------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub commit: Option<String>,
    pub build_date: Option<String>,
    pub api_version: u32,
    pub uptime_seconds: u64,
    pub started_at: DateTime<Utc>,
    pub os: String,
    pub arch: String,
    pub ffmpeg: Option<String>,
    pub postgres: Option<String>,
    pub timezone: String,
    pub bind_address: String,
    pub installation: crate::install::Installation,
    /// Faza 45: commit, branch, date, "modified locally", repository.
    pub build: crate::install::Build,
    pub update_settings: db::UpdateSettings,
    /// The last update check (never asks GitHub by itself).
    pub update: Option<crate::updates::UpdateStatus>,
}

static FFMPEG_VERSION: tokio::sync::OnceCell<Option<String>> = tokio::sync::OnceCell::const_new();

async fn ffmpeg_version() -> Option<String> {
    FFMPEG_VERSION
        .get_or_init(|| async {
            if let Some(report) = lisek_playback::hardware::last_report()
                && let Some(v) = report.ffmpeg.version
            {
                return Some(v);
            }
            let program = std::env::var("LISEK_FFMPEG").ok().filter(|p| !p.is_empty()).unwrap_or_else(|| "ffmpeg".into());
            let run = tokio::process::Command::new(program).arg("-version").kill_on_drop(true).output();
            let out = tokio::time::timeout(Duration::from_secs(3), run).await.ok()?.ok()?;
            let first = String::from_utf8_lossy(&out.stdout).lines().next()?.to_owned();
            // "ffmpeg version 7.1.1-Jellyfin Copyright ..." -> "7.1.1-Jellyfin"
            first.split_whitespace().nth(2).map(str::to_owned)
        })
        .await
        .clone()
}

#[utoipa::path(get, path = "/api/admin/dashboard/server", tag = "admin", responses((status = 200, body = ServerInfo)), security(("lisek_auth" = [])))]
pub async fn server(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<ServerInfo>, DashboardError> {
    let pool = pool(&state)?;
    let postgres = kept("postgres", Duration::from_secs(3600), || async { Ok(json!(db::postgres_version(&pool).await.ok())) }).await?;
    let name = lisek_db::devices::client_settings(&pool).await.map(|s| s.server_name).unwrap_or_default();
    let uptime = crate::metrics::uptime().as_secs();
    let machine = crate::sysmon::snapshot_machine();
    Ok(Json(ServerInfo {
        name,
        version: crate::install::VERSION.into(),
        commit: Some(crate::install::COMMIT.to_owned()).filter(|c| !c.is_empty()),
        build_date: Some(crate::install::BUILD_DATE.to_owned()).filter(|c| !c.is_empty()),
        api_version: crate::clients::API_VERSION,
        uptime_seconds: uptime,
        started_at: Utc::now() - chrono::Duration::seconds(uptime as i64),
        os: machine.os,
        arch: machine.arch,
        ffmpeg: ffmpeg_version().await,
        postgres: postgres.as_str().map(str::to_owned),
        timezone: crate::analytics::timezone(&pool).await,
        bind_address: std::env::var("LISEK_BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into()),
        installation: crate::install::detect(&crate::install::Probe::here()),
        build: crate::install::build(),
        update_settings: db::update_settings(&pool).await?,
        update: crate::updates::kept(),
    }))
}

/// Faza 45: always asks GitHub (the kept answer only within 10 s of the last
/// press); three outcomes, never "up to date" without a verdict.
#[utoipa::path(post, path = "/api/admin/dashboard/updates/check", tag = "admin", responses((status = 200, body = crate::updates::UpdateStatus)), security(("lisek_auth" = [])))]
pub async fn check_updates(admin: AdminUser, State(state): State<SharedState>) -> Result<Json<crate::updates::UpdateStatus>, DashboardError> {
    let pool = pool(&state)?;
    let cfg = crate::updates::config(&state, &pool).await?;
    let status = crate::updates::check(&cfg, crate::updates::Trigger::Manual).await;
    if !status.details.throttled {
        let outcome = match status.state {
            crate::updates::CheckState::Unknown => format!("unknown {}", status.reason.as_deref().unwrap_or("?")),
            crate::updates::CheckState::UpdateAvailable => match (status.behind_by, &status.latest) {
                (Some(n), _) => format!("available behind_by={n}"),
                (None, Some(l)) => format!("available {}", l.tag),
                _ => "available".into(),
            },
            crate::updates::CheckState::UpToDate => "up_to_date".into(),
        };
        let mode = if cfg.mode == crate::updates::Mode::Commits { "commits" } else { "releases" };
        audit(&state, &admin, "update_check", None, json!({"mode": mode, "branch": cfg.branch, "channel": cfg.channel}), Some(outcome));
    }
    Ok(Json(status))
}

/// The settings as the panel sends them: the token only when it changes.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct UpdateSettingsBody {
    pub check: bool,
    pub channel: String,
    #[serde(default = "auto_source")]
    pub source: String,
    #[serde(default)]
    pub branch: Option<String>,
    /// Absent: keep the saved token; "": remove it; text: the new token.
    #[serde(default)]
    pub token: Option<String>,
}

fn auto_source() -> String {
    "auto".into()
}

/// A GitHub token's shape: letters, digits, `_` (classic `ghp_…`, fine-grained `github_pat_…`).
fn valid_token(token: &str) -> bool {
    (20..=255).contains(&token.len()) && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[utoipa::path(put, path = "/api/admin/dashboard/updates/settings", tag = "admin", request_body = UpdateSettingsBody, responses((status = 200, body = db::UpdateSettings), (status = 400)), security(("lisek_auth" = [])))]
pub async fn update_settings(admin: AdminUser, State(state): State<SharedState>, Json(body): Json<UpdateSettingsBody>) -> Result<Json<db::UpdateSettings>, DashboardError> {
    let branch = body.branch.as_deref().map(str::trim).filter(|b| !b.is_empty()).map(str::to_owned);
    if !matches!(body.channel.as_str(), "stable" | "beta")
        || !matches!(body.source.as_str(), "auto" | "releases" | "commits")
        || branch.as_deref().is_some_and(|b| !crate::updates::valid_branch(b))
    {
        return Err(DashboardError(StatusCode::BAD_REQUEST, "invalid_settings"));
    }
    let token = body.token.as_deref().map(str::trim);
    if token.is_some_and(|t| !t.is_empty() && !valid_token(t)) {
        return Err(DashboardError(StatusCode::BAD_REQUEST, "invalid_token"));
    }
    let sealed = token.map(|t| (!t.is_empty()).then(|| state.secrets.seal(t, crate::updates::TOKEN_CONTEXT)));
    let pool = pool(&state)?;
    let settings = db::UpdateSettings { check: body.check, channel: body.channel, source: body.source, branch, has_token: false };
    db::save_update_settings(&pool, &settings, sealed.as_ref().map(|s| s.as_deref())).await?;
    let saved = db::update_settings(&pool).await?;
    // Never the token: only whether it changed.
    let token_change = match token {
        None => "kept",
        Some("") => "removed",
        Some(_) => "set",
    };
    audit(&state, &admin, "update_settings", None, json!({"check": saved.check, "channel": saved.channel, "source": saved.source, "branch": saved.branch, "token": token_change}), None);
    Ok(Json(saved))
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct Confirm {
    /// Must be `restart`.
    pub confirm: String,
}

/// Ends the process so its supervisor starts it again (systemd
/// `Restart=on-failure`, Docker Compose `restart: unless-stopped`). Refused
/// when nothing would bring the server back.
#[utoipa::path(post, path = "/api/admin/dashboard/restart", tag = "admin", request_body = Confirm, responses((status = 202), (status = 400), (status = 409)), security(("lisek_auth" = [])))]
pub async fn restart(admin: AdminUser, State(state): State<SharedState>, Json(body): Json<Confirm>) -> Result<StatusCode, DashboardError> {
    if body.confirm != "restart" {
        return Err(DashboardError(StatusCode::BAD_REQUEST, "confirm_required"));
    }
    let installation = crate::install::detect(&crate::install::Probe::here());
    if !installation.can_restart {
        return Err(DashboardError(StatusCode::CONFLICT, "restart_unsupported"));
    }
    if let Some(pool) = state.pool() {
        let _ = db::audit(&pool, admin.0.user.id, &admin.0.user.username, "restart", None, &json!({"kind": installation.kind}), Some("requested")).await;
    }
    tracing::warn!(admin = %admin.0.user.username, "restart requested from the admin panel");
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        // A non-zero code: systemd's on-failure policy restarts it.
        std::process::exit(75);
    });
    Ok(StatusCode::ACCEPTED)
}

/// Runs the background metadata refresh now (instead of at its next turn).
#[utoipa::path(post, path = "/api/admin/dashboard/refresh-metadata", tag = "admin", responses((status = 202)), security(("lisek_auth" = [])))]
pub async fn refresh_metadata(admin: AdminUser, State(state): State<SharedState>) -> Result<StatusCode, DashboardError> {
    pool(&state)?;
    let started = crate::background_refresh::start_now(state.clone());
    audit(&state, &admin, "refresh_metadata", None, json!({}), Some(if started { "started" } else { "already_running" }.into()));
    Ok(StatusCode::ACCEPTED)
}

// --- Resources and storage ----------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct Since {
    /// Only samples after this time (the panel asks for the new ones).
    pub since: Option<DateTime<Utc>>,
}

#[utoipa::path(get, path = "/api/admin/dashboard/resources", tag = "admin", params(Since), responses((status = 200, body = crate::sysmon::Resources)), security(("lisek_auth" = [])))]
pub async fn resources(_admin: AdminUser, Query(q): Query<Since>) -> Json<crate::sysmon::Resources> {
    Json(crate::sysmon::snapshot(q.since))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct DiskInfo {
    pub mount_point: String,
    pub file_system: String,
    pub kind: String,
    pub removable: bool,
    pub total: u64,
    pub available: u64,
    /// What of Lisek lives there: libraries and the server's own folders.
    pub uses: Vec<DiskUse>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct DiskUse {
    /// library, config, images, trickplay, transcodes, metadata, logs.
    pub kind: String,
    pub name: String,
    pub path: String,
    /// The folder answers (a library on an unmounted disk does not).
    pub reachable: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StorageResponse {
    pub disks: Vec<DiskInfo>,
    /// Folders on no listed disk.
    pub elsewhere: Vec<DiskUse>,
    pub libraries: Vec<db::LibrarySize>,
    /// Seen from inside a container: mounts are the container's.
    pub in_container: bool,
}

/// The disk holding `path`: the longest mount point it starts with.
pub fn disk_for<'a>(path: &str, mounts: &'a [String]) -> Option<&'a String> {
    let normal = |p: &str| p.replace('\\', "/").to_lowercase();
    let target = normal(path);
    mounts
        .iter()
        .filter(|m| {
            let m = normal(m);
            let m = m.trim_end_matches('/');
            if m.is_empty() { target.starts_with('/') } else { target == m || target.starts_with(&format!("{m}/")) }
        })
        .max_by_key(|m| m.len())
}

pub(crate) async fn reachable(path: String) -> bool {
    let check = tokio::task::spawn_blocking(move || std::fs::read_dir(&path).is_ok());
    // A dead network share can hang: 2 s is "unreachable".
    matches!(tokio::time::timeout(Duration::from_secs(2), check).await, Ok(Ok(true)))
}

#[utoipa::path(get, path = "/api/admin/dashboard/storage", tag = "admin", responses((status = 200, body = StorageResponse)), security(("lisek_auth" = [])))]
pub async fn storage(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Value>, DashboardError> {
    Ok(Json(disks(&pool(&state)?).await?))
}

/// A [`StorageResponse`], at most 30 seconds old.
pub(crate) async fn disks(pool: &lisek_db::PgPool) -> Result<Value, DashboardError> {
    kept("storage", Duration::from_secs(30), || async {
        let libraries = db::library_sizes(pool).await?;
        let config = crate::state::config_dir();
        let mut uses: Vec<DiskUse> = Vec::new();
        for (kind, sub) in [("config", ""), ("metadata", "metadata"), ("images", "cache/images"), ("trickplay", "trickplay"), ("transcodes", "transcodes")] {
            let path = if sub.is_empty() { config.clone() } else { config.join(sub) };
            uses.push(DiskUse { kind: kind.into(), name: kind.into(), path: path.display().to_string(), reachable: true });
        }
        uses.push(DiskUse { kind: "logs".into(), name: "logs".into(), path: crate::logging::logs_dir().display().to_string(), reachable: true });
        for l in &libraries {
            for root in &l.root_paths {
                uses.push(DiskUse { kind: "library".into(), name: l.name.clone(), path: root.clone(), reachable: true });
            }
        }
        let checks = uses.iter().map(|u| reachable(u.path.clone()));
        let answers = futures_util::future::join_all(checks).await;
        for (u, ok) in uses.iter_mut().zip(answers) {
            // The server's folders are made when first needed: only libraries must exist.
            u.reachable = ok || u.kind != "library";
        }
        let disks = tokio::task::spawn_blocking(|| {
            sysinfo::Disks::new_with_refreshed_list()
                .map(|d| {
                    d.iter()
                        .map(|disk| (disk.mount_point().display().to_string(), disk.file_system().to_string_lossy().into_owned(), format!("{:?}", disk.kind()), disk.is_removable(), disk.total_space(), disk.available_space()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
        .await
        .unwrap_or_default();
        // Pseudo file systems are not disks.
        let disks: Vec<_> = disks.into_iter().filter(|d| d.4 > 0 && !matches!(d.1.as_str(), "tmpfs" | "devtmpfs" | "overlay" | "squashfs" | "proc" | "sysfs")).collect();
        let mounts: Vec<String> = disks.iter().map(|d| d.0.clone()).collect();
        let mut out: Vec<DiskInfo> = disks
            .into_iter()
            .map(|(mount_point, file_system, kind, removable, total, available)| DiskInfo {
                kind: match kind.as_str() {
                    "SSD" => "ssd".into(),
                    "HDD" => "hdd".into(),
                    _ => "unknown".into(),
                },
                mount_point,
                file_system,
                removable,
                total,
                available,
                uses: Vec::new(),
            })
            .collect();
        let mut elsewhere = Vec::new();
        for u in uses {
            match disk_for(&u.path, &mounts).and_then(|m| out.iter_mut().find(|d| &d.mount_point == m)) {
                Some(disk) => disk.uses.push(u),
                None => elsewhere.push(u),
            }
        }
        let in_container = crate::install::detect(&crate::install::Probe::here()).in_container;
        Ok(serde_json::to_value(StorageResponse { disks: out, elsewhere, libraries, in_container }).unwrap_or_default())
    })
    .await
}

// --- Errors and alerts --------------------------------------------------------------------------

/// A notification target that rests after a series of failures.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PausedTarget {
    pub name: String,
    pub since: DateTime<Utc>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ErrorsResponse {
    pub groups: Vec<crate::error_feed::Group>,
    pub summary: crate::error_feed::Summary,
    pub alerts: db::DbAlerts,
    /// Library folders that do not answer.
    pub unreachable_folders: Vec<String>,
    /// Notification targets paused after too many failures (Faza 52).
    pub paused_targets: Vec<PausedTarget>,
    /// Errors after the administrator last marked them read.
    pub new_errors: usize,
}

fn seen_at(settings: &Value) -> Option<DateTime<Utc>> {
    settings.get("errors_seen_at").and_then(Value::as_str).and_then(|s| s.parse().ok())
}

#[utoipa::path(get, path = "/api/admin/dashboard/errors", tag = "admin", responses((status = 200, body = ErrorsResponse)), security(("lisek_auth" = [])))]
pub async fn errors(admin: AdminUser, State(state): State<SharedState>) -> Result<Json<ErrorsResponse>, DashboardError> {
    let pool = pool(&state)?;
    let alerts = kept("alerts", Duration::from_secs(30), || async { Ok(serde_json::to_value(db::alerts(&pool).await?).unwrap_or_default()) }).await?;
    let storage = kept("storage", Duration::from_secs(30), || async { Ok(Value::Null) }).await.unwrap_or_default();
    let unreachable_folders: Vec<String> = storage
        .get("disks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(std::iter::once(&storage["elsewhere"]))
        .flat_map(|d| d.get("uses").or(Some(d)).and_then(Value::as_array).cloned().unwrap_or_default())
        .filter(|u| u["kind"] == "library" && u["reachable"] == false)
        .filter_map(|u| u["path"].as_str().map(str::to_owned))
        .collect();
    let paused_targets = lisek_db::notify::paused(&pool).await?.into_iter().map(|(name, since, error)| PausedTarget { name, since, error }).collect();
    let settings = db::settings(&pool, admin.0.user.id).await?.unwrap_or_default();
    let seen = seen_at(&settings);
    let groups = crate::error_feed::groups();
    let new_errors = groups.iter().filter(|g| g.level == "error" && !g.noise && seen.is_none_or(|s| g.last_at > s)).count();
    Ok(Json(ErrorsResponse {
        groups,
        summary: crate::error_feed::summary(Utc::now()),
        alerts: serde_json::from_value(alerts).unwrap_or_default(),
        unreachable_folders,
        paused_targets,
        new_errors,
    }))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ErrorBadge {
    pub new_errors: usize,
    pub errors_24h: usize,
}

/// For the tab's badge: memory and one settings row.
#[utoipa::path(get, path = "/api/admin/dashboard/errors/badge", tag = "admin", responses((status = 200, body = ErrorBadge)), security(("lisek_auth" = [])))]
pub async fn errors_badge(admin: AdminUser, State(state): State<SharedState>) -> Result<Json<ErrorBadge>, DashboardError> {
    let settings = db::settings(&pool(&state)?, admin.0.user.id).await?.unwrap_or_default();
    let seen = seen_at(&settings);
    let new_errors = crate::error_feed::groups().iter().filter(|g| g.level == "error" && !g.noise && seen.is_none_or(|s| g.last_at > s)).count();
    Ok(Json(ErrorBadge { new_errors, errors_24h: crate::error_feed::summary(Utc::now()).errors_24h }))
}

// --- Activity and the other tiles ---------------------------------------------------------------

#[utoipa::path(get, path = "/api/admin/dashboard/activity", tag = "admin", responses((status = 200, body = Vec<db::ActivityRow>)), security(("lisek_auth" = [])))]
pub async fn activity(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Value>, DashboardError> {
    let pool = pool(&state)?;
    let mut value = kept("activity", Duration::from_secs(10), || async { Ok(serde_json::to_value(db::activity(&pool, 60).await?).unwrap_or_default()) }).await?;
    if anonymize_on(&pool).await {
        // Rows name accounts by `name`: give them the `username` the anonymiser knows.
        if let Some(rows) = value.as_array_mut() {
            for row in rows {
                if let Some(id) = row["user_id"].as_str().and_then(|s| Uuid::parse_str(s).ok()) {
                    row["name"] = json!(crate::analytics::pseudonym(id));
                    row["avatar_version"] = Value::Null;
                }
            }
        }
    }
    Ok(Json(value))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Overview {
    pub recently_added: db::RecentlyAdded,
    pub stats: db::QuickStats,
    pub tv: Vec<db::ChannelViewers>,
    pub games: db::GamesNow,
    pub tasks: Tasks,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Tasks {
    /// Scans queued or running.
    #[schema(value_type = Object)]
    pub scans: Value,
    /// Thumbnail generation (Faza 5).
    pub trickplay_running: bool,
    pub trickplay_done: u64,
    pub trickplay_total: u64,
    pub metadata_refresh_running: bool,
    pub metadata_refresh_next: Option<DateTime<Utc>>,
}

#[utoipa::path(get, path = "/api/admin/dashboard/overview", tag = "admin", responses((status = 200, body = Overview)), security(("lisek_auth" = [])))]
pub async fn overview(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Value>, DashboardError> {
    let pool = pool(&state)?;
    let mut value = kept("overview", Duration::from_secs(15), || async {
        let tz = crate::analytics::timezone(&pool).await;
        let (recently_added, stats, tv, games) =
            tokio::try_join!(db::recently_added(&pool), db::quick_stats(&pool, &tz), db::tv_now(&pool), db::games_now(&pool, &tz))?;
        let scans: Vec<lisek_db::scan_jobs::ScanJob> =
            lisek_db::scan_jobs::list_recent(&pool, 20).await?.into_iter().filter(|j| matches!(j.status.as_str(), "queued" | "running")).collect();
        let scans = serde_json::to_value(scans).unwrap_or_default();
        let counts = lisek_db::trickplay::trickplay_stats(&pool).await?;
        let running = state.trickplay_progress.lock().map(|p| p.is_working()).unwrap_or(false);
        let (done, total) = (counts.ready.max(0) as u64, counts.total().max(0) as u64);
        let (refreshing, next) = crate::background_refresh::status();
        Ok(serde_json::to_value(Overview {
            recently_added,
            stats,
            tv,
            games,
            tasks: Tasks { scans, trickplay_running: running, trickplay_done: done, trickplay_total: total, metadata_refresh_running: refreshing, metadata_refresh_next: next },
        })
        .unwrap_or_default())
    })
    .await?;
    if anonymize_on(&pool).await {
        crate::analytics::anonymize(&mut value);
    }
    Ok(Json(value))
}

// --- The panel's own settings ----------------------------------------------------------------------

/// Keeps known keys with sane values; anything else is dropped.
pub fn clean_settings(input: &Value) -> Value {
    let mut out = serde_json::Map::new();
    let strings = |v: &Value, max: usize| -> Value {
        Value::Array(v.as_array().into_iter().flatten().filter_map(Value::as_str).take(max).map(|s| Value::String(s.chars().take(64).collect())).collect())
    };
    for key in ["collapsed", "hidden_tiles", "order"] {
        if let Some(v) = input.get(key) {
            out.insert(key.into(), strings(v, 40));
        }
    }
    if let Some(v) = input.get("hidden_errors") {
        out.insert("hidden_errors".into(), strings(v, 500));
    }
    if let Some(n) = input.get("refresh_seconds").and_then(Value::as_u64) {
        out.insert("refresh_seconds".into(), json!(n.clamp(2, 60)));
    }
    for key in ["disk_warn", "disk_critical"] {
        if let Some(n) = input.get(key).and_then(Value::as_u64) {
            out.insert(key.into(), json!(n.clamp(50, 99)));
        }
    }
    for key in ["show_noise", "kiosk"] {
        if let Some(b) = input.get(key).and_then(Value::as_bool) {
            out.insert(key.into(), json!(b));
        }
    }
    if let Some(at) = input.get("errors_seen_at").and_then(Value::as_str).and_then(|s| s.parse::<DateTime<Utc>>().ok()) {
        out.insert("errors_seen_at".into(), json!(at));
    }
    Value::Object(out)
}

#[utoipa::path(get, path = "/api/admin/dashboard/settings", tag = "admin", responses((status = 200, body = Object)), security(("lisek_auth" = [])))]
pub async fn get_settings(admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Value>, DashboardError> {
    Ok(Json(db::settings(&pool(&state)?, admin.0.user.id).await?.unwrap_or_else(|| json!({}))))
}

#[utoipa::path(put, path = "/api/admin/dashboard/settings", tag = "admin", request_body = Object, responses((status = 200, body = Object)), security(("lisek_auth" = [])))]
pub async fn put_settings(admin: AdminUser, State(state): State<SharedState>, Json(body): Json<Value>) -> Result<Json<Value>, DashboardError> {
    if !body.is_object() {
        return Err(DashboardError(StatusCode::BAD_REQUEST, "invalid_settings"));
    }
    let clean = clean_settings(&body);
    db::save_settings(&pool(&state)?, admin.0.user.id, &clean).await?;
    Ok(Json(clean))
}

#[utoipa::path(get, path = "/api/admin/dashboard/audit", tag = "admin", responses((status = 200, body = Vec<db::AuditEntry>)), security(("lisek_auth" = [])))]
pub async fn audit_log(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<db::AuditEntry>>, DashboardError> {
    Ok(Json(db::audit_recent(&pool(&state)?, 100).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(command: &str) -> CommandRequest {
        CommandRequest {
            command: command.into(),
            session_id: Some(Uuid::new_v4()),
            user_id: None,
            all: false,
            seconds: None,
            title: None,
            text: None,
            level: None,
            duration_seconds: None,
            pause_video: false,
            note: None,
        }
    }

    #[test]
    fn commands_are_checked_and_cleaned() {
        assert_eq!(command_frame(&request("pause")).unwrap(), json!({"command": "pause"}));
        assert_eq!(command_frame(&request("fly")), Err("invalid_command"));
        assert_eq!(command_frame(&CommandRequest { all: true, ..request("pause") }), Err("invalid_target"), "two targets");
        assert_eq!(command_frame(&CommandRequest { session_id: None, all: true, ..request("pause") }), Err("invalid_target"), "pause only to one session");
        assert_eq!(command_frame(&CommandRequest { session_id: None, ..request("message") }), Err("invalid_target"), "no target");
        assert_eq!(command_frame(&request("seek")), Err("invalid_command"));
        assert_eq!(command_frame(&CommandRequest { seconds: Some(7200.0), ..request("seek") }), Err("invalid_command"));
        assert_eq!(command_frame(&CommandRequest { seconds: Some(-30.4), ..request("seek") }).unwrap()["seconds"], json!(-30.0));
        assert_eq!(command_frame(&request("message")), Err("message_empty"));
        let m = command_frame(&CommandRequest {
            session_id: None,
            all: true,
            title: Some("<b>Restart</b>".into()),
            text: Some(format!("{}<script>", "a".repeat(600))),
            level: Some("warning".into()),
            duration_seconds: Some(0),
            ..request("message")
        })
        .unwrap();
        assert_eq!(m["title"], "bRestart/b");
        assert_eq!(m["text"].as_str().unwrap().chars().count(), remote::TEXT_MAX);
        assert!(!m["text"].as_str().unwrap().contains('<'));
        assert_eq!((m["level"].as_str(), m["duration_seconds"].as_u64()), (Some("warning"), Some(0)));
        assert_eq!(command_frame(&CommandRequest { text: Some("x".into()), level: Some("alarm".into()), ..request("message") }), Err("invalid_command"));
        assert_eq!(command_frame(&CommandRequest { text: Some("x".into()), duration_seconds: Some(301), ..request("message") }), Err("invalid_command"));
        let home = command_frame(&CommandRequest { note: Some("  Koniec\u{0}  ".into()), ..request("goto_home") }).unwrap();
        assert_eq!(home["note"], "Koniec");
    }

    #[test]
    fn cards_merge_the_socket_and_count() {
        let now = Utc::now();
        let row = |kind: Option<&str>, method: Option<&str>, paused: Option<bool>, seen_minutes: i64| db::SessionRow {
            session_id: Uuid::new_v4(),
            user_id: Uuid::new_v4(),
            username: "u".into(),
            avatar_version: None,
            app: "web".into(),
            platform: "linux".into(),
            client: "web".into(),
            app_version: None,
            device_id: None,
            device_name: None,
            ip: Some("203.0.113.42".into()),
            ip_local: Some(false),
            created_at: now,
            last_seen_at: now - chrono::Duration::minutes(seen_minutes),
            kind: kind.map(str::to_owned),
            subject_id: None,
            title: None,
            subtitle: None,
            image: None,
            position_seconds: None,
            duration_seconds: None,
            paused,
            play_method: method.map(str::to_owned),
            transcode_reasons: None,
            bitrate_kbps: None,
            source_height: None,
            activity_started_at: None,
            heartbeat_at: kind.map(|_| now),
            game_key: None,
        };
        let watching = row(Some("movie"), Some("transcode"), Some(false), 0);
        let paused = row(Some("episode"), Some("direct_play"), Some(true), 0);
        let away = row(None, None, None, 300);
        let socket = remote::Connected { session_id: away.session_id, user_id: away.user_id, commands: vec!["message".into()], app: None, connected_at: now };
        let r = cards(vec![watching, paused, away], &[socket], now);
        assert_eq!((r.online, r.watching, r.transcoding), (3, 1, 1), "the open socket makes the last one online");
        assert_eq!(r.sessions[2].commands, vec!["message"]);
        assert_eq!(r.sessions[0].ip_short.as_deref(), Some("203.0.113.x"));
        assert!(r.sessions[0].commands.is_empty() && !r.sessions[0].connected);
        assert_eq!(short_ip("2001:db8:1:2:3:4:5:6"), "2001:db8:1::x");
    }

    #[test]
    fn folders_map_to_their_disk() {
        let mounts = vec!["/".to_owned(), "/media".to_owned(), "/media/usb".to_owned(), "C:\\".to_owned()];
        assert_eq!(disk_for("/media/usb/Filmy", &mounts).map(String::as_str), Some("/media/usb"));
        assert_eq!(disk_for("/media/usbx/Filmy", &mounts).map(String::as_str), Some("/media"));
        assert_eq!(disk_for("/var/lib/lisekmovie", &mounts).map(String::as_str), Some("/"));
        assert_eq!(disk_for("D:\\Filmy", &["C:\\".to_owned(), "D:\\".to_owned()]).map(String::as_str), Some("D:\\"));
        assert_eq!(disk_for("relative", &["/".to_owned()]), None);
    }

    #[test]
    fn settings_keep_only_known_keys() {
        let clean = clean_settings(&json!({
            "collapsed": ["online", 3, "x".repeat(100)],
            "refresh_seconds": 1,
            "disk_warn": 120,
            "show_noise": true,
            "errors_seen_at": "2026-12-20T10:00:00Z",
            "evil": {"admin": true}
        }));
        assert_eq!(clean["collapsed"].as_array().unwrap().len(), 2);
        assert_eq!(clean["collapsed"][1].as_str().unwrap().len(), 64);
        assert_eq!((clean["refresh_seconds"].as_u64(), clean["disk_warn"].as_u64()), (Some(2), Some(99)));
        assert!(clean.get("evil").is_none());
        assert!(seen_at(&clean).is_some());
    }

    #[test]
    fn audit_summaries() {
        let d = |outcome| Delivery { session_id: Uuid::nil(), outcome, state: None, error: None };
        assert_eq!(summarize(&[d(Outcome::Ok), d(Outcome::Timeout), d(Outcome::Ok)]), "ok:2 timeout:1");
        assert_eq!(summarize(&[]), "nobody");
    }
}
