//! Turns plain sound words into small setting changes. One step is meant to be
//! a modest change that's possible to hear. These sizes are starting guesses.
use crate::error::{Error, Result};
use crate::recipe::{Adapt, Recipe, Ride};
use crate::render::Report;

pub const WORDS: [(&str, &str); 16] = [
    ("warmer", "a little more low end and a little less top"),
    ("brighter", "more highs"),
    ("darker", "less highs"),
    ("fuller", "more low end"),
    ("leaner", "less low end"),
    ("clearer", "less low-mid mud"),
    ("forward", "more upper-mids, where voices and guitars cut through"),
    ("smoother", "takes the edge off moments that jump out, without darkening the rest"),
    ("punchier", "lifts the start of each hit"),
    ("tighter", "more compression, for a more even sound"),
    ("looser", "less compression"),
    ("open", "less limiting, so loud sections can grow"),
    ("wider", "more stereo width"),
    ("narrower", "less stereo width"),
    ("louder", "1 LU louder per step"),
    ("quieter", "1 LU quieter per step"),
];

/// Reads "warmer" or "warmer=2". Steps run from 0.5 to 3.
pub fn parse(text: &str) -> Result<(&'static str, f64)> {
    let (word, steps) = text.split_once('=').unwrap_or((text, "1"));
    let word = word.trim().to_lowercase();
    let known = WORDS.iter().find(|(w, _)| *w == word).ok_or_else(|| {
        Error::invalid("unknown_sound", format!("'{word}' is not a sound word"))
            .hint(format!("Use: {}", WORDS.map(|w| w.0).join(", ")))
    })?;
    let steps: f64 = steps.trim().parse().ok().filter(|s| (0.5..=3.0).contains(s)).ok_or_else(|| {
        Error::invalid("bad_steps", format!("'{text}': use 0.5 to 3 steps, such as {word}=2"))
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
        "warmer" => eq(0.8, 0.0, 0.0, -0.6),
        "brighter" => eq(0.0, 0.0, 0.0, 1.0),
        "darker" => eq(0.0, 0.0, 0.0, -1.0),
        "fuller" => eq(1.0, 0.0, 0.0, 0.0),
        "leaner" => eq(-1.0, 0.0, 0.0, 0.0),
        "clearer" => eq(0.0, -1.2, 0.0, 0.0),
        "forward" => eq(0.0, 0.0, 1.0, 0.0),
        "smoother" => {
            let had = if r.tame.enabled { r.tame.max_cut_db } else { 0.0 };
            r.tame.enabled = true;
            r.tame.max_cut_db = round((had + 2.0 * steps).min(6.0));
        }
        "wider" | "narrower" => {
            r.width.enabled = true;
            let d = if word == "wider" { steps } else { -steps };
            r.width.side_gain_db = round(r.width.side_gain_db + d);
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
                (c.enabled, c.ratio, c.attack_ms, c.release_ms) = (true, 1.8, 30.0, 200.0);
            }
            r.adapt = Some(Adapt {
                compressor_p95_reduction_db: Some((had + 1.5 * steps).min(10.0)),
                ..Adapt::default()
            });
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
            let doing = now.and_then(|n| n.limiter.as_ref()).map_or(0.0, |l| l.busiest_db);
            if !r.limiter.enabled || doing < 0.2 {
                return Err(Error::invalid(
                    "effect_is_off",
                    "the limiter is barely working, so easing it would do nothing",
                ));
            }
            r.delivery.max_limiting_db = round((doing.min(r.delivery.max_limiting_db) - steps).max(0.0));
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
