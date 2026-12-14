-- Faza 38: mini-games. Flappy Fox (the Faza 8 concept, now for real),
-- Długi Lis (snake with a fox) and Lisie Oko (name the film from a frame).
-- Scores need a ticket from the server (`game_runs`); Flappy Fox and
-- Długi Lis are replayed by the server before a score is accepted, Lisie
-- Oko is played entirely on the server.

-- 1. The registry ----------------------------------------------------------------
ALTER TABLE games
    ADD COLUMN sort_order          INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN leaderboard_enabled BOOLEAN NOT NULL DEFAULT true,
    -- Games an account may start per day (NULL: no limit).
    ADD COLUMN daily_limit         INTEGER CHECK (daily_limit IS NULL OR daily_limit BETWEEN 1 AND 1000),
    -- Administrator settings of the game (Lisie Oko: `lisek_games::eye::EyeConfig`).
    ADD COLUMN settings            JSONB NOT NULL DEFAULT '{}'::jsonb;

-- The new games are on: the administrator turns off what the server should not offer.
INSERT INTO games (game_key, name, enabled, sort_order) VALUES
    ('flappy-fox', 'Flappy Fox', true, 1),
    ('dlugi-lis', 'Długi Lis', true, 2),
    ('lisie-oko', 'Lisie Oko', true, 3)
ON CONFLICT (game_key) DO NOTHING;

-- 2. Scores ------------------------------------------------------------------------
ALTER TABLE game_scores
    ADD COLUMN difficulty    TEXT NOT NULL DEFAULT 'normal',
    ADD COLUMN mode          TEXT NOT NULL DEFAULT 'classic',
    ADD COLUMN run_id        UUID,
    ADD COLUMN duration_ms   INTEGER NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
    -- Facts of the run (Flappy Fox: feathers, combo; Długi Lis: length…).
    ADD COLUMN meta          JSONB NOT NULL DEFAULT '{}'::jsonb,
    -- Replayed or played on the server; Faza 8 scores are not.
    ADD COLUMN verified      BOOLEAN NOT NULL DEFAULT false,
    -- Removed by a reset or an administrator (kept, so it can be restored).
    ADD COLUMN removed_at    TIMESTAMPTZ,
    ADD COLUMN removed_batch UUID;

-- The Faza 8 concept's scores become unverified Flappy Fox scores on "normal".
UPDATE game_scores SET game_key = 'flappy-fox' WHERE game_key = 'flappy-bird';
DELETE FROM games WHERE game_key = 'flappy-bird';

DROP INDEX IF EXISTS game_scores_ranking;
CREATE INDEX game_scores_board ON game_scores (game_key, difficulty, mode, score DESC, achieved_at) WHERE removed_at IS NULL;
CREATE INDEX game_scores_user ON game_scores (user_id, achieved_at DESC);

-- 3. Tickets and Lisie Oko sessions --------------------------------------------------
CREATE TABLE game_runs (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    -- SHA-256 of the ticket the browser holds.
    token_hash    TEXT NOT NULL UNIQUE,
    user_id       UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    game_key      TEXT NOT NULL REFERENCES games(game_key) ON DELETE CASCADE,
    difficulty    TEXT NOT NULL,
    mode          TEXT NOT NULL,
    seed          BIGINT NOT NULL,
    params        JSONB NOT NULL DEFAULT '{}'::jsonb,
    started_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at   TIMESTAMPTZ,
    status        TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'finished', 'rejected')),
    reject_reason TEXT,
    -- Lisie Oko: rounds, answers, the current round (never sent as is).
    state         JSONB,
    -- Lisie Oko's daily set: the day it belongs to (one per account and day).
    day           DATE
);
CREATE INDEX game_runs_user ON game_runs (user_id, started_at DESC);
CREATE UNIQUE INDEX game_runs_one_daily ON game_runs (user_id, day) WHERE day IS NOT NULL;

-- 4. Players --------------------------------------------------------------------------
CREATE TABLE game_user_settings (
    user_id    UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    settings   JSONB NOT NULL DEFAULT '{}'::jsonb,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Definitions live in code (`lisek_games::achievements`); this is who has which.
CREATE TABLE game_achievements (
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    achievement TEXT NOT NULL,
    unlocked_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, achievement)
);

-- 5. Lisie Oko ----------------------------------------------------------------------
-- Usable thumbnails, measured once per trickplay set: brightness, contrast
-- and detail are good, the first and last 9% are skipped (titles, credits),
-- near duplicates are dropped. `focus_*` is the most detailed spot (0..1).
CREATE TABLE game_frames (
    item_id  UUID NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    thumb    INTEGER NOT NULL,
    quality  REAL NOT NULL,
    focus_x  REAL NOT NULL,
    focus_y  REAL NOT NULL,
    PRIMARY KEY (item_id, thumb)
);
CREATE TABLE game_frame_scans (
    item_id      UUID PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    -- `media_trickplay.generated_at` the frames were taken from.
    generated_at TIMESTAMPTZ NOT NULL,
    frames       INTEGER NOT NULL,
    scanned_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- The daily set: drawn once per day for everybody (same frames, same order).
CREATE TABLE game_daily (
    day        DATE NOT NULL,
    idx        INTEGER NOT NULL,
    item_id    UUID NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    thumb      INTEGER NOT NULL,
    difficulty TEXT NOT NULL,
    PRIMARY KEY (day, idx)
);

-- A served picture: an unguessable address, no item id anywhere.
CREATE TABLE game_frame_tokens (
    token_hash TEXT PRIMARY KEY,
    run_id     UUID NOT NULL REFERENCES game_runs(id) ON DELETE CASCADE,
    round      INTEGER NOT NULL,
    step       INTEGER NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX game_frame_tokens_run ON game_frame_tokens (run_id);

-- Every finished frame of Lisie Oko (statistics: hardest titles, mistakes).
CREATE TABLE game_guesses (
    id           BIGSERIAL PRIMARY KEY,
    run_id       UUID NOT NULL REFERENCES game_runs(id) ON DELETE CASCADE,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    round        INTEGER NOT NULL,
    item_id      UUID REFERENCES media_items(id) ON DELETE SET NULL,
    series_id    UUID,
    title        TEXT NOT NULL,
    difficulty   TEXT NOT NULL,
    correct      BOOLEAN NOT NULL,
    season_ok    BOOLEAN NOT NULL DEFAULT false,
    episode_ok   BOOLEAN NOT NULL DEFAULT false,
    attempts     INTEGER NOT NULL DEFAULT 0,
    zooms        INTEGER NOT NULL DEFAULT 0,
    skipped      BOOLEAN NOT NULL DEFAULT false,
    response_ms  INTEGER NOT NULL DEFAULT 0,
    points       INTEGER NOT NULL DEFAULT 0,
    -- Titles answered wrongly (the most common mistakes).
    wrong_titles TEXT[] NOT NULL DEFAULT '{}',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX game_guesses_item ON game_guesses (item_id);
CREATE INDEX game_guesses_user ON game_guesses (user_id, created_at DESC);
CREATE INDEX game_guesses_time ON game_guesses (created_at);

-- 6. Administration and statistics ----------------------------------------------------
CREATE TABLE game_admin_log (
    id       BIGSERIAL PRIMARY KEY,
    at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    admin_id UUID REFERENCES users(id) ON DELETE SET NULL,
    action   TEXT NOT NULL,
    detail   JSONB NOT NULL DEFAULT '{}'::jsonb
);

-- Summary per local day (the statistics' time zone), game, level and account.
CREATE TABLE game_stats_daily (
    day        DATE NOT NULL,
    game_key   TEXT NOT NULL,
    difficulty TEXT NOT NULL,
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    runs       INTEGER NOT NULL DEFAULT 0,
    seconds    BIGINT NOT NULL DEFAULT 0,
    best       INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, game_key, difficulty, user_id)
);
