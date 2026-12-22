-- Faza 49 (SEC-017): who may watch an own TV channel. Besides these two
-- settings a channel is shown only to accounts that may see everything it
-- plays (`tv::visible_channels`).
ALTER TABLE tv_channels
    -- NULL: every account; else only these (administrators always).
    ADD COLUMN allowed_users UUID[],
    -- The channel's own age rating: hidden from accounts with a lower limit.
    ADD COLUMN min_age INTEGER CHECK (min_age BETWEEN 0 AND 21);

-- Live TV (IPTV) channels carry no ratings: hidden from accounts with an
-- age limit unless an administrator says otherwise.
ALTER TABLE server_settings ADD COLUMN livetv_hide_age_limited BOOLEAN NOT NULL DEFAULT true;
