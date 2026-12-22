//! Faza 46: the endpoints. Everything under `/api/admin/files` needs an
//! administrator's session (API keys and media tokens never pass `AdminUser`);
//! every change is written to the audit log. Two read-only endpoints serve
//! every signed-in user: an item's file status and the card flags.

use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::json::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::check::{self, CheckProgress, Target};
use super::plan::{Plan, PlanRequest};
use super::remove::{self, Actor, ExecuteRequest, Outcome, Refused};
use super::reupload;
use crate::auth::{AdminUser, AuthUser};
use crate::dashboard::audit;
use crate::state::SharedState;
use lisek_db::files::{Exclusion, Expectation, FileSettings, MissingRow, RelinkCandidate};

#[derive(Debug)]
pub struct FilesError(pub StatusCode, pub &'static str);

fn messages(code: &str) -> (&'static str, &'static str) {
    match code {
        "server_not_ready" => ("The server is not ready yet.", "Serwer jeszcze nie jest gotowy."),
        "plan_stale" => ("Something changed since the preview. Look at the plan again.", "Od podglądu coś się zmieniło. Sprawdź plan jeszcze raz."),
        "operation_running" => ("Another removal in this library is running. Try again in a moment.", "W tej bibliotece trwa już inna operacja. Spróbuj za chwilę."),
        "scan_running" => ("This library is being scanned. Try again when the scan ends.", "Ta biblioteka jest właśnie skanowana. Spróbuj po zakończeniu skanu."),
        "confirmation_required" => ("Type the confirmation to remove.", "Wpisz potwierdzenie, aby usunąć."),
        "read_only_storage" => ("The folder cannot be written to (read-only disk or volume).", "Do folderu nie da się zapisywać (dysk lub wolumen tylko do odczytu)."),
        "nothing_to_remove" => ("Nothing to remove.", "Nie ma czego usuwać."),
        "already_waiting" => ("This item already waits for a re-upload.", "Ta pozycja już czeka na re-upload."),
        "items_gone" => ("This item no longer exists.", "Ta pozycja już nie istnieje."),
        "rate_limited" => ("Too many operations; wait a moment.", "Za dużo operacji; odczekaj chwilę."),
        "check_running" => ("A file check is already running.", "Sprawdzanie plików już trwa."),
        "invalid_request" => ("Invalid request.", "Nieprawidłowe żądanie."),
        "not_found" => ("Not found.", "Nie znaleziono."),
        _ => ("The server could not do that.", "Serwer nie mógł tego zrobić."),
    }
}

impl IntoResponse for FilesError {
    fn into_response(self) -> Response {
        let (en, pl) = messages(self.1);
        (self.0, Json(json!({"error_code": self.1, "message": en, "message_pl": pl}))).into_response()
    }
}

impl From<lisek_db::DbError> for FilesError {
    fn from(error: lisek_db::DbError) -> Self {
        tracing::warn!(%error, "files: database error");
        FilesError(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
    }
}

fn pool(state: &SharedState) -> Result<lisek_db::PgPool, FilesError> {
    state.pool().ok_or(FilesError(StatusCode::SERVICE_UNAVAILABLE, "server_not_ready"))
}

/// At most 30 changing operations a minute per administrator.
fn allow(admin: Uuid) -> bool {
    static SEEN: LazyLock<Mutex<HashMap<Uuid, Vec<Instant>>>> = LazyLock::new(Default::default);
    let Ok(mut seen) = SEEN.lock() else { return true };
    let list = seen.entry(admin).or_default();
    list.retain(|t| t.elapsed() < Duration::from_secs(60));
    if list.len() >= 30 {
        return false;
    }
    list.push(Instant::now());
    true
}

fn limited(admin: &AdminUser) -> Result<(), FilesError> {
    if allow(admin.0.user.id) { Ok(()) } else { Err(FilesError(StatusCode::TOO_MANY_REQUESTS, "rate_limited")) }
}

// ---- Plan and removal ---------------------------------------------------------------------------

/// The plan of a removal (reads only; nothing changes on disk).
#[utoipa::path(post, path = "/api/admin/files/plan", tag = "admin", request_body = PlanRequest, responses((status = 200, body = Plan), (status = 403)), security(("lisek_auth" = [])))]
pub async fn plan(_admin: AdminUser, State(state): State<SharedState>, Json(req): Json<PlanRequest>) -> Result<Json<Plan>, FilesError> {
    let pool = pool(&state)?;
    let plan = remove::build_plan(&pool, &req).await?;
    if plan.items.is_empty() {
        return Err(FilesError(StatusCode::NOT_FOUND, "items_gone"));
    }
    Ok(Json(plan))
}

/// Carries out a removal previewed with `/plan` (`plan_id` must still match).
#[utoipa::path(post, path = "/api/admin/files/remove", tag = "admin", request_body = ExecuteRequest, responses((status = 200, body = Outcome), (status = 409), (status = 403)), security(("lisek_auth" = [])))]
pub async fn remove_items(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<ExecuteRequest>) -> Result<Json<Outcome>, FilesError> {
    limited(&admin)?;
    let pool = pool(&state)?;
    let actor = Actor { id: Some(admin.0.user.id), name: &admin.0.user.username };
    match remove::execute(&state, &pool, &req, actor).await {
        Ok((outcome, plan)) => {
            let failed: Vec<&str> = outcome.files.iter().filter(|f| !f.ok).map(|f| f.path.as_str()).collect();
            audit(
                &state,
                &admin,
                "files_remove",
                Some(plan.title.clone()),
                json!({
                    "mode": req.plan.mode.as_str(), "scope": format!("{:?}", req.plan.scope).to_lowercase(),
                    "items": outcome.removed_items, "kept": outcome.kept_items.len(), "files_removed": outcome.files_removed,
                    "bytes": outcome.bytes_removed, "failed": failed, "reupload_group": outcome.reupload_group,
                    "exclude_from_scan": plan.exclude_from_scan, "sessions_ended": outcome.sessions_ended,
                }),
                Some(if outcome.kept_items.is_empty() { "ok".into() } else { "partial".into() }),
            );
            Ok(Json(outcome))
        }
        Err(refused) => {
            let status = match refused {
                Refused::ConfirmationRequired | Refused::NothingToRemove => StatusCode::BAD_REQUEST,
                Refused::Gone => StatusCode::NOT_FOUND,
                _ => StatusCode::CONFLICT,
            };
            Err(FilesError(status, refused.code()))
        }
    }
}

// ---- Waiting re-uploads -------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReuploadGroup {
    pub group_id: Uuid,
    pub title: String,
    pub scope: String,
    pub mode: String,
    pub library_id: Uuid,
    pub created_by_name: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// `waiting` while any row waits, else `fulfilled`.
    pub status: String,
    pub total: usize,
    pub fulfilled: usize,
    /// The old file is back in Lisek unchanged ("czekam na nowy").
    pub old_file_present: usize,
    pub rows: Vec<Expectation>,
}

#[utoipa::path(get, path = "/api/admin/files/reuploads", tag = "admin", responses((status = 200, body = Vec<ReuploadGroup>)), security(("lisek_auth" = [])))]
pub async fn reuploads(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<ReuploadGroup>>, FilesError> {
    let pool = pool(&state)?;
    // Windows that ended since the hourly sweep end now (nothing shown past its time).
    lisek_db::files::expire(&pool, Utc::now()).await?;
    let rows = lisek_db::files::expectations(&pool).await?;
    let still = reupload::old_file_still_there(&pool, &rows).await;
    let mut groups: BTreeMap<Uuid, ReuploadGroup> = BTreeMap::new();
    for r in rows {
        let g = groups.entry(r.group_id).or_insert_with(|| ReuploadGroup {
            group_id: r.group_id,
            title: r.title.clone(),
            scope: r.scope.clone(),
            mode: r.mode.clone(),
            library_id: r.library_id,
            created_by_name: r.created_by_name.clone(),
            created_at: r.created_at,
            expires_at: r.expires_at,
            status: "fulfilled".into(),
            total: 0,
            fulfilled: 0,
            old_file_present: 0,
            rows: Vec::new(),
        });
        g.total += 1;
        if r.status == "fulfilled" {
            g.fulfilled += 1;
        }
        if r.status == "waiting" {
            g.status = "waiting".into();
        }
        if still.contains(&r.id) {
            g.old_file_present += 1;
        }
        g.expires_at = g.expires_at.max(r.expires_at);
        g.rows.push(r);
    }
    let mut list: Vec<ReuploadGroup> = groups.into_values().collect();
    list.sort_by_key(|g| std::cmp::Reverse(g.created_at));
    Ok(Json(list))
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ExtendRequest {
    pub days: i64,
}

#[utoipa::path(post, path = "/api/admin/files/reuploads/{group}/extend", tag = "admin", params(("group" = Uuid, Path)), request_body = ExtendRequest, responses((status = 204), (status = 404)), security(("lisek_auth" = [])))]
pub async fn extend(admin: AdminUser, State(state): State<SharedState>, Path(group): Path<Uuid>, Json(req): Json<ExtendRequest>) -> Result<StatusCode, FilesError> {
    limited(&admin)?;
    if !(1..=30).contains(&req.days) {
        return Err(FilesError(StatusCode::BAD_REQUEST, "invalid_request"));
    }
    let changed = lisek_db::files::extend(&pool(&state)?, group, req.days, Utc::now()).await?;
    if changed == 0 {
        return Err(FilesError(StatusCode::NOT_FOUND, "not_found"));
    }
    audit(&state, &admin, "reupload_extend", Some(group.to_string()), json!({"days": req.days}), Some("ok".into()));
    Ok(StatusCode::NO_CONTENT)
}

/// Cancels a waiting re-upload: the users' kept data is deleted with it.
#[utoipa::path(delete, path = "/api/admin/files/reuploads/{group}", tag = "admin", params(("group" = Uuid, Path)), responses((status = 204), (status = 404)), security(("lisek_auth" = [])))]
pub async fn cancel(admin: AdminUser, State(state): State<SharedState>, Path(group): Path<Uuid>) -> Result<StatusCode, FilesError> {
    limited(&admin)?;
    let changed = lisek_db::files::cancel(&pool(&state)?, group).await?;
    if changed == 0 {
        return Err(FilesError(StatusCode::NOT_FOUND, "not_found"));
    }
    audit(&state, &admin, "reupload_cancel", Some(group.to_string()), json!({"rows": changed}), Some("ok".into()));
    Ok(StatusCode::NO_CONTENT)
}

// ---- Missing files ------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct UploadingFile {
    pub path: String,
    pub seen_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MissingResponse {
    pub items: Vec<MissingRow>,
    pub relink: Vec<RelinkCandidate>,
    pub alerts: Vec<super::StorageAlert>,
    pub uploading: Vec<UploadingFile>,
    pub check: CheckProgress,
}

#[utoipa::path(get, path = "/api/admin/files/missing", tag = "admin", responses((status = 200, body = MissingResponse)), security(("lisek_auth" = [])))]
pub async fn missing(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<MissingResponse>, FilesError> {
    let pool = pool(&state)?;
    Ok(Json(MissingResponse {
        items: lisek_db::files::missing(&pool).await?,
        relink: lisek_db::files::relink_candidates(&pool).await?,
        alerts: super::alerts(),
        uploading: super::uploading().into_iter().map(|(path, seen_at)| UploadingFile { path, seen_at }).collect(),
        check: check::progress(),
    }))
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct MissingAction {
    /// `recheck`, `snooze` (7 days), `remove` (only from Lisek) or
    /// `remove_reupload` (from Lisek, waiting for the file).
    pub action: String,
    pub ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ActionResult {
    pub changed: usize,
}

#[utoipa::path(post, path = "/api/admin/files/missing/actions", tag = "admin", request_body = MissingAction, responses((status = 200, body = ActionResult), (status = 400)), security(("lisek_auth" = [])))]
pub async fn missing_action(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<MissingAction>) -> Result<Json<ActionResult>, FilesError> {
    limited(&admin)?;
    if req.ids.is_empty() || req.ids.len() > 5000 {
        return Err(FilesError(StatusCode::BAD_REQUEST, "invalid_request"));
    }
    let pool = pool(&state)?;
    let changed = match req.action.as_str() {
        "recheck" => {
            if !check::start(state.clone(), Target::Items(req.ids.clone()), false) {
                return Err(FilesError(StatusCode::CONFLICT, "check_running"));
            }
            req.ids.len()
        }
        "snooze" => lisek_db::files::snooze(&pool, &req.ids, Utc::now() + chrono::Duration::days(7)).await? as usize,
        "remove" | "remove_reupload" => remove_rows(&state, &pool, &req.ids, req.action == "remove_reupload", &admin).await?,
        _ => return Err(FilesError(StatusCode::BAD_REQUEST, "invalid_request")),
    };
    audit(&state, &admin, "files_missing_action", None, json!({"action": req.action, "items": req.ids.len(), "changed": changed}), Some("ok".into()));
    Ok(Json(ActionResult { changed }))
}

/// Removes missing items from Lisek only (their files are already gone),
/// optionally waiting for a re-upload; one group per library.
async fn remove_rows(state: &SharedState, pool: &lisek_db::PgPool, ids: &[Uuid], wait: bool, admin: &AdminUser) -> Result<usize, FilesError> {
    let items = lisek_db::files::items_by_ids(pool, ids).await?;
    let settings = super::settings(pool).await;
    let mut by_library: BTreeMap<Uuid, Vec<&lisek_db::files::ItemRow>> = BTreeMap::new();
    for i in &items {
        by_library.entry(i.library_id).or_default().push(i);
    }
    let mut removed = 0;
    for (library, list) in by_library {
        let Some(_lock) = super::lock_library(library) else { return Err(FilesError(StatusCode::CONFLICT, "operation_running")) };
        let mut expectations = Vec::new();
        if wait {
            for i in &list {
                let snap = reupload::Snapshot { size: i.file_size, modified: i.file_modified_at, fingerprint: i.file_fingerprint.clone(), duration: i.duration_seconds, height: i.height, video_codec: i.video_codec.clone(), bitrate_kbps: i.bitrate_kbps };
                expectations.push(lisek_db::files::NewExpectation {
                    item_id: i.id,
                    scope: if i.item_type == "episode" { "episode" } else if i.library_type == "concerts" { "concert" } else { "movie" }.into(),
                    external_ids: i.provider_data.as_ref().map(lisek_db::identity::ids_of).unwrap_or_default(),
                    snapshot: serde_json::to_value(snap).unwrap_or_default(),
                    user_data: lisek_db::files::user_data(pool, i.id).await.unwrap_or_default(),
                });
            }
        }
        let now = Utc::now();
        let removal = lisek_db::files::Removal {
            items: list.clone(),
            expectations,
            mode: wait.then_some("keep_file"),
            group_id: Uuid::new_v4(),
            expires_at: wait.then(|| reupload::expires(now, settings.reupload_days)),
            created_by: Some(admin.0.user.id),
            created_by_name: admin.0.user.username.clone(),
            exclude_from_scan: false,
        };
        let channels = lisek_db::files::tv_channels_with(pool, &list.iter().map(|i| i.id).collect::<Vec<_>>()).await.unwrap_or_default();
        lisek_db::files::remove(pool, &removal).await?;
        remove::forget_artwork(&list.iter().map(|i| i.id).collect::<Vec<_>>()).await;
        for channel in channels {
            let _ = lisek_db::tv::rebuild(pool, channel, lisek_db::tv::RebuildMode::Refresh, Utc::now()).await;
        }
        removed += list.len();
    }
    state.tv_wakeup.notify_one();
    Ok(removed)
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct RelinkRequest {
    pub missing_id: Uuid,
    pub candidate_id: Uuid,
}

/// "To wygląda na przeniesiony plik: powiąż" (always the administrator's choice).
#[utoipa::path(post, path = "/api/admin/files/relink", tag = "admin", request_body = RelinkRequest, responses((status = 204), (status = 404)), security(("lisek_auth" = [])))]
pub async fn relink(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<RelinkRequest>) -> Result<StatusCode, FilesError> {
    limited(&admin)?;
    let pool = pool(&state)?;
    if !lisek_db::files::relink(&pool, req.missing_id, req.candidate_id).await? {
        return Err(FilesError(StatusCode::NOT_FOUND, "not_found"));
    }
    remove::forget_artwork(&[req.candidate_id]).await;
    audit(&state, &admin, "files_relink", Some(req.missing_id.to_string()), json!({"from": req.candidate_id}), Some("ok".into()));
    Ok(StatusCode::NO_CONTENT)
}

// ---- Checking files -----------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct CheckRequest {
    /// `all`, `library` (id), `items` (ids), `series` (an episode's id).
    pub scope: String,
    #[serde(default)]
    pub id: Option<Uuid>,
    #[serde(default)]
    pub ids: Vec<Uuid>,
}

#[utoipa::path(post, path = "/api/admin/files/check", tag = "admin", request_body = CheckRequest, responses((status = 202, body = CheckProgress), (status = 409)), security(("lisek_auth" = [])))]
pub async fn start_check(admin: AdminUser, State(state): State<SharedState>, Json(req): Json<CheckRequest>) -> Result<(StatusCode, Json<CheckProgress>), FilesError> {
    limited(&admin)?;
    let target = match (req.scope.as_str(), req.id) {
        ("all", _) => Target::All,
        ("library", Some(id)) => Target::Library(id),
        ("items", _) if !req.ids.is_empty() && req.ids.len() <= 5000 => Target::Items(req.ids.clone()),
        ("series", Some(id)) => {
            let items = lisek_db::files::items_for(&pool(&state)?, id, "series", None).await?;
            Target::Items(items.into_iter().map(|i| i.id).collect())
        }
        _ => return Err(FilesError(StatusCode::BAD_REQUEST, "invalid_request")),
    };
    if !check::start(state.clone(), target, false) {
        return Err(FilesError(StatusCode::CONFLICT, "check_running"));
    }
    audit(&state, &admin, "files_check", req.id.map(|i| i.to_string()), json!({"scope": req.scope}), None);
    Ok((StatusCode::ACCEPTED, Json(check::progress())))
}

#[utoipa::path(get, path = "/api/admin/files/check", tag = "admin", responses((status = 200, body = CheckProgress)), security(("lisek_auth" = [])))]
pub async fn check_progress(_admin: AdminUser) -> Json<CheckProgress> {
    Json(check::progress())
}

#[utoipa::path(delete, path = "/api/admin/files/check", tag = "admin", responses((status = 204)), security(("lisek_auth" = [])))]
pub async fn cancel_check(_admin: AdminUser) -> StatusCode {
    check::cancel();
    StatusCode::NO_CONTENT
}

// ---- Settings and exclusions --------------------------------------------------------------------

#[utoipa::path(get, path = "/api/admin/files/settings", tag = "admin", responses((status = 200, body = FileSettings)), security(("lisek_auth" = [])))]
pub async fn get_settings(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<FileSettings>, FilesError> {
    Ok(Json(lisek_db::files::settings(&pool(&state)?).await?))
}

#[utoipa::path(put, path = "/api/admin/files/settings", tag = "admin", request_body = FileSettings, responses((status = 200, body = FileSettings)), security(("lisek_auth" = [])))]
pub async fn put_settings(admin: AdminUser, State(state): State<SharedState>, Json(body): Json<FileSettings>) -> Result<Json<FileSettings>, FilesError> {
    limited(&admin)?;
    let pool = pool(&state)?;
    let clean = body.clean();
    lisek_db::files::save_settings(&pool, &clean).await?;
    super::forget_settings();
    audit(&state, &admin, "files_settings", None, serde_json::to_value(&clean).unwrap_or_default(), Some("ok".into()));
    Ok(Json(clean))
}

#[utoipa::path(get, path = "/api/admin/files/exclusions", tag = "admin", responses((status = 200, body = Vec<Exclusion>)), security(("lisek_auth" = [])))]
pub async fn exclusions(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Vec<Exclusion>>, FilesError> {
    Ok(Json(lisek_db::files::exclusions(&pool(&state)?).await?))
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ExclusionKey {
    pub library_id: Uuid,
    pub file_path: String,
}

#[utoipa::path(delete, path = "/api/admin/files/exclusions", tag = "admin", request_body = ExclusionKey, responses((status = 204), (status = 404)), security(("lisek_auth" = [])))]
pub async fn delete_exclusion(admin: AdminUser, State(state): State<SharedState>, Json(key): Json<ExclusionKey>) -> Result<StatusCode, FilesError> {
    limited(&admin)?;
    if lisek_db::files::remove_exclusion(&pool(&state)?, key.library_id, &key.file_path).await? == 0 {
        return Err(FilesError(StatusCode::NOT_FOUND, "not_found"));
    }
    audit(&state, &admin, "scan_exclusion_removed", Some(key.file_path.clone()), json!({}), Some("ok".into()));
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Badge {
    pub missing: i64,
    pub alerts: usize,
    pub waiting: usize,
}

/// Counters for the "Ostrzeżenia" tab and the main panel.
#[utoipa::path(get, path = "/api/admin/files/badge", tag = "admin", responses((status = 200, body = Badge)), security(("lisek_auth" = [])))]
pub async fn badge(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<Badge>, FilesError> {
    let pool = pool(&state)?;
    let waiting = lisek_db::files::waiting_groups(&pool).await.unwrap_or(0);
    Ok(Json(Badge { missing: lisek_db::files::missing_count(&pool, Utc::now()).await?, alerts: super::alerts().len(), waiting: waiting as usize }))
}

// ---- For every user -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ItemFileStatus {
    /// `missing` (shown as "Niedostępne") or None.
    pub state: Option<String>,
    pub missing_since: Option<DateTime<Utc>>,
    /// "Zreuploadowano" while within the badge window.
    pub reuploaded_at: Option<DateTime<Utc>>,
    #[schema(value_type = Option<Object>)]
    pub reupload_change: Option<serde_json::Value>,
}

#[utoipa::path(get, path = "/api/media/{id}/file-status", tag = "media", params(("id" = Uuid, Path)), responses((status = 200, body = ItemFileStatus), (status = 404)), security(("lisek_auth" = [])))]
pub async fn file_status(auth: AuthUser, State(state): State<SharedState>, Path(id): Path<Uuid>) -> Result<Json<ItemFileStatus>, FilesError> {
    let pool = pool(&state)?;
    if lisek_db::access::item_visible(&pool, id, &auth.access).await? != Some(true) {
        return Err(FilesError(StatusCode::NOT_FOUND, "not_found"));
    }
    let s = lisek_db::files::file_status(&pool, id).await?.ok_or(FilesError(StatusCode::NOT_FOUND, "not_found"))?;
    let days = super::settings(&pool).await.badge_days;
    let recent = s.reuploaded_at.filter(|at| *at > Utc::now() - chrono::Duration::days(i64::from(days)));
    Ok(Json(ItemFileStatus {
        state: s.file_state.filter(|f| f == "missing"),
        missing_since: s.missing_since,
        reupload_change: recent.and(s.reupload_change),
        reuploaded_at: recent,
    }))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Flags {
    pub reuploaded: Vec<lisek_db::files::ItemFlag>,
    pub missing: Vec<Uuid>,
}

/// Card chips: "Zreuploadowano" (recent) and "Niedostępne" (item ids only).
#[utoipa::path(get, path = "/api/media/file-flags", tag = "media", responses((status = 200, body = Flags)), security(("lisek_auth" = [])))]
pub async fn file_flags(_auth: AuthUser, State(state): State<SharedState>) -> Result<Json<Flags>, FilesError> {
    let pool = pool(&state)?;
    let days = super::settings(&pool).await.badge_days;
    let rows = lisek_db::files::flags(&pool, Utc::now() - chrono::Duration::days(i64::from(days))).await?;
    let missing = rows.iter().filter(|r| r.missing).map(|r| r.id).collect();
    let reuploaded = rows.into_iter().filter(|r| r.reuploaded_at.is_some()).collect();
    Ok(Json(Flags { reuploaded, missing }))
}
