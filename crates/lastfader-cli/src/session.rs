//! Saved runs on disk: finding takes, checking the original, writing folders safely.
use lastfader::audio::{file_sha256, WavInfo};
use lastfader::render::Report;
use lastfader::{Error, Measurement, Recipe, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
    if path.join("run.json").is_file() {
        let run: Run = read_json(&path.join("run.json"))?;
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
    let run: Run = read_json(&dir.join("run.json"))?;
    let want = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let found = run.candidates.iter().find(|c| c.label.eq_ignore_ascii_case(&want) || c.id == want).cloned();
    let Some(c) = found else {
        let have: Vec<_> = run.candidates.iter().map(|c| c.label.as_str()).collect();
        return Err(Error::invalid("take_not_found", format!("{} has no take '{want}'", dir.display()))
            .hint(format!("It has: {}", have.join(", "))));
    };
    Ok((dir.to_path_buf(), run, vec![c]))
}

/// Finds the original and refuses anything but the exact same file.
pub fn locate_source(run: &Run, override_path: Option<&Path>) -> Result<PathBuf> {
    let path = override_path.unwrap_or(&run.source.path);
    if !path.is_file() {
        return Err(Error::invalid(
            "original_missing",
            format!("the original mix is not at {}", path.display()),
        )
        .hint("Point to it with --input."));
    }
    if file_sha256(path)? != run.source.sha256 {
        return Err(Error::invalid(
            "original_changed",
            format!("{} is not the file these takes were made from", path.display()),
        )
        .hint("Point to the unchanged original with --input."));
    }
    Ok(path.to_path_buf())
}

pub fn load_recipe(dir: &Path, c: &Candidate) -> Result<Recipe> {
    let path = dir.join(&c.recipe);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| Error::invalid("unreadable_file", format!("cannot read {}: {e}", path.display())))?;
    Recipe::from_toml(&text)
}

/// A folder that appears under its real name only once it's complete.
pub struct Staging {
    tmp: PathBuf,
    out: PathBuf,
    done: bool,
}

impl Staging {
    pub fn new(out: &Path) -> Result<Self> {
        if out.exists() {
            return Err(Error::invalid("output_exists", format!("{} already exists", out.display()))
                .hint("Choose a new folder with --out. Earlier results are never overwritten."));
        }
        let name = out
            .file_name()
            .ok_or_else(|| Error::invalid("bad_output", "--out needs a folder name"))?
            .to_string_lossy()
            .into_owned();
        let tmp = out.with_file_name(format!("{name}.partial-{}", std::process::id()));
        std::fs::create_dir_all(&tmp)
            .map_err(|e| Error::runtime("write_failed", format!("cannot create {}: {e}", tmp.display())))?;
        Ok(Self { tmp, out: out.to_path_buf(), done: false })
    }
    pub fn path(&self) -> &Path {
        &self.tmp
    }
    pub fn dir(&self, name: &str) -> Result<PathBuf> {
        let d = self.tmp.join(name);
        std::fs::create_dir_all(&d).map_err(|e| Error::runtime("write_failed", e.to_string()))?;
        Ok(d)
    }
    pub fn finish(mut self) -> Result<PathBuf> {
        std::fs::rename(&self.tmp, &self.out).map_err(|e| {
            Error::runtime("write_failed", format!("cannot create {}: {e}", self.out.display()))
        })?;
        self.done = true;
        Ok(self.out.clone())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_dir_all(&self.tmp);
        }
    }
}
