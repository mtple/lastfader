//! `start --like`: a new export of a song gets the settings of a version in an older folder.
//! Nothing is sized again. What belonged to the old file is checked against the new one.
use super::*;
use lastfader::relate::{in_step, starts_later};

/// Files this close in length can be the same export.
const SAME_LENGTH_SECONDS: f64 = 0.1;
/// How many places have to match before two files count as lined up.
const PLACES: usize = 8;
/// When the peaks stand out this much more, the limiter would work harder, so the level is found again.
const MORE_PEAKS_DB: f64 = 1.0;

/// Where the settings came from, in song.json.
#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Like {
    pub song: PathBuf,
    pub version: String,
    /// Whether both files have the same music at the same time.
    pub lined_up: bool,
    /// How many seconds later the same music starts in the new file, when nothing else is different.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub later: Option<f64>,
}

impl Like {
    /// The older folder, where it was or next to this one.
    fn folder(&self, dir: &Path) -> Option<PathBuf> {
        let near = self.song.file_name().map(|n| home(dir).join(n));
        // If this one got the old one's name since, it isn't the old one.
        let real = |p: &Path| std::fs::canonicalize(p).ok();
        let old = |p: &PathBuf| p.join("song.json").is_file() && real(p) != real(dir);
        [Some(self.song.clone()), near].into_iter().flatten().find(old)
    }
    /// The old version for the page, with what it is. It only helps when both play the same part, and the
    /// old one has at least half of that passage.
    pub fn audio(&self, dir: &Path, (start, len): (f64, f64)) -> Option<(String, Audio)> {
        let later = if self.lined_up { 0.0 } else { self.later? };
        let folder = self.folder(dir)?;
        let (d, _, takes) = session::load(&folder.join(&self.version)).ok()?;
        let name = format!("{} in {}, from the old mix", self.version, folder.file_name()?.to_string_lossy());
        let old = read_wav(&d.join(&takes[0].audio)).ok()?.0;
        let both = (start + len).min(later + old.seconds()) - start.max(later);
        if both < len / 2.0 {
            return None;
        }
        Some((name, if later == 0.0 { old } else { old.starting_at(-later) }))
    }
    /// Speaks up when the older folder has finished files with the same names, so nobody uploads those.
    pub fn same_names(&self, dir: &Path, files: &[Value], now: &Path) -> Option<String> {
        let folder = self.folder(dir)?;
        let finals = load(&folder).ok()?.finished.into_iter().rev().map(|f| folder.join(f.folder));
        let same =
            |f: &PathBuf| files.iter().any(|n| n["file"].as_str().is_some_and(|n| f.join(n).is_file()));
        let old = finals.into_iter().find(same)?;
        Some(format!(
            "The files in {} have the same names, and they're from the old mix. Upload the ones in {}. (To name them apart: --title)",
            short(&old),
            now.display()
        ))
    }
}

/// The older song, and the version whose settings are used.
pub(super) struct Old {
    pub dir: PathBuf,
    pub song: Song,
    pub recipe: Recipe,
    /// Which version it is, and why that one.
    pub which: String,
    version: Version,
    run: Run,
    audio: Audio,
}

/// The old settings, made to fit the new file.
pub(super) struct Fitted<'a> {
    old: &'a Old,
    pub from: Like,
    pub notes: Vec<String>,
    /// Whether the new file has the same recording, even if it starts later or is longer.
    pub same_song: bool,
    /// These stay when both files line up.
    pub sections: Option<Vec<Section>>,
    pub passage: Option<(f64, f64)>,
    pub was: Option<Before>,
    /// How much more the peaks stand out than in the old file.
    pub room_db: f64,
    recipe: Recipe,
    /// Whether the limiter can work exactly as hard as it did.
    keep_level: bool,
}

impl Old {
    pub fn open(dir: &Path, a: &StartArgs, b: &dyn Backend) -> Result<Old> {
        if !a.sound.is_empty() {
            let why = "--like makes the first version with the settings they had, so --sound has to wait";
            return Err(Error::invalid("like_with_sound", why)
                .hint("Start without --sound. Then use change for what should be different."));
        }
        let song = load(dir)?;
        let version = song.version(song.picked.as_ref().map(|p| p.version.as_str()))?.clone();
        let newest = &song.version(None)?.name;
        let (why, sure) = match &song.picked {
            Some(_) if song.settled().is_some() => (", the one they picked".into(), true),
            Some(_) => (format!(", the one they picked before {newest} was made"), false),
            None if song.versions.len() == 1 => (String::new(), true),
            None => (", the newest one, because no pick was saved there".into(), false),
        };
        let other = " If they mean another one, save it with pick there first, then start again.";
        let other = if sure { "" } else { other };
        let which = format!("Same settings as {} in {}{why}.{other}", version.name, dir.display());
        let (run, recipe) = version_recipe(dir, &version.name)?;
        let audio = prepare(b, &read_wav(&dir.join(&version.name).join(&run.candidates[0].audio))?.0)?;
        let dir = dir.to_path_buf();
        Ok(Old { dir, recipe, which, run, audio, version, song })
    }

    pub fn repairs(&self) -> bool {
        self.recipe.declip.enabled || self.recipe.flip.enabled
    }

    /// Their words about the old version, unless they said something new.
    pub fn words<'a>(&'a self, a: &'a StartArgs) -> (&'a Option<String>, &'a Option<String>) {
        if a.said.is_some() || a.meant.is_some() {
            (&a.said, &a.meant)
        } else {
            (&self.version.said, &self.version.meant)
        }
    }

    /// Every word and setting on the way to that version that was for the whole song, so that `=back`
    /// still works. A version has one place, so the words for a part can't go along.
    pub fn asked_for(&self, now: &Recipe) -> (Vec<String>, Option<Vec<String>>) {
        let mut line = self.song.line(&self.version.name);
        line.reverse();
        let whole = |v: &&Version, w: &str| v.at.is_empty() || sound::is_word(w, EVENER_BASS);
        let words = line.iter().flat_map(|v| v.sound.iter().filter(|w| whole(v, w)).cloned()).collect();
        let off = |s: &str| {
            s.starts_with("declip.") && !now.declip.enabled || s.starts_with("flip.") && !now.flip.enabled
        };
        let set = line.iter().flat_map(|v| v.set.iter().flatten().filter(|s| !off(s)).cloned());
        (words, Some(set.collect()))
    }

    pub fn fit(&self, b: &dyn Backend, mix: &mut Mix, a: &StartArgs) -> Result<Fitted<'_>> {
        let (was, is) = (&self.run.source, mix.source.clone());
        let same_file = was.sha256 == is.sha256;
        let mut recipe = self.recipe.clone();
        recipe.provenance = None;
        let mut notes = Vec::new();

        let nothing = mix.repair(b, &recipe)?.is_some();
        if !same_file && nothing {
            recipe.declip.enabled = false;
            notes.push("The old file was clipped, and its cut tops were rebuilt. This one isn't clipped, so that's off now.".into());
        }
        if !same_file && mix.wrong_flip()?.is_some() {
            recipe.flip.enabled = false;
            mix.flip(false);
            notes.push("One side of the old file was turned over. This one doesn't look upside down, so that's off now. If it does need it: --set flip.enabled=true with change.".into());
        }
        let repaired = (&recipe.declip, &recipe.flip) == (&self.recipe.declip, &self.recipe.flip);

        // Everything after this works as it did, because it gets the same level.
        let level = |s: &session::Source| s.measured.integrated_lufs.unwrap_or(0.0);
        let room = |s: &session::Source| s.measured.true_peak_dbtp.unwrap_or(0.0) - level(s);
        let quieter = ((level(was) - level(&is)) * 100.0).round() / 100.0;
        if quieter != 0.0 {
            let before = if recipe.trim.enabled { recipe.trim.gain_db } else { 0.0 };
            recipe.trim.enabled = true;
            recipe.trim.gain_db = ((before + quieter) * 100.0).round().clamp(-2400.0, 2400.0) / 100.0;
            let by = recipe.trim.gain_db - before;
            if quieter.abs() >= 0.5 {
                let (is, way) = if quieter > 0.0 { ("quieter", "up") } else { ("louder", "down") };
                notes.push(format!(
                    "This file is {:.1} dB {is} than the old one, so it's turned {way} by {} first, before the same settings.",
                    quieter.abs(),
                    if (by - quieter).abs() < 0.05 { "that much".into() } else { format!("{:.1} dB, the most there is,", by.abs()) }
                ));
            }
        }
        let rates = [&is, was].map(|s| s.format.sample_rate_hz as f64 / 1000.0);
        if rates[0] != rates[1] {
            notes.push(format!(
                "This file is {} kHz and the old one was {} kHz. Most finished files keep the rate of the mix, so ask if that's on purpose.",
                rates[0], rates[1]
            ));
        }

        let (old, new) = (&self.audio, &mix.audio);
        let longer = new.seconds() - self.song.length();
        let same_length = longer.abs() <= SAME_LENGTH_SECONDS;
        let places = (0..PLACES).map(|i| (i as f64 + 0.5) / PLACES as f64 * old.seconds());
        let all_match = |new: &Audio| {
            let found: Vec<bool> = places.clone().filter_map(|t| in_step(old, new, t)).collect();
            !found.is_empty() && found.iter().filter(|f| **f).count() * 4 >= found.len() * 3
        };
        let lined_up = same_file || same_length && all_match(new);
        let later = if lined_up { Some(0.0) } else { starts_later(old, new) };
        let differs = match later {
            None => "doesn't line up with the old one. It looks like another song, take or tempo".into(),
            Some(s) if s.abs() > 0.02 => {
                format!(
                    "starts {:.1} seconds {} than the old one",
                    s.abs(),
                    if s > 0.0 { "later" } else { "earlier" }
                )
            }
            Some(_) if same_length => "has other music in some places than the old one".into(),
            Some(_) => {
                let way = if longer > 0.0 { "longer" } else { "shorter" };
                format!("is {:.1} seconds {way} than the old one", longer.abs())
            }
        };
        let rides = std::mem::take(&mut recipe.rides);
        let mut left_out: Vec<String> = Vec::new();
        let mut moved: Vec<String> = Vec::new();
        for mut r in rides {
            let same = |by: f64| {
                let new = if by == 0.0 { new.clone() } else { new.starting_at(by) };
                let middle = (r.start_seconds + r.end_seconds) / 2.0;
                let found = [r.start_seconds, middle, r.end_seconds].map(|t| in_step(old, &new, t));
                found.contains(&Some(true)) && !found.contains(&Some(false))
            };
            if same_file || lined_up && same(0.0) {
                recipe.rides.push(r);
                continue;
            }
            let (from, to) = (r.start_seconds, r.end_seconds);
            let words = self.words_at(&r);
            if words.is_empty() {
                // Nearly all of it was taken back, so there's nothing to hear.
                continue;
            }
            let what = list(words.iter().cloned());
            let at = format!("{}-{}", exactly(from), exactly(to));
            let back = format!("lastfader change {} --at {at} --sound {}", quoted(&a.out), words.join(","));
            let found = later.filter(|s| !lined_up && from + s >= 0.0 && to + s <= new.seconds() && same(*s));
            let next = match found {
                Some(s) if s.abs() > 0.02 => {
                    moved.push(format!("{what} is from {} to {} here", exactly(from + s), exactly(to + s)));
                    (r.start_seconds, r.end_seconds) = (from + s, to + s);
                    recipe.rides.push(r);
                    continue;
                }
                Some(_) => format!("The music there is the same. To put it back: {back}"),
                None => format!("To put it back, ask where it is in this file, and use those times: lastfader change {} --at FROM-TO --sound {}", quoted(&a.out), words.join(",")),
            };
            let why = if lined_up { ", because the music there isn't the same" } else { "" };
            left_out.push(format!("Left out: {what} from {} to {}{why}. {next}", clock(from), clock(to)));
        }
        let whole = left_out.is_empty();
        if !lined_up {
            let then = match (whole, moved.is_empty()) {
                (true, true) => "The settings are the same.".to_string(),
                (true, false) => {
                    format!(
                        "The settings are the same, and what was done to one part moved along: {}.",
                        list(moved.into_iter())
                    )
                }
                (false, true) => "Some of what was done to one part was left out.".into(),
                (false, false) => {
                    format!(
                        "Some of what was done to one part was left out, and the rest moved along: {}.",
                        list(moved.into_iter())
                    )
                }
            };
            let name =
                if later.is_none() && a.title.is_none() { " It doesn't get the old title." } else { "" };
            notes.push(format!("This file {differs}.{name} {then}"));
        }
        notes.extend(left_out);

        let room_db = room(&is) - room(was);
        let sections = lined_up.then(|| {
            let mut all = self.song.sections.clone();
            all.iter_mut().rev().take(1).for_each(|s| s.end_seconds = new.seconds());
            all
        });
        let heard = heard(&self.dir, &self.song, &self.version.name).ok().filter(|_| lined_up && !same_file);
        let was = heard.map(|h| Before {
            name: format!("{} of the old mix", self.version.name),
            // Turning a side over or not belongs to the file, so it isn't something this version did.
            recipe: Recipe { flip: recipe.flip.clone(), ..self.recipe.clone() },
            heard: h.this,
        });
        let start = self.song.passage.0 + later.unwrap_or(0.0);
        let fits = start >= 0.0 && start + self.song.passage.1 <= new.seconds();
        let shift = later.filter(|s| !lined_up && whole && all_match(&new.starting_at(*s)));
        let song = std::fs::canonicalize(&self.dir).unwrap_or_else(|_| self.dir.clone());
        let same_level = recipe.trim.gain_db.abs() < 24.0 && room_db < MORE_PEAKS_DB;
        Ok(Fitted {
            old: self,
            same_song: later.is_some(),
            from: Like { song, version: self.version.name.clone(), lined_up, later: shift },
            notes,
            sections,
            passage: later.filter(|_| fits).map(|_| (start, self.song.passage.1)),
            was,
            room_db,
            keep_level: lined_up && whole && repaired && same_level && recipe.limiter.enabled,
            recipe,
        })
    }

    /// The words to get a part back, as they were first used there.
    fn words_at(&self, r: &Ride) -> Vec<String> {
        let at = (r.start_seconds, r.end_seconds);
        let mut words: Vec<String> = Vec::new();
        for b in r.bands.iter().filter(|b| b.gain_db.abs() >= 0.25) {
            let Some(word) = says_now(b) else { continue };
            let uses = self.song.uses(&self.version.name, word, Some(at));
            let text = uses.iter().flat_map(|v| &v.sound).find(|w| sound::is_word(w, word));
            let much = text.and_then(|t| t.split_once('=')).filter(|t| !t.1.contains("back"));
            let text = much.map_or(word.to_string(), |t| format!("{word}={}", t.1.trim()));
            if !words.contains(&text) {
                words.push(text);
            }
        }
        if r.gain_db != 0.0 {
            let word = if r.gain_db > 0.0 { "louder" } else { "quieter" };
            let db = (r.gain_db.abs().clamp(0.5, 3.0) * 10.0).round() / 10.0;
            words.push(format!("{word}={db}"));
        }
        words
    }
}

impl Fitted<'_> {
    /// Which version this is like, and what's on the page to compare it with.
    pub fn text(&self) -> String {
        let page = " The page also has that one, so they can hear what the new mix changed.";
        format!("{}{}", self.old.which, if self.was.is_some() { page } else { "" })
    }

    /// The recipe for the first version, and whether its level can stay as it is. A new destination or
    /// style sets its own.
    pub fn recipe_for(&self, song: &Song, dest: &Destination) -> (Recipe, bool) {
        let was = &self.old.song;
        let same = (&song.style, song.hands_off()) == (&was.style, was.hands_off());
        if same && was.destinations[0] == dest.key {
            return (self.recipe.clone(), self.keep_level);
        }
        let mut r = dest.apply(&self.recipe, song.hands_off(), usual_loudness(song), WORK_RATE);
        r.delivery.format = lastfader::Format::Pcm24;
        (r, false)
    }
}

/// A path from where they are, if it's in there.
pub(super) fn short(path: &Path) -> String {
    let here = std::env::current_dir().and_then(std::fs::canonicalize).unwrap_or_default();
    path.strip_prefix(here).unwrap_or(path).display().to_string()
}

/// A time to a tenth of a second, such as 1:10.5.
fn exactly(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    let rest = match tenths % 10 {
        0 => String::new(),
        t => format!(".{t}"),
    };
    format!("{}:{:02}{rest}", tenths / 600, tenths / 10 % 60)
}
