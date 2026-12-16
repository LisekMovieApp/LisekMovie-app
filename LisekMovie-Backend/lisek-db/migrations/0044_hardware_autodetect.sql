-- Faza 41: hardware acceleration found and switched on by the server.
-- One row: when the survey ran, what it chose (or nothing: CPU), whether
-- the choice was applied by itself (a fresh install whose administrator
-- never saved a hardware setting) and the test encodes behind it.
-- An administrator's own choice is never overwritten: once the playback
-- settings hold `hardware_acceleration`, the server only suggests.
CREATE TABLE hardware_autodetect (
    id       BOOLEAN PRIMARY KEY DEFAULT true CHECK (id),
    ran_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- `nvenc`, `qsv`, `vaapi`, or NULL (nothing passed: the CPU).
    mode     TEXT,
    encoder  TEXT,
    device   TEXT,
    applied  BOOLEAN NOT NULL DEFAULT false,
    -- The test encodes: [{encoder, api, codec, device, ok, error}].
    tests    JSONB NOT NULL DEFAULT '[]'::jsonb,
    hints    TEXT[] NOT NULL DEFAULT '{}'
);
