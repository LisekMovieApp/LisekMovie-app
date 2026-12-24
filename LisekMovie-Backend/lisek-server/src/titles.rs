//! Faza 51: when an item may take its provider's title.
//!
//! Scans never did: the title in the file's name stayed ("Ciezarowka przez
//! Route 66"), because a search by title can find another film. It can stay
//! that way where the match is unsure. Where it is certain (found by an id,
//! or the same title but for accents, case and punctuation, in the metadata
//! language or in the original), the provider spells it better.

use lisek_db::EnrichTarget;
use lisek_db::identity::RefusedId;
use lisek_library::compact_key;
use lisek_library::naming::claim::Claim;
use lisek_library::naming::title::read_title;
use lisek_plugin_api::ProviderMatch;
use serde_json::Value;

use crate::metadata_cascade;

fn text<'a>(matched: &'a ProviderMatch, field: &str) -> Option<&'a str> {
    matched.fields.get(field).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty())
}

/// The match is of the title asked for, and of its year when both are known.
pub fn same_title(target: &EnrichTarget, matched: &ProviderMatch) -> bool {
    let (title, year) = match target {
        EnrichTarget::Movie { title, year } => (title.clone(), *year),
        EnrichTarget::Series { title, year } => {
            let read = read_title(title);
            (read.title, year.or(read.year))
        }
    };
    let key = compact_key(&title);
    let titles = ["title", "original_title"].iter().filter_map(|f| text(matched, f)).any(|t| compact_key(t) == key);
    let years = match (year, metadata_cascade::year_of(&matched.fields)) {
        (Some(a), Some(b)) => (i64::from(a) - b).abs() <= 1,
        _ => true,
    };
    titles && years
}

/// The provider's title, when it is in the metadata language: one left in
/// the original language is only taken as a better spelling of the name.
pub fn provider_title(target: &EnrichTarget, matched: &ProviderMatch, language: &str) -> Option<String> {
    let title = text(matched, "title")?;
    let current = match target {
        EnrichTarget::Movie { title, .. } | EnrichTarget::Series { title, .. } => title,
    };
    let respelled = compact_key(title) == compact_key(&read_title(current).title);
    let foreign = metadata_cascade::untranslated_title(matched, language) || matched.fields.pointer("/language_from/title").is_some();
    if foreign && !respelled {
        return None;
    }
    // A series told apart by its year keeps the year.
    let title = match target {
        EnrichTarget::Series { title: name, .. } => match read_title(name).year {
            Some(year) if respelled => format!("{title} ({year})"),
            _ => title.to_owned(),
        },
        EnrichTarget::Movie { .. } => title.to_owned(),
    };
    (title != *current).then_some(title)
}

/// The title goes back to what the name says when it is the one of a match by
/// an id that was another production's.
pub fn title_of_name(target: &EnrichTarget, claim: &Claim, refused: &[RefusedId]) -> Option<String> {
    let current = match target {
        EnrichTarget::Movie { title, .. } | EnrichTarget::Series { title, .. } => title,
    };
    let key = compact_key(&read_title(current).title);
    let title = claim.titles.first()?;
    (key != compact_key(title) && refused.iter().any(|r| compact_key(&r.title) == key)).then(|| title.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn matched(fields: Value) -> ProviderMatch {
        ProviderMatch { fields, ..ProviderMatch::default() }
    }

    fn film(title: &str, year: Option<i32>) -> EnrichTarget {
        EnrichTarget::Movie { title: title.into(), year }
    }

    #[test]
    fn a_title_without_accents_gets_them_back() {
        let found = matched(json!({"title": "Ciężarówką przez Route 66", "original_title": "Ice Road Truckers", "original_language": "en", "year": 2010}));
        let name = film("Ciezarowka przez Route 66", None);
        assert!(same_title(&name, &found));
        assert_eq!(provider_title(&name, &found, "pl").as_deref(), Some("Ciężarówką przez Route 66"));
        let german = matched(json!({"title": "Das Leben der Anderen", "year": 2006}));
        assert_eq!(provider_title(&film("das leben der anderen", Some(2006)), &german, "de").as_deref(), Some("Das Leben der Anderen"));
    }

    #[test]
    fn an_original_title_is_as_good_as_a_translated_one() {
        let found = matched(json!({"title": "Dom z papieru", "original_title": "La casa de papel", "original_language": "es", "year": 2017}));
        let name = EnrichTarget::Series { title: "La Casa de Papel".into(), year: None };
        assert!(same_title(&name, &found));
        assert_eq!(provider_title(&name, &found, "pl").as_deref(), Some("Dom z papieru"));
    }

    #[test]
    fn unsure_matches_and_foreign_titles_leave_the_name() {
        let other = matched(json!({"title": "Lost Girl", "year": 2010}));
        assert!(!same_title(&film("Lost", None), &other));
        let remake = matched(json!({"title": "The Thing", "year": 1982}));
        assert!(!same_title(&film("The Thing", Some(2011)), &remake));
        // No translation: the plugin gives the original title.
        let japanese = matched(json!({"title": "ナルト", "original_title": "ナルト", "original_language": "ja"}));
        assert_eq!(provider_title(&EnrichTarget::Series { title: "Naruto".into(), year: None }, &japanese, "pl"), None);
    }

    #[test]
    fn a_series_told_apart_by_its_year_keeps_it() {
        let found = matched(json!({"title": "Battlestar Galactica", "year": 2004}));
        let name = EnrichTarget::Series { title: "Battlestar galactica (2003)".into(), year: None };
        assert!(same_title(&name, &found));
        assert_eq!(provider_title(&name, &found, "en").as_deref(), Some("Battlestar Galactica (2003)"));
    }
}
