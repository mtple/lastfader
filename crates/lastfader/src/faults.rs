//! Faults in a file that no mastering can fix, reported only when they're clear.
//! A false alarm costs a musician more than a miss, so each check looks for a pattern that
//! music, limiters and effects don't make. Every limit here is a judgement.
use crate::audio::Audio;
use crate::describe::{clock, list, percentile, Finding};
use crate::dsp::Biquad;
use rustfft::{num_complex::Complex, FftPlanner};

/// Nothing but dither stays under this, about -80 dB.
const SILENT: f32 = 1e-4;
const SIDES: [&str; 2] = ["left", "right"];

/// Everything that's clearly wrong with a file as it was exported. Pass the samples before any
/// resampling, which rounds off clipped tops and dropouts. `channels` is what the file had.
pub fn faults(audio: &Audio, channels: u16) -> Vec<Finding> {
    let sides = [side(audio, 0), side(audio, 1)];
    let Some(start) = first_sound(audio) else { return vec![] };
    let mut out = Vec::new();
    let heard = if channels == 1 { &sides[..1] } else { &sides };
    if channels == 2 {
        out.extend(between_sides(audio, &sides));
        out.extend(missing_side(&sides, audio.rate()));
    }
    out.extend(dropouts(heard, audio.rate()));
    out.extend(clicks(heard, audio.rate()));
    out.extend(clipping(heard, audio.rate()));
    out.extend(offset(heard, audio.rate()));
    if start >= 3.0 {
        let text = format!(
            "There are {start:.0} seconds of silence before the music. Trim it before release: at least one distributor refuses files with more than 10."
        );
        out.push(fault("silence at the start", text).between(0.0, start));
    }
    out.extend(lossy(audio));
    out
}

fn fault(name: &str, text: String) -> Finding {
    Finding { fault: Some(name.into()), ..Finding::new("fault", 0.0, text) }
}

/// For a file that is one of those, whether or not its highs show it.
pub fn lossy_copy(what: &str) -> Finding {
    let text = format!("This is {what}, which leaves out part of the sound to save space. If there's a WAV from the mix session, use that. If not, carry on, and don't expect much from lifting the very top.");
    fault("lossy copy", text)
}

fn side(audio: &Audio, c: usize) -> Vec<f32> {
    audio.samples().iter().skip(c).step_by(2).copied().collect()
}
fn energy(x: &[f32]) -> f64 {
    x.iter().map(|v| (*v as f64).powi(2)).sum()
}
fn rms(x: &[f32]) -> f64 {
    (energy(x) / x.len().max(1) as f64).sqrt()
}
fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}
fn first_sound(audio: &Audio) -> Option<f64> {
    let at = audio.samples().iter().position(|s| s.abs() >= 0.0003)?;
    Some((at / 2) as f64 / audio.rate() as f64)
}

/// A time to a tenth of a second, for something short.
fn moment(seconds: f64) -> String {
    let tenths = (seconds * 10.0).floor() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

/// A silent side, two identical sides, or one side upside down.
fn between_sides(audio: &Audio, [l, r]: &[Vec<f32>; 2]) -> Option<Finding> {
    let (el, er) = (energy(l), energy(r));
    for (quiet, loud, c) in [(el, er, 0), (er, el, 1)] {
        if quiet < loud * 1e-5 {
            let text = format!(
                "The {} side is silent, and everything comes from the {}. Check the pan and export settings, then export again.",
                SIDES[c],
                SIDES[1 - c]
            );
            return Some(fault("silent side", text));
        }
    }
    let apart: Vec<f32> = l.iter().zip(r).map(|(x, y)| x - y).collect();
    if peak(&apart) < 1.5 * SILENT && energy(&apart) < (el + er) * 1e-6 {
        let text = "Both sides are identical, so it's mono and width settings will do nothing. If you mixed it in stereo, check the export settings.";
        return Some(fault("identical sides", text.into()));
    }
    let alike = |l: &[f32], r: &[f32]| {
        let both: f64 = l.iter().zip(r).map(|(x, y)| *x as f64 * *y as f64).sum();
        both / (energy(l) * energy(r)).sqrt().max(1e-20)
    };
    let through = |x: &[f32], f: Biquad| -> Vec<f32> {
        let mut f = [f.clone(), f];
        x.iter().map(|v| f.iter_mut().fold(*v as f64, |v, q| q.run(v)) as f32).collect()
    };
    let part = |f: Biquad| (through(l, f.clone()), through(r, f));
    let (low, high) =
        (part(Biquad::low_pass(200.0, audio.rate())), part(Biquad::high_pass(300.0, audio.rate())));
    let has_bass = energy(&low.0) + energy(&low.1) > (el + er) * 0.003;
    let (bass, rest) = (alike(&low.0, &low.1), alike(&high.0, &high.1));
    // Widening effects can turn the highs against each other. They leave the bass alone.
    if rest <= -0.3 && if has_bass { bass <= -0.5 } else { rest <= -0.7 } {
        let text = "One side is upside down against the other, so they cancel: it sounds hollow, and much of it vanishes on one speaker. Flip the polarity of one side in the mix and export again, or Last Fader can flip it here, which is just as good and loses nothing. Ask which they'd like. (Here: change, with --set flip.enabled=true)";
        return Some(fault("upside down", text.into()));
    }
    (has_bass && bass <= -0.7).then(|| {
        let text = "The bass is upside down between the sides, so it cancels on one speaker and can make a record skip. Flip the polarity of one side of the bass in the mix, or make it mono.";
        fault("upside down", text.into()).on(&["low end"])
    })
}

/// Whether this is about a whole side upside down, which `flip` repairs. It can't repair only the bass.
pub fn whole_side(f: &Finding) -> bool {
    f.fault.as_deref() == Some("upside down") && f.range.is_empty()
}

/// Whether one whole side is upside down.
pub fn upside_down(audio: &Audio) -> bool {
    between_sides(audio, &audio.channels()).is_some_and(|f| whole_side(&f))
}

/// Stretches where one side cuts out and the other plays on. A part that fades out, or one
/// that was only ever on one side, is an arrangement.
fn missing_side(sides: &[Vec<f32>; 2], rate: u32) -> Option<Finding> {
    let per = rate as usize / 100;
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    for c in 0..2 {
        let (gone, other) = (&sides[c], &sides[1 - c]);
        for (from, to) in silences(gone) {
            let before = from.saturating_sub(rate as usize)..from;
            if to - from < rate as usize / 2 || before.len() < rate as usize / 2 {
                continue;
            }
            let was = rms(&gone[before.clone()]);
            let cut = rms(&gone[from - per..from]) > was * 0.25;
            let level = |r: std::ops::Range<usize>| rms(&other[r]);
            let steady = level(from..to) > level(before.clone()) * 0.3;
            if was > 0.01 && was > level(before) * 0.25 && cut && steady {
                found.push((from, to, c));
            }
        }
    }
    // More than a few is an effect, such as panning in time.
    if found.is_empty() || found.len() > 4 {
        return None;
    }
    found.sort_unstable();
    let at = |frame: usize| frame as f64 / rate as f64;
    let places = list(found.iter().map(|(from, to, c)| {
        let seconds = at(to - from);
        // Clock times alone would say "from 0:38 to 0:38".
        if seconds < 2.0 {
            return format!("the {} side at {}, for {seconds:.1} seconds", SIDES[*c], clock(at(*from)));
        }
        format!("the {} side from {} to {}", SIDES[*c], clock(at(*from)), clock(at(*to)))
    }));
    let text = format!(
        "One side cuts out while the other keeps playing: {places}. Listen there, and export again if it isn't on purpose."
    );
    let (from, to, _) = found.iter().max_by_key(|f| f.1 - f.0)?;
    Some(fault("missing side", text).between(at(*from), at(*to)))
}

/// Runs of digital silence, at least a millisecond long at 48 kHz.
fn silences(x: &[f32]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = None;
    for (i, s) in x.iter().chain(&[1.0]).enumerate() {
        match (s.abs() < SILENT, from) {
            (true, None) => from = Some(i),
            (false, Some(f)) => {
                if i - f >= 48 {
                    out.push((f, i));
                }
                from = None;
            }
            _ => {}
        }
    }
    out
}

/// Joins events closer than `gap` frames.
fn group(mut at: Vec<usize>, gap: usize) -> Vec<Vec<usize>> {
    at.sort_unstable();
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in at {
        match out.last_mut() {
            Some(g) if i - g[g.len() - 1] < gap => g.push(i),
            _ => out.push(vec![i]),
        }
    }
    out
}

/// A lost buffer: the sound stops dead, then carries on at the same level within 60 ms.
/// Pauses on purpose are longer, and stutter effects come in rows.
fn dropouts(sides: &[Vec<f32>], rate: u32) -> Option<Finding> {
    let ms = |n: usize| n * rate as usize / 1000;
    let mut at = Vec::new();
    for x in sides {
        for (from, to) in silences(x) {
            if to - from > ms(60) || from < ms(50) || to + ms(50) > x.len() {
                continue;
            }
            let (before, after) = (rms(&x[from - ms(50)..from]), rms(&x[to..to + ms(50)]));
            let abrupt = peak(&x[from - ms(2)..from]) as f64 > before * 0.3
                && peak(&x[to..to + ms(2)]) as f64 > after * 0.3;
            if before.min(after) > 0.01 && (0.4..2.5).contains(&(before / after)) && abrupt {
                at.push(from);
            }
        }
    }
    let mut places: Vec<usize> = group(at, ms(20)).iter().map(|g| g[0]).collect();
    let all = places.clone();
    places.retain(|p| all.iter().filter(|q| p.abs_diff(**q) < rate as usize).count() < 4);
    sudden("dropout", places, rate, |times| {
        format!("The sound drops to nothing for a moment at {times}. That's usually an export glitch, so export again and check there.")
    })
}

/// A jump in the wave that's over within a few samples, with smooth music on both sides.
/// Hits, noise and buzzy synths all keep going, and crackle samples click all the time.
fn clicks(sides: &[Vec<f32>], rate: u32) -> Option<Finding> {
    let ms = |n: usize| n * rate as usize / 1000;
    let mut at = Vec::new();
    for x in sides {
        // How far each sample is from a straight line through its neighbors.
        let bend: Vec<f32> = (0..x.len())
            .map(|i| if i == 0 || i + 1 >= x.len() { 0.0 } else { (x[i + 1] - 2.0 * x[i] + x[i - 1]).abs() })
            .collect();
        for i in ms(20)..x.len().saturating_sub(ms(20)) {
            let b = bend[i];
            if b < 0.1 || b < bend[i - 1] || b < bend[i + 1] {
                continue;
            }
            // The bigger the jump, the surer it is.
            let calm = b / if b > 0.4 { 8.0 } else { 20.0 };
            if peak(&bend[i - ms(2)..i - 4]) > calm || peak(&bend[i + 5..i + ms(2)]) > calm {
                continue;
            }
            let (before, after) = (rms(&x[i - ms(20)..i - 4]), rms(&x[i + 5..i + ms(20)]));
            if before.min(after) > 0.003 && (0.25..4.0).contains(&(before / after)) {
                at.push(i);
            }
        }
    }
    at.sort_unstable();
    at.dedup_by(|b, a| *b - *a < 8);
    let places = group(at, ms(50)).into_iter().filter(|g| g.len() < 3).map(|g| g[0]).collect();
    sudden("click", places, rate, |times| {
        format!("The wave jumps at {times}, which you'd hear as a click. Check there for a bad edit or an export glitch.")
    })
}

/// Reports a few sudden events. A lot of them is part of the sound.
fn sudden(name: &str, places: Vec<usize>, rate: u32, text: impl Fn(String) -> String) -> Option<Finding> {
    if places.is_empty() || places.len() > 8 {
        return None;
    }
    let at = |i: usize| i as f64 / rate as f64;
    let times = list(places.iter().map(|p| moment(at(*p))));
    Some(fault(name, text(times)).between(at(places[0]), at(places[0])))
}

/// How far under a flat top a sample can be and still belong to it: room for the dither in a 16-bit file.
pub(crate) const FLAT: f32 = 1.3e-4;

/// The level one side was cut at, if it's clipped.
pub(crate) fn cut_at(x: &[f32], rate: u32) -> Option<f32> {
    clipped(&flat_tops(x, rate), x, rate).then(|| peak(x))
}

/// Runs of samples at the highest level of one side, as (first, how many). Round peaks don't count.
fn flat_tops(x: &[f32], rate: u32) -> Vec<(usize, usize)> {
    let top = peak(x);
    let mut runs = Vec::new();
    if top < 0.1 {
        return runs;
    }
    let mut i = 0;
    while i < x.len() {
        if x[i].abs() < top - FLAT {
            i += 1;
            continue;
        }
        let sign = x[i].signum();
        let len = x[i..].iter().take_while(|s| **s * sign >= top - FLAT).count();
        let (from, to) = (i, i + len);
        i = to;
        let far = (len / 2).max(2);
        if len < shortest(rate) / 2 || from < far + 1 || to + far + 1 > x.len() {
            continue;
        }
        let edge = |step: usize, near: usize, next: usize| {
            let drop = top - x[step] * sign;
            // A round peak falls away slowly. A square wave jumps to the other side, and
            // a bit-crushed one moves in steps.
            drop > FLAT * 10.0 && x[near] * sign > -0.9 * top && (x[near] - x[next]).abs() > FLAT
        };
        if edge(from - far, from - 1, from - 2) && edge(to + far - 1, to, to + 1) {
            runs.push((from, len));
        }
    }
    runs
}

/// An eighth of a millisecond.
fn shortest(rate: u32) -> usize {
    rate as usize / 8000
}

/// A very fast limiter leaves a few short flat spots too. Clipping leaves longer ones, or so many that
/// flat tops hold ten times more samples than the levels just under them.
fn clipped(runs: &[(usize, usize)], x: &[f32], rate: u32) -> bool {
    let Some(longest) = runs.iter().map(|r| r.1).max() else { return false };
    let top = peak(x);
    let step = (top * 0.001).max(FLAT);
    let flat: usize = runs.iter().map(|r| r.1).sum();
    let under = x.iter().filter(|s| (top - 2.0 * step..top - step).contains(&s.abs())).count();
    longest >= shortest(rate) * 2 || flat > 10 * under.max(1)
}

/// Wave tops cut flat at the loudest level of a side.
fn clipping(sides: &[Vec<f32>], rate: u32) -> Option<Finding> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for x in sides {
        let flat = flat_tops(x, rate);
        if clipped(&flat, x, rate) {
            runs.extend(flat);
        }
    }
    if runs.is_empty() {
        return None;
    }
    runs.sort_unstable();
    let mut places: Vec<(usize, usize, usize)> = Vec::new();
    for (at, len) in runs {
        match places.last_mut() {
            Some((_, end, stuck)) if at - *end < rate as usize / 4 => (*end, *stuck) = (at, *stuck + len),
            _ => places.push((at, at, len)),
        }
    }
    let n = places.len();
    places.sort_by_key(|p| std::cmp::Reverse(p.2));
    let worst = places[0].0 as f64 / rate as f64;
    let mut times: Vec<f64> = Vec::new();
    for (at, _, _) in places {
        let t = at as f64 / rate as f64;
        if times.len() < 3 && times.iter().all(|u| (u - t).abs() >= 2.0) {
            times.push(t);
        }
    }
    times.sort_by(f64::total_cmp);
    let times = list(times.iter().map(|t| clock(*t)));
    let places = if n == 1 { format!("at {times}") } else { format!("in {n} places, worst around {times}") };
    let text = format!(
        "It's clipped {places}: the tops of the waves are cut flat, which adds distortion. If that isn't the sound you want, turn the mix bus down and export again. If that's not possible, --set declip.enabled=true rebuilds the tops by guessing."
    );
    Some(fault("clipping", text).between(worst, worst))
}

/// A wave that sits off center all the way through.
fn offset(sides: &[Vec<f32>], rate: u32) -> Option<Finding> {
    let mean = |x: &[f32]| x.iter().map(|v| *v as f64).sum::<f64>() / x.len().max(1) as f64;
    let off = |x: &Vec<f32>| {
        let all = mean(x);
        let same = |m: f64| (0.6..1.4).contains(&(m / all));
        let steady = x.chunks_exact((x.len() / 8).max(1)).all(|p| same(mean(p)));
        // A drum can lean one way while it rings. An offset is still there in between.
        let moments: Vec<f64> = x.chunks(rate as usize / 8).map(mean).collect();
        if all.abs() >= 0.01 && steady && same(percentile(&moments, 0.5)) {
            all.abs()
        } else {
            0.0
        }
    };
    let most = sides.iter().map(off).fold(0.0, f64::max);
    (most > 0.0).then(|| {
        let text = format!(
            "The wave sits off center by {:.1}% the whole way through. That wastes level and can click at edits. Remove the DC offset in the mix and export again. If that's not possible, --set eq.enabled=true --set eq.low_cut_hz=10 takes it out, far below what anyone hears.",
            most * 100.0
        );
        fault("constant offset", text)
    })
}

/// Lossy encoders cut everything above a point between about 16 and 19 kHz, so steeply that
/// no ordinary filter does the same. A dark mix fades out instead.
fn lossy(audio: &Audio) -> Option<Finding> {
    const DROP_DB: f64 = 30.0;
    let rate = audio.rate() as f64;
    let size = ((rate / 12.0) as usize).next_power_of_two();
    let frames = audio.frames();
    if frames < size * 20 {
        return None;
    }
    let fft = FftPlanner::<f32>::new().plan_fft_forward(size);
    let mut power = vec![0f64; size / 2];
    let looks = (frames / size).min(600);
    let mut buffer = vec![Complex::default(); size];
    for k in 0..looks {
        let start = (frames - size) / looks * k;
        for (i, (c, s)) in buffer.iter_mut().zip(audio.samples()[start * 2..].chunks_exact(2)).enumerate() {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos();
            *c = Complex::new(s[0] * w, s[1] * w);
        }
        fft.process(&mut buffer);
        for (i, p) in power.iter_mut().enumerate().skip(1) {
            *p += (buffer[i].norm_sqr() + buffer[size - i].norm_sqr()) as f64;
        }
    }
    let spectrum: Vec<f64> = power.iter().map(|p| 10.0 * p.max(1e-20).log10()).collect();
    let part = |from: f64, to: f64, p: f64| {
        let bin = |hz: f64| ((hz / rate * size as f64) as usize).min(size / 2);
        percentile(&spectrum[bin(from)..bin(to)], p)
    };
    let top = rate.min(48_000.0) / 2.0 - 400.0;
    let drop = |hz: f64| part(hz - 1200.0, hz - 300.0, 0.5) - part(hz + 300.0, top, 0.95);
    let drops: Vec<(f64, f64)> = (156..=193).map(|h| h as f64 * 100.0).map(|hz| (hz, drop(hz))).collect();
    let most = drops.iter().map(|d| d.1).fold(f64::NEG_INFINITY, f64::max);
    let edge = drops.iter().find(|d| d.1 >= most - 3.0)?.0;
    // Just below the edge the spectrum has to look ordinary, not already on its way down.
    let falling = part(edge - 1800.0, edge - 1200.0, 0.5) - part(edge - 900.0, edge - 300.0, 0.5);
    (most >= DROP_DB && falling < 10.0).then(|| {
        let text = format!(
            "The highs stop dead at about {:.0} kHz, as they do in an MP3 or another lossy copy. If there's a WAV from the mix session, use that. If not, carry on, and don't expect much from lifting the very top.",
            edge / 1000.0
        );
        fault("lossy copy", text)
    })
}
