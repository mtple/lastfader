//! Loose matching for what people type. Case, accents, endings and small typos don't matter.

/// Lowercase words without accents. Apostrophes vanish, and other punctuation splits words.
pub fn words(text: &str) -> Vec<String> {
    let mut plain = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à'..='å' => plain.push('a'),
            'æ' => plain.push_str("ae"),
            'ç' => plain.push('c'),
            'è'..='ë' => plain.push('e'),
            'ì'..='ï' => plain.push('i'),
            'ñ' => plain.push('n'),
            'ò'..='ö' | 'ø' => plain.push('o'),
            'œ' => plain.push_str("oe"),
            'ù'..='ü' => plain.push('u'),
            '\'' | '\u{2019}' => {}
            '&' => plain.push_str(" and "),
            c if c.is_alphanumeric() => plain.push(c),
            _ => plain.push(' '),
        }
    }
    plain.split_whitespace().map(String::from).collect()
}

/// Drops common English endings, so "muddy", "muddier" and "mud" meet.
pub(crate) fn stem(word: &str) -> &str {
    let short = |w: &str| w.chars().count() < 3;
    // Not a kind of "tin", as in "tinny".
    if word == "tiny" {
        return word;
    }
    let mut w = word;
    if !w.ends_with("ss") {
        w = w.strip_suffix('s').filter(|r| !short(r)).unwrap_or(w);
    }
    for ending in ["iest", "ier", "ing", "est", "er", "ed", "ly", "y", "e"] {
        if let Some(rest) = w.strip_suffix(ending).filter(|r| !short(r)) {
            w = rest;
            break;
        }
    }
    let mut last = w.chars().rev();
    match (last.next(), last.next()) {
        (Some(a), Some(b)) if a == b && !short(w) => &w[..w.len() - a.len_utf8()],
        _ => w,
    }
}

/// The same word, or another form of it.
pub fn same(a: &str, b: &str) -> bool {
    a == b || stem(a) == stem(b)
}

/// Swaps a word that isn't in `known` for the nearest one that is. A real word is never
/// taken for a typo, because "clean" and "clear" are one letter apart.
pub fn respell<'a>(asked: &str, known: impl Iterator<Item = &'a str>) -> String {
    let allowed = match asked.chars().count() {
        0..=3 => 0,
        4..=6 => 1,
        _ => 2,
    };
    let mut nearest: Option<(usize, &str)> = None;
    for k in known {
        if same(asked, k) {
            return asked.into();
        }
        let off = if k.chars().next() == asked.chars().next() { typos(asked, k) } else { usize::MAX };
        if off <= allowed && nearest.is_none_or(|n| (off, k) < n) {
            nearest = Some((off, k));
        }
    }
    nearest.map_or(asked, |n| n.1).into()
}

/// How many letters have to change, appear or go to turn one word into the other.
pub fn typos(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let swap = corner + usize::from(x != *y);
            corner = row[j + 1];
            row[j + 1] = swap.min(row[j] + 1).min(corner + 1);
        }
    }
    row[b.len()]
}
