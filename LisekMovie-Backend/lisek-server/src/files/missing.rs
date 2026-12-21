//! Faza 46 (P4): missing files, decided by pure functions (tested without a
//! database or a disk).
//!
//! - **Two checks**: the first time a file is not there the item becomes
//!   `suspect` (nobody sees it); only a second check at least `gap` later
//!   makes it `missing`. A file moved for a moment never raises a warning.
//! - **Self-healing**: the file is back, the state is cleared.
//! - **Storage unavailable**: a library folder that cannot be read, or too
//!   many files gone at once in one folder (more than `mass_percent` % and
//!   more than `mass_min` files): nothing is marked; one alert instead.
//! - **Uploads in progress**: a file with a temporary name (`.part`, `.tmp`,
//!   ...) is never scanned. A file modified less than `stable_seconds` ago
//!   is looked at twice, a moment apart (`growth_probe`): one still growing
//!   waits, and the scan comes back for it by itself after `stable_seconds`.

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The file is not there.
    NotFound,
    /// It is there but cannot be read (permissions).
    NoAccess,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::NotFound => "not_found",
            Reason::NoAccess => "no_access",
        }
    }
}

/// What one check saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    Present,
    Absent(Reason),
}

/// An item's file state as stored (`file_state`, `missing_since`, `missing_checked_at`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    pub level: Level,
    pub since: Option<DateTime<Utc>>,
    pub checked: Option<DateTime<Utc>>,
    pub reason: Option<Reason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Level {
    #[default]
    Present,
    Suspect,
    Missing,
}

impl Level {
    pub fn db(self) -> Option<&'static str> {
        match self {
            Level::Present => None,
            Level::Suspect => Some("suspect"),
            Level::Missing => Some("missing"),
        }
    }
    pub fn from_db(text: Option<&str>) -> Self {
        match text {
            Some("missing") => Level::Missing,
            Some("suspect") => Level::Suspect,
            _ => Level::Present,
        }
    }
}

/// The next state after one check.
pub fn next(prev: State, seen: Seen, now: DateTime<Utc>, gap: Duration) -> State {
    match seen {
        Seen::Present => State::default(),
        Seen::Absent(reason) => match prev.level {
            Level::Present => State { level: Level::Suspect, since: Some(now), checked: Some(now), reason: Some(reason) },
            Level::Suspect => {
                let first = prev.since.unwrap_or(now);
                if now - first >= gap {
                    State { level: Level::Missing, since: Some(first), checked: Some(now), reason: Some(reason) }
                } else {
                    // Too soon: the first sighting stays the reference.
                    State { level: Level::Suspect, since: Some(first), checked: Some(now), reason: Some(reason) }
                }
            }
            Level::Missing => State { level: Level::Missing, since: prev.since.or(Some(now)), checked: Some(now), reason: Some(reason) },
        },
    }
}

/// What to do with one library folder's results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Apply each item's result.
    Apply,
    /// The folder cannot be read: change nothing, raise one alert.
    FolderUnavailable,
    /// Too many files gone at once: change nothing, raise one alert.
    MassMissing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    pub mass_percent: u32,
    pub mass_min: usize,
}

/// One root: `total` items known there, `absent` of them not found now.
pub fn verdict(root_readable: bool, total: usize, absent: usize, t: Thresholds) -> Verdict {
    if !root_readable {
        return Verdict::FolderUnavailable;
    }
    if absent > t.mass_min && (absent as u64) * 100 > (total.max(1) as u64) * u64::from(t.mass_percent) {
        return Verdict::MassMissing;
    }
    Verdict::Apply
}

/// Temporary names of files still being copied (the settings' default list).
#[cfg(test)]
pub const DEFAULT_TEMP: &[&str] = &[".part", ".tmp", ".filepart", ".crdownload", ".!qb", ".partial", ".download", "~"];

/// A temporary file name (a download or copy in progress).
pub fn is_temporary(name: &str, suffixes: &[String]) -> bool {
    let lower = name.to_lowercase();
    lower.starts_with("~$") || lower.starts_with(".~") || suffixes.iter().any(|s| !s.is_empty() && lower.ends_with(&s.to_lowercase()))
}

/// How long a fresh file is watched before it counts as copied: long
/// enough to see a copy that is still writing, short enough for a scan.
pub fn growth_probe(stable_seconds: u32) -> std::time::Duration {
    std::time::Duration::from_secs(u64::from(stable_seconds.clamp(1, 60)).min(3))
}

/// The file has not changed for `stable_seconds`: the copy is over. A file
/// without a modification time is taken as settled (some network file systems).
pub fn settled(modified: Option<DateTime<Utc>>, now: DateTime<Utc>, stable_seconds: i64) -> bool {
    match modified {
        None => true,
        // A time in the future (clock skew): not settled until it is past.
        Some(m) => now - m >= Duration::seconds(stable_seconds),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-21T10:00:00Z").unwrap().with_timezone(&Utc) + Duration::minutes(minutes)
    }

    #[test]
    fn two_checks_then_missing() {
        let gap = Duration::minutes(10);
        let gone = Seen::Absent(Reason::NotFound);
        let s1 = next(State::default(), gone, at(0), gap);
        assert_eq!((s1.level, s1.since), (Level::Suspect, Some(at(0))));
        let s2 = next(s1, gone, at(5), gap);
        assert_eq!((s2.level, s2.since), (Level::Suspect, Some(at(0))), "too soon");
        let s3 = next(s2, gone, at(10), gap);
        assert_eq!((s3.level, s3.since, s3.checked), (Level::Missing, Some(at(0)), Some(at(10))));
        let s4 = next(s3, gone, at(60), gap);
        assert_eq!((s4.level, s4.since), (Level::Missing, Some(at(0))), "keeps the first time");
    }

    #[test]
    fn self_healing() {
        let gap = Duration::minutes(10);
        let missing = State { level: Level::Missing, since: Some(at(0)), checked: Some(at(30)), reason: Some(Reason::NotFound) };
        assert_eq!(next(missing, Seen::Present, at(40), gap), State::default());
        let suspect = next(State::default(), Seen::Absent(Reason::NoAccess), at(0), gap);
        assert_eq!(next(suspect, Seen::Present, at(1), gap).level, Level::Present, "moved for a moment");
        assert_eq!(Level::from_db(Level::Missing.db()), Level::Missing);
        assert_eq!(Level::from_db(None), Level::Present);
    }

    #[test]
    fn storage_unavailable_never_marks() {
        let t = Thresholds { mass_percent: 20, mass_min: 10 };
        assert_eq!(verdict(false, 100, 0, t), Verdict::FolderUnavailable);
        assert_eq!(verdict(true, 100, 100, t), Verdict::MassMissing, "a whole disk gone");
        assert_eq!(verdict(true, 100, 21, t), Verdict::MassMissing);
        assert_eq!(verdict(true, 100, 20, t), Verdict::Apply, "20% exactly is fine");
        assert_eq!(verdict(true, 30, 10, t), Verdict::Apply, "not more than 10 files");
        assert_eq!(verdict(true, 30, 11, t), Verdict::MassMissing);
        assert_eq!(verdict(true, 5, 5, t), Verdict::Apply, "a small library may lose all its 5 files");
        assert_eq!(verdict(true, 0, 0, t), Verdict::Apply);
    }

    #[test]
    fn uploads_in_progress() {
        let temp: Vec<String> = DEFAULT_TEMP.iter().map(|s| s.to_string()).collect();
        for name in ["Film.mkv.part", "Film.MKV.TMP", "a.mkv.filepart", "a.mkv.crdownload", "a.mkv.!qB", "a.mkv~", "~$a.mkv"] {
            assert!(is_temporary(name, &temp), "{name}");
        }
        for name in ["Film.mkv", "Partyzant (1990).mkv", "tmp.mkv"] {
            assert!(!is_temporary(name, &temp), "{name}");
        }
        let now = at(0);
        assert!(!settled(Some(now - Duration::seconds(30)), now, 60), "still growing");
        assert!(settled(Some(now - Duration::seconds(60)), now, 60));
        assert!(!settled(Some(now + Duration::seconds(5)), now, 60), "a time in the future");
        assert!(settled(None, now, 60));
        assert_eq!(growth_probe(60), std::time::Duration::from_secs(3));
        assert_eq!(growth_probe(0), std::time::Duration::from_secs(1));
    }
}
