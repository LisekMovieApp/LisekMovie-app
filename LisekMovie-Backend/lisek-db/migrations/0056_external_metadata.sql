-- Faza 50, point 4: what the metadata plugins deliver beyond what LisekMovie
-- shows today, kept for later use. One row per item, plugin, kind of data
-- and language; a series keeps it on its first episode's item. New kinds
-- need no migration: `payload` is what the plugin sent, `schema_version`
-- tells its shape.
CREATE TABLE item_external_metadata (
    item_id UUID NOT NULL REFERENCES media_items (id) ON DELETE CASCADE,
    provider TEXT NOT NULL CHECK (char_length(provider) BETWEEN 1 AND 40),
    kind TEXT NOT NULL CHECK (char_length(kind) BETWEEN 1 AND 40),
    locale TEXT NOT NULL CHECK (char_length(locale) <= 16),
    schema_version INTEGER NOT NULL DEFAULT 1,
    payload JSONB NOT NULL,
    fetched_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (item_id, provider, kind, locale)
);
CREATE INDEX item_external_metadata_kind_idx ON item_external_metadata (provider, kind, expires_at);

-- The kinds that need a request of their own and are switched on by the
-- administrator; NULL and [] both mean none.
ALTER TABLE server_settings ADD COLUMN extended_metadata JSONB;
