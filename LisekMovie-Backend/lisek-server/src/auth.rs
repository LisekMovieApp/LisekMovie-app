//! Login, logout, "who am I", and the `AuthUser` extractor that every
//! protected handler in this crate uses to require a valid session.
//!
//! Transport: a custom `Authorization: LisekMovie Token=<token>` header
//! (optionally with `Client=`, `Device=`, `DeviceId=` alongside it) — the
//! project's chosen auth scheme. This is deliberately not a cookie or a
//! JWT: an opaque, server-side-revocable token works the same way for a
//! browser, a future mobile app, or a headless API client, and revoking one
//! session (or listing a user's active ones, later) is a plain DELETE/SELECT
//! against `sessions`, not a JWT-blocklist workaround. The web app sends the
//! same header with `Token=cookie`, and its token stays in a cookie that
//! scripts cannot read (Faza 49, see `web_session.rs`).

use std::net::SocketAddr;

use crate::json::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode, header, request::Parts};
use axum::response::{IntoResponse, Response};

use serde::{Deserialize, Serialize};

use lisek_core::User;
use lisek_db::access::Restrictions;

use crate::rate_limit;
use crate::state::SharedState;

/// A valid Argon2id hash of an arbitrary fixed password, computed once
/// offline — never a real credential. `login` verifies against this when
/// the requested username doesn't exist, so a nonexistent-user response and
/// a wrong-password response both pay the same Argon2 cost and take roughly
/// the same amount of time, instead of the former returning instantly and
/// handing an attacker a free username-enumeration oracle.
const DUMMY_PASSWORD_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$/UJVqBKwAWpTqgeSjR05eg$DsvDwwPBraS50WB4uPz6ap96Q1M+ougojjJZvHCnRLY";

#[derive(Deserialize, utoipa::ToSchema)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    /// Who is signing in (Faza 3: free text; Faza 37: also read from the
    /// `X-Lisek-*` headers, which win). Absent fields are "unknown".
    pub client: Option<String>,
    /// The device's name ("Salon - Shield TV").
    pub device: Option<String>,
    /// A random id the app generated once for this installation.
    pub device_id: Option<String>,
    pub client_version: Option<String>,
    /// `android`, `androidtv`, `windows`, `linux`, `macos`, `ios`, `web`.
    pub platform: Option<String>,
    pub os_version: Option<String>,
    /// `x86`, `x64`, `arm`, `arm64`.
    pub arch: Option<String>,
    /// Faza 37: `true` asks for a 1-hour access token and a refresh token
    /// (see `/api/auth/refresh`). Absent: the 30-day token of old clients.
    #[serde(default)]
    pub refresh: bool,
}

impl LoginRequest {
    fn declared(&self) -> lisek_telemetry::identity::Declared {
        lisek_telemetry::identity::Declared {
            client: self.client.clone(),
            version: self.client_version.clone(),
            platform: self.platform.clone(),
            os_version: self.os_version.clone(),
            arch: self.arch.clone(),
            device_id: self.device_id.clone(),
            device_name: self.device.clone(),
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct LoginResponse {
    /// The access token: `Authorization: LisekMovie Token="…"`.
    pub token: String,
    pub user: User,
    /// Faza 37, only when asked for (`refresh: true`): one-time token for
    /// `/api/auth/refresh`. Store it like a password.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// Seconds until `token` expires.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
    /// Seconds until `refresh_token` expires unused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_expires_in: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<uuid::Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<uuid::Uuid>,
}

impl LoginResponse {
    /// The answer of Faza 3: a token and the account.
    pub fn basic(token: String, user: User) -> Self {
        Self { token, user, refresh_token: None, expires_in: None, refresh_expires_in: None, session_id: None, device_id: None }
    }
}

/// Growing pause after repeated failures: nothing for the first three, then
/// 0.5 s, 1 s, 2 s, capped at 4 s.
pub fn failure_delay(failures: u32) -> std::time::Duration {
    if failures <= 3 {
        return std::time::Duration::ZERO;
    }
    let ms = 250u64 << (failures - 3).min(5);
    std::time::Duration::from_millis(ms.min(4000))
}

/// Everything about one sign-in attempt that goes to the log.
pub(crate) struct Attempt {
    pub identity: lisek_telemetry::identity::Identity,
    pub device: lisek_db::devices::DeviceInfo,
    pub method: &'static str,
}

impl Attempt {
    pub(crate) async fn log(&self, pool: &lisek_db::PgPool, user_id: Option<uuid::Uuid>, username: &str, success: bool, reason: Option<&str>, device_ref: Option<uuid::Uuid>) {
        if let Err(e) = lisek_db::devices::record_login(pool, &self.event(user_id, username, success, reason, device_ref)).await {
            tracing::warn!(error = %e, "recording a sign-in failed");
        }
    }

    fn event<'a>(&'a self, user_id: Option<uuid::Uuid>, username: &'a str, success: bool, reason: Option<&'a str>, device_ref: Option<uuid::Uuid>) -> lisek_db::devices::LoginEvent<'a> {
        lisek_db::devices::LoginEvent {
            user_id,
            username,
            success,
            reason,
            method: self.method,
            app: self.identity.app.as_str(),
            client: &self.identity.client,
            platform: &self.identity.platform,
            app_version: self.identity.version.as_deref(),
            device_ref,
            device_name: self.identity.device_name.as_deref(),
            ip: self.device.ip.as_deref(),
            ip_local: self.device.ip_local,
        }
    }

    /// Faza 49 (SEC-021): a sign-in refused before the password was looked
    /// at. One row per address and window; the rest is a counter.
    async fn log_refused(&self, state: &SharedState, pool: &lisek_db::PgPool, address: &str, username: &str, reason: &'static str) {
        use crate::login_log::Step;
        match state.login_log.refused(std::time::Instant::now(), address, reason) {
            Step::Counted => {}
            Step::Write(slot) => match lisek_db::devices::record_login(pool, &self.event(None, username, false, Some(reason), None)).await {
                Ok(id) => state.login_log.written(&slot, id),
                Err(e) => tracing::warn!(error = %e, "recording a refused sign-in failed"),
            },
            Step::Flush(slot) => {
                let (state, pool) = (state.clone(), pool.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(crate::login_log::FLUSH).await;
                    if let Some((id, attempts)) = state.login_log.flushed(&slot)
                        && let Err(e) = lisek_db::devices::count_logins(&pool, id, attempts).await
                    {
                        tracing::warn!(error = %e, "counting refused sign-ins failed");
                    }
                });
            }
        }
    }
}

/// Issues a session for `user` (password or device code), with refresh
/// tokens when asked, and logs it.
pub(crate) async fn issue_session(
    state: &SharedState,
    pool: &lisek_db::PgPool,
    user: &User,
    attempt: &Attempt,
    refresh: bool,
    expected_hash: Option<&str>,
    device_code: Option<uuid::Uuid>,
) -> Result<LoginResponse, AuthError> {
    let refresh = refresh && !user.must_change_password;
    let token = lisek_auth::generate_session_token();
    let token_hash = lisek_auth::hash_session_token(&token);
    let refresh_token = refresh.then(lisek_auth::generate_session_token);
    let access_ttl = if refresh {
        lisek_auth::ACCESS_TTL.as_secs() as i64
    } else if user.must_change_password {
        900
    } else {
        lisek_auth::SESSION_TTL.as_secs() as i64
    };
    let legacy_id = attempt.identity.device_id.clone().unwrap_or_else(|| "unknown".into());
    let session = lisek_db::devices::NewSession {
        token_hash: &token_hash,
        access_ttl_seconds: access_ttl,
        method: attempt.method,
        device: &attempt.device,
        legacy_client: if attempt.identity.client.is_empty() { "unknown" } else { &attempt.identity.client },
        legacy_device: attempt.identity.device_name.as_deref().unwrap_or("unknown"),
        legacy_device_id: &legacy_id,
        refresh: refresh_token.as_ref().map(|t| lisek_db::devices::RefreshGrant {
            token_hash: lisek_auth::hash_session_token(t),
            ttl_seconds: lisek_auth::REFRESH_TTL.as_secs() as i64,
        }),
    };
    use lisek_db::devices::SessionOutcome;
    let outcome = match (expected_hash, device_code) {
        (Some(hash), _) => match lisek_db::users::login_session(pool, user.id, hash, &session).await.map_err(|_| AuthError::Internal)? {
            lisek_db::users::LoginResult::Created { session_id, device } => SessionOutcome::Created { session_id, device },
            lisek_db::users::LoginResult::DeviceBlocked { device } => SessionOutcome::DeviceBlocked { device },
            lisek_db::users::LoginResult::Rejected => return Err(AuthError::InvalidCredentials),
        },
        (None, Some(code)) => match lisek_db::devices::redeem_device_code(pool, code, &session).await.map_err(|_| AuthError::Internal)? {
            Some((_, outcome)) => outcome,
            None => return Err(AuthError::DeviceCodeExpired),
        },
        (None, None) => return Err(AuthError::Internal),
    };
    let (session_id, device) = match outcome {
        SessionOutcome::Created { session_id, device } => (session_id, device),
        SessionOutcome::DeviceBlocked { device } => {
            attempt.log(pool, Some(user.id), &user.username, false, Some("device_blocked"), Some(device.id)).await;
            return Err(AuthError::DeviceBlocked);
        }
    };
    attempt.log(pool, Some(user.id), &user.username, true, None, Some(device.id)).await;
    if device.new {
        crate::clients::new_device_signed_in(state, pool, user.id, &attempt.identity).await;
    }
    Ok(LoginResponse {
        token,
        user: user.clone(),
        expires_in: refresh_token.as_ref().map(|_| access_ttl as u64),
        refresh_expires_in: refresh_token.as_ref().map(|_| lisek_auth::REFRESH_TTL.as_secs()),
        refresh_token,
        session_id: Some(session_id),
        device_id: Some(device.id),
    })
}

/// Failed attempts are limited per client address and per username (see
/// `rate_limit`); a blocked client gets 429 with `Retry-After` before any
/// password hashing happens. Faza 37: every attempt is logged, repeated
/// failures lock the name or address for a while and slow the answer down,
/// and the device is recorded.
#[utoipa::path(post,path="/api/auth/login",tag="auth",request_body=LoginRequest,responses((status=200,body=LoginResponse),(status=400),(status=401),(status=403,description="device_blocked"),(status=426,description="client_update_required"),(status=429,description="too_many_attempts; see Retry-After"),(status=500),(status=503)))]
pub async fn login(
    State(state): State<SharedState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Result<AuthReply, AuthError> {
    let pool = state.pool().ok_or(AuthError::ServerNotReady)?;

    if req.password.len()>1024 || req.username.len()>128 || req.username.trim().is_empty() { return Err(AuthError::InvalidCredentials); }
    // X-Forwarded-For is honoured only from the trusted proxies configured
    // for playback, so a client cannot pick its own rate-limit bucket.
    let client = crate::clients::client_ip(&pool, peer.ip(), &headers).await;
    let settings = lisek_db::devices::client_settings(&pool).await.map_err(|_| AuthError::Internal)?;
    let identity = crate::clients::identify(&headers, req.declared());
    let attempt = Attempt { device: crate::clients::device_info(&identity, Some(client), settings.store_full_ip), identity, method: "password" };
    let username = req.username.trim();

    let address = crate::client_addr::bucket(client);
    let verdict = crate::clients::verdict(&settings, &attempt.identity);
    if verdict.status == "update_required" {
        attempt.log_refused(&state, &pool, &address, username, "client_update_required").await;
        return Err(AuthError::ClientUpdateRequired(Box::new(verdict)));
    }
    // Faza 49 (SEC-020): counted before the password is checked, so
    // simultaneous attempts cannot slip past the limit; given back when the
    // password was right.
    let keys = rate_limit::login_keys(&address, username);
    let reserved = match state.login_limits.reserve(&keys) {
        Ok(reserved) => reserved,
        Err(retry) => {
            attempt.log_refused(&state, &pool, &address, username, "too_many_attempts").await;
            return Err(AuthError::TooManyAttempts(retry));
        }
    };
    // Locks from before a restart.
    let lock_names: Vec<String> = keys.iter().map(|k| k.0.clone()).collect();
    if let Some(retry) = lisek_db::devices::locked_for(&pool, &lock_names).await.map_err(|_| AuthError::Internal)? {
        state.login_limits.release(&keys);
        attempt.log_refused(&state, &pool, &address, username, "locked").await;
        return Err(AuthError::TooManyAttempts(retry));
    }

    let found = lisek_db::find_user_with_password_hash(&pool, username).await.map_err(|_| AuthError::Internal)?;
    let expected_hash = found.as_ref().map(|(_,hash)|hash.clone()).unwrap_or_else(||DUMMY_PASSWORD_HASH.to_owned());
    let check_hash=expected_hash.clone();
    let password=req.password;
    let Ok(password_ok) = crate::password::run(move || lisek_auth::verify_password(&password, &check_hash).unwrap_or(false)).await else {
        state.login_limits.release(&keys);
        attempt.log_refused(&state, &pool, &address, username, "server_busy").await;
        return Err(AuthError::TooManyAttempts(crate::password::BUSY_RETRY));
    };
    let disabled = found.as_ref().is_some_and(|(u, _)| u.disabled);
    let Some((user,_))=found.filter(|(u,_)|password_ok && !u.disabled) else {
        for (key, scope, lock) in &reserved.blocks {
            if let Err(e) = lisek_db::devices::save_lock(&pool, key, *lock).await {
                tracing::warn!(error = %e, "saving a sign-in lock failed");
            }
            if *scope == rate_limit::Scope::Account {
                // Shown in the administrator's panel (error feed).
                tracing::error!(target: "security", %username, minutes = lock.as_secs() / 60, "an account is locked: very many failed sign-ins from many addresses");
            }
        }
        tracing::warn!(%client, "failed login attempt");
        let reason = if password_ok && disabled { "account_disabled" } else { "invalid_credentials" };
        attempt.log(&pool, None, username, false, Some(reason), None).await;
        tokio::time::sleep(failure_delay(reserved.failures)).await;
        return Err(AuthError::InvalidCredentials);
    };
    state.login_limits.succeeded(&keys);
    let reply = issue_session(&state, &pool, &user, &attempt, req.refresh, Some(&expected_hash), None).await?;

    tracing::info!(username = %user.username, app = attempt.identity.app.as_str(), "user logged in");

    Ok(no_store(reply))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

/// Faza 37: trades a refresh token for a new access token and a new refresh
/// token (the old one is spent). Presenting a spent token again signs the
/// session out everywhere it was copied to.
#[utoipa::path(post,path="/api/auth/refresh",tag="auth",request_body=RefreshRequest,responses((status=200,body=LoginResponse),(status=401,description="invalid_refresh_token, refresh_token_reused, session_expired"),(status=403,description="device_blocked"),(status=429)))]
pub async fn refresh(
    State(state): State<SharedState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<RefreshRequest>,
) -> Result<AuthReply, AuthError> {
    let pool = state.pool().ok_or(AuthError::ServerNotReady)?;
    let client = crate::clients::client_ip(&pool, peer.ip(), &headers).await;
    let keys = [(format!("refresh-ip:{}", crate::client_addr::bucket(client)), 30u32)];
    state.auth_failures.reserve(&keys).map_err(AuthError::TooManyAttempts)?;
    if req.refresh_token.is_empty() || req.refresh_token.len() > 256 {
        return Err(AuthError::InvalidRefreshToken);
    }
    let identity = crate::clients::identify(&headers, lisek_telemetry::identity::Declared::default());
    let token = lisek_auth::generate_session_token();
    let refresh_token = lisek_auth::generate_session_token();
    use lisek_db::devices::RefreshOutcome;
    let outcome = lisek_db::devices::refresh(
        &pool,
        &lisek_auth::hash_session_token(&req.refresh_token),
        &lisek_auth::hash_session_token(&token),
        lisek_auth::ACCESS_TTL.as_secs() as i64,
        &lisek_auth::hash_session_token(&refresh_token),
        lisek_auth::REFRESH_TTL.as_secs() as i64,
        identity.version.as_deref(),
    )
    .await;
    if !matches!(outcome, Ok(RefreshOutcome::Invalid)) {
        state.auth_failures.release(&keys);
    }
    match outcome.map_err(|_| AuthError::Internal)? {
        RefreshOutcome::Refreshed { user, session_id, device_id } => Ok(no_store(LoginResponse {
            token,
            user,
            refresh_token: Some(refresh_token),
            expires_in: Some(lisek_auth::ACCESS_TTL.as_secs()),
            refresh_expires_in: Some(lisek_auth::REFRESH_TTL.as_secs()),
            session_id: Some(session_id),
            device_id,
        })),
        RefreshOutcome::Reused => {
            tracing::warn!(%client, "a spent refresh token was presented again; its session is revoked");
            Err(AuthError::RefreshTokenReused)
        }
        RefreshOutcome::Expired => Err(AuthError::SessionExpired),
        RefreshOutcome::Refused => Err(AuthError::InvalidRefreshToken),
        RefreshOutcome::Invalid => Err(AuthError::InvalidRefreshToken),
    }
}

/// Also answers for a session that still has to change its temporary
/// password, so the client can show the password form.
#[utoipa::path(get,path="/api/auth/me",tag="auth",responses((status=200,body=crate::profile::Me),(status=401),(status=500),(status=503)),security(("lisek_auth"=[])))]
pub async fn me(
    SessionUser { user, .. }: SessionUser,
    State(state): State<SharedState>,
) -> Result<Json<crate::profile::Me>, crate::profile::ProfileError> {
    Ok(Json(crate::profile::me_for(&state, user).await?))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct LogoutResponse {
    pub ok: bool,
}

#[utoipa::path(post,path="/api/auth/logout",tag="auth",responses((status=200,body=LogoutResponse),(status=400),(status=401),(status=403),(status=404),(status=500),(status=503)),security(("lisek_auth"=[])))]
pub async fn logout(
    SessionUser { token_hash, .. }: SessionUser,
    State(state): State<SharedState>,
) -> Result<Json<LogoutResponse>, AuthError> {
    let pool = state.pool().ok_or(AuthError::ServerNotReady)?;

    lisek_db::delete_session_by_token_hash(&pool, &token_hash)
        .await
        .map_err(|_| AuthError::Internal)?;

    Ok(Json(LogoutResponse { ok: true }))
}

/// The three access levels, as extractors. Taking one as a handler
/// parameter is how a handler requires it; the extractor rejects the
/// request before the handler body runs.
///
/// - [`SessionUser`]: any valid session, including one that still has to
///   replace its temporary password. Only `me`, `logout` and password
///   change accept this.
/// - [`AuthUser`]: a session with full access (password already changed).
/// - [`AdminUser`]: an [`AuthUser`] with the administrator role. Every
///   `/api/admin/*` route also sits behind this extractor as a router
///   layer (see `routes.rs`), so a handler that forgets it is still
///   protected.
///
/// The session is looked up once per request and cached in the request
/// extensions, so the router layer and the handler share one query.
pub struct SessionUser {
    pub user: User,
    pub(crate) token_hash: String,
}

pub struct AuthUser {
    pub user: User,
    pub(crate) token_hash: String,
    /// What this account may browse (parental controls). Always
    /// unrestricted for an administrator.
    pub access: Restrictions,
    /// Faza 37: the session (`sessions.id`) and its device.
    pub session_id: uuid::Uuid,
    pub device: Option<uuid::Uuid>,
    /// `web`, `android`, … (the device's application).
    pub app: String,
    pub app_version: Option<String>,
}

impl AuthUser {
    /// The client of this request for the statistics (Faza 35 + 37).
    pub fn client_info(&self, headers: &HeaderMap) -> lisek_db::analytics::collect::ClientInfo {
        let info = lisek_telemetry::client::classify(headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()));
        lisek_db::analytics::collect::ClientInfo {
            platform: info.platform.as_str().to_owned(),
            device_type: info.device_type.as_str().to_owned(),
            browser: info.browser.map(str::to_owned),
            app: self.app.clone(),
            app_version: self.app_version.clone(),
            device_ref: self.device,
        }
    }
}

impl AuthUser {
    /// Whether this account may see `item_id`. An unrestricted account
    /// answers `true` without a query (the handler's own lookup still
    /// reports a missing item); a restricted one gets `false` for a
    /// missing item too.
    pub async fn can_see(
        &self,
        pool: &lisek_db::PgPool,
        item_id: uuid::Uuid,
    ) -> Result<bool, lisek_db::DbError> {
        if self.access.browses_everything() {
            return Ok(true);
        }
        Ok(lisek_db::access::item_visible(pool, item_id, &self.access)
            .await?
            .unwrap_or(false))
    }
}

pub struct AdminUser(pub AuthUser);

#[derive(Clone)]
struct ResolvedSession {
    user: User,
    token_hash: String,
    access: Restrictions,
    context: lisek_db::devices::SessionContext,
}

async fn resolve_session(
    parts: &mut Parts,
    state: &SharedState,
) -> Result<ResolvedSession, AuthError> {
    if let Some(session) = parts.extensions.get::<ResolvedSession>() {
        return Ok(session.clone());
    }
    // Faza 49: `Token=cookie` from the web app stands for its cookie.
    let header_token = match token_from_header(parts) {
        Some(sent) => Some(crate::web_session::resolve(sent, &parts.headers).ok_or(AuthError::MissingToken)?),
        None => None,
    };
    // Faza 49 (SEC-004): only to read. A `DELETE` or `POST` to the same
    // address needs the header, whatever is in the URL or the cookie.
    let reads = matches!(parts.method, axum::http::Method::GET | axum::http::Method::HEAD);
    let image = header_token.is_none() && reads && is_image_path(parts.uri.path());
    // Faza 37: the web panel's `<img>`/`<audio>` send its session cookie
    // (same origin, `SameSite=Lax`), so its addresses no longer carry the
    // session token (which ended up in the browser history and proxy logs).
    // `?token=` keeps working for older pages and other clients.
    let query_token = if image { token_from_query(parts.uri.query()).or_else(|| crate::web_session::token_from_cookie(&parts.headers)) } else { None };
    if header_token.is_none() && query_token.is_none() {
        return Err(AuthError::MissingToken);
    }
    let pool = state.pool().ok_or(AuthError::ServerNotReady)?;

    // Faza 37: a media token in the URL of an image or media file.
    if let Some(media) = query_token.as_deref().filter(|t| t.starts_with(lisek_auth::MEDIA_TOKEN_PREFIX)) {
        let session_id = lisek_auth::verify_media_token(&state.media_key, media, chrono::Utc::now().timestamp()).ok_or(AuthError::InvalidToken)?;
        let token_hash = lisek_db::devices::token_hash_of_session(&pool, uuid::Uuid::from_bytes(session_id))
            .await
            .map_err(|_| AuthError::Internal)?
            .ok_or(AuthError::InvalidToken)?;
        return resolve_hash(parts, state, &pool, token_hash, false).await;
    }
    let token = header_token.or(query_token).ok_or(AuthError::MissingToken)?;
    resolve_hash(parts, state, &pool, lisek_auth::hash_session_token(&token), true).await
}

async fn resolve_hash(parts: &mut Parts, state: &SharedState, pool: &lisek_db::PgPool, token_hash: String, touch: bool) -> Result<ResolvedSession, AuthError> {
    let (user, access, context) = lisek_db::access::find_session_context(pool, &token_hash)
        .await
        .map_err(|_| AuthError::Internal)?
        .ok_or(AuthError::InvalidToken)?;
    // Online status in the admin user list (at most one write a minute),
    // and what the device reports now (an app updated in place).
    if touch && state.presence.due(&token_hash) {
        let pool = pool.clone();
        let hash = token_hash.clone();
        let headers = parts.headers.clone();
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
        tokio::spawn(async move {
            if let Err(e) = lisek_db::profiles::touch_session(&pool, &hash).await {
                tracing::debug!(error = %e, "marking session as seen failed");
            }
            let identity = crate::clients::identify(&headers, lisek_telemetry::identity::Declared::default());
            let full = lisek_db::devices::client_settings(&pool).await.map(|s| s.store_full_ip).unwrap_or(false);
            let ip = match peer {
                Some(peer) => Some(crate::clients::client_ip(&pool, peer, &headers).await),
                None => None,
            };
            let info = crate::clients::device_info(&identity, ip, full);
            if let Err(e) = lisek_db::devices::touch_device(&pool, &hash, &info).await {
                tracing::debug!(error = %e, "updating the device failed");
            }
        });
    }

    // Faza 42: the account on the request's log span (`request_id.rs`).
    crate::request_id::record_user(user.id);
    let session = ResolvedSession {
        user,
        token_hash,
        access,
        context,
    };
    parts.extensions.insert(session.clone());
    Ok(session)
}

impl axum::extract::FromRequestParts<SharedState> for SessionUser {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &SharedState) -> Result<Self, Self::Rejection> {
        let ResolvedSession { user, token_hash, .. } = resolve_session(parts, state).await?;
        Ok(SessionUser { user, token_hash })
    }
}

impl axum::extract::FromRequestParts<SharedState> for AuthUser {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &SharedState) -> Result<Self, Self::Rejection> {
        let ResolvedSession {
            user,
            token_hash,
            access,
            context,
        } = resolve_session(parts, state).await?;
        if user.must_change_password {
            return Err(AuthError::PasswordChangeRequired);
        }
        Ok(AuthUser {
            user,
            token_hash,
            access,
            session_id: context.session_id,
            device: context.device_ref,
            app: context.app,
            app_version: context.app_version,
        })
    }
}

impl axum::extract::FromRequestParts<SharedState> for AdminUser {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &SharedState) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if !user.user.is_admin {
            return Err(AuthError::AdminRequired);
        }
        Ok(AdminUser(user))
    }
}

/// Pulls the `Token=` value out of `LisekMovie Token=..., Client=..., ...`.
/// Permissive on purpose: pairs in any order, optional double-quotes around
/// a value, case-insensitive key names — real clients (and header-editing
/// humans debugging with curl) shouldn't have to match one exact layout.
fn parse_token(header_value: &str) -> Option<&str> {
    let rest = header_value.strip_prefix("LisekMovie ")?.trim_start();
    rest.split(',').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("token")
            .then(|| value.trim().trim_matches('"')).filter(|value| !value.is_empty())
    })
}

/// The normal path: every JSON API call sends the token in `Authorization`
/// (see this module's own doc comment for why a header, not a cookie).
fn token_from_header(parts: &Parts) -> Option<String> {
    let header_value = parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())?;
    parse_token(header_value).map(str::to_owned)
}

/// The one exception: an `<img src>` (or any other browser-native resource
/// fetch) can't attach a custom header, so the two image-serving routes in
/// `media.rs` are reachable this way too — `?token=...`, checked only once
/// the header above is absent, so every JSON endpoint's behavior is
/// unchanged. Safe to parse with a plain `&`/`=` split and no percent-
/// decoding: `lisek_auth::generate_session_token` only ever produces
/// URL-safe-base64 characters (`[A-Za-z0-9_-]`), none of which a query
/// string would ever need to escape.
fn token_from_query(query: Option<&str>) -> Option<String> {
    query?.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == "token" && !value.is_empty()).then(|| value.to_owned())
    })
}

fn is_image_path(path: &str) -> bool {
    let segments: Vec<_> = path.split('/').collect();
    let media = segments.len() >= 5 && segments[1] == "api" && segments[2] == "media";
    let collection = segments.len() == 5 && segments[1] == "api" && segments[2] == "collections";
    let person = segments.len() == 5 && segments[1] == "api" && segments[2] == "people";
    let avatar = segments.len() == 5 && segments[1] == "api" && segments[2] == "users" && segments[4] == "avatar";
    let channel_logo = segments.len() == 6
        && segments[1] == "api"
        && matches!(segments[2], "livetv" | "tv")
        && segments[3] == "channels"
        && segments[5] == "logo";
    // Faza 38: Lisie Oko's frame of a round (an `<img>`; the address is a
    // one-use random token of the player's own game).
    let game_frame = segments.len() == 6 && segments[1] == "api" && segments[2] == "games" && segments[3] == "lisie-oko" && segments[4] == "frame";
    // `/api/media/{id}/poster|backdrop|logo`, the trickplay sprite
    // sheets `/api/media/{id}/trickplay/{n}` (CSS backgrounds), chapter
    // thumbnails `/api/media/{id}/chapters/{n}/image`,
    // `/api/collections/{id}/poster|backdrop` and `/api/people/{id}/image`.
    (media && segments.len() == 5 && matches!(segments[4], "poster" | "backdrop" | "logo"))
        || (media && segments.len() == 6 && segments[4] == "trickplay")
        || (media && segments.len() == 7 && segments[4] == "chapters" && segments[6] == "image")
        || (media && segments.len() == 7 && segments[4] == "seasons" && segments[6] == "poster")
        || (media && segments.len() == 5 && segments[4] == "thumb")
        || (collection && matches!(segments[4], "poster" | "backdrop"))
        || (person && segments[4] == "image")
        || avatar
        || channel_logo
        || game_frame
        || media_file_path(&segments)
}

/// Faza 28: audio, covers and book files an `<audio>`, `<img>` or a
/// reader fetches without headers: `/api/music/tracks/{id}/stream`,
/// `/api/music/albums/{id}/cover`, `/api/audiobooks/files/{id}/stream`,
/// `/api/audiobooks/books/{id}/cover`, `/api/ebooks/books/{id}/cover`,
/// `/api/ebooks/files/{id}/{content|download|epub|page/{n}}`.
fn media_file_path(segments: &[&str]) -> bool {
    if segments.len() < 6 || segments[1] != "api" {
        return false;
    }
    match (segments[2], segments[3], segments.len()) {
        ("music", "tracks", 6) => segments[5] == "stream",
        ("music", "albums", 6) => segments[5] == "cover",
        ("audiobooks", "files", 6) => segments[5] == "stream",
        ("audiobooks", "books", 6) => segments[5] == "cover",
        ("ebooks", "books", 6) => segments[5] == "cover",
        ("ebooks", "files", 6) => matches!(segments[5], "content" | "download" | "epub"),
        ("ebooks", "files", 7) => segments[5] == "page",
        _ => false,
    }
}

#[derive(Debug)]
pub enum AuthError {
    PasswordChangeRequired,
    AdminRequired,
    /// Carries how long until the limit window ends.
    TooManyAttempts(std::time::Duration),
    MissingToken,
    InvalidToken,
    InvalidCredentials,
    /// Faza 37.
    DeviceBlocked,
    ClientUpdateRequired(Box<crate::clients::VersionVerdict>),
    InvalidRefreshToken,
    RefreshTokenReused,
    SessionExpired,
    DeviceCodeExpired,
    /// A user code that is wrong or no longer pending.
    InvalidCode,
    ServerNotReady,
    Internal,
    /// Faza 52: a known API key that may not do this.
    ApiKey(crate::api_keys::KeyRefusal),
}

/// The texts of every error code the API sends (English, Polish). Clients
/// translate by `error_code`; `message_pl` is ready to show as it is.
pub fn messages(code: &str) -> (&'static str, &'static str) {
    match code {
        "too_many_attempts" => ("Too many failed sign-in attempts. Try again later.", "Zbyt wiele nieudanych prób logowania. Spróbuj ponownie później."),
        "account_locked" => ("Signing in is locked for a while after repeated failures.", "Logowanie jest chwilowo zablokowane po wielu nieudanych próbach. Spróbuj ponownie później."),
        "password_change_required" => ("Set your own password before using the application.", "Ustaw własne hasło, zanim zaczniesz korzystać z aplikacji."),
        "admin_required" => ("This account is not an administrator.", "To konto nie jest kontem administratora."),
        "missing_token" => ("Authentication is required.", "Wymagane jest zalogowanie."),
        "invalid_token" => ("This session is invalid or has expired.", "Sesja wygasła lub jest nieprawidłowa. Zaloguj się ponownie."),
        "invalid_credentials" => ("Incorrect username or password.", "Nieprawidłowa nazwa użytkownika lub hasło."),
        "device_blocked" => ("An administrator blocked this device.", "Administrator zablokował to urządzenie."),
        "client_update_required" => ("This version of the app is no longer supported. Update it.", "Ta wersja aplikacji nie jest już obsługiwana. Zaktualizuj aplikację."),
        "invalid_refresh_token" => ("The session cannot be renewed. Sign in again.", "Nie można odnowić sesji. Zaloguj się ponownie."),
        "refresh_token_reused" => ("This session was used elsewhere and has been signed out for safety.", "Sesja została użyta w innym miejscu i dla bezpieczeństwa została wylogowana. Zaloguj się ponownie."),
        "session_expired" => ("The session has expired. Sign in again.", "Sesja wygasła. Zaloguj się ponownie."),
        "expired_token" => ("The code has expired. Start again.", "Kod wygasł. Zacznij od nowa."),
        "authorization_pending" => ("Waiting for the code to be approved.", "Czekamy na zatwierdzenie kodu."),
        "slow_down" => ("Asking too often; wait longer between checks.", "Zbyt częste zapytania; odczekaj dłużej."),
        "access_denied" => ("The sign-in was declined.", "Logowanie zostało odrzucone."),
        "invalid_code" => ("This code is wrong or has expired.", "Ten kod jest błędny albo wygasł."),
        "server_not_ready" => ("The server isn't fully configured yet.", "Serwer nie jest jeszcze skonfigurowany."),
        "not_found" => ("Not found.", "Nie znaleziono."),
        "method_not_allowed" => ("This method is not allowed here.", "Ta metoda nie jest tu dozwolona."),
        "bad_request" => ("The request is invalid.", "Nieprawidłowe żądanie."),
        "unauthorized" => ("Authentication is required.", "Wymagane jest zalogowanie."),
        "forbidden" => ("Access denied.", "Brak dostępu."),
        "payload_too_large" => ("The request is too large.", "Żądanie jest zbyt duże."),
        "unsupported_media_type" => ("Unsupported content type.", "Nieobsługiwany typ danych."),
        "rate_limited" => ("Too many requests. Try again later.", "Zbyt wiele żądań. Spróbuj ponownie później."),
        "service_unavailable" => ("The server is not available right now.", "Serwer jest teraz niedostępny."),
        "missing_api_key" => ("Send an API key in the X-Lisek-Api-Key header.", "Podaj klucz API w nagłówku X-Lisek-Api-Key."),
        "invalid_api_key" => ("This API key is unknown or was revoked.", "Ten klucz API jest nieznany albo został unieważniony."),
        "api_key_expired" => ("This API key has expired.", "Ten klucz API wygasł."),
        "ip_not_allowed" => ("This API key does not work from this address.", "Ten klucz API nie działa z tego adresu."),
        "missing_scope" => ("This API key does not have the scope this address needs.", "Ten klucz API nie ma zakresu potrzebnego do tego adresu."),
        "api_key_limited" => ("This scope cannot honour the key's libraries or age limit.", "Ten zakres nie może uwzględnić ograniczenia bibliotek lub wieku tego klucza."),
        "invalid_cursor" => ("The cursor is not one this server gave out.", "To nie jest kursor wydany przez ten serwer."),
        "cursor_expired" => ("The cursor is older than the events kept. Ask without a cursor for the current one, or with since_time.", "Kursor jest starszy niż przechowywane zdarzenia. Zapytaj bez kursora o aktualny albo podaj since_time."),
        "too_many_streams" => ("This API key has too many open event streams.", "Ten klucz API ma za dużo otwartych strumieni zdarzeń."),
        "invalid_type" => ("Unknown type.", "Nieznany typ."),
        "invalid_library" => ("Unknown library.", "Nieznana biblioteka."),
        "invalid_period" => ("Unknown period.", "Nieznany okres."),
        "device_not_found" => ("No such device.", "Nie ma takiego urządzenia."),
        "session_not_found" => ("No such session.", "Nie ma takiej sesji."),
        _ => ("Something went wrong.", "Coś poszło nie tak."),
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct ErrorBody {
    pub error_code: String,
    /// English, for logs and old clients.
    pub message: String,
    /// Polish, ready to show (Faza 37).
    pub message_pl: String,
    /// Seconds to wait (rate limits, lockouts); also in `Retry-After`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<u64>,
}

/// The uniform error answer: `{error_code, message, message_pl, retry_after?}`.
pub fn error_body(status: StatusCode, code: &str, retry_after: Option<std::time::Duration>) -> Response {
    let (en, pl) = messages(code);
    let retry = retry_after.map(|r| r.as_secs().max(1));
    let body = Json(ErrorBody { error_code: code.to_owned(), message: en.to_owned(), message_pl: pl.to_owned(), retry_after: retry });
    match retry {
        Some(seconds) => (status, [(header::RETRY_AFTER, seconds.to_string())], body).into_response(),
        None => (status, body).into_response(),
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let (status, code, retry) = match self {
            AuthError::TooManyAttempts(r) => (StatusCode::TOO_MANY_REQUESTS, "too_many_attempts", Some(r)),
            AuthError::PasswordChangeRequired => (StatusCode::FORBIDDEN, "password_change_required", None),
            AuthError::AdminRequired => (StatusCode::FORBIDDEN, "admin_required", None),
            AuthError::MissingToken => (StatusCode::UNAUTHORIZED, "missing_token", None),
            AuthError::InvalidToken => (StatusCode::UNAUTHORIZED, "invalid_token", None),
            AuthError::InvalidCredentials => (StatusCode::UNAUTHORIZED, "invalid_credentials", None),
            AuthError::DeviceBlocked => (StatusCode::FORBIDDEN, "device_blocked", None),
            AuthError::ClientUpdateRequired(verdict) => {
                let (en, pl) = messages("client_update_required");
                let body = serde_json::json!({
                    "error_code": "client_update_required",
                    "message": en,
                    "message_pl": verdict.message.clone().unwrap_or_else(|| pl.to_owned()),
                    "min_version": verdict.min_version,
                    "update_url": verdict.update_url,
                });
                return (StatusCode::UPGRADE_REQUIRED, Json(body)).into_response();
            }
            AuthError::InvalidRefreshToken => (StatusCode::UNAUTHORIZED, "invalid_refresh_token", None),
            AuthError::RefreshTokenReused => (StatusCode::UNAUTHORIZED, "refresh_token_reused", None),
            AuthError::SessionExpired => (StatusCode::UNAUTHORIZED, "session_expired", None),
            AuthError::DeviceCodeExpired => (StatusCode::BAD_REQUEST, "expired_token", None),
            AuthError::InvalidCode => (StatusCode::NOT_FOUND, "invalid_code", None),
            AuthError::ServerNotReady => (StatusCode::SERVICE_UNAVAILABLE, "server_not_ready", None),
            AuthError::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error", None),
            AuthError::ApiKey(refusal) => {
                use crate::api_keys::KeyRefusal;
                match refusal {
                    KeyRefusal::Expired => (StatusCode::UNAUTHORIZED, "api_key_expired", None),
                    KeyRefusal::Address => (StatusCode::FORBIDDEN, "ip_not_allowed", None),
                    KeyRefusal::RateLimited(wait) => (StatusCode::TOO_MANY_REQUESTS, "rate_limited", Some(wait)),
                    KeyRefusal::Scope => (StatusCode::FORBIDDEN, "missing_scope", None),
                    KeyRefusal::Limited => (StatusCode::FORBIDDEN, "api_key_limited", None),
                }
            }
        };
        error_body(status, code, retry)
    }
}

pub type AuthReply = ([(axum::http::HeaderName,&'static str);1],Json<LoginResponse>);
pub fn no_store(body:LoginResponse)->AuthReply { ([(axum::http::header::CACHE_CONTROL,"no-store")],Json(body)) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_token_alone() {
        assert_eq!(parse_token("LisekMovie Token=abc123"), Some("abc123"));
    }

    #[test]
    fn parses_token_among_other_fields_in_any_order() {
        assert_eq!(
            parse_token("LisekMovie Client=web, DeviceId=xyz, Token=abc123, Device=Browser"),
            Some("abc123")
        );
    }

    #[test]
    fn accepts_quoted_values() {
        assert_eq!(
            parse_token(r#"LisekMovie Client="web", Token="abc123""#),
            Some("abc123")
        );
    }

    #[test]
    fn rejects_missing_token_or_wrong_scheme() {
        assert_eq!(parse_token("LisekMovie Client=web"), None);
        assert_eq!(parse_token("Bearer abc123"), None);
        assert_eq!(parse_token(""), None);
    }

    #[test]
    fn query_token_reads_the_token_param() {
        assert_eq!(
            token_from_query(Some("token=abc123")),
            Some("abc123".to_string())
        );
    }

    #[test]
    fn query_token_finds_it_among_other_params_in_any_order() {
        assert_eq!(
            token_from_query(Some("size=w500&token=abc123&v=2")),
            Some("abc123".to_string())
        );
    }

    #[test]
    fn the_web_cookie_is_read_for_images() {
        let mut h = HeaderMap::new();
        h.append(header::COOKIE, "theme=dark; lisek_session=abc_DEF-123; other=1".parse().unwrap());
        assert_eq!(crate::web_session::token_from_cookie(&h).as_deref(), Some("abc_DEF-123"));
        let mut h = HeaderMap::new();
        h.append(header::COOKIE, "lisek_session=; x=1".parse().unwrap());
        assert_eq!(crate::web_session::token_from_cookie(&h), None, "an empty cookie is no token");
        let mut h = HeaderMap::new();
        h.append(header::COOKIE, "lisek_session=a%22b".parse().unwrap());
        assert_eq!(crate::web_session::token_from_cookie(&h), None, "only token characters");
        assert_eq!(crate::web_session::token_from_cookie(&HeaderMap::new()), None);
    }

    #[test]
    fn query_token_rejects_missing_or_empty() {
        assert_eq!(token_from_query(None), None);
        assert_eq!(token_from_query(Some("")), None);
        assert_eq!(token_from_query(Some("size=w500")), None);
        assert_eq!(token_from_query(Some("token=")), None);
    }

    #[test]
    fn query_tokens_only_for_images_and_trickplay_sheets() {
        let id = "/api/media/0b7d9c2e-0000-0000-0000-000000000000";
        assert!(is_image_path(&format!("{id}/poster")));
        assert!(is_image_path(&format!("{id}/trickplay/3")));
        assert!(!is_image_path(&format!("{id}/trickplay")), "the manifest is JSON, read with the header");
        assert!(is_image_path(&format!("{id}/chapters/4/image")));
        assert!(is_image_path(&format!("{id}/seasons/1/poster")));
        assert!(is_image_path(&format!("{id}/thumb")));
        assert!(!is_image_path(&format!("{id}/seasons/1/episodes")), "the episode list is JSON");
        assert!(!is_image_path(&format!("{id}/details")), "details are JSON");
        assert!(!is_image_path(&format!("{id}/next")));
        assert!(!is_image_path("/api/libraries"));
        assert!(is_image_path("/api/games/lisie-oko/frame/abc"), "Lisie Oko's frame is an <img>");
        assert!(!is_image_path("/api/games/lisie-oko/sessions/abc"), "a game session is JSON");
        let collection = "/api/collections/0b7d9c2e-0000-0000-0000-000000000000";
        assert!(is_image_path(&format!("{collection}/poster")));
        assert!(is_image_path(&format!("{collection}/backdrop")));
        assert!(!is_image_path(collection), "the collection itself is JSON");
        let person = "/api/people/0b7d9c2e-0000-0000-0000-000000000000";
        assert!(is_image_path(&format!("{person}/image")));
        assert!(!is_image_path(person), "the person page is JSON");
    }
}
