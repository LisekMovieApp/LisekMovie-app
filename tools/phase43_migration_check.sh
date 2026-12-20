#!/usr/bin/env bash
# Faza 43: migration 0048 on a database of Faza 42 with data. Applies
# 0001..0047, adds an account and server settings, applies 0048 and checks:
# the settings row is kept and gets update_check = true / channel stable,
# the audit and panel-settings tables are empty and accept rows, deleting
# an account keeps its audit entries (admin_id set to NULL).
# Usage: tools/phase43_migration_check.sh postgres://user:pass@host
set -euo pipefail
BASE=${1:?postgres URL without database}
DB=lisek_mig43_$$
DIR=$(cd "$(dirname "$0")/../LisekMovie-Backend/lisek-db/migrations" && pwd)
psql "$BASE/postgres" -qc "CREATE DATABASE $DB" >/dev/null
trap 'psql "$BASE/postgres" -qc "DROP DATABASE IF EXISTS $DB WITH (FORCE)" >/dev/null' EXIT
for f in "$DIR"/00[0-3][0-9]_*.sql "$DIR"/004[0-7]_*.sql; do
  psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$f" >/dev/null
done
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -c "INSERT INTO users (id, username, password_hash, is_admin) VALUES ('00000000-0000-4000-8000-000000000001', 'admin', 'x', true);
  INSERT INTO server_settings (id, server_name) VALUES (true, 'Lisek') ON CONFLICT (id) DO UPDATE SET server_name = 'Lisek';" >/dev/null
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$DIR"/0048_*.sql >/dev/null
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -c "INSERT INTO admin_audit (admin_id, admin_name, action, target, outcome) VALUES ('00000000-0000-4000-8000-000000000001', 'admin', 'remote_pause', 'session x', 'ok:1');
  INSERT INTO admin_dashboard_settings (user_id, settings) VALUES ('00000000-0000-4000-8000-000000000001', '{\"collapsed\": [\"tv\"]}');
  DELETE FROM users WHERE username = 'admin';" >/dev/null
out=$(psql "$BASE/$DB" -qAt -c "SELECT
  (SELECT server_name || '|' || update_check || '|' || update_channel FROM server_settings),
  (SELECT count(*) || '|' || bool_and(admin_id IS NULL) || '|' || min(admin_name) FROM admin_audit),
  (SELECT count(*) FROM admin_dashboard_settings)")
bad=$(psql "$BASE/$DB" -qAt -v ON_ERROR_STOP=0 -c "UPDATE server_settings SET update_channel = 'nightly'" 2>&1 || true)
echo "$out"
[ "$out" = "Lisek|true|stable|1|true|admin|0" ] && echo "$bad" | grep -q "violates check constraint" && echo "MIGRATION_OK" || { echo "MIGRATION_FAILED: $out / $bad"; exit 1; }
