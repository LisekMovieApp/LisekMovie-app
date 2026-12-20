//! Faza 43: is there a newer LisekMovie? From the project's GitHub
//! Releases, through the shared HTTP client (Faza 41).
//!
//! - Asked by the "Sprawdź aktualizacje" button, and once a day unless the
//!   administrator turned it off (privacy: the server then never asks GitHub).
//! - The answer is kept (`CACHE_FOR`); errors (no network, GitHub's rate
//!   limit) are shown, never retried in a loop.
//! - Versions compare as semantic versions; the `beta` channel also sees
//!   pre-releases.
//! - Nothing is ever installed from here: the panel shows how to update for
//!   the type of installation (`install.rs`, docs/AKTUALIZACJE.md).

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const RELEASES_URL: &str = "https://api.github.com/repos/LisekMovieApp/LisekMovie-app/releases?per_page=20";
/// A manual check sooner than this returns the kept answer.
const CACHE_FOR: Duration = Duration::from_secs(10 * 60);
const DAILY: Duration = Duration::from_secs(24 * 3600);
const NOTES_MAX: usize = 6000;

#[derive(Debug, Clone, Deserialize)]
pub struct GithubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    pub html_url: String,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub notes: String,
    pub url: String,
    pub published_at: Option<DateTime<Utc>>,
    pub prerelease: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct UpdateStatus {
    pub current: String,
    pub channel: String,
    pub checked_at: Option<DateTime<Utc>>,
    /// A newer release than this server, on the chosen channel.
    pub update_available: bool,
    pub latest: Option<Release>,
    /// `network`, `rate_limited`, `bad_answer` when the last check failed.
    pub error: Option<String>,
}

struct Kept {
    at: std::time::Instant,
    status: UpdateStatus,
}

static KEPT: LazyLock<Mutex<Option<Kept>>> = LazyLock::new(Default::default);

/// `v1.2.3`, `1.2.3-beta.2`: a semantic version (a leading `v` dropped).
pub fn parse_version(text: &str) -> Option<semver::Version> {
    let t = text.trim();
    semver::Version::parse(t.strip_prefix('v').or_else(|| t.strip_prefix('V')).unwrap_or(t)).ok()
}

/// The newest release for the channel (drafts never; pre-releases on `beta`).
pub fn pick(releases: &[GithubRelease], beta: bool) -> Option<(&GithubRelease, semver::Version)> {
    releases
        .iter()
        .filter(|r| !r.draft && (beta || !r.prerelease))
        .filter_map(|r| parse_version(&r.tag_name).map(|v| (r, v)))
        .filter(|(_, v)| beta || v.pre.is_empty())
        .max_by(|a, b| a.1.cmp(&b.1))
}

/// The status for `current` from GitHub's list.
pub fn evaluate(current: &str, releases: &[GithubRelease], channel: &str, now: DateTime<Utc>) -> UpdateStatus {
    let beta = channel == "beta";
    let mine = parse_version(current);
    let latest = pick(releases, beta);
    UpdateStatus {
        current: current.to_owned(),
        channel: channel.to_owned(),
        checked_at: Some(now),
        update_available: match (&mine, &latest) {
            (Some(m), Some((_, v))) => v > m,
            _ => false,
        },
        latest: latest.map(|(r, _)| Release {
            tag: r.tag_name.clone(),
            name: r.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| r.tag_name.clone()),
            notes: r.body.as_deref().unwrap_or_default().chars().take(NOTES_MAX).collect(),
            url: r.html_url.clone(),
            published_at: r.published_at,
            prerelease: r.prerelease,
        }),
        error: None,
    }
}

/// The kept answer, if any (never asks GitHub).
pub fn kept() -> Option<UpdateStatus> {
    KEPT.lock().ok().and_then(|k| k.as_ref().map(|k| k.status.clone()))
}

/// Asks GitHub (unless `force` is false and the kept answer is fresh).
pub async fn check(channel: &str, force: bool) -> UpdateStatus {
    if !force
        && let Ok(kept) = KEPT.lock()
        && let Some(k) = kept.as_ref()
        && k.at.elapsed() < CACHE_FOR
        && k.status.channel == channel
    {
        return k.status.clone();
    }
    let status = match fetch().await {
        Ok(releases) => evaluate(crate::install::VERSION, &releases, channel, Utc::now()),
        Err(error) => UpdateStatus {
            error: Some(error.into()),
            checked_at: Some(Utc::now()),
            ..kept().unwrap_or(UpdateStatus {
                current: crate::install::VERSION.into(),
                channel: channel.into(),
                checked_at: None,
                update_available: false,
                latest: None,
                error: None,
            })
        },
    };
    if let Ok(mut k) = KEPT.lock() {
        *k = Some(Kept { at: std::time::Instant::now(), status: status.clone() });
    }
    status
}

async fn fetch() -> Result<Vec<GithubRelease>, &'static str> {
    let response = crate::http_client::shared()
        .get(RELEASES_URL)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| "network")?;
    match response.status().as_u16() {
        200 => response.json::<Vec<GithubRelease>>().await.map_err(|_| "bad_answer"),
        403 | 429 => Err("rate_limited"),
        _ => Err("bad_answer"),
    }
}

/// Once a day, when the administrator allows it (spawned from `main`).
pub async fn daily(state: crate::state::SharedState) {
    tokio::time::sleep(Duration::from_secs(120)).await;
    loop {
        if let Some(pool) = state.pool()
            && let Ok(settings) = lisek_db::dashboard::update_settings(&pool).await
            && settings.check
        {
            let status = check(&settings.channel, true).await;
            if status.update_available
                && let Some(latest) = &status.latest
            {
                tracing::info!(current = %status.current, latest = %latest.tag, "a newer LisekMovie is available");
            }
        }
        tokio::time::sleep(DAILY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn releases() -> Vec<GithubRelease> {
        serde_json::from_str(
            r#"[
              {"tag_name": "v1.2.0-beta.1", "name": "", "body": "beta", "html_url": "https://github.com/x/releases/v1.2.0-beta.1", "published_at": "2026-12-19T10:00:00Z", "prerelease": true, "draft": false},
              {"tag_name": "v1.1.0", "name": "LisekMovie v1.1.0", "body": "Zmiany", "html_url": "https://github.com/x/releases/v1.1.0", "published_at": "2026-12-10T10:00:00Z", "prerelease": false, "draft": false},
              {"tag_name": "v2.0.0", "name": "draft", "html_url": "https://github.com/x/draft", "prerelease": false, "draft": true},
              {"tag_name": "nightly", "html_url": "https://github.com/x/nightly", "prerelease": true},
              {"tag_name": "v1.0.0", "html_url": "https://github.com/x/releases/v1.0.0", "unknown_field": 1}
            ]"#,
        )
        .unwrap()
    }

    #[test]
    fn versions_compare_as_semver() {
        assert!(parse_version("v1.0.0-beta").unwrap() < parse_version("1.0.0").unwrap());
        assert!(parse_version("v1.0.0-beta.2").unwrap() > parse_version("v1.0.0-beta.1").unwrap());
        assert!(parse_version("1.10.0").unwrap() > parse_version("1.9.9").unwrap());
        assert!(parse_version("nightly").is_none());
    }

    #[test]
    fn the_channel_decides_what_counts() {
        let now = Utc::now();
        let stable = evaluate("1.0.0-beta", &releases(), "stable", now);
        assert!(stable.update_available);
        let latest = stable.latest.unwrap();
        assert_eq!((latest.tag.as_str(), latest.name.as_str(), latest.prerelease), ("v1.1.0", "LisekMovie v1.1.0", false));
        let beta = evaluate("1.1.0", &releases(), "beta", now);
        assert_eq!(beta.latest.unwrap().tag, "v1.2.0-beta.1");
        assert!(beta.update_available, "a pre-release newer than 1.1.0 on beta");
        assert!(!evaluate("1.1.0", &releases(), "stable", now).update_available, "up to date");
        assert!(!evaluate("1.1.0", &[], "stable", now).update_available, "no releases");
        let draft_only: Vec<GithubRelease> = releases().into_iter().filter(|r| r.draft).collect();
        assert!(evaluate("0.1.0", &draft_only, "stable", now).latest.is_none(), "drafts never");
        let unknown = evaluate("my-build", &releases(), "stable", now);
        assert!(!unknown.update_available && unknown.latest.is_some(), "an unparsable own version only shows the latest");
    }
}
