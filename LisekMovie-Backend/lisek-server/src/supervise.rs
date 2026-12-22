//! Faza 49 (RES-001): panics are logged like every other error, and the
//! long-running background loops start again after one.
//!
//! A panic used to go to stderr only: neither the log files nor the
//! administrator's error feed knew, and the loop it hit was gone until the
//! next restart of the server.

use std::cell::Cell;
use std::future::Future;
use std::time::{Duration, Instant};

tokio::task_local! {
    static TASK: &'static str;
}

thread_local! {
    static REPORTING: Cell<bool> = const { Cell::new(false) };
}

/// The first pause before a loop starts again; doubles up to `LONGEST`.
const FIRST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(300);
/// A loop that ran this long is healthy: counting starts afresh.
const HEALTHY: Duration = Duration::from_secs(600);
/// From this many restarts in a row on, the administrator is told.
const ALARM_AFTER: u32 = 3;
/// …and after this many the loop stays off.
const GIVE_UP_AFTER: u32 = 20;

/// Panics as `ERROR` lines (log files, error feed): where, what, which task.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        // A panic while a panic is being logged goes to stderr only.
        if REPORTING.with(|r| r.replace(true)) {
            eprintln!("{info}");
            return;
        }
        let task = TASK.try_with(|t| *t).unwrap_or("");
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let message = message(info.payload());
        let thread = std::thread::current().name().unwrap_or("?").to_owned();
        if matches!(std::env::var("RUST_BACKTRACE").as_deref(), Ok("1" | "full")) {
            let trace = std::backtrace::Backtrace::force_capture().to_string();
            tracing::error!(target: "panic", task, place, thread, trace, "panic: {message}");
        } else {
            tracing::error!(target: "panic", task, place, thread, "panic: {message}");
        }
        REPORTING.with(|r| r.set(false));
    }));
}

fn message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(no message)".into())
}

/// The pause before restart number `n` (1, 2, …), or none: give up.
fn pause(n: u32) -> Option<Duration> {
    (n <= GIVE_UP_AFTER).then(|| FIRST.saturating_mul(1 << (n - 1).min(16)).min(LONGEST))
}

/// Runs a background loop; after a panic it starts again. A loop that
/// returns is finished.
pub fn run<F, Fut>(name: &'static str, start: F)
where
    F: Fn() -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    tokio::spawn(supervised(name, start, pause));
}

async fn supervised<F, Fut>(name: &'static str, start: F, pause: fn(u32) -> Option<Duration>)
where
    F: Fn() -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut restarts = 0;
    loop {
        let began = Instant::now();
        match tokio::spawn(TASK.scope(name, start())).await {
            Err(e) if e.is_panic() => {}
            _ => return,
        }
        restarts = if began.elapsed() >= HEALTHY { 1 } else { restarts + 1 };
        let Some(wait) = pause(restarts) else {
            tracing::error!(target: "background", task = name, restarts, "a background task keeps failing and stays off until the server is restarted");
            return;
        };
        if restarts >= ALARM_AFTER {
            tracing::error!(target: "background", task = name, restarts, "a background task keeps failing; it starts again in {} s", wait.as_secs());
        } else {
            tracing::warn!(target: "background", task = name, restarts, "a background task failed; it starts again in {} s", wait.as_secs());
        }
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn a_loop_starts_again_after_a_panic_and_the_panic_is_reported() {
        use tracing_subscriber::layer::SubscriberExt;
        let _turn = crate::error_feed::tests::TURN.lock().unwrap_or_else(|e| e.into_inner());
        crate::error_feed::clear();
        let subscriber = tracing_subscriber::registry().with(crate::error_feed::Capture);
        let _on = tracing::subscriber::set_default(subscriber);
        let before = std::panic::take_hook();
        install_panic_hook();
        let runs = Arc::new(AtomicU32::new(0));
        let counter = runs.clone();
        let supervised = supervised(
            "test loop",
            move || {
                let runs = counter.clone();
                async move {
                    if runs.fetch_add(1, Ordering::SeqCst) < 3 {
                        panic!("audit panic");
                    }
                }
            },
            |_| Some(Duration::from_millis(1)),
        );
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(supervised);
        std::panic::set_hook(before);
        assert_eq!(runs.load(Ordering::SeqCst), 4, "three panics, then it finished");
        let groups = crate::error_feed::groups();
        let seen: Vec<_> = groups.iter().map(|g| g.message.clone()).collect();
        assert!(seen.iter().any(|m| m.contains("panic: audit panic")), "{seen:?}");
        assert!(seen.iter().any(|m| m.contains("keeps failing")), "the administrator is told: {seen:?}");
        crate::error_feed::clear();
    }

    #[test]
    fn pauses_grow_and_end() {
        assert_eq!(pause(1), Some(FIRST));
        assert_eq!(pause(4), Some(Duration::from_secs(8)));
        assert_eq!(pause(15), Some(LONGEST));
        assert_eq!(pause(GIVE_UP_AFTER + 1), None);
    }
}
