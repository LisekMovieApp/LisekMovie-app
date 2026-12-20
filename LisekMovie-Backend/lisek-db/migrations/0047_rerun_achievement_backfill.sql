-- Faza 42: the achievements backfill of Faza 40 runs once more at the next
-- start. Until Faza 42, counting the facts of a player whose game history
-- holds Faza 8 scores failed (a NULL in the daily summary; `/api/games/me`
-- answered 500), so the backfill skipped exactly those players and still
-- marked itself finished. The backfill is idempotent: nothing is earned
-- twice, achievements are dated by the first score that reached them.
UPDATE game_achievement_backfill SET finished_at = NULL;
