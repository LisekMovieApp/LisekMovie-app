//! New titles, re-uploads, files that disappear and come back.

use std::collections::{BTreeSet, HashMap, HashSet};

use lisek_db::DbError;
use lisek_db::bot::{Card, shelf_cards, video_cards};
use lisek_db::events::{self as db, Facet, NewEvent, Raw};
use lisek_notifications::{kinds, text};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Round, by_library, span};
use crate::bot::{BotEpisode, episode_of, picture_link, ranges, reupload, short};

/// Episodes listed in one event; `episodes_total` counts them all.
const EPISODES: usize = 200;
/// A title waits this long (seconds) for a scan that may still say it is a
/// re-upload.
const REUPLOAD_WAIT: i64 = 3600;

/// One title: a film, a book, or the episodes of one series.
struct Group {
    cards: Vec<Card>,
    change: &'static str,
}

impl Group {
    fn first(&self) -> &Card {
        &self.cards[0]
    }
    fn series(&self) -> bool {
        self.first().kind == "episode" && self.first().series_id.is_some()
    }
    fn age(&self) -> Option<i32> {
        self.cards.iter().filter_map(|c| c.age_rating).max()
    }
    fn unrated(&self) -> bool {
        self.cards.iter().any(|c| c.age_rating.is_none())
    }
    fn facet_kind(&self) -> &str {
        if self.series() { "series" } else { &self.first().kind }
    }
}

/// The title itself, as in `/api/bot/media/recent`. `path` is taken out by
/// the view of everybody who may not see it.
pub(super) fn title(card: &Card, series: bool, overview: usize) -> Value {
    let item = if series { card.series_item_id.unwrap_or(card.id) } else { card.id };
    let mut out = json!({
        "type": if series { "series" } else { card.kind.as_str() },
        "item_id": item,
        "library": {"id": card.library_id, "name": card.library},
        "title": text::clip(&text::line(&card.title), 300),
        "year": card.year,
        "overview": short(card.overview.as_deref(), overview),
        "genres": card.genres.iter().take(10).map(|g| text::clip(&text::line(g), 60)).collect::<Vec<_>>(),
        "rating": card.rating,
        "age_rating": card.age_rating,
        "poster": picture_link(&card.kind, item),
    });
    if series {
        out["series_id"] = json!(card.series_id);
    } else {
        out["duration_seconds"] = json!(card.duration_seconds.map(|d| d as i64));
        out["path"] = json!(card.file_path);
    }
    if let Some(author) = short(card.author.as_deref(), 200) {
        out["author"] = author.into();
    }
    out
}

fn payload(group: &Group) -> Value {
    let first = group.first();
    let series = group.series();
    let mut out = json!({"change": group.change, "item": title(first, series, crate::bot::OVERVIEW)});
    let mut episodes: Vec<(BotEpisode, &Card)> = if first.kind == "episode" { group.cards.iter().filter_map(|c| Some((episode_of(c)?, c))).collect() } else { Vec::new() };
    if !episodes.is_empty() {
        episodes.sort_by_key(|(e, _)| (e.season, e.episode));
        let plain: Vec<BotEpisode> = episodes.iter().map(|(e, _)| e.clone()).collect();
        out["episodes_label"] = ranges(&plain).into();
        out["seasons"] = json!(plain.iter().map(|e| e.season).collect::<BTreeSet<_>>());
        out["episodes_total"] = group.cards.len().into();
        out["episodes"] = episodes
            .iter()
            .take(EPISODES)
            .map(|(e, c)| {
                let mut v = json!(e);
                if group.change == "reuploaded" {
                    v["reupload"] = json!(reupload(c.reupload_change.as_ref()));
                }
                v["path"] = json!(c.file_path);
                v
            })
            .collect::<Vec<_>>()
            .into();
    }
    if group.change == "reuploaded" && group.cards.len() == 1 {
        out["reupload"] = json!(reupload(first.reupload_change.as_ref()));
    }
    out
}

fn event(kind: &'static str, group: &Group) -> NewEvent {
    let first = group.first();
    NewEvent {
        kind,
        library_id: Some(first.library_id),
        item_id: Some(if group.series() { first.series_item_id.unwrap_or(first.id) } else { first.id }),
        titled: true,
        age_rating: group.age(),
        unrated: group.unrated(),
        payload: payload(group),
    }
}

/// Many titles in one event. The counts are kept per kind and age rating, so
/// that everybody is told only about what they may see (`view`).
fn summary(kind: &'static str, library: (Uuid, &str), first_scan: bool, facets: Vec<Facet>, newest: Vec<Value>) -> NewEvent {
    let total: i64 = facets.iter().map(|f| f.count).sum();
    let counts: Vec<Value> = facets.iter().map(|f| json!({"type": f.kind, "age_rating": f.age_rating, "count": f.count, "episodes": f.episodes})).collect();
    NewEvent {
        kind,
        library_id: Some(library.0),
        item_id: None,
        titled: false,
        age_rating: None,
        unrated: false,
        payload: json!({"change": "summary", "first_scan": first_scan, "library": {"id": library.0, "name": library.1}, "total": total, "counts": counts, "newest": newest}),
    }
}

/// A title in a summary: shorter, episodes as ranges only.
fn brief(group: &Group) -> Value {
    let mut out = payload(group);
    if let Some(o) = out.as_object_mut() {
        o.remove("episodes");
    }
    out["item"] = title(group.first(), group.series(), 160);
    out
}

/// One event per group, or a summary when there are too many.
fn emit(round: &mut Round<'_>, kind: &'static str, groups: Vec<Group>) {
    let over = round.settings.summary_over.max(1) as usize;
    if groups.len() <= over {
        round.out.extend(groups.iter().map(|g| event(kind, g)));
        return;
    }
    let first = groups[0].first();
    let library = (first.library_id, first.library.clone());
    let mut facets: Vec<Facet> = Vec::new();
    for g in &groups {
        let (name, age) = (g.facet_kind(), if g.unrated() { None } else { g.age() });
        let episodes = if g.series() { g.cards.len() as i64 } else { 0 };
        match facets.iter_mut().find(|f| f.kind == name && f.age_rating == age) {
            Some(f) => {
                f.count += 1;
                f.episodes += episodes;
            }
            None => facets.push(Facet { kind: name.to_owned(), age_rating: age, count: 1, episodes }),
        }
    }
    // Newest first.
    let newest = groups.iter().rev().take(over.min(25)).map(brief).collect();
    round.out.push(summary(kind, (library.0, &library.1), false, facets, newest));
}

/// Cards by series (in the order they came), films and books on their own.
fn grouped(cards: Vec<Card>, change: &'static str) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    let mut at: HashMap<Uuid, usize> = HashMap::new();
    for card in cards {
        match card.series_id.filter(|_| card.kind == "episode") {
            Some(series) => match at.get(&series) {
                Some(i) => out[*i].cards.push(card),
                None => {
                    at.insert(series, out.len());
                    out.push(Group { cards: vec![card], change });
                }
            },
            None => out.push(Group { cards: vec![card], change }),
        }
    }
    out
}

/// The cards of these rows, in the rows' order, once each.
async fn cards_of(round: &mut Round<'_>, rows: &[&Raw]) -> Result<Vec<Card>, DbError> {
    let ids = |shelf: bool| rows.iter().filter(|r| (r.kind == "shelf_added") == shelf).filter_map(|r| r.item_id).collect::<Vec<_>>();
    let (video, shelf) = (ids(false), ids(true));
    let mut found: HashMap<Uuid, Card> = HashMap::new();
    if !video.is_empty() {
        found.extend(video_cards(&mut *round.tx, &video).await?.into_iter().map(|c| (c.id, c)));
    }
    if !shelf.is_empty() {
        found.extend(shelf_cards(&mut *round.tx, &shelf).await?.into_iter().map(|c| (c.id, c)));
    }
    Ok(rows.iter().filter_map(|r| found.remove(&r.item_id?)).collect())
}

/// What makes a title the same title: its file, and its name in its library.
fn keys(card: &Card) -> Vec<String> {
    let name = text::line(&card.title).to_lowercase();
    let mut out = vec![match (card.kind.as_str(), card.season, card.episode) {
        ("episode", Some(s), Some(e)) => format!("added:{}:episode:{name}:{s}:{e}", card.library_id),
        (kind, ..) => format!("added:{}:{kind}:{name}:{}:{}", card.library_id, card.year.unwrap_or(0), card.author.as_deref().unwrap_or("").to_lowercase()),
    }];
    if let Some(path) = &card.file_path {
        out.push(format!("added:{}:file:{path}", card.library_id));
    }
    // Long names and paths are not worth a long key.
    out.iter().map(|k| if k.len() <= 200 { k.clone() } else { format!("{}#{}", text::clip(k, 80), crate::http_cache::etag(k.as_bytes())) }).collect()
}

/// New films, episodes, albums and books of libraries scanned before.
pub async fn added(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    if rows.is_empty() {
        return Ok(());
    }
    let (scanning, waiting) = db::busy_libraries(round.tx).await?;
    for (library, rows) in by_library(rows) {
        let Some((first, last)) = span(&rows) else { continue };
        if !round.closed(first, last) {
            continue;
        }
        let active = scanning.contains(&library);
        // The scan that found a file says at its end whether it is a re-upload.
        if active && waiting.contains(&library) && !round.waited(first, REUPLOAD_WAIT) {
            continue;
        }
        let cards = cards_of(round, &rows).await?;
        let details = i64::from(round.settings.details_wait_seconds);
        if active && cards.iter().any(|c| !c.enriched) && !round.waited(first, details) {
            continue;
        }
        round.finish(&rows);
        let ids: Vec<Uuid> = cards.iter().map(|c| c.id).collect();
        let had = db::had_before(round.tx, &ids).await?;
        let gone = db::missing_now(round.tx, &ids).await?;
        let unseen = round.unseen(cards.iter().flat_map(keys).collect()).await?;
        let mut fresh = Vec::new();
        for card in cards {
            let mine = keys(&card);
            // A re-upload has its own event.
            let known = card.reuploaded_at.is_some() || had.contains(&card.id) || gone.get(&card.id) == Some(&true);
            let said = mine.iter().any(|k| !unseen.contains(k) || round.seen.contains(k));
            round.seen.extend(mine);
            if !known && !said {
                fresh.push(card);
            }
        }
        let mut groups = grouped(fresh, "new");
        let series: Vec<Uuid> = groups.iter().filter(|g| g.series()).filter_map(|g| g.first().series_id).collect();
        let earlier = if series.is_empty() { HashMap::new() } else { db::earlier_seasons(round.tx, &series, &ids, first).await? };
        for g in groups.iter_mut().filter(|g| g.series()) {
            let seasons: HashSet<i32> = g.cards.iter().filter_map(|c| c.season).collect();
            g.change = match g.first().series_id.and_then(|s| earlier.get(&s)) {
                None => "new_series",
                Some(old) if seasons.is_disjoint(old) => "new_season",
                Some(_) => "new_episodes",
            };
        }
        emit(round, kinds::MEDIA_ADDED, groups);
    }
    Ok(())
}

/// The first scan of a library, once it has finished: nothing, or one summary.
pub async fn first_scans(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    for (library, rows) in by_library(rows) {
        let Some((name, first_scan, scanning)) = db::library(round.tx, library).await? else {
            round.finish(&rows);
            continue;
        };
        if first_scan.is_none() || scanning {
            continue;
        }
        round.finish(&rows);
        if round.settings.skip_first_scan {
            continue;
        }
        let facets = db::library_facets(round.tx, library).await?;
        if facets.iter().all(|f| f.count == 0) {
            continue;
        }
        let newest = db::library_newest(round.tx, library, i64::from(round.settings.summary_over.clamp(1, 25))).await?;
        let ids = |shelf: bool| newest.iter().filter(|n| n.1 == shelf).map(|n| n.0).collect::<Vec<_>>();
        let mut cards: HashMap<Uuid, Card> = video_cards(&mut *round.tx, &ids(false)).await?.into_iter().map(|c| (c.id, c)).collect();
        cards.extend(shelf_cards(&mut *round.tx, &ids(true)).await?.into_iter().map(|c| (c.id, c)));
        let newest = newest
            .iter()
            .filter_map(|(id, _)| cards.remove(id))
            .map(|card| {
                let series = card.kind == "episode" && card.series_id.is_some();
                json!({"change": if series { "new_series" } else { "new" }, "item": title(&card, series, 160)})
            })
            .collect();
        round.out.push(summary(kinds::MEDIA_ADDED, (library, &name), true, facets, newest));
    }
    Ok(())
}

/// Files that replaced the ones an administrator asked to replace.
pub async fn reuploaded(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    for (_, rows) in by_library(rows) {
        let Some((first, last)) = span(&rows) else { continue };
        if !round.closed(first, last) {
            continue;
        }
        round.finish(&rows);
        let cards = cards_of(round, &rows).await?.into_iter().filter(|c| c.reuploaded_at.is_some()).collect();
        emit(round, kinds::MEDIA_REUPLOADED, grouped(cards, "reuploaded"));
    }
    Ok(())
}

/// Missing and restored files: only what really changed over the window (a
/// file that was away for a minute is no news).
pub async fn availability(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    for (_, rows) in by_library(rows) {
        let Some((first, last)) = span(&rows) else { continue };
        if !round.closed(first, last) {
            continue;
        }
        round.finish(&rows);
        let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.item_id).collect();
        let missing = db::missing_now(round.tx, &ids).await?;
        let mut before: HashMap<Uuid, bool> = HashMap::new();
        for r in &rows {
            if let Some(id) = r.item_id {
                before.entry(id).or_insert(r.kind == "restored");
            }
        }
        let cards = cards_of(round, &rows).await?;
        let (mut went, mut came) = (Vec::new(), Vec::new());
        for card in cards {
            match (before.get(&card.id), missing.get(&card.id)) {
                (Some(false), Some(true)) => went.push(card),
                (Some(true), Some(false)) => came.push(card),
                _ => {}
            }
        }
        emit(round, kinds::MEDIA_MISSING, grouped(went, "missing"));
        emit(round, kinds::MEDIA_RESTORED, grouped(came, "restored"));
    }
    Ok(())
}
