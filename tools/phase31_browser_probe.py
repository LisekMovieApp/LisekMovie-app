"""Faza 31 — reproduces "the list does not load after navigation while an
audiobook plays" in a real browser (headless Chromium through Playwright).

Starts lisek-server on a fresh database and the built web app
(`server.js`), adds a film, a series and two audiobooks (MP3 parts that
the browser plays as they are, and WMA parts that the server converts with
ffmpeg), plays a book in the bottom bar, skips around, then clicks the
libraries in the top bar many times. Every request the page makes is
tracked; a navigation whose grid does not appear in time is reported with
the requests still open at that moment.

    python3 tools/phase31_browser_probe.py --server target/debug/lisek-server \
        --database-url postgres://u:p@localhost/postgres --ffmpeg $(which ffmpeg) \
        --web LisekMovie-Frontend [--rounds 12] [--throttle-kbps 4000]

Prints one JSON line; exits 1 when a navigation got stuck.
"""
import argparse, json, os, socket, subprocess, sys, tempfile, time, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from phase20_smoke import scan  # noqa: E402


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--ffmpeg", required=True)
    ap.add_argument("--ffprobe")
    ap.add_argument("--web", required=True, help="LisekMovie-Frontend (with build/)")
    ap.add_argument("--node", default="node")
    ap.add_argument("--rounds", type=int, default=12)
    ap.add_argument("--throttle-kbps", type=int, default=4000, help="browser download speed, 0 = unlimited")
    ap.add_argument("--book-seconds", type=int, default=900)
    ap.add_argument("--skips", type=int, default=4)
    args = ap.parse_args()

    database = "lisek_p31_" + uuid.uuid4().hex[:12]
    admin = urllib.parse.urlsplit(args.database_url)
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    procs = []
    report = {"stuck": [], "rounds": []}
    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p31-") as tmp:
            root = Path(tmp)
            ff = args.ffmpeg

            def tone(path, seconds, codec):
                path.parent.mkdir(parents=True, exist_ok=True)
                subprocess.run([ff, "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=frequency=330:duration={seconds}", *codec, str(path)], check=True)

            for n in (1, 2, 3):
                tone(root / "books" / "Prus - Lalka" / f"Część {n}.mp3", args.book_seconds, ["-c:a", "libmp3lame", "-b:a", "128k"])
                tone(root / "books" / "Lem - Solaris" / f"Rozdział {n}.wma", args.book_seconds, ["-c:a", "wmav2"])
            video = root / "src.mp4"
            subprocess.run([ff, "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24", "-t", "3", "-c:v", "libx264", "-pix_fmt", "yuv420p", str(video)], check=True)
            (root / "movies").mkdir()
            for name in ("Alfa (2001)", "Beta (2002)", "Gamma (2003)"):
                (root / "movies" / f"{name}.mp4").write_bytes(video.read_bytes())
            season = root / "series" / "Lisek Show" / "Season 01"
            season.mkdir(parents=True)
            for e in (1, 2, 3):
                (season / f"Lisek Show S01E0{e}.mp4").write_bytes(video.read_bytes())

            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_FFMPEG": ff})
            if args.ffprobe:
                env["LISEK_FFPROBE"] = args.ffprobe
            log = open(root / "server.log", "w")
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=log, stderr=log))

            def request(path, method="GET", data=None, token=None, headers=None):
                h = dict(headers or {})
                if token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(base + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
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
                    "admin_username": "admin", "admin_password": password, "ui_language": "en"})
            token = ok_json("/api/auth/login", "POST", {"username": "admin", "password": password, "client": "probe", "device": "probe", "device_id": "probe"})["token"]
            libs = {}
            for name, kind, folder in (("Filmy", "movies", "movies"), ("Seriale", "tv_shows", "series"), ("Audiobooki", "audiobooks", "books")):
                lib = ok_json("/api/admin/libraries", "POST", {"name": name, "library_type": kind, "root_paths": [str(root / folder)], "save_metadata_in_media_folder": False}, token)
                scan(request, ok_json, token, lib["id"])
                libs[name] = lib["id"]
            books = {b["title"]: b["id"] for b in ok_json(f"/api/audiobooks/{libs['Audiobooki']}/books", token=token)}

            web_port = free_port()
            wenv = os.environ.copy()
            wenv.update({"LISEK_API_URL": base, "PORT": str(web_port), "HOST": "127.0.0.1"})
            procs.append(subprocess.Popen([args.node, "server.js"], cwd=args.web, env=wenv, stdout=open(root / "web.log", "w"), stderr=subprocess.STDOUT))
            web = f"http://127.0.0.1:{web_port}"
            for _ in range(100):
                try:
                    urllib.request.urlopen(web + "/healthz", timeout=2)
                    break
                except OSError:
                    time.sleep(.1)

            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(args=["--autoplay-policy=no-user-gesture-required"])
                context = browser.new_context(viewport={"width": 1280, "height": 800})
                context.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                page = context.new_page()
                if args.throttle_kbps:
                    cdp = context.new_cdp_session(page)
                    cdp.send("Network.enable")
                    cdp.send("Network.emulateNetworkConditions", {"offline": False, "latency": 15, "downloadThroughput": args.throttle_kbps * 125, "uploadThroughput": args.throttle_kbps * 125})
                open_requests = {}
                page.on("request", lambda r: open_requests.__setitem__(id(r), (time.time(), r.method, r.url)))
                page.on("requestfinished", lambda r: open_requests.pop(id(r), None))
                page.on("requestfailed", lambda r: open_requests.pop(id(r), None))

                def pending(older_than=0.0):
                    now = time.time()
                    return sorted({f"{m} {urllib.parse.urlsplit(u).path} ({now - t:.1f}s)" for t, m, u in open_requests.values() if now - t >= older_than})

                for title in ("Solaris", "Lalka"):
                    page.goto(f"{web}/audiobook/{books[title]}")
                    page.get_by_role("button", name="Listen").click()
                    page.wait_for_timeout(2500)
                    report[f"open_before_skips_{title}"] = pending(0.5)
                    for _ in range(args.skips):
                        page.get_by_role("button", name="Forward 30 s").first.click() if page.get_by_role("button", name="Forward 30 s").count() else None
                        page.wait_for_timeout(600)
                    report[f"open_after_skips_{title}"] = pending(0.5)
                    targets = ["Seriale", "Filmy", "Seriale", "Audiobooki"] * (args.rounds // 4 + 1)
                    for i, name in enumerate(targets[: args.rounds]):
                        start = time.time()
                        page.locator("nav").get_by_role("link", name=name, exact=True).first.click()
                        page.wait_for_url(f"**/library/{libs[name]}")
                        try:
                            if name == "Audiobooki":
                                page.get_by_role("link", name="Lalka").first.wait_for(timeout=10_000)
                            else:
                                page.locator("main a[href^='/media/']").first.wait_for(timeout=10_000)
                            report["rounds"].append({"book": title, "to": name, "ms": round((time.time() - start) * 1000)})
                        except Exception:  # noqa: BLE001 - a stuck page is the finding
                            report["stuck"].append({"book": title, "round": i, "to": name, "open_requests": pending(1.0)})
                        if i % 3 == 2:
                            page.mouse.wheel(0, 300)
                    report[f"open_after_{title}"] = pending(1.0)
                browser.close()
    finally:
        for p in procs:
            p.terminate()
            try:
                p.wait(timeout=10)
            except subprocess.TimeoutExpired:
                p.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps(report, ensure_ascii=False))
    sys.exit(1 if report["stuck"] else 0)


if __name__ == "__main__":
    main()
