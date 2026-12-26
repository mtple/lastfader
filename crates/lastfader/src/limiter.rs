//! A limiter for finished audio. It sees the whole song, so it adds no delay and never has to guess.
//!
//! Two steps, both invisible to the settings a musician talks about:
//! 1. Peaks more than `hide_db` over the limit are brought down with a quick, smooth gain change.
//! 2. What's left is reshaped. Out of every change that keeps the wave under the limit, it finds the
//!    one that puts the difference where the music itself covers it. The idea is perception-based
//!    clipping (Defraene, van Waterschoot, Ferreau, Diehl and Moonen, IEEE TASLP 2012), solved here
//!    over whole passages with ADMM.
use crate::audio::{db_to_gain, Audio};
use crate::recipe::Limiter;
use crate::resample::{both, channel};
use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::collections::VecDeque;
use std::f64::consts::TAU;
use std::sync::Arc;

type C = Complex<f32>;
type Pair = [Vec<f32>; 2];

/// FFT length at twice the working rate: about 11 ms, short enough not to smear a hit.
const SIZE: usize = 1024;
const HOP: usize = SIZE / 4;
const HALF: usize = SIZE / 2 + 1;
/// Half-Bark bands for working out what the music covers.
const COVER: usize = 50;
const ROUNDS: usize = 30;
const PULL: f32 = 0.3;
/// How strongly to favour covered places. 1 follows the cover exactly but settles slowly.
const FAVOUR: f32 = 0.7;
/// Leave a passage alone after this many frames and carry on in the next one.
const LONGEST: usize = SIZE * 512;

/// Limits to `limit_db`.
pub fn limit(audio: &Audio, l: &Limiter, limit_db: f64) -> Audio {
    let (gain, top) = (db_to_gain(l.drive_db) as f32, db_to_gain(limit_db) as f32);
    let (rate, high) = (audio.rate(), audio.rate() * 2);
    let mut out = audio.channels().map(|c| c.iter().map(|s| s * gain).collect::<Vec<f32>>());
    let mut fine = both(|c| channel(&out[c], rate, high));
    let drop = reduction(&fine, high, top, l);
    for c in &mut fine {
        c.iter_mut().zip(&drop).for_each(|(s, d)| *s *= turn_down(*d));
    }
    let change = reshape(&fine, high as f64, top);
    drop_and_add(&mut out, drop.iter().step_by(2), &both(|c| channel(&change[c], high, rate)));
    // Peaks between samples can still poke out by a few tenths of a dB. A brief dip covers those.
    let need = between_samples(&out, top);
    if need.iter().any(|n| *n > 0.0) {
        let dip = smooth(&need, rate, &Limiter { attack_ms: 1.0, release_ms: 10.0, ..l.clone() });
        for c in &mut out {
            c.iter_mut().zip(&dip).for_each(|(s, d)| *s *= turn_down(*d));
        }
    }
    Audio::from_channels(rate, &out).expect("limiting stays finite")
}

/// A rough version that clips instead of searching. It lands within a few hundredths of a dB of the
/// real loudness, in a fraction of the time.
pub fn draft(audio: &Audio, l: &Limiter, limit_db: f64) -> Audio {
    let (gain, top) = (db_to_gain(l.drive_db) as f32, db_to_gain(limit_db) as f32);
    let mut out = audio.channels().map(|c| c.iter().map(|s| s * gain).collect::<Vec<f32>>());
    let drop = reduction(&out, audio.rate(), top, l);
    for c in &mut out {
        c.iter_mut().zip(&drop).for_each(|(s, d)| *s = (*s * turn_down(*d)).clamp(-top, top));
    }
    Audio::from_channels(audio.rate(), &out).expect("limiting stays finite")
}

/// The gain change for peaks too far over the limit to reshape.
fn reduction(x: &Pair, rate: u32, top: f32, l: &Limiter) -> Vec<f32> {
    let start = top * db_to_gain(l.hide_db) as f32;
    let need: Vec<f32> = x[0].iter().zip(&x[1]).map(|(a, b)| over(a.abs().max(b.abs()), start)).collect();
    smooth(&need, rate, l)
}

fn drop_and_add<'a>(out: &mut Pair, drop: impl Iterator<Item = &'a f32> + Clone, change: &Pair) {
    for (c, change) in out.iter_mut().zip(change) {
        c.iter_mut().zip(drop.clone()).zip(change).for_each(|((s, d), e)| *s = *s * turn_down(*d) + e);
    }
}

/// How many dB `peak` is over `top`, or 0.
fn over(peak: f32, top: f32) -> f32 {
    if peak > top {
        20.0 * (peak / top).log10()
    } else {
        0.0
    }
}
fn turn_down(db: f32) -> f32 {
    if db > 0.0 {
        10f32.powf(-db / 20.0)
    } else {
        1.0
    }
}

/// The largest value within `reach` either way.
fn largest_nearby(a: &[f32], reach: usize) -> Vec<f32> {
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut next = 0;
    (0..a.len())
        .map(|i| {
            while next < a.len() && next <= i + reach {
                while queue.back().is_some_and(|b| a[*b] <= a[next]) {
                    queue.pop_back();
                }
                queue.push_back(next);
                next += 1;
            }
            while queue[0] + reach < i {
                queue.pop_front();
            }
            a[queue[0]]
        })
        .collect()
}

fn average_nearby(a: &mut [f32], reach: usize) {
    let mut sums = vec![0f64; a.len() + 1];
    for i in 0..a.len() {
        sums[i + 1] = sums[i] + a[i] as f64;
    }
    for i in 0..a.len() {
        let (from, to) = (i.saturating_sub(reach), (i + reach + 1).min(a.len()));
        a[i] = ((sums[to] - sums[from]) / (2 * reach + 1) as f64) as f32;
    }
}

/// A smooth reduction in dB that's never less than `need`.
fn smooth(need: &[f32], rate: u32, l: &Limiter) -> Vec<f32> {
    let reach = ((l.attack_ms * rate as f64 / 2000.0) as usize).max(2);
    // Holding each peak for the length of the averaging below is what guarantees full cover.
    let mut out = largest_nearby(need, reach);
    let fall = (-1000.0 / (l.release_ms * rate as f64)).exp() as f32;
    let mut now = 0f32;
    for v in &mut out {
        now = v.max(now * fall);
        if now < 1e-5 {
            now = 0.0;
        }
        *v = now;
    }
    average_nearby(&mut out, reach / 2);
    average_nearby(&mut out, reach - reach / 2);
    out
}

/// How far the wave between samples goes over `top`, for each sample next to it. Uses the same
/// filter as the peak meter, so both agree on what counts as over.
fn between_samples(x: &Pair, top: f32) -> Vec<f32> {
    const STEPS: usize = 4;
    const TAPS: usize = 12;
    let tap = |i: usize| {
        let whole = (STEPS * TAPS) as f64;
        let t = (i as f64 - whole / 2.0) * TAU / 2.0 / STEPS as f64;
        let window = 0.5 - 0.5 * (TAU * i as f64 / whole).cos();
        (window * if t == 0.0 { 1.0 } else { t.sin() / t }) as f32
    };
    let steps: [[f32; TAPS]; STEPS] = std::array::from_fn(|s| std::array::from_fn(|k| tap(s + STEPS * k)));
    let len = x[0].len();
    let mut need = vec![0f32; len];
    for c in x {
        // A file that starts or stops on a loud sample rings there too.
        let c: Vec<f32> = [&[0f32; TAPS][..], c, &[0f32; TAPS][..]].concat();
        // The filter's middle sits just before `at`.
        for (at, w) in c.windows(TAPS).enumerate() {
            let middle = at + TAPS / 2 - 1;
            // Only worth checking close to the limit.
            if c[middle].abs().max(c[middle + 1].abs()) < top * 0.6 {
                continue;
            }
            for s in &steps {
                let v: f32 = s.iter().zip(w.iter().rev()).map(|(a, b)| a * b).sum();
                let n = over(v.abs(), top);
                for i in [middle, middle + 1] {
                    if let Some(at) = i.checked_sub(TAPS).filter(|i| *i < len) {
                        need[at] = need[at].max(n);
                    }
                }
            }
        }
    }
    need
}

/// The change that keeps `x` under `top` and is hardest to hear.
fn reshape(x: &Pair, rate: f64, top: f32) -> Pair {
    let len = x[0].len();
    let pad = SIZE;
    // Group the peaks into passages. Neighbours are worked on in turn, so they can overlap safely.
    let mut passages: Vec<(usize, usize)> = Vec::new();
    for i in (0..len).filter(|i| x[0][*i].abs().max(x[1][*i].abs()) > top) {
        match passages.last_mut() {
            Some((first, last)) if i - *last <= 2 * pad && i - *first < LONGEST => *last = i,
            _ => passages.push((i, i)),
        }
    }
    let shaper = Shaper::new(rate);
    let mut change = [vec![0f32; len], vec![0f32; len]];
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    for turn in 0..2 {
        let work: Vec<(usize, Pair)> = (passages.iter().skip(turn).step_by(2))
            .map(|(first, last)| {
                let (from, to) = (first.saturating_sub(pad), (last + pad).min(len));
                (from, [0, 1].map(|c| (from..to).map(|i| x[c][i] + change[c][i]).collect()))
            })
            .collect();
        let done: Vec<(usize, Pair)> = std::thread::scope(|s| {
            let jobs: Vec<_> = (0..threads)
                .map(|t| {
                    let (shaper, work) = (&shaper, &work);
                    s.spawn(move || -> Vec<(usize, Pair)> {
                        work.iter()
                            .skip(t)
                            .step_by(threads)
                            .map(|(at, p)| (*at, shaper.passage(p, top)))
                            .collect()
                    })
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().expect("limiter thread")).collect()
        });
        for (from, part) in done {
            for c in 0..2 {
                change[c][from..].iter_mut().zip(&part[c]).for_each(|(a, b)| *a += b);
            }
        }
    }
    change
}

struct Shaper {
    forward: Arc<dyn Fft<f32>>,
    back: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    band: Vec<usize>,
    /// How much a sound in one band covers another: `spread[covered][by]`.
    spread: Vec<[f32; COVER]>,
    /// Bins from here up are over 20 kHz, where nothing may be added.
    high: usize,
}

impl Shaper {
    fn new(rate: f64) -> Self {
        let mut plan = FftPlanner::new();
        // Two passes of this window at 75% overlap add up to 1.
        let window = (0..SIZE).map(|i| (0.25 - 0.25 * (TAU * i as f64 / SIZE as f64).cos()).sqrt() as f32);
        let hz = |bin: usize| bin as f64 * rate / SIZE as f64;
        let bark = |f: f64| 13.0 * (0.00076 * f).atan() + 3.5 * (f / 7500.0).powi(2).atan();
        let band: Vec<usize> = (0..HALF).map(|k| ((bark(hz(k)) * 2.0) as usize).min(COVER - 1)).collect();
        let spread = (0..COVER)
            .map(|covered| {
                // Cover fades 10 dB per Bark going up and 27 dB going down, and sits 14 dB below the sound.
                let bins = band.iter().filter(|b| **b == covered).count().max(1) as f64;
                std::array::from_fn(|by| {
                    let bark = (covered as f64 - by as f64) / 2.0;
                    let fade = if bark >= 0.0 { -bark } else { 2.7 * bark };
                    (10f64.powf(fade - 1.4) / bins) as f32
                })
            })
            .collect();
        Self {
            forward: plan.plan_fft_forward(SIZE),
            back: plan.plan_fft_inverse(SIZE),
            window: window.collect(),
            band,
            spread,
            high: (20_000.0 / rate * SIZE as f64) as usize,
        }
    }

    /// Both channels in one transform: left as the real part, right as the imaginary part.
    fn transform(&self, x: &Pair, at: isize, buf: &mut [C], scratch: &mut [C]) {
        for (i, v) in buf.iter_mut().enumerate() {
            let j = (at + i as isize) as usize;
            // A negative position wraps around to a huge index, which is out of range too.
            *v = match (x[0].get(j), x[1].get(j)) {
                (Some(l), Some(r)) => C::new(*l, *r) * self.window[i],
                _ => C::default(),
            };
        }
        self.forward.process_with_scratch(buf, scratch);
    }

    /// Splits a shared transform back into left and right.
    fn split(buf: &[C], k: usize) -> [C; 2] {
        let (a, b) = (buf[k], buf[(SIZE - k) % SIZE].conj());
        let (sum, difference) = ((a + b) * 0.5, (a - b) * 0.5);
        [sum, C::new(difference.im, -difference.re)]
    }

    /// How freely each band may change in this frame, from 0 to 1, for left and right. The last
    /// value is for everything over 20 kHz.
    fn freedom(&self, buf: &[C]) -> [[f32; COVER + 1]; 2] {
        let mut energy = [[0f32; COVER]; 2];
        let mut most = [1e-12f32; 2];
        for k in 0..HALF {
            for (c, v) in Self::split(buf, k).iter().enumerate() {
                energy[c][self.band[k]] += v.norm_sqr();
                most[c] = most[c].max(v.norm_sqr());
            }
        }
        [0, 1].map(|c| {
            let mut weight = [0f32; COVER + 1];
            for (w, spread) in weight.iter_mut().zip(&self.spread) {
                let cover: f32 = spread.iter().zip(&energy[c]).map(|(s, e)| s * e).sum();
                *w = (cover + most[c] * 3e-8).powf(-FAVOUR);
            }
            // Scale by the typical weight, so loud and quiet frames settle equally fast.
            let bins = &self.band[..self.high];
            let typical = (bins.iter().map(|b| weight[*b].ln()).sum::<f32>() / bins.len() as f32).exp();
            weight[COVER] = bins.iter().fold(0f32, |m, b| m.max(weight[*b])) * 100.0;
            weight.map(|w| PULL / (w / typical + PULL))
        })
    }

    fn passage(&self, x: &Pair, top: f32) -> Pair {
        let len = x[0].len();
        let too_high: Vec<bool> = (0..len).map(|i| x[0][i].abs().max(x[1][i].abs()) > top).collect();
        let mut buf = vec![C::default(); SIZE];
        let room = self.forward.get_inplace_scratch_len().max(self.back.get_inplace_scratch_len());
        let mut scratch = vec![C::default(); room];
        // Only frames that touch a peak need to change.
        let mut frames = Vec::new();
        let mut at = HOP as isize - SIZE as isize;
        while at < len as isize {
            let (from, to) = (at.max(0) as usize, ((at + SIZE as isize) as usize).min(len));
            if too_high[from..to].contains(&true) {
                self.transform(x, at, &mut buf, &mut scratch);
                frames.push((at, self.freedom(&buf)));
            }
            at += HOP as isize;
        }
        let silence = || [vec![0f32; len], vec![0f32; len]];
        let fit = |c: usize, i: usize, change: f32| (x[c][i] + change).clamp(-top, top) - x[c][i];
        let mut change = [0, 1].map(|c| (0..len).map(|i| fit(c, i, 0.0)).collect::<Vec<f32>>());
        let mut debt = silence();
        for _ in 0..ROUNDS {
            // Move toward the change that's best covered, then back to one that fits.
            let wish =
                [0, 1].map(|c| change[c].iter().zip(&debt[c]).map(|(a, b)| a - b).collect::<Vec<f32>>());
            let mut covered = silence();
            for (at, free) in &frames {
                self.transform(&wish, *at, &mut buf, &mut scratch);
                for k in 0..HALF {
                    let b = if k >= self.high { COVER } else { self.band[k] };
                    let [l, r] = Self::split(&buf, k);
                    let (l, r) = (l * free[0][b], r * free[1][b]);
                    let turned = |v: C| C::new(-v.im, v.re);
                    buf[k] = l + turned(r);
                    if k > 0 && k < SIZE / 2 {
                        buf[SIZE - k] = l.conj() + turned(r.conj());
                    }
                }
                self.back.process_with_scratch(&mut buf, &mut scratch);
                for (i, v) in buf.iter().enumerate() {
                    let j = (at + i as isize) as usize;
                    if j < len {
                        let g = self.window[i] / SIZE as f32;
                        covered[0][j] += v.re * g;
                        covered[1][j] += v.im * g;
                    }
                }
            }
            for c in 0..2 {
                for i in 0..len {
                    let v = covered[c][i] + debt[c][i];
                    change[c][i] = fit(c, i, v);
                    debt[c][i] = v - change[c][i];
                }
            }
        }
        change
    }
}
