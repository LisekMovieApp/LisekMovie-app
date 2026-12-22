//! Achievements, declared in one place. Each one is a threshold on a
//! [`Metric`] that the server computes for an account from verified scores
//! and events ([`Facts`]); it is checked after every finished game and by
//! the backfill (Faza 40), so earning one is idempotent.
//!
//! Faza 40: the definitions are language-neutral — a stable key, a category,
//! a tier, an SVG icon name (never emoji), the metric and the threshold. The
//! name, the description and the toast come from the web app's language
//! files by the key (`games.ach.<key>.name` / `.description`); the server
//! never stores or sends their text.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    FlappyRuns,
    FlappyBest,
    FlappyBestHard,
    FlappyBestNightmare,
    FlappyFeathersInRun,
    FlappyComboInRun,
    FlappyPowerUps,
    SnakeRuns,
    SnakeLength,
    SnakeBest,
    SnakeBestHard,
    SnakeBestNightmare,
    SnakeBestObstacles,
    SnakeBestMarathon,
    SnakeGoldens,
    EyeCorrect,
    EyeStreak,
    EyeVeryHardCorrect,
    EyeFullSeries,
    EyeDailyPerfect,
    EyeDailyDays,
    EyeDailyStreak,
    EyeNoZoomHard,
    GamesTried,
    PlayDaysStreak,
    MidnightRuns,
    TotalMinutes,
    TopRanks,
    FlappyBestNormal,
    FlappyZeroRuns,
    FlappyZeroStreak,
    FlappyNearInRun,
    FlappyZenBest,
    FlappyLongestSeconds,
    FlappyBestClassic,
    FlappyFeathersTotal,
    SnakeFillPercent,
    SnakePerMinute,
    SnakeAlmost,
    SnakeGoldensInRun,
    SnakeModes,
    SnakeBestTimed,
    EyeVeryHardFullFirst,
    EyeDailyPerfectClean,
    EyeMinimalClean,
    EyeGenres,
    EyeSeries,
    EyeFast,
    EyeThirdTry,
    EyeDailyWins,
    PlayDaysInYear,
    PlayDays,
    WeekendStreak,
    CleanDaysStreak,
    NightOwlRuns,
    MagicHourRuns,
    EarlyBirdRuns,
    NewYearRuns,
    NewYearsEveRuns,
    HoursCovered,
    PalindromeDays,
    MaxMinutesInDay,
    AllThreeDays,
    LevelsPlayed,
    TopThreeGames,
    TopGames,
    SkinsUnlocked,
    CompleteFlappy,
    CompleteSnake,
    CompleteEye,
    CompleteNonSecret,
    CompleteAll,
}

impl Metric {
    /// Metrics derived from the achievements already earned (after the rest).
    pub fn derived(self) -> bool {
        matches!(self, Metric::SkinsUnlocked | Metric::CompleteFlappy | Metric::CompleteSnake | Metric::CompleteEye | Metric::CompleteNonSecret | Metric::CompleteAll)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Bronze,
    Silver,
    Gold,
    Platinum,
    /// Faza 40: the rarest — almost nobody earns these.
    Legendary,
}

/// Groups for the achievements page and for the administrator's switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = AchievementCategory)]
pub enum Category {
    Flappy,
    Snake,
    Eye,
    Streaks,
    Time,
    Meta,
}

impl Category {
    pub const ALL: [Category; 6] = [Category::Flappy, Category::Snake, Category::Eye, Category::Streaks, Category::Time, Category::Meta];

    /// The game the category belongs to (`all` for the rest).
    pub const fn game(self) -> &'static str {
        match self {
            Category::Flappy => "flappy-fox",
            Category::Snake => "dlugi-lis",
            Category::Eye => "lisie-oko",
            _ => "all",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Category::Flappy => "flappy",
            Category::Snake => "snake",
            Category::Eye => "eye",
            Category::Streaks => "streaks",
            Category::Time => "time",
            Category::Meta => "meta",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, utoipa::ToSchema)]
pub struct Achievement {
    pub key: &'static str,
    /// `flappy-fox`, `dlugi-lis`, `lisie-oko` or `all`.
    pub game: &'static str,
    pub category: Category,
    pub tier: Tier,
    pub icon: &'static str,
    pub metric: Metric,
    pub threshold: i64,
    /// Name and description stay hidden ("???") until earned.
    pub secret: bool,
}

macro_rules! a {
    ($key:literal, $cat:ident, $tier:ident, $icon:literal, $metric:ident, $t:literal) => {
        Achievement { key: $key, game: Category::$cat.game(), category: Category::$cat, tier: Tier::$tier, icon: $icon, metric: Metric::$metric, threshold: $t, secret: false }
    };
    ($key:literal, $cat:ident, $tier:ident, $icon:literal, $metric:ident, $t:literal, secret) => {
        Achievement { key: $key, game: Category::$cat.game(), category: Category::$cat, tier: Tier::$tier, icon: $icon, metric: Metric::$metric, threshold: $t, secret: true }
    };
}

pub const ALL: [Achievement; 103] = [
    a!("flappy_first", Flappy, Bronze, "feather", FlappyBest, 1),
    a!("flappy_10", Flappy, Bronze, "wings", FlappyBest, 10),
    a!("flappy_50", Flappy, Silver, "wings", FlappyBest, 50),
    a!("flappy_100", Flappy, Gold, "wings", FlappyBest, 100),
    a!("flappy_hard_25", Flappy, Silver, "wave", FlappyBestHard, 25),
    a!("flappy_nightmare_10", Flappy, Gold, "storm", FlappyBestNightmare, 10),
    a!("flappy_feathers_20", Flappy, Bronze, "feather", FlappyFeathersInRun, 20),
    a!("flappy_combo_5", Flappy, Silver, "bolt", FlappyComboInRun, 5),
    a!("flappy_powerups_10", Flappy, Bronze, "shield", FlappyPowerUps, 10),
    a!("flappy_runs_50", Flappy, Bronze, "repeat", FlappyRuns, 50),
    a!("flappy_normal_25", Flappy, Bronze, "wings", FlappyBestNormal, 25),
    a!("flappy_normal_50", Flappy, Silver, "wings", FlappyBestNormal, 50),
    a!("flappy_normal_100", Flappy, Gold, "wings", FlappyBestNormal, 100),
    a!("flappy_hard_50", Flappy, Gold, "wave", FlappyBestHard, 50),
    a!("flappy_nightmare_25", Flappy, Platinum, "storm", FlappyBestNightmare, 25),
    a!("flappy_nightmare_100", Flappy, Legendary, "storm", FlappyBestNightmare, 100),
    a!("flappy_oops", Flappy, Bronze, "oops", FlappyZeroRuns, 1),
    a!("flappy_bad_luck", Flappy, Silver, "oops", FlappyZeroStreak, 10, secret),
    a!("flappy_perfectionist", Flappy, Gold, "bolt", FlappyNearInRun, 20),
    a!("flappy_zen", Flappy, Gold, "feather", FlappyZenBest, 50),
    a!("flappy_marathon", Flappy, Gold, "hourglass", FlappyLongestSeconds, 600),
    a!("flappy_purist", Flappy, Gold, "feather", FlappyBestClassic, 75),
    a!("flappy_feathers_1000", Flappy, Gold, "feather", FlappyFeathersTotal, 1000),
    a!("flappy_runs_1000", Flappy, Platinum, "repeat", FlappyRuns, 1000),
    a!("snake_len_20", Snake, Bronze, "tail", SnakeLength, 20),
    a!("snake_len_50", Snake, Silver, "tail", SnakeLength, 50),
    a!("snake_len_100", Snake, Gold, "tail", SnakeLength, 100),
    a!("snake_score_100", Snake, Silver, "drumstick", SnakeBest, 100),
    a!("snake_hard_50", Snake, Silver, "bolt", SnakeBestHard, 50),
    a!("snake_nightmare_30", Snake, Gold, "storm", SnakeBestNightmare, 30),
    a!("snake_obstacles_40", Snake, Silver, "rock", SnakeBestObstacles, 40),
    a!("snake_marathon_60", Snake, Gold, "flag", SnakeBestMarathon, 60),
    a!("snake_golden_10", Snake, Bronze, "star", SnakeGoldens, 10),
    a!("snake_runs_50", Snake, Bronze, "repeat", SnakeRuns, 50),
    a!("snake_len_25", Snake, Bronze, "tail", SnakeLength, 25),
    a!("snake_len_200", Snake, Platinum, "tail", SnakeLength, 200),
    a!("snake_infinite", Snake, Legendary, "infinity", SnakeFillPercent, 60),
    a!("snake_minute_20", Snake, Gold, "hourglass", SnakePerMinute, 20),
    a!("snake_nightmare_60", Snake, Platinum, "storm", SnakeBestNightmare, 60),
    a!("snake_almost", Snake, Silver, "oops", SnakeAlmost, 1, secret),
    a!("snake_golden_run", Snake, Gold, "star", SnakeGoldensInRun, 10),
    a!("snake_all_modes", Snake, Bronze, "spiral", SnakeModes, 5),
    a!("snake_timed_100", Snake, Gold, "clock", SnakeBestTimed, 100),
    a!("eye_first", Eye, Bronze, "eye", EyeCorrect, 1),
    a!("eye_100", Eye, Silver, "eye", EyeCorrect, 100),
    a!("eye_500", Eye, Gold, "eye", EyeCorrect, 500),
    a!("eye_streak_10", Eye, Silver, "bolt", EyeStreak, 10),
    a!("eye_very_hard", Eye, Silver, "target", EyeVeryHardCorrect, 1),
    a!("eye_full_series", Eye, Gold, "episodes", EyeFullSeries, 1),
    a!("eye_daily_perfect", Eye, Gold, "crown", EyeDailyPerfect, 1),
    a!("eye_daily_7", Eye, Silver, "calendar", EyeDailyStreak, 7),
    a!("eye_daily_30", Eye, Gold, "calendar", EyeDailyDays, 30),
    a!("eye_no_zoom_hard", Eye, Silver, "magnifier", EyeNoZoomHard, 1),
    a!("eye_10", Eye, Bronze, "eye", EyeCorrect, 10),
    a!("eye_1000", Eye, Platinum, "film", EyeCorrect, 1000),
    a!("eye_streak_25", Eye, Gold, "bolt", EyeStreak, 25),
    a!("eye_streak_50", Eye, Platinum, "bolt", EyeStreak, 50),
    a!("eye_streak_100", Eye, Legendary, "bolt", EyeStreak, 100),
    a!("eye_very_hard_first", Eye, Platinum, "episodes", EyeVeryHardFullFirst, 1),
    a!("eye_daily_clean", Eye, Platinum, "crown", EyeDailyPerfectClean, 1),
    a!("eye_pinhole", Eye, Gold, "magnifier", EyeMinimalClean, 1),
    a!("eye_genres_20", Eye, Gold, "film", EyeGenres, 20),
    a!("eye_series_50", Eye, Platinum, "episodes", EyeSeries, 50),
    a!("eye_lightning", Eye, Silver, "bolt", EyeFast, 1),
    a!("eye_detective_20", Eye, Gold, "episodes", EyeFullSeries, 20),
    a!("eye_third_try", Eye, Bronze, "repeat", EyeThirdTry, 1, secret),
    a!("eye_daily_streak_30", Eye, Gold, "calendar", EyeDailyStreak, 30),
    a!("eye_daily_streak_100", Eye, Platinum, "calendar", EyeDailyStreak, 100),
    a!("eye_daily_365", Eye, Legendary, "calendar", EyeDailyDays, 365),
    a!("eye_first_blood", Eye, Gold, "trophy", EyeDailyWins, 1),
    a!("all_streak_7", Streaks, Silver, "flame", PlayDaysStreak, 7),
    a!("all_streak_30", Streaks, Gold, "flame", PlayDaysStreak, 30),
    a!("all_streak_100", Streaks, Platinum, "flame", PlayDaysStreak, 100),
    a!("all_streak_365", Streaks, Legendary, "flame", PlayDaysStreak, 365),
    a!("all_year_365", Streaks, Legendary, "calendar", PlayDaysInYear, 365),
    a!("all_days_365", Streaks, Gold, "calendar", PlayDays, 365),
    a!("all_days_1000", Streaks, Legendary, "medal", PlayDays, 1000),
    a!("all_weekends_10", Streaks, Gold, "calendar", WeekendStreak, 10),
    a!("all_week_zero", Streaks, Gold, "feather", CleanDaysStreak, 7),
    a!("all_midnight", Time, Bronze, "moon", MidnightRuns, 1),
    a!("all_night_owl", Time, Bronze, "moon", NightOwlRuns, 1),
    a!("all_magic_hour", Time, Silver, "sparkle", MagicHourRuns, 1, secret),
    a!("all_early_bird", Time, Bronze, "sunrise", EarlyBirdRuns, 1),
    a!("all_new_year", Time, Silver, "sparkle", NewYearRuns, 1),
    a!("all_new_years_eve", Time, Silver, "sparkle", NewYearsEveRuns, 1),
    a!("all_insomnia", Time, Gold, "clock", HoursCovered, 24, secret),
    a!("all_palindrome", Time, Legendary, "mirror", PalindromeDays, 1, secret),
    a!("all_tried", Meta, Bronze, "controller", GamesTried, 3),
    a!("all_hours_10", Meta, Silver, "clock", TotalMinutes, 600),
    a!("all_hours_100", Meta, Gold, "hourglass", TotalMinutes, 6000),
    a!("all_hours_500", Meta, Legendary, "hourglass", TotalMinutes, 30000),
    a!("all_marathon_day", Meta, Gold, "hourglass", MaxMinutesInDay, 180),
    a!("all_three_in_one", Meta, Silver, "controller", AllThreeDays, 1),
    a!("all_levels", Meta, Silver, "target", LevelsPlayed, 12),
    a!("all_top", Meta, Gold, "trophy", TopRanks, 1),
    a!("all_around", Meta, Platinum, "medal", TopThreeGames, 3),
    a!("all_record_holder", Meta, Legendary, "crown", TopGames, 3),
    a!("all_collector", Meta, Gold, "fox", SkinsUnlocked, 5),
    a!("flappy_complete", Meta, Platinum, "wings", CompleteFlappy, 1),
    a!("snake_complete", Meta, Platinum, "tail", CompleteSnake, 1),
    a!("eye_complete", Meta, Platinum, "eye", CompleteEye, 1),
    a!("all_everything", Meta, Platinum, "star", CompleteNonSecret, 1),
    a!("all_legend", Meta, Legendary, "crown", CompleteAll, 1, secret),
];

pub fn find(key: &str) -> Option<&'static Achievement> {
    ALL.iter().find(|a| a.key == key)
}

/// The values the achievements are checked against (the database fills it).
#[derive(Debug, Clone, Default)]
pub struct Facts(pub std::collections::HashMap<Metric, i64>);

impl Facts {
    pub fn get(&self, m: Metric) -> i64 {
        self.0.get(&m).copied().unwrap_or(0)
    }

    /// Keys reached now (on the facts alone; see [`reached_all`] for the derived ones).
    pub fn reached(&self) -> Vec<&'static str> {
        ALL.iter().filter(|a| !a.metric.derived() && self.get(a.metric) >= a.threshold).map(|a| a.key).collect()
    }
}

/// Everything earned: the facts, then the achievements made of achievements
/// (full sets, the collector, the legend) on top of what is already held.
/// `enabled` says which achievements the administrator left on.
pub fn reached_all(facts: &Facts, held: &[String], enabled: &dyn Fn(&Achievement) -> bool) -> Vec<&'static str> {
    let mut have: std::collections::HashSet<&str> = held.iter().map(String::as_str).collect();
    for a in ALL.iter().filter(|a| enabled(a) && !a.metric.derived() && facts.get(a.metric) >= a.threshold) {
        have.insert(a.key);
    }
    // Twice: "everything" needs the full sets, the legend needs "everything".
    for _ in 0..3 {
        let mut derived = Facts::default();
        derived.0.insert(Metric::SkinsUnlocked, COSMETICS.iter().filter(|c| c.kind == "skin" && c.unlocked_by.is_none_or(|k| have.contains(k))).count() as i64);
        // A set switched off entirely is not "complete" (`all` of nothing is true).
        let complete = |f: &dyn Fn(&Achievement) -> bool| {
            let mut set = ALL.iter().filter(|a| enabled(a) && f(a)).peekable();
            i64::from(set.peek().is_some() && set.all(|a| have.contains(a.key)))
        };
        derived.0.insert(Metric::CompleteFlappy, complete(&|a| a.category == Category::Flappy && !a.secret));
        derived.0.insert(Metric::CompleteSnake, complete(&|a| a.category == Category::Snake && !a.secret));
        derived.0.insert(Metric::CompleteEye, complete(&|a| a.category == Category::Eye && !a.secret));
        derived.0.insert(Metric::CompleteNonSecret, complete(&|a| !a.secret && a.metric != Metric::CompleteNonSecret));
        derived.0.insert(Metric::CompleteAll, complete(&|a| a.metric != Metric::CompleteAll));
        for a in ALL.iter().filter(|a| enabled(a) && a.metric.derived() && derived.get(a.metric) >= a.threshold) {
            have.insert(a.key);
        }
    }
    ALL.iter().filter(|a| have.contains(a.key)).map(|a| a.key).collect()
}

/// Cosmetics: fox skins and board themes, each unlocked by an achievement
/// (`None`: from the start). Purely visual. Names come from the language
/// files (`games.cosmetics.<key>`).
#[derive(Debug, Clone, Copy, Serialize, utoipa::ToSchema)]
pub struct Cosmetic {
    pub key: &'static str,
    /// `skin` or `theme`.
    pub kind: &'static str,
    pub unlocked_by: Option<&'static str>,
}

pub const COSMETICS: [Cosmetic; 9] = [
    Cosmetic { key: "rudy", kind: "skin", unlocked_by: None },
    Cosmetic { key: "polarny", kind: "skin", unlocked_by: Some("flappy_50") },
    Cosmetic { key: "srebrny", kind: "skin", unlocked_by: Some("snake_len_50") },
    Cosmetic { key: "zloty", kind: "skin", unlocked_by: Some("eye_daily_perfect") },
    Cosmetic { key: "jesienny", kind: "skin", unlocked_by: Some("all_streak_7") },
    Cosmetic { key: "las", kind: "theme", unlocked_by: None },
    Cosmetic { key: "noc", kind: "theme", unlocked_by: Some("flappy_100") },
    Cosmetic { key: "zima", kind: "theme", unlocked_by: Some("snake_score_100") },
    Cosmetic { key: "zlota_jesien", kind: "theme", unlocked_by: Some("eye_100") },
];

pub fn cosmetic_allowed(key: &str, kind: &str, unlocked: &[String]) -> bool {
    COSMETICS.iter().any(|c| c.key == key && c.kind == kind && c.unlocked_by.is_none_or(|a| unlocked.iter().any(|u| u == a)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_games_known() {
        let mut keys: Vec<_> = ALL.iter().map(|a| a.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), ALL.len());
        assert!(ALL.iter().all(|a| ["flappy-fox", "dlugi-lis", "lisie-oko", "all"].contains(&a.game)));
        assert!(ALL.iter().all(|a| a.icon.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')), "icons are SVG names");
        assert!(ALL.iter().all(|a| a.threshold > 0));
        assert!(COSMETICS.iter().all(|c| c.unlocked_by.is_none_or(|k| find(k).is_some())));
    }

    #[test]
    fn reached_by_thresholds() {
        let mut f = Facts::default();
        f.0.insert(Metric::FlappyBest, 55);
        let r = f.reached();
        assert!(r.contains(&"flappy_first") && r.contains(&"flappy_50") && !r.contains(&"flappy_100"));
    }

    #[test]
    fn faza40_pack() {
        assert!(ALL.len() >= 36 + 40, "at least 40 new achievements");
        assert!(ALL.iter().any(|a| a.tier == Tier::Legendary));
        assert!(ALL.iter().any(|a| a.secret));
        // Every old key is still there (players' progress is kept).
        for k in ["flappy_first", "snake_len_100", "eye_daily_perfect", "all_streak_30", "all_top", "all_midnight"] {
            assert!(find(k).is_some(), "{k}");
        }
        assert_eq!(find("all_streak_365").unwrap().threshold, 365);
    }

    #[test]
    fn derived_achievements() {
        let on = |_: &Achievement| true;
        let mut f = Facts::default();
        // Every Flappy fact high enough: the Flappy full set follows.
        for a in ALL.iter().filter(|a| a.category == Category::Flappy) {
            let v = f.get(a.metric).max(a.threshold);
            f.0.insert(a.metric, v);
        }
        let r = reached_all(&f, &[], &on);
        assert!(r.contains(&"flappy_complete"), "a full set needs only the non-secret ones");
        assert!(!r.contains(&"all_everything"));
        // The collector: every skin's achievement held.
        let held: Vec<String> = COSMETICS.iter().filter_map(|c| c.unlocked_by).map(str::to_owned).collect();
        assert!(reached_all(&Facts::default(), &held, &on).contains(&"all_collector"));
        // A switched-off achievement is not needed for a full set and never earned.
        let mut some = Facts::default();
        for a in ALL.iter().filter(|a| a.category == Category::Snake && a.key != "snake_len_200") {
            let v = some.get(a.metric).max(a.threshold);
            some.0.insert(a.metric, v);
        }
        some.0.insert(Metric::SnakeLength, 150);
        let off = |a: &Achievement| a.key != "snake_len_200";
        let r = reached_all(&some, &[], &off);
        assert!(r.contains(&"snake_complete") && !r.contains(&"snake_len_200"));
        // A whole category switched off: its full set is not given for nothing.
        let no_flappy = |a: &Achievement| a.category != Category::Flappy;
        assert!(!reached_all(&Facts::default(), &[], &no_flappy).contains(&"flappy_complete"));
    }

    #[test]
    fn cosmetics_need_their_achievement() {
        assert!(cosmetic_allowed("rudy", "skin", &[]));
        assert!(!cosmetic_allowed("polarny", "skin", &[]));
        assert!(cosmetic_allowed("polarny", "skin", &["flappy_50".into()]));
        assert!(!cosmetic_allowed("polarny", "theme", &["flappy_50".into()]));
    }
}
