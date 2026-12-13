//! Content: rankings per category, abandoned titles, completion, genres
//! and years, titles nobody watched, and one title's details.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::{Filter, bind_filter, image_sql, items_source, sql, subtitle_sql, title_sql};
use crate::{DbError, PgPool};

/// What a ranking ranks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Movies,
    Series,
    Episodes,
    Concerts,
    Tracks,
    Albums,
    Artists,
    Audiobooks,
    Ebooks,
    Channels,
}

impl Category {
    pub const ALL: [Category; 10] = [
        Category::Movies,
        Category::Series,
        Category::Episodes,
        Category::Concerts,
        Category::Tracks,
        Category::Albums,
        Category::Artists,
        Category::Audiobooks,
        Category::Ebooks,
        Category::Channels,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movies => "movies",
            Self::Series => "series",
            Self::Episodes => "episodes",
            Self::Concerts => "concerts",
            Self::Tracks => "tracks",
            Self::Albums => "albums",
            Self::Artists => "artists",
            Self::Audiobooks => "audiobooks",
            Self::Ebooks => "ebooks",
            Self::Channels => "channels",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }

    /// (kinds, key column of the item rows, is it the group).
    fn spec(self) -> (&'static str, &'static str, bool) {
        match self {
            Self::Movies => ("('movie')", "d.subject_id", false),
            Self::Series => ("('episode')", "d.group_id", true),
            Self::Episodes => ("('episode')", "d.subject_id", false),
            Self::Concerts => ("('concert')", "d.subject_id", false),
            Self::Tracks => ("('music')", "d.subject_id", false),
            Self::Albums => ("('music')", "d.group_id", true),
            Self::Artists => (
                "('music')",
                "(SELECT t.artist_id FROM music_tracks t WHERE t.id = d.subject_id)",
                true,
            ),
            Self::Audiobooks => ("('audiobook')", "d.subject_id", false),
            Self::Ebooks => ("('ebook')", "d.subject_id", false),
            Self::Channels => ("('tv', 'iptv')", "d.subject_id", false),
        }
    }
}

/// A title in a ranking.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Ranked {
    /// The film / episode / series / track / album / artist / book / channel.
    pub id: Uuid,
    /// Kind of the sessions (`movie`, `episode`, `music`, `tv`, ...).
    pub kind: String,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub image: Option<String>,
    pub seconds: f64,
    pub sessions: i64,
    pub plays: i64,
    /// Different accounts.
    pub users: i64,
    pub completed: i64,
    pub abandoned: i64,
    pub last_at: DateTime<Utc>,
}

/// How a ranking is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Seconds,
    Plays,
    /// Most abandoned (at least 2 sessions), by the abandoned share.
    Abandoned,
    /// Longest average session.
    AverageSeconds,
}

pub async fn ranking(
    pool: &PgPool,
    f: &Filter,
    category: Category,
    order: Order,
    limit: i64,
) -> Result<Vec<Ranked>, DbError> {
    let (kinds, key, group) = category.spec();
    let (title, subtitle, image) = if category == Category::Artists {
        (
            "(SELECT r.name FROM music_artists r WHERE r.id = x.id)".to_owned(),
            "NULL::text".to_owned(),
            "(SELECT '/api/music/albums/' || a.id || '/cover' FROM music_albums a WHERE a.artist_id = x.id ORDER BY a.year DESC NULLS LAST LIMIT 1)".to_owned(),
        )
    } else {
        (
            title_sql("x.kind", "x.id", group),
            subtitle_sql("x.kind", "x.id", group),
            image_sql("x.kind", "x.id", group),
        )
    };
    let (having, order_by) = match order {
        Order::Seconds => ("", "x.seconds DESC, x.plays DESC"),
        Order::Plays => ("", "x.plays DESC, x.seconds DESC"),
        Order::Abandoned => (
            "HAVING sum(d.sessions) >= 2 AND sum(d.abandoned) > 0",
            "x.abandoned::float8 / GREATEST(x.sessions, 1) DESC, x.abandoned DESC",
        ),
        Order::AverageSeconds => (
            "HAVING sum(d.plays) > 0",
            "x.seconds / GREATEST(x.sessions, 1) DESC",
        ),
    };
    let q = sql(format!(
        "SELECT x.id, x.kind, {title} AS title, {subtitle} AS subtitle, {image} AS image, x.seconds, x.sessions, x.plays, \
                x.users, x.completed, x.abandoned, x.last_at \
         FROM (SELECT {key} AS id, min(d.kind) AS kind, sum(d.seconds)::float8 AS seconds, sum(d.sessions)::int8 AS sessions, \
                      sum(d.plays)::int8 AS plays, count(DISTINCT d.user_id) AS users, sum(d.completed)::int8 AS completed, \
                      sum(d.abandoned)::int8 AS abandoned, max(d.last_at) AS last_at \
               FROM ({}) d WHERE d.kind IN {kinds} GROUP BY 1 {having}) x \
         WHERE x.id IS NOT NULL ORDER BY {order_by}, x.id LIMIT $13",
        items_source(f)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Ranked>(q), f).bind(limit).fetch_all(pool).await?)
}

/// Completion per kind: sessions and how many reached the end.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Completion {
    pub kind: String,
    pub sessions: i64,
    pub plays: i64,
    pub completed: i64,
    pub abandoned: i64,
}

pub async fn completion(pool: &PgPool, f: &Filter) -> Result<Vec<Completion>, DbError> {
    let q = sql(format!(
        "SELECT d.kind, sum(d.sessions)::int8 AS sessions, sum(d.plays)::int8 AS plays, sum(d.completed)::int8 AS completed, \
                sum(d.abandoned)::int8 AS abandoned FROM ({}) d GROUP BY 1 ORDER BY 2 DESC",
        items_source(f)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Completion>(q), f).fetch_all(pool).await?)
}

/// A genre or a year with the time spent on it.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Share {
    pub key: String,
    pub seconds: f64,
    pub titles: i64,
}

/// Genres of what was watched / heard / read (a title with several
/// genres counts in each).
pub async fn genres(pool: &PgPool, f: &Filter, limit: i64) -> Result<Vec<Share>, DbError> {
    let q = sql(format!(
        "SELECT g.genre AS key, sum(d.seconds)::float8 AS seconds, count(DISTINCT d.subject_id) AS titles \
         FROM ({}) d \
         CROSS JOIN LATERAL ( \
             SELECT jsonb_array_elements_text(CASE WHEN jsonb_typeof(m.metadata->'provider_data'->'genres') = 'array' \
                    THEN m.metadata->'provider_data'->'genres' ELSE '[]'::jsonb END) AS genre \
             FROM media_items m WHERE d.kind IN ('movie', 'episode', 'concert') \
               AND m.id = CASE WHEN d.kind = 'episode' THEN COALESCE((SELECT x.representative_item_id FROM series x WHERE x.id = d.group_id), d.subject_id) ELSE d.subject_id END \
             UNION ALL SELECT t.genre FROM music_tracks t WHERE d.kind = 'music' AND t.id = d.subject_id AND t.genre IS NOT NULL \
             UNION ALL SELECT b.genre FROM audiobooks b WHERE d.kind = 'audiobook' AND b.id = d.subject_id AND b.genre IS NOT NULL \
             UNION ALL SELECT b.genre FROM ebooks b WHERE d.kind = 'ebook' AND b.id = d.subject_id AND b.genre IS NOT NULL) g \
         WHERE g.genre <> '' GROUP BY 1 ORDER BY 2 DESC LIMIT $13",
        items_source(f)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Share>(q), f).bind(limit).fetch_all(pool).await?)
}

/// Release years (decade-agnostic, one row per year).
pub async fn years(pool: &PgPool, f: &Filter) -> Result<Vec<Share>, DbError> {
    let q = sql(format!(
        "SELECT y.year::text AS key, sum(d.seconds)::float8 AS seconds, count(DISTINCT d.subject_id) AS titles \
         FROM ({}) d \
         CROSS JOIN LATERAL (SELECT CASE \
             WHEN d.kind IN ('movie', 'episode', 'concert') THEN (SELECT m.year FROM media_items m WHERE m.id = d.subject_id) \
             WHEN d.kind = 'music' THEN (SELECT t.year FROM music_tracks t WHERE t.id = d.subject_id) \
             WHEN d.kind = 'audiobook' THEN (SELECT b.year FROM audiobooks b WHERE b.id = d.subject_id) \
             WHEN d.kind = 'ebook' THEN (SELECT b.year FROM ebooks b WHERE b.id = d.subject_id) END AS year) y \
         WHERE y.year BETWEEN 1800 AND 2200 GROUP BY y.year ORDER BY y.year",
        items_source(f)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Share>(q), f).fetch_all(pool).await?)
}

/// Titles in the selected libraries nobody ever played.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Unwatched {
    pub id: Uuid,
    pub kind: String,
    pub title: String,
    pub library_id: Uuid,
    pub added_at: DateTime<Utc>,
    pub image: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct UnwatchedSummary {
    /// How many titles of each kind were never played.
    pub counts: Vec<super::Breakdown>,
    /// The oldest ones first.
    pub oldest: Vec<Unwatched>,
}

/// Never played (in any period): films, series, concerts, albums,
/// audiobooks and e-books of the selected libraries.
pub async fn unwatched(pool: &PgPool, libraries: &[Uuid], limit: i64) -> Result<UnwatchedSummary, DbError> {
    let base = "WITH t AS ( \
        SELECT m.id, CASE WHEN l.library_type = 'concerts' THEN 'concert' ELSE 'movie' END AS kind, m.title, m.library_id, m.created_at AS added_at, \
               '/api/media/' || m.id || '/poster' AS image \
        FROM media_items m JOIN libraries l ON l.id = m.library_id WHERE m.item_type = 'movie' \
          AND NOT EXISTS (SELECT 1 FROM stats_daily_items d WHERE d.subject_id = m.id) \
          AND NOT EXISTS (SELECT 1 FROM playback_sessions p WHERE p.item_id = m.id AND p.watched_seconds > 0) \
        UNION ALL \
        SELECT x.id, 'episode', x.title, x.library_id, x.created_at, '/api/media/' || x.representative_item_id || '/poster' \
        FROM series x WHERE NOT EXISTS (SELECT 1 FROM stats_daily_items d WHERE d.group_id = x.id) \
          AND NOT EXISTS (SELECT 1 FROM episodes e JOIN playback_sessions p ON p.item_id = e.media_item_id WHERE e.series_id = x.id AND p.watched_seconds > 0) \
        UNION ALL \
        SELECT a.id, 'music', a.title, a.library_id, a.created_at, '/api/music/albums/' || a.id || '/cover' \
        FROM music_albums a WHERE NOT EXISTS (SELECT 1 FROM stats_daily_items d WHERE d.group_id = a.id) \
          AND NOT EXISTS (SELECT 1 FROM activity_sessions s WHERE s.group_id = a.id AND s.active_seconds > 0) \
        UNION ALL \
        SELECT b.id, 'audiobook', b.title, b.library_id, b.created_at, '/api/audiobooks/books/' || b.id || '/cover' \
        FROM audiobooks b WHERE NOT EXISTS (SELECT 1 FROM stats_daily_items d WHERE d.subject_id = b.id) \
          AND NOT EXISTS (SELECT 1 FROM activity_sessions s WHERE s.subject_id = b.id AND s.active_seconds > 0) \
          AND NOT EXISTS (SELECT 1 FROM audiobook_progress p WHERE p.book_id = b.id AND p.position_seconds > 0) \
        UNION ALL \
        SELECT b.id, 'ebook', b.title, b.library_id, b.created_at, '/api/ebooks/books/' || b.id || '/cover' \
        FROM ebooks b WHERE NOT EXISTS (SELECT 1 FROM stats_daily_items d WHERE d.subject_id = b.id) \
          AND NOT EXISTS (SELECT 1 FROM activity_sessions s WHERE s.subject_id = b.id AND s.active_seconds > 0) \
          AND NOT EXISTS (SELECT 1 FROM ebook_progress p WHERE p.ebook_id = b.id AND p.fraction > 0)) ";
    let scope = "WHERE cardinality($1::uuid[]) = 0 OR t.library_id = ANY($1)";
    let counts: Vec<super::Breakdown> = sqlx::query_as(sql(format!(
        "{base} SELECT t.kind AS key, 0::float8 AS seconds, count(*) AS sessions, 0::int8 AS users FROM t {scope} GROUP BY 1 ORDER BY 3 DESC"
    )))
    .bind(libraries)
    .fetch_all(pool)
    .await?;
    let oldest: Vec<Unwatched> = sqlx::query_as(sql(format!(
        "{base} SELECT t.id, t.kind, t.title, t.library_id, t.added_at, t.image FROM t {scope} ORDER BY t.added_at, t.title LIMIT $2"
    )))
    .bind(libraries)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(UnwatchedSummary { counts, oldest })
}

/// One title's details: its activity over time, who and how.
#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct ItemDetail {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub image: Option<String>,
    pub days: Vec<ItemDay>,
    pub viewers: Vec<ItemViewer>,
    pub sessions: Vec<ItemSession>,
    /// Abandoned sessions per tenth of the title (index 0: 0–10 %).
    pub dropoff: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ItemDay {
    pub day: NaiveDate,
    pub seconds: f64,
    pub sessions: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ItemViewer {
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub seconds: f64,
    pub sessions: i64,
    pub completed: i64,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ItemSession {
    pub id: Uuid,
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub kind: String,
    pub subject_id: Uuid,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub started_at: DateTime<Utc>,
    pub active_seconds: f64,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    /// `completed`, `watching` or `abandoned`.
    pub outcome: String,
    pub platform: String,
    pub device_type: String,
    pub browser: Option<String>,
    pub play_method: String,
}

/// `id` is a subject, or a group (series, album, artist: `category`).
pub async fn item(pool: &PgPool, f: &Filter, category: Category, id: Uuid) -> Result<ItemDetail, DbError> {
    let (kinds, key, group) = category.spec();
    let key_raw = key.replace("d.", "s.");
    let (title, subtitle, image) = if category == Category::Artists {
        (
            "(SELECT r.name FROM music_artists r WHERE r.id = $13)".to_owned(),
            "NULL::text".to_owned(),
            "(SELECT '/api/music/albums/' || a.id || '/cover' FROM music_albums a WHERE a.artist_id = $13 ORDER BY a.year DESC NULLS LAST LIMIT 1)".to_owned(),
        )
    } else {
        let kind = match category {
            Category::Movies => "'movie'",
            Category::Series | Category::Episodes => "'episode'",
            Category::Concerts => "'concert'",
            Category::Tracks | Category::Albums => "'music'",
            Category::Audiobooks => "'audiobook'",
            Category::Ebooks => "'ebook'",
            Category::Channels => "(SELECT CASE WHEN EXISTS (SELECT 1 FROM tv_channels c WHERE c.id = $13) THEN 'tv' ELSE 'iptv' END)",
            Category::Artists => unreachable!(),
        };
        (title_sql(kind, "$13", group), subtitle_sql(kind, "$13", group), image_sql(kind, "$13", group))
    };
    let head: (Option<String>, Option<String>, Option<String>) = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT {title}, {subtitle}, {image} WHERE $1::timestamptz IS NOT NULL AND $2::timestamptz IS NOT NULL \
               AND cardinality($3::uuid[]) >= 0 AND cardinality($4::uuid[]) >= 0 AND $5::bool IS NOT NULL \
               AND cardinality($6::text[]) >= 0 AND cardinality($7::text[]) >= 0 AND cardinality($8::text[]) >= 0 \
               AND cardinality($9::text[]) >= 0 AND cardinality($10::text[]) >= 0 AND $11::text IS NOT NULL AND cardinality($12::text[]) >= 0"
        ))),
        f
    )
    .bind(id)
    .fetch_optional(pool)
    .await?
    .unwrap_or((None, None, None));
    let raw = format!(
        "FROM stat_sessions s WHERE {} AND s.kind IN {kinds} AND {key_raw} = $13",
        super::where_raw()
    );
    let days: Vec<ItemDay> = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT (s.started_at AT TIME ZONE $11::text)::date AS day, sum(s.active_seconds)::float8 AS seconds, count(*) AS sessions {raw} GROUP BY 1 ORDER BY 1"
        ))),
        f
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    let viewers: Vec<ItemViewer> = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT s.user_id, u.username, u.avatar_version, sum(s.active_seconds)::float8 AS seconds, count(*) AS sessions, \
                    count(*) FILTER (WHERE s.completed) AS completed, max(s.last_heartbeat_at) AS last_at \
             {} GROUP BY s.user_id, u.username, u.avatar_version ORDER BY 4 DESC LIMIT 100",
            raw.replace("FROM stat_sessions s", "FROM stat_sessions s JOIN users u ON u.id = s.user_id")
        ))),
        f
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    let sessions = session_rows(pool, f, &format!("s.kind IN {kinds} AND {key_raw} = $13"), Some(id), 50).await?;
    let buckets: Vec<(i32, i64)> = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT LEAST(9, GREATEST(0, floor(s.position_seconds / s.duration_seconds * 10)))::int, count(*) \
             {raw} AND {} AND s.duration_seconds > 0 GROUP BY 1",
            super::ABANDONED_RAW
        ))),
        f
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    let mut dropoff = vec![0i64; 10];
    for (bucket, count) in buckets {
        if let Some(slot) = usize::try_from(bucket).ok().and_then(|b| dropoff.get_mut(b)) {
            *slot = count;
        }
    }
    Ok(ItemDetail { title: head.0, subtitle: head.1, image: head.2, days, viewers, sessions, dropoff })
}

/// Sessions of the filter (newest first), narrowed by `extra` (SQL over
/// `s`, may use `$13` = `param`).
pub async fn session_rows(
    pool: &PgPool,
    f: &Filter,
    extra: &str,
    param: Option<Uuid>,
    limit: i64,
) -> Result<Vec<ItemSession>, DbError> {
    let q = sql(format!(
        "SELECT s.id, s.user_id, u.username, u.avatar_version, s.kind, s.subject_id, {} AS title, {} AS subtitle, s.started_at, \
                s.active_seconds, s.position_seconds, s.duration_seconds, \
                CASE WHEN s.completed THEN 'completed' WHEN {} THEN 'abandoned' ELSE 'watching' END AS outcome, \
                s.platform, s.device_type, s.browser, s.play_method \
         FROM stat_sessions s JOIN users u ON u.id = s.user_id \
         WHERE {} AND {extra} AND ($13::uuid IS NOT NULL OR $13::uuid IS NULL) \
         ORDER BY s.started_at DESC, s.id LIMIT $14",
        title_sql("s.kind", "s.subject_id", false),
        subtitle_sql("s.kind", "s.subject_id", false),
        super::ABANDONED_RAW,
        super::where_raw()
    ));
    Ok(bind_filter!(sqlx::query_as::<_, ItemSession>(q), f).bind(param).bind(limit).fetch_all(pool).await?)
}

/// Rounds of the browser games in the range (from the saved scores).
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct GameRounds {
    pub game_key: String,
    pub name: String,
    pub rounds: i64,
    pub players: i64,
    pub best: i32,
}

pub async fn games(pool: &PgPool, f: &Filter) -> Result<Vec<GameRounds>, DbError> {
    Ok(sqlx::query_as(
        "SELECT g.game_key, g.name, count(s.id) AS rounds, count(DISTINCT s.user_id) AS players, COALESCE(max(s.score), 0) AS best \
         FROM games g JOIN game_scores s ON s.game_key = g.game_key \
         WHERE s.achieved_at >= $1 AND s.achieved_at < $2 AND (cardinality($3::uuid[]) = 0 OR s.user_id = ANY($3)) \
         GROUP BY g.game_key, g.name ORDER BY 3 DESC",
    )
    .bind(f.from)
    .bind(f.to)
    .bind(&f.users)
    .fetch_all(pool)
    .await?)
}
