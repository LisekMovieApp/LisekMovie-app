//! Faza 41: how pictures are served.
//!
//! * **From disk, without reading it.** [`file_image`] answers with a
//!   validator made of the file's modification time and size (no hashing of
//!   the content) and a body that opens and streams the file only when it is
//!   actually sent, so a revalidation (`If-None-Match` → 304, see
//!   `http_cache::not_modified`) never reads a byte of the picture.
//! * **Smaller copies (`?w=`).** A client may ask for a width; the
//!   [`variants`] middleware rounds it up to one of [`STEPS`], makes the
//!   smaller copy once (in `<config>/cache/images`, atomically, one
//!   generation per copy, CPU work off the async runtime and limited to the
//!   number of cores) and serves it from then on. Never larger than the
//!   original; a broken or oversized picture is served as it is.
//! * **WebP** when the browser says it takes it (`Accept`), with
//!   `Vary: Accept`; JPEG/PNG otherwise (transparency kept).
//! * **Versioned addresses (`?v=` where it is the server's version: avatars)**
//!   are cached for a year (`immutable`); everything stays `private`
//!   (pictures need a session).
//!
//! Only responses made by [`file_image`] or `media::image_response` carry
//! the [`Served`] marker the middleware looks for. Anything else — the
//! frames of the "Lisie Oko" game above all, which must not get a second,
//! cacheable address — passes through untouched.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime};

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures_util::Stream;
use futures_util::future::BoxFuture;
use serde::Serialize;
use tokio_util::io::ReaderStream;

/// Widths a client may get (`?w=` is rounded up to the next one).
pub const STEPS: [u32; 4] = [342, 500, 780, 1280];
/// A year: versioned addresses never change.
pub const IMMUTABLE: &str = "private, max-age=31536000, immutable";
/// Pictures larger than this are served as they are, never decoded.
const MAX_INPUT_BYTES: u64 = 40 * 1024 * 1024;
/// Decoding limits (decompression bombs).
const MAX_SIDE: u32 = 12_000;
const MAX_DECODE_BYTES: u64 = 400 * 1024 * 1024;

/// What a picture response was made from; the middleware's input.
#[derive(Clone, Debug)]
pub struct Served {
    pub source: Source,
    pub content_type: &'static str,
    /// Changes whenever the picture does (`mtime-size`, or a content hash).
    pub version: String,
}

#[derive(Clone, Debug)]
pub enum Source {
    File(PathBuf),
    Bytes(Bytes),
}

// ------------------------------------------------------------------------------------------
// Responses

/// `mtime` (nanoseconds) and size of a file: its version.
fn file_version(meta: &std::fs::Metadata) -> String {
    let modified = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{modified:x}-{:x}", meta.len())
}

/// A picture on disk, or `None` when there is no such file. Nothing is read
/// until the body is sent.
pub async fn file_image(path: &Path, content_type: &'static str) -> Option<Response> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    if !meta.is_file() {
        return None;
    }
    let version = file_version(&meta);
    let mut response = (
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (header::CACHE_CONTROL, crate::http_cache::REVALIDATE.to_string()),
            (header::ETAG, format!("\"f{version}\"")),
            (header::CONTENT_LENGTH, meta.len().to_string()),
        ],
        Body::from_stream(LazyFile::new(path.to_path_buf())),
    )
        .into_response();
    response.extensions_mut().insert(Served {
        source: Source::File(path.to_path_buf()),
        content_type,
        version,
    });
    Some(response)
}

/// Any file streamed from disk with a size, an `mtime-size` `ETag` and the
/// given caching, without the picture-copy marker (trickplay sheets keep
/// their exact tiles; video segments are not pictures). `None`: no file.
pub async fn stream_file(path: &Path, content_type: &'static str, cache_control: &'static str) -> Option<Response> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    if !meta.is_file() {
        return None;
    }
    Some(
        (
            [
                (header::CONTENT_TYPE, content_type.to_string()),
                (header::CACHE_CONTROL, cache_control.to_string()),
                (header::ETAG, format!("\"f{}\"", file_version(&meta))),
                (header::CONTENT_LENGTH, meta.len().to_string()),
            ],
            Body::from_stream(LazyFile::new(path.to_path_buf())),
        )
            .into_response(),
    )
}

/// A picture already in memory (embedded covers, generated logos).
pub fn bytes_image(bytes: Vec<u8>, content_type: &'static str) -> Response {
    let etag = crate::http_cache::etag(&bytes);
    let version = etag.trim_matches('"').to_string();
    let bytes = Bytes::from(bytes);
    let mut response = (
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            // The same URL serves new artwork after a Fix match or a
            // refresh, so browsers revalidate every time (a 304 without the
            // body when nothing changed, see `http_cache`).
            (header::CACHE_CONTROL, crate::http_cache::REVALIDATE.to_string()),
            (header::ETAG, etag),
        ],
        Body::from(bytes.clone()),
    )
        .into_response();
    response.extensions_mut().insert(Served {
        source: Source::Bytes(bytes),
        content_type,
        version,
    });
    response
}

/// A body that opens the file on its first poll and streams it.
struct LazyFile {
    state: LazyState,
}

enum LazyState {
    Opening(BoxFuture<'static, std::io::Result<tokio::fs::File>>),
    Reading(ReaderStream<tokio::fs::File>),
    Done,
}

impl LazyFile {
    fn new(path: PathBuf) -> Self {
        Self {
            state: LazyState::Opening(Box::pin(async move { tokio::fs::File::open(path).await })),
        }
    }
}

impl Stream for LazyFile {
    type Item = std::io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            match &mut self.state {
                LazyState::Opening(fut) => match fut.as_mut().poll(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(Ok(file)) => {
                        STATS.files_opened.fetch_add(1, Ordering::Relaxed);
                        self.state = LazyState::Reading(ReaderStream::with_capacity(file, 64 * 1024));
                    }
                    Poll::Ready(Err(err)) => {
                        self.state = LazyState::Done;
                        return Poll::Ready(Some(Err(err)));
                    }
                },
                LazyState::Reading(stream) => {
                    let next = Pin::new(stream).poll_next(cx);
                    if matches!(next, Poll::Ready(None)) {
                        self.state = LazyState::Done;
                    }
                    return next;
                }
                LazyState::Done => return Poll::Ready(None),
            }
        }
    }
}

// ------------------------------------------------------------------------------------------
// Statistics (panel, metrics)

#[derive(Default)]
pub struct Stats {
    pub hits: AtomicU64,
    pub misses: AtomicU64,
    pub generated: AtomicU64,
    pub originals: AtomicU64,
    pub failed: AtomicU64,
    pub not_modified: AtomicU64,
    /// Bodies that actually opened a file (tests: a 304 opens none).
    pub files_opened: AtomicU64,
    /// Pictures decoded (tests: a cached copy decodes none).
    pub decoded: AtomicU64,
}

pub static STATS: Stats = Stats {
    hits: AtomicU64::new(0),
    misses: AtomicU64::new(0),
    generated: AtomicU64::new(0),
    originals: AtomicU64::new(0),
    failed: AtomicU64::new(0),
    not_modified: AtomicU64::new(0),
    files_opened: AtomicU64::new(0),
    decoded: AtomicU64::new(0),
};

// ------------------------------------------------------------------------------------------
// The middleware

/// `?w=` rounded up to a step; `Ok(None)` past the largest (the original).
pub fn step_for(w: &str) -> Result<Option<u32>, ()> {
    let w: u32 = w.trim().parse().map_err(|_| ())?;
    if w == 0 || w > 100_000 {
        return Err(());
    }
    Ok(STEPS.iter().copied().find(|s| *s >= w))
}

/// The format a copy is made in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// The source's own format (JPEG or PNG).
    Source,
    Webp,
}

impl Want {
    fn key(self) -> &'static str {
        match self {
            Want::Source => "src",
            Want::Webp => "webp",
        }
    }
}

fn accepts_webp(request: &Request) -> bool {
    request
        .headers()
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim().starts_with("image/webp")))
}

/// Addresses whose `?v=` is the server's own version of the picture
/// (it changes with the picture). Elsewhere `?v=` is a client's "reload"
/// counter, so a year-long cache could keep an old picture.
fn server_versioned(path: &str) -> bool {
    path.starts_with("/api/users/") && path.ends_with("/avatar")
}

fn query_param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        (k == name).then_some(v)
    })
}

fn bad_width() -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(serde_json::json!({
            "error_code": "invalid_width",
            "message": format!("w must be a width in pixels (copies: {STEPS:?})."),
        })),
    )
        .into_response()
}

/// Middleware on the whole API (a no-op for anything that is not a picture
/// response, see the module comment).
pub async fn variants(request: Request, next: Next) -> Response {
    if !matches!(request.method().as_str(), "GET" | "HEAD") {
        return next.run(request).await;
    }
    let query = request.uri().query().unwrap_or("").to_string();
    let versioned = query_param(&query, "v").is_some_and(|v| !v.is_empty()) && server_versioned(request.uri().path());
    let width = query_param(&query, "w").map(str::to_string);
    let webp = accepts_webp(&request);
    let if_none_match = request.headers().get(header::IF_NONE_MATCH).cloned();
    let mut response = next.run(request).await;
    if response.status() != StatusCode::OK {
        return response;
    }
    let Some(served) = response.extensions().get::<Served>().cloned() else {
        return response;
    };
    if versioned {
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(IMMUTABLE));
    }
    let Some(width) = width else {
        return response;
    };
    let step = match step_for(&width) {
        Ok(Some(step)) => step,
        Ok(None) => return response,
        Err(()) => return bad_width(),
    };
    if !matches!(served.content_type, "image/jpeg" | "image/png") {
        return response;
    }
    let want = if webp && cache().webp { Want::Webp } else { Want::Source };
    let cache_control = response.headers().get(header::CACHE_CONTROL).cloned();
    let etag = HeaderValue::from_str(&format!("\"{}-w{step}-{}\"", served.version, want.key()))
        .unwrap_or_else(|_| HeaderValue::from_static("\"x\""));
    let with_headers = |mut r: Response| {
        let h = r.headers_mut();
        h.insert(header::ETAG, etag.clone());
        h.insert(header::VARY, HeaderValue::from_static("Accept"));
        if let Some(cc) = &cache_control {
            h.insert(header::CACHE_CONTROL, cc.clone());
        }
        r
    };
    if if_none_match.as_ref().is_some_and(|inm| crate::http_cache::matches(inm, &etag)) {
        STATS.not_modified.fetch_add(1, Ordering::Relaxed);
        let mut r = Response::new(Body::empty());
        *r.status_mut() = StatusCode::NOT_MODIFIED;
        return with_headers(r);
    }
    match cache().variant(&served, step, want).await {
        Variant::Copy { path, content_type, len } => with_headers(
            (
                [
                    (header::CONTENT_TYPE, content_type.to_string()),
                    (header::CONTENT_LENGTH, len.to_string()),
                ],
                Body::from_stream(LazyFile::new(path)),
            )
                .into_response(),
        ),
        Variant::Original => with_headers(response),
    }
}

/// The bytes of a picture at most as wide as the step for `width`, in its
/// own format (Faza 52: a poster sent along with a message).
pub async fn small_copy(served: &Served, width: u32) -> Option<(Vec<u8>, &'static str)> {
    if let Ok(Some(step)) = step_for(&width.to_string())
        && matches!(served.content_type, "image/jpeg" | "image/png")
        && let Variant::Copy { path, content_type, .. } = cache().variant(served, step, Want::Source).await
        && let Ok(bytes) = tokio::fs::read(&path).await
    {
        return Some((bytes, content_type));
    }
    let bytes = match &served.source {
        Source::File(path) => tokio::fs::read(path).await.ok()?,
        Source::Bytes(bytes) => bytes.to_vec(),
    };
    Some((bytes, served.content_type))
}

// ------------------------------------------------------------------------------------------
// The cache of copies

pub enum Variant {
    Copy { path: PathBuf, content_type: &'static str, len: u64 },
    /// Serve the original: smaller than the step, unreadable, or too big.
    Original,
}

pub struct VariantCache {
    pub dir: PathBuf,
    /// Copies in WebP for browsers that take it.
    pub webp: bool,
    /// JPEG/WebP quality, 1-100.
    pub quality: u8,
    pub limit_bytes: u64,
    inflight: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    cpu: tokio::sync::Semaphore,
    made_since_sweep: AtomicU64,
}

static CACHE: OnceLock<VariantCache> = OnceLock::new();

pub fn cache() -> &'static VariantCache {
    CACHE.get_or_init(|| VariantCache::new(crate::state::config_dir().join("cache").join("images")))
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok())
}

impl VariantCache {
    pub fn new(dir: PathBuf) -> Self {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        Self {
            dir,
            webp: std::env::var("LISEK_IMAGE_WEBP").map_or(true, |v| v != "0" && !v.eq_ignore_ascii_case("false")),
            quality: env_u64("LISEK_IMAGE_QUALITY").map_or(82, |q| q.clamp(30, 100) as u8),
            limit_bytes: env_u64("LISEK_IMAGE_CACHE_MB").map_or(2048, |m| m.max(16)) * 1024 * 1024,
            inflight: Mutex::new(HashMap::new()),
            cpu: tokio::sync::Semaphore::new(cores.max(1)),
            made_since_sweep: AtomicU64::new(0),
        }
    }

    /// The folder of one source's copies: `<aa>/<hash>` of its path (files)
    /// or `b-<hash>` of its content (pictures in memory).
    fn folder(&self, served: &Served) -> PathBuf {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let key = match &served.source {
            Source::File(path) => format!("f:{}", path.display()),
            Source::Bytes(_) => format!("b:{}", served.version),
        };
        let mut h = DefaultHasher::new();
        key.hash(&mut h);
        let hash = format!("{:016x}", h.finish());
        self.dir.join(&hash[..2]).join(hash)
    }

    /// The copy of `served` at `step` in `want`, made now if missing.
    pub async fn variant(&self, served: &Served, step: u32, want: Want) -> Variant {
        let folder = self.folder(served);
        let stem = format!("{}-w{step}-{}", served.version, want.key());
        if let Some(found) = find(&folder, &stem).await {
            STATS.hits.fetch_add(1, Ordering::Relaxed);
            return found;
        }
        // One generation per copy; the others wait for it.
        let key = folder.join(&stem);
        let lock = {
            let mut inflight = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            inflight.entry(key.clone()).or_default().clone()
        };
        let _guard = lock.lock().await;
        let result = match find(&folder, &stem).await {
            Some(found) => {
                STATS.hits.fetch_add(1, Ordering::Relaxed);
                found
            }
            None => {
                STATS.misses.fetch_add(1, Ordering::Relaxed);
                self.make(served, &folder, &stem, step, want).await
            }
        };
        {
            let mut inflight = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
            if inflight.get(&key).is_some_and(|l| Arc::strong_count(l) <= 2) {
                inflight.remove(&key);
            }
        }
        result
    }

    async fn make(&self, served: &Served, folder: &Path, stem: &str, step: u32, want: Want) -> Variant {
        let Ok(_permit) = self.cpu.acquire().await else {
            return Variant::Original;
        };
        let served = served.clone();
        let folder = folder.to_path_buf();
        let stem = stem.to_string();
        let quality = self.quality;
        let made = tokio::task::spawn_blocking(move || make_copy(&served, &folder, &stem, step, want, quality))
            .await
            .unwrap_or_else(|err| Err(format!("panicked: {err}")));
        if self.made_since_sweep.fetch_add(1, Ordering::Relaxed) >= 200 {
            self.made_since_sweep.store(0, Ordering::Relaxed);
            let dir = self.dir.clone();
            let limit = self.limit_bytes;
            tokio::task::spawn_blocking(move || sweep(&dir, limit));
        }
        match made {
            Ok(Some(v)) => {
                STATS.generated.fetch_add(1, Ordering::Relaxed);
                v
            }
            Ok(None) => {
                STATS.originals.fetch_add(1, Ordering::Relaxed);
                Variant::Original
            }
            Err(err) => {
                STATS.failed.fetch_add(1, Ordering::Relaxed);
                tracing::debug!(%err, "image copy not made; the original is served");
                Variant::Original
            }
        }
    }
}

/// `<stem>.<ext>` in `folder`: a copy, or the `.orig` marker.
async fn find(folder: &Path, stem: &str) -> Option<Variant> {
    for (ext, content_type) in [("jpg", "image/jpeg"), ("webp", "image/webp"), ("png", "image/png"), ("orig", "")] {
        let path = folder.join(format!("{stem}.{ext}"));
        if let Ok(meta) = tokio::fs::metadata(&path).await {
            if ext == "orig" {
                return Some(Variant::Original);
            }
            touch_if_old(&path, &meta);
            return Some(Variant::Copy { path, content_type, len: meta.len() });
        }
    }
    None
}

/// Marks a copy as used (the size limit removes the least recently used),
/// at most once a day per copy.
fn touch_if_old(path: &Path, meta: &std::fs::Metadata) {
    let old = meta
        .modified()
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|age| age > Duration::from_secs(86_400));
    if old {
        let path = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            if let Ok(file) = std::fs::File::options().append(true).open(&path) {
                let _ = file.set_modified(SystemTime::now());
            }
        });
    }
}

fn write_atomic(folder: &Path, name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let tmp = folder.join(format!(".tmp-{}", uuid::Uuid::new_v4().simple()));
    std::fs::write(&tmp, data)?;
    let path = folder.join(name);
    if let Err(err) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(path)
}

/// Removes copies of older versions of the same source.
fn forget_older(folder: &Path, version: &str) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name != "source" && !name.starts_with(&format!("{version}-")) && !name.starts_with(".tmp-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Decodes, shrinks and encodes one copy (blocking). `Ok(None)`: serve the
/// original (already small enough, or a format not worth converting).
fn make_copy(served: &Served, folder: &Path, stem: &str, step: u32, want: Want, quality: u8) -> Result<Option<Variant>, String> {
    let marker = |reason: &str| -> Result<Option<Variant>, String> {
        write_atomic(folder, &format!("{stem}.orig"), reason.as_bytes()).map_err(|e| e.to_string())?;
        Ok(None)
    };
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    forget_older(folder, &served.version);
    let data: Bytes = match &served.source {
        Source::File(path) => {
            let _ = std::fs::write(folder.join("source"), path.to_string_lossy().as_bytes());
            let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
            if len > MAX_INPUT_BYTES {
                return marker("too large");
            }
            Bytes::from(std::fs::read(path).map_err(|e| e.to_string())?)
        }
        Source::Bytes(bytes) => {
            if bytes.len() as u64 > MAX_INPUT_BYTES {
                return marker("too large");
            }
            bytes.clone()
        }
    };
    let image = match decode(&data) {
        Ok(image) => image,
        Err(err) => {
            marker("unreadable")?;
            return Err(err);
        }
    };
    let Decoded { image, icc } = image;
    if image.width() <= step {
        return marker("small enough");
    }
    // Two times smaller or more (a 4K backdrop, a 1500 px poster): the
    // area-averaging thumbnail, fast and light on memory (no float buffers
    // the size of the original); close to the target: Catmull-Rom.
    let resized = if image.width() >= step * 2 {
        image.thumbnail(step, u32::MAX)
    } else {
        image.resize(step, u32::MAX, image::imageops::FilterType::CatmullRom)
    };
    let source_png = served.content_type == "image/png";
    // A colour profile other than plain sRGB only survives JPEG/PNG here.
    let webp = want == Want::Webp && icc.is_none();
    let (bytes, ext) = if webp {
        (encode_webp(&resized, quality)?, "webp")
    } else if source_png {
        let mut out = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut out);
        resized.write_with_encoder(encoder).map_err(|e| e.to_string())?;
        (out, "png")
    } else {
        let mut out = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
        if let Some(icc) = icc {
            use image::ImageEncoder as _;
            let _ = encoder.set_icc_profile(icc);
        }
        resized.to_rgb8().write_with_encoder(encoder).map_err(|e| e.to_string())?;
        (out, "jpg")
    };
    // Never send a "smaller" copy that is bigger than the original.
    if bytes.len() >= data.len() && !(webp && source_png) {
        return marker("no gain");
    }
    let content_type = match ext {
        "webp" => "image/webp",
        "png" => "image/png",
        _ => "image/jpeg",
    };
    let len = bytes.len() as u64;
    let path = write_atomic(folder, &format!("{stem}.{ext}"), &bytes).map_err(|e| e.to_string())?;
    Ok(Some(Variant::Copy { path, content_type, len }))
}

struct Decoded {
    image: image::DynamicImage,
    icc: Option<Vec<u8>>,
}

fn decode(data: &[u8]) -> Result<Decoded, String> {
    use image::ImageDecoder as _;
    let mut reader = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten().filter(|p| !is_srgb(p));
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(orientation);
    STATS.decoded.fetch_add(1, Ordering::Relaxed);
    Ok(Decoded { image, icc })
}

/// sRGB profiles (by their description) need no profile in the copy.
fn is_srgb(profile: &[u8]) -> bool {
    let text = String::from_utf8_lossy(profile);
    text.contains("sRGB") || text.contains("s\0R\0G\0B")
}

fn encode_webp(image: &image::DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let (w, h) = (image.width(), image.height());
    let out = if image.color().has_alpha() {
        let rgba = image.to_rgba8();
        webp::Encoder::from_rgba(rgba.as_raw(), w, h).encode(f32::from(quality)).to_vec()
    } else {
        let rgb = image.to_rgb8();
        webp::Encoder::from_rgb(rgb.as_raw(), w, h).encode(f32::from(quality)).to_vec()
    };
    if out.is_empty() {
        return Err("webp encoding failed".into());
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------
// Size limit, clean-up, the panel

#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
pub struct CacheUsage {
    pub bytes: u64,
    pub files: u64,
    pub limit_bytes: u64,
    pub hits: u64,
    pub misses: u64,
    pub generated: u64,
    pub originals: u64,
    pub failed: u64,
    pub not_modified: u64,
    pub webp: bool,
    pub steps: Vec<u32>,
}

/// Every copy: (path, size, last use).
fn walk(dir: &Path, out: &mut Vec<(PathBuf, u64, SystemTime)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            walk(&entry.path(), out);
        } else {
            out.push((entry.path(), meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
        }
    }
}

/// Keeps the folder under `limit` (least recently used go first), removes
/// copies whose original is gone, leftovers of interrupted writes and empty
/// folders. Blocking.
pub fn sweep(dir: &Path, limit: u64) -> (u64, u64) {
    let mut files = Vec::new();
    walk(dir, &mut files);
    let now = SystemTime::now();
    let mut removed = 0u64;
    // Originals that no longer exist.
    let mut gone = std::collections::HashSet::new();
    for (path, _, _) in &files {
        if path.file_name().is_some_and(|n| n == "source")
            && let Ok(original) = std::fs::read_to_string(path)
            && !Path::new(&original).exists()
        {
            gone.insert(path.parent().map(Path::to_path_buf));
        }
    }
    files.retain(|(path, _, modified)| {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let stale_tmp = name.starts_with(".tmp-") && now.duration_since(*modified).is_ok_and(|a| a > Duration::from_secs(3600));
        if stale_tmp || gone.contains(&path.parent().map(Path::to_path_buf)) {
            if std::fs::remove_file(path).is_ok() {
                removed += 1;
            }
            return false;
        }
        true
    });
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total > limit {
        files.sort_by_key(|f| f.2);
        let target = limit / 10 * 9;
        for (path, size, _) in &files {
            if total <= target {
                break;
            }
            if path.file_name().is_some_and(|n| n == "source") {
                continue;
            }
            if std::fs::remove_file(path).is_ok() {
                total = total.saturating_sub(*size);
                removed += 1;
            }
        }
    }
    remove_empty(dir, true);
    (total, removed)
}

fn remove_empty(dir: &Path, top: bool) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let mut empty = true;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !remove_empty(&path, false) {
                empty = false;
            }
        } else if path.file_name().is_some_and(|n| n == "source") {
            continue;
        } else {
            empty = false;
        }
    }
    if empty && !top {
        let _ = std::fs::remove_dir_all(dir);
    }
    empty
}

pub fn usage() -> CacheUsage {
    let c = cache();
    let mut files = Vec::new();
    walk(&c.dir, &mut files);
    let copies: Vec<_> = files.iter().filter(|f| !f.0.file_name().is_some_and(|n| n == "source")).collect();
    CacheUsage {
        bytes: files.iter().map(|f| f.1).sum(),
        files: copies.len() as u64,
        limit_bytes: c.limit_bytes,
        hits: STATS.hits.load(Ordering::Relaxed),
        misses: STATS.misses.load(Ordering::Relaxed),
        generated: STATS.generated.load(Ordering::Relaxed),
        originals: STATS.originals.load(Ordering::Relaxed),
        failed: STATS.failed.load(Ordering::Relaxed),
        not_modified: STATS.not_modified.load(Ordering::Relaxed),
        webp: c.webp,
        steps: STEPS.to_vec(),
    }
}

/// Empties the cache (copies are made again on demand).
pub fn clear() -> std::io::Result<()> {
    let dir = &cache().dir;
    if !dir.exists() {
        return Ok(());
    }
    let trash = dir.with_file_name(format!("images.old-{}", uuid::Uuid::new_v4().simple()));
    std::fs::rename(dir, &trash)?;
    std::thread::spawn(move || {
        let _ = std::fs::remove_dir_all(trash);
    });
    Ok(())
}

/// Rung after a scan: there may be new posters.
pub static POSTERS_CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Faza 49 (PERF-002): makes the grids' smallest poster copies after a scan,
/// one at a time, so that the first visit of a new library does not make
/// hundreds at once. Only the newest posters, and only while the cache is
/// less than half full: the rest is made on demand as before.
pub async fn warm_up() {
    let mut newest_done = SystemTime::now();
    loop {
        POSTERS_CHANGED.notified().await;
        let since = newest_done;
        newest_done = SystemTime::now();
        let made = warm_up_since(&crate::state::config_dir().join("metadata").join("posters"), since).await;
        if made > 0 {
            tracing::info!(made, "small poster copies made after the scan");
        }
    }
}

async fn warm_up_since(posters: &Path, since: SystemTime) -> usize {
    const MOST: usize = 5_000;
    let dir = posters.to_path_buf();
    let mut fresh: Vec<(SystemTime, PathBuf)> = tokio::task::spawn_blocking(move || {
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        let dated = entries.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())));
        dated.filter(|(at, path)| *at >= since && path.extension().is_some_and(|x| x == "jpg")).collect()
    })
    .await
    .unwrap_or_default();
    fresh.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let used = tokio::task::spawn_blocking(usage).await.map_or(u64::MAX, |u| u.bytes);
    if used > cache().limit_bytes / 2 {
        return 0;
    }
    let want = if cache().webp { Want::Webp } else { Want::Source };
    let mut made = 0;
    for (_, path) in fresh.into_iter().take(MOST) {
        let Ok(meta) = tokio::fs::metadata(&path).await else { continue };
        let served = Served { version: file_version(&meta), source: Source::File(path), content_type: "image/jpeg" };
        if let Variant::Copy { .. } = cache().variant(&served, STEPS[0], want).await {
            made += 1;
        }
        // Visitors come first.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    made
}

/// Background upkeep: a sweep at start and every half hour.
pub async fn upkeep() {
    loop {
        let c = cache();
        let (dir, limit) = (c.dir.clone(), c.limit_bytes);
        let _ = tokio::task::spawn_blocking(move || {
            // Leftovers of an interrupted "clear".
            if let Some(parent) = dir.parent()
                && let Ok(entries) = std::fs::read_dir(parent)
            {
                for e in entries.flatten() {
                    if e.file_name().to_string_lossy().starts_with("images.old-") {
                        let _ = std::fs::remove_dir_all(e.path());
                    }
                }
            }
            sweep(&dir, limit)
        })
        .await;
        tokio::time::sleep(Duration::from_secs(1800)).await;
    }
}

#[utoipa::path(get, path = "/api/admin/images/cache", tag = "admin", responses((status = 200, body = CacheUsage), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn admin_usage(_admin: crate::auth::AdminUser) -> axum::Json<CacheUsage> {
    axum::Json(tokio::task::spawn_blocking(usage).await.unwrap_or_default())
}

#[utoipa::path(delete, path = "/api/admin/images/cache", tag = "admin", responses((status = 204), (status = 401), (status = 403), (status = 500)), security(("lisek_auth" = [])))]
pub async fn admin_clear(_admin: crate::auth::AdminUser) -> StatusCode {
    match tokio::task::spawn_blocking(clear).await {
        Ok(Ok(())) => {
            tracing::info!("image cache cleared by an administrator");
            StatusCode::NO_CONTENT
        }
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::routing::get;
    use tower::ServiceExt;

    #[test]
    fn widths_round_up_to_a_step() {
        assert_eq!(step_for("1"), Ok(Some(342)));
        assert_eq!(step_for("342"), Ok(Some(342)));
        assert_eq!(step_for("343"), Ok(Some(500)));
        assert_eq!(step_for("1280"), Ok(Some(1280)));
        assert_eq!(step_for("1281"), Ok(None), "past the largest: the original");
        assert_eq!(step_for("0"), Err(()));
        assert_eq!(step_for("-5"), Err(()));
        assert_eq!(step_for("abc"), Err(()));
        assert_eq!(step_for("999999999"), Err(()));
        assert_eq!(query_param("a=1&w=342&v=3", "w"), Some("342"));
        assert_eq!(query_param("token=x", "w"), None);
    }

    #[test]
    fn the_game_frames_never_go_through_here() {
        // "Lisie Oko" frames: one address per round, never a cacheable copy.
        let eye = include_str!("eye.rs");
        assert!(!eye.contains("image_response") && !eye.contains("file_image") && !eye.contains("bytes_image"));
    }

    fn picture(w: u32, h: u32, seed: u8) -> image::RgbImage {
        image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 251) as u8 ^ seed, (y % 241) as u8, ((x * y) % 239) as u8]))
    }

    fn jpeg(img: &image::RgbImage) -> Vec<u8> {
        let mut out = Vec::new();
        img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)).unwrap();
        out
    }

    async fn fetch(app: &Router, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let mut req = axum::http::Request::get(uri);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap().to_vec();
        (status, headers, body)
    }

    fn width_of(bytes: &[u8]) -> u32 {
        image::load_from_memory(bytes).unwrap().width()
    }

    #[tokio::test]
    async fn copies_are_made_once_cached_and_revalidated_without_reading() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let _ = CACHE.set(VariantCache::new(dir.join("cache")));
        let media = dir.join("media");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("poster.jpg"), jpeg(&picture(1000, 1500, 1))).unwrap();
        std::fs::write(media.join("small.jpg"), jpeg(&picture(200, 300, 2))).unwrap();
        let mut broken = vec![0xFF, 0xD8, 0xFF, 0xE0];
        broken.extend(std::iter::repeat_n(7u8, 5000));
        std::fs::write(media.join("broken.jpg"), &broken).unwrap();
        let logo = image::RgbaImage::from_fn(800, 400, |x, _| image::Rgba([200, 100, 50, if x < 400 { 0 } else { 255 }]));
        let mut png = Vec::new();
        logo.write_with_encoder(image::codecs::png::PngEncoder::new(&mut png)).unwrap();
        std::fs::write(media.join("logo.png"), &png).unwrap();
        let frame = jpeg(&picture(800, 450, 3));

        let m = media.clone();
        let frame_bytes = frame.clone();
        let app = Router::new()
            .route(
                "/f/{name}",
                get(move |axum::extract::Path(name): axum::extract::Path<String>| {
                    let m = m.clone();
                    async move {
                        let ct = if name.ends_with(".png") { "image/png" } else { "image/jpeg" };
                        file_image(&m.join(name), ct).await.unwrap_or_else(|| StatusCode::NOT_FOUND.into_response())
                    }
                }),
            )
            .route("/api/users/{id}/avatar", get({
                let m = media.clone();
                move || { let m = m.clone(); async move { file_image(&m.join("small.jpg"), "image/jpeg").await.unwrap().into_response() } }
            }))
            .route("/b", get(move || { let png = png.clone(); async move { bytes_image(png, "image/png") } }))
            .route("/frame", get(move || {
                let f = frame_bytes.clone();
                async move { ([(header::CONTENT_TYPE, "image/jpeg")], f).into_response() }
            }))
            .layer(axum::middleware::from_fn(variants))
            .layer(axum::middleware::from_fn(crate::http_cache::not_modified));
        let original = std::fs::read(media.join("poster.jpg")).unwrap();

        // The original, streamed; a revalidation reads nothing.
        let (status, h, body) = fetch(&app, "/f/poster.jpg", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, original);
        let etag = h[header::ETAG].to_str().unwrap().to_string();
        assert!(etag.starts_with("\"f"), "{etag}");
        assert_eq!(h[header::CONTENT_LENGTH].to_str().unwrap(), original.len().to_string());
        let opened = STATS.files_opened.load(Ordering::Relaxed);
        let (status, _, body) = fetch(&app, "/f/poster.jpg", &[("if-none-match", &etag)]).await;
        assert_eq!((status, body.len()), (StatusCode::NOT_MODIFIED, 0));
        assert_eq!(STATS.files_opened.load(Ordering::Relaxed), opened, "a 304 opens no file");

        // A copy: rounded up to a step, made once, then served from the cache.
        let decoded = STATS.decoded.load(Ordering::Relaxed);
        let (status, h, body) = fetch(&app, "/f/poster.jpg?w=300", &[("accept", "image/jpeg")]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(h[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(h[header::VARY], "Accept");
        assert_eq!(width_of(&body), 342);
        assert!(body.len() < original.len() / 3, "{} vs {}", body.len(), original.len());
        assert_eq!(STATS.decoded.load(Ordering::Relaxed), decoded + 1);
        let copy_etag = h[header::ETAG].to_str().unwrap().to_string();
        assert!(copy_etag.contains("-w342-src"), "{copy_etag}");
        let (_, _, again) = fetch(&app, "/f/poster.jpg?w=342", &[("accept", "image/jpeg")]).await;
        assert_eq!(again, body);
        assert_eq!(STATS.decoded.load(Ordering::Relaxed), decoded + 1, "the second request decodes nothing");
        let (status, _, _) = fetch(&app, "/f/poster.jpg?w=342", &[("accept", "image/jpeg"), ("if-none-match", &copy_etag)]).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);

        // WebP for browsers that take it.
        let (_, h, webp) = fetch(&app, "/f/poster.jpg?w=342", &[("accept", "image/avif,image/webp,*/*")]).await;
        assert_eq!(h[header::CONTENT_TYPE], "image/webp");
        assert_eq!(width_of(&webp), 342);
        assert!(webp.len() < body.len(), "webp {} jpeg {}", webp.len(), body.len());

        // Never larger than the original; bad widths are refused.
        let (_, _, big) = fetch(&app, "/f/poster.jpg?w=5000", &[]).await;
        assert_eq!(big, original);
        assert_eq!(fetch(&app, "/f/poster.jpg?w=abc", &[]).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(fetch(&app, "/f/poster.jpg?w=0", &[]).await.0, StatusCode::BAD_REQUEST);
        let small = std::fs::read(media.join("small.jpg")).unwrap();
        assert_eq!(fetch(&app, "/f/small.jpg?w=342", &[]).await.2, small, "no upscaling");
        let decoded = STATS.decoded.load(Ordering::Relaxed);
        assert_eq!(fetch(&app, "/f/small.jpg?w=342", &[]).await.2, small);
        assert_eq!(STATS.decoded.load(Ordering::Relaxed), decoded, "remembered as small enough");

        // A broken picture is served as it is (not a 500).
        let (status, _, body) = fetch(&app, "/f/broken.jpg?w=342", &[]).await;
        assert_eq!((status, body), (StatusCode::OK, broken));

        // Transparency survives, in PNG and in WebP.
        let (_, h, body) = fetch(&app, "/f/logo.png?w=342", &[("accept", "image/png")]).await;
        assert_eq!(h[header::CONTENT_TYPE], "image/png");
        let img = image::load_from_memory(&body).unwrap().to_rgba8();
        assert_eq!((img.width(), img.get_pixel(10, 10)[3], img.get_pixel(300, 10)[3]), (342, 0, 255));
        let (_, h, body) = fetch(&app, "/b?w=342", &[("accept", "image/webp")]).await;
        assert_eq!(h[header::CONTENT_TYPE], "image/webp");
        let img = image::load_from_memory(&body).unwrap().to_rgba8();
        assert!(img.get_pixel(10, 10)[3] < 30 && img.get_pixel(300, 10)[3] > 225);

        // Many requests for the same new copy: one generation.
        let generated = STATS.generated.load(Ordering::Relaxed);
        let tasks: Vec<_> = (0..8)
            .map(|_| {
                let app = app.clone();
                tokio::spawn(async move { fetch(&app, "/f/poster.jpg?w=500", &[("accept", "image/jpeg")]).await })
            })
            .collect();
        let mut bodies = Vec::new();
        for t in tasks {
            bodies.push(t.await.unwrap().2);
        }
        assert!(bodies.iter().all(|b| b == &bodies[0] && width_of(b) == 500));
        assert_eq!(STATS.generated.load(Ordering::Relaxed), generated + 1);

        // Game frames and other plain responses are left alone.
        let (status, h, body) = fetch(&app, "/frame?w=342", &[("accept", "image/webp")]).await;
        assert_eq!((status, body), (StatusCode::OK, frame));
        assert!(h.get(header::VARY).is_none() && h.get(header::ETAG).is_none());

        // The server's own versions (avatars) are kept for a year; a
        // client's "reload" counter elsewhere is not trusted with that.
        let (_, h, _) = fetch(&app, "/api/users/1/avatar?v=3", &[]).await;
        assert_eq!(h[header::CACHE_CONTROL], IMMUTABLE);
        let (_, h, _) = fetch(&app, "/f/poster.jpg?v=3", &[]).await;
        assert_eq!(h[header::CACHE_CONTROL], crate::http_cache::REVALIDATE);

        // A new poster (new cover, a Fix match): new copies, the old ones go.
        std::fs::write(media.join("poster.jpg"), jpeg(&picture(1200, 1800, 9))).unwrap();
        let (_, h, body) = fetch(&app, "/f/poster.jpg?w=342", &[("accept", "image/jpeg")]).await;
        assert_ne!(h[header::ETAG].to_str().unwrap(), copy_etag);
        let new_px = image::load_from_memory(&body).unwrap().to_rgb8().get_pixel(5, 5).0;
        assert_ne!(new_px, image::load_from_memory(&again).unwrap().to_rgb8().get_pixel(5, 5).0);
        let folder = cache().folder(&Served { source: Source::File(media.join("poster.jpg")), content_type: "image/jpeg", version: String::new() });
        let names: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        let version = h[header::ETAG].to_str().unwrap().trim_matches('"').split("-w").next().unwrap().to_string();
        assert!(names.iter().all(|n| n == "source" || n.starts_with(&version)), "{names:?}");

        // After a scan the new posters' smallest copies are made ahead.
        let posters = media.join("posters");
        std::fs::create_dir(&posters).unwrap();
        std::fs::write(posters.join("a.jpg"), jpeg(&picture(1000, 1500, 4))).unwrap();
        std::fs::write(posters.join("b.txt"), b"x").unwrap();
        assert_eq!(warm_up_since(&posters, SystemTime::now() + Duration::from_secs(60)).await, 0, "nothing new");
        assert_eq!(warm_up_since(&posters, SystemTime::UNIX_EPOCH).await, 1);
        let ready = Served {
            source: Source::File(posters.join("a.jpg")),
            content_type: "image/jpeg",
            version: file_version(&std::fs::metadata(posters.join("a.jpg")).unwrap()),
        };
        let stem = format!("{}-w342-{}", ready.version, if cache().webp { Want::Webp } else { Want::Source }.key());
        assert!(matches!(find(&cache().folder(&ready), &stem).await, Some(Variant::Copy { .. })));

        // The size limit removes the least recently used; a gone original takes its copies.
        let (_, removed) = sweep(&cache().dir, 1);
        assert!(removed > 0);
        fetch(&app, "/f/poster.jpg?w=342", &[]).await;
        std::fs::remove_file(media.join("poster.jpg")).unwrap();
        sweep(&cache().dir, u64::MAX);
        assert!(!folder.exists());
        let usage = usage();
        assert_eq!(usage.steps, STEPS.to_vec());
    }
}
