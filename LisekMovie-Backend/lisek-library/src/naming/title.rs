//! Faza 51: the title and the year in the name of a series folder, or in
//! the part of a file name before its episode number.

use std::sync::LazyLock;

use regex::Regex;

use super::clean::{strip_release_tags, trim_title, words_of};
use super::ids::{Ids, take_ids};
use super::key::canonical_key;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Title {
    pub title: String,
    pub year: Option<i32>,
    pub ids: Ids,
}

/// `(2019)`, `[2019]`, `(2008-2013)`, `(2019- )`.
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\[(]\s*((?:18|19|20)\d{2})\s*(?:[-–—]\s*(?:\d{4})?\s*)?[\])]").expect("valid"));
static GROUPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\[({][^\])}]*[\])}]").expect("valid"));
/// A country or language in parentheses belongs to the title ("(US)").
static KEPT_GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\((?:[A-Z]{2,3}|\p{Lu}\p{Ll}+)\)$").expect("valid"));
static INITIALS_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[\s(])(?:\p{L}\.){2,}$").expect("valid"));
static BARE_YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:19[3-9]\d|20[0-4]\d)$").expect("valid"));
static ROMAJI_GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:\[[^\]]*\]\s*[_.]?)+").expect("valid"));

/// Reads a series title. Ids, the year, bracketed groups and release tags
/// are taken off; the title keeps its spelling.
pub fn read_title(name: &str) -> Title {
    let (ids, rest) = take_ids(name);
    let year = YEAR.captures(&rest).and_then(|c| c[1].parse().ok());
    let without_year = YEAR.replacen(&rest, 1, " ");
    // `[Group] Title - 05`: anime releases start with who made them.
    let unled = ROMAJI_GROUP.replace(&without_year, "");
    let body = if canonical_key(&unled).is_empty() { without_year.as_ref() } else { unled.as_ref() };
    let ungrouped = GROUPS.replace_all(body, |g: &regex::Captures<'_>| if KEPT_GROUP.is_match(&g[0]) { g[0].to_owned() } else { " ".to_owned() });
    let body = if canonical_key(&ungrouped).is_empty() { body.replace(['[', ']', '(', ')', '{', '}'], " ") } else { ungrouped.into_owned() };
    // An initialism keeps its last dot: "S.W.A.T.".
    let ends = |c: char| matches!(c, '.' | '_' | '-') || c.is_whitespace();
    let trimmed = if INITIALS_END.is_match(body.trim()) { body.trim().trim_start_matches(ends) } else { body.trim_matches(ends) };
    let (spaced, dotted) = words_of(trimmed);
    let words: Vec<&str> = spaced.split(' ').filter(|w| !w.is_empty()).collect();
    let mut words = strip_release_tags(&words, dotted);
    // A release writes the year without brackets: `Show.Name.2019.S01E01`.
    let mut found = year;
    if year.is_none() && dotted && words.len() > 1 && words.last().is_some_and(|w| BARE_YEAR.is_match(w)) {
        found = words.pop().and_then(|w| w.parse().ok());
    }
    Title { title: trim_title(&words.join(" ")), year: found, ids }
}

/// The start of `name` that holds its first `words` words.
pub fn first_words(name: &str, words: usize) -> &str {
    for (at, c) in name.char_indices() {
        if !c.is_alphanumeric() && canonical_key(&name[..at]).split(' ').filter(|w| !w.is_empty()).count() == words {
            return &name[..at];
        }
    }
    name
}

/// Of two spellings of one title the better one: with its accents, not all
/// in one letter case. Equal: `a`.
pub fn better_spelling<'a>(a: &'a str, b: &'a str) -> &'a str {
    let score = |t: &str| {
        let accents = t.chars().filter(|c| c.is_alphabetic() && !c.is_ascii()).count();
        let mixed = t.chars().any(char::is_uppercase) && t.chars().any(char::is_lowercase);
        let cased = t.chars().any(|c| c.is_uppercase() || c.is_lowercase());
        (accents.min(1), usize::from(mixed || !cased), t.split(' ').count())
    };
    if score(b) > score(a) { b } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(name: &str, title: &str, year: Option<i32>) {
        let read = read_title(name);
        assert_eq!((read.title.as_str(), read.year), (title, year), "{name}");
    }

    #[test]
    fn titles_keep_their_own_punctuation() {
        check("Na ratunek 112", "Na ratunek 112", None);
        check("Złomowisko PL", "Złomowisko PL", None);
        check("Marvel's Agents of S.H.I.E.L.D.", "Marvel's Agents of S.H.I.E.L.D.", None);
        check("S.W.A.T.", "S.W.A.T.", None);
        check("Spider-Man", "Spider-Man", None);
        check("Law & Order: Special Victims Unit", "Law & Order: Special Victims Unit", None);
        check("The Office (US)", "The Office (US)", None);
        check("Mr. Robot", "Mr. Robot", None);
        check("Who Wants to Be a Millionaire?", "Who Wants to Be a Millionaire?", None);
        check("Charlotte's Web", "Charlotte's Web", None);
        check("1899", "1899", None);
        check("Space 1999", "Space 1999", None);
        check("- Dash", "Dash", None);
        check("Name with space ", "Name with space", None);
        check("鬼灭之刃", "鬼灭之刃", None);
        check("Мастер и Маргарита", "Мастер и Маргарита", None);
        check("🦊 Lisek", "🦊 Lisek", None);
    }

    #[test]
    fn years_ids_groups_and_tags_come_off() {
        check("Show Name (2019)", "Show Name", Some(2019));
        check("Breaking Bad (2008-2013) [1080p]", "Breaking Bad", Some(2008));
        check("Breaking Bad (2008) {tvdb-81189}", "Breaking Bad", Some(2008));
        check("Show.Name.2019.1080p.WEB-DL.x265-GRP", "Show Name", Some(2019));
        check("Show.Name.GERMAN.720p.HDTV.x264", "Show Name", None);
        check("Show_Name_", "Show Name", None);
        check("[SubGroup] Naruto Shippuuden - ", "Naruto Shippuuden", None);
        check("[Naruto]", "Naruto", None);
        check("Show Name [BluRay] [HEVC]", "Show Name", None);
        assert_eq!(read_title("Breaking Bad (2008) {tvdb-81189}").ids["tvdb"], "81189");
    }

    #[test]
    fn the_better_spelling_wins() {
        assert_eq!(better_spelling("zlomowisko pl", "Złomowisko PL"), "Złomowisko PL");
        assert_eq!(better_spelling("Na ratunek 112", "Na Ratunek 112"), "Na ratunek 112");
        assert_eq!(better_spelling("Złomowisko PL", "ZLOMOWISKOPL"), "Złomowisko PL");
        assert_eq!(first_words("Show-Name - Season 02", 2), "Show-Name");
    }
}
