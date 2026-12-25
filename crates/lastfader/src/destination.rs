//! Where a master is going, and what that asks of the file.
//! Loudness figures other than streaming are starting points, not rules.
use crate::audio::Format;
use crate::error::{Error, Result};
use crate::recipe::Recipe;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Codec {
    Vorbis,
    Aac,
    Mp3,
}

impl Codec {
    pub fn name(self) -> &'static str {
        match self {
            Codec::Vorbis => "Ogg Vorbis",
            Codec::Aac => "AAC",
            Codec::Mp3 => "MP3",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Destination {
    pub key: &'static str,
    pub name: &'static str,
    /// `None` leaves the level to the mix.
    pub target_lufs: Option<f64>,
    /// Never turn a louder mix down to the target.
    pub raise_only: bool,
    pub ceiling_dbtp: f64,
    pub format: Format,
    pub sample_rate_hz: u32,
    pub limiter: bool,
    pub codecs: &'static [Codec],
    pub listen_for: &'static str,
}

/// How loud a master may go when the limiting stays hidden. The middle of 44,000 songs released from
/// 2000 to 2017 is -9.8. See docs/m0-notes.md.
const FREE_TO_LUFS: f64 = -9.8;

pub const ALL: [Destination; 6] = [
    Destination {
        key: "streaming",
        name: "Streaming",
        target_lufs: Some(-14.0),
        raise_only: false,
        ceiling_dbtp: -1.0,
        format: Format::Pcm24,
        sample_rate_hz: 48_000,
        limiter: true,
        codecs: &[Codec::Vorbis, Codec::Aac],
        listen_for: "Check it next to a song you like on the same service.",
    },
    Destination {
        key: "social",
        name: "Social media",
        target_lufs: Some(-14.0),
        raise_only: false,
        ceiling_dbtp: -1.0,
        format: Format::Pcm24,
        sample_rate_hz: 48_000,
        limiter: true,
        codecs: &[Codec::Aac],
        listen_for: "Play it on a phone speaker, held the way people hold one.",
    },
    Destination {
        key: "cd",
        name: "CD",
        target_lufs: Some(-11.0),
        raise_only: true,
        ceiling_dbtp: -0.3,
        format: Format::Pcm16,
        sample_rate_hz: 44_100,
        limiter: true,
        codecs: &[],
        listen_for: "Ask the plant whether they want WAV files or a DDP image. This makes WAV files.",
    },
    Destination {
        key: "vinyl",
        name: "Vinyl",
        target_lufs: None,
        raise_only: true,
        ceiling_dbtp: -3.0,
        format: Format::Pcm24,
        sample_rate_hz: 48_000,
        limiter: false,
        codecs: &[],
        listen_for: "Listen for harsh S sounds, which can distort on a record. Tell the cutting engineer the length of each side.",
    },
    Destination {
        key: "club",
        name: "Club",
        target_lufs: Some(-9.0),
        raise_only: true,
        ceiling_dbtp: -0.3,
        format: Format::Pcm24,
        sample_rate_hz: 48_000,
        limiter: true,
        codecs: &[],
        listen_for: "Check the low end on a big system if you can.",
    },
    Destination {
        key: "download",
        name: "Download",
        target_lufs: Some(-11.0),
        raise_only: true,
        ceiling_dbtp: -1.0,
        format: Format::Pcm24,
        sample_rate_hz: 48_000,
        limiter: true,
        codecs: &[Codec::Mp3],
        listen_for: "Downloads usually play at full level, so compare it with other files in your library.",
    },
];

pub fn find(key: &str) -> Result<Destination> {
    let k = key.trim().to_lowercase();
    ALL.iter().find(|d| d.key == k).cloned().ok_or_else(|| {
        Error::invalid("unknown_destination", format!("'{key}' is not a destination"))
            .hint(format!("Use: {}", ALL.map(|d| d.key).join(", ")))
    })
}

impl Destination {
    /// Keeps the sound of a version and replaces only what the destination decides.
    /// `hands_off` is for songs that were already mastered: no limiting, only level.
    pub fn apply(&self, sound: &Recipe, hands_off: bool) -> Recipe {
        let mut r = sound.clone();
        r.adapt = None;
        r.provenance = None;
        let d = &mut r.delivery;
        d.target_lufs = self.target_lufs;
        d.raise_only = self.raise_only;
        d.free_to_lufs = self.limiter.then_some(FREE_TO_LUFS);
        d.format = self.format;
        d.sample_rate_hz = self.sample_rate_hz;
        d.ceiling = true;
        d.ceiling_dbtp = self.ceiling_dbtp;
        // Spotify asks for more headroom from masters louder than its own level.
        if self.key == "streaming" && d.loudness_offset_lu > 0.0 {
            d.ceiling_dbtp = -2.0;
        }
        r.limiter.enabled = self.limiter && !hands_off;
        r.limiter.drive_db = 0.0;
        r.limiter.internal_limit_db = None;
        if !self.limiter {
            r.clipper.enabled = false;
        }
        r.output.enabled = true;
        r.output.gain_db = 0.0;
        r
    }
}
