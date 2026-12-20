#!/usr/bin/env bash
# Faza 42: migration 0047 on a database of Faza 41. Applies 0001..0046 with a
# Faza 8 score migrated by 0042 and a finished achievements backfill, then
# 0047 and checks: the backfill is no longer finished (it runs again at the
# next start), its row and the scores are kept, and the daily summary that
# failed before (NULL for a day of Faza 8 flights) now reads false.
# Usage: tools/phase42_migration_check.sh postgres://user:pass@host
set -euo pipefail
BASE=${1:?postgres URL without database}
DB=lisek_mig42_$$
DIR=$(cd "$(dirname "$0")/../LisekMovie-Backend/lisek-db/migrations" && pwd)
psql "$BASE/postgres" -qc "CREATE DATABASE $DB" >/dev/null
trap 'psql "$BASE/postgres" -qc "DROP DATABASE IF EXISTS $DB WITH (FORCE)" >/dev/null' EXIT
for f in "$DIR"/00[0-3][0-9]_*.sql "$DIR"/004[01]_*.sql; do
  psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -f "$f" >/dev/null
done
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -c "INSERT INTO users (id, username, password_hash) VALUES ('00000000-0000-4000-8000-000000000004', 'gracz8', 'x');
  INSERT INTO game_scores (game_key, user_id, score) VALUES ('flappy-bird', '00000000-0000-4000-8000-000000000004', 12);" >/dev/null
for f in "$DIR"/004[2-6]_*.sql; do
  psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$f" >/dev/null
done
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -c "INSERT INTO game_achievement_backfill (version, finished_at, users, unlocked) VALUES (40, now(), 1, 0)" >/dev/null
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$DIR"/0047_*.sql >/dev/null
out=$(psql "$BASE/$DB" -qAt -c "SELECT
  (SELECT count(*) FROM game_achievement_backfill WHERE version = 40 AND finished_at IS NULL AND users = 1),
  (SELECT count(*) FROM game_scores WHERE game_key = 'flappy-fox' AND meta = '{}'::jsonb),
  (SELECT bool_or(game_key = 'flappy-fox' AND (meta->>'passed')::bigint = 0) IS NULL FROM game_scores),
  (SELECT COALESCE(bool_or(game_key = 'flappy-fox' AND (meta->>'passed')::bigint = 0), false) FROM game_scores)")
echo "$out"
[ "$out" = "1|1|t|f" ] && echo "MIGRATION_OK" || { echo "MIGRATION_FAILED: $out"; exit 1; }
