//! Faza 28: music libraries — artists, albums, tracks, playlists and
//! likes (migration 0036).

use std::collections::HashMap;

use serde::Serialize;
use uuid::Uuid;

use crate::text::fold;
use crate::{DbError, PgPool};

/// What a rescan needs to know about a track already stored.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StoredTrack {
    pub file_path: String,
    pub file_size: Option<i64>,
    pub file_mtime: Option<i64>,
    pub tags: serde_json::Value,
    pub duration_seconds: Option<f64>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<i32>,
    pub sample_rate: Option<i32>,
    pub channels: Option<i32>,
    pub has_picture: bool,
}

pub async fn stored_tracks(pool: &PgPool, library_id: Uuid) -> Result<HashMap<String, StoredTrack>, DbError> {
    let rows: Vec<StoredTrack> = sqlx::query_as(
        "SELECT file_path, file_size, file_mtime, tags, duration_seconds, codec, bitrate_kbps, sample_rate, channels, has_picture \
         FROM music_tracks WHERE library_id = $1",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|t| (t.file_path.clone(), t)).collect())
}

/// One track as the scanner grouped it.
#[derive(Debug, Clone, Default)]
pub struct TrackInput {
    pub file_path: String,
    pub file_size: Option<i64>,
    pub file_mtime: Option<i64>,
    pub tags: serde_json::Value,
    pub album_artist: String,
    pub album: String,
    pub compilation: bool,
    pub artist: String,
    pub title: String,
    pub track_number: Option<i32>,
    pub disc_number: i32,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub duration_seconds: Option<f64>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<i32>,
    pub sample_rate: Option<i32>,
    pub channels: Option<i32>,
    pub has_picture: bool,
    pub lyrics: Option<String>,
    pub lyrics_path: Option<String>,
}

/// An album's cover: a picture file, or a track with an embedded one.
#[derive(Debug, Clone)]
pub struct AlbumCover {
    pub path: String,
    pub embedded: bool,
}

/// Replaces what a music library holds with `tracks`. Artists and albums
/// keep their ids while their (folded) names stay the same, and tracks
/// keep theirs while their file stays, so playlists and likes survive a
/// rescan. `covers` is keyed by (folded album artist, folded album).
pub async fn persist(pool: &PgPool, library_id: Uuid, tracks: &[TrackInput], covers: &HashMap<(String, String), AlbumCover>) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    let mut artists: HashMap<String, Uuid> = HashMap::new();
    let mut albums: HashMap<(String, String), Uuid> = HashMap::new();
    for track in tracks {
        for name in [&track.album_artist, &track.artist] {
            let key = fold(name);
            if artists.contains_key(&key) {
                continue;
            }
            let (id,): (Uuid,) = sqlx::query_as(
                "INSERT INTO music_artists (library_id, name, folded) VALUES ($1, $2, $3) \
                 ON CONFLICT (library_id, folded) DO UPDATE SET name = EXCLUDED.name RETURNING id",
            )
            .bind(library_id)
            .bind(name)
            .bind(&key)
            .fetch_one(&mut *tx)
            .await?;
            artists.insert(key, id);
        }
        let album_key = (fold(&track.album_artist), fold(&track.album));
        if !albums.contains_key(&album_key) {
            let artist_id = artists[&album_key.0];
            let cover = covers.get(&album_key);
            // The album's year and genre: the first track that has one.
            let year = tracks.iter().filter(|t| fold(&t.album_artist) == album_key.0 && fold(&t.album) == album_key.1).find_map(|t| t.year);
            let genre = tracks.iter().filter(|t| fold(&t.album_artist) == album_key.0 && fold(&t.album) == album_key.1).find_map(|t| t.genre.clone());
            let (id,): (Uuid,) = sqlx::query_as(
                "INSERT INTO music_albums (library_id, artist_id, title, folded, year, genre, compilation, cover_path, cover_embedded) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
                 ON CONFLICT (library_id, artist_id, folded) DO UPDATE SET title = EXCLUDED.title, year = EXCLUDED.year, \
                     genre = EXCLUDED.genre, compilation = EXCLUDED.compilation, cover_path = EXCLUDED.cover_path, cover_embedded = EXCLUDED.cover_embedded \
                 RETURNING id",
            )
            .bind(library_id)
            .bind(artist_id)
            .bind(&track.album)
            .bind(&album_key.1)
            .bind(year)
            .bind(&genre)
            .bind(track.compilation)
            .bind(cover.map(|c| c.path.clone()))
            .bind(cover.is_some_and(|c| c.embedded))
            .fetch_one(&mut *tx)
            .await?;
            albums.insert(album_key.clone(), id);
        }
        sqlx::query(
            "INSERT INTO music_tracks (library_id, album_id, artist_id, title, folded, track_number, disc_number, year, genre, duration_seconds, \
                 codec, bitrate_kbps, sample_rate, channels, file_path, file_size, file_mtime, tags, lyrics, lyrics_path, has_picture) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21) \
             ON CONFLICT (file_path) DO UPDATE SET library_id = EXCLUDED.library_id, album_id = EXCLUDED.album_id, artist_id = EXCLUDED.artist_id, \
                 title = EXCLUDED.title, folded = EXCLUDED.folded, track_number = EXCLUDED.track_number, disc_number = EXCLUDED.disc_number, \
                 year = EXCLUDED.year, genre = EXCLUDED.genre, duration_seconds = EXCLUDED.duration_seconds, codec = EXCLUDED.codec, \
                 bitrate_kbps = EXCLUDED.bitrate_kbps, sample_rate = EXCLUDED.sample_rate, channels = EXCLUDED.channels, \
                 file_size = EXCLUDED.file_size, file_mtime = EXCLUDED.file_mtime, tags = EXCLUDED.tags, lyrics = EXCLUDED.lyrics, \
                 lyrics_path = EXCLUDED.lyrics_path, has_picture = EXCLUDED.has_picture, updated_at = now()",
        )
        .bind(library_id)
        .bind(albums[&album_key])
        .bind(artists[&fold(&track.artist)])
        .bind(&track.title)
        .bind(fold(&track.title))
        .bind(track.track_number)
        .bind(track.disc_number)
        .bind(track.year)
        .bind(&track.genre)
        .bind(track.duration_seconds)
        .bind(&track.codec)
        .bind(track.bitrate_kbps)
        .bind(track.sample_rate)
        .bind(track.channels)
        .bind(&track.file_path)
        .bind(track.file_size)
        .bind(track.file_mtime)
        .bind(&track.tags)
        .bind(&track.lyrics)
        .bind(&track.lyrics_path)
        .bind(track.has_picture)
        .execute(&mut *tx)
        .await?;
    }
    let paths: Vec<&str> = tracks.iter().map(|t| t.file_path.as_str()).collect();
    sqlx::query("DELETE FROM music_tracks WHERE library_id = $1 AND NOT (file_path = ANY($2))")
        .bind(library_id)
        .bind(&paths)
        .execute(&mut *tx)
        .await?;
    delete_orphans(&mut tx, library_id).await?;
    tx.commit().await?;
    Ok(())
}

async fn delete_orphans(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, library_id: Uuid) -> Result<(), DbError> {
    sqlx::query("DELETE FROM music_albums a WHERE a.library_id = $1 AND NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.album_id = a.id)")
        .bind(library_id)
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "DELETE FROM music_artists r WHERE r.library_id = $1 \
         AND NOT EXISTS (SELECT 1 FROM music_tracks t WHERE t.artist_id = r.id) \
         AND NOT EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = r.id)",
    )
    .bind(library_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Removes the tracks under folders a library no longer has (Faza 25
/// behaviour) and the albums and artists left empty. Returns how many
/// tracks left.
pub(crate) async fn remove_paths(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, library_id: Uuid, gone: &(dyn Fn(&str) -> bool + Sync)) -> Result<u64, DbError> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, file_path FROM music_tracks WHERE library_id = $1")
        .bind(library_id)
        .fetch_all(&mut **tx)
        .await?;
    let ids: Vec<Uuid> = rows.into_iter().filter(|(_, p)| gone(p)).map(|(id, _)| id).collect();
    if ids.is_empty() {
        return Ok(0);
    }
    let n = sqlx::query("DELETE FROM music_tracks WHERE id = ANY($1)").bind(&ids).execute(&mut **tx).await?.rows_affected();
    delete_orphans(tx, library_id).await?;
    Ok(n)
}

// Reading ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ArtistRow {
    pub id: Uuid,
    pub name: String,
    pub album_count: i64,
    pub track_count: i64,
    /// An album of the artist that has a cover.
    pub cover_album_id: Option<Uuid>,
}

pub async fn artists(pool: &PgPool, library_id: Uuid, query: Option<&str>) -> Result<Vec<ArtistRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.name, \
             (SELECT count(*) FROM music_albums a WHERE a.artist_id = r.id) AS album_count, \
             (SELECT count(*) FROM music_tracks t WHERE t.artist_id = r.id) AS track_count, \
             (SELECT a.id FROM music_albums a WHERE a.artist_id = r.id AND a.cover_path IS NOT NULL ORDER BY a.year NULLS LAST LIMIT 1) AS cover_album_id \
         FROM music_artists r WHERE r.library_id = $1 AND ($2::text IS NULL OR r.folded LIKE '%' || lisek_fold($2) || '%') \
         ORDER BY r.folded",
    )
    .bind(library_id)
    .bind(query)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct AlbumRow {
    pub id: Uuid,
    pub library_id: Uuid,
    pub title: String,
    pub artist_id: Uuid,
    pub artist: String,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub compilation: bool,
    pub has_cover: bool,
    pub track_count: i64,
    pub duration_seconds: Option<f64>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

const ALBUM_SELECT: &str = "SELECT a.id, a.library_id, a.title, a.artist_id, r.name AS artist, a.year, a.genre, a.compilation, \
        a.cover_path IS NOT NULL AS has_cover, \
        (SELECT count(*) FROM music_tracks t WHERE t.album_id = a.id) AS track_count, \
        (SELECT sum(t.duration_seconds) FROM music_tracks t WHERE t.album_id = a.id) AS duration_seconds, a.created_at \
    FROM music_albums a JOIN music_artists r ON r.id = a.artist_id";

/// Albums of a library: optionally of one artist (as album artist), of a
/// genre or matching a text. `sort`: `title` (default), `year`,
/// `artist`, `recent`.
pub async fn albums(pool: &PgPool, library_id: Uuid, artist: Option<Uuid>, genre: Option<&str>, query: Option<&str>, sort: &str, limit: i64) -> Result<Vec<AlbumRow>, DbError> {
    let order = match sort {
        "year" => "a.year DESC NULLS LAST, a.folded",
        "artist" => "r.folded, a.year NULLS LAST, a.folded",
        "recent" => "a.created_at DESC, a.folded",
        _ => "a.folded",
    };
    let sql = format!(
        "{ALBUM_SELECT} WHERE a.library_id = $1 AND ($2::uuid IS NULL OR a.artist_id = $2) \
         AND ($3::text IS NULL OR lisek_fold(a.genre) = lisek_fold($3) OR EXISTS (SELECT 1 FROM music_tracks t WHERE t.album_id = a.id AND lisek_fold(t.genre) = lisek_fold($3))) \
         AND ($4::text IS NULL OR a.folded LIKE '%' || lisek_fold($4) || '%' OR r.folded LIKE '%' || lisek_fold($4) || '%') \
         ORDER BY {order} LIMIT $5"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(library_id)
        .bind(artist)
        .bind(genre)
        .bind(query)
        .bind(limit)
        .fetch_all(pool)
        .await?)
}

/// Albums and artists matching a text across the given libraries
/// (`None`: all) of music type.
pub async fn search_albums(pool: &PgPool, libraries: Option<&[Uuid]>, query: &str, limit: i64) -> Result<Vec<AlbumRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ALBUM_SELECT} WHERE ($1::uuid[] IS NULL OR a.library_id = ANY($1)) AND (a.folded LIKE '%' || lisek_fold($2) || '%' OR r.folded LIKE '%' || lisek_fold($2) || '%') \
         ORDER BY (a.folded LIKE lisek_fold($2) || '%') DESC, a.folded LIMIT $3"
    )))
    .bind(libraries)
    .bind(query)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn search_artists(pool: &PgPool, libraries: Option<&[Uuid]>, query: &str, limit: i64) -> Result<Vec<ArtistRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.name, \
             (SELECT count(*) FROM music_albums a WHERE a.artist_id = r.id) AS album_count, \
             (SELECT count(*) FROM music_tracks t WHERE t.artist_id = r.id) AS track_count, \
             (SELECT a.id FROM music_albums a WHERE a.artist_id = r.id AND a.cover_path IS NOT NULL ORDER BY a.year NULLS LAST LIMIT 1) AS cover_album_id \
         FROM music_artists r WHERE ($1::uuid[] IS NULL OR r.library_id = ANY($1)) AND r.folded LIKE '%' || lisek_fold($2) || '%' \
         ORDER BY (r.folded LIKE lisek_fold($2) || '%') DESC, r.folded LIMIT $3",
    )
    .bind(libraries)
    .bind(query)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn album(pool: &PgPool, album_id: Uuid) -> Result<Option<AlbumRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{ALBUM_SELECT} WHERE a.id = $1")))
        .bind(album_id)
        .fetch_optional(pool)
        .await?)
}

/// Albums of other album artists on which `artist_id` plays (e.g. a
/// compilation).
pub async fn appears_on(pool: &PgPool, artist_id: Uuid) -> Result<Vec<AlbumRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ALBUM_SELECT} WHERE a.artist_id <> $1 AND EXISTS (SELECT 1 FROM music_tracks t WHERE t.album_id = a.id AND t.artist_id = $1) ORDER BY a.year NULLS LAST, a.folded"
    )))
    .bind(artist_id)
    .fetch_all(pool)
    .await?)
}

pub async fn artist(pool: &PgPool, artist_id: Uuid) -> Result<Option<(Uuid, String)>, DbError> {
    Ok(sqlx::query_as("SELECT library_id, name FROM music_artists WHERE id = $1").bind(artist_id).fetch_optional(pool).await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct TrackRow {
    pub id: Uuid,
    pub library_id: Uuid,
    pub title: String,
    pub artist_id: Uuid,
    pub artist: String,
    pub album_id: Uuid,
    pub album: String,
    pub album_artist: String,
    pub track_number: Option<i32>,
    pub disc_number: i32,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub duration_seconds: Option<f64>,
    pub codec: Option<String>,
    pub has_cover: bool,
    pub has_lyrics: bool,
    pub liked: bool,
    #[serde(skip)]
    pub file_path: String,
}

const TRACK_SELECT: &str = "SELECT t.id, t.library_id, t.title, t.artist_id, r.name AS artist, t.album_id, a.title AS album, ar.name AS album_artist, \
        t.track_number, t.disc_number, t.year, t.genre, t.duration_seconds, t.codec, a.cover_path IS NOT NULL AS has_cover, \
        (t.lyrics IS NOT NULL OR t.lyrics_path IS NOT NULL) AS has_lyrics, \
        EXISTS (SELECT 1 FROM music_likes l WHERE l.track_id = t.id AND l.user_id = $1) AS liked, t.file_path \
    FROM music_tracks t JOIN music_artists r ON r.id = t.artist_id JOIN music_albums a ON a.id = t.album_id JOIN music_artists ar ON ar.id = a.artist_id";

pub async fn album_tracks(pool: &PgPool, user_id: Uuid, album_id: Uuid) -> Result<Vec<TrackRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{TRACK_SELECT} WHERE t.album_id = $2 ORDER BY t.disc_number, t.track_number NULLS LAST, t.folded")))
        .bind(user_id)
        .bind(album_id)
        .fetch_all(pool)
        .await?)
}

/// Tracks of a library. `liked`: only the account's liked tracks.
/// `sort`: `title` (default), `artist`, `album`, `recent`, `liked`
/// (when liked).
#[allow(clippy::too_many_arguments)]
pub async fn tracks(pool: &PgPool, user_id: Uuid, library_id: Option<Uuid>, libraries: Option<&[Uuid]>, query: Option<&str>, genre: Option<&str>, liked: bool, sort: &str, limit: i64, offset: i64) -> Result<Vec<TrackRow>, DbError> {
    let order = match sort {
        "artist" => "r.folded, a.folded, t.disc_number, t.track_number NULLS LAST",
        "album" => "a.folded, t.disc_number, t.track_number NULLS LAST",
        "recent" => "t.created_at DESC, t.folded",
        "liked" => "(SELECT l.created_at FROM music_likes l WHERE l.track_id = t.id AND l.user_id = $1) DESC NULLS LAST",
        _ => "t.folded, r.folded",
    };
    let sql = format!(
        "{TRACK_SELECT} WHERE ($2::uuid IS NULL OR t.library_id = $2) AND ($3::uuid[] IS NULL OR t.library_id = ANY($3)) \
         AND ($4::text IS NULL OR t.folded LIKE '%' || lisek_fold($4) || '%' OR r.folded LIKE '%' || lisek_fold($4) || '%' OR a.folded LIKE '%' || lisek_fold($4) || '%') \
         AND ($5::text IS NULL OR lisek_fold(t.genre) = lisek_fold($5)) \
         AND (NOT $6 OR EXISTS (SELECT 1 FROM music_likes l WHERE l.track_id = t.id AND l.user_id = $1)) \
         ORDER BY {order} LIMIT $7 OFFSET $8"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(user_id)
        .bind(library_id)
        .bind(libraries)
        .bind(query)
        .bind(genre)
        .bind(liked)
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?)
}

pub async fn tracks_by_ids(pool: &PgPool, user_id: Uuid, ids: &[Uuid]) -> Result<Vec<TrackRow>, DbError> {
    let mut rows: Vec<TrackRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{TRACK_SELECT} WHERE t.id = ANY($2)")))
        .bind(user_id)
        .bind(ids)
        .fetch_all(pool)
        .await?;
    let order: HashMap<Uuid, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    rows.sort_by_key(|r| order.get(&r.id).copied().unwrap_or(usize::MAX));
    Ok(rows)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct GenreRow {
    pub name: String,
    pub track_count: i64,
    pub album_count: i64,
}

pub async fn genres(pool: &PgPool, library_id: Uuid) -> Result<Vec<GenreRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT min(t.genre) AS name, count(*) AS track_count, count(DISTINCT t.album_id) AS album_count \
         FROM music_tracks t WHERE t.library_id = $1 AND t.genre IS NOT NULL AND t.genre <> '' \
         GROUP BY lisek_fold(t.genre) ORDER BY lisek_fold(t.genre)",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?)
}

/// The file of a track: library, path, codec, lyrics, lyrics file.
pub async fn track_file(pool: &PgPool, track_id: Uuid) -> Result<Option<(Uuid, String, Option<String>, Option<String>, Option<String>)>, DbError> {
    Ok(sqlx::query_as("SELECT library_id, file_path, codec, lyrics, lyrics_path FROM music_tracks WHERE id = $1")
        .bind(track_id)
        .fetch_optional(pool)
        .await?)
}

/// The cover of an album: library, path, embedded.
pub async fn album_cover(pool: &PgPool, album_id: Uuid) -> Result<Option<(Uuid, Option<String>, bool)>, DbError> {
    Ok(sqlx::query_as("SELECT library_id, cover_path, cover_embedded FROM music_albums WHERE id = $1")
        .bind(album_id)
        .fetch_optional(pool)
        .await?)
}

// Likes and playlists ------------------------------------------------------

pub async fn set_like(pool: &PgPool, user_id: Uuid, track_id: Uuid, liked: bool) -> Result<(), DbError> {
    if liked {
        sqlx::query("INSERT INTO music_likes (user_id, track_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(user_id)
            .bind(track_id)
            .execute(pool)
            .await?;
    } else {
        sqlx::query("DELETE FROM music_likes WHERE user_id = $1 AND track_id = $2").bind(user_id).bind(track_id).execute(pool).await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct PlaylistRow {
    pub id: Uuid,
    pub name: String,
    pub track_count: i64,
    pub duration_seconds: Option<f64>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

pub async fn playlists(pool: &PgPool, user_id: Uuid) -> Result<Vec<PlaylistRow>, DbError> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.name, (SELECT count(*) FROM music_playlist_items i WHERE i.playlist_id = p.id) AS track_count, \
             (SELECT sum(t.duration_seconds) FROM music_playlist_items i JOIN music_tracks t ON t.id = i.track_id WHERE i.playlist_id = p.id) AS duration_seconds, \
             p.updated_at \
         FROM music_playlists p WHERE p.user_id = $1 ORDER BY lisek_fold(p.name)",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?)
}

pub async fn create_playlist(pool: &PgPool, user_id: Uuid, name: &str) -> Result<Uuid, DbError> {
    let (id,): (Uuid,) = sqlx::query_as("INSERT INTO music_playlists (user_id, name) VALUES ($1, $2) RETURNING id")
        .bind(user_id)
        .bind(name)
        .fetch_one(pool)
        .await?;
    Ok(id)
}

/// The playlist's name and its tracks in order; `None`: not the account's.
pub async fn playlist(pool: &PgPool, user_id: Uuid, playlist_id: Uuid) -> Result<Option<(String, Vec<Uuid>)>, DbError> {
    let name: Option<(String,)> = sqlx::query_as("SELECT name FROM music_playlists WHERE id = $1 AND user_id = $2")
        .bind(playlist_id)
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
    let Some((name,)) = name else { return Ok(None) };
    let ids: Vec<(Uuid,)> = sqlx::query_as("SELECT track_id FROM music_playlist_items WHERE playlist_id = $1 ORDER BY position")
        .bind(playlist_id)
        .fetch_all(pool)
        .await?;
    Ok(Some((name, ids.into_iter().map(|(id,)| id).collect())))
}

/// Renames a playlist and/or replaces its tracks. `false`: not the
/// account's.
pub async fn update_playlist(pool: &PgPool, user_id: Uuid, playlist_id: Uuid, name: Option<&str>, tracks: Option<&[Uuid]>) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    let found = sqlx::query("UPDATE music_playlists SET name = COALESCE($3, name), updated_at = now() WHERE id = $1 AND user_id = $2")
        .bind(playlist_id)
        .bind(user_id)
        .bind(name)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        > 0;
    if !found {
        return Ok(false);
    }
    if let Some(tracks) = tracks {
        sqlx::query("DELETE FROM music_playlist_items WHERE playlist_id = $1").bind(playlist_id).execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO music_playlist_items (playlist_id, position, track_id) \
             SELECT $1, ord - 1, id FROM unnest($2::uuid[]) WITH ORDINALITY AS u(id, ord) WHERE EXISTS (SELECT 1 FROM music_tracks t WHERE t.id = u.id)",
        )
        .bind(playlist_id)
        .bind(tracks)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Appends tracks at the end. `false`: not the account's.
pub async fn append_to_playlist(pool: &PgPool, user_id: Uuid, playlist_id: Uuid, tracks: &[Uuid]) -> Result<bool, DbError> {
    let Some((_, mut ids)) = playlist(pool, user_id, playlist_id).await? else { return Ok(false) };
    ids.extend_from_slice(tracks);
    ids.truncate(5000);
    update_playlist(pool, user_id, playlist_id, None, Some(&ids)).await
}

pub async fn delete_playlist(pool: &PgPool, user_id: Uuid, playlist_id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("DELETE FROM music_playlists WHERE id = $1 AND user_id = $2").bind(playlist_id).bind(user_id).execute(pool).await?.rows_affected() > 0)
}
