-- Faza 40: achievements for real (a big new pack, secret ones, rarity, the
-- administrator's switches, the backfill) and the games without Polish in
-- the data (the texts live in the web app's language files).

-- 1. Lisie Oko: a frame answered from the six-title list (Faza 39) is
--    remembered (some achievements need "without any help").
ALTER TABLE game_guesses
    ADD COLUMN choices BOOLEAN NOT NULL DEFAULT false;

-- A timed-out answer was stored as the Polish words "(czas minął)" among the
-- wrong titles; titles are metadata, words are not: they go.
UPDATE game_guesses SET wrong_titles = array_remove(wrong_titles, '(czas minął)')
 WHERE '(czas minął)' = ANY (wrong_titles);

-- 2. How an achievement was earned: in a game, or by the backfill (from history).
ALTER TABLE game_achievements
    ADD COLUMN source TEXT NOT NULL DEFAULT 'game' CHECK (source IN ('game', 'backfill'));
CREATE INDEX IF NOT EXISTS game_achievements_key ON game_achievements (achievement);
CREATE INDEX IF NOT EXISTS game_achievements_recent ON game_achievements (unlocked_at DESC);

-- 3. The administrator's switches: one achievement (`a:<key>`), a whole
--    category (`c:<category>`), and options (`grace_per_30`: missed days a
--    day streak forgives per 30 days, 0 = none).
CREATE TABLE game_achievement_config (
    scope      TEXT PRIMARY KEY CHECK (scope ~ '^(a|c|o):[a-z0-9_]{1,64}$'),
    enabled    BOOLEAN NOT NULL DEFAULT true,
    value      INTEGER,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- 4. Backfill runs: achievements recomputed from the history, once per
--    version of the achievement pack (idempotent, in batches).
CREATE TABLE game_achievement_backfill (
    version     INTEGER PRIMARY KEY,
    started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ,
    users       INTEGER NOT NULL DEFAULT 0,
    unlocked    INTEGER NOT NULL DEFAULT 0
);
