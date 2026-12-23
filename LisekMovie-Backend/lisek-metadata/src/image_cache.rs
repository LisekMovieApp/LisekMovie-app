//! Downloads a poster/backdrop image from a metadata provider's CDN and
//! writes it to disk — either directly into a library's own media folder
//! (`poster.jpg`/`backdrop.jpg` next to the video
//! file — see [`save_image`]) or into the app's own local metadata cache,
//! so a served poster never depends on the video library's own folder
//! permissions (which may be read-only, or on removable/network storage)
//! and the app never has to re-fetch the same image from a provider on
//! every page load.
//!
//! Cache layout: `{config_dir}/metadata/posters/{item_id}.jpg`,
//! `{config_dir}/metadata/backdrops/{item_id}.jpg`, and
//! `{config_dir}/metadata/logos/{item_id}.png` — see
//! [`poster_cache_path`]/[`backdrop_cache_path`]/[`logo_cache_path`].
//! `config_dir` itself is
//! `lisek-server`'s concern (an env var with a sensible default); this
//! module only needs *a* directory, not where it comes from. Likewise, the
//! exact filename used inside a media folder (`poster.jpg`, `backdrop.jpg`)
//! is decided by the caller (`lisek-server`'s `metadata_enrichment`) — this
//! module only needs *a* destination path, not the naming convention.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum ImageCacheError {
    #[error("failed to download image: {0}")]
    Download(String),
    #[error("provider returned {0} for the image request")]
    UnexpectedStatus(u16),
    /// Not a picture, or a harmful one; asking again changes nothing.
    #[error("the downloaded file was refused: {0}")]
    Refused(&'static str),
    #[error("failed to write cached image to disk: {0}")]
    Io(String),
}

impl From<reqwest::Error> for ImageCacheError {
    fn from(err: reqwest::Error) -> Self {
        // Without the address: a link may carry a token.
        ImageCacheError::Download(err.without_url().to_string())
    }
}

impl From<std::io::Error> for ImageCacheError {
    fn from(err: std::io::Error) -> Self {
        ImageCacheError::Io(err.to_string())
    }
}

/// Where a given item's cached poster lives (whether or not it's been
/// downloaded yet) — a pure path computation, so both the download step and
/// whatever later serves the file agree on the same layout without either
/// depending on the other.
pub fn poster_cache_path(config_dir: &Path, item_id: Uuid) -> PathBuf {
    config_dir
        .join("metadata")
        .join("posters")
        .join(format!("{item_id}.jpg"))
}

/// Same as [`poster_cache_path`] for the backdrop image.
pub fn backdrop_cache_path(config_dir: &Path, item_id: Uuid) -> PathBuf {
    config_dir
        .join("metadata")
        .join("backdrops")
        .join(format!("{item_id}.jpg"))
}

/// Same as [`poster_cache_path`] for the transparent title-logo image —
/// `.png`, not `.jpg`, since a logo needs real transparency and every logo
/// this app ever downloads has already been filtered down to PNG at the
/// provider layer (see `LisekMovie-plugin-tmdb`'s own doc comment on why a
/// non-PNG logo is treated as "no logo" rather than saved mislabeled).
pub fn logo_cache_path(config_dir: &Path, item_id: Uuid) -> PathBuf {
    config_dir
        .join("metadata")
        .join("logos")
        .join(format!("{item_id}.png"))
}

/// Downloads whatever's at `url` and writes it to `dest`, creating any
/// missing parent directories first. Always overwrites an existing file at
/// `dest` — a re-scan that finds a new provider match for an item is
/// expected to replace its previously cached image, not leave a stale one
/// behind.
pub async fn download_image(
    http: &reqwest::Client,
    url: &str,
    dest: &Path,
) -> Result<(), ImageCacheError> {
    let bytes = fetch_bytes(http, url).await?;
    write_bytes(dest, &bytes).await?;
    Ok(())
}

/// Downloads whatever's at `url` once, then writes it to `media_folder_dest`
/// when that's `Some` (a library with "save metadata in the media folder"
/// turned on) — falling back to `fallback_dest` (the local config-dir
/// cache) only when that write fails with a permission error, which is by
/// far the most common real-world reason a media folder can't be written
/// to (a read-only network share, a mount the app's own process doesn't
/// own). Any *other* write error (disk full, a genuinely broken path) is
/// still propagated rather than silently masked by a fallback attempt that
/// would likely fail the exact same way.
///
/// Returns `true` when the fallback path was the one actually used —
/// `false` covers both "no media-folder destination was requested at all"
/// (the library has the setting turned off) and "the media-folder write
/// succeeded." The caller (`lisek-server`'s `metadata_enrichment`) persists
/// that as `media_items.metadata_fallback`, but only means it as "a
/// permission problem happened" in the `Some(dest)` case — see this
/// crate's own doc comment and the Faza 5 round-2 migration for why a
/// deliberately-off setting is never treated as an exception worth
/// flagging.
pub async fn save_image(
    http: &reqwest::Client,
    url: &str,
    media_folder_dest: Option<&Path>,
    fallback_dest: &Path,
) -> Result<bool, ImageCacheError> {
    let bytes = fetch_bytes(http, url).await?;
    store_image(&bytes, media_folder_dest, fallback_dest).await
}

/// Downloads an image without writing it anywhere — for callers that write
/// the same bytes to several items (every episode of one series).
pub async fn fetch_image(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, ImageCacheError> {
    fetch_bytes(http, url).await
}

/// The write half of [`save_image`], same destinations and fallback rule,
/// same return value.
pub async fn store_image(
    bytes: &[u8],
    media_folder_dest: Option<&Path>,
    fallback_dest: &Path,
) -> Result<bool, ImageCacheError> {
    if let Some(dest) = media_folder_dest {
        let result = write_bytes(dest, bytes).await;
        if should_fall_back(&result) {
            let err = result.expect_err("should_fall_back only returns true for an Err");
            tracing::warn!(
                path = %dest.display(),
                %err,
                "media-folder image write denied — falling back to the local cache"
            );
        } else {
            return result.map(|()| false).map_err(Into::into);
        }
    }

    write_bytes(fallback_dest, bytes).await?;
    Ok(media_folder_dest.is_some())
}

/// Faza 42: waits before the second and third try of an image download.
const RETRY_DELAYS: [std::time::Duration; 2] =
    [std::time::Duration::from_millis(500), std::time::Duration::from_millis(1500)];

/// Up to three tries: a dropped connection, a timeout, 429 or a 5xx answer
/// is often gone a second later, and one such blip used to leave a poster
/// empty until the next refresh pass. A 404 or another 4xx is final.
async fn fetch_bytes(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, ImageCacheError> {
    fetch_bytes_with(http, url, &RETRY_DELAYS).await
}

async fn fetch_bytes_with(
    http: &reqwest::Client,
    url: &str,
    delays: &[std::time::Duration],
) -> Result<Vec<u8>, ImageCacheError> {
    let mut attempt = 0;
    loop {
        let result = fetch_once(http, url).await;
        match result {
            Err(ref err) if is_transient(err) && attempt < delays.len() => {
                // A little jitter, so many downloads failing together do not retry together.
                let jitter = std::time::Duration::from_millis(u64::from(uuid::Uuid::new_v4().as_bytes()[0]));
                tracing::debug!(url, %err, attempt = attempt + 1, "image download failed; trying again");
                tokio::time::sleep(delays[attempt] + jitter).await;
                attempt += 1;
            }
            other => return other,
        }
    }
}

/// The largest picture kept. TMDB's original posters are 1 to 5 MB.
pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
/// The longest side kept: a small file can unpack into gigabytes.
pub const MAX_IMAGE_SIDE: u32 = 12_000;
const MAX_IMAGE_PIXELS: u64 = 80_000_000;

/// Faza 50 (PSEC-004): whether the bytes are a picture of a kind and size
/// the server serves. The kind is read from the content, never from the
/// address or the `Content-Type` a provider sent; only the header is read,
/// nothing is unpacked.
pub fn check_image(bytes: &[u8]) -> Result<(), ImageCacheError> {
    use image::ImageFormat;
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ImageCacheError::Refused("not a picture"))?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif)
    ) {
        return Err(ImageCacheError::Refused("not a JPEG, PNG, WebP or GIF picture"));
    }
    let (width, height) = reader
        .into_dimensions()
        .map_err(|_| ImageCacheError::Refused("a damaged picture"))?;
    if width == 0
        || height == 0
        || width.max(height) > MAX_IMAGE_SIDE
        || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
    {
        return Err(ImageCacheError::Refused("the picture's dimensions are out of range"));
    }
    Ok(())
}

async fn fetch_once(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, ImageCacheError> {
    let mut response = http.get(url).send().await?;
    let status = response.status();
    if !status.is_success() {
        return Err(ImageCacheError::UnexpectedStatus(status.as_u16()));
    }
    let too_large = ImageCacheError::Refused("the file is too large");
    if response.content_length().is_some_and(|len| len > MAX_IMAGE_BYTES as u64) {
        return Err(too_large);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > MAX_IMAGE_BYTES {
            return Err(too_large);
        }
        bytes.extend_from_slice(&chunk);
    }
    check_image(&bytes)?;
    Ok(bytes)
}

/// Worth another try: network errors, 408, 429 and 5xx.
fn is_transient(err: &ImageCacheError) -> bool {
    match err {
        ImageCacheError::Download(_) => true,
        ImageCacheError::UnexpectedStatus(status) => matches!(status, 408 | 429 | 500..=599),
        ImageCacheError::Refused(_) | ImageCacheError::Io(_) => false,
    }
}

/// Writes through a temporary file next to `dest` and renames it into
/// place, so a request reading the image meanwhile sees the old file or the
/// new one, never half of one. Where the rename is refused (Windows, while
/// another process holds the old file open) the file is written in place.
async fn write_bytes(dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let Some(name) = dest.file_name() else {
        return tokio::fs::write(dest, bytes).await;
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let mut temp_name = std::ffi::OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(".{}-{stamp}.tmp", std::process::id()));
    let temp = dest.with_file_name(temp_name);
    tokio::fs::write(&temp, bytes).await?;
    if tokio::fs::rename(&temp, dest).await.is_ok() {
        return Ok(());
    }
    let _ = tokio::fs::remove_file(&temp).await;
    tokio::fs::write(dest, bytes).await
}

fn is_permission_denied(err: &std::io::Error) -> bool {
    err.kind() == ErrorKind::PermissionDenied
}

/// Whether a media-folder write's outcome should trigger the fallback to
/// the local cache — factored out on its own (rather than inlined into
/// [`save_image`]) so it can be unit-tested against a manually constructed
/// [`std::io::Error`] instead of a real permission-denied filesystem
/// condition. This module's own test suite runs as root in this project's
/// CI sandbox, and root bypasses ordinary Unix permission bits entirely —
/// a `chmod`-based integration test here would silently pass without ever
/// exercising the fallback branch it claims to, which is exactly the kind
/// of false-confidence bug this project has been burned by before (see the
/// project notes on measuring actual behavior instead of trusting
/// plausible-looking code). On the real Windows deployment target this
/// runs on, a denied ACL write reliably surfaces as `PermissionDenied`
/// regardless of this test-environment quirk.
fn should_fall_back(write_result: &std::io::Result<()>) -> bool {
    matches!(write_result, Err(err) if is_permission_denied(err))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// Faza 42: a blip (503, then 200) is retried; a 404 is not.
    #[tokio::test]
    async fn a_failed_download_is_tried_again_but_a_missing_picture_is_not() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/blip.jpg"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(2)
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/blip.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(1, 1)))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET")).and(path("/gone.jpg")).respond_with(ResponseTemplate::new(404)).expect(1).mount(&server).await;
        let http = reqwest::Client::new();
        let quick = [std::time::Duration::from_millis(1); 2];
        let bytes = fetch_bytes_with(&http, &format!("{}/blip.jpg", server.uri()), &quick).await.unwrap();
        assert_eq!(bytes, png(1, 1));
        let gone = fetch_bytes_with(&http, &format!("{}/gone.jpg", server.uri()), &quick).await;
        assert!(matches!(gone, Err(ImageCacheError::UnexpectedStatus(404))));
        // Three 503s in a row: the third answer is the error.
        Mock::given(method("GET")).and(path("/down.jpg")).respond_with(ResponseTemplate::new(503)).expect(3).mount(&server).await;
        let down = fetch_bytes_with(&http, &format!("{}/down.jpg", server.uri()), &quick).await;
        assert!(matches!(down, Err(ImageCacheError::UnexpectedStatus(503))));
        assert!(is_transient(&ImageCacheError::Download("reset".into())));
        assert!(!is_transient(&ImageCacheError::Io("disk".into())));
    }

    #[test]
    fn cache_paths_are_namespaced_by_kind_and_named_by_item_id() {
        let config_dir = Path::new("/config");
        let item_id = Uuid::nil();

        assert_eq!(
            poster_cache_path(config_dir, item_id),
            Path::new("/config/metadata/posters/00000000-0000-0000-0000-000000000000.jpg")
        );
        assert_eq!(
            backdrop_cache_path(config_dir, item_id),
            Path::new("/config/metadata/backdrops/00000000-0000-0000-0000-000000000000.jpg")
        );
        assert_eq!(
            logo_cache_path(config_dir, item_id),
            Path::new("/config/metadata/logos/00000000-0000-0000-0000-000000000000.png")
        );
    }

    #[tokio::test]
    async fn download_image_writes_the_response_body_to_disk() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/poster.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(2, 1)))
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("nested").join("poster.jpg");
        let http = reqwest::Client::new();

        download_image(&http, &format!("{}/poster.jpg", server.uri()), &dest)
            .await
            .unwrap();

        let written = std::fs::read(&dest).unwrap();
        assert_eq!(written, png(2, 1));
    }

    #[tokio::test]
    async fn download_image_reports_a_non_success_status_instead_of_caching_an_error_page() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/missing.jpg"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("poster.jpg");
        let http = reqwest::Client::new();

        let result = download_image(&http, &format!("{}/missing.jpg", server.uri()), &dest).await;
        assert!(matches!(
            result,
            Err(ImageCacheError::UnexpectedStatus(404))
        ));
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn download_image_overwrites_an_existing_cached_file() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/poster.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(3, 1)))
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("poster.jpg");
        std::fs::write(&dest, b"stale-bytes").unwrap();
        let http = reqwest::Client::new();

        download_image(&http, &format!("{}/poster.jpg", server.uri()), &dest)
            .await
            .unwrap();

        assert_eq!(std::fs::read(&dest).unwrap(), png(3, 1));
    }

    #[test]
    fn should_fall_back_only_for_a_permission_denied_write_error() {
        assert!(should_fall_back(&Err(std::io::Error::from(
            ErrorKind::PermissionDenied
        ))));
        assert!(!should_fall_back(&Ok(())));
        assert!(!should_fall_back(&Err(std::io::Error::from(
            ErrorKind::NotFound
        ))));
        assert!(!should_fall_back(&Err(std::io::Error::from(
            ErrorKind::Other
        ))));
    }

    #[tokio::test]
    async fn save_image_writes_to_the_media_folder_and_never_touches_the_fallback_when_writable() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/poster.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(4, 1)))
            .mount(&server)
            .await;

        let media_dir = tempfile::tempdir().unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        let media_dest = media_dir.path().join("poster.jpg");
        let fallback_dest = cache_dir.path().join("posters").join("fallback.jpg");
        let http = reqwest::Client::new();

        let used_fallback = save_image(
            &http,
            &format!("{}/poster.jpg", server.uri()),
            Some(&media_dest),
            &fallback_dest,
        )
        .await
        .unwrap();

        assert!(!used_fallback);
        assert_eq!(std::fs::read(&media_dest).unwrap(), png(4, 1));
        assert!(!fallback_dest.exists());
    }

    #[tokio::test]
    async fn save_image_writes_straight_to_the_fallback_when_no_media_folder_destination_is_given()
    {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/backdrop.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(5, 1)))
            .mount(&server)
            .await;

        let cache_dir = tempfile::tempdir().unwrap();
        let fallback_dest = cache_dir.path().join("backdrops").join("item.jpg");
        let http = reqwest::Client::new();

        let used_fallback = save_image(
            &http,
            &format!("{}/backdrop.jpg", server.uri()),
            None,
            &fallback_dest,
        )
        .await
        .unwrap();

        // `false` here specifically means "no media-folder destination was
        // ever requested" — this is the "the library has the setting
        // turned off" case, not a permission problem, so the caller must
        // not record this as a `metadata_fallback` exception either.
        assert!(!used_fallback);
        assert_eq!(std::fs::read(&fallback_dest).unwrap(), png(5, 1));
    }

    #[tokio::test]
    async fn save_image_propagates_a_non_permission_write_error_instead_of_silently_falling_back() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/poster.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(png(6, 1)))
            .mount(&server)
            .await;

        let media_dir = tempfile::tempdir().unwrap();
        // A regular file where a directory component is expected: this
        // isn't a permission problem, so it must never be treated as one —
        // `create_dir_all` fails with `NotADirectory`/`AlreadyExists`
        // rather than `PermissionDenied`, for any user including root
        // (unlike a `chmod`-based test, which root would simply bypass —
        // see `should_fall_back`'s doc comment).
        let blocking_file = media_dir.path().join("not-a-directory");
        std::fs::write(&blocking_file, b"i am a file, not a directory").unwrap();
        let media_dest = blocking_file.join("poster.jpg");

        let cache_dir = tempfile::tempdir().unwrap();
        let fallback_dest = cache_dir.path().join("posters").join("fallback.jpg");
        let http = reqwest::Client::new();

        let result = save_image(
            &http,
            &format!("{}/poster.jpg", server.uri()),
            Some(&media_dest),
            &fallback_dest,
        )
        .await;

        assert!(matches!(result, Err(ImageCacheError::Io(_))));
        assert!(
            !fallback_dest.exists(),
            "a non-permission error must not silently fall back to the cache"
        );
    }

    /// A real picture; the width tells them apart.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(width, height).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// The header of a PNG that claims to be `width` by `height`.
    fn claimed(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = png(1, 1);
        bytes[16..20].copy_from_slice(&width.to_be_bytes());
        bytes[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = crc32(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&crc.to_be_bytes());
        bytes
    }

    fn crc32(data: &[u8]) -> u32 {
        !data.iter().fold(!0u32, |mut crc, byte| {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
            crc
        })
    }

    #[tokio::test]
    async fn only_real_pictures_of_a_sane_size_are_kept() {
        let refused: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"<html><script>alert(1)</script></html>".to_vec(),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert(1)\"/>".to_vec(),
            b"\x89PNG\r\n\x1a\n".to_vec(),
            b"BM".repeat(100),
            claimed(100_000, 100_000),
            claimed(12_000, 12_000),
        ];
        for body in refused {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(200).insert_header("Content-Type", "image/jpeg").set_body_bytes(body.clone()))
                .expect(1)
                .mount(&server)
                .await;
            let result = fetch_image(&reqwest::Client::new(), &server.uri()).await;
            assert!(matches!(result, Err(ImageCacheError::Refused(_))), "{:?}", String::from_utf8_lossy(&body));
        }
        assert!(check_image(&claimed(2000, 3000)).is_ok());
    }

    #[tokio::test]
    async fn a_download_is_cut_off_at_the_limit() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0u8; MAX_IMAGE_BYTES + 1]))
            .mount(&server)
            .await;
        let result = fetch_image(&reqwest::Client::new(), &format!("{}/x?token=SECRET", server.uri())).await;
        assert!(matches!(result, Err(ImageCacheError::Refused("the file is too large"))));
        let offline = fetch_bytes_with(&reqwest::Client::new(), "http://127.0.0.1:9/x?token=SECRET", &[]).await.unwrap_err();
        assert!(!offline.to_string().contains("SECRET"));
    }
}
