//! The file they have. A WAV is used as it is. FLAC, AIFF, MP3, M4A and Ogg are saved as a WAV
//! once, and that WAV is the song from then on, so another FFmpeg can't change how it sounds. Only
//! AIFF opens without FFmpeg.
use crate::ffmpeg;
use lastfader::aiff;
use lastfader::audio::{read_wav_named, wav_length, WavInfo};
use lastfader::describe::Finding;
use lastfader::faults::{faults, lossy_copy};
use lastfader::{Audio, Error, Result, WORK_RATE};
use serde::Serialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Where to keep the WAV of a file that isn't one.
pub struct Keep<'a> {
    /// The folder to write in now.
    pub now: &'a Path,
    /// What that folder will be called once it's complete.
    pub later: &'a Path,
    pub name: &'a str,
}

/// A file they gave, ready to read as a WAV.
pub struct Given {
    /// The WAV to read now.
    pub wav: PathBuf,
    /// Where it can be found later.
    pub saved: PathBuf,
    /// Set if the file wasn't a WAV.
    pub converted: Option<Converted>,
    name: PathBuf,
    note: Option<String>,
    temporary: bool,
}

#[derive(Clone, Serialize)]
pub struct Converted {
    /// The name of the file they gave.
    pub from: String,
    pub kind: &'static str,
    #[serde(skip)]
    what: &'static str,
    pub lossless: bool,
    /// The WAV in the folder.
    pub saved: String,
}

/// What they want done with a file, for how much memory it takes.
pub enum Work {
    Look,
    Start,
}

struct Kind {
    /// With its article, for a sentence.
    name: &'static str,
    /// What FFmpeg calls it.
    demuxer: &'static str,
    /// Where it starts, after any tag.
    at: u64,
}

const EXPORT: &str = "Open it in the program it was made in, or in any audio editor, and export a stereo WAV: 24-bit PCM or 32-bit float, at the same sample rate.";

impl Given {
    /// Opens a file. One that isn't a WAV is saved as one: in `keep`, or for now if that's `None`.
    pub fn open(file: &Path, keep: Option<Keep>) -> Result<Given> {
        let mut given = Given {
            wav: file.to_path_buf(),
            saved: std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf()),
            converted: None,
            name: file.to_path_buf(),
            note: None,
            temporary: false,
        };
        let Some(kind) = kind(file) else { return Ok(given) };
        match keep {
            Some(k) => {
                let free = |n: &String| !k.now.join(n).exists();
                let mut names = (1..).map(|i| match i {
                    1 => format!("{}.wav", k.name),
                    _ => format!("{}-{i}.wav", k.name),
                });
                let name = names.find(free).expect("there's always another number");
                given.wav = k.now.join(&name);
                // The folder doesn't have its real name yet, but the one it's in does.
                let beside = k.later.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
                let folder = std::fs::canonicalize(k.later)
                    .ok()
                    .or_else(|| Some(std::fs::canonicalize(beside).ok()?.join(k.later.file_name()?)));
                given.saved = folder.unwrap_or_else(|| k.later.to_path_buf()).join(&name);
            }
            None => {
                let free = |n: &u32| {
                    given.wav =
                        std::env::temp_dir().join(format!("lastfader-{}-{n}.wav", std::process::id()));
                    File::create_new(&given.wav).is_ok()
                };
                let made = (0..1000).find(free).is_some();
                if !made {
                    let why = format!("can't write in {}", std::env::temp_dir().display());
                    return Err(Error::runtime("write_failed", why));
                }
                given.saved = given.wav.clone();
                given.temporary = true;
            }
        }
        given.convert(&kind).inspect_err(|_| drop(std::fs::remove_file(&given.wav)))?;
        Ok(given)
    }

    fn convert(&mut self, kind: &Kind) -> Result<()> {
        let (file, name) = (&self.name, self.name.display());
        let refuse = |why: String| Error::invalid("unreadable_audio", format!("{name} {why}")).hint(EXPORT);
        let plain = match kind.demuxer {
            "aiff" => aiff::to_wav(file, &self.wav)
                .map_err(|e| Error::runtime("write_failed", format!("couldn't save {name} as a WAV: {e}")))?,
            _ => None,
        };
        let stream = match plain {
            Some(a) => Stream::plain(a.rate, a.frames),
            None => self.through_ffmpeg(kind)?,
        };
        let frames = wav_length(&self.wav).map(|l| l.0).filter(|n| *n > 0);
        let frames =
            frames.ok_or_else(|| refuse("has no audio that can be read. It may be damaged".into()))?;
        // FFmpeg leaves out what it can't read, without a word.
        let there = frames as f64 / stream.rate as f64;
        let whole = match flac_frames(file, kind) {
            Some(n) => Some(n as f64 / stream.rate as f64),
            None => stream.seconds,
        };
        let missing = whole.map_or(0.0, |s| s - there);
        let share = missing / whole.unwrap_or(1.0) * 100.0;
        // The length is in hundredths of a second, except in a FLAC.
        if (stream.lossless && missing > 0.02) || (share >= 1.0 && missing > 0.1) {
            return Err(refuse(format!(
                "is damaged: {:.0}% of the audio is missing",
                share.clamp(1.0, 99.0)
            ))
            .hint("Copy or export it again."));
        }
        if missing > 0.1 {
            self.note = Some(format!(
                "Part of {name} is damaged and couldn't be read, {missing:.1} seconds in all. Listen for a jump, or ask for a new copy."
            ));
        } else if kind.demuxer == "aac" || (kind.demuxer == "mp3" && !stream.trimmed) {
            self.note = Some(format!(
                "This is {} that doesn't say how much silence was added at its start, so everything can come up to 0.05 seconds later than in the mix.",
                kind.name
            ));
        }
        self.converted = Some(Converted {
            from: file.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            kind: kind.name.split(' ').nth(1).unwrap_or(kind.name),
            what: kind.name,
            lossless: stream.lossless,
            saved: self.saved.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        });
        Ok(())
    }

    /// Says so when a file is too long for this computer, before any work on it. Only when it
    /// can't ever fit, because the system may still find room for the rest.
    pub fn fits(&self, work: Work) -> Result<()> {
        // A pipe has no length yet.
        let known = self.wav.is_file().then(|| wav_length(&self.wav)).flatten();
        let Some((frames, rate)) = known else { return Ok(()) };
        let (frames, seconds) = (frames as f64, frames as f64 / rate as f64);
        // Measured on songs of up to 20 minutes, and of 70 for looking at one.
        let need = match work {
            Work::Look => frames * 34.0,
            Work::Start => {
                seconds * WORK_RATE as f64 * 76.0 + if rate > WORK_RATE { frames * 4.0 } else { 0.0 }
            }
        };
        if Vec::<u8>::new().try_reserve_exact(std::hint::black_box(need) as usize).is_ok() {
            return Ok(());
        }
        let why = format!(
            "{} is {:.0} minutes long. That takes about {:.0} GB of memory, which is more than this computer can give",
            self.name.display(),
            seconds / 60.0,
            need / 1e9
        );
        Err(Error::invalid("too_long", why).hint("Export one song at a time."))
    }

    /// Saves the WAV with an installed FFmpeg, and gives what that says about the file.
    fn through_ffmpeg(&self, kind: &Kind) -> Result<Stream> {
        let (file, name) = (&self.name, self.name.display());
        let refuse = |why: String| Error::invalid("unreadable_audio", format!("{name} {why}")).hint(EXPORT);
        let about = ffmpeg::open(file, kind.demuxer, None).ok_or_else(|| {
            let why = format!("{name} is {}, and Last Fader needs FFmpeg to open it", kind.name);
            Error::invalid("needs_ffmpeg", why)
                .hint(format!("{EXPORT} With FFmpeg installed, this file would open as it is."))
        })?;
        if about.contains("(drms / ") || about.contains("(enca / ") {
            let why = format!("is {} with copy protection, so only its own player can open it", kind.name);
            return Err(refuse(why));
        }
        let stream = Stream::read(&about)
            .ok_or_else(|| refuse(format!("is {} that can't be read. It may be damaged", kind.name)))?;
        let said = ffmpeg::open(file, kind.demuxer, Some((&self.wav, stream.samples)))
            .ok_or_else(|| refuse("took FFmpeg over 10 minutes to open, so it was stopped".into()))?;
        if said.contains("No space left") {
            let why = format!("there's no room on the disk to open {name}");
            return Err(Error::runtime("write_failed", why));
        }
        Ok(stream)
    }

    pub fn read(&self) -> Result<(Audio, WavInfo)> {
        let (audio, mut info) = read_wav_named(&self.wav, &self.name)?;
        info.note = info.note.or_else(|| self.note.clone());
        Ok((audio, info))
    }

    /// What's wrong with it. An MP3 is a lossy copy, even one that kept all of its highs.
    pub fn faults(&self, audio: &Audio, info: &WavInfo) -> Vec<Finding> {
        let mut found = faults(audio, info.channels);
        let lossy = self.converted.as_ref().filter(|c| !c.lossless);
        if let Some(c) = lossy.filter(|_| !found.iter().any(|f| f.fault.as_deref() == Some("lossy copy"))) {
            found.push(lossy_copy(c.what));
        }
        found
    }
}

impl From<PathBuf> for Given {
    /// A WAV that's already in place.
    fn from(wav: PathBuf) -> Self {
        let saved = std::fs::canonicalize(&wav).unwrap_or_else(|_| wav.clone());
        Given { saved, name: wav.clone(), wav, converted: None, note: None, temporary: false }
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        if self.temporary {
            let _ = std::fs::remove_file(&self.wav);
        }
    }
}

/// What a file is by its first bytes, whatever it's called. `None` for a WAV and for anything
/// that isn't known, and for a pipe, which can only be read once.
fn kind(path: &Path) -> Option<Kind> {
    if !path.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut head = |at: u64| -> Option<Vec<u8>> {
        let mut b = Vec::new();
        file.seek(SeekFrom::Start(at)).ok()?;
        (&mut file).take(12).read_to_end(&mut b).ok().map(|_| b)
    };
    let (mut b, mut at) = (head(0)?, 0);
    let tagged = b.starts_with(b"ID3") && b.len() >= 10;
    if tagged {
        // The tag can hold a picture of any size, and a FLAC can have one too.
        at = 10 + b[6..10].iter().fold(0, |n, v| n << 7 | (v & 0x7F) as u64);
        b = head(at)?;
    }
    let is = |name, demuxer| Some(Kind { name, demuxer, at });
    match b[..] {
        [b'F', b'O', b'R', b'M', _, _, _, _, b'A', b'I', b'F', b'F' | b'C'] => is("an AIFF file", "aiff"),
        [b'f', b'L', b'a', b'C', ..] => is("a FLAC file", "flac"),
        [b'O', b'g', b'g', b'S', ..] => is("an Ogg file", "ogg"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => is("an M4A file", "mov"),
        [0xFF, x, ..] if x & 0xF6 == 0xF0 => is("an AAC file", "aac"),
        [0xFF, x, ..] if x >= 0xE0 => is("an MP3 file", "mp3"),
        [b'R', b'I' | b'F', b'F' | b'6', ..] => None,
        // Some have something else before the music starts.
        [_, ..] if tagged || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3")) => {
            is("an MP3 file", "mp3")
        }
        _ => None,
    }
}

/// How many frames a FLAC says it has. Most of them do.
fn flac_frames(path: &Path, kind: &Kind) -> Option<u64> {
    let mut b = [0u8; 26];
    let mut file = File::open(path).ok().filter(|_| kind.demuxer == "flac")?;
    file.seek(SeekFrom::Start(kind.at)).ok()?;
    file.read_exact(&mut b).ok()?;
    let frames = b[22..26].iter().fold((b[21] & 15) as u64, |n, v| n << 8 | *v as u64);
    (frames > 0).then_some(frames)
}

/// What FFmpeg says about the audio in a file.
struct Stream {
    rate: u32,
    lossless: bool,
    /// The sample format that holds all of it.
    samples: &'static str,
    /// The length, unless it had to be guessed.
    seconds: Option<f64>,
    /// Whether the encoder's own silence at the start is known, and left out.
    trimmed: bool,
}

impl Stream {
    fn plain(rate: u32, frames: u64) -> Stream {
        let seconds = Some(frames as f64 / rate as f64);
        Stream { rate, lossless: true, samples: "", seconds, trimmed: true }
    }

    /// Reads lines such as
    /// `  Duration: 00:03:12.00, start: 0.025056, bitrate: 321 kb/s` and
    /// `  Stream #0:0: Audio: flac, 48000 Hz, stereo, s32 (24 bit)`.
    fn read(about: &str) -> Option<Stream> {
        let audio = about.lines().find_map(|l| l.split_once(": Audio: "))?.1;
        let mut parts = audio.split(", ");
        let codec = parts.next()?.split(' ').next()?;
        let rate = parts.find_map(|p| p.strip_suffix(" Hz")?.parse().ok()).filter(|r| *r > 0)?;
        let mut stored = parts.nth(1)?.split_whitespace();
        let format = stored.next()?.trim_end_matches('p');
        let bits: u32 = stored.next().and_then(|b| b.strip_prefix('(')?.parse().ok()).unwrap_or(32);
        let lossless = codec.starts_with("pcm_") || ["flac", "alac"].contains(&codec);
        let samples = match format {
            "u8" => "pcm_u8",
            "s16" => "pcm_s16le",
            "s32" if bits <= 24 => "pcm_s24le",
            "s32" => "pcm_s32le",
            "dbl" if lossless => "pcm_f64le",
            _ => "pcm_f32le",
        };
        let line = about.lines().find_map(|l| l.trim().strip_prefix("Duration: ")).unwrap_or("");
        let clock = line.split(',').next().unwrap_or("").split(':');
        let seconds = clock.map(|p| p.parse::<f64>().ok()).try_fold(0.0, |s, p| Some(s * 60.0 + p?));
        let start = line.split("start: ").nth(1).and_then(|s| s.split(',').next()?.parse().ok());
        Some(Stream {
            rate,
            lossless,
            samples,
            seconds: seconds.filter(|_| !about.contains("Estimating duration")),
            trimmed: start.is_some_and(|s: f64| s > 0.0),
        })
    }
}
