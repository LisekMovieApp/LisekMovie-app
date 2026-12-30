//! Faza 53: the administrator's panel from the Desktop, Android and iOS apps.
//!
//! The panel is the web app, whose session lives in a cookie of its own
//! (`web_session`). An app that is signed in asks here for a ticket and opens
//! the page it gets (`/open-panel#<ticket>`) in a browser or its own web
//! view; the page trades the ticket for that cookie. So nobody types the
//! password again, and the app's own token never reaches a page.
//!
//! A ticket is a device code (`device_code`) that is approved from the start:
//! 256 random bits of which the database has only the hash, good for one
//! use within a minute. It is in the part of the address after `#`, which
//! browsers send to no server. Only administrators get one: a page that signed
//! somebody in to an account of the sender's choice would be a trap.

use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use lisek_db::devices as db;
use lisek_telemetry::identity::Declared;
use serde::{Deserialize, Serialize};

use crate::auth::{AdminUser, AuthError};
use crate::json::Json;
use crate::state::SharedState;

/// Long enough to start a browser.
const TTL: Duration = Duration::from_secs(60);
/// Tickets per account in a window (15 minutes).
const PER_USER: u32 = 60;

#[derive(Deserialize, Default, utoipa::ToSchema)]
pub struct PanelTicketRequest {
    /// The panel opens inside the app: its session belongs to the app's own
    /// device. Otherwise to the browser that opens the page.
    #[serde(default)]
    pub in_app: bool,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PanelTicket {
    /// Open this under the server's address. Secret until it is used.
    pub path: String,
    /// Seconds the ticket is good for.
    pub expires_in: u64,
}

/// A page that opens the administrator's panel already signed in, once.
#[utoipa::path(post, path = "/api/admin/panel-ticket", tag = "admin", request_body = PanelTicketRequest, responses((status = 200, body = PanelTicket), (status = 401), (status = 403), (status = 429)), security(("lisek_auth" = [])))]
pub async fn create(
    admin: AdminUser,
    State(state): State<SharedState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<PanelTicketRequest>,
) -> Result<Response, AuthError> {
    let pool = state.pool().ok_or(AuthError::ServerNotReady)?;
    let user = &admin.0.user;
    state.auth_failures.reserve(&[(format!("panel-ticket:{}", user.id), PER_USER)]).map_err(AuthError::TooManyAttempts)?;
    let ip = crate::clients::client_ip(&pool, peer.ip(), &headers).await;
    let settings = db::client_settings(&pool).await.map_err(|_| AuthError::Internal)?;
    // In a browser the page says which one it is when it uses the ticket.
    let identity = if req.in_app {
        crate::clients::identify(&headers, Declared::default())
    } else {
        lisek_telemetry::identity::identify(&Declared { client: Some("Web".into()), ..Declared::default() }, None)
    };
    let info = crate::clients::device_info(&identity, Some(ip), settings.store_full_ip);
    let ticket = lisek_auth::generate_session_token();
    let hash = lisek_auth::hash_session_token(&ticket);
    for _ in 0..5 {
        // Nobody sees the code people type; the table wants one.
        let code = lisek_auth::generate_user_code();
        let created = db::create_device_code(&pool, &hash, &code, &info, identity.device_id.as_deref(), TTL.as_secs() as i64, 1).await.map_err(|_| AuthError::Internal)?;
        if created.is_none() {
            continue;
        }
        if !db::decide_user_code(&pool, &code, user.id, true).await.map_err(|_| AuthError::Internal)? {
            return Err(AuthError::Internal);
        }
        tracing::info!(username = %user.username, app = identity.app.as_str(), in_app = req.in_app, "a ticket for the administrator's panel");
        let path = format!("/open-panel{}#{ticket}", if req.in_app { "?app=1" } else { "" });
        return Ok(([(header::CACHE_CONTROL, "no-store")], Json(PanelTicket { path, expires_in: TTL.as_secs() })).into_response());
    }
    Err(AuthError::Internal)
}
