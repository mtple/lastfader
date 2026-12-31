//! Saved runs on disk: finding takes, checking the original, writing folders safely.
use crate::given::{Given, Keep, Work};
use lastfader::audio::{file_sha256, WavInfo};
use lastfader::render::Report;
use lastfader::{Error, Measurement, Recipe, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    /// A, B, C and so on. Stable within a run.
    pub label: String,
    pub name: String,
    pub effects: Vec<String>,
    pub recipe: String,
    pub audio: String,
    pub trace: Option<String>,
    pub pcm_sha256: String,
    pub report: Report,
}

/// run.json. Private: it holds the path to the original.
#[derive(Clone, Serialize, Deserialize)]
pub struct Run {
    pub schema_version: u32,
    pub tool_version: String,
    pub created_unix: u64,
    pub source: Source,
    pub backend: String,
    pub backend_version: String,
    pub meter: String,
    pub platform: String,
    pub parent: Option<String>,
    pub candidates: Vec<Candidate>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Source {
    pub path: PathBuf,
    pub sha256: String,
    pub format: WavInfo,
    pub measured: Measurement,
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::invalid("unreadable_file", format!("cannot read {}: {e}", path.display())))?;
    serde_json::from_str(&text)
        .map_err(|e| Error::invalid("damaged_file", format!("{} is not valid: {e}", path.display())))
}

pub fn write(path: &Path, text: impl AsRef<[u8]>) -> Result<()> {
    std::fs::write(path, text)
        .map_err(|e| Error::runtime("write_failed", format!("cannot write {}: {e}", path.display())))
}

pub fn pretty(v: &impl Serialize) -> String {
    serde_json::to_string_pretty(v).expect("serializable") + "\n"
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn platform() -> String {
    format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS)
}

/// Loads a run and picks the takes a path refers to: `takes` or `takes/B`.
pub fn load(path: &Path) -> Result<(PathBuf, Run, Vec<Candidate>)> {
    let open = |file: PathBuf| -> Result<Run> {
        let run: Run = read_json(&file)?;
        if run.candidates.is_empty() {
            return Err(Error::invalid("damaged_file", format!("{} lists no takes", file.display())));
        }
        Ok(run)
    };
    if path.join("run.json").is_file() {
        let run = open(path.join("run.json"))?;
        let all = run.candidates.clone();
        return Ok((path.to_path_buf(), run, all));
    }
    let dir = match path.parent() {
        Some(p) if p.as_os_str().is_empty() => Path::new("."),
        Some(p) => p,
        None => path,
    };
    if !dir.join("run.json").is_file() {
        return Err(Error::invalid("run_not_found", format!("no saved takes at {}", path.display()))
            .hint("Use a folder made by render or revise, or a take inside it such as takes/B."));
    }
    let run = open(dir.join("run.json"))?;
    let want = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let found = run.candidates.iter().find(|c| c.label.eq_ignore_ascii_case(&want) || c.id == want).cloned();
    let Some(c) = found else {
        let have: Vec<_> = run.candidates.iter().map(|c| c.label.as_str()).collect();
        return Err(Error::invalid("take_not_found", format!("{} has no take '{want}'", dir.display()))
            .hint(format!("It has: {}", have.join(", "))));
    };
    Ok((dir.to_path_buf(), run, vec![c]))
}

/// Finds the original of the takes in `dir`, and refuses anything but the exact same file. A file
/// that isn't a WAV was saved as one, and that WAV is with the takes or the song they belong to.
/// `keep` is for one that's given again.
pub fn locate_source(
    dir: &Path,
    run: &Run,
    override_path: Option<&Path>,
    keep: Option<Keep>,
) -> Result<Given> {
    let same = |p: &Path| file_sha256(p).is_ok_and(|sha| sha == run.source.sha256);
    let path = override_path.unwrap_or(&run.source.path);
    let given = Given::open(path, keep.filter(|_| override_path.is_some()), Work::Known);
    if let (None, false, Some(name)) = (override_path, path.is_file(), path.file_name()) {
        let song = dir.join("..");
        let near = [Some(dir.join(name)), song.join("song.json").is_file().then(|| song.join(name))];
        if let Some(found) = near.into_iter().flatten().find(|p| same(p)) {
            return Ok(found.into());
        }
    }
    if !path.is_file() {
        return Err(Error::invalid(
            "original_missing",
            format!("the original mix is not at {}", path.display()),
        )
        .hint("Point to it with --input."));
    }
    let given = given?;
    if !same(&given.wav) {
        return Err(Error::invalid(
            "original_changed",
            format!("{} is not the file these takes were made from", path.display()),
        )
        .hint("Point to the unchanged original with --input."));
    }
    Ok(given)
}

pub fn load_recipe(dir: &Path, c: &Candidate) -> Result<Recipe> {
    let path = dir.join(&c.recipe);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| Error::invalid("unreadable_file", format!("cannot read {}: {e}", path.display())))?;
    Recipe::from_toml(&text)
}

/// Some old names can't be written as text, so nothing could find the file again.
pub fn nameable(path: &Path) -> Result<()> {
    if path.to_str().is_some() {
        return Ok(());
    }
    let what = format!("{} has a character in its name that can't be saved", path.display());
    Err(Error::invalid("unsaveable_name", what).hint("Rename it, then try again."))
}

fn exists(out: &Path) -> Error {
    Error::invalid("output_exists", format!("{} already exists", out.display()))
        .hint("Choose a new folder with --out. Earlier results are never overwritten.")
}

/// Keeps other commands off a folder until it's dropped, or until this program ends in any way.
/// `None` where the system can't do that for folders, or when another command has it for longer
/// than `wait`. Then nothing is held.
fn hold(dir: &Path, wait: Duration) -> Option<File> {
    let folder = File::open(dir).ok()?;
    let start = Instant::now();
    let mut told = wait.is_zero();
    loop {
        match folder.try_lock() {
            Ok(()) => return Some(folder),
            Err(TryLockError::WouldBlock) if start.elapsed() < wait => {}
            Err(_) => return None,
        }
        if !told {
            eprintln!("Waiting for another command on {} to finish.", dir.display());
            told = true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// How long to wait for another command on the same song. One that takes longer is stuck or paused,
/// and nobody should be kept out of their own song by it.
const PATIENCE: Duration = Duration::from_secs(600);

/// Waits for its turn with a song, so two changes at once both get saved. Also clears away files
/// that a stopped command left half written.
pub fn my_turn(song: &Path) -> Option<File> {
    let held = hold(song, PATIENCE)?;
    for file in std::fs::read_dir(song).into_iter().flatten().flatten() {
        let name = file.file_name();
        if ["song", "listen", "mix", "my-master"].iter().any(|n| half_written(&name, n)) {
            let _ = std::fs::remove_file(file.path());
        }
    }
    Some(held)
}

/// Whether a command gave it that name while it was working on `of`. Those end in a number, and
/// anything else is the musician's own.
fn half_written(name: &OsStr, of: &str) -> bool {
    let rest = name.to_str().and_then(|n| n.strip_prefix(of)?.strip_prefix(".partial-"));
    rest.is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok())
}

/// Removes what earlier commands left behind when they were stopped while making this folder.
/// One that's still working holds its folder.
fn clear_abandoned(out: &Path, name: &str) {
    let beside = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    for left in std::fs::read_dir(beside).into_iter().flatten().flatten() {
        let ours = half_written(&left.file_name(), name);
        if let Some(_held) = ours.then(|| hold(&left.path(), Duration::ZERO)).flatten() {
            let _ = std::fs::remove_dir_all(left.path());
        }
    }
}

/// A folder that appears under its real name only once it's complete.
pub struct Staging {
    tmp: PathBuf,
    out: PathBuf,
    done: bool,
    /// Folders that weren't there before. They go too if this is given up.
    made: Vec<PathBuf>,
    _held: Option<File>,
}

impl Staging {
    pub fn new(out: &Path) -> Result<Self> {
        nameable(out)?;
        if out.exists() {
            return Err(exists(out));
        }
        let name = out
            .file_name()
            .ok_or_else(|| Error::invalid("bad_output", "--out needs a folder name"))?
            .to_string_lossy()
            .into_owned();
        clear_abandoned(out, &name);
        let tmp = out.with_file_name(format!("{name}.partial-{}", std::process::id()));
        let above = tmp.ancestors().skip(1).filter(|p| !p.as_os_str().is_empty());
        let made = above.take_while(|p| !p.exists()).map(Path::to_path_buf).collect();
        // Another command can clear it away before it's held. Then it's made again.
        let held = loop {
            std::fs::create_dir_all(&tmp).map_err(|e| {
                Error::runtime("write_failed", format!("cannot create {}: {e}", tmp.display()))
            })?;
            let held = hold(&tmp, Duration::from_secs(5));
            if tmp.is_dir() {
                break held;
            }
        };
        Ok(Self { _held: held, tmp, out: out.to_path_buf(), done: false, made })
    }
    pub fn path(&self) -> &Path {
        &self.tmp
    }
    /// Where to save the WAV of a file that isn't one.
    pub fn keep<'a>(&'a self, name: &'a str) -> Option<Keep<'a>> {
        Some(Keep { now: &self.tmp, later: &self.out, name })
    }
    pub fn dir(&self, name: &str) -> Result<PathBuf> {
        let d = self.tmp.join(name);
        std::fs::create_dir_all(&d).map_err(|e| Error::runtime("write_failed", e.to_string()))?;
        Ok(d)
    }
    pub fn finish(mut self) -> Result<PathBuf> {
        std::fs::rename(&self.tmp, &self.out).map_err(|e| match self.out.exists() {
            true => exists(&self.out),
            false => Error::runtime("write_failed", format!("cannot create {}: {e}", self.out.display())),
        })?;
        self.done = true;
        Ok(self.out.clone())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_dir_all(&self.tmp);
            // Only ones that are still empty.
            self.made.iter().for_each(|p| drop(std::fs::remove_dir(p)));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_kept_out_for_ever() {
        let t = tempfile::tempdir().unwrap();
        let wait = Duration::from_millis(300);
        let first = hold(t.path(), wait);
        assert!(first.is_some());
        // A stuck command keeps the others waiting, but not for longer than this.
        let start = Instant::now();
        assert!(hold(t.path(), wait).is_none());
        assert!(start.elapsed() >= wait && start.elapsed() < Duration::from_secs(20));
        // The next one gets it as soon as the first one ends.
        drop(first);
        assert!(hold(t.path(), Duration::ZERO).is_some());
        // Where nothing can be held, there's no wait.
        assert!(hold(&t.path().join("not there"), PATIENCE).is_none());
    }
}
