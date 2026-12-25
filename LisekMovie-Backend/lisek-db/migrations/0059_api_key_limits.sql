-- Faza 52: API keys for bots and integrations. New scopes, limits per key
-- and usage counters.
--
-- Every existing key keeps its scopes and gets no limit: the new columns are
-- NULL (or false) for it, which the server reads as "no restriction".

ALTER TABLE api_keys
    -- NULL: every library. An empty list: none.
    ADD COLUMN libraries           UUID[],
    -- NULL: no age limit.
    ADD COLUMN max_age_rating      INTEGER CHECK (max_age_rating BETWEEN 0 AND 21),
    -- With an age limit, also hide what has no rating.
    ADD COLUMN block_unrated       BOOLEAN NOT NULL DEFAULT false,
    -- Addresses and networks ("192.168.1.10", "10.0.0.0/8"). NULL: anywhere.
    ADD COLUMN allowed_ips         TEXT[],
    ADD COLUMN expires_at          TIMESTAMPTZ,
    -- Requests a minute. NULL: no limit (keys made before this version).
    ADD COLUMN rate_limit          INTEGER CHECK (rate_limit BETWEEN 1 AND 6000),
    ADD COLUMN show_paths          BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN show_report_authors BOOLEAN NOT NULL DEFAULT false,
    -- Where the key was last used from, shortened ("192.168.1.x").
    ADD COLUMN last_ip             TEXT CHECK (last_ip IS NULL OR char_length(last_ip) <= 64);

-- Requests per key and hour, written in batches from memory.
CREATE TABLE api_key_usage (
    key_id   UUID        NOT NULL REFERENCES api_keys(id) ON DELETE CASCADE,
    hour     TIMESTAMPTZ NOT NULL,
    requests BIGINT      NOT NULL DEFAULT 0,
    errors   BIGINT      NOT NULL DEFAULT 0,
    PRIMARY KEY (key_id, hour)
);
CREATE INDEX api_key_usage_hour ON api_key_usage (hour);
