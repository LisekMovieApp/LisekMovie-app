//! Długi Lis (snake with a fox): the simulation on a grid, 60 steps a
//! second; the fox moves one cell every `step_ticks` steps. Same rules in
//! the browser (`lib/games/snake/sim.ts`); the server replays the turns.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::rng::Rng;

pub const DIFFICULTIES: [&str; 4] = ["easy", "normal", "hard", "nightmare"];
pub const MODES: [&str; 5] = ["classic", "nowalls", "obstacles", "marathon", "timed"];
/// Board sizes a client may choose (columns, rows) to fit its screen.
pub const BOARDS: [(i32, i32); 5] = [(24, 16), (16, 24), (20, 20), (30, 18), (18, 30)];
pub const MAX_TICKS: u32 = 60 * 60 * 30;
/// "Czasowy": three minutes.
pub const TIMED_TICKS: u32 = 60 * 180;
/// Turns kept waiting (fast double turns are not lost).
pub const QUEUE: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SnakeParams {
    /// Steps per move at the start.
    pub step_ticks: i32,
    /// Fastest allowed (marathon and nightmare speed up to it).
    pub min_step_ticks: i32,
    /// Walls kill (otherwise the fox comes out on the other side).
    pub walls_kill: bool,
    /// Rocks per 100 cells (0: none).
    pub rocks_per_100: i32,
    /// One step faster every this many treats (0: never).
    pub speedup_every: i32,
}

pub fn params(difficulty: &str, mode: &str) -> Option<SnakeParams> {
    let mut p = match difficulty {
        "easy" => SnakeParams { step_ticks: 11, min_step_ticks: 7, walls_kill: false, rocks_per_100: 0, speedup_every: 0 },
        "normal" => SnakeParams { step_ticks: 8, min_step_ticks: 5, walls_kill: true, rocks_per_100: 0, speedup_every: 0 },
        "hard" => SnakeParams { step_ticks: 6, min_step_ticks: 4, walls_kill: true, rocks_per_100: 0, speedup_every: 0 },
        "nightmare" => SnakeParams { step_ticks: 6, min_step_ticks: 3, walls_kill: true, rocks_per_100: 3, speedup_every: 6 },
        _ => return None,
    };
    match mode {
        "classic" | "timed" => {}
        "nowalls" => p.walls_kill = false,
        "obstacles" => p.rocks_per_100 = p.rocks_per_100.max(3),
        "marathon" => p.speedup_every = 4,
        _ => return None,
    }
    Some(p)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Treat {
    Chicken,
    Berries,
    Egg,
    Fish,
    /// Power-ups.
    Golden,
    Slow,
    Shield,
    Shorten,
}

impl Treat {
    fn points(self) -> i64 {
        match self {
            Treat::Chicken | Treat::Berries => 1,
            Treat::Egg => 2,
            Treat::Fish => 3,
            _ => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Item {
    pub cell: (i32, i32),
    pub treat: Treat,
    /// Step it disappears (power-ups only), else 0.
    pub until: u32,
}

/// 0 up, 1 right, 2 down, 3 left.
pub const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

#[derive(Debug, Clone, Serialize)]
pub struct Snake {
    pub params: SnakeParams,
    pub cols: i32,
    pub rows: i32,
    pub timed: bool,
    rng: Rng,
    pub tick: u32,
    /// Head first.
    pub body: VecDeque<(i32, i32)>,
    pub dir: u8,
    queue: Vec<u8>,
    pub rocks: Vec<(i32, i32)>,
    pub food: Item,
    pub power: Option<Item>,
    pub grow: i32,
    pub step_ticks: i32,
    /// Steps until the next move.
    pub countdown: i32,
    pub score: i64,
    pub eaten: i64,
    pub max_length: i64,
    pub golden: u32,
    pub slow: u32,
    pub shield: bool,
    pub alive: bool,
    /// Treats eaten in a row quickly (the rising pitch of the sounds).
    pub streak: i64,
    pub last_eat: u32,
    pub goldens_eaten: i64,
    /// Faza 40 (achievements only): how the game ended (0 not yet, 1 wall,
    /// 2 own body, 3 rock, 4 time), ticks between the last treat and the end,
    /// the most treats eaten within one minute.
    pub death: u8,
    pub since_eat: u32,
    pub best_minute: i64,
    eat_ticks: std::collections::VecDeque<u32>,
    /// Set on the step the fox moved (for the renderer and the sounds).
    pub moved: bool,
    pub ate: Option<Treat>,
}

impl Snake {
    pub fn new(params: SnakeParams, cols: i32, rows: i32, timed: bool, seed: u32) -> Self {
        let mut rng = Rng::new(seed);
        let (cx, cy) = (cols / 2, rows / 2);
        let body: VecDeque<_> = [(cx, cy), (cx - 1, cy), (cx - 2, cy)].into_iter().collect();
        let mut rocks = Vec::new();
        let wanted = cols * rows * params.rocks_per_100 / 100;
        let mut tries = 0;
        while (rocks.len() as i32) < wanted && tries < 1000 {
            tries += 1;
            let c = (rng.below(cols as u32) as i32, rng.below(rows as u32) as i32);
            // Keep the start row and a margin around the head free.
            if (c.1 - cy).abs() <= 1 || rocks.contains(&c) {
                continue;
            }
            rocks.push(c);
        }
        let mut s = Snake {
            params,
            cols,
            rows,
            timed,
            rng,
            tick: 0,
            body,
            dir: 1,
            queue: Vec::with_capacity(QUEUE),
            rocks,
            food: Item { cell: (0, 0), treat: Treat::Chicken, until: 0 },
            power: None,
            grow: 0,
            step_ticks: params.step_ticks,
            countdown: params.step_ticks,
            score: 0,
            eaten: 0,
            max_length: 3,
            golden: 0,
            slow: 0,
            shield: false,
            alive: true,
            streak: 0,
            last_eat: 0,
            goldens_eaten: 0,
            death: 0,
            since_eat: 0,
            best_minute: 0,
            eat_ticks: std::collections::VecDeque::new(),
            moved: false,
            ate: None,
        };
        s.food = s.place(None);
        s
    }

    fn occupied(&self, c: (i32, i32)) -> bool {
        self.body.contains(&c) || self.rocks.contains(&c) || self.food.cell == c || self.power.is_some_and(|p| p.cell == c)
    }

    /// A free cell, chosen by the generator.
    fn free_cell(&mut self) -> (i32, i32) {
        let total = self.cols * self.rows;
        let free = (0..total).filter(|i| !self.occupied((i % self.cols, i / self.cols))).count() as u32;
        if free == 0 {
            return self.body[0];
        }
        let mut k = self.rng.below(free);
        for i in 0..total {
            let c = (i % self.cols, i / self.cols);
            if !self.occupied(c) {
                if k == 0 {
                    return c;
                }
                k -= 1;
            }
        }
        self.body[0]
    }

    fn place(&mut self, power: Option<Treat>) -> Item {
        let cell = self.free_cell();
        match power {
            Some(treat) => Item { cell, treat, until: self.tick + 420 },
            None => {
                let treat = match self.rng.below(10) {
                    0..=3 => Treat::Chicken,
                    4..=6 => Treat::Berries,
                    7 | 8 => Treat::Egg,
                    _ => Treat::Fish,
                };
                Item { cell, treat, until: 0 }
            }
        }
    }

    /// A turn from the player (0..3). Reversing and repeating are ignored.
    pub fn turn(&mut self, dir: u8) {
        if dir > 3 || self.queue.len() >= QUEUE {
            return;
        }
        let last = self.queue.last().copied().unwrap_or(self.dir);
        if dir == last || (dir + 2) % 4 == last {
            return;
        }
        self.queue.push(dir);
    }

    /// One step (1/60 s). Returns `false` once the game is over.
    pub fn step(&mut self) -> bool {
        if !self.alive {
            return false;
        }
        self.tick += 1;
        self.moved = false;
        self.ate = None;
        if self.timed && self.tick >= TIMED_TICKS {
            self.alive = false;
            self.death = 4;
            self.since_eat = self.tick - self.last_eat;
            return false;
        }
        if self.power.is_some_and(|p| self.tick >= p.until) {
            self.power = None;
        }
        self.golden = self.golden.saturating_sub(1);
        self.slow = self.slow.saturating_sub(1);
        self.countdown -= 1;
        if self.countdown > 0 {
            return true;
        }
        self.countdown = self.step_ticks + if self.slow > 0 { 4 } else { 0 };
        if !self.queue.is_empty() {
            self.dir = self.queue.remove(0);
        }
        let (dx, dy) = DIRS[self.dir as usize];
        let head = self.body[0];
        let mut next = (head.0 + dx, head.1 + dy);
        let outside = next.0 < 0 || next.1 < 0 || next.0 >= self.cols || next.1 >= self.rows;
        if outside && !self.params.walls_kill {
            next = (next.0.rem_euclid(self.cols), next.1.rem_euclid(self.rows));
        }
        // The tail leaves its cell this move (unless growing).
        let tail_moves = self.grow == 0;
        let hits_body = self.body.iter().take(self.body.len() - usize::from(tail_moves)).any(|&c| c == next);
        if outside && self.params.walls_kill || hits_body || self.rocks.contains(&next) {
            if self.shield {
                // The shield takes the hit: the fox stops for this move.
                self.shield = false;
                self.queue.clear();
                return true;
            }
            self.alive = false;
            self.death = if hits_body { 2 } else if self.rocks.contains(&next) { 3 } else { 1 };
            self.since_eat = self.tick - self.last_eat;
            return false;
        }
        self.body.push_front(next);
        if self.grow > 0 {
            self.grow -= 1;
        } else {
            self.body.pop_back();
        }
        self.moved = true;
        if next == self.food.cell {
            let treat = self.food.treat;
            self.streak = if self.tick - self.last_eat < 60 * 6 { self.streak + 1 } else { 0 };
            self.last_eat = self.tick;
            self.eat_ticks.push_back(self.tick);
            while self.eat_ticks.front().is_some_and(|&t| self.tick - t >= 3600) {
                self.eat_ticks.pop_front();
            }
            self.best_minute = self.best_minute.max(self.eat_ticks.len() as i64);
            self.score += treat.points() * if self.golden > 0 { 2 } else { 1 };
            self.eaten += 1;
            self.grow += 1;
            self.ate = Some(treat);
            if self.params.speedup_every > 0 && self.eaten % i64::from(self.params.speedup_every) == 0 {
                self.step_ticks = (self.step_ticks - 1).max(self.params.min_step_ticks);
            }
            self.food = self.place(None);
            if self.power.is_none() && self.eaten % 5 == 0 {
                let kind = match self.rng.below(4) {
                    0 => Treat::Golden,
                    1 => Treat::Slow,
                    2 => Treat::Shield,
                    _ => Treat::Shorten,
                };
                self.power = Some(self.place(Some(kind)));
            }
        } else if let Some(p) = self.power.filter(|p| p.cell == next) {
            self.power = None;
            self.ate = Some(p.treat);
            match p.treat {
                Treat::Golden => {
                    self.golden = 600;
                    self.goldens_eaten += 1;
                }
                Treat::Slow => self.slow = 480,
                Treat::Shield => self.shield = true,
                Treat::Shorten => {
                    let keep = (self.body.len() as i64 - 3).max(3) as usize;
                    self.body.truncate(keep);
                    self.grow = 0;
                }
                _ => {}
            }
        }
        self.max_length = self.max_length.max(self.body.len() as i64 + i64::from(self.grow));
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Replay {
    pub score: i64,
    pub ticks: u32,
    pub over: bool,
    pub eaten: i64,
    pub max_length: i64,
    pub goldens: i64,
    pub death: u8,
    pub since_eat: u32,
    pub best_minute: i64,
}

/// Replays a run: `turns` are `(step, direction)` pairs, steps
/// non-decreasing, given before that step is simulated.
pub fn replay(params: SnakeParams, cols: i32, rows: i32, timed: bool, seed: u32, turns: &[(u32, u8)], ticks: u32) -> Option<Replay> {
    if ticks > MAX_TICKS || !BOARDS.contains(&(cols, rows)) || turns.windows(2).any(|w| w[0].0 > w[1].0) || turns.iter().any(|t| t.1 > 3 || t.0 >= ticks.max(1)) {
        return None;
    }
    let mut s = Snake::new(params, cols, rows, timed, seed);
    let mut i = 0;
    for t in 0..ticks {
        while i < turns.len() && turns[i].0 == t {
            s.turn(turns[i].1);
            i += 1;
        }
        if !s.step() {
            break;
        }
    }
    Some(Replay { score: s.score, ticks: s.tick, over: !s.alive, eaten: s.eaten, max_length: s.max_length, goldens: s.goldens_eaten, death: s.death, since_eat: s.since_eat, best_minute: s.best_minute })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(d: &str, m: &str) -> SnakeParams {
        params(d, m).unwrap()
    }

    #[test]
    fn walls_kill_or_wrap() {
        let mut s = Snake::new(p("normal", "classic"), 20, 20, false, 1);
        let mut t = 0;
        while s.step() {
            t += 1;
            assert!(t < 10_000);
        }
        assert!(!s.alive, "hits the right wall");
        let mut s = Snake::new(p("easy", "classic"), 20, 20, false, 1);
        for _ in 0..2000 {
            assert!(s.step(), "easy wraps around");
        }
    }

    #[test]
    fn reversing_is_ignored_and_turns_are_buffered() {
        let mut s = Snake::new(p("normal", "classic"), 20, 20, false, 1);
        s.turn(3); // left while going right: ignored
        assert!(s.queue.is_empty());
        s.turn(0);
        s.turn(3);
        assert_eq!(s.queue, vec![0, 3], "up then left both kept (no lost turn)");
        for _ in 0..16 {
            s.step();
        }
        assert_eq!(s.dir, 3);
    }

    #[test]
    fn eating_grows_and_scores() {
        let mut s = Snake::new(p("easy", "nowalls"), 20, 20, false, 3);
        // Drive the fox to the food greedily.
        for _ in 0..60 * 120 {
            let (hx, hy) = s.body[0];
            let (fx, fy) = s.food.cell;
            let want = if fx > hx { 1 } else if fx < hx { 3 } else if fy > hy { 2 } else { 0 };
            s.turn(want);
            if !s.step() {
                break;
            }
        }
        assert!(s.eaten >= 5, "ate {}", s.eaten);
        assert!(s.score >= s.eaten);
        assert!(s.max_length >= 3 + s.eaten.min(5));
    }

    #[test]
    fn self_collision_ends_the_game() {
        let mut s = Snake::new(p("normal", "classic"), 20, 20, false, 1);
        s.body = [(10, 10), (9, 10), (9, 11), (10, 11), (11, 11)].into_iter().collect();
        s.dir = 1;
        s.turn(2); // down into its own body
        for _ in 0..10 {
            s.step();
        }
        assert!(!s.alive);
    }

    #[test]
    fn shield_takes_one_hit() {
        let mut s = Snake::new(p("normal", "classic"), 20, 20, false, 1);
        s.shield = true;
        s.body = [(19, 5), (18, 5), (17, 5)].into_iter().collect();
        for _ in 0..8 {
            s.step();
        }
        assert!(s.alive && !s.shield);
    }

    #[test]
    fn rocks_only_with_obstacles_and_never_on_the_start_row() {
        assert!(Snake::new(p("normal", "classic"), 24, 16, false, 2).rocks.is_empty());
        let s = Snake::new(p("normal", "obstacles"), 24, 16, false, 2);
        assert!(!s.rocks.is_empty());
        assert!(s.rocks.iter().all(|r| (r.1 - 8).abs() > 1));
    }

    #[test]
    fn marathon_speeds_up() {
        let mut s = Snake::new(p("normal", "marathon"), 20, 20, false, 4);
        s.params.walls_kill = false;
        let start = s.step_ticks;
        for _ in 0..60 * 240 {
            let (hx, hy) = s.body[0];
            let (fx, fy) = s.food.cell;
            s.turn(if fx > hx { 1 } else if fx < hx { 3 } else if fy > hy { 2 } else { 0 });
            if !s.step() {
                break;
            }
        }
        assert!(s.step_ticks < start);
    }

    #[test]
    fn timed_mode_ends_after_three_minutes() {
        let mut s = Snake::new(p("easy", "timed"), 20, 20, true, 1);
        let mut t = 0;
        while s.step() {
            t += 1;
        }
        assert_eq!(t + 1, TIMED_TICKS);
    }

    #[test]
    fn replay_matches_and_refuses_nonsense() {
        let pp = p("hard", "obstacles");
        let mut s = Snake::new(pp, 24, 16, false, 11);
        let mut turns = Vec::new();
        for t in 0..60 * 60 {
            let (hx, hy) = s.body[0];
            let (fx, fy) = s.food.cell;
            let want = if fx > hx { 1 } else if fx < hx { 3 } else if fy > hy { 2 } else { 0 };
            if t % 7 == 0 {
                turns.push((t, want));
                s.turn(want);
            }
            if !s.step() {
                break;
            }
        }
        let r = replay(pp, 24, 16, false, 11, &turns, s.tick).unwrap();
        assert_eq!((r.score, r.ticks, r.over), (s.score, s.tick, !s.alive));
        assert!(replay(pp, 23, 16, false, 11, &turns, 10).is_none(), "unknown board");
        assert!(replay(pp, 24, 16, false, 11, &[(5, 1), (3, 2)], 10).is_none(), "unordered");
    }
}
