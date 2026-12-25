//! Turns plain sound words into small setting changes. One step is meant to be
//! a modest change that's possible to hear. The shapes of the tone words follow what
//! listeners did with an EQ when given the word (see docs/m0-notes.md). The sizes are ours.
use crate::describe::{BANDS, EDGES};
use crate::error::{Error, Result};
use crate::recipe::{Adapt, Eq, Recipe, Ride};
use crate::render::Report;
use std::f64::consts::TAU;

pub const WORDS: [(&str, &str); 18] = [
    ("warmer", "more low-mids and a softer top, with the deep bass left alone"),
    ("brighter", "more upper-mids and highs, and a little less low end"),
    ("airier", "more of the very top"),
    ("darker", "less highs"),
    ("fuller", "more low end and low-mids"),
    ("heavier", "more weight, from the deep bass up"),
    ("leaner", "less low end"),
    ("clearer", "less low-mid mud, and a touch more upper-mids"),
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

/// What an EQ does at one frequency, in dB. Matches the filters that render it.
pub fn eq_gain_db(eq: &Eq, hz: f64) -> f64 {
    if !eq.enabled {
        return 0.0;
    }
    bell(eq.low_mid_hz, eq.low_mid_q, eq.low_mid_gain_db, hz)
        + bell(eq.bell_hz, eq.bell_q, eq.bell_gain_db, hz)
        + shelf(eq.low_shelf_hz, eq.low_shelf_gain_db, hz, true)
        + shelf(eq.high_shelf_hz, eq.high_shelf_gain_db, hz, false)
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

/// The size of a second-order filter at `hz`, from its coefficients.
fn size_db(b: [f64; 3], a: [f64; 3], hz: f64) -> f64 {
    let (s, c) = (TAU * hz / crate::WORK_RATE as f64).sin_cos();
    let power = |k: [f64; 3]| {
        let (re, im) = (k[0] + k[1] * c + k[2] * (2.0 * c * c - 1.0), k[1] * s + k[2] * 2.0 * s * c);
        re * re + im * im
    };
    10.0 * (power(b) / power(a)).log10()
}

fn bell(center: f64, q: f64, gain_db: f64, hz: f64) -> f64 {
    let (s, c) = (TAU * center / crate::WORK_RATE as f64).sin_cos();
    let (g, alpha) = (10f64.powf(gain_db / 40.0), s / (2.0 * q));
    size_db([1.0 + alpha * g, -2.0 * c, 1.0 - alpha * g], [1.0 + alpha / g, -2.0 * c, 1.0 - alpha / g], hz)
}

fn shelf(corner: f64, gain_db: f64, hz: f64, low: bool) -> f64 {
    let (s, mut c) = (TAU * corner / crate::WORK_RATE as f64).sin_cos();
    let (g, k) = (10f64.powf(gain_db / 40.0), if low { 1.0 } else { -1.0 });
    // A high shelf is a low shelf mirrored, so one set of formulas does both.
    c *= k;
    // FFmpeg's shelves are a little steeper than the usual formula, so this is too.
    let (up, down, slope) = (g + 1.0, g - 1.0, g.sqrt() * s);
    let b = [g * (up - down * c + slope), k * 2.0 * g * (down - up * c), g * (up - down * c - slope)];
    let a = [up + down * c + slope, k * -2.0 * (down + up * c), up + down * c - slope];
    size_db(b, a, hz)
}
