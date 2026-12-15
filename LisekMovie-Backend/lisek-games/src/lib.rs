//! Mini-games (Faza 38): the registry, the deterministic simulations the
//! server replays to verify a score, Lisie Oko's rules and the
//! achievements. Pure code, no I/O: tested without a browser or database.

pub mod achievements;
pub mod days;
pub mod eye;
pub mod flappy;
pub mod rng;
pub mod snake;

use serde::{Deserialize, Serialize};

pub const FLAPPY: &str = "flappy-fox";
pub const SNAKE: &str = "dlugi-lis";
pub const EYE: &str = "lisie-oko";
/// The registry: every game, in menu order.
pub const GAMES: [&str; 3] = [FLAPPY, SNAKE, EYE];
/// The key Faza 8 used for the first Flappy Fox concept.
pub const LEGACY_FLAPPY: &str = "flappy-bird";

pub fn canonical(key: &str) -> &str {
    if key == LEGACY_FLAPPY { FLAPPY } else { key }
}

pub fn difficulties(game: &str) -> &'static [&'static str] {
    match game {
        FLAPPY => &flappy::DIFFICULTIES,
        SNAKE => &snake::DIFFICULTIES,
        EYE => &eye::DIFFICULTIES,
        _ => &[],
    }
}

pub fn modes(game: &str) -> &'static [&'static str] {
    match game {
        FLAPPY => &flappy::MODES,
        SNAKE => &snake::MODES,
        EYE => &["daily", "training", "timed"],
        _ => &[],
    }
}

/// Faza 8 kept for old callers: a score is valid for a known game.
pub fn valid_score(key: &str, score: i32) -> bool {
    GAMES.contains(&canonical(key)) && (0..=100_000).contains(&score)
}

/// What a run of Flappy Fox or Długi Lis is played with (sent to the
/// browser when the run starts, stored with the ticket).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(tag = "game", rename_all = "kebab-case")]
pub enum RunParams {
    FlappyFox { params: flappy::FlappyParams, extended: bool },
    DlugiLis { params: snake::SnakeParams, cols: i32, rows: i32, timed: bool },
}

pub fn run_params(game: &str, difficulty: &str, mode: &str, board: Option<(i32, i32)>) -> Option<RunParams> {
    match game {
        FLAPPY => {
            if !flappy::MODES.contains(&mode) {
                return None;
            }
            Some(RunParams::FlappyFox { params: flappy::params(difficulty)?, extended: mode == "extended" })
        }
        SNAKE => {
            let (cols, rows) = board.unwrap_or((24, 16));
            if !snake::BOARDS.contains(&(cols, rows)) {
                return None;
            }
            Some(RunParams::DlugiLis { params: snake::params(difficulty, mode)?, cols, rows, timed: mode == "timed" })
        }
        _ => None,
    }
}

/// How a Długi Lis game ended (`meta.death`, Faza 40).
const DEATHS: [&str; 5] = ["", "wall", "body", "rock", "time"];

/// What the browser sends at the end of a run.
#[derive(Debug, Clone, Default, Deserialize, utoipa::ToSchema)]
pub struct RunInputs {
    /// Flappy Fox: steps with a flap.
    #[serde(default)]
    pub flaps: Vec<u32>,
    /// Długi Lis: `[step, direction]` pairs.
    #[serde(default)]
    pub turns: Vec<(u32, u8)>,
}

/// The replay's verdict and the facts kept with the score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verified {
    pub score: i64,
    pub ticks: u32,
    pub meta: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejected {
    /// The inputs are malformed or too long.
    Invalid,
    /// The replay does not give the claimed score or length.
    Mismatch,
    /// The game took less real time than the simulation needs.
    TooFast,
}

/// Replays a run and compares it with the claim. `elapsed_ms` is the real
/// time between the ticket and the result (a run cannot be played faster
/// than 60 steps a second, give or take 15%).
pub fn verify(params: &RunParams, seed: u32, inputs: &RunInputs, ticks: u32, claimed: i64, elapsed_ms: i64) -> Result<Verified, Rejected> {
    if inputs.flaps.len() > 60_000 || inputs.turns.len() > 60_000 {
        return Err(Rejected::Invalid);
    }
    let min_ms = i64::from(ticks) * 1000 / 60 * 85 / 100;
    if elapsed_ms + 1500 < min_ms {
        return Err(Rejected::TooFast);
    }
    match params {
        RunParams::FlappyFox { params, extended } => {
            let r = flappy::replay(*params, *extended, seed, &inputs.flaps, ticks).ok_or(Rejected::Invalid)?;
            if r.score != claimed || r.ticks != ticks {
                return Err(Rejected::Mismatch);
            }
            Ok(Verified {
                score: r.score,
                ticks: r.ticks,
                meta: serde_json::json!({"passed": r.passed, "feathers": r.coins, "combo": r.best_combo, "powerups": r.powerups, "crashed": r.crashed, "near": r.near}),
            })
        }
        RunParams::DlugiLis { params, cols, rows, timed } => {
            let r = snake::replay(*params, *cols, *rows, *timed, seed, &inputs.turns, ticks).ok_or(Rejected::Invalid)?;
            if r.score != claimed || r.ticks != ticks {
                return Err(Rejected::Mismatch);
            }
            Ok(Verified {
                score: r.score,
                ticks: r.ticks,
                meta: serde_json::json!({"eaten": r.eaten, "length": r.max_length, "goldens": r.goldens, "over": r.over, "death": DEATHS[usize::from(r.death.min(4))], "since_eat": r.since_eat, "per_minute": r.best_minute, "cells": cols * rows}),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry() {
        assert_eq!(canonical("flappy-bird"), FLAPPY);
        assert!(valid_score("flappy-bird", 10));
        assert!(!valid_score("unknown", 1));
        assert!(run_params(FLAPPY, "nightmare", "classic", None).is_some());
        assert!(run_params(FLAPPY, "impossible", "classic", None).is_none());
        assert!(run_params(SNAKE, "hard", "marathon", Some((16, 24))).is_some());
        assert!(run_params(SNAKE, "hard", "marathon", Some((99, 24))).is_none());
        assert!(run_params(EYE, "easy", "daily", None).is_none(), "Lisie Oko is played on the server");
    }

    #[test]
    fn verify_accepts_an_honest_run_and_refuses_a_faked_one() {
        let p = run_params(FLAPPY, "easy", "classic", None).unwrap();
        let RunParams::FlappyFox { params, extended } = p.clone() else { unreachable!() };
        let mut g = flappy::Flappy::new(params, extended, 5);
        let mut flaps = Vec::new();
        for t in 0..60 * 30 {
            let f = g.y > 300 * flappy::FP && g.vy > -600;
            if f {
                flaps.push(t);
            }
            if !g.step(f) {
                break;
            }
        }
        let inputs = RunInputs { flaps, turns: vec![] };
        let ms = i64::from(g.tick) * 1000 / 60;
        assert!(verify(&p, 5, &inputs, g.tick, g.score, ms).is_ok());
        assert_eq!(verify(&p, 5, &inputs, g.tick, g.score + 50, ms), Err(Rejected::Mismatch));
        assert!(g.tick > 200, "the bot flies a while");
        assert_eq!(verify(&p, 5, &inputs, g.tick, g.score, 100), Err(Rejected::TooFast));
    }
}
