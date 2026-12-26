//! Turns down only the moments when part of the upper range jumps out, and leaves the rest alone.
//! It's the difference between a smoother song and a darker one.
use crate::audio::Audio;
use crate::describe::percentile;
use crate::recipe::Tame;
use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::TAU;

type C = Complex<f32>;
const SIZE: usize = 1024;
const HOP: usize = SIZE / 4;
const HALF: usize = SIZE / 2 + 1;
/// Middles of the ranges it watches, a third of an octave apart: from hard guitars and voices to S sounds.
pub const RANGES: [f64; 9] = [2000.0, 2520.0, 3175.0, 4000.0, 5040.0, 6350.0, 8000.0, 10080.0, 12700.0];

/// How loud each range is, and all of the sound, one frame at a time. In dB.
type Levels<const N: usize> = Vec<([f64; N], f64)>;

fn window() -> Vec<f32> {
    (0..SIZE).map(|i| (0.25 - 0.25 * (TAU * i as f64 / SIZE as f64).cos()).sqrt() as f32).collect()
}

/// How much each range owns each bin. Neighbours cross over smoothly.
fn shares(mids: &[f64], rate: f64) -> Vec<Vec<f32>> {
    mids.iter()
        .map(|mid| {
            (0..HALF)
                .map(|k| {
                    let octaves = (k as f64 * rate / SIZE as f64 / mid).max(1e-6).log2() * 3.0;
                    if octaves.abs() < 1.0 {
                        (0.5 + 0.5 * (TAU / 2.0 * octaves).cos()) as f32
                    } else {
                        0.0
                    }
                })
                .collect()
        })
        .collect()
}

fn frames(audio: &Audio) -> usize {
    (audio.frames() + SIZE).div_ceil(HOP)
}

/// Left travels as the real part and right as the imaginary part, and both get the same gain.
fn load(audio: &Audio, window: &[f32], f: usize, buf: &mut [C]) {
    let x = audio.samples();
    for (i, v) in buf.iter_mut().enumerate() {
        let j = (f * HOP + i).wrapping_sub(SIZE - HOP);
        *v = match (x.get(j.wrapping_mul(2)), x.get(j.wrapping_mul(2).wrapping_add(1))) {
            (Some(l), Some(r)) if j < audio.frames() => C::new(*l, *r) * window[i],
            _ => C::default(),
        };
    }
}

fn listen<const N: usize>(audio: &Audio, mids: &[f64; N]) -> Levels<N> {
    let forward = FftPlanner::new().plan_fft_forward(SIZE);
    let (window, share) = (window(), shares(mids, audio.rate() as f64));
    let mut buf = vec![C::default(); SIZE];
    (0..frames(audio))
        .map(|f| {
            load(audio, &window, f, &mut buf);
            forward.process(&mut buf);
            let energy = |k: usize| buf[k].norm_sqr() + buf[(SIZE - k) % SIZE].norm_sqr();
            let db = |e: f32| 10.0 * (e as f64 + 1e-9).log10();
            let ranges = std::array::from_fn(|r| {
                db(share[r].iter().enumerate().map(|(k, s)| if *s > 0.0 { s * energy(k) } else { 0.0 }).sum())
            });
            (ranges, db((1..HALF).map(energy).sum()))
        })
        .collect()
}

/// The frames that hold music, not gaps or a fade.
fn playing<const N: usize>(levels: &Levels<N>) -> Vec<&([f64; N], f64)> {
    let loud = percentile(&levels.iter().map(|l| l.1).collect::<Vec<_>>(), 0.95);
    levels.iter().filter(|l| l.1 > loud - 20.0).collect()
}

type Cuts = Vec<[f64; RANGES.len()]>;

/// The older way: every range alike, whatever goes over its usual loud level.
fn over_usual(levels: &Levels<{ RANGES.len() }>, rate: f64, t: &Tame) -> Cuts {
    // What's normal for each range, from the parts of the song that are playing. That's how loud it
    // gets when it's loud, so a steady hi-hat counts as normal and an extra-loud crash doesn't.
    const NORMAL: f64 = 0.8;
    let playing = playing(levels);
    let usual: [f64; RANGES.len()] =
        std::array::from_fn(|r| percentile(&playing.iter().map(|l| l.0[r]).collect::<Vec<_>>(), NORMAL));
    let share_of: [f64; RANGES.len()] = std::array::from_fn(|r| {
        percentile(&playing.iter().map(|l| l.0[r] - l.1).collect::<Vec<_>>(), NORMAL)
    });
    // A range sticks out when it's well over its own usual level and over its usual share of the sound.
    let want = |l: &([f64; RANGES.len()], f64), r: usize| {
        let over = (l.0[r] - usual[r]).min(l.0[r] - l.1 - share_of[r]) - t.margin_db;
        (over.max(0.0) * 0.6).min(t.max_cut_db)
    };
    let ease = (-(HOP as f64) / (0.05 * rate)).exp();
    let mut now = [0f64; RANGES.len()];
    levels
        .iter()
        .map(|l| {
            let wanted: [f64; RANGES.len()] = std::array::from_fn(|r| want(l, r));
            for r in 0..RANGES.len() {
                now[r] = wanted[r].max(now[r] * ease);
            }
            // Share a cut with the neighbours, so it never becomes a narrow hole.
            std::array::from_fn(|r| {
                let near = [r.checked_sub(1), Some(r + 1).filter(|n| *n < RANGES.len())];
                now[r].max(near.iter().flatten().map(|n| now[*n] * 0.5).fold(0.0, f64::max))
            })
        })
        .collect()
}

/// The newer way: a range gives up a share of whatever goes over the level it only passes a tenth
/// of the time. It's heard together with its neighbours, because a hit is wider than one range.
fn over_loudest(levels: &Levels<{ RANGES.len() }>, t: &Tame) -> Cuts {
    let together = |l: &[f64; RANGES.len()]| -> [f64; RANGES.len()] {
        let e = l.map(|v| 10f64.powf(v / 10.0));
        std::array::from_fn(|r| {
            10.0 * e[r.saturating_sub(1)..(r + 2).min(RANGES.len())].iter().sum::<f64>().log10()
        })
    };
    let heard: Vec<_> = playing(levels).iter().map(|l| together(&l.0)).collect();
    let usual: [f64; RANGES.len()] =
        std::array::from_fn(|r| percentile(&heard.iter().map(|l| l[r]).collect::<Vec<_>>(), 0.9));
    levels
        .iter()
        .map(|l| {
            let now = together(&l.0);
            std::array::from_fn(|r| {
                ((now[r] - usual[r] - t.margin_db).max(0.0) * t.ranges[r]).min(t.max_cut_db)
            })
        })
        .collect()
}

/// How much each range should take part, from 0 to 1. The ear is most easily hurt around 4 kHz, so
/// that's where it starts. Then the song decides: a range counts for more when it grows more than
/// its neighbours at its loudest, compared with finished records.
pub fn who_jumps(audio: &Audio) -> Vec<f64> {
    const EAR: [f64; RANGES.len()] = [0.25, 0.55, 0.85, 1.0, 0.85, 0.55, 0.25, 0.1, 0.02];
    // How much more each range usually grows, in dB, and how far records differ: the middle of 195
    // finished recordings, and their spread around it.
    const USUAL: [f64; RANGES.len()] = [2.0, 2.0, 1.2, 1.0, 1.2, 1.3, 0.9, 1.3, 1.4];
    const SPREAD: [f64; RANGES.len()] = [2.0, 2.0, 1.5, 1.3, 1.4, 1.6, 1.2, 2.1, 2.3];
    // Two more ranges below, so the lowest ones have neighbours too.
    const BELOW: usize = 2;
    let mids: [f64; RANGES.len() + BELOW] =
        std::array::from_fn(|i| if i < BELOW { [1260.0, 1587.0][i] } else { RANGES[i - BELOW] });
    let levels = listen(audio, &mids);
    let playing = playing(&levels);
    let part: [f64; RANGES.len()] = std::array::from_fn(|r| {
        let at = r + BELOW;
        let own: Vec<f64> = playing.iter().map(|l| l.0[at]).collect();
        // How far it stands over the ranges two steps away, when its level is within `span`.
        let over = |from: f64, to: f64| {
            let (from, to) = (percentile(&own, from), percentile(&own, to));
            let stands: Vec<f64> = (playing.iter().map(|l| &l.0))
                .filter(|l| l[at] >= from && l[at] <= to)
                .map(|l| l[at] - l.get(at + 2).map_or(l[at - 2], |above| (l[at - 2] + above) / 2.0))
                .collect();
            percentile(&stands, 0.5)
        };
        let grows = over(0.85, 1.0) - over(0.5, 0.75);
        EAR[r] * ((grows - USUAL[r]) / SPREAD[r]).clamp(-2.0, 2.0).exp()
    });
    let most = part.iter().copied().fold(1e-9, f64::max);
    // Neighbours take part too, so it never becomes a narrow hole.
    (0..part.len())
        .map(|r| {
            let near = part[r.saturating_sub(1)..(r + 2).min(part.len())].iter().copied().fold(0.0, f64::max);
            part[r].max(near / 2.0) / most
        })
        .collect()
}

pub fn tame(audio: &Audio, t: &Tame) -> Audio {
    let rate = audio.rate() as f64;
    let levels = listen(audio, &RANGES);
    let cuts = if t.ranges.is_empty() { over_usual(&levels, rate, t) } else { over_loudest(&levels, t) };
    let mut plan = FftPlanner::new();
    let (forward, back) = (plan.plan_fft_forward(SIZE), plan.plan_fft_inverse(SIZE));
    let (window, share, frames) = (window(), shares(&RANGES, rate), frames(audio));
    let x = audio.samples();
    let mut buf = vec![C::default(); SIZE];
    let mut out = vec![0f32; x.len()];
    for f in 0..frames {
        // Start a cut one frame early, so it's in place when the hit arrives.
        let cut: [f64; RANGES.len()] =
            std::array::from_fn(|r| cuts[f][r].max(cuts[(f + 1).min(frames - 1)][r]));
        if cut.iter().all(|c| *c < 0.01) {
            continue;
        }
        load(audio, &window, f, &mut buf);
        forward.process(&mut buf);
        for k in 0..HALF {
            let db: f64 = (0..RANGES.len()).map(|r| cut[r] * share[r][k] as f64).sum();
            let change = 10f64.powf(-db / 20.0) as f32 - 1.0;
            buf[k] *= change;
            if k > 0 && k < SIZE / 2 {
                buf[SIZE - k] *= change;
            }
        }
        back.process(&mut buf);
        for (i, v) in buf.iter().enumerate() {
            let j = (f * HOP + i).wrapping_sub(SIZE - HOP);
            if j < audio.frames() {
                let g = window[i] / SIZE as f32;
                out[2 * j] += v.re * g;
                out[2 * j + 1] += v.im * g;
            }
        }
    }
    // Only the change went through the transform, so untouched moments stay bit for bit the same.
    out.iter_mut().zip(x).for_each(|(o, s)| *o += s);
    Audio::new(audio.rate(), out).expect("cuts stay finite")
}
