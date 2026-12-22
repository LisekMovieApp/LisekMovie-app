#!/usr/bin/env python3
"""Faza 38: Gry w Lisku over HTTP, end to end.

Starts lisek-server on a throw-away database, then checks:

  * the registry: three games on by default, the old `flappy-bird` key
    still answers, the Faza 8 score endpoint is gone (410);
  * Flappy Fox and Długi Lis: a ticket per game, a real game played by a
    bot (the browser's own TypeScript rules run in Node) is replayed by the
    server and saved; a ticket works once; a forged score, a game sent
    back too fast and made-up inputs are refused;
  * leaderboards: periods, "hide me" (others stop seeing the player, the
    player still sees their own place), the board switched off;
  * achievements and the player's settings, export and reset (needs the
    confirmation word);
  * Lisie Oko: trickplay sheets drawn with PIL are measured by the
    background worker; a training game hands out frames as one-use JPEG
    addresses with no title, answers go by id, suggestions fold Polish
    letters and respect the account's age limit; the daily set is the
    same for two players and only once a day; the frame of a round never
    reveals the item;
  * admin: per-game settings and the daily limit, Lisie Oko coverage,
    every score (filters, CSV), removing and restoring, a reset that can be
    undone from the log, the statistics section and its export; a player
    cannot reach any of it.

Usage: phase38_smoke.py --server target/debug/lisek-server --database-url postgres://…/postgres --web LisekMovie-Frontend --node node
"""
import argparse, json, os, random, shutil, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from phase31_browser_probe import free_port  # noqa: E402

BOT = r"""
import { Flappy, FOX_X, FOX_HALF_W, OBSTACLE_WIDTH, FP, replayFlappy } from './flappy/sim.ts';
import { Snake, replaySnake } from './snake/sim.ts';
const job = JSON.parse(process.argv[2]);
const p = job.params;
if (p.game === 'flappy-fox') {
	const bot = (g) => {
		const next = g.obstacles.find((o) => o.x + OBSTACLE_WIDTH >= FOX_X - FOX_HALF_W);
		const target = next ? next.center + 20 * FP : 300 * FP;
		return g.y > target && g.vy > -600;
	};
	const flaps = [];
	const upto = (n) => { const g = new Flappy(p.params, p.extended, job.seed); let i = 0; for (let t = 0; t < n; t++) { const f = flaps[i] === t; if (f) i++; if (!g.step(f)) return null; } return g; };
	const rollout = (n, first) => {
		const g = upto(n); if (!g) return 0;
		if (!g.step(first)) return 0;
		for (let t = 1; t < 70; t++) if (!g.step(bot(g))) return t;
		return 70;
	};
	let game = new Flappy(p.params, p.extended, job.seed);
	let t = 0;
	while (game.alive && t < 60 * 120) {
		let f = false;
		if (game.score < job.target) { const yes = rollout(t, true), no = rollout(t, false); f = yes > no || (yes === no && bot(game)); }
		if (f) flaps.push(t);
		game.step(f);
		t++;
	}
	const r = replayFlappy(p.params, p.extended, job.seed, flaps, game.tick);
	console.log(JSON.stringify({ score: r.score, ticks: r.ticks, flaps }));
} else {
	const s = new Snake(p.params, p.cols, p.rows, p.timed, job.seed);
	const turns = [];
	let t = 0;
	while (s.alive && t < 60 * 300) {
		if (s.score < job.target && s.queue.length === 0) {
			const [hx, hy] = s.body[0];
			const [fx, fy] = s.food.cell;
			const want = fx > hx ? 1 : fx < hx ? 3 : fy > hy ? 2 : fy < hy ? 0 : s.dir;
			if (want !== s.dir && (want + 2) % 4 !== s.dir) { turns.push([t, want]); s.turn(want); }
			else if (want !== s.dir) { const side = (s.dir + 1) % 4; turns.push([t, side]); s.turn(side); }
		}
		s.step();
		t++;
	}
	const r = replaySnake(p.params, p.cols, p.rows, p.timed, job.seed, turns, s.tick);
	console.log(JSON.stringify({ score: r.score, ticks: r.ticks, turns }));
}
"""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--web", required=True, help="LisekMovie-Frontend (its TypeScript game rules drive the bots)")
    ap.add_argument("--node", default="node")
    args = ap.parse_args()

    database = "lisek_p38_" + uuid.uuid4().hex[:12]
    admin_url = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(admin_url._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    procs = []
    report = {"checks": {}, "failed": []}

    def check(name, ok, detail=None):
        report["checks"][name] = {"ok": bool(ok), **({"detail": detail} if detail is not None else {})}
        if not ok:
            report["failed"].append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:300]}"), flush=True)

    def psql(sql):
        return subprocess.run([args.psql, db_url, "-XqAt", "-v", "ON_ERROR_STOP=1", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()

    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p38-") as tmp:
            root = Path(tmp)
            (root / "movies").mkdir()
            # The browser's rules, runnable by Node (imports with extensions).
            bots = root / "bots"
            for rel in ("engine/rng.ts", "flappy/sim.ts", "snake/sim.ts"):
                src = Path(args.web) / "src/lib/games" / rel
                dst = bots / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_text(src.read_text(encoding="utf-8").replace("from '../engine/rng'", "from '../engine/rng.ts'"), encoding="utf-8")
            (bots / "bot.mjs").write_text(BOT, encoding="utf-8")

            def play(run, target):
                out = subprocess.run([args.node, "--experimental-strip-types", "--no-warnings", str(bots / "bot.mjs"), json.dumps({"params": run["params"], "seed": run["seed"], "target": target})],
                                     check=True, capture_output=True, text=True, timeout=120).stdout
                return json.loads(out)

            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off"})
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))

            def request(path, method="GET", data=None, token=None, raw=False):
                h = {}
                if token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(base + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
                try:
                    r = urllib.request.urlopen(req, timeout=60)
                except urllib.error.HTTPError as e:
                    r = e
                body = r.read()
                if raw:
                    return r.status, body, r.headers
                try:
                    parsed = json.loads(body) if body else None
                except ValueError:
                    parsed = None
                return r.status, parsed, r.headers

            def ok_json(path, method="GET", data=None, token=None):
                status, body, _ = request(path, method, data, token)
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
            admin = ok_json("/api/auth/login", "POST", {"username": "lemon", "password": password})["token"]
            users = {}
            for name in ("ola", "kid"):
                created = ok_json("/api/admin/users", "POST", {"username": name, "password": "Haslo-" + password}, admin)
                users[name] = created["user"]["id"]
            psql("UPDATE users SET must_change_password = false")
            psql(f"INSERT INTO user_restrictions (user_id, max_age_rating) VALUES ('{users['kid']}', 12)")
            ola = ok_json("/api/auth/login", "POST", {"username": "ola", "password": "Haslo-" + password})["token"]
            kid = ok_json("/api/auth/login", "POST", {"username": "kid", "password": "Haslo-" + password})["token"]

            # --- Lisie Oko material first: the worker starts 20 s after boot ---------
            from PIL import Image, ImageDraw, ImageFilter
            lib = psql("INSERT INTO libraries (name, library_type, root_paths) VALUES ('Filmy', 'movies', ARRAY['/f']) RETURNING id")
            titles = [("Żółć", 12), ("Matrix", 16), ("Akira", 18), ("Amélie", 12), ("Pora na lisa", 7), ("Las nocą", 12), ("Zima", 7), ("Rudy", 12),
                      ("Jesień", 7), ("Świt", 12), ("Kadr", 7), ("Szron", 12), ("Mgła", 16), ("Burza", 12)]
            items = {}
            rnd = random.Random(38)
            for i, (title, age) in enumerate(titles):
                iid = psql("INSERT INTO media_items (library_id, item_type, title, file_path, metadata) VALUES "
                           f"('{lib}', 'movie', '{title}', '/f/{i}.mkv', jsonb_build_object('year', {1990 + i}, 'age_rating', {age}, 'genres', jsonb_build_array('Dramat'))) RETURNING id")
                items[iid] = title
                psql(f"INSERT INTO media_trickplay (item_id, status, interval_seconds, tile_width, tile_height, grid_columns, grid_rows, thumbnail_count, sheet_count) VALUES ('{iid}', 'ready', 10, 320, 180, 10, 10, 100, 1)")
                sheet = Image.new("RGB", (3200, 1800))
                draw = ImageDraw.Draw(sheet)
                for n in range(100):
                    x0, y0 = (n % 10) * 320, (n // 10) * 180
                    draw.rectangle([x0, y0, x0 + 319, y0 + 179], fill=tuple(rnd.randrange(30, 200) for _ in range(3)))
                    for _ in range(14):
                        a, b = x0 + rnd.randrange(0, 300), y0 + rnd.randrange(0, 160)
                        shape = [a, b, a + rnd.randrange(10, 120), b + rnd.randrange(10, 90)]
                        (draw.ellipse if rnd.random() < .5 else draw.rectangle)([shape[0], shape[1], min(shape[2], x0 + 319), min(shape[3], y0 + 179)], fill=tuple(rnd.randrange(0, 256) for _ in range(3)))
                sheet = sheet.filter(ImageFilter.GaussianBlur(0.6))
                d = root / "config" / "trickplay" / iid
                d.mkdir(parents=True, exist_ok=True)
                sheet.save(d / "sheet-000.jpg", quality=80)

            # --- registry -------------------------------------------------------------
            games = ok_json("/api/games", token=ola)
            check("registry: three games on by default", sorted(g["game_key"] for g in games) == ["dlugi-lis", "flappy-fox", "lisie-oko"], games)
            check("legacy: Faza 8 score endpoint is gone (410)", request("/api/games/flappy-bird/scores", "POST", {"score": 99}, ola)[0] == 410)
            meta = ok_json("/api/games/meta", token=ola)
            # Faza 40: 100+ achievements, five tiers, ids and numbers only (texts come from i18n).
            check("meta: 100+ achievements in five tiers", len(meta["achievements"]) >= 100 and {a["tier"] for a in meta["achievements"]} == {"bronze", "silver", "gold", "platinum", "legendary"}, len(meta["achievements"]))
            check("meta: no texts, only ids and numbers", all("title" not in a and "description" not in a and "rarity" in a and "category" in a for a in meta["achievements"]) and all("name" not in c for c in meta["cosmetics"]), meta["achievements"][:1])
            check("meta: secret achievements are marked", any(a["secret"] for a in meta["achievements"]), None)

            # --- Flappy Fox -----------------------------------------------------------
            run = ok_json("/api/games/flappy-fox/runs", "POST", {"difficulty": "easy", "mode": "classic"}, ola)
            check("flappy: ticket with seed and rules", run.get("run_token") and run["params"]["game"] == "flappy-fox", list(run))
            t0 = time.time()
            game = play(run, 3)
            check("flappy: the bot scores", game["score"] >= 3, game["score"])
            wait = game["ticks"] / 60 * 0.9 - (time.time() - t0)
            if wait > 0:
                time.sleep(wait)
            body = {"run_token": run["run_token"], "score": game["score"], "ticks": game["ticks"], "flaps": game["flaps"]}
            status, saved, _ = request("/api/games/runs/finish", "POST", body, ola)
            check("flappy: replayed and saved", status == 200 and saved["score"] == game["score"] and saved["verified"], [status, saved])
            check("flappy: first game unlocks an achievement", status == 200 and "flappy_first" in saved["new_achievements"], saved)
            check("flappy: a ticket works once", request("/api/games/runs/finish", "POST", body, ola)[0] == 404)

            run2 = ok_json("/api/games/flappy-fox/runs", "POST", {"difficulty": "easy", "mode": "classic"}, ola)
            g2 = play(run2, 2)
            time.sleep(max(0, g2["ticks"] / 60 * 0.9))
            status, bad, _ = request("/api/games/runs/finish", "POST", {"run_token": run2["run_token"], "score": g2["score"] + 50, "ticks": g2["ticks"], "flaps": g2["flaps"]}, ola)
            check("flappy: a forged score is refused", status == 422 and bad.get("error_code") == "score_rejected", [status, bad])
            check("flappy: the refused ticket is spent", request("/api/games/runs/finish", "POST", {"run_token": run2["run_token"], "score": g2["score"], "ticks": g2["ticks"], "flaps": g2["flaps"]}, ola)[0] == 404)
            run3 = ok_json("/api/games/flappy-fox/runs", "POST", {"difficulty": "easy", "mode": "classic"}, ola)
            g3 = play(run3, 8)
            status, _, _ = request("/api/games/runs/finish", "POST", {"run_token": run3["run_token"], "score": g3["score"], "ticks": g3["ticks"], "flaps": g3["flaps"]}, ola)
            check("flappy: a long game sent back at once is too fast", g3["ticks"] < 200 or status == 422, [g3["ticks"], status])
            run4 = ok_json("/api/games/flappy-fox/runs", "POST", {"difficulty": "easy", "mode": "classic"}, ola)
            status, _, _ = request("/api/games/runs/finish", "POST", {"run_token": run4["run_token"], "score": 0, "ticks": 50, "flaps": [9, 3, 3]}, ola)
            check("flappy: unsorted made-up inputs are refused", status == 422, status)
            check("flappy: unknown level refused", request("/api/games/flappy-fox/runs", "POST", {"difficulty": "god", "mode": "classic"}, ola)[0] == 400)

            # --- Długi Lis ------------------------------------------------------------
            run = ok_json("/api/games/dlugi-lis/runs", "POST", {"difficulty": "normal", "mode": "classic", "cols": 20, "rows": 20}, admin)
            t0 = time.time()
            snake = play(run, 3)
            time.sleep(max(0, snake["ticks"] / 60 * 0.9 - (time.time() - t0)))
            status, saved, _ = request("/api/games/runs/finish", "POST", {"run_token": run["run_token"], "score": snake["score"], "ticks": snake["ticks"], "turns": snake["turns"]}, admin)
            check("snake: the bot eats and the server agrees", status == 200 and saved["score"] == snake["score"] and snake["score"] > 0, [status, saved, snake["score"]])
            check("snake: odd board refused", request("/api/games/dlugi-lis/runs", "POST", {"difficulty": "easy", "mode": "classic", "cols": 7, "rows": 7}, admin)[0] == 400)

            # --- boards ---------------------------------------------------------------
            board = ok_json("/api/games/flappy-fox/board?difficulty=easy&mode=classic&period=all", token=admin)
            check("board: ola is listed for others", [r["username"] for r in board["rows"]] == ["ola"], board)
            ok_json("/api/games/me/settings", "PUT", {"hidden": True, "master": 0.5, "music": 0.1, "sfx": 0.9, "muted": False, "reduced_motion": True, "colorblind": True,
                    "difficulty": {"flappy-fox": "hard"}, "mode": {}, "skin": "rudy", "theme": "las", "eye_excluded_libraries": [], "keys": {"flap": ["KeyJ"]}}, ola)
            board = ok_json("/api/games/flappy-fox/board?difficulty=easy&mode=classic&period=all", token=admin)
            check("board: 'hide me' hides from others", board["rows"] == [], board)
            mine = ok_json("/api/games/flappy-fox/board?difficulty=easy&mode=classic&period=all", token=ola)
            check("board: the hidden player still sees their place", mine.get("me") and mine["me"]["username"] == "ola", mine)
            me = ok_json("/api/games/me", token=ola)
            check("settings: saved and read back", me["settings"]["colorblind"] and me["settings"]["keys"]["flap"] == ["KeyJ"] and me["settings"]["difficulty"]["flappy-fox"] == "hard", me["settings"])
            status, _, _ = request("/api/games/me/settings", "PUT", {**me["settings"], "skin": "zloty"}, ola)
            locked = ok_json("/api/games/me", token=ola)["settings"]["skin"]
            check("settings: a locked skin is not taken", locked == "rudy", [status, locked])
            check("me: best per board and achievements", any(b["game_key"] == "flappy-fox" for b in me["records"]) and any(a["achievement"] == "flappy_first" for a in me["achievements"]), list(me))

            # --- export and reset -----------------------------------------------------
            status, raw, h = request("/api/games/me/export", token=ola, raw=True)
            exported = json.loads(raw)
            check("export: JSON file with scores and settings", status == 200 and "attachment" in h.get("Content-Disposition", "") and exported["scores"] and "settings" in exported, list(exported))
            check("reset: needs the word", request("/api/games/me/reset", "POST", {"confirm": "tak"}, ola)[0] == 400)

            # --- admin ----------------------------------------------------------------
            check("admin: a player cannot list scores", request("/api/admin/games/scores", token=ola)[0] == 403)
            scores = ok_json("/api/admin/games/scores?game=flappy-fox", token=admin)
            check("admin: every score with avatars", scores["total"] >= 1 and all("avatar_url" in r for r in scores["rows"]), scores["total"])
            status, csv, h = request("/api/admin/games/scores?format=csv", token=admin, raw=True)
            check("admin: CSV", status == 200 and "text/csv" in h.get("Content-Type", "") and b"ola" in csv, h.get("Content-Type"))
            sid = scores["rows"][0]["id"]
            ok_json(f"/api/admin/games/scores/{sid}", "DELETE", token=admin)
            check("admin: removed score leaves the board", ok_json("/api/games/flappy-fox/board?difficulty=easy&mode=classic&period=all", token=ola).get("me") is None)
            ok_json("/api/admin/games/scores/restore", "POST", {"id": sid}, admin)
            check("admin: restored score is back", ok_json("/api/games/flappy-fox/board?difficulty=easy&mode=classic&period=all", token=ola).get("me") is not None)
            check("admin: reset needs the word", request("/api/admin/games/reset", "POST", {"game": "dlugi-lis", "confirm": "x"}, admin)[0] == 400)
            reset = ok_json("/api/admin/games/reset", "POST", {"game": "dlugi-lis", "confirm": "RESETUJ"}, admin)
            check("admin: reset one game", reset["removed"] >= 1, reset)
            log = ok_json("/api/admin/games/log", token=admin)
            check("admin: the log names the reset and the admin", log[0]["action"] == "reset" and log[0]["admin"] == "lemon", log[:1])
            back = ok_json("/api/admin/games/scores/restore", "POST", {"batch": reset["batch"]}, admin)
            check("admin: a reset is undone from the log", back["restored"] == reset["removed"], back)

            # --- Faza 40: achievements in the admin panel -------------------------------
            check("admin achievements: players cannot see them", request("/api/admin/games/achievements", token=ola)[0] == 403)
            adm = ok_json("/api/admin/games/achievements", token=admin)
            check("admin achievements: list, categories, grace, backfill", len(adm["achievements"]) >= 100 and len(adm["categories"]) == 6 and adm["grace_per_30"] == 0 and "backfill" in adm, [len(adm["achievements"]), adm["categories"], adm.get("backfill")])
            request("/api/admin/games/achievements", "PUT", {"scope": "a:flappy_first", "enabled": False}, admin)
            hidden = ok_json("/api/games/meta", token=ola)
            check("admin achievements: one switched off is gone for players", not any(a["key"] == "flappy_first" for a in hidden["achievements"]), None)
            request("/api/admin/games/achievements", "PUT", {"scope": "a:flappy_first", "enabled": True}, admin)
            check("admin achievements: a bad scope is refused", request("/api/admin/games/achievements", "PUT", {"scope": "x:nope", "enabled": False}, admin)[0] == 400)
            ola_id = psql("SELECT id FROM users WHERE username = 'ola'")
            pa = ok_json(f"/api/admin/games/achievements/players/{ola_id}", token=admin)
            check("admin achievements: a player's list with sources", any(a["achievement"] == "flappy_first" and a["source"] == "game" for a in pa["achievements"]) and pa["progress"], pa["achievements"][:2])
            check("admin achievements: reset needs the word", request(f"/api/admin/games/achievements/players/{ola_id}/reset", "POST", {"confirm": "tak"}, admin)[0] == 400)
            wiped = ok_json(f"/api/admin/games/achievements/players/{ola_id}/reset", "POST", {"confirm": "reset"}, admin)
            check("admin achievements: reset (English word, any case) and logged", wiped["removed"] >= 1 and ok_json("/api/admin/games/log", token=admin)[0]["action"] == "achievements_reset", wiped)
            status, _, _ = request("/api/admin/games/achievements/backfill", "POST", None, admin)
            time.sleep(1.5)
            again = ok_json(f"/api/admin/games/achievements/players/{ola_id}", token=admin)
            check("admin achievements: the backfill gives them back from history", status in (200, 202, 204) and any(a["achievement"] == "flappy_first" and a["source"] == "backfill" for a in again["achievements"]), [status, again["achievements"][:2]])
            ok_json("/api/admin/games/flappy-fox", "PUT", {"enabled": True, "leaderboard_enabled": False, "daily_limit": 6}, admin)
            status, off, _ = request("/api/games/flappy-fox/board?difficulty=easy&mode=classic", token=ola)
            check("admin: board off", status == 404 and off.get("error_code") == "leaderboard_disabled", [status, off])
            started = sum(1 for _ in range(4) if request("/api/games/flappy-fox/runs", "POST", {"difficulty": "easy", "mode": "classic"}, ola)[0] == 200)
            status, limited, _ = request("/api/games/flappy-fox/runs", "POST", {"difficulty": "easy", "mode": "classic"}, ola)
            check("admin: the daily limit stops new games", started == 2 and status == 429 and limited.get("error_code") == "daily_limit", [started, status, limited])
            ok_json("/api/admin/games/flappy-fox", "PUT", {"enabled": False}, admin)
            check("admin: a game switched off is gone for players", "flappy-fox" not in [g["game_key"] for g in ok_json("/api/games", token=ola)] and request("/api/games/flappy-fox/runs", "POST", {"difficulty": "easy", "mode": "classic"}, ola)[0] == 404)
            ok_json("/api/admin/games/flappy-fox", "PUT", {"enabled": True, "leaderboard_enabled": True, "clear_daily_limit": True}, admin)

            # --- Lisie Oko ------------------------------------------------------------
            deadline = time.time() + 120
            pool = None
            while time.time() < deadline:
                pool = ok_json("/api/games/lisie-oko/pool", token=admin)
                if pool["movies"] >= len(titles):
                    break
                time.sleep(2)
            check("eye: the worker measured the sheets", pool and pool["movies"] == len(titles), pool and {k: pool[k] for k in ("movies", "series")})
            frames = int(psql("SELECT count(*) FROM game_frames"))
            check("eye: several frames per title, inside 9–91 %", frames >= len(titles) * 3 and psql("SELECT count(*) FROM game_frames WHERE thumb < 9 OR thumb >= 91") == "0", frames)
            kid_pool = ok_json("/api/games/lisie-oko/pool", token=kid)
            check("eye: the age limit shrinks the pool", kid_pool["movies"] == sum(1 for _, a in titles if a <= 12), kid_pool["movies"])

            s = ok_json("/api/games/lisie-oko/start", "POST", {"mode": "training", "difficulty": "medium", "rounds": 5}, ola)
            r = s["round"]
            check("eye: a round has a frame address and no answer", r["frame_url"].startswith("/api/games/lisie-oko/frame/") and r.get("answer") is None and "item" not in json.dumps(r).lower().replace("index", ""), r)
            status, img, h = request(r["frame_url"], token=ola, raw=True)
            check("eye: frame is a JPEG, not cached", status == 200 and img[:2] == b"\xff\xd8" and "no-store" in h.get("Cache-Control", ""), [status, h.get("Content-Type"), h.get("Cache-Control")])
            from io import BytesIO
            w, hgt = Image.open(BytesIO(img)).size
            check("eye: frame scaled to 800 px", w == 800 and 400 < hgt < 500, (w, hgt))
            check("eye: another player cannot open the frame", request(r["frame_url"], token=admin, raw=True)[0] == 404)
            run_id_state = json.loads(psql("SELECT state FROM game_runs WHERE game_key = 'lisie-oko' ORDER BY started_at DESC LIMIT 1"))
            right = run_id_state["rounds"][0]["item_id"]
            wrong = next(i for i in items if i != right)
            sug = ok_json(f"/api/games/lisie-oko/suggest?q=zolc&token={s['token']}", token=ola)
            check("eye: suggestions fold Polish letters", [x["title"] for x in sug] == ["Żółć"], sug)
            sug_kid = ok_json("/api/games/lisie-oko/suggest?q=matrix", token=kid)
            check("eye: suggestions respect the age limit", sug_kid == [], sug_kid)
            s = ok_json(f"/api/games/lisie-oko/sessions/{s['token']}/guess", "POST", {"kind": "movie", "id": wrong}, ola)
            check("eye: a wrong answer is named and costs a try", s["round"]["wrong"] == [items[wrong]] and s["round"]["attempts_left"] == pool["max_attempts"] - 1, s["round"])
            s = ok_json(f"/api/games/lisie-oko/sessions/{s['token']}/zoom", "POST", token=ola)
            check("eye: zoom out", s["round"]["zoom"] == 1, s["round"]["zoom"])
            s = ok_json(f"/api/games/lisie-oko/sessions/{s['token']}/guess", "POST", {"kind": "movie", "id": right}, ola)
            check("eye: the right answer scores and reveals", s["round"]["correct"] and s["round"]["points"] > 0 and s["round"]["answer"]["title"] == items[right] and s["score"] == s["round"]["points"], s["round"])
            check("eye: penalties applied (wrong answer + zoom)", s["round"]["points"] < 200, s["round"]["points"])
            for _ in range(4):
                s = ok_json(f"/api/games/lisie-oko/sessions/{s['token']}/next", "POST", token=ola)
                if s["finished"]:
                    break
                s = ok_json(f"/api/games/lisie-oko/sessions/{s['token']}/skip", "POST", token=ola)
            if not s["finished"]:
                s = ok_json(f"/api/games/lisie-oko/sessions/{s['token']}/next", "POST", token=ola)
            check("eye: training ends after 5 rounds with a saved score", s["finished"] and s["results"] == [True, False, False, False, False] and s["summary"] and s["summary"]["verified"], {k: s.get(k) for k in ("finished", "results", "summary")})
            used = json.loads(psql("SELECT state FROM game_runs WHERE game_key = 'lisie-oko' ORDER BY started_at DESC LIMIT 1"))
            check("eye: no title twice in one game", len({x["item_id"] for x in used["rounds"]}) == len(used["rounds"]), len(used["rounds"]))

            # Faza 39: six titles to pick with a remote (fewer points, one try).
            s3 = ok_json("/api/games/lisie-oko/start", "POST", {"mode": "training", "difficulty": "medium", "rounds": 5}, ola)
            s3 = ok_json(f"/api/games/lisie-oko/sessions/{s3['token']}/choices", "POST", token=ola)
            ch = s3["round"]["choices"] or []
            st3 = json.loads(psql("SELECT state FROM game_runs WHERE game_key = 'lisie-oko' ORDER BY started_at DESC LIMIT 1"))
            right3 = st3["rounds"][st3["current"]]["item_id"]
            check("eye choices: six different titles, the right one among them", len(ch) == 6 and len({c["id"] for c in ch}) == 6 and right3 in [c["id"] for c in ch], [c["title"] for c in ch])
            again3 = ok_json(f"/api/games/lisie-oko/sessions/{s3['token']}/choices", "POST", token=ola)
            check("eye choices: asking again gives the same list", [c["id"] for c in again3["round"]["choices"]] == [c["id"] for c in ch])
            s3 = ok_json(f"/api/games/lisie-oko/sessions/{s3['token']}/guess", "POST", {"kind": "movie", "id": right3}, ola)
            check("eye choices: a right pick scores at most half", s3["round"]["correct"] and 0 < s3["round"]["points"] <= 120, s3["round"]["points"])
            s3 = ok_json(f"/api/games/lisie-oko/sessions/{s3['token']}/next", "POST", token=ola)
            s3 = ok_json(f"/api/games/lisie-oko/sessions/{s3['token']}/choices", "POST", token=ola)
            st3 = json.loads(psql("SELECT state FROM game_runs WHERE game_key = 'lisie-oko' ORDER BY started_at DESC LIMIT 1"))
            right3 = st3["rounds"][st3["current"]]["item_id"]
            wrong3 = next(c["id"] for c in s3["round"]["choices"] if c["id"] != right3)
            s3 = ok_json(f"/api/games/lisie-oko/sessions/{s3['token']}/guess", "POST", {"kind": "movie", "id": wrong3}, ola)
            check("eye choices: one wrong pick ends the round", s3["round"]["done"] and not s3["round"]["correct"] and s3["round"]["points"] == 0, s3["round"])
            ok_json(f"/api/games/lisie-oko/sessions/{s3['token']}/end", "POST", token=ola)
            d1 = ok_json("/api/games/lisie-oko/start", "POST", {"mode": "daily"}, ola)
            d2 = ok_json("/api/games/lisie-oko/start", "POST", {"mode": "daily"}, admin)
            st1 = json.loads(psql(f"SELECT state FROM game_runs r JOIN users u ON u.id = r.user_id WHERE u.username = 'ola' AND r.day IS NOT NULL"))
            st2 = json.loads(psql(f"SELECT state FROM game_runs r JOIN users u ON u.id = r.user_id WHERE u.username = 'lemon' AND r.day IS NOT NULL"))
            check("eye: the daily set is the same for everybody", [x["item_id"] for x in st1["rounds"]] == [x["item_id"] for x in st2["rounds"]] and d1["total"] == pool["daily_count"], d1["total"])
            again = ok_json("/api/games/lisie-oko/start", "POST", {"mode": "daily"}, ola)
            check("eye: the open daily set resumes under a new address", again["token"] != d1["token"] and again["round"]["index"] == 0 and request(f"/api/games/lisie-oko/sessions/{d1['token']}", token=ola)[0] == 404)
            ok_json(f"/api/games/lisie-oko/sessions/{again['token']}/end", "POST", token=ola)
            check("eye: the daily set is played once", request("/api/games/lisie-oko/start", "POST", {"mode": "daily"}, ola)[0] == 409)
            dk = ok_json("/api/games/lisie-oko/start", "POST", {"mode": "daily"}, kid)
            stk = json.loads(psql(f"SELECT state FROM game_runs r JOIN users u ON u.id = r.user_id WHERE u.username = 'kid' AND r.day IS NOT NULL"))
            ages = dict((i, a) for i, (_, a) in zip(items, titles))
            check("eye: a limited account gets substitutes it may see", all(ages[x["item_id"]] <= 12 for x in stk["rounds"]) and dk["total"] == d1["total"], [ages[x["item_id"]] for x in stk["rounds"]])

            cov = ok_json("/api/admin/games/lisie-oko/coverage", token=admin)
            check("admin: coverage per library", cov["movies"] == len(titles) and cov["libraries"][0]["frames"] == frames, cov)
            eye_cfg = next(g for g in ok_json("/api/admin/games", token=admin) if g["game_key"] == "lisie-oko")["settings"]
            eye_cfg["easy"]["points"] = 150
            eye_cfg["max_attempts"] = 99
            ok_json("/api/admin/games/lisie-oko", "PUT", {"enabled": True, "settings": eye_cfg}, admin)
            saved_cfg = next(g for g in ok_json("/api/admin/games", token=admin) if g["game_key"] == "lisie-oko")["settings"]
            check("admin: Lisie Oko rules saved and kept in bounds", saved_cfg["easy"]["points"] == 150 and saved_cfg["max_attempts"] <= 10, {k: saved_cfg[k] for k in ("max_attempts",)})
            check("admin: bad rules refused", request("/api/admin/games/lisie-oko", "PUT", {"enabled": True, "settings": {"easy": "x"}}, admin)[0] == 400)
            ok_json("/api/admin/games/lisie-oko/rescan", "POST", token=admin)
            check("admin: rescan queues every title", psql("SELECT count(*) FROM game_frame_scans") == "0")

            # --- statistics -------------------------------------------------------------
            stats = ok_json("/api/admin/analytics/games?range=7d", token=admin)
            check("stats: games per day and per level", sum(d["runs"] for d in stats["days"]) >= 3 and stats["games"] and stats["eye_accuracy"], {k: len(stats[k]) for k in ("days", "games", "players", "eye_accuracy")})
            status, csv, _ = request("/api/admin/analytics/export?section=games&format=csv&range=7d", token=admin, raw=True)
            check("stats: CSV export of the section", status == 200 and b"games" in csv, status)
            ok_json("/api/admin/analytics/settings", "PUT", {**ok_json("/api/admin/analytics/settings", token=admin), "anonymize": True}, admin)
            anon = ok_json("/api/admin/analytics/games?range=7d", token=admin)
            check("stats: anonymised player names", anon["anonymized"] and all(p["username"] not in ("ola", "lemon", "kid") for p in anon["players"]), [p["username"] for p in anon["players"]])

            # --- reset own scores -----------------------------------------------------------
            gone = ok_json("/api/games/me/reset", "POST", {"game": "flappy-fox", "confirm": "RESETUJ"}, ola)
            check("reset: own scores removed", gone["removed"] >= 1 and ok_json("/api/games/flappy-fox/board?difficulty=easy&mode=classic", token=ola).get("me") is None, gone)
            check("server log has no panics", "panicked" not in (root / "server.log").read_text(errors="replace"))
    finally:
        for p in procs:
            p.terminate()
            try:
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    total = len(report["checks"])
    print(json.dumps({"passed": total - len(report["failed"]), "total": total, "failed": report["failed"]}, ensure_ascii=False))
    print("PHASE38_SMOKE_OK" if not report["failed"] else "PHASE38_SMOKE_FAILED")
    sys.exit(0 if not report["failed"] else 1)


if __name__ == "__main__":
    main()
