//! What musicians usually mean by what they say, and what to try first. See `phrases.toml`.
use crate::describe::Description;
use crate::error::{Error, Result};
use crate::heard::{heard, opposed, reads, Problem, Reads, MOST_WORDS};
use crate::sound::WORDS;
use crate::words::{respell, same, stem, words};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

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
/// The same when no sound word says which way it points. A wrong move is worse than no answer.
const CLOSE_ENOUGH_ALONE: f64 = 0.62;
/// The wording that stands for each problem, for when the direction is clear and no wording is close.
const LEADS: [(Problem, &str); 28] = [
    ("dull", "it's dull"),
    ("bright", "it's too bright"),
    ("muddy", "it's muddy"),
    ("thin", "it's thin"),
    ("cold", "it's cold"),
    ("boomy", "it's boomy"),
    ("one-note", "one bass note is too loud"),
    ("light", "more bass"),
    ("harsh", "it's harsh"),
    ("spiky", "the S sounds are too sharp"),
    ("buried", "it sounds distant"),
    ("boxy", "boxy"),
    ("nasal", "nasal"),
    ("hollow", "it's hollow"),
    ("soft", "more punch"),
    ("squashed", "it's squashed"),
    ("uneven", "glue it together"),
    ("stiff", "it's too tight"),
    ("wide", "it's too wide"),
    ("narrow", "it sounds narrow"),
    ("loud", "it's too loud"),
    ("quiet", "it's not loud enough"),
    ("wet", "too much reverb"),
    ("dry", "it's too dry"),
    ("vocal", "the vocal is too loud"),
    ("one part", "the synth is too loud"),
    ("distorted", "I hear distortion"),
    ("noise", "there's a hiss"),
];
/// Words that fill out a sentence in the four languages. They count for little.
const FILLER: &str = "a an and are as at be bit but do does doesnt dont feel feels for from get gets got hear i if \
    im in is isnt it its just kinda like little make me much my now of on or out really so some sound sounds still \
    that thats the thing things then there theres this to turn very should quero quiero want wants was when with you your \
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

/// Whether any of these words could be about the sound, and not only fill a sentence.
pub(crate) fn says_something(words: &[String]) -> bool {
    words.iter().any(|w| telling(w))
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
    book().phrases.clone()
}

/// One wording from the table, split up once and not again for every question.
struct Wording {
    phrase: usize,
    says: String,
    tokens: Vec<String>,
    weight: f64,
    /// What it complains about. Only worked out for wordings that share something with the question.
    problems: OnceLock<Vec<Problem>>,
}
impl Wording {
    fn problems(&self) -> &[Problem] {
        self.problems.get_or_init(|| heard(&self.says).problems)
    }
}
#[derive(Default)]
struct Book {
    phrases: Vec<Phrase>,
    wordings: Vec<Wording>,
    /// How many wordings have each word, by its stem.
    uses: HashMap<String, usize>,
    /// Every word in them, once.
    words: Vec<String>,
}
impl Book {
    /// A word in few wordings says more about the meaning than one that's everywhere.
    fn weigh(&self, w: &str) -> f64 {
        if listed(FILLER, w) {
            return 0.1;
        }
        if listed(MORE, w) || listed(LESS, w) {
            return 0.5;
        }
        let uses = self.uses.get(stem(w)).copied().unwrap_or(1);
        1.0 + (self.wordings.len() as f64 / uses as f64).ln() / 4.0
    }
}

fn book() -> &'static Book {
    #[derive(Deserialize)]
    struct Data {
        phrase: Vec<Phrase>,
    }
    static BOOK: OnceLock<Book> = OnceLock::new();
    BOOK.get_or_init(|| {
        let d: Data =
            toml::from_str(include_str!("../phrases.toml")).expect("the built-in phrases are valid");
        let wording = |(phrase, says): (usize, &String)| Wording {
            phrase,
            says: says.clone(),
            tokens: tokens(says),
            weight: 0.0,
            problems: OnceLock::new(),
        };
        let says = d.phrase.iter().enumerate().flat_map(|(i, p)| p.says.iter().map(move |s| (i, s)));
        let mut b = Book { wordings: says.map(wording).collect(), ..Book::default() };
        for w in &b.wordings {
            let stems: HashSet<&str> = w.tokens.iter().map(|t| stem(t)).collect();
            stems.into_iter().for_each(|t| *b.uses.entry(t.into()).or_default() += 1);
        }
        let mut words: Vec<String> = b.wordings.iter().flat_map(|w| w.tokens.clone()).collect();
        words.sort();
        words.dedup();
        let weights: Vec<f64> =
            b.wordings.iter().map(|w| w.tokens.iter().map(|t| b.weigh(t)).sum()).collect();
        b.wordings.iter_mut().zip(weights).for_each(|(w, weight)| w.weight = weight);
        Book { phrases: d.phrase, words, ..b }
    })
}

/// The phrases closest to what someone said, best first, three at most.
pub fn means(said: &str) -> Result<Vec<Match>> {
    let typed = words(said);
    if typed.len() > MOST_WORDS {
        return Err(Error::invalid(
            "too_long",
            format!("that's {} words, and {MOST_WORDS} is the most", typed.len()),
        )
        .hint("Go by your own reading, or look up the sentence or two that say what they hear."));
    }
    let book = book();
    let hears = heard(said);
    if hears.content {
        return Err(Error::no_result(
            "no_complaint",
            format!("'{said}' sounds like they're happy with that"),
        )
        .hint("Leave that part alone. If they want something else changed, go by that."));
    }
    let every = || book.words.iter().map(String::as_str);
    let known = |w: &str| book.uses.contains_key(stem(w));
    let meant = tokens(said);
    let asked: Vec<String> =
        meant.iter().map(|w| if known(w) { w.clone() } else { respell(w, every()) }).collect();
    let asked_total: f64 = asked.iter().map(|w| book.weigh(w)).sum();
    let theirs_too: HashSet<(&str, bool)> = asked.iter().map(|a| (stem(a), telling(a))).collect();
    let as_typed: HashSet<&str> = typed.iter().chain(&meant).map(|w| stem(w)).collect();
    let tells = asked.iter().any(|w| telling(w));
    let asks = way(&asked);
    let mut found: Vec<Option<(Match, &Wording)>> = vec![None; book.phrases.len()];
    for wording in &book.wordings {
        let theirs = &wording.tokens;
        let both: Vec<&String> =
            theirs.iter().filter(|t| theirs_too.contains(&(stem(t), telling(t)))).collect();
        // "Too much" by itself is about the last change. With more to go on, it isn't.
        if both.is_empty() || tells != both.iter().any(|w| telling(w)) {
            continue;
        }
        // A corrected typo is a guess, and "blur" isn't "blue", so on its own it isn't enough.
        let sure = |t: &str| as_typed.contains(stem(t));
        let shared = both.iter().map(|t| book.weigh(t) * if sure(t) { 1.0 } else { 0.7 }).sum::<f64>();
        // Theirs counts for more, because a long complaint can hold a short one.
        let mut closeness = 0.6 * shared / wording.weight + 0.4 * (shared / asked_total).min(1.0);
        let points = wording.problems();
        let agrees = points.iter().any(|p| hears.problems.contains(p));
        // Never offer a move that points the other way, however many words it shares.
        if !agrees && points.iter().any(|p| hears.problems.iter().any(|h| opposed(p, h))) {
            continue;
        }
        closeness *= match (asks, way(theirs)) {
            _ if agrees => 1.0,
            (a, b) if a * b < 0 => 0.6,
            (a, b) if a != b => 0.95,
            _ => 1.0,
        };
        // What they hear first counts for more than which other words are shared.
        closeness = match hears.problems.first() {
            // "Dark and painful" says more than "dark".
            Some(first) if points.contains(first) => {
                let extra = points.iter().filter(|p| !hears.problems.contains(p)).count() as f64;
                0.7 * closeness + 0.3 - 0.2 * extra
            }
            Some(_) => 0.8 * closeness,
            None => closeness,
        };
        let enough = match hears.problems.is_empty() {
            true if hears.unclear => 0.75,
            true => CLOSE_ENOUGH_ALONE,
            false => CLOSE,
        };
        let i = wording.phrase;
        if closeness >= enough && found[i].as_ref().is_none_or(|m| closeness > m.0.closeness) {
            let phrase = book.phrases[i].clone();
            found[i] = Some((Match { closeness, like: wording.says.clone(), phrase }, wording));
        }
    }
    let mut found: Vec<(Match, &Wording)> = found.into_iter().flatten().collect();
    if let Some(lead) = hears.problems.first().and_then(|p| LEADS.iter().find(|l| l.0 == *p)) {
        // The same problem and nothing more.
        let agrees = |m: &(Match, &Wording)| {
            let p = m.1.problems();
            p.contains(&lead.0) && p.iter().all(|x| hears.problems.contains(x))
        };
        if !found.iter().any(agrees) {
            let own = book.wordings.iter().find(|w| w.says == lead.1).expect("every lead is a wording");
            let phrase = book.phrases[own.phrase].clone();
            found.push((Match { closeness: CLOSE, like: lead.1.into(), phrase }, own));
            // The direction is surer than a few shared words.
            found
                .iter_mut()
                .filter(|m| m.0.like != lead.1)
                .for_each(|m| m.0.closeness = m.0.closeness.min(CLOSE - 0.01));
        }
    }
    // Pointing the right way matters more than sharing more words.
    let points = |m: &(Match, &Wording)| {
        let p = m.1.problems();
        hears.problems.first().is_some_and(|f| p.contains(f)) && p.iter().all(|x| hears.problems.contains(x))
    };
    found.sort_by(|a, b| {
        (points(b), b.0.closeness).partial_cmp(&(points(a), a.0.closeness)).expect("closeness is a number")
    });
    let mut found: Vec<Match> = found.into_iter().take(3).map(|m| m.0).collect();
    found.iter_mut().for_each(|m| m.closeness = (m.closeness * 100.0).round() / 100.0);
    if found.is_empty() {
        return Err(Error::no_result("nothing_close", format!("nothing here is close to '{said}'"))
            .hint("Go by your own reading of what they said, and say what you took it to mean. If they named a record, try `lastfader like`."));
    }
    Ok(found)
}

/// What people often mean instead. Too little punch can be a squashed master, and so on.
const INSTEAD: [(Problem, Problem); 16] = [
    ("dull", "muddy"),
    ("bright", "harsh"),
    ("harsh", "spiky"),
    ("spiky", "harsh"),
    ("muddy", "boomy"),
    ("boomy", "muddy"),
    ("one-note", "boomy"),
    ("thin", "light"),
    ("light", "thin"),
    ("cold", "thin"),
    ("boxy", "muddy"),
    ("nasal", "muddy"),
    ("buried", "dull"),
    ("soft", "squashed"),
    ("squashed", "soft"),
    ("quiet", "thin"),
];

/// A complaint, or what they might mean by it instead, held up against the song.
#[derive(Debug, Clone, Serialize)]
pub struct Meaning {
    #[serde(flatten)]
    pub reads: Reads,
    /// The sound word that eases it. Missing when it has to be fixed in the mix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// They didn't say this one. It's what people often mean instead of the first.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub instead: bool,
}

/// Every complaint in the order they said them, and one move to make. When there's only one, what they might mean
/// instead comes second.
#[derive(Debug, Clone, Serialize)]
pub struct Settled {
    pub recommend: Option<String>,
    pub because: String,
    pub meanings: Vec<Meaning>,
}

/// Whether the answer rests on more than shared words: a sound word that says which way it points,
/// or nearly the same wording. Without either, a match is about as often off the mark as on it.
pub fn sure(said: &str, found: &[Match]) -> bool {
    !heard(said).problems.is_empty() || found.first().is_some_and(|m| m.closeness >= 0.8)
}

/// The first sound word in an entry's first move, so new sound words work as soon as the table uses them.
pub(crate) fn first_sound(phrase: &Phrase) -> Option<String> {
    let word = |t: &str| t.split('=').next().unwrap_or(t).to_string();
    let known = |t: &&str| WORDS.iter().any(|w| w.0 == word(t));
    phrase.first.split('`').skip(1).step_by(2).find(known).map(word)
}

/// Holds what they said up against the song. The words pick the move. The readings can back it up
/// or speak against it, but they can't pick: on songs we spoiled ourselves, choosing by the readings
/// was no better than going by the words alone. None when no sound word says which way it points.
pub fn settle(said: &str, found: &[Match], song: &Description) -> Option<Settled> {
    let hears = heard(said).problems;
    let first = *hears.first()?;
    // With a second complaint, that one is what the first isn't.
    let second = INSTEAD.iter().find(|i| i.0 == first && hears.len() == 1).map(|i| i.1);
    let all = all();
    let lead = |p: Problem| {
        let says = LEADS.iter().find(|l| l.0 == p)?.1;
        all.iter().find(|x| x.says.iter().any(|s| s == says)).and_then(first_sound)
    };
    let mut meanings = vec![Meaning {
        reads: reads(first, song),
        sound: found.first().and_then(|m| first_sound(&m.phrase)),
        instead: false,
    }];
    let other = |p: Problem, instead| Meaning { reads: reads(p, song), sound: lead(p), instead };
    meanings.extend(hears[1..].iter().map(|p| other(*p, false)));
    meanings.extend(second.map(|p| other(p, true)));
    let (top, recommend) = (&meanings[0], meanings[0].sound.clone());
    let because = match (&recommend, top.reads.verdict, meanings.get(1)) {
        (None, ..) => format!("They most likely mean {first}, which is for the mix."),
        (Some(_), "backs it up", _) => format!("They most likely mean {first}, and the song backs it up. {}", top.reads.text),
        (Some(a), "points the other way", Some(Meaning { sound: Some(b), reads, instead: true })) if a != b => format!(
            "They most likely mean {first}, but the song points the other way. {} Go by their ears and make `{a}`. If that isn't it, try `{b}` (for {}).",
            top.reads.text, reads.problem
        ),
        (Some(_), "points the other way", _) => format!(
            "They most likely mean {first}, but the song points the other way. {} Go by their ears, and ask where they hear it.",
            top.reads.text
        ),
        _ => format!("They most likely mean {first}. The readings can't tell, so go by their words. {}", top.reads.text),
    };
    Some(Settled { recommend, because, meanings })
}
