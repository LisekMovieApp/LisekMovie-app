#!/usr/bin/env python3
"""Faza 40: games in a real browser (headless Chromium): sound, languages, achievements.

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
    ap.add_argument("--only", default="audio,i18n,ach")
    ap.add_argument("--shots", default=None)
    args = ap.parse_args()
    only = set(args.only.split(","))
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)

    database = "lisek_p40ui_" + uuid.uuid4().hex[:12]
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
        with tempfile.TemporaryDirectory(prefix="lisek-p40ui-") as tmp:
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
            if "i18n" in only or "audio" in only:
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

                # Web Audio instrumentation: every context is recorded and every
                # connection to the speakers also feeds an analyser (RMS of the output).
                AUDIO_PROBE = """
                (() => {
                  const Orig = window.AudioContext;
                  if (!Orig || window.__probe) return;
                  window.__probe = { contexts: [], analysers: [] };
                  window.AudioContext = class extends Orig {
                    constructor(...a) {
                      super(...a);
                      window.__probe.contexts.push(this);
                      const an = this.createAnalyser();
                      an.fftSize = 2048;
                      this.__an = an;
                      window.__probe.analysers.push(an);
                    }
                  };
                  const connect = AudioNode.prototype.connect;
                  AudioNode.prototype.connect = function (dest, ...rest) {
                    if (dest && dest === this.context.destination && this.context.__an) connect.call(this, this.context.__an);
                    return connect.call(this, dest, ...rest);
                  };
                })();
                """
                PEAK = """async (ms) => {
                  const end = performance.now() + ms; let peak = 0;
                  const buf = new Float32Array(2048);
                  while (performance.now() < end) {
                    for (const an of window.__probe.analysers) {
                      if (an.context.state === 'closed') continue;
                      an.getFloatTimeDomainData(buf);
                      let s = 0; for (const v of buf) s += v * v;
                      peak = Math.max(peak, Math.sqrt(s / buf.length));
                    }
                    await new Promise((r) => setTimeout(r, 30));
                  }
                  return peak;
                }"""
                LIVE = "() => window.__probe.contexts.filter((c) => c.state !== 'closed').length"

                def audio_page(w=1280, h=720):
                    context = browser.new_context(viewport={"width": w, "height": h}, locale="pl-PL")
                    context.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    context.add_init_script(AUDIO_PROBE)
                    page = context.new_page()
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    return context, page

                def set_muted(value):
                    me = ok_json("/api/games/me", token=token)
                    ok_json("/api/games/me/settings", "PUT", {**me["settings"], "muted": value}, token)

                def play_and_measure(page, game):
                    page.get_by_test_id("title-screen").wait_for(timeout=20000)
                    page.wait_for_timeout(500)
                    page.get_by_test_id("play").click()
                    wait_js(page, "document.querySelector('[data-testid=game-canvas]').dataset.phase === 'playing'", timeout=15000)
                    for _ in range(4):
                        page.keyboard.press("Space" if game == "flappy-fox" else "ArrowDown")
                        page.wait_for_timeout(120)
                    return page.evaluate(PEAK, 1500)

                # ---------------- audio ----------------
                if "audio" in only:
                    set_muted(False)
                    # Control: sound comes out when not muted (the probe works).
                    context, page = audio_page()
                    page.goto(f"{web}/games/flappy-fox")
                    loud = play_and_measure(page, "flappy-fox")
                    check("audio control: unmuted game makes sound (probe works)", loud > 0.01, loud)
                    context.close()

                    # Mute in the game, go home, come back, play.
                    context, page = audio_page()
                    page.goto(f"{web}/games/flappy-fox")
                    page.get_by_test_id("title-screen").wait_for(timeout=20000)
                    page.wait_for_timeout(500)
                    page.get_by_test_id("mute").click()
                    page.wait_for_timeout(900)
                    check("audio: the icon says muted", page.get_by_test_id("mute").get_attribute("aria-pressed") == "true")
                    peak = play_and_measure(page, "flappy-fox")
                    check("audio: muted in this visit, the game is silent", peak < 0.001, peak)
                    # Inside the app (no reload): the menu's links, like a player does.
                    page.get_by_role("link", name="Strona główna").first.click()
                    page.wait_for_url(f"{web}/", timeout=15000)
                    page.wait_for_timeout(800)
                    page.get_by_role("link", name="Gry").first.click()
                    page.get_by_test_id("open-flappy-fox").click()
                    peak = play_and_measure(page, "flappy-fox")
                    check("audio: home and back inside the app, still silent", peak < 0.001, peak)
                    check("audio: one live AudioContext after leaving and coming back (no ghost)", page.evaluate(LIVE) == 1, page.evaluate(LIVE))
                    page.get_by_role("link", name="Gry").first.click()
                    page.get_by_test_id("open-dlugi-lis").click()
                    peak = play_and_measure(page, "dlugi-lis")
                    check("audio: Flappy -> Długi Lis inside the app, still silent, one context", peak < 0.001 and page.evaluate(LIVE) == 1, [peak, page.evaluate(LIVE)])
                    page.goto(f"{web}/")
                    page.wait_for_timeout(800)
                    page.goto(f"{web}/games/flappy-fox")
                    peak = play_and_measure(page, "flappy-fox")
                    check("audio: after home and back, still silent", peak < 0.001, peak)
                    check("audio: after home and back, the icon says muted", page.get_by_test_id("mute").get_attribute("aria-pressed") == "true")
                    page.reload()
                    peak = play_and_measure(page, "flappy-fox")
                    check("audio: after a reload, still silent", peak < 0.001, peak)
                    page.go_back()
                    page.wait_for_timeout(500)
                    page.go_forward()
                    peak = play_and_measure(page, "flappy-fox")
                    check("audio: after Back and Forward, still silent", peak < 0.001, peak)
                    page.goto(f"{web}/games/dlugi-lis")
                    peak = play_and_measure(page, "dlugi-lis")
                    check("audio: Flappy -> Długi Lis, still silent", peak < 0.001, peak)
                    check("audio: one live AudioContext after switching games (no ghost)", page.evaluate(LIVE) <= 1, page.evaluate(LIVE))
                    page.goto(f"{web}/games/lisie-oko")
                    page.get_by_test_id("eye-pool").wait_for(timeout=20000)
                    deadline = time.time() + 120
                    while time.time() < deadline and ok_json("/api/games/lisie-oko/pool", token=token)["movies"] < len(items):
                        time.sleep(2)
                    page.reload()
                    page.get_by_test_id("start-training").click()
                    page.get_by_test_id("eye-frame").wait_for(timeout=15000)
                    page.get_by_test_id("eye-skip").click()
                    peak = page.evaluate(PEAK, 1500)
                    check("audio: Lisie Oko, still silent", peak < 0.001, peak)
                    # A second tab of the same account.
                    tab2 = context.new_page()
                    tab2.goto(f"{web}/games/flappy-fox")
                    peak = play_and_measure(tab2, "flappy-fox")
                    check("audio: a second tab is silent too", peak < 0.001, peak)
                    # Unmute in tab 2: tab 1 follows (storage event), no reload.
                    tab2.get_by_test_id("mute").click()
                    tab2.wait_for_timeout(1200)
                    page.goto(f"{web}/games/dlugi-lis")
                    loud = play_and_measure(page, "dlugi-lis")
                    check("audio: unmuting in another tab is heard here", loud > 0.01, loud)
                    context.close()

                POLISH = r"[ąćęłńóśźżĄĆĘŁŃÓŚŹŻ]"
                MEDIA = ["Żółć", "Las nocą", "Jesień", "Świt", "Mgła"]  # library titles stay as they are

                def leaks(page, label):
                    text = page.evaluate("document.body.innerText")
                    for m in MEDIA:
                        text = text.replace(m, "")
                    import re
                    raw = sorted(set(re.findall(r"\b(?:games|common|nav|profile|admin)\.[a-z_]+\.[a-z_.]+", text)))
                    polish = sorted(set(w for w in re.findall(r"\S*" + POLISH + r"\S*", text)))
                    check(f"en {label}: no raw keys", not raw, raw[:10])
                    check(f"en {label}: no Polish words", not polish, polish[:15])
                    return text

                lemon_id = psql("SELECT id FROM users WHERE username = 'lemon'")

                # ---------------- i18n ----------------
                if "i18n" in only:
                    deadline = time.time() + 120
                    while time.time() < deadline and ok_json("/api/games/lisie-oko/pool", token=token)["movies"] < len(items):
                        time.sleep(2)
                    psql(f"UPDATE users SET ui_language = 'en' WHERE id = '{lemon_id}'")
                    # Some progress, so the achievements page shows bars, dates and a hidden secret.
                    psql(f"INSERT INTO game_achievements (user_id, achievement, source) VALUES ('{lemon_id}', 'flappy_first', 'game'), ('{lemon_id}', 'snake_len_20', 'backfill'), ('{lemon_id}', 'all_night_owl', 'game')")
                    psql(f"INSERT INTO game_scores (game_key, user_id, score, difficulty, mode, duration_ms, meta, verified, achieved_at) SELECT 'flappy-fox', '{lemon_id}', 7, 'easy', 'classic', 60000, '{{\"passed\": 7}}', true, now() - (d || ' days')::interval FROM generate_series(0, 2) d")
                    context, page = new_page(1440, 900)
                    page.goto(f"{web}/games")
                    page.get_by_test_id("open-flappy-fox").wait_for(timeout=20000)
                    page.wait_for_timeout(500)
                    text = leaks(page, "hub")
                    check("en hub: English game names", "Long Fox" in text and "Fox Eye" in text and "Długi Lis" not in text, None)
                    shot(page, "en-hub", full=True)
                    for g in ("flappy-fox", "dlugi-lis"):
                        page.goto(f"{web}/games/{g}")
                        page.get_by_test_id("title-screen").wait_for(timeout=20000)
                        page.wait_for_timeout(500)
                        leaks(page, g)
                        label = page.get_by_test_id("game-canvas").get_attribute("aria-label")
                        check(f"en {g}: canvas label in English", label and label.endswith("game board"), label)
                        shot(page, f"en-{g}")
                    page.goto(f"{web}/games/lisie-oko")
                    page.get_by_test_id("eye-pool").wait_for(timeout=20000)
                    page.wait_for_timeout(400)
                    leaks(page, "fox eye menu")
                    shot(page, "en-lisie-oko-menu")
                    page.get_by_test_id("start-training").click()
                    wait_js(page, "() => { const i = document.querySelector('[data-testid=eye-frame]'); return i && i.complete && i.naturalWidth > 0; }", timeout=15000)
                    page.wait_for_timeout(400)
                    leaks(page, "fox eye round")
                    shot(page, "en-lisie-oko-round")
                    page.get_by_test_id("eye-skip").click()
                    page.get_by_test_id("eye-reveal").wait_for(timeout=10000)
                    page.wait_for_timeout(300)
                    leaks(page, "fox eye reveal")
                    shot(page, "en-lisie-oko-reveal")
                    page.goto(f"{web}/games/osiagniecia")
                    page.get_by_test_id("achievement").first.wait_for(timeout=20000)
                    page.wait_for_timeout(400)
                    text = leaks(page, "achievements")
                    meta = ok_json("/api/games/meta", token=token)
                    check("en achievements: every achievement listed", page.get_by_test_id("achievement").count() == len(meta["achievements"]), [page.get_by_test_id("achievement").count(), len(meta["achievements"])])
                    check("en achievements: names in English", "First Flight" in text and "A Year with the Fox" in text, None)
                    hidden = page.locator("[data-secret=hidden]")
                    check("en achievements: secret ones show ???", hidden.count() >= 3 and "???" in hidden.first.inner_text(), hidden.count())
                    owl = page.locator("[data-key=all_night_owl]")
                    check("en achievements: an earned secret shows its name", owl.count() == 1 and "???" not in owl.inner_text(), owl.inner_text() if owl.count() else None)
                    streak = page.locator("[data-key=all_streak_7] [role=progressbar]")
                    check("en achievements: a streak bar shows progress (3 of 7)", streak.count() == 1 and streak.get_attribute("aria-valuenow") == "3", streak.get_attribute("aria-label") if streak.count() else None)
                    check("en achievements: rarity waits for enough players", "Rarity shows once enough people play" in text, None)
                    page.get_by_test_id("ach-filter-got").click()
                    page.wait_for_timeout(200)
                    check("en achievements: filter 'Earned'", 3 <= page.get_by_test_id("achievement").count() < len(meta["achievements"]), page.get_by_test_id("achievement").count())
                    page.get_by_test_id("ach-filter-all").click()
                    shot(page, "en-achievements", full=True)
                    page.goto(f"{web}/games/ustawienia")
                    page.wait_for_load_state("networkidle")
                    page.wait_for_timeout(400)
                    leaks(page, "game settings")
                    shot(page, "en-settings", full=True)
                    page.goto(f"{web}/admin/games")
                    page.get_by_test_id("admin-achievements").wait_for(timeout=20000)
                    page.wait_for_timeout(400)
                    leaks(page, "admin games")
                    page.get_by_test_id("admin-achievements").scroll_into_view_if_needed()
                    shot(page, "en-admin-achievements")
                    context.close()

                    # Switching the language without a reload: texts and ARIA follow.
                    context, page = new_page(1280, 800)
                    page.goto(f"{web}/settings/profile")
                    select = page.locator("select:has(option[value=en])").first
                    select.wait_for(timeout=20000)
                    page.evaluate("window.__noReload = 1")
                    select.select_option("pl")
                    wait_js(page, "() => document.body.innerText.includes('Strona główna')", timeout=10000)
                    page.get_by_role("link", name="Gry").first.click()
                    page.get_by_test_id("open-flappy-fox").wait_for(timeout=20000)
                    page.get_by_test_id("open-flappy-fox").click()
                    page.get_by_test_id("game-canvas").wait_for(timeout=20000)
                    pl_label = page.get_by_test_id("game-canvas").get_attribute("aria-label")
                    page.go_back()
                    page.go_back()
                    select = page.locator("select:has(option[value=en])").first
                    select.wait_for(timeout=20000)
                    select.select_option("en")
                    wait_js(page, "() => document.body.innerText.includes('Home')", timeout=10000)
                    page.go_forward()
                    page.go_forward()
                    page.get_by_test_id("game-canvas").wait_for(timeout=20000)
                    page.wait_for_timeout(300)
                    en_label = page.get_by_test_id("game-canvas").get_attribute("aria-label")
                    same_page = page.evaluate("window.__noReload === 1")
                    check("i18n: language switch without reload changes texts and ARIA", same_page and pl_label != en_label and en_label.endswith("game board") and "Play" in page.get_by_test_id("title-screen").inner_text(), [same_page, pl_label, en_label])
                    context.close()

                    # Pseudo-language (+40 %): the game screens still fit (Faza 39 viewports).
                    for (w, h) in FIT_VIEWPORTS:
                        vp = f"{w}x{h}"
                        mobile = w < 900 and (w, h) in ((390, 844), (844, 390), (820, 1180))
                        context, page = new_page(w, h, mobile=mobile)
                        context.add_init_script("try { localStorage.setItem('lisek.i18n.pseudo', '1') } catch {}")
                        for g in ("flappy-fox", "dlugi-lis"):
                            page.goto(f"{web}/games/{g}")
                            page.get_by_test_id("title-screen").wait_for(timeout=20000)
                            wait_js(page, "() => document.body.innerText.includes('~~~')", timeout=10000)
                            page.wait_for_timeout(300)
                            m = page.evaluate("[document.scrollingElement.scrollHeight, innerHeight, document.scrollingElement.scrollWidth, innerWidth]")
                            check(f"pseudo {vp} {g}: no page scroll", m[0] <= m[1] + 2 and m[2] <= m[3] + 2, m)
                            b = page.get_by_test_id("play").bounding_box()
                            check(f"pseudo {vp} {g}: play inside", b is not None and b["y"] + b["height"] <= h + 1 and b["x"] + b["width"] <= w + 1, b)
                            if (w, h) in ((1280, 720), (390, 844)):
                                shot(page, f"pseudo-{g}-{vp}")
                        page.goto(f"{web}/games/lisie-oko")
                        page.get_by_test_id("eye-pool").wait_for(timeout=20000)
                        page.wait_for_timeout(300)
                        m = page.evaluate("[document.scrollingElement.scrollHeight, innerHeight, document.scrollingElement.scrollWidth, innerWidth]")
                        check(f"pseudo {vp} fox eye menu: no sideways scroll", m[2] <= m[3] + 2, m)
                        context.close()
                    psql(f"UPDATE users SET ui_language = 'pl' WHERE id = '{lemon_id}'")

                # ---------------- achievements in the panel and on boards ----------------
                if "ach" in only:
                    psql(f"INSERT INTO game_achievements (user_id, achievement, source) VALUES ('{lemon_id}', 'flappy_nightmare_100', 'game'), ('{lemon_id}', 'flappy_10', 'game') ON CONFLICT DO NOTHING")
                    psql(f"INSERT INTO game_scores (game_key, user_id, score, difficulty, mode, duration_ms, meta, verified) VALUES ('flappy-fox', '{lemon_id}', 12, 'normal', 'classic', 60000, '{{\"passed\": 12}}', true)")
                    context, page = new_page(1440, 900)
                    page.goto(f"{web}/games/flappy-fox")
                    page.get_by_test_id("title-screen").wait_for(timeout=20000)
                    badge = page.get_by_test_id("board-badge")
                    try:
                        badge.first.wait_for(timeout=10000)
                    except Exception:
                        pass
                    classes = [badge.nth(i).get_attribute("class") for i in range(badge.count())]
                    check("board: badges coloured by tier (legendary among them)", any("badge-legendary" in c for c in classes), classes)
                    shot(page, "pl-board-badges")
                    page.goto(f"{web}/admin/games")
                    page.get_by_test_id("admin-achievements").wait_for(timeout=20000)
                    page.get_by_test_id("ach-tab-streaks").click()
                    check("admin: a category's achievements", page.locator("[data-testid=admin-ach-all_streak_365]").count() == 1, None)
                    page.get_by_test_id("ach-player").select_option(lemon_id)
                    page.get_by_test_id("ach-player-list").wait_for(timeout=10000)
                    check("admin: the player's achievements", page.get_by_test_id("ach-player-list").locator("li").count() >= 2, None)
                    page.get_by_test_id("ach-player-reset").click()
                    confirm = page.get_by_test_id("ach-reset-confirm")
                    page.get_by_test_id("ach-reset-word").fill("reset")
                    early = confirm.is_disabled()
                    page.get_by_test_id("ach-reset-word").fill("resetuj")
                    check("admin: reset needs the word (any case)", early and confirm.is_enabled(), early)
                    shot(page, "pl-admin-reset")
                    confirm.click()
                    page.wait_for_timeout(1000)
                    left = psql(f"SELECT count(*) FROM game_achievements WHERE user_id = '{lemon_id}'")
                    logged = psql("SELECT action FROM game_admin_log ORDER BY at DESC LIMIT 1")
                    check("admin: player's achievements reset and logged", left == "0" and logged == "achievements_reset", [left, logged])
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
    print("PHASE40_UI_OK" if not report["failed"] else "PHASE40_UI_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
