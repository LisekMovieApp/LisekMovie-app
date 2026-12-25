//! Text that leaves the server: titles and descriptions come from file
//! names, metadata providers and people, so nothing in them is trusted.

/// One line: control characters, line breaks and invisible direction marks
/// become spaces, runs of spaces one space.
pub fn line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() || invisible(c) {
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    out
}

/// Several lines: like [`line`] within each of them, at most one empty line
/// in a row, none at the ends.
pub fn block(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for l in text.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(line) {
        if l.is_empty() && out.last().is_none_or(String::is_empty) {
            continue;
        }
        out.push(l);
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out.join("\n")
}

/// Direction overrides, zero-width marks and other characters that change
/// how text around them reads.
fn invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}' | '\u{061C}' | '\u{180E}' | '\u{E0000}'..='\u{E007F}')
}

/// At most `max` characters, the cut marked with "…".
pub fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    while out.ends_with(' ') {
        out.pop();
    }
    out.push('…');
    out
}

/// What people type into a problem report, without file paths, addresses and
/// e-mail addresses.
pub fn scrub(text: &str, keep_paths: bool) -> String {
    block(text)
        .split('\n')
        .map(|l| l.split(' ').map(|word| scrub_word(word, keep_paths)).collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn scrub_word(word: &str, keep_paths: bool) -> String {
    let core = word.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '.' | ':' | '!' | '?'));
    if core.is_empty() {
        return word.to_owned();
    }
    let email = core.split_once('@').is_some_and(|(user, host)| !user.is_empty() && host.contains('.'));
    let host = core.rsplit_once(':').filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit())).map_or(core, |(h, _)| h);
    let address = host.parse::<std::net::Ipv4Addr>().is_ok() || (core.contains("::") || core.matches(':').count() >= 4) && core.parse::<std::net::Ipv6Addr>().is_ok();
    let path = !keep_paths && looks_like_path(core);
    if email || address || path { word.replace(core, "[…]") } else { word.to_owned() }
}

/// `/mnt/films`, `C:\films`, `\\nas\films`, `films/a/b.mkv`; not `and/or`
/// and not a web address.
pub fn looks_like_path(text: &str) -> bool {
    if text.contains("://") {
        return false;
    }
    let bytes = text.as_bytes();
    let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/');
    let slashes = text.chars().filter(|c| matches!(c, '/' | '\\')).count();
    drive || text.starts_with("\\\\") || (text.starts_with('/') && text.len() > 1) || slashes >= 2
}

/// One episode or a file with several (`E04-E05`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Episode {
    pub season: i32,
    pub number: i32,
    pub end: Option<i32>,
}

/// "S02E04-E06, E08", seasons apart: "S01E01-E10; S02E01".
pub fn episode_ranges(episodes: &[Episode]) -> String {
    let mut sorted = episodes.to_vec();
    sorted.sort();
    let mut out = String::new();
    let mut season = None;
    let mut ranges: Vec<(i32, i32)> = Vec::new();
    let flush = |out: &mut String, season: Option<i32>, ranges: &mut Vec<(i32, i32)>| {
        let Some(s) = season else { return };
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(&format!("S{s:02}"));
        for (i, (from, to)) in ranges.drain(..).enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&if from == to { format!("E{from:02}") } else { format!("E{from:02}-E{to:02}") });
        }
    };
    for e in sorted {
        if season != Some(e.season) {
            flush(&mut out, season, &mut ranges);
            season = Some(e.season);
        }
        let to = e.end.unwrap_or(e.number).max(e.number);
        match ranges.last_mut() {
            Some(last) if e.number <= last.1 + 1 => last.1 = last.1.max(to),
            _ => ranges.push((e.number, to)),
        }
    }
    flush(&mut out, season, &mut ranges);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_blocks_lose_what_breaks_a_message() {
        assert_eq!(line(" Lis\r\n i\tPies\u{0007} \u{202E}gnp.exe "), "Lis i Pies gnp.exe");
        assert_eq!(line("@\u{200B}everyone"), "@ everyone");
        assert_eq!(block("a\n\n\n\nb\r\n \n"), "a\n\nb");
        assert_eq!(clip("żółta łódź", 6), "żółta…");
        assert_eq!(clip("krótki", 6), "krótki");
        assert_eq!(clip("🦊🦊🦊", 2), "🦊…");
    }

    #[test]
    fn reports_lose_paths_and_addresses() {
        let text = "Nie działa /mnt/4TB/Shows/Ranczo/e1.mkv (C:\\Filmy\\a.mkv), pisz: jan@example.com, 192.168.1.20:8989 i/lub fe80::1 https://example.com/a/b";
        let out = scrub(text, false);
        for gone in ["mnt", "Filmy", "jan@", "192.168", "fe80"] {
            assert!(!out.contains(gone), "{out}");
        }
        assert!(out.contains("i/lub") && out.contains("https://example.com/a/b"), "{out}");
        assert!(scrub(text, true).contains("/mnt/4TB/Shows"), "allowed by the key");
        assert!(!scrub(text, true).contains("jan@"));
        assert!(looks_like_path("Seriale/Ranczo/e1.mkv") && !looks_like_path("AC/DC") && !looks_like_path("Lis: Powrót"));
    }

    #[test]
    fn episodes_as_ranges() {
        let e = |season, number| Episode { season, number, end: None };
        assert_eq!(episode_ranges(&[e(2, 6), e(2, 4), e(2, 5)]), "S02E04-E06");
        assert_eq!(episode_ranges(&[e(2, 4), e(2, 5), e(2, 8)]), "S02E04-E05, E08");
        assert_eq!(episode_ranges(&[e(2, 1), e(1, 10), e(1, 9)]), "S01E09-E10; S02E01");
        assert_eq!(episode_ranges(&[Episode { season: 1, number: 1, end: Some(2) }, e(1, 3)]), "S01E01-E03");
        assert_eq!(episode_ranges(&[e(0, 1)]), "S00E01");
        assert_eq!(episode_ranges(&[]), "");
    }
}
