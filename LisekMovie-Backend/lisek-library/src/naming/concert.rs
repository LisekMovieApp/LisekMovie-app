//! Faza 28: concert recordings named like
//! `Artist - Title (Venue, 2019)`, `Artist - Live at Venue [2019-07-14]`,
//! `2019-07-14 - Artist - Venue`, or `Artist/Title (2019).mkv`, plus the
//! fields of a Kodi-style `.nfo` next to the file.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};


/// What a concert's file name (and NFO) says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedConcert {
    pub artist: Option<String>,
    /// The concert or tour ("Live in Paris", "World Tour 2019").
    pub title: String,
    pub venue: Option<String>,
    /// `YYYY-MM-DD` when the name has a full date.
    pub date: Option<String>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub description: Option<String>,
}

static ISO_DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b((?:19|20)\d{2})[-.](\d{2})[-.](\d{2})\b").unwrap());
static EU_DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d{2})[-.](\d{2})[-.]((?:19|20)\d{2})\b").unwrap());
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b((?:19|20)\d{2})\b").unwrap());
/// Quality and source tags that are not part of any name.
static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(2160p|1080p|1080i|720p|576p|480p|4k|uhd|hdr|bluray|blu-ray|bdrip|brrip|webrip|web-dl|webdl|hdtv|dvdrip|dvd|x264|x265|h264|h265|hevc|aac|ac3|dts|flac|pcm|remux|proper|repack)\b").unwrap()
});
static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\(\[]([^\)\]]*)[\)\]]").unwrap());
static LIVE_AT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:live|na żywo)\s+(?:at|in|w|z|@)\s+(.+)$").unwrap());

fn tidy(text: &str) -> String {
    let without = NOISE.replace_all(text, " ");
    let collapsed: Vec<&str> = without.split_whitespace().collect();
    collapsed.join(" ").trim_matches(|c: char| c == '-' || c == ',' || c == '.' || c.is_whitespace()).to_string()
}

fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// Dots and underscores as spaces (scene-style names), spaces collapsed;
/// dashes stay, they separate the parts.
fn spaces(text: &str) -> String {
    text.replace(['.', '_'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A full date in `text` (ISO or day-first), and the text without it.
fn take_full_date(text: &str) -> (Option<String>, Option<i32>, String) {
    for (re, iso) in [(&*ISO_DATE, true), (&*EU_DATE, false)] {
        if let Some(m) = re.captures(text) {
            let date = if iso { format!("{}-{}-{}", &m[1], &m[2], &m[3]) } else { format!("{}-{}-{}", &m[3], &m[2], &m[1]) };
            let year = date[..4].parse().ok();
            return (valid_date(&date).then_some(date), year, text.replace(&m[0], " "));
        }
    }
    (None, None, text.to_string())
}

/// Finds a date (or a year) in `text`; returns it and the text without it.
fn take_date(text: &str) -> (Option<String>, Option<i32>, String) {
    if let Some(m) = ISO_DATE.captures(text) {
        let date = format!("{}-{}-{}", &m[1], &m[2], &m[3]);
        let year = m[1].parse().ok();
        return (valid_date(&date).then_some(date), year, text.replace(&m[0], " "));
    }
    if let Some(m) = EU_DATE.captures(text) {
        let date = format!("{}-{}-{}", &m[3], &m[2], &m[1]);
        let year = m[3].parse().ok();
        return (valid_date(&date).then_some(date), year, text.replace(&m[0], " "));
    }
    if let Some(m) = YEAR.captures(text) {
        let year = m[1].parse().ok();
        return (None, year, text.replacen(&m[0], " ", 1));
    }
    (None, None, text.to_string())
}

fn valid_date(date: &str) -> bool {
    let parts: Vec<u32> = date.split('-').filter_map(|p| p.parse().ok()).collect();
    matches!(parts.as_slice(), [_, m, d] if (1..=12).contains(m) && (1..=31).contains(d))
}

/// Parses a concert file name. `parent` is the folder it is in (the
/// artist, when the name itself has none).
pub fn parse_concert(stem: &str, parent: Option<&str>) -> ParsedConcert {
    let text = stem.trim();
    let mut out = ParsedConcert::default();
    // "(Venue, 2019)" or "[2019]": take what the brackets hold.
    let mut bracketed: Vec<String> = Vec::new();
    let rest = BRACKETS
        .replace_all(text, |c: &regex::Captures| {
            bracketed.push(c[1].to_string());
            " ".to_string()
        })
        .to_string();
    let (date, year, rest) = take_full_date(&rest);
    let rest = spaces(&rest);
    let (_, plain_year, rest) = if date.is_none() { take_date(&rest) } else { (None, None, rest) };
    out.date = date;
    out.year = year.or(plain_year);
    for inner in &bracketed {
        let (date, year, left) = take_date(inner);
        if out.date.is_none() {
            out.date = date;
        }
        if out.year.is_none() {
            out.year = year;
        }
        let place = tidy(&left);
        if out.venue.is_none() && !place.is_empty() {
            out.venue = Some(place);
        }
    }
    let parts: Vec<String> = rest.split(" - ").map(tidy).filter(|p| !p.is_empty()).collect();
    let parts = if parts.len() == 1 && rest.contains('-') && !rest.contains(" - ") {
        // "Artist-Title" without spaces.
        rest.split('-').map(tidy).filter(|p| !p.is_empty()).collect()
    } else {
        parts
    };
    match parts.as_slice() {
        [] => {}
        [title] => {
            out.title = title.clone();
            out.artist = parent.map(|p| tidy(&spaces(p))).and_then(some);
        }
        [artist, title] => {
            out.artist = Some(artist.clone());
            out.title = title.clone();
        }
        [artist, title, venue, ..] => {
            out.artist = Some(artist.clone());
            out.title = title.clone();
            if out.venue.is_none() {
                out.venue = Some(venue.clone());
            }
        }
    }
    // "Live at Wembley" names the venue too.
    if out.venue.is_none()
        && let Some(m) = LIVE_AT.captures(&out.title)
    {
        out.venue = some(tidy(&m[1]));
    }
    if out.title.is_empty() {
        out.title = out.venue.clone().or_else(|| out.artist.clone()).unwrap_or_else(|| tidy(stem));
    }
    out
}

fn tag(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    let text = xml[start..end].trim();
    let text = text.strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")).unwrap_or(text);
    let decoded = text.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'");
    some(decoded.trim().to_string())
}

/// Fills what a Kodi-style NFO (`<musicvideo>` or `<movie>`) says over
/// the file name's guess. Only plain tags are read; anything odd is
/// ignored. At most 256 KiB are looked at.
pub fn apply_nfo(concert: &mut ParsedConcert, nfo: &str) {
    let xml = &nfo[..nfo.len().min(256 * 1024)];
    if let Some(title) = tag(xml, "title") {
        concert.title = title;
    }
    if let Some(artist) = tag(xml, "artist") {
        concert.artist = Some(artist);
    }
    if let Some(venue) = tag(xml, "venue").or_else(|| tag(xml, "studio")) {
        concert.venue = Some(venue);
    }
    if let Some(date) = tag(xml, "premiered").or_else(|| tag(xml, "aired")).filter(|d| valid_date(d.get(..10).unwrap_or(""))) {
        concert.year = date[..4].parse().ok();
        concert.date = Some(date[..10].to_string());
    } else if let Some(year) = tag(xml, "year").and_then(|y| y.parse().ok()) {
        concert.year = Some(year);
    }
    if let Some(genre) = tag(xml, "genre") {
        concert.genre = Some(genre);
    }
    if let Some(plot) = tag(xml, "plot") {
        concert.description = Some(plot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str) -> ParsedConcert {
        parse_concert(name, None)
    }

    #[test]
    fn artist_title_venue_and_year() {
        let c = p("Metallica - S&M (Berkeley, 1999)");
        assert_eq!((c.artist.as_deref(), c.title.as_str(), c.venue.as_deref(), c.year), (Some("Metallica"), "S&M", Some("Berkeley"), Some(1999)));
    }

    #[test]
    fn full_dates_in_both_orders() {
        let c = p("2019-07-14 - Rammstein - Stadion Śląski");
        assert_eq!((c.artist.as_deref(), c.title.as_str(), c.date.as_deref(), c.year), (Some("Rammstein"), "Stadion Śląski", Some("2019-07-14"), Some(2019)));
        let c = p("Kult - Koncert [14.02.2020] 1080p BluRay");
        assert_eq!((c.title.as_str(), c.date.as_deref(), c.venue), ("Koncert", Some("2020-02-14"), None));
    }

    #[test]
    fn live_at_names_the_venue() {
        let c = p("Queen - Live at Wembley Stadium (1986)");
        assert_eq!((c.title.as_str(), c.venue.as_deref(), c.year), ("Live at Wembley Stadium", Some("Wembley Stadium"), Some(1986)));
    }

    #[test]
    fn the_folder_is_the_artist_when_the_name_has_none() {
        let c = parse_concert("Unplugged in New York (1993)", Some("Nirvana"));
        assert_eq!((c.artist.as_deref(), c.title.as_str(), c.year), (Some("Nirvana"), "Unplugged in New York", Some(1993)));
    }

    #[test]
    fn three_parts_give_a_venue_and_dots_are_separators() {
        let c = p("Coldplay.-.Music.of.the.Spheres.-.Warszawa.2022");
        assert_eq!((c.artist.as_deref(), c.title.as_str(), c.venue.as_deref(), c.year), (Some("Coldplay"), "Music of the Spheres", Some("Warszawa"), Some(2022)));
    }

    #[test]
    fn an_nfo_wins_over_the_name() {
        let mut c = p("koncert");
        apply_nfo(
            &mut c,
            "<musicvideo><title>Live &amp; Loud</title><artist>Lady Pank</artist><premiered>2015-08-01</premiered><genre>Rock</genre><plot><![CDATA[Opis]]></plot></musicvideo>",
        );
        assert_eq!((c.title.as_str(), c.artist.as_deref(), c.date.as_deref(), c.year, c.genre.as_deref(), c.description.as_deref()),
            ("Live & Loud", Some("Lady Pank"), Some("2015-08-01"), Some(2015), Some("Rock"), Some("Opis")));
        let mut bad = p("x");
        apply_nfo(&mut bad, "<movie><premiered>2015-99-99</premiered><year>2014</year></movie>");
        assert_eq!((bad.date, bad.year), (None, Some(2014)));
    }
}
