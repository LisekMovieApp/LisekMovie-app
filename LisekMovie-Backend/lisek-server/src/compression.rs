//! Faza 41: gzip/brotli for text the API sends (JSON lists above all, and
//! the IPTV channel list and guide), for clients that ask for it with
//! `Accept-Encoding`. Without that header nothing changes.
//!
//! Never compressed: pictures (already compressed), video, audio, HLS
//! playlists and segments, e-book files, partial responses (`Range`:
//! compressing them would break the byte offsets), WebSocket upgrades,
//! event streams, the "Lisie Oko" game frames, anything under 1 KiB, and
//! anything already encoded. A moderate level (4): most of the gain for
//! little CPU. `LISEK_HTTP_COMPRESSION=0` switches it off (a reverse proxy
//! that compresses already).
//!
//! A compressed body is a different representation, so its `ETag` becomes
//! weak (`W/"…"`); `http_cache::not_modified` compares both forms.

use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use tower_http::compression::predicate::{And, Predicate, SizeAbove};
use tower_http::compression::{CompressionLayer, CompressionLevel};

/// Smaller bodies are not worth a compression frame.
pub const MIN_BYTES: u64 = 1024;

/// Compress only text worth it (see the module comment).
#[derive(Clone, Copy, Debug)]
pub struct TextOnly {
    enabled: bool,
}

/// Content types that are compressed.
pub fn compressible(content_type: &str) -> bool {
    let base = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        base.as_str(),
        "application/json" | "application/problem+json" | "application/xml" | "text/xml" | "text/csv" | "text/plain"
            // The IPTV channel list (M3U). HLS playlists are
            // `application/vnd.apple.mpegurl` and stay as they are.
            | "audio/x-mpegurl"
    )
}

impl Predicate for TextOnly {
    fn should_compress<B>(&self, response: &axum::http::Response<B>) -> bool
    where
        B: http_body::Body,
    {
        if !self.enabled || response.status() != StatusCode::OK {
            return false;
        }
        let headers = response.headers();
        if headers.contains_key(header::CONTENT_RANGE) || headers.contains_key(header::CONTENT_ENCODING) {
            return false;
        }
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(compressible)
    }
}

pub fn enabled() -> bool {
    std::env::var("LISEK_HTTP_COMPRESSION").map_or(true, |v| !(v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false")))
}

/// The layer: gzip and brotli, level 4, text over 1 KiB.
pub fn layer() -> CompressionLayer<And<TextOnly, SizeAbove>> {
    CompressionLayer::new()
        .gzip(true)
        .br(true)
        .quality(CompressionLevel::Precise(4))
        .compress_when(TextOnly { enabled: enabled() }.and(SizeAbove::new(MIN_BYTES)))
}

/// Outside the compression layer: a compressed body gets a weak `ETag`.
pub async fn weak_etag(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    if response.headers().contains_key(header::CONTENT_ENCODING)
        && let Some(etag) = response.headers().get(header::ETAG)
        && let Ok(text) = etag.to_str()
        && !text.starts_with("W/")
        && let Ok(weak) = HeaderValue::from_str(&format!("W/{text}"))
    {
        response.headers_mut().insert(header::ETAG, weak);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::response::IntoResponse;
    use axum::routing::get;
    use std::io::Read;
    use tower::ServiceExt;

    fn list() -> String {
        let items: Vec<_> = (0..300)
            .map(|i| serde_json::json!({"id": format!("00000000-0000-0000-0000-{i:012}"), "title": format!("Film numer {i}"), "year": 1990 + i % 30, "poster_url": format!("/api/media/{i}/poster")}))
            .collect();
        serde_json::json!({ "items": items }).to_string()
    }

    fn app() -> Router {
        let json = list();
        let small = "{\"ok\":true}".to_string();
        let j2 = json.clone();
        Router::new()
            .route("/list", get(move || { let j = json.clone(); async move { ([(header::CONTENT_TYPE, "application/json"), (header::ETAG, "\"abc\"")], j).into_response() } }))
            .route("/small", get(move || { let s = small.clone(); async move { ([(header::CONTENT_TYPE, "application/json")], s).into_response() } }))
            .route("/m3u", get(|| async { ([(header::CONTENT_TYPE, "audio/x-mpegurl; charset=utf-8")], "#EXTINF:-1,Kanał\nhttp://x/1\n".repeat(200)).into_response() }))
            .route("/hls", get(|| async { ([(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")], "#EXTINF:6.0,\nseg.ts\n".repeat(400)).into_response() }))
            .route("/video", get(|| async { ([(header::CONTENT_TYPE, "video/mp4")], vec![0u8; 50_000]).into_response() }))
            .route("/jpeg", get(|| async { ([(header::CONTENT_TYPE, "image/jpeg")], vec![7u8; 50_000]).into_response() }))
            .route("/range", get(move || { let j = j2.clone(); async move { (StatusCode::PARTIAL_CONTENT, [(header::CONTENT_TYPE, "application/json"), (header::CONTENT_RANGE, "bytes 0-99/5000")], j).into_response() } }))
            .layer(layer())
            .layer(axum::middleware::from_fn(weak_etag))
    }

    async fn send(app: &Router, uri: &str, encoding: Option<&str>) -> (axum::http::HeaderMap, Vec<u8>) {
        let mut req = axum::http::Request::get(uri);
        if let Some(e) = encoding {
            req = req.header(header::ACCEPT_ENCODING, e);
        }
        let res = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        let headers = res.headers().clone();
        (headers, axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap().to_vec())
    }

    #[tokio::test]
    async fn json_is_compressed_for_clients_that_ask_and_nothing_else_is() {
        let app = app();
        let (plain_h, plain) = send(&app, "/list", None).await;
        assert!(plain_h.get(header::CONTENT_ENCODING).is_none(), "no Accept-Encoding: as before");
        assert_eq!(plain_h[header::ETAG], "\"abc\"");

        let (h, gz) = send(&app, "/list", Some("gzip")).await;
        assert_eq!(h[header::CONTENT_ENCODING], "gzip");
        assert_eq!(h[header::ETAG], "W/\"abc\"", "a compressed body has a weak ETag");
        assert!(h.get_all(header::VARY).iter().any(|v| v.to_str().unwrap().to_ascii_lowercase().contains("accept-encoding")));
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&gz[..]).read_to_end(&mut out).unwrap();
        assert_eq!(out, plain, "the same content after decompression");
        assert!(gz.len() * 4 < plain.len(), "gzip {} of {}", gz.len(), plain.len());

        let (h, br) = send(&app, "/list", Some("br;q=1.0, gzip;q=0.8")).await;
        assert_eq!(h[header::CONTENT_ENCODING], "br");
        assert!(br.len() < plain.len() / 4);

        // Small bodies, video, pictures, HLS and partial responses: untouched.
        for path in ["/small", "/video", "/jpeg", "/hls", "/range"] {
            let (h, _) = send(&app, path, Some("gzip, br")).await;
            assert!(h.get(header::CONTENT_ENCODING).is_none(), "{path}");
        }
        // The IPTV channel list (M3U) is text.
        let (h, _) = send(&app, "/m3u", Some("gzip")).await;
        assert_eq!(h[header::CONTENT_ENCODING], "gzip");
    }

    #[test]
    fn content_types() {
        assert!(compressible("application/json; charset=utf-8"));
        assert!(compressible("application/xml; charset=utf-8"));
        assert!(!compressible("application/vnd.apple.mpegurl"));
        assert!(!compressible("image/jpeg"));
        assert!(!compressible("text/event-stream"));
        assert!(!compressible("application/epub+zip"));
    }
}
