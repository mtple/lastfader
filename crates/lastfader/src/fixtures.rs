//! Synthetic test audio. Useful for checking the software, never as listening evidence.
use crate::audio::{Audio, Rng};
use std::f64::consts::TAU;

/// A 100-second stereo "song" with quiet and loud sections, drums, bass, chords and ambience.
pub fn song(rate: u32, seed: u64) -> Audio {
    let sr = rate as f64;
    let mut rng = Rng::new(seed);
    let sections = [(20.0, 0.45), (30.0, 1.0), (20.0, 0.5), (30.0, 0.95)];
    let total: f64 = sections.iter().map(|s| s.0).sum();
    let frames = (total * sr) as usize;
    let mut out = vec![0f64; frames * 2];
    let chords = [[220.0, 277.2, 329.6], [196.0, 246.9, 293.7], [174.6, 220.0, 261.6], [196.0, 246.9, 329.6]];
    let mut t0 = 0.0;
    for (len, level) in sections {
        let bright = level > 0.8;
        for beat in 0..(len / 0.5) as usize {
            let at = ((t0 + beat as f64 * 0.5) * sr) as usize;
            for i in 0..(0.42 * sr) as usize {
                let u = i as f64 / sr;
                let v = if beat % 2 == 0 {
                    0.8 * (TAU * (48.0 * u + 3.0 * (1.0 - (-30.0 * u).exp()))).sin() * (-9.0 * u).exp()
                } else {
                    let n = rng.unit() * 2.0 - 1.0;
                    0.45 * n * (-22.0 * u).exp() + 0.35 * (TAU * 190.0 * u).sin() * (-18.0 * u).exp()
                };
                out[(at + i) * 2] += v * level;
                out[(at + i) * 2 + 1] += v * level;
            }
        }
        let start = (t0 * sr) as usize;
        for i in 0..(len * sr) as usize {
            let u = i as f64 / sr;
            let c = &chords[(u / 2.0) as usize % 4];
            let swell = (u % 2.0 / 0.03).min(1.0) * ((2.0 - u % 2.0) / 0.03).min(1.0);
            let bass = 0.16 * (TAU * c[0] / 2.0 * u).sin();
            let (mut l, mut r) = (bass, bass);
            for (k, f) in c.iter().enumerate() {
                for h in 1..=(if bright { 8 } else { 3 }) {
                    let a = 0.05 / h as f64;
                    l += a * (TAU * f * h as f64 * 1.001 * u + k as f64).sin();
                    r += a * (TAU * f * h as f64 * 0.999 * u + 2.0 * k as f64).sin();
                }
            }
            l += 0.004 * (rng.unit() - 0.5);
            r += 0.004 * (rng.unit() - 0.5);
            out[(start + i) * 2] += l * swell * level;
            out[(start + i) * 2 + 1] += r * swell * level;
        }
        t0 += len;
    }
    let peak = out.iter().fold(0f64, |m, v| m.max(v.abs()));
    let g = 10f64.powf(-6.0 / 20.0) / peak;
    Audio::new(rate, out.iter().map(|v| (v * g) as f32).collect()).expect("finite")
}

/// A steady tone for checking gain reduction against theory.
pub fn tone(rate: u32, hz: f64, peak_db: f64, seconds: f64) -> Audio {
    let g = 10f64.powf(peak_db / 20.0);
    let n = (seconds * rate as f64) as usize;
    let s = (0..n)
        .flat_map(|i| {
            let v = (g * (TAU * hz * i as f64 / rate as f64).sin()) as f32;
            [v, v]
        })
        .collect();
    Audio::new(rate, s).expect("finite")
}
