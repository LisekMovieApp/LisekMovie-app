"""Faza 47: a browser tab left open across a server update, and how the web
server answers for its static files.

Two builds of the web app (A, then B with other file hashes) are served on
the same port one after the other, like an update: the administrator's tab
opened on A then follows a link of the admin tabs. Before Faza 47 the page
fell over ("Failed to fetch dynamically imported module", the error page);
now it opens the target address once with a full load (or, with the
previous build kept, simply goes on).

Static files (`--headers`): an existing chunk is 200, text/javascript,
immutable; a missing one is 404 with `Cache-Control: no-store` and no HTML;
pages and `_app/version.json` are `no-cache`; `.mjs` is text/javascript; a
missing image is a short 404, never the app's HTML; a chunk of the previous
build is still served after the update (`--expect-previous`).

Usage: python tools/phase47_stale_check.py --server PATH --database-url URL \
       --web-a DIR --web-b DIR [--node node] [--expect-fixed] [--expect-previous] [--shots DIR]
DIR holds server.js, build/ and node_modules/ (a built LisekMovie-Frontend).
"""
import argparse, json, os, re, shutil, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web-a", required=True)
    ap.add_argument("--web-b", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--expect-fixed", action="store_true", help="assert the Faza 47 behaviour (without it the script only reports)")
    ap.add_argument("--expect-previous", action="store_true", help="B is deployed next to A (app.prev): A's chunks are still served")
    ap.add_argument("--shots")
    ap.add_argument("--during-restart", action="store_true", help="the click comes while the web app is down (the update restarts it), B starts 3 s later")
    ap.add_argument("--no-sw", action="store_true", help="no service worker (a plain http:// address on the LAN is not a secure context)")
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    database = "lisek_p47_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    db_url = urllib.parse.urlunsplit(admin_url._replace(path="/" + database))
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    report = {"failed": [], "total": 0, "observed": {}}
    procs = []

    def check(name, ok, detail=None):
        report["total"] += 1
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:300]}"), flush=True)

    def observe(name, value):
        report["observed"][name] = value
        print(f"info {name}: {value}", flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p47-") as tmp:
            root = Path(tmp)
            # The update's layout: app/web is the running version, app.prev/web
            # the one before (update-linux.sh keeps it until the next update).
            app_a = root / "a" / "web"
            shutil.copytree(args.web_a, app_a, symlinks=True)
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off", "LISEK_HW_AUTODETECT": "0"})
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))

            def request(url, method="GET", data=None, token=None, headers=None):
                h = dict(headers or {})
                if token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(url, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
                try:
                    r = urllib.request.urlopen(req, timeout=60)
                except urllib.error.HTTPError as e:
                    r = e
                return r.status, {k.lower(): v for k, v in r.headers.items()}, r.read()

            def ok_json(path, method="GET", data=None, token=None):
                status, _, body = request(base + path, method, data, token)
                assert status in (200, 201, 202, 204), (path, status, body[:300])
                return json.loads(body) if body else None

            for _ in range(200):
                try:
                    if request(base + "/api/health")[0] == 200:
                        break
                except OSError:
                    time.sleep(.1)
            password = uuid.uuid4().hex
            ok_json("/api/setup/finish", "POST", {"database": {"host": admin_url.hostname, "port": admin_url.port or 5432, "database": database,
                    "username": urllib.parse.unquote(admin_url.username or ""), "password": urllib.parse.unquote(admin_url.password or "")},
                    "admin_username": "lemon", "admin_password": password, "ui_language": "pl"})
            admin = ok_json("/api/auth/login", "POST", {"username": "lemon", "password": password, "client": "web", "device": "p47", "device_id": "p47"})["token"]

            web_port = free_port()
            web = f"http://127.0.0.1:{web_port}"

            def start_web(directory):
                wenv = os.environ.copy()
                wenv.update({"LISEK_API_URL": base, "PORT": str(web_port), "HOST": "127.0.0.1"})
                proc = subprocess.Popen([args.node, "server.js"], cwd=directory, env=wenv, stdout=open(root / f"web-{directory.parent.name}.log", "a"), stderr=subprocess.STDOUT)
                for _ in range(300):
                    try:
                        urllib.request.urlopen(web + "/healthz", timeout=5)
                        return proc
                    except OSError:
                        time.sleep(.1)
                raise RuntimeError("web app did not start")

            def stop(proc):
                proc.terminate()
                try:
                    proc.wait(10)
                except subprocess.TimeoutExpired:
                    proc.kill()

            web_a = start_web(app_a)
            chunks_a = sorted(p.name for p in (app_a / "build/client/_app/immutable/nodes").glob("*.js"))

            from playwright.sync_api import sync_playwright
            with sync_playwright() as pw:
                browser = pw.chromium.launch()
                ctx = browser.new_context(viewport={"width": 1280, "height": 800}, locale="pl-PL", service_workers="block" if args.no_sw else "allow")
                ctx.add_cookies([{"name": "lisek_session", "value": admin, "url": web}])
                page = ctx.new_page()
                console = []
                loads = []
                page.on("console", lambda m: console.append(m.text))
                page.on("pageerror", lambda e: console.append("pageerror: " + str(e) + " " + str(getattr(e, "stack", ""))[:600]))
                page.on("load", lambda: loads.append(page.url))
                chunk_answers = []
                page.on("response", lambda r: chunk_answers.append((r.url.rsplit("/", 2)[-2] + "/" + r.url.rsplit("/", 1)[-1], r.status, r.from_service_worker)) if "/_app/immutable/" in r.url else None)
                page.goto(f"{web}/admin/dashboard", wait_until="domcontentloaded")
                try:
                    page.locator("nav a[href='/admin/notifications']").first.wait_for(timeout=30_000)
                except Exception:
                    print("DEBUG", page.url, console[-5:], page.evaluate("document.body.innerText")[:300])
                    raise
                page.wait_for_timeout(1500)
                loads_before = len(loads)

                # ---- the update: A stops, B starts on the same address ----
                stop(web_a)
                if args.during_restart:
                    page.evaluate("caches?.keys().then((k) => Promise.all(k.map((c) => caches.delete(c))))")
                    ctx.new_cdp_session(page).send("Network.clearBrowserCache")
                    chunk_answers.clear()
                    page.locator("nav a[href='/admin/notifications']").first.click()
                    page.wait_for_timeout(3000)
                procs_b_dir = root / "app" / "web"
                procs_b_dir.parent.mkdir()
                shutil.copytree(args.web_b, procs_b_dir, symlinks=True)
                if args.expect_previous:
                    # update-linux.sh: the running version moves to app.prev.
                    (root / "a").rename(root / "app.prev")
                web_b = start_web(procs_b_dir)
                procs.append(web_b)

                # The browser finds the new service worker (it checks on
                # navigations and periodically; here at once).
                sw = page.evaluate("""async () => {
                    const r = await navigator.serviceWorker?.getRegistration();
                    if (!r) return 'none';
                    await r.update().catch(() => {});
                    for (let i = 0; i < 100; i++) {
                        if (!r.installing && !r.waiting && r.active?.state === 'activated') break;
                        await new Promise((ok) => setTimeout(ok, 100));
                    }
                    return r.active ? r.active.state : 'no active';
                }""")
                observe("service worker after the update", sw)
                # The browser's HTTP cache may still hold A's files (the old
                # service worker fetched them all at install); a cache that
                # was evicted, or a tab older than it, does not: start from
                # that case.
                cdp = ctx.new_cdp_session(page)
                cdp.send("Network.clearBrowserCache")
                page.wait_for_timeout(1000)
                if not args.during_restart:
                    # Back to the tab: it asks for the version at once.
                    page.evaluate("document.dispatchEvent(new Event('visibilitychange'))")
                    banner = page.get_by_test_id("update-banner")
                    try:
                        banner.wait_for(timeout=5_000)
                        mode = banner.get_attribute("data-mode")
                    except Exception:
                        mode = None
                    observe("banner after the update", mode)
                    if shots:
                        page.screenshot(path=str(shots / "banner-new-version.png"))
                    if args.expect_fixed:
                        check("the banner offers the new version", mode == "update", mode)
                        check("the banner's button is reachable by keyboard", page.get_by_test_id("update-refresh").count() == 1)
                    chunk_answers.clear()
                    page.locator("nav a[href='/admin/notifications']").first.click()
                page.wait_for_timeout(8000)
                text = page.evaluate("document.body.innerText")
                broken = "Failed to fetch dynamically imported module" in text or bool(re.search(r"^\s*500\s*$", text, re.M))
                arrived = urllib.parse.urlsplit(page.url).path == "/admin/notifications" and page.locator("h1").filter(has_text=re.compile("Powiadomienia")).count() > 0
                full_loads = len(loads) - loads_before
                observe("after the update: the target page is on screen", arrived)
                observe("after the update: the error page is on screen", broken)
                observe("after the update: full page loads", full_loads)
                observe("chunks after the update", chunk_answers[:8])
                observe("console", [c[:160] for c in console if "module" in c.lower() or "pageerror" in c][:4])
                if shots:
                    page.screenshot(path=str(shots / ("after-update-fixed.png" if args.expect_fixed else "after-update.png")))
                if args.expect_fixed:
                    check("the tab reaches /admin/notifications after the update", arrived and not broken, text[:200])
                    check("at most one automatic full load", full_loads <= 1, full_loads)
                    feed = ok_json("/api/admin/dashboard/errors", token=admin)
                    stale = [g for g in feed["groups"] if g.get("code") == "stale_client"]
                    observe("stale entries", [(g["message"][:160], g["fields"].get("url")) for g in stale])
                    errors = [g for g in feed["groups"] if g["level"] == "error" and g["source"] == "client"]
                    if args.expect_previous or (not args.no_sw and not args.during_restart):
                        # The previous files are still there (the folder of the
                        # previous version, or the service worker's kept cache).
                        check("with the previous files kept nothing goes wrong", not errors, errors[:2])
                    else:
                        check("the stale tab is logged as information", stale and all(g["level"] == "info" for g in stale), feed["groups"][:3])
                        check("…and not as an error", not errors, errors[:2])
                        check("…not in the error counter", feed["summary"]["errors_24h"] == 0, feed["summary"])
                browser.close()

            # ---- static files of B ----
            def headers_of(path, accept="*/*"):
                status, h, body = request(web + path, headers={"Accept": accept, "Accept-Encoding": "br, gzip"})
                return status, h, body

            nodes_b = sorted(p.name for p in (procs_b_dir / "build/client/_app/immutable/nodes").glob("*.js"))
            status, h, body = headers_of(f"/_app/immutable/nodes/{nodes_b[0]}")
            observe("existing chunk", [status, h.get("content-type"), h.get("cache-control"), h.get("content-encoding")])
            status_m, h_m, body_m = headers_of("/_app/immutable/nodes/zzz.js", "text/html,*/*")
            observe("missing chunk", [status_m, h_m.get("content-type"), h_m.get("cache-control"), body_m[:40].decode("utf-8", "replace")])
            status_h, h_h, _ = headers_of("/login", "text/html")
            observe("page", [status_h, h_h.get("cache-control")])
            status_v, h_v, _ = headers_of("/_app/version.json")
            observe("version.json", [status_v, h_v.get("cache-control")])
            mjs = next(iter((procs_b_dir / "build/client/_app/immutable").rglob("*.mjs")), None)
            status_j, h_j, _ = headers_of("/_app/immutable/" + str(mjs.relative_to(procs_b_dir / "build/client/_app/immutable"))) if mjs else (0, {}, b"")
            observe(".mjs", [status_j, h_j.get("content-type")])
            status_i, h_i, body_i = headers_of("/no-such-picture.png", "image/avif,image/webp,*/*")
            observe("missing picture", [status_i, h_i.get("content-type"), len(body_i)])
            gone = next((c for c in chunks_a if c not in nodes_b), None)
            status_p, h_p, _ = headers_of(f"/_app/immutable/nodes/{gone}") if gone else (0, {}, b"")
            observe("a chunk of the previous build", [gone, status_p, h_p.get("cache-control")])
            if args.expect_fixed:
                check("existing chunk: 200, text/javascript, immutable", status == 200 and "javascript" in (h.get("content-type") or "") and "immutable" in (h.get("cache-control") or ""))
                check("missing chunk: 404, no-store, not HTML", status_m == 404 and "no-store" in (h_m.get("cache-control") or "") and b"<html" not in body_m.lower() and "html" not in (h_m.get("content-type") or ""))
                check("pages: no-cache, never immutable", status_h == 200 and "no-cache" in (h_h.get("cache-control") or "") and "immutable" not in (h_h.get("cache-control") or ""))
                check("version.json: no-cache", status_v == 200 and "no-cache" in (h_v.get("cache-control") or ""))
                check(".mjs: text/javascript", status_j == 200 and "javascript" in (h_j.get("content-type") or ""))
                check("missing picture: a short 404, not the app's page", status_i == 404 and len(body_i) < 200 and "html" not in (h_i.get("content-type") or ""))
                if args.expect_previous:
                    check("a chunk of the previous build is still served", status_p == 200 and "immutable" in (h_p.get("cache-control") or ""))
                else:
                    check("without a previous build: 404", status_p == 404)
            for p in (root / "server.log",):
                if "panicked" in p.read_text():
                    check("no panics", False)
    finally:
        for p in procs:
            try:
                p.terminate()
                p.wait(10)
            except Exception:
                p.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps({"passed": report["total"] - len(report["failed"]), "total": report["total"], "failed": report["failed"], "observed": report["observed"]}, ensure_ascii=False))
    if args.expect_fixed:
        print("PHASE47_STALE_OK" if not report["failed"] else "PHASE47_STALE_FAILED")
        sys.exit(1 if report["failed"] else 0)
    print("PHASE47_STALE_REPORTED")


if __name__ == "__main__":
    main()
