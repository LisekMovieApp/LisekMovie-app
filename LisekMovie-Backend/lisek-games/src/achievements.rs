//! Achievements, declared in one place. Each one is a threshold on a
//! [`Metric`] that the database computes for an account ([`Facts`]); the
//! server checks them after every finished game. Icons are SVG names from
//! the web app's game icon set (never emoji).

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Bronze,
    Silver,
    Gold,
}

#[derive(Debug, Clone, Copy, Serialize, utoipa::ToSchema)]
pub struct Achievement {
    pub key: &'static str,
    /// `flappy-fox`, `dlugi-lis`, `lisie-oko` or `all`.
    pub game: &'static str,
    pub tier: Tier,
    pub icon: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub metric: Metric,
    pub threshold: i64,
}

macro_rules! a {
    ($key:literal, $game:literal, $tier:ident, $icon:literal, $title:literal, $desc:literal, $metric:ident, $t:literal) => {
        Achievement { key: $key, game: $game, tier: Tier::$tier, icon: $icon, title: $title, description: $desc, metric: Metric::$metric, threshold: $t }
    };
}

pub const ALL: [Achievement; 36] = [
    // Flappy Fox
    a!("flappy_first", "flappy-fox", Bronze, "feather", "Pierwszy lot", "Przeleć przez pierwszą przeszkodę.", FlappyBest, 1),
    a!("flappy_10", "flappy-fox", Bronze, "wings", "Lisi zwiadowca", "Zdobądź 10 punktów w Flappy Fox.", FlappyBest, 10),
    a!("flappy_50", "flappy-fox", Silver, "wings", "Nad koronami drzew", "Zdobądź 50 punktów w Flappy Fox.", FlappyBest, 50),
    a!("flappy_100", "flappy-fox", Gold, "wings", "Król przestworzy", "Zdobądź 100 punktów w Flappy Fox.", FlappyBest, 100),
    a!("flappy_hard_25", "flappy-fox", Silver, "wave", "Ruchome pnie", "Zdobądź 25 punktów na poziomie Trudnym.", FlappyBestHard, 25),
    a!("flappy_nightmare_10", "flappy-fox", Gold, "storm", "Przez wichurę", "Zdobądź 10 punktów na poziomie Koszmar.", FlappyBestNightmare, 10),
    a!("flappy_feathers_20", "flappy-fox", Bronze, "feather", "Zbieracz piór", "Zbierz 20 piór w jednym locie.", FlappyFeathersInRun, 20),
    a!("flappy_combo_5", "flappy-fox", Silver, "bolt", "Na włos", "Przeleć 5 razy z rzędu tuż przy krawędzi.", FlappyComboInRun, 5),
    a!("flappy_powerups_10", "flappy-fox", Bronze, "shield", "Lisi arsenał", "Złap 10 wzmocnień.", FlappyPowerUps, 10),
    a!("flappy_runs_50", "flappy-fox", Bronze, "repeat", "Wytrwały lotnik", "Rozegraj 50 lotów.", FlappyRuns, 50),
    // Długi Lis
    a!("snake_len_20", "dlugi-lis", Bronze, "tail", "Rośnie ogon", "Osiągnij długość 20.", SnakeLength, 20),
    a!("snake_len_50", "dlugi-lis", Silver, "tail", "Lis na wydłużeniu", "Osiągnij długość 50.", SnakeLength, 50),
    a!("snake_len_100", "dlugi-lis", Gold, "tail", "Najdłuższy lis w lesie", "Osiągnij długość 100.", SnakeLength, 100),
    a!("snake_score_100", "dlugi-lis", Silver, "drumstick", "Uczta", "Zdobądź 100 punktów w Długim Lisie.", SnakeBest, 100),
    a!("snake_hard_50", "dlugi-lis", Silver, "bolt", "Szybkie łapy", "Zdobądź 50 punktów na poziomie Trudnym.", SnakeBestHard, 50),
    a!("snake_nightmare_30", "dlugi-lis", Gold, "storm", "Koszmarny apetyt", "Zdobądź 30 punktów na poziomie Koszmar.", SnakeBestNightmare, 30),
    a!("snake_obstacles_40", "dlugi-lis", Silver, "rock", "Slalom", "Zdobądź 40 punktów w trybie Z przeszkodami.", SnakeBestObstacles, 40),
    a!("snake_marathon_60", "dlugi-lis", Gold, "flag", "Maratończyk", "Zdobądź 60 punktów w Maratonie.", SnakeBestMarathon, 60),
    a!("snake_golden_10", "dlugi-lis", Bronze, "star", "Złote przysmaki", "Zjedz 10 złotych przysmaków.", SnakeGoldens, 10),
    a!("snake_runs_50", "dlugi-lis", Bronze, "repeat", "Głodny lis", "Rozegraj 50 gier w Długiego Lisa.", SnakeRuns, 50),
    // Lisie Oko
    a!("eye_first", "lisie-oko", Bronze, "eye", "Bystre oko", "Rozpoznaj pierwszy kadr.", EyeCorrect, 1),
    a!("eye_100", "lisie-oko", Silver, "eye", "Kinoman", "Rozpoznaj 100 kadrów.", EyeCorrect, 100),
    a!("eye_500", "lisie-oko", Gold, "eye", "Chodząca filmoteka", "Rozpoznaj 500 kadrów.", EyeCorrect, 500),
    a!("eye_streak_10", "lisie-oko", Silver, "bolt", "Dziesięć z rzędu", "Rozpoznaj 10 kadrów z rzędu.", EyeStreak, 10),
    a!("eye_very_hard", "lisie-oko", Silver, "target", "Lisie oko", "Trafienie na poziomie Bardzo Trudnym.", EyeVeryHardCorrect, 1),
    a!("eye_full_series", "lisie-oko", Gold, "episodes", "Co do odcinka", "Odgadnij serial, sezon i odcinek.", EyeFullSeries, 1),
    a!("eye_daily_perfect", "lisie-oko", Gold, "crown", "Komplet", "Zdobądź 10/10 w dziennym zestawie.", EyeDailyPerfect, 1),
    a!("eye_daily_7", "lisie-oko", Silver, "calendar", "Tydzień z kadrem", "Zagraj w dzienny zestaw 7 dni z rzędu.", EyeDailyStreak, 7),
    a!("eye_daily_30", "lisie-oko", Gold, "calendar", "Stały bywalec", "Zagraj w 30 dziennych zestawów.", EyeDailyDays, 30),
    a!("eye_no_zoom_hard", "lisie-oko", Silver, "magnifier", "Bez lupy", "Trafienie na Trudnym bez powiększania.", EyeNoZoomHard, 1),
    // Wszystkie gry
    a!("all_tried", "all", Bronze, "controller", "Wszystkiego po trochu", "Zagraj w każdą z trzech gier.", GamesTried, 3),
    a!("all_streak_7", "all", Silver, "flame", "Tydzień gry", "Graj 7 dni z rzędu.", PlayDaysStreak, 7),
    a!("all_streak_30", "all", Gold, "flame", "Miesiąc z lisem", "Graj 30 dni z rzędu.", PlayDaysStreak, 30),
    a!("all_midnight", "all", Bronze, "moon", "Nocny lis", "Zagraj o północy.", MidnightRuns, 1),
    a!("all_hours_10", "all", Silver, "clock", "Dziesięć godzin", "Spędź w grach 10 godzin.", TotalMinutes, 600),
    a!("all_top", "all", Gold, "trophy", "Na szczycie", "Zajmij pierwsze miejsce w tablicy wyników.", TopRanks, 1),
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

    /// Keys reached now.
    pub fn reached(&self) -> Vec<&'static str> {
        ALL.iter().filter(|a| self.get(a.metric) >= a.threshold).map(|a| a.key).collect()
    }
}

/// Cosmetics: fox skins and board themes, each unlocked by an achievement
/// (`None`: from the start). Purely visual.
#[derive(Debug, Clone, Copy, Serialize, utoipa::ToSchema)]
pub struct Cosmetic {
    pub key: &'static str,
    /// `skin` or `theme`.
    pub kind: &'static str,
    pub name: &'static str,
    pub unlocked_by: Option<&'static str>,
}

pub const COSMETICS: [Cosmetic; 9] = [
    Cosmetic { key: "rudy", kind: "skin", name: "Rudy (klasyczny)", unlocked_by: None },
    Cosmetic { key: "polarny", kind: "skin", name: "Polarny", unlocked_by: Some("flappy_50") },
    Cosmetic { key: "srebrny", kind: "skin", name: "Srebrny", unlocked_by: Some("snake_len_50") },
    Cosmetic { key: "zloty", kind: "skin", name: "Złoty", unlocked_by: Some("eye_daily_perfect") },
    Cosmetic { key: "jesienny", kind: "skin", name: "Jesienny", unlocked_by: Some("all_streak_7") },
    Cosmetic { key: "las", kind: "theme", name: "Las", unlocked_by: None },
    Cosmetic { key: "noc", kind: "theme", name: "Noc", unlocked_by: Some("flappy_100") },
    Cosmetic { key: "zima", kind: "theme", name: "Zima", unlocked_by: Some("snake_score_100") },
    Cosmetic { key: "zlota_jesien", kind: "theme", name: "Złota jesień", unlocked_by: Some("eye_100") },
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
    fn cosmetics_need_their_achievement() {
        assert!(cosmetic_allowed("rudy", "skin", &[]));
        assert!(!cosmetic_allowed("polarny", "skin", &[]));
        assert!(cosmetic_allowed("polarny", "skin", &["flappy_50".into()]));
        assert!(!cosmetic_allowed("polarny", "theme", &["flappy_50".into()]));
    }
}
