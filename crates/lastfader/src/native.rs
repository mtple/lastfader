//! Last Fader's own effects. Nothing to install, and the same input always gives the same output.
use crate::audio::Audio;
use crate::dsp::{clipped, compressed, filtered, widened, Biquad};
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
        if r.eq.enabled {
            let (e, rate) = (&r.eq, audio.rate());
            let filters = [
                (e.bell_gain_db, Biquad::bell(e.bell_hz, e.bell_q, e.bell_gain_db, rate)),
                (e.low_mid_gain_db, Biquad::bell(e.low_mid_hz, e.low_mid_q, e.low_mid_gain_db, rate)),
                (e.low_shelf_gain_db, Biquad::low_shelf(e.low_shelf_hz, e.low_shelf_gain_db, rate)),
                (e.high_shelf_gain_db, Biquad::high_shelf(e.high_shelf_hz, e.high_shelf_gain_db, rate)),
            ];
            let on: Vec<Biquad> = filters.into_iter().filter(|f| f.0 != 0.0).map(|f| f.1).collect();
            if !on.is_empty() {
                out = filtered(&out, &on);
            }
        }
        if r.tame.enabled {
            out = tame(&out, &r.tame);
        }
        if r.width.enabled {
            out = widened(&out, r.width.side_gain_db);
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
