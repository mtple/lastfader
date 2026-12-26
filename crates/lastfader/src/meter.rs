use crate::audio::Audio;
use crate::error::{Error, Result};
use ebur128::{EbuR128, Mode};
use serde::{Deserialize, Serialize};

pub const METER: &str = "ebur128 crate 0.1 (EBU R128 loudness, interpolated true peak)";

/// Readings for a whole file. `None` means the reading is undefined, such as silence.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Measurement {
    pub integrated_lufs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    pub sample_peak_dbfs: Option<f64>,
    pub crest_db: Option<f64>,
    pub seconds: f64,
}

fn finite(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

pub fn measure(audio: &Audio) -> Result<Measurement> {
    let fail = |e| Error::runtime("meter_failed", format!("loudness meter failed: {e}"));
    let mut m = EbuR128::new(2, audio.rate(), Mode::I | Mode::TRUE_PEAK | Mode::SAMPLE_PEAK).map_err(fail)?;
    m.add_frames_f32(audio.samples()).map_err(fail)?;
    let peak = |f: &dyn Fn(u32) -> std::result::Result<f64, ebur128::Error>| -> Result<Option<f64>> {
        let p = f(0).map_err(fail)?.max(f(1).map_err(fail)?);
        Ok(finite(20.0 * p.log10()))
    };
    let sample_peak = peak(&|c| m.sample_peak(c))?;
    let n = audio.samples().len().max(1) as f64;
    let rms = (audio.samples().iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / n).sqrt();
    Ok(Measurement {
        integrated_lufs: finite(m.loudness_global().map_err(fail)?),
        true_peak_dbtp: peak(&|c| m.true_peak(c))?,
        sample_peak_dbfs: sample_peak,
        crest_db: sample_peak.and_then(|p| finite(p - 20.0 * rms.log10())),
        seconds: audio.seconds(),
    })
}

/// Start frame and length of the loudest passage, scanning in one-second steps.
/// Ties go to the earliest passage. Short files are used whole.
pub fn loudest_passage(audio: &Audio, seconds: f64) -> Result<(usize, usize)> {
    let len = (seconds * audio.rate() as f64).round() as usize;
    if audio.frames() <= len {
        return Ok((0, audio.frames()));
    }
    // Loudness in 0.4 second blocks, one every 0.1 seconds, gated the way the meter does it.
    let fail = |e| Error::runtime("meter_failed", format!("loudness meter failed: {e}"));
    let mut m = EbuR128::new(2, audio.rate(), Mode::M).map_err(fail)?;
    let mut blocks = Vec::new();
    for tenth in audio.samples().chunks(audio.rate() as usize / 10 * 2) {
        m.add_frames_f32(tenth).map_err(fail)?;
        blocks.push(10f64.powf(m.loudness_momentary().map_err(fail)? / 10.0));
    }
    let gated = |from: usize| -> f64 {
        let mean = |floor: f64| {
            let in_use = blocks[from + 3..from + (seconds * 10.0) as usize].iter().filter(|b| **b > floor);
            let (sum, count) = in_use.fold((0.0, 0), |(s, n), b| (s + b, n + 1));
            if count == 0 {
                0.0
            } else {
                sum / count as f64
            }
        };
        mean(mean(1e-7) * 0.1)
    };
    let mut best = (0.0, 0);
    for second in 0..=(audio.frames() - len) / audio.rate() as usize {
        let level = gated(second * 10);
        if level > best.0 * 1.0001 {
            best = (level, second);
        }
    }
    Ok((best.1 * audio.rate() as usize, len))
}

pub fn loudness(audio: &Audio) -> Result<Option<f64>> {
    let fail = |e| Error::runtime("meter_failed", format!("loudness meter failed: {e}"));
    let mut m = EbuR128::new(2, audio.rate(), Mode::I).map_err(fail)?;
    m.add_frames_f32(audio.samples()).map_err(fail)?;
    Ok(finite(m.loudness_global().map_err(fail)?))
}

/// Gain reduction over time, worked out from a compressor's input and output.
/// Works for any stage that applies one gain to both channels.
#[derive(Debug, Clone)]
pub struct GainTrace {
    pub rate: u32,
    /// Positive dB per frame.
    pub reduction_db: Vec<f32>,
}

pub const ACTIVE_DB: f32 = 0.1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GainSummary {
    /// Mean reduction over the frames in the activity mask.
    pub average_db: Option<f64>,
    pub p95_db: f64,
    pub peak_db: f64,
    pub peak_at_seconds: f64,
    /// Share of the song in which reduction is at least 0.1 dB.
    pub active_share: f64,
}

impl GainTrace {
    pub fn from_stage(input: &Audio, output: &Audio, makeup_db: f64) -> GainTrace {
        let makeup = 10f64.powf(makeup_db / 10.0);
        let mut last = 0f32;
        let reduction_db = input
            .samples()
            .chunks_exact(2)
            .zip(output.samples().chunks_exact(2))
            .map(|(i, o)| {
                let e = |f: &[f32]| (f[0] as f64).powi(2) + (f[1] as f64).powi(2);
                let (ei, eo) = (e(i) * makeup, e(o));
                // Too quiet for a reliable ratio: hold the previous value.
                if ei > 1e-8 && eo > 0.0 {
                    last = (10.0 * (ei / eo).log10()) as f32;
                }
                last
            })
            .collect();
        GainTrace { rate: input.rate(), reduction_db }
    }
    pub fn mask(&self) -> Vec<bool> {
        self.reduction_db.iter().map(|r| *r >= ACTIVE_DB).collect()
    }
    pub fn mean_over(&self, mask: &[bool]) -> Option<f64> {
        let (mut sum, mut n) = (0f64, 0usize);
        for (r, _) in self.reduction_db.iter().zip(mask).filter(|(_, m)| **m) {
            sum += *r as f64;
            n += 1;
        }
        (n > 0).then(|| sum / n as f64)
    }
    pub fn summary(&self) -> GainSummary {
        let mask = self.mask();
        let mut sorted = self.reduction_db.clone();
        sorted.sort_by(f32::total_cmp);
        let p95 = sorted.get(((sorted.len().max(1) - 1) as f64 * 0.95) as usize).copied().unwrap_or(0.0);
        let (at, peak) =
            self.reduction_db
                .iter()
                .enumerate()
                .fold((0, 0f32), |b, (i, r)| if *r > b.1 { (i, *r) } else { b });
        GainSummary {
            average_db: self.mean_over(&mask),
            p95_db: p95.max(0.0) as f64,
            peak_db: peak as f64,
            peak_at_seconds: at as f64 / self.rate as f64,
            active_share: mask.iter().filter(|m| **m).count() as f64 / mask.len().max(1) as f64,
        }
    }
    /// Mean reduction every 10 ms.
    pub fn windows(&self) -> Vec<f32> {
        let step = (self.rate / 100) as usize;
        self.reduction_db.chunks(step).map(|w| w.iter().sum::<f32>() / w.len() as f32).collect()
    }
    /// CSV with one row per 10 ms: time, mean reduction and peak reduction.
    pub fn to_csv(&self) -> String {
        let step = (self.rate / 100) as usize;
        let mut s = String::from("seconds,mean_reduction_db,peak_reduction_db\n");
        for (i, w) in self.reduction_db.chunks(step).enumerate() {
            let mean = w.iter().sum::<f32>() / w.len() as f32;
            let peak = w.iter().copied().fold(0f32, f32::max);
            s.push_str(&format!("{:.2},{:.3},{:.3}\n", i as f64 / 100.0, mean.max(0.0), peak));
        }
        s
    }
}
