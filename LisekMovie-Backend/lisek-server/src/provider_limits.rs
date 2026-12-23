//! Faza 41: one request budget per metadata provider, shared by every scan,
//! refresh and "Fix match" running at the same time.
//!
//! Each provider gets a number of requests in flight at once and a minimum
//! spacing between their starts, chosen from its published rules (AniDB:
//! one at a time and the plugin's own 2 s spacing; TheAudioDB's free key:
//! 30 a minute; TMDB: about 40 a second). A "429 Too Many Requests"
//! ([`ProviderError::RateLimited`]) slows the provider down for everyone:
//! the next request waits as long as the provider asked (`Retry-After`),
//! or an exponentially growing pause with jitter, and the call is retried
//! up to [`RETRIES`] times. A longer wait than [`LONGEST_WAIT`] (a spent
//! daily limit, an AniDB ban) closes the provider until then: calls fail
//! at once without a request instead of holding up a scan.
//!
//! [`Limited`] wraps a plugin's provider; `provider_registry` hands out
//! wrapped providers only. It is also the one gate all provider data
//! passes: text and addresses are cleaned (`lisek_plugin_api::clean`), the
//! API key is taken out of error texts, and the outcome of the last call
//! is remembered for the panel ([`status`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::time::Instant;

use async_trait::async_trait;
use lisek_plugin_api::{
    DirectId, MediaKind, MetadataProvider, MovieQuery, ProviderCandidate, ProviderEpisode, ProviderError, ProviderMatch,
    ProviderImage, ProviderPersonDetails, ProviderSeasonDetails, SeriesQuery, clean, extended, net,
};
use tokio::sync::Semaphore;

/// Retries after a 429.
pub const RETRIES: u32 = 3;
/// The longest pause a call waits out.
pub const LONGEST_WAIT: Duration = Duration::from_secs(120);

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
        // AniList: 90 a minute, 30 while its API is degraded (which it has
        // been for long: https://docs.anilist.co/guide/rate-limiting).
        "anilist" => (1, 2000),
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
    /// No request at all before this moment.
    closed: Mutex<Option<Instant>>,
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
            closed: Mutex::new(None),
            strikes: AtomicU64::new(0),
            requests: AtomicU64::new(0),
            throttled: AtomicU64::new(0),
        }
    }

    /// How long the provider stays closed.
    pub fn closed_for(&self) -> Option<Duration> {
        let closed = *self.closed.lock().unwrap_or_else(|e| e.into_inner());
        closed.map(|until| until.saturating_duration_since(Instant::now())).filter(|left| !left.is_zero())
    }

    /// Lets requests through again (a new key, a connection test).
    pub fn reopen(&self) {
        *self.closed.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Waits for a slot and the spacing; the slot is held by the guard.
    async fn enter(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        // The semaphore is never closed; if it were, the spacing still holds.
        let permit = self.slots.acquire().await.ok();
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

    /// A 429: everyone waits before the next request, at least as long as
    /// the provider asked for.
    async fn back_off(&self, asked: Option<Duration>) -> Duration {
        self.throttled.fetch_add(1, Ordering::Relaxed);
        let strikes = self.strikes.fetch_add(1, Ordering::Relaxed).min(6);
        let pause = Duration::from_millis(1000 << strikes).max(asked.unwrap_or_default()) + jitter(500);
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
            if let Some(left) = self.closed_for() {
                return Err(ProviderError::RateLimited { retry_after: Some(left) });
            }
            let result = {
                let _slot = self.enter().await;
                call().await
            };
            let asked = match &result {
                Err(ProviderError::RateLimited { retry_after }) => *retry_after,
                _ => None,
            };
            if let Some(wait) = asked.filter(|w| *w > LONGEST_WAIT) {
                self.throttled.fetch_add(1, Ordering::Relaxed);
                *self.closed.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + wait);
                tracing::warn!(wait_seconds = wait.as_secs(), "metadata provider's limit is spent; not asking it until then");
                return result;
            }
            match result {
                Err(err) if too_many_requests(&err) && attempt < RETRIES => {
                    attempt += 1;
                    let pause = self.back_off(asked).await;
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
        ProviderError::RateLimited { .. } => true,
        // A plugin older than Faza 50 tells it in the text only.
        ProviderError::Request(text) | ProviderError::UnexpectedResponse(text) => text.contains("429 Too Many Requests"),
        ProviderError::Unauthorized => false,
    }
}

/// How the last call of a provider ended, for the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProviderState {
    Ok,
    /// The key was refused.
    Unauthorized,
    RateLimited,
    /// No answer: network, time limit, the provider is down.
    Network,
    /// An answer the plugin cannot read.
    Unexpected,
}

impl ProviderState {
    pub fn of(err: &ProviderError) -> Self {
        match err {
            ProviderError::Unauthorized => Self::Unauthorized,
            ProviderError::RateLimited { .. } => Self::RateLimited,
            ProviderError::Request(_) => Self::Network,
            ProviderError::UnexpectedResponse(_) => Self::Unexpected,
        }
    }
}

type States = HashMap<String, (ProviderState, chrono::DateTime<chrono::Utc>)>;
static STATES: LazyLock<Mutex<States>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn remember(provider_key: &str, state: ProviderState) {
    let mut states = STATES.lock().unwrap_or_else(|e| e.into_inner());
    states.insert(provider_key.to_owned(), (state, chrono::Utc::now()));
}

/// The outcome of the provider's last call since the server started.
pub fn status(provider_key: &str) -> Option<(ProviderState, chrono::DateTime<chrono::Utc>)> {
    STATES.lock().unwrap_or_else(|e| e.into_inner()).get(provider_key).copied()
}

/// A changed key or switch: what was known no longer holds.
pub fn forget(provider_key: &str) {
    STATES.lock().unwrap_or_else(|e| e.into_inner()).remove(provider_key);
    limiter(provider_key).reopen();
}

static LIMITERS: LazyLock<Mutex<HashMap<String, Arc<Limiter>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The shared limiter of a provider.
pub fn limiter(provider_key: &str) -> Arc<Limiter> {
    let mut map = LIMITERS.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(provider_key.to_owned()).or_insert_with(|| Arc::new(Limiter::new(budget(provider_key)))).clone()
}

/// A provider whose every request goes through its limiter and whose every
/// answer is cleaned.
pub struct Limited {
    inner: Box<dyn MetadataProvider>,
    limiter: Arc<Limiter>,
    /// The API key: never part of an error text.
    secret: String,
}

impl Limited {
    pub fn new(inner: Box<dyn MetadataProvider>, secret: &str) -> Self {
        let limiter = limiter(inner.provider_key());
        Self { inner, limiter, secret: secret.to_owned() }
    }

    async fn run<T, F, Fut>(&self, call: F) -> Result<T, ProviderError>
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = Result<T, ProviderError>>,
    {
        let result = self.limiter.run(call).await;
        remember(self.inner.provider_key(), result.as_ref().map_or_else(ProviderState::of, |_| ProviderState::Ok));
        result.map_err(|err| match err {
            ProviderError::Request(text) => ProviderError::Request(net::mask(&text, &self.secret)),
            ProviderError::UnexpectedResponse(text) => ProviderError::UnexpectedResponse(net::mask(&text, &self.secret)),
            other => other,
        })
    }

    /// Cleans a match and files its extra data under the provider's key:
    /// matches of several providers are folded into one later.
    fn tidy(&self, mut matched: ProviderMatch) -> ProviderMatch {
        clean::clean_match(&mut matched);
        let extra: serde_json::Map<String, serde_json::Value> = extended::take(&mut matched.fields).into_iter().collect();
        if !extra.is_empty() {
            matched.fields[extended::KEY] = serde_json::json!({ self.inner.provider_key(): extra });
        }
        matched
    }
}

fn tidy_season(mut details: ProviderSeasonDetails) -> ProviderSeasonDetails {
    details.episodes.iter_mut().for_each(clean::clean_episode);
    if let Some(season) = &mut details.season {
        // One season is cleaned like the seasons of a match.
        let mut carrier = ProviderMatch { seasons: vec![std::mem::take(season)], ..ProviderMatch::default() };
        clean::clean_match(&mut carrier);
        details.season = carrier.seasons.pop();
    }
    details
}

#[async_trait]
impl MetadataProvider for Limited {
    fn provider_key(&self) -> &'static str {
        self.inner.provider_key()
    }

    async fn find_movie(&self, query: &MovieQuery<'_>, primary_language: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        Ok(self.run(|| self.inner.find_movie(query, primary_language)).await?.map(|m| self.tidy(m)))
    }

    async fn find_series(&self, query: &SeriesQuery<'_>, primary_language: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        Ok(self.run(|| self.inner.find_series(query, primary_language)).await?.map(|m| self.tidy(m)))
    }

    async fn search(&self, kind: MediaKind, title: &str, year: Option<i32>, primary_language: &str) -> Result<Vec<ProviderCandidate>, ProviderError> {
        let mut found = self.run(|| self.inner.search(kind, title, year, primary_language)).await?;
        found.truncate(50);
        found.iter_mut().for_each(clean::clean_candidate);
        Ok(found)
    }

    async fn lookup(&self, kind: MediaKind, provider_id: &str, primary_language: &str) -> Result<Option<ProviderMatch>, ProviderError> {
        Ok(self.run(|| self.inner.lookup(kind, provider_id, primary_language)).await?.map(|m| self.tidy(m)))
    }

    async fn lookup_by_id(&self, kind: MediaKind, id: &DirectId, primary_language: &str) -> Result<Option<ProviderCandidate>, ProviderError> {
        let mut found = self.run(|| self.inner.lookup_by_id(kind, id, primary_language)).await?;
        found.iter_mut().for_each(clean::clean_candidate);
        Ok(found)
    }

    async fn season_episodes(&self, series_id: &str, season: i32, primary_language: &str) -> Result<Vec<ProviderEpisode>, ProviderError> {
        let mut episodes = self.run(|| self.inner.season_episodes(series_id, season, primary_language)).await?;
        episodes.iter_mut().for_each(clean::clean_episode);
        Ok(episodes)
    }

    async fn season_details(&self, series_id: &str, season: i32, primary_language: &str) -> Result<ProviderSeasonDetails, ProviderError> {
        Ok(tidy_season(self.run(|| self.inner.season_details(series_id, season, primary_language)).await?))
    }

    async fn season_posters(&self, series_id: &str, season: i32, primary_language: &str) -> Result<Vec<ProviderImage>, ProviderError> {
        let found = self.run(|| self.inner.season_posters(series_id, season, primary_language)).await?;
        Ok(found
            .into_iter()
            .filter_map(|image| {
                Some(ProviderImage {
                    url: clean::url(&image.url)?,
                    preview_url: image.preview_url.as_deref().and_then(clean::url),
                    language: image.language.map(|l| clean::line(&l)).filter(|l| l.len() <= 8),
                    ..image
                })
            })
            .take(100)
            .collect())
    }

    fn capabilities(&self) -> &'static [extended::Capability] {
        self.inner.capabilities()
    }

    async fn extended(&self, media: MediaKind, provider_id: &str, kind: &str, primary_language: &str) -> Result<Option<serde_json::Value>, ProviderError> {
        let mut found = self.run(|| self.inner.extended(media, provider_id, kind, primary_language)).await?;
        found.iter_mut().for_each(clean::value);
        Ok(found)
    }

    /// A connection test asks even while the provider is closed.
    async fn check(&self) -> Result<(), ProviderError> {
        self.limiter.reopen();
        self.run(|| self.inner.check()).await
    }

    async fn person(&self, provider_id: &str, primary_language: &str) -> Result<Option<ProviderPersonDetails>, ProviderError> {
        let mut found = self.run(|| self.inner.person(provider_id, primary_language)).await?;
        found.iter_mut().for_each(clean::clean_person);
        Ok(found)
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
        let r: Result<(), _> = limiter.run(|| async { calls.fetch_add(1, Ordering::SeqCst); Err(ProviderError::RateLimited { retry_after: None }) }).await;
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

    #[tokio::test(start_paused = true)]
    async fn retry_after_is_waited_out_and_a_spent_limit_closes_the_provider() {
        let limiter = Limiter::new(Budget { concurrent: 1, spacing: Duration::ZERO });
        let calls = AtomicUsize::new(0);
        let started = Instant::now();
        let limited = |secs| ProviderError::RateLimited { retry_after: Some(Duration::from_secs(secs)) };
        let result = limiter
            .run(|| async { if calls.fetch_add(1, Ordering::SeqCst) == 0 { Err(limited(30)) } else { Ok(()) } })
            .await;
        assert!(result.is_ok() && started.elapsed() >= Duration::from_secs(30));

        // An hour: told at once, and nobody asks until it is over.
        let calls = AtomicUsize::new(0);
        let call = || async { calls.fetch_add(1, Ordering::SeqCst); Err::<(), _>(limited(3600)) };
        for _ in 0..3 {
            assert!(matches!(limiter.run(call).await, Err(ProviderError::RateLimited { .. })));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        tokio::time::advance(Duration::from_secs(3601)).await;
        assert!(limiter.closed_for().is_none());
        let _ = limiter.run(call).await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        limiter.reopen();
        assert!(limiter.closed_for().is_none());
    }

    #[test]
    fn a_number_in_a_text_is_not_a_rate_limit() {
        // BUG-W007: "429" anywhere (an id, a size) used to count.
        assert!(!too_many_requests(&ProviderError::UnexpectedResponse("missing field at line 1 column 429".into())));
        assert!(too_many_requests(&ProviderError::Request("HTTP status client error (429 Too Many Requests)".into())));
    }

    /// Answers with what a hostile or broken provider could send.
    struct Hostile;

    #[async_trait]
    impl MetadataProvider for Hostile {
        fn provider_key(&self) -> &'static str {
            "hostile"
        }
        async fn find_movie(&self, _: &MovieQuery<'_>, _: &str) -> Result<Option<ProviderMatch>, ProviderError> {
            Err(ProviderError::Request("error for https://api/x?api_key=TOPSECRET".into()))
        }
        async fn find_series(&self, _: &SeriesQuery<'_>, _: &str) -> Result<Option<ProviderMatch>, ProviderError> {
            Err(ProviderError::Unauthorized)
        }
        async fn search(&self, _: MediaKind, _: &str, _: Option<i32>, _: &str) -> Result<Vec<ProviderCandidate>, ProviderError> {
            Ok(Vec::new())
        }
        async fn lookup(&self, _: MediaKind, _: &str, _: &str) -> Result<Option<ProviderMatch>, ProviderError> {
            let mut fields = serde_json::json!({ "overview": "a<script>alert(1)</script>b" });
            extended::attach(&mut fields, "videos", serde_json::json!([{ "url": "javascript:alert(1)", "name": "x" }]));
            Ok(Some(ProviderMatch { poster_url: Some("file:///etc/passwd".into()), fields, ..ProviderMatch::default() }))
        }
    }

    #[tokio::test]
    async fn provider_answers_are_cleaned_and_errors_carry_no_key() {
        let provider = Limited::new(Box::new(Hostile), "TOPSECRET");
        let err = provider.find_movie(&MovieQuery { title: "x", year: None }, "en").await.unwrap_err();
        assert!(!err.to_string().contains("TOPSECRET"));
        assert_eq!(status("hostile").unwrap().0, ProviderState::Network);
        assert!(provider.find_series(&SeriesQuery { title: "x" }, "en").await.is_err());
        assert_eq!(status("hostile").unwrap().0, ProviderState::Unauthorized);
        let matched = provider.lookup(MediaKind::Movie, "1", "en").await.unwrap().unwrap();
        assert_eq!(matched.poster_url, None);
        assert!(!matched.fields["overview"].as_str().unwrap().contains('<'));
        assert_eq!(matched.fields[extended::KEY]["hostile"]["videos"][0]["name"], "x");
        assert_eq!(status("hostile").unwrap().0, ProviderState::Ok);
        forget("hostile");
        assert_eq!(status("hostile"), None);
    }
}
