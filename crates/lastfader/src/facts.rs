//! What's known about how records are made, mastered, measured and heard, with sources.
use crate::error::{Error, Result};
use crate::words::{respell, same, words};
use include_dir::{include_dir, Dir};
use serde::{Deserialize, Serialize};

static FILES: Dir = include_dir!("$CARGO_MANIFEST_DIR/facts");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub says: String,
    /// Our advice, not the source's.
    #[serde(rename = "use", default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
    pub about: Vec<String>,
    pub who: String,
    pub source: String,
    /// "yes", "likely" or "disputed".
    pub sure: String,
}

pub fn all() -> Vec<Fact> {
    #[derive(Deserialize)]
    struct Data {
        fact: Vec<Fact>,
    }
    FILES
        .files()
        .filter(|f| f.path().extension().is_some_and(|e| e == "toml"))
        .flat_map(|f| {
            let text = f.contents_utf8().expect("facts are UTF-8");
            toml::from_str::<Data>(text).expect("the built-in facts are valid").fact
        })
        .collect()
}

/// Words that say nothing about the subject.
const FILLER: [&str; 38] = [
    "a",
    "about",
    "an",
    "and",
    "are",
    "at",
    "be",
    "best",
    "can",
    "do",
    "does",
    "engineer",
    "engineers",
    "for",
    "how",
    "i",
    "in",
    "is",
    "it",
    "much",
    "my",
    "of",
    "on",
    "or",
    "should",
    "sound",
    "sounds",
    "that",
    "the",
    "they",
    "to",
    "use",
    "was",
    "what",
    "when",
    "which",
    "why",
    "with",
];

/// The facts that best match a subject or question, best first.
pub fn about(asked: &str, most: usize) -> Result<Vec<Fact>> {
    let all = all();
    // What a fact is about counts most, then who says it and what it says.
    let texts: Vec<[(f64, Vec<String>); 4]> = all
        .iter()
        .map(|f| {
            [
                (2.0, words(&f.about.join(" "))),
                (1.5, words(&f.who)),
                (1.0, words(&f.says)),
                (0.5, words(f.advice.as_deref().unwrap_or(""))),
            ]
        })
        .collect();
    let known = || texts.iter().flatten().flat_map(|t| &t.1).map(String::as_str);
    let mut wanted: Vec<String> = Vec::new();
    // What people say, and what the sources call it.
    let asked_plainly =
        asked.to_lowercase().replace("s sounds", "sibilance").replace("s-sounds", "sibilance");
    for w in words(&asked_plainly).iter().filter(|w| !FILLER.contains(&w.as_str())) {
        let w = respell(w, known());
        if !wanted.iter().any(|x| same(x, &w)) {
            wanted.push(w);
        }
    }
    let mut scores = vec![(0.0, 0); all.len()];
    for w in &wanted {
        let hits: Vec<f64> = texts
            .iter()
            .map(|t| t.iter().filter(|t| t.1.iter().any(|x| same(x, w))).map(|t| t.0).fold(0.0, f64::max))
            .collect();
        let uses = hits.iter().filter(|h| **h > 0.0).count();
        if uses == 0 {
            continue;
        }
        // A rare word says more about the subject than a common one.
        let rarity = (all.len() as f64 / uses as f64).ln() + 0.2;
        for (score, hit) in scores.iter_mut().zip(hits).filter(|(_, h)| *h > 0.0) {
            score.0 += hit.sqrt() * rarity;
            score.1 += 1;
        }
    }
    let mut order: Vec<usize> = (0..all.len()).filter(|i| scores[*i].1 > 0).collect();
    // Matching more of the words comes before matching one of them well.
    let rank = |i: usize| scores[i].0 * scores[i].1 as f64 / wanted.len().max(1) as f64;
    order.sort_by(|a, b| rank(*b).total_cmp(&rank(*a)).then(a.cmp(b)));
    let best = order.first().map_or(0.0, |i| rank(*i));
    order.retain(|i| rank(*i) >= best * 0.35 && scores[*i].1 * 2 >= wanted.len());
    if order.is_empty() {
        return Err(Error::no_result("nothing_known", format!("there's nothing here about '{asked}'"))
            .hint("Try fewer or simpler words, or look it up elsewhere."));
    }
    Ok(order.into_iter().take(most).map(|i| all[i].clone()).collect())
}
