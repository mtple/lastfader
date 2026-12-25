//! What's normal for a style or a year: loudness and density of released records, and
//! what to look after. See `styles.toml` for where the numbers and advice come from.
use crate::describe::{Finding, Reading};
use crate::error::{Error, Result};
use crate::words::{respell, typos, words};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const ABOUT: &str = "This describes released records. It's estimated from the tags in people's own music files, up to 2017, and it isn't a target.";
const ANY: &str = "all styles";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    pub name: String,
    /// Other names for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// Borrows from this style whatever it doesn't have itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<String>,
    /// LUFS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness: Option<Range>,
    /// How far peaks rise above the loudness, in dB. Lower is denser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<Range>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avoid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocals: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
}

/// Where released records fall. One in ten is below `p10`, and half are between `p25` and `p75`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub p10: f64,
    pub p25: f64,
    pub p50: f64,
    pub p75: f64,
    pub p90: f64,
    pub tracks: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artists: Option<u32>,
    /// The style it was borrowed from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

#[derive(Deserialize)]
struct Era {
    from: u16,
    to: u16,
    loudness: Range,
    density: Range,
}

#[derive(Deserialize)]
struct Data {
    style: Vec<Style>,
    era: Vec<Era>,
}

fn data() -> Data {
    toml::from_str(include_str!("../styles.toml")).expect("the built-in styles are valid")
}

fn era(e: Era) -> Style {
    let name = format!("{} to {}", e.from, e.to);
    Style { name, loudness: Some(e.loudness), density: Some(e.density), ..Style::default() }
}

/// Every style, then every stretch of years.
pub fn all() -> Vec<Style> {
    let d = data();
    d.style.into_iter().chain(d.era.into_iter().map(era)).collect()
}

/// Finds a style by name, by another name for it, or by a year such as 1994 or "90s".
/// Whatever it has no numbers or advice for is filled in from the style nearest to it.
pub fn find(asked: &str) -> Result<Style> {
    let d = data();
    if let Some(year) = year(asked) {
        let measured = d.era.into_iter().find(|e| (e.from..=e.to).contains(&year));
        return measured.map(era).ok_or_else(|| {
            Error::no_result("style_not_found", format!("there are no measurements for {year}"))
                .hint("The years run from 1983 to 2017. For older records, try `lastfader like` with a year.")
        });
    }
    let best = nearest(&d.style, asked).ok_or_else(|| {
        Error::no_result("style_not_found", format!("'{asked}' isn't a style here"))
            .hint("`lastfader styles` lists them. Pick the nearest, or leave the style out.")
    })?;
    Ok(filled(&d.style, best))
}

/// Reads "1994", "1990s", "90s" and "1983 to 1990", but not "70s rock".
fn year(asked: &str) -> Option<u16> {
    let (first, rest) = asked.trim().split_once(' ').unwrap_or((asked.trim(), ""));
    if !rest.is_empty() && !rest.starts_with("to ") {
        return None;
    }
    let decade = first.ends_with('s');
    let n: u16 = first.trim_end_matches('s').trim_end_matches('\'').parse().ok()?;
    let n = match n {
        0..=29 => 2000 + n,
        30..=99 => 1900 + n,
        _ => n,
    };
    Some(if decade { n + 5 } else { n })
}

fn nearest<'a>(styles: &'a [Style], asked: &str) -> Option<&'a Style> {
    let names: Vec<(Vec<String>, &Style)> =
        (styles.iter()).flat_map(|s| s.also.iter().chain([&s.name]).map(move |n| (words(n), s))).collect();
    let known = || names.iter().flat_map(|n| &n.0).map(String::as_str);
    let wanted: Vec<String> = words(asked).iter().map(|w| respell(w, known())).collect();
    if wanted.is_empty() {
        return None;
    }
    let joined = wanted.concat();
    // The same name first, run together or not. Then a slip of the finger.
    if let Some(n) = names.iter().find(|n| n.0.concat() == joined) {
        return Some(n.1);
    }
    let slip = names.iter().map(|n| (typos(&n.0.concat(), &joined), n.1)).min_by_key(|n| n.0);
    if let Some(n) = slip.filter(|n| n.0 * 6 <= joined.chars().count()) {
        return Some(n.1);
    }
    // Then the name that shares the most, as in "melodic deep house" or "90s alternative".
    let shared = |n: &(Vec<String>, &Style)| n.0.iter().filter(|w| wanted.contains(w)).count();
    names
        .iter()
        .filter(|n| shared(n) == n.0.len())
        .max_by_key(|n| (shared(n), n.0.concat().len()))
        .map(|n| n.1)
}

fn filled(styles: &[Style], own: &Style) -> Style {
    let mut s = own.clone();
    let mut next = own.like.as_deref().unwrap_or(ANY);
    while let Some(from) = styles.iter().find(|x| x.name == next) {
        let borrow = |r: &Option<Range>| r.clone().map(|r| Range { from: Some(from.name.clone()), ..r });
        s.loudness = s.loudness.or_else(|| borrow(&from.loudness));
        s.density = s.density.or_else(|| borrow(&from.density));
        if s.protect.is_none() && from.protect.is_some() {
            (s.protect, s.avoid) = (from.protect.clone(), from.avoid.clone());
            (s.vocals, s.width) = (s.vocals.or(from.vocals.clone()), s.width.or(from.width.clone()));
            s.sources = from.sources.clone();
            let borrowed = format!("The advice is for {}, the nearest style with sources.", from.name);
            s.note = Some(s.note.map_or(borrowed.clone(), |n| format!("{n} {borrowed}")));
        }
        next = match from.like.as_deref() {
            Some(l) => l,
            None if from.name == ANY => break,
            None => ANY,
        };
    }
    s
}

impl Range {
    /// "quieter than nine in ten", "in the middle half of" and so on.
    fn place(&self, v: f64, less: &str, more: &str) -> String {
        match v {
            v if v < self.p10 => format!("{less} than nine in ten"),
            v if v < self.p25 => format!("{less} than three in four"),
            v if v <= self.p75 => "in the middle half of".into(),
            v if v <= self.p90 => format!("{more} than three in four"),
            _ => format!("{more} than nine in ten"),
        }
    }
    /// How far `v` is outside the middle half. 0 inside it.
    fn outside(&self, v: f64) -> f64 {
        (v - self.p75).max(0.0) + (v - self.p25).min(0.0)
    }
    fn records(&self, style: &str) -> String {
        match self.from.as_deref().unwrap_or(style) {
            ANY => "records of any style".into(),
            s if s.starts_with(char::is_numeric) => format!("records from {s}"),
            s => format!("{s} records"),
        }
    }
}

impl Style {
    /// Every style together.
    pub fn any() -> Style {
        data().style.into_iter().find(|s| s.name == ANY).unwrap_or_default()
    }

    /// Where a song sits among released records in this style.
    pub fn compare(&self, song: &Reading) -> Vec<Finding> {
        let mut out = Vec::new();
        if let (Some(r), Some(v)) = (&self.loudness, song.loudness_lufs) {
            let text = format!(
                "Loudness is {v:.1} LUFS, {} {}. Half of them sit between {:.1} and {:.1}.",
                r.place(v, "quieter", "louder"),
                r.records(&self.name),
                r.p25,
                r.p75
            );
            out.push(Finding::new("loudness", r.outside(v), text));
        }
        if let (Some(r), Some(v)) = (&self.density, song.peaks_over_loudness_db) {
            let text = format!(
                "Peaks rise {v:.1} dB above the loudness, which is {} {}. Half of them sit between {:.1} and {:.1}.",
                r.place(v, "denser", "less dense"),
                r.records(&self.name),
                r.p25,
                r.p75
            );
            out.push(Finding::new("density", -r.outside(v), text));
        }
        out
    }

    /// Set when peaks sit closer to the loudness than on nine in ten records.
    pub fn too_dense(&self, peaks_over_loudness_db: f64) -> Option<String> {
        let r = self.density.as_ref().filter(|r| peaks_over_loudness_db < r.p10)?;
        Some(format!(
            "Its peaks sit only {peaks_over_loudness_db:.1} dB above its loudness, denser than nine in ten {}.",
            r.records(&self.name)
        ))
    }
}

impl fmt::Display for Style {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut name = self.name.clone();
        name[..1].make_ascii_uppercase();
        writeln!(f, "{name}\n")?;
        for (what, r, unit) in
            [("Loudness", &self.loudness, "LUFS"), ("Density", &self.density, "dB of peaks over loudness")]
        {
            let Some(r) = r else { continue };
            let borrowed = r.from.as_ref().map_or(String::new(), |s| format!(", borrowed from {s}"));
            writeln!(
                f,
                "{what:<9} half sit between {:.1} and {:.1} {unit}, the middle one at {:.1}\n          one in ten is under {:.1}, one in ten over {:.1} ({} tracks{borrowed})",
                r.p25, r.p75, r.p50, r.p10, r.p90, r.tracks
            )?;
        }
        let advice = [
            ("Protect", &self.protect),
            ("Avoid", &self.avoid),
            ("Vocals", &self.vocals),
            ("Width", &self.width),
            ("Note", &self.note),
        ];
        for (what, text) in advice {
            if let Some(t) = text {
                writeln!(f, "{what:<9} {t}")?;
            }
        }
        write!(f, "\n{ABOUT}")?;
        if !self.sources.is_empty() {
            write!(f, "\nSources: add --json")?;
        }
        Ok(())
    }
}
