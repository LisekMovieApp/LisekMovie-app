//! Faza 51: which series the files of a library are of, decided for the
//! whole library at once.
//!
//! One file's name is weak evidence: "Na Ratunek 112 - S01E01" next to
//! "Na ratunek 112 - S01E02" are one series, and "zlomowiskopl.s02e03" in
//! the folder "Złomowisko PL" is an episode of that series. So the folders
//! come first:
//!
//! 1. ids in the name of the series folder (`{tvdb-81189}`),
//! 2. the series folder: the one season folders are in, or the one that
//!    holds the episodes; discs, qualities and one episode's own release
//!    folder are looked through,
//! 3. for a folder that turns out to hold several series ("Downloads"),
//!    and for files directly in the library's folder, the titles in the
//!    names of the files, compared by [`compact_key`],
//! 4. one file's own name.
//!
//! What series already exist is the database's business: it matches an
//! [`SeriesIdentity`] with them by folder, id and key.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use regex::Regex;

use crate::naming::episode::{EpisodeName, Marker, read_episode};
use crate::naming::ids::{Ids, take_ids};
use crate::naming::key::{canonical_key, compact_key};
use crate::naming::movie::parse_movie_name;
use crate::naming::season::{Folder, folder_kind};
use crate::naming::title::{Title, better_spelling, first_words, read_title};
use crate::scanner::ScannedFile;

/// The series a file is of, as far as names tell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeriesIdentity {
    /// [`compact_key`] of the title, without the year.
    pub key: String,
    pub title: String,
    pub year: Option<i32>,
    pub ids: Ids,
    /// The series folder; `None` when the files lie among other series'.
    pub folder: Option<PathBuf>,
}

/// One file of a series library, placed.
#[derive(Debug, Clone)]
pub enum Placed {
    Episode { series: Arc<SeriesIdentity>, season: i32, name: EpisodeName },
    /// No season or episode in its name and folders.
    Unplaced,
}

/// Where a file lies among the folders of its library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Place {
    /// How many of the file's folders lead to the series folder (counted
    /// from the library's root); 0: the root itself.
    depth: usize,
    season: Option<i32>,
    /// The series' title is these first words of the folder's name.
    words: Option<usize>,
}

fn place(folders: &[String]) -> Place {
    let mut season = None;
    for at in (0..folders.len()).rev() {
        match folder_kind(&folders[at], at > 0) {
            Folder::Nothing => {}
            Folder::Season(n) => season = season.or(Some(n)),
            Folder::Pack { words, season: of } => {
                season = season.or(of);
                // `Show/Show.S01.1080p`: the outer folder is the series.
                let title = compact_key(first_words(&folders[at], words));
                let outer = at.checked_sub(1).map(|up| compact_key(&read_title(&folders[up]).title));
                if outer.is_some_and(|outer| !outer.is_empty() && (outer == title || outer.starts_with(&title) || title.starts_with(&outer))) {
                    return Place { depth: at, season, words: None };
                }
                return Place { depth: at + 1, season, words: Some(words) };
            }
            Folder::Other => return Place { depth: at + 1, season, words: None },
        }
    }
    Place { depth: 0, season, words: None }
}

struct Member {
    file: usize,
    place: Place,
    name: Option<EpisodeName>,
    title: Title,
    key: String,
}

/// Places every file: `result[i]` is for `files[i]`.
pub fn place_files(files: &[ScannedFile]) -> Vec<Placed> {
    let mut groups: BTreeMap<PathBuf, Vec<Member>> = BTreeMap::new();
    for (index, file) in files.iter().enumerate() {
        let stem = file.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let place = place(&file.folders);
        let mut folder = file.root.clone();
        folder.extend(&file.folders[..place.depth]);
        // An episode in its own release folder: the folder is the one with
        // the full name, the file may be "abc-102.mkv".
        let own = read_episode(&stem);
        let name = match &own {
            Some(name) if name.marker == Marker::Full => own,
            _ => file.folders[place.depth..].iter().rev().find_map(|f| read_episode(f).filter(|n| n.marker == Marker::Full)).or(own),
        };
        let title = name.as_ref().map(|n| read_title(&n.prefix)).unwrap_or_default();
        let key = if title.title.is_empty() { String::new() } else { compact_key(&title.title) };
        groups.entry(folder).or_default().push(Member { file: index, place, name, title, key });
    }

    let mut out: Vec<Placed> = vec![Placed::Unplaced; files.len()];
    for (folder, members) in groups {
        place_group(files, &folder, members, &mut out);
    }
    out
}

fn place_group(files: &[ScannedFile], folder: &Path, members: Vec<Member>, out: &mut [Placed]) {
    let at_root = members.first().is_none_or(|m| m.place.depth == 0);
    let folder_name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // Packs of one series agree on how many words its title is.
    let words = members.iter().find_map(|m| m.place.words);
    let named = match words {
        Some(words) => {
            let (whole, short) = (read_title(&folder_name), read_title(first_words(&folder_name, words)));
            Title { title: short.title, year: whole.year.or(short.year), ids: whole.ids }
        }
        None => read_title(&folder_name),
    };
    let folder_key = compact_key(&named.title);

    let one = !at_root && !holds_several(&members, &folder_key) || at_root && speaks_with_one_voice(&members);
    if one {
        // At the library's root the files' own title is better than the
        // name of a folder that may be called "TV".
        let titles: Vec<&Member> = members.iter().filter(|m| !m.key.is_empty()).collect();
        let base = if at_root && let Some(first) = titles.first() { first.title.clone() } else { named.clone() };
        let key = if base.title.is_empty() { folder_key } else { compact_key(&base.title) };
        let mut title = if base.title.is_empty() { folder_name.clone() } else { base.title.clone() };
        for member in &titles {
            if member.key == key {
                title = better_spelling(&title, &member.title.title).to_owned();
            }
        }
        let series = Arc::new(SeriesIdentity {
            key,
            title,
            year: named.year.filter(|_| !at_root).or_else(|| shared(titles.iter().map(|m| m.title.year))),
            ids: if named.ids.is_empty() || at_root { shared_ids(&members, files) } else { named.ids },
            folder: Some(folder.to_path_buf()),
        });
        for member in members {
            settle(member, Some(&series), out);
        }
        return;
    }

    // Several series: each title is one, spelled as its best file does.
    let mut series: HashMap<(String, Option<i32>), Arc<SeriesIdentity>> = HashMap::new();
    let mut titles: HashMap<(String, Option<i32>), String> = HashMap::new();
    for member in members.iter().filter(|m| !m.key.is_empty()) {
        let title = titles.entry((member.key.clone(), member.title.year)).or_insert_with(|| member.title.title.clone());
        *title = better_spelling(title, &member.title.title).to_owned();
    }
    for member in members {
        let of = (member.key.clone(), member.title.year);
        // A file without a title of its own among several series: nothing
        // says whose it is.
        let known = titles.get(&of).map(|title| {
            Arc::clone(series.entry(of.clone()).or_insert_with(|| {
                Arc::new(SeriesIdentity { key: of.0.clone(), title: title.clone(), year: of.1, ids: Ids::new(), folder: None })
            }))
        });
        settle(member, known.as_ref(), out);
    }
}

fn settle(member: Member, series: Option<&Arc<SeriesIdentity>>, out: &mut [Placed]) {
    let (Some(mut name), Some(series)) = (member.name, series) else { return };
    if series.key.is_empty() {
        return;
    }
    let season = match (name.marker, name.season, member.place.season) {
        (_, Some(season), _) => season,
        (_, None, Some(season)) => {
            // `Show 105.avi` in "Season 1": the season is in the number.
            if name.marker == Marker::Number && season > 0 && name.episode / 100 == season && (101..1000).contains(&name.episode) && name.episode % 100 > 0 {
                name.episode %= 100;
            }
            season
        }
        // Numbered through from the start, as anime is: season 1.
        (Marker::Episode, None, None) => 1,
        // A bare number needs the folder to say what it is a number of.
        (Marker::Number, None, None) if series.folder.is_some() && (member.key.is_empty() || member.key == series.key) => 1,
        _ => return,
    };
    out[member.file] = Placed::Episode { series: Arc::clone(series), season, name };
}

/// Whether the folder is one people keep several series in.
fn holds_several(members: &[Member], folder_key: &str) -> bool {
    // Season folders, or a season pack: a series.
    if members.iter().any(|m| m.place.season.is_some()) {
        return false;
    }
    let titles: HashSet<&str> = members.iter().filter(|m| !m.key.is_empty()).map(|m| m.key.as_str()).collect();
    if titles.len() < 2 {
        // One title that has nothing to do with the folder's name is still
        // one series; the folder names it.
        return false;
    }
    if titles.iter().any(|t| *t == folder_key || (folder_key.chars().count() > 3 && (t.starts_with(folder_key) || folder_key.starts_with(t)))) {
        return false;
    }
    !titles_of_episodes(members, titles.len())
}

/// "Pilot - S01E01", "The Fire - S01E02", ...: the text before the number
/// is the episode's own title, each used once, in one unbroken season.
fn titles_of_episodes(members: &[Member], titles: usize) -> bool {
    let mut numbers: Vec<(i32, i32)> = members.iter().filter_map(|m| m.name.as_ref()).map(|n| (n.season.unwrap_or(1), n.episode)).collect();
    if titles < 3 || titles != numbers.len() {
        return false;
    }
    numbers.sort_unstable();
    numbers.windows(2).all(|w| w[0].0 == w[1].0 && w[0].1 + 1 == w[1].1)
}

/// Files directly in the library's folder: one series when its season
/// folders are there and the files agree on at most one title.
fn speaks_with_one_voice(members: &[Member]) -> bool {
    let titles: HashSet<&str> = members.iter().filter(|m| !m.key.is_empty()).map(|m| m.key.as_str()).collect();
    titles.len() <= 1 && (titles.is_empty() || members.iter().any(|m| m.place.season.is_some()))
}

/// The one value all of them that have any agree on.
fn shared<T: PartialEq + Copy>(values: impl Iterator<Item = Option<T>>) -> Option<T> {
    let mut found = None;
    for value in values.flatten() {
        match found {
            None => found = Some(value),
            Some(known) if known != value => return None,
            Some(_) => {}
        }
    }
    found
}

/// Ids from season folders and file names. An id on one episode is that
/// episode's; the series' own is on several of them.
fn shared_ids(members: &[Member], files: &[ScannedFile]) -> Ids {
    let mut seen: BTreeMap<(String, String), HashSet<i32>> = BTreeMap::new();
    for member in members {
        let file = &files[member.file];
        let stem = file.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut ids = take_ids(&stem).0;
        for folder in &file.folders[member.place.depth.min(file.folders.len())..] {
            ids.extend(take_ids(folder).0);
        }
        for id in ids {
            seen.entry(id).or_default().insert(member.name.as_ref().map_or(-1, |n| n.episode));
        }
    }
    let mut out = Ids::new();
    let mut disputed = HashSet::new();
    for ((kind, id), episodes) in seen {
        if episodes.len() >= 2 && out.insert(kind.clone(), id).is_some() {
            disputed.insert(kind);
        }
    }
    out.retain(|kind, _| !disputed.contains(kind));
    out
}

// ---- Films ------------------------------------------------------------------------------------

/// Faza 51: what names say about one file of a film library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MovieName {
    pub title: String,
    pub year: Option<i32>,
    pub ids: Ids,
    /// Which piece of a film cut into several files this is (`CD2`: 2).
    pub part: Option<i32>,
}

/// `Movie CD1`, `Movie (2010) - part2`, `Movie.pt1`. "Part 1" with a space
/// is left alone: it is how sequels are called.
static PART: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[\s._-]+(?:cd|dvd|disc|disk)[\s._-]?(\d{1,2})$|[\s._-]+(?:part|pt)(\d{1,2})$").expect("valid"));
/// `{edition-Director's Cut}`.
static EDITION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\{edition-[^}]*\}").expect("valid"));
/// Names cameras, discs and programs give: the folder knows better.
static NAMELESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:video|movie|film|main|feature|index|untitled|title(?: ?t?\d+)?|vts(?: \d+)*|\d{5}|playlist)$").expect("valid"));

fn read_movie(stem: &str, now_year: i32) -> MovieName {
    let (ids, rest) = take_ids(&EDITION.replace_all(stem, " "));
    let (rest, part) = match PART.captures(&rest) {
        Some(found) => {
            let number = found.get(1).or_else(|| found.get(2)).and_then(|m| m.as_str().parse().ok());
            (rest[..found.get(0).map_or(0, |m| m.start())].to_owned(), number)
        }
        None => (rest, None),
    };
    let read = parse_movie_name(&rest, now_year);
    // "1917.mkv", "2012.mkv": the number is the title.
    if read.title.is_empty() {
        return MovieName { title: read_title(&rest).title, year: None, ids, part };
    }
    MovieName { title: read.title, year: read.year, ids, part }
}

/// Reads every file of a film library: `result[i]` is for `files[i]`. A
/// film's own folder (`Title (2009) [imdbid-tt1337032]/`) says more than
/// the file in it; a folder of many films says nothing about any of them.
pub fn read_movies(files: &[ScannedFile], now_year: i32) -> Vec<MovieName> {
    let mut folders: BTreeMap<PathBuf, (String, Vec<usize>)> = BTreeMap::new();
    let mut names = Vec::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
        let stem = file.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        names.push(read_movie(&stem, now_year));
        let depth = (0..file.folders.len()).rev().find(|at| folder_kind(&file.folders[*at], false) != Folder::Nothing).map_or(0, |at| at + 1);
        if depth > 0 {
            let mut folder = file.root.clone();
            folder.extend(&file.folders[..depth]);
            folders.entry(folder).or_insert_with(|| (file.folders[depth - 1].clone(), Vec::new())).1.push(index);
        }
    }
    for (name, members) in folders.into_values() {
        let folder = read_movie(&name, now_year);
        let key = compact_key(&folder.title);
        if folder.title.is_empty() {
            continue;
        }
        let keys: HashSet<String> = members.iter().map(|i| compact_key(&names[*i].title)).collect();
        let nameless = |i: &usize| names[*i].title.is_empty() || NAMELESS.is_match(&canonical_key(&names[*i].title));
        // "Movie", "Movie Director's Cut" are versions; "Movie 2" is not.
        let version = |other: &String| other.strip_prefix(key.as_str()).is_some_and(|rest| !rest.chars().any(char::is_numeric));
        let says_who = folder.year.is_some() || !folder.ids.is_empty();
        let own = (says_who && keys.len() == 1) || (keys.contains(&key) || says_who) && keys.iter().all(version) || members.iter().all(nameless) && members.len() == 1;
        if !own {
            continue;
        }
        for index in members {
            let file = &mut names[index];
            file.title = if compact_key(&file.title) == key { better_spelling(&folder.title, &file.title).to_owned() } else { folder.title.clone() };
            file.year = folder.year.or(file.year);
            for (kind, id) in &folder.ids {
                file.ids.entry(kind.clone()).or_insert_with(|| id.clone());
            }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn the_series_folder_is_found_through_what_lies_between() {
        let at = |names: &[&str]| {
            let p = place(&folders(names));
            (p.depth, p.season)
        };
        assert_eq!(at(&["Show"]), (1, None));
        assert_eq!(at(&["Show", "Season 1"]), (1, Some(1)));
        assert_eq!(at(&["Cartoons", "Show", "Sezon 2"]), (2, Some(2)));
        assert_eq!(at(&["Show", "Season 1", "Show.S01E02.1080p.WEB-GRP"]), (1, Some(1)));
        assert_eq!(at(&["Show", "1080p", "Season 1"]), (1, Some(1)));
        assert_eq!(at(&["Show", "Season 1", "CD1"]), (1, Some(1)));
        assert_eq!(at(&["Show", "Show.S03.720p.WEB-GRP"]), (1, Some(3)));
        assert_eq!(at(&["Anime", "Naruto Season 2"]), (2, Some(2)));
        assert_eq!(at(&["Show.Name.S01.1080p-GRP"]), (1, Some(1)));
        assert_eq!(at(&["Season 1"]), (0, Some(1)));
        assert_eq!(at(&["Show", "2"]), (1, Some(2)));
        assert_eq!(at(&["24", "24"]), (1, Some(24)));
        assert_eq!(at(&["24"]), (1, None));
        assert_eq!(at(&[]), (0, None));
    }
}
