"""Faza 27: several schedules (ramówki) per channel and the channel logo on
screen, end to end on the disposable database: schedules by weekday, the
week plan and its warnings, a simulated day, copying a schedule, and a
real stream with the logo drawn over a programme.

Faza 49 (TST-003): the channels live in a time zone where it is noon now, so
"today" always has hours left and the result does not depend on the clock."""

import datetime
import json
import subprocess
import time
import urllib.request

from phase20_smoke import scan
from phase26_smoke import make_clip
from profiles_smoke import png


def noon_zone():
    """An Etc/GMT zone where it is about 12:00 now, and its offset."""
    hours = 12 - datetime.datetime.now(datetime.timezone.utc).hour
    # The signs of Etc/GMT names are reversed: Etc/GMT-3 is UTC+3.
    return ("UTC" if hours == 0 else f"Etc/GMT{-hours:+d}"), datetime.timezone(datetime.timedelta(hours=hours))


def check_schedules_and_watermark(request, ok_json, sql, base, token, other_token, root, ffmpeg, ffprobe):
    zone, local = noon_zone()
    films = root / "tv27-films"
    films.mkdir()
    make_clip(ffmpeg, films / "Poniedzialek (2001).mp4", "640x360", 25, 20, 440)
    make_clip(ffmpeg, films / "Wtorek (2002).mp4", "640x360", 25, 20, 660)
    library = ok_json("/api/admin/libraries", "POST", {"name": "Ramowki", "library_type": "movies",
                      "root_paths": [str(films)], "save_metadata_in_media_folder": False}, token)
    try:
        scan(request, ok_json, token, library["id"])
        hits = ok_json("/api/admin/tv/sources?q=Wtorek", token=token)
        tuesday_film = next(h for h in hits if h["kind"] == "movie")
        monday_film = next(h for h in ok_json("/api/admin/tv/sources?q=Poniedzialek", token=token) if h["kind"] == "movie")
        channel = ok_json("/api/admin/tv/channels", "POST", {"name": "Ramówkowy", "timezone": zone, "quality": "480p"}, token)
        cid = channel["id"]

        # A new channel has its default schedule; it cannot be deleted.
        schedules = ok_json(f"/api/admin/tv/channels/{cid}/schedules", token=token)
        assert len(schedules) == 1 and schedules[0]["is_default"] and schedules[0]["name"] == "Domyślna", schedules
        default = schedules[0]
        assert request(f"/api/admin/tv/schedules/{default['id']}", "DELETE", None, token)[0] == 409
        slot = {"start_time": None, "start_mode": "strict", "days_of_week": 127, "source_kind": "movie", "source_id": monday_film["id"],
                "play_order": "chronological", "mode": "flood", "count": None, "duration_minutes": None, "tail_mode": "offline",
                "pre_filler_id": None, "mid_filler_id": None, "post_filler_id": None, "tail_filler_id": None,
                "title_override": None, "in_guide": True}
        ok_json(f"/api/admin/tv/schedules/{default['id']}/slots", "PUT", [slot], token)

        # Tomorrow gets its own schedule.
        tomorrow = datetime.datetime.now(local).date() + datetime.timedelta(days=1)
        bit = 1 << tomorrow.weekday()
        body = {"name": "Jutro", "color": "#3b82f6", "days_of_week": bit, "priority": 0, "date_from": None, "date_to": None, "enabled": True}
        for bad in ({**body, "name": ""}, {**body, "color": "blue"}, {**body, "days_of_week": 0}, {**body, "priority": 500},
                    {**body, "date_from": "2026-12-24"}, {**body, "date_from": "2026-12-26", "date_to": "2026-12-24"}):
            assert request(f"/api/admin/tv/channels/{cid}/schedules", "POST", bad, token)[0] == 400, bad
        assert request(f"/api/admin/tv/channels/{cid}/schedules", "POST", body, other_token)[0] == 403
        special = ok_json(f"/api/admin/tv/channels/{cid}/schedules", "POST", body, token)
        assert special["color"] == "#3B82F6" and special["days_of_week"] == bit and not special["is_default"], special
        ok_json(f"/api/admin/tv/schedules/{special['id']}/slots", "PUT", [{**slot, "source_id": tuesday_film["id"]}], token)
        ok_json(f"/api/admin/tv/channels/{cid}/rebuild", "POST", {"mode": "reset"}, token)

        week = ok_json(f"/api/admin/tv/channels/{cid}/week?days=7", token=token)
        plan = {d["date"]: d["schedule_id"] for d in week["days"]}
        assert plan[tomorrow.isoformat()] == special["id"], plan
        assert sum(1 for v in plan.values() if v == default["id"]) == 6, plan
        assert [i["kind"] for i in week["issues"]] == ["uncovered_days"], week["issues"]
        day = ok_json(f"/api/admin/tv/channels/{cid}/day?date={tomorrow.isoformat()}", token=token)
        titles = {e["title"] for e in day if e["kind"] == "content"}
        assert titles <= {"Wtorek", "Poniedzialek"} and "Wtorek" in titles, titles
        # The day starts with the film running at midnight, then only tomorrow's schedule.
        assert all(e["schedule_id"] == special["id"] for e in day[1:]), [e["schedule_id"] for e in day[:3]]
        far = (tomorrow + datetime.timedelta(days=5)).isoformat()
        simulated = ok_json(f"/api/admin/tv/channels/{cid}/day?date={far}", token=token)
        assert simulated and all(e["schedule_id"] for e in simulated), "a day beyond the horizon is simulated"
        assert request(f"/api/admin/tv/channels/{cid}/day?date=2020-01-01", "GET", None, token)[0] == 400

        # Copy the schedule within the channel and to another one.
        other = ok_json("/api/admin/tv/channels", "POST", {"name": "Kopia", "timezone": zone, "quality": "480p"}, token)
        copied = ok_json(f"/api/admin/tv/schedules/{special['id']}/copy", "POST", {"channel_id": other["id"], "name": "Jutro (kopia)"}, token)
        assert copied["channel_id"] == other["id"] and copied["slot_count"] == 1, copied
        twin = ok_json(f"/api/admin/tv/schedules/{special['id']}/copy", "POST", {"channel_id": cid, "name": "Jutro 2"}, token)
        week = ok_json(f"/api/admin/tv/channels/{cid}/week?days=7", token=token)
        assert any(i["kind"] == "overlap" for i in week["issues"]), week["issues"]
        assert request(f"/api/admin/tv/schedules/{twin['id']}", "DELETE", None, token)[0] == 204
        # The Faza 26 API still edits the default schedule.
        assert len(ok_json(f"/api/admin/tv/channels/{cid}/slots", token=token)) == 1

        # The logo on screen: validated, then drawn over the programme.
        upload = urllib.request.Request(base + f"/api/admin/tv/channels/{cid}/logo", method="POST",
                                        data=png(300, 100, (200, 160, 77)), headers={"Authorization": f'LisekMovie Token="{token}"', "Content-Type": "image/png"})
        assert urllib.request.urlopen(upload, timeout=20).status == 204
        mark = {"enabled": True, "corner": "top_left", "margin_pct": 2, "size_pct": 20, "opacity": 1,
                "delay_seconds": 0, "hide_before_end_seconds": 0, "fade_seconds": 0}
        for bad in ({**mark, "corner": "middle"}, {**mark, "size_pct": 90}, {**mark, "opacity": 0}, {**mark, "delay_seconds": 9999}):
            assert request(f"/api/admin/tv/channels/{cid}/watermark", "PUT", bad, token)[0] == 400, bad
        saved = ok_json(f"/api/admin/tv/channels/{cid}/watermark", "PUT", mark, token)
        assert saved["watermark"]["enabled"] and saved["watermark"]["corner"] == "top_left", saved
        assert next(c for c in ok_json("/api/admin/tv/channels", token=token) if c["id"] == cid)["watermark"]["size_pct"] == 20

        started = ok_json(f"/api/tv/channels/{cid}/play", "POST", None, other_token)
        url = started["stream_url"]
        names = []
        deadline = time.time() + 40
        while time.time() < deadline:
            status, playlist, _ = request(url)
            names = [l for l in playlist.decode().splitlines() if l.endswith(".ts")] if status == 200 else []
            if len(names) >= 2:
                break
            time.sleep(1)
        assert names, "the stream with the logo started"
        directory = url.rsplit("/", 1)[0]
        segment = root / "tv27-seg.ts"
        segment.write_bytes(request(f"{directory}/{names[-1]}")[1])
        # 854 wide: logo 170 px wide from x=17, y=17. Its middle is the logo's gold.
        raw = subprocess.run([ffmpeg, "-v", "error", "-i", str(segment), "-frames:v", "1", "-vf", "crop=4:4:100:40", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
                             capture_output=True, check=True).stdout
        r, g, b = raw[0], raw[1], raw[2]
        assert abs(r - 200) < 30 and abs(g - 160) < 30 and abs(b - 77) < 30, ("the logo is on the programme", r, g, b)

        # Faza 27 B: a saved filter as a source, ad weights, a block, cards and idents.
        assert request("/api/admin/tv/filters", "POST", {"name": "Zle", "item_types": ["book"]}, token)[0] == 400
        flt = ok_json("/api/admin/tv/filters", "POST", {"name": "Lata 2000+", "item_types": ["movie"], "year_from": 2002, "library_ids": [library["id"]]}, token)
        assert request("/api/admin/tv/filters", "POST", {"name": "lata 2000+", "item_types": ["movie"]}, token)[0] == 409
        assert ok_json(f"/api/admin/tv/filters/{flt['id']}/preview", token=token)["titles"] == ["Wtorek"]
        assert any(h["kind"] == "filter" for h in ok_json("/api/admin/tv/sources?q=Lata", token=token))
        ads = root / "tv27-ads"
        ads.mkdir()
        make_clip(ffmpeg, ads / "spot.mp4", "640x360", 25, 2, 500)
        make_clip(ffmpeg, ads / "ident.mp4", "640x360", 25, 2, 700)
        folder = ok_json("/api/admin/tv/fillers/folders", "POST", {"path": str(ads)}, token)
        for _ in range(100):
            files = ok_json(f"/api/admin/tv/fillers/folders/{folder['id']}/files", token=token)
            if len(files) == 2:
                break
            time.sleep(.2)
        spot = next(f for f in files if f["path"].endswith("spot.mp4"))
        assert request(f"/api/admin/tv/fillers/files/{spot['id']}", "PUT", {**spot, "weight": 0}, token)[0] == 400
        weighted = ok_json(f"/api/admin/tv/fillers/files/{spot['id']}", "PUT",
                           {"weight": 7, "campaign_from": None, "campaign_to": None, "campaign_days": 127, "campaign_time_from": "00:00", "campaign_time_to": None}, token)
        assert weighted["weight"] == 7 and weighted["campaign_time_from"] == "00:00", weighted
        assert request(f"/api/admin/tv/fillers/folders/{folder['id']}", "PUT", {"enabled": True, "category": "nope"}, token)[0] == 400
        assert request(f"/api/admin/tv/fillers/folders/{folder['id']}", "PUT", {"enabled": True, "category": "ident"}, token)[0] == 204
        nil = "00000000-0000-0000-0000-000000000000"
        block = {"id": nil, "name": "Blok", "kind": "post", "mode": "block", "count": None, "duration_seconds": 5, "pad_minutes": None,
                 "folder_ids": [], "pick": "weighted", "min_gap": 1, "categories": ["ident"]}
        assert request("/api/admin/tv/fillers/presets", "POST", {**block, "duration_seconds": 1}, token)[0] == 400
        assert request("/api/admin/tv/fillers/presets", "POST", {**block, "pick": "lottery"}, token)[0] == 400
        block = ok_json("/api/admin/tv/fillers/presets", "POST", block, token)
        ident = ok_json("/api/admin/tv/fillers/presets", "POST", {**block, "id": nil, "name": "Ident", "kind": "ident", "mode": "count", "count": 1,
                                                                   "duration_seconds": None, "pick": "shuffle"}, token)
        filtered = {**slot, "source_kind": "filter", "source_id": flt["id"], "post_filler_id": block["id"], "post_every": 2,
                    "mid_mode": "interval", "mid_every_minutes": 15}
        assert request(f"/api/admin/tv/schedules/{special['id']}/slots", "PUT", [{**filtered, "mid_every_minutes": 1}], token)[0] == 400
        saved_slots = ok_json(f"/api/admin/tv/schedules/{default['id']}/slots", "PUT", [filtered], token)
        assert saved_slots[0]["post_every"] == 2 and saved_slots[0]["mid_mode"] == "interval" and saved_slots[0]["source_label"] == "Lata 2000+", saved_slots
        bumpers = {"next_up_seconds": 3, "next_up_template": "Zaraz: {title}", "next_up_background": "#102030", "next_up_color": "#ffffff",
                   "next_up_video_id": None, "ident_preset_id": ident["id"], "ident_every_minutes": 5}
        assert request(f"/api/admin/tv/channels/{cid}/bumpers", "PUT", {**bumpers, "next_up_seconds": 99}, token)[0] == 400
        assert ok_json(f"/api/admin/tv/channels/{cid}/bumpers", "PUT", bumpers, token)["bumpers"]["next_up_background"] == "#102030"
        ok_json(f"/api/admin/tv/channels/{cid}/rebuild", "POST", {"mode": "refresh"}, token)
        today = datetime.datetime.now(local).date()
        planned = [e for e in ok_json(f"/api/admin/tv/channels/{cid}/day?date={today.isoformat()}", token=token)
                   if e["starts_at"] > datetime.datetime.now(datetime.timezone.utc).isoformat()][:40]
        kinds = [e["kind"] for e in planned]
        assert "next" in kinds and "ident" in kinds and "post" in kinds, kinds
        nexts = [i for i, k in enumerate(kinds) if k == "next"]
        assert all(kinds[i + 1] == "content" for i in nexts if i + 1 < len(kinds)), kinds
        posts = sum(1 for i, k in enumerate(kinds) if k == "post" and (i == 0 or kinds[i - 1] != "post"))
        contents = sum(1 for k in kinds if k == "content")
        assert posts <= contents // 2 + 1, ("every second programme", kinds)
        progress = ok_json(f"/api/admin/tv/schedules/{default['id']}/progress", token=token)
        assert progress[0]["last_title"] == "Wtorek" and progress[0]["total"] == 1, progress
        assert request(f"/api/admin/tv/slots/{progress[0]['slot_id']}/reset-progress", "POST", None, token)[0] == 204
        assert ok_json(f"/api/admin/tv/schedules/{default['id']}/progress", token=token)[0]["pass"] == 0
        # The stream keeps going through cards and idents.
        time.sleep(8)
        status, playlist, _ = request(url)
        assert status == 200 and b".ts" in playlist, status

        # Faza 27 B4/B5/B6: export and import, a "+1h" copy, the extended guide.
        exported = ok_json(f"/api/admin/tv/channels/{cid}/export", token=token)
        assert exported["format"] == "lisek-tv-channel" and len(exported["schedules"]) == 2, exported.keys()
        assert {p["preset"]["name"] if "preset" in p else p["name"] for p in exported["presets"]} >= {"Blok", "Ident"}, exported["presets"]
        assert request("/api/admin/tv/channels/import", "POST", {**exported, "format": "x"}, token)[0] == 400
        imported = ok_json("/api/admin/tv/channels/import", "POST", exported, token)
        copy_id = imported["channel"]["id"]
        assert imported["channel"]["number"] != channel["number"], "the taken number was replaced"
        assert any("taken" in w for w in imported["warnings"]), imported["warnings"]
        copy_schedules = ok_json(f"/api/admin/tv/channels/{copy_id}/schedules", token=token)
        assert sorted(s["name"] for s in copy_schedules) == sorted(s["name"] for s in schedules + [special]), copy_schedules
        assert sum(s["slot_count"] for s in copy_schedules) == 2
        assert imported["channel"]["bumpers"]["ident_preset_id"] == ident["id"], "presets matched by name"
        plus = ok_json(f"/api/admin/tv/channels/{copy_id}/timeshift", "PUT", {"source": cid, "minutes": 60}, token)
        assert plus["timeshift_of"] == cid
        assert request(f"/api/admin/tv/channels/{cid}/timeshift", "PUT", {"source": copy_id, "minutes": 60}, token)[0] == 400, "no copy of a copy"
        assert request(f"/api/admin/tv/channels/{cid}/timeshift", "PUT", {"source": cid, "minutes": 60}, token)[0] == 400
        # Faza 45: tomorrow, not today. The copy shows the original an hour later,
        # and the original's programme starts now: in the last hour of the UTC day
        # the copy had nothing left for "today" (the test failed by the clock).
        day_after = today + datetime.timedelta(days=1)
        later = ok_json(f"/api/admin/tv/channels/{copy_id}/day?date={day_after.isoformat()}", token=token)
        original = ok_json(f"/api/admin/tv/channels/{cid}/day?date={day_after.isoformat()}", token=token)
        assert later and original, "both have a day"
        starts = {datetime.datetime.fromisoformat(e["starts_at"].replace("Z", "+00:00")) for e in original}
        shifted = {datetime.datetime.fromisoformat(e["starts_at"].replace("Z", "+00:00")) - datetime.timedelta(hours=1) for e in later}
        assert starts & shifted, "the copy runs the same programme an hour later"
        tv_key = ok_json("/api/admin/api-keys", "POST", {"name": "EPG", "scopes": ["iptv"]}, token)
        status, epg, _ = request(f"/iptv/epg.xml?key={tv_key['key']}")
        text = epg.decode()
        assert status == 200 and f"/iptv/poster/" in text, text[:300]
        poster_id = text.split("/iptv/poster/")[1].split("?")[0]
        assert request(f"/iptv/poster/{poster_id}")[0] == 401, "the key is needed"
        assert request(f"/iptv/poster/00000000-0000-0000-0000-000000000001?key={tv_key['key']}")[0] == 404
        ok_json(f"/api/admin/api-keys/{tv_key['id']}", "DELETE", None, token)
        assert request(f"/api/admin/tv/channels/{copy_id}", "DELETE", None, token)[0] == 204

        # Off again: the next piece has no logo.
        ok_json(f"/api/admin/tv/channels/{cid}/watermark", "PUT", {**mark, "enabled": False}, token)
        for c in (cid, other["id"]):
            assert request(f"/api/admin/tv/channels/{c}", "DELETE", None, token)[0] == 204
        assert sql("SELECT count(*) FROM tv_schedules") == "0"
        for p in (block, ident):
            ok_json("/api/admin/tv/fillers/presets/" + p["id"], "DELETE", None, token)
        ok_json("/api/admin/tv/fillers/folders/" + folder["id"], "DELETE", None, token)
        ok_json(f"/api/admin/tv/filters/{flt['id']}", "DELETE", None, token)
    finally:
        request(f"/api/admin/libraries/{library['id']}", "DELETE", None, token)
