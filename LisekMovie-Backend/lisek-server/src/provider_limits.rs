//! Faza 41: one request budget per metadata provider, shared by every scan,
//! refresh and "Fix match" running at the same time.
//!
//! Each provider gets a number of requests in flight at once and a minimum
//! spacing between their starts, chosen from its published rules (AniDB:
//! one at a time and the plugin's own 2 s spacing; TheAudioDB's free key:
//! 30 a minute; TMDB: about 40 a second). A "429 Too Many Requests" (the
//! plugins report the HTTP status in the error text; they do not pass on
//! `Retry-After`) slows the provider down for everyone: the next request
//! waits an exponentially growing pause with jitter, and the call is
//! retried up to [`RETRIES`] times.
//!
//! [`Limited`] wraps a plugin's provider; `provider_registry` hands out
//! wrapped providers only.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::time::Instant;

use async_trait::async_trait;
use lisek_plugin_api::{
    DirectId, MediaKind, MetadataProvider, MovieQuery, ProviderCandidate, ProviderEpisode, ProviderError, ProviderMatch,
    ProviderPersonDetails, SeriesQuery,
};
use tokio::sync::Semaphore;

/// Retries after a 429.
pub const RETRIES: u32 = 3;

/// A provider's budget: requests at once, spacing between starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub concurrent: usize,
    pub spacing: Duration,
}

/// Budgets by provider key; unknown providers get a careful default.
pub fn budget(provider_key: &str) -> Budget {
    let (concurrent, ms) = match provider_key {
        "tmdb" => (8, 25),
        "tvdb" => (4, 100),
        "omdb" => (2, 100),
        "imdb" => (2, 500),
        // AniDB bans for bursts; the plugin also keeps its own 2 s gap.
        "anidb" => (1, 2000),
        // AniList: 90 a minute.
        "anilist" => (2, 700),
        "anisearch" => (1, 1000),
        "imvdb" => (2, 250),
        "vgmdb" => (1, 1000),
        // TheAudioDB's free key: 30 a minute.
        "audiodb" => (1, 2000),
        _ => (2, 250),
    };
    Budget { concurrent, spacing: Duration::from_millis(ms) }
}

pub struct Limiter {
    pub budget: Budget,
    slots: Semaphore,
    /// The earliest moment the next request may start.
    next: tokio::sync::Mutex<Instant>,
    /// Consecutive 429s (the pause doubles with each).
    strikes: AtomicU64,
    pub requests: AtomicU64,
    pub throttled: AtomicU64,
}

impl Limiter {
    pub fn new(budget: Budget) -> Self {
        Self {
            budget,
            slots: Semaphore::new(budget.concurrent.max(1)),
            next: tokio::sync::Mutex::new(Instant::now()),
            strikes: AtomicU64::new(0),
            requests: AtomicU64::new(0),
            throttled: AtomicU64::new(0),
        }
    }

    /// Waits for a slot and the spacing; the slot is held by the guard.
    async fn enter(&self) -> tokio::sync::SemaphorePermit<'_> {
        let permit = self.slots.acquire().await.expect("never closed");
        let wait = {
            let mut next = self.next.lock().await;
            let now = Instant::now();
            let start = (*next).max(now);
            *next = start + self.budget.spacing;
            start - now
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        self.requests.fetch_add(1, Ordering::Relaxed);
        permit
    }

    /// A 429: everyone waits `pause` before the next request.
    async fn back_off(&self) -> Duration {
        self.throttled.fetch_add(1, Ordering::Relaxed);
        let strikes = self.strikes.fetch_add(1, Ordering::Relaxed).min(6);
        let pause = Duration::from_millis(1000 << strikes) + jitter(500);
        let mut next = self.next.lock().await;
        *next = (*next).max(Instant::now() + pause);
        pause
    }

    fn calm(&self) {
        self.strikes.store(0, Ordering::Relaxed);
    }

    /// Runs `call` within the budget, retrying after 429s.
    pub async fn run<T, F, Fut>(&self, call: F) -> Result<T, ProviderError>
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = Result<T, ProviderError>>,
    {
        let mut attempt = 0;
        loop {
            let result = {
                let _slot = self.enter().await;
                call().await
            };
            match result {
                Err(err) if too_many_requests(&err) && attempt < RETRIES => {
                    attempt += 1;
                    let pause = self.back_off().await;
                    tracing::info!(attempt, pause_ms = pause.as_millis() as u64, "metadata provider says 429 Too Many Requests; slowing down");
                }
                other => {
                    if other.is_ok() {
                        self.calm();
                    }
                    return other;
                }
            }
        }
    }
}

/// Up to `max_ms` of random delay (spreads retries of parallel scans).
fn jitter(max_ms: u64) -> Duration {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    Duration::from_millis(u64::from(nanos) % max_ms.max(1))
}

pub fn too_many_requests(err: &ProviderError) -> bool {
    match err {
        ProviderError::Request(text) | ProviderError::UnexpectedResponse(text) => {
            text.contains("429") || text.to_ascii_lowercase().contains("too many requests")
        }
        ProviderError::Unauthorized => false,
    }
}

static LIMITERS: LazyLock<Mutex<HashMap<String, Arc<Limiter>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The shared limiter of a provider.
pub fn limiter(provider_key: &str) -> Arc<Limiter> {
    let mut map = LIMITERS.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(provider_key.to_owned()).or_insert_with(|| Arc::new(Limiter::new(budget(provider_key)))).clone()
}

/// A provider whose every request goes through its limiter.
pub struct Limited {
    inner: Box<dyn MetadataProvider>,
    limiter: Arc<Limiter>,
}

impl Limited {
    pub fn new(inner: Box<dyn MetadataProvider>) -> Self {
        let limiter = limiter(inner.provider_key());
        Self { inner, limiter }
    }
}

#[async_trait]
impl MetadataProvider for Limited {
    fn provider_key(&self) -> &'static str {
        self.inner.provider_key()
    }

    async fn find_movie(&self, query: &MovieQuery<'_>, primary_language: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        self.limiter.run(|| self.inner.find_movie(query, primary_language)).await
    }

    async fn find_series(&self, query: &SeriesQuery<'_>, primary_language: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        self.limiter.run(|| self.inner.find_series(query, primary_language)).await
    }

    async fn search(&self, kind: MediaKind, title: &str, year: Option<i32>, primary_language: &str) -> Result<Vec<ProviderCandidate>, ProviderError> {
        self.limiter.run(|| self.inner.search(kind, title, year, primary_language)).await
    }

    async fn lookup(&self, kind: MediaKind, provider_id: &str, primary_language: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        self.limiter.run(|| self.inner.lookup(kind, provider_id, primary_language)).await
    }

    async fn lookup_by_id(&self, kind: MediaKind, id: &DirectId, primary_language: &str) -> Result<Option<ProviderCandidate>, ProviderError> {
        self.limiter.run(|| self.inner.lookup_by_id(kind, id, primary_language)).await
    }

    async fn season_episodes(&self, series_id: &str, season: i32, primary_language: &str) -> Result<Vec<ProviderEpisode>, ProviderError> {
        self.limiter.run(|| self.inner.season_episodes(series_id, season, primary_language)).await
    }

    async fn person(&self, provider_id: &str, primary_language: &str) -> Result<Option<ProviderPersonDetails>, ProviderError> {
        self.limiter.run(|| self.inner.person(provider_id, primary_language)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[tokio::test(start_paused = true)]
    async fn spacing_and_concurrency_are_kept() {
        let limiter = Arc::new(Limiter::new(Budget { concurrent: 2, spacing: Duration::from_millis(100) }));
        let running = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let started = Instant::now();
        let starts = Arc::new(Mutex::new(Vec::new()));
        let tasks: Vec<_> = (0..6)
            .map(|_| {
                let (limiter, running, peak, starts) = (limiter.clone(), running.clone(), peak.clone(), starts.clone());
                tokio::spawn(async move {
                    limiter
                        .run(|| async {
                            starts.lock().unwrap().push(started.elapsed());
                            let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                            peak.fetch_max(now, Ordering::SeqCst);
                            tokio::time::sleep(Duration::from_millis(500)).await;
                            running.fetch_sub(1, Ordering::SeqCst);
                            Ok::<_, ProviderError>(())
                        })
                        .await
                })
            })
            .collect();
        for t in tasks {
            t.await.unwrap().unwrap();
        }
        assert_eq!(peak.load(Ordering::SeqCst), 2, "never more than the budget at once");
        let mut starts = starts.lock().unwrap().clone();
        starts.sort();
        assert!(starts.windows(2).all(|w| w[1] - w[0] >= Duration::from_millis(99)), "{starts:?}");
        assert_eq!(limiter.requests.load(Ordering::Relaxed), 6);
    }

    #[tokio::test(start_paused = true)]
    async fn a_429_slows_down_and_is_retried() {
        let limiter = Limiter::new(Budget { concurrent: 1, spacing: Duration::from_millis(10) });
        let calls = AtomicUsize::new(0);
        let started = Instant::now();
        let result = limiter
            .run(|| async {
                if calls.fetch_add(1, Ordering::SeqCst) < 2 {
                    Err(ProviderError::Request("HTTP status client error (429 Too Many Requests) for url".into()))
                } else {
                    Ok(7)
                }
            })
            .await;
        assert_eq!(result.unwrap(), 7);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(limiter.throttled.load(Ordering::Relaxed), 2);
        assert!(started.elapsed() >= Duration::from_millis(3000), "1 s then 2 s pauses: {:?}", started.elapsed());
        // Give up after RETRIES; other errors are not retried.
        let calls = AtomicUsize::new(0);
        let r: Result<(), _> = limiter.run(|| async { calls.fetch_add(1, Ordering::SeqCst); Err(ProviderError::Request("429".into())) }).await;
        assert!(r.is_err() && calls.load(Ordering::SeqCst) == RETRIES as usize + 1);
        let calls = AtomicUsize::new(0);
        let r: Result<(), _> = limiter.run(|| async { calls.fetch_add(1, Ordering::SeqCst); Err(ProviderError::Unauthorized) }).await;
        assert!(r.is_err() && calls.load(Ordering::SeqCst) == 1);
    }

    #[test]
    fn budgets_follow_the_rules_of_each_service() {
        assert_eq!(budget("anidb").concurrent, 1);
        assert!(budget("audiodb").spacing >= Duration::from_secs(2));
        assert!(budget("tmdb").concurrent > budget("tvdb").concurrent);
        assert!(Arc::ptr_eq(&limiter("tmdb"), &limiter("tmdb")), "one limiter per provider, shared");
    }
}
