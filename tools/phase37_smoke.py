#!/usr/bin/env python3
"""Faza 37: sign-in, sessions and devices over HTTP, end to end.

Starts lisek-server on a throw-away database, then checks:

  * hello: `/api/client/hello` without a session (server id, API version,
    features, the caller's version verdict), `/api/system/info`, the
    `X-Lisek-Api-Version` header, JSON bodies on empty errors;
  * an OLD client (only `{username, password}`, no headers): a 30-day token,
    works on JSON and `?token=` images, listed as an unknown device;
  * an old app that only fills the `Authorization` fields (Client, Device,
    DeviceId, Version): named from them;
  * a NEW client (X-Lisek-* headers, `refresh: true`): 1 h token + refresh
    token, refresh rotates, presenting the spent refresh token again ends
    the session (reuse detection);
  * device code (RFC 8628): start, pending, wrong code guesses limited,
    lookup shows the app, approve, the TV gets its tokens once;
  * devices: a user sees only their own, renames, signs out one session
    (the token stops working at once) and "all others"; the admin sees
    everyone's devices, blocks a device (its sign-in is refused) and reads
    the sign-in log (with the failures) and its CSV;
  * brute force: repeated wrong passwords give 429 with `retry_after`,
    without telling whether the account exists;
  * the web panel's session cookie opens images, never JSON;
  * media token: `?token=m1.…` opens an image, not JSON.

Usage: phase37_smoke.py --server target/debug/lisek-server --database-url postgres://…/postgres
"""
import argparse, json, os, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from phase31_browser_probe import free_port  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    args = ap.parse_args()

    database = "lisek_p37_" + uuid.uuid4().hex[:12]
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
        with tempfile.TemporaryDirectory(prefix="lisek-p37-") as tmp:
            root = Path(tmp)
            (root / "movies").mkdir()
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off"})
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))

            def request(path, method="GET", data=None, token=None, headers=None, auth=None):
                h = dict(headers or {})
                if auth is not None:
                    h["Authorization"] = auth
                elif token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(base + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
                try:
                    r = urllib.request.urlopen(req, timeout=60)
                except urllib.error.HTTPError as e:
                    r = e
                body = r.read()
                try:
                    parsed = json.loads(body) if body else None
                except ValueError:
                    parsed = None
                return r.status, parsed, r.headers

            def ok_json(path, method="GET", data=None, token=None, headers=None):
                status, body, _ = request(path, method, data, token, headers)
                assert status in (200, 201, 202, 204), (path, status, body)
                return body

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

            # --- hello -------------------------------------------------------------
            status, hello, h = request("/api/client/hello", headers={"X-Lisek-Client": "LisekMovie Android TV", "X-Lisek-Client-Version": "0.4.0", "X-Lisek-Platform": "androidtv"})
            check("hello: public, says it is Lisek", status == 200 and hello.get("product") == "lisek-server" and hello.get("server_id"), hello)
            check("hello: API version and features", isinstance(hello.get("api_version"), int) and "device_code" in hello.get("features", []) and "refresh_tokens" in hello.get("features", []), hello.get("features"))
            check("hello: sees the caller as Android TV", hello.get("client", {}).get("app") == "androidtv", hello.get("client"))
            check("hello: X-Lisek-Api-Version header", h.get("X-Lisek-Api-Version") is not None, dict(h))
            status, info, _ = request("/api/system/info")
            check("system/info answers (desktop proposal P1-1)", status == 200 and info.get("server_id") == hello.get("server_id"), info)
            status, body, h = request("/api/no-such-endpoint")
            check("errors: unknown path is JSON not_found", status == 404 and body and body.get("error_code") == "not_found", [status, body])

            # --- old client --------------------------------------------------------
            status, old, _ = request("/api/auth/login", "POST", {"username": "lemon", "password": password})
            check("old client: plain login works", status == 200 and old.get("token") and "refresh_token" not in old, old and list(old))
            check("old client: token works on JSON", request("/api/auth/me", token=old["token"])[0] == 200)
            exp = psql(f"SELECT round(extract(epoch FROM expires_at - now()) / 86400) FROM sessions ORDER BY created_at DESC LIMIT 1")
            check("old client: 30-day session", exp in ("30", "29"), exp)

            # Old app that only fills the Authorization header fields (Android 0.4.0 style).
            legacy_auth = 'LisekMovie Client="LisekMovie Android", Device="Shield TV", DeviceId="dev-legacy-1", Version="0.4.0"'
            status, legacy, _ = request("/api/auth/login", "POST", {"username": "lemon", "password": password, "client": "LisekMovie Android", "device": "Shield TV", "device_id": "dev-legacy-1", "client_version": "0.4.0"}, auth=legacy_auth)
            check("legacy fields: login works", status == 200, status)

            # --- new client --------------------------------------------------------
            new_headers = {"X-Lisek-Client": "LisekMovie Desktop", "X-Lisek-Client-Version": "0.5.0", "X-Lisek-Platform": "windows",
                           "X-Lisek-OS-Version": "11", "X-Lisek-Arch": "x64", "X-Lisek-Device-Id": "3f2c8a7e-1111-4c4c-9a9a-0123456789ab"}
            status, new, _ = request("/api/auth/login", "POST", {"username": "lemon", "password": password, "refresh": True, "device": "Biuro <script>alert(1)</script>\u0007\u001b[31m" + "x" * 300}, headers=new_headers)
            check("new client: access + refresh token", status == 200 and new.get("refresh_token") and new.get("expires_in") == 3600, new and {k: v for k, v in new.items() if "token" not in k})
            check("new client: access token works", request("/api/auth/me", token=new["token"])[0] == 200)
            status, rotated, _ = request("/api/auth/refresh", "POST", {"refresh_token": new["refresh_token"]}, headers=new_headers)
            check("refresh: rotates", status == 200 and rotated["refresh_token"] != new["refresh_token"] and rotated["token"] != new["token"], status)
            check("refresh: new access token works", request("/api/auth/me", token=rotated["token"])[0] == 200)
            status, reused, _ = request("/api/auth/refresh", "POST", {"refresh_token": new["refresh_token"]})
            check("refresh: reuse is detected", status == 401 and reused.get("error_code") == "refresh_token_reused", [status, reused])
            check("refresh: reuse ended the session", request("/api/auth/me", token=rotated["token"])[0] == 401 and request("/api/auth/refresh", "POST", {"refresh_token": rotated["refresh_token"]})[0] == 401)

            # --- device listing (sanitised names, unknown device) ---------------------
            devices = ok_json("/api/auth/devices", token=old["token"])
            names = {d["name"] or d["reported_name"] or "": d for d in devices["devices"]}
            apps = sorted(d["app"] for d in devices["devices"])
            check("devices: old client is an unknown device, legacy one is Android", "unknown" in apps and any(d["app"] in ("android", "androidtv") for d in devices["devices"]), apps)
            raw = json.dumps(devices)
            check("devices: names sanitised (no control characters)", "\\u0007" not in raw and "\\u001b" not in raw and "Biuro" in raw and "x" * 200 not in raw, [d.get("reported_name") for d in devices["devices"]])
            desktop = [d for d in devices["devices"] if d["app"] == "desktop"]
            check("devices: desktop with platform, version and architecture", desktop and desktop[0]["platform"] == "windows" and desktop[0]["arch"] == "x64" and desktop[0]["app_version"] == "0.5.0", desktop[:1])
            check("devices: the current one is marked", devices.get("current_session") is not None)

            # --- device code ----------------------------------------------------------
            tv_headers = {"X-Lisek-Client": "LisekMovie Android TV", "X-Lisek-Client-Version": "0.5.0", "X-Lisek-Platform": "androidtv", "X-Lisek-Device-Id": "8d8c7a7e-2222-4c4c-9a9a-0123456789ab", "X-Lisek-Device-Name": "Salon - Shield TV"}
            start = ok_json("/api/auth/device/start", "POST", {}, headers=tv_headers)
            check("device code: start gives a code and a link", len(start["user_code"].replace("-", "")) == 8 and "/link" in start["verification_uri"] and start["interval"] >= 1, {k: v for k, v in start.items() if k != "device_code"})
            status, pending, _ = request("/api/auth/device/token", "POST", {"device_code": start["device_code"]})
            check("device code: pending before approval", status == 400 and pending["error_code"] == "authorization_pending", pending)
            status, slow, _ = request("/api/auth/device/token", "POST", {"device_code": start["device_code"]})
            check("device code: polling too fast slows down", status == 400 and slow["error_code"] == "slow_down", slow)
            status, wrong, _ = request("/api/auth/device/lookup?code=AAAA-AAAA", token=old["token"])
            check("device code: a wrong code is not found", status == 404, [status, wrong])
            looked = ok_json(f"/api/auth/device/lookup?code={urllib.parse.quote(start['user_code'].lower())}", token=old["token"])
            check("device code: lookup names the app (any case)", looked.get("app") == "androidtv" and "Shield" in json.dumps(looked), looked)
            check("device code: approve", request("/api/auth/device/approve", "POST", {"code": start["user_code"], "approve": True}, token=old["token"])[0] == 204)
            # `slow_down` above added 5 s to the interval (RFC 8628 §3.5).
            time.sleep(start["interval"] + 6.5)
            status, tv, _ = request("/api/auth/device/token", "POST", {"device_code": start["device_code"]}, headers=tv_headers)
            check("device code: the TV gets its tokens", status == 200 and tv.get("token") and tv.get("refresh_token"), status)
            time.sleep(start["interval"] + 6.5)
            status, again, _ = request("/api/auth/device/token", "POST", {"device_code": start["device_code"]})
            check("device code: single use", status == 400 and again["error_code"] == "expired_token", [status, again])
            guesses = [request(f"/api/auth/device/lookup?code=XXXX-XXX{i % 10}", token=old["token"])[0] for i in range(40)]
            check("device code: guessing is limited", 429 in guesses, guesses[-5:])

            # --- remote sign-out --------------------------------------------------------
            devices = ok_json("/api/auth/devices", token=old["token"])
            tv_device = next(d for d in devices["devices"] if d["app"] == "androidtv")
            check("rename a device", request(f"/api/auth/devices/{tv_device['id']}", "PUT", {"name": "Telewizor w salonie"}, token=old["token"])[0] in (200, 204))
            session = tv_device["sessions"][0]["id"]
            check("sign out one session", request(f"/api/auth/sessions/{session}", "DELETE", token=old["token"])[0] == 200)
            status, gone, _ = request("/api/auth/me", token=tv["token"])
            check("signed-out session stops at once", status == 401 and gone.get("error_code") in ("invalid_token", "session_revoked"), [status, gone])

            # A normal user sees only their own devices; the admin sees everyone's.
            created = ok_json("/api/admin/users", "POST", {"username": "bartek", "password": "Haslo-" + password}, old["token"])
            psql("UPDATE users SET must_change_password = false")
            bartek = ok_json("/api/auth/login", "POST", {"username": "bartek", "password": "Haslo-" + password}, headers={"X-Lisek-Client": "LisekMovie iOS", "X-Lisek-Platform": "ios", "X-Lisek-Client-Version": "0.1.0"})
            mine = ok_json("/api/auth/devices", token=bartek["token"])
            check("user sees only own devices", len(mine["devices"]) == 1 and mine["devices"][0]["app"] == "ios", [d["app"] for d in mine["devices"]])
            check("user cannot sign out someone else's session", request(f"/api/auth/sessions/{devices['current_session']}", "DELETE", token=bartek["token"])[0] == 404)
            check("user cannot read admin devices", request(f"/api/admin/users/{created['user']['id']}/devices", token=bartek["token"])[0] == 403)
            admin_view = ok_json(f"/api/admin/users/{created['user']['id']}/devices", token=old["token"])
            check("admin sees the user's devices and sign-ins", admin_view["devices"][0]["app"] == "ios" and admin_view["logins"], len(admin_view["logins"]))
            ios_device = admin_view["devices"][0]["id"]
            check("admin blocks a device", request(f"/api/admin/devices/{ios_device}/blocked", "PUT", {"blocked": True}, token=old["token"])[0] in (200, 204))
            check("blocked device: its session ends", request("/api/auth/me", token=bartek["token"])[0] in (401, 403))
            status, refused, _ = request("/api/auth/login", "POST", {"username": "bartek", "password": "Haslo-" + password}, headers={"X-Lisek-Client": "LisekMovie iOS", "X-Lisek-Platform": "ios"})
            # A blocked device is recognised by its id; this iOS login has none, so it would be a new device.
            check("blocked device: sign-in without its id is a new device (allowed or refused, never a crash)", status in (200, 403), status)

            # "Sign out all others" keeps the current session.
            out = ok_json("/api/auth/sessions/revoke-others", "POST", {}, token=old["token"])
            check("sign out all others", out["sessions"] >= 1 and request("/api/auth/me", token=old["token"])[0] == 200 and request("/api/auth/me", token=legacy["token"])[0] == 401, out)

            # --- brute force ----------------------------------------------------------------
            answers = [request("/api/auth/login", "POST", {"username": "lemon", "password": "zle"}, headers={"X-Lisek-Client": "probe"}) for _ in range(12)]
            last = answers[-1]
            check("brute force: 429 with retry_after", last[0] == 429 and last[1].get("retry_after") and last[2].get("Retry-After"), [a[0] for a in answers])
            check("brute force: Polish message (message_pl)", "spróbuj" in (last[1].get("message_pl") or "").lower(), last[1])
            status, ghost, _ = request("/api/auth/login", "POST", {"username": "nie-ma-takiego", "password": "zle"})
            check("no account enumeration (same answer for a missing account)", status in (401, 429) and ghost.get("error_code") in ("invalid_credentials", "too_many_attempts"), [status, ghost])
            logins = ok_json("/api/admin/logins?result=failure", token=old["token"])
            check("sign-in log: failures recorded with a reason", len(logins["logins"]) >= 10 and all(not row["success"] and row["reason"] for row in logins["logins"]), len(logins["logins"]))
            check("sign-in log: no passwords or tokens stored", password not in psql("SELECT coalesce(string_agg(row_to_json(l)::text, ''), '') FROM login_events l") and old["token"] not in psql("SELECT coalesce(string_agg(row_to_json(s)::text, ''), '') FROM sessions s"))
            req = urllib.request.Request(base + "/api/admin/logins?format=csv", headers={"Authorization": f'LisekMovie Token="{old["token"]}"'})
            r = urllib.request.urlopen(req)
            check("sign-in log: CSV export", r.status == 200 and "text/csv" in r.headers.get("Content-Type", "") and b"," in r.read().splitlines()[0])

            # --- images: cookie, old ?token=, media token ------------------------------------
            item = psql(f"INSERT INTO libraries (name, library_type, root_paths) VALUES ('Filmy', 'movies', ARRAY['{root / 'movies'}']) RETURNING id")
            movie = psql(f"INSERT INTO media_items (library_id, item_type, title, file_path) VALUES ('{item}', 'movie', 'Alfa', '/m/a.mkv') RETURNING id")
            def image(query="", headers=None):
                return request(f"/api/media/{movie}/poster{query}", headers=headers)[0]
            check("images: no session is 401", image() == 401)
            check("images: old ?token= still works (not 401)", image(f"?token={old['token']}") != 401)
            check("images: the web session cookie works", image(headers={"Cookie": f"lisek_session={old['token']}"}) != 401)
            check("JSON: the cookie alone is not a session", request("/api/auth/me", headers={"Cookie": f"lisek_session={old['token']}"})[0] == 401)
            media = ok_json("/api/auth/media-token", "POST", {}, token=old["token"])
            check("media token: opens images", image(f"?token={media['media_token']}") != 401, {k: v for k, v in media.items() if k != "media_token"})
            check("media token: not a session for JSON", request("/api/auth/me", token=media["media_token"])[0] == 401)
    except Exception as error:  # noqa: BLE001 — report what ran, then fail
        import traceback
        check("no exception", False, traceback.format_exc()[-1500:])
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
