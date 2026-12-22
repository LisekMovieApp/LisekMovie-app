"""Faza 48/49: nobody can lock other people out of signing in (SEC-001).

On a test instance (fresh database). The caller's address is what the web
app (`server.js`, here: loopback) passes on in `X-Forwarded-For`:
 1. ten wrong passwords for `bob` from the attacker's address: the attacker
    gets 429 with `retry_after`, bob signs in from his own address;
 2. from the attacker's address (50 failures over many names) everything is
    refused, other addresses are not affected;
 3. with LISEK_PROXY_SECRET set, a forged `X-Forwarded-For` without the
    secret does not change the caller's bucket;
 4. a lock survives a restart of the server.

Exit code 1 when any expectation fails.
Usage: python tools/audit/lockout_check.py --server PATH --database-url URL
"""
import argparse, json, os, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from perf_server import free_port  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    args = ap.parse_args()
    database = "lisek_lock_" + uuid.uuid4().hex[:10]
    admin_url = urllib.parse.urlsplit(args.database_url)
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    server = None
    result = {}
    try:
        with tempfile.TemporaryDirectory() as tmp:
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": tmp + "/c", "LISEK_DISCOVERY": "off", "LISEK_HW_AUTODETECT": "0"})

            def start(**extra):
                nonlocal server
                if server:
                    server.terminate()
                    server.wait(15)
                server = subprocess.Popen([args.server], cwd=tmp, env={**env, **extra}, stdout=open(tmp + "/log", "a"), stderr=subprocess.STDOUT)
                for _ in range(300):
                    try:
                        if call("/api/health")[0] == 200:
                            return
                    except OSError:
                        time.sleep(0.1)

            def call(path, body=None, token=None, headers=None):
                h = {"Content-Type": "application/json", **(headers or {})}
                if token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                req = urllib.request.Request(base + path, data=json.dumps(body).encode() if body is not None else None, headers=h, method="POST" if body is not None else "GET")
                try:
                    r = urllib.request.urlopen(req, timeout=30)
                    return r.status, json.loads(r.read() or b"null")
                except urllib.error.HTTPError as e:
                    return e.code, json.loads(e.read() or b"null")

            start()
            pw = "Audit-" + uuid.uuid4().hex
            call("/api/setup/finish", {"database": {"host": admin_url.hostname, "port": admin_url.port or 5432, "database": database,
                 "username": urllib.parse.unquote(admin_url.username or ""), "password": urllib.parse.unquote(admin_url.password or "")},
                 "admin_username": "admin", "admin_password": pw, "ui_language": "pl"})
            admin = call("/api/auth/login", {"username": "admin", "password": pw})[1]["token"]
            call("/api/admin/users", {"username": "bob", "password": pw}, admin)
            call("/api/admin/users", {"username": "eve", "password": pw}, admin)
            subprocess.run([args.psql, urllib.parse.urlunsplit(admin_url._replace(path="/" + database)), "-XqAt", "-c", "UPDATE users SET must_change_password=false"], check=True)
            def login(name, password, address, **more):
                s, b = call("/api/auth/login", {"username": name, "password": password}, headers={"X-Forwarded-For": address, **more})
                return s, (b or {}).get("error_code"), (b or {}).get("retry_after")

            def expect(name, ok, seen):
                result[name] = {"ok": bool(ok), "seen": seen}

            ATTACKER, HOME = "203.0.113.9", "198.51.100.20"
            codes = [login("bob", "wrong", ATTACKER)[0] for _ in range(10)]
            attacker = login("bob", pw, ATTACKER)
            expect("1a_attacker_waits", codes == [401] * 10 and attacker[0] == 429 and attacker[1] == "too_many_attempts" and attacker[2], [codes, attacker])
            expect("1b_bob_signs_in_from_home", login("bob", pw, HOME)[0] == 200, "")
            codes = [login(f"name{i}", "wrong", ATTACKER)[0] for i in range(45)]
            expect("2a_attacker_address_blocked", codes[-1] == 429 and codes[:30] == [401] * 30, codes[-8:])
            seen = [login(n, pw, HOME)[0] for n in ("bob", "eve", "admin")]
            expect("2b_everybody_else_signs_in", seen == [200] * 3, seen)
            start()
            seen = login("bob", pw, ATTACKER)
            expect("4_locks_survive_a_restart", seen[0] == 429, seen)
            expect("4b_and_only_there", login("bob", pw, HOME)[0] == 200, "")
            start(LISEK_PROXY_SECRET="audit-proxy-secret")
            for _ in range(10):  # forged addresses, one bucket: the connection's own
                login("eve", "wrong", f"192.0.2.{_ + 1}")
            seen = login("eve", pw, "192.0.2.77")
            expect("3a_forged_addresses_share_a_bucket", seen[0] == 429, seen)
            seen = login("eve", pw, "192.0.2.77", **{"X-Lisek-Proxy-Secret": "audit-proxy-secret"})
            expect("3b_the_web_app_is_believed", seen[0] == 200, seen)
    finally:
        if server:
            server.terminate()
            server.wait(10)
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps(result, indent=1))
    return 0 if result and all(r["ok"] for r in result.values()) else 1


if __name__ == "__main__":
    sys.exit(main())
