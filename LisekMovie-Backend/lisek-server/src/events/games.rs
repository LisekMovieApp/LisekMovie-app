//! Records and rare achievements of the games. Only scores the server
//! verified reach the queue (the trigger's condition), and nothing here
//! says what a frame of Lisie Oko shows: numbers only.

use std::collections::HashMap;

use chrono::{TimeDelta, Utc};
use lisek_db::DbError;
use lisek_db::events::{self as db, NewEvent, Raw, ScoreFacts};
use lisek_games::achievements::{Tier, find};
use lisek_notifications::{Lang, i18n, kinds};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Round, span};

fn game_event(kind: &'static str, payload: Value) -> NewEvent {
    NewEvent { kind, library_id: None, item_id: None, titled: false, age_rating: None, unrated: false, payload }
}

type Board = (String, String, String);

pub async fn scores(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    if rows.is_empty() {
        return Ok(());
    }
    let id_of = |r: &Raw| r.detail["score"].as_str().and_then(|v| Uuid::parse_str(v).ok());
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| id_of(r)).collect();
    let facts: HashMap<Uuid, ScoreFacts> = db::scores(round.tx, &ids).await?.into_iter().map(|s| (s.id, s)).collect();
    let mut boards: Vec<(Board, Vec<(&Raw, &ScoreFacts)>)> = Vec::new();
    for r in rows {
        // Removed meanwhile, or a game that is switched off.
        let Some(s) = id_of(r).and_then(|id| facts.get(&id)) else {
            round.done.push(r.id);
            continue;
        };
        let board = (s.game.clone(), s.difficulty.clone(), s.mode.clone());
        match boards.iter_mut().find(|(b, _)| *b == board) {
            Some((_, list)) => list.push((r, s)),
            None => boards.push((board, vec![(r, s)])),
        }
    }
    let daily: Vec<(&Raw, &ScoreFacts)> = boards.iter().filter(|(b, _)| b.0 == lisek_games::EYE && b.2 == "daily").flat_map(|(_, l)| l.iter().copied()).collect();
    for (r, s) in &daily {
        // Once per score, while its row waits for the records below.
        let key = format!("perfect:{}", s.id);
        if s.correct.is_some_and(|c| Some(c) == s.total && c > 0) && r.item_id.is_none() && !round.unseen(vec![key.clone()]).await?.is_empty() {
            round.seen.insert(key);
            round.out.push(game_event(
                kinds::DAILY_PERFECT,
                json!({"game": s.game, "correct": s.correct, "total": s.total, "score": s.score, "private": {"player": s.user_id, "skip_hidden": true}}),
            ));
        }
    }
    for (board, list) in boards {
        record(round, &board, &list).await?;
    }
    if !daily.is_empty() {
        leader(round).await?;
    }
    Ok(())
}

/// The best of the waiting scores of one board against what stood before
/// them: at most one event, however many times the record fell in a row.
async fn record(round: &mut Round<'_>, board: &Board, list: &[(&Raw, &ScoreFacts)]) -> Result<(), DbError> {
    let rows: Vec<&Raw> = list.iter().map(|(r, _)| *r).collect();
    let Some((first, last)) = span(&rows) else { return Ok(()) };
    // Practice has no end and no common board.
    if board.0 == lisek_games::EYE && board.2 == "training" {
        round.finish(&rows);
        return Ok(());
    }
    let name = (board.0.as_str(), board.1.as_str(), board.2.as_str());
    let Some(best) = list.iter().map(|(_, s)| *s).max_by_key(|s| (s.score, std::cmp::Reverse(s.achieved_at))) else { return Ok(()) };
    let ids: Vec<Uuid> = list.iter().map(|(_, s)| s.id).collect();
    let started = list.iter().map(|(_, s)| s.achieved_at).min().unwrap_or(best.achieved_at);
    let settings = round.settings.clone();
    let mut found: Option<(&str, Option<(i32, Uuid)>)> = None;
    for period in ["all", "week", "today"] {
        if !settings.record_periods.iter().any(|p| p == period) || found.is_some() {
            continue;
        }
        let since = match period {
            "all" => None,
            "week" => Some(started - TimeDelta::days(7)),
            _ => Some(db::local_day(round.tx, started, &round.timezone).await?.1),
        };
        let previous = db::best_before(round.tx, name, since, started, &ids).await?;
        let breaks = match previous {
            Some((score, _)) => best.score >= score.saturating_add(settings.record_min_gain.max(1)),
            // The first score of a day or a week is no record of it.
            None => period == "all" && settings.announce_first_record,
        };
        if breaks && best.score >= settings.record_min_score {
            found = Some((period, previous));
        }
    }
    // What is left after a reset is beaten quickly: no news until the old
    // height is reached again (for a week).
    if found.is_some() && db::best_removed(round.tx, name, round.now).await?.is_some_and(|old| best.score <= old) {
        found = None;
    }
    let Some((period, previous)) = found else {
        round.finish(&rows);
        return Ok(());
    };
    // Still being beaten, or this board had its news a moment ago.
    let merge = TimeDelta::seconds(i64::from(settings.record_merge_seconds));
    if round.now - last < merge && round.now - first < merge * 4 {
        return Ok(());
    }
    let key = format!("record:{}:{}:{}", board.0, board.1, board.2);
    let cooldown = TimeDelta::seconds(i64::from(settings.record_cooldown_seconds));
    if db::state(&mut *round.tx, &key).await?.is_some_and(|(_, at)| round.now - at < cooldown) {
        return Ok(());
    }
    round.finish(&rows);
    db::set_state(&mut *round.tx, &key, &json!({ "score": best.score })).await?;
    round.out.push(game_event(
        kinds::RECORD_BROKEN,
        json!({
            "game": board.0,
            "difficulty": board.1,
            "mode": board.2,
            "period": period,
            "score": best.score,
            "previous_score": previous.map(|p| p.0),
            "first": previous.is_none(),
            "achieved_at": best.achieved_at,
            "private": {"player": best.user_id, "previous_player": previous.map(|p| p.1)},
        }),
    ));
    Ok(())
}

/// Who leads today's set of Lisie Oko, when that changes and there is
/// somebody to lead.
async fn leader(round: &mut Round<'_>) -> Result<(), DbError> {
    let (day, midnight) = db::local_day(round.tx, round.now, &round.timezone).await?;
    let top = db::leaders(round.tx, lisek_games::EYE, "daily", midnight).await?;
    let [(player, score), (_, second)] = top.as_slice() else { return Ok(()) };
    if score <= second {
        return Ok(());
    }
    let key = format!("leader:{day}");
    let before = db::state(&mut *round.tx, &key).await?;
    if before.as_ref().is_some_and(|(v, _)| v["player"] == json!(player)) {
        return Ok(());
    }
    db::set_state(&mut *round.tx, &key, &json!({ "player": player })).await?;
    round.out.push(game_event(kinds::DAILY_LEADER, json!({"game": lisek_games::EYE, "day": day, "score": score, "private": {"player": player, "skip_hidden": true}})));
    Ok(())
}

/// Legendary achievements, and those almost nobody has. Players who hide
/// from the leaderboards are left out.
pub async fn achievements(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    if rows.is_empty() {
        return Ok(());
    }
    round.finish(rows);
    let (players, held) = lisek_db::games::achievement_holders_in(&mut *round.tx).await?;
    for r in rows {
        let (Some(key), Some(user)) = (r.detail["achievement"].as_str(), r.detail["user"].as_str()) else { continue };
        let Some(def) = find(key) else { continue };
        let rarity = (players >= crate::achievements::MIN_SAMPLE).then(|| {
            let n = held.iter().find(|(k, _)| k == key).map_or(0, |h| h.1);
            (n as f64 * 1000.0 / players.max(1) as f64).round() / 10.0
        });
        let rare = def.tier == Tier::Legendary || rarity.is_some_and(|r| r <= f64::from(round.settings.rare_percent));
        // One per player, even when an achievement is taken away and earned again.
        let once = format!("achievement:{user}:{key}");
        if !rare || round.unseen(vec![once.clone()]).await?.is_empty() {
            continue;
        }
        round.seen.insert(once);
        let open = !def.secret;
        round.out.push(game_event(
            kinds::ACHIEVEMENT_RARE,
            json!({
                "achievement": open.then_some(key),
                "name_pl": if open { i18n::achievement(Lang::Pl, key) } else { None },
                "name_en": if open { i18n::achievement(Lang::En, key) } else { None },
                "secret": def.secret,
                "game": def.game,
                "tier": crate::bot::tier_name(def.tier),
                "rarity": rarity,
                "unlocked_at": Utc::now().min(r.created_at),
                "private": {"player": user, "skip_hidden": true},
            }),
        ));
    }
    Ok(())
}
