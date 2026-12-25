//! Faza 43/45: is there a newer LisekMovie?
//!
//! Faza 45 (hotfix): the answer has three separate outcomes, and missing data
//! is never "up to date":
//!
//! - `up_to_date`: verified with GitHub (the same commit as the tracked branch,
//!   or the newest release);
//! - `update_available`: how many commits (with their titles) or which release;
//! - `unknown`: the check could not tell, with the reason (`unknown_commit`,
//!   `rate_limited`, `not_found`, `network`, `no_releases`, ...).
//!
//! What is compared depends on the installation:
//!
//! - **commits** (a build from source, a local Docker build, any build that
//!   knows its commit): the build's commit against the newest commit of the
//!   tracked branch (`GET /repos/{repo}/commits/{branch}`), then
//!   `GET /repos/{repo}/compare/{local}...{remote}` for how far behind;
//! - **releases** (the GitHub release binary, a package): the version against
//!   GitHub Releases, as semantic versions (build metadata ignored).
//!
//! The administrator may force either (`update_source`), pick the branch and
//! give a GitHub token (private repository, higher rate limit; sealed in the
//! database or `LISEK_GITHUB_TOKEN`, never logged, never sent back).
//!
//! "Sprawdź aktualizacje" always asks GitHub (no cached answer), at most once
//! per `MANUAL_GAP`; the daily check may use the kept answer. Conditional
//! requests (ETag) keep the rate limit. Nothing is ever installed from here.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::install::{Build, Installation, Kind};

pub const DEFAULT_API: &str = "https://api.github.com";
pub const DEFAULT_BRANCH: &str = "main";
/// The daily check reuses an answer this fresh.
const CACHE_FOR: Duration = Duration::from_secs(10 * 60);
/// The button asks GitHub at most this often (the answer in between is the kept one).
pub const MANUAL_GAP: Duration = Duration::from_secs(10);
const DAILY: Duration = Duration::from_secs(24 * 3600);
const TIMEOUT: Duration = Duration::from_secs(15);
const NOTES_MAX: usize = 6000;
const COMMITS_SHOWN: usize = 10;

// ---- GitHub's answers ---------------------------------------------------------------------------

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

#[derive(Debug, Clone, Deserialize)]
pub struct GithubCommit {
    pub sha: String,
    #[serde(default)]
    pub html_url: Option<String>,
    pub commit: GithubCommitBody,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GithubCommitBody {
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub author: Option<GithubPerson>,
    #[serde(default)]
    pub committer: Option<GithubPerson>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GithubPerson {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub date: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GithubCompare {
    /// `ahead` (the branch is ahead of this build), `behind`, `diverged`, `identical`.
    pub status: String,
    pub ahead_by: u32,
    pub behind_by: u32,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub commits: Vec<GithubCommit>,
}

// ---- The answer ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    UpToDate,
    UpdateAvailable,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Commits,
    Releases,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct CommitInfo {
    pub sha: String,
    pub short: String,
    /// The first line of the message.
    pub title: String,
    pub author: Option<String>,
    pub date: Option<DateTime<Utc>>,
    pub url: Option<String>,
}

/// How the check went, for "Szczegóły sprawdzania" (never the token).
#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct CheckDetails {
    pub repo: String,
    pub branch: Option<String>,
    pub local_commit: Option<String>,
    pub local_branch: Option<String>,
    pub remote_commit: Option<String>,
    /// The GitHub API addresses asked, in order (no token in them).
    pub endpoints: Vec<String>,
    pub http_status: Option<u16>,
    pub rate_limit: Option<u32>,
    pub rate_remaining: Option<u32>,
    pub rate_reset: Option<DateTime<Utc>>,
    /// GitHub's comparison (`identical`, `ahead`, `behind`, `diverged`, `not_found`) or `releases`.
    pub comparison: Option<String>,
    pub install_kind: Option<Kind>,
    pub install_evidence: Vec<String>,
    pub token: bool,
    /// GitHub answered 304 (nothing new since the last time; no rate cost).
    pub not_modified: bool,
    /// The button was pressed again within `MANUAL_GAP`: this is the previous answer.
    pub throttled: bool,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct UpdateStatus {
    pub state: CheckState,
    /// Why the state is `unknown` (None otherwise).
    pub reason: Option<String>,
    pub mode: Mode,
    /// This server's version.
    pub current: String,
    /// The release channel (`stable` or `beta`).
    pub channel: String,
    pub checked_at: Option<DateTime<Utc>>,
    /// The last check that reached a verdict (`up_to_date` or `update_available`).
    pub last_success_at: Option<DateTime<Utc>>,
    /// `state == update_available` (kept for the clients of Faza 43).
    pub update_available: bool,
    /// Commits on the branch this build does not have.
    pub behind_by: Option<u32>,
    /// Commits in this build that the branch does not have.
    pub ahead_by: Option<u32>,
    /// This build's commit is not part of the tracked branch.
    pub not_on_branch: bool,
    /// The newest commit of the tracked branch.
    pub remote: Option<CommitInfo>,
    /// The newest missing commits (up to 10), newest first.
    pub commits: Vec<CommitInfo>,
    pub compare_url: Option<String>,
    /// The newest release (releases mode).
    pub latest: Option<Release>,
    /// Same as `reason` when the check failed (the field of Faza 43).
    pub error: Option<String>,
    pub details: CheckDetails,
}

impl UpdateStatus {
    fn new(mode: Mode, cfg: &CheckConfig, now: DateTime<Utc>) -> Self {
        UpdateStatus {
            state: CheckState::Unknown,
            reason: None,
            mode,
            current: cfg.build.version.clone(),
            channel: cfg.channel.clone(),
            checked_at: Some(now),
            last_success_at: None,
            update_available: false,
            behind_by: None,
            ahead_by: None,
            not_on_branch: false,
            remote: None,
            commits: Vec::new(),
            compare_url: None,
            latest: None,
            error: None,
            details: CheckDetails {
                repo: cfg.repo.clone(),
                branch: (mode == Mode::Commits).then(|| cfg.branch.clone()),
                local_commit: cfg.build.commit.clone(),
                local_branch: cfg.build.branch.clone(),
                install_kind: cfg.install.as_ref().map(|i| i.kind),
                install_evidence: cfg.install.as_ref().map(|i| i.evidence.clone()).unwrap_or_default(),
                token: cfg.token.is_some(),
                ..CheckDetails::default()
            },
        }
    }

    fn verdict(mut self, state: CheckState) -> Self {
        self.state = state;
        self.update_available = state == CheckState::UpdateAvailable;
        if state != CheckState::Unknown {
            self.last_success_at = self.checked_at;
        }
        self
    }

    fn failed(mut self, reason: &str) -> Self {
        self.state = CheckState::Unknown;
        self.update_available = false;
        self.reason = Some(reason.to_owned());
        self.error = Some(reason.to_owned());
        self
    }
}

// ---- What to check ------------------------------------------------------------------------------

/// Everything a check needs; built from the settings (`config`) or by tests.
#[derive(Debug, Clone)]
pub struct CheckConfig {
    pub api: String,
    pub repo: String,
    pub branch: String,
    pub mode: Mode,
    pub channel: String,
    pub token: Option<String>,
    pub build: Build,
    pub install: Option<Installation>,
    /// Per request (15 s; shorter in tests).
    pub timeout: Duration,
}

/// `auto`: commits for builds from source (also a local Docker build, or an
/// unknown one), releases for the release binary and a package.
pub fn resolve_mode(source: &str, kind: Kind) -> Mode {
    match source {
        "commits" => Mode::Commits,
        "releases" => Mode::Releases,
        _ => match kind {
            Kind::Release | Kind::Deb => Mode::Releases,
            Kind::Source | Kind::Docker | Kind::Unknown => Mode::Commits,
        },
    }
}

/// The branch to follow: the administrator's, else the build's, else `main`.
pub fn resolve_branch(setting: Option<&str>, build: &Build) -> String {
    setting
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .or(build.branch.as_deref())
        .unwrap_or(DEFAULT_BRANCH)
        .to_owned()
}

/// A branch name safe in an API path (letters, digits, `-_./`).
pub fn valid_branch(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 100
        && !branch.contains("..")
        && !branch.starts_with('/')
        && branch.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
}

/// The API base: `LISEK_GITHUB_API` only in tests (a fake GitHub), else GitHub.
pub fn api_base() -> String {
    std::env::var("LISEK_GITHUB_API").ok().map(|a| a.trim_end_matches('/').to_owned()).filter(|a| a.starts_with("http")).unwrap_or_else(|| DEFAULT_API.into())
}

/// The settings, the build and the token as one `CheckConfig`.
pub async fn config(state: &crate::state::SharedState, pool: &lisek_db::PgPool) -> Result<CheckConfig, lisek_db::DbError> {
    let settings = lisek_db::dashboard::update_settings(pool).await?;
    let build = crate::install::build();
    let install = crate::install::detect(&crate::install::Probe::here());
    let token = match std::env::var("LISEK_GITHUB_TOKEN").ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) {
        Some(t) => Some(t),
        None => lisek_db::dashboard::github_token_sealed(pool)
            .await?
            .and_then(|sealed| state.secrets.open(&sealed, TOKEN_CONTEXT).ok()),
    };
    Ok(CheckConfig {
        api: api_base(),
        repo: build.repo.clone(),
        branch: resolve_branch(settings.branch.as_deref(), &build),
        mode: resolve_mode(&settings.source, install.kind),
        channel: settings.channel.clone(),
        token,
        build,
        install: Some(install),
        timeout: TIMEOUT,
    })
}

/// The sealing context of the GitHub token (`SecretBox`).
pub const TOKEN_CONTEXT: &str = "github_token";

// ---- Kept answers -------------------------------------------------------------------------------

struct Kept {
    at: Instant,
    status: UpdateStatus,
}

static KEPT: LazyLock<Mutex<Option<Kept>>> = LazyLock::new(Default::default);
/// Conditional requests: the URL's last ETag and body.
static ETAGS: LazyLock<Mutex<HashMap<String, (String, String)>>> = LazyLock::new(Default::default);

/// The kept answer, if any (never asks GitHub).
pub fn kept() -> Option<UpdateStatus> {
    KEPT.lock().ok().and_then(|k| k.as_ref().map(|k| k.status.clone()))
}

/// The newest version when the last check found one (Faza 52): a release's
/// tag, or the short id of the branch's newest commit.
pub fn newer() -> Option<String> {
    let status = kept().filter(|s| s.update_available)?;
    status.latest.map(|r| r.tag).or(status.remote.map(|c| c.short))
}

#[cfg(test)]
pub fn forget() {
    if let Ok(mut k) = KEPT.lock() {
        *k = None;
    }
    if let Ok(mut e) = ETAGS.lock() {
        e.clear();
    }
}

/// Why a check asks GitHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// The button: always a fresh answer (within `MANUAL_GAP`, the kept one, marked).
    Manual,
    /// The daily check: a kept answer younger than `CACHE_FOR` is enough.
    Periodic,
}

pub async fn check(cfg: &CheckConfig, trigger: Trigger) -> UpdateStatus {
    let reuse = match trigger {
        Trigger::Manual => MANUAL_GAP,
        Trigger::Periodic => CACHE_FOR,
    };
    if let Ok(kept) = KEPT.lock()
        && let Some(k) = kept.as_ref()
        && k.at.elapsed() < reuse
        && k.status.channel == cfg.channel
        && k.status.mode == cfg.mode
        && k.status.details.branch == (cfg.mode == Mode::Commits).then(|| cfg.branch.clone())
    {
        let mut status = k.status.clone();
        status.details.throttled = trigger == Trigger::Manual;
        return status;
    }
    let previous_success = kept().and_then(|k| k.last_success_at);
    let mut status = run(cfg, Utc::now()).await;
    if status.last_success_at.is_none() {
        status.last_success_at = previous_success;
    }
    if let Ok(mut k) = KEPT.lock() {
        *k = Some(Kept { at: Instant::now(), status: status.clone() });
    }
    status
}

/// One check, start to end (no cache of answers; ETags only).
pub async fn run(cfg: &CheckConfig, now: DateTime<Utc>) -> UpdateStatus {
    let started = Instant::now();
    let mut status = match cfg.mode {
        Mode::Commits => check_commits(cfg, now).await,
        Mode::Releases => check_releases(cfg, now).await,
    };
    status.details.duration_ms = started.elapsed().as_millis() as u64;
    status
}

async fn check_commits(cfg: &CheckConfig, now: DateTime<Utc>) -> UpdateStatus {
    let status = UpdateStatus::new(Mode::Commits, cfg, now);
    let Some(local) = cfg.build.commit.clone() else {
        // The build does not know what it is: nothing to compare, and never "up to date".
        return status.failed("unknown_commit");
    };
    if !valid_branch(&cfg.branch) {
        return status.failed("bad_branch");
    }
    let mut status = status;
    let head_url = format!("{}/repos/{}/commits/{}", cfg.api, cfg.repo, cfg.branch);
    let head: GithubCommit = match get_json(cfg, &head_url, &mut status).await {
        Ok(h) => h,
        Err(reason) => return status.failed(reason),
    };
    let remote = commit_info(&head);
    status.details.remote_commit = Some(remote.sha.clone());
    status.remote = Some(remote.clone());
    if same_commit(&local, &remote.sha) {
        status.behind_by = Some(0);
        status.ahead_by = Some(0);
        status.details.comparison = Some("identical".into());
        return status.verdict(CheckState::UpToDate);
    }
    let compare_url = format!("{}/repos/{}/compare/{}...{}", cfg.api, cfg.repo, local, remote.sha);
    match get_json::<GithubCompare>(cfg, &compare_url, &mut status).await {
        Ok(compare) => apply_compare(status, &compare, &remote, cfg),
        Err("not_found") => {
            // GitHub does not know this commit: local changes, an unpushed branch, a fork.
            status.details.comparison = Some("not_found".into());
            status.not_on_branch = true;
            status.failed("not_on_branch")
        }
        Err(reason) => status.failed(reason),
    }
}

/// The verdict from GitHub's comparison of this build (base) with the branch (head).
pub fn apply_compare(mut status: UpdateStatus, compare: &GithubCompare, remote: &CommitInfo, cfg: &CheckConfig) -> UpdateStatus {
    status.details.comparison = Some(compare.status.clone());
    status.behind_by = Some(compare.ahead_by);
    status.ahead_by = Some(compare.behind_by);
    status.compare_url = compare.html_url.clone().or_else(|| {
        cfg.build.commit.as_ref().map(|local| format!("https://github.com/{}/compare/{}...{}", cfg.repo, local, remote.sha))
    });
    let mut commits: Vec<CommitInfo> = compare.commits.iter().map(commit_info).collect();
    commits.reverse();
    commits.truncate(COMMITS_SHOWN);
    status.commits = commits;
    match compare.status.as_str() {
        "identical" => status.verdict(CheckState::UpToDate),
        "ahead" if compare.ahead_by > 0 => status.verdict(CheckState::UpdateAvailable),
        "diverged" if compare.ahead_by > 0 => {
            status.not_on_branch = true;
            status.verdict(CheckState::UpdateAvailable)
        }
        "behind" | "diverged" => {
            // This build has commits the branch has not: not the branch's version.
            status.not_on_branch = true;
            status.failed("not_on_branch")
        }
        _ => status.failed("bad_answer"),
    }
}

async fn check_releases(cfg: &CheckConfig, now: DateTime<Utc>) -> UpdateStatus {
    let mut status = UpdateStatus::new(Mode::Releases, cfg, now);
    let url = format!("{}/repos/{}/releases?per_page=20", cfg.api, cfg.repo);
    match get_json::<Vec<GithubRelease>>(cfg, &url, &mut status).await {
        Ok(releases) => evaluate_releases(status, &releases),
        Err(reason) => status.failed(reason),
    }
}

/// `v1.2.3`, `1.2.3-beta.2`, `1.2.3+abc`: a semantic version (a leading `v` dropped).
pub fn parse_version(text: &str) -> Option<semver::Version> {
    let t = text.trim();
    semver::Version::parse(t.strip_prefix('v').or_else(|| t.strip_prefix('V')).unwrap_or(t)).ok()
}

/// The newest release for the channel (drafts never; pre-releases on `beta`).
/// Build metadata (`+…`) does not make a version newer.
pub fn pick(releases: &[GithubRelease], beta: bool) -> Option<(&GithubRelease, semver::Version)> {
    releases
        .iter()
        .filter(|r| !r.draft && (beta || !r.prerelease))
        .filter_map(|r| parse_version(&r.tag_name).map(|v| (r, v)))
        .filter(|(_, v)| beta || v.pre.is_empty())
        .max_by(|a, b| a.1.cmp_precedence(&b.1))
}

/// The verdict from the list of releases.
pub fn evaluate_releases(mut status: UpdateStatus, releases: &[GithubRelease]) -> UpdateStatus {
    status.details.comparison = Some("releases".into());
    let beta = status.channel == "beta";
    let Some((release, latest)) = pick(releases, beta) else {
        return status.failed("no_releases");
    };
    status.latest = Some(Release {
        tag: release.tag_name.clone(),
        name: release.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| release.tag_name.clone()),
        notes: release.body.as_deref().unwrap_or_default().chars().take(NOTES_MAX).collect(),
        url: release.html_url.clone(),
        published_at: release.published_at,
        prerelease: release.prerelease,
    });
    let Some(mine) = parse_version(&status.current) else {
        return status.failed("bad_version");
    };
    if latest.cmp_precedence(&mine) == std::cmp::Ordering::Greater {
        status.verdict(CheckState::UpdateAvailable)
    } else {
        status.verdict(CheckState::UpToDate)
    }
}

/// Short and full hashes: the same commit when one starts with the other (7+ characters).
pub fn same_commit(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
    a.len().min(b.len()) >= 7 && (a.starts_with(&b) || b.starts_with(&a))
}

pub fn commit_info(c: &GithubCommit) -> CommitInfo {
    CommitInfo {
        short: c.sha.chars().take(7).collect(),
        sha: c.sha.clone(),
        title: c.commit.message.lines().next().unwrap_or_default().chars().take(200).collect(),
        author: c.commit.author.as_ref().and_then(|a| a.name.clone()),
        date: c.commit.committer.as_ref().and_then(|p| p.date).or_else(|| c.commit.author.as_ref().and_then(|a| a.date)),
        url: c.html_url.clone(),
    }
}

// ---- HTTP ---------------------------------------------------------------------------------------

/// GET a GitHub API address as JSON: the token (if any), an ETag, the rate
/// limit headers into the details, and every failure as a reason.
async fn get_json<T: serde::de::DeserializeOwned>(cfg: &CheckConfig, url: &str, status: &mut UpdateStatus) -> Result<T, &'static str> {
    status.details.endpoints.push(url.to_owned());
    let key = format!("{}|{}", url, cfg.token.is_some());
    let etag = ETAGS.lock().ok().and_then(|e| e.get(&key).map(|(tag, _)| tag.clone()));
    let mut request = crate::http_client::shared()
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .timeout(cfg.timeout);
    if let Some(token) = &cfg.token {
        request = request.bearer_auth(token);
    }
    if let Some(tag) = &etag {
        request = request.header("If-None-Match", tag);
    }
    let response = request.send().await.map_err(|e| if e.is_timeout() { "timeout" } else { "network" })?;
    let code = response.status().as_u16();
    let headers = response.headers().clone();
    let number = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<i64>().ok());
    status.details.http_status = Some(code);
    status.details.rate_limit = number("x-ratelimit-limit").map(|n| n as u32);
    status.details.rate_remaining = number("x-ratelimit-remaining").map(|n| n as u32);
    status.details.rate_reset = number("x-ratelimit-reset").and_then(|s| Utc.timestamp_opt(s, 0).single());
    if let Some(after) = number("retry-after")
        && status.details.rate_reset.is_none()
    {
        status.details.rate_reset = Some(Utc::now() + chrono::Duration::seconds(after));
    }
    let body = match code {
        200 => {
            let tag = headers.get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned);
            let text = response.text().await.map_err(|e| if e.is_timeout() { "timeout" } else { "network" })?;
            if let Some(tag) = tag
                && let Ok(mut e) = ETAGS.lock()
            {
                if e.len() > 64 {
                    e.clear();
                }
                e.insert(key, (tag, text.clone()));
            }
            text
        }
        304 => {
            status.details.not_modified = true;
            ETAGS.lock().ok().and_then(|e| e.get(&key).map(|(_, body)| body.clone())).ok_or("bad_answer")?
        }
        other => return Err(classify(other, status.details.rate_remaining)),
    };
    serde_json::from_str(&body).map_err(|_| "bad_answer")
}

/// A failed answer's reason.
pub fn classify(code: u16, rate_remaining: Option<u32>) -> &'static str {
    match code {
        401 => "unauthorized",
        403 if rate_remaining == Some(0) => "rate_limited",
        403 => "forbidden",
        429 => "rate_limited",
        404 => "not_found",
        // GitHub answers 422 for a commit it does not have in a comparison.
        422 => "not_found",
        500..=599 => "server_error",
        _ => "bad_answer",
    }
}

// ---- The daily check ----------------------------------------------------------------------------

/// Once a day, when the administrator allows it (spawned from `main`).
pub async fn daily(state: crate::state::SharedState) {
    tokio::time::sleep(Duration::from_secs(120)).await;
    loop {
        if let Some(pool) = state.pool()
            && let Ok(settings) = lisek_db::dashboard::update_settings(&pool).await
            && settings.check
            && let Ok(cfg) = config(&state, &pool).await
        {
            let status = check(&cfg, Trigger::Periodic).await;
            crate::events::update_found(&pool, &status).await;
            match status.state {
                CheckState::UpdateAvailable => tracing::info!(
                    current = %status.current,
                    behind_by = ?status.behind_by,
                    latest = ?status.latest.as_ref().map(|l| l.tag.as_str()),
                    "a newer LisekMovie is available"
                ),
                CheckState::Unknown => tracing::info!(reason = ?status.reason, "update check: no verdict"),
                CheckState::UpToDate => {}
            }
        }
        tokio::time::sleep(DAILY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::get;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const LOCAL: &str = "9797c4d1111111111111111111111111111111aa";
    const REMOTE: &str = "e4dc5f172ff4da2470a9f6bcfa7fe916773ae2c4";

    /// Tests that touch the kept answer and the ETags take turns.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn build(commit: &str) -> Build {
        crate::install::build_from("1.0.0-beta", commit, "main", "", "", "LisekMovieApp/LisekMovie-app", "source", "")
    }

    fn cfg(api: &str, mode: Mode, commit: &str) -> CheckConfig {
        CheckConfig {
            api: api.into(),
            repo: "LisekMovieApp/LisekMovie-app".into(),
            branch: "main".into(),
            mode,
            channel: "stable".into(),
            token: None,
            build: build(commit),
            install: None,
            timeout: Duration::from_secs(5),
        }
    }

    fn commit_json(sha: &str, title: &str) -> serde_json::Value {
        serde_json::json!({"sha": sha, "html_url": format!("https://github.com/x/commit/{sha}"),
            "commit": {"message": format!("{title}\n\nbody"), "author": {"name": "Lemon", "date": "2026-12-20T20:00:00Z"},
                       "committer": {"name": "GitHub", "date": "2026-12-20T21:00:00Z"}}})
    }

    /// What the fake GitHub answers, by path.
    #[derive(Clone, Default)]
    struct Fake {
        head: Option<(u16, serde_json::Value)>,
        compare: Option<(u16, serde_json::Value)>,
        releases: Option<(u16, serde_json::Value)>,
        headers: Vec<(&'static str, String)>,
        delay: Option<Duration>,
        hits: Arc<AtomicUsize>,
        auth: Arc<Mutex<Vec<String>>>,
    }

    async fn serve(fake: Fake) -> String {
        let answer = |part: Option<(u16, serde_json::Value)>, fake: Fake, headers: HeaderMap| async move {
            fake.hits.fetch_add(1, Ordering::SeqCst);
            if let Some(a) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
                fake.auth.lock().unwrap().push(a.to_owned());
            }
            if let Some(d) = fake.delay {
                tokio::time::sleep(d).await;
            }
            let (code, body) = part.unwrap_or((404, serde_json::json!({"message": "Not Found"})));
            if headers.get("if-none-match").and_then(|v| v.to_str().ok()) == Some("\"v1\"") && code == 200 {
                return (StatusCode::NOT_MODIFIED, HeaderMap::new(), String::new()).into_response();
            }
            let mut h = HeaderMap::new();
            h.insert("etag", HeaderValue::from_static("\"v1\""));
            for (name, value) in &fake.headers {
                h.insert(*name, HeaderValue::from_str(value).unwrap());
            }
            (StatusCode::from_u16(code).unwrap(), h, body.to_string()).into_response()
        };
        let (f1, f2, f3) = (fake.clone(), fake.clone(), fake.clone());
        let app = axum::Router::new()
            .route("/repos/{o}/{r}/commits/{branch}", get(move |h: HeaderMap| answer(f1.head.clone(), f1.clone(), h)))
            .route("/repos/{o}/{r}/compare/{range}", get(move |h: HeaderMap| answer(f2.compare.clone(), f2.clone(), h)))
            .route("/repos/{o}/{r}/releases", get(move |h: HeaderMap| answer(f3.releases.clone(), f3.clone(), h)));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn behind(n: u32) -> serde_json::Value {
        let commits: Vec<_> = (0..n).map(|i| commit_json(&format!("{i:0>7}abcdef"), &format!("Commit {i}"))).collect();
        serde_json::json!({"status": "ahead", "ahead_by": n, "behind_by": 0, "html_url": "https://github.com/x/compare/a...b", "commits": commits})
    }

    /// The user's case (Faza 45): a build from source three commits behind main,
    /// the same version as the only release. Before the fix: "up to date".
    #[tokio::test]
    async fn the_users_case_a_source_build_behind_main() {
        let _t = TURN.lock().await;
        forget();
        let api = serve(Fake { head: Some((200, commit_json(REMOTE, "Add icons across admin navigation"))), compare: Some((200, behind(3))), ..Fake::default() }).await;
        let s = run(&cfg(&api, Mode::Commits, LOCAL), Utc::now()).await;
        assert_eq!(s.state, CheckState::UpdateAvailable, "{:?}", s.reason);
        assert!(s.update_available);
        assert_eq!((s.behind_by, s.ahead_by, s.not_on_branch), (Some(3), Some(0), false));
        let remote = s.remote.unwrap();
        assert_eq!((remote.short.as_str(), remote.title.as_str()), ("e4dc5f1", "Add icons across admin navigation"));
        assert_eq!(s.commits.len(), 3);
        assert_eq!(s.commits[0].title, "Commit 2", "newest first");
        assert_eq!(s.details.comparison.as_deref(), Some("ahead"));
        assert_eq!(s.details.endpoints.len(), 2);
        assert!(s.compare_url.is_some() && s.last_success_at.is_some());
    }

    #[tokio::test]
    async fn the_same_commit_is_up_to_date_without_a_comparison() {
        let _t = TURN.lock().await;
        forget();
        let api = serve(Fake { head: Some((200, commit_json(REMOTE, "x"))), ..Fake::default() }).await;
        let s = run(&cfg(&api, Mode::Commits, REMOTE), Utc::now()).await;
        assert_eq!((s.state, s.behind_by, s.details.endpoints.len()), (CheckState::UpToDate, Some(0), 1));
        // A short commit from the build matches too.
        let short = run(&cfg(&api, Mode::Commits, "e4dc5f172f"), Utc::now()).await;
        assert_eq!(short.state, CheckState::UpToDate);
    }

    #[tokio::test]
    async fn a_commit_github_does_not_know_is_not_up_to_date() {
        let _t = TURN.lock().await;
        forget();
        let api = serve(Fake { head: Some((200, commit_json(REMOTE, "x"))), compare: Some((404, serde_json::json!({"message": "No common ancestor"}))), ..Fake::default() }).await;
        let s = run(&cfg(&api, Mode::Commits, LOCAL), Utc::now()).await;
        assert_eq!((s.state, s.reason.as_deref(), s.not_on_branch), (CheckState::Unknown, Some("not_on_branch"), true));
        // Ahead of main (local commits only): not "up to date" either.
        let ahead = serve(Fake { head: Some((200, commit_json(REMOTE, "x"))), compare: Some((200, serde_json::json!({"status": "behind", "ahead_by": 0, "behind_by": 2, "commits": []}))), ..Fake::default() }).await;
        let s = run(&cfg(&ahead, Mode::Commits, LOCAL), Utc::now()).await;
        assert_eq!((s.state, s.reason.as_deref(), s.ahead_by), (CheckState::Unknown, Some("not_on_branch"), Some(2)));
        // Diverged: behind (update) and not on the branch.
        let diverged = serve(Fake { head: Some((200, commit_json(REMOTE, "x"))), compare: Some((200, serde_json::json!({"status": "diverged", "ahead_by": 4, "behind_by": 1, "commits": []}))), ..Fake::default() }).await;
        let s = run(&cfg(&diverged, Mode::Commits, LOCAL), Utc::now()).await;
        assert_eq!((s.state, s.behind_by, s.not_on_branch), (CheckState::UpdateAvailable, Some(4), true));
    }

    #[tokio::test]
    async fn an_unknown_commit_is_never_up_to_date() {
        let _t = TURN.lock().await;
        forget();
        let api = serve(Fake { head: Some((200, commit_json(REMOTE, "x"))), ..Fake::default() }).await;
        let s = run(&cfg(&api, Mode::Commits, ""), Utc::now()).await;
        assert_eq!((s.state, s.reason.as_deref(), s.update_available), (CheckState::Unknown, Some("unknown_commit"), false));
        assert!(s.details.endpoints.is_empty(), "nothing asked");
    }

    #[tokio::test]
    async fn githubs_failures_are_reasons_not_up_to_date() {
        let _t = TURN.lock().await;
        forget();
        let reset = (Utc::now() + chrono::Duration::minutes(30)).timestamp();
        let cases: Vec<(Fake, &str)> = vec![
            (Fake::default(), "not_found"),
            (Fake { head: Some((403, serde_json::json!({}))), headers: vec![("x-ratelimit-remaining", "0".into()), ("x-ratelimit-limit", "60".into()), ("x-ratelimit-reset", reset.to_string())], ..Fake::default() }, "rate_limited"),
            (Fake { head: Some((403, serde_json::json!({}))), headers: vec![("x-ratelimit-remaining", "12".into())], ..Fake::default() }, "forbidden"),
            (Fake { head: Some((429, serde_json::json!({}))), headers: vec![("retry-after", "60".into())], ..Fake::default() }, "rate_limited"),
            (Fake { head: Some((401, serde_json::json!({}))), ..Fake::default() }, "unauthorized"),
            (Fake { head: Some((502, serde_json::json!({}))), ..Fake::default() }, "server_error"),
            (Fake { head: Some((200, serde_json::json!({"unexpected": true}))), ..Fake::default() }, "bad_answer"),
        ];
        for (fake, reason) in cases {
            let api = serve(fake).await;
            forget();
            let s = run(&cfg(&api, Mode::Commits, LOCAL), Utc::now()).await;
            assert_eq!((s.state, s.reason.as_deref(), s.update_available), (CheckState::Unknown, Some(reason), false), "{reason}");
            if reason == "rate_limited" {
                assert!(s.details.rate_reset.is_some(), "the reset time comes from the headers");
            }
        }
        let limited = serve(Fake { head: Some((403, serde_json::json!({}))), headers: vec![("x-ratelimit-remaining", "0".into()), ("x-ratelimit-limit", "60".into()), ("x-ratelimit-reset", reset.to_string())], ..Fake::default() }).await;
        let s = run(&cfg(&limited, Mode::Commits, LOCAL), Utc::now()).await;
        assert_eq!((s.details.rate_limit, s.details.rate_remaining, s.details.http_status), (Some(60), Some(0), Some(403)));
        assert_eq!(s.details.rate_reset.unwrap().timestamp(), reset);
        // No server at all.
        let s = run(&cfg("http://127.0.0.1:9", Mode::Commits, LOCAL), Utc::now()).await;
        assert_eq!(s.reason.as_deref(), Some("network"));
    }

    #[tokio::test]
    async fn a_slow_github_times_out() {
        let _t = TURN.lock().await;
        forget();
        let api = serve(Fake { head: Some((200, commit_json(REMOTE, "x"))), delay: Some(Duration::from_secs(10)), ..Fake::default() }).await;
        let mut c = cfg(&api, Mode::Commits, LOCAL);
        c.timeout = Duration::from_millis(300);
        let s = run(&c, Utc::now()).await;
        assert_eq!((s.state, s.reason.as_deref()), (CheckState::Unknown, Some("timeout")));
    }

    #[tokio::test]
    async fn the_button_asks_again_and_the_daily_check_may_reuse() {
        let _t = TURN.lock().await;
        forget();
        let fake = Fake { head: Some((200, commit_json(REMOTE, "x"))), compare: Some((200, behind(1))), ..Fake::default() };
        let hits = fake.hits.clone();
        let api = serve(fake).await;
        let c = cfg(&api, Mode::Commits, LOCAL);
        let first = check(&c, Trigger::Manual).await;
        assert_eq!((first.state, hits.load(Ordering::SeqCst)), (CheckState::UpdateAvailable, 2));
        // Within the 10 s guard: the kept answer, marked.
        let again = check(&c, Trigger::Manual).await;
        assert!(again.details.throttled);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        // The daily check reuses a fresh answer.
        let periodic = check(&c, Trigger::Periodic).await;
        assert!(!periodic.details.throttled);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        // After the guard the button asks GitHub (ETag: 304, no rate cost).
        if let Ok(mut k) = KEPT.lock() {
            k.as_mut().unwrap().at = Instant::now() - MANUAL_GAP - Duration::from_secs(1);
        }
        let fresh = check(&c, Trigger::Manual).await;
        assert_eq!(hits.load(Ordering::SeqCst), 4);
        assert!(!fresh.details.throttled && fresh.details.not_modified, "{:?}", fresh.details);
        assert_eq!(fresh.state, CheckState::UpdateAvailable);
    }

    #[tokio::test]
    async fn a_failure_keeps_the_last_success_time() {
        let _t = TURN.lock().await;
        forget();
        let ok = serve(Fake { head: Some((200, commit_json(REMOTE, "x"))), ..Fake::default() }).await;
        let first = check(&cfg(&ok, Mode::Commits, REMOTE), Trigger::Manual).await;
        assert_eq!(first.state, CheckState::UpToDate);
        if let Ok(mut k) = KEPT.lock() {
            k.as_mut().unwrap().at = Instant::now() - MANUAL_GAP - Duration::from_secs(1);
        }
        let broken = serve(Fake { head: Some((500, serde_json::json!({}))), ..Fake::default() }).await;
        let second = check(&cfg(&broken, Mode::Commits, REMOTE), Trigger::Manual).await;
        assert_eq!((second.state, second.reason.as_deref()), (CheckState::Unknown, Some("server_error")));
        assert_eq!(second.last_success_at, first.checked_at);
    }

    #[tokio::test]
    async fn the_token_is_sent_and_never_shown() {
        let _t = TURN.lock().await;
        forget();
        let fake = Fake { head: Some((200, commit_json(REMOTE, "x"))), ..Fake::default() };
        let auth = fake.auth.clone();
        let api = serve(fake).await;
        let mut c = cfg(&api, Mode::Commits, REMOTE);
        c.token = Some("ghp_secret123".into());
        let s = run(&c, Utc::now()).await;
        assert_eq!(auth.lock().unwrap().as_slice(), ["Bearer ghp_secret123"]);
        assert!(s.details.token);
        let text = serde_json::to_string(&s).unwrap();
        assert!(!text.contains("ghp_secret123"), "{text}");
    }

    fn releases_json() -> serde_json::Value {
        serde_json::json!([
          {"tag_name": "v1.2.0-beta.1", "name": "", "body": "beta", "html_url": "https://github.com/x/releases/v1.2.0-beta.1", "published_at": "2026-12-19T10:00:00Z", "prerelease": true, "draft": false},
          {"tag_name": "v1.1.0", "name": "LisekMovie v1.1.0", "body": "Zmiany", "html_url": "https://github.com/x/releases/v1.1.0", "published_at": "2026-12-10T10:00:00Z", "prerelease": false, "draft": false},
          {"tag_name": "v2.0.0", "name": "draft", "html_url": "https://github.com/x/draft", "prerelease": false, "draft": true},
          {"tag_name": "nightly", "html_url": "https://github.com/x/nightly", "prerelease": true},
          {"tag_name": "v1.0.0", "html_url": "https://github.com/x/releases/v1.0.0", "unknown_field": 1}
        ])
    }

    fn with_version(mut c: CheckConfig, version: &str, channel: &str) -> CheckConfig {
        c.build.version = version.into();
        c.channel = channel.into();
        c
    }

    #[tokio::test]
    async fn releases_mode_with_the_new_rules() {
        let _t = TURN.lock().await;
        forget();
        let api = serve(Fake { releases: Some((200, releases_json())), ..Fake::default() }).await;
        let base = cfg(&api, Mode::Releases, LOCAL);
        let s = run(&with_version(base.clone(), "1.0.0-beta", "stable"), Utc::now()).await;
        assert_eq!((s.state, s.latest.as_ref().unwrap().tag.as_str()), (CheckState::UpdateAvailable, "v1.1.0"));
        let s = run(&with_version(base.clone(), "1.1.0", "beta"), Utc::now()).await;
        assert_eq!((s.state, s.latest.as_ref().unwrap().tag.as_str()), (CheckState::UpdateAvailable, "v1.2.0-beta.1"));
        let s = run(&with_version(base.clone(), "1.1.0", "stable"), Utc::now()).await;
        assert_eq!(s.state, CheckState::UpToDate);
        // Build metadata is not a newer version.
        let s = run(&with_version(base.clone(), "1.1.0+e4dc5f1", "stable"), Utc::now()).await;
        assert_eq!(s.state, CheckState::UpToDate);
        let s = run(&with_version(base.clone(), "my-build", "stable"), Utc::now()).await;
        assert_eq!((s.state, s.reason.as_deref()), (CheckState::Unknown, Some("bad_version")));
        // No releases (or only pre-releases on stable): unknown, never "up to date".
        let empty = serve(Fake { releases: Some((200, serde_json::json!([]))), ..Fake::default() }).await;
        let s = run(&with_version(cfg(&empty, Mode::Releases, LOCAL), "1.0.0-beta", "stable"), Utc::now()).await;
        assert_eq!((s.state, s.reason.as_deref()), (CheckState::Unknown, Some("no_releases")));
        let only_beta = serve(Fake { releases: Some((200, serde_json::json!([{"tag_name": "v1.0.0-beta", "html_url": "u", "prerelease": true}]))), ..Fake::default() }).await;
        let s = run(&with_version(cfg(&only_beta, Mode::Releases, LOCAL), "1.0.0-beta", "stable"), Utc::now()).await;
        assert_eq!((s.state, s.reason.as_deref()), (CheckState::Unknown, Some("no_releases")));
        let s = run(&with_version(cfg(&only_beta, Mode::Releases, LOCAL), "1.0.0-beta", "beta"), Utc::now()).await;
        assert_eq!(s.state, CheckState::UpToDate, "the same pre-release on beta, verified");
        let missing = serve(Fake::default()).await;
        let s = run(&cfg(&missing, Mode::Releases, LOCAL), Utc::now()).await;
        assert_eq!(s.reason.as_deref(), Some("not_found"));
    }

    #[test]
    fn versions_compare_as_semver() {
        assert!(parse_version("v1.0.0-beta").unwrap() < parse_version("1.0.0").unwrap());
        assert!(parse_version("v1.0.0-beta.2").unwrap() > parse_version("v1.0.0-beta.1").unwrap());
        assert!(parse_version("1.10.0").unwrap() > parse_version("1.9.9").unwrap());
        assert_eq!(parse_version("1.0.0+abc").unwrap().cmp_precedence(&parse_version("1.0.0").unwrap()), std::cmp::Ordering::Equal);
        assert!(parse_version("nightly").is_none());
    }

    #[test]
    fn mode_and_branch() {
        assert_eq!(resolve_mode("auto", Kind::Source), Mode::Commits);
        assert_eq!(resolve_mode("auto", Kind::Docker), Mode::Commits);
        assert_eq!(resolve_mode("auto", Kind::Unknown), Mode::Commits);
        assert_eq!(resolve_mode("auto", Kind::Release), Mode::Releases);
        assert_eq!(resolve_mode("auto", Kind::Deb), Mode::Releases);
        assert_eq!(resolve_mode("commits", Kind::Release), Mode::Commits, "testers on the release binary");
        assert_eq!(resolve_mode("releases", Kind::Source), Mode::Releases);
        let b = build(LOCAL);
        assert_eq!(resolve_branch(None, &b), "main");
        assert_eq!(resolve_branch(Some(" turbo-repo "), &b), "turbo-repo");
        let detached = crate::install::build_from("1", LOCAL, "", "", "", "", "", "");
        assert_eq!(resolve_branch(Some(""), &detached), "main");
        assert!(valid_branch("feature/x-1.2") && !valid_branch("a..b") && !valid_branch("x?y") && !valid_branch(""));
        assert!(same_commit("e4dc5f1", REMOTE) && !same_commit("e4dc5f", REMOTE) && !same_commit(LOCAL, REMOTE));
        assert_eq!(classify(403, Some(0)), "rate_limited");
        assert_eq!(classify(422, None), "not_found");
    }
}
