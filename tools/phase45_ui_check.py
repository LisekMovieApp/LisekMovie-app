"""Faza 45 in a real browser (Chromium, Playwright): "Sprawdź aktualizacje"
against a fake GitHub (no real network).

* A server built from source at commit LOCAL, with LISEK_GITHUB_API pointing
  at the fake (the variable exists for tests only).
* The "Serwer" tile shows the build's commit (link), branch and build date.
* The user's case: main has 3 newer commits -> "Dostępna aktualizacja",
  "3 commity za main", the newest titles, "Jak zaktualizować" with git pull.
* The same commit on main -> "Masz najnowszą wersję: <commit>".
* GitHub's rate limit (403) -> "Nie udało się sprawdzić" with the reset time;
  404 -> the hint about the branch or a token. Never "up to date".
* "Szczegóły sprawdzania" shows the API address of the fake and the HTTP code.
* A second server that does not know its commit (built without .git):
  the tile warns, and the check says "Serwer nie zna swojego commita".

Usage: python tools/phase45_ui_check.py --server-with-commit PATH --server-without-commit PATH \
       --database-url URL --web LisekMovie-Frontend [--node node] [--shots DIR]
The first binary is built with LISEK_GIT_COMMIT=9797c4d1111111111111111111111111111111aa LISEK_GIT_BRANCH=main.
"""
import argparse, json, os, re, subprocess, sys, tempfile, threading, time, urllib.error, urllib.parse, urllib.request, uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port, wait_js  # noqa: E402

LOCAL = "9797c4d1111111111111111111111111111111aa"
REMOTE = "e4dc5f172ff4da2470a9f6bcfa7fe916773ae2c4"
SCENARIO = {"name": "behind"}
SEEN = []


def commit(sha, title):
    return {"sha": sha, "html_url": f"https://github.com/LisekMovieApp/LisekMovie-app/commit/{sha}",
            "commit": {"message": title, "author": {"name": "Lemon", "date": "2026-12-20T20:00:00Z"},
                       "committer": {"name": "GitHub", "date": "2026-12-20T21:00:00Z"}}}


class FakeGitHub(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def answer(self, code, body, headers=()):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        for k, v in headers:
            self.send_header(k, v)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        SEEN.append(self.path)
        name = SCENARIO["name"]
        limit = [("X-RateLimit-Limit", "60"), ("X-RateLimit-Remaining", "57")]
        if name == "rate_limited":
            reset = int(time.time()) + 1800
            return self.answer(403, {"message": "API rate limit exceeded"}, [("X-RateLimit-Limit", "60"), ("X-RateLimit-Remaining", "0"), ("X-RateLimit-Reset", str(reset))])
        if name == "not_found":
            return self.answer(404, {"message": "Not Found"}, limit)
        if re.match(r"^/repos/LisekMovieApp/LisekMovie-app/commits/main$", self.path):
            head = LOCAL if name == "same" else REMOTE
            return self.answer(200, commit(head, "Add icons across admin navigation"), limit)
        if self.path.startswith(f"/repos/LisekMovieApp/LisekMovie-app/compare/{LOCAL}...{REMOTE}"):
            commits = [commit("a" * 40, "Harden upgrades"), commit("b" * 40, "Add admin dashboard"), commit(REMOTE, "Add icons across admin navigation")]
            return self.answer(200, {"status": "ahead", "ahead_by": 3, "behind_by": 0, "commits": commits,
                                     "html_url": f"https://github.com/LisekMovieApp/LisekMovie-app/compare/{LOCAL[:7]}...{REMOTE[:7]}"}, limit)
        return self.answer(404, {"message": "Not Found"}, limit)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server-with-commit", required=True)
    ap.add_argument("--server-without-commit", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--shots")
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    report = {"failed": [], "total": 0}
    procs, databases = [], []

    def check(name, ok, detail=None):
        report["total"] += 1
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:400]}"), flush=True)

    fake = ThreadingHTTPServer(("127.0.0.1", 0), FakeGitHub)
    threading.Thread(target=fake.serve_forever, daemon=True).start()
    fake_url = f"http://127.0.0.1:{fake.server_address[1]}"
    admin_url = urllib.parse.urlsplit(args.database_url)

    def start(binary, root):
        database = "lisek_p45ui_" + uuid.uuid4().hex[:12]
        databases.append(database)
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
        port = free_port()
        base = f"http://127.0.0.1:{port}"
        env = os.environ.copy()
        env.pop("DATABASE_URL", None)
        env.pop("LISEK_GITHUB_TOKEN", None)
        env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off",
                    "LISEK_HW_AUTODETECT": "0", "LISEK_GITHUB_API": fake_url})
        procs.append(subprocess.Popen([binary], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))

        def request(path, method="GET", data=None, token=None):
            h = {"Content-Type": "application/json"} if data is not None else {}
            if token:
                h["Authorization"] = f'LisekMovie Token="{token}"'
            req = urllib.request.Request(base + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
            try:
                r = urllib.request.urlopen(req, timeout=60)
            except urllib.error.HTTPError as e:
                r = e
            return r.status, r.read()

        for _ in range(300):
            try:
                if request("/api/health")[0] == 200:
                    break
            except OSError:
                time.sleep(.1)
        password = uuid.uuid4().hex
        status, body = request("/api/setup/finish", "POST", {"database": {"host": admin_url.hostname, "port": admin_url.port or 5432, "database": database,
                               "username": urllib.parse.unquote(admin_url.username or ""), "password": urllib.parse.unquote(admin_url.password or "")},
                               "admin_username": "lemon", "admin_password": password, "ui_language": "pl"})
        assert status in (200, 201, 204), body
        status, body = request("/api/auth/login", "POST", {"username": "lemon", "password": password, "client": "web", "device": "p45", "device_id": "p45"})
        token = json.loads(body)["token"]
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
        return web, token

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p45ui-") as tmp:
            root = Path(tmp)
            (root / "a").mkdir()
            (root / "b").mkdir()
            web, token = start(args.server_with_commit, root / "a")
            web_b, token_b = start(args.server_without_commit, root / "b")

            from playwright.sync_api import sync_playwright
            with sync_playwright() as pw:
                browser = pw.chromium.launch()
                errors = []

                def open_panel(url, tok):
                    ctx = browser.new_context(viewport={"width": 1400, "height": 1000}, locale="pl-PL", device_scale_factor=2 if shots else 1)
                    ctx.add_cookies([{"name": "lisek_session", "value": tok, "url": url}])
                    page = ctx.new_page()
                    page.on("pageerror", lambda e: errors.append("pageerror: " + str(e)[:300]))
                    page.goto(url + "/admin/dashboard", wait_until="domcontentloaded", timeout=60_000)
                    page.get_by_test_id("server-version").wait_for(timeout=30_000)
                    return ctx, page

                def press(page):
                    page.get_by_test_id("check-updates").click()
                    wait_js(page, "() => !document.querySelector('[data-testid=check-updates]').disabled", timeout=30_000)
                    box = page.get_by_test_id("update-state")
                    box.wait_for(timeout=10_000)
                    return box.get_attribute("data-state"), box.inner_text()

                ctx, page = open_panel(web, token)
                commit_cell = page.get_by_test_id("server-commit")
                link = commit_cell.locator("a")
                check("tile: the build's commit, linked to GitHub", link.inner_text() == LOCAL[:7] and LOCAL in (link.get_attribute("href") or ""),
                      commit_cell.inner_text())
                facts = page.get_by_test_id("server-facts").inner_text()
                check("tile: the branch and the build date", "Gałąź" in facts and "main" in facts and "Data builda" in facts, facts)
                check("tile: no unknown-commit warning", page.get_by_test_id("commit-unknown").count() == 0)

                SCENARIO["name"] = "behind"
                state, text = press(page)
                check("the user's case: 3 commits behind main is an update", state == "update_available" and "3 commity za main (e4dc5f1" in text, [state, text])
                check("the newest commit titles", "Add icons across admin navigation" in text and "Harden upgrades" in text, text)
                check("never 'up to date' next to it", "Masz najnowszą" not in text)
                page.get_by_test_id("how-to-update").click()
                commands = page.get_by_test_id("update-commands").inner_text()
                check("how to update: git pull on main, cargo build, npm build", "git pull --ff-only origin main" in commands and "cargo build --release" in commands and "npm run build" in commands, commands)
                check("the tile's badge says update", "aktualizacja" in page.locator("[data-tile=server] h2").inner_text())
                page.get_by_test_id("update-details").locator("summary").click()
                details = page.get_by_test_id("update-details").inner_text()
                check("details: the fake API address, the comparison, the rate limit", f"GET {fake_url}/repos/LisekMovieApp/LisekMovie-app/commits/main" in details and "ahead" in details and "zostało 57 z 60" in details, details)
                check("details: the local commit and the installation", LOCAL in details and "Kompilacja ze źródeł" in details, details)
                if shots:
                    page.locator("[data-tile=server]").screenshot(path=str(shots / "server-update-available.png"))

                # Pressing again within 10 s: the same answer, marked; GitHub not asked.
                asked = len(SEEN)
                state, text = press(page)
                check("a second press within 10 s: the same answer, GitHub not asked again", state == "update_available" and "przed chwilą" in text and len(SEEN) == asked, [len(SEEN), asked, text])

                time.sleep(10.5)
                SCENARIO["name"] = "same"
                state, text = press(page)
                check("the same commit on main: up to date, verified", state == "up_to_date" and "Masz najnowszą wersję: 9797c4d" in text, [state, text])
                check("the last successful check is shown", page.get_by_test_id("last-success").count() == 1)
                if shots:
                    page.locator("[data-tile=server]").screenshot(path=str(shots / "server-up-to-date.png"))

                time.sleep(10.5)
                SCENARIO["name"] = "rate_limited"
                state, text = press(page)
                check("GitHub's rate limit: could not check, with the reset time", state == "unknown" and "ogranicza zapytania" in text and re.search(r"Limit wraca o \d\d:\d\d", text), [state, text])
                if shots:
                    page.locator("[data-tile=server]").screenshot(path=str(shots / "server-rate-limited.png"))

                time.sleep(10.5)
                SCENARIO["name"] = "not_found"
                state, text = press(page)
                check("404: could not check, the branch or a token", state == "unknown" and "prywatne" in text and "ustaw token" in text, [state, text])

                # The tracked branch is a setting; the next check asks for it.
                page.get_by_test_id("update-settings").locator("summary").click()
                page.get_by_test_id("update-branch").fill("turbo-repo")
                page.get_by_test_id("update-branch").dispatch_event("change")
                page.wait_for_timeout(500)
                SCENARIO["name"] = "behind"
                state, text = press(page)
                check("another branch: GitHub is asked for it", any(p.endswith("/commits/turbo-repo") for p in SEEN), SEEN[-3:])
                ctx.close()

                # A build that does not know its commit.
                ctx, page = open_panel(web_b, token_b)
                warning = page.get_by_test_id("commit-unknown")
                check("unknown commit: the tile warns", warning.count() == 1 and "LISEK_GIT_COMMIT" in warning.inner_text())
                asked = len(SEEN)
                state, text = press(page)
                check("unknown commit: could not check, never up to date", state == "unknown" and "nie zna swojego commita" in text and "Masz najnowszą" not in text, [state, text])
                check("unknown commit: GitHub is not even asked", len(SEEN) == asked, SEEN[asked:])
                if shots:
                    page.locator("[data-tile=server]").screenshot(path=str(shots / "server-unknown-commit.png"))
                ctx.close()
                browser.close()
                check("no page errors", not errors, errors[:5])
    finally:
        for p in procs:
            p.terminate()
        for p in procs:
            try:
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()
        fake.shutdown()
        for database in databases:
            subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps({"passed": report["total"] - len(report["failed"]), "total": report["total"], "failed": report["failed"]}))
    print("PHASE45_UI_OK" if not report["failed"] else "PHASE45_UI_FAILED")
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
