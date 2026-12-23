mod compare;
#[cfg(feature = "prototype-ffmpeg")]
mod ffmpeg;
mod reveal;
mod session;
mod takes;

use clap::{Args, Parser, Subcommand};
use lastfader::error::Kind;
use lastfader::{Backend, Result};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "lastfader",
    version,
    about = "Make versions of a mix, compare them blind, and change one thing at a time.",
    after_help = "Typical session:\n  lastfader render mix.wav --variations 5 --out takes --json\n  lastfader compare takes --blind --out listen --json\n  (open listen/index.html and choose a number)\n  lastfader reveal listen --pick 3 --json\n  lastfader revise takes/B --set compressor.ratio=1.75 --out gentler --json\n  lastfader compare takes/B gentler/A --blind --passage-from listen --identify less-compression --trials 5 --out review --json\n  lastfader reveal review --picks 21121 --heard yes --json\n\nEvery command writes to a new folder and never changes your original.\nExit codes: 0 ok, 2 invalid input, 3 no result, 4 runtime failure, 5 partial batch."
)]
struct Cli {
    /// Print one JSON object on stdout, including for errors.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Measure a stereo WAV: loudness, peaks and its loudest passage.
    #[command(after_help = "Example:\n  lastfader analyze mix.wav --json")]
    Analyze { input: PathBuf },
    /// Render takes of a mix: the five starting sounds, or one recipe.
    #[command(
        after_help = "Examples:\n  lastfader render mix.wav --variations 5 --out takes --json\n  lastfader render mix.wav --recipe takes/recipes/0002.toml --out replay --json\n\nInput: stereo WAV at 44.1 or 48 kHz. Output: 48 kHz, 24-bit, -1 dB true-peak ceiling unless the recipe says otherwise."
    )]
    Render(RenderArgs),
    /// Change settings on a saved take and render again from the original mix.
    #[command(
        after_help = "Example:\n  lastfader revise takes/B --set compressor.ratio=1.75 --out gentler --json\n\ntakes/B means take B in the takes folder. The new take is A in the new folder."
    )]
    Revise(ReviseArgs),
    /// Build an offline listening page with every version matched in volume.
    #[command(
        after_help = "Examples:\n  lastfader compare takes --blind --out listen --json\n  lastfader compare takes/B gentler/A --blind --passage-from listen --identify less-compression --trials 5 --out review --json\n\nA whole folder includes the original. Add --include-original when naming single takes."
    )]
    Compare(CompareArgs),
    /// Save a choice from a listening page and show what it was.
    #[command(
        after_help = "Examples:\n  lastfader reveal listen --pick 3 --json\n  lastfader reveal listen --pick tie --json\n  lastfader reveal review --picks 21121 --heard yes --json"
    )]
    Reveal(RevealArgs),
    /// Write synthetic test audio.
    #[command(after_help = "Example:\n  lastfader fixtures --out private/fixtures --seed 42")]
    Fixtures {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
}

#[derive(Args)]
pub struct RenderArgs {
    pub input: PathBuf,
    /// How many of the starting sounds to render (1 to 5).
    #[arg(long, conflicts_with = "recipe", required_unless_present = "recipe")]
    pub variations: Option<usize>,
    /// Render this recipe instead.
    #[arg(long)]
    pub recipe: Option<PathBuf>,
    /// Allow a recipe saved for one mix to run on another.
    #[arg(long, requires = "recipe")]
    pub allow_different_source: bool,
    #[arg(long)]
    pub out: PathBuf,
}

#[derive(Args)]
pub struct ReviseArgs {
    /// A saved take, such as takes/B.
    pub take: PathBuf,
    /// A setting to change, such as compressor.ratio=1.75. Repeatable.
    #[arg(long = "set", required = true, value_name = "SETTING=VALUE")]
    pub set: Vec<String>,
    /// The original mix, if it has moved.
    #[arg(long)]
    pub input: Option<PathBuf>,
    #[arg(long)]
    pub out: PathBuf,
}

#[derive(Args)]
pub struct CompareArgs {
    /// A folder of takes, or single takes such as takes/B.
    #[arg(required = true)]
    pub takes: Vec<PathBuf>,
    /// Hide names behind shuffled numbers.
    #[arg(long)]
    pub blind: bool,
    /// Add the original when naming single takes.
    #[arg(long)]
    pub include_original: bool,
    /// Passage start in seconds. Default: the loudest passage of the original.
    #[arg(long)]
    pub start: Option<f64>,
    /// Passage length in seconds.
    #[arg(long, default_value_t = 30.0)]
    pub duration: f64,
    /// Reuse the passage from an earlier listening page.
    #[arg(long, conflicts_with = "start")]
    pub passage_from: Option<PathBuf>,
    /// Test whether a change can be heard. Needs exactly two takes.
    #[arg(long, value_enum, requires = "blind", conflicts_with = "include_original")]
    pub identify: Option<Identify>,
    /// Rounds in an --identify test.
    #[arg(long, default_value_t = 5, requires = "identify")]
    pub trials: usize,
    /// The original mix, if it has moved.
    #[arg(long)]
    pub input: Option<PathBuf>,
    #[arg(long)]
    pub out: PathBuf,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Identify {
    LessCompression,
}

#[derive(Args)]
pub struct RevealArgs {
    /// A folder made by compare.
    pub page: PathBuf,
    /// A number from the page, or tie, neither or skip.
    #[arg(long, conflicts_with = "picks", required_unless_present = "picks")]
    pub pick: Option<String>,
    /// The digits from an --identify test.
    #[arg(long)]
    pub picks: Option<String>,
    /// Whether the listener heard the change, said before seeing the score.
    #[arg(long, value_enum, requires = "picks")]
    pub heard: Option<Heard>,
}

#[derive(Clone, Copy, PartialEq, clap::ValueEnum)]
pub enum Heard {
    Yes,
    Guessing,
    Unsure,
}

/// A finished command: its JSON result and a short text version.
pub struct Outcome {
    pub body: Value,
    pub text: String,
    pub partial: bool,
}

#[cfg(feature = "prototype-ffmpeg")]
pub fn backend() -> Result<Box<dyn Backend>> {
    Ok(Box::new(ffmpeg::Ffmpeg::find()?))
}
#[cfg(not(feature = "prototype-ffmpeg"))]
pub fn backend() -> Result<Box<dyn Backend>> {
    Err(lastfader::Error::runtime("backend_unavailable", "this build has no audio effects yet")
        .hint("Build with --features prototype-ffmpeg. Saved takes and listening pages still work."))
}

fn envelope(command: &str, status: &str, body: Value) -> Value {
    let mut v = json!({
        "schema_version": lastfader::SCHEMA_VERSION,
        "tool_version": env!("CARGO_PKG_VERSION"),
        "command": command,
        "status": status,
        "run_dir": null,
        "source_sha256": null,
        "artifacts": {},
        "candidates": [],
        "warnings": [],
        "error": null,
    });
    if let (Some(v), Value::Object(b)) = (v.as_object_mut(), body) {
        v.extend(b);
    }
    v
}

fn main() {
    let wants_json = std::env::args_os().any(|a| a == "--json");
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) if wants_json && e.use_stderr() => {
            let text = e.to_string();
            let first = text.split("\n\n").next().unwrap_or("").trim_start_matches("error: ");
            let first = first.split_whitespace().collect::<Vec<_>>().join(" ");
            let error =
                json!({"code": "bad_arguments", "message": first, "hint": "Run the command with --help."});
            println!("{}", envelope("unknown", "invalid", json!({ "error": error })));
            std::process::exit(2);
        }
        Err(e) => e.exit(),
    };
    let (name, result) = match &cli.command {
        Cmd::Analyze { input } => ("analyze", takes::analyze(input)),
        Cmd::Render(a) => ("render", takes::render(a)),
        Cmd::Revise(a) => ("revise", takes::revise(a)),
        Cmd::Compare(a) => ("compare", compare::compare(a)),
        Cmd::Reveal(a) => ("reveal", reveal::reveal(a)),
        Cmd::Fixtures { out, seed } => ("fixtures", takes::fixtures(out, *seed)),
    };
    std::process::exit(match result {
        Ok(o) => {
            let status = if o.partial { "partial" } else { "ok" };
            if cli.json {
                println!("{}", envelope(name, status, o.body));
            } else {
                println!("{}", o.text);
            }
            if o.partial {
                5
            } else {
                0
            }
        }
        Err(e) => {
            let (status, code) = match e.kind {
                Kind::Invalid => ("invalid", 2),
                Kind::NoResult => ("no_result", 3),
                Kind::Runtime => ("error", 4),
            };
            if cli.json {
                let error = json!({"code": e.code, "message": e.message, "hint": e.hint});
                println!("{}", envelope(name, status, json!({ "error": error })));
            } else {
                eprintln!("{}", e.message);
                if let Some(h) = e.hint {
                    eprintln!("{h}");
                }
            }
            code
        }
    });
}
