-- Faza 42: a database as an older server left it (schema up to migration
-- 0041, Faza 37), with the kind of data real installations have: Faza 8
-- concept scores (no difficulty, no mode, no facts of the run), sessions,
-- watch progress, TV, statistics, music, books, API keys and devices.
-- `upgrade_tests.rs` applies it, migrates to the newest version and walks
-- every GET endpoint as several accounts: none may answer 5xx.
-- Fixed ids, so the test can use them in paths.

INSERT INTO users (id, username, password_hash, is_admin) VALUES
    ('00000000-0000-4000-8000-000000000001', 'admin', 'x', true),
    ('00000000-0000-4000-8000-000000000002', 'zwykly', 'x', false),
    ('00000000-0000-4000-8000-000000000003', 'nowy', 'x', false),
    ('00000000-0000-4000-8000-000000000004', 'gracz8', 'x', false),
    ('00000000-0000-4000-8000-000000000005', 'pelny', 'x', false),
    ('00000000-0000-4000-8000-000000000006', 'czesciowy', 'x', false);

-- Libraries of every type.
INSERT INTO libraries (id, name, library_type, root_paths) VALUES
    ('00000000-0000-4000-8000-0000000000a1', 'Filmy', 'movies', ARRAY['/media/filmy']),
    ('00000000-0000-4000-8000-0000000000a2', 'Seriale', 'tv_shows', ARRAY['/media/seriale']),
    ('00000000-0000-4000-8000-0000000000a3', 'Muzyka', 'music', ARRAY['/media/muzyka']),
    ('00000000-0000-4000-8000-0000000000a4', 'Audiobooki', 'audiobooks', ARRAY['/media/audiobooki']),
    ('00000000-0000-4000-8000-0000000000a5', 'Książki', 'ebooks', ARRAY['/media/ksiazki']),
    ('00000000-0000-4000-8000-0000000000a6', 'Koncerty', 'concerts', ARRAY['/media/koncerty']);

-- Films: one with metadata, one without (never enriched), one concert.
INSERT INTO media_items (id, library_id, item_type, title, file_path, metadata) VALUES
    ('00000000-0000-4000-8000-0000000000b1', '00000000-0000-4000-8000-0000000000a1', 'movie', 'Test Movie', '/media/filmy/Test Movie (2024).mp4',
     '{"year": 2024, "overview": "Opis", "genres": ["Dramat"], "runtime_minutes": 100}'),
    ('00000000-0000-4000-8000-0000000000b2', '00000000-0000-4000-8000-0000000000a1', 'movie', 'Bez metadanych', '/media/filmy/Bez metadanych.mkv', DEFAULT),
    ('00000000-0000-4000-8000-0000000000b3', '00000000-0000-4000-8000-0000000000a6', 'concert', 'Koncert', '/media/koncerty/Koncert.mkv', DEFAULT),
    ('00000000-0000-4000-8000-0000000000b4', '00000000-0000-4000-8000-0000000000a2', 'episode', 'Pilot', '/media/seriale/Serial/S01E01.mkv', DEFAULT);

-- A series with a season and an episode.
INSERT INTO series (id, library_id, title) VALUES ('00000000-0000-4000-8000-0000000000c1', '00000000-0000-4000-8000-0000000000a2', 'Serial');
INSERT INTO seasons (id, series_id, season_number) VALUES ('00000000-0000-4000-8000-0000000000c2', '00000000-0000-4000-8000-0000000000c1', 1);
INSERT INTO episodes (media_item_id, series_id, season_id, season_number, episode_number, created_at) VALUES
    ('00000000-0000-4000-8000-0000000000b4', '00000000-0000-4000-8000-0000000000c1', '00000000-0000-4000-8000-0000000000c2', 1, 1, now() - interval '30 days');

-- Watch progress: one film half watched, one row with nothing but the keys.
INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds) VALUES
    ('00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000b1', 1800, 6000);
INSERT INTO user_media_state (user_id, item_id) VALUES
    ('00000000-0000-4000-8000-000000000001', '00000000-0000-4000-8000-0000000000b4');

-- Music, an audiobook and an e-book with progress.
INSERT INTO music_artists (id, library_id, name, folded) VALUES ('00000000-0000-4000-8000-0000000000d1', '00000000-0000-4000-8000-0000000000a3', 'Artysta', 'artysta');
INSERT INTO music_albums (id, library_id, artist_id, title, folded) VALUES ('00000000-0000-4000-8000-0000000000d2', '00000000-0000-4000-8000-0000000000a3', '00000000-0000-4000-8000-0000000000d1', 'Album', 'album');
INSERT INTO music_tracks (id, library_id, album_id, artist_id, title, folded, file_path) VALUES
    ('00000000-0000-4000-8000-0000000000d3', '00000000-0000-4000-8000-0000000000a3', '00000000-0000-4000-8000-0000000000d2', '00000000-0000-4000-8000-0000000000d1', 'Utwór', 'utwor', '/media/muzyka/a.flac');
INSERT INTO music_likes (user_id, track_id) VALUES ('00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000d3');
INSERT INTO audiobooks (id, library_id, source_path, title) VALUES ('00000000-0000-4000-8000-0000000000e1', '00000000-0000-4000-8000-0000000000a4', '/media/audiobooki/Ksiazka', 'Audiobook');
INSERT INTO audiobook_progress (user_id, book_id) VALUES ('00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000e1');
INSERT INTO ebooks (id, library_id, book_key, title) VALUES ('00000000-0000-4000-8000-0000000000e2', '00000000-0000-4000-8000-0000000000a5', 'ksiazka', 'E-book');
INSERT INTO ebook_progress (user_id, ebook_id) VALUES ('00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000e2');

-- A TV channel with a schedule and one slot, never planned.
INSERT INTO tv_channels (id, number, name) VALUES ('00000000-0000-4000-8000-0000000000f1', '1', 'Kanał');
INSERT INTO tv_schedules (id, channel_id, name) VALUES ('00000000-0000-4000-8000-0000000000f2', '00000000-0000-4000-8000-0000000000f1', 'Domyślna');
INSERT INTO tv_slots (channel_id, position, source_kind, source_id, schedule_id) VALUES
    ('00000000-0000-4000-8000-0000000000f1', 0, 'library', '00000000-0000-4000-8000-0000000000a1', '00000000-0000-4000-8000-0000000000f2');

-- Statistics of past days.
INSERT INTO stats_daily (day, user_id, library_key, kind, platform, device_type, browser, play_method, seconds, sessions, plays, completed, last_at) VALUES
    (current_date - 3, '00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000a1', 'movie', 'web', 'desktop', 'chrome', 'direct', 1800, 1, 1, 0, now() - interval '3 days');
INSERT INTO stats_daily_items (day, user_id, library_key, kind, subject_id, group_id, seconds, sessions, plays, completed, abandoned, last_at) VALUES
    (current_date - 3, '00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000a1', 'movie', '00000000-0000-4000-8000-0000000000b1', '00000000-0000-4000-8000-0000000000b1', 1800, 1, 1, 0, 0, now() - interval '3 days');

-- An API key, a device, old sessions.
INSERT INTO api_keys (name, token_hash) VALUES ('stary klucz', 'hash-of-an-old-key');
INSERT INTO devices (user_id, device_key) VALUES ('00000000-0000-4000-8000-000000000002', 'android-1');
INSERT INTO sessions (user_id, token_hash, expires_at) VALUES
    ('00000000-0000-4000-8000-000000000002', 'old-session-1', now() + interval '10 days'),
    ('00000000-0000-4000-8000-000000000001', 'old-session-2', now() - interval '1 day');

-- Faza 8 concept scores: no difficulty, no mode, no facts of the run. Migration
-- 0042 makes them unverified Flappy Fox scores on "normal" with meta = '{}'.
INSERT INTO game_scores (game_key, user_id, score, achieved_at) VALUES
    ('flappy-bird', '00000000-0000-4000-8000-000000000004', 12, now() - interval '200 days'),
    ('flappy-bird', '00000000-0000-4000-8000-000000000004', 31, now() - interval '199 days'),
    ('flappy-bird', '00000000-0000-4000-8000-000000000005', 7, now() - interval '150 days'),
    ('flappy-bird', '00000000-0000-4000-8000-000000000006', 3, now() - interval '100 days');

-- Finished playback and listening sessions (statistics read them), one left
-- open, a TV minute, logins, and statistics of a library deleted since.
INSERT INTO playback_sessions (user_id, item_id, auth_token_hash, ticket_hash, started_at, ended_at, watched_seconds) VALUES
    ('00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000b1', 'a1', 't1', now() - interval '3 days', now() - interval '3 days' + interval '30 minutes', 1800),
    ('00000000-0000-4000-8000-000000000001', '00000000-0000-4000-8000-0000000000b4', 'a2', 't2', now() - interval '1 hour', NULL, 60);
INSERT INTO activity_sessions (id, user_id, kind, subject_id) VALUES
    ('00000000-0000-4000-8000-0000000000ab', '00000000-0000-4000-8000-000000000002', 'music', '00000000-0000-4000-8000-0000000000d3'),
    ('00000000-0000-4000-8000-0000000000ac', '00000000-0000-4000-8000-000000000002', 'tv', '00000000-0000-4000-8000-0000000000f1');
INSERT INTO tv_watch_minutes (session_id, minute, user_id, kind, channel_id) VALUES
    ('00000000-0000-4000-8000-0000000000ac', date_trunc('minute', now() - interval '2 days'), '00000000-0000-4000-8000-000000000002', 'tv', '00000000-0000-4000-8000-0000000000f1');
INSERT INTO login_events (success, user_id, username) VALUES
    (true, '00000000-0000-4000-8000-000000000002', 'zwykly'),
    (false, NULL, 'ktos');
INSERT INTO stats_daily (day, user_id, library_key, kind, platform, device_type, browser, play_method, seconds, sessions, plays, completed, last_at) VALUES
    (current_date - 5, '00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000aa', 'movie', 'android', 'phone', '', 'transcode', 600, 1, 1, 1, now() - interval '5 days');
