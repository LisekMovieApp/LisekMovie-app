//! Faza 43/45: what the build says about itself, for the admin panel and the
//! update check (`install.rs`, `updates.rs`).
//!
//! Each value comes first from an environment variable set by the place that
//! builds (CI, the Dockerfile, install-linux.sh), then from `git` in this
//! checkout, else it stays empty ("unknown": the panel says so, and the update
//! check never calls such a build up to date).
//!
//! - `LISEK_DISTRIBUTION`: `docker`, `release`, `source`, `deb`; empty: a local build.
//! - `LISEK_GIT_COMMIT` (or the older `LISEK_BUILD_COMMIT`): the full commit.
//! - `LISEK_GIT_BRANCH`: the branch (empty when detached, e.g. a tag).
//! - `LISEK_GIT_COMMIT_DATE`: the commit's date (RFC 3339).
//! - `LISEK_GIT_DIRTY`: `1` when the tree had uncommitted changes.
//! - `LISEK_REPO`: `owner/repo` on GitHub (from `remote.origin.url`, else the project's).
//! - `LISEK_BUILD_DATE`: the time of the build (or `SOURCE_DATE_EPOCH`).
//!
//! Faza 45: the script runs again when HEAD, the current branch's ref, the
//! packed refs change, and when the Rust sources do, so an
//! incremental build after `git pull` (or an edit) never keeps the old commit.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_REPO: &str = "LisekMovieApp/LisekMovie-app";
const INPUTS: [&str; 9] = [
    "LISEK_DISTRIBUTION",
    "LISEK_GIT_COMMIT",
    "LISEK_BUILD_COMMIT",
    "LISEK_GIT_BRANCH",
    "LISEK_GIT_COMMIT_DATE",
    "LISEK_GIT_DIRTY",
    "LISEK_REPO",
    "LISEK_BUILD_DATE",
    "SOURCE_DATE_EPOCH",
];

fn main() {
    for name in INPUTS {
        println!("cargo:rerun-if-env-changed={name}");
    }
    println!("cargo:rerun-if-changed=build.rs");
    // Sources of the server and the crates it is built from: a change makes the
    // "dirty" flag worth asking again (and the crate is rebuilt anyway).
    let crates = ["core", "db", "auth", "library", "metadata", "playback", "telemetry", "notifications", "games", "plugin-api", "tv"];
    let dirs = ["src".to_owned(), "../lisek-db/migrations".to_owned(), "../Cargo.lock".to_owned()]
        .into_iter()
        .chain(crates.iter().map(|c| format!("../lisek-{c}/src")));
    for dir in dirs {
        if Path::new(&dir).exists() {
            println!("cargo:rerun-if-changed={dir}");
        }
    }
    let git_dir = git(&["rev-parse", "--absolute-git-dir"]).map(PathBuf::from);
    if let Some(dir) = &git_dir {
        watch_git(dir);
    }
    let git_ok = git_dir.is_some();

    let distribution = match env("LISEK_DISTRIBUTION").as_deref() {
        Some(d @ ("docker" | "release" | "source" | "deb")) => d.to_owned(),
        _ => String::new(),
    };
    let commit = env("LISEK_GIT_COMMIT")
        .or_else(|| env("LISEK_BUILD_COMMIT"))
        .or_else(|| git_ok.then(|| git(&["rev-parse", "HEAD"])).flatten())
        .unwrap_or_default();
    let commit: String = commit.chars().filter(char::is_ascii_hexdigit).take(40).collect::<String>().to_ascii_lowercase();
    // An env commit without a branch: the branch is not guessed from this checkout
    // (it may be a different one); `git` fills in only for its own commit.
    let from_git = env("LISEK_GIT_COMMIT").or_else(|| env("LISEK_BUILD_COMMIT")).is_none() && git_ok;
    let branch = env("LISEK_GIT_BRANCH")
        .or_else(|| from_git.then(|| git(&["rev-parse", "--abbrev-ref", "HEAD"])).flatten().filter(|b| b != "HEAD"))
        .unwrap_or_default();
    let branch: String = branch.chars().filter(|c| c.is_ascii_alphanumeric() || "-_./".contains(*c)).take(100).collect();
    let commit_date = env("LISEK_GIT_COMMIT_DATE")
        .or_else(|| (from_git && !commit.is_empty()).then(|| git(&["show", "-s", "--format=%cI", "HEAD"])).flatten())
        .unwrap_or_default();
    let commit_date = clean_date(&commit_date);
    let dirty = match env("LISEK_GIT_DIRTY").as_deref() {
        Some("1" | "true" | "yes") => true,
        Some(_) => false,
        None => from_git && git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty()),
    };
    let repo = env("LISEK_REPO")
        .or_else(|| git_ok.then(|| git(&["config", "--get", "remote.origin.url"])).flatten().and_then(|u| github_repo(&u)))
        .filter(|r| valid_repo(r))
        .unwrap_or_else(|| DEFAULT_REPO.to_owned());
    let date = env("LISEK_BUILD_DATE").unwrap_or_else(|| {
        let seconds = env("SOURCE_DATE_EPOCH")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
        rfc3339(seconds)
    });
    let date = clean_date(&date);

    println!("cargo:rustc-env=LISEK_DISTRIBUTION={distribution}");
    println!("cargo:rustc-env=LISEK_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=LISEK_GIT_BRANCH={branch}");
    println!("cargo:rustc-env=LISEK_GIT_COMMIT_DATE={commit_date}");
    println!("cargo:rustc-env=LISEK_GIT_DIRTY={}", if dirty { "1" } else { "" });
    println!("cargo:rustc-env=LISEK_REPO={repo}");
    println!("cargo:rustc-env=LISEK_BUILD_DATE={date}");
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn git(args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// HEAD and the ref it points to (loose and packed). Not the index: `git status`
/// touches it, and every touch would rebuild the server.
fn watch_git(dir: &Path) {
    for file in ["HEAD", "packed-refs"] {
        let path = dir.join(file);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    if let Ok(head) = std::fs::read_to_string(dir.join("HEAD"))
        && let Some(reference) = head.trim().strip_prefix("ref: ")
    {
        // In a worktree, branch refs live in the common directory.
        let common = git(&["rev-parse", "--git-common-dir"]).map(PathBuf::from).map(|c| if c.is_absolute() { c } else { dir.join(c) });
        for base in [Some(dir.to_path_buf()), common].into_iter().flatten() {
            let path = base.join(reference);
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
}

/// `owner/repo` from a GitHub remote URL (https or ssh); None for other hosts.
fn github_repo(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("ssh://"))
        .unwrap_or(url);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
    let path = rest.strip_prefix("github.com/").or_else(|| rest.strip_prefix("github.com:"))?;
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = path.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    Some(format!("{owner}/{repo}"))
}

fn valid_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let ok = |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && p.len() <= 100 && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)));
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

fn clean_date(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_alphanumeric() || "-:+.TZ".contains(*c)).take(40).collect()
}

/// Seconds since 1970 as `YYYY-MM-DDTHH:MM:SSZ` (no date crate in a build script).
fn rfc3339(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}
