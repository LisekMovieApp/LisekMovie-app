//! Faza 51: what a folder of a series library is: a season ("Season 01",
//! "Staffel 1", "S2", "第1季"), a season pack ("Show.Name.S01.1080p-GRP"),
//! a folder that says nothing (a disc, a quality, one episode's release),
//! or a series.

use std::sync::LazyLock;

use regex::Regex;

use super::clean::only_release_tags;
use super::ids::take_ids;
use super::key::canonical_key;

/// "Season" in the languages people name folders in, as [`canonical_key`]
/// writes them. A list of data: another language is another word here.
pub(crate) const SEASON_WORDS: &str = "season|seasons|series|serie|seria|serija|sezon|sezona|sezonul|sezonas|saison|staffel|temporada|temp|stagione|\
    seizoen|sasong|saeson|sesong|kausi|evad|hooaeg|zenavesona|сезон|σεζον|κυκλος|עונה|الموسم|موسم|सीजन|ซีซัน|시즌|シーズン|mua|phan|musim";

/// Folders of episodes outside the seasons (season 0).
const SPECIAL_NAMES: &[&str] = &[
    "special", "specials", "speciale", "specialen", "speciali", "speciales", "speciaux", "episodes speciaux", "episodios especiales", "especial",
    "especiales", "especiais", "sonderfolgen", "special episodes", "odcinki specjalne", "specialy", "bonusove", "spesial", "ova", "ovas", "oad", "ona",
    "спецвыпуски", "спешлы", "特别篇", "特別編", "特典", "スペシャル",
];

fn compile(pattern: &str) -> Regex {
    Regex::new(&pattern.replace("{W}", SEASON_WORDS)).expect("valid")
}

/// `Season 1`, `Season 01 (2019)`, `Saison 2 - Le retour`.
static WORD_FIRST: LazyLock<Regex> = LazyLock::new(|| compile(r"^(?:{W})\s?(\d{1,4})(?:\s.*)?$"));
/// `1. Staffel`, `2nd season`, `3 сезон`, `1ª temporada`.
static NUMBER_FIRST: LazyLock<Regex> = LazyLock::new(|| compile(r"^(\d{1,3})\s?(?:st|nd|rd|th|e|er|ere|eme|a|o|i|ma|й|я)?\s?(?:{W})(?:\s.*)?$"));
static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^s(\d{1,4})(?:\s.*)?$").expect("valid"));
/// `第1季`, `第一季`, `第2期`, `シーズン2` is among the words.
static COUNTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^第?\s?([0-9]{1,3}|[一二三四五六七八九十]{1,3})\s?(?:季|期|部|시즌|기)(?:\s.*)?$").expect("valid"));
static BARE_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{1,3}$").expect("valid"));

/// `Show Name Season 1`, `Show.Name.S01.1080p`.
static TITLE_WORD: LazyLock<Regex> = LazyLock::new(|| compile(r"^(.+?)\s(?:{W})\s?(\d{1,2})(?:\s.*)?$"));
static TITLE_LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?)\ss(\d{1,2})(?:\s.*)?$").expect("valid"));
/// `Show.Name.S01-S05.COMPLETE`: a series, not one season.
static TITLE_RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?)\ss\d{1,2}\s(?:to\s)?s?\d{1,2}(?:\s.*)?$").expect("valid"));

static DISC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:cd|dvd|disc|disk|bd|vol|volume)\s?\d{1,3}$").expect("valid"));
static HAS_EPISODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\s)(?:s\d{1,4}\s?x?e\d{1,4}|\d{1,2}x\d{2,4})(?:\D|$)").expect("valid"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    /// One season of the series the folder is in.
    Season(i32),
    /// A season (or `None`: several) together with the title it is of;
    /// `length`: how many words of the name the title is.
    Pack { words: usize, season: Option<i32> },
    /// Says nothing about the series: look one folder further out.
    Nothing,
    /// Anything else: a series, or a folder to keep series in.
    Other,
}

fn chinese(number: &str) -> Option<i32> {
    if let Ok(n) = number.parse() {
        return Some(n);
    }
    let digit = |c: char| "一二三四五六七八九".chars().position(|d| d == c).map(|p| p as i32 + 1);
    let chars: Vec<char> = number.chars().collect();
    match chars.as_slice() {
        ['十'] => Some(10),
        ['十', one] => Some(10 + digit(*one)?),
        [ten, '十'] => Some(10 * digit(*ten)?),
        [ten, '十', one] => Some(10 * digit(*ten)? + digit(*one)?),
        [one] => digit(*one),
        _ => None,
    }
}

/// What the folder called `name` is. `inside`: it is inside another folder
/// of the library; only then a bare number ("Show/2") can be a season.
pub fn folder_kind(name: &str, inside: bool) -> Folder {
    let (_, rest) = take_ids(name);
    let key = canonical_key(&rest);
    if DISC.is_match(&key) || HAS_EPISODE.is_match(&key) || only_release_tags(&rest) {
        return Folder::Nothing;
    }
    if SPECIAL_NAMES.contains(&key.as_str()) {
        return Folder::Season(0);
    }
    let number = |found: regex::Captures<'_>| found[1].parse::<i32>().ok();
    if let Some(season) = WORD_FIRST.captures(&key).and_then(number) {
        return Folder::Season(season);
    }
    if let Some(season) = NUMBER_FIRST.captures(&key).and_then(number) {
        return Folder::Season(season);
    }
    if let Some(season) = LETTER.captures(&key).and_then(number) {
        return Folder::Season(season);
    }
    if let Some(season) = COUNTED.captures(&key).and_then(|c| chinese(&c[1])) {
        return Folder::Season(season);
    }
    if inside && BARE_NUMBER.is_match(&key) {
        return key.parse().map(Folder::Season).unwrap_or(Folder::Other);
    }
    let words = |title: &str| title.split(' ').count();
    if let Some(found) = TITLE_RANGE.captures(&key) {
        return Folder::Pack { words: words(&found[1]), season: None };
    }
    for pattern in [&*TITLE_LETTER, &*TITLE_WORD] {
        if let Some(found) = pattern.captures(&key) {
            return Folder::Pack { words: words(&found[1]), season: found[2].parse().ok() };
        }
    }
    Folder::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn season_folders_in_many_languages() {
        for (name, season) in [
            ("Season 01", 1),
            ("Season 1", 1),
            ("season_2", 2),
            ("Season 01 (2019)", 1),
            ("Season 3 - The End", 3),
            ("SEASON.04", 4),
            ("S01", 1),
            ("s1", 1),
            ("S2024", 2024),
            ("Series 1", 1),
            ("Sezon 1", 1),
            ("Sezon 02", 2),
            ("Seria 3", 3),
            ("Staffel 1", 1),
            ("1. Staffel", 1),
            ("Saison 1", 1),
            ("Temporada 1", 1),
            ("1ª Temporada", 1),
            ("Stagione 2", 2),
            ("Seizoen 4", 4),
            ("Säsong 5", 5),
            ("Sæson 5", 5),
            ("Sesong 5", 5),
            ("Kausi 6", 6),
            ("7. évad", 7),
            ("Сезон 1", 1),
            ("2 сезон", 2),
            ("Σεζόν 3", 3),
            ("第1季", 1),
            ("第一季", 1),
            ("第十二季", 12),
            ("第2期", 2),
            ("シーズン2", 2),
            ("시즌 3", 3),
            ("2nd Season", 2),
            ("Specials", 0),
            ("Season 0", 0),
            ("Season 00", 0),
            ("Odcinki specjalne", 0),
            ("OVA", 0),
        ] {
            assert_eq!(folder_kind(name, true), Folder::Season(season), "{name}");
        }
        assert_eq!(folder_kind("2", true), Folder::Season(2));
        assert_eq!(folder_kind("24", false), Folder::Other, "a series called 24");
    }

    #[test]
    fn packs_name_the_series_too() {
        for (name, words, season) in [
            ("Show.Name.S01.1080p.WEB-DL.x265-GRP", 2, Some(1)),
            ("Show Name Season 1", 2, Some(1)),
            ("Show Name - Season 02", 2, Some(2)),
            ("Nazwa Serialu Sezon 3", 2, Some(3)),
            ("Show.Name.S01-S05.COMPLETE.720p", 2, None),
        ] {
            assert_eq!(folder_kind(name, false), Folder::Pack { words, season }, "{name}");
        }
    }

    #[test]
    fn folders_that_say_nothing_and_series() {
        for name in ["CD1", "Disc 2", "1080p", "BluRay x264", "Show.Name.S01E02.1080p.WEB-GRP", "Show 1x02"] {
            assert_eq!(folder_kind(name, true), Folder::Nothing, "{name}");
        }
        for name in ["Na ratunek 112", "Złomowisko PL", "The Office (US)", "1899", "Season", "Serial", "鬼灭之刃", "🦊", "World Series of Poker"] {
            assert_eq!(folder_kind(name, true), Folder::Other, "{name}");
        }
    }
}
