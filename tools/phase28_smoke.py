"""Faza 28: new library types end to end on the disposable database —
the library subtitle, concerts (names, NFO, cue set list, editing, TV
sources); music, audiobooks and e-books are checked by their own
functions below."""

import json
import subprocess
import time

from phase20_smoke import scan
from phase26_smoke import make_clip


def check_subtitle_and_concerts(request, ok_json, sql, token, other_token, root, ffmpeg):
    # The subtitle: optional, trimmed, at most 80 characters, shown to viewers.
    movies = root / "f28-movies"
    movies.mkdir()
    body = {"name": "Filmy", "library_type": "movies", "root_paths": [str(movies)], "save_metadata_in_media_folder": False}
    assert request("/api/admin/libraries", "POST", {**body, "subtitle": "x" * 81}, token)[0] == 400
    lib = ok_json("/api/admin/libraries", "POST", {**body, "subtitle": "  Anime   i manga ", "subtitle_in_nav": False}, token)
    assert lib["subtitle"] == "Anime i manga" and lib["subtitle_in_nav"] is False, lib
    public = next(l for l in ok_json("/api/libraries", token=other_token) if l["id"] == lib["id"])
    assert public["subtitle"] == "Anime i manga" and public["subtitle_in_nav"] is False, public
    changed = ok_json(f"/api/admin/libraries/{lib['id']}", "PUT", {"subtitle": "", "subtitle_in_nav": True}, token)["library"]
    assert changed["subtitle"] is None and changed["subtitle_in_nav"] is True, changed
    kept = ok_json(f"/api/admin/libraries/{lib['id']}", "PUT", {"name": "Filmy 2"}, token)["library"]
    assert kept["subtitle"] is None and kept["name"] == "Filmy 2"
    request(f"/api/admin/libraries/{lib['id']}", "DELETE", None, token)

    # Concerts: video files, parsed names, an NFO, a cue sheet.
    folder = root / "f28-concerts"
    (folder / "Nirvana").mkdir(parents=True)
    make_clip(ffmpeg, folder / "Metallica - S&M (Berkeley, 1999).mp4", "640x360", 25, 4, 440)
    make_clip(ffmpeg, folder / "Nirvana" / "Unplugged in New York (1993).mp4", "640x360", 25, 4, 440)
    make_clip(ffmpeg, folder / "koncert.mp4", "640x360", 25, 4, 440)
    (folder / "koncert.nfo").write_text("<musicvideo><title>Live &amp; Loud</title><artist>Lady Pank</artist><premiered>2015-08-01</premiered></musicvideo>", encoding="utf-8")
    (folder / "Metallica - S&M (Berkeley, 1999).cue").write_text(
        'TRACK 01 AUDIO\n TITLE "The Ecstasy of Gold"\n INDEX 01 00:00:00\nTRACK 02 AUDIO\n TITLE "The Call of Ktulu"\n INDEX 01 00:02:00\n', encoding="utf-8")
    concerts = ok_json("/api/admin/libraries", "POST", {"name": "Koncerty", "library_type": "concerts", "root_paths": [str(folder)],
                                                        "save_metadata_in_media_folder": False, "subtitle": "Rock"}, token)
    try:
        scan(request, ok_json, token, concerts["id"])
        listed = ok_json(f"/api/concerts/{concerts['id']}?sort=date_desc", token=token)
        by_title = {c["title"]: c for c in listed["items"]}
        assert set(by_title) == {"S&M", "Unplugged in New York", "Live & Loud"}, by_title.keys()
        assert by_title["S&M"]["artist"] == "Metallica" and by_title["S&M"]["venue"] == "Berkeley" and by_title["S&M"]["year"] == 1999
        assert by_title["Unplugged in New York"]["artist"] == "Nirvana", "the folder is the artist"
        assert by_title["Live & Loud"]["date"] == "2015-08-01" and by_title["Live & Loud"]["artist"] == "Lady Pank", "the NFO wins"
        assert [c["title"] for c in listed["items"]] == ["Live & Loud", "S&M", "Unplugged in New York"], "newest concert first"
        assert {a["name"] for a in listed["artists"]} == {"Metallica", "Nirvana", "Lady Pank"}
        only = ok_json(f"/api/concerts/{concerts['id']}?artist=Nirvana", token=token)
        assert [c["title"] for c in only["items"]] == ["Unplugged in New York"]
        sm = by_title["S&M"]["id"]
        detail = ok_json(f"/api/concerts/items/{sm}", token=token)
        assert detail["set_list_source"] == "cue" and [s["title"] for s in detail["set_list"]] == ["The Ecstasy of Gold", "The Call of Ktulu"]
        assert detail["set_list"][1]["start_seconds"] == 2.0
        # Playback is the film player's.
        assert request(f"/api/media/{sm}", "GET", None, token)[0] == 200
        # Editing by hand survives a rescan.
        assert request(f"/api/admin/concerts/items/{sm}", "PUT", {"title": "", "artist": None}, token)[0] == 400
        assert request(f"/api/admin/concerts/items/{sm}", "PUT", {"title": "S&M", "date": "1999-04-21"}, other_token)[0] == 403
        ok_json(f"/api/admin/concerts/items/{sm}", "PUT", {"title": "S&M (z orkiestrą)", "artist": "Metallica", "venue": "Berkeley Community Theatre", "date": "1999-04-21"}, token)
        scan(request, ok_json, token, concerts["id"])
        again = ok_json(f"/api/concerts/items/{sm}", token=token)
        assert again["title"] == "S&M (z orkiestrą)" and again["date"] == "1999-04-21" and again["venue"] == "Berkeley Community Theatre", again
        assert sql(f"SELECT title FROM media_items WHERE id = '{sm}'") == "Metallica – S&M (z orkiestrą)"
        # A concert library is a TV source like a film library.
        hits = ok_json("/api/admin/tv/sources?q=Koncerty", token=token)
        assert any(h["kind"] == "library" and h["id"] == concerts["id"] for h in hits), hits
        # Not a concert: 404; another library type: 404.
        assert request(f"/api/concerts/{concerts['id']}x", "GET", None, token)[0] in (400, 404)
    finally:
        request(f"/api/admin/libraries/{concerts['id']}", "DELETE", None, token)


def _tone(ffmpeg, path, seconds, codec_args, tags=None, chapters=None, cover=None):
    """A short sine tone with tags (and optionally chapters and a cover)."""
    cmd = [ffmpeg, "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=frequency=440:duration={seconds}"]
    if chapters:
        meta = path.with_suffix(".meta.txt")
        lines = [";FFMETADATA1"]
        for start, end, title in chapters:
            lines += ["[CHAPTER]", "TIMEBASE=1/1000", f"START={start * 1000}", f"END={end * 1000}", f"title={title}"]
        meta.write_text("\n".join(lines) + "\n", encoding="utf-8")
        cmd += ["-f", "ffmetadata", "-i", str(meta)]
    if cover:
        cmd += ["-i", str(cover)]
    cmd += ["-map", "0:a"]
    if chapters:
        cmd += ["-map_metadata", "1", "-map_chapters", "1"]
    if cover:
        cmd += ["-map", f"{2 if chapters else 1}:v", "-c:v", "copy", "-disposition:v", "attached_pic"]
    cmd += codec_args
    for k, v in (tags or {}).items():
        cmd += ["-metadata", f"{k}={v}"]
    cmd.append(str(path))
    subprocess.run(cmd, check=True)
    if chapters:
        path.with_suffix(".meta.txt").unlink()


def check_music_audiobooks_ebooks(request, ok_json, sql, token, other_token, root, ffmpeg):
    import zipfile
    other_id = sql("SELECT id FROM users WHERE username = 'other'")
    png = root / "f28-cover.png"
    subprocess.run([ffmpeg, "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1", str(png)], check=True)

    # Music: tags, names, discs, a compilation, a WAV (native) and a WMA (converted).
    music = root / "f28-music"
    album = music / "Kult" / "Tata Kazika (1993)"
    (album / "CD1").mkdir(parents=True)
    (album / "CD2").mkdir()
    _tone(ffmpeg, album / "CD1" / "01 - Celina.mp3", 2, ["-c:a", "libmp3lame"], {"artist": "Kult", "album": "Tata Kazika", "title": "Celina", "track": "1", "genre": "Rock"}, cover=png)
    _tone(ffmpeg, album / "CD2" / "01 - Arahja.mp3", 2, ["-c:a", "libmp3lame"], {"artist": "Kult", "album": "Tata Kazika", "title": "Arahja", "track": "1", "genre": "Rock"})
    comp = music / "Przeboje 80"
    comp.mkdir()
    _tone(ffmpeg, comp / "01.ogg", 2, ["-c:a", "libvorbis"], {"artist": "Lady Pank", "album": "Przeboje 80", "title": "Mniej niż zero", "track": "1"})
    _tone(ffmpeg, comp / "02.flac", 2, ["-c:a", "flac"], {"artist": "Maanam", "album": "Przeboje 80", "title": "Kocham Cię, kochanie moje", "track": "2"})
    (comp / "02.lrc").write_text("[00:00.50]Kocham Cię\n[00:01.20]kochanie moje\n", encoding="utf-8")
    loose = music / "luzem"
    loose.mkdir()
    _tone(ffmpeg, loose / "Perfect - Autobiografia.wav", 1, ["-c:a", "pcm_s16le"])
    _tone(ffmpeg, loose / "Budka Suflera - Jolka.wma", 2, ["-c:a", "wmav2"])
    (music / "cover.txt").write_text("not music", encoding="utf-8")
    shutil_copy(png, album / "folder.jpg")
    lib = ok_json("/api/admin/libraries", "POST", {"name": "Muzyka", "library_type": "music", "root_paths": [str(music)], "save_metadata_in_media_folder": False}, token)
    assert request(f"/api/admin/libraries/{lib['id']}", "PUT", {"library_type": "movies"}, token)[0] in (200, 400, 422)
    assert sql(f"SELECT library_type FROM libraries WHERE id = '{lib['id']}'") == "music", "the type cannot change"
    try:
        scan(request, ok_json, token, lib["id"])
        # Faza 29: the admin list counts tracks for a music library.
        admin_row = next(l for l in ok_json("/api/admin/libraries", token=token) if l["id"] == lib["id"])
        assert admin_row["item_count"] == 6, admin_row
        albums = ok_json(f"/api/music/{lib['id']}/albums", token=token)
        by = {a["title"]: a for a in albums}
        assert set(by) == {"Tata Kazika", "Przeboje 80", "luzem"}, by.keys()
        assert by["Tata Kazika"]["track_count"] == 2 and by["Tata Kazika"]["artist"] == "Kult" and by["Tata Kazika"]["year"] == 1993
        assert by["Przeboje 80"]["artist"] == "Various Artists" and by["Przeboje 80"]["compilation"] is True
        detail = ok_json(f"/api/music/albums/{by['Tata Kazika']['id']}", token=token)
        assert [(t["disc_number"], t["title"]) for t in detail["tracks"]] == [(1, "Celina"), (2, "Arahja")], detail["tracks"]
        status, body, headers = request(f"/api/music/albums/{by['Tata Kazika']['id']}/cover?token={token}")
        assert status == 200 and body[:4] == b"\x89PNG", "folder.jpg (a PNG) is the cover"
        loose_tracks = ok_json(f"/api/music/albums/{by['luzem']['id']}", token=token)["tracks"]
        names = {t["title"]: t for t in loose_tracks}
        assert names["Autobiografia"]["artist"] == "Perfect" and names["Jolka"]["artist"] == "Budka Suflera", names.keys()
        assert names["Autobiografia"]["native"] is True and names["Jolka"]["native"] is False
        wav = names["Autobiografia"]["id"]
        status, body, headers = request(f"/api/music/tracks/{wav}/stream?token={token}", headers={"Range": "bytes=0-99"})
        assert status == 206 and len(body) == 100 and headers["Content-Type"] == "audio/wav", (status, headers)
        status, body, headers = request(f"/api/music/tracks/{names['Jolka']['id']}/stream?token={token}&start=1")
        assert status == 200 and headers["Content-Type"] == "audio/mpeg" and len(body) > 1000, (status, len(body))
        # A client that does not play Ogg or WAV asks for MP3.
        for query in ("convert=true", "convert=true&start=0.5"):
            status, body, headers = request(f"/api/music/tracks/{wav}/stream?token={token}&{query}")
            assert status == 200 and headers["Content-Type"] == "audio/mpeg" and len(body) > 1000, (status, len(body))
        assert request(f"/api/music/tracks/{wav}/stream?token={token}&convert=false")[2]["Content-Type"] == "audio/wav"
        assert request(f"/api/music/tracks/{wav}/stream")[0] == 401
        artists = ok_json(f"/api/music/{lib['id']}/artists?q=lady", token=token)
        assert [a["name"] for a in artists] == ["Lady Pank"]
        found = ok_json(f"/api/music/{lib['id']}/tracks?q=KOCHAM%20CIE", token=token)
        assert [t["title"] for t in found] == ["Kocham Cię, kochanie moje"], "search ignores case and Polish letters"
        assert found[0]["has_lyrics"] is True
        everywhere = ok_json("/api/search?q=przeboje", token=token)
        assert [a["title"] for a in everywhere["albums"]] == ["Przeboje 80"] and everywhere["movies"] == [], "the global search finds albums"
        assert [t["title"] for t in ok_json("/api/search?q=kocham%20cie", token=token)["tracks"]] == ["Kocham Cię, kochanie moje"]
        lyrics = ok_json(f"/api/music/tracks/{found[0]['id']}/lyrics", token=token)
        assert lyrics["kind"] == "lrc" and "kochanie" in lyrics["text"]
        genres = ok_json(f"/api/music/{lib['id']}/genres", token=token)
        assert [(g["name"], g["track_count"]) for g in genres] == [("Rock", 2)]
        kult = next(a for a in ok_json(f"/api/music/{lib['id']}/artists", token=token) if a["name"] == "Kult")
        page = ok_json(f"/api/music/artists/{kult['id']}", token=token)
        assert [a["title"] for a in page["albums"]] == ["Tata Kazika"] and len(page["top_tracks"]) == 2
        # Likes and playlists are per account.
        assert request(f"/api/music/tracks/{wav}/like", "PUT", {"liked": True}, token)[0] == 204
        assert [t["id"] for t in ok_json("/api/music/liked", token=token)] == [wav]
        assert ok_json("/api/music/liked", token=other_token) == []
        assert request("/api/music/playlists", "POST", {"name": "  "}, token)[0] == 400
        created = ok_json("/api/music/playlists", "POST", {"name": "Na drogę", "track_ids": [wav, found[0]["id"]]}, token)
        pl = ok_json(f"/api/music/playlists/{created['id']}", token=token)
        assert [t["id"] for t in pl["tracks"]] == [wav, found[0]["id"]]
        assert request(f"/api/music/playlists/{created['id']}", "PUT", {"track_ids": [found[0]["id"], wav]}, token)[0] == 204
        assert [t["id"] for t in ok_json(f"/api/music/playlists/{created['id']}", token=token)["tracks"]] == [found[0]["id"], wav]
        assert request(f"/api/music/playlists/{created['id']}", "GET", None, other_token)[0] == 404
        queue = ok_json("/api/music/tracks/lookup", "POST", {"track_ids": [wav, "00000000-0000-0000-0000-000000000000"]}, token)
        assert [t["id"] for t in queue] == [wav]
        # A rescan keeps ids (likes, playlists).
        scan(request, ok_json, token, lib["id"])
        assert [t["id"] for t in ok_json("/api/music/liked", token=token)] == [wav]
        # Library restrictions apply.
        sql(f"INSERT INTO user_restrictions (user_id, libraries) VALUES ('{other_id}', ARRAY[]::uuid[]) ON CONFLICT (user_id) DO UPDATE SET libraries = ARRAY[]::uuid[]")
        assert request(f"/api/music/{lib['id']}/albums", "GET", None, other_token)[0] == 404
        assert request(f"/api/music/tracks/{wav}/stream?token={other_token}")[0] == 404
        sql(f"DELETE FROM user_restrictions WHERE user_id = '{other_id}'")
        # Removing a folder removes its tracks (Faza 25), the files stay.
        extra = root / "f28-music-extra"
        extra.mkdir()
        _tone(ffmpeg, extra / "Dżem - Whisky.mp3", 1, ["-c:a", "libmp3lame"])
        ok_json(f"/api/admin/libraries/{lib['id']}", "PUT", {"root_paths": [str(music), str(extra)]}, token)
        scan(request, ok_json, token, lib["id"])
        assert sql(f"SELECT count(*) FROM music_tracks WHERE library_id = '{lib['id']}'") == "7"
        result = ok_json(f"/api/admin/libraries/{lib['id']}", "PUT", {"root_paths": [str(music)]}, token)
        assert result["removed_items"] == 1, result
        assert sql(f"SELECT count(*) FROM music_tracks WHERE library_id = '{lib['id']}'") == "6"
        assert sql(f"SELECT count(*) FROM music_artists WHERE library_id = '{lib['id']}' AND name = 'Dżem'") == "0"
        assert (extra / "Dżem - Whisky.mp3").exists()
    finally:
        request(f"/api/admin/libraries/{lib['id']}", "DELETE", None, token)
    assert sql("SELECT count(*) FROM music_tracks") == "0", "deleting the library deletes its tracks"

    # Audiobooks: a folder of files in natural order, an m4b with chapters.
    books = root / "f28-audiobooks"
    folder = books / "Sapkowski - Ostatnie życzenie (1993)"
    folder.mkdir(parents=True)
    for n in (10, 2, 1):
        _tone(ffmpeg, folder / f"Rozdział {n}.mp3", 1, ["-c:a", "libmp3lame"], {"album": "Ostatnie życzenie", "artist": "Andrzej Sapkowski"})
    shutil_copy(png, folder / "cover.jpg")
    (folder / "desc.txt").write_text("Zbiór opowiadań.", encoding="utf-8")
    lem = books / "Lem"
    lem.mkdir()
    _tone(ffmpeg, lem / "Solaris.m4b", 6, ["-c:a", "aac", "-f", "mp4"], {"album": "Solaris", "artist": "Stanisław Lem", "composer": "Jan Lektor"},
          chapters=[(0, 2, "Przybysz"), (2, 4, "Solaryści"), (4, 6, "Potwory")], cover=png)
    alib = ok_json("/api/admin/libraries", "POST", {"name": "Audiobooki", "library_type": "audiobooks", "root_paths": [str(books)], "save_metadata_in_media_folder": False}, token)
    try:
        scan(request, ok_json, token, alib["id"])
        listed = {b["title"]: b for b in ok_json(f"/api/audiobooks/{alib['id']}/books", token=token)}
        assert next(l for l in ok_json("/api/admin/libraries", token=token) if l["id"] == alib["id"])["item_count"] == 2
        assert set(listed) == {"Ostatnie życzenie", "Solaris"}, listed.keys()
        wiedzmin = ok_json(f"/api/audiobooks/books/{listed['Ostatnie życzenie']['id']}", token=token)
        assert [c["title"] for c in wiedzmin["chapters"]] == ["Rozdział 1", "Rozdział 2", "Rozdział 10"], wiedzmin["chapters"]
        assert wiedzmin["book"]["author"] == "Andrzej Sapkowski" and wiedzmin["book"]["year"] == 1993 and wiedzmin["book"]["description"] == "Zbiór opowiadań."
        assert wiedzmin["files"][1]["offset_seconds"] > 0.9
        solaris = ok_json(f"/api/audiobooks/books/{listed['Solaris']['id']}", token=token)
        assert [c["title"] for c in solaris["chapters"]] == ["Przybysz", "Solaryści", "Potwory"], solaris["chapters"]
        assert solaris["book"]["narrator"] == "Jan Lektor" and solaris["book"]["has_cover"] is True
        status, body, _ = request(f"/api/audiobooks/books/{listed['Solaris']['id']}/cover?token={token}")
        assert status == 200 and body[:4] == b"\x89PNG", "the embedded picture"
        f0 = solaris["files"][0]["id"]
        status, body, headers = request(f"/api/audiobooks/files/{f0}/stream?token={token}", headers={"Range": "bytes=0-9"})
        assert status == 206 and headers["Content-Type"] == "audio/mp4"
        status, body, headers = request(f"/api/audiobooks/files/{f0}/stream?token={token}&convert=true&start=1")
        assert status == 200 and headers["Content-Type"] == "audio/mpeg" and len(body) > 1000, (status, len(body))
        bid = listed["Solaris"]["id"]
        assert request(f"/api/audiobooks/books/{bid}/progress", "PUT", {"position_seconds": 3.5, "speed": 4}, token)[0] == 400
        assert request(f"/api/audiobooks/books/{bid}/progress", "PUT", {"position_seconds": 3.5, "speed": 1.5}, token)[0] == 204
        cont = ok_json("/api/audiobooks/continue", token=token)
        assert [b["id"] for b in cont] == [bid] and cont[0]["position_seconds"] == 3.5 and abs(cont[0]["speed"] - 1.5) < 1e-6
        assert ok_json("/api/audiobooks/continue", token=other_token) == [], "positions are per account"
        assert [b["id"] for b in ok_json(f"/api/audiobooks/{alib['id']}/books?filter=in_progress", token=token)] == [bid]
        mark = ok_json(f"/api/audiobooks/books/{bid}/bookmarks", "POST", {"position_seconds": 2.0, "note": "Ważne"}, token)
        assert request(f"/api/audiobooks/bookmarks/{mark['id']}", "PUT", {"note": "x"}, other_token)[0] == 404
        assert ok_json(f"/api/audiobooks/books/{bid}", token=token)["bookmarks"][0]["note"] == "Ważne"
        assert request(f"/api/audiobooks/books/{bid}/progress", "PUT", {"position_seconds": 6, "finished": True}, token)[0] == 204
        assert ok_json("/api/audiobooks/continue", token=token) == []
        assert [b["id"] for b in ok_json(f"/api/audiobooks/{alib['id']}/books?filter=finished", token=token)] == [bid]
        assert request(f"/api/admin/audiobooks/books/{bid}", "PUT", {"title": "Solaris (wyd. 2)", "series": "Lem", "series_index": 1}, other_token)[0] == 403
        ok_json(f"/api/admin/audiobooks/books/{bid}", "PUT", {"title": "Solaris (wyd. 2)", "author": "Stanisław Lem", "series": "Lem", "series_index": 1}, token)
        scan(request, ok_json, token, alib["id"])
        kept = ok_json(f"/api/audiobooks/books/{bid}", token=token)
        assert kept["book"]["title"] == "Solaris (wyd. 2)" and kept["book"]["series"] == "Lem" and kept["book"]["finished"] is True, kept["book"]
        assert [b["title"] for b in ok_json(f"/api/audiobooks/{alib['id']}/books?q=ZYCZENIE", token=token)] == ["Ostatnie życzenie"]
        assert [b["title"] for b in ok_json("/api/search?q=zyczenie", token=token)["audiobooks"]] == ["Ostatnie życzenie"]
    finally:
        request(f"/api/admin/libraries/{alib['id']}", "DELETE", None, token)

    # E-books: EPUB + PDF of one book, FB2, CBZ, TXT, HTML, MOBI (tier 2), a bomb.
    shelf = root / "f28-ebooks"
    shelf.mkdir()
    opf = ('<package xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata><dc:title>Lalka</dc:title><dc:creator>Bolesław Prus</dc:creator>'
           '<dc:language>pl</dc:language><meta name="cover" content="c"/></metadata><manifest><item id="c" href="c.png" media-type="image/png"/>'
           '<item id="t" href="t.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="t"/></spine></package>')
    with zipfile.ZipFile(shelf / "Lalka.epub", "w") as z:
        z.writestr("mimetype", "application/epub+zip")
        z.writestr("META-INF/container.xml", '<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>')
        z.writestr("OEBPS/content.opf", opf)
        z.writestr("OEBPS/t.xhtml", "<html><body><p>Wokulski</p></body></html>")
        z.write(png, "OEBPS/c.png")
    (shelf / "Lalka.pdf").write_bytes(b"%PDF-1.4\n1 0 obj << /Title (Lalka) /Author (Boles\\263aw Prus) >> endobj\n%%EOF\n")
    (shelf / "Lem - Solaris.fb2").write_text('<?xml version="1.0" encoding="utf-8"?><FictionBook><description><title-info><author><first-name>Stanisław</first-name><last-name>Lem</last-name></author>'
                                            '<book-title>Solaris</book-title><sequence name="Klasyka" number="2"/></title-info></description><body><section><title><p>Przybysz</p></title>'
                                            '<p>Kelvin <emphasis>przyleciał</emphasis>.</p></section></body></FictionBook>', encoding="utf-8")
    with zipfile.ZipFile(shelf / "Akira 01.cbz", "w") as z:
        for n in (10, 2, 1):
            z.write(png, f"p{n}.png")
        z.writestr("ComicInfo.xml", "<ComicInfo><Series>Akira</Series><Number>1</Number><Writer>Otomo</Writer><Manga>YesAndRightToLeft</Manga></ComicInfo>")
    (shelf / "Notatki.txt").write_bytes("Zażółć gęślą jaźń".encode("cp1250"))
    (shelf / "Strona.html").write_text('<html><body><h1>Tytuł</h1><script>alert(1)</script><p onclick="x()">Treść</p></body></html>', encoding="utf-8")
    (shelf / "Tokarczuk - Bieguni.mobi").write_bytes(b"\0" * 60 + b"BOOKMOBI" + b"\0" * 32)
    with zipfile.ZipFile(shelf / "bomba.cbz", "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("a.png", b"\0" * (40 * 1024 * 1024))
    elib = ok_json("/api/admin/libraries", "POST", {"name": "E-booki", "library_type": "ebooks", "root_paths": [str(shelf)], "save_metadata_in_media_folder": False}, token)
    try:
        scan(request, ok_json, token, elib["id"])
        listed = {b["title"]: b for b in ok_json(f"/api/ebooks/{elib['id']}/books", token=token)}
        assert {"Lalka", "Solaris", "Akira #1", "Notatki", "Strona", "Bieguni"} <= set(listed), listed.keys()
        lalka = listed["Lalka"]
        assert lalka["formats"] == ["epub", "pdf"] and lalka["author"] == "Bolesław Prus" and lalka["has_cover"], lalka
        assert listed["Solaris"]["series"] == "Klasyka" and listed["Solaris"]["series_index"] == 2.0
        assert listed["Akira #1"]["right_to_left"] is True and listed["Akira #1"]["author"] == "Otomo"
        detail = ok_json(f"/api/ebooks/books/{lalka['id']}", token=token)
        assert [f["reader"] for f in detail["files"]] == ["epub", "pdf"]
        epub_id = detail["files"][0]["id"]
        status, body, headers = request(f"/api/ebooks/files/{epub_id}/content?token={token}", headers={"Range": "bytes=0-3"})
        assert status == 206 and body == b"PK\x03\x04" and headers["Content-Type"] == "application/epub+zip"
        status, body, headers = request(f"/api/ebooks/files/{epub_id}/download?token={token}")
        assert status == 200 and "attachment" in headers["Content-Disposition"]
        fb2 = ok_json(f"/api/ebooks/books/{listed['Solaris']['id']}", token=token)["files"][0]
        status, body, headers = request(f"/api/ebooks/files/{fb2['id']}/content?token={token}")
        assert status == 200 and "<em>przyleciał</em>".encode() in body and "sandbox" in headers["Content-Security-Policy"]
        html = ok_json(f"/api/ebooks/books/{listed['Strona']['id']}", token=token)["files"][0]
        status, body, _ = request(f"/api/ebooks/files/{html['id']}/content?token={token}")
        assert b"<script" not in body and b"onclick" not in body and "Treść".encode() in body, body
        txt = ok_json(f"/api/ebooks/books/{listed['Notatki']['id']}", token=token)["files"][0]
        assert request(f"/api/ebooks/files/{txt['id']}/content?token={token}")[1].decode() == "Zażółć gęślą jaźń"
        comic = ok_json(f"/api/ebooks/books/{listed['Akira #1']['id']}", token=token)["files"][0]
        assert ok_json(f"/api/ebooks/files/{comic['id']}/pages", token=token) == {"pages": 3, "right_to_left": True}
        status, body, _ = request(f"/api/ebooks/files/{comic['id']}/page/2?token={token}")
        assert status == 200 and body[:4] == b"\x89PNG"
        assert request(f"/api/ebooks/files/{comic['id']}/page/3?token={token}")[0] == 404
        mobi = ok_json(f"/api/ebooks/books/{listed['Bieguni']['id']}", token=token)["files"][0]
        assert mobi["reader"] == "convert"
        assert request(f"/api/ebooks/files/{mobi['id']}/epub?token={token}")[0] in (200, 422, 501)
        assert request(f"/api/ebooks/files/{mobi['id']}/download?token={token}")[0] == 200, "tier 3: always downloadable"
        # Faza 31: the reader files are shown (inline), only "Pobierz" saves.
        pdf_id = detail["files"][1]["id"]
        for fid, ctype in ((epub_id, "application/epub+zip"), (pdf_id, "application/pdf"), (fb2["id"], "text/html"), (html["id"], "text/html"), (txt["id"], "text/plain")):
            status, _, headers = request(f"/api/ebooks/files/{fid}/content?token={token}")
            assert status == 200 and headers["Content-Type"].startswith(ctype), (fid, status, headers)
            assert headers["Content-Disposition"].startswith("inline;"), (ctype, headers)
            assert headers["X-Content-Type-Options"] == "nosniff", (ctype, headers)
            policy = headers["Content-Security-Policy"]
            assert ("sandbox" not in policy) if ctype == "application/pdf" else ("sandbox" in policy), (ctype, policy)
            status, _, headers = request(f"/api/ebooks/files/{fid}/download?token={token}")
            assert status == 200 and headers["Content-Disposition"].startswith("attachment;") and "sandbox" in headers["Content-Security-Policy"], headers
        status, _, headers = request(f"/api/ebooks/files/{comic['id']}/page/0?token={token}")
        assert status == 200 and headers["Content-Type"] == "image/png" and "Content-Disposition" not in headers, headers
        bomb = next((b for t, b in listed.items() if t == "bomba"), None)
        if bomb:
            bfile = ok_json(f"/api/ebooks/books/{bomb['id']}", token=token)["files"][0]
            assert request(f"/api/ebooks/files/{bfile['id']}/page/0?token={token}")[0] == 422, "the zip bomb is refused"
        # Reading position and annotations per account.
        assert request(f"/api/ebooks/books/{lalka['id']}/progress", "PUT", {"file_id": epub_id, "locator": "epubcfi(/6/2)", "fraction": 1.5}, token)[0] == 400
        assert request(f"/api/ebooks/books/{lalka['id']}/progress", "PUT", {"file_id": epub_id, "locator": "epubcfi(/6/2)", "fraction": 0.4}, token)[0] == 204
        assert [b["id"] for b in ok_json("/api/ebooks/continue", token=token)] == [lalka["id"]]
        assert ok_json("/api/ebooks/continue", token=other_token) == []
        note = ok_json(f"/api/ebooks/books/{lalka['id']}/annotations", "POST", {"kind": "highlight", "locator": "epubcfi(/6/2!/4,/1:0,/1:5)", "quote": "Wokul", "color": "green"}, token)
        assert request(f"/api/ebooks/annotations/{note['id']}", "DELETE", None, other_token)[0] == 404
        assert ok_json(f"/api/ebooks/books/{lalka['id']}", token=token)["progress"]["locator"] == "epubcfi(/6/2)"
        assert [b["title"] for b in ok_json(f"/api/ebooks/{elib['id']}/books?q=boleslaw", token=token)] == ["Lalka"]
        assert [b["title"] for b in ok_json("/api/search?q=BOLESLAW", token=token)["ebooks"]] == ["Lalka"]
        ok_json(f"/api/admin/ebooks/books/{lalka['id']}", "PUT", {"title": "Lalka (wyd. krytyczne)", "author": "Bolesław Prus"}, token)
        scan(request, ok_json, token, elib["id"])
        assert ok_json(f"/api/ebooks/books/{lalka['id']}", token=token)["book"]["title"] == "Lalka (wyd. krytyczne)"
        sql(f"INSERT INTO user_restrictions (user_id, libraries) VALUES ('{other_id}', ARRAY[]::uuid[]) ON CONFLICT (user_id) DO UPDATE SET libraries = ARRAY[]::uuid[]")
        assert request(f"/api/ebooks/files/{epub_id}/download?token={other_token}")[0] == 404
        sql(f"DELETE FROM user_restrictions WHERE user_id = '{other_id}'")
    finally:
        request(f"/api/admin/libraries/{elib['id']}", "DELETE", None, token)


def shutil_copy(src, dst):
    import shutil
    shutil.copyfile(src, dst)
