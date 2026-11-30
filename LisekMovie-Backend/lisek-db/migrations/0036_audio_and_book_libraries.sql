-- Faza 28: music, audiobook and e-book libraries.
--
-- Each of these library types has its own tables (a track, an album, a
-- book with chapters or a book in several formats is not a video item).
-- Every table hangs off `libraries` with ON DELETE CASCADE, so removing a
-- library removes everything it scanned; per-user tables hang off `users`
-- the same way.

-- Case and diacritic insensitive text, the SQL twin of
-- `lisek_db::text::fold` (Polish letters plus the common Latin accents).
CREATE OR REPLACE FUNCTION lisek_fold(value TEXT) RETURNS TEXT
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT translate(lower(coalesce(value, '')),
        'ąćęłńóśźżáàâäãåéèêëíìîïñòôöõúùûüýÿçčďěňřšťůžø',
        'acelnoszzaaaaaaeeeeiiiinoooouuuuyyccdenrstuzo')
$$;

-- Music ----------------------------------------------------------------

CREATE TABLE music_artists (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    library_id UUID NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    folded TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (library_id, folded)
);

CREATE TABLE music_albums (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    library_id UUID NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    -- The album artist ("Various Artists" for a compilation).
    artist_id UUID NOT NULL REFERENCES music_artists(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    folded TEXT NOT NULL,
    year INT,
    genre TEXT,
    compilation BOOLEAN NOT NULL DEFAULT false,
    -- A picture file in the album's folder, or a track whose embedded
    -- picture is the cover (`cover_embedded`).
    cover_path TEXT,
    cover_embedded BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (library_id, artist_id, folded)
);

CREATE TABLE music_tracks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    library_id UUID NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    album_id UUID NOT NULL REFERENCES music_albums(id) ON DELETE CASCADE,
    artist_id UUID NOT NULL REFERENCES music_artists(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    folded TEXT NOT NULL,
    track_number INT,
    disc_number INT NOT NULL DEFAULT 1,
    year INT,
    genre TEXT,
    duration_seconds DOUBLE PRECISION,
    codec TEXT,
    bitrate_kbps INT,
    sample_rate INT,
    channels INT,
    file_path TEXT NOT NULL UNIQUE,
    file_size BIGINT,
    file_mtime BIGINT,
    -- The tags as read, so a rescan regroups unchanged files without
    -- running ffprobe again.
    tags JSONB NOT NULL DEFAULT '{}'::jsonb,
    lyrics TEXT,
    lyrics_path TEXT,
    has_picture BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX music_tracks_album ON music_tracks (album_id, disc_number, track_number);
CREATE INDEX music_tracks_artist ON music_tracks (artist_id);
CREATE INDEX music_tracks_library ON music_tracks (library_id, created_at DESC);

CREATE TABLE music_playlists (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX music_playlists_user ON music_playlists (user_id);

CREATE TABLE music_playlist_items (
    playlist_id UUID NOT NULL REFERENCES music_playlists(id) ON DELETE CASCADE,
    position INT NOT NULL,
    track_id UUID NOT NULL REFERENCES music_tracks(id) ON DELETE CASCADE,
    PRIMARY KEY (playlist_id, position)
);

CREATE TABLE music_likes (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    track_id UUID NOT NULL REFERENCES music_tracks(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, track_id)
);

-- Audiobooks -------------------------------------------------------------

CREATE TABLE audiobooks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    library_id UUID NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    -- A book is a folder of files, or one file (an m4b) on its own.
    source_path TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    author TEXT,
    narrator TEXT,
    series TEXT,
    series_index DOUBLE PRECISION,
    year INT,
    description TEXT,
    genre TEXT,
    cover_path TEXT,
    cover_embedded BOOLEAN NOT NULL DEFAULT false,
    duration_seconds DOUBLE PRECISION NOT NULL DEFAULT 0,
    -- Fields edited by hand, kept by later scans.
    locked_fields TEXT[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX audiobooks_library ON audiobooks (library_id, created_at DESC);

CREATE TABLE audiobook_files (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    book_id UUID NOT NULL REFERENCES audiobooks(id) ON DELETE CASCADE,
    position INT NOT NULL,
    file_path TEXT NOT NULL UNIQUE,
    -- Where this file starts in the whole book.
    offset_seconds DOUBLE PRECISION NOT NULL DEFAULT 0,
    duration_seconds DOUBLE PRECISION NOT NULL DEFAULT 0,
    codec TEXT,
    file_size BIGINT,
    file_mtime BIGINT,
    tags JSONB NOT NULL DEFAULT '{}'::jsonb,
    has_picture BOOLEAN NOT NULL DEFAULT false
);
CREATE INDEX audiobook_files_book ON audiobook_files (book_id, position);

CREATE TABLE audiobook_chapters (
    book_id UUID NOT NULL REFERENCES audiobooks(id) ON DELETE CASCADE,
    chapter_index INT NOT NULL,
    title TEXT NOT NULL,
    -- In book time (across files).
    start_seconds DOUBLE PRECISION NOT NULL,
    PRIMARY KEY (book_id, chapter_index)
);

CREATE TABLE audiobook_progress (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    book_id UUID NOT NULL REFERENCES audiobooks(id) ON DELETE CASCADE,
    position_seconds DOUBLE PRECISION NOT NULL DEFAULT 0 CHECK (position_seconds >= 0),
    finished BOOLEAN NOT NULL DEFAULT false,
    speed REAL NOT NULL DEFAULT 1 CHECK (speed BETWEEN 0.5 AND 3),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, book_id)
);
CREATE INDEX audiobook_progress_recent ON audiobook_progress (user_id, updated_at DESC);

CREATE TABLE audiobook_bookmarks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    book_id UUID NOT NULL REFERENCES audiobooks(id) ON DELETE CASCADE,
    position_seconds DOUBLE PRECISION NOT NULL CHECK (position_seconds >= 0),
    note TEXT CHECK (note IS NULL OR char_length(note) <= 2000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX audiobook_bookmarks_user ON audiobook_bookmarks (user_id, book_id, position_seconds);

-- E-books ----------------------------------------------------------------

CREATE TABLE ebooks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    library_id UUID NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    -- Folded "author|title" (or the folder): the files of one book in
    -- several formats share it.
    book_key TEXT NOT NULL,
    title TEXT NOT NULL,
    author TEXT,
    series TEXT,
    series_index DOUBLE PRECISION,
    year INT,
    language TEXT,
    publisher TEXT,
    description TEXT,
    -- A small cover picture taken from the book itself (at most 2 MiB).
    cover BYTEA,
    cover_type TEXT,
    isbn TEXT,
    -- A comic read right to left (manga, ComicInfo `Manga`).
    right_to_left BOOLEAN NOT NULL DEFAULT false,
    locked_fields TEXT[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (library_id, book_key)
);

CREATE TABLE ebook_files (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    ebook_id UUID NOT NULL REFERENCES ebooks(id) ON DELETE CASCADE,
    file_path TEXT NOT NULL UNIQUE,
    format TEXT NOT NULL,
    file_size BIGINT,
    file_mtime BIGINT,
    -- Pages of a comic or PDF when known.
    page_count INT
);
CREATE INDEX ebook_files_book ON ebook_files (ebook_id);

CREATE TABLE ebook_progress (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    ebook_id UUID NOT NULL REFERENCES ebooks(id) ON DELETE CASCADE,
    file_id UUID REFERENCES ebook_files(id) ON DELETE SET NULL,
    -- Reader specific: an EPUB CFI, a page number, a scroll fraction.
    locator TEXT NOT NULL DEFAULT '' CHECK (char_length(locator) <= 2000),
    fraction REAL NOT NULL DEFAULT 0 CHECK (fraction BETWEEN 0 AND 1),
    finished BOOLEAN NOT NULL DEFAULT false,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, ebook_id)
);
CREATE INDEX ebook_progress_recent ON ebook_progress (user_id, updated_at DESC);

CREATE TABLE ebook_annotations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    ebook_id UUID NOT NULL REFERENCES ebooks(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('bookmark', 'highlight', 'note')),
    locator TEXT NOT NULL CHECK (char_length(locator) BETWEEN 1 AND 2000),
    quote TEXT CHECK (quote IS NULL OR char_length(quote) <= 4000),
    note TEXT CHECK (note IS NULL OR char_length(note) <= 4000),
    color TEXT CHECK (color IS NULL OR color IN ('yellow', 'green', 'blue', 'pink')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX ebook_annotations_user ON ebook_annotations (user_id, ebook_id);
