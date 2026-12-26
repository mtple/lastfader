//! How famous records sound and how they were made, from published sources.
//!
//! One TOML file per record in `records/`. See `records/README.md` for the format.
use crate::error::{Error, Result};
use crate::words::{respell, same, words};
use include_dir::{include_dir, Dir};
use serde::{Deserialize, Serialize};
use std::fmt;

static FILES: Dir = include_dir!("$CARGO_MANIFEST_DIR/records");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub artist: String,
    pub title: String,
    pub year: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// How well-known versions differ, such as a remix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub versions: Option<String>,
    pub sound: String,
    pub people: Vec<String>,
    pub facts: Vec<Fact>,
    pub reading: Reading,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    /// playing, recording, mixing or mastering.
    pub stage: String,
    pub about: String,
    pub text: String,
    pub source: String,
    /// yes, likely or disputed.
    pub sure: String,
}

/// Our interpretation of the facts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reading {
    /// Sound words that would move a stereo mix that way, if it isn't there already.
    pub mastering: Vec<String>,
    /// What has to happen in the playing, recording or mix instead.
    pub mix: Vec<String>,
    pub why: String,
}

impl Record {
    /// One line naming it.
    pub fn line(&self) -> String {
        format!("{}, \"{}\" ({})", self.artist, self.title, self.year)
    }
}

impl fmt::Display for Record {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        writeln!(f, "{}\n{}", self.line(), self.sound)?;
        if let Some(v) = &self.versions {
            writeln!(f, "{v}")?;
        }
        writeln!(f, "\nIn mastering, toward: {}", self.reading.mastering.join(", "))?;
        writeln!(f, "In the mix or recording:")?;
        for m in &self.reading.mix {
            writeln!(f, "  {m}")?;
        }
        writeln!(f, "\nHow it was made:")?;
        for x in &self.facts {
            let doubt = if x.sure == "yes" { String::new() } else { format!(" ({})", x.sure) };
            writeln!(f, "  {}: {}{doubt}", x.stage, x.text)?;
        }
        write!(f, "\nSources: add --json")
    }
}

pub fn all() -> Result<Vec<Record>> {
    let mut out = Vec::new();
    for file in FILES.files().filter(|f| f.path().extension().is_some_and(|e| e == "toml")) {
        let name = file.path().display();
        let bad = |e: String| Error::runtime("bad_record", format!("{name}: {e}"));
        let text = file.contents_utf8().ok_or_else(|| bad("not UTF-8".into()))?;
        out.push(toml::from_str(text).map_err(|e| bad(e.to_string()))?);
    }
    out.sort_by_key(|r: &Record| (r.year, r.artist.clone()));
    Ok(out)
}

/// Words that say nothing about which record or sound is meant.
const FILLER: [&str; 14] =
    ["a", "an", "and", "but", "by", "from", "it", "like", "more", "n", "of", "the", "very", "with"];

/// The words worth matching, or all of them when there's nothing else, as in "The The".
fn telling(text: &str) -> Vec<String> {
    let all = words(text);
    let some: Vec<_> = all.iter().filter(|w| !FILLER.contains(&w.as_str())).cloned().collect();
    if some.is_empty() {
        all
    } else {
        some
    }
}

/// Records that match every word of `name`, by title, artist, album or year ("1977", "70s").
/// No name means all of them.
pub fn find(name: &str) -> Result<Vec<Record>> {
    let mut found = all()?;
    let about = |r: &Record| {
        let decade = r.year / 10 * 10;
        let years = format!("{} {decade}s {}s", r.year, decade % 100);
        words(&format!("{} {} {} {years}", r.title, r.artist, r.album.as_deref().unwrap_or("")))
    };
    let known: Vec<String> = found.iter().flat_map(&about).collect();
    let part = |a: &str, w: &str| a.starts_with(w) || same(a, w);
    let wanted: Vec<String> = telling(name)
        .iter()
        .map(|w| match known.iter().any(|k| part(k, w)) {
            true => w.clone(),
            false => respell(w, known.iter().map(String::as_str)),
        })
        .collect();
    found.retain(|r| {
        let about = about(r);
        wanted.iter().all(|w| about.iter().any(|a| part(a, w)))
    });
    // "Zombie" is a song first, and a band called the Zombies second.
    if found.iter().any(|r| telling(&r.title) == wanted) {
        found.retain(|r| telling(&r.title) == wanted);
    }
    if found.is_empty() {
        return Err(Error::no_result("record_not_found", format!("no record here matches '{name}'"))
            .hint("Try `lastfader facts` with the same words, or ask what they like about it. `lastfader like` lists the records here."));
    }
    Ok(found)
}

/// Words that describe much the same sound.
const NEAR: [&[&str]; 13] = [
    &["big", "huge", "massive", "large"],
    &["bright", "crisp", "glossy", "glistening", "shimmering"],
    &["close", "intimate", "near", "upfront"],
    &["cold", "cool", "tense"],
    &["dark", "dull", "murky", "smoky"],
    &["dense", "crowded", "wall"],
    &["dreamy", "hazy", "haze", "misty", "blurred", "floating"],
    &["dusty", "lofi", "crackle", "cassette"],
    &["empty", "sparse", "bare"],
    &["gritty", "crunchy", "dirty", "distorted", "overdriven", "raw", "rough", "fuzzy"],
    &["roomy", "spacious", "airy", "open", "wide"],
    &["soft", "gentle", "smooth", "calm", "quiet"],
    &["thick", "fat", "full", "heavy", "deep", "round"],
];

/// How well a description fits one word: 3 for the word, 2 for a near one, 0 for neither.
/// "Never harsh" is not harsh.
fn describes(text: &[String], asked: &str) -> usize {
    let near = NEAR.iter().find(|g| g.iter().any(|w| same(w, asked))).copied().unwrap_or(&[]);
    let denied = |i: usize| {
        let before = &text[i.saturating_sub(3)..i];
        before
            .iter()
            .any(|w| ["no", "not", "never", "nothing", "without", "than", "isnt"].contains(&w.as_str()))
    };
    let here = (0..text.len()).filter(|i| !denied(*i)).map(|i| &text[i]);
    here.map(|w| if same(w, asked) { 3 } else { 2 * near.iter().any(|n| same(n, w)) as usize })
        .max()
        .unwrap_or(0)
}

/// The records whose sound is described that way, closest first. `wanted` is words such as
/// "dry, warm". The description counts for more than what the mix or master did.
pub fn sounding(records: Vec<Record>, wanted: &str) -> Result<Vec<Record>> {
    let known: Vec<String> = (records.iter().flat_map(|r| words(&r.sound)))
        .chain(NEAR.concat().iter().map(|w| w.to_string()))
        .chain(crate::sound::WORDS.iter().map(|w| w.0.to_string()))
        .collect();
    let asked: Vec<String> =
        telling(wanted).iter().map(|w| respell(w, known.iter().map(String::as_str))).collect();
    let mut scored: Vec<(usize, usize, Record)> = records
        .into_iter()
        .map(|r| {
            let (sound, mix) = (words(&r.sound), words(&r.reading.mix.join(" ")));
            let fits: Vec<usize> = asked
                .iter()
                .map(|w| {
                    let toward = r.reading.mastering.iter().any(|m| same(m, w)) as usize;
                    2 * describes(&sound, w) + 2 * toward + describes(&mix, w)
                })
                .collect();
            (fits.iter().filter(|f| **f > 0).count(), fits.iter().sum(), r)
        })
        .collect();
    let most = scored.iter().map(|s| s.0).max().unwrap_or(0);
    if most == 0 {
        return Err(Error::no_result(
            "record_not_found",
            format!("no record here is described as '{wanted}'"),
        )
        .hint("Try plainer words, such as dry, warm, dark, huge, dense, sparse, gritty or hazy."));
    }
    scored.retain(|s| s.0 == most);
    scored.sort_by_key(|s| std::cmp::Reverse(s.1));
    scored.truncate(8);
    Ok(scored.into_iter().map(|s| s.2).collect())
}
