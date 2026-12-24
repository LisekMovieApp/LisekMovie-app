#!/usr/bin/env python3
"""Faza 51 in a real browser (Chromium, Playwright): the library problems in
Ostrzeżenia (counters, badge, dashboard line), the preview of a merge and the
merge, "merge all" with a copy of the database, "not a duplicate" and back, a
manual match and the editor from the list, the versions of a film (play,
take apart), a scan that does not bring a merged series back, the date added
of a library, and the same on a phone.

The duplicates are made the way older versions left them: one folder, two
spellings of a title. A metadata provider is a stand-in on this machine;
nothing leaves it. The database and folders are thrown away.

    python tools/phase51_ui_check.py --server …/lisek-server \\
        --database-url postgres://user:pass@localhost/postgres \\
        --web LisekMovie-Frontend --ffmpeg ffmpeg [--shots folder]
"""
import argparse, http.server, json, os, shutil, subprocess, sys, tempfile, threading, time, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402


class Nothing(http.server.BaseHTTPRequestHandler):
    """A TheTVDB that signs in and knows no title."""

    def answer(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        self.answer(200, {"data": {"token": "t"}})

    def do_GET(self):
        self.answer(200, {"data": []}) if self.path.startswith("/search") else self.answer(404, {})

    def log_message(self, *_):
        pass


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--ffmpeg", required=True)
    ap.add_argument("--shots")
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    database = "lisek_p51ui_" + uuid.uuid4().hex[:12]
    db_url = urllib.parse.urlunsplit(urllib.parse.urlsplit(args.database_url)._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    tvdb = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Nothing)
    threading.Thread(target=tvdb.serve_forever, daemon=True).start()
    procs, failed, total = [], [], 0

    def check(name, ok, detail=None):
        nonlocal total
        total += 1
        if not ok:
            failed.append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:500]}"), flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p51ui-") as tmp:
            root = Path(tmp)

            def clip(name, size, seconds=3):
                path = root / name
                subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", f"testsrc2=size={size}:rate=12:duration={seconds}", "-f", "lavfi", "-i", f"sine=duration={seconds}",
                                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+faststart", str(path)], check=True)
                return path.read_bytes()

            small, large = clip("small.mp4", "160x90"), clip("large.mp4", "1920x1080")
            shows, films = root / "seriale", root / "filmy"
            files = {shows / "Na ratunek 112" / f"Season 0{s}" / f"Na ratunek 112 S0{s}E0{e}.mp4": small for s in (1, 2) for e in (1, 2, 3)}
            files |= {
                shows / "Inny serial" / "Season 01" / "Inny serial S01E01.mp4": small,
                shows / "Zagubiony film (2010).mp4": small,
                shows / "Bez numeru" / "nagranie z wakacji.mp4": small,
                shows / "Spakowany serial" / "Spakowany.S01E01.rar": b"nic",
                films / "Alfa (2001)" / "Alfa (2001) 1080p.mp4": large,
                films / "alfa.2001.WEB.x264.mp4": small,
                films / "Beta (2002)" / "Beta (2002).mp4": small,
                films / "beta 2002.mp4": small,
                films / "Uszkodzony (2003)" / "Uszkodzony (2003).mkv": b"to nie jest film" * 4096,
            }
            for path, content in files.items():
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(content)
                os.utime(path, (time.time() - 30 * 86400,) * 2)
            # The server's pg_dump: the real one, or one that fails on request.
            real, failing, tools = shutil.which("pg_dump"), root / "pg_dump-fails", root / "bin"
            tools.mkdir()
            (tools / "pg_dump").write_text(f"""#!/bin/sh
[ -e '{failing}' ] && {{ echo 'pg_dump: error: aborting because of server version mismatch' >&2; exit 1; }}
exec {real or 'false'} "$@"
""")
            (tools / "pg_dump").chmod(0o755)
            can_dump = bool(real) and subprocess.run([real, "--schema-only", "-d", db_url], capture_output=True).returncode == 0
            print(f"pg_dump {'works' if can_dump else 'does not work'} with this database", flush=True)
            port, web_port = free_port(), free_port()
            env = os.environ | {"DATABASE_URL": db_url, "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off",
                                "LISEK_HW_AUTODETECT": "0", "LISEK_FFMPEG": args.ffmpeg, "LISEK_SETUP_CODE": "off", "LISEK_ALLOW_LOCAL_DOWNLOADS": "1",
                                "LISEK_PROVIDER_URL_TVDB": f"http://127.0.0.1:{tvdb.server_port}", "PATH": f"{tools}{os.pathsep}{os.environ['PATH']}"}
            log = open(root / "server.log", "w")
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=log, stderr=subprocess.STDOUT))
            wenv = os.environ | {"LISEK_API_URL": f"http://127.0.0.1:{port}", "PORT": str(web_port), "HOST": "127.0.0.1"}
            procs.append(subprocess.Popen([args.node, "server.js"], cwd=args.web, env=wenv, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT))
            web = f"http://127.0.0.1:{web_port}"
            token = None

            def call(path, method="GET", data=None):
                headers = {"Content-Type": "application/json"} | ({"Authorization": f'LisekMovie Token="{token}"'} if token else {})
                req = urllib.request.Request(web + path, method=method, headers=headers, data=None if data is None else json.dumps(data).encode())
                with urllib.request.urlopen(req, timeout=60) as r:
                    body = r.read()
                    return json.loads(body) if body and "json" in r.headers.get("Content-Type", "") else body

            for _ in range(300):
                try:
                    call("/api/health")
                    break
                except OSError:
                    time.sleep(.1)
            password = "Haslo-" + uuid.uuid4().hex
            call("/api/setup/finish", "POST", {"admin_username": "lemon", "admin_password": password, "ui_language": "pl"})
            token = call("/api/auth/login", "POST", {"username": "lemon", "password": password})["token"]
            for p in call("/api/admin/providers"):
                call(f"/api/admin/providers/{p['provider_key']}", "PUT", {"enabled": p["provider_key"] == "tvdb", "priority": p["priority"]})
            call("/api/admin/providers/tvdb/key", "PUT", {"api_key": "dobry-klucz-testowy"})

            def settled():
                for _ in range(300):
                    if not call("/api/admin/library-health/summary")["check"]["running"]:
                        return
                    time.sleep(.1)

            def scan(library):
                job = call(f"/api/admin/libraries/{library['id']}/scan", "POST", {})
                while job["status"] in ("queued", "running"):
                    time.sleep(.2)
                    job = call(f"/api/admin/scan-jobs/{job['id']}")
                settled()
                return job

            add = lambda name, kind, folder: call("/api/admin/libraries", "POST", {"name": name, "library_type": kind, "root_paths": [str(folder)], "save_metadata_in_media_folder": False})
            tv, movies = add("Seriale", "tv_shows", shows), add("Filmy", "movies", films)
            check("scans end", [scan(tv)["status"], scan(movies)["status"]] == ["completed"] * 2)
            series = lambda: psql(f"SELECT string_agg(title || ':' || episode_count, ', ' ORDER BY title COLLATE \"C\") FROM series WHERE library_id = '{tv['id']}' AND episode_count > 0")
            check("a new scan: one folder, one series", series() == "Inny serial:1, Na ratunek 112:6", series())
            # What an older version left behind: the second season under another
            # spelling, no keys, and somebody watching an episode of each.
            psql(f"UPDATE media_items SET title = 'Na Ratunek 112' WHERE file_path LIKE '%Season 02%' AND library_id = '{tv['id']}'; TRUNCATE series_keys")
            psql("INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, watched, favorite) "
                 "SELECT u.id, m.id, 1, 3, m.file_path LIKE '%Season 02%', false FROM users u, media_items m WHERE m.file_path LIKE '%112 S0_E01%' "
                 "ON CONFLICT (user_id, item_id) DO UPDATE SET watched = EXCLUDED.watched, position_seconds = EXCLUDED.position_seconds")
            check("the duplicates are there", series() == "Inny serial:1, Na Ratunek 112:3, Na ratunek 112:3", series())

            from playwright.sync_api import sync_playwright
            with sync_playwright() as pw:
                browser = pw.chromium.launch()
                page = browser.new_context(viewport={"width": 1280, "height": 1000}, locale="pl-PL").new_page()
                errors = []
                page.on("pageerror", lambda e: errors.append(str(e)[:300]))
                shot = lambda name: shots and page.screenshot(path=str(shots / f"{name}.png"), full_page=True)
                page.goto(web + "/login", wait_until="networkidle")
                page.locator("input[autocomplete=username]").fill("lemon")
                page.locator("input[type=password]").fill(password)
                page.locator("button[type=submit]").click()
                page.wait_for_url(web + "/", timeout=20_000)

                panel = page.get_by_test_id("library-health")
                group = lambda name: panel.locator(f"[data-group={name}]")
                count = lambda name: int(group(name).locator("[data-count]").inner_text())

                def opened(name):
                    head = group(name).locator("button[aria-expanded]").first
                    if head.get_attribute("aria-expanded") == "false":
                        head.click()
                    group(name).locator("li[data-issue]").first.wait_for(timeout=20_000)
                    return group(name)

                def recheck():
                    panel.get_by_test_id("health-recheck").click()
                    page.wait_for_function("() => document.querySelector('[data-testid=library-health]')?.getAttribute('aria-busy') === 'false'", timeout=30_000)
                    settled()
                    page.goto(web + "/admin/media/fallback", wait_until="networkidle")

                # ---- what is found ----
                page.goto(web + "/admin/media/fallback", wait_until="networkidle")
                recheck()
                counts = {g: count(g) for g in ("duplicates", "unmatched", "artwork", "read_errors", "naming")}
                check("panel: a counter for every group", counts["duplicates"] == 3 and counts["read_errors"] == 1 and counts["naming"] == 3 and counts["unmatched"] >= 5, counts)
                badge = page.get_by_test_id("files-badge")
                check("tab: the badge counts them", badge.count() == 1 and int(badge.first.inner_text()) >= 10, badge.all_inner_texts())
                page.wait_for_timeout(800)
                cut = badge.first.evaluate("e => { const strip = e.closest('.scroll-tabs').getBoundingClientRect(); return Math.round(e.getBoundingClientRect().right - strip.right); }")
                check("tab: the badge is not cut off", cut <= 0, cut)
                opened("duplicates")
                for name in ("read_errors", "naming", "unmatched"):
                    opened(name)
                shot("problemy")
                text = group("naming").inner_text()
                check("naming: a film among series, a file without a number, an empty folder", all(w in text for w in ("Wygląda na film", "nie ma numeru", "nie ma obsługiwanych")), text)
                check("unreadable: a reason in words", "Nie udało się odczytać pliku" in group("read_errors").inner_text(), group("read_errors").inner_text())
                page.goto(web + "/admin/dashboard", wait_until="networkidle")
                line = page.get_by_test_id("library-problems")
                line.wait_for(timeout=20_000)
                check("dashboard: how many problems there are", "Problemy z biblioteką:" in line.inner_text(), line.inner_text())

                # ---- a match by hand, the editor ----
                page.goto(web + "/admin/media/fallback", wait_until="networkidle")
                row = opened("unmatched").locator("li[data-issue]", has_text="Inny serial")
                row.get_by_role("button", name="Dopasuj ręcznie").click()
                dialog = page.get_by_role("dialog")
                dialog.wait_for(timeout=20_000)
                check("unmatched: Fix match opens with the title asked for", dialog.locator("input").first.input_value() == "Inny serial", dialog.locator("input").first.input_value())
                page.keyboard.press("Escape")
                dialog.wait_for(state="detached", timeout=10_000)
                row.get_by_role("button", name="Edytuj tytuł").click()
                dialog.wait_for(timeout=20_000)
                check("unmatched: the editor opens", dialog.is_visible())
                page.keyboard.press("Escape")
                dialog.wait_for(state="detached", timeout=10_000)

                # ---- not a duplicate, and back ----
                beta = opened("duplicates").locator("li[data-issue=duplicate_movie]", has_text="beta 2002")
                beta.get_by_role("button", name="To nie duplikat").click()
                beta.wait_for(state="detached", timeout=20_000)
                recheck()
                check("not a duplicate: it stays away after a check", count("duplicates") == 2, count("duplicates"))
                opened("ignored").locator("li[data-issue]").first.get_by_role("button", name="Pokaż znowu").click()
                page.wait_for_function("() => document.querySelector('[data-group=duplicates] [data-count]')?.textContent === '3'", timeout=20_000)
                check("not a duplicate: it can be shown again", True)

                # ---- a merge from its preview ----
                row = opened("duplicates").locator("li[data-issue=duplicate_series]")
                check("duplicates: the two spellings are certain", row.locator("[data-confidence=high]").count() == 1)
                row.get_by_test_id("merge").click()
                preview = page.get_by_test_id("merge-preview")
                preview.get_by_text("Która pozycja zostaje").wait_for(timeout=20_000)
                check("preview: a merge of series is said to be final", "nie da się cofnąć" in page.get_by_test_id("merge-reversible").inner_text())
                preview.locator("label", has_text="sezony: 1").locator("input[type=radio]").check()
                preview.get_by_text("wskazana przez Ciebie").wait_for(timeout=20_000)
                text = preview.inner_text()
                check("preview: what goes over and what stays", "3 odcinki przejdą" in text and "Żaden plik na dysku" in text and "Obejrzane: 1 wpis przejdzie" in text, text)
                shot("podglad-scalenia")
                check("preview: nothing has happened yet", "Na Ratunek 112:3" in series(), series())
                page.get_by_test_id("merge-confirm").click()
                page.get_by_test_id("merge-preview").wait_for(state="detached", timeout=30_000)
                settled()
                check("merge: one series with every episode", series() == "Inny serial:1, Na ratunek 112:6", series())
                check("merge: what was watched is kept", psql("SELECT count(*) FROM user_media_state s JOIN episodes e ON e.media_item_id = s.item_id WHERE s.watched") == "1")
                shot("po-scaleniu")
                scan(tv)
                check("a scan does not bring it back", series() == "Inny serial:1, Na ratunek 112:6", series())

                # ---- all certain ones, after a copy of the database ----
                page.goto(web + "/admin/media/fallback", wait_until="networkidle")
                page.get_by_test_id("merge-all").click()
                dialog = page.get_by_role("dialog")
                dialog.get_by_role("checkbox").nth(1).wait_for(timeout=20_000)
                shot("scal-wszystkie")
                # pg_dump is there and fails, as an older one does on a newer
                # server: nothing is merged before the administrator's word.
                failing.touch()
                page.get_by_test_id("merge-all-confirm").click()
                page.get_by_test_id("no-backup").wait_for(timeout=60_000)
                films_now = lambda: psql(f"SELECT string_agg(item_type || ':' || title, ', ' ORDER BY item_type, title) FROM media_items WHERE library_id = '{movies['id']}'")
                check("merge all: a copy that fails stops it", "version:" not in films_now() and page.get_by_test_id("merge-all-confirm").is_disabled(), films_now())
                shot("kopia-nieudana")
                failing.unlink()
                if can_dump:
                    dialog.get_by_role("button", name="Anuluj").click()
                    page.get_by_test_id("merge-all").click()
                    dialog.get_by_role("checkbox").nth(1).wait_for(timeout=20_000)
                else:
                    page.get_by_test_id("no-backup").get_by_role("checkbox").check()
                page.get_by_test_id("merge-all-confirm").click()
                page.get_by_test_id("merge-all-done").wait_for(timeout=60_000)
                copies = [p for p in (root / "config" / "backups").glob("*") if p.stat().st_size > 1000]
                check("merge all: a copy of the database first" if can_dump else "merge all: without a copy only when told so", len(copies) == int(can_dump), copies)
                shot("scalono-wszystkie")
                check("merge all: two films with a second file each", films_now().count("version:") == 2 and films_now().count("movie:") == 3, films_now())
                dialog.get_by_role("button", name="Zamknij").last.click()
                settled()
                page.goto(web + "/admin/media/fallback", wait_until="networkidle")
                check("merge all: no duplicates left", count("duplicates") == 0, count("duplicates"))
                panel.get_by_test_id("merge-log").locator("summary").click()
                panel.get_by_test_id("merge-log").locator("li").nth(2).wait_for(timeout=20_000)
                check("history: the three merges", panel.get_by_test_id("merge-log").locator("li").count() == 3)

                # ---- the versions of a film ----
                alfa = psql("SELECT id FROM media_items WHERE item_type = 'movie' AND title ILIKE 'alfa'")
                other = psql(f"SELECT id FROM media_items WHERE version_of = '{alfa}'")
                page.goto(f"{web}/media/{alfa}", wait_until="networkidle")
                versions = page.get_by_test_id("versions")
                versions.wait_for(timeout=20_000)
                shot("wersje-filmu")
                play = page.locator("a[data-nav-default]")
                check("versions: the item itself is played by default", f"/watch/{alfa}" in play.get_attribute("href"), play.get_attribute("href"))
                versions.get_by_role("radio").nth(1).check()
                page.wait_for_function("id => document.querySelector('a[data-nav-default]').href.includes('/watch/' + id)", arg=other, timeout=10_000)
                play.click()
                page.wait_for_function("() => { const v = document.querySelector('video'); return v && v.currentTime > 0.3; }", timeout=30_000)
                seen = page.evaluate("() => { const v = document.querySelector('video'); return [v.videoWidth, v.videoHeight]; }")
                height = int(psql(f"SELECT height FROM media_streams WHERE media_item_id = '{other}' AND stream_type = 'video'"))
                check("versions: the picked file plays", seen[1] == height, [seen, height])
                page.goto(f"{web}/media/{alfa}", wait_until="networkidle")
                page.get_by_test_id("split-version").click()
                page.get_by_text("osobną pozycją").wait_for(timeout=20_000)
                check("versions: taken apart again", psql(f"SELECT item_type FROM media_items WHERE id = '{other}'") == "movie")

                # ---- the date added ----
                page.goto(web + "/admin/libraries", wait_until="networkidle")
                page.locator("li", has_text="Filmy").get_by_role("button", name="Edytuj").click()
                page.get_by_test_id("added-date").select_option("scan")
                page.get_by_text("Przelicz daty istniejących pozycji").click()
                shot("data-dodania")
                page.get_by_test_id("recalculate-dates").click()
                before = psql(f"SELECT max(created_at) < now() - interval '20 days' FROM media_items WHERE library_id = '{movies['id']}'")
                page.get_by_role("dialog").last.get_by_role("button", name="Anuluj").click()
                check("dates: from the files after the first scan", before == "t", before)
                page.locator("select").last.select_option("scan")
                page.get_by_test_id("recalculate-dates").click()
                page.get_by_test_id("recalculate-confirm").click()
                page.get_by_text("Zmieniono dat").wait_for(timeout=20_000)
                check("dates: changed only when asked", psql(f"SELECT min(created_at) > now() - interval '1 day' FROM media_items WHERE library_id = '{movies['id']}'") == "t")
                page.get_by_role("dialog").get_by_role("button", name="Zapisz").click()
                page.get_by_role("dialog").wait_for(state="detached", timeout=20_000)
                check("dates: the choice is saved", psql(f"SELECT added_date FROM libraries WHERE id = '{movies['id']}'") == "scan")

                # ---- a phone ----
                page.set_viewport_size({"width": 390, "height": 844})
                page.goto(web + "/admin/media/fallback", wait_until="networkidle")
                for name in ("unmatched", "naming"):
                    opened(name)
                wide = page.evaluate("() => document.documentElement.scrollWidth - innerWidth")
                check("phone: the panel does not scroll sideways", wide <= 0, wide)
                shot("telefon-problemy")
                film = psql("SELECT version_of FROM media_items WHERE version_of IS NOT NULL")
                page.goto(f"{web}/media/{film}", wait_until="networkidle")
                page.get_by_test_id("versions").wait_for(timeout=20_000)
                wide = page.evaluate("() => document.documentElement.scrollWidth - innerWidth")
                check("phone: the versions do not either", wide <= 0, wide)
                shot("telefon-wersje")
                check("no page errors", not errors, errors)
                browser.close()
            check("no panics in the server log", "panicked" not in (root / "server.log").read_text(errors="replace"))
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            p.wait(timeout=20)
        tvdb.shutdown()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps({"passed": total - len(failed), "total": total, "failed": failed}, ensure_ascii=False))
    print("PHASE51_UI_FAILED" if failed else "PHASE51_UI_OK")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
