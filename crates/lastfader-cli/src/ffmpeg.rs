//! Last Fader's own effects, plus an installed FFmpeg if there is one, to see what lossy copies do
//! to a finished master. Audio goes in and out over pipes, so nothing touches disk. FFmpeg also
//! opens files that aren't a WAV.
use lastfader::destination::Codec;
use lastfader::recipe::{Clipper, Compressor, Limiter, Recipe};
use lastfader::{Audio, Backend, Native, Result};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

struct Ffmpeg {
    program: String,
    encoders: Vec<String>,
}

fn program() -> String {
    std::env::var("LASTFADER_FFMPEG").unwrap_or_else(|_| "ffmpeg".into())
}

impl Ffmpeg {
    fn find() -> Option<Self> {
        let program = program();
        let list = run(&program, &["-hide_banner", "-encoders"], vec![], Duration::from_secs(20))?;
        let list = String::from_utf8_lossy(&list);
        let encoders = list.lines().filter_map(|l| l.split_whitespace().nth(1)).map(String::from).collect();
        Some(Self { program, encoders })
    }
}

/// Reads all of a pipe in the background. A stuck program never lets go of it, so nobody waits
/// for the reading itself.
fn all_of(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Option<Vec<u8>>> {
    let (send, got) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = pipe.read_to_end(&mut bytes);
        let _ = send.send(read.is_ok().then_some(bytes));
    });
    got
}

/// Runs a program with `input` on stdin and returns what it writes to stdout. `None` if it isn't
/// there, fails, or takes longer than `limit`.
fn run(program: &str, args: &[&str], input: Vec<u8>, limit: Duration) -> Option<Vec<u8>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    std::thread::spawn(move || stdin.write_all(&input));
    let bytes = all_of(child.stdout.take()?).recv_timeout(limit).ok().flatten();
    if bytes.is_none() {
        let _ = child.kill();
    }
    child.wait().ok().filter(|status| status.success()).and(bytes)
}

/// The free room on the disk a folder is on. `None` where the system can't say.
pub fn free_room(folder: &Path) -> Option<u64> {
    let said = run("df", &["-P", "-k", std::path::absolute(folder).ok()?.to_str()?], vec![], SOON)?;
    let said = String::from_utf8_lossy(&said).into_owned();
    // The name of a disk can have spaces. What's free is right before how full it is.
    let words: Vec<&str> = said.lines().nth(1)?.split_whitespace().collect();
    let full = words.iter().position(|w| w.strip_suffix('%').is_some_and(|n| n.parse::<u32>().is_ok()))?;
    Some(words.get(full.checked_sub(1)?)?.parse::<u64>().ok()? * 1024)
}

const SOON: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(600);

/// FFmpeg with a file to read. A name such as "http:song.mp3" or "-y.mp3" can't mean anything else
/// this way, and nothing in the file can lead to another one.
fn reading(file: &Path, demuxer: &str) -> Option<Command> {
    let mut name = OsString::from("file:");
    name.push(std::path::absolute(file).ok()?);
    let mut c = Command::new(program());
    c.args(["-hide_banner", "-nostdin", "-protocol_whitelist", "file", "-f", demuxer, "-i"]).arg(name);
    c.stdin(Stdio::null());
    Some(c)
}

/// What FFmpeg says about a file. `None` if there's no FFmpeg, or it takes too long.
pub fn about(file: &Path, demuxer: &str) -> Option<String> {
    let mut child = reading(file, demuxer)?.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().ok()?;
    let said = all_of(child.stderr.take()?).recv_timeout(LONGEST).ok().flatten();
    if said.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    said.map(|s| String::from_utf8_lossy(&s).into_owned())
}

/// A file on its way out of FFmpeg, as a WAV that doesn't know its size yet. It comes through a
/// pipe, so FFmpeg stops by itself when nobody reads on, even if this program was killed.
pub struct Opening {
    child: Child,
    blocks: mpsc::Receiver<std::io::Result<Vec<u8>>>,
    until: Instant,
}

impl Opening {
    pub fn new(file: &Path, demuxer: &str, samples: &str) -> Option<Self> {
        // Only the audio. Cover art counts as video.
        let plain = ["-v", "error", "-map", "0:a:0", "-map_metadata", "-1", "-bitexact", "-c:a", samples];
        let mut c = reading(file, demuxer)?;
        c.args(plain).args(["-f", "wav", "pipe:1"]).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = c.spawn().ok()?;
        let mut pipe = child.stdout.take()?;
        let (send, blocks) = mpsc::sync_channel(4);
        std::thread::spawn(move || loop {
            let mut block = Vec::new();
            let read = (&mut pipe).take(1 << 20).read_to_end(&mut block).map(|_| block);
            let last = read.as_ref().map_or(true, |b| b.is_empty());
            if send.send(read).is_err() || last {
                break;
            }
        });
        Some(Self { child, blocks, until: Instant::now() + LONGEST })
    }
    /// The next part, or an empty one at the end. `None` if it takes too long.
    pub fn next(&mut self) -> Option<std::io::Result<Vec<u8>>> {
        let part = self.blocks.recv_timeout(self.until.saturating_duration_since(Instant::now())).ok()?;
        if !part.as_ref().is_ok_and(|p| p.is_empty()) {
            return Some(part);
        }
        // That's only the end of the song if FFmpeg says so. It can also have broken off.
        loop {
            match self.child.try_wait() {
                Ok(Some(how)) if how.success() => return Some(part),
                Ok(Some(_)) => return Some(Err(std::io::Error::other("FFmpeg stopped before the end"))),
                Ok(None) if Instant::now() < self.until => std::thread::sleep(Duration::from_millis(5)),
                Ok(None) => return None,
                Err(e) => return Some(Err(e)),
            }
        }
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn to_bytes(audio: &Audio) -> Vec<u8> {
    audio.samples().iter().flat_map(|s| s.to_le_bytes()).collect()
}
fn from_bytes(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().expect("4 bytes"))).collect()
}

impl Ffmpeg {
    /// Encodes and decodes. `None` when this FFmpeg can't, or gives back something else.
    fn there_and_back(&self, audio: &Audio, codec: Codec) -> Option<Audio> {
        let (encoder, rate, container) = match codec {
            Codec::Vorbis(rate) => ("libvorbis", rate, "ogg"),
            Codec::Aac(rate) => ("aac", rate, "adts"),
            Codec::Mp3(rate) => ("libmp3lame", rate, "mp3"),
        };
        let rate = format!("{rate}k");
        if !self.encoders.iter().any(|e| e == encoder) {
            return None;
        }
        // It usually takes a hundredth of the song's length.
        let limit = Duration::from_secs(30 + audio.seconds() as u64);
        let r = audio.rate().to_string();
        let quiet = ["-hide_banner", "-nostdin", "-v", "error"];
        let raw = ["-f", "f32le", "-ar", &r, "-ac", "2"];
        let mut args = [quiet.as_slice(), &raw].concat();
        args.extend(["-i", "pipe:0", "-c:a", encoder, "-b:a", &rate, "-f", container, "pipe:1"]);
        let packed = run(&self.program, &args, to_bytes(audio), limit)?;
        let mut args = quiet.to_vec();
        args.extend(["-f", if container == "adts" { "aac" } else { container }, "-i", "pipe:0"]);
        args.extend(raw);
        args.push("pipe:1");
        let back = Audio::new(audio.rate(), from_bytes(&run(&self.program, &args, packed, limit)?)).ok()?;
        // Encoders add a little silence, but never lose more than a few milliseconds of the song.
        (back.frames() + audio.rate() as usize >= audio.frames()).then_some(back)
    }
}

/// Everything the command line needs to make a master.
#[derive(Default)]
pub struct Effects {
    /// Looked for the first time it's needed.
    codecs: OnceLock<Option<Ffmpeg>>,
}

impl Backend for Effects {
    fn name(&self) -> &str {
        Native.name()
    }
    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }
    fn resample(&self, audio: &Audio, rate: u32) -> Result<Audio> {
        Native.resample(audio, rate)
    }
    fn shape(&self, audio: &Audio, r: &Recipe) -> Result<Audio> {
        Native.shape(audio, r)
    }
    fn compress(&self, audio: &Audio, c: &Compressor) -> Result<Audio> {
        Native.compress(audio, c)
    }
    fn clip(&self, audio: &Audio, c: &Clipper) -> Result<Audio> {
        Native.clip(audio, c)
    }
    fn limit(&self, audio: &Audio, l: &Limiter, limit_db: f64) -> Result<Audio> {
        Native.limit(audio, l, limit_db)
    }
    fn limit_draft(&self, audio: &Audio, l: &Limiter, limit_db: f64) -> Result<Audio> {
        Native.limit_draft(audio, l, limit_db)
    }
    fn through_codec(&self, audio: &Audio, codec: Codec) -> Result<Option<Audio>> {
        let ffmpeg = self.codecs.get_or_init(Ffmpeg::find).as_ref();
        Ok(ffmpeg.and_then(|f| f.there_and_back(audio, codec)))
    }
}
