"""Faza 48 (audit): list endpoints and their queries with 100 000 items.

Fresh database, rows written straight into PostgreSQL (60 000 films, 1 000
series with 40 episodes, 20 000 people, 200 000 sessions of history), no
files. Every GET operation without path parameters (and the main item pages)
is timed as an administrator, a user and a restricted user; `auto_explain`
records statements above 50 ms (needs a superuser database account).

Usage: python tools/audit/scale_check.py --server PATH --database-url URL --out DIR
"""
import argparse, json, os, re, statistics, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from perf_server import free_port  # noqa: E402

SEED = """
SET synchronous_commit = off;
INSERT INTO libraries (id, name, library_type, root_paths) VALUES
 ('00000000-0000-0000-0000-0000000000a1','Filmy','movies','{/nonexistent/f}'), ('00000000-0000-0000-0000-0000000000a2','Seriale','shows','{/nonexistent/s}');
INSERT INTO media_items (library_id, item_type, title, file_path, created_at, probed_at, duration_seconds, file_size, container, bitrate_kbps, metadata)
SELECT '00000000-0000-0000-0000-0000000000a1','movie', (ARRAY['Lis','Las','Noc','Zima','Świt','Rzeka','Góry','Kadr','Szron','Wiatr'])[1+n%10]||' '||(ARRAY['Biały','Czarny','Stary','Nowy','Cichy','Wielki','Mały'])[1+n%7]||' '||n,
 '/nonexistent/f/'||n||'.mkv', now()-n*interval '3 minutes', now(), 5400+n%3000, 4000000000+n, 'matroska', 6000,
 jsonb_build_object('year',1950+n%75,'age_rating',(ARRAY[7,12,16,18])[1+n%4],'provider_data',jsonb_build_object('overview',repeat('Opis filmu o lisie. ',15)||n,'genres',jsonb_build_array((ARRAY['Dramat','Komedia','Akcja','Horror','Animacja'])[1+n%5],(ARRAY['Familijny','Thriller','Przygodowy'])[1+n%3]),'rating',(n%100)/10.0))
FROM generate_series(1,60000) n;
INSERT INTO media_items (library_id, item_type, title, file_path, created_at, probed_at, duration_seconds, file_size, container, bitrate_kbps, metadata)
SELECT '00000000-0000-0000-0000-0000000000a2','episode','Serial '||s, '/nonexistent/s/'||s||'/'||e||'.mkv', now()-(s*40+e)*interval '4 minutes', now(), 2700, 1500000000+e, 'matroska', 4500,
 jsonb_build_object('season',1+(e-1)/10,'episode',1+(e-1)%10,'year',2000+s%25,'age_rating',(ARRAY[7,12,16,18])[1+s%4],'provider_data',jsonb_build_object('overview','Serial o lisie '||s,'genres',jsonb_build_array('Dramat'),'episode',jsonb_build_object('title','Odcinek '||e)))
FROM generate_series(1,1000) s, generate_series(1,40) e;
INSERT INTO people (name, tmdb_id) SELECT 'Osoba '||n, n FROM generate_series(1,20000) n;
INSERT INTO media_people (media_item_id, person_id, role, sort_order)
SELECT m.id, p.id, CASE WHEN k=0 THEN 'Director' ELSE 'Actor' END, k FROM (SELECT id, row_number() OVER () rn FROM media_items WHERE item_type='movie') m, generate_series(0,5) k, people p WHERE p.tmdb_id = 1+((m.rn*7+k*131)%20000) ON CONFLICT DO NOTHING;
INSERT INTO media_streams (media_item_id, stream_index, stream_type) SELECT id, k, (ARRAY['video','audio','subtitle'])[k+1] FROM media_items, generate_series(0,2) k;
INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, watched, favorite, updated_at)
SELECT u.id, m.id, CASE WHEN m.rn%5=0 THEN 600 ELSE 0 END, 5400, m.rn%5<>0, m.rn%50=0, now()-m.rn*interval '10 minutes' FROM users u, (SELECT id, row_number() OVER (ORDER BY id) rn FROM media_items) m WHERE m.rn <= 10000;
INSERT INTO playback_sessions (user_id, item_id, auth_token_hash, ticket_hash, started_at, last_heartbeat_at, ended_at, watched_seconds, duration_seconds, position_seconds, completed, platform, device_type, app)
SELECT u.id, m.id, 'x', 'h'||m.rn||u.username||r, now()-(m.rn+r*17)*interval '5 minutes', now()-(m.rn+r*17)*interval '5 minutes'+interval '1 hour', now()-(m.rn+r*17)*interval '5 minutes'+interval '1 hour', 3600, 5400, 3600, m.rn%2=0, 'windows','desktop','web'
FROM (SELECT id, username FROM users) u, (SELECT id, row_number() OVER (ORDER BY id) rn FROM media_items) m, generate_series(1,2) r WHERE m.rn <= 34000;
ANALYZE;
"""
# Faza 49: a gate. Generous: a shared CI machine is slower than a server.
MEDIAN_MS, FIRST_MS = 1_000, 8_000
SKIP = re.compile(r"/logs|/export|/backup|updates?/check|download|openapi|/providers/.*test")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--pg-log", help="PostgreSQL server log, for auto_explain plans")
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    db = "lisek_audit_" + uuid.uuid4().hex[:10]
    u = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(u._replace(path="/" + db))
    psql = lambda url, q: subprocess.run(["psql", url, "-XqAt", "-v", "ON_ERROR_STOP=1", "-f", "-"], input=q, check=True, capture_output=True, text=True).stdout.strip()
    psql(args.database_url, f"CREATE DATABASE {db};")
    server, failed = None, True
    try:
        with tempfile.TemporaryDirectory(prefix="lisek-scale-") as tmp:
            root = Path(tmp)
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = {k: v for k, v in os.environ.items() if k != "DATABASE_URL"}
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off", "LISEK_HW_AUTODETECT": "0"})

            def call(method, path, token=None, body=None):
                h = {"Authorization": f'LisekMovie Token="{token}"'} if token else {}
                if body is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(base + path, method=method, headers=h, data=json.dumps(body).encode() if body is not None else None)
                try:
                    with urllib.request.urlopen(req, timeout=60) as r:
                        return r.status, r.read()
                except urllib.error.HTTPError as e:
                    return e.code, e.read()
                except Exception as e:
                    return -1, str(e).encode()

            def start():
                nonlocal server
                server = subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "log", "a"), stderr=subprocess.STDOUT)
                for _ in range(300):
                    if call("GET", "/api/health")[0] == 200:
                        return
                    time.sleep(0.1)

            start()
            pw = "Audit-" + uuid.uuid4().hex
            js = lambda *a: json.loads(call(*a)[1])
            call("POST", "/api/setup/finish", None, {"database": {"host": u.hostname, "port": u.port or 5432, "database": db, "username": urllib.parse.unquote(u.username or ""), "password": urllib.parse.unquote(u.password or "")},
                                                     "admin_username": "admin", "admin_password": pw, "ui_language": "pl"})
            sign = lambda n: js("POST", "/api/auth/login", None, {"username": n, "password": pw, "device_id": n})["token"]
            admin = sign("admin")
            for n in ("user", "child"):
                call("POST", "/api/admin/users", admin, {"username": n, "password": pw})
            psql(db_url, "UPDATE users SET must_change_password = false;")
            server.terminate()
            server.wait(20)
            t0 = time.time()
            psql(db_url, SEED)
            seed_s = round(time.time() - t0, 1)
            psql(args.database_url, f"ALTER DATABASE {db} SET session_preload_libraries = 'auto_explain'; ALTER DATABASE {db} SET auto_explain.log_min_duration = 50; ALTER DATABASE {db} SET auto_explain.log_analyze = on; ALTER DATABASE {db} SET auto_explain.log_timing = off;")
            log0 = os.path.getsize(args.pg_log) if args.pg_log else 0
            t0 = time.time()
            start()
            boot = round(time.time() - t0, 1)
            child = psql(db_url, "SELECT id FROM users WHERE username='child';")
            r = call("PUT", f"/api/admin/users/{child}/restrictions", admin, {"libraries": None, "max_age_rating": 12, "block_unrated": True, "can_download": True})
            tokens = {"admin": admin, "user": sign("user"), "child": sign("child")}
            film = psql(db_url, "SELECT id FROM media_items WHERE item_type='movie' LIMIT 1;")
            ep = psql(db_url, "SELECT representative_item_id FROM series LIMIT 1;")
            person = psql(db_url, "SELECT id FROM people LIMIT 1;")
            spec = js("GET", "/api/openapi.json", admin)
            paths = [p for p, i in spec["paths"].items() if "get" in i and "{" not in p and "socket" not in p and not SKIP.search(p)]
            lib = "/api/libraries/00000000-0000-0000-0000-0000000000a"
            paths += [lib + "1/items", lib + "1/items?page=1190&page_size=50", lib + "2/items", f"/api/media/{film}", f"/api/media/{ep}/seasons", f"/api/media/{ep}/next", f"/api/people/{person}",
                      "/api/search?q=lis", "/api/search?q=a", "/api/search?q=" + urllib.parse.quote("świt biały 4")]
            rows = []
            for p in paths:
                for who, token in tokens.items():
                    if p.startswith("/api/admin") and who != "admin":
                        continue
                    ms, size, st = [], 0, 0
                    for _ in range(3):
                        t0 = time.perf_counter()
                        st, b = call("GET", p, token)
                        ms.append((time.perf_counter() - t0) * 1000)
                        size = len(b)
                    rows.append({"path": p, "as": who, "status": st, "first_ms": round(ms[0]), "median_ms": round(statistics.median(ms)), "bytes": size})
            rows.sort(key=lambda r: -r["median_ms"])
            rss = next(l for l in open(f"/proc/{server.pid}/status") if l.startswith("VmHWM")).split()[1]
            (out / "scale.json").write_text(json.dumps({"seed_seconds": seed_s, "start_seconds": boot, "restrict": r[0], "server_peak_rss_mb": int(rss) // 1024, "rows": rows}, indent=1, ensure_ascii=False))
            if args.pg_log:
                time.sleep(1)
                with open(args.pg_log, errors="replace") as f:
                    f.seek(log0)
                    (out / "plans.txt").write_text(f.read())
            print(json.dumps({"seed_s": seed_s, "boot_s": boot, "restrict": r[0], "paths": len(paths), "peak_rss_mb": int(rss) // 1024}))
            for row in rows[:45]:
                print(row["median_ms"], row["first_ms"], row["status"], row["as"], row["path"], row["bytes"])
            slow = [r for r in rows if r["median_ms"] > MEDIAN_MS or r["first_ms"] > FIRST_MS]
            broken = [r for r in rows if r["status"] < 0 or r["status"] >= 500]
            print("too slow:", slow, "broken:", broken)
            failed = bool(slow or broken)
            print("not 200:", sorted({(r["status"], r["path"]) for r in rows if r["status"] != 200}))
    finally:
        if server:
            server.kill()
            server.wait()
        subprocess.run(["psql", args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {db} WITH (FORCE)"])
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
