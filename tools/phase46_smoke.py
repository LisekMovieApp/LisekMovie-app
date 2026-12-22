"""Faza 46 end to end, with real files (no browser): removal, re-upload,
the "Zreuploadowano" marker, missing files and uploads in progress.

* Removal "only from Lisek": the file stays; a rescan adds it again, without
  the marker. With "Nie dodawaj ponownie" it stays out (an exclusion), and
  restoring the exclusion brings it back.
* Re-upload (a) keep the file: the old file coming back unchanged is not a
  re-upload; replacing it in place fulfils the wait: the marker, before and
  after (resolution), the viewer's progress and "Moja lista" are back.
* Re-upload (b) delete the file: the file is gone from disk; a new file
  under another name (same title and year) fulfils the wait.
* The window ends: nothing is kept (no waiting row, no data).
* A file deleted outside Lisek: first check "suspect" (not shown), a second
  check 10+ minutes later "missing", playback answers 404 (never 5xx); the
  file comes back and the item heals by itself.
* A library folder that disappears (renamed root): an alert, nothing marked.
* A file still being written (grows during the scan) is not added; once it
  stops, the next scan adds it. Temporary names (`.part`) are never added.
* Every new admin endpoint is 403 for an ordinary account.

Usage: python tools/phase46_smoke.py --server PATH --database-url URL --ffmpeg ffmpeg [--psql psql]
"""
import argparse, json, os, subprocess, sys, tempfile, threading, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--ffmpeg", required=True)
    args = ap.parse_args()
    database = "lisek_p46_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(admin_url._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    report = {"failed": [], "total": 0}
    server = None

    def check(name, ok, detail=None):
        report["total"] += 1
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:400]}"), flush=True)

    def video(path, size="320x180", seconds=6, tone=440):
        path.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run([args.ffmpeg, "-v", "error", "-y", "-f", "lavfi", "-i", f"testsrc2=size={size}:rate=24:duration={seconds}",
                        "-f", "lavfi", "-i", f"sine=frequency={tone}:duration={seconds}", "-c:v", "libx264", "-preset", "ultrafast",
                        "-pix_fmt", "yuv420p", "-c:a", "aac", "-f", "mp4", str(path)], check=True)
        old = time.time() - 600
        os.utime(path, (old, old))

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p46-") as tmp:
            root = Path(tmp)
            films = root / "filmy"
            video(films / "Lisi film (2020)" / "Lisi film (2020).mp4")
            video(films / "Druga noc (2021)" / "Druga noc (2021).mp4")
            video(films / "Trzeci dzien (2022)" / "Trzeci dzien (2022).mp4")
            video(films / "Czwarta droga (2023)" / "Czwarta droga (2023).mp4")
            video(films / "Piaty sen (2019)" / "Piaty sen (2019).mp4")
            # Folder art next to a film: a companion (removed with it from disk).
            (films / "Druga noc (2021)" / "Druga noc (2021).srt").write_text("1\n00:00:01,000 --> 00:00:02,000\nLis\n")
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off",
                        "LISEK_HW_AUTODETECT": "0", "LISEK_FFMPEG": args.ffmpeg})
            server = subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT)

            def request(path, method="GET", data=None, token=None):
                h = {}
                if token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(base + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
                try:
                    r = urllib.request.urlopen(req, timeout=120)
                except urllib.error.HTTPError as e:
                    r = e
                return r.status, r.read()

            def ok_json(path, method="GET", data=None, token=None):
                status, body = request(path, method, data, token)
                assert status in (200, 201, 202, 204), (path, status, body[:400])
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
            admin = login("lemon", password, "p46-admin")
            ok_json("/api/admin/users", "POST", {"username": "widz", "password": "Haslo-" + password}, admin)
            psql("UPDATE users SET must_change_password = false")
            viewer = login("widz", "Haslo-" + password, "p46-viewer")
            viewer_id = psql("SELECT id FROM users WHERE username = 'widz'")
            lib = ok_json("/api/admin/libraries", "POST", {"name": "Filmy", "library_type": "movies", "root_paths": [str(films)], "save_metadata_in_media_folder": False}, admin)

            def scan():
                job = ok_json(f"/api/admin/libraries/{lib['id']}/scan", "POST", {}, admin)
                for _ in range(1200):
                    if job["status"] in ("completed", "failed"):
                        break
                    time.sleep(0.2)
                    job = ok_json(f"/api/admin/scan-jobs/{job['id']}", token=admin)
                # Probing and the re-upload match run at the end of the job.
                time.sleep(0.5)
                return job

            def item(name):
                return psql(f"SELECT id FROM media_items WHERE file_path LIKE '%/{name}' ORDER BY created_at DESC LIMIT 1")

            def plan(item_id, mode, **extra):
                body = {"item_id": item_id, "scope": "item", "mode": mode, "exclude_from_scan": False, "keep_companions": [], "skip_items": [], **extra}
                return body, ok_json("/api/admin/files/plan", "POST", body, admin)

            def remove(body, p, confirm=None):
                return request("/api/admin/files/remove", "POST", {"plan": body, "plan_id": p["plan_id"], "confirm": confirm, "end_sessions": False}, admin)

            def run_check():
                status, _ = request("/api/admin/files/check", "POST", {"scope": "library", "id": lib["id"]}, admin)
                for _ in range(300):
                    progress = ok_json("/api/admin/files/check", token=admin)
                    if not progress["running"]:
                        return status, progress
                    time.sleep(0.1)
                return status, progress

            job = scan()
            check("scan: five films", job["status"] == "completed" and psql("SELECT count(*) FROM media_items") == "5", job)

            # ---- 403 for an ordinary account (and no 5xx for an admin) ----
            for method, path in (("POST", "/api/admin/files/plan"), ("POST", "/api/admin/files/remove"), ("GET", "/api/admin/files/reuploads"),
                                 ("GET", "/api/admin/files/missing"), ("POST", "/api/admin/files/missing/actions"), ("POST", "/api/admin/files/relink"),
                                 ("POST", "/api/admin/files/check"), ("GET", "/api/admin/files/check"), ("DELETE", "/api/admin/files/check"),
                                 ("GET", "/api/admin/files/settings"), ("PUT", "/api/admin/files/settings"), ("GET", "/api/admin/files/exclusions"),
                                 ("GET", "/api/admin/files/badge")):
                status, _ = request(path, method, {} if method in ("POST", "PUT") else None, viewer)
                check(f"403 for an ordinary account: {method} {path}", status == 403, status)

            # ---- 1. only from Lisek: the file stays, a rescan adds it again (no marker) ----
            film = item("Lisi film (2020).mp4")
            body, p = plan(film, "library")
            check("plan: library mode deletes nothing from disk", p["delete_count"] == 0 and p["items"][0]["id"] == film and not p["typed_confirmation"], p)
            status, out = remove(body, p)
            out = json.loads(out)
            check("remove (library): the item is gone, the file stays", status == 200 and out["removed_items"] == 1 and (films / "Lisi film (2020)" / "Lisi film (2020).mp4").exists(), out)
            check("remove (library): a second click is refused, not 5xx", remove(body, p)[0] == 400)
            check("history keeps the title", psql(f"SELECT title FROM media_removed WHERE id = '{film}'") == "Lisi film")
            scan()
            again = item("Lisi film (2020).mp4")
            check("rescan adds the film again, as a new item", again and again != film, again)
            check("…without the marker", psql(f"SELECT reuploaded_at IS NULL FROM media_items WHERE id = '{again}'") == "t")

            # ---- 1b. "Nie dodawaj ponownie przy skanie" ----
            third = item("Trzeci dzien (2022).mp4")
            body, p = plan(third, "library", exclude_from_scan=True)
            check("remove with exclusion", remove(body, p)[0] == 200)
            scan()
            check("an excluded file is not added again", item("Trzeci dzien (2022).mp4") == "", item("Trzeci dzien (2022).mp4"))
            exclusions = ok_json("/api/admin/files/exclusions", token=admin)
            check("the exclusion is listed", any(e["file_path"].endswith("Trzeci dzien (2022).mp4") for e in exclusions), exclusions)
            ex = exclusions[0]
            ok_json("/api/admin/files/exclusions", "DELETE", {"library_id": ex["library_id"], "file_path": ex["file_path"]}, admin)
            scan()
            check("restored to the scan: added again", item("Trzeci dzien (2022).mp4") != "")

            # ---- 2. re-upload (a): keep the old file, replace it in place ----
            film = item("Lisi film (2020).mp4")
            psql(f"INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, favorite) VALUES ('{viewer_id}', '{film}', 3, 6, true)")
            body, p = plan(film, "reupload_keep")
            check("plan (re-upload): the viewer's data will move", p["impact"]["user_data"] == 1 and p["impact"]["my_list"] == 1 and p["delete_count"] == 0, p["impact"])
            status, out = remove(body, p)
            out = json.loads(out)
            check("re-upload (a) started: a waiting group", status == 200 and out["reupload_group"], out)
            body2, p2 = plan(item("Druga noc (2021).mp4"), "reupload_keep")
            scan()
            back = item("Lisi film (2020).mp4")
            groups = ok_json("/api/admin/files/reuploads", token=admin)
            group = next(g for g in groups if g["group_id"] == out["reupload_group"])
            check("the old file back unchanged is not a re-upload", group["status"] == "waiting" and group["old_file_present"] == 1, group)
            check("…and has no marker", psql(f"SELECT reuploaded_at IS NULL FROM media_items WHERE id = '{back}'") == "t")
            video(films / "Lisi film (2020)" / "Lisi film (2020).mp4", size="640x360", tone=660)
            scan()
            status_json = ok_json(f"/api/media/{back}/file-status", token=viewer)
            check("replaced in place: Zreuploadowano", status_json["reuploaded_at"] is not None, status_json)
            change = status_json.get("reupload_change") or {}
            check("before and after: resolution", (change.get("before") or {}).get("height") == 180 and (change.get("after") or {}).get("height") == 360, change)
            state = psql(f"SELECT position_seconds || ' ' || favorite FROM user_media_state WHERE user_id = '{viewer_id}' AND item_id = '{back}'")
            check("the viewer's progress and Moja lista are back", state in ("3 t", "3 true"), state)
            groups = ok_json("/api/admin/files/reuploads", token=admin)
            group = next(g for g in groups if g["group_id"] == out["reupload_group"])
            check("the group is fulfilled exactly once", group["status"] == "fulfilled" and group["fulfilled"] == 1, group)
            flags = ok_json("/api/media/file-flags", token=viewer)
            check("card flags carry the marker", any(r["id"] == back for r in flags["reuploaded"]), flags)
            scan()
            check("a further scan fulfils nothing twice", psql(f"SELECT count(*) FROM reupload_expectations WHERE status = 'fulfilled'") == "1")

            # ---- 3. re-upload (b): delete the old file, a new name matches by title and year ----
            second = item("Druga noc (2021).mp4")
            body, p = plan(second, "reupload_delete")
            check("plan (b): the file and its companion", p["delete_count"] >= 1 and any(c["path"].endswith(".srt") for c in p["companions"]), p)
            check("plan (b): typed confirmation for the disk", p["typed_confirmation"] is True)
            check("without the confirmation: refused", remove(body, p)[0] == 400)
            status, out = remove(body, p, "USUŃ")
            out = json.loads(out)
            check("re-upload (b): the file is gone from disk", status == 200 and not (films / "Druga noc (2021)" / "Druga noc (2021).mp4").exists(), out)
            # The plan made before is stale now.
            check("a stale plan is refused (409)", remove(body2, p2)[0] in (400, 409))
            video(films / "Druga noc (2021)" / "Druga noc (2021) 1080p.mp4", size="640x360")
            scan()
            new_second = item("Druga noc (2021) 1080p.mp4")
            check("a new name with the same title and year fulfils it", psql(f"SELECT reuploaded_at IS NOT NULL FROM media_items WHERE id = '{new_second}'") == "t", new_second)

            # ---- 4. the window ends: nothing kept ----
            fourth = item("Czwarta droga (2023).mp4")
            psql(f"INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds) VALUES ('{viewer_id}', '{fourth}', 2, 6)")
            body, p = plan(fourth, "reupload_keep")
            status, out = remove(body, p)
            group_id = json.loads(out)["reupload_group"]
            ok_json(f"/api/admin/files/reuploads/{group_id}/extend", "POST", {"days": 7}, admin)
            check("extend: capped at 30 days", psql(f"SELECT bool_and(expires_at <= now() + interval '30 days 1 minute') FROM reupload_expectations WHERE group_id = '{group_id}'") == "t")
            psql(f"UPDATE reupload_expectations SET expires_at = now() - interval '1 minute', created_at = now() - interval '8 days' WHERE group_id = '{group_id}'")
            groups = ok_json("/api/admin/files/reuploads", token=admin)
            check("expired: no longer waiting", all(g["group_id"] != group_id or g["status"] != "waiting" for g in groups), groups)
            check("expired: the kept data is deleted", psql(f"SELECT count(*) FROM reupload_expectations WHERE group_id = '{group_id}' AND user_data IS NOT NULL AND status = 'waiting'") == "0")
            scan()
            check("after the window the old file comes back as an ordinary new item", psql(f"SELECT reuploaded_at IS NULL FROM media_items WHERE file_path LIKE '%Czwarta droga (2023).mp4'") == "t")

            # ---- 5. deleted outside Lisek: suspect, missing, healed ----
            fifth = item("Piaty sen (2019).mp4")
            fifth_path = films / "Piaty sen (2019)" / "Piaty sen (2019).mp4"
            hidden = root / "schowek.mp4"
            fifth_path.rename(hidden)
            run_check()
            check("first check: suspect (nothing shown yet)", psql(f"SELECT file_state FROM media_items WHERE id = '{fifth}'") == "suspect")
            check("…not in the missing list", all(i["id"] != fifth for i in ok_json("/api/admin/files/missing", token=admin)["items"]))
            run_check()
            check("a second check too soon: still suspect", psql(f"SELECT file_state FROM media_items WHERE id = '{fifth}'") == "suspect")
            psql(f"UPDATE media_items SET missing_since = now() - interval '11 minutes' WHERE id = '{fifth}'")
            run_check()
            check("a second check 10+ minutes later: missing", psql(f"SELECT file_state FROM media_items WHERE id = '{fifth}'") == "missing")
            missing = ok_json("/api/admin/files/missing", token=admin)
            row = next((i for i in missing["items"] if i["id"] == fifth), None)
            check("the missing list: full path and reason", row and row["file_path"] == str(fifth_path) and row["missing_reason"] == "not_found", row)
            badge = ok_json("/api/admin/files/badge", token=admin)
            check("the badge counts it", badge["missing"] >= 1, badge)
            status, body_ = request(f"/api/media/{fifth}/playback", "POST", None, viewer)
            check("playback of a missing file: 404 media_file_unavailable", status == 404 and b"media_file_unavailable" in body_, (status, body_[:200]))
            check("the detail page still answers", request(f"/api/media/{fifth}", token=viewer)[0] == 200)
            for path in ("/api/media/random", "/api/home", "/api/media/continue-watching"):
                status = request(path, token=viewer)[0]
                check(f"no 5xx with a missing item: {path}", status < 500, status)
            hidden.rename(fifth_path)
            run_check()
            check("the file is back: healed by itself", psql(f"SELECT coalesce(file_state, 'ok') FROM media_items WHERE id = '{fifth}'") == "ok")

            # ---- 6. a library folder that disappears ----
            moved = root / "filmy-odmontowane"
            films.rename(moved)
            status, progress = run_check()
            alerts = ok_json("/api/admin/files/missing", token=admin)["alerts"]
            check("unmounted folder: an alert", any(a["kind"] == "folder_unavailable" for a in alerts), alerts)
            check("…and nothing is marked", psql("SELECT count(*) FROM media_items WHERE file_state IS NOT NULL") == "0", psql("SELECT title, file_state FROM media_items WHERE file_state IS NOT NULL"))
            moved.rename(films)
            run_check()
            check("the folder is back: the alert clears", not ok_json("/api/admin/files/missing", token=admin)["alerts"])

            # ---- 7. uploads in progress ----
            (films / "Szosty (2018)").mkdir()
            (films / "Szosty (2018)" / "Szosty (2018).mp4.part").write_bytes(b"\0" * 1024)
            growing = films / "Siodmy (2017)" / "Siodmy (2017).mp4"
            video(root / "siodmy.mp4")
            growing.parent.mkdir()
            data = (root / "siodmy.mp4").read_bytes()
            stop = threading.Event()

            def write_slowly():
                with open(growing, "wb") as f:
                    step = max(1, len(data) // 40)
                    for i in range(0, len(data), step):
                        if stop.is_set():
                            break
                        f.write(data[i:i + step])
                        f.flush()
                        time.sleep(0.25)

            writer = threading.Thread(target=write_slowly)
            writer.start()
            time.sleep(0.5)
            scan()
            check("a file still being written is not added", psql("SELECT count(*) FROM media_items WHERE file_path LIKE '%Siodmy%'") == "0")
            check("…it shows as uploading", any(u["path"].endswith("Siodmy (2017).mp4") for u in ok_json("/api/admin/files/missing", token=admin)["uploading"]))
            writer.join()
            old = time.time() - 600
            os.utime(growing, (old, old))
            scan()
            check("once it stops growing, the next scan adds it", psql("SELECT count(*) FROM media_items WHERE file_path LIKE '%Siodmy%'") == "1")
            check("a temporary name is never added", psql("SELECT count(*) FROM media_items WHERE file_path LIKE '%.part'") == "0")

            # ---- settings ----
            settings = ok_json("/api/admin/files/settings", token=admin)
            settings["reupload_days"] = 99
            saved = ok_json("/api/admin/files/settings", "PUT", settings, admin)
            check("settings: the window is clamped to 30 days", saved["reupload_days"] == 30, saved)
            log = (root / "server.log").read_text()
            check("no panics in the server log", "panicked" not in log, [l for l in log.splitlines() if "panicked" in l][:3])
    finally:
        if server:
            server.terminate()
            try:
                server.wait(10)
            except subprocess.TimeoutExpired:
                server.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps({"passed": report["total"] - len(report["failed"]), "total": report["total"], "failed": report["failed"]}))
    print("PHASE46_SMOKE_OK" if not report["failed"] else "PHASE46_SMOKE_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
