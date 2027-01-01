//! Fits a plain tone word, such as "brighter", to the song: how far to go and where.
//!
//! Most of the answer is a sensible size. The song's own tone moves it a little, because finished
//! songs differ from each other nearly as much as rough ones do. See docs/m0-notes.md.
use crate::audio::Audio;
use crate::describe::RANGES;
use crate::dsp::{band_filter, Biquad};
use crate::recipe::{Band, Eq, Recipe, Shape};
use crate::sound::eq_gain_db;
use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::TAU;

/// The usual first move, and the least and most it can be. Mastering engineers rarely go past 3 dB.
const FIRST_DB: f64 = 2.5;
const LEAST_DB: f64 = 1.5;
const MOST_DB: f64 = 3.0;
/// Asking again goes a bit less far than last time, except for more top (see `ask`).
/// Turning back goes half as far.
const AGAIN: f64 = 0.7;
const BACK: f64 = 0.5;
/// How far problems tend to be from the usual size.
const SPREAD_DB: f64 = 1.6;
/// How far a finished song's tone drifts from the usual slope with each third of an octave.
const DRIFT_DB: f64 = 2.5;
/// A steeper step than this is a cutoff or a gap in the arrangement, so it says no more than this.
const CLIFF_DB: f64 = 6.0;

/// One filter that a word moves.
struct Move {
    word: &'static str,
    shape: Shape,
    /// Where it may sit. Without a hint from the song, it goes in the middle.
    from_hz: f64,
    to_hz: f64,
    q: f64,
    /// Up or down, and how much of the full size.
    way: f64,
}

const fn mv(word: &'static str, shape: Shape, from_hz: f64, to_hz: f64, q: f64, way: f64) -> Move {
    Move { word, shape, from_hz, to_hz, q, way }
}

/// Every word gets its own filter, so the next one doesn't undo it.
const MOVES: [Move; 14] = [
    mv("warmer", Shape::Bell, 150.0, 350.0, 0.7, 1.0),
    mv("warmer", Shape::HighShelf, 3500.0, 7000.0, 0.7, -0.4),
    mv("brighter", Shape::HighShelf, 3500.0, 9000.0, 0.7, 1.0),
    mv("airier", Shape::HighShelf, 8000.0, 14000.0, 0.7, 1.0),
    mv("darker", Shape::HighShelf, 3500.0, 9000.0, 0.7, -1.0),
    mv("fuller", Shape::LowShelf, 120.0, 300.0, 0.7, 1.0),
    mv("heavier", Shape::LowShelf, 60.0, 140.0, 0.7, 1.0),
    mv("leaner", Shape::LowShelf, 80.0, 180.0, 0.7, -1.0),
    mv("clearer", Shape::Bell, 180.0, 450.0, 0.8, -1.0),
    mv("forward", Shape::Bell, 1600.0, 3300.0, 0.8, 1.0),
    mv("less-harsh", Shape::Bell, 2100.0, 4500.0, 1.0, -1.0),
    // Narrow, and clear of warmer's range, to leave the body below it alone.
    mv("less-boxy", Shape::Bell, 350.0, 800.0, 1.2, -1.0),
    mv("less-nasal", Shape::Bell, 600.0, 1500.0, 1.2, -1.0),
    // Between the body that warmer adds and the bite that forward adds.
    mv("less-hollow", Shape::Bell, 400.0, 1400.0, 0.8, 1.0),
];

/// What "fuller" does where the bass takes up so much of the level that lifting it leaves less body.
const BODY: Move = mv("fuller", Shape::Bell, 150.0, 350.0, 0.7, 1.0);

/// Whether a word can be fitted to the song.
pub fn fits(word: &str) -> bool {
    MOVES.iter().any(|m| m.word == word)
}

/// Whether a word would move this filter: the same shape, in the same part of the range.
pub(crate) fn moves(word: &str, b: &Band) -> bool {
    let here = |m: &Move| m.shape != Shape::Bell || (m.from_hz..=m.to_hz).contains(&b.hz);
    !one_note(b) && MOVES.iter().chain([&BODY]).any(|m| m.word == word && m.shape == b.shape && here(m))
}

/// `evener-bass` is about one note, so no other word moves its filter or takes it back.
fn one_note(b: &Band) -> bool {
    b.word.as_deref() == Some(crate::fit::EVENER_BASS)
}

/// Thirds of an octave from 50 Hz to 13 kHz.
const THIRDS: usize = 24;
fn edge(i: usize) -> f64 {
    20.0 * 2f64.powf((i + 4) as f64 / 3.0)
}
fn middle(i: usize) -> f64 {
    (edge(i) * edge(i + 1)).sqrt()
}

/// How finished songs fall from low to high, in dB: a gentle curve through 65 songs in 13 genres.
fn usual(hz: f64) -> f64 {
    let octaves = (hz / 1000.0).log2();
    -2.8 * octaves - 0.36 * octaves * octaves
}

/// A song's average tone, in thirds of an octave.
#[derive(Debug, Clone)]
pub struct Curve([f64; THIRDS]);

impl Curve {
    pub fn read(audio: &Audio) -> Self {
        const SIZE: usize = 8192;
        let fft = FftPlanner::new().plan_fft_forward(SIZE);
        let window: Vec<f64> = (0..SIZE).map(|i| 0.5 - 0.5 * (TAU * i as f64 / SIZE as f64).cos()).collect();
        let mut scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
        let mut buf = vec![Complex::default(); SIZE];
        let mut power = vec![0f64; SIZE / 2];
        for from in (0..audio.frames().max(1)).step_by(SIZE / 2) {
            // Left and right travel as one complex signal. Their powers add up across both halves.
            let mut frames = audio.samples()[from * 2..].chunks_exact(2);
            for (v, w) in buf.iter_mut().zip(&window) {
                *v = frames.next().map_or(Complex::default(), |s| Complex::new(s[0] as f64, s[1] as f64) * w);
            }
            fft.process_with_scratch(&mut buf, &mut scratch);
            for (k, p) in power.iter_mut().enumerate().skip(1) {
                *p += buf[k].norm_sqr() + buf[SIZE - k].norm_sqr();
            }
        }
        let width = audio.rate() as f64 / SIZE as f64;
        Self(std::array::from_fn(|i| {
            let (lo, hi) = (edge(i) / width, edge(i + 1) / width);
            let inside = |k: usize| ((k as f64 + 0.5).min(hi) - (k as f64 - 0.5).max(lo)).max(0.0);
            let sum: f64 = power.iter().enumerate().map(|(k, p)| p * inside(k)).sum();
            10.0 * sum.max(1e-12).log10()
        }))
    }

    /// The same song after an EQ.
    pub(crate) fn after(&self, eq: &Eq) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + eq_gain_db(eq, middle(i))))
    }

    /// How loud the body is against the whole song. Every part of the range counts the same, so a lift
    /// next to the bass can't pass for more body.
    fn body_db(&self) -> f64 {
        let (_, from, to) = RANGES[1];
        let power = |i: usize| 10f64.powf((self.0[i] + weight_db(middle(i))) / 10.0);
        let loudness = 10.0 * (0..THIRDS).map(power).sum::<f64>().log10();
        let body: Vec<f64> =
            (0..THIRDS).filter(|i| (from..to).contains(&middle(*i))).map(|i| self.0[i]).collect();
        body.iter().sum::<f64>() / body.len() as f64 - loudness
    }

    /// How far to move a filter and where to put it, when someone says the song needs it.
    ///
    /// Each place is a possible cause of what they heard. The more the song's curve bends there,
    /// against its own neighbours and the usual slope, the likelier that place and the bigger the move.
    fn fit(&self, m: &Move) -> (f64, f64) {
        const PLACES: usize = 7;
        let steps =
            |f: &dyn Fn(usize) -> f64| -> Vec<f64> { (0..THIRDS - 1).map(|i| f(i + 1) - f(i)).collect() };
        let bends: Vec<f64> =
            (steps(&|i| self.0[i] - usual(middle(i))).iter()).map(|b| b.clamp(-CLIFF_DB, CLIFF_DB)).collect();
        let spread = SPREAD_DB * SPREAD_DB;
        // For each place: how likely it is, the size there, and the frequency.
        let tried: Vec<(f64, f64, f64)> = (0..PLACES)
            .map(|p| {
                let hz = m.from_hz * (m.to_hz / m.from_hz).powf(p as f64 / (PLACES - 1) as f64);
                // The problem looks like this filter upside down, 1 dB of it.
                let filter = band_filter(&band(m, hz, -FIRST_DB * m.way.signum()), crate::WORK_RATE);
                let shape = steps(&|i| filter.gain_db(middle(i), crate::WORK_RATE) / FIRST_DB);
                let strength: f64 = shape.iter().map(|s| s * s).sum();
                let seen = bends.iter().zip(&shape).map(|(b, s)| b * s).sum::<f64>() / strength;
                let doubt = DRIFT_DB * DRIFT_DB / strength;
                let size = (seen / doubt + FIRST_DB / spread) / (1.0 / doubt + 1.0 / spread);
                let likely = 0.5 * seen * seen / doubt
                    - 0.5 * (seen - FIRST_DB).powi(2) / (doubt + spread)
                    - 0.5 * ((doubt + spread) / doubt).ln();
                (likely, size, hz)
            })
            .collect();
        let best = tried.iter().map(|t| t.0).fold(f64::NEG_INFINITY, f64::max);
        let weigh = |of: &dyn Fn(&(f64, f64, f64)) -> f64| -> f64 {
            let w = |t: &(f64, f64, f64)| (t.0 - best).exp();
            tried.iter().map(|t| w(t) * of(t)).sum::<f64>() / tried.iter().map(w).sum::<f64>()
        };
        (weigh(&|t| t.1).clamp(LEAST_DB, MOST_DB), weigh(&|t| t.2.ln()).exp())
    }
}

/// How much each frequency counts towards loudness, after ITU-R BS.1770.
fn weight_db(hz: f64) -> f64 {
    let low = (hz / 38.135).powi(2);
    20.0 * (low / (1.0 + low)).log10()
        + Biquad::high_shelf(1682.0, 4.0, crate::WORK_RATE).gain_db(hz, crate::WORK_RATE)
}

fn band(m: &Move, hz: f64, gain_db: f64) -> Band {
    Band { shape: m.shape, hz, q: m.q, gain_db, word: Some(m.word.into()), last_move_db: None }
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Whether another word made this filter to push the same place the other way. A small move on the
/// side, like the softer top of "warmer", isn't what that word was for, so it doesn't count.
///
/// Nor does a word of the same change, in `with`. "Too harsh now" takes back a `forward` they've heard, but in
/// "buried and a bit harsh" both are true, so each gets its own filter.
fn against(b: &Band, m: &Move, with: &[&str]) -> bool {
    if b.word.as_deref().is_some_and(|w| w != m.word && with.contains(&w)) {
        return false;
    }
    let here = m.shape != Shape::Bell || (m.from_hz..=m.to_hz).contains(&b.hz);
    let side = |o: &Move| o.way.abs() < 1.0 && o.shape == b.shape && b.word.as_deref() == Some(o.word);
    b.shape == m.shape && here && b.gain_db * m.way < 0.0 && !one_note(b) && !MOVES.iter().any(side)
}

/// The word for what a filter does now. An opposite word can have turned it the other way since.
pub fn says_now(b: &Band) -> Option<&str> {
    let word = b.word.as_deref()?;
    let agrees = |m: &&Move| b.gain_db * m.way >= 0.0 && m.shape == b.shape;
    let own = MOVES.iter().find(|m| m.word == word && m.shape == b.shape);
    if own.is_none_or(|m| agrees(&m)) {
        return Some(word);
    }
    let here = |m: &&Move| m.shape != Shape::Bell || (m.from_hz..=m.to_hz).contains(&b.hz);
    // A word's smaller moves only keep the balance.
    MOVES.iter().filter(|m| m.way.abs() >= 1.0).filter(agrees).find(here).map(|m| m.word).or(Some(word))
}

/// The filter an earlier word left for this one to go on with: its own, or one that pushes the
/// same place the other way.
fn earlier<'a>(eq: &'a mut Eq, m: &Move, with: &[&str]) -> Option<&'a mut Band> {
    let own = eq.bands.iter().position(|b| b.shape == m.shape && b.word.as_deref() == Some(m.word));
    let i = own.or_else(|| eq.bands.iter().rposition(|b| against(b, m, with)))?;
    eq.bands.get_mut(i)
}

/// Applies a plain tone word. `part` is how much of the usual move, `song` is the untouched mix, and `with` holds
/// the words of the same change.
pub fn ask(recipe: &mut Recipe, word: &str, part: f64, song: &Curve, with: &[&str]) {
    ask_eq(&mut recipe.eq, word, part, song, with);
}

pub(crate) fn ask_eq(eq: &mut Eq, word: &str, part: f64, song: &Curve, with: &[&str]) {
    eq.enabled = true;
    let now = song.after(eq);
    for m in MOVES.iter().filter(|m| m.word == word) {
        let before = eq.clone();
        push(eq, m, part, &now, with);
        // Versions are played at the same loudness, so more bass turns the rest down.
        if word == BODY.word && (lifts_body(&before) || song.after(eq).body_db() < now.body_db()) {
            *eq = before;
            push(eq, &BODY, part, &now, with);
        }
    }
}

/// Whether "fuller" already lifts only the body here, because the bass takes up too much of the level.
pub fn lifts_body(eq: &Eq) -> bool {
    eq.bands.iter().any(|b| b.word.as_deref() == Some(BODY.word) && b.shape == BODY.shape)
}

/// Moves one filter of a word, or adds it. `now` is the song as it is by now.
fn push(eq: &mut Eq, m: &Move, part: f64, now: &Curve, with: &[&str]) {
    // A side move doesn't take back what another word did.
    if m.way.abs() < 1.0 && eq.bands.iter().any(|b| against(b, m, &[])) {
        return;
    }
    if let Some(b) = earlier(eq, m, with) {
        let last = b.last_move_db.unwrap_or(FIRST_DB * m.way);
        let share = if last * m.way > 0.0 { AGAIN } else { BACK };
        // Songs that need more top are often far short of it, so that's a whole new move each time,
        // fitted to the song as it is by now.
        let more_top = m.shape == Shape::HighShelf && m.way > 0.0 && last > 0.0;
        let size = if more_top { now.fit(m).0 } else { last.abs() * share };
        let step = round(size * part * m.way.signum());
        (b.gain_db, b.last_move_db) = (round(b.gain_db + step), Some(step));
    } else {
        let (size, hz) = now.fit(m);
        let gain_db = round(size * part * m.way);
        eq.bands.push(Band { last_move_db: Some(gain_db), ..band(m, hz.round(), gain_db) });
    }
}

/// Gives a word its main filter if it has none yet, where the word would put it, so it can be set to an
/// exact size. Flat until then.
pub fn place(eq: &mut Eq, word: &str, song: &Curve) {
    let Some(m) = MOVES.iter().find(|m| m.word == word) else { return };
    if !eq.bands.iter().any(|b| b.word.as_deref() == Some(word)) {
        let hz = song.after(eq).fit(m).1;
        eq.enabled = true;
        eq.bands.push(band(m, hz.round(), 0.0));
    }
}

/// Moves a word's own filters by an exact amount.
pub(crate) fn nudge(eq: &mut Eq, word: &str, db: f64) {
    eq.enabled = true;
    for m in MOVES.iter().filter(|m| m.word == word) {
        match eq.bands.iter_mut().find(|b| b.shape == m.shape && b.word.as_deref() == Some(word)) {
            Some(b) => (b.gain_db, b.last_move_db) = (round(b.gain_db + db * m.way), None),
            None => eq.bands.push(band(m, (m.from_hz * m.to_hz).sqrt().round(), round(db * m.way))),
        }
    }
}
