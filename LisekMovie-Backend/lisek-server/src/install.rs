//! Faza 43: how this LisekMovie runs, for the admin panel: its version, its
//! build, and the type of installation, recognised (not guessed) in this order:
//!
//! 1. The build's own mark (`build.rs`: `LISEK_DISTRIBUTION`, set by the
//!    Dockerfile, the release workflow, install/update-linux.sh): high certainty.
//! 2. `install.conf` written by install-linux.sh (`METHOD=source|docker|release`): high.
//! 3. A Debian package owning the binary (`/var/lib/dpkg/info/lisekmovie.list`): high.
//! 4. Signs: a container (`/.dockerenv`, cgroup), a binary under
//!    `/opt/lisekmovie/app` (release) or a cargo `target` folder (source): medium.
//! 5. Faza 45: a build that knows its git commit (a local `cargo build` in a
//!    checkout, nothing else to go by): source, low.
//! 6. Nothing: "unknown", low.
//!
//! Every check is a file read: no command, no network. `Probe` holds what
//! was read, so the decision is tested with made-up machines.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// The build's own facts (`build.rs`).
pub const DISTRIBUTION: &str = env!("LISEK_DISTRIBUTION");
pub const COMMIT: &str = env!("LISEK_BUILD_COMMIT");
pub const BUILD_DATE: &str = env!("LISEK_BUILD_DATE");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Faza 45: the git facts of the build (`build.rs`); empty when unknown.
pub const BRANCH: &str = env!("LISEK_GIT_BRANCH");
pub const COMMIT_DATE: &str = env!("LISEK_GIT_COMMIT_DATE");
pub const DIRTY: &str = env!("LISEK_GIT_DIRTY");
/// `owner/repo` on GitHub.
pub const REPO: &str = env!("LISEK_REPO");

/// What this binary was built from, for the panel and the update check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Build {
    pub version: String,
    /// The full commit; None: the build does not know it (no .git, no LISEK_GIT_COMMIT).
    pub commit: Option<String>,
    pub short_commit: Option<String>,
    pub branch: Option<String>,
    pub commit_date: Option<String>,
    /// Built from a tree with uncommitted changes.
    pub dirty: bool,
    pub repo: String,
    pub distribution: Option<String>,
    pub date: Option<String>,
    /// The commit on GitHub.
    pub commit_url: Option<String>,
}

pub fn build() -> Build {
    build_from(VERSION, COMMIT, BRANCH, COMMIT_DATE, DIRTY, REPO, DISTRIBUTION, BUILD_DATE)
}

#[allow(clippy::too_many_arguments)]
pub fn build_from(version: &str, commit: &str, branch: &str, commit_date: &str, dirty: &str, repo: &str, distribution: &str, date: &str) -> Build {
    let some = |v: &str| Some(v.trim().to_owned()).filter(|v| !v.is_empty());
    let commit = some(commit).filter(|c| c.len() >= 7 && c.chars().all(|ch| ch.is_ascii_hexdigit()));
    let repo = some(repo).unwrap_or_else(|| "LisekMovieApp/LisekMovie-app".into());
    Build {
        version: version.to_owned(),
        short_commit: commit.as_ref().map(|c| c.chars().take(7).collect()),
        commit_url: commit.as_ref().map(|c| format!("https://github.com/{repo}/commit/{c}")),
        commit,
        branch: some(branch),
        commit_date: some(commit_date),
        dirty: dirty == "1",
        repo,
        distribution: some(distribution),
        date: some(date),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Docker,
    Deb,
    Release,
    Source,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Certainty {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Installation {
    pub kind: Kind,
    pub certainty: Certainty,
    /// What decided it (`build_mark`, `install_conf`, `dpkg`, `dockerenv`,
    /// `cgroup`, `binary_path`, `cargo_target`).
    pub evidence: Vec<String>,
    pub in_container: bool,
    pub systemd: bool,
    /// The running binary.
    pub executable: Option<String>,
    /// install-linux.sh's folder and the version it installed.
    pub prefix: Option<String>,
    pub installed_version: Option<String>,
    /// Devices a container needs for hardware transcoding.
    pub dev_dri: bool,
    pub dev_nvidia: bool,
    /// Whether the server can restart itself (a supervisor brings it back).
    pub can_restart: bool,
}

/// What was read from the machine.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    pub build_mark: String,
    pub install_conf: Option<String>,
    pub prefix: PathBuf,
    pub dpkg_owned: bool,
    pub dockerenv: bool,
    pub cgroup: Option<String>,
    pub executable: Option<PathBuf>,
    pub systemd: bool,
    pub dev_dri: bool,
    pub dev_nvidia: bool,
    /// Faza 45: the build knows its commit.
    pub commit_known: bool,
}

impl Probe {
    /// This machine.
    pub fn here() -> Self {
        let prefix = PathBuf::from(std::env::var("LISEK_PREFIX").ok().filter(|p| !p.is_empty()).unwrap_or_else(|| "/opt/lisekmovie".into()));
        Probe {
            build_mark: DISTRIBUTION.to_owned(),
            install_conf: std::fs::read_to_string(prefix.join("install.conf")).ok(),
            dpkg_owned: Path::new("/var/lib/dpkg/info/lisekmovie.list").exists(),
            prefix,
            dockerenv: Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists(),
            cgroup: std::fs::read_to_string("/proc/1/cgroup").ok(),
            executable: std::env::current_exe().ok(),
            // systemd sets INVOCATION_ID for every service it starts.
            systemd: std::env::var_os("INVOCATION_ID").is_some(),
            dev_dri: Path::new("/dev/dri").exists(),
            dev_nvidia: Path::new("/dev/nvidia0").exists() || Path::new("/dev/nvidiactl").exists(),
            commit_known: build().commit.is_some(),
        }
    }
}

/// `KEY=value` (possibly quoted) from install.conf.
fn conf_value(conf: &str, key: &str) -> Option<String> {
    conf.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches(|c| c == '\'' || c == '"').to_owned()).filter(|v| !v.is_empty())
    })
}

fn container_cgroup(cgroup: &str) -> bool {
    ["docker", "containerd", "kubepods", "libpod", "lxc"].iter().any(|k| cgroup.contains(k))
}

pub fn detect(p: &Probe) -> Installation {
    let in_container = p.dockerenv || p.cgroup.as_deref().is_some_and(container_cgroup);
    let method = p.install_conf.as_deref().and_then(|c| conf_value(c, "METHOD"));
    let exe = p.executable.as_ref().map(|e| e.to_string_lossy().into_owned());
    let mut evidence = Vec::new();
    let (kind, certainty) = match p.build_mark.as_str() {
        "docker" => (Kind::Docker, Certainty::High),
        "release" => (Kind::Release, Certainty::High),
        "deb" => (Kind::Deb, Certainty::High),
        "source" => (Kind::Source, Certainty::High),
        _ => (Kind::Unknown, Certainty::Low),
    };
    let (kind, certainty) = if kind != Kind::Unknown {
        evidence.push("build_mark".to_owned());
        (kind, certainty)
    } else if p.dpkg_owned {
        evidence.push("dpkg".into());
        (Kind::Deb, Certainty::High)
    } else if let Some(m) = method.as_deref().filter(|_| !in_container) {
        evidence.push("install_conf".into());
        match m {
            "release" => (Kind::Release, Certainty::High),
            "source" => (Kind::Source, Certainty::High),
            _ => (Kind::Unknown, Certainty::Low),
        }
    } else if in_container {
        evidence.push(if p.dockerenv { "dockerenv" } else { "cgroup" }.into());
        (Kind::Docker, Certainty::Medium)
    } else if exe.as_deref().is_some_and(|e| e.contains("/target/release/") || e.contains("/target/debug/")) {
        evidence.push("cargo_target".into());
        (Kind::Source, Certainty::Medium)
    } else if exe.as_deref().is_some_and(|e| e.starts_with(&format!("{}/app/", p.prefix.display()))) {
        evidence.push("binary_path".into());
        (Kind::Release, Certainty::Medium)
    } else if p.commit_known {
        // Built in a git checkout (release builds and Docker carry a mark).
        evidence.push("git_commit".into());
        (Kind::Source, Certainty::Low)
    } else {
        (Kind::Unknown, Certainty::Low)
    };
    // A mark that disagrees with what install.conf says is worth knowing.
    if let Some(m) = &method
        && !evidence.contains(&"install_conf".to_owned())
    {
        evidence.push(format!("install_conf:{m}"));
    }
    Installation {
        kind,
        certainty,
        evidence,
        in_container,
        systemd: p.systemd,
        executable: exe,
        prefix: p.install_conf.as_ref().map(|_| p.prefix.display().to_string()),
        installed_version: p.install_conf.as_deref().and_then(|c| conf_value(c, "INSTALLED_VERSION")),
        dev_dri: p.dev_dri,
        dev_nvidia: p.dev_nvidia,
        // systemd (Restart=on-failure) or Docker Compose (restart: unless-stopped).
        can_restart: p.systemd || (in_container && kind == Kind::Docker),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe() -> Probe {
        Probe { prefix: "/opt/lisekmovie".into(), ..Probe::default() }
    }

    #[test]
    fn the_build_mark_decides() {
        let d = detect(&Probe { build_mark: "docker".into(), dockerenv: true, ..probe() });
        assert_eq!((d.kind, d.certainty, d.in_container, d.can_restart), (Kind::Docker, Certainty::High, true, true));
        let r = detect(&Probe { build_mark: "release".into(), systemd: true, executable: Some("/opt/lisekmovie/app/bin/lisek-server".into()), ..probe() });
        assert_eq!((r.kind, r.certainty, r.can_restart), (Kind::Release, Certainty::High, true));
        assert_eq!(r.evidence, vec!["build_mark"]);
    }

    #[test]
    fn without_a_mark_the_machine_tells() {
        let conf = "# Written by install-linux.sh\nMETHOD=release\nINSTALLED_VERSION='v1.0.0-beta'\n";
        let r = detect(&Probe { install_conf: Some(conf.into()), ..probe() });
        assert_eq!((r.kind, r.certainty), (Kind::Release, Certainty::High));
        assert_eq!(r.installed_version.as_deref(), Some("v1.0.0-beta"));
        assert_eq!(r.prefix.as_deref(), Some("/opt/lisekmovie"));

        let deb = detect(&Probe { dpkg_owned: true, ..probe() });
        assert_eq!((deb.kind, deb.certainty), (Kind::Deb, Certainty::High));

        let cgroup = detect(&Probe { cgroup: Some("0::/system.slice/docker-1a2b.scope\n".into()), ..probe() });
        assert_eq!((cgroup.kind, cgroup.certainty, cgroup.evidence[0].as_str()), (Kind::Docker, Certainty::Medium, "cgroup"));

        let dev = detect(&Probe { executable: Some("/home/me/LisekMovie-app/LisekMovie-Backend/target/debug/lisek-server".into()), ..probe() });
        assert_eq!((dev.kind, dev.certainty, dev.can_restart), (Kind::Source, Certainty::Medium, false));

        let path = detect(&Probe { executable: Some("/opt/lisekmovie/app/bin/lisek-server".into()), ..probe() });
        assert_eq!((path.kind, path.certainty), (Kind::Release, Certainty::Medium));

        let nothing = detect(&Probe { executable: Some("/usr/local/bin/lisek-server".into()), ..probe() });
        assert_eq!((nothing.kind, nothing.certainty, nothing.can_restart), (Kind::Unknown, Certainty::Low, false));
    }

    /// Faza 45: "Kompilacja ze źródeł" with the mark (install-linux.sh), and
    /// without it: a plain `cargo build` copied out of `target`.
    #[test]
    fn a_source_build_with_and_without_the_mark() {
        let marked = detect(&Probe { build_mark: "source".into(), executable: Some("/opt/lisekmovie/app/bin/lisek-server".into()), commit_known: true, ..probe() });
        assert_eq!((marked.kind, marked.certainty, marked.evidence.as_slice()), (Kind::Source, Certainty::High, ["build_mark".to_owned()].as_slice()));
        let copied = detect(&Probe { executable: Some("/usr/local/bin/lisek-server".into()), commit_known: true, ..probe() });
        assert_eq!((copied.kind, copied.certainty, copied.evidence.as_slice()), (Kind::Source, Certainty::Low, ["git_commit".to_owned()].as_slice()));
        let in_target = detect(&Probe { executable: Some("/srv/LisekMovie-app/LisekMovie-Backend/target/release/lisek-server".into()), ..probe() });
        assert_eq!((in_target.kind, in_target.certainty), (Kind::Source, Certainty::Medium));
    }

    #[test]
    fn the_build_facts() {
        let b = build_from("1.0.0-beta", "e4dc5f172ff4da2470a9f6bcfa7fe916773ae2c4", "main", "2026-12-20T10:00:00+01:00", "1", "", "source", "");
        assert_eq!(b.short_commit.as_deref(), Some("e4dc5f1"));
        assert_eq!(b.commit_url.as_deref(), Some("https://github.com/LisekMovieApp/LisekMovie-app/commit/e4dc5f172ff4da2470a9f6bcfa7fe916773ae2c4"));
        assert!(b.dirty);
        assert_eq!((b.branch.as_deref(), b.distribution.as_deref(), b.date), (Some("main"), Some("source"), None));
        let unknown = build_from("1.0.0-beta", "", "", "", "", "me/fork", "", "");
        assert_eq!((unknown.commit, unknown.short_commit, unknown.dirty, unknown.repo.as_str()), (None, None, false, "me/fork"));
        assert_eq!(build_from("1", "zz", "", "", "", "", "", "").commit, None, "not a commit");
    }

    #[test]
    fn a_container_is_not_the_host_install() {
        // install.conf of the host is not visible in the container anyway,
        // but a copied one must not make a container look like "release".
        let c = detect(&Probe { install_conf: Some("METHOD=release\n".into()), dockerenv: true, ..probe() });
        assert_eq!(c.kind, Kind::Docker);
        assert!(c.evidence.iter().any(|e| e == "install_conf:release"));
        assert_eq!(conf_value("METHOD='docker'\n", "METHOD").as_deref(), Some("docker"));
        assert_eq!(conf_value("XMETHOD=x\n", "METHOD"), None);
    }
}
