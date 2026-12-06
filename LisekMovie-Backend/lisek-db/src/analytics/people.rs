//! Users: the activity ranking and one account's card (drill-down).

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::content::{ItemSession, Ranked, session_rows};
use super::overview::HeatCell;
use super::{Filter, Breakdown, bind_filter, rollup_from, sql};
use crate::{DbError, PgPool};

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct UserActivity {
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    pub seconds: f64,
    pub sessions: i64,
    pub plays: i64,
    pub completed: i64,
    /// Local days with any activity.
    pub active_days: i64,
    /// Start of the newest active hour.
    pub last_active: DateTime<Utc>,
}

pub async fn ranking(pool: &PgPool, f: &Filter, limit: i64) -> Result<Vec<UserActivity>, DbError> {
    let q = sql(format!(
        "SELECT u.id AS user_id, u.username, u.avatar_version, sum(h.seconds)::float8 AS seconds, sum(h.sessions)::int8 AS sessions, \
                sum(h.plays)::int8 AS plays, sum(h.completed)::int8 AS completed, \
                count(DISTINCT (h.bucket AT TIME ZONE $11::text)::date) AS active_days, max(h.last_at) AS last_active \
         FROM {} JOIN users u ON u.id = h.user_id WHERE true \
         GROUP BY u.id, u.username, u.avatar_version ORDER BY seconds DESC, u.username LIMIT $12",
        rollup_from(f, false)
    ));
    Ok(bind_filter!(sqlx::query_as::<_, UserActivity>(q), f).bind(limit).fetch_all(pool).await?)
}

/// One account in detail.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct UserDetail {
    pub user_id: Uuid,
    pub username: String,
    pub avatar_version: Option<i64>,
    /// Newest activity ever (any period).
    pub last_active: Option<DateTime<Utc>>,
    pub seconds: f64,
    pub sessions: i64,
    pub plays: i64,
    pub kinds: Vec<Breakdown>,
    pub libraries: Vec<LibraryShare>,
    pub genres: Vec<super::content::Share>,
    pub devices: Vec<Breakdown>,
    pub heatmap: Vec<HeatCell>,
    pub top: Vec<Ranked>,
    /// Newest 50 sessions in the period.
    pub history: Vec<ItemSession>,
    /// Days in a row with activity, ending today or yesterday (all time).
    pub current_streak: i64,
    pub longest_streak: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct LibraryShare {
    pub library_id: Option<Uuid>,
    pub name: Option<String>,
    pub library_type: Option<String>,
    pub seconds: f64,
}

/// Longest and current run of consecutive days in `days` (sorted).
pub fn streaks(days: &[NaiveDate], today: NaiveDate) -> (i64, i64) {
    let mut longest = 0i64;
    let mut run = 0i64;
    let mut previous: Option<NaiveDate> = None;
    for day in days {
        run = match previous {
            Some(p) if *day == p + chrono::TimeDelta::days(1) => run + 1,
            Some(p) if *day == p => run,
            _ => 1,
        };
        longest = longest.max(run);
        previous = Some(*day);
    }
    let current = match previous {
        Some(last) if last == today || last + chrono::TimeDelta::days(1) == today => run,
        _ => 0,
    };
    (current, longest)
}

pub async fn detail(pool: &PgPool, f: &Filter, user_id: Uuid) -> Result<Option<UserDetail>, DbError> {
    let Some((username, avatar_version)): Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT username, avatar_version FROM users WHERE id = $1").bind(user_id).fetch_optional(pool).await?
    else {
        return Ok(None);
    };
    let mut g = f.clone();
    g.users = vec![user_id];
    let totals = super::overview::kpis(pool, &g).await?;
    let kinds: Vec<Breakdown> = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT h.kind AS key, sum(h.seconds)::float8 AS seconds, sum(h.sessions)::int8 AS sessions, count(DISTINCT h.user_id) AS users \
             FROM {} WHERE true GROUP BY 1 ORDER BY 2 DESC",
            rollup_from(&g, false)
        ))),
        g
    )
    .fetch_all(pool)
    .await?;
    let libraries: Vec<LibraryShare> = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT l.id AS library_id, l.name, l.library_type, sum(h.seconds)::float8 AS seconds \
             FROM {} LEFT JOIN libraries l ON l.id = h.library_key WHERE true \
             GROUP BY l.id, l.name, l.library_type ORDER BY 4 DESC LIMIT 10",
            rollup_from(&g, false)
        ))),
        g
    )
    .fetch_all(pool)
    .await?;
    let devices: Vec<Breakdown> = bind_filter!(
        sqlx::query_as(sql(format!(
            "SELECT h.platform || '/' || h.device_type || '/' || h.browser AS key, sum(h.seconds)::float8 AS seconds, \
                    sum(h.sessions)::int8 AS sessions, count(DISTINCT h.user_id) AS users \
             FROM {} WHERE true GROUP BY 1 ORDER BY 2 DESC LIMIT 10",
            rollup_from(&g, false)
        ))),
        g
    )
    .fetch_all(pool)
    .await?;
    let heatmap = super::overview::heatmap(pool, &g).await?;
    let genres = super::content::genres(pool, &g, 8).await?;
    let mut top = Vec::new();
    for category in [
        super::content::Category::Movies,
        super::content::Category::Series,
        super::content::Category::Albums,
        super::content::Category::Audiobooks,
        super::content::Category::Ebooks,
        super::content::Category::Channels,
    ] {
        top.extend(super::content::ranking(pool, &g, category, super::content::Order::Seconds, 3).await?);
    }
    top.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
    top.truncate(10);
    let history = session_rows(pool, &g, "true", None, 50).await?;
    let last_active: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT max(last_heartbeat_at) FROM stat_sessions WHERE user_id = $1 AND active_seconds > 0 AND last_heartbeat_at > now() - interval '5 years'")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    let days: Vec<NaiveDate> = sqlx::query_scalar(
        "SELECT DISTINCT (bucket AT TIME ZONE $2)::date FROM stats_hourly WHERE user_id = $1 ORDER BY 1",
    )
    .bind(user_id)
    .bind(&f.timezone)
    .fetch_all(pool)
    .await?;
    let today: NaiveDate = sqlx::query_scalar("SELECT (now() AT TIME ZONE $1)::date").bind(&f.timezone).fetch_one(pool).await?;
    let (current_streak, longest_streak) = streaks(&days, today);
    Ok(Some(UserDetail {
        user_id,
        username,
        avatar_version,
        last_active,
        seconds: totals.seconds,
        sessions: totals.sessions,
        plays: totals.plays,
        kinds,
        libraries,
        genres,
        devices,
        heatmap,
        top,
        history,
        current_streak,
        longest_streak,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn streak_counting() {
        let days = [d("2026-03-01"), d("2026-03-02"), d("2026-03-03"), d("2026-03-10"), d("2026-03-11")];
        assert_eq!(streaks(&days, d("2026-03-11")), (2, 3));
        assert_eq!(streaks(&days, d("2026-03-12")), (2, 3));
        assert_eq!(streaks(&days, d("2026-03-14")), (0, 3));
        assert_eq!(streaks(&[], d("2026-03-14")), (0, 0));
        // across the DST change (calendar days, not 24 h)
        assert_eq!(streaks(&[d("2026-03-28"), d("2026-03-29"), d("2026-03-30")], d("2026-03-30")), (3, 3));
    }
}
