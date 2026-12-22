"""Faza 43 in a real browser (Chromium, Playwright): the main panel.

* /admin opens "Panel główny", the first tab; no raw keys (pl, en); no
  horizontal scroll at 390 px; every tile renders.
* Remote control between two web sessions: a viewer plays a film, the
  administrator's panel shows it as watching, pauses it (the viewer's video
  stops, the card shows the app's answer), sends a full-screen message (the
  viewer sees it, OK closes it) and sends the viewer to the home screen.
* An ordinary account gets 403 from the panel's API and cannot open the page.
* `--measure-minutes N`: the server's CPU and database transactions per
  minute, first idle, then with the panel open (the report's numbers).

Usage: python tools/phase43_ui_check.py --server PATH --database-url URL \
       --web LisekMovie-Frontend --ffmpeg ffmpeg [--node node] [--shots DIR] [--measure-minutes 10]
"""
import argparse, json, os, re, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402


def cpu_seconds(pid):
    """User + system CPU of a process (Linux /proc), in seconds."""
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--ffmpeg", required=True)
    ap.add_argument("--shots")
    ap.add_argument("--measure-minutes", type=float, default=0)
    ap.add_argument("--measure-dashboard-first", action="store_true", help="measure with the panel open first, then idle (background jobs right after a scan land in the first window)")
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    database = "lisek_p43ui_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(admin_url._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    report = {"failed": [], "total": 0, "measure": None}
    procs = []

    def check(name, ok, detail=None):
        report["total"] += 1
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:300]}"), flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p43ui-") as tmp:
            root = Path(tmp)
            media = root / "media"
            media.mkdir()
            # Two minutes of video, so it still plays when the panel pauses it.
            subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=120",
                            "-f", "lavfi", "-i", "sine=frequency=440:duration=120", "-c:v", "libx264", "-preset", "ultrafast",
                            "-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+faststart", str(media / "Lisi film (2024).mp4")], check=True)
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off",
                        "LISEK_HW_AUTODETECT": "0", "LISEK_FFMPEG": args.ffmpeg})
            server = subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT)
            procs.append(server)

            def request(path, method="GET", data=None, token=None):
                h = {}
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

            def ok_json(path, method="GET", data=None, token=None):
                status, body = request(path, method, data, token)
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
            login = lambda u, p, dev: ok_json("/api/auth/login", "POST", {"username": u, "password": p, "client": "web", "device": dev, "device_id": dev})["token"]
            admin = login("lemon", password, "admin-browser")
            ok_json("/api/admin/users", "POST", {"username": "widz", "password": "Haslo-" + password}, admin)
            psql("UPDATE users SET must_change_password = false")
            viewer = login("widz", "Haslo-" + password, "viewer-browser")
            lib = ok_json("/api/admin/libraries", "POST", {"name": "Filmy", "library_type": "movies", "root_paths": [str(media)], "save_metadata_in_media_folder": False}, admin)
            job = ok_json(f"/api/admin/libraries/{lib['id']}/scan", "POST", {}, admin)
            while job["status"] not in ("completed", "failed"):
                time.sleep(0.2)
                job = ok_json(f"/api/admin/scan-jobs/{job['id']}", token=admin)
            item = psql("SELECT id FROM media_items LIMIT 1")

            # ---- the API is for administrators only ----
            for path in ("/api/admin/dashboard/sessions", "/api/admin/dashboard/server", "/api/admin/dashboard/resources", "/api/admin/dashboard/errors"):
                check(f"api: {path} is 403 for an ordinary account", request(path, token=viewer)[0] == 403)
            check("api: a command is 403 for an ordinary account", request("/api/admin/dashboard/command", "POST", {"command": "pause", "all": True}, viewer)[0] == 403)

            # ---- a warning from a signed-in browser reaches the error feed (and the log file) ----
            check("api: a browser warning is accepted", request("/api/logs/client", "POST", {"level": "warn", "kind": "console", "message": "Faza43 feed probe"}, viewer)[0] == 204)
            feed = ok_json("/api/admin/dashboard/errors", token=admin)
            check("api: the warning is in the error feed", any("Faza43 feed probe" in g["message"] for g in feed["groups"]), [g["message"][:80] for g in feed["groups"]][:5])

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
                browser = pw.chromium.launch(args=["--autoplay-policy=no-user-gesture-required"])
                errors = []

                def page_for(token, w=1600, h=900, locale="pl-PL"):
                    ctx = browser.new_context(viewport={"width": w, "height": h}, locale=locale)
                    ctx.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    page = ctx.new_page()
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    return ctx, page

                # ---- the viewer plays a film ----
                vctx, vpage = page_for(viewer)
                vpage.goto(f"{web}/watch/{item}", wait_until="domcontentloaded", timeout=60_000)
                playing = False
                for _ in range(120):
                    t = vpage.evaluate("(() => { const v = document.querySelector('video'); return v ? [v.currentTime, v.paused] : null })()")
                    if t and t[0] > 1 and not t[1]:
                        playing = True
                        break
                    time.sleep(0.5)
                check("viewer: the film plays", playing, t)

                # The panel sees the session as watching, with remote commands.
                card = None
                for _ in range(90):
                    sessions = ok_json("/api/admin/dashboard/sessions", token=admin)
                    card = next((s for s in sessions["sessions"] if s["username"] == "widz" and s["connected"] and s["kind"] == "movie"), None)
                    if card:
                        break
                    time.sleep(1)
                check("api: the viewer is online, watching, connected", card is not None, sessions if card is None else None)
                check("api: the web app announced its commands", card and {"pause", "resume", "message", "goto_home"} <= set(card["commands"]), card and card["commands"])

                # ---- the administrator's panel ----
                actx, apage = page_for(admin)
                apage.goto(f"{web}/admin", wait_until="domcontentloaded", timeout=60_000)
                apage.wait_for_url(re.compile(r"/admin/dashboard$"), timeout=20_000)
                check("/admin opens the main panel", apage.url.endswith("/admin/dashboard"), apage.url)
                first_tab = apage.locator("nav a[href^='/admin/']").first
                try:
                    first_tab.wait_for(timeout=20_000)
                except Exception:
                    apage.screenshot(path="/tmp/claude-0/s/p43-debug.png")
                    print("DEBUG", apage.evaluate("document.body.innerText")[:300], errors, (root / "web.log").read_text()[-3000:])
                    raise
                check("the main panel is the first, active tab", first_tab.get_attribute("href") == "/admin/dashboard" and first_tab.get_attribute("aria-current") == "page" and "Panel główny" in first_tab.inner_text(), [first_tab.get_attribute("href"), first_tab.inner_text()])
                viewer_card = apage.locator(f"[data-session='{card['session_id']}']") if card else apage.locator("[data-testid=session-card]").first
                viewer_card.wait_for(timeout=30_000)
                check("panel: the viewer's card says what plays", "Lisi film" in viewer_card.get_by_test_id("doing").inner_text(), viewer_card.get_by_test_id("doing").inner_text())
                for tile in ("online", "errors", "resources", "server", "storage", "activity", "recent", "tasks", "stats", "tv", "games", "integrations"):
                    check(f"panel: tile {tile}", apage.locator(f"[data-tile={tile}]").count() == 1)
                apage.get_by_test_id("server-version").wait_for(timeout=20_000)
                apage.get_by_test_id("cpu").wait_for(timeout=30_000)
                if shots:
                    apage.screenshot(path=str(shots / "dashboard-pl.png"), full_page=True)

                # Pause: the viewer's video stops, the card shows the app's answer.
                viewer_card.locator("[data-command=pause]").click()
                viewer_card.get_by_test_id("answer").wait_for(timeout=10_000)
                answer = viewer_card.get_by_test_id("answer").inner_text()
                check("panel: the answer comes from the app", "Wykonano" in answer and "wstrzymano" in answer, answer)
                paused = vpage.evaluate("document.querySelector('video').paused")
                check("viewer: the video is paused", paused is True, paused)

                # A message over everything.
                viewer_card.locator("[data-command=message]").click()
                apage.get_by_test_id("message-text").fill("Za 5 minut restart serwera <b>test</b>")
                apage.get_by_test_id("message-send").click()
                vpage.get_by_test_id("remote-message").wait_for(timeout=10_000)
                shown = vpage.get_by_test_id("remote-message").inner_text()
                check("viewer: the message shows as plain text", "Za 5 minut restart serwera" in shown and "test" in shown and vpage.locator("[data-testid=remote-message] b").count() == 0, shown)
                if shots:
                    vpage.screenshot(path=str(shots / "viewer-message.png"))
                vpage.get_by_test_id("remote-message-ok").click()
                vpage.get_by_test_id("remote-message").wait_for(state="detached", timeout=5_000)
                check("viewer: OK closes the message", True)

                # Back to the home screen.
                viewer_card.locator("[data-command=goto_home]").click()
                vpage.wait_for_url(re.compile(r"/$"), timeout=10_000)
                check("viewer: sent to the home screen", urllib.parse.urlsplit(vpage.url).path == "/", vpage.url)
                vpage.get_by_test_id("remote-message").wait_for(timeout=5_000)
                check("viewer: with the administrator's note", "Administrator zakończył odtwarzanie" in vpage.get_by_test_id("remote-message").inner_text())

                # Audit log and activity.
                audit = ok_json("/api/admin/dashboard/audit", token=admin)
                actions = [a["action"] for a in audit]
                check("audit: every command is written", {"remote_pause", "remote_message", "remote_goto_home"} <= set(actions), actions)
                check("audit: outcomes from the app", any(a["action"] == "remote_pause" and a["outcome"] == "ok:1" for a in audit), audit[:3])

                # The ordinary account cannot open the page.
                vpage.goto(f"{web}/admin/dashboard", wait_until="domcontentloaded")
                vpage.wait_for_timeout(1500)
                check("viewer: /admin/dashboard is closed to an ordinary account", "/admin" not in urllib.parse.urlsplit(vpage.url).path, vpage.url)

                # Languages and phone width.
                for locale, lang in (("pl-PL", "pl"), ("en-GB", "en")):
                    psql(f"UPDATE users SET ui_language = '{lang}' WHERE username = 'lemon'")
                    for width in (1600, 390):
                        ctx, page = page_for(admin, width, 900, locale)
                        page.goto(f"{web}/admin/dashboard", wait_until="domcontentloaded")
                        page.get_by_test_id("server-version").wait_for(timeout=20_000)
                        page.wait_for_timeout(2500)
                        text = page.evaluate("document.body.innerText")
                        raw = sorted(set(re.findall(r"\b(?:dashboard|remote)\.[a-z_]+\.[a-z_.]+", text)))
                        check(f"panel {lang} {width}px: no raw keys", not raw, raw)
                        overflow = page.evaluate("document.documentElement.scrollWidth - document.documentElement.clientWidth")
                        wide = page.evaluate("[...document.querySelectorAll('body *')].filter(e => e.getBoundingClientRect().right > document.documentElement.clientWidth + 1).slice(-3).map(e => e.tagName + '.' + (e.className.baseVal ?? e.className).slice(0, 60) + ' ' + Math.round(e.getBoundingClientRect().right))")
                        check(f"panel {lang} {width}px: no horizontal scroll", overflow <= 1, [overflow, wide])
                        if shots and width == 390:
                            page.screenshot(path=str(shots / f"dashboard-{lang}-390.png"), full_page=True)
                        ctx.close()
                vctx.close()

                # ---- load of an open panel ----
                if args.measure_minutes > 0:
                    def window(seconds):
                        c0, x0 = cpu_seconds(server.pid), int(psql("SELECT xact_commit + xact_rollback FROM pg_stat_database WHERE datname = current_database()"))
                        time.sleep(seconds)
                        c1, x1 = cpu_seconds(server.pid), int(psql("SELECT xact_commit + xact_rollback FROM pg_stat_database WHERE datname = current_database()"))
                        minutes = seconds / 60
                        # The psql reading itself is one transaction.
                        return {"cpu_percent": round((c1 - c0) / seconds * 100, 3), "db_transactions_per_minute": round((x1 - x0 - 1) / minutes, 1)}
                    seconds = args.measure_minutes * 60

                    def measure_idle():
                        apage.goto(f"{web}/admin/users", wait_until="domcontentloaded")
                        time.sleep(40)
                        return window(seconds)

                    def measure_open():
                        apage.goto(f"{web}/admin/dashboard", wait_until="domcontentloaded")
                        apage.get_by_test_id("cpu").wait_for(timeout=30_000)
                        return window(seconds)

                    if args.measure_dashboard_first:
                        open_ = measure_open()
                        idle = measure_idle()
                    else:
                        idle = measure_idle()
                        open_ = measure_open()
                    report["measure"] = {"minutes": args.measure_minutes, "idle": idle, "dashboard_open": open_}
                    print("MEASURE " + json.dumps(report["measure"]), flush=True)
                actx.close()
                browser.close()
                check("no page errors", not errors, errors[:5])
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            try:
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps({"passed": report["total"] - len(report["failed"]), "total": report["total"], "failed": report["failed"], "measure": report["measure"]}))
    print("PHASE43_UI_OK" if not report["failed"] else "PHASE43_UI_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
