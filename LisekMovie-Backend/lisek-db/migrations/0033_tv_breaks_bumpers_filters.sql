-- Faza 27: ad breaks, bumpers and new slot sources.
--
-- * Filler folders get a category (ad, promo, station ident, sign-off);
--   a preset can take its files from categories as well as folders.
-- * Filler files get a weight (how often an ad is picked) and an optional
--   campaign (dates, weekdays, hours it may air).
-- * Presets pick by shuffle (Faza 26) or by weight with no repeat within
--   `min_gap` picks, and have a new mode `block`: an ad break of about
--   `duration_seconds`, whole files only.
-- * Slots get breaks inside a programme (every N minutes, or at chapters)
--   and "the post filler after every N-th programme"; a new source kind
--   `filter` (a saved filter of the libraries, `tv_filters`).
-- * Channels get a generated "Coming up: <title>" card and a station
--   ident every N minutes.
-- Everything is additive with defaults that keep today's behaviour.

-- 1. Filler categories, weights, campaigns ------------------------------------
ALTER TABLE tv_filler_folders
    ADD COLUMN category TEXT NOT NULL DEFAULT 'ad' CHECK (category IN ('ad', 'promo', 'ident', 'signoff'));

ALTER TABLE tv_filler_files
    ADD COLUMN weight             INTEGER NOT NULL DEFAULT 1 CHECK (weight BETWEEN 1 AND 100),
    ADD COLUMN campaign_from      DATE,
    ADD COLUMN campaign_to        DATE,
    ADD COLUMN campaign_days      SMALLINT NOT NULL DEFAULT 127 CHECK (campaign_days BETWEEN 1 AND 127),
    -- Local time window of the channel; `to` before `from` runs over midnight.
    ADD COLUMN campaign_time_from TIME,
    ADD COLUMN campaign_time_to   TIME,
    ADD CONSTRAINT tv_filler_files_campaign_dates CHECK (campaign_from IS NULL OR campaign_to IS NULL OR campaign_from <= campaign_to);

-- 2. Presets: pick mode, no-repeat gap, categories, the block mode -------------
ALTER TABLE tv_filler_presets
    ADD COLUMN pick       TEXT NOT NULL DEFAULT 'shuffle' CHECK (pick IN ('shuffle', 'weighted')),
    ADD COLUMN min_gap    INTEGER NOT NULL DEFAULT 1 CHECK (min_gap BETWEEN 0 AND 20),
    ADD COLUMN categories TEXT[] NOT NULL DEFAULT '{}';
ALTER TABLE tv_filler_presets DROP CONSTRAINT tv_filler_presets_kind_check;
ALTER TABLE tv_filler_presets ADD CONSTRAINT tv_filler_presets_kind_check
    CHECK (kind IN ('pre', 'mid', 'post', 'tail', 'fallback', 'ident'));
ALTER TABLE tv_filler_presets DROP CONSTRAINT tv_filler_presets_mode_check;
ALTER TABLE tv_filler_presets ADD CONSTRAINT tv_filler_presets_mode_check
    CHECK (mode IN ('count', 'duration', 'pad', 'block'));
ALTER TABLE tv_filler_presets DROP CONSTRAINT tv_filler_presets_mode_fields;
ALTER TABLE tv_filler_presets ADD CONSTRAINT tv_filler_presets_mode_fields CHECK (
    (mode = 'count' AND count IS NOT NULL) OR
    (mode IN ('duration', 'block') AND duration_seconds IS NOT NULL) OR
    (mode = 'pad' AND pad_minutes IS NOT NULL));

-- 3. Saved filters (a slot source) --------------------------------------------
-- What matches is worked out at every build, so a filter follows the
-- libraries by itself; a finished scan replans every channel.
CREATE TABLE tv_filters (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name        TEXT NOT NULL UNIQUE CHECK (char_length(name) BETWEEN 1 AND 100),
    -- Empty: every library of films and series.
    library_ids UUID[] NOT NULL DEFAULT '{}',
    item_types  TEXT[] NOT NULL DEFAULT '{movie,episode}',
    -- Any of them (case does not matter); empty: no condition.
    genres      TEXT[] NOT NULL DEFAULT '{}',
    tags        TEXT[] NOT NULL DEFAULT '{}',
    year_from   INTEGER CHECK (year_from BETWEEN 1800 AND 2200),
    year_to     INTEGER CHECK (year_to BETWEEN 1800 AND 2200),
    min_rating  DOUBLE PRECISION CHECK (min_rating BETWEEN 0 AND 10),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT tv_filters_years CHECK (year_from IS NULL OR year_to IS NULL OR year_from <= year_to),
    CONSTRAINT tv_filters_types CHECK (item_types <@ ARRAY['movie', 'episode'] AND cardinality(item_types) > 0)
);

-- 4. Slots: breaks inside programmes, every N-th, the filter source ----------
ALTER TABLE tv_slots
    ADD COLUMN mid_mode          TEXT NOT NULL DEFAULT 'none' CHECK (mid_mode IN ('none', 'interval', 'chapters')),
    ADD COLUMN mid_every_minutes INTEGER CHECK (mid_every_minutes BETWEEN 5 AND 240),
    ADD COLUMN post_every        INTEGER NOT NULL DEFAULT 1 CHECK (post_every BETWEEN 1 AND 20),
    ADD CONSTRAINT tv_slots_mid_fields CHECK (mid_mode <> 'interval' OR mid_every_minutes IS NOT NULL);
ALTER TABLE tv_slots DROP CONSTRAINT tv_slots_source_kind_check;
ALTER TABLE tv_slots ADD CONSTRAINT tv_slots_source_kind_check
    CHECK (source_kind IN ('library', 'series', 'movie', 'collection', 'filter'));

-- 5. The timeline: generated cards and idents ---------------------------------
ALTER TABLE tv_playout_items DROP CONSTRAINT tv_playout_items_kind_check;
ALTER TABLE tv_playout_items ADD CONSTRAINT tv_playout_items_kind_check
    CHECK (kind IN ('content', 'pre', 'mid', 'post', 'tail', 'pad', 'next', 'ident'));

-- 6. Channels: the "Coming up" card and the station ident ---------------------
ALTER TABLE tv_channels
    -- 0: no card.
    ADD COLUMN next_up_seconds     INTEGER NOT NULL DEFAULT 0 CHECK (next_up_seconds BETWEEN 0 AND 30),
    -- `{title}` and `{subtitle}` are replaced.
    ADD COLUMN next_up_template    TEXT NOT NULL DEFAULT 'Zaraz: {title}' CHECK (char_length(next_up_template) BETWEEN 1 AND 120),
    ADD COLUMN next_up_background  TEXT NOT NULL DEFAULT '#14110A' CHECK (next_up_background ~ '^#[0-9A-Fa-f]{6}$'),
    ADD COLUMN next_up_color       TEXT NOT NULL DEFAULT '#CCA04D' CHECK (next_up_color ~ '^#[0-9A-Fa-f]{6}$'),
    -- A filler file played (muted, looped) under the text instead of the colour.
    ADD COLUMN next_up_video_id    UUID REFERENCES tv_filler_files(id) ON DELETE SET NULL,
    ADD COLUMN ident_preset_id     UUID REFERENCES tv_filler_presets(id) ON DELETE SET NULL,
    ADD COLUMN ident_every_minutes INTEGER NOT NULL DEFAULT 60 CHECK (ident_every_minutes BETWEEN 5 AND 720);
