//! Works out how much a song needs when a sound word comes without a number.
//! The size can't be read off a song: finished records differ from each other by far more than the
//! faults do. So each rule starts from a modest move, and the song decides where it goes, how much
//! of it is safe, and what counts as sticking out. The measurements are in docs/m0-notes.md.
use crate::audio::Audio;
use crate::describe::{percentile, BANDS};
use crate::dsp::{Biquad, WIDTHS};
use crate::error::Result;
use crate::meter::loudness;
use crate::mono::lost_in_mono;
use crate::note::{loudest, Note};
use crate::recipe::{Band, Eq, Recipe, Shape};
use crate::render::Backend;
use crate::sound::parse;
use crate::tame::who_jumps;

/// In the order the effects run, so each one hears what the ones before it did.
const WORDS: [&str; 5] = [EVENER_BASS, "smoother", "wider", "narrower", "tighter"];

pub const EVENER_BASS: &str = "evener-bass";

/// Whether this word can be fitted to the song. A song that's already smoothed the older way gets
/// another step of that instead.
pub fn fits(r: &Recipe, word: &str) -> bool {
    WORDS.contains(&word) && !(word == "smoother" && r.tame.enabled && r.tame.ranges.is_empty())
}

/// Turns words into exact settings for this mix. Asking twice adds to what's there. "wider=little"
/// goes half as far.
pub fn fit(b: &dyn Backend, mix: &Audio, r: &mut Recipe, words: &[String]) -> Result<()> {
    // Nothing to go by in silence.
    if loudness(mix)?.is_none() {
        return Ok(());
    }
    let asked: Vec<(&str, f64)> = words.iter().map(|w| parse(w)).collect::<Result<_>>()?;
    for (word, part) in WORDS.iter().flat_map(|w| asked.iter().filter(move |x| x.0 == *w)) {
        match *word {
            EVENER_BASS => evener_bass(mix, r, *part, None),
            "smoother" => smoother(b, mix, r, *part)?,
            "tighter" => tighter(b, mix, r, *part)?,
            _ => width(b, mix, r, *word == "wider", *part)?,
        }
    }
    Ok(())
}

/// A smaller cut of one note is hard to hear, so `evener-bass` never makes one.
const LEAST_DB: f64 = 0.5;

/// The bass note that stands out most over the others, or most `within` a stretch, in seconds, and
/// how far to turn it down. `None` when no note is loud enough for a cut that can be heard.
pub fn loud_note(mix: &Audio, within: Option<(f64, f64)>) -> Option<(Note, f64)> {
    // How far the loudest one usually gets over the others. Only what's over that counts.
    const USUAL_DB: f64 = 3.0;
    // A bigger cut repairs little more, and does the most harm when the note was fine.
    const MOST_DB: f64 = 3.0;
    let note = loudest(mix, within)?;
    let db = 0.7 * (note.over_db - USUAL_DB);
    // When they've said where it booms, a note that stands out only a little is still the one.
    let enough = if within.is_some() { 0.0 } else { LEAST_DB };
    (db > enough).then(|| (note, db.clamp(LEAST_DB, MOST_DB)))
}

/// Whether this is the filter that `evener-bass` made for a note.
fn is_for(b: &Band, note: &Note) -> bool {
    b.word.as_deref() == Some(EVENER_BASS) && (b.hz / note.hz).log2().abs() < 0.05
}

/// How far `evener-bass` has turned a note, in dB.
pub fn note_gain(eq: &Eq, note: &Note) -> Option<f64> {
    eq.bands.iter().find(|b| is_for(b, note)).map(|b| b.gain_db)
}

/// Turns down the note from [`loud_note`]. If there's none, nothing changes.
pub fn evener_bass(mix: &Audio, r: &mut Recipe, part: f64, within: Option<(f64, f64)>) {
    let Some((note, full)) = loud_note(mix, within) else { return };
    let db = round2((part * full).max(LEAST_DB));
    r.eq.enabled = true;
    if let Some(b) = r.eq.bands.iter_mut().find(|b| is_for(b, &note)) {
        // Asking again goes 0.7 as far as the last time, like the tone words.
        let step = -round2((0.7 * part * b.last_move_db.unwrap_or(db).abs()).max(LEAST_DB));
        (b.gain_db, b.last_move_db) = (round2((b.gain_db + step).max(-9.0)), Some(step));
        return;
    }
    let (hz, word) = (round2(note.hz), Some(EVENER_BASS.into()));
    r.eq.bands.push(Band { shape: Shape::Bell, hz, q: 6.0, gain_db: -db, word, last_move_db: Some(-db) });
}

/// Half off each jump, and less in the ranges that jump no more than their neighbours do.
fn smoother(b: &dyn Backend, mix: &Audio, r: &mut Recipe, part: f64) -> Result<()> {
    const SHARE: f64 = 0.5;
    let mut before = r.clone();
    (before.tame.enabled, before.width.enabled) = (false, false);
    let new = who_jumps(&b.shape(mix, &before)?);
    let t = &mut r.tame;
    let mut had = if t.enabled { std::mem::take(&mut t.ranges) } else { vec![] };
    had.resize(new.len(), 0.0);
    t.max_cut_db = if t.enabled { (t.max_cut_db + 1.0).min(6.0) } else { 4.0 };
    (t.enabled, t.margin_db) = (true, 0.0);
    t.ranges = had.iter().zip(new).map(|(h, n)| round2((h + SHARE * part * n).min(0.8))).collect();
    Ok(())
}

/// Low and gentle: under the quiet moments, so all of them are drawn together a little instead of
/// only the loudest being pushed down.
fn tighter(b: &dyn Backend, mix: &Audio, r: &mut Recipe, part: f64) -> Result<()> {
    let ratio = 1.0 + 0.2 * part;
    if r.compressor.enabled {
        r.compressor.ratio = round2(r.compressor.ratio * ratio);
        return Ok(());
    }
    let shaped = b.shape(mix, r)?;
    let peak = |w: &[f32]| 20.0 * w.iter().fold(0f32, |m, v| m.max(v.abs())).max(1e-9).log10() as f64;
    let moments: Vec<f64> = shaped.samples().chunks(shaped.rate() as usize / 100 * 2).map(peak).collect();
    let loud = percentile(&moments, 0.95);
    let playing: Vec<f64> = moments.into_iter().filter(|m| *m > loud - 30.0).collect();
    let c = &mut r.compressor;
    (c.enabled, c.keep_sections, c.ratio) = (true, true, ratio);
    // Slower than one hit, so the hits keep their shape.
    (c.attack_ms, c.release_ms) = (30.0, 150.0);
    c.threshold_db = round2((percentile(&playing, 0.05) - c.knee_db / 2.0).clamp(-60.0, 0.0));
    Ok(())
}

/// Sides against the middle above the bass, in dB, in the middle one of 195 finished recordings.
const USUAL_WIDTH_DB: f64 = -6.0;
/// The widest any range gets: the sides 1 dB under the middle, like the widest tenth of those
/// recordings. Past that it starts to fade on a single speaker.
const WIDEST_DB: f64 = -1.0;

/// About 2 dB at the sides, more when the song is far from the usual width and less when it's close.
fn width(b: &dyn Backend, mix: &Audio, r: &mut Recipe, wider: bool, part: f64) -> Result<()> {
    let shaped = b.shape(mix, r)?;
    let off = USUAL_WIDTH_DB - sides_db(&shaped);
    let db = part * (1.5 + 0.2 * if wider { off } else { -off }).clamp(0.5, 4.0);
    let w = &mut r.width;
    if !w.enabled {
        (w.enabled, w.side_gain_db, w.ranges) = (true, 0.0, vec![1.0; WIDTHS.len()]);
    }
    if !wider {
        w.side_gain_db = round2(w.side_gain_db - db);
        if w.side_gain_db < 0.0 {
            w.ranges.clear();
        }
        return Ok(());
    }
    // Each range goes as far as it has room for. One that's too quiet to miss isn't listed.
    let lost = lost_in_mono(&shaped);
    let sides = |lost: f64| 10.0 * (10f64.powf(lost / 10.0) - 1.0).max(1e-6).log10();
    let room: Vec<f64> = (BANDS[1..].iter())
        .map(|band| {
            lost.iter().find(|l| l.0 == *band).map_or(db, |l| (WIDEST_DB - sides(l.1)).clamp(0.0, db))
        })
        .collect();
    if w.ranges.is_empty() {
        // It's been changed everywhere before, so it goes as far as the widest range has room for.
        let least = room.iter().copied().fold(db, f64::min);
        w.side_gain_db = round2((w.side_gain_db + least).min(6.0));
        return Ok(());
    }
    let goes: Vec<f64> =
        w.ranges.iter().zip(room).map(|(share, more)| share * w.side_gain_db + more).collect();
    let most = goes.iter().copied().fold(0.0, f64::max).min(6.0);
    w.side_gain_db = round2(most);
    w.ranges = goes.iter().map(|g| if most > 0.0 { round2((g / most).min(1.0)) } else { 0.0 }).collect();
    Ok(())
}

/// How loud the sides are against the middle, above the bass.
pub(crate) fn sides_db(audio: &Audio) -> f64 {
    let mut f = vec![vec![Biquad::high_pass(WIDTHS[0], audio.rate()); 2]; 2];
    let (mut middle, mut sides) = (1e-12, 1e-12);
    for s in audio.samples().chunks_exact(2) {
        let (l, r) = (s[0] as f64, s[1] as f64);
        middle += f[0].iter_mut().fold(l + r, |v, q| q.run(v)).powi(2);
        sides += f[1].iter_mut().fold(l - r, |v, q| q.run(v)).powi(2);
    }
    10.0 * (sides / middle).log10()
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
