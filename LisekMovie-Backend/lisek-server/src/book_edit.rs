//! Faza 33: the administrator edits audiobooks and e-books like films —
//! fields (locked against later scans, "Przywróć z pliku"), covers
//! (upload, a link, the folder, a picture inside a file, back to the
//! automatic one), an audiobook's chapters and an e-book's formats.
//!
//! A cover link is fetched by the server, so it is checked against SSRF:
//! http(s) only, every address the name resolves to must be public (no
//! loopback, private, link-local, ...), the connection goes to the checked
//! address, redirects are followed by hand (and checked again), at most
//! `MAX_COVER_BYTES` in `DOWNLOAD_TIMEOUT`.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lisek_db::book_edit::{self as edits, BookTable};

use crate::audio_meta;
use crate::auth::AdminUser;
use crate::editor::{ArtworkKind, normalize_artwork};
use crate::state::SharedState;

/// Largest cover upload or download.
pub const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_REDIRECTS: usize = 3;

#[derive(Debug)]
pub struct CoverError(pub StatusCode, pub &'static str);

impl IntoResponse for CoverError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error_code": self.1 }))).into_response()
    }
}

impl From<lisek_db::DbError> for CoverError {
    fn from(e: lisek_db::DbError) -> Self {
        tracing::error!(error = %e, "book editor database error");
        CoverError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

fn bad(code: &'static str) -> CoverError {
    CoverError(StatusCode::BAD_REQUEST, code)
}

fn not_found() -> CoverError {
    CoverError(StatusCode::NOT_FOUND, "not_found")
}

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, CoverError> {
    state.pool().ok_or(CoverError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

// ---- SSRF-safe download -------------------------------------------------------

/// An address a server may be sent to by a link from the panel.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19))
                || a >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || (first == 0x2001 && v6.segments()[1] == 0x0db8)
                || (first == 0x0064 && v6.segments()[1] == 0xff9b))
        }
    }
}

/// Tests (and only tests) may fetch from this machine.
fn allow_local() -> bool {
    std::env::var("LISEK_ALLOW_LOCAL_DOWNLOADS").is_ok_and(|v| v == "1")
}

async fn checked_address(url: &reqwest::Url, local: bool) -> Result<SocketAddr, CoverError> {
    let host = url.host_str().ok_or_else(|| bad("cover_invalid_url"))?.trim_matches(['[', ']']).to_string();
    let port = url.port_or_known_default().ok_or_else(|| bad("cover_invalid_url"))?;
    let addresses: Vec<SocketAddr> = tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((host.as_str(), port)))
        .await
        .map_err(|_| CoverError(StatusCode::BAD_GATEWAY, "cover_download_failed"))?
        .map_err(|_| CoverError(StatusCode::BAD_GATEWAY, "cover_download_failed"))?
        .collect();
    let first = *addresses.first().ok_or(CoverError(StatusCode::BAD_GATEWAY, "cover_download_failed"))?;
    // Every address, not just the first: a name with a public and a private
    // address could be pointed at the private one by the resolver.
    if !local && addresses.iter().any(|a| !is_public(a.ip())) {
        return Err(bad("cover_blocked_address"));
    }
    Ok(first)
}

/// Downloads a picture from a link, refusing addresses inside the network.
pub async fn safe_download(link: &str, local: bool) -> Result<Vec<u8>, CoverError> {
    let mut url = reqwest::Url::parse(link.trim()).map_err(|_| bad("cover_invalid_url"))?;
    for _ in 0..=MAX_REDIRECTS {
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() || !url.username().is_empty() {
            return Err(bad("cover_invalid_url"));
        }
        let address = checked_address(&url, local).await?;
        let host = url.host_str().unwrap_or_default().to_string();
        let client = reqwest::Client::builder()
            .timeout(DOWNLOAD_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .resolve(&host, address)
            .build()
            .map_err(|_| CoverError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"))?;
        let failed = || CoverError(StatusCode::BAD_GATEWAY, "cover_download_failed");
        let mut response = client.get(url.clone()).send().await.map_err(|e| {
            tracing::warn!(error = %e, "cover download failed");
            failed()
        })?;
        if response.status().is_redirection() {
            let next = response.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).ok_or_else(failed)?;
            url = url.join(next).map_err(|_| bad("cover_invalid_url"))?;
            continue;
        }
        if !response.status().is_success() {
            return Err(failed());
        }
        if response.content_length().is_some_and(|len| len > MAX_COVER_BYTES as u64) {
            return Err(CoverError(StatusCode::PAYLOAD_TOO_LARGE, "cover_too_large"));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| failed())? {
            if bytes.len() + chunk.len() > MAX_COVER_BYTES {
                return Err(CoverError(StatusCode::PAYLOAD_TOO_LARGE, "cover_too_large"));
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok(bytes);
    }
    Err(CoverError(StatusCode::BAD_GATEWAY, "cover_download_failed"))
}

// ---- Covers ---------------------------------------------------------------------

#[derive(Deserialize, utoipa::ToSchema)]
pub struct CoverUrl {
    /// An `http(s)` link to the picture (fetched by the server).
    pub url: String,
}

/// The picture of a cover request: the raw body, or the image at the link.
async fn read_cover(headers: &HeaderMap, body: Body) -> Result<Vec<u8>, CoverError> {
    let raw = axum::body::to_bytes(body, MAX_COVER_BYTES + 64 * 1024)
        .await
        .map_err(|_| CoverError(StatusCode::PAYLOAD_TOO_LARGE, "cover_too_large"))?;
    let json = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("application/json"));
    let bytes = if json {
        let request: CoverUrl = serde_json::from_slice(&raw).map_err(|_| bad("cover_invalid_url"))?;
        safe_download(&request.url, allow_local()).await?
    } else {
        if raw.len() > MAX_COVER_BYTES {
            return Err(CoverError(StatusCode::PAYLOAD_TOO_LARGE, "cover_too_large"));
        }
        raw.to_vec()
    };
    if bytes.is_empty() {
        return Err(bad("cover_empty"));
    }
    Ok(bytes)
}

/// Checks the picture (PNG, JPEG, WebP, GIF) and scales it like a poster.
async fn clean_cover(bytes: Vec<u8>) -> Result<Vec<u8>, CoverError> {
    tokio::task::spawn_blocking(move || normalize_artwork(&bytes, ArtworkKind::Poster))
        .await
        .map_err(|_| CoverError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"))?
        .map_err(|e| match e {
            crate::editor::ArtworkImageError::Unsupported => bad("cover_invalid_image"),
            crate::editor::ArtworkImageError::TooLarge => CoverError(StatusCode::PAYLOAD_TOO_LARGE, "cover_too_large"),
        })
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct CoverResponse {
    /// The cover URL with a cache-buster.
    pub url: String,
    /// A cover chosen by hand is in use.
    pub custom: bool,
}

fn cover_url(table: BookTable, book_id: Uuid) -> String {
    let kind = if table == BookTable::Audiobooks { "audiobooks" } else { "ebooks" };
    format!("/api/{kind}/books/{book_id}/cover?v={}", chrono::Utc::now().timestamp_millis())
}

async fn store(state: &SharedState, table: BookTable, book_id: Uuid, picture: Vec<u8>, admin: &str) -> Result<Json<CoverResponse>, CoverError> {
    let pool = pool(state)?;
    let cleaned = clean_cover(picture).await?;
    if !edits::set_custom_cover(&pool, table, book_id, &cleaned, "image/jpeg").await? {
        return Err(not_found());
    }
    tracing::info!(%book_id, ?table, admin, "book cover replaced");
    Ok(Json(CoverResponse { url: cover_url(table, book_id), custom: true }))
}

async fn remove(state: &SharedState, table: BookTable, book_id: Uuid) -> Result<Json<CoverResponse>, CoverError> {
    let pool = pool(state)?;
    if !edits::clear_custom_cover(&pool, table, book_id).await? {
        return Err(not_found());
    }
    Ok(Json(CoverResponse { url: cover_url(table, book_id), custom: false }))
}

/// A picture the cover can be taken from.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CoverCandidate {
    /// `folder:<name>` or `file:<id>`.
    pub key: String,
    /// `folder` (a picture next to the book) or `embedded` (inside a file).
    pub source: String,
    /// What to show: the picture's or the file's name.
    pub label: String,
}

const PICTURES: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// Pictures in a folder (not its subfolders), by name.
fn folder_pictures(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .take(5000)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .filter(|n| PICTURES.contains(&lisek_library::scanner::file_extension(Path::new(n)).as_str()))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names.truncate(20);
    names
}

/// The folder of an audiobook (its own folder, or the folder of a single file).
fn book_folder(source: &str) -> PathBuf {
    let path = PathBuf::from(source);
    if path.is_dir() { path } else { path.parent().map(Path::to_path_buf).unwrap_or_default() }
}

struct Sources {
    folders: Vec<PathBuf>,
    /// File id, path and format (e-books) / codec-less (audiobooks).
    files: Vec<(Uuid, String, String)>,
}

async fn sources(pool: &lisek_db::PgPool, table: BookTable, book_id: Uuid) -> Result<Sources, CoverError> {
    match table {
        BookTable::Audiobooks => {
            let (source, files) = lisek_db::audiobooks::picture_sources(pool, book_id).await?.ok_or_else(not_found)?;
            Ok(Sources { folders: vec![book_folder(&source)], files: files.into_iter().map(|(id, p)| (id, p, String::new())).collect() })
        }
        BookTable::Ebooks => {
            let files = lisek_db::ebooks::file_paths(pool, book_id).await?;
            if files.is_empty() {
                return Err(not_found());
            }
            let mut folders: Vec<PathBuf> = files.iter().filter_map(|(_, p, _)| Path::new(p).parent().map(Path::to_path_buf)).collect();
            folders.dedup();
            Ok(Sources { folders, files })
        }
    }
}

async fn candidates(state: &SharedState, table: BookTable, book_id: Uuid) -> Result<Json<Vec<CoverCandidate>>, CoverError> {
    let pool = pool(state)?;
    let found = sources(&pool, table, book_id).await?;
    let folders = found.folders.clone();
    let mut list: Vec<CoverCandidate> = tokio::task::spawn_blocking(move || {
        folders
            .iter()
            .enumerate()
            .flat_map(|(n, dir)| folder_pictures(dir).into_iter().map(move |name| (n, name)))
            .map(|(n, name)| CoverCandidate { key: format!("folder:{n}:{name}"), source: "folder".into(), label: name })
            .collect()
    })
    .await
    .unwrap_or_default();
    for (id, path, format) in found.files {
        // Formats that never hold a picture are not offered.
        if table == BookTable::Ebooks && !matches!(format.as_str(), "epub" | "fb2" | "fb2.zip" | "cbz" | "cbr" | "pdf" | "mobi" | "azw" | "azw3") {
            continue;
        }
        let label = Path::new(&path).file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        list.push(CoverCandidate { key: format!("file:{id}"), source: "embedded".into(), label });
    }
    Ok(Json(list))
}

/// The bytes of one candidate (checked against the book's own sources:
/// nothing outside them can be asked for).
async fn candidate_bytes(state: &SharedState, table: BookTable, book_id: Uuid, key: &str) -> Result<Vec<u8>, CoverError> {
    let pool = pool(state)?;
    let found = sources(&pool, table, book_id).await?;
    if let Some(rest) = key.strip_prefix("folder:") {
        let (n, name) = rest.split_once(':').ok_or_else(|| bad("cover_unknown_candidate"))?;
        let dir = found.folders.get(n.parse::<usize>().map_err(|_| bad("cover_unknown_candidate"))?).ok_or_else(|| bad("cover_unknown_candidate"))?.clone();
        let name = name.to_string();
        let listed = tokio::task::spawn_blocking({
            let dir = dir.clone();
            move || folder_pictures(&dir)
        })
        .await
        .unwrap_or_default();
        if !listed.contains(&name) {
            return Err(bad("cover_unknown_candidate"));
        }
        return audio_meta::picture_file(&dir.join(name)).await.ok_or_else(not_found);
    }
    let id: Uuid = key.strip_prefix("file:").and_then(|v| v.parse().ok()).ok_or_else(|| bad("cover_unknown_candidate"))?;
    let (_, path, format) = found.files.into_iter().find(|(f, ..)| *f == id).ok_or_else(|| bad("cover_unknown_candidate"))?;
    let path = PathBuf::from(path);
    let bytes = match table {
        BookTable::Audiobooks => audio_meta::embedded_picture(&path, &lisek_db::playback::settings(&pool).await?).await,
        BookTable::Ebooks => crate::ebooks::file_cover(&path, &format).await,
    };
    bytes.ok_or(CoverError(StatusCode::NOT_FOUND, "cover_not_in_file"))
}

#[derive(Deserialize, utoipa::IntoParams)]
pub struct CandidateQuery {
    /// A candidate's `key`.
    pub key: String,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct PickRequest {
    /// A candidate's `key`.
    pub key: String,
}

fn table_of(kind: &str) -> Result<BookTable, CoverError> {
    match kind {
        "audiobooks" => Ok(BookTable::Audiobooks),
        "ebooks" => Ok(BookTable::Ebooks),
        _ => Err(not_found()),
    }
}

/// Replaces the cover: the raw picture, or JSON `{url}` fetched by the server.
#[utoipa::path(put,path="/api/admin/{kind}/books/{book_id}/cover",tag="admin",params(("kind"=String,Path,description="audiobooks or ebooks"),("book_id"=Uuid,Path)),request_body(content=CoverUrl,description="JSON {url}, or the raw picture (image/*)"),responses((status=200,body=CoverResponse),(status=400,description="cover_invalid_image, cover_invalid_url, cover_blocked_address"),(status=401),(status=403),(status=404),(status=413),(status=502,description="cover_download_failed")),security(("lisek_auth"=[])))]
pub async fn set_cover(AdminUser(auth): AdminUser, State(state): State<SharedState>, UrlPath((kind, book_id)): UrlPath<(String, Uuid)>, headers: HeaderMap, body: Body) -> Result<Json<CoverResponse>, CoverError> {
    let table = table_of(&kind)?;
    let picture = read_cover(&headers, body).await?;
    store(&state, table, book_id, picture, &auth.user.username).await
}

/// Back to the automatic cover (from the folder or the file).
#[utoipa::path(delete,path="/api/admin/{kind}/books/{book_id}/cover",tag="admin",params(("kind"=String,Path),("book_id"=Uuid,Path)),responses((status=200,body=CoverResponse),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn reset_cover(_admin: AdminUser, State(state): State<SharedState>, UrlPath((kind, book_id)): UrlPath<(String, Uuid)>) -> Result<Json<CoverResponse>, CoverError> {
    remove(&state, table_of(&kind)?, book_id).await
}

/// The pictures in the book's folder and inside its files.
#[utoipa::path(get,path="/api/admin/{kind}/books/{book_id}/cover/candidates",tag="admin",params(("kind"=String,Path),("book_id"=Uuid,Path)),responses((status=200,body=Vec<CoverCandidate>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn cover_candidates(_admin: AdminUser, State(state): State<SharedState>, UrlPath((kind, book_id)): UrlPath<(String, Uuid)>) -> Result<Json<Vec<CoverCandidate>>, CoverError> {
    candidates(&state, table_of(&kind)?, book_id).await
}

/// One candidate's picture (for the preview).
#[utoipa::path(get,path="/api/admin/{kind}/books/{book_id}/cover/candidate",tag="admin",params(("kind"=String,Path),("book_id"=Uuid,Path),CandidateQuery),responses((status=200,description="Picture"),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn cover_candidate(_admin: AdminUser, State(state): State<SharedState>, UrlPath((kind, book_id)): UrlPath<(String, Uuid)>, Query(q): Query<CandidateQuery>) -> Result<Response, CoverError> {
    let bytes = candidate_bytes(&state, table_of(&kind)?, book_id, &q.key).await?;
    Ok(audio_meta::picture_response(bytes))
}

/// Uses one candidate as the cover.
#[utoipa::path(post,path="/api/admin/{kind}/books/{book_id}/cover/pick",tag="admin",params(("kind"=String,Path),("book_id"=Uuid,Path)),request_body=PickRequest,responses((status=200,body=CoverResponse),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn pick_cover(AdminUser(auth): AdminUser, State(state): State<SharedState>, UrlPath((kind, book_id)): UrlPath<(String, Uuid)>, Json(req): Json<PickRequest>) -> Result<Json<CoverResponse>, CoverError> {
    let table = table_of(&kind)?;
    let bytes = candidate_bytes(&state, table, book_id, &req.key).await?;
    store(&state, table, book_id, bytes, &auth.user.username).await
}

/// The cover chosen by hand, when there is one (for the public cover routes).
pub async fn custom_cover_response(pool: &lisek_db::PgPool, table: BookTable, book_id: Uuid) -> Option<Response> {
    let (bytes, kind) = edits::custom_cover(pool, table, book_id).await.ok().flatten()?;
    if matches!(kind.as_str(), "image/jpeg" | "image/png") {
        return Some(audio_meta::picture_response(bytes));
    }
    Some(([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "private, max-age=3600".to_string()), (header::HeaderName::from_static("x-content-type-options"), "nosniff".to_string())], bytes).into_response())
}

// ---- Audiobook chapters -----------------------------------------------------------

#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ChapterInput {
    pub title: String,
    /// In book time (seconds from the start of the whole book).
    pub start_seconds: f64,
}

/// Sorted by start, titles 1..=300 characters, starts inside the book and
/// at least a second apart, at most 2000; the first starts at 0.
pub fn clean_chapters(list: Vec<ChapterInput>, duration: f64) -> Result<Vec<(String, f64)>, &'static str> {
    if list.is_empty() || list.len() > 2000 {
        return Err("invalid_chapters");
    }
    let mut out: Vec<(String, f64)> = Vec::with_capacity(list.len());
    for c in list {
        let title = c.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() || title.chars().count() > 300 {
            return Err("invalid_chapter_title");
        }
        if !c.start_seconds.is_finite() || c.start_seconds < 0.0 || (duration > 0.0 && c.start_seconds >= duration) {
            return Err("invalid_chapter_start");
        }
        out.push((title, (c.start_seconds * 1000.0).round() / 1000.0));
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    if out.windows(2).any(|w| w[1].1 - w[0].1 < 1.0) {
        return Err("chapters_too_close");
    }
    out[0].1 = 0.0;
    Ok(out)
}

/// Sets the chapters by hand (later scans keep them).
#[utoipa::path(put,path="/api/admin/audiobooks/books/{book_id}/chapters",tag="admin",params(("book_id"=Uuid,Path)),request_body=Vec<ChapterInput>,responses((status=204),(status=400,description="invalid_chapters, invalid_chapter_title, invalid_chapter_start, chapters_too_close"),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn save_chapters(_admin: AdminUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>, Json(list): Json<Vec<ChapterInput>>) -> Result<StatusCode, CoverError> {
    let pool = pool(&state)?;
    let book = lisek_db::audiobooks::book(&pool, Uuid::nil(), book_id).await?.ok_or_else(not_found)?;
    let chapters = clean_chapters(list, book.duration_seconds).map_err(bad)?;
    if !lisek_db::audiobooks::save_chapters(&pool, book_id, &chapters).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The chapters from the files again.
#[utoipa::path(delete,path="/api/admin/audiobooks/books/{book_id}/chapters",tag="admin",params(("book_id"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn restore_chapters(_admin: AdminUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>) -> Result<StatusCode, CoverError> {
    let pool = pool(&state)?;
    if !lisek_db::audiobooks::restore_chapters(&pool, book_id).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---- E-book formats -------------------------------------------------------------------

#[derive(Deserialize, utoipa::ToSchema)]
pub struct DefaultFileRequest {
    /// The file the reader opens first; null: the reader's own order.
    pub file_id: Option<Uuid>,
}

#[utoipa::path(put,path="/api/admin/ebooks/books/{book_id}/default-file",tag="admin",params(("book_id"=Uuid,Path)),request_body=DefaultFileRequest,responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn set_default_file(_admin: AdminUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>, Json(req): Json<DefaultFileRequest>) -> Result<StatusCode, CoverError> {
    let pool = pool(&state)?;
    if !lisek_db::ebooks::set_default_file(&pool, book_id, req.file_id).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct MergeRequest {
    /// Books of the same library whose files join this one (they are removed).
    pub book_ids: Vec<Uuid>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct MergeResponse {
    pub moved_files: u64,
}

#[utoipa::path(post,path="/api/admin/ebooks/books/{book_id}/merge",tag="admin",params(("book_id"=Uuid,Path)),request_body=MergeRequest,responses((status=200,body=MergeResponse),(status=400,description="invalid_merge"),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn merge_books(_admin: AdminUser, State(state): State<SharedState>, UrlPath(book_id): UrlPath<Uuid>, Json(req): Json<MergeRequest>) -> Result<Json<MergeResponse>, CoverError> {
    let pool = pool(&state)?;
    if req.book_ids.len() > 50 {
        return Err(bad("invalid_merge"));
    }
    let moved = lisek_db::ebooks::merge(&pool, book_id, &req.book_ids).await?.ok_or_else(|| bad("invalid_merge"))?;
    Ok(Json(MergeResponse { moved_files: moved }))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct SplitResponse {
    /// The new book that has the file now.
    pub book_id: Uuid,
}

#[utoipa::path(post,path="/api/admin/ebooks/files/{file_id}/split",tag="admin",params(("file_id"=Uuid,Path)),responses((status=200,body=SplitResponse),(status=400,description="invalid_split: the only file of its book"),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn split_file(_admin: AdminUser, State(state): State<SharedState>, UrlPath(file_id): UrlPath<Uuid>) -> Result<Json<SplitResponse>, CoverError> {
    let pool = pool(&state)?;
    let book_id = lisek_db::ebooks::split(&pool, file_id).await?.ok_or_else(|| bad("invalid_split"))?;
    Ok(Json(SplitResponse { book_id }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses() {
        for blocked in ["127.0.0.1", "10.1.2.3", "192.168.1.5", "172.16.0.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fd00::1", "fe80::1", "::ffff:127.0.0.1", "224.0.0.1"] {
            assert!(!is_public(blocked.parse().unwrap()), "{blocked}");
        }
        for open in ["93.184.216.34", "1.1.1.1", "2606:4700:4700::1111"] {
            assert!(is_public(open.parse().unwrap()), "{open}");
        }
    }

    #[tokio::test]
    async fn links_inside_the_network_are_refused() {
        for link in ["http://127.0.0.1:9/a.jpg", "http://localhost/a.jpg", "http://[::1]/a.jpg", "http://169.254.169.254/latest/meta-data"] {
            let err = safe_download(link, false).await.unwrap_err();
            assert_eq!(err.1, "cover_blocked_address", "{link}");
        }
        for link in ["file:///etc/passwd", "ftp://example.com/a.jpg", "http://user:pw@example.com/a.jpg", "not a link"] {
            assert_eq!(safe_download(link, false).await.unwrap_err().1, "cover_invalid_url", "{link}");
        }
    }

    #[test]
    fn chapters_are_checked_and_sorted() {
        let c = |t: &str, s: f64| ChapterInput { title: t.into(), start_seconds: s };
        let ok = clean_chapters(vec![c("Dwa", 60.0), c("  Jeden  ", 0.4), c("Trzy", 120.0)], 300.0).unwrap();
        assert_eq!(ok, vec![("Jeden".to_string(), 0.0), ("Dwa".to_string(), 60.0), ("Trzy".to_string(), 120.0)]);
        assert_eq!(clean_chapters(vec![], 10.0), Err("invalid_chapters"));
        assert_eq!(clean_chapters(vec![c("", 0.0)], 10.0), Err("invalid_chapter_title"));
        assert_eq!(clean_chapters(vec![c("A", 0.0), c("B", 400.0)], 300.0), Err("invalid_chapter_start"));
        assert_eq!(clean_chapters(vec![c("A", 0.0), c("B", 0.5)], 300.0), Err("chapters_too_close"));
    }
}
