//! Live browser notifications. Authentication is sent in the first frame, never in a URL.
use crate::state::{ServerEvent, SharedState};
use axum::{
    extract::{
        ConnectInfo, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::Response,
};
use std::{sync::Arc, sync::LazyLock, time::Duration};
use tokio::sync::{Semaphore, broadcast};

/// How often an open socket re-checks without an event (Faza 41; was 3 s).
pub const FALLBACK_TICK: Duration = Duration::from_secs(60);

// Faza 43: the web app keeps one socket per tab for remote control (was 128).
static CONNECTIONS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(512)));

#[utoipa::path(get,path="/api/notifications/socket",responses((status=101,description="WebSocket. First frame: JSON {token:string}. Server sends ready, then library_changed with items; administrators also receive scan_progress with the full scan job. Faza 37: new_device (a new device signed in to this account) and signed_out (this session was ended; the socket closes). Faza 43: the first frame may list `remote` commands the app carries out (and `app`); the server then sends remote_command frames ({v, id, command, ...}) and the app answers with remote_ack ({id, ok, state, error}); see docs/API_KLIENTOW.md, section 9. Requires an active login."),(status=403,description="a page of another site"),(status=503)))]
pub async fn socket(
    State(state): State<SharedState>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    let pending = crate::ws_gate::admit(&state, peer, &headers).await?;
    Ok(ws
        .max_message_size(4096)
        .max_frame_size(4096)
        .on_upgrade(move |socket| async move {
            run(socket, state, pending, headers).await;
        }))
}
async fn run(mut socket: WebSocket, state: SharedState, pending: crate::ws_gate::Pending, headers: HeaderMap) {
    let Some(pool) = state.pool() else {
        return;
    };
    let Ok(Some(Ok(Message::Text(text)))) =
        tokio::time::timeout(crate::ws_gate::FIRST_FRAME, socket.recv()).await
    else {
        return;
    };
    #[derive(serde::Deserialize)]
    struct Login {
        token: String,
        /// Faza 43: the remote commands this app carries out (`remote.rs`).
        #[serde(default)]
        remote: Vec<String>,
        #[serde(default)]
        app: Option<String>,
    }
    let Ok(login) = serde_json::from_str::<Login>(&text) else {
        return;
    };
    if login.token.is_empty() || login.token.len() > 1024 {
        return;
    }
    // Faza 49: the web app's token is in its cookie, sent with the handshake.
    let Some(token) = crate::web_session::resolve(login.token.clone(), &headers) else {
        return;
    };
    let hash = lisek_auth::hash_session_token(&token);
    let (mut is_admin, user_id) = match lisek_db::access::find_session(&pool, &hash).await {
        Ok(Some((user, _))) if !user.must_change_password => (user.is_admin, user.id),
        _ => return,
    };
    // Faza 49: a real place only for a signed-in socket.
    let Ok(_permit) = CONNECTIONS.clone().try_acquire_owned() else { return };
    drop(pending);
    // Faza 43: registered for remote commands while the socket lives.
    let session_id = match lisek_db::devices::session_context(&pool, &hash).await {
        Ok(Some(context)) => context.session_id,
        _ => return,
    };
    let app = login.app.as_deref().map(|a| crate::remote::clean_text(a, 32)).filter(|a| !a.is_empty());
    let (_registration, mut commands) = state.remote.register(session_id, user_id, crate::remote::known_commands(&login.remote), app);
    // Subscribed before "ready" so no event between the two is missed.
    let mut events = state.events.subscribe();
    let started = chrono::Utc::now();
    // Overlapping reads and a set also handle transactions committing out of sequence.
    let mut seen = std::collections::HashSet::new();
    if socket
        .send(Message::Text(
            serde_json::json!({"type":"ready"}).to_string().into(),
        ))
        .await
        .is_err()
    {
        return;
    }
    // Faza 41: new items and deleted sessions come as events (database
    // notices, `live_events.rs`); this slow tick only re-checks the role and
    // is the safety net if the notices stop. Was every 3 s: two database
    // queries per open tab every 3 s.
    let mut interval = tokio::time::interval(FALLBACK_TICK);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            incoming=socket.recv()=>match incoming {
                Some(Ok(Message::Ping(_)|Message::Pong(_)))=>{},
                // Faza 43: an app's answer to a remote command; other text is ignored.
                Some(Ok(Message::Text(text)))=>{
                    #[derive(serde::Deserialize)]
                    struct Frame { #[serde(rename = "type")] kind: String }
                    if serde_json::from_str::<Frame>(&text).is_ok_and(|f| f.kind == "remote_ack")
                        && let Ok(ack) = serde_json::from_str::<crate::remote::Ack>(&text)
                    {
                        state.remote.acknowledge(session_id, ack);
                    }
                },
                _=>break
            },
            command=commands.recv()=>match command {
                Some(frame)=>if socket.send(Message::Text(frame.into())).await.is_err(){break;},
                None=>break,
            },
            event=events.recv()=>match event {
                // Scan progress is admin-only; the role is re-read every tick below.
                Ok(ServerEvent::ScanProgress { .. }) if !is_admin => {}
                // Faza 42: new problem reports, for administrators only.
                Ok(ServerEvent::BugReport { .. }) if !is_admin => {}
                // Faza 37: only this account's devices; a revocation is
                // checked at once, so a signed-out app knows immediately.
                Ok(ServerEvent::NewDevice { user_id: owner, .. }) if owner != user_id => {}
                // Checked at once, as if the tick came now.
                Ok(ServerEvent::ItemsAdded) => interval.reset_immediately(),
                Ok(ServerEvent::SessionsRevoked { user_id: owner }) => {
                    if owner == user_id && !matches!(lisek_db::access::find_session(&pool, &hash).await, Ok(Some(_))) {
                        let _ = socket.send(Message::Text(serde_json::json!({"type":"signed_out"}).to_string().into())).await;
                        break;
                    }
                }
                Ok(event) => {
                    let Ok(text) = serde_json::to_string(&event) else { continue };
                    if socket.send(Message::Text(text.into())).await.is_err(){break;}
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _=interval.tick()=>{
                // Restrictions are re-read with the role: new items the
                // account may not see are never announced to it.
                let access = match lisek_db::access::find_session(&pool,&hash).await {
                    Ok(Some((user,access))) if !user.must_change_password => {is_admin = user.is_admin; access}
                    _ => {
                        let _ = socket.send(Message::Text(serde_json::json!({"type":"signed_out"}).to_string().into())).await;
                        break;
                    }
                };
                let Ok(events)=lisek_db::notifications::browser_events(&pool,started,&access).await else{break;};
                let present:std::collections::HashSet<_>=events.iter().map(|e|e.event_id).collect();
                seen.retain(|id|present.contains(id));
                let fresh:Vec<_>=events.into_iter().filter(|e|seen.insert(e.event_id)).collect();
                if !fresh.is_empty(){
                    let total=fresh.len();
                    let items:Vec<_>=fresh.into_iter().rev().take(3).collect();
                    let message=serde_json::json!({"type":"library_changed","items":items,"count":total});
                    if socket.send(Message::Text(message.to_string().into())).await.is_err(){break;}
                } else if socket.send(Message::Ping(Vec::new().into())).await.is_err(){break;}
            }
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}
