#!/usr/bin/env bash
# Faza 37: migration 0041 on a database that already has sessions.
# Applies 0001..0040 with psql, inserts sessions of old apps (and one with
# hostile text), applies 0041 and checks every session got a device.
# Usage: tools/phase37_migration_check.sh postgres://user:pass@host
set -euo pipefail
BASE=${1:?postgres URL without database}
DB=lisek_mig37_$$
DIR=$(cd "$(dirname "$0")/../LisekMovie-Backend/lisek-db/migrations" && pwd)
psql "$BASE/postgres" -qc "CREATE DATABASE $DB" >/dev/null
trap 'psql "$BASE/postgres" -qc "DROP DATABASE IF EXISTS $DB WITH (FORCE)" >/dev/null' EXIT
for f in "$DIR"/00[0-3][0-9]_*.sql "$DIR"/0040_*.sql; do
  psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -f "$f" >/dev/null
done
psql "$BASE/$DB" -qAt -v ON_ERROR_STOP=1 <<'SQL'
INSERT INTO users (id, username, password_hash) VALUES ('11111111-1111-1111-1111-111111111111', 'ola', 'x');
INSERT INTO sessions (user_id, token_hash, client, device, device_id, expires_at) VALUES
 ('11111111-1111-1111-1111-111111111111', 'h1', 'LisekMovie Android', 'NVIDIA SHIELD Android TV', 'dev-1', now() + interval '1 day'),
 ('11111111-1111-1111-1111-111111111111', 'h2', 'LisekMovie Android', 'NVIDIA SHIELD Android TV', 'dev-1', now() + interval '1 day'),
 ('11111111-1111-1111-1111-111111111111', 'h3', 'unknown', 'unknown', 'unknown', now() + interval '1 day'),
 ('11111111-1111-1111-1111-111111111111', 'h4', '<b>x</b>', 'dev"; DROP', '../../x', now() + interval '1 day'),
 ('11111111-1111-1111-1111-111111111111', 'h5', 'LisekMovie Desktop', 'pc', 'dev-2', now() + interval '1 day');
SQL
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -f "$DIR"/0041_*.sql >/dev/null
out=$(psql "$BASE/$DB" -qAt -c "SELECT count(*) FILTER (WHERE device_ref IS NULL), (SELECT count(*) FROM devices), (SELECT string_agg(app, ',' ORDER BY app) FROM devices), (SELECT count(*) FROM devices WHERE client ~ '[<>\"]' OR reported_name ~ '[<>\"]') FROM sessions")
echo "$out"
[ "$out" = "0|4|androidtv,desktop,unknown,unknown|0" ] && echo "MIGRATION_OK" || { echo "MIGRATION_FAILED"; exit 1; }
