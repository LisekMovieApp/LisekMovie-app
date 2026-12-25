//! Faza 28: audiobook libraries.
//!
//! A book is either a folder of audio files (its chapters, in natural
//! order: "Rozdział 2" before "Rozdział 10"; `CD1`/`CD2` folders inside
//! belong to it) or one file with chapters of its own (an m4b). The
//! player plays the files one after another in book time; positions are
//! stored per account and the last write wins, so another device picks
//! the book up where it was left.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::json::Json;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use lisek_db::audiobooks::{self as db, AudiobookEdit, BookInput, FileInput};
use lisek_db::text::natural_cmp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::audio_meta::{self, AudioMeta, year_of};
use crate::auth::{AdminUser, AuthUser};
use crate::music::FileFacts;
use crate::scan_jobs::Progress;
use crate::state::SharedState;

pub const AUDIOBOOKS: &str = "audiobooks";
const EXTENSIONS: &[&str] = &["m4b", "mp3", "m4a", "ogg", "oga", "opus", "flac", "aac", "wav", "wma", "mka"];

fn is_disc_folder(name: &str) -> bool {
    let lower = lisek_db::text::fold(name.trim());
    ["cd", "disc", "disk", "dysk", "plyta", "czesc", "part"].iter().any(|p| {
        lower.strip_prefix(p).is_some_and(|rest| {
            let rest = rest.trim_start_matches([' ', '-', '_', '.']);
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
        })
    })
}

/// Which book a file belongs to: a file with chapters of its own (or the
/// only file of its folder) is a book; otherwise its folder is (a disc
/// folder counts as its parent).
fn book_source(file: &FileFacts, files_in_folder: usize) -> PathBuf {
    let own_chapters = file.meta.chapters.len() >= 2;
    let parent = file.path.parent().unwrap_or(Path::new("")).to_path_buf();
    if own_chapters || files_in_folder == 1 && !parent.file_name().and_then(|n| n.to_str()).is_some_and(is_disc_folder) {
        return file.path.clone();
    }
    match parent.file_name().and_then(|n| n.to_str()) {
        Some(name) if is_disc_folder(name) => parent.parent().map(Path::to_path_buf).unwrap_or(parent),
        _ => parent,
    }
}

/// "Autor - Tytuł (2019)" → (author, title, year).
fn split_name(name: &str) -> (Option<String>, String, Option<i32>) {
    let mut rest = name.trim().replace('_', " ");
    let mut year = None;
    if let Some(open) = rest.rfind(['(', '['])
        && rest[open + 1..].trim_end_matches([')', ']']).trim().len() == 4
        && let Some(y) = year_of(&rest[open + 1..])
    {
        year = Some(y);
        rest = rest[..open].trim().to_string();
    }
    match rest.split_once(" - ") {
        Some((a, t)) if !a.trim().is_empty() && !t.trim().is_empty() => (Some(a.trim().to_string()), t.trim().to_string(), year),
        _ => (None, rest, year),
    }
}

fn read_small_text(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Builds the books from the scanned files.
pub fn assemble(files: Vec<FileFacts>) -> Vec<BookInput> {
    let mut per_folder: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for f in &files {
        *per_folder.entry(f.path.parent().unwrap_or(Path::new("")).to_path_buf()).or_default() += 1;
    }
    let mut books: BTreeMap<PathBuf, Vec<FileFacts>> = BTreeMap::new();
    for f in files {
        let count = per_folder[f.path.parent().unwrap_or(Path::new(""))];
        books.entry(book_source(&f, count)).or_default().push(f);
    }
    books
        .into_iter()
        .map(|(source, mut files)| {
            files.sort_by(|a, b| {
                let ra = a.path.strip_prefix(&source).unwrap_or(&a.path).to_string_lossy().into_owned();
                let rb = b.path.strip_prefix(&source).unwrap_or(&b.path).to_string_lossy().into_owned();
                natural_cmp(&ra, &rb)
            });
            build_book(source, files)
        })
        .collect()
}

fn build_book(source: PathBuf, files: Vec<FileFacts>) -> BookInput {
    let single = files.len() == 1 && source == files[0].path;
    let folder = if single { source.parent().unwrap_or(Path::new("")).to_path_buf() } else { source.clone() };
    let first = files[0].meta.clone();
    let tag = |names: &[&str]| files.iter().find_map(|f| f.meta.tag(names).map(str::to_string));
    let name = if single { source.file_stem() } else { source.file_name() }.and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let (name_author, name_title, name_year) = split_name(&name);
    let author_folder = folder.parent().map(|p| if single { folder.as_path() } else { p }).and_then(|p| p.file_name()).and_then(|n| n.to_str()).map(str::to_string);
    let title = tag(&["album"])
        .or_else(|| if single { first.tag(&["title"]).map(str::to_string) } else { None })
        .unwrap_or(name_title);
    let author = tag(&["album_artist", "albumartist", "artist", "author", "writer"]).or(name_author).or(author_folder.filter(|_| !single));
    let mut chapters: Vec<(String, f64)> = Vec::new();
    let mut inputs = Vec::with_capacity(files.len());
    let mut offset = 0.0;
    for (i, f) in files.iter().enumerate() {
        let duration = f.meta.duration.unwrap_or(0.0);
        if f.meta.chapters.len() >= 2 || (single && !f.meta.chapters.is_empty()) {
            for (n, (start, t)) in f.meta.chapters.iter().enumerate() {
                let t = if t.is_empty() { format!("Rozdział {}", n + 1) } else { t.clone() };
                chapters.push((t, offset + start));
            }
        } else {
            let stem = f.path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().replace('_', " ");
            let t = f.meta.tag(&["title"]).map(str::to_string).filter(|t| files.len() == 1 || Some(t.as_str()) != f.meta.tag(&["album"])).unwrap_or(stem);
            chapters.push((if t.trim().is_empty() { format!("Rozdział {}", i + 1) } else { t }, offset));
        }
        inputs.push(FileInput {
            file_path: f.path.to_string_lossy().into_owned(),
            offset_seconds: offset,
            duration_seconds: duration,
            codec: f.meta.codec.clone(),
            file_size: f.size,
            file_mtime: f.mtime,
            tags: serde_json::to_value(&f.meta).unwrap_or_default(),
            has_picture: f.meta.has_picture,
        });
        offset += duration;
    }
    chapters.dedup_by(|b, a| (b.1 - a.1).abs() < 0.5);
    // A single file prefers its own picture (several books may share the
    // folder), then `<name>.jpg`, then the folder's cover.
    let own = ["jpg", "jpeg", "png", "webp"].iter().map(|e| source.with_extension(e)).find(|p| single && p.is_file());
    let cover = if single && first.has_picture { None } else { own.or_else(|| audio_meta::folder_cover(&folder)) };
    let (cover_path, cover_embedded) = match cover {
        Some(p) => (Some(p.to_string_lossy().into_owned()), false),
        None => match files.iter().find(|f| f.meta.has_picture) {
            Some(f) => (Some(f.path.to_string_lossy().into_owned()), true),
            None => (None, false),
        },
    };
    let series_tag = tag(&["series", "mvnm", "grouping", "show"]);
    let series_index = tag(&["series-part", "series_part", "mvin", "part", "volume"]).and_then(|v| v.split('/').next().and_then(|v| v.trim().replace(',', ".").parse::<f64>().ok()));
    BookInput {
        source_path: source.to_string_lossy().into_owned(),
        title,
        author,
        narrator: tag(&["narrator", "narratedby", "reader", "composer"]).or_else(|| read_small_text(&folder.join("reader.txt"))),
        series: series_tag,
        series_index,
        year: tag(&["date", "year", "originaldate"]).and_then(|y| year_of(&y)).or(name_year),
        description: tag(&["description", "synopsis", "comment", "desc", "summary"]).or_else(|| read_small_text(&folder.join("desc.txt")).or_else(|| read_small_text(&folder.join("description.txt")))),
        genre: tag(&["genre"]),
        language: tag(&["language", "lang"]).map(|l| l.chars().take(35).collect()),
        publisher: tag(&["publisher", "label", "organization"]).map(|l| l.chars().take(300).collect()),
        isbn: tag(&["isbn", "asin", "audible_asin"]).map(|l| l.chars().take(40).collect()),
        cover_path,
        cover_embedded,
        duration_seconds: offset,
        files: inputs,
        chapters,
    }
}

/// Scans an audiobook library.
pub(crate) async fn scan(progress: &mut Progress<'_>, library: &lisek_core::Library) -> Result<(), String> {
    let pool = progress.pool.clone();
    let settings = lisek_db::playback::settings(&pool).await.map_err(|e| e.to_string())?;
    progress.phase("walking", 0).await;
    let roots = library.root_paths.clone();
    let files = tokio::task::spawn_blocking(move || lisek_library::scanner::walk_files(&roots, EXTENSIONS, false, |_| {}))
        .await
        .map_err(|_| "scan_task_failed")?;
    let stored = db::stored_files(&pool, library.id).await.map_err(|e| e.to_string())?;
    progress.phase("probing", files.len()).await;
    let probed = crate::music::probe_all(progress, &files, &settings, |path, size, mtime| {
        stored
            .get(path)
            .filter(|s| s.file_size == size && s.file_mtime == mtime)
            .and_then(|s| serde_json::from_value::<AudioMeta>(s.tags.clone()).ok())
    })
    .await;
    progress.go_on()?;
    progress.phase("saving", probed.len()).await;
    let books = tokio::task::block_in_place(|| assemble(probed));
    db::persist(&pool, library.id, &books).await.map_err(|e| e.to_string())?;
    progress.tick(books.len()).await;
    Ok(())
}

// API ----------------------------------------------------------------------

#[derive(Debug)]
pub struct BookError(StatusCode, &'static str);

impl IntoResponse for BookError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error_code": self.1 }))).into_response()
    }
}

impl From<lisek_db::DbError> for BookError {
    fn from(e: lisek_db::DbError) -> Self {
        tracing::error!(error = %e, "audiobooks database error");
        BookError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

fn not_found() -> BookError {
    BookError(StatusCode::NOT_FOUND, "not_found")
}

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, BookError> {
    state.pool().ok_or(BookError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

async fn visible_book(pool: &lisek_db::PgPool, auth: &AuthUser, book_id: Uuid) -> Result<Uuid, BookError> {
    let library_id = db::library_of(pool, book_id).await?.ok_or_else(not_found)?;
    if !auth.access.allows_library(library_id) {
        return Err(not_found());
    }
    Ok(library_id)
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct BooksQuery {
    pub q: Option<String>,
    /// `in_progress`, `unheard`, `finished`.
    pub filter: Option<String>,
    /// `title`, `author`, `series`, `recent`, `listened`.
    pub sort: Option<String>,
}

#[utoipa::path(get,path="/api/audiobooks/{library_id}/books",tag="audiobooks",params(("library_id"=Uuid,Path),BooksQuery),responses((status=200,body=Vec<db::AudiobookRow>),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn books(auth: AuthUser, State(state): State<SharedState>, UrlPath(library_id): UrlPath<Uuid>, Query(q): Query<BooksQuery>) -> Result<Json<Vec<db::AudiobookRow>>, BookError> {
    let pool = pool(&state)?;
    let library = lisek_db::get_library(&pool, library_id).await?.ok_or_else(not_found)?;
    if library.library_type != AUDIOBOOKS || !auth.access.allows_library(library_id) {
        return Err(not_found());
    }
    let query = q.q.map(|v| v.trim().chars().take(200).collect::<String>()).filter(|v| !v.is_empty());
    Ok(Json(db::books(&pool, auth.user.id, library_id, query.as_deref(), q.filter.as_deref().unwrap_or(""), q.sort.as_deref().unwrap_or("title")).await?))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlayerFile {
    #[serde(flatten)]
    pub file: db::AudiobookFileRow,
    /// Browsers play the file as it is. `false`: converted by ffmpeg; seeking
    /// asks again with `?start=`. `?convert=true` asks for that where the
    /// client does not play a native one.
    pub native: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BookDetail {
    pub book: db::AudiobookRow,
    pub files: Vec<PlayerFile>,
    pub chapters: Vec<db::ChapterRow>,
    pub bookmarks: Vec<db::BookmarkRow>,
}

#[utoipa::path(get,path="/api/audiobooks/books/{book_id}",tag="audiobooks",params(("book_id"=Uuid,Path)),responses((status=200,body=BookDetail),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn book(auth: AuthUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>) -> Result<Json<BookDetail>, BookError> {
    let pool = pool(&state)?;
    visible_book(&pool, &auth, book_id).await?;
    let book = db::book(&pool, auth.user.id, book_id).await?.ok_or_else(not_found)?;
    let files = db::files(&pool, book_id)
        .await?
        .into_iter()
        .map(|file| {
            let native = audio_meta::browser_native(Path::new(&file.name), file.codec.as_deref());
            PlayerFile { file, native }
        })
        .collect();
    Ok(Json(BookDetail { book, files, chapters: db::chapters(&pool, book_id).await?, bookmarks: db::bookmarks(&pool, auth.user.id, book_id).await? }))
}

#[utoipa::path(get,path="/api/audiobooks/books/{book_id}/cover",tag="audiobooks",params(("book_id"=Uuid,Path)),responses((status=200,description="Picture"),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn cover(auth: AuthUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>) -> Result<Response, BookError> {
    let pool = pool(&state)?;
    let (library_id, path, embedded) = db::cover(&pool, book_id).await?.ok_or_else(not_found)?;
    if !auth.access.allows_library(library_id) {
        return Err(not_found());
    }
    cover_picture(&pool, book_id, path, embedded).await
}

async fn cover_picture(pool: &lisek_db::PgPool, book_id: Uuid, path: Option<String>, embedded: bool) -> Result<Response, BookError> {
    // Faza 33: a cover chosen by hand wins.
    if let Some(custom) = crate::book_edit::custom_cover_response(pool, lisek_db::book_edit::BookTable::Audiobooks, book_id).await {
        return Ok(custom);
    }
    let path = PathBuf::from(path.ok_or_else(not_found)?);
    let bytes = if embedded {
        audio_meta::embedded_picture(&path, &lisek_db::playback::settings(pool).await?).await
    } else {
        audio_meta::picture_file(&path).await
    };
    Ok(audio_meta::picture_response(bytes.ok_or_else(not_found)?))
}

/// A book's cover; the caller has checked access (Faza 52).
pub(crate) async fn picture(pool: &lisek_db::PgPool, book_id: Uuid) -> Option<Response> {
    let (_, path, embedded) = db::cover(pool, book_id).await.ok()??;
    cover_picture(pool, book_id, path, embedded).await.ok()
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct StreamQuery {
    /// Seconds to start from (converted streams only).
    pub start: Option<f64>,
    /// `true`: converted to MP3 also when the file is `native`, for a
    /// client that does not play its format (Ogg on an iPhone).
    #[serde(default)]
    pub convert: bool,
}

#[utoipa::path(get,path="/api/audiobooks/files/{file_id}/stream",tag="audiobooks",params(("file_id"=Uuid,Path),StreamQuery),responses((status=200,description="Audio"),(status=206,description="Partial audio"),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn stream(auth: AuthUser, State(state): State<SharedState>, UrlPath(file_id): UrlPath<Uuid>, Query(q): Query<StreamQuery>, headers: HeaderMap) -> Result<Response, BookError> {
    let pool = pool(&state)?;
    let (_, library_id, path, codec) = db::file(&pool, file_id).await?.ok_or_else(not_found)?;
    if !auth.access.allows_library(library_id) {
        return Err(not_found());
    }
    let path = PathBuf::from(path);
    if !q.convert && audio_meta::browser_native(&path, codec.as_deref()) {
        return Ok(audio_meta::serve_file(&path, &headers, audio_meta::content_type(&path), audio_meta::Disposition::Unset).await);
    }
    Ok(audio_meta::transcode(&path, q.start.unwrap_or(0.0).clamp(0.0, 86_400.0), &lisek_db::playback::settings(&pool).await?))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[schema(as = AudiobookProgressRequest)]
pub struct ProgressRequest {
    pub position_seconds: f64,
    pub finished: Option<bool>,
    pub speed: Option<f32>,
}

#[utoipa::path(put,path="/api/audiobooks/books/{book_id}/progress",tag="audiobooks",params(("book_id"=Uuid,Path)),request_body=ProgressRequest,responses((status=204),(status=400),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn progress(auth: AuthUser, State(state): State<SharedState>, headers: axum::http::HeaderMap, UrlPath(book_id): UrlPath<Uuid>, Json(body): Json<ProgressRequest>) -> Result<StatusCode, BookError> {
    let pool = pool(&state)?;
    visible_book(&pool, &auth, book_id).await?;
    if !body.position_seconds.is_finite() || body.position_seconds < 0.0 || body.speed.is_some_and(|s| !(0.5..=3.0).contains(&s)) {
        return Err(BookError(StatusCode::BAD_REQUEST, "invalid_progress"));
    }
    let position = if body.finished == Some(false) && body.position_seconds == 0.0 { 0.0 } else { body.position_seconds.min(1e7) };
    db::save_progress(&pool, auth.user.id, book_id, position, body.finished, body.speed).await?;
    // Faza 35: listening time for the statistics (not for "mark as unheard").
    if !(body.finished == Some(false) && position == 0.0) {
        crate::analytics::book_progress(&pool, &auth, lisek_db::analytics::collect::ActivityKind::Audiobook, book_id, position, body.finished == Some(true), &headers).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct BookmarkRequest {
    pub position_seconds: Option<f64>,
    pub note: Option<String>,
}

fn clean_note(note: Option<String>) -> Result<Option<String>, BookError> {
    let note = note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > 2000) {
        return Err(BookError(StatusCode::BAD_REQUEST, "note_too_long"));
    }
    Ok(note)
}

#[utoipa::path(post,path="/api/audiobooks/books/{book_id}/bookmarks",tag="audiobooks",params(("book_id"=Uuid,Path)),request_body=BookmarkRequest,responses((status=201,body=db::BookmarkRow),(status=400),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn add_bookmark(auth: AuthUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>, Json(body): Json<BookmarkRequest>) -> Result<(StatusCode, Json<db::BookmarkRow>), BookError> {
    let pool = pool(&state)?;
    visible_book(&pool, &auth, book_id).await?;
    let position = body.position_seconds.filter(|p| p.is_finite() && *p >= 0.0).ok_or(BookError(StatusCode::BAD_REQUEST, "invalid_position"))?;
    if db::bookmarks(&pool, auth.user.id, book_id).await?.len() >= 1000 {
        return Err(BookError(StatusCode::BAD_REQUEST, "too_many_bookmarks"));
    }
    let row = db::add_bookmark(&pool, auth.user.id, book_id, position, clean_note(body.note)?.as_deref()).await?;
    Ok((StatusCode::CREATED, Json(row)))
}

#[utoipa::path(put,path="/api/audiobooks/bookmarks/{bookmark_id}",tag="audiobooks",params(("bookmark_id"=Uuid,Path)),request_body=BookmarkRequest,responses((status=204),(status=400),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn update_bookmark(auth: AuthUser, State(state): State<SharedState>, UrlPath(id): UrlPath<Uuid>, Json(body): Json<BookmarkRequest>) -> Result<StatusCode, BookError> {
    let pool = pool(&state)?;
    if !db::update_bookmark(&pool, auth.user.id, id, clean_note(body.note)?.as_deref()).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/audiobooks/bookmarks/{bookmark_id}",tag="audiobooks",params(("bookmark_id"=Uuid,Path)),responses((status=204),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn delete_bookmark(auth: AuthUser, State(state): State<SharedState>, UrlPath(id): UrlPath<Uuid>) -> Result<StatusCode, BookError> {
    let pool = pool(&state)?;
    if !db::delete_bookmark(&pool, auth.user.id, id).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/audiobooks/continue",tag="audiobooks",responses((status=200,body=Vec<db::AudiobookRow>),(status=401)),security(("lisek_auth"=[])))]
pub async fn continue_listening(auth: AuthUser, State(state): State<SharedState>) -> Result<Json<Vec<db::AudiobookRow>>, BookError> {
    let pool = pool(&state)?;
    let (libraries, ..) = auth.access.binds();
    Ok(Json(db::continue_listening(&pool, auth.user.id, libraries, 20).await?))
}

fn clean_field(value: Option<String>, max: usize) -> Result<Option<String>, BookError> {
    let value = value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if value.as_ref().is_some_and(|v| v.chars().count() > max) {
        return Err(BookError(StatusCode::BAD_REQUEST, "invalid_book"));
    }
    Ok(value)
}

pub fn clean_edit(edit: AudiobookEdit) -> Result<AudiobookEdit, BookError> {
    let title = edit.title.trim().to_string();
    if title.is_empty() || title.chars().count() > 300 {
        return Err(BookError(StatusCode::BAD_REQUEST, "invalid_book"));
    }
    if edit.year.is_some_and(|y| !(1000..=2200).contains(&y)) || edit.series_index.is_some_and(|i| !i.is_finite() || !(0.0..=100_000.0).contains(&i)) {
        return Err(BookError(StatusCode::BAD_REQUEST, "invalid_book"));
    }
    Ok(AudiobookEdit {
        title,
        author: clean_field(edit.author, 300)?,
        narrator: clean_field(edit.narrator, 300)?,
        series: clean_field(edit.series, 300)?,
        series_index: edit.series_index,
        year: edit.year,
        description: clean_field(edit.description, 20_000)?,
        genre: clean_field(edit.genre, 100)?,
        language: clean_field(edit.language, 35)?,
        publisher: clean_field(edit.publisher, 300)?,
        isbn: clean_code(edit.isbn)?,
    })
}

/// ISBN or ASIN: letters, digits, dashes and spaces, at most 40.
fn clean_code(value: Option<String>) -> Result<Option<String>, BookError> {
    let value = clean_field(value, 40)?;
    if value.as_ref().is_some_and(|v| !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ' ')) {
        return Err(BookError(StatusCode::BAD_REQUEST, "invalid_isbn"));
    }
    Ok(value)
}

/// Faza 33: the form's fields and the fields to bring back from the files.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct AudiobookEditRequest {
    #[serde(flatten)]
    pub edit: AudiobookEdit,
    /// Fields to take from the files again (they are unlocked).
    #[serde(default)]
    pub restore: Vec<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AudiobookEditResponse {
    #[serde(flatten)]
    pub edit: AudiobookEdit,
    /// Fields later scans keep (edited by hand).
    pub locked_fields: Vec<String>,
}

#[utoipa::path(put,path="/api/admin/audiobooks/books/{book_id}",tag="admin",params(("book_id"=Uuid,Path)),request_body=AudiobookEditRequest,responses((status=200,body=AudiobookEditResponse),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn edit(_admin: AdminUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>, Json(body): Json<AudiobookEditRequest>) -> Result<Json<AudiobookEditResponse>, BookError> {
    let pool = pool(&state)?;
    if body.restore.iter().any(|f| !db::EDITABLE.contains(&f.as_str())) {
        return Err(BookError(StatusCode::BAD_REQUEST, "invalid_restore"));
    }
    let edit = clean_edit(body.edit)?;
    let (edit, locked_fields) = db::edit(&pool, book_id, &edit, &body.restore).await?.ok_or_else(not_found)?;
    Ok(Json(AudiobookEditResponse { edit, locked_fields }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, duration: f64, tags: &[(&str, &str)], chapters: &[(f64, &str)]) -> FileFacts {
        let mut meta = AudioMeta { duration: Some(duration), codec: Some("mp3".into()), ..Default::default() };
        for (k, v) in tags {
            meta.tags.insert(k.to_string(), v.to_string());
        }
        meta.chapters = chapters.iter().map(|(s, t)| (*s, t.to_string())).collect();
        FileFacts { path: PathBuf::from(path), meta, size: None, mtime: None }
    }

    #[test]
    fn a_folder_of_files_is_one_book_in_natural_order() {
        let books = assemble(vec![
            file("/a/Sapkowski - Ostatnie życzenie (1993)/Rozdział 10.mp3", 100.0, &[], &[]),
            file("/a/Sapkowski - Ostatnie życzenie (1993)/Rozdział 2.mp3", 50.0, &[], &[]),
            file("/a/Sapkowski - Ostatnie życzenie (1993)/Rozdział 1.mp3", 60.0, &[("title", "Wiedźmin")], &[]),
        ]);
        assert_eq!(books.len(), 1);
        let b = &books[0];
        assert_eq!((b.author.as_deref(), b.title.as_str(), b.year), (Some("Sapkowski"), "Ostatnie życzenie", Some(1993)));
        let names: Vec<&str> = b.chapters.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(names, ["Wiedźmin", "Rozdział 2", "Rozdział 10"]);
        let starts: Vec<f64> = b.chapters.iter().map(|c| c.1).collect();
        assert_eq!(starts, [0.0, 60.0, 110.0]);
        assert_eq!(b.duration_seconds, 210.0);
        assert_eq!(b.files[2].offset_seconds, 110.0);
    }

    #[test]
    fn an_m4b_with_chapters_is_its_own_book_and_disc_folders_merge() {
        let books = assemble(vec![
            file("/a/Lem/Solaris.m4b", 3000.0, &[("album", "Solaris"), ("artist", "Stanisław Lem"), ("composer", "Jan Lektor"), ("series", "Klasyka"), ("series-part", "2")], &[(0.0, "Wstęp"), (1200.0, "Część 1"), (2400.0, "")]),
            file("/a/Lem/Cyberiada.m4b", 600.0, &[("album", "Cyberiada")], &[(0.0, "A"), (300.0, "B")]),
            file("/a/Tolkien/Hobbit/CD1/01.mp3", 10.0, &[("album", "Hobbit"), ("artist", "Tolkien")], &[]),
            file("/a/Tolkien/Hobbit/CD2/01.mp3", 20.0, &[("album", "Hobbit"), ("artist", "Tolkien")], &[]),
        ]);
        assert_eq!(books.len(), 3);
        let solaris = books.iter().find(|b| b.title == "Solaris").unwrap();
        assert_eq!(solaris.source_path, "/a/Lem/Solaris.m4b");
        assert_eq!((solaris.author.as_deref(), solaris.narrator.as_deref(), solaris.series.as_deref(), solaris.series_index), (Some("Stanisław Lem"), Some("Jan Lektor"), Some("Klasyka"), Some(2.0)));
        assert_eq!(solaris.chapters.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["Wstęp", "Część 1", "Rozdział 3"]);
        let hobbit = books.iter().find(|b| b.title == "Hobbit").unwrap();
        assert_eq!(hobbit.source_path, "/a/Tolkien/Hobbit");
        assert_eq!(hobbit.files.len(), 2);
        assert_eq!(hobbit.files[1].offset_seconds, 10.0);
    }
}
