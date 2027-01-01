use crate::error::{Error, Result};
use crate::wav::{Samples, Wav};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

/// Interleaved stereo float audio.
#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    rate: u32,
    samples: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Pcm16,
    Pcm24,
    Float32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WavInfo {
    pub sample_rate_hz: u32,
    pub bits: u16,
    pub float: bool,
    pub frames: usize,
    /// 1 for a mono file, which plays from both sides.
    #[serde(default = "stereo")]
    pub channels: u16,
    /// Something about the file that they should know, in words.
    #[serde(default, alias = "left_out", skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn stereo() -> u16 {
    2
}

/// Sample rates that can be opened. Work happens at `WORK_RATE`.
pub const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

impl Audio {
    pub fn new(rate: u32, samples: Vec<f32>) -> Result<Self> {
        if !samples.len().is_multiple_of(2) {
            return Err(Error::invalid("bad_layout", "stereo audio needs an even number of samples"));
        }
        if let Some(i) = samples.iter().position(|s| !s.is_finite()) {
            return Err(Error::invalid(
                "nonfinite_audio",
                format!("sample {} (frame {}) is not a finite number", i, i / 2),
            ));
        }
        Ok(Self { rate, samples })
    }
    pub fn rate(&self) -> u32 {
        self.rate
    }
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }
    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.rate as f64
    }
    pub fn channels(&self) -> [Vec<f32>; 2] {
        [0, 1].map(|c| self.samples.iter().skip(c).step_by(2).copied().collect())
    }
    pub fn from_channels(rate: u32, c: &[Vec<f32>; 2]) -> Result<Self> {
        Self::new(rate, c[0].iter().zip(&c[1]).flat_map(|(l, r)| [*l, *r]).collect())
    }
    pub fn slice(&self, start: usize, len: usize) -> Audio {
        let end = (start + len).min(self.frames());
        let start = start.min(end);
        Audio { rate: self.rate, samples: self.samples[start * 2..end * 2].to_vec() }
    }
    pub fn gained(&self, db: f64) -> Audio {
        let g = db_to_gain(db) as f32;
        Audio { rate: self.rate, samples: self.samples.iter().map(|s| s * g).collect() }
    }
    /// The same audio with the polarity of the right side flipped, for a mix with one side upside down.
    /// It's always the right one: a file can't say which side was wrong, and the two answers only differ
    /// in the polarity of the whole song, which hardly anyone can hear. One rule gives the same file
    /// every time. Subtracting keeps silence at 0 instead of -0, so an exact copy comes back exactly.
    pub fn flipped(&self) -> Audio {
        let turned = |(i, s): (usize, &f32)| if i % 2 == 1 { 0.0 - s } else { *s };
        let samples = self.samples.iter().enumerate().map(turned).collect();
        Audio { rate: self.rate, samples }
    }
    pub fn sample_peak_db(&self) -> f64 {
        gain_to_db(self.samples.iter().fold(0f32, |m, s| m.max(s.abs())) as f64)
    }
    /// Pads with silence or trims so the length matches a reference.
    pub fn with_frames(mut self, frames: usize) -> Audio {
        self.samples.resize(frames * 2, 0.0);
        self
    }
    /// The same audio starting `seconds` in. A negative time adds silence first.
    pub fn starting_at(&self, seconds: f64) -> Audio {
        let frames = (seconds.abs() * self.rate as f64).round() as usize;
        let samples = if seconds < 0.0 {
            [vec![0.0; frames * 2], self.samples.clone()].concat()
        } else {
            self.samples[(frames * 2).min(self.samples.len())..].to_vec()
        };
        Audio { samples, ..*self }
    }
    /// Hash of the decoded samples, independent of the file container.
    pub fn pcm_sha256(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.rate.to_le_bytes());
        for s in &self.samples {
            h.update(s.to_le_bytes());
        }
        hex(&h.finalize())
    }
}

pub fn db_to_gain(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}
pub fn gain_to_db(g: f64) -> f64 {
    20.0 * g.log10()
}
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn file_sha256(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    std::fs::File::open(path)
        .and_then(|mut f| std::io::copy(&mut f, &mut hash))
        .map_err(|e| Error::invalid("unreadable_input", format!("cannot read {}: {e}", path.display())))?;
    Ok(hex(&hash.finalize()))
}

/// Whether a sample is damaged: not a number, or far over full scale while the rest isn't. Some
/// programs save a whole file far too loud, and that only needs turning down.
fn damaged(samples: &[f32]) -> Option<(usize, &'static str)> {
    let first = |f: &dyn Fn(f32) -> bool| samples.iter().position(|s| f(*s));
    if let Some(i) = first(&f32::is_nan) {
        return Some((i, "not a number"));
    }
    let usual = samples.iter().map(|s| s.abs() as f64).sum::<f64>() / samples.len() as f64;
    // 60 dB over full scale and 80 dB over the rest, or louder than any kind of file counts.
    let too_loud = |s: f32| (s.abs() > 1e3 && s.abs() as f64 > usual * 1e4) || s.abs() > 1e10;
    first(&too_loud).map(|i| (i, "over 60 dB too loud"))
}

/// Opens a mono or stereo WAV. A mono file is played from both sides.
pub fn read_wav(path: &Path) -> Result<(Audio, WavInfo)> {
    read_wav_named(path, path)
}

/// The same for a WAV that was made from another file. If something's wrong with it, the message
/// names the file they know.
pub fn read_wav_named(path: &Path, name: &Path) -> Result<(Audio, WavInfo)> {
    let refuse = |code: &'static str, why: String| Error::invalid(code, format!("{} {why}", name.display()));
    let bad = |why: String| {
        refuse("unreadable_wav", why).hint("Export a stereo WAV: 16, 24 or 32-bit PCM, or 32-bit float.")
    };
    let wav = Wav::open(path).map_err(bad)?;
    let kind = wav.layout;
    if !(1..=2).contains(&kind.channels) {
        return Err(refuse(
            "unsupported_channels",
            format!("has {} channels; Last Fader needs a stereo or mono file", kind.channels),
        ));
    }
    if !RATES.contains(&kind.rate) {
        return Err(Error::invalid(
            "unsupported_rate",
            format!("{} Hz is not supported; export at the rate you mixed at, 44100 or higher", kind.rate),
        ));
    }
    let Samples { mut samples, layout: kind, note } = wav.samples().map_err(bad)?;
    if samples.is_empty() {
        return Err(refuse("empty_audio", "contains no audio".into()));
    }
    if let Some((i, what)) = damaged(&samples) {
        let seconds = i as f64 / kind.channels as f64 / kind.rate as f64;
        let why = format!("is damaged at {seconds:.1} seconds: a sample there is {what}");
        return Err(refuse("nonfinite_audio", why).hint(
            "A plugin may have broken down there. Listen to that spot in the session, then export again.",
        ));
    }
    if kind.channels == 1 {
        samples = samples.iter().flat_map(|s| [*s; 2]).collect();
    }
    let info = WavInfo {
        channels: kind.channels,
        sample_rate_hz: kind.rate,
        bits: kind.bits,
        float: kind.float,
        frames: samples.len() / 2,
        note,
    };
    Ok((Audio::new(kind.rate, samples)?, info))
}

/// How many frames of audio a WAV holds and its sample rate, without reading them.
pub fn wav_length(path: &Path) -> Option<(u64, u32)> {
    let wav = Wav::open(path).ok().filter(|w| w.layout.channels > 0 && w.layout.rate > 0)?;
    Some((wav.frames()?, wav.layout.rate))
}

/// Small deterministic generator used for dither and fixtures.
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Writes a WAV. PCM output gets one pass of seeded triangular dither.
/// Samples that don't fit a PCM file are an error, never a silent clamp.
pub fn write_wav(path: &Path, audio: &Audio, format: Format, dither_seed: u64) -> Result<()> {
    std::fs::write(path, encode_wav(audio, format, dither_seed)?)
        .map_err(|e| Error::runtime("write_failed", format!("cannot write {}: {e}", path.display())))
}

/// The bytes `write_wav` would write: a plain 44-byte header, then the audio, then nothing.
/// Spotify refuses the extended header that most libraries write for 24-bit files.
pub fn encode_wav(audio: &Audio, format: Format, dither_seed: u64) -> Result<Vec<u8>> {
    const CHANNELS: u16 = 2;
    let (tag, bits): (u16, u16) = match format {
        Format::Pcm16 => (1, 16),
        Format::Pcm24 => (1, 24),
        Format::Float32 => (3, 32),
    };
    let frame = CHANNELS * bits / 8;
    let size = audio.frames() * frame as usize;
    let riff_size = u32::try_from(size + 36)
        .map_err(|_| Error::runtime("file_too_long", "a WAV file can't hold more than 4 GB"))?;
    let mut bytes = Vec::with_capacity(size + 44);
    bytes.extend(b"RIFF");
    bytes.extend(riff_size.to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(tag.to_le_bytes());
    bytes.extend(CHANNELS.to_le_bytes());
    bytes.extend(audio.rate().to_le_bytes());
    bytes.extend((audio.rate() * frame as u32).to_le_bytes());
    bytes.extend(frame.to_le_bytes());
    bytes.extend(bits.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend((size as u32).to_le_bytes());
    if format == Format::Float32 {
        bytes.extend(audio.samples().iter().flat_map(|s| s.to_le_bytes()));
        return Ok(bytes);
    }
    let scale = (1i64 << (bits - 1)) as f64;
    let mut rng = Rng::new(dither_seed);
    for (i, s) in audio.samples().iter().enumerate() {
        let v = (*s as f64 * scale + rng.unit() - rng.unit()).round();
        if v < -scale || v > scale - 1.0 {
            return Err(Error::runtime(
                "pcm_overload",
                format!("frame {} is above full scale and does not fit a {bits}-bit file", i / 2),
            )
            .hint("Use --format float32, or keep the ceiling on."));
        }
        bytes.extend(&(v as i32).to_le_bytes()[..bits as usize / 8]);
    }
    Ok(bytes)
}
