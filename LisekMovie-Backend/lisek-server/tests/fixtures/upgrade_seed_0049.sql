-- Faza 49 (RES-003): the modules `upgrade_seed_0041.sql` leaves empty, as a
-- server with schema 0049 (Faza 45) kept them. Applied after the 0041 seed was
-- migrated to 0049, so that every table has a row. Columns that may be NULL
-- mostly are: this is what old rows look like, and what broke pages before.
-- Ids of this file start with 49.
-- Accounts: …01 administrator, …02 ordinary, …04 to …06 players.
INSERT INTO collections (id, provider, provider_id, name) VALUES ('49000000-0000-4000-8000-000000000001', 'tmdb', '49', 'Kolekcja z bazy');
INSERT INTO collection_items (collection_id, media_item_id) VALUES ('49000000-0000-4000-8000-000000000001', '00000000-0000-4000-8000-0000000000b1');
INSERT INTO people (id, name, tmdb_id) VALUES ('49000000-0000-4000-8000-000000000002', 'Aktorka', 4949);
INSERT INTO media_people (media_item_id, person_id, role) VALUES ('00000000-0000-4000-8000-0000000000b1', '49000000-0000-4000-8000-000000000002', 'Actor');
INSERT INTO media_streams (media_item_id, stream_index, stream_type) VALUES
    ('00000000-0000-4000-8000-0000000000b1', 0, 'video'), ('00000000-0000-4000-8000-0000000000b1', 1, 'audio'),
    ('00000000-0000-4000-8000-0000000000b1', 2, 'subtitle'), ('00000000-0000-4000-8000-0000000000b1', 3, 'attachment');
INSERT INTO media_chapters (media_item_id, chapter_index, start_seconds) VALUES ('00000000-0000-4000-8000-0000000000b1', 0, 0);
INSERT INTO media_keyframes (media_item_id, keyframes) VALUES ('00000000-0000-4000-8000-0000000000b1', '{0, 4, 8}');
INSERT INTO media_trickplay (item_id, status) VALUES ('00000000-0000-4000-8000-0000000000b1', 'failed'), ('00000000-0000-4000-8000-0000000000b4', 'ready');
INSERT INTO library_provider_config (library_id, item_type, provider_order) VALUES ('00000000-0000-4000-8000-0000000000a1', 'movie', '{tmdb}');
INSERT INTO scan_jobs (id, library_id, status, phase) VALUES
    ('49000000-0000-4000-8000-000000000003', '00000000-0000-4000-8000-0000000000a1', 'completed', 'done'),
    ('49000000-0000-4000-8000-000000000004', '00000000-0000-4000-8000-0000000000a2', 'failed', 'walking');
-- Audiobook, e-book, music.
INSERT INTO audiobook_files (id, book_id, position, file_path) VALUES ('49000000-0000-4000-8000-000000000005', '00000000-0000-4000-8000-0000000000e1', 0, '/media/audiobooki/Ksiazka/01.mp3');
INSERT INTO audiobook_chapters (book_id, chapter_index, title, start_seconds) VALUES ('00000000-0000-4000-8000-0000000000e1', 0, '1', 0);
INSERT INTO audiobook_bookmarks (id, user_id, book_id, position_seconds) VALUES ('49000000-0000-4000-8000-000000000006', '00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000e1', 5);
INSERT INTO ebook_files (id, ebook_id, file_path, format) VALUES ('49000000-0000-4000-8000-000000000007', '00000000-0000-4000-8000-0000000000e2', '/media/ebooki/Ksiazka.epub', 'epub');
INSERT INTO ebook_annotations (id, user_id, ebook_id, kind, locator) VALUES ('49000000-0000-4000-8000-000000000008', '00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000e2', 'bookmark', 'epubcfi(/6/2)');
INSERT INTO music_playlists (id, user_id, name) VALUES ('49000000-0000-4000-8000-000000000009', '00000000-0000-4000-8000-000000000002', 'Stara'), ('49000000-0000-4000-8000-00000000000a', '00000000-0000-4000-8000-000000000001', 'Pusta');
INSERT INTO music_playlist_items (playlist_id, position, track_id) VALUES ('49000000-0000-4000-8000-000000000009', 0, '00000000-0000-4000-8000-0000000000d3');
-- Television: own channels (planned items, fillers, history, a filter) and IPTV.
INSERT INTO tv_channel_state (channel_id, last_error) VALUES ('00000000-0000-4000-8000-0000000000f1', 'stary błąd');
INSERT INTO tv_playout_items (channel_id, starts_at, ends_at, kind, media_item_id, out_ms, title) VALUES
    ('00000000-0000-4000-8000-0000000000f1', now() - interval '10 minutes', now() + interval '20 minutes', 'content', '00000000-0000-4000-8000-0000000000b1', 1800000, 'Film'),
    ('00000000-0000-4000-8000-0000000000f1', now() + interval '20 minutes', now() + interval '21 minutes', 'pad', NULL, 60000, '');
INSERT INTO tv_filler_folders (id, path) VALUES ('49000000-0000-4000-8000-00000000000b', '/media/przerywniki');
INSERT INTO tv_filler_files (id, folder_id, path, duration_ms) VALUES ('49000000-0000-4000-8000-00000000000c', '49000000-0000-4000-8000-00000000000b', '/media/przerywniki/1.mp4', 5000);
INSERT INTO tv_filler_problems (folder_id, path, reason) VALUES ('49000000-0000-4000-8000-00000000000b', '/media/przerywniki/zly.mp4', 'unreadable');
INSERT INTO tv_filler_presets (id, name, kind, mode, count) VALUES ('49000000-0000-4000-8000-00000000000d', 'Przed', 'pre', 'count', 1);
INSERT INTO tv_filters (id, name) VALUES ('49000000-0000-4000-8000-00000000000e', 'Wszystko');
INSERT INTO tv_channel_history (id, channel_id, summary, snapshot) VALUES ('49000000-0000-4000-8000-00000000000f', '00000000-0000-4000-8000-0000000000f1', 'Zmiana', '{}');
INSERT INTO libraries (id, name, library_type, root_paths) VALUES ('49000000-0000-4000-8000-0000000000a6', 'IPTV', 'live_tv', '{}');
INSERT INTO live_tv_sources (library_id, m3u_url) VALUES ('49000000-0000-4000-8000-0000000000a6', 'http://192.168.1.10/lista.m3u');
INSERT INTO live_channels (id, library_id, channel_key, name, stream_url, position) VALUES ('49000000-0000-4000-8000-000000000010', '49000000-0000-4000-8000-0000000000a6', 'k1', 'Kanał z listy', 'http://192.168.1.10/1.ts', 0);
INSERT INTO live_programs (channel_id, starts_at, ends_at, title) VALUES ('49000000-0000-4000-8000-000000000010', now() - interval '1 hour', now() + interval '1 hour', 'Audycja');
-- Games.
INSERT INTO game_achievements (user_id, achievement, source) VALUES ('00000000-0000-4000-8000-000000000004', 'oko_first', 'backfill');
INSERT INTO game_achievement_backfill (version) VALUES (1) ON CONFLICT DO NOTHING;
INSERT INTO game_achievement_config (scope) VALUES ('a:flappy_first');
INSERT INTO game_admin_log (action) VALUES ('settings');
INSERT INTO game_daily (day, idx, item_id, thumb, difficulty) VALUES (current_date, 0, '00000000-0000-4000-8000-0000000000b1', 1, 'normal');
INSERT INTO game_frame_scans (item_id, generated_at, frames) VALUES ('00000000-0000-4000-8000-0000000000b1', now(), 1);
INSERT INTO game_frames (item_id, thumb, quality, focus_x, focus_y) VALUES ('00000000-0000-4000-8000-0000000000b1', 1, 0.5, 0.5, 0.5);
INSERT INTO game_runs (id, token_hash, user_id, game_key, difficulty, mode, seed) VALUES
    ('49000000-0000-4000-8000-000000000011', 'stary-token-1', '00000000-0000-4000-8000-000000000004', 'lisie-oko', 'normal', 'classic', 1),
    ('49000000-0000-4000-8000-000000000012', 'stary-token-2', '00000000-0000-4000-8000-000000000002', 'flappy-fox', 'hard', 'daily', 2);
INSERT INTO game_frame_tokens (token_hash, run_id, round, step, expires_at) VALUES ('stary-kadr', '49000000-0000-4000-8000-000000000011', 0, 0, now() + interval '1 hour');
INSERT INTO game_guesses (run_id, user_id, round, title, difficulty, correct) VALUES ('49000000-0000-4000-8000-000000000011', '00000000-0000-4000-8000-000000000004', 0, 'Film', 'normal', true);
INSERT INTO game_stats_daily (day, game_key, difficulty, user_id) VALUES (current_date - 1, 'flappy-fox', 'normal', '00000000-0000-4000-8000-000000000004');
INSERT INTO game_user_settings (user_id) VALUES ('00000000-0000-4000-8000-000000000004');
-- Accounts, devices, sign-ins, reports.
INSERT INTO user_restrictions (user_id) VALUES ('00000000-0000-4000-8000-000000000002');
INSERT INTO refresh_tokens (token_hash, session_id, expires_at) SELECT 'stary-refresh', id, now() + interval '30 days' FROM sessions LIMIT 1;
INSERT INTO device_codes (id, device_code_hash, user_code, expires_at) VALUES ('49000000-0000-4000-8000-000000000013', 'stary-kod', 'ABCD-EFGH', now() + interval '10 minutes');
INSERT INTO login_lockouts (key) VALUES ('stary-klucz');
INSERT INTO login_events (success, username, reason) VALUES (false, 'ktoś', NULL), (false, 'ktoś', 'account_locked');
INSERT INTO bug_reports (id, description, server_version) VALUES ('49000000-0000-4000-8000-000000000014', 'Nie działa', '1.0.0');
-- Panel, statistics, hardware, webhooks.
INSERT INTO admin_audit (admin_name, action) VALUES ('Usunięty admin', 'login');
INSERT INTO admin_dashboard_settings (user_id) VALUES ('00000000-0000-4000-8000-000000000001');
INSERT INTO hardware_autodetect (id) VALUES (true) ON CONFLICT DO NOTHING;
INSERT INTO stats_hourly (bucket, user_id, library_key, kind, platform, device_type, browser, play_method, seconds, sessions, plays, completed)
    VALUES (date_trunc('hour', now() - interval '3 hours'), '00000000-0000-4000-8000-000000000002', '00000000-0000-4000-8000-0000000000a1', 'movie', '', '', '', '', 60, 1, 1, 0);
INSERT INTO stats_saved_views (id, user_id, name, query) VALUES ('49000000-0000-4000-8000-000000000015', '00000000-0000-4000-8000-000000000001', 'Widok', 'range=7d');
INSERT INTO stats_server_samples (at) VALUES (now() - interval '5 minutes');
INSERT INTO transcode_kills (session_id, item_id, user_id, reason) SELECT id, item_id, user_id, 'x' FROM playback_sessions LIMIT 1;
INSERT INTO webhook_endpoints (id, name, url, destination_type) VALUES ('49000000-0000-4000-8000-000000000016', 'Stary', 'https://example.invalid/hook', 'generic_json');
INSERT INTO webhook_deliveries (id, endpoint_id, event_type, payload, status) VALUES ('49000000-0000-4000-8000-000000000017', '49000000-0000-4000-8000-000000000016', 'playback.started', '{}', 'failed');
INSERT INTO webhook_delivery_attempts (delivery_id) VALUES ('49000000-0000-4000-8000-000000000017');
