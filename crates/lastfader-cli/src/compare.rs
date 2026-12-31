//! Builds a self-contained listening page.
use crate::session::{self, Run, Staging};
use crate::{backend, CompareArgs, Identify, Outcome};
use base64::Engine;
use lastfader::audio::Rng;
use lastfader::describe::clock;
use lastfader::meter::loudest_passage;
use lastfader::preview::{
    level_difference_db, match_passage, residual_db, spread_lu, FORMAT, MATCH_TOLERANCE_LU,
};
use lastfader::render::prepare;
use lastfader::{read_wav, write_wav, Audio, Error, Result, WORK_RATE};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;

const PAGE: &str = include_str!("../assets/page.html");

/// Puts a page's data and its clips, which are WAV files, into the player.
pub fn page_html(data: &serde_json::Value, clips: &[Vec<u8>]) -> String {
    let mut blocks = String::new();
    for clip in clips {
        blocks.push_str("<script type=\"text/plain\" class=\"clip\">");
        base64::engine::general_purpose::STANDARD.encode_string(clip, &mut blocks);
        blocks.push_str("</script>\n");
    }
    // Keep "</script>" in a file name from ending the script block.
    PAGE.replace("__LASTFADER_CLIPS__", &blocks)
        .replace("__LASTFADER_DATA__", &data.to_string().replace('<', "\\u003c"))
}

/// Below this, a compression change is probably too small to hear. A starting guess.
const SUBTLE_DB: f64 = 1.0;

/// trial.json. Safe to show before the reveal: it never says which number is which.
#[derive(Serialize, Deserialize)]
pub struct Trial {
    pub schema_version: u32,
    pub trial_id: String,
    pub mode: Mode,
    pub blind: bool,
    pub source_sha256: String,
    pub start_frame: usize,
    pub frames: usize,
    pub sample_rate_hz: u32,
    pub choices: usize,
    pub rounds: usize,
    pub loudness_spread_lu: f64,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Pick,
    Identify,
}

/// private/key.json. Opened only by reveal.
#[derive(Serialize, Deserialize)]
pub struct Key {
    pub trial_id: String,
    /// What each number on the page was, in order.
    pub choices: Vec<Entry>,
    /// For identify tests, the right digit for each round.
    pub answers: Option<String>,
    pub question: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Entry {
    /// A take such as "takes/B", or "original".
    pub take: String,
    pub name: String,
    pub run_dir: Option<PathBuf>,
    pub recipe: Option<String>,
    pub audio: Option<String>,
    pub preview_gain_db: f64,
    pub average_compression_db: Option<f64>,
}

pub fn compare(a: &CompareArgs) -> Result<Outcome> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut audio: Vec<Audio> = Vec::new();
    let mut first: Option<(PathBuf, Run)> = None;
    let mut include_original = a.include_original;
    for path in &a.takes {
        let (dir, run, takes) = session::load(path)?;
        if let Some((_, f)) = &first {
            if f.source.sha256 != run.source.sha256 {
                return Err(Error::invalid("different_sources", "these takes come from different mixes"));
            }
        }
        include_original |= path.join("run.json").is_file();
        let run_name = dir.file_name().map_or("takes".into(), |n| n.to_string_lossy().into_owned());
        let full = std::fs::canonicalize(&dir).unwrap_or(dir.clone());
        for c in takes {
            let (wav, _) = read_wav(&dir.join(&c.audio))?;
            if wav.pcm_sha256() != c.pcm_sha256 {
                return Err(Error::invalid(
                    "take_changed",
                    format!("{run_name}/{} has changed since it was rendered", c.label),
                ));
            }
            audio.push(wav);
            entries.push(Entry {
                take: format!("{run_name}/{}", c.label),
                name: c.name,
                run_dir: Some(full.clone()),
                recipe: Some(c.recipe),
                audio: Some(c.audio),
                preview_gain_db: 0.0,
                average_compression_db: c.report.compressor.and_then(|g| g.average_db),
            });
        }
        first.get_or_insert((dir, run));
    }
    let (dir, run) = first.expect("at least one path");
    if a.identify.is_some() && entries.len() != 2 {
        return Err(Error::invalid("two_takes_needed", "--identify compares exactly two takes"));
    }
    if !(1..=50).contains(&a.trials) {
        return Err(Error::invalid("bad_trials", "--trials must be between 1 and 50"));
    }

    let source = session::locate_source(&dir, &run, a.input.as_deref(), None)?;
    let (native, _) = source.read()?;
    let original = if native.rate() == WORK_RATE { native } else { prepare(&*backend()?, &native)? };
    let (start, frames) = passage(a, &original, &audio, &run.source.sha256)?;
    let length = original.seconds();
    if include_original && a.identify.is_none() {
        audio.push(original);
        entries.push(Entry {
            take: "original".into(),
            name: "Original mix".into(),
            run_dir: None,
            recipe: None,
            audio: None,
            preview_gain_db: 0.0,
            average_compression_db: None,
        });
    }
    if entries.len() < 2 {
        return Err(Error::invalid(
            "nothing_to_compare",
            "name at least two versions, or add --include-original",
        ));
    }

    let mut seed = [0u8; 8];
    getrandom::getrandom(&mut seed).map_err(|e| Error::runtime("no_randomness", e.to_string()))?;
    let mut rng = Rng::new(u64::from_le_bytes(seed));
    let mut order: Vec<usize> = (0..entries.len()).collect();
    if a.blind {
        for i in (1..order.len()).rev() {
            order.swap(i, (rng.unit() * (i + 1) as f64) as usize);
        }
    }

    let refs: Vec<&Audio> = order.iter().map(|i| &audio[*i]).collect();
    let matched = match_passage(&refs, start, frames)?;
    let mut entries: Vec<Entry> = order.iter().map(|i| entries[*i].clone()).collect();
    for (e, g) in entries.iter_mut().zip(&matched.gains_db) {
        e.preview_gain_db = *g;
    }

    let st = Staging::new(&a.out)?;
    let clips_dir = st.dir("clips")?;
    let mut decoded = Vec::new();
    let mut files = Vec::new();
    for (i, clip) in matched.clips.iter().enumerate() {
        let p = clips_dir.join(format!("{}.wav", i + 1));
        write_wav(&p, clip, FORMAT, 1)?;
        decoded.push(read_wav(&p)?.0);
        files.push(std::fs::read(&p).map_err(|e| Error::runtime("read_failed", e.to_string()))?);
    }
    let spread = spread_lu(&decoded)?;
    if spread > MATCH_TOLERANCE_LU {
        return Err(Error::no_result(
            "match_failed",
            format!("these versions still differ by {spread:.2} LU after matching"),
        )
        .hint("Try another passage with --start."));
    }

    let mut id = [0u8; 6];
    getrandom::getrandom(&mut id).map_err(|e| Error::runtime("no_randomness", e.to_string()))?;
    let trial_id = lastfader::audio::hex(&id);
    let mut warnings: Vec<String> = Vec::new();
    let mut difference = None;
    let (mode, answers, question, rounds) = match a.identify {
        Some(Identify::LessCompression) => {
            let (Some(x), Some(y)) = (entries[0].average_compression_db, entries[1].average_compression_db)
            else {
                return Err(Error::invalid(
                    "no_compression",
                    "both takes need a compressor that is doing something for this test",
                ));
            };
            let d = level_difference_db(&decoded[0], &decoded[1]);
            difference = Some(d);
            if residual_db(&decoded[0], &decoded[1]) < -60.0 || x == y {
                return Err(Error::no_result("no_difference", "these two takes are the same after matching")
                    .hint("Make a bigger change and try again."));
            }
            if d < SUBTLE_DB {
                warnings.push(format!(
                    "These takes never differ by more than {d:.1} dB after matching. That may be too small to hear; consider a bigger change."
                ));
            }
            // Which stored clip has less compression, and which clip plays as 1 in each round.
            let less = if x < y { 0 } else { 1 };
            let rounds: Vec<[usize; 2]> =
                (0..a.trials).map(|_| if rng.unit() < 0.5 { [0, 1] } else { [1, 0] }).collect();
            let answers: String = rounds.iter().map(|r| if r[0] == less { '1' } else { '2' }).collect();
            (Mode::Identify, Some(answers), Some("Which sounds less compressed?".to_string()), rounds)
        }
        None => {
            let twins = (0..decoded.len())
                .any(|i| (i + 1..decoded.len()).any(|j| residual_db(&decoded[i], &decoded[j]) < -40.0));
            if twins {
                warnings.push("At least two versions in this set are practically identical.".into());
            }
            (Mode::Pick, None, None, vec![])
        }
    };

    let trial = Trial {
        schema_version: lastfader::SCHEMA_VERSION,
        trial_id: trial_id.clone(),
        mode,
        blind: a.blind,
        source_sha256: run.source.sha256.clone(),
        start_frame: start,
        frames,
        sample_rate_hz: WORK_RATE,
        choices: entries.len(),
        rounds: rounds.len(),
        loudness_spread_lu: spread,
    };
    let names: Option<Vec<String>> =
        (!a.blind).then(|| entries.iter().map(|e| format!("{} ({})", e.name, e.take)).collect());
    let data = json!({
        "trial": trial_id, "mode": mode, "question": question, "rounds": rounds,
        "names": names,
        "songStart": start as f64 / WORK_RATE as f64, "songLength": length,
    });
    session::write(&st.path().join("index.html"), page_html(&data, &files))?;
    session::write(&st.path().join("trial.json"), session::pretty(&trial))?;
    let key = Key { trial_id: trial_id.clone(), choices: entries, answers, question };
    session::write(&st.dir("private")?.join("key.json"), session::pretty(&key))?;
    session::write(
        &st.path().join("private/README.txt"),
        "key.json says which number is which. Leave it closed until you've chosen,\nthen run: lastfader reveal\n",
    )?;
    let dir = st.finish()?;
    let page = dir.join("index.html");
    let at = |frame: usize| clock((frame as f64 / WORK_RATE as f64).floor());
    let mut text = format!(
        "Open {}\nIt plays {} to {} of {}, matched within {spread:.2} LU",
        page.display(),
        at(start),
        at(start + frames),
        clock(length.floor()),
    );
    for w in &warnings {
        text.push_str(&format!("\nNote: {w}"));
    }
    Ok(Outcome {
        body: json!({
            "run_dir": dir,
            "source_sha256": run.source.sha256,
            "artifacts": {"page": "index.html", "trial": "trial.json", "clips": "clips"},
            "trial_id": trial_id,
            "mode": mode,
            "blind": a.blind,
            "choices": trial.choices,
            "rounds": trial.rounds,
            "passage": {
                "start_seconds": start as f64 / WORK_RATE as f64,
                "seconds": frames as f64 / WORK_RATE as f64,
            },
            "loudness_spread_lu": spread,
            "largest_level_difference_db": difference,
            "warnings": warnings,
        }),
        text,
        partial: false,
    })
}

fn passage(a: &CompareArgs, original: &Audio, takes: &[Audio], source: &str) -> Result<(usize, usize)> {
    if let Some(dir) = &a.passage_from {
        let t: Trial = session::read_json(&dir.join("trial.json"))?;
        if t.source_sha256 != source {
            return Err(Error::invalid("different_sources", "that listening page used a different mix"));
        }
        return Ok((t.start_frame, t.frames));
    }
    let rate = WORK_RATE as f64;
    if !(a.duration.is_finite() && (3.0..=120.0).contains(&a.duration)) {
        return Err(Error::invalid("bad_passage", "--duration must be between 3 and 120 seconds"));
    }
    match a.start {
        None => {
            let loudest = loudest_passage(original, a.duration)?;
            Ok(where_they_differ(takes, loudest))
        }
        Some(s) if s.is_finite() && s >= 0.0 && s + 3.0 <= original.seconds() => {
            let start = (s * rate) as usize;
            Ok((start, ((a.duration * rate) as usize).min(original.frames() - start)))
        }
        Some(_) => Err(Error::invalid(
            "bad_passage",
            format!("--start must leave at least 3 seconds; the mix is {:.0} s long", original.seconds()),
        )),
    }
}

/// The loudest passage, unless the takes differ a lot more somewhere else, such as in one part.
fn where_they_differ(takes: &[Audio], (loudest, frames): (usize, usize)) -> (usize, usize) {
    let Some((first, others)) = takes.split_first() else { return (loudest, frames) };
    let second = first.rate() as usize;
    let mut apart = vec![0.0f64; first.frames().div_ceil(second)];
    for other in others {
        let pairs = || first.samples().iter().zip(other.samples()).map(|(a, b)| (*a as f64, *b as f64));
        // A difference in level alone doesn't count, because the clips are matched.
        let (both, own) = pairs().fold((0.0, 1e-20), |s, (a, b)| (s.0 + a * b, s.1 + b * b));
        for (i, (a, b)) in pairs().enumerate() {
            apart[i / 2 / second] += (a - b * both / own).powi(2);
        }
    }
    let within = |start: usize| apart.iter().skip(start / second).take(frames / second).sum::<f64>();
    let starts = (0..=first.frames().saturating_sub(frames)).step_by(second);
    let most = starts.max_by(|a, b| within(*a).total_cmp(&within(*b))).unwrap_or(loudest);
    (if within(most) > 2.0 * within(loudest) { most } else { loudest }, frames)
}
