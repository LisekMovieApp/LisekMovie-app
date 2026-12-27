//! Fills in a freshly-scanned `media_items` row with real metadata: tries
//! every enabled, configured provider in the admin's priority order (see
//! `lisek_db::list_enabled_provider_keys`) until one returns a match, merges
//! its fields into the row, then saves its poster/backdrop/logo images —
//! unless the item has its own `forced_provider` set (the metadata editor's
//! per-item override) or individual `locked_fields`, in which case
//! [`enrich_item_cached`] narrows to just that provider or protects just that
//! field respectively; see that function's own doc comment for both.
//!
//! As of Faza 5 round 2, "saves its images" means writing directly next to
//! the video file by default: `poster.jpg`/`backdrop.jpg`/`logo.png` (see
//! [`media_folder_destination`]), with the app's own local `config_dir`
//! cache used either as the library's deliberate choice (`save_in_media_folder
//! == false`) or as an automatic fallback when the media-folder write itself
//! is denied (see `lisek_metadata::image_cache::save_image`) — the latter
//! case gets persisted onto the item's `metadata_fallback` flag so a future
//! Admin Panel warning view can list it. Which image a provider hands back
//! (language-prioritized or not) is entirely that provider extension's own
//! concern as of Faza 7 — this module just downloads and writes whatever
//! `poster_url`/`backdrop_url`/`logo_url` it's given, the same way for
//! every provider. `banner_url` is deliberately never downloaded here: no
//! provider extension currently populates it — see
//! `lisek_plugin_api::ProviderMatch`'s own doc comment for why.
//!
//! Called once per item from the scan worker (`scan_jobs`) and the
//! background refresh, through an [`EnrichCache`]: every episode of a show
//! shares one provider lookup and one image download per URL. A provider failing (network error,
//! rejected key, no match) for one item is logged and treated as "try the
//! next provider" / "leave this item without provider metadata for now" —
//! it never aborts the rest of the scan, since one bad provider or one
//! unmatched title shouldn't cost the admin every other item's data.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lisek_db::identity::RefusedId;
use lisek_db::{EnrichTarget, PgPool};
use lisek_library::naming::claim::{Claim, Fit};
use lisek_metadata::image_cache::{
    backdrop_cache_path, download_image, fetch_image, logo_cache_path, poster_cache_path,
    store_image,
};
use lisek_metadata::layout;
use lisek_plugin_api::{
    DirectId, MediaKind, MovieQuery, ProviderEpisode, ProviderMatch, ProviderPerson, ProviderSeason, ProviderSeasonDetails,
    SeriesQuery, extended,
};
use uuid::Uuid;

use crate::metadata_cascade;
use crate::provider_registry;

/// Builds `provider_key`'s extension (see [`provider_registry`]) and asks
/// it for `target`, dispatching to `find_movie`/`find_series` depending on
/// which variant `target` is. `None` covers an unregistered `provider_key`,
/// no match, and a failed lookup alike — all three are "try the next
/// provider in the admin's priority list" as far as [`enrich_item_cached`] is
/// concerned; which one actually happened is only ever visible in the
/// `tracing::warn!` line this function emits.
async fn try_provider(
    provider_key: &str,
    api_key: &str,
    target: &EnrichTarget,
    primary_language: &str,
) -> Option<ProviderMatch> {
    let Some(provider) = provider_registry::build_provider(provider_key, api_key) else {
        crate::logging::warn_rarely(&format!("no-client-{provider_key}"), || {
            tracing::warn!(provider = provider_key, "no metadata client for this provider key");
        });
        return None;
    };

    // Faza 51: "Battlestar Galactica (2003)" is asked for by its title, and
    // the answer has to be of that year.
    let mut year_wanted = None;
    let result = match target {
        EnrichTarget::Movie { title, year } => {
            provider
                .find_movie(
                    &MovieQuery {
                        title: title.as_str(),
                        year: *year,
                    },
                    primary_language,
                )
                .await
        }
        EnrichTarget::Series { title, year } => {
            let read = lisek_library::naming::title::read_title(title);
            year_wanted = year.or(read.year);
            let asked = if read.title.is_empty() { title.as_str() } else { read.title.as_str() };
            provider.find_series(&SeriesQuery { title: asked }, primary_language).await
        }
    };
    let result = result.map(|found| {
        found.filter(|m| match (year_wanted, metadata_cascade::year_of(&m.fields)) {
            (Some(wanted), Some(year)) => (i64::from(wanted) - year).abs() <= 1,
            _ => true,
        })
    });

    match result {
        Ok(Some(matched)) => Some(matched),
        // A clean, successful lookup that simply found nothing — never
        // logged before this, which made a run like "9/10 items matched"
        // impossible to debug from the logs alone: nothing recorded which
        // title actually went out over the wire for the one that didn't
        // match, so the only way to find out was to re-derive it by hand
        // from the filename and the parser's own rules. Logged with the
        // *exact* query this provider was asked (post-parser, post any
        // year the parser extracted) — a mismatch between this and the
        // provider's own listing for the title is the single fastest way
        // to tell "the parser mangled the title" apart from "this title
        // genuinely isn't in this provider's catalog."
        // Faza 51: a detail; that no provider knew the title is told once,
        // with the item (`enrich_item_cached`) and in the panel.
        Ok(None) => {
            tracing::debug!(provider = provider_key, ?target, "provider returned no match for this title/year");
            None
        }
        Err(err) => {
            lookup_failed(provider_key, "metadata lookup failed", &err);
            None
        }
    }
}

/// A provider that does not answer says so for every item of a scan: the
/// first failure in five minutes is a warning, the rest are details.
fn lookup_failed(provider_key: &str, what: &str, err: &dyn std::fmt::Display) {
    let said = crate::logging::warn_rarely(&format!("lookup-{provider_key}"), || {
        tracing::warn!(provider = provider_key, %err, "{what} (more of these in the next minutes are logged at debug level)");
    });
    if !said {
        tracing::debug!(provider = provider_key, %err, "{what}");
    }
}

fn kind_of(target: &EnrichTarget) -> MediaKind {
    match target {
        EnrichTarget::Movie { .. } => MediaKind::Movie,
        EnrichTarget::Series { .. } => MediaKind::Series,
    }
}

/// Faza 21, the language chain: `base` was fetched in `fetched_in`; the
/// same title is fetched again by the plugin's own id in the languages of
/// `chain` (see [`metadata_cascade`]). Languages ranked above
/// `fetched_in` (the chain starts with `original`, say) are always
/// fetched and win; the ones below are fetched only while the synopsis
/// (or the title, a season name) is still empty. A plugin without its own
/// id in the match, or a failed lookup, leaves the text as it is.
pub(crate) async fn localize(
    provider_key: &str,
    api_key: &str,
    kind: MediaKind,
    mut base: ProviderMatch,
    fetched_in: &str,
    chain: &[String],
) -> ProviderMatch {
    let resolved = metadata_cascade::resolve_chain(
        chain,
        metadata_cascade::original_language(&base).as_deref(),
    );
    let (higher, lower): (&[String], &[String]) =
        match resolved.iter().position(|code| code == fetched_in) {
            Some(at) => (&resolved[..at], &resolved[at + 1..]),
            None => (&resolved[..], &[]),
        };
    // Faza 22: a title the plugin left untranslated (the original) counts
    // as missing too.
    let mut untranslated = metadata_cascade::untranslated_title(&base, fetched_in);
    let wants_lower =
        (metadata_cascade::needs_language(&base) || untranslated) && !lower.is_empty();
    if let (Some(id), true) = (
        metadata_cascade::own_id(&base, provider_key),
        !higher.is_empty() || wants_lower,
    ) && let Some(provider) = provider_registry::build_provider(provider_key, api_key)
    {
        // Lowest of the higher ones first: the best-ranked text is put
        // last and stays.
        for code in higher.iter().rev() {
            match provider.lookup(kind, &id, code).await {
                Ok(Some(other)) => metadata_cascade::prefer_text(&mut base, &other, code),
                Ok(None) => {}
                Err(err) => lookup_failed(provider_key, "metadata lookup in another language failed", &err),
            }
        }
        for code in lower {
            if !metadata_cascade::needs_language(&base) && !untranslated {
                break;
            }
            match provider.lookup(kind, &id, code).await {
                Ok(Some(other)) => {
                    if metadata_cascade::fill_text(&mut base, &other, code) {
                        tracing::debug!(provider = provider_key, language = %code, "text filled from the next metadata language");
                    }
                    if untranslated && metadata_cascade::replace_untranslated_title(&mut base, &other, code) {
                        untranslated = false;
                    }
                }
                Ok(None) => {}
                Err(err) => lookup_failed(provider_key, "metadata lookup in another language failed", &err),
            }
        }
    }
    if chain.iter().any(|entry| entry == metadata_cascade::ANY) {
        metadata_cascade::title_from_original(&mut base);
    }
    base
}

/// Faza 21: the first plugin in the administrator's order that matches
/// `target`, completed in the language chain ([`localize`]); then, while
/// it lacks a synopsis, poster or genres, the plugins after it fill the
/// gaps ([`metadata_cascade::fill_from`]) — only with a match for the same
/// title ([`metadata_cascade::consistent`]). `cascade == false` (a forced
/// plugin) asks just the first one.
async fn find_complete(
    providers: &[(String, String)],
    target: &EnrichTarget,
    chain: &[String],
    first_language: &str,
    cascade: bool,
) -> Option<Found> {
    let kind = kind_of(target);
    let mut rest = providers.iter();
    let mut found = None;
    for (provider_key, api_key) in rest.by_ref() {
        if let Some(matched) = try_provider(provider_key, api_key, target, first_language).await {
            let matched = localize(provider_key, api_key, kind, matched, first_language, chain).await;
            found = Some((provider_key.clone(), matched));
            break;
        }
    }
    let (primary_key, mut merged) = found?;
    if cascade {
        for (provider_key, api_key) in rest {
            if !wants_more(kind, &merged, first_language, &primary_key, providers) {
                break;
            }
            let Some(other) = try_provider(provider_key, api_key, target, first_language).await
            else {
                continue;
            };
            fold_in(&mut merged, &primary_key, provider_key, api_key, kind, other, chain, first_language, target).await;
        }
    }
    Some((primary_key, merged))
}

/// Whether the match still lacks a key field (synopsis, poster, genres),
/// a title in the first metadata language, (Faza 24) a cast the server
/// can store while TMDB is enabled, or (Faza 50) a series has no season
/// with a poster of its own.
fn wants_more(
    kind: MediaKind,
    merged: &ProviderMatch,
    first_language: &str,
    primary_key: &str,
    providers: &[(String, String)],
) -> bool {
    !metadata_cascade::missing_key_fields(merged).is_empty()
        || (kind == MediaKind::Series && merged.seasons.iter().all(|s| s.poster_url.is_none()))
        || metadata_cascade::needs_local_title(merged, first_language)
        || (!metadata_cascade::has_usable_people(merged, primary_key)
            && providers.iter().any(|(k, _)| k == metadata_cascade::PEOPLE_SOURCE))
}

/// One more plugin's match folded into `merged`: its gaps filled
/// ([`metadata_cascade::fill_from`]), and a translated title when `merged`
/// has none ([`metadata_cascade::fill_title`]) — only when `other` is the
/// same production ([`metadata_cascade::consistent`]).
#[allow(clippy::too_many_arguments)]
async fn fold_in(
    merged: &mut ProviderMatch,
    primary_key: &str,
    provider_key: &str,
    api_key: &str,
    kind: MediaKind,
    other: ProviderMatch,
    chain: &[String],
    first_language: &str,
    target: &EnrichTarget,
) {
    if !metadata_cascade::consistent(&merged.fields, &other.fields) {
        tracing::info!(
            primary = %primary_key,
            provider = %provider_key,
            ?target,
            "another plugin matched a different title (ids or year differ) — not used to fill gaps"
        );
        return;
    }
    let other = if metadata_cascade::is_missing(merged, "overview") {
        localize(provider_key, api_key, kind, other, first_language, chain).await
    } else {
        other
    };
    // Faza 50: every plugin's extra data is kept under its own key.
    if let Some(extra) = other.fields.get(extended::KEY).and_then(|e| e.as_object()).cloned()
        && let Some(fields) = merged.fields.as_object_mut()
        && let Some(all) = fields.entry(extended::KEY).or_insert_with(|| serde_json::json!({})).as_object_mut()
    {
        for (provider, kinds) in extra {
            all.entry(provider).or_insert(kinds);
        }
    }
    let mut filled = metadata_cascade::fill_from(merged, &other, provider_key);
    if metadata_cascade::fill_title(merged, &other, provider_key, first_language) {
        filled.push("title");
    }
    if !filled.contains(&"people") && metadata_cascade::take_people(merged, &other, provider_key, primary_key) {
        filled.push("people");
    }
    if !filled.is_empty() {
        tracing::info!(
            primary = %primary_key,
            provider = %provider_key,
            ?filled,
            "metadata gaps filled from the next plugin"
        );
    }
}

/// Faza 22: a plugin's match for a production known by id, never by a
/// title search: the plugin's own stored id, the one another plugin
/// reported for it (TMDB knows the TheTVDB and IMDb ids), else the IMDb id
/// mapped by the plugin (TMDB, TheTVDB, OMDb can).
async fn lookup_known(
    provider_key: &str,
    api_key: &str,
    kind: MediaKind,
    stored: &BTreeMap<String, String>,
    merged: Option<&ProviderMatch>,
    language: &str,
) -> Option<ProviderMatch> {
    let provider = provider_registry::build_provider(provider_key, api_key)?;
    let own = stored
        .get(provider_key)
        .cloned()
        .or_else(|| merged.and_then(|m| metadata_cascade::own_id(m, provider_key)));
    let id = match own {
        Some(id) => id,
        None => {
            let imdb = stored
                .get("imdb")
                .cloned()
                .or_else(|| merged.and_then(|m| metadata_cascade::own_id(m, "imdb")))?;
            match provider.lookup_by_id(kind, &DirectId::Imdb(imdb), language).await {
                Ok(Some(candidate)) => candidate.provider_id,
                Ok(None) => return None,
                Err(err) => {
                    lookup_failed(provider_key, "lookup by IMDb id failed", &err);
                    return None;
                }
            }
        }
    };
    match provider.lookup(kind, &id, language).await {
        Ok(Some(matched)) => Some(matched),
        Ok(None) => {
            tracing::info!(provider = provider_key, id, "the plugin does not know this id");
            None
        }
        Err(err) => {
            lookup_failed(provider_key, "metadata lookup by id failed", &err);
            None
        }
    }
}

/// Faza 22: the match of an item that already has ids. The first plugin
/// (`pinned`, the one that matched last first) that knows its id is the
/// base, the others fill gaps by their ids — no plugin searches by title.
/// With `ids_locked`, the stored ids are kept exactly.
#[allow(clippy::too_many_arguments)]
async fn find_by_ids(
    providers: &[(String, String)],
    target: &EnrichTarget,
    pinned: &[String],
    stored: &BTreeMap<String, String>,
    ids_locked: bool,
    chain: &[String],
    first_language: &str,
    cascade: bool,
) -> Option<Found> {
    let kind = kind_of(target);
    let api_of = |key: &str| providers.iter().find(|(k, _)| k == key).map(|(_, api)| api.as_str());
    let mut found = None;
    for key in pinned {
        let Some(api_key) = api_of(key) else { continue };
        if let Some(matched) = lookup_known(key, api_key, kind, stored, None, first_language).await {
            let matched = localize(key, api_key, kind, matched, first_language, chain).await;
            found = Some((key.clone(), matched));
            break;
        }
    }
    let (primary_key, mut merged) = found?;
    if cascade {
        merged = complete_by_ids(providers, target, &primary_key, merged, stored, chain, first_language).await;
    }
    if ids_locked {
        metadata_cascade::enforce_ids(&mut merged, stored);
    }
    Some((primary_key, merged))
}

/// The services whose numbers get mixed up in names: `[tmdbid-319295]` where
/// 319295 is TheTVDB's number of the series.
const MIXED_UP: [(&str, &str); 2] = [("tmdb", "tvdb"), ("tvdb", "tmdb")];

fn fit_of(claim: &Claim, matched: &ProviderMatch) -> Fit {
    let titles: Vec<&str> = ["title", "original_title"].iter().filter_map(|f| matched.fields.get(*f)?.as_str()).collect();
    claim.fit(&titles, metadata_cascade::year_of(&matched.fields).and_then(|y| i32::try_from(y).ok()))
}

fn refused_id(kind: &str, id: &str, matched: &ProviderMatch) -> RefusedId {
    let text = |field: &str| matched.fields.get(field).and_then(|t| t.as_str()).filter(|t| !t.trim().is_empty());
    RefusedId {
        kind: kind.to_owned(),
        id: id.to_owned(),
        title: text("title").or_else(|| text("original_title")).unwrap_or_default().to_owned(),
        year: metadata_cascade::year_of(&matched.fields).and_then(|y| i32::try_from(y).ok()),
    }
}

/// Faza 51: holds the ids in a name against the rest of that name. The id
/// wins, whatever its production is called, unless something else is the
/// title the name says: the same number at the other service (TheTVDB's
/// written as TMDB's), another id of the name, or the exact title and year.
/// Then the id is another production's and is refused from now on.
#[allow(clippy::too_many_arguments)]
async fn settle_name_ids(
    providers: &[(String, String)],
    target: &EnrichTarget,
    claim: &Claim,
    identity: &lisek_db::identity::StoredIdentity,
    found: Option<Found>,
    chain: &[String],
    first_language: &str,
    cascade: bool,
) -> Answer {
    let Some((provider_key, matched)) = found else { return Answer::default() };
    let kind = kind_of(target);
    let api_of = |key: &str| providers.iter().find(|(k, _)| k == key).map(|(_, api)| api.as_str());
    let named = &identity.named;
    let fit = fit_of(claim, &matched);

    if fit == Fit::Same {
        // The match is right; an id of the name it does not have may not be.
        let mut refused = Vec::new();
        for (id_kind, id) in named {
            let Some(api_key) = api_of(id_kind).filter(|_| metadata_cascade::own_id(&matched, id_kind).as_ref() != Some(id)) else { continue };
            let ids = BTreeMap::from([(id_kind.clone(), id.clone())]);
            if let Some(other) = lookup_known(id_kind, api_key, kind, &ids, None, first_language).await
                && matches!(fit_of(claim, &other), Fit::Unlike | Fit::Other)
                && !metadata_cascade::consistent(&matched.fields, &other.fields)
            {
                refused.push(refused_id(id_kind, id, &other));
            }
        }
        if refused.is_empty() {
            return Answer { found: Some((provider_key, matched)), refused };
        }
        told_apart(target, &refused, &provider_key);
        let matched = if cascade {
            // Without the wrong id the other plugins find their own entry.
            let ids = identity.ids.iter().filter(|(k, v)| !refused.iter().any(|r| (&r.kind, &r.id) == (*k, *v))).map(|(k, v)| (k.clone(), v.clone())).collect();
            complete_by_ids(providers, target, &provider_key, matched, &ids, chain, first_language).await
        } else {
            matched
        };
        return Answer { found: Some((provider_key, matched)), refused };
    }

    let wrong: Vec<(&String, &String)> = named.iter().filter(|(k, id)| metadata_cascade::own_id(&matched, k).as_ref() == Some(*id)).collect();
    if fit == Fit::Unsure || wrong.is_empty() {
        return Answer { found: Some((provider_key, matched)), refused: Vec::new() };
    }
    let rest: BTreeMap<String, String> = named.iter().filter(|(k, _)| !wrong.iter().any(|(w, _)| w == k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut tries: Vec<(&str, BTreeMap<String, String>)> = Vec::new();
    for (written, meant) in MIXED_UP {
        if !rest.is_empty() {
            tries.push((written, rest.clone()));
        }
        if let Some(id) = named.get(written).filter(|_| !named.contains_key(meant)) {
            tries.push((meant, BTreeMap::from([(meant.to_owned(), id.clone())])));
        }
    }
    let mut better = None;
    for (key, ids) in tries {
        let Some(api_key) = api_of(key) else { continue };
        if let Some(other) = lookup_known(key, api_key, kind, &ids, None, first_language).await
            && fit_of(claim, &other) == Fit::Same
        {
            let mut other = localize(key, api_key, kind, other, first_language, chain).await;
            if cascade {
                other = complete_by_ids(providers, target, key, other, &ids, chain, first_language).await;
            }
            better = Some((key.to_owned(), other));
            break;
        }
    }
    if better.is_none() && fit == Fit::Other {
        let year = claim.year.map(i64::from);
        better = find_complete(providers, target, chain, first_language, cascade).await.filter(|(_, other)| {
            fit_of(claim, other) == Fit::Same && year.is_some() && metadata_cascade::year_of(&other.fields).is_some()
        });
    }
    match better {
        Some(better) => {
            let refused: Vec<RefusedId> = wrong.iter().map(|(k, id)| refused_id(k, id, &matched)).collect();
            told_apart(target, &refused, &better.0);
            Answer { found: Some(better), refused }
        }
        None => Answer { found: Some((provider_key, matched)), refused: Vec::new() },
    }
}

fn told_apart(target: &EnrichTarget, refused: &[RefusedId], provider: &str) {
    tracing::info!(?target, ?refused, provider, "an id in the name is another production's — the one the name says is used");
}

/// The cascade of a match found by id ([`find_by_ids`], Fix match): the
/// other plugins fill its gaps by their ids only, never by a title search.
pub(crate) async fn complete_by_ids(
    providers: &[(String, String)],
    target: &EnrichTarget,
    primary_key: &str,
    mut merged: ProviderMatch,
    stored: &BTreeMap<String, String>,
    chain: &[String],
    first_language: &str,
) -> ProviderMatch {
    let kind = kind_of(target);
    for (provider_key, api_key) in providers {
        if provider_key == primary_key {
            continue;
        }
        if !wants_more(kind, &merged, first_language, primary_key, providers) {
            break;
        }
        let Some(other) =
            lookup_known(provider_key, api_key, kind, stored, Some(&merged), first_language).await
        else {
            continue;
        };
        fold_in(&mut merged, primary_key, provider_key, api_key, kind, other, chain, first_language, target).await;
    }
    merged
}

/// Where a provider match's poster/backdrop should be written inside the
/// media folder itself — `None` when the library has media-folder saving
/// turned off, or when `file_path` unexpectedly has no parent directory
/// (never true for a real scanned file, but this stays a clean `None`
/// rather than a panic either way). `filename` is the caller-chosen
/// media-folder filename (`"poster.jpg"`, `"backdrop.jpg"`).
fn media_folder_destination(
    file_path: &Path,
    filename: &str,
    save_in_media_folder: bool,
) -> Option<PathBuf> {
    if !save_in_media_folder {
        return None;
    }
    file_path.parent().map(|dir| dir.join(filename))
}

/// A series' artwork (`poster.jpg`, `backdrop.jpg`, `logo.png`, season
/// posters) goes into the series folder, never a season folder.
fn series_folder_destination(
    episode_file: &Path,
    filename: &str,
    save_in_media_folder: bool,
) -> Option<PathBuf> {
    if !save_in_media_folder {
        return None;
    }
    layout::series_folder(episode_file).map(|dir| dir.join(filename))
}

/// One season with its episodes from the provider in `language`, once per
/// pass (`None`: the lookup failed).
async fn season_of(
    cache: &mut EnrichCache,
    provider_key: &str,
    api_key: &str,
    series_id: &str,
    season: i32,
    language: &str,
) -> Option<Arc<ProviderSeasonDetails>> {
    let key = (provider_key.to_owned(), series_id.to_owned(), season, language.to_owned());
    if !cache.seasons.contains_key(&key) {
        let found = match provider_registry::build_provider(provider_key, api_key) {
            Some(provider) => match provider.season_details(series_id, season, language).await {
                Ok(details) => Some(Arc::new(details)),
                Err(err) => {
                    lookup_failed(provider_key, "season lookup failed", &err);
                    None
                }
            },
            None => None,
        };
        cache.seasons.insert(key.clone(), found);
    }
    cache.seasons.get(&key)?.clone()
}

/// The plugins that can tell about the seasons of a match: the one that
/// matched, then every other enabled one whose id for the series is known.
fn season_sources<'a>(
    providers: &'a [(String, String)],
    primary_key: &str,
    fields: &serde_json::Value,
) -> Vec<(&'a str, &'a str, String)> {
    let mut found: Vec<(&str, &str, String)> = Vec::new();
    let first = providers.iter().filter(|(k, _)| k == primary_key);
    for (key, api_key) in first.chain(providers.iter().filter(|(k, _)| k != primary_key)) {
        if let Some(id) = metadata_cascade::own_id_in(fields, key) {
            found.push((key, api_key, id));
        }
    }
    found
}

fn episode_title(episodes: &[ProviderEpisode], place: &lisek_db::seasons::Placement) -> Option<String> {
    let episode = episodes.iter().find(|e| e.episode == place.episode)?;
    match place.end_episode {
        Some(end) if end > place.episode => {
            let titles: Vec<&str> = (place.episode..=end)
                .filter_map(|n| episodes.iter().find(|e| e.episode == n)?.title.as_deref())
                .filter(|t| !t.trim().is_empty())
                .collect();
            (!titles.is_empty()).then(|| titles.join(" / "))
        }
        _ => episode.title.clone().filter(|t| !t.trim().is_empty()),
    }
}

/// The provider's facts about one episode (for a double episode, the first
/// one), as `provider_data.episode`: title, overview, runtime_minutes,
/// rating, still_url, air_date. `None` when the provider has none or the
/// season lookup failed (the episode then keeps what it had).
///
/// Faza 21: asked in the metadata language order (`chain`, `language`
/// when empty); a title or synopsis missing in one language comes from
/// the next. The other facts come from the first language that knows
/// the episode.
///
/// Faza 50: `sources` ([`season_sources`]) are asked in turn: a plugin that
/// does not know the episode (AniList has no episodes at all) leaves it to
/// the next one whose id for the series is known.
async fn episode_facts(
    cache: &mut EnrichCache,
    sources: &[(&str, &str, String)],
    language: &str,
    chain: &[String],
    series_fields: &serde_json::Value,
    place: &lisek_db::seasons::Placement,
) -> Option<serde_json::Value> {
    let original = series_fields
        .get("original_language")
        .and_then(|v| v.as_str());
    let mut languages = metadata_cascade::resolve_chain(chain, original);
    if !languages.iter().any(|l| l == language) {
        languages.insert(0, language.to_owned());
    }
    let mut base: Option<ProviderEpisode> = None;
    let mut title: Option<String> = None;
    let mut overview: Option<String> = None;
    for (provider_key, api_key, series_id) in sources {
        for code in &languages {
            if base.is_some() && title.is_some() && overview.is_some() {
                break;
            }
            let Some(details) = season_of(cache, provider_key, api_key, series_id, place.season, code).await else {
                continue;
            };
            let Some(episode) = details.episodes.iter().find(|e| e.episode == place.episode) else {
                continue;
            };
            if title.is_none() {
                title = episode_title(&details.episodes, place);
            }
            if overview.is_none() {
                overview = episode.overview.clone().filter(|o| !o.trim().is_empty());
            }
            if base.is_none() {
                base = Some(episode.clone());
            }
        }
        if base.is_some() {
            break;
        }
    }
    let episode = base?;
    Some(serde_json::json!({
        "title": title,
        "overview": overview,
        "runtime_minutes": episode.runtime_minutes,
        "rating": episode.rating,
        "still_url": episode.still_url,
        "air_date": episode.air_date,
    }))
}

/// The episode's still, in the local cache only.
async fn sync_episode_still(
    http: &reqwest::Client,
    config_dir: &Path,
    item_id: Uuid,
    previous: Option<String>,
    wanted: Option<&str>,
) {
    let path = layout::episode_still_path(config_dir, &item_id.to_string());
    let label = item_id.to_string();
    let _ = sync_artwork(http, &path, &label, previous, wanted).await;
}

/// Faza 50: what is known about one season on disk. The season's own
/// answer ([`season_of`]) goes before the list that came with the series:
/// its poster was chosen by language and votes. While there is no poster,
/// the other plugins with a known id are asked. The flag: every lookup
/// answered, so "no poster" means the providers have none.
async fn season_facts(
    cache: &mut EnrichCache,
    sources: &[(&str, &str, String)],
    language: &str,
    listed: Option<&ProviderSeason>,
    number: i32,
) -> (Option<ProviderSeason>, bool) {
    let filled = |v: &Option<String>| v.as_deref().is_some_and(|t| !t.trim().is_empty());
    let mut season: Option<ProviderSeason> = None;
    let mut answered = true;
    for (provider_key, api_key, series_id) in sources {
        match season_of(cache, provider_key, api_key, series_id, number, language).await {
            Some(details) => {
                if let Some(found) = &details.season {
                    let known = season.get_or_insert_with(|| ProviderSeason { number, ..ProviderSeason::default() });
                    if !filled(&known.name) {
                        known.name = found.name.clone();
                    }
                    if !filled(&known.overview) {
                        known.overview = found.overview.clone();
                    }
                    if !filled(&known.poster_url) {
                        known.poster_url = found.poster_url.clone();
                    }
                    known.air_year = known.air_year.or(found.air_year);
                }
            }
            None => answered = false,
        }
        if season.as_ref().is_some_and(|s| filled(&s.poster_url)) || listed.is_some_and(|l| filled(&l.poster_url)) {
            break;
        }
    }
    match (season, listed) {
        (Some(mut own), Some(listed)) => {
            own.name = own.name.filter(|n| !n.trim().is_empty()).or_else(|| listed.name.clone());
            own.overview = own.overview.filter(|o| !o.trim().is_empty()).or_else(|| listed.overview.clone());
            own.poster_url = own.poster_url.filter(|p| !p.trim().is_empty()).or_else(|| listed.poster_url.clone());
            own.air_year = own.air_year.or(listed.air_year);
            (Some(own), answered)
        }
        (own, listed) => (own.or_else(|| listed.cloned()), answered),
    }
}

/// Once per series and pass: season names and posters from the provider
/// (`<series folder>/season01-poster.jpg`, or the local cache) and removal
/// of the copies of the series' artwork older versions wrote into season
/// folders.
#[allow(clippy::too_many_arguments)]
async fn sync_series_layout(
    cache: &mut EnrichCache,
    pool: &PgPool,
    http: &reqwest::Client,
    config_dir: &Path,
    series_id: Uuid,
    target: &EnrichTarget,
    file_path: &Path,
    save_in_media_folder: bool,
    matched: &ProviderMatch,
    sources: &[(&str, &str, String)],
    language: &str,
) {
    let (stored, files) = match lisek_db::seasons::series_layout(pool, series_id).await {
        Ok(layout) => layout,
        Err(err) => {
            tracing::warn!(%series_id, %err, "cannot read the seasons of a series");
            return;
        }
    };
    let series_dir = layout::series_folder(file_path);
    let series_key = series_id.to_string();
    for season in &stored {
        let listed = matched.seasons.iter().find(|s| s.number == season.number);
        let (provided, answered) = season_facts(cache, sources, language, listed, season.number).await;
        if let Some(p) = &provided
            && let Err(err) = lisek_db::seasons::set_season_metadata(
                pool,
                series_id,
                season.number,
                p.name.as_deref(),
                p.overview.as_deref(),
                p.air_year,
            )
            .await
        {
            tracing::warn!(%series_id, season = season.number, %err, "cannot save season metadata");
        }
        // A poster replaced by hand stays.
        if season.locked_fields.iter().any(|f| f == "poster") {
            continue;
        }
        let wanted = provided.as_ref().and_then(|p| p.poster_url.as_deref());
        // No season data at all or a failed lookup: keep whatever poster is
        // there.
        if wanted.is_none() && (!answered || (provided.is_none() && matched.seasons.is_empty())) {
            continue;
        }
        let name = layout::season_poster_name(season.number);
        let media_dest = save_in_media_folder
            .then(|| series_dir.as_ref().map(|d| d.join(&name)))
            .flatten();
        let cache_dest = layout::season_poster_cache_path(config_dir, &series_key, season.number);
        let Some(url) = wanted else {
            if season.poster_url.is_some() {
                let _ = tokio::fs::remove_file(&cache_dest).await;
                if let Some(dest) = &media_dest {
                    let _ = tokio::fs::remove_file(dest).await;
                }
                let _ = lisek_db::seasons::set_season_poster_url(pool, series_id, season.number, None).await;
            }
            continue;
        };
        let on_disk = match &media_dest {
            Some(dest) => tokio::fs::try_exists(dest).await.unwrap_or(false),
            None => false,
        } || tokio::fs::try_exists(&cache_dest).await.unwrap_or(false);
        if season.poster_url.as_deref() == Some(url) && on_disk {
            continue;
        }
        let bytes = match cache.image(http, target, url).await {
            Ok(bytes) => bytes,
            Err(err) => {
                tracing::warn!(%series_id, season = season.number, %err, "cannot download a season poster");
                continue;
            }
        };
        match store_image(&bytes, media_dest.as_deref(), &cache_dest).await {
            Ok(_) => {
                tracing::debug!(%series_id, season = season.number, file = name, "season poster saved");
                let _ = lisek_db::seasons::set_season_poster_url(pool, series_id, season.number, Some(url)).await;
            }
            Err(err) => tracing::warn!(%series_id, season = season.number, %err, "cannot save a season poster"),
        }
    }
    if save_in_media_folder && let Some(series_dir) = series_dir {
        remove_legacy_season_artwork(&series_dir, &files).await;
    }
}

/// Removes the files of the given seasons' posters ("Fix match").
pub(crate) async fn remove_season_posters(config_dir: &Path, series_id: Uuid, series_dir: Option<&Path>, seasons: &[i32]) {
    let key = series_id.to_string();
    for season in seasons {
        let _ = tokio::fs::remove_file(layout::season_poster_cache_path(config_dir, &key, *season)).await;
        if let Some(dir) = series_dir {
            let _ = tokio::fs::remove_file(dir.join(layout::season_poster_name(*season))).await;
        }
    }
}

/// Before Faza 10 the series' `poster.jpg`/`backdrop.jpg`/`logo.png` were
/// written next to the episodes, i.e. into every season folder. A copy
/// identical to the one now in the series folder is removed; anything
/// else (an administrator's own season poster) stays.
async fn remove_legacy_season_artwork(series_dir: &Path, episode_files: &[String]) {
    let mut folders: Vec<PathBuf> = episode_files
        .iter()
        .filter_map(|f| Path::new(f).parent().map(Path::to_path_buf))
        .filter(|dir| dir != series_dir)
        .collect();
    folders.sort();
    folders.dedup();
    for folder in folders {
        for name in layout::LEGACY_SEASON_FOLDER_FILES {
            let old = folder.join(name);
            let Ok(old_bytes) = tokio::fs::read(&old).await else { continue };
            let Ok(current) = tokio::fs::read(series_dir.join(name)).await else { continue };
            if old_bytes == current {
                match tokio::fs::remove_file(&old).await {
                    Ok(()) => tracing::info!(file = %old.display(), "removed a copy of the series artwork from a season folder"),
                    Err(err) => tracing::warn!(file = %old.display(), %err, "cannot remove old artwork from a season folder"),
                }
            }
        }
    }
}

/// Memo for one enrichment pass. A scan of a 20-episode season used to
/// search the provider 20 times and download the same three images 20
/// times; with this, once.
///
/// Only series lookups are memoized (a movie target is unique per item).
/// Image bytes are kept only for the series currently being processed —
/// callers pass targets grouped by series (`persist_scan_results` and
/// `list_unlocked_items_for_refresh` both sort that way) — so memory stays
/// bounded by one show's artwork.
/// `(target, forced_provider, stored ids, what the name says)` — a forced
/// provider, other ids or another folder change the answer.
type LookupKey = (EnrichTarget, Option<String>, Vec<(String, String)>, Claim);
/// `(provider_key, match)`.
type Found = (String, ProviderMatch);

/// What a lookup came to: the match, and the ids in the name that turned out
/// to be another production's (Faza 51).
#[derive(Debug, Clone, Default)]
struct Answer {
    found: Option<Found>,
    refused: Vec<RefusedId>,
}

#[derive(Default)]
pub struct EnrichCache {
    lookups: HashMap<LookupKey, Answer>,
    images_for: Option<EnrichTarget>,
    images: HashMap<String, Arc<Vec<u8>>>,
    /// Media-folder files written this pass. Episodes in one season folder
    /// share `poster.jpg`; it is written once.
    written: HashSet<PathBuf>,
    /// Collections whose artwork was checked this pass (every film of a
    /// collection names the same images).
    collections_done: HashSet<Uuid>,
    /// People whose profile photo was checked this pass (an actor of a
    /// series is credited on every episode).
    people_done: HashSet<Uuid>,
    /// Series whose season data, season posters and legacy artwork were
    /// handled this pass.
    series_done: HashSet<Uuid>,
    /// Films and series whose extra data was stored this pass.
    extra_done: HashSet<Uuid>,
    /// A season with its episodes from the provider, once per pass:
    /// `(provider, series id, season, language)`; `None`: lookup failed.
    seasons: HashMap<(String, String, i32, String), Option<Arc<ProviderSeasonDetails>>>,
    /// Faza 21: the metadata language order in effect, read once per pass.
    languages: Option<Vec<String>>,
    /// Faza 51: whether items take their provider's title.
    provider_titles: Option<bool>,
}

impl EnrichCache {
    /// The metadata language order (`metadata_cascade::effective_chain`):
    /// the administrator's, or `fallback` (the server's default
    /// language), English, the original language.
    pub(crate) async fn language_chain(&mut self, pool: &PgPool, fallback: &str) -> Vec<String> {
        if self.languages.is_none() {
            let stored = lisek_db::profiles::metadata_languages(pool)
                .await
                .unwrap_or_default();
            self.languages = Some(metadata_cascade::effective_chain(&stored, fallback));
        }
        self.languages.clone().unwrap_or_default()
    }

    async fn provider_titles(&mut self, pool: &PgPool) -> bool {
        if self.provider_titles.is_none() {
            self.provider_titles = Some(lisek_db::health::settings(pool).await.unwrap_or_default().provider_titles);
        }
        self.provider_titles.unwrap_or(true)
    }

    async fn image(
        &mut self,
        http: &reqwest::Client,
        target: &EnrichTarget,
        url: &str,
    ) -> Result<Arc<Vec<u8>>, lisek_metadata::image_cache::ImageCacheError> {
        let cacheable = matches!(target, EnrichTarget::Series { .. });
        if cacheable && self.images_for.as_ref() != Some(target) {
            self.images.clear();
            self.images_for = Some(target.clone());
        }
        if let Some(bytes) = self.images.get(url) {
            return Ok(bytes.clone());
        }
        if !crate::http_client::picture_address_ok(url) {
            return Err(lisek_metadata::image_cache::ImageCacheError::Refused("the address is not a public one"));
        }
        let bytes = Arc::new(fetch_image(http, url).await?);
        if cacheable {
            self.images.insert(url.to_owned(), bytes.clone());
        }
        Ok(bytes)
    }
}

/// Tries `providers` (an admin- or library-priority-ordered
/// `(provider_key, api_key)` list — see `scan_jobs::scan_library` for where
/// that ordering itself comes from) in order for `target`, stopping at the
/// first match; merges its fields into `item_id`'s `media_items` row and
/// saves its poster/backdrop.
///
/// `forced_provider`, when set (the metadata editor's per-item override —
/// see `lisek_db::MediaItemDetail`), replaces the whole `providers` list
/// with just that one provider's entry looked up out of it by key: a
/// forced provider that isn't currently enabled/configured (missing from
/// `providers` entirely) means this item is skipped this round rather than
/// silently falling back to the normal priority order, which would defeat
/// the point of forcing it in the first place. Individual `locked_fields`
/// protection (`overview` specifically) needs no parameter here at all —
/// `lisek_db::attach_provider_metadata` reads that column live off the row
/// it's updating; see that function's own doc comment.
///
/// `file_path` is the scanned video file's own on-disk path — used to
/// derive the media-folder destination (`poster.jpg`/`backdrop.jpg` beside
/// it) when `save_in_media_folder` is `true` (the library's own setting;
/// see `lisek_core::Library::save_metadata_in_media_folder`). `config_dir`
/// is always used as the local cache: either as the sole destination when
/// `save_in_media_folder` is `false`, or as the automatic fallback when a
/// media-folder write is denied. Either poster or backdrop falling back
/// (not simply "the setting was off") is persisted onto the item's
/// `metadata_fallback` flag via `lisek_db::set_metadata_fallback` — see that
/// function's own doc comment for why this is safe to call unconditionally
/// on every scan. `primary_language` is passed straight through to
/// whichever provider matches, as its own image-language priority (if it
/// has one) — the server's default language (`lisek_db::profiles`).
///
/// A failed image download/write is logged and otherwise ignored — the
/// text metadata it's paired with is still worth keeping even if the
/// picture didn't come down this time. The returned [`EnrichOutcome`] is
/// how the caller (`scan_jobs::scan_library`) rolls per-item results up into a
/// scan-wide count instead of that information only ever existing as
/// scattered log lines — see that type's own doc comment for why this
/// exists.
///
/// `cache` shares lookups and downloads across the items of one pass; see
/// [`EnrichCache`].
#[allow(clippy::too_many_arguments)]
pub async fn enrich_item_cached(
    cache: &mut EnrichCache,
    pool: &PgPool,
    http: &reqwest::Client,
    config_dir: &Path,
    providers: &[(String, String)],
    item_id: Uuid,
    target: &EnrichTarget,
    file_path: &Path,
    save_in_media_folder: bool,
    primary_language: &str,
    forced_provider: Option<&str>,
) -> EnrichOutcome {
    let forced;
    let providers: &[(String, String)] = match forced_provider {
        Some(key) => {
            let Some(entry) = providers.iter().find(|(k, _)| k == key) else {
                tracing::warn!(
                    %item_id,
                    forced_provider = key,
                    "item has a forced provider that isn't currently enabled/configured — \
                     skipping enrichment this round rather than falling back to the priority list"
                );
                return EnrichOutcome::default();
            };
            forced = [entry.clone()];
            &forced
        }
        None => providers,
    };

    let chain = cache.language_chain(pool, primary_language).await;
    let first_language = metadata_cascade::first_language(&chain, primary_language);

    // Faza 22: an item matched before is asked for by its ids only; an
    // item an administrator edited without ids is not searched by its
    // (possibly renamed) title at all.
    let identity = match lisek_db::identity::stored_identity(pool, item_id).await {
        Ok(identity) => identity,
        Err(err) => {
            tracing::warn!(%item_id, %err, "cannot read the item's stored ids; skipping enrichment");
            return EnrichOutcome::default();
        }
    };
    let pinned = pinned_providers(providers, &identity);
    if pinned.is_empty() && !identity.ids.is_empty() && identity.ids_locked {
        tracing::info!(
            %item_id,
            ids = ?identity.ids,
            "the item's locked ids belong to no enabled plugin — not searching by title"
        );
        return EnrichOutcome::default();
    }
    if pinned.is_empty() && identity.edited {
        tracing::info!(
            %item_id,
            ?target,
            "the item was edited by hand and has no plugin id — not searching by its title"
        );
        return EnrichOutcome::default();
    }

    // Faza 51: what the name says, to hold an id written into it against.
    let claim = match target {
        EnrichTarget::Series { title, year } => Claim::of_series(identity.folder.as_deref().map(Path::new), title, *year),
        EnrichTarget::Movie { year, .. } => Claim::of_film(file_path, *year, chrono::Datelike::year(&chrono::Utc::now())),
    };
    let memo_key = (
        target.clone(),
        forced_provider.map(str::to_owned),
        identity.ids.iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>(),
        claim.clone(),
    );
    let Answer { found, refused } = match cache.lookups.get(&memo_key) {
        Some(answer) => answer.clone(),
        None => {
            let found = if pinned.is_empty() {
                find_complete(providers, target, &chain, &first_language, forced_provider.is_none()).await
            } else {
                let found = find_by_ids(
                    providers,
                    target,
                    &pinned,
                    &identity.ids,
                    identity.ids_locked,
                    &chain,
                    &first_language,
                    forced_provider.is_none(),
                )
                .await;
                if found.is_none() && identity.from_name {
                    // An id in a file's name nobody knows (a typo, or of a
                    // plugin that is off): the title may still find it, as
                    // long as the answer does not contradict the name.
                    find_complete(providers, target, &chain, &first_language, forced_provider.is_none())
                        .await
                        .filter(|(_, m)| metadata_cascade::agrees_with_ids(&m.fields, &identity.ids))
                } else {
                    if found.is_none() {
                        tracing::info!(
                            %item_id,
                            ids = ?identity.ids,
                            "no plugin answered for the stored ids — the item keeps its metadata"
                        );
                    }
                    found
                }
            };
            if found.is_none() {
                tracing::info!(%item_id, ?target, providers = providers.len(), "no metadata provider knows this title");
            }
            let answer = if identity.ids_locked || identity.named.is_empty() {
                Answer { found, refused: Vec::new() }
            } else {
                settle_name_ids(providers, target, &claim, &identity, found, &chain, &first_language, forced_provider.is_none()).await
            };
            if matches!(target, EnrichTarget::Series { .. }) {
                cache.lookups.insert(memo_key, answer.clone());
            }
            answer
        }
    };
    if !refused.is_empty()
        && let Err(err) = lisek_db::identity::refuse_name_ids(pool, item_id, &refused).await
    {
        tracing::warn!(%item_id, %err, "cannot note that an id in the name is another production's");
    }
    let Some((provider_key, matched)) = found else {
        return EnrichOutcome::default();
    };
    let sure = !pinned.is_empty() || crate::titles::same_title(target, &matched);
    if sure
        && cache.provider_titles(pool).await
        && let Some(title) = crate::titles::provider_title(target, &matched, &first_language).or_else(|| crate::titles::title_of_name(target, &claim, &refused))
        && let Err(err) = lisek_db::titles::apply_provider_title(pool, item_id, &title).await
    {
        tracing::warn!(%item_id, %err, "cannot save the provider's title");
    }
    apply_match(
        cache,
        pool,
        http,
        config_dir,
        item_id,
        target,
        file_path,
        save_in_media_folder,
        &provider_key,
        providers,
        &first_language,
        &matched,
    )
    .await
}

/// Plugins that say little of a film: a title in no stated language (the
/// English one, as a rule) and no collection. They fill gaps; another plugin
/// that knows the item goes before them, whatever the order.
const SPARSE: [&str; 2] = ["imdb", "omdb"];

/// Faza 22: the enabled plugins that know one of the item's stored ids:
/// the plugin of the last match first, then the administrator's order, and
/// the [`SPARSE`] ones last.
fn pinned_providers(
    providers: &[(String, String)],
    identity: &lisek_db::identity::StoredIdentity,
) -> Vec<String> {
    let sparse = |key: &String| SPARSE.contains(&key.as_str());
    let mut pinned: Vec<String> = Vec::new();
    if let Some(last) = &identity.provider
        && identity.ids.contains_key(last)
        && providers.iter().any(|(k, _)| k == last)
    {
        pinned.push(last.clone());
    }
    for (key, _) in providers {
        if identity.ids.contains_key(key) && !pinned.contains(key) {
            pinned.push(key.clone());
        }
    }
    // An IMDb id alone: these plugins find their own entry by it (Faza 51),
    // OMDb has no other.
    if identity.ids.contains_key("imdb") {
        let by_imdb = identity.from_name || pinned.iter().all(sparse);
        for (key, _) in providers {
            if matches!(key.as_str(), "tmdb" | "tvdb") && by_imdb && !pinned.contains(key) {
                pinned.push(key.clone());
            }
        }
        if providers.iter().any(|(k, _)| k == "omdb") && !pinned.iter().any(|k| k == "omdb") {
            pinned.push("omdb".to_owned());
        }
    }
    // Stable: the order within both groups stays.
    pinned.sort_by_key(sparse);
    pinned
}

/// Saves one provider match onto an item: its fields (`provider_data`),
/// the collection it names (movies) and its poster/backdrop/logo, written
/// next to the video or into the local cache. Shared by enrichment and
/// "Fix match" (`identify`).
///
/// Episodes (Faza 10): the series' artwork goes into the series folder
/// (the parent of `Season 01/`, Jellyfin's layout), season posters next to
/// it as `season01-poster.jpg`; the episode's own title, synopsis, runtime,
/// score and still come from the provider's season (asked for in
/// `language`) and the still is kept in the local cache, so
/// season folders hold only videos.
///
/// `providers`: the enabled ones with their keys, `provider_key` among
/// them; the others may know a season or an episode it does not.
#[allow(clippy::too_many_arguments)]
pub async fn apply_match(
    cache: &mut EnrichCache,
    pool: &PgPool,
    http: &reqwest::Client,
    config_dir: &Path,
    item_id: Uuid,
    target: &EnrichTarget,
    file_path: &Path,
    save_in_media_folder: bool,
    provider_key: &str,
    providers: &[(String, String)],
    language: &str,
    matched: &ProviderMatch,
) -> EnrichOutcome {
    tracing::debug!(
        %item_id,
        provider = provider_key,
        poster = matched.poster_url.is_some(),
        backdrop = matched.backdrop_url.is_some(),
        collection = matched.fields.get("collection").is_some_and(|c| !c.is_null()),
        "provider matched; saving metadata"
    );

    let is_series = matches!(target, EnrichTarget::Series { .. });
    let chain = if is_series {
        cache.language_chain(pool, language).await
    } else {
        Vec::new()
    };
    let placement = if is_series {
        lisek_db::seasons::placement(pool, item_id).await.ok().flatten()
    } else {
        None
    };
    // Faza 20: pictures an administrator replaced by hand stay (the item's
    // own locks, and those of its series).
    let locked = lisek_db::editor::effective_locked_fields(pool, item_id)
        .await
        .unwrap_or_default();
    let is_locked = |name: &str| locked.iter().any(|l| l == name);
    let mut fields = matched.fields.clone();
    let extra = extended::take(&mut fields);
    let sources = if is_series { season_sources(providers, provider_key, &matched.fields) } else { Vec::new() };
    let mut still_url = None;
    // Only an answer from the provider decides about the still; without one
    // the episode keeps what it has.
    let mut episode_known = false;
    if let Some(place) = &placement
        && let Some(episode) =
            episode_facts(cache, &sources, language, &chain, &matched.fields, place).await
    {
        still_url = episode.get("still_url").and_then(|u| u.as_str()).map(str::to_owned);
        episode_known = true;
        fields["episode"] = episode;
    }
    // The still on disk came from this URL (read before the match below
    // replaces it).
    let previous_still = match &placement {
        Some(_) => lisek_db::seasons::episode_still_url(pool, item_id).await.ok().flatten(),
        None => None,
    };
    let mut problems = Vec::new();
    let metadata_saved =
        match lisek_db::attach_provider_metadata(pool, item_id, provider_key, &fields).await {
            Ok(()) => true,
            Err(err) => {
                tracing::error!(%item_id, provider_key, %err, "failed to save provider metadata");
                problems.push("metadata_save_failed".to_string());
                false
            }
        };
    // Faza 50: what the plugins sent beyond the shown fields, once per film
    // or series.
    if !extra.is_empty() && cache.extra_done.insert(placement.as_ref().map_or(item_id, |p| p.series_id)) {
        crate::external_metadata::keep(pool, item_id, language, &extra).await;
    }
    // `episode_known` implies an episode (a placement).
    if episode_known && !is_locked("thumb") {
        sync_episode_still(http, config_dir, item_id, previous_still, still_url.as_deref()).await;
    }
    if matches!(target, EnrichTarget::Movie { .. }) {
        sync_collection(cache, pool, http, config_dir, item_id, provider_key, &matched.fields)
            .await;
    }
    // Faza 24: the cast's own plugin (TMDB may have filled it in the cascade).
    let people_source = metadata_cascade::people_source(matched, provider_key);
    sync_people(cache, pool, http, config_dir, item_id, people_source, matched.people.as_deref())
        .await;

    let mut used_fallback = false;
    let mut image_saved = false;
    let images: [(&Option<String>, &str, PathBuf, bool); 3] = [
        (&matched.poster_url, "poster.jpg", poster_cache_path(config_dir, item_id), true),
        (&matched.backdrop_url, "backdrop.jpg", backdrop_cache_path(config_dir, item_id), true),
        // A logo alone does not count as "an image was saved".
        (&matched.logo_url, "logo.png", logo_cache_path(config_dir, item_id), false),
    ];
    for (url, filename, fallback_dest, counts) in images {
        let Some(url) = url else { continue };
        if is_locked(image_kind(filename)) {
            tracing::debug!(%item_id, image = filename, "replaced by an administrator; kept");
            continue;
        }
        let media_dest = if is_series {
            series_folder_destination(file_path, filename, save_in_media_folder)
        } else {
            media_folder_destination(file_path, filename, save_in_media_folder)
        };
        if media_dest.as_ref().is_some_and(|dest| cache.written.contains(dest)) {
            image_saved |= counts;
            continue;
        }
        tracing::debug!(%item_id, image = filename, url, "downloading image");
        let bytes = match cache.image(http, target, url).await {
            Ok(bytes) => bytes,
            Err(err) => {
                // One line when a picture host is down, not one per item.
                let said = crate::logging::warn_rarely("image-download", || {
                    tracing::warn!(%item_id, %err, image = filename, "failed to download image (more of these in the next minutes are logged at debug level)");
                });
                if !said {
                    tracing::debug!(%item_id, %err, image = filename, "failed to download image");
                }
                problems.push(format!("{}_download_failed", image_kind(filename)));
                continue;
            }
        };
        match store_image(&bytes, media_dest.as_deref(), &fallback_dest).await {
            Ok(fell_back_to_cache) => {
                used_fallback |= fell_back_to_cache;
                image_saved |= counts;
                if let (false, Some(dest)) = (fell_back_to_cache, media_dest) {
                    cache.written.insert(dest);
                }
            }
            Err(err) => {
                tracing::warn!(%item_id, %err, image = filename, "failed to save image");
                problems.push(format!("{}_save_failed", image_kind(filename)));
            }
        }
    }

    if let Err(err) = lisek_db::set_metadata_fallback(pool, item_id, used_fallback).await {
        tracing::warn!(%item_id, %err, "failed to record metadata_fallback flag");
    }

    // After the series' own artwork is in the series folder: season
    // posters, and the old copies in season folders can be compared to it.
    if let Some(place) = &placement
        && cache.series_done.insert(place.series_id)
    {
        sync_series_layout(
            cache,
            pool,
            http,
            config_dir,
            place.series_id,
            target,
            file_path,
            save_in_media_folder,
            matched,
            &sources,
            language,
        )
        .await;
    }

    EnrichOutcome {
        matched: true,
        image_saved,
        metadata_saved,
        problems,
    }
}

/// `poster.jpg` -> `poster`.
fn image_kind(filename: &str) -> &str {
    filename.split('.').next().unwrap_or(filename)
}

/// Where a collection's own artwork is kept:
/// `config/metadata/collections/<id>/<file_name>`.
pub fn collection_image_path(config_dir: &Path, collection_id: Uuid, file_name: &str) -> PathBuf {
    config_dir
        .join("metadata")
        .join("collections")
        .join(collection_id.to_string())
        .join(file_name)
}

/// The collection a provider match names, as `fields.collection`:
/// `{"id": "10", "name": "...", "poster_url": ..., "backdrop_url": ...}`.
#[derive(Debug, PartialEq, Eq)]
enum CollectionField<'a> {
    /// No `collection` key: the provider could not tell (a failed lookup)
    /// — keep the film's current links.
    Unknown,
    /// `null`: the film belongs to no collection.
    None,
    Some {
        id: String,
        name: &'a str,
        poster_url: Option<&'a str>,
        backdrop_url: Option<&'a str>,
    },
}

fn collection_field(fields: &serde_json::Value) -> CollectionField<'_> {
    let Some(value) = fields.get("collection") else {
        return CollectionField::Unknown;
    };
    if value.is_null() {
        return CollectionField::None;
    }
    let id = match value.get("id") {
        Some(serde_json::Value::String(id)) if !id.is_empty() => id.clone(),
        Some(serde_json::Value::Number(id)) => id.to_string(),
        _ => return CollectionField::Unknown,
    };
    let Some(name) = value.get("name").and_then(|n| n.as_str()).filter(|n| !n.trim().is_empty())
    else {
        return CollectionField::Unknown;
    };
    let url = |key: &str| value.get(key).and_then(|u| u.as_str()).filter(|u| !u.is_empty());
    CollectionField::Some {
        id,
        name: name.trim(),
        poster_url: url("poster_url"),
        backdrop_url: url("backdrop_url"),
    }
}

/// Links a film to the collection its provider names (creating the
/// collection on first sight) and keeps the collection's artwork current.
/// Failures are logged; the film's own metadata is already saved.
async fn sync_collection(
    cache: &mut EnrichCache,
    pool: &PgPool,
    http: &reqwest::Client,
    config_dir: &Path,
    item_id: Uuid,
    provider_key: &str,
    fields: &serde_json::Value,
) {
    let (provider_id, name, poster_url, backdrop_url) = match collection_field(fields) {
        CollectionField::Unknown => return,
        CollectionField::None => {
            if let Err(err) = lisek_db::collections::unlink_item(pool, item_id, provider_key).await {
                tracing::warn!(%item_id, %err, "failed to remove a film from its collection");
            }
            return;
        }
        CollectionField::Some {
            id,
            name,
            poster_url,
            backdrop_url,
        } => (id, name, poster_url, backdrop_url),
    };
    let stored = match lisek_db::collections::upsert(pool, provider_key, &provider_id, name).await {
        Ok(stored) => stored,
        Err(err) => {
            tracing::warn!(%item_id, %err, collection = name, "failed to save collection");
            return;
        }
    };
    tracing::debug!(
        %item_id,
        collection_id = %stored.id,
        collection = name,
        provider_id,
        "linking film to collection"
    );
    if let Err(err) = lisek_db::collections::link_item(pool, stored.id, item_id).await {
        tracing::warn!(%item_id, %err, collection = name, "failed to link film to collection");
    }
    if !cache.collections_done.insert(stored.id) {
        return;
    }

    let poster = sync_artwork(
        http,
        &collection_image_path(config_dir, stored.id, "poster.jpg"),
        name,
        stored.poster_url.clone(),
        poster_url,
    )
    .await;
    let backdrop = sync_artwork(
        http,
        &collection_image_path(config_dir, stored.id, "backdrop.jpg"),
        name,
        stored.backdrop_url.clone(),
        backdrop_url,
    )
    .await;
    if (&poster, &backdrop) != (&stored.poster_url, &stored.backdrop_url)
        && let Err(err) = lisek_db::collections::set_artwork(
            pool,
            stored.id,
            poster.as_deref(),
            backdrop.as_deref(),
        )
        .await
    {
        tracing::warn!(collection = name, %err, "failed to record collection artwork");
    }
}

/// Brings one stored image (a collection's poster or backdrop, a person's
/// profile photo) on disk at `path` in line with the provider: keeps an
/// up-to-date file, downloads a new or changed one, removes one the
/// provider dropped. Returns the source URL now on disk. `label` only
/// names the image in the logs.
///
/// No `.await` inside a `match` guard here, on purpose. rustc 1.97
/// miscompiles `match array[i] { Some(x) if cond(x).await => .., Some(x)
/// => .. }` in an async fn: the element address is computed from an index
/// slot on the stack that is never written. In debug builds the first
/// image of the first collection read through a garbage index — on
/// Windows that crashed the whole server with STATUS_ACCESS_VIOLATION
/// right after a scan started (`artwork_sync_survives_a_dirty_stack`
/// guards against it coming back).
pub(crate) async fn sync_artwork(
    http: &reqwest::Client,
    path: &Path,
    label: &str,
    stored_url: Option<String>,
    wanted_url: Option<&str>,
) -> Option<String> {
    let Some(url) = wanted_url else {
        if stored_url.is_some() {
            tracing::debug!(label, path = %path.display(), "provider dropped this image");
        }
        let _ = tokio::fs::remove_file(path).await;
        return None;
    };
    let unchanged = stored_url.as_deref() == Some(url);
    if unchanged && tokio::fs::try_exists(path).await.unwrap_or(false) {
        return stored_url;
    }
    if !crate::http_client::picture_address_ok(url) {
        tracing::warn!(label, "the provider's picture address is not a public one; refused");
        return stored_url;
    }
    tracing::debug!(label, url, path = %path.display(), "downloading artwork");
    match download_image(http, url, path).await {
        Ok(()) => Some(url.to_owned()),
        Err(err) => {
            tracing::warn!(label, %err, path = %path.display(), "failed to download artwork");
            // Whatever was on disk before is still there.
            stored_url
        }
    }
}

/// Where a person's profile photo is kept:
/// `config/metadata/people/<id>/profile.jpg`.
pub fn person_image_path(config_dir: &Path, person_id: Uuid) -> PathBuf {
    config_dir
        .join("metadata")
        .join("people")
        .join(person_id.to_string())
        .join("profile.jpg")
}

/// The URL to compare against the stored one: TMDB serves one picture in
/// several sizes (`/t/p/w185/x.jpg`, `/t/p/h632/x.jpg`), and the person
/// page may have stored a larger size of the same picture the credits now
/// name — that is no reason to download it again.
fn same_picture_or<'a>(stored: Option<&'a str>, wanted: Option<&'a str>) -> Option<&'a str> {
    let file = |url: &'a str| url.rsplit('/').next().filter(|f| !f.is_empty());
    match (stored, wanted) {
        (Some(stored), Some(wanted)) if file(stored).is_some() && file(stored) == file(wanted) => {
            Some(stored)
        }
        (_, wanted) => wanted,
    }
}

/// Stores the item's cast and crew (only when the provider answered; TMDB
/// ids only, the one provider with people) and keeps each person's profile
/// photo current. Failures are logged; the item's own metadata is saved.
async fn sync_people(
    cache: &mut EnrichCache,
    pool: &PgPool,
    http: &reqwest::Client,
    config_dir: &Path,
    item_id: Uuid,
    provider_key: &str,
    people: Option<&[ProviderPerson]>,
) {
    let Some(people) = people else { return };
    if provider_key != "tmdb" {
        return;
    }
    let credits: Vec<lisek_db::people::NewCredit> = people
        .iter()
        .filter_map(|p| {
            Some(lisek_db::people::NewCredit {
                tmdb_id: p.provider_id.parse().ok()?,
                name: p.name.clone(),
                role: p.role.as_str().to_string(),
                character: p.character.clone(),
                order: p.order,
            })
        })
        .collect();
    let linked = match lisek_db::people::replace_credits(pool, item_id, &credits).await {
        Ok(linked) => linked,
        Err(err) => {
            tracing::warn!(%item_id, %err, "failed to save cast and crew");
            return;
        }
    };
    tracing::debug!(%item_id, credits = credits.len(), people = linked.len(), "cast and crew saved");
    let photos: HashMap<i64, &str> = people
        .iter()
        .filter_map(|p| Some((p.provider_id.parse().ok()?, p.profile_url.as_deref()?)))
        .collect();
    for person in linked {
        if !cache.people_done.insert(person.id) {
            continue;
        }
        let wanted = photos.get(&person.tmdb_id).copied();
        let wanted = same_picture_or(person.profile_url.as_deref(), wanted);
        let path = person_image_path(config_dir, person.id);
        let label = person.tmdb_id.to_string();
        let now = sync_artwork(http, &path, &label, person.profile_url.clone(), wanted).await;
        if now != person.profile_url
            && let Err(err) = lisek_db::people::set_profile_url(pool, person.id, now.as_deref()).await
        {
            tracing::warn!(person_id = %person.id, %err, "failed to record a profile photo");
        }
    }
}

/// Deletes people no title credits any more, with their photos, plus photo
/// folders no person owns.
pub async fn prune_people(pool: &PgPool, config_dir: &Path) {
    match lisek_db::people::prune_orphans(pool).await {
        Ok(removed) if !removed.is_empty() => {
            tracing::info!(removed = removed.len(), "people no title credits any more removed");
        }
        Ok(_) => {}
        Err(err) => {
            tracing::warn!(%err, "failed to remove uncredited people");
            return;
        }
    }
    let Ok(ids) = lisek_db::people::all_ids(pool).await else {
        return;
    };
    let keep: HashSet<String> = ids.into_iter().map(|id| id.to_string()).collect();
    let root = config_dir.join("metadata").join("people");
    let Ok(mut entries) = tokio::fs::read_dir(&root).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        if !keep.contains(entry.file_name().to_string_lossy().as_ref()) {
            let _ = tokio::fs::remove_dir_all(entry.path()).await;
        }
    }
}

/// Deletes collections left without films (after a scan or refresh) and
/// their artwork, plus artwork folders no collection owns.
pub async fn prune_collections(pool: &PgPool, config_dir: &Path) {
    // Credits go with deleted items too; sweep their people in the same pass.
    prune_people(pool, config_dir).await;
    if let Err(err) = lisek_db::collections::prune_empty(pool).await {
        tracing::warn!(%err, "failed to remove empty collections");
        return;
    }
    let Ok(ids) = lisek_db::collections::all_ids(pool).await else {
        return;
    };
    let keep: HashSet<String> = ids.into_iter().map(|id| id.to_string()).collect();
    let root = config_dir.join("metadata").join("collections");
    let Ok(mut entries) = tokio::fs::read_dir(&root).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        if !keep.contains(entry.file_name().to_string_lossy().as_ref()) {
            let _ = tokio::fs::remove_dir_all(entry.path()).await;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EnrichOutcome {
    /// A provider (any of them, in priority order) returned a match for
    /// this item.
    pub matched: bool,
    /// At least one of poster/backdrop was actually written to disk —
    /// media folder or local cache, either counts. `false` while `matched`
    /// is `true` means a real title match with no usable provider image,
    /// or every image download/write failing; see the per-item
    /// `tracing::warn!` lines this function emits for which one happened.
    pub image_saved: bool,
    /// `provider_data` was written (Fix match reports a failure here
    /// instead of answering "done").
    pub metadata_saved: bool,
    /// What went wrong on the way, as stable codes for the admin
    /// (`poster_download_failed`, `backdrop_save_failed`, ...).
    pub problems: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_ids_pin_the_plugins_that_know_them() {
        use lisek_db::identity::StoredIdentity;
        let providers: Vec<(String, String)> =
            ["tvdb", "imdb", "tmdb", "omdb"].iter().map(|k| (k.to_string(), String::new())).collect();
        let identity = StoredIdentity {
            provider: Some("tmdb".into()),
            ids: BTreeMap::from([("tmdb".into(), "936".into()), ("imdb".into(), "tt0057413".into())]),
            edited: true,
            ids_locked: true,
            ..StoredIdentity::default()
        };
        // The last match first, then the order; OMDb answers for IMDb ids.
        assert_eq!(pinned_providers(&providers, &identity), vec!["tmdb", "imdb", "omdb"]);
        let none = StoredIdentity { edited: true, ..StoredIdentity::default() };
        assert!(pinned_providers(&providers, &none).is_empty());
        let other = StoredIdentity { ids: BTreeMap::from([("anidb".into(), "1".into())]), ..StoredIdentity::default() };
        assert!(pinned_providers(&providers, &other).is_empty(), "only enabled plugins");
        // Faza 51: an IMDb id in a file's name: the plugins that can find
        // their own entry by it, before any search by title.
        let named = StoredIdentity { ids: BTreeMap::from([("imdb".into(), "tt1337032".into())]), from_name: true, ..StoredIdentity::default() };
        assert_eq!(pinned_providers(&providers, &named), vec!["tvdb", "tmdb", "imdb", "omdb"]);
        // Matched by IMDb before: the fuller plugins take over.
        let by_imdb = StoredIdentity { provider: Some("imdb".into()), from_name: false, ..named };
        assert_eq!(pinned_providers(&providers, &by_imdb), vec!["tvdb", "tmdb", "imdb", "omdb"]);
    }

    #[test]
    fn collection_field_tells_unknown_from_none() {
        assert_eq!(
            collection_field(&serde_json::json!({"overview": "x"})),
            CollectionField::Unknown
        );
        assert_eq!(
            collection_field(&serde_json::json!({"collection": null})),
            CollectionField::None
        );
        assert_eq!(
            collection_field(&serde_json::json!({"collection": {"id": 10, "name": " Star Wars "}})),
            CollectionField::Some {
                id: "10".to_string(),
                name: "Star Wars",
                poster_url: None,
                backdrop_url: None,
            }
        );
        assert_eq!(
            collection_field(&serde_json::json!({"collection": {"id": "10", "name": ""}})),
            CollectionField::Unknown,
            "a nameless collection is ignored, not used to unlink"
        );
        assert_eq!(
            collection_field(&serde_json::json!({
                "collection": {"id": "10", "name": "SW", "poster_url": "https://x/p.jpg", "backdrop_url": ""}
            })),
            CollectionField::Some {
                id: "10".to_string(),
                name: "SW",
                poster_url: Some("https://x/p.jpg"),
                backdrop_url: None,
            }
        );
    }

    /// Fills a stretch of stack with a non-zero pattern, so a read from a
    /// never-written stack slot gets garbage instead of a lucky zero.
    #[inline(never)]
    fn dirty_stack() {
        let mut buf = [0xABu8; 128 * 1024];
        std::hint::black_box(&mut buf);
    }

    /// Regression test for the rustc miscompilation described on
    /// [`sync_artwork`]: with the old `match wanted[slot] { .. if ...await }`
    /// loop this test process crashed (SIGSEGV / STATUS_ACCESS_VIOLATION).
    #[test]
    fn artwork_sync_survives_a_dirty_stack() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("lisek-artwork-{}", Uuid::new_v4()));
        let id = Uuid::new_v4();
        let http = reqwest::Client::new();
        let poster = collection_image_path(&dir, id, "poster.jpg");
        std::fs::create_dir_all(poster.parent().unwrap()).unwrap();
        std::fs::write(&poster, b"jpeg").unwrap();
        dirty_stack();
        runtime.block_on(async {
            dirty_stack();
            let url = "http://127.0.0.1:9/poster.jpg";
            // Unchanged URL and the file is there: kept, nothing downloaded.
            let kept = sync_artwork(&http, &poster, "Saga", Some(url.into()), Some(url)).await;
            assert_eq!(kept.as_deref(), Some(url));
            // A new URL that cannot be downloaded: the old one stays.
            let failed = sync_artwork(
                &http, &poster, "Saga", Some(url.into()), Some("http://127.0.0.1:9/new.jpg"),
            )
            .await;
            assert_eq!(failed.as_deref(), Some(url));
            // The provider dropped the image: file and URL go.
            let dropped = sync_artwork(&http, &poster, "Saga", Some(url.into()), None).await;
            assert_eq!(dropped, None);
        });
        assert!(!poster.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn png() -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(2, 3).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// A tiny HTTP server answering every request with the same bytes,
    /// counting requests.
    async fn image_server() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let body = png();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            }
        });
        (base, hits)
    }

    /// End to end against a real database (opt-in, `LISEK_TEST_DATABASE_URL`):
    /// credits saved, photos downloaded once, a larger stored size of the
    /// same picture kept, `None` keeps the cast, an empty list clears it and
    /// the sweep removes people with their photos.
    #[tokio::test]
    async fn people_are_saved_with_their_photos_once() {
        use lisek_plugin_api::PersonRole;
        use sqlx::{AssertSqlSafe, ConnectOptions};
        use std::sync::atomic::Ordering;
        let Ok(url) = std::env::var("LISEK_TEST_DATABASE_URL") else {
            eprintln!("LISEK_TEST_DATABASE_URL not set; skipping database test");
            return;
        };
        let admin_options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
        let admin = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_with(admin_options.clone())
            .await
            .unwrap();
        let name = format!("lisek_test_{}", Uuid::new_v4().simple());
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&admin)
            .await
            .unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_with(admin_options.database(&name).disable_statement_logging())
            .await
            .unwrap();
        lisek_db::run_migrations(&pool).await.unwrap();

        let library = lisek_db::create_library(&pool, "Filmy", "movies", &["/media/Filmy".into()], false)
            .await
            .unwrap()
            .id;
        lisek_db::persist_scan_results(
            &pool,
            library,
            &[lisek_library::ScanResult::Movie(lisek_library::ScannedMovie { ids: Default::default(), part: None,
                file_path: PathBuf::from("/media/Filmy/Star Wars.mkv"),
                title: "Star Wars".into(),
                year: Some(1977),
                file: lisek_library::FileFacts {
                    size_bytes: Some(1),
                    modified: None,
                }, concert: None
            })],
        )
        .await
        .unwrap();
        let (item_id,): (Uuid,) = sqlx::query_as("SELECT id FROM media_items").fetch_one(&pool).await.unwrap();

        let (base, hits) = image_server().await;
        let small = format!("{base}/t/p/w185/hf.jpg");
        let people = vec![
            ProviderPerson {
                provider_id: "3".into(),
                name: "Harrison Ford".into(),
                role: PersonRole::Actor,
                character: Some("Han Solo".into()),
                order: 0,
                profile_url: Some(small.clone()),
            },
            ProviderPerson {
                provider_id: "1".into(),
                name: "George Lucas".into(),
                role: PersonRole::Director,
                character: None,
                order: 0,
                profile_url: None,
            },
        ];
        let config = std::env::temp_dir().join(format!("lisek-people-{}", Uuid::new_v4()));
        let http = reqwest::Client::new();
        let sync = |people: Option<Vec<ProviderPerson>>| {
            let (pool, http, config) = (pool.clone(), http.clone(), config.clone());
            async move {
                let mut cache = EnrichCache::default();
                sync_people(&mut cache, &pool, &http, &config, item_id, "tmdb", people.as_deref()).await;
            }
        };

        sync(Some(people.clone())).await;
        let credits = lisek_db::people::item_credits(&pool, item_id, 10).await.unwrap();
        assert_eq!(
            credits.iter().map(|c| (c.name.as_str(), c.has_image)).collect::<Vec<_>>(),
            [("George Lucas", false), ("Harrison Ford", true)]
        );
        let ford = credits[1].person_id;
        let photo = person_image_path(&config, ford);
        assert_eq!(std::fs::read(&photo).unwrap(), png());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Again (the six-hourly refresh): nothing downloaded.
        sync(Some(people.clone())).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        // The person page stored a bigger size of the same picture: kept.
        let large = format!("{base}/t/p/h632/hf.jpg");
        lisek_db::people::set_profile_url(&pool, ford, Some(&large)).await.unwrap();
        sync(Some(people.clone())).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let (stored,): (Option<String>,) = sqlx::query_as("SELECT profile_url FROM people WHERE id = $1")
            .bind(ford)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, Some(large));

        // Another provider, or no answer: the cast stays.
        let mut cache = EnrichCache::default();
        sync_people(&mut cache, &pool, &http, &config, item_id, "tvdb", Some(&[])).await;
        sync(None).await;
        assert_eq!(lisek_db::people::item_credits(&pool, item_id, 10).await.unwrap().len(), 2);

        // Nobody credited any more: the sweep removes people and photos.
        sync(Some(Vec::new())).await;
        assert!(lisek_db::people::item_credits(&pool, item_id, 10).await.unwrap().is_empty());
        std::fs::create_dir_all(config.join("metadata/people/stray")).unwrap();
        prune_people(&pool, &config).await;
        assert!(lisek_db::people::all_ids(&pool).await.unwrap().is_empty());
        assert!(!photo.exists());
        assert!(!config.join("metadata/people/stray").exists());

        pool.close().await;
        sqlx::query(AssertSqlSafe(format!("DROP DATABASE {name} WITH (FORCE)")))
            .execute(&admin)
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&config);
    }

    /// Faza 10, against a real database (opt-in) and a real folder: the
    /// series' artwork lands in the series folder, season posters next to
    /// it as `season01-poster.jpg`, the old copy in `Season 01/` goes (an
    /// administrator's own different file stays), and an unchanged season
    /// poster is not downloaded again.
    #[tokio::test]
    async fn series_artwork_goes_to_the_series_folder() {
        use lisek_plugin_api::ProviderSeason;
        use sqlx::{AssertSqlSafe, ConnectOptions};
        use std::sync::atomic::Ordering;
        let Ok(url) = std::env::var("LISEK_TEST_DATABASE_URL") else {
            eprintln!("LISEK_TEST_DATABASE_URL not set; skipping database test");
            return;
        };
        let admin_options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
        let admin = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_with(admin_options.clone())
            .await
            .unwrap();
        let name = format!("lisek_test_{}", Uuid::new_v4().simple());
        sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&admin)
            .await
            .unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_with(admin_options.database(&name).disable_statement_logging())
            .await
            .unwrap();
        lisek_db::run_migrations(&pool).await.unwrap();

        let root = std::env::temp_dir().join(format!("lisek-series-{}", Uuid::new_v4()));
        let series_dir = root.join("Shows").join("13 Posterunek (1997)");
        let season_dir = series_dir.join("Season 01");
        std::fs::create_dir_all(&season_dir).unwrap();
        std::fs::write(season_dir.join("poster.jpg"), png()).unwrap(); // our old copy
        std::fs::write(season_dir.join("backdrop.jpg"), b"admin's own").unwrap();
        let library = lisek_db::create_library(
            &pool,
            "Seriale",
            "tv_shows",
            &[root.join("Shows").to_string_lossy().into_owned()],
            true,
        )
        .await
        .unwrap()
        .id;
        let episodes: Vec<lisek_library::ScanResult> = (1..=2)
            .map(|n| {
                let file = season_dir.join(format!("S01E0{n}.mkv"));
                std::fs::write(&file, b"video").unwrap();
                lisek_library::ScanResult::Episode(lisek_library::ScannedEpisode { identity: Default::default(), aired: None,
                    file_path: file,
                    series_title: "13 Posterunek".into(),
                    season: 1,
                    episode: n,
                    end_episode: None,
                    file: lisek_library::FileFacts {
                        size_bytes: Some(5),
                        modified: None,
                    },
                })
            })
            .collect();
        lisek_db::persist_scan_results(&pool, library, &episodes).await.unwrap();
        let ids: Vec<(Uuid, String)> =
            sqlx::query_as("SELECT id, file_path FROM media_items ORDER BY file_path")
                .fetch_all(&pool)
                .await
                .unwrap();

        let (base, hits) = image_server().await;
        let matched = ProviderMatch {
            fields: serde_json::json!({"tmdb_id": 47999, "overview": "x"}),
            poster_url: Some(format!("{base}/poster.jpg")),
            backdrop_url: Some(format!("{base}/backdrop.jpg")),
            seasons: vec![
                ProviderSeason {
                    number: 1,
                    name: Some("Sezon 1".into()),
                    poster_url: Some(format!("{base}/s1.jpg")),
                    ..ProviderSeason::default()
                },
                ProviderSeason { number: 2, name: Some("Sezon 2".into()), ..ProviderSeason::default() },
            ],
            ..ProviderMatch::default()
        };
        let target = EnrichTarget::Series { title: "13 Posterunek".into(), year: None };
        let config = root.join("config");
        let http = reqwest::Client::new();
        let pass = |cache: &mut EnrichCache| {
            let (pool, http, config, ids, target, matched) =
                (pool.clone(), http.clone(), config.clone(), ids.clone(), target.clone(), matched.clone());
            let cache = std::mem::take(cache);
            async move {
                let mut cache = cache;
                for (id, file) in &ids {
                    let outcome = apply_match(
                        &mut cache, &pool, &http, &config, *id, &target, Path::new(file), true,
                        "test", &[], "pl", &matched,
                    )
                    .await;
                    assert!(outcome.image_saved);
                }
            }
        };
        pass(&mut EnrichCache::default()).await;

        let mut in_series: Vec<String> = std::fs::read_dir(&series_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        in_series.sort();
        assert_eq!(in_series, ["Season 01", "backdrop.jpg", "poster.jpg", "season01-poster.jpg"]);
        let mut in_season: Vec<String> = std::fs::read_dir(&season_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        in_season.sort();
        assert_eq!(in_season, ["S01E01.mkv", "S01E02.mkv", "backdrop.jpg"], "only the admin's own file stays");
        assert_eq!(std::fs::read(season_dir.join("backdrop.jpg")).unwrap(), b"admin's own");
        // poster + backdrop once for both episodes, season poster once.
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        let cards = lisek_db::seasons::season_cards(&pool, ids[0].0, Uuid::new_v4()).await.unwrap();
        assert_eq!((cards[0].name.as_deref(), cards[0].has_poster), (Some("Sezon 1"), true));

        // The next pass: series images are written again, the season poster is not.
        pass(&mut EnrichCache::default()).await;
        assert_eq!(hits.load(Ordering::SeqCst), 5);

        pool.close().await;
        sqlx::query(AssertSqlSafe(format!("DROP DATABASE {name} WITH (FORCE)")))
            .execute(&admin)
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_bigger_size_of_the_same_picture_counts_as_unchanged() {
        let small = "https://image.tmdb.org/t/p/w185/abc.jpg";
        let large = "https://image.tmdb.org/t/p/h632/abc.jpg";
        let other = "https://image.tmdb.org/t/p/w185/xyz.jpg";
        assert_eq!(same_picture_or(Some(large), Some(small)), Some(large));
        assert_eq!(same_picture_or(Some(large), Some(other)), Some(other));
        assert_eq!(same_picture_or(None, Some(small)), Some(small));
        assert_eq!(same_picture_or(Some(large), None), None);
        assert_eq!(
            person_image_path(Path::new("/cfg"), Uuid::nil()),
            Path::new("/cfg/metadata/people/00000000-0000-0000-0000-000000000000/profile.jpg")
        );
    }

    #[test]
    fn collection_artwork_lives_under_the_config_dir() {
        let id = Uuid::nil();
        assert_eq!(
            collection_image_path(Path::new("/cfg"), id, "poster.jpg"),
            Path::new("/cfg/metadata/collections/00000000-0000-0000-0000-000000000000/poster.jpg")
        );
    }
}
