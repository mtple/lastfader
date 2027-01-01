//! Describes a song section by section, so an agent has something to go on
//! when a musician says "the chorus feels small" or "the snare got soft".
use crate::audio::Audio;
use crate::dsp::Biquad;
use crate::error::Result;
use crate::meter::loudness;
use crate::styles::Style;
use rustfft::{num_complex::Complex, FftPlanner};
use serde::{Deserialize, Serialize};

/// Band edges in Hz: low, low-mids, mids, upper-mids and highs.
pub(crate) const EDGES: [f64; 4] = [120.0, 500.0, 2000.0, 6000.0];
pub const BANDS: [&str; 5] = ["low end", "low-mids", "mids", "upper-mids", "highs"];
/// Narrower ranges in Hz, each about one thing people hear. Musicians call too much body muddy
/// and too much of the next one up boxy, and the five bands above can't tell those apart.
pub const RANGES: [(&str, f64, f64); 7] = [
    ("low end", 20.0, 120.0),
    ("body", 120.0, 300.0),
    ("boxy range", 300.0, 700.0),
    ("nasal range", 700.0, 2000.0),
    ("bite", 2000.0, 5000.0),
    ("sizzle", 5000.0, 10_000.0),
    ("air", 10_000.0, 20_000.0),
];
const WINDOWS_PER_SECOND: usize = 100;
/// `RANGES` are read half as often.
const RANGE_WINDOWS: usize = 2;
const MIN_SECTION_SECONDS: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Section {
    pub number: usize,
    pub start_seconds: f64,
    pub end_seconds: f64,
}

impl Section {
    pub fn label(&self) -> String {
        format!("section {} ({} to {})", self.number, clock(self.start_seconds), clock(self.end_seconds))
    }
}

pub fn clock(seconds: f64) -> String {
    let s = seconds.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Joins times or places the way people write them: "0:12, 1:03 and 2:20".
pub fn list(items: impl Iterator<Item = String>) -> String {
    let all: Vec<String> = items.collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

/// Readings for one stretch of audio. Decibels, rounded to 0.1.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Reading {
    pub loudness_lufs: Option<f64>,
    /// How far the hits rise above the sound around them.
    pub punch_db: f64,
    /// How far low hits, such as a kick, rise above the bass around them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_hits_db: Option<f64>,
    /// How far peaks rise above the loudness. Lower is denser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peaks_over_loudness_db: Option<f64>,
    /// How far apart loud and quiet moments are, a tenth of a second at a time. Lower is more even.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_swing_db: Option<f64>,
    /// Each band against the song's loudness: low end, low-mids, mids, upper-mids, highs.
    pub tone_db: [f64; 5],
    /// The same for an ordinary moment, so a few harsh hits don't count as brightness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usual_tone_db: Option<[f64; 5]>,
    /// Like `tone_db`, in `RANGES`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranges_db: Option<[f64; 7]>,
    /// The same for an ordinary moment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usual_ranges_db: Option<[f64; 7]>,
    /// How far the upper-mids jump above their own average. High values can sound harsh.
    pub upper_mid_spikes_db: f64,
    /// Side level against mid level above 150 Hz. Closer to 0 is wider.
    pub width_db: f64,
    /// The same, below 150 Hz.
    pub bass_width_db: f64,
    /// How hard the limiter works in the busiest 1% of moments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limiting_db: Option<f64>,
    /// Average compressor reduction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compression_db: Option<f64>,
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
fn db(e: f64) -> f64 {
    10.0 * e.max(1e-14).log10()
}
pub fn percentile(values: &[f64], p: f64) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    v.get(((v.len().max(1) - 1) as f64 * p).round() as usize).copied().unwrap_or(0.0)
}

#[derive(Clone, Copy, Default)]
struct Window {
    total: f64,
    bands: [f64; 5],
    mid: f64,
    side: f64,
    bass_mid: f64,
    bass_side: f64,
    /// Below 60 Hz.
    deep: f64,
}

/// Energies every 10 ms. Work it out once, then read any section from it.
pub struct Profile<'a> {
    audio: &'a Audio,
    windows: Vec<Window>,
    ranges: Vec<[f64; 7]>,
}

/// Energy in some of `RANGES`, for every second window. Low sounds need a long look to tell them
/// apart. High ones need a short one, or a cymbal spreads into the quiet moments around it.
fn ranges(audio: &Audio, which: std::ops::Range<usize>) -> Vec<[f64; 7]> {
    let rate = audio.rate() as usize;
    let look = if which.start == 0 { rate / 12 } else { rate / 47 };
    let (size, hop) = (look.next_power_of_two(), rate / WINDOWS_PER_SECOND * RANGE_WINDOWS);
    let fft = FftPlanner::<f32>::new().plan_fft_forward(size);
    let shape: Vec<f32> =
        (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos()).collect();
    let scale = 1.0 / (size as f64 * shape.iter().map(|w| (*w as f64).powi(2)).sum::<f64>());
    let bins: Vec<Option<usize>> = (0..size)
        .map(|k| {
            let hz = k.min(size - k) as f64 * rate as f64 / size as f64;
            which.clone().find(|i| (RANGES[*i].1..RANGES[*i].2).contains(&hz))
        })
        .collect();
    let mut buffer = vec![Complex::default(); size];
    let mut work = vec![Complex::default(); fft.get_inplace_scratch_len()];
    (0..audio.frames().div_ceil(hop))
        .map(|t| {
            // Left and right as one complex signal, centered on the window.
            let first = (t * hop + hop / 2) as isize - (size / 2) as isize;
            for (i, (c, w)) in buffer.iter_mut().zip(&shape).enumerate() {
                let at = first + i as isize;
                let frame = usize::try_from(at).ok().and_then(|a| audio.samples().get(a * 2..a * 2 + 2));
                *c = frame.map_or(Complex::default(), |s| Complex::new(s[0] * w, s[1] * w));
            }
            fft.process_with_scratch(&mut buffer, &mut work);
            let mut e = [0.0; 7];
            for (c, bin) in buffer.iter().zip(&bins) {
                if let Some(b) = bin {
                    e[*b] += c.norm_sqr() as f64 * scale;
                }
            }
            e
        })
        .collect()
}

impl<'a> Profile<'a> {
    pub fn new(audio: &'a Audio) -> Self {
        let rate = audio.rate();
        let size = rate as usize / WINDOWS_PER_SECOND * 2;
        // Two passes each way give clean band edges.
        let chain = |b: usize| -> Vec<Biquad> {
            let mut f = Vec::new();
            if b > 0 {
                f.extend(vec![Biquad::high_pass(EDGES[b - 1], rate); 2]);
            }
            if b < 4 {
                f.extend(vec![Biquad::low_pass(EDGES[b], rate); 2]);
            }
            f
        };
        let through = |f: &mut Vec<Biquad>, x: f64| f.iter_mut().fold(x, |v, q| q.run(v));
        let band = |b: usize| -> Vec<f64> {
            let mut f = [chain(b), chain(b)];
            let energy = |w: &[f32]| {
                w.iter().enumerate().map(|(i, s)| through(&mut f[i % 2], *s as f64).powi(2)).sum::<f64>()
            };
            audio.samples().chunks(size).map(energy).collect()
        };
        let rest = || -> Vec<Window> {
            let mut bass = [vec![Biquad::low_pass(150.0, rate); 2], vec![Biquad::low_pass(150.0, rate); 2]];
            let mut deep = vec![Biquad::low_pass(60.0, rate); 2];
            let window = |w: &[f32]| {
                let mut e = Window::default();
                for s in w.chunks_exact(2) {
                    let (l, r) = (s[0] as f64, s[1] as f64);
                    let (m, d) = ((l + r) / 2.0, (l - r) / 2.0);
                    e.total += l * l + r * r;
                    e.mid += m * m;
                    e.side += d * d;
                    e.bass_mid += through(&mut bass[0], m).powi(2);
                    e.deep += through(&mut deep, m).powi(2);
                    e.bass_side += through(&mut bass[1], d).powi(2);
                }
                e
            };
            audio.samples().chunks(size).map(window).collect()
        };
        // The filters are slow and don't depend on each other.
        let (windows, ranges) = std::thread::scope(|s| {
            let bands: Vec<_> = (0..5).map(|b| s.spawn(move || band(b))).collect();
            let split = 3; // 700 Hz
            let ranges = [0..split, split..RANGES.len()].map(|r| s.spawn(move || ranges(audio, r)));
            let mut windows = rest();
            for (b, job) in bands.into_iter().enumerate() {
                let energies = job.join().expect("band thread");
                windows.iter_mut().zip(energies).for_each(|(w, e)| w.bands[b] = e);
            }
            let [mut low, high] = ranges.map(|job| job.join().expect("ranges thread"));
            low.iter_mut().zip(&high).for_each(|(l, h)| l[split..].copy_from_slice(&h[split..]));
            (windows, low)
        });
        Self { audio, windows, ranges }
    }

    fn sum(&self, r: std::ops::Range<usize>, f: impl Fn(&Window) -> f64) -> f64 {
        self.windows[r.start.min(self.windows.len())..r.end.min(self.windows.len())].iter().map(f).sum()
    }

    /// Splits the song where its level, tone or width changes for good.
    pub fn sections(&self) -> Vec<Section> {
        let hop = WINDOWS_PER_SECOND / 2;
        let n = self.windows.len() / hop;
        let end = self.audio.seconds();
        let points: Vec<[f64; 7]> = (0..n)
            .map(|i| {
                // A second of context smooths over single beats.
                let r = (i * hop).saturating_sub(hop)..(i * hop + hop);
                let total = self.sum(r.clone(), |w| w.total);
                let mut p = [0.0; 7];
                p[0] = db(total).max(-60.0 + db(hop as f64));
                for (b, v) in p[1..6].iter_mut().enumerate() {
                    *v = (db(self.sum(r.clone(), |w| w.bands[b])) - db(total)).max(-40.0) * 0.5;
                }
                p[6] = (db(self.sum(r.clone(), |w| w.side)) - db(self.sum(r, |w| w.mid))).max(-30.0) * 0.3;
                p
            })
            .collect();
        let min = MIN_SECTION_SECONDS * 2;
        let mean = |r: std::ops::Range<usize>| {
            let mut m = [0.0; 7];
            for p in &points[r.clone()] {
                m.iter_mut().zip(p).for_each(|(a, b)| *a += b / r.len() as f64);
            }
            m
        };
        let gap =
            |a: &[f64; 7], b: &[f64; 7]| a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt();
        // How different the 8 seconds before a point are from the 8 seconds after it.
        let change: Vec<f64> = (0..n)
            .map(|i| if i < min || i + min > n { 0.0 } else { gap(&mean(i - min..i), &mean(i..i + min)) })
            .collect();
        let mut order: Vec<usize> = (0..n).filter(|i| change[*i] >= 2.0).collect();
        order.sort_by(|a, b| change[*b].total_cmp(&change[*a]));
        let mut cuts: Vec<usize> = Vec::new();
        for i in order {
            if cuts.iter().all(|c| c.abs_diff(i) >= min) {
                cuts.push(i);
            }
        }
        cuts.sort_unstable();
        let mut edges = vec![0.0];
        edges.extend(cuts.iter().map(|c| *c as f64 / 2.0));
        edges.push(end);
        edges
            .windows(2)
            .enumerate()
            .map(|(i, e)| Section { number: i + 1, start_seconds: e[0], end_seconds: e[1] })
            .collect()
    }

    pub fn read(&self, from: f64, to: f64) -> Result<Reading> {
        let per = WINDOWS_PER_SECOND as f64;
        // A section can lie past the end, once the silence there is trimmed off.
        let window = |seconds: f64| ((seconds * per) as usize).min(self.windows.len());
        let r = window(from)..window(to).max(window(from));
        let rate = self.audio.rate() as f64;
        let cut = self.audio.slice((from * rate) as usize, ((to - from) * rate) as usize);
        let level = loudness(&cut)?;
        // Measuring tone against loudness means more bass reads as more bass, not less of everything else.
        let samples = r.len().max(1) as f64 * rate / per;
        let mut tone_db = [0.0; 5];
        for (i, t) in tone_db.iter_mut().enumerate() {
            let band = db(self.sum(r.clone(), |w| w.bands[i]) / samples);
            *t = r1(band - level.unwrap_or(band));
        }
        let loudest = self.windows[r.clone()].iter().map(|w| w.total).fold(0.0, f64::max);
        let playing: Vec<&Window> =
            self.windows[r.clone()].iter().filter(|w| w.total > loudest * 1e-3).collect();
        let usual_tone_db = level.map(|l| {
            std::array::from_fn(|b| {
                let bands: Vec<f64> = playing.iter().map(|w| db(w.bands[b] * per / rate)).collect();
                r1(percentile(&bands, 0.5) - l)
            })
        });
        // Only while something plays, so silence doesn't make a song look dull.
        let tone_windows: Vec<&[f64; 7]> = (r.clone().step_by(RANGE_WINDOWS))
            .filter(|i| self.windows[*i].total > loudest * 1e-3)
            .filter_map(|i| self.ranges.get(i / RANGE_WINDOWS))
            .collect();
        let in_ranges = |of: &dyn Fn(Vec<f64>) -> f64| {
            level
                .filter(|_| !tone_windows.is_empty())
                .map(|l| std::array::from_fn(|b| r1(of(tone_windows.iter().map(|e| e[b]).collect()) - l)))
        };
        let ranges_db = in_ranges(&|e| db(e.iter().sum::<f64>() / e.len() as f64));
        let usual_ranges_db = in_ranges(&|e| db(percentile(&e, 0.5)));
        let mut rises = Vec::new();
        let mut spikes = Vec::new();
        for i in r.clone() {
            let w = &self.windows[i];
            if w.total > loudest * 1e-4 {
                let near = i.saturating_sub(20)..i + 21;
                let len = near.end.min(self.windows.len()) - near.start;
                rises.push(db(w.total) - db(self.sum(near, |w| w.total) / len as f64));
            }
        }
        // Weighted roughly the way loudness is, so the kick doesn't decide it.
        let tenths: Vec<f64> = (r.clone().step_by(10).filter(|i| i + 10 <= r.end))
            .map(|i| {
                db(self.sum(i..i + 10, |w| {
                    w.bands.iter().zip([0.6, 1.0, 1.1, 2.0, 2.5]).map(|(e, k)| e * k).sum()
                }))
            })
            .collect();
        let top = percentile(&tenths, 0.95);
        let heard: Vec<f64> = tenths.into_iter().filter(|t| *t > top - 20.0).collect();
        let swing = percentile(&heard, 0.95) - percentile(&heard, 0.1);
        let upper = self.sum(r.clone(), |w| w.bands[3]) / r.len().max(1) as f64;
        for i in r.clone().step_by(5) {
            spikes.push(db(self.sum(i..i + 5, |w| w.bands[3]) / 5.0) - db(upper));
        }
        let lows: Vec<f64> = playing.iter().map(|w| db(w.deep)).collect();
        let deep_enough = db(self.sum(r.clone(), |w| w.deep)) - db(self.sum(r.clone(), |w| w.total)) > -30.0;
        let peak = cut.sample_peak_db();
        let ratio = |s: f64, m: f64| r1((db(s) - db(m)).max(-60.0));
        Ok(Reading {
            loudness_lufs: level.map(r1),
            punch_db: r1(percentile(&rises, 0.95)),
            low_hits_db: deep_enough.then(|| r1(percentile(&lows, 0.95) - percentile(&lows, 0.5))),
            peaks_over_loudness_db: level.filter(|_| peak.is_finite()).map(|l| r1(peak - l)),
            level_swing_db: (heard.len() >= 20).then(|| r1(swing)),
            tone_db,
            usual_tone_db,
            ranges_db,
            usual_ranges_db,
            upper_mid_spikes_db: r1(percentile(&spikes, 0.95)),
            width_db: ratio(
                self.sum(r.clone(), |w| (w.side - w.bass_side).max(0.0)),
                self.sum(r.clone(), |w| (w.mid - w.bass_mid).max(0.0)),
            ),
            bass_width_db: ratio(self.sum(r.clone(), |w| w.bass_side), self.sum(r, |w| w.bass_mid)),
            limiting_db: None,
            compression_db: None,
        })
    }
}

/// Whole-song and per-section readings for one version.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Description {
    pub overall: Reading,
    /// Missing in folders from before finished songs were measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typical: Option<Typical>,
    pub sections: Vec<Reading>,
}

/// A few readings in a typical four seconds. Over a whole song they grow with its length, so
/// only these can be compared between songs.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Typical {
    pub upper_mid_spikes_db: f64,
    pub level_swing_db: f64,
    pub peaks_over_loudness_db: f64,
}

/// Reduction by the limiter and compressor, one value per 10 ms.
#[derive(Default)]
pub struct Reductions<'a> {
    pub limiter: Option<&'a [f32]>,
    pub compressor: Option<&'a [f32]>,
}

pub fn describe(audio: &Audio, sections: &[Section], work: &Reductions) -> Result<Description> {
    Profile::new(audio).describe(sections, work)
}

impl Profile<'_> {
    fn typical(&self, loudness: Option<f64>) -> Result<Option<Typical>> {
        let end = self.audio.seconds();
        let n = (end / 4.0).round().max(1.0);
        let parts = (0..n as usize)
            .map(|i| self.read(end / n * i as f64, end / n * (i + 1) as f64))
            .collect::<Result<Vec<_>>>()?;
        // Leave out fades and pauses.
        let full: Vec<&Reading> =
            parts.iter().filter(|r| r.loudness_lufs > loudness.map(|l| l - 10.0)).collect();
        let middle = |of: &dyn Fn(&Reading) -> Option<f64>| {
            let all: Vec<f64> = full.iter().filter_map(|r| of(r)).collect();
            (!all.is_empty()).then(|| percentile(&all, 0.5))
        };
        Ok((|| {
            Some(Typical {
                upper_mid_spikes_db: middle(&|r| Some(r.upper_mid_spikes_db))?,
                level_swing_db: middle(&|r| r.level_swing_db)?,
                peaks_over_loudness_db: middle(&|r| r.peaks_over_loudness_db)?,
            })
        })())
    }

    pub fn describe(&self, sections: &[Section], work: &Reductions) -> Result<Description> {
        describe_profile(self, sections, work)
    }
}

fn describe_profile(p: &Profile, sections: &[Section], work: &Reductions) -> Result<Description> {
    let add = |mut r: Reading, from: f64, to: f64| {
        let cut = |t: &[f32]| -> Vec<f64> {
            let per = WINDOWS_PER_SECOND as f64;
            let b = ((to * per) as usize).min(t.len());
            t[((from * per) as usize).min(b)..b].iter().map(|v| v.max(0.0) as f64).collect()
        };
        r.limiting_db = work.limiter.map(|t| r1(percentile(&cut(t), 0.99)));
        r.compression_db = work.compressor.map(|t| {
            let c = cut(t);
            r1(c.iter().sum::<f64>() / c.len().max(1) as f64)
        });
        r
    };
    let end = p.audio.seconds();
    let overall = add(p.read(0.0, end)?, 0.0, end);
    let typical = p.typical(overall.loudness_lufs)?;
    let sections = sections
        .iter()
        .map(|s| Ok(add(p.read(s.start_seconds, s.end_seconds)?, s.start_seconds, s.end_seconds)))
        .collect::<Result<_>>()?;
    Ok(Description { overall, typical, sections })
}

/// One difference worth mentioning.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Finding {
    /// contrast, evenness, limiting, hits, low_hits, density, tone, place, spikes, width or fault.
    pub kind: String,
    /// Which fault, such as "clipping" or "upside down".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<String>,
    /// The part of the sound, for tone and place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub range: Vec<String>,
    /// Positive means more, louder, wider or denser.
    pub change_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_seconds: Option<f64>,
    pub text: String,
}

impl Finding {
    pub(crate) fn new(kind: &str, change_db: f64, text: String) -> Self {
        Self {
            kind: kind.into(),
            fault: None,
            range: vec![],
            change_db: r1(change_db),
            start_seconds: None,
            end_seconds: None,
            text,
        }
    }
    pub(crate) fn on(mut self, range: &[&str]) -> Self {
        self.range = range.iter().map(|r| r.to_string()).collect();
        self
    }
    pub(crate) fn between(mut self, start: f64, end: f64) -> Self {
        (self.start_seconds, self.end_seconds) = (Some(start), Some(end));
        self
    }
}

/// Differences big enough to mention, in plain words. `before` and `after` name the
/// versions, such as "the original" and "v2".
pub fn findings(
    sections: &[Section],
    (before_name, before): (&str, &Description),
    (after_name, after): (&str, &Description),
) -> Vec<Finding> {
    let mut out = Vec::new();
    let (b, a) = (&before.overall, &after.overall);
    let many = sections.len() > 1;

    if let (Some(x), Some(y)) = (spread(before), spread(after)) {
        if many && (y - x).abs() >= 0.5 {
            let word = if y < x { "closer together" } else { "further apart" };
            let text = format!(
                "Quiet and loud sections are {word}: {x:.1} LU apart in {before_name}, {y:.1} LU in {after_name}."
            );
            out.push(Finding::new("contrast", y - x, text));
        }
    }
    // Judged inside each section, because the contrast above already covers the gaps between them.
    let swings: Vec<f64> = (sections.iter().zip(before.sections.iter().zip(&after.sections)))
        .filter(|(_, (x, _))| x.loudness_lufs > b.loudness_lufs.map(|l| l - 15.0))
        .filter_map(|(s, (x, y))| {
            let seconds = (s.end_seconds - s.start_seconds).ceil() as usize;
            Some(vec![y.level_swing_db? - x.level_swing_db?; seconds])
        })
        .flatten()
        .collect();
    let swing = percentile(&swings, 0.5);
    if swing.abs() >= 0.4 {
        let text = if swing < 0.0 {
            format!("Loud and quiet moments are {:.1} dB closer together than in {before_name}. That can sound smoother, or flat if it goes too far.", -swing)
        } else {
            format!("Loud and quiet moments are {swing:.1} dB further apart than in {before_name}. That can sound livelier, or less smooth.")
        };
        out.push(Finding::new("evenness", swing, text));
    }
    // A part that moved on its own, such as a lifted chorus.
    let shifts: Vec<(usize, f64)> = (before.sections.iter().zip(&after.sections).enumerate())
        .filter_map(|(i, (x, y))| Some((i, y.loudness_lufs? - x.loudness_lufs?)))
        .collect();
    let usual = percentile(&shifts.iter().map(|s| s.1).collect::<Vec<_>>(), 0.5);
    let mut alone: Vec<(usize, f64)> = shifts.iter().map(|(i, d)| (*i, d - usual)).collect();
    alone.sort_by(|x, y| y.1.abs().total_cmp(&x.1.abs()));
    // When most parts moved apart, the contrast above already says it.
    if many && alone.iter().filter(|s| s.1.abs() >= 0.4).count() * 3 <= sections.len() {
        for (i, d) in alone.iter().filter(|s| s.1.abs() >= 0.4) {
            let s = &sections[*i];
            let word = if *d > 0.0 { "louder" } else { "quieter" };
            let text = format!(
                "{} is {:.1} dB {word} against the rest than in {before_name}.",
                capital(&s.label()),
                d.abs()
            );
            out.push(Finding::new("section_level", *d, text).between(s.start_seconds, s.end_seconds));
        }
    }
    let hardest = |d: &Description| {
        let all = d.sections.iter().enumerate().filter_map(|(i, r)| Some((i, r.limiting_db?)));
        all.max_by(|x, y| x.1.total_cmp(&y.1))
    };
    if let Some((i, most)) = hardest(after) {
        let place = if many { sections[i].label() } else { "the song".into() };
        let text = match hardest(before) {
            Some((_, was)) if (most - was).abs() >= 0.3 => Some(format!(
                "The limiter now takes {most:.1} dB off the biggest moments in {place}. In {before_name} the most was {was:.1} dB."
            )),
            Some(_) => None,
            None if most >= 1.0 => {
                let least = after.sections.iter().filter_map(|r| r.limiting_db).fold(f64::INFINITY, f64::min);
                let rest = if many && most - least >= 0.5 {
                    format!(", against {least:.1} dB in the lightest section")
                } else {
                    String::new()
                };
                Some(format!("The limiter takes {most:.1} dB off the biggest moments in {place}{rest}."))
            }
            None => None,
        };
        out.extend(text.map(|t| Finding::new("limiting", most, t)));
    }
    let punch = sections
        .iter()
        .zip(before.sections.iter().zip(&after.sections))
        // In a fade there are no hits, only noise.
        .filter(|(_, (x, _))| x.loudness_lufs > b.loudness_lufs.map(|l| l - 15.0))
        .map(|(s, (x, y))| (s, x.punch_db, y.punch_db))
        .max_by(|x, y| (x.2 - x.1).abs().total_cmp(&(y.2 - y.1).abs()));
    if let Some((s, x, y)) = punch {
        if (y - x).abs() >= 0.5 {
            let word = if y < x { "softer" } else { "sharper" };
            let place = if many { format!(", most in {}", s.label()) } else { String::new() };
            let text = format!(
                "Hits are {word} than in {before_name}{place}: they went from {x:.1} to {y:.1} dB above the sound around them."
            );
            out.push(Finding::new("hits", y - x, text));
        }
    }
    if let (Some(x), Some(y)) = (b.low_hits_db, a.low_hits_db) {
        if (y - x).abs() >= 1.0 {
            let word = if y > x { "more" } else { "less" };
            let text = format!(
                "Low hits, such as a kick, stand out {word} than in {before_name}: they went from {x:.1} to {y:.1} dB above the bass around them."
            );
            out.push(Finding::new("low_hits", y - x, text));
        }
    }
    if let (Some(x), Some(y)) = (b.peaks_over_loudness_db, a.peaks_over_loudness_db) {
        if (y - x).abs() >= 1.5 {
            let word = if y < x { "denser" } else { "less dense" };
            let feel = if y < x { "heavier" } else { "lighter" };
            let text = format!(
                "The sound is {word} than in {before_name}, which can feel {feel}: its peaks went from {x:.1} to {y:.1} dB above the average level."
            );
            out.push(Finding::new("density", x - y, text));
        }
    }
    // Judge each band against the middle of the pack, so a bass boost reads as more bass.
    // Readings saved by an earlier version only have the five bands.
    let gaps = |was: &[f64], now: &[f64]| -> Vec<f64> { was.iter().zip(now).map(|(b, a)| a - b).collect() };
    let (names, moved): (Vec<&str>, Vec<f64>) = match (b.usual_ranges_db, a.usual_ranges_db) {
        (Some(b), Some(a)) => (RANGES.map(|r| r.0).to_vec(), gaps(&b, &a)),
        _ => (
            BANDS.to_vec(),
            gaps(&b.usual_tone_db.unwrap_or(b.tone_db), &a.usual_tone_db.unwrap_or(a.tone_db)),
        ),
    };
    let usual = percentile(&moved, 0.5);
    for (band, d) in names.into_iter().zip(moved.iter().map(|m| m - usual)) {
        if d.abs() >= 0.5 {
            let verb = if band.ends_with('s') { "are" } else { "is" };
            let word = if d > 0.0 { "up" } else { "down" };
            let text = format!(
                "The {band} {verb} {word} {:.1} dB against the rest, compared with {before_name}.",
                d.abs()
            );
            out.push(Finding::new("tone", d, text).on(&[band]));
        }
    }
    let spikes = a.upper_mid_spikes_db - b.upper_mid_spikes_db;
    if spikes >= 0.7 {
        let text = format!(
            "Upper-mid spikes stand out {spikes:.1} dB more than in {before_name}, which can sound harsh."
        );
        out.push(Finding::new("spikes", spikes, text));
    }
    // Loud moments weigh most in an average. If the average fell and ordinary moments didn't, only
    // the moments that jump out changed.
    if let (Some(x), Some(y)) = (b.usual_tone_db, a.usual_tone_db) {
        let softer = |i: usize| (a.tone_db[i] - b.tone_db[i]) - (y[i] - x[i]);
        let most = softer(3).min(softer(4));
        if most <= -0.4 {
            // Those moments hold a lot of the energy up there, so the average falls a little too.
            let average = (a.tone_db[3] - b.tone_db[3]).min(a.tone_db[4] - b.tone_db[4]);
            let mut text = format!(
                "Moments that jump out in the upper-mids and highs are softer than in {before_name}."
            );
            if average <= -0.2 {
                text.push_str(&format!(" That takes {:.1} dB off the average level up there.", -average));
            }
            out.push(Finding::new("spikes", most, text));
        }
    }
    let width = a.width_db - b.width_db;
    if width.abs() >= 0.5 {
        let word = if width > 0.0 { "wider" } else { "narrower" };
        let text = format!(
            "The stereo image is {word} than in {before_name} by {:.1} dB of side level.",
            width.abs()
        );
        out.push(Finding::new("width", width, text));
    }
    out
}

/// Under this, few people would hear the difference in tone between two versions. Half of the
/// smallest step our listening model counts as audible. See docs/m0-notes.md.
const ALIKE_DB: f64 = 0.2;

/// Whether two versions are so alike that comparing them would tell a musician nothing. Ranges
/// with little in them count for less, because a boost there is hard to hear.
pub fn too_alike(sections: &[Section], a: &Description, b: &Description) -> bool {
    let (Some(x), Some(y)) = (a.overall.ranges_db, b.overall.ranges_db) else { return false };
    let weight = x.map(|v| 10f64.powf(0.023 * v));
    let sum: f64 = weight.iter().sum();
    let moved: Vec<f64> = x.iter().zip(&y).map(|(x, y)| y - x).collect();
    let mean = |f: &dyn Fn(f64) -> f64| moved.iter().zip(&weight).map(|(m, w)| f(*m) * w).sum::<f64>() / sum;
    let level = mean(&|m| m);
    let tone = mean(&|m| (m - level).powi(2)).sqrt();
    let louder = b.overall.loudness_lufs.zip(a.overall.loudness_lufs).map_or(0.0, |(b, a)| (b - a).abs());
    let other = findings(sections, ("a", a), ("b", b)).iter().any(|f| f.kind != "tone");
    tone < ALIKE_DB && louder < 0.5 && !other
}

fn capital(text: &str) -> String {
    text[..1].to_uppercase() + &text[1..]
}

/// Tone of the average US or UK number one, 1950s to about 2010, read the way `tone_db` is.
/// Worked out from a curve in Pestana et al. (AES 2013), 772 songs. See docs/m0-notes.md.
/// The 65 songs behind `finished.rs` agree with it within 1.7 dB in every band.
pub const AVERAGE_HIT_DB: [f64; 5] = [-5.9, -4.4, -8.8, -14.6, -22.0];

/// What stands out in one mix, judged against the rest of the same song. These are places
/// to listen, not faults: many are just the arrangement.
pub fn stands_out(audio: &Audio, sections: &[Section], d: &Description) -> Vec<Finding> {
    let mut out = Vec::new();
    let all = &d.overall;
    // Leave out quiet parts, such as a fade, where any balance looks odd.
    let full: Vec<(usize, f64)> = (d.sections.iter().enumerate())
        .filter_map(|(i, r)| Some((i, r.loudness_lufs?)))
        .filter(|(_, l)| *l > all.loudness_lufs.unwrap_or(0.0) - 5.0)
        .collect();
    let by_level = |a: &&(usize, f64), b: &&(usize, f64)| a.1.total_cmp(&b.1);
    if let (Some(quiet), Some(loud)) = (full.iter().min_by(by_level), full.iter().max_by(by_level)) {
        if loud.1 - quiet.1 >= 1.0 {
            let (s, gap) = (&sections[loud.0], loud.1 - quiet.1);
            let text = format!(
                "The loudest part is {}. It's {gap:.1} LU above {}, the quietest full part.",
                s.label(),
                sections[quiet.0].label()
            );
            out.push(Finding::new("loudest", gap, text).between(s.start_seconds, s.end_seconds));
        }
    }

    let usual = |of: &dyn Fn(&Reading) -> f64| {
        // Longer sections count for more.
        let values = full.iter().flat_map(|(i, _)| {
            let seconds = sections[*i].end_seconds - sections[*i].start_seconds;
            vec![of(&d.sections[*i]); seconds.ceil() as usize]
        });
        percentile(&values.collect::<Vec<_>>(), 0.5)
    };
    // Tone that builds up or thins out in some places.
    let mut places: Vec<(f64, Finding)> = Vec::new();
    let tone = |r: &Reading, b: usize| r.ranges_db.map_or(0.0, |t| t[b]);
    for (b, (band, ..)) in RANGES.iter().enumerate() {
        // Compare with the typical section. An average would lean toward the loudest one.
        let usual = usual(&|r| tone(r, b));
        let shift = |i: usize| match full.iter().any(|f| f.0 == i) {
            true => tone(&d.sections[i], b) - usual,
            false => 0.0,
        };
        let mut i = 0;
        while i < sections.len() {
            let first = shift(i);
            let mut j = i;
            while first.abs() >= 3.0 && j + 1 < sections.len() && shift(j + 1) * first.signum() >= 3.0 {
                j += 1;
            }
            let most = (i..=j).map(shift).max_by(|x, y| x.abs().total_cmp(&y.abs())).unwrap_or(0.0);
            // Something dropping out is usually the arrangement, so it takes more to mention,
            // and intros and endings are nearly always thinner.
            let inside = i > 0 && j + 1 < sections.len();
            if most >= 3.0 || (most <= -6.0 && inside) {
                let verb = if most > 0.0 { "builds up" } else { "thins out" };
                let (start, end) = (sections[i].start_seconds, sections[j].end_seconds);
                let text = format!(
                    "The {band} {verb} from {} to {}: {:.1} dB {} than in most of the song.",
                    clock(start),
                    clock(end),
                    most.abs(),
                    if most > 0.0 { "more" } else { "less" }
                );
                let rank = if most > 0.0 { most } else { most.abs() / 2.0 };
                places.push((rank, Finding::new("tone", most, text).on(&[band]).between(start, end)));
            }
            i = j + 1;
        }
    }
    places.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.extend(places.into_iter().take(3).map(|p| p.1));

    let spikes = usual(&|r| r.upper_mid_spikes_db);
    let sharp = full.iter().map(|f| (f.0, d.sections[f.0].upper_mid_spikes_db - spikes));
    if let Some((i, over)) = sharp.max_by(|a, b| a.1.total_cmp(&b.1)).filter(|x| x.1 >= 1.0) {
        let s = &sections[i];
        let text = format!(
            "Upper-mid spikes jump out most in {}, {over:.1} dB more than usual. Listen for harsh S sounds, cymbals or picks.",
            s.label()
        );
        out.push(
            Finding::new("spikes", over, text).on(&["upper-mids"]).between(s.start_seconds, s.end_seconds),
        );
    }

    // A few hits far above the rest decide how loud the song can go.
    let block = audio.rate() as usize / 4 * 2;
    let mut hits: Vec<(f64, f64)> = (audio.samples().chunks(block).enumerate())
        .map(|(i, w)| (w.iter().fold(0f32, |m, s| m.max(s.abs())) as f64, i as f64 / 4.0))
        .collect();
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    if let (Some(top), Some(usual)) = (hits.first(), hits.get(hits.len() / 50 + 5)) {
        let over = 2.0 * db(top.0) - 2.0 * db(usual.0);
        if over >= 2.0 {
            let mut at: Vec<f64> = Vec::new();
            for (_, t) in hits.iter().take_while(|h| 2.0 * db(h.0) - 2.0 * db(usual.0) >= over / 2.0) {
                if at.iter().all(|u| (u - t).abs() >= 1.0) {
                    at.push(*t);
                }
            }
            at.truncate(4);
            at.sort_by(f64::total_cmp);
            let times: Vec<String> = at.iter().map(|t| clock(*t)).collect();
            let text = format!(
                "A few peaks rise up to {over:.1} dB above the rest, around {}. They'll reach a limiter first, so taming them in the mix would leave more room.",
                times.join(", ")
            );
            out.push(Finding::new("peaks", over, text).between(top.1, top.1 + 0.25));
        }
    }

    let side = |c: usize| audio.samples().iter().skip(c).step_by(2).map(|s| (*s as f64).powi(2)).sum::<f64>();
    let lean = db(side(0)) - db(side(1));
    // On 65 finished songs, one in ten leans this far.
    if lean.abs() >= 1.5 {
        let text = format!(
            "The {} side is {:.1} dB louder overall.",
            if lean > 0.0 { "left" } else { "right" },
            lean.abs()
        );
        out.push(Finding::new("balance", lean, text));
    }
    // The sides cancel when a phone or club system plays in mono.
    if let Some(lost) = fades_in_mono(all) {
        let text =
            format!("It loses {lost:.1} dB when played in mono, so parts at the sides will fade there.");
        out.push(Finding::new("mono", -lost, text));
    }
    out
}

/// How many dB a song loses in mono, if that's more than on 19 finished songs in 20.
pub fn fades_in_mono(song: &Reading) -> Option<f64> {
    Some(lost_in_mono_db(song)).filter(|lost| *lost >= 1.7)
}

/// How many dB a song loses in mono, above the bass.
pub fn lost_in_mono_db(song: &Reading) -> f64 {
    db(1.0 + 10f64.powf(song.width_db / 10.0))
}

/// Loudest section minus quietest, ignoring sections under 25 LU below the loudest.
fn spread(d: &Description) -> Option<f64> {
    let l: Vec<f64> = d.sections.iter().filter_map(|s| s.loudness_lufs).collect();
    let max = l.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min = l.iter().copied().filter(|v| *v > max - 25.0).fold(f64::INFINITY, f64::min);
    (max.is_finite() && min.is_finite()).then_some(max - min)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StartingPoint {
    /// "likely", "possibly" or "no".
    pub already_mastered: String,
    pub evidence: Vec<String>,
    /// What to do about it, when the peaks are already flatter than on most records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
    pub cannot_tell: String,
}

/// Looks for signs that a file has already been through a limiter.
pub fn starting_point(audio: &Audio, lufs: Option<f64>, true_peak: Option<f64>) -> StartingPoint {
    starting_point_in(&Style::any(), audio, lufs, true_peak)
}

/// The same, judging its density against one style's records.
pub fn starting_point_in(
    style: &Style,
    audio: &Audio,
    lufs: Option<f64>,
    true_peak: Option<f64>,
) -> StartingPoint {
    let mut evidence = Vec::new();
    let mut advice = None;
    let mut score = 0;
    let top = audio.samples().iter().fold(0f32, |m, s| m.max(s.abs()));
    if let (Some(l), Some(p)) = (lufs, true_peak) {
        let room = p - l;
        if l > -13.0 {
            score += 1;
            evidence.push(format!("It's already loud, at {l:.1} LUFS."));
        }
        // The records were measured by their highest sample, so compare that way too.
        let too_dense = style.too_dense(20.0 * (top.max(1e-9) as f64).log10() - l);
        if room < 10.5 || too_dense.is_some() {
            score += 1;
            if too_dense.is_some() {
                advice = Some(
                    "Don't add level. Ask for a version without the limiter, because flattened peaks can't be put back.".into(),
                );
            }
            evidence
                .push(too_dense.unwrap_or(format!("Its peaks sit only {room:.1} dB above its loudness.")));
        }
    }
    let near = audio.samples().iter().filter(|s| s.abs() >= top * 0.966).count() as f64;
    let share = near / audio.samples().len().max(1) as f64;
    if top > 0.0 && share > 0.0005 {
        score += 1;
        evidence.push("Many peaks stop at the same level, as they do after a limiter or clipper.".into());
    }
    StartingPoint {
        already_mastered: ["no", "possibly", "likely", "likely"][score].into(),
        evidence,
        advice,
        cannot_tell: "Measurements can't tell a rough mix from a finished one. Ask, or go by what they said."
            .into(),
    }
}
