//! Faza 28: what music, audiobook and e-book pages share — reading audio
//! tags through the existing ffprobe, covers (embedded through ffmpeg or
//! a picture in the folder), serving a file with byte ranges, and the
//! ffmpeg stream for formats a browser cannot play.
//!
//! ffprobe already reads ID3v1/v2, Vorbis comments (FLAC, Ogg, Opus),
//! MP4 atoms (m4a, m4b, ALAC), APE, WavPack, ASF (wma), AIFF and DSF
//! tags, and m4b chapters, so no second tag library is needed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use lisek_core::playback_settings::PlaybackSettings;

/// One file's tags and technical facts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioMeta {
    /// Lower-case tag names; format tags win over stream tags.
    pub tags: BTreeMap<String, String>,
    pub duration: Option<f64>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<i32>,
    pub sample_rate: Option<i32>,
    pub channels: Option<i32>,
    /// An embedded picture (APIC, FLAC PICTURE, MP4 covr).
    pub has_picture: bool,
    /// Start and title of the file's chapters (m4b).
    pub chapters: Vec<(f64, String)>,
}

impl AudioMeta {
    /// The first non-empty tag of `names`.
    pub fn tag(&self, names: &[&str]) -> Option<&str> {
        names.iter().filter_map(|n| self.tags.get(*n)).map(|v| v.trim()).find(|v| !v.is_empty())
    }
}

/// "3/12" or "03" → 3.
pub fn leading_number(value: &str) -> Option<i32> {
    let digits: String = value.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok().filter(|n| *n > 0 && *n < 10_000)
}

/// A year from "2019", "2019-05-01" or "2019/05".
pub fn year_of(value: &str) -> Option<i32> {
    let digits: String = value.trim().chars().take(4).collect();
    digits.parse().ok().filter(|y| (1000..=2200).contains(y))
}

fn number(value: &serde_json::Value) -> Option<f64> {
    match value {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// The facts from ffprobe's JSON (`-show_format -show_streams
/// -show_chapters`).
pub fn parse_probe(json: &serde_json::Value) -> AudioMeta {
    let mut meta = AudioMeta::default();
    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    if let Some(audio) = audio {
        meta.codec = audio["codec_name"].as_str().map(str::to_string);
        meta.sample_rate = number(&audio["sample_rate"]).map(|v| v as i32);
        meta.channels = audio["channels"].as_i64().map(|v| v as i32);
        meta.bitrate_kbps = number(&audio["bit_rate"]).map(|b| (b / 1000.0).round() as i32);
        // Vorbis comments of Ogg/Opus live on the stream.
        if let Some(tags) = audio["tags"].as_object() {
            for (k, v) in tags {
                if let Some(v) = v.as_str() {
                    meta.tags.insert(k.to_lowercase(), v.to_string());
                }
            }
        }
    }
    meta.has_picture = streams.iter().any(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64() == Some(1));
    let format = &json["format"];
    meta.duration = number(&format["duration"]).filter(|d| d.is_finite() && *d >= 0.0);
    if meta.bitrate_kbps.is_none() {
        meta.bitrate_kbps = number(&format["bit_rate"]).map(|b| (b / 1000.0).round() as i32);
    }
    if let Some(tags) = format["tags"].as_object() {
        for (k, v) in tags {
            if let Some(v) = v.as_str() {
                meta.tags.insert(k.to_lowercase(), v.to_string());
            }
        }
    }
    // Long tag values (embedded lyrics, descriptions) are capped.
    for value in meta.tags.values_mut() {
        if value.len() > 64 * 1024 {
            let mut end = 64 * 1024;
            while !value.is_char_boundary(end) {
                end -= 1;
            }
            value.truncate(end);
        }
    }
    for chapter in json["chapters"].as_array().into_iter().flatten().take(2000) {
        let Some(start) = number(&chapter["start_time"]) else { continue };
        let title = chapter["tags"]["title"].as_str().unwrap_or_default().trim().to_string();
        meta.chapters.push((start.max(0.0), title));
    }
    meta
}

fn command(name: &str, settings: &PlaybackSettings) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(lisek_playback::transcode::binary_path(name, settings));
    command.kill_on_drop(true).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    command
}

/// Runs ffprobe on one file (20 s at most).
pub async fn probe(path: &Path, settings: &PlaybackSettings) -> Result<AudioMeta, String> {
    let mut cmd = command("ffprobe", settings);
    cmd.args(["-v", "error", "-show_streams", "-show_format", "-show_chapters", "-of", "json"]).args(lisek_playback::transcode::LIBRARY_INPUT).arg(path);
    let output = tokio::time::timeout(Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| "probe_timed_out".to_string())?
        .map_err(|_| "ffprobe_unavailable".to_string())?;
    if !output.status.success() {
        return Err("probe_failed".into());
    }
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|_| "probe_failed".to_string())?;
    Ok(parse_probe(&json))
}

const MAX_PICTURE: usize = 8 * 1024 * 1024;

/// The embedded picture of an audio file, through ffmpeg.
pub async fn embedded_picture(path: &Path, settings: &PlaybackSettings) -> Option<Vec<u8>> {
    let mut cmd = command("ffmpeg", settings);
    cmd.args(["-nostdin", "-v", "error"]).args(lisek_playback::transcode::LIBRARY_INPUT).arg("-i").arg(path).args(["-map", "0:v:0", "-frames:v", "1", "-c:v", "copy", "-f", "image2pipe", "pipe:1"]);
    let output = tokio::time::timeout(Duration::from_secs(15), cmd.output()).await.ok()?.ok()?;
    (output.status.success() && !output.stdout.is_empty() && output.stdout.len() <= MAX_PICTURE).then_some(output.stdout)
}

/// The MIME type of a picture from its first bytes.
pub fn image_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

/// A cover picture in a folder: `cover`, `folder`, `front`, `album`,
/// `poster` (jpg, jpeg, png, webp), any case.
pub fn folder_cover(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(usize, PathBuf)> = None;
    for entry in entries.flatten().take(5000) {
        let path = entry.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(str::to_lowercase) else { continue };
        let ext = path.extension().and_then(|s| s.to_str()).map(str::to_lowercase).unwrap_or_default();
        if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
            continue;
        }
        let rank = ["cover", "folder", "front", "album", "poster"].iter().position(|n| *n == stem);
        if let Some(rank) = rank
            && best.as_ref().is_none_or(|(r, _)| rank < *r)
        {
            best = Some((rank, path));
        }
    }
    best.map(|(_, p)| p)
}

/// A picture as a response, read from a file (at most 8 MiB).
pub async fn picture_file(path: &Path) -> Option<Vec<u8>> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    if !meta.is_file() || meta.len() as usize > MAX_PICTURE {
        return None;
    }
    tokio::fs::read(path).await.ok()
}

pub fn picture_response(bytes: Vec<u8>) -> Response {
    // Faza 41: an `ETag` and `?w=` copies (`images`), cached for an hour as before.
    let kind = image_type(&bytes);
    let mut response = crate::images::bytes_image(bytes, kind);
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("private, max-age=3600"));
    headers.insert(header::HeaderName::from_static("x-content-type-options"), header::HeaderValue::from_static("nosniff"));
    response
}

/// MIME type for audio and book files served as they are.
pub fn content_type(path: &Path) -> &'static str {
    match lisek_library::scanner::file_extension(path).as_str() {
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/ogg; codecs=opus",
        "m4a" | "m4b" | "alac" => "audio/mp4",
        "aac" => "audio/aac",
        "wav" => "audio/wav",
        "webm" | "weba" => "audio/webm",
        "epub" => "application/epub+zip",
        "pdf" => "application/pdf",
        "txt" => "text/plain; charset=utf-8",
        "cbz" | "zip" | "fb2.zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Whether browsers play the file as it is (Chrome, Firefox, Safari
/// recent): MP3, FLAC, Ogg Vorbis/Opus/FLAC, WAV (PCM), AAC in MP4 or ADTS.
/// Anything else (WMA, ALAC, APE, WavPack, DSF, AIFF, MKA, other codecs)
/// goes through ffmpeg.
pub fn browser_native(path: &Path, codec: Option<&str>) -> bool {
    let codec = codec.unwrap_or("");
    match lisek_library::scanner::file_extension(path).as_str() {
        "mp3" => true,
        "flac" => codec.is_empty() || codec == "flac",
        "ogg" | "oga" | "opus" => codec.is_empty() || matches!(codec, "vorbis" | "opus" | "flac"),
        "wav" => codec.is_empty() || codec.starts_with("pcm_s16") || codec == "pcm_u8" || codec.starts_with("pcm_s24") || codec == "pcm_f32le",
        "m4a" | "m4b" | "aac" => codec.is_empty() || codec == "aac" || codec == "mp3",
        _ => false,
    }
}

/// How a served file is meant to be shown (Faza 31). The reader endpoints
/// say `inline` and the "Pobierz" button `attachment`: before this the
/// reader files had no `Content-Disposition` at all and every response
/// carried `CSP: sandbox`, which Firefox answers by saving a PDF instead
/// of showing it whenever the file itself is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition<'a> {
    /// Nothing said (audio streams).
    Unset,
    /// Shown in the browser / the reader, under this file name.
    Inline(&'a str),
    /// Saved as this file name.
    Attachment(&'a str),
}

/// The `Content-Security-Policy` of a file served as it is: a sandbox (no
/// scripts, no plugins, nothing loaded) for everything except a PDF shown
/// inline. Firefox's PDF viewer does not run in a sandboxed document and
/// falls back to a download, so an inline PDF only may not be framed by
/// other sites; `nosniff` and the exact type keep it from ever being HTML.
pub fn file_policy(content_type: &str, disposition: Disposition<'_>) -> &'static str {
    if content_type == "application/pdf" && matches!(disposition, Disposition::Inline(_)) {
        "frame-ancestors 'self'"
    } else {
        "sandbox; default-src 'none'"
    }
}

/// Serves a file as it is, with byte ranges (seeking).
pub async fn serve_file(path: &Path, headers: &HeaderMap, content_type: &str, disposition: Disposition<'_>) -> Response {
    let Ok(mut file) = tokio::fs::File::open(path).await else {
        return (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({ "error_code": "file_unavailable" }))).into_response();
    };
    let Ok(meta) = file.metadata().await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let length = meta.len();
    let range = match headers.get(header::RANGE) {
        Some(value) => match value.to_str().ok().and_then(|value| lisek_playback::parse_range(value, length)) {
            Some(range) => Some(range),
            None => return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{length}"))]).into_response(),
        },
        None => None,
    };
    let (start, count) = range.map(|r| (r.start, r.end - r.start + 1)).unwrap_or((0, length));
    if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let mut builder = Response::builder()
        .status(if range.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, count.to_string())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, max-age=600")
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", file_policy(content_type, disposition));
    if let Some(range) = range {
        builder = builder.header(header::CONTENT_RANGE, format!("bytes {}-{}/{length}", range.start, range.end));
    }
    match disposition {
        Disposition::Unset => {}
        Disposition::Inline(name) => builder = builder.header(header::CONTENT_DISPOSITION, inline(name)),
        Disposition::Attachment(name) => builder = builder.header(header::CONTENT_DISPOSITION, attachment(name)),
    }
    builder.body(Body::from_stream(ReaderStream::new(file.take(count)))).expect("static response headers")
}

/// `attachment; filename*=UTF-8''...` with the name percent-encoded.
pub fn attachment(name: &str) -> String {
    disposition_value("attachment", name)
}

/// `inline; filename*=UTF-8''...`: shown, not saved (Faza 31).
pub fn inline(name: &str) -> String {
    disposition_value("inline", name)
}

fn disposition_value(kind: &str, name: &str) -> String {
    let ascii: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || ".-_ ".contains(c) { c } else { '_' }).collect();
    let encoded: String = name
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// Plays a file a browser cannot decode: ffmpeg converts it to MP3
/// (256 kb/s, every browser plays it) from `start` seconds, streamed as
/// it is produced. The player seeks by asking again with another start.
pub fn transcode(path: &Path, start: f64, settings: &PlaybackSettings) -> Response {
    let mut cmd = command("ffmpeg", settings);
    cmd.args(["-nostdin", "-v", "error"]);
    if start > 0.0 {
        cmd.args(["-ss", &format!("{start:.3}")]);
    }
    cmd.args(lisek_playback::transcode::LIBRARY_INPUT)
        .arg("-i")
        .arg(path)
        .args(["-vn", "-map", "0:a:0", "-c:a", "libmp3lame", "-b:a", "256k", "-f", "mp3", "pipe:1"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        return (StatusCode::SERVICE_UNAVAILABLE, axum::Json(serde_json::json!({ "error_code": "transcode_unavailable" }))).into_response();
    };
    let Some(stdout) = child.stdout.take() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    // ffmpeg ends on its own once the listener goes away (broken pipe);
    // the task reaps it.
    tokio::spawn(async move {
        let _ = tokio::time::timeout(Duration::from_secs(6 * 3600), child.wait()).await;
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "audio/mpeg")
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .body(Body::from_stream(ReaderStream::new(stdout)))
        .expect("static response headers")
}

/// File size and modification time (seconds) for skipping unchanged files.
pub fn stamp(file: &lisek_library::scanner::ScannedFile) -> (Option<i64>, Option<i64>) {
    let size = file.size_bytes.and_then(|s| i64::try_from(s).ok());
    let mtime = file.modified.and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).and_then(|d| i64::try_from(d.as_secs()).ok());
    (size, mtime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffprobe_json_gives_tags_stream_facts_and_chapters() {
        let json = serde_json::json!({
            "streams": [
                { "codec_type": "audio", "codec_name": "opus", "sample_rate": "48000", "channels": 2, "tags": { "TITLE": "Strumień", "ARTIST": "Kult" } },
                { "codec_type": "video", "codec_name": "mjpeg", "disposition": { "attached_pic": 1 } }
            ],
            "format": { "duration": "181.5", "bit_rate": "128000", "tags": { "ALBUM": "Tata Kazika", "track": "3/12", "TITLE": "Format" } },
            "chapters": [ { "start_time": "0.000", "tags": { "title": "Wstęp" } }, { "start_time": "60.5", "tags": {} } ]
        });
        let meta = parse_probe(&json);
        assert_eq!(meta.codec.as_deref(), Some("opus"));
        assert_eq!((meta.sample_rate, meta.channels, meta.bitrate_kbps), (Some(48000), Some(2), Some(128)));
        assert_eq!(meta.duration, Some(181.5));
        assert!(meta.has_picture);
        assert_eq!(meta.tag(&["title"]), Some("Format"), "format tags win");
        assert_eq!(meta.tag(&["album_artist", "artist"]), Some("Kult"));
        assert_eq!(meta.tag(&["track"]).and_then(leading_number), Some(3));
        assert_eq!(meta.chapters, vec![(0.0, "Wstęp".to_string()), (60.5, String::new())]);
    }

    /// A real file made by ffmpeg (skipped when ffmpeg is not installed):
    /// ID3 tags, Vorbis comments and MP4 atoms read back through ffprobe.
    #[tokio::test]
    async fn tags_of_generated_files() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let settings = PlaybackSettings::default();
        for (name, codec) in [("a.mp3", "libmp3lame"), ("a.ogg", "libvorbis"), ("a.m4a", "aac"), ("a.flac", "flac")] {
            let path = dir.path().join(name);
            let ok = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=1", "-c:a", codec])
                .args(["-metadata", "title=Żółta łódź", "-metadata", "artist=Kult", "-metadata", "album=Spokojnie", "-metadata", "track=2/9", "-metadata", "date=1988"])
                .arg(&path)
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                continue; // an encoder missing from this ffmpeg build
            }
            let meta = probe(&path, &settings).await.unwrap();
            assert_eq!(meta.tag(&["title"]), Some("Żółta łódź"), "{name}");
            assert_eq!(meta.tag(&["artist"]), Some("Kult"), "{name}");
            assert_eq!(meta.tag(&["album"]), Some("Spokojnie"), "{name}");
            assert_eq!(meta.tag(&["track", "tracknumber"]).and_then(leading_number), Some(2), "{name}");
            assert_eq!(meta.tag(&["date", "year"]).and_then(year_of), Some(1988), "{name}");
            assert!(meta.duration.is_some_and(|d| (0.9..1.2).contains(&d)), "{name}");
        }
    }

    #[test]
    fn numbers_years_and_native_formats() {
        assert_eq!(leading_number("03/12"), Some(3));
        assert_eq!(leading_number("x"), None);
        assert_eq!(year_of("2019-05-01"), Some(2019));
        assert_eq!(year_of("19"), None);
        assert!(browser_native(Path::new("a.mp3"), Some("mp3")));
        assert!(browser_native(Path::new("a.m4a"), Some("aac")));
        assert!(!browser_native(Path::new("a.m4a"), Some("alac")));
        assert!(!browser_native(Path::new("a.wma"), Some("wmav2")));
        assert!(!browser_native(Path::new("a.ape"), None));
        assert_eq!(image_type(&[0x89, b'P', b'N', b'G', 0]), "image/png");
        assert_eq!(attachment("Żółw.epub"), "attachment; filename=\"___w.epub\"; filename*=UTF-8''%C5%BB%C3%B3%C5%82w.epub");
        assert_eq!(inline("Lalka.pdf"), "inline; filename=\"Lalka.pdf\"; filename*=UTF-8''Lalka.pdf");
    }

    #[test]
    fn only_an_inline_pdf_leaves_the_sandbox() {
        assert_eq!(file_policy("application/pdf", Disposition::Inline("a.pdf")), "frame-ancestors 'self'");
        assert!(file_policy("application/pdf", Disposition::Attachment("a.pdf")).starts_with("sandbox"));
        assert!(file_policy("application/epub+zip", Disposition::Inline("a.epub")).starts_with("sandbox"));
        assert!(file_policy("audio/mpeg", Disposition::Unset).starts_with("sandbox"));
    }

    #[tokio::test]
    async fn served_files_say_inline_or_attachment() {
        let dir = std::env::temp_dir().join(format!("lisek-disp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Lalka.pdf");
        std::fs::write(&path, b"%PDF-1.4\n%%EOF\n").unwrap();
        let shown = serve_file(&path, &HeaderMap::new(), "application/pdf", Disposition::Inline("Lalka.pdf")).await;
        assert_eq!(shown.status(), StatusCode::OK);
        assert_eq!(shown.headers()[header::CONTENT_TYPE], "application/pdf");
        assert!(shown.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("inline;"));
        assert_eq!(shown.headers()["x-content-type-options"], "nosniff");
        let saved = serve_file(&path, &HeaderMap::new(), "application/octet-stream", Disposition::Attachment("Lalka.pdf")).await;
        assert!(saved.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment;"));
        assert!(saved.headers()["content-security-policy"].to_str().unwrap().starts_with("sandbox"));
        let audio = serve_file(&path, &HeaderMap::new(), "audio/mpeg", Disposition::Unset).await;
        assert!(!audio.headers().contains_key(header::CONTENT_DISPOSITION));
        std::fs::remove_dir_all(&dir).ok();
    }
}
