//! Faza 37: signing in a TV (or any device without a comfortable keyboard)
//! with a code, after RFC 8628 ("device authorization grant").
//!
//! 1. The device asks `POST /api/auth/device/start` and shows the user
//!    code (`ABCD-EFGH`) and a QR code of `verification_uri_complete`.
//! 2. A person who is signed in opens `/link` (web panel or phone), sees
//!    which app and device asks ("LisekMovie Android TV · Salon"), and
//!    approves or declines (`/api/auth/device/approve`).
//! 3. The device polls `POST /api/auth/device/token` every `interval`
//!    seconds: `authorization_pending`, `slow_down`, `access_denied`,
//!    `expired_token`, or the session (same answer as a login).
//!
//! The device code is 256 random bits and only its hash is stored; a user
//! code lives 10 minutes, is used once, and guesses are limited per
//! address and per account.

use std::net::SocketAddr;

use crate::json::Json;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use lisek_db::devices::{self as db, DeviceCodeInfo};
use lisek_telemetry::identity::Declared;
use serde::{Deserialize, Serialize};

use crate::auth::{Attempt, AuthError, AuthUser, error_body, issue_session, no_store};
use crate::state::SharedState;

/// New codes per address in a window (a TV asks again when one expires).
const STARTS_PER_IP: u32 = 20;
/// Wrong codes typed per address / per account in a window.
const GUESSES_PER_IP: u32 = 20;
const GUESSES_PER_USER: u32 = 10;
const INTERVAL_SECONDS: i32 = 5;

#[derive(Deserialize, Default, utoipa::ToSchema)]
pub struct DeviceCodeStartRequest {
    /// Like the login body; the `X-Lisek-*` headers win.
    pub client: Option<String>,
    pub device: Option<String>,
    pub device_id: Option<String>,
    pub client_version: Option<String>,
    pub platform: Option<String>,
    pub os_version: Option<String>,
    pub arch: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DeviceCodeStartResponse {
    /// Secret of the device; send it when polling. Never show it.
    pub device_code: String,
    /// What the person types: `ABCD-EFGH`.
    pub user_code: String,
    /// The page where it is typed (absolute when the request said its host).
    pub verification_uri: String,
    /// The same with the code filled in: put this in the QR code.
    pub verification_uri_complete: String,
    pub expires_in: u64,
    /// Seconds between polls.
    pub interval: i32,
}

fn origin(headers: &HeaderMap) -> String {
    let valid = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .filter(|h| !h.is_empty() && h.len() <= 255 && h.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']')))
    };
    let host = valid("x-forwarded-host").or_else(|| valid("host"));
    let proto = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).filter(|p| *p == "https").unwrap_or("http");
    host.map(|h| format!("{proto}://{h}")).unwrap_or_default()
}

/// Starts a sign-in with a code.
#[utoipa::path(post, path = "/api/auth/device/start", tag = "auth", request_body = DeviceCodeStartRequest, responses((status = 200, body = DeviceCodeStartResponse), (status = 429), (status = 503)))]
pub async fn start(
    State(state): State<SharedState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Option<Json<DeviceCodeStartRequest>>,
) -> Result<Response, AuthError> {
    let pool = state.pool().ok_or(AuthError::ServerNotReady)?;
    let ip = crate::clients::client_ip(&pool, peer.ip(), &headers).await;
    let keys = [(format!("device-start:{}", crate::client_addr::bucket(ip)), STARTS_PER_IP)];
    state.auth_failures.reserve(&keys).map_err(AuthError::TooManyAttempts)?;

    let req = body.map(|Json(b)| b).unwrap_or_default();
    let declared = Declared {
        client: req.client,
        version: req.client_version,
        platform: req.platform,
        os_version: req.os_version,
        arch: req.arch,
        device_id: req.device_id,
        device_name: req.device,
    };
    let identity = crate::clients::identify(&headers, declared);
    let settings = db::client_settings(&pool).await.map_err(|_| AuthError::Internal)?;
    let verdict = crate::clients::verdict(&settings, &identity);
    if verdict.status == "update_required" {
        return Err(AuthError::ClientUpdateRequired(Box::new(verdict)));
    }
    let info = crate::clients::device_info(&identity, Some(ip), settings.store_full_ip);
    let device_code = lisek_auth::generate_session_token();
    let ttl = lisek_auth::DEVICE_CODE_TTL.as_secs();
    for _ in 0..5 {
        let user_code = lisek_auth::generate_user_code();
        let created = db::create_device_code(
            &pool,
            &lisek_auth::hash_session_token(&device_code),
            &user_code,
            &info,
            identity.device_id.as_deref(),
            ttl as i64,
            INTERVAL_SECONDS,
        )
        .await
        .map_err(|_| AuthError::Internal)?;
        if created.is_some() {
            let shown = lisek_auth::format_user_code(&user_code);
            let base = origin(&headers);
            return Ok((
                [(header::CACHE_CONTROL, "no-store")],
                Json(DeviceCodeStartResponse {
                    device_code,
                    verification_uri: format!("{base}/link"),
                    verification_uri_complete: format!("{base}/link?code={shown}"),
                    user_code: shown,
                    expires_in: ttl,
                    interval: INTERVAL_SECONDS,
                }),
            )
                .into_response());
        }
    }
    Err(AuthError::Internal)
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct DeviceCodeTokenRequest {
    pub device_code: String,
    /// Refresh tokens (default: yes — the device cannot type a password).
    pub refresh: Option<bool>,
}

/// Polls a code. 400 with `authorization_pending` / `slow_down` /
/// `access_denied` / `expired_token` until it is approved; then the session.
#[utoipa::path(post, path = "/api/auth/device/token", tag = "auth", request_body = DeviceCodeTokenRequest, responses((status = 200, body = crate::auth::LoginResponse), (status = 400, description = "authorization_pending, slow_down, access_denied, expired_token"), (status = 403, description = "device_blocked")))]
pub async fn token(
    State(state): State<SharedState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<DeviceCodeTokenRequest>,
) -> Result<Response, AuthError> {
    let pool = state.pool().ok_or(AuthError::ServerNotReady)?;
    if req.device_code.is_empty() || req.device_code.len() > 128 {
        return Ok(error_body(StatusCode::BAD_REQUEST, "expired_token", None));
    }
    let Some(code) = db::poll_device_code(&pool, &lisek_auth::hash_session_token(&req.device_code)).await.map_err(|_| AuthError::Internal)? else {
        return Ok(error_body(StatusCode::BAD_REQUEST, "expired_token", None));
    };
    if code.expired || code.status == "used" {
        return Ok(error_body(StatusCode::BAD_REQUEST, "expired_token", None));
    }
    if code.status == "denied" {
        return Ok(error_body(StatusCode::BAD_REQUEST, "access_denied", None));
    }
    if code.since_poll.is_some_and(|s| s + 0.5 < f64::from(code.poll_interval)) {
        let _ = db::slow_down(&pool, code.id).await;
        return Ok(error_body(StatusCode::BAD_REQUEST, "slow_down", None));
    }
    if code.status != "approved" {
        return Ok(error_body(StatusCode::BAD_REQUEST, "authorization_pending", None));
    }
    let user_id = code.approved_by.ok_or(AuthError::Internal)?;
    let user = db::user_by_id(&pool, user_id).await.map_err(|_| AuthError::Internal)?.ok_or(AuthError::DeviceCodeExpired)?;
    let ip = crate::clients::client_ip(&pool, peer.ip(), &headers).await;
    let settings = db::client_settings(&pool).await.map_err(|_| AuthError::Internal)?;
    // The device as it declared itself when it asked for the code.
    let declared = Declared {
        client: Some(code.client.clone()).filter(|c| !c.is_empty()),
        version: code.app_version.clone(),
        platform: Some(code.platform.clone()),
        os_version: code.os_version.clone(),
        arch: code.arch.clone(),
        device_id: code.device_id.clone(),
        device_name: code.device_name.clone(),
    };
    let identity = crate::clients::identify(&headers, declared);
    let attempt = Attempt { device: crate::clients::device_info(&identity, Some(ip), settings.store_full_ip), identity, method: "device_code" };
    let reply = issue_session(&state, &pool, &user, &attempt, req.refresh.unwrap_or(true), None, Some(code.id)).await?;
    Ok(no_store(reply).into_response())
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct LookupQuery {
    /// What the person typed (`ABCD-EFGH`, any case, dash optional).
    pub code: String,
}

/// The waiting device behind a code, for the "is this you?" screen.
#[utoipa::path(get, path = "/api/auth/device/lookup", tag = "auth", params(LookupQuery), responses((status = 200, body = DeviceCodeInfo), (status = 404, description = "invalid_code"), (status = 429)), security(("lisek_auth" = [])))]
pub async fn lookup(
    auth: AuthUser,
    State(state): State<SharedState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<LookupQuery>,
) -> Result<Response, AuthError> {
    let pool = state.pool().ok_or(AuthError::ServerNotReady)?;
    let found = find(&state, &pool, &auth, peer, &headers, &q.code).await?;
    let mut info = found.ok_or(AuthError::InvalidCode)?;
    info.user_code = lisek_auth::format_user_code(&info.user_code);
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(info)).into_response())
}

async fn find(state: &SharedState, pool: &lisek_db::PgPool, auth: &AuthUser, peer: SocketAddr, headers: &HeaderMap, typed: &str) -> Result<Option<DeviceCodeInfo>, AuthError> {
    let ip = crate::clients::client_ip(pool, peer.ip(), headers).await;
    let keys = [(format!("device-guess-ip:{}", crate::client_addr::bucket(ip)), GUESSES_PER_IP), (format!("device-guess-user:{}", auth.user.id), GUESSES_PER_USER)];
    state.auth_failures.reserve(&keys).map_err(AuthError::TooManyAttempts)?;
    let found = match lisek_auth::normalize_user_code(typed) {
        Some(code) => db::find_user_code(pool, &code).await,
        None => Ok(None),
    };
    // Only a wrong code counts.
    if !matches!(found, Ok(None)) {
        state.auth_failures.release(&keys);
    }
    found.map_err(|_| AuthError::Internal)
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct DeviceCodeApproveRequest {
    pub code: String,
    /// `false` declines (the device gets `access_denied`).
    pub approve: bool,
}

/// Approves (or declines) a code for the signed-in account.
#[utoipa::path(post, path = "/api/auth/device/approve", tag = "auth", request_body = DeviceCodeApproveRequest, responses((status = 204), (status = 404, description = "invalid_code"), (status = 429)), security(("lisek_auth" = [])))]
pub async fn approve(
    auth: AuthUser,
    State(state): State<SharedState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<DeviceCodeApproveRequest>,
) -> Result<StatusCode, AuthError> {
    let pool = state.pool().ok_or(AuthError::ServerNotReady)?;
    let found = find(&state, &pool, &auth, peer, &headers, &req.code).await?.ok_or(AuthError::InvalidCode)?;
    if !db::decide_user_code(&pool, &found.user_code, auth.user.id, req.approve).await.map_err(|_| AuthError::Internal)? {
        return Err(AuthError::InvalidCode);
    }
    tracing::info!(username = %auth.user.username, approved = req.approve, app = %found.app, "device code decided");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_uses_the_host_the_device_used() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "lisek.lan:8080".parse().unwrap());
        assert_eq!(origin(&h), "http://lisek.lan:8080");
        h.insert("x-forwarded-proto", "https".parse().unwrap());
        h.insert("x-forwarded-host", "kino.example.com".parse().unwrap());
        assert_eq!(origin(&h), "https://kino.example.com");
        h.insert("x-forwarded-host", "evil.com/<x>".parse().unwrap());
        assert_eq!(origin(&h), "https://lisek.lan:8080", "an odd host falls back to Host");
    }
}
