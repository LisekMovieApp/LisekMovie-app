//! Faza 26: own TV channels. Channels, their schedule slots, ad/bumper
//! fillers, and the generated timeline (`tv_playout_items`).
//!
//! The schedule engine (`lisek-tv`) is pure; this module feeds it from the
//! database and stores what it plans. [`rebuild`] does that in one
//! transaction under a lock on the channel's row, so a viewer (or the
//! stream) reading the timeline sees either the old timeline or the new
//! one, never half of it. "What plays at T" is one indexed lookup
//! ([`item_at`]). Everything survives a restart because the timeline and
//! the engine state live in tables.

/// Faza 33: JSON columns (filler rules) for the server crate, which has no sqlx.
pub use sqlx::types::Json;
use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use chrono::NaiveDate;
use lisek_tv::{
    Candidate, EngineState, FillerFile as EngineFile, FillerMode, FillerPreset as EnginePreset, ItemKind, PlayOrder, PlannedItem,
    ScheduleIssue, ScheduleSpec, SlotMode, SlotSpec, StartMode, TailMode,
};

use crate::{DbError, PgPool};

/// How far ahead the timeline is planned.
pub const HORIZON_HOURS: i64 = 72;
/// The builder extends a timeline once less than this much of the horizon is left planned.
const TOP_UP_AFTER_HOURS: i64 = 6;
/// Entries that ended longer ago than this are deleted.
const HISTORY_HOURS: i64 = 24;

// ---------------------------------------------------------------------
// Channels
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct TvChannel {
    pub id: Uuid,
    pub number: String,
    pub name: String,
    pub group_title: Option<String>,
    pub has_logo: bool,
    pub enabled: bool,
    pub position: i32,
    pub timezone: String,
    pub quality: String,
    pub fallback_filler_id: Option<Uuid>,
    pub keep_running: bool,
    pub schedule_version: i32,
    pub created_at: DateTime<Utc>,
    /// Faza 27: the logo on screen.
    #[sqlx(flatten)]
    pub watermark: Watermark,
    /// Faza 27: the "Coming up" card and the station ident.
    #[sqlx(flatten)]
    pub bumpers: Bumpers,
    /// Faza 27: a time-shifted copy of this channel ("+1h"), when set.
    pub timeshift_of: Option<Uuid>,
    pub timeshift_minutes: i32,
    /// Faza 49: who may watch it.
    #[sqlx(flatten)]
    pub access: ChannelAccess,
}

/// Who may watch a channel (Faza 49). On top of this an account sees only
/// channels whose whole programme it may see.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ChannelAccess {
    /// Null: every account; else only these (administrators always).
    #[serde(default)]
    pub allowed_users: Option<Vec<Uuid>>,
    /// The channel's own age rating; accounts with a lower limit do not see it.
    #[serde(default)]
    pub min_age: Option<i32>,
}

/// A channel's generated "Coming up: <title>" card and its station ident.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Bumpers {
    /// Seconds of the card before each programme; 0: none.
    pub next_up_seconds: i32,
    /// The text; `{title}` and `{subtitle}` are replaced.
    pub next_up_template: String,
    /// `#RRGGBB`.
    pub next_up_background: String,
    pub next_up_color: String,
    /// A filler file under the text instead of the colour.
    pub next_up_video_id: Option<Uuid>,
    /// A preset of station idents, played before a programme...
    pub ident_preset_id: Option<Uuid>,
    /// ...once at least this many minutes passed since the last one.
    pub ident_every_minutes: i32,
    /// Faza 33: station idents by programme kind (position `ident`); they
    /// win over `ident_preset_id` for their kind.
    #[serde(default)]
    #[schema(value_type = Vec<lisek_tv::FillerRule>)]
    pub ident_rules: sqlx::types::Json<Vec<lisek_tv::FillerRule>>,
}

impl Bumpers {
    /// What the engine adds around programmes.
    pub fn extras(&self) -> lisek_tv::Extras {
        lisek_tv::Extras {
            next_up_ms: i64::from(self.next_up_seconds.max(0)) * 1000,
            ident: self.ident_preset_id.map(|id| (id, i64::from(self.ident_every_minutes.max(1)) * 60_000)),
            ident_rules: self.ident_rules.0.iter().filter(|r| r.position == lisek_tv::FillerPosition::Ident).cloned().collect(),
        }
    }

    /// The card's text for a programme.
    pub fn next_up_text(&self, title: &str, subtitle: Option<&str>) -> String {
        self.next_up_template.replace("{title}", title).replace("{subtitle}", subtitle.unwrap_or("")).trim().to_string()
    }
}

/// The channel logo drawn over programmes (Faza 27).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Watermark {
    #[sqlx(rename = "wm_enabled")]
    pub enabled: bool,
    /// `top_left`, `top_right`, `bottom_left` or `bottom_right`.
    #[sqlx(rename = "wm_corner")]
    pub corner: String,
    /// Distance from the edges, % of the picture width.
    #[sqlx(rename = "wm_margin_pct")]
    pub margin_pct: f64,
    /// Logo width, % of the picture width.
    #[sqlx(rename = "wm_size_pct")]
    pub size_pct: f64,
    /// 0.05 (barely visible) to 1 (opaque).
    #[sqlx(rename = "wm_opacity")]
    pub opacity: f64,
    /// Seconds after the programme starts before the logo appears.
    #[sqlx(rename = "wm_delay_s")]
    pub delay_seconds: i32,
    /// Seconds before the programme ends when the logo disappears (0: never).
    #[sqlx(rename = "wm_hide_end_s")]
    pub hide_before_end_seconds: i32,
    /// Fade in/out, seconds (0: none).
    #[sqlx(rename = "wm_fade_s")]
    pub fade_seconds: f64,
}

pub const WATERMARK_CORNERS: &[&str] = &["top_left", "top_right", "bottom_left", "bottom_right"];

impl Default for Watermark {
    fn default() -> Self {
        Watermark {
            enabled: false,
            corner: "top_right".into(),
            margin_pct: 3.0,
            size_pct: 12.0,
            opacity: 0.8,
            delay_seconds: 0,
            hide_before_end_seconds: 0,
            fade_seconds: 1.0,
        }
    }
}

const CHANNEL_COLUMNS: &str = "id, number, name, group_title, (logo_path IS NOT NULL) AS has_logo, enabled, position, timezone, \
     quality, fallback_filler_id, keep_running, schedule_version, created_at, wm_enabled, wm_corner, wm_margin_pct, wm_size_pct, \
     wm_opacity, wm_delay_s, wm_hide_end_s, wm_fade_s, next_up_seconds, next_up_template, next_up_background, next_up_color, \
     next_up_video_id, ident_preset_id, ident_every_minutes, ident_rules, timeshift_of, timeshift_minutes, allowed_users, min_age";

/// The editable fields of a channel.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ChannelInput {
    pub number: String,
    pub name: String,
    pub group_title: Option<String>,
    pub enabled: bool,
    pub timezone: String,
    pub quality: String,
    pub fallback_filler_id: Option<Uuid>,
    pub keep_running: bool,
}

pub async fn list_channels(pool: &PgPool) -> Result<Vec<TvChannel>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {CHANNEL_COLUMNS} FROM tv_channels ORDER BY position, sort_number, name")))
        .fetch_all(pool)
        .await?)
}

/// How far back a stream or a "what was on" view may still reach.
const VISIBLE_PAST_MINUTES: i32 = 30;

/// Faza 49 (SEC-017): the enabled channels an account may watch.
///
/// Everybody on a channel shares one stream, so a programme cannot be hidden
/// from a single viewer: a channel is there only when *everything* it plays
/// from now to the end of its plan is allowed (`lisek_visible`, the rule of
/// the catalogue). A time-shifted copy follows the channel it copies.
/// `only`: just this channel.
pub async fn visible_channels(pool: &PgPool, user_id: Uuid, is_admin: bool, access: &crate::access::Restrictions, only: Option<Uuid>) -> Result<Vec<Uuid>, DbError> {
    let (libraries, max_age, block_unrated) = access.binds();
    Ok(sqlx::query_scalar(
        "SELECT c.id FROM tv_channels c \
         LEFT JOIN tv_channels s ON s.id = c.timeshift_of \
         WHERE c.enabled AND ($6::uuid IS NULL OR c.id = $6) AND ($2 OR ( \
             (c.allowed_users IS NULL OR $1 = ANY (c.allowed_users)) AND (s.allowed_users IS NULL OR $1 = ANY (s.allowed_users)) \
             AND ($4::int IS NULL OR (COALESCE(c.min_age, 0) <= $4 AND COALESCE(s.min_age, 0) <= $4)) \
             AND (($3::uuid[] IS NULL AND $4::int IS NULL) OR NOT EXISTS ( \
                 SELECT 1 FROM (SELECT DISTINCT p.media_item_id FROM tv_playout_items p \
                     WHERE p.channel_id = COALESCE(c.timeshift_of, c.id) AND p.media_item_id IS NOT NULL \
                       AND p.ends_at > now() - ($7 + CASE WHEN c.timeshift_of IS NULL THEN 0 ELSE c.timeshift_minutes END) * interval '1 minute') played \
                 JOIN media_items m ON m.id = played.media_item_id \
                 WHERE NOT lisek_visible(m.library_id, m.age_rating, $3, $4, $5)))))",
    )
    .bind(user_id)
    .bind(is_admin)
    .bind(libraries)
    .bind(max_age)
    .bind(block_unrated)
    .bind(only)
    .bind(VISIBLE_PAST_MINUTES)
    .fetch_all(pool)
    .await?)
}

/// Which of `items` the account may see (older programmes in the guide).
pub async fn visible_items(pool: &PgPool, items: &[Uuid], access: &crate::access::Restrictions) -> Result<Vec<Uuid>, DbError> {
    let (libraries, max_age, block_unrated) = access.binds();
    Ok(sqlx::query_scalar("SELECT id FROM media_items WHERE id = ANY($1) AND lisek_visible(library_id, age_rating, $2, $3, $4)")
        .bind(items)
        .bind(libraries)
        .bind(max_age)
        .bind(block_unrated)
        .fetch_all(pool)
        .await?)
}

pub async fn set_access(pool: &PgPool, id: Uuid, access: &ChannelAccess) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE tv_channels SET allowed_users = $2, min_age = $3, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(access.allowed_users.as_deref())
        .bind(access.min_age)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

pub async fn get_channel(pool: &PgPool, id: Uuid) -> Result<Option<TvChannel>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {CHANNEL_COLUMNS} FROM tv_channels WHERE id = $1"))).bind(id).fetch_optional(pool).await?)
}

/// Whether another channel already has this number.
pub async fn number_taken(pool: &PgPool, number: &str, except: Option<Uuid>) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM tv_channels WHERE number = $1 AND ($2::uuid IS NULL OR id <> $2))")
        .bind(number)
        .bind(except)
        .fetch_one(pool)
        .await?)
}

/// The smallest free whole number from 1, for a channel added without one.
pub async fn next_free_number(pool: &PgPool) -> Result<String, DbError> {
    let taken: Vec<String> = sqlx::query_scalar("SELECT number FROM tv_channels").fetch_all(pool).await?;
    let mut n = 1;
    while taken.iter().any(|t| t == &n.to_string()) {
        n += 1;
    }
    Ok(n.to_string())
}

pub async fn create_channel(pool: &PgPool, input: &ChannelInput) -> Result<TvChannel, DbError> {
    let mut tx = pool.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO tv_channels (number, name, group_title, enabled, position, timezone, quality, fallback_filler_id, keep_running) \
         VALUES ($1, $2, $3, $4, (SELECT COALESCE(MAX(position) + 1, 0) FROM tv_channels), $5, $6, $7, $8) RETURNING id",
    )
    .bind(&input.number)
    .bind(&input.name)
    .bind(&input.group_title)
    .bind(input.enabled)
    .bind(&input.timezone)
    .bind(&input.quality)
    .bind(input.fallback_filler_id)
    .bind(input.keep_running)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO tv_channel_state (channel_id) VALUES ($1)").bind(id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO tv_schedules (channel_id, name, is_default, position) VALUES ($1, $2, true, 0)")
        .bind(id)
        .bind(DEFAULT_SCHEDULE_NAME)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    get_channel(pool, id).await?.ok_or_else(|| DbError::Other("channel vanished".into()))
}

/// Updates a channel. A changed time zone changes what fixed start times
/// mean, so it counts as a schedule edit. `None`: no such channel.
pub async fn update_channel(pool: &PgPool, id: Uuid, input: &ChannelInput) -> Result<Option<TvChannel>, DbError> {
    let updated = sqlx::query(
        "UPDATE tv_channels SET number = $2, name = $3, group_title = $4, enabled = $5, \
             schedule_version = schedule_version + (timezone IS DISTINCT FROM $6)::int, \
             timezone = $6, quality = $7, fallback_filler_id = $8, keep_running = $9, updated_at = now() \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&input.number)
    .bind(&input.name)
    .bind(&input.group_title)
    .bind(input.enabled)
    .bind(&input.timezone)
    .bind(&input.quality)
    .bind(input.fallback_filler_id)
    .bind(input.keep_running)
    .execute(pool)
    .await?
    .rows_affected();
    if updated == 0 {
        return Ok(None);
    }
    get_channel(pool, id).await
}

/// Deletes a channel with its slots, state and timeline. The logo path
/// (to delete the file) is returned.
pub async fn delete_channel(pool: &PgPool, id: Uuid) -> Result<Option<Option<String>>, DbError> {
    let row: Option<(Option<String>,)> = sqlx::query_as("DELETE FROM tv_channels WHERE id = $1 RETURNING logo_path")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| r.0))
}

/// Stores the new order: `ids` first, in that order.
pub async fn reorder_channels(pool: &PgPool, ids: &[Uuid]) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    for (position, id) in ids.iter().enumerate() {
        sqlx::query("UPDATE tv_channels SET position = $2 WHERE id = $1").bind(id).bind(position as i32).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Stores a channel's watermark settings. `false`: no such channel.
pub async fn set_watermark(pool: &PgPool, id: Uuid, w: &Watermark) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "UPDATE tv_channels SET wm_enabled = $2, wm_corner = $3, wm_margin_pct = $4, wm_size_pct = $5, wm_opacity = $6, \
             wm_delay_s = $7, wm_hide_end_s = $8, wm_fade_s = $9, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(w.enabled)
    .bind(&w.corner)
    .bind(w.margin_pct)
    .bind(w.size_pct)
    .bind(w.opacity)
    .bind(w.delay_seconds)
    .bind(w.hide_before_end_seconds)
    .bind(w.fade_seconds)
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}

/// Stores a channel's card and ident settings (a schedule edit: the
/// timeline changes). `false`: no such channel.
pub async fn set_bumpers(pool: &PgPool, id: Uuid, b: &Bumpers) -> Result<bool, DbError> {
    let done = sqlx::query(
        "UPDATE tv_channels SET next_up_seconds = $2, next_up_template = $3, next_up_background = $4, next_up_color = $5, \
             next_up_video_id = $6, ident_preset_id = $7, ident_every_minutes = $8, ident_rules = $9, schedule_version = schedule_version + 1, \
             updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(b.next_up_seconds)
    .bind(&b.next_up_template)
    .bind(&b.next_up_background)
    .bind(&b.next_up_color)
    .bind(b.next_up_video_id)
    .bind(b.ident_preset_id)
    .bind(b.ident_every_minutes)
    .bind(&b.ident_rules)
    .execute(pool)
    .await?
    .rows_affected()
        > 0;
    Ok(done)
}

/// A filler file's path and length (the "Coming up" background).
pub async fn filler_file(pool: &PgPool, id: Uuid) -> Result<Option<(String, i32)>, DbError> {
    Ok(sqlx::query_as("SELECT path, duration_ms FROM tv_filler_files WHERE id = $1").bind(id).fetch_optional(pool).await?)
}

/// Makes a channel a time-shifted copy of another one (or a normal channel
/// again with `None`). The caller checks that `source` is a normal channel.
pub async fn set_timeshift(pool: &PgPool, id: Uuid, source: Option<Uuid>, minutes: i32) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    let done = sqlx::query(
        "UPDATE tv_channels SET timeshift_of = $2, timeshift_minutes = $3, schedule_version = schedule_version + 1, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(source)
    .bind(minutes)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    if done && source.is_some() {
        // Its own timeline is not used any more.
        sqlx::query("DELETE FROM tv_playout_items WHERE channel_id = $1").bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(done)
}

/// The channel whose timeline `id` plays, and how much later.
async fn timeline_of(pool: &PgPool, id: Uuid) -> Result<(Uuid, Duration), DbError> {
    let row: Option<(Option<Uuid>, i32)> = sqlx::query_as("SELECT timeshift_of, timeshift_minutes FROM tv_channels WHERE id = $1").bind(id).fetch_optional(pool).await?;
    Ok(match row {
        Some((Some(source), minutes)) => (source, Duration::minutes(i64::from(minutes))),
        _ => (id, Duration::zero()),
    })
}

fn shifted(mut e: PlayoutEntry, by: Duration) -> PlayoutEntry {
    e.starts_at += by;
    e.ends_at += by;
    e
}

pub async fn logo_path(pool: &PgPool, id: Uuid) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar("SELECT logo_path FROM tv_channels WHERE id = $1").bind(id).fetch_optional(pool).await?.flatten())
}

pub async fn set_logo_path(pool: &PgPool, id: Uuid, path: Option<&str>) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE tv_channels SET logo_path = $2, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(path)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

// ---------------------------------------------------------------------
// Slots
// ---------------------------------------------------------------------

/// A schedule slot as the admin edits it.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SlotInput {
    /// Local time of day, `HH:MM`; none: right after the slot before.
    #[serde(default)]
    pub start_time: Option<String>,
    pub start_mode: String,
    pub days_of_week: i16,
    pub source_kind: String,
    pub source_id: Uuid,
    pub play_order: String,
    pub mode: String,
    pub count: Option<i32>,
    pub duration_minutes: Option<i32>,
    pub tail_mode: String,
    pub pre_filler_id: Option<Uuid>,
    pub mid_filler_id: Option<Uuid>,
    pub post_filler_id: Option<Uuid>,
    pub tail_filler_id: Option<Uuid>,
    pub title_override: Option<String>,
    pub in_guide: bool,
    /// Faza 27: breaks inside each programme: `none`, `interval`
    /// (every `mid_every_minutes`) or `chapters`; filled by `mid_filler_id`.
    #[serde(default = "mid_none")]
    pub mid_mode: String,
    #[serde(default)]
    pub mid_every_minutes: Option<i32>,
    /// The post filler after every N-th programme (1: after each).
    #[serde(default = "one")]
    pub post_every: i32,
    /// Faza 33: fillers by programme kind (film, episode, concert); for a
    /// kind they win over the plain fields above (which count as "all").
    #[serde(default)]
    pub filler_rules: Vec<lisek_tv::FillerRule>,
}

fn mid_none() -> String {
    "none".into()
}

fn one() -> i32 {
    1
}

/// A stored slot, with the name of its source for display.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Slot {
    pub id: Uuid,
    pub position: i32,
    #[serde(flatten)]
    pub slot: SlotInput,
    /// Name of the library, series, film or collection; none if it is gone.
    pub source_label: Option<String>,
}

#[derive(sqlx::FromRow)]
struct SlotRow {
    id: Uuid,
    position: i32,
    start_time: Option<NaiveTime>,
    start_mode: String,
    days_of_week: i16,
    source_kind: String,
    source_id: Uuid,
    play_order: String,
    mode: String,
    count: Option<i32>,
    duration_minutes: Option<i32>,
    tail_mode: String,
    pre_filler_id: Option<Uuid>,
    mid_filler_id: Option<Uuid>,
    post_filler_id: Option<Uuid>,
    tail_filler_id: Option<Uuid>,
    title_override: Option<String>,
    in_guide: bool,
    mid_mode: String,
    mid_every_minutes: Option<i32>,
    post_every: i32,
    filler_rules: sqlx::types::Json<Vec<lisek_tv::FillerRule>>,
}

const SLOT_COLUMNS: &str = "id, position, start_time, start_mode, days_of_week, source_kind, source_id, play_order, mode, count, \
     duration_minutes, tail_mode, pre_filler_id, mid_filler_id, post_filler_id, tail_filler_id, title_override, in_guide, mid_mode, \
     mid_every_minutes, post_every, filler_rules";

fn slot_from_row(r: SlotRow) -> (Uuid, i32, SlotInput) {
    (
        r.id,
        r.position,
        SlotInput {
            start_time: r.start_time.map(|t| t.format("%H:%M").to_string()),
            start_mode: r.start_mode,
            days_of_week: r.days_of_week,
            source_kind: r.source_kind,
            source_id: r.source_id,
            play_order: r.play_order,
            mode: r.mode,
            count: r.count,
            duration_minutes: r.duration_minutes,
            tail_mode: r.tail_mode,
            pre_filler_id: r.pre_filler_id,
            mid_filler_id: r.mid_filler_id,
            post_filler_id: r.post_filler_id,
            tail_filler_id: r.tail_filler_id,
            title_override: r.title_override,
            in_guide: r.in_guide,
            mid_mode: r.mid_mode,
            mid_every_minutes: r.mid_every_minutes,
            post_every: r.post_every,
            filler_rules: r.filler_rules.0,
        },
    )
}

async fn slots_of(conn: &mut PgConnection, schedule_id: Uuid) -> Result<Vec<(Uuid, i32, SlotInput)>, DbError> {
    let rows: Vec<SlotRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {SLOT_COLUMNS} FROM tv_slots WHERE schedule_id = $1 ORDER BY position")))
        .bind(schedule_id)
        .fetch_all(conn)
        .await?;
    Ok(rows.into_iter().map(slot_from_row).collect())
}

/// The slots of a channel's default schedule (the Faza 26 API).
pub async fn list_slots(pool: &PgPool, channel_id: Uuid) -> Result<Vec<Slot>, DbError> {
    match default_schedule(pool, channel_id).await? {
        Some(schedule) => list_schedule_slots(pool, schedule).await,
        None => Ok(Vec::new()),
    }
}

/// The slots of a schedule in order, with their source names.
pub async fn list_schedule_slots(pool: &PgPool, schedule_id: Uuid) -> Result<Vec<Slot>, DbError> {
    let mut conn = pool.acquire().await?;
    let mut out = Vec::new();
    for (id, position, slot) in slots_of(&mut conn, schedule_id).await? {
        let source_label = source_label(&mut conn, &slot.source_kind, slot.source_id).await?;
        out.push(Slot { id, position, slot, source_label });
    }
    Ok(out)
}

fn parse_start(value: &Option<String>) -> Option<NaiveTime> {
    value.as_deref().and_then(|v| NaiveTime::parse_from_str(v, "%H:%M").ok())
}

async fn insert_slots(tx: &mut PgConnection, channel_id: Uuid, schedule_id: Uuid, slots: &[SlotInput]) -> Result<(), DbError> {
    for (position, s) in slots.iter().enumerate() {
        sqlx::query(
            "INSERT INTO tv_slots (channel_id, position, start_time, start_mode, days_of_week, source_kind, source_id, play_order, mode, \
                 count, duration_minutes, tail_mode, pre_filler_id, mid_filler_id, post_filler_id, tail_filler_id, title_override, in_guide, schedule_id, \
                 mid_mode, mid_every_minutes, post_every, filler_rules) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23)",
        )
        .bind(channel_id)
        .bind(position as i32)
        .bind(parse_start(&s.start_time))
        .bind(&s.start_mode)
        .bind(s.days_of_week)
        .bind(&s.source_kind)
        .bind(s.source_id)
        .bind(&s.play_order)
        .bind(&s.mode)
        .bind(s.count)
        .bind(s.duration_minutes)
        .bind(&s.tail_mode)
        .bind(s.pre_filler_id)
        .bind(s.mid_filler_id)
        .bind(s.post_filler_id)
        .bind(s.tail_filler_id)
        .bind(s.title_override.as_deref().map(str::trim).filter(|t| !t.is_empty()))
        .bind(s.in_guide)
        .bind(schedule_id)
        .bind(&s.mid_mode)
        .bind(if s.mid_mode == "interval" { s.mid_every_minutes } else { None })
        .bind(s.post_every)
        .bind(sqlx::types::Json(&s.filler_rules))
        .execute(&mut *tx)
        .await?;
    }
    schedule_edited(tx, channel_id).await
}

/// Any change to a channel's schedules: the builder plans it again.
async fn schedule_edited(tx: &mut PgConnection, channel_id: Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE tv_channels SET schedule_version = schedule_version + 1, updated_at = now() WHERE id = $1")
        .bind(channel_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE tv_channel_state SET dirty = true WHERE channel_id = $1").bind(channel_id).execute(&mut *tx).await?;
    Ok(())
}

/// Replaces the slots of a channel's default schedule (the Faza 26 API).
/// `false`: no such channel.
pub async fn replace_slots(pool: &PgPool, channel_id: Uuid, slots: &[SlotInput]) -> Result<bool, DbError> {
    match default_schedule(pool, channel_id).await? {
        Some(schedule) => Ok(replace_schedule_slots(pool, schedule, slots).await?.is_some()),
        None => Ok(false),
    }
}

/// Replaces the slots of one schedule. `None`: no such schedule.
pub async fn replace_schedule_slots(pool: &PgPool, schedule_id: Uuid, slots: &[SlotInput]) -> Result<Option<Uuid>, DbError> {
    let mut tx = pool.begin().await?;
    let Some(channel_id) = lock_schedule(&mut tx, schedule_id).await? else { return Ok(None) };
    sqlx::query("DELETE FROM tv_slots WHERE schedule_id = $1").bind(schedule_id).execute(&mut *tx).await?;
    insert_slots(&mut tx, channel_id, schedule_id, slots).await?;
    tx.commit().await?;
    Ok(Some(channel_id))
}

/// Locks the channel of a schedule (every schedule edit and every rebuild
/// of a channel queue up on its row). Returns the channel.
async fn lock_schedule(tx: &mut PgConnection, schedule_id: Uuid) -> Result<Option<Uuid>, DbError> {
    let channel: Option<Uuid> = sqlx::query_scalar("SELECT channel_id FROM tv_schedules WHERE id = $1").bind(schedule_id).fetch_optional(&mut *tx).await?;
    let Some(channel) = channel else { return Ok(None) };
    sqlx::query("SELECT id FROM tv_channels WHERE id = $1 FOR UPDATE").bind(channel).execute(&mut *tx).await?;
    Ok(Some(channel))
}

/// Copies every schedule of `from` onto `to`, replacing what `to` had
/// (the default's slots go into the default). `false`: one of the
/// channels does not exist.
pub async fn copy_schedule(pool: &PgPool, from: Uuid, to: Uuid) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    let both: i64 = sqlx::query_scalar("SELECT count(*) FROM tv_channels WHERE id = ANY($1)").bind(vec![from, to]).fetch_one(&mut *tx).await?;
    if both < 2 || from == to {
        return Ok(from == to && both == 1);
    }
    sqlx::query("SELECT id FROM tv_channels WHERE id = ANY($1) ORDER BY id FOR UPDATE").bind(vec![from, to]).execute(&mut *tx).await?;
    let sources = schedules_of(&mut tx, from).await?;
    sqlx::query("DELETE FROM tv_schedules WHERE channel_id = $1 AND NOT is_default").bind(to).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM tv_slots WHERE channel_id = $1").bind(to).execute(&mut *tx).await?;
    let target_default: Uuid = sqlx::query_scalar("SELECT id FROM tv_schedules WHERE channel_id = $1 AND is_default").bind(to).fetch_one(&mut *tx).await?;
    for schedule in sources {
        let slots: Vec<SlotInput> = slots_of(&mut tx, schedule.id).await?.into_iter().map(|(_, _, s)| s).collect();
        let target = if schedule.is_default { target_default } else { insert_schedule(&mut tx, to, &schedule.input(), schedule.position).await? };
        insert_slots(&mut tx, to, target, &slots).await?;
    }
    schedule_edited(&mut tx, to).await?;
    tx.commit().await?;
    Ok(true)
}

// ---------------------------------------------------------------------
// Schedules (ramówki), Faza 27
// ---------------------------------------------------------------------

/// The name the default schedule gets (migration and new channels).
pub const DEFAULT_SCHEDULE_NAME: &str = "Domyślna";

/// A schedule as stored.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Schedule {
    pub id: Uuid,
    pub channel_id: Uuid,
    pub name: String,
    pub color: String,
    pub days_of_week: i16,
    pub priority: i32,
    pub date_from: Option<NaiveDate>,
    pub date_to: Option<NaiveDate>,
    pub enabled: bool,
    pub is_default: bool,
    pub position: i32,
    pub slot_count: i64,
}

impl Schedule {
    pub fn input(&self) -> ScheduleInput {
        ScheduleInput {
            name: self.name.clone(),
            color: self.color.clone(),
            days_of_week: self.days_of_week,
            priority: self.priority,
            date_from: self.date_from,
            date_to: self.date_to,
            enabled: self.enabled,
        }
    }
}

/// The editable fields of a schedule.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ScheduleInput {
    pub name: String,
    pub color: String,
    pub days_of_week: i16,
    pub priority: i32,
    #[serde(default)]
    pub date_from: Option<NaiveDate>,
    #[serde(default)]
    pub date_to: Option<NaiveDate>,
    pub enabled: bool,
}

const SCHEDULE_COLUMNS: &str = "s.id, s.channel_id, s.name, s.color, s.days_of_week, s.priority, s.date_from, s.date_to, s.enabled, s.is_default, \
     s.position, (SELECT count(*) FROM tv_slots t WHERE t.schedule_id = s.id) AS slot_count";

async fn schedules_of(conn: &mut PgConnection, channel_id: Uuid) -> Result<Vec<Schedule>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {SCHEDULE_COLUMNS} FROM tv_schedules s WHERE s.channel_id = $1 ORDER BY s.is_default DESC, s.position, s.created_at"
    )))
    .bind(channel_id)
    .fetch_all(conn)
    .await?)
}

/// The schedules of a channel: the default first, then in list order.
pub async fn list_schedules(pool: &PgPool, channel_id: Uuid) -> Result<Vec<Schedule>, DbError> {
    let mut conn = pool.acquire().await?;
    schedules_of(&mut conn, channel_id).await
}

pub async fn get_schedule(pool: &PgPool, id: Uuid) -> Result<Option<Schedule>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {SCHEDULE_COLUMNS} FROM tv_schedules s WHERE s.id = $1")))
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

pub async fn default_schedule(pool: &PgPool, channel_id: Uuid) -> Result<Option<Uuid>, DbError> {
    Ok(sqlx::query_scalar("SELECT id FROM tv_schedules WHERE channel_id = $1 AND is_default").bind(channel_id).fetch_optional(pool).await?)
}

async fn insert_schedule(tx: &mut PgConnection, channel_id: Uuid, input: &ScheduleInput, position: i32) -> Result<Uuid, DbError> {
    Ok(sqlx::query_scalar(
        "INSERT INTO tv_schedules (channel_id, name, color, days_of_week, priority, date_from, date_to, enabled, position) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
    )
    .bind(channel_id)
    .bind(&input.name)
    .bind(&input.color)
    .bind(input.days_of_week)
    .bind(input.priority)
    .bind(input.date_from)
    .bind(input.date_to)
    .bind(input.enabled)
    .bind(position)
    .fetch_one(&mut *tx)
    .await?)
}

/// Adds a schedule at the end of a channel's list. `None`: no such channel.
pub async fn create_schedule(pool: &PgPool, channel_id: Uuid, input: &ScheduleInput) -> Result<Option<Schedule>, DbError> {
    let mut tx = pool.begin().await?;
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM tv_channels WHERE id = $1 FOR UPDATE").bind(channel_id).fetch_optional(&mut *tx).await?;
    if exists.is_none() {
        return Ok(None);
    }
    let position: i32 = sqlx::query_scalar("SELECT COALESCE(MAX(position) + 1, 1) FROM tv_schedules WHERE channel_id = $1").bind(channel_id).fetch_one(&mut *tx).await?;
    let id = insert_schedule(&mut tx, channel_id, input, position).await?;
    schedule_edited(&mut tx, channel_id).await?;
    tx.commit().await?;
    get_schedule(pool, id).await
}

/// Updates a schedule. The default keeps being on (it is the fallback)
/// and its days do not matter. `None`: no such schedule.
pub async fn update_schedule(pool: &PgPool, id: Uuid, input: &ScheduleInput) -> Result<Option<Schedule>, DbError> {
    let mut tx = pool.begin().await?;
    let Some(channel_id) = lock_schedule(&mut tx, id).await? else { return Ok(None) };
    sqlx::query(
        "UPDATE tv_schedules SET name = $2, color = $3, days_of_week = CASE WHEN is_default THEN 127 ELSE $4 END, priority = $5, \
             date_from = CASE WHEN is_default THEN NULL ELSE $6 END, date_to = CASE WHEN is_default THEN NULL ELSE $7 END, \
             enabled = is_default OR $8 WHERE id = $1",
    )
    .bind(id)
    .bind(&input.name)
    .bind(&input.color)
    .bind(input.days_of_week)
    .bind(input.priority)
    .bind(input.date_from)
    .bind(input.date_to)
    .bind(input.enabled)
    .execute(&mut *tx)
    .await?;
    schedule_edited(&mut tx, channel_id).await?;
    tx.commit().await?;
    get_schedule(pool, id).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteSchedule {
    Deleted,
    NotFound,
    /// The default schedule cannot be deleted.
    IsDefault,
}

pub async fn delete_schedule(pool: &PgPool, id: Uuid) -> Result<DeleteSchedule, DbError> {
    let mut tx = pool.begin().await?;
    let Some(channel_id) = lock_schedule(&mut tx, id).await? else { return Ok(DeleteSchedule::NotFound) };
    let is_default: bool = sqlx::query_scalar("SELECT is_default FROM tv_schedules WHERE id = $1").bind(id).fetch_one(&mut *tx).await?;
    if is_default {
        return Ok(DeleteSchedule::IsDefault);
    }
    sqlx::query("DELETE FROM tv_schedules WHERE id = $1").bind(id).execute(&mut *tx).await?;
    schedule_edited(&mut tx, channel_id).await?;
    tx.commit().await?;
    Ok(DeleteSchedule::Deleted)
}

/// Stores the order of a channel's non-default schedules (`ids` first).
pub async fn reorder_schedules(pool: &PgPool, channel_id: Uuid, ids: &[Uuid]) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT id FROM tv_channels WHERE id = $1 FOR UPDATE").bind(channel_id).execute(&mut *tx).await?;
    for (position, id) in ids.iter().enumerate() {
        sqlx::query("UPDATE tv_schedules SET position = $3 WHERE id = $1 AND channel_id = $2 AND NOT is_default")
            .bind(id)
            .bind(channel_id)
            .bind(position as i32 + 1)
            .execute(&mut *tx)
            .await?;
    }
    schedule_edited(&mut tx, channel_id).await?;
    tx.commit().await?;
    Ok(())
}

/// Copies one schedule with its slots to a channel (the same one or
/// another) as a new, non-default schedule called `name`. `None`: the
/// schedule or the channel does not exist.
pub async fn duplicate_schedule(pool: &PgPool, id: Uuid, to_channel: Uuid, name: &str) -> Result<Option<Schedule>, DbError> {
    let mut tx = pool.begin().await?;
    let Some(source) = sqlx::query_as::<_, Schedule>(sqlx::AssertSqlSafe(format!("SELECT {SCHEDULE_COLUMNS} FROM tv_schedules s WHERE s.id = $1")))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
    else {
        return Ok(None);
    };
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM tv_channels WHERE id = $1 FOR UPDATE").bind(to_channel).fetch_optional(&mut *tx).await?;
    if exists.is_none() {
        return Ok(None);
    }
    let slots: Vec<SlotInput> = slots_of(&mut tx, id).await?.into_iter().map(|(_, _, s)| s).collect();
    let mut input = source.input();
    input.name = name.to_string();
    if source.is_default {
        input.days_of_week = 127;
    }
    let position: i32 = sqlx::query_scalar("SELECT COALESCE(MAX(position) + 1, 1) FROM tv_schedules WHERE channel_id = $1").bind(to_channel).fetch_one(&mut *tx).await?;
    let new_id = insert_schedule(&mut tx, to_channel, &input, position).await?;
    insert_slots(&mut tx, to_channel, new_id, &slots).await?;
    tx.commit().await?;
    get_schedule(pool, new_id).await
}

/// The engine's view of a channel's schedules, with every slot resolved.
pub(crate) async fn engine_schedules(conn: &mut PgConnection, channel_id: Uuid) -> Result<Vec<ScheduleSpec>, DbError> {
    let mut out = Vec::new();
    for schedule in schedules_of(&mut *conn, channel_id).await? {
        let rows = slots_of(&mut *conn, schedule.id).await?;
        let mut candidate_lists = Vec::with_capacity(rows.len());
        for (_, _, slot) in &rows {
            candidate_lists.push(candidates(&mut *conn, &slot.source_kind, slot.source_id).await?);
        }
        out.push(ScheduleSpec {
            id: schedule.id,
            is_default: schedule.is_default,
            enabled: schedule.enabled,
            days_of_week: (schedule.days_of_week & 127) as u8,
            priority: schedule.priority,
            position: schedule.position,
            date_from: schedule.date_from,
            date_to: schedule.date_to,
            slots: engine_slots(rows, candidate_lists),
        });
    }
    Ok(out)
}

/// Which schedule is in force on each day, and the warnings about them.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct WeekPlan {
    pub days: Vec<PlanDay>,
    pub issues: Vec<ScheduleIssue>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PlanDay {
    pub date: NaiveDate,
    pub schedule_id: Option<Uuid>,
}

/// `days` local days from `from` (the schedule rules without the slots'
/// contents). `None`: no such channel.
pub async fn week_plan(pool: &PgPool, channel_id: Uuid, from: NaiveDate, days: u32) -> Result<Option<WeekPlan>, DbError> {
    let mut conn = pool.acquire().await?;
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM tv_channels WHERE id = $1").bind(channel_id).fetch_optional(&mut *conn).await?;
    if exists.is_none() {
        return Ok(None);
    }
    // Only the rules matter here: slots are left empty except to tell
    // which schedules have none.
    let mut specs = Vec::new();
    for s in schedules_of(&mut conn, channel_id).await? {
        specs.push(ScheduleSpec {
            id: s.id,
            is_default: s.is_default,
            enabled: s.enabled,
            days_of_week: (s.days_of_week & 127) as u8,
            priority: s.priority,
            position: s.position,
            date_from: s.date_from,
            date_to: s.date_to,
            slots: if s.slot_count > 0 { vec![placeholder_slot()] } else { Vec::new() },
        });
    }
    let days = lisek_tv::day_plan(&specs, from, days).into_iter().map(|(date, schedule_id)| PlanDay { date, schedule_id }).collect();
    Ok(Some(WeekPlan { days, issues: lisek_tv::schedule_issues(&specs) }))
}

fn placeholder_slot() -> SlotSpec {
    SlotSpec {
        id: Uuid::nil(),
        start_time: None,
        start_mode: StartMode::Strict,
        days_of_week: 127,
        play_order: PlayOrder::Chronological,
        mode: SlotMode::One,
        count: 1,
        duration_minutes: 30,
        tail_mode: TailMode::Offline,
        pre_filler: None,
        post_filler: None,
        tail_filler: None,
        title_override: None,
        in_guide: true,
        candidates: Vec::new(),
        mid_filler: None,
        mid_breaks: lisek_tv::MidBreaks::None,
        post_every: 1,
        rules: Vec::new(),
    }
}

// ---------------------------------------------------------------------
// Sources: what a slot can play
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct SourceHit {
    /// `library`, `series`, `movie` or `collection`.
    pub kind: String,
    pub id: Uuid,
    pub title: String,
    /// "12 odcinków", the year, the library type...
    pub detail: Option<String>,
}

/// Libraries, series, films and collections matching `query` (all of the
/// first few when empty).
pub async fn search_sources(pool: &PgPool, query: &str, limit: i64) -> Result<Vec<SourceHit>, DbError> {
    let like = format!("%{}%", query.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    Ok(sqlx::query_as(
        "SELECT * FROM ( \
            SELECT 'library'::text AS kind, id, name || coalesce(' · ' || subtitle, '') AS title, library_type AS detail, 0 AS rank FROM libraries \
                WHERE library_type IN ('movies', 'tv_shows', 'concerts') AND (name ILIKE $1 OR subtitle ILIKE $1) \
            UNION ALL \
            SELECT 'series', id, title, episode_count::text, 1 FROM series WHERE title ILIKE $1 \
            UNION ALL \
            SELECT 'collection', id, name, NULL, 2 FROM collections WHERE name ILIKE $1 \
            UNION ALL \
            SELECT 'filter', id, name, NULL, 2 FROM tv_filters WHERE name ILIKE $1 \
            UNION ALL \
            SELECT 'movie', id, title, year::text, 3 FROM media_items WHERE item_type = 'movie' AND title ILIKE $1 \
         ) hits ORDER BY rank, title LIMIT $2",
    )
    .bind(like)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// The id of a slot source in this installation: `id` when it exists,
/// else the source of that kind whose name is `label` (ignoring case) — a
/// channel imported from another installation keeps what it can.
pub async fn resolve_source(pool: &PgPool, kind: &str, id: Uuid, label: Option<&str>) -> Result<Option<Uuid>, DbError> {
    let mut conn = pool.acquire().await?;
    if source_label(&mut conn, kind, id).await?.is_some() {
        return Ok(Some(id));
    }
    let Some(label) = label.map(str::trim).filter(|l| !l.is_empty()) else { return Ok(None) };
    let sql = match kind {
        "library" => "SELECT id FROM libraries WHERE lower(name) = lower($1) AND library_type IN ('movies', 'tv_shows', 'concerts') ORDER BY id LIMIT 1",
        "series" => "SELECT id FROM series WHERE lower(title) = lower($1) ORDER BY id LIMIT 1",
        "movie" => "SELECT id FROM media_items WHERE item_type = 'movie' AND lower(title) = lower($1) ORDER BY id LIMIT 1",
        "collection" => "SELECT id FROM collections WHERE lower(name) = lower($1) ORDER BY id LIMIT 1",
        "filter" => "SELECT id FROM tv_filters WHERE lower(name) = lower($1) ORDER BY id LIMIT 1",
        _ => return Ok(None),
    };
    Ok(sqlx::query_scalar(sql).bind(label).fetch_optional(&mut *conn).await?)
}

async fn source_label(conn: &mut PgConnection, kind: &str, id: Uuid) -> Result<Option<String>, DbError> {
    let sql = match kind {
        "library" => "SELECT name FROM libraries WHERE id = $1",
        "series" => "SELECT title FROM series WHERE id = $1",
        "movie" => "SELECT title FROM media_items WHERE id = $1",
        "collection" => "SELECT name FROM collections WHERE id = $1",
        "filter" => "SELECT name FROM tv_filters WHERE id = $1",
        _ => return Ok(None),
    };
    Ok(sqlx::query_scalar(sql).bind(id).fetch_optional(conn).await?)
}

type CandidateRow = (Uuid, Option<f64>, Option<i32>, Option<i32>, Option<i32>, String, Option<String>, Vec<i64>, String, Option<String>);

const CANDIDATE_SELECT: &str = "SELECT m.id, m.duration_seconds, m.season_number, m.episode_number, m.year, m.title, \
         m.metadata->'provider_data'->'episode'->>'title', \
         ARRAY(SELECT round(c.start_seconds * 1000)::bigint FROM media_chapters c WHERE c.media_item_id = m.id ORDER BY c.chapter_index), \
         m.item_type, (SELECT lt.library_type FROM libraries lt WHERE lt.id = m.library_id) \
     FROM media_items m";

/// Items matching a saved filter (`tv_filters`), as SQL conditions on `m`.
const FILTER_CONDITIONS: &str = "JOIN tv_filters f ON f.id = $1 \
     JOIN libraries l ON l.id = m.library_id AND l.library_type IN ('movies', 'tv_shows', 'concerts') \
     WHERE m.item_type = ANY(f.item_types) \
       AND (cardinality(f.library_ids) = 0 OR m.library_id = ANY(f.library_ids)) \
       AND (f.year_from IS NULL OR m.year >= f.year_from) AND (f.year_to IS NULL OR m.year <= f.year_to) \
       AND (f.min_rating IS NULL OR (CASE WHEN jsonb_typeof(m.metadata->'provider_data'->'rating') = 'number' \
            THEN (m.metadata->'provider_data'->>'rating')::float8 END) >= f.min_rating) \
       AND (cardinality(f.genres) = 0 OR EXISTS (SELECT 1 FROM jsonb_array_elements_text( \
            CASE WHEN jsonb_typeof(m.metadata->'provider_data'->'genres') = 'array' THEN m.metadata->'provider_data'->'genres' ELSE '[]'::jsonb END) g \
            WHERE lower(g) = ANY(SELECT lower(x) FROM unnest(f.genres) x))) \
       AND (cardinality(f.tags) = 0 OR EXISTS (SELECT 1 FROM jsonb_array_elements_text( \
            CASE WHEN jsonb_typeof(m.metadata->'provider_data'->'tags') = 'array' THEN m.metadata->'provider_data'->'tags' ELSE '[]'::jsonb END) g \
            WHERE lower(g) = ANY(SELECT lower(x) FROM unnest(f.tags) x)))";

fn candidate_from_row(r: CandidateRow) -> Option<Candidate> {
    let seconds = r.1.filter(|s| s.is_finite() && *s > 1.0)?;
    let subtitle = match (r.2, r.3) {
        (Some(season), Some(episode)) => {
            let code = format!("S{season:02}E{episode:02}");
            Some(match r.6.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                Some(name) => format!("{code} {name}"),
                None => code,
            })
        }
        _ => None,
    };
    Some(Candidate {
        id: r.0,
        duration_ms: (seconds * 1000.0).round() as i64,
        season: r.2,
        episode: r.3,
        year: r.4,
        title: r.5,
        subtitle,
        chapters_ms: r.7,
        // Faza 33: which filler rules apply.
        kind: if r.8 == "episode" {
            lisek_tv::ContentKind::Episode
        } else if r.9.as_deref() == Some("concerts") {
            lisek_tv::ContentKind::Concert
        } else {
            lisek_tv::ContentKind::Movie
        },
    })
}

/// The films and episodes a slot source stands for, that have a known
/// duration. A source that is gone gives an empty list.
pub async fn candidates(conn: &mut PgConnection, kind: &str, id: Uuid) -> Result<Vec<Candidate>, DbError> {
    let sql = match kind {
        "library" => format!("{CANDIDATE_SELECT} WHERE m.library_id = $1 AND m.item_type IN ('movie', 'episode')"),
        "series" => format!("{CANDIDATE_SELECT} JOIN episodes e ON e.media_item_id = m.id WHERE e.series_id = $1"),
        "movie" => format!("{CANDIDATE_SELECT} WHERE m.id = $1"),
        "collection" => format!("{CANDIDATE_SELECT} JOIN collection_items ci ON ci.media_item_id = m.id WHERE ci.collection_id = $1"),
        "filter" => format!("{CANDIDATE_SELECT} {FILTER_CONDITIONS}"),
        _ => return Ok(Vec::new()),
    };
    // Faza 46: a missing file is never planned (it comes back when the file does).
    let (head, rest) = sql.split_at(CANDIDATE_SELECT.len());
    let sql = format!("{head}{}", rest.replacen(" WHERE ", " WHERE m.file_state IS DISTINCT FROM 'missing' AND ", 1));
    let rows: Vec<CandidateRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(id).fetch_all(conn).await?;
    Ok(rows.into_iter().filter_map(candidate_from_row).collect())
}

// ---------------------------------------------------------------------
// Fillers
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct FillerFolder {
    pub id: Uuid,
    pub path: String,
    pub enabled: bool,
    pub scanned_at: Option<DateTime<Utc>>,
    pub file_count: i32,
    pub last_error: Option<String>,
    /// Faza 27: `ad`, `promo`, `ident` or `signoff`.
    pub category: String,
    /// Faza 30: the length of every indexed file together.
    pub total_ms: i64,
    /// Faza 30: files the last scan could not read.
    pub problem_count: i64,
}

const FOLDER_COLUMNS: &str = "id, path, enabled, scanned_at, file_count, last_error, category, \
    (SELECT coalesce(sum(f.duration_ms), 0)::bigint FROM tv_filler_files f WHERE f.folder_id = tv_filler_folders.id) AS total_ms, \
    (SELECT count(*) FROM tv_filler_problems p WHERE p.folder_id = tv_filler_folders.id) AS problem_count";

pub const FILLER_CATEGORIES: &[&str] = &["ad", "promo", "ident", "signoff"];

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct FillerFileRow {
    pub id: Uuid,
    pub folder_id: Uuid,
    pub path: String,
    pub duration_ms: i32,
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub settings: FillerFileSettings,
    /// Faza 30: the file's own category (from its subfolder or set by
    /// hand); `None`: the folder's.
    #[sqlx(skip)]
    pub category: Option<String>,
    /// Set by hand: a rescan keeps it.
    #[sqlx(skip)]
    pub category_manual: bool,
    /// What the engine uses: the file's category, else the folder's.
    #[sqlx(skip)]
    pub effective_category: String,
}

/// What an administrator sets on one ad (Faza 27): its weight and campaign.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct FillerFileSettings {
    /// 1 to 100: how often it is picked relative to the others.
    pub weight: i32,
    pub campaign_from: Option<NaiveDate>,
    pub campaign_to: Option<NaiveDate>,
    /// Monday = bit 0 ... Sunday = bit 6.
    pub campaign_days: i16,
    /// `HH:MM`, the channel's local time; `to` before `from` runs over midnight.
    #[sqlx(skip)]
    #[serde(default)]
    pub campaign_time_from: Option<String>,
    #[sqlx(skip)]
    #[serde(default)]
    pub campaign_time_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct FillerPresetRow {
    #[serde(default)]
    pub id: Uuid,
    pub name: String,
    /// `pre`, `mid`, `post`, `tail`, `fallback` or `ident`.
    pub kind: String,
    /// `count`, `duration`, `pad` or `block`.
    pub mode: String,
    pub count: Option<i32>,
    pub duration_seconds: Option<i32>,
    pub pad_minutes: Option<i32>,
    #[serde(default)]
    pub folder_ids: Vec<Uuid>,
    /// Faza 27: `shuffle` or `weighted`.
    #[serde(default = "shuffle")]
    pub pick: String,
    /// No file again within this many picks (weighted and block).
    #[serde(default = "one")]
    pub min_gap: i32,
    /// Files of every folder of these categories, besides `folder_ids`.
    #[serde(default)]
    pub categories: Vec<String>,
    /// Faza 30: single files, besides folders and categories.
    #[serde(default)]
    pub file_ids: Vec<Uuid>,
    /// Faza 33: how the set looks in the panel and what it is for.
    #[serde(flatten, default)]
    #[sqlx(flatten)]
    pub look: PresetLook,
}

/// Faza 33: a set's colour, icon, description, the kind of programme it is
/// for (a label: the slot rules decide what plays) and its place in the list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct PresetLook {
    /// `#RRGGBB`; none: the panel's colour for the set's position.
    #[serde(default)]
    pub color: Option<String>,
    /// One emoji or a short sign.
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// `all`, `movie`, `episode` or `concert`.
    #[serde(default = "all_kinds")]
    pub content_kind: String,
    #[serde(default)]
    pub sort_order: i32,
}

fn all_kinds() -> String {
    "all".into()
}

impl Default for PresetLook {
    fn default() -> Self {
        Self { color: None, icon: None, description: None, content_kind: all_kinds(), sort_order: 0 }
    }
}

/// The columns of a preset row.
const PRESET_COLUMNS: &str = "id, name, kind, mode, count, duration_seconds, pad_minutes, folder_ids, pick, min_gap, categories, file_ids, \
     color, icon, description, content_kind, sort_order";

/// Faza 33: the files a set draws from. Its folders' files (narrowed to its
/// categories when it has any) and its single files; a set with categories
/// only takes those categories from every folder. Before Faza 33 folders,
/// categories and files were added up, so a set with one folder and the
/// category "ident" drew from every ident file of every folder.
pub fn preset_takes(folders: &[Uuid], categories: &[String], file_ids: &[Uuid], file: Uuid, folder: Uuid, category: &str) -> bool {
    if file_ids.contains(&file) {
        return true;
    }
    let category_ok = categories.is_empty() || categories.iter().any(|c| c == category);
    if !folders.is_empty() {
        return folders.contains(&folder) && category_ok;
    }
    !categories.is_empty() && category_ok
}

fn shuffle() -> String {
    "shuffle".into()
}

pub async fn list_folders(pool: &PgPool) -> Result<Vec<FillerFolder>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {FOLDER_COLUMNS} FROM tv_filler_folders ORDER BY path"))).fetch_all(pool).await?)
}

pub async fn get_folder(pool: &PgPool, id: Uuid) -> Result<Option<FillerFolder>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {FOLDER_COLUMNS} FROM tv_filler_folders WHERE id = $1")))
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

/// Adds a folder. `None`: that path is already there.
pub async fn add_folder(pool: &PgPool, path: &str) -> Result<Option<FillerFolder>, DbError> {
    Ok(sqlx::query_as(
        "INSERT INTO tv_filler_folders (path) VALUES ($1) ON CONFLICT (path) DO NOTHING \
         RETURNING id, path, enabled, scanned_at, file_count, last_error, category, 0::bigint AS total_ms, 0::bigint AS problem_count",
    )
    .bind(path)
    .fetch_optional(pool)
    .await?)
}

pub async fn set_folder_enabled(pool: &PgPool, id: Uuid, enabled: bool, category: Option<&str>) -> Result<bool, DbError> {
    let done = sqlx::query("UPDATE tv_filler_folders SET enabled = $2, category = COALESCE($3, category) WHERE id = $1")
        .bind(id)
        .bind(enabled)
        .bind(category)
        .execute(pool)
        .await?
        .rows_affected()
        > 0;
    if done {
        mark_all_dirty(pool).await?;
    }
    Ok(done)
}

/// Removes a folder, its files, and it from every preset.
pub async fn delete_folder(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE tv_filler_presets SET folder_ids = array_remove(folder_ids, $1) WHERE $1 = ANY(folder_ids)").bind(id).execute(&mut *tx).await?;
    let done = sqlx::query("DELETE FROM tv_filler_folders WHERE id = $1").bind(id).execute(&mut *tx).await?.rows_affected() > 0;
    tx.commit().await?;
    if done {
        mark_all_dirty(pool).await?;
    }
    Ok(done)
}

/// Replaces a folder's files with what a scan found (path, duration in
/// ms, the category its subfolder suggests) and the files it could not
/// read (path, reason). Files keep their id while their path stays, so a
/// rescan does not break timeline entries that point at them; a category
/// set by hand is kept.
pub async fn replace_folder_files(pool: &PgPool, folder_id: Uuid, files: &[(String, i32, Option<String>)], problems: &[(String, String)], error: Option<&str>) -> Result<(), DbError> {
    let mut tx = pool.begin().await?;
    let paths: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    let durations: Vec<i32> = files.iter().map(|f| f.1).collect();
    let categories: Vec<Option<String>> = files.iter().map(|f| f.2.clone()).collect();
    sqlx::query(
        "INSERT INTO tv_filler_files (folder_id, path, duration_ms, category) SELECT $1, * FROM UNNEST($2::text[], $3::int[], $4::text[]) \
         ON CONFLICT (folder_id, path) DO UPDATE SET duration_ms = EXCLUDED.duration_ms, \
             category = CASE WHEN tv_filler_files.category_manual THEN tv_filler_files.category ELSE EXCLUDED.category END",
    )
    .bind(folder_id)
    .bind(&paths)
    .bind(&durations)
    .bind(&categories)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM tv_filler_files WHERE folder_id = $1 AND NOT (path = ANY($2))").bind(folder_id).bind(&paths).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM tv_filler_problems WHERE folder_id = $1").bind(folder_id).execute(&mut *tx).await?;
    let bad_paths: Vec<String> = problems.iter().map(|p| p.0.clone()).collect();
    let reasons: Vec<String> = problems.iter().map(|p| p.1.clone()).collect();
    sqlx::query("INSERT INTO tv_filler_problems (folder_id, path, reason) SELECT $1, * FROM UNNEST($2::text[], $3::text[]) ON CONFLICT DO NOTHING")
        .bind(folder_id)
        .bind(&bad_paths)
        .bind(&reasons)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE tv_filler_folders SET scanned_at = now(), file_count = $2, last_error = $3 WHERE id = $1")
        .bind(folder_id)
        .bind(files.len() as i32)
        .bind(error)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    mark_all_dirty(pool).await?;
    Ok(())
}

/// A file a scan could not read.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct FillerProblem {
    pub path: String,
    /// `probe_failed`, `probe_timed_out`, `ffprobe_unavailable`, `too_short`, `too_long`.
    pub reason: String,
}

pub async fn folder_problems(pool: &PgPool, folder_id: Uuid) -> Result<Vec<FillerProblem>, DbError> {
    Ok(sqlx::query_as("SELECT path, reason FROM tv_filler_problems WHERE folder_id = $1 ORDER BY path").bind(folder_id).fetch_all(pool).await?)
}

/// Sets the category of several files by hand (`None`: back to the one
/// their subfolder or folder gives, at the next scan). Returns how many.
pub async fn set_files_category(pool: &PgPool, ids: &[Uuid], category: Option<&str>) -> Result<u64, DbError> {
    let n = sqlx::query("UPDATE tv_filler_files SET category = $2, category_manual = ($2 IS NOT NULL) WHERE id = ANY($1)")
        .bind(ids)
        .bind(category)
        .execute(pool)
        .await?
        .rows_affected();
    if n > 0 {
        mark_all_dirty(pool).await?;
    }
    Ok(n)
}

type FileRow = (Uuid, Uuid, String, i32, i32, Option<NaiveDate>, Option<NaiveDate>, i16, Option<NaiveTime>, Option<NaiveTime>, Option<String>, bool, String);

const FILE_COLUMNS: &str = "f.id, f.folder_id, f.path, f.duration_ms, f.weight, f.campaign_from, f.campaign_to, f.campaign_days, f.campaign_time_from, \
    f.campaign_time_to, f.category, f.category_manual, coalesce(f.category, d.category)";
const FILE_FROM: &str = "FROM tv_filler_files f JOIN tv_filler_folders d ON d.id = f.folder_id";

fn file_from_row(r: FileRow) -> FillerFileRow {
    FillerFileRow {
        id: r.0,
        folder_id: r.1,
        path: r.2,
        duration_ms: r.3,
        settings: FillerFileSettings {
            weight: r.4,
            campaign_from: r.5,
            campaign_to: r.6,
            campaign_days: r.7,
            campaign_time_from: r.8.map(|t| t.format("%H:%M").to_string()),
            campaign_time_to: r.9.map(|t| t.format("%H:%M").to_string()),
        },
        category: r.10,
        category_manual: r.11,
        effective_category: r.12,
    }
}

pub async fn folder_files(pool: &PgPool, folder_id: Uuid) -> Result<Vec<FillerFileRow>, DbError> {
    let rows: Vec<FileRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {FILE_COLUMNS} {FILE_FROM} WHERE f.folder_id = $1 ORDER BY f.path")))
        .bind(folder_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(file_from_row).collect())
}

/// Every filler file (for pickers: the "Coming up" background).
pub async fn all_filler_files(pool: &PgPool) -> Result<Vec<FillerFileRow>, DbError> {
    let rows: Vec<FileRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {FILE_COLUMNS} {FILE_FROM} ORDER BY f.path"))).fetch_all(pool).await?;
    Ok(rows.into_iter().map(file_from_row).collect())
}

/// Stores one ad's weight and campaign. `None`: no such file.
pub async fn update_filler_file(pool: &PgPool, id: Uuid, s: &FillerFileSettings) -> Result<Option<FillerFileRow>, DbError> {
    let time = |v: &Option<String>| v.as_deref().and_then(|t| NaiveTime::parse_from_str(t, "%H:%M").ok());
    let row: Option<FileRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH u AS (UPDATE tv_filler_files SET weight = $2, campaign_from = $3, campaign_to = $4, campaign_days = $5, campaign_time_from = $6, \
             campaign_time_to = $7 WHERE id = $1 RETURNING *) \
         SELECT {} FROM u f JOIN tv_filler_folders d ON d.id = f.folder_id",
        FILE_COLUMNS
    )))
    .bind(id)
    .bind(s.weight)
    .bind(s.campaign_from)
    .bind(s.campaign_to)
    .bind(s.campaign_days)
    .bind(time(&s.campaign_time_from))
    .bind(time(&s.campaign_time_to))
    .fetch_optional(pool)
    .await?;
    if row.is_some() {
        mark_all_dirty(pool).await?;
    }
    Ok(row.map(file_from_row))
}

pub async fn list_presets(pool: &PgPool) -> Result<Vec<FillerPresetRow>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {PRESET_COLUMNS} FROM tv_filler_presets ORDER BY sort_order, name")))
        .fetch_all(pool)
        .await?)
}

/// Creates a preset (`id` nil) or updates one. `None`: no such preset, or
/// the name is taken by another.
pub async fn save_preset(pool: &PgPool, preset: &FillerPresetRow) -> Result<Option<FillerPresetRow>, DbError> {
    let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM tv_filler_presets WHERE lower(name) = lower($1) AND id <> $2)")
        .bind(&preset.name)
        .bind(preset.id)
        .fetch_one(pool)
        .await?;
    if taken {
        return Ok(None);
    }
    let row = if preset.id.is_nil() {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "INSERT INTO tv_filler_presets (name, kind, mode, count, duration_seconds, pad_minutes, folder_ids, pick, min_gap, categories, file_ids, \
                 color, icon, description, content_kind, sort_order) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16) RETURNING {PRESET_COLUMNS}"
        )))
        .bind(&preset.name)
        .bind(&preset.kind)
        .bind(&preset.mode)
        .bind(preset.count)
        .bind(preset.duration_seconds)
        .bind(preset.pad_minutes)
        .bind(&preset.folder_ids)
        .bind(&preset.pick)
        .bind(preset.min_gap)
        .bind(&preset.categories)
        .bind(&preset.file_ids)
        .bind(&preset.look.color)
        .bind(&preset.look.icon)
        .bind(&preset.look.description)
        .bind(&preset.look.content_kind)
        .bind(preset.look.sort_order)
        .fetch_one(pool)
        .await
        .map(Some)?
    } else {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "UPDATE tv_filler_presets SET name=$2, kind=$3, mode=$4, count=$5, duration_seconds=$6, pad_minutes=$7, folder_ids=$8, pick=$9, \
                 min_gap=$10, categories=$11, file_ids=$12, color=$13, icon=$14, description=$15, content_kind=$16, sort_order=$17 WHERE id=$1 \
             RETURNING {PRESET_COLUMNS}"
        )))
        .bind(preset.id)
        .bind(&preset.name)
        .bind(&preset.kind)
        .bind(&preset.mode)
        .bind(preset.count)
        .bind(preset.duration_seconds)
        .bind(preset.pad_minutes)
        .bind(&preset.folder_ids)
        .bind(&preset.pick)
        .bind(preset.min_gap)
        .bind(&preset.categories)
        .bind(&preset.file_ids)
        .bind(&preset.look.color)
        .bind(&preset.look.icon)
        .bind(&preset.look.description)
        .bind(&preset.look.content_kind)
        .bind(preset.look.sort_order)
        .fetch_optional(pool)
        .await?
    };
    if row.is_some() {
        mark_all_dirty(pool).await?;
    }
    Ok(row)
}

pub async fn delete_preset(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    let done = sqlx::query("DELETE FROM tv_filler_presets WHERE id = $1").bind(id).execute(pool).await?.rows_affected() > 0;
    if done {
        mark_all_dirty(pool).await?;
    }
    Ok(done)
}

/// The presets the engine plans with: each with the files of its enabled
/// folders (named, or of its categories), weights and campaigns.
pub(crate) async fn engine_fillers(conn: &mut PgConnection) -> Result<HashMap<Uuid, EnginePreset>, DbError> {
    #[allow(clippy::type_complexity)]
    let presets: Vec<(Uuid, String, Option<i32>, Option<i32>, Option<i32>, Vec<Uuid>, String, i32, Vec<String>, Vec<Uuid>)> = sqlx::query_as(
        "SELECT id, mode, count, duration_seconds, pad_minutes, folder_ids, pick, min_gap, categories, file_ids FROM tv_filler_presets",
    )
    .fetch_all(&mut *conn)
    .await?;
    #[allow(clippy::type_complexity)]
    let files: Vec<(Uuid, Uuid, String, i32, String, i32, Option<NaiveDate>, Option<NaiveDate>, i16, Option<NaiveTime>, Option<NaiveTime>)> = sqlx::query_as(
        "SELECT f.id, f.folder_id, f.path, f.duration_ms, coalesce(f.category, d.category), f.weight, f.campaign_from, f.campaign_to, f.campaign_days, \
             f.campaign_time_from, f.campaign_time_to \
         FROM tv_filler_files f JOIN tv_filler_folders d ON d.id = f.folder_id WHERE d.enabled ORDER BY f.path",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut out = HashMap::new();
    for (id, mode, count, duration, pad, folders, pick, min_gap, categories, file_ids) in presets {
        let Some(mode) = FillerMode::from_db(&mode) else { continue };
        let files = files
            .iter()
            .filter(|f| preset_takes(&folders, &categories, &file_ids, f.0, f.1, &f.4))
            .map(|f| {
                let has_campaign = f.6.is_some() || f.7.is_some() || f.8 != 127 || f.9.is_some() || f.10.is_some();
                EngineFile {
                    id: f.0,
                    duration_ms: i64::from(f.3),
                    title: std::path::Path::new(&f.2).file_stem().map_or_else(|| f.2.clone(), |s| s.to_string_lossy().into_owned()),
                    weight: f.5.clamp(1, 100) as u32,
                    campaign: has_campaign.then_some(lisek_tv::Campaign {
                        date_from: f.6,
                        date_to: f.7,
                        days_of_week: (f.8 & 127) as u8,
                        time_from: f.9,
                        time_to: f.10,
                    }),
                }
            })
            .collect();
        out.insert(
            id,
            EnginePreset {
                id,
                mode,
                count: count.unwrap_or(1).max(1) as u32,
                duration_ms: i64::from(duration.unwrap_or(30)) * 1000,
                pad_minutes: pad.unwrap_or(30).max(1) as u32,
                files,
                pick: lisek_tv::PickMode::from_db(&pick).unwrap_or_default(),
                min_gap: min_gap.clamp(0, 20) as u32,
            },
        );
    }
    Ok(out)
}

// ---------------------------------------------------------------------
// Saved filters (Faza 27): a slot source
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct TvFilter {
    #[serde(default)]
    pub id: Uuid,
    pub name: String,
    /// Empty: every library of films and series.
    #[serde(default)]
    pub library_ids: Vec<Uuid>,
    /// `movie` and/or `episode`.
    pub item_types: Vec<String>,
    /// Any of them (case does not matter).
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub year_from: Option<i32>,
    #[serde(default)]
    pub year_to: Option<i32>,
    #[serde(default)]
    pub min_rating: Option<f64>,
}

const FILTER_COLUMNS: &str = "id, name, library_ids, item_types, genres, tags, year_from, year_to, min_rating";

pub async fn list_filters(pool: &PgPool) -> Result<Vec<TvFilter>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {FILTER_COLUMNS} FROM tv_filters ORDER BY name"))).fetch_all(pool).await?)
}

/// Creates (`id` nil) or updates a filter. `None`: no such filter, or the
/// name is taken.
pub async fn save_filter(pool: &PgPool, f: &TvFilter) -> Result<Option<TvFilter>, DbError> {
    let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM tv_filters WHERE lower(name) = lower($1) AND id <> $2)")
        .bind(&f.name)
        .bind(f.id)
        .fetch_one(pool)
        .await?;
    if taken {
        return Ok(None);
    }
    let sql = if f.id.is_nil() {
        format!(
            "INSERT INTO tv_filters (name, library_ids, item_types, genres, tags, year_from, year_to, min_rating) \
             VALUES ($2,$3,$4,$5,$6,$7,$8,$9) RETURNING {FILTER_COLUMNS}"
        )
    } else {
        format!(
            "UPDATE tv_filters SET name=$2, library_ids=$3, item_types=$4, genres=$5, tags=$6, year_from=$7, year_to=$8, min_rating=$9 \
             WHERE id=$1 RETURNING {FILTER_COLUMNS}"
        )
    };
    let row: Option<TvFilter> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(f.id)
        .bind(&f.name)
        .bind(&f.library_ids)
        .bind(&f.item_types)
        .bind(&f.genres)
        .bind(&f.tags)
        .bind(f.year_from)
        .bind(f.year_to)
        .bind(f.min_rating)
        .fetch_optional(pool)
        .await?;
    if row.is_some() {
        mark_all_dirty(pool).await?;
    }
    Ok(row)
}

pub async fn delete_filter(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    let done = sqlx::query("DELETE FROM tv_filters WHERE id = $1").bind(id).execute(pool).await?.rows_affected() > 0;
    if done {
        mark_all_dirty(pool).await?;
    }
    Ok(done)
}

/// How many items a filter matches now, and the first few titles.
pub async fn filter_preview(pool: &PgPool, id: Uuid) -> Result<(i64, Vec<String>), DbError> {
    let mut conn = pool.acquire().await?;
    let items = candidates(&mut conn, "filter", id).await?;
    let titles = items.iter().take(8).map(|c| c.subtitle.as_ref().map_or_else(|| c.title.clone(), |s| format!("{} {s}", c.title))).collect();
    Ok((items.len() as i64, titles))
}

// ---------------------------------------------------------------------
// Where each slot stopped (Faza 27)
// ---------------------------------------------------------------------

/// A slot's place in its list, from the stored engine state.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SlotProgress {
    pub slot_id: Uuid,
    /// The item that played last; none before the first.
    pub last_media_item_id: Option<Uuid>,
    pub last_title: Option<String>,
    pub last_subtitle: Option<String>,
    /// Passes over the whole list so far, and the place in this one.
    pub pass: u32,
    pub index: u32,
    pub total: i64,
}

/// The progress of every slot of a schedule. `None`: no such schedule.
pub async fn slot_progress(pool: &PgPool, schedule_id: Uuid) -> Result<Option<Vec<SlotProgress>>, DbError> {
    let mut conn = pool.acquire().await?;
    let channel: Option<Uuid> = sqlx::query_scalar("SELECT channel_id FROM tv_schedules WHERE id = $1").bind(schedule_id).fetch_optional(&mut *conn).await?;
    let Some(channel) = channel else { return Ok(None) };
    let state_json: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT state FROM tv_channel_state WHERE channel_id = $1").bind(channel).fetch_optional(&mut *conn).await?;
    let state: EngineState = state_json.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let mut out = Vec::new();
    for (slot_id, _, slot) in slots_of(&mut conn, schedule_id).await? {
        let total = candidates(&mut conn, &slot.source_kind, slot.source_id).await?.len() as i64;
        let place = state.slots.get(&slot_id).cloned().unwrap_or_default();
        let last: Option<(String, Option<String>)> = match place.last_id {
            Some(id) => {
                let row: Option<CandidateRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{CANDIDATE_SELECT} WHERE m.id = $1")))
                    .bind(id)
                    .fetch_optional(&mut *conn)
                    .await?;
                row.and_then(candidate_from_row).map(|c| (c.title, c.subtitle))
            }
            None => None,
        };
        out.push(SlotProgress {
            slot_id,
            last_media_item_id: place.last_id,
            last_title: last.as_ref().map(|l| l.0.clone()),
            last_subtitle: last.and_then(|l| l.1),
            pass: place.pass,
            index: place.index,
            total,
        });
    }
    Ok(Some(out))
}

/// Starts a slot's list over (the next build plans it from the first item).
/// Returns the channel. `None`: no such slot.
pub async fn reset_slot_progress(pool: &PgPool, slot_id: Uuid) -> Result<Option<Uuid>, DbError> {
    let mut tx = pool.begin().await?;
    let channel: Option<Uuid> = sqlx::query_scalar("SELECT channel_id FROM tv_slots WHERE id = $1").bind(slot_id).fetch_optional(&mut *tx).await?;
    let Some(channel) = channel else { return Ok(None) };
    sqlx::query("SELECT id FROM tv_channels WHERE id = $1 FOR UPDATE").bind(channel).execute(&mut *tx).await?;
    sqlx::query("UPDATE tv_channel_state SET state = state #- ARRAY['slots', $2::text], dirty = true WHERE channel_id = $1")
        .bind(channel)
        .bind(slot_id.to_string())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(channel))
}

// ---------------------------------------------------------------------
// The timeline
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RebuildMode {
    /// Plan further ahead; leave everything planned as it is.
    Continue,
    /// A schedule edit: keep what plays now, plan the rest again, keep each
    /// slot's place in its list.
    Refresh,
    /// Like refresh, and every slot starts its list over.
    Reset,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RebuildResult {
    pub planned: usize,
    pub built_until: DateTime<Utc>,
    pub warnings: Vec<String>,
}

fn engine_slots(rows: Vec<(Uuid, i32, SlotInput)>, candidates: Vec<Vec<Candidate>>) -> Vec<SlotSpec> {
    rows.into_iter()
        .zip(candidates)
        .map(|((id, _, s), candidates)| SlotSpec {
            id,
            start_time: parse_start(&s.start_time),
            start_mode: StartMode::from_db(&s.start_mode).unwrap_or(StartMode::Strict),
            days_of_week: (s.days_of_week & 127) as u8,
            play_order: PlayOrder::from_db(&s.play_order).unwrap_or(PlayOrder::Chronological),
            mode: SlotMode::from_db(&s.mode).unwrap_or(SlotMode::One),
            count: s.count.unwrap_or(1).max(1) as u32,
            duration_minutes: s.duration_minutes.unwrap_or(30).max(1) as u32,
            tail_mode: TailMode::from_db(&s.tail_mode).unwrap_or(TailMode::Offline),
            pre_filler: s.pre_filler_id,
            post_filler: s.post_filler_id,
            tail_filler: s.tail_filler_id,
            title_override: s.title_override,
            in_guide: s.in_guide,
            candidates,
            mid_filler: s.mid_filler_id,
            mid_breaks: match s.mid_mode.as_str() {
                "interval" => lisek_tv::MidBreaks::Every(s.mid_every_minutes.unwrap_or(30).max(1) as u32),
                "chapters" => lisek_tv::MidBreaks::Chapters,
                _ => lisek_tv::MidBreaks::None,
            },
            post_every: s.post_every.max(1) as u32,
            rules: s.filler_rules,
        })
        .collect()
}

/// Plans (more of) a channel's timeline. All of it happens in one
/// transaction holding a lock on the channel row, so concurrent rebuilds
/// queue up and readers never see a partial timeline. `None`: no such channel.
pub async fn rebuild(pool: &PgPool, channel_id: Uuid, mode: RebuildMode, now: DateTime<Utc>) -> Result<Option<RebuildResult>, DbError> {
    let mut tx = pool.begin().await?;
    let channel: Option<(String, i64, i32)> =
        sqlx::query_as("SELECT timezone, seed, schedule_version FROM tv_channels WHERE id = $1 FOR UPDATE").bind(channel_id).fetch_optional(&mut *tx).await?;
    let Some((zone, seed, version)) = channel else { return Ok(None) };
    let shifted_from: Option<Uuid> = sqlx::query_scalar("SELECT timeshift_of FROM tv_channels WHERE id = $1").bind(channel_id).fetch_one(&mut *tx).await?;
    if shifted_from.is_some() {
        // A time-shifted channel plays another one's timeline: nothing to plan.
        tx.commit().await?;
        return Ok(Some(RebuildResult { planned: 0, built_until: now, warnings: vec!["a time-shifted channel has no timeline of its own".into()] }));
    }
    let extras = channel_extras(&mut tx, channel_id).await?;
    let tz = lisek_tv::parse_zone(&zone).unwrap_or(lisek_tv::Tz::UTC);

    let state_json: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT state FROM tv_channel_state WHERE channel_id = $1").bind(channel_id).fetch_optional(&mut *tx).await?;
    let mut state: EngineState = state_json.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();

    let schedules = engine_schedules(&mut tx, channel_id).await?;
    let fillers = engine_fillers(&mut tx).await?;

    let last_end: Option<DateTime<Utc>> = sqlx::query_scalar("SELECT max(ends_at) FROM tv_playout_items WHERE channel_id = $1").bind(channel_id).fetch_one(&mut *tx).await?;
    let max_group: Option<i32> = sqlx::query_scalar("SELECT max(guide_group) FROM tv_playout_items WHERE channel_id = $1").bind(channel_id).fetch_one(&mut *tx).await?;

    let from = match mode {
        RebuildMode::Continue => last_end.map_or(now, |end| end.max(now)),
        RebuildMode::Refresh | RebuildMode::Reset => {
            // What plays now stays; the plan starts where it ends.
            let current_end: Option<DateTime<Utc>> = sqlx::query_scalar("SELECT ends_at FROM tv_playout_items WHERE channel_id = $1 AND starts_at <= $2 AND ends_at > $2")
                .bind(channel_id)
                .bind(now)
                .fetch_optional(&mut *tx)
                .await?;
            let cut = current_end.unwrap_or(now);
            sqlx::query("DELETE FROM tv_playout_items WHERE channel_id = $1 AND starts_at >= $2").bind(channel_id).bind(cut).execute(&mut *tx).await?;
            if mode == RebuildMode::Reset {
                state = EngineState::default();
            }
            lisek_tv::restart_channel(&schedules, tz, cut, &mut state);
            state.next_start = Some(cut);
            cut
        }
    };
    state.guide_group = state.guide_group.max(max_group.map_or(0, |g| g + 1));

    let until = now + Duration::hours(HORIZON_HOURS);
    let out = lisek_tv::build_channel(&lisek_tv::ChannelBuildInput {
        channel_seed: seed,
        tz,
        extras: &extras,
        schedules: &schedules,
        fillers: &fillers,
        state,
        from,
        until,
    });

    insert_items(&mut tx, channel_id, &out.items).await?;
    sqlx::query("DELETE FROM tv_playout_items WHERE channel_id = $1 AND ends_at < $2")
        .bind(channel_id)
        .bind(now - Duration::hours(HISTORY_HOURS))
        .execute(&mut *tx)
        .await?;
    // A next slot that waits beyond the horizon leaves the rest empty anyway.
    let built_until = out.state.next_start.unwrap_or(until).max(until);
    let message = (!out.warnings.is_empty()).then(|| out.warnings.join("; "));
    sqlx::query(
        "INSERT INTO tv_channel_state (channel_id, state, built_until, built_version, last_build_at, last_error, dirty) \
         VALUES ($1, $2, $3, $4, now(), $5, false) \
         ON CONFLICT (channel_id) DO UPDATE SET state = EXCLUDED.state, built_until = EXCLUDED.built_until, \
             built_version = EXCLUDED.built_version, last_build_at = now(), last_error = EXCLUDED.last_error, dirty = false",
    )
    .bind(channel_id)
    .bind(serde_json::to_value(&out.state).map_err(|e| DbError::Other(e.to_string()))?)
    .bind(built_until)
    .bind(version)
    .bind(message)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(RebuildResult { planned: out.items.len(), built_until, warnings: out.warnings }))
}

pub(crate) async fn channel_extras(conn: &mut PgConnection, channel_id: Uuid) -> Result<lisek_tv::Extras, DbError> {
    let bumpers: Option<Bumpers> = sqlx::query_as(
        "SELECT next_up_seconds, next_up_template, next_up_background, next_up_color, next_up_video_id, ident_preset_id, ident_every_minutes, ident_rules \
         FROM tv_channels WHERE id = $1",
    )
    .bind(channel_id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(bumpers.map(|b| b.extras()).unwrap_or_default())
}

/// How far ahead [`preview_between`] simulates the timeline.
pub const PREVIEW_DAYS: i64 = 8;

/// What a channel plays between `from` and `to`: the stored timeline, and
/// beyond its end a simulation from the stored engine state (what the
/// builder will plan, as far as the library stays the same). Nothing is
/// saved. `None`: no such channel.
pub async fn preview_between(pool: &PgPool, channel_id: Uuid, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Option<Vec<PlayoutEntry>>, DbError> {
    let (source, by) = timeline_of(pool, channel_id).await?;
    if !by.is_zero() {
        return Ok(Box::pin(preview_between(pool, source, from - by, to - by)).await?.map(|list| list.into_iter().map(|e| shifted(e, by)).collect()));
    }
    let mut conn = pool.acquire().await?;
    let channel: Option<(String, i64)> = sqlx::query_as("SELECT timezone, seed FROM tv_channels WHERE id = $1").bind(channel_id).fetch_optional(&mut *conn).await?;
    let Some((zone, seed)) = channel else { return Ok(None) };
    let tz = lisek_tv::parse_zone(&zone).unwrap_or(lisek_tv::Tz::UTC);
    let mut out = items_between(pool, channel_id, from, to).await?;
    let stored_end = out.last().map(|e| e.ends_at);
    let state_json: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT state FROM tv_channel_state WHERE channel_id = $1").bind(channel_id).fetch_optional(&mut *conn).await?;
    let state: EngineState = state_json.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let planned_end = state.next_start.or(stored_end).unwrap_or(from);
    if planned_end >= to {
        return Ok(Some(out));
    }
    let schedules = engine_schedules(&mut conn, channel_id).await?;
    let fillers = engine_fillers(&mut conn).await?;
    let extras = channel_extras(&mut conn, channel_id).await?;
    let simulated = lisek_tv::build_channel(&lisek_tv::ChannelBuildInput {
        channel_seed: seed,
        tz,
        extras: &extras,
        schedules: &schedules,
        fillers: &fillers,
        state,
        from: planned_end,
        until: to,
    });
    let owner: HashMap<Uuid, Uuid> = schedules.iter().flat_map(|s| s.slots.iter().map(move |slot| (slot.id, s.id))).collect();
    out.extend(simulated.items.into_iter().filter(|i| i.ends_at > from && i.starts_at < to).map(|i| PlayoutEntry {
        starts_at: i.starts_at,
        ends_at: i.ends_at,
        kind: i.kind,
        title: i.title,
        subtitle: i.subtitle,
        media_item_id: i.media_item_id,
        in_ms: i.in_ms as i32,
        out_ms: i.out_ms as i32,
        guide_group: i.guide_group,
        in_guide: i.in_guide,
        schedule_id: owner.get(&i.slot_id).copied(),
        preset_id: i.preset_id,
        path: None,
        origin_seconds: 0.0,
    }));
    Ok(Some(out))
}

async fn insert_items(tx: &mut PgConnection, channel_id: Uuid, items: &[PlannedItem]) -> Result<(), DbError> {
    for chunk in items.chunks(2000) {
        sqlx::query(
            "INSERT INTO tv_playout_items (channel_id, starts_at, ends_at, kind, media_item_id, filler_file_id, in_ms, out_ms, title, subtitle, slot_id, guide_group, in_guide, preset_id) \
             SELECT $1, * FROM UNNEST($2::timestamptz[], $3::timestamptz[], $4::text[], $5::uuid[], $6::uuid[], $7::int[], $8::int[], $9::text[], $10::text[], $11::uuid[], $12::int[], $13::bool[], $14::uuid[])",
        )
        .bind(channel_id)
        .bind(chunk.iter().map(|i| i.starts_at).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.ends_at).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.kind.as_db().to_string()).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.media_item_id).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.filler_file_id).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.in_ms as i32).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.out_ms as i32).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.title.clone()).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.subtitle.clone()).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| Some(i.slot_id)).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.guide_group).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.in_guide).collect::<Vec<_>>())
        .bind(chunk.iter().map(|i| i.preset_id).collect::<Vec<_>>())
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

type DueRow = (Uuid, Option<DateTime<Utc>>, i32, i32, bool, Option<DateTime<Utc>>);
type StatusRow = (Uuid, Option<DateTime<Utc>>, Option<DateTime<Utc>>, Option<String>, bool);

/// What the builder should do for each enabled channel now.
pub async fn builds_due(pool: &PgPool, now: DateTime<Utc>) -> Result<Vec<(Uuid, RebuildMode)>, DbError> {
    let rows: Vec<DueRow> = sqlx::query_as(
        "SELECT c.id, s.built_until, COALESCE(s.built_version, 0), c.schedule_version, COALESCE(s.dirty, true), s.last_build_at \
         FROM tv_channels c LEFT JOIN tv_channel_state s ON s.channel_id = c.id WHERE c.enabled AND c.timeshift_of IS NULL \
         ORDER BY c.position, c.sort_number",
    )
    .fetch_all(pool)
    .await?;
    let top_up_before = now + Duration::hours(HORIZON_HOURS - TOP_UP_AFTER_HOURS);
    Ok(rows
        .into_iter()
        .filter_map(|(id, built_until, built_version, version, dirty, _)| {
            if built_until.is_none() || dirty || built_version != version {
                // A channel never planned starts clean; an edited one keeps its place.
                Some((id, if built_until.is_none() { RebuildMode::Reset } else { RebuildMode::Refresh }))
            } else if built_until.is_some_and(|until| until < top_up_before) {
                Some((id, RebuildMode::Continue))
            } else {
                None
            }
        })
        .collect())
}

/// Flags every channel that has a schedule so the next builder pass refreshes it.
pub async fn mark_all_dirty(pool: &PgPool) -> Result<(), DbError> {
    sqlx::query("UPDATE tv_channel_state SET dirty = true WHERE channel_id IN (SELECT DISTINCT channel_id FROM tv_slots)").execute(pool).await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ChannelStatus {
    pub channel_id: Uuid,
    pub built_until: Option<DateTime<Utc>>,
    pub last_build_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub dirty: bool,
}

/// How many slots each channel has.
pub async fn slot_counts(pool: &PgPool) -> Result<Vec<(Uuid, i64)>, DbError> {
    Ok(sqlx::query_as("SELECT channel_id, COUNT(*) FROM tv_slots GROUP BY channel_id").fetch_all(pool).await?)
}

pub async fn statuses(pool: &PgPool) -> Result<Vec<ChannelStatus>, DbError> {
    let rows: Vec<StatusRow> =
        sqlx::query_as("SELECT channel_id, built_until, last_build_at, last_error, dirty FROM tv_channel_state").fetch_all(pool).await?;
    Ok(rows.into_iter().map(|r| ChannelStatus { channel_id: r.0, built_until: r.1, last_build_at: r.2, last_error: r.3, dirty: r.4 }).collect())
}

/// One timeline entry, with the file it plays.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PlayoutEntry {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub kind: ItemKind,
    pub title: String,
    pub subtitle: Option<String>,
    pub media_item_id: Option<Uuid>,
    pub in_ms: i32,
    pub out_ms: i32,
    pub guide_group: i32,
    pub in_guide: bool,
    /// Faza 27: the schedule (ramówka) the entry comes from.
    pub schedule_id: Option<Uuid>,
    /// Faza 33: the filler set of a filler entry (its colour in the panel).
    pub preset_id: Option<Uuid>,
    /// The file to play; none when the film or ad is gone.
    #[serde(skip)]
    pub path: Option<String>,
    /// Where the file's own clock starts (seconds), for films that do not start at 0.
    #[serde(skip)]
    pub origin_seconds: f64,
}

type EntryRow = (DateTime<Utc>, DateTime<Utc>, String, String, Option<String>, Option<Uuid>, i32, i32, i32, bool, Option<String>, Option<f64>, Option<Uuid>, Option<Uuid>);

const ENTRY_SELECT: &str = "SELECT i.starts_at, i.ends_at, i.kind, i.title, i.subtitle, i.media_item_id, i.in_ms, i.out_ms, i.guide_group, i.in_guide, \
         COALESCE(m.file_path, f.path), m.start_time_seconds, sl.schedule_id, i.preset_id \
     FROM tv_playout_items i \
     LEFT JOIN media_items m ON m.id = i.media_item_id \
     LEFT JOIN tv_filler_files f ON f.id = i.filler_file_id \
     LEFT JOIN tv_slots sl ON sl.id = i.slot_id";

fn entry_from_row(r: EntryRow) -> PlayoutEntry {
    PlayoutEntry {
        starts_at: r.0,
        ends_at: r.1,
        kind: ItemKind::from_db(&r.2).unwrap_or(ItemKind::Content),
        title: r.3,
        subtitle: r.4,
        media_item_id: r.5,
        in_ms: r.6,
        out_ms: r.7,
        guide_group: r.8,
        in_guide: r.9,
        schedule_id: r.12,
        preset_id: r.13,
        path: r.10,
        origin_seconds: r.11.unwrap_or(0.0),
    }
}

/// The entry playing at `at`, if any (none in a gap).
pub async fn item_at(pool: &PgPool, channel_id: Uuid, at: DateTime<Utc>) -> Result<Option<PlayoutEntry>, DbError> {
    let (channel_id, by) = timeline_of(pool, channel_id).await?;
    if !by.is_zero() {
        return Ok(Box::pin(item_at(pool, channel_id, at - by)).await?.map(|e| shifted(e, by)));
    }
    let row: Option<EntryRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ENTRY_SELECT} WHERE i.channel_id = $1 AND i.starts_at <= $2 AND i.ends_at > $2 ORDER BY i.starts_at DESC LIMIT 1"
    )))
    .bind(channel_id)
    .bind(at)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(entry_from_row))
}

/// The first entry starting after `at`.
pub async fn item_after(pool: &PgPool, channel_id: Uuid, at: DateTime<Utc>) -> Result<Option<PlayoutEntry>, DbError> {
    let (channel_id, by) = timeline_of(pool, channel_id).await?;
    if !by.is_zero() {
        return Ok(Box::pin(item_after(pool, channel_id, at - by)).await?.map(|e| shifted(e, by)));
    }
    let row: Option<EntryRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ENTRY_SELECT} WHERE i.channel_id = $1 AND i.starts_at > $2 ORDER BY i.starts_at LIMIT 1"
    )))
    .bind(channel_id)
    .bind(at)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(entry_from_row))
}

/// A random file of the channel's fallback preset (what plays when the
/// timeline has a gap): path and duration in milliseconds.
pub async fn fallback_file(pool: &PgPool, channel_id: Uuid) -> Result<Option<(String, i32)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT f.path, f.duration_ms FROM tv_channels c \
         JOIN tv_filler_presets p ON p.id = c.fallback_filler_id \
         JOIN tv_filler_files f ON f.folder_id = ANY(p.folder_ids) \
         JOIN tv_filler_folders d ON d.id = f.folder_id AND d.enabled \
         WHERE c.id = $1 ORDER BY random() LIMIT 1",
    )
    .bind(channel_id)
    .fetch_optional(pool)
    .await?)
}

/// Entries overlapping `[from, to)`, in order.
pub async fn items_between(pool: &PgPool, channel_id: Uuid, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<PlayoutEntry>, DbError> {
    let (channel_id, by) = timeline_of(pool, channel_id).await?;
    if !by.is_zero() {
        return Ok(Box::pin(items_between(pool, channel_id, from - by, to - by)).await?.into_iter().map(|e| shifted(e, by)).collect());
    }
    let rows: Vec<EntryRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ENTRY_SELECT} WHERE i.channel_id = $1 AND i.ends_at > $2 AND i.starts_at < $3 ORDER BY i.starts_at"
    )))
    .bind(channel_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(entry_from_row).collect())
}

/// Whether an item plays on some own channel (the IPTV poster route
/// serves only those).
pub async fn on_air(pool: &PgPool, media_item_id: Uuid) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM tv_playout_items WHERE media_item_id = $1)").bind(media_item_id).fetch_one(pool).await?)
}

/// One programme of the guide: a film or episode with its ads.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Programme {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub title: String,
    pub subtitle: Option<String>,
    pub media_item_id: Option<Uuid>,
    pub description: Option<String>,
    /// Faza 27: for the extended guide.
    #[serde(default)]
    pub season: Option<i32>,
    #[serde(default)]
    pub episode: Option<i32>,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub genres: Vec<String>,
    /// The colour of the schedule (ramówka) it comes from.
    #[serde(default)]
    pub color: Option<String>,
}

/// What the guide shows about an item besides its title.
#[derive(Debug, Clone, Default)]
pub struct ItemInfo {
    pub description: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub year: Option<i32>,
    pub genres: Vec<String>,
}

/// Groups timeline entries into guide programmes: consecutive entries of one
/// guide group that include a content entry shown in the guide.
pub fn programmes_from(entries: &[PlayoutEntry], info: &HashMap<Uuid, ItemInfo>, colors: &HashMap<Uuid, String>) -> Vec<Programme> {
    let mut out: Vec<Programme> = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        let group = entries[i].guide_group;
        let mut j = i;
        while j < entries.len() && entries[j].guide_group == group {
            j += 1;
        }
        if let Some(content) = entries[i..j].iter().find(|e| e.kind == ItemKind::Content && e.in_guide) {
            let item = content.media_item_id.and_then(|id| info.get(&id)).cloned().unwrap_or_default();
            out.push(Programme {
                starts_at: entries[i].starts_at,
                ends_at: entries[j - 1].ends_at,
                title: content.title.clone(),
                subtitle: content.subtitle.clone(),
                media_item_id: content.media_item_id,
                description: item.description,
                season: item.season,
                episode: item.episode,
                year: item.year,
                genres: item.genres,
                color: content.schedule_id.and_then(|id| colors.get(&id).cloned()),
            });
        }
        i = j;
    }
    out
}

/// The guide of one channel between two times.
pub async fn guide(pool: &PgPool, channel_id: Uuid, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Programme>, DbError> {
    let entries = items_between(pool, channel_id, from, to).await?;
    let ids: Vec<Uuid> = entries.iter().filter_map(|e| e.media_item_id).collect();
    #[allow(clippy::type_complexity)]
    let described: Vec<(Uuid, Option<String>, Option<i32>, Option<i32>, Option<i32>, Vec<String>)> = if ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as(
            "SELECT id, overview, season_number, episode_number, year, \
                 ARRAY(SELECT jsonb_array_elements_text(CASE WHEN jsonb_typeof(metadata->'provider_data'->'genres') = 'array' \
                     THEN metadata->'provider_data'->'genres' ELSE '[]'::jsonb END)) \
             FROM media_items WHERE id = ANY($1)",
        )
        .bind(&ids)
        .fetch_all(pool)
        .await?
    };
    let info = described
        .into_iter()
        .map(|(id, description, season, episode, year, genres)| (id, ItemInfo { description, season, episode, year, genres }))
        .collect();
    let (timeline, _) = timeline_of(pool, channel_id).await?;
    let colors: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, color FROM tv_schedules WHERE channel_id = $1").bind(timeline).fetch_all(pool).await?;
    Ok(programmes_from(&entries, &info, &colors.into_iter().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(group: i32, kind: ItemKind, minute: i64, len: i64, title: &str) -> PlayoutEntry {
        let start = DateTime::<Utc>::from_timestamp(1_800_000_000, 0).unwrap() + Duration::minutes(minute);
        PlayoutEntry {
            starts_at: start,
            ends_at: start + Duration::minutes(len),
            kind,
            title: title.into(),
            subtitle: None,
            media_item_id: None,
            in_ms: 0,
            out_ms: (len * 60_000) as i32,
            guide_group: group,
            in_guide: true,
            schedule_id: None,
            preset_id: None,
            path: None,
            origin_seconds: 0.0,
        }
    }

    #[test]
    fn a_programme_is_a_film_with_its_ads() {
        let entries = [
            entry(1, ItemKind::Pre, 0, 2, "Reklama"),
            entry(1, ItemKind::Content, 2, 40, "Film A"),
            entry(1, ItemKind::Post, 42, 3, "Reklama"),
            entry(2, ItemKind::Tail, 45, 15, "Przerwa"),
            entry(3, ItemKind::Content, 60, 30, "Film B"),
        ];
        let programmes = programmes_from(&entries, &HashMap::new(), &HashMap::new());
        assert_eq!(programmes.len(), 2, "a group without content is not a programme");
        assert_eq!((programmes[0].title.as_str(), programmes[0].starts_at, programmes[0].ends_at), ("Film A", entries[0].starts_at, entries[2].ends_at));
        assert_eq!(programmes[1].title, "Film B");
    }

    #[test]
    fn content_hidden_from_the_guide_is_left_out() {
        let mut hidden = entry(1, ItemKind::Content, 0, 30, "Ukryte");
        hidden.in_guide = false;
        assert!(programmes_from(&[hidden], &HashMap::new(), &HashMap::new()).is_empty());
    }

    #[test]
    fn candidates_need_a_known_duration() {
        let id = Uuid::new_v4();
        assert!(candidate_from_row((id, None, None, None, None, "x".into(), None, vec![], "movie".into(), None)).is_none());
        assert!(candidate_from_row((id, Some(0.0), None, None, None, "x".into(), None, vec![], "movie".into(), None)).is_none());
        let episode = candidate_from_row((id, Some(1500.4), Some(2), Some(5), Some(2019), "Show".into(), Some("Pilot".into()), vec![60_000], "episode".into(), Some("tv_shows".into()))).unwrap();
        assert_eq!((episode.duration_ms, episode.subtitle.as_deref()), (1_500_400, Some("S02E05 Pilot")));
        // Faza 33: the kind the filler rules go by.
        assert_eq!(episode.kind, lisek_tv::ContentKind::Episode);
        let concert = candidate_from_row((id, Some(60.0), None, None, None, "Live".into(), None, vec![], "movie".into(), Some("concerts".into()))).unwrap();
        assert_eq!(concert.kind, lisek_tv::ContentKind::Concert);
        let film = candidate_from_row((id, Some(60.0), None, None, None, "Film".into(), None, vec![], "movie".into(), Some("movies".into()))).unwrap();
        assert_eq!(film.kind, lisek_tv::ContentKind::Movie);
    }
}
