-- Faza 30: the channel studio.
--
-- 1. Filler files get their own category (a subfolder named "identy" or
--    "zapowiedzi" decides it, an administrator can change it; NULL: the
--    folder's), and files a scan could not read are kept with the reason,
--    so the panel can say why a file is missing.
-- 2. A filler set can name single files besides folders and categories.
-- 3. EPG templates for programme titles and descriptions.
-- 4. The history of a channel's configuration, to see who changed what and
--    to bring an earlier version back.

ALTER TABLE tv_filler_files
    ADD COLUMN category TEXT CHECK (category IS NULL OR category IN ('ad', 'promo', 'ident', 'signoff')),
    ADD COLUMN category_manual BOOLEAN NOT NULL DEFAULT false;

CREATE TABLE tv_filler_problems (
    folder_id  UUID NOT NULL REFERENCES tv_filler_folders(id) ON DELETE CASCADE,
    path       TEXT NOT NULL,
    -- `probe_failed`, `probe_timed_out`, `ffprobe_unavailable`, `too_short`, `too_long`.
    reason     TEXT NOT NULL,
    PRIMARY KEY (folder_id, path)
);

ALTER TABLE tv_filler_presets
    ADD COLUMN file_ids UUID[] NOT NULL DEFAULT '{}';

ALTER TABLE tv_channels
    ADD COLUMN epg_title_template TEXT CHECK (epg_title_template IS NULL OR char_length(epg_title_template) BETWEEN 1 AND 200),
    ADD COLUMN epg_description_template TEXT CHECK (epg_description_template IS NULL OR char_length(epg_description_template) BETWEEN 1 AND 500);

CREATE TABLE tv_channel_history (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    channel_id  UUID NOT NULL REFERENCES tv_channels(id) ON DELETE CASCADE,
    user_id     UUID REFERENCES users(id) ON DELETE SET NULL,
    username    TEXT,
    -- What changed, in a few words ("Ramówka: 3 sloty", "Ustawienia").
    summary     TEXT NOT NULL CHECK (char_length(summary) BETWEEN 1 AND 300),
    -- The whole configuration after the change (the channel export format).
    snapshot    JSONB NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX tv_channel_history_channel ON tv_channel_history (channel_id, created_at DESC);
