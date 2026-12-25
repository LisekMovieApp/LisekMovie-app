"""The bot API of LisekMovie for small Python programs. Only the standard library.

    lisek = Lisek("http://192.168.1.10:8096", "lsk_...")
    for event in lisek.events(state="cursor.txt"):
        print(describe(event))

Every event arrives at least once and in order: the place in the stream is
saved after the program has dealt with an event, so a restart continues
where it stopped. docs/API_BOTY.md describes the answers.
"""
import json
import os
import time
import urllib.error
import urllib.parse
import urllib.request


class LisekError(Exception):
    """A refusal that waiting will not fix (a wrong or expired key, a missing scope)."""


class Lisek:
    def __init__(self, address, key, timeout=20):
        self.address = address.rstrip("/")
        self.key = key
        self.timeout = timeout

    def get(self, path, **params):
        """One request; waits when the server asks for it, tries again when it is away."""
        query = urllib.parse.urlencode({k: v for k, v in params.items() if v is not None})
        url = f"{self.address}{path}" + (f"?{query}" if query else "")
        pause = 2
        while True:
            request = urllib.request.Request(url, headers={"X-Lisek-Api-Key": self.key, "Accept": "application/json"})
            try:
                with urllib.request.urlopen(request, timeout=self.timeout) as answer:
                    return json.load(answer)
            except urllib.error.HTTPError as error:
                try:
                    said = json.load(error)
                except ValueError:
                    said = {}
                code = said.get("error_code", f"http_{error.code}")
                if error.code == 429:
                    time.sleep(int(error.headers.get("Retry-After", "5")))
                    continue
                if error.code < 500:
                    raise LisekError(f"{code}: {said.get('message', '')}") from None
            except (urllib.error.URLError, TimeoutError, ConnectionError):
                pass
            # Away or restarting: with growing pauses, at most a minute.
            time.sleep(pause)
            pause = min(pause * 2, 60)

    def picture(self, path, width=500):
        """The bytes of a poster (`item["poster"]`), or None when there is none."""
        request = urllib.request.Request(f"{self.address}{path}?w={width}", headers={"X-Lisek-Api-Key": self.key})
        try:
            with urllib.request.urlopen(request, timeout=self.timeout) as answer:
                return answer.read(5_000_000)
        except urllib.error.HTTPError:
            return None

    def events(self, state, types=None, every=15, once=False, since_time=None):
        """Events one after another, for ever (`once`: until there are no more).

        `state` is the file the place in the stream is kept in. The place moves
        on when the next event is asked for, so an event the program failed on
        comes again after a restart.
        """
        cursor = None
        if os.path.exists(state):
            with open(state, encoding="utf-8") as f:
                cursor = f.read().strip() or None
        started = cursor is not None or since_time is not None
        while True:
            try:
                page = self.get("/api/bot/events", since=cursor, since_time=None if cursor else since_time, types=types)
            except LisekError as error:
                if not str(error).startswith("cursor_expired"):
                    raise
                # Away for longer than events are kept: go on from now.
                cursor, since_time = None, None
                continue
            if started:
                for event in page["events"]:
                    yield event
                    self._keep(state, event["id"])
            started = True
            cursor = page["next_cursor"]
            self._keep(state, cursor)
            if page["has_more"]:
                continue
            if once:
                return
            time.sleep(every)

    @staticmethod
    def _keep(state, cursor):
        # Written beside and moved over, so that a crash never leaves half a file.
        with open(state + ".new", "w", encoding="utf-8") as f:
            f.write(cursor)
        os.replace(state + ".new", state)


KINDS = {"movie": "New film", "concert": "New concert", "album": "New album", "audiobook": "New audiobook", "ebook": "New ebook", "episode": "New episode"}
CHANGES = {"new_series": "New series", "new_season": "New season", "new_episodes": "New episodes", "reuploaded": "Re-uploaded", "missing": "File missing", "restored": "File is back"}


def describe(event):
    """An event as (headline, text); plain text, not escaped for any service."""
    kind, data = event["type"], event["payload"]
    if kind.startswith("media."):
        if data["change"] == "summary":
            what = ", ".join(f'{c["count"]} x {c["type"]}' for c in data["counts"])
            return f'{data["library"]["name"]}: {what}', "\n".join(n["item"]["title"] for n in data["newest"][:10])
        item = data["item"]
        head = CHANGES.get(data["change"]) or KINDS.get(item["type"], "New title")
        title = item["title"] + (f' ({item["year"]})' if item.get("year") else "")
        return f"{head}: {title}", "\n".join(filter(None, [data.get("episodes_label"), item.get("overview")]))
    if kind == "game.record_broken":
        who, before = data["player"] or "Somebody", data["previous_player"] or "somebody"
        return f'{data["game"]} ({data["difficulty"]}): {data["score"]}', f'{who} beat {before}, who had {data["previous_score"]}.'
    if kind == "library.scan_completed":
        return f'Scan of {data["library"]["name"]}: {data["status"]}', f'added {data.get("added", "?")}, changed {data.get("changed", "?")}, removed {data.get("removed", "?")}'
    return kind, ""
