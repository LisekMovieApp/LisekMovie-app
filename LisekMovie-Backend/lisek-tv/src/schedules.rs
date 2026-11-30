//! Faza 27: several schedules (ramówki) per channel.
//!
//! A channel has schedules; each one is an ordered list of slots plus the
//! days it runs on (weekdays and, optionally, a date range). On every local
//! day exactly one schedule is in force:
//!
//! 1. Only enabled schedules that are not the default are candidates; one
//!    matches a day when the weekday is in its mask and the date is in its
//!    range (when it has one).
//! 2. A schedule with a date range beats a weekly one (holidays, a special
//!    weekend), then the higher priority wins, then the lower position (the
//!    order in the list).
//! 3. When nothing matches, the default schedule plays, so a channel never
//!    has a day without a plan.
//!
//! Days are local days of the channel's zone, midnight to midnight, with
//! the clock changes of that zone.
//!
//! At midnight, when the schedule changes: the programme that is playing is
//! finished (it may run past midnight), no new programme of the old
//! schedule starts at or after midnight, and the new schedule begins at the
//! end of that programme. A slot of the new schedule with a fixed start
//! time that has already passed then is handled like any late slot
//! (`strict`: its next occurrence, `flexible`: up to 30 minutes late). When
//! the old schedule had nothing planned up to midnight, the gap ends at
//! midnight and the new schedule starts there.
//!
//! The new schedule starts at the slot its fixed start times point to
//! ([`restart_state`] at the switch time). A schedule with no fixed times
//! continues from where it stopped the last time it was in force.

use std::collections::HashMap;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::engine::{build_part, restart_state};
use crate::time::next_midnight;
use crate::types::*;

/// One schedule of a channel with its slots (already resolved).
#[derive(Debug, Clone)]
pub struct ScheduleSpec {
    pub id: Uuid,
    pub is_default: bool,
    pub enabled: bool,
    /// Monday = bit 0 ... Sunday = bit 6. Ignored for the default.
    pub days_of_week: u8,
    pub priority: i32,
    pub position: i32,
    /// Inclusive local dates; both or neither.
    pub date_from: Option<NaiveDate>,
    pub date_to: Option<NaiveDate>,
    pub slots: Vec<SlotSpec>,
}

impl ScheduleSpec {
    fn dated(&self) -> bool {
        self.date_from.is_some() && self.date_to.is_some()
    }

    /// Whether this (non-default, enabled) schedule matches a local date.
    pub fn matches(&self, date: NaiveDate) -> bool {
        if self.is_default || !self.enabled {
            return false;
        }
        if self.days_of_week & (1 << date.weekday().num_days_from_monday()) == 0 {
            return false;
        }
        match (self.date_from, self.date_to) {
            (Some(from), Some(to)) => from <= date && date <= to,
            _ => true,
        }
    }
}

/// Index of the schedule in force on a local date (see the module docs).
pub fn active_schedule(schedules: &[ScheduleSpec], date: NaiveDate) -> Option<usize> {
    schedules
        .iter()
        .enumerate()
        .filter(|(_, s)| s.matches(date))
        .min_by_key(|(_, s)| (!s.dated(), -i64::from(s.priority), s.position))
        .map(|(i, _)| i)
        .or_else(|| schedules.iter().position(|s| s.is_default))
}

/// Which schedule is in force on each of `days` local dates from `from`.
pub fn day_plan(schedules: &[ScheduleSpec], from: NaiveDate, days: u32) -> Vec<(NaiveDate, Option<Uuid>)> {
    (0..days)
        .filter_map(|offset| from.checked_add_days(chrono::Days::new(u64::from(offset))))
        .map(|date| (date, active_schedule(schedules, date).map(|i| schedules[i].id)))
        .collect()
}

/// A problem with the set of schedules, for the admin panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScheduleIssue {
    /// Weekdays (Monday-first mask) no weekly schedule covers: the default
    /// plays then. Only reported when the channel has some weekly schedule.
    UncoveredDays { days_of_week: u8 },
    /// Two schedules of the same kind and priority share days: the one
    /// higher in the list wins.
    Overlap { first: Uuid, second: Uuid, days_of_week: u8 },
    /// A schedule (not the default) has no slots: its days stay empty.
    Empty { schedule: Uuid },
}

fn ranges_meet(a: &ScheduleSpec, b: &ScheduleSpec) -> bool {
    match (a.date_from, a.date_to, b.date_from, b.date_to) {
        (Some(af), Some(at), Some(bf), Some(bt)) => af <= bt && bf <= at,
        _ => true,
    }
}

/// Warnings about the schedules of a channel.
pub fn schedule_issues(schedules: &[ScheduleSpec]) -> Vec<ScheduleIssue> {
    let mut out = Vec::new();
    let active: Vec<&ScheduleSpec> = schedules.iter().filter(|s| s.enabled && !s.is_default).collect();
    let weekly: Vec<&&ScheduleSpec> = active.iter().filter(|s| !s.dated()).collect();
    if !weekly.is_empty() {
        let covered = weekly.iter().fold(0u8, |mask, s| mask | s.days_of_week);
        let missing = !covered & 127;
        if missing != 0 {
            out.push(ScheduleIssue::UncoveredDays { days_of_week: missing });
        }
    }
    for (i, a) in active.iter().enumerate() {
        for b in &active[i + 1..] {
            let shared = a.days_of_week & b.days_of_week;
            if shared != 0 && a.priority == b.priority && a.dated() == b.dated() && ranges_meet(a, b) {
                let (first, second) = if (a.position, a.id) <= (b.position, b.id) { (a.id, b.id) } else { (b.id, a.id) };
                out.push(ScheduleIssue::Overlap { first, second, days_of_week: shared });
            }
        }
    }
    for s in schedules.iter().filter(|s| s.enabled && !s.is_default && s.slots.is_empty()) {
        out.push(ScheduleIssue::Empty { schedule: s.id });
    }
    out
}

pub struct ChannelBuildInput<'a> {
    pub channel_seed: i64,
    pub tz: Tz,
    pub extras: &'a Extras,
    pub schedules: &'a [ScheduleSpec],
    pub fillers: &'a HashMap<Uuid, FillerPreset>,
    pub state: EngineState,
    pub from: DateTime<Utc>,
    pub until: DateTime<Utc>,
}

fn has_fixed(schedule: &ScheduleSpec) -> bool {
    schedule.slots.iter().any(|s| s.start_time.is_some())
}

/// Makes `schedule` the running one in `state`, at `at`.
fn switch_to(state: &mut EngineState, schedule: &ScheduleSpec, tz: Tz, at: DateTime<Utc>) {
    if state.schedule == Some(schedule.id) {
        return;
    }
    if let Some(previous) = state.schedule {
        // The programme that ran over midnight is done: never resume it.
        state.cursors.insert(previous, ScheduleCursor { cursor: state.cursor, entered: false });
    } else if state.next_start.is_some() {
        // A state from before schedules: its cursor belongs to the only
        // schedule there was (the default, after the migration).
        if schedule.is_default {
            state.schedule = Some(schedule.id);
            return;
        }
    }
    let saved = state.cursors.remove(&schedule.id).unwrap_or_default();
    let (cursor, entered) = if has_fixed(schedule) { restart_state(&schedule.slots, tz, at) } else { (saved.cursor, saved.entered) };
    state.cursor = cursor;
    state.entered = entered;
    state.schedule = Some(schedule.id);
}

/// Where a channel resumes when its timeline is rebuilt from `at`: the
/// schedule in force then and the slot running in it.
pub fn restart_channel(schedules: &[ScheduleSpec], tz: Tz, at: DateTime<Utc>, state: &mut EngineState) {
    let date = at.with_timezone(&tz).date_naive();
    let Some(idx) = active_schedule(schedules, date) else {
        state.schedule = None;
        state.cursor = 0;
        state.entered = false;
        return;
    };
    let schedule = &schedules[idx];
    if let Some(previous) = state.schedule.filter(|p| *p != schedule.id) {
        state.cursors.insert(previous, ScheduleCursor { cursor: state.cursor, entered: false });
    }
    let (cursor, entered) = restart_state(&schedule.slots, tz, at);
    state.cursor = cursor;
    state.entered = entered;
    state.schedule = Some(schedule.id);
    state.cursors.remove(&schedule.id);
}

/// Plans a channel with several schedules from `input.state` up to
/// `input.until`: day by day, each stretch of days with the same schedule
/// built by [`crate::build`]'s engine.
pub fn build_channel(input: &ChannelBuildInput) -> BuildOutput {
    let tz = input.tz;
    let mut state = input.state.clone();
    let mut items = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut time = state.next_start.map_or(input.from, |t| t.max(input.from));
    let mut guard = 0;
    while time < input.until && guard < 400 {
        guard += 1;
        let date = time.with_timezone(&tz).date_naive();
        let current = active_schedule(input.schedules, date);
        // The stretch: up to the first midnight with another schedule.
        let mut end = next_midnight(time, tz);
        while end < input.until && active_schedule(input.schedules, end.with_timezone(&tz).date_naive()) == current {
            end = next_midnight(end, tz);
        }
        let stretch_until = end.min(input.until);
        let Some(idx) = current else {
            let message = "the channel has no schedule".to_string();
            if !warnings.contains(&message) {
                warnings.push(message);
            }
            time = stretch_until;
            continue;
        };
        let schedule = &input.schedules[idx];
        switch_to(&mut state, schedule, tz, time);
        state.next_start = Some(time);
        let stop_at = (end < input.until).then_some(end);
        let part = build_part(
            &BuildInput {
                channel_seed: input.channel_seed,
                tz,
                extras: input.extras,
                slots: &schedule.slots,
                fillers: input.fillers,
                state,
                from: time,
                until: stretch_until,
            },
            stop_at,
            false,
        );
        items.extend(part.items);
        for w in part.warnings {
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        }
        state = part.state;
        let reached = state.next_start.unwrap_or(stretch_until);
        if stop_at.is_none() {
            // The horizon: the next build continues from here.
            time = reached;
            break;
        }
        // Nothing planned up to midnight: the gap ends there.
        time = reached.max(end);
    }
    let keep: Vec<Uuid> = input.schedules.iter().flat_map(|s| s.slots.iter().map(|slot| slot.id)).collect();
    state.slots.retain(|id, _| keep.contains(id));
    let schedules: Vec<Uuid> = input.schedules.iter().map(|s| s.id).collect();
    state.cursors.retain(|id, _| schedules.contains(id));
    state.next_start = Some(time);
    BuildOutput { items, state, warnings }
}
