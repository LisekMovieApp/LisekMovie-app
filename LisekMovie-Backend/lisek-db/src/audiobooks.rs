//! Faza 28: audiobook libraries — books, their files and chapters, and
//! each account's position and bookmarks (migration 0036).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{DbError, PgPool};

/// A stored file a rescan can reuse when its size and time match.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StoredFile {
    pub file_path: String,
    pub file_size: Option<i64>,
    pub file_mtime: Option<i64>,
    pub tags: serde_json::Value,
}

pub async fn stored_files(pool: &PgPool, library_id: Uuid) -> Result<HashMap<String, StoredFile>, DbError> {
    let rows: Vec<StoredFile> = sqlx::query_as(
        "SELECT f.file_path, f.file_size, f.file_mtime, f.tags FROM audiobook_files f JOIN audiobooks b ON b.id = f.book_id WHERE b.library_id = $1",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|f| (f.file_path.clone(), f)).collect())
}

#[derive(Debug, Clone, Default)]
pub struct FileInput {
    pub file_path: String,
    pub offset_seconds: f64,
    pub duration_seconds: f64,
    pub codec: Option<String>,
    pub file_size: Option<i64>,
    pub file_mtime: Option<i64>,
    pub tags: serde_json::Value,
    pub has_picture: bool,
}

#[derive(Debug, Clone, Default)]
pub struct BookInput {
    pub source_path: String,
    pub title: String,
    pub author: Option<String>,
    pub narrator: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub year: Option<i32>,
    pub description: Option<String>,
    pub genre: Option<String>,
    /// Faza 33: from the tags when they have them.
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub isbn: Option<String>,
    pub cover_path: Option<String>,
    pub cover_embedded: bool,
    pub duration_seconds: f64,
    pub files: Vec<FileInput>,
    /// Title and start in book time.
    pub chapters: Vec<(String, f64)>,
}

/// The fields an administrator can edit; an edited field is kept by
/// later scans.
pub const EDITABLE: [&str; 11] = ["title", "author", "narrator", "series", "series_index", "year", "description", "genre", "language", "publisher", "isbn"];

/// Faza 33: what the scan read, for "Przywróć z pliku" (and the chapters).
fn scanned_of(book: &BookInput) -> serde_json::Value {
    serde_json::json!({
        "title": book.title, "author": book.author, "narrator": book.narrator, "series": book.series,
        "series_index": book.series_index, "year": book.year, "description": book.description, "genre": book.genre,
        "language": book.language, "publisher": book.publisher, "isbn": book.isbn,
        "_chapters": book.chapters.iter().map(|(t, s)| serde_json::json!({"title": t, "start_seconds": s})).collect::<Vec<_>>(),
    })
}

fn keep(field: &str) -> String {
    format!("{field} = CASE WHEN '{field}' = ANY(audiobooks.locked_fields) THEN audiobooks.{field} ELSE EXCLUDED.{field} END")
}

/// Replaces the books of a library with `books` (ids stay while the
/// folder or file stays, so positions and bookmarks survive a rescan).
pub async fn persist(pool: &PgPool, library_id: Uuid, books: &[BookInput]) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    let updates = EDITABLE.iter().map(|f| keep(f)).collect::<Vec<_>>().join(", ");
    let sql = format!(
        "INSERT INTO audiobooks (library_id, source_path, title, author, narrator, series, series_index, year, description, genre, \
             cover_path, cover_embedded, duration_seconds, language, publisher, isbn, scanned) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17) \
         ON CONFLICT (source_path) DO UPDATE SET library_id = EXCLUDED.library_id, {updates}, cover_path = EXCLUDED.cover_path, \
             cover_embedded = EXCLUDED.cover_embedded, duration_seconds = EXCLUDED.duration_seconds, scanned = EXCLUDED.scanned, updated_at = now() \
         RETURNING id, chapters_locked"
    );
    for book in books {
        let (id, chapters_locked): (Uuid, bool) = sqlx::query_as(sqlx::AssertSqlSafe(sql.clone()))
            .bind(library_id)
            .bind(&book.source_path)
            .bind(&book.title)
            .bind(&book.author)
            .bind(&book.narrator)
            .bind(&book.series)
            .bind(book.series_index)
            .bind(book.year)
            .bind(&book.description)
            .bind(&book.genre)
            .bind(&book.cover_path)
            .bind(book.cover_embedded)
            .bind(book.duration_seconds)
            .bind(&book.language)
            .bind(&book.publisher)
            .bind(&book.isbn)
            .bind(scanned_of(book))
            .fetch_one(&mut *tx)
            .await?;
        // Files keep their ids while their path stays (a player holds them).
        let paths: Vec<&str> = book.files.iter().map(|f| f.file_path.as_str()).collect();
        sqlx::query("DELETE FROM audiobook_files WHERE book_id = $1 AND NOT (file_path = ANY($2))")
            .bind(id)
            .bind(&paths)
            .execute(&mut *tx)
            .await?;
        for (position, file) in book.files.iter().enumerate() {
            sqlx::query(
                "INSERT INTO audiobook_files (book_id, position, file_path, offset_seconds, duration_seconds, codec, file_size, file_mtime, tags, has_picture) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
                 ON CONFLICT (file_path) DO UPDATE SET book_id = EXCLUDED.book_id, position = EXCLUDED.position, offset_seconds = EXCLUDED.offset_seconds, \
                     duration_seconds = EXCLUDED.duration_seconds, codec = EXCLUDED.codec, file_size = EXCLUDED.file_size, \
                     file_mtime = EXCLUDED.file_mtime, tags = EXCLUDED.tags, has_picture = EXCLUDED.has_picture",
            )
            .bind(id)
            .bind(position as i32)
            .bind(&file.file_path)
            .bind(file.offset_seconds)
            .bind(file.duration_seconds)
            .bind(&file.codec)
            .bind(file.file_size)
            .bind(file.file_mtime)
            .bind(&file.tags)
            .bind(file.has_picture)
            .execute(&mut *tx)
            .await?;
        }
        // Faza 33: chapters edited by hand stay.
        if !chapters_locked {
            write_chapters(&mut tx, id, &book.chapters).await?;
        }
    }
    let sources: Vec<&str> = books.iter().map(|b| b.source_path.as_str()).collect();
    sqlx::query("DELETE FROM audiobooks WHERE library_id = $1 AND NOT (source_path = ANY($2))")
        .bind(library_id)
        .bind(&sources)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn remove_paths(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, library_id: Uuid, gone: &(dyn Fn(&str) -> bool + Sync)) -> Result<u64, DbError> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, source_path FROM audiobooks WHERE library_id = $1")
        .bind(library_id)
        .fetch_all(&mut **tx)
        .await?;
    let ids: Vec<Uuid> = rows.into_iter().filter(|(_, p)| gone(p)).map(|(id, _)| id).collect();
    if ids.is_empty() {
        return Ok(0);
    }
    Ok(sqlx::query("DELETE FROM audiobooks WHERE id = ANY($1)").bind(&ids).execute(&mut **tx).await?.rows_affected())
}

// Reading ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct AudiobookRow {
    pub id: Uuid,
    pub library_id: Uuid,
    pub title: String,
    pub author: Option<String>,
    pub narrator: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub description: Option<String>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub isbn: Option<String>,
    pub has_cover: bool,
    /// Faza 33: the cover was chosen by hand.
    pub custom_cover: bool,
    /// Faza 33: the chapters were edited by hand.
    pub chapters_locked: bool,
    pub duration_seconds: f64,
    pub file_count: i64,
    pub position_seconds: Option<f64>,
    pub finished: bool,
    pub speed: Option<f32>,
    pub listened_at: Option<chrono::DateTime<chrono::Utc>>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub locked_fields: Vec<String>,
}

const BOOK_SELECT: &str = "SELECT b.id, b.library_id, b.title, b.author, b.narrator, b.series, b.series_index, b.year, b.genre, b.description, b.language, b.publisher, b.isbn, \
        (b.cover_path IS NOT NULL OR b.cover_custom IS NOT NULL) AS has_cover, b.cover_custom IS NOT NULL AS custom_cover, b.chapters_locked, b.duration_seconds, \
        (SELECT count(*) FROM audiobook_files f WHERE f.book_id = b.id) AS file_count, \
        p.position_seconds, coalesce(p.finished, false) AS finished, p.speed, p.updated_at AS listened_at, b.created_at, b.locked_fields \
    FROM audiobooks b LEFT JOIN audiobook_progress p ON p.book_id = b.id AND p.user_id = $1";

/// `filter`: `in_progress`, `unheard`, `finished` or anything else for
/// all. `sort`: `title` (default), `author`, `series`, `recent`,
/// `listened`.
pub async fn books(pool: &PgPool, user_id: Uuid, library_id: Uuid, query: Option<&str>, filter: &str, sort: &str) -> Result<Vec<AudiobookRow>, DbError> {
    let condition = match filter {
        "in_progress" => "AND p.position_seconds > 0 AND NOT p.finished",
        "unheard" => "AND (p.user_id IS NULL OR (p.position_seconds = 0 AND NOT p.finished))",
        "finished" => "AND p.finished",
        _ => "",
    };
    let order = match sort {
        "author" => "lisek_fold(b.author) NULLS LAST, lisek_fold(b.series) NULLS LAST, b.series_index NULLS LAST, lisek_fold(b.title)",
        "series" => "lisek_fold(b.series) NULLS LAST, b.series_index NULLS LAST, lisek_fold(b.title)",
        "recent" => "b.created_at DESC",
        "listened" => "p.updated_at DESC NULLS LAST, lisek_fold(b.title)",
        _ => "lisek_fold(b.title)",
    };
    let sql = format!(
        "{BOOK_SELECT} WHERE b.library_id = $2 AND ($3::text IS NULL OR lisek_fold(b.title) LIKE '%' || lisek_fold($3) || '%' \
             OR lisek_fold(b.author) LIKE '%' || lisek_fold($3) || '%' OR lisek_fold(b.narrator) LIKE '%' || lisek_fold($3) || '%' \
             OR lisek_fold(b.series) LIKE '%' || lisek_fold($3) || '%') {condition} ORDER BY {order}"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(user_id).bind(library_id).bind(query).fetch_all(pool).await?)
}

pub async fn book(pool: &PgPool, user_id: Uuid, book_id: Uuid) -> Result<Option<AudiobookRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{BOOK_SELECT} WHERE b.id = $2"))).bind(user_id).bind(book_id).fetch_optional(pool).await?)
}

/// Books the account is in the middle of, in the given libraries
/// (`None`: all), most recently listened first.
pub async fn continue_listening(pool: &PgPool, user_id: Uuid, libraries: Option<&[Uuid]>, limit: i64) -> Result<Vec<AudiobookRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{BOOK_SELECT} WHERE p.position_seconds > 0 AND NOT p.finished AND ($2::uuid[] IS NULL OR b.library_id = ANY($2)) \
         ORDER BY p.updated_at DESC LIMIT $3"
    )))
    .bind(user_id)
    .bind(libraries)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// Search across audiobook libraries.
pub async fn search(pool: &PgPool, user_id: Uuid, libraries: Option<&[Uuid]>, query: &str, limit: i64) -> Result<Vec<AudiobookRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{BOOK_SELECT} WHERE ($2::uuid[] IS NULL OR b.library_id = ANY($2)) AND (lisek_fold(b.title) LIKE '%' || lisek_fold($3) || '%' \
             OR lisek_fold(b.author) LIKE '%' || lisek_fold($3) || '%' OR lisek_fold(b.series) LIKE '%' || lisek_fold($3) || '%') \
         ORDER BY lisek_fold(b.title) LIMIT $4"
    )))
    .bind(user_id)
    .bind(libraries)
    .bind(query)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct AudiobookFileRow {
    pub id: Uuid,
    pub position: i32,
    pub offset_seconds: f64,
    pub duration_seconds: f64,
    pub codec: Option<String>,
    /// The file's name (no folders).
    pub name: String,
}

pub async fn files(pool: &PgPool, book_id: Uuid) -> Result<Vec<AudiobookFileRow>, DbError> {
    type Row = (Uuid, i32, f64, f64, Option<String>, String);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, position, offset_seconds, duration_seconds, codec, file_path FROM audiobook_files WHERE book_id = $1 ORDER BY position",
    )
    .bind(book_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, position, offset_seconds, duration_seconds, codec, path)| AudiobookFileRow {
            id,
            position,
            offset_seconds,
            duration_seconds,
            codec,
            name: path.rsplit(['/', '\\']).next().unwrap_or_default().to_string(),
        })
        .collect())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ChapterRow {
    pub title: String,
    pub start_seconds: f64,
}

pub async fn chapters(pool: &PgPool, book_id: Uuid) -> Result<Vec<ChapterRow>, DbError> {
    Ok(sqlx::query_as("SELECT title, start_seconds FROM audiobook_chapters WHERE book_id = $1 ORDER BY chapter_index")
        .bind(book_id)
        .fetch_all(pool)
        .await?)
}

/// A file to play: book, library, path, codec.
pub async fn file(pool: &PgPool, file_id: Uuid) -> Result<Option<(Uuid, Uuid, String, Option<String>)>, DbError> {
    Ok(sqlx::query_as("SELECT b.id, b.library_id, f.file_path, f.codec FROM audiobook_files f JOIN audiobooks b ON b.id = f.book_id WHERE f.id = $1")
        .bind(file_id)
        .fetch_optional(pool)
        .await?)
}

/// library, cover path, embedded.
pub async fn cover(pool: &PgPool, book_id: Uuid) -> Result<Option<(Uuid, Option<String>, bool)>, DbError> {
    Ok(sqlx::query_as("SELECT library_id, cover_path, cover_embedded FROM audiobooks WHERE id = $1").bind(book_id).fetch_optional(pool).await?)
}

pub async fn library_of(pool: &PgPool, book_id: Uuid) -> Result<Option<Uuid>, DbError> {
    let row: Option<(Uuid,)> = sqlx::query_as("SELECT library_id FROM audiobooks WHERE id = $1").bind(book_id).fetch_optional(pool).await?;
    Ok(row.map(|(id,)| id))
}

/// Saves the account's position (the last write wins). `finished` marks
/// or unmarks the book as heard.
pub async fn save_progress(pool: &PgPool, user_id: Uuid, book_id: Uuid, position: f64, finished: Option<bool>, speed: Option<f32>) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO audiobook_progress (user_id, book_id, position_seconds, finished, speed) VALUES ($1, $2, $3, coalesce($4, false), coalesce($5, 1)) \
         ON CONFLICT (user_id, book_id) DO UPDATE SET position_seconds = EXCLUDED.position_seconds, \
             finished = coalesce($4, audiobook_progress.finished), speed = coalesce($5, audiobook_progress.speed), updated_at = now()",
    )
    .bind(user_id)
    .bind(book_id)
    .bind(position)
    .bind(finished)
    .bind(speed)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct BookmarkRow {
    pub id: Uuid,
    pub position_seconds: f64,
    pub note: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

pub async fn bookmarks(pool: &PgPool, user_id: Uuid, book_id: Uuid) -> Result<Vec<BookmarkRow>, DbError> {
    Ok(sqlx::query_as("SELECT id, position_seconds, note, created_at FROM audiobook_bookmarks WHERE user_id = $1 AND book_id = $2 ORDER BY position_seconds")
        .bind(user_id)
        .bind(book_id)
        .fetch_all(pool)
        .await?)
}

pub async fn add_bookmark(pool: &PgPool, user_id: Uuid, book_id: Uuid, position: f64, note: Option<&str>) -> Result<BookmarkRow, DbError> {
    Ok(sqlx::query_as(
        "INSERT INTO audiobook_bookmarks (user_id, book_id, position_seconds, note) VALUES ($1, $2, $3, $4) RETURNING id, position_seconds, note, created_at",
    )
    .bind(user_id)
    .bind(book_id)
    .bind(position)
    .bind(note)
    .fetch_one(pool)
    .await?)
}

pub async fn update_bookmark(pool: &PgPool, user_id: Uuid, bookmark_id: Uuid, note: Option<&str>) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE audiobook_bookmarks SET note = $3 WHERE id = $1 AND user_id = $2")
        .bind(bookmark_id)
        .bind(user_id)
        .bind(note)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

pub async fn delete_bookmark(pool: &PgPool, user_id: Uuid, bookmark_id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("DELETE FROM audiobook_bookmarks WHERE id = $1 AND user_id = $2").bind(bookmark_id).bind(user_id).execute(pool).await?.rows_affected() > 0)
}

async fn write_chapters(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, book_id: Uuid, chapters: &[(String, f64)]) -> Result<(), DbError> {
    sqlx::query("DELETE FROM audiobook_chapters WHERE book_id = $1").bind(book_id).execute(&mut **tx).await?;
    for (index, (title, start)) in chapters.iter().enumerate() {
        sqlx::query("INSERT INTO audiobook_chapters (book_id, chapter_index, title, start_seconds) VALUES ($1, $2, $3, $4)")
            .bind(book_id)
            .bind(index as i32)
            .bind(title)
            .bind(start)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// Faza 33: chapters set by hand (already checked); later scans keep them.
pub async fn save_chapters(pool: &PgPool, book_id: Uuid, chapters: &[(String, f64)]) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    if sqlx::query("UPDATE audiobooks SET chapters_locked = true, updated_at = now() WHERE id = $1").bind(book_id).execute(&mut *tx).await?.rows_affected() == 0 {
        return Ok(false);
    }
    write_chapters(&mut tx, book_id, chapters).await?;
    tx.commit().await?;
    Ok(true)
}

/// Faza 33: the chapters the last scan read, unlocked again.
pub async fn restore_chapters(pool: &PgPool, book_id: Uuid) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    let row: Option<(serde_json::Value,)> = sqlx::query_as("UPDATE audiobooks SET chapters_locked = false, updated_at = now() WHERE id = $1 RETURNING scanned")
        .bind(book_id)
        .fetch_optional(&mut *tx)
        .await?;
    let Some((scanned,)) = row else { return Ok(false) };
    if let Some(list) = scanned.get("_chapters").and_then(|v| v.as_array()) {
        let chapters: Vec<(String, f64)> = list
            .iter()
            .filter_map(|c| Some((c.get("title")?.as_str()?.to_string(), c.get("start_seconds")?.as_f64()?)))
            .collect();
        write_chapters(&mut tx, book_id, &chapters).await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Faza 33: where a book's pictures can come from: its folder (or the
/// folder of a single file) and the files with a picture inside.
pub async fn picture_sources(pool: &PgPool, book_id: Uuid) -> Result<Option<(String, Vec<(Uuid, String)>)>, DbError> {
    let source: Option<(String,)> = sqlx::query_as("SELECT source_path FROM audiobooks WHERE id = $1").bind(book_id).fetch_optional(pool).await?;
    let Some((source,)) = source else { return Ok(None) };
    let files: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, file_path FROM audiobook_files WHERE book_id = $1 AND has_picture ORDER BY position LIMIT 10")
        .bind(book_id)
        .fetch_all(pool)
        .await?;
    Ok(Some((source, files)))
}

/// The edit form's fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AudiobookEdit {
    pub title: String,
    pub author: Option<String>,
    pub narrator: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub year: Option<i32>,
    pub description: Option<String>,
    pub genre: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub publisher: Option<String>,
    /// ISBN or ASIN.
    #[serde(default)]
    pub isbn: Option<String>,
}

/// Faza 33: stores an edit. A changed field is locked against later scans,
/// a field in `restore` gets the value the last scan read and is unlocked.
/// Returns the stored fields and the locked ones; `None` when the book is gone.
pub async fn edit(pool: &PgPool, book_id: Uuid, edit: &AudiobookEdit, restore: &[String]) -> Result<Option<(AudiobookEdit, Vec<String>)>, DbError> {
    let wanted = serde_json::to_value(edit).map_err(|e| DbError::Other(e.to_string()))?;
    let Some(out) = crate::book_edit::apply(pool, crate::book_edit::BookTable::Audiobooks, book_id, wanted.as_object().unwrap_or(&serde_json::Map::new()), restore).await? else {
        return Ok(None);
    };
    let stored: AudiobookEdit = serde_json::from_value(serde_json::Value::Object(out.values)).map_err(|e| DbError::Other(e.to_string()))?;
    Ok(Some((stored, out.locked_fields)))
}
