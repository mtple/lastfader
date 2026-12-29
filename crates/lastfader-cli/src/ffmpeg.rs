//! Last Fader's own effects, plus an installed FFmpeg if there is one, to see what lossy copies do
//! to a finished master. Audio goes in and out over pipes, so nothing touches disk.
use lastfader::destination::Codec;
use lastfader::recipe::{Clipper, Compressor, Limiter, Recipe};
use lastfader::{Audio, Backend, Native, Result};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::time::Duration;

struct Ffmpeg {
    program: String,
    encoders: Vec<String>,
}

impl Ffmpeg {
    fn find() -> Option<Self> {
        let program = std::env::var("LASTFADER_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        let list = run(&program, &["-hide_banner", "-encoders"], vec![], Duration::from_secs(20))?;
        let list = String::from_utf8_lossy(&list);
        let encoders = list.lines().filter_map(|l| l.split_whitespace().nth(1)).map(String::from).collect();
        Some(Self { program, encoders })
    }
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
    let (mut stdin, mut stdout) = (child.stdin.take()?, child.stdout.take()?);
    // Nobody waits for these two, because a stuck program never lets go of them.
    std::thread::spawn(move || stdin.write_all(&input));
    let (send, got) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.read_to_end(&mut bytes);
        let _ = send.send(read.is_ok().then_some(bytes));
    });
    let bytes = got.recv_timeout(limit).ok().flatten();
    if bytes.is_none() {
        let _ = child.kill();
    }
    child.wait().ok().filter(|status| status.success()).and(bytes)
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
