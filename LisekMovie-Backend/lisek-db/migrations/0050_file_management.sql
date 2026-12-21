-- Faza 46: removing items from Lisek (and from disk), re-uploads, missing files.
-- Every new column is NULLable or has a default: older rows read as "present",
-- nothing about them changes.

-- 1. The state of an item's file (P4). NULL: present (the common case, no write).
--    `suspect`: missing at one check (not shown yet); `missing`: at two checks
--    at least `missing_gap` apart. Back to NULL as soon as the file is seen again.
ALTER TABLE media_items
    ADD COLUMN IF NOT EXISTS file_state text,
    ADD COLUMN IF NOT EXISTS missing_since timestamptz,
    ADD COLUMN IF NOT EXISTS missing_checked_at timestamptz,
    ADD COLUMN IF NOT EXISTS missing_reason text,
    ADD COLUMN IF NOT EXISTS missing_snoozed_until timestamptz,
    -- P3: "Zreuploadowano" (when, and what changed: {"before": {...}, "after": {...}}).
    ADD COLUMN IF NOT EXISTS reuploaded_at timestamptz,
    ADD COLUMN IF NOT EXISTS reupload_change jsonb,
    -- size + a hash of the file's first and last 64 KiB: "is it another file?"
    ADD COLUMN IF NOT EXISTS file_fingerprint text;

ALTER TABLE media_items DROP CONSTRAINT IF EXISTS media_items_file_state_check;
ALTER TABLE media_items ADD CONSTRAINT media_items_file_state_check
    CHECK (file_state IS NULL OR file_state IN ('suspect', 'missing'));
CREATE INDEX IF NOT EXISTS media_items_file_state ON media_items (file_state) WHERE file_state IS NOT NULL;
CREATE INDEX IF NOT EXISTS media_items_reuploaded ON media_items (reuploaded_at) WHERE reuploaded_at IS NOT NULL;

-- 2. Waiting for a re-upload (P3): one row per file that should come back.
--    `group_id`: one click (a series is many rows). Rows and their user data
--    are deleted when the window ends: after that Lisek remembers nothing.
CREATE TABLE IF NOT EXISTS reupload_expectations (
    id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id         uuid NOT NULL,
    library_id       uuid NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    scope            text NOT NULL CHECK (scope IN ('movie', 'concert', 'episode', 'season', 'series')),
    item_type        text NOT NULL,
    title            text NOT NULL CHECK (char_length(title) <= 500),
    year             integer,
    season_number    integer,
    episode_number   integer,
    external_ids     jsonb NOT NULL DEFAULT '{}',
    old_path         text NOT NULL,
    -- The old file: size, modified, fingerprint, duration, height, codec, bitrate.
    snapshot         jsonb NOT NULL DEFAULT '{}',
    mode             text NOT NULL CHECK (mode IN ('keep_file', 'delete_file')),
    created_by       uuid REFERENCES users(id) ON DELETE SET NULL,
    created_by_name  text NOT NULL DEFAULT '',
    created_at       timestamptz NOT NULL DEFAULT now(),
    expires_at       timestamptz NOT NULL,
    status           text NOT NULL DEFAULT 'waiting' CHECK (status IN ('waiting', 'fulfilled', 'expired', 'cancelled')),
    fulfilled_at     timestamptz,
    new_item_id      uuid REFERENCES media_items(id) ON DELETE SET NULL,
    -- The "tombstone": watched, position, favourite (my list), collections.
    user_data        jsonb NOT NULL DEFAULT '{}'
);
CREATE INDEX IF NOT EXISTS reupload_expectations_waiting ON reupload_expectations (library_id, status, expires_at);
CREATE INDEX IF NOT EXISTS reupload_expectations_expiry ON reupload_expectations (status, expires_at);
CREATE INDEX IF NOT EXISTS reupload_expectations_group ON reupload_expectations (group_id);
CREATE INDEX IF NOT EXISTS reupload_expectations_path ON reupload_expectations (old_path) WHERE status = 'waiting';

-- 3. Titles of removed items, so statistics and history keep their names
--    (the aggregates keep the ids; this is the name for them). Small, kept.
CREATE TABLE IF NOT EXISTS media_removed (
    id            uuid PRIMARY KEY,
    library_id    uuid,
    item_type     text NOT NULL,
    title         text NOT NULL,
    series_id     uuid,
    series_title  text,
    season_number integer,
    episode_number integer,
    removed_at    timestamptz NOT NULL DEFAULT now()
);

-- 4. "Nie dodawaj ponownie przy skanie" (P5): the scanner skips these paths.
CREATE TABLE IF NOT EXISTS scan_exclusions (
    library_id      uuid NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    file_path       text NOT NULL,
    title           text NOT NULL DEFAULT '',
    created_at      timestamptz NOT NULL DEFAULT now(),
    created_by_name text NOT NULL DEFAULT '',
    PRIMARY KEY (library_id, file_path)
);

-- 5. Settings of file management (re-upload window, checks, thresholds).
ALTER TABLE server_settings ADD COLUMN IF NOT EXISTS file_management jsonb NOT NULL DEFAULT '{}';
