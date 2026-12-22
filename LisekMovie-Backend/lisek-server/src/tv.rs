//! Faza 26: own TV channels — the administrator's side.
//!
//! - `/api/admin/tv/channels...`: channels, their schedule (slots), logo,
//!   the timeline preview and a manual rebuild;
//! - `/api/admin/tv/fillers/...`: ad/bumper folders on the server, their
//!   files (probed with ffprobe) and the presets that say how they are
//!   inserted;
//! - [`run_builder`]: the background service that keeps every channel's
//!   timeline planned 72 hours ahead (every 10 minutes, and at once after
//!   an edit).
//!
//! The schedule rules live in `lisek-tv`, the storage and the atomic
//! rebuild in `lisek_db::tv`; this module validates input and glues them.

use std::io::Cursor;
use std::path::{Path as FsPath, PathBuf};
use std::time::Duration;

use crate::json::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lisek_db::tv::{self as db, ChannelInput, DeleteSchedule, FillerPresetRow, RebuildMode, ScheduleInput, SlotInput};

use crate::auth::AdminUser;
use crate::state::SharedState;

const BUILD_INTERVAL: Duration = Duration::from_secs(10 * 60);
const MAX_SLOTS: usize = 200;
const MAX_LOGO_BYTES: usize = 5 * 1024 * 1024;
const MAX_FILLER_FILES: usize = 5000;
const FILLER_EXTENSIONS: &[&str] = &["mp4", "mkv", "avi", "mov", "webm", "m4v", "mpg", "mpeg", "ts", "wmv", "flv"];
const QUALITIES: &[&str] = &["480p", "720p", "1080p"];

#[derive(Debug)]
pub struct TvError {
    status: StatusCode,
    code: &'static str,
    detail: Option<String>,
}

impl TvError {
    pub fn new(status: StatusCode, code: &'static str) -> Self {
        TvError { status, code, detail: None }
    }

    pub(crate) fn invalid(code: &'static str, detail: impl Into<String>) -> Self {
        TvError { status: StatusCode::BAD_REQUEST, code, detail: Some(detail.into()) }
    }
}

impl IntoResponse for TvError {
    fn into_response(self) -> Response {
        (self.status, Json(serde_json::json!({ "error_code": self.code, "detail": self.detail }))).into_response()
    }
}

impl From<lisek_db::DbError> for TvError {
    fn from(e: lisek_db::DbError) -> Self {
        tracing::error!(error = %e, "TV database error");
        TvError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

pub fn pool(state: &SharedState) -> Result<lisek_db::PgPool, TvError> {
    state.pool().ok_or(TvError::new(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

fn not_found() -> TvError {
    TvError::new(StatusCode::NOT_FOUND, "channel_not_found")
}

// ---- Validation ----------------------------------------------------------------

/// A channel number: digits, optionally with one or two decimals ("5", "5.1").
pub fn valid_number(number: &str) -> bool {
    let (whole, fraction) = number.split_once('.').map_or((number, None), |(w, f)| (w, Some(f)));
    (1..=5).contains(&whole.len())
        && whole.bytes().all(|b| b.is_ascii_digit())
        && fraction.is_none_or(|f| (1..=2).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_digit()))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ChannelBody {
    /// Empty: the smallest free number.
    #[serde(default)]
    pub number: String,
    pub name: String,
    #[serde(default)]
    pub group_title: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub timezone: String,
    #[serde(default = "default_quality")]
    pub quality: String,
    #[serde(default)]
    pub fallback_filler_id: Option<Uuid>,
    #[serde(default)]
    pub keep_running: bool,
}

fn yes() -> bool {
    true
}
fn default_quality() -> String {
    "720p".into()
}

/// A channel body checked and trimmed. Number uniqueness is checked by the caller.
pub fn clean_channel(body: ChannelBody) -> Result<ChannelInput, TvError> {
    let name = body.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(TvError::invalid("invalid_name", "1-100 characters"));
    }
    let number = body.number.trim().to_string();
    if !number.is_empty() && !valid_number(&number) {
        return Err(TvError::invalid("invalid_number", number));
    }
    if lisek_tv::parse_zone(body.timezone.trim()).is_none() {
        return Err(TvError::invalid("invalid_timezone", body.timezone));
    }
    if !QUALITIES.contains(&body.quality.as_str()) {
        return Err(TvError::invalid("invalid_quality", body.quality));
    }
    let group_title = body.group_title.map(|g| g.trim().to_string()).filter(|g| !g.is_empty());
    if group_title.as_ref().is_some_and(|g| g.chars().count() > 100) {
        return Err(TvError::invalid("invalid_group", "at most 100 characters"));
    }
    Ok(ChannelInput {
        number,
        name,
        group_title,
        enabled: body.enabled,
        timezone: body.timezone.trim().to_string(),
        quality: body.quality,
        fallback_filler_id: body.fallback_filler_id,
        keep_running: body.keep_running,
    })
}

/// A schedule checked: every field in range, numbered for the message.
pub fn clean_slots(slots: Vec<SlotInput>) -> Result<Vec<SlotInput>, TvError> {
    if slots.len() > MAX_SLOTS {
        return Err(TvError::invalid("too_many_slots", MAX_SLOTS.to_string()));
    }
    let mut out = Vec::with_capacity(slots.len());
    for (i, mut s) in slots.into_iter().enumerate() {
        let bad = |what: &str| TvError::invalid("invalid_slot", format!("{}: {what}", i + 1));
        if let Some(start) = s.start_time.as_deref()
            && chrono::NaiveTime::parse_from_str(start, "%H:%M").is_err()
        {
            return Err(bad("start_time"));
        }
        if !matches!(s.start_mode.as_str(), "strict" | "flexible") {
            return Err(bad("start_mode"));
        }
        if !(1..=127).contains(&s.days_of_week) {
            return Err(bad("days_of_week"));
        }
        if !matches!(s.source_kind.as_str(), "library" | "series" | "movie" | "collection" | "filter") {
            return Err(bad("source_kind"));
        }
        match s.mid_mode.as_str() {
            "none" | "chapters" => s.mid_every_minutes = None,
            "interval" if s.mid_every_minutes.is_some_and(|m| (5..=240).contains(&m)) => {}
            _ => return Err(bad("mid_mode")),
        }
        if !(1..=20).contains(&s.post_every) {
            return Err(bad("post_every"));
        }
        s.filler_rules = clean_rules(std::mem::take(&mut s.filler_rules), false).map_err(|what| bad(&what))?;
        if lisek_tv::PlayOrder::from_db(&s.play_order).is_none() {
            return Err(bad("play_order"));
        }
        match s.mode.as_str() {
            "one" | "flood" => {
                s.count = None;
                s.duration_minutes = None;
            }
            "multiple" => {
                if !s.count.is_some_and(|c| (1..=100).contains(&c)) {
                    return Err(bad("count"));
                }
                s.duration_minutes = None;
            }
            "duration" => {
                if !s.duration_minutes.is_some_and(|m| (1..=1440).contains(&m)) {
                    return Err(bad("duration_minutes"));
                }
                s.count = None;
            }
            _ => return Err(bad("mode")),
        }
        if lisek_tv::TailMode::from_db(&s.tail_mode).is_none() {
            return Err(bad("tail_mode"));
        }
        if s.title_override.as_ref().is_some_and(|t| t.chars().count() > 200) {
            return Err(bad("title_override"));
        }
        out.push(s);
    }
    Ok(out)
}

/// A schedule (ramówka) checked and trimmed.
pub fn clean_schedule(mut input: ScheduleInput) -> Result<ScheduleInput, TvError> {
    input.name = input.name.trim().to_string();
    if input.name.is_empty() || input.name.chars().count() > 60 {
        return Err(TvError::invalid("invalid_schedule_name", "1-60 characters"));
    }
    let color = input.color.trim();
    if !(color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(TvError::invalid("invalid_color", input.color.clone()));
    }
    input.color = color.to_ascii_uppercase();
    if !(1..=127).contains(&input.days_of_week) {
        return Err(TvError::invalid("invalid_days", input.days_of_week.to_string()));
    }
    if !(-100..=100).contains(&input.priority) {
        return Err(TvError::invalid("invalid_priority", input.priority.to_string()));
    }
    match (input.date_from, input.date_to) {
        (None, None) => {}
        (Some(from), Some(to)) if from <= to && (to - from).num_days() <= 366 => {}
        _ => return Err(TvError::invalid("invalid_dates", "both dates, from <= to, at most a year")),
    }
    Ok(input)
}

/// A filler folder path as the libraries take them: absolute, normalized.
pub fn clean_folder(path: &str) -> Result<String, TvError> {
    lisek_db::normalize_root(path).ok_or_else(|| TvError::invalid("invalid_path", path.trim()))
}

pub fn clean_preset(mut preset: FillerPresetRow) -> Result<FillerPresetRow, TvError> {
    preset.name = preset.name.trim().to_string();
    if preset.name.is_empty() || preset.name.chars().count() > 100 {
        return Err(TvError::invalid("invalid_name", "1-100 characters"));
    }
    if !matches!(preset.kind.as_str(), "pre" | "mid" | "post" | "tail" | "fallback" | "ident") {
        return Err(TvError::invalid("invalid_preset", "kind"));
    }
    if lisek_tv::PickMode::from_db(&preset.pick).is_none() {
        return Err(TvError::invalid("invalid_preset", "pick"));
    }
    if !(0..=20).contains(&preset.min_gap) {
        return Err(TvError::invalid("invalid_preset", "min_gap"));
    }
    if preset.categories.iter().any(|c| !db::FILLER_CATEGORIES.contains(&c.as_str())) {
        return Err(TvError::invalid("invalid_preset", "categories"));
    }
    preset.categories.sort_unstable();
    preset.categories.dedup();
    // Faza 33: colour, icon, description, kind of programme, order.
    let look = &mut preset.look;
    look.color = match look.color.take().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()) {
        Some(c) => Some(hex_color(&c).ok_or_else(|| TvError::invalid("invalid_preset", "color"))?),
        None => None,
    };
    look.icon = look.icon.take().map(|i| i.trim().to_string()).filter(|i| !i.is_empty());
    if look.icon.as_deref().is_some_and(|i| i.chars().count() > 8) {
        return Err(TvError::invalid("invalid_preset", "icon"));
    }
    look.description = look.description.take().map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    if look.description.as_deref().is_some_and(|d| d.chars().count() > 300) {
        return Err(TvError::invalid("invalid_preset", "description"));
    }
    if !matches!(look.content_kind.as_str(), "all" | "movie" | "episode" | "concert") {
        return Err(TvError::invalid("invalid_preset", "content_kind"));
    }
    if !(-1000..=1000).contains(&look.sort_order) {
        return Err(TvError::invalid("invalid_preset", "sort_order"));
    }
    match preset.mode.as_str() {
        "count" if preset.count.is_some_and(|c| (1..=50).contains(&c)) => {
            preset.duration_seconds = None;
            preset.pad_minutes = None;
        }
        "duration" if preset.duration_seconds.is_some_and(|d| (1..=86_400).contains(&d)) => {
            preset.count = None;
            preset.pad_minutes = None;
        }
        // An ad break: up to an hour.
        "block" if preset.duration_seconds.is_some_and(|d| (5..=3_600).contains(&d)) => {
            preset.count = None;
            preset.pad_minutes = None;
        }
        "pad" if preset.pad_minutes.is_some_and(|p| (1..=240).contains(&p)) => {
            preset.count = None;
            preset.duration_seconds = None;
        }
        _ => return Err(TvError::invalid("invalid_preset", "mode")),
    }
    preset.folder_ids.sort_unstable();
    preset.folder_ids.dedup();
    Ok(preset)
}

// ---- Channels ----------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct AdminChannel {
    #[serde(flatten)]
    pub channel: db::TvChannel,
    pub built_until: Option<DateTime<Utc>>,
    pub last_build_at: Option<DateTime<Utc>>,
    /// Notes of the last build ("slot 2 has nothing to play").
    pub last_error: Option<String>,
    pub dirty: bool,
    pub slot_count: i64,
    /// The channel is being streamed now, and how many browser viewers it has.
    pub streaming: bool,
    pub viewers: i64,
    /// What plays right now.
    pub now_title: Option<String>,
    pub now_subtitle: Option<String>,
    pub now_ends_at: Option<DateTime<Utc>>,
}

#[utoipa::path(get,path="/api/admin/tv/channels",tag="admin",responses((status=200,body=Vec<AdminChannel>),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn list_channels(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<AdminChannel>>, TvError> {
    let pool = pool(&state)?;
    let channels = db::list_channels(&pool).await?;
    let statuses = db::statuses(&pool).await?;
    let counts: Vec<(Uuid, i64)> = sqlx_counts(&pool).await?;
    let running = state.tv.running();
    let now = Utc::now();
    let mut out = Vec::with_capacity(channels.len());
    for channel in channels {
        let status = statuses.iter().find(|s| s.channel_id == channel.id);
        let current = db::item_at(&pool, channel.id, now).await?;
        out.push(AdminChannel {
            slot_count: counts.iter().find(|c| c.0 == channel.id).map_or(0, |c| c.1),
            built_until: status.and_then(|s| s.built_until),
            last_build_at: status.and_then(|s| s.last_build_at),
            last_error: status.and_then(|s| s.last_error.clone()),
            dirty: status.is_none_or(|s| s.dirty),
            streaming: running.iter().any(|r| r.0 == channel.id),
            viewers: running.iter().find(|r| r.0 == channel.id).map_or(0, |r| r.1 as i64),
            now_title: current.as_ref().map(|c| c.title.clone()),
            now_subtitle: current.as_ref().and_then(|c| c.subtitle.clone()),
            now_ends_at: current.map(|c| c.ends_at),
            channel,
        });
    }
    Ok(Json(out))
}

async fn sqlx_counts(pool: &lisek_db::PgPool) -> Result<Vec<(Uuid, i64)>, TvError> {
    Ok(db::slot_counts(pool).await?)
}

#[utoipa::path(post,path="/api/admin/tv/channels",tag="admin",request_body=ChannelBody,responses((status=200,body=db::TvChannel),(status=400),(status=401),(status=403),(status=409,description="number_taken")),security(("lisek_auth"=[])))]
pub async fn create_channel(_admin: AdminUser, State(state): State<SharedState>, Json(body): Json<ChannelBody>) -> Result<Json<db::TvChannel>, TvError> {
    let pool = pool(&state)?;
    let mut input = clean_channel(body)?;
    if input.number.is_empty() {
        input.number = db::next_free_number(&pool).await?;
    }
    if db::number_taken(&pool, &input.number, None).await? {
        return Err(TvError::new(StatusCode::CONFLICT, "number_taken"));
    }
    check_filler(&pool, input.fallback_filler_id).await?;
    let channel = db::create_channel(&pool, &input).await?;
    tracing::info!(channel = %channel.name, number = %channel.number, "TV channel created");
    state.tv_wakeup.notify_one();
    Ok(Json(channel))
}

#[utoipa::path(put,path="/api/admin/tv/channels/{id}",tag="admin",params(("id"=Uuid,Path)),request_body=ChannelBody,responses((status=200,body=db::TvChannel),(status=400),(status=401),(status=403),(status=404),(status=409,description="number_taken")),security(("lisek_auth"=[])))]
pub async fn update_channel(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(body): Json<ChannelBody>,
) -> Result<Json<db::TvChannel>, TvError> {
    let pool = pool(&state)?;
    let mut input = clean_channel(body)?;
    let current = db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    if input.number.is_empty() {
        input.number = current.number.clone();
    }
    if db::number_taken(&pool, &input.number, Some(id)).await? {
        return Err(TvError::new(StatusCode::CONFLICT, "number_taken"));
    }
    check_filler(&pool, input.fallback_filler_id).await?;
    let channel = db::update_channel(&pool, id, &input).await?.ok_or_else(not_found)?;
    if channel.enabled {
        state.tv.restart_channel(id);
    } else {
        state.tv.stop_channel(id);
    }
    state.tv_wakeup.notify_one();
    Ok(Json(channel))
}

async fn check_filler(pool: &lisek_db::PgPool, preset: Option<Uuid>) -> Result<(), TvError> {
    if let Some(id) = preset
        && !db::list_presets(pool).await?.iter().any(|p| p.id == id)
    {
        return Err(TvError::invalid("filler_not_found", id.to_string()));
    }
    Ok(())
}

#[utoipa::path(delete,path="/api/admin/tv/channels/{id}",tag="admin",params(("id"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn delete_channel(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, TvError> {
    let pool = pool(&state)?;
    let logo = db::delete_channel(&pool, id).await?.ok_or_else(not_found)?;
    state.tv.stop_channel(id);
    if let Some(path) = logo {
        let _ = tokio::fs::remove_file(path).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct OrderBody {
    pub ids: Vec<Uuid>,
}

#[utoipa::path(put,path="/api/admin/tv/channels/order",tag="admin",request_body=OrderBody,responses((status=204),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn reorder(_admin: AdminUser, State(state): State<SharedState>, Json(body): Json<OrderBody>) -> Result<StatusCode, TvError> {
    db::reorder_channels(&pool(&state)?, &body.ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- Logo ----------------------------------------------------------------------

/// Longest side of a stored logo, in pixels.
const LOGO_SIDE: u32 = 512;

/// A logo image decoded, fitted into `LOGO_SIDE` and encoded as PNG (so a
/// transparent background stays transparent).
pub fn process_logo(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    use image::{ImageFormat, ImageReader, Limits, imageops::FilterType};
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| "logo_invalid_image")?;
    if !matches!(reader.format(), Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif)) {
        return Err("logo_invalid_image");
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(8000);
    limits.max_image_height = Some(8000);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|_| "logo_invalid_image")?;
    let fitted = if decoded.width().max(decoded.height()) > LOGO_SIDE { decoded.resize(LOGO_SIDE, LOGO_SIDE, FilterType::Lanczos3) } else { decoded };
    let mut out = Vec::new();
    fitted.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).map_err(|_| "logo_invalid_image")?;
    Ok(out)
}

fn logos_dir() -> PathBuf {
    crate::state::config_dir().join("tv").join("logos")
}

#[utoipa::path(post,path="/api/admin/tv/channels/{id}/logo",tag="admin",params(("id"=Uuid,Path)),request_body(content=Vec<u8>,content_type="image/*"),responses((status=204),(status=400,description="logo_invalid_image"),(status=401),(status=403),(status=404),(status=413)),security(("lisek_auth"=[])))]
pub async fn upload_logo(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, body: Body) -> Result<StatusCode, TvError> {
    let pool = pool(&state)?;
    db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    let bytes = axum::body::to_bytes(body, MAX_LOGO_BYTES).await.map_err(|_| TvError::new(StatusCode::PAYLOAD_TOO_LARGE, "logo_too_large"))?;
    if bytes.is_empty() {
        return Err(TvError::new(StatusCode::BAD_REQUEST, "logo_empty"));
    }
    let png = tokio::task::spawn_blocking(move || process_logo(&bytes))
        .await
        .map_err(|_| TvError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"))?
        .map_err(|code| TvError::new(StatusCode::BAD_REQUEST, code))?;
    let dir = logos_dir();
    let path = dir.join(format!("{id}.png"));
    let write = async {
        tokio::fs::create_dir_all(&dir).await?;
        let temporary = dir.join(format!("{id}.tmp"));
        tokio::fs::write(&temporary, &png).await?;
        tokio::fs::rename(&temporary, &path).await
    }
    .await;
    if let Err(e) = write {
        tracing::error!(error = %e, "saving a channel logo failed");
        return Err(TvError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"));
    }
    db::set_logo_path(&pool, id, Some(&path.to_string_lossy())).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/admin/tv/channels/{id}/logo",tag="admin",params(("id"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn delete_logo(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, TvError> {
    let pool = pool(&state)?;
    if let Some(path) = db::logo_path(&pool, id).await? {
        let _ = tokio::fs::remove_file(path).await;
    }
    if !db::set_logo_path(&pool, id, None).await? {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---- Logo on screen (watermark), Faza 27 -------------------------------------------

pub fn clean_watermark(mut w: db::Watermark) -> Result<db::Watermark, TvError> {
    if !db::WATERMARK_CORNERS.contains(&w.corner.as_str()) {
        return Err(TvError::invalid("invalid_watermark", "corner"));
    }
    let checks = [
        ("margin_pct", (0.0..=20.0).contains(&w.margin_pct)),
        ("size_pct", (2.0..=40.0).contains(&w.size_pct)),
        ("opacity", (0.05..=1.0).contains(&w.opacity)),
        ("delay_seconds", (0..=600).contains(&w.delay_seconds)),
        ("hide_before_end_seconds", (0..=600).contains(&w.hide_before_end_seconds)),
        ("fade_seconds", (0.0..=10.0).contains(&w.fade_seconds)),
    ];
    if let Some((field, _)) = checks.iter().find(|(_, ok)| !ok) {
        return Err(TvError::invalid("invalid_watermark", *field));
    }
    // One decimal is plenty for percentages and seconds.
    let tenth = |v: f64| (v * 10.0).round() / 10.0;
    w.margin_pct = tenth(w.margin_pct);
    w.size_pct = tenth(w.size_pct);
    w.fade_seconds = tenth(w.fade_seconds);
    w.opacity = (w.opacity * 100.0).round() / 100.0;
    Ok(w)
}

#[utoipa::path(put,path="/api/admin/tv/channels/{id}/watermark",tag="admin",params(("id"=Uuid,Path)),request_body=db::Watermark,responses((status=200,body=db::TvChannel),(status=400,description="invalid_watermark"),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn set_watermark(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(body): Json<db::Watermark>,
) -> Result<Json<db::TvChannel>, TvError> {
    let pool = pool(&state)?;
    let watermark = clean_watermark(body)?;
    if !db::set_watermark(&pool, id, &watermark).await? {
        return Err(not_found());
    }
    // The piece being encoded is redone with (or without) the logo.
    state.tv.restart_channel(id);
    Ok(Json(db::get_channel(&pool, id).await?.ok_or_else(not_found)?))
}

// ---- Time-shifted channel ("+1h"), Faza 27 ------------------------------------------

#[derive(Deserialize, utoipa::ToSchema)]
pub struct TimeshiftBody {
    /// The channel to play later; none: a normal channel again.
    pub source: Option<Uuid>,
    #[serde(default = "sixty")]
    pub minutes: i32,
}

fn sixty() -> i32 {
    60
}

#[utoipa::path(put,path="/api/admin/tv/channels/{id}/timeshift",tag="admin",params(("id"=Uuid,Path)),request_body=TimeshiftBody,responses((status=200,body=db::TvChannel),(status=400,description="invalid_timeshift"),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn set_timeshift(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(body): Json<TimeshiftBody>,
) -> Result<Json<db::TvChannel>, TvError> {
    let pool = pool(&state)?;
    db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    if !(5..=1440).contains(&body.minutes) {
        return Err(TvError::invalid("invalid_timeshift", "minutes"));
    }
    if let Some(source) = body.source {
        let Some(origin) = db::get_channel(&pool, source).await? else { return Err(TvError::invalid("invalid_timeshift", "source")) };
        // One level only: the source plays its own timeline, and nothing
        // is shifted from this channel.
        let shifted_from_this = db::list_channels(&pool).await?.iter().any(|c| c.timeshift_of == Some(id));
        if source == id || origin.timeshift_of.is_some() || shifted_from_this {
            return Err(TvError::invalid("invalid_timeshift", "source"));
        }
    }
    db::set_timeshift(&pool, id, body.source, body.minutes).await?;
    state.tv.restart_channel(id);
    state.tv_wakeup.notify_one();
    Ok(Json(db::get_channel(&pool, id).await?.ok_or_else(not_found)?))
}

// ---- Who may watch, Faza 49 -----------------------------------------------------------

#[utoipa::path(put,path="/api/admin/tv/channels/{id}/access",tag="admin",params(("id"=Uuid,Path)),request_body=db::ChannelAccess,responses((status=200,body=db::TvChannel),(status=400,description="invalid_access"),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn set_access(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(mut body): Json<db::ChannelAccess>,
) -> Result<Json<db::TvChannel>, TvError> {
    let pool = pool(&state)?;
    if body.min_age.is_some_and(|age| !(0..=lisek_db::access::MAX_AGE_RATING).contains(&age)) {
        return Err(TvError::invalid("invalid_access", "min_age"));
    }
    if let Some(users) = body.allowed_users.as_mut() {
        users.sort();
        users.dedup();
        if users.len() > 1000 {
            return Err(TvError::invalid("invalid_access", "allowed_users"));
        }
    }
    if !db::set_access(&pool, id, &body).await? {
        return Err(not_found());
    }
    // Viewers who lost access are stopped within a minute (`tvwatch::stream`).
    Ok(Json(db::get_channel(&pool, id).await?.ok_or_else(not_found)?))
}

// ---- "Coming up" card and station ident, Faza 27 -----------------------------------

fn hex_color(value: &str) -> Option<String> {
    let v = value.trim();
    (v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit())).then(|| v.to_ascii_uppercase())
}

pub fn clean_bumpers(mut b: db::Bumpers) -> Result<db::Bumpers, TvError> {
    if !(0..=30).contains(&b.next_up_seconds) {
        return Err(TvError::invalid("invalid_bumpers", "next_up_seconds"));
    }
    b.next_up_template = b.next_up_template.trim().to_string();
    if b.next_up_template.is_empty() || b.next_up_template.chars().count() > 120 {
        return Err(TvError::invalid("invalid_bumpers", "next_up_template"));
    }
    b.next_up_background = hex_color(&b.next_up_background).ok_or_else(|| TvError::invalid("invalid_bumpers", "next_up_background"))?;
    b.next_up_color = hex_color(&b.next_up_color).ok_or_else(|| TvError::invalid("invalid_bumpers", "next_up_color"))?;
    if !(5..=720).contains(&b.ident_every_minutes) {
        return Err(TvError::invalid("invalid_bumpers", "ident_every_minutes"));
    }
    b.ident_rules = db::Json(clean_rules(std::mem::take(&mut b.ident_rules.0), true).map_err(|what| TvError::invalid("invalid_bumpers", what))?);
    Ok(b)
}

/// Faza 33: filler rules of a slot (`idents: false`: pre, mid, post, tail)
/// or of a channel's station idents (`idents: true`: ident only).
pub fn clean_rules(mut rules: Vec<lisek_tv::FillerRule>, idents: bool) -> Result<Vec<lisek_tv::FillerRule>, String> {
    use lisek_tv::FillerPosition as P;
    if rules.len() > 20 {
        return Err("filler_rules: at most 20".into());
    }
    let mut seen = std::collections::HashSet::new();
    for rule in &mut rules {
        if rule.id.is_nil() {
            rule.id = Uuid::new_v4();
        }
        if !seen.insert(rule.id) {
            return Err("filler_rules: duplicate id".into());
        }
        if (rule.position == P::Ident) != idents {
            return Err("filler_rules: position".into());
        }
        if !(1..=20).contains(&rule.every) {
            return Err("filler_rules: every".into());
        }
        if !(1..=100).contains(&rule.chance) {
            return Err("filler_rules: chance".into());
        }
        if !(1..=127).contains(&rule.days) {
            return Err("filler_rules: days".into());
        }
    }
    Ok(rules)
}

/// Faza 33: what kind of programme a filler folder or file is for, from
/// its path ("identy/filmy", "Idents - Seriale"...). None: not said.
pub fn content_kind_from_path(path: &str) -> Option<&'static str> {
    let folded = lisek_db::text::fold(path);
    let has = |words: &[&str]| words.iter().any(|w| folded.contains(w));
    let series = has(&["serial", "series", "seria", "odcin", "episode", "tvshow", "tv show"]);
    let film = has(&["film", "movie", "kino", "cinema"]);
    match (film, series) {
        (true, false) => Some("movie"),
        (false, true) => Some("episode"),
        _ if has(&["koncert", "concert"]) => Some("concert"),
        _ => None,
    }
}

#[utoipa::path(put,path="/api/admin/tv/channels/{id}/bumpers",tag="admin",params(("id"=Uuid,Path)),request_body=db::Bumpers,responses((status=200,body=db::TvChannel),(status=400,description="invalid_bumpers"),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn set_bumpers(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(body): Json<db::Bumpers>,
) -> Result<Json<db::TvChannel>, TvError> {
    let pool = pool(&state)?;
    let bumpers = clean_bumpers(body)?;
    if let Some(preset) = bumpers.ident_preset_id
        && !db::list_presets(&pool).await?.iter().any(|p| p.id == preset)
    {
        return Err(TvError::invalid("filler_not_found", preset.to_string()));
    }
    if let Some(file) = bumpers.next_up_video_id
        && db::filler_file(&pool, file).await?.is_none()
    {
        return Err(TvError::invalid("filler_not_found", file.to_string()));
    }
    if !db::set_bumpers(&pool, id, &bumpers).await? {
        return Err(not_found());
    }
    state.tv_wakeup.notify_one();
    Ok(Json(db::get_channel(&pool, id).await?.ok_or_else(not_found)?))
}

// ---- Schedule ------------------------------------------------------------------

#[utoipa::path(get,path="/api/admin/tv/channels/{id}/slots",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=Vec<db::Slot>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn list_slots(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<Vec<db::Slot>>, TvError> {
    let pool = pool(&state)?;
    db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    Ok(Json(db::list_slots(&pool, id).await?))
}

#[utoipa::path(put,path="/api/admin/tv/channels/{id}/slots",tag="admin",params(("id"=Uuid,Path)),request_body=Vec<SlotInput>,responses((status=200,body=Vec<db::Slot>),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn replace_slots(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(slots): Json<Vec<SlotInput>>,
) -> Result<Json<Vec<db::Slot>>, TvError> {
    let pool = pool(&state)?;
    let slots = checked_slots(&pool, slots).await?;
    if !db::replace_slots(&pool, id, &slots).await? {
        return Err(not_found());
    }
    state.tv_wakeup.notify_one();
    Ok(Json(db::list_slots(&pool, id).await?))
}

/// Slots validated, with every filler they name existing.
async fn checked_slots(pool: &lisek_db::PgPool, slots: Vec<SlotInput>) -> Result<Vec<SlotInput>, TvError> {
    let slots = clean_slots(slots)?;
    let presets = db::list_presets(pool).await?;
    for (i, s) in slots.iter().enumerate() {
        for filler in [s.pre_filler_id, s.mid_filler_id, s.post_filler_id, s.tail_filler_id].into_iter().flatten() {
            if !presets.iter().any(|p| p.id == filler) {
                return Err(TvError::invalid("invalid_slot", format!("{}: filler", i + 1)));
            }
        }
    }
    Ok(slots)
}

// ---- Schedules (ramówki), Faza 27 ----------------------------------------------

fn schedule_not_found() -> TvError {
    TvError::new(StatusCode::NOT_FOUND, "schedule_not_found")
}

/// At most this many schedules per channel.
const MAX_SCHEDULES: usize = 30;

#[utoipa::path(get,path="/api/admin/tv/channels/{id}/schedules",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=Vec<db::Schedule>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn list_schedules(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<Vec<db::Schedule>>, TvError> {
    let pool = pool(&state)?;
    db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    Ok(Json(db::list_schedules(&pool, id).await?))
}

#[utoipa::path(post,path="/api/admin/tv/channels/{id}/schedules",tag="admin",params(("id"=Uuid,Path)),request_body=ScheduleInput,responses((status=200,body=db::Schedule),(status=400),(status=401),(status=403),(status=404),(status=409,description="too_many_schedules")),security(("lisek_auth"=[])))]
pub async fn create_schedule(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(body): Json<ScheduleInput>,
) -> Result<Json<db::Schedule>, TvError> {
    let pool = pool(&state)?;
    let input = clean_schedule(body)?;
    db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    if db::list_schedules(&pool, id).await?.len() >= MAX_SCHEDULES {
        return Err(TvError::new(StatusCode::CONFLICT, "too_many_schedules"));
    }
    let schedule = db::create_schedule(&pool, id, &input).await?.ok_or_else(not_found)?;
    state.tv_wakeup.notify_one();
    Ok(Json(schedule))
}

#[utoipa::path(put,path="/api/admin/tv/schedules/{id}",tag="admin",params(("id"=Uuid,Path)),request_body=ScheduleInput,responses((status=200,body=db::Schedule),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn update_schedule(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(body): Json<ScheduleInput>,
) -> Result<Json<db::Schedule>, TvError> {
    let pool = pool(&state)?;
    let input = clean_schedule(body)?;
    let schedule = db::update_schedule(&pool, id, &input).await?.ok_or_else(schedule_not_found)?;
    state.tv_wakeup.notify_one();
    Ok(Json(schedule))
}

#[utoipa::path(delete,path="/api/admin/tv/schedules/{id}",tag="admin",params(("id"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404),(status=409,description="default_schedule")),security(("lisek_auth"=[])))]
pub async fn delete_schedule(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, TvError> {
    match db::delete_schedule(&pool(&state)?, id).await? {
        DeleteSchedule::Deleted => {
            state.tv_wakeup.notify_one();
            Ok(StatusCode::NO_CONTENT)
        }
        DeleteSchedule::NotFound => Err(schedule_not_found()),
        DeleteSchedule::IsDefault => Err(TvError::new(StatusCode::CONFLICT, "default_schedule")),
    }
}

#[utoipa::path(put,path="/api/admin/tv/channels/{id}/schedules/order",tag="admin",params(("id"=Uuid,Path)),request_body=OrderBody,responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn reorder_schedules(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(body): Json<OrderBody>) -> Result<StatusCode, TvError> {
    let pool = pool(&state)?;
    db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    db::reorder_schedules(&pool, id, &body.ids).await?;
    state.tv_wakeup.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/admin/tv/schedules/{id}/slots",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=Vec<db::Slot>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn list_schedule_slots(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<Vec<db::Slot>>, TvError> {
    let pool = pool(&state)?;
    db::get_schedule(&pool, id).await?.ok_or_else(schedule_not_found)?;
    Ok(Json(db::list_schedule_slots(&pool, id).await?))
}

#[utoipa::path(put,path="/api/admin/tv/schedules/{id}/slots",tag="admin",params(("id"=Uuid,Path)),request_body=Vec<SlotInput>,responses((status=200,body=Vec<db::Slot>),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn replace_schedule_slots(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(slots): Json<Vec<SlotInput>>,
) -> Result<Json<Vec<db::Slot>>, TvError> {
    let pool = pool(&state)?;
    let slots = checked_slots(&pool, slots).await?;
    db::replace_schedule_slots(&pool, id, &slots).await?.ok_or_else(schedule_not_found)?;
    state.tv_wakeup.notify_one();
    Ok(Json(db::list_schedule_slots(&pool, id).await?))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct DuplicateBody {
    /// The channel to copy to; the same channel is fine.
    pub channel_id: Uuid,
    pub name: String,
}

#[utoipa::path(post,path="/api/admin/tv/schedules/{id}/copy",tag="admin",params(("id"=Uuid,Path)),request_body=DuplicateBody,responses((status=200,body=db::Schedule),(status=400),(status=401),(status=403),(status=404),(status=409,description="too_many_schedules")),security(("lisek_auth"=[])))]
pub async fn duplicate_schedule(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(body): Json<DuplicateBody>,
) -> Result<Json<db::Schedule>, TvError> {
    let pool = pool(&state)?;
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Err(TvError::invalid("invalid_schedule_name", "1-60 characters"));
    }
    if db::list_schedules(&pool, body.channel_id).await?.len() >= MAX_SCHEDULES {
        return Err(TvError::new(StatusCode::CONFLICT, "too_many_schedules"));
    }
    let copy = db::duplicate_schedule(&pool, id, body.channel_id, name).await?.ok_or_else(schedule_not_found)?;
    state.tv_wakeup.notify_one();
    Ok(Json(copy))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct WeekQuery {
    /// First local day, `YYYY-MM-DD`; today in the channel's zone by default.
    #[serde(default)]
    pub from: Option<chrono::NaiveDate>,
    #[serde(default)]
    pub days: Option<u32>,
}

fn channel_today(channel: &db::TvChannel) -> (lisek_tv::Tz, chrono::NaiveDate) {
    let tz = lisek_tv::parse_zone(&channel.timezone).unwrap_or(lisek_tv::Tz::UTC);
    (tz, Utc::now().with_timezone(&tz).date_naive())
}

#[utoipa::path(get,path="/api/admin/tv/channels/{id}/week",tag="admin",params(("id"=Uuid,Path),("from"=Option<String>,Query),("days"=Option<u32>,Query)),responses((status=200,body=db::WeekPlan),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn week_plan(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Query(q): Query<WeekQuery>) -> Result<Json<db::WeekPlan>, TvError> {
    let pool = pool(&state)?;
    let channel = db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    let (_, today) = channel_today(&channel);
    let plan = db::week_plan(&pool, id, q.from.unwrap_or(today), q.days.unwrap_or(14).clamp(1, 62)).await?.ok_or_else(not_found)?;
    Ok(Json(plan))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct DayQuery {
    /// Local day of the channel, `YYYY-MM-DD`.
    pub date: chrono::NaiveDate,
}

/// Local midnight of `date` in `tz` (the first instant of the day).
fn day_start(tz: lisek_tv::Tz, date: chrono::NaiveDate) -> DateTime<Utc> {
    use chrono::TimeZone;
    let midnight = date.and_hms_opt(0, 0, 0).unwrap_or_default();
    (0..4)
        .find_map(|half_hours| tz.from_local_datetime(&(midnight + chrono::Duration::minutes(30 * half_hours))).earliest())
        .map_or_else(|| Utc.from_utc_datetime(&midnight), |t| t.with_timezone(&Utc))
}

#[utoipa::path(get,path="/api/admin/tv/channels/{id}/day",tag="admin",params(("id"=Uuid,Path),("date"=String,Query)),responses((status=200,body=Vec<db::PlayoutEntry>),(status=400,description="invalid_date"),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn day_preview(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Query(q): Query<DayQuery>) -> Result<Json<Vec<db::PlayoutEntry>>, TvError> {
    let pool = pool(&state)?;
    let channel = db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    let (tz, today) = channel_today(&channel);
    let offset = (q.date - today).num_days();
    if !(-1..=db::PREVIEW_DAYS).contains(&offset) {
        return Err(TvError::invalid("invalid_date", q.date.to_string()));
    }
    let from = day_start(tz, q.date);
    let to = day_start(tz, q.date + chrono::Duration::days(1));
    Ok(Json(db::preview_between(&pool, id, from, to).await?.ok_or_else(not_found)?))
}

#[utoipa::path(get,path="/api/admin/tv/schedules/{id}/progress",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=Vec<db::SlotProgress>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn slot_progress(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<Vec<db::SlotProgress>>, TvError> {
    Ok(Json(db::slot_progress(&pool(&state)?, id).await?.ok_or_else(schedule_not_found)?))
}

#[utoipa::path(post,path="/api/admin/tv/slots/{id}/reset-progress",tag="admin",params(("id"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn reset_slot_progress(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, TvError> {
    db::reset_slot_progress(&pool(&state)?, id).await?.ok_or(TvError::new(StatusCode::NOT_FOUND, "slot_not_found"))?;
    state.tv_wakeup.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

// ---- Saved filters, Faza 27 -----------------------------------------------------

pub fn clean_filter(mut f: db::TvFilter) -> Result<db::TvFilter, TvError> {
    f.name = f.name.trim().to_string();
    if f.name.is_empty() || f.name.chars().count() > 100 {
        return Err(TvError::invalid("invalid_name", "1-100 characters"));
    }
    f.item_types.sort_unstable();
    f.item_types.dedup();
    if f.item_types.is_empty() || f.item_types.iter().any(|t| t != "movie" && t != "episode") {
        return Err(TvError::invalid("invalid_filter", "item_types"));
    }
    let words = |list: Vec<String>| -> Vec<String> {
        let mut out: Vec<String> = list.into_iter().map(|w| w.trim().to_string()).filter(|w| !w.is_empty() && w.chars().count() <= 60).collect();
        out.sort_unstable_by_key(|w| w.to_lowercase());
        out.dedup_by_key(|w| w.to_lowercase());
        out.truncate(30);
        out
    };
    f.genres = words(f.genres);
    f.tags = words(f.tags);
    f.library_ids.sort_unstable();
    f.library_ids.dedup();
    let year = |y: Option<i32>| y.is_none_or(|y| (1800..=2200).contains(&y));
    if !year(f.year_from) || !year(f.year_to) || f.year_from.zip(f.year_to).is_some_and(|(a, b)| a > b) {
        return Err(TvError::invalid("invalid_filter", "years"));
    }
    if f.min_rating.is_some_and(|r| !(0.0..=10.0).contains(&r)) {
        return Err(TvError::invalid("invalid_filter", "min_rating"));
    }
    Ok(f)
}

#[utoipa::path(get,path="/api/admin/tv/filters",tag="admin",responses((status=200,body=Vec<db::TvFilter>),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn list_filters(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<db::TvFilter>>, TvError> {
    Ok(Json(db::list_filters(&pool(&state)?).await?))
}

#[utoipa::path(post,path="/api/admin/tv/filters",tag="admin",request_body=db::TvFilter,responses((status=200,body=db::TvFilter),(status=400),(status=401),(status=403),(status=409,description="name_taken")),security(("lisek_auth"=[])))]
pub async fn save_filter(_admin: AdminUser, State(state): State<SharedState>, Json(body): Json<db::TvFilter>) -> Result<Json<db::TvFilter>, TvError> {
    let filter = clean_filter(body)?;
    let saved = db::save_filter(&pool(&state)?, &filter).await?.ok_or(TvError::new(StatusCode::CONFLICT, "name_taken"))?;
    state.tv_wakeup.notify_one();
    Ok(Json(saved))
}

#[utoipa::path(delete,path="/api/admin/tv/filters/{id}",tag="admin",params(("id"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn delete_filter(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, TvError> {
    if !db::delete_filter(&pool(&state)?, id).await? {
        return Err(TvError::new(StatusCode::NOT_FOUND, "filter_not_found"));
    }
    state.tv_wakeup.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct FilterPreview {
    pub count: i64,
    pub titles: Vec<String>,
}

#[utoipa::path(get,path="/api/admin/tv/filters/{id}/preview",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=FilterPreview),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn filter_preview(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<FilterPreview>, TvError> {
    let (count, titles) = db::filter_preview(&pool(&state)?, id).await?;
    Ok(Json(FilterPreview { count, titles }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct CopyBody {
    pub from_channel_id: Uuid,
}

#[utoipa::path(post,path="/api/admin/tv/channels/{id}/copy-schedule",tag="admin",params(("id"=Uuid,Path)),request_body=CopyBody,responses((status=200,body=Vec<db::Slot>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn copy_schedule(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(body): Json<CopyBody>) -> Result<Json<Vec<db::Slot>>, TvError> {
    let pool = pool(&state)?;
    if body.from_channel_id == id || !db::copy_schedule(&pool, body.from_channel_id, id).await? {
        return Err(not_found());
    }
    state.tv_wakeup.notify_one();
    Ok(Json(db::list_slots(&pool, id).await?))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct SourceQuery {
    #[serde(default)]
    pub q: String,
}

#[utoipa::path(get,path="/api/admin/tv/sources",tag="admin",params(("q"=Option<String>,Query)),responses((status=200,body=Vec<db::SourceHit>),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn search_sources(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<SourceQuery>) -> Result<Json<Vec<db::SourceHit>>, TvError> {
    Ok(Json(db::search_sources(&pool(&state)?, &q.q, 30).await?))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RebuildBody {
    pub mode: RebuildMode,
}

#[utoipa::path(post,path="/api/admin/tv/channels/{id}/rebuild",tag="admin",params(("id"=Uuid,Path)),request_body=RebuildBody,responses((status=200,body=db::RebuildResult),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn rebuild(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(body): Json<RebuildBody>) -> Result<Json<db::RebuildResult>, TvError> {
    let result = db::rebuild(&pool(&state)?, id, body.mode, Utc::now()).await?.ok_or_else(not_found)?;
    state.tv.restart_channel(id);
    Ok(Json(result))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct PreviewQuery {
    #[serde(default = "default_hours")]
    pub hours: i64,
}

fn default_hours() -> i64 {
    12
}

#[utoipa::path(get,path="/api/admin/tv/channels/{id}/preview",tag="admin",params(("id"=Uuid,Path),("hours"=Option<i64>,Query)),responses((status=200,body=Vec<db::PlayoutEntry>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn preview(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Query(q): Query<PreviewQuery>) -> Result<Json<Vec<db::PlayoutEntry>>, TvError> {
    let pool = pool(&state)?;
    db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    let now = Utc::now();
    Ok(Json(db::items_between(&pool, id, now, now + chrono::Duration::hours(q.hours.clamp(1, 72))).await?))
}

// ---- Fillers -------------------------------------------------------------------

#[utoipa::path(get,path="/api/admin/tv/fillers/folders",tag="admin",responses((status=200,body=Vec<db::FillerFolder>),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn list_folders(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<db::FillerFolder>>, TvError> {
    Ok(Json(db::list_folders(&pool(&state)?).await?))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct FolderBody {
    pub path: String,
}

#[utoipa::path(post,path="/api/admin/tv/fillers/folders",tag="admin",request_body=FolderBody,responses((status=200,body=db::FillerFolder),(status=400),(status=401),(status=403),(status=409,description="folder_exists")),security(("lisek_auth"=[])))]
pub async fn add_folder(_admin: AdminUser, State(state): State<SharedState>, Json(body): Json<FolderBody>) -> Result<Json<db::FillerFolder>, TvError> {
    let pool = pool(&state)?;
    let path = clean_folder(&body.path)?;
    let folder = db::add_folder(&pool, &path).await?.ok_or(TvError::new(StatusCode::CONFLICT, "folder_exists"))?;
    spawn_scan(state.clone(), folder.id, path);
    Ok(Json(folder))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct FolderEnabled {
    pub enabled: bool,
    /// Faza 27: `ad`, `promo`, `ident` or `signoff`; unchanged when left out.
    #[serde(default)]
    pub category: Option<String>,
}

#[utoipa::path(put,path="/api/admin/tv/fillers/folders/{id}",tag="admin",params(("id"=Uuid,Path)),request_body=FolderEnabled,responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn set_folder_enabled(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(body): Json<FolderEnabled>) -> Result<StatusCode, TvError> {
    if body.category.as_deref().is_some_and(|c| !db::FILLER_CATEGORIES.contains(&c)) {
        return Err(TvError::invalid("invalid_category", body.category.unwrap_or_default()));
    }
    if !db::set_folder_enabled(&pool(&state)?, id, body.enabled, body.category.as_deref()).await? {
        return Err(TvError::new(StatusCode::NOT_FOUND, "folder_not_found"));
    }
    state.tv_wakeup.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/admin/tv/fillers/folders/{id}",tag="admin",params(("id"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn delete_folder(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, TvError> {
    if !db::delete_folder(&pool(&state)?, id).await? {
        return Err(TvError::new(StatusCode::NOT_FOUND, "folder_not_found"));
    }
    state.tv_wakeup.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/admin/tv/fillers/folders/{id}/scan",tag="admin",params(("id"=Uuid,Path)),responses((status=202),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn scan_folder(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, TvError> {
    let folder = db::get_folder(&pool(&state)?, id).await?.ok_or(TvError::new(StatusCode::NOT_FOUND, "folder_not_found"))?;
    spawn_scan(state, folder.id, folder.path);
    Ok(StatusCode::ACCEPTED)
}

#[utoipa::path(get,path="/api/admin/tv/fillers/folders/{id}/files",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=Vec<db::FillerFileRow>),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn folder_files(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<Vec<db::FillerFileRow>>, TvError> {
    Ok(Json(db::folder_files(&pool(&state)?, id).await?))
}

#[utoipa::path(get,path="/api/admin/tv/fillers/folders/{id}/problems",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=Vec<db::FillerProblem>),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn folder_problems(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<Vec<db::FillerProblem>>, TvError> {
    Ok(Json(db::folder_problems(&pool(&state)?, id).await?))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct FilesCategory {
    pub file_ids: Vec<Uuid>,
    /// `ad`, `promo`, `ident`, `signoff`; `null`: back to the folder's.
    pub category: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Changed {
    pub changed: u64,
}

/// Faza 30: sets the category of several files at once.
#[utoipa::path(put,path="/api/admin/tv/fillers/files/category",tag="admin",request_body=FilesCategory,responses((status=200,body=Changed),(status=400),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn set_files_category(_admin: AdminUser, State(state): State<SharedState>, Json(body): Json<FilesCategory>) -> Result<Json<Changed>, TvError> {
    if body.category.as_deref().is_some_and(|c| !db::FILLER_CATEGORIES.contains(&c)) {
        return Err(TvError::invalid("invalid_category", "ad, promo, ident or signoff"));
    }
    if body.file_ids.is_empty() || body.file_ids.len() > 10_000 {
        return Err(TvError::invalid("invalid_files", "1-10000 files"));
    }
    let changed = db::set_files_category(&pool(&state)?, &body.file_ids, body.category.as_deref()).await?;
    state.tv_wakeup.notify_one();
    Ok(Json(Changed { changed }))
}

/// The sets an empty installation starts with: ads after a programme and
/// in a film, a station ident, trailers before. Names already taken are
/// skipped.
pub fn default_presets() -> Vec<FillerPresetRow> {
    let base = |name: &str, kind: &str, mode: &str, count: Option<i32>, duration: Option<i32>, categories: &[&str], look: (&str, &str, &str, i32)| FillerPresetRow {
        id: Uuid::nil(),
        name: name.into(),
        kind: kind.into(),
        mode: mode.into(),
        count,
        duration_seconds: duration,
        pad_minutes: None,
        folder_ids: vec![],
        pick: "weighted".into(),
        min_gap: 1,
        categories: categories.iter().map(|c| c.to_string()).collect(),
        file_ids: vec![],
        look: db::PresetLook { color: Some(look.0.into()), icon: Some(look.1.into()), description: None, content_kind: look.2.into(), sort_order: look.3 },
    };
    // Faza 33: two ident sets, blue for films and red for series (not one
    // shared set); the others have colours of their own.
    vec![
        base("Ident filmowy", "ident", "count", Some(1), None, &["ident"], ("#2563eb", "🎬", "movie", 10)),
        base("Ident serialowy", "ident", "count", Some(1), None, &["ident"], ("#dc2626", "📺", "episode", 11)),
        base("Reklamy po programie", "post", "count", Some(3), None, &["ad"], ("#f59e0b", "📢", "all", 20)),
        base("Blok reklamowy w filmie", "mid", "block", None, Some(120), &["ad"], ("#ea580c", "⏸", "movie", 21)),
        base("Zapowiedzi przed programem", "pre", "count", Some(1), None, &["promo"], ("#7c3aed", "🎞", "all", 30)),
        base("Wypełnienie do pełnej godziny", "tail", "duration", None, Some(300), &["ad", "promo"], ("#0d9488", "⏱", "all", 40)),
    ]
}

/// Faza 33: a film or series ident set takes the folders (and the files in
/// subfolders) whose names say films or series, so the two sets never share
/// a pool. Without any such name it keeps the category alone.
pub fn assign_by_path(preset: &mut FillerPresetRow, folders: &[db::FillerFolder], files: &[db::FillerFileRow]) {
    let kind = preset.look.content_kind.as_str();
    if !matches!(kind, "movie" | "episode") || !preset.categories.iter().any(|c| c == "ident") {
        return;
    }
    preset.folder_ids = folders.iter().filter(|f| content_kind_from_path(&f.path) == Some(kind)).map(|f| f.id).collect();
    preset.file_ids = files
        .iter()
        .filter(|f| f.effective_category == "ident" && !preset.folder_ids.contains(&f.folder_id))
        .filter(|f| {
            let root = folders.iter().find(|d| d.id == f.folder_id).map_or("", |d| d.path.as_str());
            content_kind_from_path(f.path.strip_prefix(root).unwrap_or(&f.path)) == Some(kind)
        })
        .map(|f| f.id)
        .collect();
    if preset.folder_ids.is_empty() && !preset.file_ids.is_empty() {
        // Only the files: the category alone would add every ident again.
        preset.categories.clear();
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DefaultsCreated {
    pub created: Vec<FillerPresetRow>,
}

/// Faza 30: creates the default sets (one click from "Brak zestawów").
#[utoipa::path(post,path="/api/admin/tv/fillers/presets/defaults",tag="admin",responses((status=200,body=DefaultsCreated),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn create_default_presets(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<DefaultsCreated>, TvError> {
    let pool = pool(&state)?;
    let folders = db::list_folders(&pool).await?;
    let mut files = Vec::new();
    for folder in &folders {
        files.extend(db::folder_files(&pool, folder.id).await?);
    }
    let mut created = Vec::new();
    for mut preset in default_presets() {
        assign_by_path(&mut preset, &folders, &files);
        if let Some(row) = db::save_preset(&pool, &clean_preset(preset)?).await? {
            created.push(row);
        }
    }
    state.tv_wakeup.notify_one();
    Ok(Json(DefaultsCreated { created }))
}

pub fn clean_file_settings(mut s: db::FillerFileSettings) -> Result<db::FillerFileSettings, TvError> {
    if !(1..=100).contains(&s.weight) {
        return Err(TvError::invalid("invalid_file", "weight"));
    }
    if !(1..=127).contains(&s.campaign_days) {
        return Err(TvError::invalid("invalid_file", "campaign_days"));
    }
    if s.campaign_from.zip(s.campaign_to).is_some_and(|(a, b)| a > b) {
        return Err(TvError::invalid("invalid_file", "campaign dates"));
    }
    for time in [&mut s.campaign_time_from, &mut s.campaign_time_to] {
        *time = time.take().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        if time.as_deref().is_some_and(|t| chrono::NaiveTime::parse_from_str(t, "%H:%M").is_err()) {
            return Err(TvError::invalid("invalid_file", "campaign hours"));
        }
    }
    Ok(s)
}

#[utoipa::path(get,path="/api/admin/tv/fillers/files",tag="admin",responses((status=200,body=Vec<db::FillerFileRow>),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn all_files(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<db::FillerFileRow>>, TvError> {
    Ok(Json(db::all_filler_files(&pool(&state)?).await?))
}

#[utoipa::path(put,path="/api/admin/tv/fillers/files/{id}",tag="admin",params(("id"=Uuid,Path)),request_body=db::FillerFileSettings,responses((status=200,body=db::FillerFileRow),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn update_file(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(body): Json<db::FillerFileSettings>,
) -> Result<Json<db::FillerFileRow>, TvError> {
    let settings = clean_file_settings(body)?;
    let row = db::update_filler_file(&pool(&state)?, id, &settings).await?.ok_or(TvError::new(StatusCode::NOT_FOUND, "file_not_found"))?;
    state.tv_wakeup.notify_one();
    Ok(Json(row))
}

#[utoipa::path(get,path="/api/admin/tv/fillers/presets",tag="admin",responses((status=200,body=Vec<FillerPresetRow>),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn list_presets(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<FillerPresetRow>>, TvError> {
    Ok(Json(db::list_presets(&pool(&state)?).await?))
}

/// Creates a preset (no `id`) or changes one (`id`).
#[utoipa::path(post,path="/api/admin/tv/fillers/presets",tag="admin",request_body=FillerPresetRow,responses((status=200,body=FillerPresetRow),(status=400),(status=401),(status=403),(status=409,description="name_taken")),security(("lisek_auth"=[])))]
pub async fn save_preset(_admin: AdminUser, State(state): State<SharedState>, Json(preset): Json<FillerPresetRow>) -> Result<Json<FillerPresetRow>, TvError> {
    let pool = pool(&state)?;
    let preset = clean_preset(preset)?;
    let known: Vec<Uuid> = db::list_folders(&pool).await?.into_iter().map(|f| f.id).collect();
    if preset.folder_ids.iter().any(|f| !known.contains(f)) {
        return Err(TvError::invalid("folder_not_found", "folder_ids"));
    }
    let saved = db::save_preset(&pool, &preset).await?.ok_or(TvError::new(StatusCode::CONFLICT, "name_taken"))?;
    state.tv_wakeup.notify_one();
    Ok(Json(saved))
}

#[utoipa::path(delete,path="/api/admin/tv/fillers/presets/{id}",tag="admin",params(("id"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn delete_preset(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, TvError> {
    if !db::delete_preset(&pool(&state)?, id).await? {
        return Err(TvError::new(StatusCode::NOT_FOUND, "preset_not_found"));
    }
    state.tv_wakeup.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

/// The video files under `root` (recursively), at most `MAX_FILLER_FILES`.
pub fn video_files(root: &FsPath) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let Ok(entry) = entry else { continue };
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file()
                && path.extension().and_then(|e| e.to_str()).is_some_and(|e| FILLER_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
            {
                found.push(path);
                if found.len() >= MAX_FILLER_FILES {
                    return Ok(found);
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Faza 30: the category a subfolder name suggests (`reklamy/`,
/// `identy/`, `zapowiedzi/`, `pozegnania/` and English names), nearest
/// folder first. `None`: the folder's own category applies.
pub fn category_from_path(root: &FsPath, file: &FsPath) -> Option<&'static str> {
    let relative = file.strip_prefix(root).ok()?;
    let mut dirs: Vec<String> = relative.parent()?.components().map(|c| lisek_db::text::fold(&c.as_os_str().to_string_lossy())).collect();
    dirs.reverse();
    for dir in dirs {
        let has = |words: &[&str]| words.iter().any(|w| dir.starts_with(w) || dir.contains(&format!(" {w}")) || dir.contains(&format!("_{w}")) || dir.contains(&format!("-{w}")));
        if has(&["reklam", "ads", "advert", "commercial", "spot"]) {
            return Some("ad");
        }
        if has(&["ident", "idenk", "bumper", "przeryw", "jingl", "stacj"]) {
            return Some("ident");
        }
        if has(&["zapowied", "promo", "trailer", "zwiastun"]) {
            return Some("promo");
        }
        if has(&["pozegn", "signoff", "sign-off", "koniec", "zakoncz"]) {
            return Some("signoff");
        }
    }
    None
}

/// The stored reason for an ffprobe error code.
fn probe_reason(code: &str) -> &'static str {
    match code {
        "probe_timed_out" => "probe_timed_out",
        "ffprobe_unavailable" => "ffprobe_unavailable",
        _ => "probe_failed",
    }
}

pub(crate) fn spawn_scan(state: SharedState, folder_id: Uuid, path: String) {
    tokio::spawn(async move {
        if let Err(e) = scan(&state, folder_id, &path).await {
            tracing::warn!(error = %e, folder = %path, "scanning a TV filler folder failed");
        }
    });
}

/// Lists a folder's videos, probes their duration, stores the result.
async fn scan(state: &SharedState, folder_id: Uuid, path: &str) -> Result<(), String> {
    let pool = state.pool().ok_or("server not ready")?;
    let root = PathBuf::from(path);
    let listed = tokio::task::spawn_blocking({
        let root = root.clone();
        move || video_files(&root)
    })
    .await
    .map_err(|e| e.to_string())?;
    let files = match listed {
        Ok(files) => files,
        Err(e) => {
            let message = if e.kind() == std::io::ErrorKind::NotFound { "folder_missing".to_string() } else { e.to_string() };
            db::replace_folder_files(&pool, folder_id, &[], &[], Some(&message)).await.map_err(|e| e.to_string())?;
            return Ok(());
        }
    };
    let settings = lisek_db::playback::settings(&pool).await.map_err(|e| e.to_string())?;
    let mut probed: Vec<(String, i32, Option<String>)> = Vec::with_capacity(files.len());
    let mut problems: Vec<(String, String)> = Vec::new();
    for file in files {
        let text = file.to_string_lossy().into_owned();
        match lisek_playback::transcode::probe(&file, &settings).await {
            Ok(info) if info.duration < 1.0 => problems.push((text, "too_short".into())),
            Ok(info) if info.duration >= 6.0 * 3600.0 => problems.push((text, "too_long".into())),
            Ok(info) => {
                let category = category_from_path(&root, &file).map(str::to_string);
                probed.push((text, (info.duration * 1000.0).round() as i32, category));
            }
            Err(code) => problems.push((text, probe_reason(&code).into())),
        }
    }
    let note = (!problems.is_empty()).then(|| format!("unreadable_files:{}", problems.len()));
    tracing::info!(folder = %path, files = probed.len(), unreadable = problems.len(), "TV filler folder scanned");
    db::replace_folder_files(&pool, folder_id, &probed, &problems, note.as_deref()).await.map_err(|e| e.to_string())?;
    state.tv_wakeup.notify_one();
    Ok(())
}

// ---- The builder ---------------------------------------------------------------

/// Keeps every enabled channel's timeline planned ahead: every ten minutes,
/// and straight away when an edit wakes it.
pub async fn run_builder(state: SharedState) {
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut events = state.events.subscribe();
    loop {
        if let Some(pool) = state.pool() {
            build_due(&pool, &state).await;
        }
        tokio::select! {
            () = tokio::time::sleep(BUILD_INTERVAL) => {}
            () = state.tv_wakeup.notified() => {
                // Several edits in a row become one pass.
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
            event = events.recv() => {
                // Faza 27: a finished scan changes what libraries, series
                // and saved filters hold; every channel is planned again
                // (what plays now stays, each slot keeps its place).
                if let Ok(crate::state::ServerEvent::ScanProgress { job }) = event
                    && job.status == "completed"
                    && let Some(pool) = state.pool()
                    && let Err(e) = db::mark_all_dirty(&pool).await
                {
                    tracing::warn!(error = %e, "marking TV channels for a replan failed");
                }
            }
        }
    }
}

/// Programmes not yet ended on a channel's timeline (`None` on a database error).
async fn db_items_ahead(pool: &lisek_db::PgPool, channel: uuid::Uuid) -> Option<i64> {
    lisek_db::tv_studio::items_ahead(pool, channel).await.ok()
}

pub async fn build_due(pool: &lisek_db::PgPool, state: &SharedState) {
    let due = match db::builds_due(pool, Utc::now()).await {
        Ok(due) => due,
        Err(e) => {
            tracing::warn!(error = %e, "listing TV channels to plan failed");
            return;
        }
    };
    for (channel, mode) in due {
        match db::rebuild(pool, channel, mode, Utc::now()).await {
            Ok(Some(result)) => {
                // Faza 42: a pass that planned nothing says why, once per pass
                // (the builder retries every few hours; "Zdrowie kanału" shows it too).
                if result.planned == 0 && !matches!(db_items_ahead(pool, channel).await, Some(n) if n > 0) {
                    let reason = if result.warnings.is_empty() { "the schedules give nothing to play (empty slot sources?)".to_owned() } else { result.warnings.join("; ") };
                    tracing::warn!(%channel, ?mode, %reason, "TV channel has nothing to plan");
                } else {
                    tracing::info!(%channel, ?mode, planned = result.planned, "TV timeline planned");
                }
                if mode != RebuildMode::Continue {
                    state.tv.restart_channel(channel);
                }
            }
            Ok(None) => {}
            Err(e) => tracing::warn!(%channel, error = %e, "planning a TV timeline failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> ChannelBody {
        ChannelBody {
            number: "5.1".into(),
            name: "  Kino  ".into(),
            group_title: Some("  ".into()),
            enabled: true,
            timezone: "Europe/Warsaw".into(),
            quality: "720p".into(),
            fallback_filler_id: None,
            keep_running: false,
        }
    }

    #[test]
    fn channel_numbers_are_digits_with_up_to_two_decimals() {
        for ok in ["1", "5", "12345", "5.1", "5.12"] {
            assert!(valid_number(ok), "{ok}");
        }
        for bad in ["", "0.", ".5", "5.123", "123456", "a", "5,1", "-1", "5.1.2", " 5"] {
            assert!(!valid_number(bad), "{bad}");
        }
    }

    #[test]
    fn a_channel_is_trimmed_and_checked() {
        let clean = clean_channel(body()).unwrap();
        assert_eq!((clean.name.as_str(), clean.group_title, clean.number.as_str()), ("Kino", None, "5.1"));
        for (mutate, code) in [
            (Box::new(|b: &mut ChannelBody| b.name = " ".into()) as Box<dyn Fn(&mut ChannelBody)>, "invalid_name"),
            (Box::new(|b| b.number = "x".into()), "invalid_number"),
            (Box::new(|b| b.timezone = "Mars/Base".into()), "invalid_timezone"),
            (Box::new(|b| b.quality = "4k".into()), "invalid_quality"),
        ] {
            let mut b = body();
            mutate(&mut b);
            assert_eq!(clean_channel(b).err().map(|e| e.code), Some(code));
        }
        let mut empty_number = body();
        empty_number.number = String::new();
        assert!(clean_channel(empty_number).is_ok(), "an empty number means the next free one");
    }

    type Mutation = Box<dyn Fn(&mut SlotInput)>;

    fn slot() -> SlotInput {
        SlotInput {
            start_time: Some("20:30".into()),
            start_mode: "strict".into(),
            days_of_week: 127,
            source_kind: "library".into(),
            source_id: Uuid::new_v4(),
            play_order: "shuffle".into(),
            mode: "multiple".into(),
            count: Some(3),
            duration_minutes: Some(99),
            tail_mode: "offline".into(),
            pre_filler_id: None,
            mid_filler_id: None,
            post_filler_id: None,
            tail_filler_id: None,
            title_override: None,
            in_guide: true,
            mid_mode: "none".into(),
            mid_every_minutes: Some(10),
            post_every: 1,
            filler_rules: vec![],
        }
    }

    #[test]
    fn slots_are_checked_and_unused_fields_cleared() {
        let cleaned = clean_slots(vec![slot()]).unwrap();
        assert_eq!(cleaned[0].duration_minutes, None, "a multiple slot has no duration");
        let mut flood = slot();
        flood.mode = "flood".into();
        assert_eq!(clean_slots(vec![flood]).unwrap()[0].count, None);
        let cases: Vec<Mutation> = vec![
            Box::new(|s| s.start_time = Some("25:00".into())),
            Box::new(|s| s.start_mode = "later".into()),
            Box::new(|s| s.days_of_week = 0),
            Box::new(|s| s.days_of_week = 128),
            Box::new(|s| s.source_kind = "folder".into()),
            Box::new(|s| s.play_order = "backwards".into()),
            Box::new(|s| s.count = None),
            Box::new(|s| s.count = Some(101)),
            Box::new(|s| {
                s.mode = "duration".into();
                s.duration_minutes = Some(0);
            }),
            Box::new(|s| s.mode = "loop".into()),
            Box::new(|s| s.tail_mode = "x".into()),
        ];
        for (i, mutate) in cases.iter().enumerate() {
            let mut s = slot();
            mutate(&mut s);
            let err = clean_slots(vec![slot(), s]).err().unwrap_or_else(|| panic!("case {i} should fail"));
            assert_eq!(err.code, "invalid_slot");
            assert!(err.detail.unwrap().starts_with("2:"), "the message names the slot");
        }
        assert!(clean_slots(vec![slot(); MAX_SLOTS + 1]).is_err());
    }

    #[test]
    fn filler_folders_are_absolute_paths_like_library_folders() {
        assert_eq!(clean_folder("/srv/ads/").unwrap(), "/srv/ads");
        assert!(clean_folder("ads/").is_err());
        assert!(clean_folder("   ").is_err());
        assert!(clean_folder("../etc").is_err());
    }

    #[test]
    fn breaks_and_every_nth_are_checked() {
        let cleaned = clean_slots(vec![slot()]).unwrap();
        assert_eq!(cleaned[0].mid_every_minutes, None, "no breaks: no interval kept");
        let mut every = slot();
        every.mid_mode = "interval".into();
        every.mid_every_minutes = Some(15);
        assert_eq!(clean_slots(vec![every.clone()]).unwrap()[0].mid_every_minutes, Some(15));
        for bad in [
            SlotInput { mid_every_minutes: Some(2), ..every.clone() },
            SlotInput { mid_mode: "sometimes".into(), ..slot() },
            SlotInput { post_every: 0, ..slot() },
            SlotInput { source_kind: "playlist".into(), ..slot() },
        ] {
            assert!(clean_slots(vec![bad]).is_err());
        }
        assert!(clean_slots(vec![SlotInput { source_kind: "filter".into(), mid_mode: "chapters".into(), post_every: 3, ..slot() }]).is_ok());
    }

    #[test]
    fn ad_files_filters_and_bumpers_are_checked() {
        let file = db::FillerFileSettings {
            weight: 5,
            campaign_from: None,
            campaign_to: None,
            campaign_days: 127,
            campaign_time_from: Some(" 22:00 ".into()),
            campaign_time_to: Some("".into()),
        };
        let ok = clean_file_settings(file.clone()).unwrap();
        assert_eq!((ok.campaign_time_from.as_deref(), ok.campaign_time_to), (Some("22:00"), None));
        assert!(clean_file_settings(db::FillerFileSettings { weight: 0, ..file.clone() }).is_err());
        assert!(clean_file_settings(db::FillerFileSettings { campaign_time_from: Some("25:00".into()), ..file.clone() }).is_err());
        let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 12, d);
        assert!(clean_file_settings(db::FillerFileSettings { campaign_from: day(24), campaign_to: day(20), ..file }).is_err());

        let filter = db::TvFilter {
            id: Uuid::nil(),
            name: " Komedie ".into(),
            library_ids: vec![],
            item_types: vec!["movie".into(), "movie".into()],
            genres: vec!["Komedia".into(), "komedia ".into(), " ".into()],
            tags: vec![],
            year_from: Some(1990),
            year_to: Some(1999),
            min_rating: Some(6.5),
        };
        let cleaned = clean_filter(filter.clone()).unwrap();
        assert_eq!((cleaned.name.as_str(), cleaned.item_types.len(), cleaned.genres.len()), ("Komedie", 1, 1));
        assert!(clean_filter(db::TvFilter { item_types: vec!["book".into()], ..filter.clone() }).is_err());
        assert!(clean_filter(db::TvFilter { year_from: Some(2000), ..filter.clone() }).is_err());
        assert!(clean_filter(db::TvFilter { min_rating: Some(11.0), ..filter }).is_err());

        let bumpers = db::Bumpers {
            next_up_seconds: 8,
            next_up_template: " Zaraz: {title} ".into(),
            next_up_background: "#14110a".into(),
            next_up_color: "#cca04d".into(),
            next_up_video_id: None,
            ident_preset_id: None,
            ident_every_minutes: 60,
            ident_rules: db::Json(vec![]),
        };
        let b = clean_bumpers(bumpers.clone()).unwrap();
        assert_eq!((b.next_up_template.as_str(), b.next_up_background.as_str()), ("Zaraz: {title}", "#14110A"));
        assert_eq!(b.next_up_text("Pan Tadeusz", None), "Zaraz: Pan Tadeusz");
        assert!(clean_bumpers(db::Bumpers { next_up_seconds: 31, ..bumpers.clone() }).is_err());
        assert!(clean_bumpers(db::Bumpers { next_up_color: "gold".into(), ..bumpers.clone() }).is_err());
        assert!(clean_bumpers(db::Bumpers { ident_every_minutes: 1, ..bumpers }).is_err());
    }

    #[test]
    fn subfolders_name_the_category() {
        let root = FsPath::new("/media/tv");
        assert_eq!(category_from_path(root, FsPath::new("/media/tv/Reklamy/coca.mp4")), Some("ad"));
        assert_eq!(category_from_path(root, FsPath::new("/media/tv/idenky/stacja.mp4")), Some("ident"));
        assert_eq!(category_from_path(root, FsPath::new("/media/tv/Identy stacji/a.mp4")), Some("ident"));
        assert_eq!(category_from_path(root, FsPath::new("/media/tv/zapowiedzi/2024/film.mp4")), Some("promo"), "nearest named folder counts");
        assert_eq!(category_from_path(root, FsPath::new("/media/tv/reklamy/zapowiedzi/x.mp4")), Some("promo"));
        assert_eq!(category_from_path(root, FsPath::new("/media/tv/Pożegnania/x.mp4")), Some("signoff"));
        assert_eq!(category_from_path(root, FsPath::new("/media/tv/x.mp4")), None, "files in the folder itself keep the folder's");
        assert_eq!(category_from_path(root, FsPath::new("/media/tv/inne/x.mp4")), None);
        assert_eq!(category_from_path(FsPath::new("/media/reklamy"), FsPath::new("/media/reklamy/x.mp4")), None, "the folder itself is not a subfolder");
    }

    #[test]
    fn default_presets_are_valid() {
        let presets = default_presets();
        assert_eq!(presets.len(), 6);
        for p in &presets {
            clean_preset(p.clone()).unwrap_or_else(|e| panic!("{}: {e:?}", p.name));
        }
        // Faza 33: two ident sets, blue for films, red for series.
        let film = presets.iter().find(|p| p.name == "Ident filmowy").unwrap();
        let series = presets.iter().find(|p| p.name == "Ident serialowy").unwrap();
        assert_eq!((film.look.color.as_deref(), film.look.content_kind.as_str()), (Some("#2563eb"), "movie"));
        assert_eq!((series.look.color.as_deref(), series.look.content_kind.as_str()), (Some("#dc2626"), "episode"));
        let colors: std::collections::HashSet<_> = presets.iter().map(|p| p.look.color.clone()).collect();
        assert_eq!(colors.len(), presets.len(), "every default set has its own colour");
    }

    #[test]
    fn ident_sets_take_their_folders_by_name() {
        assert_eq!(content_kind_from_path("/tv/Identy/Filmy"), Some("movie"));
        assert_eq!(content_kind_from_path("D:\\TV\\idents - SERIALE"), Some("episode"));
        assert_eq!(content_kind_from_path("/tv/identy/koncerty"), Some("concert"));
        assert_eq!(content_kind_from_path("/tv/identy"), None);
        assert_eq!(content_kind_from_path("/tv/film i serial"), None, "both: undecided");
        let folder = |n: u128, path: &str| db::FillerFolder {
            id: Uuid::from_u128(n),
            path: path.into(),
            enabled: true,
            scanned_at: None,
            file_count: 1,
            last_error: None,
            category: "ident".into(),
            total_ms: 0,
            problem_count: 0,
        };
        let file = |n: u128, folder: u128, path: &str| db::FillerFileRow {
            id: Uuid::from_u128(n),
            folder_id: Uuid::from_u128(folder),
            path: path.into(),
            duration_ms: 5000,
            settings: db::FillerFileSettings { weight: 1, campaign_from: None, campaign_to: None, campaign_days: 127, campaign_time_from: None, campaign_time_to: None },
            category: None,
            category_manual: false,
            effective_category: "ident".into(),
        };
        // Folders named for films and series.
        let folders = [folder(1, "/tv/identy/film"), folder(2, "/tv/identy/seriale")];
        let mut presets = default_presets();
        for p in &mut presets {
            assign_by_path(p, &folders, &[]);
        }
        let film = presets.iter().find(|p| p.name == "Ident filmowy").unwrap();
        assert_eq!(film.folder_ids, vec![Uuid::from_u128(1)]);
        let series = presets.iter().find(|p| p.name == "Ident serialowy").unwrap();
        assert_eq!(series.folder_ids, vec![Uuid::from_u128(2)]);
        // One folder with subfolders: single files, without the category pool.
        let one = [folder(3, "/tv/identy")];
        let files = [file(10, 3, "/tv/identy/filmy/a.mp4"), file(11, 3, "/tv/identy/seriale/b.mp4"), file(12, 3, "/tv/identy/c.mp4")];
        let mut film = default_presets().into_iter().find(|p| p.name == "Ident filmowy").unwrap();
        assign_by_path(&mut film, &one, &files);
        assert_eq!((film.file_ids.clone(), film.categories.is_empty()), (vec![Uuid::from_u128(10)], true));
        // Ads are left as they are.
        let mut ads = default_presets().into_iter().find(|p| p.name == "Reklamy po programie").unwrap();
        assign_by_path(&mut ads, &folders, &files);
        assert!(ads.folder_ids.is_empty() && ads.file_ids.is_empty());
    }

    #[test]
    fn filler_rules_are_checked() {
        use lisek_tv::{AppliesTo, FillerPosition, FillerRule};
        let rule = |position| FillerRule { id: Uuid::nil(), position, applies_to: AppliesTo::Movie, preset: None, every: 1, chance: 100, from: None, to: None, days: 127 };
        let cleaned = clean_rules(vec![rule(FillerPosition::Pre)], false).unwrap();
        assert!(!cleaned[0].id.is_nil(), "a new rule gets an id");
        assert!(clean_rules(vec![rule(FillerPosition::Ident)], false).is_err(), "no station idents in a slot");
        assert!(clean_rules(vec![rule(FillerPosition::Pre)], true).is_err(), "only idents in the channel list");
        assert!(clean_rules(vec![FillerRule { every: 0, ..rule(FillerPosition::Pre) }], false).is_err());
        assert!(clean_rules(vec![FillerRule { chance: 0, ..rule(FillerPosition::Pre) }], false).is_err());
        assert!(clean_rules(vec![FillerRule { days: 0, ..rule(FillerPosition::Pre) }], false).is_err());
        let twice = FillerRule { id: Uuid::from_u128(7), ..rule(FillerPosition::Pre) };
        assert!(clean_rules(vec![twice.clone(), twice], false).is_err());
        // A preset's colour is a colour.
        let mut p = default_presets().remove(0);
        p.look.color = Some("niebieski".into());
        assert!(clean_preset(p.clone()).is_err());
        p.look.color = Some("#ABCDEF".into());
        assert!(clean_preset(p.clone()).is_ok());
        p.look.content_kind = "anime".into();
        assert!(clean_preset(p).is_err());
    }

    #[test]
    fn presets_keep_only_the_fields_of_their_mode() {
        let preset = |mode: &str| FillerPresetRow {
            id: Uuid::nil(),
            name: " Ads ".into(),
            kind: "post".into(),
            mode: mode.into(),
            count: Some(2),
            duration_seconds: Some(60),
            pad_minutes: Some(30),
            folder_ids: vec![],
            pick: "shuffle".into(),
            min_gap: 1,
            categories: vec![],
            file_ids: vec![],
            look: db::PresetLook::default(),
        };
        let pad = clean_preset(preset("pad")).unwrap();
        assert_eq!((pad.name.as_str(), pad.count, pad.duration_seconds, pad.pad_minutes), ("Ads", None, None, Some(30)));
        let mut bad = preset("pad");
        bad.pad_minutes = Some(0);
        assert!(clean_preset(bad).is_err());
        let mut kind = preset("count");
        kind.kind = "intro".into();
        assert!(clean_preset(kind).is_err());
        let mut dup = preset("count");
        let id = Uuid::new_v4();
        dup.folder_ids = vec![id, id];
        assert_eq!(clean_preset(dup).unwrap().folder_ids, vec![id]);
    }

    #[test]
    fn a_logo_is_fitted_and_other_files_are_refused() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(1200, 300, image::Rgba([200, 160, 77, 128])).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let out = process_logo(&png).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (512, 128), "fitted, aspect kept");
        assert!(image::load_from_memory(&out).unwrap().to_rgba8().pixels().all(|p| p[3] == 128), "transparency kept");
        assert_eq!(process_logo(b"not an image"), Err("logo_invalid_image"));
    }

    #[test]
    fn the_filler_scan_lists_videos_only() {
        let dir = std::env::temp_dir().join(format!("lisek-fillers-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for name in ["a.mp4", "b.MKV", "notes.txt", "sub/c.webm", "sub/d.jpg"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let found: Vec<String> = video_files(&dir).unwrap().iter().map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(found, ["a.mp4", "b.MKV", "sub/c.webm"]);
        assert!(video_files(&dir.join("missing")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
