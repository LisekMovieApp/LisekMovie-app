#!/usr/bin/env bash
# Faza 46: migration 0050 on a database of Faza 45 with data. Applies
# 0001..0049, adds a library with a film, a viewer's progress and the server
# settings, applies 0050 and checks: the film and the progress are kept, the
# new columns are NULL (an old row reads as "present"), file_management
# defaults to {}, the new tables accept rows, the CHECK constraints refuse
# unknown states, and deleting the library removes its waiting re-uploads.
# Usage: tools/phase46_migration_check.sh postgres://user:pass@host
set -euo pipefail
BASE=${1:?postgres URL without database}
DB=lisek_mig46_$$
DIR=$(cd "$(dirname "$0")/../LisekMovie-Backend/lisek-db/migrations" && pwd)
psql "$BASE/postgres" -qc "CREATE DATABASE $DB" >/dev/null
trap 'psql "$BASE/postgres" -qc "DROP DATABASE IF EXISTS $DB WITH (FORCE)" >/dev/null' EXIT
for f in "$DIR"/00[0-3][0-9]_*.sql "$DIR"/004[0-9]_*.sql; do
  psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$f" >/dev/null
done
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -c "INSERT INTO users (id, username, password_hash, is_admin) VALUES ('00000000-0000-4000-8000-000000000001', 'admin', 'x', true);
  INSERT INTO server_settings (id, server_name) VALUES (true, 'Lisek') ON CONFLICT (id) DO UPDATE SET server_name = 'Lisek';
  INSERT INTO libraries (id, name, library_type, root_paths) VALUES ('00000000-0000-4000-8000-0000000000a1', 'Filmy', 'movies', ARRAY['/media/filmy']);
  INSERT INTO media_items (id, library_id, item_type, title, file_path, file_size) VALUES ('00000000-0000-4000-8000-0000000000b1', '00000000-0000-4000-8000-0000000000a1', 'movie', 'Lis', '/media/filmy/Lis.mkv', 1000);
  INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, favorite) VALUES ('00000000-0000-4000-8000-000000000001', '00000000-0000-4000-8000-0000000000b1', 90, 6000, true);" >/dev/null
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -1 -f "$DIR"/0050_*.sql >/dev/null
psql "$BASE/$DB" -q -v ON_ERROR_STOP=1 -c "INSERT INTO reupload_expectations (group_id, library_id, scope, item_type, title, old_path, mode, created_by_name, expires_at, status)
    VALUES (gen_random_uuid(), '00000000-0000-4000-8000-0000000000a1', 'movie', 'movie', 'Lis', '/media/filmy/Lis.mkv', 'keep_file', 'admin', now() + interval '7 days', 'waiting');
  INSERT INTO media_removed (id, library_id, item_type, title) VALUES (gen_random_uuid(), '00000000-0000-4000-8000-0000000000a1', 'movie', 'Stary');
  INSERT INTO scan_exclusions (library_id, file_path, title, created_by_name) VALUES ('00000000-0000-4000-8000-0000000000a1', '/media/filmy/X.mkv', 'X', 'admin');" >/dev/null
out=$(psql "$BASE/$DB" -qAt -c "SELECT
  (SELECT title || '|' || coalesce(file_state, 'null') || '|' || (reuploaded_at IS NULL) FROM media_items),
  (SELECT position_seconds || '|' || favorite FROM user_media_state),
  (SELECT file_management::text FROM server_settings),
  (SELECT count(*) FROM reupload_expectations WHERE status = 'waiting')")
bad1=$(psql "$BASE/$DB" -qAt -v ON_ERROR_STOP=0 -c "UPDATE media_items SET file_state = 'gone'" 2>&1 || true)
bad2=$(psql "$BASE/$DB" -qAt -v ON_ERROR_STOP=0 -c "UPDATE reupload_expectations SET status = 'maybe'" 2>&1 || true)
psql "$BASE/$DB" -q -c "DELETE FROM libraries" >/dev/null
left=$(psql "$BASE/$DB" -qAt -c "SELECT count(*) FROM reupload_expectations")
echo "$out / $left"
[ "$out" = "Lis|null|true|90|true|{}|1" ] && [ "$left" = "0" ] \
  && echo "$bad1" | grep -q "violates check constraint" && echo "$bad2" | grep -q "violates check constraint" \
  && echo "MIGRATION_OK" || { echo "MIGRATION_FAILED: $out / $left / $bad1 / $bad2"; exit 1; }
