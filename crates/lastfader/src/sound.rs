//! Turns plain sound words into small setting changes. One step is meant to be
//! a modest change that's possible to hear. The shapes of the tone words follow what
//! listeners did with an EQ when given the word (see docs/m0-notes.md). The sizes are ours.
//! Without a number, most words are fitted to the song instead. See `tone.rs` and `fit.rs`.
use crate::describe::{BANDS, EDGES};
use crate::dsp::eq_filters;
use crate::error::{Error, Result};
use crate::fit;
use crate::recipe::{Adapt, Eq, Recipe, Ride};
use crate::render::Report;
use crate::tone::{self, Curve};

pub const WORDS: [(&str, &str); 23] = [
    ("warmer", "more low-mids and a softer top, with the deep bass left alone"),
    ("brighter", "more upper-mids and highs, and a little less low end"),
    ("airier", "more of the very top"),
    ("darker", "less highs"),
    ("fuller", "more body, with more low end if that leaves room for it"),
    ("heavier", "more weight, from the deep bass up"),
    ("leaner", "less low end"),
    ("evener-bass", "finds the bass note that's louder than the others and turns it down"),
    ("clearer", "less low-mid mud, and a touch more upper-mids"),
    ("forward", "more upper-mids, where voices and guitars cut through"),
    ("less-harsh", "less of the upper-mids that make a whole song sting"),
    ("less-boxy", "less at about 350 to 800 Hz, where a song sounds like it's in a box"),
    ("less-nasal", "less at about 600 Hz to 1.5 kHz, where voices and guitars honk"),
    ("less-hollow", "more at about 400 Hz to 1.4 kHz, where a scooped song is missing its middle"),
    ("smoother", "takes the edge off moments that jump out, without darkening the rest"),
    ("punchier", "lifts the start of each hit"),
    ("tighter", "light compression that brings loud and quiet moments closer together"),
    ("looser", "less compression"),
    ("open", "less limiting and 1 LU quieter per step, so loud moments can stand out"),
    ("wider", "more stereo width"),
    ("narrower", "less stereo width"),
    ("louder", "1 LU louder per step"),
    ("quieter", "1 LU quieter per step"),
];

/// "Just a little" and "a lot", as a part of the usual move. "Some" is for "it's a bit muddy": in simulated
/// conversations on 15 songs kept out of the tuning, three quarters took fewer versions than half. For "a bit
/// brighter" it made no difference.
const HOW_MUCH: [(&str, f64); 3] = [("little", 0.5), ("some", 0.75), ("lot", 1.5)];

/// Applies a word the way it was written. Without a number, or with a size such as "=little", words that
/// can be fitted to the song are. The tone words only need `song`, the untouched mix's tone. The
/// others wait for `resolve`, which has the sound itself.
pub fn ask(recipe: &mut Recipe, text: &str, song: &Curve, now: Option<&Report>) -> Result<()> {
    ask_with(recipe, text, &[], song, now)
}

/// The same, when it's one of several words in one change. `all` holds them as they were written.
pub fn ask_with(
    recipe: &mut Recipe,
    text: &str,
    all: &[String],
    song: &Curve,
    now: Option<&Report>,
) -> Result<()> {
    let (word, steps) = parse(text)?;
    if exact(text) {
        return apply(recipe, word, steps, now);
    }
    if tone::fits(word) {
        tone::ask(recipe, word, steps, song, &asked(all));
        return recipe.validate();
    }
    if fit::fits(recipe, word) {
        let part = text.split_once('=').map_or(String::new(), |(_, n)| format!("={}", n.trim()));
        recipe.adapt.get_or_insert_with(Adapt::default).words.push(format!("{word}{part}"));
        return Ok(());
    }
    apply(recipe, word, steps, now)
}

/// The words that ask for something new, without the ones that are taken back.
pub fn asked(all: &[String]) -> Vec<&'static str> {
    all.iter().filter_map(|t| Some(parse(t).ok()?.0)).collect()
}

/// Whether it comes with a number, such as "warmer=2".
fn exact(text: &str) -> bool {
    text.split_once('=').is_some_and(|(_, n)| HOW_MUCH.iter().all(|h| h.0 != n.trim()))
}

/// Reads "warmer", "warmer=2" or "warmer=little". Steps run from 0.5 to 3.
pub fn parse(text: &str) -> Result<(&'static str, f64)> {
    let (word, steps) = text.split_once('=').unwrap_or((text, "1"));
    let word = word.trim().to_lowercase().replace(' ', "-");
    let known = WORDS.iter().find(|(w, _)| *w == word).ok_or_else(|| {
        Error::invalid("unknown_sound", format!("'{word}' is not a sound word"))
            .hint(format!("Use: {}", WORDS.map(|w| w.0).join(", ")))
    })?;
    let steps = steps.trim();
    if TAKE_BACK.iter().any(|b| b.0 == steps) {
        return Err(Error::invalid(
            "nothing_to_take_back",
            "this starts from the mix, so there's nothing to take back",
        )
        .hint(format!("Use {} with change, on a version that used the word.", text.trim())));
    }
    let named = HOW_MUCH.iter().find(|h| h.0 == steps).map(|h| h.1);
    let steps =
        named.or_else(|| steps.parse().ok().filter(|s| (0.5..=3.0).contains(s))).ok_or_else(|| {
            let hint = format!("'{text}': use little, some, lot, or 0.5 to 3 steps, such as {word}=2");
            Error::invalid("bad_steps", hint)
        })?;
    Ok((known.0, steps))
}

/// "brighter=back" takes back most of the last time that word was used. In simulated conversations, two thirds came
/// closest after "too far", and nine tenths after "way too far".
const TAKE_BACK: [(&str, f64); 3] = [("back", 0.67), ("back-little", 0.5), ("back-lot", 0.9)];

/// Reads "brighter=back". Anything else is `None`.
pub fn parse_back(text: &str) -> Option<Result<(&'static str, f64)>> {
    let (word, how) = text.split_once('=')?;
    let share = TAKE_BACK.iter().find(|b| b.0 == how.trim())?.1;
    Some(parse(word).map(|(w, _)| (w, share)))
}

/// One version that used a word, or took some of it back: the recipe before and after.
pub struct Use {
    pub before: Recipe,
    pub after: Recipe,
    /// All its sound words, as they were written.
    pub sound: Vec<String>,
}

/// Whether a sound word as it was written, such as "Less Boxy=2" or "less-boxy=back", is this word.
pub fn is_word(text: &str, word: &str) -> bool {
    parse(text.split('=').next().unwrap_or(text)).is_ok_and(|p| p.0 == word)
}

/// Takes back a share of what a word did, over the versions that used it, oldest first. What other words did to the
/// same setting stays. Works for words that have no opposite.
///
/// Asking for a word again says the version before wasn't enough, so "too far" means somewhere between those two,
/// and only the last use counts. "Too far" again, after some was taken back, means the earlier uses were too much as
/// well, so then it's a share of all that's left.
pub fn take_back(now: &mut Recipe, word: &str, share: f64, uses: &[Use]) -> Result<()> {
    let old = now.clone();
    let took_back = |u: &Use| u.sound.iter().any(|t| is_word(t, word) && parse_back(t).is_some());
    for (i, u) in uses.iter().enumerate().rev() {
        let again = took_back(u);
        undo(now, word, share, if again { uses } else { &uses[i..] })?;
        // The last use may have changed nothing, for example at a limit. Then it's the one before.
        if again || *now != old {
            break;
        }
    }
    if *now == old {
        return Err(Error::invalid(
            "nothing_to_take_back",
            format!("'{word}' has nothing left to take back"),
        )
        .hint("Use --from with the version before it, or another word."));
    }
    now.validate()
}

/// Takes back a share of what a word did in these versions.
fn undo(r: &mut Recipe, word: &str, share: f64, uses: &[Use]) -> Result<()> {
    let did = |read: &dyn Fn(&Recipe) -> f64| {
        share * uses.iter().map(|u| read(&u.after) - read(&u.before)).sum::<f64>()
    };
    match word {
        "smoother" => {
            let on = |r: &Recipe, v: f64| if r.tame.enabled { v } else { 0.0 };
            if r.tame.ranges.is_empty() {
                r.tame.max_cut_db = round((r.tame.max_cut_db - did(&|r| on(r, r.tame.max_cut_db))).max(0.0));
            }
            for (i, v) in r.tame.ranges.iter_mut().enumerate() {
                let share = |r: &Recipe| on(r, r.tame.ranges.get(i).copied().unwrap_or(0.0));
                *v = round((*v - did(&share)).max(0.0));
            }
        }
        "tighter" | "looser" => {
            // As slopes, because ratios aren't evenly spaced.
            let slope = |r: &Recipe| if r.compressor.enabled { 1.0 - 1.0 / r.compressor.ratio } else { 0.0 };
            let to = (slope(r) - did(&slope)).max(0.0);
            if !r.compressor.enabled {
                if let Some(u) = uses.iter().find(|u| u.before.compressor.enabled) {
                    r.compressor = u.before.compressor.clone();
                }
            }
            r.compressor.ratio = round(1.0 / (1.0 - to));
        }
        "wider" | "narrower" => {
            let sides = |r: &Recipe| if r.width.enabled { r.width.side_gain_db } else { 0.0 };
            r.width.side_gain_db = round(r.width.side_gain_db - did(&sides));
        }
        "punchier" => {
            let hits = |r: &Recipe| if r.punch.enabled { r.punch.amount_db } else { 0.0 };
            r.punch.amount_db = round(r.punch.amount_db - did(&hits));
        }
        "open" | "louder" | "quieter" => {
            let d = &mut r.delivery;
            d.loudness_offset_lu = round(d.loudness_offset_lu - did(&|r| r.delivery.loudness_offset_lu));
            d.max_limiting_db = round(d.max_limiting_db - did(&|r| r.delivery.max_limiting_db));
        }
        _ => {
            // Filters are only ever added, so the same one sits in the same place in every recipe.
            for (i, b) in r.eq.bands.iter_mut().enumerate() {
                let made_by = b.word.clone().unwrap_or_default();
                // "darker" after "brighter" moves the filter that brighter made.
                let mine = |u: &&Use| {
                    made_by == word || tone::moves(word, b) && !u.sound.iter().any(|w| is_word(w, &made_by))
                };
                let gain = |r: &Recipe| r.eq.bands.get(i).map_or(0.0, |b| b.gain_db);
                let moved: f64 = uses.iter().filter(mine).map(|u| gain(&u.after) - gain(&u.before)).sum();
                // Asking for the word again lands in between, or starts over when hardly anything was left.
                let step = round(-share * moved);
                if step != 0.0 {
                    let last = Some(step).filter(|s| s.abs() >= 0.25);
                    (b.gain_db, b.last_move_db) = (round(b.gain_db + step), last);
                }
            }
            // With a number, a word moves the plain EQ, always by the same amount for each step.
            let (mut steps, mut last) = (0.0, 0.0);
            for text in uses.iter().flat_map(|u| &u.sound).filter(|w| is_word(w, word)) {
                let much = text.split_once('=').map_or("", |t| t.1.trim());
                match parse_back(text) {
                    // The first one took from the last use, and any after that from all of it.
                    Some(back) => {
                        steps -= back?.1 * last;
                        last = steps;
                    }
                    None => {
                        last = much.parse().unwrap_or(0.0);
                        steps += last;
                    }
                }
            }
            let mut one = Recipe { eq: Eq::default(), ..r.clone() };
            apply(&mut one, word, 1.0, None)?;
            let (e, by) = (&mut r.eq, share * steps);
            e.low_shelf_gain_db = round(e.low_shelf_gain_db - by * one.eq.low_shelf_gain_db);
            e.low_mid_gain_db = round(e.low_mid_gain_db - by * one.eq.low_mid_gain_db);
            e.bell_gain_db = round(e.bell_gain_db - by * one.eq.bell_gain_db);
            e.high_shelf_gain_db = round(e.high_shelf_gain_db - by * one.eq.high_shelf_gain_db);
        }
    }
    Ok(())
}

/// Applies one word. `now` is the current version's report, if there is one.
pub fn apply(recipe: &mut Recipe, word: &str, steps: f64, now: Option<&Report>) -> Result<()> {
    let r = recipe;
    let mut eq = |low: f64, low_mid: f64, bell: f64, high: f64| {
        r.eq.enabled = true;
        r.eq.low_shelf_gain_db = round(r.eq.low_shelf_gain_db + low * steps);
        r.eq.low_mid_gain_db = round(r.eq.low_mid_gain_db + low_mid * steps);
        r.eq.bell_gain_db = round(r.eq.bell_gain_db + bell * steps);
        r.eq.high_shelf_gain_db = round(r.eq.high_shelf_gain_db + high * steps);
    };
    match word {
        // Small moves the other way keep the level about the same.
        "warmer" => eq(0.0, 1.0, -0.3, -0.6),
        "brighter" => eq(-0.4, -0.2, 0.8, 0.8),
        "airier" => eq(-0.2, 0.0, 0.0, 1.2),
        "darker" => eq(0.0, 0.0, 0.0, -1.0),
        "fuller" => eq(0.7, 0.7, -0.1, -0.2),
        "heavier" => eq(1.1, 0.3, -0.2, -0.2),
        "leaner" => eq(-1.0, 0.0, 0.0, 0.0),
        "clearer" => eq(0.0, -1.1, 0.4, 0.0),
        "forward" => eq(0.0, 0.0, 1.0, 0.0),
        "less-harsh" | "less-boxy" | "less-nasal" | "less-hollow" => tone::nudge(&mut r.eq, word, steps),
        "smoother" => {
            let had = if r.tame.enabled { r.tame.max_cut_db } else { 0.0 };
            r.tame.enabled = true;
            r.tame.max_cut_db = round((had + 2.0 * steps).min(6.0));
            // Once it's fitted to the song, a step also takes a bigger share of each jump.
            r.tame.ranges.iter_mut().for_each(|s| *s = round((*s * (1.0 + steps)).min(0.8)));
        }
        // Only the song can say which note it is.
        fit::EVENER_BASS => {
            r.adapt.get_or_insert_with(Adapt::default).words.push(format!("{word}={steps}"));
        }
        "wider" | "narrower" => {
            r.width.enabled = true;
            let d = if word == "wider" { steps } else { -steps };
            r.width.side_gain_db = round(r.width.side_gain_db + d);
            if r.width.side_gain_db < 0.0 {
                // The shares say where there was room to go wider. Narrowing has room everywhere.
                r.width.ranges.clear();
            }
        }
        "punchier" => {
            r.punch.enabled = true;
            r.punch.amount_db = round((r.punch.amount_db + 2.0 * steps).min(9.0));
        }
        "tighter" => {
            let c = &mut r.compressor;
            let mut had = 0.0;
            if c.enabled {
                had = now.and_then(|n| n.compressor.as_ref()).map_or(0.0, |g| g.p95_db);
            } else {
                // Quick enough to even out moments, slow enough to leave the start of a hit alone.
                (c.enabled, c.ratio, c.attack_ms, c.release_ms) = (true, 1.5, 10.0, 80.0);
                c.keep_sections = true;
            }
            let target = Some((had + 1.5 * steps).min(10.0));
            r.adapt.get_or_insert_with(Adapt::default).compressor_p95_reduction_db = target;
        }
        "looser" => {
            let c = &mut r.compressor;
            if !c.enabled {
                return Err(Error::invalid(
                    "effect_is_off",
                    "there's no compression in this version to ease",
                ));
            }
            let slope = (1.0 - 1.0 / c.ratio) * 0.6f64.powf(steps);
            if slope < 0.06 {
                c.enabled = false;
            } else {
                c.ratio = round(1.0 / (1.0 - slope));
            }
        }
        "open" => {
            let doing = now.and_then(|n| n.limiter.as_ref()).map_or(0.0, |l| l.peak_db);
            if !r.limiter.enabled || doing < 0.5 {
                return Err(Error::invalid(
                    "effect_is_off",
                    "the limiter is barely working, so easing it would do nothing",
                ));
            }
            // Less level into the limiter is what gives the hits their room back.
            r.delivery.loudness_offset_lu = round(r.delivery.loudness_offset_lu - steps);
        }
        "louder" | "quieter" => {
            if r.delivery.target_lufs.is_none() || !r.limiter.enabled {
                return Err(Error::invalid(
                    "no_loudness_target",
                    "this version isn't aiming for a loudness, so there's nothing to raise or lower",
                ));
            }
            let d = if word == "louder" { steps } else { -steps };
            r.delivery.loudness_offset_lu = round(r.delivery.loudness_offset_lu + d);
            if word == "louder" {
                // Going louder takes more limiting, so allow a little more.
                r.delivery.max_limiting_db = round(r.delivery.max_limiting_db + steps);
            }
        }
        _ => return Err(Error::invalid("unknown_sound", format!("'{word}' is not a sound word"))),
    }
    r.validate()
}

/// Whether two places are the same part of the song. Nobody names exactly the same moment twice.
pub fn same_part(a: (f64, f64), b: (f64, f64)) -> bool {
    let apart = (a.0 - b.0).abs().max((a.1 - b.1).abs());
    apart < 0.5 && apart < (a.1 - a.0) / 4.0
}

/// Takes a word back on one part, the way `take_back` does for the whole song.
pub fn take_back_at(now: &mut Recipe, word: &str, share: f64, uses: &[Use], at: (f64, f64)) -> Result<()> {
    let here = |r: &Ride| same_part((r.start_seconds, r.end_seconds), at);
    // What was done to that part, as if it were a song of its own.
    let alone = |r: &Recipe| {
        let ride = r.rides.iter().find(|r| here(r)).cloned().unwrap_or_default();
        let mut one = Recipe { eq: Eq { bands: ride.bands, ..Eq::default() }, ..r.clone() };
        one.delivery.loudness_offset_lu = ride.gain_db;
        one
    };
    // A number moves the part's filter too, so there it's like any other use.
    let name = |t: &String| match parse_back(t) {
        Some(_) => t.clone(),
        None => t.split('=').next().unwrap_or(t).to_string(),
    };
    let there = |u: &Use| Use {
        before: alone(&u.before),
        after: alone(&u.after),
        sound: u.sound.iter().map(name).collect(),
    };
    let mut one = alone(now);
    take_back(&mut one, word, share, &uses.iter().map(there).collect::<Vec<_>>())?;
    for r in now.rides.iter_mut().filter(|r| here(r)) {
        (r.bands, r.gain_db) = (one.eq.bands.clone(), one.delivery.loudness_offset_lu);
    }
    now.validate()
}

/// Changes one part of the song: its level, 1 dB for each step, or its tone. `part` is how that part
/// of the untouched mix sounds, and `all` holds the words of this change.
pub fn ask_at(
    recipe: &mut Recipe,
    text: &str,
    all: &[String],
    part: &Curve,
    (start, end): (f64, f64),
) -> Result<()> {
    let (word, steps) = parse(text)?;
    if !["louder", "quieter"].contains(&word) && !tone::fits(word) {
        return Err(Error::invalid(
            "whole_song_only",
            format!("'{word}' works on the whole song. On one part, use louder, quieter or a tone word, such as less-harsh."),
        ));
    }
    let same = |r: &Ride| same_part((r.start_seconds, r.end_seconds), (start, end));
    let at = recipe.rides.iter().position(same).unwrap_or_else(|| {
        recipe.rides.push(Ride {
            start_seconds: start,
            end_seconds: end,
            hands_over: true,
            ..Ride::default()
        });
        recipe.rides.len() - 1
    });
    let ride = &mut recipe.rides[at];
    match word {
        "louder" => ride.gain_db = round(ride.gain_db + steps),
        "quieter" => ride.gain_db = round(ride.gain_db - steps),
        _ => {
            let mut eq = Eq { bands: std::mem::take(&mut ride.bands), ..Eq::default() };
            if exact(text) {
                tone::nudge(&mut eq, word, steps);
            } else {
                tone::ask_eq(&mut eq, word, steps, &part.after(&recipe.eq), &asked(all));
            }
            ride.bands = eq.bands;
        }
    }
    recipe.rides.retain(|r| r.gain_db != 0.0 || !r.bands.is_empty());
    recipe.validate()
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// What an EQ does at one frequency, in dB.
pub fn eq_gain_db(eq: &Eq, hz: f64) -> f64 {
    eq_filters(eq, crate::WORK_RATE).iter().map(|f| f.gain_db(hz, crate::WORK_RATE)).sum()
}

/// Speaks up when the EQ is doing more than mastering usually does. Every version starts from
/// the original mix, so the recipe's EQ is the whole change. The limits are our judgement:
/// several mastering engineers treat 3 dB in one place as the point to go back to the mix.
pub fn big_move(eq: &Eq) -> Option<String> {
    const ENDS: [f64; 6] = [30.0, EDGES[0], EDGES[1], EDGES[2], EDGES[3], 16_000.0];
    let bands: Vec<(&str, Vec<f64>)> = (BANDS.iter().zip(ENDS.windows(2)))
        .map(|(band, e)| {
            let at = |i: i32| eq_gain_db(eq, e[0] * (e[1] / e[0]).powf(i as f64 / 24.0));
            (*band, (0..=24).map(at).collect())
        })
        .collect();
    let furthest = |v: &[f64]| v.iter().copied().max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0);
    let (band, most) = (bands.iter().map(|b| (b.0, furthest(&b.1))))
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .unwrap_or(("low end", 0.0));
    let average = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let by_average = |a: &&(&str, Vec<f64>), b: &&(&str, Vec<f64>)| average(&a.1).total_cmp(&average(&b.1));
    let (up, down) = (bands.iter().max_by(by_average)?, bands.iter().min_by(by_average)?);
    let apart = average(&up.1) - average(&down.1);
    let what = if most.abs() > 3.05 {
        let way = if most > 0.0 { "lifts" } else { "cuts" };
        format!("The EQ now {way} the {band} by up to {:.1} dB", most.abs())
    } else if apart >= 4.0 {
        format!("The EQ moves add up: the {} gained {apart:.1} dB on the {}", up.0, down.0)
    } else {
        return None;
    };
    Some(format!(
        "{what}, compared with the original mix. Most mastering moves are 1 to 2 dB, so one this size is usually better made in the mix, if it can still change."
    ))
}
