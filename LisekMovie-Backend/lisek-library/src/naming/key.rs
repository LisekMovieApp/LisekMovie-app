//! Faza 51: when two names mean the same title.
//!
//! [`canonical_key`] turns a name into a form that does not depend on how
//! it was typed: letter case, spaces, underscores, dots, hyphens and other
//! punctuation, composed or decomposed accents (macOS writes the latter),
//! full-width letters, and accents that were left out ("Ciezarowka" and
//! "Ciężarówka"). [`compact_key`] also ignores the spaces ("Złomowisko PL"
//! and "zlomowiskopl"); it is what series are told apart by.
//!
//! No language is special here. Accents are removed only where they are
//! marks on a letter of an alphabet (Latin, Greek, Cyrillic); in scripts
//! where such a mark makes another letter (Japanese か and が, Hindi and Thai
//! vowels) it stays.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Letters Unicode does not take apart into a base letter and a mark.
fn plain(c: char) -> Option<&'static str> {
    Some(match c {
        'ł' => "l",
        'đ' | 'ð' => "d",
        'ø' => "o",
        'ħ' => "h",
        'ŧ' => "t",
        'ı' => "i",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'þ' => "th",
        'ς' => "σ",
        _ => return None,
    })
}

/// Marks that only decorate a letter: the "Combining Diacritical Marks"
/// blocks, not the vowel signs and voicing marks of other scripts.
fn is_accent(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}')
}

/// The name with one spelling: lower case, no accents, words separated by
/// single spaces, no punctuation. Empty when the name has no letter or
/// digit.
pub fn canonical_key(name: &str) -> String {
    let folded: String = name
        .nfkd()
        .flat_map(char::to_lowercase)
        // Lower case of some letters brings a mark of its own (İ).
        .nfkd()
        .filter(|c| !is_accent(*c))
        .collect();
    let mut out = String::with_capacity(folded.len());
    let mut gap = false;
    for c in folded.nfkc() {
        // An apostrophe joins ("Ocean's" is "Oceans"), other punctuation parts.
        if matches!(c, '\'' | '’' | '‘' | 'ʼ' | '`' | '´') {
            continue;
        }
        if c.is_alphanumeric() || is_combining_mark(c) {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            match plain(c) {
                Some(text) => out.push_str(text),
                None => out.push(c),
            }
        } else {
            gap = true;
        }
    }
    out
}

/// [`canonical_key`] without the spaces. A name made of signs only ("???")
/// is its own key, so it is never mistaken for another such name.
pub fn compact_key(name: &str) -> String {
    let key: String = canonical_key(name).chars().filter(|c| *c != ' ').collect();
    if key.is_empty() { name.trim().nfc().collect() } else { key }
}

/// The name as shown: composed accents, single spaces.
pub fn display_form(name: &str) -> String {
    let composed: String = name.nfc().collect();
    composed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Composed accents, nothing else changed.
pub fn nfc(text: &str) -> String {
    text.nfc().collect()
}

/// How alike two titles are, 0 to 1 (pairs of letters they share). For
/// "these may be the same"; never for joining anything on its own.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, b) = (compact_key(a), compact_key(b));
    if a == b {
        return 1.0;
    }
    let pairs = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.chars().collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (a, mut b) = (pairs(&a), pairs(&b));
    let total = a.len() + b.len();
    if total == 0 {
        return 0.0;
    }
    let mut shared = 0;
    for pair in &a {
        if let Some(at) = b.iter().position(|p| p == pair) {
            b.swap_remove(at);
            shared += 1;
        }
    }
    2.0 * f64::from(shared) / total as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_spaces_punctuation_and_accents_do_not_matter() {
        for (a, b) in [
            ("Na ratunek 112", "Na Ratunek 112"),
            ("Na ratunek 112", "na_ratunek.112"),
            ("Złomowisko PL", "złomowiskopl"),
            ("Złomowisko PL", "ZLOMOWISKO-PL"),
            ("Ciężarówką przez Route 66", "Ciezarowka przez Route 66"),
            ("Marvel's Agents of S.H.I.E.L.D.", "Marvels Agents of SHIELD"),
            ("Die Straße", "DIE STRASSE"),
            ("Übergang", "ubergang"),
            ("Señora Acero", "Senora.Acero"),
            ("Þættir", "thaettir"),
            ("Ёлки", "елки"),
            ("Ｆｕｌｌ Ｗｉｄｔｈ", "full width"),
            ("İstanbul", "istanbul"),
        ] {
            assert_eq!(compact_key(a), compact_key(b), "{a} / {b}");
        }
    }

    #[test]
    fn composed_and_decomposed_names_are_the_same() {
        let nfc = "Zażółć gęślą jaźń";
        let nfd: String = nfc.nfd().collect();
        assert_ne!(nfc, nfd);
        assert_eq!(canonical_key(nfc), canonical_key(&nfd));
        assert_eq!(canonical_key(nfc), "zazolc gesla jazn");
        assert_eq!(display_form(&nfd), nfc);
    }

    #[test]
    fn marks_that_make_another_letter_stay() {
        assert_ne!(compact_key("かき"), compact_key("がき"));
        let nfd: String = "がき".nfd().collect();
        assert_eq!(compact_key("がき"), compact_key(&nfd));
        assert_ne!(compact_key("हिन्दी"), compact_key("हन्द"));
        assert_eq!(compact_key("진격의 거인"), "진격의거인");
        assert_ne!(compact_key("鬼灭之刃"), compact_key("鬼灭"));
    }

    #[test]
    fn different_titles_stay_different() {
        for (a, b) in [("112", "113"), ("The Office US", "The Office UK"), ("Lost", "Lost Girl"), ("???", "!!!"), ("🦊", "🐻")] {
            assert_ne!(compact_key(a), compact_key(b), "{a} / {b}");
        }
    }

    #[test]
    fn similarity_is_high_for_typos_and_low_for_strangers() {
        assert_eq!(similarity("Na ratunek 112", "NA RATUNEK 112"), 1.0);
        assert!(similarity("Chłopaki z baraków", "Chłopaki z barakow 2") > 0.85);
        assert!(similarity("Dom z papieru", "Lost") < 0.3);
    }
}
