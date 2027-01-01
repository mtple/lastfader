//! Tells whether two files are the same mix with different processing, or different mixes,
//! and where one part of the sound moved on its own.
use crate::audio::Audio;
use crate::describe::{clock, percentile, Finding, BANDS, EDGES};
use rustfft::{num_complex::Complex, FftPlanner};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Relation {
    /// "same mix", "possibly a different mix", "different mix" or "not the same recording".
    pub verdict: String,
    pub meaning: String,
    /// How far parts of the sound moved on their own, on average. Mastering barely moves
    /// this, because it changes everything playing at a moment together.
    pub moved_db: f64,
    /// The same over stretches of seconds, which is how a part turned up or down shows.
    pub drifted_db: f64,
    /// How much later the second file starts. Negative when it starts earlier.
    pub starts_later_seconds: f64,
    /// Places where one part of the sound moved and the rest didn't.
    pub changes: Vec<Finding>,
}

/// Files can sit this far apart, such as after trimming the start.
const MAX_OFFSET_SECONDS: f64 = 10.0;

pub fn relate(a: &Audio, b: &Audio) -> Relation {
    let rate = a.rate() as f64;
    let mut out = Relation {
        verdict: "not the same recording".into(),
        meaning: "They don't line up. They may be different songs, takes or edits.".into(),
        moved_db: 0.0,
        drifted_db: 0.0,
        starts_later_seconds: 0.0,
        changes: vec![],
    };
    let Some(offset) = offset(a, b) else { return out };
    out.starts_later_seconds = offset as f64 / rate;
    let (a, b) = (skip(a, (-offset).max(0) as usize), skip(b, offset.max(0) as usize));
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let moved = Moved::new(a, b, rate);
    let r2 = |v: f64| (v * 100.0).round() / 100.0;
    (out.moved_db, out.drifted_db) = (r2(moved.average()), r2(moved.drift()));
    out.changes = moved.places();
    let (verdict, meaning) = if out.moved_db >= 0.5 || out.drifted_db >= 0.25 {
        (
            "different mix",
            "The balance between instruments differs. Mastering one can't make it match the other, because it can't move one instrument without the rest.",
        )
    } else if out.moved_db >= 0.2 || out.drifted_db >= 0.1 || !out.changes.is_empty() {
        (
            "possibly a different mix",
            "Part of the sound moves on its own. One instrument may have changed, or the mastering is very heavy.",
        )
    } else {
        (
            "same mix",
            "The differences look like mastering: EQ, level, compression or limiting. A small change to one instrument could still hide here.",
        )
    };
    (out.verdict, out.meaning) = (verdict.into(), meaning.into());
    out
}

fn skip(audio: &Audio, frames: usize) -> &[f32] {
    &audio.samples()[(frames * 2).min(audio.samples().len())..]
}

/// How far a line-up has to stand out from chance. Chance reaches about 5, and two mixes of
/// one recording reach hundreds.
const LINED_UP: f32 = 25.0;

/// Frames to skip at the start of `b` so it lines up with `a`, or None when nothing does.
fn offset(a: &Audio, b: &Audio) -> Option<isize> {
    let most = (MAX_OFFSET_SECONDS * a.rate() as f64) as usize;
    let frames = a.frames().max(b.frames()).min(a.rate() as usize * 90);
    let size = (frames + most).next_power_of_two();
    let mut plan = FftPlanner::<f32>::new();
    let mut spectrum = |x: &Audio| {
        let mono = x.samples().chunks_exact(2).take(frames).map(|s| Complex::new((s[0] + s[1]) / 2.0, 0.0));
        let mut v: Vec<Complex<f32>> = mono.collect();
        v.resize(size, Complex::default());
        plan.plan_fft_forward(size).process(&mut v);
        v
    };
    let (x, y) = (spectrum(a), spectrum(b));
    // Compare timing alone from 100 Hz to 8 kHz. Counting level too would let the kick
    // pull the match onto a different beat.
    let mut both: Vec<Complex<f32>> = x.iter().zip(&y).map(|(p, q)| p.conj() * q).collect();
    for (k, c) in both.iter_mut().enumerate() {
        let hz = k.min(size - k) as f64 * a.rate() as f64 / size as f64;
        let heard = (100.0..8000.0).contains(&hz);
        *c = if heard { *c / c.norm().max(1e-20) } else { Complex::default() };
    }
    plan.plan_fft_inverse(size).process(&mut both);
    let at = |lag: isize| both[lag.rem_euclid(size as isize) as usize].re;
    let most = most as isize;
    let best = (-most..=most).max_by(|p, q| at(*p).total_cmp(&at(*q)))?;
    let chance = ((-most..=most).map(|l| at(l).powi(2)).sum::<f32>() / (2 * most + 1) as f32).sqrt();
    (at(best) > chance * LINED_UP).then_some(best)
}

/// How much later the second file starts, in seconds, or `None` when nothing lines up.
pub fn starts_later(a: &Audio, b: &Audio) -> Option<f64> {
    offset(a, b).map(|frames| frames as f64 / a.rate() as f64)
}

/// How much of both files `in_step` looks at.
const LOOK_SECONDS: f64 = 10.0;
/// An encoder or an effect can shift a file this much.
const IN_STEP_SECONDS: f64 = 0.02;

/// Whether both files have the same music at the same time, around a moment. Levels don't count, so one
/// instrument can be louder. `None` when both are silent there.
pub fn in_step(a: &Audio, b: &Audio, seconds: f64) -> Option<bool> {
    let rate = a.rate() as f64;
    let most = (a.seconds() - LOOK_SECONDS).max(0.0);
    let from = (seconds - LOOK_SECONDS / 2.0).clamp(0.0, most);
    let [a, b] = [a, b].map(|x| x.slice((from * rate) as usize, (LOOK_SECONDS * rate) as usize));
    let silent = |x: &Audio| x.samples().iter().all(|s| s.abs() < 1e-4);
    if silent(&a) && silent(&b) {
        return None;
    }
    Some(starts_later(&a, &b).is_some_and(|s| s.abs() <= IN_STEP_SECONDS))
}

/// Edges of narrow ranges, in Hz.
const NARROW: [f64; 20] = [
    40.0, 60.0, 80.0, 110.0, 150.0, 200.0, 270.0, 360.0, 480.0, 640.0, 850.0, 1100.0, 1500.0, 2000.0, 2700.0,
    3600.0, 4800.0, 6400.0, 9000.0, 14_000.0,
];
const RANGES: usize = NARROW.len() - 1;
const PER_SECOND: usize = 20;
/// Seconds of smoothing when looking for places.
const SMOOTH: usize = 3;

/// How each narrow range changed at each moment, once everything mastering does alike is
/// taken out: one EQ for the whole song, and one level for each moment.
struct Moved {
    db: Vec<[f64; RANGES]>,
    /// How much each range matters to the ear at each moment. Each moment adds up to 1.
    weight: Vec<[f64; RANGES]>,
}

impl Moved {
    fn new(a: &[f32], b: &[f32], rate: f64) -> Self {
        let (a, b) = (energies(a, rate), energies(b, rate));
        let total = |e: &[f64; RANGES]| e.iter().sum::<f64>();
        let median = |x: &[[f64; RANGES]]| percentile(&x.iter().map(total).collect::<Vec<_>>(), 0.5);
        let loud = median(&a).max(1e-12);
        let gain = median(&b).max(1e-12) / loud;
        let floor = loud * 1e-5;
        let mut db = Vec::with_capacity(a.len());
        let mut weight: Vec<[f64; RANGES]> = Vec::with_capacity(a.len());
        let mut shared: Vec<[f64; RANGES]> = Vec::with_capacity(a.len());
        for (x, y) in a.iter().zip(&b) {
            let heard: [f64; RANGES] = std::array::from_fn(|i| x[i].max(y[i] / gain));
            let all = total(&heard);
            // The ear is less sensitive to lows, so energy alone would let them take over.
            let ear: [f64; RANGES] = std::array::from_fn(|i| {
                let audible = all > loud * 10f64.powf(-2.5) && heard[i] > all * 10f64.powf(-3.5);
                if audible {
                    heard[i] * (0.2 + 2.8 * i as f64 / (RANGES - 1) as f64)
                } else {
                    0.0
                }
            });
            let sum = total(&ear).max(1e-20);
            let w = ear.map(|e| (e / sum).sqrt());
            weight.push(w);
            shared.push(std::array::from_fn(|i| w[i] * (x[i].min(y[i] / gain) / heard[i].max(1e-20)).sqrt()));
            db.push(std::array::from_fn(|i| 10.0 * ((y[i] / gain + floor) / (x[i] + floor)).log10()));
        }
        for _ in 0..3 {
            for i in 0..RANGES {
                // Count moments by how much of this range both files have. A part that only
                // one of them has would otherwise pass for the whole song's EQ.
                let eq = weighted_median(db.iter().zip(&shared).map(|(d, w)| (d[i], w[i])));
                db.iter_mut().for_each(|d: &mut [f64; RANGES]| d[i] -= eq);
            }
            for (d, w) in db.iter_mut().zip(&weight) {
                let level = weighted_median(d.iter().copied().zip(w.iter().copied()));
                d.iter_mut().for_each(|v| *v -= level);
            }
        }
        Self { db, weight }
    }

    fn average(&self) -> f64 {
        mean(self.db.iter().flatten().map(|d| d.abs()).zip(self.weight.iter().flatten().copied()))
    }

    /// The change in each range around each step, and its weight.
    fn smoothed(&self, step: usize, span: usize) -> Vec<[(f64, f64); RANGES]> {
        let n = self.db.len();
        (0..n / step.max(1))
            .map(|t| {
                let middle = t * step + step / 2;
                let r = middle.saturating_sub(span / 2)..(middle + span.div_ceil(2)).min(n);
                std::array::from_fn(|i| {
                    let w: f64 = self.weight[r.clone()].iter().map(|w| w[i]).sum();
                    let d: f64 = r.clone().map(|k| self.db[k][i] * self.weight[k][i]).sum();
                    (if w > 0.0 { d / w } else { 0.0 }, w / r.len() as f64)
                })
            })
            .collect()
    }

    fn drift(&self) -> f64 {
        let span = SMOOTH * PER_SECOND;
        let s = self.smoothed(span, span);
        mean(s.iter().flatten().map(|(d, w)| (d.abs(), *w)))
    }

    /// Stretches where neighboring ranges move the same way, biggest first.
    fn places(&self) -> Vec<Finding> {
        let grid = self.smoothed(PER_SECOND, SMOOTH * PER_SECOND);
        let mut seen = vec![[false; RANGES]; grid.len()];
        let mut found = Vec::new();
        for sign in [1.0, -1.0] {
            let on = |t: usize, i: usize| grid[t][i].0 * sign >= 0.6 && grid[t][i].1 >= 0.03;
            for t in 0..grid.len() {
                for i in 0..RANGES {
                    if seen[t][i] || !on(t, i) {
                        continue;
                    }
                    let mut todo = vec![(t, i)];
                    let mut cells = Vec::new();
                    seen[t][i] = true;
                    while let Some((t, i)) = todo.pop() {
                        cells.push((t, i));
                        let near = (t.saturating_sub(2)..(t + 3).min(grid.len()))
                            .flat_map(|u| (i.saturating_sub(1)..(i + 2).min(RANGES)).map(move |j| (u, j)));
                        for (u, j) in near {
                            if !seen[u][j] && on(u, j) {
                                seen[u][j] = true;
                                todo.push((u, j));
                            }
                        }
                    }
                    found.extend(self.place(&grid, &cells, sign));
                }
            }
        }
        found.sort_by(|x: &(f64, Finding), y| y.0.total_cmp(&x.0));
        found.into_iter().take(4).map(|f| f.1).collect()
    }

    fn place(
        &self,
        grid: &[[(f64, f64); RANGES]],
        cells: &[(usize, usize)],
        sign: f64,
    ) -> Option<(f64, Finding)> {
        let (start, end) = (cells.iter().map(|c| c.0).min()?, cells.iter().map(|c| c.0).max()? + 1);
        let most = cells.iter().map(|c| grid[c.0][c.1].0 * sign).fold(0.0, f64::max);
        let size: f64 = cells.iter().map(|c| grid[c.0][c.1].0 * sign * grid[c.0][c.1].1).sum();
        if end - start < 4 || most < 1.0 || size < 0.8 {
            return None;
        }
        // Name the ranges that carry most of the change.
        let mut carried = [0.0; RANGES];
        cells.iter().for_each(|c| carried[c.1] += grid[c.0][c.1].0 * sign * grid[c.0][c.1].1);
        let peak = carried.iter().copied().fold(0.0, f64::max);
        let main: Vec<usize> = (0..RANGES).filter(|i| carried[*i] >= peak * 0.4).collect();
        let (low, high) = (NARROW[*main.first()?], NARROW[*main.last()? + 1]);
        let names: Vec<&str> = (0..BANDS.len())
            .filter(|b| {
                let from = if *b == 0 { 0.0 } else { EDGES[*b - 1] };
                let to = EDGES.get(*b).copied().unwrap_or(f64::MAX);
                main.iter().any(|i| {
                    let center = (NARROW[*i] * NARROW[*i + 1]).sqrt();
                    (from..to).contains(&center)
                })
            })
            .map(|b| BANDS[b])
            .collect();
        let hint = match (low, high) {
            (_, h) if h <= 270.0 => " Kicks and basses sit there.",
            (l, h) if h > 1100.0 && l < 4800.0 => " Voices, snares and lead guitars cut through there.",
            _ => "",
        };
        let whole = end - start + 2 >= grid.len();
        let place = if whole {
            "For most of the song".to_string()
        } else {
            format!("From {} to {}", clock(start as f64), clock(end as f64))
        };
        let text = format!(
            "{place}, part of the {} gets {} on its own, by up to {most:.1} dB.{hint}",
            names.join(" and "),
            if sign > 0.0 { "louder" } else { "quieter" },
        );
        Some((size, Finding::new("place", most * sign, text).on(&names).between(start as f64, end as f64)))
    }
}

fn mean(values: impl Iterator<Item = (f64, f64)>) -> f64 {
    let (sum, weight) = values.fold((0.0, 0.0), |(s, t), (v, w)| (s + v * w, t + w));
    if weight > 0.0 {
        sum / weight
    } else {
        0.0
    }
}

fn weighted_median(values: impl Iterator<Item = (f64, f64)>) -> f64 {
    let mut v: Vec<(f64, f64)> = values.filter(|(_, w)| *w > 0.0).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = v.iter().map(|x| x.1).sum::<f64>() / 2.0;
    let mut sum = 0.0;
    v.iter()
        .find(|x| {
            sum += x.1;
            sum >= half
        })
        .map_or(0.0, |x| x.0)
}

/// Energy in each narrow range, smoothed over a fifth of a second.
fn energies(samples: &[f32], rate: f64) -> Vec<[f64; RANGES]> {
    let size = ((rate / 11.0) as usize).next_power_of_two();
    let hop = rate as usize / PER_SECOND;
    let fft = FftPlanner::<f32>::new().plan_fft_forward(size);
    let shape: Vec<f32> =
        (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos()).collect();
    let mut bins = vec![usize::MAX; size];
    for (k, bin) in bins.iter_mut().enumerate() {
        let hz = k.min(size - k) as f64 * rate / size as f64;
        if let Some(i) = (0..RANGES).find(|i| (NARROW[*i]..NARROW[*i + 1]).contains(&hz)) {
            *bin = i;
        }
    }
    let count = (samples.len() / 2).saturating_sub(size) / hop + 1;
    let mut buffer = vec![Complex::default(); size];
    let mut work = vec![Complex::default(); fft.get_inplace_scratch_len()];
    let raw: Vec<[f64; RANGES]> = (0..count)
        .map(|t| {
            // Left and right as one complex signal: both halves of the result together hold
            // the energy of both sides.
            buffer.fill(Complex::default());
            for ((c, s), w) in buffer.iter_mut().zip(samples[t * hop * 2..].chunks_exact(2)).zip(&shape) {
                *c = Complex::new(s[0] * w, s[1] * w);
            }
            fft.process_with_scratch(&mut buffer, &mut work);
            let mut e = [0.0; RANGES];
            for (c, bin) in buffer.iter().zip(&bins) {
                if let Some(e) = e.get_mut(*bin) {
                    *e += c.norm_sqr() as f64;
                }
            }
            e
        })
        .collect();
    (0..count)
        .map(|t| {
            let r = &raw[t.saturating_sub(1)..(t + 3).min(count)];
            std::array::from_fn(|i| r.iter().map(|e| e[i]).sum::<f64>() / r.len() as f64)
        })
        .collect()
}

/// Notes about how a file ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ending {
    pub silence_seconds: f64,
    /// Level of the last 10 ms, when the sound is still going as the file stops.
    pub cut_off_at_db: Option<f64>,
}

pub fn ending(audio: &Audio) -> Ending {
    let step = audio.rate() as usize / 100 * 2;
    let peak = |w: &[f32]| w.iter().fold(0f32, |m, s| m.max(s.abs()));
    let quiet = audio.samples().rchunks(step).take_while(|w| peak(w) < 0.0003).count();
    let last = peak(audio.samples().rchunks(step).next().unwrap_or(&[]));
    Ending {
        silence_seconds: quiet as f64 / 100.0,
        cut_off_at_db: (last > 0.001).then(|| crate::audio::gain_to_db(last as f64)),
    }
}
