"""Copies the achievements' names from the web app's translations to the
messages the server sends (LisekMovie-Backend/lisek-notifications/i18n/achievements.json).
Run it after adding or renaming an achievement."""
import json
from pathlib import Path

root = Path(__file__).resolve().parent.parent
web = {lang: json.loads((root / f"LisekMovie-Frontend/src/lib/i18n/games/{lang}.json").read_text(encoding="utf-8"))["ach"] for lang in ("pl", "en")}
names = {key: {lang: web[lang][key]["name"] for lang in ("pl", "en")} for key in web["pl"]}
(root / "LisekMovie-Backend/lisek-notifications/i18n/achievements.json").write_text(json.dumps(names, ensure_ascii=False, indent="\t") + "\n", encoding="utf-8")
print(f"{len(names)} names")
