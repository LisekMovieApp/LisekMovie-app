#!/usr/bin/env bash
# Faza 49: the checks a change must pass, by exit code. CI runs the same.
# Everything works on throw-away databases and servers on loopback.
#
#   tools/gates.sh SERVER DATABASE_URL [audit] [migration] [browser] [smoke] [scale]
#
#   audit      the scripts of the Faza 48 audit (tools/audit), the programs in examples/
#   migration  the newest migrations over 100 000 films
#   browser    Chromium: headers, CSP, sign-in, /iptv, metadata plugins,
#              library problems, API keys and notifications, readers with real files (needs LisekMovie-Frontend/build and Playwright)
#   smoke      the whole API end to end (about 10 minutes), a scan of 5000 files
#              in many naming conventions, the log lines of damaged files
#   scale      every list with 100 000 items (needs a superuser account)
# Without a name: audit, migration and browser.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
server=${1:?path of lisek-server}
db=${2:?postgres://user:password@host/postgres}
shift 2
[ $# -gt 0 ] || set -- audit migration browser
logs=${GATES_LOGS:-$(mktemp -d)}
mkdir -p "$logs"
ffmpeg=$(command -v ffmpeg) || { echo "ffmpeg is needed"; exit 2; }
ffprobe=$(command -v ffprobe) || { echo "ffprobe is needed"; exit 2; }
failed=0
gate() {
  local name=$1 start=$SECONDS code
  shift
  "$@" > "$logs/$name.log" 2>&1
  code=$?
  printf '%-28s exit %s  %ss\n' "$name" "$code" $((SECONDS - start))
  if [ "$code" -ne 0 ]; then
    failed=1
    tail -n 25 "$logs/$name.log"
  fi
}
common=(--server "$server" --database-url "$db")
web=(--web LisekMovie-Frontend)
for group in "$@"; do
  case $group in
    audit)
      gate web_crash_check python3 -B tools/audit/web_crash_check.py
      gate lockout_check python3 -B tools/audit/lockout_check.py "${common[@]}"
      gate extra_checks python3 -B tools/audit/extra_checks.py "${common[@]}"
      gate authz_matrix python3 -B tools/audit/authz_matrix.py "${common[@]}" --out "$logs/authz"
      gate bot_examples python3 -B tools/bot_example_check.py "${common[@]}" --ffmpeg "$ffmpeg"
      ;;
    migration)
      gate migration_100k bash tools/phase49_migration_check.sh "$db"
      ;;
    browser)
      gate phase49_ui python3 -B tools/phase49_ui_check.py "${common[@]}" "${web[@]}" --ffmpeg "$ffmpeg"
      gate phase50_ui python3 -B tools/phase50_ui_check.py "${common[@]}" "${web[@]}" --ffmpeg "$ffmpeg"
      gate phase51_ui python3 -B tools/phase51_ui_check.py "${common[@]}" "${web[@]}" --ffmpeg "$ffmpeg"
      gate phase52_ui python3 -B tools/phase52_ui_check.py "${common[@]}" "${web[@]}" --ffmpeg "$ffmpeg"
      gate phase53_ui python3 -B tools/phase53_ui_check.py "${common[@]}" "${web[@]}"
      gate readers python3 -B tools/phase33_reader_check.py "${common[@]}" "${web[@]}" --ffmpeg "$ffmpeg"
      gate ebook_navigation python3 -B tools/phase31_browser_probe.py "${common[@]}" "${web[@]}" --ffmpeg "$ffmpeg" --ffprobe "$ffprobe" --scenario ebook
      ;;
    smoke)
      gate smoke python3 -B tools/smoke_test.py "${common[@]}" --ffmpeg "$ffmpeg" --ffprobe "$ffprobe" --node "$(command -v node)"
      gate phase51_scan python3 -B tools/phase51_scan_check.py "${common[@]}" --ffmpeg "$ffmpeg" --ffprobe "$ffprobe"
      ;;
    scale)
      gate scale_100k python3 -B tools/audit/scale_check.py "${common[@]}" --out "$logs/scale"
      ;;
    *)
      echo "unknown group: $group"
      exit 2
      ;;
  esac
done
echo "logs: $logs"
exit $failed
