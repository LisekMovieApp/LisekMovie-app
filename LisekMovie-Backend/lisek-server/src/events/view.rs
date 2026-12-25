//! What a key or a notification target may see of an event. The stored
//! payload holds everything the server knows; this is the one place that
//! takes things out: other libraries, titles above the age limit (from the
//! counts of a summary too), file paths, the ids of players.

use std::collections::{HashMap, HashSet};

use lisek_db::access::Restrictions;
use lisek_db::events::Event;
use lisek_db::{DbError, PgPool};
use lisek_notifications::kinds;
use serde_json::{Value, json};
use uuid::Uuid;

/// Whose view it is.
#[derive(Debug, Clone)]
pub struct Eyes {
    pub access: Restrictions,
    pub paths: bool,
}

impl Eyes {
    fn sees_age(&self, age: Option<i32>, unrated: bool) -> bool {
        let Some(limit) = self.access.max_age_rating else { return true };
        !(unrated && self.access.block_unrated) && age.is_none_or(|a| a <= limit)
    }

    /// Everything of the catalogue: also what belongs to no title.
    fn sees_all(&self) -> bool {
        self.access.browses_everything()
    }
}

/// How players are named: `None` for one who hides or is gone.
#[derive(Debug, Default)]
pub struct Names {
    players: HashMap<Uuid, (String, bool)>,
    anonymize: bool,
}

impl Names {
    /// The names of every player in `events`.
    pub async fn load(pool: &PgPool, events: &[Event]) -> Result<Names, DbError> {
        let ids: HashSet<Uuid> = events
            .iter()
            .flat_map(|e| std::iter::once(&e.payload).chain(e.payload["records"].as_array().into_iter().flatten()))
            .filter_map(|v| v.get("private"))
            .flat_map(|p| [p.get("player"), p.get("previous_player")])
            .flatten()
            .filter_map(|v| Uuid::parse_str(v.as_str()?).ok())
            .collect();
        if ids.is_empty() {
            return Ok(Names::default());
        }
        let anonymize = lisek_db::analytics::settings::get(pool).await.map(|s| s.anonymize).unwrap_or(true);
        Ok(Names { players: lisek_db::events::players(pool, &ids.into_iter().collect::<Vec<_>>()).await?, anonymize })
    }

    fn of(&self, id: &Value) -> Option<String> {
        let id = Uuid::parse_str(id.as_str()?).ok()?;
        let (name, hidden) = self.players.get(&id)?;
        match (hidden, self.anonymize) {
            (true, _) => None,
            (false, true) => Some(crate::clients::pseudonym(Some(id))),
            (false, false) => Some(name.clone()),
        }
    }
}

/// The payload as `eyes` may see it; `None`: nothing of this event.
pub fn payload(event: &Event, eyes: &Eyes, names: &Names) -> Option<Value> {
    match event.library_id {
        Some(library) if !eyes.access.allows_library(library) => return None,
        // About no title at all: only for those who see everything.
        None if event.kind == kinds::REPORT_CREATED && !eyes.sees_all() => return None,
        _ => {}
    }
    if event.titled && !eyes.sees_age(event.age_rating, event.unrated) {
        return None;
    }
    let mut out = event.payload.clone();
    if out["change"] == "summary" {
        out = summary(out, eyes)?;
    }
    if event.kind == kinds::SCAN_COMPLETED && eyes.access.max_age_rating.is_some() {
        // They count files the age limit hides.
        if let Some(o) = out.as_object_mut() {
            for key in ["added", "changed", "removed", "files", "unreadable_files"] {
                o.remove(key);
            }
        }
    }
    if event.kind == kinds::WARNING_OPENED && eyes.access.max_age_rating.is_some() && out["category"] == "library_issues" {
        let examples: Vec<Value> = out["examples"].as_array().cloned().unwrap_or_default().into_iter().filter(|e| eyes.sees_age(age(e), age(e).is_none())).collect();
        if examples.is_empty() {
            return None;
        }
        out["count"] = examples.len().into();
        out["examples"] = examples.into();
    }
    if event.kind == kinds::WEEKLY {
        out = weekly(out, eyes);
        for record in out["records"].as_array_mut().into_iter().flatten() {
            if let Some(private) = record.as_object_mut().and_then(|r| r.remove("private")) {
                record["player"] = json!(names.of(&private["player"]));
            }
        }
    }
    if let Some(private) = out.as_object_mut().and_then(|o| o.remove("private")) {
        let player = names.of(&private["player"]);
        if player.is_none() && private["skip_hidden"] == true {
            return None;
        }
        out["player"] = json!(player);
        if private.get("previous_player").is_some() {
            out["previous_player"] = json!(names.of(&private["previous_player"]));
        }
    }
    if !eyes.paths {
        strip(&mut out);
    }
    Some(out)
}

fn age(v: &Value) -> Option<i32> {
    v["age_rating"].as_i64().and_then(|a| i32::try_from(a).ok())
}

/// The counts and the newest titles that remain; `None` when nothing does.
fn summary(mut out: Value, eyes: &Eyes) -> Option<Value> {
    let counts: Vec<Value> = out["counts"].as_array()?.iter().filter(|f| eyes.sees_age(age(f), age(f).is_none())).cloned().collect();
    let mut merged: Vec<(String, i64, i64)> = Vec::new();
    for f in &counts {
        let kind = f["type"].as_str().unwrap_or_default();
        let (count, episodes) = (f["count"].as_i64().unwrap_or(0), f["episodes"].as_i64().unwrap_or(0));
        match merged.iter_mut().find(|m| m.0 == kind) {
            Some(m) => {
                m.1 += count;
                m.2 += episodes;
            }
            None => merged.push((kind.to_owned(), count, episodes)),
        }
    }
    let total: i64 = merged.iter().map(|m| m.1).sum();
    if total == 0 {
        return None;
    }
    let newest: Vec<Value> = out["newest"].as_array().cloned().unwrap_or_default().into_iter().filter(|t| eyes.sees_age(age(&t["item"]), age(&t["item"]).is_none())).collect();
    out["total"] = total.into();
    out["counts"] = merged
        .into_iter()
        .map(|(kind, count, episodes)| if kind == "series" { json!({"type": kind, "count": count, "episodes": episodes}) } else { json!({"type": kind, "count": count}) })
        .collect::<Vec<_>>()
        .into();
    out["newest"] = newest.into();
    Some(out)
}

/// The weekly digest: the counts put together per kind; for somebody who
/// does not see everything only the titles they see, no totals.
fn weekly(mut out: Value, eyes: &Eyes) -> Value {
    if eyes.sees_all() {
        // The same merging as in a summary; a quiet week has no counts.
        let newest = out["newest"].clone();
        match summary(out.clone(), eyes) {
            Some(merged) => out["counts"] = merged["counts"].clone(),
            None => out["counts"] = json!([]),
        }
        out["newest"] = newest;
        return out;
    }
    for list in ["newest", "watched"] {
        let kept: Vec<Value> = out[list]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|t| {
                let item = if t["item"].is_object() { &t["item"] } else { t };
                let library = item["library"]["id"].as_str().and_then(|id| Uuid::parse_str(id).ok());
                library.is_some_and(|l| eyes.access.allows_library(l)) && eyes.sees_age(age(item), age(item).is_none())
            })
            .collect();
        out[list] = kept.into();
    }
    if let Some(o) = out.as_object_mut() {
        o.remove("counts");
        o.remove("total");
    }
    out
}

/// Takes every `path` out, at any depth.
fn strip(value: &mut Value) {
    match value {
        Value::Object(o) => {
            o.remove("path");
            o.values_mut().for_each(strip);
        }
        Value::Array(a) => a.iter_mut().for_each(strip),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn event(kind: &str, library: Option<Uuid>, titled: bool, age: Option<i32>, payload: Value) -> Event {
        Event { id: 1, kind: kind.into(), schema_version: 1, at: Utc::now(), library_id: library, item_id: None, titled, age_rating: age, unrated: titled && age.is_none(), payload }
    }

    fn eyes(libraries: Option<Vec<Uuid>>, age: Option<i32>, block_unrated: bool) -> Eyes {
        Eyes { access: Restrictions { libraries, max_age_rating: age, block_unrated, can_download: false }, paths: false }
    }

    #[test]
    fn a_title_is_shown_only_within_the_limits() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let film = |library, age| event(kinds::MEDIA_ADDED, Some(library), true, age, json!({"change": "new", "item": {"title": "Lis", "path": "/x/lis.mkv"}}));
        let all = eyes(None, None, false);
        let out = payload(&film(a, Some(18)), &all, &Names::default()).unwrap();
        assert_eq!(out, json!({"change": "new", "item": {"title": "Lis"}}), "no path");
        assert!(payload(&film(a, Some(18)), &Eyes { paths: true, ..all.clone() }, &Names::default()).unwrap()["item"]["path"].is_string());
        assert!(payload(&film(b, Some(7)), &eyes(Some(vec![a]), None, false), &Names::default()).is_none());
        let kids = eyes(None, Some(12), true);
        assert!(payload(&film(a, Some(18)), &kids, &Names::default()).is_none());
        assert!(payload(&film(a, None), &kids, &Names::default()).is_none(), "no rating");
        assert!(payload(&film(a, None), &eyes(None, Some(12), false), &Names::default()).is_some());
        assert!(payload(&film(a, Some(12)), &kids, &Names::default()).is_some());
    }

    #[test]
    fn a_summary_counts_only_what_may_be_seen() {
        let counts = json!([{"type": "movie", "age_rating": 7, "count": 3, "episodes": 0}, {"type": "movie", "age_rating": 18, "count": 40, "episodes": 0},
            {"type": "series", "age_rating": null, "count": 2, "episodes": 30}, {"type": "movie", "age_rating": 12, "count": 1, "episodes": 0}]);
        let newest = json!([{"item": {"title": "A", "age_rating": 18}}, {"item": {"title": "B", "age_rating": 7}}]);
        let e = event(kinds::MEDIA_ADDED, Some(Uuid::nil()), false, None, json!({"change": "summary", "total": 46, "counts": counts, "newest": newest}));
        let all = payload(&e, &eyes(None, None, false), &Names::default()).unwrap();
        assert_eq!((all["total"].as_i64(), all["counts"].clone()), (Some(46), json!([{"type": "movie", "count": 44}, {"type": "series", "count": 2, "episodes": 30}])));
        let kids = payload(&e, &eyes(None, Some(12), true), &Names::default()).unwrap();
        assert_eq!((kids["total"].as_i64(), kids["counts"].clone()), (Some(4), json!([{"type": "movie", "count": 4}])));
        assert_eq!(kids["newest"].as_array().unwrap().len(), 1);
        assert!(!kids.to_string().contains("18") && !kids.to_string().contains("age_rating\":null"), "{kids}");
        assert!(payload(&e, &eyes(None, Some(0), true), &Names::default()).is_none(), "nothing left");
    }

    #[test]
    fn players_who_hide_have_no_name() {
        let (open, hidden) = (Uuid::new_v4(), Uuid::new_v4());
        let names = |anonymize| Names { players: [(open, ("zuzia".into(), false)), (hidden, ("ukryty".into(), true))].into(), anonymize };
        let record = |p: Uuid, q: Uuid| event(kinds::RECORD_BROKEN, None, false, None, json!({"score": 9, "private": {"player": p, "previous_player": q}}));
        let all = eyes(Some(vec![]), None, false);
        assert_eq!(payload(&record(open, hidden), &all, &names(false)).unwrap(), json!({"score": 9, "player": "zuzia", "previous_player": null}));
        assert_eq!(payload(&record(hidden, open), &all, &names(false)).unwrap(), json!({"score": 9, "player": null, "previous_player": "zuzia"}));
        let out = payload(&record(open, Uuid::new_v4()), &all, &names(true)).unwrap();
        assert!(out["player"].as_str().unwrap().starts_with("Użytkownik ") && out["previous_player"].is_null());
        let rare = event(kinds::ACHIEVEMENT_RARE, None, false, None, json!({"private": {"player": hidden, "skip_hidden": true}}));
        assert!(payload(&rare, &all, &names(false)).is_none());
    }

    #[test]
    fn numbers_and_reports_do_not_give_hidden_titles_away() {
        let library = Uuid::new_v4();
        let scan = event(kinds::SCAN_COMPLETED, Some(library), false, None, json!({"status": "completed", "added": 5, "files": 100}));
        assert_eq!(payload(&scan, &eyes(None, Some(12), true), &Names::default()).unwrap(), json!({"status": "completed"}));
        let report = event(kinds::REPORT_CREATED, None, false, None, json!({"excerpt": "x"}));
        assert!(payload(&report, &eyes(None, None, false), &Names::default()).is_some());
        assert!(payload(&report, &eyes(Some(vec![library]), None, false), &Names::default()).is_none());
        let warning = event(kinds::WARNING_OPENED, Some(library), false, None, json!({"category": "library_issues", "count": 9, "examples": [{"title": "A", "age_rating": 18}, {"title": "B", "age_rating": 7}]}));
        let out = payload(&warning, &eyes(None, Some(12), true), &Names::default()).unwrap();
        assert_eq!((out["count"].as_i64(), out["examples"].as_array().unwrap().len()), (Some(1), 1));
    }
}
