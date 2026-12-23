use crate::audio::{read_wav, write_wav, Audio, Format};
use crate::error::{Error, Result};
use crate::meter::{loudest_passage, measure, GainSummary, GainTrace, Measurement};
use crate::recipe::{Adapt, Adapted, Clipper, Compressor, Limiter, Recipe};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What a processing engine has to provide. Each call takes float audio at the
/// working rate and returns the same number of frames, time-aligned.
pub trait Backend {
    fn name(&self) -> &str;
    fn version(&self) -> &str;
    fn resample(&self, audio: &Audio, rate: u32) -> Result<Audio>;
    /// Trim, EQ and width, before the compressor.
    fn shape(&self, audio: &Audio, recipe: &Recipe) -> Result<Audio>;
    fn compress(&self, audio: &Audio, c: &Compressor) -> Result<Audio>;
    fn clip(&self, audio: &Audio, c: &Clipper) -> Result<Audio>;
    fn limit(&self, audio: &Audio, l: &Limiter, limit_db: f64) -> Result<Audio>;
}

pub const ADAPT_RULE_VERSION: u32 = 1;
const PASSAGE_SECONDS: f64 = 30.0;
const LIMIT_MARGIN_DB: f64 = 0.7;
const MAX_CEILING_TRIES: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub output: Measurement,
    pub compressor: Option<GainSummary>,
    pub limiter: Option<StageReduction>,
    pub clipper: Option<ClipReport>,
    pub delivery: DeliveryReport,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StageReduction {
    /// Largest drop in level across any 10 ms window.
    pub peak_db: f64,
    pub method: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ClipReport {
    pub clipped_frames: usize,
    pub clipped_share: f64,
    pub deepest_db: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeliveryReport {
    pub ceiling_dbtp: Option<f64>,
    /// `None` when the ceiling is off.
    pub meets_ceiling: Option<bool>,
    pub internal_limit_db: Option<f64>,
    pub tries: usize,
}

pub struct Rendered {
    pub recipe: Recipe,
    pub report: Report,
    pub trace: Option<GainTrace>,
    /// The finished file, decoded.
    pub audio: Audio,
}

/// Brings a source to the working rate.
pub fn prepare(backend: &dyn Backend, source: &Audio) -> Result<Audio> {
    if source.rate() == crate::WORK_RATE {
        return Ok(source.clone());
    }
    backend.resample(source, crate::WORK_RATE)
}

/// Replaces a preset's targets with exact settings for this mix.
pub fn resolve(backend: &dyn Backend, mix: &Audio, recipe: &Recipe) -> Result<(Recipe, Option<Adapted>)> {
    let mut r = recipe.clone();
    let Some(targets) = r.adapt.take() else { return Ok((r, None)) };
    if targets == Adapt::default() {
        return Ok((r, None));
    }
    let (start, len) = loudest_passage(mix, PASSAGE_SECONDS)?;
    let shaped = backend.shape(&mix.slice(start, len), &r)?;
    let peak = shaped.sample_peak_db();
    if !peak.is_finite() {
        return Err(Error::invalid("silent_audio", "the mix is silent, so there is nothing to adapt to"));
    }
    if let Some(target) = targets.compressor_p95_reduction_db {
        // Lower thresholds always give at least as much reduction, so bisect.
        let (mut lo, mut hi) = (-60.0f64, 0.0f64);
        for _ in 0..12 {
            r.compressor.threshold_db = (lo + hi) / 2.0;
            let out = backend.compress(&shaped, &r.compressor)?;
            let p95 = GainTrace::from_stage(&shaped, &out, r.compressor.makeup_db).summary().p95_db;
            if p95 > target {
                lo = r.compressor.threshold_db;
            } else {
                hi = r.compressor.threshold_db;
            }
        }
        r.compressor.threshold_db = round2(r.compressor.threshold_db);
    }
    if let Some(push) = targets.limiter_push_db {
        r.limiter.drive_db = round2(r.delivery.ceiling_dbtp + push - peak);
    }
    if let Some(shave) = targets.clipper_shave_db {
        r.clipper.drive_db = round2(shave - peak);
        r.clipper.compensation_db = -r.clipper.drive_db;
    }
    r.validate()?;
    let rate = mix.rate() as f64;
    Ok((
        r,
        Some(Adapted {
            rule_version: ADAPT_RULE_VERSION,
            passage_start_seconds: start as f64 / rate,
            passage_seconds: len as f64 / rate,
            targets,
        }),
    ))
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Renders a resolved recipe to `path` and checks the finished file.
/// `mix` must already be at the working rate.
pub fn render(backend: &dyn Backend, mix: &Audio, recipe: &Recipe, path: &Path) -> Result<Rendered> {
    recipe.validate()?;
    if recipe.adapt.is_some() {
        return Err(Error::invalid(
            "unresolved_recipe",
            "resolve this preset against a mix before rendering it",
        ));
    }
    let mut recipe = recipe.clone();
    let mut warnings = Vec::new();
    let mut sig = backend.shape(mix, &recipe)?;

    let trace = if recipe.compressor.enabled {
        let out = backend.compress(&sig, &recipe.compressor)?;
        let t = GainTrace::from_stage(&sig, &out, recipe.compressor.makeup_db);
        sig = out;
        Some(t)
    } else {
        None
    };
    let compressor = trace.as_ref().map(|t| t.summary());
    if compressor.as_ref().is_some_and(|c| c.average_db.is_none()) {
        warnings.push("The compressor never engaged. Lower the threshold to hear it.".into());
    }

    let clipper = if recipe.clipper.enabled {
        let drive = crate::audio::db_to_gain(recipe.clipper.drive_db) as f32;
        let (mut n, mut deepest) = (0usize, 1f32);
        for f in sig.samples().chunks_exact(2) {
            let p = f[0].abs().max(f[1].abs()) * drive;
            if p > 1.0 {
                n += 1;
                deepest = deepest.max(p);
            }
        }
        let share = n as f64 / sig.frames().max(1) as f64;
        sig = backend.clip(&sig, &recipe.clipper)?;
        if n == 0 {
            warnings.push("The clipper never engaged. Raise its drive to hear it.".into());
        }
        Some(ClipReport {
            clipped_frames: n,
            clipped_share: share,
            deepest_db: crate::audio::gain_to_db(deepest as f64),
        })
    } else {
        None
    };

    let ceiling = recipe.delivery.ceiling.then_some(recipe.delivery.ceiling_dbtp);
    let mut limit = recipe.limiter.internal_limit_db.or(ceiling.map(|c| c - LIMIT_MARGIN_DB));
    let incoming_peak = measure(&sig)?.true_peak_dbtp.unwrap_or(f64::NEG_INFINITY);
    let mut tries = 0;
    loop {
        tries += 1;
        let (out, limiter) = match limit {
            // Nothing to catch: apply any drive and leave the audio otherwise untouched.
            Some(l) if recipe.limiter.enabled && incoming_peak + recipe.limiter.drive_db <= l => {
                let method = "peaks stay under the limit".into();
                (sig.gained(recipe.limiter.drive_db), Some(StageReduction { peak_db: 0.0, method }))
            }
            Some(l) if recipe.limiter.enabled => {
                let out = backend.limit(&sig, &recipe.limiter, l)?;
                let peak_db = window_drop(&sig, &out, recipe.limiter.drive_db);
                (out, Some(StageReduction { peak_db, method: "level change per 10 ms window".into() }))
            }
            _ => (sig.clone(), None),
        };
        write_wav(path, &out, recipe.delivery.format, recipe.seed)?;
        let (decoded, _) = read_wav(path)?;
        let output = measure(&decoded)?;
        let over = match (ceiling, output.true_peak_dbtp) {
            (Some(c), Some(p)) => p - c,
            _ => f64::NEG_INFINITY,
        };
        if over > 0.0 && recipe.limiter.enabled && tries < MAX_CEILING_TRIES {
            limit = limit.map(|l| round2(l - over - 0.05));
            continue;
        }
        if over > 0.0 {
            warnings.push(format!("The finished file is {over:.2} dB over the ceiling."));
        }
        if recipe.limiter.enabled {
            recipe.limiter.internal_limit_db = limit;
        }
        let report = Report {
            output,
            compressor,
            limiter,
            clipper,
            delivery: DeliveryReport {
                ceiling_dbtp: ceiling,
                meets_ceiling: ceiling.map(|_| over <= 0.0),
                internal_limit_db: recipe.limiter.internal_limit_db,
                tries,
            },
            warnings,
        };
        return Ok(Rendered { recipe, report, trace, audio: decoded });
    }
}

fn window_drop(input: &Audio, output: &Audio, drive_db: f64) -> f64 {
    let w = (input.rate() / 100) as usize * 2;
    let e = |s: &[f32]| s.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
    input
        .samples()
        .chunks(w)
        .zip(output.samples().chunks(w))
        .filter(|(i, _)| e(i) / i.len() as f64 > 1e-6)
        .map(|(i, o)| 10.0 * (e(i) / e(o).max(1e-20)).log10() + drive_db)
        .fold(0.0, f64::max)
}

/// Format helper for callers that store the delivery format as text.
pub fn format_name(f: Format) -> &'static str {
    match f {
        Format::Pcm16 => "16-bit PCM",
        Format::Pcm24 => "24-bit PCM",
        Format::Float32 => "32-bit float",
    }
}
