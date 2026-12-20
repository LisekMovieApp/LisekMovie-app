-- Faza 43: the administrator's main panel ("Panel główny").
--   admin_audit: what administrators did from the panel (remote commands,
--     messages, restarts, update checks, sign-outs), with the outcome.
--   admin_dashboard_settings: the panel's layout per administrator
--     (collapsed sections, hidden tiles, refresh, disk thresholds, which
--     errors were seen or hidden).
--   server_settings: whether and which releases the server checks for.

CREATE TABLE admin_audit (
    id         BIGSERIAL PRIMARY KEY,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Kept when the account is deleted (the name stays readable).
    admin_id   UUID REFERENCES users(id) ON DELETE SET NULL,
    admin_name TEXT NOT NULL,
    action     TEXT NOT NULL CHECK (char_length(action) BETWEEN 1 AND 64),
    -- What the action was aimed at, as text ("session 1a2b…", "all online").
    target     TEXT CHECK (target IS NULL OR char_length(target) <= 200),
    detail     JSONB NOT NULL DEFAULT '{}'::jsonb,
    -- ok, failed, timeout, unsupported, queued, offline… (NULL: no answer expected).
    outcome    TEXT CHECK (outcome IS NULL OR char_length(outcome) <= 200)
);
CREATE INDEX admin_audit_at ON admin_audit (at DESC);

CREATE TABLE admin_dashboard_settings (
    user_id    UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    settings   JSONB NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(settings) = 'object'),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

ALTER TABLE server_settings
    ADD COLUMN update_check   BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN update_channel TEXT NOT NULL DEFAULT 'stable' CHECK (update_channel IN ('stable', 'beta'));
