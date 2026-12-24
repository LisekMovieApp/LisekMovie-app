//! Faza 35: administrator statistics over every kind of content.
//!
//! Sessions of the video player (`playback_sessions`) and of everything
//! else (`activity_sessions`: music, audiobooks, e-books, TV channels)
//! meet in the `stat_sessions` view. Reading them for every request would
//! not scale with years of history, so two aggregates are kept up to date
//! in the background (`rollup`):
//!
//! - `stats_hourly` — per UTC hour and every filterable dimension except
//!   the title: totals, charts, heat maps, breakdowns, user rankings and
//!   active users;
//! - `stats_daily_items` — per local day and title: rankings, unique
//!   viewers, genres. It survives the retention of the sessions.
//!
//! Raw sessions are read only where the detail is the point (the session
//! list, drop-off, transcoding reasons, what is playing now) or when a
//! filter the daily aggregate does not keep (platform, device, browser,
//! play method) is set.
//!
//! Every query binds the filter the same way ([`bind_filter!`]): `$1`..`$12`,
//! queries add their own parameters from `$13`.

pub mod apps;
pub mod collect;
pub mod content;
pub mod devices;
pub mod library;
pub mod overview;
pub mod people;
pub mod rollup;
pub mod settings;
pub mod tv;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::AssertSqlSafe;
use uuid::Uuid;

/// Viewing below this does not count as a play (it still counts as time).
pub const MIN_PLAY_SECONDS: f64 = 20.0;

/// Every kind a session can be, in display order.
pub const KINDS: [&str; 8] = ["movie", "episode", "concert", "music", "audiobook", "ebook", "tv", "iptv"];

/// Group of a chart series: films/series/concerts are "video".
pub fn kind_family(kind: &str) -> &'static str {
    match kind {
        "movie" | "episode" | "concert" => "video",
        "music" => "music",
        "audiobook" => "audiobook",
        "ebook" => "ebook",
        "tv" | "iptv" => "tv",
        _ => "other",
    }
}

/// Grouping of charts over time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Granularity {
    Hour,
    Day,
    Week,
    Month,
}

impl Granularity {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "hour" => Some(Self::Hour),
            "day" => Some(Self::Day),
            "week" => Some(Self::Week),
            "month" => Some(Self::Month),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hour => "hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    /// A sensible grouping for a range: hours up to two days, days up to
    /// ~3 months, weeks up to a year, months beyond.
    pub fn auto(from: DateTime<Utc>, to: DateTime<Utc>) -> Self {
        let days = (to - from).num_hours() as f64 / 24.0;
        if days <= 2.0 {
            Self::Hour
        } else if days <= 100.0 {
            Self::Day
        } else if days <= 400.0 {
            Self::Week
        } else {
            Self::Month
        }
    }
}

/// Which sessions a statistic covers. Empty lists mean "all".
#[derive(Debug, Clone)]
pub struct Filter {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    /// IANA zone of days and hours (the statistics setting).
    pub timezone: String,
    pub users: Vec<Uuid>,
    /// Libraries (films, series, concerts, music, books, IPTV).
    pub libraries: Vec<Uuid>,
    /// Own TV channels (they belong to no library).
    pub own_tv: bool,
    /// `KINDS` values.
    pub kinds: Vec<String>,
    pub platforms: Vec<String>,
    pub device_types: Vec<String>,
    /// Browser or `unknown`.
    pub browsers: Vec<String>,
    /// `direct_play`, `remux`, `transcode`.
    pub methods: Vec<String>,
    /// Faza 37: applications (`web`, `android`, `androidtv`, `desktop`, `ios`, `api`, `unknown`).
    pub apps: Vec<String>,
}

impl Filter {
    pub fn range(from: DateTime<Utc>, to: DateTime<Utc>, timezone: &str) -> Self {
        Self {
            from,
            to,
            timezone: timezone.to_owned(),
            users: Vec::new(),
            libraries: Vec::new(),
            own_tv: false,
            kinds: Vec::new(),
            platforms: Vec::new(),
            device_types: Vec::new(),
            browsers: Vec::new(),
            methods: Vec::new(),
            apps: Vec::new(),
        }
    }

    /// The same filter over the period of the same length right before.
    pub fn previous(&self) -> Self {
        let length = self.to - self.from;
        Self {
            from: self.from - length,
            to: self.from,
            ..self.clone()
        }
    }

    /// Filters the per-title aggregate does not keep.
    pub fn needs_raw(&self) -> bool {
        !(self.platforms.is_empty()
            && self.device_types.is_empty()
            && self.browsers.is_empty()
            && self.methods.is_empty()
            && self.apps.is_empty())
    }
}

/// Binds `$1`..`$12` of a filter.
#[macro_export]
macro_rules! bind_filter {
    ($query:expr, $f:expr) => {
        $query
            .bind($f.from)
            .bind($f.to)
            .bind(&$f.users)
            .bind(&$f.libraries)
            .bind($f.own_tv)
            .bind(&$f.kinds)
            .bind(&$f.platforms)
            .bind(&$f.device_types)
            .bind(&$f.browsers)
            .bind(&$f.methods)
            .bind(&$f.timezone)
            .bind(&$f.apps)
    };
}
pub use bind_filter;

/// The nil UUID: "no library" in the aggregates.
pub const NO_LIBRARY: &str = "'00000000-0000-0000-0000-000000000000'::uuid";

/// Conditions shared by every source, over columns named like the
/// aggregates (`user_id`, `library_key`, `kind`, ...), prefixed by `a`.
fn common(a: &str, library_key: &str) -> String {
    format!(
        "(cardinality($3::uuid[]) = 0 OR {a}user_id = ANY($3)) \
         AND ((cardinality($4::uuid[]) = 0 AND NOT $5::bool) OR {library_key} = ANY($4) OR ($5::bool AND {a}kind = 'tv')) \
         AND (cardinality($6::text[]) = 0 OR {a}kind = ANY($6))"
    )
}

fn dims(a: &str, browser: &str) -> String {
    format!(
        "(cardinality($7::text[]) = 0 OR {a}platform = ANY($7)) \
         AND (cardinality($8::text[]) = 0 OR {a}device_type = ANY($8)) \
         AND (cardinality($9::text[]) = 0 OR {browser} = ANY($9)) \
         AND (cardinality($10::text[]) = 0 OR {a}play_method = ANY($10)) \
         AND (cardinality($12::text[]) = 0 OR {a}app = ANY($12))"
    )
}

/// `WHERE` of `stats_hourly h`.
pub fn where_hourly() -> String {
    format!(
        "h.bucket >= date_trunc('hour', $1::timestamptz) AND h.bucket < $2::timestamptz AND $11::text IS NOT NULL AND {} AND {}",
        common("h.", "h.library_key"),
        dims("h.", "h.browser")
    )
}

/// `WHERE` of `stat_sessions s` (sessions that played at all).
pub fn where_raw() -> String {
    format!(
        "s.started_at >= $1::timestamptz AND s.started_at < $2::timestamptz AND s.active_seconds > 0 AND $11::text IS NOT NULL AND {} AND {}",
        common("s.", &format!("COALESCE(s.library_id, {NO_LIBRARY})")),
        dims("s.", "COALESCE(s.browser, 'unknown')")
    )
}

/// Ranges longer than this read the daily aggregate (unless hours are needed).
pub const DAILY_AFTER_DAYS: i64 = 35;

/// The aggregate rows of the filter as `(...) h`, with the columns of
/// `stats_hourly` plus `last_at`: hourly rows, or daily ones (`bucket` =
/// local midnight) for long ranges when `hours` are not needed.
pub fn rollup_from(f: &Filter, hours: bool) -> String {
    let cols = "h.user_id, h.library_key, h.kind, h.platform, h.device_type, h.browser, h.play_method, h.app, h.seconds, h.sessions, h.plays, h.completed";
    if hours || (f.to - f.from).num_days() <= DAILY_AFTER_DAYS {
        format!("(SELECT h.bucket, {cols}, h.bucket AS last_at FROM stats_hourly h WHERE {}) h", where_hourly())
    } else {
        format!(
            "(SELECT (h.day::timestamp AT TIME ZONE $11::text) AS bucket, {cols}, h.last_at FROM stats_daily h \
              WHERE h.day >= ($1::timestamptz AT TIME ZONE $11::text)::date \
                AND h.day <= (($2::timestamptz - interval '1 microsecond') AT TIME ZONE $11::text)::date AND {} AND {}) h",
            common("h.", "h.library_key"),
            dims("h.", "h.browser")
        )
    }
}

/// Rows per title and user for the filter, with the columns of
/// `stats_daily_items`: from the aggregate, or from the sessions when a
/// filter the aggregate does not keep is set. Used as `FROM (...) d`.
pub fn items_source(f: &Filter) -> String {
    if f.needs_raw() {
        format!(
            "SELECT s.user_id, COALESCE(s.library_id, {NO_LIBRARY}) AS library_key, s.kind, s.subject_id, s.group_id, \
                    s.active_seconds AS seconds, 1 AS sessions, (s.active_seconds >= {MIN_PLAY_SECONDS})::int AS plays, \
                    s.completed::int AS completed, {ABANDONED_RAW}::int AS abandoned, s.last_heartbeat_at AS last_at \
             FROM stat_sessions s WHERE {}",
            where_raw()
        )
    } else {
        format!(
            "SELECT d.user_id, d.library_key, d.kind, d.subject_id, d.group_id, d.seconds, d.sessions, d.plays, \
                    d.completed, d.abandoned, d.last_at \
             FROM stats_daily_items d \
             WHERE d.day >= ($1::timestamptz AT TIME ZONE $11::text)::date \
               AND d.day <= (($2::timestamptz - interval '1 microsecond') AT TIME ZONE $11::text)::date \
               AND {} AND {}",
            common("d.", "d.library_key"),
            UNUSED_DIMS
        )
    }
}

/// References `$7`..`$10` where they do not apply (PostgreSQL must know
/// every parameter's type).
const UNUSED_DIMS: &str = "cardinality($7::text[]) >= 0 AND cardinality($8::text[]) >= 0 \
     AND cardinality($9::text[]) >= 0 AND cardinality($10::text[]) >= 0 AND cardinality($12::text[]) >= 0";

/// "Abandoned" over `stat_sessions s`: not completed and no longer going.
pub const ABANDONED_RAW: &str =
    "(NOT s.completed AND (s.ended_at IS NOT NULL OR s.last_heartbeat_at <= now() - interval '2 minutes'))";

pub(crate) fn sql(text: String) -> AssertSqlSafe<String> {
    // Only fixed fragments are formatted in; every value is a bind.
    AssertSqlSafe(text)
}

/// Display title of a session subject or group by kind, as a scalar SQL
/// expression over `{kind}` and `{id}` columns.
///
/// Faza 51: the tables inside have aliases of their own (`sx`): `id` is often
/// `x.id` of the query around, and `series x WHERE x.id = x.id` is every
/// series there is ("more than one row returned by a subquery").
pub fn title_sql(kind: &str, id: &str, group: bool) -> String {
    // Faza 46: a removed item keeps its name (`media_removed`).
    let video = if group {
        format!("COALESCE((SELECT sx.title FROM series sx WHERE sx.id = {id}), (SELECT m.title FROM media_items m WHERE m.id = {id}), (SELECT r.title FROM media_removed r WHERE r.id = {id}))")
    } else {
        format!("COALESCE((SELECT m.title FROM media_items m WHERE m.id = {id}), (SELECT r.title FROM media_removed r WHERE r.id = {id}))")
    };
    let music = if group {
        format!("(SELECT a.title FROM music_albums a WHERE a.id = {id})")
    } else {
        format!("(SELECT t.title FROM music_tracks t WHERE t.id = {id})")
    };
    format!(
        "CASE WHEN {kind} IN ('movie', 'episode', 'concert') THEN {video} \
              WHEN {kind} = 'music' THEN {music} \
              WHEN {kind} = 'audiobook' THEN (SELECT b.title FROM audiobooks b WHERE b.id = {id}) \
              WHEN {kind} = 'ebook' THEN (SELECT b.title FROM ebooks b WHERE b.id = {id}) \
              WHEN {kind} = 'tv' THEN (SELECT c.name FROM tv_channels c WHERE c.id = {id}) \
              WHEN {kind} = 'iptv' THEN (SELECT c.name FROM live_channels c WHERE c.id = {id}) END"
    )
}

/// Subtitle (series of an episode, artist of a track or album, author).
pub fn subtitle_sql(kind: &str, id: &str, group: bool) -> String {
    let episode = if group {
        "NULL::text".to_owned()
    } else {
        format!(
            "(SELECT sx.title || ' · S' || lpad(COALESCE(m.season_number, 0)::text, 2, '0') || 'E' || lpad(COALESCE(m.episode_number, 0)::text, 2, '0') \
              FROM media_items m JOIN episodes e ON e.media_item_id = m.id JOIN series sx ON sx.id = e.series_id WHERE m.id = {id})"
        )
    };
    let music = if group {
        format!("(SELECT r.name FROM music_albums a JOIN music_artists r ON r.id = a.artist_id WHERE a.id = {id})")
    } else {
        format!("(SELECT r.name FROM music_tracks t JOIN music_artists r ON r.id = t.artist_id WHERE t.id = {id})")
    };
    format!(
        "CASE WHEN {kind} = 'episode' THEN {episode} \
              WHEN {kind} = 'music' THEN {music} \
              WHEN {kind} = 'audiobook' THEN (SELECT b.author FROM audiobooks b WHERE b.id = {id}) \
              WHEN {kind} = 'ebook' THEN (SELECT b.author FROM ebooks b WHERE b.id = {id}) END"
    )
}

/// Picture URL of a subject or group (poster, cover, channel logo).
pub fn image_sql(kind: &str, id: &str, group: bool) -> String {
    let video = if group {
        format!(
            "COALESCE((SELECT '/api/media/' || sx.representative_item_id || '/poster' FROM series sx WHERE sx.id = {id} AND sx.representative_item_id IS NOT NULL), \
                      '/api/media/' || {id} || '/poster')"
        )
    } else {
        format!(
            "CASE WHEN {kind} = 'episode' THEN COALESCE((SELECT '/api/media/' || sx.representative_item_id || '/poster' FROM episodes e \
                  JOIN series sx ON sx.id = e.series_id WHERE e.media_item_id = {id} AND sx.representative_item_id IS NOT NULL), '/api/media/' || {id} || '/poster') \
                  ELSE '/api/media/' || {id} || '/poster' END"
        )
    };
    let album = if group {
        id.to_owned()
    } else {
        format!("(SELECT t.album_id FROM music_tracks t WHERE t.id = {id})")
    };
    format!(
        "CASE WHEN {kind} IN ('movie', 'episode', 'concert') THEN {video} \
              WHEN {kind} = 'music' THEN '/api/music/albums/' || {album} || '/cover' \
              WHEN {kind} = 'audiobook' THEN '/api/audiobooks/books/' || {id} || '/cover' \
              WHEN {kind} = 'ebook' THEN '/api/ebooks/books/' || {id} || '/cover' \
              WHEN {kind} = 'tv' THEN '/api/tv/channels/' || {id} || '/logo' \
              WHEN {kind} = 'iptv' THEN '/api/livetv/channels/' || {id} || '/logo' END"
    )
}

/// One slice of a breakdown.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Breakdown {
    pub key: String,
    pub seconds: f64,
    pub sessions: i64,
    pub users: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;

    #[test]
    fn granularity_follows_the_range() {
        let to = Utc::now();
        assert_eq!(Granularity::auto(to - TimeDelta::hours(24), to), Granularity::Hour);
        assert_eq!(Granularity::auto(to - TimeDelta::days(30), to), Granularity::Day);
        assert_eq!(Granularity::auto(to - TimeDelta::days(365), to), Granularity::Week);
        assert_eq!(Granularity::auto(to - TimeDelta::days(800), to), Granularity::Month);
        assert_eq!(Granularity::parse("week").map(Granularity::as_str), Some("week"));
    }

    #[test]
    fn previous_period_has_the_same_length() {
        let to = Utc::now();
        let f = Filter::range(to - TimeDelta::days(7), to, "UTC");
        let p = f.previous();
        assert_eq!(p.to, f.from);
        assert_eq!(p.to - p.from, f.to - f.from);
    }

    #[test]
    fn only_dimension_filters_need_sessions() {
        let to = Utc::now();
        let mut f = Filter::range(to - TimeDelta::days(7), to, "UTC");
        f.users.push(Uuid::nil());
        f.kinds.push("music".into());
        assert!(!f.needs_raw());
        f.methods.push("transcode".into());
        assert!(f.needs_raw());
        assert!(items_source(&f).contains("stat_sessions"));
    }

    #[test]
    fn families() {
        assert_eq!(kind_family("concert"), "video");
        assert_eq!(kind_family("iptv"), "tv");
        assert_eq!(kind_family("music"), "music");
    }
}
