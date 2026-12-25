//! Changes the sample rate with a long windowed-sinc filter: flat to 20 kHz, about 100 dB down past the edge.
use crate::audio::Audio;
use crate::error::Result;
use std::f64::consts::PI;

/// Zero crossings on each side of the filter, counted at the lower rate.
const REACH: usize = 96;
/// Where the filter is halfway down, as a share of the lower rate's limit.
const EDGE: f64 = 0.965;

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..50 {
        term *= (x / 2.0 / k as f64).powi(2);
        sum += term;
    }
    sum
}

/// A Kaiser-windowed sinc, `t` zero crossings from the centre.
fn tap(t: f64, reach: f64, edge: f64) -> f64 {
    let r = t / reach;
    if r.abs() >= 1.0 {
        return 0.0;
    }
    let window = bessel(10.0 * (1.0 - r * r).sqrt()) / bessel(10.0);
    let x = PI * t * edge;
    window * if x == 0.0 { 1.0 } else { x.sin() / x }
}

/// One channel from `from` Hz to `to` Hz.
pub(crate) fn channel(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let (mut a, mut b) = (from, to);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    // Output frame i sits at i * down / up in the input.
    let (up, down) = ((to / a) as usize, (from / a) as usize);
    let slower = (to as f64 / from as f64).min(1.0);
    let half = (REACH as f64 / slower).ceil() as usize;
    let phases: Vec<Vec<f32>> = (0..up)
        .map(|p| {
            let at = |k: usize| (k as f64 - (half - 1) as f64 - p as f64 / up as f64) * slower;
            let taps: Vec<f64> = (0..2 * half).map(|k| tap(at(k), REACH as f64, EDGE)).collect();
            let sum: f64 = taps.iter().sum();
            taps.iter().map(|v| (v / sum) as f32).collect()
        })
        .collect();
    let mut padded = vec![0f32; half - 1];
    padded.extend_from_slice(x);
    padded.resize(padded.len() + half + 1, 0.0);
    let frames = (x.len() as f64 * to as f64 / from as f64).round() as usize;
    (0..frames)
        .map(|i| {
            let (whole, phase) = (i * down / up, i * down % up);
            let start = whole.min(x.len());
            dot(&phases[phase], &padded[start..start + 2 * half])
        })
        .collect()
}

/// Summed in lanes so the compiler can vectorize it.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0f32; 16];
    for (x, y) in a.chunks_exact(16).zip(b.chunks_exact(16)) {
        for i in 0..16 {
            lanes[i] += x[i] * y[i];
        }
    }
    let done = a.len() / 16 * 16;
    lanes.iter().sum::<f32>() + a[done..].iter().zip(&b[done..]).map(|(x, y)| x * y).sum::<f32>()
}

pub fn resample(audio: &Audio, rate: u32) -> Result<Audio> {
    let c = audio.channels();
    Audio::from_channels(rate, &both(|i| channel(&c[i], audio.rate(), rate)))
}

/// Works on the two channels at the same time.
pub(crate) fn both<T: Send>(work: impl Fn(usize) -> T + Sync) -> [T; 2] {
    std::thread::scope(|s| {
        let right = s.spawn(|| work(1));
        [work(0), right.join().expect("channel thread")]
    })
}
