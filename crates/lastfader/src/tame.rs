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
/// Middles of the ranges it watches, a third of an octave apart: from hard guitars and voices to S sounds.
const RANGES: [f64; 9] = [2000.0, 2520.0, 3175.0, 4000.0, 5040.0, 6350.0, 8000.0, 10080.0, 12700.0];

pub fn tame(audio: &Audio, t: &Tame) -> Audio {
    let rate = audio.rate() as f64;
    let mut plan = FftPlanner::new();
    let (forward, back) = (plan.plan_fft_forward(SIZE), plan.plan_fft_inverse(SIZE));
    let window: Vec<f32> =
        (0..SIZE).map(|i| (0.25 - 0.25 * (TAU * i as f64 / SIZE as f64).cos()).sqrt() as f32).collect();
    // How much each range owns each bin. Neighbours cross over smoothly.
    let half = SIZE / 2 + 1;
    let share: Vec<Vec<f32>> = RANGES
        .iter()
        .map(|mid| {
            (0..half)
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
        .collect();
    let x = audio.samples();
    let frames = (audio.frames() + SIZE).div_ceil(HOP);
    // Left travels as the real part and right as the imaginary part, and both get the same gain.
    let load = |f: usize, buf: &mut [C]| {
        for (i, v) in buf.iter_mut().enumerate() {
            let j = (f * HOP + i).wrapping_sub(SIZE - HOP);
            *v = match (x.get(j.wrapping_mul(2)), x.get(j.wrapping_mul(2).wrapping_add(1))) {
                (Some(l), Some(r)) if j < audio.frames() => C::new(*l, *r) * window[i],
                _ => C::default(),
            };
        }
    };
    let mut buf = vec![C::default(); SIZE];
    let levels: Vec<([f64; RANGES.len()], f64)> = (0..frames)
        .map(|f| {
            load(f, &mut buf);
            forward.process(&mut buf);
            let energy = |k: usize| buf[k].norm_sqr() + buf[(SIZE - k) % SIZE].norm_sqr();
            let db = |e: f32| 10.0 * (e as f64 + 1e-9).log10();
            let ranges = std::array::from_fn(|r| {
                db(share[r].iter().enumerate().map(|(k, s)| if *s > 0.0 { s * energy(k) } else { 0.0 }).sum())
            });
            (ranges, db((1..half).map(energy).sum()))
        })
        .collect();
    let loud = percentile(&levels.iter().map(|l| l.1).collect::<Vec<_>>(), 0.95);
    // What's normal for each range, from the parts of the song that are playing. That's how loud it
    // gets when it's loud, so a steady hi-hat counts as normal and an extra-loud crash doesn't.
    const NORMAL: f64 = 0.8;
    let playing: Vec<&([f64; RANGES.len()], f64)> = levels.iter().filter(|l| l.1 > loud - 20.0).collect();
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
    let cuts: Vec<[f64; RANGES.len()]> = levels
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
        .collect();
    let mut out = vec![0f32; x.len()];
    for f in 0..frames {
        // Start a cut one frame early, so it's in place when the hit arrives.
        let cut: [f64; RANGES.len()] =
            std::array::from_fn(|r| cuts[f][r].max(cuts[(f + 1).min(frames - 1)][r]));
        if cut.iter().all(|c| *c < 0.01) {
            continue;
        }
        load(f, &mut buf);
        forward.process(&mut buf);
        for k in 0..half {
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
