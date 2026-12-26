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

pub const WORDS: [(&str, &str); 21] = [
    ("warmer", "more low-mids and a softer top, with the deep bass left alone"),
    ("brighter", "more upper-mids and highs, and a little less low end"),
    ("airier", "more of the very top"),
    ("darker", "less highs"),
    ("fuller", "more low end and low-mids"),
    ("heavier", "more weight, from the deep bass up"),
    ("leaner", "less low end"),
    ("clearer", "less low-mid mud, and a touch more upper-mids"),
    ("forward", "more upper-mids, where voices and guitars cut through"),
    ("less-harsh", "less of the upper-mids that make a whole song sting"),
    ("less-boxy", "less at about 350 to 800 Hz, where a song sounds like it's in a box"),
    ("less-nasal", "less at about 600 Hz to 1.5 kHz, where voices and guitars honk"),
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

/// "Just a little" and "a lot", as a part of the usual move.
const HOW_MUCH: [(&str, f64); 2] = [("little", 0.5), ("lot", 1.5)];

/// Applies a word the way it was written. Without a number, or with "=little" or "=lot", words that
/// can be fitted to the song are. The tone words only need `song`, the untouched mix's tone. The
/// others wait for `resolve`, which has the sound itself.
pub fn ask(recipe: &mut Recipe, text: &str, song: &Curve, now: Option<&Report>) -> Result<()> {
    let (word, steps) = parse(text)?;
    if text.split_once('=').is_some_and(|(_, n)| HOW_MUCH.iter().all(|h| h.0 != n.trim())) {
        return apply(recipe, word, steps, now);
    }
    if tone::fits(word) {
        tone::ask(recipe, word, steps, song);
        return recipe.validate();
    }
    if fit::fits(recipe, word) {
        let part = text.split_once('=').map_or(String::new(), |(_, n)| format!("={}", n.trim()));
        recipe.adapt.get_or_insert_with(Adapt::default).words.push(format!("{word}{part}"));
        return Ok(());
    }
    apply(recipe, word, steps, now)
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
    let named = HOW_MUCH.iter().find(|h| h.0 == steps).map(|h| h.1);
    let steps =
        named.or_else(|| steps.parse().ok().filter(|s| (0.5..=3.0).contains(s))).ok_or_else(|| {
            let hint = format!("'{text}': use little, lot, or 0.5 to 3 steps, such as {word}=2");
            Error::invalid("bad_steps", hint)
        })?;
    Ok((known.0, steps))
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
        "less-harsh" | "less-boxy" | "less-nasal" => tone::nudge(&mut r.eq, word, steps),
        "smoother" => {
            let had = if r.tame.enabled { r.tame.max_cut_db } else { 0.0 };
            r.tame.enabled = true;
            r.tame.max_cut_db = round((had + 2.0 * steps).min(6.0));
            // Once it's fitted to the song, a step also takes a bigger share of each jump.
            r.tame.ranges.iter_mut().for_each(|s| *s = round((*s * (1.0 + steps)).min(0.8)));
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

/// Makes one part of the song louder or quieter, 1 dB for each step.
pub fn ride(recipe: &mut Recipe, word: &str, steps: f64, (start, end): (f64, f64)) -> Result<()> {
    let gain_db = match word {
        "louder" => steps,
        "quieter" => -steps,
        _ => {
            return Err(Error::invalid(
                "whole_song_only",
                format!("'{word}' works on the whole song. Only louder and quieter work on one part."),
            ))
        }
    };
    match recipe.rides.iter_mut().find(|r| r.start_seconds == start && r.end_seconds == end) {
        Some(r) => r.gain_db = round(r.gain_db + gain_db),
        None => recipe.rides.push(Ride { start_seconds: start, end_seconds: end, gain_db }),
    }
    recipe.rides.retain(|r| r.gain_db != 0.0);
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
