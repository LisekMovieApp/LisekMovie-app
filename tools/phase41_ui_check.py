"""Faza 41 in a real browser (Chromium, Playwright).

* pictures: the library grid and the home page ask for `?w=` copies
  (`srcset`), get WebP, and transfer a fraction of the originals; a copy
  is served again from the server's cache;
* the admin page "Sprzęt i Transkodowanie": hardware acceleration card,
  performance and picture cache panels (Polish and English, no raw keys),
  clearing the picture cache.

Usage: python tools/phase41_ui_check.py --server PATH --database-url URL \
       --web LisekMovie-Frontend [--node node] [--ffmpeg ffmpeg] [--shots DIR]
"""
import argparse, json, os, re, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import make_library, free_port  # noqa: E402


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
    database = "lisek_p41ui_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    report = {"failed": [], "total": 0}
    procs = []

    def check(name, ok, detail=None):
        report["total"] += 1
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:300]}"), flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p41ui-") as tmp:
            root = Path(tmp)
            media = make_library(root, 40, args.ffmpeg)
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
                    r = urllib.request.urlopen(req, timeout=120)
                except urllib.error.HTTPError as e:
                    r = e
                return r.status, r.read(), r.headers

            def ok_json(path, method="GET", data=None, token=None):
                status, body, _ = request(path, method, data, token)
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
            lib = ok_json("/api/admin/libraries", "POST", {"name": "Filmy", "library_type": "movies", "root_paths": [str(media)], "save_metadata_in_media_folder": False}, token)
            job = ok_json(f"/api/admin/libraries/{lib['id']}/scan", "POST", {}, token)
            while job["status"] not in ("completed", "failed"):
                time.sleep(0.1)
                job = ok_json(f"/api/admin/scan-jobs/{job['id']}", token=token)
            hello = ok_json("/api/client/hello")
            check("hello: image_variants and http_compression announced", "image_variants" in hello["features"] and "http_compression" in hello["features"] and hello["image_variants"] == [342, 500, 780, 1280], hello.get("image_variants"))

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

                def page_for(w=1600, h=900, dpr=1, locale="pl-PL"):
                    ctx = browser.new_context(viewport={"width": w, "height": h}, device_scale_factor=dpr, locale=locale)
                    ctx.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    page = ctx.new_page()
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    return ctx, page

                # ---- pictures in the library grid ----
                ctx, page = page_for()
                images = []
                page.on("response", lambda r: images.append((r.url, r.headers.get("content-type", ""), r)) if "/api/media/" in r.url and ("poster" in r.url or "backdrop" in r.url) else None)
                page.goto(f"{web}/library/{lib['id']}", wait_until="networkidle", timeout=180_000)
                page.wait_for_timeout(1500)
                posters = page.locator("img[srcset*='poster?w=']")
                check("library: posters have a srcset of copies", posters.count() >= 10, posters.count())
                first = posters.first
                srcset = first.get_attribute("srcset") or ""
                check("library: copies 342 and 500 listed, no original", "w=342 342w" in srcset and "w=500 500w" in srcset and "w=1280" not in srcset, srcset)
                sized = [u for u, _, _ in images if "poster" in u]
                check("library: the browser fetched copies only", sized and all("w=" in u for u in sized), sized[:3])
                types = {t for u, t, _ in images if "poster" in u}
                check("library: copies in WebP", types == {"image/webp"}, types)
                sizes = []
                for u, _, r in images:
                    if "poster" in u:
                        try:
                            sizes.append(len(r.body()))
                        except Exception:
                            pass
                avg = sum(sizes) / max(1, len(sizes))
                check("library: a poster copy is under 40 KB (original ~215 KB)", sizes and avg < 40_000, round(avg))
                if shots:
                    page.screenshot(path=str(shots / "library-copies.png"))
                ctx.close()
                # The server's cache answers the second time.
                url = urllib.parse.urlsplit(sized[0])
                path = url.path + "?" + url.query
                t0 = time.perf_counter()
                status, body, h = request(path, token=token, headers={"Accept": "image/webp"})
                dt = time.perf_counter() - t0
                check("copy: served again from the server's cache", status == 200 and h.get("Content-Type") == "image/webp" and dt < 1.0, [status, round(dt, 3)])
                status, _, _ = request(path, token=token, headers={"Accept": "image/webp", "If-None-Match": h.get("ETag")})
                check("copy: revalidation answers 304", status == 304, status)
                status, body, h = request(f"/api/libraries/{lib['id']}/items?page_size=200", token=token, headers={"Accept-Encoding": "gzip"})
                check("library list: gzip for a client that asks", status == 200 and h.get("Content-Encoding") == "gzip", h.get("Content-Encoding"))

                # ---- the admin page ----
                for locale, lang in (("pl-PL", "pl"), ("en-GB", "en")):
                    subprocess.run([args.psql, urllib.parse.urlunsplit(admin_url._replace(path="/" + database)), "-XqAt", "-c", f"UPDATE users SET ui_language = '{lang}'"], check=True)
                    ctx, page = page_for(1280, 900, 1, locale)
                    page.goto(f"{web}/admin/playback", wait_until="networkidle", timeout=60_000)
                    page.get_by_test_id("hw-auto").wait_for(timeout=20_000)
                    page.get_by_test_id("image-cache-size").wait_for(timeout=20_000)
                    page.get_by_test_id("performance").locator("dl").wait_for(timeout=20_000)
                    text = page.evaluate("document.body.innerText")
                    raw = sorted(set(re.findall(r"\b(?:hw_auto|image_cache|performance)\.[a-z_.]+", text)))
                    check(f"admin {lang}: cards render without raw keys", not raw, raw)
                    check(f"admin {lang}: current mode shown", page.get_by_test_id("hw-auto-current").inner_text().strip() != "", None)
                    if shots:
                        page.screenshot(path=str(shots / f"admin-playback-{lang}.png"), full_page=True)
                    if lang == "pl":
                        before = ok_json("/api/admin/images/cache", token=token)
                        page.get_by_test_id("image-cache-clear").click()
                        page.wait_for_timeout(1500)
                        after = ok_json("/api/admin/images/cache", token=token)
                        check("admin: clearing the picture cache empties it", before["files"] > 0 and after["files"] == 0, [before["files"], after["files"]])
                    ctx.close()
                m = ok_json("/api/admin/metrics", token=token)
                check("metrics: requests counted, pool limits shown", m["requests"] > 10 and m["database"]["max_connections"] >= 10, m["database"])
                status, body, h = request("/api/admin/metrics?format=prometheus", token=token)
                check("metrics: Prometheus text", status == 200 and b"lisek_http_requests_total" in body, h.get("Content-Type"))
                check("metrics: administrators only", request("/api/admin/metrics")[0] == 401, None)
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
    print(json.dumps({"passed": report["total"] - len(report["failed"]), "total": report["total"], "failed": report["failed"]}))
    print("PHASE41_UI_OK" if not report["failed"] else "PHASE41_UI_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
