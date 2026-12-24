//! Faza 51: ids of metadata services written into names, by the conventions
//! of Jellyfin and Emby (`[imdbid-tt0133093]`, `[tmdbid=603]`), Plex
//! (`{tmdb-603}`), Sonarr and Radarr (`{tvdb-81189}`, `[tt0133093]`) and
//! Kodi (`{imdb=tt0133093}`), and an IMDb id standing on its own.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::{Captures, Regex};

/// Kind (`imdb`, `tmdb`, `tvdb`, `anidb`, `anilist`, `mal`) to id.
pub type Ids = BTreeMap<String, String>;

static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)
        [\[\{\(] \s*
        (imdb|tmdb|themoviedb|tvdb\d?|thetvdb|anidb\d?|anilist|mal|myanimelist)
        (?:[\s._-]*id)?
        \s* [-=:_\s] \s*
        (tt\d{5,10}|\d{1,10})
        \s* [\]\}\)]",
    )
    .expect("valid")
});
static IMDB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(^|[^\p{L}\p{N}])(tt\d{7,10})($|[^\p{L}\p{N}])").expect("valid"));
static EMPTY_BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\s*\]|\{\s*\}|\(\s*\)").expect("valid"));

fn kind_of(name: &str) -> &'static str {
    match name.to_ascii_lowercase().as_str() {
        "imdb" => "imdb",
        "tmdb" | "themoviedb" => "tmdb",
        "anilist" => "anilist",
        "mal" | "myanimelist" => "mal",
        n if n.starts_with("anidb") => "anidb",
        _ => "tvdb",
    }
}

/// The id as the services write it, or nothing when it cannot be one.
fn tidy(kind: &str, id: &str) -> Option<String> {
    let id = id.to_ascii_lowercase();
    if kind == "imdb" {
        // `[imdbid-0133093]`: some tools leave the letters out.
        let digits = id.strip_prefix("tt").unwrap_or(&id);
        return (digits.len() >= 5 && digits.bytes().any(|b| b != b'0')).then(|| format!("tt{digits:0>7}"));
    }
    let id = id.trim_start_matches('0');
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.to_owned())
}

/// Takes the ids out of `name`: what they are, and the name without them.
/// Of two ids of one kind the first counts.
pub fn take_ids(name: &str) -> (Ids, String) {
    let mut ids = Ids::new();
    // A name without spaces stays one: how it is written tells how to read it.
    let gap = if name.trim().contains(char::is_whitespace) { " " } else { "." };
    let rest = TAG.replace_all(name, |found: &Captures<'_>| {
        let kind = kind_of(&found[1]);
        if let Some(id) = tidy(kind, &found[2]) {
            ids.entry(kind.to_owned()).or_insert(id);
        }
        gap
    });
    let rest = IMDB.replace_all(&rest, |found: &Captures<'_>| {
        if let Some(id) = tidy("imdb", &found[2]) {
            ids.entry("imdb".to_owned()).or_insert(id);
        }
        format!("{}{}", &found[1], &found[3])
    });
    let rest = EMPTY_BRACKETS.replace_all(&rest, gap);
    (ids, rest.trim().to_owned())
}

/// Whether both name one service's id and the ids differ: two productions,
/// whatever their titles.
pub fn conflict(a: &Ids, b: &Ids) -> bool {
    a.iter().any(|(kind, id)| b.get(kind).is_some_and(|other| other != id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(name: &str) -> Vec<(String, String)> {
        take_ids(name).0.into_iter().collect()
    }

    #[test]
    fn every_convention_is_read() {
        for (name, kind, id) in [
            ("Chłopaki_z_baraków_Countdown_to_Liquor_Day (2009) [imdbid-tt1337032]", "imdb", "tt1337032"),
            ("The Matrix (1999) [tmdbid-603]", "tmdb", "603"),
            ("The Matrix (1999) [tmdbid=603]", "tmdb", "603"),
            ("The Matrix (1999) {tmdb-603}", "tmdb", "603"),
            ("The Matrix (1999) {imdb-tt0133093}", "imdb", "tt0133093"),
            ("Breaking Bad (2008) {tvdb-81189}", "tvdb", "81189"),
            ("Breaking Bad [tvdbid-81189]", "tvdb", "81189"),
            ("Naruto [anidbid-239]", "anidb", "239"),
            ("Naruto [anidb-239]", "anidb", "239"),
            ("Naruto [anilistid-20]", "anilist", "20"),
            ("Naruto [anilist=20]", "anilist", "20"),
            ("Movie (2009) [tt1337032]", "imdb", "tt1337032"),
            ("Movie.2009.tt1337032.1080p", "imdb", "tt1337032"),
            ("Movie [IMDBID-TT1337032]", "imdb", "tt1337032"),
            ("Movie [imdbid-1337032]", "imdb", "tt1337032"),
        ] {
            assert_eq!(ids(name), [(kind.to_owned(), id.to_owned())], "{name}");
        }
    }

    #[test]
    fn the_rest_of_the_name_is_left_clean() {
        assert_eq!(take_ids("The Matrix (1999) {tmdb-603} [imdbid-tt0133093]").1, "The Matrix (1999)");
        assert_eq!(ids("The Matrix (1999) {tmdb-603} [imdbid-tt0133093]").len(), 2);
        assert_eq!(take_ids("Movie (2009) [tt1337032]").1, "Movie (2009)");
    }

    #[test]
    fn words_that_only_look_like_ids_are_left_alone() {
        for name in ["Matt1234567", "tt12", "Show [tvdbid-0]", "Show [1080p]", "Show (2009)", "Battle 1234567"] {
            assert!(ids(name).is_empty(), "{name}: {:?}", ids(name));
        }
    }

    #[test]
    fn two_ids_of_one_service_are_two_productions() {
        let (a, b, c) = (take_ids("A {tvdb-1}").0, take_ids("A {tvdb-2}").0, take_ids("A {imdb-tt0000005}").0);
        assert!(conflict(&a, &b));
        assert!(!conflict(&a, &c) && !conflict(&a, &a));
    }
}
