#!/usr/bin/env python3
"""Faza 52: the programs in examples/ run and read events correctly, against a
throw-away server and stand-ins for Telegram and Discord; the signature check
printed in the documentation works. Nothing leaves this machine; no real
service, no token.

    python tools/bot_example_check.py --server .../lisek-server \\
        --database-url postgres://user:pass@localhost/postgres --ffmpeg ffmpeg
"""
import argparse, hashlib, hmac, http.server, json, os, re, shutil, subprocess, sys, tempfile, threading, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402

EXAMPLES = Path(__file__).resolve().parent.parent / "examples"
GUIDE = Path(__file__).resolve().parent.parent / "docs" / "POWIADOMIENIA_ZEWNETRZNE.md"
HOSTILE = "@everyone <b>Lis</b> & [x](http://zlo.example)"


class Service(http.server.BaseHTTPRequestHandler):
    """Writes down what it gets; `answers` are given first, then 200."""

    got, answers = [], []

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        Service.got.append((self.path, dict(self.headers), body))
        status, answer = Service.answers.pop(0) if Service.answers else (200, {"ok": True})
        data = json.dumps(answer).encode()
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_):
        pass


def documented(language):
    """The signature check as docs/POWIADOMIENIA_ZEWNETRZNE.md prints it, asked
    about a genuine, a changed, an old and an unsigned message."""
    code = re.search(rf"<!-- check:{language} -->\n```\w+\n(.*?)```", GUIDE.read_text("utf-8"), re.S)[1]
    key, body, now = "lsw_klucz", '{"text":"Zażółć"}', int(time.time())
    sign = lambda at: "sha256=" + hmac.new(key.encode(), f"{at}.{body}".encode(), hashlib.sha256).hexdigest()
    questions = [(str(now), body, sign(now)), (str(now), body + " ", sign(now)), (str(now - 400), body, sign(now - 400)), (None, body, None)]
    if language == "python":
        names = {}
        exec(code, names)
        return [names["genuine"](key, at, text.encode(), signature) for at, text, signature in questions]
    ask = f"console.log(JSON.stringify({json.dumps(questions)}.map(([at, text, signature]) => genuine({json.dumps(key)}, at, Buffer.from(text), signature))))"
    return json.loads(subprocess.run([shutil.which("node"), "--input-type=module", "-e", code + ask], capture_output=True, check=True).stdout)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--ffmpeg", required=True)
    args = ap.parse_args()
    database = "lisek_bots_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(admin_url._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    failed, total = [], 0

    def check(name, ok, detail=None):
        nonlocal total
        total += 1
        if not ok:
            failed.append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:800]}"), flush=True)

    for language in ["python"] + ["node"] * bool(shutil.which("node")):
        check(f"the documented signature check works ({language})", documented(language) == [True, False, False, False])
    service = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Service)
    threading.Thread(target=service.serve_forever, daemon=True).start()
    fake = f"http://127.0.0.1:{service.server_port}"
    server = receiver = None
    try:
        with tempfile.TemporaryDirectory(prefix="lisek-bots-") as tmp:
            root = Path(tmp)
            films = root / "filmy"
            films.mkdir()

            def clip(title, poster=False):
                folder = films / f"{title} (2020)"
                folder.mkdir()
                subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=12:duration=2", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", str(folder / f"{title} (2020).mkv")], check=True)
                if poster:
                    subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "color=orange:size=600x900", "-frames:v", "1", str(folder / "poster.jpg")], check=True)
                old = time.time() - 600
                for f in folder.iterdir():
                    os.utime(f, (old, old))

            clip("Stary")
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off", "LISEK_HW_AUTODETECT": "0", "LISEK_FFMPEG": args.ffmpeg})
            server = subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT)

            def call(method, path, token=None, body=None, key=None):
                headers = {"Content-Type": "application/json"}
                if token:
                    headers["Authorization"] = f'LisekMovie Token="{token}"'
                if key:
                    headers["X-Lisek-Api-Key"] = key
                request = urllib.request.Request(base + path, method=method, headers=headers, data=None if body is None else json.dumps(body).encode())
                try:
                    with urllib.request.urlopen(request, timeout=30) as r:
                        data = r.read()
                        return r.status, json.loads(data) if data.strip() else None
                except urllib.error.HTTPError as e:
                    return e.code, json.loads(e.read() or b"{}")

            for _ in range(300):
                try:
                    if call("GET", "/api/health")[0] == 200:
                        break
                except OSError:
                    pass
                time.sleep(0.1)
            password = "Bots-" + uuid.uuid4().hex
            call("POST", "/api/setup/finish", body={"database": {"host": admin_url.hostname, "port": admin_url.port or 5432, "database": database, "username": urllib.parse.unquote(admin_url.username or ""),
                 "password": urllib.parse.unquote(admin_url.password or "")}, "admin_username": "admin", "admin_password": password, "ui_language": "pl"})
            admin = call("POST", "/api/auth/login", body={"username": "admin", "password": password, "client": "web", "device": "check", "device_id": "check"})[1]["token"]
            library = call("POST", "/api/admin/libraries", admin, {"name": "Filmy", "library_type": "movies", "root_paths": [str(films)], "save_metadata_in_media_folder": False})[1]["id"]

            def scan():
                job = call("POST", f"/api/admin/libraries/{library}/scan", admin, {})[1]
                for _ in range(300):
                    job = call("GET", f"/api/admin/scan-jobs/{job['id']}", admin)[1]
                    if job["status"] in ("completed", "failed"):
                        return job["status"]
                    time.sleep(0.2)
                return "still running"

            check("the first scan ends", scan() == "completed")
            settings = call("GET", "/api/admin/notify/settings", admin)[1]
            settings["events"]["window_seconds"] = 0
            settings["messages"]["allow_local"] = True
            check("events are put together at once (for this check)", call("PUT", "/api/admin/notify/settings", admin, settings)[0] == 200)
            key = call("POST", "/api/admin/api-keys", admin, {"name": "bot", "scopes": ["events:read", "media:recent"], "limits": {"rate_limit": None}})[1]["key"]

            token = "123456789:AAExampleExampleExampleExample"
            shared = {**os.environ, "LISEK_URL": base, "LISEK_KEY": key, "TELEGRAM_TOKEN": token, "TELEGRAM_CHAT": "-100123", "TELEGRAM_API": fake, "PYTHONDONTWRITEBYTECODE": "1"}

            def run(program, *options, more=None):
                r = subprocess.run([sys.executable, str(EXAMPLES / program), *options], cwd=root, env={**shared, **(more or {})}, capture_output=True, text=True, timeout=120)
                return r.returncode, r.stdout, r.stderr

            telegram = ("telegram_bot.py", "--once", "--state", str(root / "telegram.cursor"))
            discord = ("discord_bot.py", "--dry-run", "--once", "--state", str(root / "discord.cursor"))
            code, out, err = run(*telegram)
            check("Telegram: the first run only takes its place in the stream", code == 0 and out == "" and not Service.got and (root / "telegram.cursor").read_text().isdigit(), (code, out, err))
            check("Discord: the same", run(*discord)[0] == 0)

            clip("Lis i Pies", poster=True)
            check("the second scan ends", scan() == "completed")
            # A title nobody would name a folder: through the database, as a scan would write it.
            subprocess.run([args.psql, db_url, "-Xq", "-v", "t=" + HOSTILE], input="INSERT INTO media_items (library_id, item_type, title, file_path, metadata) SELECT id, 'movie', :'t', '/x.mkv', '{\"year\": 2021}' FROM libraries;", text=True, check=True)
            for _ in range(100):
                events = call("GET", "/api/bot/events?since_time=2020-01-01T00:00:00Z&types=media.added", key=key)[1]["events"]
                if len(events) == 2:
                    break
                time.sleep(0.2)
            check("two events: the film found by the scan and the other one", len(events) == 2, events)

            Service.answers = [(429, {"ok": False, "error_code": 429, "description": "Too Many Requests", "parameters": {"retry_after": 1}})]
            code, out, err = run(*telegram)
            got, Service.got = Service.got, []
            check("Telegram: waits when asked to, then both messages arrive", code == 0 and len(got) == 3 and out.count("sent ") == 2, (code, out, err, [g[0] for g in got]))
            texts = [g[2].decode("utf-8", "replace") for g in got]
            check("Telegram: the film goes with its poster", got and got[1][0].endswith("/sendPhoto") and b"\xff\xd8\xff" in got[1][2] and "Lis i Pies" in texts[1], texts[:1])
            check("Telegram: a title is escaped", "&lt;b&gt;Lis&lt;/b&gt; &amp;" in texts[2] and "<b>Lis</b>" not in texts[2], texts[2])
            code, out, _ = run(*telegram)
            check("Telegram: a restart sends nothing twice", code == 0 and out == "" and not Service.got, out)
            code, out, err = run(*discord)
            check("Discord: both events and the list of new titles", code == 0 and out.count("New film") == 2 and "- Lis i Pies (2020)" in out, (code, out, err))
            check("Discord: a title cannot use markdown", "\\[x\\](http" in out and "\\<b\\>" in out, out)

            code, out, err = run(*telegram, more={"LISEK_KEY": "lsk_zly"})
            check("a wrong key: said clearly, no token in the output", code != 0 and "invalid_api_key" in err and token not in out + err, err[-300:])
            Service.answers = [(400, {"ok": False, "description": "Bad Request: chat not found"})]
            code, out, err = run("telegram_bot.py", "--once", "--state", str(root / "other.cursor"), "--since", "2020-01-01T00:00:00Z")
            check("a refusal of Telegram: said clearly, no token in the output", code != 0 and "chat not found" in err and token not in out + err, err[-300:])
            Service.got.clear()
            code, out, err = run("telegram_bot.py", "--once", "--state", str(root / "other.cursor"), "--since", "2020-01-01T00:00:00Z")
            check("the event it failed on comes again", code == 0 and out.count("sent ") == 2, (out, err))

            # The receiver of webhooks: a real target of the server.
            port2 = free_port()
            target = call("POST", "/api/admin/notify/targets", admin, {"name": "Odbiorca", "service": "webhook", "language": "pl", "events": ["media.added"], "secret": {"url": f"http://127.0.0.1:{port2}/"}})[1]
            receiver = subprocess.Popen([sys.executable, str(EXAMPLES / "webhook_receiver.py"), "--port", str(port2)], env={**shared, "LISEK_SIGNING_KEY": target["signing_key"]}, stdout=subprocess.PIPE, text=True)
            check("the receiver listens", "listening" in receiver.stdout.readline())
            result = call("POST", f"/api/admin/notify/targets/{target['target']['id']}/test", admin)[1]
            check("a signed test message is accepted", result["ok"] and result["status"] == 204 and "wiadomość próbna" in receiver.stdout.readline().lower(), result)

            def forged(headers):
                try:
                    return urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:{port2}/", data=b"{}", headers=headers), timeout=5).status
                except urllib.error.HTTPError as e:
                    return e.code

            check("a message without a signature is refused", forged({}) == 401)
            check("so is one with a made-up signature", forged({"X-Lisek-Timestamp": str(int(time.time())), "X-Lisek-Signature": "sha256=" + "0" * 64}) == 401)
            log = (root / "server.log").read_text(errors="replace")
            check("no key and no address in the server's log", key not in log and target["signing_key"] not in log and str(port2) not in log and "panicked" not in log)
    finally:
        for p in (receiver, server):
            if p:
                p.terminate()
                try:
                    p.wait(10)
                except subprocess.TimeoutExpired:
                    p.kill()
        service.shutdown()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(f"{total - len(failed)} of {total} checks passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
