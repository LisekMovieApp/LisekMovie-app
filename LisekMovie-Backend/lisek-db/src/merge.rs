//! Faza 51: joining what is in a library twice: series with series, films
//! with films, files of one episode. Only ever asked for by an
//! administrator, after a preview, in one transaction.
//!
//! Nothing people have is lost: watched, position, favourites (Moja lista),
//! collections, playlists, TV schedules, statistics, game answers, edits and
//! locks go over to what stays. No file is touched on disk. Two files of
//! one episode or film either both stay, the second as another version of the
//! first (`item_type = 'version'`), or the second leaves Lisek and its path is
//! excluded from scans.
//!
//! The merged series leaves its keys (`series_keys.merged`), so the next scan
//! of its folder finds the series it became part of, not itself again.

use std::collections::{BTreeMap, HashMap, HashSet};

use lisek_library::compact_key;
use lisek_library::naming::title::read_title;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::DbError;
use crate::editor::{EPISODE_LEVEL_FIELDS, SERIES_LEVEL_FIELDS};
use crate::series_identity::lock_series;

/// More would make one transaction (and one preview) too big to judge.
pub const MAX_SOURCES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MergeKind {
    /// Ids of series.
    Series,
    /// Ids of films.
    Movie,
    /// Ids of files of one episode.
    Episode,
}

impl MergeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeKind::Series => "series",
            MergeKind::Movie => "movie",
            MergeKind::Episode => "episode",
        }
    }
}

/// What becomes of the second file of the same film or episode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecondFile {
    /// Stays, as another version of the first.
    #[default]
    Version,
    /// Leaves Lisek (not the disk) and is not scanned again.
    Exclude,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[schema(as = LibraryMergeRequest)]
pub struct MergeRequest {
    pub kind: MergeKind,
    /// The one that stays; `None`: the one the preview suggests.
    #[serde(default)]
    pub target: Option<Uuid>,
    /// All of them (the target may be among them).
    pub ids: Vec<Uuid>,
    #[serde(default)]
    pub second_file: SecondFile,
    /// Of two files of one episode these win; otherwise the better picture.
    #[serde(default)]
    pub keep_files: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MergeMember {
    /// The series (`kind` series), else the item.
    pub id: Uuid,
    /// The item whose page and poster show it.
    pub item_id: Option<Uuid>,
    pub title: String,
    pub year: Option<i32>,
    pub episodes: i64,
    pub files: i64,
    pub seasons: Vec<i32>,
    /// Edited or locked by an administrator.
    pub edited: bool,
    pub added_at: chrono::DateTime<chrono::Utc>,
    /// The folder, or the file.
    pub path: Option<String>,
    pub height: Option<i32>,
    pub size: Option<i64>,
    pub ids: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct MergeFile {
    pub item_id: Uuid,
    /// Whose it is now (series or item).
    pub owner: Uuid,
    pub path: String,
    pub size: Option<i64>,
    pub height: Option<i32>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<i32>,
    pub duration_seconds: Option<f64>,
}

/// One film or episode both have.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MergeConflict {
    pub season: Option<i32>,
    pub episode: Option<i32>,
    /// The file that stays the main one.
    pub keep: Uuid,
    pub files: Vec<MergeFile>,
}

/// What people have on the ones that go.
#[derive(Debug, Clone, Default, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct MergeUserData {
    pub users: i64,
    pub watched: i64,
    pub in_progress: i64,
    pub my_list: i64,
    pub collections: i64,
    pub playlists: i64,
    pub tv_slots: i64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MergePreview {
    pub kind: MergeKind,
    pub library_id: Uuid,
    pub target: Uuid,
    /// Why this one is suggested: `edited`, `episodes`, `oldest`, `chosen`.
    pub target_reason: String,
    pub members: Vec<MergeMember>,
    /// Episodes and files that go over to the target.
    pub moved_episodes: i64,
    pub moved_files: i64,
    pub conflicts: Vec<MergeConflict>,
    pub conflict_count: i64,
    pub user_data: MergeUserData,
    /// Films and files of one episode can be taken apart again; two series
    /// cannot.
    pub reversible: bool,
    /// Changes when anything the preview shows does.
    pub plan_id: String,
}

/// What a merge did, for the caller's clean-up.
#[derive(Debug, Clone, Default)]
pub struct Merged {
    pub log_id: Uuid,
    pub library_id: Uuid,
    pub target: Uuid,
    pub target_title: String,
    pub source_titles: Vec<String>,
    pub moved_episodes: usize,
    pub versions: usize,
    /// Rows that are gone (their caches can go).
    pub gone: Vec<Uuid>,
    /// Pictures an administrator chose, to copy from one item to another.
    pub artwork: Vec<(Uuid, Uuid)>,
    /// `(from series, to series, season)`: season posters to move.
    pub season_posters: Vec<(Uuid, Uuid, i32)>,
}

#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    /// Fewer than two, or more than [`MAX_SOURCES`].
    #[error("wrong number of items")]
    Count,
    /// One of them is gone, or was merged meanwhile.
    #[error("not found")]
    NotFound,
    /// Not of one library, or (files) not of one episode.
    #[error("the items do not belong together")]
    Mixed,
    #[error("the target is not one of the items")]
    Target,
    /// The library changed since the preview.
    #[error("the preview is out of date")]
    Stale,
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<sqlx::Error> for MergeError {
    fn from(err: sqlx::Error) -> Self {
        MergeError::Db(err.into())
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct FileRow {
    item_id: Uuid,
    owner: Uuid,
    path: String,
    size: Option<i64>,
    height: Option<i32>,
    codec: Option<String>,
    bitrate_kbps: Option<i32>,
    duration_seconds: Option<f64>,
    season: Option<i32>,
    episode: Option<i32>,
    end_episode: Option<i32>,
}

impl FileRow {
    fn shown(&self) -> MergeFile {
        MergeFile {
            item_id: self.item_id,
            owner: self.owner,
            path: self.path.clone(),
            size: self.size,
            height: self.height,
            codec: self.codec.clone(),
            bitrate_kbps: self.bitrate_kbps,
            duration_seconds: self.duration_seconds,
        }
    }
}

const FILES: &str = "SELECT m.id AS item_id, OWNER AS owner, m.file_path AS path, m.file_size AS size, v.height, v.codec, m.bitrate_kbps, m.duration_seconds, \
        m.season_number AS season, m.episode_number AS episode, m.end_episode_number AS end_episode \
     FROM media_items m LEFT JOIN episodes e ON e.media_item_id = m.id \
     LEFT JOIN LATERAL (SELECT s.height, s.codec FROM media_streams s WHERE s.media_item_id = m.id AND s.stream_type = 'video' ORDER BY s.stream_index LIMIT 1) v ON true";

/// Whether an administrator edited the item.
const EDITED: &str = "(m.metadata_locked OR cardinality(m.locked_fields) > 0)";

#[derive(sqlx::FromRow)]
struct MemberRow {
    id: Uuid,
    library_id: Uuid,
    item_id: Option<Uuid>,
    title: String,
    year: Option<i32>,
    episodes: i64,
    seasons: Vec<i32>,
    edited: bool,
    added_at: chrono::DateTime<chrono::Utc>,
    path: Option<String>,
    provider_data: Option<serde_json::Value>,
}

/// What a merge would do. Reads only.
pub async fn preview(pool: &PgPool, request: &MergeRequest) -> Result<MergePreview, MergeError> {
    let mut conn = pool.acquire().await.map_err(DbError::from)?;
    plan(&mut conn, request).await
}

async fn plan(conn: &mut PgConnection, request: &MergeRequest) -> Result<MergePreview, MergeError> {
    let mut ids = request.ids.clone();
    ids.extend(request.target);
    ids.sort_unstable();
    ids.dedup();
    if ids.len() < 2 || ids.len() > MAX_SOURCES {
        return Err(MergeError::Count);
    }
    let sql = match request.kind {
        MergeKind::Series => format!(
            "SELECT s.id, s.library_id, s.representative_item_id AS item_id, s.title, \
                    (SELECT CASE WHEN jsonb_typeof(r.metadata->'provider_data'->'year') = 'number' THEN (r.metadata->'provider_data'->>'year')::numeric::int END \
                     FROM media_items r WHERE r.id = s.representative_item_id) AS year, \
                    s.episode_count::bigint AS episodes, \
                    coalesce((SELECT array_agg(DISTINCT e.season_number ORDER BY e.season_number) FROM episodes e WHERE e.series_id = s.id), '{{}}') AS seasons, \
                    EXISTS (SELECT 1 FROM episodes e JOIN media_items m ON m.id = e.media_item_id WHERE e.series_id = s.id AND {EDITED}) \
                      OR EXISTS (SELECT 1 FROM seasons z WHERE z.series_id = s.id AND cardinality(z.locked_fields) > 0) AS edited, \
                    s.created_at AS added_at, \
                    (SELECT coalesce(m.series_folder, regexp_replace(m.file_path, '[/\\\\][^/\\\\]*$', '')) FROM episodes e JOIN media_items m ON m.id = e.media_item_id \
                     WHERE e.series_id = s.id ORDER BY m.file_path LIMIT 1) AS path, \
                    (SELECT r.metadata->'provider_data' FROM media_items r WHERE r.id = s.representative_item_id) AS provider_data \
             FROM series s WHERE s.id = ANY($1)"
        ),
        MergeKind::Movie | MergeKind::Episode => format!(
            "SELECT m.id, m.library_id, m.id AS item_id, m.title, m.year, 1::bigint AS episodes, \
                    CASE WHEN m.season_number IS NULL THEN '{{}}'::int[] ELSE ARRAY[m.season_number] END AS seasons, \
                    {EDITED} AS edited, m.created_at AS added_at, m.file_path AS path, m.metadata->'provider_data' AS provider_data \
             FROM media_items m WHERE m.id = ANY($1) AND m.item_type = '{}'",
            if request.kind == MergeKind::Movie { "movie" } else { "episode" }
        ),
    };
    let rows: Vec<MemberRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(&ids).fetch_all(&mut *conn).await?;
    if rows.len() != ids.len() {
        return Err(MergeError::NotFound);
    }
    let library_id = rows[0].library_id;
    if rows.iter().any(|r| r.library_id != library_id) {
        return Err(MergeError::Mixed);
    }
    let owner = if request.kind == MergeKind::Series { "e.series_id" } else { "m.id" };
    let filter = if request.kind == MergeKind::Series { "e.series_id = ANY($1)" } else { "m.id = ANY($1)" };
    let files: Vec<FileRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{} WHERE {filter} ORDER BY m.season_number, m.episode_number, m.file_path", FILES.replace("OWNER", owner))))
        .bind(&ids)
        .fetch_all(&mut *conn)
        .await?;
    if request.kind == MergeKind::Episode {
        let same: HashSet<(Option<i32>, Option<i32>)> = files.iter().map(|f| (f.season, f.episode)).collect();
        let series: Vec<Uuid> = sqlx::query_scalar("SELECT DISTINCT series_id FROM episodes WHERE media_item_id = ANY($1)").bind(&ids).fetch_all(&mut *conn).await?;
        if same.len() != 1 || series.len() != 1 {
            return Err(MergeError::Mixed);
        }
    }

    // Which one stays: what a person worked on, then the fuller, the older.
    let best = |f: &&FileRow| (f.height.unwrap_or(0), f.bitrate_kbps.unwrap_or(0), f.size.unwrap_or(0));
    let mut order: Vec<&MemberRow> = rows.iter().collect();
    let quality: HashMap<Uuid, (i32, i32, i64)> = files.iter().map(|f| (f.owner, best(&f))).collect();
    order.sort_by_key(|r| {
        let quality = if request.kind == MergeKind::Series { Default::default() } else { quality.get(&r.id).copied().unwrap_or_default() };
        (std::cmp::Reverse((r.edited, r.episodes, quality)), r.added_at, r.id)
    });
    let (target, reason) = match request.target {
        Some(id) if rows.iter().any(|r| r.id == id) => (id, "chosen"),
        Some(_) => return Err(MergeError::Target),
        None => {
            let (first, second) = (order[0], order[1]);
            let reason = if first.edited && !second.edited {
                "edited"
            } else if first.episodes > second.episodes {
                "episodes"
            } else if request.kind != MergeKind::Series && quality.get(&first.id) > quality.get(&second.id) {
                "quality"
            } else {
                "oldest"
            };
            (first.id, reason)
        }
    };

    let mut places: BTreeMap<(Option<i32>, Option<i32>), Vec<&FileRow>> = BTreeMap::new();
    for file in &files {
        let place = if request.kind == MergeKind::Series { (file.season, file.episode) } else { (None, None) };
        places.entry(place).or_default().push(file);
    }
    let mut conflicts = Vec::new();
    for ((season, episode), group) in places {
        // Two files the target has itself of one episode are its own affair.
        let owners: HashSet<Uuid> = group.iter().map(|f| f.owner).collect();
        if group.len() < 2 || owners.len() < 2 {
            continue;
        }
        let chosen = group.iter().find(|f| request.keep_files.contains(&f.item_id));
        let keep = match (request.kind, chosen) {
            (_, Some(file)) => file.item_id,
            // Of films and files the target is what the administrator chose.
            (MergeKind::Movie | MergeKind::Episode, None) => target,
            (MergeKind::Series, None) => {
                group.iter().max_by_key(|f| (best(f), f.owner == target, std::cmp::Reverse(f.item_id))).map(|f| f.item_id).unwrap_or(target)
            }
        };
        conflicts.push(MergeConflict { season, episode, keep, files: group.into_iter().map(FileRow::shown).collect() });
    }

    let sources: Vec<Uuid> = ids.iter().copied().filter(|id| *id != target).collect();
    let user_data: MergeUserData = {
        let items = if request.kind == MergeKind::Series {
            "SELECT e.media_item_id FROM episodes e WHERE e.series_id = ANY($1)"
        } else {
            "SELECT unnest($1::uuid[])"
        };
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "WITH items AS ({items}) SELECT \
               (SELECT count(DISTINCT u.user_id) FROM user_media_state u WHERE u.item_id IN (SELECT * FROM items)) AS users, \
               (SELECT count(*) FROM user_media_state u WHERE u.item_id IN (SELECT * FROM items) AND u.watched) AS watched, \
               (SELECT count(*) FROM user_media_state u WHERE u.item_id IN (SELECT * FROM items) AND u.position_seconds > 0) AS in_progress, \
               (SELECT count(*) FROM user_media_state u WHERE u.item_id IN (SELECT * FROM items) AND u.favorite) AS my_list, \
               (SELECT count(DISTINCT c.collection_id) FROM collection_items c WHERE c.media_item_id IN (SELECT * FROM items)) AS collections, \
               (SELECT count(DISTINCT p.playlist_id) FROM video_playlist_items p WHERE p.media_item_id IN (SELECT * FROM items)) AS playlists, \
               (SELECT count(*) FROM tv_slots t WHERE t.source_id = ANY($1) AND t.source_kind IN ('series', 'movie')) AS tv_slots"
        )))
        .bind(&sources)
        .fetch_one(&mut *conn)
        .await?
    };

    let members: Vec<MergeMember> = order
        .iter()
        .map(|r| {
            let own = files.iter().filter(|f| f.owner == r.id);
            MergeMember {
                id: r.id,
                item_id: r.item_id,
                title: r.title.clone(),
                year: r.year,
                episodes: r.episodes,
                files: own.clone().count() as i64,
                seasons: r.seasons.clone(),
                edited: r.edited,
                added_at: r.added_at,
                path: r.path.clone(),
                height: own.clone().filter_map(|f| f.height).max(),
                size: own.filter_map(|f| f.size).reduce(|a, b| a + b),
                ids: r.provider_data.as_ref().map(crate::identity::ids_of).unwrap_or_default(),
            }
        })
        .collect();
    let moved_files = files.iter().filter(|f| f.owner != target).count() as i64;
    let moved_episodes = moved_files - conflicts.iter().map(|c| c.files.iter().filter(|f| f.owner != target).count() as i64).sum::<i64>();
    let plan_id = plan_id(request, target, &files, &conflicts);
    Ok(MergePreview {
        kind: request.kind,
        library_id,
        target,
        target_reason: reason.to_owned(),
        members,
        moved_episodes,
        moved_files,
        conflict_count: conflicts.len() as i64,
        conflicts,
        user_data,
        reversible: request.kind != MergeKind::Series,
        plan_id,
    })
}

/// A hash of everything that decides what happens (FNV-1a: stable, and
/// nobody gains by forging it).
fn plan_id(request: &MergeRequest, target: Uuid, files: &[FileRow], conflicts: &[MergeConflict]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |text: &str| {
        for byte in text.bytes().chain([0]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(request.kind.as_str());
    eat(if request.second_file == SecondFile::Version { "v" } else { "x" });
    eat(&target.to_string());
    for file in files {
        eat(&format!("{}|{}|{:?}|{:?}|{:?}|{}", file.owner, file.item_id, file.season, file.episode, file.end_episode, file.path));
    }
    for conflict in conflicts {
        eat(&conflict.keep.to_string());
    }
    format!("{hash:016x}")
}

pub struct Actor<'a> {
    pub id: Option<Uuid>,
    pub name: &'a str,
}

/// Carries out a merge exactly as previewed: another `plan_id` means
/// something changed since, and nothing is done. Merging what is merged
/// already is [`MergeError::NotFound`].
pub async fn merge(pool: &PgPool, request: &MergeRequest, plan_id: Option<&str>, backup: Option<&str>, actor: &Actor<'_>) -> Result<Merged, MergeError> {
    let mut tx = pool.begin().await?;
    let library_id: Option<Uuid> = sqlx::query_scalar(match request.kind {
        MergeKind::Series => "SELECT library_id FROM series WHERE id = ANY($1) LIMIT 1",
        _ => "SELECT library_id FROM media_items WHERE id = ANY($1) LIMIT 1",
    })
    .bind(&request.ids)
    .fetch_optional(&mut *tx)
    .await?;
    let library_id = library_id.ok_or(MergeError::NotFound)?;
    // Same lock as the scans' and the editor's renaming.
    lock_series(&mut tx, library_id).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(710030)").execute(&mut *tx).await?;
    let plan = plan(&mut tx, request).await?;
    if plan_id.is_some_and(|seen| seen != plan.plan_id) {
        return Err(MergeError::Stale);
    }
    let sources: Vec<&MergeMember> = plan.members.iter().filter(|m| m.id != plan.target).collect();
    let target_title = plan.members.iter().find(|m| m.id == plan.target).map(|m| m.title.clone()).unwrap_or_default();
    let mut done = Merged {
        library_id,
        target: plan.target,
        target_title: target_title.clone(),
        source_titles: sources.iter().map(|m| m.title.clone()).collect(),
        ..Merged::default()
    };

    if request.kind == MergeKind::Series {
        // The series' own metadata first: what moves over gets it.
        let profile = series_profile(&mut tx, plan.target, &sources.iter().map(|m| m.id).collect::<Vec<_>>()).await?;
        // Read now, written when the episodes are there: a season without
        // episodes does not exist for long.
        let seasons: Vec<SeasonRow> = sqlx::query_as(
            "SELECT series_id, season_number, name, overview, poster_url, air_year, locked_fields, poster_override_at FROM seasons WHERE series_id = ANY($1) ORDER BY season_number",
        )
        .bind(sources.iter().map(|m| m.id).collect::<Vec<_>>())
        .fetch_all(&mut *tx)
        .await?;
        for conflict in &plan.conflicts {
            settle_files(&mut tx, conflict.keep, conflict.files.iter().map(|f| f.item_id), request.second_file, actor, &mut done).await?;
        }
        for source in &sources {
            // Moving the last episode takes the source's row along
            // (`lisek_refresh_series`); what points at it goes first.
            sqlx::query("UPDATE series_keys SET series_id = $2, merged = true WHERE series_id = $1").bind(source.id).bind(plan.target).execute(&mut *tx).await?;
            alias(&mut tx, library_id, &source.title, plan.target).await?;
            sqlx::query("UPDATE tv_slots SET source_id = $2 WHERE source_kind = 'series' AND source_id = $1").bind(source.id).bind(plan.target).execute(&mut *tx).await?;
            sqlx::query("UPDATE stats_daily_items SET group_id = $2 WHERE group_id = $1").bind(source.id).bind(plan.target).execute(&mut *tx).await?;
            sqlx::query("UPDATE game_guesses SET series_id = $2 WHERE series_id = $1").bind(source.id).bind(plan.target).execute(&mut *tx).await?;
            sqlx::query("UPDATE media_removed SET series_id = $2, series_title = $3 WHERE series_id = $1")
                .bind(source.id)
                .bind(plan.target)
                .bind(&target_title)
                .execute(&mut *tx)
                .await?;
            let moved: Vec<Uuid> = sqlx::query_scalar(
                "UPDATE media_items m SET title = $2, updated_at = now() FROM episodes e WHERE e.media_item_id = m.id AND e.series_id = $1 RETURNING m.id",
            )
            .bind(source.id)
            .bind(&target_title)
            .fetch_all(&mut *tx)
            .await?;
            done.moved_episodes += moved.len();
            // Two spellings of one title differ only in `title`; equal ones
            // (cannot be: titles are unique) would not move by the trigger.
            sqlx::query("DELETE FROM series s WHERE s.id = $1 AND NOT EXISTS (SELECT 1 FROM episodes e WHERE e.series_id = s.id)").bind(source.id).execute(&mut *tx).await?;
        }
        merge_seasons(&mut tx, plan.target, seasons, &mut done).await?;
        write_profile(&mut tx, plan.target, &profile).await?;
        alias(&mut tx, library_id, &target_title, plan.target).await?;
    } else {
        let all: Vec<Uuid> = plan.members.iter().map(|m| m.id).collect();
        settle_files(&mut tx, plan.target, all.into_iter(), request.second_file, actor, &mut done).await?;
        for source in &sources {
            sqlx::query("UPDATE tv_slots SET source_id = $2 WHERE source_kind = 'movie' AND source_id = $1").bind(source.id).bind(plan.target).execute(&mut *tx).await?;
        }
    }

    let summary = serde_json::json!({
        "moved_episodes": done.moved_episodes, "versions": done.versions, "excluded_files": done.gone.len(),
        "second_file": request.second_file, "user_data": plan.user_data, "conflicts": plan.conflict_count,
    });
    done.log_id = sqlx::query_scalar(
        "INSERT INTO media_merge_log (kind, library_id, target_id, target_title, source_ids, source_titles, summary, backup, merged_by, merged_by_name) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
    )
    .bind(request.kind.as_str())
    .bind(library_id)
    .bind(plan.target)
    .bind(&target_title)
    .bind(sources.iter().map(|m| m.id).collect::<Vec<_>>())
    .bind(&done.source_titles)
    .bind(&summary)
    .bind(backup)
    .bind(actor.id)
    .bind(actor.name)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(done)
}

/// The title's key leads to `series` from now on, unless it is taken.
async fn alias(conn: &mut PgConnection, library_id: Uuid, title: &str, series: Uuid) -> Result<(), DbError> {
    let read = read_title(title);
    let base = compact_key(if read.title.is_empty() { title } else { &read.title });
    if base.is_empty() {
        return Ok(());
    }
    // The key may be with the target, or with a series of another year.
    let key = match read.year {
        Some(year) => format!("{base}#{year}"),
        None => base.clone(),
    };
    for key in [base.clone(), key] {
        sqlx::query("INSERT INTO series_keys (library_id, key, base, year, series_id, merged) VALUES ($1, left($2, 1000), left($3, 1000), $4, $5, true) ON CONFLICT DO NOTHING")
            .bind(library_id)
            .bind(key)
            .bind(&base)
            .bind(read.year)
            .bind(series)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// One main file and what becomes of the others.
async fn settle_files(
    conn: &mut PgConnection,
    keep: Uuid,
    files: impl Iterator<Item = Uuid>,
    second: SecondFile,
    actor: &Actor<'_>,
    done: &mut Merged,
) -> Result<(), DbError> {
    for file in files.filter(|f| *f != keep) {
        absorb(conn, keep, file, done).await?;
        match second {
            SecondFile::Version => {
                make_version(conn, keep, file).await?;
                done.versions += 1;
            }
            SecondFile::Exclude => {
                sqlx::query(
                    "INSERT INTO scan_exclusions (library_id, file_path, title, created_by_name) SELECT library_id, file_path, title, $2 FROM media_items WHERE id = $1 ON CONFLICT DO NOTHING",
                )
                .bind(file)
                .bind(actor.name)
                .execute(&mut *conn)
                .await?;
                sqlx::query("DELETE FROM media_items WHERE id = $1").bind(file).execute(&mut *conn).await?;
                done.gone.push(file);
            }
        }
    }
    Ok(())
}

/// Turns an item into another file of `keep`. Its own technical facts
/// (streams, chapters, thumbnails) stay: it is still played by them.
async fn make_version(conn: &mut PgConnection, keep: Uuid, file: Uuid) -> Result<(), DbError> {
    // Versions of the version become versions of the main one.
    sqlx::query("UPDATE media_items SET version_of = $2 WHERE version_of = $1").bind(file).bind(keep).execute(&mut *conn).await?;
    for table in ["media_people", "game_frames", "game_frame_scans", "game_daily", "browser_notification_events", "item_external_metadata", "library_issues"] {
        let column = if table == "media_people" { "media_item_id" } else { "item_id" };
        sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE {column} = $1"))).bind(file).execute(&mut *conn).await?;
    }
    sqlx::query("UPDATE media_items SET item_type = 'version', version_of = $2, updated_at = now() WHERE id = $1").bind(file).bind(keep).execute(&mut *conn).await?;
    Ok(())
}

/// Everything people and the administrator have on `gone` becomes `keep`'s.
pub(crate) async fn absorb(conn: &mut PgConnection, keep: Uuid, gone: Uuid, done: &mut Merged) -> Result<(), DbError> {
    // Watched and favourite add up; the position is the one of whoever
    // watched last.
    sqlx::query(
        "INSERT INTO user_media_state AS s (user_id, item_id, position_seconds, duration_seconds, watched, favorite, updated_at) \
         SELECT user_id, $2, position_seconds, duration_seconds, watched, favorite, updated_at FROM user_media_state WHERE item_id = $1 \
         ON CONFLICT (user_id, item_id) DO UPDATE SET \
           watched = s.watched OR EXCLUDED.watched, favorite = s.favorite OR EXCLUDED.favorite, \
           position_seconds = CASE WHEN (EXCLUDED.position_seconds > 0 AND EXCLUDED.updated_at > s.updated_at) OR s.position_seconds = 0 \
                                   THEN EXCLUDED.position_seconds ELSE s.position_seconds END, \
           duration_seconds = CASE WHEN (EXCLUDED.position_seconds > 0 AND EXCLUDED.updated_at > s.updated_at) OR s.position_seconds = 0 \
                                   THEN EXCLUDED.duration_seconds ELSE s.duration_seconds END, \
           updated_at = greatest(s.updated_at, EXCLUDED.updated_at)",
    )
    .bind(gone)
    .bind(keep)
    .execute(&mut *conn)
    .await?;
    for sql in [
        "DELETE FROM user_media_state WHERE item_id = $1 AND $2::uuid IS NOT NULL",
        "INSERT INTO collection_items (collection_id, media_item_id) SELECT collection_id, $2 FROM collection_items WHERE media_item_id = $1 ON CONFLICT DO NOTHING",
        "DELETE FROM collection_items WHERE media_item_id = $1 AND $2::uuid IS NOT NULL",
        "INSERT INTO video_playlist_items (playlist_id, media_item_id, position, added_at) SELECT playlist_id, $2, position, added_at FROM video_playlist_items WHERE media_item_id = $1 ON CONFLICT DO NOTHING",
        "DELETE FROM video_playlist_items WHERE media_item_id = $1 AND $2::uuid IS NOT NULL",
        "UPDATE playback_sessions SET item_id = $2 WHERE item_id = $1",
        "UPDATE transcode_kills SET item_id = $2 WHERE item_id = $1",
        "UPDATE game_guesses SET item_id = $2 WHERE item_id = $1",
        "UPDATE reupload_expectations SET new_item_id = $2 WHERE new_item_id = $1",
        "UPDATE bug_reports SET media_id = $2 WHERE media_id = $1",
        "INSERT INTO stats_daily_items AS s (day, user_id, library_key, kind, subject_id, group_id, seconds, sessions, plays, completed, abandoned, last_at) \
           SELECT day, user_id, library_key, kind, $2, CASE WHEN group_id = subject_id THEN $2 ELSE group_id END, seconds, sessions, plays, completed, abandoned, last_at \
           FROM stats_daily_items WHERE subject_id = $1 \
           ON CONFLICT (day, user_id, kind, subject_id) DO UPDATE SET seconds = s.seconds + EXCLUDED.seconds, sessions = s.sessions + EXCLUDED.sessions, \
             plays = s.plays + EXCLUDED.plays, completed = s.completed + EXCLUDED.completed, abandoned = s.abandoned + EXCLUDED.abandoned, last_at = greatest(s.last_at, EXCLUDED.last_at)",
        "DELETE FROM stats_daily_items WHERE subject_id = $1 AND $2::uuid IS NOT NULL",
        // An earlier date of adding stays the date of adding.
        "UPDATE media_items k SET created_at = least(k.created_at, g.created_at) FROM media_items g WHERE g.id = $1 AND k.id = $2",
    ] {
        sqlx::query(sql).bind(gone).bind(keep).execute(&mut *conn).await?;
    }
    absorb_edits(conn, keep, gone, done).await
}

/// Where each lockable field is kept in `metadata`.
fn field_path(field: &str) -> Option<&'static [&'static str]> {
    Some(match field {
        "original_title" => &["original_title"],
        "year" => &["year"],
        "overview" => &["provider_data", "overview"],
        "rating" => &["provider_data", "rating"],
        "directors" => &["manual_directors"],
        "episode_title" => &["provider_data", "episode", "title"],
        "episode_overview" => &["provider_data", "episode", "overview"],
        "episode_rating" => &["provider_data", "episode", "rating"],
        "episode_directors" => &["provider_data", "episode", "directors"],
        "concert" => &["concert"],
        _ => return None,
    })
}

fn copy_field(from: &serde_json::Value, to: &mut serde_json::Value, path: &[&str]) {
    let mut value = from;
    for key in path {
        let Some(next) = value.get(key) else { return };
        value = next;
    }
    let value = value.clone();
    let mut place = to;
    for key in path {
        if !place.is_object() {
            *place = serde_json::json!({});
        }
        place = &mut place[*key];
    }
    *place = value;
}

#[derive(sqlx::FromRow)]
struct EditRow {
    title: String,
    metadata: serde_json::Value,
    metadata_locked: bool,
    locked_fields: Vec<String>,
    forced_provider: Option<String>,
    item_type: String,
}

async fn edit_row(conn: &mut PgConnection, id: Uuid) -> Result<Option<EditRow>, DbError> {
    Ok(sqlx::query_as("SELECT title, metadata, metadata_locked, locked_fields, forced_provider, item_type FROM media_items WHERE id = $1").bind(id).fetch_optional(conn).await?)
}

/// Fields the administrator locked on `gone` and not on `keep` go over, with
/// their values; everything when `keep` was never touched.
async fn absorb_edits(conn: &mut PgConnection, keep: Uuid, gone: Uuid, done: &mut Merged) -> Result<(), DbError> {
    let (Some(old), Some(mut new)) = (edit_row(conn, gone).await?, edit_row(conn, keep).await?) else { return Ok(()) };
    if !old.metadata_locked && old.locked_fields.is_empty() {
        return Ok(());
    }
    let untouched = !new.metadata_locked && new.locked_fields.is_empty();
    let fresh: Vec<&String> = old.locked_fields.iter().filter(|f| !new.locked_fields.contains(f)).collect();
    if untouched && new.item_type != "episode" {
        // A film: its whole entry, as the administrator left it, but for what
        // the scanner reads from the other file's name.
        let kept: serde_json::Map<String, serde_json::Value> =
            ["part", "name_ids", "name_ids_refused", "artwork_reset_at"].iter().filter_map(|k| new.metadata.get(k).map(|v| ((*k).to_owned(), v.clone()))).collect();
        new.metadata = old.metadata.clone();
        if let Some(object) = new.metadata.as_object_mut() {
            object.extend(kept);
        }
        new.title = old.title.clone();
        new.metadata_locked = old.metadata_locked;
        new.forced_provider = old.forced_provider.clone();
    } else {
        for field in &fresh {
            match field_path(field) {
                Some(path) => copy_field(&old.metadata, &mut new.metadata, path),
                None if field.as_str() == "title" && new.item_type != "episode" => new.title = old.title.clone(),
                None => {}
            }
        }
    }
    if fresh.iter().any(|f| ["poster", "backdrop", "logo", "thumb"].contains(&f.as_str())) {
        done.artwork.push((gone, keep));
    }
    let mut locked = new.locked_fields.clone();
    locked.extend(fresh.into_iter().cloned());
    locked.sort();
    locked.dedup();
    sqlx::query("UPDATE media_items SET title = $2, metadata = $3, metadata_locked = $4, locked_fields = $5, forced_provider = $6, updated_at = now() WHERE id = $1")
        .bind(keep)
        .bind(&new.title)
        .bind(&new.metadata)
        .bind(new.metadata_locked)
        .bind(&locked)
        .bind(&new.forced_provider)
        .execute(conn)
        .await?;
    Ok(())
}

/// The part of the metadata all episodes of a series share.
struct Profile {
    provider: Option<serde_json::Value>,
    /// `provider_data` without the episode's own part.
    data: serde_json::Value,
    original_title: Option<serde_json::Value>,
    directors: Option<serde_json::Value>,
    locked: Vec<String>,
    metadata_locked: bool,
    forced_provider: Option<String>,
}

/// The target's shared metadata, or an edited source's when nobody ever
/// touched the target. The title is the target's in either case.
async fn series_profile(conn: &mut PgConnection, target: Uuid, sources: &[Uuid]) -> Result<Option<Profile>, DbError> {
    let mut ids = vec![target];
    ids.extend(sources);
    let mut found: Option<Profile> = None;
    for id in ids {
        let representative: Option<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT m.id FROM episodes e JOIN media_items m ON m.id = e.media_item_id WHERE e.series_id = $1 \
             ORDER BY {EDITED} DESC, m.metadata ? 'provider' DESC, m.created_at DESC, m.id DESC LIMIT 1"
        )))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(representative) = representative else { continue };
        let Some(row) = edit_row(conn, representative).await? else { continue };
        let locked: Vec<String> = row.locked_fields.iter().filter(|f| SERIES_LEVEL_FIELDS.contains(&f.as_str())).cloned().collect();
        let mut data = row.metadata.get("provider_data").cloned().unwrap_or_else(|| serde_json::json!({}));
        if let Some(object) = data.as_object_mut() {
            object.remove("episode");
        }
        let profile = Profile {
            provider: row.metadata.get("provider").cloned(),
            data,
            original_title: row.metadata.get("original_title").cloned(),
            directors: row.metadata.get("manual_directors").cloned(),
            locked,
            metadata_locked: row.metadata_locked,
            forced_provider: row.forced_provider,
        };
        let edited = |p: &Profile| p.metadata_locked || !p.locked.is_empty();
        let empty = |p: &Profile| p.provider.is_none() && p.data.as_object().is_none_or(|o| o.is_empty());
        match &found {
            None => found = Some(profile),
            // Matched by a provider beats never matched; edited beats both.
            Some(best) if (edited(&profile) && !edited(best)) || (empty(best) && !empty(&profile)) => found = Some(profile),
            Some(_) => {}
        }
    }
    Ok(found)
}

/// One series, one shared metadata: every episode gets the profile and keeps
/// what is its own.
async fn write_profile(conn: &mut PgConnection, series: Uuid, profile: &Option<Profile>) -> Result<(), DbError> {
    let Some(profile) = profile else { return Ok(()) };
    let mut shared = serde_json::Map::new();
    for (key, value) in [("provider", &profile.provider), ("original_title", &profile.original_title), ("manual_directors", &profile.directors)] {
        if let Some(value) = value {
            shared.insert(key.to_owned(), value.clone());
        }
    }
    let own: Vec<String> = EPISODE_LEVEL_FIELDS.iter().map(|f| (*f).to_owned()).collect();
    sqlx::query(
        "UPDATE media_items m SET \
            metadata = m.metadata || $2::jsonb || jsonb_build_object('provider_data', $3::jsonb \
                || CASE WHEN m.metadata->'provider_data' ? 'episode' THEN jsonb_build_object('episode', m.metadata->'provider_data'->'episode') ELSE '{}'::jsonb END), \
            locked_fields = ARRAY(SELECT DISTINCT f FROM (SELECT unnest(m.locked_fields) f) x WHERE f = ANY($4) UNION SELECT unnest($5::text[]) ORDER BY 1), \
            metadata_locked = m.metadata_locked OR $6, forced_provider = coalesce($7, m.forced_provider), updated_at = now() \
         FROM episodes e WHERE e.media_item_id = m.id AND e.series_id = $1",
    )
    .bind(series)
    .bind(serde_json::Value::Object(shared))
    .bind(&profile.data)
    .bind(&own)
    .bind(&profile.locked)
    .bind(profile.metadata_locked)
    .bind(&profile.forced_provider)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct SeasonRow {
    series_id: Uuid,
    season_number: i32,
    name: Option<String>,
    overview: Option<String>,
    poster_url: Option<String>,
    air_year: Option<i32>,
    locked_fields: Vec<String>,
    poster_override_at: Option<i64>,
}

/// Seasons with their names, descriptions and posters: the target's own
/// where it has them, unless only the source's were edited.
async fn merge_seasons(conn: &mut PgConnection, target: Uuid, seasons: Vec<SeasonRow>, done: &mut Merged) -> Result<(), DbError> {
    for old in seasons {
        // Edited there, never here.
        let sql = "UPDATE seasons t SET \
               name = CASE WHEN TAKES THEN $3 ELSE coalesce(t.name, $3) END, \
               overview = CASE WHEN TAKES THEN $4 ELSE coalesce(t.overview, $4) END, \
               poster_url = CASE WHEN TAKES THEN $5 ELSE coalesce(t.poster_url, $5) END, \
               air_year = CASE WHEN TAKES THEN $6 ELSE coalesce(t.air_year, $6) END, \
               poster_override_at = CASE WHEN TAKES THEN $8 ELSE t.poster_override_at END, \
               locked_fields = CASE WHEN TAKES THEN $7 ELSE t.locked_fields END \
             WHERE t.series_id = $1 AND t.season_number = $2"
            .replace("TAKES", "(cardinality($7::text[]) > 0 AND cardinality(t.locked_fields) = 0)");
        let written = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(target)
            .bind(old.season_number)
            .bind(&old.name)
            .bind(&old.overview)
            .bind(&old.poster_url)
            .bind(old.air_year)
            .bind(&old.locked_fields)
            .bind(old.poster_override_at)
            .execute(&mut *conn)
            .await?;
        if written.rows_affected() > 0 {
            done.season_posters.push((old.series_id, target, old.season_number));
        }
    }
    Ok(())
}

/// Takes another version out again: a film or an episode of its own.
/// `false`: no such version.
pub async fn split_version(pool: &PgPool, version: Uuid) -> Result<bool, DbError> {
    let done = sqlx::query(
        "UPDATE media_items v SET item_type = k.item_type, title = k.title, version_of = NULL, version_label = NULL, updated_at = now() \
         FROM media_items k WHERE v.id = $1 AND v.item_type = 'version' AND k.id = v.version_of",
    )
    .bind(version)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = MediaVersion)]
pub struct Version {
    pub id: Uuid,
    /// "Director's Cut", "Extended" ... when the file's name says so.
    pub label: Option<String>,
    pub file_name: String,
    pub height: Option<i32>,
    pub codec: Option<String>,
    pub size: Option<i64>,
    pub duration_seconds: Option<f64>,
    /// The one played by default.
    pub main: bool,
}

/// The files of a film or episode, the main one first; empty when it has
/// just the one. Any of their ids will do.
pub async fn versions(pool: &PgPool, item: Uuid) -> Result<Vec<Version>, DbError> {
    let mut rows: Vec<Version> = sqlx::query_as(
        "WITH main AS (SELECT coalesce(version_of, id) AS id FROM media_items WHERE id = $1) \
         SELECT m.id, m.version_label AS label, regexp_replace(m.file_path, '^.*[/\\\\]', '') AS file_name, v.height, v.codec, m.file_size AS size, \
                m.duration_seconds, m.version_of IS NULL AS main \
         FROM media_items m \
         LEFT JOIN LATERAL (SELECT s.height, s.codec FROM media_streams s WHERE s.media_item_id = m.id AND s.stream_type = 'video' ORDER BY s.stream_index LIMIT 1) v ON true \
         WHERE m.id = (SELECT id FROM main) OR m.version_of = (SELECT id FROM main) \
         ORDER BY m.version_of IS NOT NULL, v.height DESC NULLS LAST, m.file_size DESC NULLS LAST, m.id",
    )
    .bind(item)
    .fetch_all(pool)
    .await?;
    if rows.len() < 2 {
        return Ok(Vec::new());
    }
    for version in &mut rows {
        if version.label.is_none() {
            version.label = lisek_library::naming::movie::edition(&version.file_name);
        }
    }
    Ok(rows)
}

/// Before an item is removed: when it has other files, the best of them
/// takes its place, with everything people have on it.
pub(crate) async fn promote_versions(conn: &mut PgConnection, removed: &[Uuid]) -> Result<(), DbError> {
    let mains: Vec<Uuid> = sqlx::query_scalar("SELECT DISTINCT version_of FROM media_items WHERE version_of = ANY($1) AND NOT (id = ANY($1))").bind(removed).fetch_all(&mut *conn).await?;
    for main in mains {
        let next: Option<Uuid> = sqlx::query_scalar(
            "SELECT m.id FROM media_items m LEFT JOIN media_streams s ON s.media_item_id = m.id AND s.stream_type = 'video' \
             WHERE m.version_of = $1 AND NOT (m.id = ANY($2)) ORDER BY s.height DESC NULLS LAST, m.file_size DESC NULLS LAST, m.id LIMIT 1",
        )
        .bind(main)
        .bind(removed)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(next) = next else { continue };
        sqlx::query(
            "UPDATE media_items v SET item_type = k.item_type, title = k.title, metadata = k.metadata, metadata_locked = k.metadata_locked, \
                    locked_fields = k.locked_fields, forced_provider = k.forced_provider, version_of = NULL, version_label = NULL \
             FROM media_items k WHERE v.id = $1 AND k.id = $2",
        )
        .bind(next)
        .bind(main)
        .execute(&mut *conn)
        .await?;
        sqlx::query("UPDATE media_items SET version_of = $2 WHERE version_of = $1").bind(main).bind(next).execute(&mut *conn).await?;
        absorb(conn, next, main, &mut Merged::default()).await?;
        sqlx::query("UPDATE tv_slots SET source_id = $2 WHERE source_kind = 'movie' AND source_id = $1").bind(main).bind(next).execute(&mut *conn).await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct MergeLogEntry {
    pub id: Uuid,
    pub kind: String,
    pub library_id: Option<Uuid>,
    pub target_id: Uuid,
    pub target_title: String,
    pub source_titles: Vec<String>,
    #[schema(value_type = Object)]
    pub summary: serde_json::Value,
    pub backup: Option<String>,
    pub merged_by_name: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

pub async fn log(pool: &PgPool, limit: i64) -> Result<Vec<MergeLogEntry>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, kind, library_id, target_id, target_title, source_titles, summary, backup, merged_by_name, created_at FROM media_merge_log ORDER BY created_at DESC LIMIT $1",
    )
    .bind(limit.clamp(1, 200))
    .fetch_all(pool)
    .await?)
}
