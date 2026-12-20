//! Faza 30: what the channel studio needs from the database — a dry run
//! of the engine (the simulator), EPG title templates, the configuration
//! history with restore, and the facts the channel health check reads.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::tv::{
    self, Bumpers, ChannelInput, PlayoutEntry, Programme, ScheduleInput, SlotInput, Watermark, channel_extras, engine_fillers, engine_schedules,
};
use crate::{DbError, PgPool};

/// What the channel would play from `from` to `to` if it started afresh
/// now (an empty engine state), planned by the same engine as the
/// playout. Nothing is saved. `None`: no such channel.
pub async fn simulate(pool: &PgPool, channel_id: Uuid, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Option<Vec<PlayoutEntry>>, DbError> {
    let mut conn = pool.acquire().await?;
    let channel: Option<(String, i64)> = sqlx::query_as("SELECT timezone, seed FROM tv_channels WHERE id = $1").bind(channel_id).fetch_optional(&mut *conn).await?;
    let Some((zone, seed)) = channel else { return Ok(None) };
    let tz = lisek_tv::parse_zone(&zone).unwrap_or(lisek_tv::Tz::UTC);
    let schedules = engine_schedules(&mut conn, channel_id).await?;
    let fillers = engine_fillers(&mut conn).await?;
    let extras = channel_extras(&mut conn, channel_id).await?;
    let mut state = lisek_tv::EngineState::default();
    lisek_tv::restart_channel(&schedules, tz, from, &mut state);
    state.next_start = Some(from);
    let out = lisek_tv::build_channel(&lisek_tv::ChannelBuildInput { channel_seed: seed, tz, extras: &extras, schedules: &schedules, fillers: &fillers, state, from, until: to });
    let owner: HashMap<Uuid, Uuid> = schedules.iter().flat_map(|s| s.slots.iter().map(move |slot| (slot.id, s.id))).collect();
    Ok(Some(
        out.items
            .into_iter()
            .filter(|i| i.ends_at > from && i.starts_at < to)
            .map(|i| PlayoutEntry {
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
            })
            .collect(),
    ))
}

// EPG templates --------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EpgTemplates {
    /// E.g. `{tytuł}[ – S{sezon}E{odc}]`; `None`: the title as it is.
    pub title: Option<String>,
    /// E.g. `{odcinek}. {opis}`; `None`: the description as it is.
    pub description: Option<String>,
}

pub async fn epg_templates(pool: &PgPool, channel_id: Uuid) -> Result<Option<EpgTemplates>, DbError> {
    let row: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT epg_title_template, epg_description_template FROM tv_channels WHERE id = $1").bind(channel_id).fetch_optional(pool).await?;
    Ok(row.map(|(title, description)| EpgTemplates { title, description }))
}

pub async fn set_epg_templates(pool: &PgPool, channel_id: Uuid, t: &EpgTemplates) -> Result<bool, DbError> {
    Ok(sqlx::query("UPDATE tv_channels SET epg_title_template = $2, epg_description_template = $3 WHERE id = $1")
        .bind(channel_id)
        .bind(&t.title)
        .bind(&t.description)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

/// Fills a template for one programme. Placeholders: `{tytuł}`
/// (`{tytul}`, `{title}`), `{odcinek}` (the episode title), `{sezon}`,
/// `{odc}` (two digits), `{rok}`, `{gatunek}`, `{opis}`. A part in
/// `[square brackets]` disappears when a placeholder in it has no value
/// (a film has no season), so `{tytuł}[ – S{sezon}E{odc}]` works for both.
pub fn apply_template(template: &str, p: &Programme) -> String {
    let value = |name: &str| -> Option<String> {
        match name {
            "tytuł" | "tytul" | "title" => Some(p.title.clone()),
            "odcinek" | "episode" => p.subtitle.clone().filter(|s| !s.is_empty()),
            "sezon" | "season" => p.season.map(|s| format!("{s:02}")),
            "odc" | "ep" => p.episode.map(|e| format!("{e:02}")),
            "rok" | "year" => p.year.map(|y| y.to_string()),
            "gatunek" | "genre" => p.genres.first().cloned(),
            "opis" | "description" => p.description.clone().filter(|d| !d.is_empty()),
            _ => None,
        }
    };
    // Returns the filled text and whether every placeholder had a value.
    fn fill(text: &str, value: &dyn Fn(&str) -> Option<String>) -> (String, bool) {
        let mut out = String::new();
        let mut complete = true;
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let Some(close) = rest[open..].find('}') else {
                out.push_str(&rest[open..]);
                return (out, complete);
            };
            let name = &rest[open + 1..open + close];
            match value(name) {
                Some(v) => out.push_str(&v),
                None => complete = false,
            }
            rest = &rest[open + close + 1..];
        }
        out.push_str(rest);
        (out, complete)
    }
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('[') {
        out.push_str(&fill(&rest[..open], &value).0);
        let Some(close) = rest[open..].find(']') else { break };
        let (part, complete) = fill(&rest[open + 1..open + close], &value);
        if complete {
            out.push_str(&part);
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(&fill(rest, &value).0);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The guide with the channel's templates applied.
pub async fn templated_guide(pool: &PgPool, channel_id: Uuid, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Programme>, DbError> {
    let mut programmes = tv::guide(pool, channel_id, from, to).await?;
    if let Some(t) = epg_templates(pool, channel_id).await? {
        apply_templates(&mut programmes, &t);
    }
    Ok(programmes)
}

pub fn apply_templates(programmes: &mut [Programme], t: &EpgTemplates) {
    for p in programmes {
        let title = t.title.as_deref().map(|tpl| apply_template(tpl, p)).filter(|v| !v.is_empty());
        let description = t.description.as_deref().map(|tpl| apply_template(tpl, p)).filter(|v| !v.is_empty());
        if let Some(title) = title {
            p.title = title;
        }
        if let Some(d) = description {
            p.description = Some(d);
        }
    }
}

// History ----------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotSchedule {
    pub id: Uuid,
    pub is_default: bool,
    pub input: ScheduleInput,
    pub slots: Vec<SlotInput>,
}

/// A channel's whole configuration, as stored in the history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub channel: ChannelInput,
    pub watermark: Watermark,
    pub bumpers: Bumpers,
    pub timeshift_of: Option<Uuid>,
    pub timeshift_minutes: i32,
    #[serde(default)]
    pub epg: EpgTemplates,
    pub schedules: Vec<SnapshotSchedule>,
}

pub async fn snapshot(pool: &PgPool, channel_id: Uuid) -> Result<Option<Snapshot>, DbError> {
    let Some(c) = tv::get_channel(pool, channel_id).await? else { return Ok(None) };
    let mut schedules = Vec::new();
    for s in tv::list_schedules(pool, channel_id).await? {
        let slots = tv::list_schedule_slots(pool, s.id).await?.into_iter().map(|slot| slot.slot).collect();
        schedules.push(SnapshotSchedule { id: s.id, is_default: s.is_default, input: s.input(), slots });
    }
    Ok(Some(Snapshot {
        channel: ChannelInput {
            number: c.number,
            name: c.name,
            group_title: c.group_title,
            enabled: c.enabled,
            timezone: c.timezone,
            quality: c.quality,
            fallback_filler_id: c.fallback_filler_id,
            keep_running: c.keep_running,
        },
        watermark: c.watermark,
        bumpers: c.bumpers,
        timeshift_of: c.timeshift_of,
        timeshift_minutes: c.timeshift_minutes,
        epg: epg_templates(pool, channel_id).await?.unwrap_or_default(),
        schedules,
    }))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct HistoryEntry {
    pub id: Uuid,
    pub username: Option<String>,
    pub summary: String,
    pub created_at: DateTime<Utc>,
}

/// Records the channel's configuration as it is now. Nothing is recorded
/// when it equals the last entry. Keeps the last 100 entries.
pub async fn record(pool: &PgPool, channel_id: Uuid, user_id: Option<Uuid>, username: Option<&str>, summary: &str) -> Result<Option<HistoryEntry>, DbError> {
    let Some(snap) = snapshot(pool, channel_id).await? else { return Ok(None) };
    let value = serde_json::to_value(&snap).map_err(|e| DbError::Other(e.to_string()))?;
    let last: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT snapshot FROM tv_channel_history WHERE channel_id = $1 ORDER BY created_at DESC LIMIT 1").bind(channel_id).fetch_optional(pool).await?;
    if last.as_ref() == Some(&value) {
        return Ok(None);
    }
    let summary: String = summary.chars().take(300).collect();
    let row: HistoryEntry = sqlx::query_as(
        "INSERT INTO tv_channel_history (channel_id, user_id, username, summary, snapshot) VALUES ($1, $2, $3, $4, $5) \
         RETURNING id, username, summary, created_at",
    )
    .bind(channel_id)
    .bind(user_id)
    .bind(username)
    .bind(if summary.trim().is_empty() { "Zmiana".to_string() } else { summary })
    .bind(&value)
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "DELETE FROM tv_channel_history WHERE channel_id = $1 AND id NOT IN \
         (SELECT id FROM tv_channel_history WHERE channel_id = $1 ORDER BY created_at DESC LIMIT 100)",
    )
    .bind(channel_id)
    .execute(pool)
    .await?;
    Ok(Some(row))
}

pub async fn history(pool: &PgPool, channel_id: Uuid) -> Result<Vec<HistoryEntry>, DbError> {
    Ok(sqlx::query_as("SELECT id, username, summary, created_at FROM tv_channel_history WHERE channel_id = $1 ORDER BY created_at DESC")
        .bind(channel_id)
        .fetch_all(pool)
        .await?)
}

/// A stored snapshot of one channel.
pub async fn stored_snapshot(pool: &PgPool, channel_id: Uuid, history_id: Uuid) -> Result<Option<Snapshot>, DbError> {
    let value: Option<serde_json::Value> = sqlx::query_scalar("SELECT snapshot FROM tv_channel_history WHERE id = $1 AND channel_id = $2")
        .bind(history_id)
        .bind(channel_id)
        .fetch_optional(pool)
        .await?;
    Ok(value.and_then(|v| serde_json::from_value(v).ok()))
}

/// Puts a snapshot back: the channel's fields, logo settings, cards and
/// idents, the time shift, the EPG templates, and its schedules (kept by
/// id, recreated when gone, the ones added since removed). The channel
/// number stays the one it has now when another channel took the old one.
pub async fn restore(pool: &PgPool, channel_id: Uuid, snap: &Snapshot) -> Result<bool, DbError> {
    let Some(current) = tv::get_channel(pool, channel_id).await? else { return Ok(false) };
    let mut input = snap.channel.clone();
    if input.number != current.number && tv::number_taken(pool, &input.number, Some(channel_id)).await? {
        input.number = current.number.clone();
    }
    tv::update_channel(pool, channel_id, &input).await?;
    tv::set_watermark(pool, channel_id, &snap.watermark).await?;
    tv::set_bumpers(pool, channel_id, &snap.bumpers).await?;
    tv::set_timeshift(pool, channel_id, snap.timeshift_of, snap.timeshift_minutes).await?;
    set_epg_templates(pool, channel_id, &snap.epg).await?;
    let existing = tv::list_schedules(pool, channel_id).await?;
    let default = tv::default_schedule(pool, channel_id).await?;
    let mut kept: Vec<Uuid> = Vec::new();
    for s in &snap.schedules {
        let target = if s.is_default {
            default
        } else if existing.iter().any(|e| e.id == s.id) {
            Some(s.id)
        } else {
            tv::create_schedule(pool, channel_id, &s.input).await?.map(|c| c.id)
        };
        let Some(target) = target else { continue };
        tv::update_schedule(pool, target, &s.input).await?;
        tv::replace_schedule_slots(pool, target, &s.slots).await?;
        kept.push(target);
    }
    for e in existing.iter().filter(|e| !e.is_default && !kept.contains(&e.id)) {
        tv::delete_schedule(pool, e.id).await?;
    }
    Ok(true)
}

// Health -----------------------------------------------------------------------

/// How far ahead the timeline is planned, and the last build error.
pub async fn build_state(pool: &PgPool, channel_id: Uuid) -> Result<(Option<DateTime<Utc>>, Option<String>), DbError> {
    let row: Option<(Option<DateTime<Utc>>, Option<String>)> =
        sqlx::query_as("SELECT built_until, last_error FROM tv_channel_state WHERE channel_id = $1").bind(channel_id).fetch_optional(pool).await?;
    Ok(row.unwrap_or((None, None)))
}

/// Faza 42: programmes (films, episodes, breaks) on the timeline that have
/// not ended yet. 0 on an enabled channel: it has nothing to show.
pub async fn items_ahead(pool: &PgPool, channel_id: Uuid) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM tv_playout_items WHERE channel_id = $1 AND ends_at > now()")
        .bind(channel_id)
        .fetch_one(pool)
        .await?)
}

/// How many films and episodes with a known length a slot source has.
pub async fn source_size(pool: &PgPool, kind: &str, id: Uuid) -> Result<usize, DbError> {
    let mut conn = pool.acquire().await?;
    Ok(tv::candidates(&mut conn, kind, id).await?.len())
}

/// Faza 33: one file a set would play next, for "show the next draws".
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PreviewPick {
    pub file_id: Uuid,
    pub title: String,
    pub duration_ms: i64,
}

/// Faza 33: what a set would play the next `count` times, by the engine
/// itself (one pick per short programme, from a fresh state; the seed is
/// fixed, so the preview is stable). `None`: no such set.
pub async fn preview_preset(pool: &PgPool, preset_id: Uuid, count: usize) -> Result<Option<Vec<PreviewPick>>, DbError> {
    let mut conn = pool.acquire().await?;
    let fillers = engine_fillers(&mut conn).await?;
    let Some(preset) = fillers.get(&preset_id) else { return Ok(None) };
    let titles: HashMap<Uuid, (String, i64)> = preset.files.iter().map(|f| (f.id, (f.title.clone(), f.duration_ms))).collect();
    let mut one = preset.clone();
    one.mode = lisek_tv::FillerMode::Count;
    one.count = 1;
    let fillers: HashMap<Uuid, lisek_tv::FillerPreset> = [(preset_id, one)].into_iter().collect();
    let candidates: Vec<lisek_tv::Candidate> = (0..count.clamp(1, 50))
        .map(|i| lisek_tv::Candidate {
            id: Uuid::from_u128(i as u128 + 1),
            duration_ms: 60_000,
            season: None,
            episode: None,
            year: None,
            title: String::new(),
            subtitle: None,
            chapters_ms: Vec::new(),
            kind: lisek_tv::ContentKind::Movie,
        })
        .collect();
    let n = candidates.len();
    let slot = lisek_tv::SlotSpec {
        id: Uuid::nil(),
        start_time: None,
        start_mode: lisek_tv::StartMode::Strict,
        days_of_week: 127,
        play_order: lisek_tv::PlayOrder::Chronological,
        mode: lisek_tv::SlotMode::Multiple,
        count: n as u32,
        duration_minutes: 30,
        tail_mode: lisek_tv::TailMode::Offline,
        pre_filler: Some(preset_id),
        post_filler: None,
        tail_filler: None,
        title_override: None,
        in_guide: false,
        candidates,
        mid_filler: None,
        mid_breaks: lisek_tv::MidBreaks::None,
        post_every: 1,
        rules: Vec::new(),
    };
    let from = DateTime::<Utc>::from_timestamp(1_800_000_000, 0).unwrap_or_default();
    let out = lisek_tv::build(&lisek_tv::BuildInput {
        channel_seed: 1,
        tz: lisek_tv::Tz::UTC,
        extras: &lisek_tv::Extras::default(),
        slots: std::slice::from_ref(&slot),
        fillers: &fillers,
        state: lisek_tv::EngineState::default(),
        from,
        until: from + chrono::Duration::days(2),
    });
    Ok(Some(
        out.items
            .into_iter()
            .filter(|i| i.kind == lisek_tv::ItemKind::Pre)
            .filter_map(|i| i.filler_file_id.and_then(|id| titles.get(&id).map(|(title, ms)| PreviewPick { file_id: id, title: title.clone(), duration_ms: *ms })))
            .take(n)
            .collect(),
    ))
}

/// Faza 33: the kinds of programme (film, episode, concert) a slot source has.
pub async fn source_kinds(pool: &PgPool, kind: &str, id: Uuid) -> Result<std::collections::HashSet<lisek_tv::ContentKind>, DbError> {
    let mut conn = pool.acquire().await?;
    Ok(tv::candidates(&mut conn, kind, id).await?.into_iter().map(|c| c.kind).collect())
}

/// Ends the entry that plays at `now` there (its out point moves to match).
/// `false`: nothing plays. The replan that follows starts at `now`.
pub async fn end_current(pool: &PgPool, channel_id: Uuid, now: DateTime<Utc>) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "UPDATE tv_playout_items SET ends_at = $2, out_ms = in_ms + GREATEST(1, (EXTRACT(EPOCH FROM ($2 - starts_at)) * 1000)::int) \
         WHERE channel_id = $1 AND starts_at <= $2 AND ends_at > $2 AND starts_at < $2",
    )
    .bind(channel_id)
    .bind(now)
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn programme(title: &str, season: Option<i32>, episode: Option<i32>, subtitle: Option<&str>) -> Programme {
        Programme {
            starts_at: Utc::now(),
            ends_at: Utc::now(),
            title: title.into(),
            subtitle: subtitle.map(str::to_string),
            media_item_id: None,
            description: Some("Opis.".into()),
            season,
            episode,
            year: Some(1999),
            genres: vec!["Komedia".into()],
            color: None,
        }
    }

    #[test]
    fn templates_fill_placeholders_and_drop_empty_parts() {
        let ep = programme("Świat według Kiepskich", Some(3), Some(7), Some("Wesele"));
        let film = programme("Seksmisja", None, None, None);
        let tpl = "{tytuł}[ – S{sezon}E{odc}][: {odcinek}]";
        assert_eq!(apply_template(tpl, &ep), "Świat według Kiepskich – S03E07: Wesele");
        assert_eq!(apply_template(tpl, &film), "Seksmisja");
        assert_eq!(apply_template("{title} ({rok}, {gatunek})", &film), "Seksmisja (1999, Komedia)");
        assert_eq!(apply_template("{nieznane}{tytul}", &film), "Seksmisja", "unknown placeholders are empty");
        assert_eq!(apply_template("[{odcinek}. ]{opis}", &ep), "Wesele. Opis.");
        let mut list = vec![ep, film];
        apply_templates(&mut list, &EpgTemplates { title: Some(tpl.into()), description: None });
        assert_eq!(list[1].title, "Seksmisja");
        assert_eq!(list[0].description.as_deref(), Some("Opis."));
    }
}
