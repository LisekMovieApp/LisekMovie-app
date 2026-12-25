//! The words of messages sent outside, in the language of the target
//! (`i18n/pl.json`, `i18n/en.json`: flat keys, the same in both).

use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Pl,
    En,
}

impl Lang {
    /// `pl` or `en`.
    pub fn parse(code: &str) -> Option<Lang> {
        match code {
            "pl" => Some(Lang::Pl),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::Pl => "pl",
            Lang::En => "en",
        }
    }
}

type Words = HashMap<String, String>;
type Names = HashMap<String, HashMap<String, String>>;

static PL: LazyLock<Words> = LazyLock::new(|| serde_json::from_str(include_str!("../i18n/pl.json")).expect("i18n/pl.json is checked by the tests"));
static EN: LazyLock<Words> = LazyLock::new(|| serde_json::from_str(include_str!("../i18n/en.json")).expect("i18n/en.json is checked by the tests"));
static ACHIEVEMENTS: LazyLock<Names> = LazyLock::new(|| serde_json::from_str(include_str!("../i18n/achievements.json")).expect("i18n/achievements.json is checked by the tests"));

fn words(lang: Lang) -> &'static Words {
    match lang {
        Lang::Pl => &PL,
        Lang::En => &EN,
    }
}

/// The text of `key`, if there is one.
pub fn find(lang: Lang, key: &str) -> Option<&'static str> {
    words(lang).get(key).map(String::as_str)
}

/// The text of `key`; the key itself when it is missing.
pub fn t(lang: Lang, key: &str) -> String {
    find(lang, key).unwrap_or(key).to_owned()
}

/// `{name}` in the text of `key` replaced by `values`.
pub fn fill(lang: Lang, key: &str, values: &[(&str, &str)]) -> String {
    let text = t(lang, key);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    // One pass over the text: a value that contains "{x}" is never filled again.
    while let Some(open) = rest.find('{') {
        let (before, after) = rest.split_at(open);
        out.push_str(before);
        match after[1..].find('}') {
            Some(close) => {
                let name = &after[1..=close];
                match values.iter().find(|(n, _)| *n == name) {
                    Some((_, value)) => out.push_str(value),
                    None => out.push_str(&after[..close + 2]),
                }
                rest = &after[close + 2..];
            }
            None => {
                out.push_str(after);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// "1 film", "2 filmy", "5 filmów": the forms are `key.one`, `key.few`,
/// `key.many`.
pub fn count(lang: Lang, key: &str, n: i64) -> String {
    let form = match lang {
        Lang::En => {
            if n == 1 { "one" } else { "many" }
        }
        Lang::Pl => {
            let (tens, units) = (n.rem_euclid(100), n.rem_euclid(10));
            match n {
                1 => "one",
                _ if (2..=4).contains(&units) && !(12..=14).contains(&tens) => "few",
                _ => "many",
            }
        }
    };
    fill(lang, &format!("{key}.{form}"), &[("n", &n.to_string())])
}

/// The name of an achievement of the games.
pub fn achievement(lang: Lang, key: &str) -> Option<String> {
    ACHIEVEMENTS.get(key)?.get(lang.code()).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_have_the_same_keys_and_placeholders() {
        let names = |t: &str| {
            let mut out: Vec<String> = t.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(n, _)| n.to_owned()).collect();
            out.sort();
            out
        };
        let mut pl: Vec<_> = PL.keys().collect();
        let mut en: Vec<_> = EN.keys().collect();
        pl.sort();
        en.sort();
        assert_eq!(pl, en);
        for (key, text) in PL.iter() {
            assert!(!text.trim().is_empty() && !EN[key].trim().is_empty(), "{key}");
            assert_eq!(names(text), names(&EN[key]), "{key}");
        }
    }

    #[test]
    fn numbers_take_the_right_form() {
        assert_eq!(count(Lang::Pl, "count.movie", 1), "1 film");
        assert_eq!(count(Lang::Pl, "count.movie", 3), "3 filmy");
        assert_eq!(count(Lang::Pl, "count.movie", 5), "5 filmów");
        assert_eq!(count(Lang::Pl, "count.movie", 12), "12 filmów");
        assert_eq!(count(Lang::Pl, "count.movie", 22), "22 filmy");
        assert_eq!(count(Lang::Pl, "count.movie", 112), "112 filmów");
        assert_eq!(count(Lang::En, "count.movie", 1), "1 film");
        assert_eq!(count(Lang::En, "count.movie", 2), "2 films");
    }

    #[test]
    fn a_value_is_never_filled_again() {
        assert_eq!(fill(Lang::En, "{a} {b} {c", &[("a", "{b}"), ("b", "x")]), "{b} x {c");
    }

    /// The names come from the web app's translations; a new achievement
    /// there needs its name here (`tools/achievement_names.py` writes the file).
    #[test]
    fn achievement_names_are_those_of_the_web_app() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../LisekMovie-Frontend/src/lib/i18n/games");
        for lang in ["pl", "en"] {
            let Ok(text) = std::fs::read_to_string(root.join(format!("{lang}.json"))) else { return };
            let web: serde_json::Value = serde_json::from_str(&text).unwrap();
            let web = web["ach"].as_object().unwrap();
            assert_eq!(web.len(), ACHIEVEMENTS.len(), "run tools/achievement_names.py");
            for (key, texts) in web {
                assert_eq!(texts["name"].as_str(), ACHIEVEMENTS.get(key).and_then(|n| n.get(lang)).map(String::as_str), "{key}: run tools/achievement_names.py");
            }
        }
    }
}
