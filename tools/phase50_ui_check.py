#!/usr/bin/env python3
"""Faza 50 in a real browser (Chromium, Playwright): the plugins panel
(connection test, extended metadata switch), different season covers on the
series page, picking a season cover from the plugins and its survival of a
metadata refresh, and "Dane z wtyczek" in the editor.

TheTVDB is a stand-in on this machine (`LISEK_PROVIDER_URL_TVDB`); nothing
leaves it. The database and folders are thrown away.

    python tools/phase50_ui_check.py --server …/lisek-server \\
        --database-url postgres://user:pass@localhost/postgres \\
        --web LisekMovie-Frontend [--shots folder]
"""
import argparse, http.server, json, os, struct, subprocess, sys, tempfile, threading, time, urllib.parse, urllib.request, uuid, zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402

GOOD_KEY = "dobry-klucz-testowy"


def png(rgb, width=200, height=300):
    raw = b"".join(b"\0" + bytes(rgb) * width for _ in range(height))
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


COLOURS = {"series": (90, 90, 90), "s1": (200, 40, 40), "s2": (40, 160, 60), "other": (40, 80, 220)}


class Tvdb(http.server.BaseHTTPRequestHandler):
    def answer(self, status, body, kind="application/json"):
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        sent = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if sent.get("apikey") == GOOD_KEY:
            self.answer(200, {"data": {"token": "t"}})
        else:
            self.answer(401, {"message": "InvalidAPIKey"})

    def do_GET(self):
        base = f"http://127.0.0.1:{self.server.server_port}"
        path = urllib.parse.urlsplit(self.path).path
        art = lambda name: f"{base}/art/{name}.png"
        if path.startswith("/art/"):
            self.answer(200, png(COLOURS[path[5:-4]]), "image/png")
        elif path == "/search":
            self.answer(200, {"data": [{"tvdb_id": "77", "name": "Lisia saga", "year": "2020", "image_url": art("series")}]})
        elif path == "/series/77/extended":
            season = lambda i, n, image: {"id": i, "number": n, "type": {"id": 1, "type": "official"}, "image": image}
            cover = lambda name, i, lang, score: {"image": art(name), "thumbnail": art(name), "language": lang, "score": score, "type": 7, "seasonId": i, "width": 680, "height": 1000}
            self.answer(200, {"data": {
                "id": 77, "name": "Lisia saga", "image": art("series"), "year": "2020", "originalLanguage": "eng", "defaultSeasonType": 1,
                "genres": [{"id": 1, "name": "Drama"}], "status": {"id": 1, "name": "Continuing"},
                "trailers": [{"id": 1, "name": "Zwiastun", "url": "https://youtu.be/x", "language": "eng"}],
                "characters": [{"name": "Lis", "personName": "Jan Testowy", "peopleType": "Actor", "id": 1}],
                "seasons": [season(1, 1, art("s1")), season(2, 2, art("s2")), season(3, 3, None)],
                "artworks": [cover("s1", 1, "pol", 9), cover("other", 1, "eng", 5), cover("s2", 2, "pol", 9)],
                "translations": {"nameTranslations": [], "overviewTranslations": [{"language": "eng", "overview": "O lisach."}]}}})
        elif path.startswith("/series/77/episodes/"):
            self.answer(200, {"data": {"episodes": [{"seasonNumber": s, "number": 1, "name": f"Odcinek {s}", "overview": "O", "runtime": 1} for s in (1, 2, 3)]}, "links": {"next": None}})
        else:
            self.answer(404, {})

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
    database = "lisek_p50ui_" + uuid.uuid4().hex[:12]
    db_url = urllib.parse.urlunsplit(urllib.parse.urlsplit(args.database_url)._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    tvdb = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Tvdb)
    threading.Thread(target=tvdb.serve_forever, daemon=True).start()
    procs, failed, total = [], [], 0

    def check(name, ok, detail=None):
        nonlocal total
        total += 1
        if not ok:
            failed.append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:500]}"), flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p50ui-") as tmp:
            root = Path(tmp)
            clip = root / "clip.mp4"
            subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=160x90:rate=12:duration=2", "-pix_fmt", "yuv420p", str(clip)], check=True)
            for s in (1, 2, 3):
                f = root / "seriale" / "Lisia saga" / f"Season 0{s}" / f"Lisia saga S0{s}E01.mp4"
                f.parent.mkdir(parents=True)
                f.write_bytes(clip.read_bytes())
                os.utime(f, (time.time() - 600,) * 2)
            port, web_port = free_port(), free_port()
            env = os.environ | {"DATABASE_URL": db_url, "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off",
                                "LISEK_HW_AUTODETECT": "0", "LISEK_FFMPEG": args.ffmpeg, "LISEK_SETUP_CODE": "off", "LISEK_ALLOW_LOCAL_DOWNLOADS": "1",
                                "LISEK_PROVIDER_URL_TVDB": f"http://127.0.0.1:{tvdb.server_port}"}
            log = open(root / "server.log", "w")
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=log, stderr=subprocess.STDOUT))
            # The stand-in's pictures are plain http, which the policy of the
            # pages does not let in; the real ones are https.
            wenv = os.environ | {"LISEK_API_URL": f"http://127.0.0.1:{port}", "PORT": str(web_port), "HOST": "127.0.0.1", "LISEK_CSP": "off"}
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

            from playwright.sync_api import sync_playwright
            with sync_playwright() as pw:
                browser = pw.chromium.launch()
                page = browser.new_context(viewport={"width": 1280, "height": 900}, locale="pl-PL").new_page()
                errors = []
                page.on("pageerror", lambda e: errors.append(str(e)[:300]))
                shot = lambda name: shots and page.screenshot(path=str(shots / f"{name}.png"))
                page.goto(web + "/login", wait_until="networkidle")
                page.locator("input[autocomplete=username]").fill("lemon")
                page.locator("input[type=password]").fill(password)
                page.locator("button[type=submit]").click()
                page.wait_for_url(web + "/", timeout=20_000)

                # ---- plugins: the connection test ----
                page.goto(web + "/admin/plugins", wait_until="networkidle")
                row = page.locator("[data-provider=tvdb]")
                row.get_by_role("button", name="Konfiguruj").click()
                dialog = page.get_by_role("dialog")
                test = dialog.get_by_role("button", name="Testuj połączenie")
                check("plugins: without a key there is nothing to test", test.is_disabled())
                dialog.locator("input[type=password], input[type=text]").first.fill("zly-klucz-testowy")
                dialog.get_by_role("button", name="Zapisz i testuj").click()
                dialog.get_by_text("Dostawca odrzucił klucz").wait_for(timeout=20_000)
                check("plugins: a wrong key is named as such", True)
                shot("wtyczka-zly-klucz")
                time.sleep(5.2)  # one test per plugin in five seconds
                dialog.locator("input[type=password], input[type=text]").first.fill(GOOD_KEY)
                dialog.get_by_role("button", name="Zapisz i testuj").click()
                dialog.get_by_text("Połączenie działa").wait_for(timeout=20_000)
                check("plugins: a good key works", True)
                shot("wtyczka-dobry-klucz")
                page.goto(web + "/admin/plugins", wait_until="networkidle")
                check("plugins: the list says it works", row.get_by_text("Działa", exact=True).count() == 1, row.inner_text())
                check("plugins: aniDB and IMDb are marked experimental",
                      all(page.locator(f"[data-provider={k}]").get_by_text("Eksperymentalny").count() == 1 for k in ("anidb", "imdb")))
                shot("wtyczki")
                box = page.get_by_role("checkbox", name="Dodatkowe obrazy")
                check("extended metadata: off at first", not box.is_checked())
                box.check()
                page.wait_for_timeout(800)
                page.reload(wait_until="networkidle")
                check("extended metadata: the switch is kept", box.is_checked())
                box.scroll_into_view_if_needed()
                shot("rozszerzone-metadane")

                # ---- season covers ----
                lib = call("/api/admin/libraries", "POST", {"name": "Seriale", "library_type": "tv_shows", "root_paths": [str(root / "seriale")], "save_metadata_in_media_folder": False})
                job = call(f"/api/admin/libraries/{lib['id']}/scan", "POST", {})
                while job["status"] not in ("completed", "failed"):
                    time.sleep(.2)
                    job = call(f"/api/admin/scan-jobs/{job['id']}")
                item = psql("SELECT media_item_id FROM episodes ORDER BY season_number LIMIT 1")

                def is_cover(season, name):
                    """By colour: a chosen picture is stored encoded anew."""
                    seen = page.evaluate("""async (url) => {
                        const picture = await createImageBitmap(await (await fetch(url, { cache: 'no-store' })).blob());
                        const canvas = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d');
                        canvas.drawImage(picture, 0, 0, 1, 1);
                        return [...canvas.getImageData(0, 0, 1, 1).data].slice(0, 3);
                    }""", f"/api/media/{item}/seasons/{season}/poster")
                    return all(abs(a - b) <= 6 for a, b in zip(seen, COLOURS[name]))

                check("seasons: every one its own cover, the third the series'", is_cover(1, "s1") and is_cover(2, "s2") and is_cover(3, "series"))
                page.goto(f"{web}/media/{item}", wait_until="networkidle")
                page.wait_for_timeout(800)
                shown = page.evaluate("""() => [...document.querySelectorAll('img')].filter(i => /seasons\\/\\d+\\/poster/.test(i.src) && i.naturalWidth).map(i => i.src.match(/seasons\\/(\\d+)/)[1])""")
                check("seasons: the series page shows the three covers", set(shown) == {"1", "2", "3"}, shown)
                shot("serial-sezony")

                # ---- picking a cover ----
                page.goto(f"{web}/media/{item}/season/1", wait_until="networkidle")
                page.get_by_role("button", name="Więcej").first.click()
                page.get_by_role("menuitem", name="Edytuj sezon").click()
                page.get_by_role("button", name="Wybierz z wtyczek").click()
                choices = page.get_by_role("list", name="Wybierz z wtyczek").get_by_role("button")
                choices.first.wait_for(timeout=20_000)
                labels = [choices.nth(i).get_attribute("aria-label") for i in range(choices.count())]
                check("picker: both covers, the Polish one first", labels == ["pl · 680×1000 · TVDB", "en · 680×1000 · TVDB"], labels)
                page.wait_for_timeout(600)
                shot("wybor-okladki")
                choices.nth(1).click()
                page.get_by_text("Zapisano").first.wait_for(timeout=20_000)
                check("picker: the chosen cover is served", is_cover(1, "other"))
                call(f"/api/admin/media/{item}/refresh", "POST", {})
                page.wait_for_timeout(2500)
                check("picker: it survives a refresh, the others stay", is_cover(1, "other") and is_cover(2, "s2"))

                # ---- what the plugins sent ----
                page.goto(f"{web}/media/{item}", wait_until="networkidle")
                page.get_by_role("button", name="Więcej").first.click()
                page.get_by_role("menuitem", name="Edytuj metadane").click()
                page.get_by_text("Dane z wtyczek").click()
                page.get_by_text("Zwiastuny i wideo").wait_for(timeout=20_000)
                page.get_by_text("Zwiastuny i wideo").click()
                check("editor: the data by plugin", page.get_by_text("youtu.be/x").first.is_visible())
                page.get_by_text("Dane z wtyczek").scroll_into_view_if_needed()
                shot("dane-z-wtyczek")

                # ---- a phone ----
                page.set_viewport_size({"width": 390, "height": 844})
                page.goto(web + "/admin/plugins", wait_until="networkidle")
                wide = page.evaluate("() => document.documentElement.scrollWidth - innerWidth")
                check("phone: the plugins page does not scroll sideways", wide <= 0, wide)
                shot("telefon-wtyczki")
                check("no page errors", not errors, errors)
                browser.close()
            text = (root / "server.log").read_text(errors="replace")
            text += "".join(p.read_text(errors="replace") for p in (root / "config" / "logs").glob("*"))
            check("the keys are in no log", GOOD_KEY not in text and "zly-klucz" not in text)
            check("no panics in the server log", "panicked" not in text)
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            p.wait(timeout=20)
        tvdb.shutdown()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps({"passed": total - len(failed), "total": total, "failed": failed}, ensure_ascii=False))
    print("PHASE50_UI_FAILED" if failed else "PHASE50_UI_OK")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
