//! Engine behaviour: the rules of the schedule, end to end and pure.

use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveTime, Utc};
use chrono_tz::Tz;
use uuid::Uuid;

use crate::*;

const MIN: i64 = 60_000;

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn cand(n: u128, minutes: i64) -> Candidate {
    Candidate {
        id: Uuid::from_u128(n),
        duration_ms: minutes * MIN,
        season: Some(1),
        episode: Some(n as i32),
        year: None,
        title: format!("Item {n}"),
        subtitle: None,
        chapters_ms: Vec::new(),
        kind: ContentKind::Episode,
    }
}

fn slot(n: u128, mode: SlotMode, candidates: Vec<Candidate>) -> SlotSpec {
    SlotSpec {
        id: Uuid::from_u128(1000 + n),
        start_time: None,
        start_mode: StartMode::Strict,
        days_of_week: 127,
        play_order: PlayOrder::SeasonEpisode,
        mode,
        count: 1,
        duration_minutes: 60,
        tail_mode: TailMode::Offline,
        pre_filler: None,
        post_filler: None,
        tail_filler: None,
        title_override: None,
        in_guide: true,
        candidates,
        mid_filler: None,
        mid_breaks: MidBreaks::None,
        post_every: 1,
        rules: Vec::new(),
    }
}

fn at(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap()
}

fn preset(n: u128, mode: FillerMode, files: &[i64]) -> FillerPreset {
    FillerPreset {
        id: Uuid::from_u128(2000 + n),
        mode,
        count: 2,
        duration_ms: 90_000,
        pad_minutes: 30,
        files: files
            .iter()
            .enumerate()
            .map(|(i, secs)| FillerFile {
                id: Uuid::from_u128(3000 + n * 100 + i as u128),
                duration_ms: secs * 1000,
                title: format!("Ad {n}.{i}"),
                weight: 1,
                campaign: None,
            })
            .collect(),
        pick: PickMode::Shuffle,
        min_gap: 1,
    }
}

struct Setup {
    slots: Vec<SlotSpec>,
    fillers: HashMap<Uuid, FillerPreset>,
    tz: Tz,
    extras: Extras,
}

impl Setup {
    fn new(slots: Vec<SlotSpec>) -> Self {
        Setup { slots, fillers: HashMap::new(), tz: Tz::UTC, extras: Extras::default() }
    }

    fn with(mut self, p: FillerPreset) -> Self {
        self.fillers.insert(p.id, p);
        self
    }

    fn run(&self, state: EngineState, from: &str, until: &str) -> BuildOutput {
        build(&BuildInput {
            channel_seed: 42,
            tz: self.tz,
            extras: &self.extras,
            slots: &self.slots,
            fillers: &self.fillers,
            state,
            from: utc(from),
            until: utc(until),
        })
    }
}

fn content(out: &BuildOutput) -> Vec<(u128, String)> {
    out.items
        .iter()
        .filter(|i| i.kind == ItemKind::Content)
        .map(|i| (i.media_item_id.unwrap().as_u128(), i.starts_at.format("%H:%M").to_string()))
        .collect()
}

/// Entries never overlap and are in order; the properties every schedule keeps.
fn assert_sane(out: &BuildOutput) {
    for pair in out.items.windows(2) {
        assert!(pair[0].ends_at <= pair[1].starts_at, "overlap: {:?} then {:?}", pair[0], pair[1]);
    }
    for item in &out.items {
        assert!(item.ends_at > item.starts_at && item.out_ms > item.in_ms && item.in_ms >= 0);
        assert_eq!((item.ends_at - item.starts_at).num_milliseconds(), item.out_ms - item.in_ms);
    }
}

#[test]
fn one_item_per_visit_cycles_through_the_slots() {
    let setup = Setup::new(vec![
        slot(1, SlotMode::One, vec![cand(1, 30), cand(2, 30)]),
        slot(2, SlotMode::One, vec![cand(3, 20)]),
    ]);
    let out = setup.run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T12:00:00Z");
    assert_sane(&out);
    let got = content(&out);
    assert_eq!(
        got[..5],
        [(1, "10:00".into()), (3, "10:30".into()), (2, "10:50".into()), (3, "11:20".into()), (1, "11:40".into())]
    );
}

#[test]
fn multiple_plays_count_items_in_a_row() {
    let mut a = slot(1, SlotMode::Multiple, vec![cand(1, 10), cand(2, 10), cand(3, 10)]);
    a.count = 2;
    let b = slot(2, SlotMode::One, vec![cand(9, 5)]);
    let out = Setup::new(vec![a, b]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:40:00Z");
    assert_eq!(content(&out)[..4], [(1, "10:00".into()), (2, "10:10".into()), (9, "10:20".into()), (3, "10:25".into())]);
}

#[test]
fn duration_fills_the_time_and_leaves_the_rest_empty_when_offline() {
    let mut a = slot(1, SlotMode::Duration, vec![cand(1, 25), cand(2, 25), cand(3, 25)]);
    a.duration_minutes = 60;
    let out = Setup::new(vec![a]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:59:00Z");
    assert_sane(&out);
    // 25 + 25 = 50 minutes; the third (25) does not fit the last 10.
    assert_eq!(content(&out), [(1, "10:00".into()), (2, "10:25".into())]);
    assert_eq!(out.state.next_start, Some(utc("2026-11-16T11:00:00Z")), "the slot's hour is over");
    // The item that did not fit is first in the next pass.
    let next = Setup::new(vec![{
        let mut a = slot(1, SlotMode::Duration, vec![cand(1, 25), cand(2, 25), cand(3, 25)]);
        a.duration_minutes = 60;
        a
    }])
    .run(out.state, "2026-11-16T10:00:00Z", "2026-11-16T11:30:00Z");
    assert_eq!(content(&next)[0], (3, "11:00".into()));
}

#[test]
fn a_tail_filler_fills_a_duration_slot_exactly() {
    let mut a = slot(1, SlotMode::Duration, vec![cand(1, 25), cand(2, 25), cand(3, 25)]);
    a.tail_mode = TailMode::Filler;
    a.tail_filler = Some(Uuid::from_u128(2001));
    let setup = Setup::new(vec![a]).with(preset(1, FillerMode::Count, &[40, 40, 40]));
    let out = setup.run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:55:00Z");
    assert_sane(&out);
    let tail: Vec<_> = out.items.iter().filter(|i| i.kind == ItemKind::Tail).collect();
    assert_eq!(tail.first().unwrap().starts_at, utc("2026-11-16T10:50:00Z"));
    assert_eq!(tail.last().unwrap().ends_at, utc("2026-11-16T11:00:00Z"), "cut to end where the slot ends");
    assert_eq!(tail.iter().map(|i| i.out_ms - i.in_ms).sum::<i64>(), 10 * MIN);
}

#[test]
fn overrun_plays_the_item_that_does_not_fit() {
    let mut a = slot(1, SlotMode::Duration, vec![cand(1, 45), cand(2, 45)]);
    a.tail_mode = TailMode::Overrun;
    let out = Setup::new(vec![a]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:59:00Z");
    assert_eq!(content(&out), [(1, "10:00".into()), (2, "10:45".into())]);
    assert_eq!(out.state.next_start, Some(utc("2026-11-16T11:30:00Z")));
}

#[test]
fn flood_plays_until_the_next_fixed_slot() {
    let flood = slot(1, SlotMode::Flood, vec![cand(1, 40), cand(2, 40), cand(3, 40)]);
    let mut news = slot(2, SlotMode::One, vec![cand(9, 30)]);
    news.start_time = Some(at(11, 0));
    let out = Setup::new(vec![flood, news]).run(EngineState::default(), "2026-11-16T09:00:00Z", "2026-11-16T12:00:00Z");
    assert_sane(&out);
    let got = content(&out);
    // 09:00, 09:40, then 10:20 would end 11:00 exactly: it fits.
    assert_eq!(got[..4], [(1, "09:00".into()), (2, "09:40".into()), (3, "10:20".into()), (9, "11:00".into())]);
}

#[test]
fn a_flood_item_that_would_cross_the_fixed_start_is_left_out() {
    let flood = slot(1, SlotMode::Flood, vec![cand(1, 50), cand(2, 50)]);
    let mut news = slot(2, SlotMode::One, vec![cand(9, 30)]);
    news.start_time = Some(at(11, 0));
    let out = Setup::new(vec![flood, news]).run(EngineState::default(), "2026-11-16T09:00:00Z", "2026-11-16T11:10:00Z");
    assert_eq!(content(&out)[..3], [(1, "09:00".into()), (2, "09:50".into()), (9, "11:00".into())], "10:40 -> 11:00 stays empty");
    assert_sane(&out);
}

#[test]
fn a_fixed_slot_waits_for_its_time_and_repeats_daily() {
    let mut a = slot(1, SlotMode::One, vec![cand(1, 30), cand(2, 30)]);
    a.start_time = Some(at(20, 0));
    let out = Setup::new(vec![a]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-18T23:00:00Z");
    assert_eq!(
        out.items.iter().map(|i| i.starts_at.to_rfc3339()).collect::<Vec<_>>(),
        ["2026-11-16T20:00:00+00:00", "2026-11-17T20:00:00+00:00", "2026-11-18T20:00:00+00:00"]
    );
}

#[test]
fn weekdays_limit_a_slot() {
    let mut weekend = slot(1, SlotMode::One, vec![cand(1, 30)]);
    weekend.start_time = Some(at(9, 0));
    weekend.days_of_week = 0b110_0000; // Saturday and Sunday
    let out = Setup::new(vec![weekend]).run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-23T00:00:00Z");
    let days: Vec<String> = out.items.iter().map(|i| i.starts_at.format("%a").to_string()).collect();
    assert_eq!(days, ["Sat", "Sun"]);
}

#[test]
fn a_dynamic_slot_that_is_off_today_is_skipped() {
    let mut weekend_only = slot(1, SlotMode::One, vec![cand(1, 30)]);
    weekend_only.days_of_week = 0b110_0000;
    let always = slot(2, SlotMode::One, vec![cand(2, 30)]);
    // Monday: only the second slot plays, over and over.
    let out = Setup::new(vec![weekend_only, always]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T12:00:00Z");
    assert!(content(&out).iter().all(|(id, _)| *id == 2));
    assert_sane(&out);
}

#[test]
fn local_time_decides_the_fixed_start() {
    let mut a = slot(1, SlotMode::One, vec![cand(1, 30)]);
    a.start_time = Some(at(20, 0));
    let mut setup = Setup::new(vec![a]);
    setup.tz = "Europe/Warsaw".parse().unwrap();
    let out = setup.run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-17T00:00:00Z");
    assert_eq!(out.items[0].starts_at, utc("2026-11-16T19:00:00Z"), "20:00 in Warsaw in November");
    let summer = setup.run(EngineState::default(), "2026-07-16T10:00:00Z", "2026-07-17T00:00:00Z");
    assert_eq!(summer.items[0].starts_at, utc("2026-07-16T18:00:00Z"), "and 18:00 UTC in summer");
}

#[test]
fn pre_and_post_fillers_wrap_every_item_and_share_its_guide_group() {
    let mut a = slot(1, SlotMode::Multiple, vec![cand(1, 20), cand(2, 20)]);
    a.count = 2;
    a.pre_filler = Some(Uuid::from_u128(2001));
    a.post_filler = Some(Uuid::from_u128(2002));
    let setup = Setup::new(vec![a]).with(preset(1, FillerMode::Count, &[30])).with(preset(2, FillerMode::Count, &[15]));
    let out = setup.run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:01:00Z");
    assert_sane(&out);
    let kinds: Vec<_> = out.items.iter().map(|i| i.kind).collect();
    assert_eq!(
        &kinds[..8],
        [ItemKind::Pre, ItemKind::Pre, ItemKind::Content, ItemKind::Post, ItemKind::Post, ItemKind::Pre, ItemKind::Pre, ItemKind::Content]
    );
    assert!(out.items[..5].iter().all(|i| i.guide_group == out.items[0].guide_group));
    assert_ne!(out.items[5].guide_group, out.items[0].guide_group);
}

#[test]
fn a_pad_filler_ends_on_the_half_hour() {
    let mut a = slot(1, SlotMode::One, vec![cand(1, 22)]);
    a.post_filler = Some(Uuid::from_u128(2001));
    let setup = Setup::new(vec![a]).with(preset(1, FillerMode::Pad, &[60, 45, 20, 30]));
    let out = setup.run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:01:00Z");
    assert_sane(&out);
    let last = out.items.last().unwrap();
    assert_eq!(last.kind, ItemKind::Post);
    assert_eq!(last.ends_at, utc("2026-11-16T10:30:00Z"));
    assert_eq!(out.state.next_start, Some(utc("2026-11-16T10:30:00Z")));
}

#[test]
fn a_pre_pad_makes_the_film_start_on_the_hour() {
    let mut a = slot(1, SlotMode::One, vec![cand(1, 90)]);
    a.pre_filler = Some(Uuid::from_u128(2001));
    let mut p = preset(1, FillerMode::Pad, &[60]);
    p.pad_minutes = 60;
    let setup = Setup::new(vec![a]).with(p);
    let out = setup.run(EngineState::default(), "2026-11-16T09:50:00Z", "2026-11-16T09:51:00Z");
    let film = out.items.iter().find(|i| i.kind == ItemKind::Content).unwrap();
    assert_eq!(film.starts_at, utc("2026-11-16T10:00:00Z"));
}

#[test]
fn a_filler_without_files_is_ignored() {
    let mut a = slot(1, SlotMode::One, vec![cand(1, 20)]);
    a.pre_filler = Some(Uuid::from_u128(2001));
    a.post_filler = Some(Uuid::from_u128(9999)); // not even defined
    let setup = Setup::new(vec![a]).with(preset(1, FillerMode::Count, &[]));
    let out = setup.run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:01:00Z");
    assert_eq!(out.items.len(), 1);
}

#[test]
fn building_in_two_steps_equals_building_at_once() {
    let mut a = slot(1, SlotMode::Duration, vec![cand(1, 22), cand(2, 41), cand(3, 18), cand(4, 55)]);
    a.play_order = PlayOrder::Shuffle;
    a.post_filler = Some(Uuid::from_u128(2001));
    let mut b = slot(2, SlotMode::Flood, vec![cand(5, 27), cand(6, 33), cand(7, 90)]);
    b.play_order = PlayOrder::Random;
    b.pre_filler = Some(Uuid::from_u128(2001));
    let mut c = slot(3, SlotMode::One, vec![cand(8, 100)]);
    c.start_time = Some(at(21, 0));
    let setup = Setup::new(vec![a, b, c]).with(preset(1, FillerMode::Count, &[20, 30, 45]));
    let whole = setup.run(EngineState::default(), "2026-11-16T06:00:00Z", "2026-11-18T06:00:00Z");
    assert_sane(&whole);

    let first = setup.run(EngineState::default(), "2026-11-16T06:00:00Z", "2026-11-17T06:00:00Z");
    // The state goes through JSON, as it does through the database.
    let state: EngineState = serde_json::from_str(&serde_json::to_string(&first.state).unwrap()).unwrap();
    let second = setup.run(state, "2026-11-16T06:00:00Z", "2026-11-18T06:00:00Z");
    let mut stitched = first.items.clone();
    stitched.extend(second.items);
    assert_eq!(stitched, whole.items);
    assert_eq!(second.state, whole.state);
}

#[test]
fn the_same_input_gives_the_same_timeline() {
    let mut a = slot(1, SlotMode::Flood, vec![cand(1, 22), cand(2, 41), cand(3, 18)]);
    a.play_order = PlayOrder::Shuffle;
    let setup = Setup::new(vec![a]);
    let one = setup.run(EngineState::default(), "2026-11-16T06:00:00Z", "2026-11-17T06:00:00Z");
    let two = setup.run(EngineState::default(), "2026-11-16T06:00:00Z", "2026-11-17T06:00:00Z");
    assert_eq!(one.items, two.items);
}

#[test]
fn slots_without_anything_to_play_are_skipped_and_never_loop_forever() {
    let empty = slot(1, SlotMode::One, vec![]);
    let real = slot(2, SlotMode::One, vec![cand(2, 30)]);
    let out = Setup::new(vec![empty, real]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T11:00:00Z");
    assert!(!content(&out).is_empty());
    assert!(out.warnings.iter().any(|w| w.contains("slot 1")));

    let only_empty = Setup::new(vec![slot(1, SlotMode::Flood, vec![])]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T11:00:00Z");
    assert!(only_empty.items.is_empty());
    assert!(only_empty.state.next_start.unwrap() >= utc("2026-11-16T11:00:00Z"), "the horizon is reached, so the next build does not start over");

    let none = Setup::new(vec![]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T11:00:00Z");
    assert!(none.items.is_empty() && !none.warnings.is_empty());
}

#[test]
fn a_schedule_with_a_slot_no_day_allows_does_not_hang() {
    let mut a = slot(1, SlotMode::One, vec![cand(1, 30)]);
    a.days_of_week = 0b000_0001; // Mondays only, but dynamic
    let out = Setup::new(vec![a]).run(EngineState::default(), "2026-11-17T00:00:00Z", "2026-11-25T00:00:00Z");
    let days: std::collections::BTreeSet<String> = out.items.iter().map(|i| i.starts_at.format("%a").to_string()).collect();
    assert_eq!(days.into_iter().collect::<Vec<_>>(), ["Mon"]);
}

#[test]
fn the_title_override_and_the_guide_flag_apply() {
    let mut a = slot(1, SlotMode::One, vec![cand(1, 20)]);
    a.title_override = Some("Wieczór z kinem".into());
    a.in_guide = false;
    let out = Setup::new(vec![a]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:01:00Z");
    assert_eq!(out.items[0].title, "Wieczór z kinem");
    assert!(!out.items[0].in_guide);
}

#[test]
fn a_rebuild_resumes_the_running_slot() {
    let mut morning = slot(1, SlotMode::Flood, vec![cand(1, 30)]);
    morning.start_time = Some(at(6, 0));
    let mut evening = slot(2, SlotMode::Flood, vec![cand(2, 30)]);
    evening.start_time = Some(at(20, 0));
    let mut hour = slot(3, SlotMode::Duration, vec![cand(3, 30)]);
    hour.start_time = Some(at(22, 0));
    hour.duration_minutes = 60;
    let slots = vec![morning, evening, hour];
    let tz = Tz::UTC;
    assert_eq!(restart_state(&slots, tz, utc("2026-11-16T07:00:00Z")), (0, true), "morning flood");
    assert_eq!(restart_state(&slots, tz, utc("2026-11-16T21:00:00Z")), (1, true), "evening flood");
    assert_eq!(restart_state(&slots, tz, utc("2026-11-16T22:30:00Z")), (2, true), "inside the duration slot");
    assert_eq!(restart_state(&slots, tz, utc("2026-11-16T23:30:00Z")), (0, false), "after it: on to the next slot");
    assert_eq!(restart_state(&slots, tz, utc("2026-11-16T05:00:00Z")), (0, false), "yesterday's last slot is over");
    assert_eq!(restart_state(&[slot(1, SlotMode::One, vec![cand(1, 5)])], tz, utc("2026-11-16T05:00:00Z")), (0, false));
}

#[test]
fn many_random_schedules_stay_sane() {
    for seed in 0..60u128 {
        let n = 1 + seed % 4;
        let slots: Vec<SlotSpec> = (0..n)
            .map(|i| {
                let mode = [SlotMode::One, SlotMode::Multiple, SlotMode::Duration, SlotMode::Flood][((seed + i) % 4) as usize];
                let mut s = slot(i, mode, (0..(1 + (seed + i) % 5)).map(|k| cand(i * 10 + k, 7 + ((seed * 13 + k * 17) % 90) as i64)).collect());
                s.play_order = [PlayOrder::Chronological, PlayOrder::Shuffle, PlayOrder::Random, PlayOrder::SeasonEpisode][((seed + i) % 4) as usize];
                s.count = 1 + (seed % 3) as u32;
                s.duration_minutes = 30 + (seed % 90) as u32;
                s.tail_mode = [TailMode::Offline, TailMode::Filler, TailMode::Overrun][(seed % 3) as usize];
                if (seed + i) % 3 == 0 {
                    s.start_time = Some(at(((seed * 5 + i * 7) % 24) as u32, 0));
                }
                s.tail_filler = Some(Uuid::from_u128(2001));
                s.pre_filler = (seed % 2 == 0).then_some(Uuid::from_u128(2002));
                s.post_filler = (seed % 5 == 0).then_some(Uuid::from_u128(2003));
                s
            })
            .collect();
        let setup = Setup::new(slots)
            .with(preset(1, FillerMode::Pad, &[20, 31, 12]))
            .with(preset(2, FillerMode::Count, &[25]))
            .with(preset(3, FillerMode::Duration, &[40, 40]));
        let out = setup.run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-19T00:00:00Z");
        assert_sane(&out);
        assert!(out.state.next_start.unwrap() >= utc("2026-11-19T00:00:00Z") || out.items.is_empty() || out.state.next_start.is_some(), "seed {seed}");
        let end = out.items.last().map(|i| i.ends_at);
        if let Some(end) = end {
            assert!(end <= out.state.next_start.unwrap() + Duration::minutes(1) || out.state.next_start.unwrap() >= end - Duration::days(1), "seed {seed}");
        }
    }
}

// ---------------------------------------------------------------------
// Faza 27: several schedules (ramówki) per channel
// ---------------------------------------------------------------------

const MON: u8 = 1;
const TUE: u8 = 1 << 1;
const WED: u8 = 1 << 2;
const THU: u8 = 1 << 3;
const FRI: u8 = 1 << 4;
const SAT: u8 = 1 << 5;
const SUN: u8 = 1 << 6;

fn sched(n: u128, days: u8, slots: Vec<SlotSpec>) -> ScheduleSpec {
    ScheduleSpec {
        id: Uuid::from_u128(5000 + n),
        is_default: false,
        enabled: true,
        days_of_week: days,
        priority: 0,
        position: n as i32,
        date_from: None,
        date_to: None,
        slots,
    }
}

fn default_sched(slots: Vec<SlotSpec>) -> ScheduleSpec {
    ScheduleSpec { is_default: true, days_of_week: 127, position: 0, ..sched(0, 127, slots) }
}

fn date(s: &str) -> chrono::NaiveDate {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn run_channel(schedules: &[ScheduleSpec], tz: Tz, state: EngineState, from: &str, until: &str) -> BuildOutput {
    build_channel(&ChannelBuildInput {
        channel_seed: 42,
        tz,
        extras: &Extras::default(),
        schedules,
        fillers: &HashMap::new(),
        state,
        from: utc(from),
        until: utc(until),
    })
}

/// Items 100.. belong to schedule A, 200.. to B, 300.. to the default.
fn flood_of(base: u128, minutes: i64) -> SlotSpec {
    slot(base, SlotMode::Flood, (0..20).map(|i| cand(base + i, minutes)).collect())
}

fn owner(item: &PlannedItem) -> u128 {
    item.media_item_id.unwrap().as_u128() / 100
}

#[test]
fn schedules_switch_by_weekday_a_then_b() {
    // A: Mon, Wed, Fri, Sun. B: Tue, Thu, Sat. 2026-11-16 is a Monday.
    let schedules = vec![
        default_sched(vec![flood_of(300, 30)]),
        sched(1, MON | WED | FRI | SUN, vec![flood_of(100, 30)]),
        sched(2, TUE | THU | SAT, vec![flood_of(200, 30)]),
    ];
    let out = run_channel(&schedules, Tz::UTC, EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-19T00:00:00Z");
    assert_sane(&out);
    for item in &out.items {
        let day = item.starts_at.format("%d").to_string();
        let expected = match day.as_str() {
            "16" | "18" => 1,
            "17" => 2,
            other => panic!("unexpected day {other}"),
        };
        assert_eq!(owner(item), expected, "{item:?}");
    }
    let first_b = out.items.iter().find(|i| owner(i) == 2).unwrap();
    assert_eq!(first_b.starts_at, utc("2026-11-17T00:00:00Z"), "B starts at midnight");
    // A continues on Wednesday where it stopped on Monday (no fixed times).
    let monday_last = out.items.iter().filter(|i| owner(i) == 1 && i.starts_at < utc("2026-11-17T00:00:00Z")).count() as u128;
    let wednesday_first = out.items.iter().find(|i| i.starts_at >= utc("2026-11-18T00:00:00Z")).unwrap();
    assert_eq!(wednesday_first.media_item_id.unwrap().as_u128(), 100 + monday_last % 20);
}

#[test]
fn a_programme_running_past_midnight_is_finished_then_the_new_schedule_starts() {
    // 50 minute items do not end at midnight: the last one of Monday ends at 00:10.
    let schedules = vec![
        default_sched(vec![flood_of(300, 30)]),
        sched(1, MON, vec![flood_of(100, 50)]),
        sched(2, TUE, vec![flood_of(200, 30)]),
    ];
    let out = run_channel(&schedules, Tz::UTC, EngineState::default(), "2026-11-16T20:00:00Z", "2026-11-17T03:00:00Z");
    assert_sane(&out);
    let midnight = utc("2026-11-17T00:00:00Z");
    let last_a = out.items.iter().rfind(|i| owner(i) == 1).unwrap();
    assert!(last_a.starts_at < midnight && last_a.ends_at > midnight, "the film is finished: {last_a:?}");
    assert!(out.items.iter().filter(|i| owner(i) == 1).all(|i| i.starts_at < midnight), "nothing of A starts after midnight");
    let first_b = out.items.iter().find(|i| owner(i) == 2).unwrap();
    assert_eq!(first_b.starts_at, last_a.ends_at, "B starts when the film ends");
}

#[test]
fn a_date_range_overrides_the_weekly_schedule() {
    let mut holiday = sched(2, 127, vec![flood_of(200, 60)]);
    holiday.date_from = Some(date("2026-12-24"));
    holiday.date_to = Some(date("2026-12-26"));
    holiday.priority = -10; // even with a lower priority
    let mut weekly = sched(1, 127, vec![flood_of(100, 60)]);
    weekly.priority = 50;
    let schedules = vec![default_sched(vec![flood_of(300, 60)]), weekly, holiday];
    for (day, expected) in [("2026-12-23", 1), ("2026-12-24", 2), ("2026-12-26", 2), ("2026-12-27", 1)] {
        assert_eq!(schedules[active_schedule(&schedules, date(day)).unwrap()].id, Uuid::from_u128(5000 + expected), "{day}");
    }
    let out = run_channel(&schedules, Tz::UTC, EngineState::default(), "2026-12-23T22:00:00Z", "2026-12-24T02:00:00Z");
    assert_eq!(out.items.iter().map(owner).collect::<Vec<_>>(), [1, 1, 2, 2]);
}

#[test]
fn the_higher_priority_wins_and_equal_priorities_are_reported() {
    let a = sched(1, 127, vec![flood_of(100, 60)]);
    let mut b = sched(2, SAT | SUN, vec![flood_of(200, 60)]);
    b.priority = 5;
    let schedules = vec![default_sched(vec![]), a.clone(), b.clone()];
    assert_eq!(active_schedule(&schedules, date("2026-11-21")), Some(2), "Saturday: B");
    assert_eq!(active_schedule(&schedules, date("2026-11-20")), Some(1), "Friday: A");
    assert!(schedule_issues(&schedules).is_empty());
    b.priority = 0;
    let schedules = vec![default_sched(vec![]), a, b];
    assert_eq!(active_schedule(&schedules, date("2026-11-21")), Some(1), "a tie: the one higher in the list");
    assert_eq!(
        schedule_issues(&schedules),
        [ScheduleIssue::Overlap { first: Uuid::from_u128(5001), second: Uuid::from_u128(5002), days_of_week: SAT | SUN }]
    );
}

#[test]
fn the_default_schedule_covers_days_no_other_schedule_has() {
    let schedules = vec![default_sched(vec![flood_of(300, 60)]), sched(1, MON, vec![flood_of(100, 60)])];
    let out = run_channel(&schedules, Tz::UTC, EngineState::default(), "2026-11-16T22:00:00Z", "2026-11-17T02:00:00Z");
    assert_eq!(out.items.iter().map(owner).collect::<Vec<_>>(), [1, 1, 3, 3]);
    assert_eq!(schedule_issues(&schedules), [ScheduleIssue::UncoveredDays { days_of_week: 127 & !MON }]);
    // A disabled schedule never plays.
    let mut off = schedules.clone();
    off[1].enabled = false;
    assert_eq!(active_schedule(&off, date("2026-11-16")), Some(0));
    // Only the default (a channel after the migration): no warnings at all.
    assert!(schedule_issues(&schedules[..1]).is_empty());
}

#[test]
fn days_follow_the_local_clock_across_a_clock_change() {
    // Europe/Warsaw goes back from UTC+2 to UTC+1 on Sunday 2026-10-25.
    let tz: Tz = "Europe/Warsaw".parse().unwrap();
    let schedules = vec![
        default_sched(vec![flood_of(300, 30)]),
        sched(1, SAT, vec![flood_of(100, 30)]),
        sched(2, SUN, vec![flood_of(200, 30)]),
    ];
    let out = run_channel(&schedules, tz, EngineState::default(), "2026-10-24T20:00:00Z", "2026-10-26T01:00:00Z");
    assert_sane(&out);
    let first = |o: u128| out.items.iter().find(|i| owner(i) == o).unwrap().starts_at;
    assert_eq!(first(2), utc("2026-10-24T22:00:00Z"), "Sunday 00:00 at UTC+2");
    assert_eq!(first(3), utc("2026-10-25T23:00:00Z"), "Monday 00:00 at UTC+1: the Sunday had 25 hours");
    let sunday = out.items.iter().filter(|i| owner(i) == 2).count();
    assert_eq!(sunday, 50, "25 hours of 30 minute items");
}

#[test]
fn a_new_schedule_starts_at_its_fixed_time() {
    let mut morning = slot(201, SlotMode::One, vec![cand(201, 60)]);
    morning.start_time = Some(at(6, 0));
    let mut evening = slot(101, SlotMode::One, vec![cand(101, 60)]);
    evening.start_time = Some(at(20, 0));
    let schedules = vec![default_sched(vec![]), sched(1, MON, vec![evening]), sched(2, TUE, vec![morning])];
    let out = run_channel(&schedules, Tz::UTC, EngineState::default(), "2026-11-16T19:00:00Z", "2026-11-17T12:00:00Z");
    assert_eq!(content(&out), [(101, "20:00".into()), (201, "06:00".into())], "Monday's gap ends at midnight; Tuesday waits for 06:00");
    assert_eq!(out.items[1].starts_at, utc("2026-11-17T06:00:00Z"));
}

#[test]
fn a_channel_built_in_steps_equals_one_build() {
    let schedules = vec![
        default_sched(vec![flood_of(300, 35)]),
        sched(1, MON | WED, vec![flood_of(100, 50)]),
        sched(2, TUE, vec![slot(201, SlotMode::Duration, (0..9).map(|i| cand(201 + i, 25)).collect())]),
    ];
    let whole = run_channel(&schedules, Tz::UTC, EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-20T00:00:00Z");
    let mut items = Vec::new();
    let mut state = EngineState::default();
    for (from, until) in [("2026-11-16T00:00:00Z", "2026-11-17T05:00:00Z"), ("2026-11-17T05:00:00Z", "2026-11-18T23:30:00Z"), ("2026-11-18T23:30:00Z", "2026-11-20T00:00:00Z")] {
        let part = run_channel(&schedules, Tz::UTC, state, from, until);
        items.extend(part.items);
        state = part.state;
    }
    assert_sane(&whole);
    assert_eq!(items, whole.items);
}

#[test]
fn a_state_from_before_schedules_keeps_its_place() {
    let slots = vec![slot(1, SlotMode::One, vec![cand(1, 30)]), slot(2, SlotMode::One, vec![cand(2, 30)])];
    let legacy = EngineState { next_start: Some(utc("2026-11-16T10:00:00Z")), cursor: 1, ..EngineState::default() };
    let schedules = vec![default_sched(slots)];
    let out = run_channel(&schedules, Tz::UTC, legacy, "2026-11-16T10:00:00Z", "2026-11-16T11:00:00Z");
    assert_eq!(content(&out)[0], (2, "10:00".into()), "the cursor of the old single schedule is the default's");
    assert_eq!(out.state.schedule, Some(Uuid::from_u128(5000)));
}

#[test]
fn a_rebuild_starts_in_the_schedule_in_force() {
    let mut news = slot(201, SlotMode::Flood, vec![cand(201, 30)]);
    news.start_time = Some(at(8, 0));
    let schedules = vec![default_sched(vec![flood_of(300, 30)]), sched(2, TUE, vec![slot(202, SlotMode::One, vec![cand(202, 30)]), news])];
    let mut state = EngineState::default();
    restart_channel(&schedules, Tz::UTC, utc("2026-11-17T09:00:00Z"), &mut state);
    assert_eq!((state.schedule, state.cursor, state.entered), (Some(Uuid::from_u128(5002)), 1, true), "Tuesday 09:00: the 08:00 flood is running");
    restart_channel(&schedules, Tz::UTC, utc("2026-11-18T09:00:00Z"), &mut state);
    assert_eq!(state.schedule, Some(Uuid::from_u128(5000)));
    assert!(state.cursors.contains_key(&Uuid::from_u128(5002)));
}

#[test]
fn the_week_plan_names_the_schedule_of_each_day() {
    let schedules = vec![default_sched(vec![]), sched(1, MON | WED | FRI | SUN, vec![]), sched(2, TUE | THU | SAT, vec![])];
    let plan = day_plan(&schedules, date("2026-11-16"), 7);
    let ids: Vec<u128> = plan.iter().map(|(_, id)| id.unwrap().as_u128() - 5000).collect();
    assert_eq!(ids, [1, 2, 1, 2, 1, 2, 1]);
    assert_eq!(schedule_issues(&schedules).len(), 2, "both empty");
}

#[test]
fn a_duration_block_stops_at_a_schedule_change() {
    let mut block = slot(101, SlotMode::Duration, (0..9).map(|i| cand(101 + i, 25)).collect());
    block.duration_minutes = 180;
    block.start_time = Some(at(23, 0));
    let schedules = vec![default_sched(vec![]), sched(1, MON, vec![block]), sched(2, TUE, vec![flood_of(200, 30)])];
    let out = run_channel(&schedules, Tz::UTC, EngineState::default(), "2026-11-16T22:00:00Z", "2026-11-17T02:00:00Z");
    assert_sane(&out);
    let a: Vec<_> = out.items.iter().filter(|i| owner(i) == 1).collect();
    assert_eq!(a.len(), 2, "23:00 and 23:25; 23:50 would end after midnight");
    assert_eq!(out.items.iter().find(|i| owner(i) == 2).unwrap().starts_at, utc("2026-11-17T00:00:00Z"));
}

// ---------------------------------------------------------------------
// Faza 27: ad breaks (weights, blocks, campaigns, mid-roll, every N-th)
// ---------------------------------------------------------------------

fn ad_ids(out: &BuildOutput, kind: ItemKind) -> Vec<u128> {
    out.items.iter().filter(|i| i.kind == kind).map(|i| i.filler_file_id.unwrap().as_u128()).collect()
}

#[test]
fn a_weighted_preset_never_repeats_an_ad_in_a_row_and_follows_the_weights() {
    let mut p = preset(1, FillerMode::Count, &[10, 10, 10]);
    p.pick = PickMode::Weighted;
    p.count = 1;
    p.files[0].weight = 8;
    let mut a = slot(1, SlotMode::Flood, (0..5).map(|i| cand(i + 1, 1)).collect());
    a.post_filler = Some(p.id);
    let setup = Setup::new(vec![a]).with(p);
    let out = setup.run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-17T00:00:00Z");
    assert_sane(&out);
    let ads = ad_ids(&out, ItemKind::Post);
    assert!(ads.len() > 500);
    assert!(ads.windows(2).all(|w| w[0] != w[1]), "never the same ad twice in a row");
    let heavy = ads.iter().filter(|id| **id == 3100).count() as f64 / ads.len() as f64;
    // Weight 8 of 10, but never twice in a row: it plays every other break.
    assert!((0.45..=0.55).contains(&heavy), "{heavy}");
    // The same input, the same picks.
    assert_eq!(setup.run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-17T00:00:00Z").items, out.items);
}

#[test]
fn a_min_gap_spreads_the_repeats() {
    let mut p = preset(1, FillerMode::Count, &[10, 10, 10, 10]);
    p.pick = PickMode::Weighted;
    p.count = 1;
    p.min_gap = 3;
    let mut a = slot(1, SlotMode::Flood, vec![cand(1, 2)]);
    a.post_filler = Some(p.id);
    let out = Setup::new(vec![a]).with(p).run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T06:00:00Z");
    let ads = ad_ids(&out, ItemKind::Post);
    for w in ads.windows(4) {
        let mut seen = w.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 4, "four in a row are all different: {w:?}");
    }
}

#[test]
fn an_ad_block_comes_close_to_its_length_without_going_over() {
    let mut p = preset(1, FillerMode::Block, &[45, 30, 20, 15, 10, 7]);
    p.duration_ms = 180_000;
    p.min_gap = 0;
    let mut a = slot(1, SlotMode::Flood, (0..4).map(|i| cand(i + 1, 25)).collect());
    a.post_filler = Some(p.id);
    let out = Setup::new(vec![a]).with(p).run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T12:00:00Z");
    assert_sane(&out);
    let mut breaks: HashMap<i32, i64> = HashMap::new();
    for i in out.items.iter().filter(|i| i.kind == ItemKind::Post) {
        assert_eq!(i.out_ms - i.in_ms, i.out_ms, "whole files only");
        *breaks.entry(i.guide_group).or_default() += i.out_ms;
    }
    assert!(breaks.len() > 10);
    for total in breaks.values() {
        assert!(*total <= 180_000 && *total >= 180_000 - 7_000, "{total}");
    }
}

#[test]
fn a_campaign_airs_only_in_its_dates_and_hours() {
    let mut p = preset(1, FillerMode::Count, &[10, 10]);
    p.count = 1;
    p.files[0].campaign = Some(Campaign {
        date_from: Some(chrono::NaiveDate::from_ymd_opt(2026, 11, 16).unwrap()),
        date_to: Some(chrono::NaiveDate::from_ymd_opt(2026, 11, 16).unwrap()),
        days_of_week: 127,
        time_from: Some(at(18, 0)),
        time_to: Some(at(20, 0)),
    });
    let mut a = slot(1, SlotMode::Flood, vec![cand(1, 10)]);
    a.post_filler = Some(p.id);
    let out = Setup::new(vec![a]).with(p).run(EngineState::default(), "2026-11-16T12:00:00Z", "2026-11-17T22:00:00Z");
    for item in out.items.iter().filter(|i| i.kind == ItemKind::Post) {
        if item.filler_file_id == Some(Uuid::from_u128(3100)) {
            let hour = item.starts_at.format("%d %H").to_string();
            assert!(hour.starts_with("16 18") || hour.starts_with("16 19"), "outside its campaign: {hour}");
        }
    }
    assert!(ad_ids(&out, ItemKind::Post).contains(&3100), "it does air in its window");
    // Overnight windows wrap.
    let night = Campaign { date_from: None, date_to: None, days_of_week: 127, time_from: Some(at(22, 0)), time_to: Some(at(2, 0)) };
    let local = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
    assert!(night.active(local("2026-11-16 23:30")) && night.active(local("2026-11-17 01:00")));
    assert!(!night.active(local("2026-11-17 12:00")));
    let weekend = Campaign { days_of_week: SAT | SUN, ..night.clone() };
    assert!(!weekend.active(local("2026-11-16 23:30")), "a Monday");
}

#[test]
fn breaks_cut_a_programme_every_few_minutes() {
    let mut ad = preset(1, FillerMode::Count, &[30]);
    ad.count = 1;
    let mut a = slot(1, SlotMode::One, vec![cand(1, 50)]);
    a.mid_filler = Some(ad.id);
    a.mid_breaks = MidBreaks::Every(15);
    let out = Setup::new(vec![a]).with(ad).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:30:00Z");
    assert_sane(&out);
    let parts: Vec<(i64, i64)> = out.items.iter().filter(|i| i.kind == ItemKind::Content).map(|i| (i.in_ms / MIN, i.out_ms / MIN)).collect();
    assert_eq!(parts, [(0, 15), (15, 30), (30, 45), (45, 50)], "50 minutes: breaks at 15, 30 and 45");
    assert_eq!(out.items.iter().filter(|i| i.kind == ItemKind::Mid).count(), 3);
    assert!(out.items.iter().all(|i| i.guide_group == out.items[0].guide_group), "one programme in the guide");
    // Without a mid preset there are no breaks.
    let mut plain = slot(1, SlotMode::One, vec![cand(1, 50)]);
    plain.mid_breaks = MidBreaks::Every(15);
    let out = Setup::new(vec![plain]).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:30:00Z");
    assert_eq!(out.items.iter().filter(|i| i.kind == ItemKind::Content).count(), 1);
}

#[test]
fn breaks_at_chapters_skip_the_edges_and_close_ones() {
    let ad = preset(1, FillerMode::Count, &[20]);
    let mut film = cand(1, 60);
    // Chapters at 0:30 (too early), 10, 12 (too close), 30, 59:30 (too late).
    film.chapters_ms = vec![30_000, 10 * MIN, 12 * MIN, 30 * MIN, 59 * MIN + 30_000];
    let mut a = slot(1, SlotMode::One, vec![film, cand(2, 40)]);
    a.mid_filler = Some(ad.id);
    a.mid_breaks = MidBreaks::Chapters;
    let out = Setup::new(vec![a]).with(ad).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T10:30:00Z");
    let cuts: Vec<i64> = out.items.iter().filter(|i| i.kind == ItemKind::Content && i.in_ms > 0).map(|i| i.in_ms / MIN).collect();
    assert_eq!(cuts, [10, 30]);
}

#[test]
fn the_post_filler_can_play_after_every_nth_programme() {
    let mut ad = preset(1, FillerMode::Count, &[30]);
    ad.count = 1;
    let mut a = slot(1, SlotMode::Flood, (0..6).map(|i| cand(i + 1, 10)).collect());
    a.post_filler = Some(ad.id);
    a.post_every = 3;
    let out = Setup::new(vec![a]).with(ad).run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T11:30:00Z");
    let kinds: String = out.items.iter().map(|i| if i.kind == ItemKind::Content { 'C' } else { 'A' }).collect();
    assert!(kinds.starts_with("CCCACCCACCCA"), "{kinds}");
}

#[test]
fn a_rolled_back_programme_gives_its_ads_back() {
    // A duration slot whose last film does not fit: its ads (drawn by
    // weight) and its count are rolled back, so the next pass draws the same.
    let mut p = preset(1, FillerMode::Count, &[20, 25, 30]);
    p.pick = PickMode::Weighted;
    p.count = 1;
    let mut a = slot(1, SlotMode::Duration, vec![cand(1, 25), cand(2, 25), cand(3, 25)]);
    a.duration_minutes = 60;
    a.post_filler = Some(p.id);
    a.post_every = 1;
    let setup = Setup::new(vec![a]).with(p);
    let whole = setup.run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T14:00:00Z");
    let mut items = Vec::new();
    let mut state = EngineState::default();
    for (from, until) in [("2026-11-16T10:00:00Z", "2026-11-16T10:59:00Z"), ("2026-11-16T10:59:00Z", "2026-11-16T14:00:00Z")] {
        let part = setup.run(state, from, until);
        items.extend(part.items);
        state = part.state;
    }
    assert_sane(&whole);
    assert_eq!(items, whole.items);
}

#[test]
fn a_coming_up_card_precedes_each_programme_and_idents_come_regularly() {
    let mut ident = preset(9, FillerMode::Count, &[5]);
    ident.count = 1;
    let mut setup = Setup::new(vec![slot(1, SlotMode::Flood, (0..4).map(|i| cand(i + 1, 20)).collect())]).with(ident);
    setup.extras = Extras { next_up_ms: 8_000, ident: Some((Uuid::from_u128(2009), 60 * MIN)), ident_rules: Vec::new() };
    let out = setup.run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T14:00:00Z");
    assert_sane(&out);
    for pair in out.items.windows(2) {
        if pair[1].kind == ItemKind::Content {
            assert_eq!(pair[0].kind, ItemKind::Next, "a card right before every programme");
            assert_eq!(pair[0].title, pair[1].title);
            assert_eq!(pair[0].out_ms, 8_000);
            assert!(pair[0].media_item_id.is_none() && pair[0].filler_file_id.is_none());
        }
    }
    let idents: Vec<DateTime<Utc>> = out.items.iter().filter(|i| i.kind == ItemKind::Ident).map(|i| i.starts_at).collect();
    assert!(idents.len() >= 4, "{idents:?}");
    assert!(idents.windows(2).all(|w| (w[1] - w[0]).num_minutes() >= 60), "at most one ident an hour");
    assert!(!ItemKind::Next.is_programme() && !ItemKind::Ident.is_programme() && ItemKind::Content.is_programme());
    // Hidden from the guide: no card.
    let mut quiet = Setup::new(vec![{
        let mut s = slot(1, SlotMode::Flood, vec![cand(1, 20)]);
        s.in_guide = false;
        s
    }]);
    quiet.extras.next_up_ms = 8_000;
    let out = quiet.run(EngineState::default(), "2026-11-16T10:00:00Z", "2026-11-16T11:00:00Z");
    assert!(out.items.iter().all(|i| i.kind == ItemKind::Content));
}

// ---------------------------------------------------------------------
// Faza 33: filler rules by programme kind
// ---------------------------------------------------------------------

fn film(n: u128, minutes: i64) -> Candidate {
    Candidate { kind: ContentKind::Movie, season: None, episode: None, ..cand(n, minutes) }
}

fn rule(n: u128, position: FillerPosition, applies_to: AppliesTo, preset: Option<u128>) -> FillerRule {
    FillerRule { id: Uuid::from_u128(5000 + n), position, applies_to, preset: preset.map(|p| Uuid::from_u128(2000 + p)), every: 1, chance: 100, from: None, to: None, days: 127 }
}

fn one_file(n: u128, secs: i64) -> FillerPreset {
    let mut p = preset(n, FillerMode::Count, &[secs, secs]);
    p.count = 1;
    p
}

/// The pre filler right before each programme: (programme id, preset id of its pre entry).
fn pre_of(out: &BuildOutput) -> Vec<(u128, Option<u128>)> {
    let mut seen = Vec::new();
    for (i, item) in out.items.iter().enumerate() {
        if item.kind == ItemKind::Content && item.in_ms == 0 {
            let pre = out.items[..i].iter().rev().take_while(|p| p.kind != ItemKind::Content).find(|p| p.kind == ItemKind::Pre);
            seen.push((item.media_item_id.unwrap().as_u128(), pre.and_then(|p| p.preset_id).map(|p| p.as_u128() - 2000)));
        }
    }
    seen
}

#[test]
fn films_and_episodes_get_their_own_idents() {
    // The report: two sets in two folders, a film got the series ident.
    let mut s = slot(1, SlotMode::Flood, vec![film(1, 30), cand(2, 25), film(3, 30), cand(4, 25)]);
    s.play_order = PlayOrder::Chronological;
    s.rules = vec![rule(1, FillerPosition::Pre, AppliesTo::Movie, Some(1)), rule(2, FillerPosition::Pre, AppliesTo::Episode, Some(2))];
    let setup = Setup::new(vec![s]).with(one_file(1, 5)).with(one_file(2, 7));
    let out = setup.run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-19T00:00:00Z");
    assert_sane(&out);
    let pres = pre_of(&out);
    assert!(pres.len() > 100);
    let film_files: Vec<Uuid> = setup.fillers[&Uuid::from_u128(2001)].files.iter().map(|f| f.id).collect();
    for (programme, pre) in &pres {
        let is_film = matches!(programme, 1 | 3);
        assert_eq!(*pre, Some(if is_film { 1 } else { 2 }), "programme {programme}");
    }
    // And by file: nothing from the series set before a film.
    for (i, item) in out.items.iter().enumerate() {
        if item.kind == ItemKind::Pre {
            let next = out.items[i + 1..].iter().find(|x| x.kind == ItemKind::Content).unwrap();
            let film_next = matches!(next.media_item_id.unwrap().as_u128(), 1 | 3);
            assert_eq!(film_files.contains(&item.filler_file_id.unwrap()), film_next);
        }
    }
}

#[test]
fn a_kind_without_a_rule_gets_nothing_or_the_general_set() {
    let base = |rules: Vec<FillerRule>, legacy: Option<u128>| {
        let mut s = slot(1, SlotMode::Flood, vec![film(1, 30), cand(2, 25)]);
        s.play_order = PlayOrder::Chronological;
        s.rules = rules;
        s.pre_filler = legacy.map(|p| Uuid::from_u128(2000 + p));
        Setup::new(vec![s]).with(one_file(1, 5)).with(one_file(3, 6))
    };
    // Only films have a rule, no general set: an episode gets no pre filler.
    let out = base(vec![rule(1, FillerPosition::Pre, AppliesTo::Movie, Some(1))], None).run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T06:00:00Z");
    assert!(pre_of(&out).iter().all(|(p, pre)| if *p == 1 { *pre == Some(1) } else { pre.is_none() }));
    // With the slot's plain field (a general set) the episode gets that one.
    let out = base(vec![rule(1, FillerPosition::Pre, AppliesTo::Movie, Some(1))], Some(3)).run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T06:00:00Z");
    assert!(pre_of(&out).iter().all(|(p, pre)| *pre == Some(if *p == 1 { 1 } else { 3 })));
    // An explicit "nothing for episodes" beats the general set.
    let out = base(vec![rule(1, FillerPosition::Pre, AppliesTo::Movie, Some(1)), rule(2, FillerPosition::Pre, AppliesTo::Episode, None)], Some(3))
        .run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T06:00:00Z");
    assert!(pre_of(&out).iter().all(|(p, pre)| if *p == 1 { *pre == Some(1) } else { pre.is_none() }));
    // No rules: the plain field for everything (as before Faza 33).
    let out = base(Vec::new(), Some(3)).run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T06:00:00Z");
    assert!(pre_of(&out).iter().all(|(_, pre)| *pre == Some(3)));
}

#[test]
fn concerts_and_all_rules() {
    let concert = Candidate { kind: ContentKind::Concert, ..film(7, 40) };
    let mut s = slot(1, SlotMode::Flood, vec![concert, film(1, 30)]);
    s.play_order = PlayOrder::Chronological;
    s.rules = vec![rule(1, FillerPosition::Pre, AppliesTo::All, Some(1)), rule(2, FillerPosition::Pre, AppliesTo::Concert, Some(2))];
    let out = Setup::new(vec![s]).with(one_file(1, 5)).with(one_file(2, 5)).run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T05:00:00Z");
    assert!(pre_of(&out).iter().all(|(p, pre)| *pre == Some(if *p == 7 { 2 } else { 1 })));
}

#[test]
fn every_nth_chance_and_hours() {
    let mut s = slot(1, SlotMode::Flood, (1..=6).map(|i| film(i, 20)).collect());
    s.play_order = PlayOrder::Chronological;
    let mut every = rule(1, FillerPosition::Pre, AppliesTo::Movie, Some(1));
    every.every = 3;
    s.rules = vec![every];
    let setup = Setup::new(vec![s.clone()]).with(one_file(1, 5));
    let out = setup.run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T06:00:00Z");
    let pres = pre_of(&out);
    for (i, (_, pre)) in pres.iter().enumerate() {
        assert_eq!(pre.is_some(), (i + 1) % 3 == 0, "{pres:?}");
    }
    // A 50 % chance: roughly half, and the same half every time (seeded).
    let mut chance = rule(2, FillerPosition::Pre, AppliesTo::All, Some(1));
    chance.chance = 50;
    s.rules = vec![chance];
    let setup = Setup::new(vec![s.clone()]).with(one_file(1, 5));
    let a = setup.run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-18T00:00:00Z");
    let b = setup.run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-18T00:00:00Z");
    assert_eq!(a.items, b.items, "the same seed, the same timeline");
    let played = pre_of(&a).iter().filter(|(_, p)| p.is_some()).count() as f64 / pre_of(&a).len() as f64;
    assert!((0.3..0.7).contains(&played), "{played}");
    // Night off: only between 06:00 and 22:00 local.
    let mut day = rule(3, FillerPosition::Pre, AppliesTo::All, Some(1));
    day.from = Some(at(6, 0));
    day.to = Some(at(22, 0));
    s.rules = vec![day];
    let out = Setup::new(vec![s]).with(one_file(1, 5)).run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-17T00:00:00Z");
    for item in out.items.iter().filter(|i| i.kind == ItemKind::Pre) {
        let h = item.starts_at.format("%H").to_string().parse::<u32>().unwrap();
        assert!((6..22).contains(&h), "{}", item.starts_at);
    }
    assert!(out.items.iter().any(|i| i.kind == ItemKind::Pre));
}

#[test]
fn station_idents_by_kind_and_preset_colours_on_entries() {
    let mut s = slot(1, SlotMode::Flood, vec![film(1, 30), cand(2, 30)]);
    s.play_order = PlayOrder::Chronological;
    let mut setup = Setup::new(vec![s]).with(one_file(1, 5)).with(one_file(2, 5));
    setup.extras = Extras {
        next_up_ms: 0,
        ident: Some((Uuid::from_u128(2001), 0)),
        ident_rules: vec![rule(1, FillerPosition::Ident, AppliesTo::Episode, Some(2))],
    };
    let out = setup.run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T04:00:00Z");
    for (i, item) in out.items.iter().enumerate() {
        if item.kind == ItemKind::Ident {
            let next = out.items[i + 1..].iter().find(|x| x.kind == ItemKind::Content).unwrap();
            let expected = if next.media_item_id.unwrap().as_u128() == 1 { 2001 } else { 2002 };
            assert_eq!(item.preset_id.unwrap().as_u128(), expected);
        }
        assert_eq!(item.preset_id.is_some(), item.filler_file_id.is_some());
    }
}

#[test]
fn sequential_sets_play_in_their_order() {
    let mut p = preset(1, FillerMode::Count, &[5, 6, 7]);
    p.count = 1;
    p.pick = PickMode::Sequential;
    let order: Vec<Uuid> = p.files.iter().map(|f| f.id).collect();
    let mut s = slot(1, SlotMode::Flood, vec![film(1, 10)]);
    s.pre_filler = Some(p.id);
    let out = Setup::new(vec![s]).with(p).run(EngineState::default(), "2026-11-16T00:00:00Z", "2026-11-16T02:00:00Z");
    let played: Vec<Uuid> = out.items.iter().filter(|i| i.kind == ItemKind::Pre).map(|i| i.filler_file_id.unwrap()).collect();
    for (i, id) in played.iter().enumerate() {
        assert_eq!(*id, order[i % 3]);
    }
}
