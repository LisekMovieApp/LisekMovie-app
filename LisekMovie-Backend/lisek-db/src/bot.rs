//! Faza 52: what an API key may read (`/api/bot/*`). Every query takes the
//! key's [`Restrictions`]: a title, a count or a date of a library the key
//! does not see never leaves the database.
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::access::Restrictions;
use crate::{DbError, PgPool};

/// One title as bots and notifications show it: a film, a concert, an
/// episode (with its series), an album, an audiobook or an ebook.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Card {
    pub id: Uuid,
    pub library_id: Uuid,
    pub library: String,
    /// `movie`, `concert`, `episode`, `album`, `audiobook`, `ebook`.
    pub kind: String,
    /// Of an episode: the series' title.
    pub title: String,
    pub year: Option<i32>,
    /// The album's artist or the book's author.
    pub author: Option<String>,
    pub series_id: Option<Uuid>,
    /// The item whose poster stands for the series.
    pub series_item_id: Option<Uuid>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub end_episode: Option<i32>,
    pub episode_title: Option<String>,
    pub overview: Option<String>,
    pub genres: Vec<String>,
    pub rating: Option<f64>,
    pub age_rating: Option<i32>,
    pub duration_seconds: Option<f64>,
    pub file_path: Option<String>,
    pub created_at: DateTime<Utc>,
    pub reuploaded_at: Option<DateTime<Utc>>,
    pub reupload_change: Option<serde_json::Value>,
    /// Details from a metadata provider are there, or none will come.
    pub enriched: bool,
}

/// The cards of films, concerts and episodes. No restriction is applied:
/// the ids come from a query that did.
pub async fn video_cards<'e>(db: impl sqlx::PgExecutor<'e>, ids: &[Uuid]) -> Result<Vec<Card>, DbError> {
    Ok(sqlx::query_as(
        "SELECT m.id, m.library_id, l.name AS library, \
                CASE WHEN m.item_type = 'episode' THEN 'episode' WHEN l.library_type = 'concerts' THEN 'concert' ELSE 'movie' END AS kind, \
                COALESCE(s.title, m.title) AS title, CASE WHEN m.item_type = 'episode' THEN COALESCE(r.year, m.year) ELSE m.year END AS year, \
                NULLIF(m.metadata->'concert'->>'artist', '') AS author, \
                s.id AS series_id, COALESCE(r.id, CASE WHEN s.id IS NOT NULL THEN m.id END) AS series_item_id, \
                COALESCE(e.season_number, m.season_number) AS season, COALESCE(e.episode_number, m.episode_number) AS episode, \
                COALESCE(e.end_episode_number, m.end_episode_number) AS end_episode, \
                NULLIF(m.metadata->'provider_data'->'episode'->>'title', '') AS episode_title, \
                COALESCE(NULLIF(m.overview, ''), NULLIF(r.overview, '')) AS overview, \
                ARRAY(SELECT jsonb_array_elements_text(CASE \
                      WHEN jsonb_typeof(m.metadata->'provider_data'->'genres') = 'array' THEN m.metadata->'provider_data'->'genres' \
                      WHEN jsonb_typeof(r.metadata->'provider_data'->'genres') = 'array' THEN r.metadata->'provider_data'->'genres' \
                      WHEN jsonb_typeof(m.metadata->'genres') = 'array' THEN m.metadata->'genres' ELSE '[]'::jsonb END)) AS genres, \
                CASE WHEN jsonb_typeof(m.metadata->'provider_data'->'rating') = 'number' THEN (m.metadata->'provider_data'->>'rating')::float8 \
                     WHEN jsonb_typeof(r.metadata->'provider_data'->'rating') = 'number' THEN (r.metadata->'provider_data'->>'rating')::float8 END AS rating, \
                m.age_rating, m.duration_seconds, m.file_path, m.created_at, m.reuploaded_at, m.reupload_change, \
                (m.metadata ? 'provider' OR m.metadata_locked OR m.metadata_fallback OR l.library_type = 'concerts') AS enriched \
         FROM media_items m JOIN libraries l ON l.id = m.library_id \
         LEFT JOIN episodes e ON e.media_item_id = m.id LEFT JOIN series s ON s.id = e.series_id \
         LEFT JOIN media_items r ON r.id = s.representative_item_id \
         WHERE m.id = ANY($1) ORDER BY m.id",
    )
    .bind(ids)
    .fetch_all(db)
    .await?)
}

/// The cards of albums, audiobooks and ebooks, whatever their kind.
pub async fn shelf_cards<'e>(db: impl sqlx::PgExecutor<'e>, ids: &[Uuid]) -> Result<Vec<Card>, DbError> {
    Ok(sqlx::query_as(
        "SELECT x.id, x.library_id, l.name AS library, x.kind, x.title, x.year, x.author, NULL::uuid AS series_id, NULL::uuid AS series_item_id, \
                NULL::int AS season, NULL::int AS episode, NULL::int AS end_episode, NULL::text AS episode_title, x.overview, \
                CASE WHEN COALESCE(x.genre, '') = '' THEN '{}'::text[] ELSE ARRAY[x.genre] END AS genres, NULL::float8 AS rating, NULL::int AS age_rating, \
                x.duration AS duration_seconds, x.path AS file_path, x.created_at, NULL::timestamptz AS reuploaded_at, NULL::jsonb AS reupload_change, true AS enriched \
         FROM (SELECT a.id, a.library_id, 'album' AS kind, a.title, a.year, r.name AS author, NULL::text AS overview, a.genre, \
                      (SELECT sum(t.duration_seconds) FROM music_tracks t WHERE t.album_id = a.id) AS duration, \
                      (SELECT min(t.file_path) FROM music_tracks t WHERE t.album_id = a.id) AS path, a.created_at \
               FROM music_albums a JOIN music_artists r ON r.id = a.artist_id WHERE a.id = ANY($1) \
               UNION ALL \
               SELECT b.id, b.library_id, 'audiobook', b.title, b.year, b.author, b.description, b.genre, b.duration_seconds, b.source_path, b.created_at \
               FROM audiobooks b WHERE b.id = ANY($1) \
               UNION ALL \
               SELECT k.id, k.library_id, 'ebook', k.title, k.year, k.author, k.description, k.genre, NULL, \
                      (SELECT min(f.file_path) FROM ebook_files f WHERE f.ebook_id = k.id), k.created_at \
               FROM ebooks k WHERE k.id = ANY($1)) x JOIN libraries l ON l.id = x.library_id ORDER BY x.id",
    )
    .bind(ids)
    .fetch_all(db)
    .await?)
}

/// What is in one library, as far as the key sees.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct LibraryRow {
    pub id: Uuid,
    pub name: String,
    pub subtitle: Option<String>,
    pub kind: String,
    pub root_paths: Vec<String>,
    pub movies: i64,
    pub series: i64,
    pub episodes: i64,
    pub albums: i64,
    pub tracks: i64,
    pub audiobooks: i64,
    pub ebooks: i64,
    pub missing: i64,
    pub size_bytes: i64,
    pub duration_seconds: f64,
    pub scan_status: Option<String>,
    pub scan_finished_at: Option<DateTime<Utc>>,
    pub scan_files: Option<i32>,
    pub scan_failed_files: Option<i32>,
    pub scan_failed: Option<bool>,
}

pub async fn libraries(pool: &PgPool, access: &Restrictions) -> Result<Vec<LibraryRow>, DbError> {
    let (libs, age, unrated) = access.binds();
    Ok(sqlx::query_as(
        "SELECT l.id, l.name, l.subtitle, l.library_type AS kind, l.root_paths, \
                COALESCE(v.movies, 0) AS movies, COALESCE(v.series, 0) AS series, COALESCE(v.episodes, 0) AS episodes, \
                COALESCE(a.albums, 0) AS albums, COALESCE(t.tracks, 0) AS tracks, COALESCE(b.books, 0) AS audiobooks, COALESCE(k.books, 0) AS ebooks, \
                COALESCE(v.missing, 0) AS missing, \
                (COALESCE(v.size, 0) + COALESCE(t.size, 0) + COALESCE(b.size, 0) + COALESCE(k.size, 0))::bigint AS size_bytes, \
                (COALESCE(v.duration, 0) + COALESCE(t.duration, 0) + COALESCE(b.duration, 0))::float8 AS duration_seconds, \
                j.status AS scan_status, j.finished_at AS scan_finished_at, j.files_found AS scan_files, j.probe_failed AS scan_failed_files, (j.status = 'failed') AS scan_failed \
         FROM libraries l \
         LEFT JOIN LATERAL (SELECT count(*) FILTER (WHERE m.item_type = 'movie') AS movies, count(*) FILTER (WHERE m.item_type = 'episode') AS episodes, \
                                   count(DISTINCT e.series_id) AS series, count(*) FILTER (WHERE m.file_state = 'missing') AS missing, \
                                   sum(m.file_size) AS size, sum(m.duration_seconds) FILTER (WHERE m.item_type IN ('movie', 'episode')) AS duration \
                            FROM media_items m LEFT JOIN episodes e ON e.media_item_id = m.id \
                            WHERE m.library_id = l.id AND lisek_visible(m.library_id, m.age_rating, $1, $2, $3)) v ON true \
         LEFT JOIN LATERAL (SELECT count(*) AS albums FROM music_albums x WHERE x.library_id = l.id AND lisek_visible(x.library_id, NULL, $1, $2, $3)) a ON true \
         LEFT JOIN LATERAL (SELECT count(*) AS tracks, sum(x.file_size) AS size, sum(x.duration_seconds) AS duration FROM music_tracks x \
                            WHERE x.library_id = l.id AND lisek_visible(x.library_id, NULL, $1, $2, $3)) t ON true \
         LEFT JOIN LATERAL (SELECT count(*) AS books, sum(x.duration_seconds) AS duration, \
                                   sum((SELECT sum(f.file_size) FROM audiobook_files f WHERE f.book_id = x.id)) AS size FROM audiobooks x \
                            WHERE x.library_id = l.id AND lisek_visible(x.library_id, NULL, $1, $2, $3)) b ON true \
         LEFT JOIN LATERAL (SELECT count(*) AS books, sum((SELECT sum(f.file_size) FROM ebook_files f WHERE f.ebook_id = x.id)) AS size FROM ebooks x \
                            WHERE x.library_id = l.id AND lisek_visible(x.library_id, NULL, $1, $2, $3)) k ON true \
         LEFT JOIN LATERAL (SELECT status, finished_at, files_found, probe_failed FROM scan_jobs s \
                            WHERE s.library_id = l.id AND s.finished_at IS NOT NULL ORDER BY s.finished_at DESC LIMIT 1) j ON true \
         WHERE $1::uuid[] IS NULL OR l.id = ANY($1) ORDER BY l.sort_order, l.name",
    )
    .bind(libs)
    .bind(age)
    .bind(unrated)
    .fetch_all(pool)
    .await?)
}

/// `(id, name, folders)` of every library.
pub async fn library_folders(pool: &PgPool) -> Result<Vec<(Uuid, String, Vec<String>)>, DbError> {
    Ok(sqlx::query_as("SELECT id, name, root_paths FROM libraries ORDER BY sort_order, name").fetch_all(pool).await?)
}

/// What to list as recently added.
#[derive(Debug, Clone)]
pub struct RecentFilter {
    /// `movie`, `series`, `episode`, `concert`, `album`, `audiobook`, `ebook`.
    pub kinds: Option<Vec<String>>,
    pub libraries: Option<Vec<Uuid>>,
    pub since: DateTime<Utc>,
    /// Every episode on its own instead of a series and a day together.
    pub flat: bool,
    /// The last entry of the previous page.
    pub before: Option<(DateTime<Utc>, String)>,
    pub limit: i64,
}

/// One entry: a title, or the episodes of a series added on one day.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RecentEntry {
    pub kind: String,
    pub key: String,
    pub at: DateTime<Utc>,
    pub reuploaded: bool,
    /// At most 200 (newest first); `total` counts them all.
    pub ids: Vec<Uuid>,
    pub total: i64,
}

pub async fn recent(pool: &PgPool, access: &Restrictions, f: &RecentFilter) -> Result<Vec<RecentEntry>, DbError> {
    let (libs, age, unrated) = access.binds();
    Ok(sqlx::query_as(
        "WITH found AS ( \
            SELECT CASE WHEN m.item_type = 'episode' THEN CASE WHEN $7 OR e.series_id IS NULL THEN 'episode' ELSE 'series' END \
                        WHEN l.library_type = 'concerts' THEN 'concert' ELSE 'movie' END AS kind, \
                   m.id, e.series_id, m.reuploaded_at IS NOT NULL AS again, COALESCE(m.reuploaded_at, m.created_at) AS at \
            FROM media_items m JOIN libraries l ON l.id = m.library_id LEFT JOIN episodes e ON e.media_item_id = m.id \
            WHERE m.item_type IN ('movie', 'episode') AND m.file_state IS DISTINCT FROM 'missing' \
              AND lisek_visible(m.library_id, m.age_rating, $1, $2, $3) AND ($4::uuid[] IS NULL OR m.library_id = ANY($4)) \
              AND COALESCE(m.reuploaded_at, m.created_at) >= $5 \
            UNION ALL SELECT 'album', a.id, NULL, false, a.created_at FROM music_albums a \
              WHERE lisek_visible(a.library_id, NULL, $1, $2, $3) AND ($4::uuid[] IS NULL OR a.library_id = ANY($4)) AND a.created_at >= $5 \
            UNION ALL SELECT 'audiobook', a.id, NULL, false, a.created_at FROM audiobooks a \
              WHERE lisek_visible(a.library_id, NULL, $1, $2, $3) AND ($4::uuid[] IS NULL OR a.library_id = ANY($4)) AND a.created_at >= $5 \
            UNION ALL SELECT 'ebook', a.id, NULL, false, a.created_at FROM ebooks a \
              WHERE lisek_visible(a.library_id, NULL, $1, $2, $3) AND ($4::uuid[] IS NULL OR a.library_id = ANY($4)) AND a.created_at >= $5), \
         grouped AS ( \
            SELECT kind, again AS reuploaded, \
                   CASE WHEN kind = 'series' THEN 'series:' || series_id || ':' || (at AT TIME ZONE 'UTC')::date || CASE WHEN again THEN ':r' ELSE '' END \
                        ELSE kind || ':' || id END AS key, \
                   max(at) AS at, (array_agg(id ORDER BY at DESC, id))[1:200] AS ids, count(*) AS total \
            FROM found WHERE $6::text[] IS NULL OR kind = ANY($6) GROUP BY 1, 2, 3) \
         SELECT kind, key, at, reuploaded, ids, total FROM grouped \
         WHERE $8::timestamptz IS NULL OR (at, key COLLATE \"C\") < ($8, $9) \
         ORDER BY at DESC, key COLLATE \"C\" DESC LIMIT $10",
    )
    .bind(libs)
    .bind(age)
    .bind(unrated)
    .bind(f.libraries.as_deref())
    .bind(f.since)
    .bind(f.kinds.as_deref())
    .bind(f.flat)
    .bind(f.before.as_ref().map(|b| b.0))
    .bind(f.before.as_ref().map(|b| b.1.as_str()))
    .bind(f.limit)
    .fetch_all(pool)
    .await?)
}

/// One warning's example, with the numbers of its whole group.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct WarningRow {
    pub category: String,
    /// Within `library_issues`: the kind of problem.
    pub kind: Option<String>,
    pub info_only: bool,
    pub total: i64,
    pub first_seen_at: Option<DateTime<Utc>>,
    pub item_id: Option<Uuid>,
    pub library_id: Uuid,
    /// May be a file path (`from_path`) when no title is known.
    pub title: String,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub path: Option<String>,
    pub seen_at: DateTime<Utc>,
}

/// The warnings about the catalogue, at most `examples` titles each.
pub async fn warnings(pool: &PgPool, access: &Restrictions, examples: i64) -> Result<Vec<WarningRow>, DbError> {
    let (libs, age, unrated) = access.binds();
    Ok(sqlx::query_as(
        "WITH found AS ( \
            SELECT 'missing_files' AS category, NULL::text AS kind, false AS info, m.id AS item_id, m.library_id, m.title, m.season_number AS season, \
                   m.episode_number AS episode, m.file_path AS path, COALESCE(m.missing_since, m.updated_at) AS seen_at \
            FROM media_items m WHERE m.file_state = 'missing' AND lisek_visible(m.library_id, m.age_rating, $1, $2, $3) \
            UNION ALL \
            SELECT 'waiting_reuploads', NULL, true, NULL, r.library_id, r.title, r.season_number, r.episode_number, r.old_path, r.created_at \
            FROM reupload_expectations r WHERE r.status = 'waiting' AND r.expires_at > now() AND lisek_visible(r.library_id, NULL, $1, $2, $3) \
            UNION ALL \
            SELECT 'library_issues', i.kind, COALESCE(i.confidence, '') = 'info', i.item_id, i.library_id, COALESCE(m.title, i.title), m.season_number, m.episode_number, \
                   m.file_path, i.first_seen_at \
            FROM library_issues i LEFT JOIN media_items m ON m.id = i.item_id \
            WHERE i.status = 'open' AND lisek_visible(i.library_id, m.age_rating, $1, $2, $3) \
            UNION ALL \
            SELECT 'unrecognized', NULL, true, m.id, m.library_id, m.title, m.season_number, m.episode_number, m.file_path, m.created_at \
            FROM media_items m WHERE m.metadata_fallback AND lisek_visible(m.library_id, m.age_rating, $1, $2, $3) \
            UNION ALL \
            SELECT 'read_errors', NULL, false, m.id, m.library_id, m.title, m.season_number, m.episode_number, m.file_path, \
                   COALESCE(m.picture_error_at, m.probed_at, m.updated_at) \
            FROM media_items m WHERE (m.probe_error IS NOT NULL OR m.picture_error IS NOT NULL) AND m.file_state IS NULL \
                 AND lisek_visible(m.library_id, m.age_rating, $1, $2, $3)), \
         ranked AS (SELECT *, count(*) OVER w AS total, min(seen_at) OVER w AS first_seen_at, bool_and(info) OVER w AS info_only, \
                           row_number() OVER (PARTITION BY category, kind ORDER BY seen_at DESC, title, item_id) AS n \
                    FROM found WINDOW w AS (PARTITION BY category, kind)) \
         SELECT category, kind, info_only, total, first_seen_at, item_id, library_id, title, season, episode, path, seen_at \
         FROM ranked WHERE n <= GREATEST($4, 1) ORDER BY category, kind, n",
    )
    .bind(libs)
    .bind(age)
    .bind(unrated)
    .bind(examples)
    .fetch_all(pool)
    .await?)
}

/// One problem report as a key may see it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ReportRow {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub status: String,
    pub category: String,
    pub description: String,
    pub app: Option<String>,
    pub app_version: Option<String>,
    pub author: Option<String>,
    pub item_id: Option<Uuid>,
    pub item_title: Option<String>,
    pub library_id: Option<Uuid>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
}

#[derive(Debug, Clone, Default)]
pub struct ReportFilter {
    pub status: Option<String>,
    pub since: Option<DateTime<Utc>>,
    pub before: Option<(DateTime<Utc>, Uuid)>,
    pub limit: i64,
}

/// Problem reports, newest first. A key that does not see the whole
/// catalogue gets only the reports about titles it sees.
pub async fn reports(pool: &PgPool, access: &Restrictions, f: &ReportFilter) -> Result<Vec<ReportRow>, DbError> {
    let (libs, age, unrated) = access.binds();
    Ok(sqlx::query_as(
        "SELECT r.id, r.created_at, r.status, r.category, r.description, r.app, r.app_version, u.username AS author, \
                m.id AS item_id, m.title AS item_title, m.library_id, m.season_number AS season, m.episode_number AS episode \
         FROM bug_reports r LEFT JOIN users u ON u.id = r.user_id LEFT JOIN media_items m ON m.id = r.media_id \
         WHERE ($4 OR (m.id IS NOT NULL AND lisek_visible(m.library_id, m.age_rating, $1, $2, $3))) \
           AND ($5::text IS NULL OR r.status = $5) AND ($6::timestamptz IS NULL OR r.created_at >= $6) \
           AND ($7::timestamptz IS NULL OR (r.created_at, r.id) < ($7, $8)) \
         ORDER BY r.created_at DESC, r.id DESC LIMIT $9",
    )
    .bind(libs)
    .bind(age)
    .bind(unrated)
    .bind(access.browses_everything())
    .bind(f.status.as_deref())
    .bind(f.since)
    .bind(f.before.map(|b| b.0))
    .bind(f.before.map(|b| b.1))
    .bind(f.limit)
    .fetch_all(pool)
    .await?)
}

/// A picture a key may load: `item` (film, concert, episode), `album`,
/// `audiobook`, `ebook`.
pub async fn picture_allowed(pool: &PgPool, access: &Restrictions, kind: &str, id: Uuid) -> Result<bool, DbError> {
    let (libs, age, unrated) = access.binds();
    let sql = match kind {
        "item" => "SELECT EXISTS (SELECT 1 FROM media_items m WHERE m.id = $4 AND lisek_visible(m.library_id, m.age_rating, $1, $2, $3))",
        "album" => "SELECT EXISTS (SELECT 1 FROM music_albums m WHERE m.id = $4 AND lisek_visible(m.library_id, NULL, $1, $2, $3))",
        "audiobook" => "SELECT EXISTS (SELECT 1 FROM audiobooks m WHERE m.id = $4 AND lisek_visible(m.library_id, NULL, $1, $2, $3))",
        "ebook" => "SELECT EXISTS (SELECT 1 FROM ebooks m WHERE m.id = $4 AND lisek_visible(m.library_id, NULL, $1, $2, $3))",
        _ => return Ok(false),
    };
    Ok(sqlx::query_scalar(sql).bind(libs).bind(age).bind(unrated).bind(id).fetch_one(pool).await?)
}

// --- Games --------------------------------------------------------------------------------------------

/// The best score of a player who does not hide on one board.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ScoreRow {
    pub game: String,
    pub difficulty: String,
    pub mode: String,
    pub rank: i64,
    pub user_id: Uuid,
    pub username: String,
    pub score: i32,
    pub achieved_at: DateTime<Utc>,
}

const HIDDEN: &str = "COALESCE((gs.settings->>'hidden')::boolean, false)";

/// The boards of every enabled game with a leaderboard (or one game, level,
/// mode): the best score of each player, at most `limit` each.
pub async fn boards(
    pool: &PgPool,
    game: Option<&str>,
    difficulty: Option<&str>,
    mode: Option<&str>,
    since: Option<DateTime<Utc>>,
    limit: i64,
) -> Result<Vec<ScoreRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH best AS (SELECT DISTINCT ON (s.game_key, s.difficulty, s.mode, s.user_id) s.game_key, s.difficulty, s.mode, s.user_id, s.score, s.achieved_at \
                       FROM game_scores s JOIN games g ON g.game_key = s.game_key AND g.enabled AND g.leaderboard_enabled \
                       LEFT JOIN game_user_settings gs ON gs.user_id = s.user_id \
                       WHERE s.removed_at IS NULL AND NOT {HIDDEN} AND ($1::text IS NULL OR s.game_key = $1) \
                         AND ($2::text IS NULL OR s.difficulty = $2) AND ($3::text IS NULL OR s.mode = $3) \
                         AND ($4::timestamptz IS NULL OR s.achieved_at >= $4) \
                       ORDER BY s.game_key, s.difficulty, s.mode, s.user_id, s.score DESC, s.achieved_at), \
              ranked AS (SELECT *, rank() OVER (PARTITION BY game_key, difficulty, mode ORDER BY score DESC, achieved_at) AS rank FROM best) \
         SELECT r.game_key AS game, r.difficulty, r.mode, r.rank, r.user_id, u.username, r.score, r.achieved_at \
         FROM ranked r JOIN users u ON u.id = r.user_id WHERE r.rank <= $5 ORDER BY r.game_key, r.mode, r.difficulty, r.rank, u.username"
    )))
    .bind(game)
    .bind(difficulty)
    .bind(mode)
    .bind(since)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// Numbers of one game; players who hide are counted, never named.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct GameTotals {
    pub game: String,
    pub name: String,
    pub players: i64,
    pub runs: i64,
    pub seconds: i64,
    pub runs_30d: i64,
    pub players_30d: i64,
}

pub async fn game_totals(pool: &PgPool) -> Result<Vec<GameTotals>, DbError> {
    Ok(sqlx::query_as(
        "SELECT g.game_key AS game, g.name, count(DISTINCT d.user_id) AS players, COALESCE(sum(d.runs), 0)::bigint AS runs, \
                COALESCE(sum(d.seconds), 0)::bigint AS seconds, COALESCE(sum(d.runs) FILTER (WHERE d.day > current_date - 30), 0)::bigint AS runs_30d, \
                count(DISTINCT d.user_id) FILTER (WHERE d.day > current_date - 30) AS players_30d \
         FROM games g LEFT JOIN game_stats_daily d ON d.game_key = g.game_key WHERE g.enabled GROUP BY g.game_key, g.name, g.sort_order ORDER BY g.sort_order, g.game_key",
    )
    .fetch_all(pool)
    .await?)
}

/// Players of any enabled game.
pub async fn game_players(pool: &PgPool) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar("SELECT count(DISTINCT d.user_id) FROM game_stats_daily d JOIN games g ON g.game_key = d.game_key AND g.enabled").fetch_one(pool).await?)
}

/// `(achievement, user, username, when)` of the newest unlocks among
/// `keys`, without players who hide and without back-dated ones.
pub async fn unlocks(pool: &PgPool, keys: &[String], limit: i64) -> Result<Vec<(String, Uuid, String, DateTime<Utc>)>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT a.achievement, a.user_id, u.username, a.unlocked_at FROM game_achievements a JOIN users u ON u.id = a.user_id \
         LEFT JOIN game_user_settings gs ON gs.user_id = a.user_id \
         WHERE a.achievement = ANY($1) AND a.source = 'game' AND NOT {HIDDEN} ORDER BY a.unlocked_at DESC, a.achievement LIMIT $2"
    )))
    .bind(keys)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}
