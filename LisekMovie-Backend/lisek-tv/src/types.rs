//! Input and output types of the engine.

use std::collections::HashMap;

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::enumerator::EnumState;

/// One playable thing a slot can pick: a film or an episode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub id: Uuid,
    pub duration_ms: i64,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub year: Option<i32>,
    pub title: String,
    /// "S01E02 Episode title" for an episode.
    pub subtitle: Option<String>,
    /// Faza 27: where the file's chapters start (ms), for breaks in them.
    #[serde(default)]
    pub chapters_ms: Vec<i64>,
    /// Faza 33: a film, an episode or a concert (which filler rules apply).
    #[serde(default)]
    pub kind: ContentKind,
}

/// Faza 33: what kind of programme a candidate is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContentKind {
    #[default]
    Movie,
    Episode,
    Concert,
}

/// Faza 33: which programmes a filler rule is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AppliesTo {
    #[default]
    All,
    Movie,
    Episode,
    Concert,
}

impl AppliesTo {
    pub fn matches(self, kind: ContentKind) -> bool {
        matches!((self, kind), (Self::All, _) | (Self::Movie, ContentKind::Movie) | (Self::Episode, ContentKind::Episode) | (Self::Concert, ContentKind::Concert))
    }
}

/// Faza 33: where around a programme a rule's filler plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FillerPosition {
    Pre,
    Mid,
    Post,
    Tail,
    /// The channel's station ident (before a programme, when due).
    Ident,
}

/// Faza 33: one filler rule. For a position, the rules for the
/// programme's own kind win over the "all" ones (and over the slot's plain
/// filler field, which is an "all" rule); a kind without any rule gets
/// nothing. `preset: None` is an explicit "nothing here for this kind".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct FillerRule {
    pub id: Uuid,
    pub position: FillerPosition,
    #[serde(default)]
    pub applies_to: AppliesTo,
    pub preset: Option<Uuid>,
    /// Plays at every this-many-th matching programme (1: each).
    #[serde(default = "one")]
    pub every: u32,
    /// The chance it plays when due, 1 to 100 percent.
    #[serde(default = "hundred")]
    pub chance: u8,
    /// A window of the local day; `to` before `from` runs over midnight.
    #[serde(default)]
    pub from: Option<NaiveTime>,
    #[serde(default)]
    pub to: Option<NaiveTime>,
    /// Monday = bit 0 ... Sunday = bit 6.
    #[serde(default = "all_days")]
    pub days: u8,
}

fn one() -> u32 {
    1
}
fn hundred() -> u8 {
    100
}
fn all_days() -> u8 {
    127
}

impl FillerRule {
    /// Whether the rule's time window and days hold at `local`.
    pub fn in_window(&self, local: NaiveDateTime) -> bool {
        if self.days & (1 << local.date().weekday().num_days_from_monday()) == 0 {
            return false;
        }
        match (self.from, self.to) {
            (Some(from), Some(to)) if from <= to => local.time() >= from && local.time() < to,
            (Some(from), Some(to)) => local.time() >= from || local.time() < to,
            (Some(from), None) => local.time() >= from,
            (None, Some(to)) => local.time() < to,
            (None, None) => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayOrder {
    /// By year, then season and episode.
    Chronological,
    /// By season and episode.
    SeasonEpisode,
    /// Every item once in a random order, then a new order.
    Shuffle,
    /// Each pick independent.
    Random,
}

impl PlayOrder {
    pub fn from_db(value: &str) -> Option<Self> {
        Some(match value {
            "chronological" => Self::Chronological,
            "season_episode" => Self::SeasonEpisode,
            "shuffle" => Self::Shuffle,
            "random" => Self::Random,
            _ => return None,
        })
    }

    pub fn tag(self) -> u64 {
        match self {
            Self::Chronological => 1,
            Self::SeasonEpisode => 2,
            Self::Shuffle => 3,
            Self::Random => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotMode {
    /// One item.
    One,
    /// `count` items.
    Multiple,
    /// As many items as fit in `duration_minutes`.
    Duration,
    /// Items until the next slot with a fixed start time.
    Flood,
}

impl SlotMode {
    pub fn from_db(value: &str) -> Option<Self> {
        Some(match value {
            "one" => Self::One,
            "multiple" => Self::Multiple,
            "duration" => Self::Duration,
            "flood" => Self::Flood,
            _ => return None,
        })
    }
}

/// What happens when the next item does not fit the time that is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TailMode {
    /// Leave the rest empty (the channel shows its fallback).
    Offline,
    /// Fill the rest with the slot's tail filler.
    Filler,
    /// Play the item anyway; the slot ends when it ends.
    Overrun,
}

impl TailMode {
    pub fn from_db(value: &str) -> Option<Self> {
        Some(match value {
            "offline" => Self::Offline,
            "filler" => Self::Filler,
            "overrun" => Self::Overrun,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartMode {
    /// On time (up to a few seconds late) or at the next occurrence.
    Strict,
    /// Also when up to half an hour late.
    Flexible,
}

impl StartMode {
    pub fn from_db(value: &str) -> Option<Self> {
        Some(match value {
            "strict" => Self::Strict,
            "flexible" => Self::Flexible,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FillerMode {
    /// `count` files.
    Count,
    /// Files adding up to `duration_ms`, the last one cut to fit.
    Duration,
    /// Files up to the next full `pad_minutes` of the local clock.
    Pad,
    /// Faza 27: an ad break of about `duration_ms`: whole files only,
    /// chosen to come as close to it as they can without going over.
    Block,
}

impl FillerMode {
    pub fn from_db(value: &str) -> Option<Self> {
        Some(match value {
            "count" => Self::Count,
            "duration" => Self::Duration,
            "pad" => Self::Pad,
            "block" => Self::Block,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FillerFile {
    pub id: Uuid,
    pub duration_ms: i64,
    pub title: String,
    /// Faza 27: how often it is picked relative to the others (1 to 100).
    pub weight: u32,
    /// When it may air at all; none: always.
    pub campaign: Option<Campaign>,
}

/// An ad's campaign: the dates, weekdays and hours it may air (local
/// time of the channel).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Campaign {
    pub date_from: Option<NaiveDate>,
    pub date_to: Option<NaiveDate>,
    /// Monday = bit 0 ... Sunday = bit 6.
    pub days_of_week: u8,
    /// A window of the day; `time_to` before `time_from` runs over midnight.
    pub time_from: Option<NaiveTime>,
    pub time_to: Option<NaiveTime>,
}

impl Campaign {
    pub fn active(&self, local: NaiveDateTime) -> bool {
        let date = local.date();
        if self.date_from.is_some_and(|from| date < from) || self.date_to.is_some_and(|to| date > to) {
            return false;
        }
        if self.days_of_week & (1 << date.weekday().num_days_from_monday()) == 0 {
            return false;
        }
        match (self.time_from, self.time_to) {
            (Some(from), Some(to)) if from <= to => local.time() >= from && local.time() < to,
            (Some(from), Some(to)) => local.time() >= from || local.time() < to,
            (Some(from), None) => local.time() >= from,
            (None, Some(to)) => local.time() < to,
            (None, None) => true,
        }
    }
}

/// How a preset picks its next file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickMode {
    /// Every file once in a random order, then a new order (Faza 26).
    #[default]
    Shuffle,
    /// A draw by weight; a file is not repeated within `min_gap` picks.
    Weighted,
    /// Faza 33: the files one after another in their order, then again.
    Sequential,
}

impl PickMode {
    pub fn from_db(value: &str) -> Option<Self> {
        Some(match value {
            "shuffle" => Self::Shuffle,
            "weighted" => Self::Weighted,
            "sequential" => Self::Sequential,
            _ => return None,
        })
    }
}

/// Breaks inside a programme (mid-roll).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidBreaks {
    #[default]
    None,
    /// Every this many minutes of the programme.
    Every(u32),
    /// At the file's chapters (none when it has no chapters).
    Chapters,
}

/// A filler preset with the files of its folders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FillerPreset {
    pub id: Uuid,
    pub mode: FillerMode,
    pub count: u32,
    pub duration_ms: i64,
    pub pad_minutes: u32,
    pub files: Vec<FillerFile>,
    /// Faza 27.
    pub pick: PickMode,
    /// A file is not picked again within this many picks (weighted, block).
    pub min_gap: u32,
}

/// One schedule slot, with its source already resolved to candidates.
#[derive(Debug, Clone)]
pub struct SlotSpec {
    pub id: Uuid,
    /// Local time of day in the channel's zone.
    pub start_time: Option<NaiveTime>,
    pub start_mode: StartMode,
    /// Monday = bit 0 ... Sunday = bit 6.
    pub days_of_week: u8,
    pub play_order: PlayOrder,
    pub mode: SlotMode,
    pub count: u32,
    pub duration_minutes: u32,
    pub tail_mode: TailMode,
    pub pre_filler: Option<Uuid>,
    pub post_filler: Option<Uuid>,
    pub tail_filler: Option<Uuid>,
    pub title_override: Option<String>,
    pub in_guide: bool,
    pub candidates: Vec<Candidate>,
    /// Faza 27: breaks inside each programme, filled by `mid_filler`.
    pub mid_filler: Option<Uuid>,
    pub mid_breaks: MidBreaks,
    /// The post filler plays after every this-many-th programme (1: each).
    pub post_every: u32,
    /// Faza 33: filler rules by programme kind (see [`FillerRule`]).
    pub rules: Vec<FillerRule>,
}

/// Where the engine stopped; stored with the channel and passed back in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EngineState {
    /// End of the last planned entry (or of a wait).
    pub next_start: Option<DateTime<Utc>>,
    /// The slot to run next.
    pub cursor: usize,
    /// The slot at `cursor` has begun (a flood the horizon cut, or a slot
    /// a rebuild resumed in the middle): its start time is not awaited again.
    pub entered: bool,
    pub guide_group: i32,
    pub slots: HashMap<Uuid, EnumState>,
    pub fillers: HashMap<Uuid, EnumState>,
    /// Faza 27: the schedule (ramówka) `cursor` belongs to. None in a
    /// state saved before schedules existed: the cursor is kept as it is.
    #[serde(default)]
    pub schedule: Option<Uuid>,
    /// Where each schedule that is not running stopped.
    #[serde(default)]
    pub cursors: HashMap<Uuid, ScheduleCursor>,
    /// Faza 27: the weighted picks of each filler preset.
    #[serde(default)]
    pub ads: HashMap<Uuid, AdState>,
    /// Programmes played per slot (for "after every N-th").
    #[serde(default)]
    pub post_counts: HashMap<Uuid, u64>,
    /// When the last station ident started.
    #[serde(default)]
    pub last_ident: Option<DateTime<Utc>>,
    /// Faza 33: matching programmes seen per filler rule (for "every N-th"
    /// and the chance draw).
    #[serde(default)]
    pub rule_counts: HashMap<Uuid, u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdState {
    /// Picks made so far: the seed of the next draw.
    pub counter: u64,
    /// The latest picks, newest last (no repeats within `min_gap`).
    pub recent: Vec<Uuid>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleCursor {
    pub cursor: usize,
    pub entered: bool,
}

/// Channel-wide additions to every programme (Faza 27).
#[derive(Debug, Clone, Default)]
pub struct Extras {
    /// A generated "Coming up: <title>" card this long before each
    /// programme shown in the guide; 0: none.
    pub next_up_ms: i64,
    /// A station ident (a preset) before a programme once at least this
    /// long has passed since the last one.
    pub ident: Option<(Uuid, i64)>,
    /// Faza 33: station idents by programme kind (position `Ident`); the
    /// interval of `ident` still applies (default one hour without it).
    pub ident_rules: Vec<FillerRule>,
}

pub struct BuildInput<'a> {
    pub channel_seed: i64,
    pub tz: Tz,
    pub extras: &'a Extras,
    pub slots: &'a [SlotSpec],
    pub fillers: &'a HashMap<Uuid, FillerPreset>,
    pub state: EngineState,
    /// Nothing is planned before this.
    pub from: DateTime<Utc>,
    /// Planning stops once this is reached (the last entry may end later).
    pub until: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Content,
    Pre,
    Mid,
    Post,
    Tail,
    Pad,
    /// Faza 27: a generated "Coming up" card (no file).
    Next,
    /// Faza 27: a station ident.
    Ident,
}

impl ItemKind {
    pub fn as_db(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Pre => "pre",
            Self::Mid => "mid",
            Self::Post => "post",
            Self::Tail => "tail",
            Self::Pad => "pad",
            Self::Next => "next",
            Self::Ident => "ident",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        Some(match value {
            "content" => Self::Content,
            "pre" => Self::Pre,
            "mid" => Self::Mid,
            "post" => Self::Post,
            "tail" => Self::Tail,
            "pad" => Self::Pad,
            "next" => Self::Next,
            "ident" => Self::Ident,
            _ => return None,
        })
    }

    /// A programme (a film or an episode), not something around it.
    pub fn is_programme(self) -> bool {
        self == Self::Content
    }
}

/// One entry of the timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedItem {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub kind: ItemKind,
    pub media_item_id: Option<Uuid>,
    pub filler_file_id: Option<Uuid>,
    pub in_ms: i64,
    pub out_ms: i64,
    pub title: String,
    pub subtitle: Option<String>,
    pub slot_id: Uuid,
    pub guide_group: i32,
    pub in_guide: bool,
    /// Faza 33: the filler preset a filler entry came from (its colour).
    #[serde(default)]
    pub preset_id: Option<Uuid>,
}

#[derive(Debug, Clone, Default)]
pub struct BuildOutput {
    pub items: Vec<PlannedItem>,
    pub state: EngineState,
    pub warnings: Vec<String>,
}
