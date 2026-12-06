-- Faza 35: administrator statistics — every kind of content, aggregates,
-- server samples, settings and saved views.

-- 1. Video sessions: how the file was delivered ------------------------------
-- Filled when a playback starts (NULL for sessions from before Faza 35:
-- the dashboard shows them as "unknown").
ALTER TABLE playback_sessions
    ADD COLUMN transcode_reasons TEXT[],
    ADD COLUMN video_codec TEXT,
    ADD COLUMN audio_codec TEXT,
    ADD COLUMN source_height INTEGER,
    ADD COLUMN source_bitrate_kbps INTEGER;
-- The aggregates are refreshed for the hours of sessions that reported
-- since the last run.
CREATE INDEX playback_sessions_heartbeat ON playback_sessions (last_heartbeat_at);

-- 2. Everything that is not the video player --------------------------------
-- Music (heartbeats from the audio player), audiobooks and e-books (from
-- their progress saves), own TV channels and IPTV (from the viewer
-- registry). `active_seconds` is time actually spent listening, reading
-- or watching; a "play" is a session with at least 20 s of it.
CREATE TABLE activity_sessions (
    id               UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id          UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind             TEXT NOT NULL CHECK (kind IN ('music', 'audiobook', 'ebook', 'tv', 'iptv')),
    -- NULL for own TV channels (no library).
    library_id       UUID REFERENCES libraries(id) ON DELETE SET NULL,
    -- The track, audiobook, e-book or channel.
    subject_id       UUID NOT NULL,
    -- The album, the book, the channel: what rankings group by.
    group_id         UUID,
    title            TEXT NOT NULL DEFAULT '' CHECK (char_length(title) <= 500),
    started_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_heartbeat_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    ended_at         TIMESTAMPTZ,
    playing          BOOLEAN NOT NULL DEFAULT true,
    active_seconds   DOUBLE PRECISION NOT NULL DEFAULT 0 CHECK (active_seconds >= 0),
    -- Seconds (audio, video) or a fraction 0..1 times `duration_seconds`
    -- (e-books: duration 1, position = fraction).
    position_seconds DOUBLE PRECISION NOT NULL DEFAULT 0 CHECK (position_seconds >= 0),
    duration_seconds DOUBLE PRECISION NOT NULL DEFAULT 0 CHECK (duration_seconds >= 0),
    completed        BOOLEAN NOT NULL DEFAULT false,
    platform         TEXT NOT NULL DEFAULT 'unknown',
    device_type      TEXT NOT NULL DEFAULT 'unknown',
    browser          TEXT
);
CREATE INDEX activity_sessions_started ON activity_sessions (started_at);
CREATE INDEX activity_sessions_heartbeat ON activity_sessions (last_heartbeat_at);
CREATE INDEX activity_sessions_user ON activity_sessions (user_id, started_at DESC);
CREATE INDEX activity_sessions_open ON activity_sessions (user_id, kind, subject_id, last_heartbeat_at DESC) WHERE ended_at IS NULL;

-- 3. TV: who watched which channel in each minute ---------------------------
CREATE TABLE tv_watch_minutes (
    session_id   UUID NOT NULL REFERENCES activity_sessions(id) ON DELETE CASCADE,
    minute       TIMESTAMPTZ NOT NULL,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL CHECK (kind IN ('tv', 'iptv')),
    channel_id   UUID NOT NULL,
    programme    TEXT,
    -- An ad block, ident, bumper or "next" card (own channels only).
    is_break     BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (session_id, minute)
);
CREATE INDEX tv_watch_minutes_time ON tv_watch_minutes (minute, channel_id);

-- 4. One view over all sessions ---------------------------------------------
-- `kind`: movie, episode, concert (video player) or the activity kinds.
-- Missing details are NULL / 'unknown', never an error.
CREATE VIEW stat_sessions AS
SELECT p.id, p.user_id, m.library_id,
       CASE WHEN l.library_type = 'concerts' THEN 'concert'
            WHEN m.item_type = 'episode' THEN 'episode' ELSE 'movie' END AS kind,
       p.item_id AS subject_id,
       COALESCE(e.series_id, p.item_id) AS group_id,
       p.started_at, p.last_heartbeat_at, p.ended_at,
       p.watched_seconds AS active_seconds, p.position_seconds, p.duration_seconds, p.completed,
       p.platform, p.device_type, p.browser, p.client_name AS client, p.play_method,
       p.transcode_reasons, p.video_codec, p.audio_codec, p.source_height, p.source_bitrate_kbps,
       (p.ended_at IS NULL AND p.last_heartbeat_at > now() - interval '2 minutes' AND NOT p.paused) AS live
FROM playback_sessions p
JOIN media_items m ON m.id = p.item_id
JOIN libraries l ON l.id = m.library_id
LEFT JOIN episodes e ON e.media_item_id = p.item_id
UNION ALL
SELECT a.id, a.user_id, a.library_id, a.kind, a.subject_id, COALESCE(a.group_id, a.subject_id),
       a.started_at, a.last_heartbeat_at, a.ended_at,
       a.active_seconds, a.position_seconds, a.duration_seconds, a.completed,
       a.platform, a.device_type, a.browser, NULL::text, 'direct_play'::text,
       NULL::text[], NULL::text, NULL::text, NULL::integer, NULL::integer,
       (a.ended_at IS NULL AND a.playing AND a.last_heartbeat_at > now() - interval '2 minutes')
FROM activity_sessions a;

-- 5. Aggregates ---------------------------------------------------------------
-- Per hour (UTC) and every filterable dimension except the title: totals,
-- charts, heat maps, breakdowns, user rankings and active users read
-- this instead of the sessions. A session counts in the hour it started.
-- `library_key` is the nil UUID for content without a library.
CREATE TABLE stats_hourly (
    bucket       TIMESTAMPTZ NOT NULL,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    library_key  UUID NOT NULL,
    kind         TEXT NOT NULL,
    platform     TEXT NOT NULL,
    device_type  TEXT NOT NULL,
    browser      TEXT NOT NULL,
    play_method  TEXT NOT NULL,
    seconds      DOUBLE PRECISION NOT NULL,
    sessions     INTEGER NOT NULL,
    plays        INTEGER NOT NULL,
    completed    INTEGER NOT NULL,
    PRIMARY KEY (bucket, user_id, library_key, kind, platform, device_type, browser, play_method)
);
CREATE INDEX stats_hourly_user ON stats_hourly (user_id, bucket);

-- The same per local day (in the statistics time zone): long ranges read
-- this one (a year is ~365 rows per account and device instead of ~8760).
CREATE TABLE stats_daily (
    day          DATE NOT NULL,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    library_key  UUID NOT NULL,
    kind         TEXT NOT NULL,
    platform     TEXT NOT NULL,
    device_type  TEXT NOT NULL,
    browser      TEXT NOT NULL,
    play_method  TEXT NOT NULL,
    seconds      DOUBLE PRECISION NOT NULL,
    sessions     INTEGER NOT NULL,
    plays        INTEGER NOT NULL,
    completed    INTEGER NOT NULL,
    last_at      TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (day, user_id, library_key, kind, platform, device_type, browser, play_method)
);

-- Per local day (in the statistics time zone) and title: rankings,
-- unique viewers, favourite genres. Survives the retention of sessions.
CREATE TABLE stats_daily_items (
    day          DATE NOT NULL,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    library_key  UUID NOT NULL,
    kind         TEXT NOT NULL,
    subject_id   UUID NOT NULL,
    group_id     UUID NOT NULL,
    seconds      DOUBLE PRECISION NOT NULL,
    sessions     INTEGER NOT NULL,
    plays        INTEGER NOT NULL,
    completed    INTEGER NOT NULL,
    abandoned    INTEGER NOT NULL,
    last_at      TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (day, user_id, kind, subject_id)
);
CREATE INDEX stats_daily_items_group ON stats_daily_items (group_id, day);

-- Where the aggregates are: everything that reported before `watermark`
-- is in them; `timezone` is the zone `stats_daily_items.day` uses.
CREATE TABLE stats_rollup_state (
    id         BOOLEAN PRIMARY KEY DEFAULT true CHECK (id),
    watermark  TIMESTAMPTZ NOT NULL DEFAULT '-infinity',
    timezone   TEXT NOT NULL DEFAULT 'UTC',
    generation BIGINT NOT NULL DEFAULT 0
);
INSERT INTO stats_rollup_state (id) VALUES (true);

-- 6. Server resources, one sample a minute ----------------------------------
CREATE TABLE stats_server_samples (
    at              TIMESTAMPTZ PRIMARY KEY,
    cpu_percent     REAL,
    mem_used_bytes  BIGINT,
    mem_total_bytes BIGINT,
    disk_used_bytes BIGINT,
    disk_total_bytes BIGINT,
    ffmpeg_processes INTEGER,
    tx_bytes_per_second DOUBLE PRECISION,
    rx_bytes_per_second DOUBLE PRECISION
);

-- 7. Settings and saved views -------------------------------------------------
ALTER TABLE server_settings
    -- IANA zone for days and hours; NULL: the server's (TZ), else Europe/Warsaw.
    ADD COLUMN stats_timezone TEXT,
    -- Pseudonyms instead of names and avatars in the statistics.
    ADD COLUMN stats_anonymize BOOLEAN NOT NULL DEFAULT false,
    -- Delete sessions older than this many days (aggregates stay); NULL: keep.
    ADD COLUMN stats_retention_days INTEGER CHECK (stats_retention_days IS NULL OR stats_retention_days BETWEEN 30 AND 3650);

CREATE TABLE stats_saved_views (
    id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    -- The page's query string (filters), without the section.
    query      TEXT NOT NULL CHECK (char_length(query) <= 2000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX stats_saved_views_user ON stats_saved_views (user_id, created_at);
