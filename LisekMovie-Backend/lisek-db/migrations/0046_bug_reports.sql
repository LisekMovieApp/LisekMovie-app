-- Faza 42: problem reports sent from the apps ("Zgłoś problem").
-- A signed-in account describes a problem; the app adds its version,
-- system and the end of its own log. Administrators read them in the
-- panel. A picture, when attached, is a file in <config>/reports/<id>.<ext>
-- (`screenshot_type` says which), never a column here.

CREATE TABLE bug_reports (
    id               UUID PRIMARY KEY,
    user_id          UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    status           TEXT NOT NULL DEFAULT 'new'
                     CHECK (status IN ('new', 'seen', 'resolved')),
    category         TEXT NOT NULL DEFAULT 'other',
    description      TEXT NOT NULL,
    -- From the request headers (`identify()`): desktop / android / ios / web.
    app              TEXT,
    app_version      TEXT,
    platform         TEXT,
    os_version       TEXT,
    device           TEXT,
    language         TEXT,
    screen           TEXT,
    media_id         UUID,
    -- The server's version when the report arrived.
    server_version   TEXT NOT NULL,
    log              TEXT,
    -- `image/png`, `image/jpeg` or `image/webp`; NULL without a picture.
    screenshot_type  TEXT,
    admin_note       TEXT
);

CREATE INDEX bug_reports_created ON bug_reports (created_at DESC);
-- The per-account limits (5 an hour, 20 a day) count recent rows.
CREATE INDEX bug_reports_user_created ON bug_reports (user_id, created_at DESC);
