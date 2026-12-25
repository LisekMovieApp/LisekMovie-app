//! Faza 28: e-book libraries.
//!
//! Three levels of support (see the Faza 28 report):
//! 1. read in the browser: EPUB (epub.js), PDF (pdf.js), CBZ and CBR
//!    (pages served one by one), FB2 and FB2.ZIP (converted here to plain
//!    HTML), TXT and HTML (cleaned);
//! 2. converted on the server when the tool is installed: MOBI, AZW,
//!    AZW3, DOCX, RTF, LIT → EPUB with Calibre's `ebook-convert`, DJVU →
//!    PDF with `ddjvu` (DjVuLibre); CBR pages need `bsdtar`, `7z` or
//!    `unrar` unless the file is really a ZIP;
//! 3. the original file can always be downloaded.
//!
//! Files of one book in several formats (same author and title, or the
//! same name in one folder) are one book with a choice of format.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::json::Json;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use lisek_db::ebooks::{self as db, BookInput, EbookEdit, FileInput};
use lisek_db::text::fold;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::audio_meta;
use crate::auth::{AdminUser, AuthUser};
use crate::book_formats::{self as formats, BookMeta};
use crate::scan_jobs::Progress;
use crate::state::SharedState;

pub const EBOOKS: &str = "ebooks";

/// How the reader opens a format.
pub fn reader_for(format: &str) -> &'static str {
    match format {
        "epub" => "epub",
        "pdf" => "pdf",
        "cbz" | "cbr" => "comic",
        "fb2" | "fb2.zip" | "html" | "htm" => "html",
        "txt" => "text",
        "mobi" | "azw" | "azw3" | "docx" | "rtf" | "lit" | "djvu" => "convert",
        _ => "download",
    }
}

/// Which of two formats of a book gives better metadata.
fn metadata_rank(format: &str) -> u8 {
    match format {
        "epub" => 0,
        "fb2" | "fb2.zip" => 1,
        "azw3" | "mobi" | "azw" => 2,
        "cbz" | "cbr" => 3,
        "pdf" => 4,
        _ => 9,
    }
}

pub(crate) fn read_meta(path: &Path, format: &str) -> Option<BookMeta> {
    let result = match format {
        "epub" => formats::epub(path),
        "fb2" | "fb2.zip" => formats::fb2(path),
        "cbz" => formats::cbz(path),
        "cbr" => formats::cbz(path).or_else(|_| cbr_meta(path)),
        "pdf" => formats::pdf(path),
        "mobi" | "azw" | "azw3" => formats::mobi(path),
        _ => Ok(BookMeta::default()),
    };
    match result {
        Ok(meta) => Some(meta),
        Err(err) => {
            tracing::warn!(path = %path.display(), err, "e-book metadata skipped");
            Some(BookMeta::default())
        }
    }
}

/// "Autor - Tytuł" from a file name.
fn split_stem(stem: &str) -> (Option<String>, String) {
    let stem = stem.replace('_', " ");
    match stem.split_once(" - ") {
        Some((a, t)) if !a.trim().is_empty() && !t.trim().is_empty() => (Some(a.trim().to_string()), t.trim().to_string()),
        _ => (None, stem.trim().to_string()),
    }
}

fn stem_of(path: &Path, format: &str) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let cut = name.len().saturating_sub(format.len() + 1);
    name.get(..cut).unwrap_or(name).to_string()
}

/// One file with what was read from it.
#[derive(Debug, Clone)]
pub struct Scanned {
    pub path: PathBuf,
    pub format: String,
    pub meta: BookMeta,
    pub size: Option<i64>,
    pub mtime: Option<i64>,
}

/// Groups files into books: first by folder and name (`Lalka.epub` and
/// `Lalka.pdf`), then by author and title.
pub fn merge(files: Vec<Scanned>) -> Vec<BookInput> {
    let mut by_name: BTreeMap<(PathBuf, String), Vec<Scanned>> = BTreeMap::new();
    for f in files {
        let key = (f.path.parent().unwrap_or(Path::new("")).to_path_buf(), fold(&stem_of(&f.path, &f.format)));
        by_name.entry(key).or_default().push(f);
    }
    let mut books: BTreeMap<String, BookInput> = BTreeMap::new();
    for ((_, _), mut group) in by_name {
        group.sort_by_key(|f| metadata_rank(&f.format));
        let best = group[0].meta.clone();
        let (name_author, name_title) = split_stem(&stem_of(&group[0].path, &group[0].format));
        let title = best.title.clone().or_else(|| group.iter().find_map(|f| f.meta.title.clone())).unwrap_or(name_title);
        let author = best.author.clone().or_else(|| group.iter().find_map(|f| f.meta.author.clone())).or(name_author);
        let key = format!("{}|{}", fold(author.as_deref().unwrap_or("")), fold(&title));
        let book = books.entry(key.clone()).or_insert_with(|| BookInput { book_key: key, title: title.clone(), author: author.clone(), ..Default::default() });
        let pick = |get: &dyn Fn(&BookMeta) -> Option<String>| group.iter().find_map(|f| get(&f.meta));
        book.series = book.series.take().or_else(|| pick(&|m| m.series.clone()));
        book.series_index = book.series_index.or_else(|| group.iter().find_map(|f| f.meta.series_index));
        book.year = book.year.or_else(|| group.iter().find_map(|f| f.meta.year));
        book.language = book.language.take().or_else(|| pick(&|m| m.language.clone()));
        book.publisher = book.publisher.take().or_else(|| pick(&|m| m.publisher.clone()));
        book.description = book.description.take().or_else(|| pick(&|m| m.description.clone()));
        book.isbn = book.isbn.take().or_else(|| pick(&|m| m.isbn.clone()));
        book.right_to_left |= group.iter().any(|f| f.meta.right_to_left);
        if book.cover.is_none() {
            book.cover = group.iter().find_map(|f| f.meta.cover.clone());
        }
        for f in group {
            book.files.push(FileInput {
                file_path: f.path.to_string_lossy().into_owned(),
                format: f.format,
                file_size: f.size,
                file_mtime: f.mtime,
                page_count: f.meta.page_count,
            });
        }
    }
    books.into_values().collect()
}

fn format_of(path: &Path) -> Option<String> {
    let ext = lisek_library::scanner::file_extension(path);
    match ext.as_str() {
        "htm" => Some("html".into()),
        "zip" => {
            // A ZIP of pictures is a comic; one with an FB2 inside is an FB2.ZIP.
            let zip = formats::open_zip(path).ok()?;
            let names = formats::names(&zip);
            if names.iter().any(|n| n.to_lowercase().ends_with(".fb2")) {
                Some("fb2.zip".into())
            } else if names.iter().any(|n| formats::is_image_name(n)) {
                Some("cbz".into())
            } else {
                None
            }
        }
        "" => None,
        other => Some(other.to_string()),
    }
}

/// Scans an e-book library.
pub(crate) async fn scan(progress: &mut Progress<'_>, library: &lisek_core::Library) -> Result<(), String> {
    let pool = progress.pool.clone();
    progress.phase("walking", 0).await;
    let roots = library.root_paths.clone();
    let files = tokio::task::spawn_blocking(move || lisek_library::scanner::walk_files(&roots, lisek_library::scanner::BOOK_EXTENSIONS, false, |_| {}))
        .await
        .map_err(|_| "scan_task_failed")?;
    progress.phase("probing", files.len()).await;
    let settings = lisek_db::playback::settings(&pool).await.map_err(|e| e.to_string())?;
    let mut scanned = Vec::with_capacity(files.len());
    for (i, file) in files.iter().enumerate() {
        let path = file.path.clone();
        let (size, mtime) = audio_meta::stamp(file);
        let read = tokio::task::spawn_blocking(move || {
            let format = format_of(&path)?;
            let meta = read_meta(&path, &format)?;
            Some(Scanned { path, format, meta, size, mtime })
        })
        .await
        .ok()
        .flatten();
        if let Some(mut s) = read {
            if s.format == "pdf" && s.meta.cover.is_none() {
                s.meta.cover = pdf_cover(&s.path, &settings).await;
            }
            scanned.push(s);
        }
        progress.tick(i + 1).await;
        progress.go_on()?;
    }
    progress.phase("saving", scanned.len()).await;
    let books = merge(scanned);
    db::persist(&pool, library.id, &books).await.map_err(|e| e.to_string())?;
    progress.tick(books.len()).await;
    Ok(())
}

// External tools -------------------------------------------------------------

fn tool(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|d| d.join(&exe)).find(|p| p.is_file())
}

async fn run(program: &Path, args: &[&std::ffi::OsStr], limit: usize, seconds: u64) -> Option<Vec<u8>> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).kill_on_drop(true).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let output = tokio::time::timeout(Duration::from_secs(seconds), cmd.output()).await.ok()?.ok()?;
    (output.status.success() && output.stdout.len() <= limit).then_some(output.stdout)
}

/// Faza 33: the picture inside one file (for "cover from the file").
pub(crate) async fn file_cover(path: &Path, format: &str) -> Option<Vec<u8>> {
    let (p, f) = (path.to_path_buf(), format.to_string());
    let found = tokio::task::spawn_blocking(move || read_meta(&p, &f).and_then(|m| m.cover)).await.ok().flatten();
    match found {
        Some((bytes, _)) => Some(bytes),
        None if format == "pdf" => pdf_cover(path, &Default::default()).await.map(|c| c.0),
        None => None,
    }
}

/// The first page of a PDF as a small JPEG, when Poppler's `pdftoppm` is
/// installed.
async fn pdf_cover(path: &Path, _settings: &lisek_core::playback_settings::PlaybackSettings) -> Option<(Vec<u8>, String)> {
    let program = tool("pdftoppm")?;
    let args: Vec<&std::ffi::OsStr> = ["-jpeg", "-f", "1", "-l", "1", "-scale-to", "600", "-singlefile"].iter().map(std::ffi::OsStr::new).chain([path.as_os_str()]).collect();
    let bytes = run(&program, &args, 2 * 1024 * 1024, 20).await?;
    (!bytes.is_empty()).then(|| (bytes, "image/jpeg".to_string()))
}

/// What can turn which formats into something the reader opens.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Converters {
    /// Calibre's `ebook-convert`: MOBI, AZW, AZW3, DOCX, RTF, LIT → EPUB.
    pub ebook_convert: bool,
    /// DjVuLibre's `ddjvu`: DJVU → PDF.
    pub ddjvu: bool,
    /// `bsdtar`, `7z` or `unrar`: CBR pages.
    pub rar: bool,
}

pub fn converters() -> Converters {
    Converters { ebook_convert: tool("ebook-convert").is_some(), ddjvu: tool("ddjvu").is_some(), rar: rar_tool().is_some() }
}

fn rar_tool() -> Option<(&'static str, PathBuf)> {
    ["bsdtar", "7z", "unrar"].into_iter().find_map(|n| tool(n).map(|p| (n, p)))
}

async fn rar_list(path: &Path) -> Option<Vec<String>> {
    let (name, program) = rar_tool()?;
    let args: Vec<&std::ffi::OsStr> = match name {
        "bsdtar" => vec!["-tf".as_ref(), path.as_os_str()],
        "7z" => vec!["l".as_ref(), "-ba".as_ref(), "-slt".as_ref(), path.as_os_str()],
        _ => vec!["lb".as_ref(), path.as_os_str()],
    };
    let out = String::from_utf8_lossy(&run(&program, &args, 8 * 1024 * 1024, 30).await?).into_owned();
    let names: Vec<String> = if name == "7z" {
        out.lines().filter_map(|l| l.strip_prefix("Path = ")).map(str::to_string).collect()
    } else {
        out.lines().map(str::to_string).collect()
    };
    let mut pages: Vec<String> = names.into_iter().filter(|n| formats::safe_name(n) && formats::is_image_name(n)).take(formats::MAX_ENTRIES).collect();
    pages.sort_by(|a, b| lisek_db::text::natural_cmp(a, b));
    Some(pages)
}

async fn rar_entry(path: &Path, entry: &str) -> Option<Vec<u8>> {
    if !formats::safe_name(entry) {
        return None;
    }
    let (name, program) = rar_tool()?;
    let args: Vec<&std::ffi::OsStr> = match name {
        "bsdtar" => vec!["-xOf".as_ref(), path.as_os_str(), entry.as_ref()],
        "7z" => vec!["e".as_ref(), "-so".as_ref(), path.as_os_str(), entry.as_ref()],
        _ => vec!["p".as_ref(), "-inul".as_ref(), path.as_os_str(), entry.as_ref()],
    };
    run(&program, &args, formats::MAX_IMAGE as usize, 30).await
}

fn cbr_meta(path: &Path) -> Result<BookMeta, &'static str> {
    // Without a ZIP inside, the pages are counted when the comic opens.
    let _ = path;
    Ok(BookMeta::default())
}

fn cache_dir() -> PathBuf {
    std::env::temp_dir().join("lisek-ebooks")
}

/// Converts a file (tier 2), cached in the temp folder by id, size and
/// time. `None` when the tool is missing or fails.
async fn converted(file_id: Uuid, path: &Path, format: &str) -> Result<(PathBuf, &'static str), &'static str> {
    let meta = tokio::fs::metadata(path).await.map_err(|_| "file_unavailable")?;
    if meta.len() > 300 * 1024 * 1024 {
        return Err("file_too_large");
    }
    let stamp = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let (program, ext) = match format {
        "djvu" => (tool("ddjvu").ok_or("converter_missing")?, "pdf"),
        "mobi" | "azw" | "azw3" | "docx" | "rtf" | "lit" => (tool("ebook-convert").ok_or("converter_missing")?, "epub"),
        _ => return Err("not_convertible"),
    };
    let dir = cache_dir();
    tokio::fs::create_dir_all(&dir).await.map_err(|_| "conversion_failed")?;
    let out = dir.join(format!("{file_id}-{}-{stamp}.{ext}", meta.len()));
    if tokio::fs::metadata(&out).await.is_ok_and(|m| m.len() > 0) {
        return Ok((out, ext));
    }
    let partial = dir.join(format!("{file_id}-{}.part.{ext}", Uuid::new_v4()));
    let args: Vec<&std::ffi::OsStr> = if ext == "pdf" { vec!["-format=pdf".as_ref(), path.as_os_str(), partial.as_os_str()] } else { vec![path.as_os_str(), partial.as_os_str()] };
    let mut cmd = tokio::process::Command::new(&program);
    cmd.args(&args).kill_on_drop(true).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let ok = tokio::time::timeout(Duration::from_secs(300), cmd.status()).await.ok().and_then(Result::ok).is_some_and(|s| s.success());
    if !ok || tokio::fs::rename(&partial, &out).await.is_err() {
        let _ = tokio::fs::remove_file(&partial).await;
        return Err("conversion_failed");
    }
    Ok((out, ext))
}

// API ----------------------------------------------------------------------

#[derive(Debug)]
pub struct EbookError(StatusCode, &'static str);

impl IntoResponse for EbookError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error_code": self.1 }))).into_response()
    }
}

impl From<lisek_db::DbError> for EbookError {
    fn from(e: lisek_db::DbError) -> Self {
        tracing::error!(error = %e, "e-books database error");
        EbookError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

fn not_found() -> EbookError {
    EbookError(StatusCode::NOT_FOUND, "not_found")
}

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, EbookError> {
    state.pool().ok_or(EbookError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

async fn visible_book(pool: &lisek_db::PgPool, auth: &AuthUser, book_id: Uuid) -> Result<(), EbookError> {
    let library_id = db::library_of(pool, book_id).await?.ok_or_else(not_found)?;
    if auth.access.allows_library(library_id) { Ok(()) } else { Err(not_found()) }
}

async fn visible_file(pool: &lisek_db::PgPool, auth: &AuthUser, file_id: Uuid) -> Result<(Uuid, PathBuf, String), EbookError> {
    let (book, library_id, path, format) = db::file(pool, file_id).await?.ok_or_else(not_found)?;
    if !auth.access.allows_library(library_id) {
        return Err(not_found());
    }
    Ok((book, PathBuf::from(path), format))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct BooksQuery {
    pub q: Option<String>,
    /// `in_progress`, `unread`, `finished`.
    pub filter: Option<String>,
    /// `title`, `author`, `series`, `recent`, `read`.
    pub sort: Option<String>,
}

#[utoipa::path(get,path="/api/ebooks/{library_id}/books",tag="ebooks",params(("library_id"=Uuid,Path),BooksQuery),responses((status=200,body=Vec<db::EbookRow>),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn books(auth: AuthUser, State(state): State<SharedState>, UrlPath(library_id): UrlPath<Uuid>, Query(q): Query<BooksQuery>) -> Result<Json<Vec<db::EbookRow>>, EbookError> {
    let pool = pool(&state)?;
    let library = lisek_db::get_library(&pool, library_id).await?.ok_or_else(not_found)?;
    if library.library_type != EBOOKS || !auth.access.allows_library(library_id) {
        return Err(not_found());
    }
    let query = q.q.map(|v| v.trim().chars().take(200).collect::<String>()).filter(|v| !v.is_empty());
    Ok(Json(db::books(&pool, auth.user.id, library_id, query.as_deref(), q.filter.as_deref().unwrap_or(""), q.sort.as_deref().unwrap_or("title")).await?))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReaderFile {
    #[serde(flatten)]
    pub file: db::EbookFileRow,
    /// `epub`, `pdf`, `comic`, `html`, `text`, `convert` or `download`.
    pub reader: String,
    /// For `convert`: the server has the tool (else download only).
    pub convertible: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EbookDetail {
    pub book: db::EbookRow,
    pub files: Vec<ReaderFile>,
    pub progress: Option<db::EbookProgress>,
    pub annotations: Vec<db::EbookAnnotation>,
}

#[utoipa::path(get,path="/api/ebooks/books/{book_id}",tag="ebooks",params(("book_id"=Uuid,Path)),responses((status=200,body=EbookDetail),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn book(auth: AuthUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>) -> Result<Json<EbookDetail>, EbookError> {
    let pool = pool(&state)?;
    visible_book(&pool, &auth, book_id).await?;
    let book = db::book(&pool, auth.user.id, book_id).await?.ok_or_else(not_found)?;
    let tools = converters();
    let mut files: Vec<ReaderFile> = db::files(&pool, book_id)
        .await?
        .into_iter()
        .map(|file| {
            let reader = reader_for(&file.format);
            let convertible = match file.format.as_str() {
                "djvu" => tools.ddjvu,
                "cbr" => true,
                _ => reader == "convert" && tools.ebook_convert,
            };
            ReaderFile { file, reader: reader.into(), convertible }
        })
        .collect();
    // The reader opens the best format first.
    let order = |r: &ReaderFile| match r.reader.as_str() {
        "epub" => 0,
        "comic" => 1,
        "pdf" => 2,
        "html" => 3,
        "convert" if r.convertible => 4,
        "text" => 5,
        _ => 9,
    };
    files.sort_by_key(order);
    // Faza 33: the format chosen by hand opens first.
    if let Some(first) = book.default_file_id
        && let Some(at) = files.iter().position(|f| f.file.id == first)
    {
        let chosen = files.remove(at);
        files.insert(0, chosen);
    }
    Ok(Json(EbookDetail {
        book,
        files,
        progress: db::progress(&pool, auth.user.id, book_id).await?,
        annotations: db::annotations(&pool, auth.user.id, book_id).await?,
    }))
}

#[utoipa::path(get,path="/api/ebooks/books/{book_id}/cover",tag="ebooks",params(("book_id"=Uuid,Path)),responses((status=200,description="Picture"),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn cover(auth: AuthUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>) -> Result<Response, EbookError> {
    let pool = pool(&state)?;
    let (library_id, bytes, _) = db::cover(&pool, book_id).await?.ok_or_else(not_found)?;
    if !auth.access.allows_library(library_id) {
        return Err(not_found());
    }
    cover_picture(&pool, book_id, bytes).await.ok_or_else(not_found)
}

async fn cover_picture(pool: &lisek_db::PgPool, book_id: Uuid, scanned: Option<Vec<u8>>) -> Option<Response> {
    // Faza 33: a cover chosen by hand wins.
    if let Some(custom) = crate::book_edit::custom_cover_response(pool, lisek_db::book_edit::BookTable::Ebooks, book_id).await {
        return Some(custom);
    }
    scanned.map(audio_meta::picture_response)
}

/// A book's cover; the caller has checked access (Faza 52).
pub(crate) async fn picture(pool: &lisek_db::PgPool, book_id: Uuid) -> Option<Response> {
    let (_, scanned, _) = db::cover(pool, book_id).await.ok()??;
    cover_picture(pool, book_id, scanned).await
}

#[utoipa::path(get,path="/api/ebooks/files/{file_id}/download",tag="ebooks",params(("file_id"=Uuid,Path)),responses((status=200,description="The original file"),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn download(auth: AuthUser, State(state): State<SharedState>, UrlPath(file_id): UrlPath<Uuid>, headers: HeaderMap) -> Result<Response, EbookError> {
    let pool = pool(&state)?;
    let (_, path, _) = visible_file(&pool, &auth, file_id).await?;
    let name = file_name(&path);
    Ok(audio_meta::serve_file(&path, &headers, "application/octet-stream", audio_meta::Disposition::Attachment(&name)).await)
}

/// The file's own name, for `Content-Disposition`.
fn file_name(path: &Path) -> String {
    path.file_name().and_then(|n| n.to_str()).unwrap_or("book").to_string()
}

/// A page of HTML from a book: cleaned, no scripts, nothing loaded from
/// elsewhere, only inline styles and `data:` pictures.
fn html_response(html: String, name: &str) -> Response {
    let page = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"></head><body>{html}</body></html>"
    );
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
            (header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'; img-src data:; style-src 'unsafe-inline'".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CACHE_CONTROL, "private, max-age=600".to_string()),
            (header::CONTENT_DISPOSITION, audio_meta::inline(name)),
        ],
        page,
    )
        .into_response()
}

/// The file for the reader: EPUB and PDF as they are (with ranges), FB2
/// and HTML as cleaned HTML, TXT as UTF-8 text.
#[utoipa::path(get,path="/api/ebooks/files/{file_id}/content",tag="ebooks",params(("file_id"=Uuid,Path)),responses((status=200,description="Book content"),(status=401),(status=404),(status=415)),security(("lisek_auth"=[])))]
pub async fn content(auth: AuthUser, State(state): State<SharedState>, UrlPath(file_id): UrlPath<Uuid>, headers: HeaderMap) -> Result<Response, EbookError> {
    let pool = pool(&state)?;
    let (_, path, format) = visible_file(&pool, &auth, file_id).await?;
    let name = file_name(&path);
    let shown = audio_meta::Disposition::Inline(&name);
    match format.as_str() {
        "epub" => Ok(audio_meta::serve_file(&path, &headers, "application/epub+zip", shown).await),
        "pdf" => Ok(audio_meta::serve_file(&path, &headers, "application/pdf", shown).await),
        "fb2" | "fb2.zip" => {
            let html = tokio::task::spawn_blocking(move || {
                let bytes = formats::decode_xml(&formats::fb2_bytes(&path).ok()?);
                formats::parse_xml(&bytes).map(|root| formats::fb2_html(&root))
            })
            .await
            .ok()
            .flatten()
            .ok_or(EbookError(StatusCode::UNPROCESSABLE_ENTITY, "bad_book"))?;
            Ok(html_response(html, &name))
        }
        "html" | "htm" | "txt" => {
            let meta = tokio::fs::metadata(&path).await.map_err(|_| not_found())?;
            if meta.len() > 32 * 1024 * 1024 {
                return Err(EbookError(StatusCode::PAYLOAD_TOO_LARGE, "file_too_large"));
            }
            let text = formats::decode_text(&tokio::fs::read(&path).await.map_err(|_| not_found())?);
            if format == "txt" {
                return Ok((
                    [
                        (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_string()),
                        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                        (header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'".to_string()),
                        (header::CONTENT_DISPOSITION, audio_meta::inline(&name)),
                    ],
                    text,
                )
                    .into_response());
            }
            let body = text.find("<body").and_then(|s| text[s..].find('>').map(|e| s + e + 1)).map(|s| &text[s..text.rfind("</body").unwrap_or(text.len()).max(s)]).unwrap_or(&text);
            Ok(html_response(formats::sanitize_html(body), &name))
        }
        _ => Err(EbookError(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_readable")),
    }
}

/// Tier 2: the file converted to EPUB (or PDF for DJVU).
#[utoipa::path(get,path="/api/ebooks/files/{file_id}/epub",tag="ebooks",params(("file_id"=Uuid,Path)),responses((status=200,description="Converted book"),(status=401),(status=404),(status=501,description="converter_missing")),security(("lisek_auth"=[])))]
pub async fn convert(auth: AuthUser, State(state): State<SharedState>, UrlPath(file_id): UrlPath<Uuid>, headers: HeaderMap) -> Result<Response, EbookError> {
    let pool = pool(&state)?;
    let (_, path, format) = visible_file(&pool, &auth, file_id).await?;
    match converted(file_id, &path, &format).await {
        Ok((out, ext)) => {
            let name = format!("{}.{ext}", path.file_stem().and_then(|n| n.to_str()).unwrap_or("book"));
            Ok(audio_meta::serve_file(&out, &headers, if ext == "pdf" { "application/pdf" } else { "application/epub+zip" }, audio_meta::Disposition::Inline(&name)).await)
        }
        Err("converter_missing") => Err(EbookError(StatusCode::NOT_IMPLEMENTED, "converter_missing")),
        Err("not_convertible") => Err(EbookError(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_convertible")),
        Err(code) => Err(EbookError(StatusCode::UNPROCESSABLE_ENTITY, code)),
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ComicInfo {
    pub pages: usize,
    pub right_to_left: bool,
}

async fn comic_pages(path: &Path, format: &str) -> Result<Vec<String>, EbookError> {
    let path2 = path.to_path_buf();
    if let Some(pages) = tokio::task::spawn_blocking(move || formats::open_zip(&path2).ok().map(|z| formats::comic_pages(&z))).await.ok().flatten() {
        return Ok(pages);
    }
    if format == "cbr" {
        return rar_list(path).await.ok_or(EbookError(StatusCode::NOT_IMPLEMENTED, "converter_missing"));
    }
    Err(EbookError(StatusCode::UNPROCESSABLE_ENTITY, "bad_book"))
}

#[utoipa::path(get,path="/api/ebooks/files/{file_id}/pages",tag="ebooks",params(("file_id"=Uuid,Path)),responses((status=200,body=ComicInfo),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn pages(auth: AuthUser, State(state): State<SharedState>, UrlPath(file_id): UrlPath<Uuid>) -> Result<Json<ComicInfo>, EbookError> {
    let pool = pool(&state)?;
    let (book, path, format) = visible_file(&pool, &auth, file_id).await?;
    let pages = comic_pages(&path, &format).await?;
    let rtl = db::book(&pool, auth.user.id, book).await?.is_some_and(|b| b.right_to_left);
    Ok(Json(ComicInfo { pages: pages.len(), right_to_left: rtl }))
}

#[utoipa::path(get,path="/api/ebooks/files/{file_id}/page/{page}",tag="ebooks",params(("file_id"=Uuid,Path),("page"=usize,Path)),responses((status=200,description="Picture"),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn page(auth: AuthUser, State(state): State<SharedState>, UrlPath((file_id, page)): UrlPath<(Uuid, usize)>) -> Result<Response, EbookError> {
    let pool = pool(&state)?;
    let (_, path, format) = visible_file(&pool, &auth, file_id).await?;
    let pages = comic_pages(&path, &format).await?;
    let name = pages.get(page).ok_or_else(not_found)?.clone();
    let path2 = path.clone();
    let name2 = name.clone();
    let bytes = match tokio::task::spawn_blocking(move || formats::open_zip(&path2).ok().map(|mut z| formats::read_entry(&mut z, &name2, formats::MAX_IMAGE))).await.ok().flatten() {
        Some(Ok(bytes)) => bytes,
        Some(Err(code)) => return Err(EbookError(StatusCode::UNPROCESSABLE_ENTITY, code)),
        None => rar_entry(&path, &name).await.ok_or(EbookError(StatusCode::UNPROCESSABLE_ENTITY, "bad_book"))?,
    };
    Ok(audio_meta::picture_response(bytes))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[schema(as = EbookProgressRequest)]
pub struct ProgressRequest {
    pub file_id: Option<Uuid>,
    pub locator: String,
    pub fraction: f32,
    pub finished: Option<bool>,
}

#[utoipa::path(put,path="/api/ebooks/books/{book_id}/progress",tag="ebooks",params(("book_id"=Uuid,Path)),request_body=ProgressRequest,responses((status=204),(status=400),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn progress(auth: AuthUser, State(state): State<SharedState>, headers: axum::http::HeaderMap, UrlPath(book_id): UrlPath<Uuid>, Json(body): Json<ProgressRequest>) -> Result<StatusCode, EbookError> {
    let pool = pool(&state)?;
    visible_book(&pool, &auth, book_id).await?;
    if !body.fraction.is_finite() || !(0.0..=1.0).contains(&body.fraction) || body.locator.chars().count() > 2000 {
        return Err(EbookError(StatusCode::BAD_REQUEST, "invalid_progress"));
    }
    db::save_progress(&pool, auth.user.id, book_id, body.file_id, &body.locator, body.fraction, body.finished).await?;
    // Faza 35: reading time for the statistics.
    crate::analytics::book_progress(&pool, &auth, lisek_db::analytics::collect::ActivityKind::Ebook, book_id, f64::from(body.fraction), body.finished == Some(true), &headers).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct AnnotationRequest {
    pub kind: Option<String>,
    pub locator: Option<String>,
    pub quote: Option<String>,
    pub note: Option<String>,
    pub color: Option<String>,
}

fn limited(value: Option<String>, max: usize) -> Result<Option<String>, EbookError> {
    let value = value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if value.as_ref().is_some_and(|v| v.chars().count() > max) {
        return Err(EbookError(StatusCode::BAD_REQUEST, "text_too_long"));
    }
    Ok(value)
}

const COLORS: [&str; 4] = ["yellow", "green", "blue", "pink"];

#[utoipa::path(post,path="/api/ebooks/books/{book_id}/annotations",tag="ebooks",params(("book_id"=Uuid,Path)),request_body=AnnotationRequest,responses((status=201,body=db::EbookAnnotation),(status=400),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn add_annotation(auth: AuthUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>, Json(body): Json<AnnotationRequest>) -> Result<(StatusCode, Json<db::EbookAnnotation>), EbookError> {
    let pool = pool(&state)?;
    visible_book(&pool, &auth, book_id).await?;
    let kind = body.kind.unwrap_or_default();
    if !matches!(kind.as_str(), "bookmark" | "highlight" | "note") {
        return Err(EbookError(StatusCode::BAD_REQUEST, "invalid_annotation"));
    }
    let locator = limited(body.locator, 2000)?.ok_or(EbookError(StatusCode::BAD_REQUEST, "invalid_annotation"))?;
    let color = body.color.filter(|c| COLORS.contains(&c.as_str()));
    if db::annotations(&pool, auth.user.id, book_id).await?.len() >= 5000 {
        return Err(EbookError(StatusCode::BAD_REQUEST, "too_many_annotations"));
    }
    let row = db::add_annotation(&pool, auth.user.id, book_id, &kind, &locator, limited(body.quote, 4000)?.as_deref(), limited(body.note, 4000)?.as_deref(), color.as_deref()).await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[utoipa::path(put,path="/api/ebooks/annotations/{annotation_id}",tag="ebooks",params(("annotation_id"=Uuid,Path)),request_body=AnnotationRequest,responses((status=204),(status=400),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn update_annotation(auth: AuthUser, State(state): State<SharedState>, UrlPath(id): UrlPath<Uuid>, Json(body): Json<AnnotationRequest>) -> Result<StatusCode, EbookError> {
    let pool = pool(&state)?;
    let color = body.color.filter(|c| COLORS.contains(&c.as_str()));
    if !db::update_annotation(&pool, auth.user.id, id, limited(body.note, 4000)?.as_deref(), color.as_deref()).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/ebooks/annotations/{annotation_id}",tag="ebooks",params(("annotation_id"=Uuid,Path)),responses((status=204),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn delete_annotation(auth: AuthUser, State(state): State<SharedState>, UrlPath(id): UrlPath<Uuid>) -> Result<StatusCode, EbookError> {
    let pool = pool(&state)?;
    if !db::delete_annotation(&pool, auth.user.id, id).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/ebooks/continue",tag="ebooks",responses((status=200,body=Vec<db::EbookRow>),(status=401)),security(("lisek_auth"=[])))]
pub async fn continue_reading(auth: AuthUser, State(state): State<SharedState>) -> Result<Json<Vec<db::EbookRow>>, EbookError> {
    let pool = pool(&state)?;
    let (libraries, ..) = auth.access.binds();
    Ok(Json(db::continue_reading(&pool, auth.user.id, libraries, 20).await?))
}

#[utoipa::path(get,path="/api/ebooks/converters",tag="ebooks",responses((status=200,body=Converters),(status=401)),security(("lisek_auth"=[])))]
pub async fn tools(_auth: AuthUser) -> Json<Converters> {
    Json(converters())
}

/// Faza 33: the form's fields and the fields to bring back from the files.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct EbookEditRequest {
    #[serde(flatten)]
    pub edit: EbookEdit,
    /// Fields to take from the files again (they are unlocked).
    #[serde(default)]
    pub restore: Vec<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EbookEditResponse {
    #[serde(flatten)]
    pub edit: EbookEdit,
    /// Fields later scans keep (edited by hand).
    pub locked_fields: Vec<String>,
}

#[utoipa::path(put,path="/api/admin/ebooks/books/{book_id}",tag="admin",params(("book_id"=Uuid,Path)),request_body=EbookEditRequest,responses((status=200,body=EbookEditResponse),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn edit(_admin: AdminUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>, Json(request): Json<EbookEditRequest>) -> Result<Json<EbookEditResponse>, EbookError> {
    let pool = pool(&state)?;
    if request.restore.iter().any(|f| !db::EDITABLE.contains(&f.as_str())) {
        return Err(EbookError(StatusCode::BAD_REQUEST, "invalid_restore"));
    }
    let body = request.edit;
    let title = body.title.trim().to_string();
    if title.is_empty() || title.chars().count() > 300 || body.year.is_some_and(|y| !(1000..=2200).contains(&y)) || body.series_index.is_some_and(|i| !i.is_finite() || i < 0.0) {
        return Err(EbookError(StatusCode::BAD_REQUEST, "invalid_book"));
    }
    let edit = EbookEdit {
        title,
        author: limited(body.author, 300)?,
        series: limited(body.series, 300)?,
        series_index: body.series_index,
        year: body.year,
        description: limited(body.description, 20_000)?,
        language: limited(body.language, 35)?,
        publisher: limited(body.publisher, 300)?,
        isbn: limited(body.isbn, 40)?,
        genre: limited(body.genre, 100)?,
    };
    if edit.isbn.as_ref().is_some_and(|v| !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ' ')) {
        return Err(EbookError(StatusCode::BAD_REQUEST, "invalid_isbn"));
    }
    let (edit, locked_fields) = db::edit(&pool, book_id, &edit, &request.restore).await?.ok_or_else(not_found)?;
    Ok(Json(EbookEditResponse { edit, locked_fields }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scanned(path: &str, format: &str, title: Option<&str>, author: Option<&str>) -> Scanned {
        Scanned {
            path: PathBuf::from(path),
            format: format.into(),
            meta: BookMeta { title: title.map(str::to_string), author: author.map(str::to_string), ..Default::default() },
            size: None,
            mtime: None,
        }
    }

    #[test]
    fn formats_of_one_book_become_one_book() {
        let books = merge(vec![
            scanned("/b/Prus/Lalka.epub", "epub", Some("Lalka"), Some("Bolesław Prus")),
            scanned("/b/Prus/Lalka.pdf", "pdf", None, None),
            scanned("/b/inne/lalka-skan.mobi", "mobi", Some("LALKA"), Some("Bolesław Prus")),
            scanned("/b/Sienkiewicz - Potop.txt", "txt", None, None),
            scanned("/b/Sienkiewicz - Potop.fb2", "fb2", Some("Potop"), Some("Henryk Sienkiewicz")),
            scanned("/b/x/Lalka.epub", "epub", Some("Lalka"), Some("Inny Autor")),
        ]);
        assert_eq!(books.len(), 3, "{books:#?}");
        let lalka = books.iter().find(|b| b.author.as_deref() == Some("Bolesław Prus")).unwrap();
        let mut formats: Vec<&str> = lalka.files.iter().map(|f| f.format.as_str()).collect();
        formats.sort();
        assert_eq!(formats, ["epub", "mobi", "pdf"]);
        let potop = books.iter().find(|b| b.title == "Potop").unwrap();
        assert_eq!((potop.author.as_deref(), potop.files.len()), (Some("Henryk Sienkiewicz"), 2));
        assert!(books.iter().any(|b| b.author.as_deref() == Some("Inny Autor")), "same title, other author: another book");
    }

    #[test]
    fn readers_per_format() {
        assert_eq!(reader_for("epub"), "epub");
        assert_eq!(reader_for("cbr"), "comic");
        assert_eq!(reader_for("fb2.zip"), "html");
        assert_eq!(reader_for("azw3"), "convert");
        assert_eq!(reader_for("djvu"), "convert");
        assert_eq!(split_stem("Prus - Lalka"), (Some("Prus".into()), "Lalka".into()));
        assert_eq!(stem_of(Path::new("/a/Potop.fb2.zip"), "fb2.zip"), "Potop");
    }
}
