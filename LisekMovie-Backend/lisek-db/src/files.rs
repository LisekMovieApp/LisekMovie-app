//! Faza 46: the database side of file management: removing items, waiting
//! for re-uploads, missing files, scan exclusions and their settings.
//!
//! Every query reads the new NULLable columns as `Option` (rows from older
//! phases have NULL there and read as "present").

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::DbError;

// ---- Settings -----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct FileSettings {
    /// How long a re-upload is waited for (days, 1-30).
    pub reupload_days: u32,
    /// How long "Zreuploadowano" is shown (days, 1-30).
    pub badge_days: u32,
    /// `off`, `hourly` or `daily`: the light check of every file.
    pub check_schedule: String,
    /// A file must be unchanged this long before it is scanned (seconds).
    pub stable_seconds: u32,
    /// "Storage unavailable" when more than this share of a folder's files is gone...
    pub mass_percent: u32,
    /// ...and more than this many.
    pub mass_min: u32,
    /// Minutes between the two checks that make a file "missing".
    pub missing_gap_minutes: u32,
    /// Remove items missing longer than this many days (None: never).
    pub auto_remove_days: Option<u32>,
    /// Name endings of files still being copied (never scanned).
    pub temp_suffixes: Vec<String>,
}

impl Default for FileSettings {
    fn default() -> Self {
        FileSettings {
            reupload_days: 7,
            badge_days: 7,
            check_schedule: "daily".into(),
            stable_seconds: 60,
            mass_percent: 20,
            mass_min: 10,
            missing_gap_minutes: 10,
            auto_remove_days: None,
            temp_suffixes: [".part", ".tmp", ".filepart", ".crdownload", ".!qb", ".partial", ".download", "~"].iter().map(|s| s.to_string()).collect(),
        }
    }
}

impl FileSettings {
    /// Clamped to sane ranges (anything typed in the panel or found in old rows).
    pub fn clean(mut self) -> Self {
        self.reupload_days = self.reupload_days.clamp(1, 30);
        self.badge_days = self.badge_days.clamp(1, 30);
        if !matches!(self.check_schedule.as_str(), "off" | "hourly" | "daily") {
            self.check_schedule = "daily".into();
        }
        self.stable_seconds = self.stable_seconds.clamp(5, 3600);
        self.mass_percent = self.mass_percent.clamp(1, 100);
        self.mass_min = self.mass_min.clamp(1, 100_000);
        self.missing_gap_minutes = self.missing_gap_minutes.clamp(1, 24 * 60);
        self.auto_remove_days = self.auto_remove_days.map(|d| d.clamp(1, 365));
        self.temp_suffixes = self
            .temp_suffixes
            .into_iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty() && s.len() <= 20 && !s.contains('/') && !s.contains('\\'))
            .take(30)
            .collect();
        self
    }
}

pub async fn settings(pool: &PgPool) -> Result<FileSettings, DbError> {
    let row: Option<(serde_json::Value,)> = sqlx::query_as("SELECT file_management FROM server_settings WHERE id").fetch_optional(pool).await?;
    Ok(row.and_then(|(v,)| serde_json::from_value::<FileSettings>(v).ok()).unwrap_or_default().clean())
}

pub async fn save_settings(pool: &PgPool, s: &FileSettings) -> Result<(), DbError> {
    let value = serde_json::to_value(s).unwrap_or_default();
    sqlx::query("INSERT INTO server_settings (id, file_management) VALUES (true, $1) ON CONFLICT (id) DO UPDATE SET file_management = $1")
        .bind(value)
        .execute(pool)
        .await?;
    Ok(())
}

// ---- Items in a scope ---------------------------------------------------------------------------

/// One file-backed item (a film, concert or episode) as removal and
/// re-upload see it.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[schema(as = FileItem)]
pub struct ItemRow {
    pub id: Uuid,
    pub library_id: Uuid,
    pub library_type: String,
    pub item_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub file_path: String,
    pub file_size: Option<i64>,
    pub file_modified_at: Option<DateTime<Utc>>,
    pub duration_seconds: Option<f64>,
    pub bitrate_kbps: Option<i32>,
    pub series_id: Option<Uuid>,
    pub series_title: Option<String>,
    pub height: Option<i32>,
    pub video_codec: Option<String>,
    pub file_fingerprint: Option<String>,
    pub file_state: Option<String>,
    #[schema(value_type = Object)]
    pub provider_data: Option<serde_json::Value>,
    pub created_at: DateTime<Utc>,
}

const ITEM_SELECT: &str = "SELECT m.id, m.library_id, l.library_type, m.item_type, m.title, m.year, m.season_number, m.episode_number, \
        m.file_path, m.file_size, m.file_modified_at, m.duration_seconds, m.bitrate_kbps, e.series_id, x.title AS series_title, \
        (SELECT s.height FROM media_streams s WHERE s.media_item_id = m.id AND s.stream_type = 'video' ORDER BY s.stream_index LIMIT 1) AS height, \
        (SELECT s.codec FROM media_streams s WHERE s.media_item_id = m.id AND s.stream_type = 'video' ORDER BY s.stream_index LIMIT 1) AS video_codec, \
        m.file_fingerprint, m.file_state, m.metadata->'provider_data' AS provider_data, m.created_at \
        FROM media_items m JOIN libraries l ON l.id = m.library_id \
        LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series x ON x.id = e.series_id";

/// What is removed: `item` (a film, concert or one episode), `season` or
/// `series` (all episodes of the item's series, or of one season).
pub async fn items_for(pool: &PgPool, item_id: Uuid, scope: &str, season: Option<i32>) -> Result<Vec<ItemRow>, DbError> {
    let order = " ORDER BY e.season_number NULLS FIRST, e.episode_number NULLS FIRST, m.file_path";
    let rows = match scope {
        "series" => {
            sqlx::query_as::<_, ItemRow>(sqlx::AssertSqlSafe(format!(
                "{ITEM_SELECT} WHERE e.series_id = (SELECT series_id FROM episodes WHERE media_item_id = $1){order}"
            )))
            .bind(item_id)
            .fetch_all(pool)
            .await?
        }
        "season" => {
            sqlx::query_as::<_, ItemRow>(sqlx::AssertSqlSafe(format!(
                "{ITEM_SELECT} WHERE e.series_id = (SELECT series_id FROM episodes WHERE media_item_id = $1) AND e.season_number = $2{order}"
            )))
            .bind(item_id)
            .bind(season.unwrap_or(-1))
            .fetch_all(pool)
            .await?
        }
        _ => sqlx::query_as::<_, ItemRow>(sqlx::AssertSqlSafe(format!("{ITEM_SELECT} WHERE m.id = $1")))
            .bind(item_id)
            .fetch_all(pool)
            .await?,
    };
    Ok(rows)
}

pub async fn items_by_ids(pool: &PgPool, ids: &[Uuid]) -> Result<Vec<ItemRow>, DbError> {
    Ok(sqlx::query_as::<_, ItemRow>(sqlx::AssertSqlSafe(format!("{ITEM_SELECT} WHERE m.id = ANY($1) ORDER BY m.file_path")))
        .bind(ids)
        .fetch_all(pool)
        .await?)
}

/// Every file-backed item of a library (films, concerts, episodes).
pub async fn library_items(pool: &PgPool, library_id: Uuid) -> Result<Vec<ItemRow>, DbError> {
    Ok(sqlx::query_as::<_, ItemRow>(sqlx::AssertSqlSafe(format!("{ITEM_SELECT} WHERE m.library_id = $1 ORDER BY m.file_path")))
        .bind(library_id)
        .fetch_all(pool)
        .await?)
}

/// A library's folders.
pub async fn library_roots(pool: &PgPool, library_id: Uuid) -> Result<Vec<String>, DbError> {
    let row: Option<(Vec<String>,)> = sqlx::query_as("SELECT root_paths FROM libraries WHERE id = $1").bind(library_id).fetch_optional(pool).await?;
    Ok(row.map(|r| r.0).unwrap_or_default())
}

/// Libraries with video items (where removal and missing checks apply).
pub async fn video_libraries(pool: &PgPool) -> Result<Vec<(Uuid, String, Vec<String>)>, DbError> {
    Ok(sqlx::query_as("SELECT id, name, root_paths FROM libraries WHERE library_type NOT IN ('music', 'audiobooks', 'ebooks') ORDER BY name")
        .fetch_all(pool)
        .await?)
}

// ---- Impact of a removal ------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Impact {
    /// People watching one of the items right now.
    pub watching_now: i64,
    /// Own TV channels with the items in their planned programme.
    pub tv_channels: i64,
    pub tv_entries: i64,
    pub collections: i64,
    /// Users with one of the items on "Moja lista".
    pub my_list: i64,
    /// Rows of watched / position / favourite.
    pub user_data: i64,
    /// Lisie Oko daily sets using one of the items.
    pub game_daily: i64,
    /// Faza 49: people's playlists with one of the items.
    pub playlists: i64,
}

pub async fn impact(pool: &PgPool, ids: &[Uuid]) -> Result<Impact, DbError> {
    Ok(sqlx::query_as::<_, Impact>(
        "SELECT \
           (SELECT count(DISTINCT p.user_id) FROM playback_sessions p WHERE p.item_id = ANY($1) AND p.ended_at IS NULL \
              AND p.last_heartbeat_at > now() - interval '2 minutes') AS watching_now, \
           (SELECT count(DISTINCT t.channel_id) FROM tv_playout_items t WHERE t.media_item_id = ANY($1) AND t.ends_at > now()) AS tv_channels, \
           (SELECT count(*) FROM tv_playout_items t WHERE t.media_item_id = ANY($1) AND t.ends_at > now()) AS tv_entries, \
           (SELECT count(DISTINCT c.collection_id) FROM collection_items c WHERE c.media_item_id = ANY($1)) AS collections, \
           (SELECT count(*) FROM user_media_state u WHERE u.item_id = ANY($1) AND u.favorite) AS my_list, \
           (SELECT count(*) FROM user_media_state u WHERE u.item_id = ANY($1)) AS user_data, \
           (SELECT count(*) FROM game_daily g WHERE g.item_id = ANY($1)) AS game_daily, \
           (SELECT count(DISTINCT v.playlist_id) FROM video_playlist_items v WHERE v.media_item_id = ANY($1)) AS playlists",
    )
    .bind(ids)
    .fetch_one(pool)
    .await?)
}

/// Sessions (login sessions) of people playing one of the items now.
pub async fn watching_sessions(pool: &PgPool, ids: &[Uuid]) -> Result<Vec<Uuid>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT s.id FROM playback_sessions p JOIN sessions s ON s.token_hash = p.auth_token_hash \
         WHERE p.item_id = ANY($1) AND p.ended_at IS NULL AND p.last_heartbeat_at > now() - interval '2 minutes'",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?)
}

/// Own channels whose future programme has one of the items.
pub async fn tv_channels_with(pool: &PgPool, ids: &[Uuid]) -> Result<Vec<Uuid>, DbError> {
    Ok(sqlx::query_scalar("SELECT DISTINCT channel_id FROM tv_playout_items WHERE media_item_id = ANY($1) AND ends_at > now()")
        .bind(ids)
        .fetch_all(pool)
        .await?)
}

// ---- User data (the "tombstone") ----------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UserData {
    pub states: Vec<UserState>,
    pub collections: Vec<Uuid>,
    /// Faza 49: playlists and the place in each (absent in older rows).
    #[serde(default)]
    pub playlists: Vec<(Uuid, i32)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct UserState {
    pub user_id: Uuid,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub watched: bool,
    pub favorite: bool,
}

pub async fn user_data(pool: &PgPool, item_id: Uuid) -> Result<UserData, DbError> {
    let states: Vec<UserState> = sqlx::query_as("SELECT user_id, position_seconds, duration_seconds, watched, favorite FROM user_media_state WHERE item_id = $1")
        .bind(item_id)
        .fetch_all(pool)
        .await?;
    let collections: Vec<Uuid> = sqlx::query_scalar("SELECT collection_id FROM collection_items WHERE media_item_id = $1").bind(item_id).fetch_all(pool).await?;
    let playlists: Vec<(Uuid, i32)> = sqlx::query_as("SELECT playlist_id, position FROM video_playlist_items WHERE media_item_id = $1").bind(item_id).fetch_all(pool).await?;
    Ok(UserData { states, collections, playlists })
}

// ---- Removing -----------------------------------------------------------------------------------

/// One waiting re-upload to write with the removal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewExpectation {
    pub item_id: Uuid,
    pub scope: String,
    pub external_ids: BTreeMap<String, String>,
    pub snapshot: serde_json::Value,
    pub user_data: UserData,
}

#[derive(Debug, Clone, Default)]
pub struct Removal<'a> {
    pub items: Vec<&'a ItemRow>,
    pub expectations: Vec<NewExpectation>,
    pub mode: Option<&'a str>,
    pub group_id: Uuid,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_by: Option<Uuid>,
    pub created_by_name: String,
    pub exclude_from_scan: bool,
}

/// Removes the items in one transaction: their names are kept for the
/// statistics (`media_removed`), the re-upload rows and the scan exclusions
/// are written, then the rows go (everything hanging on them cascades).
/// Returns the series that lost episodes and still exist, with their new
/// representative item (the address of the series page).
pub async fn remove(pool: &PgPool, r: &Removal<'_>) -> Result<Vec<(Uuid, Option<Uuid>)>, DbError> {
    if r.items.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = r.items.iter().map(|i| i.id).collect();
    let mut tx = pool.begin().await?;
    // A row taken by another removal (double click): stop here.
    let locked: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM media_items WHERE id = ANY($1) FOR UPDATE").bind(&ids).fetch_all(&mut *tx).await?;
    if locked.len() != ids.len() {
        return Err(DbError::Other("items_gone".into()));
    }
    for item in &r.items {
        sqlx::query(
            "INSERT INTO media_removed (id, library_id, item_type, title, series_id, series_title, season_number, episode_number) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (id) DO UPDATE SET removed_at = now()",
        )
        .bind(item.id)
        .bind(item.library_id)
        .bind(&item.item_type)
        .bind(&item.title)
        .bind(item.series_id)
        .bind(&item.series_title)
        .bind(item.season_number)
        .bind(item.episode_number)
        .execute(&mut *tx)
        .await?;
        if let Some(series) = item.series_id {
            sqlx::query("INSERT INTO media_removed (id, library_id, item_type, title) VALUES ($1, $2, 'series', $3) ON CONFLICT (id) DO NOTHING")
                .bind(series)
                .bind(item.library_id)
                .bind(item.series_title.as_deref().unwrap_or(&item.title))
                .execute(&mut *tx)
                .await?;
        }
        if r.exclude_from_scan {
            sqlx::query("INSERT INTO scan_exclusions (library_id, file_path, title, created_by_name) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING")
                .bind(item.library_id)
                .bind(&item.file_path)
                .bind(&item.title)
                .bind(&r.created_by_name)
                .execute(&mut *tx)
                .await?;
        }
    }
    if let (Some(mode), Some(expires)) = (r.mode, r.expires_at) {
        for e in &r.expectations {
            let Some(item) = r.items.iter().find(|i| i.id == e.item_id) else { continue };
            sqlx::query(
                "INSERT INTO reupload_expectations (group_id, library_id, scope, item_type, title, year, season_number, episode_number, \
                   external_ids, old_path, snapshot, mode, created_by, created_by_name, expires_at, user_data) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
            )
            .bind(r.group_id)
            .bind(item.library_id)
            .bind(&e.scope)
            .bind(&item.item_type)
            .bind(item.series_title.as_deref().unwrap_or(&item.title))
            .bind(item.year)
            .bind(item.season_number)
            .bind(item.episode_number)
            .bind(serde_json::to_value(&e.external_ids).unwrap_or_default())
            .bind(&item.file_path)
            .bind(&e.snapshot)
            .bind(mode)
            .bind(r.created_by)
            .bind(&r.created_by_name)
            .bind(expires)
            .bind(serde_json::to_value(&e.user_data).unwrap_or_default())
            .execute(&mut *tx)
            .await?;
        }
    }
    let series: Vec<Uuid> = r.items.iter().filter_map(|i| i.series_id).collect();
    // Faza 51: another file of the same film or episode takes over.
    crate::merge::promote_versions(&mut tx, &ids).await?;
    sqlx::query("DELETE FROM media_items WHERE id = ANY($1)").bind(&ids).execute(&mut *tx).await?;
    // The series triggers refresh counts; make sure even when they did not run.
    if !series.is_empty() {
        sqlx::query("SELECT lisek_refresh_series($1)").bind(&series).execute(&mut *tx).await?;
    }
    let left: Vec<(Uuid, Option<Uuid>)> = sqlx::query_as("SELECT id, representative_item_id FROM series WHERE id = ANY($1)").bind(&series).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(left)
}

// ---- Waiting re-uploads -------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Expectation {
    pub id: Uuid,
    pub group_id: Uuid,
    pub library_id: Uuid,
    pub scope: String,
    pub item_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    #[schema(value_type = Object)]
    pub external_ids: serde_json::Value,
    pub old_path: String,
    #[schema(value_type = Object)]
    pub snapshot: serde_json::Value,
    pub mode: String,
    pub created_by_name: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub status: String,
    pub fulfilled_at: Option<DateTime<Utc>>,
    pub new_item_id: Option<Uuid>,
}

const EXPECTATION_COLUMNS: &str = "id, group_id, library_id, scope, item_type, title, year, season_number, episode_number, external_ids, \
     old_path, snapshot, mode, created_by_name, created_at, expires_at, status, fulfilled_at, new_item_id";

pub async fn waiting(pool: &PgPool, library_id: Uuid) -> Result<Vec<Expectation>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {EXPECTATION_COLUMNS} FROM reupload_expectations WHERE library_id = $1 AND status = 'waiting' ORDER BY created_at"
    )))
    .bind(library_id)
    .fetch_all(pool)
    .await?)
}

/// Every expectation still kept (waiting, or fulfilled within its window).
pub async fn expectations(pool: &PgPool) -> Result<Vec<Expectation>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {EXPECTATION_COLUMNS} FROM reupload_expectations ORDER BY created_at DESC, season_number NULLS FIRST, episode_number NULLS FIRST LIMIT 2000"
    )))
    .fetch_all(pool)
    .await?)
}

/// Items already waiting for a re-upload (by old path), to not wait twice.
pub async fn waiting_paths(pool: &PgPool, library_id: Uuid, paths: &[String]) -> Result<Vec<(String, Uuid)>, DbError> {
    Ok(sqlx::query_as("SELECT old_path, group_id FROM reupload_expectations WHERE library_id = $1 AND status = 'waiting' AND old_path = ANY($2)")
        .bind(library_id)
        .bind(paths)
        .fetch_all(pool)
        .await?)
}

/// What a fulfilled re-upload writes on the new item.
pub struct Fulfil<'a> {
    pub expectation: Uuid,
    pub item_id: Uuid,
    pub change: serde_json::Value,
    /// New positions per user (already adjusted to the new length).
    pub states: &'a [UserState],
    pub collections: &'a [Uuid],
    pub playlists: &'a [(Uuid, i32)],
    pub now: DateTime<Utc>,
}

/// Marks one expectation fulfilled and gives the item its users' data back.
/// `false` when it is no longer waiting (expired meanwhile, or another scan
/// took it): nothing is written twice.
pub async fn fulfil(pool: &PgPool, f: &Fulfil<'_>) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    let taken = sqlx::query(
        "UPDATE reupload_expectations SET status = 'fulfilled', fulfilled_at = $2, new_item_id = $3 \
         WHERE id = $1 AND status = 'waiting' AND expires_at > $2",
    )
    .bind(f.expectation)
    .bind(f.now)
    .bind(f.item_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if taken == 0 {
        return Ok(false);
    }
    sqlx::query("UPDATE media_items SET reuploaded_at = $2, reupload_change = $3 WHERE id = $1")
        .bind(f.item_id)
        .bind(f.now)
        .bind(&f.change)
        .execute(&mut *tx)
        .await?;
    for s in f.states {
        sqlx::query(
            "INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, watched, favorite) \
             SELECT $1, $2, $3, $4, $5, $6 WHERE EXISTS (SELECT 1 FROM users WHERE id = $1) \
             ON CONFLICT (user_id, item_id) DO UPDATE SET \
               watched = user_media_state.watched OR EXCLUDED.watched, \
               favorite = user_media_state.favorite OR EXCLUDED.favorite, \
               position_seconds = CASE WHEN user_media_state.position_seconds > 0 THEN user_media_state.position_seconds ELSE EXCLUDED.position_seconds END",
        )
        .bind(s.user_id)
        .bind(f.item_id)
        .bind(s.position_seconds)
        .bind(s.duration_seconds)
        .bind(s.watched)
        .bind(s.favorite)
        .execute(&mut *tx)
        .await?;
    }
    for c in f.collections {
        sqlx::query(
            "INSERT INTO collection_items (collection_id, media_item_id) SELECT $1, $2 WHERE EXISTS (SELECT 1 FROM collections WHERE id = $1) ON CONFLICT DO NOTHING",
        )
        .bind(c)
        .bind(f.item_id)
        .execute(&mut *tx)
        .await?;
    }
    for (playlist, position) in f.playlists {
        sqlx::query(
            "INSERT INTO video_playlist_items (playlist_id, media_item_id, position) SELECT $1, $2, $3 WHERE EXISTS (SELECT 1 FROM video_playlists WHERE id = $1) ON CONFLICT DO NOTHING",
        )
        .bind(playlist)
        .bind(f.item_id)
        .bind(position)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// The kept user data of one expectation.
pub async fn expectation_user_data(pool: &PgPool, id: Uuid) -> Result<UserData, DbError> {
    let row: Option<(serde_json::Value,)> = sqlx::query_as("SELECT user_data FROM reupload_expectations WHERE id = $1").bind(id).fetch_optional(pool).await?;
    Ok(row.and_then(|(v,)| serde_json::from_value(v).ok()).unwrap_or_default())
}

/// Ends waiting past `now` and deletes rows whose window is over (expired,
/// fulfilled, cancelled): their user data goes with them. Returns the titles
/// that expired (for the activity list).
pub async fn expire(pool: &PgPool, now: DateTime<Utc>) -> Result<Vec<(Uuid, String)>, DbError> {
    let mut tx = pool.begin().await?;
    let expired: Vec<(Uuid, String)> = sqlx::query_as(
        "UPDATE reupload_expectations SET status = 'expired' WHERE status = 'waiting' AND expires_at <= $1 RETURNING group_id, title",
    )
    .bind(now)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM reupload_expectations WHERE status <> 'waiting' AND (expires_at <= $1 OR status = 'cancelled')")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    // Size limit: at most 20 000 rows per library (the oldest go first).
    sqlx::query(
        "DELETE FROM reupload_expectations r USING (SELECT id FROM (SELECT id, row_number() OVER (PARTITION BY library_id ORDER BY created_at DESC) AS n \
           FROM reupload_expectations) x WHERE x.n > 20000) old WHERE r.id = old.id",
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut groups: Vec<(Uuid, String)> = expired;
    groups.sort();
    groups.dedup_by_key(|g| g.0);
    Ok(groups)
}

/// Cancels a group (its user data is deleted with it). Returns the rows changed.
pub async fn cancel(pool: &PgPool, group_id: Uuid) -> Result<u64, DbError> {
    Ok(sqlx::query("DELETE FROM reupload_expectations WHERE group_id = $1 AND status = 'waiting'").bind(group_id).execute(pool).await?.rows_affected())
}

/// Moves the end of a waiting group by `days` (at most 30 days from now).
pub async fn extend(pool: &PgPool, group_id: Uuid, days: i64, now: DateTime<Utc>) -> Result<u64, DbError> {
    Ok(sqlx::query(
        "UPDATE reupload_expectations SET expires_at = LEAST(expires_at + make_interval(days => $2::int), $3::timestamptz + interval '30 days') \
         WHERE group_id = $1 AND status = 'waiting'",
    )
    .bind(group_id)
    .bind(days as i32)
    .bind(now)
    .execute(pool)
    .await?
    .rows_affected())
}

// ---- Missing files ------------------------------------------------------------------------------

/// The state an item's file check produced (only rows that change are written).
#[derive(Debug, Clone)]
pub struct FileStateUpdate {
    pub id: Uuid,
    pub state: Option<&'static str>,
    pub since: Option<DateTime<Utc>>,
    pub checked: Option<DateTime<Utc>>,
    pub reason: Option<&'static str>,
}

pub async fn apply_file_states(pool: &PgPool, updates: &[FileStateUpdate]) -> Result<(), DbError> {
    if updates.is_empty() {
        return Ok(());
    }
    let ids: Vec<Uuid> = updates.iter().map(|u| u.id).collect();
    let states: Vec<Option<&str>> = updates.iter().map(|u| u.state).collect();
    let since: Vec<Option<DateTime<Utc>>> = updates.iter().map(|u| u.since).collect();
    let checked: Vec<Option<DateTime<Utc>>> = updates.iter().map(|u| u.checked).collect();
    let reasons: Vec<Option<&str>> = updates.iter().map(|u| u.reason).collect();
    sqlx::query(
        "UPDATE media_items m SET file_state = u.state, missing_since = u.since, missing_checked_at = u.checked, missing_reason = u.reason, \
           missing_snoozed_until = CASE WHEN u.state IS NULL THEN NULL ELSE m.missing_snoozed_until END \
         FROM UNNEST($1::uuid[], $2::text[], $3::timestamptz[], $4::timestamptz[], $5::text[]) AS u(id, state, since, checked, reason) \
         WHERE m.id = u.id",
    )
    .bind(&ids)
    .bind(&states)
    .bind(&since)
    .bind(&checked)
    .bind(&reasons)
    .execute(pool)
    .await?;
    Ok(())
}

/// The stored state of items (for the next check).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StoredState {
    pub id: Uuid,
    pub file_path: String,
    pub file_state: Option<String>,
    pub missing_since: Option<DateTime<Utc>>,
    pub missing_checked_at: Option<DateTime<Utc>>,
}

pub async fn stored_states(pool: &PgPool, library_id: Uuid) -> Result<Vec<StoredState>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, file_path, file_state, missing_since, missing_checked_at FROM media_items WHERE library_id = $1 AND item_type IN ('movie', 'episode', 'version')",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct MissingRow {
    pub id: Uuid,
    pub library_id: Uuid,
    pub library_name: String,
    pub item_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub file_path: String,
    pub file_size: Option<i64>,
    pub missing_since: Option<DateTime<Utc>>,
    pub missing_checked_at: Option<DateTime<Utc>>,
    pub missing_reason: Option<String>,
    pub missing_snoozed_until: Option<DateTime<Utc>>,
}

pub async fn missing(pool: &PgPool) -> Result<Vec<MissingRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT m.id, m.library_id, l.name AS library_name, m.item_type, m.title, m.year, m.season_number, m.episode_number, m.file_path, \
                m.file_size, m.missing_since, m.missing_checked_at, m.missing_reason, m.missing_snoozed_until \
         FROM media_items m JOIN libraries l ON l.id = m.library_id WHERE m.file_state = 'missing' \
         ORDER BY l.name, m.title, m.season_number NULLS FIRST, m.episode_number NULLS FIRST LIMIT 5000",
    )
    .fetch_all(pool)
    .await?)
}

/// How many missing files are not snoozed (the badge).
pub async fn missing_count(pool: &PgPool, now: DateTime<Utc>) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM media_items WHERE file_state = 'missing' AND (missing_snoozed_until IS NULL OR missing_snoozed_until < $1)")
        .bind(now)
        .fetch_one(pool)
        .await?)
}

pub async fn snooze(pool: &PgPool, ids: &[Uuid], until: DateTime<Utc>) -> Result<u64, DbError> {
    Ok(sqlx::query("UPDATE media_items SET missing_snoozed_until = $2 WHERE id = ANY($1) AND file_state = 'missing'")
        .bind(ids)
        .bind(until)
        .execute(pool)
        .await?
        .rows_affected())
}

/// Items missing since before `before` (automatic clean-up).
pub async fn missing_before(pool: &PgPool, before: DateTime<Utc>) -> Result<Vec<Uuid>, DbError> {
    Ok(sqlx::query_scalar("SELECT id FROM media_items WHERE file_state = 'missing' AND missing_since < $1 LIMIT 1000").bind(before).fetch_all(pool).await?)
}

/// A missing item and a newer item of the same library with the same size
/// (and length within a second): "this looks like the moved file".
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct RelinkCandidate {
    pub missing_id: Uuid,
    pub candidate_id: Uuid,
    pub candidate_path: String,
    pub candidate_title: String,
}

pub async fn relink_candidates(pool: &PgPool) -> Result<Vec<RelinkCandidate>, DbError> {
    Ok(sqlx::query_as(
        "SELECT m.id AS missing_id, c.id AS candidate_id, c.file_path AS candidate_path, c.title AS candidate_title \
         FROM media_items m JOIN media_items c ON c.library_id = m.library_id AND c.id <> m.id AND c.item_type = m.item_type \
           AND c.file_state IS NULL AND c.file_size = m.file_size AND m.file_size IS NOT NULL \
           AND (m.duration_seconds IS NULL OR c.duration_seconds IS NULL OR abs(c.duration_seconds - m.duration_seconds) < 1.0) \
           AND c.created_at >= COALESCE(m.missing_since, m.created_at) - interval '1 day' \
         WHERE m.file_state = 'missing' ORDER BY m.id, c.created_at DESC LIMIT 500",
    )
    .fetch_all(pool)
    .await?)
}

type RelinkRow = (Uuid, Uuid, Option<String>, String, Option<i64>, Option<DateTime<Utc>>);

/// Relink: the missing item takes the other item's file (its data, progress,
/// collections stay); the other item, a duplicate of that file, goes.
pub async fn relink(pool: &PgPool, missing_id: Uuid, candidate_id: Uuid) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    let pair: Vec<RelinkRow> = sqlx::query_as(
        "SELECT id, library_id, file_state, file_path, file_size, file_modified_at FROM media_items WHERE id = ANY($1) FOR UPDATE",
    )
    .bind([missing_id, candidate_id])
    .fetch_all(&mut *tx)
    .await?;
    let (Some(old), Some(new)) = (pair.iter().find(|p| p.0 == missing_id), pair.iter().find(|p| p.0 == candidate_id)) else {
        return Ok(false);
    };
    if old.1 != new.1 || old.2.as_deref() != Some("missing") {
        return Ok(false);
    }
    let (path, size, modified) = (new.3.clone(), new.4, new.5);
    sqlx::query("DELETE FROM media_items WHERE id = $1").bind(candidate_id).execute(&mut *tx).await?;
    sqlx::query(
        "UPDATE media_items SET file_path = $2, file_size = $3, file_modified_at = $4, file_state = NULL, missing_since = NULL, \
           missing_checked_at = NULL, missing_reason = NULL, missing_snoozed_until = NULL, probed_at = NULL WHERE id = $1",
    )
    .bind(missing_id)
    .bind(&path)
    .bind(size)
    .bind(modified)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

// ---- Changed files and fingerprints -------------------------------------------------------------

pub async fn set_fingerprint(pool: &PgPool, id: Uuid, fingerprint: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE media_items SET file_fingerprint = $2 WHERE id = $1").bind(id).bind(fingerprint).execute(pool).await?;
    Ok(())
}

/// Path, size and modification time of a library's items (before a scan saves).
pub async fn file_facts(pool: &PgPool, library_id: Uuid) -> Result<Vec<(Uuid, String, Option<i64>, Option<DateTime<Utc>>)>, DbError> {
    Ok(sqlx::query_as("SELECT id, file_path, file_size, file_modified_at FROM media_items WHERE library_id = $1")
        .bind(library_id)
        .fetch_all(pool)
        .await?)
}

/// After a file was replaced in place: stored artefacts of the old file go
/// (trickplay rows, chapters; the probe runs again from the scan).
pub async fn forget_derived(pool: &PgPool, ids: &[Uuid]) -> Result<(), DbError> {
    sqlx::query("DELETE FROM media_trickplay WHERE item_id = ANY($1)").bind(ids).execute(pool).await.ok();
    sqlx::query("UPDATE media_items SET file_fingerprint = NULL WHERE id = ANY($1)").bind(ids).execute(pool).await?;
    Ok(())
}

// ---- Scan exclusions ----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Exclusion {
    pub library_id: Uuid,
    pub library_name: String,
    pub file_path: String,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub created_by_name: String,
}

pub async fn exclusions(pool: &PgPool) -> Result<Vec<Exclusion>, DbError> {
    Ok(sqlx::query_as(
        "SELECT x.library_id, l.name AS library_name, x.file_path, x.title, x.created_at, x.created_by_name \
         FROM scan_exclusions x JOIN libraries l ON l.id = x.library_id ORDER BY x.created_at DESC LIMIT 5000",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn excluded_paths(pool: &PgPool, library_id: Uuid) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar("SELECT file_path FROM scan_exclusions WHERE library_id = $1").bind(library_id).fetch_all(pool).await?)
}

pub async fn remove_exclusion(pool: &PgPool, library_id: Uuid, file_path: &str) -> Result<u64, DbError> {
    Ok(sqlx::query("DELETE FROM scan_exclusions WHERE library_id = $1 AND file_path = $2").bind(library_id).bind(file_path).execute(pool).await?.rows_affected())
}

// ---- Flags for cards ----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ItemFlag {
    pub id: Uuid,
    /// The series card the item shows under (episodes), if any.
    pub series_item_id: Option<Uuid>,
    pub reuploaded_at: Option<DateTime<Utc>>,
    pub missing: bool,
}

/// Items with "Zreuploadowano" (newer than `since`) or missing (not snoozed).
pub async fn flags(pool: &PgPool, since: DateTime<Utc>) -> Result<Vec<ItemFlag>, DbError> {
    Ok(sqlx::query_as(
        "SELECT m.id, x.representative_item_id AS series_item_id, CASE WHEN m.reuploaded_at > $1 THEN m.reuploaded_at END AS reuploaded_at, \
                coalesce(m.file_state = 'missing', false) AS missing \
         FROM media_items m LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series x ON x.id = e.series_id \
         WHERE m.reuploaded_at > $1 OR m.file_state = 'missing' LIMIT 5000",
    )
    .bind(since)
    .fetch_all(pool)
    .await?)
}

/// One item's file status (detail pages).
#[derive(Debug, Clone, Default, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct FileStatus {
    pub file_state: Option<String>,
    pub missing_since: Option<DateTime<Utc>>,
    pub missing_reason: Option<String>,
    pub reuploaded_at: Option<DateTime<Utc>>,
    #[schema(value_type = Option<Object>)]
    pub reupload_change: Option<serde_json::Value>,
}

pub async fn file_status(pool: &PgPool, id: Uuid) -> Result<Option<FileStatus>, DbError> {
    Ok(sqlx::query_as("SELECT file_state, missing_since, missing_reason, reuploaded_at, reupload_change FROM media_items WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

/// A scan of the library is running (a removal waits for it).
pub async fn scan_running(pool: &PgPool, library_id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM scan_jobs WHERE library_id = $1 AND status = 'running')").bind(library_id).fetch_one(pool).await?)
}

/// Groups still waiting for a re-upload.
pub async fn waiting_groups(pool: &PgPool) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar("SELECT count(DISTINCT group_id) FROM reupload_expectations WHERE status = 'waiting'").fetch_one(pool).await?)
}
