"""Faza 49 in a real browser (Chromium, Playwright), on a fresh server:

* The first-run wizard wants the code from the server's console: without it
  /api/setup/* answers 403, and a wrong one is said to be wrong.
* The session cookie is HttpOnly: no script, page data or HTML holds the
  token, and everything still works with it (pages, pictures, sockets,
  watching a film with range requests, a password change, sign-out).
* A cookie from before the update keeps its session and becomes HttpOnly.
* A request forged by another site is refused; the cookie alone changes
  nothing.
* The security headers, the content security policy (no violation in the
  whole run) and a refused <iframe>.
* /iptv through the web app's address, with links to that address.
* TV: "Access" of a channel and the IPTV switches save.
* Playlists: "Dodaj do playlisty" in the "⋮" menu, a new playlist, its
  order, playing on to the next film, a missing file, somebody else's.

Usage: python tools/phase49_ui_check.py --server PATH --database-url URL --web LisekMovie-Frontend \\
       --ffmpeg ffmpeg [--node node] [--shots DIR]
"""
import argparse, http.server, json, os, re, shutil, socket, subprocess, sys, tempfile, threading, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port, wait_js  # noqa: E402


def lan_address():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        try:
            s.connect(("198.51.100.1", 9))  # sends nothing
            return s.getsockname()[0]
        except OSError:
            return "127.0.0.1"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--ffmpeg", required=True)
    ap.add_argument("--shots")
    # Not 127.0.0.1: checks of the page's address are looser for this machine
    # itself, so a browser elsewhere at home may see something else.
    ap.add_argument("--address", default=lan_address(), help="address the browser opens (default: this machine's in the local network)")
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    database = "lisek_p49ui_" + uuid.uuid4().hex[:12]
    db_url = urllib.parse.urlunsplit(urllib.parse.urlsplit(args.database_url)._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    report = {"failed": [], "total": 0}
    procs = []

    def check(name, ok, detail=None):
        report["total"] += 1
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:400]}"), flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p49ui-") as tmp:
            root = Path(tmp)
            film_file = root / "filmy" / "Lisi film (2020)" / "Lisi film (2020).mp4"
            film_file.parent.mkdir(parents=True)
            subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=20",
                            "-f", "lavfi", "-i", "sine=frequency=440:duration=20", "-c:v", "libvpx-vp9", "-b:v", "200k", "-deadline", "realtime",
                            "-pix_fmt", "yuv420p", "-c:a", "libopus", "-strict", "-2", str(film_file)], check=True)
            second_file = root / "filmy" / "Druga noc (2021)" / "Druga noc (2021).mp4"
            second_file.parent.mkdir()
            shutil.copy(film_file, second_file)
            for f in (film_file, second_file):
                os.utime(f, (time.time() - 600,) * 2)
            port, web_port = free_port(), free_port()
            env = os.environ.copy()
            for name in ("LISEK_SETUP_CODE", "LISEK_CSP"):
                env.pop(name, None)
            # The database from the environment, as in Docker: the wizard only
            # asks for the code and the administrator.
            env.update({"DATABASE_URL": db_url, "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off",
                        "LISEK_HW_AUTODETECT": "0", "LISEK_FFMPEG": args.ffmpeg})
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))
            wenv = os.environ.copy()
            wenv.pop("LISEK_CSP", None)
            wenv.update({"LISEK_API_URL": f"http://127.0.0.1:{port}", "PORT": str(web_port), "HOST": args.address})
            procs.append(subprocess.Popen([args.node, "server.js"], cwd=args.web, env=wenv, stdout=open(root / "web.log", "w"), stderr=subprocess.STDOUT))
            web = f"http://{args.address}:{web_port}"

            def call(path, method="GET", data=None, headers=None, base=web):
                h = dict(headers or {})
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(base + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
                try:
                    r = urllib.request.urlopen(req, timeout=60)
                except urllib.error.HTTPError as e:
                    r = e
                return r.status, r.read(), r.headers

            for _ in range(300):
                try:
                    if call("/api/health")[0] == 200:
                        break
                except OSError:
                    pass
                time.sleep(.1)

            password = "Haslo-" + uuid.uuid4().hex
            # ---- the wizard's code ----
            status = json.loads(call("/api/status")[1])
            check("setup: the status says a code is needed", status["setup_required"] and status["setup_code_required"], status)
            finish = {"admin_username": "intruz", "admin_password": password, "ui_language": "pl"}
            s, body, _ = call("/api/setup/finish", "POST", finish)
            check("setup: no code, no administrator", s == 403 and json.loads(body)["error_code"] == "setup_code_required", [s, body])
            target = {"host": "127.0.0.1", "port": 5432, "database": "x", "username": "x", "password": "x"}
            check("setup: no code, no database test", call("/api/setup/database/test", "POST", target)[0] in (400, 403))
            s, body, _ = call("/api/setup/finish", "POST", finish, {"X-Lisek-Setup-Code": "AAAA-AAAA"})
            check("setup: a wrong code is refused", s == 403 and json.loads(body)["error_code"] == "setup_code_invalid", [s, body])
            found = re.search(r"konfiguracji:\s+([0-9A-Z]{4}-[0-9A-Z]{4})", (root / "server.log").read_text())
            check("setup: the console shows the code", found is not None)
            code = found.group(1)
            logged = "".join(p.read_text(errors="replace") for p in (root / "config" / "logs").glob("*"))
            check("setup: the code is not kept in the log files", code not in logged and code.replace("-", "") not in logged)

            from playwright.sync_api import sync_playwright
            with sync_playwright() as pw:
                browser = pw.chromium.launch(args=["--autoplay-policy=no-user-gesture-required"])
                errors, violations, sent_tokens = [], [], []

                def watch(page):
                    page.on("pageerror", lambda e: errors.append(str(e)[:300]))
                    page.on("console", lambda m: violations.append(m.text[:300]) if "Content Security Policy" in m.text else None)
                    page.on("websocket", lambda w: w.on("framesent", lambda f: sent_tokens.append(str(f)[:200])))

                ctx = browser.new_context(viewport={"width": 1280, "height": 800}, locale="pl-PL")
                page = ctx.new_page()
                watch(page)
                page.goto(web + "/", wait_until="networkidle")
                check("wizard: a fresh server opens it", page.url.endswith("/setup"), page.url)
                page.get_by_role("button", name="Polski").click()
                page.get_by_role("button", name="Dalej").click()
                page.get_by_label("Nazwa użytkownika").fill("lemon")
                for i in range(2):
                    page.locator("input[type=password]").nth(i).fill(password)
                button = page.get_by_role("button", name="Utwórz konto")
                check("wizard: no code, no button", button.is_disabled())
                page.get_by_test_id("setup-code").fill("AAAA-AAAA")
                button.click()
                page.get_by_text("To nie jest kod wypisany przez serwer").wait_for(timeout=10_000)
                if shots:
                    page.screenshot(path=str(shots / "setup-code.png"))
                page.get_by_test_id("setup-code").fill(code.lower())
                button.click()
                page.wait_for_url(web + "/", timeout=20_000)
                check("wizard: the right code makes the administrator and signs in", psql("SELECT count(*) FROM users WHERE is_admin AND username = 'lemon'") == "1")
                check("wizard: over, the code opens nothing", call("/api/setup/finish", "POST", finish, {"X-Lisek-Setup-Code": code})[0] == 400)

                # ---- the cookie ----
                def session_cookie(context):
                    return next((c for c in context.cookies() if c["name"] == "lisek_session"), None)

                cookie = session_cookie(ctx)
                check("session: HttpOnly, SameSite=Lax, Path=/", cookie and cookie["httpOnly"] and cookie["sameSite"] == "Lax" and cookie["path"] == "/", cookie and {**cookie, "value": "…"})
                token = cookie["value"]

                def nowhere(page, label):
                    page.wait_for_load_state("networkidle")
                    where = page.evaluate("""() => JSON.stringify([document.cookie, document.documentElement.outerHTML, {...localStorage}, {...sessionStorage}])""")
                    check(f"{label}: the token is nowhere a script can read", token not in where)

                nowhere(page, "after the wizard")
                raw_page = ctx.request.get(web + "/").text()
                check("the HTML from the server has no token", token not in raw_page)
                api = lambda path, method="GET", data=None: (lambda r: json.loads(r[1]) if r[1] else None)(call(path, method, data, {"Authorization": f'LisekMovie Token="{token}"'}))
                lib = api("/api/admin/libraries", "POST", {"name": "Filmy", "library_type": "movies", "root_paths": [str(root / "filmy")], "save_metadata_in_media_folder": False})
                job = api(f"/api/admin/libraries/{lib['id']}/scan", "POST", {})
                while job["status"] not in ("completed", "failed"):
                    time.sleep(.2)
                    job = api(f"/api/admin/scan-jobs/{job['id']}")
                film = psql("SELECT id FROM media_items WHERE file_path LIKE '%Lisi film%'")
                second = psql("SELECT id FROM media_items WHERE file_path LIKE '%Druga noc%'")

                # ---- everything with the cookie ----
                page.goto(f"{web}/library/{lib['id']}", wait_until="networkidle")
                page.get_by_text("Lisi film").first.wait_for(timeout=20_000)
                page.goto(f"{web}/admin/dashboard", wait_until="networkidle")
                check("the admin panel opens", page.url.endswith("/admin/dashboard"), page.url)
                nowhere(page, "in the admin panel")
                check("sockets: signed in by the cookie", any('"cookie"' in f for f in sent_tokens) and not any(token in f for f in sent_tokens), sent_tokens[:3])
                page.goto(f"{web}/watch/{film}", wait_until="domcontentloaded")
                wait_js(page, "() => { const v = document.querySelector('video'); return v && v.currentTime > 1; }", timeout=60_000)
                check("a film plays", True)
                page.evaluate("() => { document.querySelector('video').currentTime = 12; }")
                wait_js(page, "() => document.querySelector('video').currentTime > 12.5", timeout=60_000)
                check("…and seeks", True)
                addresses = page.evaluate("performance.getEntriesByType('resource').map((r) => r.name)")
                check("no address carries the token", not any(token in a for a in addresses))

                # ---- TV: access and IPTV switches ----
                viewer = api("/api/admin/users", "POST", {"username": "widz", "password": password})["user"]["id"]
                channel = api("/api/admin/tv/channels", "POST", {"name": "Kanał testowy", "timezone": "UTC", "quality": "480p"})["id"]
                page.goto(f"{web}/admin/tv/channels/{channel}", wait_until="networkidle")
                page.get_by_role("radio", name="Zaawansowany").first.click()
                page.get_by_role("button", name="Dostęp").first.click()
                page.locator("input[name=access]").nth(1).check()
                page.get_by_test_id("access-users").get_by_label("widz").check()
                if shots:
                    page.screenshot(path=str(shots / "tv-access.png"))
                page.get_by_role("button", name="Zapisz", exact=True).first.click()
                for _ in range(50):
                    saved = next(c for c in api("/api/admin/tv/channels") if c["id"] == channel)["access"]
                    if saved["allowed_users"]:
                        break
                    time.sleep(.2)
                check("TV: a channel for chosen accounts", saved["allowed_users"] == [viewer], saved)
                page.goto(f"{web}/admin/tv/iptv", wait_until="networkidle")
                page.get_by_label(re.compile("lokaln", re.I)).first.check()
                for _ in range(50):
                    access = api("/api/admin/livetv/access")
                    if access["allow_local_downloads"]:
                        break
                    time.sleep(.2)
                check("TV: lists from the local network can be allowed", access["allow_local_downloads"] is True, access)

                # ---- playlists ----
                page.goto(f"{web}/media/{film}", wait_until="networkidle")
                page.get_by_test_id("more-menu").first.click()
                page.locator("[data-entry=add_to_playlist]").click()
                page.get_by_test_id("playlist-name").fill("Na weekend")
                if shots:
                    page.screenshot(path=str(shots / "playlist-picker.png"))
                page.get_by_role("button", name="Utwórz i dodaj").click()
                page.get_by_text("Dodano 1 pozycję").wait_for(timeout=10_000)
                playlist = psql("SELECT id FROM video_playlists WHERE name = 'Na weekend'")
                page.goto(f"{web}/media/{second}", wait_until="networkidle")
                page.get_by_test_id("more-menu").first.click()
                page.locator("[data-entry=add_to_playlist]").click()
                page.get_by_test_id("playlist-choices").get_by_text("Na weekend").click()
                page.get_by_text("Dodano 1 pozycję").first.wait_for(timeout=10_000)
                page.goto(f"{web}/playlists", wait_until="networkidle")
                check("playlists: the card counts two films", "2 pozycje" in page.get_by_test_id("playlists").inner_text(), page.get_by_test_id("playlists").inner_text())
                page.get_by_test_id("playlists").get_by_text("Na weekend").click()
                rows = page.get_by_test_id("playlist-items").locator("li")
                rows.nth(1).wait_for(timeout=10_000)
                order = lambda: psql(f"SELECT string_agg(m.title, ',' ORDER BY v.position) FROM video_playlist_items v JOIN media_items m ON m.id = v.media_item_id WHERE v.playlist_id = '{playlist}'")
                check("playlists: in the order they were added", order() == "Lisi film,Druga noc", order())
                rows.nth(0).drag_to(rows.nth(1))
                for _ in range(30):
                    if order() == "Druga noc,Lisi film":
                        break
                    time.sleep(.2)
                check("playlists: dragging a row changes the order", order() == "Druga noc,Lisi film", order())
                if shots:
                    page.screenshot(path=str(shots / "playlist.png"))
                    page.set_viewport_size({"width": 390, "height": 844})
                    page.wait_for_timeout(300)
                    page.screenshot(path=str(shots / "playlist-390.png"))
                    check("playlists: no sideways scroll at 390 px", page.evaluate("document.documentElement.scrollWidth - document.documentElement.clientWidth") <= 1)
                    page.set_viewport_size({"width": 1280, "height": 800})
                psql("DELETE FROM user_media_state")
                page.reload(wait_until="networkidle")
                page.get_by_test_id("playlist-play").click()
                page.wait_for_url(re.compile(f"/watch/{second}\\?playlist="), timeout=15_000)
                wait_js(page, "() => { const v = document.querySelector('video'); return v && v.currentTime > 0.5; }", timeout=60_000)
                page.evaluate("() => { const v = document.querySelector('video'); v.currentTime = Math.max(0, v.duration - 1.5); }")
                page.get_by_text("Następne w playliście").wait_for(timeout=30_000)
                page.get_by_role("button", name="Odtwórz teraz").click()
                page.wait_for_url(re.compile(f"/watch/{film}\\?playlist={playlist}"), timeout=15_000)
                check("playlists: the player goes on to the next film", True)
                psql(f"UPDATE media_items SET file_state = 'missing' WHERE id = '{film}'")
                page.goto(f"{web}/playlists/{playlist}", wait_until="networkidle")
                check("playlists: a missing file is marked", page.get_by_test_id("playlist-unavailable").count() == 1)
                psql("UPDATE media_items SET file_state = NULL; UPDATE users SET must_change_password = false")
                widz = json.loads(call("/api/auth/login", "POST", {"username": "widz", "password": password})[1])["token"]
                other = lambda path, method="GET", data=None: call(path, method, data, {"Authorization": f'LisekMovie Token="{widz}"'})[0]
                check("playlists: somebody else's does not exist", other(f"/api/playlists/{playlist}") == 404 and other(f"/api/playlists/{playlist}", "DELETE") == 404
                      and other(f"/api/playlists/{playlist}", "PUT", {"name": "Moje"}) == 404 and other(f"/api/playlists/{playlist}/items", "POST", {"item_id": film}) == 404)

                # ---- a new password, then signing out ----
                page.goto(f"{web}/change-password", wait_until="networkidle")
                fields = page.locator("input[type=password]")
                fields.nth(0).fill(password)
                password2 = "Nowe-" + uuid.uuid4().hex
                fields.nth(1).fill(password2)
                fields.nth(2).fill(password2)
                fields.nth(2).press("Enter")
                page.wait_for_url(web + "/", timeout=20_000)
                cookie = session_cookie(ctx)
                check("a new password: a new session, HttpOnly too", cookie and cookie["httpOnly"] and cookie["value"] != token)
                check("a new password: the old session is over", call("/api/auth/me", headers={"Authorization": f'LisekMovie Token="{token}"'})[0] == 401)
                token = cookie["value"]
                nowhere(page, "after the password change")
                page.get_by_label("Menu konta").first.click()
                page.get_by_role("menuitem", name="Wyloguj").click()
                page.wait_for_url(web + "/login", timeout=20_000)
                check("sign-out: the cookie is gone", session_cookie(ctx) is None)
                check("sign-out: the session is over", call("/api/auth/me", headers={"Authorization": f'LisekMovie Token="{token}"'})[0] == 401)

                # ---- signing in on the login page ----
                page.locator("input[autocomplete=username]").fill("lemon")
                page.locator("input[type=password]").fill(password2)
                page.locator("input[type=password]").press("Enter")
                page.wait_for_url(web + "/", timeout=20_000)
                cookie = session_cookie(ctx)
                token = cookie["value"]
                check("sign-in: HttpOnly", cookie["httpOnly"])
                nowhere(page, "after signing in")

                # Signing out while the server does not answer.
                page.route("**/api/auth/logout", lambda r: r.abort())
                page.get_by_label("Menu konta").first.click()
                page.get_by_role("menuitem", name="Wyloguj").click()
                page.wait_for_url(web + "/login", timeout=20_000)
                check("sign-out without the server: this browser still forgets", session_cookie(ctx) is None)
                page.goto(web + "/", wait_until="networkidle")
                check("…and stays signed out", page.url.endswith("/login"), page.url)

                # ---- a cookie of the version before ----
                old = browser.new_context(locale="pl-PL")
                old.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                old_page = old.new_page()
                watch(old_page)
                old_page.goto(web + "/my-list", wait_until="networkidle")
                cookie = session_cookie(old)
                check("update: the old cookie keeps its session", old_page.url.endswith("/my-list"), old_page.url)
                check("update: …and becomes HttpOnly", cookie["httpOnly"] and cookie["value"] == token)
                check("update: requests work at once", old_page.evaluate("async () => (await fetch('/api/auth/me', {headers: {Authorization: 'LisekMovie Token=cookie'}})).status") == 200)

                # ---- forged requests ----
                jar = {"Cookie": f"lisek_session={token}; lisek_signed_in=1"}
                word = {"Authorization": "LisekMovie Token=cookie"}
                me = lambda h, method="GET", path="/api/auth/me": call(path, method, None, h)[0]
                check("the cookie with the header is a session", me({**jar, **word}) == 200)
                check("the cookie alone is not", me(jar) == 401 and me(jar, "POST", "/api/auth/logout") == 401)
                check("another site's request is not", me({**jar, **word, "Origin": "https://evil.example"}, "POST", "/api/auth/sessions/revoke-others") == 401)
                check("…also when only the browser says so", me({**jar, **word, "Sec-Fetch-Site": "cross-site"}, "POST", "/api/auth/sessions/revoke-others") == 401)
                check("this site's request is", me({**jar, **word, "Origin": web, "Sec-Fetch-Site": "same-origin"}, "POST", "/api/auth/sessions/revoke-others") in (200, 204))

                # A real page of another site: a form post and a fetch.
                class Evil(http.server.BaseHTTPRequestHandler):
                    def do_GET(self):
                        body = (f"<form id=f method=post action='{web}/api/auth/logout' target=x></form><iframe name=x></iframe>"
                                f"<iframe id=clickjack src='{web}/login'></iframe>").encode()
                        self.send_response(200)
                        self.send_header("Content-Type", "text/html")
                        self.end_headers()
                        self.wfile.write(body)

                    def log_message(self, *a):
                        pass

                evil = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Evil)
                threading.Thread(target=evil.serve_forever, daemon=True).start()
                bad = old.new_page()
                refused = []
                bad.on("console", lambda m: refused.append(m.text))
                bad.goto(f"http://127.0.0.1:{evil.server_port}/", wait_until="load")
                bad.evaluate("() => document.getElementById('f').submit()")
                bad.wait_for_timeout(1000)
                outcome = bad.evaluate(f"""async () => {{ try {{ return (await fetch('{web}/api/auth/logout', {{method: 'POST', credentials: 'include', headers: {{Authorization: 'LisekMovie Token=cookie'}}}})).status }} catch (e) {{ return 'blocked' }} }}""")
                check("another page's fetch is blocked", outcome == "blocked", outcome)
                check("…its form changed nothing", me({**jar, **word}) == 200)
                check("the app does not open in another page's frame", any("frame" in t.lower() for t in refused), refused[:3])
                bad.close()
                evil.shutdown()

                # ---- /iptv through the web app ----
                key = json.loads(call("/api/admin/api-keys", "POST", {"name": "TV", "scopes": ["iptv"]}, {"Authorization": f'LisekMovie Token="{token}"'})[1])["key"]
                s, body, headers = call(f"/iptv/channels.m3u?key={key}")
                text = body.decode()
                check("/iptv: the channel list comes through the web app", s == 200 and text.startswith("#EXTM3U"), [s, text[:100]])
                links = re.findall(r"https?://[^/\s\"]+", text)
                check("/iptv: its links lead to the web app's address", links and all(x == web for x in links), sorted(set(links))[:3])
                check("/iptv: without the key nothing", call("/iptv/channels.m3u")[0] == 401)

                # ---- headers ----
                for path in ("/login", "/api/health", "/_app/version.json"):
                    h = call(path)[2]
                    check(f"headers of {path}", h["X-Content-Type-Options"] == "nosniff" and h["X-Frame-Options"] == "SAMEORIGIN" and h["Referrer-Policy"] and h["Permissions-Policy"], dict(h))
                csp = call("/login")[2]["Content-Security-Policy"] or ""
                scripts = next((d for d in csp.split("; ") if d.startswith("script-src")), "")
                check("CSP: scripts only from here, by nonce", "'nonce-" in scripts and "'unsafe-inline'" not in scripts and "'unsafe-eval'" not in scripts, csp)
                old.close()
                ctx.close()
                browser.close()
                check("no CSP violation in the whole run", not violations, violations[:3])
                check("no page errors", not errors, errors[:3])
            log = (root / "server.log").read_text()
            check("no panics in the server log", "panicked" not in log)
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            try:
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps({"passed": report["total"] - len(report["failed"]), "total": report["total"], "failed": report["failed"]}))
    print("PHASE49_UI_OK" if not report["failed"] else "PHASE49_UI_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
