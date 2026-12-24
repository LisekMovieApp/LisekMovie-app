//! Faza 51: which series of a library a scanned one is.
//!
//! `lisek_library::identity` decides from names which files are one series;
//! here that series is found among those the library has, or created, in
//! one transaction under a lock per library, so two scans (or two tasks of
//! one) never found the same series twice. The order:
//!
//! 1. the series the files of that folder are in already (a series renamed,
//!    matched by hand or merged keeps its folder),
//! 2. an id in the folder's name (`id:tvdb:81189`),
//! 3. the key of the title, minding the year: "Battlestar Galactica (1978)"
//!    and "(2003)" are two series,
//! 4. a new series.
//!
//! Nothing here joins what is in the library. Where it has a series twice
//! already, new episodes go to one of the two, and the library-health check
//! reports the pair. The one thing that is put right is a series of an older
//! version that holds several productions ([`misplaced`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use lisek_library::naming::title::read_title;
use lisek_library::{ScanResult, ScannedEpisode, SeriesIdentity, compact_key};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::DbError;

/// The key of an id in a name (`id:tvdb:81189`).
pub fn id_key(kind: &str, id: &str) -> String {
    format!("id:{kind}:{id}")
}

/// One scan or merge of a library at a time touches its series' keys.
pub(crate) async fn lock_series(conn: &mut PgConnection, library_id: Uuid) -> Result<(), DbError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('lisek-series:' || $1::text, 0))").bind(library_id).execute(conn).await?;
    Ok(())
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct KeyRow {
    key: String,
    base: String,
    year: Option<i32>,
    series_id: Uuid,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct SeriesRow {
    id: Uuid,
    title: String,
    episode_count: i32,
}

/// A series the scan's episodes go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub id: Uuid,
    pub title: String,
    /// The year in the name of its folder.
    pub year: Option<i32>,
    pub created: bool,
}

/// What an identity is without a scan's grouping: the title alone.
pub(crate) fn identity_of(episode: &ScannedEpisode) -> Arc<SeriesIdentity> {
    if !episode.identity.key.is_empty() {
        return Arc::clone(&episode.identity);
    }
    let read = read_title(&episode.series_title);
    Arc::new(SeriesIdentity { key: compact_key(&read.title), title: episode.series_title.clone(), year: read.year, ids: read.ids, folder: None })
}

/// Gives a key to every series of the library that has none (series from
/// before Faza 51, or found by an older path). Of two series with one key the
/// one with more episodes gets it, then the older; the other has none, which
/// is how a new episode knows where to go.
pub(crate) async fn backfill_keys(conn: &mut PgConnection, library_id: Uuid) -> Result<(), DbError> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT s.id, s.title FROM series s WHERE s.library_id = $1 \
           AND NOT EXISTS (SELECT 1 FROM series_keys k WHERE k.series_id = s.id) \
         ORDER BY s.episode_count DESC, s.created_at, s.id",
    )
    .bind(library_id)
    .fetch_all(&mut *conn)
    .await?;
    for (id, title) in rows {
        let read = read_title(&title);
        let base = compact_key(if read.title.is_empty() { &title } else { &read.title });
        if base.is_empty() {
            continue;
        }
        add_key(conn, library_id, id, &base, &base, read.year).await?;
    }
    Ok(())
}

async fn add_key(conn: &mut PgConnection, library_id: Uuid, series_id: Uuid, key: &str, base: &str, year: Option<i32>) -> Result<bool, DbError> {
    let done = sqlx::query("INSERT INTO series_keys (library_id, key, base, year, series_id) VALUES ($1, left($2, 1000), left($3, 1000), $4, $5) ON CONFLICT DO NOTHING")
        .bind(library_id)
        .bind(key)
        .bind(base)
        .bind(year)
        .bind(series_id)
        .execute(conn)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// The library's series as [`resolve`] sees them, kept in step with what it
/// writes.
struct Known {
    series: HashMap<Uuid, SeriesRow>,
    keys: Vec<KeyRow>,
}

impl Known {
    async fn load(conn: &mut PgConnection, library_id: Uuid) -> Result<Known, DbError> {
        let series: Vec<SeriesRow> =
            sqlx::query_as("SELECT id, title, episode_count FROM series WHERE library_id = $1").bind(library_id).fetch_all(&mut *conn).await?;
        let keys = sqlx::query_as("SELECT key, base, year, series_id FROM series_keys WHERE library_id = $1 ORDER BY merged, created_at, key")
            .bind(library_id)
            .fetch_all(&mut *conn)
            .await?;
        Ok(Known { series: series.into_iter().map(|s| (s.id, s)).collect(), keys })
    }

    /// Whether the series is known under another id of a kind in `ids`.
    fn other_ids(&self, series: Uuid, identity: &SeriesIdentity) -> bool {
        identity.ids.iter().any(|(kind, id)| {
            let (prefix, own) = (format!("id:{kind}:"), id_key(kind, id));
            let mut of_kind = self.keys.iter().filter(|k| k.series_id == series && k.key.starts_with(&prefix)).peekable();
            of_kind.peek().is_some() && !of_kind.any(|k| k.key == own)
        })
    }

    fn by_id(&self, identity: &SeriesIdentity) -> Option<Uuid> {
        identity.ids.iter().find_map(|(kind, id)| {
            let key = id_key(kind, id);
            self.keys.iter().find(|k| k.key == key).map(|k| k.series_id)
        })
    }

    fn by_title(&self, identity: &SeriesIdentity) -> Option<Uuid> {
        let same: Vec<&KeyRow> = self.keys.iter().filter(|k| k.base == identity.key && !k.key.starts_with("id:") && !self.other_ids(k.series_id, identity)).collect();
        let found = match identity.year {
            Some(year) => same.iter().find(|k| k.year == Some(year)).or_else(|| same.iter().find(|k| k.year.is_none())),
            None => same.iter().find(|k| k.key == k.base).or_else(|| same.first()),
        };
        found.map(|k| k.series_id)
    }

    fn year(&self, series: Uuid) -> Option<i32> {
        self.keys.iter().filter(|k| k.series_id == series).find_map(|k| k.year)
    }

    /// A title no other series of the library has.
    fn free_title(&self, identity: &SeriesIdentity) -> String {
        let taken: HashSet<&str> = self.series.values().map(|s| s.title.as_str()).collect();
        let mut title = identity.title.clone();
        if taken.contains(title.as_str())
            && let Some(year) = identity.year
        {
            title = format!("{} ({year})", identity.title);
        }
        let mut n = 2;
        while taken.contains(title.as_str()) {
            title = format!("{} ({n})", identity.title);
            n += 1;
        }
        title
    }
}

/// The items of a folder by the series they are in already.
type Votes = HashMap<Uuid, Vec<Uuid>>;

/// Which folders leave the series their files are in, `(folder, series)`:
/// older versions read some names so that several productions became one.
///
/// - `Series/Show A/S01E01.mkv` and `Series/Show B/S01E01.mkv` were one series
///   called "Series", after the folder everything is in.
/// - "Battlestar Galactica (1978)" and "(2003)" were one where only the
///   folders have the years.
///
/// Anything an administrator did (an edit, a match by hand, a merge) says
/// that the files belong together: such a series is left as it is.
async fn misplaced(conn: &mut PgConnection, known: &Known, identities: &[Arc<SeriesIdentity>], votes: &[Votes]) -> Result<HashSet<(usize, Uuid)>, DbError> {
    let mut of: HashMap<Uuid, Vec<usize>> = HashMap::new();
    for (index, votes) in votes.iter().enumerate() {
        if identities[index].folder.is_some() {
            for series in votes.keys() {
                of.entry(*series).or_default().push(index);
            }
        }
    }
    let mut out = HashSet::new();
    for (series, folders) in of {
        let Some(row) = known.series.get(&series) else { continue };
        let read = read_title(&row.title);
        let title = compact_key(if read.title.is_empty() { &row.title } else { &read.title });
        let keeps_series_in = |identity: &SeriesIdentity| {
            identity.key != title
                && identity.folder.as_ref().is_some_and(|f| f.ancestors().skip(1).filter_map(|a| a.file_name()).any(|name| compact_key(&name.to_string_lossy()) == title))
        };
        let mut leaving: Vec<usize> = folders.iter().copied().filter(|i| keeps_series_in(&identities[*i])).collect();
        // One title, several years: the year the series is known by stays,
        // else the folder with the most files.
        let mut dated: Vec<usize> = folders.iter().copied().filter(|i| identities[*i].key == title && identities[*i].year.is_some()).collect();
        dated.sort_by_key(|i| (identities[*i].year != known.year(series), std::cmp::Reverse(votes[*i][&series].len()), *i));
        if let Some(first) = dated.first() {
            leaving.extend(dated.iter().filter(|i| identities[**i].year != identities[*first].year));
        }
        if leaving.is_empty() {
            continue;
        }
        let by_hand: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM series_keys WHERE series_id = $1 AND merged) \
                 OR EXISTS (SELECT 1 FROM seasons WHERE series_id = $1 AND cardinality(locked_fields) > 0) \
                 OR EXISTS (SELECT 1 FROM episodes e JOIN media_items m ON m.id = e.media_item_id \
                            WHERE e.series_id = $1 AND (m.metadata_locked OR cardinality(m.locked_fields) > 0))",
        )
        .bind(series)
        .fetch_one(&mut *conn)
        .await?;
        if !by_hand {
            out.extend(leaving.into_iter().map(|i| (i, series)));
        }
    }
    Ok(out)
}

/// Finds or creates the series of every identity; `votes[i]`: the series
/// the files of `identities[i]` are in already, with those files.
async fn resolve(
    conn: &mut PgConnection,
    library_id: Uuid,
    identities: &[Arc<SeriesIdentity>],
    votes: &[Votes],
) -> Result<Vec<Resolved>, DbError> {
    lock_series(conn, library_id).await?;
    // Series a scan created and never filled (the server stopped in between).
    sqlx::query("DELETE FROM series s WHERE s.library_id = $1 AND s.created_at < now() - interval '1 hour' AND NOT EXISTS (SELECT 1 FROM episodes e WHERE e.series_id = s.id)")
        .bind(library_id)
        .execute(&mut *conn)
        .await?;
    backfill_keys(conn, library_id).await?;
    let mut known = Known::load(conn, library_id).await?;
    let misplaced = misplaced(conn, &known, identities, votes).await?;
    let leaves = |index: usize| votes[index].keys().any(|series| misplaced.contains(&(index, *series)));

    // The ones that say most first: a folder with a year or an id settles
    // which series a folder without one can mean. Those that leave a series
    // come after the one that keeps it.
    let mut order: Vec<usize> = (0..identities.len()).collect();
    order.sort_by_key(|i| (leaves(*i), identities[*i].ids.is_empty(), identities[*i].year.is_none(), *i));
    let mut out: Vec<Option<Resolved>> = vec![None; identities.len()];
    for index in order {
        let identity = &identities[index];
        let own_key = |id: &Uuid| known.keys.iter().any(|k| k.series_id == *id && (k.base == identity.key));
        let from_folder = identity.folder.as_ref().and_then(|_| {
            votes[index]
                .iter()
                .filter(|(id, _)| !misplaced.contains(&(index, **id)))
                .filter_map(|(id, files)| known.series.get(id).map(|s| (own_key(id), files.len(), s.episode_count, std::cmp::Reverse(*id), *id)))
                .max()
                .map(|best| best.4)
        });
        let found = from_folder
            .or_else(|| known.by_id(identity))
            .or_else(|| known.by_title(identity))
            .filter(|id| known.series.contains_key(id) && !misplaced.contains(&(index, *id)));
        let resolved = match found {
            Some(id) => Resolved { id, title: known.series[&id].title.clone(), year: known.year(id).or(identity.year), created: false },
            None => {
                let title = known.free_title(identity);
                let id: Option<Uuid> =
                    sqlx::query_scalar("INSERT INTO series (library_id, title) VALUES ($1, $2) ON CONFLICT (library_id, title) DO NOTHING RETURNING id")
                        .bind(library_id)
                        .bind(&title)
                        .fetch_optional(&mut *conn)
                        .await?;
                let (id, created) = match id {
                    Some(id) => (id, true),
                    None => (
                        sqlx::query_scalar("SELECT id FROM series WHERE library_id = $1 AND title = $2")
                            .bind(library_id)
                            .bind(&title)
                            .fetch_one(&mut *conn)
                            .await?,
                        false,
                    ),
                };
                known.series.insert(id, SeriesRow { id, title: title.clone(), episode_count: 0 });
                Resolved { id, title, year: identity.year, created }
            }
        };
        remember(conn, library_id, &mut known, identity, resolved.id).await?;
        for (series, items) in votes[index].iter().filter(|(series, _)| misplaced.contains(&(index, **series))) {
            // The episodes go with their folder; what people have on them is
            // theirs and goes along.
            sqlx::query("DELETE FROM series_keys k WHERE k.series_id = $1 AND NOT EXISTS (SELECT 1 FROM episodes e WHERE e.series_id = $1 AND NOT (e.media_item_id = ANY($2)))")
                .bind(series)
                .bind(items)
                .execute(&mut *conn)
                .await?;
            sqlx::query("UPDATE media_items SET title = $2, updated_at = now() WHERE id = ANY($1)").bind(items).bind(&resolved.title).execute(&mut *conn).await?;
            tracing::info!(
                %library_id, from = %known.series.get(series).map(|s| s.title.as_str()).unwrap_or_default(), to = %resolved.title, files = items.len(),
                "a folder's episodes were in another production's series; moved to its own"
            );
        }
        out[index] = Some(resolved);
    }
    Ok(out.into_iter().flatten().collect())
}

/// Notes the identity's key and ids as the series' own.
async fn remember(conn: &mut PgConnection, library_id: Uuid, known: &mut Known, identity: &SeriesIdentity, series: Uuid) -> Result<(), DbError> {
    if !identity.key.is_empty() {
        let own = known.keys.iter_mut().find(|k| k.series_id == series && k.base == identity.key && !k.key.starts_with("id:"));
        match own {
            Some(row) => {
                if row.year.is_none() && identity.year.is_some() {
                    row.year = identity.year;
                    sqlx::query("UPDATE series_keys SET year = $3 WHERE library_id = $1 AND key = $2 AND year IS NULL")
                        .bind(library_id)
                        .bind(&row.key)
                        .bind(identity.year)
                        .execute(&mut *conn)
                        .await?;
                }
            }
            None => {
                let taken = |known: &Known, key: &str| known.keys.iter().any(|k| k.key == key);
                let mut key = identity.key.clone();
                // Another series has the plain title: the year tells them
                // apart, or an id.
                if taken(known, &key) {
                    key = match (identity.year, identity.ids.iter().next()) {
                        (Some(year), _) if !taken(known, &format!("{}#{year}", identity.key)) => format!("{}#{year}", identity.key),
                        (_, Some((kind, id))) => format!("{}#{kind}-{id}", identity.key),
                        // The library has this series twice already: the key
                        // stays with the one that has it.
                        _ => String::new(),
                    };
                }
                if !key.is_empty() && add_key(conn, library_id, series, &key, &identity.key, identity.year).await? {
                    known.keys.push(KeyRow { key, base: identity.key.clone(), year: identity.year, series_id: series });
                }
            }
        }
    }
    for (kind, id) in &identity.ids {
        let key = id_key(kind, id);
        if !known.keys.iter().any(|k| k.key == key) && add_key(conn, library_id, series, &key, &key, None).await? {
            known.keys.push(KeyRow { base: key.clone(), key, year: None, series_id: series });
        }
    }
    Ok(())
}

/// The series of every episode in `results`: `result[i]` for `results[i]`.
/// Creates the ones the library does not have.
pub async fn resolve_scan(pool: &PgPool, library_id: Uuid, results: &[ScanResult]) -> Result<Vec<Option<Resolved>>, DbError> {
    // One entry per identity: the folder, or (among mixed files) the title.
    let mut identities: Vec<Arc<SeriesIdentity>> = Vec::new();
    let mut index: BTreeMap<(String, Option<i32>, Option<std::path::PathBuf>), usize> = BTreeMap::new();
    let mut of: Vec<Option<usize>> = Vec::with_capacity(results.len());
    let mut paths: HashMap<String, usize> = HashMap::new();
    for result in results {
        let ScanResult::Episode(episode) = result else {
            of.push(None);
            continue;
        };
        let identity = identity_of(episode);
        let at = *index.entry((identity.key.clone(), identity.year, identity.folder.clone())).or_insert_with(|| {
            identities.push(Arc::clone(&identity));
            identities.len() - 1
        });
        if identity.folder.is_some() {
            paths.insert(episode.file_path.to_string_lossy().into_owned(), at);
        }
        of.push(Some(at));
    }
    if identities.is_empty() {
        return Ok(of.iter().map(|_| None).collect());
    }

    let mut votes: Vec<Votes> = vec![HashMap::new(); identities.len()];
    let folders: HashMap<String, usize> =
        identities.iter().enumerate().filter_map(|(i, id)| id.folder.as_ref().map(|f| (f.to_string_lossy().into_owned(), i))).collect();
    if !folders.is_empty() {
        let rows: Vec<(Uuid, String, Option<String>, Uuid)> = sqlx::query_as(
            "SELECT m.id, m.file_path, m.series_folder, e.series_id FROM media_items m JOIN episodes e ON e.media_item_id = m.id WHERE m.library_id = $1",
        )
        .bind(library_id)
        .fetch_all(pool)
        .await?;
        for (item, path, folder, series) in rows {
            // A folder whose old episodes are gone (all replaced) is still
            // that series' folder.
            if let Some(at) = paths.get(&path).or_else(|| folder.as_ref().and_then(|f| folders.get(f))) {
                votes[*at].entry(series).or_default().push(item);
            }
        }
    }

    let mut tx = pool.begin().await?;
    let resolved = resolve(&mut tx, library_id, &identities, &votes).await?;
    tx.commit().await?;
    Ok(of.into_iter().map(|at| at.and_then(|i| resolved.get(i).cloned())).collect())
}

/// Files whose name is spelled another way than the library knows it: a
/// share mounted from macOS decomposes accents, a folder's letter case was
/// changed. The rows follow, instead of the file coming in a second time.
/// `paths`: every file of this scan. Returns how many moved.
pub async fn follow_spelling(pool: &PgPool, library_id: Uuid, paths: &HashSet<String>) -> Result<u64, DbError> {
    let spelled = |path: &str| -> String {
        let mut out = String::with_capacity(path.len());
        for c in lisek_library::naming::key::nfc(path).chars().flat_map(char::to_lowercase) {
            let c = if c == '\\' { '/' } else { c };
            if !(c == '/' && out.ends_with('/')) {
                out.push(c);
            }
        }
        out
    };
    let rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, file_path FROM media_items WHERE library_id = $1").bind(library_id).fetch_all(pool).await?;
    let known: HashSet<&str> = rows.iter().map(|r| r.1.as_str()).collect();
    let fresh: HashMap<String, &String> = paths.iter().filter(|p| !known.contains(p.as_str())).map(|p| (spelled(p), p)).collect();
    if fresh.is_empty() {
        return Ok(0);
    }
    let (mut ids, mut to) = (Vec::new(), Vec::new());
    let mut used = HashSet::new();
    for (id, path) in &rows {
        if !paths.contains(path)
            && let Some(now) = fresh.get(&spelled(path))
            && used.insert(*now)
        {
            ids.push(*id);
            to.push((*now).clone());
        }
    }
    if ids.is_empty() {
        return Ok(0);
    }
    let done = sqlx::query("UPDATE media_items m SET file_path = t.path FROM unnest($1::uuid[], $2::text[]) AS t(id, path) WHERE m.id = t.id")
        .bind(&ids)
        .bind(&to)
        .execute(pool)
        .await?;
    Ok(done.rows_affected())
}
