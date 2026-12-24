//! Recursive filesystem walk over a library's root paths: finds video
//! files, skips folder/file conventions that mark non-primary content
//! (extras, behind-the-scenes, sample clips), and captures enough of each file's containing
//! folder names for the episode parser's folder-based fallback (see
//! [`crate::naming::episode`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use regex::Regex;
use walkdir::{DirEntry, WalkDir};

/// Container/extension formats accepted as a "video file". Not exhaustive
/// (no `.iso`/`.vob`/`.m2ts` DVD- or BluRay-folder-structure support yet —
/// a known, documented Faza 5 simplification, same as the naming module's),
/// but covers the file types the overwhelming majority of a real library
/// will actually contain.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts",
];

/// Folder names (case-insensitive) whose contents are extras/bonus
/// material rather than primary media — a common "extras" folder
/// convention. Their contents are skipped entirely rather than
/// mis-identified as a movie or episode in their own right.
const EXTRAS_DIR_NAMES: &[&str] = &[
    "extras",
    "behind the scenes",
    "deleted scenes",
    "featurettes",
    "interviews",
    "scenes",
    "shorts",
    "trailers",
    "samples",
    "sample",
    "featurette",
    "trailer",
    "deleted",
    "bonus",
];

/// One video file found on disk, with the immediate parent folder name
/// (a season folder, in a season-foldered TV layout) and the folder above
/// that (typically the show's own root folder) captured alongside it —
/// exactly what [`crate::naming::episode::parse_episode`]'s folder-based
/// fallback needs, without this crate's scanner having to know anything
/// about naming conventions itself.
#[derive(Debug, Clone)]
pub struct ScannedFile {
    pub path: PathBuf,
    /// Faza 51: the library folder it was found in, and the names of the
    /// folders from there to the file, the outermost first.
    pub root: PathBuf,
    pub folders: Vec<String>,
    pub season_dir_name: Option<String>,
    pub series_dir_name: Option<String>,
    /// Size and modification time let a rescan skip ffprobe for files
    /// that have not changed. `None` when the OS cannot report them.
    pub size_bytes: Option<u64>,
    pub modified: Option<SystemTime>,
}

/// Faza 28: music and audiobooks.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "m4b", "aac", "wav", "wma", "alac", "aif", "aiff", "ape", "wv", "dsf", "dff", "mka",
];

/// Faza 28: e-books and comics.
pub const BOOK_EXTENSIONS: &[&str] = &[
    "epub", "pdf", "mobi", "azw", "azw3", "fb2", "cbz", "cbr", "djvu", "txt", "rtf", "html", "htm", "docx", "lit", "zip",
];

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| extensions.contains(&ext.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// The extension of a file, lower case (`fb2.zip` counts as `fb2.zip`).
pub fn file_extension(path: &Path) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_lowercase();
    if name.ends_with(".fb2.zip") {
        return "fb2.zip".into();
    }
    path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase()
}

fn is_hidden(entry: &DirEntry) -> bool {
    entry
        .file_name()
        .to_str()
        .map(|name| name.starts_with('.'))
        .unwrap_or(false)
}

fn is_extras_dir(entry: &DirEntry) -> bool {
    entry.file_type().is_dir()
        && entry
            .file_name()
            .to_str()
            .map(|name| EXTRAS_DIR_NAMES.contains(&name.to_lowercase().as_str()))
            .unwrap_or(false)
        // Directly in the library a folder called "Extras" or "Shorts" may
        // be a series of that name: then it has seasons in it.
        && !(entry.depth() == 1 && has_seasons(entry.path()))
}

fn has_seasons(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|e| {
            matches!(crate::naming::season::folder_kind(&e.file_name().to_string_lossy(), false), crate::naming::season::Folder::Season(n) if n > 0)
        })
    })
}

/// Clips that come along with a film or an episode, by their names: the
/// `-trailer`, `-behindthescenes` ... endings media servers agree on, and
/// samples. "Free Sample.mkv" and "Trailer Park Boys.mkv" are not clips.
pub fn is_extra_file(path: &Path) -> bool {
    static EXTRA: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)[-._](?:trailer|sample|behindthescenes|deleted|deletedscene|featurette|interview|scene|short|extra|other)\d*$|^(?:sample|trailer)\d*$|^sample[-._]|^\S*[-._]sample[-._]\S*$",
        )
        .expect("valid")
    });
    path.file_stem().and_then(|s| s.to_str()).is_some_and(|stem| EXTRA.is_match(stem.trim()))
}

fn dir_name(path: Option<&Path>) -> Option<String> {
    path.and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(str::to_string)
}

/// Faza 51: which files were seen already, whatever path led to them: the
/// same folder added twice ("/mnt/tv" and "/mnt/tv/", a link to it, another
/// letter case on Windows), one library folder inside another.
#[derive(Default)]
struct RealPaths {
    folders: HashMap<PathBuf, PathBuf>,
    seen: HashSet<PathBuf>,
}

impl RealPaths {
    fn first_time(&mut self, path: &Path) -> bool {
        let resolve = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let real = match (path.parent(), path.file_name()) {
            // Only the folder is resolved: one question per folder.
            (Some(dir), Some(name)) => match self.folders.get(dir) {
                Some(real) => real.join(name),
                None => {
                    let real = resolve(dir);
                    let file = real.join(name);
                    self.folders.insert(dir.to_path_buf(), real);
                    file
                }
            },
            _ => resolve(path),
        };
        self.seen.insert(real)
    }
}

/// Recursively walks every path in `root_paths`, returning every video
/// file found (skipping hidden entries, known extras folders, and sample
/// clips). A root path that doesn't exist or can't be read is skipped
/// rather than aborting the whole scan — see the module doc comment.
pub fn scan_paths<P: AsRef<Path>>(root_paths: &[P]) -> Vec<ScannedFile> {
    scan_paths_with_progress(root_paths, |_| {})
}

/// Same walk as [`scan_paths`], calling `on_file` with the running count
/// after every accepted video file. Blocking: run it on a blocking thread
/// (`tokio::task::spawn_blocking`), never directly on an async worker.
pub fn scan_paths_with_progress<P: AsRef<Path>>(
    root_paths: &[P],
    on_file: impl FnMut(usize),
) -> Vec<ScannedFile> {
    walk_files(root_paths, VIDEO_EXTENSIONS, true, on_file)
}

/// Faza 28: the same walk for any set of extensions. `video` also skips
/// extras folders and sample clips (a music folder called "Interviews"
/// is real content).
pub fn walk_files<P: AsRef<Path>>(
    root_paths: &[P],
    extensions: &[&str],
    video: bool,
    mut on_file: impl FnMut(usize),
) -> Vec<ScannedFile> {
    let mut results = Vec::new();
    let mut real = RealPaths::default();

    for root in root_paths {
        let root = root.as_ref();
        if !root.exists() {
            continue;
        }

        // Links inside the library are not followed: playback refuses a file
        // that is really somewhere else (`checked_file`), so it would only be
        // an item that does not play. The library's own folder may be a link.
        let walker = WalkDir::new(root).into_iter().filter_entry(|entry| {
            let is_root = entry.depth() == 0;
            is_root || (!is_hidden(entry) && !(video && is_extras_dir(entry)))
        });

        for entry in walker.filter_map(Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !has_extension(path, extensions) || (video && is_extra_file(path)) {
                continue;
            }

            if !real.first_time(path) {
                continue;
            }

            let season_dir_name = dir_name(path.parent());
            let series_dir_name = dir_name(path.parent().and_then(Path::parent));
            // On Windows walkdir answers this from the directory listing
            // itself; elsewhere it is one stat per file.
            let metadata = entry.metadata().ok();

            let folders = path
                .parent()
                .and_then(|dir| dir.strip_prefix(root).ok())
                .map(|dir| dir.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect())
                .unwrap_or_default();
            results.push(ScannedFile {
                path: path.to_path_buf(),
                root: root.to_path_buf(),
                folders,
                season_dir_name,
                series_dir_name,
                size_bytes: metadata.as_ref().map(|m| m.len()),
                modified: metadata.and_then(|m| m.modified().ok()),
            });
            on_file(results.len());
        }
    }

    results
}

/// Faza 51: folders directly in the library that have files, none of them of
/// a kind the library takes (a film still packed in archives, a disc
/// image). `found`: every file the walk accepted. One look at each root and
/// one at each such folder.
pub fn idle_folders<P: AsRef<Path>>(root_paths: &[P], found: &[&Path]) -> Vec<PathBuf> {
    let mut used: HashSet<PathBuf> = HashSet::new();
    for file in found {
        used.extend(file.ancestors().skip(1).map(Path::to_path_buf));
    }
    let mut out = Vec::new();
    for root in root_paths {
        let Ok(entries) = std::fs::read_dir(root.as_ref()) else { continue };
        for entry in entries.filter_map(Result::ok) {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().to_lowercase());
            if !path.is_dir() || used.contains(&path) || name.starts_with(['.', '$', '@', '#']) || name == "lost+found" || EXTRAS_DIR_NAMES.contains(&name.as_str()) {
                continue;
            }
            // Pictures and descriptions alone are what is left of something
            // removed on purpose; an empty folder is nobody's problem.
            const LEFTOVERS: &[&str] = &["jpg", "jpeg", "png", "webp", "nfo", "txt", "srt", "xml", "url", "db", "ini"];
            let packed = WalkDir::new(&path).max_depth(3).into_iter().filter_map(Result::ok).take(200).any(|e| {
                e.file_type().is_file() && !is_hidden(&e) && !LEFTOVERS.contains(&file_extension(e.path()).as_str())
            });
            if packed {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// Why a file of a series library could not be placed.
pub fn unplaced_reason(path: &Path, now_year: i32) -> &'static str {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if crate::naming::movie::parse_movie_name(&stem, now_year).year.is_some() { "film_among_series" } else { "no_episode_number" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn finds_video_files_and_ignores_non_video_ones() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("movie.mkv"), b"").unwrap();
        fs::write(dir.path().join("readme.txt"), b"").unwrap();
        fs::write(dir.path().join("poster.jpg"), b"").unwrap();

        let results = scan_paths(&[dir.path()]);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].path.file_name().unwrap(), "movie.mkv");
    }

    #[test]
    fn recurses_into_subfolders_and_captures_parent_folder_names() {
        let dir = tempfile::tempdir().unwrap();
        let series_dir = dir.path().join("My Show");
        let season_dir = series_dir.join("Season 01");
        fs::create_dir_all(&season_dir).unwrap();
        fs::write(season_dir.join("episode.mkv"), b"").unwrap();

        let results = scan_paths(&[dir.path()]);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].season_dir_name.as_deref(), Some("Season 01"));
        assert_eq!(results[0].series_dir_name.as_deref(), Some("My Show"));
    }

    #[test]
    fn skips_hidden_files_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".hidden.mkv"), b"").unwrap();
        let hidden_dir = dir.path().join(".hidden_dir");
        fs::create_dir_all(&hidden_dir).unwrap();
        fs::write(hidden_dir.join("movie.mkv"), b"").unwrap();

        assert_eq!(scan_paths(&[dir.path()]).len(), 0);
    }

    #[test]
    fn skips_known_extras_folders_entirely() {
        let dir = tempfile::tempdir().unwrap();
        let extras_dir = dir.path().join("Behind The Scenes");
        fs::create_dir_all(&extras_dir).unwrap();
        fs::write(extras_dir.join("clip.mkv"), b"").unwrap();
        fs::write(dir.path().join("Main Movie (2020).mkv"), b"").unwrap();

        let results = scan_paths(&[dir.path()]);
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].path.file_name().unwrap(),
            "Main Movie (2020).mkv"
        );
    }

    #[test]
    fn folders_with_nothing_playable_are_found() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["Film (2010)/film.mkv", "Packed (2011)/film.part1.rar", "Left/poster.jpg", "Disc/VIDEO_TS/VTS_01_1.VOB"] {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"").unwrap();
        }
        fs::create_dir_all(dir.path().join("Empty")).unwrap();
        let found = scan_paths(&[dir.path()]);
        let paths: Vec<&Path> = found.iter().map(|f| f.path.as_path()).collect();
        assert_eq!(idle_folders(&[dir.path()], &paths), [dir.path().join("Disc"), dir.path().join("Packed (2011)")]);
        assert_eq!(unplaced_reason(Path::new("/tv/Film (2010).mkv"), 2026), "film_among_series");
        assert_eq!(unplaced_reason(Path::new("/tv/clip.mkv"), 2026), "no_episode_number");
    }

    #[test]
    fn skips_sample_clips() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("movie-sample.mkv"), b"").unwrap();
        fs::write(dir.path().join("sample.mkv"), b"").unwrap();
        fs::write(dir.path().join("movie.mkv"), b"").unwrap();

        let results = scan_paths(&[dir.path()]);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].path.file_name().unwrap(), "movie.mkv");
    }

    #[test]
    fn a_missing_root_path_is_skipped_rather_than_erroring() {
        let results = scan_paths(&["/this/path/definitely/does/not/exist"]);
        assert_eq!(results.len(), 0);
    }

    #[test]
    fn extension_matching_is_case_insensitive() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Movie.MKV"), b"").unwrap();

        assert_eq!(scan_paths(&[dir.path()]).len(), 1);
    }
}
