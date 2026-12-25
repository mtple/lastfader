//! What musicians usually mean by what they say, and what to try first. See `phrases.toml`.
use crate::error::{Error, Result};
use crate::words::{respell, same, words};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phrase {
    /// Ways people put it.
    pub says: Vec<String>,
    /// es, fr or pt. English when missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub means: String,
    /// The readings to look at before changing anything.
    pub check: String,
    /// The first move, with sound words and settings in backticks.
    pub first: String,
    /// The other likely meaning, how to tell, and what to do then.
    pub or_else: String,
    /// Whether mastering can fix it: yes, partly or no.
    pub fix: String,
    /// What would fix it in the mix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix: Option<String>,
    /// How well the meaning is supported: yes, likely or guess.
    pub sure: String,
    pub source: String,
}

/// A phrase that's close to what was asked.
#[derive(Debug, Clone, Serialize)]
pub struct Match {
    /// 1 when every telling word is shared.
    pub closeness: f64,
    /// The wording that matched.
    pub like: String,
    #[serde(flatten)]
    pub phrase: Phrase,
}

/// Below this, a shared word or two is more likely chance.
const CLOSE: f64 = 0.52;
/// Words that fill out a sentence in the four languages. They count for little.
const FILLER: &str = "a an and are as at be bit but do does doesnt dont feel feels for from get gets got hear i if \
    im in is isnt it its just kinda like little make me much my now of on or out really so some sound sounds still \
    that thats the then there theres this to turn very should quero quiero want wants was when with you your \
    con de el en es esta estan la las lo los me mi no para por que se suena suene sea son su tan un una y \
    au c ca cest dans des du elle est et fait il je le les ma mon ne pas pour qu sa sonne une veux \
    ao com da do e ela ele estao eu meu minha na nao o os som uma";
/// Words that say which way to go. "More bass" and "too much bass" are opposites.
const MORE: &str = "more need needs needing enough lack lacks lacking missing up cant sin sem sans without";
const LESS: &str = "too less down";
/// Being too much of these means not enough.
const SMALL: &str = "quiet soft small weak thin tiny buried lost";
/// Different words for one thing, some from the other languages.
const SAME_THING: [(&str, &str); 36] = [
    ("agudos", "highs"),
    ("aigus", "highs"),
    ("bajos", "bass"),
    ("basses", "bass"),
    ("bateria", "drums"),
    ("batterie", "drums"),
    ("coro", "chorus"),
    ("dair", "air"),
    ("demasiado", "too"),
    ("demasiados", "too"),
    ("estribillo", "chorus"),
    ("falta", "needs"),
    ("forte", "loud"),
    ("fuerte", "loud"),
    ("grave", "bass"),
    ("graves", "bass"),
    ("hat", "cymbals"),
    ("hats", "cymbals"),
    ("lows", "bass"),
    ("mais", "more"),
    ("manque", "needs"),
    ("mas", "more"),
    ("muito", "too"),
    ("mushy", "muddy"),
    ("muy", "too"),
    ("plus", "more"),
    ("refrain", "chorus"),
    ("refrao", "chorus"),
    ("singer", "vocal"),
    ("singing", "vocal"),
    ("treble", "highs"),
    ("trop", "too"),
    ("voice", "vocal"),
    ("voix", "vocal"),
    ("vox", "vocal"),
    ("voz", "vocal"),
];

fn tokens(text: &str) -> Vec<String> {
    let swap = |w: String| SAME_THING.iter().find(|s| s.0 == w).map_or(w, |s| s.1.into());
    words(text).into_iter().map(swap).collect()
}

fn listed(list: &str, w: &str) -> bool {
    list.split_whitespace().any(|l| l == w)
}

/// Neither filler nor a direction.
fn telling(w: &str) -> bool {
    ![FILLER, MORE, LESS].iter().any(|l| listed(l, w))
}

/// 1 when it asks for more, -1 when there's too much, 0 when it doesn't say.
fn way(tokens: &[String]) -> i32 {
    // "Brighter" asks for more too.
    let compares = |t: &str| t.len() > 5 && t.ends_with("er") && !["together", "whatever"].contains(&t);
    if tokens.iter().any(|t| SMALL.split_whitespace().any(|s| same(s, t))) {
        return 1;
    }
    let more = tokens.iter().any(|t| listed(MORE, t) || compares(t)) as i32;
    more - tokens.iter().any(|t| listed(LESS, t)) as i32
}

pub fn all() -> Vec<Phrase> {
    #[derive(Deserialize)]
    struct Data {
        phrase: Vec<Phrase>,
    }
    let d: Data = toml::from_str(include_str!("../phrases.toml")).expect("the built-in phrases are valid");
    d.phrase
}

/// The phrases closest to what someone said, best first, three at most.
pub fn means(said: &str) -> Result<Vec<Match>> {
    let all = all();
    let known: Vec<(usize, &String, Vec<String>)> =
        (all.iter().enumerate()).flat_map(|(i, p)| p.says.iter().map(move |s| (i, s, tokens(s)))).collect();
    let every = || known.iter().flat_map(|k| &k.2).map(String::as_str);
    let asked: Vec<String> = tokens(said).iter().map(|w| respell(w, every())).collect();
    // A word in few wordings says more about the meaning than one that's everywhere.
    let weigh = |w: &str| {
        if listed(FILLER, w) {
            return 0.1;
        }
        if listed(MORE, w) || listed(LESS, w) {
            return 0.5;
        }
        let uses = known.iter().filter(|k| k.2.iter().any(|x| same(x, w))).count().max(1);
        1.0 + (known.len() as f64 / uses as f64).ln() / 4.0
    };
    let total = |list: &[String]| list.iter().map(|w| weigh(w)).sum::<f64>();
    let asked_total = total(&asked);
    let mut found: Vec<Option<Match>> = vec![None; all.len()];
    for (i, says, theirs) in &known {
        let both: Vec<String> = theirs
            .iter()
            .filter(|t| asked.iter().any(|a| same(a, t) && telling(a) == telling(t)))
            .cloned()
            .collect();
        let shared = total(&both);
        // "Too much" by itself is about the last change. With more to go on, it isn't.
        if asked.iter().any(|w| telling(w)) != both.iter().any(|w| telling(w)) {
            continue;
        }
        // Theirs counts for more, because a long complaint can hold a short one.
        let mut closeness = 0.6 * shared / total(theirs) + 0.4 * (shared / asked_total).min(1.0);
        closeness *= match (way(&asked), way(theirs)) {
            (a, b) if a * b < 0 => 0.6,
            (a, b) if a != b => 0.95,
            _ => 1.0,
        };
        if closeness >= CLOSE && found[*i].as_ref().is_none_or(|m| closeness > m.closeness) {
            found[*i] = Some(Match { closeness, like: says.to_string(), phrase: all[*i].clone() });
        }
    }
    let mut found: Vec<Match> = found.into_iter().flatten().collect();
    found.sort_by(|a, b| b.closeness.total_cmp(&a.closeness));
    found.truncate(3);
    found.iter_mut().for_each(|m| m.closeness = (m.closeness * 100.0).round() / 100.0);
    if found.is_empty() {
        return Err(Error::no_result("nothing_close", format!("nothing here is close to '{said}'"))
            .hint("Go by the readings, make your best guess, and say what you took it to mean. If they named a record, try `lastfader like`."));
    }
    Ok(found)
}
