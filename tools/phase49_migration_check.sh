#!/usr/bin/env bash
# Faza 49 (audit F2-8): how long the newest migrations take on a big library.
# A database at schema 0049 gets 100 000 films (and as many progress rows and
# streams), then every newer migration is applied and timed, while a second
# connection reads media_items: the longest wait of a reader is the time the
# app would stand still. Fails over LIMIT_MS (default 10 000) for either.
#
# Usage: tools/phase49_migration_check.sh postgres://user:pass@host/postgres
set -euo pipefail
url=${1:?database url}
limit=${LIMIT_MS:-10000}
rows=${ROWS:-100000}
dir=$(cd "$(dirname "$0")/../LisekMovie-Backend" && pwd)
name="lisek_mig49_$$"
base=${url%/*}
psql "$url" -qXc "CREATE DATABASE $name"
work=$(mktemp -d)
trap 'touch "$work/stop"; wait || true; psql "$url" -qXc "DROP DATABASE IF EXISTS $name WITH (FORCE)"; rm -rf "$work"' EXIT
db="$base/$name"
run() { psql "$db" -qX1 -v ON_ERROR_STOP=1 "$@" > /dev/null; }
now() { date +%s%3N; }
for f in "$dir"/lisek-db/migrations/*.sql; do
  n=$((10#$(basename "$f" | cut -c1-4)))
  [ "$n" -gt 49 ] || run -f "$f" 2> "$work/err" || { cat "$work/err"; exit 1; }
done
run <<SQL
INSERT INTO users (id, username, password_hash) VALUES ('00000000-0000-4000-8000-000000000001', 'u', 'x');
INSERT INTO libraries (id, name, library_type, root_paths) VALUES ('00000000-0000-4000-8000-0000000000a1', 'Filmy', 'movies', '{/m}');
INSERT INTO media_items (library_id, item_type, title, file_path, metadata)
  SELECT '00000000-0000-4000-8000-0000000000a1', 'movie', 'Film ' || i, '/m/' || i || '.mkv', '{}' FROM generate_series(1, $rows) i;
INSERT INTO media_streams (media_item_id, stream_index, stream_type) SELECT id, 0, 'video' FROM media_items;
INSERT INTO user_media_state (user_id, item_id, position_seconds) SELECT '00000000-0000-4000-8000-000000000001', id, 1 FROM media_items;
SQL
psql "$db" -qXc "ANALYZE"
echo 0 > "$work/longest"
(
  while [ ! -e "$work/stop" ]; do
    s=$(now)
    psql "$db" -XqAtc "SELECT count(*) FROM media_items WHERE title = 'Film 5'" > /dev/null || true
    t=$(($(now) - s))
    [ "$t" -le "$(cat "$work/longest")" ] || echo "$t" > "$work/longest"
  done
) &
bad=0
for f in "$dir"/lisek-db/migrations/*.sql; do
  n=$((10#$(basename "$f" | cut -c1-4)))
  [ "$n" -gt 49 ] || continue
  s=$(now)
  run -f "$f"
  t=$(($(now) - s))
  echo "$(basename "$f"): $t ms"
  [ "$t" -le "$limit" ] || bad=1
done
touch "$work/stop"
wait
longest=$(cat "$work/longest")
echo "longest wait of a reader: $longest ms ($rows films)"
[ "$longest" -le "$limit" ] || bad=1
exit $bad
