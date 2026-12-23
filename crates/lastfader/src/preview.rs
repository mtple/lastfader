use crate::audio::{Audio, Format};
use crate::error::{Error, Result};
use crate::meter::{loudness, measure};

/// The most that matched clips may differ, in LU.
pub const MATCH_TOLERANCE_LU: f64 = 0.1;
const HEADROOM_DBTP: f64 = -1.0;

pub struct Matched {
    pub clips: Vec<Audio>,
    pub gains_db: Vec<f64>,
}

/// Cuts the same passage from every version and turns the louder ones down to
/// match the quietest. Never turns anything up.
pub fn match_passage(versions: &[&Audio], start: usize, frames: usize) -> Result<Matched> {
    let expected = versions[0].frames();
    if versions.iter().any(|v| v.frames() != expected) {
        return Err(Error::invalid(
            "length_mismatch",
            "these versions have different lengths and can't be aligned",
        ));
    }
    let cuts: Vec<Audio> = versions.iter().map(|v| faded(v.slice(start, frames))).collect();
    let mut levels = Vec::new();
    for c in &cuts {
        levels.push(loudness(c)?.ok_or_else(|| {
            Error::no_result("passage_too_quiet", "this passage is too quiet to match by loudness")
                .hint("Choose another passage with --start.")
        })?);
    }
    let quietest = levels.iter().copied().fold(f64::INFINITY, f64::min);
    let mut gains: Vec<f64> = levels.iter().map(|l| quietest - l).collect();
    let mut worst = f64::NEG_INFINITY;
    for (c, g) in cuts.iter().zip(&gains) {
        worst = worst.max(measure(c)?.true_peak_dbtp.unwrap_or(f64::NEG_INFINITY) + g);
    }
    if worst > HEADROOM_DBTP {
        gains.iter_mut().for_each(|g| *g -= worst - HEADROOM_DBTP);
    }
    let clips = cuts.iter().zip(&gains).map(|(c, g)| c.gained(*g)).collect();
    Ok(Matched { clips, gains_db: gains })
}

/// Difference between the loudest and quietest clip after export.
pub fn spread_lu(clips: &[Audio]) -> Result<f64> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for c in clips {
        let l = loudness(c)?.unwrap_or(f64::NEG_INFINITY);
        lo = lo.min(l);
        hi = hi.max(l);
    }
    Ok(hi - lo)
}

pub const FORMAT: Format = Format::Pcm16;

/// Five-millisecond fades keep the loop point from clicking.
fn faded(a: Audio) -> Audio {
    let (rate, frames) = (a.rate(), a.frames());
    let n = (rate as usize / 200).min(frames / 2);
    let mut s = a.samples().to_vec();
    for i in 0..n {
        let g = i as f32 / n as f32;
        for c in 0..2 {
            s[i * 2 + c] *= g;
            s[(frames - 1 - i) * 2 + c] *= g;
        }
    }
    Audio::new(rate, s).expect("still finite")
}

/// Largest level difference between two matched clips across 50 ms windows,
/// ignoring windows more than 40 dB below the loudest one.
pub fn level_difference_db(a: &Audio, b: &Audio) -> f64 {
    let w = a.rate() as usize / 20 * 2;
    let e = |s: &[f32]| s.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / s.len() as f64;
    let pairs: Vec<(f64, f64)> =
        a.samples().chunks_exact(w).zip(b.samples().chunks_exact(w)).map(|(x, y)| (e(x), e(y))).collect();
    let loudest = pairs.iter().map(|p| p.0).fold(0.0, f64::max);
    pairs
        .iter()
        .filter(|p| p.0 > loudest * 1e-4 && p.1 > 0.0)
        .map(|(x, y)| (10.0 * (x / y).log10()).abs())
        .fold(0.0, f64::max)
}

/// How much is left when one clip is subtracted from another, relative to the first.
pub fn residual_db(a: &Audio, b: &Audio) -> f64 {
    let e = |i: &mut dyn Iterator<Item = f64>| i.map(|v| v * v).sum::<f64>();
    let d = e(&mut a.samples().iter().zip(b.samples()).map(|(x, y)| (*x - *y) as f64));
    let s = e(&mut a.samples().iter().map(|x| *x as f64));
    10.0 * ((d + 1e-20) / (s + 1e-20)).log10()
}
