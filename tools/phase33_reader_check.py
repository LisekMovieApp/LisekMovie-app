"""Faza 33 — the e-book readers on the real built web app and server, in
headless Chromium, with the real pdf.js and epub.js (no mocks).

For every native format (EPUB, PDF, CBZ, TXT, FB2, HTML) a small real file
is put in an e-book library and opened in the reader. Checked per format:
no download starts, the content is drawn (a known sentence in the EPUB /
HTML / FB2 / TXT frame, a non-blank PDF canvas, a loaded comic page), the
table of contents of the EPUB arrived, no error in the console. Then the
"Pobierz" link must download. Screenshots go to --shots.

    python3 tools/phase33_reader_check.py --server target/debug/lisek-server \
        --database-url postgres://u:p@localhost/postgres --ffmpeg $(which ffmpeg) \
        --web LisekMovie-Frontend --shots /tmp/shots

Prints one JSON line; exits 1 when a format fails.
"""
import argparse, json, os, subprocess, sys, tempfile, time, urllib.parse, urllib.request, uuid, zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from phase20_smoke import scan  # noqa: E402
from phase31_browser_probe import free_port, make_pdf  # noqa: E402
from perf_server import wait_js  # noqa: E402

SENTENCE = "Wokulski stał na peronie i patrzył"


def make_epub(path: Path):
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip", compress_type=zipfile.ZIP_STORED)
        z.writestr("META-INF/container.xml", '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
        z.writestr("OEBPS/content.opf", '<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">lalka-1</dc:identifier><dc:title>Lalka</dc:title><dc:creator>Bolesław Prus</dc:creator><dc:language>pl</dc:language></metadata>'
                   '<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="c2.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>')
        z.writestr("OEBPS/nav.xhtml", '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Spis</title></head><body><nav epub:type="toc"><ol><li><a href="c1.xhtml">Rozdział pierwszy</a></li><li><a href="c2.xhtml">Rozdział drugi</a></li></ol></nav></body></html>')
        for n, text in ((1, SENTENCE), (2, "Izabela czekała w salonie.")):
            z.writestr(f"OEBPS/c{n}.xhtml", f'<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>R{n}</title></head><body><h1>Rozdział {n}</h1><p>{text}.</p></body></html>')


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--database-url", required=True)
    ap.add_argument("--psql", default="psql")
    ap.add_argument("--ffmpeg", required=True)
    ap.add_argument("--web", required=True)
    ap.add_argument("--node", default="node")
    ap.add_argument("--shots", default=None)
    ap.add_argument("--stale-progress", action="store_true", help="save a reading position the file does not have (an old CFI, page 999) before opening")
    ap.add_argument("--channel", help="'chromium' = the full browser (new headless, with its PDF viewer) instead of the headless shell")
    ap.add_argument("--dev", action="store_true", help="the web app from `vite dev` (needs the API on 127.0.0.1:8080, as vite.config.ts proxies)")
    ap.add_argument("--client-nav", action="store_true", help="open each reader through the library and the book page, as a user does")
    args = ap.parse_args()
    shots = Path(args.shots) if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)

    database = "lisek_p33_" + uuid.uuid4().hex[:12]
    admin = urllib.parse.urlsplit(args.database_url)
    subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"CREATE DATABASE {database}"], check=True)
    procs = []
    report = {"formats": {}, "failed": []}
    try:
        with tempfile.TemporaryDirectory(prefix="lisek-p33-") as tmp:
            root = Path(tmp)
            shelf = root / "ebooks"
            shelf.mkdir()
            make_epub(shelf / "Prus - Lalka.epub")
            # An EPUB epub.js cannot open (the package file is missing): the
            # reader must end with an error, not a blank page for ever.
            with zipfile.ZipFile(shelf / "Zepsuta - Ksiazka.epub", "w") as z:
                z.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip", compress_type=zipfile.ZIP_STORED)
                z.writestr("META-INF/container.xml", '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/brak.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
                z.writestr("OEBPS/c1.xhtml", "<html><body><p>x</p></body></html>")
            (shelf / "Rowling - Harry Potter.pdf").write_bytes(make_pdf(5))
            png = root / "p.png"
            subprocess.run([args.ffmpeg, "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=orange:s=200x300", "-frames:v", "1", str(png)], check=True)
            with zipfile.ZipFile(shelf / "Akira 01.cbz", "w") as z:
                for n in (1, 2):
                    z.write(png, f"{n:02d}.png")
            (shelf / "Notatki.txt").write_text(f"{SENTENCE} (tekst).", encoding="utf-8")
            (shelf / "Strona.html").write_text(f"<html><body><h1>Tytuł</h1><p>{SENTENCE} (html).</p></body></html>", encoding="utf-8")
            (shelf / "Lem - Solaris.fb2").write_text('<?xml version="1.0" encoding="utf-8"?><FictionBook><description><title-info><author><first-name>Stanisław</first-name><last-name>Lem</last-name></author>'
                                                    f'<book-title>Solaris</book-title></title-info></description><body><section><title><p>Przybysz</p></title><p>{SENTENCE} (fb2).</p></section></body></FictionBook>', encoding="utf-8")

            port = 8080 if args.dev else free_port()
            base = f"http://127.0.0.1:{port}"
            env = os.environ.copy()
            env.pop("DATABASE_URL", None)
            env.update({"LISEK_SETUP_CODE": "off", "LISEK_BIND_ADDR": f"127.0.0.1:{port}", "LISEK_CONFIG_DIR": str(root / "config"), "LISEK_FFMPEG": args.ffmpeg})
            procs.append(subprocess.Popen([args.server], cwd=root, env=env, stdout=open(root / "server.log", "w"), stderr=subprocess.STDOUT))

            def request(path, method="GET", data=None, token=None, headers=None):
                h = dict(headers or {})
                if token:
                    h["Authorization"] = f'LisekMovie Token="{token}"'
                if data is not None:
                    h["Content-Type"] = "application/json"
                req = urllib.request.Request(base + path, method=method, headers=h, data=None if data is None else json.dumps(data).encode())
                try:
                    r = urllib.request.urlopen(req, timeout=30)
                except urllib.error.HTTPError as e:
                    r = e
                return r.status, r.read(), r.headers

            def ok_json(path, method="GET", data=None, token=None):
                status, body, _ = request(path, method, data, token)
                assert status in (200, 201, 202, 204), (path, status, body)
                return json.loads(body) if body else None

            for _ in range(200):
                try:
                    if request("/api/health")[0] == 200:
                        break
                except OSError:
                    time.sleep(.1)
            password = uuid.uuid4().hex
            ok_json("/api/setup/finish", "POST", {"database": {"host": admin.hostname, "port": admin.port or 5432, "database": database,
                    "username": urllib.parse.unquote(admin.username or ""), "password": urllib.parse.unquote(admin.password or "")},
                    "admin_username": "admin", "admin_password": password, "ui_language": "pl"})
            token = ok_json("/api/auth/login", "POST", {"username": "admin", "password": password, "client": "probe", "device": "probe", "device_id": "probe"})["token"]
            lib = ok_json("/api/admin/libraries", "POST", {"name": "E-booki", "library_type": "ebooks", "root_paths": [str(shelf)], "save_metadata_in_media_folder": False}, token)
            scan(request, ok_json, token, lib["id"])
            files = {}
            for book in ok_json(f"/api/ebooks/{lib['id']}/books", token=token):
                detail = ok_json(f"/api/ebooks/books/{book['id']}", token=token)
                for f in detail["files"]:
                    key = "broken-epub" if f["format"] == "epub" and "Zepsuta" in f["name"] else f["format"]
                    files[key] = (book["id"], f["id"])
            report["found"] = sorted(files)

            web_port = free_port()
            wenv = os.environ.copy()
            wenv.update({"LISEK_API_URL": base, "PORT": str(web_port), "HOST": "127.0.0.1"})
            command = ["npx", "vite", "dev", "--port", str(web_port), "--strictPort", "--host", "127.0.0.1"] if args.dev else [args.node, "server.js"]
            procs.append(subprocess.Popen(command, cwd=args.web, env=wenv, stdout=open(root / "web.log", "w"), stderr=subprocess.STDOUT))
            web = f"http://127.0.0.1:{web_port}"
            for _ in range(300):
                try:
                    urllib.request.urlopen(web + ("/" if args.dev else "/healthz"), timeout=5)
                    break
                except OSError:
                    time.sleep(.1)

            from playwright.sync_api import sync_playwright

            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel=args.channel) if args.channel else pw.chromium.launch()
                context = browser.new_context(viewport={"width": 1280, "height": 860}, accept_downloads=True)
                context.add_cookies([{"name": "lisek_session", "value": token, "url": web}])
                for fmt in ("epub", "pdf", "cbz", "txt", "fb2", "html", "broken-epub"):
                    result = {"downloads": [], "console": [], "ok": False}
                    if fmt not in files:
                        result["error"] = "not in library"
                        report["formats"][fmt] = result
                        report["failed"].append(fmt)
                        continue
                    book_id, file_id = files[fmt]
                    if args.stale_progress and fmt != "broken-epub":
                        # The HAR report: a saved position the file does not have.
                        locator = {"epub": "epubcfi(/6/40!/4/2/1:0)", "pdf": "page:999", "cbz": "page:999"}.get(fmt, "pos:0.99")
                        request(f"/api/ebooks/books/{book_id}/progress", "PUT", {"file_id": file_id, "locator": locator, "fraction": 0.5}, token)
                    page = context.new_page()
                    page.on("download", lambda d, r=result: r["downloads"].append(d.url))
                    # Nothing may open a book file as a page (Chrome/Firefox would save it).
                    page.on("request", lambda q, r=result: r["console"].append(f"file opened as a page: {q.url}") if q.resource_type == "document" and "/api/ebooks/files/" in q.url else None)
                    page.on("console", lambda m, r=result: m.type == "error" and r["console"].append(m.text[:300]))
                    page.on("pageerror", lambda e, r=result: r["console"].append("pageerror: " + str(e)[:300]))
                    if args.client_nav:
                        # As the user does: the library, the book, "Czytaj" (client-side navigation).
                        page.goto(f"{web}/library/{lib['id']}")
                        page.locator(f"a[href='/ebook/{book_id}']").first.click()
                        page.wait_for_url(f"**/ebook/{book_id}")
                        page.locator(f"a[href='/ebook/{book_id}/read/{file_id}']").first.click()
                        page.wait_for_url(f"**/read/{file_id}")
                    else:
                        page.goto(f"{web}/ebook/{book_id}/read/{file_id}")
                    try:
                        if fmt == "broken-epub":
                            # within the reader's own limit (30 s) an error with a way out
                            page.get_by_role("link", name="Pobierz oryginał").wait_for(timeout=40000)
                            result["ok"] = page.get_by_role("button", name="Spróbuj ponownie").count() > 0
                            result["console"] = [c for c in result["console"] if "bad_book" not in c]
                        elif fmt in ("epub", "txt", "html", "fb2"):
                            # The text is in a frame (epub.js's or the HTML reader's).
                            deadline = time.time() + 15
                            found = False
                            while time.time() < deadline and not found:
                                for frame in page.frames:
                                    try:
                                        if SENTENCE in (frame.evaluate("document.body ? document.body.innerText : ''") or ""):
                                            found = True
                                            break
                                    except Exception:  # noqa: BLE001 - a frame being replaced
                                        pass
                                page.wait_for_timeout(250)
                            result["text"] = found
                            if fmt == "epub":
                                page.get_by_role("button", name="Spis treści").click()
                                page.get_by_role("button", name="Rozdział drugi").wait_for(timeout=5000)
                                result["toc"] = True
                                page.get_by_role("button", name="Spis treści").click()
                            result["ok"] = found
                        elif fmt == "pdf":
                            page.locator("canvas").first.wait_for(timeout=15000)
                            page.wait_for_timeout(800)
                            drawn = page.evaluate("""() => { const c = document.querySelector('canvas'); if (!c || !c.width) return 0;
                                const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let ink = 0;
                                for (let i = 0; i < d.length; i += 16) if (d[i + 3] && (d[i] < 200 || d[i + 1] < 200 || d[i + 2] < 200)) ink++; return ink; }""")
                            result["ink"] = drawn
                            result["ok"] = drawn > 20
                        elif fmt == "cbz":
                            img = page.locator("img[alt^='Strona']").first
                            img.wait_for(timeout=15000)
                            wait_js(page, "() => { const i = document.querySelector(\"img[alt^='Strona']\"); return i && i.complete && i.naturalWidth > 0; }", timeout=10000)
                            result["ok"] = True
                    except Exception as error:  # noqa: BLE001 - the failure is the finding
                        result["error"] = str(error).splitlines()[0][:300]
                    page.wait_for_timeout(300)
                    if result["downloads"]:
                        result["ok"] = False
                    if shots:
                        page.screenshot(path=str(shots / f"reader-{fmt}.png"))
                    # the stuck/loading state of the page, for the report
                    result["alerts"] = [t[:200] for t in page.locator("[role=alert]").all_inner_texts()]
                    report["formats"][fmt] = result
                    if not result["ok"] or [c for c in result["console"] if "favicon" not in c]:
                        report["failed"].append(fmt)
                    page.close()
                # "Pobierz" downloads (attachment).
                page = context.new_page()
                book_id, file_id = files["pdf"]
                page.goto(f"{web}/ebook/{book_id}")
                with page.expect_download(timeout=10000) as dl:
                    page.get_by_role("link", name="Pobierz").first.click()
                report["download_button"] = dl.value.suggested_filename
                browser.close()
    finally:
        for p in procs:
            p.terminate()
            try:
                p.wait(timeout=10)
            except subprocess.TimeoutExpired:
                p.kill()
        subprocess.run([args.psql, args.database_url, "-XqAt", "-c", f"DROP DATABASE IF EXISTS {database} WITH (FORCE)"], check=False)
    print(json.dumps(report, ensure_ascii=False))
    sys.exit(1 if report["failed"] else 0)


if __name__ == "__main__":
    main()
