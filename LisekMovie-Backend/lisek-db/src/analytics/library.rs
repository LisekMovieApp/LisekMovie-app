//! Libraries and the server: what each library holds (counted in the
//! table of its type), sizes and lengths, formats and codecs, recent
//! scans, what needs attention.

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::Breakdown;
use crate::{DbError, PgPool};

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct LibraryRow {
    pub id: Uuid,
    pub name: String,
    pub library_type: String,
    pub subtitle: Option<String>,
    /// Films / episodes / concerts, tracks, audiobooks, e-books, channels.
    pub items: i64,
    /// Series (TV shows), albums (music).
    pub groups: i64,
    /// Artists (music), authors (books).
    pub people: i64,
    pub size_bytes: i64,
    pub duration_seconds: f64,
}

/// Every library with its counts, from the table of its type.
pub async fn libraries(pool: &PgPool) -> Result<Vec<LibraryRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT l.id, l.name, l.library_type, l.subtitle, c.items, c.groups, c.people, c.size_bytes, c.duration_seconds \
         FROM libraries l CROSS JOIN LATERAL ( \
           SELECT \
             CASE l.library_type \
               WHEN 'music' THEN (SELECT count(*) FROM music_tracks t WHERE t.library_id = l.id) \
               WHEN 'audiobooks' THEN (SELECT count(*) FROM audiobooks b WHERE b.library_id = l.id) \
               WHEN 'ebooks' THEN (SELECT count(*) FROM ebooks b WHERE b.library_id = l.id) \
               WHEN 'live_tv' THEN (SELECT count(*) FROM live_channels c WHERE c.library_id = l.id) \
               ELSE (SELECT count(*) FROM media_items m WHERE m.library_id = l.id AND m.item_type IN ('movie', 'episode')) END AS items, \
             CASE l.library_type \
               WHEN 'music' THEN (SELECT count(*) FROM music_albums a WHERE a.library_id = l.id) \
               WHEN 'tv_shows' THEN (SELECT count(*) FROM series x WHERE x.library_id = l.id) \
               ELSE 0 END::int8 AS groups, \
             CASE l.library_type \
               WHEN 'music' THEN (SELECT count(*) FROM music_artists r WHERE r.library_id = l.id) \
               WHEN 'audiobooks' THEN (SELECT count(DISTINCT b.author) FROM audiobooks b WHERE b.library_id = l.id) \
               WHEN 'ebooks' THEN (SELECT count(DISTINCT b.author) FROM ebooks b WHERE b.library_id = l.id) \
               ELSE 0 END::int8 AS people, \
             COALESCE(CASE l.library_type \
               WHEN 'music' THEN (SELECT sum(t.file_size) FROM music_tracks t WHERE t.library_id = l.id) \
               WHEN 'audiobooks' THEN (SELECT sum(f.file_size) FROM audiobook_files f JOIN audiobooks b ON b.id = f.book_id WHERE b.library_id = l.id) \
               WHEN 'ebooks' THEN (SELECT sum(f.file_size) FROM ebook_files f JOIN ebooks b ON b.id = f.ebook_id WHERE b.library_id = l.id) \
               WHEN 'live_tv' THEN 0 \
               ELSE (SELECT sum(m.file_size) FROM media_items m WHERE m.library_id = l.id) END, 0)::int8 AS size_bytes, \
             COALESCE(CASE l.library_type \
               WHEN 'music' THEN (SELECT sum(t.duration_seconds) FROM music_tracks t WHERE t.library_id = l.id) \
               WHEN 'audiobooks' THEN (SELECT sum(b.duration_seconds) FROM audiobooks b WHERE b.library_id = l.id) \
               WHEN 'ebooks' THEN 0 WHEN 'live_tv' THEN 0 \
               ELSE (SELECT sum(m.duration_seconds) FROM media_items m WHERE m.library_id = l.id AND m.item_type IN ('movie', 'episode')) END, 0)::float8 AS duration_seconds \
         ) c ORDER BY l.sort_order, l.name",
    )
    .fetch_all(pool)
    .await?)
}

/// Formats in the libraries: video resolution, video and audio codecs,
/// containers, music codecs, e-book formats (`key` prefixed by the group).
/// From the counts kept after a scan (Faza 49); a library that changed
/// since is counted now.
pub async fn formats(pool: &PgPool, libraries: &[Uuid]) -> Result<Vec<Breakdown>, DbError> {
    let stale: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM libraries WHERE formats_at IS NULL AND (cardinality($1::uuid[]) = 0 OR id = ANY($1))")
        .bind(libraries)
        .fetch_all(pool)
        .await?;
    for library in stale {
        count_formats(pool, library).await?;
    }
    Ok(sqlx::query_as(
        "SELECT key, 0::float8 AS seconds, sum(items)::int8 AS sessions, 0::int8 AS users FROM library_format_counts \
         WHERE cardinality($1::uuid[]) = 0 OR library_id = ANY($1) GROUP BY key ORDER BY key",
    )
    .bind(libraries)
    .fetch_all(pool)
    .await?)
}

/// Counts a library's formats and keeps them.
pub async fn count_formats(pool: &PgPool, library: Uuid) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    // One count at a time; a library deleted meanwhile has nothing to keep.
    if sqlx::query("UPDATE libraries SET formats_at = now() WHERE id = $1").bind(library).execute(&mut *tx).await?.rows_affected() == 0 {
        return Ok(());
    }
    sqlx::query("DELETE FROM library_format_counts WHERE library_id = $1").bind(library).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO library_format_counts (library_id, key, items) SELECT $1, key, count(*) FROM ( \
           SELECT 'resolution:' || CASE WHEN s.height IS NULL THEN 'unknown' WHEN s.height >= 2000 THEN '4k' WHEN s.height >= 1000 THEN '1080p' \
                  WHEN s.height >= 700 THEN '720p' WHEN s.height >= 560 THEN '576p' ELSE 'sd' END AS key \
             FROM media_items m JOIN LATERAL (SELECT st.height FROM media_streams st WHERE st.media_item_id = m.id AND st.stream_type = 'video' \
                  ORDER BY st.is_default DESC, st.stream_index LIMIT 1) s ON true \
             WHERE m.library_id = $1 AND m.item_type IN ('movie', 'episode') \
           UNION ALL SELECT 'video_codec:' || COALESCE(st.codec, 'unknown') FROM media_items m \
             JOIN media_streams st ON st.media_item_id = m.id AND st.stream_type = 'video' \
             WHERE m.library_id = $1 AND m.item_type IN ('movie', 'episode') \
           UNION ALL SELECT 'audio_codec:' || COALESCE(st.codec, 'unknown') FROM media_items m \
             JOIN LATERAL (SELECT x.codec FROM media_streams x WHERE x.media_item_id = m.id AND x.stream_type = 'audio' \
                  ORDER BY x.is_default DESC, x.stream_index LIMIT 1) st ON true \
             WHERE m.library_id = $1 AND m.item_type IN ('movie', 'episode') \
           UNION ALL SELECT 'container:' || COALESCE(m.container, 'unknown') FROM media_items m \
             WHERE m.library_id = $1 AND m.item_type IN ('movie', 'episode') \
           UNION ALL SELECT 'music_codec:' || COALESCE(t.codec, 'unknown') FROM music_tracks t WHERE t.library_id = $1 \
           UNION ALL SELECT 'ebook_format:' || f.format FROM ebook_files f JOIN ebooks b ON b.id = f.ebook_id WHERE b.library_id = $1 \
           UNION ALL SELECT 'audiobook_codec:' || COALESCE(f.codec, 'unknown') FROM audiobook_files f JOIN audiobooks b ON b.id = f.book_id \
             WHERE b.library_id = $1 \
         ) k GROUP BY key",
    )
    .bind(library)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Files of these libraries came or went outside a scan.
pub async fn forget_formats(pool: &PgPool, libraries: &[Uuid]) -> Result<(), DbError> {
    sqlx::query("UPDATE libraries SET formats_at = NULL WHERE id = ANY($1)").bind(libraries).execute(pool).await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ScanRow {
    pub id: Uuid,
    pub library_id: Uuid,
    pub library: String,
    pub status: String,
    pub files_found: i32,
    pub unrecognized: i32,
    pub probe_failed: i32,
    pub metadata_matched: i32,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

pub async fn scans(pool: &PgPool, limit: i64) -> Result<Vec<ScanRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT j.id, j.library_id, l.name AS library, j.status, j.files_found, j.unrecognized, j.probe_failed, j.metadata_matched, \
                j.error, j.created_at, j.finished_at \
         FROM scan_jobs j JOIN libraries l ON l.id = j.library_id ORDER BY j.created_at DESC LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// Things worth a look: counts, and a few examples of each.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Attention {
    /// `no_metadata`, `probe_failed`, `no_cover`, `duplicate`.
    pub issue: String,
    pub kind: String,
    pub count: i64,
    pub examples: Vec<String>,
}

pub async fn attention(pool: &PgPool, libraries: &[Uuid]) -> Result<Vec<Attention>, DbError> {
    Ok(sqlx::query_as(
        "WITH scope AS (SELECT id FROM libraries WHERE cardinality($1::uuid[]) = 0 OR id = ANY($1)), \
         rows AS ( \
           SELECT 'no_metadata' AS issue, 'video' AS kind, m.title FROM media_items m \
             WHERE m.library_id IN (SELECT id FROM scope) AND m.item_type IN ('movie', 'episode') \
               AND (m.metadata_fallback OR NOT (m.metadata ? 'provider_data') OR m.metadata->'provider_data' = m.metadata->'name_ids') \
           UNION ALL SELECT 'probe_failed', 'video', m.title FROM media_items m \
             WHERE m.library_id IN (SELECT id FROM scope) AND m.probe_error IS NOT NULL \
           UNION ALL SELECT 'no_cover', 'music', a.title FROM music_albums a \
             WHERE a.library_id IN (SELECT id FROM scope) AND a.cover_path IS NULL AND NOT a.cover_embedded \
           UNION ALL SELECT 'no_cover', 'audiobook', b.title FROM audiobooks b \
             WHERE b.library_id IN (SELECT id FROM scope) AND b.cover_path IS NULL AND NOT b.cover_embedded \
           UNION ALL SELECT 'no_cover', 'ebook', b.title FROM ebooks b \
             WHERE b.library_id IN (SELECT id FROM scope) AND b.cover IS NULL \
           UNION ALL SELECT 'duplicate', 'video', min(m.title) FROM media_items m \
             WHERE m.library_id IN (SELECT id FROM scope) AND m.item_type = 'movie' \
             GROUP BY m.library_id, lower(m.title), m.year HAVING count(*) > 1 \
         ) \
         SELECT issue, kind, count(*) AS count, (array_agg(title ORDER BY title))[1:5] AS examples FROM rows GROUP BY issue, kind ORDER BY 3 DESC",
    )
    .bind(libraries)
    .fetch_all(pool)
    .await?)
}
