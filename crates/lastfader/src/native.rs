//! Last Fader's own effects. Nothing to install, and the same input always gives the same output.
use crate::audio::Audio;
use crate::dsp::{clipped, compressed, eq_filters, filtered, widened, widened_in};
use crate::error::Result;
use crate::limiter::{draft, limit};
use crate::recipe::{Clipper, Compressor, Limiter, Recipe};
use crate::render::Backend;
use crate::resample::resample;
use crate::tame::tame;

pub struct Native;

impl Backend for Native {
    fn name(&self) -> &str {
        "native"
    }
    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }
    fn resample(&self, audio: &Audio, rate: u32) -> Result<Audio> {
        resample(audio, rate)
    }
    fn shape(&self, audio: &Audio, r: &Recipe) -> Result<Audio> {
        let mut out = if r.trim.enabled { audio.gained(r.trim.gain_db) } else { audio.clone() };
        let eq = eq_filters(&r.eq, audio.rate());
        if !eq.is_empty() {
            out = filtered(&out, &eq);
        }
        if r.tame.enabled {
            out = tame(&out, &r.tame);
        }
        if r.width.enabled {
            let w = &r.width;
            out = if w.ranges.is_empty() {
                widened(&out, w.side_gain_db)
            } else {
                widened_in(&out, w.side_gain_db, &w.ranges)
            };
        }
        Ok(out)
    }
    fn compress(&self, audio: &Audio, c: &Compressor) -> Result<Audio> {
        Ok(compressed(audio, c))
    }
    fn clip(&self, audio: &Audio, c: &Clipper) -> Result<Audio> {
        Ok(clipped(audio, c))
    }
    fn limit(&self, audio: &Audio, l: &Limiter, limit_db: f64) -> Result<Audio> {
        Ok(limit(audio, l, limit_db))
    }
    fn limit_draft(&self, audio: &Audio, l: &Limiter, limit_db: f64) -> Result<Audio> {
        Ok(draft(audio, l, limit_db))
    }
}
