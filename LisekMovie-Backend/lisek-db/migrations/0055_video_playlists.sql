-- Faza 49 (GAP-002): playlists of films and episodes. Each belongs to one
-- account and only that account sees it.
CREATE TABLE video_playlists (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    description TEXT NOT NULL DEFAULT '' CHECK (char_length(description) <= 1000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX video_playlists_user_idx ON video_playlists (user_id);

-- An item is in a playlist once. Positions may have gaps (a removed film
-- leaves one, and a re-upload within its window comes back to it).
CREATE TABLE video_playlist_items (
    playlist_id UUID NOT NULL REFERENCES video_playlists (id) ON DELETE CASCADE,
    media_item_id UUID NOT NULL REFERENCES media_items (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    added_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (playlist_id, media_item_id)
);
CREATE INDEX video_playlist_items_order_idx ON video_playlist_items (playlist_id, position);
CREATE INDEX video_playlist_items_item_idx ON video_playlist_items (media_item_id);
