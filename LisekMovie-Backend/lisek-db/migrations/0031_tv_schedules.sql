-- Faza 27: several schedules (ramówki) per channel.
--
-- Until now a channel had one list of slots. Now a channel has schedules,
-- each in force on some weekdays (and optionally only within a date
-- range); the slots belong to a schedule. On a given local day the engine
-- picks one schedule (`lisek_tv::active_schedule`): a dated schedule beats
-- a weekly one, then the higher priority, then the position in the list.
-- The default schedule plays when nothing else matches, so a channel
-- never has a day without a plan. Exactly one default per channel.
--
-- Existing data: every channel gets a "Domyślna" default schedule and all
-- its slots move into it, so every channel plays exactly as before.

CREATE TABLE tv_schedules (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    channel_id   UUID NOT NULL REFERENCES tv_channels(id) ON DELETE CASCADE,
    name         TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 60),
    color        TEXT NOT NULL DEFAULT '#CCA04D' CHECK (color ~ '^#[0-9A-Fa-f]{6}$'),
    -- Monday = bit 0 ... Sunday = bit 6. Not used by the default.
    days_of_week SMALLINT NOT NULL DEFAULT 127 CHECK (days_of_week BETWEEN 1 AND 127),
    priority     INTEGER NOT NULL DEFAULT 0 CHECK (priority BETWEEN -100 AND 100),
    -- Inclusive local dates of the channel's zone; both or neither.
    date_from    DATE,
    date_to      DATE,
    enabled      BOOLEAN NOT NULL DEFAULT true,
    is_default   BOOLEAN NOT NULL DEFAULT false,
    position     INTEGER NOT NULL DEFAULT 0,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT tv_schedules_dates CHECK (
        (date_from IS NULL AND date_to IS NULL) OR
        (date_from IS NOT NULL AND date_to IS NOT NULL AND date_from <= date_to)),
    -- The default is always in force as the fallback.
    CONSTRAINT tv_schedules_default_on CHECK (NOT is_default OR enabled),
    -- For the composite foreign key of the slots.
    CONSTRAINT tv_schedules_channel UNIQUE (id, channel_id)
);
CREATE UNIQUE INDEX tv_schedules_one_default ON tv_schedules (channel_id) WHERE is_default;
CREATE INDEX tv_schedules_channel_order ON tv_schedules (channel_id, position);

INSERT INTO tv_schedules (channel_id, name, is_default, position)
    SELECT id, 'Domyślna', true, 0 FROM tv_channels;

ALTER TABLE tv_slots ADD COLUMN schedule_id UUID;
UPDATE tv_slots s SET schedule_id = d.id FROM tv_schedules d WHERE d.channel_id = s.channel_id AND d.is_default;
ALTER TABLE tv_slots ALTER COLUMN schedule_id SET NOT NULL;
-- The slot and its schedule belong to the same channel.
ALTER TABLE tv_slots ADD CONSTRAINT tv_slots_schedule
    FOREIGN KEY (schedule_id, channel_id) REFERENCES tv_schedules (id, channel_id) ON DELETE CASCADE;
ALTER TABLE tv_slots DROP CONSTRAINT tv_slots_position_unique;
ALTER TABLE tv_slots ADD CONSTRAINT tv_slots_position_unique UNIQUE (schedule_id, position) DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX tv_slots_schedule ON tv_slots (schedule_id, position);
