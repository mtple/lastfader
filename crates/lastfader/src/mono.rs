//! What each part of the sound loses on a single speaker.
use crate::audio::Audio;
use crate::describe::{BANDS, EDGES};
use crate::dsp::Biquad;

/// How many dB each band drops when both sides play from one speaker. Sound that's only on one
/// side, or different on each, loses 3 dB. Losing more means the sides cancel.
/// Bands too quiet to miss are left out.
pub fn lost_in_mono(audio: &Audio) -> Vec<(&'static str, f64)> {
    let rate = audio.rate();
    let all: f64 = audio.samples().iter().map(|s| (*s as f64).powi(2)).sum();
    (0..BANDS.len())
        .filter_map(|b| {
            let mut edges = Vec::new();
            if b > 0 {
                edges.extend(vec![Biquad::high_pass(EDGES[b - 1], rate); 2]);
            }
            if let Some(top) = EDGES.get(b) {
                edges.extend(vec![Biquad::low_pass(*top, rate); 2]);
            }
            let mut sides = [edges.clone(), edges];
            let (mut stereo, mut mono) = (0.0, 0.0);
            for f in audio.samples().chunks_exact(2) {
                let [l, r] = [0, 1].map(|c| sides[c].iter_mut().fold(f[c] as f64, |v, filter| filter.run(v)));
                stereo += l * l + r * r;
                mono += (l + r).powi(2) / 2.0;
            }
            let lost = 10.0 * (stereo / mono.max(1e-20)).log10();
            (stereo > all * 3e-4).then(|| (BANDS[b], (lost * 10.0).round() / 10.0))
        })
        .collect()
}
