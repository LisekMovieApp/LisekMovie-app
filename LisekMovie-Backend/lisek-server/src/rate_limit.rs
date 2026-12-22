//! Limits on failed credential checks, in memory (sign-in locks are also
//! written to the database, see `login`, so a restart does not lift them).
//!
//! Faza 49 (SEC-001, SEC-020): an attempt is *reserved* before the password
//! is checked and given back when it was right. Checking first and counting
//! afterwards let any number of simultaneous attempts through.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Wrong "current password" attempts per account per window.
pub const MAX_PASSWORD_CHANGE_FAILURES: u32 = 10;
/// Above this many tracked keys, expired ones are pruned on insert.
const PRUNE_ABOVE: usize = 10_000;

/// Fixed windows per key: codes, refresh tokens, password changes, games.
#[derive(Default)]
pub struct FailureLimiter {
    windows: Mutex<HashMap<String, Window>>,
}

struct Window {
    started: Instant,
    count: u32,
}

impl FailureLimiter {
    /// Counts one attempt under every key, or `Err(retry_after)` (and counts
    /// nothing) when any of them is at its limit.
    pub fn reserve(&self, keys: &[(String, u32)]) -> Result<(), Duration> {
        self.reserve_at(Instant::now(), keys)
    }

    pub fn reserve_at(&self, now: Instant, keys: &[(String, u32)]) -> Result<(), Duration> {
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        if windows.len() > PRUNE_ABOVE {
            windows.retain(|_, w| now.duration_since(w.started) < WINDOW);
        }
        let blocked = keys
            .iter()
            .filter_map(|(key, max)| {
                let window = windows.get(key)?;
                let elapsed = now.duration_since(window.started);
                (elapsed < WINDOW && window.count >= *max).then(|| WINDOW - elapsed)
            })
            .max();
        if let Some(retry) = blocked {
            return Err(retry);
        }
        for (key, _) in keys {
            let window = windows.entry(key.clone()).or_insert(Window { started: now, count: 0 });
            if now.duration_since(window.started) >= WINDOW {
                *window = Window { started: now, count: 0 };
            }
            window.count += 1;
        }
        Ok(())
    }

    /// Gives an attempt back: it was not a failure.
    pub fn release(&self, keys: &[(String, u32)]) {
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        for (key, _) in keys {
            if let Some(window) = windows.get_mut(key) {
                window.count = window.count.saturating_sub(1);
            }
        }
    }
}

pub fn password_change_key(user_id: uuid::Uuid) -> [(String, u32); 1] {
    [(format!("password-change:{user_id}"), MAX_PASSWORD_CHANGE_FAILURES)]
}

// ---- Sign-in ---------------------------------------------------------------------------------

/// How one kind of key is limited.
#[derive(Clone, Copy)]
pub struct Rule {
    /// Failures that cost nothing.
    pub free: u32,
    /// The first block; doubles with every further failure…
    pub first: Duration,
    /// …up to this.
    pub longest: Duration,
    /// Forgotten after this long without a failure (outside a block).
    pub memory: Duration,
}

/// One account from one address: a person who mistypes, or an attacker who
/// guesses. The eleventh attempt waits a minute, then two, four…
pub const PAIR: Rule = Rule { free: 10, first: Duration::from_secs(60), longest: Duration::from_secs(3600), memory: WINDOW };
/// All accounts from one address (one attacker, or many people behind one router).
pub const ADDRESS: Rule = Rule { free: 50, first: Duration::from_secs(5 * 60), longest: Duration::from_secs(3600), memory: WINDOW };
/// One account from all addresses: only a distributed attack gets here.
/// The administrator is told.
pub const ACCOUNT: Rule = Rule { free: 300, first: Duration::from_secs(15 * 60), longest: Duration::from_secs(15 * 60), memory: Duration::from_secs(3600) };

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Pair,
    Address,
    Account,
}

impl Scope {
    fn rule(self) -> Rule {
        match self {
            Scope::Pair => PAIR,
            Scope::Address => ADDRESS,
            Scope::Account => ACCOUNT,
        }
    }
}

struct Entry {
    failures: u32,
    last: Instant,
    until: Option<Instant>,
}

/// What a reserved attempt did to the limits.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reserved {
    /// Failures of this account from this address, this attempt included.
    pub failures: u32,
    /// Blocks that start if this attempt fails: `(key, how long)`.
    pub blocks: Vec<(String, Scope, Duration)>,
}

#[derive(Default)]
pub struct LoginLimiter {
    entries: Mutex<HashMap<String, Entry>>,
}

pub fn login_keys(address: &str, username: &str) -> [(String, Scope); 3] {
    let name: String = username.trim().to_lowercase().chars().take(64).collect();
    [
        (format!("pair:{address}|{name}"), Scope::Pair),
        (format!("ip:{address}"), Scope::Address),
        (format!("account:{name}"), Scope::Account),
    ]
}

impl LoginLimiter {
    pub fn reserve(&self, keys: &[(String, Scope)]) -> Result<Reserved, Duration> {
        self.reserve_at(Instant::now(), keys)
    }

    /// Counts the attempt as a failure at once (so simultaneous attempts see
    /// each other), or tells how long to wait.
    pub fn reserve_at(&self, now: Instant, keys: &[(String, Scope)]) -> Result<Reserved, Duration> {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let stale = |e: &Entry, rule: Rule| e.until.is_none_or(|u| u <= now) && now.duration_since(e.until.unwrap_or(e.last).max(e.last)) >= rule.memory;
        if entries.len() > PRUNE_ABOVE {
            entries.retain(|_, e| !stale(e, ACCOUNT));
        }
        let wait = keys.iter().filter_map(|(key, _)| entries.get(key)?.until.filter(|u| *u > now)).max();
        if let Some(until) = wait {
            return Err(until - now);
        }
        let mut reserved = Reserved::default();
        for (key, scope) in keys {
            let rule = scope.rule();
            let entry = entries.entry(key.clone()).or_insert(Entry { failures: 0, last: now, until: None });
            if stale(entry, rule) {
                *entry = Entry { failures: 0, last: now, until: None };
            }
            entry.failures += 1;
            entry.last = now;
            entry.until = None;
            if entry.failures >= rule.free {
                let doublings = (entry.failures - rule.free).min(16);
                let block = rule.first.saturating_mul(1 << doublings).min(rule.longest);
                entry.until = Some(now + block);
                reserved.blocks.push((key.clone(), *scope, block));
            }
            if *scope == Scope::Pair {
                reserved.failures = entry.failures;
            }
        }
        Ok(reserved)
    }

    /// The password was right: this pair starts afresh, the wider counters
    /// get this one attempt back.
    pub fn succeeded(&self, keys: &[(String, Scope)]) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        for (key, scope) in keys {
            if *scope == Scope::Pair {
                entries.remove(key);
            } else {
                Self::give_back(&mut entries, key, *scope);
            }
        }
    }

    /// The attempt was not judged (the server was busy).
    pub fn release(&self, keys: &[(String, Scope)]) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        for (key, scope) in keys {
            Self::give_back(&mut entries, key, *scope);
        }
    }

    fn give_back(entries: &mut HashMap<String, Entry>, key: &str, scope: Scope) {
        if let Some(entry) = entries.get_mut(key) {
            entry.failures = entry.failures.saturating_sub(1);
            if entry.failures < scope.rule().free {
                entry.until = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_blocks_after_the_limit_and_reports_retry_after() {
        let limiter = FailureLimiter::default();
        let t0 = Instant::now();
        let keys = [("k".to_string(), 3)];
        for _ in 0..3 {
            assert!(limiter.reserve_at(t0, &keys).is_ok());
        }
        assert_eq!(limiter.reserve_at(t0 + Duration::from_secs(60), &keys), Err(WINDOW - Duration::from_secs(60)));
        limiter.release(&keys);
        assert!(limiter.reserve_at(t0, &keys).is_ok(), "one was given back");
        assert!(limiter.reserve_at(t0 + WINDOW, &keys).is_ok(), "a new window");
    }

    #[test]
    fn a_guesser_waits_longer_and_longer() {
        let limiter = LoginLimiter::default();
        let keys = login_keys("192.0.2.1", "Alice");
        let mut now = Instant::now();
        for n in 1..=9 {
            assert_eq!(limiter.reserve_at(now, &keys).unwrap(), Reserved { failures: n, blocks: vec![] });
        }
        let tenth = limiter.reserve_at(now, &keys).unwrap();
        assert_eq!(tenth.blocks, vec![(keys[0].0.clone(), Scope::Pair, Duration::from_secs(60))]);
        for wait in [60, 120, 240, 480, 960, 1920, 3600, 3600] {
            assert_eq!(limiter.reserve_at(now, &keys), Err(Duration::from_secs(wait)));
            now += Duration::from_secs(wait);
            assert!(limiter.reserve_at(now, &keys).is_ok());
        }
    }

    #[test]
    fn other_people_are_not_affected() {
        let limiter = LoginLimiter::default();
        let now = Instant::now();
        for _ in 0..10 {
            limiter.reserve_at(now, &login_keys("192.0.2.1", "alice")).unwrap();
        }
        assert!(limiter.reserve_at(now, &login_keys("192.0.2.1", " ALICE ")).is_err(), "the same name");
        assert!(limiter.reserve_at(now, &login_keys("192.0.2.1", "bob")).is_ok(), "another account from there");
        assert!(limiter.reserve_at(now, &login_keys("192.0.2.2", "alice")).is_ok(), "the owner from home");
    }

    #[test]
    fn an_address_that_tries_everyone_is_stopped() {
        let limiter = LoginLimiter::default();
        let now = Instant::now();
        for n in 0..50 {
            limiter.reserve_at(now, &login_keys("192.0.2.1", &format!("name{n}"))).unwrap();
        }
        assert_eq!(limiter.reserve_at(now, &login_keys("192.0.2.1", "bob")), Err(Duration::from_secs(300)));
        assert!(limiter.reserve_at(now, &login_keys("192.0.2.2", "bob")).is_ok());
    }

    #[test]
    fn an_account_is_locked_only_by_very_many_failures() {
        let limiter = LoginLimiter::default();
        let now = Instant::now();
        let from = |n: u32| login_keys(&format!("10.0.{}.{}", n / 200, n % 200), "alice");
        for n in 0..299 {
            assert!(limiter.reserve_at(now, &from(n)).unwrap().blocks.is_empty(), "{n}");
        }
        assert_eq!(limiter.reserve_at(now, &from(299)).unwrap().blocks, vec![("account:alice".into(), Scope::Account, Duration::from_secs(900))]);
        assert!(limiter.reserve_at(now, &from(300)).is_err());
        assert!(limiter.reserve_at(now + Duration::from_secs(901), &from(300)).is_ok());
    }

    #[test]
    fn a_right_password_is_no_failure() {
        let limiter = LoginLimiter::default();
        let now = Instant::now();
        let keys = login_keys("192.0.2.1", "alice");
        for _ in 0..500 {
            limiter.reserve_at(now, &keys).unwrap();
            limiter.succeeded(&keys);
        }
        for _ in 0..9 {
            limiter.reserve_at(now, &keys).unwrap();
        }
        assert_eq!(limiter.reserve_at(now, &keys).unwrap().blocks.len(), 1);
        limiter.succeeded(&keys);
        assert!(limiter.reserve_at(now, &keys).unwrap().blocks.is_empty(), "the block went with it");
    }

    #[test]
    fn simultaneous_attempts_see_each_other() {
        let limiter = std::sync::Arc::new(LoginLimiter::default());
        let passed: usize = (0..64)
            .map(|_| {
                let limiter = limiter.clone();
                std::thread::spawn(move || usize::from(limiter.reserve(&login_keys("192.0.2.1", "alice")).is_ok()))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .sum();
        assert_eq!(passed, 10);
    }
}
