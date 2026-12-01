"""Faza 30: the channel studio — filler folders with subfolder
categories, unreadable files kept with a reason, default sets, the
simulator, channel health, EPG templates and the configuration history."""

import time

from phase26_smoke import make_clip


def wait_for(predicate, seconds=60):
    deadline = time.time() + seconds
    while time.time() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(0.5)
    raise AssertionError("timed out")


def check_studio(request, ok_json, sql, token, other_token, root, ffmpeg):
    # 1. The bug: a folder of ads and idents, but nothing to choose.
    tv = root / "f30-tv"
    (tv / "reklamy").mkdir(parents=True)
    (tv / "identy").mkdir()
    make_clip(ffmpeg, tv / "reklamy" / "spot.mp4", "320x180", 25, 2, 440)
    make_clip(ffmpeg, tv / "identy" / "stacja.mp4", "320x180", 25, 1, 880)
    (tv / "zepsuty.mp4").write_bytes(b"not a video")
    sql("DELETE FROM tv_filler_presets")
    folder = ok_json("/api/admin/tv/fillers/folders", "POST", {"path": str(tv)}, token)
    listed = wait_for(lambda: next((f for f in ok_json("/api/admin/tv/fillers/folders", token=token) if f["id"] == folder["id"] and f["scanned_at"]), None))
    assert listed["file_count"] == 2 and listed["problem_count"] == 1 and listed["total_ms"] >= 2900, listed
    files = ok_json(f"/api/admin/tv/fillers/folders/{folder['id']}/files", token=token)
    by = {f["path"].rsplit("/", 1)[-1]: f for f in files}
    assert by["spot.mp4"]["effective_category"] == "ad" and by["stacja.mp4"]["effective_category"] == "ident", by
    problems = ok_json(f"/api/admin/tv/fillers/folders/{folder['id']}/problems", token=token)
    assert [(p["path"].rsplit("/", 1)[-1], p["reason"]) for p in problems] == [("zepsuty.mp4", "probe_failed")], problems
    # A category by hand survives a rescan.
    assert ok_json("/api/admin/tv/fillers/files/category", "PUT", {"file_ids": [by["spot.mp4"]["id"]], "category": "promo"}, token) == {"changed": 1}
    assert request("/api/admin/tv/fillers/files/category", "PUT", {"file_ids": [by["spot.mp4"]["id"]], "category": "x"}, token)[0] == 400
    assert request("/api/admin/tv/fillers/files/category", "PUT", {"file_ids": [by["spot.mp4"]["id"]], "category": None}, other_token)[0] == 403
    assert request(f"/api/admin/tv/fillers/folders/{folder['id']}/scan", "POST", {}, token)[0] == 202
    time.sleep(2)
    again = {f["path"].rsplit("/", 1)[-1]: f for f in ok_json(f"/api/admin/tv/fillers/folders/{folder['id']}/files", token=token)}
    assert again["spot.mp4"]["effective_category"] == "promo" and again["spot.mp4"]["category_manual"] is True
    # Default sets: one click, idempotent.
    created = ok_json("/api/admin/tv/fillers/presets/defaults", "POST", {}, token)["created"]
    assert {p["kind"] for p in created} == {"post", "mid", "pre", "ident", "tail"}, created
    assert ok_json("/api/admin/tv/fillers/presets/defaults", "POST", {}, token)["created"] == []
    check_studio_channel(request, ok_json, sql, token, other_token, root, ffmpeg, folder, created)
    return folder, created


def check_studio_channel(request, ok_json, sql, token, other_token, root, ffmpeg, folder, presets):
    """The studio endpoints on a real channel: simulator, health, EPG
    templates, history and restore, skipping what plays now."""
    films = root / "f30-films"
    films.mkdir()
    make_clip(ffmpeg, films / "Studio Film (2001).mp4", "320x180", 25, 20, 440)
    library = ok_json("/api/admin/libraries", "POST", {"name": "Studio Filmy", "library_type": "movies", "root_paths": [str(films)], "save_metadata_in_media_folder": False}, token)
    from phase20_smoke import scan
    scan(request, ok_json, token, library["id"])
    sql("UPDATE tv_filler_files SET category = 'ad', category_manual = false WHERE path LIKE '%spot.mp4'")
    channel = ok_json("/api/admin/tv/channels", "POST", {"name": "Studio", "timezone": "Europe/Warsaw", "quality": "480p"}, token)
    cid = channel["id"]
    try:
        health = ok_json(f"/api/admin/tv/channels/{cid}/health", token=token)
        assert any(h["code"] == "no_slots" and h["severity"] == "error" for h in health), health
        post = next(p for p in presets if p["kind"] == "post")
        slot = {"start_time": None, "start_mode": "strict", "days_of_week": 127, "source_kind": "library", "source_id": library["id"],
                "play_order": "chronological", "mode": "flood", "count": None, "duration_minutes": None, "tail_mode": "offline",
                "pre_filler_id": None, "mid_filler_id": None, "post_filler_id": post["id"], "tail_filler_id": None,
                "title_override": None, "in_guide": True}
        assert request(f"/api/admin/tv/channels/{cid}/slots", "PUT", [slot], token)[0] in (200, 204)
        sim = ok_json(f"/api/admin/tv/channels/{cid}/simulate?hours=1", token=token)
        kinds = {e["kind"] for e in sim}
        assert "content" in kinds and "post" in kinds, kinds
        assert request(f"/api/admin/tv/channels/{cid}/simulate?hours=1", "GET", None, other_token)[0] == 403
        health = ok_json(f"/api/admin/tv/channels/{cid}/health", token=token)
        assert not any(h["code"] in ("no_slots", "empty_source") for h in health), health
        # A set by category with no files: the health check says so.
        sql(f"UPDATE tv_filler_files SET category = 'signoff', category_manual = true WHERE folder_id = '{folder['id']}'")
        health = ok_json(f"/api/admin/tv/channels/{cid}/health", token=token)
        assert any(h["code"] == "empty_set" for h in health), health
        sql(f"UPDATE tv_filler_files SET category = NULL, category_manual = false WHERE folder_id = '{folder['id']}'")
        # EPG templates.
        assert request(f"/api/admin/tv/channels/{cid}/epg", "PUT", {"title": "x" * 201, "description": None}, token)[0] == 400
        assert ok_json(f"/api/admin/tv/channels/{cid}/epg", "PUT", {"title": "{tytuł}[ ({rok})]", "description": None}, token)["title"] == "{tytuł}[ ({rok})]"
        assert request(f"/api/admin/tv/channels/{cid}/rebuild", "POST", {"mode": "reset"}, token)[0] in (200, 202, 204)
        preview = ok_json(f"/api/admin/tv/channels/{cid}/epg/preview", "POST", {"title": "» {tytuł}", "description": None}, token)
        assert preview and preview[0]["title"].startswith("» "), preview
        guide = ok_json(f"/api/tv/guide?hours=2", token=token)
        mine = next(g for g in guide if g["channel_id"] == cid)
        assert mine["programmes"][0]["title"].endswith("(2001)"), mine["programmes"][0]
        # History and restore.
        first = ok_json(f"/api/admin/tv/channels/{cid}/history", "POST", {"summary": "Pierwsza"}, token)
        assert first["username"] and first["summary"] == "Pierwsza", first
        assert request(f"/api/admin/tv/channels/{cid}/history", "POST", {"summary": "Bez zmian"}, token)[0] == 204
        ok_json(f"/api/admin/tv/channels/{cid}", "PUT", {"name": "Studio 2", "number": channel["number"], "timezone": "Europe/Warsaw", "quality": "720p", "enabled": True, "keep_running": False}, token)
        ok_json(f"/api/admin/tv/channels/{cid}/history", "POST", {"summary": "Druga"}, token)
        assert [h["summary"] for h in ok_json(f"/api/admin/tv/channels/{cid}/history", token=token)] == ["Druga", "Pierwsza"]
        assert request(f"/api/admin/tv/channels/{cid}/history/{first['id']}/restore", "POST", {}, token)[0] == 204
        back = next(c for c in ok_json("/api/admin/tv/channels", token=token) if c["id"] == cid)
        assert back["name"] == "Studio" and back["quality"] == "480p", back
        # Skipping what plays now.
        status = request(f"/api/admin/tv/channels/{cid}/skip", "POST", {}, token)[0]
        assert status in (204, 404), status
    finally:
        request(f"/api/admin/tv/channels/{cid}", "DELETE", None, token)
        request(f"/api/admin/libraries/{library['id']}", "DELETE", None, token)
