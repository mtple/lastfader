//! Finds deep bass that hardly any finished song has, and the low cut that would bring it back to
//! where they are. It can be rumble or a note they want, so this only finds it. They decide.
use crate::audio::Audio;
use crate::dsp::{filtered, low_cut};
use crate::error::Result;
use crate::meter::loudness;
use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::TAU;

/// Below this is felt more than heard, and most speakers can't play it.
pub const DEEP_HZ: f64 = 35.0;
/// The most any of 65 finished songs has down there, against its loudness.
pub const MOST_DB: f64 = -12.5;
/// Where the cut can sit, in Hz. Any higher and it would take the bass line too.
const FROM_HZ: u32 = 20;
const TO_HZ: u32 = 50;

/// The level under `DEEP_HZ` against the song's loudness, in dB. `None` for silence.
pub fn deep_bass(audio: &Audio) -> Result<Option<f64>> {
    let power = lowest(audio);
    Ok(loudness(audio)?.map(|l| db(&power, |_| 0.0) - l))
}

/// The frequency of a low cut that leaves no more deep bass than finished songs have, if this one
/// has too much.
pub fn cut_for(audio: &Audio) -> Result<Option<f64>> {
    let power = lowest(audio);
    let Some(mut level) = loudness(audio)? else { return Ok(None) };
    if db(&power, |_| 0.0) - level <= MOST_DB {
        return Ok(None);
    }
    let mut hz = FROM_HZ;
    // The cut takes some of the loudness with it, so what's left has to be judged again.
    for _ in 0..3 {
        let left = |hz: u32| {
            let cut = low_cut(hz as f64, audio.rate());
            db(&power, |at| cut.iter().map(|f| f.gain_db(at, audio.rate())).sum())
        };
        hz = (hz..TO_HZ).find(|hz| left(*hz) - level <= MOST_DB).unwrap_or(TO_HZ);
        level = loudness(&filtered(audio, &low_cut(hz as f64, audio.rate())))?.unwrap_or(level);
    }
    Ok(Some(hz as f64))
}

/// Average power at each frequency from 15 Hz to `DEEP_HZ`.
fn lowest(audio: &Audio) -> Vec<(f64, f64)> {
    let size = (audio.rate() as usize / 2).next_power_of_two();
    let fft = FftPlanner::new().plan_fft_forward(size);
    let window: Vec<f64> = (0..size).map(|i| 0.5 - 0.5 * (TAU * i as f64 / size as f64).cos()).collect();
    let mut buf = vec![Complex::default(); size];
    let mut scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
    let step = audio.rate() as f64 / size as f64;
    let inside: Vec<usize> =
        (1..size / 2).filter(|k| (15.0..DEEP_HZ).contains(&(*k as f64 * step))).collect();
    let mut power = vec![0f64; inside.len()];
    let mut blocks = 0;
    for from in (0..audio.frames()).step_by(size / 2) {
        // Left and right travel as one complex signal.
        let mut frames = audio.samples()[from * 2..].chunks_exact(2);
        for (v, w) in buf.iter_mut().zip(&window) {
            *v = frames.next().map_or(Complex::default(), |s| Complex::new(s[0] as f64, s[1] as f64) * w);
        }
        fft.process_with_scratch(&mut buf, &mut scratch);
        for (p, k) in power.iter_mut().zip(&inside) {
            *p += buf[*k].norm_sqr() + buf[size - k].norm_sqr();
        }
        blocks += 1;
    }
    let scale = 1.0 / (blocks.max(1) as f64 * size as f64 * window.iter().map(|w| w * w).sum::<f64>());
    inside.iter().zip(power).map(|(k, p)| (*k as f64 * step, p * scale)).collect()
}

fn db(power: &[(f64, f64)], gain_db: impl Fn(f64) -> f64) -> f64 {
    let sum: f64 = power.iter().map(|(hz, p)| p * 10f64.powf(gain_db(*hz) / 10.0)).sum();
    10.0 * sum.max(1e-14).log10()
}
