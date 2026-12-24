//! Faza 51: what a file's or folder's name says an item is, to hold a
//! metadata provider's answer against. An id in a name is not always the
//! right one: TheTVDB's number written as TMDB's is another production there
//! ("Złomowisko PL" is TheTVDB 319295, TMDB 319295 is a Dutch series).

use std::path::Path;

use super::key::{compact_key, similarity};
use super::movie::parse_movie_name;
use super::title::read_title;

/// Below this two titles have nothing in common.
const UNLIKE: f64 = 0.5;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Claim {
    pub titles: Vec<String>,
    pub year: Option<i32>,
}

/// How a production fits a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// The same title, and no other year.
    Same,
    /// Nothing speaks for or against it (a translated title, a near one).
    Unsure,
    /// Another title; the years do not tell.
    Unlike,
    /// Another title and another year.
    Other,
}

impl Claim {
    /// A series by its folder; `title` and `year` are what is known of it
    /// where the folder says nothing.
    pub fn of_series(folder: Option<&Path>, title: &str, year: Option<i32>) -> Claim {
        let folder = folder.and_then(Path::file_name).map(|n| read_title(&n.to_string_lossy())).filter(|r| !compact_key(&r.title).is_empty());
        let read = folder.unwrap_or_else(|| read_title(title));
        Claim { titles: vec![read.title], year: read.year.or(year) }
    }

    /// A film by its file and the folder it is in; `now_year` bounds what is
    /// read as a year.
    pub fn of_film(file: &Path, year: Option<i32>, now_year: i32) -> Claim {
        let stem = file.file_stem().map(|n| parse_movie_name(&n.to_string_lossy(), now_year));
        let folder = file.parent().and_then(Path::file_name).map(|n| read_title(&n.to_string_lossy()));
        let known = year.or(stem.as_ref().and_then(|s| s.year)).or(folder.as_ref().and_then(|f| f.year));
        let titles = [stem.map(|s| s.title), folder.map(|f| f.title)].into_iter().flatten().filter(|t| !compact_key(t).is_empty()).collect();
        Claim { titles, year: known }
    }

    pub fn fit(&self, titles: &[&str], year: Option<i32>) -> Fit {
        let theirs: Vec<String> = titles.iter().map(|t| compact_key(t)).filter(|k| !k.is_empty()).collect();
        let mine: Vec<String> = self.titles.iter().map(|t| compact_key(t)).filter(|k| !k.is_empty()).collect();
        if theirs.is_empty() || mine.is_empty() {
            return Fit::Unsure;
        }
        let near = match (self.year, year) {
            (Some(a), Some(b)) => Some((a - b).abs() <= 1),
            _ => None,
        };
        let any = |same: &dyn Fn(&str, &str) -> bool| mine.iter().any(|m| theirs.iter().any(|t| same(m, t)));
        if any(&|m, t| m == t) {
            return if near == Some(false) { Fit::Unsure } else { Fit::Same };
        }
        // "Star Wars" of "Star Wars Episode IV".
        let part = |m: &str, t: &str| m.chars().count().min(t.chars().count()) >= 4 && (m.contains(t) || t.contains(m));
        if near == Some(true) || any(&part) || any(&|m, t| similarity(m, t) >= UNLIKE) {
            return Fit::Unsure;
        }
        if near == Some(false) { Fit::Other } else { Fit::Unlike }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_services_number_is_told_from_the_name() {
        let claim = Claim::of_series(Some(Path::new("/tv/Złomowisko_PL (2015) [tmdbid-319295]")), "złomowiskopl", None);
        assert_eq!(claim, Claim { titles: vec!["Złomowisko PL".into()], year: Some(2015) });
        assert_eq!(claim.fit(&["Madelief: Throwing with dolls", "Madelief: Met de poppen gooien"], Some(1994)), Fit::Other);
        assert_eq!(claim.fit(&["Madelief"], None), Fit::Unlike);
        assert_eq!(claim.fit(&["ZŁOMOWISKO pl"], Some(2015)), Fit::Same);
        assert_eq!(claim.fit(&[], Some(1994)), Fit::Unsure);
    }

    #[test]
    fn a_translated_title_is_no_other_production() {
        let film = Claim::of_film(Path::new("/f/Łowca androidów (1982) [tmdbid-78]/Lowca.androidow.1982.1080p.mkv"), None, 2026);
        assert_eq!(film.year, Some(1982));
        assert_eq!(film.fit(&["Blade Runner"], Some(1982)), Fit::Unsure);
        assert_eq!(film.fit(&["Łowca androidów", "Blade Runner"], Some(1982)), Fit::Same);
        let wars = Claim::of_film(Path::new("/f/Star Wars Episode IV (1977).mkv"), None, 2026);
        assert_eq!(wars.fit(&["Gwiezdne wojny", "Star Wars"], Some(1997)), Fit::Unsure);
        // A remake has the title; the year alone proves nothing here.
        assert_eq!(wars.fit(&["Star Wars Episode IV"], Some(1997)), Fit::Unsure);
    }

    #[test]
    fn a_series_without_a_folder_goes_by_its_title() {
        assert_eq!(Claim::of_series(None, "Battlestar Galactica (2003)", None).year, Some(2003));
        assert_eq!(Claim::of_series(None, "Farma", Some(2015)).year, Some(2015));
    }
}
