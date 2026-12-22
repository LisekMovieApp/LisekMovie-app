//! Faza 49 (GAP-002): `/api/playlists`, playlists of films and episodes.
//!
//! Private: every operation works on the caller's own playlists and answers
//! 404 for anybody else's, as if they did not exist. Items the account may
//! not see can be neither added nor listed. Playing is the player's work:
//! it walks `items`, skipping the ones with `available: false`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use lisek_db::video_playlists::{self as db, VideoPlaylist, VideoPlaylistItem, What};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::json::Json;
use crate::state::SharedState;

pub struct PlaylistError(StatusCode, &'static str);

impl IntoResponse for PlaylistError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error_code": self.1 }))).into_response()
    }
}

impl From<lisek_db::DbError> for PlaylistError {
    fn from(e: lisek_db::DbError) -> Self {
        tracing::error!(error = %e, "playlists: database error");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

const NOT_FOUND: PlaylistError = PlaylistError(StatusCode::NOT_FOUND, "playlist_not_found");

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, PlaylistError> {
    state.pool().ok_or(PlaylistError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

fn clean_name(name: &str) -> Result<&str, PlaylistError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 { Err(PlaylistError(StatusCode::BAD_REQUEST, "invalid_playlist_name")) } else { Ok(name) }
}

fn clean_description(text: &str) -> Result<&str, PlaylistError> {
    let text = text.trim();
    if text.chars().count() > 1000 { Err(PlaylistError(StatusCode::BAD_REQUEST, "invalid_playlist_description")) } else { Ok(text) }
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Marks the playlists that have this item (`contains`).
    contains: Option<Uuid>,
}

#[utoipa::path(get, path = "/api/playlists", tag = "playlists", params(ListQuery), responses((status = 200, body = Vec<VideoPlaylist>), (status = 401)), security(("lisek_auth" = [])))]
pub async fn list(auth: AuthUser, State(state): State<SharedState>, Query(q): Query<ListQuery>) -> Result<Json<Vec<VideoPlaylist>>, PlaylistError> {
    Ok(Json(db::list(&pool(&state)?, auth.user.id, &auth.access, q.contains).await?))
}

/// What to add: a film or an episode; with `scope` the whole season or
/// series this episode belongs to.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct AddToPlaylist {
    pub item_id: Uuid,
    /// `item` (default), `season` or `series`.
    #[serde(default)]
    pub scope: Option<String>,
    /// For `season`: its number.
    #[serde(default)]
    pub season: Option<i32>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct AddedToPlaylist {
    pub id: Uuid,
    /// Items added now; the ones already in the playlist do not count.
    pub added: u64,
}

async fn wanted(pool: &lisek_db::PgPool, auth: &AuthUser, add: &AddToPlaylist) -> Result<Vec<Uuid>, PlaylistError> {
    let what = match (add.scope.as_deref(), add.season) {
        (None | Some("item"), _) => What::Item,
        (Some("season"), Some(n)) => What::Season(n),
        (Some("series"), _) => What::Series,
        _ => return Err(PlaylistError(StatusCode::BAD_REQUEST, "bad_request")),
    };
    let ids = db::expand(pool, &auth.access, add.item_id, what).await?;
    if ids.is_empty() { Err(PlaylistError(StatusCode::NOT_FOUND, "media_not_found")) } else { Ok(ids) }
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct NewPlaylist {
    /// 1 to 100 characters.
    pub name: String,
    /// Up to 1000 characters.
    #[serde(default)]
    pub description: Option<String>,
    /// The first thing to put in it.
    #[serde(default)]
    pub add: Option<AddToPlaylist>,
}

#[utoipa::path(post, path = "/api/playlists", tag = "playlists", request_body = NewPlaylist, responses((status = 201, body = AddedToPlaylist), (status = 400, description = "invalid_playlist_name, invalid_playlist_description, too_many_playlists"), (status = 401), (status = 404, description = "media_not_found")), security(("lisek_auth" = [])))]
pub async fn create(auth: AuthUser, State(state): State<SharedState>, Json(body): Json<NewPlaylist>) -> Result<(StatusCode, Json<AddedToPlaylist>), PlaylistError> {
    let pool = pool(&state)?;
    let name = clean_name(&body.name)?;
    let description = clean_description(body.description.as_deref().unwrap_or_default())?;
    // First what may fail, so that a refusal leaves no empty playlist.
    let items = match &body.add {
        Some(add) => wanted(&pool, &auth, add).await?,
        None => Vec::new(),
    };
    let id = db::create(&pool, auth.user.id, name, description).await?.ok_or(PlaylistError(StatusCode::BAD_REQUEST, "too_many_playlists"))?;
    let added = if items.is_empty() { 0 } else { db::append(&pool, auth.user.id, id, &items).await?.unwrap_or(0) };
    Ok((StatusCode::CREATED, Json(AddedToPlaylist { id, added })))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct VideoPlaylistDetail {
    #[serde(flatten)]
    pub playlist: VideoPlaylist,
    /// In playlist order.
    pub items: Vec<VideoPlaylistItem>,
}

#[utoipa::path(get, path = "/api/playlists/{playlist_id}", tag = "playlists", params(("playlist_id" = Uuid, Path)), responses((status = 200, body = VideoPlaylistDetail), (status = 401), (status = 404, description = "playlist_not_found")), security(("lisek_auth" = [])))]
pub async fn get(auth: AuthUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<VideoPlaylistDetail>, PlaylistError> {
    let (playlist, items) = db::get(&pool(&state)?, auth.user.id, &auth.access, id).await?.ok_or(NOT_FOUND)?;
    Ok(Json(VideoPlaylistDetail { playlist, items }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct UpdatePlaylist {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// The new order: every item that stays. One left out is removed.
    #[serde(default)]
    pub item_ids: Option<Vec<Uuid>>,
}

#[utoipa::path(put, path = "/api/playlists/{playlist_id}", tag = "playlists", params(("playlist_id" = Uuid, Path)), request_body = UpdatePlaylist, responses((status = 204), (status = 400, description = "invalid_playlist_name, invalid_playlist_description"), (status = 401), (status = 404, description = "playlist_not_found")), security(("lisek_auth" = [])))]
pub async fn update(auth: AuthUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(body): Json<UpdatePlaylist>) -> Result<StatusCode, PlaylistError> {
    let name = body.name.as_deref().map(clean_name).transpose()?;
    let description = body.description.as_deref().map(clean_description).transpose()?;
    if body.item_ids.as_ref().is_some_and(|ids| ids.len() as i64 > db::MAX_ITEMS) {
        return Err(PlaylistError(StatusCode::BAD_REQUEST, "bad_request"));
    }
    if db::update(&pool(&state)?, auth.user.id, &auth.access, id, name, description, body.item_ids.as_deref()).await? { Ok(StatusCode::NO_CONTENT) } else { Err(NOT_FOUND) }
}

#[utoipa::path(delete, path = "/api/playlists/{playlist_id}", tag = "playlists", params(("playlist_id" = Uuid, Path)), responses((status = 204), (status = 401), (status = 404, description = "playlist_not_found")), security(("lisek_auth" = [])))]
pub async fn delete(auth: AuthUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<StatusCode, PlaylistError> {
    if db::delete(&pool(&state)?, auth.user.id, id).await? { Ok(StatusCode::NO_CONTENT) } else { Err(NOT_FOUND) }
}

#[utoipa::path(post, path = "/api/playlists/{playlist_id}/items", tag = "playlists", params(("playlist_id" = Uuid, Path)), request_body = AddToPlaylist, responses((status = 200, body = AddedToPlaylist), (status = 400), (status = 401), (status = 404, description = "playlist_not_found, media_not_found")), security(("lisek_auth" = [])))]
pub async fn add(auth: AuthUser, State(state): State<SharedState>, Path(id): Path<Uuid>, Json(body): Json<AddToPlaylist>) -> Result<Json<AddedToPlaylist>, PlaylistError> {
    let pool = pool(&state)?;
    let items = wanted(&pool, &auth, &body).await?;
    let added = db::append(&pool, auth.user.id, id, &items).await?.ok_or(NOT_FOUND)?;
    Ok(Json(AddedToPlaylist { id, added }))
}

#[utoipa::path(delete, path = "/api/playlists/{playlist_id}/items/{item_id}", tag = "playlists", params(("playlist_id" = Uuid, Path), ("item_id" = Uuid, Path)), responses((status = 204), (status = 401), (status = 404, description = "playlist_not_found")), security(("lisek_auth" = [])))]
pub async fn remove(auth: AuthUser, State(state): State<SharedState>, Path((id, item)): Path<(Uuid, Uuid)>) -> Result<StatusCode, PlaylistError> {
    if db::remove_item(&pool(&state)?, auth.user.id, id, item).await? { Ok(StatusCode::NO_CONTENT) } else { Err(NOT_FOUND) }
}
