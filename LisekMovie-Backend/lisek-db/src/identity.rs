//! Faza 22: an item's identity at the metadata plugins — the ids it was
//! matched with (`provider_data.tmdb_id`, `imdb_id` ...), and whether an
//! administrator touched it.
//!
//! Once an item has an id, enrichment asks the plugins by that id only and
//! never searches by title again: a title an administrator renamed ("Nowe
//! Przygody Różowej Pantery") must not be taken for a new search that
//! finds another film. The `provider_ids` lock (set by every save in the
//! metadata editor, Fix match and a replaced picture) also keeps the
//! stored ids exactly as they are.
use std::collections::BTreeMap;
use std::path::PathBuf;

use uuid::Uuid;

use crate::{DbError, EnrichTarget, PgPool};

/// Lock name: the stored ids are the administrator's.
pub const PROVIDER_IDS_LOCK: &str = "provider_ids";

/// Id kinds kept in `provider_data` as `<kind>_id`. Most are a plugin's
/// own key; `mal` (MyAnimeList) comes from AniList.
pub const ID_KINDS: &[&str] = &["tmdb", "tvdb", "imdb", "anidb", "anilist", "mal", "omdb", "imvdb"];

/// Kinds whose ids are numbers (stored as JSON numbers, like the plugins do).
pub const NUMERIC_KINDS: &[&str] = &["tmdb", "tvdb", "anidb", "anilist", "mal"];

/// What enrichment needs to know before asking any plugin.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoredIdentity {
    /// The plugin of the last match (`metadata.provider`).
    pub provider: Option<String>,
    /// Kind (`tmdb`) → id (`"603"`, `"tt0133093"`).
    pub ids: BTreeMap<String, String>,
    /// `locked_fields` is not empty: an administrator edited the item.
    pub edited: bool,
    /// `provider_ids` is locked.
    pub ids_locked: bool,
    /// Faza 51: the ids are only what the file's name says; no plugin has
    /// matched the item by them yet.
    pub from_name: bool,
    /// Faza 51: the ids in the name, but for those found to be another
    /// production's ([`refuse_name_ids`]).
    pub named: BTreeMap<String, String>,
    /// Faza 51: the folder of the series an episode's file is in.
    pub folder: Option<String>,
}

/// The ids in a `provider_data` object, by kind.
pub fn ids_of(provider_data: &serde_json::Value) -> BTreeMap<String, String> {
    let mut ids = BTreeMap::new();
    for kind in ID_KINDS {
        let value = match provider_data.get(format!("{kind}_id")) {
            Some(serde_json::Value::Number(n)) => n.to_string(),
            Some(serde_json::Value::String(s)) if !s.trim().is_empty() => s.trim().to_owned(),
            _ => continue,
        };
        ids.insert((*kind).to_owned(), value);
    }
    ids
}

/// An id as stored: a number for the numeric kinds, else a string.
pub fn id_value(kind: &str, id: &str) -> serde_json::Value {
    if NUMERIC_KINDS.contains(&kind)
        && let Ok(n) = id.parse::<u64>()
    {
        return serde_json::json!(n);
    }
    serde_json::json!(id)
}

/// Whether `id` is a valid id of `kind` (an administrator typed it).
pub fn valid_id(kind: &str, id: &str) -> bool {
    match kind {
        "imdb" | "omdb" => {
            id.len() <= 12 && id.starts_with("tt") && id.len() > 4 && id[2..].bytes().all(|b| b.is_ascii_digit())
        }
        k if NUMERIC_KINDS.contains(&k) => {
            (1..=12).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| n > 0)
        }
        "imvdb" => {
            (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        }
        _ => false,
    }
}

type IdentityRow = (Option<String>, Option<serde_json::Value>, Vec<String>, Option<serde_json::Value>, Option<serde_json::Value>, Option<String>);

pub async fn stored_identity(pool: &PgPool, item_id: Uuid) -> Result<StoredIdentity, DbError> {
    let row: Option<IdentityRow> = sqlx::query_as(
        "SELECT metadata->>'provider', metadata->'provider_data', locked_fields, metadata->'name_ids', metadata->'name_ids_refused', series_folder FROM media_items WHERE id = $1",
    )
    .bind(item_id)
    .fetch_optional(pool)
    .await?;
    Ok(row
        .map(|(provider, data, locked, named, refused, folder)| StoredIdentity { folder, ..identity(provider, data.as_ref(), &locked, named.as_ref(), refused.as_ref()) })
        .unwrap_or_default())
}

/// An id in a name that is another production's, and what it is of.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RefusedId {
    pub kind: String,
    pub id: String,
    pub title: String,
    pub year: Option<i32>,
}

/// `metadata.name_ids_refused`: `{"tmdb_id": {"id": 319295, "title": ..., "year": ...}}`.
/// It holds for that id only: a name put right is read again.
pub fn refused_ids(stored: &serde_json::Value) -> Vec<RefusedId> {
    let Some(stored) = stored.as_object() else { return Vec::new() };
    stored
        .iter()
        .filter_map(|(key, value)| {
            let kind = key.strip_suffix("_id")?;
            let id = ids_of(&serde_json::json!({ key: value.get("id")? })).remove(kind)?;
            Some(RefusedId {
                kind: kind.to_owned(),
                id,
                title: value.get("title").and_then(|t| t.as_str()).unwrap_or_default().to_owned(),
                year: value.get("year").and_then(serde_json::Value::as_i64).and_then(|y| i32::try_from(y).ok()),
            })
        })
        .collect()
}

/// Notes that ids in the item's name are another production's: they are no
/// longer looked up nor shown as the item's.
pub async fn refuse_name_ids(pool: &PgPool, item_id: Uuid, refused: &[RefusedId]) -> Result<(), DbError> {
    let refused: serde_json::Map<String, serde_json::Value> = refused
        .iter()
        .map(|r| (format!("{}_id", r.kind), serde_json::json!({ "id": id_value(&r.kind, &r.id), "title": r.title, "year": r.year })))
        .collect();
    sqlx::query(
        "UPDATE media_items SET metadata = metadata || jsonb_build_object('name_ids_refused', COALESCE(metadata->'name_ids_refused', '{}'::jsonb) || $2::jsonb) WHERE id = $1",
    )
    .bind(item_id)
    .bind(serde_json::Value::Object(refused))
    .execute(pool)
    .await?;
    Ok(())
}

/// Faza 51: an id in the file's name is the strongest there is, short of the
/// administrator's own. Where a match by title found something with another
/// id of the same kind, that match was wrong and its other ids go too.
fn identity(
    provider: Option<String>,
    data: Option<&serde_json::Value>,
    locked: &[String],
    named: Option<&serde_json::Value>,
    refused: Option<&serde_json::Value>,
) -> StoredIdentity {
    let mut ids = data.map(ids_of).unwrap_or_default();
    let mut provider = provider.filter(|p| !p.is_empty());
    let ids_locked = locked.iter().any(|l| l == PROVIDER_IDS_LOCK);
    let mut named = named.map(ids_of).unwrap_or_default();
    if !ids_locked {
        for refused in refused.map(refused_ids).unwrap_or_default() {
            named.retain(|kind, id| (kind, &*id) != (&refused.kind, &refused.id));
            ids.retain(|kind, id| (kind, &*id) != (&refused.kind, &refused.id));
        }
    }
    if !ids_locked && !named.is_empty() {
        if named.iter().any(|(kind, id)| ids.get(kind).is_some_and(|stored| stored != id)) {
            ids.clear();
            provider = None;
        }
        for (kind, id) in &named {
            ids.insert(kind.clone(), id.clone());
        }
    }
    let from_name = !ids_locked && provider.is_none() && !ids.is_empty() && ids == named;
    StoredIdentity { provider, ids, edited: !locked.is_empty(), ids_locked, from_name, named, folder: None }
}

/// Replaces the ids of `items` (every known kind is rewritten: a kind not
/// in `ids` is removed), forgets which plugin matched last and locks the
/// ids. Returns how many items were written.
pub async fn set_provider_ids(
    pool: &PgPool,
    items: &[Uuid],
    ids: &BTreeMap<String, String>,
) -> Result<u64, DbError> {
    let keys: Vec<String> = ID_KINDS.iter().map(|k| format!("{k}_id")).collect();
    let mut fresh = serde_json::Map::new();
    for (kind, id) in ids {
        fresh.insert(format!("{kind}_id"), id_value(kind, id));
    }
    let result = sqlx::query(
        "UPDATE media_items SET \
             metadata = (metadata - 'provider') || jsonb_build_object('provider_data', \
                 (COALESCE(metadata->'provider_data', '{}'::jsonb) - $2::text[]) || $3::jsonb), \
             locked_fields = CASE WHEN $4 = ANY(locked_fields) THEN locked_fields \
                                  ELSE array_append(locked_fields, $4) END, \
             updated_at = now() \
         WHERE id = ANY($1)",
    )
    .bind(items)
    .bind(&keys)
    .bind(serde_json::Value::Object(fresh))
    .bind(PROVIDER_IDS_LOCK)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// Locks the ids of `items` (an administrator changed something).
pub async fn lock_provider_ids(pool: &PgPool, items: &[Uuid]) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE media_items SET locked_fields = array_append(locked_fields, $2) \
         WHERE id = ANY($1) AND NOT ($2 = ANY(locked_fields))",
    )
    .bind(items)
    .bind(PROVIDER_IDS_LOCK)
    .execute(pool)
    .await?;
    Ok(())
}

/// The items a change to `item_id`'s identity applies to: every episode of
/// its series, or the item itself.
pub async fn identity_scope(pool: &PgPool, item_id: Uuid) -> Result<Vec<Uuid>, DbError> {
    let episodes = crate::episodes::series_episode_ids(pool, item_id).await?;
    Ok(if episodes.is_empty() { vec![item_id] } else { episodes })
}

/// `(item, library, target, file, forced provider)` of `items` that are not
/// fully locked, grouped by series like the background refresh.
pub async fn items_for_refresh(
    pool: &PgPool,
    items: &[Uuid],
) -> Result<Vec<(Uuid, Uuid, EnrichTarget, PathBuf, Option<String>)>, DbError> {
    type Row = (Uuid, Uuid, String, String, Option<i32>, String, Option<String>, Option<i32>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, library_id, item_type, title, (metadata->>'year')::int, file_path, forced_provider, \
                (SELECT min(k.year) FROM episodes e JOIN series_keys k ON k.series_id = e.series_id WHERE e.media_item_id = media_items.id) \
         FROM media_items WHERE id = ANY($1) AND NOT metadata_locked \
         ORDER BY item_type, library_id, title, id",
    )
    .bind(items)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, library_id, item_type, title, year, file_path, forced, series_year)| {
            let target = if item_type == "movie" {
                EnrichTarget::Movie { title, year }
            } else {
                EnrichTarget::Series { title, year: series_year }
            };
            (id, library_id, target, PathBuf::from(file_path), forced)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_read_from_numbers_and_strings() {
        let data = serde_json::json!({"tmdb_id": 603, "imdb_id": "tt0133093", "tvdb_id": "", "overview": "x", "mal_id": "21"});
        let ids = ids_of(&data);
        assert_eq!(ids.get("tmdb").map(String::as_str), Some("603"));
        assert_eq!(ids.get("imdb").map(String::as_str), Some("tt0133093"));
        assert_eq!(ids.get("mal").map(String::as_str), Some("21"));
        assert!(!ids.contains_key("tvdb"));
        assert_eq!(id_value("tmdb", "603"), serde_json::json!(603));
        assert_eq!(id_value("imdb", "tt1"), serde_json::json!("tt1"));
    }

    #[test]
    fn an_id_in_the_name_wins_over_a_match_by_title() {
        let (named, wrong) = (serde_json::json!({"imdb_id": "tt1337032"}), serde_json::json!({"imdb_id": "tt0000001", "tmdb_id": 9}));
        let found = identity(Some("tmdb".into()), Some(&wrong), &[], Some(&named), None);
        assert_eq!((found.provider, found.from_name), (None, true));
        assert_eq!(found.ids, BTreeMap::from([("imdb".to_string(), "tt1337032".to_string())]));
        // The right match stays, with everything it knows.
        let right = serde_json::json!({"imdb_id": "tt1337032", "tmdb_id": 9});
        let found = identity(Some("tmdb".into()), Some(&right), &[], Some(&named), None);
        assert_eq!((found.provider.as_deref(), found.from_name, found.ids.len()), (Some("tmdb"), false, 2));
        // The administrator's ids stay whatever the name says.
        let found = identity(Some("tmdb".into()), Some(&wrong), &[PROVIDER_IDS_LOCK.to_string()], Some(&named), None);
        assert_eq!(found.ids["imdb"], "tt0000001");
    }

    #[test]
    fn an_id_of_another_production_is_forgotten_until_the_name_changes() {
        let named = serde_json::json!({"tmdb_id": 319295});
        let refused = serde_json::json!({"tmdb_id": {"id": 319295, "title": "Madelief", "year": 1994}});
        assert_eq!(refused_ids(&refused), [RefusedId { kind: "tmdb".into(), id: "319295".into(), title: "Madelief".into(), year: Some(1994) }]);
        let data = serde_json::json!({"tmdb_id": 319295, "tvdb_id": "319295"});
        let found = identity(Some("tvdb".into()), Some(&data), &[], Some(&named), Some(&refused));
        assert!(found.named.is_empty());
        assert_eq!((found.provider.as_deref(), found.ids), (Some("tvdb"), BTreeMap::from([("tvdb".to_string(), "319295".to_string())])));
        // The folder was given the right id.
        let right = serde_json::json!({"tmdb_id": 88437});
        let found = identity(None, Some(&right), &[], Some(&right), Some(&refused));
        assert_eq!((found.from_name, found.named["tmdb"].as_str()), (true, "88437"));
        // An administrator's own ids are never questioned.
        let found = identity(None, Some(&data), &[PROVIDER_IDS_LOCK.to_string()], Some(&named), Some(&refused));
        assert_eq!(found.ids.len(), 2);
    }

    #[test]
    fn typed_ids_are_checked_per_kind() {
        assert!(valid_id("imdb", "tt0133093"));
        assert!(!valid_id("imdb", "0133093"));
        assert!(!valid_id("imdb", "tt"));
        assert!(valid_id("tmdb", "603"));
        assert!(!valid_id("tmdb", "60a"));
        assert!(!valid_id("tmdb", "0"));
        assert!(valid_id("imvdb", "abc-1"));
        assert!(!valid_id("unknown", "1"));
    }
}
