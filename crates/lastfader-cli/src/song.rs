//! One folder per song: start, change, status, listen and finish.
//! Every version is a normal run folder, so compare and reveal work on them too.
mod like;

use crate::compare::page_html;
use crate::did;
use crate::given::{Given, Keep, Work};
use crate::session::{self, Run, Staging};
use crate::takes::{
    against_style, brief, cut_off, finished_table, open_mix, save_run, save_take, source_warnings, unit, Job,
    Mix,
};
use crate::{backend, ChangeArgs, FinishArgs, ListenArgs, Outcome, PickArgs, StartArgs, StartingPoint};
use lastfader::audio::{encode_wav, file_sha256};
use lastfader::deep;
use lastfader::describe::{
    clock, describe, fades_in_mono, findings, list, lost_in_mono_db, percentile, starting_point,
    starting_point_in, too_alike, Description, Finding, Profile, Reading, Reductions, Section, RANGES,
};
use lastfader::destination::{self, playback_change, Codec, Destination, PLAYBACK_LUFS};
use lastfader::dsp::{folded_to_mono, high_passed};
use lastfader::faults::{faults, whole_side};
use lastfader::fit::{evener_bass, loud_note, note_gain, EVENER_BASS};
use lastfader::meter::{loudest_passage, loudness};
use lastfader::mono::lost_in_mono;
use lastfader::note::{self, Note};
use lastfader::preview::{match_passage, FORMAT};
use lastfader::recipe::{differences, Band, Eq, Ride, Shape};
use lastfader::relate::{ending, relate, Relation};
use lastfader::render::{
    fit_level, format_name, keep_level, prepare, render, render_until, resolve, Rendered, MOST_DRIVE,
};
use lastfader::render::{AS_WIDE_AS_IT_GOES, HARDLY_ANY_WIDTH};
use lastfader::styles::{self, Style, ABOUT};
use lastfader::tone::{lifts_body, says_now, Curve};
use lastfader::vinyl::{bass_out_of_phase, s_sounds, OutOfPhase, BASS_HZ};
use lastfader::{measure, read_wav, sound, Audio, Backend, Error, Recipe, Result, WORK_RATE};
use like::{Like, Old};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// song.json. Private: it holds paths and what the musician said.
#[derive(Serialize, Deserialize)]
struct Song {
    schema_version: u32,
    title: String,
    source: Input,
    starting_point: StartingPoint,
    destinations: Vec<String>,
    my_master: Option<Input>,
    #[serde(default)]
    my_master_heard: Option<Description>,
    #[serde(default)]
    my_master_relation: Option<Relation>,
    reference: Option<Reading>,
    /// The style's name, for comparing with released records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    style: Option<String>,
    sections: Vec<Section>,
    /// What's wrong with the file they gave, as far as we can tell. Folders from before this was saved
    /// don't have it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    faults: Vec<Finding>,
    /// The passage on the listening page, in seconds.
    passage: (f64, f64),
    /// Whether the page they have now plays all of the song instead. The next version's page doesn't.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    whole_page: bool,
    versions: Vec<Version>,
    #[serde(default)]
    finished: Vec<Finished>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picked: Option<Picked>,
    /// The older song that `start --like` took the settings from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    like: Option<Like>,
    /// song.json as it was read, to notice when another command saves it in the meantime.
    #[serde(skip)]
    read: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Input {
    path: PathBuf,
    sha256: String,
    /// The name of the file they gave, if that wasn't a WAV. This one was made from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made_from: Option<String>,
}

impl Input {
    fn new(given: &Given) -> Result<Self> {
        let made_from = given.converted.as_ref().map(|c| c.from.clone());
        Ok(Self { path: given.saved.clone(), sha256: file_sha256(&given.wav)?, made_from })
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct Version {
    name: String,
    from: String,
    said: Option<String>,
    meant: Option<String>,
    sound: Vec<String>,
    /// Exact settings, from `--set`. Folders from before this was saved don't have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    set: Option<Vec<String>>,
    /// The parts of the song it changed. Empty means all of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    at: Vec<String>,
    created_unix: u64,
}

/// The version the musician chose, in their words.
#[derive(Serialize, Deserialize, Clone)]
struct Picked {
    version: String,
    said: Option<String>,
    /// Others they liked just as much.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tie: Vec<String>,
    /// How many versions there were. More now means they went on after choosing.
    of: usize,
}

#[derive(Serialize, Deserialize)]
struct Finished {
    folder: String,
    version: String,
    destinations: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Heard {
    original: Description,
    this: Description,
}

fn load(dir: &Path) -> Result<Song> {
    session::nameable(dir)?;
    let file = dir.join("song.json");
    if !file.is_file() {
        let full = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        let hint = if Path::new("song.json").is_file() {
            "You're inside a song folder now. Use . for this one, or go up one folder."
        } else {
            "If the song was started somewhere else, go to that folder first or give the full path. For a new song: lastfader start mix.wav --out mysong"
        };
        return Err(Error::invalid(
            "song_not_found",
            format!("there's no song folder at {}", full.display()),
        )
        .hint(hint));
    }
    let read = std::fs::read(&file).ok();
    let song = Song { read, ..session::read_json(&file)? };
    if song.schema_version > lastfader::SCHEMA_VERSION {
        return Err(Error::invalid("newer_song", "this song was made with a newer version of Last Fader")
            .hint("Update Last Fader, then try again."));
    }
    // Each version comes from the original or an earlier one. Following them back would never end otherwise.
    if (0..song.versions.len()).any(|i| song.versions[i..].iter().any(|v| v.name == song.versions[i].from)) {
        return Err(Error::invalid("damaged_file", format!("{} has its versions mixed up", file.display()))
            .hint("Bring it back from a backup, or start the song again from the mix."));
    }
    if song.versions.is_empty() || song.sections.is_empty() || song.destinations.is_empty() {
        return Err(damaged(&file));
    }
    Ok(song)
}

fn damaged(file: &Path) -> Error {
    Error::invalid("damaged_file", format!("{} is missing parts", file.display()))
        .hint("Bring it back from a backup, or start the song again from the mix.")
}

/// How a version sounds, next to the original.
fn heard(dir: &Path, song: &Song, version: &str) -> Result<Heard> {
    let file = dir.join(version).join("heard.json");
    let heard: Heard = session::read_json(&file)?;
    let whole = |d: &Description| d.sections.len() == song.sections.len();
    if whole(&heard.original) && whole(&heard.this) {
        return Ok(heard);
    }
    Err(damaged(&file))
}

fn save(dir: &Path, song: &mut Song) -> Result<()> {
    still_the_same(dir, song)?;
    let text = session::pretty(song).into_bytes();
    replace(&dir.join("song.json"), &text)?;
    song.read = Some(text);
    Ok(())
}

/// Another command can save the song while this one is paused, or where folders can't be locked.
/// Saving over it would lose that.
fn still_the_same(dir: &Path, song: &Song) -> Result<()> {
    if std::fs::read(dir.join("song.json")).ok() == song.read {
        return Ok(());
    }
    let why = "another command changed this song in the meantime, so this wasn't saved";
    Err(Error::invalid("song_changed", why)
        .hint("See what's there now with: lastfader status mysong. Then do this again if it's still needed."))
}

/// Writes beside the target, then swaps it in, so a crash can't leave half a file.
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("partial-{}", std::process::id()));
    session::write(&tmp, bytes)
        .and_then(|()| {
            let failed = |e| Error::runtime("write_failed", format!("cannot write {}: {e}", path.display()));
            std::fs::rename(&tmp, path).map_err(failed)
        })
        .inspect_err(|_| drop(std::fs::remove_file(&tmp)))
}

/// Saves the song along with a folder that was just made for it. If that fails, neither stays.
fn save_with(dir: &Path, song: &mut Song, made: &str) -> Result<()> {
    save(dir, song).inspect_err(|_| drop(std::fs::remove_dir_all(dir.join(made))))
}

fn which(why: &str, flag: &str, example: &str) -> Error {
    Error::invalid("which_version", format!("{why}, so say which one they want"))
        .hint(format!("Add {flag} {example}, or whichever they picked."))
}

impl Song {
    fn hands_off(&self) -> bool {
        self.starting_point == StartingPoint::Mastered
    }
    /// The part that the page they have now plays.
    fn on_page(&self) -> (f64, f64) {
        if self.whole_page {
            (0.0, self.length())
        } else {
            self.passage
        }
    }
    fn length(&self) -> f64 {
        self.sections.last().map_or(0.0, |s| s.end_seconds)
    }
    fn version(&self, name: Option<&str>) -> Result<&Version> {
        match name {
            None => {
                self.versions.last().ok_or_else(|| Error::invalid("no_versions", "this song has no versions"))
            }
            Some(n) => self.versions.iter().find(|v| v.name.eq_ignore_ascii_case(n)).ok_or_else(|| {
                let have: Vec<_> = self.versions.iter().map(|v| v.name.as_str()).collect();
                Error::invalid("version_not_found", format!("there's no version '{n}'"))
                    .hint(format!("It has: {}", have.join(", ")))
            }),
        }
    }
    /// The version they chose, if nothing has been made since.
    fn settled(&self) -> Option<&str> {
        self.picked.as_ref().filter(|p| p.of == self.versions.len()).map(|p| p.version.as_str())
    }
    fn pick(&mut self, version: String, said: Option<String>, tie: Vec<String>) {
        // Naming the same one again, such as with finish, keeps what they said about it.
        let old = self.picked.take().filter(|p| p.version == version && said.is_none());
        let (said, old) = old.map_or((said, vec![]), |p| (p.said, p.tie));
        let tie = if tie.is_empty() { old } else { tie };
        self.picked = Some(Picked { version, said, tie, of: self.versions.len() });
    }
    /// A version and everything it was made from, newest first.
    fn line<'a>(&'a self, name: &str) -> Vec<&'a Version> {
        let find = |n: &str| self.versions.iter().find(|v| v.name == n);
        std::iter::successors(find(name), |v| find(&v.from)).collect()
    }
    /// Whether it was there when they chose, and isn't the one they chose or on the way to it.
    fn turned_down(&self, v: &Version) -> bool {
        self.picked.as_ref().is_some_and(|p| {
            self.versions.iter().take(p.of).any(|w| w.name == v.name)
                && !self.line(&p.version).iter().any(|w| w.name == v.name)
        })
    }
    /// Whether it was up against the one they chose: made from it, or from the same version. Others may
    /// have lost earlier, or never been played, and the folder doesn't say which.
    fn beside_the_pick(&self, v: &Version) -> bool {
        let chosen = self.picked.as_ref().and_then(|p| self.versions.iter().find(|w| w.name == p.version));
        chosen.is_some_and(|p| v.from == p.name || v.from == p.from)
    }
    /// Whether nothing was made from it, not counting what they turned down.
    fn is_last(&self, v: &Version) -> bool {
        let after = |w: &&Version| w.name != v.name && self.line(&w.name).iter().any(|l| l.name == v.name);
        self.versions.iter().filter(after).all(|w| self.turned_down(w))
    }
    /// The versions that could still be the one, when there's more than one and nobody has said which.
    /// Going on from a version settles it against the other ways they'd tried by then. A second try from
    /// the same place settles nothing, and neither does going back to one that lost, so those all stay.
    fn undecided(&self) -> Vec<&str> {
        if self.settled().is_some() {
            return vec![];
        }
        let has = |line: &[&Version], v: &str| line.iter().any(|l| l.name == v);
        let mut lost: Vec<&str> = Vec::new();
        for (i, new) in self.versions.iter().enumerate() {
            if let Some(p) = self.picked.as_ref().filter(|p| p.of == i) {
                // Choosing one brings it back, even if they'd gone on from another.
                let line = self.line(&p.version);
                lost.retain(|v| !has(&line, v));
            }
            let line = self.line(&new.from);
            if lost.contains(&new.from.as_str()) {
                lost.retain(|v| !has(&line, v));
            } else if !line.is_empty() {
                let earlier = &self.versions[..i];
                if earlier.iter().any(|v| v.from == new.from && !self.turned_down(v)) {
                    continue;
                }
                let others = earlier.iter().map(|v| v.name.as_str());
                lost.extend(others.filter(|v| !has(&line, v) && !has(&self.line(v), &new.from)));
            }
        }
        let open = self.versions.iter().filter(|v| self.is_last(v) && !self.turned_down(v));
        let all: Vec<&str> = open.map(|v| v.name.as_str()).filter(|v| !lost.contains(v)).collect();
        if all.len() > 1 {
            all
        } else {
            vec![]
        }
    }
    /// The version they named, the one they chose, or the newest. Never guesses between versions they
    /// were choosing from.
    fn chosen(&self, name: Option<&str>, flag: &str) -> Result<&Version> {
        if name.is_some() {
            return self.version(name);
        }
        let open = self.undecided();
        if let Some((last, rest)) = open.split_last() {
            let why = format!("{} and {last} went different ways", rest.join(", "));
            let chose = self.picked.as_ref().map(|p| p.version.as_str()).filter(|p| rest.contains(p));
            return Err(which(&why, flag, chose.unwrap_or(rest[0])));
        }
        self.version(self.settled())
    }
    /// The version to finish. If they went on after choosing one, only they know which it is now.
    fn to_finish(&self, name: Option<&str>) -> Result<&Version> {
        let v = self.chosen(name, "--version")?;
        match &self.picked {
            Some(p) if name.is_none() && self.settled().is_none() => {
                let why = format!("they chose {}, and {} was made after that", p.version, v.name);
                Err(which(&why, "--version", &p.version))
            }
            _ => Ok(v),
        }
    }
    /// The versions on the way to `from` that used a word on the whole song or on this part, or took
    /// some of it back there, oldest first. For `evener-bass`, a part only says which note it is.
    fn uses(&self, from: &str, word: &str, at: Option<(f64, f64)>) -> Vec<&Version> {
        let there = |t: &String, at| part(t, &self.sections).is_ok_and(|p| sound::same_part(at, p));
        let here = |v: &Version| {
            word == EVENER_BASS || at.map_or(v.at.is_empty(), |at| v.at.iter().any(|t| there(t, at)))
        };
        let mut line = self.line(from);
        line.retain(|v| here(v) && v.sound.iter().any(|w| sound::is_word(w, word)));
        line.reverse();
        line
    }
    /// A name for the next version. A folder can be there without being listed, if the command that
    /// made it was stopped or `song.json` came from a backup. It may be wanted, so it's left alone.
    fn next_version(&self, dir: &Path) -> String {
        let numbers = self.versions.iter().filter_map(|v| v.name.strip_prefix('v')?.parse::<usize>().ok());
        let next = numbers.max().unwrap_or(0) + 1;
        (next..).map(|n| format!("v{n}")).find(|n| !dir.join(n).exists()).expect("some name is free")
    }
    fn newest_use(&self, from: &str, word: &str) -> Option<&Version> {
        self.line(from).into_iter().find(|v| v.sound.iter().any(|w| sound::is_word(w, word)))
    }
    /// Where a word taken back without a place goes: where it was last used, because that's the last
    /// thing they heard it do. After two times there, hardly anything is left, so it's the use before.
    fn last_used(&self, from: &str, word: &str) -> Vec<String> {
        if word == EVENER_BASS {
            return vec![];
        }
        let mut used = self.line(from);
        used.retain(|v| v.sound.iter().any(|w| sound::is_word(w, word)));
        let took_back =
            |v: &&&Version| v.sound.iter().any(|w| sound::is_word(w, word) && sound::parse_back(w).is_some());
        let spent = |at: Option<&String>| {
            let at = at.and_then(|t| part(t, &self.sections).ok());
            self.uses(from, word, at).iter().rev().take_while(took_back).count() >= 2
        };
        let left = |v: &&Version| -> Option<Vec<String>> {
            if v.at.is_empty() {
                return (!spent(None)).then(Vec::new);
            }
            let at: Vec<String> = v.at.iter().filter(|t| !spent(Some(t))).cloned().collect();
            (!at.is_empty()).then_some(at)
        };
        used.iter().find_map(left).unwrap_or_else(|| used.first().map_or(vec![], |v| v.at.clone()))
    }
    /// The parts a change is for.
    fn places(&self, a: &ChangeArgs, from: &str) -> Result<Vec<String>> {
        let backs: Vec<_> = (a.sound.iter())
            .filter_map(|w| Some((w, self.last_used(from, sound::parse_back(w)?.ok()?.0))))
            .collect();
        let Some((text, at)) = backs.iter().find(|b| !b.1.is_empty()).filter(|_| a.at.is_empty()) else {
            return Ok(a.at.clone());
        };
        if a.set.is_empty() && backs.len() == a.sound.len() && backs.iter().all(|b| b.1 == *at) {
            return Ok(at.clone());
        }
        let why = format!(
            "{text} is for part {}, where that word was last used, and the rest of this change is for the whole song",
            at.join(", ")
        );
        Err(Error::invalid("different_parts", why)
            .hint(format!("Make a version with only --sound {text} first, then one with the rest.")))
    }
    /// The newest version, what it came from, the one they chose, even if they've gone on since, and
    /// others they haven't settled yet or made from the same place, up to four. In the order they were made, like
    /// the numbers on the page.
    fn to_compare(&self) -> Vec<String> {
        let Some(new) = self.versions.last() else { return vec![] };
        let sibling = self.versions.iter().rev().nth(1).filter(|v| v.from == new.from);
        let chosen = self.picked.as_ref().map(|p| &p.version);
        let open = self.undecided().into_iter().rev();
        let first = [Some(&new.name), chosen, Some(&new.from), sibling.map(|s| &s.name)];
        let mut shown: Vec<&str> = Vec::new();
        for name in first.into_iter().flatten().map(String::as_str).chain(open) {
            if shown.len() < ON_THE_PAGE && !shown.contains(&name) && name != "original" {
                shown.push(name);
            }
        }
        let on = |v: &&Version| shown.contains(&v.name.as_str());
        self.versions.iter().filter(on).map(|v| v.name.clone()).collect()
    }
}

fn open_source(dir: &Path, song: &Song, b: &dyn Backend) -> Result<Mix> {
    open_mix(b, &find_source(dir, song)?.into())
}

/// A file they gave, where it was at the start. If it moved along with the song, it's next to
/// the song folder. Without the same file, gives the one that has changed, if there is one.
fn find_input(dir: &Path, input: &Input) -> Result<std::result::Result<PathBuf, Option<PathBuf>>> {
    let near = [home(dir), dir.to_path_buf()];
    let near = near.iter().filter_map(|d| Some(d.join(input.path.file_name()?)));
    let mut changed = None;
    for path in [input.path.clone()].into_iter().chain(near).filter(|p| p.is_file()) {
        if file_sha256(&path)? == input.sha256 {
            return Ok(Ok(path));
        }
        changed.get_or_insert(path);
    }
    Ok(Err(changed))
}

/// The folder a song folder is in.
fn home(dir: &Path) -> PathBuf {
    let full = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    full.parent().unwrap_or(&full).to_path_buf()
}

fn find_source(dir: &Path, song: &Song) -> Result<PathBuf> {
    let put = format!("Put the one from the start in {}", home(dir).display());
    find_input(dir, &song.source)?.map_err(|changed| match changed {
        Some(path) => Error::invalid(
            "original_changed",
            format!("{} has changed since this song was started", path.display()),
        )
        .hint(format!(
            "{put} to carry on. For a new export of the same song, use: lastfader start {} --out {} --like {}",
            quoted(&path),
            quoted(&dir.with_file_name(format!("{}-2", title_of(dir)))),
            quoted(dir)
        )),
        None => Error::invalid(
            "original_missing",
            format!("the original mix is not at {}", song.source.path.display()),
        )
        .hint(match &song.source.made_from {
            Some(file) => format!(
                "It was made from {file}. Bring it back from a backup, or start a new song with that file."
            ),
            None => format!("{put} to carry on."),
        }),
    })
}

/// Sound words without their step counts, for the musician.
fn plain(words: &[String]) -> String {
    words.iter().map(|w| w.split('=').next().unwrap_or(w)).collect::<Vec<_>>().join(", ")
}

/// A path the way it goes in a command.
fn quoted(path: &Path) -> String {
    let path = path.display().to_string();
    if path.contains(' ') {
        format!("\"{path}\"")
    } else {
        path
    }
}

fn title_of(path: &Path) -> String {
    path.file_stem().map_or("song".into(), |s| s.to_string_lossy().into_owned())
}

fn given_title(title: &Option<String>) -> Option<String> {
    title.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(String::from)
}

fn reductions(r: &Rendered) -> (Option<Vec<f32>>, Option<Vec<f32>>) {
    (r.limiter_trace.clone(), r.trace.as_ref().map(|t| t.windows()))
}

pub fn start(a: &StartArgs) -> Result<Outcome> {
    a.sound.iter().try_for_each(|w| sound::parse(w).map(drop))?;
    let b = backend()?;
    let old = a.like.as_deref().map(|dir| Old::open(dir, a, &*b)).transpose()?;
    let before = old.as_ref().map(|o| &o.song);
    let places = match before {
        Some(s) if a.destinations.is_empty() => &s.destinations,
        _ => &a.destinations,
    };
    let mut dests = places.iter().map(|d| destination::find(d)).collect::<Result<Vec<_>>>()?;
    if dests.is_empty() {
        dests.push(destination::find("streaming")?);
    }
    let style = a.style.as_deref().or(before.and_then(|s| s.style.as_deref()));
    let style = style.map(styles::find).transpose()?;
    let st = Staging::new(&a.out)?;
    let given = Given::open(&a.input, st.keep("mix"), Work::Start)?;
    let (native, format) = given.read()?;
    let faults = given.faults(&native, &format);
    let mut mix = open_mix(&*b, &given)?;
    let untouched = old.as_ref().filter(|o| o.repairs()).map(|_| mix.audio.clone());
    let like = old.as_ref().map(|o| o.fit(&*b, &mut mix, a)).transpose()?;
    let reference = match &a.reference {
        Some(p) => Some(
            describe(
                &prepare(&*b, &Given::open(p, None, Work::Look)?.read()?.0)?,
                &[],
                &Reductions::default(),
            )?
            .overall,
        ),
        None => before.and_then(|s| s.reference.clone()),
    };
    let profile = Profile::new(untouched.as_ref().unwrap_or(&mix.audio));
    let sections = like.as_ref().and_then(|l| l.sections.clone()).unwrap_or_else(|| profile.sections());
    let original = profile.describe(&sections, &Reductions::default())?;
    let mut relation = None;
    let theirs =
        a.my_master.as_ref().map(|p| Given::open(p, st.keep("my-master"), Work::Look)).transpose()?;
    let (my_master, my_master_heard) = match &theirs {
        Some(m) => {
            let (heard, r) = open_master(&*b, m, &mix.audio, &sections)?;
            relation = Some(r);
            (Some(Input::new(m)?), Some(heard))
        }
        None => (None, None),
    };
    let same_song = like.as_ref().is_some_and(|l| l.same_song);
    let mut song = Song {
        schema_version: lastfader::SCHEMA_VERSION,
        title: given_title(&a.title)
            .or(before.filter(|_| same_song).map(|s| s.title.clone()))
            .unwrap_or_else(|| title_of(&a.input)),
        source: Input::new(&given)?,
        starting_point: a.starting_point.or(before.map(|s| s.starting_point)).unwrap_or(StartingPoint::Mix),
        destinations: dests.iter().map(|d| d.key.to_string()).collect(),
        my_master,
        my_master_heard,
        my_master_relation: relation,
        reference,
        style: style.as_ref().map(|s| s.name.clone()),
        passage: match like.as_ref().and_then(|l| l.passage) {
            Some(same) => same,
            None => default_passage(&mix.audio, &sections, &original)?,
        },
        whole_page: false,
        faults: faults.clone(),
        sections,
        versions: vec![],
        finished: vec![],
        picked: None,
        like: like.as_ref().map(|l| l.from.clone()),
        read: None,
    };
    let mut warnings = source_warnings(&mix.audio, &format, mix.source.measured.integrated_lufs);
    if let Some((p, r)) = theirs.as_ref().zip(song.my_master_relation.as_ref()) {
        warnings.extend(master_notes(p, r)?);
    }
    let (m, usual) = (&mix.source.measured, style.unwrap_or_else(Style::any));
    let point = starting_point_in(&usual, &mix.audio, m.integrated_lufs, m.true_peak_dbtp);
    // They've been asked about the old file already. It only matters again if this one is denser.
    let asked = same_song && like.as_ref().is_some_and(|l| l.room_db > -2.0);
    if let Some(advice) = point.advice.as_ref().filter(|_| !asked) {
        warnings.push(format!(
            "{} {advice}",
            point.evidence.iter().rfind(|e| e.contains("denser")).map_or("", |e| e)
        ));
    }
    // What they say counts for more than the signs in the file. A mix that was exported too loud
    // has the same signs as a master.
    let unsure = a.starting_point.is_none() && !asked && point.already_mastered != "no";
    if unsure && point.already_mastered == "likely" {
        let clipped = faults.iter().any(|f| f.fault.as_deref() == Some("clipping"));
        warnings.push(format!(
            "This file looks mastered already. Ask if this is the sound they want. If so, start again with --starting-point mastered.{}",
            if clipped { " It's also clipped, so it may be a mix that was exported too loud. If so, ask for a new export with the peaks under 0, or start again with --starting-point mix." } else { "" }
        ));
    }
    let (recipe, keep_level) = match &like {
        Some(l) => l.recipe_for(&song, &dests[0]),
        None => (from_original(&a.sound, &Curve::read(&mix.audio), &dests[0], &song)?, false),
    };
    if !song.hands_off() && !want_weight(&a.sound) && song.like.as_ref().is_none_or(|l| !l.lined_up) {
        let cut_already = recipe.eq.enabled && recipe.eq.low_cut_hz > 0.0;
        if let Some(hz) = deep::cut_for(&mix.audio)?.filter(|_| !cut_already) {
            // It can be rumble or the lowest note of the song, and the file doesn't say which.
            warnings.push(format!(
                "There's more deep bass, under {:.0} Hz, than on any of 65 finished songs. It's left as it is, because it can be a bass note they want or rumble they can't hear. Most speakers can't play it, and it takes level from everything else. Ask about it. To take it down, use change with --set eq.enabled=true --set eq.low_cut_hz={hz:.0}.",
                deep::DEEP_HZ
            ));
        }
    }
    let (said, meant) = old.as_ref().map_or((&a.said, &a.meant), |o| o.words(a));
    let say = Say { from: "original", said, meant, sound: &a.sound, set: &[], at: &[], keep_level };
    let mut made = make_version(&*b, st.path(), &mut song, &mix, &original, recipe, say)?;
    warnings.extend(like.iter().flat_map(|l| l.notes.iter().cloned()));
    warnings.extend(bass_note(&a.sound, &mix.audio, &made.recipe.eq, None));
    warnings.extend(cancels(&a.sound, &Eq::default(), &made.recipe.eq));
    let earlier: Vec<Recipe> = old.iter().map(|o| o.recipe.clone()).collect();
    let was = like.as_ref().and_then(|l| l.was.as_ref());
    let mut body = report(&song, &made, was, &earlier, &original, warnings);
    if let (Some(o), Some(l)) = (&old, &like) {
        // Only now, because it isn't this version that used those words.
        (made.version.sound, made.version.set) = o.asked_for(&made.recipe);
        song.versions = vec![made.version.clone()];
        body["version"] = json!(made.version);
        body["like"] = json!({"song": o.dir, "version": l.from.version, "text": l.text()});
    }
    let louder = made.loudness.zip(original.overall.loudness_lufs).map(|(now, mix)| now - mix);
    body["louder_than_mix_db"] = json!(louder.map(|db| (db * 10.0).round() / 10.0));
    body["faults"] = json!(faults.iter().filter(|f| !repaired(&made.recipe, f)).collect::<Vec<_>>());
    body["converted"] = json!(given.converted);
    write_page(st.path(), &song, &*b, None, song.passage)?;
    save(st.path(), &mut song)?;
    let dir = st.finish()?;
    Ok(done(&dir, body, &made))
}

fn find_note(mix: &Audio, eq: &Eq, within: Option<(f64, f64)>) -> Result<Note> {
    loud_note(mix, within).map(|n| n.0).ok_or_else(|| {
        let ask = if within.is_none() {
            "Ask when it booms, and use evener-bass with --at for that moment. If it's all of the bass, use leaner."
        } else {
            "Try a longer stretch around that moment. If it's all of the bass, use leaner."
        };
        let hint = under_the_notes(mix, eq).map_or(ask.to_string(), |u| format!("{ask} {u}"));
        Error::invalid("no_loud_note", "no bass note stands out enough from the others, so none was turned down")
            .hint(hint)
    })
}

fn an(name: &str) -> &'static str {
    if name.starts_with(['A', 'E', 'F']) {
        "an"
    } else {
        "a"
    }
}

/// Speaks up when there's a lot under the lowest note that `evener-bass` looks at.
fn under_the_notes(mix: &Audio, eq: &Eq) -> Option<String> {
    let hz = note::under(mix)?;
    let name = note::name(hz);
    // Words with a number, such as warmer=0.5, use this filter too.
    let (there, gain) = (eq.bell_hz, eq.bell_gain_db);
    let how = if gain == 0.0 {
        format!("If so, use --set eq.enabled=true --set eq.bell_hz={hz:.0} --set eq.bell_q=6 --set eq.bell_gain_db=-3. After that, use sound words without a number, because one with a number would change that filter.")
    } else if (there / hz).log2().abs() < 0.1 {
        format!("eq.bell_gain_db already moves it by {gain:+.1} dB, so change that number to go further.")
    } else {
        format!("The one filter for that is in use, {gain:+.1} dB at {there:.0} Hz, so setting it would undo that. leaner turns down all of the low end and doesn't touch that filter. To turn down only that note, it's better done on the bass track.")
    };
    Some(format!(
        "There's also a lot at around {hz:.0} Hz, about {} {name}. evener-bass doesn't look under 48 Hz, because a low note and a kick drum look alike there. Ask if it's the lowest bass note that booms. {how}",
        an(name)
    ))
}

/// Says which bass note `evener-bass` turned down, so they can say if that's the one.
fn bass_note(words: &[String], mix: &Audio, eq: &Eq, within: Option<(f64, f64)>) -> Option<String> {
    words.iter().find(|w| sound::is_word(w, EVENER_BASS) && sound::parse_back(w).is_none())?;
    let note = match find_note(mix, eq, within) {
        Ok(note) => note,
        Err(e) => {
            return Some(format!("evener-bass did nothing: {}. {}", e.message, e.hint.unwrap_or_default()))
        }
    };
    let gain = note_gain(eq, &note)?;
    let (name, over) = (note.name(), note.over_db);
    let under = under_the_notes(mix, eq).map_or(String::new(), |u| format!(" {u}"));
    let unsure = if over < 5.0 { " That isn't much, so it may not be the one they mean." } else { "" };
    Some(format!(
        "The bass note that stands out most is around {:.0} Hz, about {} {name}, and it's loudest at {}. It gets {over:.0} dB louder than the others, and it's now {:.1} dB lower.{unsure} Ask if that's the note. If it isn't, ask when it booms, go back a version and use evener-bass with --at for that moment.{under}",
        note.hz,
        an(name),
        clock(note.at_seconds),
        -gain
    ))
}

/// Whether they asked for more low end. Then a lot of deep bass isn't worth a note.
fn want_weight(words: &[String]) -> bool {
    words.iter().any(|w| sound::parse(w).is_ok_and(|(w, _)| ["heavier", "fuller"].contains(&w)))
}

/// A recipe that starts from the untouched mix: the sound words, then what the destination needs.
fn from_original(words: &[String], tone: &Curve, dest: &Destination, song: &Song) -> Result<Recipe> {
    let mut recipe = Recipe::from_toml("schema_version = 1\n[saturation]\n")?;
    recipe.name = "v1".into();
    for text in words {
        let (w, steps) = sound::parse(text)?;
        sound::ask_with(&mut recipe, text, words, tone, None).or_else(|e| match e.code {
            // Nothing to ease or raise before a version exists; the target is set next.
            "no_loudness_target" => {
                recipe.delivery.loudness_offset_lu += if w == "louder" { steps } else { -steps };
                Ok(())
            }
            "effect_is_off" if w == "open" => {
                recipe.delivery.loudness_offset_lu -= steps;
                Ok(())
            }
            _ => Err(e),
        })?;
    }
    let adapt = recipe.adapt.take();
    let mut recipe = dest.apply(&recipe, song.hands_off(), usual_loudness(song), WORK_RATE);
    if recipe.delivery.loudness_offset_lu != 0.0 && !recipe.limiter.enabled {
        let why = if song.hands_off() { "a finished master" } else { "a vinyl master" };
        return Err(Error::invalid(
            "level_stays",
            format!("{why} keeps its own level, so louder, quieter and open do nothing here"),
        ));
    }
    recipe.adapt = adapt;
    recipe.delivery.format = lastfader::Format::Pcm24;
    Ok(recipe)
}

/// Opens the musician's own master and lines its length up with the mix.
fn open_master(
    b: &dyn Backend,
    given: &Given,
    mix: &Audio,
    sections: &[Section],
) -> Result<(Description, Relation)> {
    let audio = prepare(b, &given.read()?.0)?;
    let relation = relate(mix, &audio);
    let audio = audio.starting_at(relation.starts_later_seconds);
    let (short, long) = if audio.frames() < mix.frames() { (&audio, mix) } else { (mix, &audio) };
    let extra = long.slice(short.frames(), long.frames());
    // A longer fade or silence at the end is normal. Extra music means it's a different edit.
    let rms = (extra.samples().iter().map(|s| (*s as f64).powi(2)).sum::<f64>()
        / extra.samples().len().max(1) as f64)
        .sqrt();
    if extra.seconds() > 1.0 && rms > 0.003 {
        return Err(Error::invalid(
            "different_length",
            format!("the master is {:.0} s and the mix is {:.0} s", audio.seconds(), mix.seconds()),
        )
        .hint("Use a master of the same mix. For a different song, use --reference."));
    }
    let heard = describe(&audio.with_frames(mix.frames()), sections, &Reductions::default())?;
    Ok((heard, relation))
}

/// Starts shortly before the loudest section, so the change into it can be heard.
fn default_passage(mix: &Audio, sections: &[Section], d: &Description) -> Result<(f64, f64)> {
    let len = 40f64.min(mix.seconds());
    if sections.len() < 2 {
        let (start, _) = loudest_passage(mix, len)?;
        return Ok((start as f64 / mix.rate() as f64, len));
    }
    let loud = |r: &Reading| r.loudness_lufs.unwrap_or(f64::NEG_INFINITY);
    let i = (0..sections.len())
        .max_by(|x, y| loud(&d.sections[*x]).total_cmp(&loud(&d.sections[*y])).then(y.cmp(x)))
        .unwrap_or(0);
    Ok(((sections[i].start_seconds - 12.0).clamp(0.0, mix.seconds() - len), len))
}

struct Say<'a> {
    from: &'a str,
    said: &'a Option<String>,
    meant: &'a Option<String>,
    sound: &'a [String],
    set: &'a [String],
    at: &'a [String],
    /// Goes as hard into the limiter as the recipe says, instead of finding the level again.
    keep_level: bool,
}

struct Made {
    version: Version,
    recipe: Recipe,
    heard: Description,
    loudness: Option<f64>,
    level_note: Option<String>,
    limiter: Value,
    peak: Option<f64>,
    warnings: Vec<String>,
}

fn make_version(
    b: &dyn Backend,
    dir: &Path,
    song: &mut Song,
    mix: &Mix,
    original: &Description,
    mut recipe: Recipe,
    say: Say,
) -> Result<Made> {
    let name = song.next_version(dir);
    recipe.name = name.clone();
    let (recipe, adapted) = resolve(b, &mix.audio, &recipe)?;
    let (recipe, stopped) = if say.keep_level { (recipe, None) } else { fit_level(b, &mix.audio, &recipe)? };
    let st = Staging::new(&dir.join(&name))?;
    let job = Job { recipe, adapted, parent: Some(say.from.to_string()) };
    let (c, out) = save_take(b, &st, mix, 1, &job)?;
    let (limiter, compressor) = reductions(&out);
    let work = Reductions { limiter: limiter.as_deref(), compressor: compressor.as_deref() };
    let heard = describe(&out.audio, &song.sections, &work)?;
    session::write(
        &st.path().join("heard.json"),
        session::pretty(&json!({"original": original, "this": heard})),
    )?;
    let attempts = [json!({"id": c.id, "status": "ok", "audio": c.audio, "pcm_sha256": c.pcm_sha256})];
    let parent = Some(say.from.to_string());
    let made = Made {
        version: Version {
            name,
            from: say.from.into(),
            said: say.said.clone(),
            meant: say.meant.clone(),
            sound: say.sound.to_vec(),
            set: Some(say.set.to_vec()),
            at: say.at.to_vec(),
            created_unix: session::now(),
        },
        recipe: out.recipe.clone(),
        heard,
        loudness: c.report.output.integrated_lufs,
        level_note: stopped.map(|t| short_of(t, out.report.output.integrated_lufs, &out.recipe)),
        limiter: limiter_heard(&out),
        peak: c.report.output.true_peak_dbtp,
        warnings: c.report.warnings.clone(),
    };
    // Another command may have made a version with this name.
    still_the_same(dir, song)?;
    save_run(b, st, mix, vec![c], &attempts, parent, "version", json!({"warnings": made.warnings}))?;
    song.versions.push(made.version.clone());
    Ok(made)
}

/// How much of the limiter's work can be heard, by our own estimate.
fn limiter_heard(out: &Rendered) -> Value {
    let Some((l, h)) = out.report.limiter.as_ref().and_then(|l| Some((l, l.harm.as_ref()?))) else {
        return json!({"working": false, "text": "The limiter isn't doing anything."});
    };
    let place = clock(h.worst_at_seconds);
    let text = match h.verdict() {
        "hidden" => "The limiter is working, but the music should hide it.".to_string(),
        "slight" => format!("A careful listener might notice the limiter, most likely around {place}."),
        "noticeable" => {
            format!("You can probably hear the limiter, most around {place}. Try open or quieter.")
        }
        _ => format!("The limiter is working hard enough to hurt, most around {place}. Try open or quieter."),
    };
    json!({"working": true, "most_db": l.peak_db, "estimate": h, "verdict": h.verdict(), "text": text})
}

/// Explains a master that stopped before its loudness target.
fn short_of(target: f64, level: Option<f64>, r: &Recipe) -> String {
    let why = if r.limiter.drive_db >= MOST_DRIVE {
        format!("the mix is so quiet that it was turned up by {MOST_DRIVE:.0} dB, which is the most there is. Check that it's the right file, or export it louder")
    } else {
        "the limiter would start to be heard".into()
    };
    format!("Stopped at {} instead of {target:.1}, because {why}.", unit(level, "LUFS"))
}

/// The previous version's recipe and readings, for saying what changed.
struct Before {
    name: String,
    recipe: Recipe,
    heard: Description,
}

fn report(
    song: &Song,
    made: &Made,
    before: Option<&Before>,
    earlier: &[Recipe],
    original: &Description,
    mut warnings: Vec<String>,
) -> Value {
    warnings.extend(made.warnings.iter().cloned());
    if let Some(w) = before.map(|b| &b.recipe.width) {
        // They've heard these already.
        let hardly = w.enabled && w.side_gain_db > 0.0;
        warnings.retain(|t| {
            (t != AS_WIDE_AS_IT_GOES || *w != made.recipe.width) && (t != HARDLY_ANY_WIDTH || !hardly)
        });
    }
    warnings.extend(before.and_then(|b| rest_moved(&b.recipe, made)));
    warnings.extend(big_move(earlier, &made.recipe));
    let body_only = |r: &Recipe| {
        lifts_body(&r.eq)
            || r.rides.iter().any(|p| lifts_body(&r.eq_at((p.start_seconds + p.end_seconds) / 2.0)))
    };
    // A first version only has earlier ones when it's like another song.
    let knew = before.is_some_and(|b| body_only(&b.recipe))
        || song.versions.len() == 1 && earlier.iter().any(body_only);
    if body_only(&made.recipe) && !knew {
        // Once they've used it, they know.
        let leaner = made.version.sound.iter().any(|w| sound::is_word(w, "leaner"))
            || song.newest_use(&made.version.from, "leaner").is_some();
        let ask = if leaner {
            ""
        } else {
            " Ask if there's too much bass. If so, `leaner` brings the body out more."
        };
        warnings.push(format!("The bass takes up so much of the level here that lifting it would leave less body, so `fuller` only lifts the body.{ask} If they want more bass as well, use `heavier`."));
    }
    warnings.extend(side_effect(&song.sections, original, before, made));
    let name = &made.version.name;
    let rows: Vec<Value> = song
        .sections
        .iter()
        .enumerate()
        .map(|(i, s)| {
            json!({
                "section": s,
                "original": brief(&original.sections[i], &original.overall),
                "my_master": song.my_master_heard.as_ref().map(|m| brief(&m.sections[i], &m.overall)),
                "previous": before.map(|b| brief(&b.heard.sections[i], &b.heard.overall)),
                "this": brief(&made.heard.sections[i], &made.heard.overall),
            })
        })
        .collect();
    let mut beside = vec![("original", original)];
    beside.extend(song.my_master_heard.as_ref().map(|m| ("my_master", m)));
    let reference =
        song.reference.clone().map(|overall| Description { overall, typical: None, sections: vec![] });
    beside.extend(reference.as_ref().map(|r| ("reference", r)));
    let changes: Vec<Value> = before.map_or(vec![], |b| {
        let (old, new) = (&b.recipe.tame.ranges, &made.recipe.tame.ranges);
        // Once `smoother` is fitted to the song, this is all that moves when it's asked for again or taken back.
        let smoother = (old != new).then(|| ("tame.ranges".to_string(), json!(old), json!(new)));
        differences(&b.recipe, &made.recipe)
            .into_iter()
            .chain(smoother)
            .map(|(k, f, t)| json!({"setting": k, "from": f, "to": t}))
            .collect()
    });
    let since = |(was_name, was): (&str, &Description), flipped: bool| {
        let mut found = findings(&song.sections, (was_name, was), (name, &made.heard));
        // Turning one side over reads as a huge change in width. What it changes is how much cancels.
        for f in found.iter_mut().filter(|f| flipped && f.kind == "width") {
            let [was, now] = [was, &made.heard].map(|d| (lost_in_mono_db(&d.overall) * 10.0).round() / 10.0);
            let fuller = "The music that canceled is back in the middle, so it's fuller and not as wide.";
            let moved = if now < was { format!(" {fuller}") } else { String::new() };
            let text = format!(
                "Flipping one side changed what it loses in mono, from {was:.1} to {now:.1} dB.{moved}"
            );
            (f.kind, f.change_db, f.text) = ("mono".into(), was - now, text);
        }
        found
    };
    json!({
        "source_sha256": song.source.sha256,
        "title": song.title,
        "version": made.version,
        "destinations": song.destinations,
        "starting_point": song.starting_point,
        "changes": changes,
        "effects": made.recipe.active_effects(),
        "tone_moves": made.recipe.eq.bands,
        "part_moves": made.recipe.rides,
        "loudness_lufs": made.loudness,
        "level_note": made.level_note,
        "limiter": made.limiter,
        "streaming_playback": on_streaming(song, made.loudness, made.peak),
        "findings": {
            "since_previous": before.map(|b| since((&b.name, &b.heard), b.recipe.flip != made.recipe.flip)),
            "against_original": since(("the original", original), made.recipe.flip.enabled),
            "against_my_master": song.my_master_heard.as_ref().map(|m| {
                findings(&song.sections, ("your master", m), (name, &made.heard))
            }),
        },
        "against_style": in_style(song).map(|s| against_style(&s, &made.heard.overall)),
        "against_finished": finished_table(&made.heard, &beside),
        "readings": rows,
        "tone_order": RANGES.map(|r| r.0),
        "reference": song.reference.as_ref().map(|r| {
            json!({"loudness_lufs": r.loudness_lufs, "peaks_over_loudness_db": r.peaks_over_loudness_db})
        }),
        "my_master_relation": song.my_master_relation,
        "page": "listen.html",
        "passage": plays(song, song.passage),
        "artifacts": {
            "page": "listen.html",
            "audio": format!("{name}/audio/0001.wav"),
            "recipe": format!("{name}/recipes/0001.toml"),
        },
        "warnings": warnings,
    })
}

/// The middle of released records in the song's style, or of all of them.
fn usual_loudness(song: &Song) -> Option<f64> {
    in_style(song).and_then(|s| s.loudness).or_else(|| Style::any().loudness).map(|l| l.p50)
}

/// The song's style, unless it started without one.
fn in_style(song: &Song) -> Option<Style> {
    song.style.as_deref().and_then(|s| styles::find(s).ok())
}

/// One filter that's doing something, by its sound word or its name in `--set`.
struct Filter {
    name: String,
    gain_db: f64,
    hz: f64,
}

/// Every filter that's doing something. Words come first, then what was set by hand.
fn filters(eq: &Eq) -> Vec<Filter> {
    let words = eq.bands.iter().map(|b| (b.word.as_deref().unwrap_or("filter"), b.gain_db, b.hz));
    let by_hand = [
        ("low_shelf", eq.low_shelf_gain_db, eq.low_shelf_hz),
        ("low_mid", eq.low_mid_gain_db, eq.low_mid_hz),
        ("bell", eq.bell_gain_db, eq.bell_hz),
        ("high_shelf", eq.high_shelf_gain_db, eq.high_shelf_hz),
    ];
    words
        .chain(by_hand)
        .filter(|f| eq.enabled && f.1.abs() >= 0.05)
        .map(|(name, gain_db, hz)| Filter { name: name.into(), gain_db, hz })
        .collect()
}

/// The filters in one line, such as "darker -2.2 dB at 6028 Hz, high_shelf -2.0 dB at 2500 Hz".
fn filters_now(eq: &Eq) -> String {
    let mut all: Vec<String> =
        filters(eq).iter().map(|f| format!("{} {:+.1} dB at {:.0} Hz", f.name, f.gain_db, f.hz)).collect();
    if eq.enabled && eq.low_cut_hz > 0.0 {
        all.push(format!("low_cut at {:.0} Hz", eq.low_cut_hz));
    }
    all.join(", ")
}

/// The biggest tone move we've found on a published master: Stuart Hawkes put 3 dB and 1 dB near
/// 10 kHz on a dull mix. Bob Ludwig already calls 3 dB a lot.
const BIGGEST_MOVE_DB: f64 = 4.0;
/// Once they know that, it has to go this much further to be worth another line.
const MOVE_GREW_DB: f64 = 2.0;

/// Where an EQ goes furthest from the mix, and how far.
fn furthest(eq: &Eq) -> (&'static str, f64) {
    // A low cut always goes far, and it has its own note.
    let eq = &Eq { low_cut_hz: 0.0, ..eq.clone() };
    let at = |i: i32| 30.0 * 2f64.powf(i as f64 / 8.0);
    let curve: Vec<(f64, f64)> = (0..=72).map(|i| (at(i), sound::eq_gain_db(eq, at(i)))).collect();
    // A lift everywhere is only level, so measure from the middle of the curve.
    let middle = percentile(&curve.iter().map(|c| c.1).collect::<Vec<_>>(), 0.5);
    let from_middle = curve.into_iter().map(|(hz, db)| (hz, db - middle));
    let (hz, most) = from_middle.max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap_or_default();
    (RANGES.iter().find(|r| hz < r.2).map_or("air", |r| r.0), most)
}

/// After a change to one part: how far everything else moved, because the song's loudness is set as a whole.
fn rest_moved(before: &Recipe, made: &Made) -> Option<String> {
    let level = |r: &Recipe| if r.limiter.enabled { r.limiter.drive_db } else { r.output.gain_db };
    let moved = level(&made.recipe) - level(before);
    // With a filter on the whole song, the drive only makes up for what that took away.
    if made.version.at.is_empty() || before.eq != made.recipe.eq || moved.abs() < 0.5 {
        return None;
    }
    let way = if moved > 0.0 { "up" } else { "down" };
    Some(format!(
        "The rest of the song went {way} by {:.1} dB, because the song as a whole stays about as loud as it was.",
        moved.abs()
    ))
}

/// Every filter, on the whole song or on a part, as one EQ.
fn all_filters(r: &Recipe) -> Eq {
    let parts = r.rides.iter().flat_map(|r| r.bands.clone());
    Eq { bands: r.eq.bands.iter().cloned().chain(parts).collect(), ..r.eq.clone() }
}

/// A place where the EQ goes far, one part or the whole song, with the range and how far.
type Move = (Option<(f64, f64)>, &'static str, f64);

/// Speaks up when the EQ goes past what's been done on finished masters, about the place where it goes
/// furthest. Every version starts from the original mix, so the recipe's EQ is the whole change, and on
/// a part the filters of the whole song count too. `earlier` is every version so far: the whole note
/// comes once for a song, and after that a short one when a move has clearly grown.
fn big_move(earlier: &[Recipe], now: &Recipe) -> Option<String> {
    let mut told: Vec<Move> = Vec::new();
    let mut news = |r: &Recipe| -> Option<Move> {
        let parts = r.rides.iter().filter(|p| !p.bands.is_empty()).map(|p| (p.start_seconds, p.end_seconds));
        let mut moves: Vec<Move> = (parts.map(Some).chain([None]))
            .map(|at| {
                let (range, most) = furthest(&at.map_or(r.eq.clone(), |(a, b)| r.eq_at((a + b) / 2.0)));
                (at, range, most)
            })
            .collect();
        moves.retain(|(at, range, most)| {
            // What they know about the whole song goes for every part.
            let here = |t: &&Move| t.0.is_none_or(|t| at.is_some_and(|at| sound::same_part(t, at)));
            let known = told.iter().filter(here).filter(|t| t.1 == *range && t.2 * most > 0.0);
            let known = known.map(|t| t.2.abs() + MOVE_GREW_DB).reduce(f64::max);
            most.abs() > known.unwrap_or(BIGGEST_MOVE_DB + 0.05)
        });
        told.extend(&moves);
        moves.into_iter().max_by(|a, b| a.2.abs().total_cmp(&b.2.abs()))
    };
    let before = earlier.iter().filter(|r| news(r).is_some()).count();
    let (at, range, most) = news(now)?;
    let place = at.map_or("The EQ".into(), |(a, b)| format!("From {} to {}, the EQ", clock(a), clock(b)));
    let way = if most > 0.0 { "lifts" } else { "cuts" };
    let more = if before == 0 {
        "The biggest move we've found on a published master is about 4. If they like it, keep it, and if they still want more, keep going. If they can still open the mix, look for one instrument that needs it instead."
    } else {
        "Their ears still decide."
    };
    Some(format!("{place} now {way} the {range} by up to {:.1} dB from the original mix. {more}", most.abs()))
}

/// A range that comes out this much louder or quieter, with the whole song at the same volume, is easy
/// to hear.
const DRIFT_DB: f64 = 1.0;
/// A filter that moves a range this much was meant for it.
const MEANT_DB: f64 = 0.5;
/// Below this against the whole song, nobody hears a range. On real mixes, even the air is rarely lower.
const TOO_SOFT_DB: f64 = -50.0;
/// When changes add up, the last one has to move the range this much to be worth naming.
const LAST_DB: f64 = 0.5;
/// Easing a word has to bring the range back by this much, and by a third of what the change did.
const BACK_DB: f64 = 0.3;
/// About how much each of `RANGES` counts toward loudness.
const COUNTS: [f64; 7] = [0.6, 1.0, 1.0, 1.1, 2.0, 2.5, 2.5];

/// How much an EQ lifts each range, on average.
fn lifts(eq: &Eq) -> [f64; 7] {
    RANGES.map(|(_, from, to)| {
        let at = |i: i32| from * (to / from).powf((i as f64 + 0.5) / 5.0);
        (0..5).map(|i| sound::eq_gain_db(eq, at(i))).sum::<f64>() / 5.0
    })
}

/// How far each range would move if they took a word of this change back, at the same volume. A cut
/// anywhere brings up everything else, so this counts what it does to the whole song too. A word can
/// also work by easing an earlier one's filter, so this takes it back the way `=back` does.
fn if_eased(word: &str, old: &Eq, made: &Made) -> Option<[f64; 7]> {
    let tone = made.heard.overall.ranges_db?;
    let before = Recipe { eq: old.clone(), ..made.recipe.clone() };
    let this = sound::Use { before, after: made.recipe.clone(), sound: made.version.sound.clone() };
    let mut eased = made.recipe.clone();
    let (_, share) = sound::parse_back(&format!("{word}=back"))?.ok()?;
    sound::take_back(&mut eased, word, share, &[this]).ok()?;
    let (now, then) = (lifts(&made.recipe.eq), lifts(&eased.eq));
    let moved: [f64; 7] = std::array::from_fn(|i| then[i] - now[i]);
    let loud = |moved: &[f64; 7]| -> f64 {
        (0..7).map(|i| COUNTS[i] * 10f64.powf((tone[i] + moved[i]) / 10.0)).sum::<f64>().log10() * 10.0
    };
    let whole = loud(&moved) - loud(&[0.0; 7]);
    Some(moved.map(|db| db - whole))
}

/// The ranges that came out clearly louder or quieter from one version to another, with the whole song
/// at the same volume, though no filter was meant for them.
fn unmeant(
    sections: &[Section],
    (was, old): (&Description, &Eq),
    (is, new): (&Description, &Eq),
) -> Vec<(usize, f64)> {
    let (Some(a), Some(b)) = (was.overall.ranges_db, is.overall.ranges_db) else { return vec![] };
    let (from, to) = (lifts(old), lifts(new));
    let found = findings(sections, ("before", was), ("after", is));
    // How far it moved against the middle range, which is what the findings say.
    let said = |i: usize| {
        found.iter().find(|f| f.kind == "tone" && f.range == [RANGES[i].0]).map_or(0.0, |f| f.change_db)
    };
    (0..RANGES.len())
        .map(|i| (i, ((b[i] - a[i]) * 10.0).round() / 10.0))
        .filter(|(i, db)| db.abs() >= DRIFT_DB && (to[*i] - from[*i]) * db.signum() < MEANT_DB)
        .filter(|(i, _)| a[*i].max(b[*i]) >= TOO_SOFT_DB)
        // Any boost makes the rest quieter, so that only counts when the range fell behind the others too.
        .filter(|(i, db)| if *db > 0.0 { said(*i) >= 0.0 } else { said(*i) <= -DRIFT_DB })
        .collect()
}

/// Speaks up once when a range stands out clearly more though no filter was meant for it. One change can
/// do that, and so can several small ones: four cuts in the lows make a song bright, and no single step
/// looks like the reason. When boosts add up, a range can also get lost. It names a word of this change
/// that brings the range back when it's eased. If there's none, it says nothing, because then there's
/// nothing to do about it.
fn side_effect(
    sections: &[Section],
    original: &Description,
    before: Option<&Before>,
    made: &Made,
) -> Option<String> {
    // Taking a word back moves the rest too, and that's what they asked for.
    if made.version.sound.iter().any(|w| sound::parse_back(w).is_some()) {
        return None;
    }
    // A filter on one part was meant for its range too.
    let all = (before.map(|b| all_filters(&b.recipe)), all_filters(&made.recipe));
    let now = (&made.heard, &all.1);
    let none = Eq::default();
    let mix = (original, &none);
    let was = before.zip(all.0.as_ref()).map_or(mix, |(b, eq)| (&b.heard, eq));
    let old = before.map_or(&none, |b| &b.recipe.eq);
    let (a, b) = (was.0.overall.ranges_db?, now.0.overall.ranges_db?);
    let step = |i: usize| b[i] - a[i];
    let mut moved = unmeant(sections, was, now);
    moved.retain(|m| m.1 > 0.0);
    let adds_up = moved.is_empty();
    if adds_up && !filters(was.1).is_empty() {
        let told = unmeant(sections, mix, was);
        moved = unmeant(sections, mix, now);
        moved.retain(|m| !told.iter().any(|t| t.0 == m.0 && t.1 * m.1 > 0.0));
        // This change has to move it clearly, and not because it was aimed there.
        let (from, to) = (lifts(was.1), lifts(now.1));
        moved.retain(|m| step(m.0) * m.1.signum() >= LAST_DB - 0.01);
        moved.retain(|m| (to[m.0] - from[m.0]) * m.1.signum() < MEANT_DB);
    }
    let (range, most) = furthest_of(&moved)?;
    let way = most.signum();
    let words = made.version.sound.iter().filter_map(|w| Some(sound::parse(w).ok()?.0));
    let eased = words.filter_map(|w| Some((w, if_eased(w, old, made)?.map(|db| -db * way))));
    let (word, back) = eased.max_by(|a, b| a.1[range].total_cmp(&b.1[range]))?;
    moved.retain(|m| m.1 * way > 0.0 && back[m.0] >= BACK_DB.max(step(m.0).abs() / 3.0));
    let what = louder_or_quieter(&moved)?;
    let (why, than) = match before {
        _ if adds_up && way > 0.0 => (format!("The cuts add up, and {word} was the last"), "the mix"),
        _ if adds_up => (format!("The boosts add up, and {word} was the last"), "the mix"),
        Some(b) => (format!("Side effect of {word}"), b.name.as_str()),
        None => (format!("Side effect of {word}"), "the mix"),
    };
    Some(format!("{why}: at the same volume, {what} than in {than}. If that bothers them, ease {word}."))
}

/// Such as "the sizzle and air are 1.0 to 1.4 dB louder".
fn louder_or_quieter(moved: &[(usize, f64)]) -> Option<String> {
    let (_, most) = furthest_of(moved)?;
    let least = moved.iter().map(|m| m.1.abs()).fold(f64::INFINITY, f64::min);
    let much =
        if least < most.abs() { format!("{least:.1} to {:.1}", most.abs()) } else { format!("{least:.1}") };
    let names = match moved.len() {
        1 => format!("the {} is", RANGES[moved[0].0].0),
        2 | 3 => format!("the {} are", list(moved.iter().map(|m| RANGES[m.0].0.to_string()))),
        _ => "nearly everything else is".into(),
    };
    Some(format!("{names} {much} dB {}", if most > 0.0 { "louder" } else { "quieter" }))
}

fn furthest_of(moved: &[(usize, f64)]) -> Option<(usize, f64)> {
    moved.iter().copied().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
}

/// The separate ideas in a change. Each sound word is one, and so is each effect or EQ band,
/// however many of its settings moved.
fn ideas(words: &[(&'static str, f64)], set: &[String]) -> Vec<String> {
    let mut out: Vec<String> = words.iter().map(|w| w.0.to_string()).collect();
    for s in set {
        let key = s.split('=').next().unwrap_or(s).trim();
        let name = match key.split_once('.') {
            Some(("eq", "enabled")) => continue,
            Some(("eq", part)) => {
                let band = ["low_shelf", "low_mid", "bell", "high_shelf", "low_cut"]
                    .iter()
                    .find(|b| part.starts_with(**b));
                format!("eq {}", band.unwrap_or(&part)).replace('_', " ")
            }
            Some((effect, _)) => effect.into(),
            None => key.into(),
        };
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn done(dir: &Path, mut body: Value, made: &Made) -> Outcome {
    let mut text = format!("{} ({})\n", made.version.name, unit(made.loudness, "LUFS"));
    if let Some(which) = body["like"]["text"].as_str() {
        text.push_str(&format!("  {which}\n"));
    }
    text.push_str(&format!("  {}\n", made.limiter["text"].as_str().unwrap_or("")));
    if let Some(db) = body["louder_than_mix_db"].as_f64().filter(|db| *db >= 1.0) {
        text.push_str(&format!(
            "  It's {db:.1} dB louder than the mix, and louder nearly always seems better. The page plays both at the same volume.\n"
        ));
    }
    let filters = filters_now(&made.recipe.eq);
    if !filters.is_empty() {
        text.push_str(&format!("  Filters now: {filters}\n"));
    }
    for r in &made.recipe.rides {
        let here = Eq { enabled: true, bands: r.bands.clone(), ..Eq::default() };
        let mut moves = vec![filters_now(&here)];
        moves.retain(|f| !f.is_empty());
        if r.gain_db != 0.0 {
            moves.push(format!("{:+.1} dB in level", r.gain_db));
        }
        if r.level_db.abs() >= 0.05 {
            moves.push(format!("{:+.1} dB to stay as loud as it was", r.level_db));
        }
        let (from, to) = (clock(r.start_seconds), clock(r.end_seconds));
        text.push_str(&format!("  Only from {from} to {to}: {}\n", moves.join(", ")));
    }
    let key =
        if body["findings"]["since_previous"].is_array() { "since_previous" } else { "against_original" };
    for f in body["findings"][key].as_array().into_iter().flatten() {
        text.push_str(&format!("  {}\n", f["text"].as_str().unwrap_or("")));
    }
    for f in body["faults"].as_array().into_iter().flatten() {
        text.push_str(&format!("Check the file: {}\n", f["text"].as_str().unwrap_or("")));
    }
    let style = &body["against_style"];
    if let Some(name) = style["style"].as_str() {
        text.push_str(&format!("Against released records ({name}):\n"));
        for f in style["findings"].as_array().into_iter().flatten() {
            text.push_str(&format!("  {}\n", f["text"].as_str().unwrap_or("")));
        }
        text.push_str(&format!("  {ABOUT}\n"));
    }
    for n in made
        .level_note
        .iter()
        .map(String::as_str)
        .chain(body["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()))
    {
        text.push_str(&format!("Note: {n}\n"));
    }
    text.push_str(&format!("Audio: {}\n", dir.join(&made.version.name).join("audio/0001.wav").display()));
    text.push_str(&format!("Listen: {}\n", dir.join("listen.html").display()));
    text.push_str(body["passage"]["text"].as_str().unwrap_or(""));
    body["run_dir"] = json!(dir);
    Outcome { body, text, partial: false }
}

fn version_recipe(dir: &Path, name: &str) -> Result<(Run, Recipe)> {
    let (d, run, takes) = session::load(&dir.join(name))?;
    let recipe = session::load_recipe(&d, &takes[0])?;
    Ok((run, recipe))
}

pub fn change(a: &ChangeArgs) -> Result<Outcome> {
    let _held = session::my_turn(&a.song);
    let mut song = load(&a.song)?;
    let words: Vec<_> = (a.sound.iter())
        .map(|w| sound::parse_back(w).unwrap_or_else(|| sound::parse(w)))
        .collect::<Result<_>>()?;
    let b = backend()?;
    let mut mix = open_source(&a.song, &song, &*b)?;
    let afresh = a.from.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("original"));
    let from =
        if afresh { "original".into() } else { song.chosen(a.from.as_deref(), "--from")?.name.clone() };
    // This comes first, because the words read the song to see how far to go.
    let was_flipped = !afresh && version_recipe(&a.song, &from)?.1.flip.enabled;
    let asked = a.set.iter().rev().find_map(|s| s.strip_prefix("flip.enabled="));
    mix.flip(asked.map_or(was_flipped, |v| v == "true"));
    let tone = Curve::read(&mix.audio);
    // The same word again and again can ask for more than there is.
    let too_far = |e: Error| match e.code {
        "out_of_range" => {
            let why = format!("{} can't go that much further than {from}", plain(&a.sound));
            Error::invalid("too_far", why)
                .hint("Try a smaller step, such as 0.5. If it still isn't enough, change it in the mix.")
        }
        _ => e,
    };
    let places = if afresh { a.at.clone() } else { song.places(a, &from)? };
    let recipe_of = |v: &str| match v {
        "original" => from_original(&[], &tone, &destination::find(&song.destinations[0])?, &song),
        v => Ok(version_recipe(&a.song, v)?.1),
    };
    let used = |word: &str, at: Option<(f64, f64)>| {
        (song.uses(&from, word, at).into_iter())
            .map(|v| {
                let (before, after) = (recipe_of(&v.from)?, recipe_of(&v.name)?);
                Ok(sound::Use { before, after, sound: v.sound.clone() })
            })
            .collect::<Result<Vec<_>>>()
    };
    let (old, mut recipe) = if afresh {
        let dest = destination::find(&song.destinations[0])?;
        let start = |w: &[_]| from_original(w, &tone, &dest, &song);
        (start(&[])?, start(if a.at.is_empty() { &a.sound } else { &[] }).map_err(too_far)?)
    } else {
        let (run, old) = version_recipe(&a.song, &from)?;
        let mut recipe = old.clone();
        recipe.provenance = None;
        if places.is_empty() {
            for w in &a.sound {
                let Some(back) = sound::parse_back(w) else {
                    sound::ask_with(&mut recipe, w, &a.sound, &tone, Some(&run.candidates[0].report))
                        .map_err(too_far)?;
                    continue;
                };
                let (word, share) = back?;
                let uses = used(word, None)?;
                if uses.is_empty() {
                    return Err(not_used(&song, &from, word));
                }
                sound::take_back(&mut recipe, word, share, &uses)?;
            }
        }
        (old, recipe)
    };
    // The stretches that say which bass note they mean, or `None` for the whole song.
    let evener = |w: &String| sound::is_word(w, EVENER_BASS) && sound::parse_back(w).is_none();
    let mut within = if places.is_empty() && a.sound.iter().any(evener) { vec![None] } else { vec![] };
    let mut passage = song.passage;
    for place in &places {
        let (start, stop) = part(place, &song.sections)?;
        // The page has to play what changed, and a little of what comes before it.
        let end = song.sections.last().map_or(stop, |s| s.end_seconds);
        let len = 40f64.min(end);
        passage = ((start - 10.0).clamp(0.0, end - len), len);
        let at = |t: f64| (t * mix.audio.rate() as f64) as usize;
        let here = Curve::read(&mix.audio.slice(at(start), at(stop - start)));
        for (w, (_, steps)) in a.sound.iter().zip(&words) {
            if evener(w) {
                // The time says which note they mean. The filter works on the whole song.
                evener_bass(&mix.audio, &mut recipe, *steps, Some((start, stop)));
                within.push(Some((start, stop)));
                continue;
            }
            let Some(back) = sound::parse_back(w) else {
                sound::ask_at(&mut recipe, w, &a.sound, &here, (start, stop)).map_err(too_far)?;
                continue;
            };
            let (word, share) = back?;
            if word == EVENER_BASS {
                return Err(Error::invalid("whole_song_only", "evener-bass is taken back on the whole song")
                    .hint("Use evener-bass=back without --at."));
            }
            let uses = used(word, Some((start, stop)))?;
            if uses.is_empty() {
                return Err(not_used(&song, &from, word));
            }
            sound::take_back_at(&mut recipe, word, share, &uses, (start, stop))?;
        }
    }
    (song.passage, song.whole_page) = (passage, false);
    for s in &a.set {
        let (k, v) = s.split_once('=').ok_or_else(|| {
            Error::invalid("bad_setting", format!("'{s}' should look like compressor.ratio=2"))
        })?;
        if let Some(word) = k.strip_prefix("eq.") {
            lastfader::tone::place(&mut recipe.eq, word, &tone);
        }
        recipe.set(k, v)?;
    }
    // After the other words, because what it says depends on the filters they use.
    for &place in &within {
        find_note(&mix.audio, &recipe.eq, place)?;
    }
    let same = differences(&old, &recipe).is_empty() && old.tame.ranges == recipe.tame.ranges;
    if recipe.adapt.is_none() && same {
        return Err(Error::invalid("nothing_changed", "that wouldn't change anything"));
    }
    // The page needs their master too. Find out before saving anything.
    find_master(&a.song, &song)?;
    let base = if afresh { song.version(None)?.name.clone() } else { from.clone() };
    let heard = heard(&a.song, &song, &base)?;
    let mut warnings = Vec::new();
    let ideas = ideas(&words, &a.set);
    if ideas.len() > 3 {
        warnings.push(format!(
            "This changes {} things: {}. If they only like part of it, nobody will know which. Two smaller versions from {from} would show it.",
            ideas.len(),
            list(ideas.iter().cloned())
        ));
    }
    let backs: Vec<&str> = a
        .sound
        .iter()
        .filter_map(|w| Some(sound::parse_back(w)?.ok()?.0))
        .filter(|w| *w != EVENER_BASS)
        .collect();
    if places != a.at {
        let at = places.join(", ");
        warnings.push(format!("That was taken back on part {at} only, because the word was used there."));
    } else if places.is_empty()
        && backs.iter().any(|w| song.newest_use(&from, w).is_some_and(|v| !v.at.is_empty()))
    {
        warnings.push(
            "It was taken back twice on one part already, so this time it was taken back on the whole song."
                .into(),
        );
    }
    let recipes = song.versions.iter().filter_map(|v| version_recipe(&a.song, &v.name).ok());
    let earlier: Vec<Recipe> = recipes.map(|r| r.1).collect();
    warnings.extend(mix.repair(&*b, &recipe)?);
    if !was_flipped {
        warnings.extend(mix.wrong_flip()?);
    }
    for place in &places {
        let at = part(place, &song.sections)?;
        let bands = |r: &Recipe| {
            let mut here = r.rides.iter().filter(|r| sound::same_part((r.start_seconds, r.end_seconds), at));
            here.find_map(|r| Some(r.bands.clone()).filter(|b| !b.is_empty()))
        };
        if bands(&old) != bands(&recipe) {
            keep_level(&*b, &mix.audio, &mut recipe, at).map_err(too_far)?;
        }
    }
    let (said, meant, keep_level) = (&a.said, &a.meant, false);
    let say = Say { from: &from, said, meant, sound: &a.sound, set: &a.set, at: &places, keep_level };
    let made = make_version(&*b, &a.song, &mut song, &mix, &heard.original, recipe, say)?;
    // Those readings are of the whole song in broad ranges, so they'd miss a change to one part, to one
    // bass note, to clipped peaks, or to the polarity of one side.
    let repairs = |r: &Recipe| (r.declip.clone(), r.flip.clone());
    if places.is_empty() && !one_note(&a.sound, &old, &made.recipe) && repairs(&old) == repairs(&made.recipe)
    {
        warnings.extend(alike(&a.song, &song, &old, &made)?);
    }
    warnings.extend(once_more(&song, &made.version));
    // On one part, each word's filters are in that part.
    let there = |r: &Recipe| match places.first().and_then(|p| part(p, &song.sections).ok()) {
        Some(at) => {
            let mut here = r.rides.iter().filter(|r| sound::same_part((r.start_seconds, r.end_seconds), at));
            Eq { bands: here.next().map_or(vec![], |r| r.bands.clone()), ..Eq::default() }
        }
        None => r.eq.clone(),
    };
    warnings.extend(cancels(&a.sound, &there(&old), &there(&made.recipe)));
    warnings.extend(within.iter().filter_map(|w| bass_note(&a.sound, &mix.audio, &made.recipe.eq, *w)));
    let before = (!afresh).then_some(Before { name: from, recipe: old, heard: heard.this });
    let body = report(&song, &made, before.as_ref(), &earlier, &heard.original, warnings);
    save_with(&a.song, &mut song, &made.version.name)?;
    write_page(&a.song, &song, &*b, None, song.passage).map_err(|e| Error {
        message: format!("{} is saved, but its listening page isn't: {}", made.version.name, e.message),
        hint: Some("Don't make the change again. Fix this first, then run: lastfader listen mysong".into()),
        ..e
    })?;
    Ok(done(&a.song, body, &made))
}

/// The listening page gets too big for a phone with more versions than this.
const ON_THE_PAGE: usize = 4;

/// Words that turn one setting opposite ways, so there's nowhere for both.
const ONE_SETTING: [(&str, &str); 4] =
    [("wider", "narrower"), ("louder", "quieter"), ("louder", "open"), ("tighter", "looser")];
/// When less than this share is left of what a word asked for, they need to know.
const LEFT: f64 = 0.6;

/// Speaks up when two words of one change undo most of each other, and says what's left.
fn cancels(sound: &[String], old: &Eq, new: &Eq) -> Option<String> {
    let asked = sound::asked(sound);
    let both = |p: &&(&str, &str)| asked.contains(&p.0) && asked.contains(&p.1);
    if let Some((a, b)) = ONE_SETTING.iter().find(both) {
        return Some(format!("{a} and {b} turn the same setting opposite ways, so one undoes the other. Ask which of the two matters more, and use only that one."));
    }
    // What this change did to each word's main filter.
    let mut did: Vec<Band> = Vec::new();
    for b in &new.bands {
        let was = old.bands.iter().find(|o| o.word == b.word && o.shape == b.shape);
        let gain_db = b.gain_db - was.map_or(0.0, |o| o.gain_db);
        // evener-bass only holds back one note, so more bass everywhere doesn't undo it.
        let word = b.word.as_deref().filter(|w| *w != "evener-bass" && asked.contains(w));
        if word.is_some() && gain_db != 0.0 && did.iter().all(|d| d.word != b.word) {
            did.push(Band { gain_db, ..b.clone() });
        }
    }
    let pairs = did.iter().enumerate().flat_map(|(i, a)| did[i + 1..].iter().map(move |b| (a, b)));
    pairs.filter(|(a, b)| a.gain_db * b.gain_db < 0.0).find_map(|(a, b)| {
        let eq = Eq { enabled: true, bands: vec![a.clone(), b.clone()], ..Eq::default() };
        let at = |i: i32| 20.0 * 2f64.powf(i as f64 / 6.0);
        // Where each word still does the most.
        let left = |word: &Band| {
            let way = word.gain_db.signum();
            let most = (0..60).map(|i| (at(i), sound::eq_gain_db(&eq, at(i))));
            most.max_by(|x, y| (x.1 * way).total_cmp(&(y.1 * way))).unwrap_or_default()
        };
        let part = |word: &Band| (left(word).1 / word.gain_db).max(0.0);
        if part(a).min(part(b)) >= LEFT {
            return None;
        }
        let says = |word: &Band| {
            let (hz, db) = left(word);
            let range = RANGES.iter().find(|r| hz < r.2).map_or("air", |r| r.0);
            let name = word.word.as_deref().unwrap_or_default();
            match part(word) * word.gain_db.abs() {
                d if d < 0.25 => format!("nothing of {name}"),
                _ => format!("{db:+.1} dB of {name}'s {:+.1}, most in the {range}", word.gain_db),
            }
        };
        let (x, y) = (a.word.as_deref()?, b.word.as_deref()?);
        Some(format!("{x} and {y} pull against each other here, because their places overlap. What's left is {}, and {}. If one of the two still bothers them, use only that word next.", says(a), says(b)))
    })
}

/// Whether all a change did was move one bass note, by at least 1 dB.
fn one_note(sound: &[String], old: &Recipe, new: &Recipe) -> bool {
    let word = "evener-bass";
    let cut = |r: &Recipe| {
        r.eq.bands.iter().filter(|b| b.word.as_deref() == Some(word)).map(|b| b.gain_db).sum::<f64>()
    };
    sound.iter().all(|w| sound::is_word(w, word)) && (cut(new) - cut(old)).abs() >= 1.0
}

/// A note when nobody would hear the difference from the version it came from, or from one it's
/// being compared with.
fn alike(dir: &Path, song: &Song, old: &Recipe, made: &Made) -> Result<Option<String>> {
    let new = &made.version;
    let mut others = song.undecided();
    others.retain(|n| *n != new.name);
    if new.from != "original" {
        others.push(&new.from);
    }
    let (mut same, mut all) = (Vec::new(), vec![made.heard.clone()]);
    for name in others {
        let heard = heard(dir, song, name)?;
        if too_alike(&song.sections, &heard.this, &made.heard) {
            same.push(name.to_string());
        }
        all.push(heard.this);
    }
    if same.is_empty() {
        return Ok(None);
    }
    let next = bigger(&song.sections, &all, old, made)
        .map_or(String::new(), |how| format!(", such as `--from {} {how}`", new.from));
    Ok(Some(format!(
        "{} sounds almost the same as {}. They may not hear a difference, so make a bigger change before you ask them to compare{next}.",
        new.name,
        list(same.into_iter())
    )))
}

/// The same change from the same version, but far enough to hear next to all the `others`.
fn bigger(sections: &[Section], others: &[Description], old: &Recipe, made: &Made) -> Option<String> {
    let v = &made.version;
    let set = v.set.iter().flatten();
    let words: Vec<&str> = (v.sound.iter().map(String::as_str))
        .chain(set.filter_map(|s| s.strip_prefix("eq.")).filter(|s| !s.starts_with("enabled")))
        .map(|w| w.split('=').next().unwrap_or(w))
        .collect();
    let tone = words.iter().all(|w| sound::parse(w).is_ok_and(|w| lastfader::tone::fits(w.0)))
        && v.set.iter().flatten().all(|s| s.starts_with("eq."));
    if !tone {
        // The other words have no size to set. One of them alone can go further.
        let [text] = &v.sound[..] else { return None };
        let (word, much) = text.split_once('=').unwrap_or((text, ""));
        let word = sound::parse(word).ok()?.0;
        let more = match much.trim() {
            "back" | "back-little" => "back-lot",
            "" | "little" | "some" => "lot",
            "back-lot" => return None,
            n => match n.parse::<f64>() {
                Ok(n) if n >= 3.0 => return None,
                Ok(n) if n <= 1.0 => "2",
                _ => "3",
            },
        };
        return v.set.iter().flatten().next().is_none().then(|| format!("--sound {word}={more}"));
    }
    // The first filter with a word's name is its main one, and the one that `--set` moves.
    let mut moved: Vec<(&str, f64, f64)> = Vec::new();
    for (i, b) in made.recipe.eq.bands.iter().enumerate() {
        let word = b.word.as_deref()?;
        let was = old.eq.bands.get(i).map_or(0.0, |b| b.gain_db);
        // On a bassy song `fuller` leaves the bass alone, and `--set` would lift that too.
        if word == "fuller" && b.shape == Shape::Bell && old.eq.bands.get(i).is_none() {
            return None;
        }
        if b.gain_db != was && moved.iter().all(|m| m.0 != word) {
            moved.push((word, was, (b.gain_db - was).signum()));
        }
    }
    let back = v.sound.iter().any(|w| sound::parse_back(w).is_some());
    let now = made.heard.overall.ranges_db?;
    // If 4 dB more is still hard to hear, there is hardly anything there to lift, and another word does more.
    [2.5, 4.0].into_iter().find_map(|db| {
        let mut eq = made.recipe.eq.clone();
        let mut how = Vec::new();
        for (word, was, way) in &moved {
            // Taking a word back never goes past where it started.
            let to = if back && was * way < 0.0 && was.abs() < db { 0.0 } else { was + way * db };
            let to = (to * 10.0).round() / 10.0 + 0.0;
            // No song should need more. Then it's time for something else.
            if to.abs() > 8.0 {
                return None;
            }
            eq.bands.iter_mut().find(|b| b.word.as_deref() == Some(word))?.gain_db = to;
            how.push(format!("--set eq.{word}={to}"));
        }
        let (from, to) = (lifts(&made.recipe.eq), lifts(&eq));
        // Half of it has to stand out already, because that much is only just enough.
        let clear = others.iter().all(|was| {
            let Some(then) = was.overall.ranges_db else { return false };
            let mut half = made.heard.clone();
            half.overall.ranges_db =
                Some(std::array::from_fn(|i| (then[i] + now[i] + to[i] - from[i]) / 2.0));
            !too_alike(sections, was, &half)
        });
        (clear && !how.is_empty()).then(|| how.join(" "))
    })
}

/// How many times the same word may answer the same complaint before it's worth trying another.
const TIMES: usize = 3;

/// Speaks up once when a word keeps being used and they keep saying the same thing.
fn once_more(song: &Song, new: &Version) -> Option<String> {
    let complaints = |v: &Version| -> Vec<&str> {
        let heard = v.said.as_deref().map(|s| lastfader::heard::heard(s).problems).unwrap_or_default();
        // "Lightweight" and "not enough low end" are the same wish in other words.
        heard.into_iter().map(|p| if p == "thin" { "light" } else { p }).collect()
    };
    let now = complaints(new);
    let word = new.sound.iter().find_map(|text| {
        let (word, _) = sound::parse(text).ok()?;
        let uses =
            song.line(&new.name).into_iter().filter(|v| v.sound.iter().any(|w| sound::is_word(w, word)));
        // Taking some of it back was a different answer, so the count starts again there.
        let took_back =
            |v: &&Version| v.sound.iter().any(|w| sound::is_word(w, word) && sound::parse_back(w).is_some());
        let same =
            uses.take_while(|v| !took_back(v)).filter(|v| complaints(v).iter().any(|p| now.contains(p)));
        // A very dull song needs brighter that often.
        (word != "brighter" && same.count() == TIMES).then_some(word)
    })?;
    Some(format!(
        "That's {word} {TIMES} times for the same complaint. If they still say it, try another word, or ask which instrument it is."
    ))
}

/// Why there's nothing to take back, and what they could do.
fn not_used(song: &Song, from: &str, word: &str) -> Error {
    let line = song.line(from);
    let used: Vec<&Version> =
        line.iter().rev().copied().filter(|v| v.sound.iter().any(|w| sound::is_word(w, word))).collect();
    let mut parts: Vec<String> = Vec::new();
    for t in used.iter().flat_map(|v| &v.at).filter(|t| part(t, &song.sections).is_ok()) {
        if !parts.contains(t) {
            parts.push(t.clone());
        }
    }
    let hint = if !parts.is_empty() && used.iter().any(|v| v.at.is_empty()) {
        let parts = parts.join(", ");
        format!("It was used on the whole song and on part {parts}. Use --at {parts} to take it back there. Without --at, the last one is taken back.")
    } else if !parts.is_empty() {
        format!("It was used on part {}. Use the same --at to take it back there.", parts.join(", "))
    } else if !used.is_empty() {
        "It was used on the whole song, and without --at it's taken back there. To ease it on one part, use a word that goes the other way with --at, such as brighter after darker.".into()
    } else {
        let all: Vec<String> = line.iter().rev().flat_map(|v| v.sound.clone()).collect();
        if all.is_empty() {
            "No sound word was used there. Use one the usual way, such as darker.".into()
        } else {
            format!("Used there: {}.", all.join(", "))
        }
    };
    let there = if used.is_empty() { "" } else { " there" };
    let why = format!("'{word}' wasn't used{there} on the way to {from}, so there's nothing to take back");
    Error::invalid("word_not_used", why).hint(hint)
}

/// Reads "4" as section 4, "2-3" as sections 2 to 3, and "2:10-2:45" or "130-165" as times.
fn part(text: &str, sections: &[Section]) -> Result<(f64, f64)> {
    // People write ranges with a long dash too.
    let text = &text.replace(['\u{2013}', '\u{2014}'], "-");
    let end = sections.last().map_or(0.0, |s| s.end_seconds);
    let bad = || {
        Error::invalid("bad_place", format!("'{text}' isn't a part of this song"))
            .hint(format!("Use a section from 1 to {}, or times such as 0:30-1:05.", sections.len()))
    };
    let time = |t: &str| -> Option<f64> {
        t.trim().split(':').try_fold(0.0, |sum, n| Some(sum * 60.0 + n.parse::<f64>().ok()?))
    };
    let section = |t: &str| {
        let n: usize = t.trim().parse().ok()?;
        sections.iter().find(|s| s.number == n)
    };
    let (from, to) = match text.split_once('-') {
        Some((a, b)) if section(a).is_some() && section(b).is_some() => {
            (section(a).map_or(0.0, |s| s.start_seconds), section(b).map_or(0.0, |s| s.end_seconds))
        }
        // "4-9" in a song with 6 sections is a mistake, not five seconds near the start.
        Some((a, b)) if section(a).is_some() && !b.contains([':', '.']) => return Err(bad()),
        Some((a, b)) => (time(a).ok_or_else(bad)?, time(b).ok_or_else(bad)?.min(end)),
        None => {
            let s = section(text).ok_or_else(bad)?;
            (s.start_seconds, s.end_seconds)
        }
    };
    if from >= 0.0 && to - from >= 0.5 {
        Ok((from, to))
    } else {
        Err(bad())
    }
}

/// Whole-song readings of the newest version in a song folder, or of one audio file.
pub fn readings(path: &Path) -> Result<Description> {
    if path.is_dir() {
        let song = load(path)?;
        return Ok(heard(path, &song, &song.version(song.settled())?.name)?.this);
    }
    describe(&Given::open(path, None, Work::Look)?.read()?.0, &[], &Reductions::default())
}

/// What each word is for: the ranges it turns down, or the ones it lifts, from first to last in `RANGES`.
const FOR: [(&str, bool, usize, usize); 12] = [
    ("leaner", true, 0, 0),
    ("clearer", true, 1, 1),
    ("less-boxy", true, 2, 2),
    ("less-nasal", true, 3, 3),
    ("less-harsh", true, 4, 4),
    ("darker", true, 5, 6),
    ("heavier", false, 0, 0),
    ("fuller", false, 0, 1),
    ("less-hollow", false, 2, 3),
    ("forward", false, 3, 4),
    ("brighter", false, 5, 6),
    ("airier", false, 6, 6),
];

/// When a new complaint is about a range that our own changes left louder or quieter than in the mix,
/// though no filter was meant for it. `moves` are the words that would help, which say where it is.
pub fn partly_ours(path: &Path, moves: &[String]) -> Result<Option<String>> {
    if !path.is_dir() {
        return Ok(None);
    }
    let song = load(path)?;
    let name = &song.version(song.settled())?.name;
    // Reading a sentence doesn't need these, so a missing file is no reason to stop.
    let (Ok(heard), Ok((_, recipe))) = (heard(path, &song, name), version_recipe(path, name)) else {
        return Ok(None);
    };
    let (none, eq) = (Eq::default(), all_filters(&recipe));
    let mut moved = unmeant(&song.sections, (&heard.original, &none), (&heard.this, &eq));
    let about = |m: &(usize, f64)| {
        FOR.iter().any(|&(word, too_much, from, to)| {
            (from..=to).contains(&m.0)
                && (m.1 > 0.0) == too_much
                && moves.iter().any(|w| sound::is_word(w, word) && sound::parse_back(w).is_none())
        })
    };
    moved.retain(about);
    Ok(louder_or_quieter(&moved)
        .map(|what| format!("Some of that is ours: at the same volume, {what} in {name} than in the mix.")))
}

/// Every version so far, for reading a reply, with the one they're talking about last. A plain mix has none.
pub fn tried(path: &Path) -> Result<Vec<lastfader::reply::Tried>> {
    if !path.is_dir() {
        return Ok(vec![]);
    }
    let song = load(path)?;
    let picked = song.settled().map(String::from);
    let tried = |v: Version| lastfader::reply::Tried {
        picked: picked.as_ref() == Some(&v.name),
        name: v.name,
        from: v.from,
        said: v.said.unwrap_or_default(),
        sound: v.sound,
        at: v.at,
    };
    let about = song.version(song.settled())?.name.clone();
    let mut versions = song.versions;
    versions.sort_by_key(|v| v.name == about);
    Ok(versions.into_iter().map(tried).collect())
}

/// Older folders didn't save what `--set` changed. Their recipes still show it, along with
/// whatever the sound words set.
fn with_settings(dir: &Path, v: &Version) -> Version {
    let mut v = v.clone();
    if v.set.is_none() {
        let recipes = version_recipe(dir, &v.from).and_then(|a| Ok((a.1, version_recipe(dir, &v.name)?.1)));
        v.set = recipes.ok().map(|(a, b)| {
            // The drive follows from the loudness, so nobody set it.
            let set = differences(&a, &b).into_iter().filter(|d| d.0 != "limiter.drive_db");
            set.map(|(key, _, to)| format!("{key}={to}")).collect()
        });
    }
    v
}

/// Saves which version they chose, so nobody has to guess later.
pub fn pick(a: &PickArgs) -> Result<Outcome> {
    let _held = session::my_turn(&a.song);
    let mut song = load(&a.song)?;
    if a.version.eq_ignore_ascii_case("original") {
        let why = "the original is their mix, not a version";
        return Err(Error::invalid("not_a_version", why)
            .hint("If they like the mix best, make a gentler one with change --from original."));
    }
    let version = song.version(Some(&a.version))?.name.clone();
    let mut tie = Vec::new();
    for t in &a.tie {
        let t = &song.version(Some(t))?.name;
        if *t != version && !tie.contains(t) {
            tie.push(t.clone());
        }
    }
    let as_good =
        if tie.is_empty() { String::new() } else { format!(", and like {} as much", tie.join(", ")) };
    song.pick(version.clone(), a.said.clone(), tie.clone());
    save(&a.song, &mut song)?;
    // The choice is saved by now. The page only shows it, and it can't be made if the mix has moved.
    let page = backend().and_then(|b| write_page(&a.song, &song, &*b, None, song.on_page()));
    let notes: Vec<String> = (page.err().iter())
        .map(|e| format!("The listening page doesn't show the choice yet: {}", e.message))
        .collect();
    let mut text = format!("Saved: they chose {version}{as_good}. change and finish now use {version}.");
    notes.iter().for_each(|n| text.push_str(&format!("\nNote: {n}")));
    let body = json!({
        "run_dir": a.song, "source_sha256": song.source.sha256, "version": version, "said": a.said, "tie": tie, "warnings": notes,
    });
    Ok(Outcome { text, body, partial: false })
}

pub fn status(dir: &Path) -> Result<Outcome> {
    let song = load(dir)?;
    let newest = song.version(None)?;
    // What they chose, or the newest if they've gone on since.
    let about = song.version(song.settled())?;
    let heard = heard(dir, &song, &about.name)?;
    let words: Vec<Value> = song
        .versions
        .iter()
        .filter_map(|v| {
            let mut words = json!({"said": v.said.as_ref()?, "meant": v.meant, "version": v.name});
            let tie = song.picked.as_ref().is_some_and(|p| p.tie.contains(&v.name));
            if song.turned_down(v) && !tie {
                let how = if song.beside_the_pick(v) { "turned_down" } else { "not_chosen" };
                words[how] = json!(true);
            }
            Some(words)
        })
        .collect();
    let missing = find_source(dir, &song).err();
    let against = findings(&song.sections, ("the original", &heard.original), (&about.name, &heard.this));
    let versions: Vec<Version> = song.versions.iter().map(|v| with_settings(dir, v)).collect();
    let mut text = format!("{} for {}\n", song.title, song.destinations.join(", "));
    if let Some(l) = &song.like {
        text.push_str(&format!("v1 has the settings of {} in {}\n", l.version, like::short(&l.song)));
    }
    for v in &versions {
        text.push_str(&format!("{} from {}", v.name, v.from));
        let did: Vec<&str> = v.sound.iter().chain(v.set.iter().flatten()).map(String::as_str).collect();
        if !did.is_empty() {
            text.push_str(&format!(": {}", did.join(", ")));
            if !v.at.is_empty() {
                text.push_str(&format!(" at {}", v.at.join(", ")));
            }
        }
        if let Some(s) = &v.said {
            text.push_str(&format!("  \"{s}\""));
        }
        text.push('\n');
    }
    if let Some(p) = &song.picked {
        text.push_str(&format!("They chose {}", p.version));
        if let Some(s) = &p.said {
            text.push_str(&format!("  \"{s}\""));
        }
        if !p.tie.is_empty() {
            text.push_str(&format!(", and like {} as much", p.tie.join(", ")));
        }
        text.push('\n');
    }
    if !against.is_empty() {
        text.push_str(&format!("{} against the original:\n", about.name));
    }
    for f in &against {
        text.push_str(&format!("  {}\n", f.text));
    }
    if let Some(e) = &missing {
        let what = format!("Note: {e}, so new versions can't be made. {}\n", e.hint.as_deref().unwrap_or(""));
        text.push_str(&what);
    }
    Ok(Outcome {
        text: text.trim_end().into(),
        body: json!({
            "run_dir": dir,
            "source_sha256": song.source.sha256,
            "title": song.title,
            "starting_point": song.starting_point,
            "destinations": song.destinations,
            "style": song.style,
            "original_found": missing.is_none(),
            "original_made_from": song.source.made_from,
            "like": song.like.as_ref().map(|l| json!({"song": like::short(&l.song), "version": l.version})),
            "my_master_relation": song.my_master_relation,
            "versions": versions,
            "what_their_words_meant": words,
            "newest": newest.name,
            "picked": song.picked.as_ref().map(|p| {
                json!({"version": p.version, "said": p.said, "tie": p.tie, "newer_versions": song.versions.len() - p.of})
            }),
            "undecided": song.undecided(),
            "findings": {
                "version": about.name,
                "against_original": against,
                "against_my_master": song.my_master_heard.as_ref().map(|m| {
                    findings(&song.sections, ("your master", m), (&about.name, &heard.this))
                }),
            },
            "sections": song.sections,
            "finished": song.finished,
            "page": "listen.html",
            "passage": plays(&song, song.on_page()),
            "artifacts": {"page": "listen.html"},
        }),
        partial: false,
    })
}

/// What to know about their own master: whether it's the same mix, and any faults in the file.
fn master_notes(given: &Given, relation: &Relation) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    if relation.verdict != "same mix" {
        let what = match relation.verdict.as_str() {
            "possibly a different mix" => "Their master may be from a different mix",
            "different mix" => "Their master looks like it's from a different mix",
            _ => "Their master looks like a different recording",
        };
        notes.push(format!(
            "{what} than this file. {} Ask if this is the mix they made it from.",
            relation.meaning
        ));
    }
    let (native, format) = given.read()?;
    notes.extend(faults(&native, format.channels).iter().map(|f| format!("In their master: {}", f.text)));
    Ok(notes)
}

pub fn listen(a: &ListenArgs) -> Result<Outcome> {
    let _held = session::my_turn(&a.song);
    let mut song = load(&a.song)?;
    let mut warnings: Vec<String> = Vec::new();
    for v in &a.versions {
        song.version(Some(v))?;
    }
    if a.versions.len() > 5 {
        return Err(Error::invalid("too_many_versions", "choose up to 5 versions"));
    }
    let end = song.length();
    let duration = a.duration.unwrap_or(40.0);
    if !(3.0..=120.0).contains(&duration) {
        return Err(Error::invalid("bad_passage", "--duration must be between 3 and 120 seconds"));
    }
    if a.start.is_some() || a.duration.is_some() {
        let s = a.start.unwrap_or(song.passage.0);
        if !(s.is_finite() && s >= 0.0 && s + 3.0 <= end) {
            return Err(Error::invalid(
                "bad_passage",
                format!("--start must be between 0:00 and {}", on_the_clock(end - 3.0)),
            ));
        }
        song.passage = (s, duration.min(end - s));
        save(&a.song, &mut song)?;
    }
    let b = backend()?;
    let mut text = String::new();
    if let Some(p) = &a.my_master {
        let mix = open_source(&a.song, &song, &*b)?;
        let keep = Keep { now: &a.song, later: &a.song, name: "my-master" };
        let mut given = Given::open(p, Some(keep), Work::Look)?;
        let (heard, relation) = open_master(&*b, &given, &mix.audio, &song.sections)?;
        let mut notes = master_notes(&given, &relation)?;
        given.settle()?;
        (song.my_master, song.my_master_heard) = (Some(Input::new(&given)?), Some(heard));
        song.my_master_relation = Some(relation);
        save(&a.song, &mut song)?;
        notes.iter_mut().for_each(|n| text.push_str(&format!("Note: {n}\n")));
        warnings = notes;
    }
    let chosen = (!a.versions.is_empty()).then_some(a.versions.as_slice());
    // Only for this page. The next version would take long to load if all of them played the whole song.
    let was = std::mem::replace(&mut song.whole_page, a.whole);
    let passage = song.on_page();
    let mb = write_page(&a.song, &song, &*b, chosen, passage)?;
    if was != a.whole {
        save(&a.song, &mut song)?;
    }
    let page = a.song.join("listen.html");
    let mut plays = plays(&song, passage);
    if passage != song.passage {
        let more = format!(
            " It's {mb:.0} MB, which can be too much for a phone, so open it on a computer. The next version goes back to {} to {}.",
            on_the_clock(song.passage.0),
            on_the_clock(song.passage.0 + song.passage.1)
        );
        plays["text"] = json!(plays["text"].as_str().unwrap_or("").to_string() + &more);
    }
    text.push_str(&format!("Listen: {}\n{}", page.display(), plays["text"].as_str().unwrap_or("")));
    Ok(Outcome {
        text,
        body: json!({
            "warnings": warnings,
            "my_master_relation": song.my_master_relation,
            "run_dir": a.song,
            "source_sha256": song.source.sha256,
            "page": "listen.html",
            "artifacts": {"page": "listen.html"},
            "passage": plays,
            "page_mb": mb,
        }),
        partial: false,
    })
}

/// A time the way a player shows it, so 2:07 lasts until 2:08.
fn on_the_clock(seconds: f64) -> String {
    clock(seconds.floor())
}

/// Which part of the song the page plays, so nobody is sent to a time that isn't on it.
fn plays(song: &Song, (start, len): (f64, f64)) -> Value {
    let all = song.length();
    let text = if len > all - 1.0 {
        format!("The page plays the whole song, {}.", on_the_clock(all))
    } else {
        format!(
            "The page plays only {} to {} of {}. For another part, use listen with --start 1:10, or --whole for all of it.",
            on_the_clock(start),
            on_the_clock(start + len),
            on_the_clock(all)
        )
    };
    json!({"start_seconds": start, "seconds": len, "song_seconds": all, "text": text})
}

/// Their own master, if they gave one. It has to be the same file.
fn find_master(dir: &Path, song: &Song) -> Result<Option<PathBuf>> {
    let Some(m) = &song.my_master else { return Ok(None) };
    let found = find_input(dir, m)?.map_err(|changed| {
        let e = match changed {
            Some(_) => {
                Error::invalid("master_changed", "your master has changed since it was added to this song")
            }
            None => Error::invalid("master_missing", format!("your master is not at {}", m.path.display())),
        };
        e.hint("Put it back, or add the new one with: lastfader listen mysong --my-master mine.wav")
    })?;
    Ok(Some(found))
}

/// What a version did to the nearest one it was made from that's on the page, or to the mix.
fn what_it_did(dir: &Path, song: &Song, v: &Version, shown: &[String]) -> Result<String> {
    let new = version_recipe(dir, &v.name)?.1;
    let heard = |name: &str| heard(dir, song, name).ok();
    let this = heard(&v.name);
    let loud = |d: &Description| d.overall.loudness_lufs;
    let base = song.line(&v.name).into_iter().skip(1).find(|b| shown.contains(&b.name));
    let (name, old, was) = match base {
        Some(b) => {
            (b.name.as_str(), version_recipe(dir, &b.name)?.1, heard(&b.name).and_then(|h| loud(&h.this)))
        }
        None => {
            // As on the button, where "Your master" is the one they added.
            let theirs = song.hands_off() && song.my_master.is_none();
            let name = if theirs { "Your master" } else { "The original" };
            let was = this.as_ref().and_then(|h| loud(&h.original));
            (name, Recipe::from_toml("schema_version = 1\n[saturation]\n")?, was)
        }
    };
    let louder = this.and_then(|h| loud(&h.this)).zip(was).map_or(0.0, |(now, was)| now - was);
    Ok(did::in_words(name, &old, &new, louder))
}

/// Writes the player: the original, their own master if there is one, then versions.
/// Returns how big the page is, in MB.
fn write_page(
    dir: &Path,
    song: &Song,
    b: &dyn Backend,
    versions: Option<&[String]>,
    (start, len): (f64, f64),
) -> Result<f64> {
    let original = prepare(b, &read_wav(&find_source(dir, song)?)?.0)?;
    let frames = original.frames();
    // Two buttons with the same name would be no use.
    let first = if song.hands_off() && song.my_master.is_none() { "Your master" } else { "Original" };
    // Their own files have no number, so "number 2" on the page is v2.
    let mut pads = vec![json!({"title": first, "note": null, "key": "0", "theirs": true})];
    let mut audio = vec![original];
    if let Some(m) = find_master(dir, song)? {
        audio.push(prepare(b, &read_wav(&m)?.0)?.with_frames(frames));
        pads.push(json!({"title": "Your master", "note": null, "key": "m", "theirs": true}));
    }
    let mut names: Vec<String> =
        versions.map_or_else(|| song.to_compare(), |v| v.iter().map(|n| n.to_lowercase()).collect());
    names.sort_by_key(|n| song.versions.iter().position(|v| v.name == *n));
    names.dedup();
    for name in &names {
        let v = song.version(Some(name))?;
        let (d, _, takes) = session::load(&dir.join(name))?;
        let wav = read_wav(&d.join(&takes[0].audio))?.0;
        if takes[0].effects.is_empty() && song.hands_off() && names.len() == 1 {
            // Untouched, so there's nothing to compare yet.
            continue;
        }
        audio.push(wav.with_frames(frames));
        let newest = song.versions.last().is_some_and(|l| l.name == v.name);
        let picked = song.picked.as_ref().is_some_and(|p| p.version == v.name);
        let tag = if picked { Some("your pick") } else { newest.then_some("newest") };
        let note = what_it_did(dir, song, v, &names)?;
        pads.push(json!({
            "title": v.name, "tag": tag, "note": note, "key": v.name.trim_start_matches('v'),
        }));
    }
    // Next to the same settings on the new mix, it shows what the new mix did.
    if let Some((was, old)) =
        song.like.as_ref().filter(|_| names[0] == "v1").and_then(|l| l.audio(dir, (start, len)))
    {
        let at = pads.iter().filter(|p| p["theirs"] == true).count();
        audio.insert(at, prepare(b, &old)?.with_frames(frames));
        pads.insert(at, json!({"title": "Old master", "note": was, "key": "b", "theirs": true}));
    }
    let rate = WORK_RATE as f64;
    let refs: Vec<&Audio> = audio.iter().collect();
    let matched = match_passage(&refs, (start * rate) as usize, (len * rate) as usize)?;
    let clips: Vec<Vec<u8>> =
        matched.clips.iter().map(|c| encode_wav(c, FORMAT, 1)).collect::<Result<_>>()?;
    // How much louder each file really is than its matched clip.
    let real: Vec<f64> = matched.gains_db.iter().map(|g| (-g * 100.0).round() / 100.0 + 0.0).collect();
    let data = json!({
        "mode": "talk", "title": song.title, "songStart": start, "songLength": frames as f64 / rate,
        "pads": pads, "realDb": real,
    });
    let page = page_html(&data, &clips);
    replace(&dir.join("listen.html"), page.as_bytes())?;
    Ok((page.len() as f64 / 1e5).round() / 10.0)
}

/// Peaks this low leave enough room for lossy copies. It's what Spotify asks of loud songs.
const ROOM_ENOUGH: f64 = -2.0;

#[derive(Serialize)]
struct Check {
    what: &'static str,
    /// "ok", "note" or "warning".
    result: &'static str,
    detail: String,
}

/// The same for a version, when the song is going to streaming.
fn on_streaming(song: &Song, lufs: Option<f64>, peak: Option<f64>) -> Option<String> {
    let going = song.destinations.iter().any(|d| d == "streaming");
    lufs.zip(peak).filter(|_| going).map(|(l, p)| playback(l, p).1)
}

/// What the big services will do to a streaming file's level.
fn playback(lufs: f64, peak: f64) -> (&'static str, String) {
    let (spotify, others) = playback_change(lufs, peak);
    let gap = PLAYBACK_LUFS - lufs;
    if others <= -1.0 {
        let down = -others;
        return ("note", format!("Spotify, YouTube and Tidal will turn it down about {down:.1} dB, so it won't play louder than other songs there."));
    }
    if gap < 1.0 {
        return ("ok", "Spotify, YouTube and Tidal will play it at about its own level.".into());
    }
    let raised = if spotify >= gap - 0.1 {
        "Spotify will raise it to match.".into()
    } else if spotify >= 0.5 {
        format!("Spotify will raise it {spotify:.1} dB, as far as its peaks allow.")
    } else {
        "Spotify can't raise it either, because its peaks are in the way.".into()
    };
    ("note", format!("YouTube and Tidal never raise quiet songs, so it'll play about {gap:.1} dB under most others there. {raised}"))
}

/// Looks for bass that's out of phase on a vinyl file, and centers it when that would help.
/// Returns what was wrong and whether it was centered.
fn center_bass(
    b: &dyn Backend,
    mix: &Audio,
    r: &mut Recipe,
    path: &Path,
) -> Result<Option<(OutOfPhase, bool)>> {
    let out = render(b, mix, &fit_level(b, mix, r)?.0, path)?;
    let Some(found) = bass_out_of_phase(&out.audio) else { return Ok(None) };
    // At 3 dB, half the bass would go. That has to be fixed in the mix.
    let helps = found.lost_db <= 3.0;
    if helps {
        if !r.width.enabled {
            r.width.side_gain_db = 0.0;
        }
        r.width.enabled = true;
        r.width.mono_below_hz = r.width.mono_below_hz.max(BASS_HZ);
    }
    Ok(Some((found, helps)))
}

fn vinyl_checks(audio: &Audio, phase: Option<(OutOfPhase, bool)>, side: Option<f64>) -> Vec<Check> {
    let mut c = Vec::new();
    let mut add = |what, result, detail: String| c.push(Check { what, result, detail });
    match phase {
        None => add("bass phase", "ok", "The two sides of the bass pull the same way.".into()),
        Some((found, centered)) => {
            let mut longest = found.places.clone();
            longest.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
            longest.truncate(4);
            longest.sort_by(|a, b| a.0.total_cmp(&b.0));
            let places = list(longest.iter().map(|p| format!("{} to {}", clock(p.0), clock(p.1))));
            let more = match found.places.len() - longest.len() {
                0 => String::new(),
                n => format!(", plus {n} shorter places"),
            };
            let then = if centered {
                "This file has everything under 200 Hz centered, so the bass gets quieter there. Fixing it in the mix would be better."
            } else {
                "Centering would take away at least half the bass, so this file still has the problem. Fix it in the mix: one side of the bass may be upside down."
            };
            add(
                "bass phase",
                "warning",
                format!("Below 200 Hz the two sides cancel each other from {places}{more}, which can make a record skip. {then}"),
            );
        }
    }
    let bursts = s_sounds(audio);
    if !bursts.is_empty() {
        let times = list(bursts.iter().map(|t| clock(*t)));
        add(
            "S sounds",
            "note",
            format!("Listen around {times}. The strongest bursts between 5 and 10 kHz are there, and S sounds or cymbals like that can distort on a record."),
        );
    }
    if let Some(minutes) = side {
        let (result, detail) = if minutes > 22.0 {
            ("warning", "is long for a 12-inch at 33 rpm. Past about 22, it has to be cut quieter and the end of the side sounds worse. Aim for 18, or move a song.")
        } else if minutes > 18.0 {
            ("note", "fits a 12-inch at 33 rpm, a little quieter than a shorter side. Around 18 is ideal, and 22 is about the limit.")
        } else {
            ("note", "is a good length for a side of a 12-inch at 33 rpm.")
        };
        add("side length", result, format!("{minutes} minutes {detail}"));
    }
    c
}

/// The highest peak after each lossy format a destination uses. Formats that were already fine
/// before the file was turned down still are, so `known` ones are skipped.
fn lossy_peaks(
    b: &dyn Backend,
    d: &Destination,
    audio: &Audio,
    known: &[(Codec, f64)],
) -> Result<Vec<(Codec, f64)>> {
    let check = |c: Codec| -> Result<Option<(Codec, f64)>> {
        if let Some(fine) = known.iter().find(|k| k.0 == c && k.1 <= 0.0) {
            return Ok(Some(*fine));
        }
        let Some(back) = b.through_codec(audio, c)? else { return Ok(None) };
        Ok(Some((c, measure(&back)?.true_peak_dbtp.unwrap_or(f64::NEG_INFINITY))))
    };
    let all: Vec<Result<_>> = std::thread::scope(|s| {
        let jobs: Vec<_> = d.codecs.iter().map(|c| s.spawn(move || check(*c))).collect();
        jobs.into_iter().map(|j| j.join().expect("codec thread")).collect()
    });
    Ok(all.into_iter().collect::<Result<Vec<_>>>()?.into_iter().flatten().collect())
}

/// What every finished file has in common.
struct Finishing<'a> {
    a: &'a FinishArgs,
    /// A louder version that they passed over for this one.
    heard_louder: Option<String>,
    version: &'a str,
    /// How the version they chose sounds.
    chosen: Description,
    song: &'a Song,
    mix: &'a Mix,
    recipe: &'a Recipe,
    silence: f64,
    already_mastered: String,
}

/// What a destination's level did to the version they chose. They haven't heard this file yet.
fn against_chosen(f: &Finishing, out: &Rendered) -> Result<Vec<Check>> {
    let mut checks = Vec::new();
    let limiter = limiter_heard(out);
    let verdict = limiter["verdict"].as_str().unwrap_or("hidden");
    if verdict != "hidden" {
        let text = limiter["text"].as_str().unwrap_or("").replace(" Try open or quieter.", "");
        let result = if verdict == "slight" { "note" } else { "warning" };
        checks.push(Check { what: "limiter", result, detail: format!("{text} They should hear this file.") });
    }
    let level = |r: Option<f64>| r.unwrap_or(f64::NEG_INFINITY);
    let louder = level(out.report.output.integrated_lufs) - level(f.chosen.overall.loudness_lufs);
    if louder >= 1.0 {
        let detail = format!(
            "It's {louder:.1} dB louder than {}, the version they chose. (To keep that level: --no-louder)",
            f.version
        );
        checks.push(Check { what: "level change", result: "note", detail });
    }
    let (limiter, compressor) = reductions(out);
    let work = Reductions { limiter: limiter.as_deref(), compressor: compressor.as_deref() };
    let now = describe(&out.audio, &f.song.sections, &work)?;
    for change in findings(&f.song.sections, (f.version, &f.chosen), ("this file", &now)) {
        if ["contrast", "evenness", "hits", "section_level"].contains(&change.kind.as_str()) {
            checks.push(Check { what: "sound change", result: "note", detail: change.text });
        }
    }
    Ok(checks)
}

/// The same file at the level of the version they chose.
fn at_level(mut r: Recipe, lufs: f64) -> Recipe {
    let d = &mut r.delivery;
    d.target_lufs = d.target_lufs.map(|_| lufs);
    d.raise_only = false;
    (d.free_to_lufs, d.loudness_offset_lu) = (None, 0.0);
    r
}

/// A louder version that they passed over for this one, when loudness is what they were trying out. Then a
/// destination that usually goes louder would bring back what they didn't want.
fn heard_louder(dir: &Path, song: &Song, version: &str, chosen: &Description) -> Option<String> {
    let chosen = chosen.overall.loudness_lufs?;
    let level = |v: &Version| {
        let words = ["louder", "quieter", "open"];
        v.at.is_empty() && v.sound.iter().any(|s| words.iter().any(|w| sound::is_word(s, w)))
    };
    let line = song.line(version);
    let on_line = |v: &Version| line.iter().any(|l| l.name == v.name);
    song.versions.iter().filter(|v| v.name != version).find_map(|v| {
        // What makes the two different has to include a word for loudness.
        let theirs = song.line(&v.name);
        let only_here = line.iter().filter(|l| theirs.iter().all(|t| t.name != l.name));
        let tried = theirs.iter().filter(|t| !on_line(t)).chain(only_here).any(|v| level(v));
        let was = heard(dir, song, &v.name).ok().filter(|_| tried)?.this.overall.loudness_lufs?;
        (was >= chosen + MEANT_DB).then(|| v.name.clone())
    })
}

/// A file name from a title. Some distributors refuse spaces and other signs.
fn file_stem(title: &str) -> String {
    let sign = |c: char| !(c.is_alphanumeric() || "._".contains(c));
    let words: Vec<&str> = title.split(sign).filter(|w| !w.is_empty()).collect();
    let stem: String = words.join("-").chars().take(60).collect();
    // A dot in front hides the file.
    match stem.trim_matches(['.', '-']) {
        "" => "song".into(),
        stem => stem.into(),
    }
}

/// Makes and checks one destination's file. Returns its result and the lines to print.
fn finish_one(f: &Finishing, b: &dyn Backend, d: &Destination, dir: &Path) -> Result<(Value, String)> {
    let (a, song, mix) = (f.a, f.song, f.mix);
    let file = format!("{}-{}.wav", file_stem(&song.title), d.key);
    let path = dir.join(&file);
    let source_hz = mix.source.format.sample_rate_hz;
    let mut r = d.apply(f.recipe, song.hands_off(), usual_loudness(song), source_hz);
    let chosen = f.chosen.overall.loudness_lufs;
    if let Some(l) = chosen.filter(|_| a.no_louder) {
        r = at_level(r, l);
    }
    if let Some(c) = a.ceiling {
        // Dither needs a hair of room under full scale.
        r.delivery.ceiling_dbtp = c.min(-0.01);
    }
    let phase = if d.key == "vinyl" { center_bass(b, &mix.audio, &mut r, &path)? } else { None };
    let (mut fitted, mut stopped) = fit_level(b, &mix.audio, &r)?;
    let mut held = None;
    if let Some((louder, l)) = f.heard_louder.as_ref().zip(chosen).filter(|_| !a.no_louder) {
        // This only ever holds a file back. Where it's quieter than their pick anyway, it stays that way.
        let (kept, short) = fit_level(b, &mix.audio, &at_level(r.clone(), l))?;
        if kept.limiter.drive_db < fitted.limiter.drive_db - 0.3 {
            (fitted, stopped, held) = (kept, short, Some(louder));
        }
    }
    let mut lossy = Vec::new();
    let (mut for_level, mut for_codecs) = (0.0, 0.0);
    let out = render_until(b, &mix.audio, &fitted, &path, &mut |audio, m| {
        let (level, peak) = (m.integrated_lufs.unwrap_or(-70.0), m.true_peak_dbtp.unwrap_or(-70.0));
        let down = if a.ceiling.is_none() { d.turn_down(level, peak) } else { 0.0 };
        if down > 0.0 {
            for_level += down;
            return Ok(down);
        }
        lossy = lossy_peaks(b, d, audio, &lossy)?;
        let worst = lossy.iter().map(|l| l.1).fold(f64::NEG_INFINITY, f64::max);
        // After that, a short overshoot in a lossy copy costs less than a quieter song.
        // Nor is it worth going under the level services play songs at.
        let spare = if level >= PLAYBACK_LUFS - 0.5 { level - PLAYBACK_LUFS } else { f64::INFINITY };
        let down = (worst + 0.1).min(peak - ROOM_ENOUGH).min(spare);
        if worst <= 0.0 || a.ceiling.is_some() || down < 0.05 {
            return Ok(0.0);
        }
        for_codecs += down;
        Ok(down)
    })?;
    let level = out.report.output.integrated_lufs.map(|l| l + for_level + for_codecs);
    let note = stopped.map(|t| short_of(t, level, &fitted));
    let mut checks = checks(d, song, f.recipe, &out, note, (&lossy, a.ceiling), &f.already_mastered)?;
    if let Some(louder) = held {
        let detail = format!("They heard {louder}, which is louder, and chose {}, so this file isn't louder than that. (For the usual level here: change with --sound louder first)", f.version);
        checks.push(Check { what: "level kept", result: "note", detail });
    }
    if d.limiter && !song.hands_off() {
        checks.extend(against_chosen(f, &out)?);
    }
    if d.key == "vinyl" {
        checks.extend(vinyl_checks(&out.audio, phase, a.side_minutes));
    }
    if d.key == "streaming" && out.audio.seconds() >= 60.0 {
        let start = loudest_passage(&out.audio, 30.0)?.0 as f64 / out.audio.rate() as f64;
        let detail = format!("The loudest 30 seconds start at {}. If that's the hook, give your distributor that time as the preview start.", clock(start));
        checks.push(Check { what: "preview", result: "note", detail });
    }
    if f.silence >= 3.0 {
        let detail = if a.trim_silence {
            format!("Cut {:.0} seconds of silence from the end.", f.silence - 1.0)
        } else {
            format!("It ends with {:.0} seconds of silence. (To cut it: --trim-silence)", f.silence)
        };
        checks.push(Check { what: "ending", result: "note", detail });
    }
    if d.sample_rate_hz.is_none() && source_hz > WORK_RATE {
        let detail = format!("Your mix is {} kHz and this file is 48 kHz.", source_hz as f64 / 1000.0);
        checks.push(Check { what: "sample rate", result: "note", detail });
    }
    if for_level >= 0.2 {
        let detail = format!("Made {for_level:.1} dB quieter, because Spotify asks for a little extra room on loud songs. Only the volume changed, not the sound. (To keep the level: --ceiling -1)");
        checks.push(Check { what: "headroom", result: "note", detail });
    }
    if for_codecs > 0.0 {
        let over = lossy.iter().map(|l| l.1).fold(f64::NEG_INFINITY, f64::max);
        let (level, peak) = (out.report.output.integrated_lufs, out.report.output.true_peak_dbtp);
        let stopped = if over < 0.05 {
            String::new()
        } else if peak.is_some_and(|p| p <= ROOM_ENOUGH + 0.05) {
            format!(" The worst copy still goes {over:.1} dB too high. It stopped there because its peaks are at -2 dB now, which is the room Spotify asks for, and going on would only make it quieter.")
        } else if level.is_some_and(|l| l <= PLAYBACK_LUFS + 0.05) {
            format!(" The worst copy still goes {over:.1} dB too high. It stopped there because any lower, it would play quieter than other songs.")
        } else {
            format!(" The worst copy still goes {over:.1} dB too high.")
        };
        let hear = if for_codecs < 0.5 {
            "That's too little to hear"
        } else {
            "Only the volume changed, not the sound"
        };
        let detail = format!("Made {for_codecs:.1} dB quieter, so it doesn't distort when an app makes a smaller copy of it, such as an MP3. {hear}.{stopped}");
        checks.push(Check { what: "headroom", result: "note", detail });
    }
    session::write(&dir.join(format!("recipes/{}.toml", d.key)), out.recipe.to_toml())?;
    let o = &out.report.output;
    let mut text = format!(
        "{:<13} {:>11} {:>11}  {}\n",
        d.name,
        unit(o.integrated_lufs, "LUFS"),
        unit(o.true_peak_dbtp, "dBTP"),
        file
    );
    for c in checks.iter().filter(|c| c.result != "ok") {
        text.push_str(&format!(
            "  {}: {}\n",
            if c.result == "warning" { "Warning" } else { "Note" },
            c.detail
        ));
    }
    text.push_str(&format!("  Tell them: {}\n", d.listen_for));
    let result = json!({
            "destination": d.key,
            "file": file,
            "recipe": format!("recipes/{}.toml", d.key),
            "measured": o,
            "format": format!("{} at {} Hz", format_name(d.format), out.audio.rate()),
            "pcm_sha256": out.audio.pcm_sha256(),
            "checks": checks,
            "listen_for": d.listen_for,
    });
    Ok((result, text))
}

pub fn finish(a: &FinishArgs) -> Result<Outcome> {
    if a.ceiling.is_some_and(|c| !(-20.0..=0.0).contains(&c)) {
        return Err(Error::invalid("bad_ceiling", "--ceiling must be between -20 and 0 dB"));
    }
    if a.side_minutes.is_some_and(|m| !(m > 0.0 && m <= 60.0)) {
        return Err(Error::invalid("bad_side_minutes", "--side-minutes must be between 0 and 60"));
    }
    let _held = session::my_turn(&a.song);
    let mut song = load(&a.song)?;
    let new_title = given_title(&a.title).filter(|t| *t != song.title);
    let old_title = new_title.map(|t| std::mem::replace(&mut song.title, t));
    let keys = if a.destinations.is_empty() { &song.destinations } else { &a.destinations };
    let mut dests: Vec<Destination> = Vec::new();
    for k in keys {
        let d = destination::find(k)?;
        if !dests.contains(&d) {
            dests.push(d);
        }
    }
    if a.side_minutes.is_some() && !dests.iter().any(|d| d.key == "vinyl") {
        return Err(Error::invalid("vinyl_only", "--side-minutes is for vinyl").hint("Add --for vinyl."));
    }
    let version = song.to_finish(a.version.as_deref())?.name.clone();
    let (_, recipe) = version_recipe(&a.song, &version)?;
    let b = backend()?;
    let mut mix = open_source(&a.song, &song, &*b)?;
    mix.repair(&*b, &recipe)?;
    let silence = ending(&mix.audio).silence_seconds;
    if a.trim_silence && silence > 1.0 {
        let keep = mix.audio.frames() - ((silence - 1.0) * mix.audio.rate() as f64) as usize;
        mix.audio = mix.audio.slice(0, keep);
    }
    let m = &mix.source.measured;
    let point = starting_point(&mix.audio, m.integrated_lufs, m.true_peak_dbtp);
    let folder = (1..)
        .map(|n| if n == 1 { "final".to_string() } else { format!("final-{n}") })
        .find(|f| !a.song.join(f).exists())
        .expect("some name is free");
    let st = Staging::new(&a.song.join(&folder))?;
    st.dir("recipes")?;
    let heard = heard(&a.song, &song, &version)?;
    let all = Finishing {
        a,
        heard_louder: heard_louder(&a.song, &song, &version, &heard.this),
        version: &version,
        chosen: heard.this,
        song: &song,
        mix: &mix,
        recipe: &recipe,
        silence,
        already_mastered: point.already_mastered,
    };
    // A few at a time: each one holds several copies of the song in memory.
    let room = (1000.0 / mix.audio.seconds().max(1.0)) as usize;
    let at_once = std::thread::available_parallelism().map_or(1, |n| n.get()).min(3).min(room.max(1));
    let (mut files, mut text) = (Vec::new(), String::new());
    for some in dests.chunks(at_once) {
        let made: Vec<Result<(Value, String)>> = std::thread::scope(|s| {
            let (all, b, dir) = (&all, &*b, st.path());
            let jobs: Vec<_> = some.iter().map(|d| s.spawn(move || finish_one(all, b, d, dir))).collect();
            jobs.into_iter().map(|j| j.join().expect("finishing thread")).collect()
        });
        for one in made {
            let (file, lines) = one?;
            files.push(file);
            text.push_str(&lines);
        }
    }
    let mut body = json!({
        "source_sha256": song.source.sha256,
        "title": song.title,
        "version": version,
        "files": files,
        "artifacts": {"result": "result.json"},
    });
    session::write(
        &st.path().join("result.json"),
        session::pretty(&crate::envelope("finish", "ok", body.clone())),
    )?;
    still_the_same(&a.song, &song)?;
    // A second copy of the same files would only leave them wondering which one to use.
    let mut earlier = song.finished.iter().map(|f| &f.folder);
    let same = earlier.find(|f| same_files(st.path(), &a.song.join(f), &version, &files)).cloned();
    let dir = match &same {
        // The checks can be new: another side length, or FFmpeg that wasn't there before.
        Some(folder) => {
            let dir = a.song.join(folder);
            // It may have been made for other places too, and those keep their checks.
            let mut kept: Value = session::read_json(&dir.join("result.json"))?;
            for old in kept["files"].as_array_mut().into_iter().flatten() {
                if let Some(new) = files.iter().find(|new| new["file"] == old["file"]) {
                    *old = new.clone();
                }
            }
            let staged = st.path().join("result.json");
            session::write(&staged, session::pretty(&kept))?;
            std::fs::rename(staged, dir.join("result.json")).ok();
            dir
        }
        None => st.finish()?,
    };
    // It's easy to forget by now, and it's in the finished files too. A lossy copy was their choice.
    let still = |f: &&Finding| !repaired(&recipe, f) && f.fault.as_deref() != Some("lossy copy");
    let mut notes: Vec<String> = song
        .faults
        .iter()
        .filter(still)
        .map(|f| format!("Still in the finished files: {}", f.text))
        .collect();
    notes.extend(song.like.as_ref().and_then(|l| l.same_names(&a.song, &files, &dir)));
    notes.extend(mix.wrong_flip()?);
    notes.extend(cut_off(&mix.audio, mix.source.measured.integrated_lufs));
    // The files for social media and clubs have a check of their own for this.
    let checked = dests.iter().any(|d| ["social", "club"].contains(&d.key));
    let fades = fades_in_mono(&heard.original.overall).and(fades_in_mono(&all.chosen.overall));
    if let Some(lost) = fades.filter(|_| !checked) {
        notes.push(format!(
            "It loses {lost:.1} dB when played in mono, so parts at the sides will fade there."
        ));
    }
    if let Some(same) = &same {
        notes.push(format!(
            "Nothing has changed since {}, so {} already there and nothing new was made.",
            same,
            if files.len() == 1 { "this file is" } else { "these files are" }
        ));
    } else {
        song.finished.push(Finished {
            folder: folder.clone(),
            version: version.clone(),
            destinations: dests.iter().map(|d| d.key.to_string()).collect(),
        });
    }
    if let (Some(old), Some(earlier)) = (&old_title, song.finished.iter().rev().nth(1)) {
        if same.is_none() {
            notes.push(format!("The earlier files, in {}, still have the old name, {old}.", earlier.folder));
        }
    }
    // Finishing one they'd passed over, such as for vinyl, doesn't change what they chose.
    let new = |p: &Picked| song.versions.iter().skip(p.of).any(|v| v.name == version);
    let other = song.picked.as_ref().filter(|p| p.version != version && !new(p)).map(|p| p.version.clone());
    if a.version.is_some() && other.is_none() {
        if let Some(p) = song.picked.as_ref().filter(|p| p.version != version) {
            notes.push(format!("They'd chosen {}. Now {version} is saved as the one they chose.", p.version));
        }
        song.pick(version.clone(), None, vec![]);
    }
    if same.is_some() {
        save(&a.song, &mut song)?;
    } else {
        save_with(&a.song, &mut song, &folder)?;
    }
    body["run_dir"] = json!(dir);
    if old_title.is_some() {
        // The new name is saved by now. Only the page still needs it.
        if let Err(e) = write_page(&a.song, &song, &*b, None, song.on_page()) {
            notes.push(format!("The listening page doesn't show the new name yet: {}", e.message));
        }
    }
    if let Some(p) = other {
        notes.push(format!("They chose {p}, and this is {version}. {p} stays the one they chose. If they changed their mind, save it with pick."));
    }
    notes.iter().for_each(|n| text.push_str(&format!("Note: {n}\n")));
    if !notes.is_empty() {
        body["warnings"] = json!(notes);
    }
    let saved = if same.is_some() { "Already" } else { "Saved" };
    text.push_str(&format!("Made from {version}. {saved} in {}", dir.display()));
    Ok(Outcome { body, text, partial: false })
}

/// Whether a recipe takes care of a fault in the file.
fn repaired(r: &Recipe, f: &Finding) -> bool {
    match f.fault.as_deref() {
        Some("clipping") => r.declip.enabled,
        Some("upside down") => r.flip.enabled && whole_side(f),
        Some("constant offset") => r.eq.enabled && r.eq.low_cut_hz > 0.0,
        _ => false,
    }
}

/// Whether an earlier finish already made every one of these files, from the same version with the same
/// settings, and nobody has touched them since.
fn same_files(new: &Path, old: &Path, version: &str, files: &[Value]) -> bool {
    let made_from = |r: Value| r["version"] == version;
    let equal = |name: &Value| {
        let read = |dir: &Path| std::fs::read(dir.join(name.as_str()?)).ok();
        read(new).is_some_and(|bytes| read(old) == Some(bytes))
    };
    session::read_json(&old.join("result.json")).is_ok_and(made_from)
        && files.iter().all(|f| equal(&f["recipe"]) && equal(&f["file"]))
}

fn checks(
    d: &Destination,
    song: &Song,
    version: &Recipe,
    out: &Rendered,
    level_note: Option<String>,
    (lossy, their_ceiling): (&[(Codec, f64)], Option<f64>),
    already_mastered: &str,
) -> Result<Vec<Check>> {
    let mut c = Vec::new();
    let mut add = |what, result, detail: String| c.push(Check { what, result, detail });
    let o = &out.report.output;
    let level = o.integrated_lufs.unwrap_or(f64::NEG_INFINITY);
    match (&level_note, d.target_lufs) {
        (Some(n), _) => add("loudness", "note", n.clone()),
        (None, None) => add(
            "loudness",
            "ok",
            format!(
                "{level:.1} LUFS. No limiting, and no level added, because the cutting engineer sets it."
            ),
        ),
        (None, Some(_)) if song.hands_off() => {
            let same = if version.active_effects().is_empty() {
                " Your sound and dynamics are unchanged."
            } else {
                ""
            };
            add("loudness", "ok", format!("{level:.1} LUFS.{same}"))
        }
        (None, Some(_)) => add("loudness", "ok", format!("{level:.1} LUFS.")),
    }
    let peak = o.true_peak_dbtp.unwrap_or(f64::NEG_INFINITY);
    let fine = out.report.delivery.meets_ceiling == Some(true);
    add("peaks", if fine { "ok" } else { "warning" }, format!("Highest peak is {peak:.1} dB."));
    for (codec, p) in lossy {
        let (result, detail) = if *p > 0.0 {
            // The odd peak a little over is hard to hear, and they may have chosen it.
            let small = *p <= 1.5;
            let more = if small {
                "You're unlikely to hear it."
            } else {
                "It may distort. (For more room: --ceiling -3)"
            };
            (
                if small || their_ceiling.is_some() { "note" } else { "warning" },
                format!("As {}, its highest peaks go {p:.1} dB too high. {more}", codec.name()),
            )
        } else {
            ("ok", format!("After {}, peaks reach {p:.1} dB.", codec.name()))
        };
        add("lossy copy", result, detail);
    }
    if lossy.is_empty() && !d.codecs.is_empty() {
        let detail =
            "Lossy copies weren't checked. That needs FFmpeg, and it isn't here or didn't work.".to_string();
        add("lossy copy", "note", detail);
    }
    if ["social", "club"].contains(&d.key) {
        let mono = loudness(&folded_to_mono(&out.audio))?.unwrap_or(f64::NEG_INFINITY);
        let lost = level - mono;
        // Anything panned hard loses 3 dB. Losing more means the sides cancel.
        let bands: Vec<_> = lost_in_mono(&out.audio).into_iter().filter(|b| b.1 > 3.0).collect();
        let parts = list(bands.iter().map(|(name, db)| format!("the {name} by {db:.1} dB")));
        let result = match lost > 3.0 || bands.iter().any(|b| b.1 >= 6.0) {
            true => "warning",
            false if bands.is_empty() => "ok",
            false => "note",
        };
        let detail = if bands.is_empty() {
            format!("It loses {:.1} LU on one speaker.", lost.max(0.0))
        } else {
            format!("On one speaker, some of the sound cancels: {parts}. Listen in mono for a part that goes missing.")
        };
        add("mono", result, detail);
    }
    if d.key == "streaming" {
        let (result, detail) = playback(level, peak);
        add("playback level", result, detail);
    }
    if d.key == "social" {
        add(
            "which file to use",
            "note",
            "This file is for videos you upload yourself. The song people pick inside Instagram, TikTok or Shorts is your streaming master, sent by your distributor.".into(),
        );
        let small = high_passed(&high_passed(&out.audio, 200.0), 200.0);
        let lost = level - loudness(&small)?.unwrap_or(f64::NEG_INFINITY);
        if lost > 3.0 {
            add(
                "phone speaker",
                "warning",
                format!("{lost:.1} LU of its loudness is bass that phone speakers barely play."),
            );
        } else {
            add("phone speaker", "ok", format!("Only {:.1} LU of its loudness is deep bass.", lost.max(0.0)));
        }
    }
    if d.key == "vinyl" {
        if already_mastered != "no" || song.hands_off() {
            add(
                "limiting",
                "warning",
                "The source already looks limited. Cutting engineers prefer a version without a limiter, if there is one.".into(),
            );
        }
        if version.clipper.enabled {
            add("clipping", "note", "Left out the clipping, which doesn't suit vinyl.".into());
        }
    }
    Ok(c)
}
