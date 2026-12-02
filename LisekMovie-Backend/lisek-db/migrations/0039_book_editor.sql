-- Faza 33: the administrator edits audiobooks and e-books like films.
--
-- 1. More fields: audiobooks get language, publisher and ISBN/ASIN;
--    e-books a genre. `scanned` keeps what the last scan read from the
--    files for every editable field (and an audiobook's chapters under
--    "_chapters"), so "Przywróć z pliku" can bring a field back at once.
--    Existing books start with an empty `scanned`: the next scan fills it.
-- 2. Covers chosen by hand (uploaded, from a link, from the folder or a
--    picture inside a file) are kept apart from the automatic one: the
--    custom one wins while it is there, deleting it brings the automatic
--    one back. A scan never touches them.
-- 3. Audiobook chapters edited by hand (`chapters_locked`) are kept by
--    later scans.
-- 4. E-books: the format opened first (`default_file_id`), and files
--    placed in a book by hand (merge / split) stay there across scans
--    (`ebook_files.pinned_ebook_id`).
ALTER TABLE audiobooks
    ADD COLUMN language          TEXT CHECK (language IS NULL OR char_length(language) <= 35),
    ADD COLUMN publisher         TEXT CHECK (publisher IS NULL OR char_length(publisher) <= 300),
    ADD COLUMN isbn              TEXT CHECK (isbn IS NULL OR char_length(isbn) <= 40),
    ADD COLUMN scanned           JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN cover_custom      BYTEA,
    ADD COLUMN cover_custom_type TEXT,
    ADD COLUMN chapters_locked   BOOLEAN NOT NULL DEFAULT false;

ALTER TABLE ebooks
    ADD COLUMN genre             TEXT CHECK (genre IS NULL OR char_length(genre) <= 100),
    ADD COLUMN scanned           JSONB NOT NULL DEFAULT '{}'::jsonb,
    ADD COLUMN cover_custom      BYTEA,
    ADD COLUMN cover_custom_type TEXT,
    ADD COLUMN default_file_id   UUID REFERENCES ebook_files(id) ON DELETE SET NULL;

ALTER TABLE ebook_files
    ADD COLUMN pinned_ebook_id UUID REFERENCES ebooks(id) ON DELETE SET NULL;
