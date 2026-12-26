//! Estimates how much of a limiter's work can be heard. It lines a file up with what it was made
//! from, takes away EQ, level and slow gain moves, and asks how much of the rest the music covers.
//! It's a model, not a listener. The words in `verdict` come from one listener and nine songs.
use crate::audio::Audio;
use rustfft::{num_complex::Complex, FftPlanner};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

type C = Complex<f64>;
const SIZE: usize = 2048;
const HOP: usize = SIZE / 4;
/// Band edges in Hz, about as wide as the ear's own.
const EDGES: [f64; 26] = [
    20.0, 60.0, 120.0, 200.0, 300.0, 400.0, 510.0, 630.0, 770.0, 920.0, 1080.0, 1270.0, 1480.0, 1720.0,
    2000.0, 2320.0, 2700.0, 3150.0, 3700.0, 4400.0, 5300.0, 6400.0, 7700.0, 9500.0, 12000.0, 15500.0,
];
const BANDS: usize = EDGES.len() - 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Harm {
    /// 0 is hidden. Around 0.01 a careful listener may start to notice.
    pub heard: f64,
    /// Where it's most likely to be heard, and how much there.
    pub worst_at_seconds: f64,
    pub worst: f64,
}

impl Harm {
    pub fn verdict(&self) -> &'static str {
        match self.heard {
            h if h < 0.008 => "hidden",
            h if h < 0.03 => "slight",
            h if h < 0.08 => "noticeable",
            _ => "heavy",
        }
    }
}

/// Compares `after` with `before`. They have to be the same length and lined up.
pub fn harm(before: &Audio, after: &Audio) -> Harm {
    let rate = before.rate() as f64;
    let fft = FftPlanner::new().plan_fft_forward(SIZE);
    let window: Vec<f64> = (0..SIZE).map(|i| 0.5 - 0.5 * (TAU * i as f64 / SIZE as f64).cos()).collect();
    let frames = (before.frames().min(after.frames()).saturating_sub(SIZE)) / HOP + 1;
    let half = SIZE / 2 + 1;
    let mut scratch = vec![C::default(); fft.get_inplace_scratch_len()];
    let mut spectrum = |a: &Audio, f: usize| -> [Vec<C>; 2] {
        let mut buf = vec![C::default(); SIZE];
        for (i, v) in buf.iter_mut().enumerate() {
            let j = 2 * (f * HOP + i);
            if let (Some(l), Some(r)) = (a.samples().get(j), a.samples().get(j + 1)) {
                *v = C::new(*l as f64, *r as f64) * window[i];
            }
        }
        fft.process_with_scratch(&mut buf, &mut scratch);
        let mut both = [vec![C::default(); half], vec![C::default(); half]];
        for k in 0..half {
            let (a, b) = (buf[k], buf[(SIZE - k) % SIZE].conj());
            both[0][k] = (a + b) * 0.5;
            both[1][k] = C::new(0.0, -0.5) * (a - b);
        }
        both
    };
    // One EQ for the whole song. Every fourth frame is plenty to work it out.
    let mut cross = [vec![C::default(); half], vec![C::default(); half]];
    let mut own = [vec![1e-9f64; half], vec![1e-9f64; half]];
    for f in (0..frames).step_by(4) {
        let (a, b) = (spectrum(before, f), spectrum(after, f));
        for c in 0..2 {
            for k in 0..half {
                cross[c][k] += b[c][k] * a[c][k].conj();
                own[c][k] += a[c][k].norm_sqr();
            }
        }
    }
    let eq = [0, 1].map(|c| cross[c].iter().zip(&own[c]).map(|(x, e)| x / e).collect::<Vec<C>>());
    // One slow gain for each channel, about 0.4 seconds wide.
    let mut gains = [vec![], vec![]];
    for f in 0..frames {
        let (a, b) = (spectrum(before, f), spectrum(after, f));
        for c in 0..2 {
            let (mut top, mut bottom) = (0.0, 1e-9);
            for k in 0..half {
                let p = a[c][k] * eq[c][k];
                top += (b[c][k] * p.conj()).re;
                bottom += p.norm_sqr();
            }
            gains[c].push(top / bottom);
        }
    }
    let reach = (0.2 * rate / HOP as f64) as usize;
    let shape: Vec<f64> =
        (0..=2 * reach).map(|i| 0.5 - 0.5 * (TAU * (i + 1) as f64 / (2 * reach + 2) as f64).cos()).collect();
    let sum: f64 = shape.iter().sum();
    let slow = gains.map(|g| {
        let at = |i: isize| g[i.clamp(0, g.len() as isize - 1) as usize];
        (0..g.len() as isize)
            .map(|i| {
                shape.iter().enumerate().map(|(k, w)| w * at(i + k as isize - reach as isize)).sum::<f64>()
                    / sum
            })
            .collect::<Vec<f64>>()
    });
    let band: Vec<Option<usize>> = (0..half)
        .map(|k| {
            let hz = k as f64 * rate / SIZE as f64;
            (0..BANDS).find(|b| hz >= EDGES[*b] && hz < EDGES[*b + 1])
        })
        .collect();
    // Sounds cover their neighbours: 10 dB less for each band up, 27 dB for each band down.
    let cover = |to: usize, from: usize| {
        let d = to as f64 - from as f64;
        10f64.powf(if d >= 0.0 { -d } else { 2.7 * d } - 1.4)
    };
    let cover: Vec<Vec<f64>> = (0..BANDS).map(|t| (0..BANDS).map(|f| cover(t, f)).collect()).collect();
    let mut heard = Vec::with_capacity(frames);
    #[allow(clippy::needless_range_loop)] // `f` is a place in both files, not only in `slow`.
    for f in 0..frames {
        let (a, b) = (spectrum(before, f), spectrum(after, f));
        let (mut sound, mut left) = ([0f64; BANDS], [0f64; BANDS]);
        for c in 0..2 {
            for (k, at) in band.iter().enumerate() {
                if let Some(i) = at {
                    sound[*i] += b[c][k].norm_sqr();
                    left[*i] += (b[c][k] - a[c][k] * eq[c][k] * slow[c][f]).norm_sqr();
                }
            }
        }
        let score = (0..BANDS)
            .map(|t| {
                let covered: f64 = cover[t].iter().zip(&sound).map(|(w, s)| w * s).sum();
                (1.0 + left[t] / (covered + 1e-9)).log10()
            })
            .sum::<f64>()
            / BANDS as f64;
        heard.push((sound.iter().sum::<f64>(), score));
    }
    let middle = crate::describe::percentile(&heard.iter().map(|h| h.0).collect::<Vec<_>>(), 0.5);
    let playing = |h: &(f64, f64)| h.0 > middle * 0.03;
    let count = heard.iter().filter(|h| playing(h)).count().max(1);
    let second = (rate / HOP as f64) as usize;
    let mean = |w: &[(f64, f64)]| w.iter().filter(|h| playing(h)).map(|h| h.1).sum::<f64>() / w.len() as f64;
    let (at, worst) = heard
        .chunks(second)
        .map(mean)
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .unwrap_or((0, 0.0));
    let round = |v: f64| (v * 1e4).round() / 1e4;
    Harm {
        heard: round(heard.iter().filter(|h| playing(h)).map(|h| h.1).sum::<f64>() / count as f64),
        worst_at_seconds: (at * second * HOP) as f64 / rate,
        worst: round(worst),
    }
}
