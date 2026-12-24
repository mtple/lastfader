//! How famous records sound and how they were made, from published sources.
//!
//! One TOML file per record in `records/`. See `records/README.md` for the format.
use crate::error::{Error, Result};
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

/// Records whose title, artist or album has every word of `name`. No name means all of them.
pub fn find(name: &str) -> Result<Vec<Record>> {
    let plain = |s: &str| -> String {
        let keep = |c: char| if c.is_alphanumeric() || c.is_whitespace() { Some(c) } else { None };
        s.to_lowercase().replace('-', " ").chars().filter_map(keep).collect()
    };
    let wanted = plain(name);
    let mut found = all()?;
    found.retain(|r| {
        let about = plain(&format!("{} {} {}", r.title, r.artist, r.album.as_deref().unwrap_or("")));
        wanted.split_whitespace().all(|w| about.split_whitespace().any(|a| a.starts_with(w)))
    });
    if found.is_empty() {
        return Err(Error::no_result("record_not_found", format!("no record here matches '{name}'"))
            .hint("Look up how it was made, or ask what they like about it. `lastfader like` lists the records here."));
    }
    Ok(found)
}
