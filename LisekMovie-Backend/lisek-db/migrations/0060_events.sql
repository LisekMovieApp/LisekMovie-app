-- Faza 52: one stream of events for bots (`GET /api/bot/events`) and for the
-- messages sent outside.
--
-- Two steps, so that nothing is lost, repeated or out of order:
--  1. `event_queue`: the triggers below write one row per raw change, in the
--     transaction of the change itself. A change that is rolled back leaves
--     nothing here.
--  2. `events`: one worker reads the queue under an advisory lock, puts what
--     belongs together into one event (the episodes of a series, a whole
--     first scan) and writes the event, its deliveries and the removal of the
--     queue rows in one transaction. A single writer means that ids are
--     visible in the order they were given: a reader that remembers the last
--     id misses nothing.

CREATE TABLE event_queue (
    id         BIGSERIAL PRIMARY KEY,
    kind       TEXT        NOT NULL,
    library_id UUID        REFERENCES libraries(id) ON DELETE CASCADE,
    item_id    UUID,
    detail     JSONB       NOT NULL DEFAULT '{}'::jsonb,
    -- At most one waiting row with this name.
    once       TEXT        UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX event_queue_library ON event_queue (library_id, kind, created_at);

CREATE TABLE events (
    id             BIGSERIAL PRIMARY KEY,
    type           TEXT        NOT NULL,
    schema_version INTEGER     NOT NULL DEFAULT 1,
    at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- What the event is about, to filter it by the libraries and the age a
    -- key or a target may see. No foreign keys: an event outlives its title.
    library_id     UUID,
    item_id        UUID,
    -- The event names a title (or titles); then its highest age rating, and
    -- whether one of them has none.
    titled         BOOLEAN     NOT NULL DEFAULT false,
    age_rating     INTEGER,
    unrated        BOOLEAN     NOT NULL DEFAULT false,
    payload        JSONB       NOT NULL
);
CREATE INDEX events_at ON events (at);

-- What was announced already ("the same episode after another scan"), kept as
-- long as the events.
CREATE TABLE event_seen (
    key TEXT        PRIMARY KEY,
    at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX event_seen_at ON event_seen (at);

-- Small facts the worker must not forget over a restart: the last removed
-- event, folders that do not answer, the last record of a game.
CREATE TABLE event_state (
    key   TEXT        PRIMARY KEY,
    value JSONB       NOT NULL,
    at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE event_settings (
    id                    BOOLEAN PRIMARY KEY DEFAULT true CHECK (id),
    -- Seconds without anything new before a group is closed.
    window_seconds        INTEGER NOT NULL DEFAULT 90 CHECK (window_seconds BETWEEN 0 AND 3600),
    -- How long to wait for titles, descriptions and posters.
    details_wait_seconds  INTEGER NOT NULL DEFAULT 300 CHECK (details_wait_seconds BETWEEN 0 AND 3600),
    -- More titles than this in one group: one summary.
    summary_over          INTEGER NOT NULL DEFAULT 25 CHECK (summary_over BETWEEN 1 AND 200),
    skip_first_scan       BOOLEAN NOT NULL DEFAULT true,
    retention_days        INTEGER NOT NULL DEFAULT 30 CHECK (retention_days BETWEEN 1 AND 365),
    -- Records of the games.
    record_merge_seconds    INTEGER NOT NULL DEFAULT 300 CHECK (record_merge_seconds BETWEEN 0 AND 3600),
    record_cooldown_seconds INTEGER NOT NULL DEFAULT 600 CHECK (record_cooldown_seconds BETWEEN 0 AND 86400),
    record_min_gain         INTEGER NOT NULL DEFAULT 1 CHECK (record_min_gain BETWEEN 1 AND 100000),
    record_min_score        INTEGER NOT NULL DEFAULT 0 CHECK (record_min_score BETWEEN 0 AND 100000),
    announce_first_record   BOOLEAN NOT NULL DEFAULT false,
    record_periods          TEXT[]  NOT NULL DEFAULT '{all}' CHECK (record_periods <@ ARRAY['all', 'today', 'week']),
    -- Percent of players; legendary achievements always count as rare.
    rare_percent            REAL    NOT NULL DEFAULT 1 CHECK (rare_percent BETWEEN 0 AND 100)
);
INSERT INTO event_settings (id) VALUES (true);

-- 1. New films and episodes. Other files of a title (`version`) are not news.
--    While a library is scanned for the first time one row stands for all of
--    it: a hundred thousand rows would say nothing more.
CREATE FUNCTION lisek_events_items_added() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO event_queue (kind, library_id, item_id, detail)
    SELECT 'added', n.library_id, n.id, jsonb_build_object('path', md5(n.file_path))
    FROM new_rows n JOIN libraries l ON l.id = n.library_id
    WHERE n.item_type IN ('movie', 'episode') AND l.first_scan_at IS NOT NULL;
    INSERT INTO event_queue (kind, library_id, once)
    SELECT DISTINCT 'first_scan', n.library_id, 'first_scan:' || n.library_id
    FROM new_rows n JOIN libraries l ON l.id = n.library_id
    WHERE n.item_type IN ('movie', 'episode') AND l.first_scan_at IS NULL
    ON CONFLICT (once) DO NOTHING;
    RETURN NULL;
END $$;
CREATE TRIGGER media_items_events_insert AFTER INSERT ON media_items
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION lisek_events_items_added();

-- 2. A re-upload, a file that disappeared or came back, a changed file.
CREATE FUNCTION lisek_events_items_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO event_queue (kind, library_id, item_id)
    SELECT v.kind, n.library_id, n.id
    FROM new_rows n JOIN old_rows o ON o.id = n.id
    CROSS JOIN LATERAL (VALUES
        ('reuploaded', n.reuploaded_at IS NOT NULL AND n.reuploaded_at IS DISTINCT FROM o.reuploaded_at),
        ('missing',    n.file_state = 'missing' AND o.file_state IS DISTINCT FROM 'missing'),
        ('restored',   o.file_state = 'missing' AND n.file_state IS NULL)
    ) AS v (kind, happened)
    WHERE v.happened AND n.item_type IN ('movie', 'episode');
    INSERT INTO event_queue (kind, library_id, detail)
    SELECT 'tally', n.library_id, jsonb_build_object('changed', count(*))
    FROM new_rows n JOIN old_rows o ON o.id = n.id
    WHERE o.file_size IS NOT NULL AND n.file_size IS DISTINCT FROM o.file_size
    GROUP BY n.library_id;
    RETURN NULL;
END $$;
CREATE TRIGGER media_items_events_update AFTER UPDATE ON media_items
    REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION lisek_events_items_changed();

-- 3. Albums, audiobooks and ebooks. TG_ARGV[0]: the kind.
CREATE FUNCTION lisek_events_shelf_added() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO event_queue (kind, library_id, item_id, detail)
    SELECT 'shelf_added', n.library_id, n.id, jsonb_build_object('type', TG_ARGV[0])
    FROM new_rows n JOIN libraries l ON l.id = n.library_id WHERE l.first_scan_at IS NOT NULL;
    INSERT INTO event_queue (kind, library_id, once)
    SELECT DISTINCT 'first_scan', n.library_id, 'first_scan:' || n.library_id
    FROM new_rows n JOIN libraries l ON l.id = n.library_id WHERE l.first_scan_at IS NULL
    ON CONFLICT (once) DO NOTHING;
    RETURN NULL;
END $$;
CREATE TRIGGER music_albums_events_insert AFTER INSERT ON music_albums
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION lisek_events_shelf_added('album');
CREATE TRIGGER audiobooks_events_insert AFTER INSERT ON audiobooks
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION lisek_events_shelf_added('audiobook');
CREATE TRIGGER ebooks_events_insert AFTER INSERT ON ebooks
    REFERENCING NEW TABLE AS new_rows FOR EACH STATEMENT EXECUTE FUNCTION lisek_events_shelf_added('ebook');

-- 4. How many rows a scan removed. Rows that go with their library are not
--    counted (the library is gone when this runs).
CREATE FUNCTION lisek_events_rows_removed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO event_queue (kind, library_id, detail)
    SELECT 'tally', o.library_id, jsonb_build_object('removed', count(*))
    FROM old_rows o WHERE EXISTS (SELECT 1 FROM libraries l WHERE l.id = o.library_id)
    GROUP BY o.library_id;
    RETURN NULL;
END $$;
CREATE TRIGGER media_items_events_delete AFTER DELETE ON media_items
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION lisek_events_rows_removed();
CREATE TRIGGER music_albums_events_delete AFTER DELETE ON music_albums
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION lisek_events_rows_removed();
CREATE TRIGGER audiobooks_events_delete AFTER DELETE ON audiobooks
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION lisek_events_rows_removed();
CREATE TRIGGER ebooks_events_delete AFTER DELETE ON ebooks
    REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT EXECUTE FUNCTION lisek_events_rows_removed();

-- 5. A finished scan.
CREATE FUNCTION lisek_events_scan_finished() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO event_queue (kind, library_id, detail)
    VALUES ('scan', NEW.library_id, jsonb_build_object('job', NEW.id));
    RETURN NULL;
END $$;
CREATE TRIGGER scan_jobs_events AFTER UPDATE ON scan_jobs FOR EACH ROW
    WHEN (NEW.status IN ('completed', 'failed', 'cancelled') AND OLD.status IS DISTINCT FROM NEW.status AND OLD.started_at IS NOT NULL)
    EXECUTE FUNCTION lisek_events_scan_finished();

-- 6. A problem with a library, seen for the first time (or again after it was
--    fixed; `event_seen` decides whether that is news).
CREATE FUNCTION lisek_events_issue_opened() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO event_queue (kind, library_id, item_id, detail)
    VALUES ('issue', NEW.library_id, NEW.item_id, jsonb_build_object('kind', NEW.kind, 'fingerprint', NEW.fingerprint, 'title', left(NEW.title, 500)));
    RETURN NULL;
END $$;
CREATE TRIGGER library_issues_events_insert AFTER INSERT ON library_issues FOR EACH ROW
    WHEN (NEW.status = 'open' AND NEW.confidence IS DISTINCT FROM 'info') EXECUTE FUNCTION lisek_events_issue_opened();
CREATE TRIGGER library_issues_events_update AFTER UPDATE ON library_issues FOR EACH ROW
    WHEN (NEW.status = 'open' AND OLD.status = 'fixed' AND NEW.confidence IS DISTINCT FROM 'info') EXECUTE FUNCTION lisek_events_issue_opened();

-- 7. A problem report. Who sent it is not copied.
CREATE FUNCTION lisek_events_report_created() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO event_queue (kind, item_id, detail) VALUES ('report', NEW.media_id, jsonb_build_object('report', NEW.id));
    RETURN NULL;
END $$;
CREATE TRIGGER bug_reports_events AFTER INSERT ON bug_reports FOR EACH ROW EXECUTE FUNCTION lisek_events_report_created();

-- 8. Games: a score the server verified, an achievement earned in a game
--    (not one found by the backfill).
CREATE FUNCTION lisek_events_score() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO event_queue (kind, detail) VALUES ('score', jsonb_build_object('score', NEW.id));
    RETURN NULL;
END $$;
CREATE TRIGGER game_scores_events AFTER INSERT ON game_scores FOR EACH ROW
    WHEN (NEW.verified AND NEW.removed_at IS NULL AND NEW.score > 0) EXECUTE FUNCTION lisek_events_score();
CREATE FUNCTION lisek_events_achievement() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO event_queue (kind, detail) VALUES ('achievement', jsonb_build_object('achievement', NEW.achievement, 'user', NEW.user_id));
    RETURN NULL;
END $$;
CREATE TRIGGER game_achievements_events AFTER INSERT ON game_achievements FOR EACH ROW
    WHEN (NEW.source = 'game') EXECUTE FUNCTION lisek_events_achievement();
