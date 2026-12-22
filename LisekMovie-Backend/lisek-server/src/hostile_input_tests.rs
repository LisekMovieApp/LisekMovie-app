//! Faza 49 (F3-2): files and lists come from anywhere, so the parsers get
//! thousands of damaged ones here. They may refuse them; they may not panic
//! (tests are built with overflow checks, so arithmetic counts too). The
//! damage is the same in every run.

use crate::book_formats as books;
use crate::livetv_parse as live;

/// xorshift64*: small, and the same everywhere.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    /// One to eight changes: a byte, a big number, a cut, a repeat.
    fn damage(&mut self, seed: &[u8]) -> Vec<u8> {
        let mut out = seed.to_vec();
        for _ in 0..=self.below(8) {
            if out.is_empty() {
                break;
            }
            let at = self.below(out.len());
            match self.below(6) {
                0 => out[at] = self.next() as u8,
                1 => out[at] ^= 1 << self.below(8),
                2 => {
                    for b in out.iter_mut().skip(at).take(4) {
                        *b = 0xFF;
                    }
                }
                3 => out.truncate(at),
                4 => {
                    let piece = out[at..(at + 1 + self.below(40)).min(out.len())].to_vec();
                    out.splice(at..at, piece);
                }
                _ => {
                    let junk = ["ż", "\u{1F98A}", "<", ">", "\"", "&#x110000;", "\\", "(", "\0", "%"][self.below(10)];
                    out.splice(at..at, junk.bytes());
                }
            }
        }
        out
    }
}

fn mobi() -> Vec<u8> {
    let be = |n: u32| n.to_be_bytes();
    let mut head = vec![0u8; 78];
    head[60..68].copy_from_slice(b"BOOKMOBI");
    head[76..78].copy_from_slice(&3u16.to_be_bytes());
    let mut r0 = vec![0u8; 16 + 232];
    r0[16..20].copy_from_slice(b"MOBI");
    r0[20..24].copy_from_slice(&be(232));
    r0[16 + 0x5C..16 + 0x60].copy_from_slice(&be(1));
    r0[16 + 0x70..16 + 0x74].copy_from_slice(&be(0x40));
    let mut exth = b"EXTH".to_vec();
    exth.extend(be(60));
    exth.extend(be(3));
    for (kind, value) in [(100u32, &b"Autor"[..]), (503, "Tytuł".as_bytes()), (201, &[0, 0, 0, 0])] {
        exth.extend(be(kind));
        exth.extend(be(8 + value.len() as u32));
        exth.extend(value);
    }
    r0.extend(exth);
    r0[16 + 0x44..16 + 0x48].copy_from_slice(&be(248));
    r0[16 + 0x48..16 + 0x4C].copy_from_slice(&be(4));
    let start = 78 + 3 * 8;
    let cover = [0xFFu8, 0xD8, 0xFF, 0xE0, 1, 2, 3];
    for offset in [start, start + r0.len(), start + r0.len() + cover.len()] {
        head.extend(be(offset as u32));
        head.extend(be(0));
    }
    head.extend(r0);
    head.extend(cover);
    head
}

const ROUNDS: usize = 4_000;

#[test]
fn damaged_books_never_panic() {
    let mut dice = Dice(0x4C49_5345_4B00_0001);
    let mobi = mobi();
    let meta = books::mobi_meta(&mobi).expect("the undamaged one is read");
    assert_eq!((meta.author.as_deref(), meta.cover.is_some()), (Some("Autor"), true));
    let pdf = b"%PDF-1.4\n1 0 obj<</Title (Lis \\(rudy\\) \\305\\202)/Author <FEFF017B00F3>/CreationDate(D:2020)>>endobj".to_vec();
    let fb2 = r#"<?xml version="1.0" encoding="utf-8"?><FictionBook><description><title-info><book-title>Lis &amp; las</book-title><author><first-name>A</first-name></author></title-info></description><body><section><title><p>1</p></title><p>Tekst <emphasis>x</emphasis></p></section></body><binary id="c.jpg">AAAA</binary></FictionBook>"#.as_bytes().to_vec();
    let html = r#"<p class="a">Zażółć <a href='x&#58;y'>g</a><!-- ł --><img src=a.png><script>x</script></p>"#.as_bytes().to_vec();
    for _ in 0..ROUNDS {
        let _ = books::mobi_meta(&dice.damage(&mobi));
        let _ = books::pdf_info(&dice.damage(&pdf));
        if let Some(root) = books::parse_xml(&books::decode_xml(&dice.damage(&fb2))) {
            let _ = books::fb2_meta(&root);
            let _ = books::fb2_html(&root);
            let _ = books::fb2_binary(&root, "c.jpg");
        }
        let text = books::decode_text(&dice.damage(&html));
        let _ = books::sanitize_html(&text);
        let _ = books::resolve_href("OEBPS/text", &text);
    }
}

#[test]
fn damaged_channel_lists_never_panic() {
    let mut dice = Dice(0x4C49_5345_4B00_0002);
    let m3u = "#EXTM3U url-tvg=\"http://x/e.xml\"\n#EXTINF:-1 tvg-id=\"a.pl\" tvg-logo=\"http://x/l.png\" group-title=\"Ogólne\",Kanał, pierwszy\nhttp://x/1.ts\n#EXTINF:0,Drugi\nhttps://x/2.m3u8\n".as_bytes().to_vec();
    let xmltv = r#"<tv><channel id="a.pl"><display-name>Kanał, pierwszy</display-name></channel><programme start="20261222120000 +0100" stop="20261222130000 +0100" channel="a.pl"><title lang="pl">Lis &#347;pi</title><desc>Opis &amp; reszta</desc></programme></tv>"#.as_bytes().to_vec();
    let channels = live::parse_m3u(&String::from_utf8_lossy(&m3u));
    assert_eq!(channels.len(), 2);
    let (from, to) = (chrono::DateTime::UNIX_EPOCH, chrono::DateTime::from_timestamp(4_000_000_000, 0).unwrap());
    assert_eq!(live::parse_xmltv(&xmltv, &channels, from, to).unwrap().len(), 1);
    for _ in 0..ROUNDS {
        let list = dice.damage(&m3u);
        let text = String::from_utf8_lossy(&list);
        let found = live::parse_m3u(&text);
        assert!(found.iter().all(|c| live::allowed_stream_url(&c.stream_url)));
        let guide = dice.damage(&xmltv);
        let _ = live::parse_xmltv(&guide, &channels, from, to);
        let _ = live::parse_xmltv_time(&text);
        let _ = live::maybe_gunzip(guide, 10_000);
    }
}
