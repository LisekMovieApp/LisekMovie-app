//! Devices and playback: platforms, browsers, clients, direct play vs
//! remux vs transcoding (and why), source resolutions, codecs, bitrate.

use serde::Serialize;

use super::overview::Point;
use super::{Filter, Granularity, Breakdown, bind_filter, rollup_from, sql, where_raw};
use crate::{DbError, PgPool};

/// A breakdown from the hourly aggregate by one of its columns.
pub async fn breakdown(pool: &PgPool, f: &Filter, column: &str) -> Result<Vec<Breakdown>, DbError> {
    let column = match column {
        "platform" => "h.platform",
        "device_type" => "h.device_type",
        "browser" => "h.browser",
        "play_method" => "h.play_method",
        "kind" => "h.kind",
        _ => return Ok(Vec::new()),
    };
    let q = sql(format!(
        "SELECT {column} AS key, sum(h.seconds)::float8 AS seconds, sum(h.sessions)::int8 AS sessions, \
                count(DISTINCT h.user_id) AS users FROM {} WHERE true GROUP BY 1 ORDER BY 2 DESC",
        rollup_from(f, false)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Breakdown>(q), f).fetch_all(pool).await?)
}

/// A breakdown over the video sessions (details the aggregate does not
/// keep). `expr` is one of a fixed set.
pub async fn video_breakdown(pool: &PgPool, f: &Filter, what: &str) -> Result<Vec<Breakdown>, DbError> {
    let (expr, from) = match what {
        "client" => ("COALESCE(NULLIF(s.client, 'unknown'), 'unknown')", "stat_sessions s"),
        "reason" => (
            "r.reason",
            "stat_sessions s CROSS JOIN LATERAL unnest(COALESCE(NULLIF(s.transcode_reasons, '{}'), ARRAY['unknown'])) AS r(reason)",
        ),
        "resolution" => (
            "CASE WHEN s.source_height IS NULL THEN 'unknown' WHEN s.source_height >= 2000 THEN '4k' \
                  WHEN s.source_height >= 1000 THEN '1080p' WHEN s.source_height >= 700 THEN '720p' \
                  WHEN s.source_height >= 560 THEN '576p' ELSE 'sd' END",
            "stat_sessions s",
        ),
        "video_codec" => ("COALESCE(s.video_codec, 'unknown')", "stat_sessions s"),
        "audio_codec" => ("COALESCE(s.audio_codec, 'unknown')", "stat_sessions s"),
        _ => return Ok(Vec::new()),
    };
    let only_transcode = if what == "reason" { "AND s.play_method <> 'direct_play'" } else { "" };
    let q = sql(format!(
        "SELECT {expr} AS key, sum(s.active_seconds)::float8 AS seconds, count(*) AS sessions, count(DISTINCT s.user_id) AS users \
         FROM {from} WHERE {} AND s.kind IN ('movie', 'episode', 'concert') {only_transcode} GROUP BY 1 ORDER BY 3 DESC LIMIT 30",
        where_raw()
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Breakdown>(q), f).fetch_all(pool).await?)
}

/// Average source bitrate (kb/s) and stalls of the video sessions.
#[derive(Debug, Clone, Default, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct VideoQuality {
    pub avg_bitrate_kbps: Option<f64>,
    pub sessions: i64,
    pub transcoded: i64,
    pub stalls: i64,
}

pub async fn quality(pool: &PgPool, f: &Filter) -> Result<VideoQuality, DbError> {
    let q = sql(format!(
        "SELECT avg(s.source_bitrate_kbps)::float8 AS avg_bitrate_kbps, count(*) AS sessions, \
                count(*) FILTER (WHERE s.play_method = 'transcode') AS transcoded, \
                COALESCE(sum(p.stall_count), 0)::int8 AS stalls \
         FROM stat_sessions s LEFT JOIN playback_sessions p ON p.id = s.id WHERE {} AND s.kind IN ('movie', 'episode', 'concert')",
        where_raw()
    ));
    Ok(bind_filter!(sqlx::query_as::<_, VideoQuality>(q), f).fetch_one(pool).await?)
}

/// Sessions per play method over time (`key`: the method).
pub async fn methods_over_time(pool: &PgPool, f: &Filter, g: Granularity) -> Result<Vec<Point>, DbError> {
    let q = sql(format!(
        "SELECT date_trunc('{}', h.bucket AT TIME ZONE $11::text) AS bucket, h.play_method AS key, sum(h.seconds)::float8 AS seconds, \
                sum(h.sessions)::int8 AS sessions, count(DISTINCT h.user_id) AS users \
         FROM {} WHERE true AND h.kind IN ('movie', 'episode', 'concert') GROUP BY 1, 2 ORDER BY 1, 2",
        g.as_str(),
        rollup_from(f, g == Granularity::Hour)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, Point>(q), f).fetch_all(pool).await?)
}
