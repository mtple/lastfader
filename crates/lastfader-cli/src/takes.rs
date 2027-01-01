//! analyze, render, revise and fixtures.
use crate::given::{Given, Work};
use crate::session::{self, Candidate, Run, Source, Staging};
use crate::{backend, Outcome, RenderArgs, ReviseArgs};
use lastfader::audio::file_sha256;
use lastfader::declip::declip;
use lastfader::describe::{
    describe, findings, lost_in_mono_db, stands_out, starting_point_in, Description, Profile, Reading,
    Reductions, RANGES,
};
use lastfader::faults::{upside_down, whole_side};
use lastfader::finished::{against_finished, how_much_it_means};
use lastfader::meter::{loudest_passage, GainTrace, METER};
use lastfader::recipe::{presets, Adapted, Provenance};
use lastfader::relate::{ending, relate};
use lastfader::render::{prepare, render as render_file, resolve, Rendered};
use lastfader::styles::{self, Style, ABOUT};
use lastfader::{
    fixtures as fx, measure, read_wav, write_wav, Audio, Backend, Error, Format, Recipe, Result, WavInfo,
    WORK_RATE,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// How a song compares with released records in a style.
pub fn against_style(style: &Style, heard: &Reading) -> Value {
    json!({"style": style.name, "findings": style.compare(heard), "about": ABOUT})
}

/// A song next to finished songs, as one short table. `beside` adds the same readings from other
/// versions or songs, under their own names.
pub fn finished_table(d: &Description, beside: &[(&str, &Description)]) -> Value {
    let rows = against_finished(d);
    let others: Vec<_> = beside.iter().map(|(name, d)| (*name, against_finished(d))).collect();
    let lines: Vec<Value> = (rows.iter())
        .map(|r| {
            let mut line = json!(r);
            for (name, theirs) in &others {
                let same = theirs.iter().find(|t| t.reading == r.reading);
                line[format!("{name}_db")] = json!(same.map(|t| t.this_db));
            }
            line
        })
        .collect();
    json!({
        "about": "Zero is the middle of 65 finished songs in 13 genres. Two in three are inside the span.",
        "rows": lines,
        "worth": how_much_it_means(&rows),
    })
}

/// The table as text. The words are what people call a lot of it and a little.
fn finished_text(d: &Description, reference: Option<&Description>) -> String {
    let rows = against_finished(d);
    let theirs = reference.map(against_finished);
    let mut text = format!(
        "\nAgainst 65 finished songs, in dB. Zero is the middle one, and two in three are inside the span.\n{:<41}{:>5}{:>16}{}  {:<8} a lot / a little\n",
        "",
        "this",
        "span",
        if theirs.is_some() { "  reference" } else { "" },
        "as far"
    );
    for r in &rows {
        let unusual = if r.how_unusual == "usual" { "" } else { r.how_unusual };
        let other = theirs.iter().flatten().find(|t| t.reading == r.reading);
        text.push_str(&format!(
            "  {:<12} {:<26}{:>+5.1}{:>16}{}  {unusual:<8} {} / {}\n",
            r.reading,
            r.what,
            r.this_db,
            format!("{:+.1} to {:+.1}", r.span_db[0], r.span_db[1]),
            other.map_or(String::new(), |t| format!("{:>+11.1}", t.this_db)),
            r.words[0],
            r.words[1],
        ));
    }
    if !rows.is_empty() {
        text.push_str(&format!("  {}\n", how_much_it_means(&rows)));
    }
    text
}

/// One section in a few numbers: its level and hits, and its tone against the whole song's.
pub fn brief(part: &Reading, whole: &Reading) -> Value {
    let tone = part.ranges_db.zip(whole.ranges_db).map(|(p, w)| -> Vec<f64> {
        p.iter().zip(w).map(|(p, w)| ((p - w) * 10.0).round() / 10.0 + 0.0).collect()
    });
    let mut all = json!({
        "loudness_lufs": part.loudness_lufs,
        "punch_db": part.punch_db,
        "width_db": part.width_db,
        "limiting_db": part.limiting_db,
        "compression_db": part.compression_db,
        "tone_against_song_db": tone,
    });
    if let Some(o) = all.as_object_mut() {
        o.retain(|_, v| !v.is_null());
    }
    all
}

pub fn analyze(
    input: &Path,
    reference: Option<&Path>,
    against: Option<&Path>,
    style: Option<&str>,
) -> Result<Outcome> {
    let style = style.map(styles::find).transpose()?;
    let given = Given::open(input, None, Work::Look)?;
    let (native, info) = given.read()?;
    let m = measure(&native)?;
    let faults = given.faults(&native, &info);
    let audio = audible(native)?;
    let (start, len) = loudest_passage(&audio, 30.0)?;
    let rate = audio.rate() as f64;
    let warnings = source_warnings(&audio, &info, m.integrated_lufs);
    let usual = style.clone().unwrap_or_else(Style::any);
    let point = starting_point_in(&usual, &audio, m.integrated_lufs, m.true_peak_dbtp);
    let profile = Profile::new(&audio);
    let sections = profile.sections();
    let d = profile.describe(&sections, &Reductions::default())?;
    let reference = match reference {
        Some(p) => {
            let (r, _) = Given::open(p, None, Work::Look)?.read()?;
            Some(describe(&audible(r)?, &[], &Reductions::default())?)
        }
        None => None,
    };
    let mut text = format!(
        "Loudness   {}\nTrue peak  {}\nAlready mastered? {}\n",
        unit(m.integrated_lufs, "LUFS"),
        unit(m.true_peak_dbtp, "dBTP"),
        point.already_mastered
    );
    for e in point.evidence.iter().chain(&point.advice) {
        text.push_str(&format!("  {e}\n"));
    }
    for (s, r) in sections.iter().zip(&d.sections) {
        text.push_str(&format!(
            "{:<30} {:>11}   punch {:.1} dB\n",
            s.label(),
            unit(r.loudness_lufs, "LUFS"),
            r.punch_db
        ));
    }
    if !faults.is_empty() {
        text.push_str("\nCheck the file:\n");
    }
    for f in &faults {
        text.push_str(&format!("  {}\n", f.text));
    }
    let stands_out = stands_out(&audio, &sections, &d);
    text.push_str("\nWhat stands out, against the rest of the song:\n");
    for f in &stands_out {
        text.push_str(&format!("  {}\n", f.text));
    }
    if stands_out.is_empty() {
        text.push_str("  Nothing. It's even from start to finish.\n");
    }
    text.push_str(&finished_text(&d, reference.as_ref()));
    let in_style = style.as_ref().map(|s| {
        let mut body = against_style(s, &d.overall);
        text.push_str(&format!("\nAgainst released records ({}):\n", s.name));
        for f in s.compare(&d.overall) {
            text.push_str(&format!("  {}\n", f.text));
        }
        if point.already_mastered == "no" {
            let note = "It hasn't been mastered yet, so expect it to be quieter and less dense than these.";
            text.push_str(&format!("  {note}\n"));
            body["note"] = json!(note);
        }
        text.push_str(&format!("  {ABOUT}\n"));
        body["usual"] = json!(s);
        body
    });
    let against = match against {
        Some(p) => {
            let mut other = Given::open(p, None, Work::Look)?.read()?.0;
            if other.rate() != audio.rate() {
                other = backend()?.resample(&other, audio.rate())?;
            }
            let relation = relate(&audio, &other);
            let other = other.starting_at(relation.starts_later_seconds).with_frames(audio.frames());
            let other = describe(&other, &sections, &Reductions::default())?;
            let mut found = findings(&sections, ("this file", &d), ("the other file", &other));
            found.extend(relation.changes.iter().cloned());
            text.push_str(&format!("\nThe other file: {}. {}\n", relation.verdict, relation.meaning));
            text.push_str("In the other file, compared with this one:\n");
            for f in &found {
                text.push_str(&format!("  {}\n", f.text));
            }
            Some(json!({
                "relation": relation,
                "findings": found,
                "against_finished": finished_table(&other, &[("this_file", &d)]),
            }))
        }
        None => None,
    };
    for w in &warnings {
        text.push_str(&format!("Note: {w}\n"));
    }
    let rows: Vec<Value> = (sections.iter().zip(&d.sections))
        .map(|(s, r)| json!({"section": s, "reading": brief(r, &d.overall)}))
        .collect();
    Ok(Outcome {
        body: json!({
            "source_sha256": file_sha256(&given.wav)?,
            "format": info,
            "measured": m,
            "meter": METER,
            "starting_point": point,
            "faults": faults,
            "stands_out": stands_out,
            "against_finished": finished_table(&d, &reference.iter().map(|r| ("reference", r)).collect::<Vec<_>>()),
            "against_style": in_style,
            "sections": rows,
            "tone_order": RANGES.map(|r| r.0),
            "against": against,
            "loudest_passage": {"start_seconds": start as f64 / rate, "seconds": len as f64 / rate},
            "warnings": warnings,
        }),
        text: text.trim_end().into(),
        partial: false,
    })
}

pub fn unit(v: Option<f64>, u: &str) -> String {
    v.map_or("not measurable".into(), |v| format!("{v:.1} {u}"))
}

/// Brings a file above 48 kHz down, so sound nobody can hear doesn't count as highs.
/// A build without effects measures it as it is.
fn audible(audio: Audio) -> Result<Audio> {
    if audio.rate() <= WORK_RATE {
        return Ok(audio);
    }
    backend().map_or(Ok(audio.clone()), |b| prepare(&*b, &audio))
}

/// Sound this far under the song's loudness when the file stops isn't missed.
const FADED_DB: f64 = 30.0;
/// Closer than this, the music itself is still going.
const PLAYING_DB: f64 = 15.0;

pub fn source_warnings(a: &Audio, format: &WavInfo, lufs: Option<f64>) -> Vec<String> {
    let mut w: Vec<String> = format.note.iter().cloned().collect();
    if format.channels == 1 {
        w.push("This is a mono file, so it plays the same from both sides.".into());
    }
    let end = ending(a);
    if end.silence_seconds >= 3.0 {
        w.push(format!("There are {:.0} seconds of silence at the end.", end.silence_seconds));
    }
    w.extend(cut_off(a, lufs));
    w
}

/// Speaks up when the file stops before the sound does.
pub fn cut_off(a: &Audio, lufs: Option<f64>) -> Option<String> {
    // How far the last moment's peak is under the song's loudness.
    let under = ending(a).cut_off_at_db.zip(lufs).map(|(db, l)| l - db).filter(|u| *u < FADED_DB)?;
    Some(if under < PLAYING_DB {
        "The music is still playing when the file stops. That's normal for a clip. If this is the whole song, the export ended early.".into()
    } else {
        format!("The last sound stops {under:.0} dB under the song's level, before it has faded out. Ask if that's on purpose.")
    })
}

pub struct Job {
    pub recipe: Recipe,
    pub adapted: Option<Adapted>,
    pub parent: Option<String>,
}

pub struct Mix {
    pub audio: Audio,
    /// Whether one side of `audio` was turned over.
    flipped: bool,
    /// Where it is now. The folder that `source` says may not have its real name yet.
    wav: PathBuf,
    pub source: Source,
}

impl Mix {
    /// Does the repairs a recipe asks for, and says when there was nothing to repair.
    pub fn repair(&mut self, b: &dyn Backend, r: &Recipe) -> Result<Option<String>> {
        self.flip(r.flip.enabled);
        if !r.declip.enabled {
            return Ok(None);
        }
        let Some(repaired) = declip(&read_wav(&self.wav)?.0) else {
            return Ok(Some("Nothing in this file is clipped, so declip left it as it is.".into()));
        };
        (self.audio, self.flipped) = (prepare(b, &repaired)?, false);
        self.flip(r.flip.enabled);
        Ok(None)
    }

    pub fn flip(&mut self, on: bool) {
        if self.flipped != on {
            (self.audio, self.flipped) = (self.audio.flipped(), on);
        }
    }

    /// Speaks up when one side was turned over in a mix that wasn't upside down.
    pub fn wrong_flip(&self) -> Result<Option<String>> {
        if !self.flipped {
            return Ok(None);
        }
        let before = self.audio.flipped();
        if upside_down(&before) {
            return Ok(None);
        }
        let lost = |a: &Audio| Ok(lost_in_mono_db(&describe(a, &[], &Reductions::default())?.overall));
        let (was, now) = (lost(&before)?, lost(&self.audio)?);
        let undo = if now > was {
            ", so take it back. (With: lastfader change, and --set flip.enabled=false)"
        } else {
            "."
        };
        Ok(Some(format!("This mix didn't look upside down, and with one side flipped it loses {now:.1} dB in mono instead of {was:.1} dB{undo}")))
    }
}

pub fn open_mix(b: &dyn Backend, input: &Given) -> Result<Mix> {
    let (native, format) = input.read()?;
    let path = input.saved.clone();
    session::nameable(&path)?;
    let source = Source { path, sha256: file_sha256(&input.wav)?, format, measured: measure(&native)? };
    Ok(Mix { audio: prepare(b, &native)?, flipped: false, source, wav: input.wav.clone() })
}

pub fn save_take(
    b: &dyn Backend,
    st: &Staging,
    mix: &Mix,
    n: usize,
    job: &Job,
) -> Result<(Candidate, Rendered)> {
    let id = format!("{n:04}");
    let audio = format!("audio/{id}.wav");
    st.dir("audio")?;
    let mut out = render_file(b, &mix.audio, &job.recipe, &st.path().join(&audio))?;
    out.recipe.provenance = Some(Provenance {
        source_sha256: mix.source.sha256.clone(),
        backend: b.name().into(),
        backend_version: b.version().into(),
        engine_version: env!("CARGO_PKG_VERSION").into(),
        adapted_with: job.adapted.clone(),
        parent: job.parent.clone(),
    });
    let recipe = format!("recipes/{id}.toml");
    session::write(&st.dir("recipes")?.join(format!("{id}.toml")), out.recipe.to_toml())?;
    let trace = match &out.trace {
        Some(t) => {
            session::write(&st.dir("traces")?.join(format!("{id}.csv")), t.to_csv())?;
            Some(format!("traces/{id}.csv"))
        }
        None => None,
    };
    let candidate = Candidate {
        label: ((b'A' + (n - 1) as u8) as char).to_string(),
        id,
        name: out.recipe.name.clone(),
        effects: out.recipe.active_effects().iter().map(|s| s.to_string()).collect(),
        recipe,
        audio,
        trace,
        pcm_sha256: out.audio.pcm_sha256(),
        report: out.report.clone(),
    };
    Ok((candidate, out))
}

#[allow(clippy::too_many_arguments)]
pub fn save_run(
    b: &dyn Backend,
    st: Staging,
    mix: &Mix,
    candidates: Vec<Candidate>,
    attempts: &[Value],
    parent: Option<String>,
    command: &str,
    mut body: Value,
) -> Result<Value> {
    let lines: String = attempts.iter().map(|a| format!("{a}\n")).collect();
    session::write(&st.path().join("renders.jsonl"), lines)?;
    let run = Run {
        schema_version: lastfader::SCHEMA_VERSION,
        tool_version: env!("CARGO_PKG_VERSION").into(),
        created_unix: session::now(),
        source: mix.source.clone(),
        backend: b.name().into(),
        backend_version: b.version().into(),
        meter: METER.into(),
        platform: session::platform(),
        parent,
        candidates: candidates.clone(),
    };
    session::write(&st.path().join("run.json"), session::pretty(&run))?;
    let extra = json!({
        "source_sha256": mix.source.sha256,
        "source_measured": mix.source.measured,
        "artifacts": {"run": "run.json", "result": "result.json", "attempts": "renders.jsonl"},
        "candidates": candidates,
    });
    let b = body.as_object_mut().expect("object");
    b.extend(extra.as_object().expect("object").clone());
    let partial = b.get("failures").is_some_and(|f| f.as_array().is_some_and(|a| !a.is_empty()));
    let saved = crate::envelope(command, if partial { "partial" } else { "ok" }, body.clone());
    session::write(&st.path().join("result.json"), session::pretty(&saved))?;
    let dir = st.finish()?;
    body["run_dir"] = json!(dir);
    Ok(body)
}

pub fn render(a: &RenderArgs) -> Result<Outcome> {
    let recipes = match (&a.recipe, a.variations) {
        (Some(p), _) => {
            let text = std::fs::read_to_string(p).map_err(|e| {
                Error::invalid("unreadable_file", format!("cannot read {}: {e}", p.display()))
            })?;
            vec![Recipe::from_toml(&text)?]
        }
        (None, Some(n)) if (1..=5).contains(&n) => presets().into_iter().take(n).collect(),
        _ => return Err(Error::invalid("bad_variations", "--variations must be between 1 and 5")),
    };
    let st = Staging::new(&a.out)?;
    // Check the audio before looking for a backend, so a bad file gets the clearer message.
    let given = Given::open(&a.input, st.keep("mix"), Work::Start)?;
    let (native, format) = given.read()?;
    let b = backend()?;
    let mut mix = open_mix(&*b, &given)?;
    let mut warnings = source_warnings(&mix.audio, &format, mix.source.measured.integrated_lufs);
    let flip = recipes.iter().all(|r| r.flip.enabled);
    let faults = given.faults(&native, &format).into_iter().filter(|f| !(flip && whole_side(f)));
    warnings.extend(faults.map(|f| f.text));
    let (mut done, mut attempts, mut failures) = (Vec::new(), Vec::new(), Vec::new());
    for (i, recipe) in recipes.into_iter().enumerate() {
        let id = format!("{:04}", i + 1);
        let mut adapted = None;
        if let Some(p) = &recipe.provenance {
            if p.source_sha256 != mix.source.sha256 && !a.allow_different_source {
                return Err(Error::invalid("different_source", "this recipe was fitted to a different mix")
                    .hint("Add --allow-different-source to use its exact numbers anyway."));
            }
            if p.backend_version != b.version() || p.backend != b.name() {
                warnings.push(format!(
                    "This recipe was made with {}, and this machine has {}. The result may differ.",
                    p.backend_version,
                    b.version()
                ));
            }
            adapted = p.adapted_with.clone();
        }
        let parent = recipe.provenance.as_ref().and_then(|p| p.parent.clone());
        warnings.extend(mix.repair(&*b, &recipe)?);
        warnings.extend(mix.wrong_flip()?);
        let result = resolve(&*b, &mix.audio, &recipe).and_then(|(r, fresh)| {
            save_take(&*b, &st, &mix, i + 1, &Job { recipe: r, adapted: fresh.or(adapted), parent })
        });
        match result {
            Ok((c, out)) => {
                for w in &c.report.warnings {
                    warnings.push(format!("{}: {w}", c.label));
                }
                if !mix.flipped && same_as_original(&mix.audio, &out.audio) {
                    warnings
                        .push(format!("{} sounds the same as the original once volume is matched.", c.label));
                }
                attempts
                    .push(json!({"id": id, "status": "ok", "audio": c.audio, "pcm_sha256": c.pcm_sha256}));
                done.push(c);
            }
            Err(e) => {
                let f = json!({"id": id, "status": "failed", "code": e.code, "message": e.message});
                attempts.push(f.clone());
                failures.push((f, e));
            }
        }
    }
    if done.is_empty() {
        return Err(failures.remove(0).1);
    }
    let partial = !failures.is_empty();
    let text = summary(&done, &a.out, &warnings);
    let body = json!({
        "warnings": warnings,
        "failures": failures.into_iter().map(|f| f.0).collect::<Vec<_>>(),
        "converted": given.converted,
    });
    let body = save_run(&*b, st, &mix, done, &attempts, None, "render", body)?;
    Ok(Outcome { body, text, partial })
}

fn same_as_original(mix: &Audio, take: &Audio) -> bool {
    let dot = |a: &Audio, b: &Audio| {
        a.samples().iter().zip(b.samples()).map(|(x, y)| *x as f64 * *y as f64).sum::<f64>()
    };
    let g = dot(mix, take) / dot(mix, mix).max(1e-20);
    let scaled = mix.gained(20.0 * g.max(1e-9).log10());
    lastfader::preview::residual_db(&scaled, take) < -50.0
}

fn summary(cs: &[Candidate], out: &Path, warnings: &[String]) -> String {
    let mut s = String::new();
    for c in cs {
        s.push_str(&format!(
            "{}  {:<14} {:>12} {:>11}{}\n",
            c.label,
            c.name,
            unit(c.report.output.integrated_lufs, "LUFS"),
            unit(c.report.output.true_peak_dbtp, "dBTP"),
            c.report
                .compressor
                .as_ref()
                .and_then(|g| g.average_db)
                .map_or(String::new(), |g| format!("   {g:.1} dB average compression")),
        ));
    }
    for w in warnings {
        s.push_str(&format!("Note: {w}\n"));
    }
    s + &format!("Saved in {}", out.display())
}

pub fn revise(a: &ReviseArgs) -> Result<Outcome> {
    let (dir, run, takes) = session::load(&a.take)?;
    let [parent] = takes.as_slice() else {
        return Err(Error::invalid("take_needed", "name one take to revise, such as takes/B"));
    };
    let old = session::load_recipe(&dir, parent)?;
    let mut new = old.clone();
    let mut changes = Vec::new();
    for s in &a.set {
        let (key, value) = s.split_once('=').ok_or_else(|| {
            Error::invalid("bad_setting", format!("'{s}' should look like compressor.ratio=1.75"))
        })?;
        let before = new.set(key, value)?;
        // Setting it again gives what it is now.
        changes.push(json!({"setting": key, "from": before, "to": new.clone().set(key, value)?}));
    }
    if new == old {
        return Err(Error::invalid("nothing_changed", "those settings already have those values"));
    }
    let st = Staging::new(&a.out)?;
    let source = session::locate_source(&dir, &run, a.input.as_deref(), st.keep("mix"))?;
    let b = backend()?;
    let mut mix = open_mix(&*b, &source)?;
    mix.repair(&*b, &old)?;
    let mut warnings = Vec::new();

    // Rebuild the parent first: this proves the saved settings still make the same
    // audio, and gives the revision an exact "before" to be measured against.
    let check = st.path().join("parent-check.wav");
    let again = render_file(&*b, &mix.audio, &old, &check)?;
    let _ = std::fs::remove_file(&check);
    let reproduced = again.audio.pcm_sha256() == parent.pcm_sha256;
    if !reproduced {
        warnings.push(format!(
            "{} could not be rebuilt exactly here. It was made with {} and this machine has {}.",
            parent.label,
            run.backend_version,
            b.version()
        ));
    }

    if (&new.declip, &new.flip) != (&old.declip, &old.flip) {
        mix = open_mix(&*b, &source)?;
        warnings.extend(mix.repair(&*b, &new)?);
        warnings.extend(mix.wrong_flip()?);
    }
    let run_name = dir.file_name().map_or("takes".into(), |n| n.to_string_lossy().into_owned());
    let parent_ref = format!("{run_name}/{}", parent.label);
    new.name = format!("{} (revised)", old.name.trim_end_matches(" (revised)"));
    let adapted = old.provenance.as_ref().and_then(|p| p.adapted_with.clone());
    let job = Job { recipe: new, adapted, parent: Some(parent_ref.clone()) };
    let (c, out) = save_take(&*b, &st, &mix, 1, &job)?;
    warnings.extend(c.report.warnings.iter().cloned());

    let compression = match (&again.trace, &out.trace) {
        (Some(x), Some(y)) => Some(before_after(x, y)),
        _ => None,
    };
    let (p, q) = (&again.report, &c.report);
    let peak = |r: &lastfader::render::Report| r.limiter.as_ref().map(|l| l.peak_db);
    let diff = json!({
        "parent": parent_ref,
        "parent_reproduced_exactly": reproduced,
        "settings": changes,
        "average_compression_db": compression,
        "integrated_lufs": {"from": p.output.integrated_lufs, "to": q.output.integrated_lufs},
        "true_peak_dbtp": {"from": p.output.true_peak_dbtp, "to": q.output.true_peak_dbtp},
        "limiter_peak_reduction_db": {"from": peak(p), "to": peak(q)},
        "limiter_internal_limit_db": {"from": p.delivery.internal_limit_db, "to": q.delivery.internal_limit_db},
    });
    let mut text = String::new();
    for ch in &changes {
        text.push_str(&format!("{}: {} to {}\n", ch["setting"].as_str().unwrap_or(""), ch["from"], ch["to"]));
    }
    if let Some(Value::Object(m)) = &compression {
        if let (Some(f), Some(t)) = (m["from"].as_f64(), m["to"].as_f64()) {
            text.push_str(&format!("Average compression: {f:.1} dB to {t:.1} dB\n"));
        }
    }
    text.push_str(&format!(
        "Loudness: {} to {}\n",
        unit(p.output.integrated_lufs, "LUFS"),
        unit(q.output.integrated_lufs, "LUFS")
    ));
    for w in &warnings {
        text.push_str(&format!("Note: {w}\n"));
    }
    text.push_str(&format!("Saved as A in {}", a.out.display()));
    let attempts = [json!({"id": c.id, "status": "ok", "audio": c.audio, "pcm_sha256": c.pcm_sha256})];
    let body = json!({"warnings": warnings, "change": diff});
    let body = save_run(&*b, st, &mix, vec![c], &attempts, Some(parent_ref), "revise", body)?;
    Ok(Outcome { body, text, partial: false })
}

/// Average reduction for both takes over the same moments: wherever the parent was compressing.
fn before_after(parent: &GainTrace, revised: &GainTrace) -> Value {
    let mask = parent.mask();
    let share = mask.iter().filter(|m| **m).count() as f64 / mask.len().max(1) as f64;
    json!({
        "from": parent.mean_over(&mask),
        "to": revised.mean_over(&mask),
        "measured_over": "moments where the parent reduced gain by at least 0.1 dB",
        "share_of_song": share,
    })
}

pub fn fixtures(out: &Path, seed: u64) -> Result<Outcome> {
    let st = Staging::new(out)?;
    write_wav(&st.path().join("song.wav"), &fx::song(48_000, seed), Format::Pcm24, seed)?;
    write_wav(&st.path().join("song-441.wav"), &fx::song(44_100, seed), Format::Pcm24, seed)?;
    write_wav(&st.path().join("tone.wav"), &fx::tone(48_000, 1000.0, -6.0, 10.0), Format::Float32, seed)?;
    let dir = st.finish()?;
    Ok(Outcome {
        text: format!("Synthetic test audio saved in {}", dir.display()),
        body: json!({
            "run_dir": dir,
            "synthetic": true,
            "artifacts": {"song": "song.wav", "song_44100": "song-441.wav", "tone": "tone.wav"},
        }),
        partial: false,
    })
}
