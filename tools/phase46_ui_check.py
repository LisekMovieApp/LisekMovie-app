"""Faza 46 in a real browser (Chromium, Playwright): the "⋮" menu, the
removal window, "Zreuploadowano" and the missing files panel.

* The "⋮" of a film (detail page) and of an episode row open a menu: arrows
  move, Escape closes it and gives focus back to the button; an ordinary
  account sees no Usuń / Re-upload.
* Usuń… (only from Lisek): the window, the plan, one click; the page goes to
  the library with a toast. Re-upload… of an episode: the re-upload mode is
  preselected; the group shows in "Oczekujące re-uploady".
* Ostrzeżenia: the badge on the tab, "Brakujące pliki" with the full path,
  the detail page of a missing film (a note, no play button), the main
  panel's tile.
* 390x844, 1280x720 and 2560x1080: the window's buttons are on screen, no
  horizontal scroll, no raw keys (pl, en).

Usage: python tools/phase46_ui_check.py --server PATH --database-url URL --web LisekMovie-Frontend \
       --ffmpeg ffmpeg [--node node] [--shots DIR]
"""
import argparse, json, os, re, shutil, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port, wait_js  # noqa: E402

RAW_KEY = re.compile(r"\b(?:files|admin|details|series)\.[a-z_]+\.[a-z_.]+")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--ffmpeg", required=True)
    ap.add_argument("--shots")
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    database = "lisek_p46ui_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(admin_url._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    report = {"failed": [], "total": 0}
    procs = []

    def check(name, ok, detail=None):
        report["total"] += 1
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:300]}"), flush=True)

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p46ui-") as tmp:
            root = Path(tmp)
            sample = root / "sample.mp4"
            subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=6",
                            "-f", "lavfi", "-i", "sine=frequency=440:duration=6", "-c:v", "libx264", "-preset", "ultrafast",
                            "-pix_fmt", "yuv420p", "-c:a", "aac", str(sample)], check=True)
            films = root / "filmy"
            shows = root / "seriale" / "Lisek Show" / "Season 01"
            targets = [films / f"{t}/{t}.mp4" for t in ("Lisi film (2020)", "Druga noc (2021)", "Zgubiony (2019)", "Okno (2018)")]
            targets += [shows / f"Lisek Show S01E0{n}.mp4" for n in (1, 2, 3)]
            old = time.time() - 600
            for t in targets:
                t.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(sample, t)
                os.utime(t, (old, old))
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off",
                        "LISEK_HW_AUTODETECT": "0", "LISEK_FFMPEG": args.ffmpeg})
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
            login = lambda u, p, dev: ok_json("/api/auth/login", "POST", {"username": u, "password": p, "client": "web", "device": dev, "device_id": dev})["token"]
            admin = login("lemon", password, "p46ui-admin")
            ok_json("/api/admin/users", "POST", {"username": "widz", "password": "Haslo-" + password}, admin)
            psql("UPDATE users SET must_change_password = false")
            viewer = login("widz", "Haslo-" + password, "p46ui-viewer")
            libs = {}
            for name, kind, path in (("Filmy", "movies", films), ("Seriale", "tv_shows", root / "seriale")):
                lib = ok_json("/api/admin/libraries", "POST", {"name": name, "library_type": kind, "root_paths": [str(path)], "save_metadata_in_media_folder": False}, admin)
                libs[kind] = lib["id"]
                job = ok_json(f"/api/admin/libraries/{lib['id']}/scan", "POST", {}, admin)
                while job["status"] not in ("completed", "failed"):
                    time.sleep(0.2)
                    job = ok_json(f"/api/admin/scan-jobs/{job['id']}", token=admin)
            item = lambda like: psql(f"SELECT id FROM media_items WHERE file_path LIKE '%{like}' LIMIT 1")
            film, second, lost, window_film = item("Lisi film (2020).mp4"), item("Druga noc (2021).mp4"), item("Zgubiony (2019).mp4"), item("Okno (2018).mp4")
            episode2 = item("S01E02.mp4")
            series_page = psql(f"SELECT x.representative_item_id FROM episodes e JOIN series x ON x.id = e.series_id WHERE e.media_item_id = '{episode2}'")
            check("setup: films and episodes scanned", all((film, second, lost, window_film, episode2, series_page)))
            # A film whose file went away long ago (two checks done).
            Path(str(films / "Zgubiony (2019)" / "Zgubiony (2019).mp4")).unlink()
            psql(f"UPDATE media_items SET file_state = 'missing', missing_since = now() - interval '2 hours', missing_checked_at = now(), missing_reason = 'not_found' WHERE id = '{lost}'")
            # A recent re-upload with a before/after.
            psql(f"""UPDATE media_items SET reuploaded_at = now(), reupload_change = '{{"before": {{"height": 720, "size": 1000000}}, "after": {{"height": 1080, "size": 3000000}}}}' WHERE id = '{second}'""")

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

                def page_for(token, w=1280, h=720, locale="pl-PL"):
                    ctx = browser.new_context(viewport={"width": w, "height": h}, locale=locale)
                    ctx.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    page = ctx.new_page()
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    return ctx, page

                def no_raw_keys(page, label):
                    text = page.evaluate("document.body.innerText")
                    raw = sorted(set(RAW_KEY.findall(text)))
                    check(f"{label}: no raw keys", not raw, raw)

                def no_overflow(page, label):
                    overflow = page.evaluate("document.documentElement.scrollWidth - document.documentElement.clientWidth")
                    check(f"{label}: no horizontal scroll", overflow <= 1, overflow)

                # ---- the menu on a film ----
                actx, apage = page_for(admin)
                apage.goto(f"{web}/media/{film}", wait_until="domcontentloaded")
                button = apage.get_by_test_id("more-menu").first
                button.wait_for(timeout=30_000)
                check("film: the ⋮ button keeps its name", button.get_attribute("aria-label") == "Więcej" and button.get_attribute("aria-haspopup") == "menu", [button.get_attribute("aria-label"), button.get_attribute("aria-haspopup")])
                button.focus()
                apage.keyboard.press("ArrowDown")
                panel = apage.get_by_test_id("more-menu-panel")
                panel.wait_for(timeout=5_000)
                entries = panel.locator("[role=menuitem]").evaluate_all("els => els.map(e => e.dataset.entry)")
                check("film: the menu ends with Re-upload and Usuń", entries[-2:] == ["reupload", "remove"], entries)
                check("film: the first entry has focus", apage.evaluate("document.activeElement?.getAttribute('role')") == "menuitem")
                apage.keyboard.press("End")
                check("film: End goes to Usuń", apage.evaluate("document.activeElement?.dataset.entry") == "remove")
                if shots:
                    apage.wait_for_timeout(400)
                    apage.screenshot(path=str(shots / "menu-film-1280.png"))
                apage.keyboard.press("Escape")
                panel.wait_for(state="detached", timeout=5_000)
                check("film: Escape closes, focus back on ⋮", apage.evaluate("document.activeElement?.dataset.testid") == "more-menu")

                # An ordinary account: no removal entries.
                vctx, vpage = page_for(viewer)
                vpage.goto(f"{web}/media/{film}", wait_until="domcontentloaded")
                vpage.get_by_test_id("more-menu").first.wait_for(timeout=30_000)
                vpage.get_by_test_id("more-menu").first.click()
                vpage.get_by_test_id("more-menu-panel").wait_for(timeout=5_000)
                ventries = vpage.locator("[data-testid=more-menu-panel] [role=menuitem]").evaluate_all("els => els.map(e => e.dataset.entry)")
                check("viewer: no Usuń or Re-upload", "remove" not in ventries and "reupload" not in ventries, ventries)

                # ---- the window at three sizes ----
                for w, h in ((390, 844), (1280, 720), (2560, 1080)):
                    ctx, page = page_for(admin, w, h)
                    page.goto(f"{web}/media/{window_film}", wait_until="domcontentloaded")
                    page.get_by_test_id("more-menu").first.wait_for(timeout=30_000)
                    page.get_by_test_id("more-menu").first.click()
                    page.locator("[data-entry=remove]").click()
                    page.get_by_test_id("plan-summary").wait_for(timeout=15_000)
                    page.get_by_test_id("mode-disk").check()
                    page.get_by_test_id("typed-confirm").wait_for(timeout=10_000)
                    box = page.get_by_test_id("remove-confirm").bounding_box()
                    check(f"window {w}x{h}: the confirm button is on screen", box is not None and box["y"] + box["height"] <= h + 1 and box["x"] >= 0 and box["x"] + box["width"] <= w + 1, box)
                    no_overflow(page, f"window {w}x{h}")
                    no_raw_keys(page, f"window {w}x{h}")
                    if shots:
                        page.screenshot(path=str(shots / f"remove-window-{w}.png"))
                    if w == 390:
                        sheet_ctx, sheet = page_for(admin, w, h)
                        sheet.goto(f"{web}/media/{window_film}", wait_until="domcontentloaded")
                        sheet.get_by_test_id("more-menu").first.wait_for(timeout=30_000)
                        sheet.get_by_test_id("more-menu").first.click()
                        sheet.get_by_test_id("more-menu-panel").wait_for(timeout=5_000)
                        sheet.wait_for_timeout(500)
                        sb = sheet.get_by_test_id("more-menu-panel").bounding_box()
                        # The page reserves a scrollbar gutter (html: scrollbar-gutter: stable):
                        # fixed layers span the body's width, not the window's.
                        inner = sheet.evaluate("[document.body.clientWidth, window.innerHeight]")
                        check("390: the menu is a sheet at the bottom", sb is not None and abs(sb["y"] + sb["height"] - inner[1]) <= 2 and sb["width"] >= inner[0] - 2, [sb, inner])
                        if shots:
                            sheet.screenshot(path=str(shots / "menu-sheet-390.png"))
                        sheet_ctx.close()
                    ctx.close()

                # ---- remove a film (only from Lisek) ----
                apage.goto(f"{web}/media/{film}", wait_until="domcontentloaded")
                apage.get_by_test_id("more-menu").first.wait_for(timeout=30_000)
                apage.get_by_test_id("more-menu").first.click()
                apage.locator("[data-entry=remove]").click()
                apage.get_by_test_id("plan-summary").wait_for(timeout=15_000)
                check("remove: 'Tylko z Liska' is the default", apage.get_by_test_id("mode-library").is_checked())
                confirm = apage.get_by_test_id("remove-confirm")
                wait_js(apage, "() => !document.querySelector('[data-testid=remove-confirm]')?.disabled", timeout=10_000)
                confirm.click()
                apage.wait_for_url(re.compile(r"/library/"), timeout=15_000)
                check("remove: back to the library", f"/library/{libs['movies']}" in apage.url, apage.url)
                check("remove: the item is gone", psql(f"SELECT count(*) FROM media_items WHERE id = '{film}'") == "0")
                check("remove: the file stays on disk", (films / "Lisi film (2020)" / "Lisi film (2020).mp4").exists())

                # ---- re-upload of an episode from its row ----
                apage.goto(f"{web}/media/{series_page}/season/1", wait_until="domcontentloaded")
                row_link = apage.locator(f"a[href='/watch/{episode2}']").first
                row_link.wait_for(timeout=30_000)
                row = apage.locator("li, article").filter(has=apage.locator(f"a[href='/watch/{episode2}']")).filter(has=apage.get_by_test_id("more-menu")).last
                next(b for b in row.get_by_test_id("more-menu").all() if b.is_visible()).click()
                apage.locator("[data-testid=more-menu-panel] [data-entry=reupload]").click()
                apage.get_by_test_id("reupload-keep").wait_for(timeout=15_000)
                check("re-upload: the mode is preselected, keep the file", apage.get_by_test_id("mode-reupload").is_checked() and apage.get_by_test_id("reupload-keep").is_checked())
                wait_js(apage, "() => !document.querySelector('[data-testid=remove-confirm]')?.disabled", timeout=10_000)
                if shots:
                    apage.screenshot(path=str(shots / "reupload-episode.png"))
                apage.get_by_test_id("remove-confirm").click()
                for _ in range(50):
                    if psql(f"SELECT count(*) FROM reupload_expectations WHERE status = 'waiting'") == "1":
                        break
                    time.sleep(0.2)
                check("re-upload: one waiting row", psql("SELECT count(*) FROM reupload_expectations WHERE status = 'waiting'") == "1")

                # ---- Ostrzeżenia ----
                apage.goto(f"{web}/admin/media/fallback", wait_until="domcontentloaded")
                apage.get_by_test_id("missing-list").wait_for(timeout=30_000)
                text = apage.get_by_test_id("missing-list").inner_text()
                check("missing files: the full path", str(films / "Zgubiony (2019)" / "Zgubiony (2019).mp4") in text, text[:300])
                badge = apage.get_by_test_id("files-badge")
                check("the Ostrzeżenia tab has a badge", badge.count() >= 1 and badge.first.inner_text().strip() == "1", badge.count())
                apage.get_by_text("Lisek Show").first.wait_for(timeout=15_000)
                check("waiting re-uploads are listed", "Oczekujące re-uploady" in apage.evaluate("document.body.innerText"))
                no_raw_keys(apage, "Ostrzeżenia")
                if shots:
                    apage.screenshot(path=str(shots / "missing-files.png"), full_page=True)

                # ---- a missing film's page, a re-uploaded film's page ----
                apage.goto(f"{web}/media/{lost}", wait_until="domcontentloaded")
                apage.get_by_test_id("file-missing").wait_for(timeout=30_000)
                check("missing film: a note and no play button", apage.get_by_test_id("play-unavailable").count() == 1)
                apage.goto(f"{web}/media/{second}", wait_until="domcontentloaded")
                apage.get_by_test_id("file-reuploaded").wait_for(timeout=30_000)
                change = apage.get_by_test_id("reupload-change").first.inner_text()
                check("re-uploaded film: Zreuploadowano, before and after", "720p" in change and "1080p" in change, change)
                if shots:
                    apage.screenshot(path=str(shots / "reuploaded.png"))

                # ---- the main panel's tile ----
                apage.goto(f"{web}/admin/dashboard", wait_until="domcontentloaded")
                apage.get_by_test_id("files-tile").wait_for(timeout=30_000)
                check("main panel: the files tile", "1" in apage.get_by_test_id("files-tile").inner_text())

                # ---- English ----
                psql("UPDATE users SET ui_language = 'en' WHERE username = 'lemon'")
                ectx, epage = page_for(admin, 1280, 720, "en-GB")
                epage.goto(f"{web}/admin/media/fallback", wait_until="domcontentloaded")
                epage.get_by_test_id("missing-list").wait_for(timeout=30_000)
                no_raw_keys(epage, "Warnings (en)")
                check("en: Missing files", "Missing files" in epage.evaluate("document.body.innerText"))
                ectx.close()
                vctx.close()
                actx.close()
                browser.close()
                check("no page errors", not errors, errors[:5])
            log = (root / "server.log").read_text()
            check("no panics in the server log", "panicked" not in log)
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
    print("PHASE46_UI_OK" if not report["failed"] else "PHASE46_UI_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
