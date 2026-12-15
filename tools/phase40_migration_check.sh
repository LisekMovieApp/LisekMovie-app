#!/usr/bin/env bash
# Faza 40: migration 0043 on a database that already has Faza 38 games.
# Applies 0001..0042 with psql, adds an account with achievements and a
# Lisie Oko answer that timed out (stored then as the Polish words
# "(czas minął)"), applies 0043 and checks: the earned achievements are
# kept and marked as earned in a game, the Polish words left the wrong
# titles (the real titles stayed), old answers are "not from the list",
# and the switches and backfill tables exist.
# Usage: tools/phase40_migration_check.sh postgres://user:pass@host
set -euo pipefail
BASE=${1:?postgres URL without database}
DB=lisek_mig40_$$
DIR=$(cd "$(dirname "$0")/../LisekMovie-Backend/lisek-db/migrations" && pwd)
psql "$BASE/postgres" -qc "CREATE DATABASE $DB" >/dev/null
trap 'psql "$BASE/postgres" -qc "DROP DATABASE IF EXISTS $DB WITH (FORCE)" >/dev/null' EXIT
for f in "$DIR"/00[0-3][0-9]_*.sql "$DIR"/004[012]_*.sql; do
  psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -f "$f" >/dev/null
done
psql "$BASE/$DB" -qAt -v ON_ERROR_STOP=1 <<'SQL'
INSERT INTO users (id, username, password_hash) VALUES ('11111111-1111-1111-1111-111111111111', 'ola', 'x');
INSERT INTO game_achievements (user_id, achievement, unlocked_at) VALUES
 ('11111111-1111-1111-1111-111111111111', 'flappy_first', now() - interval '30 days'),
 ('11111111-1111-1111-1111-111111111111', 'eye_first', now() - interval '3 days');
INSERT INTO game_runs (id, token_hash, user_id, game_key, difficulty, mode, seed) VALUES
 ('33333333-3333-3333-3333-333333333333', 'h', '11111111-1111-1111-1111-111111111111', 'lisie-oko', 'easy', 'timed', 1);
INSERT INTO game_guesses (run_id, user_id, round, title, difficulty, correct, wrong_titles) VALUES
 ('33333333-3333-3333-3333-333333333333', '11111111-1111-1111-1111-111111111111', 0, 'Matrix', 'easy', false, ARRAY['Akira', '(czas minął)']),
 ('33333333-3333-3333-3333-333333333333', '11111111-1111-1111-1111-111111111111', 1, 'Akira', 'easy', true, ARRAY[]::text[]);
SQL
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$DIR"/0043_*.sql >/dev/null
out=$(psql "$BASE/$DB" -qAt -c "SELECT
  (SELECT string_agg(achievement || ':' || source, ',' ORDER BY achievement) FROM game_achievements),
  (SELECT count(*) FROM game_achievements WHERE unlocked_at < now() - interval '2 days'),
  (SELECT string_agg(array_to_string(wrong_titles, '/'), ',' ORDER BY round) FROM game_guesses),
  (SELECT count(*) FROM game_guesses WHERE NOT choices),
  (SELECT count(*) FROM information_schema.tables WHERE table_name IN ('game_achievement_config', 'game_achievement_backfill'))")
echo "$out"
[ "$out" = "eye_first:game,flappy_first:game|2|Akira,|2|2" ] && echo "MIGRATION_OK" || { echo "MIGRATION_FAILED"; exit 1; }
