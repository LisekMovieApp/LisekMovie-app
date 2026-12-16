#!/usr/bin/env bash
# Faza 41: migration 0044 on a database of Faza 40. Applies 0001..0043, saves
# playback settings with a hardware choice of the administrator, applies
# 0044 and checks: the settings are untouched (a saved choice is never
# overwritten), the server sees the saved choice, the new table is empty
# and accepts exactly one row. Then 0045 (live events): both triggers exist
# and the data is untouched (the notices themselves: lisek-db/tests/live_integration.rs).
# Usage: tools/phase41_migration_check.sh postgres://user:pass@host
set -euo pipefail
BASE=${1:?postgres URL without database}
DB=lisek_mig41_$$
DIR=$(cd "$(dirname "$0")/../LisekMovie-Backend/lisek-db/migrations" && pwd)
psql "$BASE/postgres" -qc "CREATE DATABASE $DB" >/dev/null
trap 'psql "$BASE/postgres" -qc "DROP DATABASE IF EXISTS $DB WITH (FORCE)" >/dev/null' EXIT
for f in "$DIR"/00[0-3][0-9]_*.sql "$DIR"/004[0-3]_*.sql; do
  psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -f "$f" >/dev/null
done
psql "$BASE/$DB" -qAt -v ON_ERROR_STOP=1 -c "UPDATE playback_settings SET settings = '{\"hardware_acceleration\": \"none\", \"encoder_preset\": \"fast\"}'::jsonb"
before=$(psql "$BASE/$DB" -qAt -c "SELECT settings::text FROM playback_settings")
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$DIR"/0044_*.sql >/dev/null
after=$(psql "$BASE/$DB" -qAt -c "SELECT settings::text FROM playback_settings")
out=$(psql "$BASE/$DB" -qAt -c "SELECT
  (SELECT settings ? 'hardware_acceleration' FROM playback_settings),
  (SELECT count(*) FROM hardware_autodetect)")
second=$(psql "$BASE/$DB" -qAt -v ON_ERROR_STOP=0 -c "INSERT INTO hardware_autodetect (id) VALUES (true); INSERT INTO hardware_autodetect (id) VALUES (false);" 2>&1 || true)
echo "$out"
[ "$before" = "$after" ] && [ "$out" = "t|0" ] && echo "$second" | grep -q "violates check constraint" || { echo "MIGRATION_FAILED (0044): $before / $after / $second"; exit 1; }
counts="SELECT (SELECT count(*) FROM sessions),(SELECT count(*) FROM browser_notification_events),(SELECT settings::text FROM playback_settings)"
c1=$(psql "$BASE/$DB" -qAt -c "$counts")
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$DIR"/0045_*.sql >/dev/null
c2=$(psql "$BASE/$DB" -qAt -c "$counts")
triggers=$(psql "$BASE/$DB" -qAt -c "SELECT string_agg(tgname, ',' ORDER BY tgname) FROM pg_trigger WHERE tgname IN ('sessions_gone','browser_notification_events_added')")
echo "$triggers"
[ "$c1" = "$c2" ] && [ "$triggers" = "browser_notification_events_added,sessions_gone" ] && echo "MIGRATION_OK" || { echo "MIGRATION_FAILED (0045): $c1 / $c2 / $triggers"; exit 1; }
