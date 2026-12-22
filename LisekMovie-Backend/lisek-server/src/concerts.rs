//! Faza 28: concert libraries.
//!
//! A concert is a video file stored like a film (`media_items`, `item_type`
//! `movie`), so playback, subtitles, audio tracks, progress, permissions,
//! search and the TV channels work unchanged. What makes it a concert is
//! `metadata.concert` (artist, tour, venue, date: from the file name and an
//! NFO, or edited by hand) and these pages: the library grid with an
//! artist filter and the concert's set list (a `.cue` next to the file, or
//! the file's chapters).

use crate::json::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::{AdminUser, AuthUser};
use crate::state::SharedState;

pub const CONCERTS: &str = "concerts";

#[derive(Debug)]
pub struct ConcertError(StatusCode, &'static str);

impl IntoResponse for ConcertError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error_code": self.1 }))).into_response()
    }
}

impl From<lisek_db::DbError> for ConcertError {
    fn from(e: lisek_db::DbError) -> Self {
        tracing::error!(error = %e, "concerts database error");
        ConcertError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

fn not_found() -> ConcertError {
    ConcertError(StatusCode::NOT_FOUND, "not_found")
}

/// The fields of `metadata.concert`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ConcertInfo {
    pub artist: Option<String>,
    pub title: String,
    pub venue: Option<String>,
    /// `YYYY-MM-DD`.
    pub date: Option<String>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ConcertCard {
    pub id: Uuid,
    #[serde(flatten)]
    pub concert: ConcertInfo,
    pub duration_seconds: Option<f64>,
    /// Watched to the end, or how far (0..1).
    pub progress: Option<f64>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ArtistCount {
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ConcertList {
    pub artists: Vec<ArtistCount>,
    pub items: Vec<ConcertCard>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ConcertQuery {
    /// Only this artist (exact, as listed in `artists`).
    pub artist: Option<String>,
    /// `date_desc` (default), `date_asc`, `artist`, `title`, `recent`.
    pub sort: Option<String>,
}


fn info_from(title: &str, value: Option<serde_json::Value>, year: Option<i32>) -> ConcertInfo {
    let mut info: ConcertInfo = value.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    if info.title.trim().is_empty() {
        info.title = title.to_string();
    }
    if info.year.is_none() {
        info.year = info.date.as_deref().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()).or(year);
    }
    info
}

/// The sort key of a concert: its date, else its year.
fn when(info: &ConcertInfo) -> String {
    info.date.clone().unwrap_or_else(|| info.year.map(|y| format!("{y}-00-00")).unwrap_or_default())
}

pub fn sort_cards(cards: &mut [ConcertCard], sort: &str) {
    let fold = |s: &Option<String>| lisek_db::text::fold(s.as_deref().unwrap_or(""));
    match sort {
        "date_asc" => cards.sort_by(|a, b| when(&a.concert).cmp(&when(&b.concert)).then_with(|| a.concert.title.cmp(&b.concert.title))),
        "artist" => cards.sort_by(|a, b| fold(&a.concert.artist).cmp(&fold(&b.concert.artist)).then_with(|| when(&b.concert).cmp(&when(&a.concert)))),
        "title" => cards.sort_by_cached_key(|a| lisek_db::text::fold(&a.concert.title)),
        "recent" => {}
        _ => cards.sort_by(|a, b| when(&b.concert).cmp(&when(&a.concert)).then_with(|| a.concert.title.cmp(&b.concert.title))),
    }
}

async fn concert_library(pool: &lisek_db::PgPool, auth: &AuthUser, library_id: Uuid) -> Result<lisek_core::Library, ConcertError> {
    let library = lisek_db::get_library(pool, library_id).await?.ok_or_else(not_found)?;
    if library.library_type != CONCERTS || !auth.access.allows_library(library_id) {
        return Err(not_found());
    }
    Ok(library)
}

#[utoipa::path(get,path="/api/concerts/{library_id}",tag="media",params(("library_id"=Uuid,Path),ConcertQuery),responses((status=200,body=ConcertList),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn list(auth: AuthUser, State(state): State<SharedState>, Path(library_id): Path<Uuid>, Query(q): Query<ConcertQuery>) -> Result<Json<ConcertList>, ConcertError> {
    let pool = state.pool().ok_or(ConcertError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))?;
    concert_library(&pool, &auth, library_id).await?;
    let rows = lisek_db::concerts::list(&pool, library_id, auth.user.id, &auth.access).await?;
    let all: Vec<ConcertCard> = rows
        .into_iter()
        .map(|(id, title, concert, year, duration, progress)| ConcertCard { id, concert: info_from(&title, concert, year), duration_seconds: duration, progress })
        .collect();
    let mut artists: Vec<ArtistCount> = Vec::new();
    for card in &all {
        let name = card.concert.artist.clone().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        match artists.iter_mut().find(|a| a.name == name) {
            Some(a) => a.count += 1,
            None => artists.push(ArtistCount { name, count: 1 }),
        }
    }
    artists.sort_by_cached_key(|a| lisek_db::text::fold(&a.name));
    let mut items: Vec<ConcertCard> = match q.artist.as_deref().filter(|a| !a.is_empty()) {
        Some(artist) => all.into_iter().filter(|c| c.concert.artist.as_deref() == Some(artist)).collect(),
        None => all,
    };
    sort_cards(&mut items, q.sort.as_deref().unwrap_or("date_desc"));
    Ok(Json(ConcertList { artists, items }))
}

/// One song of the set list.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct SetListEntry {
    pub title: String,
    pub performer: Option<String>,
    pub start_seconds: f64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ConcertDetail {
    #[serde(flatten)]
    pub concert: ConcertInfo,
    /// From a `.cue` next to the file, else the file's chapters.
    pub set_list: Vec<SetListEntry>,
    /// `cue`, `chapters` or `none`.
    pub set_list_source: String,
}

/// The tracks of a cue sheet (`TRACK`, `TITLE`, `PERFORMER`, `INDEX 01
/// mm:ss:ff`). At most 500 tracks; anything else in the file is ignored.
pub fn parse_cue(text: &str) -> Vec<SetListEntry> {
    let mut out: Vec<SetListEntry> = Vec::new();
    let mut current: Option<SetListEntry> = None;
    let unquote = |rest: &str| rest.trim().trim_matches('"').trim().to_string();
    for line in text.lines().take(20_000) {
        let line = line.trim();
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match word.to_ascii_uppercase().as_str() {
            "TRACK" => {
                if let Some(done) = current.take() {
                    out.push(done);
                }
                if out.len() >= 500 {
                    break;
                }
                current = Some(SetListEntry { title: String::new(), performer: None, start_seconds: -1.0 });
            }
            "TITLE" => {
                if let Some(track) = current.as_mut() {
                    track.title = unquote(rest);
                }
            }
            "PERFORMER" => {
                if let Some(track) = current.as_mut() {
                    track.performer = Some(unquote(rest)).filter(|p| !p.is_empty());
                }
            }
            "INDEX" => {
                let mut parts = rest.split_whitespace();
                if let (Some("01"), Some(time), Some(track)) = (parts.next(), parts.next(), current.as_mut()) {
                    let f: Vec<f64> = time.split(':').filter_map(|p| p.parse().ok()).collect();
                    if let [m, s, frames] = f.as_slice() {
                        track.start_seconds = m * 60.0 + s + frames / 75.0;
                    }
                }
            }
            _ => {}
        }
    }
    out.extend(current);
    out.retain(|t| t.start_seconds >= 0.0);
    for (i, t) in out.iter_mut().enumerate() {
        if t.title.is_empty() {
            t.title = format!("{}", i + 1);
        }
    }
    out
}

async fn read_cue(file: &std::path::Path) -> Option<Vec<SetListEntry>> {
    let candidates = [file.with_extension("cue"), file.with_file_name("setlist.cue")];
    for path in candidates {
        let Ok(meta) = tokio::fs::metadata(&path).await else { continue };
        if !meta.is_file() || meta.len() > 512 * 1024 {
            continue;
        }
        let bytes = tokio::fs::read(&path).await.ok()?;
        let list = parse_cue(&String::from_utf8_lossy(&bytes));
        if !list.is_empty() {
            return Some(list);
        }
    }
    None
}

#[utoipa::path(get,path="/api/concerts/items/{item_id}",tag="media",params(("item_id"=Uuid,Path)),responses((status=200,body=ConcertDetail),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn detail(auth: AuthUser, State(state): State<SharedState>, Path(item_id): Path<Uuid>) -> Result<Json<ConcertDetail>, ConcertError> {
    let pool = state.pool().ok_or(ConcertError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))?;
    let row = lisek_db::concerts::item(&pool, item_id).await?;
    let Some((library_id, title, concert, year, file_path)) = row else { return Err(not_found()) };
    concert_library(&pool, &auth, library_id).await?;
    if !auth.can_see(&pool, item_id).await.unwrap_or(false) {
        return Err(not_found());
    }
    let (set_list, source) = match file_path.as_deref() {
        Some(path) => match read_cue(std::path::Path::new(path)).await {
            Some(list) => (list, "cue"),
            None => {
                let chapters = lisek_db::concerts::chapters(&pool, item_id).await?;
                let list: Vec<SetListEntry> = chapters
                    .into_iter()
                    .enumerate()
                    .map(|(i, (t, start))| SetListEntry { title: t.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| format!("{}", i + 1)), performer: None, start_seconds: start })
                    .collect();
                if list.len() > 1 { (list, "chapters") } else { (Vec::new(), "none") }
            }
        },
        None => (Vec::new(), "none"),
    };
    Ok(Json(ConcertDetail { concert: info_from(&title, concert, year), set_list, set_list_source: source.into() }))
}

fn clean_text(value: Option<String>, max: usize) -> Result<Option<String>, ConcertError> {
    let text = value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if text.as_ref().is_some_and(|t| t.chars().count() > max) {
        return Err(ConcertError(StatusCode::BAD_REQUEST, "invalid_concert"));
    }
    Ok(text)
}

pub fn clean_info(info: ConcertInfo) -> Result<ConcertInfo, ConcertError> {
    let title = info.title.trim().to_string();
    if title.is_empty() || title.chars().count() > 300 {
        return Err(ConcertError(StatusCode::BAD_REQUEST, "invalid_concert"));
    }
    let date = clean_text(info.date, 10)?;
    if let Some(d) = &date
        && chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err()
    {
        return Err(ConcertError(StatusCode::BAD_REQUEST, "invalid_concert"));
    }
    let year = match (&date, info.year) {
        (Some(d), _) => d[..4].parse().ok(),
        (None, Some(y)) if (1900..=2200).contains(&y) => Some(y),
        (None, Some(_)) => return Err(ConcertError(StatusCode::BAD_REQUEST, "invalid_concert")),
        (None, None) => None,
    };
    Ok(ConcertInfo {
        artist: clean_text(info.artist, 300)?,
        title,
        venue: clean_text(info.venue, 300)?,
        date,
        year,
        genre: clean_text(info.genre, 100)?,
        description: clean_text(info.description, 10_000)?,
    })
}

/// Edits a concert by hand. Its fields (and the title) are then kept by
/// every later scan.
#[utoipa::path(put,path="/api/admin/concerts/items/{item_id}",tag="admin",params(("item_id"=Uuid,Path)),request_body=ConcertInfo,responses((status=200,body=ConcertInfo),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn edit(_admin: AdminUser, State(state): State<SharedState>, Path(item_id): Path<Uuid>, Json(body): Json<ConcertInfo>) -> Result<Json<ConcertInfo>, ConcertError> {
    let pool = state.pool().ok_or(ConcertError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))?;
    let info = clean_info(body)?;
    let title = match &info.artist {
        Some(artist) => format!("{artist} – {}", info.title),
        None => info.title.clone(),
    };
    let done = lisek_db::concerts::save(&pool, item_id, &title, &serde_json::to_value(&info).unwrap_or_default(), info.year, info.description.as_deref()).await?;
    if !done {
        return Err(not_found());
    }
    Ok(Json(info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cue_sheet_gives_the_set_list() {
        let cue = "PERFORMER \"Kult\"\nTITLE \"Live\"\nFILE \"koncert.mkv\" BINARY\n  TRACK 01 AUDIO\n    TITLE \"Arahja\"\n    PERFORMER \"Kult\"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    TITLE \"Polska\"\n    INDEX 00 04:10:00\n    INDEX 01 04:12:37\n  TRACK 03 AUDIO\n    INDEX 01 10:00:00\n";
        let list = parse_cue(cue);
        assert_eq!(list.len(), 3);
        assert_eq!((list[0].title.as_str(), list[0].performer.as_deref(), list[0].start_seconds), ("Arahja", Some("Kult"), 0.0));
        assert!((list[1].start_seconds - (252.0 + 37.0 / 75.0)).abs() < 1e-9);
        assert_eq!(list[2].title, "3", "an untitled track gets its number");
        assert!(parse_cue("garbage\nINDEX 01 xx").is_empty());
    }

    fn card(title: &str, artist: &str, date: Option<&str>, year: Option<i32>) -> ConcertCard {
        ConcertCard {
            id: Uuid::new_v4(),
            concert: ConcertInfo { artist: Some(artist.into()), title: title.into(), date: date.map(String::from), year, ..ConcertInfo::default() },
            duration_seconds: None,
            progress: None,
        }
    }

    #[test]
    fn concerts_sort_by_date_then_year_and_by_artist_ignoring_accents() {
        let mut cards = vec![card("A", "Zenek", Some("2019-07-14"), None), card("B", "Łzy", None, Some(2021)), card("C", "abba", Some("2018-01-01"), None)];
        sort_cards(&mut cards, "date_desc");
        assert_eq!(cards.iter().map(|c| c.concert.title.as_str()).collect::<String>(), "BAC");
        sort_cards(&mut cards, "date_asc");
        assert_eq!(cards.iter().map(|c| c.concert.title.as_str()).collect::<String>(), "CAB");
        sort_cards(&mut cards, "artist");
        assert_eq!(cards.iter().map(|c| c.concert.title.as_str()).collect::<String>(), "CBA", "abba, Łzy, Zenek");
    }

    #[test]
    fn edits_are_checked() {
        let ok = clean_info(ConcertInfo { title: " Live ".into(), date: Some("2019-07-14".into()), artist: Some(" ".into()), ..ConcertInfo::default() }).unwrap();
        assert_eq!((ok.title.as_str(), ok.year, ok.artist), ("Live", Some(2019), None));
        assert!(clean_info(ConcertInfo { title: "".into(), ..ConcertInfo::default() }).is_err());
        assert!(clean_info(ConcertInfo { title: "x".into(), date: Some("2019-13-01".into()), ..ConcertInfo::default() }).is_err());
        assert!(clean_info(ConcertInfo { title: "x".into(), year: Some(12), ..ConcertInfo::default() }).is_err());
    }
}
