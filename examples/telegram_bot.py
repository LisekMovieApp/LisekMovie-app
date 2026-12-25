#!/usr/bin/env python3
"""Tells a Telegram chat what is new in LisekMovie, with posters.

LisekMovie can write to Telegram by itself (Admin -> Notifications); this
example is for those who want to change what the bot does.

    export LISEK_URL=http://192.168.1.10:8096 LISEK_KEY=lsk_... \\
           TELEGRAM_TOKEN=123456789:AA... TELEGRAM_CHAT=-1001234567890
    python3 telegram_bot.py

The key needs the scopes `events:read` and `media:recent`. Only the standard
library is used.
"""
import argparse
import html
import json
import os
import sys
import time
import urllib.error
import urllib.request
import uuid

from lisek_events import Lisek, describe


class Telegram:
    def __init__(self, token, chat, api="https://api.telegram.org"):
        self.base = f"{api}/bot{token}"
        self.chat = chat

    def _post(self, method, fields, photo=None):
        boundary = uuid.uuid4().hex
        body = b""
        for name, value in fields.items():
            body += f'--{boundary}\r\nContent-Disposition: form-data; name="{name}"\r\n\r\n{value}\r\n'.encode()
        if photo:
            body += f'--{boundary}\r\nContent-Disposition: form-data; name="photo"; filename="poster.jpg"\r\nContent-Type: image/jpeg\r\n\r\n'.encode() + photo + b"\r\n"
        body += f"--{boundary}--\r\n".encode()
        while True:
            request = urllib.request.Request(f"{self.base}/{method}", data=body, headers={"Content-Type": f"multipart/form-data; boundary={boundary}"})
            try:
                with urllib.request.urlopen(request, timeout=30):
                    return
            except urllib.error.HTTPError as error:
                said = json.loads(error.read() or b"{}")
                wait = said.get("parameters", {}).get("retry_after")
                if error.code != 429 or not wait:
                    # Never print the address: it contains the token.
                    raise RuntimeError(f"Telegram refused: {said.get('description', error.code)}") from None
                time.sleep(wait)

    def send(self, headline, text, photo=None):
        # Titles come from file names and the internet: always escape them.
        limit = 1024 if photo else 4096
        message = f"<b>{html.escape(headline[:200])}</b>\n{html.escape(text[: limit - 300])}"
        fields = {"chat_id": self.chat, "parse_mode": "HTML"}
        if photo:
            self._post("sendPhoto", {**fields, "caption": message}, photo)
        else:
            self._post("sendMessage", {**fields, "text": message})


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--once", action="store_true", help="send what is waiting and stop")
    options.add_argument("--state", default="telegram_bot.cursor", help="file with the place in the stream")
    options.add_argument("--since", help="on the first run: everything from this moment (2026-12-24T00:00:00Z)")
    args = options.parse_args()
    lisek = Lisek(os.environ["LISEK_URL"], os.environ["LISEK_KEY"])
    telegram = Telegram(os.environ["TELEGRAM_TOKEN"], os.environ["TELEGRAM_CHAT"], os.environ.get("TELEGRAM_API", "https://api.telegram.org"))
    for event in lisek.events(args.state, types="media.added,media.reuploaded", once=args.once, since_time=args.since):
        headline, text = describe(event)
        poster = event["payload"].get("item", {}).get("poster")
        telegram.send(headline, text, lisek.picture(poster) if poster else None)
        print(f"sent {event['id']}: {headline}", flush=True)


if __name__ == "__main__":
    try:
        main()
    except KeyError as missing:
        sys.exit(f"set {missing} first (see the beginning of this file)")
    except KeyboardInterrupt:
        pass
