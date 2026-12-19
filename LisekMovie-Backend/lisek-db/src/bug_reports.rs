//! Faza 42: problem reports from the apps (`bug_reports`). Any signed-in
//! account adds one; only administrators list, read, mark and delete them.
//! The picture of a report is a file (`<config>/reports/<id>.<ext>`); this
//! module only knows its type.
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::{DbError, PgPool};

/// Report states, in the order an administrator moves them.
pub const STATUSES: &[&str] = &["new", "seen", "resolved"];
/// Report categories the apps offer; anything else is stored as `other`.
pub const CATEGORIES: &[&str] = &["playback", "ui", "account", "downloads", "other"];

/// A report as it is stored (from `POST /api/reports`).
#[derive(Debug, Clone, Default)]
pub struct NewReport {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub category: String,
    pub description: String,
    pub app: Option<String>,
    pub app_version: Option<String>,
    pub platform: Option<String>,
    pub os_version: Option<String>,
    pub device: Option<String>,
    pub language: Option<String>,
    pub screen: Option<String>,
    pub media_id: Option<Uuid>,
    pub server_version: String,
    pub log: Option<String>,
    pub screenshot_type: Option<String>,
}

/// One row of the administrator's list (no log, the description cut).
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ReportSummary {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    /// `new`, `seen` or `resolved`.
    pub status: String,
    pub category: String,
    /// Null when the account was deleted.
    pub username: Option<String>,
    pub app: Option<String>,
    pub app_version: Option<String>,
    pub platform: Option<String>,
    /// The first 200 characters.
    pub description: String,
    pub has_screenshot: bool,
}

/// A whole report.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct Report {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    pub status: String,
    pub category: String,
    pub user_id: Option<Uuid>,
    pub username: Option<String>,
    pub description: String,
    pub app: Option<String>,
    pub app_version: Option<String>,
    pub platform: Option<String>,
    pub os_version: Option<String>,
    pub device: Option<String>,
    pub language: Option<String>,
    pub screen: Option<String>,
    pub media_id: Option<Uuid>,
    /// The title of `media_id`, when the item still exists.
    pub media_title: Option<String>,
    pub server_version: String,
    pub log: Option<String>,
    /// `image/png`, `image/jpeg`, `image/webp`; null without a picture.
    pub screenshot_type: Option<String>,
    pub has_screenshot: bool,
    pub admin_note: Option<String>,
}

pub async fn insert(pool: &PgPool, report: &NewReport) -> Result<DateTime<Utc>, DbError> {
    let (created_at,): (DateTime<Utc>,) = sqlx::query_as(
        "INSERT INTO bug_reports (id, user_id, category, description, app, app_version, platform, \
         os_version, device, language, screen, media_id, server_version, log, screenshot_type) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) RETURNING created_at",
    )
    .bind(report.id)
    .bind(report.user_id)
    .bind(&report.category)
    .bind(&report.description)
    .bind(&report.app)
    .bind(&report.app_version)
    .bind(&report.platform)
    .bind(&report.os_version)
    .bind(&report.device)
    .bind(&report.language)
    .bind(&report.screen)
    .bind(report.media_id)
    .bind(&report.server_version)
    .bind(&report.log)
    .bind(&report.screenshot_type)
    .fetch_one(pool)
    .await?;
    Ok(created_at)
}

/// How many reports an account sent since `since`, and the oldest of them
/// (when the window frees up again).
pub async fn recent_by_user(
    pool: &PgPool,
    user_id: Uuid,
    since: DateTime<Utc>,
) -> Result<(i64, Option<DateTime<Utc>>), DbError> {
    Ok(sqlx::query_as(
        "SELECT count(*), min(created_at) FROM bug_reports WHERE user_id = $1 AND created_at > $2",
    )
    .bind(user_id)
    .bind(since)
    .fetch_one(pool)
    .await?)
}

/// Newest first; `status` filters, `before` pages (`created_at` of the last
/// row seen).
pub async fn list(
    pool: &PgPool,
    status: Option<&str>,
    before: Option<DateTime<Utc>>,
    limit: i64,
) -> Result<Vec<ReportSummary>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.created_at, r.status, r.category, u.username, r.app, r.app_version, r.platform, \
         left(r.description, 200) AS description, (r.screenshot_type IS NOT NULL) AS has_screenshot \
         FROM bug_reports r LEFT JOIN users u ON u.id = r.user_id \
         WHERE ($1::text IS NULL OR r.status = $1) AND ($2::timestamptz IS NULL OR r.created_at < $2) \
         ORDER BY r.created_at DESC, r.id LIMIT $3",
    )
    .bind(status)
    .bind(before)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// Reports per status (`new` drives the counter in the admin menu).
pub async fn count(pool: &PgPool, status: Option<&str>) -> Result<i64, DbError> {
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM bug_reports WHERE ($1::text IS NULL OR status = $1)")
        .bind(status)
        .fetch_one(pool)
        .await?;
    Ok(n)
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<Report>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.created_at, r.status, r.category, r.user_id, u.username, r.description, r.app, \
         r.app_version, r.platform, r.os_version, r.device, r.language, r.screen, r.media_id, \
         m.title AS media_title, r.server_version, r.log, r.screenshot_type, \
         (r.screenshot_type IS NOT NULL) AS has_screenshot, r.admin_note \
         FROM bug_reports r LEFT JOIN users u ON u.id = r.user_id \
         LEFT JOIN media_items m ON m.id = r.media_id WHERE r.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// The picture's type, `Ok(None)` without a report, `Ok(Some(None))`
/// without a picture.
pub async fn screenshot_type(pool: &PgPool, id: Uuid) -> Result<Option<Option<String>>, DbError> {
    let row: Option<(Option<String>,)> = sqlx::query_as("SELECT screenshot_type FROM bug_reports WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|(t,)| t))
}

/// Changes the status and/or the note (`Some("")` clears the note).
/// `false`: no such report.
pub async fn update(pool: &PgPool, id: Uuid, status: Option<&str>, admin_note: Option<&str>) -> Result<bool, DbError> {
    Ok(sqlx::query(
        "UPDATE bug_reports SET status = COALESCE($2, status), \
         admin_note = CASE WHEN $3::text IS NULL THEN admin_note WHEN $3 = '' THEN NULL ELSE $3 END \
         WHERE id = $1",
    )
    .bind(id)
    .bind(status)
    .bind(admin_note)
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}

/// Deletes a report. Returns its picture's type (`Some(None)`: no picture),
/// `None`: no such report.
pub async fn delete(pool: &PgPool, id: Uuid) -> Result<Option<Option<String>>, DbError> {
    let row: Option<(Option<String>,)> = sqlx::query_as("DELETE FROM bug_reports WHERE id = $1 RETURNING screenshot_type")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|(t,)| t))
}

/// Retention: resolved reports after `resolved_days`, every report after
/// `max_days`. Returns the deleted reports' ids and picture types, so the
/// caller removes the files.
pub async fn prune(pool: &PgPool, resolved_days: i32, max_days: i32) -> Result<Vec<(Uuid, Option<String>)>, DbError> {
    Ok(sqlx::query_as(
        "DELETE FROM bug_reports WHERE (status = 'resolved' AND created_at < now() - make_interval(days => $1)) \
         OR created_at < now() - make_interval(days => $2) RETURNING id, screenshot_type",
    )
    .bind(resolved_days)
    .bind(max_days)
    .fetch_all(pool)
    .await?)
}
