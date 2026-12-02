"""Faza 31 smoke: audio streams do not hold the server back.

More streams are opened than the database pool has connections (10), the
browser-style way: the response headers are read and then the body is
left waiting, like a paused <audio> element with a full buffer. While they
hang, the library lists and the audiobook list must still answer at once:
a stream may not keep a database connection (or anything else shared)
for as long as it is open.
"""
import socket
import subprocess
import time
import urllib.parse


def _hold(base, path, token):
    """Opens a GET and reads only the status line and headers."""
    url = urllib.parse.urlsplit(base)
    s = socket.create_connection((url.hostname, url.port), timeout=10)
    s.sendall(f"GET {path} HTTP/1.1\r\nHost: {url.netloc}\r\nAuthorization: LisekMovie Token=\"{token}\"\r\nConnection: keep-alive\r\n\r\n".encode())
    head = b""
    while b"\r\n\r\n" not in head:
        chunk = s.recv(1)
        if not chunk:
            break
        head += chunk
    status = int(head.split(b" ", 2)[1]) if head else 0
    return s, status


def check_streams_do_not_starve(request, ok_json, token, base, root, ffmpeg):
    from phase20_smoke import scan
    shelf = root / "f31-books"
    for name, codec in (("Prus - Lalka", ["-c:a", "libmp3lame", "-b:a", "128k"]), ("Lem - Solaris", ["-c:a", "wmav2"])):
        folder = shelf / name
        folder.mkdir(parents=True)
        ext = "mp3" if "libmp3lame" in codec else "wma"
        subprocess.run([ffmpeg, "-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=300:duration=600", *codec, str(folder / f"Część 1.{ext}")], check=True)
    lib = ok_json("/api/admin/libraries", "POST", {"name": "Audiobooki 31", "library_type": "audiobooks", "root_paths": [str(shelf)], "save_metadata_in_media_folder": False}, token)
    held = []
    try:
        scan(request, ok_json, token, lib["id"])
        listed = ok_json(f"/api/audiobooks/{lib['id']}/books", token=token)
        files = [ok_json(f"/api/audiobooks/books/{b['id']}", token=token)["files"][0] | {"book": b["id"]} for b in listed]
        assert len(files) == 2, listed
        native = next(f for f in files if f["native"])
        converted = next(f for f in files if not f["native"])
        for i in range(12):
            held.append(_hold(base, f"/api/audiobooks/files/{native['id']}/stream", token))
        for i in range(4):
            held.append(_hold(base, f"/api/audiobooks/files/{converted['id']}/stream?start={i * 30}", token))
        assert all(status == 200 for _, status in held), [status for _, status in held]
        time.sleep(1.0)
        for path in ("/api/libraries", f"/api/audiobooks/{lib['id']}/books", f"/api/audiobooks/books/{native['book']}", "/api/auth/me"):
            started = time.time()
            status, _, _ = request(path, token=token)
            took = time.time() - started
            assert status == 200 and took < 3.0, (path, status, f"{took:.2f}s with {len(held)} streams open")
        # A progress save (the heartbeat) goes through as well.
        assert request(f"/api/audiobooks/books/{native['book']}/progress", "PUT", {"position_seconds": 12.5}, token)[0] == 204
    finally:
        for s, _ in held:
            s.close()
        request(f"/api/admin/libraries/{lib['id']}", "DELETE", None, token)
