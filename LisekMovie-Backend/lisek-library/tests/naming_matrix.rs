//! Faza 51: the naming conventions people really use, as files on disk:
//! Jellyfin, Plex, Kodi, Sonarr and Radarr, scene releases, anime, daily
//! shows, and several languages and scripts. Each row is its own library.

use std::path::{Path, PathBuf};

use lisek_library::{LibraryType, ScanResult, ScannedEpisode, ScannedMovie, scan_library};
use unicode_normalization::UnicodeNormalization;

const YEAR: i32 = 2026;

fn write(root: &Path, files: &[&str]) {
    for file in files {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }
}

fn scan(files: &[&str], library: LibraryType) -> Vec<ScanResult> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    write(&root, files);
    let mut found = scan_library(&[&root], library, YEAR);
    found.sort_by_key(|r| match r {
        ScanResult::Movie(m) => m.file_path.clone(),
        ScanResult::Episode(e) => e.file_path.clone(),
        ScanResult::Unrecognized(p) => p.clone(),
    });
    found
}

fn episodes(files: &[&str]) -> Vec<ScannedEpisode> {
    scan(files, LibraryType::TvShows)
        .into_iter()
        .map(|r| match r {
            ScanResult::Episode(e) => e,
            other => panic!("not an episode: {other:?}"),
        })
        .collect()
}

fn movies(files: &[&str]) -> Vec<ScannedMovie> {
    scan(files, LibraryType::Movies)
        .into_iter()
        .map(|r| match r {
            ScanResult::Movie(m) => m,
            other => panic!("not a film: {other:?}"),
        })
        .collect()
}

#[test]
fn one_episode_in_every_convention() {
    let long = format!("{}/Season 1/{} S01E01.mkv", "Very Long Title ".repeat(7).trim(), "Very Long Title ".repeat(7).trim());
    let long_title = "Very Long Title ".repeat(7).trim().to_owned();
    #[rustfmt::skip]
    let rows: Vec<(&str, &str, i32, i32, Option<i32>)> = vec![
        // Jellyfin, Plex, Kodi.
        ("Show Name (2019)/Season 01/Show Name S01E02.mkv", "Show Name", 1, 2, None),
        ("Show Name (2019) [tvdbid-81189]/Season 01/Show Name (2019) S01E02 - Title.mkv", "Show Name", 1, 2, None),
        ("Show Name (2019)/Season 01/Show Name (2019) - s01e02 - Title.mkv", "Show Name", 1, 2, None),
        ("Show Name/Season 1/1x02.mkv", "Show Name", 1, 2, None),
        ("Show Name/Season 1/Show Name - 1x02 - Title.mkv", "Show Name", 1, 2, None),
        ("Show Name/Season 1/Show Name Season 1 Episode 2.mkv", "Show Name", 1, 2, None),
        ("Show Name/Season 1/Episode 2.mkv", "Show Name", 1, 2, None),
        ("Show Name/Season 1/Title - E02.mkv", "Show Name", 1, 2, None),
        ("Show Name/Season 1/02 - Title.mkv", "Show Name", 1, 2, None),
        ("Show Name/Season 1/02.mkv", "Show Name", 1, 2, None),
        ("Show Name 3/Season 1/02 - Show Name - 3.mkv", "Show Name 3", 1, 2, None),
        ("86/Season 1/86 - Eighty Six - 05.mkv", "86", 1, 5, None),
        ("Show Name/Season 1/Show Name 102.avi", "Show Name", 1, 2, None),
        ("Show Name/S01/Show Name [1x02].avi", "Show Name", 1, 2, None),
        ("Show Name/1/02. Title.avi", "Show Name", 1, 2, None),
        // Sonarr and scene releases.
        ("Show Name/Season 01/Show Name - S01E02 - Title WEBDL-1080p.mkv", "Show Name", 1, 2, None),
        ("Show.Name.S01E02.1080p.WEB-DL.x265-GRP.mkv", "Show Name", 1, 2, None),
        ("Show.Name.2019.S01E02.1080p.WEB-DL.DD5.1x264-GRP.mkv", "Show Name", 1, 2, None),
        ("Show.Name.S01.1080p.WEB-DL.x265-GRP/Show.Name.S01E02.1080p.WEB-DL.x265-GRP.mkv", "Show Name", 1, 2, None),
        ("Show.Name.S01E02.720p.HDTV-GRP/show.name.s01e02.720p-grp.mkv", "show name", 1, 2, None),
        ("Show Name/Show.Name.S01E02.720p.HDTV-GRP/abc-sn102.mkv", "Show Name", 1, 2, None),
        // Several episodes in one file.
        ("Show Name/Season 1/Show Name S01E01E02.mkv", "Show Name", 1, 1, Some(2)),
        ("Show Name/Season 1/Show Name S01E01-E03.mkv", "Show Name", 1, 1, Some(3)),
        ("Show Name/Season 1/Show Name S01E01-03.mkv", "Show Name", 1, 1, Some(3)),
        ("Show Name/Season 1/Show.Name.S01E01.E02.E03.mkv", "Show Name", 1, 1, Some(3)),
        ("Show Name/Season 1/Show Name 1x01-1x02.mkv", "Show Name", 1, 1, Some(2)),
        ("Show Name/Season 1/Show Name S01E01-720p.mkv", "Show Name", 1, 1, None),
        // Daily shows, anime, specials.
        ("Daily Show/Daily Show 2024-03-05.mkv", "Daily Show", 2024, 305, None),
        ("Daily Show/Season 2024/Daily.Show.2024.03.05.Guest.Name.720p.WEB.mkv", "Daily Show", 2024, 305, None),
        ("Tagesshow/Tagesshow 05.03.2024.mkv", "Tagesshow", 2024, 305, None),
        ("Naruto/Naruto - 120.mkv", "Naruto", 1, 120, None),
        ("Naruto/[SubGroup] Naruto - 120 [1080p][ABCD1234].mkv", "Naruto", 1, 120, None),
        ("[SubGroup] Naruto - 120v2 (1080p) [ABCD1234].mkv", "Naruto", 1, 120, None),
        ("Naruto/[Group][Naruto][120][1080p].mkv", "Naruto", 1, 120, None),
        ("Naruto/Naruto 120.mkv", "Naruto", 1, 120, None),
        ("Naruto/120.mkv", "Naruto", 1, 120, None),
        ("One Piece/One Piece - 1015.mkv", "One Piece", 1, 1015, None),
        ("Naruto/[SubGroup] Naruto S2 - 05 [1080p].mkv", "Naruto", 2, 5, None),
        ("Naruto/Season 2/Naruto - 05.mkv", "Naruto", 2, 5, None),
        ("Show Name/Specials/Show Name S00E03.mkv", "Show Name", 0, 3, None),
        ("Show Name/Specials/Making of - 03.mkv", "Show Name", 0, 3, None),
        ("Show Name/Season 0/Show Name S00E03.mkv", "Show Name", 0, 3, None),
        ("Naruto/Naruto OVA 2.mkv", "Naruto", 0, 2, None),
        // Season folders and markers in other languages and scripts.
        ("Na ratunek 112/Sezon 1/Na ratunek 112 odcinek 5.mkv", "Na ratunek 112", 1, 5, None),
        ("Die Serie/Staffel 1/Die Serie Folge 5.mkv", "Die Serie", 1, 5, None),
        ("Die Serie/Die Serie Staffel 1 Folge 5.mkv", "Die Serie", 1, 5, None),
        ("La Série/Saison 1/La Série - Épisode 5.mkv", "La Série", 1, 5, None),
        ("La Serie/Temporada 1/La Serie Episodio 5.mkv", "La Serie", 1, 5, None),
        ("British Show/Series 1/British Show S01E05.mkv", "British Show", 1, 5, None),
        ("Сериал/Сезон 1/Сериал серия 5.mkv", "Сериал", 1, 5, None),
        ("Сериал/Сериал 1 сезон 5 серия.mkv", "Сериал", 1, 5, None),
        ("鬼灭之刃/第1季/鬼灭之刃 第05集.mkv", "鬼灭之刃", 1, 5, None),
        ("鬼滅の刃/シーズン1/第5話.mkv", "鬼滅の刃", 1, 5, None),
        ("진격의 거인/시즌 1/진격의 거인 5화.mkv", "진격의 거인", 1, 5, None),
        ("Sorozat/1. évad/Sorozat 5. rész.mkv", "Sorozat", 1, 5, None),
        // What only looks odd.
        ("🦊 Lisek/Season 1/🦊 Lisek S01E05.mkv", "🦊 Lisek", 1, 5, None),
        ("-Show-/Season 1/-Show- S01E05.mkv", "Show", 1, 5, None),
        ("24/Season 1/24 - S01E05.mkv", "24", 1, 5, None),
        ("1899/1899 S01E05.mkv", "1899", 1, 5, None),
        ("Space 1999/Season 1/Space.1999.S01E05.mkv", "Space 1999", 1, 5, None),
        ("Law & Order: SVU/Season 1/s01e05.mkv", "Law & Order: SVU", 1, 5, None),
        ("Extras/Season 1/Extras S01E05.mkv", "Extras", 1, 5, None),
        (&long, &long_title, 1, 1, None),
    ];
    for (file, title, season, episode, end) in rows {
        let found = episodes(&[file]);
        assert_eq!(found.len(), 1, "{file}");
        let e = &found[0];
        assert_eq!((e.series_title.as_str(), e.season, e.episode, e.end_episode), (title, season, episode, end), "{file}");
    }
}

/// `(title, files)` of the series a library has, by key.
fn series(files: &[&str]) -> Vec<(String, usize)> {
    let mut out: std::collections::BTreeMap<(String, Option<i32>), (String, usize)> = Default::default();
    for e in episodes(files) {
        let one = out.entry((e.identity.key.clone(), e.identity.year)).or_insert((e.series_title.clone(), 0));
        assert_eq!(one.0, e.series_title, "one series, one title");
        one.1 += 1;
    }
    out.into_values().collect()
}

#[test]
fn a_folder_is_one_series_whatever_its_files_are_called() {
    assert_eq!(
        series(&[
            "Na ratunek 112/Season 1/Na ratunek 112 - S01E01.mkv",
            "Na ratunek 112/Season 1/Na Ratunek 112 - S01E02.mkv",
            "Na ratunek 112/Season 2/na_ratunek_112.s02e01.mkv",
            "Na ratunek 112/Season 3/S03E01.mkv",
            "Na ratunek 112/Season 3/Something Else Entirely S03E02.mkv",
        ]),
        [("Na ratunek 112".to_string(), 5)]
    );
    assert_eq!(
        series(&["Złomowisko PL/Sezon 1/Złomowisko PL S01E01.mkv", "Złomowisko PL/Sezon 2/złomowiskopl.s02e03.mkv"]),
        [("Złomowisko PL".to_string(), 2)]
    );
    // The folder is a poor copy of the title its files spell out.
    assert_eq!(series(&["zlomowiskopl/Sezon 1/Złomowisko PL S01E01.mkv"]), [("Złomowisko PL".to_string(), 1)]);
    // No season folders; a release folder for every episode; packs.
    assert_eq!(series(&["Show/Show S01E01.mkv", "Show/show.s01e02.mkv", "Show/abc 1x03.mkv"]), [("Show".to_string(), 3)]);
    assert_eq!(series(&["Show/Show.S01E01.720p-A/a.mkv", "Show/Show.S01E02.720p-B/show.s01e02.mkv"]).len(), 1);
    assert_eq!(series(&["Show.S01.1080p-A/show.s01e01.mkv", "Show.S02.720p-B/Show.S02E01.mkv", "Show/Season 3/S03E01.mkv"]).len(), 1);
    // Episodes named by their own titles.
    assert_eq!(series(&["Show/Pilot - S01E01.mkv", "Show/The Fire - S01E02.mkv", "Show/The End - S01E03.mkv"]), [("Show".to_string(), 3)]);
    // The library's folder is the series itself.
    assert_eq!(series(&["Season 1/S01E01.mkv", "Season 2/S02E01.mkv"]), [("library".to_string(), 2)]);
    assert_eq!(series(&["Season 1/Show S01E01.mkv", "Season 2/show.s02e01.mkv"]), [("Show".to_string(), 2)]);
}

#[test]
fn a_folder_of_many_series_is_not_one() {
    assert_eq!(
        series(&["Downloads/Show.A.S01E01.mkv", "Downloads/Show.B.S01E01.mkv", "Downloads/show a s01e02.mkv", "Downloads/Show.B.S01E02.mkv"]),
        [("Show A".to_string(), 2), ("Show B".to_string(), 2)]
    );
    assert_eq!(series(&["Show A S01E01.mkv", "Show.A.S01E02.mkv", "Show B S01E01.mkv"]).len(), 2);
    // Folders to keep series in.
    assert_eq!(series(&["Anime/Naruto/Season 1/S01E01.mkv", "Anime/Bleach/Season 1/S01E01.mkv"]).len(), 2);
    // Two series of one name.
    assert_eq!(series(&["Battlestar Galactica (1978)/Season 1/S01E01.mkv", "Battlestar Galactica (2003)/Season 1/S01E01.mkv"]).len(), 2);
}

#[test]
fn composed_and_decomposed_names_are_one_series() {
    let nfd: String = "Żółta łódź/Sezon 1/Żółta łódź S01E02.mkv".nfd().collect();
    let found = series(&["Żółta łódź/Sezon 1/Żółta łódź S01E01.mkv", &nfd]);
    assert_eq!(found, [("Żółta łódź".to_string(), 2)]);
}

#[test]
fn ids_of_a_series_come_from_its_folder_not_from_one_episode() {
    let id = |files: &[&str]| episodes(files)[0].identity.ids.clone().into_iter().collect::<Vec<_>>();
    let tvdb = vec![("tvdb".to_string(), "81189".to_string())];
    assert_eq!(id(&["Breaking Bad {tvdb-81189}/Season 1/S01E01.mkv"]), tvdb);
    assert_eq!(id(&["Breaking Bad [tvdbid=81189]/S01E01.mkv"]), tvdb);
    // An IMDb id on one episode is that episode's.
    assert!(id(&["Breaking Bad/Season 1/S01E01 [imdbid-tt0959621].mkv", "Breaking Bad/Season 1/S01E02.mkv"]).is_empty());
    assert_eq!(id(&["Breaking Bad/Season 1/S01E01 {tvdb-81189}.mkv", "Breaking Bad/Season 1/S01E02 {tvdb-81189}.mkv"]), tvdb);
}

#[test]
fn files_that_say_nothing_are_reported_not_guessed() {
    for file in ["Some Film (2020).mkv", "Some Film 2020.mkv", "Folder/Some Film (2020) 1080p.mkv", "holiday.mp4", "Show/Interview with the author.mkv"] {
        let found = scan(&[file], LibraryType::TvShows);
        assert!(matches!(found[..], [ScanResult::Unrecognized(_)]), "{file}: {found:?}");
    }
}

/// File, title, year and ids by kind.
type Film = (&'static str, &'static str, Option<i32>, &'static [(&'static str, &'static str)]);

#[test]
fn one_film_in_every_convention() {
    #[rustfmt::skip]
    let rows: &[Film] = &[
        ("The Matrix (1999)/The Matrix (1999).mkv", "The Matrix", Some(1999), &[]),
        ("The Matrix (1999) [imdbid-tt0133093]/The Matrix (1999) [imdbid-tt0133093].mkv", "The Matrix", Some(1999), &[("imdb", "tt0133093")]),
        ("The Matrix (1999) {tmdb-603}/The Matrix (1999) {tmdb-603} [Bluray-1080p][DTS 5.1][x264]-GRP.mkv", "The Matrix", Some(1999), &[("tmdb", "603")]),
        ("The Matrix (1999) [tmdbid-603]/film.mkv", "The Matrix", Some(1999), &[("tmdb", "603")]),
        ("The.Matrix.1999.1080p.BluRay.x264-GRP.mkv", "The Matrix", Some(1999), &[]),
        ("The.Matrix.1999.1080p.BluRay.x264-GRP/grp-matrix.mkv", "The Matrix", Some(1999), &[]),
        ("The.Matrix.{tmdb-603}.1999.1080p.mkv", "The Matrix", Some(1999), &[("tmdb", "603")]),
        ("The.Matrix.1999.[imdbid-tt0133093].mkv", "The Matrix", Some(1999), &[("imdb", "tt0133093")]),
        ("The Matrix 1999.mkv", "The Matrix", Some(1999), &[]),
        ("The Matrix [1999].mkv", "The Matrix", Some(1999), &[]),
        ("The_Matrix_(1999).mkv", "The Matrix", Some(1999), &[]),
        ("The Matrix (1999) tt0133093.mkv", "The Matrix", Some(1999), &[("imdb", "tt0133093")]),
        ("Chłopaki_z_baraków_Countdown_to_Liquor_Day (2009) [imdbid-tt1337032]/Chłopaki_z_baraków_Countdown_to_Liquor_Day.mkv",
         "Chłopaki z baraków Countdown to Liquor Day", Some(2009), &[("imdb", "tt1337032")]),
        ("Blade Runner (1982)/Blade Runner (1982) - Director's Cut.mkv", "Blade Runner", Some(1982), &[]),
        ("Blade Runner (1982)/Blade Runner (1982) {edition-Final Cut}.mkv", "Blade Runner", Some(1982), &[]),
        ("Blade Runner (1982)/Blade Runner - 4K.mkv", "Blade Runner", Some(1982), &[]),
        ("1917.mkv", "1917", None, &[]),
        ("1917 (2019).mkv", "1917", Some(2019), &[]),
        ("2012/2012.mkv", "2012", None, &[]),
        ("Blade Runner 2049 (2017).mkv", "Blade Runner 2049", Some(2017), &[]),
        ("Spider-Man Far From Home (2019).mkv", "Spider-Man Far From Home", Some(2019), &[]),
        ("Charlotte's Web (2006).mkv", "Charlotte's Web", Some(2006), &[]),
        ("Mr. Nobody (2009).mkv", "Mr. Nobody", Some(2009), &[]),
        ("Ocean's Eleven Part 1.mkv", "Ocean's Eleven Part 1", None, &[]),
        ("Das Leben der Anderen (2006)/Das Leben der Anderen.mkv", "Das Leben der Anderen", Some(2006), &[]),
        ("Брат 2 (2000).mkv", "Брат 2", Some(2000), &[]),
        ("千と千尋の神隠し (2001).mkv", "千と千尋の神隠し", Some(2001), &[]),
        ("Comedy/Airplane! (1980).mkv", "Airplane!", Some(1980), &[]),
        ("Movie Title /Movie Title (2020) .mkv", "Movie Title", Some(2020), &[]),
        ("-Movie- (2020).mkv", "Movie", Some(2020), &[]),
        ("Free Sample (2012).mkv", "Free Sample", Some(2012), &[]),
        ("Trailer Park Boys (2006).mkv", "Trailer Park Boys", Some(2006), &[]),
    ];
    for (file, title, year, ids) in rows {
        let found = movies(&[file]);
        assert_eq!(found.len(), 1, "{file}");
        let got: Vec<(&str, &str)> = found[0].ids.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!((found[0].title.as_str(), found[0].year, got.as_slice()), (*title, *year, *ids), "{file}");
    }
}

#[test]
fn a_folder_of_films_gives_its_name_to_none_of_them() {
    let titles = |files: &[&str]| movies(files).into_iter().map(|m| m.title).collect::<Vec<_>>();
    assert_eq!(titles(&["Toy Story/Toy Story (1995).mkv", "Toy Story/Toy Story 2 (1999).mkv"]), ["Toy Story", "Toy Story 2"]);
    assert_eq!(titles(&["Marvel/Hulk (2003).mkv", "Marvel/Iron Man (2008).mkv"]), ["Hulk", "Iron Man"]);
    // Versions and parts of one film are that film.
    assert_eq!(titles(&["Film (2010)/Film (2010) - 1080p.mkv", "Film (2010)/Film (2010) - 4K.mkv"]), ["Film", "Film"]);
    let parts = movies(&["Film (2010)/Film (2010) CD1.avi", "Film (2010)/Film (2010) CD2.avi", "Film (2010)/Film (2010) part3.avi"]);
    assert_eq!(parts.iter().map(|m| (m.title.as_str(), m.part)).collect::<Vec<_>>(), [("Film", Some(1)), ("Film", Some(2)), ("Film", Some(3))]);
}

#[test]
fn clips_that_come_along_are_left_out() {
    let found = movies(&[
        "Film (2010)/Film (2010).mkv",
        "Film (2010)/Film (2010)-trailer.mkv",
        "Film (2010)/Film.sample.mkv",
        "Film (2010)/Sample/film.mkv",
        "Film (2010)/Featurettes/Making of.mkv",
        "Film (2010)/Behind The Scenes/Making of.mkv",
        "Film (2010)/extras/Bloopers.mkv",
        "Film (2010)/trailers/Teaser.mkv",
    ]);
    assert_eq!(found.len(), 1);
}

#[test]
fn one_folder_added_in_two_ways_is_scanned_once() {
    let dir = tempfile::tempdir().unwrap();
    let tv = dir.path().join("tv");
    write(&tv, &["Show/Season 1/Show S01E01.mkv", "Show/Season 1/Show S01E02.mkv"]);
    let mut roots: Vec<PathBuf> = vec![tv.clone(), PathBuf::from(format!("{}/", tv.display())), PathBuf::from(format!("{}//tv", dir.path().display()))];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&tv, dir.path().join("link")).unwrap();
        // A link back to where it is: a loop, and not followed.
        std::os::unix::fs::symlink(&tv, tv.join("Show/loop")).unwrap();
        roots.push(dir.path().join("link"));
    }
    roots.push(dir.path().to_path_buf());
    assert_eq!(scan_library(&roots, LibraryType::TvShows, YEAR).len(), 2);
}

#[test]
fn one_series_in_two_library_folders_is_one() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("disk1"), dir.path().join("disk2"));
    write(&a, &["Złomowisko PL/Sezon 1/S01E01.mkv"]);
    write(&b, &["zlomowisko_pl/Sezon 2/S02E01.mkv"]);
    let keys: std::collections::BTreeSet<String> = scan_library(&[a, b], LibraryType::TvShows, YEAR)
        .into_iter()
        .map(|r| match r {
            ScanResult::Episode(e) => e.identity.key.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(keys.len(), 1);
}
