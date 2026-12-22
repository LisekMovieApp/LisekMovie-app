"""Faza 41: repeatable performance measurements of a LisekMovie server.

Two ways to run it:

* Against your own server and library (read only, nothing is changed):

      python tools/perf_server.py --base http://192.168.1.10:8096 \
          --username lemon --password '...' [--library <id>] [--pid <server pid>] \
          [--web-url http://192.168.1.10:8096] [--idle 60] [--out wyniki.json]

  `--pid` (same machine only) adds the server's RAM and CPU during the image
  burst. `--web-url` opens the web app in Chromium (Playwright) and counts the
  bytes the home page and the library page transfer, and the requests an idle
  tab makes.

* Self-contained (what the phase report uses): a disposable database, a
  generated library of `--movies` films with posters (1000x1500) and
  backdrops (3840x2160), the real server binary, optionally the built web app:

      python tools/perf_server.py --server target/release/lisek-server \
          --database-url postgres://user:pass@localhost/postgres \
          [--web LisekMovie-Frontend] [--movies 120] [--provider-delay-ms 200]

  It also measures the server's start time and the first scan of the library
  (`--provider-delay-ms`: a local stand-in for TMDB that answers after the
  given delay, so the enrichment step costs what it costs over the internet).

Every number is printed as a table and saved as JSON (`--out`), so two runs
(before/after) can be compared with `--compare before.json after.json`.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import contextlib
import gzip
import json
import os
import random
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_js(page, expression, timeout=30_000, arg=None):
    """`page.wait_for_function` that works under the app's content security
    policy (Faza 49): Playwright polls with `eval` inside the page, which
    `script-src 'self'` forbids; `page.evaluate` goes through DevTools."""
    deadline = time.monotonic() + timeout / 1000
    while True:
        try:
            if page.evaluate(expression, arg):
                return
        except Exception as e:  # the page is navigating, or not there yet
            last = str(e)[:200]
        else:
            last = "still false"
        if time.monotonic() > deadline:
            raise TimeoutError(f"{expression[:160]}: {last}")
        page.wait_for_timeout(50)


class Client:
    def __init__(self, base: str):
        self.base = base.rstrip("/")
        self.token: str | None = None

    def request(self, path, method="GET", data=None, headers=None, timeout=120):
        h = dict(headers or {})
        if self.token:
            h.setdefault("Authorization", f'LisekMovie Token="{self.token}"')
        body = None
        if data is not None:
            h["Content-Type"] = "application/json"
            body = json.dumps(data).encode()
        req = urllib.request.Request(self.base + path, method=method, headers=h, data=body)
        t0 = time.perf_counter()
        try:
            r = urllib.request.urlopen(req, timeout=timeout)
        except urllib.error.HTTPError as e:
            r = e
        raw = r.read()
        return r.status, raw, r.headers, time.perf_counter() - t0

    def json(self, path, method="GET", data=None):
        status, raw, _, _ = self.request(path, method, data)
        assert status in (200, 201, 202, 204), (path, status, raw[:300])
        return json.loads(raw) if raw else None


def proc_sample(pid: int):
    """(RSS bytes, CPU seconds) of a local process, or None."""
    try:
        rss = 0
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmRSS:"):
                rss = int(line.split()[1]) * 1024
        stat = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        ticks = os.sysconf("SC_CLK_TCK")
        cpu = (int(stat[11]) + int(stat[12])) / ticks
        return rss, cpu
    except (OSError, ValueError, IndexError):
        return None


class Sampler:
    """Peak RSS and CPU seconds of `pid` while a block runs."""

    def __init__(self, pid):
        self.pid = pid
        self.peak = 0
        self.stop = threading.Event()

    def __enter__(self):
        self.start = proc_sample(self.pid) if self.pid else None
        if self.start:
            self.peak = self.start[0]
            threading.Thread(target=self.loop, daemon=True).start()
        return self

    def loop(self):
        while not self.stop.is_set():
            s = proc_sample(self.pid)
            if s:
                self.peak = max(self.peak, s[0])
            time.sleep(0.02)

    def __exit__(self, *exc):
        self.stop.set()
        end = proc_sample(self.pid) if self.pid else None
        self.result = None
        if self.start and end:
            self.result = {"rss_before_mb": round(self.start[0] / 2**20, 1), "rss_peak_mb": round(self.peak / 2**20, 1),
                           "cpu_seconds": round(end[1] - self.start[1], 2)}


def median_ms(times):
    return round(statistics.median(times) * 1000, 1) if times else None


def measure_json(c: Client, path: str, runs=7):
    out = {"path": path}
    for enc in ("identity", "gzip", "br"):
        times, size, used = [], None, None
        for _ in range(runs):
            status, raw, headers, dt = c.request(path, headers={"Accept-Encoding": enc})
            assert status == 200, (path, status)
            times.append(dt)
            size, used = len(raw), headers.get("Content-Encoding", "identity")
            if used == "gzip":
                json.loads(gzip.decompress(raw))
        out[enc] = {"bytes": size, "content_encoding": used, "median_ms": median_ms(times)}
    return out


def measure_images(c: Client, items, hello, pid, burst=50):
    steps = hello.get("image_variants") or []
    out = {"variants_supported": steps}
    kinds = [("poster", None), ("backdrop", None)]
    if steps:
        kinds += [("poster", 342), ("backdrop", 1280)]
    sample = items[:20]
    for kind, w in kinds:
        for accept in (["image/avif,image/webp,*/*", "image/jpeg,*/*"] if w else ["*/*"]):
            key = f"{kind}{'' if w is None else f'_w{w}'}{'_webp' if 'webp' in accept else ''}"
            q = f"?w={w}" if w else ""
            first, again, sizes, types = [], [], [], set()
            for it in sample:
                status, raw, h, dt = c.request(f"/api/media/{it}/{kind}{q}", headers={"Accept": accept})
                if status != 200:
                    continue
                first.append(dt)
                sizes.append(len(raw))
                types.add(h.get("Content-Type"))
                status, raw2, h2, dt2 = c.request(f"/api/media/{it}/{kind}{q}", headers={"Accept": accept})
                again.append(dt2)
            out[key] = {"count": len(sizes), "avg_kb": round(statistics.mean(sizes) / 1024, 1) if sizes else None,
                        "first_ms": median_ms(first), "again_ms": median_ms(again), "content_types": sorted(t for t in types if t)}
    # Revalidation: the browser already has the poster.
    status, raw, h, _ = c.request(f"/api/media/{sample[0]}/poster")
    etag = h.get("ETag")
    if status != 200 or not etag:
        print(f"poster of {sample[0]}: HTTP {status} {raw[:200]!r}", file=sys.stderr)
    times = []
    for _ in range(20 if etag else 0):
        status, _, _, dt = c.request(f"/api/media/{sample[0]}/poster", headers={"If-None-Match": etag})
        times.append(dt)
    out["revalidate_304"] = {"status": status, "median_ms": median_ms(times)}
    # A burst: `burst` different posters at once (a library grid scrolled fast).
    for w in ([None] + ([342] if steps else [])):
        targets = [items[i % len(items)] for i in range(burst)]
        q = f"?w={w}" if w else ""
        with Sampler(pid) as s:
            t0 = time.perf_counter()
            with concurrent.futures.ThreadPoolExecutor(burst) as pool:
                got = list(pool.map(lambda it: c.request(f"/api/media/{it}/poster{q}", headers={"Accept": "image/webp,*/*"}), targets))
            wall = time.perf_counter() - t0
        out[f"burst{burst}{'' if w is None else f'_w{w}'}"] = {
            "wall_ms": round(wall * 1000), "bytes_total_kb": round(sum(len(g[1]) for g in got) / 1024),
            "ok": sum(1 for g in got if g[0] == 200), **(s.result or {})}
    return out


def measure_browser(web_url, token, library_id, idle_seconds, db_transactions=None):
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return {"skipped": "playwright not installed"}
    out = {}
    with sync_playwright() as pw:
        browser = pw.chromium.launch()
        for name, path in (("home", "/"), ("library", f"/library/{library_id}")):
            ctx = browser.new_context(viewport={"width": 1600, "height": 900}, device_scale_factor=1)
            ctx.add_cookies([{"name": "lisek_session", "value": token, "url": web_url}])
            page = ctx.new_page()
            cdp = ctx.new_cdp_session(page)
            cdp.send("Network.enable")
            cdp.send("Network.setCacheDisabled", {"cacheDisabled": True})
            types, sizes = {}, {}
            cdp.on("Network.responseReceived", lambda e: types.__setitem__(e["requestId"], e["type"]))
            cdp.on("Network.loadingFinished", lambda e: sizes.__setitem__(e["requestId"], e["encodedDataLength"]))
            page.goto(web_url + path, wait_until="networkidle", timeout=180_000)
            for _ in range(4):
                page.mouse.wheel(0, 1500)
                page.wait_for_timeout(500)
            page.wait_for_load_state("networkidle")
            by = {}
            for rid, n in sizes.items():
                t = types.get(rid, "Other")
                by[t] = by.get(t, 0) + n
            out[name] = {"total_kb": round(sum(sizes.values()) / 1024), "requests": len(sizes),
                         "by_type_kb": {k: round(v / 1024) for k, v in sorted(by.items())}}
            if name == "home" and idle_seconds:
                page.wait_for_timeout(3000)
                before = len(sizes)
                tx0 = db_transactions() if db_transactions else None
                page.wait_for_timeout(idle_seconds * 1000)
                after = len(sizes)
                tx1 = db_transactions() if db_transactions else None
                out["idle"] = {"seconds": idle_seconds, "http_requests": after - before,
                               "per_minute": round((after - before) * 60 / idle_seconds, 1)}
                if tx0 is not None and tx1 is not None:
                    # Database transactions of the whole server while one tab sits idle
                    # (the notification socket's checks show up here).
                    out["idle"]["db_transactions_per_minute"] = round((tx1 - tx0) * 60 / idle_seconds, 1)
            ctx.close()
        browser.close()
    return out


# ---------------------------------------------------------------------------- self-contained mode


class SlowProvider(BaseHTTPRequestHandler):
    """A stand-in for TMDB's search: one film per query, after a delay."""
    delay = 0.2
    calls = 0

    def do_GET(self):  # noqa: N802
        SlowProvider.calls += 1
        time.sleep(self.delay)
        q = urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query)
        title = (q.get("query") or ["?"])[0]
        body = json.dumps({"page": 1, "total_results": 0, "results": []}).encode()
        if "/search/" in self.path:
            body = json.dumps({"page": 1, "total_results": 0, "results": [], "query": title}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *a):
        pass


SOCKETS_JS = r"""
const [base, token, n] = process.argv.slice(1);
let ready = 0;
for (let i = 0; i < Number(n); i++) {
  const ws = new WebSocket(base.replace(/^http/, 'ws') + '/api/notifications/socket');
  ws.onopen = () => ws.send(JSON.stringify({ token }));
  ws.onmessage = (m) => { if (JSON.parse(m.data).type === 'ready' && ++ready === Number(n)) console.log('ready'); };
}
setInterval(() => {}, 1000);
"""


def socket_cost(node, base, token, db_transactions, seconds, sockets=10, pg_log=None):
    """Database transactions a minute with `sockets` idle notification
    sockets open, against none (the server otherwise idle)."""
    def rate():
        tx0 = db_transactions()
        time.sleep(seconds)
        return round((db_transactions() - tx0) * 60 / seconds, 1)
    alone = rate()
    probe = subprocess.Popen([node, "-e", SOCKETS_JS, base, token, str(sockets)], stdout=subprocess.PIPE, text=True)
    try:
        probe.stdout.readline()
        time.sleep(2)
        start = Path(pg_log).stat().st_size if pg_log else 0
        with_sockets = rate()
        socket_queries = None
        if pg_log:
            # The sockets' own queries (new items for the account), counted in the server's log.
            with open(pg_log, "rb") as f:
                f.seek(start)
                socket_queries = f.read().count(b"browser_notification_events")
    finally:
        probe.terminate()
    out = {"sockets": sockets, "seconds": seconds, "alone_per_minute": alone, "with_sockets_per_minute": with_sockets}
    if socket_queries is not None:
        out["socket_queries_per_socket_per_minute"] = round(socket_queries * 60 / seconds / sockets, 2)
    return out


def make_library(root: Path, movies: int, ffmpeg: str | None):
    from PIL import Image, ImageDraw, ImageFilter
    rnd = random.Random(41)
    pics = root / "_pics"
    pics.mkdir(parents=True)

    def picture(path, w, h, seed):
        r = random.Random(seed)
        img = Image.new("RGB", (w // 4, h // 4))
        d = ImageDraw.Draw(img)
        for y in range(h // 4):
            c = tuple(int(40 + 160 * (y / (h / 4)) * r.random()) for _ in range(3))
            d.line([(0, y), (w // 4, y)], fill=c)
        for _ in range(40):
            x, y = r.randrange(w // 4), r.randrange(h // 4)
            s = r.randrange(5, w // 10)
            (d.ellipse if r.random() < .5 else d.rectangle)([x, y, x + s, y + s], fill=tuple(r.randrange(256) for _ in range(3)))
        img = img.resize((w, h), Image.BICUBIC).filter(ImageFilter.GaussianBlur(1.2))
        noise = Image.effect_noise((w, h), 18).convert("RGB")
        img = Image.blend(img, noise, 0.12)
        img.save(path, quality=90)

    for i in range(8):
        picture(pics / f"poster{i}.jpg", 1000, 1500, i)
        picture(pics / f"backdrop{i}.jpg", 3840, 2160, 100 + i)
    video = pics / "clip.mkv"
    if ffmpeg:
        subprocess.run([ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=2",
                        "-c:v", "libx264", "-preset", "ultrafast", str(video)], check=True)
    else:
        video.write_bytes(b"\x1a\x45\xdf\xa3" + b"\0" * 1024)
    media = root / "Filmy"
    words = ["Lis", "Las", "Noc", "Zima", "Mgła", "Świt", "Rzeka", "Góry", "Kadr", "Szron", "Wiatr", "Ogień"]
    for n in range(movies):
        title = f"{rnd.choice(words)} {rnd.choice(words)} {n}"
        folder = media / f"{title} ({1960 + n % 60})"
        folder.mkdir(parents=True)
        os.link(video, folder / f"{title} ({1960 + n % 60}).mkv")
        os.link(pics / f"poster{n % 8}.jpg", folder / "poster.jpg")
        os.link(pics / f"backdrop{n % 8}.jpg", folder / "backdrop.jpg")
    return media


def run_self_contained(args):
    db_name = f"lisek_perf_{uuid.uuid4().hex[:8]}"
    admin = urllib.parse.urlsplit(args.database_url)
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {db_name}"], check=True)
    if args.pg_log:
        # Every statement of this database in the PostgreSQL log (superuser only).
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"ALTER DATABASE {db_name} SET log_statement = 'all'"], check=True)
    db_url = urllib.parse.urlunsplit(admin._replace(path="/" + db_name))
    results = {"mode": "self-contained", "movies": args.movies}
    procs = []
    provider = None
    try:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            media = make_library(root, args.movies, args.ffmpeg)
            env = os.environ.copy()
            port = free_port()
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off",
                        "RUST_LOG": env.get("RUST_LOG", "warn"),
                        # The one-time hardware survey would add its test encodes to the numbers.
                        "LISEK_HW_AUTODETECT": env.get("LISEK_HW_AUTODETECT", "0")})
            if args.ffmpeg:
                env["LISEK_FFMPEG"] = args.ffmpeg
            if args.provider_delay_ms:
                SlowProvider.delay = args.provider_delay_ms / 1000
                provider = ThreadingHTTPServer(("127.0.0.1", 0), SlowProvider)
                threading.Thread(target=provider.serve_forever, daemon=True).start()
                env["LISEK_PROVIDER_URL_TMDB"] = f"http://127.0.0.1:{provider.server_port}"
            c = Client(f"http://127.0.0.1:{port}")

            def start():
                t0 = time.perf_counter()
                p = subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "a"), stderr=subprocess.STDOUT)
                procs.append(p)
                while True:
                    try:
                        if c.request("/api/health", timeout=2)[0] == 200:
                            return p, time.perf_counter() - t0
                    except OSError:
                        pass
                    if p.poll() is not None:
                        raise SystemExit("server exited: " + (root / "server.log").read_text()[-2000:])
                    time.sleep(0.02)

            server, _ = start()
            password = uuid.uuid4().hex
            c.json("/api/setup/finish", "POST", {"database": {"host": admin.hostname, "port": admin.port or 5432, "database": db_name,
                   "username": urllib.parse.unquote(admin.username or ""), "password": urllib.parse.unquote(admin.password or "")},
                   "admin_username": "lemon", "admin_password": password, "ui_language": "pl"})
            c.token = c.json("/api/auth/login", "POST", {"username": "lemon", "password": password})["token"]
            if args.provider_delay_ms:
                # Only the local stand-in for TMDB (no other provider reaches the internet).
                c.json("/api/admin/providers/tmdb/key", "PUT", {"api_key": "perf-test-key"})
                subprocess.run([args.psql, db_url, "-XqAt", "-c", "UPDATE provider_config SET enabled = (provider_key = 'tmdb')"], check=True)
            # Restart: the start time of a configured server (migrations already applied).
            server.terminate()
            server.wait(20)
            server, started = start()
            results["start_seconds"] = round(started, 2)
            c.token = c.json("/api/auth/login", "POST", {"username": "lemon", "password": password})["token"]
            lib = c.json("/api/admin/libraries", "POST", {"name": "Filmy", "library_type": "movies", "root_paths": [str(media)],
                                                         "save_metadata_in_media_folder": False})
            t0 = time.perf_counter()
            job = c.json(f"/api/admin/libraries/{lib['id']}/scan", "POST", {})
            while job["status"] not in ("completed", "failed"):
                time.sleep(0.05)
                job = c.json(f"/api/admin/scan-jobs/{job['id']}")
            results["scan"] = {"seconds": round(time.perf_counter() - t0, 2), "status": job["status"],
                               "movies": job.get("movies_found"), "provider_calls": SlowProvider.calls,
                               "provider_delay_ms": args.provider_delay_ms}
            web_url = None
            if args.web:
                wport = free_port()
                wenv = os.environ.copy()
                wenv.update({"LISEK_API_URL": c.base, "PORT": str(wport), "HOST": "127.0.0.1"})
                procs.append(subprocess.Popen([args.node, "server.js"], cwd=args.web, env=wenv,
                                              stdout=open(root / "web.log", "w"), stderr=subprocess.STDOUT))
                web_url = f"http://127.0.0.1:{wport}"
                for _ in range(300):
                    try:
                        urllib.request.urlopen(web_url + "/healthz", timeout=2)
                        break
                    except OSError:
                        time.sleep(0.1)
            def db_transactions():
                r = subprocess.run([args.psql, args.database_url, "-XqAt", "-c",
                                    f"SELECT xact_commit + xact_rollback FROM pg_stat_database WHERE datname = '{db_name}'"],
                                   capture_output=True, text=True)
                return int(r.stdout.strip() or 0)

            if args.idle:
                # Background database work of the server alone (no client), for comparison.
                time.sleep(5)
                tx0 = db_transactions()
                time.sleep(args.idle)
                results["server_alone_db_transactions_per_minute"] = round((db_transactions() - tx0) * 60 / args.idle, 1)
            results.update(measure(c, lib["id"], server.pid, web_url, args.idle, db_transactions))
            if args.idle:
                results["notification_sockets"] = socket_cost(args.node, c.base, c.token, db_transactions, args.idle, pg_log=args.pg_log)
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            with contextlib.suppress(Exception):
                p.wait(10)
        if provider:
            provider.shutdown()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {db_name} WITH (FORCE)"], check=False)
    return results


def measure(c: Client, library_id: str, pid, web_url, idle, db_transactions=None):
    status, raw, _, _ = c.request("/api/client/hello")
    hello = json.loads(raw) if status == 200 else {}
    out = {"server_version": hello.get("version"), "features": hello.get("features")}
    listing = c.json(f"/api/libraries/{library_id}/items?page_size=200")
    items = [x["id"] for x in listing.get("items", listing if isinstance(listing, list) else [])]
    out["library_items"] = measure_json(c, f"/api/libraries/{library_id}/items?page_size=200")
    out["home"] = measure_json(c, "/api/home")
    out["images"] = measure_images(c, items, hello, pid)
    if web_url:
        out["browser"] = measure_browser(web_url, c.token, library_id, idle, db_transactions)
    return out


def table(results):
    rows = []

    def walk(prefix, v):
        if isinstance(v, dict):
            for k, x in v.items():
                walk(f"{prefix}.{k}" if prefix else k, x)
        elif not isinstance(v, list) or len(v) < 8:
            rows.append((prefix, v))
    walk("", results)
    width = max(len(k) for k, _ in rows)
    return "\n".join(f"{k.ljust(width)}  {v}" for k, v in rows)


def compare(a, b):
    ra, rb = dict(), dict()

    def flat(prefix, v, into):
        if isinstance(v, dict):
            for k, x in v.items():
                flat(f"{prefix}.{k}" if prefix else k, x, into)
        elif isinstance(v, (int, float)) and not isinstance(v, bool):
            into[prefix] = v
    flat("", a, ra)
    flat("", b, rb)
    print("| Pomiar | Przed | Po | Zmiana |\n|---|---|---|---|")
    for k in sorted(set(ra) | set(rb)):
        x, y = ra.get(k), rb.get(k)
        ch = f"{(y - x) / x * 100:+.0f}%" if isinstance(x, (int, float)) and isinstance(y, (int, float)) and x else ""
        print(f"| {k} | {x if x is not None else '–'} | {y if y is not None else '–'} | {ch} |")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--base")
    ap.add_argument("--username")
    ap.add_argument("--password")
    ap.add_argument("--library")
    ap.add_argument("--pid", type=int)
    ap.add_argument("--web-url")
    ap.add_argument("--server")
    ap.add_argument("--database-url")
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--ffmpeg")
    ap.add_argument("--node", default="node")
    ap.add_argument("--web", help="LisekMovie-Frontend folder with a build (self-contained mode)")
    ap.add_argument("--movies", type=int, default=120)
    ap.add_argument("--provider-delay-ms", type=int, default=0)
    ap.add_argument("--idle", type=int, default=60, help="seconds an idle tab is watched (0: skip)")
    ap.add_argument("--pg-log", help="the PostgreSQL log file (self-contained mode, superuser): counts the notification sockets' queries")
    ap.add_argument("--out")
    ap.add_argument("--compare", nargs=2, metavar=("BEFORE", "AFTER"))
    args = ap.parse_args()
    if args.compare:
        compare(json.loads(Path(args.compare[0]).read_text()), json.loads(Path(args.compare[1]).read_text()))
        return
    if args.server:
        results = run_self_contained(args)
    else:
        if not (args.base and args.username and args.password):
            ap.error("--base, --username and --password (or --server and --database-url)")
        c = Client(args.base)
        c.token = c.json("/api/auth/login", "POST", {"username": args.username, "password": args.password})["token"]
        library = args.library or c.json("/api/libraries")[0]["id"]
        results = {"mode": "existing", **measure(c, library, args.pid, args.web_url, args.idle)}
    print(table(results))
    if args.out:
        Path(args.out).write_text(json.dumps(results, indent=2, ensure_ascii=False))
        print(f"\nzapisano: {args.out}", file=sys.stderr)


if __name__ == "__main__":
    main()
