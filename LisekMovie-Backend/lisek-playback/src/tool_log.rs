//! What FFmpeg and FFprobe write to stderr, in the server log (Faza 17), so
//! the admin log viewer shows them as their own sources (targets `ffmpeg`
//! and `ffprobe`).
//!
//! Faza 51: one run of a tool is one entry, not one per line. A decoder
//! notes hundreds of oddities in files that play perfectly well ("PPS changed
//! between slices"); a run that cannot open its encoder says so in ten lines.
//! So:
//!
//! - every line is there at DEBUG;
//! - decoder notes ([`NOISE`], more in `LISEK_FFMPEG_NOISE`) are counted and
//!   told once per run and file, and the caller keeps the count;
//! - a run that failed is one ERROR with the task, the file, the exit code
//!   and the last lines;
//! - a run that worked but had something to say is one WARN.
//!
//! What counts is how the run ended. The words in a line ("error",
//! "invalid") say nothing about it.

use std::collections::{BTreeMap, VecDeque};
use std::sync::LazyLock;

/// Which tool wrote the lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Ffmpeg,
    Ffprobe,
}

impl Tool {
    pub fn of(program: &str) -> Self {
        if program.contains("ffprobe") { Tool::Ffprobe } else { Tool::Ffmpeg }
    }
}

/// How many of a run's last lines its entry carries.
const KEPT_LINES: usize = 8;
/// More lines than this from one run are not repeated at DEBUG.
pub const MAX_LINES: usize = 200;

/// Remarks of decoders and demuxers about a file they go on reading.
pub const NOISE: &[&str] = &[
    "PPS changed between slices",
    "Duplicate POC in a sequence",
    "illegal short term buffer state detected",
    "co located POCs unavailable",
    "mmco: unref",
    "mmco:",
    "Invalid NAL unit size",
    "missing picture in access unit",
    "number of reference frames",
    "reference picture missing during reorder",
    "Missing reference picture",
    "Could not find ref with POC",
    "First slice in a frame missing",
    "The cu_qp_delta",
    "error while decoding MB",
    "concealing",
    "left block unavailable",
    "top block unavailable",
    "ac-tex damaged",
    "Warning MVs not available",
    "Skipping invalid undecodable NALU",
    "Late SEI is not implemented",
    "sps_id",
    "non-existing PPS",
    "no frame!",
    "decode_slice_header error",
    "Non-monotonic DTS",
    "non monotonically increasing dts",
    "Application provided invalid",
    "Invalid timestamps",
    "Packet corrupt",
    "timestamp discontinuity",
    "deprecated pixel format used",
    "invalid new backstep",
    "Header missing",
    "exponent out of range",
    "incomplete frame",
    "channel element",
    "Error parsing ADTS",
    "SEI type",
    "Unknown profile bitstream",
    "Dolby Vision",
    "VPS 0 does not exist",
];

/// `LISEK_FFMPEG_NOISE`: more of them, separated by `|`.
static MORE_NOISE: LazyLock<Vec<String>> = LazyLock::new(|| patterns(std::env::var("LISEK_FFMPEG_NOISE").ok().as_deref()));

fn patterns(value: Option<&str>) -> Vec<String> {
    value.into_iter().flat_map(|v| v.split('|')).map(|p| p.trim().to_lowercase()).filter(|p| p.len() >= 3).take(100).collect()
}

/// The remark a line is, if it is one.
fn noise(line: &str) -> Option<&'static str> {
    static LOWER: LazyLock<Vec<(String, &'static str)>> = LazyLock::new(|| NOISE.iter().map(|n| (n.to_lowercase(), *n)).collect());
    let line = line.to_lowercase();
    if let Some((_, name)) = LOWER.iter().find(|(n, _)| line.contains(n.as_str())) {
        return Some(name);
    }
    MORE_NOISE.iter().any(|n| line.contains(n.as_str())).then_some("LISEK_FFMPEG_NOISE")
}

/// Faza 42: lines that describe a normal situation, not a problem. A text
/// subtitle track gets its own WebVTT output in every HLS run (image
/// subtitles are never converted to text: `subtitles::kind_of_codec`); a run
/// with no cue in its stretch of the film (a quiet scene, the end titles, a
/// run replaced by a seek after a few seconds) ends with FFmpeg's "Output
/// file is empty" for that output, and the player simply gets no cues.
fn is_routine(line: &str) -> bool {
    line.contains("/webvtt @") && line.contains("Output file is empty")
}

/// "Last message repeated 12 times": how many.
fn repeated(line: &str) -> Option<u64> {
    line.trim().strip_prefix("Last message repeated ")?.split(' ').next()?.parse().ok()
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// It did what it was asked to.
    Done,
    /// It did not; the exit code, if it had one (none: killed, timed out).
    Failed(Option<i32>),
    /// It did not, and the caller tries another way or tells it itself.
    Expected,
}

/// What a run came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Remarks of the decoder about the file.
    pub warnings: u32,
    /// The last lines that are not such remarks, joined.
    pub tail: String,
}

/// Takes the lines of one run and tells them once.
pub struct Run {
    tool: Tool,
    /// What it was for ("trickplay", "chapter thumbnail", "playback" ...).
    task: String,
    file: String,
    noise: u64,
    kinds: BTreeMap<&'static str, u64>,
    lines: VecDeque<String>,
    other: u64,
    seen: usize,
    after_noise: Option<&'static str>,
}

impl Run {
    pub fn new(tool: Tool, task: &str, file: &str) -> Run {
        Run { tool, task: task.to_owned(), file: file.to_owned(), noise: 0, kinds: BTreeMap::new(), lines: VecDeque::new(), other: 0, seen: 0, after_noise: None }
    }

    pub fn line(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        self.seen += 1;
        if self.seen <= MAX_LINES {
            match self.tool {
                Tool::Ffmpeg => tracing::debug!(target: "ffmpeg", context = %self.file, task = %self.task, "[FFMPEG] {line}"),
                Tool::Ffprobe => tracing::debug!(target: "ffprobe", context = %self.file, task = %self.task, "[FFPROBE] {line}"),
            }
        }
        if is_routine(line) {
            return;
        }
        if let Some(times) = repeated(line) {
            match self.after_noise {
                Some(kind) => self.count(kind, times),
                None => self.other += times,
            }
            return;
        }
        self.after_noise = noise(line);
        if let Some(kind) = self.after_noise {
            self.count(kind, 1);
            return;
        }
        self.other += 1;
        if self.lines.len() == KEPT_LINES {
            self.lines.pop_front();
        }
        // A line can be as long as the command it quotes.
        self.lines.push_back(line.chars().take(400).collect());
    }

    fn count(&mut self, kind: &'static str, times: u64) {
        self.noise += times;
        *self.kinds.entry(kind).or_default() += times;
    }

    /// Tells how it went, in one entry (or none, when there is nothing to
    /// tell), and hands the numbers back.
    pub fn finish(self, end: End) -> Summary {
        let tail = self.lines.iter().map(String::as_str).collect::<Vec<_>>().join(" | ");
        let warnings = u32::try_from(self.noise).unwrap_or(u32::MAX);
        let (task, file) = (self.task.as_str(), self.file.as_str());
        let kinds = self.kinds.iter().map(|(k, n)| format!("{k}: {n}")).collect::<Vec<_>>().join(", ");
        macro_rules! tell {
            ($level:ident, $target:literal, $prefix:literal) => {
                match end {
                    End::Failed(code) => tracing::error!(target: $target, context = file, task, code, stderr = %tail, warnings, concat!($prefix, " {} failed: {}"), task, if tail.is_empty() { "no message" } else { tail.as_str() }),
                    End::Done if self.other > 0 => tracing::warn!(target: $target, context = file, task, lines = self.other, warnings, concat!($prefix, " {}: {}"), task, tail),
                    _ => {}
                }
            };
        }
        match self.tool {
            Tool::Ffmpeg => tell!(warn, "ffmpeg", "[FFMPEG]"),
            Tool::Ffprobe => tell!(warn, "ffprobe", "[FFPROBE]"),
        }
        if warnings > 0 && end != End::Expected {
            match self.tool {
                Tool::Ffmpeg => tracing::info!(target: "ffmpeg", context = file, task, warnings, %kinds, "[FFMPEG] {task}: {warnings} decoder warnings in one file"),
                Tool::Ffprobe => tracing::info!(target: "ffprobe", context = file, task, warnings, %kinds, "[FFPROBE] {task}: {warnings} decoder warnings in one file"),
            }
        }
        Summary { warnings, tail }
    }
}

/// A finished run's whole stderr.
pub fn finished(tool: Tool, task: &str, file: &str, stderr: &[u8], end: End) -> Summary {
    let mut run = Run::new(tool, task, file);
    for line in String::from_utf8_lossy(stderr).lines() {
        run.line(line);
    }
    run.finish(end)
}

/// How a process ended, as [`finished`] takes it.
pub fn end_of(status: std::process::ExitStatus) -> End {
    if status.success() { End::Done } else { End::Failed(status.code()) }
}

/// Diagnostics (hardware tests) expect failures: their stderr is DEBUG.
pub fn debug(tool: Tool, context: &str, bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()).take(20) {
        match tool {
            Tool::Ffmpeg => tracing::debug!(target: "ffmpeg", context, "[FFMPEG] {l}"),
            Tool::Ffprobe => tracing::debug!(target: "ffprobe", context, "[FFPROBE] {l}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tracing::field::{Field, Visit};

    /// Counts events by level and keeps their messages.
    #[derive(Clone, Default)]
    struct Seen(Arc<Mutex<Vec<(tracing::Level, String)>>>);

    impl tracing::Subscriber for Seen {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Text(String);
            impl Visit for Text {
                fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
                    if field.name() == "message" {
                        self.0 = format!("{value:?}");
                    }
                }
            }
            let mut text = Text(String::new());
            event.record(&mut text);
            self.0.lock().unwrap().push((*event.metadata().level(), text.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    fn told(stderr: &str, end: End) -> (Vec<(tracing::Level, String)>, Summary) {
        let seen = Seen::default();
        let summary = tracing::subscriber::with_default(seen.clone(), || finished(Tool::Ffmpeg, "trickplay", "/m/a.mkv", stderr.as_bytes(), end));
        let mut events = seen.0.lock().unwrap().clone();
        events.retain(|(level, _)| *level != tracing::Level::DEBUG);
        (events, summary)
    }

    #[test]
    fn an_empty_subtitle_output_is_routine() {
        assert!(is_routine("[out#1/webvtt @ 0x556d1835ddc0] Output file is empty, nothing was encoded(check -ss / -t / -frames parameters if used)"));
        assert!(!is_routine("[out#0/mp4 @ 0x1] Output file is empty, nothing was encoded"), "an empty video output is a real problem");
        assert!(!is_routine("[webvtt @ 0x1] Invalid data"));
        assert!(told("[out#1/webvtt @ 0x5] Output file is empty, nothing was encoded", End::Done).0.is_empty());
    }

    #[test]
    fn a_thousand_decoder_warnings_are_one_line() {
        let mut stderr = "[hevc @ 0x1] PPS changed between slices.\n".repeat(50);
        stderr.push_str("[hevc @ 0x1] Duplicate POC in a sequence: 4.\n    Last message repeated 949 times\n[h264 @ 0x2] illegal short term buffer state detected\n");
        let (events, summary) = told(&stderr, End::Done);
        assert_eq!(summary, Summary { warnings: 1001, tail: String::new() });
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, tracing::Level::INFO);
        assert!(events[0].1.contains("1001 decoder warnings"), "{}", events[0].1);
    }

    #[test]
    fn a_failed_run_is_one_error_with_its_last_lines() {
        // What FFmpeg 7.1 says when no frame is where it was sent to look.
        let stderr = "[mjpeg @ 0x7f] Non full-range YUV is non-standard, set strict_std_compliance to at most unofficial to use it.\n\
            [mjpeg @ 0x55] ff_frame_thread_encoder_init failed\n\
            [vost#0:0/mjpeg @ 0x55] Error while opening encoder - maybe incorrect parameters such as bit_rate, rate, width or height.\n\
            [vf#0:0 @ 0x55] Task finished with error code: -22 (Invalid argument)\n\
            [out#0/image2 @ 0x55] Nothing was written into output file, because at least one of its streams received no packets.\n";
        let (events, summary) = told(stderr, End::Failed(Some(234)));
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].0, tracing::Level::ERROR);
        assert!(events[0].1.contains("trickplay failed") && events[0].1.contains("received no packets"));
        assert!(summary.tail.contains("Invalid argument"));
        assert!(told(stderr, End::Expected).0.is_empty(), "the caller tries again and tells it itself");
    }

    #[test]
    fn the_word_error_does_not_make_an_error() {
        let (events, _) = told("[matroska @ 0x1] Error in something unusual, invalid value\n", End::Done);
        assert_eq!(events.iter().map(|e| e.0).collect::<Vec<_>>(), [tracing::Level::WARN]);
        // And a failure without any such word is one all the same.
        assert_eq!(told("killed\n", End::Failed(None)).0[0].0, tracing::Level::ERROR);
        assert_eq!(told("", End::Failed(Some(1))).0.len(), 1);
        assert!(told("", End::Done).0.is_empty());
    }

    #[test]
    fn the_list_can_be_extended() {
        assert_eq!(patterns(Some("Strange Thing | x | another one")), ["strange thing", "another one"]);
        assert!(patterns(None).is_empty());
        assert_eq!(Tool::of("/usr/bin/ffprobe"), Tool::Ffprobe);
        assert_eq!(Tool::of("ffmpeg"), Tool::Ffmpeg);
    }
}
