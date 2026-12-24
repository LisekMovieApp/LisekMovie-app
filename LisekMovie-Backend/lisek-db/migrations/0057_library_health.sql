-- Faza 51: one series is one series however its files are spelled, problems
-- found in a library, and merging of duplicates.
--
-- Nothing here joins, removes or renames anything that exists: duplicates a
-- library already has are found by the "library health" check and joined by an
-- administrator. Every new column is NULLable or has a default. This is one
-- self-contained step: to renumber it, rename the file.

-- 1. Keys of series. `key` is the title without letter case, accents, spaces
--    and punctuation (`lisek_library::compact_key`), with `#year` where two
--    series of a library share a title, or `id:tvdb:81189` for an id in the
--    name of its folder. The primary key is what makes two scans, or two
--    tasks of one, agree on one series. A merged series leaves its keys to the
--    one it was merged into, so the next scan does not bring it back.
CREATE TABLE series_keys (
    library_id uuid NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    key        text NOT NULL CHECK (char_length(key) BETWEEN 1 AND 1000),
    base       text NOT NULL,
    year       integer,
    series_id  uuid NOT NULL REFERENCES series(id) ON DELETE CASCADE,
    merged     boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (library_id, key)
);
CREATE INDEX series_keys_base ON series_keys (library_id, base);
CREATE INDEX series_keys_series ON series_keys (series_id);

-- 2. Items. `version_of`: another file of the same film or episode (1080p and
--    4K); its `item_type` is 'version', so no list, count or channel shows it.
ALTER TABLE media_items
    ADD COLUMN series_folder text,
    ADD COLUMN version_of uuid REFERENCES media_items(id) ON DELETE CASCADE,
    ADD COLUMN version_label text CHECK (version_label IS NULL OR char_length(version_label) <= 100),
    -- When a scan first saw the file (`created_at` may be the file's own date).
    -- NULL: from before this version, where `created_at` is that moment. Rows
    -- are not rewritten: on 100 000 films that kept the app waiting 10 s.
    ADD COLUMN discovered_at timestamptz,
    -- What decoding the file for thumbnails said: warnings counted, and why
    -- pictures could not be made.
    ADD COLUMN decode_warnings integer,
    ADD COLUMN picture_error text CHECK (picture_error IS NULL OR char_length(picture_error) <= 500),
    ADD COLUMN picture_error_at timestamptz;
CREATE INDEX media_items_version_of ON media_items (version_of) WHERE version_of IS NOT NULL;
ALTER TABLE media_items ALTER COLUMN discovered_at SET DEFAULT now();

-- 3. "New" means added after the first scan of the library ended. What is in
--    a library already is not new because of this update.
ALTER TABLE libraries
    ADD COLUMN first_scan_at timestamptz,
    -- The date an item was added: `scan` (when a scan found it), `file` (the
    -- file's modification time) or `auto`: the file's in the first scan of the
    -- library, the scan's from then on.
    ADD COLUMN added_date text NOT NULL DEFAULT 'auto' CHECK (added_date IN ('auto', 'file', 'scan'));
UPDATE libraries l SET first_scan_at = coalesce(
    (SELECT min(j.finished_at) FROM scan_jobs j WHERE j.library_id = l.id AND j.status = 'completed'), now())
WHERE EXISTS (SELECT 1 FROM media_items m WHERE m.library_id = l.id);

-- 4. Files a scan could not place, replaced by every scan of the library.
CREATE TABLE scan_unplaced (
    library_id uuid NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    file_path  text NOT NULL,
    reason     text NOT NULL,
    first_seen timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (library_id, file_path)
);

-- 5. Problems of a library. `fingerprint` names the problem, not its row: the
--    same problem found again is the same row, and what an administrator
--    ignored stays ignored. A problem that is gone becomes `fixed`.
CREATE TABLE library_issues (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    fingerprint     text NOT NULL UNIQUE,
    kind            text NOT NULL,
    library_id      uuid NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    item_id         uuid REFERENCES media_items(id) ON DELETE CASCADE,
    confidence      text CHECK (confidence IS NULL OR confidence IN ('high', 'medium', 'info')),
    title           text NOT NULL DEFAULT '',
    details         jsonb NOT NULL DEFAULT '{}',
    status          text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'ignored', 'fixed')),
    first_seen_at   timestamptz NOT NULL DEFAULT now(),
    last_seen_at    timestamptz NOT NULL DEFAULT now(),
    fixed_at        timestamptz,
    ignored_at      timestamptz,
    ignored_by_name text
);
CREATE INDEX library_issues_list ON library_issues (status, kind, first_seen_at DESC);
CREATE INDEX library_issues_library ON library_issues (library_id, kind);
CREATE INDEX library_issues_item ON library_issues (item_id) WHERE item_id IS NOT NULL;

-- 6. What was merged into what, by whom.
CREATE TABLE media_merge_log (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    kind           text NOT NULL CHECK (kind IN ('series', 'movie', 'episode')),
    library_id     uuid REFERENCES libraries(id) ON DELETE SET NULL,
    target_id      uuid NOT NULL,
    target_title   text NOT NULL,
    source_ids     uuid[] NOT NULL,
    source_titles  text[] NOT NULL,
    summary        jsonb NOT NULL DEFAULT '{}',
    backup         text,
    merged_by      uuid REFERENCES users(id) ON DELETE SET NULL,
    merged_by_name text NOT NULL DEFAULT '',
    created_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX media_merge_log_recent ON media_merge_log (created_at DESC);
CREATE INDEX media_merge_log_library ON media_merge_log (library_id) WHERE library_id IS NOT NULL;
CREATE INDEX media_merge_log_user ON media_merge_log (merged_by) WHERE merged_by IS NOT NULL;

-- 7. How names are read and problems looked for (`lisek_db::health::Settings`).
ALTER TABLE server_settings ADD COLUMN library_health jsonb NOT NULL DEFAULT '{}';

-- 8. A scan can be cancelled.
ALTER TABLE scan_jobs ADD COLUMN cancel_requested boolean NOT NULL DEFAULT false;
ALTER TABLE scan_jobs DROP CONSTRAINT IF EXISTS scan_jobs_status_check;
ALTER TABLE scan_jobs ADD CONSTRAINT scan_jobs_status_check
    CHECK (status IN ('queued', 'running', 'completed', 'failed', 'cancelled'));

-- 9. A series that gets another title (Fix match, the title of a metadata
--    provider) keeps its keys: without this the next new episode of the folder
--    would found the old series again.
CREATE OR REPLACE FUNCTION lisek_series_after_update() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    ids UUID[];
    previous UUID[];
    moved_items UUID[];
    moved_from UUID[];
    linked UUID[];
BEGIN
    -- Most updates (provider metadata, fallback flags, rescans of an
    -- unchanged file) touch nothing the series tables depend on.
    SELECT array_agg(n.id) INTO ids
    FROM new_rows n
    JOIN old_rows o ON o.id = n.id
    WHERE (n.item_type = 'episode' OR o.item_type = 'episode')
      AND (n.library_id, n.item_type, n.title, n.season_number, n.episode_number, n.end_episode_number)
          IS DISTINCT FROM
          (o.library_id, o.item_type, o.title, o.season_number, o.episode_number, o.end_episode_number);
    IF ids IS NULL THEN
        RETURN NULL;
    END IF;

    SELECT coalesce(array_agg(DISTINCT e.series_id), '{}'), array_agg(e.media_item_id), array_agg(e.series_id)
    INTO previous, moved_items, moved_from
    FROM episodes e WHERE e.media_item_id = ANY(ids);
    linked := lisek_link_episodes(ids);

    -- A series left without episodes whose episodes all went to one other.
    UPDATE series_keys k SET series_id = went.new_id
    FROM (
        SELECT f.old_id, (array_agg(DISTINCT e.series_id))[1] AS new_id
        FROM unnest(moved_items, moved_from) AS f(item_id, old_id)
        JOIN episodes e ON e.media_item_id = f.item_id
        WHERE NOT EXISTS (SELECT 1 FROM episodes x WHERE x.series_id = f.old_id)
        GROUP BY f.old_id
        HAVING count(DISTINCT e.series_id) = 1
    ) went
    JOIN series s ON s.id = went.new_id
    WHERE k.series_id = went.old_id AND k.library_id = s.library_id;

    PERFORM lisek_refresh_series(previous || linked);
    RETURN NULL;
END;
$$;

-- 10. Playing another file of a film or episode counts for the film or episode.
CREATE OR REPLACE VIEW stat_sessions AS
SELECT p.id, p.user_id, m.library_id,
       CASE WHEN l.library_type = 'concerts' THEN 'concert'
            WHEN e.series_id IS NOT NULL OR m.item_type = 'episode' THEN 'episode' ELSE 'movie' END AS kind,
       COALESCE(m.version_of, p.item_id) AS subject_id,
       COALESCE(e.series_id, m.version_of, p.item_id) AS group_id,
       p.started_at, p.last_heartbeat_at, p.ended_at,
       p.watched_seconds AS active_seconds, p.position_seconds, p.duration_seconds, p.completed,
       p.platform, p.device_type, p.browser, p.client_name AS client, p.play_method,
       p.transcode_reasons, p.video_codec, p.audio_codec, p.source_height, p.source_bitrate_kbps,
       (p.ended_at IS NULL AND p.last_heartbeat_at > now() - interval '2 minutes' AND NOT p.paused) AS live,
       p.app, p.app_version, p.device_ref
FROM playback_sessions p
JOIN media_items m ON m.id = p.item_id
JOIN libraries l ON l.id = m.library_id
LEFT JOIN episodes e ON e.media_item_id = COALESCE(m.version_of, p.item_id)
UNION ALL
SELECT a.id, a.user_id, a.library_id, a.kind, a.subject_id, COALESCE(a.group_id, a.subject_id),
       a.started_at, a.last_heartbeat_at, a.ended_at,
       a.active_seconds, a.position_seconds, a.duration_seconds, a.completed,
       a.platform, a.device_type, a.browser, NULL::text, 'direct_play'::text,
       NULL::text[], NULL::text, NULL::text, NULL::integer, NULL::integer,
       (a.ended_at IS NULL AND a.playing AND a.last_heartbeat_at > now() - interval '2 minutes'),
       a.app, a.app_version, a.device_ref
FROM activity_sessions a;
