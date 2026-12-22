//! Faza 30: the channel studio's endpoints — the simulator (a dry run of
//! the playout engine), the channel health check, EPG templates, the
//! configuration history with restore, and skipping what plays now.

use std::collections::{HashMap, HashSet};

use crate::json::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lisek_db::tv as db;
use lisek_db::tv_studio::{self as studio, EpgTemplates, HistoryEntry};

use crate::auth::AdminUser;
use crate::state::SharedState;
use crate::tv::{TvError, pool};

fn not_found() -> TvError {
    TvError::new(StatusCode::NOT_FOUND, "channel_not_found")
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct SimulateQuery {
    /// Start (default: now).
    pub from: Option<DateTime<Utc>>,
    /// 1 to 72 (default 1).
    pub hours: Option<i64>,
}

/// What the channel would play if it started afresh at `from`, planned by
/// the playout engine itself (ads, bumpers, idents). Nothing is saved.
#[utoipa::path(get,path="/api/admin/tv/channels/{id}/simulate",tag="admin",params(("id"=Uuid,Path),SimulateQuery),responses((status=200,body=Vec<db::PlayoutEntry>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn simulate(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Query(q): Query<SimulateQuery>) -> Result<Json<Vec<db::PlayoutEntry>>, TvError> {
    let from = q.from.unwrap_or_else(Utc::now);
    let hours = q.hours.unwrap_or(1).clamp(1, 72);
    Ok(Json(studio::simulate(&pool(&state)?, id, from, from + Duration::hours(hours)).await?.ok_or_else(not_found)?))
}

/// One finding of the health check. `code` names the message, `params`
/// fill it; `section` is where the studio fixes it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct HealthIssue {
    /// `error`, `warning` or `info`.
    pub severity: String,
    pub code: String,
    pub params: HashMap<String, String>,
    /// `general`, `look`, `schedules`, `ads`, `epg`, `advanced`.
    pub section: String,
    /// The schedule (ramówka) concerned, when there is one.
    pub schedule_id: Option<Uuid>,
}

fn issue(severity: &str, code: &str, section: &str, schedule_id: Option<Uuid>, params: &[(&str, String)]) -> HealthIssue {
    HealthIssue {
        severity: severity.into(),
        code: code.into(),
        section: section.into(),
        schedule_id,
        params: params.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
    }
}

const DAY_NAMES: [&str; 7] = ["pn", "wt", "śr", "cz", "pt", "so", "nd"];

/// Weekdays (Monday = bit 0) no enabled schedule with entries covers. The
/// default schedule covers every day it is set for.
pub fn uncovered_days(schedules: &[(i16, bool, usize)]) -> Vec<usize> {
    let covered = schedules.iter().filter(|(_, enabled, slots)| *enabled && *slots > 0).fold(0i16, |acc, (days, _, _)| acc | days);
    (0..7).filter(|d| covered & (1 << d) == 0).collect()
}

/// Fixed-time entries of one schedule that start at the same minute on a
/// shared day (the second never plays).
pub fn overlapping(slots: &[(Option<String>, i16)]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for i in 0..slots.len() {
        for j in i + 1..slots.len() {
            if let (Some(a), Some(b)) = (&slots[i].0, &slots[j].0)
                && a == b
                && slots[i].1 & slots[j].1 != 0
            {
                out.push((i, j));
            }
        }
    }
    out
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct PreviewQuery {
    /// How many draws (1 to 50; default 10).
    pub count: Option<usize>,
}

/// Faza 33: the next draws of a set, as the engine makes them.
#[utoipa::path(get,path="/api/admin/tv/fillers/presets/{id}/preview",tag="admin",params(("id"=Uuid,Path),PreviewQuery),responses((status=200,body=Vec<studio::PreviewPick>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn preview_preset(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Query(q): Query<PreviewQuery>) -> Result<Json<Vec<studio::PreviewPick>>, TvError> {
    let picks = studio::preview_preset(&pool(&state)?, id, q.count.unwrap_or(10).clamp(1, 50)).await?;
    Ok(Json(picks.ok_or_else(|| TvError::new(StatusCode::NOT_FOUND, "preset_not_found"))?))
}

/// Faza 33: one set as the overlap check sees it.
pub struct SetShape<'a> {
    pub name: &'a str,
    pub content_kind: &'a str,
    pub folders: Vec<(Uuid, &'a str)>,
    pub files: HashSet<Uuid>,
}

/// Faza 33: pairs of sets that do not keep apart: the same folder in both,
/// one's folder inside the other's, or files in both while they are for
/// different kinds of programme (a film ident set and a series one drawing
/// from one pool: the report of Faza 33). `(code, a, b)`.
pub fn set_overlaps<'a>(sets: &[SetShape<'a>]) -> Vec<(&'static str, &'a str, &'a str)> {
    let inside = |child: &str, parent: &str| {
        let parent = parent.trim_end_matches(['/', '\\']);
        child.len() > parent.len() && child.starts_with(parent) && matches!(child.as_bytes()[parent.len()], b'/' | b'\\')
    };
    let mut out = Vec::new();
    for i in 0..sets.len() {
        for j in i + 1..sets.len() {
            let (a, b) = (&sets[i], &sets[j]);
            if a.folders.iter().any(|(id, _)| b.folders.iter().any(|(other, _)| other == id)) {
                out.push(("sets_share_folder", a.name, b.name));
            } else if a.folders.iter().any(|(_, pa)| b.folders.iter().any(|(_, pb)| inside(pa, pb) || inside(pb, pa))) {
                out.push(("sets_nested_folder", a.name, b.name));
            } else if a.content_kind != b.content_kind && a.content_kind != "all" && b.content_kind != "all" && !a.files.is_disjoint(&b.files) {
                out.push(("sets_share_files", a.name, b.name));
            }
        }
    }
    out
}

#[utoipa::path(get,path="/api/admin/tv/channels/{id}/health",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=Vec<HealthIssue>),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn health(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<Vec<HealthIssue>>, TvError> {
    let pool = pool(&state)?;
    let channel = db::get_channel(&pool, id).await?.ok_or_else(not_found)?;
    let mut out = Vec::new();
    if !channel.enabled {
        out.push(issue("info", "disabled", "general", None, &[]));
    }
    if channel.watermark.enabled && !channel.has_logo {
        out.push(issue("warning", "watermark_no_logo", "look", None, &[]));
    }
    if channel.timeshift_of.is_some() {
        // A time-shifted copy has no schedules of its own.
        return Ok(Json(out));
    }
    let today = Utc::now().date_naive();
    let schedules = db::list_schedules(&pool, id).await?;
    let presets = db::list_presets(&pool).await?;
    let folders = db::list_folders(&pool).await?;
    let files = db::all_filler_files(&pool).await?;
    let enabled_folders: HashSet<Uuid> = folders.iter().filter(|f| f.enabled).map(|f| f.id).collect();
    let files_of = |preset: &db::FillerPresetRow| -> Vec<&db::FillerFileRow> {
        files
            .iter()
            .filter(|f| {
                enabled_folders.contains(&f.folder_id)
                    && db::preset_takes(&preset.folder_ids, &preset.categories, &preset.file_ids, f.id, f.folder_id, &f.effective_category)
            })
            .collect()
    };
    let mut used_presets: Vec<Uuid> = [channel.fallback_filler_id, channel.bumpers.ident_preset_id].into_iter().flatten().collect();
    used_presets.extend(channel.bumpers.ident_rules.0.iter().filter_map(|r| r.preset));
    let mut kinds_cache: HashMap<(String, Uuid), HashSet<lisek_tv::ContentKind>> = HashMap::new();
    let mut sizes: HashMap<(String, Uuid), usize> = HashMap::new();
    let mut coverage = Vec::new();
    let mut total_slots = 0;
    for s in &schedules {
        let slots = db::list_schedule_slots(&pool, s.id).await?;
        total_slots += slots.len();
        coverage.push((s.days_of_week, s.enabled, slots.len()));
        if s.date_to.is_some_and(|d| d < today) && s.enabled {
            out.push(issue("warning", "schedule_expired", "schedules", Some(s.id), &[("name", s.name.clone())]));
        }
        for (position, slot) in slots.iter().enumerate() {
            let input = &slot.slot;
            used_presets.extend([input.pre_filler_id, input.mid_filler_id, input.post_filler_id, input.tail_filler_id].into_iter().flatten());
            used_presets.extend(input.filler_rules.iter().filter_map(|r| r.preset));
            // Faza 33: a slot with rules by kind for "before the item" and
            // programmes of a kind no rule (nor a general set) covers.
            let typed: Vec<&lisek_tv::FillerRule> =
                input.filler_rules.iter().filter(|r| r.position == lisek_tv::FillerPosition::Pre && r.applies_to != lisek_tv::AppliesTo::All).collect();
            let general = input.pre_filler_id.is_some()
                || input.filler_rules.iter().any(|r| r.position == lisek_tv::FillerPosition::Pre && r.applies_to == lisek_tv::AppliesTo::All);
            if !typed.is_empty() && !general {
                let key = (input.source_kind.clone(), input.source_id);
                if !kinds_cache.contains_key(&key) {
                    kinds_cache.insert(key.clone(), studio::source_kinds(&pool, &input.source_kind, input.source_id).await?);
                }
                for kind in &kinds_cache[&key] {
                    if !typed.iter().any(|r| r.applies_to.matches(*kind)) {
                        let name = match kind {
                            lisek_tv::ContentKind::Movie => "movie",
                            lisek_tv::ContentKind::Episode => "episode",
                            lisek_tv::ContentKind::Concert => "concert",
                        };
                        out.push(issue(
                            "warning",
                            "kind_without_set",
                            "schedules",
                            Some(s.id),
                            &[("schedule", s.name.clone()), ("position", (position + 1).to_string()), ("kind", name.into())],
                        ));
                    }
                }
            }
            let key = (input.source_kind.clone(), input.source_id);
            let size = match sizes.get(&key) {
                Some(n) => *n,
                None => {
                    let n = studio::source_size(&pool, &input.source_kind, input.source_id).await?;
                    sizes.insert(key, n);
                    n
                }
            };
            if size == 0 {
                out.push(issue(
                    "error",
                    "empty_source",
                    "schedules",
                    Some(s.id),
                    &[("schedule", s.name.clone()), ("position", (position + 1).to_string()), ("label", slot.source_label.clone().unwrap_or_else(|| "?".into()))],
                ));
            }
        }
        let fixed: Vec<(Option<String>, i16)> = slots.iter().map(|slot| (slot.slot.start_time.clone().filter(|_| slot.slot.start_mode == "strict"), slot.slot.days_of_week)).collect();
        for (a, b) in overlapping(&fixed) {
            out.push(issue(
                "warning",
                "overlap",
                "schedules",
                Some(s.id),
                &[("schedule", s.name.clone()), ("a", (a + 1).to_string()), ("b", (b + 1).to_string()), ("time", fixed[a].0.clone().unwrap_or_default())],
            ));
        }
    }
    if total_slots == 0 {
        out.push(issue("error", "no_slots", "schedules", schedules.iter().find(|s| s.is_default).map(|s| s.id), &[]));
    } else {
        let days = uncovered_days(&coverage);
        if !days.is_empty() {
            let names: Vec<&str> = days.iter().map(|d| DAY_NAMES[*d]).collect();
            out.push(issue("warning", "days_without_schedule", "schedules", None, &[("days", names.join(", "))]));
        }
    }
    used_presets.sort();
    used_presets.dedup();
    if folders.is_empty() && used_presets.is_empty() {
        out.push(issue("info", "no_ads", "ads", None, &[]));
    }
    // Faza 33: sets that do not keep apart.
    let shapes: Vec<SetShape> = used_presets
        .iter()
        .filter_map(|id| presets.iter().find(|p| p.id == *id))
        .map(|p| SetShape {
            name: &p.name,
            content_kind: &p.look.content_kind,
            folders: p.folder_ids.iter().filter_map(|f| folders.iter().find(|d| d.id == *f).map(|d| (d.id, d.path.as_str()))).collect(),
            files: files_of(p).iter().map(|f| f.id).collect(),
        })
        .collect();
    for (code, a, b) in set_overlaps(&shapes) {
        out.push(issue("warning", code, "ads", None, &[("a", a.to_string()), ("b", b.to_string())]));
    }
    let mut checked = 0;
    for preset_id in &used_presets {
        let Some(preset) = presets.iter().find(|p| p.id == *preset_id) else {
            out.push(issue("error", "set_missing", "ads", None, &[]));
            continue;
        };
        let its = files_of(preset);
        if its.is_empty() {
            out.push(issue("warning", "empty_set", "ads", None, &[("name", preset.name.clone())]));
            continue;
        }
        let mut missing = 0;
        for f in its {
            if checked >= 400 {
                break;
            }
            checked += 1;
            if tokio::fs::metadata(&f.path).await.is_err() {
                missing += 1;
            }
        }
        if missing > 0 {
            out.push(issue("warning", "missing_files", "ads", None, &[("name", preset.name.clone()), ("count", missing.to_string())]));
        }
    }
    let (built_until, last_error) = studio::build_state(&pool, id).await?;
    if channel.enabled && total_slots > 0 {
        // Faza 42: planned, but nothing came out (empty sources, a schedule
        // that gives nothing): "the channel has nothing to plan", not "plan more".
        let ahead = studio::items_ahead(&pool, id).await?;
        let hours = built_until.map(|b| (b - Utc::now()).num_hours()).unwrap_or(0);
        if ahead == 0 && built_until.is_some() {
            out.push(issue("error", "nothing_planned", "schedules", None, &[]));
        } else if hours < 12 {
            out.push(issue("warning", "short_horizon", "advanced", None, &[("hours", hours.max(0).to_string())]));
        }
    }
    if let Some(message) = last_error {
        out.push(issue("warning", "build_error", "advanced", None, &[("message", message.chars().take(300).collect())]));
    }
    let order = |s: &str| match s {
        "error" => 0,
        "warning" => 1,
        _ => 2,
    };
    out.sort_by_key(|i| order(&i.severity));
    Ok(Json(out))
}

fn clean_template(value: Option<String>, max: usize) -> Result<Option<String>, TvError> {
    let value = value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if value.as_ref().is_some_and(|v| v.chars().count() > max || v.chars().any(char::is_control)) {
        return Err(TvError::invalid("invalid_template", format!("at most {max} characters")));
    }
    Ok(value)
}

#[utoipa::path(get,path="/api/admin/tv/channels/{id}/epg",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=EpgTemplates),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn epg(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<EpgTemplates>, TvError> {
    Ok(Json(studio::epg_templates(&pool(&state)?, id).await?.ok_or_else(not_found)?))
}

#[utoipa::path(put,path="/api/admin/tv/channels/{id}/epg",tag="admin",params(("id"=Uuid,Path)),request_body=EpgTemplates,responses((status=200,body=EpgTemplates),(status=400),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn set_epg(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(body): Json<EpgTemplates>) -> Result<Json<EpgTemplates>, TvError> {
    let t = EpgTemplates { title: clean_template(body.title, 200)?, description: clean_template(body.description, 500)? };
    if !studio::set_epg_templates(&pool(&state)?, id, &t).await? {
        return Err(not_found());
    }
    Ok(Json(t))
}

/// The next programmes with templates applied (the ones sent, not yet
/// saved), for the preview in the studio.
#[utoipa::path(post,path="/api/admin/tv/channels/{id}/epg/preview",tag="admin",params(("id"=Uuid,Path)),request_body=EpgTemplates,responses((status=200,body=Vec<db::Programme>),(status=400),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn epg_preview(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(body): Json<EpgTemplates>) -> Result<Json<Vec<db::Programme>>, TvError> {
    let t = EpgTemplates { title: clean_template(body.title, 200)?, description: clean_template(body.description, 500)? };
    let now = Utc::now();
    let mut programmes = db::guide(&pool(&state)?, id, now, now + Duration::hours(12)).await?;
    programmes.truncate(8);
    studio::apply_templates(&mut programmes, &t);
    Ok(Json(programmes))
}

#[utoipa::path(get,path="/api/admin/tv/channels/{id}/history",tag="admin",params(("id"=Uuid,Path)),responses((status=200,body=Vec<HistoryEntry>),(status=401),(status=403)),security(("lisek_auth"=[])))]
pub async fn history(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<Vec<HistoryEntry>>, TvError> {
    Ok(Json(studio::history(&pool(&state)?, id).await?))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct HistoryRequest {
    pub summary: String,
}

/// Records the configuration as it is now ("Zapisz" in the studio).
/// `204` when nothing changed since the last entry.
#[utoipa::path(post,path="/api/admin/tv/channels/{id}/history",tag="admin",params(("id"=Uuid,Path)),request_body=HistoryRequest,responses((status=201,body=HistoryEntry),(status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn record(admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(body): Json<HistoryRequest>) -> Result<axum::response::Response, TvError> {
    use axum::response::IntoResponse;
    let pool = pool(&state)?;
    if db::get_channel(&pool, id).await?.is_none() {
        return Err(not_found());
    }
    let user = &admin.0.user;
    Ok(match studio::record(&pool, id, Some(user.id), Some(&user.username), body.summary.trim()).await? {
        Some(entry) => (StatusCode::CREATED, Json(entry)).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

/// Puts an earlier version back (recorded first, so it can be undone).
#[utoipa::path(post,path="/api/admin/tv/channels/{id}/history/{entry}/restore",tag="admin",params(("id"=Uuid,Path),("entry"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn restore(admin: AdminUser, State(state): State<SharedState>, Path((id, entry)): Path<(Uuid, Uuid)>) -> Result<StatusCode, TvError> {
    let pool = pool(&state)?;
    let snap = studio::stored_snapshot(&pool, id, entry).await?.ok_or(TvError::new(StatusCode::NOT_FOUND, "history_not_found"))?;
    let user = &admin.0.user;
    studio::record(&pool, id, Some(user.id), Some(&user.username), "Przed przywróceniem wersji").await?;
    if !studio::restore(&pool, id, &snap).await? {
        return Err(not_found());
    }
    studio::record(&pool, id, Some(user.id), Some(&user.username), "Przywrócono wcześniejszą wersję").await?;
    state.tv_wakeup.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

/// Ends what plays now and plans on from this moment (the next entry of
/// the schedule starts). Players pick the change up at their next segment
/// request after the current one ends.
#[utoipa::path(post,path="/api/admin/tv/channels/{id}/skip",tag="admin",params(("id"=Uuid,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("lisek_auth"=[])))]
pub async fn skip(_admin: AdminUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, TvError> {
    let pool = pool(&state)?;
    let now = Utc::now();
    if !lisek_db::tv_studio::end_current(&pool, id, now).await? {
        return Err(TvError::new(StatusCode::NOT_FOUND, "nothing_playing"));
    }
    db::rebuild(&pool, id, db::RebuildMode::Refresh, now).await?.ok_or_else(not_found)?;
    state.tv_wakeup.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {

    #[test]
    fn sets_that_share_a_pool_are_found() {
        let f1 = Uuid::from_u128(1);
        let f2 = Uuid::from_u128(2);
        let shape = |name, kind, folders: Vec<(Uuid, &'static str)>, files: &[u128]| SetShape {
            name,
            content_kind: kind,
            folders,
            files: files.iter().map(|n| Uuid::from_u128(*n)).collect(),
        };
        // Apart: two folders, two pools.
        let apart = [shape("Film", "movie", vec![(f1, "/tv/identy/film")], &[10]), shape("Serial", "episode", vec![(f2, "/tv/identy/film2")], &[20])];
        assert!(set_overlaps(&apart).is_empty(), "film2 is not inside film");
        // The Faza 33 report: one pool for both.
        let pooled = [shape("Film", "movie", vec![], &[10, 20]), shape("Serial", "episode", vec![], &[10, 20])];
        assert_eq!(set_overlaps(&pooled), vec![("sets_share_files", "Film", "Serial")]);
        let shared = [shape("A", "movie", vec![(f1, "/x")], &[]), shape("B", "episode", vec![(f1, "/x")], &[])];
        assert_eq!(set_overlaps(&shared)[0].0, "sets_share_folder");
        let nested = [shape("A", "movie", vec![(f1, "/tv/identy")], &[]), shape("B", "episode", vec![(f2, "/tv/identy/seriale")], &[])];
        assert_eq!(set_overlaps(&nested)[0].0, "sets_nested_folder");
        let windows = [shape("A", "movie", vec![(f1, "D:\\tv\\identy")], &[]), shape("B", "episode", vec![(f2, "D:\\tv\\identy\\seriale")], &[])];
        assert_eq!(set_overlaps(&windows)[0].0, "sets_nested_folder");
        // Ads for everything may share files with an ident set for films.
        let general = [shape("Ads", "all", vec![], &[10]), shape("Film", "movie", vec![], &[10])];
        assert!(set_overlaps(&general).is_empty());
    }
    use super::*;

    #[test]
    fn days_without_a_schedule() {
        // Weekdays with entries, the weekend empty.
        assert_eq!(uncovered_days(&[(0b0011111, true, 3), (0b1100000, true, 0)]), vec![5, 6]);
        assert_eq!(uncovered_days(&[(0b1111111, true, 1)]), Vec::<usize>::new());
        assert_eq!(uncovered_days(&[(0b1111111, false, 5)]), (0..7).collect::<Vec<_>>(), "a disabled schedule covers nothing");
    }

    #[test]
    fn fixed_entries_at_the_same_minute_overlap() {
        let slots = vec![(Some("20:00".to_string()), 0b0011111), (Some("20:00".to_string()), 0b1100000), (Some("20:00".to_string()), 0b0000001), (None, 127)];
        assert_eq!(overlapping(&slots), vec![(0, 2)]);
    }
}
