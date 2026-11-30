-- Faza 28: an optional subtitle under a library's name ("Filmy" / "Anime")
-- and whether the side navigation shows it. Empty for every existing
-- library, so nothing changes until an administrator sets one.
ALTER TABLE libraries
    ADD COLUMN subtitle        TEXT CHECK (subtitle IS NULL OR char_length(subtitle) BETWEEN 1 AND 80),
    ADD COLUMN subtitle_in_nav BOOLEAN NOT NULL DEFAULT true;
