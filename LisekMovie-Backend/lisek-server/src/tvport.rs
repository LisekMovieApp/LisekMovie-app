//! Faza 27: a channel's whole configuration as a JSON file — a backup, or
//! a way to move a channel to another installation.
//!
//! The export holds the channel's settings, its schedules with their slots,
//! the presets and saved filters the slots use (by name), and the folders
//! of those presets (absolute paths). The logo is not included.
//!
//! An import always creates a new channel. Sources are matched by id, then
//! by name (another installation has other ids); presets and filters by
//! name, created when missing; folders only when the path is absolute and
//! a folder on this server (and it is then scanned). Whatever cannot be
//! matched is left out and listed in `warnings`.

use std::collections::HashMap;

use crate::json::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lisek_db::tv::{self as db, ChannelInput, FillerPresetRow, ScheduleInput, SlotInput};

use crate::auth::AdminUser;
use crate::state::SharedState;
use crate::tv::{TvError, clean_bumpers, clean_channel, clean_filter, clean_folder, clean_preset, clean_schedule, clean_slots, clean_watermark, pool};

pub const FORMAT: &str = "lisek-tv-channel";
pub const VERSION: u32 = 1;
/// More than this in one file is not a channel.
const MAX_SCHEDULES: usize = 30;

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ChannelExport {
    /// Always `lisek-tv-channel`.
    pub format: String,
    pub version: u32,
    pub channel: ExportedChannel,
    pub schedules: Vec<ExportedSchedule>,
    #[serde(default)]
    pub presets: Vec<ExportedPreset>,
    #[serde(default)]
    pub filters: Vec<db::TvFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ExportedChannel {
    pub number: String,
    pub name: String,
    pub group_title: Option<String>,
    pub timezone: String,
    pub quality: String,
    pub keep_running: bool,
    /// A preset name.
    pub fallback_preset: Option<String>,
    pub watermark: db::Watermark,
    pub next_up_seconds: i32,
    pub next_up_template: String,
    pub next_up_background: String,
    pub next_up_color: String,
    /// A preset name.
    pub ident_preset: Option<String>,
    pub ident_every_minutes: i32,
    /// Faza 33: station idents by programme kind; `preset` cleared, the
    /// names in `ident_rule_presets` (same order).
    #[serde(default)]
    pub ident_rules: Vec<lisek_tv::FillerRule>,
    #[serde(default)]
    pub ident_rule_presets: Vec<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ExportedSchedule {
    #[serde(flatten)]
    pub settings: ScheduleInput,
    pub is_default: bool,
    pub slots: Vec<ExportedSlot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ExportedSlot {
    /// The slot; its filler ids are replaced by the names below.
    #[serde(flatten)]
    pub slot: SlotInput,
    /// The name of the source when exported, to find it elsewhere.
    pub source_label: Option<String>,
    pub pre_preset: Option<String>,
    pub mid_preset: Option<String>,
    pub post_preset: Option<String>,
    pub tail_preset: Option<String>,
    /// Faza 33: the preset names of `slot.filler_rules` (same order).
    #[serde(default)]
    pub rule_presets: Vec<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ExportedPreset {
    #[serde(flatten)]
    pub preset: FillerPresetRow,
    /// The absolute paths of its folders.
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ImportResult {
    pub channel: db::TvChannel,
    /// What was left out or changed, one line each.
    pub warnings: Vec<String>,
}

fn not_found() -> TvError {
    TvError::new(StatusCode::NOT_FOUND, "channel_not_found")
}

#[utoipa::path(get,path="/api/admin/tv/channels/{id}/export",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=ChannelExport),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn export_channel(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<ChannelExport>, TvError> {
    let pool = pool(&state)?;
    let channel = db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    let presets = db::list_presets(&pool).await?;
    let preset_name = |id: Option<Uuid>| id.and_then(|id| presets.iter().find(|p| p.id == id).map(|p| p.name.clone()));
    let mut used_presets: Vec<Uuid> = [channel.fallback_filler_id, channel.bumpers.ident_preset_id].into_iter().flatten().collect();
    used_presets.extend(channel.bumpers.ident_rules.0.iter().filter_map(|r| r.preset));
    let mut used_filters: Vec<Uuid> = Vec::new();
    let mut schedules = Vec::new();
    for schedule in db::list_schedules(&pool, id).await? {
        let mut slots = Vec::new();
        for slot in db::list_schedule_slots(&pool, schedule.id).await? {
            let s = slot.slot;
            used_presets.extend([s.pre_filler_id, s.mid_filler_id, s.post_filler_id, s.tail_filler_id].into_iter().flatten());
            used_presets.extend(s.filler_rules.iter().filter_map(|r| r.preset));
            if s.source_kind == "filter" {
                used_filters.push(s.source_id);
            }
            slots.push(ExportedSlot {
                source_label: slot.source_label,
                pre_preset: preset_name(s.pre_filler_id),
                mid_preset: preset_name(s.mid_filler_id),
                post_preset: preset_name(s.post_filler_id),
                tail_preset: preset_name(s.tail_filler_id),
                rule_presets: s.filler_rules.iter().map(|r| preset_name(r.preset)).collect(),
                slot: SlotInput {
                    pre_filler_id: None,
                    mid_filler_id: None,
                    post_filler_id: None,
                    tail_filler_id: None,
                    filler_rules: s.filler_rules.iter().map(|r| lisek_tv::FillerRule { preset: None, ..r.clone() }).collect(),
                    ..s
                },
            });
        }
        schedules.push(ExportedSchedule { settings: schedule.input(), is_default: schedule.is_default, slots });
    }
    let folders = db::list_folders(&pool).await?;
    let exported_presets = presets
        .iter()
        .filter(|p| used_presets.contains(&p.id))
        .map(|p| ExportedPreset {
            folders: p.folder_ids.iter().filter_map(|f| folders.iter().find(|d| d.id == *f).map(|d| d.path.clone())).collect(),
            preset: FillerPresetRow { id: Uuid::nil(), folder_ids: Vec::new(), file_ids: Vec::new(), ..p.clone() },
        })
        .collect();
    let filters = db::list_filters(&pool)
        .await?
        .into_iter()
        .filter(|f| used_filters.contains(&f.id))
        .map(|f| db::TvFilter { id: Uuid::nil(), library_ids: Vec::new(), ..f })
        .collect();
    let b = &channel.bumpers;
    Ok(Json(ChannelExport {
        format: FORMAT.into(),
        version: VERSION,
        channel: ExportedChannel {
            number: channel.number.clone(),
            name: channel.name.clone(),
            group_title: channel.group_title.clone(),
            timezone: channel.timezone.clone(),
            quality: channel.quality.clone(),
            keep_running: channel.keep_running,
            fallback_preset: preset_name(channel.fallback_filler_id),
            watermark: channel.watermark.clone(),
            next_up_seconds: b.next_up_seconds,
            next_up_template: b.next_up_template.clone(),
            next_up_background: b.next_up_background.clone(),
            next_up_color: b.next_up_color.clone(),
            ident_preset: preset_name(b.ident_preset_id),
            ident_every_minutes: b.ident_every_minutes,
            ident_rules: b.ident_rules.0.iter().map(|r| lisek_tv::FillerRule { preset: None, ..r.clone() }).collect(),
            ident_rule_presets: b.ident_rules.0.iter().map(|r| preset_name(r.preset)).collect(),
        },
        schedules,
        presets: exported_presets,
        filters,
    }))
}

/// A folder path from a file: absolute, normalized, and a folder here.
async fn usable_folder(path: &str) -> Option<String> {
    let path = clean_folder(path).ok()?;
    tokio::fs::metadata(&path).await.ok().filter(|m| m.is_dir()).map(|_| path)
}

#[utoipa::path(post,path="/api/admin/tv/channels/import",tag="admin",request_body=ChannelExport,responses((status=200,body=ImportResult),(status=400,description="invalid_export"),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn import_channel(_admin: AdminUser, State(state): State<SharedState>, Json(file): Json<ChannelExport>) -> Result<Json<ImportResult>, TvError> {
    let pool = pool(&state)?;
    if file.format != FORMAT || file.version != VERSION {
        return Err(TvError::invalid("invalid_export", "format"));
    }
    if file.schedules.len() > MAX_SCHEDULES || file.schedules.iter().filter(|s| s.is_default).count() > 1 {
        return Err(TvError::invalid("invalid_export", "schedules"));
    }
    let mut warnings = Vec::new();

    // Presets by name; missing ones are created with the folders that exist here.
    let mut presets: HashMap<String, Uuid> = db::list_presets(&pool).await?.into_iter().map(|p| (p.name.to_lowercase(), p.id)).collect();
    for exported in &file.presets {
        let key = exported.preset.name.trim().to_lowercase();
        if presets.contains_key(&key) {
            continue;
        }
        let mut folder_ids = Vec::new();
        for path in &exported.folders {
            let Some(path) = usable_folder(path).await else {
                warnings.push(format!("folder not found on this server: {path}"));
                continue;
            };
            let id = match db::add_folder(&pool, &path).await? {
                Some(folder) => {
                    crate::tv::spawn_scan(state.clone(), folder.id, path.clone());
                    folder.id
                }
                None => match db::list_folders(&pool).await?.into_iter().find(|f| f.path == path) {
                    Some(f) => f.id,
                    None => continue,
                },
            };
            folder_ids.push(id);
        }
        let row = FillerPresetRow { id: Uuid::nil(), folder_ids, file_ids: Vec::new(), ..exported.preset.clone() };
        let Ok(row) = clean_preset(row) else {
            warnings.push(format!("preset skipped (invalid): {}", exported.preset.name));
            continue;
        };
        if let Some(saved) = db::save_preset(&pool, &row).await? {
            presets.insert(key, saved.id);
        }
    }
    let preset = |name: &Option<String>| name.as_ref().and_then(|n| presets.get(&n.trim().to_lowercase()).copied());

    // Saved filters by name.
    let mut filters: HashMap<String, Uuid> = db::list_filters(&pool).await?.into_iter().map(|f| (f.name.to_lowercase(), f.id)).collect();
    for exported in &file.filters {
        let key = exported.name.trim().to_lowercase();
        if filters.contains_key(&key) {
            continue;
        }
        match clean_filter(db::TvFilter { id: Uuid::nil(), ..exported.clone() }) {
            Ok(f) => {
                if let Some(saved) = db::save_filter(&pool, &f).await? {
                    filters.insert(key, saved.id);
                }
            }
            Err(_) => warnings.push(format!("filter skipped (invalid): {}", exported.name)),
        }
    }

    // The channel: its number when free, else the next free one.
    let c = &file.channel;
    let body = crate::tv::ChannelBody {
        number: c.number.clone(),
        name: c.name.clone(),
        group_title: c.group_title.clone(),
        enabled: true,
        timezone: c.timezone.clone(),
        quality: c.quality.clone(),
        fallback_filler_id: preset(&c.fallback_preset),
        keep_running: c.keep_running,
    };
    let mut input: ChannelInput = clean_channel(body)?;
    if input.number.is_empty() || db::number_taken(&pool, &input.number, None).await? {
        let free = db::next_free_number(&pool).await?;
        if !input.number.is_empty() {
            warnings.push(format!("number {} is taken; the channel got {free}", input.number));
        }
        input.number = free;
    }
    let channel = db::create_channel(&pool, &input).await?;
    let watermark = clean_watermark(c.watermark.clone()).unwrap_or_default();
    db::set_watermark(&pool, channel.id, &watermark).await?;
    let bumpers = db::Bumpers {
        next_up_seconds: c.next_up_seconds,
        next_up_template: c.next_up_template.clone(),
        next_up_background: c.next_up_background.clone(),
        next_up_color: c.next_up_color.clone(),
        next_up_video_id: None,
        ident_preset_id: preset(&c.ident_preset),
        ident_every_minutes: c.ident_every_minutes,
        ident_rules: db::Json(
            c.ident_rules.iter().enumerate().map(|(i, r)| lisek_tv::FillerRule { preset: c.ident_rule_presets.get(i).and_then(&preset), ..r.clone() }).collect(),
        ),
    };
    match clean_bumpers(bumpers) {
        Ok(b) => {
            db::set_bumpers(&pool, channel.id, &b).await?;
        }
        Err(_) => warnings.push("the coming-up card settings were invalid and left at their defaults".into()),
    }

    // Schedules and their slots.
    let default = db::default_schedule(&pool, channel.id).await?.ok_or_else(not_found)?;
    for exported in &file.schedules {
        let settings = match clean_schedule(exported.settings.clone()) {
            Ok(s) => s,
            Err(_) => {
                warnings.push(format!("schedule skipped (invalid): {}", exported.settings.name));
                continue;
            }
        };
        let target = if exported.is_default {
            db::update_schedule(&pool, default, &settings).await?;
            default
        } else {
            match db::create_schedule(&pool, channel.id, &settings).await? {
                Some(s) => s.id,
                None => continue,
            }
        };
        let mut slots = Vec::new();
        for (i, e) in exported.slots.iter().enumerate() {
            let mut slot = e.slot.clone();
            let found = if slot.source_kind == "filter" {
                match e.source_label.as_ref().and_then(|l| filters.get(&l.trim().to_lowercase())) {
                    Some(id) => Some(*id),
                    None => db::resolve_source(&pool, "filter", slot.source_id, e.source_label.as_deref()).await?,
                }
            } else {
                db::resolve_source(&pool, &slot.source_kind, slot.source_id, e.source_label.as_deref()).await?
            };
            let Some(source) = found else {
                warnings.push(format!(
                    "{}, entry {}: source not found ({} {})",
                    settings.name,
                    i + 1,
                    slot.source_kind,
                    e.source_label.as_deref().unwrap_or("?")
                ));
                continue;
            };
            slot.source_id = source;
            slot.pre_filler_id = preset(&e.pre_preset);
            slot.mid_filler_id = preset(&e.mid_preset);
            slot.post_filler_id = preset(&e.post_preset);
            slot.tail_filler_id = preset(&e.tail_preset);
            for (i, rule) in slot.filler_rules.iter_mut().enumerate() {
                rule.preset = e.rule_presets.get(i).and_then(&preset);
            }
            slots.push(slot);
        }
        match clean_slots(slots) {
            Ok(slots) => {
                db::replace_schedule_slots(&pool, target, &slots).await?;
            }
            Err(_) => warnings.push(format!("{}: invalid entries, the schedule was left empty", settings.name)),
        }
    }
    state.tv_wakeup.notify_one();
    tracing::info!(channel = %channel.name, warnings = warnings.len(), "TV channel imported");
    let channel = db::get_channel(&pool, channel.id).await?.ok_or_else(not_found)?;
    Ok(Json(ImportResult { channel, warnings }))
}
