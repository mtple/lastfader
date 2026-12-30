//! Small native effects and filters.
use crate::audio::{db_to_gain, Audio};
use crate::describe::EDGES;
use crate::recipe::{Band, Clipper, Compressor, Eq, Ride, Shape};
use crate::resample::channel;
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

/// Slightly steeper than the textbook shelf, to match the FFmpeg shelves early versions were made with.
const SHELF_Q: f64 = 1.0;

/// A second-order filter.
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
    /// The usual EQ shapes, after Robert Bristow-Johnson's cookbook.
    fn shaped(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]], z: [0.0; 2] }
    }
    pub fn bell(hz: f64, q: f64, gain_db: f64, rate: u32) -> Self {
        let (s, c) = (TAU * hz / rate as f64).sin_cos();
        let (gain, alpha) = (10f64.powf(gain_db / 40.0), s / (2.0 * q));
        Self::shaped(
            [1.0 + alpha * gain, -2.0 * c, 1.0 - alpha * gain],
            [1.0 + alpha / gain, -2.0 * c, 1.0 - alpha / gain],
        )
    }
    pub fn low_shelf(hz: f64, gain_db: f64, rate: u32) -> Self {
        Self::low_shelf_q(hz, SHELF_Q, gain_db, rate)
    }
    fn low_shelf_q(hz: f64, q: f64, gain_db: f64, rate: u32) -> Self {
        let (s, c) = (TAU * hz / rate as f64).sin_cos();
        let g = 10f64.powf(gain_db / 40.0);
        let (up, down, slope) = (g + 1.0, g - 1.0, g.sqrt() * s / q);
        Self::shaped(
            [g * (up - down * c + slope), 2.0 * g * (down - up * c), g * (up - down * c - slope)],
            [up + down * c + slope, -2.0 * (down + up * c), up + down * c - slope],
        )
    }
    pub fn high_shelf(hz: f64, gain_db: f64, rate: u32) -> Self {
        Self::high_shelf_q(hz, SHELF_Q, gain_db, rate)
    }
    fn high_shelf_q(hz: f64, q: f64, gain_db: f64, rate: u32) -> Self {
        let (s, c) = (TAU * hz / rate as f64).sin_cos();
        let g = 10f64.powf(gain_db / 40.0);
        let (up, down, slope) = (g + 1.0, g - 1.0, g.sqrt() * s / q);
        Self::shaped(
            [g * (up + down * c + slope), -2.0 * g * (down + up * c), g * (up + down * c - slope)],
            [up - down * c + slope, 2.0 * (down - up * c), up - down * c - slope],
        )
    }
    /// What it does at one frequency.
    pub fn gain_db(&self, hz: f64, rate: u32) -> f64 {
        let (s, c) = (TAU * hz / rate as f64).sin_cos();
        let power = |k: [f64; 3]| {
            let (re, im) = (k[0] + k[1] * c + k[2] * (2.0 * c * c - 1.0), k[1] * s + k[2] * 2.0 * s * c);
            re * re + im * im
        };
        10.0 * (power(self.b) / power([1.0, self.a[0], self.a[1]])).log10()
    }
    pub fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        for z in &mut self.z {
            if z.abs() < 1e-25 {
                *z = 0.0;
            }
        }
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

/// Runs each channel through the same filters.
pub fn filtered(audio: &Audio, filters: &[Biquad]) -> Audio {
    let mut both = [filters.to_vec(), filters.to_vec()];
    let run = |(i, s): (usize, &f32)| both[i % 2].iter_mut().fold(*s as f64, |v, f| f.run(v)) as f32;
    let out = audio.samples().iter().enumerate().map(run).collect();
    Audio::new(audio.rate(), out).expect("filters stay finite")
}

/// Scales the difference between left and right.
pub fn widened(audio: &Audio, side_gain_db: f64) -> Audio {
    let k = db_to_gain(side_gain_db);
    let out = audio
        .samples()
        .chunks_exact(2)
        .flat_map(|s| {
            let (m, d) = ((s[0] as f64 + s[1] as f64) / 2.0, k * (s[0] as f64 - s[1] as f64) / 2.0);
            [(m + d) as f32, (m - d) as f32]
        })
        .collect();
    Audio::new(audio.rate(), out).expect("gain stays finite")
}

/// Where the ranges start whose sides can be changed on their own. The bass below stays where it is.
pub const WIDTHS: [f64; 4] = [150.0, EDGES[1], EDGES[2], EDGES[3]];

/// The same, but each range above the bass gets its own share of the change.
pub fn widened_in(audio: &Audio, side_gain_db: f64, ranges: &[f64]) -> Audio {
    // Each shelf adds the step from the range below it.
    let mut below = 0.0;
    let mut shelves: Vec<Biquad> = Vec::new();
    for (hz, share) in WIDTHS.iter().zip(ranges) {
        shelves.push(Biquad::high_shelf(*hz, (share - below) * side_gain_db, audio.rate()));
        below = *share;
    }
    let out = audio
        .samples()
        .chunks_exact(2)
        .flat_map(|s| {
            let (m, d) = ((s[0] as f64 + s[1] as f64) / 2.0, (s[0] as f64 - s[1] as f64) / 2.0);
            let d = shelves.iter_mut().fold(d, |v, f| f.run(v));
            [(m + d) as f32, (m - d) as f32]
        })
        .collect();
    Audio::new(audio.rate(), out).expect("filters stay finite")
}

/// A compressor with a soft knee. One gain for both channels, read from the louder one.
/// Bass under about 80 Hz counts for less, so a kick doesn't pump the whole song.
pub fn compressed(audio: &Audio, c: &Compressor) -> Audio {
    let coefficient = |ms: f64| (-1000.0 / (ms * audio.rate() as f64)).exp();
    let (attack, release) = (coefficient(c.attack_ms), coefficient(c.release_ms));
    let mut ears = [Biquad::low_shelf(80.0, -6.0, audio.rate()), Biquad::low_shelf(80.0, -6.0, audio.rate())];
    let (mut held, mut now) = (0f64, 0f64);
    let out = audio
        .samples()
        .chunks_exact(2)
        .flat_map(|s| {
            let level = ears[0].run(s[0] as f64).abs().max(ears[1].run(s[1] as f64).abs());
            let over = 20.0 * level.max(1e-9).log10() - c.threshold_db;
            let bent = match over {
                o if 2.0 * o <= -c.knee_db => 0.0,
                o if 2.0 * o < c.knee_db => (o + c.knee_db / 2.0).powi(2) / (2.0 * c.knee_db),
                o => o,
            };
            let want = bent * (1.0 - 1.0 / c.ratio);
            // Holding first, then easing in, keeps the gain from following single waves.
            held = want.max(release * held + (1.0 - release) * want);
            now = attack * now + (1.0 - attack) * held;
            let g = db_to_gain(c.makeup_db - now);
            [(s[0] as f64 * g) as f32, (s[1] as f64 * g) as f32]
        })
        .collect();
    Audio::new(audio.rate(), out).expect("gain stays finite")
}

/// Raises the level by `drive_db`, cuts everything over full scale straight off, then lowers it by
/// `compensation_db`. Works at eight times the rate so the corners don't fold back into the music.
pub fn clipped(audio: &Audio, c: &Clipper) -> Audio {
    let (drive, after) = (db_to_gain(c.drive_db) as f32, db_to_gain(c.compensation_db) as f32);
    let rate = audio.rate();
    let out = audio.channels().map(|x| {
        let x: Vec<f32> = x.iter().map(|s| s * drive).collect();
        // Only the stretches near a clipped peak need the higher rate.
        let mut out: Vec<f32> = x.clone();
        let (reach, mut i, mut split) = (256, 0, false);
        while i < x.len() {
            if x[i].abs() < 0.7 {
                i += 1;
                continue;
            }
            let (mut last, mut j) = (i, i);
            while j < x.len() && j - last <= 2 * reach && j - i < rate as usize * 4 {
                if x[j].abs() >= 0.7 {
                    last = j;
                }
                j += 1;
            }
            let (from, to) = (i.saturating_sub(reach), (last + reach).min(x.len()));
            // A long stretch is worked on in pieces. Each piece only changes its own samples.
            let skip = if split { i - from } else { 0 };
            split = j < x.len() && j - last <= 2 * reach;
            let keep = if split { last + 1 - from } else { to - from };
            let fine = channel(&x[from..to], rate, rate * 8);
            let cut: Vec<f32> = fine.iter().map(|s| s.clamp(-1.0, 1.0) - s).collect();
            if cut.iter().any(|v| *v != 0.0) {
                let cut = channel(&cut, rate * 8, rate);
                out[from..to].iter_mut().zip(cut).take(keep).skip(skip).for_each(|(o, v)| *o += v);
            }
            i = last + 1;
        }
        out.iter().map(|s| s * after).collect::<Vec<f32>>()
    });
    Audio::from_channels(rate, &out).expect("clipping stays finite")
}

/// Changes the level or tone of stretches of the song. Each move is done by the time its stretch
/// starts and takes a little longer to let go.
pub fn ridden(audio: &Audio, rides: &[Ride]) -> Audio {
    const IN: f64 = 0.4;
    const OUT: f64 = 0.8;
    let ease = |x: f64| 0.5 - 0.5 * (TAU / 2.0 * x.clamp(0.0, 1.0)).cos();
    let rate = audio.rate() as f64;
    // How much of a move is in place at a moment, from 0 to 1.
    let amount = |r: &Ride, t: f64| {
        let coming = |r: &Ride| ease((t - r.start_seconds + IN) / IN);
        let mut going = ease((r.end_seconds + OUT - t) / OUT);
        for n in rides {
            let gap = n.start_seconds - r.end_seconds;
            if gap.abs() < 0.01 {
                // A part that starts right where this one ends takes over from it.
                going = 1.0 - coming(n);
                break;
            } else if gap > 0.0 && gap < IN + OUT && (r.hands_over || n.hands_over) {
                going = going.min(1.0 - coming(n));
            }
        }
        coming(r) * going
    };
    let mut toned = audio.samples().to_vec();
    for r in rides.iter().filter(|r| !r.bands.is_empty()) {
        // The filters run all the time and only what they change is faded in, so nothing clicks.
        let filters: Vec<Biquad> = r.bands.iter().map(|b| band_filter(b, audio.rate())).collect();
        let (dry, wet) = (audio.samples(), filtered(audio, &filters));
        for (i, o) in toned.iter_mut().enumerate() {
            let part = amount(r, (i / 2) as f64 / rate) as f32;
            if part > 0.0 {
                *o += part * (wet.samples()[i] - dry[i]);
            }
        }
    }
    let out = toned
        .chunks_exact(2)
        .enumerate()
        .flat_map(|(i, s)| {
            let t = i as f64 / rate;
            let db: f64 = rides.iter().map(|r| (r.gain_db + r.level_db) * amount(r, t)).sum();
            let g = if db == 0.0 { 1.0 } else { db_to_gain(db) as f32 };
            [s[0] * g, s[1] * g]
        })
        .collect();
    Audio::new(audio.rate(), out).expect("gain stays finite")
}

/// The filters behind an EQ's settings, leaving out any that do nothing.
pub fn eq_filters(e: &Eq, rate: u32) -> Vec<Biquad> {
    let filters = [
        (e.bell_gain_db, Biquad::bell(e.bell_hz, e.bell_q, e.bell_gain_db, rate)),
        (e.low_mid_gain_db, Biquad::bell(e.low_mid_hz, e.low_mid_q, e.low_mid_gain_db, rate)),
        (e.low_shelf_gain_db, Biquad::low_shelf(e.low_shelf_hz, e.low_shelf_gain_db, rate)),
        (e.high_shelf_gain_db, Biquad::high_shelf(e.high_shelf_hz, e.high_shelf_gain_db, rate)),
    ];
    let more = e.bands.iter().map(|b| (b.gain_db, band_filter(b, rate)));
    let cut = if e.low_cut_hz > 0.0 { low_cut(e.low_cut_hz, rate).to_vec() } else { vec![] };
    let rest = filters.into_iter().chain(more).filter(|f| f.0 != 0.0).map(|f| f.1);
    cut.into_iter().chain(rest).filter(|_| e.enabled).collect()
}

/// Takes away what's below `hz`: 6 dB there, and another 24 for each octave down.
pub fn low_cut(hz: f64, rate: u32) -> [Biquad; 2] {
    [Biquad::high_pass(hz, rate), Biquad::high_pass(hz, rate)]
}

pub fn band_filter(b: &Band, rate: u32) -> Biquad {
    match b.shape {
        Shape::Bell => Biquad::bell(b.hz, b.q, b.gain_db, rate),
        Shape::LowShelf => Biquad::low_shelf_q(b.hz, b.q, b.gain_db, rate),
        Shape::HighShelf => Biquad::high_shelf_q(b.hz, b.q, b.gain_db, rate),
    }
}
