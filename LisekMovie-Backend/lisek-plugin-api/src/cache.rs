//! Faza 50: a small in-memory cache for an extension. A provider lives as
//! long as the server, so what it remembers needs an age and a size limit.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Answers by key, each kept for `ttl`, at most `max` of them.
pub struct Cache<V> {
    ttl: Duration,
    max: usize,
    kept: Mutex<HashMap<String, (Instant, V)>>,
}

impl<V: Clone> Cache<V> {
    pub fn new(ttl: Duration, max: usize) -> Self {
        Self {
            ttl,
            max: max.max(1),
            kept: Mutex::new(HashMap::new()),
        }
    }

    pub fn get(&self, key: &str) -> Option<V> {
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.get(key)
            .filter(|(at, _)| at.elapsed() < self.ttl)
            .map(|(_, v)| v.clone())
    }

    /// The oldest answer makes room for a new one.
    pub fn put(&self, key: &str, value: V) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.retain(|_, (at, _)| at.elapsed() < self.ttl);
        if kept.len() >= self.max
            && !kept.contains_key(key)
            && let Some(oldest) = kept
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
        {
            kept.remove(&oldest);
        }
        kept.insert(key.to_owned(), (Instant::now(), value));
    }
}
