#!/usr/bin/env bash
# Faza 38: migration 0042 on a database that already has Faza 8 scores.
# Applies 0001..0041 with psql, turns the old "flappy-bird" game on, adds
# scores of two players, applies 0042 and checks: three games, the old
# scores became unverified Flappy Fox scores on "normal / classic", the
# old key is gone, nothing was lost, the new tables exist.
# Usage: tools/phase38_migration_check.sh postgres://user:pass@host
set -euo pipefail
BASE=${1:?postgres URL without database}
DB=lisek_mig38_$$
DIR=$(cd "$(dirname "$0")/../LisekMovie-Backend/lisek-db/migrations" && pwd)
psql "$BASE/postgres" -qc "CREATE DATABASE $DB" >/dev/null
trap 'psql "$BASE/postgres" -qc "DROP DATABASE IF EXISTS $DB WITH (FORCE)" >/dev/null' EXIT
for f in "$DIR"/00[0-3][0-9]_*.sql "$DIR"/004[01]_*.sql; do
  psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -f "$f" >/dev/null
done
psql "$BASE/$DB" -qAt -v ON_ERROR_STOP=1 <<'SQL'
UPDATE games SET enabled = true WHERE game_key = 'flappy-bird';
INSERT INTO users (id, username, password_hash) VALUES
 ('11111111-1111-1111-1111-111111111111', 'ola', 'x'),
 ('22222222-2222-2222-2222-222222222222', 'bartek', 'x');
INSERT INTO game_scores (game_key, user_id, score, achieved_at) VALUES
 ('flappy-bird', '11111111-1111-1111-1111-111111111111', 12, now() - interval '400 days'),
 ('flappy-bird', '11111111-1111-1111-1111-111111111111', 30, now() - interval '2 days'),
 ('flappy-bird', '22222222-2222-2222-2222-222222222222', 99999, now());
SQL
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$DIR"/0042_*.sql >/dev/null
out=$(psql "$BASE/$DB" -qAt -c "SELECT
  (SELECT string_agg(game_key || ':' || enabled, ',' ORDER BY sort_order) FROM games),
  (SELECT count(*) FROM game_scores WHERE game_key = 'flappy-fox' AND difficulty = 'normal' AND mode = 'classic' AND NOT verified AND removed_at IS NULL),
  (SELECT count(*) FROM game_scores),
  (SELECT sum(score) FROM game_scores),
  (SELECT count(*) FROM information_schema.tables WHERE table_name IN ('game_runs','game_user_settings','game_achievements','game_frames','game_frame_scans','game_daily','game_frame_tokens','game_guesses','game_admin_log','game_stats_daily'))")
echo "$out"
[ "$out" = "flappy-fox:true,dlugi-lis:true,lisie-oko:true|3|3|100041|10" ] && echo "MIGRATION_OK" || { echo "MIGRATION_FAILED"; exit 1; }
