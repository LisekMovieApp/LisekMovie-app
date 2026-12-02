//! The schedule engine: slots in, a timeline out.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use uuid::Uuid;

use crate::enumerator::{EnumState, Enumerator, enumerator_seed};
use crate::rng::{mix, mix2};
use crate::time::{day_allowed, next_boundary, next_fixed, next_midnight, next_occurrence, prev_occurrence};
use crate::types::*;

/// Safety valves: a schedule can never make one build run away.
const MAX_ITEMS: usize = 20_000;
const MAX_ITERATIONS: usize = 100_000;
/// A filler gap shorter than this is not worth an entry.
const MIN_TRIM_MS: i64 = 1_000;
/// No break in the first and the last minute of a programme.
const BREAK_EDGE_MS: i64 = 60_000;
/// Breaks inside a programme are at least this far apart.
const BREAK_SPACING_MS: i64 = 5 * 60_000;
const MAX_BREAKS: usize = 20;
/// How many latest picks of a preset are remembered.
const RECENT_PICKS: usize = 20;

struct Builder<'a> {
    input: &'a BuildInput<'a>,
    /// A schedule change: no new programme starts at or after this (the one
    /// playing is finished; see [`crate::build_channel`]).
    stop_at: Option<DateTime<Utc>>,
    st: EngineState,
    items: Vec<PlannedItem>,
    warnings: Vec<String>,
    slot_enums: HashMap<Uuid, Enumerator>,
    filler_enums: HashMap<Uuid, Enumerator>,
}

/// What a rolled-back entry bundle restores.
struct Checkpoint {
    items: usize,
    guide_group: i32,
    fillers: Vec<(Uuid, EnumState)>,
    ads: HashMap<Uuid, AdState>,
    post_count: Option<u64>,
    last_ident: Option<DateTime<Utc>>,
    rule_counts: HashMap<Uuid, u64>,
}

fn ms(duration_ms: i64) -> Duration {
    Duration::milliseconds(duration_ms)
}

impl<'a> Builder<'a> {
    fn tz(&self) -> Tz {
        self.input.tz
    }

    fn warn_once(&mut self, message: String) {
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    fn slot_enum(&mut self, slot: &SlotSpec) -> &mut Enumerator {
        let seed = self.input.channel_seed;
        let state = &self.st.slots;
        self.slot_enums.entry(slot.id).or_insert_with(|| {
            Enumerator::new(
                &slot.candidates,
                slot.play_order,
                enumerator_seed(seed, slot.id),
                state.get(&slot.id).cloned().unwrap_or_default(),
            )
        })
    }

    fn filler_enum(&mut self, preset: &FillerPreset) -> &mut Enumerator {
        let seed = self.input.channel_seed;
        let state = &self.st.fillers;
        self.filler_enums.entry(preset.id).or_insert_with(|| {
            let files: Vec<Candidate> = preset
                .files
                .iter()
                .map(|f| Candidate {
                    id: f.id,
                    duration_ms: f.duration_ms,
                    season: None,
                    episode: None,
                    year: None,
                    title: f.title.clone(),
                    subtitle: None,
                    chapters_ms: Vec::new(),
                    kind: ContentKind::Movie,
                })
                .collect();
            Enumerator::new(&files, PlayOrder::Shuffle, enumerator_seed(seed, preset.id), state.get(&preset.id).cloned().unwrap_or_default())
        })
    }

    fn checkpoint(&mut self, slot: &SlotSpec) -> Checkpoint {
        let mut fillers = Vec::new();
        let ident = self.input.extras.ident.map(|(id, _)| id);
        let rules = slot.rules.iter().chain(self.input.extras.ident_rules.iter()).filter_map(|r| r.preset);
        let mut ids: Vec<Uuid> = [slot.pre_filler, slot.mid_filler, slot.post_filler, ident].into_iter().flatten().chain(rules).collect();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            if let Some(e) = self.filler_enums.get(&id) {
                fillers.push((id, e.state().clone()));
            } else if let Some(state) = self.st.fillers.get(&id) {
                fillers.push((id, state.clone()));
            }
        }
        Checkpoint {
            items: self.items.len(),
            guide_group: self.st.guide_group,
            fillers,
            ads: self.st.ads.clone(),
            post_count: self.st.post_counts.get(&slot.id).copied(),
            last_ident: self.st.last_ident,
            rule_counts: self.st.rule_counts.clone(),
        }
    }

    fn rollback(&mut self, checkpoint: Checkpoint, slot: &SlotSpec) {
        self.items.truncate(checkpoint.items);
        self.st.guide_group = checkpoint.guide_group;
        self.st.ads = checkpoint.ads;
        self.st.last_ident = checkpoint.last_ident;
        self.st.rule_counts = checkpoint.rule_counts;
        match checkpoint.post_count {
            Some(count) => self.st.post_counts.insert(slot.id, count),
            None => self.st.post_counts.remove(&slot.id),
        };
        for (id, state) in checkpoint.fillers {
            self.filler_enums.remove(&id);
            self.st.fillers.insert(id, state);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        kind: ItemKind,
        slot: &SlotSpec,
        start: DateTime<Utc>,
        in_ms: i64,
        out_ms: i64,
        media: Option<Uuid>,
        filler: Option<Uuid>,
        title: String,
        subtitle: Option<String>,
        group: i32,
    ) -> DateTime<Utc> {
        let end = start + ms(out_ms - in_ms);
        self.items.push(PlannedItem {
            starts_at: start,
            ends_at: end,
            kind,
            media_item_id: media,
            filler_file_id: filler,
            in_ms,
            out_ms,
            title,
            subtitle,
            slot_id: slot.id,
            guide_group: group,
            in_guide: slot.in_guide,
            preset_id: None,
        });
        end
    }

    /// Faza 33: the preset for `position` around a programme of `kind` at
    /// `at`. Rules for the kind itself win; without any, the "all" rules;
    /// without those, the slot's plain field (`legacy`, an "all" rule
    /// itself). Of the chosen rules the first whose window and days hold
    /// decides: it plays at its every-N-th programme, with its chance.
    fn resolve(&mut self, rules: &[FillerRule], legacy: Option<Uuid>, position: FillerPosition, kind: ContentKind, at: DateTime<Utc>) -> Option<Uuid> {
        let at_position: Vec<&FillerRule> = rules.iter().filter(|r| r.position == position).collect();
        let own: Vec<&FillerRule> = at_position.iter().copied().filter(|r| r.applies_to != AppliesTo::All && r.applies_to.matches(kind)).collect();
        let chosen = if own.is_empty() { at_position.iter().copied().filter(|r| r.applies_to == AppliesTo::All).collect() } else { own };
        if chosen.is_empty() {
            return legacy;
        }
        let local = at.with_timezone(&self.tz()).naive_local();
        let rule = chosen.into_iter().find(|r| r.in_window(local))?;
        let count = self.st.rule_counts.entry(rule.id).or_insert(0);
        *count += 1;
        let count = *count;
        if !count.is_multiple_of(u64::from(rule.every.max(1))) {
            return None;
        }
        if rule.chance < 100 && mix2(enumerator_seed(self.input.channel_seed, rule.id), count) % 100 >= u64::from(rule.chance) {
            return None;
        }
        rule.preset
    }

    fn mark_preset(&mut self, from: usize, preset: Uuid) {
        for item in &mut self.items[from..] {
            item.preset_id = Some(preset);
        }
    }

    /// Whether a filler file may air at `at` (its campaign, if any).
    fn eligible(&self, file: &FillerFile, at: DateTime<Utc>) -> bool {
        file.campaign.as_ref().is_none_or(|c| c.active(at.with_timezone(&self.tz()).naive_local()))
    }

    /// The next file of a preset to air at `at`, no longer than `fits`
    /// when given. A shuffled preset walks its order (skipping files whose
    /// campaign is off then); a weighted one (and any `fits` pick) draws by
    /// weight, never one of the last `min_gap` picks while another fits.
    fn pick(&mut self, preset: &FillerPreset, at: DateTime<Utc>, fits: Option<i64>) -> Option<FillerFile> {
        if preset.pick == PickMode::Sequential && fits.is_none() {
            let len = preset.files.len() as u64;
            for _ in 0..len {
                let entry = self.st.ads.entry(preset.id).or_default();
                let file = &preset.files[(entry.counter % len) as usize];
                entry.counter += 1;
                if self.eligible(file, at) {
                    return Some(file.clone());
                }
            }
            return None;
        }
        if preset.pick == PickMode::Shuffle && fits.is_none() {
            for _ in 0..preset.files.len() {
                let next = self.filler_enum(preset).advance()?;
                let file = preset.files.iter().find(|f| f.id == next.id)?;
                if self.eligible(file, at) {
                    return Some(file.clone());
                }
            }
            return None;
        }
        let state = self.st.ads.get(&preset.id).cloned().unwrap_or_default();
        let mut pool: Vec<&FillerFile> =
            preset.files.iter().filter(|f| self.eligible(f, at) && fits.is_none_or(|room| f.duration_ms <= room)).collect();
        if pool.is_empty() {
            return None;
        }
        let gap = (preset.min_gap as usize).min(pool.len() - 1);
        let recent: Vec<Uuid> = state.recent.iter().rev().take(gap).copied().collect();
        let fresh: Vec<&FillerFile> = pool.iter().copied().filter(|f| !recent.contains(&f.id)).collect();
        if !fresh.is_empty() {
            pool = fresh;
        }
        pool.sort_by_key(|f| f.id);
        let total: u64 = pool.iter().map(|f| u64::from(f.weight.max(1))).sum();
        let mut roll = mix(mix2(enumerator_seed(self.input.channel_seed, preset.id), state.counter)) % total;
        let chosen = pool
            .iter()
            .find(|f| {
                let weight = u64::from(f.weight.max(1));
                if roll < weight {
                    true
                } else {
                    roll -= weight;
                    false
                }
            })
            .map(|f| (*f).clone())?;
        let entry = self.st.ads.entry(preset.id).or_default();
        entry.counter += 1;
        entry.recent.push(chosen.id);
        if entry.recent.len() > RECENT_PICKS {
            let cut = entry.recent.len() - RECENT_PICKS;
            entry.recent.drain(..cut);
        }
        Some(chosen)
    }

    /// Fills time with a filler preset, from `start`. With a `target`, up to
    /// that time (the last file is cut to end exactly there); without one,
    /// as the preset's mode says. Returns where the filler ends.
    fn fill(&mut self, preset_id: Uuid, kind: ItemKind, slot: &SlotSpec, start: DateTime<Utc>, target: Option<DateTime<Utc>>, group: i32) -> DateTime<Utc> {
        let input = self.input;
        let Some(preset) = input.fillers.get(&preset_id) else { return start };
        if preset.files.is_empty() {
            return start;
        }
        let first = self.items.len();
        let end = self.fill_inner(preset, kind, slot, start, target, group);
        self.mark_preset(first, preset_id);
        end
    }

    fn fill_inner(&mut self, preset: &FillerPreset, kind: ItemKind, slot: &SlotSpec, start: DateTime<Utc>, target: Option<DateTime<Utc>>, group: i32) -> DateTime<Utc> {
        let tz = self.tz();
        let span_ms = match (target, preset.mode) {
            (Some(end), _) => Some((end - start).num_milliseconds()),
            (None, FillerMode::Count) => None,
            (None, FillerMode::Duration) => Some(preset.duration_ms),
            (None, FillerMode::Pad) => Some((next_boundary(start, preset.pad_minutes, tz) - start).num_milliseconds()),
            (None, FillerMode::Block) => return self.block(preset, kind, slot, start, group),
        };
        let mut time = start;
        let Some(mut remaining) = span_ms else {
            for _ in 0..preset.count {
                let Some(file) = self.pick(preset, time, None) else { break };
                time = self.push(kind, slot, time, 0, file.duration_ms, None, Some(file.id), file.title, None, group);
            }
            return time;
        };
        let mut guard = 0;
        while remaining >= MIN_TRIM_MS && guard < 5_000 && self.items.len() < MAX_ITEMS {
            guard += 1;
            let Some(file) = self.pick(preset, time, None) else { break };
            let play = file.duration_ms.min(remaining);
            time = self.push(kind, slot, time, 0, play, None, Some(file.id), file.title, None, group);
            remaining -= play;
        }
        time
    }

    /// An ad break of about the preset's length: whole files, drawn by
    /// weight among those that still fit, until none does. Never longer
    /// than the target.
    fn block(&mut self, preset: &FillerPreset, kind: ItemKind, slot: &SlotSpec, start: DateTime<Utc>, group: i32) -> DateTime<Utc> {
        let mut time = start;
        let mut remaining = preset.duration_ms;
        let mut guard = 0;
        while remaining >= MIN_TRIM_MS && guard < 200 && self.items.len() < MAX_ITEMS {
            guard += 1;
            let Some(file) = self.pick(preset, time, Some(remaining)) else { break };
            time = self.push(kind, slot, time, 0, file.duration_ms, None, Some(file.id), file.title, None, group);
            remaining -= file.duration_ms;
        }
        time
    }

    /// Where a programme is interrupted by its slot's mid-roll (ms into it).
    fn break_points(&self, slot: &SlotSpec, candidate: &Candidate, mid: Option<Uuid>) -> Vec<i64> {
        let Some(mid) = mid else { return Vec::new() };
        if !self.input.fillers.get(&mid).is_some_and(|p| !p.files.is_empty()) {
            return Vec::new();
        }
        let length = candidate.duration_ms;
        let mut raw: Vec<i64> = match slot.mid_breaks {
            MidBreaks::None => Vec::new(),
            MidBreaks::Every(minutes) => {
                let step = i64::from(minutes.max(1)) * 60_000;
                (1..=MAX_BREAKS as i64 * 4).map(|k| k * step).take_while(|p| *p < length).collect()
            }
            MidBreaks::Chapters => candidate.chapters_ms.clone(),
        };
        raw.sort_unstable();
        let mut out = Vec::new();
        let mut last = 0;
        for point in raw {
            if point >= BREAK_EDGE_MS && point <= length - BREAK_EDGE_MS && point - last >= BREAK_SPACING_MS {
                out.push(point);
                last = point;
                if out.len() >= MAX_BREAKS {
                    break;
                }
            }
        }
        out
    }

    /// One programme: its pre filler, the item, its post filler.
    fn bundle(&mut self, slot: &SlotSpec, candidate: &Candidate, start: DateTime<Utc>) -> DateTime<Utc> {
        let group = self.st.guide_group;
        let mut time = start;
        let kind = candidate.kind;
        let extras = self.input.extras;
        // The station ident, when it is due (Faza 33: by programme kind).
        let every_ms = extras.ident.map_or(3_600_000, |(_, every)| every);
        let has_ident = extras.ident.is_some() || !extras.ident_rules.is_empty();
        if has_ident && self.st.last_ident.is_none_or(|last| (time - last).num_milliseconds() >= every_ms)
            && let Some(ident) = self.resolve(&extras.ident_rules, extras.ident.map(|(id, _)| id), FillerPosition::Ident, kind, time)
        {
            let after = self.fill(ident, ItemKind::Ident, slot, time, None, group);
            if after > time {
                self.st.last_ident = Some(time);
            }
            time = after;
        }
        if let Some(pre) = self.resolve(&slot.rules, slot.pre_filler, FillerPosition::Pre, kind, time) {
            time = self.fill(pre, ItemKind::Pre, slot, time, None, group);
        }
        let mid = self.resolve(&slot.rules, slot.mid_filler, FillerPosition::Mid, kind, time);
        let title = slot.title_override.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| candidate.title.clone());
        // "Coming up: <title>", right before the programme.
        let next_up = self.input.extras.next_up_ms;
        if next_up >= MIN_TRIM_MS && slot.in_guide {
            time = self.push(ItemKind::Next, slot, time, 0, next_up, None, None, title.clone(), candidate.subtitle.clone(), group);
        }
        // The programme, cut by its breaks (all parts share the guide group).
        let mut from = 0;
        for point in self.break_points(slot, candidate, mid) {
            time = self.push(ItemKind::Content, slot, time, from, point, Some(candidate.id), None, title.clone(), candidate.subtitle.clone(), group);
            if let Some(mid) = mid {
                time = self.fill(mid, ItemKind::Mid, slot, time, None, group);
            }
            from = point;
        }
        time = self.push(ItemKind::Content, slot, time, from, candidate.duration_ms, Some(candidate.id), None, title, candidate.subtitle.clone(), group);
        if let Some(post) = self.resolve(&slot.rules, slot.post_filler, FillerPosition::Post, kind, time) {
            let count = self.st.post_counts.entry(slot.id).or_insert(0);
            *count += 1;
            if (*count).is_multiple_of(u64::from(slot.post_every.max(1))) {
                time = self.fill(post, ItemKind::Post, slot, time, None, group);
            }
        }
        self.st.guide_group += 1;
        time
    }

    /// The start of the next slot when it has a fixed time (what a flood
    /// plays up to). A slot followed by a dynamic slot has none.
    fn deadline(&self, idx: usize, start: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let slots = self.input.slots;
        let next = (idx + 1) % slots.len();
        if next == idx || slots[next].candidates.is_empty() {
            return None;
        }
        let fixed = slots[next].start_time?;
        Some(next_occurrence(start + Duration::milliseconds(1), fixed, slots[next].days_of_week, self.tz()))
    }

    fn stopped(&self, time: DateTime<Utc>) -> bool {
        self.stop_at.is_some_and(|stop| time >= stop)
    }

    fn advance_cursor(&mut self) {
        let n = self.input.slots.len();
        self.st.cursor = (self.st.cursor + 1) % n;
        self.st.entered = false;
    }

    /// Plays one slot starting at `time`. Returns the time it ended at and
    /// whether the horizon cut it short (a flood to be resumed).
    fn run_slot(&mut self, idx: usize, start: DateTime<Utc>) -> (DateTime<Utc>, bool) {
        let input = self.input;
        let slot = &input.slots[idx];
        let until = input.until;
        let deadline = self.deadline(idx, start);
        let mut time = start;
        match slot.mode {
            SlotMode::One | SlotMode::Multiple => {
                let times = if slot.mode == SlotMode::One { 1 } else { slot.count.max(1) };
                for _ in 0..times {
                    if self.stopped(time) {
                        break;
                    }
                    let Some(candidate) = self.slot_enum(slot).peek(0).cloned() else { break };
                    time = self.bundle(slot, &candidate, time);
                    self.slot_enum(slot).advance();
                    if self.items.len() >= MAX_ITEMS {
                        break;
                    }
                }
                if let Some(tail) = self.tail_of(slot, time) {
                    let group = self.st.guide_group;
                    time = self.fill(tail, ItemKind::Tail, slot, time, None, group);
                    self.st.guide_group += 1;
                }
                (time, false)
            }
            SlotMode::Duration => {
                let mut end = start + Duration::minutes(i64::from(slot.duration_minutes.max(1)));
                if let Some(d) = deadline {
                    end = end.min(d);
                }
                if let Some(stop) = self.stop_at {
                    end = end.min(stop.max(start));
                }
                while time < end && self.items.len() < MAX_ITEMS {
                    let Some(candidate) = self.slot_enum(slot).peek(0).cloned() else { break };
                    let checkpoint = self.checkpoint(slot);
                    let bundle_end = self.bundle(slot, &candidate, time);
                    if bundle_end > end && slot.tail_mode != TailMode::Overrun {
                        self.rollback(checkpoint, slot);
                        break;
                    }
                    self.slot_enum(slot).advance();
                    time = bundle_end;
                }
                (self.finish_gap(slot, time, end), false)
            }
            SlotMode::Flood => {
                let stop = deadline.unwrap_or(until);
                let mut unfit = false;
                while time < stop && time < until && self.items.len() < MAX_ITEMS {
                    let Some(candidate) = self.slot_enum(slot).peek(0).cloned() else { break };
                    let checkpoint = self.checkpoint(slot);
                    let bundle_end = self.bundle(slot, &candidate, time);
                    if deadline.is_some_and(|d| bundle_end > d) && slot.tail_mode != TailMode::Overrun {
                        self.rollback(checkpoint, slot);
                        unfit = true;
                        break;
                    }
                    self.slot_enum(slot).advance();
                    time = bundle_end;
                }
                match deadline {
                    Some(d) if unfit || time >= d => (self.finish_gap(slot, time, d), false),
                    // The horizon ended the loop before the next fixed slot.
                    _ => (time, time >= until || deadline.is_none()),
                }
            }
        }
    }

    /// The tail filler of a slot (Faza 33: rules by the kind of the slot's
    /// programmes, taken from its first candidate).
    fn tail_of(&mut self, slot: &SlotSpec, at: DateTime<Utc>) -> Option<Uuid> {
        let kind = slot.candidates.first().map_or(ContentKind::Movie, |c| c.kind);
        self.resolve(&slot.rules, slot.tail_filler, FillerPosition::Tail, kind, at)
    }

    /// The rest of a slot's time that no item filled: a tail filler, or a
    /// gap. Returns the slot's end (not earlier than `time`).
    fn finish_gap(&mut self, slot: &SlotSpec, time: DateTime<Utc>, end: DateTime<Utc>) -> DateTime<Utc> {
        if time >= end {
            return time;
        }
        if slot.tail_mode == TailMode::Filler
            && let Some(tail) = self.tail_of(slot, time)
        {
            let group = self.st.guide_group;
            let filled = self.fill(tail, ItemKind::Tail, slot, time, Some(end), group);
            if filled > time {
                self.st.guide_group += 1;
            }
        }
        end
    }
}

/// Plans the timeline from `input.state` up to `input.until`.
pub fn build(input: &BuildInput) -> BuildOutput {
    build_part(input, None, true)
}

/// [`build`] for one stretch of a channel's timeline. `stop_at`: the
/// stretch ends at a schedule change there. `retain`: forget enumerator
/// state of slots not in `input.slots` (off when other schedules of the
/// channel own them).
pub(crate) fn build_part(input: &BuildInput, stop_at: Option<DateTime<Utc>>, retain: bool) -> BuildOutput {
    let mut b = Builder {
        input,
        stop_at,
        st: input.state.clone(),
        items: Vec::new(),
        warnings: Vec::new(),
        slot_enums: HashMap::new(),
        filler_enums: HashMap::new(),
    };
    let n = input.slots.len();
    let mut time = b.st.next_start.map_or(input.from, |t| t.max(input.from));
    if n == 0 {
        b.st.next_start = Some(time.max(input.until));
        b.warn_once("the schedule has no slots".into());
        return BuildOutput { items: b.items, state: b.st, warnings: b.warnings };
    }
    b.st.cursor %= n;
    let mut idle = 0usize;
    let mut iterations = 0usize;
    'plan: while time < input.until {
        iterations += 1;
        if iterations > MAX_ITERATIONS || b.items.len() >= MAX_ITEMS {
            b.warn_once("the timeline hit the size limit of one build".into());
            time = input.until;
            break;
        }
        let idx = b.st.cursor;
        let slot = &input.slots[idx];
        let before = (time, b.items.len());
        if slot.candidates.is_empty() {
            b.warn_once(format!("slot {} has nothing to play and was skipped", idx + 1));
            b.advance_cursor();
            idle += 1;
            if idle >= n {
                time = input.until;
                b.warn_once("no slot has anything to play".into());
            }
            continue;
        }
        let mut start = time;
        if !b.st.entered {
            if let Some(fixed) = slot.start_time {
                start = next_fixed(time, fixed, slot.days_of_week, b.tz(), slot.start_mode == StartMode::Flexible);
                if start >= input.until {
                    // Its time lies beyond the horizon: wait there, plan nothing.
                    break 'plan;
                }
            } else if !day_allowed(slot.days_of_week, time, b.tz()) {
                b.advance_cursor();
                idle += 1;
                if idle >= n {
                    time = next_midnight(time, b.tz());
                    idle = 0;
                }
                continue;
            }
        }
        b.st.entered = true;
        let (end, cut) = b.run_slot(idx, start);
        time = end.max(start);
        if cut {
            // The horizon stopped a flood: the next build resumes it.
            break;
        }
        b.advance_cursor();
        if (time, b.items.len()) == before {
            idle += 1;
            if idle >= n {
                b.warn_once("the schedule makes no progress and was stopped".into());
                time = input.until;
            }
        } else {
            idle = 0;
        }
    }
    // Write the enumerators back.
    for (id, e) in &b.slot_enums {
        b.st.slots.insert(*id, e.state().clone());
    }
    for (id, e) in &b.filler_enums {
        b.st.fillers.insert(*id, e.state().clone());
    }
    if retain {
        let keep: Vec<Uuid> = input.slots.iter().map(|s| s.id).collect();
        b.st.slots.retain(|id, _| keep.contains(id));
    }
    // When the next slot starts beyond the horizon, `time` is where the wait
    // began and the next build computes that start again.
    b.st.next_start = Some(time);
    BuildOutput { items: b.items, state: b.st, warnings: b.warnings }
}

/// Where a schedule resumes when a timeline is rebuilt from `at` (the end
/// of what is playing now): the slot that was running at that time. Returns
/// the cursor and whether the slot counts as already started.
///
/// A flood slot is still running until the next fixed slot starts. A
/// duration slot is while its time lasts. The length of a one/multiple slot
/// is unknown here, so it counts as finished and the schedule goes on with
/// the slot after it.
pub fn restart_state(slots: &[SlotSpec], tz: Tz, at: DateTime<Utc>) -> (usize, bool) {
    let latest = slots
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.candidates.is_empty())
        .filter_map(|(i, s)| Some((i, prev_occurrence(at, s.start_time?, s.days_of_week, tz)?)))
        .max_by_key(|(_, occurrence)| *occurrence);
    let Some((idx, occurrence)) = latest else { return (0, false) };
    let slot = &slots[idx];
    match slot.mode {
        SlotMode::Flood => (idx, true),
        SlotMode::Duration if at < occurrence + Duration::minutes(i64::from(slot.duration_minutes)) => (idx, true),
        _ => ((idx + 1) % slots.len(), false),
    }
}
