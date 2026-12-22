#!/usr/bin/env python3
"""Faza 39: games in a real browser (headless Chromium), the fixes.

Starts lisek-server on a throw-away database (with trickplay sheets drawn
by PIL for Lisie Oko) and the built web app, then checks, per section:

  scroll  — keys and the wheel never scroll the page while a game is on:
            Długi Lis, Flappy Fox; arrows held down (trusted auto-repeat
            through CDP), Space, PageDown, End, the wheel; window.scrollY
            stays and the keydown is defaultPrevented. The other way
            round: on the title screen and in a text field the arrows are
            not swallowed.
  fit     — Lisie Oko fits one screen (round, open suggestion list,
            round summary, game summary) at ten viewports, the key
            controls are inside the viewport; screenshots per viewport.
  flappy  — screenshots of the obstacles in every theme and level (the
            renderer's own preview hook), for the report.
  tv      — remote control: D-pad and Enter start, steer and pause a
            game without a mouse, the focus ring is visible, TV mode
            (big type, overscan) switches on by hand.

Usage: phase39_ui_check.py --server target/debug/lisek-server
       --database-url postgres://…/postgres --web LisekMovie-Frontend
       [--only scroll,fit,flappy,tv] [--shots DIR]
"""

import argparse, json, os, random, subprocess, sys, tempfile, time, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from phase31_browser_probe import free_port  # noqa: E402
from perf_server import wait_js  # noqa: E402

FIT_VIEWPORTS = [(1920, 1080), (1366, 768), (1280, 720), (2560, 1080), (1024, 768), (820, 1180), (1180, 820), (390, 844), (844, 390), (960, 540)]
KEYS = {"ArrowDown": 40, "ArrowUp": 38, "ArrowLeft": 37, "ArrowRight": 39, "Space": 32, "PageDown": 34, "PageUp": 33, "End": 35, "Home": 36, "Enter": 13, "Escape": 27}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--only", default="scroll,fit,flappy,tv")
    ap.add_argument("--shots", default=None)
    args = ap.parse_args()
    only = set(args.only.split(","))
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)

    database = "lisek_p39ui_" + uuid.uuid4().hex[:12]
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
        with tempfile.TemporaryDirectory(prefix="lisek-p39ui-") as tmp:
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

            items = {}
            if "fit" in only or "tv" in only:
                from PIL import Image, ImageDraw, ImageFilter
                lib = psql("INSERT INTO libraries (name, library_type, root_paths) VALUES ('Filmy', 'movies', ARRAY['/f']) RETURNING id")
                rnd = random.Random(7)
                titles = ["Żółć", "Matrix", "Akira", "Amélie", "Pora na lisa", "Las nocą", "Zima", "Rudy", "Jesień", "Świt", "Kadr", "Szron", "Mgła", "Mapa"]
                for i, title in enumerate(titles):
                    iid = psql(f"INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES ('{lib}', 'movie', '{title}', '/f/{i}.mkv', jsonb_build_object('year', {1990 + i}, 'genres', jsonb_build_array('Dramat', 'Przygodowy'))) RETURNING id")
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

                def new_page(w, h, mobile=False):
                    opts = {"viewport": {"width": w, "height": h}, "locale": "pl-PL"}
                    if mobile:
                        opts.update({"is_mobile": True, "has_touch": True, "device_scale_factor": 3})
                    context = browser.new_context(**opts)
                    context.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    page = context.new_page()
                    page.on("console", lambda m: m.type == "error" and "Failed to load resource" not in m.text and errors.append(m.text[:300]))
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    return context, page

                def shot(page, name, full=False):
                    if shots:
                        page.screenshot(path=str(shots / f"{name}.png"), full_page=full)

                def trusted_key(cdp, key, repeat=False):
                    code = KEYS[key]
                    k = " " if key == "Space" else key
                    base_ev = {"key": k, "code": key, "windowsVirtualKeyCode": code, "nativeVirtualKeyCode": code, "autoRepeat": repeat}
                    if key == "Space":
                        base_ev["text"] = " "
                    if key == "Enter":
                        base_ev["text"] = "\r"
                    cdp.send("Input.dispatchKeyEvent", {"type": "keyDown" if key in ("Space", "Enter") else "rawKeyDown", **base_ev})
                    cdp.send("Input.dispatchKeyEvent", {"type": "keyUp", **base_ev})

                RECORD = """() => { window.__keys = [];  addEventListener('keydown', (e) => setTimeout(() => window.__keys.push([e.code, e.defaultPrevented, e.repeat])), true); }"""

                # ---------------- 1. scroll ----------------
                if "scroll" in only:
                    for game, w, h in (("dlugi-lis", 1280, 720), ("flappy-fox", 1280, 720), ("dlugi-lis", 820, 1180)):
                        name = f"{game} {w}x{h}"
                        context, page = new_page(w, h)
                        cdp = context.new_cdp_session(page)
                        page.goto(f"{web}/games/{game}")
                        page.get_by_test_id("title-screen").wait_for(timeout=20000)
                        page.evaluate(RECORD)
                        # A page that can scroll, whatever the layout: what moves is caught.
                        page.evaluate("document.body.style.paddingBottom = '3000px'")
                        page.wait_for_timeout(300)
                        scrollable = page.evaluate("document.scrollingElement.scrollHeight > innerHeight + 2")
                        page.evaluate("window.scrollTo(0, 0)")
                        page.get_by_test_id("play").click()
                        wait_js(page, "document.querySelector('[data-testid=game-canvas]').dataset.phase === 'playing'", timeout=15000)
                        y0 = page.evaluate("window.scrollY")
                        page.evaluate("window.__keys = []")
                        for key in ("ArrowDown", "ArrowDown", "Space", "PageDown", "End", "ArrowRight", "ArrowUp", "PageUp", "Home"):
                            trusted_key(cdp, key)
                            if game == "dlugi-lis":
                                for _ in range(6):
                                    trusted_key(cdp, key, repeat=True)
                            page.wait_for_timeout(40)
                        page.mouse.move(w / 2, h / 2)
                        page.mouse.wheel(0, 900)
                        page.wait_for_timeout(400)
                        y1 = page.evaluate("window.scrollY")
                        inner = page.evaluate("Math.max(0, ...[...document.querySelectorAll('*')].map((e) => e.scrollTop))")
                        keys = page.evaluate("window.__keys")
                        not_prevented = [k for k in keys if not k[1] and k[0] != "Escape"]
                        check(f"scroll {name}: page does not move while playing (scrollable page: {scrollable})", y1 == y0 and inner == 0, {"before": y0, "after": y1, "inner": inner})
                        check(f"scroll {name}: game keys are defaultPrevented (repeats too)", keys and not not_prevented, not_prevented[:6])
                        # Pause screen: still the game's.
                        trusted_key(cdp, "Escape")
                        page.get_by_test_id("pause-screen").wait_for(timeout=5000)
                        trusted_key(cdp, "ArrowDown")
                        trusted_key(cdp, "PageDown")
                        page.wait_for_timeout(200)
                        check(f"scroll {name}: pause does not scroll either", page.evaluate("window.scrollY") == y0)
                        context.close()

                    # The other way round: menu and text fields keep their keys.
                    context, page = new_page(1280, 600)
                    cdp = context.new_cdp_session(page)
                    page.goto(f"{web}/games/dlugi-lis")
                    page.get_by_test_id("title-screen").wait_for(timeout=20000)
                    page.evaluate("document.body.style.paddingBottom = '3000px'")
                    page.evaluate(RECORD)
                    page.wait_for_timeout(300)
                    before = page.evaluate("document.activeElement && document.activeElement.textContent.trim()")
                    trusted_key(cdp, "ArrowUp")
                    page.wait_for_timeout(200)
                    after = page.evaluate("document.activeElement && document.activeElement.textContent.trim()")
                    check("menu: arrows move the focus between buttons (spatial navigation works)", before != after, [before, after])
                    check("menu: an arrow does not start the game", page.evaluate("document.querySelector('[data-testid=game-canvas]').dataset.phase") == "title")
                    page.evaluate("window.__keys = []")
                    trusted_key(cdp, "PageDown")
                    page.wait_for_timeout(400)
                    keys = page.evaluate("window.__keys")
                    check("menu: PageDown is not swallowed", keys and not any(k[1] for k in keys if k[0] == "PageDown"), keys)
                    page.goto(f"{web}/games/ustawienia")
                    page.get_by_role("heading", name="Ustawienia gier").wait_for(timeout=20000)
                    page.wait_for_load_state("networkidle")
                    page.wait_for_timeout(800)
                    page.evaluate(RECORD)
                    page.locator("input[type=range]").first.focus()
                    v0 = page.locator("input[type=range]").first.input_value()
                    trusted_key(cdp, "ArrowLeft")
                    page.wait_for_timeout(200)
                    check("settings: arrows still move a slider", page.locator("input[type=range]").first.input_value() != v0)
                    context.close()

                # ---------------- 2. fit ----------------
                if "fit" in only:
                    deadline = time.time() + 120
                    while time.time() < deadline and ok_json("/api/games/lisie-oko/pool", token=token)["movies"] < len(items):
                        time.sleep(2)

                    def fits(page, label):
                        m = page.evaluate("[document.scrollingElement.scrollHeight, innerHeight, document.scrollingElement.scrollWidth, innerWidth]")
                        check(f"fit {label}: no page scroll", m[0] <= m[1] + 2 and m[2] <= m[3] + 2, m)
                        return m

                    def inside(page, locator, label):
                        b = locator.bounding_box()
                        vw, vh = page.evaluate("[innerWidth, innerHeight]")
                        ok = b is not None and b["y"] >= -1 and b["y"] + b["height"] <= vh + 1 and b["x"] >= -1 and b["x"] + b["width"] <= vw + 1
                        check(f"fit {label}: inside the viewport", ok, b)

                    for (w, h) in FIT_VIEWPORTS:
                        vp = f"{w}x{h}"
                        mobile = w < 900 and (w, h) in ((390, 844), (844, 390), (820, 1180))
                        context, page = new_page(w, h, mobile=mobile)
                        page.goto(f"{web}/games/lisie-oko")
                        page.get_by_test_id("eye-pool").wait_for(timeout=20000)
                        page.wait_for_timeout(400)
                        fits(page, f"{vp} menu")
                        shot(page, f"eye-menu-{vp}")
                        page.get_by_test_id("start-training").click()
                        wait_js(page, "() => { const i = document.querySelector('[data-testid=eye-frame]'); return i && i.complete && i.naturalWidth > 0; }", timeout=15000)
                        page.wait_for_timeout(500)
                        fits(page, f"{vp} round")
                        for tid in ("eye-frame", "eye-answer", "eye-guess", "eye-zoom", "eye-skip"):
                            inside(page, page.get_by_test_id(tid), f"{vp} round {tid}")
                        frame_box = page.get_by_test_id("eye-frame").bounding_box()
                        check(f"fit {vp}: frame uses the space", frame_box["width"] >= min(w * 0.45, 380) or frame_box["height"] >= h * 0.3, frame_box)
                        shot(page, f"eye-round-{vp}")
                        state = json.loads(psql("SELECT state FROM game_runs WHERE game_key = 'lisie-oko' ORDER BY started_at DESC LIMIT 1"))
                        right = items[state["rounds"][state["current"]]["item_id"]]
                        page.get_by_test_id("eye-answer").fill("a")
                        page.get_by_test_id("eye-answer").fill("ma")
                        page.get_by_role("option").first.wait_for(timeout=10000)
                        page.wait_for_timeout(300)
                        fits(page, f"{vp} suggestions")
                        inside(page, page.get_by_role("listbox"), f"{vp} suggestions list")
                        shot(page, f"eye-suggest-{vp}")
                        page.get_by_test_id("eye-answer").fill(right[:4])
                        page.get_by_role("option", name=right).first.wait_for(timeout=10000)
                        page.get_by_role("option", name=right).first.click()
                        page.get_by_test_id("eye-guess").click()
                        page.get_by_test_id("eye-reveal").wait_for(timeout=10000)
                        page.wait_for_timeout(400)
                        fits(page, f"{vp} reveal")
                        inside(page, page.get_by_test_id("eye-next"), f"{vp} reveal next")
                        shot(page, f"eye-reveal-{vp}")
                        page.get_by_test_id("eye-end").click()
                        page.get_by_test_id("eye-summary").wait_for(timeout=10000)
                        page.wait_for_timeout(400)
                        fits(page, f"{vp} summary")
                        shot(page, f"eye-summary-{vp}")
                        for g in ("flappy-fox", "dlugi-lis"):
                            page.goto(f"{web}/games/{g}")
                            page.get_by_test_id("title-screen").wait_for(timeout=20000)
                            page.wait_for_timeout(300)
                            fits(page, f"{vp} {g}")
                            inside(page, page.get_by_test_id("play"), f"{vp} {g} play")
                        context.close()

                # ---------------- 3. flappy obstacles ----------------
                if "flappy" in only:
                    context, page = new_page(1600, 900)
                    for theme in ("las", "noc", "zima", "zlota_jesien"):
                        for level in ("easy", "hard", "nightmare"):
                            page.goto(f"{web}/games/flappy-fox?preview={theme}&level={level}")
                            page.get_by_test_id("title-screen").wait_for(timeout=20000)
                            page.evaluate("document.querySelector('[data-testid=title-screen]').style.display = 'none'")
                            page.wait_for_timeout(900)
                            if shots:
                                page.get_by_test_id("game-canvas").screenshot(path=str(shots / f"flappy-{theme}-{level}.png"))
                    check("flappy: the art renders in every theme and level", not errors, errors[:3])
                    context.close()

                # ---------------- 4. TV / remote ----------------
                if "tv" in only:
                    context, page = new_page(960, 540)
                    cdp = context.new_cdp_session(page)
                    page.goto(f"{web}/games/dlugi-lis")
                    page.get_by_test_id("title-screen").wait_for(timeout=20000)
                    page.wait_for_timeout(500)
                    trusted_key(cdp, "Enter")
                    wait_js(page, "document.querySelector('[data-testid=game-canvas]').dataset.phase === 'playing'", timeout=15000)
                    check("tv: Enter (OK) starts the game with the focus on Graj", True)
                    trusted_key(cdp, "ArrowRight")
                    trusted_key(cdp, "Escape")
                    page.get_by_test_id("pause-screen").wait_for(timeout=5000)
                    check("tv: Back/Escape pauses", True)
                    focused = page.evaluate("document.activeElement && document.activeElement.dataset.testid")
                    check("tv: the pause screen takes the focus", focused == "resume", focused)
                    ring = page.evaluate("getComputedStyle(document.activeElement).outlineWidth")
                    check("tv: the focus ring is visible", ring not in ("0px", ""), ring)
                    trusted_key(cdp, "Enter")
                    wait_js(page, "document.querySelector('[data-testid=game-canvas]').dataset.phase === 'playing'", timeout=5000)
                    check("tv: OK resumes", True)
                    page.evaluate("window.dispatchEvent(new KeyboardEvent('keydown', {key: 'MediaPlayPause', code: 'MediaPlayPause'}))")
                    page.wait_for_timeout(200)
                    check("tv: media play/pause pauses", page.get_by_test_id("pause-screen").count() == 1)
                    deadline = time.time() + 120
                    while time.time() < deadline and ok_json("/api/games/lisie-oko/pool", token=token)["movies"] < len(items):
                        time.sleep(2)
                    page.goto(f"{web}/games/ustawienia")
                    page.get_by_test_id("tv-mode").wait_for(timeout=20000)
                    page.get_by_test_id("tv-mode").select_option("on")
                    page.goto(f"{web}/games/lisie-oko")
                    page.get_by_test_id("eye-pool").wait_for(timeout=20000)
                    check("tv: TV mode marks the page", page.evaluate("document.documentElement.dataset.gamesTv") == "1")
                    shot(page, "tv-eye-menu")
                    page.get_by_test_id("start-training").focus()
                    trusted_key(cdp, "Enter")
                    page.get_by_test_id("eye-frame").wait_for(timeout=15000)
                    wait_js(page, "document.activeElement && document.activeElement.dataset.testid === 'eye-choices'", timeout=5000)
                    check("tv: the remote's focus waits on 'Wybierz z listy'", True)
                    trusted_key(cdp, "Enter")
                    wait_js(page, "document.activeElement && document.activeElement.dataset.testid === 'eye-choice'", timeout=10000)
                    check("tv: six titles to pick, the first focused", page.get_by_test_id("eye-choice").count() == 6, page.get_by_test_id("eye-choice").count())
                    shot(page, "tv-eye-choices")
                    trusted_key(cdp, "ArrowDown")
                    trusted_key(cdp, "Enter")
                    page.get_by_test_id("eye-reveal").wait_for(timeout=10000)
                    check("tv: a pick from the list ends the round (one try), no mouse used", True)
                    fits = page.evaluate("[document.scrollingElement.scrollHeight, innerHeight]")
                    check("tv: 960x540 still without page scroll in TV mode", fits[0] <= fits[1] + 2, fits)
                    shot(page, "tv-eye-reveal")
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
    print("PHASE39_UI_OK" if not report["failed"] else "PHASE39_UI_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
