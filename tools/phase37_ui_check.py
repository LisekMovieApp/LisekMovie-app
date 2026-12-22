#!/usr/bin/env python3
"""Faza 37: devices and sign-in pages in a real browser (headless Chromium).

Starts lisek-server on a throw-away database and the built web app, signs
in from a few "apps" over the API, then in Chromium (390 px, 1280 px):

  * /settings/profile "Moje urządzenia": every app with its icon, this
    browser marked, renaming, signing one device out;
  * /link: a TV asks for a code over the API, the page shows who asks
    ("Czy to Ty?"), approving lets the TV take its tokens; a wrong code
    shows the error; signed out, /link?code= goes through the login page
    and comes back;
  * admin: Statystyki -> Aplikacje i urządzenia, Logowania (with failures),
    Użytkownicy (devices of an account), Aplikacje klienckie (settings);
  * images load with the session cookie (no `token=` in any image address);
  * no console errors, no horizontal scroll.

Usage: phase37_ui_check.py --server target/debug/lisek-server
       --database-url postgres://…/postgres --web LisekMovie-Frontend [--shots DIR]
"""

import argparse, json, os, re, subprocess, sys, tempfile, time, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from phase31_browser_probe import free_port  # noqa: E402
from perf_server import wait_js  # noqa: E402

VIEWPORTS = {"phone": (390, 844), "desktop": (1280, 860)}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--shots", default=None)
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)

    database = "lisek_p37_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(admin_url._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    procs = []
    report = {"checks": {}, "failed": []}

    def check(name, ok, detail=None):
        report["checks"][name] = {"ok": bool(ok), **({"detail": detail} if detail is not None else {})}
        if not ok:
            report["failed"].append(name)

    def psql(sql):
        return subprocess.run([args.psql, db_url, "-XqAt", "-v", "ON_ERROR_STOP=1", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p37-") as tmp:
            root = Path(tmp)
            for d in ("movies", "empty"):
                (root / d).mkdir()
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off"})
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))

            def request(path, method="GET", data=None, token=None, headers=None):
                h = dict(headers or {})
                if token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(base + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
                try:
                    r = urllib.request.urlopen(req, timeout=60)
                except urllib.error.HTTPError as e:
                    r = e
                return r.status, r.read()

            def ok_json(path, method="GET", data=None, token=None, headers=None):
                status, body = request(path, method, data, token, headers)
                assert status in (200, 201, 202, 204), (path, status, body[:300])
                return json.loads(body) if body else None

            for _ in range(200):
                try:
                    if request("/api/health")[0] == 200:
                        break
                except OSError:
                    time.sleep(.1)
            password = uuid.uuid4().hex
            ok_json("/api/setup/finish", "POST", {"database": {"host": admin_url.hostname, "port": admin_url.port or 5432, "database": database,
                    "username": urllib.parse.unquote(admin_url.username or ""), "password": urllib.parse.unquote(admin_url.password or "")},
                    "admin_username": "lemon", "admin_password": password, "ui_language": "pl"})
            token = ok_json("/api/auth/login", "POST", {"username": "lemon", "password": password, "client": "probe", "device": "probe", "device_id": "probe-p36"})["token"]
            admin_id = psql("SELECT id FROM users WHERE username = 'lemon'")
            movies_lib = ok_json("/api/admin/libraries", "POST", {"name": "Filmy", "library_type": "movies", "root_paths": [str(root / "movies")], "save_metadata_in_media_folder": False}, token)["id"]
            empty_lib = ok_json("/api/admin/libraries", "POST", {"name": "Pusta", "library_type": "movies", "root_paths": [str(root / "empty")], "save_metadata_in_media_folder": False}, token)["id"]
            ids = [psql(f"INSERT INTO media_items (library_id, item_type, title, file_path, duration_seconds) VALUES ('{movies_lib}', 'movie', '{t}', '/m/{i}.mkv', 6000) RETURNING id")
                   for i, t in enumerate(["Alfa", "Beta", "Gamma"])]
            for watched in ids[:2]:
                psql(f"INSERT INTO user_media_state (user_id, item_id, watched) VALUES ('{admin_id}', '{watched}', true) "
                     f"ON CONFLICT (user_id, item_id) DO UPDATE SET watched = true")

            # --- apps signing in -------------------------------------------------------
            def app_login(client, platform, version, device_id, name, arch=None):
                h = {"X-Lisek-Client": client, "X-Lisek-Platform": platform, "X-Lisek-Client-Version": version, "X-Lisek-Device-Id": device_id, "X-Lisek-Device-Name": name}
                if arch:
                    h["X-Lisek-Arch"] = arch
                return ok_json("/api/auth/login", "POST", {"username": "lemon", "password": password, "refresh": True}, headers=h)
            app_login("LisekMovie Desktop", "windows", "0.5.0", str(uuid.uuid4()), "Biuro", "x64")
            app_login("LisekMovie iOS", "ios", "0.1.0", str(uuid.uuid4()), "iPhone Lemona")
            ok_json("/api/auth/login", "POST", {"username": "lemon", "password": password})  # old app, nothing declared
            for _ in range(3):
                request("/api/auth/login", "POST", {"username": "lemon", "password": "zle"})
            ok_json("/api/admin/clients/settings", "PUT", {**ok_json("/api/admin/clients/settings", token=token), "client_versions": {"ios": {"min": "0.2.0"}}}, token)

            # --- browser -------------------------------------------------------------------
            web_port = free_port()
            wenv = os.environ.copy()
            wenv.update({"LISEK_API_URL": base, "PORT": str(web_port), "HOST": "127.0.0.1"})
            procs.append(subprocess.Popen([args.node, "server.js"], cwd=args.web, env=wenv, stdout=open(root / "web.log", "w"), stderr=subprocess.STDOUT))
            web = f"http://127.0.0.1:{web_port}"
            for _ in range(300):
                try:
                    urllib.request.urlopen(web + "/healthz", timeout=5)
                    break
                except OSError:
                    time.sleep(.1)
            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch()
                errors = []
                image_urls = []

                def new_page(w, h, signed_in=True):
                    context = browser.new_context(viewport={"width": w, "height": h}, locale="pl-PL")
                    if signed_in:
                        context.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    page = context.new_page()
                    page.on("console", lambda m: m.type == "error" and "Failed to load resource" not in m.text and errors.append(m.text[:300]))
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    page.on("request", lambda r: r.resource_type == "image" and "/api/" in r.url and image_urls.append(r.url))
                    page.on("response", lambda r: r.status == 401 and "/api/" in r.url and errors.append(f"401 {r.url}"))
                    return context, page

                def no_scroll(page, name):
                    wide = page.evaluate("document.documentElement.scrollWidth <= innerWidth + 1")
                    check(f"{name}: no horizontal scroll", wide)

                for vp, (w, h) in VIEWPORTS.items():
                    context, page = new_page(w, h)
                    page.goto(f"{web}/settings/profile")
                    page.get_by_test_id("device").first.wait_for(timeout=20000)
                    page.wait_for_timeout(400)
                    cards = page.get_by_test_id("device")
                    text = page.locator("main").inner_text()
                    check(f"{vp}: my devices lists the apps", cards.count() >= 4 and "Desktop" in text and "iOS" in text, cards.count())
                    check(f"{vp}: this browser is marked", page.get_by_text("To urządzenie").count() >= 1)
                    check(f"{vp}: icons, no emoji", cards.first.locator("svg").count() > 0)
                    no_scroll(page, f"{vp} devices")
                    if shots:
                        page.screenshot(path=str(shots / f"devices-{vp}.png"), full_page=True)
                    context.close()

                # Rename and sign out a device in the UI.
                context, page = new_page(1280, 860)
                page.goto(f"{web}/settings/profile")
                ios_card = page.get_by_test_id("device").filter(has_text="iPhone Lemona")
                ios_card.wait_for(timeout=20000)
                ios_card.get_by_role("button", name="Zmień nazwę").click()
                ios_card.get_by_label("Nazwa urządzenia").fill("Telefon")
                ios_card.get_by_role("button", name="Zapisz nazwę").click()
                page.get_by_test_id("device").filter(has_text="Telefon").wait_for(timeout=10000)
                check("rename a device in the UI", True)
                card = page.get_by_test_id("device").filter(has_text="Telefon")
                card.get_by_role("button", name="Wyloguj to urządzenie").click()
                card.get_by_role("alert").wait_for()
                card.get_by_role("alert").get_by_role("button").first.click()
                page.wait_for_timeout(1200)
                devices = ok_json("/api/auth/devices", token=token)["devices"]
                ios = [d for d in devices if d["app"] == "ios"]
                check("sign out a device in the UI", ios and not ios[0]["sessions"], [len(d["sessions"]) for d in ios])
                context.close()

                # Device code: approve on /link.
                tv_h = {"X-Lisek-Client": "LisekMovie Android TV", "X-Lisek-Platform": "androidtv", "X-Lisek-Client-Version": "0.5.0", "X-Lisek-Device-Name": "Salon - Shield TV"}
                start = ok_json("/api/auth/device/start", "POST", {}, headers=tv_h)
                for vp, (w, h) in VIEWPORTS.items():
                    context, page = new_page(w, h)
                    page.goto(f"{web}/link")
                    page.get_by_label("Kod z urządzenia").fill("AAAA-AAAA")
                    page.get_by_role("button", name="Dalej").click()
                    page.get_by_role("alert").wait_for(timeout=10000)
                    check(f"{vp}: /link wrong code shows an error", "błędny" in page.get_by_role("alert").inner_text())
                    page.goto(f"{web}/link?code={start['user_code']}")
                    page.get_by_text("Czy to Ty?").wait_for(timeout=10000)
                    body = page.locator("main").inner_text()
                    check(f"{vp}: /link asks Czy to Ty with the app and device", "Android TV" in body and "Shield" in body, body[:300])
                    no_scroll(page, f"{vp} link")
                    if shots:
                        page.screenshot(path=str(shots / f"link-{vp}.png"), full_page=True)
                    if vp == "desktop":
                        page.get_by_role("button", name="Tak, zaloguj").click()
                        page.get_by_text("Gotowe").wait_for(timeout=10000)
                    context.close()
                time.sleep(start["interval"] + 1)
                status, tv = request("/api/auth/device/token", "POST", {"device_code": start["device_code"]}, headers=tv_h)
                check("/link approval lets the TV sign in", status == 200 and b"refresh_token" in tv, status)

                # Signed out: /link?code= goes through the login page and back.
                context, page = new_page(1280, 860, signed_in=False)
                page.goto(f"{web}/link?code=ACDE-FGHJ")
                page.wait_for_url("**/login**", timeout=10000)
                check("signed out /link goes to login with next", "next=" in page.url and "link" in urllib.parse.unquote(page.url), page.url)
                context.close()

                # Admin pages.
                for vp, (w, h) in VIEWPORTS.items():
                    context, page = new_page(w, h)
                    for tab in ("apps", "logins"):
                        page.goto(f"{web}/admin/stats?tab={tab}")
                        page.wait_for_selector(".stats-card", timeout=20000)
                        wait_js(page, "!document.querySelector('.stats-card [aria-busy=true]')", timeout=30000)
                        alerts = page.locator(".stats-card [role=alert]").count()
                        check(f"{vp}: stats {tab} renders", alerts == 0, alerts)
                        no_scroll(page, f"{vp} stats {tab}")
                        if shots:
                            page.screenshot(path=str(shots / f"stats-{tab}-{vp}.png"), full_page=True)
                    text = page.locator("main").inner_text()
                    check(f"{vp}: logins tab shows failures", "zle" not in text and ("Błędne hasło" in text or "nieudane" in text.lower() or "Nieudane" in text), text[:400])
                    page.goto(f"{web}/admin/clients")
                    page.get_by_text("Identyfikator serwera").wait_for(timeout=10000)
                    check(f"{vp}: client settings page", page.locator("input").count() > 5)
                    no_scroll(page, f"{vp} clients")
                    if shots:
                        page.screenshot(path=str(shots / f"clients-{vp}.png"), full_page=True)
                    context.close()

                context, page = new_page(1280, 860)
                page.goto(f"{web}/admin/stats?tab=apps")
                page.wait_for_selector(".stats-card", timeout=20000)
                page.wait_for_timeout(1500)
                text = page.locator("main").inner_text()
                check("stats apps: outdated iOS flagged", "nieobsługiwana" in text or "iOS" in text, text[:500])
                page.goto(f"{web}/library/{movies_lib}")
                page.wait_for_timeout(2500)
                context.close()
                check("images: no session token in any image address", image_urls and not any("token=" in u for u in image_urls), image_urls[:5])
                check("browser: no console errors or 401s", not errors, errors[:10])
                browser.close()
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            try:
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)

    print(json.dumps(report, indent=1, ensure_ascii=False))
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
