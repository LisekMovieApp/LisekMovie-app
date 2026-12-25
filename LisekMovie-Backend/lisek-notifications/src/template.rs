//! An administrator's own text of a message: words with `{variables}`.
//! Nothing is executed and a value is never read as a template again.
//! Every variable has an English and a Polish name (with and without
//! Polish letters), so that a template reads naturally in either language.

use std::collections::BTreeMap;

/// The longest template.
pub const MAX_CHARS: usize = 1000;

/// The value of each variable, by its English name.
pub type Values = BTreeMap<&'static str, String>;

/// `(English name, Polish names)`.
pub const VARIABLES: &[(&str, &[&str])] = &[
    ("headline", &["nagłówek", "naglowek"]),
    ("title", &["tytuł", "tytul"]),
    ("year", &["rok"]),
    ("season", &["sezon"]),
    ("episodes", &["odcinki"]),
    ("type", &["typ"]),
    ("library", &["biblioteka"]),
    ("overview", &["opis"]),
    ("genres", &["gatunki"]),
    ("rating", &["ocena"]),
    ("author", &["autor"]),
    ("count", &["liczba"]),
    ("game", &["gra"]),
    ("level", &["poziom"]),
    ("score", &["wynik"]),
    ("previous", &["poprzedni"]),
    ("player", &["gracz"]),
    ("previous_player", &["poprzedni_gracz"]),
    ("version", &["wersja"]),
    ("link", &["adres"]),
];

fn canonical(name: &str) -> Option<&'static str> {
    let name = name.trim().to_lowercase();
    VARIABLES.iter().find(|(en, pl)| *en == name || pl.contains(&name.as_str())).map(|(en, _)| *en)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Variable(&'static str),
}

/// Why a template is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateError {
    TooLong,
    /// `{name}` is no variable.
    Unknown(String),
    /// A `{` without its `}`.
    Unclosed,
}

fn parse(template: &str) -> Result<Vec<Part>, TemplateError> {
    if template.chars().count() > MAX_CHARS {
        return Err(TemplateError::TooLong);
    }
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        if open > 0 {
            out.push(Part::Text(rest[..open].to_owned()));
        }
        let after = &rest[open + 1..];
        let close = after.find('}').ok_or(TemplateError::Unclosed)?;
        let name = &after[..close];
        out.push(Part::Variable(canonical(name).ok_or_else(|| TemplateError::Unknown(crate::text::clip(&crate::text::line(name), 40)))?));
        rest = &after[close + 1..];
    }
    if !rest.is_empty() {
        out.push(Part::Text(rest.to_owned()));
    }
    Ok(out)
}

pub fn check(template: &str) -> Result<(), TemplateError> {
    parse(template).map(|_| ())
}

/// The template with its variables filled in. A variable without a value
/// leaves nothing behind, brackets around it included.
pub fn render(template: &str, values: &Values) -> Result<String, TemplateError> {
    let mut out = String::new();
    for part in parse(template)? {
        match part {
            Part::Text(t) => out.push_str(&t),
            Part::Variable(v) => match values.get(v).filter(|v| !v.is_empty()) {
                Some(value) => out.push_str(value),
                None => out.push('\u{0}'),
            },
        }
    }
    for (empty, with) in [("(\u{0})", ""), ("[\u{0}]", ""), ("„\u{0}”", ""), ("\"\u{0}\"", ""), (": \u{0}", ""), ("\u{0}", "")] {
        out = out.replace(empty, with);
    }
    Ok(crate::text::block(&out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> Values {
        [("title", "Lis {rok}".to_owned()), ("year", "2020".to_owned()), ("library", "Filmy".to_owned())].into()
    }

    #[test]
    fn variables_in_both_languages() {
        assert_eq!(render("{Tytuł} ({rok}) w {biblioteka}", &values()).unwrap(), "Lis {rok} (2020) w Filmy", "a value is not a template");
        assert_eq!(render("{title}|{tytul}| {year}", &values()).unwrap(), "Lis {rok}|Lis {rok}| 2020");
    }

    #[test]
    fn missing_values_leave_no_traces() {
        assert_eq!(render("{title} ({season}) Ocena: {rating}\n\n\n{opis}\nKoniec", &values()).unwrap(), "Lis {rok} Ocena\n\nKoniec");
    }

    #[test]
    fn unknown_names_and_broken_brackets_are_refused() {
        assert_eq!(check("{haslo}"), Err(TemplateError::Unknown("haslo".into())));
        assert_eq!(check("{title"), Err(TemplateError::Unclosed));
        assert_eq!(check("{}"), Err(TemplateError::Unknown(String::new())));
        assert_eq!(check(&"x".repeat(1001)), Err(TemplateError::TooLong));
        assert_eq!(check("bez zmiennych } i tyle"), Ok(()));
    }

    #[test]
    fn every_variable_has_its_own_names() {
        let mut names: Vec<&str> = VARIABLES.iter().flat_map(|(en, pl)| std::iter::once(en).chain(pl.iter())).copied().collect();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all);
        for (en, pl) in VARIABLES {
            for name in std::iter::once(en).chain(pl.iter()) {
                assert_eq!(canonical(name), Some(*en));
            }
        }
    }
}
