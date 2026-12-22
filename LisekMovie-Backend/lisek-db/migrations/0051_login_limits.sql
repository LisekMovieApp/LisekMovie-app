-- Faza 49 (SEC-021): sign-ins refused without checking the password (429,
-- an app that is too old) are one row per address and quarter of an hour
-- with a counter, instead of one row per request.
ALTER TABLE login_events
    ADD COLUMN attempts INTEGER NOT NULL DEFAULT 1 CHECK (attempts >= 1),
    -- The latest of `attempts` (`at` is the first); empty for single rows.
    ADD COLUMN last_at TIMESTAMPTZ;
