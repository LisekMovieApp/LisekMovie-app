#!/usr/bin/env python3
"""Faza 36: UI polish, checked in a real browser (headless Chromium).

Starts lisek-server on a throw-away database and the built web app, seeds a
movie library, then:

  * tab arrows (admin tabs at 390 px): a click scrolls by whole tabs with an
    animation of 260–420 ms (sampled frame by frame, monotonic, no jump),
    the leftmost visible tab ends fully visible, the left arrow fades in,
    a second click during the animation goes on to the next tabs;
  * scrollbar: `color-scheme: dark`, `scrollbar-gutter: stable`, the page
    scrollbar is the thin Lisek one (11 px) where ::-webkit-scrollbar
    applies;
  * "Losuj": the API picks unwatched first, refuses an empty library (404),
    and the button on the library page opens /watch/<id>;
  * avatar menu (390 px, 1280 px, 2560×1080): opens from the avatar without
    moving it, no second avatar, fits the screen, menu roles, arrow keys,
    Esc closes and gives the focus back, a click outside closes;
  * no console errors.

Usage: phase36_ui_check.py --server target/debug/lisek-server
       --database-url postgres://…/postgres --web LisekMovie-Frontend [--shots DIR]
"""
import argparse, json, os, re, subprocess, sys, tempfile, time, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from phase31_browser_probe import free_port  # noqa: E402

VIEWPORTS = {"phone": (390, 844), "desktop": (1280, 860), "ultrawide": (2560, 1080)}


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

    database = "lisek_p36_" + uuid.uuid4().hex[:12]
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
        with tempfile.TemporaryDirectory(prefix="lisek-p36-") as tmp:
            root = Path(tmp)
            for d in ("movies", "empty"):
                (root / d).mkdir()
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config")})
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
            token = ok_json("/api/auth/login", "POST", {"username": "lemon", "password": password, "client": "probe", "device": "probe", "device_id": "probe-p36"})["token"]
            admin_id = psql("SELECT id FROM users WHERE username = 'lemon'")
            movies_lib = ok_json("/api/admin/libraries", "POST", {"name": "Filmy", "library_type": "movies", "root_paths": [str(root / "movies")], "save_metadata_in_media_folder": False}, token)["id"]
            empty_lib = ok_json("/api/admin/libraries", "POST", {"name": "Pusta", "library_type": "movies", "root_paths": [str(root / "empty")], "save_metadata_in_media_folder": False}, token)["id"]
            ids = [psql(f"INSERT INTO media_items (library_id, item_type, title, file_path, duration_seconds) VALUES ('{movies_lib}', 'movie', '{t}', '/m/{i}.mkv', 6000) RETURNING id")
                   for i, t in enumerate(["Alfa", "Beta", "Gamma"])]
            for watched in ids[:2]:
                psql(f"INSERT INTO user_media_state (user_id, item_id, watched) VALUES ('{admin_id}', '{watched}', true) "
                     f"ON CONFLICT (user_id, item_id) DO UPDATE SET watched = true")

            # --- Losuj: API --------------------------------------------------------------
            picks = {ok_json(f"/api/libraries/{movies_lib}/random?prefer_unwatched=true", token=token)["item_id"] for _ in range(8)}
            check("shuffle API: unwatched first", picks == {ids[2]}, sorted(picks))
            anything = {ok_json(f"/api/libraries/{movies_lib}/random?prefer_unwatched=false", token=token)["item_id"] for _ in range(30)}
            check("shuffle API: whole library draws more than one title", len(anything) > 1, len(anything))
            status, body = request(f"/api/libraries/{empty_lib}/random", token=token)
            check("shuffle API: empty library is 404 nothing_to_shuffle", status == 404 and b"nothing_to_shuffle" in body, [status, body[:120].decode()])
            check("shuffle API: needs a session", request(f"/api/libraries/{movies_lib}/random")[0] == 401)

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

                def new_page(w, h, reduced=False):
                    context = browser.new_context(viewport={"width": w, "height": h}, locale="pl-PL", reduced_motion="reduce" if reduced else "no-preference")
                    context.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    page = context.new_page()
                    page.on("console", lambda m: m.type == "error" and "Failed to load resource" not in m.text and errors.append(m.text[:300]))
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    return context, page

                # --- tab arrows ---------------------------------------------------------
                context, page = new_page(390, 844)
                page.goto(f"{web}/admin/libraries")
                strip = page.locator(".scroll-tabs:visible").first
                strip.wait_for()
                right = strip.locator("xpath=..").get_by_test_id("scroll-right")
                left = strip.locator("xpath=..").get_by_test_id("scroll-left")
                page.wait_for_timeout(300)
                check("tabs: the active tab is revealed on load (no animation needed)", strip.evaluate("e => { const a = e.querySelector('[aria-current=page]'); if (!a) return true; const r = e.getBoundingClientRect(), b = a.getBoundingClientRect(); return b.left >= r.left - 1 && b.right <= r.right + 1; }"))
                strip.evaluate("e => e.scrollLeft = 0")
                page.wait_for_timeout(300)
                before = strip.evaluate("e => e.scrollLeft")
                check("tabs: start at the left edge, left arrow hidden", left.get_attribute("aria-hidden") == "true", [before, left.get_attribute("aria-hidden")])
                samples = strip.evaluate("""(e) => new Promise((done) => {
                    const out = []; const t0 = performance.now();
                    e.parentElement.querySelector('[data-testid=scroll-right]').click();
                    const tick = () => { out.push([Math.round(performance.now() - t0), e.scrollLeft]);
                        if (performance.now() - t0 < 700) requestAnimationFrame(tick); else done(out); };
                    requestAnimationFrame(tick);
                })""")
                moves = [s for s in samples if s[1] != samples[0][1] or s is samples[0]]
                end = samples[-1][1]
                settled = next((t for t, x in samples if x == end), None)
                steps = [b[1] - a[1] for a, b in zip(samples, samples[1:])]
                check("tabs: arrow click scrolls", end > before, [before, end])
                check("tabs: animation lasts 260–420 ms", settled is not None and 230 <= settled <= 470, settled)
                check("tabs: monotonic, no backwards jump", all(d >= -0.5 for d in steps), min(steps) if steps else None)
                check("tabs: eased (several intermediate frames)", len({x for _, x in samples}) >= 6, len({x for _, x in samples}))
                largest = max(steps) if steps else 0
                check("tabs: no single-frame jump over half the distance", largest <= (end - before) * 0.5 + 1, [largest, end - before])
                cut = strip.evaluate("""(e) => { const r = e.getBoundingClientRect();
                    const kids = [...e.children].map(c => c.getBoundingClientRect()).filter(k => k.right > r.left + 1 && k.left < r.right - 1);
                    const first = kids[0];
                    // A tab cut on the left shows at most a sliver inside the margin (faded by the mask).
                    return first.left >= r.left - 1 ? 0 : Math.round(first.right - r.left); }""")
                at_max = end >= strip.evaluate("e => e.scrollWidth - e.clientWidth") - 1
                check("tabs: left edge on a tab border (at most a faded sliver of the previous tab)", cut <= 16 or at_max, cut)
                page.wait_for_timeout(250)
                check("tabs: left arrow fades in", left.get_attribute("aria-hidden") != "true" and left.evaluate("e => getComputedStyle(e).opacity") == "1")
                # A second click during the animation continues further.
                strip.evaluate("e => e.scrollLeft = 0")
                page.wait_for_timeout(250)
                one = strip.evaluate("""(e) => new Promise(d => { e.parentElement.querySelector('[data-testid=scroll-right]').click(); setTimeout(() => d(e.scrollLeft), 800); })""")
                strip.evaluate("e => e.scrollLeft = 0")
                page.wait_for_timeout(250)
                two = strip.evaluate("""(e) => new Promise(d => { const b = e.parentElement.querySelector('[data-testid=scroll-right]'); b.click();
                    setTimeout(() => b.click(), 120); setTimeout(() => d(e.scrollLeft), 1000); })""")
                check("tabs: a click during the animation goes further", two > one or two >= strip.evaluate("e => e.scrollWidth - e.clientWidth") - 1, [one, two])
                if shots:
                    page.screenshot(path=str(shots / "tabs-phone.png"))
                context.close()

                context, page = new_page(390, 844, reduced=True)
                page.goto(f"{web}/admin/libraries")
                page.locator(".scroll-tabs:visible").first.wait_for()
                page.wait_for_timeout(300)
                jumped = page.locator(".scroll-tabs:visible").first.evaluate("""(e) => new Promise(d => { e.parentElement.querySelector('[data-testid=scroll-right]').click();
                    requestAnimationFrame(() => d(e.scrollLeft)); })""")
                check("tabs: reduced motion jumps at once", jumped > 0, jumped)
                context.close()

                # --- scrollbar ------------------------------------------------------------
                context, page = new_page(1280, 600)
                page.goto(f"{web}/admin/libraries")
                page.wait_for_load_state("networkidle")
                styles = page.evaluate("""() => { const s = getComputedStyle(document.documentElement);
                    return { scheme: s.colorScheme, gutter: s.scrollbarGutter, bar: innerWidth - document.documentElement.clientWidth }; }""")
                check("scrollbar: color-scheme dark", "dark" in styles["scheme"], styles)
                check("scrollbar: gutter stable", styles["gutter"] == "stable", styles)
                check("scrollbar: thin Lisek page scrollbar (11 px) or overlay", styles["bar"] in (0, 11), styles)
                context.close()

                # --- Losuj in the library ---------------------------------------------------
                context, page = new_page(1280, 860)
                page.goto(f"{web}/library/{movies_lib}")
                button = page.get_by_role("button", name=re.compile("^Losuj: odtwórz"))
                button.first.wait_for(timeout=20000)
                check("shuffle: button is an icon, enabled", button.first.is_enabled() and button.first.locator("svg").count() > 0)
                button.first.click()
                page.wait_for_url(re.compile(r"/watch/"), timeout=15000)
                check("shuffle: opens the unwatched title", page.url.rstrip("/").endswith(ids[2]), page.url)
                context.close()

                # --- avatar menu -------------------------------------------------------------
                for name, (w, h) in VIEWPORTS.items():
                    context, page = new_page(w, h)
                    page.goto(f"{web}/admin/libraries")
                    avatar = page.get_by_role("button", name="Menu konta")
                    avatar.wait_for()
                    page.wait_for_timeout(200)
                    box0 = avatar.bounding_box()
                    check(f"{name}: avatar button ARIA", avatar.get_attribute("aria-haspopup") == "menu" and avatar.get_attribute("aria-expanded") == "false" and bool(avatar.get_attribute("aria-controls")))
                    avatar.click()
                    page.wait_for_timeout(450)
                    card = page.get_by_test_id("account-card")
                    box1 = avatar.bounding_box()
                    cb = card.bounding_box()
                    check(f"{name}: avatar does not move", abs(box0["x"] - box1["x"]) < 0.5 and abs(box0["y"] - box1["y"]) < 0.5, [box0, box1])
                    check(f"{name}: card fits the screen", cb["x"] >= 0 and cb["y"] >= 0 and cb["x"] + cb["width"] <= w + 0.5 and cb["y"] + cb["height"] <= h + 0.5, cb)
                    check(f"{name}: card grows around the avatar", cb["x"] <= box1["x"] and cb["x"] + cb["width"] >= box1["x"] + box1["width"] and cb["y"] <= box1["y"], [cb, box1])
                    check(f"{name}: no second avatar", card.locator("img").count() == 0 and card.get_by_text("L", exact=True).count() == 0)
                    info = card.get_by_text("Zalogowany jako:").bounding_box()
                    check(f"{name}: info left of the avatar, same row", info["x"] + info["width"] <= box1["x"] + 1 and info["y"] < box1["y"] + box1["height"], [info, box1])
                    menu = page.get_by_role("menu")
                    items = menu.locator("[role^=menuitem]")
                    labels = [items.nth(i).inner_text().strip() for i in range(items.count())]
                    check(f"{name}: entries in order, Wyloguj last and red", labels[:2] == ["Playlisty", "Ustawienia profilu"] and "Panel administratora" in " ".join(labels) and labels[-1].startswith("Wyloguj")
                          and items.last.evaluate("e => getComputedStyle(e).color") != items.first.evaluate("e => getComputedStyle(e).color"), labels)
                    clip = card.evaluate("e => getComputedStyle(e).clipPath")
                    check(f"{name}: card fully open", card.evaluate("e => getComputedStyle(e).opacity") == "1" and "150%" in clip, clip)
                    if shots:
                        page.screenshot(path=str(shots / f"avatar-{name}.png"))
                    page.keyboard.press("ArrowDown")
                    focused = page.evaluate("document.activeElement.getAttribute('role')")
                    check(f"{name}: arrow keys move inside the menu", focused and focused.startswith("menuitem"), focused)
                    page.keyboard.press("Escape")
                    page.wait_for_timeout(250)
                    check(f"{name}: Esc closes, focus back on the avatar",
                          avatar.get_attribute("aria-expanded") == "false" and page.evaluate("document.activeElement.getAttribute('aria-haspopup')") == "menu"
                          and card.evaluate("e => getComputedStyle(e).visibility") == "hidden")
                    avatar.click()
                    page.wait_for_timeout(300)
                    page.mouse.click(5, h - 5)
                    page.wait_for_timeout(250)
                    check(f"{name}: click outside closes", avatar.get_attribute("aria-expanded") == "false")
                    context.close()

                check("browser: no console errors", not errors, errors[:10])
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
