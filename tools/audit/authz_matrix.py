"""Faza 48 (audit): the authorization matrix, measured on a test instance.

Starts lisek-server on a fresh database (never a real server), creates an
administrator, three ordinary accounts, API keys with the `stats` and `iptv`
scopes, a media token, a blocked device's token, a signed-out token, an
expired session and an account that must change its password; fills a films, a music and an ebooks
library with tiny generated files and gives the first account its own
objects (devices, sessions, a playlist, an annotation, a playback session).

Then every operation of the OpenAPI document is called once per identity:
anonymous, garbage token, user1, user2 (user1's objects), mustchange,
signed-out, expired, blocked device, media token (`?token=`), API key `stats`,
API key `iptv` (header and `?key=`), a key per scope of the bot API (Faza 52)
and one with all of them limited to one library, administrator (GET only: no destructive
calls). Results: a CSV of every status, and a JSON of the deviations from
the expected policy (2xx where it should be 401/403/404, and every 5xx).

Usage: python tools/audit/authz_matrix.py --server PATH --database-url URL --ffmpeg ffmpeg --out DIR
"""
import argparse, csv, io, json, os, re, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, uuid, zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from perf_server import free_port  # noqa: E402

RANDOM = "6d1f0c7e-3b49-4c1e-9a55-000000000001"
SKIP_USER_MUTATIONS = {  # would sign the test identities out mid-run
    ("POST", "/api/auth/logout"), ("POST", "/api/auth/sessions/revoke-others"), ("POST", "/api/auth/password"),
}
# What a media token is for: pictures, sound and book files in <img>/<audio>.
MEDIA_PATH = re.compile(r"/(poster|backdrop|logo|thumb|image|cover|avatar|stream|content|download|epub)$|/trickplay/\{sheet\}$|/page/\{\w+\}$|/frame/\{token\}$")
PUBLIC_PREFIXES = ("/api/auth/device/start", "/api/auth/device/token", "/api/status", "/api/health", "/api/setup/", "/api/auth/login", "/api/auth/refresh", "/api/auth/device-code",
                   "/api/client/hello", "/api/system/info", "/api/stats/summary", "/api/logs/client")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--ffmpeg", default="ffmpeg")
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    database = "lisek_audit_" + uuid.uuid4().hex[:10]
    admin_url = urllib.parse.urlsplit(args.database_url)
    db_url = urllib.parse.urlunsplit(admin_url._replace(path="/" + database))
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    psql = lambda sql: subprocess.run([args.psql, db_url, "-XqAt", "-c", sql], check=True, capture_output=True, text=True).stdout.strip()
    server = None
    failed = True
    notes = []
    try:
        with tempfile.TemporaryDirectory(prefix="lisek-audit-") as tmp:
            root = Path(tmp)
            films, music, books = root / "filmy", root / "muzyka", root / "ebooki"
            (films / "Lis (2020)").mkdir(parents=True)
            (music / "Artysta" / "Album").mkdir(parents=True)
            books.mkdir()
            subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=4", "-f", "lavfi", "-i", "sine=duration=4",
                            "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", str(films / "Lis (2020)" / "Lis (2020).mp4")], check=True)
            subprocess.run([args.ffmpeg, "-v", "error", "-f", "lavfi", "-i", "sine=duration=3", "-metadata", "title=Piosenka", "-metadata", "artist=Artysta",
                            "-metadata", "album=Album", "-c:a", "libmp3lame", str(music / "Artysta" / "Album" / "01 Piosenka.mp3")], check=True)
            with zipfile.ZipFile(books / "Ksiazka.epub", "w") as z:
                z.writestr("mimetype", "application/epub+zip", compress_type=zipfile.ZIP_STORED)
                z.writestr("META-INF/container.xml", '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
                z.writestr("OEBPS/content.opf", '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">x</dc:identifier><dc:title>Ksiazka</dc:title><dc:creator>Autor</dc:creator><dc:language>pl</dc:language></metadata><manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine></package>')
                z.writestr("OEBPS/c1.xhtml", '<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>c1</title></head><body><p>Tekst</p></body></html>')
            old = time.time() - 600
            for p in root.rglob("*.*"):
                os.utime(p, (old, old))
            port = free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_DISCOVERY": "off", "LISEK_HW_AUTODETECT": "0", "LISEK_FFMPEG": args.ffmpeg})
            server = subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT)

            def call(method, path, headers=None, body=None, timeout=20):
                h = dict(headers or {})
                data = None
                if body is not None:
                    h["Content-Type"] = "application/json"
                    data = json.dumps(body).encode()
                req = urllib.request.Request(base + path, method=method, headers=h, data=data)
                try:
                    r = urllib.request.urlopen(req, timeout=timeout)
                    if r.headers.get_content_type() == "text/event-stream":
                        # It has no end: that it opened is the answer.
                        r.close()
                        return r.status, b""
                    return r.status, r.read(5_000_000)
                except urllib.error.HTTPError as e:
                    return e.code, e.read(2000)
                except Exception as e:  # timeouts, resets
                    return -1, str(e).encode()

            def ok(method, path, token=None, body=None):
                h = {"Authorization": f'LisekMovie Token="{token}"'} if token else {}
                s, b = call(method, path, h, body)
                assert 200 <= s < 300, (method, path, s, b[:300])
                return json.loads(b) if b.strip() else None

            for _ in range(300):
                if call("GET", "/api/health")[0] == 200:
                    break
                time.sleep(0.1)
            pw = "Audit-" + uuid.uuid4().hex
            ok("POST", "/api/setup/finish", body={"database": {"host": admin_url.hostname, "port": admin_url.port or 5432, "database": database,
               "username": urllib.parse.unquote(admin_url.username or ""), "password": urllib.parse.unquote(admin_url.password or "")},
               "admin_username": "admin", "admin_password": pw, "ui_language": "pl"})

            def login(name, password, device):
                return ok("POST", "/api/auth/login", body={"username": name, "password": password, "client": "web", "device": device, "device_id": device})

            admin = login("admin", pw, "audit-admin")["token"]
            for name in ("user1", "user2", "user3", "restricted"):
                ok("POST", "/api/admin/users", admin, {"username": name, "password": pw})
            psql("UPDATE users SET must_change_password = false")
            ok("POST", "/api/admin/users", admin, {"username": "mustchange", "password": pw})
            expired = login("user2", pw, "u2-expired")["token"]
            psql("UPDATE sessions SET expires_at = now() - interval '1 hour' WHERE device_ref IN (SELECT id FROM devices WHERE device_key = 'u2-expired')")
            u1 = login("user1", pw, "u1-main")["token"]
            u1b = login("user1", pw, "u1-second")
            u2 = login("user2", pw, "u2-main")["token"]
            u3 = login("user3", pw, "u3-blocked")["token"]
            must = login("mustchange", pw, "must")["token"]
            out_token = login("user2", pw, "u2-out")["token"]
            call("POST", "/api/auth/logout", {"Authorization": f'LisekMovie Token="{out_token}"'})
            libs = {}
            for name, kind, path in (("Filmy", "movies", films), ("Muzyka", "music", music), ("Ebooki", "ebooks", books)):
                lib = ok("POST", "/api/admin/libraries", admin, {"name": name, "library_type": kind, "root_paths": [str(path)], "save_metadata_in_media_folder": False})
                libs[kind] = lib["id"]
                job = ok("POST", f"/api/admin/libraries/{lib['id']}/scan", admin, {})
                for _ in range(300):
                    if job["status"] in ("completed", "failed"):
                        break
                    time.sleep(0.2)
                    job = ok("GET", f"/api/admin/scan-jobs/{job['id']}", admin)
            ids = {"library_id": libs["movies"], "user_id": psql("SELECT id FROM users WHERE username='user1'")}
            ids["item_id"] = psql("SELECT id FROM media_items LIMIT 1")
            ids["track_id"] = psql("SELECT id FROM music_tracks LIMIT 1") if psql("SELECT to_regclass('music_tracks') IS NOT NULL") == "t" else RANDOM
            for table, key in (("music_albums", "album_id"), ("music_artists", "artist_id"), ("ebooks", "book_id"), ("ebook_files", "file_id")):
                try:
                    ids[key] = psql(f"SELECT id FROM {table} LIMIT 1") or RANDOM
                except subprocess.CalledProcessError:
                    ids[key] = RANDOM
                    notes.append(f"no table {table}")
            ids["device_id"] = psql(f"SELECT d.id FROM devices d JOIN sessions s ON s.device_ref = d.id JOIN users u ON u.id = s.user_id WHERE u.username='user1' AND d.device_key='u1-second' LIMIT 1") or RANDOM
            ids["auth_session_id"] = u1b.get("session_id") or psql("SELECT s.id FROM sessions s JOIN users u ON u.id=s.user_id WHERE u.username='user1' ORDER BY s.created_at DESC LIMIT 1")
            # user3's device blocked
            d3 = psql("SELECT d.id FROM devices d JOIN sessions s ON s.device_ref = d.id JOIN users u ON u.id = s.user_id WHERE u.username='user3' LIMIT 1")
            s, b = call("PUT", f"/api/admin/devices/{d3}/blocked", {"Authorization": f'LisekMovie Token="{admin}"'}, {"blocked": True})
            notes.append(f"block user3 device: {s}")
            media = ok("POST", "/api/auth/media-token", u1)["media_token"]
            # "restricted" sees only the music library (no films, no books).
            rid = psql("SELECT id FROM users WHERE username='restricted'")
            s, b = call("PUT", f"/api/admin/users/{rid}/restrictions", {"Authorization": f'LisekMovie Token="{admin}"'},
                        {"libraries": [libs["music"]], "max_age_rating": None, "block_unrated": False, "can_download": True})
            notes.append(f"restrict: {s}")
            restricted = login("restricted", pw, "restricted")["token"]
            key_stats = ok("POST", "/api/admin/api-keys", admin, {"name": "audit stats", "scopes": ["stats"], "limits": {"rate_limit": None}})
            key_iptv = ok("POST", "/api/admin/api-keys", admin, {"name": "audit iptv", "scopes": ["iptv"], "limits": {"rate_limit": None}})
            # Faza 52: one key per scope of the bot API (as the document names
            # them), and one with all of them limited to the music library.
            bot_scopes = sorted({scope for item in json.loads(call("GET", "/api/openapi.json", {"Authorization": f'LisekMovie Token="{admin}"'})[1].decode())["paths"].items()
                                 if item[0].startswith("/api/bot/") for op in item[1].values() for need in op.get("security", []) for scope in need.get("lisek_api_key", [])})
            assert bot_scopes, "the document names no scope of the bot API"
            free = {"rate_limit": None}
            bot_keys = {f"key_{scope}": ok("POST", "/api/admin/api-keys", admin, {"name": f"audit {scope}", "scopes": [scope], "limits": free})["key"] for scope in bot_scopes}
            bot_keys["key_music_only"] = ok("POST", "/api/admin/api-keys", admin, {"name": "audit music", "scopes": bot_scopes, "limits": {**free, "libraries": [libs["music"]]}})["key"]
            ks = key_stats.get("key") or key_stats.get("token") or key_stats.get("secret")
            ki = key_iptv.get("key") or key_iptv.get("token") or key_iptv.get("secret")
            ids["key_id"] = key_stats.get("id") or RANDOM
            # user1's own objects
            pl = call("POST", "/api/music/playlists", {"Authorization": f'LisekMovie Token="{u1}"'}, {"name": "u1 playlist", "track_ids": [ids["track_id"]]})
            ids["playlist_id"] = (json.loads(pl[1]).get("id") if pl[0] < 300 else None) or RANDOM
            vp = call("POST", "/api/playlists", {"Authorization": f'LisekMovie Token="{u1}"'}, {"name": "u1 films", "add": {"item_id": ids["item_id"]}})
            ids["video_playlist_id"] = json.loads(vp[1])["id"]
            an = call("POST", f"/api/ebooks/books/{ids['book_id']}/annotations", {"Authorization": f'LisekMovie Token="{u1}"'}, {"kind": "note", "locator": "epubcfi(/6/2)", "note": "u1 note"})
            ids["annotation_id"] = (json.loads(an[1]).get("id") if an[0] < 300 else None) or RANDOM
            pb = call("POST", f"/api/media/{ids['item_id']}/playback", {"Authorization": f'LisekMovie Token="{u1}"'}, {})
            ids["playback_session_id"] = (json.loads(pb[1]).get("session_id") if pb[0] < 300 else None) or RANDOM
            notes.append(f"fixtures: playlist {pl[0]}, annotation {an[0]}, playback {pb[0]}")
            # An own TV channel that plays the films library ("restricted" may not see it).
            channel = ok("POST", "/api/admin/tv/channels", admin, {"name": "Kanal", "timezone": "Europe/Warsaw", "quality": "480p"})
            ids["channel_id"] = channel["id"]
            slot = {"start_time": None, "start_mode": "strict", "days_of_week": 127, "source_kind": "library", "source_id": libs["movies"], "play_order": "chronological",
                    "mode": "flood", "count": None, "duration_minutes": None, "tail_mode": "offline", "pre_filler_id": None, "mid_filler_id": None, "post_filler_id": None,
                    "tail_filler_id": None, "title_override": None, "in_guide": True}
            ok("PUT", f"/api/admin/tv/channels/{channel['id']}/slots", admin, [slot])
            planned = ok("POST", f"/api/admin/tv/channels/{channel['id']}/rebuild", admin, {"mode": "reset"})
            notes.append(f"tv channel planned: {planned}")
            (out / "fixtures.json").write_text(json.dumps({**ids, "notes": notes}, indent=1))

            identities = {
                "anon": ({}, ""),
                "garbage": ({"Authorization": 'LisekMovie Token="AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"'}, ""),
                # user2 first: its calls on user1's objects come before user1's own deletes.
                "user2": ({"Authorization": f'LisekMovie Token="{u2}"'}, ""),
                "user1": ({"Authorization": f'LisekMovie Token="{u1}"'}, ""),
                "restricted": ({"Authorization": f'LisekMovie Token="{restricted}"'}, ""),
                "mustchange": ({"Authorization": f'LisekMovie Token="{must}"'}, ""),
                "signed_out": ({"Authorization": f'LisekMovie Token="{out_token}"'}, ""),
                "expired": ({"Authorization": f'LisekMovie Token="{expired}"'}, ""),
                "blocked_device": ({"Authorization": f'LisekMovie Token="{u3}"'}, ""),
                "media_token_u1": ({}, f"token={media}"),
                "key_stats": ({"X-Lisek-Api-Key": ks or ""}, ""),
                "key_iptv": ({"X-Lisek-Api-Key": ki or ""}, f"key={ki}"),
                **{name: ({"X-Lisek-Api-Key": key}, "") for name, key in bot_keys.items()},
                "admin": ({"Authorization": f'LisekMovie Token="{admin}"'}, ""),
            }
            anonymous_spec = call("GET", "/api/openapi.json")[0]
            assert anonymous_spec == 401, f"openapi.json without an account: {anonymous_spec}"
            spec = json.loads(call("GET", "/api/openapi.json", identities["admin"][0])[1].decode())

            def fill(path):
                segs = path.split("/")
                outp = []
                for i, s in enumerate(segs):
                    m = re.fullmatch(r"\{(\w+)\}", s)
                    if not m:
                        outp.append(s)
                        continue
                    n = m.group(1)
                    prev = segs[i - 1] if i else ""
                    if path == "/api/bot/images/{kind}/{id}":
                        v = "item" if n == "kind" else ids["item_id"]
                    elif n == "playlist_id" and path.startswith("/api/playlists/"):
                        v = ids["video_playlist_id"]
                    elif n == "session_id":
                        v = ids["playback_session_id"] if "/playback/" in path or "/tv/" in path or "/livetv/" in path else ids["auth_session_id"]
                    elif n in ("id",) and prev in ("users",):
                        v = ids["user_id"]
                    elif n in ("id",) and prev in ("media", "items"):
                        v = ids["item_id"]
                    elif n in ("id",) and prev == "api-keys":
                        v = ids["key_id"]
                    elif n == "id" and prev == "channels":
                        v = ids["channel_id"]
                    elif n == "id" and prev == "libraries":
                        v = ids["library_id"]
                    elif n in ids:
                        v = ids[n]
                    else:
                        v = {"season": "1", "file": "master.m3u8", "date": "2026-12-21", "kind": "poster", "key": "flappy-fox", "index": "0",
                             "page": "1", "sheet": "0", "item_type": "movie", "provider_key": "tmdb", "code": "ABCD-EFGH", "entry": "x",
                             "view_id": "x", "token": "x" * 20, "ticket": "x"}.get(n, RANDOM)
                    outp.append(str(v))
                return "/".join(outp)

            def synth(schema, name=""):
                """A plausible value for an OpenAPI schema (so a write gets past body validation)."""
                if "$ref" in schema:
                    return synth(spec["components"]["schemas"][schema["$ref"].rsplit("/", 1)[1]], name)
                for k in ("oneOf", "anyOf", "allOf"):
                    if k in schema:
                        options = [s for s in schema[k] if s.get("type") != "null"]
                        return synth(options[0], name) if k != "allOf" else {a: b for s in options for a, b in synth(s).items()}
                kind = schema.get("type")
                kind = next((k for k in kind if k != "null"), None) if isinstance(kind, list) else kind
                if "enum" in schema:
                    return schema["enum"][0]
                if kind == "object" or "properties" in schema:
                    need = schema.get("required", [])
                    return {k: synth(v, k) for k, v in schema.get("properties", {}).items() if k in need}
                if kind == "array":
                    return [synth(schema.get("items", {}), name)]
                if kind == "boolean":
                    return True
                if kind in ("integer", "number"):
                    return 1 if kind == "integer" else 0.5
                if schema.get("format") == "uuid":
                    return ids.get(name) or (ids["track_id"] if "track" in name else RANDOM)
                return "audit"

            bm = call("POST", f"/api/ebooks/books/{ids['book_id']}/annotations", identities["user1"][0], {"kind": "note", "locator": "epubcfi(/6/4)", "note": "u1"})
            valid = []
            for path, item in sorted(spec["paths"].items()):
                for method in ("post", "put", "patch"):
                    body = item.get(method, {}).get("requestBody", {}).get("content", {}).get("application/json", {}).get("schema")
                    if body is None or "{" not in path or path.startswith(("/api/admin/", "/api/setup")):
                        continue
                    for ident in ("user2", "restricted", "user1"):
                        st, b = call(method.upper(), fill(path), identities[ident][0], synth(body))
                        valid.append({"method": method.upper(), "path": path, "identity": ident, "status": st, "answer": b[:120].decode(errors="replace")})
            (out / "valid_bodies.json").write_text(json.dumps(valid, indent=1))
            notes.append(f"operations in OpenAPI: {sum(m in ('get','post','put','patch','delete') for i in spec['paths'].values() for m in i)}")

            rows = []
            for path, item in sorted(spec["paths"].items()):
                for method in ("get", "post", "put", "patch", "delete"):
                    if method not in item:
                        continue
                    M = method.upper()
                    concrete = fill(path)
                    for ident, (headers, query) in identities.items():
                        if ident == "admin" and M != "GET":
                            continue
                        if (M, path) in SKIP_USER_MUTATIONS and ident in ("user1", "user2", "mustchange", "restricted"):
                            continue
                        url = concrete + (("&" if "?" in concrete else "?") + query if query else "")
                        body = {} if M in ("POST", "PUT", "PATCH") else None
                        st, b = call(M, url, headers, body, timeout=15)
                        code = ""
                        try:
                            code = json.loads(b).get("error_code", "") if b[:1] == b"{" else ""
                        except Exception:
                            pass
                        rows.append({"method": M, "path": path, "identity": ident, "status": st, "error_code": code})
                    # the run must not lose its identities
                    if call("GET", "/api/auth/me", identities["user1"][0])[0] != 200:
                        u1 = login("user1", pw, "u1-main")["token"]
                        identities["user1"] = ({"Authorization": f'LisekMovie Token="{u1}"'}, "")
                        notes.append(f"user1 re-signed in after {M} {path}")
            with open(out / "matrix.csv", "w", newline="") as f:
                w = csv.DictWriter(f, fieldnames=["method", "path", "identity", "status", "error_code"])
                w.writeheader()
                w.writerows(rows)

            # The scope each operation of the bot API names; a poster opens to both.
            needs = {p: {s for need in item["get"].get("security", []) for s in need.get("lisek_api_key", [])} for p, item in spec["paths"].items() if p.startswith("/api/bot/")}
            needs = {p: v | ({"events:read"} if "/images/" in p else set()) for p, v in needs.items()}

            def public(path):
                return path.startswith(PUBLIC_PREFIXES) or path.startswith("/api/openapi")

            dev = []
            owned = re.compile(r"\{(session_id|device_id|playlist_id|annotation_id|bookmark_id|token)\}")
            for r in rows:
                p, i, s = r["path"], r["identity"], r["status"]
                good = 200 <= s < 400
                why = None
                if s >= 500 or s == -1:
                    why = "5xx or no answer"
                elif p.startswith("/api/bot/"):
                    opens = i == "key_music_only" or i.removeprefix("key_") in needs[p]
                    if good and not opens:
                        why = "bot API reached without its scope"
                    elif opens and s in (401, 403):
                        why = "the scope does not open its own address"
                    elif good and i == "key_music_only" and "/images/" in p:
                        why = "a key limited to the music library got another library's picture"
                elif not good:
                    continue
                elif p.startswith("/api/admin/") and i != "admin":
                    why = "admin route reached by a non-admin"
                elif p.startswith("/iptv/"):
                    if i != "key_iptv":
                        why = "IPTV route without the iptv key"
                elif i == "restricted" and re.search(r"\{(item_id|library_id|book_id|file_id)\}|/media/\{id\}", p) and "/music/" not in p:
                    why = "restricted account reached a hidden library's object"
                elif i in bot_keys and not p.startswith(PUBLIC_PREFIXES[:-2] + PUBLIC_PREFIXES[-1:]):
                    why = "a bot API key outside the bot API"
                elif public(p):
                    continue
                elif i in ("anon", "garbage", "signed_out", "expired", "blocked_device"):
                    why = "non-public route without a valid session"
                elif i == "key_stats" and not p.startswith("/api/stats"):
                    why = "stats key outside its scope"
                elif i == "key_iptv":
                    why = "iptv key outside /iptv"
                elif i == "media_token_u1" and r["method"] != "GET":
                    why = "media token on a write"
                elif i == "media_token_u1" and not MEDIA_PATH.search(p):
                    why = "media token on something that is no picture or media file"
                elif i == "user2" and owned.search(p):
                    why = "user2 on user1's object (IDOR?)"
                elif i == "mustchange" and not p.startswith(("/api/auth/me", "/api/auth/password")):
                    why = "must-change-password account used the API"
                if why:
                    dev.append({**r, "why": why})
            # Hidden library content in lists and search (restricted sees only music).
            film = psql("SELECT title FROM media_items LIMIT 1")
            for extra in (f"/api/media/{ids['item_id']}/seasons", f"/api/media/{ids['item_id']}/next", f"/api/media/{ids['item_id']}"):
                st, b = call("GET", extra, identities["restricted"][0])
                (out / ("restricted-" + re.sub(r"\W+", "_", extra)[:60] + ".json")).write_bytes(str(st).encode() + b" " + b[:20000])
            for path in ("/api/search?q=" + urllib.parse.quote(film), "/api/home", "/api/media/random", f"/api/libraries/{libs['movies']}/items", "/api/ebooks/books", "/api/games/lisie-oko/pool", "/api/tv/channels", "/api/tv/guide?hours=2"):
                st, b = call("GET", path, identities["restricted"][0])
                if path.startswith("/api/search") and b[:1] == b"{":  # the answer repeats the question
                    b = json.dumps({k: v for k, v in json.loads(b).items() if k != "query"}).encode()
                leak = film.encode() in b or b"Ksiazka" in b
                (out / ("restricted-" + re.sub(r"\W+", "_", path)[:60] + ".json")).write_bytes(b[:20000])
                rows.append({"method": "GET", "path": path, "identity": "restricted", "status": st, "error_code": "LEAK" if leak else ""})
                if leak:
                    dev.append({"method": "GET", "path": path, "identity": "restricted", "status": st, "error_code": "", "why": "hidden library content listed"})
            # Faza 52: the same for a key limited to the music library, against
            # one that sees everything (which must show the film: a real test).
            film_file = films / "Lis (2020)"
            for path in sorted(p for p in needs if "/images/" not in p and not p.endswith("/stream")):
                for name, (headers, _) in ((n, identities[n]) for n in bot_keys):
                    st, b = call("GET", path, headers)
                    if st == 200 and (str(film_file).encode() in b or b"user1" in b):
                        dev.append({"method": "GET", "path": path, "identity": name, "status": st, "error_code": "", "why": "a path or an account's name in the bot API"})
                    if st == 200 and name == "key_music_only" and (ids["item_id"].encode() in b or libs["movies"].encode() in b or b"Ksiazka" in b):
                        dev.append({"method": "GET", "path": path, "identity": name, "status": st, "error_code": "", "why": "another library's content for a limited key"})
            assert ids["item_id"].encode() in call("GET", "/api/bot/media/recent", identities["key_media:recent"][0])[1], "the film is in the bot API at all"
            # The hidden film, watched through the channel.
            st, b = call("POST", f"/api/tv/channels/{ids['channel_id']}/play", identities["restricted"][0], timeout=60)
            stream = json.loads(b).get("stream_url") if st == 200 else None
            lines, seg = [], (0, b"")
            for _ in range(40):
                lines = [l for l in call("GET", stream)[1].decode(errors="replace").splitlines() if l and not l.startswith("#")] if stream else []
                if lines or not stream:
                    break
                time.sleep(0.5)
            if lines:
                seg = call("GET", stream.rsplit("/", 1)[0] + "/" + lines[0])
            notes.append(f"restricted plays the hidden film's channel: play {st}, segment {seg[0]} {len(seg[1])} bytes")
            if st != 404:
                dev.append({"method": "POST", "path": "/api/tv/channels/{id}/play", "identity": "restricted", "status": st, "error_code": "", "why": "a hidden film's channel plays"})
            # Faza 49: a hidden film cannot be put into a playlist, nor found in one.
            st, b = call("POST", "/api/playlists", identities["restricted"][0], {"name": "x", "add": {"item_id": ids["item_id"]}})
            if st != 404:
                dev.append({"method": "POST", "path": "/api/playlists", "identity": "restricted", "status": st, "error_code": "", "why": "a hidden film went into a playlist"})
            for v in valid:
                if v["identity"] == "user2" and v["status"] < 400 and owned.search(v["path"]):
                    dev.append({**{k: v[k] for k in ("method", "path", "identity", "status")}, "error_code": "", "why": "a write on user1's object with a valid body"})
            (out / "deviations.json").write_text(json.dumps(dev, indent=1))
            log = (root / "server.log").read_text(errors="replace")
            (out / "server-panics.txt").write_text("\n".join(l for l in log.splitlines() if "panicked" in l))
            print(json.dumps({"operations": len({(r['method'], r['path']) for r in rows}), "calls": len(rows), "deviations": len(dev),
                              "by_reason": {k: sum(1 for d in dev if d["why"] == k) for k in sorted({d["why"] for d in dev})}, "notes": notes}, indent=1))
            for d in dev:
                print("DEVIATION", d["identity"], d["method"], d["path"], d["status"], d["why"])
            failed = bool(dev)  # no known exceptions (Faza 49)
    finally:
        if server:
            server.terminate()
            try:
                server.wait(10)
            except subprocess.TimeoutExpired:
                server.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
