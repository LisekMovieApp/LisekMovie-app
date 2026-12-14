//! Lisie Oko: difficulty levels, how much of the frame is shown, scoring.
//! Everything an administrator may change is in [`EyeConfig`] (stored as
//! JSON in `games.settings`; missing fields take these defaults).

use serde::{Deserialize, Serialize};

pub const DIFFICULTIES: [&str; 4] = ["easy", "medium", "hard", "very_hard"];
pub const SERIES_MODES: [&str; 3] = ["title", "season", "episode"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct Level {
    /// Share of the frame's area shown, 0.05–1.0 (1.0: the whole frame).
    pub area: f64,
    /// Points for a correct answer before deductions.
    pub points: i64,
    /// Series: what must be named (`title`, `season`, `episode`).
    pub series_mode: String,
    /// Films: the year is part of the answer (shown in the suggestions anyway).
    pub full_identification: bool,
}

impl Default for Level {
    fn default() -> Self {
        Level { area: 1.0, points: 100, series_mode: "title".into(), full_identification: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct EyeConfig {
    pub easy: Level,
    pub medium: Level,
    pub hard: Level,
    pub very_hard: Level,
    /// Libraries never used (for anybody).
    pub excluded_libraries: Vec<String>,
    /// Frames in the daily set.
    pub daily_count: usize,
    /// Difficulty of each daily frame, in order (its length wins over `daily_count`).
    pub daily_mix: Vec<String>,
    /// Answers allowed per frame.
    pub max_attempts: i64,
    /// Each "Powiększ kadr" costs this percent of the frame's points.
    pub zoom_penalty_percent: i64,
    /// Each wrong answer costs this percent.
    pub attempt_penalty_percent: i64,
    /// Answers within this many seconds get the full speed bonus.
    pub fast_seconds: i64,
    pub speed_bonus_percent: i64,
    /// Bonus per correct answer in a row (percent), up to `combo_max_percent`.
    pub combo_percent: i64,
    pub combo_max_percent: i64,
    /// Series: share of the points for the title, season and episode.
    pub series_title_percent: i64,
    pub series_season_percent: i64,
    pub series_episode_percent: i64,
    /// Seconds per answer in the timed challenge.
    pub timed_seconds: i64,
    /// Concerts in the suggestions (they have no thumbnails, so never as frames).
    pub suggest_concerts: bool,
    /// Faza 39: a frame answered from the six-title list (TV remotes, no
    /// typing) loses this percent of its points; one try only.
    pub choices_penalty_percent: i64,
}

impl Default for EyeConfig {
    fn default() -> Self {
        EyeConfig {
            easy: Level { area: 1.0, points: 100, series_mode: "title".into(), full_identification: false },
            medium: Level { area: 0.6, points: 200, series_mode: "title".into(), full_identification: false },
            hard: Level { area: 0.25, points: 350, series_mode: "season".into(), full_identification: false },
            very_hard: Level { area: 0.25, points: 500, series_mode: "episode".into(), full_identification: true },
            excluded_libraries: Vec::new(),
            daily_count: 10,
            daily_mix: ["easy", "easy", "easy", "medium", "medium", "medium", "hard", "hard", "hard", "very_hard"].map(String::from).to_vec(),
            max_attempts: 3,
            zoom_penalty_percent: 25,
            attempt_penalty_percent: 30,
            fast_seconds: 10,
            speed_bonus_percent: 20,
            combo_percent: 10,
            combo_max_percent: 50,
            series_title_percent: 50,
            series_season_percent: 25,
            series_episode_percent: 25,
            timed_seconds: 30,
            suggest_concerts: false,
            choices_penalty_percent: 50,
        }
    }
}

impl EyeConfig {
    pub fn level(&self, difficulty: &str) -> Option<&Level> {
        match difficulty {
            "easy" => Some(&self.easy),
            "medium" => Some(&self.medium),
            "hard" => Some(&self.hard),
            "very_hard" => Some(&self.very_hard),
            _ => None,
        }
    }

    /// The daily mix, valid entries only, at least one frame.
    pub fn daily_plan(&self) -> Vec<String> {
        let mut mix: Vec<String> = self.daily_mix.iter().filter(|d| DIFFICULTIES.contains(&d.as_str())).cloned().collect();
        if mix.is_empty() {
            mix = vec!["medium".into(); self.daily_count.clamp(1, 30)];
        }
        mix.truncate(30);
        mix
    }

    /// Values an administrator sent, clamped to sensible ranges.
    pub fn sanitized(mut self) -> Self {
        for l in [&mut self.easy, &mut self.medium, &mut self.hard, &mut self.very_hard] {
            l.area = if l.area.is_finite() { l.area.clamp(0.05, 1.0) } else { 1.0 };
            l.points = l.points.clamp(0, 10_000);
            if !SERIES_MODES.contains(&l.series_mode.as_str()) {
                l.series_mode = "title".into();
            }
        }
        self.daily_count = self.daily_count.clamp(1, 30);
        self.max_attempts = self.max_attempts.clamp(1, 10);
        for v in [
            &mut self.zoom_penalty_percent,
            &mut self.attempt_penalty_percent,
            &mut self.speed_bonus_percent,
            &mut self.combo_percent,
            &mut self.combo_max_percent,
            &mut self.series_title_percent,
            &mut self.series_season_percent,
            &mut self.series_episode_percent,
            &mut self.choices_penalty_percent,
        ] {
            *v = (*v).clamp(0, 100);
        }
        self.fast_seconds = self.fast_seconds.clamp(1, 120);
        self.timed_seconds = self.timed_seconds.clamp(5, 300);
        self.excluded_libraries.truncate(200);
        self
    }
}

/// Zoom steps for a level: the first shows `area`, each "Powiększ" shows more,
/// the last is the whole frame.
pub fn zoom_steps(area: f64) -> Vec<f64> {
    if area >= 0.999 {
        return vec![1.0];
    }
    let mut steps = vec![area];
    let mut a = area;
    while a < 0.999 {
        a = (a * 1.8).min(1.0);
        steps.push(a);
    }
    steps
}

/// What a player got right about one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Hit {
    pub title: bool,
    /// Series only (or not required: counted as right).
    pub season: bool,
    pub episode: bool,
}

/// How one frame was answered.
#[derive(Debug, Clone, Copy, Default)]
pub struct Answered {
    pub is_series: bool,
    pub hit: Hit,
    /// "Powiększ" used.
    pub zooms: i64,
    /// Wrong answers before this one.
    pub wrong: i64,
    pub seconds: f64,
    /// Correct answers in a row before this one.
    pub combo: i64,
}

/// Points for one frame.
pub fn score(cfg: &EyeConfig, level: &Level, a: Answered) -> i64 {
    let Answered { is_series, hit, zooms, wrong, seconds, combo } = a;
    if !hit.title {
        return 0;
    }
    let base = level.points as f64;
    let share = if is_series {
        let mut s = cfg.series_title_percent;
        let mode = level.series_mode.as_str();
        let need_season = mode == "season" || mode == "episode";
        let need_episode = mode == "episode";
        let total = cfg.series_title_percent
            + if need_season { cfg.series_season_percent } else { 0 }
            + if need_episode { cfg.series_episode_percent } else { 0 };
        if need_season && hit.season {
            s += cfg.series_season_percent;
        }
        if need_episode && hit.season && hit.episode {
            s += cfg.series_episode_percent;
        }
        if total == 0 { 1.0 } else { s as f64 / total as f64 }
    } else {
        1.0
    };
    let penalties = (zooms * cfg.zoom_penalty_percent + wrong * cfg.attempt_penalty_percent).min(90) as f64 / 100.0;
    let speed = if seconds <= cfg.fast_seconds as f64 {
        cfg.speed_bonus_percent as f64 / 100.0
    } else if seconds < cfg.fast_seconds as f64 * 3.0 {
        cfg.speed_bonus_percent as f64 / 100.0 * (1.0 - (seconds - cfg.fast_seconds as f64) / (cfg.fast_seconds as f64 * 2.0))
    } else {
        0.0
    };
    let combo = (combo * cfg.combo_percent).min(cfg.combo_max_percent) as f64 / 100.0;
    (base * share * (1.0 - penalties) * (1.0 + speed + combo)).round().max(1.0) as i64
}

/// The highest score one frame can give (plausibility of daily sums).
pub fn max_points(cfg: &EyeConfig, level: &Level) -> i64 {
    (level.points as f64 * (1.0 + cfg.speed_bonus_percent as f64 / 100.0 + cfg.combo_max_percent as f64 / 100.0)).ceil() as i64
}

/// Which part of a frame to show: the window (of `area`) whose centre is
/// closest to the most detailed spot, kept inside the frame. Coordinates
/// are shares of the width and height (0..1). `jitter` (−1..1) moves the
/// window a little so the same frame does not always look the same.
pub fn crop_window(area: f64, focus: (f64, f64), jitter: (f64, f64)) -> (f64, f64, f64, f64) {
    let side = area.clamp(0.01, 1.0).sqrt();
    if side >= 0.999 {
        return (0.0, 0.0, 1.0, 1.0);
    }
    let cx = (focus.0 + jitter.0 * side * 0.15).clamp(side / 2.0, 1.0 - side / 2.0);
    let cy = (focus.1 + jitter.1 * side * 0.15).clamp(side / 2.0, 1.0 - side / 2.0);
    (cx - side / 2.0, cy - side / 2.0, side, side)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_plan() {
        let c = EyeConfig::default();
        assert_eq!(c.daily_plan().len(), 10);
        assert_eq!(c.daily_plan().last().map(String::as_str), Some("very_hard"));
        assert_eq!(c.level("very_hard").unwrap().series_mode, "episode");
        assert!(c.level("impossible").is_none());
    }

    #[test]
    fn sanitizing_clamps_admin_values() {
        let mut c = EyeConfig::default();
        c.hard.area = 7.0;
        c.easy.series_mode = "everything".into();
        c.max_attempts = 0;
        c.zoom_penalty_percent = 500;
        let s = c.sanitized();
        assert_eq!(s.hard.area, 1.0);
        assert_eq!(s.easy.series_mode, "title");
        assert_eq!(s.max_attempts, 1);
        assert_eq!(s.zoom_penalty_percent, 100);
    }

    #[test]
    fn zoom_steps_end_with_the_whole_frame() {
        assert_eq!(zoom_steps(1.0), vec![1.0]);
        let s = zoom_steps(0.25);
        assert_eq!(s[0], 0.25);
        assert_eq!(*s.last().unwrap(), 1.0);
        assert!(s.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn scoring() {
        let c = EyeConfig::default();
        let hard = c.level("hard").unwrap();
        let film = |zooms, wrong, seconds, combo| score(&c, hard, Answered { is_series: false, hit: Hit { title: true, ..Hit::default() }, zooms, wrong, seconds, combo });
        assert_eq!(score(&c, hard, Answered { seconds: 1.0, ..Answered::default() }), 0, "wrong answer: nothing");
        assert_eq!(film(0, 0, 60.0, 0), 350);
        assert_eq!(film(0, 0, 5.0, 0), 420, "speed bonus");
        assert_eq!(film(1, 0, 60.0, 0), 263, "a zoom costs 25%");
        assert_eq!(film(0, 1, 60.0, 0), 245, "a wrong answer costs 30%");
        assert_eq!(film(0, 0, 60.0, 9), 525, "combo capped at 50%");
        // Series on "season": title 50 + season 25 of 75.
        let series = |hit| Answered { is_series: true, hit, seconds: 60.0, ..Answered::default() };
        let s = |hit| score(&c, hard, series(hit));
        assert_eq!(s(Hit { title: true, season: false, episode: false }), 233);
        assert_eq!(s(Hit { title: true, season: true, episode: false }), 350);
        let vh = c.level("very_hard").unwrap();
        assert_eq!(score(&c, vh, series(Hit { title: true, season: true, episode: false })), 375);
        assert_eq!(score(&c, vh, series(Hit { title: true, season: true, episode: true })), 500);
        assert!(max_points(&c, vh) >= film(0, 0, 0.0, 99));
    }

    #[test]
    fn crop_stays_inside_the_frame() {
        assert_eq!(crop_window(1.0, (0.5, 0.5), (0.0, 0.0)), (0.0, 0.0, 1.0, 1.0));
        for &(fx, fy) in &[(0.0, 0.0), (1.0, 1.0), (0.5, 0.2)] {
            let (x, y, w, h) = crop_window(0.25, (fx, fy), (1.0, -1.0));
            assert!(x >= 0.0 && y >= 0.0 && x + w <= 1.0 + 1e-9 && y + h <= 1.0 + 1e-9);
            assert!((w * h - 0.25).abs() < 1e-9);
        }
    }
}
