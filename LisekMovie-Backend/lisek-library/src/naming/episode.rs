//! TV episode filename parsing: the season, the episode (or a range of
//! them, or a day) and the text before it, from a file's name.
//!
//! The strongest marker wins: season and episode together (`S01E02`,
//! `1x02`, "Season 1 Episode 2" in many languages, `S2 - 05`), then a day
//! (`2024-03-05`), then an episode alone (`E05`, "Episode 5", ` - 05`,
//! `#5`), then a bare number (`05 - Title`), which only counts when the
//! folders say it is one. Which series a file is of is not decided here
//! but for the whole library at once: see [`crate::identity`].
//!
//! [`parse_episode`] is the older, one-file view of the same parser.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::clean::{normalize_separators, tidy_title};
use super::ids::take_ids;
use super::key::display_form;
use super::season::{Folder, SEASON_WORDS, folder_kind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEpisode {
    pub series_title: String,
    pub season: i32,
    pub episode: i32,
    /// `Some(n)` for a multi-episode file spanning `episode..=n`
    /// (`S01E02E03` or `S01E02-E03`), `None` for a single episode.
    pub end_episode: Option<i32>,
}

/// The file's own name plus whatever containing folder names are known, so
/// the parser can fall back to them when the filename alone is ambiguous.
/// `season_dir_name` is the immediate parent folder (e.g. `"Season 01"`);
/// `series_dir_name` is the show's root folder, one level further up (or
/// the same as `season_dir_name` for a flat, non-season-foldered layout —
/// callers building this from a real path just pass whatever folder levels
/// they have; both are optional since a scan can start anywhere).
#[derive(Debug, Clone, Copy, Default)]
pub struct EpisodePathContext<'a> {
    pub season_dir_name: Option<&'a str>,
    pub series_dir_name: Option<&'a str>,
}

/// How sure a number is an episode's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Marker {
    /// A number at the start or the end of the name, nothing more.
    Number,
    /// Said to be an episode, without a season.
    Episode,
    /// Season and episode, or a day.
    Full,
}

/// Faza 51: what a file's name says on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeName {
    /// The text before the marker, as written.
    pub prefix: String,
    pub season: Option<i32>,
    pub episode: i32,
    pub end_episode: Option<i32>,
    /// Year, month and day of a daily show; its season is the year and its
    /// episode the month and the day (305 for 5 March).
    pub aired: Option<(i32, u32, u32)>,
    pub marker: Marker,
}

/// "Episode" in the languages people name files in. Data, like
/// [`SEASON_WORDS`].
const EPISODE_WORDS: &str = "episodes?|episodio|episódio|épisode|ep|eps|odcinek|odc|folge|epizoda|epizód|epizod|díl|dil|rész|resz|afsnit|avsnitt|\
    aflevering|jakso|bölüm|bolum|серия|серії|серія|эпизод|επεισόδιο|الحلقة|حلقة|פרק|ตอนที่|ตอน|tập|第|エピソード|에피소드";
/// ... where the number comes first ("12. rész", "第12話").
const EPISODE_AFTER: &str = "rész|resz|bölüm|bolum|jakso|серия|серія|эпизод|話|话|集|回|화|회|odcinek|odc|avsnitt|afsnit|aflevering|díl|dil";

fn compile(pattern: &str) -> Regex {
    // Longer words first where one starts another is what the lists do.
    let seasons = format!("{SEASON_WORDS}|säsong|sæson|évad|temp\\.|σεζόν|季");
    Regex::new(&pattern.replace("{S}", &seasons).replace("{EA}", EPISODE_AFTER).replace("{E}", EPISODE_WORDS)).expect("valid")
}

/// Around a marker: the start, the end, or anything but a letter or digit.
/// A version of a release may follow the number (`05v2`).
static SXXEYY: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r"(?i)(?:^|[^\p{L}\p{N}])(s(\d{1,4})[\s._-]*(?:x|-)?(?:e|ep)[\s._-]*(\d{1,4})((?:[\s._]*[-+&]?[\s._]*(?:e|ep)\d{1,4}|-\d{1,3})*)[a-d]?(?:v\d)?)(?:[^\p{L}\p{N}]|$)",
    )
});
static NXM: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?i)(?:^|[^\p{L}\p{N}])((\d{1,2})x(\d{1,4})((?:[\s._]*[-+&]?[\s._]*(?:\d{1,2})?x\d{1,4}|-\d{1,3})*)(?:v\d)?)(?:[^\p{L}\p{N}]|$)"));
static WORDS: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?i)(?:^|[^\p{L}\p{N}])((?:{S})[\s._-]*(\d{1,4})[^\p{L}\p{N}]+(?:{E}|e)[\s._#-]*(\d{1,4}))(?:[^\p{N}]|$)"));
/// `2 сезон 5 серия`, `1. évad 2. rész`, `第1季第2集`.
static NUMBERS_FIRST: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?i)(?:^|[^\p{L}\p{N}])(第?\s*(\d{1,3})\s*[.]?\s*(?:{S}|期)[\s._,-]*第?\s*(\d{1,4})\s*[.]?\s*(?:{EA}))"));
/// `Naruto S2 - 05`, `Naruto Season 2 - 05`, `Naruto 2nd Season - 05`.
static SEASON_DASH: LazyLock<Regex> = LazyLock::new(|| {
    compile(r"(?i)[\s._]((?:(?:s|(?:{S})[\s._]*)(\d{1,2})|(\d)(?:st|nd|rd|th)[\s._]+season)[\s._]*[-–—][\s._]*(\d{1,4})(?:v\d)?)(?:[^\p{L}\p{N}]|$)")
});
static DAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\D)(((?:19|20)\d{2})[\s._-](\d{1,2})[\s._-](\d{1,2}))(?:\D|$)").expect("valid"));
static DAY_LAST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\D)((\d{1,2})[._-](\d{1,2})[._-]((?:19|20)\d{2}))(?:\D|$)").expect("valid"));

static SPECIAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[^\p{L}\p{N}])((?:sp|special|ova|oad|ona)[\s._#-]*(\d{1,3})(?:v\d)?)(?:[^\p{L}\p{N}]|$)").expect("valid"));
static EPISODE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?i)(?:^|[^\p{L}\p{N}])((?:(?:{E})[\s._#-]*|e|#)(\d{1,4})(?:v\d)?(?:[\s._]*[-+&][\s._]*(?:{E}|e)?[\s._]*(\d{1,4})\b)?)(?:[^\p{L}\p{N}]|話|话|集|回|$)"));
static EPISODE_LAST: LazyLock<Regex> = LazyLock::new(|| compile(r"(?i)(?:^|[^\p{L}\p{N}])((\d{1,4})[\s.]*(?:{EA}))(?:[^\p{L}\p{N}]|$)"));
static DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s_]([-–—][\s_]+(\d{1,4})(?:v\d)?(?:[-–—](\d{1,4}))?)(?:[\s_\[(]|$)").expect("valid"));
/// `02 - Title - 3`: a padded number in front is the episode, the one after the
/// last dash is of the title ("86 - Eighty Six - 05" is the other way round).
static PADDED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^((0\d{1,2})(?:v\d)?)[\s_]*[-–—.][\s_]+[^\d\s_]").expect("valid"));
static LEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:0*)?((\d{1,4})(?:v\d)?)(?:[\s._-]+\D|[\s._-]*$)").expect("valid"));
static TRAILING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[\s._-])((\d{1,4})(?:v\d)?)$").expect("valid"));
static GROUPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\[({][^\])}]*[\])}]").expect("valid"));
static LAST_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d{1,4})\D*$").expect("valid"));

fn number(found: &Captures<'_>, group: usize) -> Option<i32> {
    found.get(group).and_then(|m| m.as_str().parse().ok())
}

/// The last number of a run like `E02E03`, when it is an end of a range.
fn range_end(run: Option<&str>, first: i32) -> Option<i32> {
    let last: i32 = LAST_NUMBER.captures(run?)?[1].parse().ok()?;
    (last > first).then_some(last)
}

fn prefix(name: &str, found: &Captures<'_>, group: usize) -> String {
    name[..found.get(group).map_or(0, |m| m.start())].trim_end_matches(['[', '(', '{']).to_owned()
}

/// A number that is most likely a year.
fn year_like(n: i32) -> bool {
    (1900..=2099).contains(&n)
}

/// Season and episode, or a day.
fn full_marker(name: &str) -> Option<EpisodeName> {
    let make = |found: &Captures<'_>, season: i32, episode: i32, end: Option<i32>| EpisodeName {
        prefix: prefix(name, found, 1),
        season: Some(season),
        episode,
        end_episode: end,
        aired: None,
        marker: Marker::Full,
    };
    if let Some(found) = SXXEYY.captures(name) {
        let episode = number(&found, 3)?;
        return Some(make(&found, number(&found, 2)?, episode, range_end(found.get(4).map(|m| m.as_str()), episode)));
    }
    for found in NXM.captures_iter(name) {
        let episode = number(&found, 3)?;
        // `DD5.1x264`: a codec after a channel count.
        if matches!(episode, 264 | 265) {
            continue;
        }
        return Some(make(&found, number(&found, 2)?, episode, range_end(found.get(4).map(|m| m.as_str()), episode)));
    }
    for pattern in [&*WORDS, &*NUMBERS_FIRST] {
        if let Some(found) = pattern.captures(name) {
            return Some(make(&found, number(&found, 2)?, number(&found, 3)?, None));
        }
    }
    for (pattern, day_last) in [(&*DAY, false), (&*DAY_LAST, true)] {
        for found in pattern.captures_iter(name) {
            let (Some(year), Some(mut month), Some(mut day)) =
                (number(&found, if day_last { 4 } else { 2 }), number(&found, 3), number(&found, if day_last { 2 } else { 4 }))
            else {
                continue;
            };
            if day_last && month > 12 {
                std::mem::swap(&mut month, &mut day);
            }
            if (1..=12).contains(&month) && (1..=31).contains(&day) {
                let mut name = make(&found, year, month * 100 + day, None);
                name.aired = Some((year, month as u32, day as u32));
                return Some(name);
            }
        }
    }
    let found = SEASON_DASH.captures(name)?;
    let episode = number(&found, 4).filter(|n| !year_like(*n))?;
    Some(make(&found, number(&found, 2).or_else(|| number(&found, 3))?, episode, None))
}

/// Reads a file's name (without its extension). `None`: nothing in it can
/// be an episode's number.
pub fn read_episode(stem: &str) -> Option<EpisodeName> {
    let (_, name) = take_ids(&display_form(stem));
    if let Some(found) = full_marker(&name) {
        return Some(found);
    }
    // Brackets hold release tags, and numbers that are not episodes.
    let bare = GROUPS.replace_all(&name, " ");
    let mut bare = bare.trim().to_owned();
    if !bare.chars().any(char::is_alphanumeric) {
        // `[Group][Title][05][1080p]`: everything is in brackets.
        let mut parts = GROUPS.find_iter(&name).map(|m| m.as_str().trim_matches(|c| "[](){}".contains(c)).trim().to_owned()).skip(1);
        let title = parts.next()?;
        let episode = parts.find(|p| !p.is_empty() && p.len() <= 4 && p.trim_end_matches("v2").bytes().all(|b| b.is_ascii_digit()))?;
        bare = format!("{title} - {}", episode.trim_end_matches("v2"));
    }
    let bare = bare.as_str();
    let make = |found: &Captures<'_>, season: Option<i32>, episode: i32, end: Option<i32>, marker: Marker| EpisodeName {
        prefix: prefix(bare, found, 1),
        season,
        episode,
        end_episode: end,
        aired: None,
        marker,
    };
    if let Some(found) = SPECIAL.captures(bare) {
        return Some(make(&found, Some(0), number(&found, 2)?, None, Marker::Episode));
    }
    if let Some(found) = EPISODE.captures(bare) {
        let episode = number(&found, 2)?;
        return Some(make(&found, None, episode, number(&found, 3).filter(|end| *end > episode && !year_like(*end)), Marker::Episode));
    }
    if let Some(found) = EPISODE_LAST.captures(bare) {
        return Some(make(&found, None, number(&found, 2)?, None, Marker::Episode));
    }
    if let Some(found) = PADDED.captures(bare) {
        return Some(make(&found, None, number(&found, 2)?, None, Marker::Number));
    }
    for found in DASH.captures_iter(bare) {
        if let Some(episode) = number(&found, 2).filter(|n| !year_like(*n)) {
            return Some(make(&found, None, episode, number(&found, 3).filter(|end| *end > episode), Marker::Episode));
        }
    }
    if let Some(found) = LEADING.captures(bare)
        && let Some(episode) = number(&found, 2).filter(|n| !year_like(*n))
    {
        return Some(make(&found, None, episode, None, Marker::Number));
    }
    let words = normalize_separators(bare);
    let words: Vec<&str> = words.split(' ').collect();
    let untagged = super::clean::strip_release_tags(&words, true).join(" ");
    let found = TRAILING.captures(&untagged)?;
    let episode = number(&found, 2).filter(|n| !year_like(*n))?;
    Some(EpisodeName { prefix: prefix(&untagged, &found, 1), season: None, episode, end_episode: None, aired: None, marker: Marker::Number })
}

/// Parses `stem` (a video file's name without its extension) as a TV
/// episode, consulting `ctx`'s folder names only when the filename itself
/// carries no usable season/episode marker. Returns `None` when nothing in
/// the filename or its folder ancestry looks like an episode marker at
/// all — the caller should leave such a file for manual classification
/// rather than guess.
pub fn parse_episode(stem: &str, ctx: EpisodePathContext<'_>) -> Option<ParsedEpisode> {
    let name = read_episode(stem)?;
    let folder = ctx.season_dir_name.and_then(|dir| match folder_kind(dir, true) {
        Folder::Season(season) => Some(season),
        Folder::Pack { season, .. } => season,
        _ => None,
    });
    let from_name = tidy_title(&name.prefix);
    let from_folder = ctx.series_dir_name.map(tidy_title).filter(|t| !t.is_empty());
    let (season, series_title) = match (name.marker, name.season, folder) {
        (Marker::Full, Some(season), _) => (season, Some(from_name).filter(|t| !t.is_empty()).or(from_folder)),
        // "Episode Title - E02": the text before is the episode's title.
        (_, named, Some(season)) => (named.unwrap_or(season), from_folder.or(Some(from_name))),
        (Marker::Episode, named, None) if !from_name.is_empty() => (named.unwrap_or(1), Some(from_name)),
        _ => return None,
    };
    Some(ParsedEpisode { series_title: series_title.unwrap_or_default(), season, episode: name.episode, end_episode: name.end_episode })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_CTX: EpisodePathContext<'static> = EpisodePathContext {
        season_dir_name: None,
        series_dir_name: None,
    };

    #[test]
    fn standard_sxxeyy_marker() {
        let result = parse_episode("Show Name S01E02", NO_CTX);
        assert_eq!(
            result,
            Some(ParsedEpisode {
                series_title: "Show Name".into(),
                season: 1,
                episode: 2,
                end_episode: None
            })
        );
    }

    #[test]
    fn dotted_sxxeyy_with_episode_title_and_quality_tag() {
        let result = parse_episode("Show.Name.S01.E02.The.Episode.Title.1080p.WEB-DL", NO_CTX);
        let parsed = result.unwrap();
        assert_eq!(parsed.season, 1);
        assert_eq!(parsed.episode, 2);
        assert_eq!(parsed.series_title, "Show Name");
    }

    #[test]
    fn multi_episode_directly_concatenated() {
        let result = parse_episode("Show Name S01E02E03", NO_CTX);
        assert_eq!(
            result,
            Some(ParsedEpisode {
                series_title: "Show Name".into(),
                season: 1,
                episode: 2,
                end_episode: Some(3)
            })
        );
    }

    #[test]
    fn multi_episode_dash_separated() {
        let result = parse_episode("Show Name S01E02-E03", NO_CTX);
        let parsed = result.unwrap();
        assert_eq!((parsed.episode, parsed.end_episode), (2, Some(3)));
    }

    #[test]
    fn trailing_year_after_sxxeyy_is_never_read_as_an_end_episode() {
        // A dated special ("...S01E02 2020.mkv") must not have "2020" read
        // as an end-episode of a bogus multi-episode range.
        let result = parse_episode("Show Name S01E02 2020", NO_CTX);
        let parsed = result.unwrap();
        assert_eq!(parsed.end_episode, None);
    }

    #[test]
    fn classic_nxm_format() {
        let result = parse_episode("Show Name 1x02", NO_CTX);
        assert_eq!(
            result,
            Some(ParsedEpisode {
                series_title: "Show Name".into(),
                season: 1,
                episode: 2,
                end_episode: None
            })
        );
    }

    #[test]
    fn nxm_format_is_not_confused_with_a_bare_resolution_tag() {
        // "1920x1080" must never parse as season 1920 / episode 1080 — the
        // season capture group is capped at two digits, which "1920"
        // (four digits) can never satisfy.
        let result = parse_episode("Show Name 1920x1080", NO_CTX);
        assert_eq!(result, None);
    }

    #[test]
    fn spelled_out_season_and_episode() {
        let result = parse_episode("Show Name Season 1 Episode 2", NO_CTX);
        let parsed = result.unwrap();
        assert_eq!((parsed.season, parsed.episode), (1, 2));
    }

    #[test]
    fn season_folder_plus_bare_episode_marker_in_filename() {
        let ctx = EpisodePathContext {
            season_dir_name: Some("Season 01"),
            series_dir_name: Some("Show Name"),
        };
        let result = parse_episode("Episode Title - E02", ctx);
        assert_eq!(
            result,
            Some(ParsedEpisode {
                series_title: "Show Name".into(),
                season: 1,
                episode: 2,
                end_episode: None
            })
        );
    }

    #[test]
    fn specials_folder_maps_to_season_zero() {
        let ctx = EpisodePathContext {
            season_dir_name: Some("Specials"),
            series_dir_name: Some("Show Name"),
        };
        let result = parse_episode("A Behind The Scenes Special - E01", ctx);
        let parsed = result.unwrap();
        assert_eq!(parsed.season, 0);
    }

    #[test]
    fn series_title_falls_back_to_series_folder_when_filename_has_no_prefix() {
        let ctx = EpisodePathContext {
            season_dir_name: None,
            series_dir_name: Some("My Favorite Show"),
        };
        let result = parse_episode("S01E02", ctx);
        assert_eq!(result.unwrap().series_title, "My Favorite Show");
    }

    #[test]
    fn no_season_folder_and_no_marker_in_filename_is_unrecognized() {
        let ctx = EpisodePathContext {
            season_dir_name: Some("Show Name"),
            series_dir_name: Some("Show Name"),
        };
        let result = parse_episode("Some Episode Title With No Numbers", ctx);
        assert_eq!(result, None);
    }

    #[test]
    fn plain_filename_with_no_context_and_no_marker_is_unrecognized() {
        assert_eq!(parse_episode("Just A Title", NO_CTX), None);
    }
}
