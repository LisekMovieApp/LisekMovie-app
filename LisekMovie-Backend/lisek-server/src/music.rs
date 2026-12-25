//! Faza 28: music libraries.
//!
//! The scanner walks the library's folders for audio files, reads their
//! tags with ffprobe (files whose size and time did not change reuse the
//! stored tags), and groups them into album artists, albums and tracks:
//! discs of one album (tags, or `CD1`/`Disc 2` folders) stay one album,
//! and an album whose tracks have different artists and no album artist
//! becomes a "Various Artists" compilation. Files without tags fall back
//! to their names and folders (`Artist/Album (2019)/01 - Title.mp3`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::json::Json;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use lisek_db::music::{self as db, AlbumCover, TrackInput};
use lisek_db::text::fold;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::audio_meta::{self, AudioMeta, leading_number, year_of};
use crate::auth::AuthUser;
use crate::scan_jobs::Progress;
use crate::state::SharedState;

pub const MUSIC: &str = "music";
pub const VARIOUS_ARTISTS: &str = "Various Artists";
pub const UNKNOWN_ARTIST: &str = "Nieznany wykonawca";
pub const UNKNOWN_ALBUM: &str = "Nieznany album";

// Grouping -----------------------------------------------------------------

/// A disc folder ("CD1", "Disc 2", "Płyta 3") and its number.
fn disc_folder(name: &str) -> Option<i32> {
    let lower = fold(name.trim());
    for prefix in ["cd", "disc", "disk", "dysk", "plyta"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let rest = rest.trim_start_matches([' ', '-', '_', '.']);
            if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                return rest.parse().ok();
            }
        }
    }
    None
}

/// "Album (Disc 2)" / "Album CD2" → ("Album", Some(2)).
fn strip_disc(title: &str) -> (String, Option<i32>) {
    let trimmed = title.trim();
    let open = trimmed.rfind(['(', '[']);
    if let Some(open) = open
        && (trimmed.ends_with(')') || trimmed.ends_with(']'))
        && let Some(n) = disc_folder(&trimmed[open + 1..trimmed.len() - 1])
    {
        return (trimmed[..open].trim().to_string(), Some(n));
    }
    if let Some(space) = trimmed.rfind(' ')
        && let Some(n) = disc_folder(&trimmed[space + 1..])
        && space > 0
    {
        return (trimmed[..space].trim_end_matches([' ', '-']).to_string(), Some(n));
    }
    (trimmed.to_string(), None)
}

/// A folder name "Artist - Album (2019)" → (artist, album, year).
fn split_folder(name: &str) -> (Option<String>, String, Option<i32>) {
    let mut rest = name.trim().to_string();
    let mut year = None;
    if let Some(open) = rest.rfind(['(', '['])
        && let Some(y) = year_of(&rest[open + 1..])
        && rest[open + 1..].trim_end_matches([')', ']']).trim().len() == 4
    {
        year = Some(y);
        rest = rest[..open].trim().to_string();
    }
    match rest.split_once(" - ") {
        Some((artist, album)) if !artist.trim().is_empty() && !album.trim().is_empty() => (Some(artist.trim().to_string()), album.trim().to_string(), year),
        _ => (None, rest, year),
    }
}

/// A file name "01 - Artist - Title" / "01. Title" → (track, artist, title).
fn split_file_name(stem: &str) -> (Option<i32>, Option<String>, String) {
    let stem = stem.replace('_', " ");
    let digits: String = stem.chars().take_while(|c| c.is_ascii_digit()).collect();
    let (track, rest) = if !digits.is_empty() && digits.len() <= 3 && stem.len() > digits.len() {
        (digits.parse().ok(), stem[digits.len()..].trim_start_matches([' ', '-', '.', ')']).to_string())
    } else {
        (None, stem.clone())
    };
    match rest.split_once(" - ") {
        Some((artist, title)) if !artist.trim().is_empty() && !title.trim().is_empty() => (track, Some(artist.trim().to_string()), title.trim().to_string()),
        _ => (track, None, if rest.trim().is_empty() { stem.trim().to_string() } else { rest.trim().to_string() }),
    }
}

fn name_of(path: Option<&Path>) -> Option<String> {
    path.and_then(|p| p.file_name()).and_then(|n| n.to_str()).map(str::to_string)
}

/// One scanned file before grouping.
#[derive(Debug, Clone)]
pub struct FileFacts {
    pub path: PathBuf,
    pub meta: AudioMeta,
    pub size: Option<i64>,
    pub mtime: Option<i64>,
}

/// A grouped track plus the folder its album lives in (for the cover).
#[derive(Debug, Clone)]
pub struct Grouped {
    pub track: TrackInput,
    pub album_dir: PathBuf,
}

/// Turns tags (or names) into tracks of albums of album artists.
pub fn group(files: Vec<FileFacts>) -> Vec<Grouped> {
    struct Draft {
        grouped: Grouped,
        album_artist_tag: Option<String>,
        compilation_tag: bool,
    }
    let mut drafts: Vec<Draft> = Vec::with_capacity(files.len());
    for file in files {
        let meta = &file.meta;
        let parent = file.path.parent();
        let parent_name = name_of(parent).unwrap_or_default();
        // A disc folder belongs to the album folder above it.
        let (album_dir, folder_disc) = match disc_folder(&parent_name) {
            Some(n) => (parent.and_then(Path::parent).unwrap_or(Path::new("")).to_path_buf(), Some(n)),
            None => (parent.unwrap_or(Path::new("")).to_path_buf(), None),
        };
        let (folder_artist, folder_album, folder_year) = split_folder(&name_of(Some(&album_dir)).unwrap_or_default());
        let artist_dir = name_of(album_dir.parent());
        let stem = file.path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let (file_track, file_artist, file_title) = split_file_name(stem);

        let (album, title_disc) = strip_disc(meta.tag(&["album"]).unwrap_or(&folder_album));
        let album = if album.is_empty() { UNKNOWN_ALBUM.to_string() } else { album };
        let artist = meta
            .tag(&["artist", "performer", "album_artist", "albumartist", "album artist"])
            .map(str::to_string)
            .or(file_artist)
            .or(folder_artist.clone())
            .or(artist_dir.clone())
            .unwrap_or_else(|| UNKNOWN_ARTIST.to_string());
        let album_artist_tag = meta.tag(&["album_artist", "albumartist", "album artist"]).map(str::to_string);
        let compilation_tag = meta.tag(&["compilation", "cpil"]).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let disc = meta.tag(&["disc", "discnumber", "disk"]).and_then(leading_number).or(folder_disc).or(title_disc).unwrap_or(1);
        let lyrics = meta
            .tags
            .iter()
            .find(|(k, v)| (k.as_str() == "lyrics" || k.starts_with("lyrics-") || k.as_str() == "unsyncedlyrics" || k.as_str() == "uslt") && !v.trim().is_empty())
            .map(|(_, v)| v.clone());
        let lrc = file.path.with_extension("lrc");
        let track = TrackInput {
            file_path: file.path.to_string_lossy().into_owned(),
            file_size: file.size,
            file_mtime: file.mtime,
            tags: serde_json::to_value(meta).unwrap_or_default(),
            album_artist: String::new(),
            album,
            compilation: false,
            artist,
            title: meta.tag(&["title"]).map(str::to_string).unwrap_or(file_title),
            track_number: meta.tag(&["track", "tracknumber"]).and_then(leading_number).or(file_track),
            disc_number: disc,
            year: meta.tag(&["date", "year", "originaldate", "tdrc", "tyer"]).and_then(year_of).or(folder_year),
            genre: meta.tag(&["genre"]).map(|g| g.split(['\0', ';']).next().unwrap_or(g).trim().to_string()).filter(|g| !g.is_empty()),
            duration_seconds: meta.duration,
            codec: meta.codec.clone(),
            bitrate_kbps: meta.bitrate_kbps,
            sample_rate: meta.sample_rate,
            channels: meta.channels,
            has_picture: meta.has_picture,
            lyrics,
            lyrics_path: lrc.is_file().then(|| lrc.to_string_lossy().into_owned()),
        };
        drafts.push(Draft { grouped: Grouped { track, album_dir }, album_artist_tag, compilation_tag });
    }

    // Album artist per album: the tag if any track has it; several track
    // artists (or the compilation flag) without it → Various Artists.
    let mut groups: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (i, d) in drafts.iter().enumerate() {
        groups.entry((d.grouped.album_dir.to_string_lossy().into_owned(), fold(&d.grouped.track.album))).or_default().push(i);
    }
    for indexes in groups.values() {
        let tag = indexes.iter().find_map(|&i| drafts[i].album_artist_tag.clone());
        let mut artists: Vec<String> = indexes.iter().map(|&i| fold(&drafts[i].grouped.track.artist)).collect();
        artists.sort();
        artists.dedup();
        let compilation_flag = indexes.iter().any(|&i| drafts[i].compilation_tag);
        let (album_artist, compilation) = match tag {
            Some(tag) => {
                let various = fold(&tag) == fold(VARIOUS_ARTISTS) || fold(&tag) == "va" || fold(&tag) == "rozni wykonawcy";
                (if various { VARIOUS_ARTISTS.to_string() } else { tag }, various || compilation_flag)
            }
            None if compilation_flag || artists.len() > 1 => (VARIOUS_ARTISTS.to_string(), true),
            None => (drafts[indexes[0]].grouped.track.artist.clone(), false),
        };
        for &i in indexes {
            drafts[i].grouped.track.album_artist = album_artist.clone();
            drafts[i].grouped.track.compilation = compilation;
        }
    }
    drafts.into_iter().map(|d| d.grouped).collect()
}

/// A cover per album: a picture in the album (or disc) folder, else the
/// first track with an embedded picture.
pub fn covers(tracks: &[Grouped]) -> HashMap<(String, String), AlbumCover> {
    let mut out: HashMap<(String, String), AlbumCover> = HashMap::new();
    let mut folders_checked: HashMap<PathBuf, Option<PathBuf>> = HashMap::new();
    for g in tracks {
        let key = (fold(&g.track.album_artist), fold(&g.track.album));
        if out.get(&key).is_some_and(|c| !c.embedded) {
            continue;
        }
        let track_dir = Path::new(&g.track.file_path).parent().map(Path::to_path_buf).unwrap_or_default();
        let mut found = None;
        for dir in [&g.album_dir, &track_dir] {
            let cover = folders_checked.entry(dir.clone()).or_insert_with(|| audio_meta::folder_cover(dir)).clone();
            if cover.is_some() {
                found = cover;
                break;
            }
        }
        match found {
            Some(path) => {
                out.insert(key, AlbumCover { path: path.to_string_lossy().into_owned(), embedded: false });
            }
            None if g.track.has_picture && !out.contains_key(&key) => {
                out.insert(key, AlbumCover { path: g.track.file_path.clone(), embedded: true });
            }
            None => {}
        }
    }
    out
}

/// Audio files of a music library (audiobook containers excluded).
const MUSIC_EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "wav", "wma", "alac", "aif", "aiff", "ape", "wv", "dsf", "dff", "mka"];

/// Scans a music library.
pub(crate) async fn scan(progress: &mut Progress<'_>, library: &lisek_core::Library) -> Result<(), String> {
    let pool = progress.pool.clone();
    let settings = lisek_db::playback::settings(&pool).await.map_err(|e| e.to_string())?;
    progress.phase("walking", 0).await;
    let roots = library.root_paths.clone();
    let files = tokio::task::spawn_blocking(move || lisek_library::scanner::walk_files(&roots, MUSIC_EXTENSIONS, false, |_| {}))
        .await
        .map_err(|_| "scan_task_failed")?;
    let stored = db::stored_tracks(&pool, library.id).await.map_err(|e| e.to_string())?;
    progress.phase("probing", files.len()).await;
    let probed = probe_all(progress, &files, &settings, |path, size, mtime| {
        stored
            .get(path)
            .filter(|s| s.file_size == size && s.file_mtime == mtime)
            .and_then(|s| serde_json::from_value::<AudioMeta>(s.tags.clone()).ok())
    })
    .await;
    // Saving replaces the whole library: a scan stopped before it changes nothing.
    progress.go_on()?;
    progress.phase("saving", probed.len()).await;
    let grouped = group(probed);
    let covers = tokio::task::block_in_place(|| covers(&grouped));
    let tracks: Vec<TrackInput> = grouped.into_iter().map(|g| g.track).collect();
    db::persist(&pool, library.id, &tracks, &covers).await.map_err(|e| e.to_string())?;
    progress.tick(tracks.len()).await;
    Ok(())
}

/// ffprobe for every file (four at a time) unless `reuse` gives stored
/// facts. Files ffprobe cannot read are skipped.
pub(crate) async fn probe_all(
    progress: &mut Progress<'_>,
    files: &[lisek_library::scanner::ScannedFile],
    settings: &lisek_core::playback_settings::PlaybackSettings,
    reuse: impl Fn(&str, Option<i64>, Option<i64>) -> Option<AudioMeta>,
) -> Vec<FileFacts> {
    let mut out = Vec::with_capacity(files.len());
    let mut pending = tokio::task::JoinSet::new();
    let mut done = 0;
    for file in files {
        if progress.stopped() {
            break;
        }
        let (size, mtime) = audio_meta::stamp(file);
        let path_text = file.path.to_string_lossy();
        if let Some(meta) = reuse(&path_text, size, mtime) {
            out.push(FileFacts { path: file.path.clone(), meta, size, mtime });
            done += 1;
            continue;
        }
        let path = file.path.clone();
        let settings = settings.clone();
        pending.spawn(async move {
            let meta = audio_meta::probe(&path, &settings).await;
            (path, meta, size, mtime)
        });
        while pending.len() >= 4 {
            if let Some(Ok(result)) = pending.join_next().await {
                done += 1;
                push_probe(&mut out, result);
                progress.tick(done).await;
            }
        }
    }
    while let Some(result) = pending.join_next().await {
        if let Ok(result) = result {
            done += 1;
            push_probe(&mut out, result);
            progress.tick(done).await;
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn push_probe(out: &mut Vec<FileFacts>, (path, meta, size, mtime): (PathBuf, Result<AudioMeta, String>, Option<i64>, Option<i64>)) {
    match meta {
        Ok(meta) => out.push(FileFacts { path, meta, size, mtime }),
        Err(err) => tracing::warn!(path = %path.display(), %err, "audio file skipped"),
    }
}

// API ----------------------------------------------------------------------

#[derive(Debug)]
pub struct MusicError(StatusCode, &'static str);

impl IntoResponse for MusicError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error_code": self.1 }))).into_response()
    }
}

impl From<lisek_db::DbError> for MusicError {
    fn from(e: lisek_db::DbError) -> Self {
        tracing::error!(error = %e, "music database error");
        MusicError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

fn not_found() -> MusicError {
    MusicError(StatusCode::NOT_FOUND, "not_found")
}

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, MusicError> {
    state.pool().ok_or(MusicError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

/// The library, when it is a music library the account may open.
async fn music_library(pool: &lisek_db::PgPool, auth: &AuthUser, library_id: Uuid) -> Result<(), MusicError> {
    let library = lisek_db::get_library(pool, library_id).await?.ok_or_else(not_found)?;
    if library.library_type != MUSIC || !auth.access.allows_library(library_id) {
        return Err(not_found());
    }
    Ok(())
}

fn allowed(auth: &AuthUser, library_id: Uuid) -> Result<(), MusicError> {
    if auth.access.allows_library(library_id) { Ok(()) } else { Err(not_found()) }
}

/// The account's music libraries (`None`: every library).
fn library_filter(auth: &AuthUser) -> Option<Vec<Uuid>> {
    auth.access.binds().0.map(<[Uuid]>::to_vec)
}

fn text(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).map(|v| v.chars().take(200).collect())
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ListQuery {
    pub q: Option<String>,
    pub artist: Option<Uuid>,
    pub genre: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub liked: Option<bool>,
}

#[utoipa::path(get,path="/api/music/{library_id}/artists",tag="music",params(("library_id"=Uuid,Path),ListQuery),responses((status=200,body=Vec<db::ArtistRow>),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn artists(auth: AuthUser, State(state): State<SharedState>, UrlPath(library_id): UrlPath<Uuid>, Query(q): Query<ListQuery>) -> Result<Json<Vec<db::ArtistRow>>, MusicError> {
    let pool = pool(&state)?;
    music_library(&pool, &auth, library_id).await?;
    Ok(Json(db::artists(&pool, library_id, text(q.q).as_deref()).await?))
}

#[utoipa::path(get,path="/api/music/{library_id}/albums",tag="music",params(("library_id"=Uuid,Path),ListQuery),responses((status=200,body=Vec<db::AlbumRow>),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn albums(auth: AuthUser, State(state): State<SharedState>, UrlPath(library_id): UrlPath<Uuid>, Query(q): Query<ListQuery>) -> Result<Json<Vec<db::AlbumRow>>, MusicError> {
    let pool = pool(&state)?;
    music_library(&pool, &auth, library_id).await?;
    let limit = q.limit.unwrap_or(500).clamp(1, 2000);
    Ok(Json(db::albums(&pool, library_id, q.artist, text(q.genre).as_deref(), text(q.q).as_deref(), q.sort.as_deref().unwrap_or("title"), limit).await?))
}

/// A track as the player and lists need it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Track {
    #[serde(flatten)]
    pub row: db::TrackRow,
    /// Browsers play the file as it is. `false`: the stream is converted by
    /// ffmpeg and seeking asks again with `?start=`; `?convert=true` asks for
    /// that where the client does not play a native one.
    pub native: bool,
}

pub(crate) fn tracks_of(rows: Vec<db::TrackRow>) -> Vec<Track> {
    rows.into_iter()
        .map(|row| {
            let native = audio_meta::browser_native(Path::new(&row.file_path), row.codec.as_deref());
            Track { row, native }
        })
        .collect()
}

#[utoipa::path(get,path="/api/music/{library_id}/tracks",tag="music",params(("library_id"=Uuid,Path),ListQuery),responses((status=200,body=Vec<Track>),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn tracks(auth: AuthUser, State(state): State<SharedState>, UrlPath(library_id): UrlPath<Uuid>, Query(q): Query<ListQuery>) -> Result<Json<Vec<Track>>, MusicError> {
    let pool = pool(&state)?;
    music_library(&pool, &auth, library_id).await?;
    let rows = db::tracks(
        &pool,
        auth.user.id,
        Some(library_id),
        None,
        text(q.q).as_deref(),
        text(q.genre).as_deref(),
        q.liked.unwrap_or(false),
        q.sort.as_deref().unwrap_or("title"),
        q.limit.unwrap_or(500).clamp(1, 5000),
        q.offset.unwrap_or(0).max(0),
    )
    .await?;
    Ok(Json(tracks_of(rows)))
}

#[utoipa::path(get,path="/api/music/{library_id}/genres",tag="music",params(("library_id"=Uuid,Path)),responses((status=200,body=Vec<db::GenreRow>),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn genres(auth: AuthUser, State(state): State<SharedState>, UrlPath(library_id): UrlPath<Uuid>) -> Result<Json<Vec<db::GenreRow>>, MusicError> {
    let pool = pool(&state)?;
    music_library(&pool, &auth, library_id).await?;
    Ok(Json(db::genres(&pool, library_id).await?))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AlbumDetail {
    pub album: db::AlbumRow,
    pub tracks: Vec<Track>,
}

#[utoipa::path(get,path="/api/music/albums/{album_id}",tag="music",params(("album_id"=Uuid,Path)),responses((status=200,body=AlbumDetail),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn album(auth: AuthUser, State(state): State<SharedState>, UrlPath(album_id): UrlPath<Uuid>) -> Result<Json<AlbumDetail>, MusicError> {
    let pool = pool(&state)?;
    let album = db::album(&pool, album_id).await?.ok_or_else(not_found)?;
    allowed(&auth, album.library_id)?;
    let tracks = tracks_of(db::album_tracks(&pool, auth.user.id, album_id).await?);
    Ok(Json(AlbumDetail { album, tracks }))
}

#[utoipa::path(get,path="/api/music/albums/{album_id}/cover",tag="music",params(("album_id"=Uuid,Path)),responses((status=200,description="Picture"),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn cover(auth: AuthUser, State(state): State<SharedState>, UrlPath(album_id): UrlPath<Uuid>) -> Result<Response, MusicError> {
    let pool = pool(&state)?;
    let (library_id, path, embedded) = db::album_cover(&pool, album_id).await?.ok_or_else(not_found)?;
    allowed(&auth, library_id)?;
    cover_picture(&pool, path, embedded).await
}

/// The cover found by the scan (Faza 52: also for the bot API and the
/// notifications, which check access themselves).
async fn cover_picture(pool: &lisek_db::PgPool, path: Option<String>, embedded: bool) -> Result<Response, MusicError> {
    let path = PathBuf::from(path.ok_or_else(not_found)?);
    let bytes = if embedded {
        let settings = lisek_db::playback::settings(pool).await?;
        audio_meta::embedded_picture(&path, &settings).await
    } else {
        audio_meta::picture_file(&path).await
    };
    Ok(audio_meta::picture_response(bytes.ok_or_else(not_found)?))
}

/// An album's cover; the caller has checked access.
pub(crate) async fn picture(pool: &lisek_db::PgPool, album_id: Uuid) -> Option<Response> {
    let (_, path, embedded) = db::album_cover(pool, album_id).await.ok()??;
    cover_picture(pool, path, embedded).await.ok()
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ArtistDetail {
    pub id: Uuid,
    pub library_id: Uuid,
    pub name: String,
    pub albums: Vec<db::AlbumRow>,
    /// Albums of other artists (compilations) with tracks by this one.
    pub appears_on: Vec<db::AlbumRow>,
    pub top_tracks: Vec<Track>,
}

#[utoipa::path(get,path="/api/music/artists/{artist_id}",tag="music",params(("artist_id"=Uuid,Path)),responses((status=200,body=ArtistDetail),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn artist(auth: AuthUser, State(state): State<SharedState>, UrlPath(artist_id): UrlPath<Uuid>) -> Result<Json<ArtistDetail>, MusicError> {
    let pool = pool(&state)?;
    let (library_id, name) = db::artist(&pool, artist_id).await?.ok_or_else(not_found)?;
    allowed(&auth, library_id)?;
    let albums = db::albums(&pool, library_id, Some(artist_id), None, None, "year", 500).await?;
    let appears_on = db::appears_on(&pool, artist_id).await?;
    let mut top: Vec<db::TrackRow> = Vec::new();
    for a in albums.iter().take(20) {
        top.extend(db::album_tracks(&pool, auth.user.id, a.id).await?);
    }
    top.retain(|t| t.artist_id == artist_id);
    top.sort_by_key(|t| !t.liked);
    top.truncate(10);
    Ok(Json(ArtistDetail { id: artist_id, library_id, name, albums, appears_on, top_tracks: tracks_of(top) }))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct StreamQuery {
    /// Seconds to start from (converted streams only).
    pub start: Option<f64>,
    /// `true`: converted to MP3 also when the track is `native`, for a
    /// client that does not play its format (Ogg on an iPhone).
    #[serde(default)]
    pub convert: bool,
}

#[utoipa::path(get,path="/api/music/tracks/{track_id}/stream",tag="music",params(("track_id"=Uuid,Path),StreamQuery),responses((status=200,description="Audio"),(status=206,description="Partial audio"),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn stream(auth: AuthUser, State(state): State<SharedState>, UrlPath(track_id): UrlPath<Uuid>, Query(q): Query<StreamQuery>, headers: HeaderMap) -> Result<Response, MusicError> {
    let pool = pool(&state)?;
    let (library_id, path, codec, _, _) = db::track_file(&pool, track_id).await?.ok_or_else(not_found)?;
    allowed(&auth, library_id)?;
    let path = PathBuf::from(path);
    if !q.convert && audio_meta::browser_native(&path, codec.as_deref()) {
        return Ok(audio_meta::serve_file(&path, &headers, audio_meta::content_type(&path), audio_meta::Disposition::Unset).await);
    }
    let settings = lisek_db::playback::settings(&pool).await?;
    Ok(audio_meta::transcode(&path, q.start.unwrap_or(0.0).clamp(0.0, 86_400.0), &settings))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Lyrics {
    /// `lrc` (timed lines) or `plain`.
    pub kind: String,
    pub text: String,
}

/// Whether a text is an LRC file (`[mm:ss.xx]` lines).
pub fn is_lrc(text: &str) -> bool {
    text.lines().filter(|l| !l.trim().is_empty()).take(20).any(|l| {
        let l = l.trim_start();
        l.starts_with('[') && l.as_bytes().get(1).is_some_and(u8::is_ascii_digit) && l.contains(':') && l.contains(']')
    })
}

#[utoipa::path(get,path="/api/music/tracks/{track_id}/lyrics",tag="music",params(("track_id"=Uuid,Path)),responses((status=200,body=Lyrics),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn lyrics(auth: AuthUser, State(state): State<SharedState>, UrlPath(track_id): UrlPath<Uuid>) -> Result<Json<Lyrics>, MusicError> {
    let pool = pool(&state)?;
    let (library_id, _, _, tag, file) = db::track_file(&pool, track_id).await?.ok_or_else(not_found)?;
    allowed(&auth, library_id)?;
    let from_file = match file {
        Some(path) => match tokio::fs::metadata(&path).await {
            Ok(meta) if meta.len() <= 512 * 1024 => tokio::fs::read(&path).await.ok().map(|b| String::from_utf8_lossy(&b).into_owned()),
            _ => None,
        },
        None => None,
    };
    let text = from_file.or(tag).filter(|t| !t.trim().is_empty()).ok_or_else(not_found)?;
    Ok(Json(Lyrics { kind: if is_lrc(&text) { "lrc" } else { "plain" }.into(), text }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct LikeRequest {
    pub liked: bool,
}

async fn visible_track(pool: &lisek_db::PgPool, auth: &AuthUser, track_id: Uuid) -> Result<(), MusicError> {
    let (library_id, ..) = db::track_file(pool, track_id).await?.ok_or_else(not_found)?;
    allowed(auth, library_id)
}

#[utoipa::path(put,path="/api/music/tracks/{track_id}/like",tag="music",params(("track_id"=Uuid,Path)),request_body=LikeRequest,responses((status=204),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn like(auth: AuthUser, State(state): State<SharedState>, UrlPath(track_id): UrlPath<Uuid>, Json(body): Json<LikeRequest>) -> Result<StatusCode, MusicError> {
    let pool = pool(&state)?;
    visible_track(&pool, &auth, track_id).await?;
    db::set_like(&pool, auth.user.id, track_id, body.liked).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/music/liked",tag="music",responses((status=200,body=Vec<Track>),(status=401)),security(("lisek_auth"=[])))]
pub async fn liked(auth: AuthUser, State(state): State<SharedState>) -> Result<Json<Vec<Track>>, MusicError> {
    let pool = pool(&state)?;
    let libraries = library_filter(&auth);
    Ok(Json(tracks_of(db::tracks(&pool, auth.user.id, None, libraries.as_deref(), None, None, true, "liked", 5000, 0).await?)))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct TrackIds {
    pub track_ids: Vec<Uuid>,
}

/// The tracks of a saved queue, in order; tracks gone or not visible are
/// left out.
#[utoipa::path(post,path="/api/music/tracks/lookup",tag="music",request_body=TrackIds,responses((status=200,body=Vec<Track>),(status=401)),security(("lisek_auth"=[])))]
pub async fn lookup(auth: AuthUser, State(state): State<SharedState>, Json(body): Json<TrackIds>) -> Result<Json<Vec<Track>>, MusicError> {
    let pool = pool(&state)?;
    let ids: Vec<Uuid> = body.track_ids.into_iter().take(5000).collect();
    let mut rows = db::tracks_by_ids(&pool, auth.user.id, &ids).await?;
    rows.retain(|r| auth.access.allows_library(r.library_id));
    Ok(Json(tracks_of(rows)))
}

#[utoipa::path(get,path="/api/music/playlists",tag="music",responses((status=200,body=Vec<db::PlaylistRow>),(status=401)),security(("lisek_auth"=[])))]
pub async fn playlists(auth: AuthUser, State(state): State<SharedState>) -> Result<Json<Vec<db::PlaylistRow>>, MusicError> {
    let pool = pool(&state)?;
    Ok(Json(db::playlists(&pool, auth.user.id).await?))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct PlaylistRequest {
    pub name: Option<String>,
    pub track_ids: Option<Vec<Uuid>>,
}

fn playlist_name(name: Option<&str>) -> Result<Option<String>, MusicError> {
    match name.map(|n| n.split_whitespace().collect::<Vec<_>>().join(" ")) {
        None => Ok(None),
        Some(n) if n.is_empty() || n.chars().count() > 100 => Err(MusicError(StatusCode::BAD_REQUEST, "invalid_playlist_name")),
        Some(n) => Ok(Some(n)),
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlaylistCreated {
    pub id: Uuid,
}

#[utoipa::path(post,path="/api/music/playlists",tag="music",request_body=PlaylistRequest,responses((status=201,body=PlaylistCreated),(status=400),(status=401)),security(("lisek_auth"=[])))]
pub async fn create_playlist(auth: AuthUser, State(state): State<SharedState>, Json(body): Json<PlaylistRequest>) -> Result<(StatusCode, Json<PlaylistCreated>), MusicError> {
    let pool = pool(&state)?;
    let name = playlist_name(body.name.as_deref())?.ok_or(MusicError(StatusCode::BAD_REQUEST, "invalid_playlist_name"))?;
    if db::playlists(&pool, auth.user.id).await?.len() >= 500 {
        return Err(MusicError(StatusCode::BAD_REQUEST, "too_many_playlists"));
    }
    let id = db::create_playlist(&pool, auth.user.id, &name).await?;
    if let Some(ids) = body.track_ids {
        db::append_to_playlist(&pool, auth.user.id, id, &ids).await?;
    }
    Ok((StatusCode::CREATED, Json(PlaylistCreated { id })))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlaylistDetail {
    pub id: Uuid,
    pub name: String,
    pub tracks: Vec<Track>,
}

#[utoipa::path(get,path="/api/music/playlists/{playlist_id}",tag="music",params(("playlist_id"=Uuid,Path)),responses((status=200,body=PlaylistDetail),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn playlist(auth: AuthUser, State(state): State<SharedState>, UrlPath(id): UrlPath<Uuid>) -> Result<Json<PlaylistDetail>, MusicError> {
    let pool = pool(&state)?;
    let (name, ids) = db::playlist(&pool, auth.user.id, id).await?.ok_or_else(not_found)?;
    let mut rows = db::tracks_by_ids(&pool, auth.user.id, &ids).await?;
    rows.retain(|r| auth.access.allows_library(r.library_id));
    Ok(Json(PlaylistDetail { id, name, tracks: tracks_of(rows) }))
}

#[utoipa::path(put,path="/api/music/playlists/{playlist_id}",tag="music",params(("playlist_id"=Uuid,Path)),request_body=PlaylistRequest,responses((status=204),(status=400),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn update_playlist(auth: AuthUser, State(state): State<SharedState>, UrlPath(id): UrlPath<Uuid>, Json(body): Json<PlaylistRequest>) -> Result<StatusCode, MusicError> {
    let pool = pool(&state)?;
    let name = playlist_name(body.name.as_deref())?;
    let ids = body.track_ids.map(|mut ids| {
        ids.truncate(5000);
        ids
    });
    if !db::update_playlist(&pool, auth.user.id, id, name.as_deref(), ids.as_deref()).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/music/playlists/{playlist_id}/tracks",tag="music",params(("playlist_id"=Uuid,Path)),request_body=TrackIds,responses((status=204),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn add_to_playlist(auth: AuthUser, State(state): State<SharedState>, UrlPath(id): UrlPath<Uuid>, Json(body): Json<TrackIds>) -> Result<StatusCode, MusicError> {
    let pool = pool(&state)?;
    if !db::append_to_playlist(&pool, auth.user.id, id, &body.track_ids).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/music/playlists/{playlist_id}",tag="music",params(("playlist_id"=Uuid,Path)),responses((status=204),(status=401),(status=404)),security(("lisek_auth"=[])))]
pub async fn delete_playlist(auth: AuthUser, State(state): State<SharedState>, UrlPath(id): UrlPath<Uuid>) -> Result<StatusCode, MusicError> {
    let pool = pool(&state)?;
    if !db::delete_playlist(&pool, auth.user.id, id).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(path: &str, tags: &[(&str, &str)]) -> FileFacts {
        let mut meta = AudioMeta { duration: Some(200.0), codec: Some("mp3".into()), ..Default::default() };
        for (k, v) in tags {
            meta.tags.insert(k.to_string(), v.to_string());
        }
        FileFacts { path: PathBuf::from(path), meta, size: Some(1), mtime: Some(1) }
    }

    #[test]
    fn names_and_folders_fill_in_missing_tags() {
        let g = group(vec![facts("/m/Kult/Kult - Tata Kazika (1993)/03 - Celina.mp3", &[])]);
        let t = &g[0].track;
        assert_eq!((t.artist.as_str(), t.album_artist.as_str(), t.album.as_str()), ("Kult", "Kult", "Tata Kazika"));
        assert_eq!((t.title.as_str(), t.track_number, t.year, t.disc_number), ("Celina", Some(3), Some(1993), 1));
        let g = group(vec![facts("/m/luzem/07. Perfect - Autobiografia.flac", &[])]);
        assert_eq!((g[0].track.artist.as_str(), g[0].track.title.as_str(), g[0].track.track_number), ("Perfect", "Autobiografia", Some(7)));
    }

    #[test]
    fn discs_of_one_album_stay_one_album() {
        let g = group(vec![
            facts("/m/Pink Floyd/The Wall/CD1/01 In the Flesh.flac", &[("artist", "Pink Floyd")]),
            facts("/m/Pink Floyd/The Wall/CD2/01 Hey You.flac", &[("artist", "Pink Floyd")]),
            facts("/m/x/a.mp3", &[("artist", "Queen"), ("album", "Greatest Hits (Disc 2)"), ("track", "4/17")]),
        ]);
        assert_eq!(g[0].track.album, "The Wall");
        assert_eq!(g[1].track.album, "The Wall");
        assert_eq!((g[0].track.disc_number, g[1].track.disc_number), (1, 2));
        assert_eq!(g[0].album_dir, g[1].album_dir);
        assert_eq!((g[2].track.album.as_str(), g[2].track.disc_number, g[2].track.track_number), ("Greatest Hits", 2, Some(4)));
    }

    #[test]
    fn compilations_become_various_artists() {
        let g = group(vec![
            facts("/m/Przeboje/01.mp3", &[("artist", "Lady Pank"), ("album", "Przeboje 80")]),
            facts("/m/Przeboje/02.mp3", &[("artist", "Maanam"), ("album", "Przeboje 80")]),
            facts("/m/Solo/01.mp3", &[("artist", "Kult feat. Kazik"), ("album", "Solo"), ("album_artist", "Kult")]),
            facts("/m/Solo/02.mp3", &[("artist", "Kult"), ("album", "Solo")]),
        ]);
        assert!(g[..2].iter().all(|x| x.track.album_artist == VARIOUS_ARTISTS && x.track.compilation));
        assert_eq!((g[0].track.artist.as_str(), g[1].track.artist.as_str()), ("Lady Pank", "Maanam"));
        assert!(g[2..].iter().all(|x| x.track.album_artist == "Kult" && !x.track.compilation), "the album artist tag wins");
        let g = group(vec![facts("/m/a/1.mp3", &[("artist", "A"), ("album", "B"), ("compilation", "1")])]);
        assert_eq!(g[0].track.album_artist, VARIOUS_ARTISTS);
    }

    #[test]
    fn lrc_detection() {
        assert!(is_lrc("[ar:Kult]\n[00:12.50]Arahja\n"));
        assert!(!is_lrc("Zwykły tekst\nbez czasu"));
    }
}
