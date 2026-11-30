-- Faza 27: the channel's logo on screen (watermark).
--
-- Drawn over programmes only (films and episodes), never over ads,
-- bumpers, trailers or the slate. Sizes are percentages of the picture
-- width, so the logo looks the same whatever the material or quality.
-- Off by default: existing channels look exactly as before.
ALTER TABLE tv_channels
    ADD COLUMN wm_enabled      BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN wm_corner       TEXT NOT NULL DEFAULT 'top_right'
        CHECK (wm_corner IN ('top_left', 'top_right', 'bottom_left', 'bottom_right')),
    -- Distance from both edges of the corner, % of the picture width.
    ADD COLUMN wm_margin_pct   DOUBLE PRECISION NOT NULL DEFAULT 3 CHECK (wm_margin_pct BETWEEN 0 AND 20),
    -- Width of the logo, % of the picture width (height keeps the aspect).
    ADD COLUMN wm_size_pct     DOUBLE PRECISION NOT NULL DEFAULT 12 CHECK (wm_size_pct BETWEEN 2 AND 40),
    ADD COLUMN wm_opacity      DOUBLE PRECISION NOT NULL DEFAULT 0.8 CHECK (wm_opacity BETWEEN 0.05 AND 1),
    -- Appears this long after the programme starts...
    ADD COLUMN wm_delay_s      INTEGER NOT NULL DEFAULT 0 CHECK (wm_delay_s BETWEEN 0 AND 600),
    -- ...and disappears this long before it ends (0: stays to the end).
    ADD COLUMN wm_hide_end_s   INTEGER NOT NULL DEFAULT 0 CHECK (wm_hide_end_s BETWEEN 0 AND 600),
    -- Fade in/out length (0: no fade).
    ADD COLUMN wm_fade_s       DOUBLE PRECISION NOT NULL DEFAULT 1 CHECK (wm_fade_s BETWEEN 0 AND 10);
