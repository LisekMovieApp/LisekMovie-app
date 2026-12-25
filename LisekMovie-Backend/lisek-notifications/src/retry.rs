//! When to try again after a failed delivery.

use std::time::Duration;

/// Attempts before a delivery is given up.
pub const ATTEMPTS: i32 = 8;
/// A delivery older than this is given up too.
pub const LIFETIME: Duration = Duration::from_secs(24 * 3600);
/// The longest pause a service may ask for.
const LONGEST: Duration = Duration::from_secs(3600);

/// What an answer means for the delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Delivered,
    /// Try again; `Some`: not before the service said so.
    Later(Option<Duration>),
    /// The same message will never be accepted.
    Refused,
    /// The address, the token or the chat is wrong or gone: nothing will be
    /// accepted until the administrator changes the target.
    TargetGone,
}

/// The outcome of an answer with a status code.
pub fn judge(status: u16, retry_after: Option<Duration>) -> Outcome {
    match status {
        200..=299 => Outcome::Delivered,
        429 => Outcome::Later(Some(retry_after.unwrap_or(Duration::from_secs(30)).min(LONGEST))),
        408 | 425 | 500..=599 => Outcome::Later(retry_after.map(|r| r.min(LONGEST))),
        401 | 403 | 404 | 410 => Outcome::TargetGone,
        // About this one message. (Telegram's 400 "chat not found" is about
        // the target: `chat_gone` reads its text.)
        _ => Outcome::Refused,
    }
}

/// Telegram's 400s that are about the chat, not the message.
pub fn chat_gone(description: &str) -> bool {
    let d = description.to_lowercase();
    ["chat not found", "thread not found", "topic_closed", "not enough rights", "chat_write_forbidden", "have no rights"].iter().any(|t| d.contains(t))
}

/// `Retry-After` in seconds (also Discord's fractions), or Telegram's
/// `parameters.retry_after` in the body.
pub fn retry_after(header: Option<&str>, body: &[u8]) -> Option<Duration> {
    let seconds = |v: f64| (v.is_finite() && v >= 0.0).then(|| Duration::from_secs_f64(v.min(86_400.0)));
    if let Some(v) = header.and_then(|h| h.trim().parse::<f64>().ok()) {
        return seconds(v);
    }
    let json: serde_json::Value = serde_json::from_slice(body).ok()?;
    seconds(json["parameters"]["retry_after"].as_f64().or(json["retry_after"].as_f64())?)
}

/// The pause before attempt `n + 1` (`n` failed so far): 30 s doubling up to
/// an hour, moved by up to a quarter so that targets do not all come back at
/// the same second. `jitter` is 0–1.
pub fn backoff(failed: i32, jitter: f64) -> Duration {
    let base = 30.0 * f64::from(1u32 << failed.clamp(1, 8).saturating_sub(1));
    Duration::from_secs_f64((base * (0.875 + 0.25 * jitter.clamp(0.0, 1.0))).min(LONGEST.as_secs_f64()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_grow_and_stay_apart() {
        assert_eq!(backoff(1, 0.5), Duration::from_secs(30));
        assert_eq!(backoff(2, 0.5), Duration::from_secs(60));
        assert_eq!(backoff(4, 0.5), Duration::from_secs(240));
        assert!(backoff(1, 0.0) < backoff(1, 1.0));
        assert_eq!(backoff(50, 1.0), Duration::from_secs(3600));
        // Every attempt fits into the lifetime of a delivery.
        let total: f64 = (1..ATTEMPTS).map(|n| backoff(n, 1.0).as_secs_f64()).sum();
        assert!(total < LIFETIME.as_secs_f64(), "{total}");
    }

    #[test]
    fn answers_are_judged() {
        assert_eq!(judge(204, None), Outcome::Delivered);
        assert_eq!(judge(429, Some(Duration::from_secs(5))), Outcome::Later(Some(Duration::from_secs(5))));
        assert_eq!(judge(429, None), Outcome::Later(Some(Duration::from_secs(30))));
        assert_eq!(judge(503, None), Outcome::Later(None));
        assert_eq!(judge(400, None), Outcome::Refused);
        for gone in [401, 403, 404, 410] {
            assert_eq!(judge(gone, None), Outcome::TargetGone);
        }
        assert!(chat_gone("Bad Request: chat not found") && !chat_gone("Bad Request: can't parse entities"));
    }

    #[test]
    fn the_wait_a_service_asks_for() {
        assert_eq!(retry_after(Some("12"), b""), Some(Duration::from_secs(12)));
        assert_eq!(retry_after(Some("0.25"), b""), Some(Duration::from_millis(250)));
        assert_eq!(retry_after(None, br#"{"ok":false,"parameters":{"retry_after":35}}"#), Some(Duration::from_secs(35)));
        assert_eq!(retry_after(None, br#"{"message":"rate limited","retry_after":1.5}"#), Some(Duration::from_millis(1500)));
        assert_eq!(retry_after(Some("Wed, 21 Oct 2026 07:28:00 GMT"), b"x"), None);
        assert_eq!(retry_after(Some("-5"), b""), None);
    }
}
