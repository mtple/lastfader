//! Temporary effects backend that runs an installed FFmpeg.
//! Audio goes in and out as raw floats over pipes, so nothing touches disk and
//! no user text ever reaches a filter: every value here is a validated number.
use lastfader::audio::db_to_gain;
use lastfader::destination::Codec;
use lastfader::recipe::{Clipper, Compressor, Limiter, Recipe};
use lastfader::{Audio, Backend, Error, Result};
use std::io::{Read, Write};
use std::process::{Command, Stdio};

const HIGH_RATE: u32 = 192_000;
const RESAMPLER: &str = "filter_size=256:cutoff=0.995";
const FILTERS: [&str; 8] =
    ["acompressor", "alimiter", "asoftclip", "aresample", "bass", "equalizer", "pan", "treble"];

pub struct Ffmpeg {
    program: String,
    version: String,
    encoders: Vec<String>,
}

impl Ffmpeg {
    pub fn find() -> Result<Self> {
        let program = std::env::var("LASTFADER_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        let run = |args: &[&str]| -> Result<String> {
            let out = Command::new(&program).args(args).stdin(Stdio::null()).output().map_err(|e| {
                Error::runtime("ffmpeg_missing", format!("cannot run FFmpeg ({program}): {e}"))
                    .hint("Install FFmpeg, or set LASTFADER_FFMPEG to its path.")
            })?;
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let banner = run(&["-version"])?;
        let version =
            banner.lines().next().unwrap_or("").split(" Copyright").next().unwrap_or("").to_string();
        let list = run(&["-hide_banner", "-filters"])?;
        let have: Vec<&str> = list.lines().filter_map(|l| l.split_whitespace().nth(1)).collect();
        let missing: Vec<&str> = FILTERS.iter().copied().filter(|f| !have.contains(f)).collect();
        if !missing.is_empty() {
            return Err(Error::runtime(
                "ffmpeg_incomplete",
                format!("this FFmpeg build is missing: {}", missing.join(", ")),
            )
            .hint("Install a full FFmpeg build."));
        }
        let encoders = run(&["-hide_banner", "-encoders"])?;
        let encoders =
            encoders.lines().filter_map(|l| l.split_whitespace().nth(1)).map(String::from).collect();
        Ok(Self { program, version, encoders })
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

    fn run(&self, audio: &Audio, filter: &str, out_rate: u32) -> Result<Audio> {
        let (rate_in, rate_out) = (audio.rate().to_string(), out_rate.to_string());
        let bytes = self.pipe(
            &[
                "-f", "f32le", "-ar", &rate_in, "-ac", "2", "-i", "pipe:0", "-af", filter, "-f", "f32le",
                "-ar", &rate_out, "-ac", "2",
            ],
            to_bytes(audio),
        )?;
        let out = Audio::new(out_rate, from_bytes(&bytes))?;
        let expected = (audio.frames() as f64 * out_rate as f64 / audio.rate() as f64).round() as usize;
        if out.frames().abs_diff(expected) > 16 {
            return Err(Error::runtime(
                "ffmpeg_failed",
                format!("FFmpeg returned {} frames; expected {expected}", out.frames()),
            ));
        }
        Ok(out.with_frames(expected))
    }

    /// Runs a filter at 192 kHz, so peaks between samples are visible to it.
    fn run_high(&self, audio: &Audio, filter: &str) -> Result<Audio> {
        let r = audio.rate();
        self.run(audio, &format!("aresample={HIGH_RATE}:{RESAMPLER},{filter},aresample={r}:{RESAMPLER}"), r)
    }
}

fn to_bytes(audio: &Audio) -> Vec<u8> {
    audio.samples().iter().flat_map(|s| s.to_le_bytes()).collect()
}
fn from_bytes(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().expect("4 bytes"))).collect()
}

impl Backend for Ffmpeg {
    fn through_codec(&self, audio: &Audio, codec: Codec) -> Result<Option<Audio>> {
        let (encoder, rate, container) = match codec {
            Codec::Vorbis => ("libvorbis", "160k", "ogg"),
            Codec::Aac => ("aac", "256k", "adts"),
            Codec::Mp3 => ("libmp3lame", "320k", "mp3"),
        };
        if !self.encoders.iter().any(|e| e == encoder) {
            return Ok(None);
        }
        let r = audio.rate().to_string();
        let raw = ["-f", "f32le", "-ar", &r, "-ac", "2"];
        let mut args = raw.to_vec();
        args.extend(["-i", "pipe:0", "-c:a", encoder, "-b:a", rate, "-f", container]);
        let packed = self.pipe(&args, to_bytes(audio))?;
        let mut args = vec!["-f", if container == "adts" { "aac" } else { container }, "-i", "pipe:0"];
        args.extend(raw);
        Ok(Some(Audio::new(audio.rate(), from_bytes(&self.pipe(&args, packed)?))?))
    }
    fn name(&self) -> &str {
        "ffmpeg"
    }
    fn version(&self) -> &str {
        &self.version
    }
    fn resample(&self, audio: &Audio, rate: u32) -> Result<Audio> {
        self.run(audio, &format!("aresample={rate}:{RESAMPLER}"), rate)
    }
    fn shape(&self, audio: &Audio, r: &Recipe) -> Result<Audio> {
        let mut f = Vec::new();
        if r.trim.enabled {
            f.push(format!("volume={:.10}:precision=float", db_to_gain(r.trim.gain_db)));
        }
        if r.eq.enabled {
            let e = &r.eq;
            if e.bell_gain_db != 0.0 {
                f.push(format!("equalizer=f={}:t=q:w={}:g={}", e.bell_hz, e.bell_q, e.bell_gain_db));
            }
            if e.low_mid_gain_db != 0.0 {
                f.push(format!("equalizer=f={}:t=q:w={}:g={}", e.low_mid_hz, e.low_mid_q, e.low_mid_gain_db));
            }
            if e.low_shelf_gain_db != 0.0 {
                f.push(format!("bass=f={}:t=q:w=0.707:g={}", e.low_shelf_hz, e.low_shelf_gain_db));
            }
            if e.high_shelf_gain_db != 0.0 {
                f.push(format!("treble=f={}:t=q:w=0.707:g={}", e.high_shelf_hz, e.high_shelf_gain_db));
            }
        }
        if r.width.enabled {
            // L' = M + kS and R' = M - kS, with M = (L+R)/2 and S = (L-R)/2.
            let k = db_to_gain(r.width.side_gain_db);
            let (a, b) = ((1.0 + k) / 2.0, (1.0 - k) / 2.0);
            f.push(format!("pan=stereo|c0={a:.10}*c0+{b:.10}*c1|c1={b:.10}*c0+{a:.10}*c1"));
        }
        if f.is_empty() {
            return Ok(audio.clone());
        }
        self.run(audio, &f.join(","), audio.rate())
    }
    fn compress(&self, audio: &Audio, c: &Compressor) -> Result<Audio> {
        // One detector reads the louder channel and one gain is applied to both.
        let f = format!(
            "acompressor=threshold={:.10}:ratio={}:knee={:.10}:attack={}:release={}:makeup={:.10}:link=maximum:detection=peak",
            db_to_gain(c.threshold_db),
            c.ratio,
            db_to_gain(c.knee_db),
            c.attack_ms,
            c.release_ms,
            db_to_gain(c.makeup_db),
        );
        self.run(audio, &f, audio.rate())
    }
    fn clip(&self, audio: &Audio, c: &Clipper) -> Result<Audio> {
        // The filter's own oversampling delays and smears the signal, so resample around it.
        let f = format!(
            "volume={:.10}:precision=float,asoftclip=type=hard:threshold=1:output=1:oversample=1,volume={:.10}:precision=float",
            db_to_gain(c.drive_db),
            db_to_gain(c.compensation_db),
        );
        self.run_high(audio, &f)
    }
    fn limit(&self, audio: &Audio, l: &Limiter, limit_db: f64) -> Result<Audio> {
        self.run_high(audio, &limiter(l, limit_db))
    }
    fn limit_draft(&self, audio: &Audio, l: &Limiter, limit_db: f64) -> Result<Audio> {
        self.run(audio, &limiter(l, limit_db), audio.rate())
    }
}

fn limiter(l: &Limiter, limit_db: f64) -> String {
    // level=0 turns off automatic gain; latency=1 removes the lookahead delay.
    format!(
        "alimiter=level_in={:.10}:limit={:.10}:attack={}:release={}:level=0:latency=1",
        db_to_gain(l.drive_db),
        db_to_gain(limit_db),
        l.attack_ms,
        l.release_ms,
    )
}
