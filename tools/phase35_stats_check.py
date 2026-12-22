#!/usr/bin/env python3
"""Faza 35: the statistics dashboard end to end.

Starts lisek-server on a throw-away database and the built web app,
seeds a month of activity of every kind (video sessions with play
methods and transcoding reasons, music / audiobook / e-book sessions,
TV viewers minute by minute with ad blocks, server samples), then:

  * API: every `/api/admin/analytics/*` section answers an admin, refuses
    a normal account (403) and nobody (401); filters (user × library ×
    range) narrow the numbers; the CSV export is an attachment with a
    header row; `/api/stats/summary` keeps its fields, takes the new
    optional range / library / user parameters, and works with an API
    key (which cannot read the dashboard); the music heartbeat records
    listening; anonymising hides names;
  * browser (Chromium, 390 px, 1280 px, 2560×1080): every tab renders
    without console errors, filters land in the URL, a title and an
    account open their details, no horizontal scroll.

Usage: phase35_stats_check.py --server target/debug/lisek-server
       --database-url postgres://…/postgres --web LisekMovie-Frontend [--shots DIR]
"""
import argparse, json, os, random, subprocess, sys, tempfile, time, urllib.parse, urllib.request, uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from phase31_browser_probe import free_port  # noqa: E402
from perf_server import wait_js  # noqa: E402

TABS = ["overview", "content", "users", "when", "devices", "tv", "library", "server"]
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

    database = "lisek_p35_" + uuid.uuid4().hex[:12]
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
        with tempfile.TemporaryDirectory(prefix="lisek-p35-") as tmp:
            root = Path(tmp)
            for d in ("movies", "music", "books", "ebooks"):
                (root / d).mkdir()
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "TZ": "Europe/Warsaw"})
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))

            def request(path, method="GET", data=None, token=None, headers=None, url=None):
                h = dict(headers or {})
                if token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request((url or base) + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
                try:
                    r = urllib.request.urlopen(req, timeout=60)
                except urllib.error.HTTPError as e:
                    r = e
                return r.status, r.read(), r.headers

            def ok_json(path, method="GET", data=None, token=None, headers=None):
                status, body, _ = request(path, method, data, token, headers)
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
                    "admin_username": "admin", "admin_password": password, "ui_language": "pl"})
            login = lambda u, p: ok_json("/api/auth/login", "POST", {"username": u, "password": p, "client": "probe", "device": "probe", "device_id": "probe-" + u})["token"]
            token = login("admin", password)
            users = {}
            for name in ("Łucja", "bartek"):
                created = ok_json("/api/admin/users", "POST", {"username": name, "password": "Haslo-" + password}, token)
                users[name] = created["user"]["id"]
            psql("UPDATE users SET must_change_password = false")
            user_token = login("bartek", "Haslo-" + password)
            admin_id = psql("SELECT id FROM users WHERE username = 'admin'")
            libs = {}
            for name, kind, folder in (("Filmy", "movies", "movies"), ("Muzyka", "music", "music"), ("Audiobooki", "audiobooks", "books"), ("E-booki", "ebooks", "ebooks")):
                libs[kind] = ok_json("/api/admin/libraries", "POST", {"name": name, "library_type": kind, "root_paths": [str(root / folder)], "save_metadata_in_media_folder": False}, token)["id"]

            # --- seed ------------------------------------------------------------------
            movies = [psql(f"INSERT INTO media_items (library_id, item_type, title, file_path, metadata, file_size, duration_seconds, container) "
                           f"VALUES ('{libs['movies']}', 'movie', '{t}', '/m/{i}.mkv', '{{\"year\": {2000 + i}, \"provider_data\": {{\"genres\": [\"Dramat\", \"Komedia\"]}}}}', {4_000_000_000 + i}, 6000, 'matroska') RETURNING id")
                      for i, t in enumerate(["Koralina", "Turbo", "Gra o tron", "Nieobejrzany film"])]
            psql(f"INSERT INTO media_streams (media_item_id, stream_index, stream_type, codec, height) SELECT id, 0, 'video', 'hevc', 2160 FROM media_items")
            artist = psql(f"INSERT INTO music_artists (library_id, name, folded) VALUES ('{libs['music']}', 'Zespół Lisa', 'zespol lisa') RETURNING id")
            album = psql(f"INSERT INTO music_albums (library_id, artist_id, title, folded, year) VALUES ('{libs['music']}', '{artist}', 'Płyta', 'plyta', 2020) RETURNING id")
            tracks = [psql(f"INSERT INTO music_tracks (library_id, album_id, artist_id, title, folded, file_path, duration_seconds, genre, codec, file_size) "
                           f"VALUES ('{libs['music']}', '{album}', '{artist}', 'Utwór {i}', 'utwor {i}', '/a/{i}.flac', 200, 'Rock', 'flac', 30000000) RETURNING id") for i in range(3)]
            book = psql(f"INSERT INTO audiobooks (library_id, source_path, title, author, duration_seconds, genre) VALUES ('{libs['audiobooks']}', '/b/1', 'Lalka', 'Prus', 36000, 'Klasyka') RETURNING id")
            ebook = psql(f"INSERT INTO ebooks (library_id, book_key, title, author) VALUES ('{libs['ebooks']}', 'lem|solaris', 'Solaris', 'Lem') RETURNING id")
            channel = psql("INSERT INTO tv_channels (number, name) VALUES ('7', 'Lisek TV') RETURNING id")
            rnd = random.Random(35)
            now = datetime.now(timezone.utc)
            rows = []
            people = [admin_id, users["Łucja"], users["bartek"]]
            for n in range(240):
                started = now - timedelta(days=rnd.uniform(0, 29), hours=rnd.uniform(0, 3))
                watched = rnd.choice([10, 600, 1800, 3600, 5900])
                method = rnd.choice(["direct_play", "direct_play", "remux", "transcode"])
                reasons = "ARRAY['video_codec_not_supported']" if method == "transcode" else "NULL"
                rows.append(f"('{rnd.choice(people)}', '{rnd.choice(movies[:3])}', 'a', 'p35-{n}', '{started.isoformat()}', '{(started + timedelta(seconds=watched)).isoformat()}', "
                            f"'{(started + timedelta(seconds=watched)).isoformat()}', {watched}, {watched}, 6000, {str(watched >= 5900).lower()}, "
                            f"'{rnd.choice(['windows', 'android', 'smart_tv'])}', '{rnd.choice(['desktop', 'mobile', 'tv'])}', '{rnd.choice(['firefox', 'chrome'])}', '{method}', {reasons}, 'hevc', 2160, 18000)")
            psql("INSERT INTO playback_sessions (user_id, item_id, auth_token_hash, ticket_hash, started_at, last_heartbeat_at, ended_at, watched_seconds, "
                 "position_seconds, duration_seconds, completed, platform, device_type, browser, play_method, transcode_reasons, video_codec, source_height, source_bitrate_kbps) VALUES " + ",".join(rows))
            acts = []
            for n in range(150):
                started = now - timedelta(days=rnd.uniform(0, 29))
                kind, lib, subject, group = rnd.choice([("music", libs["music"], rnd.choice(tracks), album), ("audiobook", libs["audiobooks"], book, book), ("ebook", libs["ebooks"], ebook, ebook)])
                secs = rnd.choice([30, 180, 900, 2400])
                acts.append(f"('{rnd.choice(people)}', '{kind}', '{lib}', '{subject}', '{group}', 't', '{started.isoformat()}', '{(started + timedelta(seconds=secs)).isoformat()}', "
                            f"'{(started + timedelta(seconds=secs)).isoformat()}', false, {secs}, {secs}, {300 if kind == 'music' else 36000}, {str(rnd.random() < .3).lower()}, 'android', 'mobile', 'chrome')")
            psql("INSERT INTO activity_sessions (user_id, kind, library_id, subject_id, group_id, title, started_at, last_heartbeat_at, ended_at, playing, active_seconds, "
                 "position_seconds, duration_seconds, completed, platform, device_type, browser) VALUES " + ",".join(acts))
            # TV: three viewers for an hour, an ad block at minutes 20-23 after which one leaves.
            start = (now - timedelta(days=2)).replace(second=0, microsecond=0)
            for i, who in enumerate(people):
                sid = str(uuid.uuid4())
                psql(f"INSERT INTO activity_sessions (id, user_id, kind, subject_id, group_id, title, started_at, last_heartbeat_at, ended_at, playing, active_seconds, platform, device_type) "
                     f"VALUES ('{sid}', '{who}', 'tv', '{channel}', '{channel}', 'Lisek TV', '{start.isoformat()}', '{(start + timedelta(minutes=60)).isoformat()}', '{(start + timedelta(minutes=60)).isoformat()}', false, 3600, 'smart_tv', 'tv')")
                last = 60 if i < 2 else 24
                psql(f"INSERT INTO tv_watch_minutes (session_id, minute, user_id, kind, channel_id, programme, is_break) "
                     f"SELECT '{sid}', '{start.isoformat()}'::timestamptz + make_interval(mins => m), '{who}', 'tv', '{channel}', 'Wiadomości', m BETWEEN 20 AND 23 FROM generate_series(0, {last - 1}) m")
            psql("INSERT INTO stats_server_samples (at, cpu_percent, mem_used_bytes, mem_total_bytes, disk_used_bytes, disk_total_bytes, ffmpeg_processes, tx_bytes_per_second, rx_bytes_per_second) "
                 "SELECT now() - make_interval(mins => m * 30), 10 + (m % 7) * 8, 4e9, 16e9, 2e11, 1e12, m % 3, 2e6, 1e5 FROM generate_series(0, 200) m")
            # The aggregates now (a settings save refreshes them).
            ok_json("/api/admin/analytics/settings", "PUT", {"timezone": "Europe/Warsaw", "anonymize": False, "retention_days": None}, token)

            # --- API ---------------------------------------------------------------------
            sections = ["options", "overview", "content", "users", "devices", "tv", "library", "server", "live", "alerts", "sessions", "settings", "views"]
            statuses = {s: request(f"/api/admin/analytics/{s}", token=token)[0] for s in sections}
            check("api: every section answers an admin", all(v == 200 for v in statuses.values()), statuses)
            denied = {s: request(f"/api/admin/analytics/{s}", token=user_token)[0] for s in sections}
            check("api: a normal account gets 403", all(v == 403 for v in denied.values()), denied)
            anon = {s: request(f"/api/admin/analytics/{s}")[0] for s in sections}
            check("api: nobody gets 401", all(v == 401 for v in anon.values()), anon)
            ov = ok_json("/api/admin/analytics/overview?range=30d", token=token)
            check("overview: sessions of every kind", ov["kpis"]["sessions"] >= 390 and {k["key"] for k in ov["kinds"]} >= {"movie", "music", "audiobook", "ebook", "tv"}, {"sessions": ov["kpis"]["sessions"], "kinds": [k["key"] for k in ov["kinds"]]})
            check("overview: buckets cover the range", len(ov["range"]["buckets"]) in (30, 31), len(ov["range"]["buckets"]))
            one = ok_json(f"/api/admin/analytics/overview?range=30d&users={users['bartek']}&sources={libs['movies']}", token=token)
            expected = int(psql(f"SELECT count(*) FROM playback_sessions WHERE user_id = '{users['bartek']}' AND started_at >= (date_trunc('day', now() AT TIME ZONE 'Europe/Warsaw') - interval '29 days') AT TIME ZONE 'Europe/Warsaw'"))
            check("filters: user × library", one["kpis"]["sessions"] == expected and one["kpis"]["users"] <= 1, {"got": one["kpis"]["sessions"], "expected": expected})
            content = ok_json("/api/admin/analytics/content?range=30d", token=token)
            cats = {g["category"] for g in content["top"]}
            check("content: rankings of every kind", {"movies", "tracks", "albums", "artists", "audiobooks", "ebooks", "channels"} <= cats, sorted(cats))
            check("content: never watched", any(u["title"] == "Nieobejrzany film" for u in content["unwatched"]["oldest"]))
            tvs = ok_json("/api/admin/analytics/tv?range=30d", token=token)["summary"]
            check("tv: peak, programmes, break retention", tvs["peak_viewers"] == 3 and tvs["programmes"][0]["programme"] == "Wiadomości"
                  and tvs["breaks"] and tvs["breaks"][0]["viewers_before"] == 3 and tvs["breaks"][0]["viewers_after"] == 2, {k: tvs[k] for k in ("peak_viewers", "breaks")})
            dev = ok_json("/api/admin/analytics/devices?range=30d", token=token)
            check("devices: transcoding reasons", any(r["key"] == "video_codec_not_supported" for r in dev["reasons"]), dev["reasons"])
            lib = ok_json("/api/admin/analytics/library", token=token)
            music_row = next(l for l in lib["libraries"] if l["id"] == libs["music"])
            check("library: counts per type", (music_row["items"], music_row["groups"], music_row["people"]) == (3, 1, 1), music_row)
            item = ok_json(f"/api/admin/analytics/item?range=30d&category=movies&id={movies[0]}", token=token)
            check("drill-down: a title", item["title"] == "Koralina" and item["viewers"], len(item["viewers"]))
            card = ok_json(f"/api/admin/analytics/users/{users['Łucja']}?range=30d", token=token)
            check("drill-down: an account", card["username"] == "Łucja" and len(card["history"]) > 0 and len(card["heatmap"]) > 0)
            status, body, headers = request("/api/admin/analytics/export?range=30d&section=users&format=csv", token=token)
            text = body.decode("utf-8-sig")
            check("export: CSV attachment", status == 200 and headers.get("Content-Type", "").startswith("text/csv") and "attachment" in headers.get("Content-Disposition", "")
                  and text.startswith("group,") and "username" in text.splitlines()[0] and "Łucja" in text, text[:120])
            check("export: bad section refused", request("/api/admin/analytics/export?section=../etc&format=csv", token=token)[0] == 400)
            view = ok_json("/api/admin/analytics/views", "POST", {"name": "Dzieci — miesiąc", "query": f"range=30d&users={users['bartek']}"}, token)
            check("views: saved and filtered", view["query"] == f"range=30d&users={users['bartek']}" and request("/api/admin/analytics/views", "POST", {"name": "x", "query": "section=1"}, token)[0] == 400)

            # Bots' summary: the old fields, the new parameters, an API key.
            summary = ok_json("/api/stats/summary?period=weekly", token=token)
            fields = {"period", "from", "to", "label", "timezone", "generated_at", "generated_label", "totals", "users", "by_content", "top_movies", "top_series"}
            check("summary: unchanged fields", fields <= set(summary), sorted(set(summary)))
            frm = urllib.parse.quote((now - timedelta(days=30)).isoformat())
            ranged = ok_json(f"/api/stats/summary?from={frm}&library={libs['movies']}&user_id={users['bartek']}", token=token)
            check("summary: range, library, user", ranged["totals"]["active_users"] <= 1 and " - " in ranged["label"], ranged["label"])
            check("summary: invalid library refused", request("/api/stats/summary?library=nope", token=token)[0] == 400)
            key = ok_json("/api/admin/api-keys", "POST", {"name": "Bot", "scopes": ["stats"]}, token)["key"]
            check("summary: API key", request("/api/stats/summary", headers={"X-Lisek-Api-Key": key})[0] == 200)
            check("API key cannot read the dashboard", request("/api/admin/analytics/overview", headers={"X-Lisek-Api-Key": key})[0] in (401, 403))

            # Music heartbeat from a normal account.
            for pos, playing, ended in ((0, True, False), (30, True, False), (60, False, True)):
                status = request("/api/activity/heartbeat", "POST", {"kind": "music", "subject_id": tracks[0], "position_seconds": pos, "playing": playing, "ended": ended}, user_token)[0]
            got = psql(f"SELECT count(*) FROM activity_sessions WHERE user_id = '{users['bartek']}' AND kind = 'music' AND title = 'Utwór 0'")
            check("heartbeat: music recorded", status == 204 and int(got) == 1, got)
            check("heartbeat: bad kind refused", request("/api/activity/heartbeat", "POST", {"kind": "movie", "subject_id": tracks[0], "position_seconds": 0, "playing": True}, user_token)[0] == 400)

            # Anonymising.
            ok_json("/api/admin/analytics/settings", "PUT", {"timezone": "Europe/Warsaw", "anonymize": True, "retention_days": 365}, token)
            raw = request("/api/admin/analytics/users?range=30d", token=token)[1].decode()
            check("anonymise: no names", "Łucja" not in raw and "bartek" not in raw and '"anonymized":true' in raw)
            ok_json("/api/admin/analytics/settings", "PUT", {"timezone": "", "anonymize": False, "retention_days": None}, token)
            check("settings: invalid zone refused", request("/api/admin/analytics/settings", "PUT", {"timezone": "Mars/Base", "anonymize": False, "retention_days": None}, token)[0] == 400)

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
                for name, (w, h) in VIEWPORTS.items():
                    context = browser.new_context(viewport={"width": w, "height": h}, locale="pl-PL", timezone_id="Europe/Warsaw")
                    context.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                    page = context.new_page()
                    # Seeded titles have no artwork: their pictures answer 404 (the page shows an icon instead).
                    page.on("console", lambda m: m.type == "error" and "Failed to load resource" not in m.text and errors.append(m.text[:300]))
                    page.on("response", lambda r: r.status >= 400 and not any(x in r.url for x in ("/poster", "/cover", "/logo", "/avatar")) and errors.append(f"{r.status} {r.url}"))
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    for tab in TABS if name != "phone" else ["overview", "content"]:
                        page.goto(f"{web}/admin/stats?tab={tab}")
                        page.wait_for_selector(".stats-card", timeout=20000)
                        wait_js(page, "!document.querySelector('[role=status][aria-label]') && !document.querySelector('.stats-card [aria-busy=true]')", timeout=30000)
                        alerts = page.locator(".stats-card [role=alert]").count()
                        check(f"{name}: tab {tab} renders without errors", alerts == 0, alerts)
                        wide = page.evaluate("""() => document.documentElement.scrollWidth <= innerWidth + 1 ? null :
                            [...document.querySelectorAll('body *')].filter(e => e.getBoundingClientRect().right > innerWidth + 1 && getComputedStyle(e).position !== 'absolute')
                              .slice(0, 4).map(e => e.tagName + '.' + String(e.className).slice(0, 80) + ' ' + Math.round(e.getBoundingClientRect().right))""")
                        check(f"{name}: tab {tab} no horizontal scroll", wide is None, wide)
                        if shots:
                            page.screenshot(path=str(shots / f"{name}-{tab}.png"), full_page=True)
                    if name == "desktop":
                        page.goto(f"{web}/admin/stats")
                        page.get_by_role("button", name="7 dni").click()
                        page.wait_for_url("**range=7d**")
                        check("browser: range in the URL", "range=7d" in page.url, page.url)
                        page.get_by_role("button", name="Wszyscy użytkownicy").click()
                        page.get_by_role("searchbox").fill("lucja")
                        page.get_by_role("checkbox", name="Łucja").check()
                        page.wait_for_url("**users=**")
                        check("browser: user filter in the URL (search without Polish letters)", users["Łucja"] in urllib.parse.unquote(page.url), page.url)
                        page.keyboard.press("Escape")
                        page.goto(f"{web}/admin/stats?tab=content")
                        page.wait_for_selector("ol li button")
                        page.locator("ol li button").first.click()
                        dialog = page.get_by_role("dialog")
                        dialog.wait_for()
                        dialog.locator("table").first.wait_for(timeout=20000)
                        check("browser: a title's details open", dialog.locator("tbody tr").count() > 0)
                        if shots:
                            page.screenshot(path=str(shots / "drill-item.png"))
                        page.keyboard.press("Escape")
                        page.goto(f"{web}/admin/stats?tab=users")
                        page.locator("tbody tr button").first.click()
                        page.get_by_role("dialog").locator("table").first.wait_for(timeout=20000)
                        check("browser: an account's card opens", page.get_by_role("dialog").get_by_text("Dni z rzędu").count() > 0)
                        if shots:
                            page.screenshot(path=str(shots / "drill-user.png"))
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
