//! Faza 49 (SEC-021): refused sign-ins (429, an app that is too old) in the
//! sign-in log. One row per address, reason and quarter of an hour, with a
//! counter that reaches the database every few seconds at most. An attacker
//! used to add a row with every request.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(15 * 60);
/// How long counting waits before it is written.
pub const FLUSH: Duration = Duration::from_secs(5);
/// Rows of this kind per window; further addresses share one.
const MAX_ROWS: usize = 500;

type Slot = (String, &'static str);

struct Entry {
    started: Instant,
    attempts: i32,
    row: Option<i64>,
    flushing: bool,
}

pub enum Step {
    /// Write a new row, then call `written`.
    Write(Slot),
    /// Wait `FLUSH`, then write what `flushed` says.
    Flush(Slot),
    /// Nothing to do: a write is on its way.
    Counted,
}

#[derive(Default)]
pub struct LoginLog(Mutex<HashMap<Slot, Entry>>);

impl LoginLog {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<Slot, Entry>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn refused(&self, now: Instant, address: &str, reason: &'static str) -> Step {
        let mut entries = self.entries();
        entries.retain(|_, e| now.duration_since(e.started) < WINDOW);
        let mut slot = (address.to_string(), reason);
        if entries.len() >= MAX_ROWS && !entries.contains_key(&slot) {
            slot.0 = String::new();
        }
        match entries.get_mut(&slot) {
            None => {
                entries.insert(slot.clone(), Entry { started: now, attempts: 1, row: None, flushing: false });
                Step::Write(slot)
            }
            Some(entry) => {
                entry.attempts = entry.attempts.saturating_add(1);
                if entry.flushing {
                    return Step::Counted;
                }
                entry.flushing = true;
                Step::Flush(slot)
            }
        }
    }

    pub fn written(&self, slot: &Slot, row: i64) {
        if let Some(entry) = self.entries().get_mut(slot) {
            entry.row = Some(row);
        }
    }

    /// The row and its counter, to be stored now.
    pub fn flushed(&self, slot: &Slot) -> Option<(i64, i32)> {
        let mut entries = self.entries();
        let entry = entries.get_mut(slot)?;
        entry.flushing = false;
        Some((entry.row?, entry.attempts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_hundred_refusals_are_one_row() {
        let log = LoginLog::default();
        let now = Instant::now();
        let (mut rows, mut flushes) = (0, 0);
        for _ in 0..500 {
            match log.refused(now, "192.0.2.1", "too_many_attempts") {
                Step::Write(slot) => {
                    rows += 1;
                    log.written(&slot, 7);
                }
                Step::Flush(_) => flushes += 1,
                Step::Counted => {}
            }
        }
        assert_eq!((rows, flushes), (1, 1));
        let slot = ("192.0.2.1".to_string(), "too_many_attempts");
        assert_eq!(log.flushed(&slot), Some((7, 500)));
        assert!(matches!(log.refused(now, "192.0.2.1", "too_many_attempts"), Step::Flush(_)), "counting goes on");
        assert!(matches!(log.refused(now + WINDOW, "192.0.2.1", "too_many_attempts"), Step::Write(_)), "a new window, a new row");
    }

    #[test]
    fn very_many_addresses_share_a_row() {
        let log = LoginLog::default();
        let now = Instant::now();
        let rows = (0..5_000).filter(|n| matches!(log.refused(now, &format!("a{n}"), "too_many_attempts"), Step::Write(_))).count();
        assert_eq!(rows, MAX_ROWS + 1);
    }
}
