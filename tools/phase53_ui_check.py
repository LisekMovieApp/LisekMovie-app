#!/usr/bin/env python3
"""Faza 53 in a real browser (Chromium, Playwright): the administrator's
panel opened from the Desktop, Android and iOS apps. The apps' part is played
with their own requests: a ticket, the page it leads to in a clean web view
(phone and television sizes) or in a browser, and the end of the session when
the panel closes.

    python tools/phase53_ui_check.py --server .../lisek-server \\
        --database-url postgres://user:pass@localhost/postgres \\
        --web LisekMovie-Frontend [--shots folder]
"""
import argparse, json, os, re, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402

PHONE = 'LisekMovie Client="LisekMovie Android", Device="Pixel 9", DeviceId="telefon-0001", Version="0.6.0", Token="%s"'


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--ffmpeg")
    ap.add_argument("--shots")
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    database = "lisek_p53ui_" + uuid.uuid4().hex[:12]
    db_url = urllib.parse.urlunsplit(urllib.parse.urlsplit(args.database_url)._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    procs, failed, total = [], [], 0

    def check(name, ok, detail=None):
        nonlocal total
        total += 1
        if not ok:
            failed.append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:500]}"), flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p53ui-") as tmp:
            root = Path(tmp)
            port, web_port = free_port(), free_port()
            env = os.environ | {"DATABASE_URL": db_url, "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off", "LISEK_HW_AUTODETECT": "0", "LISEK_SETUP_CODE": "off"}
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))
            wenv = os.environ | {"LISEK_API_URL": f"http://127.0.0.1:{port}", "PORT": str(web_port), "HOST": "127.0.0.1"}
            procs.append(subprocess.Popen([args.node, "server.js"], cwd=args.web, env=wenv, stdout=open(root / "web.log", "w"), stderr=subprocess.STDOUT))
            web = f"http://127.0.0.1:{web_port}"

            def call(path, method="GET", data=None, token=None):
                headers = {"Content-Type": "application/json"} | ({"Authorization": PHONE % token} if token else {})
                req = urllib.request.Request(web + path, method=method, headers=headers, data=None if data is None else json.dumps(data).encode())
                try:
                    with urllib.request.urlopen(req, timeout=60) as r:
                        body = r.read()
                        return r.status, json.loads(body) if body.strip() else None
                except urllib.error.HTTPError as e:
                    return e.code, json.loads(e.read() or b"{}")

            for _ in range(300):
                try:
                    if call("/api/health")[0] == 200:
                        break
                except OSError:
                    pass
                time.sleep(.1)
            password = "Haslo-" + uuid.uuid4().hex
            call("/api/setup/finish", "POST", {"admin_username": "lemon", "admin_password": password, "ui_language": "pl"})
            login = {"client": "LisekMovie Android", "device": "Pixel 9", "device_id": "telefon-0001", "client_version": "0.6.0", "refresh": True}
            app = call("/api/auth/login", "POST", {"username": "lemon", "password": password, **login})[1]["token"]
            check("the server says it has tickets", "panel_ticket" in call("/api/client/hello")[1]["features"])
            zuzia_password = call("/api/admin/users", "POST", {"username": "zuzia"}, app)[1].get("temporary_password") or ""
            zuzia = call("/api/auth/login", "POST", {"username": "zuzia", "password": zuzia_password, **login})[1]["token"]
            zuzia = call("/api/auth/password", "POST", {"new_password": "Zuzia-" + password}, zuzia)[1]["token"]
            check("an ordinary account gets none", call("/api/admin/panel-ticket", "POST", {"in_app": True}, zuzia)[0] == 403)

            def ticket(in_app):
                status, body = call("/api/admin/panel-ticket", "POST", {"in_app": in_app}, app)
                assert status == 200, body
                return web + body["path"]

            from playwright.sync_api import sync_playwright, expect
            with sync_playwright() as pw:
                browser = pw.chromium.launch()
                errors = []

                def view(**options):
                    context = browser.new_context(locale="pl-PL", **options)
                    page = context.new_page()
                    page.on("pageerror", lambda e: errors.append(str(e)[:300]))
                    page.sockets = []
                    page.on("websocket", lambda s: page.sockets.append(s.url))
                    return context, page

                shot = lambda page, name: shots and page.screenshot(path=str(shots / f"{name}.png"))

                # --- Inside the phone app ---
                context, page = view(**pw.devices["Pixel 7"])
                used = ticket(True)
                requested = []
                page.on("request", lambda r: requested.append(r.url))
                page.goto(used)
                page.wait_for_url("**/admin/dashboard", timeout=20_000)
                expect(page.get_by_role("heading", name="Panel główny")).to_be_visible()
                page.wait_for_load_state("networkidle")
                secret = used.split("#")[1]
                check("the app's panel opens signed in", True)
                check("the ticket goes to no address", not any(secret in u for u in requested) and secret not in page.url, [u for u in requested if secret in u])
                check("the first page of the panel is where \"back\" ends", page.evaluate("history.length") <= 2, page.evaluate("history.length"))
                check("the app, not the page, listens for remote commands", page.sockets == [], page.sockets)
                wide = page.evaluate("[document.documentElement.scrollWidth, innerWidth]")
                check("the panel fits the phone", wide[0] <= wide[1], wide)
                shot(page, "aplikacja-telefon")
                page.goto(web + "/admin/users", wait_until="networkidle")
                expect(page.get_by_text("zuzia").first).to_be_visible()
                check("the device is still the phone", psql("SELECT string_agg(DISTINCT app, ',') FROM devices d JOIN users u ON u.id = d.user_id WHERE u.username = 'lemon'") == "android", psql("SELECT app, device_key FROM devices"))
                cookies = {c["name"]: c for c in context.cookies()}
                check("scripts cannot read the session", cookies["lisek_session"]["httpOnly"] and "lisek_session" not in page.evaluate("document.cookie"))
                # The app closes the panel: it reads the cookie and ends that session.
                check("closing the panel ends its session", call("/api/auth/logout", "POST", {}, cookies["lisek_session"]["value"])[0] == 200 and call("/api/auth/me", token=cookies["lisek_session"]["value"])[0] == 401)
                check("the app itself stays signed in", call("/api/auth/me", token=app)[0] == 200)
                context.close()

                context, page = view(**pw.devices["Pixel 7"])
                page.goto(used)
                expect(page.get_by_test_id("open-panel-problem")).to_contain_text(re.compile("już nieważny|no longer works"))
                shot(page, "zuzyty-bilet")
                page.get_by_test_id("open-panel-problem").get_by_role("link").click()
                page.wait_for_url("**/login")
                check("a used ticket says so and leads to the sign-in page", True)
                context.close()

                # --- A television: the remote's arrows ---
                context, page = view(viewport={"width": 960, "height": 540}, user_agent="Mozilla/5.0 (Linux; Android 12; BRAVIA 4K Build/X; wv) AppleWebKit/537.36 Chrome/120.0 Safari/537.36")
                page.goto(ticket(True))
                page.wait_for_url("**/admin/dashboard", timeout=20_000)
                page.wait_for_load_state("networkidle")
                seen = set()
                for key in ["ArrowDown", "ArrowRight", "ArrowRight", "ArrowDown", "ArrowDown", "ArrowLeft"]:
                    page.keyboard.press(key)
                    page.wait_for_timeout(120)
                    seen.add(page.evaluate("document.activeElement?.outerHTML.slice(0, 90)"))
                check("the arrows of a remote move through the panel", len(seen) >= 3, seen)
                shot(page, "aplikacja-tv")
                context.close()

                # --- The browser, from the desktop app ---
                context, page = view(viewport={"width": 1280, "height": 800})
                page.goto(ticket(False))
                page.wait_for_url("**/admin/dashboard", timeout=20_000)
                page.wait_for_load_state("networkidle")
                check("the browser is a device of its own", psql("SELECT count(*) FROM devices d JOIN users u ON u.id = d.user_id WHERE u.username = 'lemon' AND app = 'web'") == "1")
                check("a browser listens for remote commands as always", len(page.sockets) >= 1)
                before = psql("SELECT count(*) FROM sessions")
                page.goto(ticket(False))
                page.wait_for_url("**/admin/dashboard", timeout=20_000)
                check("an administrator signed in there already just goes on", psql("SELECT count(*) FROM sessions") == before)
                context.close()
                context, page = view(viewport={"width": 1280, "height": 800})
                page.goto(web + "/login", wait_until="networkidle")
                page.locator("input[autocomplete=username]").fill("zuzia")
                page.locator("input[type=password]").fill("Zuzia-" + password)
                page.locator("button[type=submit]").click()
                page.wait_for_url(web + "/", timeout=20_000)
                page.goto(ticket(False))
                page.wait_for_url("**/admin/dashboard", timeout=20_000)
                check("somebody else's sign-in gives way to the administrator's", True)
                context.close()
                check("no script errors", not errors, errors)
                browser.close()
            logs = (root / "server.log").read_text(errors="replace") + (root / "web.log").read_text(errors="replace")
            check("no ticket in the logs", secret not in logs and "panicked" not in logs)
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            try:
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(f"{total - len(failed)} of {total} checks passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
