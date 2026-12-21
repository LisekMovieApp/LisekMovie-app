//! Faza 46 (P2): what a removal will do, before it does anything.
//!
//! `build` (pure: items, what the disk says, the impact) gives the plan: the
//! rows that go, the files that go (each with its size and problem), the
//! companion files next to them (subtitles, NFO, artwork with the same name),
//! the folders that will be empty, warnings. Its `plan_id` is a hash of all
//! of that: the removal is run with the id, and refused when a fresh plan has
//! another id (a file changed, someone started watching).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::paths::{self, PathError};
use lisek_db::files::{Impact, ItemRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = RemoveMode)]
pub enum Mode {
    /// Only from Lisek: the files stay (a scan adds them again).
    Library,
    /// From Lisek and the disk.
    Disk,
    /// Re-upload a): only from Lisek, wait for the new file (the admin replaces it).
    ReuploadKeep,
    /// Re-upload b): from Lisek and the disk, wait for the new file.
    ReuploadDelete,
}

impl Mode {
    pub fn touches_disk(self) -> bool {
        matches!(self, Mode::Disk | Mode::ReuploadDelete)
    }
    pub fn reupload(self) -> Option<&'static str> {
        match self {
            Mode::ReuploadKeep => Some("keep_file"),
            Mode::ReuploadDelete => Some("delete_file"),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Library => "library",
            Mode::Disk => "disk",
            Mode::ReuploadKeep => "reupload_keep",
            Mode::ReuploadDelete => "reupload_delete",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Item,
    Season,
    Series,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PlanRequest {
    /// A film, concert or episode; for a season or series: any of its episodes
    /// (the series card's id works).
    pub item_id: Uuid,
    pub scope: Scope,
    /// The season (scope `season`).
    #[serde(default)]
    pub season: Option<i32>,
    pub mode: Mode,
    /// "Nie dodawaj ponownie przy skanie" (only-from-Lisek removal).
    #[serde(default)]
    pub exclude_from_scan: bool,
    /// Companion files to keep (unticked in the dialog).
    #[serde(default)]
    pub keep_companions: Vec<String>,
    /// Items to leave out (unticked versions or episodes).
    #[serde(default)]
    pub skip_items: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct PlanFile {
    pub path: String,
    pub size: u64,
    /// The item whose file it is (None: a companion file).
    pub item_id: Option<Uuid>,
    /// `main` or `companion`.
    pub kind: String,
    /// Why it cannot be removed (None: it can).
    pub problem: Option<String>,
    /// Ticked (companions can be unticked).
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PlanItem {
    pub id: Uuid,
    pub item_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub file_path: String,
    pub size: Option<i64>,
    pub missing: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Problem {
    pub code: String,
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Plan {
    pub plan_id: String,
    pub scope: Scope,
    pub mode: Mode,
    pub title: String,
    pub library_id: Uuid,
    pub items: Vec<PlanItem>,
    pub seasons: usize,
    pub files: Vec<PlanFile>,
    pub companions: Vec<PlanFile>,
    /// Folders that will be empty and removed.
    pub folders: Vec<String>,
    /// Files that will really be removed, and their total size.
    pub delete_count: usize,
    pub delete_bytes: u64,
    pub impact: Impact,
    pub problems: Vec<Problem>,
    /// Files can be removed here (writable folders, every path safe).
    pub disk_writable: bool,
    /// Typing a confirmation is needed (disk, season, series).
    pub typed_confirmation: bool,
    /// Already waiting for a re-upload (its group).
    pub waiting_group: Option<Uuid>,
    pub reupload_days: u32,
    pub exclude_from_scan: bool,
}

/// What the disk says about one path (gathered off the async runtime).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskFact {
    pub check: Result<u64, PathError>,
    pub dir_writable: bool,
}

/// Companion file extensions (subtitles, metadata, artwork).
const COMPANION_EXT: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "nfo", "jpg", "jpeg", "png", "webp", "tbn", "txt", "xml"];
/// Artwork that belongs to the only video in its folder.
const FOLDER_ART: &[&str] = &["poster", "folder", "cover", "fanart", "backdrop", "banner", "logo", "clearlogo", "thumb", "landscape", "movie", "disc"];
/// Video extensions (a folder with another video keeps its folder artwork).
const VIDEO_EXT: &[&str] = &["mkv", "mp4", "avi", "m4v", "mov", "wmv", "ts", "m2ts", "webm", "mpg", "mpeg", "flv", "ogv", "vob", "iso", "divx", "3gp"];

fn ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Companion files of `videos` among a folder's `entries`: the same stem
/// (`Film.mkv` -> `Film.pl.srt`, `Film.nfo`, `Film-poster.jpg`), and
/// folder artwork when every video in the folder goes.
pub fn companions(videos: &[PathBuf], entries: &[PathBuf]) -> Vec<PathBuf> {
    let going: BTreeSet<&PathBuf> = videos.iter().collect();
    let mut out = BTreeSet::new();
    let stems: Vec<String> = videos.iter().filter_map(|v| v.file_stem().map(|s| s.to_string_lossy().to_lowercase())).collect();
    let videos_left = entries.iter().any(|e| VIDEO_EXT.contains(&ext(e).as_str()) && !going.contains(e));
    for entry in entries {
        if going.contains(entry) || !COMPANION_EXT.contains(&ext(entry).as_str()) {
            continue;
        }
        let name = entry.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let stem = entry.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let same_stem = stems.iter().any(|s| name.starts_with(&format!("{s}.")) || name.starts_with(&format!("{s}-")) || name.starts_with(&format!("{s}_")));
        let art = !videos_left && FOLDER_ART.contains(&stem.as_str());
        if same_stem || art {
            out.insert(entry.clone());
        }
    }
    out.into_iter().collect()
}

pub struct Inputs<'a> {
    pub request: &'a PlanRequest,
    pub items: &'a [ItemRow],
    pub roots: &'a [PathBuf],
    pub impact: Impact,
    /// path -> what the disk says.
    pub disk: &'a dyn Fn(&Path) -> DiskFact,
    /// folder -> entries (companions and empty folders).
    pub listing: &'a dyn Fn(&Path) -> Option<Vec<PathBuf>>,
    pub waiting_group: Option<Uuid>,
    pub reupload_days: u32,
}

/// The plan (pure: everything about the disk comes through `disk`/`listing`).
pub fn build(i: &Inputs<'_>) -> Plan {
    let r = i.request;
    let items: Vec<&ItemRow> = i.items.iter().filter(|it| !r.skip_items.contains(&it.id)).collect();
    let mut problems = Vec::new();
    let mut files = Vec::new();
    let mut companion_files = Vec::new();
    let keep: BTreeSet<&str> = r.keep_companions.iter().map(String::as_str).collect();
    let mut disk_writable = true;
    if r.mode.touches_disk() {
        for item in &items {
            let path = PathBuf::from(&item.file_path);
            let fact = (i.disk)(&path);
            let problem = match fact.check {
                Ok(_) if !fact.dir_writable => Some("read_only_storage"),
                Ok(_) => None,
                // Nothing to remove: already gone, the row still goes.
                Err(PathError::NotFound) => Some("file_not_found"),
                Err(e) => Some(e.code()),
            };
            if matches!(problem, Some(p) if p != "file_not_found") {
                disk_writable = false;
                problems.push(Problem { code: problem.unwrap_or_default().into(), path: Some(item.file_path.clone()) });
            }
            files.push(PlanFile { path: item.file_path.clone(), size: fact.check.unwrap_or(0), item_id: Some(item.id), kind: "main".into(), problem: problem.map(str::to_owned), selected: true });
        }
        // Companions, folder by folder.
        let mut by_dir: std::collections::BTreeMap<PathBuf, Vec<PathBuf>> = Default::default();
        for item in &items {
            let p = PathBuf::from(&item.file_path);
            if let Some(dir) = p.parent() {
                by_dir.entry(dir.to_path_buf()).or_default().push(p.clone());
            }
        }
        for (dir, videos) in &by_dir {
            let Some(entries) = (i.listing)(dir) else { continue };
            for c in companions(videos, &entries) {
                let fact = (i.disk)(&c);
                let text = c.to_string_lossy().into_owned();
                let problem = match fact.check {
                    Ok(_) if !fact.dir_writable => Some("read_only_storage".to_owned()),
                    Ok(_) => None,
                    Err(e) => Some(e.code().to_owned()),
                };
                let selected = problem.is_none() && !keep.contains(text.as_str());
                companion_files.push(PlanFile { path: text, size: fact.check.unwrap_or(0), item_id: None, kind: "companion".into(), problem, selected });
            }
        }
    }
    // Which paths go, and the folders left empty after that.
    let removed: Vec<PathBuf> = files
        .iter()
        .chain(companion_files.iter())
        .filter(|f| f.selected && f.problem.is_none())
        .map(|f| PathBuf::from(&f.path))
        .collect();
    let folders = if r.mode.touches_disk() && disk_writable { paths::empty_after(&removed, i.roots, i.listing) } else { Vec::new() };
    let delete_bytes = files.iter().chain(companion_files.iter()).filter(|f| f.selected && f.problem.is_none()).map(|f| f.size).sum();
    if items.is_empty() {
        problems.push(Problem { code: "nothing_to_remove".into(), path: None });
    }
    if i.impact.watching_now > 0 {
        problems.push(Problem { code: "watching_now".into(), path: None });
    }
    if i.waiting_group.is_some() && r.mode.reupload().is_some() {
        problems.push(Problem { code: "already_waiting".into(), path: None });
    }
    let seasons = items.iter().filter_map(|it| it.season_number).collect::<BTreeSet<_>>().len();
    let title = match r.scope {
        Scope::Item => items.first().map(|it| it.title.clone()).unwrap_or_default(),
        _ => items.first().map(|it| it.series_title.clone().unwrap_or_else(|| it.title.clone())).unwrap_or_default(),
    };
    let mut plan = Plan {
        plan_id: String::new(),
        scope: r.scope,
        mode: r.mode,
        title,
        library_id: items.first().map(|it| it.library_id).unwrap_or_default(),
        items: items
            .iter()
            .map(|it| PlanItem {
                id: it.id,
                item_type: it.item_type.clone(),
                title: it.title.clone(),
                year: it.year,
                season: it.season_number,
                episode: it.episode_number,
                file_path: it.file_path.clone(),
                size: it.file_size,
                missing: it.file_state.as_deref() == Some("missing"),
            })
            .collect(),
        seasons,
        delete_count: removed.len(),
        delete_bytes,
        files,
        companions: companion_files,
        folders: folders.iter().map(|f| f.to_string_lossy().into_owned()).collect(),
        impact: i.impact.clone(),
        problems,
        disk_writable,
        typed_confirmation: r.mode.touches_disk() || r.scope != Scope::Item,
        waiting_group: i.waiting_group,
        reupload_days: i.reupload_days,
        exclude_from_scan: r.exclude_from_scan && r.mode == Mode::Library,
    };
    plan.plan_id = plan_id(&plan);
    plan
}

/// A hash of everything the removal depends on (not the id itself).
pub fn plan_id(p: &Plan) -> String {
    let mut h = Sha256::new();
    let mut add = |s: &str| {
        h.update(s.as_bytes());
        h.update([0u8]);
    };
    add(p.mode.as_str());
    add(&format!("{:?}", p.scope));
    add(&p.exclude_from_scan.to_string());
    for it in &p.items {
        add(&it.id.to_string());
        add(&it.file_path);
        add(&format!("{:?}", it.size));
    }
    for f in p.files.iter().chain(p.companions.iter()) {
        add(&f.path);
        add(&f.size.to_string());
        add(&format!("{:?}{}", f.problem, f.selected));
    }
    for d in &p.folders {
        add(d);
    }
    add(&p.impact.watching_now.to_string());
    let digest = h.finalize();
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The typed confirmation: `USUŃ` / `USUN` / `DELETE` (any case) or the title.
pub fn confirmed(typed: Option<&str>, title: &str) -> bool {
    let Some(t) = typed.map(str::trim) else { return false };
    let upper = t.to_uppercase();
    upper == "USUŃ" || upper == "USUN" || upper == "DELETE" || (!title.trim().is_empty() && t == title.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u128, path: &str, season: Option<i32>, episode: Option<i32>) -> ItemRow {
        ItemRow {
            id: Uuid::from_u128(id),
            library_id: Uuid::from_u128(99),
            library_type: "tv_shows".into(),
            item_type: if season.is_some() { "episode" } else { "movie" }.into(),
            title: "Ranczo".into(),
            year: Some(2006),
            season_number: season,
            episode_number: episode,
            file_path: path.into(),
            file_size: Some(1000),
            file_modified_at: None,
            duration_seconds: Some(2700.0),
            bitrate_kbps: None,
            series_id: season.map(|_| Uuid::from_u128(7)),
            series_title: season.map(|_| "Ranczo".to_string()),
            height: Some(576),
            video_codec: Some("mpeg4".into()),
            file_fingerprint: None,
            file_state: None,
            provider_data: None,
            created_at: chrono::Utc::now(),
        }
    }

    fn listing(dir: &Path) -> Option<Vec<PathBuf>> {
        Some(match dir.to_string_lossy().as_ref() {
            "/lib/Ranczo/S01" => vec!["/lib/Ranczo/S01/e01.avi".into(), "/lib/Ranczo/S01/e01.pl.srt".into(), "/lib/Ranczo/S01/e02.avi".into(), "/lib/Ranczo/S01/e02.nfo".into()],
            "/lib/Ranczo" => vec!["/lib/Ranczo/S01".into(), "/lib/Ranczo/poster.jpg".into()],
            "/lib/Film (2020)" => vec!["/lib/Film (2020)/Film.mkv".into(), "/lib/Film (2020)/poster.jpg".into(), "/lib/Film (2020)/Film.en.srt".into(), "/lib/Film (2020)/Inny.srt".into()],
            "/lib" => vec!["/lib/Ranczo".into(), "/lib/Film (2020)".into()],
            _ => vec![],
        })
    }

    fn ok_disk(_: &Path) -> DiskFact {
        DiskFact { check: Ok(1000), dir_writable: true }
    }

    fn request(scope: Scope, mode: Mode) -> PlanRequest {
        PlanRequest { item_id: Uuid::from_u128(1), scope, season: Some(1), mode, exclude_from_scan: false, keep_companions: vec![], skip_items: vec![] }
    }

    fn roots() -> Vec<PathBuf> {
        vec!["/lib".into()]
    }

    #[test]
    fn a_film_with_its_companions_and_folder() {
        let items = vec![item(1, "/lib/Film (2020)/Film.mkv", None, None)];
        let r = request(Scope::Item, Mode::Disk);
        let plan = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact::default(), disk: &ok_disk, listing: &listing, waiting_group: None, reupload_days: 7 });
        let companions: Vec<&str> = plan.companions.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(companions, vec!["/lib/Film (2020)/Film.en.srt", "/lib/Film (2020)/poster.jpg"], "Inny.srt is another film's");
        // Inny.srt stays, so the folder stays.
        assert!(plan.folders.is_empty());
        assert_eq!((plan.delete_count, plan.delete_bytes), (3, 3000));
        assert!(plan.typed_confirmation && plan.disk_writable);
        // Unticking a companion keeps it and changes the plan id.
        let r2 = PlanRequest { keep_companions: vec!["/lib/Film (2020)/poster.jpg".into()], ..r.clone() };
        let plan2 = build(&Inputs { request: &r2, items: &items, roots: &roots(), impact: Impact::default(), disk: &ok_disk, listing: &listing, waiting_group: None, reupload_days: 7 });
        assert_eq!(plan2.delete_count, 2);
        assert_ne!(plan.plan_id, plan2.plan_id);
    }

    #[test]
    fn a_season_empties_its_folder_not_the_show() {
        let items = vec![item(1, "/lib/Ranczo/S01/e01.avi", Some(1), Some(1)), item(2, "/lib/Ranczo/S01/e02.avi", Some(1), Some(2))];
        let r = request(Scope::Season, Mode::Disk);
        let plan = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact::default(), disk: &ok_disk, listing: &listing, waiting_group: None, reupload_days: 7 });
        assert_eq!(plan.folders, vec!["/lib/Ranczo/S01"]);
        assert_eq!(plan.delete_count, 4, "2 episodes, a subtitle, an NFO");
        assert_eq!(plan.seasons, 1);
        assert_eq!(plan.title, "Ranczo");
    }

    #[test]
    fn library_only_touches_no_file() {
        let items = vec![item(1, "/lib/Film (2020)/Film.mkv", None, None)];
        let r = request(Scope::Item, Mode::Library);
        let plan = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact::default(), disk: &ok_disk, listing: &listing, waiting_group: None, reupload_days: 7 });
        assert!(plan.files.is_empty() && plan.companions.is_empty() && plan.folders.is_empty());
        assert!(!plan.typed_confirmation, "one film, only from Lisek: a plain confirmation");
        assert_eq!(plan.delete_count, 0);
    }

    #[test]
    fn problems_are_found_before_anything_happens() {
        let items = vec![item(1, "/lib/Film (2020)/Film.mkv", None, None)];
        let r = request(Scope::Item, Mode::Disk);
        let read_only = |_: &Path| DiskFact { check: Ok(1000), dir_writable: false };
        let plan = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact::default(), disk: &read_only, listing: &listing, waiting_group: None, reupload_days: 7 });
        assert!(!plan.disk_writable);
        assert_eq!(plan.problems[0].code, "read_only_storage");
        assert_eq!(plan.delete_count, 0);
        let gone = |_: &Path| DiskFact { check: Err(PathError::NotFound), dir_writable: true };
        let plan = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact { watching_now: 2, ..Impact::default() }, disk: &gone, listing: &listing, waiting_group: Some(Uuid::nil()), reupload_days: 7 });
        assert!(plan.disk_writable, "an already gone file is no obstacle");
        assert_eq!(plan.files[0].problem.as_deref(), Some("file_not_found"));
        assert!(plan.problems.iter().any(|p| p.code == "watching_now"));
        let outside = |_: &Path| DiskFact { check: Err(PathError::Escapes), dir_writable: true };
        let plan = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact::default(), disk: &outside, listing: &listing, waiting_group: None, reupload_days: 7 });
        assert!(!plan.disk_writable);
        assert_eq!(plan.problems[0].code, "path_escapes_library");
    }

    #[test]
    fn the_plan_id_follows_the_state() {
        let items = vec![item(1, "/lib/Film (2020)/Film.mkv", None, None)];
        let r = request(Scope::Item, Mode::Disk);
        let a = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact::default(), disk: &ok_disk, listing: &listing, waiting_group: None, reupload_days: 7 });
        let b = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact::default(), disk: &ok_disk, listing: &listing, waiting_group: None, reupload_days: 7 });
        assert_eq!(a.plan_id, b.plan_id, "the same state, the same id");
        let bigger = |_: &Path| DiskFact { check: Ok(2000), dir_writable: true };
        let c = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact::default(), disk: &bigger, listing: &listing, waiting_group: None, reupload_days: 7 });
        assert_ne!(a.plan_id, c.plan_id, "a file changed");
        let d = build(&Inputs { request: &r, items: &items, roots: &roots(), impact: Impact { watching_now: 1, ..Impact::default() }, disk: &ok_disk, listing: &listing, waiting_group: None, reupload_days: 7 });
        assert_ne!(a.plan_id, d.plan_id, "someone started watching");
    }

    #[test]
    fn typed_confirmation() {
        assert!(confirmed(Some(" usuń "), "X"));
        assert!(confirmed(Some("DELETE"), "X"));
        assert!(confirmed(Some("Ranczo"), "Ranczo"));
        assert!(!confirmed(Some("tak"), "Ranczo"));
        assert!(!confirmed(None, "Ranczo"));
        assert!(!confirmed(Some(""), ""));
    }

    #[test]
    fn companions_of_one_video_among_many() {
        let entries: Vec<PathBuf> = vec!["/d/A.mkv".into(), "/d/A.pl.srt".into(), "/d/AB.srt".into(), "/d/B.mkv".into(), "/d/poster.jpg".into(), "/d/A-poster.jpg".into()];
        let c = companions(&["/d/A.mkv".into()], &entries);
        assert_eq!(c, vec![PathBuf::from("/d/A-poster.jpg"), PathBuf::from("/d/A.pl.srt")], "AB.srt is not A's; the folder poster stays with B");
        let both = companions(&["/d/A.mkv".into(), "/d/B.mkv".into()], &entries);
        assert!(both.contains(&PathBuf::from("/d/poster.jpg")));
    }
}
