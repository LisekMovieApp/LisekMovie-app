//! Faza 50: which search result is the scanned title.
//!
//! A provider's search answers the full title with its best result first,
//! and it also knows alternative and translated titles, so for the full
//! title the first result is trusted unless a later one carries exactly
//! the title (and year) looked for. The last, loose query
//! ([`crate::query_candidates`] shortens to two words) is different: its
//! first result can be anything that starts alike, so a result is taken
//! only when it resembles the whole scanned title, or, for a title the
//! provider only knows translated, when the year is the same and it shares
//! a real word that was not in the query ("asterix i" finding "Asterix and
//! Obelix: God Save Britannia" of the same year).

use crate::{normalize_query_title, strip_diacritics};

/// How alike a loose query's result must be.
pub const LOOSE_THRESHOLD: f64 = 0.6;

fn words(title: &str) -> Vec<String> {
    strip_diacritics(&normalize_query_title(title))
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// 0.0 to 1.0: the share of words two titles have in common (Dice).
pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, mut b) = (words(a), words(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let total = a.len() + b.len();
    let shared = a
        .iter()
        .filter(|w| {
            b.iter()
                .position(|x| x == *w)
                .map(|i| b.swap_remove(i))
                .is_some()
        })
        .count();
    2.0 * shared as f64 / total as f64
}

/// The index of the result to take. `results`: every title a result is
/// known by, and its year, in the provider's order. `query`: what was sent
/// to the search for the scanned title `wanted`.
pub fn best(
    wanted: &str,
    year: Option<i32>,
    query: &str,
    results: &[(Vec<&str>, Option<i32>)],
) -> Option<usize> {
    let score = |titles: &[&str]| {
        titles
            .iter()
            .map(|t| similarity(wanted, t))
            .fold(0.0, f64::max)
    };
    let year_fits = |found: Option<i32>| match (year, found) {
        (Some(a), Some(b)) => (a - b).abs() <= 1,
        _ => true,
    };
    let exact = |i: &usize| score(&results[*i].0) >= 0.999;
    let same_year = |i: &usize| year.is_some() && results[*i].1 == year;
    let all = || 0..results.len();
    if let Some(found) = all()
        .find(|i| exact(i) && same_year(i))
        .or_else(|| all().find(|i| exact(i) && year_fits(results[*i].1)))
    {
        return Some(found);
    }
    if words(query) == words(wanted) {
        return (!results.is_empty()).then_some(0);
    }
    let sent = words(query);
    let beyond: Vec<String> = words(wanted)
        .into_iter()
        .filter(|w| w.chars().count() >= 4 && !sent.contains(w))
        .collect();
    let shares_more = |titles: &[&str]| {
        titles
            .iter()
            .any(|t| words(t).iter().any(|w| beyond.contains(w)))
    };
    all()
        .filter(|i| year_fits(results[*i].1))
        .map(|i| (i, score(&results[i].0)))
        .filter(|(_, s)| *s >= LOOSE_THRESHOLD)
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(i, _)| i)
        .or_else(|| all().find(|i| same_year(i) && shares_more(&results[*i].0)))
}
