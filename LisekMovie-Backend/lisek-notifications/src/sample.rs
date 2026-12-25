//! Made-up events for the preview of a message in the panel.

use serde_json::{Value, json};

use crate::i18n::Lang;
use crate::kinds;

pub fn payload(kind: &str, lang: Lang) -> Value {
    let pl = lang == Lang::Pl;
    let pick = |a: &'static str, b: &'static str| if pl { a } else { b };
    let id = "00000000-0000-0000-0000-000000000000";
    let library = |name: &str| json!({"id": id, "name": name});
    let film = json!({
        "type": "movie", "item_id": id, "library": library(pick("Filmy", "Films")), "title": pick("Lis w mieście", "A Fox in Town"), "year": 2026,
        "overview": pick("Młody lis trafia do wielkiego miasta i uczy się w nim żyć.", "A young fox ends up in a big city and learns to live there."),
        "genres": if pl { json!(["Przygodowy", "Familijny"]) } else { json!(["Adventure", "Family"]) }, "rating": 7.8, "duration_seconds": 5880, "path": "/media/filmy/Lis w mieście (2026).mkv",
    });
    let facts = |height: i64, bytes: i64, codec: &str| json!({"height": height, "size_bytes": bytes, "video_codec": codec});
    match kind {
        kinds::MEDIA_ADDED => json!({"change": "new", "item": film}),
        kinds::MEDIA_REUPLOADED => json!({"change": "reuploaded", "item": film, "reupload": {"before": facts(720, 1_400_000_000, "h264"), "after": facts(2160, 14_200_000_000, "hevc")}}),
        kinds::MEDIA_MISSING => json!({"change": "missing", "item": film}),
        kinds::MEDIA_RESTORED => json!({"change": "restored", "item": film}),
        kinds::SCAN_COMPLETED => json!({"library": library(pick("Filmy", "Films")), "status": "completed", "first_scan": false, "added": 3, "changed": 1, "removed": 0, "unreadable_files": 0, "duration_seconds": 184}),
        kinds::WARNING_OPENED => json!({"category": "library_issues", "kind": "missing_artwork", "level": "warning", "library": library(pick("Filmy", "Films")), "count": 2, "examples": [{"title": pick("Lis w mieście", "A Fox in Town")}, {"title": pick("Pies na wsi", "A Dog in the Country")}]}),
        kinds::REPORT_CREATED => json!({"category": "playback", "excerpt": pick("Film zatrzymuje się w dziesiątej minucie.", "The film stops in the tenth minute."), "item": {"id": id, "title": pick("Lis w mieście", "A Fox in Town")}}),
        kinds::RECORD_BROKEN => json!({"game": "flappy-fox", "difficulty": "hard", "mode": "classic", "period": "all", "score": 87, "previous_score": 74, "first": false, "player": "Ada", "previous_player": "Olek"}),
        kinds::ACHIEVEMENT_RARE => json!({"achievement": "eye_streak_100", "name_pl": "Sto z rzędu", "name_en": "A hundred in a row", "game": "lisie-oko", "tier": "legendary", "rarity": 0.5, "player": "Ada"}),
        kinds::DAILY_LEADER => json!({"game": "lisie-oko", "score": 9350, "player": "Ada"}),
        kinds::DAILY_PERFECT => json!({"game": "lisie-oko", "correct": 10, "total": 10, "score": 9800, "player": "Ada"}),
        kinds::UPDATE_AVAILABLE => json!({"version": "v1.2.0", "current": "1.1.0", "mode": "releases"}),
        kinds::HEALTH => json!({"kind": "disk_low", "level": "warning", "total_bytes": 4_000_000_000_000i64, "free_bytes": 9_500_000_000i64}),
        kinds::WEEKLY => json!({"total": 14, "counts": [{"type": "movie", "count": 11}, {"type": "series", "count": 3, "episodes": 24}], "newest": [{"item": film}],
            "watched": [{"title": pick("Pies na wsi", "A Dog in the Country"), "year": 2024}], "records": [{"game": "flappy-fox", "difficulty": "hard", "mode": "classic", "score": 87, "player": "Ada"}]}),
        _ => json!({}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{Style, compose};

    #[test]
    fn there_is_a_sample_of_every_kind() {
        for kind in kinds::ALL {
            for lang in [Lang::Pl, Lang::En] {
                let note = compose(kind, &payload(kind, lang), None, Style { lang, site: None });
                assert!(note.text().chars().count() > 20, "{kind}: {}", note.text());
            }
        }
    }
}
