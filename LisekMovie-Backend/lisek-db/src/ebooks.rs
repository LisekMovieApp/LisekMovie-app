//! Faza 28: e-book libraries — books (one row for the same book in
//! several formats), their files, reading positions and annotations
//! (migration 0036).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{DbError, PgPool};

#[derive(Debug, Clone, Default)]
pub struct FileInput {
    pub file_path: String,
    pub format: String,
    pub file_size: Option<i64>,
    pub file_mtime: Option<i64>,
    pub page_count: Option<i32>,
}

#[derive(Debug, Clone, Default)]
pub struct BookInput {
    pub book_key: String,
    pub title: String,
    pub author: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub year: Option<i32>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    /// Picture bytes and MIME type.
    pub cover: Option<(Vec<u8>, String)>,
    pub isbn: Option<String>,
    pub right_to_left: bool,
    pub files: Vec<FileInput>,
}

pub const EDITABLE: [&str; 10] = ["title", "author", "series", "series_index", "year", "description", "language", "publisher", "isbn", "genre"];

/// Faza 33: what the scan read, for "Przywróć z pliku" (no genre in files).
fn scanned_of(book: &BookInput) -> serde_json::Value {
    serde_json::json!({
        "title": book.title, "author": book.author, "series": book.series, "series_index": book.series_index,
        "year": book.year, "description": book.description, "language": book.language, "publisher": book.publisher,
        "isbn": book.isbn, "genre": null,
    })
}

fn keep(field: &str) -> String {
    format!("{field} = CASE WHEN '{field}' = ANY(ebooks.locked_fields) THEN ebooks.{field} ELSE EXCLUDED.{field} END")
}

/// Replaces the books of a library with `books`. A book keeps its id
/// while its key (author and title) stays.
pub async fn persist(pool: &PgPool, library_id: Uuid, books: &[BookInput]) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    let updates = EDITABLE.iter().map(|f| keep(f)).collect::<Vec<_>>().join(", ");
    let sql = format!(
        "INSERT INTO ebooks (library_id, book_key, title, author, series, series_index, year, language, publisher, description, cover, cover_type, isbn, right_to_left, scanned) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) \
         ON CONFLICT (library_id, book_key) DO UPDATE SET {updates}, right_to_left = EXCLUDED.right_to_left, scanned = EXCLUDED.scanned, \
             cover = coalesce(EXCLUDED.cover, ebooks.cover), cover_type = coalesce(EXCLUDED.cover_type, ebooks.cover_type), updated_at = now() \
         RETURNING id"
    );
    let mut all_paths: Vec<&str> = Vec::new();
    for book in books {
        let (id,): (Uuid,) = sqlx::query_as(sqlx::AssertSqlSafe(sql.clone()))
            .bind(library_id)
            .bind(&book.book_key)
            .bind(&book.title)
            .bind(&book.author)
            .bind(&book.series)
            .bind(book.series_index)
            .bind(book.year)
            .bind(&book.language)
            .bind(&book.publisher)
            .bind(&book.description)
            .bind(book.cover.as_ref().map(|c| c.0.as_slice()))
            .bind(book.cover.as_ref().map(|c| c.1.as_str()))
            .bind(&book.isbn)
            .bind(book.right_to_left)
            .bind(scanned_of(book))
            .fetch_one(&mut *tx)
            .await?;
        for file in &book.files {
            all_paths.push(&file.file_path);
            sqlx::query(
                "INSERT INTO ebook_files (ebook_id, file_path, format, file_size, file_mtime, page_count) VALUES ($1, $2, $3, $4, $5, $6) \
                 ON CONFLICT (file_path) DO UPDATE SET ebook_id = coalesce(ebook_files.pinned_ebook_id, EXCLUDED.ebook_id), format = EXCLUDED.format, file_size = EXCLUDED.file_size, \
                     file_mtime = EXCLUDED.file_mtime, page_count = EXCLUDED.page_count",
            )
            .bind(id)
            .bind(&file.file_path)
            .bind(&file.format)
            .bind(file.file_size)
            .bind(file.file_mtime)
            .bind(file.page_count)
            .execute(&mut *tx)
            .await?;
        }
    }
    sqlx::query("DELETE FROM ebook_files f USING ebooks b WHERE b.id = f.ebook_id AND b.library_id = $1 AND NOT (f.file_path = ANY($2))")
        .bind(library_id)
        .bind(&all_paths)
        .execute(&mut *tx)
        .await?;
    delete_empty(&mut tx, library_id).await?;
    tx.commit().await?;
    Ok(())
}

async fn delete_empty(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, library_id: Uuid) -> Result<(), DbError> {
    sqlx::query("DELETE FROM ebooks b WHERE b.library_id = $1 AND NOT EXISTS (SELECT 1 FROM ebook_files f WHERE f.ebook_id = b.id)")
        .bind(library_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(crate) async fn remove_paths(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, library_id: Uuid, gone: &(dyn Fn(&str) -> bool + Sync)) -> Result<u64, DbError> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT f.id, f.file_path FROM ebook_files f JOIN ebooks b ON b.id = f.ebook_id WHERE b.library_id = $1")
        .bind(library_id)
        .fetch_all(&mut **tx)
        .await?;
    let ids: Vec<Uuid> = rows.into_iter().filter(|(_, p)| gone(p)).map(|(id, _)| id).collect();
    if ids.is_empty() {
        return Ok(0);
    }
    let n = sqlx::query("DELETE FROM ebook_files WHERE id = ANY($1)").bind(&ids).execute(&mut **tx).await?.rows_affected();
    delete_empty(tx, library_id).await?;
    Ok(n)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct EbookRow {
    pub id: Uuid,
    pub library_id: Uuid,
    pub title: String,
    pub author: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub year: Option<i32>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub isbn: Option<String>,
    pub genre: Option<String>,
    pub right_to_left: bool,
    pub has_cover: bool,
    /// Faza 33: the cover was chosen by hand.
    pub custom_cover: bool,
    /// Faza 33: the format the reader opens first (chosen by hand).
    pub default_file_id: Option<Uuid>,
    /// The formats available, e.g. `["epub", "pdf"]`.
    pub formats: Vec<String>,
    pub fraction: Option<f32>,
    pub finished: bool,
    pub read_at: Option<chrono::DateTime<chrono::Utc>>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub locked_fields: Vec<String>,
}

const BOOK_SELECT: &str = "SELECT b.id, b.library_id, b.title, b.author, b.series, b.series_index, b.year, b.language, b.publisher, b.description, b.isbn, b.genre, b.right_to_left, \
        (b.cover IS NOT NULL OR b.cover_custom IS NOT NULL) AS has_cover, b.cover_custom IS NOT NULL AS custom_cover, b.default_file_id, \
        ARRAY(SELECT DISTINCT f.format FROM ebook_files f WHERE f.ebook_id = b.id ORDER BY f.format) AS formats, \
        p.fraction, coalesce(p.finished, false) AS finished, p.updated_at AS read_at, b.created_at, b.locked_fields \
    FROM ebooks b LEFT JOIN ebook_progress p ON p.ebook_id = b.id AND p.user_id = $1";

/// `filter`: `in_progress`, `unread`, `finished`; `sort`: `title`
/// (default), `author`, `series`, `recent`, `read`.
pub async fn books(pool: &PgPool, user_id: Uuid, library_id: Uuid, query: Option<&str>, filter: &str, sort: &str) -> Result<Vec<EbookRow>, DbError> {
    let condition = match filter {
        "in_progress" => "AND p.fraction > 0 AND NOT p.finished",
        "unread" => "AND (p.user_id IS NULL OR (p.fraction = 0 AND NOT p.finished))",
        "finished" => "AND p.finished",
        _ => "",
    };
    let order = match sort {
        "author" => "lisek_fold(b.author) NULLS LAST, lisek_fold(b.series) NULLS LAST, b.series_index NULLS LAST, lisek_fold(b.title)",
        "series" => "lisek_fold(b.series) NULLS LAST, b.series_index NULLS LAST, lisek_fold(b.title)",
        "recent" => "b.created_at DESC",
        "read" => "p.updated_at DESC NULLS LAST, lisek_fold(b.title)",
        _ => "lisek_fold(b.title)",
    };
    let sql = format!(
        "{BOOK_SELECT} WHERE b.library_id = $2 AND ($3::text IS NULL OR lisek_fold(b.title) LIKE '%' || lisek_fold($3) || '%' \
             OR lisek_fold(b.author) LIKE '%' || lisek_fold($3) || '%' OR lisek_fold(b.series) LIKE '%' || lisek_fold($3) || '%') {condition} ORDER BY {order}"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(user_id).bind(library_id).bind(query).fetch_all(pool).await?)
}

pub async fn book(pool: &PgPool, user_id: Uuid, book_id: Uuid) -> Result<Option<EbookRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{BOOK_SELECT} WHERE b.id = $2"))).bind(user_id).bind(book_id).fetch_optional(pool).await?)
}

pub async fn continue_reading(pool: &PgPool, user_id: Uuid, libraries: Option<&[Uuid]>, limit: i64) -> Result<Vec<EbookRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{BOOK_SELECT} WHERE p.fraction > 0 AND NOT p.finished AND ($2::uuid[] IS NULL OR b.library_id = ANY($2)) ORDER BY p.updated_at DESC LIMIT $3"
    )))
    .bind(user_id)
    .bind(libraries)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn search(pool: &PgPool, user_id: Uuid, libraries: Option<&[Uuid]>, query: &str, limit: i64) -> Result<Vec<EbookRow>, DbError> {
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
pub struct EbookFileRow {
    pub id: Uuid,
    pub format: String,
    pub file_size: Option<i64>,
    pub page_count: Option<i32>,
    pub name: String,
}

pub async fn files(pool: &PgPool, book_id: Uuid) -> Result<Vec<EbookFileRow>, DbError> {
    type Row = (Uuid, String, Option<i64>, Option<i32>, String);
    let rows: Vec<Row> =
        sqlx::query_as("SELECT id, format, file_size, page_count, file_path FROM ebook_files WHERE ebook_id = $1 ORDER BY format")
            .bind(book_id)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, format, file_size, page_count, path)| EbookFileRow { id, format, file_size, page_count, name: path.rsplit(['/', '\\']).next().unwrap_or_default().to_string() })
        .collect())
}

/// book, library, path, format.
pub async fn file(pool: &PgPool, file_id: Uuid) -> Result<Option<(Uuid, Uuid, String, String)>, DbError> {
    Ok(sqlx::query_as("SELECT b.id, b.library_id, f.file_path, f.format FROM ebook_files f JOIN ebooks b ON b.id = f.ebook_id WHERE f.id = $1")
        .bind(file_id)
        .fetch_optional(pool)
        .await?)
}

/// library, picture, MIME type.
pub async fn cover(pool: &PgPool, book_id: Uuid) -> Result<Option<(Uuid, Option<Vec<u8>>, Option<String>)>, DbError> {
    Ok(sqlx::query_as("SELECT library_id, cover, cover_type FROM ebooks WHERE id = $1").bind(book_id).fetch_optional(pool).await?)
}

pub async fn library_of(pool: &PgPool, book_id: Uuid) -> Result<Option<Uuid>, DbError> {
    let row: Option<(Uuid,)> = sqlx::query_as("SELECT library_id FROM ebooks WHERE id = $1").bind(book_id).fetch_optional(pool).await?;
    Ok(row.map(|(id,)| id))
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct EbookProgress {
    pub file_id: Option<Uuid>,
    pub locator: String,
    pub fraction: f32,
    pub finished: bool,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

pub async fn progress(pool: &PgPool, user_id: Uuid, book_id: Uuid) -> Result<Option<EbookProgress>, DbError> {
    Ok(sqlx::query_as("SELECT file_id, locator, fraction, finished, updated_at FROM ebook_progress WHERE user_id = $1 AND ebook_id = $2")
        .bind(user_id)
        .bind(book_id)
        .fetch_optional(pool)
        .await?)
}

pub async fn save_progress(pool: &PgPool, user_id: Uuid, book_id: Uuid, file_id: Option<Uuid>, locator: &str, fraction: f32, finished: Option<bool>) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO ebook_progress (user_id, ebook_id, file_id, locator, fraction, finished) VALUES ($1, $2, $3, $4, $5, coalesce($6, false)) \
         ON CONFLICT (user_id, ebook_id) DO UPDATE SET file_id = EXCLUDED.file_id, locator = EXCLUDED.locator, fraction = EXCLUDED.fraction, \
             finished = coalesce($6, ebook_progress.finished), updated_at = now()",
    )
    .bind(user_id)
    .bind(book_id)
    .bind(file_id)
    .bind(locator)
    .bind(fraction)
    .bind(finished)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct EbookAnnotation {
    pub id: Uuid,
    pub kind: String,
    pub locator: String,
    pub quote: Option<String>,
    pub note: Option<String>,
    pub color: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

pub async fn annotations(pool: &PgPool, user_id: Uuid, book_id: Uuid) -> Result<Vec<EbookAnnotation>, DbError> {
    Ok(sqlx::query_as("SELECT id, kind, locator, quote, note, color, created_at FROM ebook_annotations WHERE user_id = $1 AND ebook_id = $2 ORDER BY created_at")
        .bind(user_id)
        .bind(book_id)
        .fetch_all(pool)
        .await?)
}

#[allow(clippy::too_many_arguments)]
pub async fn add_annotation(pool: &PgPool, user_id: Uuid, book_id: Uuid, kind: &str, locator: &str, quote: Option<&str>, note: Option<&str>, color: Option<&str>) -> Result<EbookAnnotation, DbError> {
    Ok(sqlx::query_as(
        "INSERT INTO ebook_annotations (user_id, ebook_id, kind, locator, quote, note, color) VALUES ($1, $2, $3, $4, $5, $6, $7) \
         RETURNING id, kind, locator, quote, note, color, created_at",
    )
    .bind(user_id)
    .bind(book_id)
    .bind(kind)
    .bind(locator)
    .bind(quote)
    .bind(note)
    .bind(color)
    .fetch_one(pool)
    .await?)
}

pub async fn update_annotation(pool: &PgPool, user_id: Uuid, id: Uuid, note: Option<&str>, color: Option<&str>) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE ebook_annotations SET note = $3, color = coalesce($4, color) WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user_id)
        .bind(note)
        .bind(color)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

pub async fn delete_annotation(pool: &PgPool, user_id: Uuid, id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query("DELETE FROM ebook_annotations WHERE id = $1 AND user_id = $2").bind(id).bind(user_id).execute(pool).await?.rows_affected() > 0)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EbookEdit {
    pub title: String,
    pub author: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub year: Option<i32>,
    pub description: Option<String>,
    pub language: Option<String>,
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub isbn: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
}

/// Faza 33: stores an edit (see `audiobooks::edit`).
pub async fn edit(pool: &PgPool, book_id: Uuid, edit: &EbookEdit, restore: &[String]) -> Result<Option<(EbookEdit, Vec<String>)>, DbError> {
    let wanted = serde_json::to_value(edit).map_err(|e| DbError::Other(e.to_string()))?;
    let Some(out) = crate::book_edit::apply(pool, crate::book_edit::BookTable::Ebooks, book_id, wanted.as_object().unwrap_or(&serde_json::Map::new()), restore).await? else {
        return Ok(None);
    };
    let stored: EbookEdit = serde_json::from_value(serde_json::Value::Object(out.values)).map_err(|e| DbError::Other(e.to_string()))?;
    Ok(Some((stored, out.locked_fields)))
}

/// Faza 33: the format opened first; `None` = the reader's own order.
pub async fn set_default_file(pool: &PgPool, book_id: Uuid, file_id: Option<Uuid>) -> Result<bool, DbError> {
    let sql = "UPDATE ebooks SET default_file_id = $2, updated_at = now() WHERE id = $1 \
               AND ($2::uuid IS NULL OR EXISTS (SELECT 1 FROM ebook_files f WHERE f.id = $2 AND f.ebook_id = $1))";
    Ok(sqlx::query(sql).bind(book_id).bind(file_id).execute(pool).await?.rows_affected() > 0)
}

/// Faza 33: moves every file of `others` into `book_id` (same library) and
/// deletes the emptied books. The files stay there across scans.
pub async fn merge(pool: &PgPool, book_id: Uuid, others: &[Uuid]) -> Result<Option<u64>, DbError> {
    let mut tx = pool.begin().await?;
    let library: Option<(Uuid,)> = sqlx::query_as("SELECT library_id FROM ebooks WHERE id = $1 FOR UPDATE").bind(book_id).fetch_optional(&mut *tx).await?;
    let Some((library_id,)) = library else { return Ok(None) };
    let others: Vec<Uuid> = others.iter().copied().filter(|o| *o != book_id).collect();
    let (same,): (i64,) = sqlx::query_as("SELECT count(*) FROM ebooks WHERE id = ANY($1) AND library_id = $2").bind(&others).bind(library_id).fetch_one(&mut *tx).await?;
    if same as usize != others.len() || others.is_empty() {
        return Ok(None);
    }
    let moved = sqlx::query("UPDATE ebook_files SET ebook_id = $1, pinned_ebook_id = $1 WHERE ebook_id = ANY($2)")
        .bind(book_id)
        .bind(&others)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    // Notes and reading positions follow the book they went into (a
    // position the account already has for it wins).
    sqlx::query("UPDATE ebook_annotations SET ebook_id = $1 WHERE ebook_id = ANY($2)").bind(book_id).bind(&others).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO ebook_progress (user_id, ebook_id, file_id, locator, fraction, finished, updated_at) \
         SELECT DISTINCT ON (user_id) user_id, $1, file_id, locator, fraction, finished, updated_at FROM ebook_progress WHERE ebook_id = ANY($2) \
         ORDER BY user_id, updated_at DESC ON CONFLICT (user_id, ebook_id) DO NOTHING",
    )
    .bind(book_id)
    .bind(&others)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM ebooks WHERE id = ANY($1)").bind(&others).execute(&mut *tx).await?;
    // The kept book's own files stay with it too.
    sqlx::query("UPDATE ebook_files SET pinned_ebook_id = $1 WHERE ebook_id = $1").bind(book_id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(moved))
}

/// Faza 33: takes one file out of its book into a new book of its own
/// (same data). Needs at least one other file left behind.
pub async fn split(pool: &PgPool, file_id: Uuid) -> Result<Option<Uuid>, DbError> {
    let mut tx = pool.begin().await?;
    let row: Option<(Uuid, i64)> = sqlx::query_as("SELECT f.ebook_id, (SELECT count(*) FROM ebook_files o WHERE o.ebook_id = f.ebook_id) FROM ebook_files f WHERE f.id = $1")
        .bind(file_id)
        .fetch_optional(&mut *tx)
        .await?;
    let Some((book_id, count)) = row else { return Ok(None) };
    if count < 2 {
        return Ok(None);
    }
    // A key no scan produces: the scan never takes the new book over.
    let (new_id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO ebooks (library_id, book_key, title, author, series, series_index, year, language, publisher, description, cover, cover_type, isbn, genre, right_to_left, locked_fields, scanned) \
         SELECT library_id, 'manual:' || gen_random_uuid()::text, title, author, series, series_index, year, language, publisher, description, cover, cover_type, isbn, genre, right_to_left, locked_fields, scanned \
         FROM ebooks WHERE id = $1 RETURNING id",
    )
    .bind(book_id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE ebook_files SET ebook_id = $2, pinned_ebook_id = $2 WHERE id = $1").bind(file_id).bind(new_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE ebooks SET default_file_id = NULL WHERE id = $1 AND default_file_id = $2").bind(book_id).bind(file_id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(new_id))
}

/// Faza 33: a file's path and format (for its picture).
pub async fn file_paths(pool: &PgPool, book_id: Uuid) -> Result<Vec<(Uuid, String, String)>, DbError> {
    Ok(sqlx::query_as("SELECT id, file_path, format FROM ebook_files WHERE ebook_id = $1 ORDER BY format").bind(book_id).fetch_all(pool).await?)
}
