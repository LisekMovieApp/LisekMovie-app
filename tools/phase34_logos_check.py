#!/usr/bin/env python3
"""Faza 34: metadata-provider logos in a real browser (Playwright/Chromium).

Starts lisek-server on a throw-away database and the built web app
(`node server.js`), signs in as the admin and checks:
  * Admin → Wtyczki at 390 px (phone), 1280 px and 2560×1080 (21:9):
    every provider card has a logo tile (an <img> that decoded, or the
    initials tile for OMDb), all tiles have the same size, cards in one
    row have the same height, the grid uses several columns on wide
    screens, a disabled plugin's tile is dimmed;
  * the gear dialog shows the provider's logo as a link to its site;
  * /about: every logo loads, TMDB's notice and TheTVDB's attribution
    with a link to thetvdb.com are there, external links open in a new
    tab with rel="noopener noreferrer";
  * a logo file is served with the right Content-Type and a long cache.

Usage: phase34_logos_check.py --server target/debug/lisek-server
       --database-url postgres://…/postgres --web LisekMovie-Frontend [--shots DIR]
"""
import argparse, json, os, subprocess, sys, tempfile, time, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from phase31_browser_probe import free_port  # noqa: E402
from perf_server import wait_js  # noqa: E402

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

    database = "lisek_p34_" + uuid.uuid4().hex[:12]
    admin = urllib.parse.urlsplit(args.database_url)
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    procs = []
    report = {"checks": {}, "failed": []}

    def check(name, ok, detail=None):
        report["checks"][name] = {"ok": bool(ok), **({"detail": detail} if detail is not None else {})}
        if not ok:
            report["failed"].append(name)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p34-") as tmp:
            root = Path(tmp)
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config")})
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))

            def request(path, method="GET", data=None, token=None, url=None):
                h = {}
                if token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request((url or base) + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
                try:
                    r = urllib.request.urlopen(req, timeout=30)
                except urllib.error.HTTPError as e:
                    r = e
                return r.status, r.read(), r.headers

            def ok_json(path, method="GET", data=None, token=None):
                status, body, _ = request(path, method, data, token)
                assert status in (200, 201, 202, 204), (path, status, body)
                return json.loads(body) if body else None

            for _ in range(200):
                try:
                    if request("/api/health")[0] == 200:
                        break
                except OSError:
                    time.sleep(.1)
            password = uuid.uuid4().hex
            ok_json("/api/setup/finish", "POST", {"database": {"host": admin.hostname, "port": admin.port or 5432, "database": database,
                    "username": urllib.parse.unquote(admin.username or ""), "password": urllib.parse.unquote(admin.password or "")},
                    "admin_username": "admin", "admin_password": password, "ui_language": "pl"})
            token = ok_json("/api/auth/login", "POST", {"username": "admin", "password": password, "client": "probe", "device": "probe", "device_id": "probe"})["token"]
            providers = ok_json("/api/admin/providers", token=token)
            # one plugin switched off, to see the dimmed tile
            off = next(p for p in providers if p["provider_key"] == "imvdb")
            ok_json("/api/admin/providers/imvdb", "PUT", {"enabled": False, "priority": off["priority"]}, token)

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
                for name, (w, h) in VIEWPORTS.items():
                    context = browser.new_context(viewport={"width": w, "height": h})
                    context.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    page = context.new_page()
                    page.on("console", lambda m: m.type == "error" and errors.append(m.text[:300]))
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    page.goto(f"{web}/admin/plugins")
                    page.wait_for_selector("li[data-provider]")
                    wait_js(page, "[...document.querySelectorAll('li[data-provider] img')].every(i => i.complete)", timeout=10000)
                    cards = page.evaluate("""() => [...document.querySelectorAll('li[data-provider]')].map(li => {
                        const tile = li.querySelector('.provider-tile'); const img = tile.querySelector('img');
                        const r = li.getBoundingClientRect(), t = tile.getBoundingClientRect();
                        return { key: li.dataset.provider, top: Math.round(r.top + scrollY), height: Math.round(r.height), left: Math.round(r.left),
                          tileW: Math.round(t.width), tileH: Math.round(t.height), opacity: getComputedStyle(tile).opacity,
                          img: img ? { ok: img.naturalWidth > 0, alt: img.alt } : null,
                          fallback: tile.querySelector('[data-fallback]')?.textContent ?? null };
                    })""")
                    keys = sorted(c["key"] for c in cards)
                    check(f"{name}: every provider has a card", keys == sorted(p["provider_key"] for p in providers), keys)
                    bad = [c["key"] for c in cards if not ((c["img"] and c["img"]["ok"]) or (c["key"] == "omdb" and c["fallback"] == "OM"))]
                    check(f"{name}: logos decoded (OMDb = initials)", not bad, bad)
                    sizes = {(c["tileW"], c["tileH"]) for c in cards}
                    check(f"{name}: tiles all the same size", len(sizes) == 1, sorted(sizes))
                    rows = {}
                    for c in cards:
                        rows.setdefault(c["top"], []).append(c["height"])
                    uneven = {top: hs for top, hs in rows.items() if len(set(hs)) > 1}
                    check(f"{name}: cards in a row have equal height", not uneven, uneven)
                    columns = max(len(v) for v in rows.values())
                    want = {"phone": 1, "desktop": 2, "ultrawide": 4}[name]
                    check(f"{name}: columns >= {want}", columns >= want if name != "phone" else columns == 1, columns)
                    dim = next(c for c in cards if c["key"] == "imvdb")
                    check(f"{name}: disabled plugin dimmed", float(dim["opacity"]) < 0.5, dim["opacity"])
                    check(f"{name}: no horizontal scroll", page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
                    if shots:
                        page.screenshot(path=str(shots / f"plugins-{name}.png"), full_page=True)
                    if name == "desktop":
                        page.locator("li[data-provider='tmdb'] button[aria-label]").last.click()
                        dialog = page.get_by_role("dialog")
                        link = dialog.get_by_role("link", name="Strona TMDB, otwiera się w nowej karcie")
                        check("dialog: logo links to the provider", link.get_attribute("href") == "https://www.themoviedb.org"
                              and link.get_attribute("rel") == "noopener noreferrer" and link.get_attribute("target") == "_blank")
                        if shots:
                            dialog.screenshot(path=str(shots / "dialog-tmdb.png"))
                        page.keyboard.press("Escape")

                        page.goto(f"{web}/about")
                        page.wait_for_selector("[data-attribution='tmdb']")
                        wait_js(page, "[...document.querySelectorAll('main img')].every(i => i.complete)", timeout=10000)
                        broken = page.evaluate("[...document.querySelectorAll('main img')].filter(i => !i.naturalWidth).map(i => i.alt)")
                        check("about: all logos load", not broken, broken)
                        text = page.inner_text("main")
                        check("about: TMDB notice", "This product uses the TMDB API but is not endorsed or certified by TMDB." in text)
                        check("about: TheTVDB attribution", "Metadata provided by TheTVDB." in text)
                        tvdb = page.evaluate("[...document.querySelectorAll('[data-attribution=tvdb] a')].map(a => a.href)")
                        check("about: direct link to TheTVDB.com", any(h.rstrip('/') == "https://thetvdb.com" for h in tvdb), tvdb)
                        unsafe = page.evaluate("[...document.querySelectorAll('main a[target=_blank]')].filter(a => a.rel !== 'noopener noreferrer').map(a => a.href)")
                        check("about: new-tab links have rel=noopener noreferrer", not unsafe, unsafe)
                        # TMDB: its logo is less prominent than the app's own logo
                        sizes = page.evaluate("""() => { const app = document.querySelector('main img[alt=LisekMovie]').getBoundingClientRect();
                            const tmdb = document.querySelector('[data-attribution=tmdb] img').getBoundingClientRect();
                            return { app: app.width * app.height, tmdb: tmdb.width * tmdb.height }; }""")
                        check("about: TMDB logo smaller than the app logo", sizes["tmdb"] < sizes["app"], sizes)
                        if shots:
                            page.screenshot(path=str(shots / "about.png"), full_page=True)
                        src = page.evaluate("document.querySelector('[data-attribution=tmdb] img').getAttribute('src')")
                        status, _, headers = request(src, url=web)
                        check("asset: svg Content-Type and long cache", status == 200 and headers.get("Content-Type", "").startswith("image/svg+xml")
                              and "immutable" in headers.get("Cache-Control", ""), {"status": status, "type": headers.get("Content-Type"), "cache": headers.get("Cache-Control")})
                        png = page.evaluate("document.querySelector('[data-attribution=tvdb] img').getAttribute('src')")
                        status, _, headers = request(png, url=web)
                        check("asset: png Content-Type", status == 200 and headers.get("Content-Type") == "image/png", headers.get("Content-Type"))
                    context.close()
                check("no console errors", not errors, errors)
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
