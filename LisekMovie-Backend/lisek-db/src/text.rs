//! Faza 28: text as search and sorting compare it — lower case, Polish
//! (and other common Latin) diacritics folded ("Łódź" == "lodz"). The SQL
//! twin is `lisek_fold` (migration 0036).

/// `text` lower-cased with diacritics removed.
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ą' | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'ć' | 'ç' | 'č' => 'c',
            'ę' | 'é' | 'è' | 'ê' | 'ë' | 'ě' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ł' => 'l',
            'ń' | 'ñ' | 'ň' => 'n',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
            'ś' | 'š' => 's',
            'ź' | 'ż' | 'ž' => 'z',
            'ú' | 'ù' | 'û' | 'ü' | 'ů' => 'u',
            'ý' | 'ÿ' => 'y',
            'ř' => 'r',
            'ť' => 't',
            'ď' => 'd',
            other => other,
        })
        .collect()
}

/// Natural order: "Rozdział 2" before "Rozdział 10" (digit runs compare
/// as numbers), otherwise by [`fold`].
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (a, b) = (fold(a), fold(b));
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut n = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        n.push(c);
                        it.next();
                    }
                    n
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let (m2, n2) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let order = m2.len().cmp(&n2.len()).then_with(|| m2.cmp(n2)).then_with(|| m.len().cmp(&n.len()));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(&d);
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_ignores_case_and_polish_letters() {
        assert_eq!(fold("Łódź ŻÓŁĆ Gęślą"), "lodz zolc gesla");
        assert_eq!(fold("Mötley Crüe"), "motley crue");
    }

    #[test]
    fn natural_order_compares_numbers() {
        let mut list = vec!["Rozdział 10", "rozdział 2", "Rozdział 1", "Epilog", "Rozdział 02b"];
        list.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(list, ["Epilog", "Rozdział 1", "rozdział 2", "Rozdział 02b", "Rozdział 10"]);
    }
}
