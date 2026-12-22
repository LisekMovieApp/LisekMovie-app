//! Hardware diagnostics and GPU load (Faza 13), for the admin tab
//! "Sprzęt i Transkodowanie". The survey itself lives in
//! `lisek_playback::hardware`, the balancing in `lisek_playback::gpu`.

use crate::json::Json;
use axum::extract::State;
use axum::http::StatusCode;
use lisek_core::playback_settings::HardwareDevice;
use lisek_playback::hardware::{self, BalancingInfo, HardwareReport};
use serde::{Deserialize, Serialize};

use crate::auth::AdminUser;
use crate::playback::{PlaybackError, pool};
use crate::state::SharedState;

/// Runs the hardware survey with the saved playback settings (FFmpeg
/// path, balancing) and returns it. Takes a few seconds.
#[utoipa::path(post, path = "/api/admin/hardware/diagnostics", responses((status = 200, body = HardwareReport), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn diagnostics(
    _admin: AdminUser,
    State(state): State<SharedState>,
) -> Result<Json<HardwareReport>, PlaybackError> {
    let settings = lisek_db::playback::settings(&pool(&state).await?).await?;
    Ok(Json(hardware::diagnose(&settings).await))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct HardwareStatus {
    /// The latest diagnostics since the server started, if any.
    pub report: Option<HardwareReport>,
    /// Live: devices transcodes are spread over and their load.
    pub balancing: BalancingInfo,
    /// The saved pool (Faza 14), also when no diagnostics ran yet.
    pub pool: Vec<HardwareDevice>,
    /// Faza 21: devices found working or broken (tests before sessions,
    /// diagnostics, failed transcodes). A broken one is skipped and its
    /// sessions run on the CPU.
    pub health: Vec<lisek_playback::hw_health::DeviceHealth>,
}

#[utoipa::path(get, path = "/api/admin/hardware", responses((status = 200, body = HardwareStatus), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn status(
    _admin: AdminUser,
    State(state): State<SharedState>,
) -> Result<Json<HardwareStatus>, PlaybackError> {
    let settings = lisek_db::playback::settings(&pool(&state).await?).await?;
    Ok(Json(HardwareStatus {
        report: hardware::last_report(),
        balancing: hardware::balancing(&settings).await,
        pool: settings.hardware_pool,
        health: lisek_playback::hw_health::snapshot(),
    }))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct PoolRequest {
    /// The whole pool as the admin panel shows it (enabled and disabled).
    pub devices: Vec<HardwareDevice>,
    /// Transcode with the pool (`hardware_acceleration = "pool"`). Off:
    /// back to the CPU when the pool was in use; other modes stay.
    pub use_pool: bool,
}

/// Saves the transcoding pool from the "Sprzęt i Transkodowanie" panel.
/// Running sessions keep their device; new ones use the new pool.
#[utoipa::path(put, path = "/api/admin/hardware/pool", request_body = PoolRequest, responses((status = 200, body = HardwareStatus), (status = 400, description = "invalid_pool"), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn set_pool(
    _admin: AdminUser,
    State(state): State<SharedState>,
    Json(req): Json<PoolRequest>,
) -> Result<Json<HardwareStatus>, PlaybackError> {
    let pool = pool(&state).await?;
    let mut settings = lisek_db::playback::settings(&pool).await?;
    let mut ids = std::collections::HashSet::new();
    if !req.devices.iter().all(|d| ids.insert(d.id())) {
        return Err(PlaybackError(StatusCode::BAD_REQUEST, "invalid_pool"));
    }
    settings.hardware_pool = req.devices;
    if req.use_pool {
        settings.hardware_acceleration = "pool".into();
    } else if settings.hardware_acceleration == "pool" {
        settings.hardware_acceleration = "none".into();
    }
    if !settings.validate() {
        return Err(PlaybackError(StatusCode::BAD_REQUEST, "invalid_pool"));
    }
    lisek_db::playback::set_settings(&pool, &settings).await?;
    // Other devices or paths: test them again.
    lisek_playback::hw_health::reset();
    Ok(Json(HardwareStatus {
        report: hardware::last_report(),
        balancing: hardware::balancing(&settings).await,
        pool: settings.hardware_pool,
        health: lisek_playback::hw_health::snapshot(),
    }))
}

// --- Faza 41: hardware acceleration found by the server --------------------------

#[derive(Serialize, utoipa::ToSchema)]
pub struct AutoStatus {
    /// The last survey of this kind (at the first start or on request).
    pub last: Option<lisek_db::playback::HardwareAutodetect>,
    /// What the survey would switch on (`null`: the CPU stays).
    pub suggestion: Option<hardware::AutoChoice>,
    /// The `hardware_acceleration` setting now.
    pub current_mode: String,
    /// An administrator saved a hardware setting: the server only suggests.
    pub manual: bool,
}

fn summary(report: &HardwareReport) -> (Option<hardware::AutoChoice>, serde_json::Value, Vec<String>) {
    let tests = serde_json::json!(report
        .encoders
        .iter()
        .filter(|t| t.used_by_lisek)
        .map(|t| serde_json::json!({"encoder": t.encoder, "api": t.api, "codec": t.codec, "device": t.device, "ok": t.ok, "error": t.error}))
        .collect::<Vec<_>>());
    (hardware::choose_auto(&report.encoders), tests, hardware::hints(report))
}

async fn auto_status(pool: &lisek_db::PgPool) -> Result<AutoStatus, PlaybackError> {
    let settings = lisek_db::playback::settings(pool).await?;
    let last = lisek_db::playback::hardware_autodetect(pool).await?;
    let manual = lisek_db::playback::hardware_chosen(pool).await? && !last.as_ref().is_some_and(|l| l.applied && l.mode.as_deref() == Some(settings.hardware_acceleration.as_str()));
    let suggestion = last.as_ref().and_then(|l| {
        Some(hardware::AutoChoice { mode: l.mode.clone()?, encoder: l.encoder.clone().unwrap_or_default(), device: l.device.clone() })
    });
    Ok(AutoStatus { last, suggestion, current_mode: settings.hardware_acceleration, manual })
}

/// At start: on an installation whose administrator never chose hardware
/// acceleration, test the encoders once and switch the best one on (the
/// panel says so). A saved choice (also "none") is never touched; neither
/// is a server that already ran this survey.
pub async fn autodetect_on_start(state: SharedState) {
    if std::env::var("LISEK_HW_AUTODETECT").is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("off")) {
        return;
    }
    // After the First-Run Wizard, when there is a database.
    tokio::time::sleep(std::time::Duration::from_secs(20)).await;
    let pool = loop {
        if let Some(pool) = state.pool() {
            break pool;
        }
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    };
    let ran = matches!(lisek_db::playback::hardware_autodetect(&pool).await, Ok(Some(_)));
    let chosen = lisek_db::playback::hardware_chosen(&pool).await.unwrap_or(true);
    if ran || chosen {
        return;
    }
    let Ok(settings) = lisek_db::playback::settings(&pool).await else { return };
    let report = hardware::diagnose(&settings).await;
    let (choice, tests, hints) = summary(&report);
    // Checked again: the administrator may have saved meanwhile.
    let still_free = !lisek_db::playback::hardware_chosen(&pool).await.unwrap_or(true);
    let applied = match &choice {
        Some(choice) if still_free => {
            let new = hardware::apply_choice(&settings, choice);
            new.validate() && lisek_db::playback::set_settings(&pool, &new).await.is_ok()
        }
        _ => false,
    };
    if applied {
        lisek_playback::hw_health::reset();
        tracing::info!(mode = ?choice.as_ref().map(|c| &c.mode), encoder = ?choice.as_ref().map(|c| &c.encoder), "hardware acceleration found and switched on; the administrator can change it in Sprzęt i Transkodowanie");
    } else {
        tracing::info!(hints = ?hints, "no hardware encoder passed its test; transcoding stays on the CPU");
    }
    let _ = lisek_db::playback::record_hardware_autodetect(
        &pool,
        choice.as_ref().map(|c| c.mode.as_str()),
        choice.as_ref().map(|c| c.encoder.as_str()),
        choice.as_ref().and_then(|c| c.device.as_deref()),
        applied,
        &tests,
        &hints,
    )
    .await;
}

#[utoipa::path(get, path = "/api/admin/hardware/auto", responses((status = 200, body = AutoStatus), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn auto(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<AutoStatus>, PlaybackError> {
    Ok(Json(auto_status(&pool(&state).await?).await?))
}

/// "Wykryj ponownie": the survey again; the result is a suggestion (the
/// setting changes only with "apply").
#[utoipa::path(post, path = "/api/admin/hardware/auto/detect", responses((status = 200, body = AutoStatus), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn auto_detect(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<AutoStatus>, PlaybackError> {
    let pool = pool(&state).await?;
    let settings = lisek_db::playback::settings(&pool).await?;
    let report = hardware::diagnose(&settings).await;
    let (choice, tests, hints) = summary(&report);
    lisek_db::playback::record_hardware_autodetect(
        &pool,
        choice.as_ref().map(|c| c.mode.as_str()),
        choice.as_ref().map(|c| c.encoder.as_str()),
        choice.as_ref().and_then(|c| c.device.as_deref()),
        false,
        &tests,
        &hints,
    )
    .await?;
    Ok(Json(auto_status(&pool).await?))
}

/// Switches the suggestion on (one click; from now on a manual choice).
#[utoipa::path(post, path = "/api/admin/hardware/auto/apply", responses((status = 200, body = AutoStatus), (status = 400, description = "nothing_to_apply"), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn auto_apply(_admin: AdminUser, State(state): State<SharedState>) -> Result<Json<AutoStatus>, PlaybackError> {
    let pool = pool(&state).await?;
    let status = auto_status(&pool).await?;
    let Some(choice) = status.suggestion else {
        return Err(PlaybackError(StatusCode::BAD_REQUEST, "nothing_to_apply"));
    };
    let settings = lisek_db::playback::settings(&pool).await?;
    let new = hardware::apply_choice(&settings, &choice);
    if !new.validate() {
        return Err(PlaybackError(StatusCode::BAD_REQUEST, "nothing_to_apply"));
    }
    lisek_db::playback::set_settings(&pool, &new).await?;
    lisek_playback::hw_health::reset();
    Ok(Json(auto_status(&pool).await?))
}
