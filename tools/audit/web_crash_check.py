"""Faza 48 (audit): does one unauthenticated client stop the web app's process?

Starts LisekMovie-Frontend/server.js (needs `npm run build`) against a stub
backend on loopback, sends one hostile connection per case and reports
whether the Node process survived. Only ever talks to its own processes.

Usage: python tools/audit/web_crash_check.py [--node node] [--out FILE]
"""
import argparse, http.server, json, os, re, socket, struct, subprocess, sys, tempfile, threading, time, urllib.request
from pathlib import Path

WEB = Path(__file__).resolve().parents[2] / "LisekMovie-Frontend"


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Stub(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        if "slow" in self.path:
            time.sleep(0.5)
        if "die" in self.path:  # the backend goes away instead of answering
            reset(self.connection)
            return
        if "accept" in self.path:  # a WebSocket the backend accepts and keeps talking to
            self.connection.sendall(b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n")
            try:
                for _ in range(200):
                    self.connection.sendall(b"\x81\x02hi" * 200)
                    time.sleep(0.01)
            except OSError:
                pass
            self.close_connection = True
            return
        if "cut" in self.path:  # the backend dies in the middle of a file
            self.send_response(200)
            self.send_header("Content-Length", "1000000")
            self.end_headers()
            self.wfile.write(b"x" * 1000)
            self.wfile.flush()
            self.connection.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            self.connection.close()
            return
        size = 5_000_000 if "big" in self.path else 2
        self.send_response(401 if "socket" in self.path else 200)
        self.send_header("Content-Length", str(size))
        self.end_headers()
        try:
            self.wfile.write(b"x" * size)
        except OSError:
            pass

    do_POST = do_GET

    def log_message(self, *a):
        pass


def reset(s):
    s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
    s.close()


UPGRADE = "GET {} HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
PLAIN = "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n"


def case(port, raw, wait_answer=False, delay=0.1, rst=True, times=1):
    for _ in range(times):
        one(port, raw, wait_answer, delay, rst)


def one(port, raw, wait_answer, delay, rst):
    s = socket.create_connection(("127.0.0.1", port), timeout=5)
    s.sendall(raw.encode("latin-1"))
    if wait_answer:
        try:
            s.recv(4096)
        except OSError:
            pass
    time.sleep(delay)
    reset(s) if rst else s.close()


CASES = {
    "normal page (control)": (PLAIN.format("GET", "/login", "x"), dict(wait_answer=True, rst=False)),
    "upgrade, client resets while the backend is answering": (UPGRADE.format("/api/slow"), {}),
    "upgrade refused by the backend, client resets after the answer": (UPGRADE.format("/api/notifications/socket"), dict(wait_answer=True)),
    "upgrade, client closes normally": (UPGRADE.format("/api/slow"), dict(rst=False)),
    "download, client resets half way": (PLAIN.format("GET", "/api/big", "x"), dict(wait_answer=True)),
    "backend dies in the middle of an answer": (PLAIN.format("GET", "/api/cut", "x"), dict(wait_answer=True, rst=False, delay=0.5)),
    "accepted WebSocket, client resets while data flows": (UPGRADE.format("/api/accept"), dict(wait_answer=True)),
    "accepted WebSocket, client closes": (UPGRADE.format("/api/accept"), dict(wait_answer=True, rst=False)),
    "backend dies during an upgrade": (UPGRADE.format("/api/die"), dict(wait_answer=True, rst=False)),
    "backend dies during an upgrade, client resets too": (UPGRADE.format("/api/die"), dict(delay=0)),
    "upgrade outside /api, client resets": (UPGRADE.format("/other"), dict(delay=0)),
    "100 upgrades reset at once": (UPGRADE.format("/api/slow"), dict(delay=0, times=100)),
    "100 refused upgrades reset": (UPGRADE.format("/api/notifications/socket"), dict(wait_answer=True, delay=0, times=100)),
    "100 downloads reset half way": (PLAIN.format("GET", "/api/big", "x"), dict(wait_answer=True, delay=0, times=100)),
    "not HTTP at all": ("\x16\x03\x01garbage\r\n\r\n", dict(wait_answer=True)),
    "upload aborted by a reset": ("POST /api/slow HTTP/1.1\r\nHost: x\r\nContent-Length: 100000\r\n\r\nabc", {}),
    "malformed percent escape": (PLAIN.format("GET", "/%E0%A4%A", "x"), dict(wait_answer=True, rst=False)),
    "double-encoded percent escape": (PLAIN.format("GET", "/media/%25", "x"), dict(wait_answer=True, rst=False)),
    "bad Host header": (PLAIN.format("GET", "/login", "a b<>"), dict(wait_answer=True, rst=False)),
    "absolute-form target": (PLAIN.format("GET", "http://[/login", "x"), dict(wait_answer=True, rst=False)),
    "double slash target": (PLAIN.format("GET", "//", "x"), dict(wait_answer=True, rst=False)),
    "TRACE method": (PLAIN.format("TRACE", "/login", "x"), dict(wait_answer=True, rst=False)),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--node", default="node")
    ap.add_argument("--out")
    args = ap.parse_args()
    stub = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Stub)
    stub.handle_error = lambda *a: None
    threading.Thread(target=stub.serve_forever, daemon=True).start()
    results = {}
    for name, (raw, how) in CASES.items():
        port = free_port()
        env = {**os.environ, "LISEK_API_URL": f"http://127.0.0.1:{stub.server_port}", "PORT": str(port), "HOST": "127.0.0.1"}
        with tempfile.TemporaryFile() as log:
            web = subprocess.Popen([args.node, "server.js"], cwd=WEB, env=env, stdout=log, stderr=log)
            for _ in range(100):
                try:
                    socket.create_connection(("127.0.0.1", port), timeout=1).close()
                    break
                except OSError:
                    time.sleep(0.1)
            case(port, raw, **how)
            time.sleep(0.8)
            dead = web.poll() is not None
            if not dead:  # alive also means: still answers
                try:
                    with urllib.request.urlopen(f"http://127.0.0.1:{port}/healthz", timeout=5) as answer:
                        dead = answer.status != 200
                except OSError:
                    dead = True
            log.seek(0)
            err = re.search(r"^\w*Error.*$", log.read().decode(errors="replace"), re.M)
            results[name] = {"process": "DEAD" if dead else "alive", **({"error": err[0]} if err else {})}
            web.kill()
            web.wait()
    text = json.dumps(results, indent=1)
    print(text)
    if args.out:
        Path(args.out).write_text(text)
    return 1 if any(r["process"] == "DEAD" for r in results.values()) else 0


if __name__ == "__main__":
    sys.exit(main())
