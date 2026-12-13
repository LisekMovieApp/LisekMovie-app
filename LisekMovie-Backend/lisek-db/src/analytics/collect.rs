//! Recording what people listen to, read and watch outside the video
//! player (`activity_sessions`).
//!
//! - music: heartbeats from the audio player (every ~30 s while playing,
//!   and on pause / end): time between two heartbeats while playing counts;
//! - audiobooks: the player's progress saves (every 15 s while playing):
//!   the position moved forward counts, at most a minute per save;
//! - e-books: the reader's progress saves (each page turn): time between
//!   two saves counts, at most five minutes (reading one page);
//! - TV channels and IPTV: the server's viewer registry, every 15 s
//!   (`tv_open`, `tv_tick`, `tv_close`), plus one row per viewer and minute
//!   in `tv_watch_minutes` with the programme on air.
//!
//! A session goes on while saves keep coming within a gap (5 minutes for
//! music, 10 for audiobooks, 15 for e-books); after that the next save
//! starts a new one.

use uuid::Uuid;

use crate::{DbError, PgPool};

/// Who and on what (parsed from the User-Agent).
#[derive(Debug, Clone, Default)]
pub struct ClientInfo {
    pub platform: String,
    pub device_type: String,
    pub browser: Option<String>,
    /// Faza 37: the application (`web`, `android`, …) and the device.
    pub app: String,
    pub app_version: Option<String>,
    pub device_ref: Option<Uuid>,
}

/// Kinds recorded here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    Music,
    Audiobook,
    Ebook,
}

impl ActivityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Music => "music",
            Self::Audiobook => "audiobook",
            Self::Ebook => "ebook",
        }
    }

    /// Longest pause that still continues the same session (seconds).
    fn gap(self) -> i64 {
        match self {
            Self::Music => 300,
            Self::Audiobook => 600,
            Self::Ebook => 900,
        }
    }
}

/// One report of activity.
#[derive(Debug, Clone)]
pub struct Beat {
    pub user_id: Uuid,
    pub kind: ActivityKind,
    pub library_id: Option<Uuid>,
    pub subject_id: Uuid,
    pub group_id: Option<Uuid>,
    pub title: String,
    /// Seconds (music, audiobooks) or a fraction 0..1 (e-books).
    pub position: f64,
    /// Seconds, or 1 for e-books.
    pub duration: f64,
    pub playing: bool,
    /// Reached the end / marked finished.
    pub finished: bool,
    /// The player stopped (closing, switching track).
    pub ended: bool,
    pub client: ClientInfo,
}

/// Seconds a report adds to its session, from the previous report.
///
/// `wall`: seconds since the previous report; `moved`: how far the
/// position went forward (content seconds; fraction for e-books);
/// `was_playing`: the previous report said "playing".
pub fn credited(kind: ActivityKind, wall: f64, moved: f64, was_playing: bool) -> f64 {
    if !wall.is_finite() || wall <= 0.0 {
        return 0.0;
    }
    match kind {
        ActivityKind::Music => {
            if was_playing {
                wall.min(45.0)
            } else {
                0.0
            }
        }
        ActivityKind::Audiobook => {
            if moved.is_finite() && moved > 0.0 {
                moved.min(60.0).min(wall.max(1.0) * 3.0)
            } else {
                0.0
            }
        }
        ActivityKind::Ebook => wall.min(300.0),
    }
}

/// Records one report; returns the session it went to.
pub async fn beat(pool: &PgPool, b: &Beat) -> Result<Uuid, DbError> {
    let position = if b.position.is_finite() { b.position.max(0.0) } else { 0.0 };
    let duration = if b.duration.is_finite() { b.duration.max(0.0) } else { 0.0 };
    let near_end = duration > 0.0 && position >= duration * 0.9;
    let finished = b.finished || (b.kind == ActivityKind::Music && near_end);
    let mut tx = pool.begin().await?;
    let open: Option<(Uuid, f64, f64, bool)> = sqlx::query_as(
        "SELECT id, extract(epoch FROM now() - last_heartbeat_at)::float8, position_seconds, playing FROM activity_sessions \
         WHERE user_id = $1 AND kind = $2 AND subject_id = $3 AND ended_at IS NULL \
           AND last_heartbeat_at > now() - make_interval(secs => $4) \
         ORDER BY last_heartbeat_at DESC LIMIT 1 FOR UPDATE",
    )
    .bind(b.user_id)
    .bind(b.kind.as_str())
    .bind(b.subject_id)
    .bind(b.kind.gap() as f64)
    .fetch_optional(&mut *tx)
    .await?;
    let id = match open {
        Some((id, wall, previous, was_playing)) => {
            let add = credited(b.kind, wall, position - previous, was_playing);
            sqlx::query(
                "UPDATE activity_sessions SET last_heartbeat_at = now(), active_seconds = active_seconds + $2, \
                    position_seconds = $3, duration_seconds = GREATEST(duration_seconds, $4), playing = $5, \
                    completed = completed OR $6, ended_at = CASE WHEN $7 THEN now() END WHERE id = $1",
            )
            .bind(id)
            .bind(add)
            .bind(position)
            .bind(duration)
            .bind(b.playing && !b.ended)
            .bind(finished)
            .bind(b.ended)
            .execute(&mut *tx)
            .await?;
            id
        }
        None => {
            sqlx::query_scalar(
                "INSERT INTO activity_sessions (user_id, kind, library_id, subject_id, group_id, title, position_seconds, \
                    duration_seconds, playing, completed, ended_at, platform, device_type, browser, app, app_version, device_ref) \
                 VALUES ($1, $2, $3, $4, $5, left($6, 500), $7, $8, $9, $10, CASE WHEN $11 THEN now() END, $12, $13, $14, $15, $16, $17) RETURNING id",
            )
            .bind(b.user_id)
            .bind(b.kind.as_str())
            .bind(b.library_id)
            .bind(b.subject_id)
            .bind(b.group_id)
            .bind(&b.title)
            .bind(position)
            .bind(duration)
            .bind(b.playing && !b.ended)
            .bind(finished)
            .bind(b.ended)
            .bind(&b.client.platform)
            .bind(&b.client.device_type)
            .bind(b.client.browser.as_deref())
            .bind(&b.client.app)
            .bind(b.client.app_version.as_deref())
            .bind(b.client.device_ref)
            .fetch_one(&mut *tx)
            .await?
        }
    };
    tx.commit().await?;
    Ok(id)
}

/// A TV / IPTV viewer started watching (`session_id`: the registry's).
#[allow(clippy::too_many_arguments)]
pub async fn tv_open(
    pool: &PgPool,
    session_id: Uuid,
    user_id: Uuid,
    iptv: bool,
    channel_id: Uuid,
    library_id: Option<Uuid>,
    title: &str,
    client: &ClientInfo,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO activity_sessions (id, user_id, kind, library_id, subject_id, group_id, title, platform, device_type, browser, app, app_version, device_ref) \
         VALUES ($1, $2, $3, $4, $5, $5, left($6, 500), $7, $8, $9, $10, $11, $12) ON CONFLICT (id) DO NOTHING",
    )
    .bind(session_id)
    .bind(user_id)
    .bind(if iptv { "iptv" } else { "tv" })
    .bind(library_id)
    .bind(channel_id)
    .bind(title)
    .bind(&client.platform)
    .bind(&client.device_type)
    .bind(client.browser.as_deref())
    .bind(&client.app)
    .bind(client.app_version.as_deref())
    .bind(client.device_ref)
    .execute(pool)
    .await?;
    Ok(())
}

/// The viewer closed the channel (or switched to another one).
pub async fn tv_close(pool: &PgPool, session_id: Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE activity_sessions SET ended_at = now(), playing = false WHERE id = $1 AND ended_at IS NULL")
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Every 15 s: `watching` are the registry's viewers that fetched their
/// stream recently. They get `seconds` more and a row for this minute
/// (with the programme on air); TV sessions no longer in the registry end.
pub async fn tv_tick(pool: &PgPool, watching: &[Uuid], seconds: f64) -> Result<(), DbError> {
    let seconds = if seconds.is_finite() { seconds.clamp(0.0, 60.0) } else { 0.0 };
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE activity_sessions SET ended_at = last_heartbeat_at, playing = false \
         WHERE kind IN ('tv', 'iptv') AND ended_at IS NULL AND NOT (id = ANY($1))",
    )
    .bind(watching)
    .execute(&mut *tx)
    .await?;
    if !watching.is_empty() {
        sqlx::query(
            "UPDATE activity_sessions SET active_seconds = active_seconds + $2, last_heartbeat_at = now(), playing = true \
             WHERE id = ANY($1) AND ended_at IS NULL",
        )
        .bind(watching)
        .bind(seconds)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO tv_watch_minutes (session_id, minute, user_id, kind, channel_id, programme, is_break) \
             SELECT a.id, date_trunc('minute', now()), a.user_id, a.kind, a.subject_id, \
                    CASE WHEN a.kind = 'tv' THEN p.programme \
                         ELSE (SELECT lp.title FROM live_programs lp WHERE lp.channel_id = a.subject_id AND lp.starts_at <= now() \
                               AND lp.ends_at > now() ORDER BY lp.starts_at DESC LIMIT 1) END, \
                    COALESCE(p.is_break, false) \
             FROM activity_sessions a \
             LEFT JOIN LATERAL ( \
                 SELECT CASE WHEN i.kind = 'content' THEN i.title \
                             ELSE COALESCE((SELECT c.title FROM tv_playout_items c WHERE c.channel_id = i.channel_id \
                                  AND c.guide_group = i.guide_group AND c.kind = 'content' \
                                  AND c.starts_at BETWEEN i.starts_at - interval '1 day' AND i.starts_at + interval '1 day' \
                                  ORDER BY abs(extract(epoch FROM c.starts_at - i.starts_at)) LIMIT 1), i.title) END AS programme, \
                        i.kind <> 'content' AS is_break \
                 FROM tv_playout_items i WHERE a.kind = 'tv' AND i.channel_id = a.subject_id AND i.starts_at <= now() AND i.ends_at > now() \
                 ORDER BY i.starts_at DESC LIMIT 1) p ON true \
             WHERE a.id = ANY($1) AND a.kind IN ('tv', 'iptv') \
             ON CONFLICT DO NOTHING",
        )
        .bind(watching)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Delivery details of a video session (when it starts, and when the
/// method changes): why it is transcoded and what the source is.
#[derive(Debug, Clone, Default)]
pub struct Delivery<'a> {
    pub reasons: Vec<String>,
    pub video_codec: Option<&'a str>,
    pub audio_codec: Option<&'a str>,
    pub height: Option<i32>,
    pub bitrate_kbps: Option<i32>,
}

pub async fn record_delivery(pool: &PgPool, session_id: Uuid, d: &Delivery<'_>) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE playback_sessions SET transcode_reasons = $2, video_codec = $3, audio_codec = $4, \
            source_height = $5, source_bitrate_kbps = $6 WHERE id = $1",
    )
    .bind(session_id)
    .bind(&d.reasons)
    .bind(d.video_codec)
    .bind(d.audio_codec)
    .bind(d.height)
    .bind(d.bitrate_kbps)
    .execute(pool)
    .await?;
    Ok(())
}

/// Library, group and title of a track / audiobook / e-book.
pub async fn subject_info(pool: &PgPool, kind: ActivityKind, id: Uuid) -> Result<Option<(Uuid, Option<Uuid>, String)>, DbError> {
    let q = match kind {
        ActivityKind::Music => "SELECT library_id, album_id, title FROM music_tracks WHERE id = $1",
        ActivityKind::Audiobook => "SELECT library_id, id, title FROM audiobooks WHERE id = $1",
        ActivityKind::Ebook => "SELECT library_id, id, title FROM ebooks WHERE id = $1",
    };
    Ok(sqlx::query_as::<_, (Uuid, Option<Uuid>, String)>(q).bind(id).fetch_optional(pool).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credit_rules() {
        // music: only while it was playing, at most 45 s per beat
        assert_eq!(credited(ActivityKind::Music, 30.0, 30.0, true), 30.0);
        assert_eq!(credited(ActivityKind::Music, 600.0, 0.0, true), 45.0);
        assert_eq!(credited(ActivityKind::Music, 30.0, 30.0, false), 0.0);
        // audiobooks: how far the position moved, a minute at most
        assert_eq!(credited(ActivityKind::Audiobook, 15.0, 15.0, true), 15.0);
        assert_eq!(credited(ActivityKind::Audiobook, 3600.0, 22.5, false), 22.5);
        assert_eq!(credited(ActivityKind::Audiobook, 15.0, 1800.0, true), 45.0);
        assert_eq!(credited(ActivityKind::Audiobook, 15.0, -30.0, true), 0.0);
        // e-books: time on the page, five minutes at most
        assert_eq!(credited(ActivityKind::Ebook, 40.0, 0.01, false), 40.0);
        assert_eq!(credited(ActivityKind::Ebook, 800.0, 0.01, false), 300.0);
        assert_eq!(credited(ActivityKind::Ebook, f64::NAN, 0.0, false), 0.0);
    }
}
