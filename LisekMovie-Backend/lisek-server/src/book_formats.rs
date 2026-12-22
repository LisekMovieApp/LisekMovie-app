//! Faza 28: reading e-book files. Every file on disk is untrusted:
//!
//! - ZIP archives (EPUB, CBZ, FB2.ZIP) are read entry by entry, never
//!   extracted to disk. An archive with too many entries, an entry larger
//!   than its limit (checked against the declared size *and* while
//!   reading) or a suspicious compression ratio (a zip bomb) is refused.
//!   Entry names that climb out of the archive (`..`, absolute) are
//!   refused, and links inside a book resolve only within it.
//! - XML (OPF, FB2, ComicInfo) goes through quick-xml, which does not
//!   read DTDs or expand custom entities (no XXE, no "billion laughs"),
//!   into a small tree with a node and depth limit.
//! - HTML from a book is cleaned (scripts, frames, event handlers and
//!   `javascript:` links removed) and is served with a sandboxing CSP.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use base64::Engine;
use quick_xml::events::Event;

pub const MAX_ENTRIES: usize = 20_000;
pub const MAX_XML: u64 = 8 * 1024 * 1024;
pub const MAX_IMAGE: u64 = 32 * 1024 * 1024;
pub const MAX_FB2: u64 = 64 * 1024 * 1024;
const MAX_RATIO: u64 = 200;
const MAX_NODES: usize = 500_000;
const MAX_DEPTH: usize = 128;

// XML ----------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct Node {
    /// Local name, lower-case (`dc:title` → `title`).
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Child>,
}

#[derive(Debug, Clone)]
pub enum Child {
    Node(Node),
    Text(String),
}

fn local(name: &[u8]) -> String {
    let name = String::from_utf8_lossy(name);
    name.rsplit(':').next().unwrap_or_default().to_ascii_lowercase()
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter_map(|c| if let Child::Node(n) = c { Some(n) } else { None })
    }
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.nodes().find(|n| n.name == name)
    }
    /// Every descendant with this name, depth first.
    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        for n in self.nodes() {
            if n.name == name {
                out.push(n);
            }
            n.find_all(name, out);
        }
    }
    pub fn find(&self, name: &str) -> Option<&Node> {
        let mut all = Vec::new();
        self.find_all(name, &mut all);
        all.into_iter().next()
    }
    /// The text inside, whitespace collapsed.
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out);
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }
    fn collect_text(&self, out: &mut String) {
        for c in &self.children {
            match c {
                Child::Text(t) => out.push_str(t),
                Child::Node(n) => {
                    n.collect_text(out);
                    out.push(' ');
                }
            }
        }
    }
}

/// Parses XML into a tree (the document element). `None` for broken XML
/// or past the limits.
pub fn parse_xml(bytes: &[u8]) -> Option<Node> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut buf = Vec::new();
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut count = 0usize;
    let attrs = |e: &quick_xml::events::BytesStart<'_>| -> Vec<(String, String)> {
        e.attributes()
            .flatten()
            .map(|a| (local(a.key.as_ref()), a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default()))
            .collect()
    };
    loop {
        let event = reader.read_event_into(&mut buf).ok()?;
        count += 1;
        if count > MAX_NODES {
            return None;
        }
        match event {
            Event::Eof => break,
            Event::Start(e) => {
                if stack.len() > MAX_DEPTH {
                    return None;
                }
                stack.push(Node { name: local(e.name().as_ref()), attrs: attrs(&e), children: Vec::new() });
            }
            Event::Empty(e) => {
                let node = Node { name: local(e.name().as_ref()), attrs: attrs(&e), children: Vec::new() };
                stack.last_mut()?.children.push(Child::Node(node));
            }
            Event::End(_) => {
                if stack.len() < 2 {
                    return None;
                }
                let node = stack.pop()?;
                stack.last_mut()?.children.push(Child::Node(node));
            }
            Event::Text(t) => {
                if let Ok(v) = t.decode() {
                    stack.last_mut()?.children.push(Child::Text(v.into_owned()));
                }
            }
            Event::CData(t) => {
                if let Ok(v) = t.decode() {
                    stack.last_mut()?.children.push(Child::Text(v.into_owned()));
                }
            }
            Event::GeneralRef(r) => {
                let text = if let Ok(Some(c)) = r.resolve_char_ref() {
                    Some(c.to_string())
                } else {
                    r.decode().ok().and_then(|n| quick_xml::escape::resolve_predefined_entity(&n).map(str::to_string))
                };
                if let Some(text) = text {
                    stack.last_mut()?.children.push(Child::Text(text));
                }
            }
            _ => {}
        }
        buf.clear();
    }
    let root = stack.into_iter().next()?;
    root.children.into_iter().find_map(|c| if let Child::Node(n) = c { Some(n) } else { None })
}

// ZIP ----------------------------------------------------------------------

pub type Zip = zip::ZipArchive<std::fs::File>;

pub fn open_zip(path: &Path) -> Result<Zip, &'static str> {
    let file = std::fs::File::open(path).map_err(|_| "file_unavailable")?;
    let zip = zip::ZipArchive::new(file).map_err(|_| "bad_archive")?;
    if zip.len() > MAX_ENTRIES {
        return Err("archive_too_large");
    }
    Ok(zip)
}

/// A name that stays inside the archive: no absolute paths, no `..`.
pub fn safe_name(name: &str) -> bool {
    let name = name.replace('\\', "/");
    !name.is_empty() && !name.starts_with('/') && !name.contains(':') && !name.split('/').any(|p| p == "..") && !name.contains('\0')
}

/// One entry's bytes, at most `max`. Refuses names outside the archive,
/// entries declared or found larger than `max`, and bombs (a large entry
/// compressed far better than real books are).
pub fn read_entry(zip: &mut Zip, name: &str, max: u64) -> Result<Vec<u8>, &'static str> {
    if !safe_name(name) {
        return Err("unsafe_entry");
    }
    let index = match zip.index_for_name(name) {
        Some(i) => i,
        None => {
            let lower = name.to_lowercase();
            (0..zip.len()).find(|&i| zip.name_for_index(i).is_some_and(|n| n.is_ok_and(|n| n.to_lowercase() == lower))).ok_or("entry_missing")?
        }
    };
    let entry = zip.by_index(index).map_err(|_| "bad_archive")?;
    let size = entry.size();
    let packed = entry.compressed_size().max(1);
    if size > max {
        return Err("entry_too_large");
    }
    if size > 1024 * 1024 && size / packed > MAX_RATIO {
        return Err("zip_bomb");
    }
    let mut out = Vec::with_capacity(size.min(max) as usize);
    entry.take(max + 1).read_to_end(&mut out).map_err(|_| "bad_archive")?;
    if out.len() as u64 > max {
        return Err("entry_too_large");
    }
    Ok(out)
}

/// The names in an archive that are safe.
pub fn names(zip: &Zip) -> Vec<String> {
    // A name in an unknown encoding is skipped, like an unsafe one.
    zip.file_names().filter_map(Result::ok).filter(|n| safe_name(n)).map(std::borrow::Cow::into_owned).collect()
}

/// Joins a link inside a book with the folder of the file it is in;
/// `None` if it would leave the book.
pub fn resolve_href(base_dir: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next().unwrap_or_default();
    let href = percent_decode(href);
    if href.contains("://") || href.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = base_dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    let joined = parts.join("/");
    (!joined.is_empty()).then_some(joined)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..(i + 3).min(bytes.len())]).unwrap_or(""), 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn is_image_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    [".jpg", ".jpeg", ".png", ".webp", ".gif", ".avif", ".bmp"].iter().any(|e| lower.ends_with(e)) && !lower.split('/').any(|p| p.starts_with('.') || p == "__macosx")
}

// Metadata -----------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BookMeta {
    pub title: Option<String>,
    pub author: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f64>,
    pub year: Option<i32>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub isbn: Option<String>,
    /// Picture bytes and MIME type.
    pub cover: Option<(Vec<u8>, String)>,
    pub page_count: Option<i32>,
    /// Comic read right to left (manga).
    pub right_to_left: bool,
}

fn clean(value: String) -> Option<String> {
    let v = value.split_whitespace().collect::<Vec<_>>().join(" ");
    (!v.is_empty()).then(|| v.chars().take(20_000).collect())
}

fn year_from(text: &str) -> Option<i32> {
    let digits: String = text.chars().skip_while(|c| !c.is_ascii_digit()).take(4).collect();
    digits.parse().ok().filter(|y| (1000..=2200).contains(y))
}

fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => {
                inside = false;
                out.push(' ');
            }
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn image_mime(bytes: &[u8]) -> String {
    crate::audio_meta::image_type(bytes).to_string()
}

const MAX_COVER: usize = 2 * 1024 * 1024;

/// EPUB: `META-INF/container.xml` → the OPF (Dublin Core metadata,
/// Calibre or EPUB 3 series, the cover image).
pub fn epub(path: &Path) -> Result<BookMeta, &'static str> {
    let mut zip = open_zip(path)?;
    let (opf_path, opf) = epub_package(&mut zip)?;
    let base = opf_path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
    let metadata = opf.child("metadata").ok_or("bad_epub")?;
    let mut meta = BookMeta::default();
    let first = |name: &str| metadata.nodes().find(|n| n.name == name).map(Node::text).and_then(clean);
    meta.title = first("title");
    let creators: Vec<String> = metadata.nodes().filter(|n| n.name == "creator").map(Node::text).filter(|t| !t.is_empty()).take(4).collect();
    meta.author = (!creators.is_empty()).then(|| creators.join(", "));
    meta.language = first("language");
    meta.publisher = first("publisher");
    meta.description = first("description").map(|d| strip_tags(&d)).and_then(clean);
    meta.year = first("date").as_deref().and_then(year_from);
    meta.isbn = metadata
        .nodes()
        .filter(|n| n.name == "identifier")
        .map(Node::text)
        .find(|t| {
            let digits: String = t.chars().filter(|c| c.is_ascii_digit() || *c == 'X').collect();
            digits.len() == 10 || digits.len() == 13
        })
        .map(|t| t.trim_start_matches("urn:isbn:").to_string());
    let mut cover_id = None;
    for m in metadata.nodes().filter(|n| n.name == "meta") {
        match (m.attr("name"), m.attr("property")) {
            (Some("calibre:series"), _) => meta.series = m.attr("content").map(str::to_string).and_then(clean),
            (Some("calibre:series_index"), _) => meta.series_index = m.attr("content").and_then(|v| v.parse().ok()),
            (Some("cover"), _) => cover_id = m.attr("content").map(str::to_string),
            (_, Some("belongs-to-collection")) => meta.series = clean(m.text()),
            (_, Some("group-position")) => meta.series_index = m.text().trim().parse().ok(),
            _ => {}
        }
    }
    let manifest = opf.child("manifest");
    let items: Vec<&Node> = manifest.map(|m| m.nodes().filter(|n| n.name == "item").collect()).unwrap_or_default();
    let cover_item = items
        .iter()
        .find(|i| i.attr("properties").is_some_and(|p| p.split_whitespace().any(|p| p == "cover-image")))
        .or_else(|| cover_id.as_ref().and_then(|id| items.iter().find(|i| i.attr("id") == Some(id.as_str()))))
        .or_else(|| items.iter().find(|i| i.attr("media-type").is_some_and(|t| t.starts_with("image/")) && i.attr("href").is_some_and(|h| h.to_lowercase().contains("cover"))));
    if let Some(href) = cover_item.and_then(|i| i.attr("href"))
        && let Some(name) = resolve_href(&base, href)
        && let Ok(bytes) = read_entry(&mut zip, &name, MAX_COVER as u64)
    {
        let mime = image_mime(&bytes);
        meta.cover = Some((bytes, mime));
    }
    Ok(meta)
}

/// The OPF's path and tree.
pub fn epub_package(zip: &mut Zip) -> Result<(String, Node), &'static str> {
    let container = read_entry(zip, "META-INF/container.xml", MAX_XML)?;
    let container = parse_xml(&container).ok_or("bad_epub")?;
    let opf_path = container.find("rootfile").and_then(|r| r.attr("full-path")).ok_or("bad_epub")?.to_string();
    let opf = read_entry(zip, &opf_path, MAX_XML)?;
    Ok((opf_path, parse_xml(&opf).ok_or("bad_epub")?))
}

/// FB2 (or the first `.fb2` inside an FB2.ZIP).
pub fn fb2_bytes(path: &Path) -> Result<Vec<u8>, &'static str> {
    if lisek_library::scanner::file_extension(path) == "fb2.zip" || lisek_library::scanner::file_extension(path) == "zip" {
        let mut zip = open_zip(path)?;
        let name = names(&zip).into_iter().find(|n| n.to_lowercase().ends_with(".fb2")).ok_or("bad_fb2")?;
        return read_entry(&mut zip, &name, MAX_FB2);
    }
    let meta = std::fs::metadata(path).map_err(|_| "file_unavailable")?;
    if meta.len() > MAX_FB2 {
        return Err("file_too_large");
    }
    std::fs::read(path).map_err(|_| "file_unavailable")
}

/// FB2 documents are often in Windows-1251/1250; the XML declaration says.
pub fn decode_xml(bytes: &[u8]) -> Vec<u8> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_lowercase();
    let label = head.split("encoding=").nth(1).and_then(|r| r.trim_start_matches(['"', '\'']).split(['"', '\'']).next()).unwrap_or("utf-8").to_string();
    match encoding_rs::Encoding::for_label(label.as_bytes()) {
        Some(enc) if enc != encoding_rs::UTF_8 => {
            let (text, _, _) = enc.decode(bytes);
            text.replacen(&format!("encoding=\"{label}\""), "encoding=\"utf-8\"", 1).into_bytes()
        }
        _ => bytes.to_vec(),
    }
}

fn person(node: &Node) -> Option<String> {
    let parts: Vec<String> = ["first-name", "middle-name", "last-name"].iter().filter_map(|p| node.child(p)).map(Node::text).filter(|t| !t.is_empty()).collect();
    if parts.is_empty() { node.child("nickname").map(Node::text).and_then(clean) } else { Some(parts.join(" ")) }
}

pub fn fb2(path: &Path) -> Result<BookMeta, &'static str> {
    let bytes = decode_xml(&fb2_bytes(path)?);
    let root = parse_xml(&bytes).ok_or("bad_fb2")?;
    fb2_meta(&root)
}

pub fn fb2_meta(root: &Node) -> Result<BookMeta, &'static str> {
    let info = root.find("title-info").ok_or("bad_fb2")?;
    let mut meta = BookMeta { title: info.child("book-title").map(Node::text).and_then(clean), ..Default::default() };
    let authors: Vec<String> = info.nodes().filter(|n| n.name == "author").filter_map(person).take(4).collect();
    meta.author = (!authors.is_empty()).then(|| authors.join(", "));
    meta.language = info.child("lang").map(Node::text).and_then(clean);
    meta.description = info.child("annotation").map(Node::text).and_then(clean);
    meta.year = info.child("date").map(|d| d.attr("value").map(str::to_string).unwrap_or_else(|| d.text())).as_deref().and_then(year_from);
    if let Some(seq) = info.child("sequence") {
        meta.series = seq.attr("name").map(str::to_string).and_then(clean);
        meta.series_index = seq.attr("number").and_then(|n| n.parse().ok());
    }
    if let Some(publish) = root.find("publish-info") {
        meta.publisher = publish.child("publisher").map(Node::text).and_then(clean);
        meta.isbn = publish.child("isbn").map(Node::text).and_then(clean);
    }
    let cover_ref = info.child("coverpage").and_then(|c| c.find("image")).and_then(|i| i.attr("href")).map(|h| h.trim_start_matches('#').to_string());
    if let Some(id) = cover_ref
        && let Some(bytes) = fb2_binary(root, &id)
        && bytes.len() <= MAX_COVER
    {
        let mime = image_mime(&bytes);
        meta.cover = Some((bytes, mime));
    }
    Ok(meta)
}

/// A `<binary id=…>` picture of an FB2.
pub fn fb2_binary(root: &Node, id: &str) -> Option<Vec<u8>> {
    let node = root.nodes().find(|n| n.name == "binary" && n.attr("id") == Some(id))?;
    let text: String = node.text().chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

/// CBZ: the pictures in natural order and `ComicInfo.xml`.
pub fn comic_pages(zip: &Zip) -> Vec<String> {
    let mut pages: Vec<String> = names(zip).into_iter().filter(|n| is_image_name(n)).collect();
    pages.sort_by(|a, b| lisek_db::text::natural_cmp(a, b));
    pages
}

pub fn cbz(path: &Path) -> Result<BookMeta, &'static str> {
    let mut zip = open_zip(path)?;
    let pages = comic_pages(&zip);
    if pages.is_empty() {
        return Err("no_pages");
    }
    let mut meta = BookMeta { page_count: i32::try_from(pages.len()).ok(), ..Default::default() };
    if let Some(info) = names(&zip).into_iter().find(|n| n.to_lowercase().ends_with("comicinfo.xml"))
        && let Ok(bytes) = read_entry(&mut zip, &info, 1024 * 1024)
        && let Some(root) = parse_xml(&bytes)
    {
        let get = |n: &str| root.nodes().find(|c| c.name == n).map(Node::text).and_then(clean);
        meta.title = get("title");
        meta.series = get("series");
        meta.series_index = get("number").and_then(|n| n.parse().ok());
        meta.author = get("writer");
        meta.description = get("summary");
        meta.year = get("year").and_then(|y| y.parse().ok());
        meta.language = get("languageiso");
        meta.publisher = get("publisher");
        meta.right_to_left = get("manga").is_some_and(|m| m.eq_ignore_ascii_case("YesAndRightToLeft"));
        if meta.title.is_none()
            && let Some(series) = &meta.series
        {
            meta.title = Some(match meta.series_index {
                Some(n) => format!("{series} #{n}"),
                None => series.clone(),
            });
        }
    }
    if let Ok(bytes) = read_entry(&mut zip, &pages[0], MAX_COVER as u64) {
        let mime = image_mime(&bytes);
        meta.cover = Some((bytes, mime));
    }
    Ok(meta)
}

/// PDF: the `/Info` dictionary (Title, Author, Subject, CreationDate) in
/// the first or last 512 KiB, and a page count from the page objects.
pub fn pdf(path: &Path) -> Result<BookMeta, &'static str> {
    use std::io::{Seek, SeekFrom};
    let mut file = std::fs::File::open(path).map_err(|_| "file_unavailable")?;
    let len = file.metadata().map_err(|_| "file_unavailable")?.len();
    let window = 512 * 1024u64;
    let mut head = vec![0u8; window.min(len) as usize];
    file.read_exact(&mut head).map_err(|_| "file_unavailable")?;
    if !head.starts_with(b"%PDF") {
        return Err("bad_pdf");
    }
    let mut tail = Vec::new();
    if len > window {
        file.seek(SeekFrom::Start(len - window)).map_err(|_| "file_unavailable")?;
        file.take(window).read_to_end(&mut tail).map_err(|_| "file_unavailable")?;
    }
    let mut meta = BookMeta::default();
    for chunk in [&tail, &head] {
        let info = pdf_info(chunk);
        meta.title = meta.title.or(info.get("Title").cloned()).and_then(clean);
        meta.author = meta.author.or(info.get("Author").cloned()).and_then(clean);
        meta.description = meta.description.or(info.get("Subject").cloned()).and_then(clean);
        meta.year = meta.year.or(info.get("CreationDate").and_then(|d| year_from(d)));
    }
    let pages = count(&head, b"/Type /Page") + count(&head, b"/Type/Page") - count(&head, b"/Type /Pages") - count(&head, b"/Type/Pages");
    if len <= window && pages > 0 {
        meta.page_count = i32::try_from(pages).ok();
    }
    Ok(meta)
}

fn count(hay: &[u8], needle: &[u8]) -> usize {
    hay.windows(needle.len()).filter(|w| *w == needle).count()
}

/// `/Key (text)` or `/Key <hex>` strings anywhere in `bytes`.
pub fn pdf_info(bytes: &[u8]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for key in ["Title", "Author", "Subject", "CreationDate"] {
        let needle = format!("/{key}");
        let mut from = 0;
        while let Some(pos) = find(&bytes[from..], needle.as_bytes()).map(|p| p + from) {
            from = pos + needle.len();
            let rest = &bytes[from..];
            let rest = &rest[rest.iter().take_while(|b| b.is_ascii_whitespace()).count()..];
            let value = match rest.first() {
                Some(b'(') => pdf_literal(&rest[1..]),
                Some(b'<') if rest.get(1) != Some(&b'<') => pdf_hex(&rest[1..]),
                _ => None,
            };
            if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
                out.insert(key.to_string(), v);
                break;
            }
        }
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn pdf_text(bytes: Vec<u8>) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..].chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    if let Ok(s) = std::str::from_utf8(&bytes) {
        return s.to_string();
    }
    let (text, _, _) = encoding_rs::WINDOWS_1252.decode(&bytes);
    text.into_owned()
}

fn pdf_literal(bytes: &[u8]) -> Option<String> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut i = 0;
    while i < bytes.len() && out.len() < 4096 {
        let b = bytes[i];
        match b {
            b'\\' if i + 1 < bytes.len() => {
                i += 1;
                match bytes[i] {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    d @ b'0'..=b'7' => {
                        let mut v = (d - b'0') as u32;
                        for _ in 0..2 {
                            if i + 1 < bytes.len() && (b'0'..=b'7').contains(&bytes[i + 1]) {
                                i += 1;
                                v = v * 8 + (bytes[i] - b'0') as u32;
                            }
                        }
                        out.push(v as u8);
                    }
                    other => out.push(other),
                }
            }
            b'(' => {
                depth += 1;
                out.push(b);
            }
            b')' if depth == 0 => return Some(pdf_text(out)),
            b')' => {
                depth -= 1;
                out.push(b);
            }
            _ => out.push(b),
        }
        i += 1;
    }
    None
}

fn pdf_hex(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|b| *b == b'>')?;
    let hex: Vec<u8> = bytes[..end].iter().copied().filter(|b| b.is_ascii_hexdigit()).collect();
    let out: Vec<u8> = hex.chunks(2).filter_map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
    Some(pdf_text(out))
}

/// MOBI / AZW / AZW3: the PalmDB name, the MOBI full name and the EXTH
/// records (100 author, 101 publisher, 103 description, 104 ISBN, 106
/// date, 503 title, 524 language, 201 cover offset).
pub fn mobi(path: &Path) -> Result<BookMeta, &'static str> {
    let meta = std::fs::metadata(path).map_err(|_| "file_unavailable")?;
    if meta.len() > 512 * 1024 * 1024 {
        return Err("file_too_large");
    }
    let data = std::fs::read(path).map_err(|_| "file_unavailable")?;
    mobi_meta(&data)
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}
fn be16(d: &[u8], at: usize) -> Option<u16> {
    d.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

pub fn mobi_meta(d: &[u8]) -> Result<BookMeta, &'static str> {
    if d.get(60..68) != Some(b"BOOKMOBI") {
        return Err("bad_mobi");
    }
    let records = be16(d, 76).ok_or("bad_mobi")? as usize;
    let record = |i: usize| -> Option<(usize, usize)> {
        let start = be32(d, 78 + i * 8)? as usize;
        let end = if i + 1 < records { be32(d, 78 + (i + 1) * 8)? as usize } else { d.len() };
        (start <= end && end <= d.len()).then_some((start, end))
    };
    let (r0, r0_end) = record(0).ok_or("bad_mobi")?;
    let mobi = r0 + 16;
    if d.get(mobi..mobi + 4) != Some(b"MOBI") {
        return Err("bad_mobi");
    }
    let header_len = be32(d, mobi + 4).ok_or("bad_mobi")? as usize;
    let mut meta = BookMeta::default();
    let name_offset = be32(d, mobi + 0x44).unwrap_or(0) as usize;
    let name_len = be32(d, mobi + 0x48).unwrap_or(0) as usize;
    if name_len > 0 && name_len < 4096 && r0 + name_offset + name_len <= r0_end {
        meta.title = clean(String::from_utf8_lossy(&d[r0 + name_offset..r0 + name_offset + name_len]).into_owned());
    }
    let first_image = be32(d, mobi + 0x5C).unwrap_or(u32::MAX) as usize;
    let has_exth = be32(d, mobi + 0x70).unwrap_or(0) & 0x40 != 0;
    let mut cover_offset = None;
    if has_exth {
        let exth = mobi + header_len;
        if d.get(exth..exth + 4) == Some(b"EXTH") {
            let count = be32(d, exth + 8).unwrap_or(0).min(1000) as usize;
            let mut at = exth + 12;
            for _ in 0..count {
                let (Some(kind), Some(len)) = (be32(d, at), be32(d, at + 4)) else { break };
                let len = len as usize;
                if len < 8 || at + len > r0_end {
                    break;
                }
                let value = &d[at + 8..at + len];
                let text = || clean(String::from_utf8_lossy(value).into_owned());
                match kind {
                    100 => meta.author = text(),
                    101 => meta.publisher = text(),
                    103 => meta.description = text().map(|t| strip_tags(&t)).and_then(clean),
                    104 => meta.isbn = text(),
                    106 => meta.year = text().as_deref().and_then(year_from),
                    503 => meta.title = text().or(meta.title.take()),
                    524 => meta.language = text(),
                    201 => cover_offset = be32(value, 0).map(|v| v as usize),
                    _ => {}
                }
                at += len;
            }
        }
    }
    if let Some(offset) = cover_offset
        && first_image != u32::MAX as usize
        && let Some((s, e)) = record(first_image + offset)
        && e - s <= MAX_COVER
        && e > s
    {
        let bytes = d[s..e].to_vec();
        if matches!(image_mime(&bytes).as_str(), "image/png" | "image/gif") || bytes.starts_with(&[0xFF, 0xD8]) {
            let mime = image_mime(&bytes);
            meta.cover = Some((bytes, mime));
        }
    }
    Ok(meta)
}

// FB2 → HTML and HTML cleaning ----------------------------------------------

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The body of an FB2 as plain, safe HTML: sections, titles, paragraphs,
/// emphasis, poems, epigraphs and its pictures (as `data:` URLs).
pub fn fb2_html(root: &Node) -> String {
    let binaries: HashMap<&str, &Node> = root.nodes().filter(|n| n.name == "binary").filter_map(|n| Some((n.attr("id")?, n))).collect();
    let mut out = String::new();
    let mut toc = Vec::new();
    for body in root.nodes().filter(|n| n.name == "body") {
        fb2_node(body, &binaries, &mut out, &mut toc, 1);
    }
    out
}

fn fb2_node(node: &Node, binaries: &HashMap<&str, &Node>, out: &mut String, toc: &mut Vec<String>, level: usize) {
    for child in &node.children {
        match child {
            Child::Text(t) => out.push_str(&escape(t)),
            Child::Node(n) => match n.name.as_str() {
                "section" => {
                    let id = format!("s{}", toc.len());
                    toc.push(id.clone());
                    out.push_str(&format!("<section id=\"{id}\">"));
                    fb2_node(n, binaries, out, toc, level + 1);
                    out.push_str("</section>");
                }
                "title" => {
                    let h = level.clamp(1, 6);
                    out.push_str(&format!("<h{h}>{}</h{h}>", escape(&n.text())));
                }
                "subtitle" => out.push_str(&format!("<h6>{}</h6>", escape(&n.text()))),
                "p" | "v" => {
                    out.push_str("<p>");
                    fb2_node(n, binaries, out, toc, level);
                    out.push_str("</p>");
                }
                "empty-line" => out.push_str("<br>"),
                "emphasis" => {
                    out.push_str("<em>");
                    fb2_node(n, binaries, out, toc, level);
                    out.push_str("</em>");
                }
                "strong" => {
                    out.push_str("<strong>");
                    fb2_node(n, binaries, out, toc, level);
                    out.push_str("</strong>");
                }
                "poem" | "stanza" | "epigraph" | "cite" | "annotation" => {
                    out.push_str("<blockquote>");
                    fb2_node(n, binaries, out, toc, level);
                    out.push_str("</blockquote>");
                }
                "text-author" => out.push_str(&format!("<p class=\"author\">{}</p>", escape(&n.text()))),
                "image" => {
                    if let Some(id) = n.attr("href").map(|h| h.trim_start_matches('#'))
                        && let Some(bin) = binaries.get(id)
                    {
                        let mime = bin.attr("content-type").unwrap_or("image/jpeg");
                        if matches!(mime, "image/jpeg" | "image/png" | "image/gif") {
                            let data: String = bin.text().chars().filter(|c| !c.is_whitespace()).collect();
                            out.push_str(&format!("<img alt=\"\" src=\"data:{mime};base64,{data}\">"));
                        }
                    }
                }
                "a" => fb2_node(n, binaries, out, toc, level),
                _ => fb2_node(n, binaries, out, toc, level),
            },
        }
    }
}

/// Removes what could run code or load from elsewhere: `script`, `style`
/// blocks with `@import`, `iframe`, `object`, `embed`, `form`, `base`,
/// `meta`, `link`; `on*` attributes; `javascript:`/`data:text` links and
/// remote `src`. A defence in depth: the page is also served with
/// `Content-Security-Policy: sandbox` and shown in a sandboxed frame.
pub fn sanitize_html(html: &str) -> String {
    const DROP_WITH_CONTENT: [&str; 6] = ["script", "iframe", "object", "noscript", "template", "svg"];
    const DROP_TAG: [&str; 7] = ["embed", "form", "base", "meta", "link", "frame", "frameset"];
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let Some(close) = rest.find('>') else {
            out.push_str(&escape(rest));
            return out;
        };
        let tag = &rest[1..close];
        let after = &rest[close + 1..];
        if tag.starts_with("!--") {
            let end = rest.find("-->").map(|e| e + 3).unwrap_or(rest.len());
            rest = &rest[end..];
            continue;
        }
        let closing = tag.starts_with('/');
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        if DROP_WITH_CONTENT.contains(&name.as_str()) && !closing {
            let end_tag = format!("</{name}");
            let lower = after.to_ascii_lowercase();
            rest = match lower.find(&end_tag) {
                Some(e) => {
                    let tail = &after[e..];
                    &tail[tail.find('>').map(|g| g + 1).unwrap_or(tail.len())..]
                }
                None => "",
            };
            continue;
        }
        if DROP_TAG.contains(&name.as_str()) || DROP_WITH_CONTENT.contains(&name.as_str()) || name.is_empty() && !tag.starts_with('!') {
            rest = after;
            continue;
        }
        if tag.starts_with('!') || tag.starts_with('?') {
            rest = after;
            continue;
        }
        out.push('<');
        out.push_str(&clean_tag(tag));
        out.push('>');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn clean_tag(tag: &str) -> String {
    let mut out = String::new();
    let mut chars = tag.char_indices().peekable();
    // the name
    while let Some(&(_, c)) = chars.peek() {
        if c.is_whitespace() || c == '/' && !out.is_empty() {
            break;
        }
        out.push(c);
        chars.next();
    }
    let rest: String = chars.map(|(_, c)| c).collect();
    let mut i = 0;
    let bytes: Vec<char> = rest.chars().collect();
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_whitespace() || bytes[i] == '/') {
            if bytes[i] == '/' {
                out.push_str(" /");
            }
            i += 1;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_whitespace() && bytes[i] != '=' && bytes[i] != '/' {
            i += 1;
        }
        let name: String = bytes[start..i].iter().collect::<String>().to_ascii_lowercase();
        let mut value = None;
        if i < bytes.len() && bytes[i] == '=' {
            i += 1;
            let quote = bytes.get(i).copied().filter(|c| *c == '"' || *c == '\'');
            if let Some(q) = quote {
                i += 1;
                let s = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                value = Some(bytes[s..i.min(bytes.len())].iter().collect::<String>());
                i += 1;
            } else {
                let s = i;
                while i < bytes.len() && !bytes[i].is_whitespace() {
                    i += 1;
                }
                value = Some(bytes[s..i].iter().collect::<String>());
            }
        }
        if name.is_empty() || name.starts_with("on") || name == "srcdoc" || name == "formaction" {
            continue;
        }
        if let Some(v) = &value {
            let squashed: String = v.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect::<String>().to_ascii_lowercase();
            let link = matches!(name.as_str(), "href" | "src" | "xlink:href" | "action" | "poster" | "background");
            if link && (squashed.starts_with("javascript:") || squashed.starts_with("vbscript:") || squashed.starts_with("data:text") || (name != "href" && squashed.contains("://"))) {
                continue;
            }
            if name == "style" && (squashed.contains("expression(") || squashed.contains("url(") && squashed.contains("://")) {
                continue;
            }
            out.push_str(&format!(" {name}=\"{}\"", v.replace('"', "&quot;")));
        } else {
            out.push_str(&format!(" {name}"));
        }
    }
    out
}

/// Text in UTF-8, or Windows-1250 (Polish) when it is not valid UTF-8.
pub fn decode_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1250.decode(bytes).0.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        for (name, data) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0];

    #[test]
    fn epub_metadata_series_and_cover() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.epub");
        let opf = r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata>
            <dc:title>Ostatnie życzenie</dc:title><dc:creator>Andrzej Sapkowski</dc:creator><dc:language>pl</dc:language>
            <dc:date>1993-01-01</dc:date><dc:description>&lt;p&gt;Opowiadania&lt;/p&gt;</dc:description><dc:identifier>urn:isbn:9788375780635</dc:identifier>
            <meta name="calibre:series" content="Wiedźmin"/><meta name="calibre:series_index" content="1"/><meta name="cover" content="c"/>
            </metadata><manifest><item id="c" href="img/okladka.png" media-type="image/png"/></manifest></package>"#;
        make_zip(&path, &[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#),
            ("OEBPS/content.opf", opf.as_bytes()),
            ("OEBPS/img/okladka.png", PNG),
        ]);
        let m = epub(&path).unwrap();
        assert_eq!(m.title.as_deref(), Some("Ostatnie życzenie"));
        assert_eq!(m.author.as_deref(), Some("Andrzej Sapkowski"));
        assert_eq!((m.series.as_deref(), m.series_index, m.year), (Some("Wiedźmin"), Some(1.0), Some(1993)));
        assert_eq!(m.description.as_deref(), Some("Opowiadania"));
        assert_eq!(m.isbn.as_deref(), Some("9788375780635"));
        assert_eq!(m.cover.as_ref().map(|c| c.1.as_str()), Some("image/png"));
    }

    #[test]
    fn fb2_metadata_cover_and_html() {
        let xml = r##"<?xml version="1.0" encoding="utf-8"?><FictionBook xmlns:l="http://www.w3.org/1999/xlink"><description><title-info>
            <author><first-name>Stanisław</first-name><last-name>Lem</last-name></author><book-title>Solaris</book-title>
            <lang>pl</lang><date value="1961-01-01">1961</date><sequence name="Klasyka" number="3"/>
            <coverpage><image l:href="#cover.png"/></coverpage></title-info></description>
            <body><section><title><p>Rozdział 1</p></title><p>Tekst <emphasis>ważny</emphasis> &amp; <script>x</script></p></section></body>
            <binary id="cover.png" content-type="image/png">iVBORw0KGgo=</binary></FictionBook>"##;
        let root = parse_xml(xml.as_bytes()).unwrap();
        let m = fb2_meta(&root).unwrap();
        assert_eq!((m.title.as_deref(), m.author.as_deref(), m.year), (Some("Solaris"), Some("Stanisław Lem"), Some(1961)));
        assert_eq!((m.series.as_deref(), m.series_index), (Some("Klasyka"), Some(3.0)));
        assert!(m.cover.is_some());
        let html = fb2_html(&root);
        assert!(html.contains("<h2>Rozdział 1</h2>"), "{html}");
        assert!(html.contains("<em>ważny</em> &amp; "), "{html}");
        assert!(!html.contains("<script"), "unknown FB2 elements are text only: {html}");
    }

    #[test]
    fn windows_1251_fb2_is_decoded() {
        let (bytes, _, _) = encoding_rs::WINDOWS_1251.encode("<?xml version=\"1.0\" encoding=\"windows-1251\"?><a>Привет</a>");
        let root = parse_xml(&decode_xml(&bytes)).unwrap();
        assert_eq!(root.text(), "Привет");
    }

    #[test]
    fn comic_pages_in_natural_order_and_comicinfo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.cbz");
        make_zip(&path, &[
            ("strona10.png", PNG),
            ("strona2.png", PNG),
            ("strona1.png", PNG),
            ("__MACOSX/._strona1.png", b"x"),
            ("ComicInfo.xml", b"<ComicInfo><Series>Akira</Series><Number>2</Number><Writer>Otomo</Writer><Manga>YesAndRightToLeft</Manga></ComicInfo>"),
        ]);
        let zip = open_zip(&path).unwrap();
        assert_eq!(comic_pages(&zip), ["strona1.png", "strona2.png", "strona10.png"]);
        let m = cbz(&path).unwrap();
        assert_eq!((m.title.as_deref(), m.author.as_deref(), m.page_count, m.right_to_left), (Some("Akira #2"), Some("Otomo"), Some(3), true));
    }

    #[test]
    fn malicious_archives_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        // A bomb: 20 MiB of zeros compresses to a few KiB.
        let bomb = dir.path().join("bomb.cbz");
        let zeros = vec![0u8; 20 * 1024 * 1024];
        {
            let file = std::fs::File::create(&bomb).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("a.png", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
            zip.write_all(&zeros).unwrap();
            zip.finish().unwrap();
        }
        let mut zip = open_zip(&bomb).unwrap();
        assert_eq!(read_entry(&mut zip, "a.png", MAX_IMAGE), Err("zip_bomb"));
        assert_eq!(read_entry(&mut zip, "a.png", 1024), Err("entry_too_large"));
        // Names that leave the archive.
        assert!(!safe_name("../../etc/passwd"));
        assert!(!safe_name("/etc/passwd"));
        assert!(!safe_name("C:\\Windows\\x"));
        assert!(!safe_name("a/../../b"));
        assert!(safe_name("OEBPS/text/ch1.xhtml"));
        let mut zip = open_zip(&bomb).unwrap();
        assert_eq!(read_entry(&mut zip, "../a.png", 1024), Err("unsafe_entry"));
        assert_eq!(resolve_href("OEBPS/text", "../img/a.png").as_deref(), Some("OEBPS/img/a.png"));
        assert_eq!(resolve_href("OEBPS", "../../../etc/passwd"), None);
        assert_eq!(resolve_href("OEBPS", "http://evil/x.png"), None);
        // A file that is not an archive at all.
        let junk = dir.path().join("junk.epub");
        std::fs::write(&junk, b"not a zip").unwrap();
        assert_eq!(open_zip(&junk).err(), Some("bad_archive"));
        // Entity expansion is not performed (no billion laughs).
        let laughs = br#"<?xml version="1.0"?><!DOCTYPE l [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">]><l>&b;</l>"#;
        assert_eq!(parse_xml(laughs).map(|n| n.text()).unwrap_or_default(), "");
    }

    #[test]
    fn pdf_info_strings() {
        let info = pdf_info(b"1 0 obj << /Title (Pan Tadeusz \\(fragment\\)) /Author <FEFF0141006F0064017A> /CreationDate (D:18340101) >> endobj");
        assert_eq!(info.get("Title").map(String::as_str), Some("Pan Tadeusz (fragment)"));
        assert_eq!(info.get("Author").map(String::as_str), Some("Łodź"));
        assert_eq!(info.get("CreationDate").and_then(|d| year_from(d)), Some(1834));
    }

    #[test]
    fn mobi_header_and_exth() {
        let mut d = vec![0u8; 78];
        d[60..68].copy_from_slice(b"BOOKMOBI");
        d[76..78].copy_from_slice(&1u16.to_be_bytes());
        let r0 = 78 + 8 + 2;
        d.extend_from_slice(&(r0 as u32).to_be_bytes());
        d.extend_from_slice(&[0; 4]);
        d.extend_from_slice(&[0, 0]);
        let mut rec = vec![0u8; 16];
        let mut mobi = vec![0u8; 0xE8];
        mobi[0..4].copy_from_slice(b"MOBI");
        mobi[4..8].copy_from_slice(&0xE8u32.to_be_bytes());
        mobi[0x5C..0x60].copy_from_slice(&u32::MAX.to_be_bytes());
        mobi[0x70..0x74].copy_from_slice(&0x40u32.to_be_bytes());
        let mut exth = b"EXTH".to_vec();
        let recs: Vec<(u32, &[u8])> = vec![(100, "Olga Tokarczuk".as_bytes()), (503, "Bieguni".as_bytes()), (524, b"pl")];
        let body: Vec<u8> = recs.iter().flat_map(|(k, v)| [k.to_be_bytes().to_vec(), ((v.len() + 8) as u32).to_be_bytes().to_vec(), v.to_vec()].concat()).collect();
        exth.extend_from_slice(&((12 + body.len()) as u32).to_be_bytes());
        exth.extend_from_slice(&(recs.len() as u32).to_be_bytes());
        exth.extend_from_slice(&body);
        rec.extend_from_slice(&mobi);
        rec.extend_from_slice(&exth);
        d.extend_from_slice(&rec);
        let m = mobi_meta(&d).unwrap();
        assert_eq!((m.title.as_deref(), m.author.as_deref(), m.language.as_deref()), (Some("Bieguni"), Some("Olga Tokarczuk"), Some("pl")));
        assert_eq!(mobi_meta(b"short").err(), Some("bad_mobi"));
    }

    #[test]
    fn html_is_cleaned() {
        let dirty = r#"<p onclick="x()">Tekst</p><script>alert(1)</script><a href="javascript:alert(1)">a</a><img src="http://evil/t.png"><iframe src="x"></iframe><a href="ch2.html#x" class="k">b</a><!-- c --><SCRIPT>y</SCRIPT><img src=x onerror=alert(1)>"#;
        let clean = sanitize_html(dirty);
        assert_eq!(clean, r#"<p>Tekst</p><a>a</a><img><a href="ch2.html#x" class="k">b</a><img src="x">"#);
        assert_eq!(decode_text(&encoding_rs::WINDOWS_1250.encode("Zażółć").0), "Zażółć");
    }
}
