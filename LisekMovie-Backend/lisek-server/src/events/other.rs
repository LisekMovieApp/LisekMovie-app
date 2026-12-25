//! Scans, problems with the libraries, reports, the server itself.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use lisek_db::events::{self as db, NewEvent, Raw};
use lisek_db::{DbError, PgPool};
use lisek_notifications::{kinds, text};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Round, by_library, span};

/// Examples listed in one warning.
const EXAMPLES: usize = 5;
/// A folder that does not answer for this long is a warning (a network
/// share that reconnects is not).
const SILENT_FOR: Duration = Duration::from_secs(150);
/// A disk is almost full below this share and below this much space.
const LOW_SHARE: f64 = 0.05;
const LOW_BYTES: u64 = 20 * 1024 * 1024 * 1024;
/// This many errors within an hour are a series.
const ERROR_SERIES: usize = 20;

fn plain(kind: &'static str, library_id: Option<Uuid>, payload: Value) -> NewEvent {
    NewEvent { kind, library_id, item_id: None, titled: false, age_rating: None, unrated: false, payload }
}

/// Finished scans, with what they changed.
pub async fn scans(round: &mut Round<'_>, rows: &[&Raw], tallies: &[&Raw]) -> Result<(), DbError> {
    for r in rows {
        round.done.push(r.id);
        let Some(job) = r.detail["job"].as_str().and_then(|j| Uuid::parse_str(j).ok()) else { continue };
        let Some(scan) = db::finished_scan(round.tx, job).await? else { continue };
        let (mut changed, mut removed) = (0, 0);
        for t in tallies.iter().filter(|t| t.library_id == Some(scan.library_id) && t.created_at <= r.created_at && !round.done.contains(&t.id)).collect::<Vec<_>>() {
            if scan.started_at.is_some_and(|at| t.created_at >= at) {
                changed += t.detail["changed"].as_i64().unwrap_or(0);
                removed += t.detail["removed"].as_i64().unwrap_or(0);
            }
            round.done.push(t.id);
        }
        let seconds = scan.finished_at.zip(scan.started_at).map(|(end, start)| (end - start).num_seconds().max(0));
        round.out.push(plain(
            kinds::SCAN_COMPLETED,
            Some(scan.library_id),
            json!({
                "library": {"id": scan.library_id, "name": scan.library},
                "status": scan.status,
                "first_scan": scan.first_scan,
                "added": scan.added,
                "changed": changed,
                "removed": removed,
                "files": scan.files_found,
                "unreadable_files": scan.probe_failed,
                "duration_seconds": seconds,
            }),
        ));
    }
    Ok(())
}

/// New problems, one warning per library and kind.
pub async fn issues(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    for (library, rows) in by_library(rows) {
        let mut kinds_here: Vec<&str> = rows.iter().filter_map(|r| r.detail["kind"].as_str()).collect();
        kinds_here.sort_unstable();
        kinds_here.dedup();
        for kind in kinds_here {
            let rows: Vec<&Raw> = rows.iter().copied().filter(|r| r.detail["kind"] == kind).collect();
            let Some((first, last)) = span(&rows) else { continue };
            if !round.closed(first, last) {
                continue;
            }
            round.finish(&rows);
            let key = |r: &Raw| format!("issue:{}", r.detail["fingerprint"].as_str().unwrap_or_default());
            let unseen = round.unseen(rows.iter().map(|r| key(r)).collect()).await?;
            let fresh: Vec<&Raw> = rows.into_iter().filter(|r| unseen.contains(&key(r))).collect();
            round.seen.extend(unseen);
            let Some((name, ..)) = db::library(round.tx, library).await? else { continue };
            if fresh.is_empty() {
                continue;
            }
            let ids: Vec<Uuid> = fresh.iter().filter_map(|r| r.item_id).collect();
            let cards = lisek_db::bot::video_cards(&mut *round.tx, &ids).await?;
            let examples: Vec<Value> = fresh
                .iter()
                .take(EXAMPLES)
                .map(|r| {
                    let card = r.item_id.and_then(|id| cards.iter().find(|c| c.id == id));
                    let title = card.map(|c| c.title.as_str()).or(r.detail["title"].as_str()).unwrap_or_default();
                    // A problem without a title is named after its file.
                    let from_path = text::looks_like_path(title);
                    json!({
                        "item_id": r.item_id,
                        "title": if from_path { None } else { Some(text::clip(&text::line(title), 300)) },
                        "path": if from_path { Some(title.to_owned()) } else { card.and_then(|c| c.file_path.clone()) },
                        "season": card.and_then(|c| c.season),
                        "episode": card.and_then(|c| c.episode),
                        "age_rating": card.and_then(|c| c.age_rating),
                    })
                })
                .collect();
            round.out.push(plain(
                kinds::WARNING_OPENED,
                Some(library),
                json!({"category": "library_issues", "kind": kind, "level": "warning", "library": {"id": library, "name": name}, "count": fresh.len(), "examples": examples}),
            ));
        }
    }
    Ok(())
}

/// A library's folder that stopped answering ([`watch_folders`]).
pub async fn storage(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    for r in rows {
        round.done.push(r.id);
        let Some(library) = r.library_id else { continue };
        let Some((name, ..)) = db::library(round.tx, library).await? else { continue };
        round.out.push(plain(
            kinds::WARNING_OPENED,
            Some(library),
            json!({"category": "storage_unavailable", "kind": "storage_unavailable", "level": "error", "library": {"id": library, "name": name}, "count": 1, "examples": [], "path": r.detail["path"]}),
        ));
    }
    Ok(())
}

/// New problem reports: a short, scrubbed text; never who sent it.
pub async fn reports(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    for r in rows {
        round.done.push(r.id);
        let Some(id) = r.detail["report"].as_str().and_then(|v| Uuid::parse_str(v).ok()) else { continue };
        let Some(report) = db::report(round.tx, id).await? else { continue };
        let item = report.item_id.map(|item| json!({"id": item, "title": report.title, "season": report.season, "episode": report.episode}));
        round.out.push(NewEvent {
            kind: kinds::REPORT_CREATED,
            library_id: report.library_id,
            item_id: report.item_id,
            titled: report.item_id.is_some(),
            age_rating: report.age_rating,
            unrated: report.item_id.is_some() && report.age_rating.is_none(),
            payload: json!({
                "report_id": id,
                "category": report.category,
                "excerpt": text::clip(&text::line(&text::scrub(&report.description, false)), 280),
                "app": report.app,
                "item": item,
            }),
        });
    }
    Ok(())
}

/// Rows whose detail is the payload already: updates, health, the weekly digest.
pub async fn server(round: &mut Round<'_>, rows: &[&Raw]) -> Result<(), DbError> {
    for r in rows {
        round.done.push(r.id);
        let kind = match r.kind.as_str() {
            "update" => kinds::UPDATE_AVAILABLE,
            "health" => kinds::HEALTH,
            _ => kinds::WEEKLY,
        };
        round.out.push(plain(kind, None, r.detail.clone()));
    }
    Ok(())
}

/// The daily check found a newer server: news once per version.
pub async fn update_found(pool: &PgPool, status: &crate::updates::UpdateStatus) {
    let version = status.latest.as_ref().map(|r| r.tag.clone()).or(status.remote.as_ref().map(|c| c.short.clone()));
    let Some(version) = version.filter(|_| status.update_available) else { return };
    let key = "told:update";
    let told = db::state(pool, key).await.ok().flatten().is_some_and(|(v, _)| v["version"] == json!(version));
    if told {
        return;
    }
    let detail = json!({
        "version": version,
        "current": status.current,
        "mode": status.mode,
        "behind_by": status.behind_by,
        "url": status.latest.as_ref().map(|r| r.url.clone()).or(status.compare_url.clone()),
    });
    let done = async {
        db::push(pool, "update", None, &detail, Some("update")).await?;
        db::set_state(pool, key, &json!({ "version": version })).await
    };
    if let Err(err) = done.await {
        tracing::warn!(%err, "the update was not announced");
    }
}

/// Library folders that do not answer: a warning after [`SILENT_FOR`], once
/// until they answer again.
pub async fn watch_folders(pool: &PgPool) -> Result<(), DbError> {
    let silent = crate::bot::folders_answer(pool).await?;
    let known = db::states(pool, "storage:").await?;
    for (library, (_, folders)) in &silent {
        let key = format!("storage:{library}");
        match known.get(&key) {
            None => db::set_state(pool, &key, &json!({ "told": false })).await?,
            Some((v, at)) if v["told"] == false && Utc::now() - *at >= TimeDelta::from_std(SILENT_FOR).unwrap_or_default() => {
                db::push(pool, "storage", Some(*library), &json!({ "path": folders.first() }), Some(&key)).await?;
                db::set_state(pool, &key, &json!({ "told": true })).await?;
            }
            Some(_) => {}
        }
    }
    for key in known.keys() {
        let answers = key.strip_prefix("storage:").and_then(|id| Uuid::parse_str(id).ok()).is_none_or(|id| !silent.contains_key(&id));
        if answers {
            db::clear_state(pool, key).await?;
        }
    }
    Ok(())
}

/// A problem of the server is told once, and again only after it was gone
/// (or a day later).
async fn tell(pool: &PgPool, what: &str, wrong: bool, detail: Value) -> Result<(), DbError> {
    let key = format!("health:{what}");
    let told = db::state(pool, &key).await?;
    match (wrong, told) {
        (true, None) => {
            db::push(pool, "health", None, &detail, Some(&key)).await?;
            db::set_state(pool, &key, &json!({})).await
        }
        (false, Some((_, at))) if Utc::now() - at > TimeDelta::hours(1) => db::clear_state(pool, &key).await,
        _ => Ok(()),
    }
}

pub async fn watch_health(pool: &PgPool) {
    let errors = crate::error_feed::errors_since(Utc::now() - TimeDelta::hours(1));
    let mut done = tell(pool, "errors", errors >= ERROR_SERIES, json!({"kind": "errors", "level": "error", "count": errors})).await;
    if let Ok(storage) = crate::dashboard::disks(pool).await {
        for disk in storage["disks"].as_array().into_iter().flatten().filter(|d| d["uses"].as_array().is_some_and(|u| !u.is_empty())) {
            let (total, free) = (disk["total"].as_u64().unwrap_or(0), disk["available"].as_u64().unwrap_or(0));
            let low = low(total, free);
            let mount = disk["mount_point"].as_str().unwrap_or_default();
            let detail = json!({"kind": "disk_low", "level": "warning", "total_bytes": total, "free_bytes": free, "path": mount});
            done = done.and(tell(pool, &format!("disk:{mount}"), low, detail).await);
        }
    }
    if let Err(err) = done {
        tracing::debug!(%err, "the server's health was not noted");
    }
}

/// The digest of the week is made on Monday from this hour on.
const WEEKLY_HOUR: i64 = 8;

/// Once a week: what came in the last seven days, what was watched most (only
/// titles that at least two accounts watched, without saying who) and the
/// records of the games. A server that was off on Monday makes it later.
pub async fn weekly(pool: &PgPool, now: DateTime<Utc>) -> Result<(), DbError> {
    use chrono::Datelike;
    if !lisek_db::notify::settings(pool).await?.weekly_digest {
        return Ok(());
    }
    let timezone = crate::analytics::timezone(pool).await;
    let (day, midnight) = db::local_day(&mut *pool.acquire().await?, now, &timezone).await?;
    if day.weekday() == chrono::Weekday::Mon && now < midnight + TimeDelta::hours(WEEKLY_HOUR) {
        return Ok(());
    }
    let week = json!({ "week": format!("{}-{:02}", day.iso_week().year(), day.iso_week().week()) });
    let key = "told:weekly";
    match db::state(pool, key).await? {
        Some((v, _)) if v == week => return Ok(()),
        // The first week with this feature: nothing to sum up yet.
        None => return db::set_state(pool, key, &week).await,
        Some(_) => {}
    }
    let since = now - TimeDelta::days(7);
    let facets = db::week_facets(pool, since).await?;
    let newest = db::week_newest(pool, since, 10).await?;
    let range = lisek_db::stats::StatsFilter::range(since, now);
    let mut top = lisek_db::stats::top_movies(pool, &range, 10).await?;
    top.extend(lisek_db::stats::top_series(pool, &range, 10).await?);
    top.retain(|t| t.users >= 2);
    top.sort_by(|a, b| b.watched_seconds.total_cmp(&a.watched_seconds));
    top.truncate(5);
    let ids: Vec<Uuid> = newest.iter().copied().chain(top.iter().map(|t| t.id)).collect();
    let cards = lisek_db::bot::video_cards(pool, &ids).await?;
    let card = |id: &Uuid| cards.iter().find(|c| c.id == *id);
    let item = |c: &lisek_db::bot::Card| super::media::title(c, c.kind == "episode" && c.series_id.is_some(), 160);
    let records: Vec<Value> = lisek_db::bot::boards(pool, None, None, None, None, 1)
        .await?
        .into_iter()
        .filter(|r| r.achieved_at >= since)
        .take(10)
        .map(|r| json!({"game": r.game, "difficulty": r.difficulty, "mode": r.mode, "score": r.score, "private": {"player": r.user_id}}))
        .collect();
    let detail = json!({
        "from": since,
        "to": now,
        "total": facets.iter().map(|f| f.count).sum::<i64>(),
        "counts": facets.iter().map(|f| json!({"type": f.kind, "age_rating": f.age_rating, "count": f.count, "episodes": f.episodes})).collect::<Vec<_>>(),
        "newest": newest.iter().filter_map(card).map(|c| json!({"item": item(c)})).collect::<Vec<_>>(),
        "watched": top.iter().filter_map(|t| card(&t.id)).map(item).collect::<Vec<_>>(),
        "records": records,
    });
    db::push(pool, "weekly", None, &detail, Some("weekly")).await?;
    db::set_state(pool, key, &week).await
}

fn low(total: u64, free: u64) -> bool {
    total > 0 && free < LOW_BYTES && (free as f64) < total as f64 * LOW_SHARE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_is_almost_full_when_little_is_left_of_it() {
        let gib = 1024 * 1024 * 1024;
        assert!(low(100 * gib, 3 * gib));
        assert!(!low(100 * gib, 6 * gib), "6% left");
        assert!(!low(4000 * gib, 100 * gib), "2.5% of 4 TB is still a lot");
        assert!(low(4000 * gib, 10 * gib));
        assert!(!low(0, 0));
    }
}
