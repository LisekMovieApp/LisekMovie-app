//! Persisting scan results and provider matches into `media_items`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{DateTime, SubsecRound, Utc};
use serde::Serialize;
use uuid::Uuid;

use lisek_library::{FileFacts, ScanResult};

use crate::{DbError, PgPool};

/// How many of each outcome a scan produced — enough for the admin-facing
/// "scan complete" summary without reporting on every single file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct ScanSummary {
    pub movies_found: usize,
    pub episodes_found: usize,
    pub unrecognized: usize,
}

/// What a freshly-upserted `media_items` row still needs looked up from a
/// metadata provider: a movie's title/year, or a series' title.
/// `lisek-db` stays free of any HTTP/provider-API knowledge (see this
/// crate's own doc comment on its boundaries) — [`persist_scan_results`]
/// hands these back to its caller (`lisek-server`, where API keys and the
/// `lisek-metadata` TMDB/TVDB clients live) rather than trying to fetch
/// metadata itself.
///
/// `Hash` lets the enrichment pass look a series up once and reuse the
/// match for every episode of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EnrichTarget {
    Movie { title: String, year: Option<i32> },
    /// `year`: the one in the name of the series' folder, which tells two
    /// series of one title apart.
    Series { title: String, year: Option<i32> },
}

/// The result of persisting one scan: the admin-facing summary, plus the
/// id, lookup target, and on-disk file path of every item worth a
/// metadata-provider request — which excludes both `Unrecognized` files
/// (nothing to persist for those at all) and any existing row whose
/// metadata stays untouched because `metadata_locked` is set (an admin's
/// manual correction is never overwritten, and is never worth spending a
/// provider request re-confirming either). The file path travels
/// alongside the id/target so the caller can write a provider match's
/// poster/backdrop next to it (see `lisek_metadata::image_cache::
/// save_image`) without a second round trip to look it back up.
pub struct PersistedScan {
    pub summary: ScanSummary,
    /// `(item_id, target, file_path, forced_provider)` — `forced_provider`
    /// is this item's own admin-set override (see the metadata editor's
    /// "Pola aktywne" section), carried straight through from the upsert
    /// below so the caller can skip straight to that one provider instead
    /// of the admin's normal priority list. `None` for the overwhelming
    /// majority of items that have never had one set. Sorted so every
    /// episode of one series is adjacent.
    pub enrich_targets: Vec<(Uuid, EnrichTarget, PathBuf, Option<String>)>,
    /// Items with no stored ffprobe result, or whose file size or
    /// modification time changed since it was taken. Locked items are
    /// included: the lock protects metadata, not technical facts.
    pub probe_targets: Vec<(Uuid, PathBuf)>,
    /// Faza 51: the series this scan created.
    pub new_series: Vec<Uuid>,
}

/// Rows per `INSERT ... SELECT FROM UNNEST(...)` statement. Large enough
/// that the per-statement series trigger runs rarely, small enough to keep
/// each statement's bind arrays modest.
const PERSIST_BATCH: usize = 500;

/// Persists every [`ScanResult`] from a library scan into `media_items`.
/// See [`persist_scan_results_with_progress`].
pub async fn persist_scan_results(
    pool: &PgPool,
    library_id: Uuid,
    results: &[ScanResult],
) -> Result<PersistedScan, DbError> {
    persist_scan_results_with_progress(pool, library_id, results, |_| {}).await
}

/// Upserts scan results in batches on `(library_id, file_path)`, so
/// re-scanning updates existing rows instead of duplicating them.
/// `Unrecognized` files are counted but never written. `on_batch` receives
/// the number of recognized files written so far.
///
/// Per existing row:
/// - `metadata_locked`: title and metadata stay as they are; only the file
///   facts (size, mtime) are refreshed.
/// - an individual field in `locked_fields` keeps its old value: `title`
///   when `'title'` is locked, `year` when `'year'` is locked.
/// - everything the scanner does not read from names (`original_title`,
///   `provider_data`, the editor's `manual_directors` ...) is carried forward.
/// - an episode stays in the series it is in (Faza 51), whatever its name says
///   today: joining and parting series is the administrator's to do.
/// - a film titled by its metadata provider keeps that title.
/// - `probed_at` is cleared when the file's size or mtime changed, which
///   puts the item back on the probe list.
pub async fn persist_scan_results_with_progress(
    pool: &PgPool,
    library_id: Uuid,
    results: &[ScanResult],
    mut on_batch: impl FnMut(usize),
) -> Result<PersistedScan, DbError> {
    let paths: HashSet<String> = results
        .iter()
        .map(|r| match r {
            ScanResult::Movie(m) => m.file_path.to_string_lossy().into_owned(),
            ScanResult::Episode(e) => e.file_path.to_string_lossy().into_owned(),
            ScanResult::Unrecognized(p) => p.to_string_lossy().into_owned(),
        })
        .collect();
    let moved = crate::series_identity::follow_spelling(pool, library_id, &paths).await?;
    if moved > 0 {
        tracing::info!(%library_id, files = moved, "files known under another spelling of their path");
    }
    drop(paths);
    let series = crate::series_identity::resolve_scan(pool, library_id, results).await?;
    let new_series: HashSet<Uuid> = series.iter().flatten().filter(|s| s.created).map(|s| s.id).collect();
    let dates: Option<(String, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT added_date, first_scan_at FROM libraries WHERE id = $1").bind(library_id).fetch_optional(pool).await?;
    let file_dates = dates.is_some_and(|(source, first)| source == "file" || (source == "auto" && first.is_none()));

    let mut summary = ScanSummary::default();
    let mut rows: Vec<ScanRow> = Vec::with_capacity(results.len());
    // Overlapping root paths can report one file twice; a duplicate inside
    // one INSERT ... ON CONFLICT statement is a hard error in Postgres.
    let mut seen: HashSet<&Path> = HashSet::with_capacity(results.len());

    for (result, series) in results.iter().zip(&series) {
        match result {
            ScanResult::Movie(movie) => {
                if !seen.insert(&movie.file_path) {
                    continue;
                }
                summary.movies_found += 1;
                rows.push(ScanRow {
                    item_type: "movie",
                    title: match movie.part {
                        Some(part) => format!("{} \u{2013} CD {part}", movie.title),
                        None => movie.title.clone(),
                    },
                    file_path: movie.file_path.clone(),
                    series_folder: None,
                    name_ids: id_fields(&movie.ids),
                    metadata: match &movie.concert {
                        // Faza 28: a concert keeps what its name and NFO say.
                        Some(concert) => match &concert.description {
                            Some(text) => serde_json::json!({ "year": movie.year, "concert": concert, "provider_data": { "overview": text } }),
                            None => serde_json::json!({ "year": movie.year, "concert": concert }),
                        },
                        None => match movie.part {
                            Some(part) => serde_json::json!({ "year": movie.year, "part": part }),
                            None => serde_json::json!({ "year": movie.year }),
                        },
                    },
                    file: movie.file,
                    target: EnrichTarget::Movie {
                        title: movie.title.clone(),
                        year: movie.year,
                    },
                });
            }
            ScanResult::Episode(episode) => {
                if !seen.insert(&episode.file_path) {
                    continue;
                }
                summary.episodes_found += 1;
                let title = series.as_ref().map_or_else(|| episode.series_title.clone(), |s| s.title.clone());
                let mut metadata = serde_json::json!({
                    "season": episode.season,
                    "episode": episode.episode,
                    "end_episode": episode.end_episode,
                });
                if let Some((year, month, day)) = episode.aired {
                    metadata["aired"] = format!("{year:04}-{month:02}-{day:02}").into();
                }
                rows.push(ScanRow {
                    item_type: "episode",
                    title: title.clone(),
                    file_path: episode.file_path.clone(),
                    series_folder: episode.identity.folder.as_ref().map(|f| f.to_string_lossy().into_owned()),
                    name_ids: id_fields(&episode.identity.ids),
                    metadata,
                    file: episode.file,
                    target: EnrichTarget::Series { title, year: series.as_ref().and_then(|s| s.year) },
                });
            }
            ScanResult::Unrecognized(_) => summary.unrecognized += 1,
        }
    }

    let mut enrich_targets = Vec::new();
    let mut probe_targets = Vec::new();
    let mut written = 0;
    for chunk in rows.chunks(PERSIST_BATCH) {
        let returned = upsert_batch(pool, library_id, chunk, file_dates).await?;
        let by_path: HashMap<String, &ScanRow> = chunk
            .iter()
            .map(|row| (row.file_path.to_string_lossy().into_owned(), row))
            .collect();
        for r in returned {
            let Some(row) = by_path.get(&r.file_path) else {
                continue;
            };
            if r.needs_probe {
                probe_targets.push((r.id, row.file_path.clone()));
            }
            // Another file of a film or episode has its main item's metadata.
            if !r.metadata_locked && r.item_type != "version" {
                enrich_targets.push((
                    r.id,
                    match &row.target {
                        EnrichTarget::Series { year, .. } => EnrichTarget::Series { title: r.title, year: *year },
                        film => film.clone(),
                    },
                    row.file_path.clone(),
                    r.forced_provider,
                ));
            }
        }
        written += chunk.len();
        on_batch(written);
    }

    enrich_targets.sort_by(|a, b| enrich_sort_key(&a.1).cmp(&enrich_sort_key(&b.1)));

    Ok(PersistedScan {
        summary,
        enrich_targets,
        probe_targets,
        new_series: new_series.into_iter().collect(),
    })
}

/// Episodes of one series first, grouped; movies after, in title order.
fn enrich_sort_key(target: &EnrichTarget) -> (u8, &str) {
    match target {
        EnrichTarget::Series { title, .. } => (0, title.as_str()),
        EnrichTarget::Movie { title, .. } => (1, title.as_str()),
    }
}

struct ScanRow {
    item_type: &'static str,
    title: String,
    file_path: PathBuf,
    metadata: serde_json::Value,
    file: FileFacts,
    target: EnrichTarget,
    series_folder: Option<String>,
    /// Ids in the names, as `provider_data` has them (`{"tmdb_id": 603}`).
    name_ids: serde_json::Value,
}

/// Ids by kind in the form `provider_data` keeps them in.
fn id_fields(ids: &lisek_library::Ids) -> serde_json::Value {
    ids.iter().map(|(kind, id)| (format!("{kind}_id"), crate::identity::id_value(kind, id))).collect::<serde_json::Map<_, _>>().into()
}

#[derive(sqlx::FromRow)]
struct UpsertedRow {
    id: Uuid,
    file_path: String,
    item_type: String,
    title: String,
    forced_provider: Option<String>,
    metadata_locked: bool,
    needs_probe: bool,
}

/// Microsecond precision, matching `timestamptz`. Without the truncation a
/// nanosecond mtime would never compare equal to its stored value and
/// every rescan would re-probe every file.
pub(crate) fn file_timestamp(facts: &FileFacts) -> Option<DateTime<Utc>> {
    facts
        .modified
        .map(|time| DateTime::<Utc>::from(time).trunc_subsecs(6))
}

async fn upsert_batch(
    pool: &PgPool,
    library_id: Uuid,
    rows: &[ScanRow],
    file_dates: bool,
) -> Result<Vec<UpsertedRow>, DbError> {
    let item_types: Vec<&str> = rows.iter().map(|r| r.item_type).collect();
    let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    // Lossy for non-UTF-8 paths, exactly like the single-row upsert this
    // replaced; the caller matches RETURNING rows on the same string.
    let paths: Vec<String> = rows
        .iter()
        .map(|r| r.file_path.to_string_lossy().into_owned())
        .collect();
    let metadata: Vec<&serde_json::Value> = rows.iter().map(|r| &r.metadata).collect();
    let sizes: Vec<Option<i64>> = rows
        .iter()
        .map(|r| r.file.size_bytes.and_then(|s| i64::try_from(s).ok()))
        .collect();
    let modified: Vec<Option<DateTime<Utc>>> = rows.iter().map(|r| file_timestamp(&r.file)).collect();

    let folders: Vec<Option<&str>> = rows.iter().map(|r| r.series_folder.as_deref()).collect();
    let name_ids: Vec<&serde_json::Value> = rows.iter().map(|r| &r.name_ids).collect();

    let returned = sqlx::query_as::<_, UpsertedRow>(
        r#"
        INSERT INTO media_items (library_id, item_type, title, file_path, metadata,
                                 file_size, file_modified_at, series_folder, created_at)
        SELECT $1, t.item_type, t.title, t.file_path,
               CASE WHEN t.name_ids = '{}'::jsonb THEN t.metadata
                    ELSE jsonb_build_object('name_ids', t.name_ids, 'provider_data', t.name_ids)
                         || t.metadata
                         || jsonb_build_object('provider_data', t.name_ids || coalesce(t.metadata->'provider_data', '{}'::jsonb)) END,
               t.file_size, t.file_modified_at, t.series_folder,
               CASE WHEN $10 THEN least(now(), coalesce(t.file_modified_at, now())) ELSE now() END
        FROM UNNEST($2::text[], $3::text[], $4::text[], $5::jsonb[], $6::bigint[], $7::timestamptz[], $8::text[], $9::jsonb[])
             AS t(item_type, title, file_path, metadata, file_size, file_modified_at, series_folder, name_ids)
        ON CONFLICT (library_id, file_path)
        DO UPDATE SET
            title = CASE
                WHEN media_items.metadata_locked OR 'title' = ANY(media_items.locked_fields)
                     OR media_items.item_type = 'version'
                     OR media_items.metadata ? 'title_from'
                     OR EXISTS (SELECT 1 FROM episodes e WHERE e.media_item_id = media_items.id)
                    THEN media_items.title
                ELSE EXCLUDED.title
            END,
            series_folder = EXCLUDED.series_folder,
            metadata = CASE
                WHEN media_items.metadata_locked OR media_items.item_type = 'version' THEN media_items.metadata
                -- What the scanner reads from names is replaced, the rest stays.
                ELSE (media_items.metadata - ARRAY['season', 'episode', 'end_episode', 'aired', 'part', 'concert', 'name_ids'])
                    || CASE WHEN EXCLUDED.metadata->'year' = 'null'::jsonb AND media_items.metadata ? 'year'
                            THEN EXCLUDED.metadata - 'year' ELSE EXCLUDED.metadata END
                    || CASE WHEN jsonb_typeof(media_items.metadata->'provider_data') = 'object'
                            THEN jsonb_build_object('provider_data',
                                 (SELECT coalesce(jsonb_object_agg(n.k, n.v), '{}'::jsonb) FROM jsonb_each(coalesce(EXCLUDED.metadata->'name_ids', '{}'::jsonb)) n(k, v)
                                  WHERE n.v IS DISTINCT FROM media_items.metadata->'name_ids_refused'->n.k->'id')
                                 || (media_items.metadata->'provider_data'))
                            ELSE '{}'::jsonb END
                    || CASE WHEN 'year' = ANY(media_items.locked_fields) AND media_items.metadata ? 'year'
                            THEN jsonb_build_object('year', media_items.metadata->'year')
                            ELSE '{}'::jsonb END
                    -- Faza 28: a concert edited by hand keeps its fields.
                    || CASE WHEN 'concert' = ANY(media_items.locked_fields) AND media_items.metadata ? 'concert'
                            THEN jsonb_build_object('concert', media_items.metadata->'concert')
                            ELSE '{}'::jsonb END
            END,
            file_size = EXCLUDED.file_size,
            file_modified_at = EXCLUDED.file_modified_at,
            probed_at = CASE
                WHEN (media_items.file_size, media_items.file_modified_at)
                     IS NOT DISTINCT FROM (EXCLUDED.file_size, EXCLUDED.file_modified_at)
                THEN media_items.probed_at
            END,
            updated_at = CASE WHEN media_items.metadata_locked THEN media_items.updated_at ELSE now() END
        RETURNING id, file_path, item_type, title, forced_provider, metadata_locked,
                  (probed_at IS NULL OR NOT chapters_probed) AS needs_probe
        "#,
    )
    .bind(library_id)
    .bind(&item_types)
    .bind(&titles)
    .bind(&paths)
    .bind(&metadata)
    .bind(&sizes)
    .bind(&modified)
    .bind(&folders)
    .bind(&name_ids)
    .bind(file_dates)
    .fetch_all(pool)
    .await?;

    Ok(returned)
}

/// Merges a metadata-provider match into an item's `metadata` JSONB. No
/// `metadata_locked` check here — the caller only ever reaches this for an
/// id [`persist_scan_results`] already confirmed was just inserted or
/// unlocked-and-updated, so a lock set concurrently between that call and
/// this one is the only way this could race, an acceptable gap for a
/// same-request follow-up write. Uses `||` (merge), not overwrite, so
/// provider fields sit alongside the scan-derived ones (`year`,
/// `season`/`episode`) already written by the scan upsert rather than
/// replacing them.
///
/// Respects the item's own `locked_fields` — here that's `overview`
/// specifically: when locked, the freshly-fetched `fields.overview` this
/// call was about to write is swapped back out for whatever the item's
/// `provider_data` already had, right inside the query (`locked_fields`
/// and the old `provider_data` are both read live off the row being
/// updated, not passed in from the caller — so this stays correct however
/// the item got locked, whether that was before or after the caller
/// fetched `fields`), so a provider re-match never quietly overwrites an
/// admin's manual description edit. Every other key in `fields`
/// (`tmdb_id`/`tvdb_id`) still updates normally either way — only the
/// single locked key reverts.
pub async fn attach_provider_metadata(
    pool: &PgPool,
    item_id: Uuid,
    provider_key: &str,
    fields: &serde_json::Value,
) -> Result<(), DbError> {
    sqlx::query(
        r#"
        UPDATE media_items
        SET metadata = metadata || jsonb_build_object(
                'provider', $2::text,
                'provider_data',
                -- Faza 51: an id in the file's name stays, whatever was found,
                -- unless it is known to be another production's.
                (SELECT coalesce(jsonb_object_agg(n.k, n.v), '{}'::jsonb) FROM jsonb_each(coalesce(metadata->'name_ids', '{}'::jsonb)) n(k, v)
                 WHERE n.v IS DISTINCT FROM metadata->'name_ids_refused'->n.k->'id') || ($3::jsonb) || CASE
                    WHEN 'overview' = ANY(locked_fields) AND metadata->'provider_data' ? 'overview'
                    THEN jsonb_build_object('overview', metadata->'provider_data'->'overview')
                    ELSE '{}'::jsonb
                END
                -- Faza 21: an edited rating stays too.
                || CASE
                    WHEN 'rating' = ANY(locked_fields) AND metadata->'provider_data' ? 'rating'
                    THEN jsonb_build_object('rating', metadata->'provider_data'->'rating')
                    ELSE '{}'::jsonb
                END
                -- An episode keeps its own data (title, still ...) when this
                -- match came without it (the episode lookup failed).
                || CASE
                    WHEN NOT ($3::jsonb ? 'episode') AND metadata->'provider_data' ? 'episode'
                    THEN jsonb_build_object('episode', metadata->'provider_data'->'episode')
                    ELSE '{}'::jsonb
                END
                -- Faza 20: an episode title or overview the administrator
                -- edited survives the provider's.
                || CASE
                    WHEN ($3::jsonb ? 'episode')
                         AND (locked_fields && ARRAY['episode_title', 'episode_overview', 'episode_rating', 'episode_directors'])
                    THEN jsonb_build_object('episode', ($3::jsonb->'episode')
                        || CASE WHEN 'episode_title' = ANY(locked_fields)
                                THEN jsonb_build_object('title', metadata->'provider_data'->'episode'->'title')
                                ELSE '{}'::jsonb END
                        || CASE WHEN 'episode_overview' = ANY(locked_fields)
                                THEN jsonb_build_object('overview', metadata->'provider_data'->'episode'->'overview')
                                ELSE '{}'::jsonb END
                        || CASE WHEN 'episode_rating' = ANY(locked_fields)
                                THEN jsonb_build_object('rating', metadata->'provider_data'->'episode'->'rating')
                                ELSE '{}'::jsonb END
                        || CASE WHEN 'episode_directors' = ANY(locked_fields)
                                THEN jsonb_build_object('directors', metadata->'provider_data'->'episode'->'directors')
                                ELSE '{}'::jsonb END)
                    ELSE '{}'::jsonb
                END
            ),
            updated_at = now()
        WHERE id = $1
        "#,
    )
    .bind(item_id)
    .bind(provider_key)
    .bind(fields)
    .execute(pool)
    .await?;

    Ok(())
}

/// Records whether an item's provider images ended up in the local
/// config-dir cache only because a media-folder write was attempted and
/// denied (see `lisek_metadata::image_cache::save_image`), rather than
/// because the library simply has media-folder saving turned off. Called
/// once per enriched item, every scan, so a permission problem that gets
/// fixed later and a subsequent successful media-folder write correctly
/// clears the flag again rather than leaving a stale warning behind.
pub async fn set_metadata_fallback(
    pool: &PgPool,
    item_id: Uuid,
    fallback: bool,
) -> Result<(), DbError> {
    // Skips the write (and the row's trigger work) when nothing changes.
    sqlx::query(
        "UPDATE media_items SET metadata_fallback = $2 WHERE id = $1 AND metadata_fallback IS DISTINCT FROM $2",
    )
    .bind(item_id)
    .bind(fallback)
    .execute(pool)
    .await?;

    Ok(())
}

/// Raw row shape for [`list_unlocked_items_for_refresh`]'s query — factored
/// out purely to keep that function's own signature and query-binding line
/// readable (clippy's `type_complexity` lint).
type UnlockedItemRow = (
    Uuid,
    Uuid,
    String,
    String,
    Option<i32>,
    String,
    Option<String>,
    Option<i32>,
);

/// Every item eligible for the background metadata-refresh job: not
/// `metadata_locked` (the same gate the scan upsert already applies — a
/// locked item is exempt from automatic changes either way), enough to
/// rebuild its [`EnrichTarget`], and its `forced_provider` so the refresh
/// job can respect it exactly the way a scan's own enrichment pass does.
/// Individual `locked_fields` need no equivalent here —
/// [`attach_provider_metadata`] reads that column live off the row it's
/// updating, not from anything this function hands back. `library_id`
/// rides along so the caller can look up each item's library (for
/// `save_metadata_in_media_folder` and any per-library provider order)
/// without a second per-item query.
///
/// Ordered so every episode of a series is adjacent: the refresh pass then
/// looks each series up once instead of once per episode.
///
/// Faza 50: with `stale_only` (the pass every six hours) an item matched
/// within the last three days is left out: providers forbid asking for the
/// same title several times a day (AniDB bans for it) and free keys have
/// daily limits (OMDb: 1000). An episode whose title is not known yet, as
/// right after it aired, is asked for again after a day.
pub async fn list_unlocked_items_for_refresh(
    pool: &PgPool,
    stale_only: bool,
) -> Result<Vec<(Uuid, Uuid, EnrichTarget, PathBuf, Option<String>)>, DbError> {
    let rows: Vec<UnlockedItemRow> = sqlx::query_as(
        r#"
        SELECT id, library_id, item_type, title, year, file_path, forced_provider,
               (SELECT min(k.year) FROM episodes e JOIN series_keys k ON k.series_id = e.series_id WHERE e.media_item_id = media_items.id)
        FROM media_items
        WHERE NOT metadata_locked AND item_type <> 'version'
          AND (
              NOT $1
              OR metadata->>'provider' IS NULL
              OR updated_at < now() - interval '3 days'
              OR (item_type = 'episode'
                  AND metadata->'provider_data'->'episode'->>'title' IS NULL
                  AND updated_at < now() - interval '20 hours')
          )
        ORDER BY item_type, library_id, title, id
        "#,
    )
    .bind(stale_only)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(
            |(id, library_id, item_type, title, year, file_path, forced_provider, series_year)| {
                let target = if item_type == "movie" {
                    EnrichTarget::Movie { title, year }
                } else {
                    EnrichTarget::Series { title, year: series_year }
                };
                (
                    id,
                    library_id,
                    target,
                    PathBuf::from(file_path),
                    forced_provider,
                )
            },
        )
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn file_timestamps_are_truncated_to_postgres_precision() {
        let facts = FileFacts {
            size_bytes: Some(1),
            modified: Some(UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789)),
        };
        let stamp = file_timestamp(&facts).unwrap();
        assert_eq!(stamp.timestamp_subsec_nanos(), 123_456_000);
    }

    #[test]
    fn enrich_targets_group_series_before_movies() {
        let mut targets = [
            EnrichTarget::Movie { title: "A".into(), year: None },
            EnrichTarget::Series { title: "Z".into(), year: None },
            EnrichTarget::Series { title: "B".into(), year: None },
        ];
        targets.sort_by(|a, b| enrich_sort_key(a).cmp(&enrich_sort_key(b)));
        assert_eq!(targets[0], EnrichTarget::Series { title: "B".into(), year: None });
        assert_eq!(targets[2], EnrichTarget::Movie { title: "A".into(), year: None });
    }
}
