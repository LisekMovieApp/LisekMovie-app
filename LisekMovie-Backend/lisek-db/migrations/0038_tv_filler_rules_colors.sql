-- Faza 33: station idents (and every other filler) per programme kind,
-- and sets with a colour of their own.
--
-- 1. Sets: colour (#RRGGBB), icon (an emoji), description, what kind of
--    programme they are for (a label for grouping and the editor; the
--    rules decide what plays), an order in the list, and a new pick mode
--    `sequential`. Existing sets keep everything; their colour stays empty
--    (the panel shows the default colour of their position).
--    The engine now draws a set's files ONLY from its folders and single
--    files; its categories narrow the folders' files. Categories alone
--    (no folders, no files) still mean "every folder of that category".
--    Before, folders, categories and files were added up, so two ident
--    sets with one folder each both drew from every ident file.
ALTER TABLE tv_filler_presets
    ADD COLUMN color        TEXT CHECK (color IS NULL OR color ~ '^#[0-9a-fA-F]{6}$'),
    ADD COLUMN icon         TEXT CHECK (icon IS NULL OR char_length(icon) BETWEEN 1 AND 8),
    ADD COLUMN description  TEXT CHECK (description IS NULL OR char_length(description) <= 300),
    ADD COLUMN content_kind TEXT NOT NULL DEFAULT 'all' CHECK (content_kind IN ('all', 'movie', 'episode', 'concert')),
    ADD COLUMN sort_order   INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tv_filler_presets DROP CONSTRAINT tv_filler_presets_pick_check;
ALTER TABLE tv_filler_presets ADD CONSTRAINT tv_filler_presets_pick_check CHECK (pick IN ('shuffle', 'weighted', 'sequential'));

-- 2. Slots: filler rules by programme kind (JSON, see lisek_tv::FillerRule).
--    Empty for every existing slot: its plain filler fields keep working
--    as "for everything", exactly as before.
ALTER TABLE tv_slots
    ADD COLUMN filler_rules JSONB NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(filler_rules) = 'array');

-- 3. Channels: station idents by programme kind (position "ident").
ALTER TABLE tv_channels
    ADD COLUMN ident_rules JSONB NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(ident_rules) = 'array');

-- 4. The timeline remembers which set a filler entry came from (its colour
--    in the panel). No foreign key: a deleted set leaves the past as it was.
ALTER TABLE tv_playout_items ADD COLUMN preset_id UUID;

-- Every channel is planned again with the corrected draws.
UPDATE tv_channel_state SET dirty = true;
