//! What a cutting engineer would want to know before cutting a file.
use crate::audio::Audio;
use crate::describe::percentile;
use crate::dsp::Biquad;

/// Where the bass is judged, and where it's centered when that's needed. Cutters and plants
/// write down anything from 150 to 300 Hz.
pub const BASS_HZ: f64 = 200.0;

/// Bass that pushes the two sides in opposite directions, which can throw the needle.
#[derive(Debug, Clone, PartialEq)]
pub struct OutOfPhase {
    /// Start and end of each place, in seconds.
    pub places: Vec<(f64, f64)>,
    /// How much of the song's bass would go if it were centered.
    pub lost_db: f64,
}

/// Wide bass is fine on a record. This looks for bass where the sides cancel: at least 3 dB
/// more in the difference between them than in their sum.
pub fn bass_out_of_phase(audio: &Audio) -> Option<OutOfPhase> {
    const PER_SECOND: usize = 10;
    let filter = || [Biquad::low_pass(BASS_HZ, audio.rate()), Biquad::low_pass(BASS_HZ, audio.rate())];
    let (mut middle, mut sides) = (filter(), filter());
    let through = |f: &mut [Biquad; 2], x: f32| f.iter_mut().fold(x as f64, |v, q| q.run(v)).powi(2);
    // Energy of the middle, the sides and everything, ten times a second.
    let windows: Vec<[f64; 3]> = audio
        .samples()
        .chunks(audio.rate() as usize / PER_SECOND * 2)
        .map(|w| {
            w.chunks_exact(2).fold([0.0; 3], |[m, s, all], f| {
                let (mid, side) = ((f[0] + f[1]) / 2.0, (f[0] - f[1]) / 2.0);
                [
                    m + through(&mut middle, mid),
                    s + through(&mut sides, side),
                    all + (mid * mid + side * side) as f64,
                ]
            })
        })
        .collect();
    let bass: Vec<f64> = windows.iter().map(|w| w[0] + w[1]).collect();
    let usual = windows.iter().map(|w| w[2]).sum::<f64>() / windows.len().max(1) as f64;
    // Quiet rumble can't hurt a cut.
    let enough = (percentile(&bass, 0.95) * 0.01).max(usual * 0.01);
    let mut places: Vec<(usize, usize, usize)> = Vec::new();
    for (i, w) in windows.iter().enumerate() {
        if bass[i] <= enough || w[1] < w[0] * 2.0 {
            continue;
        }
        match places.last_mut() {
            Some((_, end, count)) if i - *end <= PER_SECOND => (*end, *count) = (i + 1, *count + 1),
            _ => places.push((i, i + 1, 1)),
        }
    }
    places.retain(|p| p.2 >= 2);
    if places.is_empty() {
        return None;
    }
    let per = PER_SECOND as f64;
    let kept: f64 = windows.iter().map(|w| w[0]).sum();
    Some(OutOfPhase {
        places: places.iter().map(|p| (p.0 as f64 / per, p.1 as f64 / per)).collect(),
        lost_db: 10.0 * (bass.iter().sum::<f64>() / kept.max(1e-20)).log10(),
    })
}

/// Times of the three strongest bursts between 5 and 10 kHz, where S sounds are, if they rise
/// at least 6 dB above what's usual in the song. It can't tell an S from a cymbal.
pub fn s_sounds(audio: &Audio) -> Vec<f64> {
    const PER_SECOND: usize = 20;
    let rate = audio.rate();
    let band = || {
        [
            Biquad::high_pass(5000.0, rate),
            Biquad::high_pass(5000.0, rate),
            Biquad::low_pass(10_000.0, rate),
            Biquad::low_pass(10_000.0, rate),
        ]
    };
    let mut filters = [band(), band()];
    let windows: Vec<f64> = audio
        .samples()
        .chunks(rate as usize / PER_SECOND * 2)
        .map(|w| {
            let through =
                |(i, s): (usize, &f32)| filters[i % 2].iter_mut().fold(*s as f64, |v, q| q.run(v)).powi(2);
            w.iter().enumerate().map(through).sum()
        })
        .collect();
    let loudest = windows.iter().copied().fold(0.0, f64::max);
    let sounding: Vec<f64> = windows.iter().copied().filter(|w| *w > loudest * 1e-5).collect();
    let usual = percentile(&sounding, 0.5);
    // Too quiet to matter next to the rest of the song.
    let all: f64 = audio.samples().iter().map(|s| (*s as f64).powi(2)).sum();
    let enough = (usual * 4.0).max(all / windows.len().max(1) as f64 * 1e-3);
    let mut order: Vec<usize> = (0..windows.len()).filter(|i| windows[*i] > enough).collect();
    order.sort_by(|a, b| windows[*b].total_cmp(&windows[*a]));
    let mut found: Vec<usize> = Vec::new();
    for i in order {
        if found.len() < 3 && found.iter().all(|f| f.abs_diff(i) >= 2 * PER_SECOND) {
            found.push(i);
        }
    }
    found.sort_unstable();
    found.into_iter().map(|i| i as f64 / PER_SECOND as f64).collect()
}
