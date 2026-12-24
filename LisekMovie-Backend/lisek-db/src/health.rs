//! Faza 51: problems of a library, found from what the database knows:
//! duplicates, titles no provider recognises, files that cannot be read,
//! names nothing can be made of. No file is opened here; the one check that
//! needs the disk (pictures) is done by the server and handed in.
//!
//! Every problem has a fingerprint that names it, not its row, so what an
//! administrator ignored stays ignored, and a problem that is gone closes
//! itself at the next check ([`store`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use chrono::{DateTime, Utc};
use lisek_library::naming::claim::{Claim, Fit};
use lisek_library::naming::episode::{Marker, read_episode};
use lisek_library::naming::title::read_title;
use lisek_library::{compact_key, similarity};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::DbError;

// ---- Settings -----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
#[schema(as = LibraryHealthSettings)]
pub struct Settings {
    /// An item found for certain takes the title of its metadata provider.
    pub provider_titles: bool,
    /// Report gaps in the numbering of episodes.
    pub numbering_gaps: bool,
    /// List missing backdrops and logos too (for information, the badge does
    /// not count them), not only posters.
    pub all_artwork: bool,
    /// This many decoder warnings in one file are worth a report.
    pub decode_warnings: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { provider_titles: true, numbering_gaps: true, all_artwork: true, decode_warnings: 500 }
    }
}

impl Settings {
    pub fn clamped(mut self) -> Self {
        self.decode_warnings = self.decode_warnings.clamp(1, 1_000_000);
        self
    }
}

pub async fn settings(pool: &PgPool) -> Result<Settings, DbError> {
    let stored: Option<serde_json::Value> = sqlx::query_scalar("SELECT library_health FROM server_settings WHERE id").fetch_optional(pool).await?;
    Ok(stored.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default())
}

pub async fn set_settings(pool: &PgPool, settings: &Settings) -> Result<(), DbError> {
    sqlx::query("UPDATE server_settings SET library_health = $1 WHERE id").bind(serde_json::to_value(settings).unwrap_or_default()).execute(pool).await?;
    Ok(())
}

// ---- Problems -----------------------------------------------------------------------------------

/// The groups the panel shows, in its order.
pub const GROUPS: &[(&str, &[&str])] = &[
    ("duplicates", &["duplicate_series", "duplicate_movie", "duplicate_episode", "same_file"]),
    ("unmatched", &["unmatched", "doubtful_match"]),
    ("artwork", &["missing_artwork"]),
    ("read_errors", &["unreadable", "pictures_failed", "decode_warnings"]),
    ("naming", &["wrong_name_id", "no_episode_number", "film_among_series", "series_among_films", "extra_as_item", "empty_folder", "numbering_gap"]),
];

pub fn group_of(kind: &str) -> &'static str {
    GROUPS.iter().find(|(_, kinds)| kinds.contains(&kind)).map_or("naming", |(group, _)| group)
}

/// A problem as found, before it is stored.
#[derive(Debug, Clone)]
pub struct Found {
    pub fingerprint: String,
    pub kind: &'static str,
    pub library_id: Uuid,
    pub item_id: Option<Uuid>,
    /// `high`, `medium` or `info`.
    pub confidence: &'static str,
    pub title: String,
    pub details: serde_json::Value,
}

/// A stable name out of parts (FNV-1a over their text).
pub fn fingerprint(kind: &str, parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.bytes().chain([0]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{kind}:{hash:016x}")
}

#[derive(sqlx::FromRow)]
struct Entry {
    id: Uuid,
    title: String,
    year: Option<i32>,
    item_id: Option<Uuid>,
    files: i64,
    path: Option<String>,
    provider_data: Option<serde_json::Value>,
    folders: Vec<String>,
    /// The year the folder of a series was told apart by.
    key_year: Option<i32>,
    part: Option<String>,
    size: Option<i64>,
    height: Option<i32>,
    keys: Vec<String>,
    /// The ids somebody wrote into the name.
    name_ids: Option<serde_json::Value>,
}

/// Union of what belongs together.
struct Groups(Vec<usize>);

impl Groups {
    fn root(&mut self, mut at: usize) -> usize {
        while self.0[at] != at {
            self.0[at] = self.0[self.0[at]];
            at = self.0[at];
        }
        at
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

/// Pairs an administrator said are not duplicates.
type Exceptions = HashSet<(Uuid, Uuid)>;

fn pair(a: Uuid, b: Uuid) -> (Uuid, Uuid) {
    if a < b { (a, b) } else { (b, a) }
}

async fn exceptions(pool: &PgPool, library_id: Uuid) -> Result<Exceptions, DbError> {
    let rows: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT details->'members' FROM library_issues WHERE library_id = $1 AND status = 'ignored' AND kind LIKE 'duplicate%' AND details ? 'members'",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    let mut out = Exceptions::new();
    for members in rows {
        let ids: Vec<Uuid> = members.as_array().into_iter().flatten().filter_map(|m| m.get("id")?.as_str()?.parse().ok()).collect();
        for (n, a) in ids.iter().enumerate() {
            out.extend(ids[n + 1..].iter().map(|b| pair(*a, *b)));
        }
    }
    Ok(out)
}

/// Series or films that are one production: why, and how sure.
fn duplicates(entries: &[Entry], kind: &'static str, library_id: Uuid, except: &Exceptions) -> Vec<Found> {
    let ids: Vec<BTreeMap<String, String>> = entries.iter().map(|e| e.provider_data.as_ref().map(crate::identity::ids_of).unwrap_or_default()).collect();
    // A year somebody wrote in a name tells two productions of one title
    // apart, whatever a provider made of them.
    let written: Vec<Option<i32>> =
        entries.iter().map(|e| read_title(&e.title).year.or_else(|| e.folders.iter().find_map(|f| read_title(file_name(f)).year)).or(e.key_year)).collect();
    let read: Vec<(String, Option<i32>)> = entries
        .iter()
        .zip(&written)
        .map(|(e, written)| {
            let title = read_title(&e.title);
            (compact_key(if title.title.is_empty() { &e.title } else { &title.title }), written.or(e.year))
        })
        .collect();
    let named: Vec<lisek_library::Ids> = entries.iter().map(|e| e.name_ids.as_ref().map(crate::identity::ids_of).unwrap_or_default()).collect();
    let differ = |a: usize, b: usize| ids[a].iter().any(|(k, id)| ids[b].get(k).is_some_and(|other| other != id));
    let same_id = |a: usize, b: usize| ids[a].iter().any(|(k, id)| ids[b].get(k) == Some(id));
    // The names say one title and one year (and no two ids of one service):
    // different matches mean that one of them is wrong.
    let namesakes = |a: usize, b: usize| {
        read[a].0 == read[b].0 && !read[a].0.is_empty() && written[a].is_some() && written[a] == written[b] && !lisek_library::naming::ids::conflict(&named[a], &named[b])
    };
    let one_folder = |a: usize, b: usize| !entries[a].folders.is_empty() && entries[a].folders == entries[b].folders;
    let mut edges: Vec<(usize, usize, &'static str, &'static str)> = Vec::new();
    let mut by: HashMap<String, Vec<usize>> = HashMap::new();
    for (n, entry) in entries.iter().enumerate() {
        for (id_kind, id) in &ids[n] {
            by.entry(format!("id\0{id_kind}\0{id}")).or_default().push(n);
        }
        for folder in &entry.folders {
            by.entry(format!("folder\0{folder}")).or_default().push(n);
        }
        if !read[n].0.is_empty() {
            by.entry(format!("key\0{}", read[n].0)).or_default().push(n);
        }
        for key in &entry.keys {
            by.entry(format!("key\0{key}")).or_default().push(n);
        }
    }
    let mut buckets: Vec<(&String, &Vec<usize>)> = by.iter().filter(|(_, v)| v.len() > 1).collect();
    buckets.sort();
    for (key, members) in buckets {
        let reason = key.split('\0').next().unwrap_or_default();
        for (n, a) in members.iter().enumerate() {
            for b in &members[n + 1..] {
                if a == b {
                    continue;
                }
                // One of them may be matched to something else: for the
                // administrator to look at.
                let sure = if differ(*a, *b) { "medium" } else { "high" };
                match reason {
                    "id" => edges.push((*a, *b, "same_id", sure)),
                    // A series of several folders may hold several
                    // productions: sharing one of them proves little.
                    "folder" if one_folder(*a, *b) => edges.push((*a, *b, "same_folder", sure)),
                    "folder" => edges.push((*a, *b, "same_folder", "medium")),
                    _ => match (read[*a].1, read[*b].1) {
                        _ if differ(*a, *b) && namesakes(*a, *b) => edges.push((*a, *b, "same_title", "medium")),
                        _ if differ(*a, *b) => {}
                        (Some(x), Some(y)) if x != y => {
                            if (x - y).abs() == 1 {
                                edges.push((*a, *b, "same_title", "medium"));
                            }
                        }
                        // The year of one unknown: it may be a remake.
                        (x, y) if x != y => edges.push((*a, *b, "same_title", "medium")),
                        _ => edges.push((*a, *b, "same_title", "high")),
                    },
                }
            }
        }
    }
    // Nearly the same title in the same year: a typo, or two seasons of a
    // name; compared within a year and a first letter only.
    let mut near: HashMap<(i32, Option<char>), Vec<usize>> = HashMap::new();
    for (n, (key, year)) in read.iter().enumerate() {
        if let Some(year) = year
            && key.chars().count() >= 5
        {
            near.entry((*year, key.chars().next())).or_default().push(n);
        }
    }
    for members in near.values().filter(|m| m.len() > 1 && m.len() <= 400) {
        for (n, a) in members.iter().enumerate() {
            for b in &members[n + 1..] {
                let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
                let (x, y) = (&read[*a].0, &read[*b].0);
                if x != y && digits(x) == digits(y) && !differ(*a, *b) && similarity(x, y) >= 0.9 {
                    edges.push((*a, *b, "similar_title", "medium"));
                }
            }
        }
    }

    let mut groups = Groups((0..entries.len()).collect());
    edges.retain(|(a, b, ..)| entries[*a].part == entries[*b].part && !except.contains(&pair(entries[*a].id, entries[*b].id)));
    // What is like two others does not make those two alike: "Alfa" may be
    // "Alfa (2001)" or "Alfa (2019)", never both.
    edges.sort_by_key(|(a, b, _, confidence)| (*confidence != "high", *a, *b));
    let mut joined: HashMap<usize, Vec<usize>> = HashMap::new();
    // Files of one folder are one production, whatever each was matched to,
    // and so are two folders of one title and year.
    let apart = |a: usize, b: usize| {
        let years = matches!((read[a].1, read[b].1), (Some(x), Some(y)) if (x - y).abs() > 1);
        !one_folder(a, b) && !same_id(a, b) && (years || (differ(a, b) && !namesakes(a, b)))
    };
    edges.retain(|(a, b, ..)| {
        let (x, y) = (groups.root(*a), groups.root(*b));
        if x == y {
            return true;
        }
        let (of_x, of_y) = (joined.remove(&x).unwrap_or_else(|| vec![x]), joined.remove(&y).unwrap_or_else(|| vec![y]));
        let clash = of_x.iter().any(|n| of_y.iter().any(|m| apart(*n, *m)));
        if clash {
            joined.insert(x, of_x);
            joined.insert(y, of_y);
            return false;
        }
        groups.join(x, y);
        joined.insert(groups.root(x), of_x.into_iter().chain(of_y).collect());
        true
    });
    let mut members: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut why: HashMap<usize, (BTreeSet<&str>, bool)> = HashMap::new();
    for (a, b, reason, confidence) in &edges {
        let root = groups.root(*a);
        members.entry(root).or_default().extend([*a, *b]);
        let entry = why.entry(root).or_insert_with(|| (BTreeSet::new(), true));
        entry.0.insert(reason);
        entry.1 &= *confidence == "high";
    }
    let mut out = Vec::new();
    for (root, group) in members {
        let mut group: Vec<&Entry> = group.into_iter().map(|n| &entries[n]).collect();
        group.sort_by_key(|e| (std::cmp::Reverse(e.files), e.id));
        let mut sorted: Vec<String> = group.iter().map(|e| e.id.to_string()).collect();
        sorted.sort();
        let (reasons, certain) = &why[&root];
        out.push(Found {
            fingerprint: fingerprint(kind, &sorted.iter().map(String::as_str).collect::<Vec<_>>()),
            kind,
            library_id,
            item_id: group[0].item_id,
            confidence: if *certain { "high" } else { "medium" },
            title: group[0].title.clone(),
            details: serde_json::json!({
                "reasons": reasons,
                "members": group.iter().take(20).map(|e| serde_json::json!({
                    "id": e.id, "item_id": e.item_id, "title": e.title, "year": e.year, "files": e.files, "path": e.path, "size": e.size, "height": e.height,
                })).collect::<Vec<_>>(),
            }),
        });
    }
    out
}

async fn series_duplicates(pool: &PgPool, library_id: Uuid, except: &Exceptions) -> Result<Vec<Found>, DbError> {
    let entries: Vec<Entry> = sqlx::query_as(
        "SELECT s.id, s.title, \
                CASE WHEN jsonb_typeof(r.metadata->'provider_data'->'year') = 'number' THEN (r.metadata->'provider_data'->>'year')::numeric::int END AS year, \
                s.representative_item_id AS item_id, s.episode_count::bigint AS files, \
                f.path, f.folders, (SELECT max(k.year) FROM series_keys k WHERE k.series_id = s.id AND NOT k.merged) AS key_year, NULL::text AS part, NULL::bigint AS size, NULL::int AS height, \
                coalesce((SELECT jsonb_object_agg(k, v) FROM jsonb_each(CASE WHEN jsonb_typeof(r.metadata->'provider_data') = 'object' THEN r.metadata->'provider_data' ELSE '{}'::jsonb END) AS x(k, v) WHERE k LIKE '%\\_id'), '{}'::jsonb) AS provider_data, \
                '{}'::text[] AS keys, r.metadata->'name_ids' AS name_ids \
         FROM series s LEFT JOIN media_items r ON r.id = s.representative_item_id \
         JOIN LATERAL (SELECT min(coalesce(m.series_folder, m.file_path)) AS path, coalesce(array_agg(DISTINCT m.series_folder) FILTER (WHERE m.series_folder IS NOT NULL), '{}') AS folders \
                       FROM episodes e JOIN media_items m ON m.id = e.media_item_id WHERE e.series_id = s.id) f ON true \
         WHERE s.library_id = $1 AND s.episode_count > 0 ORDER BY s.id",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    Ok(duplicates(&entries, "duplicate_series", library_id, except))
}

async fn movie_duplicates(pool: &PgPool, library_id: Uuid, except: &Exceptions) -> Result<Vec<Found>, DbError> {
    let entries: Vec<Entry> = sqlx::query_as(
        "SELECT m.id, m.title, m.year, m.id AS item_id, 1::bigint AS files, m.file_path AS path, '{}'::text[] AS folders, NULL::int AS key_year, m.metadata->>'part' AS part, m.file_size AS size, \
                (SELECT s.height FROM media_streams s WHERE s.media_item_id = m.id AND s.stream_type = 'video' ORDER BY s.stream_index LIMIT 1) AS height, \
                coalesce((SELECT jsonb_object_agg(k, v) FROM jsonb_each(CASE WHEN jsonb_typeof(m.metadata->'provider_data') = 'object' THEN m.metadata->'provider_data' ELSE '{}'::jsonb END) AS x(k, v) WHERE k LIKE '%\\_id'), '{}'::jsonb) AS provider_data, \
                '{}'::text[] AS keys, m.metadata->'name_ids' AS name_ids \
         FROM media_items m WHERE m.library_id = $1 AND m.item_type = 'movie' ORDER BY m.id",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    Ok(duplicates(&entries, "duplicate_movie", library_id, except))
}

#[derive(sqlx::FromRow)]
struct EpisodeGroup {
    title: String,
    season: i32,
    episode: i32,
    ids: Vec<Uuid>,
    paths: Vec<String>,
    sizes: Vec<Option<i64>>,
    heights: Vec<Option<i32>>,
}

async fn episode_duplicates(pool: &PgPool, library_id: Uuid, except: &Exceptions) -> Result<Vec<Found>, DbError> {
    let rows: Vec<EpisodeGroup> = sqlx::query_as(
        "SELECT s.title, e.season_number AS season, e.episode_number AS episode, array_agg(m.id ORDER BY m.id) AS ids, array_agg(m.file_path ORDER BY m.id) AS paths, \
                array_agg(m.file_size ORDER BY m.id) AS sizes, \
                array_agg((SELECT z.height FROM media_streams z WHERE z.media_item_id = m.id AND z.stream_type = 'video' ORDER BY z.stream_index LIMIT 1) ORDER BY m.id) AS heights \
         FROM episodes e JOIN series s ON s.id = e.series_id JOIN media_items m ON m.id = e.media_item_id \
         WHERE s.library_id = $1 GROUP BY s.id, s.title, e.season_number, e.episode_number, e.end_episode_number HAVING count(*) > 1 \
         ORDER BY s.title, e.season_number, e.episode_number LIMIT 5000",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|g| g.ids.iter().enumerate().any(|(n, a)| g.ids[n + 1..].iter().any(|b| !except.contains(&pair(*a, *b)))))
        .map(|g| {
            let ids: Vec<String> = g.ids.iter().map(Uuid::to_string).collect();
            Found {
                fingerprint: fingerprint("duplicate_episode", &ids.iter().map(String::as_str).collect::<Vec<_>>()),
                kind: "duplicate_episode",
                library_id,
                item_id: g.ids.first().copied(),
                confidence: "high",
                title: g.title.clone(),
                details: serde_json::json!({
                    "season": g.season, "episode": g.episode, "reasons": ["same_episode"],
                    "members": g.ids.iter().zip(&g.paths).zip(g.sizes.iter().zip(&g.heights)).take(20).map(|((id, path), (size, height))| serde_json::json!({
                        "id": id, "item_id": id, "title": g.title, "files": 1, "path": path, "size": size, "height": height,
                    })).collect::<Vec<_>>(),
                }),
            }
        })
        .collect())
}

/// One file as two items: the same name and size under two paths (a link, a
/// copy, one folder reached in two ways).
async fn same_files(pool: &PgPool, library_id: Uuid, already: &HashSet<Uuid>) -> Result<Vec<Found>, DbError> {
    type Row = (Vec<Uuid>, Vec<String>, i64, String);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT array_agg(m.id ORDER BY m.id), array_agg(m.file_path ORDER BY m.id), m.file_size, min(m.title) \
         FROM media_items m WHERE m.library_id = $1 AND m.item_type IN ('movie', 'episode') AND m.file_size > 1048576 \
         GROUP BY m.file_size, lower(regexp_replace(m.file_path, '^.*[/\\\\]', '')), m.duration_seconds HAVING count(*) > 1 LIMIT 2000",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(ids, ..)| !ids.iter().all(|id| already.contains(id)))
        .map(|(ids, paths, size, title)| Found {
            fingerprint: fingerprint("same_file", &paths.iter().map(String::as_str).collect::<Vec<_>>()),
            kind: "same_file",
            library_id,
            item_id: ids.first().copied(),
            confidence: "medium",
            title,
            details: serde_json::json!({ "size": size, "paths": paths.iter().take(20).collect::<Vec<_>>(), "items": ids.iter().take(20).collect::<Vec<_>>() }),
        })
        .collect())
}

/// Films and series no provider recognised. Edited ones are somebody's work,
/// not a problem.
async fn unmatched(pool: &PgPool, library_id: Uuid) -> Result<Vec<Found>, DbError> {
    type Row = (Uuid, Uuid, String, Option<i32>, String, Option<serde_json::Value>, bool);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT coalesce(s.id, m.id), m.id, coalesce(s.title, m.title), m.year, m.file_path, m.metadata->'name_ids', s.id IS NOT NULL \
         FROM media_items m LEFT JOIN series s ON s.representative_item_id = m.id \
         WHERE m.library_id = $1 AND (m.item_type = 'movie' OR s.id IS NOT NULL) AND NOT (m.metadata ? 'provider') AND NOT (m.metadata ? 'concert') \
           AND NOT m.metadata_locked AND cardinality(m.locked_fields) = 0 \
           AND (NOT (m.metadata ? 'provider_data') OR m.metadata->'provider_data' = m.metadata->'name_ids') \
         ORDER BY 3 LIMIT 20000",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, item, title, year, path, named, series)| {
            let read = read_title(&title);
            Found {
                fingerprint: fingerprint("unmatched", &[&id.to_string()]),
                kind: "unmatched",
                library_id,
                item_id: Some(item),
                confidence: "high",
                details: serde_json::json!({
                    "asked_title": if series { read.title.as_str() } else { title.as_str() }, "year": year.or(read.year), "path": path,
                    "ids": named.as_ref().map(crate::identity::ids_of).unwrap_or_default(), "series": series,
                }),
                title,
            }
        })
        .collect())
}

/// Ids written into names that are another production's: TheTVDB's number as
/// TMDB's, most of the time. The server does without them (`refuse_name_ids`);
/// other programs reading the names do not. Once a folder, or a file.
async fn wrong_name_ids(pool: &PgPool, library_id: Uuid) -> Result<Vec<Found>, DbError> {
    type Row = (Uuid, String, String, serde_json::Value, serde_json::Value, Option<serde_json::Value>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT DISTINCT ON (2) m.id, coalesce(m.series_folder, m.file_path), coalesce(s.title, m.title), m.metadata->'name_ids', m.metadata->'name_ids_refused', m.metadata->'provider_data' \
         FROM media_items m LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series s ON s.id = e.series_id \
         WHERE m.library_id = $1 AND m.item_type IN ('movie', 'episode') AND m.metadata ? 'name_ids' AND m.metadata ? 'name_ids_refused' \
           AND m.file_state IS NULL AND NOT m.metadata_locked AND NOT ($2 = ANY(m.locked_fields)) \
         ORDER BY 2, m.season_number, m.episode_number, m.id",
    )
    .bind(library_id)
    .bind(crate::identity::PROVIDER_IDS_LOCK)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for (item, path, title, named, refused, data) in rows {
        let (named, ids) = (crate::identity::ids_of(&named), data.as_ref().map(crate::identity::ids_of).unwrap_or_default());
        for wrong in crate::identity::refused_ids(&refused).into_iter().filter(|r| named.get(&r.kind) == Some(&r.id)) {
            out.push(Found {
                fingerprint: fingerprint("wrong_name_id", &[&path, &wrong.kind, &wrong.id]),
                kind: "wrong_name_id",
                library_id,
                item_id: Some(item),
                confidence: "medium",
                title: title.clone(),
                details: serde_json::json!({
                    "path": path, "wrong_ids": { wrong.kind.as_str(): wrong.id }, "matched_title": wrong.title, "matched_year": wrong.year, "ids": ids,
                }),
            });
        }
    }
    Ok(out)
}

#[derive(sqlx::FromRow)]
struct MatchedRow {
    /// The series, or the film.
    id: Uuid,
    item_id: Uuid,
    title: String,
    series: bool,
    year: Option<i32>,
    path: String,
    folder: Option<String>,
    /// Of the match: its titles, its year and its ids only.
    matched: serde_json::Value,
}

/// Matches of another title and another year than the names say. What an
/// administrator edited or matched by hand is not doubted.
async fn doubtful(pool: &PgPool, library_id: Uuid) -> Result<Vec<Found>, DbError> {
    let rows: Vec<MatchedRow> = sqlx::query_as(
        "SELECT coalesce(s.id, m.id) AS id, m.id AS item_id, coalesce(s.title, m.title) AS title, s.id IS NOT NULL AS series, \
                CASE WHEN s.id IS NULL THEN m.year ELSE (SELECT max(k.year) FROM series_keys k WHERE k.series_id = s.id AND NOT k.merged) END AS year, \
                m.file_path AS path, m.series_folder AS folder, \
                (SELECT coalesce(jsonb_object_agg(k, v), '{}'::jsonb) FROM jsonb_each(CASE WHEN jsonb_typeof(m.metadata->'provider_data') = 'object' THEN m.metadata->'provider_data' ELSE '{}'::jsonb END) AS x(k, v) WHERE k IN ('title', 'original_title', 'year') OR k LIKE '%\\_id') AS matched \
         FROM media_items m LEFT JOIN series s ON s.representative_item_id = m.id \
         WHERE m.library_id = $1 AND (m.item_type = 'movie' OR s.id IS NOT NULL) AND m.metadata ? 'provider' AND NOT (m.metadata ? 'concert') \
           AND NOT m.metadata_locked AND cardinality(m.locked_fields) = 0 \
         ORDER BY 3, 1",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    let now_year = chrono::Datelike::year(&Utc::now());
    let found = rows.into_iter().filter_map(|row| {
        let text = |field: &str| row.matched.get(field).and_then(serde_json::Value::as_str).map(str::trim).filter(|t| !t.is_empty());
        let titles: Vec<&str> = ["title", "original_title"].iter().filter_map(|f| text(f)).collect();
        let year = row.matched.get("year").and_then(|y| y.as_i64().or_else(|| y.as_str()?.get(..4)?.parse().ok())).and_then(|y| i32::try_from(y).ok());
        let claim = if row.series {
            Claim::of_series(row.folder.as_deref().map(Path::new), &row.title, row.year)
        } else {
            Claim::of_film(Path::new(&row.path), row.year, now_year)
        };
        (claim.fit(&titles, year) == Fit::Other).then(|| Found {
            fingerprint: fingerprint("doubtful_match", &[&row.id.to_string()]),
            kind: "doubtful_match",
            library_id,
            item_id: Some(row.item_id),
            confidence: "medium",
            details: serde_json::json!({
                "asked_title": claim.titles.first(), "year": claim.year, "path": row.folder.as_deref().unwrap_or(&row.path), "series": row.series,
                "matched_title": titles.first(), "matched_year": year, "ids": crate::identity::ids_of(&row.matched),
            }),
            title: row.title.clone(),
        })
    });
    Ok(found.collect())
}

async fn read_errors(pool: &PgPool, library_id: Uuid, settings: &Settings) -> Result<Vec<Found>, DbError> {
    type Row = (Uuid, String, Option<i32>, Option<i32>, String, Option<String>, Option<String>, Option<i32>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT m.id, m.title, m.season_number, m.episode_number, m.file_path, m.probe_error, m.picture_error, m.decode_warnings FROM media_items m \
         WHERE m.library_id = $1 AND m.file_state IS DISTINCT FROM 'missing' AND (m.probe_error IS NOT NULL OR m.picture_error IS NOT NULL OR m.decode_warnings >= $2) \
         ORDER BY m.title LIMIT 20000",
    )
    .bind(library_id)
    .bind(settings.decode_warnings as i32)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, title, season, episode, path, probe, picture, warnings)| {
            let kind = if probe.is_some() {
                "unreadable"
            } else if picture.is_some() {
                "pictures_failed"
            } else {
                "decode_warnings"
            };
            Found {
                fingerprint: fingerprint(kind, &[&id.to_string()]),
                kind,
                library_id,
                item_id: Some(id),
                confidence: if kind == "unreadable" { "high" } else { "medium" },
                title,
                details: serde_json::json!({
                    "season": season, "episode": episode, "path": path, "warnings": warnings,
                    "reason": probe.as_deref().or(picture.as_deref()).map(reason_code), "raw": probe.or(picture),
                }),
            }
        })
        .collect())
}

/// Why a file could not be read, as a code the panel translates.
pub fn reason_code(raw: &str) -> &'static str {
    let raw = raw.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| raw.contains(w));
    if has(&["moov atom not found", "ebml header", "end of file", "truncat"]) {
        "truncated"
    } else if has(&["no such file", "os error 2)", "file_not_found"]) {
        "file_not_found"
    } else if has(&["permission denied", "access is denied", "os error 13"]) {
        "permission_denied"
    } else if has(&["timed out", "timeout"]) {
        "timeout"
    } else if has(&["no_video", "no video", "does not contain any stream", "output file does not contain"]) {
        "no_video"
    } else if has(&["input/output error", "os error 5)"]) {
        "disk_error"
    } else if has(&["decoder", "unsupported", "unknown codec", "could not find codec"]) {
        "unsupported_codec"
    } else if has(&["invalid data", "corrupt"]) {
        "damaged"
    } else {
        "unreadable"
    }
}

/// Names that look wrong for the library they are in.
async fn naming(pool: &PgPool, library_id: Uuid, library_type: &str, settings: &Settings) -> Result<Vec<Found>, DbError> {
    let mut out = Vec::new();
    let unplaced: Vec<(String, String)> = sqlx::query_as("SELECT file_path, reason FROM scan_unplaced WHERE library_id = $1 ORDER BY file_path LIMIT 20000").bind(library_id).fetch_all(pool).await?;
    for (path, reason) in unplaced {
        let kind = match reason.as_str() {
            "film_among_series" => "film_among_series",
            "empty_folder" => "empty_folder",
            _ => "no_episode_number",
        };
        out.push(Found {
            fingerprint: fingerprint(kind, &[&library_id.to_string(), &path]),
            kind,
            library_id,
            item_id: None,
            confidence: if kind == "empty_folder" { "info" } else { "medium" },
            title: file_name(&path).to_owned(),
            details: serde_json::json!({ "path": path }),
        });
    }

    let items: Vec<(Uuid, String, String)> =
        sqlx::query_as("SELECT id, title, file_path FROM media_items WHERE library_id = $1 AND item_type IN ('movie', 'episode') ORDER BY id").bind(library_id).fetch_all(pool).await?;
    for (id, title, path) in items {
        let kind = if lisek_library::scanner::is_extra_file(std::path::Path::new(&path)) {
            "extra_as_item"
        } else if library_type == "movies" && read_episode(stem(&path)).is_some_and(|e| e.marker == Marker::Full && e.season.is_some_and(|s| s < 100) && e.aired.is_none()) {
            "series_among_films"
        } else {
            continue;
        };
        out.push(Found {
            fingerprint: fingerprint(kind, &[&id.to_string()]),
            kind,
            library_id,
            item_id: Some(id),
            confidence: "medium",
            title,
            details: serde_json::json!({ "path": path }),
        });
    }

    if settings.numbering_gaps && library_type == "tv_shows" {
        // Seasons that are years hold days, not numbers; a season one can
        // miss half of is a collection of single episodes, not a gap.
        type Row = (Uuid, Option<Uuid>, String, i32, Vec<i32>, i32);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT s.id, s.representative_item_id, s.title, x.season_number, x.numbers, x.last FROM series s JOIN ( \
                SELECT e.series_id, e.season_number, array_agg(DISTINCT n ORDER BY n) AS numbers, max(n) AS last \
                FROM episodes e, generate_series(e.episode_number, least(greatest(coalesce(e.end_episode_number, e.episode_number), e.episode_number), e.episode_number + 50)) n \
                WHERE e.season_number BETWEEN 1 AND 99 GROUP BY e.series_id, e.season_number) x ON x.series_id = s.id \
             WHERE s.library_id = $1 AND cardinality(x.numbers) < x.last - (SELECT count(*) FROM unnest(x.numbers) z WHERE z < 1) AND cardinality(x.numbers) >= 3 \
               AND cardinality(x.numbers) * 2 >= x.last ORDER BY s.title, x.season_number LIMIT 5000",
        )
        .bind(library_id)
        .fetch_all(pool)
        .await?;
        for (series, item, title, season, numbers, last) in rows {
            let have: HashSet<i32> = numbers.into_iter().collect();
            let missing: Vec<i32> = (1..=last).filter(|n| !have.contains(n)).take(100).collect();
            if missing.is_empty() {
                continue;
            }
            out.push(Found {
                fingerprint: fingerprint("numbering_gap", &[&series.to_string(), &season.to_string()]),
                kind: "numbering_gap",
                library_id,
                item_id: item,
                confidence: "info",
                title,
                details: serde_json::json!({ "season": season, "missing": missing }),
            });
        }
    }
    Ok(out)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn stem(path: &str) -> &str {
    let name = file_name(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// Everything the database tells about one video library.
pub async fn detect(pool: &PgPool, library_id: Uuid, library_type: &str, providers: bool) -> Result<Vec<Found>, DbError> {
    let settings = settings(pool).await?;
    let except = exceptions(pool, library_id).await?;
    let mut found = Vec::new();
    match library_type {
        "movies" => found.extend(movie_duplicates(pool, library_id, &except).await?),
        "tv_shows" => {
            found.extend(series_duplicates(pool, library_id, &except).await?);
            found.extend(episode_duplicates(pool, library_id, &except).await?);
        }
        _ => {}
    }
    let grouped: HashSet<Uuid> = found
        .iter()
        .filter(|f| f.kind != "duplicate_series")
        .flat_map(|f| f.details["members"].as_array().cloned().unwrap_or_default())
        .filter_map(|m| m["id"].as_str()?.parse().ok())
        .collect();
    found.extend(same_files(pool, library_id, &grouped).await?);
    // Without a provider nothing can be recognised: that is one setting, not
    // a problem of every title.
    if providers && library_type != "concerts" {
        found.extend(unmatched(pool, library_id).await?);
        found.extend(doubtful(pool, library_id).await?);
        found.extend(wrong_name_ids(pool, library_id).await?);
    }
    found.extend(read_errors(pool, library_id, &settings).await?);
    if library_type != "concerts" {
        found.extend(naming(pool, library_id, library_type, &settings).await?);
    }
    Ok(found)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stored {
    pub open: usize,
    pub new: usize,
    pub fixed: usize,
}

/// Writes one check of a library. A problem found again is the same row, one
/// that was fixed opens again, an open one not found is fixed. `kinds`: what
/// this check looked for; other kinds are left alone.
pub async fn store(pool: &PgPool, library_id: Uuid, kinds: &[&str], found: &[Found]) -> Result<Stored, DbError> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('lisek-health:' || $1::text, 0))").bind(library_id).execute(&mut *tx).await?;
    // The database's clock: rows are compared with it.
    let started: DateTime<Utc> = sqlx::query_scalar("SELECT clock_timestamp()").fetch_one(&mut *tx).await?;
    let mut stored = Stored::default();
    let mut seen = HashSet::new();
    let found: Vec<&Found> = found.iter().filter(|f| seen.insert(f.fingerprint.as_str())).collect();
    for chunk in found.chunks(500) {
        let new: Vec<bool> = sqlx::query_scalar(
            "INSERT INTO library_issues AS i (fingerprint, kind, library_id, item_id, confidence, title, details, first_seen_at, last_seen_at) \
             SELECT t.fingerprint, t.kind, $1, t.item_id, t.confidence, left(t.title, 500), t.details, $8, $8 \
             FROM unnest($2::text[], $3::text[], $4::uuid[], $5::text[], $6::text[], $7::jsonb[]) AS t(fingerprint, kind, item_id, confidence, title, details) \
             WHERE t.item_id IS NULL OR EXISTS (SELECT 1 FROM media_items m WHERE m.id = t.item_id) \
             ON CONFLICT (fingerprint) DO UPDATE SET last_seen_at = $8, item_id = EXCLUDED.item_id, confidence = EXCLUDED.confidence, title = EXCLUDED.title, \
                details = EXCLUDED.details, status = CASE WHEN i.status = 'fixed' THEN 'open' ELSE i.status END, fixed_at = NULL \
             RETURNING (xmax = 0)",
        )
        .bind(library_id)
        .bind(chunk.iter().map(|f| f.fingerprint.as_str()).collect::<Vec<_>>())
        .bind(chunk.iter().map(|f| f.kind).collect::<Vec<_>>())
        .bind(chunk.iter().map(|f| f.item_id).collect::<Vec<_>>())
        .bind(chunk.iter().map(|f| f.confidence).collect::<Vec<_>>())
        .bind(chunk.iter().map(|f| f.title.as_str()).collect::<Vec<_>>())
        .bind(chunk.iter().map(|f| f.details.clone()).collect::<Vec<_>>())
        .bind(started)
        .fetch_all(&mut *tx)
        .await?;
        stored.new += new.into_iter().filter(|n| *n).count();
    }
    stored.fixed = sqlx::query(
        "UPDATE library_issues SET status = 'fixed', fixed_at = $2 WHERE library_id = $1 AND status = 'open' AND kind = ANY($3) AND last_seen_at < $2",
    )
    .bind(library_id)
    .bind(started)
    .bind(kinds.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await?
    .rows_affected() as usize;
    // Exceptions about things that are gone, and old news.
    sqlx::query(
        "DELETE FROM library_issues i WHERE i.library_id = $1 AND ((i.status = 'fixed' AND i.fixed_at < now() - interval '30 days') \
           OR (i.status = 'ignored' AND i.kind = 'duplicate_series' AND 2 > (SELECT count(*) FROM series s WHERE s.id::text IN (SELECT m->>'id' FROM jsonb_array_elements(i.details->'members') m))) \
           OR (i.status = 'ignored' AND i.kind IN ('duplicate_movie', 'duplicate_episode') AND 2 > (SELECT count(*) FROM media_items s WHERE s.id::text IN (SELECT m->>'id' FROM jsonb_array_elements(i.details->'members') m))))",
    )
    .bind(library_id)
    .execute(&mut *tx)
    .await?;
    stored.open = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM library_issues WHERE library_id = $1 AND status = 'open'").bind(library_id).fetch_one(&mut *tx).await? as usize;
    tx.commit().await?;
    Ok(stored)
}

/// Closes the problems the given rows were part of right away, before the
/// next check of the library says so.
pub async fn close(pool: &PgPool, ids: &[Uuid]) -> Result<u64, DbError> {
    Ok(sqlx::query("UPDATE library_issues SET status = 'fixed', fixed_at = now() WHERE id = ANY($1) AND status = 'open'").bind(ids).execute(pool).await?.rows_affected())
}

/// The same for one merge: every duplicate all of whose members took part.
pub async fn close_merged(pool: &PgPool, library_id: Uuid, members: &[Uuid]) -> Result<u64, DbError> {
    Ok(sqlx::query(
        "UPDATE library_issues i SET status = 'fixed', fixed_at = now() WHERE i.library_id = $1 AND i.status = 'open' AND i.kind LIKE 'duplicate%' \
           AND i.details ? 'members' AND NOT EXISTS (SELECT 1 FROM jsonb_array_elements(i.details->'members') m WHERE NOT (m->>'id' = ANY($2)))",
    )
    .bind(library_id)
    .bind(members.iter().map(Uuid::to_string).collect::<Vec<_>>())
    .execute(pool)
    .await?
    .rows_affected())
}

// ---- What the panel shows -----------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = LibraryIssue)]
pub struct Issue {
    pub id: Uuid,
    /// `duplicate_series`, `unmatched`, `missing_artwork` ...
    pub kind: String,
    pub library_id: Uuid,
    pub library_name: String,
    pub item_id: Option<Uuid>,
    pub confidence: Option<String>,
    pub title: String,
    /// What exactly, by kind.
    #[schema(value_type = Object)]
    pub details: serde_json::Value,
    pub status: String,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub ignored_at: Option<DateTime<Utc>>,
    pub ignored_by_name: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub kinds: Vec<String>,
    pub status: String,
    pub library_id: Option<Uuid>,
    pub search: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

/// A page of problems and how many there are.
pub async fn list(pool: &PgPool, filter: &Filter) -> Result<(Vec<Issue>, i64), DbError> {
    let search = filter.search.as_deref().map(|s| format!("%{}%", crate::catalog::escape_like(s.trim())));
    let condition = "WHERE i.status = $1 AND (cardinality($2::text[]) = 0 OR i.kind = ANY($2)) AND ($3::uuid IS NULL OR i.library_id = $3) \
         AND ($4::text IS NULL OR i.title ILIKE $4 OR i.details->>'path' ILIKE $4)";
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM library_issues i {condition}")))
        .bind(&filter.status)
        .bind(&filter.kinds)
        .bind(filter.library_id)
        .bind(&search)
        .fetch_one(pool)
        .await?;
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT i.id, i.kind, i.library_id, l.name AS library_name, i.item_id, i.confidence, i.title, i.details, i.status, i.first_seen_at, i.last_seen_at, i.ignored_at, i.ignored_by_name \
         FROM library_issues i JOIN libraries l ON l.id = i.library_id {condition} \
         ORDER BY array_position(ARRAY['high', 'medium', 'info'], i.confidence), i.title, i.id LIMIT $5 OFFSET $6"
    )))
    .bind(&filter.status)
    .bind(&filter.kinds)
    .bind(filter.library_id)
    .bind(&search)
    .bind(filter.limit)
    .bind(filter.offset)
    .fetch_all(pool)
    .await?;
    Ok((rows, total))
}

pub async fn issue(pool: &PgPool, id: Uuid) -> Result<Option<Issue>, DbError> {
    Ok(sqlx::query_as(
        "SELECT i.id, i.kind, i.library_id, l.name AS library_name, i.item_id, i.confidence, i.title, i.details, i.status, i.first_seen_at, i.last_seen_at, i.ignored_at, i.ignored_by_name \
         FROM library_issues i JOIN libraries l ON l.id = i.library_id WHERE i.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
#[schema(as = LibraryHealthSummary)]
pub struct Summary {
    /// Open problems by group (`duplicates`, `unmatched`, `artwork`,
    /// `read_errors`, `naming`).
    pub groups: BTreeMap<String, i64>,
    /// Open problems by kind.
    pub kinds: BTreeMap<String, i64>,
    /// What the badge counts: open problems but for the merely informative.
    pub open: i64,
    pub ignored: i64,
    /// Duplicates sure enough to be merged together.
    pub certain_duplicates: i64,
}

pub async fn summary(pool: &PgPool) -> Result<Summary, DbError> {
    let rows: Vec<(String, String, Option<String>, i64)> = sqlx::query_as("SELECT kind, status, confidence, count(*) FROM library_issues WHERE status <> 'fixed' GROUP BY 1, 2, 3").fetch_all(pool).await?;
    let mut out = Summary { groups: GROUPS.iter().map(|(g, _)| ((*g).to_owned(), 0)).collect(), ..Summary::default() };
    for (kind, status, confidence, count) in rows {
        if status == "ignored" {
            out.ignored += count;
            continue;
        }
        *out.groups.entry(group_of(&kind).to_owned()).or_default() += count;
        *out.kinds.entry(kind.clone()).or_default() += count;
        if confidence.as_deref() != Some("info") {
            out.open += count;
        }
        if confidence.as_deref() == Some("high") && matches!(kind.as_str(), "duplicate_series" | "duplicate_movie" | "duplicate_episode") {
            out.certain_duplicates += count;
        }
    }
    Ok(out)
}

/// Hides problems for good (`ignore`) or shows them again.
pub async fn set_ignored(pool: &PgPool, ids: &[Uuid], ignore: bool, by: &str) -> Result<u64, DbError> {
    let sql = if ignore {
        "UPDATE library_issues SET status = 'ignored', ignored_at = now(), ignored_by_name = $2 WHERE id = ANY($1) AND status = 'open'"
    } else {
        "UPDATE library_issues SET status = 'open', ignored_at = NULL, ignored_by_name = NULL WHERE id = ANY($1) AND status = 'ignored' AND $2 <> ''"
    };
    Ok(sqlx::query(sql).bind(ids).bind(by).execute(pool).await?.rows_affected())
}

// ---- What scans leave for the check -------------------------------------------------------------

/// The files the last scan could make nothing of, with why.
pub async fn set_unplaced(pool: &PgPool, library_id: Uuid, files: &[(String, &'static str)]) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    let paths: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
    sqlx::query("DELETE FROM scan_unplaced WHERE library_id = $1 AND NOT (file_path = ANY($2))").bind(library_id).bind(&paths).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO scan_unplaced (library_id, file_path, reason) SELECT DISTINCT ON (t.path) $1, t.path, t.reason FROM unnest($2::text[], $3::text[]) AS t(path, reason) \
         ON CONFLICT (library_id, file_path) DO UPDATE SET reason = EXCLUDED.reason",
    )
    .bind(library_id)
    .bind(&paths)
    .bind(files.iter().map(|f| f.1).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// What decoding a file for pictures came to (`error` `None`: it worked).
/// The most warnings one run gave are kept. Returns whether the error is a
/// new one for this file.
pub async fn set_picture_state(pool: &PgPool, item_id: Uuid, warnings: u32, error: Option<&str>) -> Result<bool, DbError> {
    let error: Option<String> = error.map(|e| e.chars().take(500).collect());
    let news: Option<bool> = sqlx::query_scalar(
        "UPDATE media_items m SET decode_warnings = CASE WHEN $2 > 0 THEN greatest(m.decode_warnings, $2) ELSE m.decode_warnings END, picture_error = $3, \
                picture_error_at = CASE WHEN $3::text IS NULL THEN NULL ELSE now() END \
         FROM (SELECT id, picture_error FROM media_items WHERE id = $1 FOR UPDATE) old \
         WHERE m.id = old.id AND (old.picture_error IS DISTINCT FROM $3 OR ($2 > 0 AND $2 > coalesce(m.decode_warnings, 0))) \
         RETURNING old.picture_error IS NULL AND $3::text IS NOT NULL",
    )
    .bind(item_id)
    .bind(i32::try_from(warnings).unwrap_or(i32::MAX))
    .bind(error)
    .fetch_optional(pool)
    .await?;
    Ok(news.unwrap_or(false))
}

// ---- For the server's part of the check, and for merges ------------------------------------------

/// Libraries this check is for, with their types.
pub async fn checked_libraries(pool: &PgPool) -> Result<Vec<(Uuid, String)>, DbError> {
    Ok(sqlx::query_as("SELECT id, library_type FROM libraries WHERE library_type IN ('movies', 'tv_shows', 'concerts') ORDER BY sort_order, name").fetch_all(pool).await?)
}

/// A matched film or series, and where its pictures can be.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ArtworkPlace {
    /// The film, or the series.
    pub id: Uuid,
    pub item_id: Uuid,
    pub title: String,
    pub file_path: String,
    pub series: bool,
    /// Pictures older than this are of another match (Unix milliseconds).
    pub reset_at: Option<i64>,
    pub poster_at: Option<i64>,
}

pub async fn artwork_places(pool: &PgPool, library_id: Uuid) -> Result<Vec<ArtworkPlace>, DbError> {
    Ok(sqlx::query_as(
        "SELECT coalesce(s.id, m.id) AS id, m.id AS item_id, coalesce(s.title, m.title) AS title, m.file_path, s.id IS NOT NULL AS series, \
                CASE WHEN jsonb_typeof(m.metadata->'artwork_reset_at') = 'number' THEN (m.metadata->>'artwork_reset_at')::numeric::bigint END AS reset_at, \
                CASE WHEN jsonb_typeof(m.metadata->'artwork_overrides'->'poster') = 'number' THEN (m.metadata->'artwork_overrides'->>'poster')::numeric::bigint END AS poster_at \
         FROM media_items m LEFT JOIN series s ON s.representative_item_id = m.id \
         WHERE m.library_id = $1 AND (m.item_type = 'movie' OR s.id IS NOT NULL) AND NOT (m.metadata ? 'concert') \
           AND m.file_state IS DISTINCT FROM 'missing' AND m.metadata ? 'provider' ORDER BY 3 LIMIT 50000",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?)
}

/// `(older series, new series)` where a series a scan just created has the id
/// of one the library has: one production under two names.
pub async fn same_id_as_new(pool: &PgPool, library_id: Uuid, new_series: &[Uuid]) -> Result<Vec<(Uuid, Uuid)>, DbError> {
    if new_series.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<(Uuid, DateTime<Utc>, Option<serde_json::Value>)> = sqlx::query_as(
        "SELECT s.id, s.created_at, r.metadata->'provider_data' FROM series s JOIN media_items r ON r.id = s.representative_item_id \
         WHERE s.library_id = $1 AND r.metadata ? 'provider' ORDER BY s.created_at, s.id",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    // Ids that name exactly one production; OMDb's is IMDb's.
    let mut owner: HashMap<(String, String), Uuid> = HashMap::new();
    let mut out = Vec::new();
    for (id, _, data) in rows {
        let ids = data.as_ref().map(crate::identity::ids_of).unwrap_or_default();
        let before: BTreeSet<Uuid> = ids.iter().filter_map(|(k, v)| owner.get(&(k.clone(), v.clone())).copied()).collect();
        if before.len() == 1 && new_series.contains(&id) {
            out.extend(before.iter().map(|first| (*first, id)));
            continue;
        }
        for (kind, value) in ids {
            owner.entry((kind, value)).or_insert(id);
        }
    }
    Ok(out)
}

/// Forgets why files could not be read, so they are read again; returns
/// them with their paths.
pub async fn forget_read_errors(pool: &PgPool, items: &[Uuid]) -> Result<Vec<(Uuid, String)>, DbError> {
    sqlx::query("DELETE FROM media_trickplay WHERE item_id = ANY($1) AND status = 'failed'").bind(items).execute(pool).await?;
    Ok(sqlx::query_as(
        "UPDATE media_items SET probe_error = NULL, probed_at = CASE WHEN probe_error IS NULL THEN probed_at END, picture_error = NULL, picture_error_at = NULL, decode_warnings = NULL \
         WHERE id = ANY($1) RETURNING id, file_path",
    )
    .bind(items)
    .fetch_all(pool)
    .await?)
}

/// Channels whose schedule or programme has the series or film, or something
/// that is not a programme item any more (another version by now).
pub async fn channels_playing(pool: &PgPool, target: Uuid, library_id: Uuid) -> Result<Vec<Uuid>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT channel_id FROM tv_slots WHERE source_id = $1 \
         UNION SELECT DISTINCT p.channel_id FROM tv_playout_items p JOIN media_items m ON m.id = p.media_item_id LEFT JOIN episodes e ON e.media_item_id = m.id \
           WHERE p.ends_at > now() AND m.library_id = $2 AND (m.id = $1 OR e.series_id = $1 OR m.item_type = 'version') \
         UNION SELECT DISTINCT channel_id FROM tv_playout_items WHERE ends_at > now() AND kind = 'content' AND media_item_id IS NULL",
    )
    .bind(target)
    .bind(library_id)
    .fetch_all(pool)
    .await?)
}

/// The item whose page is the series' page.
pub async fn series_card(pool: &PgPool, series: Uuid) -> Result<Option<Uuid>, DbError> {
    Ok(sqlx::query_scalar("SELECT representative_item_id FROM series WHERE id = $1").bind(series).fetch_optional(pool).await?.flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: u128, title: &str, year: Option<i32>, ids: serde_json::Value, folder: Option<&str>) -> Entry {
        Entry {
            id: Uuid::from_u128(n),
            title: title.into(),
            year,
            item_id: Some(Uuid::from_u128(n)),
            files: 1,
            path: None,
            provider_data: Some(ids),
            folders: folder.into_iter().map(str::to_owned).collect(),
            key_year: None,
            part: None,
            size: None,
            height: None,
            keys: vec![],
            name_ids: None,
        }
    }

    fn found(entries: &[Entry], kind: &'static str) -> Vec<(usize, &'static str, Vec<String>)> {
        duplicates(entries, kind, Uuid::nil(), &Exceptions::new())
            .into_iter()
            .map(|f| {
                let reasons = f.details["reasons"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_owned()).collect();
                (f.details["members"].as_array().unwrap().len(), f.confidence, reasons)
            })
            .collect()
    }

    #[test]
    fn spellings_ids_and_folders_make_certain_duplicates() {
        let none = || serde_json::json!({});
        let titles = [entry(1, "Na ratunek 112", None, none(), None), entry(2, "Na Ratunek 112", None, none(), None), entry(3, "Lost", None, none(), None)];
        assert_eq!(found(&titles, "duplicate_series"), [(2, "high", vec!["same_title".to_string()])]);
        let ids = [entry(1, "Dom z papieru", Some(2017), serde_json::json!({"tvdb_id": 5}), None), entry(2, "Money Heist", Some(2017), serde_json::json!({"tvdb_id": 5}), None)];
        assert_eq!(found(&ids, "duplicate_series"), [(2, "high", vec!["same_id".to_string()])]);
        let folder = [entry(1, "Pilot", None, none(), Some("/tv/Show")), entry(2, "Show", None, none(), Some("/tv/Show"))];
        assert_eq!(found(&folder, "duplicate_series"), [(2, "high", vec!["same_folder".to_string()])]);
    }

    #[test]
    fn remakes_and_other_ids_are_not_duplicates() {
        let none = || serde_json::json!({});
        assert!(found(&[entry(1, "The Thing", Some(1982), none(), None), entry(2, "The Thing", Some(2011), none(), None)], "duplicate_movie").is_empty());
        // The year is in the folder only; a provider took both for one.
        let galactica = [entry(1, "Galactica", Some(2004), none(), Some("/tv/Galactica (1978)")), entry(2, "Galactica (2004)", Some(2004), none(), Some("/tv/Galactica (2004)"))];
        assert!(found(&galactica, "duplicate_series").is_empty());
        assert!(found(&[entry(1, "Alfa", Some(2000), serde_json::json!({"tmdb_id": 1}), None), entry(2, "Alfa", Some(2000), serde_json::json!({"tmdb_id": 2}), None)], "duplicate_movie").is_empty());
        assert!(found(&[entry(1, "Toy Story 2", Some(1999), none(), None), entry(2, "Toy Story 3", Some(1999), none(), None)], "duplicate_movie").is_empty());
        let mut parts = [entry(1, "Film", Some(2000), none(), None), entry(2, "Film", Some(2000), none(), None)];
        (parts[0].part, parts[1].part) = (Some("1".into()), Some("2".into()));
        assert!(found(&parts, "duplicate_movie").is_empty(), "two discs of one film");
    }

    #[test]
    fn one_folder_or_one_name_with_two_matches_is_worth_a_look() {
        let ids = |id: i64, imdb: &str| serde_json::json!({"tmdb_id": id, "imdb_id": imdb});
        let (right, wrong) = (ids(88437, "tt12325168"), ids(319295, "tt1887233"));
        // One folder, one of the two series matched to something else.
        let folder = Some("/tv/Złomowisko PL (2015)");
        let one = found(&[entry(1, "Złomowisko PL", Some(1994), wrong.clone(), folder), entry(2, "złomowiskopl", Some(2015), right.clone(), folder)], "duplicate_series");
        assert_eq!(one, [(2, "medium", vec!["same_folder".to_string(), "same_title".to_string()])]);
        // The same name on two drives.
        let mut two = [entry(1, "Złomowisko PL", Some(1994), wrong.clone(), Some("/a/Złomowisko PL (2015)")), entry(2, "złomowiskopl", Some(2015), right.clone(), Some("/b/Złomowisko_PL (2015)"))];
        assert_eq!(found(&two, "duplicate_series"), [(2, "medium", vec!["same_title".to_string()])]);
        // Two ids in the names say that they are two.
        two[0].name_ids = Some(serde_json::json!({"tmdb_id": 1}));
        two[1].name_ids = Some(serde_json::json!({"tmdb_id": 2}));
        assert!(found(&two, "duplicate_series").is_empty());
        // One id in common, another one not: something is wrong with one.
        let half = [entry(1, "Alfa", None, ids(7, "tt0000001"), None), entry(2, "Beta", None, ids(7, "tt0000002"), None)];
        assert_eq!(found(&half, "duplicate_series"), [(2, "medium", vec!["same_id".to_string()])]);
    }

    #[test]
    fn a_missing_or_neighbouring_year_and_typos_are_only_likely() {
        let none = || serde_json::json!({});
        for kind in ["duplicate_movie", "duplicate_series"] {
            assert_eq!(found(&[entry(1, "Alfa", Some(2000), none(), None), entry(2, "Alfa", None, none(), None)], kind)[0].1, "medium");
        }
        assert_eq!(found(&[entry(1, "Alfa", Some(2000), none(), None), entry(2, "Alfa", Some(2001), none(), None)], "duplicate_movie")[0].1, "medium");
        let typo = [entry(1, "Chłopaki z baraków na wakacjach", Some(2009), none(), None), entry(2, "Chlopaki z barakow na wakacach", Some(2009), none(), None)];
        assert_eq!(found(&typo, "duplicate_movie"), [(2, "medium", vec!["similar_title".to_string()])]);
    }

    #[test]
    fn one_that_is_like_two_does_not_join_them() {
        let none = || serde_json::json!({});
        let entries = [entry(1, "Alfa", None, none(), None), entry(2, "Alfa", Some(2001), none(), None), entry(3, "Alfa", Some(2019), none(), None)];
        let got = found(&entries, "duplicate_movie");
        assert_eq!(got.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(), [(2, "medium")]);
        // A series left over with the episodes of two others.
        let mut mixed = [entry(1, "Seriale", None, none(), Some("/tv/A")), entry(2, "A", None, none(), Some("/tv/A")), entry(3, "B", None, none(), Some("/tv/B"))];
        mixed[0].folders.push("/tv/B".into());
        assert!(found(&mixed, "duplicate_series").iter().all(|g| g.1 == "medium"));
    }

    #[test]
    fn an_exception_holds_when_a_third_one_comes() {
        let none = || serde_json::json!({});
        let entries = [entry(1, "Alfa", None, none(), None), entry(2, "ALFA", None, none(), None), entry(3, "alfa", None, none(), None)];
        let except = Exceptions::from([pair(Uuid::from_u128(2), Uuid::from_u128(1))]);
        // 1 and 2 are still both like 3: the group is shown for that.
        assert_eq!(duplicates(&entries, "duplicate_series", Uuid::nil(), &except).len(), 1);
        assert!(duplicates(&entries[..2], "duplicate_series", Uuid::nil(), &except).is_empty());
    }

    #[test]
    fn reasons_are_codes() {
        for (raw, code) in [
            ("No such file or directory (os error 2)", "file_not_found"),
            ("/m/a.mkv: Permission denied", "permission_denied"),
            ("moov atom not found", "truncated"),
            ("Invalid data found when processing input", "damaged"),
            ("Something else", "unreadable"),
        ] {
            assert_eq!(reason_code(raw), code, "{raw}");
        }
    }

    #[test]
    fn every_kind_is_in_one_group() {
        let kinds: Vec<&str> = GROUPS.iter().flat_map(|(_, k)| k.iter().copied()).collect();
        assert_eq!(kinds.len(), kinds.iter().collect::<HashSet<_>>().len());
        assert_eq!(group_of("same_file"), "duplicates");
    }
}
