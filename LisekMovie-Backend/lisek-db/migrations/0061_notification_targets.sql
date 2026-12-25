-- Faza 52: messages about events, sent to Discord, Telegram, any webhook,
-- ntfy, Gotify and Slack. Replaces the webhooks of migration 0010, which sent
-- one message for every new row of `media_items`.

CREATE TABLE notify_targets (
    id             UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    name           TEXT        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    service        TEXT        NOT NULL CHECK (service IN ('discord', 'telegram', 'webhook', 'ntfy', 'gotify', 'slack')),
    enabled        BOOLEAN     NOT NULL DEFAULT true,
    -- The address, tokens and keys, encrypted like the providers' keys
    -- (`lisek_auth::secrets`, context "notify:<id>").
    secret_sealed  TEXT        NOT NULL,
    -- What the panel shows of them ("https://discord.com/•••x7Qa").
    address_hint   TEXT        NOT NULL DEFAULT '',
    options        JSONB       NOT NULL DEFAULT '{}'::jsonb,
    language       TEXT        NOT NULL DEFAULT 'pl' CHECK (language IN ('pl', 'en')),
    events         TEXT[]      NOT NULL DEFAULT '{}',
    -- May get events about the server itself (`server.*`).
    administrative BOOLEAN     NOT NULL DEFAULT false,
    libraries      UUID[],
    max_age_rating INTEGER     CHECK (max_age_rating BETWEEN 0 AND 21),
    block_unrated  BOOLEAN     NOT NULL DEFAULT true,
    show_paths     BOOLEAN     NOT NULL DEFAULT false,
    -- Seconds to wait for more events before sending.
    window_seconds INTEGER     NOT NULL DEFAULT 0 CHECK (window_seconds BETWEEN 0 AND 86400),
    -- More events than this at once are sent as one list.
    list_over      INTEGER     NOT NULL DEFAULT 10 CHECK (list_over BETWEEN 1 AND 100),
    -- Minute of the day (server's time zone) of the only message a day.
    -- NULL: as events happen.
    digest_minute  INTEGER     CHECK (digest_minute BETWEEN 0 AND 1439),
    -- {"media.added": "{tytuł} ({rok})"}
    templates      JSONB       NOT NULL DEFAULT '{}'::jsonb,
    -- The circuit breaker: failures in a row; paused after too many.
    failures       INTEGER     NOT NULL DEFAULT 0,
    paused_at      TIMESTAMPTZ,
    last_ok_at     TIMESTAMPTZ,
    last_error_at  TIMESTAMPTZ,
    last_error     TEXT        CHECK (last_error IS NULL OR char_length(last_error) <= 500),
    -- Nothing is sent before this (a pause the service asked for).
    not_before     TIMESTAMPTZ,
    -- One sender at a time; a sender that died frees it by itself.
    busy_until     TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One row per event and target; rows sent in one message share `batch`.
CREATE TABLE notify_deliveries (
    id              UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    target_id       UUID        NOT NULL REFERENCES notify_targets(id) ON DELETE CASCADE,
    event_id        BIGINT      NOT NULL,
    event_type      TEXT        NOT NULL,
    title           TEXT        NOT NULL DEFAULT '',
    status          TEXT        NOT NULL DEFAULT 'waiting' CHECK (status IN ('waiting', 'sending', 'sent', 'failed', 'skipped')),
    attempts        INTEGER     NOT NULL DEFAULT 0,
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    batch           UUID,
    response_code   INTEGER,
    error           TEXT        CHECK (error IS NULL OR char_length(error) <= 500),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    first_attempt_at TIMESTAMPTZ,
    finished_at     TIMESTAMPTZ,
    -- An event goes to a target once, however often it is put in the queue.
    UNIQUE (target_id, event_id)
);
CREATE INDEX notify_deliveries_open ON notify_deliveries (target_id, event_id) WHERE status IN ('waiting', 'sending');
CREATE INDEX notify_deliveries_log ON notify_deliveries (created_at DESC, id DESC);

CREATE TABLE notify_settings (
    id             BOOLEAN PRIMARY KEY DEFAULT true CHECK (id),
    -- Targets may be in the server's own network (Home Assistant, ntfy at home).
    allow_local    BOOLEAN NOT NULL DEFAULT false,
    -- https://lisek.example.com, for links to titles.
    public_url     TEXT    CHECK (public_url IS NULL OR char_length(public_url) <= 300),
    -- Days the delivery log is kept.
    log_days       INTEGER NOT NULL DEFAULT 14 CHECK (log_days BETWEEN 1 AND 365),
    weekly_digest  BOOLEAN NOT NULL DEFAULT true
);
INSERT INTO notify_settings (id) VALUES (true);

-- The old webhooks: no more messages per row. The addresses move to
-- `notify_targets` when the server starts (it has the key to encrypt them);
-- until then they stay where they are.
DROP TRIGGER media_webhooks ON media_items;
DROP FUNCTION enqueue_media_webhooks();
