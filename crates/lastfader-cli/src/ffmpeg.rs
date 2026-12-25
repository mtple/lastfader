//! Last Fader's own effects, plus an installed FFmpeg if there is one, to see what lossy copies do
//! to a finished master. Audio goes in and out over pipes, so nothing touches disk.
use lastfader::destination::Codec;
use lastfader::recipe::{Clipper, Compressor, Limiter, Recipe};
use lastfader::{Audio, Backend, Error, Native, Result};
use std::io::{Read, Write};
use std::process::{Command, Stdio};

struct Ffmpeg {
    program: String,
    encoders: Vec<String>,
}

impl Ffmpeg {
    fn find() -> Option<Self> {
        let program = std::env::var("LASTFADER_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        let list = Command::new(&program)
            .args(["-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let list = String::from_utf8_lossy(&list.stdout);
        let encoders = list.lines().filter_map(|l| l.split_whitespace().nth(1)).map(String::from).collect();
        Some(Self { program, encoders })
    }

    /// Runs FFmpeg with `input` on stdin and returns what it writes to stdout.
    fn pipe(&self, args: &[&str], input: Vec<u8>) -> Result<Vec<u8>> {
        let fail = |m: String| Error::runtime("ffmpeg_failed", m);
        let mut child = Command::new(&self.program)
            .args(["-hide_banner", "-nostdin", "-v", "error"])
            .args(args)
            .arg("pipe:1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| fail(format!("cannot start FFmpeg: {e}")))?;
        let mut stdin = child.stdin.take().expect("piped");
        let mut stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");
        let feed = std::thread::spawn(move || stdin.write_all(&input));
        let errors = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = stderr.read_to_string(&mut s);
            s
        });
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map_err(|e| fail(format!("cannot read from FFmpeg: {e}")))?;
        let status = child.wait().map_err(|e| fail(e.to_string()))?;
        let fed = feed.join().expect("feeder thread");
        let errors = errors.join().expect("stderr thread");
        if !status.success() || fed.is_err() {
            return Err(fail(format!("FFmpeg failed: {}", errors.trim())));
        }
        Ok(bytes)
    }
}

fn to_bytes(audio: &Audio) -> Vec<u8> {
    audio.samples().iter().flat_map(|s| s.to_le_bytes()).collect()
}
fn from_bytes(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().expect("4 bytes"))).collect()
}

impl Ffmpeg {
    /// Encodes and decodes. `None` when this FFmpeg can't write the format.
    fn there_and_back(&self, audio: &Audio, codec: Codec) -> Result<Option<Audio>> {
        let (encoder, rate, container) = match codec {
            Codec::Vorbis(rate) => ("libvorbis", rate, "ogg"),
            Codec::Aac(rate) => ("aac", rate, "adts"),
            Codec::Mp3(rate) => ("libmp3lame", rate, "mp3"),
        };
        let rate = format!("{rate}k");
        if !self.encoders.iter().any(|e| e == encoder) {
            return Ok(None);
        }
        let r = audio.rate().to_string();
        let raw = ["-f", "f32le", "-ar", &r, "-ac", "2"];
        let mut args = raw.to_vec();
        args.extend(["-i", "pipe:0", "-c:a", encoder, "-b:a", &rate, "-f", container]);
        let packed = self.pipe(&args, to_bytes(audio))?;
        let mut args = vec!["-f", if container == "adts" { "aac" } else { container }, "-i", "pipe:0"];
        args.extend(raw);
        Ok(Some(Audio::new(audio.rate(), from_bytes(&self.pipe(&args, packed)?))?))
    }
}

/// Everything the command line needs to make a master.
pub struct Effects {
    codecs: Option<Ffmpeg>,
}

impl Effects {
    pub fn new() -> Self {
        Self { codecs: Ffmpeg::find() }
    }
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
        self.codecs.as_ref().map_or(Ok(None), |f| f.there_and_back(audio, codec))
    }
}
