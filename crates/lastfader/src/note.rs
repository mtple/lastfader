//! Finds a bass note that's louder than the others when it plays. Rooms, speakers and synths do that.
//! The song's main note plays more often, not louder, so how often a note plays doesn't count.
use crate::audio::Audio;
use crate::describe::percentile;
use crate::dsp::Biquad;
use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::TAU;

/// Quarter tones from 40 to 226 Hz.
const STEPS: usize = 61;
/// The lowest and highest note it names, in Hz.
const NOTES: std::ops::RangeInclusive<f64> = 48.0..=210.0;
/// Low notes don't need more than this many samples a second.
const RATE: usize = 1200;
/// It listens to 0.4 seconds at a time, 40 times a second.
const LOOK: usize = 480;
const HOP: usize = 30;
const SIZE: usize = 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub hz: f64,
    /// How far over the other notes it gets when it plays, in dB.
    pub over_db: f64,
    /// A moment when it's at its loudest.
    pub at_seconds: f64,
}

impl Note {
    /// The nearest note on a keyboard, such as "E".
    pub fn name(&self) -> &'static str {
        name(self.hz)
    }
}

/// The nearest note on a keyboard, such as "E".
pub fn name(hz: f64) -> &'static str {
    const NAMES: [&str; 12] =
        ["A", "B flat", "B", "C", "C sharp", "D", "E flat", "E", "F", "F sharp", "G", "A flat"];
    NAMES[((hz / 440.0).log2() * 12.0).round().rem_euclid(12.0) as usize]
}

fn hz(step: usize) -> f64 {
    40.0 * 2f64.powf(step as f64 / 24.0)
}

/// How loud each quarter tone is, moment by moment, in dB.
fn levels(audio: &Audio) -> Vec<[f64; STEPS]> {
    let mut low = vec![vec![Biquad::low_pass(500.0, audio.rate()); 3]; 2];
    let mut run = |c: usize, v: f32| low[c].iter_mut().fold(v as f64, |v, f| f.run(v));
    // Left and right travel as one complex signal.
    let both = audio.samples().chunks_exact(2).map(|s| Complex::new(run(0, s[0]), run(1, s[1])));
    let step = (audio.rate() as usize / RATE).max(1);
    let slow: Vec<Complex<f64>> = both.enumerate().filter(|(i, _)| i % step == 0).map(|v| v.1).collect();
    let bins: Vec<Vec<(usize, f64)>> = (0..STEPS)
        .map(|n| {
            let at = |k: usize| k as f64 * RATE as f64 / SIZE as f64;
            let near = (1..SIZE / 4).map(|k| (k, 1.0 - 24.0 * (at(k) / hz(n)).log2().abs()));
            let mut own: Vec<_> = near.filter(|b| b.1 > 0.0).collect();
            if own.is_empty() {
                own.push(((hz(n) / at(1)).round() as usize, 1.0));
            }
            let all: f64 = own.iter().map(|b| b.1).sum();
            own.iter().map(|b| (b.0, b.1 / all)).collect()
        })
        .collect();
    let fft = FftPlanner::new().plan_fft_forward(SIZE);
    (0..slow.len().saturating_sub(LOOK).div_ceil(HOP))
        .map(|f| {
            let mut buf = vec![Complex::default(); SIZE];
            for (i, v) in buf[..LOOK].iter_mut().enumerate() {
                *v = slow[f * HOP + i] * (0.5 - 0.5 * (TAU * i as f64 / LOOK as f64).cos());
            }
            fft.process(&mut buf);
            let power =
                |k: usize| (buf[k].norm_sqr() + buf[SIZE - k].norm_sqr()) * 8.0 / (LOOK * LOOK) as f64;
            let level = |n: usize| bins[n].iter().map(|(k, w)| w * power(*k)).sum::<f64>();
            std::array::from_fn(|n| 10.0 * level(n).max(1e-12).log10())
        })
        .collect()
}

/// Places where `top` peaks, and how far each one is over the others, nearer ones counting more.
fn standing_out(top: &[f64; STEPS]) -> Vec<(usize, f64)> {
    let most = top.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let peak = |n: &usize| {
        let around = &top[n.saturating_sub(2)..(n + 3).min(STEPS)];
        NOTES.contains(&hz(*n)) && top[*n] > most - 20.0 && around.iter().all(|v| *v <= top[*n])
    };
    let peaks: Vec<usize> = (0..STEPS).filter(peak).collect();
    let over = |n: usize| {
        let apart = |o: &usize| n.abs_diff(*o) as f64 / 2.0;
        let others = peaks.iter().filter(|o| apart(o) >= 1.5);
        let (sum, all) = others.fold((0.0, 0.0), |(sum, all), o| {
            let w = (-0.5 * (apart(o) / 12.0).powi(2)).exp();
            (sum + w * top[*o], all + w)
        });
        (all > 0.2).then(|| (n, top[n] - sum / all))
    };
    peaks.iter().filter_map(|n| over(*n)).collect()
}

/// The strongest pitch under the lowest note it names, in Hz, when that gets louder than all the notes
/// above it. It can be a low E or a kick drum, and those look too much alike to pick one.
pub fn under(audio: &Audio) -> Option<f64> {
    let all = levels(audio);
    let top = |l: &[f64; STEPS]| l.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let loud = percentile(&all.iter().map(top).collect::<Vec<_>>(), 0.9) - 20.0;
    let gets =
        |n: usize| percentile(&all.iter().filter(|l| top(l) > loud).map(|l| l[n]).collect::<Vec<_>>(), 0.97);
    let most = |from: usize, to: usize| {
        (from..to).map(|n| (n, gets(n))).max_by(|a, b| a.1.total_cmp(&b.1)).expect("there are steps")
    };
    let first = (0..STEPS).position(|n| hz(n) >= *NOTES.start()).expect("some are named");
    let (low, rest) = (most(0, first), most(first, STEPS));
    // The skirt of a G at 49 Hz reaches down there too, so it has to be a peak of its own.
    let peak = low.1 > gets(low.0 + 1);
    (peak && low.1 > rest.1 && low.1 > -60.0).then(|| hz(low.0))
}

/// The note that stands out most, or the one that does among those heard `within` a stretch, in
/// seconds. `None` when there's only one note, because then there's nothing to compare it with.
pub fn loudest(audio: &Audio, within: Option<(f64, f64)>) -> Option<Note> {
    let all = levels(audio);
    let top = |l: &[f64; STEPS]| l.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let loud = percentile(&all.iter().map(top).collect::<Vec<_>>(), 0.9) - 20.0;
    let playing: Vec<&[f64; STEPS]> = all.iter().filter(|l| top(l) > loud).collect();
    // How loud each one gets at all, and how loud it is while it's the loudest thing down there.
    // The first misses a note that others cover, and the second one that never leads.
    let gets = std::array::from_fn(|n| percentile(&playing.iter().map(|l| l[n]).collect::<Vec<_>>(), 0.97));
    let leads = std::array::from_fn(|n: usize| {
        let near = |l: &&&[f64; STEPS]| l[n.saturating_sub(1)..(n + 2).min(STEPS)].contains(&top(l));
        let when: Vec<f64> = playing.iter().filter(near).map(|l| l[n]).collect();
        if when.len() < 8 {
            -99.0
        } else {
            percentile(&when, 0.9)
        }
    });
    let gets = standing_out(&gets);
    let near = |n: usize| gets.iter().filter(|g| g.0.abs_diff(n) <= 1).min_by_key(|g| g.0.abs_diff(n));
    let leads: Vec<_> = standing_out(&leads)
        .iter()
        .map(|(n, over)| (*n, (over + near(*n).map_or(*over, |g| g.1)) / 2.0))
        .collect();
    let found = if leads.is_empty() { gets } else { leads };
    let frame = |t: f64| (((t * RATE as f64) as usize).saturating_sub(LOOK / 2) / HOP).min(all.len());
    let (from, to) = within.map_or((0, all.len()), |w| (frame(w.0), frame(w.1)));
    let there = |n: usize| all[from..to].iter().map(|l| l[n]).fold(f64::NEG_INFINITY, f64::max);
    let most = (0..STEPS).map(there).fold(f64::NEG_INFINITY, f64::max);
    let heard = |n: usize| within.is_none() || there(n) > most - 6.0;
    let (n, over_db) = found.into_iter().filter(|f| heard(f.0)).max_by(|a, b| a.1.total_cmp(&b.1))?;
    let at = (from..to).max_by(|a, b| all[*a][n].total_cmp(&all[*b][n]))?;
    Some(Note { hz: hz(n), over_db, at_seconds: (at * HOP + LOOK / 2) as f64 / RATE as f64 })
}
