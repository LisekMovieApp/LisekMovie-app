-- Faza 37: which application and device signs in, sessions with refresh
-- tokens, a log of sign-ins, device codes for TVs, and the application as
-- a dimension of the statistics. Nothing existing stops working: old
-- sessions keep their 30-day tokens and get a device of their own.

-- 1. Devices ------------------------------------------------------------------
-- One row per account and installation (`device_key` = the client's
-- random `device_id`, or `session:<id>` for a session that never sent
-- one). Everything here is what the client declared: shown to people,
-- never used to decide access (except `blocked`, set by an administrator).
CREATE TABLE devices (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id       UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    device_key    TEXT NOT NULL CHECK (char_length(device_key) <= 80),
    -- The name the owner gave it; empty: the reported one.
    name          TEXT NOT NULL DEFAULT '' CHECK (char_length(name) <= 64),
    reported_name TEXT CHECK (char_length(reported_name) <= 64),
    -- web, android, androidtv, desktop, ios, api, unknown.
    app           TEXT NOT NULL DEFAULT 'unknown',
    client        TEXT NOT NULL DEFAULT '' CHECK (char_length(client) <= 64),
    -- android, androidtv, windows, linux, macos, ios, smart_tv, other, unknown.
    platform      TEXT NOT NULL DEFAULT 'unknown',
    app_version   TEXT CHECK (char_length(app_version) <= 32),
    os_version    TEXT CHECK (char_length(os_version) <= 64),
    arch          TEXT CHECK (char_length(arch) <= 16),
    browser       TEXT,
    -- The app was recognised from the User-Agent only ("Android?").
    guessed       BOOLEAN NOT NULL DEFAULT false,
    first_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Shortened (192.168.1.x) unless the privacy setting keeps it whole.
    last_ip       TEXT CHECK (char_length(last_ip) <= 64),
    last_ip_local BOOLEAN,
    -- Set by an administrator: no sign-in, every session refused.
    blocked       BOOLEAN NOT NULL DEFAULT false,
    UNIQUE (user_id, device_key)
);
CREATE INDEX devices_user ON devices (user_id, last_seen_at DESC);

-- 2. Sessions -------------------------------------------------------------------
-- `token_hash` stays the access token. A session started with refresh
-- tokens (`refresh_family` set) has a 1-hour access token that a refresh
-- replaces; the session itself lives until `refresh_expires_at`, moved
-- on every refresh. Sessions without a family are the old 30-day tokens.
ALTER TABLE sessions
    ADD COLUMN device_ref UUID REFERENCES devices(id) ON DELETE CASCADE,
    -- password, device_code, api.
    ADD COLUMN login_method TEXT NOT NULL DEFAULT 'password',
    ADD COLUMN refresh_family UUID,
    ADD COLUMN refresh_expires_at TIMESTAMPTZ,
    ADD COLUMN app_version TEXT;

-- Existing sessions: a device per account and reported device id; a
-- session without one gets its own "unknown device".
INSERT INTO devices (user_id, device_key, reported_name, app, client, platform, first_seen_at, last_seen_at)
SELECT s.user_id,
       CASE WHEN s.device_id IN ('', 'unknown') OR s.device_id !~ '^[A-Za-z0-9._:-]{1,64}$' THEN 'session:' || s.id ELSE s.device_id END,
       NULLIF(NULLIF(left(regexp_replace(s.device, '[[:cntrl:]<>"''`\\]', '', 'g'), 64), 'unknown'), ''),
       CASE WHEN s.client ILIKE '%android tv%' THEN 'androidtv'
            WHEN s.client ILIKE '%android%' AND s.device ~* '(shield|android tv|google tv|chromecast|bravia|mibox)' THEN 'androidtv'
            WHEN s.client ILIKE '%android%' THEN 'android'
            WHEN s.client ILIKE '%desktop%' THEN 'desktop'
            WHEN s.client ILIKE '%ios%' THEN 'ios'
            WHEN s.client ILIKE 'web%' THEN 'web'
            ELSE 'unknown' END,
       left(regexp_replace(CASE WHEN s.client = 'unknown' THEN '' ELSE s.client END, '[[:cntrl:]<>"''`\\]', '', 'g'), 64),
       CASE WHEN s.client ILIKE '%android%' AND (s.client ILIKE '%tv%' OR s.device ~* '(shield|android tv|google tv|chromecast|bravia|mibox)') THEN 'androidtv'
            WHEN s.client ILIKE '%android%' THEN 'android'
            WHEN s.client ILIKE '%ios%' THEN 'ios'
            ELSE 'unknown' END,
       min(s.created_at), max(s.last_seen_at)
FROM sessions s
GROUP BY 1, 2, 3, 4, 5, 6
ON CONFLICT (user_id, device_key) DO NOTHING;

UPDATE sessions s SET device_ref = d.id
FROM devices d
WHERE d.user_id = s.user_id
  AND d.device_key = CASE WHEN s.device_id IN ('', 'unknown') OR s.device_id !~ '^[A-Za-z0-9._:-]{1,64}$' THEN 'session:' || s.id ELSE s.device_id END;

CREATE INDEX sessions_device ON sessions (device_ref);
CREATE INDEX sessions_alive ON sessions ((COALESCE(refresh_expires_at, expires_at)));

-- One-time refresh tokens. A used token is kept (with `used_at`) until its
-- session ends: presenting it again means it was copied, and the whole
-- session is revoked.
CREATE TABLE refresh_tokens (
    token_hash TEXT PRIMARY KEY,
    session_id UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    used_at    TIMESTAMPTZ
);
CREATE INDEX refresh_tokens_session ON refresh_tokens (session_id);

-- 3. Sign-in log -------------------------------------------------------------------
-- Successful and failed sign-ins, refreshes excluded. Never a password or
-- a token; the attempted name is kept (cut to 64 characters) because
-- guessing names is what an attack looks like.
CREATE TABLE login_events (
    id          BIGSERIAL PRIMARY KEY,
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    user_id     UUID REFERENCES users(id) ON DELETE CASCADE,
    username    TEXT NOT NULL DEFAULT '' CHECK (char_length(username) <= 64),
    success     BOOLEAN NOT NULL,
    -- invalid_credentials, locked, too_many_attempts, account_disabled,
    -- device_blocked, client_update_required, password_change_required.
    reason      TEXT,
    -- password, device_code.
    method      TEXT NOT NULL DEFAULT 'password',
    app         TEXT NOT NULL DEFAULT 'unknown',
    client      TEXT NOT NULL DEFAULT '',
    platform    TEXT NOT NULL DEFAULT 'unknown',
    app_version TEXT,
    device_ref  UUID REFERENCES devices(id) ON DELETE SET NULL,
    device_name TEXT,
    ip          TEXT,
    ip_local    BOOLEAN
);
CREATE INDEX login_events_at ON login_events (at);
CREATE INDEX login_events_user ON login_events (user_id, at DESC);

-- Failed attempts survive a restart (the in-memory window of Faza 20 is
-- the first line; this one locks an account or address out for a while).
CREATE TABLE login_lockouts (
    key          TEXT PRIMARY KEY,
    failures     INTEGER NOT NULL DEFAULT 0,
    window_start TIMESTAMPTZ NOT NULL DEFAULT now(),
    locked_until TIMESTAMPTZ
);

-- 4. Device codes (RFC 8628) ------------------------------------------------------
CREATE TABLE device_codes (
    id               UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    device_code_hash TEXT NOT NULL UNIQUE,
    -- 8 characters without the dash, from an alphabet without look-alikes.
    user_code        TEXT NOT NULL,
    app              TEXT NOT NULL DEFAULT 'unknown',
    client           TEXT NOT NULL DEFAULT '',
    platform         TEXT NOT NULL DEFAULT 'unknown',
    app_version      TEXT,
    os_version       TEXT,
    arch             TEXT,
    device_id        TEXT,
    device_name      TEXT,
    ip               TEXT,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at       TIMESTAMPTZ NOT NULL,
    -- pending, approved, denied, used.
    status           TEXT NOT NULL DEFAULT 'pending',
    approved_by      UUID REFERENCES users(id) ON DELETE CASCADE,
    last_poll_at     TIMESTAMPTZ,
    poll_interval    INTEGER NOT NULL DEFAULT 5
);
CREATE UNIQUE INDEX device_codes_user_code ON device_codes (user_code) WHERE status IN ('pending', 'approved');

-- 5. Settings -------------------------------------------------------------------------
ALTER TABLE server_settings
    -- Stable identity for clients (the same server under two addresses).
    ADD COLUMN server_id UUID NOT NULL DEFAULT gen_random_uuid(),
    -- Shown in the apps' server list; empty: the host name.
    ADD COLUMN server_name TEXT NOT NULL DEFAULT '' CHECK (char_length(server_name) <= 64),
    -- {"android": {"min": "0.3.0", "recommended": "0.5.0", "url": "…"}, …}
    ADD COLUMN client_versions JSONB NOT NULL DEFAULT '{}'::jsonb,
    -- Announce `_lisek._tcp` on the local network.
    ADD COLUMN discovery_enabled BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN login_retention_days INTEGER NOT NULL DEFAULT 180 CHECK (login_retention_days BETWEEN 7 AND 3650),
    -- Keep whole addresses (false: 192.168.1.x).
    ADD COLUMN store_full_ip BOOLEAN NOT NULL DEFAULT false,
    -- Tell an account when a new device signs in.
    ADD COLUMN notify_new_device BOOLEAN NOT NULL DEFAULT true,
    -- Hide device names in the statistics too when anonymising.
    ADD COLUMN stats_hide_devices BOOLEAN NOT NULL DEFAULT false;

-- 6. Statistics: the application as a dimension -----------------------------------------
ALTER TABLE playback_sessions
    ADD COLUMN session_ref UUID,
    ADD COLUMN device_ref UUID REFERENCES devices(id) ON DELETE SET NULL,
    ADD COLUMN app TEXT NOT NULL DEFAULT 'unknown',
    ADD COLUMN app_version TEXT;
ALTER TABLE activity_sessions
    ADD COLUMN device_ref UUID REFERENCES devices(id) ON DELETE SET NULL,
    ADD COLUMN app TEXT NOT NULL DEFAULT 'unknown',
    ADD COLUMN app_version TEXT;

-- Old video sessions: the web app is the only player that sent a browser.
UPDATE playback_sessions SET app = 'web' WHERE browser IS NOT NULL;
UPDATE activity_sessions SET app = 'web' WHERE browser IS NOT NULL;

DROP VIEW stat_sessions;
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
       (p.ended_at IS NULL AND p.last_heartbeat_at > now() - interval '2 minutes' AND NOT p.paused) AS live,
       p.app, p.app_version, p.device_ref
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
       (a.ended_at IS NULL AND a.playing AND a.last_heartbeat_at > now() - interval '2 minutes'),
       a.app, a.app_version, a.device_ref
FROM activity_sessions a;

ALTER TABLE stats_hourly ADD COLUMN app TEXT NOT NULL DEFAULT 'unknown';
ALTER TABLE stats_hourly DROP CONSTRAINT stats_hourly_pkey;
ALTER TABLE stats_hourly ADD PRIMARY KEY (bucket, user_id, library_key, kind, platform, device_type, browser, play_method, app);
ALTER TABLE stats_daily ADD COLUMN app TEXT NOT NULL DEFAULT 'unknown';
ALTER TABLE stats_daily DROP CONSTRAINT stats_daily_pkey;
ALTER TABLE stats_daily ADD PRIMARY KEY (day, user_id, library_key, kind, platform, device_type, browser, play_method, app);
UPDATE stats_hourly SET app = 'web' WHERE browser <> 'unknown';
UPDATE stats_daily SET app = 'web' WHERE browser <> 'unknown';

