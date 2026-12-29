//! Rebuilds wave tops that were cut flat, for when there's no better export. It's a guess: what was
//! there is gone, and only the sound on both sides says what it probably was.
//!
//! Each cut sample is predicted from the 128 samples before it and the 128 after, all of them at once
//! (Janssen, Veldhuis and Vries, IEEE TASSP 1986). Two things are known on top of that: the wave was at
//! least as high as the cut, and it can't have risen much faster than it was already rising.
//!
//! Some sounds, such as distorted bass, have low flat waves, and a prediction makes them too tall. So
//! it's tried first on waves in the same song that weren't cut.
use crate::audio::Audio;
use crate::faults::{cut_at, FLAT};
use crate::resample::both;
use std::f64::consts::TAU;

/// About 85 ms, short enough for the sound to hold still.
const SIZE: usize = 4096;
const HOP: usize = SIZE / 2;
/// How many samples on each side a prediction uses.
const REACH: usize = 128;
/// The prediction is made from the repaired sound, so it's made again after a repair. A third round
/// gained little and made more peaks shoot up.
const ROUNDS: usize = 2;
/// How much faster than before the cut a peak may rise.
const STEEPEST: f32 = 2.0;
/// How much lower to cut for the trial: 1 dB.
const LOWER: f32 = 0.891;

/// The repaired audio, or `None` when neither side is clipped. Samples that weren't cut stay bit for
/// bit the same. Pass it the file's own samples: resampling rounds off the tops, and they can't be found.
pub fn declip(audio: &Audio) -> Option<Audio> {
    let sides = audio.channels();
    let tops = sides.each_ref().map(|x| cut_at(x, audio.rate()));
    if tops == [None, None] {
        return None;
    }
    let out = both(|c| {
        tops[c].map_or_else(|| sides[c].clone(), |top| raised(&sides[c], top, trust(&sides[c], top)))
    });
    Some(Audio::from_channels(audio.rate(), &out).expect("repairs stay finite"))
}

/// How much of a repair to keep, from 0 to 1. Cuts the song a little lower, repairs that, and compares
/// the waves this hid with what they really were.
fn trust(x: &[f32], top: f32) -> f32 {
    let low = top * LOWER;
    let hidden: Vec<f32> = x.iter().map(|s| s.clamp(-low, low)).collect();
    let tried = raised(&hidden, low, 1.0);
    let (mut both, mut guessed) = (0f64, 0f64);
    let mut i = 0;
    for wave in x.chunk_by(|a, b| (a.abs() > low) == (b.abs() > low) && a * b > 0.0) {
        let guess = &tried[i..i + wave.len()];
        i += wave.len();
        // Waves that were cut in the file itself can't be checked.
        if wave[0].abs() <= low || wave.iter().any(|s| s.abs() >= top - FLAT) {
            continue;
        }
        for (was, now) in wave.iter().zip(guess) {
            let (was, now) = ((was.abs() - low) as f64, (now.abs() - low) as f64);
            both += was * now;
            guessed += now * now;
        }
    }
    if guessed > 0.0 {
        (both / guessed).min(1.0) as f32
    } else {
        1.0
    }
}

/// Puts back the tops that were cut at `top`, and keeps `share` of what the prediction adds.
fn raised(x: &[f32], top: f32, share: f32) -> Vec<f32> {
    let cut = |j: usize| x.get(j).is_some_and(|s| s.abs() >= top - FLAT);
    let fade: Vec<f64> = (0..SIZE).map(|i| 0.5 - 0.5 * (TAU * i as f64 / SIZE as f64).cos()).collect();
    let mut change = vec![0f64; x.len()];
    // Passages overlap by half and fade into each other. The first starts half a passage early.
    for passage in 0..x.len().div_ceil(HOP) + 1 {
        let song = |i: usize| (passage * HOP + i).wrapping_sub(HOP + REACH);
        let was: Vec<f64> =
            (0..SIZE + 2 * REACH).map(|i| x.get(song(i)).map_or(0.0, |s| *s as f64)).collect();
        let here: Vec<usize> = (REACH..REACH + SIZE).filter(|i| cut(song(*i))).collect();
        if here.is_empty() {
            continue;
        }
        let now = predicted(&was, &here, top as f64, &fade);
        for i in here {
            change[song(i)] += (now[i] - was[i]) * fade[i - REACH];
        }
    }
    let mut out = x.to_vec();
    let mut i = 0;
    while i < x.len() {
        if !cut(i) {
            i += 1;
            continue;
        }
        let sign = x[i].signum();
        let to = i + x[i..].iter().take_while(|s| **s * sign >= top - FLAT).count();
        let at = |j: usize| x.get(j).map_or(0.0, |s| s * sign);
        let rise = (at(i) - at(i.wrapping_sub(1))).max(at(i.wrapping_sub(1)) - at(i.wrapping_sub(2)));
        let fall = (at(to - 1) - at(to)).max(at(to) - at(to + 1));
        for j in i..to {
            let room = STEEPEST * (rise * (j - i + 1) as f32).min(fall * (to - j) as f32);
            let higher = (at(j) + change[j] as f32 * sign - top).clamp(0.0, room.max(0.0));
            out[j] = sign * at(j).max(top + share * higher);
        }
        i = to;
    }
    out
}

/// The likeliest values for the `cut` samples, given all the others.
fn predicted(was: &[f64], cut: &[usize], top: f64, fade: &[f64]) -> Vec<f64> {
    let mut y = was.to_vec();
    for _ in 0..ROUNDS {
        let heard: Vec<f64> = y[REACH..].iter().zip(fade).map(|(s, f)| s * f).collect();
        let alike = |x: &[f64], k: usize| x.iter().zip(&x[k..]).map(|(a, b)| a * b).sum::<f64>();
        let a = predictor(&std::array::from_fn(|k| alike(&heard, k)));
        // How much each sample pulls on one `k` away, when the prediction errors are least.
        let pull: [f64; REACH + 1] = std::array::from_fn(|k| alike(&a, k));
        cut.iter().for_each(|i| y[*i] = 0.0);
        let mut open = cut.to_vec();
        while !open.is_empty() {
            let known =
                |i: usize| pull[0] * y[i] + (1..=REACH).map(|k| pull[k] * (y[i - k] + y[i + k])).sum::<f64>();
            let found = solve(&open, &pull, open.iter().map(|i| -known(*i)).collect());
            // Whatever lands under the cut goes back to it, and the rest is worked out again.
            let (low, high): (Vec<_>, Vec<_>) =
                open.iter().copied().zip(found).partition(|(i, v)| v * was[*i].signum() <= top);
            low.iter().for_each(|(i, _)| y[*i] = top * was[*i].signum());
            if low.is_empty() {
                high.iter().for_each(|(i, v)| y[*i] = *v);
                break;
            }
            open = high.into_iter().map(|(i, _)| i).collect();
        }
    }
    y
}

/// Weights that predict a sample from the ones before it (Levinson and Durbin), from how alike the
/// sound is to itself 0, 1, 2 and more samples later.
fn predictor(alike: &[f64; REACH + 1]) -> [f64; REACH + 1] {
    let mut a = [0.0; REACH + 1];
    a[0] = 1.0;
    // A trace of noise, so a pure tone can be solved too.
    let mut error = alike[0] * (1.0 + 1e-9) + 1e-12;
    for i in 1..=REACH {
        let k = -(0..i).map(|j| a[j] * alike[i - j]).sum::<f64>() / error;
        let old = a;
        (1..=i).for_each(|j| a[j] += k * old[i - j]);
        error *= 1.0 - k * k;
        if error <= 0.0 {
            break;
        }
    }
    a
}

/// Finds the values that balance every pull on the samples `at`. Samples further apart than `REACH`
/// don't touch, so a Cholesky factor of the equations stays a narrow band.
fn solve(at: &[usize], pull: &[f64; REACH + 1], mut v: Vec<f64>) -> Vec<f64> {
    // rows[i][k] is what sample i - k does to sample i.
    let mut rows: Vec<Vec<f64>> = Vec::with_capacity(at.len());
    for i in 0..at.len() {
        let near = (0..=i).take_while(|k| at[i] - at[i - k] <= REACH).count();
        let mut row: Vec<f64> = (0..near).map(|k| pull[at[i] - at[i - k]]).collect();
        for k in (1..near).rev() {
            let above = &rows[i - k];
            let done: f64 = row[k + 1..].iter().zip(&above[1..]).map(|(a, b)| a * b).sum();
            row[k] = (row[k] - done) / above[0];
        }
        let rest: f64 = row[1..].iter().map(|r| r * r).sum();
        row[0] = (row[0] - rest).max(1e-12 * pull[0]).sqrt();
        v[i] = (v[i] - (1..near).map(|k| row[k] * v[i - k]).sum::<f64>()) / row[0];
        rows.push(row);
    }
    for i in (0..at.len()).rev() {
        v[i] /= rows[i][0];
        for k in 1..rows[i].len() {
            v[i - k] -= rows[i][k] * v[i];
        }
    }
    v
}
