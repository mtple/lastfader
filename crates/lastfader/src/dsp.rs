//! Small native filters used for measuring and for mono bass.
use crate::audio::Audio;
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

/// A second-order Butterworth filter.
#[derive(Clone)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn new(hz: f64, rate: u32, high: bool) -> Self {
        let w = TAU * hz / rate as f64;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let (edge, mid) = if high { ((1.0 + c) / 2.0, -(1.0 + c)) } else { ((1.0 - c) / 2.0, 1.0 - c) };
        Self { b: [edge / a0, mid / a0, edge / a0], a: [-2.0 * c / a0, (1.0 - alpha) / a0], z: [0.0; 2] }
    }
    pub fn high_pass(hz: f64, rate: u32) -> Self {
        Self::new(hz, rate, true)
    }
    pub fn low_pass(hz: f64, rate: u32) -> Self {
        Self::new(hz, rate, false)
    }
    pub fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Narrows everything below `hz` toward mono by filtering the side signal.
pub fn mono_below(audio: &Audio, hz: f64) -> Audio {
    let mut f = Biquad::high_pass(hz, audio.rate());
    let out = audio
        .samples()
        .chunks_exact(2)
        .flat_map(|s| {
            let (l, r) = (s[0] as f64, s[1] as f64);
            let (m, side) = ((l + r) / 2.0, f.run((l - r) / 2.0));
            [(m + side) as f32, (m - side) as f32]
        })
        .collect();
    Audio::new(audio.rate(), out).expect("filters stay finite")
}

pub fn high_passed(audio: &Audio, hz: f64) -> Audio {
    let mut f = [Biquad::high_pass(hz, audio.rate()), Biquad::high_pass(hz, audio.rate())];
    let out = audio.samples().iter().enumerate().map(|(i, s)| f[i % 2].run(*s as f64) as f32).collect();
    Audio::new(audio.rate(), out).expect("filters stay finite")
}

/// What one speaker playing both channels would produce.
pub fn folded_to_mono(audio: &Audio) -> Audio {
    let out = audio.samples().chunks_exact(2).flat_map(|s| [(s[0] + s[1]) / 2.0; 2]).collect();
    Audio::new(audio.rate(), out).expect("averages stay finite")
}

/// Lifts the start of each hit by up to `amount_db`, with one gain for both channels.
/// It compares a fast and a slow level reading: they only disagree while a hit begins.
pub fn punch(audio: &Audio, amount_db: f64) -> Audio {
    let coefficient = |ms: f64| 1.0 - (-1000.0 / (ms * audio.rate() as f64)).exp();
    let (quick, slow_rise, fall) = (coefficient(0.5), coefficient(30.0), coefficient(80.0));
    let (mut fast, mut slow) = (1e-6f64, 1e-6f64);
    let out = audio
        .samples()
        .chunks_exact(2)
        .flat_map(|s| {
            let x = (s[0].abs().max(s[1].abs()) as f64).max(1e-6);
            fast += (x - fast) * if x > fast { quick } else { fall };
            slow += (x - slow) * if x > slow { slow_rise } else { fall };
            let ahead = (20.0 * (fast / slow).log10()).clamp(0.0, 6.0) / 6.0;
            let g = 10f64.powf(amount_db * ahead / 20.0) as f32;
            [s[0] * g, s[1] * g]
        })
        .collect();
    Audio::new(audio.rate(), out).expect("gain stays finite")
}
