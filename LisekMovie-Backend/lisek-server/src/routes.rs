//! Every HTTP route, and the OpenAPI document generated from the same
//! registrations (`utoipa-axum`): a handler is reachable exactly when it is
//! documented, and its path comes from its own `#[utoipa::path]`.
//!
//! Three groups, by who may call them:
//! - `public`: no session (health, setup wizard, login, and the two
//!   ticket-authenticated playback streams);
//! - `session`: what an account with a temporary password may do (see who it
//!   is, set its own password, sign out). Guarded by `SessionUser`;
//! - `user`: any signed-in account that set its own password. An `AuthUser`
//!   layer guards the whole group (Faza 49: it was `SessionUser`, so a
//!   handler could let a temporary password in by mistake);
//! - `bots`: `/api/bot/*`, for programs with an API key (Faza 52), and
//!   `iptv`, for players with one;
//! - `admin`: every `/api/admin/*` route. The `AdminUser` extractor runs as
//!   a `route_layer` in front of the whole group, so no handler in it can be
//!   reached by a non-administrator, whatever its own parameters say.

use std::sync::Arc;

use axum::Router;
use axum::http::header;
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::get;
use utoipa::OpenApi;
use utoipa::openapi::OpenApi as OpenApiDoc;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::auth::{AdminUser, AuthUser, SessionUser};
use crate::openapi::ApiDoc;
use crate::state::SharedState;
use crate::{video_playlists,
    book_edit, bot,
    achievements, admin, bug_reports, dashboard, analytics, api_keys, auth, clients, device_code, iptv, browser_notifications, collections, details, download, editor, external_metadata, events, eye, games, hardware, identify, livetv, logging, media,
    images, metrics, notify, panel_ticket, people, playback, profile, scan_jobs, search, series, setup, stats, syncplay, telemetry, trickplay, tv, tvport, tvwatch, users, concerts, music, audiobooks, ebooks, tv_studio,
};

#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct HealthResponse {
    pub status: &'static str,
    pub service: &'static str,
    /// The running server's version (`1.0.0-beta`).
    pub version: &'static str,
}

#[utoipa::path(get,path="/api/health",tag="setup",responses((status=200,body=HealthResponse)))]
pub async fn health() -> axum::Json<HealthResponse> {
    axum::Json(HealthResponse {
        status: "ok",
        service: "lisek-server",
        version: env!("CARGO_PKG_VERSION"),
    })
}

fn public() -> OpenApiRouter<SharedState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi())
        .routes(routes!(health))
        .routes(routes!(setup::status))
        .routes(routes!(setup::test_database))
        .routes(routes!(setup::finish))
        .routes(routes!(auth::login))
        .routes(routes!(auth::refresh))
        .routes(routes!(device_code::start))
        .routes(routes!(device_code::token))
        .routes(routes!(clients::hello))
        .routes(routes!(clients::system_info))
        // Authorized by the item-scoped playback ticket in the query
        // string, not a session: <video>, hls.js and <track> cannot send
        // headers.
        .routes(routes!(playback::stream))
        .routes(routes!(download::download))
        .routes(routes!(playback::hls))
        .routes(routes!(playback::subtitles))
        // Authenticates with its first WebSocket frame: browsers cannot set
        // headers on a WebSocket handshake.
        .routes(routes!(browser_notifications::socket))
        // Faza 20: watch together; the session comes in the first frame.
        .routes(routes!(syncplay::socket))
        // Faza 20: live TV segments, authorized by the ticket in the path.
        .routes(routes!(tvwatch::stream))
        // An admin session or the bots' read-only `X-Lisek-Stats-Key`
        // (checked by the handler's `StatsReader`).
        .routes(routes!(stats::summary))
        // Browser errors, signed in or not (rate-limited per address).
        .routes(routes!(logging::client))
}

/// Faza 26: the IPTV provider. Guarded by an API key with the `iptv` scope
/// (header or `?key=`), and logged with the key masked.
fn iptv() -> OpenApiRouter<SharedState> {
    OpenApiRouter::new()
        .routes(routes!(iptv::channels_m3u))
        .routes(routes!(iptv::epg_xml))
        .routes(routes!(iptv::logo))
        .routes(routes!(iptv::poster))
        .routes(routes!(iptv::stream))
        .layer(middleware::from_fn(iptv::log_request))
}

/// Faza 52: the bot API. Guarded by an API key in the header
/// ([`bot::BotGuard`]); each handler asks for its own scope.
fn bots() -> OpenApiRouter<SharedState> {
    OpenApiRouter::new()
        .routes(routes!(bot::libraries))
        .routes(routes!(bot::recent))
        .routes(routes!(bot::image))
        .routes(routes!(bot::warnings))
        .routes(routes!(events::api::list))
        .routes(routes!(events::api::stream))
        .routes(routes!(bot::reports))
        .routes(routes!(bot::leaderboard))
        .routes(routes!(bot::records))
        .routes(routes!(bot::games_summary))
        .routes(routes!(bot::achievements))
}

/// Open to an account that still has a temporary password.
fn session() -> OpenApiRouter<SharedState> {
    OpenApiRouter::new().routes(routes!(auth::me)).routes(routes!(auth::logout)).routes(routes!(users::change))
}

fn user() -> OpenApiRouter<SharedState> {
    OpenApiRouter::new()
        // Faza 42: problem reports from the apps (multipart, read in the handler).
        .routes(routes!(bug_reports::create))
        .routes(routes!(clients::my_devices))
        .routes(routes!(clients::rename_device, clients::sign_out_device))
        .routes(routes!(clients::sign_out_session))
        .routes(routes!(clients::sign_out_others))
        .routes(routes!(clients::media_token))
        .routes(routes!(device_code::lookup))
        .routes(routes!(device_code::approve))
        .routes(routes!(profile::set_language))
        .routes(routes!(profile::upload_avatar, profile::delete_avatar))
        .routes(routes!(profile::get_avatar))
        .routes(routes!(profile::heartbeat))
        .routes(routes!(media::home_feed))
        .routes(routes!(media::list_libraries))
        .routes(routes!(media::library_items))
        .routes(routes!(media::library_letters))
        .routes(routes!(media::library_random))
        .routes(routes!(media::library_recent))
        .routes(routes!(media::library_recommended))
        .routes(routes!(media::library_popular))
        .routes(routes!(media::media_item_detail))
        .routes(routes!(media::media_item_seasons))
        .routes(routes!(media::next_episode))
        .routes(routes!(collections::item_collection))
        .routes(routes!(people::item_people))
        .routes(routes!(details::item_details))
        .routes(routes!(details::chapter_image))
        .routes(routes!(search::search))
        .routes(routes!(series::season_cards))
        .routes(routes!(series::season_page))
        .routes(routes!(series::set_season_state))
        .routes(routes!(series::season_poster))
        .routes(routes!(series::episode_thumb))
        .routes(routes!(people::get_person))
        .routes(routes!(people::person_image))
        .routes(routes!(download::ticket))
        .routes(routes!(download::my_access))
        .routes(routes!(identify::search))
        .routes(routes!(identify::identify))
        .routes(routes!(collections::library_collections))
        .routes(routes!(collections::get_collection))
        .routes(routes!(collections::collection_poster))
        .routes(routes!(collections::collection_backdrop))
        .routes(routes!(trickplay::manifest))
        .routes(routes!(trickplay::sheet))
        .routes(routes!(media::poster_image))
        .routes(routes!(media::backdrop_image))
        .routes(routes!(media::logo_image))
        .routes(routes!(playback::start))
        .routes(routes!(playback::stop))
        .routes(routes!(telemetry::legacy_progress))
        .routes(routes!(telemetry::playback_progress))
        .routes(routes!(playback::media_state, playback::set_flags))
        // Faza 46: "Niedostępne" and "Zreuploadowano".
        .routes(routes!(crate::files::api::file_status))
        .routes(routes!(crate::files::api::file_flags))
        .routes(routes!(crate::library_health::versions))
        .routes(routes!(playback::my_list))
        .routes(routes!(playback::continue_watching))
        .routes(routes!(games::list))
        .routes(routes!(games::save))
        .routes(routes!(games::leaderboard))
        .routes(routes!(games::meta))
        .routes(routes!(games::me))
        .routes(routes!(games::save_settings))
        .routes(routes!(games::start_run))
        .routes(routes!(games::finish_run))
        .routes(routes!(games::board))
        .routes(routes!(games::history))
        .routes(routes!(games::reset_mine))
        .routes(routes!(games::export_mine))
        .routes(routes!(eye::pool_info))
        .routes(routes!(eye::start))
        .routes(routes!(eye::session))
        .routes(routes!(eye::zoom))
        .routes(routes!(eye::guess))
        .routes(routes!(eye::skip))
        .routes(routes!(eye::choices))
        .routes(routes!(eye::next))
        .routes(routes!(eye::end))
        .routes(routes!(eye::frame))
        .routes(routes!(eye::suggest))
        .routes(routes!(eye::seasons))
        .routes(routes!(syncplay::create_room))
        .routes(routes!(syncplay::get_room))
        .routes(routes!(livetv::status))
        .routes(routes!(livetv::channels))
        .routes(routes!(livetv::guide))
        .routes(routes!(livetv::logo))
        .routes(routes!(livetv::play))
        .routes(routes!(livetv::stop))
        .routes(routes!(tvwatch::channels))
        .routes(routes!(tvwatch::guide))
        .routes(routes!(tvwatch::logo))
        .routes(routes!(tvwatch::play))
        .routes(routes!(tvwatch::stop))
        // Faza 28: concerts, music, audiobooks, ebooks, tv_studio, audiobooks, e-books.
        .routes(routes!(concerts::list))
        .routes(routes!(concerts::detail))
        .routes(routes!(music::artists))
        .routes(routes!(music::albums))
        .routes(routes!(music::tracks))
        .routes(routes!(music::genres))
        .routes(routes!(music::album))
        .routes(routes!(music::cover))
        .routes(routes!(music::artist))
        .routes(routes!(music::stream))
        .routes(routes!(analytics::heartbeat))
        .routes(routes!(music::lyrics))
        .routes(routes!(music::like))
        .routes(routes!(music::liked))
        .routes(routes!(music::lookup))
        .routes(routes!(music::playlists, music::create_playlist))
        .routes(routes!(music::playlist, music::update_playlist, music::delete_playlist))
        .routes(routes!(music::add_to_playlist))
        .routes(routes!(video_playlists::list, video_playlists::create))
        .routes(routes!(video_playlists::get, video_playlists::update, video_playlists::delete))
        .routes(routes!(video_playlists::add))
        .routes(routes!(video_playlists::remove))
        .routes(routes!(audiobooks::books))
        .routes(routes!(audiobooks::book))
        .routes(routes!(audiobooks::cover))
        .routes(routes!(audiobooks::stream))
        .routes(routes!(audiobooks::progress))
        .routes(routes!(audiobooks::add_bookmark))
        .routes(routes!(audiobooks::update_bookmark, audiobooks::delete_bookmark))
        .routes(routes!(audiobooks::continue_listening))
        .routes(routes!(ebooks::books))
        .routes(routes!(ebooks::book))
        .routes(routes!(ebooks::cover))
        .routes(routes!(ebooks::download))
        .routes(routes!(ebooks::content))
        .routes(routes!(ebooks::convert))
        .routes(routes!(ebooks::pages))
        .routes(routes!(ebooks::page))
        .routes(routes!(ebooks::progress))
        .routes(routes!(ebooks::add_annotation))
        .routes(routes!(ebooks::update_annotation, ebooks::delete_annotation))
        .routes(routes!(ebooks::continue_reading))
        .routes(routes!(ebooks::tools))
}

fn admin() -> OpenApiRouter<SharedState> {
    OpenApiRouter::new()
        .routes(routes!(profile::admin_list, users::create))
        .routes(routes!(users::edit))
        .routes(routes!(clients::admin_user_devices))
        .routes(routes!(clients::admin_block_device))
        .routes(routes!(clients::admin_sign_out_device))
        .routes(routes!(clients::admin_sign_out_session))
        .routes(routes!(clients::admin_sign_out_user))
        .routes(routes!(clients::admin_logins))
        .routes(routes!(clients::get_settings, clients::put_settings))
        .routes(routes!(panel_ticket::create))
        .routes(routes!(users::reset))
        .routes(routes!(users::get_restrictions, users::set_restrictions))
        .routes(routes!(users::list_restrictions))
        .routes(routes!(admin::list_providers))
        .routes(routes!(admin::test_provider))
        .routes(routes!(external_metadata::list))
        .routes(routes!(external_metadata::get_settings, external_metadata::set_settings))
        .routes(routes!(admin::update_provider))
        .routes(routes!(admin::set_provider_key, admin::clear_provider_key))
        .routes(routes!(admin::list_libraries, admin::create_library))
        .routes(routes!(admin::update_library, admin::delete_library))
        .routes(routes!(admin::move_library))
        .routes(routes!(admin::list_library_items))
        .routes(routes!(
            admin::get_provider_order,
            admin::set_provider_order
        ))
        .routes(routes!(admin::list_fallback_items))
        .routes(routes!(
            admin::get_metadata_languages,
            admin::set_metadata_languages
        ))
        .routes(routes!(editor::get_item, editor::update_item))
        .routes(routes!(editor::set_artwork))
        .routes(routes!(editor::refresh_item))
        .routes(routes!(editor::get_season, editor::update_season))
        .routes(routes!(editor::set_season_poster))
        .routes(routes!(editor::season_posters))
        .routes(routes!(admin::migrate_fallback_item))
        .routes(routes!(scan_jobs::scan_library))
        .routes(routes!(scan_jobs::list))
        .routes(routes!(scan_jobs::get))
        .routes(routes!(games::admin_list))
        .routes(routes!(games::configure))
        .routes(routes!(games::admin_scores))
        .routes(routes!(games::admin_remove_score))
        .routes(routes!(games::admin_restore))
        .routes(routes!(games::admin_reset))
        .routes(routes!(games::admin_log))
        .routes(routes!(games::stats))
        .routes(routes!(games::stats_player))
        .routes(routes!(eye::coverage))
        // Faza 41: the cache of picture copies.
        .routes(routes!(images::admin_usage, images::admin_clear))
        // Faza 41: requests, picture cache, transcodes, database pool.
        .routes(routes!(metrics::metrics))
        // Faza 43: the main panel ("Panel główny").
        .routes(routes!(dashboard::sessions))
        .routes(routes!(dashboard::command))
        .routes(routes!(dashboard::server))
        .routes(routes!(dashboard::check_updates))
        .routes(routes!(dashboard::update_settings))
        .routes(routes!(dashboard::restart))
        .routes(routes!(dashboard::refresh_metadata))
        .routes(routes!(dashboard::resources))
        .routes(routes!(dashboard::storage))
        .routes(routes!(dashboard::errors))
        .routes(routes!(dashboard::errors_badge))
        .routes(routes!(dashboard::activity))
        .routes(routes!(dashboard::overview))
        .routes(routes!(dashboard::get_settings, dashboard::put_settings))
        .routes(routes!(dashboard::audit_log))
        // Faza 46: removing items, re-uploads, missing files.
        .routes(routes!(crate::files::api::plan))
        .routes(routes!(crate::files::api::remove_items))
        .routes(routes!(crate::files::api::reuploads))
        .routes(routes!(crate::files::api::extend))
        .routes(routes!(crate::files::api::cancel))
        .routes(routes!(crate::files::api::missing))
        .routes(routes!(crate::files::api::missing_action))
        .routes(routes!(crate::files::api::relink))
        .routes(routes!(crate::files::api::start_check, crate::files::api::check_progress, crate::files::api::cancel_check))
        .routes(routes!(crate::files::api::get_settings, crate::files::api::put_settings))
        .routes(routes!(crate::files::api::exclusions, crate::files::api::delete_exclusion))
        .routes(routes!(crate::files::api::badge))
        .routes(routes!(crate::library_health::list))
        .routes(routes!(crate::library_health::summary))
        .routes(routes!(crate::library_health::recheck))
        .routes(routes!(crate::library_health::ignore))
        .routes(routes!(crate::library_health::unignore))
        .routes(routes!(crate::library_health::merge_preview))
        .routes(routes!(crate::library_health::merge_one))
        .routes(routes!(crate::library_health::merge_all))
        .routes(routes!(crate::library_health::split))
        .routes(routes!(crate::library_health::merges))
        .routes(routes!(crate::library_health::get_settings, crate::library_health::put_settings))
        .routes(routes!(scan_jobs::cancel))
        .routes(routes!(admin::recalculate_dates))
        .routes(routes!(achievements::admin_list, achievements::admin_switch))
        .routes(routes!(achievements::admin_player))
        .routes(routes!(achievements::admin_reset_player))
        .routes(routes!(achievements::admin_backfill))
        .routes(routes!(eye::rescan))
        .routes(routes!(playback::stats))
        .routes(routes!(telemetry::recent_sessions))
        .routes(routes!(stats::dashboard))
        .routes(routes!(stats::sessions))
        // Faza 35: the statistics dashboard.
        .routes(routes!(analytics::options))
        .routes(routes!(analytics::overview_section))
        .routes(routes!(analytics::content_section))
        .routes(routes!(analytics::item))
        .routes(routes!(analytics::users_section))
        .routes(routes!(analytics::user_detail))
        .routes(routes!(analytics::devices_section))
        .routes(routes!(analytics::apps_section))
        .routes(routes!(analytics::tv_section))
        .routes(routes!(analytics::library_section))
        .routes(routes!(analytics::server_section))
        .routes(routes!(analytics::live))
        .routes(routes!(analytics::sessions))
        .routes(routes!(analytics::alerts))
        .routes(routes!(analytics::export))
        .routes(routes!(analytics::get_settings, analytics::put_settings))
        .routes(routes!(analytics::views, analytics::add_view))
        .routes(routes!(analytics::delete_view))
        .routes(routes!(api_keys::list, api_keys::create))
        .routes(routes!(api_keys::rename, api_keys::delete))
        .routes(routes!(api_keys::usage_days))
        // Faza 52: messages to Discord, Telegram, webhooks, ntfy, Gotify.
        .routes(routes!(notify::admin::list, notify::admin::create))
        .routes(routes!(notify::admin::change, notify::admin::delete))
        .routes(routes!(notify::admin::send_test))
        .routes(routes!(notify::admin::resume))
        .routes(routes!(notify::admin::preview))
        .routes(routes!(notify::admin::deliveries))
        .routes(routes!(notify::admin::retry_delivery))
        .routes(routes!(notify::admin::delete_delivery))
        .routes(routes!(notify::admin::settings, notify::admin::save_settings))
        .routes(routes!(notify::admin::numbers))
        // Faza 42: problem reports from the apps.
        .routes(routes!(bug_reports::list))
        .routes(routes!(bug_reports::count))
        .routes(routes!(bug_reports::get, bug_reports::update, bug_reports::delete))
        .routes(routes!(bug_reports::screenshot))
        .routes(routes!(hardware::diagnostics))
        // Faza 41: hardware acceleration found by the server.
        .routes(routes!(hardware::auto))
        .routes(routes!(hardware::auto_detect))
        .routes(routes!(hardware::auto_apply))
        .routes(routes!(hardware::status))
        .routes(routes!(hardware::set_pool))
        .routes(routes!(trickplay::status))
        .routes(routes!(trickplay::regenerate))
        .routes(routes!(playback::settings, playback::set_settings))
        .routes(routes!(playback::capabilities))
        .routes(routes!(playback::safety, playback::set_safety))
        .routes(routes!(logging::list))
        .routes(routes!(logging::day))
        .routes(routes!(logging::raw))
        .routes(routes!(livetv::admin_sources))
        .routes(routes!(livetv::admin_access, livetv::admin_set_access))
        .routes(routes!(livetv::admin_set_source))
        .routes(routes!(livetv::admin_refresh))
        .routes(routes!(livetv::admin_channels))
        .routes(routes!(livetv::admin_set_channel))
        .routes(routes!(tv::list_channels, tv::create_channel))
        .routes(routes!(tv::reorder))
        .routes(routes!(tv::update_channel, tv::delete_channel))
        .routes(routes!(tv::upload_logo, tv::delete_logo))
        .routes(routes!(tv::set_watermark))
        .routes(routes!(tv::set_bumpers))
        .routes(routes!(concerts::edit))
        .routes(routes!(audiobooks::edit))
        .routes(routes!(ebooks::edit))
        // Faza 33: covers, chapters and formats of audiobooks and e-books.
        .routes(routes!(book_edit::set_cover, book_edit::reset_cover))
        .routes(routes!(book_edit::cover_candidates))
        .routes(routes!(book_edit::cover_candidate))
        .routes(routes!(book_edit::pick_cover))
        .routes(routes!(book_edit::save_chapters, book_edit::restore_chapters))
        .routes(routes!(book_edit::set_default_file))
        .routes(routes!(book_edit::merge_books))
        .routes(routes!(book_edit::split_file))
        .routes(routes!(tv::set_timeshift))
        .routes(routes!(tv::set_access))
        .routes(routes!(tvport::export_channel))
        .routes(routes!(tvport::import_channel))
        .routes(routes!(tv::slot_progress))
        .routes(routes!(tv::reset_slot_progress))
        .routes(routes!(tv::list_filters, tv::save_filter))
        .routes(routes!(tv::delete_filter))
        .routes(routes!(tv::filter_preview))
        .routes(routes!(tv::all_files))
        .routes(routes!(tv::update_file))
        .routes(routes!(tv::list_slots, tv::replace_slots))
        .routes(routes!(tv::copy_schedule))
        .routes(routes!(tv::list_schedules, tv::create_schedule))
        .routes(routes!(tv::update_schedule, tv::delete_schedule))
        .routes(routes!(tv::reorder_schedules))
        .routes(routes!(tv::list_schedule_slots, tv::replace_schedule_slots))
        .routes(routes!(tv::duplicate_schedule))
        .routes(routes!(tv::week_plan))
        .routes(routes!(tv::day_preview))
        .routes(routes!(tv::rebuild))
        .routes(routes!(tv::preview))
        .routes(routes!(tv::search_sources))
        .routes(routes!(tv::list_folders, tv::add_folder))
        .routes(routes!(tv::set_folder_enabled, tv::delete_folder))
        .routes(routes!(tv::scan_folder))
        .routes(routes!(tv::folder_files))
        .routes(routes!(tv::folder_problems))
        .routes(routes!(tv::set_files_category))
        .routes(routes!(tv::create_default_presets))
        .routes(routes!(tv_studio::simulate))
        .routes(routes!(tv_studio::health))
        .routes(routes!(tv_studio::epg, tv_studio::set_epg))
        .routes(routes!(tv_studio::epg_preview))
        .routes(routes!(tv_studio::history, tv_studio::record))
        .routes(routes!(tv_studio::restore))
        .routes(routes!(tv_studio::skip))
        .routes(routes!(tv_studio::preview_preset))
        .routes(routes!(tv::list_presets, tv::save_preset))
        .routes(routes!(tv::delete_preset))
}

/// Puts extractor `E` in front of every route of `group` as a route layer:
/// a request that fails `E` never reaches any handler of the group.
fn guarded<E>(
    group: OpenApiRouter<SharedState>,
    state: &SharedState,
) -> (Router<SharedState>, OpenApiDoc)
where
    E: axum::extract::FromRequestParts<SharedState> + Send + 'static,
{
    let (router, api) = group.split_for_parts();
    let router = router.route_layer(middleware::from_extractor_with_state::<E, SharedState>(
        state.clone(),
    ));
    (router, api)
}

/// The application router (state not yet attached) and its OpenAPI
/// document. `state` is only needed by the guard layers.
pub fn build(state: &SharedState) -> (Router<SharedState>, OpenApiDoc) {
    let (public_router, mut api) = public().split_for_parts();
    let (session_router, session_api) = guarded::<SessionUser>(session(), state);
    let (user_router, user_api) = guarded::<AuthUser>(user(), state);
    let (admin_router, admin_api) = guarded::<AdminUser>(admin(), state);
    let (iptv_router, iptv_api) = guarded::<iptv::IptvClient>(iptv(), state);
    let (bots_router, bots_api) = guarded::<bot::BotGuard>(bots(), state);
    api.merge(iptv_api);
    api.merge(bots_api);
    api.merge(session_api);
    api.merge(user_api);
    api.merge(admin_api);
    let router = public_router.merge(session_router).merge(user_router).merge(iptv_router).merge(bots_router);

    // Serialized once; the spec does not change while the process runs.
    // Faza 49 (SEC-013): for accounts only, unless LISEK_PUBLIC_OPENAPI=1.
    // It lists every address of the administration.
    let open_to_all = std::env::var("LISEK_PUBLIC_OPENAPI").is_ok_and(|v| v.trim() == "1");
    let spec: Arc<str> = api.to_json().expect("OpenAPI document serializes").into();
    let router = router.merge(admin_router).route(
        "/api/openapi.json",
        get(move |user: Result<AuthUser, crate::auth::AuthError>| {
            let spec = spec.clone();
            async move {
                if let (false, Err(refused)) = (open_to_all, user) {
                    return refused.into_response();
                }
                (
                    [(header::CONTENT_TYPE, "application/json")],
                    spec.to_string(),
                )
                    .into_response()
            }
        }),
    );
    // Faza 52: requests per API key.
    let router = router.layer(middleware::from_fn(api_keys::meter));
    // Faza 49: the web app's session token goes into an HttpOnly cookie.
    let router = router.layer(middleware::from_fn(crate::web_session::keep_in_cookie));
    // Faza 49: a NUL character in the address (PostgreSQL cannot store it).
    let router = router.layer(middleware::from_fn(crate::json::no_nul_in_path));
    // Faza 41: smaller copies of pictures (`?w=`), year-long caching of
    // versioned picture addresses (`?v=`). Inside `not_modified`, which
    // then sees the copy's own `ETag`.
    let router = router.layer(middleware::from_fn(crate::images::variants));
    // Images under stable URLs: a 304 when the browser has the same bytes.
    let router = router.layer(middleware::from_fn(crate::http_cache::not_modified));
    // Faza 37: API level header and JSON for bodiless errors.
    let router = router.layer(middleware::from_fn(clients::api_meta));
    // Faza 42: `X-Request-Id`, the id in 5xx bodies and a log span per request.
    // Outside `api_meta` (sees its JSON errors), inside compression.
    let router = router.layer(middleware::from_fn(crate::request_id::assign));
    // Faza 41: gzip/brotli for JSON and other text, for clients that ask
    // (`compression.rs` lists what is never compressed); weak ETags then.
    let router = router
        .layer(crate::compression::layer())
        .layer(middleware::from_fn(crate::compression::weak_etag))
        .layer(middleware::from_fn(crate::metrics::count));
    (router, api)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AppState, ServerMode};
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::{Method, Request, StatusCode};
    use tower::ServiceExt;

    fn state() -> SharedState {
        let key = lisek_auth::secrets::SecretBox::generate_encoded_key();
        Arc::new(AppState::new(
            ServerMode::SetupRequired,
            lisek_auth::secrets::SecretBox::from_encoded_key(&key).unwrap(),
        ))
    }

    fn operations(api: &OpenApiDoc) -> Vec<(Method, String)> {
        let mut out = Vec::new();
        for (path, item) in &api.paths.paths {
            let concrete = path
                .split('/')
                .map(|s| {
                    if s.starts_with('{') {
                        "00000000-0000-0000-0000-000000000000"
                    } else {
                        s
                    }
                })
                .collect::<Vec<_>>()
                .join("/");
            for (method, op) in [
                (Method::GET, &item.get),
                (Method::POST, &item.post),
                (Method::PUT, &item.put),
                (Method::DELETE, &item.delete),
            ] {
                if op.is_some() {
                    out.push((method, concrete.clone()));
                }
            }
        }
        out
    }

    async fn send(app: &Router, method: Method, uri: &str, token: Option<&str>) -> StatusCode {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("LisekMovie Token={token}"));
        }
        let mut request = request.body(Body::empty()).unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 9))));
        app.clone().oneshot(request).await.unwrap().status()
    }

    #[test]
    fn admin_paths_live_only_in_the_guarded_group() {
        let (_, admin_api) = admin().split_for_parts();
        assert!(
            admin_api
                .paths
                .paths
                .keys()
                .all(|p| p.starts_with("/api/admin/"))
        );
        let (_, open_api) = public().merge(session()).merge(user()).split_for_parts();
        let leaked: Vec<_> = open_api
            .paths
            .paths
            .keys()
            .filter(|p| p.starts_with("/api/admin"))
            .collect();
        assert!(
            leaked.is_empty(),
            "admin paths outside the admin router: {leaked:?}"
        );
    }

    /// Faza 49 (SEC-010): an account that must change its password gets
    /// exactly these three.
    #[test]
    fn a_temporary_password_opens_three_addresses() {
        let (_, api) = session().split_for_parts();
        let mut ops = operations(&api).into_iter().map(|(m, p)| format!("{m} {p}")).collect::<Vec<_>>();
        ops.sort();
        assert_eq!(ops, ["GET /api/auth/me", "POST /api/auth/logout", "POST /api/auth/password"]);
    }

    /// Faza 49 (BUG-004): utoipa keeps one schema per name; two types with
    /// the same name silently describe one of them wrongly.
    #[test]
    fn schema_names_are_unique() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let mut files = Vec::new();
        let mut dirs: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.path().join("src")).filter(|p| p.is_dir()).collect();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() { dirs.push(path) } else if path.extension().is_some_and(|e| e == "rs") { files.push(path) }
            }
        }
        assert!(files.len() > 100, "found {}", files.len());
        let mut names: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            // From each `derive(... ToSchema ...)` to the item it is on.
            for part in text.split("#[derive(").skip(1) {
                let Some((derives, rest)) = part.split_once(")]") else { continue };
                if !derives.contains("ToSchema") { continue }
                let Some(at) = ["struct ", "enum "].iter().filter_map(|k| rest.find(k).map(|i| i + k.len())).min() else { continue };
                let (attributes, item) = rest.split_at(at);
                let name = match attributes.split_once("schema(as = ") {
                    Some((_, renamed)) => renamed.split([')', ',']).next().unwrap(),
                    None => item.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap(),
                };
                names.entry(name.trim().to_string()).or_default().push(file.strip_prefix(&root).unwrap().display().to_string());
            }
        }
        assert!(names.len() > 300, "found {}", names.len());
        let twice: Vec<_> = names.into_iter().filter(|(_, at)| at.len() > 1).collect();
        assert!(twice.is_empty(), "give one of them #[schema(as = OtherName)]: {twice:#?}");
    }

    /// A handler with no auth parameter at all, to prove the layer alone
    /// protects the group.
    #[utoipa::path(get, path = "/api/admin/__probe", responses((status = 200)))]
    async fn unguarded_probe() -> &'static str {
        "reached"
    }

    #[tokio::test]
    async fn the_admin_layer_protects_handlers_that_take_no_extractor() {
        let state = state();
        let (router, _) = guarded::<AdminUser>(
            OpenApiRouter::new().routes(routes!(unguarded_probe)),
            &state,
        );
        let app = router.with_state(state);
        assert_eq!(
            send(&app, Method::GET, "/api/admin/__probe", None).await,
            StatusCode::UNAUTHORIZED
        );
        // With a token the guard still runs first (no database: 503).
        assert_eq!(
            send(&app, Method::GET, "/api/admin/__probe", Some("t")).await,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[test]
    fn previously_undocumented_endpoints_are_in_the_spec() {
        let state = state();
        let (_, api) = build(&state);
        let paths = &api.paths.paths;
        assert!(paths["/api/admin/libraries"].post.is_some());
        assert!(
            paths["/api/admin/libraries/{library_id}/provider-order/{item_type}"]
                .put
                .is_some()
        );
        assert!(paths["/api/admin/media/{item_id}"].put.is_some());
        assert!(
            paths["/api/admin/providers/{provider_key}/key"]
                .delete
                .is_some()
        );
        assert!(paths["/api/health"].get.is_some());
        let schemes = api.components.as_ref().unwrap().security_schemes.keys();
        assert!(schemes.into_iter().any(|k| k == "lisek_auth"));
    }

    #[tokio::test]
    async fn every_admin_operation_rejects_requests_without_a_session() {
        let state = state();
        let (router, api) = build(&state);
        let app = router.with_state(state);
        let admin_ops: Vec<_> = operations(&api)
            .into_iter()
            .filter(|(_, path)| path.starts_with("/api/admin/"))
            .collect();
        assert!(admin_ops.len() >= 30, "found {}", admin_ops.len());
        for (method, path) in admin_ops {
            let status = send(&app, method.clone(), &path, None).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        }
    }

    #[tokio::test]
    async fn every_documented_operation_is_routed() {
        let state = state();
        let (router, api) = build(&state);
        let app = router.with_state(state);
        for (method, path) in operations(&api) {
            let status = send(&app, method.clone(), &path, Some("t")).await;
            assert_ne!(status, StatusCode::METHOD_NOT_ALLOWED, "{method} {path}");
            assert_ne!(status, StatusCode::NOT_FOUND, "{method} {path}");
        }
        assert_eq!(
            send(&app, Method::GET, "/api/openapi.json", None).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(&app, Method::GET, "/api/health", None).await,
            StatusCode::OK
        );
    }
}
