"""Faza 44 in a real browser (Chromium, Playwright): icons in the admin tab bars.

* Every admin tab: the page opens, every tab in the bar has a visible icon
  (decorative, aria-hidden), the current tab's icon has the accent colour of
  its label, the icon sits on the text's centre line, no horizontal page scroll.
* Narrow screens (390 px): the other tabs show their icon only (label as a
  tooltip and for screen readers), the current one with its label; ScrollTabs
  still brings the current tab into view and the arrows still scroll.
* The bar's height did not change: `--baseline FILE` compares with the
  heights the same script wrote for the previous build (`--write-baseline`).
* Keyboard: a tab focused with Tab shows a focus ring.
* The TV bar, the statistics tabs and the channel studio show icons too.
* `--shots DIR`: the bar at 390, 820, 1280, 1920 and 2560 px (docs/screens/faza44).

Usage: python tools/phase44_ui_check.py --server PATH --database-url URL --web LisekMovie-Frontend \
       [--node node] [--shots DIR] [--baseline FILE | --write-baseline FILE]
"""
import argparse, json, os, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402

TABS = ["/admin/dashboard", "/admin/users", "/admin/plugins", "/admin/stats", "/admin/api", "/admin/clients",
        "/admin/playback", "/admin/trickplay", "/admin/notifications", "/admin/tv", "/admin/games",
        "/admin/libraries", "/admin/media/fallback", "/admin/reports", "/admin/logs"]
WIDTHS = [390, 820, 1280, 1920, 2560]
BAR = "div.pt-24 > nav:first-of-type"

# Geometry of the bar's links, measured in the page.
MEASURE = """(sel) => {
  const nav = document.querySelector(sel);
  const links = [...nav.querySelectorAll('a[href^="/admin/"]')];
  const scroller = links[0].parentElement;
  const out = links.map((a) => {
    const svg = a.querySelector('svg');
    const label = [...a.querySelectorAll('span')].find((s) => s.children.length === 0 && s.textContent.trim() && !s.className.includes('rounded-full'));
    const r = svg ? svg.getBoundingClientRect() : null;
    const l = label ? label.getBoundingClientRect() : null;
    const range = document.createRange();
    if (label) range.selectNodeContents(label);
    const text = label ? range.getBoundingClientRect() : null;
    return {
      href: a.getAttribute('href'), current: a.getAttribute('aria-current') === 'page',
      title: a.getAttribute('title'), text: a.textContent.trim(),
      svg: !!svg, hidden: svg ? svg.getAttribute('aria-hidden') : null,
      visible: !!r && r.width > 0 && r.height > 0,
      svgColor: svg ? getComputedStyle(svg).color : null, stroke: svg ? getComputedStyle(svg).stroke : null,
      linkColor: getComputedStyle(a).color,
      iconMid: r ? r.top + r.height / 2 : null, textMid: text && text.height ? text.top + text.height / 2 : null,
      labelShown: !!l && l.width > 1, height: a.getBoundingClientRect().height,
      left: a.getBoundingClientRect().left, right: a.getBoundingClientRect().right
    };
  });
  const sr = scroller.getBoundingClientRect();
  return { links: out, navHeight: nav.getBoundingClientRect().height, scrollLeft: scroller.scrollLeft,
           scrollWidth: scroller.scrollWidth, clientWidth: scroller.clientWidth, view: [sr.left, sr.right],
           pageScroll: document.documentElement.scrollWidth - document.documentElement.clientWidth };
}"""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--shots")
    ap.add_argument("--baseline")
    ap.add_argument("--write-baseline")
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    database = "lisek_p44ui_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    report = {"failed": [], "total": 0, "heights": {}}
    procs = []

    def check(name, ok, detail=None):
        report["total"] += 1
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:400]}"), flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p44ui-") as tmp:
            root = Path(tmp)
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off",
                        "LISEK_HW_AUTODETECT": "0"})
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
            admin = ok_json("/api/auth/login", "POST", {"username": "lemon", "password": password, "client": "web", "device": "p44", "device_id": "p44"})["token"]
            channel = ok_json("/api/admin/tv/channels", "POST", {"name": "Lisek TV", "number": "1", "timezone": "Europe/Warsaw"}, admin)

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

                def page_at(width, height=900):
                    ctx = browser.new_context(viewport={"width": width, "height": height}, locale="pl-PL", device_scale_factor=2 if shots else 1)
                    ctx.add_cookies([{"name": "lisek_session", "value": admin, "url": web}])
                    page = ctx.new_page()
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    return ctx, page

                def open_tab(page, href):
                    page.goto(web + href, wait_until="domcontentloaded", timeout=60_000)
                    page.locator(f"{BAR} a[href='{href}'][aria-current=page]").wait_for(timeout=30_000)
                    page.wait_for_timeout(700)  # ScrollTabs settles (animation up to 420 ms)
                    return page.evaluate(MEASURE, BAR)

                # The heights of the bar, also for the previous build (--write-baseline).
                for width in WIDTHS:
                    ctx, page = page_at(width)
                    m = open_tab(page, "/admin/dashboard")
                    report["heights"][str(width)] = round(m["navHeight"], 2)
                    if shots and not args.write_baseline:
                        page.locator(BAR).screenshot(path=str(shots / f"admin-bar-{width}.png"))
                    ctx.close()
                if args.write_baseline:
                    Path(args.write_baseline).write_text(json.dumps(report["heights"]))
                    print("BASELINE " + json.dumps(report["heights"]))
                    browser.close()
                    return

                if args.baseline:
                    before = json.loads(Path(args.baseline).read_text())
                    for width in WIDTHS:
                        b, a = before[str(width)], report["heights"][str(width)]
                        check(f"{width} px: the bar keeps its height ({b} -> {a})", abs(a - b) < 0.5, [b, a])

                # Every tab, wide screen.
                ctx, page = page_at(1280)
                gold = None
                for href in TABS:
                    m = open_tab(page, href)
                    links = m["links"]
                    current = [l for l in links if l["current"]]
                    check(f"{href}: one current tab", len(current) == 1 and current[0]["href"] == href, [l["href"] for l in current])
                    bad = [l["href"] for l in links if not (l["svg"] and l["visible"] and l["hidden"] == "true")]
                    check(f"{href}: every tab shows a decorative icon", not bad, bad)
                    cur = current[0] if current else links[0]
                    gold = gold or cur["linkColor"]
                    check(f"{href}: the current icon has the accent colour", cur["svgColor"] == cur["linkColor"] == gold and cur["stroke"] == gold,
                          [cur["svgColor"], cur["linkColor"], cur["stroke"]])
                    others = {l["svgColor"] for l in links if not l["current"]}
                    check(f"{href}: the other icons are muted", gold not in others, others)
                    off = [(l["href"], round(l["iconMid"] - l["textMid"], 2)) for l in links if l["textMid"] is not None and abs(l["iconMid"] - l["textMid"]) > 1]
                    check(f"{href}: icons sit on the text's centre line", not off, off)
                    check(f"{href}: labels shown on a wide screen", all(l["labelShown"] for l in links))
                    check(f"{href}: no horizontal page scroll", m["pageScroll"] <= 0, m["pageScroll"])
                # Keyboard: the focused tab shows a ring.
                page.goto(web + "/admin/users", wait_until="domcontentloaded")
                page.locator(f"{BAR} a[aria-current=page]").wait_for()
                page.locator(f"{BAR} a[href='/admin/dashboard']").focus()
                page.keyboard.press("Tab")
                ring = page.evaluate("""() => { const a = document.activeElement; const s = getComputedStyle(a);
                    return [a.getAttribute('href'), s.outlineStyle, s.outlineWidth, s.boxShadow]; }""")
                check("keyboard: the next tab gets the focus, with a visible ring", ring[0] == "/admin/users" and ((ring[1] != "none" and ring[2] != "0px") or ring[3] != "none"), ring)
                ctx.close()

                # Phones: icons only for the other tabs; ScrollTabs still works.
                ctx, page = page_at(390, 844)
                m = open_tab(page, "/admin/dashboard")
                cur = [l for l in m["links"] if l["current"]][0]
                others = [l for l in m["links"] if not l["current"]]
                check("390 px: the current tab shows its label", cur["labelShown"])
                check("390 px: the other tabs show the icon only, label as tooltip", all(not l["labelShown"] and l["title"] == l["text"] for l in others),
                      [(l["href"], l["labelShown"], l["title"]) for l in others if l["labelShown"] or l["title"] != l["text"]])
                check("390 px: tabs stay at least 40 px wide (touch)", all(l["right"] - l["left"] >= 40 for l in m["links"]),
                      [(l["href"], round(l["right"] - l["left"])) for l in m["links"] if l["right"] - l["left"] < 40])
                check("390 px: no horizontal page scroll", m["pageScroll"] <= 0, m["pageScroll"])
                if m["scrollWidth"] > m["clientWidth"]:
                    nxt = page.locator(f"{BAR} button").last
                    before_left = m["scrollLeft"]
                    nxt.click()
                    page.wait_for_timeout(700)
                    after = page.evaluate(MEASURE, BAR)["scrollLeft"]
                    check("390 px: the arrow scrolls the strip", after > before_left, [before_left, after])
                else:
                    check("390 px: all tabs fit, no arrows needed", True)
                m = open_tab(page, "/admin/logs")
                cur = [l for l in m["links"] if l["current"]][0]
                check("390 px: ScrollTabs brings the current (last) tab into view", cur["left"] >= m["view"][0] - 1 and cur["right"] <= m["view"][1] + 1,
                      [cur["left"], cur["right"], m["view"]])
                if shots:
                    page.locator(BAR).screenshot(path=str(shots / "admin-bar-390-logs.png"))
                ctx.close()

                # The TV bar, the statistics tabs and the channel studio.
                ctx, page = page_at(1280)
                page.goto(web + "/admin/tv/guide", wait_until="domcontentloaded")
                tv = page.locator("nav[aria-label] a[href^='/admin/tv'][data-icon]")
                tv.first.wait_for(timeout=30_000)
                icons = tv.evaluate_all("els => els.map(e => [e.dataset.icon, !!e.querySelector('svg[aria-hidden=true]'), e.getAttribute('aria-current')])")
                check("TV bar: five tabs with icons, the guide current", len(icons) == 5 and all(i[1] for i in icons) and len({i[0] for i in icons}) == 5
                      and [i for i in icons if i[2] == "page"][0][0] == "calendar_range", icons)
                if shots:
                    page.locator("nav[aria-label] >> nth=-1").screenshot(path=str(shots / "tv-bar-1280.png"))
                page.goto(web + "/admin/stats", wait_until="domcontentloaded")
                stats = page.locator("button[data-icon]")
                stats.first.wait_for(timeout=30_000)
                icons = stats.evaluate_all("els => els.map(e => [e.dataset.icon, !!e.querySelector('svg[aria-hidden=true]')])")
                check("statistics: every section tab has an icon, none twice", len(icons) >= 11 and all(i[1] for i in icons) and len({i[0] for i in icons}) == len(icons), icons)
                if shots:
                    page.locator("button[data-icon]").first.locator("xpath=ancestor::nav[1]").screenshot(path=str(shots / "stats-tabs-1280.png"))
                page.goto(web + f"/admin/tv/channels/{channel['id']}", wait_until="domcontentloaded")
                side = page.locator("aside nav button")
                side.first.wait_for(timeout=30_000)
                icons = side.evaluate_all("els => els.map(e => !!e.querySelector('svg[aria-hidden=true]'))")
                check("channel studio: every section has an icon", len(icons) >= 4 and all(icons), icons)
                ctx.close()
                ctx, page = page_at(390, 844)
                page.goto(web + f"/admin/tv/channels/{channel['id']}", wait_until="domcontentloaded")
                tabs = page.locator("button[data-icon]")
                tabs.first.wait_for(timeout=30_000)
                check("channel studio, 390 px: section tabs with icons", tabs.count() >= 4)
                check("channel studio, 390 px: no horizontal page scroll", page.evaluate("document.documentElement.scrollWidth - document.documentElement.clientWidth") <= 0)
                ctx.close()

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
    if args.write_baseline:
        return
    print(json.dumps({"passed": report["total"] - len(report["failed"]), "total": report["total"], "failed": report["failed"], "heights": report["heights"]}))
    print("PHASE44_UI_OK" if not report["failed"] else "PHASE44_UI_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
