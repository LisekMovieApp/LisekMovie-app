//! Faza 42: problem reports from the apps ("Zgłoś problem").
//!
//! - `POST /api/reports`: any signed-in account. `multipart/form-data` with
//!   a JSON part `report` and an optional picture `screenshot` (PNG, JPEG,
//!   WebP, at most 5 MB, checked by its signature). At most 5 reports an
//!   hour and 20 a day per account; the whole body at most 6 MB.
//! - `GET /api/admin/reports[?status&limit&before]`, `…/count`, `…/{id}`,
//!   `…/{id}/screenshot`, `PATCH`/`DELETE …/{id}`: the administrators'
//!   reading, marking and deleting.
//!
//! The app's log is cleaned of secrets again before it is stored (older or
//! other clients may not do it) and only its last 256 KB are kept. Pictures
//! are files in `<config>/reports/<id>.<ext>`. Resolved reports are deleted
//! after 90 days, every report after 365 days ([`run_retention`]).
//! The apps show their form only when `/api/client/hello` lists the
//! `bug_reports` feature (`clients.rs`).

use std::path::PathBuf;
use std::time::Duration;

use crate::json::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use lisek_db::bug_reports::{self as db, NewReport};
use lisek_telemetry::identity::Declared;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::auth::{AdminUser, AuthUser};
use crate::state::{ServerEvent, SharedState};

/// The whole request body.
pub const MAX_BODY_BYTES: usize = 6 * 1024 * 1024;
/// The description, in characters, after trimming.
pub const MAX_DESCRIPTION: usize = 5000;
/// The log, in bytes; a longer one keeps its end.
pub const MAX_LOG_BYTES: usize = 256 * 1024;
/// The picture.
pub const MAX_SCREENSHOT_BYTES: usize = 5 * 1024 * 1024;
/// `app_version`, `platform`, `os_version`, `device`, `language`, `screen`.
const MAX_FIELD: usize = 200;
const PER_HOUR: i64 = 5;
const PER_DAY: i64 = 20;
const RESOLVED_RETENTION_DAYS: i32 = 90;
const RETENTION_DAYS: i32 = 365;

/// An error with the API's `error_code` body (and `Retry-After` for 429).
#[derive(Debug)]
pub struct ReportError {
    status: StatusCode,
    code: &'static str,
    retry_after: Option<u64>,
}

impl ReportError {
    fn new(status: StatusCode, code: &'static str) -> Self {
        Self { status, code, retry_after: None }
    }
    fn bad(code: &'static str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code)
    }
    fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
    fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "report_not_found")
    }
}

impl IntoResponse for ReportError {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(json!({ "error_code": self.code }))).into_response();
        if let Some(seconds) = self.retry_after {
            response.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

impl From<lisek_db::DbError> for ReportError {
    fn from(err: lisek_db::DbError) -> Self {
        tracing::error!(error = %err, "bug report database operation failed");
        Self::internal()
    }
}

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, ReportError> {
    state.pool().ok_or(ReportError::new(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

fn reports_dir() -> PathBuf {
    crate::state::config_dir().join("reports")
}

fn screenshot_path(id: Uuid, content_type: &str) -> PathBuf {
    reports_dir().join(format!("{id}.{}", extension(content_type)))
}

fn extension(content_type: &str) -> &'static str {
    match content_type {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => "png",
    }
}

async fn remove_screenshot(id: Uuid, content_type: Option<&str>) {
    let Some(content_type) = content_type else { return };
    match tokio::fs::remove_file(screenshot_path(id, content_type)).await {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!(error = %e, report_id = %id, "removing a report picture failed"),
    }
}

// --- checking what an app sent ------------------------------------------------------------

/// The `report` part.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
pub struct ReportPart {
    /// 1–5000 characters after trimming.
    pub description: String,
    /// `playback`, `ui`, `account`, `downloads` or `other` (anything else: `other`).
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub app_version: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub os_version: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub screen: Option<String>,
    /// The film or episode the problem is about.
    #[serde(default)]
    pub media_id: Option<String>,
    /// The end of the app's log; the server keeps its last 256 KB.
    #[serde(default)]
    pub log: Option<String>,
}

/// The picture's type from its first bytes (never from the part's header).
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// A short optional text: trimmed, empty is none, at most `max` characters.
fn short(value: Option<String>, max: usize) -> Option<String> {
    let value = value?;
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    Some(value.chars().take(max).collect())
}

fn category(value: Option<&str>) -> String {
    let value = value.map(str::trim).unwrap_or("other").to_ascii_lowercase();
    if db::CATEGORIES.contains(&value.as_str()) { value } else { "other".into() }
}

/// The checked description, or the error the API names.
fn description(value: &str) -> Result<String, ReportError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(ReportError::bad("description_required"));
    }
    if value.chars().count() > MAX_DESCRIPTION {
        return Err(ReportError::bad("description_too_long"));
    }
    Ok(value.to_owned())
}

/// Removes secrets from a log and keeps its last [`MAX_LOG_BYTES`]
/// (whole lines): `Bearer …` and `Basic …` values, and the values after
/// `token`, `password`, `secret`, `api_key`, `ticket`, `authorization` and
/// `cookie` (`key=value`, `key: value`, JSON `"key":"value"`). The same
/// rules as the apps' own cleaning (lisek-core `reports.rs`).
pub fn redact_log(log: &str) -> String {
    let tail = keep_tail(log, MAX_LOG_BYTES);
    tail.lines().map(redact_line).collect::<Vec<_>>().join("\n")
}

fn keep_tail(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    match text[start..].find('\n') {
        Some(newline) => &text[start + newline + 1..],
        None => &text[start..],
    }
}

const SECRET_KEYS: [&str; 10] = [
    "access_token",
    "refresh_token",
    "token",
    "password",
    "passwd",
    "secret",
    "api_key",
    "ticket",
    "authorization",
    "cookie",
];
const SCHEMES: [&str; 3] = ["bearer ", "basic ", "lisekmovie "];

fn redact_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < line.len() {
        // `Bearer xyz` / `Basic xyz` (`LisekMovie token="…"` goes on to the key rule).
        if let Some(scheme) = SCHEMES[..2].iter().find(|s| lower[i..].starts_with(*s) && word_start(bytes, i)) {
            out.push_str(&line[i..i + scheme.len()]);
            i += scheme.len();
            let end = value_end(bytes, i);
            if end > i {
                out.push_str("[redacted]");
            }
            i = end;
            continue;
        }
        if let Some(key) = SECRET_KEYS.iter().find(|k| lower[i..].starts_with(*k) && word_start(bytes, i)) {
            let mut j = i + key.len();
            // A longer name (`token_type`, `tokenizer`) is not a secret.
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if j > i + key.len() {
                out.push_str(&line[i..j]);
                i = j;
                continue;
            }
            let mut k = j;
            if k < bytes.len() && bytes[k] == b'"' {
                k += 1;
            }
            while k < bytes.len() && bytes[k] == b' ' {
                k += 1;
            }
            if k < bytes.len() && (bytes[k] == b'=' || bytes[k] == b':') {
                k += 1;
                while k < bytes.len() && bytes[k] == b' ' {
                    k += 1;
                }
                if SCHEMES.iter().any(|s| lower[k..].starts_with(s)) {
                    // `Authorization: Bearer …`: the scheme rule hides the value.
                    out.push_str(&line[i..k]);
                    i = k;
                    continue;
                }
                let quoted = k < bytes.len() && bytes[k] == b'"';
                if quoted {
                    k += 1;
                }
                out.push_str(&line[i..k]);
                let end = if quoted { line[k..].find('"').map_or(line.len(), |q| k + q) } else { value_end(bytes, k) };
                if end > k {
                    out.push_str("[redacted]");
                }
                i = end;
                continue;
            }
            out.push_str(&line[i..j]);
            i = j;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn word_start(bytes: &[u8], i: usize) -> bool {
    // `_` counts as a boundary: `session_token=…` is hidden too.
    i == 0 || !bytes[i - 1].is_ascii_alphanumeric()
}

/// End of an unquoted value: up to a space, `&`, `,`, `;`, quote or bracket.
fn value_end(bytes: &[u8], from: usize) -> usize {
    let mut end = from;
    while end < bytes.len() && !matches!(bytes[end], b' ' | b'&' | b',' | b';' | b'"' | b'\'' | b')' | b'}' | b']') {
        end += 1;
    }
    end
}

/// The two parts of a report body.
#[derive(Debug, Default)]
pub struct Parsed {
    pub report: Option<ReportPart>,
    /// The picture and its sniffed type.
    pub screenshot: Option<(bytes::Bytes, &'static str)>,
}

/// Reads the `multipart/form-data` body. Other parts are ignored; an empty
/// `screenshot` part counts as none.
pub async fn parse_multipart(content_type: &str, body: bytes::Bytes) -> Result<Parsed, ReportError> {
    let boundary = multer::parse_boundary(content_type).map_err(|_| ReportError::bad("bad_report"))?;
    let stream = futures_util::stream::once(async move { Ok::<_, std::convert::Infallible>(body) });
    let mut multipart = multer::Multipart::new(stream, boundary);
    let mut parsed = Parsed::default();
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(_) => return Err(ReportError::bad("bad_report")),
        };
        match field.name() {
            Some("report") => {
                let data = field.bytes().await.map_err(|_| ReportError::bad("bad_report"))?;
                let report: ReportPart = serde_json::from_slice(&data).map_err(|_| ReportError::bad("bad_report"))?;
                parsed.report = Some(report);
            }
            Some("screenshot") => {
                let data = field.bytes().await.map_err(|_| ReportError::bad("bad_report"))?;
                if data.is_empty() {
                    continue;
                }
                if data.len() > MAX_SCREENSHOT_BYTES {
                    return Err(ReportError::new(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"));
                }
                let kind = sniff_image(&data).ok_or(ReportError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_image"))?;
                parsed.screenshot = Some((data, kind));
            }
            _ => {}
        }
    }
    Ok(parsed)
}

/// `Err` with `Retry-After` when the account already sent 5 reports this
/// hour or 20 today.
async fn check_limits(pool: &lisek_db::PgPool, user_id: Uuid) -> Result<(), ReportError> {
    let now = Utc::now();
    for (window, limit) in [(chrono::Duration::hours(1), PER_HOUR), (chrono::Duration::days(1), PER_DAY)] {
        let (count, oldest) = db::recent_by_user(pool, user_id, now - window).await?;
        if count >= limit {
            let free_at = oldest.unwrap_or(now) + window;
            let seconds = (free_at - now).num_seconds().max(1) as u64;
            return Err(ReportError { status: StatusCode::TOO_MANY_REQUESTS, code: "rate_limited", retry_after: Some(seconds) });
        }
    }
    Ok(())
}

// --- sending ----------------------------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct ReportCreated {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
}

/// What `POST /api/reports` documents (the parts of the multipart body).
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub struct ReportUpload {
    /// JSON, `application/json`.
    report: ReportPart,
    /// PNG, JPEG or WebP, at most 5 MB.
    #[schema(value_type = Option<String>, format = Binary)]
    screenshot: Option<Vec<u8>>,
}

/// Sends a problem report from an app (description, app details, the end
/// of its log, optionally a picture). Read by administrators only.
#[utoipa::path(post, path = "/api/reports", tag = "reports",
    request_body(content = ReportUpload, content_type = "multipart/form-data"),
    responses(
        (status = 201, body = ReportCreated),
        (status = 400, description = "description_required / description_too_long / bad_report"),
        (status = 401),
        (status = 413, description = "payload_too_large"),
        (status = 415, description = "unsupported_image"),
        (status = 429, description = "rate_limited (with Retry-After)")
    ),
    security(("lisek_auth" = [])))]
pub async fn create(
    auth: AuthUser,
    State(state): State<SharedState>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<ReportCreated>), ReportError> {
    let pool = pool(&state)?;
    let user = &auth.user;
    check_limits(&pool, user.id).await?;
    let content_type = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
    let bytes = axum::body::to_bytes(body, MAX_BODY_BYTES)
        .await
        .map_err(|_| ReportError::new(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"))?;
    let parsed = parse_multipart(&content_type, bytes).await?;
    let part = parsed.report.ok_or(ReportError::bad("bad_report"))?;
    let description = description(&part.description)?;

    // What the request headers say (`X-Lisek-*`, User-Agent) fills what the
    // report left out.
    let id_of_client = crate::clients::identify(&headers, Declared::default());
    let log = part.log.as_deref().map(redact_log).filter(|l| !l.trim().is_empty());
    let report = NewReport {
        id: Uuid::new_v4(),
        user_id: Some(user.id),
        category: category(part.category.as_deref()),
        description,
        app: Some(id_of_client.app.as_str().to_owned()).filter(|a| a != "unknown"),
        app_version: short(part.app_version, MAX_FIELD).or(id_of_client.version.clone()),
        platform: short(part.platform, MAX_FIELD).or(Some(id_of_client.platform.clone()).filter(|p| p != "unknown")),
        os_version: short(part.os_version, MAX_FIELD).or(id_of_client.os_version.clone()),
        device: short(part.device, MAX_FIELD).or(id_of_client.device_name.clone()),
        language: short(part.language, MAX_FIELD),
        screen: short(part.screen, MAX_FIELD),
        media_id: part.media_id.as_deref().and_then(|m| Uuid::parse_str(m.trim()).ok()),
        server_version: env!("CARGO_PKG_VERSION").to_owned(),
        log,
        screenshot_type: parsed.screenshot.as_ref().map(|(_, kind)| (*kind).to_owned()),
    };

    if let Some((data, kind)) = &parsed.screenshot {
        let dir = reports_dir();
        let path = screenshot_path(report.id, kind);
        let temporary = dir.join(format!("{}.tmp", report.id));
        let written = async {
            tokio::fs::create_dir_all(&dir).await?;
            tokio::fs::write(&temporary, data).await?;
            tokio::fs::rename(&temporary, &path).await
        }
        .await;
        if let Err(e) = written {
            let _ = tokio::fs::remove_file(&temporary).await;
            tracing::error!(error = %e, path = %path.display(), "saving a report picture failed");
            return Err(ReportError::internal());
        }
    }
    let created_at = match db::insert(&pool, &report).await {
        Ok(at) => at,
        Err(err) => {
            remove_screenshot(report.id, report.screenshot_type.as_deref()).await;
            return Err(err.into());
        }
    };
    tracing::info!(
        report_id = %report.id,
        user = %user.username,
        category = %report.category,
        app = report.app.as_deref().unwrap_or(""),
        app_version = report.app_version.as_deref().unwrap_or(""),
        screenshot = report.screenshot_type.is_some(),
        "problem report received"
    );
    let _ = state.events.send(ServerEvent::BugReport {
        id: report.id,
        username: user.username.clone(),
        category: report.category.clone(),
        app: report.app.clone(),
    });
    Ok((StatusCode::CREATED, Json(ReportCreated { id: report.id, created_at })))
}

// --- the administrators -----------------------------------------------------------------------

fn status_filter(status: Option<&str>) -> Result<Option<String>, ReportError> {
    match status.map(str::trim).filter(|s| !s.is_empty() && *s != "all") {
        None => Ok(None),
        Some(s) if db::STATUSES.contains(&s) => Ok(Some(s.to_owned())),
        Some(_) => Err(ReportError::bad("invalid_status")),
    }
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// `new`, `seen`, `resolved`; missing or `all`: every report.
    pub status: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<i64>,
    /// `created_at` of the last report already shown (the next page).
    pub before: Option<DateTime<Utc>>,
}

#[utoipa::path(get, path = "/api/admin/reports", tag = "admin", params(ListQuery),
    responses((status = 200, body = Vec<db::ReportSummary>), (status = 400), (status = 401), (status = 403)),
    security(("lisek_auth" = [])))]
pub async fn list(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<db::ReportSummary>>, ReportError> {
    let status = status_filter(query.status.as_deref())?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    Ok(Json(db::list(&pool(&state)?, status.as_deref(), query.before, limit).await?))
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CountQuery {
    /// `new`, `seen`, `resolved`; missing or `all`: every report.
    pub status: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ReportCount {
    pub count: i64,
}

#[utoipa::path(get, path = "/api/admin/reports/count", tag = "admin", params(CountQuery),
    responses((status = 200, body = ReportCount), (status = 400), (status = 401), (status = 403)),
    security(("lisek_auth" = [])))]
pub async fn count(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Query(query): Query<CountQuery>,
) -> Result<Json<ReportCount>, ReportError> {
    let status = status_filter(query.status.as_deref())?;
    Ok(Json(ReportCount { count: db::count(&pool(&state)?, status.as_deref()).await? }))
}

#[utoipa::path(get, path = "/api/admin/reports/{report_id}", tag = "admin", params(("report_id" = Uuid, Path)),
    responses((status = 200, body = db::Report), (status = 401), (status = 403), (status = 404)),
    security(("lisek_auth" = [])))]
pub async fn get(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(report_id): Path<Uuid>,
) -> Result<Json<db::Report>, ReportError> {
    db::get(&pool(&state)?, report_id).await?.map(Json).ok_or_else(ReportError::not_found)
}

/// The report's picture, with its stored type.
#[utoipa::path(get, path = "/api/admin/reports/{report_id}/screenshot", tag = "admin", params(("report_id" = Uuid, Path)),
    responses((status = 200, content_type = "image/*"), (status = 401), (status = 403), (status = 404)),
    security(("lisek_auth" = [])))]
pub async fn screenshot(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(report_id): Path<Uuid>,
) -> Result<Response, ReportError> {
    let content_type = db::screenshot_type(&pool(&state)?, report_id)
        .await?
        .flatten()
        .ok_or_else(|| ReportError::new(StatusCode::NOT_FOUND, "screenshot_not_found"))?;
    let data = tokio::fs::read(screenshot_path(report_id, &content_type))
        .await
        .map_err(|_| ReportError::new(StatusCode::NOT_FOUND, "screenshot_not_found"))?;
    let content_type = match content_type.as_str() {
        "image/jpeg" | "image/webp" | "image/png" => content_type,
        _ => "application/octet-stream".to_owned(),
    };
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_DISPOSITION, "inline".to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            (header::CACHE_CONTROL, "private, max-age=3600".to_owned()),
        ],
        data,
    )
        .into_response())
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct ReportUpdate {
    /// `new`, `seen` or `resolved`.
    #[serde(default)]
    pub status: Option<String>,
    /// The administrator's note; `""` clears it. At most 2000 characters.
    #[serde(default)]
    pub admin_note: Option<String>,
}

#[utoipa::path(patch, path = "/api/admin/reports/{report_id}", tag = "admin", params(("report_id" = Uuid, Path)),
    request_body = ReportUpdate,
    responses((status = 204), (status = 400, description = "invalid_status / note_too_long"), (status = 401), (status = 403), (status = 404)),
    security(("lisek_auth" = [])))]
pub async fn update(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(report_id): Path<Uuid>,
    Json(req): Json<ReportUpdate>,
) -> Result<StatusCode, ReportError> {
    let status = match req.status.as_deref().map(str::trim) {
        None => None,
        Some(s) if db::STATUSES.contains(&s) => Some(s),
        Some(_) => return Err(ReportError::bad("invalid_status")),
    };
    let note = req.admin_note.as_deref().map(str::trim);
    if note.is_some_and(|n| n.chars().count() > 2000) {
        return Err(ReportError::bad("note_too_long"));
    }
    if db::update(&pool(&state)?, report_id, status, note).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ReportError::not_found())
    }
}

#[utoipa::path(delete, path = "/api/admin/reports/{report_id}", tag = "admin", params(("report_id" = Uuid, Path)),
    responses((status = 204), (status = 401), (status = 403), (status = 404)),
    security(("lisek_auth" = [])))]
pub async fn delete(
    AdminUser(auth): AdminUser,
    State(state): State<SharedState>,
    Path(report_id): Path<Uuid>,
) -> Result<StatusCode, ReportError> {
    match db::delete(&pool(&state)?, report_id).await? {
        Some(content_type) => {
            remove_screenshot(report_id, content_type.as_deref()).await;
            tracing::info!(%report_id, admin = %auth.user.username, "problem report deleted");
            Ok(StatusCode::NO_CONTENT)
        }
        None => Err(ReportError::not_found()),
    }
}

/// Daily: resolved reports older than 90 days and every report older than
/// 365 days are deleted with their pictures.
pub async fn run_retention(state: SharedState) {
    // Let startup (migrations) finish first.
    tokio::time::sleep(Duration::from_secs(60)).await;
    loop {
        if let Some(pool) = state.pool() {
            match db::prune(&pool, RESOLVED_RETENTION_DAYS, RETENTION_DAYS).await {
                Ok(removed) => {
                    for (id, content_type) in &removed {
                        remove_screenshot(*id, content_type.as_deref()).await;
                    }
                    if !removed.is_empty() {
                        tracing::info!(removed = removed.len(), "old problem reports deleted");
                    }
                }
                Err(err) => tracing::warn!(error = %err, "problem report retention failed"),
            }
        }
        tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(parts: &[(&str, Option<&str>, &[u8])]) -> (String, bytes::Bytes) {
        let boundary = "test-boundary-42";
        let mut out = Vec::new();
        for (name, content_type, data) in parts {
            out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"").as_bytes());
            if *name == "screenshot" {
                out.extend_from_slice(b"; filename=\"shot.png\"");
            }
            out.extend_from_slice(b"\r\n");
            if let Some(ct) = content_type {
                out.extend_from_slice(format!("Content-Type: {ct}\r\n").as_bytes());
            }
            out.extend_from_slice(b"\r\n");
            out.extend_from_slice(data);
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        (format!("multipart/form-data; boundary={boundary}"), out.into())
    }

    #[tokio::test]
    async fn both_parts_are_read() {
        let png = b"\x89PNG\r\n\x1a\nrest-of-file";
        let (ct, data) = body(&[
            ("report", Some("application/json"), br#"{"description":"Czarny ekran","category":"playback","log":"x"}"#),
            ("screenshot", Some("image/png"), png),
        ]);
        let parsed = parse_multipart(&ct, data).await.unwrap();
        assert_eq!(parsed.report.unwrap().description, "Czarny ekran");
        let (shot, kind) = parsed.screenshot.unwrap();
        assert_eq!(kind, "image/png");
        assert_eq!(&shot[..], png);
    }

    #[tokio::test]
    async fn a_picture_is_checked_by_its_bytes_not_its_header() {
        let (ct, data) = body(&[
            ("report", None, br#"{"description":"x"}"#),
            ("screenshot", Some("image/png"), b"<svg onload=alert(1)>"),
        ]);
        let err = parse_multipart(&ct, data).await.unwrap_err();
        assert_eq!((err.status, err.code), (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_image"));
    }

    #[tokio::test]
    async fn broken_bodies_are_bad_reports() {
        let err = parse_multipart("application/json", bytes::Bytes::from_static(b"{}")).await.unwrap_err();
        assert_eq!(err.code, "bad_report");
        let (ct, data) = body(&[("report", None, b"not json")]);
        assert_eq!(parse_multipart(&ct, data).await.unwrap_err().code, "bad_report");
        let (ct, data) = body(&[("report", None, br#"{"description":"ok"}"#), ("screenshot", None, b"")]);
        assert!(parse_multipart(&ct, data).await.unwrap().screenshot.is_none());
    }

    #[test]
    fn image_signatures() {
        assert_eq!(sniff_image(b"\xFF\xD8\xFF\xE0rest"), Some("image/jpeg"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff_image(b"GIF89a"), None);
    }

    #[test]
    fn description_rules() {
        assert_eq!(description("  ok  ").unwrap(), "ok");
        assert_eq!(description("   ").unwrap_err().code, "description_required");
        assert!(description(&"ą".repeat(MAX_DESCRIPTION)).is_ok());
        assert_eq!(description(&"ą".repeat(MAX_DESCRIPTION + 1)).unwrap_err().code, "description_too_long");
    }

    #[test]
    fn unknown_categories_are_other() {
        assert_eq!(category(Some("Playback")), "playback");
        assert_eq!(category(Some("crash")), "other");
        assert_eq!(category(None), "other");
    }

    #[test]
    fn secrets_are_removed() {
        let log = "GET /api/x?ticket=abc123&w=500 Authorization: Bearer eyJhbGciOi.x.y\n\
                   {\"token\":\"t0k3n\",\"token_type\":\"bearer\",\"user\":\"ola\"}\n\
                   password=hunter2 api_key: k-1, cookie=sid=1; other=2\n\
                   Authorization: LisekMovie token=\"lm-s3cr3t\"";
        let clean = redact_log(log);
        for secret in ["abc123", "eyJhbGciOi", "t0k3n", "hunter2", "k-1", "sid=1", "lm-s3cr3t"] {
            assert!(!clean.contains(secret), "{secret} left in: {clean}");
        }
        assert!(clean.contains("w=500"));
        assert!(clean.contains("\"user\":\"ola\""));
        assert!(clean.contains("token_type"));
        assert!(!redact_log("session_token=s3cr3t").contains("s3cr3t"));
        let words = "player: tokenizer ready, passwordless mode off, 3 tickets, zażółć";
        assert_eq!(redact_log(words), words);
    }

    #[test]
    fn long_logs_keep_whole_lines_from_the_end() {
        let line = "x".repeat(99);
        let log = vec![line.as_str(); 5000].join("\n");
        let clean = redact_log(&log);
        assert!(clean.len() <= MAX_LOG_BYTES);
        assert!(clean.lines().all(|l| l.len() == 99));
    }
}
