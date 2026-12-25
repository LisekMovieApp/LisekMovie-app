//! The types of events, the same names in the API and in the settings of
//! the targets.

pub const MEDIA_ADDED: &str = "media.added";
pub const MEDIA_REUPLOADED: &str = "media.reuploaded";
pub const MEDIA_MISSING: &str = "media.missing";
pub const MEDIA_RESTORED: &str = "media.restored";
pub const SCAN_COMPLETED: &str = "library.scan_completed";
pub const WARNING_OPENED: &str = "warning.opened";
pub const REPORT_CREATED: &str = "report.created";
pub const RECORD_BROKEN: &str = "game.record_broken";
pub const ACHIEVEMENT_RARE: &str = "game.achievement_rare";
pub const DAILY_LEADER: &str = "game.daily_leader";
pub const DAILY_PERFECT: &str = "game.daily_perfect";
pub const UPDATE_AVAILABLE: &str = "server.update_available";
pub const HEALTH: &str = "server.health";
pub const WEEKLY: &str = "digest.weekly";

pub const ALL: &[&str] = &[
    MEDIA_ADDED,
    MEDIA_REUPLOADED,
    MEDIA_MISSING,
    MEDIA_RESTORED,
    SCAN_COMPLETED,
    WARNING_OPENED,
    REPORT_CREATED,
    RECORD_BROKEN,
    ACHIEVEMENT_RARE,
    DAILY_LEADER,
    DAILY_PERFECT,
    UPDATE_AVAILABLE,
    HEALTH,
    WEEKLY,
];

/// About the server itself: only for targets marked as administrative.
pub fn administrative(kind: &str) -> bool {
    kind.starts_with("server.")
}

/// The scope an API key needs, next to `events:read`, to be given `kind`.
pub fn extra_scope(kind: &str) -> Option<&'static str> {
    match kind {
        WARNING_OPENED | UPDATE_AVAILABLE | HEALTH => Some("warnings:read"),
        REPORT_CREATED => Some("reports:read"),
        RECORD_BROKEN | ACHIEVEMENT_RARE | DAILY_LEADER | DAILY_PERFECT => Some("games:read"),
        _ => None,
    }
}
