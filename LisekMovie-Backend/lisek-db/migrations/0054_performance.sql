-- Faza 49 (PERF-001, PERF-005): indexes and a small table, from the
-- measurements of the Faza 48 audit.

-- The next films for thumbnails, newest first (`trickplay_candidates`):
-- was a full scan with a sort on disk for every batch.
CREATE INDEX media_items_trickplay_order_idx ON media_items (created_at DESC, id)
    WHERE item_type IN ('movie', 'episode') AND probed_at IS NOT NULL AND probe_error IS NULL;

-- Foreign keys without an index: removing the parent (a device, a track, a
-- slot, an account, a book) read the whole child table. The other columns the
-- audit lists point at rows nobody deletes, or sit in tables of a few rows.
CREATE INDEX playback_sessions_device_ref_idx ON playback_sessions (device_ref) WHERE device_ref IS NOT NULL;
CREATE INDEX activity_sessions_device_ref_idx ON activity_sessions (device_ref) WHERE device_ref IS NOT NULL;
CREATE INDEX login_events_device_ref_idx ON login_events (device_ref) WHERE device_ref IS NOT NULL;
CREATE INDEX stats_daily_user_idx ON stats_daily (user_id);
CREATE INDEX stats_daily_items_user_idx ON stats_daily_items (user_id);
CREATE INDEX tv_watch_minutes_user_idx ON tv_watch_minutes (user_id);
CREATE INDEX music_albums_artist_idx ON music_albums (artist_id);
CREATE INDEX music_playlist_items_track_idx ON music_playlist_items (track_id);
CREATE INDEX music_likes_track_idx ON music_likes (track_id);
CREATE INDEX audiobook_progress_book_idx ON audiobook_progress (book_id);
CREATE INDEX audiobook_bookmarks_book_idx ON audiobook_bookmarks (book_id);
CREATE INDEX ebook_progress_ebook_idx ON ebook_progress (ebook_id);
CREATE INDEX ebook_annotations_ebook_idx ON ebook_annotations (ebook_id);
CREATE INDEX tv_slots_channel_idx ON tv_slots (channel_id);
CREATE INDEX tv_playout_items_slot_idx ON tv_playout_items (slot_id) WHERE slot_id IS NOT NULL;
CREATE INDEX tv_playout_items_filler_idx ON tv_playout_items (filler_file_id) WHERE filler_file_id IS NOT NULL;
CREATE INDEX game_guesses_run_idx ON game_guesses (run_id);
CREATE INDEX game_daily_item_idx ON game_daily (item_id);
CREATE INDEX webhook_deliveries_endpoint_idx ON webhook_deliveries (endpoint_id);

-- Formats of a library (resolutions, codecs, containers), counted after a
-- scan instead of on every opening of the statistics (4.6 s with 100 000
-- items). `formats_at` NULL: count again before the next answer.
CREATE TABLE library_format_counts (
    library_id UUID NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    items BIGINT NOT NULL,
    PRIMARY KEY (library_id, key)
);
ALTER TABLE libraries ADD COLUMN formats_at TIMESTAMPTZ;
