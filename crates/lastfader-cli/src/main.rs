mod compare;
mod did;
mod ffmpeg;
mod given;
mod reveal;
mod session;
mod song;
mod takes;

use clap::{Args, Parser, Subcommand};
use lastfader::error::Kind;
use lastfader::records::Record;
use lastfader::styles::{Range, ABOUT};
use lastfader::{Backend, Error, Result};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "lastfader",
    version,
    about = "Master a song by talking about how it sounds.",
    after_help = "Talking through a song with an agent:\n  lastfader guide                                      how an agent should work (read this first)\n  lastfader analyze mix.wav --json\n  lastfader start mix.wav --out mysong --for streaming,vinyl --sound warmer --json\n  lastfader change mysong --sound open --said \"the chorus feels small\" --json\n  lastfader finish mysong --json\n\nTesting sounds by ear:\n  render, revise, compare and reveal\n\nNothing is uploaded, and your original is never changed.\nExit codes: 0 ok, 2 invalid input, 3 no result, 4 runtime failure, 5 partial batch."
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
    /// How an agent should use Last Fader with a musician.
    Guide,
    /// A skill that tells an agent when and how to use Last Fader.
    #[command(
        after_help = "Examples:\n  lastfader skill                       Print it\n  lastfader skill --install              Add it to Claude Code, in ~/.claude/skills\n  lastfader skill --install ~/.hermes/skills  Add it to Hermes\n  lastfader skill --install some/folder  Add it to another agent's skills folder"
    )]
    Skill {
        /// Save it in a skills folder. Default: Claude Code's.
        #[arg(long, value_name = "FOLDER")]
        install: Option<Option<PathBuf>>,
    },
    /// Describe a song section by section, and spot one that's already mastered.
    #[command(
        after_help = "Examples:\n  lastfader analyze mix.wav --json\n  lastfader analyze mix.wav --style \"psychedelic rock\" --json\n  lastfader analyze mix.wav --against master.wav --json\n\n--against also says whether both files come from the same mix."
    )]
    Analyze {
        input: PathBuf,
        /// Another song to compare it with, as a whole.
        #[arg(long)]
        reference: Option<PathBuf>,
        /// Another mix or master of the same song, to compare section by section.
        #[arg(long)]
        against: Option<PathBuf>,
        /// Compare it with released records in a style, such as "psychedelic rock".
        #[arg(long)]
        style: Option<String>,
    },
    /// Look up what's known about a subject, with sources.
    #[command(
        after_help = "Examples:\n  lastfader facts vinyl bass --json\n  lastfader facts \"how much limiting do engineers use\" --json\n  lastfader facts motown\n\nIt covers how records were made and mastered since the 1920s, styles, formats, services, engineers' habits, and what people can hear."
    )]
    Facts {
        /// A subject, a question, a decade, a style or an engineer.
        #[arg(required = true)]
        about: Vec<String>,
        /// The most facts to show.
        #[arg(long, default_value_t = 8)]
        most: usize,
    },
    /// Look up how a famous record sounds and how it was made.
    #[command(
        after_help = "Examples:\n  lastfader like \"come together\" --json\n  lastfader like --sounds \"dry, warm\" --json\n  lastfader like 70s --sounds hazy\n  lastfader like\n\nWithout a name, it lists every record it knows."
    )]
    Like {
        /// Any part of the title, artist, album or year.
        name: Vec<String>,
        /// Find records described this way, such as "dry, warm".
        #[arg(long, value_name = "WORDS")]
        sounds: Option<String>,
    },
    /// Look up what musicians usually mean by something, and what to try first.
    #[command(
        after_help = "Examples:\n  lastfader means \"the chorus feels small\" --json\n  lastfader means \"it's dark\" --song mysong --json\n  lastfader means \"que suene más cálido\" --json\n\nEnglish, Spanish, French and Portuguese. With a song folder, it reads replies such as \"better, but still a bit\nmuddy\", \"too far\" and \"go back\" against what was tried. It says which parts it couldn't read. If you already\nunderstand them, trust that over the lookup."
    )]
    Means {
        /// The musician's own words.
        #[arg(required = true)]
        said: Vec<String>,
        /// The song they said it about: a song folder or a mix. Adds what its readings say, and what was tried.
        #[arg(long, value_name = "FOLDER OR FILE")]
        song: Option<PathBuf>,
    },
    /// What's normal for a style or a year: loudness, density, and what to look after.
    #[command(
        after_help = "Examples:\n  lastfader styles \"psychedelic rock\" --json\n  lastfader styles dnb\n  lastfader styles 1994\n  lastfader styles\n\nNear names and small typos are fine. Without a name, it lists every style."
    )]
    Styles {
        /// A style, or a year from 1983 to 2017.
        name: Vec<String>,
    },
    /// Start a song folder and make the first version.
    #[command(
        after_help = "Examples:\n  lastfader start mix.wav --out mysong --for streaming,vinyl --sound warmer --said \"warm, keep the snare\" --json\n  lastfader start new-export.wav --out mysong-2 --like mysong --json\n\nInput: a WAV or AIFF from 44.1 to 192 kHz. FLAC, MP3, M4A and Ogg work too if FFmpeg is installed.\nThe folder keeps every version, what was said about each, and a listening page."
    )]
    Start(StartArgs),
    /// Change how it sounds and save the result as a new version.
    #[command(
        after_help = "Examples:\n  lastfader change mysong --sound open --said \"the chorus feels small\" --meant \"less limiting\" --json\n  lastfader change mysong --from v1 --sound punchier=2,brighter --json\n  lastfader change mysong --at 4 --sound louder=0.5 --said \"the chorus should lift\" --json\n  lastfader change mysong --at 4 --sound less-harsh --said \"it bites in the chorus\" --json\n  lastfader change mysong --set compressor.attack_ms=40 --json\n\nSound words. Tone words fit themselves to the song. Add =little, =some or =lot for the size, =back\nto take back most of what a word did (or =back-little, =back-lot), or a number for a fixed step:\n  warmer brighter airier darker fuller heavier leaner clearer forward\n  less-harsh less-boxy less-nasal less-hollow evener-bass\n  smoother punchier tighter looser open wider narrower louder quieter"
    )]
    Change(ChangeArgs),
    /// Save which version they chose, so change and finish use it.
    #[command(after_help = "Example:\n  lastfader pick mysong v2 --said \"that's the one\" --json")]
    Pick(PickArgs),
    /// Show everything known about a song, for picking it up again.
    #[command(after_help = "Example:\n  lastfader status mysong --json")]
    Status { song: PathBuf },
    /// Rebuild the listening page, for another passage or other versions.
    #[command(
        after_help = "Examples:\n  lastfader listen mysong --start 1:10 --json\n  lastfader listen mysong --whole --json\n  lastfader listen mysong --versions v1,v3 --json"
    )]
    Listen(ListenArgs),
    /// Make and check the finished files for each destination.
    #[command(
        after_help = "Examples:\n  lastfader finish mysong --json\n  lastfader finish mysong --version v2 --for streaming,social,cd,vinyl,club,download --json\n  lastfader finish mysong --title \"Night Drive\" --json\n  lastfader finish mysong --ceiling -0.5 --json"
    )]
    Finish(FinishArgs),
    /// Render takes of a mix: the five starting sounds, or one recipe.
    #[command(
        after_help = "Examples:\n  lastfader render mix.wav --variations 5 --out takes --json\n  lastfader render mix.wav --recipe takes/recipes/0002.toml --out replay --json\n\nInput: a WAV or AIFF from 44.1 to 192 kHz. FLAC, MP3, M4A and Ogg work too if FFmpeg is installed.\nOutput: 48 kHz, 24-bit, -1 dB true-peak ceiling unless the recipe says otherwise."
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
pub struct PickArgs {
    pub song: PathBuf,
    /// The version they chose, such as v2.
    pub version: String,
    /// What they said about it, in their words.
    #[arg(long, allow_hyphen_values = true)]
    pub said: Option<String>,
    /// Another version they like just as much. It isn't counted as turned down.
    #[arg(long, value_name = "VERSION")]
    pub tie: Vec<String>,
}

#[derive(Args)]
pub struct StartArgs {
    pub input: PathBuf,
    /// The new song folder.
    #[arg(long)]
    pub out: PathBuf,
    /// An earlier song folder, for a new export of the same song. The first version gets exactly the settings
    /// of the one they picked there, or of the newest. The title, destinations and style stay too, unless
    /// you give others.
    #[arg(long, value_name = "FOLDER")]
    pub like: Option<PathBuf>,
    /// The song's name. Default: the file name.
    #[arg(long, allow_hyphen_values = true)]
    pub title: Option<String>,
    /// Where it's going: streaming, social, cd, vinyl, club, download. Default: streaming.
    #[arg(long = "for", value_delimiter = ',')]
    pub destinations: Vec<String>,
    /// How it should sound, such as warmer,punchier=2.
    #[arg(long, value_delimiter = ',')]
    pub sound: Vec<String>,
    /// What kind of file they say it is. "mastered" leaves the sound alone. Without this, it's
    /// treated as a mix, but carefully if it may be mastered.
    #[arg(long, value_enum)]
    pub starting_point: Option<StartingPoint>,
    /// The musician's own master of the same mix, to compare against.
    #[arg(long)]
    pub my_master: Option<PathBuf>,
    /// Another song whose sound they like.
    #[arg(long)]
    pub reference: Option<PathBuf>,
    /// The style of music, such as "psychedelic rock", to compare with released records.
    #[arg(long)]
    pub style: Option<String>,
    /// The musician's own words.
    #[arg(long, allow_hyphen_values = true)]
    pub said: Option<String>,
    /// What you took them to mean.
    #[arg(long, allow_hyphen_values = true)]
    pub meant: Option<String>,
}

#[derive(Clone, Copy, PartialEq, clap::ValueEnum, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartingPoint {
    Rough,
    Mix,
    Mastered,
}

#[derive(Args)]
pub struct ChangeArgs {
    pub song: PathBuf,
    /// Sound words, such as warmer,open=2.
    #[arg(long, value_delimiter = ',', required_unless_present = "set")]
    pub sound: Vec<String>,
    /// An exact setting, such as compressor.attack_ms=40. Repeatable.
    #[arg(long, value_name = "SETTING=VALUE")]
    pub set: Vec<String>,
    /// Only this part of the song: sections such as 4 or 2-3, or times such as 2:10-2:45. For louder,
    /// quieter and the tone words.
    #[arg(long, value_delimiter = ',', conflicts_with = "set")]
    pub at: Vec<String>,
    /// The version to change, or "original" to start over from the mix. Default: the one saved with pick,
    /// or the newest.
    #[arg(long)]
    pub from: Option<String>,
    /// The musician's own words.
    #[arg(long, allow_hyphen_values = true)]
    pub said: Option<String>,
    /// What you took them to mean.
    #[arg(long, allow_hyphen_values = true)]
    pub meant: Option<String>,
}

#[derive(Args)]
pub struct ListenArgs {
    pub song: PathBuf,
    /// Versions to include, such as v1,v3. Default: the newest, what it came from, and the one they chose.
    #[arg(long, value_delimiter = ',')]
    pub versions: Vec<String>,
    /// Where the page starts playing, such as 1:10 or 70.
    #[arg(long, value_name = "TIME", value_parser = time)]
    pub start: Option<f64>,
    /// How many seconds it plays, from 3 to 120. Default: 40.
    #[arg(long, value_name = "SECONDS")]
    pub duration: Option<f64>,
    /// Play the whole song this once. The page gets big: about 15 MB a minute for each version.
    #[arg(long, conflicts_with_all = ["start", "duration"])]
    pub whole: bool,
    /// Add the musician's own master of the same mix, to compare from now on.
    #[arg(long)]
    pub my_master: Option<PathBuf>,
}

/// Reads "1:10" or "70".
fn time(text: &str) -> std::result::Result<f64, String> {
    let parts = text.trim().split(':').map(|n| n.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0));
    let sum = parts.reduce(|sum, n| Some(sum? * 60.0 + n?)).flatten();
    sum.ok_or_else(|| "use a time such as 1:10, or seconds such as 70".into())
}

#[derive(Args)]
pub struct FinishArgs {
    pub song: PathBuf,
    /// The version they chose. Default: the one saved with pick, or the newest.
    #[arg(long)]
    pub version: Option<String>,
    /// Default: the destinations given at the start.
    #[arg(long = "for", value_delimiter = ',')]
    pub destinations: Vec<String>,
    /// The song's name, if it wasn't known at the start. It names the files and is kept from now on.
    #[arg(long, allow_hyphen_values = true)]
    pub title: Option<String>,
    /// Never go louder than the version they chose, even where the destination would.
    #[arg(long)]
    pub no_louder: bool,
    /// Cut long silence at the end down to one second.
    #[arg(long)]
    pub trim_silence: bool,
    /// How high peaks may go, in dB true peak, from -20 to 0. Default: what each destination suits.
    #[arg(long, value_name = "DBTP", allow_negative_numbers = true)]
    pub ceiling: Option<f64>,
    /// How long the longest side of the record will be, for vinyl.
    #[arg(long, value_name = "MINUTES")]
    pub side_minutes: Option<f64>,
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
    /// Where the passage starts, such as 1:10 or 70. Default: the loudest passage of the original.
    #[arg(long, value_name = "TIME", value_parser = time)]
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

pub fn backend() -> Result<Box<dyn Backend>> {
    Ok(Box::new(ffmpeg::Effects::default()))
}

fn like(name: &str, sounds: Option<&str>) -> Result<Outcome> {
    let mut found = lastfader::records::find(name)?;
    if let Some(s) = sounds {
        found = lastfader::records::sounding(found, s)?;
    }
    if let [one] = found.as_slice() {
        return Ok(Outcome { text: one.to_string(), body: json!({ "records": found }), partial: false });
    }
    // A long list of full records would bury the reader.
    let few = found.len() <= 8;
    let line = |r: &Record| if few { format!("{}\n  {}", r.line(), r.sound) } else { r.line() };
    let text = found.iter().map(line).collect::<Vec<_>>().join("\n");
    let brief = |r: &Record| json!({"artist": r.artist, "title": r.title, "year": r.year, "album": r.album, "sound": few.then_some(&r.sound)});
    let body = json!({
        "records": found.iter().map(brief).collect::<Vec<_>>(),
        "next": "Name one record to see how it was made, with sources.",
    });
    Ok(Outcome { text, body, partial: false })
}

/// Prints the skill, or saves it where an agent looks for skills.
fn skill(install: Option<&Option<PathBuf>>) -> Result<Outcome> {
    let text = include_str!("../assets/skill.md");
    let Some(folder) = install else {
        return Ok(Outcome { body: json!({ "skill": text }), text: text.trim_end().into(), partial: false });
    };
    let folder = match folder {
        Some(f) => f.clone(),
        None => std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(|h| PathBuf::from(h).join(".claude/skills"))
            .ok_or_else(|| {
                Error::invalid("no_home", "I can't find your home folder").hint("Name a skills folder.")
            })?,
    };
    let folder = folder.join("lastfader");
    let path = folder.join("SKILL.md");
    let failed = |e: std::io::Error| Error::runtime("write_failed", format!("{}: {e}", path.display()));
    std::fs::create_dir_all(&folder).map_err(failed)?;
    std::fs::write(&path, text).map_err(failed)?;
    Ok(Outcome {
        body: json!({ "path": path }),
        text: format!("Saved in {}. New conversations will find it.", path.display()),
        partial: false,
    })
}

fn facts(about: &str, most: usize) -> Result<Outcome> {
    let found = lastfader::facts::about(about, most)?;
    let mut text = String::new();
    for f in &found {
        let sure = match f.sure.as_str() {
            "yes" => "",
            "disputed" => " Others disagree.",
            _ => " Likely, not certain.",
        };
        text.push_str(&format!("{}{sure}\n", f.says));
        if let Some(a) = &f.advice {
            text.push_str(&format!("  Our advice: {a}\n"));
        }
        text.push_str(&format!("  {}, {}\n\n", f.who, f.source));
    }
    let note = "Sources were read in summary, so open one before relying on a number. The advice is ours.";
    text.push_str(note);
    Ok(Outcome { body: json!({ "facts": found, "note": note }), text, partial: false })
}

/// The moves know what was tried, and the readings don't. So where the two name different words, only the
/// moves count. What else they might mean stays.
fn agree(settled: &mut lastfader::phrases::Settled, moves: &[String]) {
    use lastfader::sound::{is_word, parse_back};
    let moved = |word: &str| moves.iter().any(|m| is_word(m, word) && parse_back(m).is_none());
    if moves.is_empty() {
        return;
    }
    settled.recommend.take_if(|word| !moved(word));
    if let Some(first) = settled.meanings.first_mut().filter(|m| m.sound != settled.recommend) {
        first.sound = settled.recommend.clone();
        if let Some((reading, _)) = settled.because.split_once(" Go by their ears and make") {
            settled.because = format!("{reading} Go by their ears.");
        }
    }
}

fn means(said: &str, song: Option<&std::path::Path>) -> Result<Outcome> {
    use lastfader::{phrases, reply};
    let tried = song.map_or(Ok(vec![]), song::tried)?;
    let mut next = reply::next(said, &tried);
    let about_sound =
        // Choosing the version they have is still about that one.
        (next.from.is_none() || next.from.as_deref() == tried.last().map(|t| t.name.as_str())) && (next.named || next.moves.iter().any(|m| m.starts_with("airier")));
    let readings = song.filter(|_| about_sound).map(song::readings).transpose()?;
    let lower = readings.as_ref().is_some_and(|r| reply::lower_than_air(&mut next, r, &tried));
    if let (Some(p), "new") = (song, next.follow) {
        next.because.extend(song::partly_ours(p, &next.moves)?.map(|ours| format!(" {ours}")));
    }
    let found = match phrases::means(said) {
        Ok(found) => reply::line_up(found, &next),
        Err(e)
            if e.code != "too_long"
                && (next.known || next.follow != "unsure" || !next.understood.is_empty()) =>
        {
            vec![]
        }
        Err(e) => return Err(e),
    };
    // Whatever it couldn't read might be the part that matters.
    let known = !next.named || phrases::sure(said, &found);
    let sure = next.follow != "unsure"
        && known
        && next.not_read.is_empty()
        && next.or.is_none()
        && (next.follow != "back" || next.from.is_some())
        && next.parts.is_empty();
    let mut text = String::new();
    if next.follow == "unsure" {
        text.push_str(
            "Not sure. These only share words with it, so go by your own reading of what they said.\n\n",
        );
    }
    let mut args: Vec<String> = next.from.iter().map(|f| format!("--from {f}")).collect();
    args.extend(next.at.iter().map(|a| format!("--at {a}")));
    args.extend(next.moves.iter().map(|m| format!("--sound {m}")));
    let one_part = !next.parts.is_empty();
    // For one instrument, the mix comes first and the master move is second best.
    if one_part {
        text.push_str(&format!("{}\n\n", next.because));
    }
    if !args.is_empty() {
        text.push_str(&format!("{:<12}{}\n", if one_part { "In a master" } else { "Next" }, args.join(" ")));
    }
    if let Some(or) = &next.or {
        let why = match or.contains("=back") {
            true => ", which can have done it too. Try one at a time.",
            false => ", a little higher up. The words don't say which.",
        };
        text.push_str(&format!("Or          --sound {or}{why}\n"));
    }
    if !one_part {
        text.push_str(&format!("            {}\n", next.because));
    }
    let mix = if one_part { &vec![] } else { &next.in_the_mix };
    for (what, list) in [("Keep", &next.keep), ("For the mix", mix), ("Not read", &next.not_read)] {
        if !list.is_empty() {
            text.push_str(&format!("{what:<12}{}\n", list.join(", ")));
        }
    }
    text.push('\n');
    // The readings say something about a complaint, not about "too far".
    let mut settled = match &readings {
        Some(r) if next.named && next.from.is_none() && next.too_far.is_empty() => {
            phrases::settle(said, &found, r)
        }
        _ => None,
    };
    if let Some(s) = settled.as_mut() {
        if lower {
            s.recommend = Some("brighter".into());
        }
        agree(s, &next.moves);
    }
    if let Some(s) = &settled {
        text.push_str(&format!("In the song {}\n", s.because));
        for m in s.meanings.iter().skip(1) {
            let how = if m.instead { "Or they mean" } else { "And they hear" };
            text.push_str(&format!("  {how} {}: {} ({})\n", m.reads.problem, m.reads.text, m.reads.verdict));
        }
        text.push('\n');
    }
    for m in &found {
        let p = &m.phrase;
        text.push_str(&format!("\"{}\"\n", m.like));
        let fix = match p.fix.as_str() {
            "yes" => "Mastering can fix it.",
            "no" => "Mastering can't fix it.",
            _ => "Mastering can help, but may not be enough.",
        };
        let guess = if p.sure == "guess" { " (our guess)" } else { "" };
        text.push_str(&format!("  Usually     {}{guess}\n  Check       {}\n", p.means, p.check));
        text.push_str(&format!(
            "  First       {}\n  Or          {}\n  Fixable?    {fix}\n",
            p.first, p.or_else
        ));
        if let Some(mix) = &p.mix {
            text.push_str(&format!("  In the mix  {mix}\n"));
        }
        text.push('\n');
    }
    let note = "Go by what they said. Readings can back a meaning up, but they rarely settle one. The first moves are starting guesses.";
    text.push_str(note);
    Ok(Outcome {
        text,
        body: {
            let mut body = json!(next);
            let rest = json!({"said": said, "sure": sure, "song": settled, "matches": found, "note": note});
            if let (Some(b), Value::Object(r)) = (body.as_object_mut(), rest) {
                b.extend(r);
            }
            body
        },
        partial: false,
    })
}

fn all_styles() -> Outcome {
    let all = lastfader::styles::all();
    let mut text = format!("{:<24} {:<18} Density, middle half\n", "", "Loudness, middle half");
    let mut rows = Vec::new();
    for s in &all {
        let half = |r: &Option<Range>, unit: &str| {
            r.as_ref().map_or("-".into(), |r| format!("{:.1} to {:.1} {unit}", r.p25, r.p75))
        };
        let like = s.like.as_ref().filter(|_| s.loudness.is_none());
        text.push_str(&match like {
            Some(l) => format!("{:<24} uses {l}\n", s.name),
            None => format!("{:<24} {:<21} {}\n", s.name, half(&s.loudness, "LUFS"), half(&s.density, "dB")),
        });
        rows.push(json!({"name": s.name, "also": s.also, "like": s.like, "loudness": s.loudness, "density": s.density}));
    }
    text.push_str(&format!("\n{ABOUT}\nName one for more, such as: lastfader styles \"psychedelic rock\""));
    Outcome { text, body: json!({"styles": rows, "about": ABOUT}), partial: false }
}

fn styles(name: &str) -> Result<Outcome> {
    if name.trim().is_empty() {
        return Ok(all_styles());
    }
    let s = lastfader::styles::find(name)?;
    Ok(Outcome { text: s.to_string(), body: json!({"style": s, "about": ABOUT}), partial: false })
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

/// Prints a result. Someone reading only the first lines, as `head` does, isn't an error.
fn say(text: &impl std::fmt::Display) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{text}");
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
            say(&envelope("unknown", "invalid", json!({ "error": error })));
            std::process::exit(2);
        }
        Err(e) => e.exit(),
    };
    let (name, result) = match &cli.command {
        Cmd::Skill { install } => ("skill", skill(install.as_ref())),
        Cmd::Guide => {
            let text = include_str!("../assets/agent-guide.md");
            (
                "guide",
                Ok(Outcome { body: json!({ "guide": text }), text: text.trim_end().into(), partial: false }),
            )
        }
        Cmd::Analyze { input, reference, against, style } => {
            ("analyze", takes::analyze(input, reference.as_deref(), against.as_deref(), style.as_deref()))
        }
        Cmd::Facts { about, most } => ("facts", facts(&about.join(" "), *most)),
        Cmd::Means { said, song } => ("means", means(&said.join(" "), song.as_deref())),
        Cmd::Styles { name } => ("styles", styles(&name.join(" "))),
        Cmd::Like { name, sounds } => ("like", like(&name.join(" "), sounds.as_deref())),
        Cmd::Start(a) => ("start", song::start(a)),
        Cmd::Change(a) => ("change", song::change(a)),
        Cmd::Pick(a) => ("pick", song::pick(a)),
        Cmd::Status { song } => ("status", song::status(song)),
        Cmd::Listen(a) => ("listen", song::listen(a)),
        Cmd::Finish(a) => ("finish", song::finish(a)),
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
                say(&envelope(name, status, o.body));
            } else {
                say(&o.text);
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
                say(&envelope(name, status, json!({ "error": error })));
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
