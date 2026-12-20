//! Faza 43: remote control of the apps from the administrator's panel.
//!
//! The channel is the notification socket (`browser_notifications.rs`): an
//! app says in its first frame which commands it can carry out
//! (`remote: ["pause", "message", ...]`); apps that do not say anything
//! (every app before Faza 43) get no commands, and the panel shows that.
//!
//! - The server keeps, in memory, every open socket: its login session, its
//!   account, its commands and a channel to it (`Remote`).
//! - A command goes to the socket as
//!   `{"type":"remote_command","v":1,"id":"<uuid>","command":"pause",...}`; the
//!   app answers `{"type":"remote_ack","id":"<uuid>","ok":true,"state":"paused"}`.
//! - The panel waits for the answer up to `ACK_TIMEOUT` and shows what the
//!   app said, never what it assumed ("no answer from the app" otherwise).
//! - A message for a session without an open socket waits up to `QUEUE_TTL`
//!   and is delivered when the app connects; every other command is live only.
//! - Commands are rate-limited per administrator; texts are cut and carry no
//!   markup; every command is written to the audit log.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

/// Version of the command frames.
pub const PROTOCOL: u32 = 1;
/// Every command the server knows (what an app may announce).
pub const COMMANDS: &[&str] = &["pause", "resume", "stop", "seek", "goto_home", "message", "reload"];
/// How long the panel waits for an app's answer.
pub const ACK_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a message waits for an app that is not connected.
pub const QUEUE_TTL: Duration = Duration::from_secs(10 * 60);
/// Commands an administrator may send in `RATE_WINDOW`.
pub const RATE_LIMIT: usize = 30;
pub const RATE_WINDOW: Duration = Duration::from_secs(60);
pub const TITLE_MAX: usize = 80;
pub const TEXT_MAX: usize = 500;
pub const NOTE_MAX: usize = 120;

/// An open socket.
struct Socket {
    session_id: Uuid,
    user_id: Uuid,
    commands: Vec<String>,
    app: Option<String>,
    connected_at: chrono::DateTime<chrono::Utc>,
    tx: mpsc::Sender<String>,
}

struct Queued {
    session_id: Uuid,
    frame: String,
    until: Instant,
}

/// What became of a command for one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The app did it.
    Ok,
    /// The app tried and could not (nothing playing, ...).
    Failed,
    /// This version of the app does not know the command.
    Unsupported,
    /// No answer in `ACK_TIMEOUT`.
    Timeout,
    /// Not connected: the message waits (`QUEUE_TTL`).
    Queued,
    /// Not connected: live commands cannot wait.
    Offline,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Delivery {
    pub session_id: Uuid,
    pub outcome: Outcome,
    /// What the app reported after it (`paused`, `playing`, `home`...).
    pub state: Option<String>,
    pub error: Option<String>,
}

/// An app's answer.
#[derive(Debug, Clone, Deserialize)]
pub struct Ack {
    pub id: Uuid,
    #[serde(default)]
    pub ok: bool,
    pub state: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Remote {
    sockets: Mutex<HashMap<u64, Socket>>,
    next: AtomicU64,
    waiting: Mutex<HashMap<(Uuid, Uuid), oneshot::Sender<Ack>>>,
    queue: Mutex<Vec<Queued>>,
    sent: Mutex<HashMap<Uuid, VecDeque<Instant>>>,
}

/// A connected app as the panel sees it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Connected {
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub commands: Vec<String>,
    pub app: Option<String>,
    pub connected_at: chrono::DateTime<chrono::Utc>,
}

/// Keeps a socket registered while it lives.
pub struct Registration<'a> {
    remote: &'a Remote,
    key: u64,
    session_id: Uuid,
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        if let Ok(mut sockets) = self.remote.sockets.lock() {
            sockets.remove(&self.key);
        }
        // Commands still waiting for this socket's answer cannot get one now.
        if let Ok(mut waiting) = self.remote.waiting.lock() {
            waiting.retain(|(session, _), _| *session != self.session_id || self.remote.is_connected(*session));
        }
    }
}

/// The commands an app announced, known ones only, each once.
pub fn known_commands(announced: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in announced.iter().take(32) {
        if COMMANDS.contains(&c.as_str()) && !out.contains(c) {
            out.push(c.clone());
        }
    }
    out
}

/// Plain text for a message: no control characters (new lines stay), no
/// `<` or `>` (no markup, whatever the app does with it), trimmed, cut to
/// `max` characters.
pub fn clean_text(text: &str, max: usize) -> String {
    let cleaned: String =
        text.chars().filter(|c| (*c == '\n' || !c.is_control()) && *c != '<' && *c != '>').collect();
    cleaned.trim().chars().take(max).collect::<String>().trim_end().to_owned()
}

impl Remote {
    /// Registers an open socket; its frames come out of the returned receiver.
    /// Messages queued for its session are sent at once.
    pub fn register(
        &self,
        session_id: Uuid,
        user_id: Uuid,
        commands: Vec<String>,
        app: Option<String>,
    ) -> (Registration<'_>, mpsc::Receiver<String>) {
        let (tx, rx) = mpsc::channel(32);
        let key = self.next.fetch_add(1, Ordering::Relaxed);
        let queued: Vec<String> = match self.queue.lock() {
            Ok(mut queue) => {
                let now = Instant::now();
                queue.retain(|q| q.until > now);
                let (mine, rest): (Vec<Queued>, Vec<Queued>) = queue.drain(..).partition(|q| q.session_id == session_id);
                *queue = rest;
                mine.into_iter().map(|q| q.frame).collect()
            }
            Err(_) => Vec::new(),
        };
        let can_message = commands.iter().any(|c| c == "message");
        for frame in queued {
            if can_message {
                let _ = tx.try_send(frame);
            }
        }
        if let Ok(mut sockets) = self.sockets.lock() {
            sockets.insert(key, Socket { session_id, user_id, commands, app, connected_at: chrono::Utc::now(), tx });
        }
        (Registration { remote: self, key, session_id }, rx)
    }

    pub fn is_connected(&self, session_id: Uuid) -> bool {
        self.sockets.lock().map(|s| s.values().any(|x| x.session_id == session_id)).unwrap_or(false)
    }

    /// Every open socket (one session can have several: two tabs).
    pub fn connected(&self) -> Vec<Connected> {
        let Ok(sockets) = self.sockets.lock() else { return Vec::new() };
        let mut by_session: HashMap<Uuid, Connected> = HashMap::new();
        for s in sockets.values() {
            let entry = by_session.entry(s.session_id).or_insert_with(|| Connected {
                session_id: s.session_id,
                user_id: s.user_id,
                commands: Vec::new(),
                app: s.app.clone(),
                connected_at: s.connected_at,
            });
            for c in &s.commands {
                if !entry.commands.contains(c) {
                    entry.commands.push(c.clone());
                }
            }
            entry.connected_at = entry.connected_at.min(s.connected_at);
        }
        by_session.into_values().collect()
    }

    /// Sessions of an account (or of everybody) with an open socket.
    pub fn sessions_of(&self, user_id: Option<Uuid>) -> Vec<Uuid> {
        let mut out: Vec<Uuid> = self.connected().into_iter().filter(|c| user_id.is_none_or(|u| u == c.user_id)).map(|c| c.session_id).collect();
        out.sort();
        out
    }

    /// An app's answer (from its socket); ignored unless a command waits for it.
    pub fn acknowledge(&self, session_id: Uuid, ack: Ack) {
        let sender = self.waiting.lock().ok().and_then(|mut w| w.remove(&(session_id, ack.id)));
        if let Some(sender) = sender {
            let _ = sender.send(ack);
        }
    }

    /// One more command of `admin`, unless over the limit.
    pub fn allow(&self, admin: Uuid) -> bool {
        let Ok(mut sent) = self.sent.lock() else { return false };
        let now = Instant::now();
        let times = sent.entry(admin).or_default();
        while times.front().is_some_and(|t| now.duration_since(*t) > RATE_WINDOW) {
            times.pop_front();
        }
        if times.len() >= RATE_LIMIT {
            return false;
        }
        times.push_back(now);
        true
    }

    /// Sends `command` (a JSON object with `command` and its parameters) to
    /// every socket of `session_id` and waits for the first answer.
    pub async fn send(&self, session_id: Uuid, id: Uuid, command: &serde_json::Value, wait: Duration) -> Delivery {
        let name = command.get("command").and_then(|c| c.as_str()).unwrap_or_default().to_owned();
        let mut frame = command.clone();
        if let Some(object) = frame.as_object_mut() {
            object.insert("type".into(), "remote_command".into());
            object.insert("v".into(), PROTOCOL.into());
            object.insert("id".into(), id.to_string().into());
        }
        let text = frame.to_string();
        let targets: Vec<(mpsc::Sender<String>, bool)> = self
            .sockets
            .lock()
            .map(|s| s.values().filter(|x| x.session_id == session_id).map(|x| (x.tx.clone(), x.commands.contains(&name))).collect())
            .unwrap_or_default();
        let delivery = |outcome, state: Option<String>, error: Option<String>| Delivery { session_id, outcome, state, error };
        if targets.is_empty() {
            if name == "message" {
                if let Ok(mut queue) = self.queue.lock()
                    && queue.len() < 1000
                {
                    queue.push(Queued { session_id, frame: text, until: Instant::now() + QUEUE_TTL });
                }
                return delivery(Outcome::Queued, None, None);
            }
            return delivery(Outcome::Offline, None, None);
        }
        let able: Vec<mpsc::Sender<String>> = targets.into_iter().filter(|(_, can)| *can).map(|(tx, _)| tx).collect();
        if able.is_empty() {
            return delivery(Outcome::Unsupported, None, None);
        }
        let (tx, rx) = oneshot::channel();
        if let Ok(mut waiting) = self.waiting.lock() {
            waiting.insert((session_id, id), tx);
        }
        let mut sent = false;
        for socket in able {
            sent |= socket.try_send(text.clone()).is_ok();
        }
        if !sent {
            self.forget(session_id, id);
            return delivery(Outcome::Offline, None, Some("socket_busy".into()));
        }
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(ack)) if ack.ok => delivery(Outcome::Ok, ack.state, None),
            Ok(Ok(ack)) if ack.error.as_deref() == Some("unsupported") => delivery(Outcome::Unsupported, ack.state, ack.error),
            Ok(Ok(ack)) => delivery(Outcome::Failed, ack.state, ack.error.map(|e| clean_text(&e, 64))),
            // The socket closed while waiting.
            Ok(Err(_)) => delivery(Outcome::Offline, None, None),
            Err(_) => {
                self.forget(session_id, id);
                delivery(Outcome::Timeout, None, None)
            }
        }
    }

    fn forget(&self, session_id: Uuid, id: Uuid) {
        if let Ok(mut waiting) = self.waiting.lock() {
            waiting.remove(&(session_id, id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pause() -> serde_json::Value {
        serde_json::json!({"command": "pause"})
    }

    #[test]
    fn texts_are_plain_and_short() {
        assert_eq!(clean_text("  <b>Uwaga</b>\u{7} serwer\n restart  ", 100), "bUwaga/b serwer\n restart");
        assert_eq!(clean_text("<script>alert(1)</script>", 100), "scriptalert(1)/script");
        assert_eq!(clean_text(&"x".repeat(900), TEXT_MAX).chars().count(), TEXT_MAX);
        assert_eq!(clean_text("Zażółć gęślą jaźń", 5), "Zażół");
        assert_eq!(known_commands(&["pause".into(), "fly".into(), "pause".into(), "message".into()]), vec!["pause", "message"]);
    }

    #[test]
    fn administrators_are_limited() {
        let remote = Remote::default();
        let admin = Uuid::new_v4();
        assert!((0..RATE_LIMIT).all(|_| remote.allow(admin)));
        assert!(!remote.allow(admin), "over the limit");
        assert!(remote.allow(Uuid::new_v4()), "per administrator");
    }

    #[tokio::test]
    async fn the_answer_decides_and_silence_is_a_timeout() {
        let remote = std::sync::Arc::new(Remote::default());
        let (session, user) = (Uuid::new_v4(), Uuid::new_v4());
        let (registration, mut rx) = remote.register(session, user, known_commands(&["pause".into(), "message".into()]), Some("web".into()));
        assert!(remote.is_connected(session));
        assert_eq!(remote.connected()[0].commands, vec!["pause", "message"]);

        // The app answers: ok with its state.
        let id = Uuid::new_v4();
        let waiter = {
            let remote = remote.clone();
            tokio::spawn(async move { remote.send(session, id, &pause(), ACK_TIMEOUT).await })
        };
        let frame: serde_json::Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!((frame["type"].as_str(), frame["v"].as_u64(), frame["command"].as_str()), (Some("remote_command"), Some(1), Some("pause")));
        assert_eq!(frame["id"].as_str(), Some(id.to_string().as_str()));
        remote.acknowledge(session, Ack { id, ok: true, state: Some("paused".into()), error: None });
        let d = waiter.await.unwrap();
        assert_eq!((d.outcome, d.state.as_deref()), (Outcome::Ok, Some("paused")));

        // An answer to another id changes nothing; silence is a timeout.
        remote.acknowledge(session, Ack { id: Uuid::new_v4(), ok: true, state: None, error: None });
        let d = remote.send(session, Uuid::new_v4(), &pause(), Duration::from_millis(50)).await;
        assert_eq!(d.outcome, Outcome::Timeout);
        let _ = rx.recv().await;

        // A failure and "unsupported" as the app says.
        let id = Uuid::new_v4();
        let waiter = {
            let remote = remote.clone();
            tokio::spawn(async move { remote.send(session, id, &pause(), ACK_TIMEOUT).await })
        };
        let _ = rx.recv().await;
        remote.acknowledge(session, Ack { id, ok: false, state: None, error: Some("nothing_playing".into()) });
        assert_eq!(waiter.await.unwrap().outcome, Outcome::Failed);

        // A command the app did not announce is never sent.
        let d = remote.send(session, Uuid::new_v4(), &serde_json::json!({"command": "seek", "seconds": 30}), ACK_TIMEOUT).await;
        assert_eq!(d.outcome, Outcome::Unsupported);
        assert!(rx.try_recv().is_err());

        // The session goes away: live commands are offline, messages wait for it.
        drop(registration);
        assert!(!remote.is_connected(session));
        assert_eq!(remote.send(session, Uuid::new_v4(), &pause(), ACK_TIMEOUT).await.outcome, Outcome::Offline);
        let message = serde_json::json!({"command": "message", "title": "Restart", "text": "Za 5 minut"});
        assert_eq!(remote.send(session, Uuid::new_v4(), &message, ACK_TIMEOUT).await.outcome, Outcome::Queued);
        let (_again, mut rx) = remote.register(session, user, vec!["message".into()], None);
        let frame: serde_json::Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!((frame["command"].as_str(), frame["title"].as_str()), (Some("message"), Some("Restart")));
        assert!(remote.queue.lock().unwrap().is_empty(), "delivered once");
    }

    #[tokio::test]
    async fn a_socket_closing_while_waiting_is_offline_not_a_hang() {
        let remote = std::sync::Arc::new(Remote::default());
        let session = Uuid::new_v4();
        let (registration, mut rx) = remote.register(session, Uuid::new_v4(), vec!["pause".into()], None);
        let id = Uuid::new_v4();
        let waiter = {
            let remote = remote.clone();
            tokio::spawn(async move { remote.send(session, id, &pause(), ACK_TIMEOUT).await })
        };
        let _ = rx.recv().await;
        let started = Instant::now();
        drop(registration);
        assert_eq!(waiter.await.unwrap().outcome, Outcome::Offline);
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
