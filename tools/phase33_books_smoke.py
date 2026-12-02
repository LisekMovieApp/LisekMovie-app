"""Faza 33 smoke: editing audiobooks and e-books (admin).

Permissions on every endpoint, field checks, a field edited by hand kept
by the next scan and brought back from the file, covers (upload, wrong
type, too large, a link inside the network refused, a picture from the
folder, back to the automatic one), chapters by hand, an e-book's
default format, split and merge kept by the next scan.
"""
import json
import subprocess
import zipfile


def check_book_editor(request, ok_json, token, other_token, base, root, ffmpeg):
    from phase20_smoke import scan, raw
    shelf = root / "f33-books"
    folder = shelf / "audio" / "Prus - Lalka (1890)"
    folder.mkdir(parents=True)
    for n in (1, 2):
        subprocess.run([ffmpeg, "-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=330:duration=4", "-c:a", "libmp3lame", "-metadata", "album=Lalka", "-metadata", "artist=Bolesław Prus", str(folder / f"{n:02d}.mp3")], check=True)
    png = root / "f33-cover.png"
    subprocess.run([ffmpeg, "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=blue:s=120x180", "-frames:v", "1", str(png)], check=True)
    (folder / "cover.png").write_bytes(png.read_bytes())
    (folder / "inne.jpg").write_bytes(png.read_bytes())
    books = shelf / "ebooks"
    books.mkdir()
    with zipfile.ZipFile(books / "Lalka.epub", "w") as z:
        z.writestr("mimetype", "application/epub+zip")
        z.writestr("META-INF/container.xml", '<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>')
        z.writestr("c.opf", '<package xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata><dc:title>Lalka</dc:title><dc:creator>Bolesław Prus</dc:creator><dc:publisher>PIW</dc:publisher></metadata><manifest/><spine/></package>')
    (books / "Lalka.pdf").write_bytes(b"%PDF-1.4\n%%EOF\n")
    alib = ok_json("/api/admin/libraries", "POST", {"name": "Audiobooki 33", "library_type": "audiobooks", "root_paths": [str(shelf / "audio")], "save_metadata_in_media_folder": False}, token)
    elib = ok_json("/api/admin/libraries", "POST", {"name": "E-booki 33", "library_type": "ebooks", "root_paths": [str(books)], "save_metadata_in_media_folder": False}, token)
    try:
        scan(request, ok_json, token, alib["id"])
        scan(request, ok_json, token, elib["id"])
        book = ok_json(f"/api/audiobooks/{alib['id']}/books", token=token)[0]
        bid = book["id"]
        detail = ok_json(f"/api/audiobooks/books/{bid}", token=token)
        form = {k: detail["book"][k] for k in ("title", "author", "narrator", "series", "series_index", "year", "description", "genre", "language", "publisher", "isbn")}
        edit = f"/api/admin/audiobooks/books/{bid}"

        # Permissions: every editing endpoint is for administrators only.
        for method, path, body in (("PUT", edit, form), ("PUT", f"/api/admin/audiobooks/books/{bid}/chapters", []), ("DELETE", f"/api/admin/audiobooks/books/{bid}/cover", None),
                                   ("GET", f"/api/admin/audiobooks/books/{bid}/cover/candidates", None), ("POST", f"/api/admin/audiobooks/books/{bid}/cover/pick", {"key": "x"})):
            assert request(path, method, body, other_token)[0] == 403, (method, path)
        assert raw(base, f"/api/admin/audiobooks/books/{bid}/cover", other_token, png.read_bytes(), "image/png")[0] == 403

        # Field checks.
        for bad in ({"year": 99}, {"isbn": "978<script>"}, {"title": " "}, {"language": "x" * 40}):
            assert request(edit, "PUT", {**form, **bad}, token)[0] == 400, bad
        assert request(edit, "PUT", {**form, "restore": ["password"]}, token)[0] == 400

        # Only the changed field is locked; the next scan keeps it; "Przywróć z pliku" brings it back.
        answer = ok_json(edit, "PUT", {**form, "title": "Lalka (wyd. krytyczne)", "isbn": "B00ASIN123"}, token)
        assert answer["locked_fields"] == ["title", "isbn"], answer
        scan(request, ok_json, token, alib["id"])
        kept = ok_json(f"/api/audiobooks/books/{bid}", token=token)["book"]
        assert kept["title"] == "Lalka (wyd. krytyczne)" and kept["locked_fields"] == ["title", "isbn"], kept
        back = ok_json(edit, "PUT", {**form, "title": kept["title"], "isbn": "B00ASIN123", "restore": ["title"]}, token)
        assert back["title"] == "Lalka" and back["locked_fields"] == ["isbn"], back

        # Covers: upload, wrong type, too large, a link inside the network, the folder, automatic again.
        status, body = raw(base, f"/api/admin/audiobooks/books/{bid}/cover", token, png.read_bytes(), "image/png")
        assert status == 200 and json.loads(body)["custom"] is True, (status, body)
        status, picture, headers = request(f"/api/audiobooks/books/{bid}/cover?token={token}")
        assert status == 200 and picture[:2] == b"\xff\xd8" and headers["Content-Type"] == "image/jpeg", "a custom cover is scaled to JPEG"
        assert json.loads(raw(base, f"/api/admin/audiobooks/books/{bid}/cover", token, b"not a picture", "image/png")[1])["error_code"] == "cover_invalid_image"
        assert raw(base, f"/api/admin/audiobooks/books/{bid}/cover", token, b"\0" * (11 * 1024 * 1024), "image/png")[0] == 413
        for link, code in (("http://127.0.0.1:9/a.jpg", "cover_blocked_address"), ("http://169.254.169.254/latest", "cover_blocked_address"), ("file:///etc/passwd", "cover_invalid_url")):
            status, body = raw(base, f"/api/admin/audiobooks/books/{bid}/cover", token, json.dumps({"url": link}).encode(), "application/json")
            assert status == 400 and json.loads(body)["error_code"] == code, (link, status, body)
        candidates = ok_json(f"/api/admin/audiobooks/books/{bid}/cover/candidates", token=token)
        labels = {c["label"] for c in candidates if c["source"] == "folder"}
        assert {"cover.png", "inne.jpg"} <= labels, candidates
        pick = next(c for c in candidates if c["label"] == "inne.jpg")
        assert request(f"/api/admin/audiobooks/books/{bid}/cover/candidate?key=folder:0:../../etc/passwd", token=token)[0] == 400, "nothing outside the book's own pictures"
        assert request(f"/api/admin/audiobooks/books/{bid}/cover/candidate?key={pick['key']}", token=token)[0] == 200
        assert ok_json(f"/api/admin/audiobooks/books/{bid}/cover/pick", "POST", {"key": pick["key"]}, token)["custom"] is True
        assert ok_json(f"/api/admin/audiobooks/books/{bid}/cover", "DELETE", None, token)["custom"] is False
        assert ok_json(f"/api/audiobooks/books/{bid}", token=token)["book"]["custom_cover"] is False

        # Chapters by hand, kept by the next scan, then from the files again.
        chapters = f"/api/admin/audiobooks/books/{bid}/chapters"
        assert request(chapters, "PUT", [{"title": "A", "start_seconds": 0}, {"title": "B", "start_seconds": 0.3}], token)[0] == 400
        assert request(chapters, "PUT", [{"title": "Wstęp", "start_seconds": 0}, {"title": "Dalej", "start_seconds": 5}], token)[0] == 204
        scan(request, ok_json, token, alib["id"])
        assert [c["title"] for c in ok_json(f"/api/audiobooks/books/{bid}", token=token)["chapters"]] == ["Wstęp", "Dalej"]
        assert request(chapters, "DELETE", None, token)[0] == 204
        assert len(ok_json(f"/api/audiobooks/books/{bid}", token=token)["chapters"]) == 2 and ok_json(f"/api/audiobooks/books/{bid}", token=token)["book"]["chapters_locked"] is False

        # E-books: a genre by hand, the PDF first, split and merge kept by the next scan.
        ebook = ok_json(f"/api/ebooks/{elib['id']}/books", token=token)[0]
        eid = ebook["id"]
        edetail = ok_json(f"/api/ebooks/books/{eid}", token=token)
        eform = {k: edetail["book"][k] for k in ("title", "author", "series", "series_index", "year", "description", "language", "publisher", "isbn", "genre")}
        assert request(f"/api/admin/ebooks/books/{eid}", "PUT", {**eform, "genre": "Powieść"}, other_token)[0] == 403
        assert ok_json(f"/api/admin/ebooks/books/{eid}", "PUT", {**eform, "genre": "Powieść"}, token)["locked_fields"] == ["genre"]
        pdf = next(f["id"] for f in edetail["files"] if f["format"] == "pdf")
        epub = next(f["id"] for f in edetail["files"] if f["format"] == "epub")
        assert request(f"/api/admin/ebooks/books/{eid}/default-file", "PUT", {"file_id": pdf}, token)[0] == 204
        assert ok_json(f"/api/ebooks/books/{eid}", token=token)["files"][0]["id"] == pdf, "the chosen format opens first"
        assert request(f"/api/admin/ebooks/files/{epub}/split", "POST", {}, other_token)[0] == 403
        split = ok_json(f"/api/admin/ebooks/files/{epub}/split", "POST", {}, token)["book_id"]
        assert request(f"/api/admin/ebooks/files/{pdf}/split", "POST", {}, token)[0] == 400, "the last file stays"
        scan(request, ok_json, token, elib["id"])
        assert len(ok_json(f"/api/ebooks/{elib['id']}/books", token=token)) == 2, "the split survives a scan"
        assert ok_json(f"/api/admin/ebooks/books/{eid}/merge", "POST", {"book_ids": [split]}, token)["moved_files"] == 1
        scan(request, ok_json, token, elib["id"])
        listed = ok_json(f"/api/ebooks/{elib['id']}/books", token=token)
        assert len(listed) == 1 and sorted(listed[0]["formats"]) == ["epub", "pdf"] and listed[0]["genre"] == "Powieść", listed
        assert request(f"/api/admin/ebooks/books/{eid}/merge", "POST", {"book_ids": [bid]}, token)[0] == 400, "an audiobook is not an e-book"
        status, body = raw(base, f"/api/admin/ebooks/books/{eid}/cover", token, png.read_bytes(), "image/png")
        assert status == 200, body
        assert ok_json(f"/api/ebooks/books/{eid}", token=token)["book"]["custom_cover"] is True
    finally:
        request(f"/api/admin/libraries/{alib['id']}", "DELETE", None, token)
        request(f"/api/admin/libraries/{elib['id']}", "DELETE", None, token)
