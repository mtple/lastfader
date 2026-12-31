use crate::audio::{read_wav, write_wav, Audio, Format};
use crate::describe::{percentile, Profile};
use crate::destination::Codec;
use crate::dsp::{mono_below, punch, ridden};
use crate::error::{Error, Result};
use crate::fit::sides_db;
use crate::harm::{harm, Harm};
use crate::meter::{loudest_passage, loudness, measure, GainSummary, GainTrace, Measurement};
use crate::recipe::{Adapt, Adapted, Clipper, Compressor, Limiter, Recipe, Ride};
use crate::sound::same_part;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What a processing engine has to provide. Each call takes float audio at the
/// working rate and returns the same number of frames, time-aligned.
pub trait Backend: Sync {
    fn name(&self) -> &str;
    fn version(&self) -> &str;
    fn resample(&self, audio: &Audio, rate: u32) -> Result<Audio>;
    /// Trim, EQ, taming and width, before the compressor.
    fn shape(&self, audio: &Audio, recipe: &Recipe) -> Result<Audio>;
    fn compress(&self, audio: &Audio, c: &Compressor) -> Result<Audio>;
    fn clip(&self, audio: &Audio, c: &Clipper) -> Result<Audio>;
    fn limit(&self, audio: &Audio, l: &Limiter, limit_db: f64) -> Result<Audio>;
    /// A quicker limiter for finding the right drive. Never used for a finished file.
    fn limit_draft(&self, audio: &Audio, l: &Limiter, limit_db: f64) -> Result<Audio> {
        self.limit(audio, l, limit_db)
    }
    /// Encodes to a lossy format and back, to see what the encoder does to peaks.
    /// `None` means this backend can't check.
    fn through_codec(&self, _audio: &Audio, _codec: Codec) -> Result<Option<Audio>> {
        Ok(None)
    }
}

pub const ADAPT_RULE_VERSION: u32 = 1;
const PASSAGE_SECONDS: f64 = 30.0;
/// How much of the loudest part is enough to judge a limiter by.
const LISTEN_SECONDS: f64 = 20.0;
const LIMIT_MARGIN_DB: f64 = 0.05;
const MAX_CEILING_TRIES: usize = 6;
const MAX_TURNS_DOWN: usize = 4;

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
    /// The most any 10 ms' highest peak came down, as a limiter's meter would show.
    pub peak_db: f64,
    /// The drop on the busiest 1% of moments. A fairer guide to how hard it's working.
    #[serde(default)]
    pub busiest_db: f64,
    pub method: String,
    /// An estimate of how much of it can be heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harm: Option<Harm>,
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
    /// Limiter reduction every 10 ms, when the limiter is on.
    pub limiter_trace: Option<Vec<f32>>,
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
    let targets = r.adapt.take().unwrap_or_default();
    if targets == Adapt::default() {
        restore_sections(backend, mix, &mut r)?;
        return Ok((r, None));
    }
    crate::fit::fit(backend, mix, &mut r, &targets.words)?;
    let (start, len) = loudest_passage(mix, PASSAGE_SECONDS)?;
    let shaped = shape(backend, &mix.slice(start, len), &r)?;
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
    restore_sections(backend, mix, &mut r)?;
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

/// Works out how much level the compressor takes from each section, for giving it back.
fn restore_sections(backend: &dyn Backend, mix: &Audio, r: &mut Recipe) -> Result<()> {
    r.compressor.restore.clear();
    if !(r.compressor.enabled && r.compressor.keep_sections) {
        return Ok(());
    }
    let before = shape(backend, mix, r)?;
    let after = backend.compress(&before, &r.compressor)?;
    let rate = mix.rate() as f64;
    let mut lost = Vec::new();
    for s in Profile::new(mix).sections() {
        let level = |a: &Audio| {
            let from = (s.start_seconds * rate) as usize;
            loudness(&a.slice(from, ((s.end_seconds - s.start_seconds) * rate) as usize))
        };
        let drop = level(&before)?.zip(level(&after)?).map_or(0.0, |(b, a)| b - a);
        lost.push((s, drop));
    }
    // Only the differences matter, because the overall level is set later.
    let least = lost.iter().map(|l| l.1).fold(f64::INFINITY, f64::min);
    for (s, drop) in lost {
        let gain_db = round2((drop - least).min(6.0));
        if gain_db > 0.0 {
            let (start_seconds, end_seconds) = (s.start_seconds, s.end_seconds);
            r.compressor.restore.push(Ride { start_seconds, end_seconds, gain_db, ..Ride::default() });
        }
    }
    Ok(())
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn shape(backend: &dyn Backend, audio: &Audio, r: &Recipe) -> Result<Audio> {
    let out = backend.shape(audio, r)?;
    if r.width.enabled && r.width.mono_below_hz > 0.0 {
        return Ok(mono_below(&out, r.width.mono_below_hz));
    }
    Ok(out)
}

struct Shaped {
    audio: Audio,
    trace: Option<GainTrace>,
    compressor: Option<GainSummary>,
    clipper: Option<ClipReport>,
    warnings: Vec<String>,
}

/// The song up to where parts are changed.
fn before_rides(backend: &dyn Backend, mix: &Audio, recipe: &Recipe) -> Result<(Audio, Option<GainTrace>)> {
    let mut audio = shape(backend, mix, recipe)?;
    let trace = if recipe.compressor.enabled {
        let out = backend.compress(&audio, &recipe.compressor)?;
        let t = GainTrace::from_stage(&audio, &out, recipe.compressor.makeup_db);
        audio = out;
        if !recipe.compressor.restore.is_empty() {
            audio = ridden(&audio, &recipe.compressor.restore);
        }
        Some(t)
    } else {
        None
    };
    if recipe.punch.enabled {
        audio = punch(&audio, recipe.punch.amount_db);
    }
    Ok((audio, trace))
}

/// Keeps one part as loud as it would be without its own filters, so changing its tone doesn't make
/// the rest of the song louder or quieter.
pub fn keep_level(backend: &dyn Backend, mix: &Audio, recipe: &mut Recipe, at: (f64, f64)) -> Result<()> {
    let here = |r: &Ride| same_part((r.start_seconds, r.end_seconds), at);
    let Some(i) = recipe.rides.iter().position(here) else { return Ok(()) };
    let audio = before_rides(backend, mix, &resolve(backend, mix, recipe)?.0)?.0;
    let mut rides = recipe.rides.clone();
    let (from, to) = (rides[i].start_seconds, rides[i].end_seconds);
    let frame = |t: f64| (t * mix.rate() as f64) as usize;
    let level = |rides: &[Ride]| loudness(&ridden(&audio, rides).slice(frame(from), frame(to - from)));
    rides[i].level_db = 0.0;
    let with = level(&rides)?;
    rides[i].bands.clear();
    let without = level(&rides)?;
    recipe.rides[i].level_db = without.zip(with).map_or(0.0, |(a, b)| round2(a - b));
    recipe.validate()
}

/// Notes about width. They're only worth saying when the width has just changed.
pub const AS_WIDE_AS_IT_GOES: &str =
    "It's as wide as it can go. Any wider, and it would start to fade on a single speaker.";
pub const HARDLY_ANY_WIDTH: &str = "Both sides of this mix are almost the same, so there's hardly any width to bring out. It has to come from the mix.";

/// Everything ahead of the limiter.
fn before_limiter(backend: &dyn Backend, mix: &Audio, recipe: &Recipe) -> Result<Shaped> {
    let mut warnings = Vec::new();
    let (mut audio, trace) = before_rides(backend, mix, recipe)?;
    let compressor = trace.as_ref().map(|t| t.summary());
    if compressor.as_ref().is_some_and(|c| c.average_db.is_none()) {
        warnings.push("The compressor never engaged. Lower the threshold to hear it.".into());
    }
    if recipe.width.enabled && !recipe.width.ranges.is_empty() && recipe.width.side_gain_db == 0.0 {
        warnings.push(AS_WIDE_AS_IT_GOES.into());
    }
    if recipe.width.enabled && recipe.width.side_gain_db > 0.0 && sides_db(mix) < -30.0 {
        warnings.push(HARDLY_ANY_WIDTH.into());
    }
    if !recipe.rides.is_empty() {
        audio = ridden(&audio, &recipe.rides);
    }
    let clipper = if recipe.clipper.enabled {
        let drive = crate::audio::db_to_gain(recipe.clipper.drive_db) as f32;
        let (mut n, mut deepest) = (0usize, 1f32);
        for f in audio.samples().chunks_exact(2) {
            let p = f[0].abs().max(f[1].abs()) * drive;
            if p > 1.0 {
                n += 1;
                deepest = deepest.max(p);
            }
        }
        let clipped_share = n as f64 / audio.frames().max(1) as f64;
        audio = backend.clip(&audio, &recipe.clipper)?;
        if n == 0 {
            warnings.push("The clipper never engaged. Raise its drive to hear it.".into());
        }
        Some(ClipReport {
            clipped_frames: n,
            clipped_share,
            deepest_db: crate::audio::gain_to_db(deepest as f64),
        })
    } else {
        None
    };
    Ok(Shaped { audio, trace, compressor, clipper, warnings })
}

/// Runs the limiter, or skips it when nothing reaches the limit.
fn run_limiter(
    backend: &dyn Backend,
    audio: &Audio,
    peak_dbtp: f64,
    l: &Limiter,
    limit_db: f64,
    draft: bool,
) -> Result<(Audio, Vec<f32>)> {
    if peak_dbtp + l.drive_db <= limit_db {
        let windows = audio.frames().div_ceil((audio.rate() / 100) as usize);
        return Ok((audio.gained(l.drive_db), vec![0.0; windows]));
    }
    let out =
        if draft { backend.limit_draft(audio, l, limit_db)? } else { backend.limit(audio, l, limit_db)? };
    let drops = window_drops(audio, &out, l.drive_db);
    Ok((out, drops))
}

fn busiest(drops: &[f32]) -> f64 {
    percentile(&drops.iter().map(|d| *d as f64).collect::<Vec<_>>(), 0.99)
}

/// The hardest drive that keeps `ok`, between a drive that's known to be fine and one that may not be.
fn hardest(mut fine: f64, mut limit: f64, ok: impl Fn(f64) -> Result<bool>) -> Result<f64> {
    if fine >= limit || ok(limit)? {
        return Ok(limit);
    }
    while limit - fine > 0.2 {
        let middle = (fine + limit) / 2.0;
        if ok(middle)? {
            fine = middle;
        } else {
            limit = middle;
        }
    }
    Ok(fine)
}

/// Sets the drive or output gain so a recipe reaches its loudness target and
/// ceiling. Returns the target too when it stops short to protect the sound.
pub fn fit_level(backend: &dyn Backend, mix: &Audio, recipe: &Recipe) -> Result<(Recipe, Option<f64>)> {
    let mut r = recipe.clone();
    let audio = before_limiter(backend, mix, &r)?.audio;
    let m = measure(&audio)?;
    let (Some(start), Some(peak)) = (m.integrated_lufs, m.true_peak_dbtp) else {
        return Err(Error::invalid(
            "silent_audio",
            "the mix is silent or shorter than half a second, so there is no loudness to set",
        ));
    };
    if !r.limiter.enabled {
        // No limiter: only ever turn down, and only enough to clear the ceiling.
        let over = peak - (r.delivery.ceiling_dbtp - 0.05);
        r.output.enabled = true;
        r.output.gain_db =
            if r.delivery.ceiling && over > 0.0 { -(over * 100.0).ceil() / 100.0 } else { 0.0 };
        return Ok((r, None));
    }
    let Some(base) = r.delivery.target_lufs else { return Ok((r, None)) };
    r.limiter.internal_limit_db = None;
    let limit = r.delivery.ceiling_dbtp - LIMIT_MARGIN_DB;
    let with = |drive: f64| Limiter { drive_db: round2(drive), ..r.limiter.clone() };
    let tried = std::cell::RefCell::new(Vec::<(f64, (f64, f64))>::new());
    let try_at = |drive: f64| -> Result<(f64, f64)> {
        let drive = round2(drive);
        if let Some((_, known)) = tried.borrow().iter().find(|t| t.0 == drive) {
            return Ok(*known);
        }
        let (out, drops) = run_limiter(backend, &audio, peak, &with(drive), limit, true)?;
        let got = (loudness(&out)?.unwrap_or(f64::NEG_INFINITY), busiest(&drops));
        tried.borrow_mut().push((drive, got));
        Ok(got)
    };
    // The drive that reaches a loudness. Loudness grows more slowly the harder the limiter works,
    // so it takes a few steps, each as long as the last ones suggest.
    let reach = |target: f64| -> Result<f64> {
        let mut drive = (target - start).min(MOST_DRIVE);
        let mut slope = 1.0;
        for _ in 0..8 {
            let got = try_at(drive)?.0;
            let short = target - got;
            if short.abs() <= 0.04 {
                break;
            }
            let next = (drive + (short / slope).clamp(-3.0, 3.0)).min(MOST_DRIVE);
            if next == drive {
                break;
            }
            let moved = try_at(next)?.0 - got;
            slope = (moved / (next - drive)).clamp(0.3, 1.0);
            drive = next;
        }
        Ok(drive)
    };
    // Judge the limiter where it works hardest. If it's fine there, it's fine everywhere.
    let (from, length) = loudest_passage(&audio, LISTEN_SECONDS)?;
    let passage = audio.slice(from, length);
    let passage_peak = measure(&passage)?.true_peak_dbtp.unwrap_or(f64::NEG_INFINITY);
    let heard = |drive: f64| -> Result<f64> {
        if passage_peak + drive <= limit {
            return Ok(0.0);
        }
        Ok(harm(&passage, &backend.limit(&passage, &with(drive), limit)?).heard)
    };
    // As hard as it goes without being heard more than `most`, or taking more than the cap off.
    let within = |fine: f64, wanted: f64, most: f64| -> Result<f64> {
        let quiet = hardest(fine, wanted, |x| Ok(heard(x)? <= most))?;
        hardest(fine, quiet, |x| Ok(try_at(x)?.1 <= r.delivery.max_limiting_db + 0.05))
    };
    let free = limit - peak; // As far as it goes before the limiter does anything.
    let d = &r.delivery;

    // First the level the destination asks for, as long as that doesn't cost too much.
    let mut goal = base;
    let mut drive = reach(base)?;
    if d.raise_only {
        drive = drive.max(0.0);
    }
    if drive > free {
        drive = within(free, drive, d.max_heard)?;
    }
    // Then a bit further if nobody would hear the difference.
    if let Some(most) = d.free_to_lufs.filter(|f| *f > base) {
        let further = reach(most)?;
        if further > drive {
            drive = within(drive, further, HIDDEN)?;
        }
    }
    // Last, what the musician asked for on top. That's their call, so it may be heard more.
    if d.loudness_offset_lu != 0.0 {
        goal = try_at(drive)?.0 + d.loudness_offset_lu;
        let wanted = reach(goal)?;
        let extra = 2f64.powf(d.loudness_offset_lu.max(0.0));
        drive = within(drive.min(wanted), wanted, (d.max_heard * extra).min(TOO_MUCH))?;
    }
    let short = goal - try_at(drive)?.0;
    if short > 0.3 {
        // Remember what was reached, not what was asked, or "quieter" would start from too high.
        r.delivery.loudness_offset_lu = match r.delivery.loudness_offset_lu {
            o if o > 0.0 => round2((o - short).max(0.0)),
            o => o,
        };
        r.limiter.drive_db = round2(drive);
        return Ok((r, Some(goal)));
    }
    // The draft lands close. The passage shows how far off it is.
    if passage_peak + drive > limit {
        let level = |a: &Audio| Ok::<f64, Error>(loudness(a)?.unwrap_or(0.0));
        let real = level(&backend.limit(&passage, &with(drive), limit)?)?;
        drive += (level(&backend.limit_draft(&passage, &with(drive), limit)?)? - real).clamp(-0.5, 0.5);
    }
    r.limiter.drive_db = round2(drive);
    Ok((r, None))
}

/// More than this only raises noise.
pub const MOST_DRIVE: f64 = 40.0;
/// However loud someone asks for, the limiter stops here. Past it, `harm` calls it heavy.
const TOO_MUCH: f64 = 0.08;
/// Below this, `harm` finds nothing a listener would notice. A quarter of what one careful
/// listener thought he heard.
const HIDDEN: f64 = 0.004;

/// Renders a resolved recipe to `path` and checks the finished file.
/// `mix` must already be at the working rate.
pub fn render(backend: &dyn Backend, mix: &Audio, recipe: &Recipe, path: &Path) -> Result<Rendered> {
    render_until(backend, mix, recipe, path, &mut |_, _| Ok(0.0))
}

/// The same, but `check` looks at the finished file and says how many dB to turn it down.
/// The limiter keeps working as it was, so only the level changes.
pub fn render_until(
    backend: &dyn Backend,
    mix: &Audio,
    recipe: &Recipe,
    path: &Path,
    check: &mut dyn FnMut(&Audio, &Measurement) -> Result<f64>,
) -> Result<Rendered> {
    recipe.validate()?;
    if recipe.adapt.is_some() {
        return Err(Error::invalid(
            "unresolved_recipe",
            "resolve this preset against a mix before rendering it",
        ));
    }
    let mut recipe = recipe.clone();
    let Shaped { audio: sig, trace, compressor, clipper, mut warnings } =
        before_limiter(backend, mix, &recipe)?;
    let ceiling = recipe.delivery.ceiling.then_some(recipe.delivery.ceiling_dbtp);
    let mut limit = recipe.limiter.internal_limit_db.or(ceiling.map(|c| c - LIMIT_MARGIN_DB));
    let incoming_peak = measure(&sig)?.true_peak_dbtp.unwrap_or(f64::NEG_INFINITY);
    let (mut tries, mut turned_down) = (0, 0);
    // The limiter's output, and the limit it was made with.
    let mut limited: Option<(f64, Audio, Vec<f32>)> = None;
    loop {
        tries += 1;
        let (mut out, drops) = match limit {
            Some(l) if recipe.limiter.enabled => {
                if limited.as_ref().is_none_or(|x| x.0 != l) {
                    let (out, d) = run_limiter(backend, &sig, incoming_peak, &recipe.limiter, l, false)?;
                    limited = Some((l, out, d));
                }
                let (_, out, d) = limited.as_ref().expect("just made");
                (out.clone(), Some(d.clone()))
            }
            _ => (sig.clone(), None),
        };
        if recipe.output.enabled && recipe.output.gain_db != 0.0 {
            out = out.gained(recipe.output.gain_db);
        }
        if recipe.delivery.sample_rate_hz != out.rate() {
            out = backend.resample(&out, recipe.delivery.sample_rate_hz)?;
        }
        let over_by = |p: Option<f64>| match (ceiling, p) {
            (Some(c), Some(p)) => p - c,
            _ => f64::NEG_INFINITY,
        };
        let adjustable = tries < MAX_CEILING_TRIES && (recipe.limiter.enabled || recipe.output.enabled);
        let mut lower = |over: f64| {
            // A hair over isn't worth limiting again for. Nobody hears a quarter of a dB of level.
            if over < 0.25 {
                recipe.output.enabled = true;
                recipe.output.gain_db = round2(recipe.output.gain_db - over - 0.02);
            } else if recipe.limiter.enabled {
                limit = limit.map(|l| round2(l - over - 0.05));
            } else {
                recipe.output.gain_db = round2(recipe.output.gain_db - over - 0.02);
            }
        };
        // Check before writing: a PCM file can't hold anything over full scale.
        let over = over_by(measure(&out)?.true_peak_dbtp);
        if over > 0.0 && adjustable {
            lower(over);
            continue;
        }
        write_wav(path, &out, recipe.delivery.format, recipe.seed)?;
        let (decoded, _) = read_wav(path)?;
        let output = measure(&decoded)?;
        let over = over_by(output.true_peak_dbtp);
        if over > 0.0 && adjustable {
            lower(over);
            continue;
        }
        let down = check(&decoded, &output)?;
        if down > 0.0 && turned_down < MAX_TURNS_DOWN {
            turned_down += 1;
            recipe.output.enabled = true;
            recipe.output.gain_db = ((recipe.output.gain_db - down) * 100.0).floor() / 100.0;
            continue;
        }
        if over > 0.0 {
            warnings.push(format!("The finished file is {over:.2} dB over the ceiling."));
        }
        if recipe.limiter.enabled {
            recipe.limiter.internal_limit_db = limit;
        }
        let worked = |l: &&(f64, Audio, Vec<f32>)| incoming_peak + recipe.limiter.drive_db > l.0;
        let heard = limited.as_ref().filter(worked).map(|l| harm(&sig, &l.1));
        let limiter = drops.as_ref().map(|d| StageReduction {
            peak_db: d.iter().copied().fold(0f32, f32::max) as f64,
            busiest_db: busiest(d),
            method: "drop of the highest peak in each 10 ms".into(),
            harm: heard.clone(),
        });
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
        return Ok(Rendered { recipe, report, trace, limiter_trace: drops, audio: decoded });
    }
}

/// How far each 10 ms' highest peak came down. Near-silence counts as zero.
fn window_drops(input: &Audio, output: &Audio, drive_db: f64) -> Vec<f32> {
    let w = (input.rate() / 100) as usize * 2;
    let peak = |s: &[f32]| s.iter().fold(0f32, |m, v| m.max(v.abs())) as f64;
    input
        .samples()
        .chunks(w)
        .zip(output.samples().chunks(w))
        .map(|(i, o)| {
            if peak(i) <= 1e-3 {
                return 0.0;
            }
            (20.0 * (peak(i) / peak(o).max(1e-10)).log10() + drive_db).max(0.0) as f32
        })
        .collect()
}

/// Format helper for callers that store the delivery format as text.
pub fn format_name(f: Format) -> &'static str {
    match f {
        Format::Pcm16 => "16-bit PCM",
        Format::Pcm24 => "24-bit PCM",
        Format::Float32 => "32-bit float",
    }
}
