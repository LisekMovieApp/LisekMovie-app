//! Faza 43: what the build says about itself, for the admin panel.
//!
//! - `LISEK_DISTRIBUTION`: where the build comes from, set by the place that
//!   builds it: `docker` (the Dockerfile), `release` (the GitHub release
//!   workflow), `source` (install-linux.sh / update-linux.sh), `deb` (a
//!   package). Empty: a local build.
//! - `LISEK_BUILD_COMMIT`: the commit (or `git rev-parse` here, when available).
//! - `LISEK_BUILD_DATE`: the time of the build (UTC, RFC 3339), or
//!   `SOURCE_DATE_EPOCH` for reproducible builds.
//!
//! The script runs again only when these variables change, never on every
//! commit (a local build may show an older commit; a release build never does).

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    for name in ["LISEK_DISTRIBUTION", "LISEK_BUILD_COMMIT", "LISEK_BUILD_DATE", "SOURCE_DATE_EPOCH"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    println!("cargo:rerun-if-changed=build.rs");

    let distribution = std::env::var("LISEK_DISTRIBUTION").unwrap_or_default();
    let distribution = match distribution.trim() {
        d @ ("docker" | "release" | "source" | "deb") => d.to_owned(),
        _ => String::new(),
    };
    let commit = std::env::var("LISEK_BUILD_COMMIT")
        .ok()
        .filter(|c| !c.trim().is_empty())
        .or_else(|| {
            Command::new("git")
                .args(["rev-parse", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .unwrap_or_default();
    let commit: String = commit.chars().filter(char::is_ascii_hexdigit).take(40).collect();
    let date = std::env::var("LISEK_BUILD_DATE").ok().filter(|d| !d.trim().is_empty()).unwrap_or_else(|| {
        let seconds = std::env::var("SOURCE_DATE_EPOCH")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
        rfc3339(seconds)
    });
    let date: String = date.chars().filter(|c| c.is_ascii_alphanumeric() || "-:+.TZ".contains(*c)).take(40).collect();

    println!("cargo:rustc-env=LISEK_DISTRIBUTION={distribution}");
    println!("cargo:rustc-env=LISEK_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=LISEK_BUILD_DATE={date}");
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
