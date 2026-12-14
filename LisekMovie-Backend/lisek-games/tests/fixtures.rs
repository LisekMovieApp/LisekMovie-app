//! Shared replays (`fixtures/replays.json`): the browser's simulation
//! (`lib/games/*/sim.ts`, `replays.spec.ts`) must reach the same scores as
//! this one. `LISEK_WRITE_FIXTURES=1 cargo test -p lisek-games --test fixtures`
//! writes the file again after a deliberate change of the rules.

use lisek_games::flappy::{self, FP, Flappy};
use lisek_games::snake::{self, Snake};
use serde_json::{Value, json};

fn flappy_case(difficulty: &str, extended: bool, seed: u32) -> Value {
    let params = flappy::params(difficulty).unwrap();
    let mut g = Flappy::new(params, extended, seed);
    let mut flaps = Vec::new();
    for t in 0..60 * 40 {
        // A plain bot with some noise: flaps below the next opening.
        let next = g.obstacles.iter().find(|o| o.x + flappy::OBSTACLE_WIDTH >= flappy::FOX_X - flappy::FOX_HALF_W);
        let target = next.map_or(300 * FP, |o| o.center + 15 * FP);
        let f = g.y > target && g.vy > -500 && !(t * 7 + seed).is_multiple_of(11);
        if f {
            flaps.push(t);
        }
        if !g.step(f) {
            break;
        }
    }
    json!({"game": "flappy-fox", "difficulty": difficulty, "extended": extended, "params": params, "seed": seed,
           "flaps": flaps, "ticks": g.tick, "expect": {"score": g.score, "ticks": g.tick, "crashed": !g.alive}})
}

fn snake_case(difficulty: &str, mode: &str, board: (i32, i32), seed: u32) -> Value {
    let params = snake::params(difficulty, mode).unwrap();
    let timed = mode == "timed";
    let mut s = Snake::new(params, board.0, board.1, timed, seed);
    let mut turns = Vec::new();
    for t in 0..60 * 90 {
        if t % 5 == 0 {
            let (hx, hy) = s.body[0];
            let (fx, fy) = s.food.cell;
            let want = if (t / 5 + seed).is_multiple_of(9) { ((t / 5) % 4) as u8 } else if fx > hx { 1 } else if fx < hx { 3 } else if fy > hy { 2 } else { 0 };
            turns.push((t, want));
            s.turn(want);
        }
        if !s.step() {
            break;
        }
    }
    json!({"game": "dlugi-lis", "difficulty": difficulty, "mode": mode, "params": params, "cols": board.0, "rows": board.1,
           "timed": timed, "seed": seed, "turns": turns, "ticks": s.tick,
           "expect": {"score": s.score, "ticks": s.tick, "over": !s.alive}})
}

fn cases() -> Value {
    let mut out = Vec::new();
    for (i, d) in flappy::DIFFICULTIES.iter().enumerate() {
        out.push(flappy_case(d, false, 11 + i as u32));
        out.push(flappy_case(d, true, 101 + i as u32));
    }
    for (i, d) in snake::DIFFICULTIES.iter().enumerate() {
        for (j, m) in snake::MODES.iter().enumerate() {
            out.push(snake_case(d, m, snake::BOARDS[(i + j) % snake::BOARDS.len()], 7 + (i * 10 + j) as u32));
        }
    }
    Value::Array(out)
}

#[test]
fn replays_match_the_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/replays.json");
    let fresh = cases();
    if std::env::var("LISEK_WRITE_FIXTURES").is_ok() {
        std::fs::write(path, serde_json::to_string_pretty(&fresh).unwrap()).unwrap();
    }
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("fixtures/replays.json")).unwrap();
    assert_eq!(saved, fresh, "the rules changed: rewrite the fixtures on purpose and check the browser side");
    // Some runs score, some crash: the fixtures exercise the rules.
    let arr = fresh.as_array().unwrap();
    assert!(arr.iter().any(|c| c["expect"]["score"].as_i64().unwrap() > 5));
    for c in arr {
        let expect = &c["expect"];
        if c["game"] == "flappy-fox" {
            let flaps: Vec<u32> = serde_json::from_value(c["flaps"].clone()).unwrap();
            let r = flappy::replay(serde_json::from_value(c["params"].clone()).unwrap(), c["extended"].as_bool().unwrap(), c["seed"].as_u64().unwrap() as u32, &flaps, c["ticks"].as_u64().unwrap() as u32).unwrap();
            assert_eq!(r.score, expect["score"].as_i64().unwrap());
        } else {
            let turns: Vec<(u32, u8)> = serde_json::from_value(c["turns"].clone()).unwrap();
            let r = snake::replay(serde_json::from_value(c["params"].clone()).unwrap(), c["cols"].as_i64().unwrap() as i32, c["rows"].as_i64().unwrap() as i32, c["timed"].as_bool().unwrap(), c["seed"].as_u64().unwrap() as u32, &turns, c["ticks"].as_u64().unwrap() as u32).unwrap();
            assert_eq!(r.score, expect["score"].as_i64().unwrap());
        }
    }
}
