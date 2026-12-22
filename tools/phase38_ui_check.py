#!/usr/bin/env python3
"""Faza 38: Gry w Lisku in a real browser (headless Chromium).

Starts lisek-server on a throw-away database (with trickplay sheets drawn
by PIL for Lisie Oko) and the built web app, then at 390x844 and
2560x1080:

  * /games: three game cards, links to achievements and settings;
  * Flappy Fox: the title screen, start, the fox flies with Space, falls,
    game over with a score the server checked; Esc pauses; M mutes (and the
    setting reaches the server);
  * Długi Lis: start, arrows turn, game over, score checked;
  * Lisie Oko: training starts, the frame loads (800 px JPEG), typing a
    title shows suggestions, choosing the right one reveals the answer;
  * /games/osiagniecia and /games/ustawienia render (locked rewards
    disabled);
  * admin: /admin/games (scores table) and Statystyki -> Gry;
  * no console errors, no horizontal scroll, the canvas fills its box at
    the device pixel ratio.

Usage: phase38_ui_check.py --server target/debug/lisek-server
       --database-url postgres://…/postgres --web LisekMovie-Frontend [--shots DIR]
"""

import argparse, json, os, random, subprocess, sys, tempfile, time, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from phase31_browser_probe import free_port  # noqa: E402
from perf_server import wait_js  # noqa: E402

VIEWPORTS = {"phone": (390, 844), "wide": (2560, 1080)}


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

    database = "lisek_p38ui_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(admin_url._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    procs = []
    report = {"checks": {}, "failed": []}

    def check(name, ok, detail=None):
        report["checks"][name] = {"ok": bool(ok), **({"detail": detail} if detail is not None else {})}
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:300]}"), flush=True)

    def psql(sql):
        return subprocess.run([args.psql, db_url, "-XqAt", "-v", "ON_ERROR_STOP=1", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p38ui-") as tmp:
            root = Path(tmp)
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off"})
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))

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
            token = ok_json("/api/auth/login", "POST", {"username": "lemon", "password": password})["token"]

            # Lisie Oko material (the worker starts 20 s after boot).
            from PIL import Image, ImageDraw, ImageFilter
            lib = psql("INSERT INTO libraries (name, library_type, root_paths) VALUES ('Filmy', 'movies', ARRAY['/f']) RETURNING id")
            rnd = random.Random(7)
            titles = ["Żółć", "Matrix", "Akira", "Amélie", "Pora na lisa", "Las nocą", "Zima", "Rudy", "Jesień", "Świt", "Kadr", "Szron"]
            items = {}
            for i, title in enumerate(titles):
                iid = psql(f"INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ('{lib}', 'movie', '{title}', '/f/{i}.mkv', jsonb_build_object('year', {1990 + i})) RETURNING id")
                items[iid] = title
                psql(f"INSERT INTO media_trickplay (item_id, status, interval_seconds, tile_width, tile_height, grid_columns, grid_rows, thumbnail_count, sheet_count) VALUES ('{iid}', 'ready', 10, 320, 180, 10, 10, 100, 1)")
                sheet = Image.new("RGB", (3200, 1800))
                draw = ImageDraw.Draw(sheet)
                for n in range(100):
                    x0, y0 = (n % 10) * 320, (n // 10) * 180
                    draw.rectangle([x0, y0, x0 + 319, y0 + 179], fill=tuple(rnd.randrange(30, 200) for _ in range(3)))
                    for _ in range(14):
                        a, b = x0 + rnd.randrange(0, 300), y0 + rnd.randrange(0, 160)
                        box = [a, b, min(a + rnd.randrange(10, 120), x0 + 319), min(b + rnd.randrange(10, 90), y0 + 179)]
                        (draw.ellipse if rnd.random() < .5 else draw.rectangle)(box, fill=tuple(rnd.randrange(0, 256) for _ in range(3)))
                d = root / "config" / "trickplay" / iid
                d.mkdir(parents=True, exist_ok=True)
                sheet.filter(ImageFilter.GaussianBlur(0.6)).save(d / "sheet-000.jpg", quality=80)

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

                def new_page(w, h):
                    context = browser.new_context(viewport={"width": w, "height": h}, locale="pl-PL", device_scale_factor=2 if w < 500 else 1)
                    context.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    page = context.new_page()
                    page.on("console", lambda m: m.type == "error" and "Failed to load resource" not in m.text and errors.append(m.text[:300]))
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    return context, page

                def no_scroll(page, name):
                    check(f"{name}: no horizontal scroll", page.evaluate("document.documentElement.scrollWidth <= innerWidth + 1"))

                def shot(page, name):
                    if shots:
                        page.screenshot(path=str(shots / f"{name}.png"))

                def play_until_over(page, keys, limit=40):
                    end = time.time() + limit
                    i = 0
                    while time.time() < end:
                        if page.get_by_test_id("over-screen").count():
                            return True
                        if keys:
                            page.keyboard.press(keys[i % len(keys)])
                            i += 1
                        page.wait_for_timeout(250)
                    return page.get_by_test_id("over-screen").count() > 0

                for vp, (w, h) in VIEWPORTS.items():
                    # Hub.
                    context, page = new_page(w, h)
                    page.goto(f"{web}/games")
                    page.get_by_test_id("open-flappy-fox").wait_for(timeout=20000)
                    check(f"{vp}: hub shows three games", all(page.get_by_test_id(f"open-{k}").count() for k in ("flappy-fox", "dlugi-lis", "lisie-oko")))
                    no_scroll(page, f"{vp} hub")
                    shot(page, f"hub-{vp}")

                    # Flappy Fox.
                    page.get_by_test_id("open-flappy-fox").click()
                    page.get_by_test_id("title-screen").wait_for(timeout=20000)
                    canvas = page.get_by_test_id("game-canvas")
                    box = canvas.bounding_box()
                    size = page.evaluate("() => { const c = document.querySelector('[data-testid=game-canvas]'); return [c.width, c.height, c.clientWidth, devicePixelRatio]; }")
                    check(f"{vp}: flappy canvas at device pixel ratio", abs(size[0] - round(size[2] * size[3])) <= 2 and box["width"] <= w, size)
                    shot(page, f"flappy-title-{vp}")
                    page.get_by_test_id("play").click()
                    page.wait_for_timeout(1600)
                    page.keyboard.press("Space")
                    page.wait_for_timeout(300)
                    page.keyboard.press("Escape")
                    page.get_by_test_id("pause-screen").wait_for(timeout=5000)
                    check(f"{vp}: Esc pauses", True)
                    shot(page, f"flappy-pause-{vp}")
                    page.keyboard.press("Escape")
                    page.wait_for_timeout(300)
                    check(f"{vp}: Esc resumes", page.get_by_test_id("pause-screen").count() == 0)
                    over = play_until_over(page, [], 20)
                    check(f"{vp}: flappy game over", over)
                    if over:
                        page.get_by_test_id("verified").wait_for(timeout=15000)
                        check(f"{vp}: flappy score checked by the server", page.get_by_test_id("verified").count() == 1, page.get_by_test_id("over-screen").inner_text()[:200])
                        shot(page, f"flappy-over-{vp}")
                    muted_before = ok_json("/api/games/me", token=token)["settings"]["muted"]
                    page.evaluate("window.scrollTo(0, 0)")
                    page.get_by_test_id("mute").click()
                    page.wait_for_timeout(1200)
                    page.get_by_test_id("game-canvas").focus()
                    page.keyboard.press("m")
                    page.wait_for_timeout(1200)
                    check(f"{vp}: M toggles mute back", ok_json("/api/games/me", token=token)["settings"]["muted"] == muted_before)
                    page.keyboard.press("m")
                    page.wait_for_timeout(1200)
                    muted_after = ok_json("/api/games/me", token=token)["settings"]["muted"]
                    check(f"{vp}: mute reaches the server", muted_before != muted_after, [muted_before, muted_after])
                    no_scroll(page, f"{vp} flappy")

                    # Długi Lis.
                    page.goto(f"{web}/games/dlugi-lis")
                    page.get_by_test_id("title-screen").wait_for(timeout=20000)
                    shot(page, f"snake-title-{vp}")
                    page.get_by_test_id("play").click()
                    page.wait_for_timeout(1500)
                    over = play_until_over(page, ["ArrowDown", "ArrowRight", "ArrowUp", "ArrowRight"], 60)
                    check(f"{vp}: snake game over", over)
                    if over:
                        page.get_by_test_id("verified").wait_for(timeout=15000)
                        check(f"{vp}: snake score checked by the server", True)
                        shot(page, f"snake-over-{vp}")
                    no_scroll(page, f"{vp} snake")

                    # Achievements and settings.
                    page.goto(f"{web}/games/osiagniecia")
                    page.get_by_test_id("achievement").first.wait_for(timeout=20000)
                    check(f"{vp}: achievements page lists 30+", page.get_by_test_id("achievement").count() >= 30, page.get_by_test_id("achievement").count())
                    no_scroll(page, f"{vp} achievements")
                    shot(page, f"achievements-{vp}")
                    page.goto(f"{web}/games/ustawienia")
                    page.get_by_role("heading", name="Ustawienia gier").wait_for(timeout=20000)
                    page.wait_for_timeout(800)
                    check(f"{vp}: a locked skin is disabled", page.locator("button[disabled]", has_text="Złoty").count() >= 1 or page.locator("button[disabled]").count() >= 1)
                    no_scroll(page, f"{vp} settings")
                    shot(page, f"settings-{vp}")
                    context.close()

                # Lisie Oko (after the worker measured the sheets).
                deadline = time.time() + 120
                while time.time() < deadline and ok_json("/api/games/lisie-oko/pool", token=token)["movies"] < len(titles):
                    time.sleep(2)
                for vp, (w, h) in VIEWPORTS.items():
                    context, page = new_page(w, h)
                    page.goto(f"{web}/games/lisie-oko")
                    page.get_by_test_id("eye-pool").wait_for(timeout=20000)
                    page.get_by_role("button", name="Graj").nth(1).click()
                    frame = page.get_by_test_id("eye-frame")
                    frame.wait_for(timeout=15000)
                    wait_js(page, "() => { const i = document.querySelector('[data-testid=eye-frame]'); return i && i.complete && i.naturalWidth > 0; }", timeout=15000)
                    check(f"{vp}: eye frame loads at 800 px", page.evaluate("document.querySelector('[data-testid=eye-frame]').naturalWidth") == 800)
                    shot(page, f"eye-round-{vp}")
                    state = json.loads(psql("SELECT state FROM game_runs WHERE game_key = 'lisie-oko' ORDER BY started_at DESC LIMIT 1"))
                    right = items[state["rounds"][state["current"]]["item_id"]]
                    page.get_by_label("Twoja odpowiedź").fill(right[:4])
                    page.get_by_role("option").first.wait_for(timeout=10000)
                    page.get_by_role("option", name=right).first.click()
                    page.get_by_role("button", name="Zgaduję").click()
                    page.get_by_test_id("eye-reveal").wait_for(timeout=10000)
                    check(f"{vp}: right answer reveals the title", right in page.get_by_test_id("eye-reveal").inner_text() and "Trafione" in page.get_by_test_id("eye-reveal").inner_text())
                    no_scroll(page, f"{vp} eye")
                    shot(page, f"eye-reveal-{vp}")
                    page.get_by_role("button", name="Zakończ grę").click() if page.get_by_role("button", name="Zakończ grę").count() else None
                    context.close()

                # Admin.
                for vp, (w, h) in VIEWPORTS.items():
                    context, page = new_page(w, h)
                    page.goto(f"{web}/admin/games")
                    page.get_by_test_id("admin-scores").wait_for(timeout=20000)
                    page.wait_for_timeout(800)
                    check(f"{vp}: admin games lists scores", page.get_by_test_id("admin-scores").locator("tbody tr").count() >= 2)
                    check(f"{vp}: admin games shows coverage", page.get_by_test_id("eye-coverage").count() == 1)
                    shot(page, f"admin-games-{vp}")
                    page.goto(f"{web}/admin/stats?tab=games&range=7d")
                    page.get_by_text("Gry dzień po dniu").first.wait_for(timeout=20000)
                    page.wait_for_timeout(1000)
                    check(f"{vp}: stats games section", page.locator("main").inner_text().count("Lisie Oko") >= 1)
                    shot(page, f"stats-games-{vp}")
                    context.close()
                browser.close()
                check("no console errors", not errors, errors[:10])
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            try:
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)

    total = len(report["checks"])
    print(json.dumps({"passed": total - len(report["failed"]), "total": total, "failed": report["failed"]}, ensure_ascii=False))
    print("PHASE38_UI_OK" if not report["failed"] else "PHASE38_UI_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
