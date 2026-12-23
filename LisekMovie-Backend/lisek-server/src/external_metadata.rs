//! Faza 50, point 4: data the metadata plugins deliver beyond what
//! LisekMovie shows today. What arrives in the same request is always
//! kept; kinds that need a request of their own are off until the
//! administrator switches them on, and are then fetched a few at a time at
//! the end of a background refresh.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use lisek_db::{PgPool, external_metadata as db};
use lisek_plugin_api::MediaKind;
use lisek_plugin_api::extended::Cost;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::admin::AdminError;
use crate::auth::AdminUser;
use crate::json::Json;
use crate::state::SharedState;

/// Titles asked for per kind in one background refresh.
const PER_PASS: i64 = 50;

/// `videos`, `watch_providers` …
fn kind_ok(kind: &str) -> bool {
    (1..=40).contains(&kind.len()) && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Stores what came with a match: `(provider, {kind: payload})`.
pub async fn keep(pool: &PgPool, item_id: Uuid, language: &str, extra: &[(String, Value)]) {
    let home = match db::home(pool, item_id).await {
        Ok(home) => home,
        Err(err) => {
            tracing::warn!(%item_id, %err, "cannot store the plugins' extra data");
            return;
        }
    };
    for (provider, kinds) in extra {
        for (kind, payload) in kinds
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| kind_ok(k))
        {
            store(pool, home, provider, kind, language, payload).await;
        }
    }
}

async fn store(
    pool: &PgPool,
    item_id: Uuid,
    provider: &str,
    kind: &str,
    language: &str,
    payload: &Value,
) {
    match db::save(pool, item_id, provider, kind, language, payload).await {
        Ok(true) => {}
        Ok(false) => {
            tracing::warn!(%item_id, provider, kind, "extra data larger than the limit; not stored")
        }
        Err(err) => {
            tracing::warn!(%item_id, provider, kind, %err, "cannot store the plugins' extra data")
        }
    }
}

/// Fetches the switched-on kinds that are missing or expired. One title
/// after another, and never for a plugin that is off.
pub async fn fetch_missing(pool: &PgPool, providers: &[(String, String)], language: &str) {
    let wanted = db::enabled_kinds(pool).await.unwrap_or_default();
    if wanted.is_empty() {
        return;
    }
    for (key, api_key) in providers {
        let Some(provider) = crate::provider_registry::build_provider(key, api_key) else {
            continue;
        };
        let kinds = provider
            .capabilities()
            .iter()
            .filter(|c| c.cost == Cost::Request && wanted.iter().any(|w| w == c.kind));
        for capability in kinds {
            let items = match db::missing(pool, key, capability.kind, PER_PASS).await {
                Ok(items) => items,
                Err(err) => {
                    tracing::warn!(provider = key, %err, "cannot list titles without extra data");
                    continue;
                }
            };
            for (item_id, is_film) in items {
                let ids = lisek_db::identity::stored_identity(pool, item_id)
                    .await
                    .map(|i| i.ids)
                    .unwrap_or_default();
                let Some(id) = ids.get(key) else { continue };
                let media = if is_film {
                    MediaKind::Movie
                } else {
                    MediaKind::Series
                };
                match provider
                    .extended(media, id, capability.kind, language)
                    .await
                {
                    // "Nothing there" is kept too, so it is not asked again tomorrow.
                    Ok(found) => {
                        let payload =
                            found.unwrap_or_else(|| Value::Object(serde_json::Map::new()));
                        store(pool, item_id, key, capability.kind, language, &payload).await;
                    }
                    Err(err) => {
                        // The provider is down or out of requests: the rest waits.
                        tracing::warn!(provider = key, kind = capability.kind, %err, "fetching extra data stopped");
                        break;
                    }
                }
            }
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ExternalMetadataEntry {
    pub provider: String,
    pub provider_name: String,
    /// `videos`, `relations`, `facts` …; clients skip kinds they do not know.
    pub kind: String,
    pub locale: String,
    pub schema_version: i32,
    pub fetched_at: chrono::DateTime<chrono::Utc>,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub payload: Value,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ExternalMetadataResponse {
    pub items: Vec<ExternalMetadataEntry>,
}

/// Everything the plugins delivered for a film, or for an episode's whole
/// series, beyond what LisekMovie shows.
#[utoipa::path(get,path="/api/admin/media/{item_id}/external-metadata",tag="admin",params(("item_id"=Uuid,Path)),responses((status=200,body=ExternalMetadataResponse),(status=401),(status=403),(status=404),(status=503)),security(("lisek_auth"=[])))]
pub async fn list(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Path(item_id): Path<Uuid>,
) -> Result<Json<ExternalMetadataResponse>, AdminError> {
    let pool = state.pool().ok_or(AdminError::ServerNotReady)?;
    let failed = |err: lisek_db::DbError| {
        tracing::error!(%item_id, %err, "reading the plugins' extra data failed");
        AdminError::Internal
    };
    lisek_db::get_media_item_file_path(&pool, item_id)
        .await
        .map_err(failed)?
        .ok_or(AdminError::ItemNotFound)?;
    let rows = db::list(&pool, item_id).await.map_err(failed)?;
    Ok(Json(ExternalMetadataResponse {
        items: rows
            .into_iter()
            .filter(|r| r.payload.as_object().is_none_or(|o| !o.is_empty()))
            .map(|r| ExternalMetadataEntry {
                provider_name: lisek_metadata::display_name_for(&r.provider),
                provider: r.provider,
                kind: r.kind,
                locale: r.locale,
                schema_version: r.schema_version,
                fetched_at: r.fetched_at,
                expires_at: r.expires_at,
                payload: r.payload,
            })
            .collect(),
    }))
}

/// A kind of extra data that costs one more request per title.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ExtendedCategory {
    pub kind: String,
    /// The enabled plugins that can deliver it.
    pub providers: Vec<String>,
    pub enabled: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ExtendedMetadataSettings {
    pub categories: Vec<ExtendedCategory>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct UpdateExtendedMetadata {
    /// The kinds to fetch; the others are switched off.
    pub kinds: Vec<String>,
}

/// Every kind with a cost and the providers offering it, built in or not
/// enabled ones included.
fn offered() -> BTreeMap<&'static str, Vec<String>> {
    let mut kinds: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    for info in lisek_metadata::PROVIDERS {
        let Some(provider) = crate::provider_registry::build_provider(info.key, "") else {
            continue;
        };
        for capability in provider
            .capabilities()
            .iter()
            .filter(|c| c.cost == Cost::Request)
        {
            kinds
                .entry(capability.kind)
                .or_default()
                .push(info.display_name.to_owned());
        }
    }
    kinds
}

async fn settings(pool: &PgPool) -> Result<Json<ExtendedMetadataSettings>, AdminError> {
    let on = db::enabled_kinds(pool)
        .await
        .map_err(|_| AdminError::Internal)?;
    Ok(Json(ExtendedMetadataSettings {
        categories: offered()
            .into_iter()
            .map(|(kind, providers)| ExtendedCategory {
                kind: kind.to_owned(),
                providers,
                enabled: on.iter().any(|k| k == kind),
            })
            .collect(),
    }))
}

/// Which extra kinds are fetched ("Pobieraj rozszerzone metadane").
#[utoipa::path(get,path="/api/admin/extended-metadata",tag="admin",responses((status=200,body=ExtendedMetadataSettings),(status=401),(status=403),(status=503)),security(("lisek_auth"=[])))]
pub async fn get_settings(
    _admin: AdminUser,
    State(state): State<SharedState>,
) -> Result<Json<ExtendedMetadataSettings>, AdminError> {
    settings(&state.pool().ok_or(AdminError::ServerNotReady)?).await
}

#[utoipa::path(put,path="/api/admin/extended-metadata",tag="admin",request_body=UpdateExtendedMetadata,responses((status=200,body=ExtendedMetadataSettings),(status=400),(status=401),(status=403),(status=503)),security(("lisek_auth"=[])))]
pub async fn set_settings(
    AdminUser(auth): AdminUser,
    State(state): State<SharedState>,
    Json(req): Json<UpdateExtendedMetadata>,
) -> Result<Json<ExtendedMetadataSettings>, AdminError> {
    let pool = state.pool().ok_or(AdminError::ServerNotReady)?;
    let offered = offered();
    let mut kinds = req.kinds;
    kinds.sort();
    kinds.dedup();
    if kinds.iter().any(|k| !offered.contains_key(k.as_str())) {
        return Err(AdminError::InvalidInput(
            "no plugin offers this kind of data".to_string(),
        ));
    }
    db::set_enabled_kinds(&pool, &kinds)
        .await
        .map_err(|_| AdminError::Internal)?;
    tracing::info!(?kinds, admin = %auth.user.username, "extended metadata settings changed");
    settings(&pool).await
}
