//! Chapter (scene) thumbnails: one JPEG per chapter, cut from the file on
//! first request and cached by the caller.
//!
//! The frame is taken a few seconds into the chapter (its first frames are
//! often a fade from black), sought before decoding (`-ss` ahead of `-i`,
//! keyframe-fast), scaled down first and tone mapped in software for HDR,
//! like trickplay sheets.
//!
//! Faza 51: a chapter can start where there is no picture any more (sound
//! runs longer than video, a last chapter at the very end, a damaged
//! stretch). FFmpeg then has nothing to encode and says so as a broken
//! encoder: "ff_frame_thread_encoder_init failed", "-22 (Invalid argument)".
//! So other moments near it are tried, and only when none has a picture is
//! that one failure, told once.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use lisek_core::playback_settings::PlaybackSettings;
use tokio::io::AsyncReadExt;

use crate::transcode::{FfmpegTools, command};
use crate::trickplay::{TrickplayError, tone_map_filters};

/// Thumbnail width in pixels (height keeps the aspect ratio): sharp on a
/// 240 px card at 2x density.
pub const THUMBNAIL_WIDTH: u32 = 480;
/// How far into a chapter the frame is taken, at most.
const OFFSET_SECONDS: f64 = 5.0;
/// A single sought frame takes well under a second; anything longer hangs.
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// The moment shown for a chapter: a few seconds in, but never past its
/// first third (short chapters) nor its end.
pub fn thumbnail_time(start: f64, end: Option<f64>) -> f64 {
    let start = start.max(0.0);
    let offset = match end {
        Some(end) if end > start => OFFSET_SECONDS.min((end - start) / 3.0),
        Some(_) => 0.0,
        None => OFFSET_SECONDS,
    };
    start + offset
}

/// Where a picture may be found for a chapter shown at `at`: there, at the
/// chapter's own start, a little before and after, well before. `length`: of
/// the video, when known; nothing is looked for past it.
pub fn moments(at: f64, start: f64, length: Option<f64>) -> Vec<f64> {
    let last = length.filter(|l| *l > 0.0).map(|l| (l - 0.5).max(0.0));
    let mut out: Vec<f64> = Vec::new();
    for moment in [at, start, at - 5.0, at + 15.0, at - 60.0, 0.0] {
        let moment = moment.max(0.0).min(last.unwrap_or(f64::MAX));
        if out.iter().all(|known| (known - moment).abs() >= 0.4) {
            out.push(moment);
        }
    }
    out.truncate(5);
    out
}

/// `-vf`: scale to the picture's real shape (a DVD's pixels are not
/// square), tone map HDR, and the full-range 4:2:0 a JPEG is made of
/// whatever the source is (10 bits, 4:4:4, odd sizes).
pub fn filter(hdr_transfer: Option<&str>, tools: &FfmpegTools) -> String {
    let mut filters = vec![
        format!("scale={THUMBNAIL_WIDTH}:trunc({THUMBNAIL_WIDTH}/dar/2+0.5)*2:flags=bicubic"),
        "setsar=1".to_owned(),
    ];
    filters.extend(tone_map_filters(hdr_transfer, tools));
    filters.push("format=yuvj420p".to_owned());
    filters.join(",")
}

/// FFmpeg arguments writing one picture of stream `video_index` at `at`: a
/// JPEG, or whatever `output` ends in.
pub fn ffmpeg_args(
    input: &Path,
    video_index: i32,
    at: f64,
    filter: &str,
    output: &Path,
) -> Vec<String> {
    [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-threads",
        "2",
        "-ss",
        &format!("{at:.3}"),
        crate::transcode::LIBRARY_INPUT[0],
        crate::transcode::LIBRARY_INPUT[1],
        "-i",
        &input.to_string_lossy(),
        "-map",
        &format!("0:{video_index}"),
        "-an",
        "-sn",
        "-dn",
        "-frames:v",
        "1",
        "-vf",
        filter,
        // One picture gains nothing from encoder threads.
        "-threads",
        "1",
        "-q:v",
        "4",
        "-f",
        "image2",
        "-update",
        "1",
        "-y",
        &output.to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// What making a thumbnail came to.
#[derive(Debug)]
pub struct Made {
    pub result: Result<(), TrickplayError>,
    /// The decoder's remarks about the file on the way.
    pub warnings: u32,
}

/// Which picture to make.
#[derive(Debug, Clone, Copy)]
pub struct Shot<'a> {
    pub input: &'a Path,
    pub video_index: i32,
    /// The moments to try, in order ([`moments`]).
    pub at: &'a [f64],
    pub hdr_transfer: Option<&'a str>,
}

/// Writes the thumbnail to `output` (through a temporary file next to it of
/// its own, so a half-written image is never served and two requests for one
/// picture do not take it from each other).
pub async fn generate(settings: &PlaybackSettings, tools: &FfmpegTools, shot: Shot<'_>, output: &Path) -> Made {
    let mut warnings = 0;
    let mut last = TrickplayError::NoOutput;
    let filter = filter(shot.hdr_transfer, tools);
    let context = shot.input.display().to_string();
    let started = std::time::Instant::now();
    for at in shot.at {
        if started.elapsed() > TIME_LIMIT {
            break;
        }
        let run = one(settings, shot, *at, &filter, output).await;
        match run {
            Ok((bytes, end)) => {
                let said = crate::tool_log::finished(crate::tool_log::Tool::Ffmpeg, "chapter thumbnail", &context, &bytes, crate::tool_log::End::Expected);
                warnings += said.warnings;
                match end {
                    Ok(()) => return Made { result: Ok(()), warnings },
                    // No picture there: the next moment may have one.
                    Err(_) if no_frame(&bytes) => last = TrickplayError::NoOutput,
                    Err(TrickplayError::Failed(_)) => last = TrickplayError::Failed(said.tail),
                    Err(err @ TrickplayError::NoOutput) => last = err,
                    // Not something another moment changes.
                    Err(err) => return Made { result: Err(err), warnings },
                }
            }
            Err(err) => return Made { result: Err(err), warnings },
        }
    }
    Made { result: Err(last), warnings }
}

/// FFmpeg found no frame to encode: 6 and older say nothing, 7 blames the
/// encoder first and explains at the end.
fn no_frame(stderr: &[u8]) -> bool {
    let text = String::from_utf8_lossy(stderr);
    text.trim().is_empty() || text.contains("received no packets") || text.contains("Output file is empty")
}

type Run = (Vec<u8>, Result<(), TrickplayError>);

/// One run for one moment: what FFmpeg said, and whether there is a file.
async fn one(settings: &PlaybackSettings, shot: Shot<'_>, at: f64, filter: &str, output: &Path) -> Result<Run, TrickplayError> {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = output.parent().ok_or_else(|| TrickplayError::Io("no output folder".into()))?;
    // Again for every run: a scan's clean-up may take an empty folder away.
    tokio::fs::create_dir_all(dir).await.map_err(|e| TrickplayError::Io(format!("cannot create {}: {e}", dir.display())))?;
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp = output.with_extension(format!("{}-{run}.tmp.jpg", std::process::id()));
    let mut child = command("ffmpeg", settings)
        .args(ffmpeg_args(shot.input, shot.video_index, at, filter, &temp))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| TrickplayError::Spawn(e.to_string()))?;
    let mut stderr = child.stderr.take();
    let wait = async {
        let mut bytes = Vec::new();
        if let Some(pipe) = stderr.as_mut() {
            let _ = pipe.read_to_end(&mut bytes).await;
        }
        (child.wait().await, bytes)
    };
    let (status, bytes) = match tokio::time::timeout(TIME_LIMIT, wait).await {
        Ok(done) => done,
        Err(_) => {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(TrickplayError::Timeout);
        }
    };
    let written = tokio::fs::metadata(&temp).await.is_ok_and(|m| m.len() > 0);
    let result = match status {
        Err(e) => Err(TrickplayError::Failed(e.to_string())),
        Ok(status) if !status.success() => Err(TrickplayError::Failed(String::new())),
        Ok(_) if !written => Err(TrickplayError::NoOutput),
        Ok(_) => tokio::fs::rename(&temp, output).await.map_err(|e| TrickplayError::Io(format!("cannot store {}: {e}", output.display()))),
    };
    if result.is_err() {
        let _ = tokio::fs::remove_file(&temp).await;
    }
    Ok((bytes, result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_is_taken_a_little_into_the_chapter() {
        assert_eq!(thumbnail_time(0.0, Some(300.0)), 5.0);
        assert_eq!(thumbnail_time(100.0, Some(106.0)), 102.0);
        assert_eq!(thumbnail_time(100.0, Some(100.0)), 100.0);
        assert_eq!(thumbnail_time(100.0, None), 105.0);
        assert_eq!(thumbnail_time(-3.0, None), 5.0);
    }

    #[test]
    fn the_command_seeks_before_decoding_one_frame_of_the_right_stream() {
        let tools = FfmpegTools::default();
        let args = ffmpeg_args(
            Path::new("/m/a.mkv"),
            1,
            65.5,
            &filter(None, &tools),
            Path::new("/c/1.jpg"),
        );
        let ss = args.iter().position(|a| a == "-ss").unwrap();
        let input = args.iter().position(|a| a == "-i").unwrap();
        assert!(ss < input, "input seeking is keyframe-fast");
        assert_eq!(args[ss + 1], "65.500");
        assert!(args.windows(2).any(|w| w == ["-map", "0:1"]));
        assert!(args.windows(2).any(|w| w == ["-frames:v", "1"]));
        assert!(args.windows(2).any(|w| w == ["-update", "1"]));
        assert_eq!(filter(None, &tools), "scale=480:trunc(480/dar/2+0.5)*2:flags=bicubic,setsar=1,format=yuvj420p");
        let mut capable = FfmpegTools::default();
        capable.filters.insert("zscale".into());
        capable.filters.insert("tonemap".into());
        assert!(filter(Some("smpte2084"), &capable).contains("tonemap=tonemap=hable"));
        assert!(!filter(Some("bt709"), &capable).contains("tonemap"));
    }

    #[test]
    fn other_moments_are_tried_where_a_chapter_has_no_picture() {
        assert_eq!(moments(105.0, 100.0, Some(3600.0)), [105.0, 100.0, 120.0, 45.0, 0.0]);
        // A chapter at the very end, or past it.
        assert_eq!(moments(3605.0, 3600.0, Some(3600.0)), [3599.5, 3545.0, 0.0]);
        assert_eq!(moments(0.0, 0.0, Some(0.3)), [0.0]);
        assert_eq!(moments(5.0, 0.0, None), [5.0, 0.0, 20.0]);
    }

    fn ffmpeg(args: &[&str], output: &Path) -> bool {
        std::process::Command::new("ffmpeg").args(["-v", "error", "-y"]).args(args).arg(output).status().is_ok_and(|s| s.success())
    }

    fn size(path: &Path) -> (u16, u16) {
        // The frame header (SOF0-2) of a JPEG: height, then width.
        let bytes = std::fs::read(path).unwrap();
        let at = bytes.windows(2).position(|w| w[0] == 0xff && (0xc0..=0xc2).contains(&w[1])).unwrap();
        (u16::from_be_bytes([bytes[at + 7], bytes[at + 8]]), u16::from_be_bytes([bytes[at + 5], bytes[at + 6]]))
    }

    /// Faza 51, 3b: files thumbnails failed on (real FFmpeg; skipped without
    /// one): 10-bit HEVC in HDR, an odd size in 4:4:4, an anamorphic DVD, a
    /// very short file, chapters past the last picture, sound longer than
    /// video.
    #[tokio::test]
    async fn awkward_files_get_their_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| dir.path().join(name);
        let source = |size: &str| format!("testsrc2=size={size}:rate=25");
        if !ffmpeg(&["-f", "lavfi", "-i", &source("1280x720"), "-t", "4", "-c:v", "mpeg4"], &file("plain.mkv")) {
            return;
        }
        let made: [(&str, bool, (u16, u16)); 6] = [
            ("plain.mkv", true, (480, 270)),
            (
                "hdr10.mkv",
                ffmpeg(
                    &["-f", "lavfi", "-i", &source("1920x1080"), "-t", "3", "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p10le", "-color_range", "tv", "-colorspace", "bt2020nc", "-color_primaries", "bt2020", "-color_trc", "smpte2084"],
                    &file("hdr10.mkv"),
                ),
                (480, 270),
            ),
            ("odd.mkv", ffmpeg(&["-f", "lavfi", "-i", &source("1919x803"), "-t", "3", "-c:v", "ffv1", "-pix_fmt", "yuv444p"], &file("odd.mkv")), (480, 200)),
            ("anamorphic.mkv", ffmpeg(&["-f", "lavfi", "-i", &source("720x576"), "-t", "3", "-vf", "setsar=64/45", "-c:v", "mpeg2video"], &file("anamorphic.mkv")), (480, 270)),
            ("short.mkv", ffmpeg(&["-f", "lavfi", "-i", &source("640x360"), "-t", "0.2", "-c:v", "mpeg4"], &file("short.mkv")), (480, 270)),
            (
                "sound.mkv",
                ffmpeg(&["-f", "lavfi", "-t", "3", "-i", &source("640x360"), "-f", "lavfi", "-t", "300", "-i", "anullsrc", "-c:v", "mpeg4", "-c:a", "ac3"], &file("sound.mkv")),
                (480, 270),
            ),
        ];
        let settings = PlaybackSettings::default();
        let tools = crate::transcode::tools(&settings).await;
        for (name, exists, wanted) in made {
            if !exists {
                eprintln!("{name}: this FFmpeg cannot make it");
                continue;
            }
            let input = file(name);
            let probe = crate::transcode::probe_media(&input, &settings).await.unwrap();
            let hdr = probe.primary_video().and_then(|v| v.color_transfer.clone());
            // In the file, and at a chapter mark past its last picture.
            for (n, start) in [0.0, 250.0].into_iter().enumerate() {
                let output = file(&format!("{name}.{n}.jpg"));
                let at = moments(thumbnail_time(start, None), start, None);
                let done = generate(&settings, &tools, Shot { input: &input, video_index: 0, at: &at, hdr_transfer: hdr.as_deref() }, &output).await;
                assert!(done.result.is_ok(), "{name} at {start}: {:?}", done.result);
                assert_eq!(size(&output), wanted, "{name}: the shape of the picture");
            }
        }
        // Sound only: no picture anywhere, and that is what is said.
        assert!(ffmpeg(&["-f", "lavfi", "-t", "2", "-i", "anullsrc", "-c:a", "ac3"], &file("audio.mkv")));
        let done = generate(&settings, &tools, Shot { input: &file("audio.mkv"), video_index: 0, at: &[0.0], hdr_transfer: None }, &file("x.jpg")).await;
        assert!(done.result.is_err());
        let gone = generate(&settings, &tools, Shot { input: &file("gone.mkv"), video_index: 0, at: &[0.0, 5.0], hdr_transfer: None }, &file("x.jpg")).await;
        assert!(matches!(&gone.result, Err(TrickplayError::Failed(why)) if why.contains("No such file")), "{:?}", gone.result);
        assert!(!std::fs::read_dir(dir.path()).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".tmp.")), "nothing half-made is left");
    }

    /// Two requests for one picture at once: "No such file or directory (os
    /// error 2)" was one taking the other's temporary file.
    #[tokio::test]
    async fn two_requests_for_one_picture_do_not_clash() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.mkv");
        if !ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=640x360:rate=10", "-t", "3", "-c:v", "mpeg4"], &input) {
            return;
        }
        let (settings, tools) = (PlaybackSettings::default(), FfmpegTools::default());
        let output = dir.path().join("thumbs/0.jpg");
        let shot = Shot { input: &input, video_index: 0, at: &[1.0], hdr_transfer: None };
        let runs = tokio::join!(
            generate(&settings, &tools, shot, &output),
            generate(&settings, &tools, shot, &output),
            generate(&settings, &tools, shot, &output),
            generate(&settings, &tools, shot, &output),
        );
        for made in [runs.0, runs.1, runs.2, runs.3] {
            assert!(made.result.is_ok(), "{:?}", made.result);
        }
        assert_eq!(size(&output), (480, 270));
    }

    /// ffprobe reads a Matroska file's chapters (real FFmpeg; skipped
    /// without one).
    #[tokio::test]
    async fn ffprobe_reads_chapters_from_a_real_file() {
        let Ok(output) = std::process::Command::new("ffprobe").arg("-version").output() else {
            return;
        };
        if !output.status.success() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("lisek-chapters-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let meta = dir.join("chapters.txt");
        std::fs::write(
            &meta,
            ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=4000\ntitle=Chapter 1\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=4000\nEND=10000\ntitle=Po\u{15b}cig\n",
        )
        .unwrap();
        let input = dir.join("in.mkv");
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=10", "-i"])
            .arg(&meta)
            .args(["-map_metadata", "1", "-map_chapters", "1", "-t", "10"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(made.success());
        let probe = crate::transcode::probe_media(&input, &PlaybackSettings::default())
            .await
            .unwrap();
        let summary: Vec<_> = probe
            .chapters
            .iter()
            .map(|c| (c.start_seconds.round() as i64, c.title.as_deref()))
            .collect();
        assert_eq!(summary, [(0, None), (4, Some("Po\u{15b}cig"))]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Against the real FFmpeg when there is one (skipped otherwise).
    #[tokio::test]
    async fn generates_a_jpeg_with_the_installed_ffmpeg() {
        let Ok(output) = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
        else {
            return;
        };
        if !output.status.success() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("lisek-chapter-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("in.mkv");
        let made = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:rate=10",
                "-t",
                "12",
            ])
            .arg(&input)
            .status()
            .unwrap();
        assert!(made.success());
        let out = dir.join("thumbs").join("0.jpg");
        let settings = PlaybackSettings::default();
        generate(&settings, &FfmpegTools::default(), Shot { input: &input, video_index: 0, at: &[6.0], hdr_transfer: None }, &out)
            .await
            .result
            .unwrap();
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8], "a JPEG");
        let leftovers = std::fs::read_dir(out.parent().unwrap()).unwrap().count();
        assert_eq!(leftovers, 1, "no temporary file left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
