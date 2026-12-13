//! Live television (own channels and IPTV), from `tv_watch_minutes`: one
//! row per viewer and minute, with the programme on air and whether it
//! was an ad block / ident.

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::{Filter, Granularity, bind_filter, sql};
use crate::{DbError, PgPool};

fn where_minutes() -> &'static str {
    "w.minute >= $1::timestamptz AND w.minute < $2::timestamptz AND $11::text IS NOT NULL \
     AND (cardinality($3::uuid[]) = 0 OR w.user_id = ANY($3)) \
     AND ((cardinality($4::uuid[]) = 0 AND NOT $5::bool) OR ($5::bool AND w.kind = 'tv') \
          OR (w.kind = 'iptv' AND (SELECT c.library_id FROM live_channels c WHERE c.id = w.channel_id) = ANY($4))) \
     AND (cardinality($6::text[]) = 0 OR w.kind = ANY($6)) \
     AND cardinality($7::text[]) >= 0 AND cardinality($8::text[]) >= 0 \
     AND cardinality($9::text[]) >= 0 AND cardinality($10::text[]) >= 0 \
     AND (cardinality($12::text[]) = 0 OR (SELECT a.app FROM activity_sessions a WHERE a.id = w.session_id) = ANY($12))"
}

const CHANNEL_NAME: &str = "COALESCE((SELECT c.name FROM tv_channels c WHERE c.id = w.channel_id), \
     (SELECT c.name FROM live_channels c WHERE c.id = w.channel_id))";

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct TvSummary {
    pub minutes: i64,
    pub viewers: i64,
    /// Most viewers watching at the same minute.
    pub peak_viewers: i64,
    pub peak_at: Option<DateTime<Utc>>,
    /// Minutes on own channels and on IPTV.
    pub own_minutes: i64,
    pub iptv_minutes: i64,
    pub channels: Vec<ChannelRow>,
    pub programmes: Vec<ProgrammeRow>,
    pub breaks: Vec<BreakRow>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ChannelRow {
    pub channel_id: Uuid,
    pub kind: String,
    pub name: Option<String>,
    pub minutes: i64,
    pub viewers: i64,
    pub peak_viewers: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct ProgrammeRow {
    pub programme: String,
    pub channel_id: Uuid,
    pub channel: Option<String>,
    pub minutes: i64,
    pub viewers: i64,
}

/// Ad blocks / idents of a channel: viewers the minute before a block
/// and the minute after it ended (summed over the blocks).
#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct BreakRow {
    pub channel_id: Uuid,
    pub name: Option<String>,
    pub blocks: i64,
    pub viewers_before: i64,
    pub viewers_after: i64,
}

pub async fn summary(pool: &PgPool, f: &Filter, limit: i64) -> Result<TvSummary, DbError> {
    let w = where_minutes();
    let (minutes, viewers, own, iptv): (i64, i64, i64, i64) = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT count(*), count(DISTINCT w.user_id), count(*) FILTER (WHERE w.kind = 'tv'), count(*) FILTER (WHERE w.kind = 'iptv') \
             FROM tv_watch_minutes w WHERE {w}"
        ))),
        f
    )
    .fetch_one(pool)
    .await?;
    let peak: Option<(i64, DateTime<Utc>)> = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT count(DISTINCT w.user_id), w.minute FROM tv_watch_minutes w WHERE {w} GROUP BY w.minute ORDER BY 1 DESC, 2 DESC LIMIT 1"
        ))),
        f
    )
    .fetch_optional(pool)
    .await?;
    let channels: Vec<ChannelRow> = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT x.channel_id, x.kind, {name} AS name, x.minutes, x.viewers, x.peak_viewers FROM ( \
                 SELECT w.channel_id, min(w.kind) AS kind, count(*) AS minutes, count(DISTINCT w.user_id) AS viewers, \
                        (SELECT max(n) FROM (SELECT count(*) AS n FROM tv_watch_minutes v WHERE v.channel_id = w.channel_id \
                            AND v.minute >= $1 AND v.minute < $2 GROUP BY v.minute) m) AS peak_viewers \
                 FROM tv_watch_minutes w WHERE {w} GROUP BY w.channel_id) x \
             ORDER BY x.minutes DESC LIMIT $13",
            name = CHANNEL_NAME.replace("w.channel_id", "x.channel_id")
        ))),
        f
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let programmes: Vec<ProgrammeRow> = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT w.programme, w.channel_id, {CHANNEL_NAME} AS channel, count(*) AS minutes, count(DISTINCT w.user_id) AS viewers \
             FROM tv_watch_minutes w WHERE {w} AND NOT w.is_break AND w.programme IS NOT NULL \
             GROUP BY w.programme, w.channel_id ORDER BY 4 DESC LIMIT $13"
        ))),
        f
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let breaks: Vec<BreakRow> = bind_filter!(
        sqlx::query_as(sql(format!(
            "WITH per AS (SELECT w.channel_id, w.minute, count(*) AS viewers, bool_or(w.is_break) AS brk \
                          FROM tv_watch_minutes w WHERE {w} AND w.kind = 'tv' GROUP BY 1, 2), \
                  marked AS (SELECT p.*, lag(p.brk) OVER win AS prev_brk, lag(p.viewers) OVER win AS prev_viewers, \
                                    lag(p.minute) OVER win AS prev_minute FROM per p WINDOW win AS (PARTITION BY p.channel_id ORDER BY p.minute)), \
                  edges AS (SELECT m.channel_id, \
                                   CASE WHEN m.brk AND NOT COALESCE(m.prev_brk, false) THEN \
                                        CASE WHEN m.prev_minute = m.minute - interval '1 minute' THEN m.prev_viewers ELSE 0 END END AS before, \
                                   CASE WHEN NOT m.brk AND COALESCE(m.prev_brk, false) AND m.prev_minute = m.minute - interval '1 minute' \
                                        THEN m.viewers END AS after, \
                                   (m.brk AND NOT COALESCE(m.prev_brk, false)) AS starts \
                            FROM marked m) \
             SELECT e.channel_id, (SELECT c.name FROM tv_channels c WHERE c.id = e.channel_id) AS name, \
                    count(*) FILTER (WHERE e.starts) AS blocks, COALESCE(sum(e.before), 0)::int8 AS viewers_before, \
                    COALESCE(sum(e.after), 0)::int8 AS viewers_after \
             FROM edges e GROUP BY e.channel_id HAVING count(*) FILTER (WHERE e.starts) > 0 ORDER BY 3 DESC"
        ))),
        f
    )
    .fetch_all(pool)
    .await?;
    Ok(TvSummary {
        minutes,
        viewers,
        peak_viewers: peak.as_ref().map_or(0, |p| p.0),
        peak_at: peak.map(|p| p.1),
        own_minutes: own,
        iptv_minutes: iptv,
        channels,
        programmes,
        breaks,
    })
}

/// Viewers over time for the busiest channels: `key` is the channel
/// name, `seconds` the minutes watched × 60, `sessions` the most
/// viewers at once in the bucket, `users` the different viewers.
pub async fn viewers_over_time(pool: &PgPool, f: &Filter, g: Granularity, channels: i64) -> Result<Vec<super::overview::Point>, DbError> {
    let w = where_minutes();
    let q = sql(format!(
        "WITH top AS (SELECT w.channel_id FROM tv_watch_minutes w WHERE {w} GROUP BY 1 ORDER BY count(*) DESC LIMIT $13), \
              raw AS (SELECT w.channel_id, w.minute, w.user_id FROM tv_watch_minutes w WHERE {w} AND w.channel_id IN (SELECT channel_id FROM top)), \
              per AS (SELECT r.channel_id, r.minute, count(*) AS n FROM raw r GROUP BY 1, 2), \
              agg AS (SELECT date_trunc('{g}', p.minute AT TIME ZONE $11::text) AS bucket, p.channel_id, sum(p.n) AS mins, max(p.n) AS peak \
                      FROM per p GROUP BY 1, 2), \
              uniq AS (SELECT date_trunc('{g}', r.minute AT TIME ZONE $11::text) AS bucket, r.channel_id, count(DISTINCT r.user_id) AS users \
                       FROM raw r GROUP BY 1, 2) \
         SELECT a.bucket, COALESCE({name}, '?') AS key, (a.mins * 60)::float8 AS seconds, a.peak::int8 AS sessions, u.users::int8 AS users \
         FROM agg a JOIN uniq u ON u.bucket = a.bucket AND u.channel_id = a.channel_id ORDER BY 1, 2",
        g = g.as_str(),
        name = CHANNEL_NAME.replace("w.channel_id", "a.channel_id")
    ));
    Ok(bind_filter!(sqlx::query_as::<_, super::overview::Point>(q), f).bind(channels).fetch_all(pool).await?)
}
