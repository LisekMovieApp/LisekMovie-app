#!/usr/bin/env python3
"""Receives messages of a "Webhook" target and checks that LisekMovie sent them.

    LISEK_SIGNING_KEY=lsw_... python3 webhook_receiver.py --port 9000

Then add a target in Admin -> Notifications: Webhook, http://this-machine:9000/
(for an address in the local network switch it on in the settings there).
"""
import argparse
import hashlib
import hmac
import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

TOLERANCE = 300  # seconds


def genuine(key, timestamp, body, signature, now=None):
    """The signature fits the time and the body, and the message is fresh."""
    try:
        age = abs((now or time.time()) - int(timestamp))
    except (TypeError, ValueError):
        return False
    expected = "sha256=" + hmac.new(key.encode(), timestamp.encode() + b"." + body, hashlib.sha256).hexdigest()
    return age <= TOLERANCE and hmac.compare_digest(expected, signature or "")


class Receiver(BaseHTTPRequestHandler):
    key = ""
    seen = {}

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        if length > 1_000_000:
            return self.answer(413)
        body = self.rfile.read(length)
        if not genuine(self.key, self.headers.get("X-Lisek-Timestamp"), body, self.headers.get("X-Lisek-Signature")):
            return self.answer(401)
        # The same message may come twice (the answer got lost): deal with it once.
        delivery = self.headers.get("X-Lisek-Delivery")
        now = time.time()
        for old in [d for d, at in self.seen.items() if now - at > 86_400]:
            del self.seen[old]
        if delivery not in self.seen:
            self.seen[delivery] = now
            message = json.loads(body)
            print(f'{message["type"]}: {message["text"]}', flush=True)
        self.answer(204)

    def answer(self, status):
        self.send_response(status)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--port", type=int, default=9000)
    options.add_argument("--host", default="127.0.0.1")
    args = options.parse_args()
    Receiver.key = os.environ.get("LISEK_SIGNING_KEY") or sys.exit("set LISEK_SIGNING_KEY first")
    server = ThreadingHTTPServer((args.host, args.port), Receiver)
    print(f"listening on {args.host}:{server.server_port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
