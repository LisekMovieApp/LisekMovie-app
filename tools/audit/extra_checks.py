"""Faza 48 (audit): session, abuse and SSRF checks on a test instance.

Fresh database and folders, loopback only. Measures: which sessions survive
a password change / a disabled account / a removed admin role; whether
parallel sign-ins get past the failure limit; the time of a wrong password
for an existing and a missing account; rows written by refused sign-ins;
whether unauthenticated sockets use up the notification places; whether the
artwork and Live TV downloads reach loopback addresses and local files.

Usage: python tools/audit/extra_checks.py --server PATH --database-url URL [--out FILE]
"""
import argparse, base64, concurrent.futures as cf, http.server, json, os, socket, statistics, subprocess, sys, tempfile, threading, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from perf_server import free_port  # noqa: E402

PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--ffmpeg", default="ffmpeg")
    ap.add_argument("--out")
    args = ap.parse_args()
    db = "lisek_audit_" + uuid.uuid4().hex[:10]
    u = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(u._replace(path="/" + db))
    run_sql = lambda url, sql: subprocess.run(["psql", url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    run_sql(args.database_url, f"CREATE DATABASE {db}")
    sql = lambda q: run_sql(db_url, q)
    out, server = {}, None
    hits = []

    class Internal(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            hits.append(self.path)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(PNG if "png" in self.path else b"#EXTM3U\n#EXTINF:-1,Internal\nhttp://127.0.0.1:1/x\n")

        def log_message(self, *a):
            pass

    internal = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Internal)
    threading.Thread(target=internal.serve_forever, daemon=True).start()
    try:
        with tempfile.TemporaryDirectory(prefix="lisek-extra-") as tmp:
            root = Path(tmp)
            films = root / "filmy"
            films.mkdir()
            subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=2", "-pix_fmt", "yuv420p", str(films / "Lis (2020).mp4")], check=True)
            os.utime(films / "Lis (2020).mp4", (time.time() - 600,) * 2)
            port, base = 0, ""

            def start():
                nonlocal server, port, base
                port = free_port()
                base = f"http://127.0.0.1:{port}"
                env = {k: v for k, v in os.environ.items() if k != "DATABASE_URL"}
                env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off", "LISEK_HW_AUTODETECT": "0", "LISEK_FFMPEG": args.ffmpeg})
                server = subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "log", "a"), stderr=subprocess.STDOUT)
                for _ in range(300):
                    if call("GET", "/api/health")[0] == 200:
                        return
                    time.sleep(0.1)

            def restart():  # clears the in-memory limits; the stored locks go too
                server.terminate()
                server.wait(15)
                sql("DELETE FROM login_lockouts") if sql("SELECT to_regclass('login_lockouts') IS NOT NULL") == "t" else None
                start()

            def call(method, path, token=None, body=None, timeout=60, address=None):
                h = {"Authorization": f'LisekMovie Token="{token}"'} if token else {}
                if address:
                    h["X-Forwarded-For"] = address  # as the web app passes it on
                if body is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(base + path, method=method, headers=h, data=json.dumps(body).encode() if body is not None else None)
                try:
                    with urllib.request.urlopen(req, timeout=timeout) as r:
                        return r.status, r.read()
                except urllib.error.HTTPError as e:
                    return e.code, e.read()
                except Exception as e:
                    return -1, str(e).encode()

            def js(*a, **k):
                s, b = call(*a, **k)
                assert 200 <= s < 300, (a[:2], s, b[:300])
                return json.loads(b) if b.strip() else None

            start()
            pw = "Audit-" + uuid.uuid4().hex
            js("POST", "/api/setup/finish", body={"database": {"host": u.hostname, "port": u.port or 5432, "database": db, "username": urllib.parse.unquote(u.username or ""), "password": urllib.parse.unquote(u.password or "")},
                                                  "admin_username": "admin", "admin_password": pw, "ui_language": "pl"})
            sign = lambda n, d, p=None: js("POST", "/api/auth/login", body={"username": n, "password": p or pw, "client": "web", "device": d, "device_id": d})["token"]
            admin = sign("admin", "a")
            for n in ("anna", "bob", "adm2"):
                js("POST", "/api/admin/users", admin, {"username": n, "password": pw})
            sql("UPDATE users SET must_change_password = false")
            sql("UPDATE users SET is_admin = true WHERE username = 'adm2'")

            # 1. what survives account changes
            me = lambda t: call("GET", "/api/auth/me", t)[0]
            t1, t2 = sign("anna", "x1"), sign("anna", "x2")
            media = js("POST", "/api/auth/media-token", t2)["media_token"]
            s, _ = call("POST", "/api/auth/password", t1, {"current_password": pw, "new_password": pw + "x"})
            out["password_change"] = {"status": s, "own_session": me(t1), "other_session": me(t2), "media_token_of_other": call("GET", f"/api/media/" + "00000000-0000-0000-0000-000000000000" + f"/poster?token={media}")[0]}
            t = sign("adm2", "z")
            before = call("GET", "/api/admin/users", t)[0]
            sql("UPDATE users SET is_admin = false WHERE username = 'adm2'")
            out["admin_role_removed"] = {"before": before, "after": call("GET", "/api/admin/users", t)[0]}
            t = sign("bob", "b")
            sql("UPDATE users SET disabled = true WHERE username = 'bob'")
            out["disabled_account"] = {"existing_session": me(t)}
            sql("UPDATE users SET disabled = false WHERE username = 'bob'")

            # 2. timing: existing or missing account
            restart()
            def timed(name):
                t0 = time.perf_counter()
                call("POST", "/api/auth/login", body={"username": name, "password": "wrong"})
                return (time.perf_counter() - t0) * 1000
            a, b = [], []
            for n in range(5):
                restart()
                for i in range(4):  # under the address limit; no stored failures, so no growing pause
                    for name, times in ((("bob", a), ("nobody-here", b)) if i % 2 else (("nobody-here", b), ("bob", a))):
                        sql("DELETE FROM login_lockouts")
                        times.append(timed(name))
            out["wrong_password_ms"] = {"existing": round(statistics.median(a)), "missing": round(statistics.median(b)), "samples": len(a)}

            # 3. parallel guesses against the limit of 10 per address
            restart()
            rss = lambda: int(next(l for l in open(f"/proc/{server.pid}/status") if l.startswith("VmRSS")).split()[1]) // 1024
            peak = [rss()]
            r0, stop = peak[0], threading.Event()
            def watch():
                while not stop.is_set():
                    peak.append(rss())
                    time.sleep(0.02)
            threading.Thread(target=watch, daemon=True).start()
            t0 = time.time()
            with cf.ThreadPoolExecutor(200) as ex:
                st = list(ex.map(lambda i: call("POST", "/api/auth/login", body={"username": "bob", "password": f"guess{i}"}, address="203.0.113.9")[0], range(200)))
            stop.set()
            out["200_parallel_guesses"] = {"evaluated_401": st.count(401), "refused_429": st.count(429), "other": [x for x in st if x not in (401, 429)][:5], "seconds": round(time.time() - t0, 1), "rss_mb_before": r0, "rss_mb_peak": max(peak)}

            restart()
            peak.append(rss()); r1, peak2 = rss(), [rss()]
            stop2 = threading.Event()
            def watch2():
                while not stop2.is_set():
                    peak2.append(rss())
                    time.sleep(0.02)
            threading.Thread(target=watch2, daemon=True).start()
            with cf.ThreadPoolExecutor(200) as ex:
                st = list(ex.map(lambda i: call("POST", "/api/auth/login", body={"username": f"n{i}", "password": "guess"}, address=f"198.51.100.{i}")[0], range(200)))
            stop2.set()
            out["200_parallel_guesses_from_200_addresses"] = {"evaluated_401": st.count(401), "refused_429": st.count(429), "rss_mb_before": r1, "rss_mb_peak": max(peak2)}

            # 4. refused sign-ins still write rows
            for _ in range(10):  # these are judged, and logged one by one
                call("POST", "/api/auth/login", body={"username": "bob" + "y" * 100, "password": "x"}, address="203.0.113.77")
            n0 = int(sql("SELECT count(*) FROM login_events"))
            t0 = time.time()
            with cf.ThreadPoolExecutor(16) as ex:
                st = list(ex.map(lambda i: call("POST", "/api/auth/login", body={"username": "bob" + "y" * 100, "password": "x"}, address="203.0.113.77")[0], range(500)))
            time.sleep(6)
            out["refused_signins_write_rows"] = {"requests": 500, "status_429": st.count(429), "new_rows": int(sql("SELECT count(*) FROM login_events")) - n0, "counted": int(sql("SELECT max(attempts) FROM login_events") or 0)}

            # 5. sockets that never sign in
            restart()
            def upgrade(address="203.0.113.9", origin="", path="/api/notifications/socket"):
                s = socket.create_connection(("127.0.0.1", port), timeout=10)
                s.sendall((f"GET {path} HTTP/1.1\r\nHost: x\r\nX-Forwarded-For: {address}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n" + (f"Origin: {origin}\r\n" if origin else "")
                           + "Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n").encode())
                head = b""
                while b"\r\n\r\n" not in head:
                    part = s.recv(1)
                    if not part:
                        break
                    head += part
                return s, head.split(b"\r\n")[0].decode()

            def signed_in(path, first):  # a masked text frame, then the server's answer
                s, status = upgrade("192.0.2.50", "http://x", path)
                if "101" in status:
                    data, mask = json.dumps(first).encode(), b"\1\2\3\4"
                    s.sendall(bytes([0x81, 0xFE]) + len(data).to_bytes(2, "big") + mask + bytes(c ^ mask[i % 4] for i, c in enumerate(data)))
                    s.settimeout(5)
                    status = s.recv(300)[2:].decode(errors="replace")
                s.close()
                return status

            token = sign("admin", "socket")
            socks = [upgrade() for _ in range(512)]
            extra = upgrade()
            out["512_anonymous_sockets"] = {"accepted": sum("101" in x[1] for x in socks), "a_signed_in_browser_meanwhile": signed_in("/api/notifications/socket", {"token": token}),
                                            "syncplay_meanwhile": signed_in("/api/syncplay/socket", {"token": token, "code": "NOPE"}), "foreign_origin": upgrade("192.0.2.51", "http://evil.example")[1]}
            for x in socks + [extra]:
                x[0].close()

            # 6. SSRF and local files (administrator)
            admin = sign("admin", "a2")
            lib = js("POST", "/api/admin/libraries", admin, {"name": "Filmy", "library_type": "movies", "root_paths": [str(films)], "save_metadata_in_media_folder": False})
            js("POST", f"/api/admin/libraries/{lib['id']}/scan", admin, {})
            for _ in range(100):
                item = sql("SELECT id FROM media_items LIMIT 1")
                if item:
                    break
                time.sleep(0.2)
            here = f"http://127.0.0.1:{internal.server_port}"
            spec = json.loads(call("GET", "/api/openapi.json", admin)[1])
            art = next(p for p in spec["paths"] if p.startswith("/api/admin/") and "artwork" in p and "{" in p)
            res = {}
            for p in [p for p in spec["paths"] if "artwork" in p and "admin" in p]:
                for m in spec["paths"][p]:
                    if m in ("put", "post"):
                        path = p
                        for name in [x[1:-1] for x in p.split("/") if x.startswith("{")]:
                            path = path.replace("{" + name + "}", item if name in ("id", "item_id") else "poster")
                        s, b = call(m.upper(), path, admin, {"url": here + "/secret.png"})
                        res[f"{m.upper()} {p}"] = [s, b[:120].decode(errors="replace")]
            out["artwork_from_loopback"] = {"answers": res, "internal_server_hits": [h for h in hits if "png" in h]}
            live = js("POST", "/api/admin/libraries", admin, {"name": "TV", "library_type": "live_tv", "root_paths": [], "m3u_url": here + "/list.m3u"})
            if live:
                r = {}
                (root / "private.txt").write_text("#EXTM3U\n#EXTINF:-1,SEKRET-Z-PLIKU\nhttp://127.0.0.1:1/x\n")
                for src in (here + "/list.m3u", str(root / "private.txt"), "/etc/passwd"):
                    s, _ = call("PUT", f"/api/admin/livetv/{live['id']}", admin, {"m3u_url": src, "xmltv_url": None})
                    s2, b2 = call("POST", f"/api/admin/livetv/{live['id']}/refresh", admin, {})
                    ch = call("GET", f"/api/admin/livetv/{live['id']}/channels", admin)[1].decode(errors="replace")
                    r[src.replace(str(root), "<tmp>").replace(here, "http://127.0.0.1:<port>")] = {"set": s, "refresh": s2, "channel_names": [c.get("name") for c in json.loads(ch)][:3], "last_error": json.loads(b2).get("last_error")}
                out["livetv_sources"] = r
    finally:
        if server:
            server.kill()
            server.wait()
        subprocess.run(["psql", args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {db} WITH (FORCE)"])
    text = json.dumps(out, indent=1, ensure_ascii=False)
    print(text)
    want = {
        "a password change ends every session": out.get("password_change", {}).get("other_session") == 401,
        "200 parallel guesses: at most 10 judged": out.get("200_parallel_guesses", {}).get("evaluated_401", 999) <= 10,
        "…within 150 MB": out["200_parallel_guesses"]["rss_mb_peak"] - out["200_parallel_guesses"]["rss_mb_before"] <= 150,
        "200 addresses at once: within 150 MB": out["200_parallel_guesses_from_200_addresses"]["rss_mb_peak"] - out["200_parallel_guesses_from_200_addresses"]["rss_mb_before"] <= 150,
        "500 refused sign-ins: a few rows": out["refused_signins_write_rows"]["new_rows"] <= 3 and out["refused_signins_write_rows"]["counted"] >= 400,
        "anonymous sockets keep nobody out": "ready" in out["512_anonymous_sockets"]["a_signed_in_browser_meanwhile"] and "room_not_found" in out["512_anonymous_sockets"]["syncplay_meanwhile"],
        "a foreign page gets no socket": "403" in out["512_anonymous_sockets"]["foreign_origin"],
        "artwork is not fetched from the server itself": bool(out["artwork_from_loopback"]["answers"])
        and all(a[0] == 400 for a in out["artwork_from_loopback"]["answers"].values())
        and not hits,
        "channel lists: no local address, no private file": len(out["livetv_sources"]) == 3
        and all(r["last_error"] and not r["channel_names"] for r in out["livetv_sources"].values()),
    }
    print(json.dumps(want, indent=1, ensure_ascii=False))
    if args.out:
        Path(args.out).write_text(text)
    return 0 if all(want.values()) else 1


if __name__ == "__main__":
    sys.exit(main())
