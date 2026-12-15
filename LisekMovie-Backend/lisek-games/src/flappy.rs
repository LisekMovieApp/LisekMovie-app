//! Flappy Fox: the simulation, in integers, step by step (60 steps a
//! second). The browser runs the very same rules (`lib/games/flappy/sim.ts`)
//! and sends the steps on which the player flapped; the server replays them
//! here and accepts the score only when it comes out the same.
//!
//! Units: world pixels times [`FP`] (fixed point). The world is 600 px
//! high; the fox flies at x = 180 px; obstacles come from the right.

use serde::{Deserialize, Serialize};

use crate::rng::{Rng, triangle};

pub const FP: i64 = 256;
pub const WORLD_HEIGHT: i64 = 600 * FP;
pub const GROUND: i64 = 560 * FP;
pub const FOX_X: i64 = 180 * FP;
pub const FOX_HALF_W: i64 = 17 * FP;
pub const FOX_HALF_H: i64 = 13 * FP;
pub const OBSTACLE_WIDTH: i64 = 72 * FP;
/// New obstacles appear this far to the right of the fox (wider than any screen).
pub const SPAWN_AHEAD: i64 = 1500 * FP;
pub const FIRST_OBSTACLE: i64 = 620 * FP;
pub const COIN_RADIUS: i64 = 14 * FP;
/// Longest run the server replays: 30 minutes.
pub const MAX_TICKS: u32 = 60 * 60 * 30;

/// One difficulty. Distances in world pixels, speeds per step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct FlappyParams {
    /// Gravity, px/step² × FP.
    pub gravity: i64,
    /// Upward speed after a flap, px/step × FP (negative is up).
    pub flap: i64,
    pub max_fall: i64,
    /// Scroll speed, px/step × FP; grows by `speed_step` per obstacle up to `speed_max`.
    pub speed: i64,
    pub speed_step: i64,
    pub speed_max: i64,
    /// Height of the opening, px.
    pub gap: i64,
    /// Distance between obstacles, px.
    pub spacing: i64,
    /// Largest jump of the opening's centre between two obstacles, px.
    pub max_shift: i64,
    /// Moving obstacles: amplitude range (px) and period range (steps); 0 = still.
    pub move_amp_min: i64,
    pub move_amp_max: i64,
    pub move_period_min: i64,
    pub move_period_max: i64,
    /// Wind: gravity varies by ± this percent over `wind_period` steps.
    pub wind_percent: i64,
    pub wind_period: i64,
}

pub const DIFFICULTIES: [&str; 4] = ["easy", "normal", "hard", "nightmare"];
pub const MODES: [&str; 2] = ["classic", "extended"];

/// All difficulty parameters in one place.
pub fn params(difficulty: &str) -> Option<FlappyParams> {
    let base = FlappyParams {
        gravity: 112,
        flap: -2000,
        max_fall: 3000,
        speed: 900,
        speed_step: 4,
        speed_max: 1150,
        gap: 175,
        spacing: 290,
        max_shift: 170,
        move_amp_min: 0,
        move_amp_max: 0,
        move_period_min: 0,
        move_period_max: 0,
        wind_percent: 0,
        wind_period: 0,
    };
    Some(match difficulty {
        "easy" => FlappyParams { speed: 760, speed_step: 3, speed_max: 950, gap: 215, spacing: 320, max_shift: 150, gravity: 100, ..base },
        "normal" => base,
        "hard" => FlappyParams {
            speed: 980,
            speed_max: 1220,
            gap: 170,
            move_amp_min: 25,
            move_amp_max: 65,
            move_period_min: 150,
            move_period_max: 260,
            ..base
        },
        "nightmare" => FlappyParams {
            speed: 1080,
            speed_step: 5,
            speed_max: 1350,
            gap: 150,
            spacing: 280,
            max_shift: 150,
            move_amp_min: 35,
            move_amp_max: 80,
            move_period_min: 130,
            move_period_max: 220,
            wind_percent: 25,
            wind_period: 540,
            ..base
        },
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum PowerKind {
    Shield,
    Slow,
    Magnet,
}

#[derive(Debug, Clone, Serialize)]
pub struct Obstacle {
    pub x: i64,
    /// Centre of the opening at rest, px × FP.
    pub base: i64,
    pub amp: i64,
    pub period: i64,
    pub phase: i64,
    /// Opening centre now.
    pub center: i64,
    pub passed: bool,
    /// Look (0..7): the renderer's choice of trunk, stalactite, lanterns…
    pub style: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Pickup {
    pub x: i64,
    pub y: i64,
    /// `None`: a coin (feather).
    pub power: Option<PowerKind>,
    pub taken: bool,
}

/// The whole state; `prev_*` are for the renderer's interpolation.
#[derive(Debug, Clone, Serialize)]
pub struct Flappy {
    pub params: FlappyParams,
    pub extended: bool,
    rng: Rng,
    pub tick: u32,
    pub y: i64,
    pub vy: i64,
    pub prev_y: i64,
    pub speed: i64,
    pub obstacles: Vec<Obstacle>,
    pub pickups: Vec<Pickup>,
    pub score: i64,
    pub passed: i64,
    pub coins: i64,
    pub combo: i64,
    pub best_combo: i64,
    pub powerups: i64,
    /// Faza 40: obstacles passed close to an edge (achievements only).
    pub near: i64,
    pub shield: bool,
    /// Steps left of invulnerability (after the shield breaks), slow motion, magnet.
    pub grace: i64,
    pub slow: i64,
    pub magnet: i64,
    pub alive: bool,
    /// Distance scrolled, px × FP (the renderer's parallax).
    pub distance: i64,
    obstacles_made: i64,
}

impl Flappy {
    pub fn new(params: FlappyParams, extended: bool, seed: u32) -> Self {
        let mut game = Flappy {
            params,
            extended,
            rng: Rng::new(seed),
            tick: 0,
            y: 300 * FP,
            vy: 0,
            prev_y: 300 * FP,
            speed: params.speed,
            obstacles: Vec::with_capacity(16),
            pickups: Vec::with_capacity(16),
            score: 0,
            passed: 0,
            coins: 0,
            combo: 0,
            best_combo: 0,
            powerups: 0,
            near: 0,
            shield: false,
            grace: 0,
            slow: 0,
            magnet: 0,
            alive: true,
            distance: 0,
            obstacles_made: 0,
        };
        game.spawn(FIRST_OBSTACLE);
        while game.obstacles.last().is_some_and(|o| o.x < FOX_X + SPAWN_AHEAD) {
            let x = game.obstacles.last().map_or(FIRST_OBSTACLE, |o| o.x) + params.spacing * FP;
            game.spawn(x);
        }
        game
    }

    fn spawn(&mut self, x: i64) {
        let p = self.params;
        let half = p.gap * FP / 2;
        let amp = if p.move_amp_max > 0 { self.rng.range(p.move_amp_min, p.move_amp_max) * FP } else { 0 };
        // The opening (with its movement) always stays inside the playfield.
        let lo = 70 * FP + half + amp;
        let hi = GROUND - 50 * FP - half - amp;
        let previous = self.obstacles.last().map_or(300 * FP, |o| o.base);
        let shift = p.max_shift * FP;
        let lo2 = lo.max(previous - shift);
        let hi2 = hi.min(previous + shift).max(lo2);
        let base = self.rng.range(lo2 / FP, hi2 / FP) * FP;
        let period = if amp > 0 { self.rng.range(p.move_period_min, p.move_period_max) } else { 0 };
        let phase = if period > 0 { self.rng.range(0, period - 1) } else { 0 };
        let style = self.rng.below(8);
        self.obstacles.push(Obstacle { x, base, amp, period, phase, center: base, passed: false, style });
        self.obstacles_made += 1;
        if self.extended && self.obstacles_made > 1 {
            // Between this obstacle and the previous one: a feather, sometimes a power-up.
            let mid = x - p.spacing * FP / 2 + OBSTACLE_WIDTH / 2;
            let y = (previous + base) / 2 + self.rng.range(-40, 40) * FP;
            let power = if self.obstacles_made % 7 == 0 {
                Some(match self.rng.below(3) {
                    0 => PowerKind::Shield,
                    1 => PowerKind::Slow,
                    _ => PowerKind::Magnet,
                })
            } else {
                None
            };
            if power.is_some() || self.rng.chance(55) {
                self.pickups.push(Pickup { x: mid, y: y.clamp(60 * FP, GROUND - 60 * FP), power, taken: false });
            }
        }
    }

    /// One step. Returns `false` once the fox has crashed.
    pub fn step(&mut self, flap: bool) -> bool {
        if !self.alive {
            return false;
        }
        let p = self.params;
        self.tick += 1;
        self.prev_y = self.y;
        if flap {
            self.vy = p.flap;
        }
        let mut gravity = p.gravity;
        if p.wind_percent > 0 && p.wind_period > 0 {
            gravity += p.gravity * triangle(i64::from(self.tick), p.wind_period, p.wind_percent) / 100;
        }
        self.vy = (self.vy + gravity).min(p.max_fall);
        self.y += self.vy;
        if self.y < FOX_HALF_H {
            self.y = FOX_HALF_H;
            self.vy = self.vy.max(0);
        }
        let speed = if self.slow > 0 { self.speed * 6 / 10 } else { self.speed };
        self.distance += speed;
        self.slow = (self.slow - 1).max(0);
        self.magnet = (self.magnet - 1).max(0);
        self.grace = (self.grace - 1).max(0);

        for o in &mut self.obstacles {
            o.x -= speed;
            o.center = o.base + triangle(i64::from(self.tick) + o.phase, o.period, o.amp);
        }
        for c in &mut self.pickups {
            c.x -= speed;
            if self.magnet > 0 && !c.taken && c.power.is_none() && (c.x - FOX_X).abs() < 160 * FP {
                c.y += (self.y - c.y) / 6;
                c.x += (FOX_X - c.x) / 6;
            }
        }

        // Passing an obstacle: a point; close to an edge: combo.
        let half_gap = p.gap * FP / 2;
        for i in 0..self.obstacles.len() {
            let o = &self.obstacles[i];
            if !o.passed && o.x + OBSTACLE_WIDTH < FOX_X - FOX_HALF_W {
                let near = (self.y - (o.center - half_gap)).abs().min((o.center + half_gap - self.y).abs()) < 34 * FP;
                self.obstacles[i].passed = true;
                self.passed += 1;
                if near {
                    self.near += 1;
                }
                self.score += 1;
                if self.extended {
                    if near {
                        self.combo += 1;
                        self.best_combo = self.best_combo.max(self.combo);
                        self.score += self.combo.min(5);
                    } else {
                        self.combo = 0;
                    }
                }
                self.speed = (self.speed + p.speed_step).min(p.speed_max);
            }
        }

        // Pickups.
        for c in &mut self.pickups {
            if !c.taken && (c.x - FOX_X).abs() < FOX_HALF_W + COIN_RADIUS && (c.y - self.y).abs() < FOX_HALF_H + COIN_RADIUS {
                c.taken = true;
                match c.power {
                    None => {
                        self.coins += 1;
                        self.score += 1;
                    }
                    Some(PowerKind::Shield) => {
                        self.shield = true;
                        self.powerups += 1;
                    }
                    Some(PowerKind::Slow) => {
                        self.slow = 300;
                        self.powerups += 1;
                    }
                    Some(PowerKind::Magnet) => {
                        self.magnet = 420;
                        self.powerups += 1;
                    }
                }
            }
        }

        // Crashes.
        let mut hit = self.y + FOX_HALF_H >= GROUND;
        for o in &self.obstacles {
            if o.x < FOX_X + FOX_HALF_W && o.x + OBSTACLE_WIDTH > FOX_X - FOX_HALF_W {
                let top = o.center - half_gap;
                let bottom = o.center + half_gap;
                if self.y - FOX_HALF_H < top || self.y + FOX_HALF_H > bottom {
                    hit = true;
                }
            }
        }
        if hit && self.grace == 0 {
            if self.shield && self.y + FOX_HALF_H < GROUND {
                self.shield = false;
                self.grace = 75;
            } else {
                self.alive = false;
            }
        }
        if self.y + FOX_HALF_H >= GROUND {
            self.y = GROUND - FOX_HALF_H;
            self.alive = false;
        }

        // Recycle what left the screen, make what comes next.
        self.obstacles.retain(|o| o.x + OBSTACLE_WIDTH > -200 * FP);
        self.pickups.retain(|c| c.x > -200 * FP && !c.taken);
        while let Some(last) = self.obstacles.last().map(|o| o.x) {
            if last >= FOX_X + SPAWN_AHEAD {
                break;
            }
            self.spawn(last + p.spacing * FP);
        }
        self.alive
    }
}

/// What a finished run claims and what the replay found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Replay {
    pub score: i64,
    pub ticks: u32,
    pub crashed: bool,
    pub passed: i64,
    pub coins: i64,
    pub best_combo: i64,
    pub powerups: i64,
    pub near: i64,
}

/// Replays a run: `flaps` are the (strictly increasing) steps with a flap,
/// counted from 0; the run lasts `ticks` steps or until the crash.
pub fn replay(params: FlappyParams, extended: bool, seed: u32, flaps: &[u32], ticks: u32) -> Option<Replay> {
    if ticks > MAX_TICKS || flaps.windows(2).any(|w| w[0] >= w[1]) || flaps.last().is_some_and(|&t| t >= ticks.max(1)) {
        return None;
    }
    let mut game = Flappy::new(params, extended, seed);
    let mut next = 0;
    for t in 0..ticks {
        let flap = flaps.get(next) == Some(&t);
        if flap {
            next += 1;
        }
        if !game.step(flap) {
            break;
        }
    }
    Some(Replay {
        score: game.score,
        ticks: game.tick,
        crashed: !game.alive,
        passed: game.passed,
        coins: game.coins,
        best_combo: game.best_combo,
        powerups: game.powerups,
        near: game.near,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A "bot" that flaps whenever the fox is below the next opening's centre.
    fn bot(game: &Flappy) -> bool {
        let next = game.obstacles.iter().find(|o| o.x + OBSTACLE_WIDTH >= FOX_X - FOX_HALF_W);
        let target = next.map_or(300 * FP, |o| o.center + 20 * FP);
        game.y > target && game.vy > -600
    }

    /// Steps the simple bot survives from here (up to `horizon`).
    fn rollout(game: &Flappy, first: bool, horizon: u32) -> u32 {
        let mut g = game.clone();
        if !g.step(first) {
            return 0;
        }
        for t in 1..horizon {
            let f = bot(&g);
            if !g.step(f) {
                return t;
            }
        }
        horizon
    }

    /// A look-ahead bot: flaps when that survives longer than not flapping.
    fn smart(game: &Flappy) -> bool {
        let (yes, no) = (rollout(game, true, 70), rollout(game, false, 70));
        yes > no || (yes == no && bot(game))
    }

    fn play(difficulty: &str, extended: bool, seed: u32, max: u32) -> (Flappy, Vec<u32>) {
        let mut game = Flappy::new(params(difficulty).unwrap(), extended, seed);
        let mut flaps = Vec::new();
        for t in 0..max {
            let f = smart(&game);
            if f {
                flaps.push(t);
            }
            if !game.step(f) {
                break;
            }
        }
        (game, flaps)
    }

    #[test]
    fn falling_without_flapping_crashes_quickly() {
        let mut g = Flappy::new(params("normal").unwrap(), false, 1);
        let mut t = 0;
        while g.step(false) {
            t += 1;
        }
        assert!(t < 120, "crashes into the ground in under 2 s ({t})");
        assert_eq!(g.score, 0);
    }

    #[test]
    fn same_seed_same_world() {
        let a = Flappy::new(params("hard").unwrap(), true, 7);
        let b = Flappy::new(params("hard").unwrap(), true, 7);
        assert_eq!(a.obstacles.iter().map(|o| o.base).collect::<Vec<_>>(), b.obstacles.iter().map(|o| o.base).collect::<Vec<_>>());
        let c = Flappy::new(params("hard").unwrap(), true, 8);
        assert_ne!(a.obstacles.iter().map(|o| o.base).collect::<Vec<_>>(), c.obstacles.iter().map(|o| o.base).collect::<Vec<_>>());
    }

    #[test]
    fn openings_always_fit_the_playfield_even_when_moving() {
        for d in DIFFICULTIES {
            for seed in 0..40 {
                let p = params(d).unwrap();
                let mut g = Flappy::new(p, true, seed);
                for _ in 0..3000 {
                    for o in &g.obstacles {
                        assert!(o.center - p.gap * FP / 2 >= 60 * FP, "{d}: opening above the top");
                        assert!(o.center + p.gap * FP / 2 <= GROUND - 40 * FP, "{d}: opening in the ground");
                    }
                    g.step(bot(&g));
                    if !g.alive {
                        break;
                    }
                }
            }
        }
    }

    #[test]
    fn every_difficulty_is_passable_by_a_simple_bot() {
        for d in DIFFICULTIES {
            let best = (0..12).map(|s| play(d, false, s, 60 * 90).0.passed).max().unwrap();
            assert!(best >= 15, "{d}: a simple bot passes at least 15 obstacles (best {best})");
        }
    }

    #[test]
    fn moving_obstacles_move_only_from_hard() {
        assert!(Flappy::new(params("normal").unwrap(), false, 3).obstacles.iter().all(|o| o.amp == 0));
        assert!(Flappy::new(params("hard").unwrap(), false, 3).obstacles.iter().any(|o| o.amp > 0));
    }

    #[test]
    fn replay_matches_the_live_run() {
        for (d, ext) in [("easy", false), ("normal", true), ("hard", true), ("nightmare", true)] {
            let (game, flaps) = play(d, ext, 99, 60 * 60);
            let r = replay(params(d).unwrap(), ext, 99, &flaps, game.tick).unwrap();
            assert_eq!(r.score, game.score);
            assert_eq!(r.ticks, game.tick);
            assert_eq!(r.crashed, !game.alive);
        }
    }

    #[test]
    fn replay_refuses_nonsense() {
        let p = params("easy").unwrap();
        assert!(replay(p, false, 1, &[5, 5], 100).is_none());
        assert!(replay(p, false, 1, &[200], 100).is_none());
        assert!(replay(p, false, 1, &[], MAX_TICKS + 1).is_none());
    }

    #[test]
    fn extended_mode_has_feathers_and_power_ups() {
        let (game, _) = play("easy", true, 5, 60 * 120);
        assert!(game.coins > 0, "feathers collected");
        let g = Flappy::new(params("easy").unwrap(), false, 5);
        assert!(g.pickups.is_empty(), "classic mode has no pickups");
    }
}
