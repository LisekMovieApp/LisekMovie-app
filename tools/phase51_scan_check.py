#!/usr/bin/env python3
"""Faza 51: a large library in many naming conventions, and what a scan
writes to the log. Generated files only, a throw-away database, no network.

names (always)
    --files (5000) empty files: series and films in Latin, Cyrillic, Greek,
    Japanese, Korean and Arabic, folders and file names spelled differently
    (letter case, accents, dots, underscores, no spaces, NFC and NFD), scene
    names, ids in names, specials, two-episode files, remakes with years.
    ffprobe is a stand-in that answers at once. Checked: every folder is one
    series, no series twice, a scan stopped half-way and taken up again, a
    second scan that changes nothing, the API answering meanwhile, memory.

log (with --ffmpeg and --ffprobe)
    Real small files: damaged H.264 and HEVC (thousands of decoder messages),
    chapters behind the end of the picture, a file that is no film, titles
    six providers do not know, items without pictures. Checked: WARN and
    ERROR lines of the server's log, and that the real error is still there.

--old-server runs both on another build first and prints its numbers next to
the new ones (its results are not checked).

    python tools/phase51_scan_check.py --server …/lisek-server \\
        --database-url postgres://user:pass@localhost/postgres \\
        [--ffmpeg ffmpeg --ffprobe ffprobe] [--old-server …] [--out folder]
"""
import argparse, http.server, json, os, random, re, statistics, subprocess, sys, tempfile, threading, time, unicodedata, urllib.error, urllib.parse, urllib.request, uuid
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from perf_server import free_port  # noqa: E402

PROVIDERS = ("tmdb", "tvdb", "anilist", "anidb", "anisearch", "omdb", "imdb")

# Two words make a title; no two shows of a run share both.
WORDS = {
    "pl": (["Złomowisko", "Ciężarówka", "Chłopaki", "Śledztwo", "Żołnierze"], ["Łąka", "Źródło", "Mgła", "Północ", "Wieża"]),
    "cs": (["Čtyři", "Příběh", "Železná"], ["Růže", "Šlechta", "Ďábel"]),
    "de": (["Größe", "Über", "Schöne"], ["Straße", "Mädchen", "Köln"]),
    "fr": (["Été", "Forêt", "Garçon"], ["Ça", "Noël", "Élève"]),
    "es": (["Niño", "Corazón", "Montaña"], ["Año", "Débil", "Águila"]),
    "tr": (["Işık", "Güneş", "Yağmur"], ["Çiçek", "Şehir", "Gölge"]),
    "vi": (["Đường", "Người"], ["Biển", "Trời"]),
    "en": (["Hidden", "Broken", "Silent"], ["Harbour", "Garden", "Signal"]),
    "ru": (["Ёлка", "Дорога", "Чёрный"], ["Йод", "Река", "Лес"]),
    "el": (["Ήλιος", "Θάλασσα"], ["Νύχτα", "Άνεμος"]),
    "ja": (["東京", "ガンダム", "ドラゴン"], ["物語", "がくえん", "ポケット"]),
    "ko": (["한국", "바다"], ["이야기", "겨울"]),
    "ar": (["مدينة", "ليل"], ["القمر", "النور"]),
}


def plain(text):
    """As people type it without their keyboard: no accents."""
    text = "".join({"ł": "l", "Ł": "L", "ß": "ss", "đ": "d", "Đ": "D", "ı": "i", "ø": "o"}.get(c, c) for c in text)
    return unicodedata.normalize("NFC", "".join(c for c in unicodedata.normalize("NFD", text) if not unicodedata.combining(c)))


def spellings(title):
    nfd = unicodedata.normalize("NFD", title)
    out = [title, nfd, title.lower(), title.upper() if "ß" not in title and "ı" not in title else title, title.replace(" ", "."), title.replace(" ", "_"), title.replace(" ", ""), title.replace(" ", " - ")]
    # Accents are letters of their own in Japanese and Korean.
    if all(ord(c) < 0x2000 for c in title):
        out.append(plain(title))
    return out


def episode_name(rng, title, season, number, style):
    tail = rng.choice(["", " 1080p WEB-DL x264-GRP", " [1080p]", " (DVDRip)", ".720p.HDTV.x265-GRP", " - Tytuł odcinka"])
    ending = rng.choice([".mkv", ".mp4", ".MKV"])
    if style == 0:
        return f"{title} S{season:02}E{number:02}{tail}{ending}"
    if style == 1:
        return f"{title}.{season}x{number:02}{tail}{ending}"
    if style == 2:
        return f"{title} - s{season:02}e{number:02}{tail}{ending}"
    if style == 3:
        return f"{number:02}{' - ' + title if rng.random() < .5 else ''}{ending}"
    if style == 4:
        return f"[Grupa] {title} - S{season:02}E{number:02}{tail}{ending}"
    return f"S{season:02}E{number:02}{tail}{ending}"


def make_names(root, files, seed=51):
    """The tree: (folder of a series -> files), films, both expected counts."""
    rng = random.Random(seed)
    titles = [f"{a} {b}" for first, second in WORDS.values() for a in first for b in second]
    titles += [f"{t} {n}" for n in (2, 3) for t in titles]
    rng.shuffle(titles)
    shows, films = root / "seriale", root / "filmy"
    folders, made = [], 0
    season_dir = ["Season {:02}", "Season {}", "Sezon {}", "Staffel {}", "Saison {}", "Temporada {}", "S{:02}", "시즌 {}", "シーズン{}", "Сезон {}"]
    wanted = files * 4 // 5

    def write(path):
        nonlocal made
        path.parent.mkdir(parents=True, exist_ok=True)
        if not path.exists():
            path.touch()
            os.utime(path, (1_600_000_000 + made * 60,) * 2)
            made += 1

    index = 0
    while made < wanted:
        title = titles[index % len(titles)] + ("" if index < len(titles) else f" {index}")
        index += 1
        folder = rng.choice([title, unicodedata.normalize("NFD", title), title.replace(" ", "_"), title + " (2015)", title + " [imdbid-tt%07d]" % (1000000 + index), title + " {tvdb-%d}" % (70000 + index)])
        folders.append(folder)
        style, seasons, per = rng.randrange(6), rng.randint(1, 4), rng.randint(4, 14)
        dirs = rng.choice(season_dir)
        flat = style not in (3,) and rng.random() < .2
        for season in range(1, seasons + 1):
            for number in range(1, per + 1):
                place = shows / folder if flat else shows / folder / dirs.format(season)
                spelled = rng.choice(spellings(title))
                # "10 - Title - 2" says 10 and 2: nobody could tell which.
                write(place / episode_name(rng, title if style == 3 and " - " in spelled else spelled, season, number, style))
        if rng.random() < .3:
            write(shows / folder / "Specials" / f"{title} S00E01.mkv")
    # Two series of one name, told apart by the year of their folders.
    for year in (1978, 2004):
        folders.append(f"Ten sam tytuł ({year})")
        for number in range(1, 4):
            write(shows / folders[-1] / "Season 1" / f"Ten sam tytuł S01E{number:02}.mkv")
    n = 0
    while made < files:
        title, year = titles[n % len(titles)], 1950 + n % 70 + n // len(titles)
        n += 1
        spelled = rng.choice(spellings(title)[:2] + [title.replace(" ", ".")])
        write(films / f"{title} ({year})" / f"{spelled} ({year}){rng.choice(['', ' 1080p', ' [tmdbid-%d]' % n])}.mkv")
    return shows, films, len(folders), n, made


class Nowhere(http.server.BaseHTTPRequestHandler):
    """Every provider at once: signs in, knows nothing."""

    def answer(self):
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        text = json.dumps({"data": {"token": "t"}} if self.command == "POST" and "login" in self.path else {"results": [], "data": [], "Response": "False", "Error": "Movie not found!", "d": []}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(text)))
        self.end_headers()
        self.wfile.write(text)

    do_GET = do_POST = answer

    def log_message(self, *_):
        pass


class Instance:
    """One server on a database of its own."""

    def __init__(self, args, binary, tmp, name, extra):
        self.args, self.root, self.extra = args, Path(tmp) / name, extra
        self.root.mkdir()
        self.database = "lisek_p51s_" + uuid.uuid4().hex[:12]
        self.db_url = urllib.parse.urlunsplit(urllib.parse.urlsplit(args.database_url)._replace(path="/" + self.database))
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {self.database}"], check=True)
        self.start(binary)
        password = "Haslo-" + uuid.uuid4().hex
        self.call("/api/setup/finish", "POST", {"admin_username": "lemon", "admin_password": password, "ui_language": "pl"})
        self.token = self.call("/api/auth/login", "POST", {"username": "lemon", "password": password})["token"]

    def start(self, binary):
        """Starts a server on this database and its settings folder."""
        port = free_port()
        self.base, self.token = f"http://127.0.0.1:{port}", getattr(self, "token", None)
        env = {k: v for k, v in os.environ.items() if not k.startswith("LISEK_")}
        env |= {"DATABASE_URL": self.db_url, "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(self.root / "config"), "LISEK_DISCOVERY": "off", "LISEK_HW_AUTODETECT": "0",
                "LISEK_SETUP_CODE": "off"} | self.extra
        self.proc = subprocess.Popen([binary], cwd=self.root, env=env, stdout=open(self.root / "server.log", "a"), stderr=subprocess.STDOUT)
        for _ in range(300):
            try:
                self.call("/api/health")
                break
            except OSError:
                time.sleep(.1)

    def settled(self):
        """Waits for the check of the libraries; returns its summary."""
        while (summary := self.call("/api/admin/library-health/summary"))["check"]["running"]:
            time.sleep(.2)
        return summary

    def call(self, path, method="GET", data=None, timeout=60):
        headers = {"Content-Type": "application/json"} | ({"Authorization": f'LisekMovie Token="{self.token}"'} if self.token else {})
        req = urllib.request.Request(self.base + path, method=method, headers=headers, data=None if data is None else json.dumps(data).encode())
        with urllib.request.urlopen(req, timeout=timeout) as r:
            body = r.read()
            return json.loads(body) if body and "json" in r.headers.get("Content-Type", "") else body

    def status(self, path):
        try:
            self.call(path, timeout=120)
            return 200
        except urllib.error.HTTPError as e:
            return e.code

    def psql(self, sql):
        return subprocess.run([self.args.psql, self.db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()

    def providers(self, on):
        for p in self.call("/api/admin/providers"):
            enabled = p["provider_key"] in on
            self.call(f"/api/admin/providers/{p['provider_key']}", "PUT", {"enabled": enabled, "priority": p["priority"]})
            if enabled and p.get("requires_api_key", True):
                try:
                    self.call(f"/api/admin/providers/{p['provider_key']}/key", "PUT", {"api_key": "dobry-klucz-testowy"})
                except urllib.error.HTTPError:
                    pass

    def library(self, name, kind, folder):
        return self.call("/api/admin/libraries", "POST", {"name": name, "library_type": kind, "root_paths": [str(folder)], "save_metadata_in_media_folder": False})["id"]

    def scan(self, library, stop_when=None):
        started = time.time()
        job = self.call(f"/api/admin/libraries/{library}/scan", "POST", {})
        while job["status"] in ("queued", "running"):
            time.sleep(.1)
            job = self.call(f"/api/admin/scan-jobs/{job['id']}")
            if stop_when and stop_when(job):
                self.call(f"/api/admin/scan-jobs/{job['id']}/cancel", "POST", {})
                stop_when = None
        return job, time.time() - started

    def memory(self):
        text = Path(f"/proc/{self.proc.pid}/status").read_text()
        return round(int(re.search(r"VmHWM:\s+(\d+)", text).group(1)) / 1024)

    def lines(self):
        """The file log's lines by level."""
        out = {}
        for path in (self.root / "config" / "logs").glob("*"):
            for line in path.read_text(errors="replace").splitlines():
                level = re.search(r"\b(ERROR|WARN|INFO|DEBUG)\b", re.sub(r"\x1b\[[0-9;]*m", "", line)[:80])
                if level:
                    out.setdefault(level.group(1), []).append(line)
        return out

    def close(self):
        self.proc.terminate()
        self.proc.wait(timeout=30)
        subprocess.run([self.args.psql, self.args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {self.database} WITH (FORCE)"], check=False)


FAKE_PROBE = """#!/bin/sh
cat <<'JSON'
{"streams":[{"index":0,"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"pix_fmt":"yuv420p","avg_frame_rate":"24/1"},{"index":1,"codec_type":"audio","codec_name":"aac","channels":2}],"format":{"duration":"1400.0","format_name":"matroska,webm","bit_rate":"4000000"},"chapters":[]}
JSON
"""


def names(args, binary, tmp, name, tree, new):
    shows, films, expected, film_count, total = tree
    probe = Path(tmp) / "ffprobe"
    probe.write_text(FAKE_PROBE)
    probe.chmod(0o755)
    # No ffmpeg: an empty file has no picture to make thumbnails of.
    server = Instance(args, binary, tmp, name, {"LISEK_FFPROBE": str(probe), "LISEK_FFMPEG": "/nie/ma/ffmpeg"})
    out, waits, over = {}, [], threading.Event()
    try:
        if new:
            trial = server.library("Próba", "tv_shows", shows)
            job, _ = server.scan(trial, lambda j: j["phase"] == "probing" or (j["phase"] == "saving" and j["phase_done"] > 100))
            out["cancelled"] = job["status"]
            held = lambda: server.psql(f"SELECT count(*) || ' ' || count(*) FILTER (WHERE probed_at IS NOT NULL) FROM media_items WHERE library_id = '{trial}'").split()
            out["when_cancelled"] = [int(n) for n in held()]
            job, _ = server.scan(trial)
            out["taken_up_again"] = [job["status"], *[int(n) for n in held()]]
            server.call(f"/api/admin/libraries/{trial}", "DELETE")
        tv, movies = server.library("Seriale", "tv_shows", shows), server.library("Filmy", "movies", films)

        def visitor():
            while not over.wait(.05):
                began = time.time()
                server.call("/api/home")
                waits.append(time.time() - began)

        thread = threading.Thread(target=visitor)
        thread.start()
        job, out["seconds_series"] = server.scan(tv)
        second, out["seconds_films"] = server.scan(movies)
        over.set()
        thread.join()
        out["status"] = [job["status"], second["status"]]
        out["api_ms_p50"], out["api_ms_max"] = round(statistics.median(waits) * 1000), round(max(waits) * 1000)
        out["files"] = int(server.psql("SELECT count(*) FROM media_items"))
        out["series"] = int(server.psql("SELECT count(*) FROM series WHERE episode_count > 0"))
        out["series_expected"] = expected
        cut = len(str(shows)) + 2
        folder = f"split_part(substr(m.file_path, {cut}), '/', 1)"
        per_folder = f"SELECT {folder} AS f, count(DISTINCT e.series_id) AS n FROM episodes e JOIN media_items m ON m.id = e.media_item_id GROUP BY 1"
        out["folders_with_several_series"] = int(server.psql(f"SELECT count(*) FROM ({per_folder}) x WHERE n > 1"))
        out["series_over_several_folders"] = int(server.psql(f"SELECT count(*) FROM (SELECT e.series_id FROM episodes e JOIN media_items m ON m.id = e.media_item_id GROUP BY 1 HAVING count(DISTINCT {folder}) > 1) x"))
        state = "SELECT md5(string_agg(m.id::text || m.title || m.file_path || coalesce(e.series_id::text, ''), ',' ORDER BY m.id)) FROM media_items m LEFT JOIN episodes e ON e.media_item_id = m.id"
        before = server.psql(state)
        _, again = server.scan(tv)
        out["seconds_second_scan"] = again
        out["second_scan_changes_nothing"] = server.psql(state) == before
        if new:
            server.settled()
            out["certain_duplicate_series"] = int(server.psql("SELECT count(*) FROM library_issues WHERE kind = 'duplicate_series' AND status = 'open' AND confidence = 'high'"))
            out["unplaced"] = server.psql("SELECT coalesce(string_agg(file_path, ' | '), '') FROM (SELECT file_path FROM scan_unplaced LIMIT 5) x")
        out["memory_mb"] = server.memory()
        out["log"] = {level: len(lines) for level, lines in server.lines().items()}
        out["film_items"] = [int(server.psql("SELECT count(*) FROM media_items WHERE item_type = 'movie'")), film_count]
        out["written"] = total
    finally:
        over.set()
        server.close()
    return {k: round(v, 2) if isinstance(v, float) else v for k, v in out.items()}


def upgrade(args, tmp, tree):
    """A library the old build scanned, then this build on the same database:
    what an administrator does about its duplicates."""
    shows, _, expected, _, _ = tree
    server = Instance(args, args.old_server, tmp, "upgrade", {"LISEK_FFPROBE": str(Path(tmp) / "ffprobe"), "LISEK_FFMPEG": "/nie/ma/ffmpeg"})
    count = lambda: int(server.psql("SELECT count(*) FROM series WHERE episode_count > 0"))
    try:
        library = server.library("Seriale", "tv_shows", shows)
        server.scan(library)
        # Somebody has watched the first episode of every series.
        server.psql("INSERT INTO user_media_state (user_id, item_id, position_seconds, duration_seconds, watched) "
                    "SELECT u.id, s.representative_item_id, 0, 1400, true FROM users u, series s WHERE s.episode_count > 0")
        out = {"old_series": count(), "expected": expected, "watched": int(server.psql("SELECT count(*) FROM user_media_state WHERE watched"))}
        server.proc.terminate()
        server.proc.wait(timeout=30)
        server.start(args.server)
        out["series_after_update"] = count()
        # The steps of docs/NAZEWNICTWO.md: a scan, the panel, "merge all".
        server.scan(library)
        out["series_after_first_scan"] = count()
        out["certain"] = server.settled()["certain_duplicates"]
        began = time.time()
        rounds = 0
        while rounds < 5:
            rounds += 1
            ids = [i["id"] for offset in (0, 200, 400) for i in server.call(f"/api/admin/library-health?group=duplicates&limit=200&offset={offset}")["issues"] if i["confidence"] == "high" and i["kind"] != "same_file"]
            if not ids:
                break
            done = server.call("/api/admin/library-health/merge-all", "POST", {"ids": ids, "without_backup": True}, timeout=900)
            out.setdefault("merged", []).append([done["merged"], len(ids), sorted({r["error"] for r in done["results"] if r["error"]})])
            out["backup"] = bool(done["backup"])
            server.settled()
        out["seconds_merging"] = round(time.time() - began, 1)
        out["series_after_merging"] = count()
        job, _ = server.scan(library)
        summary = server.settled()
        out |= {"scan": job["status"], "series_after_scan": count(), "certain_left": summary["certain_duplicates"], "kinds_left": summary["kinds"],
                "watched_after": int(server.psql("SELECT count(*) FROM user_media_state WHERE watched")),
                "errors": len(server.lines().get("ERROR", []))}
        return out
    finally:
        server.close()


def make_noisy(args, root):
    """A small library whose files give a decoder something to say."""
    run = lambda *a: subprocess.run([args.ffmpeg, "-v", "error", "-y", *a], check=True)
    root.mkdir()
    films, shows = root / "filmy", root / "seriale"
    rng = random.Random(51)
    source = ["-f", "lavfi", "-i", "testsrc2=size=640x360:rate=24:duration=60"]
    for codec, extra in (("libx265", ["-x265-params", "keyint=48:log-level=none"]), ("libx264", ["-g", "48"])):
        clean = root / f"{codec}.mkv"
        run(*source, "-c:v", codec, "-preset", "ultrafast", *extra, str(clean))
        for number in range(1, 5):
            data = bytearray(clean.read_bytes())
            for at in range(20_000 + number, len(data) - 20_000, 4_000):
                data[at] ^= rng.randrange(1, 256)
            path = shows / "Uszkodzony serial" / "Season 1" / f"Uszkodzony serial S01E{number + (4 if codec == 'libx264' else 0):02}.mkv"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
    # Chapters behind the last picture: the sound goes on without it.
    marks = root / "chapters.txt"
    marks.write_text(";FFMETADATA1\n" + "".join(f"[CHAPTER]\nTIMEBASE=1/1\nSTART={s}\nEND={s + 10}\ntitle=R{s}\n" for s in range(0, 60, 10)))
    for number in range(1, 4):
        path = films / f"Rozdzialy {number} (200{number})" / f"Rozdzialy {number} (200{number}) [imdbid-tt133703{number}].mkv"
        path.parent.mkdir(parents=True)
        run("-f", "lavfi", "-i", "testsrc2=size=320x180:rate=12:duration=20", "-f", "lavfi", "-i", "sine=duration=60", "-i", str(marks), "-map", "0:v", "-map", "1:a", "-map_metadata", "2",
            "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", str(path))
    broken = films / "To nie film (2005)" / "To nie film (2005).mkv"
    broken.parent.mkdir(parents=True)
    broken.write_bytes(b"to nie jest film" * 4096)
    small = root / "small.mkv"
    run("-f", "lavfi", "-i", "testsrc2=size=320x180:rate=12:duration=4", "-c:v", "libx264", "-preset", "ultrafast", str(small))
    for number in range(20):
        path = films / f"Nieznany film {number} ({1980 + number})" / f"Nieznany film {number} ({1980 + number}).mkv"
        path.parent.mkdir(parents=True)
        path.write_bytes(small.read_bytes())
    for path in root.rglob("*.mkv"):
        os.utime(path, (time.time() - 900,) * 2)
    return shows, films


def log(args, binary, tmp, name, tree, provider_port):
    extra = {"LISEK_FFMPEG": args.ffmpeg, "LISEK_FFPROBE": args.ffprobe, "LISEK_ALLOW_LOCAL_DOWNLOADS": "1"}
    extra |= {f"LISEK_PROVIDER_URL_{p.upper()}": f"http://127.0.0.1:{provider_port}" for p in PROVIDERS}
    server = Instance(args, binary, tmp, name, extra)
    try:
        server.providers(("tmdb", "tvdb", "anilist", "omdb", "anidb", "anisearch"))
        shows, films = tree
        for library in (server.library("Seriale", "tv_shows", shows), server.library("Filmy", "movies", films)):
            server.scan(library)
        # What a browser asks for when somebody looks through the library.
        items, chapters = server.psql("SELECT id FROM media_items ORDER BY id").split(), []
        for item in items:
            for picture in ("poster", "backdrop", "logo"):
                server.status(f"/api/media/{item}/{picture}")
            details = server.call(f"/api/media/{item}/details")
            for chapter in details.get("chapters", []):
                if chapter.get("image_url"):
                    chapters.append(server.status(chapter["image_url"]))
        # Thumbnails are made in the background after a scan.
        last = -1
        for _ in range(60):
            time.sleep(3)
            now = int(server.psql("SELECT count(*) FROM media_trickplay WHERE status IN ('ready', 'failed')"))
            if now == last and now >= len(items) - 1:
                break
            last = now
        found = server.lines()
        kinds = {}
        for level in ("ERROR", "WARN"):
            for line in found.get(level, []):
                text = re.sub(r"\x1b\[[0-9;]*m", "", line)
                what = re.sub(r"0x[0-9a-f]+|[0-9a-f-]{36}|\d+|/\S+", "#", text.split(level, 1)[1])[:90].strip()
                kinds[(level, what)] = kinds.get((level, what), 0) + 1
        return {
            "lines": {level: len(found.get(level, [])) for level in ("ERROR", "WARN", "INFO")},
            "most": [f"{n}x {level} {what}" for (level, what), n in sorted(kinds.items(), key=lambda k: -k[1])[:12]],
            "encoder_lines": sum("mjpeg" in line or "Nothing was written" in line for level in ("ERROR", "WARN") for line in found.get(level, [])),
            "chapter_pictures": [chapters.count(200), len(chapters)],
            "broken_file_lines": sum("To nie film" in line for level in ("ERROR", "WARN") for line in found.get(level, [])),
            "panics": "panicked" in (server.root / "server.log").read_text(errors="replace"),
        }
    finally:
        server.close()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--old-server")
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--files", type=int, default=5000)
    ap.add_argument("--ffmpeg")
    ap.add_argument("--ffprobe")
    ap.add_argument("--max-seconds", type=float, default=300, help="for one scan of the series")
    ap.add_argument("--only", choices=("names", "log"))
    ap.add_argument("--out")
    args = ap.parse_args()
    if args.only == "log" and not (args.ffmpeg and args.ffprobe):
        ap.error("--only log needs --ffmpeg and --ffprobe")
    failed, total = [], 0

    def check(name, ok, detail=None):
        nonlocal total
        total += 1
        if not ok:
            failed.append(name)
        print(("ok   " if ok else "FAIL ") + name + ("" if ok or detail is None else f"  {str(detail)[:600]}"), flush=True)

    report = {}
    binaries = ([("old", args.old_server)] if args.old_server else []) + [("new", args.server)]
    with tempfile.TemporaryDirectory(prefix="lisek-p51s-") as tmp:
        if args.only != "log":
            tree = make_names(Path(tmp) / "nazwy", args.files)
            for which, binary in binaries:
                r = report[f"names_{which}"] = names(args, binary, tmp, f"names-{which}", tree, which == "new")
                print(f"{which}: " + json.dumps(r, ensure_ascii=False), flush=True)
            check("names: every file is an item", r["files"] == r["written"], [r["files"], r["written"], r["unplaced"]])
            check("names: one series for every folder", r["series"] == r["series_expected"] and not r["folders_with_several_series"] and not r["series_over_several_folders"], r)
            check("names: every film once", r["film_items"][0] == r["film_items"][1], r["film_items"])
            check("names: the check finds no certain duplicate", r["certain_duplicate_series"] == 0, r["certain_duplicate_series"])
            saved, probed = r["when_cancelled"]
            check("names: a scan stops when asked, keeps what it has", r["cancelled"] == "cancelled" and saved > 0 and probed < saved, [r["cancelled"], saved, probed])
            whole = args.files - r["film_items"][1]
            check("names: the next one does the rest", r["taken_up_again"] == ["completed", whole, whole], r["taken_up_again"])
            check("names: both libraries are scanned to the end", r["status"] == ["completed", "completed"], r["status"])
            check("names: a second scan changes nothing", r["second_scan_changes_nothing"])
            check(f"names: within {args.max_seconds:g} s", r["seconds_series"] <= args.max_seconds, r["seconds_series"])
            check("names: the API answers meanwhile", r["api_ms_p50"] < 500 and r["api_ms_max"] < 5000, [r["api_ms_p50"], r["api_ms_max"]])
            check("names: no noise in the log", r["log"].get("ERROR", 0) == 0 and r["log"].get("WARN", 0) < 20, r["log"])
            if args.old_server:
                r = report["upgrade"] = upgrade(args, tmp, tree)
                print("upgrade: " + json.dumps(r, ensure_ascii=False), flush=True)
                check("upgrade: the update itself merges nothing", r["series_after_update"] == r["old_series"], r)
                check("upgrade: after merging and a scan one series for every folder", r["series_after_scan"] == r["expected"] and r["certain_left"] == 0, r)
                check("upgrade: nothing watched is lost", r["watched_after"] >= r["expected"], r)
        if args.only != "names" and args.ffmpeg and args.ffprobe:
            provider = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Nowhere)
            threading.Thread(target=provider.serve_forever, daemon=True).start()
            tree = make_noisy(args, Path(tmp) / "log")
            for which, binary in binaries:
                r = report[f"log_{which}"] = log(args, binary, tmp, f"log-{which}", tree, provider.server_port)
                print(f"{which}: " + json.dumps(r, ensure_ascii=False, indent=1), flush=True)
            provider.shutdown()
            check("log: at most one line a file that has something to say", r["lines"]["WARN"] + r["lines"]["ERROR"] <= 30, r["lines"])
            check("log: the chapters behind the end of the picture make no error", r["encoder_lines"] == 0, r["encoder_lines"])
            check("log: the file that is no film is named", 1 <= r["broken_file_lines"] <= 2, r["broken_file_lines"])
            check("log: no panics", not r["panics"])
    if args.out:
        Path(args.out).mkdir(parents=True, exist_ok=True)
        (Path(args.out) / "phase51_scan.json").write_text(json.dumps(report, ensure_ascii=False, indent=1))
    print(json.dumps({"passed": total - len(failed), "total": total, "failed": failed}, ensure_ascii=False))
    print("PHASE51_SCAN_FAILED" if failed else "PHASE51_SCAN_OK")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
