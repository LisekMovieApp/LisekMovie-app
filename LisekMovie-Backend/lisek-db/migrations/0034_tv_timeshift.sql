-- Faza 27: a time-shifted channel ("+1h"), the cheap kind of mirror: it
-- has no timeline of its own and plays another channel's timeline
-- `timeshift_minutes` later. Its own settings (logo on screen, quality,
-- number, name) still apply. A source cannot itself be shifted.
ALTER TABLE tv_channels
    ADD COLUMN timeshift_of      UUID REFERENCES tv_channels(id) ON DELETE SET NULL,
    ADD COLUMN timeshift_minutes INTEGER NOT NULL DEFAULT 60 CHECK (timeshift_minutes BETWEEN 5 AND 1440),
    ADD CONSTRAINT tv_channels_not_self CHECK (timeshift_of IS NULL OR timeshift_of <> id);
