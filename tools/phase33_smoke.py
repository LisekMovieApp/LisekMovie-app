"""Faza 33 smoke: film and series idents kept apart.

Two folders of station idents (films, series), a set for each with its
colour; a set draws only from its own folder; filler rules by programme
kind are stored, checked and planned; the health check finds sets that
share one pool and kinds of programme without a set; the default sets
take the film and series folders by their names; "show the next draws".
"""
import time

from phase26_smoke import make_clip
from phase30_smoke import wait_for


def check_ident_sets(request, ok_json, sql, token, other_token, root, ffmpeg):
    from phase20_smoke import scan
    base = root / "f33"
    for name, tone in (("film", 500), ("seriale", 700)):
        (base / name / "identy").mkdir(parents=True)
        for i in (1, 2):
            make_clip(ffmpeg, base / name / "identy" / f"{name}{i}.mp4", "320x180", 25, 1, tone + i * 10)
    folders = {}
    for name in ("film", "seriale"):
        folder = ok_json("/api/admin/tv/fillers/folders", "POST", {"path": str(base / name)}, token)
        folders[name] = wait_for(lambda f=folder: next((x for x in ok_json("/api/admin/tv/fillers/folders", token=token) if x["id"] == f["id"] and x["scanned_at"] and x["file_count"] == 2), None))
    files = {name: ok_json(f"/api/admin/tv/fillers/folders/{f['id']}/files", token=token) for name, f in folders.items()}
    assert all(x["effective_category"] == "ident" for fs in files.values() for x in fs), files
    file_ids = {name: {x["id"] for x in fs} for name, fs in files.items()}

    def preset(name, folder_ids, kind, color, categories=("ident",)):
        body = {"name": name, "kind": "ident", "mode": "count", "count": 1, "folder_ids": folder_ids, "pick": "shuffle", "min_gap": 1,
                "categories": list(categories), "file_ids": [], "color": color, "content_kind": kind, "icon": "🎬", "description": None, "sort_order": 0}
        return ok_json("/api/admin/tv/fillers/presets", "POST", body, token)

    film = preset("F33 Ident filmowy", [folders["film"]["id"]], "movie", "#2563eb")
    series = preset("F33 Ident serialowy", [folders["seriale"]["id"]], "episode", "#DC2626")
    assert film["color"] == "#2563EB" and film["content_kind"] == "movie", film
    assert request("/api/admin/tv/fillers/presets", "POST", {**film, "id": "00000000-0000-0000-0000-000000000000", "name": "Zły kolor", "color": "niebieski"}, token)[0] == 400
    assert request("/api/admin/tv/fillers/presets", "POST", {**film, "id": "00000000-0000-0000-0000-000000000000", "name": "Zły typ", "content_kind": "anime"}, token)[0] == 400
    # The next draws come from the set's own folder only.
    picks = ok_json(f"/api/admin/tv/fillers/presets/{film['id']}/preview?count=6", token=token)
    assert len(picks) == 6 and {p["file_id"] for p in picks} <= file_ids["film"], picks
    assert request(f"/api/admin/tv/fillers/presets/{film['id']}/preview", "GET", None, other_token)[0] == 403

    # A channel with films and episodes.
    films = root / "f33-films"
    films.mkdir()
    make_clip(ffmpeg, films / "Ident Film (2001).mp4", "320x180", 25, 20, 440)
    library = ok_json("/api/admin/libraries", "POST", {"name": "F33 Filmy", "library_type": "movies", "root_paths": [str(films)], "save_metadata_in_media_folder": False}, token)
    scan(request, ok_json, token, library["id"])
    channel = ok_json("/api/admin/tv/channels", "POST", {"name": "F33 Canal", "timezone": "Europe/Warsaw", "quality": "480p"}, token)
    cid = channel["id"]
    try:
        def rule(kind, preset_id, position="pre", **extra):
            return {"id": "00000000-0000-0000-0000-000000000000", "position": position, "applies_to": kind, "preset": preset_id, "every": 1, "chance": 100, "from": None, "to": None, "days": 127, **extra}

        slot = {"start_time": None, "start_mode": "strict", "days_of_week": 127, "source_kind": "library", "source_id": library["id"],
                "play_order": "chronological", "mode": "flood", "count": None, "duration_minutes": None, "tail_mode": "offline",
                "pre_filler_id": None, "mid_filler_id": None, "post_filler_id": None, "tail_filler_id": None, "title_override": None, "in_guide": True,
                "filler_rules": [rule("movie", film["id"]), rule("episode", series["id"])]}
        for bad in ([rule("movie", film["id"], every=0)], [rule("movie", film["id"], position="ident")], [rule("movie", film["id"], chance=101)]):
            assert request(f"/api/admin/tv/channels/{cid}/slots", "PUT", [{**slot, "filler_rules": bad}], token)[0] == 400, bad
        assert request(f"/api/admin/tv/channels/{cid}/slots", "PUT", [slot], token)[0] in (200, 204)
        stored = ok_json(f"/api/admin/tv/channels/{cid}/slots", token=token)[0]["filler_rules"]
        assert [r["applies_to"] for r in stored] == ["movie", "episode"] and all(r["id"] != "00000000-0000-0000-0000-000000000000" for r in stored), stored
        # The film gets the film ident (by its set), never the series one.
        sim = ok_json(f"/api/admin/tv/channels/{cid}/simulate?hours=3", token=token)
        pres = [e for e in sim if e["kind"] == "pre"]
        assert pres and all(e["preset_id"] == film["id"] for e in pres), pres
        health = ok_json(f"/api/admin/tv/channels/{cid}/health", token=token)
        assert not any(h["code"].startswith("sets_") for h in health), health
        # Only a series rule on a film library: films get nothing, and the panel says so.
        assert request(f"/api/admin/tv/channels/{cid}/slots", "PUT", [{**slot, "filler_rules": [rule("episode", series["id"])]}], token)[0] in (200, 204)
        sim = ok_json(f"/api/admin/tv/channels/{cid}/simulate?hours=3", token=token)
        assert not any(e["kind"] == "pre" for e in sim), sim
        health = ok_json(f"/api/admin/tv/channels/{cid}/health", token=token)
        assert any(h["code"] == "kind_without_set" and h["params"]["kind"] == "movie" for h in health), health
        # Two sets by category alone, for films and for series: one pool. Reported.
        pool_film = preset("F33 Pula film", [], "movie", "#16A34A")
        pool_series = preset("F33 Pula serial", [], "episode", "#DB2777")
        assert request(f"/api/admin/tv/channels/{cid}/slots", "PUT", [{**slot, "filler_rules": [rule("movie", pool_film["id"]), rule("episode", pool_series["id"])]}], token)[0] in (200, 204)
        health = ok_json(f"/api/admin/tv/channels/{cid}/health", token=token)
        assert any(h["code"] == "sets_share_files" for h in health), health
        # Station idents by kind on the channel.
        bumpers = {"next_up_seconds": 0, "next_up_template": "Zaraz: {title}", "next_up_background": "#102030", "next_up_color": "#ffffff",
                   "next_up_video_id": None, "ident_preset_id": None, "ident_every_minutes": 5, "ident_rules": [rule("movie", film["id"], position="ident")]}
        saved = ok_json(f"/api/admin/tv/channels/{cid}/bumpers", "PUT", bumpers, token)["bumpers"]
        assert saved["ident_rules"][0]["preset"] == film["id"], saved
        assert request(f"/api/admin/tv/channels/{cid}/bumpers", "PUT", {**bumpers, "ident_rules": [rule("movie", film["id"])]}, token)[0] == 400
        assert request(f"/api/admin/tv/channels/{cid}/slots", "PUT", [{**slot, "filler_rules": []}], token)[0] in (200, 204)
        sim = ok_json(f"/api/admin/tv/channels/{cid}/simulate?hours=2", token=token)
        idents = [e for e in sim if e["kind"] == "ident"]
        assert idents and all(e["preset_id"] == film["id"] for e in idents), sim
        # Default sets: the film and series idents take the folders named so.
        sql("DELETE FROM tv_filler_presets WHERE name IN ('Ident filmowy', 'Ident serialowy')")
        created = {p["name"]: p for p in ok_json("/api/admin/tv/fillers/presets/defaults", "POST", {}, token)["created"]}
        assert created["Ident filmowy"]["folder_ids"] == [folders["film"]["id"]], created["Ident filmowy"]
        assert created["Ident serialowy"]["folder_ids"] == [folders["seriale"]["id"]], created["Ident serialowy"]
        assert (created["Ident filmowy"]["color"], created["Ident serialowy"]["color"]) == ("#2563EB", "#DC2626")
        # The export of a channel carries the rules by set name.
        assert request(f"/api/admin/tv/channels/{cid}/slots", "PUT", [slot], token)[0] in (200, 204)
        export = ok_json(f"/api/admin/tv/channels/{cid}/export", token=token)
        exported_slot = export["schedules"][0]["slots"][0]
        assert exported_slot["rule_presets"] == ["F33 Ident filmowy", "F33 Ident serialowy"] and all(r["preset"] is None for r in exported_slot["filler_rules"]), exported_slot
        assert export["channel"]["ident_rule_presets"] == ["F33 Ident filmowy"], export["channel"]
    finally:
        request(f"/api/admin/tv/channels/{cid}", "DELETE", None, token)
        request(f"/api/admin/libraries/{library['id']}", "DELETE", None, token)
        time.sleep(0.2)
