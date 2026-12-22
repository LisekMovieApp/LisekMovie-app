//! Faza 46: which paths Lisek may delete. Deleting is irreversible, so every
//! path is checked twice:
//!
//! 1. **On paper** (`check_lexical`): absolute, no `..` or `.` parts, strictly
//!    inside one library root (component by component; case-insensitive on
//!    Windows), never the root itself.
//! 2. **On disk** (`check_on_disk`): the parent folder, with every symlink
//!    resolved, is still inside the (resolved) root: a symlinked folder that
//!    points outside the library cannot be used to delete elsewhere. The path
//!    itself must be a file or a symlink (a symlink is removed, never its
//!    target); a folder is refused (there is no recursive delete anywhere).
//!
//! 3. **While deleting** (`Located::remove`, Faza 49): the name is removed
//!    from the folder that was checked, not from whatever the path leads to
//!    by then. On Unix every folder from the root down is opened without
//!    following symlinks and the file is removed relative to the last one
//!    (`unlinkat`), so a folder swapped for a symlink in between is refused.
//!
//! Empty folders left behind are removed with `remove_dir` (fails when not
//! empty), only strictly inside the root (`cleanup_dirs`).

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    /// Relative, or with `..` / `.` parts.
    NotPlain,
    /// Not inside any library folder.
    Outside,
    /// The library folder itself.
    LibraryRoot,
    /// A folder, not a file.
    NotAFile,
    /// The folder is a symlink leading outside the library.
    Escapes,
    /// Nothing there.
    NotFound,
}

impl PathError {
    pub fn code(self) -> &'static str {
        match self {
            PathError::NotPlain => "path_not_plain",
            PathError::Outside => "path_outside_library",
            PathError::LibraryRoot => "path_is_library_root",
            PathError::NotAFile => "path_not_a_file",
            PathError::Escapes => "path_escapes_library",
            PathError::NotFound => "file_not_found",
        }
    }
}

/// Windows paths compare without case (`C:\Filmy` = `c:\filmy`).
pub const CASE_INSENSITIVE: bool = cfg!(windows);

fn parts(path: &Path) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for c in path.components() {
        match c {
            Component::Normal(p) => out.push(p.to_string_lossy().into_owned()),
            Component::RootDir => out.push("/".into()),
            Component::Prefix(p) => out.push(p.as_os_str().to_string_lossy().into_owned()),
            Component::CurDir | Component::ParentDir => return None,
        }
    }
    Some(out)
}

fn same(a: &str, b: &str, fold: bool) -> bool {
    if fold { a.to_lowercase() == b.to_lowercase() } else { a == b }
}

/// `inner` is strictly inside `outer` (more components, all equal).
pub fn strictly_inside(outer: &Path, inner: &Path, fold: bool) -> bool {
    let (Some(o), Some(i)) = (parts(outer), parts(inner)) else { return false };
    i.len() > o.len() && o.iter().zip(&i).all(|(a, b)| same(a, b, fold))
}

/// The paper check; returns the index of the root the path belongs to.
pub fn check_lexical(path: &Path, roots: &[PathBuf], fold: bool) -> Result<usize, PathError> {
    if !path.is_absolute() || parts(path).is_none() {
        return Err(PathError::NotPlain);
    }
    let text = path.to_string_lossy();
    // `Path` drops `.` parts silently: refuse them (and `..`) in the text.
    if text.contains('\0') || text.split(['/', '\\']).any(|part| part == "." || part == "..") {
        return Err(PathError::NotPlain);
    }
    for (i, root) in roots.iter().enumerate() {
        let Some(r) = parts(root) else { continue };
        let Some(p) = parts(path) else { continue };
        if p.len() == r.len() && r.iter().zip(&p).all(|(a, b)| same(a, b, fold)) {
            return Err(PathError::LibraryRoot);
        }
        if strictly_inside(root, path, fold) {
            return Ok(i);
        }
    }
    Err(PathError::Outside)
}

/// A file Lisek may remove, after both checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletable {
    pub path: PathBuf,
    /// The root (as configured) it is in.
    pub root: PathBuf,
    pub symlink: bool,
    pub size: u64,
}

/// The disk check (after the paper check).
pub fn check_on_disk(path: &Path, roots: &[PathBuf]) -> Result<Deletable, PathError> {
    let index = check_lexical(path, roots, CASE_INSENSITIVE)?;
    let root = &roots[index];
    let meta = std::fs::symlink_metadata(path).map_err(|_| PathError::NotFound)?;
    if meta.is_dir() {
        return Err(PathError::NotAFile);
    }
    let parent = path.parent().ok_or(PathError::NotPlain)?;
    let real_root = std::fs::canonicalize(root).map_err(|_| PathError::NotFound)?;
    let real_parent = std::fs::canonicalize(parent).map_err(|_| PathError::NotFound)?;
    if real_parent != real_root && !strictly_inside(&real_root, &real_parent, CASE_INSENSITIVE) {
        return Err(PathError::Escapes);
    }
    Ok(Deletable { path: path.to_path_buf(), root: root.clone(), symlink: meta.file_type().is_symlink(), size: if meta.is_file() { meta.len() } else { 0 } })
}

/// A checked path, taken apart for the removal: the folders below the real
/// root, with symlinks already resolved, and the name in the last of them.
#[derive(Debug)]
pub struct Located {
    real_root: PathBuf,
    folders: PathBuf,
    name: std::ffi::OsString,
}

/// Finds where a path that passed the paper check really is.
pub fn locate(path: &Path, roots: &[PathBuf]) -> Result<Located, PathError> {
    let index = check_lexical(path, roots, CASE_INSENSITIVE)?;
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { return Err(PathError::NotPlain) };
    let real_root = std::fs::canonicalize(&roots[index]).map_err(|_| PathError::NotFound)?;
    let real_parent = std::fs::canonicalize(parent).map_err(|_| PathError::NotFound)?;
    let folders = real_parent.strip_prefix(&real_root).map_err(|_| PathError::Escapes)?.to_path_buf();
    Ok(Located { real_root, folders, name: name.to_owned() })
}

/// What to remove from a folder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A file, or a symlink itself.
    File,
    /// A folder with nothing in it.
    EmptyFolder,
}

impl Located {
    pub fn remove_file(&self) -> std::io::Result<()> {
        self.remove(Kind::File)
    }

    pub fn remove_empty_folder(&self) -> std::io::Result<()> {
        self.remove(Kind::EmptyFolder)
    }

    #[cfg(unix)]
    fn remove(&self, kind: Kind) -> std::io::Result<()> {
        use rustix::fs::{AtFlags, CWD, Mode, OFlags, openat, unlinkat};
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut folder = openat(CWD, &self.real_root, flags, Mode::empty())?;
        for part in self.folders.components() {
            let Component::Normal(part) = part else { return Err(std::io::ErrorKind::InvalidInput.into()) };
            folder = openat(&folder, part, flags, Mode::empty())?;
        }
        let what = if kind == Kind::File { AtFlags::empty() } else { AtFlags::REMOVEDIR };
        Ok(unlinkat(&folder, &self.name, what)?)
    }

    /// Without folder handles: looks again right before, and refuses a
    /// folder that is somewhere else by now.
    #[cfg(not(unix))]
    fn remove(&self, kind: Kind) -> std::io::Result<()> {
        let folder = self.real_root.join(&self.folders);
        if std::fs::canonicalize(&folder)? != folder {
            return Err(std::io::ErrorKind::NotADirectory.into());
        }
        let path = folder.join(&self.name);
        if kind == Kind::File { std::fs::remove_file(path) } else { std::fs::remove_dir(path) }
    }
}

/// Folders that would be empty once `removed` files are gone: the parents of
/// those files, up to (not including) their library root, deepest first.
/// `listing` gives a folder's entries (tests pass a fake).
pub fn empty_after(removed: &[PathBuf], roots: &[PathBuf], listing: &dyn Fn(&Path) -> Option<Vec<PathBuf>>) -> Vec<PathBuf> {
    use std::collections::{BTreeSet, HashSet};
    let gone: HashSet<PathBuf> = removed.iter().cloned().collect();
    let mut emptied: BTreeSet<PathBuf> = BTreeSet::new();
    let mut candidates: Vec<PathBuf> = removed.iter().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
    // Deepest first, so a parent sees its emptied children.
    candidates.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    candidates.dedup();
    let mut queue = candidates;
    while let Some(dir) = queue.first().cloned() {
        queue.remove(0);
        if emptied.contains(&dir) {
            continue;
        }
        let inside = roots.iter().any(|r| strictly_inside(r, &dir, CASE_INSENSITIVE));
        if !inside {
            continue;
        }
        let Some(entries) = listing(&dir) else { continue };
        if entries.iter().all(|e| gone.contains(e) || emptied.contains(e)) {
            emptied.insert(dir.clone());
            if let Some(parent) = dir.parent() {
                let parent = parent.to_path_buf();
                if !queue.contains(&parent) {
                    queue.push(parent);
                    queue.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
                }
            }
        }
    }
    let mut out: Vec<PathBuf> = emptied.into_iter().collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    out
}

/// A folder's entries on disk (None: not readable).
pub fn read_entries(dir: &Path) -> Option<Vec<PathBuf>> {
    let entries = std::fs::read_dir(dir).ok()?;
    Some(entries.filter_map(|e| e.ok().map(|e| e.path())).collect())
}

/// Removes folders that are empty now, strictly inside a root; never recursive.
pub fn cleanup_dirs(dirs: &[PathBuf], roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    for dir in dirs {
        let Ok(located) = locate(dir, roots) else { continue };
        if located.remove_empty_folder().is_ok() {
            removed.push(dir.clone());
        }
    }
    removed
}

/// The mount holding `path` is read-only (Docker's `:ro` volumes): from
/// `/proc/self/mounts` (Linux; elsewhere: unknown = false).
pub fn read_only_mount(path: &Path) -> bool {
    let Ok(mounts) = std::fs::read_to_string("/proc/self/mounts") else { return false };
    read_only_in(&mounts, path)
}

pub fn read_only_in(mounts: &str, path: &Path) -> bool {
    let mut best: Option<(usize, bool)> = None;
    for line in mounts.lines() {
        let mut f = line.split_whitespace();
        let (_, Some(point), _, Some(options)) = (f.next(), f.next(), f.next(), f.next()) else { continue };
        let point = point.replace("\\040", " ");
        let point = Path::new(&point);
        if path == point || path.starts_with(point) {
            let depth = point.components().count();
            if best.is_none_or(|(d, _)| depth >= d) {
                best = Some((depth, options.split(',').any(|o| o == "ro")));
            }
        }
    }
    best.is_some_and(|(_, ro)| ro)
}

/// May this process write into `dir` (to remove a file there)? A read-only
/// mount or a folder without write permission: no. Unknown: yes (the real
/// removal still reports a failure).
pub fn dir_writable(dir: &Path) -> bool {
    if read_only_mount(dir) {
        return false;
    }
    let Ok(meta) = std::fs::metadata(dir) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mode = meta.mode();
        let (uid, gids) = ids();
        if uid == Some(0) {
            return true;
        }
        if uid == Some(meta.uid()) {
            return mode & 0o200 != 0;
        }
        if gids.contains(&meta.gid()) {
            return mode & 0o020 != 0;
        }
        mode & 0o002 != 0
    }
    #[cfg(not(unix))]
    {
        !meta.permissions().readonly()
    }
}

/// This process's user and groups, from /proc/self/status (Linux).
#[cfg(unix)]
fn ids() -> (Option<u32>, Vec<u32>) {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else { return (None, Vec::new()) };
    let field = |name: &str| status.lines().find_map(|l| l.strip_prefix(name)).map(|v| v.split_whitespace().filter_map(|n| n.parse::<u32>().ok()).collect::<Vec<_>>());
    let uid = field("Uid:").and_then(|v| v.get(1).copied());
    let mut gids = field("Groups:").unwrap_or_default();
    if let Some(g) = field("Gid:").and_then(|v| v.get(1).copied()) {
        gids.push(g);
    }
    (uid, gids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> Vec<PathBuf> {
        vec![PathBuf::from("/media/filmy"), PathBuf::from("/media/seriale")]
    }

    #[test]
    fn paper_check() {
        let r = roots();
        assert_eq!(check_lexical(Path::new("/media/filmy/Lis (2020)/Lis.mkv"), &r, false), Ok(0));
        assert_eq!(check_lexical(Path::new("/media/seriale/X/S01/x.mkv"), &r, false), Ok(1));
        assert_eq!(check_lexical(Path::new("/media/filmy"), &r, false), Err(PathError::LibraryRoot));
        assert_eq!(check_lexical(Path::new("/media/filmy/"), &r, false), Err(PathError::LibraryRoot));
        assert_eq!(check_lexical(Path::new("/media/filmy/../etc/passwd"), &r, false), Err(PathError::NotPlain));
        assert_eq!(check_lexical(Path::new("/media/filmy/./a.mkv"), &r, false), Err(PathError::NotPlain));
        assert_eq!(check_lexical(Path::new("filmy/a.mkv"), &r, false), Err(PathError::NotPlain));
        assert_eq!(check_lexical(Path::new("/media/filmyX/a.mkv"), &r, false), Err(PathError::Outside), "a prefix of a name is not a folder");
        assert_eq!(check_lexical(Path::new("/media"), &r, false), Err(PathError::Outside), "a folder above the library");
        assert_eq!(check_lexical(Path::new("/etc/passwd"), &r, false), Err(PathError::Outside));
        assert_eq!(check_lexical(Path::new("/media/filmy/Żółw ą ę (2021)/Żółw.mkv"), &r, false), Ok(0), "Unicode");
    }

    #[test]
    fn windows_paths_without_case() {
        let r = vec![PathBuf::from("/Media/Filmy")];
        assert_eq!(check_lexical(Path::new("/media/filmy/a.mkv"), &r, true), Ok(0));
        assert_eq!(check_lexical(Path::new("/media/filmy/a.mkv"), &r, false), Err(PathError::Outside));
        assert_eq!(check_lexical(Path::new("/MEDIA/FILMY"), &r, true), Err(PathError::LibraryRoot));
        assert!(strictly_inside(Path::new("/Media/Filmy"), Path::new("/media/FILMY/Lis/a.mkv"), true));
    }

    #[test]
    fn on_disk_symlinks_and_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("lib");
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(root.join("Film")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(root.join("Film/a.mkv"), b"x").unwrap();
        std::fs::write(outside.join("secret.mkv"), b"x").unwrap();
        let roots = vec![root.clone()];
        let ok = check_on_disk(&root.join("Film/a.mkv"), &roots).unwrap();
        assert_eq!((ok.size, ok.symlink), (1, false));
        assert_eq!(check_on_disk(&root.join("Film"), &roots), Err(PathError::NotAFile));
        assert_eq!(check_on_disk(&root.join("Film/none.mkv"), &roots), Err(PathError::NotFound));
        #[cfg(unix)]
        {
            // A folder inside the library that is a link to elsewhere.
            std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
            assert_eq!(check_on_disk(&root.join("escape/secret.mkv"), &roots), Err(PathError::Escapes));
            // A link to a file elsewhere: the link may go, the target stays.
            std::os::unix::fs::symlink(outside.join("secret.mkv"), root.join("Film/link.mkv")).unwrap();
            let link = check_on_disk(&root.join("Film/link.mkv"), &roots).unwrap();
            assert!(link.symlink);
            std::fs::remove_file(&link.path).unwrap();
            assert!(outside.join("secret.mkv").exists(), "the target stays");
        }
    }

    /// SEC-016: between the check and the removal somebody replaces the
    /// film's folder with a symlink to a folder outside the library.
    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_for_a_symlink_is_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let (root, outside) = (tmp.path().join("lib"), tmp.path().join("outside"));
        std::fs::create_dir_all(root.join("A/Film")).unwrap();
        std::fs::create_dir_all(outside.join("Film/empty")).unwrap();
        std::fs::write(root.join("A/Film/a.mkv"), b"x").unwrap();
        std::fs::write(outside.join("Film/a.mkv"), b"precious").unwrap();
        std::fs::create_dir(root.join("A/Film/empty")).unwrap();
        let roots = vec![root.clone()];
        let path = root.join("A/Film/a.mkv");
        // The old order: check, then remove by name.
        assert!(check_on_disk(&path, &roots).is_ok());
        let file = locate(&path, &roots).unwrap();
        let folder = locate(&root.join("A/Film/empty"), &roots).unwrap();
        std::fs::rename(root.join("A"), root.join("A-before")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("A")).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"precious", "by name the path now leads outside");
        assert!(file.remove_file().is_err());
        assert!(folder.remove_empty_folder().is_err());
        assert!(outside.join("Film/a.mkv").exists() && outside.join("Film/empty").exists());
        assert!(matches!(locate(&path, &roots), Err(PathError::Escapes)));
    }

    /// Symlinks that stay inside the library keep working, and so does a
    /// library folder that is a symlink itself.
    #[cfg(unix)]
    #[test]
    fn symlinks_inside_the_library_still_work() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk");
        std::fs::create_dir_all(disk.join("real/Film")).unwrap();
        std::fs::write(disk.join("real/Film/a.mkv"), b"x").unwrap();
        std::os::unix::fs::symlink(disk.join("real"), disk.join("alias")).unwrap();
        let root = tmp.path().join("lib");
        std::os::unix::fs::symlink(&disk, &root).unwrap();
        let located = locate(&root.join("alias/Film/a.mkv"), std::slice::from_ref(&root)).unwrap();
        located.remove_file().unwrap();
        assert!(!disk.join("real/Film/a.mkv").exists());
        // A folder is not a file, whatever was checked before.
        assert!(locate(&root.join("real/Film"), std::slice::from_ref(&root)).unwrap().remove_file().is_err());
    }

    #[test]
    fn empty_folders_after_removal() {
        let roots = vec![PathBuf::from("/lib")];
        let tree = |dir: &Path| -> Option<Vec<PathBuf>> {
            let d = dir.to_string_lossy().into_owned();
            Some(match d.as_str() {
                "/lib/Show" => vec!["/lib/Show/S01".into(), "/lib/Show/S02".into(), "/lib/Show/poster.jpg".into()],
                "/lib/Show/S01" => vec!["/lib/Show/S01/e1.mkv".into(), "/lib/Show/S01/e2.mkv".into()],
                "/lib/Show/S02" => vec!["/lib/Show/S02/e1.mkv".into()],
                "/lib" => vec!["/lib/Show".into(), "/lib/Other".into()],
                _ => vec![],
            })
        };
        // One season: its folder goes, the show stays (another season, a poster).
        let s1: Vec<PathBuf> = vec!["/lib/Show/S01/e1.mkv".into(), "/lib/Show/S01/e2.mkv".into()];
        assert_eq!(empty_after(&s1, &roots, &tree), vec![PathBuf::from("/lib/Show/S01")]);
        // Everything incl. the poster: both seasons and the show, never /lib.
        let all: Vec<PathBuf> = vec!["/lib/Show/S01/e1.mkv".into(), "/lib/Show/S01/e2.mkv".into(), "/lib/Show/S02/e1.mkv".into(), "/lib/Show/poster.jpg".into()];
        let dirs = empty_after(&all, &roots, &tree);
        assert_eq!(dirs.last(), Some(&PathBuf::from("/lib/Show")), "deepest first");
        assert_eq!(dirs.len(), 3);
        // One episode of two: nothing.
        assert!(empty_after(&["/lib/Show/S01/e1.mkv".into()], &roots, &tree).is_empty());
    }

    #[test]
    fn cleanup_never_leaves_the_root_and_never_recurses() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("lib");
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::create_dir_all(root.join("full")).unwrap();
        std::fs::write(root.join("full/x"), b"x").unwrap();
        let roots = vec![root.clone()];
        let removed = cleanup_dirs(&[root.join("a/b"), root.join("a"), root.join("full"), root.clone(), tmp.path().to_path_buf()], &roots);
        assert_eq!(removed, vec![root.join("a/b"), root.join("a")]);
        assert!(root.join("full/x").exists() && root.exists());
    }

    #[test]
    fn read_only_mounts() {
        let mounts = "overlay / overlay rw,relatime 0 0\n/dev/sdb1 /media ext4 ro,relatime 0 0\n/dev/sdc1 /media/rw ext4 rw 0 0\n";
        assert!(read_only_in(mounts, Path::new("/media/filmy/a.mkv")));
        assert!(!read_only_in(mounts, Path::new("/media/rw/a.mkv")));
        assert!(!read_only_in(mounts, Path::new("/srv/a.mkv")));
    }
}
