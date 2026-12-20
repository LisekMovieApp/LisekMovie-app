//! Faza 41: a light look inside a running server, for administrators only
//! (`GET /api/admin/metrics`): requests and their times since start, the
//! picture copies' cache, transcoding sessions (hardware and CPU), the
//! database pool. JSON by default, the Prometheus text format with
//! `?format=prometheus`. Counted in memory, no outside service.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use axum::extract::{Query, Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::auth::AdminUser;
use crate::state::SharedState;

struct Counters {
    requests: AtomicU64,
    errors: AtomicU64,
    /// Sum of request times, microseconds.
    micros: AtomicU64,
    /// Requests slower than a second.
    slow: AtomicU64,
}

static COUNTERS: Counters = Counters {
    requests: AtomicU64::new(0),
    errors: AtomicU64::new(0),
    micros: AtomicU64::new(0),
    slow: AtomicU64::new(0),
};

static STARTED: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

/// Faza 43: how long the server runs (the admin panel).
pub fn uptime() -> std::time::Duration {
    STARTED.elapsed()
}

/// Middleware: counts every request and its time to the response head.
pub async fn count(request: Request, next: Next) -> Response {
    let _ = *STARTED;
    let started = Instant::now();
    let response = next.run(request).await;
    let micros = started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
    COUNTERS.requests.fetch_add(1, Ordering::Relaxed);
    COUNTERS.micros.fetch_add(micros, Ordering::Relaxed);
    if micros > 1_000_000 {
        COUNTERS.slow.fetch_add(1, Ordering::Relaxed);
    }
    if response.status().is_server_error() {
        COUNTERS.errors.fetch_add(1, Ordering::Relaxed);
    }
    response
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Metrics {
    pub uptime_seconds: u64,
    pub requests: u64,
    pub server_errors: u64,
    pub slow_requests: u64,
    pub average_ms: f64,
    pub image_cache: ImageMetrics,
    pub transcodes: TranscodeMetrics,
    pub database: DatabaseMetrics,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ImageMetrics {
    pub hits: u64,
    pub misses: u64,
    pub generated: u64,
    pub originals: u64,
    pub failed: u64,
    pub not_modified: u64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct TranscodeMetrics {
    pub active: u64,
    pub hardware: u64,
    pub cpu: u64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DatabaseMetrics {
    pub max_connections: u32,
    pub open: u32,
    pub idle: u32,
    pub in_use: u32,
    pub acquire_timeout_seconds: u64,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct MetricsQuery {
    /// `prometheus` for the text exposition format.
    pub format: Option<String>,
}

pub fn snapshot(state: &SharedState) -> Metrics {
    use crate::images::STATS;
    let requests = COUNTERS.requests.load(Ordering::Relaxed);
    let (active, hardware) = lisek_playback::session::session_counts();
    let limits = lisek_db::pool_limits();
    let (open, idle) = state.pool().map_or((0, 0), |p| (p.size(), p.num_idle() as u32));
    Metrics {
        uptime_seconds: STARTED.elapsed().as_secs(),
        requests,
        server_errors: COUNTERS.errors.load(Ordering::Relaxed),
        slow_requests: COUNTERS.slow.load(Ordering::Relaxed),
        average_ms: if requests == 0 { 0.0 } else { (COUNTERS.micros.load(Ordering::Relaxed) as f64 / requests as f64 / 10.0).round() / 100.0 },
        image_cache: ImageMetrics {
            hits: STATS.hits.load(Ordering::Relaxed),
            misses: STATS.misses.load(Ordering::Relaxed),
            generated: STATS.generated.load(Ordering::Relaxed),
            originals: STATS.originals.load(Ordering::Relaxed),
            failed: STATS.failed.load(Ordering::Relaxed),
            not_modified: STATS.not_modified.load(Ordering::Relaxed),
        },
        transcodes: TranscodeMetrics { active: active as u64, hardware: hardware as u64, cpu: (active - hardware) as u64 },
        database: DatabaseMetrics {
            max_connections: limits.max_connections,
            open,
            idle,
            in_use: open.saturating_sub(idle),
            acquire_timeout_seconds: limits.acquire_timeout.as_secs(),
        },
    }
}

/// The Prometheus text exposition format.
pub fn prometheus(m: &Metrics) -> String {
    let mut out = String::new();
    let mut line = |name: &str, help: &str, kind: &str, value: String| {
        out.push_str(&format!("# HELP lisek_{name} {help}\n# TYPE lisek_{name} {kind}\nlisek_{name} {value}\n"));
    };
    line("uptime_seconds", "Seconds since the server started.", "gauge", m.uptime_seconds.to_string());
    line("http_requests_total", "HTTP requests answered.", "counter", m.requests.to_string());
    line("http_server_errors_total", "Responses with a 5xx status.", "counter", m.server_errors.to_string());
    line("http_slow_requests_total", "Requests slower than one second.", "counter", m.slow_requests.to_string());
    line("http_request_average_ms", "Average time to the response head.", "gauge", m.average_ms.to_string());
    line("image_cache_hits_total", "Picture copies served from the cache.", "counter", m.image_cache.hits.to_string());
    line("image_cache_misses_total", "Picture copies not in the cache yet.", "counter", m.image_cache.misses.to_string());
    line("image_copies_made_total", "Picture copies made.", "counter", m.image_cache.generated.to_string());
    line("image_not_modified_total", "Picture copies answered with 304.", "counter", m.image_cache.not_modified.to_string());
    line("transcodes_active", "Transcoding sessions now.", "gauge", m.transcodes.active.to_string());
    line("transcodes_hardware", "Transcoding sessions on a hardware device.", "gauge", m.transcodes.hardware.to_string());
    line("db_connections_max", "Database pool size limit.", "gauge", m.database.max_connections.to_string());
    line("db_connections_open", "Open database connections.", "gauge", m.database.open.to_string());
    line("db_connections_in_use", "Database connections in use.", "gauge", m.database.in_use.to_string());
    out
}

#[utoipa::path(get, path = "/api/admin/metrics", tag = "admin", params(MetricsQuery), responses((status = 200, body = Metrics), (status = 401), (status = 403)), security(("lisek_auth" = [])))]
pub async fn metrics(_admin: AdminUser, State(state): State<SharedState>, Query(q): Query<MetricsQuery>) -> Response {
    let m = snapshot(&state);
    if q.format.as_deref() == Some("prometheus") {
        return ([(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")], prometheus(&m)).into_response();
    }
    axum::Json(m).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prometheus_lines_are_named_and_typed() {
        let m = Metrics {
            uptime_seconds: 5,
            requests: 10,
            server_errors: 0,
            slow_requests: 1,
            average_ms: 2.5,
            image_cache: ImageMetrics { hits: 3, misses: 1, generated: 1, originals: 0, failed: 0, not_modified: 2 },
            transcodes: TranscodeMetrics { active: 2, hardware: 1, cpu: 1 },
            database: DatabaseMetrics { max_connections: 16, open: 3, idle: 2, in_use: 1, acquire_timeout_seconds: 10 },
        };
        let text = prometheus(&m);
        assert!(text.contains("# TYPE lisek_http_requests_total counter\nlisek_http_requests_total 10\n"));
        assert!(text.contains("lisek_transcodes_hardware 1\n") && text.contains("lisek_db_connections_in_use 1\n"));
        assert!(text.lines().filter(|l| !l.starts_with('#')).all(|l| l.starts_with("lisek_")));
    }
}
