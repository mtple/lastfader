//! The file they have. A WAV is used as it is. FLAC, AIFF, MP3, M4A and Ogg are saved as a WAV
//! once, and that WAV is the song from then on, so another FFmpeg can't change how it sounds. Only
//! AIFF opens without FFmpeg.
use crate::ffmpeg::{self, Opening};
use crate::session::Staging;
use lastfader::aiff;
use lastfader::audio::{read_wav_named, wav_length, WavInfo};
use lastfader::describe::Finding;
use lastfader::faults::{faults, lossy_copy};
use lastfader::{Audio, Error, Result, WORK_RATE};
use serde::Serialize;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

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
    keeping: Keeping,
}

/// What happens to the WAV when this is dropped.
enum Keeping {
    /// It stays, or it goes with the folder it's in.
    Stays,
    /// It's in a song folder under a name for now, and goes unless it's settled.
    Unsettled,
    /// It's in a folder of its own that goes too.
    Temporary { _folder: Staging },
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
#[derive(Clone, Copy, PartialEq)]
pub enum Work {
    Look,
    Start,
    /// It's been worked on before, so it's never refused.
    Known,
}

impl Work {
    /// Bytes of memory for that much audio. Measured on songs of up to 20 minutes, and of 70 for
    /// looking at one.
    fn memory(self, frames: f64, rate: u32) -> f64 {
        match self {
            Work::Look => frames * 34.0,
            Work::Start => {
                let high = if rate > WORK_RATE { frames * 4.0 } else { 0.0 };
                frames / rate as f64 * WORK_RATE as f64 * 76.0 + high
            }
            Work::Known => 0.0,
        }
    }
}

struct Kind {
    /// With its article, for a sentence.
    name: &'static str,
    /// What FFmpeg calls it. Empty for a kind that isn't opened.
    demuxer: &'static str,
    /// Where it starts, after any tag.
    at: u64,
}

const EXPORT: &str = "Open it in the program it was made in, or in any audio editor, and export a stereo WAV: 24-bit PCM or 32-bit float, at the same sample rate.";

impl Given {
    /// Opens a file. One that isn't a WAV is saved as one: in `keep`, or for now if that's `None`.
    pub fn open(file: &Path, keep: Option<Keep>, work: Work) -> Result<Given> {
        let mut given = Given {
            wav: file.to_path_buf(),
            saved: std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf()),
            converted: None,
            name: file.to_path_buf(),
            note: None,
            keeping: Keeping::Stays,
        };
        let Some(kind) = kind(file) else {
            // A pipe has no length yet.
            if let Some((frames, rate)) = file.is_file().then(|| wav_length(file)).flatten() {
                fits(file, work, frames, rate, false)?;
            }
            return Ok(given);
        };
        if kind.demuxer.is_empty() {
            let why = format!("{} is {}, which Last Fader can't open", file.display(), kind.name);
            return Err(Error::invalid("unreadable_audio", why).hint(format!(
                "WAV and AIFF always work. FLAC, MP3, M4A and Ogg work with FFmpeg installed. {EXPORT}"
            )));
        }
        match keep {
            Some(k) => {
                // A link that leads nowhere has its name too.
                let free = |n: &String| k.now.join(n).symlink_metadata().is_err();
                let mut names = (1..).map(|i| match i {
                    1 => format!("{}.wav", k.name),
                    _ => format!("{}-{i}.wav", k.name),
                });
                let name = names.find(free).expect("there's always another number");
                given.wav = k.now.join(&name);
                if k.now == k.later {
                    given.wav = k.now.join(format!("{}.partial-{}", k.name, std::process::id()));
                    given.keeping = Keeping::Unsettled;
                    let _ = std::fs::remove_file(&given.wav);
                }
                // The folder doesn't have its real name yet, but the one it's in does.
                let beside = k.later.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
                let folder = std::fs::canonicalize(k.later)
                    .ok()
                    .or_else(|| Some(std::fs::canonicalize(beside).ok()?.join(k.later.file_name()?)));
                given.saved = folder.unwrap_or_else(|| k.later.to_path_buf()).join(&name);
            }
            None => {
                static OPENED: AtomicU32 = AtomicU32::new(0);
                let next = || {
                    let n = OPENED.fetch_add(1, Ordering::Relaxed);
                    std::env::temp_dir().join(format!("lastfader-audio-{n}"))
                };
                // Someone can have a folder with that name.
                let free = std::iter::repeat_with(next).find(|p| !p.exists()).expect("never ends");
                // Once it's made, it also clears away one that a stopped command left behind.
                let folder = Staging::new(&free)?;
                given.wav = folder.path().join("audio.wav");
                given.saved = given.wav.clone();
                given.keeping = Keeping::Temporary { _folder: folder };
            }
        }
        given.convert(&kind, work)?;
        Ok(given)
    }

    /// Gives the WAV its name in the song folder. Until then it goes away again.
    pub fn settle(&mut self) -> Result<()> {
        if matches!(self.keeping, Keeping::Unsettled) {
            std::fs::rename(&self.wav, &self.saved).map_err(|e| {
                Error::runtime("write_failed", format!("cannot write {}: {e}", self.saved.display()))
            })?;
            (self.wav, self.keeping) = (self.saved.clone(), Keeping::Stays);
        }
        Ok(())
    }

    fn convert(&mut self, kind: &Kind, work: Work) -> Result<()> {
        let (file, name) = (&self.name, self.name.display());
        let refuse = |why: String| Error::invalid("unreadable_audio", format!("{name} {why}")).hint(EXPORT);
        let mut out = File::create_new(&self.wav).map_err(|e| not_written(file, e))?;
        let mut room = Room::new(file, work, &self.wav);
        let plain = match kind.demuxer {
            "aiff" => {
                // The WAV is as big as this file.
                room.on_disk(file.metadata().map_or(0, |m| m.len()))?;
                aiff::to_wav(file, &mut out).map_err(|e| not_written(file, e))?
            }
            _ => None,
        };
        let stream = match plain {
            Some(a) => Stream::plain(a.rate, a.frames),
            None => self.through_ffmpeg(kind, &mut out, &mut room)?,
        };
        drop(out);
        let frames = wav_length(&self.wav).map(|l| l.0).filter(|n| *n > 0);
        let frames =
            frames.ok_or_else(|| refuse("has no audio that can be read. It may be damaged".into()))?;
        fits(file, work, frames, stream.rate, false)?;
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

    /// Saves the WAV with an installed FFmpeg, and gives what that says about the file. A tiny file
    /// can hold hours of silence, and can be wrong about its length, so it's stopped when there's
    /// no more room.
    fn through_ffmpeg(&self, kind: &Kind, out: &mut File, room: &mut Room) -> Result<Stream> {
        let (file, name) = (&self.name, self.name.display());
        let refuse = |why: String| Error::invalid("unreadable_audio", format!("{name} {why}")).hint(EXPORT);
        let about = ffmpeg::about(file, kind.demuxer).ok_or_else(|| {
            let why = format!("{name} is {}, and Last Fader needs FFmpeg to open it", kind.name);
            Error::invalid("needs_ffmpeg", why)
                .hint(format!("{EXPORT} With FFmpeg installed, this file would open as it is."))
        })?;
        if about.contains("(drms / ") || about.contains("(enca / ") {
            let why = format!("is {} with copy protection, so only its own player can open it", kind.name);
            return Err(refuse(why));
        }
        let unread = || refuse(format!("is {} that can't be read. It may be damaged", kind.name));
        let stream = Stream::read(&about).ok_or_else(unread)?;
        let mut opening = Opening::new(file, kind.demuxer, stream.samples).ok_or_else(unread)?;
        let mut next = || {
            let block = opening.next();
            let slow = || refuse("took FFmpeg over 10 minutes to open, so it was stopped".into());
            block.ok_or_else(slow)?.map_err(|e| refuse(format!("can't be read: {e}")))
        };
        let mut block = next()?;
        let Some(head) = Head::read(&block) else { return Err(unread()) };
        let stated = flac_frames(file, kind).map(|n| n as f64 / stream.rate as f64).or(stream.seconds);
        room.enough(&head, stated.unwrap_or(0.0) * head.second(), false)?;
        let mut size = 0;
        while !block.is_empty() {
            size += block.len() as u64;
            room.enough(&head, size as f64, true)?;
            out.write_all(&block).map_err(|e| not_written(file, e))?;
            block = next()?;
        }
        let audio = (size - head.at as u64) as u32;
        // Now the sizes are known.
        let mut say = |at: u64, size: u32| {
            out.seek(SeekFrom::Start(at)).and_then(|_| out.write_all(&size.to_le_bytes()))
        };
        say(4, size as u32 - 8)
            .and_then(|_| say(head.at as u64 - 4, audio))
            .map_err(|e| not_written(file, e))?;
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
        Given { saved, name: wav.clone(), wav, converted: None, note: None, keeping: Keeping::Stays }
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        if matches!(self.keeping, Keeping::Unsettled) {
            let _ = std::fs::remove_file(&self.wav);
        }
    }
}

/// Says so when a file is too long for this computer. Only when it can't ever fit, because the
/// system may still find room for the rest.
fn fits(file: &Path, work: Work, frames: u64, rate: u32, more: bool) -> Result<()> {
    let need = work.memory(frames as f64, rate);
    if Vec::<u8>::new().try_reserve_exact(std::hint::black_box(need) as usize).is_ok() {
        return Ok(());
    }
    let why = format!(
        "{} is {}{:.0} minutes long. That takes about {:.0} GB of memory, which is more than this computer can give",
        file.display(),
        if more { "over " } else { "" },
        frames as f64 / rate as f64 / 60.0,
        need / 1e9
    );
    Err(Error::invalid("too_long", why).hint("Export one song at a time."))
}

fn not_written(file: &Path, e: std::io::Error) -> Error {
    let why = match e.kind() {
        ErrorKind::StorageFull => "there's no room on the disk".into(),
        _ => e.to_string(),
    };
    Error::runtime("write_failed", format!("couldn't save {} as a WAV: {why}", file.display()))
}

/// The start of the WAV that comes out of FFmpeg.
struct Head {
    rate: u32,
    /// Bytes for one moment, in all channels.
    frame: u32,
    /// Where the audio starts.
    at: usize,
}

impl Head {
    fn read(b: &[u8]) -> Option<Head> {
        let long = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
        let (mut at, mut found) = (12, None);
        while b.starts_with(b"RIFF") {
            let size = long(at + 4)? as usize;
            match b.get(at..at + 4)? {
                b"fmt " => found = Some((long(at + 12)?, long(at + 20)? & 0xFFFF)),
                b"data" => {
                    let (rate, frame) = found.filter(|f| f.0 > 0 && f.1 > 0)?;
                    return Some(Head { rate, frame, at: at + 8 });
                }
                _ => {}
            }
            at = at.checked_add(8 + size + size % 2)?;
        }
        None
    }
    /// Bytes for a second.
    fn second(&self) -> f64 {
        self.rate as f64 * self.frame as f64
    }
}

/// How much room there is for a WAV.
struct Room<'a> {
    file: &'a Path,
    work: Work,
    disk: Option<u64>,
    /// The size that the memory was last asked about.
    asked: f64,
}

/// What a plain WAV can hold.
const MOST: f64 = u32::MAX as f64 - 1000.0;
/// Room to leave on the disk.
const SPARE: u64 = 50_000_000;
/// How often to ask about the memory.
const STEP: f64 = 64e6;

impl<'a> Room<'a> {
    fn new(file: &'a Path, work: Work, wav: &Path) -> Self {
        let disk = wav.parent().and_then(ffmpeg::free_room);
        Self { file, work, disk, asked: 0.0 }
    }

    /// Whether that many bytes fit on the disk. Where the system can't say, it goes on.
    fn on_disk(&self, bytes: u64) -> Result<()> {
        let Some(free) = self.disk.filter(|free| bytes > free.saturating_sub(SPARE)) else { return Ok(()) };
        let why = format!(
            "{} takes {:.1} GB as a WAV, and there's only {:.1} GB free on that disk",
            self.file.display(),
            bytes as f64 / 1e9,
            free as f64 / 1e9
        );
        Err(Error::runtime("write_failed", why).hint("Make some room on the disk, then try again."))
    }

    /// Whether that many bytes of audio can be saved and worked on. With `more`, they're only what
    /// has come so far, and there can be a lot more than the file says.
    fn enough(&mut self, head: &Head, bytes: f64, more: bool) -> Result<()> {
        if bytes > self.asked {
            fits(self.file, self.work, (bytes / head.frame as f64) as u64, head.rate, more)?;
            self.asked = if more { bytes + STEP } else { bytes };
        }
        if bytes > MOST {
            let why = format!(
                "{} is over {:.0} minutes long, which is more than a WAV can hold",
                self.file.display(),
                bytes / head.second() / 60.0
            );
            return Err(Error::invalid("too_long", why).hint("Export one song at a time."));
        }
        self.on_disk(bytes as u64)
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
        [b'c', b'a', b'f', b'f', ..] => is("a CAF file", ""),
        [b'w', b'v', b'p', b'k', ..] => is("a WavPack file", ""),
        [0x30, 0x26, 0xB2, 0x75, ..] => is("a WMA file", ""),
        [0x1A, 0x45, 0xDF, 0xA3, ..] => is("a WebM file", ""),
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
