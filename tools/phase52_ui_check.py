#!/usr/bin/env python3
"""Faza 52 in a real browser (Chromium, Playwright): API keys (a preset, the
key shown once, a limit that a scope cannot honour, changing the rights of a
key, its requests), notification targets (a webhook with its signing key, a
Discord target with the live preview, a test message, a pause and "resume"),
the log of deliveries, the settings, the tile and the alert of the main
panel, the same on a phone. Through the web app's proxy as well: the bot API,
its open stream, and that no other site's page may read it.

Discord and a webhook are stand-ins on this machine; nothing leaves it.

    python tools/phase52_ui_check.py --server .../lisek-server \\
        --database-url postgres://user:pass@localhost/postgres \\
        --web LisekMovie-Frontend --ffmpeg ffmpeg [--shots folder]
"""
import argparse, http.server, json, os, subprocess, sys, tempfile, threading, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402

DISCORD = "TajnyTokenDiscorda0123456789abcdefghijklmnop"


class Service(http.server.BaseHTTPRequestHandler):
    got, status = [], 200

    def do_POST(self):
        Service.got.append((self.path, dict(self.headers), self.rfile.read(int(self.headers.get("Content-Length", 0)))))
        self.send_response(Service.status)
        self.send_header("Content-Length", "0")
        self.end_headers()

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
    database = "lisek_p52ui_" + uuid.uuid4().hex[:12]
    db_url = urllib.parse.urlunsplit(urllib.parse.urlsplit(args.database_url)._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    service = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Service)
    threading.Thread(target=service.serve_forever, daemon=True).start()
    fake = f"http://127.0.0.1:{service.server_port}"
    procs, failed, total = [], [], 0

    def check(name, ok, detail=None):
        nonlocal total
        total += 1
        if not ok:
            failed.append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:500]}"), flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p52ui-") as tmp:
            root = Path(tmp)
            films, shows = root / "filmy", root / "seriale"
            for folder in (films / "Lis (2020)", shows / "Ranczo" / "Season 01"):
                folder.mkdir(parents=True)
            clip = films / "Lis (2020)" / "Lis (2020).mp4"
            subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=12:duration=2", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", str(clip)], check=True)
            (shows / "Ranczo" / "Season 01" / "Ranczo S01E01.mp4").write_bytes(clip.read_bytes())
            for f in root.rglob("*.mp4"):
                os.utime(f, (time.time() - 3600,) * 2)
            port, web_port = free_port(), free_port()
            env = os.environ | {"DATABASE_URL": db_url, "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off", "LISEK_HW_AUTODETECT": "0",
                                "LISEK_FFMPEG": args.ffmpeg, "LISEK_SETUP_CODE": "off", "LISEK_CORS_ORIGINS": "https://inna.example"}
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))
            wenv = os.environ | {"LISEK_API_URL": f"http://127.0.0.1:{port}", "PORT": str(web_port), "HOST": "127.0.0.1"}
            procs.append(subprocess.Popen([args.node, "server.js"], cwd=args.web, env=wenv, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT))
            web = f"http://127.0.0.1:{web_port}"
            token = None

            def raw(path, headers=None, base=web):
                try:
                    with urllib.request.urlopen(urllib.request.Request(base + path, headers=headers or {}), timeout=30) as r:
                        return r.status, dict(r.headers), r.read()
                except urllib.error.HTTPError as e:
                    return e.code, dict(e.headers), e.read()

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
            libraries = {}
            for name, kind, folder in (("Filmy", "movies", films), ("Seriale", "tv_shows", shows)):
                libraries[name] = call("/api/admin/libraries", "POST", {"name": name, "library_type": kind, "root_paths": [str(folder)], "save_metadata_in_media_folder": False})["id"]
                job = call(f"/api/admin/libraries/{libraries[name]}/scan", "POST", {})
                while job["status"] in ("queued", "running"):
                    time.sleep(.2)
                    job = call(f"/api/admin/scan-jobs/{job['id']}")

            from playwright.sync_api import sync_playwright, expect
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
                dialog = page.get_by_role("dialog")

                # --- API keys ---
                page.goto(web + "/admin/api", wait_until="networkidle")
                page.get_by_role("button", name="Nowy klucz").click()
                boxes = lambda: [c.locator("..").locator("code").inner_text() for c in dialog.locator("fieldset input[type=checkbox]:checked").all() if c.locator("..").locator("code").count()]
                check("the preset for a bot is chosen", sorted(boxes()) == ["events:read", "games:read", "media:recent"], boxes())
                shot("api-klucz-formularz")
                dialog.get_by_role("button", name="Tylko IPTV").click()
                dialog.get_by_label("Tylko wybrane", exact=False).first.check()
                check("a limit IPTV cannot honour is explained at once", "IPTV nie da się ograniczyć" in dialog.inner_text())
                dialog.get_by_role("button", name="Home Assistant").click()
                dialog.get_by_label("Wszystkie", exact=False).first.check()
                dialog.get_by_label("Nazwa klucza").fill("Dom")
                dialog.get_by_role("button", name="Wygeneruj klucz").click()
                key = page.get_by_test_id("new-key").inner_text()
                check("the key is shown, with a ready request", key.startswith("lsk_") and f"X-Lisek-Api-Key: {key}" in page.inner_text("main"))
                status, headers, body = raw("/api/bot/libraries", {"X-Lisek-Api-Key": key})
                check("the key works through the web app's address", status == 200 and [l["items"] for l in json.loads(body)["libraries"]] == [1, 1], body[:300])
                check("the folders are not in the answer", str(root).encode() not in body)
                page.reload(wait_until="networkidle")
                check("the key is never shown again", key not in page.content())
                page.get_by_role("row", name="Dom").get_by_role("button", name="Zmień").click()
                dialog.get_by_label("Tylko wybrane", exact=False).first.check()
                dialog.get_by_label("Filmy", exact=True).check()
                dialog.get_by_role("button", name="Zapisz").click()
                expect(dialog).to_have_count(0)
                row = page.get_by_role("row", name="Dom")
                expect(row).to_contain_text("Biblioteki: Filmy")
                body = raw("/api/bot/libraries", {"X-Lisek-Api-Key": key})[2]
                check("the same key sees one library now", [l["name"] for l in json.loads(body)["libraries"]] == ["Filmy"], body[:300])
                row.get_by_role("button", name="Żądania klucza Dom dzień po dniu").click()
                expect(page.get_by_role("list", name="Żądania w kolejnych dniach").locator("li")).to_have_count(14)
                shot("api-klucze")

                # --- Through the proxy ---
                status, headers, _ = raw("/api/bot/media/recent", {"X-Lisek-Api-Key": key})
                etag = headers.get("ETag") or headers.get("etag")
                check("an unchanged answer costs a 304", status == 200 and raw("/api/bot/media/recent", {"X-Lisek-Api-Key": key, "If-None-Match": etag})[0] == 304, headers)
                allowed = lambda path: {k.lower(): v for k, v in raw(path, {"Origin": "https://inna.example", "X-Lisek-Api-Key": key}, f"http://127.0.0.1:{port}")[1].items()}.get("access-control-allow-origin")
                check("another site's page may not read the bot API", (allowed("/api/health"), allowed("/api/bot/libraries")) == ("https://inna.example", None), (allowed("/api/health"), allowed("/api/bot/libraries")))
                stream = urllib.request.urlopen(urllib.request.Request(web + "/api/bot/events/stream?since_time=2020-01-01T00:00:00Z", headers={"X-Lisek-Api-Key": key}), timeout=20)
                lines = [stream.readline().decode() for _ in range(3)]
                check("the open stream passes through the web app at once", stream.headers["Content-Type"] == "text/event-stream" and any("library.scan_completed" in l for l in lines), lines)
                stream.close()

                # --- Targets ---
                page.goto(web + "/admin/notifications", wait_until="networkidle")
                check("nothing is sent before a target is made", "Nic nie jest nigdzie wysyłane" in page.inner_text("main"))
                page.get_by_role("button", name="Dodaj cel").click()
                dialog.get_by_role("button", name="Webhook", exact=True).click()
                dialog.get_by_label("Nazwa", exact=True).fill("Dom")
                dialog.get_by_label("Adres webhooka").fill(f"{fake}/hook/tajna-sciezka")
                dialog.get_by_role("button", name="Zapisz").click()
                expect(dialog.get_by_role("alert")).to_contain_text("sieci lokalnej")
                check("an address in the local network is refused by default", True)
                page.keyboard.press("Escape")
                dialog.get_by_role("button", name="Zamknij bez zapisu").click()
                page.get_by_role("button", name="Ustawienia", exact=True).click()
                page.get_by_label("Zezwól na adresy w sieci lokalnej", exact=False).check()
                page.get_by_label("Okno zbierania (s)").fill("0")
                page.get_by_label("Publiczny adres serwera", exact=False).fill("https://lisek.example.com/")
                shot("powiadomienia-ustawienia")
                page.get_by_role("button", name="Zapisz").click()
                expect(page.get_by_text("Zapisano.")).to_be_visible()
                page.get_by_role("button", name="Cele", exact=True).click()

                page.get_by_role("button", name="Dodaj cel").click()
                dialog.get_by_role("button", name="Webhook", exact=True).click()
                dialog.get_by_label("Nazwa", exact=True).fill("Dom")
                dialog.get_by_label("Adres webhooka").fill(f"{fake}/hook/tajna-sciezka")
                dialog.get_by_role("button", name="Zapisz").click()
                signing = page.get_by_test_id("signing-key").inner_text()
                check("the signing key is shown once", signing.startswith("lsw_"))

                page.get_by_role("button", name="Dodaj cel").click()
                dialog.get_by_label("Nazwa", exact=True).fill("Kanał filmowy")
                dialog.get_by_label("Adres webhooka").fill(f"{fake}/api/webhooks/123456/{DISCORD}")
                preview = dialog.get_by_test_id("preview")
                expect(preview).to_contain_text("Nowy film: Lis w mieście (2026)")
                template = dialog.get_by_role("textbox", name="Własna treść")
                template.fill("Dziś w kinie: ")
                dialog.get_by_role("button", name="{tytuł}").click()
                expect(preview).to_contain_text("Dziś w kinie: Lis w mieście")
                template.fill("{haslo}")
                expect(preview).to_contain_text("nieznanej zmiennej: haslo")
                check("the preview follows the template and names a wrong variable", True)
                template.fill("Dziś w kinie: {tytuł} ({rok})")
                expect(preview).to_contain_text("Dziś w kinie: Lis w mieście (2026)")
                shot("powiadomienia-cel")
                dialog.get_by_role("button", name="Zapisz").click()
                expect(dialog).to_have_count(0)
                discord = page.get_by_test_id("target").filter(has_text="Kanał filmowy")
                check("the saved address is masked", "•••" in discord.inner_text() and DISCORD not in page.content() and "tajna-sciezka" not in page.content(), discord.inner_text())
                discord.get_by_role("button", name="Wyślij próbną wiadomość").click()
                expect(discord.get_by_role("status")).to_contain_text("Wysłano")
                got = json.loads(Service.got[-1][2])
                check("the test message arrives, and can mention nobody", got["embeds"][0]["title"].startswith("Wiadomość próbna") and got["allowed_mentions"] == {"parse": []}, got)
                Service.status = 404
                discord.get_by_role("button", name="Wyślij próbną wiadomość").click()
                expect(discord.get_by_role("status")).to_contain_text("404")
                Service.status, Service.got = 200, []

                # A new film: both targets, then a target that is gone.
                insert = lambda title: psql(f"INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ('{libraries['Filmy']}', 'movie', '{title}', '/{title}.mkv', '{{\"year\": 2026}}')")
                insert("Pies")
                for _ in range(200):
                    if len(Service.got) >= 2:
                        break
                    time.sleep(.1)
                titles = sorted(json.loads(b).get("title") or json.loads(b)["embeds"][0]["title"] for _, _, b in Service.got)
                check("a new film reaches both within seconds, each in its words", titles == ["Dziś w kinie: Pies (2026)", "Nowy film: Pies (2026)"], titles)
                Service.status = 404
                insert("Kot")
                for _ in range(200):
                    if psql("SELECT count(*) FROM notify_targets WHERE paused_at IS NOT NULL") == "2":
                        break
                    time.sleep(.1)
                page.goto(web + "/admin/dashboard", wait_until="networkidle")
                expect(page.get_by_test_id("paused-target").first).to_contain_text("wstrzymany")
                numbers = page.get_by_test_id("integration-numbers")
                expect(numbers).to_contain_text("Klucze API")
                check("the main panel says so, and counts keys and targets", numbers.locator("dd").first.inner_text() == "1", numbers.inner_text())
                shot("panel-integracje")
                Service.status = 200
                page.goto(web + "/admin/notifications", wait_until="networkidle")
                discord = page.get_by_test_id("target").filter(has_text="Kanał filmowy")
                expect(discord).to_contain_text("Wstrzymany po serii błędów")
                shot("powiadomienia-cele")
                Service.got = []
                discord.get_by_role("button", name="Wznów").click()
                for _ in range(200):
                    if any("Kot" in b.decode() for _, _, b in Service.got):
                        break
                    time.sleep(.1)
                check("after \"resume\" what waited is sent", any("Kot" in b.decode() for _, _, b in Service.got), Service.got)
                page.get_by_role("button", name="Dziennik dostaw").click()
                log = page.get_by_test_id("deliveries")
                expect(log).to_contain_text("Wysłano")
                rows = log.locator("tbody tr").count()
                check("the log lists every event for every target", rows == 4, rows)
                shot("powiadomienia-dziennik")
                log.locator("tbody tr").first.get_by_role("button", name="Usuń").click()
                expect(log.locator("tbody tr")).to_have_count(3)

                # --- A phone ---
                phone = browser.new_context(**pw.devices["Pixel 7"], locale="pl-PL", storage_state=page.context.storage_state()).new_page()
                phone.on("pageerror", lambda e: errors.append("phone: " + str(e)[:300]))
                for path in ("/admin/api", "/admin/notifications"):
                    phone.goto(web + path, wait_until="networkidle")
                    phone.locator("main button", has_text="Nowy klucz" if path.endswith("api") else "Dodaj cel").first.click()
                    phone.wait_for_timeout(400)
                    wide = phone.evaluate("[document.documentElement.scrollWidth, innerWidth, document.querySelector('[data-testid=modal-body]').scrollWidth - document.querySelector('[data-testid=modal-body]').clientWidth]")
                    check(f"{path} fits a phone, the form too", wide[0] <= wide[1] and wide[2] <= 0, wide)
                    if shots:
                        phone.screenshot(path=str(shots / f"telefon{path.replace('/', '-')}.png"))
                check("no script errors", not errors, errors)
                browser.close()
            log = (root / "server.log").read_text(errors="replace")
            check("no key, token or address in the server's log", all(s not in log for s in (key, signing, DISCORD, "tajna-sciezka")) and "panicked" not in log)
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            try:
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()
        service.shutdown()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(f"{total - len(failed)} of {total} checks passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
